use std::{fs, io, path::Path};

use crate::{
    knowledge_vault::domain::ports::{RuleFile, SymlinkPort},
    shared_kernel::write_atomic,
};

pub(crate) struct LocalSymlink;

impl SymlinkPort for LocalSymlink {
    fn link_file(&self, target: &Path, link: &Path) -> io::Result<()> {
        #[cfg(unix)]
        return std::os::unix::fs::symlink(target, link);
        #[cfg(windows)]
        return std::os::windows::fs::symlink_file(target, link).map_err(|error| {
            if error.raw_os_error() == Some(1314) {
                io::Error::new(io::ErrorKind::Unsupported, error)
            } else {
                error
            }
        });
        #[cfg(not(any(unix, windows)))]
        Err(io::ErrorKind::Unsupported.into())
    }

    fn inspect(&self, path: &Path) -> io::Result<RuleFile> {
        match fs::symlink_metadata(path) {
            Ok(metadata) if metadata.is_symlink() => fs::read_link(path).map(RuleFile::Link),
            Ok(metadata) if metadata.is_file() => fs::read_to_string(path).map(RuleFile::Text),
            Ok(_) => Err(io::Error::other("Se esperaba un archivo de reglas")),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(RuleFile::Missing),
            Err(error) => Err(error),
        }
    }

    fn replace(&self, path: &Path, temporary: &Path) -> io::Result<()> {
        fs::rename(temporary, path)
    }

    fn write(&self, path: &Path, content: &str) -> io::Result<()> {
        write_atomic(path, content.as_bytes())
    }

    fn remove(&self, path: &Path) -> io::Result<()> {
        fs::remove_file(path)
    }
}
