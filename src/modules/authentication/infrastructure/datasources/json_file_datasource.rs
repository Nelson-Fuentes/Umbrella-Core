use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::Mutex,
};

use serde::{Serialize, de::DeserializeOwned};
use uuid::Uuid;

use super::super::super::domain::errors::AuthenticationError;

pub(crate) struct JsonFileDatasource(pub(crate) PathBuf);

// The standalone Core shares one lock across its JSON writers and startup cleanup.
static JSON_WRITES: Mutex<()> = Mutex::new(());

impl JsonFileDatasource {
    pub(crate) fn clean_orphans(parent: &Path) -> Result<(), AuthenticationError> {
        if !parent
            .try_exists()
            .map_err(|_| AuthenticationError::Persistence)?
        {
            return Ok(());
        }
        let _lock = JSON_WRITES
            .lock()
            .map_err(|_| AuthenticationError::Persistence)?;
        let clean = || -> io::Result<()> {
            for entry in fs::read_dir(parent)? {
                let entry = entry?;
                let name = entry.file_name();
                if entry.file_type()?.is_file()
                    && name.to_str().is_some_and(|name| {
                        name.strip_prefix('.')
                            .and_then(|name| name.strip_suffix(".json.tmp"))
                            .is_some_and(|id| Uuid::parse_str(id).is_ok())
                    })
                {
                    fs::remove_file(entry.path())?;
                }
            }
            Ok(())
        };
        clean().map_err(|_| AuthenticationError::Persistence)?;
        Self::sync_directory(parent);
        Ok(())
    }

    pub(crate) fn load<T: DeserializeOwned>(&self) -> Result<Option<T>, AuthenticationError> {
        match fs::read(&self.0) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map(Some)
                .map_err(|_| AuthenticationError::Persistence),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(_) => Err(AuthenticationError::Persistence),
        }
    }

    pub(crate) fn save(&self, value: &impl Serialize) -> Result<(), AuthenticationError> {
        let bytes = serde_json::to_vec(value).map_err(|_| AuthenticationError::Persistence)?;
        let parent = self.0.parent().ok_or(AuthenticationError::Persistence)?;
        let temporary = parent.join(format!(".{}.json.tmp", Uuid::new_v4()));
        let write = (|| -> io::Result<()> {
            fs::create_dir_all(parent)?;
            let _lock = JSON_WRITES
                .lock()
                .map_err(|_| io::Error::other("JSON storage lock poisoned"))?;
            let mut options = OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            let mut file = options.open(&temporary)?;
            let written = (|| -> io::Result<()> {
                file.write_all(&bytes)?;
                file.sync_all()?;
                drop(file);
                fs::rename(&temporary, &self.0)
            })();
            if written.is_err() {
                let _ = fs::remove_file(&temporary);
            }
            written?;
            Self::sync_directory(parent);
            Ok(())
        })();
        write.map_err(|_| AuthenticationError::Persistence)
    }

    pub(crate) fn delete(&self) -> Result<(), AuthenticationError> {
        match fs::remove_file(&self.0) {
            Ok(()) => {
                if let Some(parent) = self.0.parent() {
                    Self::sync_directory(parent);
                }
                Ok(())
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(_) => Err(AuthenticationError::Persistence),
        }
    }

    fn sync_directory(_parent: &Path) {
        #[cfg(unix)]
        if std::fs::File::open(_parent)
            .and_then(|directory| directory.sync_all())
            .is_err()
        {
            // The rename or deletion is already visible and cannot be rolled back here.
            tracing::warn!("Could not sync the authentication data directory");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FailingSerialization;

    impl Serialize for FailingSerialization {
        fn serialize<S: serde::Serializer>(&self, _: S) -> Result<S::Ok, S::Error> {
            Err(serde::ser::Error::custom("fixture serialization error"))
        }
    }

    #[test]
    fn atomic_replacement_and_corrupt_json() {
        let dir = std::env::temp_dir().join(Uuid::new_v4().to_string());
        let data = JsonFileDatasource(dir.join("data.json"));
        data.save(&1).unwrap();
        assert!(matches!(
            data.save(&FailingSerialization),
            Err(AuthenticationError::Persistence)
        ));
        assert_eq!(data.load::<u32>().unwrap(), Some(1));
        data.save(&2).unwrap();
        assert_eq!(data.load::<u32>().unwrap(), Some(2));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&data.0).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        fs::write(&data.0, "{").unwrap();
        assert!(matches!(
            data.load::<u32>(),
            Err(AuthenticationError::Persistence)
        ));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn cleans_failed_renames_and_recovers_only_umbrella_temporary_files() {
        let dir = std::env::temp_dir().join(Uuid::new_v4().to_string());
        let data = JsonFileDatasource(dir.join("data.json"));
        fs::create_dir_all(&data.0).unwrap();
        assert!(data.save(&1).is_err());
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        let orphan = dir.join(format!(".{}.json.tmp", Uuid::new_v4()));
        let unrelated = dir.join(".unrelated.json.tmp");
        fs::write(&orphan, "partial").unwrap();
        fs::write(&unrelated, "unrelated").unwrap();
        JsonFileDatasource::clean_orphans(&dir).unwrap();
        assert!(!orphan.exists());
        assert!(unrelated.is_file());
        assert!(data.0.is_dir());
        fs::remove_dir_all(dir).unwrap();
    }
}
