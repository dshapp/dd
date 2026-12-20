//! Helper binaries embedded at build time (`--features bundled`, see build.rs).
//!
//! On startup they are extracted once to `<data_dir>/bin` (not /tmp, which is often mounted
//! noexec on NAS systems) and then run as ordinary child processes. Memory notes:
//! - the embedded bytes live in the read-only, lazily-mapped part of the executable, so they
//!   cost no RAM unless read;
//! - an unchanged bundle is detected by comparing a build-time version string with
//!   `bin/.version`, never by reading the embedded data;
//! - extraction streams through a small zstd window straight to disk and afterwards drops
//!   the touched pages again (Linux, madvise).
use std::io::{BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

mod generated {
    include!(concat!(env!("OUT_DIR"), "/bundled.rs"));
}

static DIR: OnceLock<PathBuf> = OnceLock::new();

/// Whether this build carries any embedded binaries.
pub fn enabled() -> bool {
    !generated::FILES.is_empty()
}

/// Names of embedded binaries.
pub fn names() -> Vec<&'static str> {
    generated::FILES.iter().map(|(n, _)| *n).collect()
}

/// Path to an extracted embedded binary, if present. `name` is without ".exe".
pub fn path(name: &str) -> Option<PathBuf> {
    let dir = DIR.get()?;
    let file = if cfg!(windows) { format!("{name}.exe") } else { name.to_string() };
    let p = dir.join(file);
    p.is_file().then_some(p)
}

/// Extract embedded binaries into `<data_dir>/bin` if missing or outdated. Never fatal:
/// on failure ResHub falls back to binaries found on the system.
pub fn init(data_dir: &Path) {
    if !enabled() || std::env::var_os("RESHUB_NO_BUNDLED").is_some() {
        return;
    }
    let dir = data_dir.join("bin");
    match extract(&dir) {
        Ok(true) => tracing::info!("extracted bundled {} to {}", names().join(", "), dir.display()),
        Ok(false) => {}
        Err(e) => {
            tracing::warn!("bundled binaries unavailable ({e:#}); falling back to system binaries");
            return;
        }
    }
    let _ = DIR.set(dir);
}

fn extract(dir: &Path) -> anyhow::Result<bool> {
    let stamp = dir.join(".version");
    let up_to_date =
        std::fs::read_to_string(&stamp).map(|v| v.trim() == generated::VERSION).unwrap_or(false) && generated::FILES.iter().all(|(n, _)| dir.join(n).is_file());
    if up_to_date {
        return Ok(false);
    }
    std::fs::create_dir_all(dir)?;
    let _ = std::fs::remove_file(&stamp);
    for (name, data) in generated::FILES {
        let dst = dir.join(name);
        let tmp = dir.join(format!(".{name}.tmp"));
        let res = (|| -> anyhow::Result<()> {
            let mut src: &[u8] = data;
            let mut dec = ruzstd::decoding::StreamingDecoder::new(&mut src).map_err(|e| anyhow::anyhow!("zstd header: {e}"))?;
            let mut out = BufWriter::with_capacity(256 * 1024, std::fs::File::create(&tmp)?);
            let mut buf = vec![0u8; 256 * 1024];
            loop {
                let n = dec.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                out.write_all(&buf[..n])?;
            }
            let f = out.into_inner().map_err(|e| e.into_error())?;
            f.sync_all()?;
            drop(f);
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755))?;
            }
            std::fs::rename(&tmp, &dst)?;
            Ok(())
        })();
        release(data);
        if let Err(e) = res {
            let _ = std::fs::remove_file(&tmp);
            return Err(e.context(format!("extract {name}")));
        }
    }
    std::fs::write(&stamp, generated::VERSION)?;
    Ok(true)
}

/// Tell the kernel the pages of an embedded blob are no longer needed. They are clean,
/// file-backed pages, so this just drops them from our RSS; nothing is lost.
#[allow(unused_variables)]
fn release(data: &[u8]) {
    #[cfg(target_os = "linux")]
    unsafe {
        let page = libc::sysconf(libc::_SC_PAGESIZE).max(4096) as usize;
        let start = (data.as_ptr() as usize).div_ceil(page) * page;
        let end = (data.as_ptr() as usize + data.len()) / page * page;
        if end > start {
            libc::madvise(start as *mut libc::c_void, end - start, libc::MADV_DONTNEED);
        }
    }
}
