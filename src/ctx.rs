use crate::{auth::Auth, config::Config};
use serde::Serialize;
use sqlx::SqlitePool;
use std::path::PathBuf;
use std::sync::RwLock;
use tokio::sync::broadcast;

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    Tasks { tasks: serde_json::Value, global: serde_json::Value },
    TaskFinished { id: i64, name: String },
    Organized { task_id: Option<i64>, to: String, category: String },
    LibraryChanged,
    Notice { level: String, message: String },
}

/// Shared core context handed to every service.
pub struct Ctx {
    pub cfg: RwLock<Config>,
    pub cfg_path: PathBuf,
    pub db: SqlitePool,
    pub events: broadcast::Sender<Event>,
    pub data_dir: PathBuf,
    pub root: PathBuf,
    pub incoming: PathBuf,
    pub auth: Auth,
    pub ffmpeg: Option<PathBuf>,
    pub ffprobe: Option<PathBuf>,
    pub started: std::time::Instant,
    http: RwLock<reqwest::Client>,
    /// One client per proxy URL, rebuilt whenever the configuration changes
    clients: std::sync::Mutex<std::collections::HashMap<String, reqwest::Client>>,
}

impl Ctx {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        cfg: Config,
        cfg_path: PathBuf,
        db: SqlitePool,
        data_dir: PathBuf,
        root: PathBuf,
        incoming: PathBuf,
        auth: Auth,
        ffmpeg: Option<PathBuf>,
        ffprobe: Option<PathBuf>,
    ) -> Self {
        let (events, _) = broadcast::channel(256);
        let http = build_client(&cfg.resolve_proxy(&cfg.search.proxy, ""), cfg.search.timeout_ms);
        Ctx {
            cfg: RwLock::new(cfg),
            cfg_path,
            db,
            events,
            data_dir,
            root,
            incoming,
            auth,
            ffmpeg,
            ffprobe,
            started: std::time::Instant::now(),
            http: RwLock::new(http),
            clients: Default::default(),
        }
    }

    /// Effective (profile-adjusted) configuration snapshot.
    pub fn cfg(&self) -> Config {
        self.cfg.read().unwrap().effective()
    }

    pub fn raw_cfg(&self) -> Config {
        self.cfg.read().unwrap().clone()
    }

    pub fn set_cfg(&self, c: Config) {
        *self.http.write().unwrap() = build_client(&c.resolve_proxy(&c.search.proxy, ""), c.search.timeout_ms);
        self.clients.lock().unwrap().clear();
        *self.cfg.write().unwrap() = c;
    }

    /// HTTP client going through `proxy` ("" = direct), with the search timeout.
    pub fn http_via(&self, proxy: &str) -> reqwest::Client {
        let mut m = self.clients.lock().unwrap();
        m.entry(proxy.to_string())
            .or_insert_with(|| build_client(proxy, self.cfg.read().unwrap().search.timeout_ms))
            .clone()
    }

    /// HTTP client for outbound internet requests (search, AI, RSS), honouring the configured proxy.
    pub fn http(&self) -> reqwest::Client {
        self.http.read().unwrap().clone()
    }

    pub fn emit(&self, e: Event) {
        let _ = self.events.send(e);
    }

    pub fn notice(&self, level: &str, message: impl Into<String>) {
        self.emit(Event::Notice {
            level: level.into(),
            message: message.into(),
        });
    }
}

pub fn build_client(proxy: &str, timeout_ms: u64) -> reqwest::Client {
    let mut b = reqwest::Client::builder()
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0 Safari/537.36")
        .timeout(std::time::Duration::from_millis(timeout_ms.max(1000)))
        .connect_timeout(std::time::Duration::from_secs(10))
        .gzip(true);
    if !proxy.is_empty() {
        match reqwest::Proxy::all(proxy) {
            Ok(p) => b = b.proxy(p),
            Err(e) => tracing::warn!("invalid proxy {proxy}: {e}"),
        }
    }
    b.build().expect("http client")
}
