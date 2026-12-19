//! SMB sharing by delegating to the operating system: Samba smbd on Linux/BSD,
//! the built-in file sharing service on macOS and Windows.
use crate::ctx::Ctx;
use crate::util;
use serde::Serialize;
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, Serialize, Default)]
pub struct SmbStatus {
    pub enabled: bool,
    pub running: bool,
    pub backend: String,
    pub message: String,
    pub url: String,
}

pub struct Smb {
    ctx: Arc<Ctx>,
    pub status: Mutex<SmbStatus>,
}

impl Smb {
    pub fn new(ctx: Arc<Ctx>) -> Arc<Self> {
        Arc::new(Self {
            ctx,
            status: Mutex::new(SmbStatus::default()),
        })
    }

    pub fn status(&self) -> SmbStatus {
        self.status.lock().unwrap().clone()
    }

    fn set(&self, s: SmbStatus) {
        if !s.message.is_empty() {
            tracing::info!("smb: {}", s.message);
        }
        *self.status.lock().unwrap() = s;
    }

    pub fn start(self: &Arc<Self>) {
        let me = self.clone();
        tokio::spawn(async move { me.run().await });
    }

    async fn run(&self) {
        let cfg = self.ctx.cfg().share.smb;
        if !cfg.enabled {
            self.set(SmbStatus {
                backend: backend_name().into(),
                message: "disabled".into(),
                ..Default::default()
            });
            return;
        }
        let root = self.ctx.root.to_string_lossy().to_string();
        let share = util::sanitize_name(&cfg.share_name).replace(' ', "_");
        if cfg!(target_os = "macos") {
            // macOS: sharing -a <path> -S <name> -s 001 (SMB only). Requires admin rights.
            let out = tokio::process::Command::new("/usr/sbin/sharing")
                .args(["-a", &root, "-S", &share, "-s", "001", "-g", if cfg.guest { "001" } else { "000" }])
                .output()
                .await;
            let msg = match &out {
                Ok(o) if o.status.success() => "shared via macOS File Sharing (enable it in System Settings > General > Sharing)".to_string(),
                Ok(o) => {
                    let e = String::from_utf8_lossy(&o.stderr).to_string();
                    if e.contains("already exists") || e.contains("exists") {
                        "already shared via macOS File Sharing".into()
                    } else {
                        format!("macOS sharing failed (needs admin): {}", e.trim())
                    }
                }
                Err(e) => format!("macOS sharing unavailable: {e}"),
            };
            let ok = out.map(|o| o.status.success()).unwrap_or(false) || msg.contains("already");
            self.set(SmbStatus {
                enabled: true,
                running: ok,
                backend: "macos-sharing".into(),
                url: format!("smb://<host>/{share}"),
                message: msg,
            });
            return;
        }
        if cfg!(windows) {
            let grant = if cfg.guest { "Everyone,READ" } else { "Users,READ" };
            let out = tokio::process::Command::new("net")
                .args(["share", &format!("{share}={root}"), &format!("/GRANT:{grant}")])
                .output()
                .await;
            let (ok, msg) = match out {
                Ok(o) if o.status.success() => (true, "shared via Windows file sharing".to_string()),
                Ok(o) => {
                    let e = String::from_utf8_lossy(&o.stdout).to_string() + &String::from_utf8_lossy(&o.stderr);
                    (e.contains("2118"), format!("net share: {}", e.trim()))
                }
                Err(e) => (false, format!("net share unavailable: {e}")),
            };
            self.set(SmbStatus {
                enabled: true,
                running: ok,
                backend: "windows-share".into(),
                url: format!("\\\\<host>\\{share}"),
                message: msg,
            });
            return;
        }
        // Linux & others: run our own smbd instance with a generated config
        let Some(smbd) = util::find_binary(&cfg.smbd_path, "smbd") else {
            self.set(SmbStatus {
                enabled: true,
                running: false,
                backend: "samba".into(),
                message: "smbd not found; install samba (apt install samba / apk add samba)".into(),
                ..Default::default()
            });
            return;
        };
        let dir = self.ctx.data_dir.join("samba");
        for d in ["", "lock", "state", "cache", "pid", "private", "log"] {
            let _ = std::fs::create_dir_all(dir.join(d));
        }
        let conf = smb_conf(&dir, &root, &share, cfg.port, cfg.guest);
        let conf_path = dir.join("smb.conf");
        if let Err(e) = std::fs::write(&conf_path, conf) {
            self.set(SmbStatus {
                enabled: true,
                backend: "samba".into(),
                message: format!("write smb.conf: {e}"),
                ..Default::default()
            });
            return;
        }
        let mut backoff = 2;
        loop {
            let child = util::command(&smbd)
                .args(["--foreground", "--no-process-group", "--debug-stdout", "-s"])
                .arg(&conf_path)
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::piped())
                .spawn();
            match child {
                Ok(mut c) => {
                    self.set(SmbStatus {
                        enabled: true,
                        running: true,
                        backend: "samba".into(),
                        url: format!("smb://<host>/{share}"),
                        message: format!("smbd running on port {}", cfg.port),
                    });
                    let out = c.wait_with_output_tail().await;
                    self.set(SmbStatus {
                        enabled: true,
                        running: false,
                        backend: "samba".into(),
                        message: format!("smbd exited: {out}"),
                        ..Default::default()
                    });
                }
                Err(e) => {
                    self.set(SmbStatus {
                        enabled: true,
                        running: false,
                        backend: "samba".into(),
                        message: format!("start smbd: {e}"),
                        ..Default::default()
                    });
                }
            }
            tokio::time::sleep(std::time::Duration::from_secs(backoff)).await;
            backoff = (backoff * 2).min(300);
        }
    }
}

trait WaitTail {
    async fn wait_with_output_tail(&mut self) -> String;
}

impl WaitTail for tokio::process::Child {
    async fn wait_with_output_tail(&mut self) -> String {
        use tokio::io::AsyncReadExt;
        let mut buf = String::new();
        if let Some(mut e) = self.stderr.take() {
            let _ = e.read_to_string(&mut buf).await;
        }
        let st = self.wait().await.map(|s| s.to_string()).unwrap_or_default();
        let tail: String = buf.lines().rev().take(3).collect::<Vec<_>>().join(" | ");
        format!("{st} {tail}")
    }
}

fn backend_name() -> &'static str {
    if cfg!(target_os = "macos") {
        "macos-sharing"
    } else if cfg!(windows) {
        "windows-share"
    } else {
        "samba"
    }
}

pub fn smb_conf(dir: &std::path::Path, root: &str, share: &str, port: u16, guest: bool) -> String {
    let d = dir.display();
    format!(
        "[global]\n  server role = standalone server\n  smb ports = {port}\n  workgroup = WORKGROUP\n  server string = ResHub\n  \
lock directory = {d}/lock\n  state directory = {d}/state\n  cache directory = {d}/cache\n  pid directory = {d}/pid\n  private dir = {d}/private\n  \
log file = {d}/log/smbd.log\n  max log size = 1000\n  disable spoolss = yes\n  load printers = no\n  printing = bsd\n  printcap name = /dev/null\n  \
map to guest = Bad User\n  server min protocol = SMB2\n  vfs objects = fruit streams_xattr\n  fruit:metadata = stream\n\n\
[{share}]\n  path = {root}\n  browseable = yes\n  read only = yes\n  guest ok = {g}\n  follow symlinks = no\n",
        g = if guest { "yes" } else { "no" }
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn conf() {
        let c = super::smb_conf(std::path::Path::new("/d"), "/lib", "ResHub", 4445, true);
        assert!(c.contains("[ResHub]"));
        assert!(c.contains("path = /lib"));
        assert!(c.contains("smb ports = 4445"));
        assert!(c.contains("guest ok = yes"));
    }
}
