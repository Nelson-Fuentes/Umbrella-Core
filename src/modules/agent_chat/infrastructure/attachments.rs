use std::{fs, io::{self, Read, Write}, path::{Path, PathBuf}};
use uuid::Uuid;
use super::super::domain::{entities::Attachment, ports::AttachmentStore};

pub struct FileAttachments(PathBuf);
const LIMIT: u64 = 5 * 1024 * 1024;
const TOTAL_LIMIT: usize = 15 * 1024 * 1024;

impl FileAttachments {
    pub fn new(data_dir: &Path) -> Self { Self(data_dir.join("chat_attachments")) }

    fn stage_one(&self, path: &Path, message_id: &str, remaining: &mut usize) -> io::Result<Attachment> {
        if !path.is_absolute() || !fs::symlink_metadata(path)?.is_file() {
            return Err(io::ErrorKind::Unsupported.into());
        }
        let name = path.file_name().and_then(|part| part.to_str()).ok_or(io::ErrorKind::Unsupported)?;
        let mut bytes = Vec::new();
        fs::File::open(path)?.take(LIMIT + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > LIMIT || bytes.len() > *remaining {
            return Err(io::ErrorKind::Unsupported.into());
        }
        let (mime, ext) = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") { ("image/png", "png") }
        else if bytes.starts_with(b"\xff\xd8\xff") { ("image/jpeg", "jpg") }
        else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") { ("image/gif", "gif") }
        else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") { ("image/webp", "webp") }
        else if !bytes.contains(&0) && std::str::from_utf8(&bytes).is_ok() { ("text/plain", "txt") }
        else { return Err(io::ErrorKind::Unsupported.into()); };
        *remaining -= bytes.len();
        let id = Uuid::new_v4().to_string();
        let stored_path = self.0.join(format!("{id}.{ext}"));
        let mut output = fs::OpenOptions::new().write(true).create_new(true).open(&stored_path)?;
        if let Err(error) = output.write_all(&bytes) {
            drop(output);
            let _ = fs::remove_file(&stored_path);
            return Err(error);
        }
        Ok(Attachment { id, message_id: message_id.into(), name: name.into(), media_type: mime.into(), stored_path })
    }
}

impl AttachmentStore for FileAttachments {
    fn stage(&self, files: &[PathBuf], message_id: &str) -> io::Result<Vec<Attachment>> {
        if files.is_empty() { return Ok(Vec::new()); }
        if files.len() > 12 { return Err(io::ErrorKind::Unsupported.into()); }
        fs::create_dir_all(&self.0)?;
        if !fs::symlink_metadata(&self.0)?.is_dir() { return Err(io::ErrorKind::PermissionDenied.into()); }
        let mut staged = Vec::new();
        let mut remaining = TOTAL_LIMIT;
        for path in files {
            match self.stage_one(path, message_id, &mut remaining) {
                Ok(attachment) => staged.push(attachment),
                Err(error) => { let _ = self.remove(&staged); return Err(error); }
            }
        }
        Ok(staged)
    }

    fn remove(&self, files: &[Attachment]) -> io::Result<()> {
        for file in files {
            if file.stored_path.parent() == Some(self.0.as_path())
                && file.stored_path.file_stem().and_then(|s| s.to_str()) == Some(file.id.as_str())
                && Uuid::parse_str(&file.id).is_ok()
            {
                match fs::remove_file(&file.stored_path) {
                    Ok(()) => {}
                    Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                    Err(error) => return Err(error),
                }
            }
        }
        Ok(())
    }
}
