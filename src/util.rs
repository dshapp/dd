use crate::error::{ApiResult, AppError};
use std::path::{Component, Path, PathBuf};
use std::process::Stdio;

pub fn now() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

pub fn random_hex(bytes: usize) -> String {
    use rand::RngCore;
    let mut b = vec![0u8; bytes];
    rand::thread_rng().fill_bytes(&mut b);
    hex::encode(b)
}

/// Locate an external binary: explicit config, embedded (`bundled` feature), sidecar next to
/// our executable, PATH, common dirs.
pub fn find_binary(configured: &str, name: &str) -> Option<PathBuf> {
    if !configured.is_empty() {
        let p = PathBuf::from(configured);
        if p.is_file() {
            return Some(p);
        }
        return which(configured);
    }
    crate::bundled::path(name).or_else(|| which(name))
}

pub fn which(name: &str) -> Option<PathBuf> {
    let exe = if cfg!(windows) && !name.to_lowercase().ends_with(".exe") {
        format!("{name}.exe")
    } else {
        name.to_string()
    };
    let mut dirs: Vec<PathBuf> = vec![];
    if let Ok(cur) = std::env::current_exe() {
        if let Some(d) = cur.parent() {
            dirs.push(d.to_path_buf());
            dirs.push(d.join("bin"));
        }
    }
    if let Some(p) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&p));
    }
    for d in ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/bin", "/usr/sbin"] {
        dirs.push(d.into());
    }
    dirs.into_iter().map(|d| d.join(&exe)).find(|p| p.is_file())
}

/// Child process helper: no console window on Windows, killed when dropped.
pub fn command(program: &Path) -> tokio::process::Command {
    let mut c = tokio::process::Command::new(program);
    c.kill_on_drop(true).stdin(Stdio::null());
    #[cfg(windows)]
    {
        c.creation_flags(0x0800_0000);
    }
    c
}

/// Make a string safe to use as a single path component on all platforms.
pub fn sanitize_name(s: &str) -> String {
    let replaced: String = s.chars().map(|c| if c.is_control() || "<>:\"/\\|?*".contains(c) { ' ' } else { c }).collect();
    let mut out = replaced.split_whitespace().collect::<Vec<_>>().join(" ");
    out = out.trim_matches(|c| c == ' ' || c == '.').to_string();
    if out.chars().count() > 150 {
        out = out.chars().take(150).collect::<String>().trim_end().to_string();
    }
    let upper = out.to_uppercase();
    let stem = upper.split('.').next().unwrap_or("");
    let reserved = ["CON", "PRN", "AUX", "NUL"].contains(&stem)
        || ((stem.starts_with("COM") || stem.starts_with("LPT")) && stem.len() == 4 && stem.as_bytes()[3].is_ascii_digit());
    if reserved {
        out.push('_');
    }
    if out.is_empty() {
        "Unknown".into()
    } else {
        out
    }
}

/// Join a client supplied relative path onto root, rejecting traversal and symlink escapes.
pub fn safe_join(root: &Path, rel: &str) -> ApiResult<PathBuf> {
    let rel = rel.replace('\\', "/");
    let mut p = root.to_path_buf();
    for part in rel.split('/') {
        match part {
            "" | "." => continue,
            ".." => return Err(AppError::bad("path traversal is not allowed")),
            x => {
                if cfg!(windows) && x.contains(':') {
                    return Err(AppError::bad("invalid path"));
                }
                p.push(x);
            }
        }
    }
    if let Ok(c) = dunce::canonicalize(&p) {
        let r = dunce::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
        if !c.starts_with(&r) {
            return Err(AppError::Forbidden);
        }
    }
    Ok(p)
}

/// Relative path of 'path' under 'root' using '/' separators.
pub fn rel_path(root: &Path, path: &Path) -> Option<String> {
    let r = path.strip_prefix(root).ok()?;
    Some(
        r.components()
            .filter_map(|c| match c {
                Component::Normal(s) => Some(s.to_string_lossy().into_owned()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("/"),
    )
}

pub fn ext_of(name: &str) -> String {
    Path::new(name).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}

pub fn file_kind(ext: &str) -> &'static str {
    match ext {
        "mp4" | "mkv" | "avi" | "mov" | "wmv" | "flv" | "webm" | "m4v" | "ts" | "m2ts" | "mts" | "mpg" | "mpeg" | "rmvb" | "rm" | "3gp" | "vob" | "ogv" => {
            "video"
        }
        "mp3" | "flac" | "wav" | "aac" | "m4a" | "ogg" | "oga" | "opus" | "wma" | "ape" | "alac" | "aiff" | "aif" | "dsf" | "dff" | "wv" => "audio",
        "jpg" | "jpeg" | "png" | "gif" | "webp" | "bmp" | "tif" | "tiff" | "heic" | "heif" | "avif" | "svg" | "cr2" | "nef" | "arw" | "dng" => "image",
        "srt" | "ass" | "ssa" | "vtt" | "sub" | "idx" | "sup" => "subtitle",
        "epub" | "mobi" | "azw" | "azw3" | "pdf" | "djvu" | "fb2" | "cbz" | "cbr" => "book",
        "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "txt" | "md" | "rtf" | "odt" | "ods" | "odp" | "csv" => "document",
        "zip" | "rar" | "7z" | "tar" | "gz" | "bz2" | "xz" | "zst" | "tgz" => "archive",
        "exe" | "msi" | "dmg" | "pkg" | "deb" | "rpm" | "apk" | "appimage" | "iso" | "ipa" | "msix" | "xapk" => "software",
        "torrent" => "torrent",
        _ => "other",
    }
}

pub fn unique_path(p: &Path) -> PathBuf {
    if !p.exists() {
        return p.to_path_buf();
    }
    let parent = p.parent().map(Path::to_path_buf).unwrap_or_default();
    let is_dir = p.is_dir();
    let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let (stem, ext) = if is_dir {
        (name.clone(), String::new())
    } else {
        match name.rfind('.') {
            Some(i) if i > 0 => (name[..i].to_string(), name[i..].to_string()),
            _ => (name.clone(), String::new()),
        }
    };
    for n in 1.. {
        let cand = parent.join(format!("{stem} ({n}){ext}"));
        if !cand.exists() {
            return cand;
        }
    }
    unreachable!()
}

fn is_cross_device(e: &std::io::Error) -> bool {
    e.kind() == std::io::ErrorKind::CrossesDevices || e.raw_os_error() == Some(18) || (cfg!(windows) && e.raw_os_error() == Some(17))
}

pub async fn move_path(from: &Path, to: &Path) -> std::io::Result<()> {
    if let Some(p) = to.parent() {
        tokio::fs::create_dir_all(p).await?;
    }
    match tokio::fs::rename(from, to).await {
        Ok(()) => Ok(()),
        Err(e) if is_cross_device(&e) => {
            copy_tree(from, to, false).await?;
            remove_any(from).await
        }
        Err(e) => Err(e),
    }
}

/// Recursively copy (or hardlink, falling back to copy) 'from' to 'to'.
pub async fn copy_tree(from: &Path, to: &Path, hardlink: bool) -> std::io::Result<()> {
    let (from, to) = (from.to_path_buf(), to.to_path_buf());
    tokio::task::spawn_blocking(move || -> std::io::Result<()> {
        if from.is_file() {
            if let Some(p) = to.parent() {
                std::fs::create_dir_all(p)?;
            }
            return link_or_copy(&from, &to, hardlink);
        }
        for entry in walkdir::WalkDir::new(&from) {
            let entry = entry.map_err(std::io::Error::other)?;
            let rel = entry.path().strip_prefix(&from).map_err(std::io::Error::other)?;
            let dest = to.join(rel);
            if entry.file_type().is_dir() {
                std::fs::create_dir_all(&dest)?;
            } else {
                link_or_copy(entry.path(), &dest, hardlink)?;
            }
        }
        Ok(())
    })
    .await
    .map_err(std::io::Error::other)?
}

fn link_or_copy(from: &Path, to: &Path, hardlink: bool) -> std::io::Result<()> {
    if hardlink && std::fs::hard_link(from, to).is_ok() {
        return Ok(());
    }
    std::fs::copy(from, to)?;
    let f = std::fs::OpenOptions::new().write(true).open(to)?;
    f.sync_all()
}

/// True when both files have the same size and identical bytes.
pub async fn same_content(a: &Path, b: &Path) -> bool {
    let (a, b) = (a.to_path_buf(), b.to_path_buf());
    tokio::task::spawn_blocking(move || -> bool {
        use std::io::Read;
        let (Ok(ma), Ok(mb)) = (std::fs::metadata(&a), std::fs::metadata(&b)) else {
            return false;
        };
        if !ma.is_file() || !mb.is_file() || ma.len() != mb.len() {
            return false;
        }
        let (Ok(mut fa), Ok(mut fb)) = (std::fs::File::open(&a), std::fs::File::open(&b)) else {
            return false;
        };
        let (mut ba, mut bb) = (vec![0u8; 1 << 20], vec![0u8; 1 << 20]);
        loop {
            let n = match fa.read(&mut ba) {
                Ok(n) => n,
                Err(_) => return false,
            };
            if n == 0 {
                return true;
            }
            if fb.read_exact(&mut bb[..n]).is_err() || ba[..n] != bb[..n] {
                return false;
            }
        }
    })
    .await
    .unwrap_or(false)
}

pub async fn remove_any(p: &Path) -> std::io::Result<()> {
    let md = tokio::fs::symlink_metadata(p).await?;
    if md.is_dir() {
        tokio::fs::remove_dir_all(p).await
    } else {
        tokio::fs::remove_file(p).await
    }
}

/// Parse human sizes like "1.2 GiB", "700 MB", "512KB".
pub fn parse_size(s: &str) -> u64 {
    let s = s.trim().replace(',', "").replace('\u{a0}', " ");
    let idx = s.find(|c: char| !(c.is_ascii_digit() || c == '.')).unwrap_or(s.len());
    let num: f64 = s[..idx].trim().parse().unwrap_or(0.0);
    let unit = s[idx..].trim().to_uppercase();
    let mul: f64 = match unit.chars().next() {
        Some('K') => 1024.0,
        Some('M') => 1024.0 * 1024.0,
        Some('G') => 1024.0 * 1024.0 * 1024.0,
        Some('T') => 1024f64.powi(4),
        _ => 1.0,
    };
    (num * mul) as u64
}

pub fn disk_free(path: &Path) -> Option<u64> {
    fs2::available_space(path).ok()
}

pub fn disk_total(path: &Path) -> Option<u64> {
    fs2::total_space(path).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize() {
        assert_eq!(sanitize_name("a/b:c?"), "a b c");
        assert_eq!(sanitize_name("  ..x.. "), "x");
        assert_eq!(sanitize_name("CON"), "CON_");
        assert_eq!(sanitize_name(""), "Unknown");
        assert_eq!(sanitize_name("流浪地球 2"), "流浪地球 2");
    }

    #[test]
    fn safe_join_rejects_traversal() {
        let root = Path::new("/tmp/root");
        assert!(safe_join(root, "../etc/passwd").is_err());
        assert!(safe_join(root, "a/../../b").is_err());
        assert_eq!(safe_join(root, "/a//b/./c").unwrap(), Path::new("/tmp/root/a/b/c"));
    }

    #[cfg(unix)]
    #[test]
    fn safe_join_rejects_symlink_escape() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("root");
        std::fs::create_dir_all(&root).unwrap();
        std::os::unix::fs::symlink("/", root.join("escape")).unwrap();
        assert!(safe_join(&root, "escape/etc").is_err());
    }

    #[test]
    fn sizes() {
        assert_eq!(parse_size("1 KiB"), 1024);
        assert_eq!(parse_size("1.5 GiB"), 1610612736);
        assert_eq!(parse_size("700 MB"), 734003200);
        assert_eq!(parse_size("123"), 123);
    }

    #[test]
    fn kinds() {
        assert_eq!(file_kind(&ext_of("a.MKV")), "video");
        assert_eq!(file_kind(&ext_of("a.flac")), "audio");
        assert_eq!(file_kind(&ext_of("noext")), "other");
    }

    #[test]
    fn unique() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("a.txt");
        std::fs::write(&f, "x").unwrap();
        assert_eq!(unique_path(&f), d.path().join("a (1).txt"));
    }
}
