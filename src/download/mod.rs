pub mod aria2;
pub mod uri;

use crate::ctx::{Ctx, Event};
use crate::error::{ApiResult, AppError};
use crate::util;
use aria2::{Aria2, RpcError};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::mpsc;

pub const ACTIVE_STATES: &str = "('queued','active','paused','seeding')";

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct Task {
    pub id: i64,
    pub gid: Option<String>,
    pub source: String,
    pub kind: String,
    pub name: String,
    pub status: String,
    pub total: i64,
    pub completed: i64,
    pub error: Option<String>,
    pub options: String,
    pub auto_organize: bool,
    pub content_path: Option<String>,
    pub organized_path: Option<String>,
    pub resubmits: i64,
    pub created_at: String,
    pub finished_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct Live {
    pub id: i64,
    pub status: String,
    pub total: i64,
    pub completed: i64,
    pub speed: i64,
    pub upload_speed: i64,
    pub connections: i64,
    pub seeders: i64,
    pub name: String,
}

#[derive(Debug, Clone, Deserialize, Serialize, Default)]
#[serde(default)]
pub struct AddOptions {
    /// Output file name (single-file downloads)
    pub out: Option<String>,
    /// Number of connections / pieces for HTTP & FTP
    pub split: Option<u32>,
    /// Extra request headers, e.g. "Cookie: a=b", "Referer: https://..."
    pub headers: Vec<String>,
    /// Per-task speed limit, e.g. "2M"
    pub max_download_limit: Option<String>,
    /// BitTorrent file indexes (1-based) to download, e.g. "1,3-5"
    pub select_file: Option<String>,
    /// Extra mirrors for the same file (multi-source download)
    pub mirrors: Vec<String>,
    pub paused: bool,
    /// Proxy for this task: a proxy name, an http:// URL or "direct"; empty = follow the proxy rules
    pub proxy: String,
    /// Library-relative directory to save the finished download into (skips automatic classification)
    pub save_dir: Option<String>,
}

impl AddOptions {
    /// The chosen save directory, if any ("" and "/" mean none).
    pub fn save_dir(&self) -> Option<&str> {
        self.save_dir.as_deref().map(|s| s.trim().trim_matches('/')).filter(|s| !s.is_empty())
    }
}

pub struct Downloader {
    ctx: Arc<Ctx>,
    pub aria2: Arc<Aria2>,
    live: Mutex<HashMap<i64, Live>>,
    global: Mutex<Value>,
    finished_tx: mpsc::UnboundedSender<i64>,
}

impl Downloader {
    pub fn new(ctx: Arc<Ctx>, finished_tx: mpsc::UnboundedSender<i64>) -> Arc<Self> {
        let aria2 = Aria2::new(ctx.clone());
        Arc::new(Self {
            ctx,
            aria2,
            live: Mutex::new(HashMap::new()),
            global: Mutex::new(json!({})),
            finished_tx,
        })
    }

    pub fn start(self: &Arc<Self>) {
        self.aria2.clone().supervise();
        let me = self.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_millis(1000));
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                tick.tick().await;
                if let Err(e) = me.poll().await {
                    tracing::debug!("poll: {e:#}");
                }
            }
        });
    }

    fn task_dir(&self, id: i64) -> std::path::PathBuf {
        self.ctx.incoming.join(id.to_string())
    }

    fn torrent_file(&self, id: i64) -> std::path::PathBuf {
        self.ctx.data_dir.join("torrents").join(format!("{id}.torrent"))
    }

    fn check_space(&self) -> ApiResult<()> {
        let min = self.ctx.cfg().library.min_free_space_mb * 1024 * 1024;
        if let Some(free) = util::disk_free(&self.ctx.incoming) {
            if free < min {
                return Err(AppError::Conflict(format!("not enough free disk space ({} MB left)", free / 1024 / 1024)));
            }
        }
        Ok(())
    }

    /// Add a download from a URI (http, https, ftp, sftp, magnet, thunder...).
    pub async fn add_uri(&self, raw: &str, mut opts: AddOptions, auto_organize: bool) -> ApiResult<Task> {
        let parsed = uri::normalize(raw).map_err(AppError::bad)?;
        self.check_space()?;
        self.check_save_dir(&mut opts)?;
        self.check_proxy(&opts)?;
        // Torrent links coming from indexers: fetch them ourselves so redirects to magnet links work.
        if parsed.kind == "torrent-url" {
            match self.fetch_torrent_link(&parsed.uri, &opts).await {
                Ok(uri::Fetched::Magnet(m)) => return Box::pin(self.add_uri(&m, opts, auto_organize)).await,
                Ok(uri::Fetched::Torrent(bytes)) => {
                    let name = uri::name_from_url(&parsed.uri);
                    return self.add_torrent(&bytes, &name, opts, auto_organize).await;
                }
                Err(e) => tracing::info!("prefetch of torrent link failed ({e}), handing URL to aria2"),
            }
        }
        let name = if parsed.kind == "magnet" {
            uri::magnet_name(&parsed.uri).unwrap_or_default()
        } else {
            uri::name_from_url(&parsed.uri)
        };
        let name = opts.out.clone().unwrap_or(name);
        let id = self.insert(&parsed.uri, &parsed.kind, &name, &opts, auto_organize).await?;
        self.submit(id).await;
        self.get(id).await
    }

    pub async fn add_torrent(&self, bytes: &[u8], name: &str, mut opts: AddOptions, auto_organize: bool) -> ApiResult<Task> {
        self.check_space()?;
        self.check_save_dir(&mut opts)?;
        self.check_proxy(&opts)?;
        let kind = if name.ends_with(".meta4") || name.ends_with(".metalink") {
            "metalink"
        } else {
            "torrent"
        };
        if kind == "torrent" && !bytes.starts_with(b"d") {
            return Err(AppError::bad("not a valid .torrent file"));
        }
        let id = self
            .insert(&format!("file:{name}"), kind, name.trim_end_matches(".torrent"), &opts, auto_organize)
            .await?;
        let f = self.torrent_file(id);
        tokio::fs::create_dir_all(f.parent().unwrap()).await?;
        tokio::fs::write(&f, bytes).await?;
        self.submit(id).await;
        self.get(id).await
    }

    /// Normalize the save directory to "a/b" and make sure it stays inside the library and is not a file.
    fn check_save_dir(&self, opts: &mut AddOptions) -> ApiResult<()> {
        let Some(d) = opts.save_dir() else {
            opts.save_dir = None;
            return Ok(());
        };
        let norm: Vec<&str> = d.split(['/', '\\']).map(str::trim).filter(|s| !s.is_empty() && *s != ".").collect();
        let norm = norm.join("/");
        let p = util::safe_join(&self.ctx.root, &norm)?;
        if p.exists() && !p.is_dir() {
            return Err(AppError::bad(format!("save directory \"{norm}\" is a file")));
        }
        opts.save_dir = if norm.is_empty() { None } else { Some(norm) };
        Ok(())
    }

    fn check_proxy(&self, opts: &AddOptions) -> ApiResult<()> {
        if opts.proxy.trim().is_empty() {
            return Ok(());
        }
        let cfg = self.ctx.cfg();
        let url = cfg.resolve_proxy(&opts.proxy, "");
        if opts.proxy.trim() != crate::config::DIRECT && url.is_empty() {
            return Err(AppError::bad(format!("unknown proxy \"{}\"", opts.proxy)));
        }
        if !url.is_empty() && !crate::config::is_aria2_proxy(&url) {
            return Err(AppError::bad(format!("{url} is not an HTTP proxy; aria2 only supports http:// proxies")));
        }
        Ok(())
    }

    /// Proxy URL for one link: per-task choice, then rules, then the default download proxy ("" = direct).
    fn proxy_for(&self, uri: &str, kind: &str, opts: &AddOptions) -> String {
        let cfg = self.ctx.cfg();
        cfg.download_proxy_for(uri, kind, &opts.proxy).unwrap_or_else(|| cfg.download_default_proxy())
    }

    async fn fetch_torrent_link(&self, url: &str, opts: &AddOptions) -> anyhow::Result<uri::Fetched> {
        let mut b = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(20));
        let proxy = self.proxy_for(url, "torrent-url", opts);
        b = if proxy.is_empty() {
            b.no_proxy()
        } else {
            b.proxy(reqwest::Proxy::all(&proxy)?)
        };
        let client = b.build()?;
        let mut cur = url.to_string();
        for _ in 0..5 {
            let r = client.get(&cur).send().await?;
            if r.status().is_redirection() {
                let loc = r.headers().get("location").and_then(|v| v.to_str().ok()).unwrap_or_default().to_string();
                if loc.starts_with("magnet:") {
                    return Ok(uri::Fetched::Magnet(loc));
                }
                cur = reqwest::Url::parse(&cur)?.join(&loc)?.to_string();
                continue;
            }
            let r = r.error_for_status()?;
            let b = r.bytes().await?;
            if b.starts_with(b"d") {
                return Ok(uri::Fetched::Torrent(b.to_vec()));
            }
            anyhow::bail!("response is not a torrent");
        }
        anyhow::bail!("too many redirects")
    }

    async fn insert(&self, source: &str, kind: &str, name: &str, opts: &AddOptions, auto: bool) -> ApiResult<i64> {
        let status = if opts.paused { "paused" } else { "queued" };
        let r = sqlx::query("INSERT INTO tasks(source, kind, name, status, options, auto_organize, created_at) VALUES (?,?,?,?,?,?,?)")
            .bind(source)
            .bind(kind)
            .bind(name)
            .bind(status)
            .bind(serde_json::to_string(opts).unwrap())
            .bind(auto)
            .bind(util::now())
            .execute(&self.ctx.db)
            .await?;
        Ok(r.last_insert_rowid())
    }

    /// Hand a task to aria2 (no-op if aria2 is down; the poll loop retries).
    async fn submit(&self, id: i64) {
        if let Err(e) = self.try_submit(id).await {
            tracing::warn!("submit task {id}: {e:#}");
            if !matches!(e, RpcError::Unavailable) {
                let _ = sqlx::query("UPDATE tasks SET status='error', error=? WHERE id=?")
                    .bind(e.to_string())
                    .bind(id)
                    .execute(&self.ctx.db)
                    .await;
            }
        }
    }

    async fn try_submit(&self, id: i64) -> Result<(), RpcError> {
        let t = self.get(id).await.map_err(|e| RpcError::Other(e.to_string()))?;
        let opts: AddOptions = serde_json::from_str(&t.options).unwrap_or_default();
        let dir = self.task_dir(id);
        let _ = tokio::fs::create_dir_all(&dir).await;
        let mut o = serde_json::Map::new();
        o.insert("dir".into(), json!(dir.to_string_lossy()));
        if let Some(v) = &opts.out {
            o.insert("out".into(), json!(util::sanitize_name(v)));
        }
        if let Some(v) = opts.split {
            o.insert("split".into(), json!(v.clamp(1, 64).to_string()));
        }
        if !opts.headers.is_empty() {
            o.insert("header".into(), json!(opts.headers));
        }
        if let Some(v) = &opts.max_download_limit {
            o.insert("max-download-limit".into(), json!(v));
        }
        if let Some(v) = &opts.select_file {
            o.insert("select-file".into(), json!(v));
        }
        if t.status == "paused" {
            o.insert("pause".into(), json!("true"));
        }
        // per-task proxy: set only when a task choice or a rule applies, otherwise aria2's global --all-proxy is used.
        // An empty value makes aria2 connect directly for this task.
        if let Some(p) = self.ctx.cfg().download_proxy_for(&t.source, &t.kind, &opts.proxy) {
            if p.is_empty() || crate::config::is_aria2_proxy(&p) {
                o.insert("all-proxy".into(), json!(p));
            } else {
                tracing::warn!("task {id}: proxy {p} is not an HTTP proxy, ignored");
            }
        }
        let o = Value::Object(o);
        // uploaded .torrent / .metalink files are stored locally; metalink URLs go through addUri
        let uploaded = t.source.starts_with("file:");
        let gid = match t.kind.as_str() {
            "torrent" | "metalink" if uploaded => {
                let bytes = tokio::fs::read(self.torrent_file(id)).await.map_err(|e| RpcError::Other(e.to_string()))?;
                let b64 = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, bytes);
                if t.kind == "metalink" {
                    let v = self.aria2.call("aria2.addMetalink", vec![json!(b64), json!([]), o]).await?;
                    v.get(0).and_then(Value::as_str).unwrap_or_default().to_string()
                } else {
                    self.aria2
                        .call("aria2.addTorrent", vec![json!(b64), json!([]), o])
                        .await?
                        .as_str()
                        .unwrap_or_default()
                        .to_string()
                }
            }
            _ => {
                let mut uris = vec![t.source.clone()];
                uris.extend(opts.mirrors.iter().cloned());
                self.aria2
                    .call("aria2.addUri", vec![json!(uris), o])
                    .await?
                    .as_str()
                    .unwrap_or_default()
                    .to_string()
            }
        };
        sqlx::query("UPDATE tasks SET gid=?, status=CASE WHEN status='paused' THEN 'paused' ELSE 'queued' END, error=NULL WHERE id=?")
            .bind(&gid)
            .bind(id)
            .execute(&self.ctx.db)
            .await
            .map_err(|e| RpcError::Other(e.to_string()))?;
        Ok(())
    }

    pub async fn get(&self, id: i64) -> ApiResult<Task> {
        sqlx::query_as::<_, Task>("SELECT * FROM tasks WHERE id=?")
            .bind(id)
            .fetch_optional(&self.ctx.db)
            .await?
            .ok_or_else(|| AppError::NotFound(format!("task {id}")))
    }

    pub async fn list(&self, filter: &str) -> ApiResult<Vec<Task>> {
        let sql = match filter {
            "active" => format!("SELECT * FROM tasks WHERE status IN {ACTIVE_STATES} ORDER BY id DESC"),
            "finished" => "SELECT * FROM tasks WHERE status IN ('complete','organized') ORDER BY id DESC LIMIT 500".into(),
            "error" => "SELECT * FROM tasks WHERE status='error' ORDER BY id DESC LIMIT 500".into(),
            _ => "SELECT * FROM tasks ORDER BY id DESC LIMIT 1000".into(),
        };
        Ok(sqlx::query_as::<_, Task>(&sql).fetch_all(&self.ctx.db).await?)
    }

    pub fn live(&self) -> (Vec<Live>, Value) {
        (self.live.lock().unwrap().values().cloned().collect(), self.global.lock().unwrap().clone())
    }

    pub async fn pause(&self, id: i64) -> ApiResult<()> {
        let t = self.get(id).await?;
        if let Some(g) = &t.gid {
            match self.aria2.call("aria2.forcePause", vec![json!(g)]).await {
                Ok(_) | Err(RpcError::Rpc(_)) | Err(RpcError::Unavailable) => {}
                Err(e) => return Err(AppError::Internal(anyhow::anyhow!(e))),
            }
        }
        sqlx::query(&format!("UPDATE tasks SET status='paused' WHERE id=? AND status IN {ACTIVE_STATES}"))
            .bind(id)
            .execute(&self.ctx.db)
            .await?;
        Ok(())
    }

    pub async fn resume(&self, id: i64) -> ApiResult<()> {
        let t = self.get(id).await?;
        match t.status.as_str() {
            "error" => {
                sqlx::query("UPDATE tasks SET status='queued', gid=NULL, error=NULL, resubmits=0 WHERE id=?")
                    .bind(id)
                    .execute(&self.ctx.db)
                    .await?;
                self.submit(id).await;
            }
            "paused" => {
                sqlx::query("UPDATE tasks SET status='queued' WHERE id=?")
                    .bind(id)
                    .execute(&self.ctx.db)
                    .await?;
                if let Some(g) = &t.gid {
                    if let Err(RpcError::Rpc(_)) = self.aria2.call("aria2.unpause", vec![json!(g)]).await {
                        // gid unknown to aria2 (lost session) -> resubmit, aria2 continues from .aria2 control file
                        sqlx::query("UPDATE tasks SET gid=NULL WHERE id=?").bind(id).execute(&self.ctx.db).await?;
                        self.submit(id).await;
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }

    pub async fn remove(&self, id: i64, delete_files: bool) -> ApiResult<()> {
        let t = self.get(id).await?;
        if let Some(g) = &t.gid {
            let _ = self.aria2.call("aria2.forceRemove", vec![json!(g)]).await;
            tokio::time::sleep(Duration::from_millis(300)).await;
            let _ = self.aria2.call("aria2.removeDownloadResult", vec![json!(g)]).await;
        }
        sqlx::query("DELETE FROM tasks WHERE id=?").bind(id).execute(&self.ctx.db).await?;
        self.live.lock().unwrap().remove(&id);
        let _ = tokio::fs::remove_file(self.torrent_file(id)).await;
        let dir = self.task_dir(id);
        // unfinished downloads are worthless partial data; finished-but-unorganized ones are kept unless asked
        if delete_files || !matches!(t.status.as_str(), "complete" | "organized") {
            let _ = tokio::fs::remove_dir_all(&dir).await;
        }
        Ok(())
    }

    pub async fn files(&self, id: i64) -> ApiResult<Value> {
        let t = self.get(id).await?;
        let gid = t.gid.ok_or_else(|| AppError::NotFound("task not submitted".into()))?;
        let v = self.aria2.call("aria2.getFiles", vec![json!(gid)]).await.map_err(rpc_err)?;
        Ok(v)
    }

    pub async fn peers(&self, id: i64) -> ApiResult<Value> {
        let t = self.get(id).await?;
        let gid = t.gid.ok_or_else(|| AppError::NotFound("task not submitted".into()))?;
        let v = self
            .aria2
            .call(
                "aria2.tellStatus",
                vec![
                    json!(gid),
                    json!(["numPieces", "pieceLength", "bitfield", "connections", "infoHash", "numSeeders"]),
                ],
            )
            .await
            .map_err(rpc_err)?;
        let peers = if t.kind == "magnet" || t.kind == "torrent" {
            self.aria2.call("aria2.getPeers", vec![json!(gid)]).await.unwrap_or(json!([]))
        } else {
            self.aria2.call("aria2.getServers", vec![json!(gid)]).await.unwrap_or(json!([]))
        };
        Ok(json!({ "status": v, "peers": peers }))
    }

    pub async fn select_files(&self, id: i64, select: &str) -> ApiResult<()> {
        let t = self.get(id).await?;
        let gid = t.gid.ok_or_else(|| AppError::NotFound("task not submitted".into()))?;
        self.aria2
            .call("aria2.changeOption", vec![json!(gid), json!({ "select-file": select })])
            .await
            .map_err(rpc_err)?;
        let mut opts: AddOptions = serde_json::from_str(&t.options).unwrap_or_default();
        opts.select_file = Some(select.into());
        sqlx::query("UPDATE tasks SET options=? WHERE id=?")
            .bind(serde_json::to_string(&opts).unwrap())
            .bind(id)
            .execute(&self.ctx.db)
            .await?;
        Ok(())
    }

    pub async fn set_task_limit(&self, id: i64, limit: &str) -> ApiResult<()> {
        let t = self.get(id).await?;
        let gid = t.gid.ok_or_else(|| AppError::NotFound("task not submitted".into()))?;
        self.aria2
            .call("aria2.changeOption", vec![json!(gid), json!({ "max-download-limit": limit })])
            .await
            .map_err(rpc_err)?;
        Ok(())
    }

    pub async fn apply_global(&self) {
        let c = self.ctx.cfg().aria2;
        let _ = self
            .aria2
            .call(
                "aria2.changeGlobalOption",
                vec![json!({
                    "max-overall-download-limit": c.max_download_limit,
                    "max-overall-upload-limit": c.max_upload_limit,
                    "max-concurrent-downloads": c.max_concurrent.to_string(),
                })],
            )
            .await;
    }

    pub async fn pause_all(&self) -> ApiResult<()> {
        self.aria2.call("aria2.forcePauseAll", vec![]).await.map_err(rpc_err)?;
        sqlx::query("UPDATE tasks SET status='paused' WHERE status IN ('queued','active')")
            .execute(&self.ctx.db)
            .await?;
        Ok(())
    }

    pub async fn resume_all(&self) -> ApiResult<()> {
        self.aria2.call("aria2.unpauseAll", vec![]).await.map_err(rpc_err)?;
        sqlx::query("UPDATE tasks SET status='queued' WHERE status='paused'")
            .execute(&self.ctx.db)
            .await?;
        Ok(())
    }

    /// One reconciliation round between the DB (source of truth) and aria2.
    async fn poll(&self) -> anyhow::Result<()> {
        if !self.aria2.is_up() {
            return Ok(());
        }
        // tasks that never reached aria2 (added while it was down / lost after a crash)
        let pending: Vec<(i64,)> = sqlx::query_as("SELECT id FROM tasks WHERE gid IS NULL AND status IN ('queued','paused')")
            .fetch_all(&self.ctx.db)
            .await?;
        for (id,) in pending {
            self.submit(id).await;
        }
        let tasks = sqlx::query_as::<_, Task>(&format!("SELECT * FROM tasks WHERE gid IS NOT NULL AND status IN {ACTIVE_STATES}"))
            .fetch_all(&self.ctx.db)
            .await?;
        let keys = json!([
            "gid",
            "status",
            "totalLength",
            "completedLength",
            "downloadSpeed",
            "uploadSpeed",
            "connections",
            "numSeeders",
            "seeder",
            "errorCode",
            "errorMessage",
            "followedBy",
            "bittorrent"
        ]);
        let calls: Vec<Value> = tasks
            .iter()
            .map(|t| json!({"methodName": "aria2.tellStatus", "params": [t.gid, keys]}))
            .collect();
        let results = if calls.is_empty() { vec![] } else { self.aria2.multicall(calls).await? };
        let mut live = HashMap::new();
        for (t, r) in tasks.iter().zip(results) {
            self.reconcile(t, r, &mut live).await;
        }
        if let Ok(g) = self.aria2.call("aria2.getGlobalStat", vec![]).await {
            *self.global.lock().unwrap() = g;
        }
        let list: Vec<Live> = live.values().cloned().collect();
        *self.live.lock().unwrap() = live;
        if self.ctx.events.receiver_count() > 0 {
            self.ctx.emit(Event::Tasks {
                tasks: serde_json::to_value(list)?,
                global: self.global.lock().unwrap().clone(),
            });
        }
        Ok(())
    }

    async fn reconcile(&self, t: &Task, r: Result<Value, String>, live: &mut HashMap<i64, Live>) {
        let db = &self.ctx.db;
        let s = match r {
            Ok(s) => s,
            Err(_) => {
                // aria2 no longer knows this gid (session lost): resubmit; .aria2 control files make it resume
                if t.resubmits < 3 {
                    let _ = sqlx::query(
                        "UPDATE tasks SET gid=NULL, resubmits=resubmits+1, status=CASE WHEN status='paused' THEN 'paused' ELSE 'queued' END WHERE id=?",
                    )
                    .bind(t.id)
                    .execute(db)
                    .await;
                } else {
                    let _ = sqlx::query("UPDATE tasks SET status='error', error='lost by download engine' WHERE id=?")
                        .bind(t.id)
                        .execute(db)
                        .await;
                }
                return;
            }
        };
        let num = |k: &str| s.get(k).and_then(Value::as_str).and_then(|v| v.parse::<i64>().ok()).unwrap_or(0);
        let a_status = s.get("status").and_then(Value::as_str).unwrap_or("");
        let seeder = s.get("seeder").and_then(Value::as_str) == Some("true");
        let bt_name = s.pointer("/bittorrent/info/name").and_then(Value::as_str).map(str::to_string);
        let mut name = t.name.clone();
        if let Some(n) = bt_name {
            name = n;
        } else if t.kind != "magnet" && name.is_empty() {
            if let Ok(f) = self.aria2.call("aria2.getFiles", vec![json!(t.gid)]).await {
                if let Some(p) = f.pointer("/0/path").and_then(Value::as_str) {
                    name = std::path::Path::new(p)
                        .file_name()
                        .map(|x| x.to_string_lossy().into_owned())
                        .unwrap_or_default();
                }
            }
        }
        let (total, completed) = (num("totalLength"), num("completedLength"));
        let followed = s.get("followedBy").and_then(|v| v.get(0)).and_then(Value::as_str).map(str::to_string);
        let move_mode = self.ctx.cfg().organize.move_mode;
        let mut status = match a_status {
            "active" if seeder => "seeding",
            "active" => "active",
            "waiting" => "queued",
            "paused" => "paused",
            "complete" => "complete",
            "error" => "error",
            "removed" => "error",
            _ => t.status.as_str(),
        }
        .to_string();
        if status == "complete" {
            if let Some(f) = followed {
                // magnet metadata / torrent file finished -> follow the real download
                let _ = sqlx::query("UPDATE tasks SET gid=? WHERE id=?").bind(&f).bind(t.id).execute(db).await;
                let _ = self.aria2.call("aria2.removeDownloadResult", vec![json!(t.gid)]).await;
                return;
            }
        }
        let finish_now = status == "complete" || (status == "seeding" && move_mode != "move");
        if finish_now {
            status = "complete".into();
        }
        let error = if status == "error" {
            Some(format!(
                "{} (code {})",
                s.get("errorMessage").and_then(Value::as_str).unwrap_or("download failed"),
                s.get("errorCode").and_then(Value::as_str).unwrap_or("?")
            ))
        } else {
            None
        };
        if status != t.status || total != t.total || completed != t.completed || name != t.name {
            let _ = sqlx::query("UPDATE tasks SET status=?, total=?, completed=?, name=?, error=COALESCE(?, error) WHERE id=?")
                .bind(&status)
                .bind(total)
                .bind(if finish_now { total.max(completed) } else { completed })
                .bind(&name)
                .bind(&error)
                .bind(t.id)
                .execute(db)
                .await;
        }
        if finish_now {
            let dir = self.task_dir(t.id);
            let _ = sqlx::query("UPDATE tasks SET finished_at=?, content_path=? WHERE id=?")
                .bind(util::now())
                .bind(dir.to_string_lossy().to_string())
                .bind(t.id)
                .execute(db)
                .await;
            if a_status == "complete" {
                let _ = self.aria2.call("aria2.removeDownloadResult", vec![json!(t.gid)]).await;
            }
            tracing::info!("task {} finished: {}", t.id, name);
            self.ctx.emit(Event::TaskFinished { id: t.id, name: name.clone() });
            let save_dir = serde_json::from_str::<AddOptions>(&t.options).ok().is_some_and(|o| o.save_dir().is_some());
            if save_dir || (t.auto_organize && self.ctx.cfg().organize.auto) {
                let _ = self.finished_tx.send(t.id);
            }
            return;
        }
        if status == "error" {
            let _ = self.aria2.call("aria2.removeDownloadResult", vec![json!(t.gid)]).await;
            return;
        }
        live.insert(
            t.id,
            Live {
                id: t.id,
                status,
                total,
                completed,
                speed: num("downloadSpeed"),
                upload_speed: num("uploadSpeed"),
                connections: num("connections"),
                seeders: num("numSeeders"),
                name,
            },
        );
    }
}

fn rpc_err(e: RpcError) -> AppError {
    match e {
        RpcError::Unavailable => AppError::Unavailable("download engine (aria2) is not running".into()),
        RpcError::Rpc(m) => AppError::bad(m),
        RpcError::Other(m) => AppError::Internal(anyhow::anyhow!(m)),
    }
}
