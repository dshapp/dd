use crate::ctx::Ctx;
use crate::util;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::Notify;

#[derive(Debug, thiserror::Error)]
pub enum RpcError {
    #[error("aria2 is not running")]
    Unavailable,
    #[error("{0}")]
    Rpc(String),
    #[error("{0}")]
    Other(String),
}

#[derive(Clone)]
struct Endpoint {
    url: String,
    secret: String,
}

/// Supervises an aria2c child process and talks to it over JSON-RPC.
pub struct Aria2 {
    ctx: Arc<Ctx>,
    ep: Mutex<Option<Endpoint>>,
    up: AtomicBool,
    restart: Notify,
    client: reqwest::Client,
    pub version: Mutex<Option<String>>,
    pub binary: Mutex<Option<PathBuf>>,
    pub last_error: Mutex<Option<String>>,
}

impl Aria2 {
    pub fn new(ctx: Arc<Ctx>) -> Arc<Self> {
        let client = reqwest::Client::builder().no_proxy().timeout(Duration::from_secs(30)).build().unwrap();
        Arc::new(Self {
            ctx,
            ep: Mutex::new(None),
            up: AtomicBool::new(false),
            restart: Notify::new(),
            client,
            version: Mutex::new(None),
            binary: Mutex::new(None),
            last_error: Mutex::new(None),
        })
    }

    pub fn is_up(&self) -> bool {
        self.up.load(Ordering::Relaxed)
    }

    /// Ask the supervisor to restart aria2 (e.g. after settings changed).
    pub fn restart(&self) {
        self.restart.notify_one();
    }

    pub fn supervise(self: Arc<Self>) {
        tokio::spawn(async move {
            let mut backoff = 1u64;
            loop {
                let cfg = self.ctx.cfg().aria2;
                let Some(bin) = util::find_binary(&cfg.path, "aria2c") else {
                    *self.last_error.lock().unwrap() = Some("aria2c not found; install aria2 or set [aria2].path".into());
                    tracing::warn!("aria2c not found; downloads disabled. Retrying in 30s");
                    tokio::time::sleep(Duration::from_secs(30)).await;
                    continue;
                };
                *self.binary.lock().unwrap() = Some(bin.clone());
                let started = std::time::Instant::now();
                match self.run_once(&bin).await {
                    Ok(()) => tracing::info!("aria2 stopped"),
                    Err(e) => {
                        tracing::error!("aria2: {e:#}");
                        *self.last_error.lock().unwrap() = Some(format!("{e:#}"));
                    }
                }
                self.up.store(false, Ordering::Relaxed);
                *self.ep.lock().unwrap() = None;
                if started.elapsed() > Duration::from_secs(60) {
                    backoff = 1;
                }
                tokio::time::sleep(Duration::from_secs(backoff)).await;
                backoff = (backoff * 2).min(60);
            }
        });
    }

    fn args(&self, port: u16, secret: &str) -> Vec<String> {
        let c = self.ctx.cfg().aria2;
        let data = &self.ctx.data_dir;
        let session = data.join("aria2.session");
        if !session.exists() {
            let _ = std::fs::write(&session, "");
        }
        let alloc = match c.file_allocation.as_str() {
            "auto" | "" => {
                if cfg!(target_os = "linux") {
                    "falloc"
                } else {
                    "none"
                }
            }
            x => x,
        };
        let mut a = vec![
            "--enable-rpc=true".to_string(),
            "--rpc-listen-all=false".into(),
            format!("--rpc-listen-port={port}"),
            format!("--rpc-secret={secret}"),
            "--rpc-max-request-size=64M".into(),
            format!("--dir={}", self.ctx.incoming.display()),
            format!("--input-file={}", session.display()),
            format!("--save-session={}", session.display()),
            "--save-session-interval=15".into(),
            "--continue=true".into(),
            "--always-resume=false".into(),
            "--max-resume-failure-tries=5".into(),
            format!("--max-concurrent-downloads={}", c.max_concurrent.max(1)),
            format!("--split={}", c.split.clamp(1, 64)),
            format!("--max-connection-per-server={}", c.max_connection_per_server.clamp(1, 16)),
            format!("--min-split-size={}", c.min_split_size),
            "--piece-length=1M".into(),
            "--lowest-speed-limit=0".into(),
            "--max-tries=10".into(),
            "--retry-wait=5".into(),
            "--connect-timeout=30".into(),
            "--timeout=60".into(),
            format!("--file-allocation={alloc}"),
            format!("--disk-cache={}", c.disk_cache),
            "--follow-torrent=mem".into(),
            "--follow-metalink=mem".into(),
            "--auto-file-renaming=true".into(),
            "--allow-overwrite=false".into(),
            "--content-disposition-default-utf8=true".into(),
            "--remote-time=true".into(),
            "--check-certificate=true".into(),
            format!("--max-overall-download-limit={}", c.max_download_limit),
            format!("--max-overall-upload-limit={}", c.max_upload_limit),
            format!("--user-agent={}", c.user_agent),
            // BitTorrent
            "--enable-dht=true".into(),
            "--enable-dht6=false".into(),
            format!("--dht-file-path={}", data.join("dht.dat").display()),
            "--bt-enable-lpd=true".into(),
            "--enable-peer-exchange=true".into(),
            "--bt-max-peers=128".into(),
            "--bt-request-peer-speed-limit=10M".into(),
            "--bt-save-metadata=false".into(),
            "--rpc-save-upload-metadata=false".into(),
            "--bt-remove-unselected-file=true".into(),
            "--bt-detach-seed-only=true".into(),
            format!("--seed-ratio={}", c.seed_ratio),
            format!("--seed-time={}", c.seed_time_min),
            format!("--listen-port={}", c.bt_listen_port),
            format!("--dht-listen-port={}", c.bt_listen_port),
            format!("--log={}", data.join("aria2.log").display()),
            "--log-level=warn".into(),
            "--console-log-level=error".into(),
            "--summary-interval=0".into(),
            "--quiet=true".into(),
            format!("--stop-with-process={}", std::process::id()),
        ];
        if !c.bt_trackers.is_empty() {
            a.push(format!("--bt-tracker={}", c.bt_trackers.join(",")));
        }
        let proxy = self.ctx.cfg().download_default_proxy();
        if !proxy.is_empty() {
            if crate::config::is_aria2_proxy(&proxy) {
                a.push(format!("--all-proxy={proxy}"));
            } else {
                tracing::warn!("download proxy {proxy} is not an HTTP proxy; aria2 only supports http:// proxies, ignored");
            }
        }
        if cfg!(windows) {
            a.push("--disable-ipv6=true".into());
        }
        a.extend(c.extra_args.iter().cloned());
        a
    }

    async fn run_once(&self, bin: &std::path::Path) -> anyhow::Result<()> {
        let cfg_port = self.ctx.cfg().aria2.rpc_port;
        let port = if cfg_port != 0 { cfg_port } else { free_port()? };
        let secret = util::random_hex(16);
        // truncate log so it does not grow forever
        let _ = std::fs::write(self.ctx.data_dir.join("aria2.log"), "");
        let mut child = util::command(bin)
            .args(self.args(port, &secret))
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::piped())
            .spawn()?;
        let ep = Endpoint {
            url: format!("http://127.0.0.1:{port}/jsonrpc"),
            secret,
        };
        // wait for RPC to come up
        let mut ok = false;
        for _ in 0..50 {
            if let Some(status) = child.try_wait()? {
                let mut err = String::new();
                if let Some(mut e) = child.stderr.take() {
                    use tokio::io::AsyncReadExt;
                    let _ = e.read_to_string(&mut err).await;
                }
                anyhow::bail!("aria2 exited during startup ({status}): {}", err.trim());
            }
            if let Ok(v) = self.raw_call(&ep, "aria2.getVersion", vec![]).await {
                *self.version.lock().unwrap() = v.get("version").and_then(Value::as_str).map(str::to_string);
                ok = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        if !ok {
            anyhow::bail!("aria2 RPC did not become ready");
        }
        tracing::info!("aria2 {} running on 127.0.0.1:{port}", self.version.lock().unwrap().clone().unwrap_or_default());
        *self.ep.lock().unwrap() = Some(ep.clone());
        *self.last_error.lock().unwrap() = None;
        self.up.store(true, Ordering::Relaxed);
        tokio::select! {
            r = child.wait() => {
                anyhow::bail!("aria2 exited unexpectedly: {:?}", r?);
            }
            _ = self.restart.notified() => {
                tracing::info!("restarting aria2");
                self.up.store(false, Ordering::Relaxed);
                let _ = self.raw_call(&ep, "aria2.saveSession", vec![]).await;
                let _ = self.raw_call(&ep, "aria2.shutdown", vec![]).await;
                if tokio::time::timeout(Duration::from_secs(10), child.wait()).await.is_err() {
                    let _ = child.kill().await;
                }
            }
        }
        Ok(())
    }

    pub async fn shutdown(&self) {
        let ep = self.ep.lock().unwrap().clone();
        if let Some(ep) = ep {
            let _ = self.raw_call(&ep, "aria2.saveSession", vec![]).await;
            let _ = self.raw_call(&ep, "aria2.shutdown", vec![]).await;
        }
    }

    async fn raw_call(&self, ep: &Endpoint, method: &str, params: Vec<Value>) -> Result<Value, RpcError> {
        let mut p = vec![json!(format!("token:{}", ep.secret))];
        p.extend(params);
        let body = json!({"jsonrpc": "2.0", "id": "rh", "method": method, "params": p});
        let r = self.client.post(&ep.url).json(&body).send().await.map_err(|_| RpcError::Unavailable)?;
        let v: Value = r.json().await.map_err(|e| RpcError::Other(e.to_string()))?;
        if let Some(e) = v.get("error") {
            return Err(RpcError::Rpc(e.get("message").and_then(Value::as_str).unwrap_or("rpc error").to_string()));
        }
        Ok(v.get("result").cloned().unwrap_or(Value::Null))
    }

    pub async fn call(&self, method: &str, params: Vec<Value>) -> Result<Value, RpcError> {
        let ep = self.ep.lock().unwrap().clone().ok_or(RpcError::Unavailable)?;
        self.raw_call(&ep, method, params).await
    }

    /// system.multicall; per-call results are Ok(value) or Err(message).
    pub async fn multicall(&self, calls: Vec<Value>) -> Result<Vec<Result<Value, String>>, RpcError> {
        let ep = self.ep.lock().unwrap().clone().ok_or(RpcError::Unavailable)?;
        let token = format!("token:{}", ep.secret);
        let calls: Vec<Value> = calls
            .into_iter()
            .map(|mut c| {
                if let Some(arr) = c.get_mut("params").and_then(Value::as_array_mut) {
                    arr.insert(0, json!(token));
                }
                c
            })
            .collect();
        let body = json!({"jsonrpc": "2.0", "id": "rh", "method": "system.multicall", "params": [calls]});
        let r = self.client.post(&ep.url).json(&body).send().await.map_err(|_| RpcError::Unavailable)?;
        let v: Value = r.json().await.map_err(|e| RpcError::Other(e.to_string()))?;
        if let Some(e) = v.get("error") {
            return Err(RpcError::Rpc(e.to_string()));
        }
        let arr = v.get("result").and_then(Value::as_array).cloned().unwrap_or_default();
        Ok(arr
            .into_iter()
            .map(|x| match x {
                Value::Array(mut a) if !a.is_empty() => Ok(a.remove(0)),
                other => Err(other.get("message").and_then(Value::as_str).unwrap_or("error").to_string()),
            })
            .collect())
    }
}

fn free_port() -> std::io::Result<u16> {
    let l = std::net::TcpListener::bind("127.0.0.1:0")?;
    Ok(l.local_addr()?.port())
}
