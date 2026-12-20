pub mod auth;
#[cfg(feature = "bundled")]
pub mod bundled;
#[cfg(not(feature = "bundled"))]
pub mod bundled {
    pub fn enabled() -> bool {
        false
    }
    pub fn names() -> Vec<&'static str> {
        vec![]
    }
    pub fn path(_name: &str) -> Option<std::path::PathBuf> {
        None
    }
    pub fn init(_data_dir: &std::path::Path) {}
}
pub mod config;
pub mod ctx;
pub mod db;
pub mod download;
pub mod error;
pub mod library;
pub mod organize;
pub mod search;
pub mod server;
pub mod share;
pub mod util;
pub mod web;

use std::path::{Path, PathBuf};
use std::sync::Arc;

pub struct App {
    pub state: server::AppState,
}

fn abs_dir(base: &Path, p: &str) -> anyhow::Result<PathBuf> {
    let p = PathBuf::from(p);
    let p = if p.is_absolute() { p } else { base.join(p) };
    std::fs::create_dir_all(&p)?;
    Ok(dunce::canonicalize(&p)?)
}

/// Build all services from a config file. 'start_background' launches aria2, scanners, pollers.
pub async fn build(cfg_path: &Path, start_background: bool) -> anyhow::Result<App> {
    let cfg = config::load(cfg_path)?;
    let base = cfg_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    let base = dunce::canonicalize(&base)?;
    let data_dir = abs_dir(&base, &cfg.server.data_dir)?;
    let root = abs_dir(&base, &cfg.library.root)?;
    let incoming = abs_dir(&base, &cfg.library.incoming)?;
    if incoming.starts_with(&root) && incoming != root {
        tracing::warn!("incoming dir is inside the library root; unfinished downloads will be visible in the library");
    }
    let db = db::connect(&data_dir).await?;
    auth::ensure_admin(&db, &data_dir).await?;
    let auth = auth::Auth::load(&data_dir)?;
    bundled::init(&data_dir);
    let ffmpeg = util::find_binary(&cfg.transcode.ffmpeg_path, "ffmpeg");
    let ffprobe = util::find_binary(&cfg.transcode.ffprobe_path, "ffprobe");
    let ctx = Arc::new(ctx::Ctx::new(
        cfg,
        cfg_path.to_path_buf(),
        db,
        data_dir.clone(),
        root.clone(),
        incoming,
        auth,
        ffmpeg,
        ffprobe,
    ));
    // clean stale HLS output from a previous run
    let _ = std::fs::remove_dir_all(data_dir.join("hls"));

    let (fin_tx, fin_rx) = tokio::sync::mpsc::unbounded_channel();
    let dl = download::Downloader::new(ctx.clone(), fin_tx);
    let lib = library::Library::new(ctx.clone());
    let org = organize::Organizer::new(ctx.clone(), lib.clone());
    let search = search::Search::new(ctx.clone());
    let smb = share::smb::Smb::new(ctx.clone());
    if start_background {
        dl.start();
        lib.start();
        org.start(fin_rx);
        smb.start();
        share::ftp::spawn(ctx.clone());
        share::rss_feed::spawn_poller(ctx.clone(), dl.clone());
    }
    let dav = share::webdav::handler(&root);
    Ok(App {
        state: server::AppState {
            ctx,
            dl,
            search,
            lib,
            org,
            smb,
            dav,
        },
    })
}
