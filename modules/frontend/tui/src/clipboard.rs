//! Reads what to attach from the system clipboard: copied files or an image.
//!
//! A terminal only pastes text, so the image is fetched out of band with `wl-paste`
//! (Wayland) or `xclip` (X11). Pasting an image puts nothing in the terminal's paste: the
//! UI asks for it when the paste is empty, or on Ctrl+V.

use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use tokio::process::Command;

/// Larger images are refused: Discord rejects files above its upload limit anyway.
const MAX_BYTES: usize = 25 * 1024 * 1024;

/// The tool that talks to the clipboard of the running session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tool {
    WlPaste,
    Xclip,
}

impl Tool {
    fn detect() -> Option<Self> {
        if std::env::var_os("WAYLAND_DISPLAY").is_some() {
            Some(Self::WlPaste)
        } else if std::env::var_os("DISPLAY").is_some() {
            Some(Self::Xclip)
        } else {
            None
        }
    }

    fn program(self) -> &'static str {
        match self {
            Self::WlPaste => "wl-paste",
            Self::Xclip => "xclip",
        }
    }

    /// Arguments that list the MIME types on offer.
    fn list_args(self) -> &'static [&'static str] {
        match self {
            Self::WlPaste => &["--list-types"],
            Self::Xclip => &["-selection", "clipboard", "-t", "TARGETS", "-o"],
        }
    }

    /// Arguments that print the clipboard as `mime`.
    fn read_args(self, mime: &str) -> Vec<String> {
        let owned = |args: &[&str]| args.iter().map(|a| (*a).to_owned()).collect();
        match self {
            Self::WlPaste => owned(&["--no-newline", "--type", mime]),
            Self::Xclip => owned(&["-selection", "clipboard", "-t", mime, "-o"]),
        }
    }
}

/// An image read from the clipboard.
#[derive(Debug, PartialEq, Eq)]
pub struct Image {
    pub extension: &'static str,
    pub data: Vec<u8>,
}

/// What the clipboard holds that can be attached.
#[derive(Debug, PartialEq, Eq)]
pub enum Content {
    /// Files that were copied (from a file manager, or as `file://` text).
    Files(Vec<PathBuf>),
    Image(Image),
    Nothing,
}

/// Reads the clipboard: copied files come first, then an image, then text that is itself
/// `file://` links.
pub async fn read() -> Result<Content, String> {
    let tool = Tool::detect().ok_or("no graphical session: cannot reach the clipboard")?;
    let types = run(tool, tool.list_args()).await?;
    let types = String::from_utf8_lossy(&types);
    let offers = |wanted: &str| types.lines().any(|t| t.trim() == wanted);

    if offers("text/uri-list") {
        let list = run(tool, &tool.read_args("text/uri-list")).await?;
        let files = parse_file_uris(&String::from_utf8_lossy(&list));
        if !files.is_empty() {
            return Ok(Content::Files(files));
        }
    }
    if let Some(mime) = pick_image_type(&types) {
        let data = run(tool, &tool.read_args(mime)).await?;
        if data.len() > MAX_BYTES {
            return Err(format!(
                "image too large ({} MiB, the limit is {})",
                data.len() >> 20,
                MAX_BYTES >> 20
            ));
        }
        if !data.is_empty() {
            return Ok(Content::Image(Image {
                extension: extension(mime),
                data,
            }));
        }
    }
    for text_type in ["text/plain;charset=utf-8", "text/plain", "UTF8_STRING"] {
        if offers(text_type) {
            let text = run(tool, &tool.read_args(text_type)).await?;
            let files = parse_file_uris(&String::from_utf8_lossy(&text));
            if !files.is_empty() {
                return Ok(Content::Files(files));
            }
            break;
        }
    }
    Ok(Content::Nothing)
}

/// The paths of `text` when every line of it is a `file://` link (blank lines and `#`
/// comments of the `text/uri-list` format aside); empty if any other text is mixed in.
pub fn parse_file_uris(text: &str) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    for line in text.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        match file_uri_path(line) {
            Some(path) => paths.push(path),
            None => return Vec::new(),
        }
    }
    paths
}

fn file_uri_path(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    // `file://host/path`: only this machine is meant.
    let path = if rest.starts_with('/') {
        rest
    } else {
        rest.strip_prefix("localhost")
            .filter(|p| p.starts_with('/'))?
    };
    Some(PathBuf::from(OsString::from_vec(percent_decode(path))))
}

fn percent_decode(text: &str) -> Vec<u8> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = |b: u8| char::from(b).to_digit(16);
        let decoded = match (bytes[i], bytes.get(i + 1), bytes.get(i + 2)) {
            (b'%', Some(&h), Some(&l)) => hex(h).zip(hex(l)).map(|(h, l)| (h * 16 + l) as u8),
            _ => None,
        };
        match decoded {
            Some(byte) => {
                out.push(byte);
                i += 3;
            }
            None => {
                out.push(bytes[i]);
                i += 1;
            }
        }
    }
    out
}

async fn run<S: AsRef<std::ffi::OsStr>>(tool: Tool, args: &[S]) -> Result<Vec<u8>, String> {
    let output = Command::new(tool.program())
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .output()
        .await
        .map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                format!(
                    "{} is not installed: it is needed to paste from the clipboard",
                    tool.program()
                )
            } else {
                format!("cannot run {}: {error}", tool.program())
            }
        })?;
    if !output.status.success() {
        // An empty clipboard makes these tools fail: that is "no image", not an error.
        return Ok(Vec::new());
    }
    Ok(output.stdout)
}

/// The MIME type to read among the ones the clipboard offers: PNG if there, else any image.
fn pick_image_type(types: &str) -> Option<&str> {
    let mut images = types
        .lines()
        .map(str::trim)
        .filter(|t| t.starts_with("image/"));
    let first = images.next()?;
    Some(if first == "image/png" {
        first
    } else {
        images.find(|t| *t == "image/png").unwrap_or(first)
    })
}

fn extension(mime: &str) -> &'static str {
    match mime {
        "image/png" => "png",
        "image/jpeg" => "jpg",
        "image/gif" => "gif",
        "image/webp" => "webp",
        "image/bmp" => "bmp",
        "image/avif" => "avif",
        _ => "png",
    }
}

/// Where pasted images are kept until sent: private to this process, removed on exit.
pub fn dir() -> PathBuf {
    std::env::temp_dir().join(format!("cord-tui-{}", std::process::id()))
}

/// Writes `image` into [`dir`] under a fresh name and returns its path.
pub async fn save(image: &Image) -> Result<PathBuf, String> {
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let dir = dir();
    create_private_dir(&dir)
        .await
        .map_err(|error| format!("cannot create {}: {error}", dir.display()))?;
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let path = dir.join(format!("image-{secs}-{n}.{}", image.extension));
    tokio::fs::write(&path, &image.data)
        .await
        .map_err(|error| format!("cannot write {}: {error}", path.display()))?;
    Ok(path)
}

async fn create_private_dir(dir: &Path) -> std::io::Result<()> {
    tokio::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
        .await
}

/// Deletes the pasted images; called when the app stops.
pub fn cleanup() {
    let _ = std::fs::remove_dir_all(dir());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefers_png_among_the_offered_images() {
        let types = "text/html\nimage/jpeg\nimage/png\ntext/plain\n";
        assert_eq!(pick_image_type(types), Some("image/png"));
        assert_eq!(
            pick_image_type("image/webp\nimage/jpeg"),
            Some("image/webp")
        );
    }

    #[test]
    fn text_only_clipboard_has_no_image() {
        assert_eq!(pick_image_type("text/plain\nUTF8_STRING\nTARGETS"), None);
        assert_eq!(pick_image_type(""), None);
    }

    #[test]
    fn file_links_become_paths() {
        let list =
            "# copied\r\nfile:///home/me/my%20photo.png\r\nfile://localhost/tmp/a%C3%A9.txt\n\n";
        assert_eq!(
            parse_file_uris(list),
            [
                PathBuf::from("/home/me/my photo.png"),
                PathBuf::from("/tmp/aé.txt")
            ]
        );
        assert_eq!(
            parse_file_uris("  file:///a%zz  "),
            [PathBuf::from("/a%zz")]
        );
    }

    #[test]
    fn anything_but_file_links_is_not_a_file_list() {
        assert!(parse_file_uris("hello").is_empty());
        assert!(parse_file_uris("file:///a\nhello").is_empty());
        assert!(parse_file_uris("file://other-host/a").is_empty());
        assert!(parse_file_uris("https://example.org/a.png").is_empty());
        assert!(parse_file_uris("").is_empty());
    }

    #[test]
    fn extension_follows_the_type() {
        assert_eq!(extension("image/jpeg"), "jpg");
        assert_eq!(extension("image/png"), "png");
        assert_eq!(extension("image/x-unknown"), "png");
    }

    #[tokio::test]
    async fn saved_images_get_distinct_names() {
        let image = Image {
            extension: "png",
            data: vec![1, 2, 3],
        };
        let a = save(&image).await.unwrap();
        let b = save(&image).await.unwrap();
        assert_ne!(a, b);
        assert_eq!(std::fs::read(&a).unwrap(), [1, 2, 3]);
        assert_eq!(a.extension().and_then(|e| e.to_str()), Some("png"));
        let _ = std::fs::remove_file(a);
        let _ = std::fs::remove_file(b);
    }
}
