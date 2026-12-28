//! Files in and out: a save written to the Downloads folder, a dropped
//! file read as text.

use ember_input::OpenedFile;
use std::path::{Path, PathBuf};

/// Files bigger than this are left out (4 MiB): a game takes saves and
/// level texts, not anything a player might drop.
pub const MAX_FILE_BYTES: usize = 4 * 1024 * 1024;

/// `name` as a file name only: no folder, nothing a file system refuses.
/// An empty or hidden name becomes `save.txt`.
pub fn safe_name(name: &str) -> String {
    let last = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let clean: String = last
        .chars()
        .map(|c| {
            if c.is_control() || "<>:\"|?*".contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    let clean = clean.trim().trim_end_matches('.').to_string();
    if clean.is_empty() || clean.starts_with('.') {
        "save.txt".into()
    } else {
        clean
    }
}

/// `dir/name`, or `dir/stem (2).ext` and so on if that is taken: a save
/// never writes over a file.
pub fn unique_path(dir: &Path, name: &str) -> PathBuf {
    let first = dir.join(name);
    if !first.exists() {
        return first;
    }
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s, format!(".{e}")),
        _ => (name, String::new()),
    };
    (2..)
        .map(|n| dir.join(format!("{stem} ({n}){ext}")))
        .find(|p| !p.exists())
        .expect("some number is free")
}

/// The player's Downloads folder, or their home folder without one.
pub fn downloads_dir() -> PathBuf {
    let var = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty());
    let home = var("HOME")
        .or_else(|| var("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    downloads_of(&home)
}

/// `home`'s Downloads folder, or `home` itself without one.
fn downloads_of(home: &Path) -> PathBuf {
    let downloads = home.join("Downloads");
    if downloads.is_dir() {
        downloads
    } else {
        home.to_path_buf()
    }
}

/// Write `text` to `dir` as `name` (already a plain file name, see
/// [`safe_name`]), beside any file of that name. `Ok` is where it went.
pub fn save_in(dir: &Path, name: &str, text: &str) -> Result<String, String> {
    let path = unique_path(dir, name);
    std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(path.display().to_string())
}

/// Write `text` to the player's Downloads folder under a safe form of
/// `name`: what `PlatformRequest::SaveFile` does on a desktop.
pub fn save(name: &str, text: &str) -> Result<String, String> {
    save_in(&downloads_dir(), &safe_name(name), text)
}

/// A file's bytes as an [`OpenedFile`], or why it is left out.
pub fn as_text(name: &str, bytes: Vec<u8>) -> Result<OpenedFile, String> {
    if bytes.len() > MAX_FILE_BYTES {
        return Err(too_big(name));
    }
    let text = String::from_utf8(bytes).map_err(|_| format!("{name}: left out, not text"))?;
    Ok(OpenedFile {
        name: name.to_string(),
        text,
    })
}

fn too_big(name: &str) -> String {
    format!(
        "{name}: left out, over {} MB",
        MAX_FILE_BYTES / (1024 * 1024)
    )
}

/// The file dropped from `path`, named by its last part, or why it is
/// left out. One that is too big is not read at all.
pub fn read_dropped(path: &Path) -> Result<OpenedFile, String> {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "dropped file".into());
    let unread = |e: std::io::Error| format!("{name}: left out, {e}");
    let meta = std::fs::metadata(path).map_err(unread)?;
    if !meta.is_file() {
        return Err(format!("{name}: left out, not a file"));
    }
    if meta.len() > MAX_FILE_BYTES as u64 {
        return Err(too_big(&name));
    }
    as_text(&name, std::fs::read(path).map_err(unread)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder of this test's own, emptied.
    fn scratch(test: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("ember-platform-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_saved_name_has_no_folder_and_nothing_refused() {
        assert_eq!(safe_name("butterpaws-save.txt"), "butterpaws-save.txt");
        assert_eq!(safe_name("../../etc/passwd"), "passwd");
        assert_eq!(safe_name("C:\\Users\\me\\a.txt"), "a.txt");
        assert_eq!(safe_name("a:b?.txt"), "a_b_.txt");
        assert_eq!(safe_name("trail. "), "trail");
        for empty in ["", "  ", "dir/", ".hidden", ".."] {
            assert_eq!(safe_name(empty), "save.txt", "{empty:?}");
        }
    }

    #[test]
    fn a_save_never_writes_over_a_file() {
        let dir = scratch("unique");
        assert_eq!(unique_path(&dir, "s.txt"), dir.join("s.txt"));
        std::fs::write(dir.join("s.txt"), "1").unwrap();
        assert_eq!(unique_path(&dir, "s.txt"), dir.join("s (2).txt"));
        std::fs::write(dir.join("s (2).txt"), "2").unwrap();
        assert_eq!(unique_path(&dir, "s.txt"), dir.join("s (3).txt"));
        std::fs::write(dir.join("code"), "3").unwrap();
        assert_eq!(unique_path(&dir, "code"), dir.join("code (2)"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_save_says_where_it_went_or_why_not() {
        let dir = scratch("save");
        let first = save_in(&dir, "s.txt", "one").unwrap();
        assert_eq!(first, dir.join("s.txt").display().to_string());
        let second = save_in(&dir, "s.txt", "two").unwrap();
        assert_eq!(second, dir.join("s (2).txt").display().to_string());
        assert_eq!(std::fs::read_to_string(&first).unwrap(), "one");
        assert_eq!(std::fs::read_to_string(&second).unwrap(), "two");
        let gone = dir.join("no-such-folder");
        let why = save_in(&gone, "s.txt", "three").unwrap_err();
        assert!(why.starts_with(&gone.join("s.txt").display().to_string()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn downloads_is_the_home_folder_when_there_is_none() {
        let home = scratch("home");
        assert_eq!(downloads_of(&home), home);
        std::fs::create_dir(home.join("Downloads")).unwrap();
        assert_eq!(downloads_of(&home), home.join("Downloads"));
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn only_text_files_of_a_sane_size_come_in() {
        let ok = as_text("a.txt", b"SAVE-1234".to_vec()).unwrap();
        assert_eq!((ok.name.as_str(), ok.text.as_str()), ("a.txt", "SAVE-1234"));
        assert!(as_text("p.png", vec![0x89, 0x50, 0xff, 0xfe]).is_err());
        assert!(as_text("big.txt", vec![b'a'; MAX_FILE_BYTES + 1]).is_err());
    }

    #[test]
    fn a_dropped_file_is_read_by_its_name_and_a_folder_is_not() {
        let dir = scratch("dropped");
        let path = dir.join("level one.txt");
        std::fs::write(&path, "SAVE-1234").unwrap();
        let file = read_dropped(&path).unwrap();
        assert_eq!(
            (file.name.as_str(), file.text.as_str()),
            ("level one.txt", "SAVE-1234")
        );
        std::fs::write(dir.join("p.png"), [0x89, 0x50, 0xff, 0xfe]).unwrap();
        assert_eq!(
            read_dropped(&dir.join("p.png")).unwrap_err(),
            "p.png: left out, not text"
        );
        assert!(read_dropped(&dir).unwrap_err().ends_with("not a file"));
        assert!(
            read_dropped(&dir.join("gone.txt"))
                .unwrap_err()
                .starts_with("gone.txt: left out, ")
        );
        // Too big is told from the file's size, before reading it.
        let big = std::fs::File::create(dir.join("big.txt")).unwrap();
        big.set_len(MAX_FILE_BYTES as u64 + 1).unwrap();
        assert_eq!(
            read_dropped(&dir.join("big.txt")).unwrap_err(),
            "big.txt: left out, over 4 MB"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
