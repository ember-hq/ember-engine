use serde::Serialize;
use serde::de::DeserializeOwned;
use std::fs;
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

/// A file I/O error: reading, writing, or RON (de)serialization.
#[derive(Debug)]
pub enum IoError {
    Io(std::io::Error),
    /// RON serialization (writing).
    Serialize(ron::Error),
    /// RON deserialization (reading). Includes the line and column.
    Deserialize(ron::error::SpannedError),
}

impl std::fmt::Display for IoError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            IoError::Io(e) => write!(f, "I/O error: {e}"),
            IoError::Serialize(e) => write!(f, "RON serialization error: {e}"),
            IoError::Deserialize(e) => write!(f, "RON deserialization error: {e}"),
        }
    }
}

impl std::error::Error for IoError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            IoError::Io(e) => Some(e),
            IoError::Serialize(e) => Some(e),
            IoError::Deserialize(e) => Some(e),
        }
    }
}

impl From<std::io::Error> for IoError {
    fn from(e: std::io::Error) -> Self {
        IoError::Io(e)
    }
}

impl From<ron::Error> for IoError {
    fn from(e: ron::Error) -> Self {
        IoError::Serialize(e)
    }
}

impl From<ron::error::SpannedError> for IoError {
    fn from(e: ron::error::SpannedError) -> Self {
        IoError::Deserialize(e)
    }
}

/// Write `bytes` to `path` whole or not at all: into a file beside it,
/// then renamed over it, so a crash or a full disk leaves the old one.
/// A link is followed; the file keeps its permissions.
///
/// Where no file can be made beside it (a folder that only lets its files
/// change), it is written in place.
pub fn write_file(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    // The web has no files (nor process ids): the same error as ever.
    if cfg!(target_arch = "wasm32") {
        return fs::write(path, bytes);
    }
    // Two threads may write the same file: each has its own beside it.
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let path = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let mut name = std::ffi::OsString::from(".");
    name.push(path.file_name().unwrap_or_default());
    name.push(format!(".{}-{n}.tmp", std::process::id()));
    let temp = path.with_file_name(name);
    let mut file = match fs::File::create(&temp) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
            return fs::write(&path, bytes);
        }
        Err(e) => return Err(e),
    };
    let written = file
        .write_all(bytes)
        // On the disk before the rename: a power cut must not leave the
        // new name on an empty file.
        .and_then(|()| file.sync_all())
        .and_then(|()| {
            drop(file);
            if let Ok(old) = fs::metadata(&path) {
                fs::set_permissions(&temp, old.permissions())?;
            }
            fs::rename(&temp, &path)
        });
    if written.is_err() {
        let _ = fs::remove_file(&temp);
    }
    written
}

/// Writes `data` as RON, whole or not at all ([`write_file`]).
pub fn save_to_file<T: Serialize>(path: &Path, data: &T) -> Result<(), IoError> {
    let ron_string = ron::ser::to_string_pretty(
        data,
        ron::ser::PrettyConfig::default().new_line("\n".into()),
    )?;
    write_file(path, ron_string.as_bytes())?;
    Ok(())
}

pub fn load_from_file<T: DeserializeOwned>(path: &Path) -> Result<T, IoError> {
    let content = fs::read_to_string(path)?;
    Ok(ron::de::from_str(&content)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("ember-io-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn many_threads_write_one_file_whole() {
        let dir = folder("threads");
        let file = dir.join("best.ron");
        std::thread::scope(|s| {
            for n in 0..8u8 {
                let file = &file;
                s.spawn(move || write_file(file, &[b'a' + n; 5000]).unwrap());
            }
        });
        let text = fs::read(&file).unwrap();
        assert!(text.len() == 5000 && text.iter().all(|b| *b == text[0]));
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1, "nothing is left");
        let missing = write_file(&dir.join("no/best.ron"), b"x").unwrap_err();
        assert_eq!(missing.kind(), std::io::ErrorKind::NotFound);
        fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_locked_folder_still_lets_its_files_change() {
        use std::os::unix::fs::PermissionsExt;
        let dir = folder("locked");
        let file = dir.join("best.ron");
        fs::write(&file, "1").unwrap();
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o555)).unwrap();
        let written = save_to_file(&file, &2u32);
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
        written.unwrap();
        assert_eq!(load_from_file::<u32>(&file).unwrap(), 2);
        fs::remove_dir_all(dir).unwrap();
    }
}
