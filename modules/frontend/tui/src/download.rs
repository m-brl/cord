//! Where downloaded attachments go, and under which name.

use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// The downloads folder: `$XDG_DOWNLOAD_DIR`, else `~/Downloads`, else the current one.
pub fn dir() -> PathBuf {
    pick_dir(
        std::env::var_os("XDG_DOWNLOAD_DIR"),
        std::env::var_os("HOME"),
    )
}

fn pick_dir(xdg: Option<std::ffi::OsString>, home: Option<std::ffi::OsString>) -> PathBuf {
    if let Some(xdg) = xdg.filter(|d| !d.is_empty()) {
        return PathBuf::from(xdg);
    }
    match home.filter(|h| !h.is_empty()) {
        Some(home) => Path::new(&home).join("Downloads"),
        None => PathBuf::from("."),
    }
}

/// A name that is safe to create in a folder: the sender chooses it, so no path, no
/// control characters, nothing hidden or empty.
pub fn safe_name(filename: &str) -> String {
    let last = filename.rsplit(['/', '\\']).next().unwrap_or_default();
    let name: String = last
        .chars()
        .map(|c| if c.is_control() { '_' } else { c })
        .collect();
    let name = name.trim().trim_start_matches('.');
    if name.is_empty() {
        "attachment".to_owned()
    } else {
        name.to_owned()
    }
}

/// Writes `data` into `dir` as `filename`, or `filename (1)`, `(2)`… if it is taken: a
/// download never replaces a file. Returns where it went.
pub fn save(dir: &Path, filename: &str, data: &[u8]) -> io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let name = safe_name(filename);
    let path = Path::new(&name);
    let stem = path
        .file_stem()
        .map_or_else(|| name.clone(), |stem| stem.to_string_lossy().into_owned());
    let extension = path
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    for n in 0..1000 {
        let candidate = if n == 0 {
            name.clone()
        } else {
            format!("{stem} ({n}){extension}")
        };
        let target = dir.join(candidate);
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&target)
        {
            Ok(mut file) => {
                file.write_all(data)?;
                return Ok(target);
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        format!("too many files named {name}"),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_folder_comes_from_xdg_then_home() {
        let os = |s: &str| Some(std::ffi::OsString::from(s));
        assert_eq!(pick_dir(os("/dl"), os("/home/me")), Path::new("/dl"));
        assert_eq!(
            pick_dir(None, os("/home/me")),
            Path::new("/home/me/Downloads")
        );
        assert_eq!(
            pick_dir(os(""), os("/home/me")),
            Path::new("/home/me/Downloads")
        );
        assert_eq!(pick_dir(None, None), Path::new("."));
    }

    #[test]
    fn names_chosen_by_the_sender_cannot_escape_the_folder() {
        assert_eq!(safe_name("photo.png"), "photo.png");
        assert_eq!(safe_name("../../etc/passwd"), "passwd");
        assert_eq!(safe_name("..\\..\\evil.exe"), "evil.exe");
        assert_eq!(safe_name(".bashrc"), "bashrc");
        assert_eq!(safe_name("a\nb.txt"), "a_b.txt");
        assert_eq!(safe_name(".."), "attachment");
        assert_eq!(safe_name(""), "attachment");
    }

    #[test]
    fn a_download_never_replaces_a_file() {
        let dir = std::env::temp_dir().join(format!("cord-download-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let first = save(&dir, "a.png", b"one").unwrap();
        let second = save(&dir, "a.png", b"two").unwrap();
        let third = save(&dir, "a.png", b"three").unwrap();
        assert_eq!(first.file_name().unwrap(), "a.png");
        assert_eq!(second.file_name().unwrap(), "a (1).png");
        assert_eq!(third.file_name().unwrap(), "a (2).png");
        assert_eq!(std::fs::read(&first).unwrap(), b"one");
        assert_eq!(std::fs::read(&second).unwrap(), b"two");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
