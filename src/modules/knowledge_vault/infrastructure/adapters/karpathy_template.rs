use std::{fs, io, path::Path, sync::atomic::AtomicBool};

use crate::knowledge_vault::domain::ports::{GitPort, TemplatePort};

const REPOSITORY: &str = "https://github.com/joshpocock/karpathy-obsidian-vault.git";

pub(crate) struct KarpathyTemplate<'a>(pub &'a dyn GitPort);

impl TemplatePort for KarpathyTemplate<'_> {
    fn copy_into(&self, empty_root: &Path) -> io::Result<()> {
        if !fs::symlink_metadata(empty_root)?.is_dir()
            || fs::read_dir(empty_root)?.next().is_some()
        {
            return Err(io::Error::other("La plantilla requiere una carpeta vacía."));
        }
        self.0.preview_repository(REPOSITORY, &AtomicBool::new(false), &mut |source| {
            if !source.join(".obsidian").is_dir() {
                return Err("No se encontró la configuración de Obsidian en la plantilla.".into());
            }
            copy_tree(source, empty_root).map_err(|error| error.to_string())
        })
        .map_err(io::Error::other)
    }
}

fn copy_tree(source: &Path, destination: &Path) -> io::Result<()> {
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        if entry.file_name().eq_ignore_ascii_case(".git") {
            continue;
        }
        let target = destination.join(entry.file_name());
        let kind = entry.file_type()?;
        if kind.is_dir() {
            fs::create_dir(&target)?;
            copy_tree(&entry.path(), &target)?;
        } else if kind.is_file() {
            let mut file = fs::File::create_new(&target)?;
            io::copy(&mut fs::File::open(entry.path())?, &mut file)?;
            file.set_permissions(entry.metadata()?.permissions())?;
        } else {
            return Err(io::Error::other("La plantilla contiene un archivo especial."));
        }
    }
    Ok(())
}
