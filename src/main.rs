use clap::{Parser, Subcommand};
use std::path::PathBuf;

#[derive(Parser)]
#[command(name = "reshub", version, about = "ResHub - search, download, organize and stream your resources")]
struct Cli {
    /// Config file (created with defaults if missing)
    #[arg(short, long, env = "RESHUB_CONFIG", default_value = "reshub.toml")]
    config: PathBuf,
    #[command(subcommand)]
    cmd: Option<Cmd>,
}

#[derive(Subcommand)]
enum Cmd {
    /// Run the server (default)
    Serve,
    /// Set a user's password (creates the user if needed)
    Passwd {
        user: String,
        password: String,
        #[arg(long, default_value = "admin")]
        role: String,
    },
    /// Print a service definition for systemd (linux), launchd (macos) or sc.exe (windows)
    Service,
}

fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info,sqlx=warn,libunftp=warn,tower_http=warn,hyper=warn".into()),
        )
        .init();
    let cfg_path = if cli.config.is_absolute() {
        cli.config.clone()
    } else {
        std::env::current_dir()?.join(&cli.config)
    };
    let threads = {
        let c = reshub::config::load(&cfg_path)?.effective();
        let n = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(2);
        if c.server.worker_threads > 0 {
            c.server.worker_threads
        } else {
            n.min(4)
        }
    };
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(threads)
        .max_blocking_threads(32)
        .enable_all()
        .build()?;
    rt.block_on(async move {
        match cli.cmd.unwrap_or(Cmd::Serve) {
            Cmd::Serve => serve(cfg_path).await,
            Cmd::Passwd { user, password, role } => {
                let app = reshub::build(&cfg_path, false).await?;
                reshub::auth::set_password(&app.state.ctx.db, &user, &password, &role).await?;
                println!("password for {user} updated");
                Ok(())
            }
            Cmd::Service => {
                print_service(&cfg_path);
                Ok(())
            }
        }
    })
}

async fn serve(cfg_path: PathBuf) -> anyhow::Result<()> {
    let app = reshub::build(&cfg_path, true).await?;
    let st = app.state.clone();
    let listen = st.ctx.cfg().server.listen;
    let router = reshub::server::router(app.state);
    let listener = tokio::net::TcpListener::bind(&listen)
        .await
        .map_err(|e| anyhow::anyhow!("bind {listen}: {e}"))?;
    tracing::info!(
        "ResHub {} listening on http://{listen}  (library: {}, data: {})",
        env!("CARGO_PKG_VERSION"),
        st.ctx.root.display(),
        st.ctx.data_dir.display()
    );
    let dl = st.dl.clone();
    axum::serve(listener, router)
        .with_graceful_shutdown(async move {
            shutdown_signal().await;
            tracing::info!("shutting down, saving download session");
            dl.aria2.shutdown().await;
        })
        .await?;
    Ok(())
}

async fn shutdown_signal() {
    let ctrl_c = tokio::signal::ctrl_c();
    #[cfg(unix)]
    {
        let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).expect("signal");
        tokio::select! { _ = ctrl_c => {}, _ = term.recv() => {} }
    }
    #[cfg(not(unix))]
    {
        let _ = ctrl_c.await;
    }
}

fn print_service(cfg: &std::path::Path) {
    let exe = std::env::current_exe().unwrap_or_else(|_| "reshub".into());
    let dir = cfg.parent().unwrap_or(std::path::Path::new("."));
    if cfg!(target_os = "macos") {
        println!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!-- save as ~/Library/LaunchAgents/com.reshub.plist, then: launchctl load -w ~/Library/LaunchAgents/com.reshub.plist -->
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>Label</key><string>com.reshub</string>
  <key>ProgramArguments</key><array><string>{}</string><string>--config</string><string>{}</string></array>
  <key>WorkingDirectory</key><string>{}</string>
  <key>RunAtLoad</key><true/><key>KeepAlive</key><true/>
  <key>StandardErrorPath</key><string>{}/reshub.log</string>
</dict></plist>"#,
            exe.display(),
            cfg.display(),
            dir.display(),
            dir.display()
        );
    } else if cfg!(windows) {
        println!(
            "sc.exe create ResHub binPath= \"\\\"{}\\\" --config \\\"{}\\\"\" start= auto",
            exe.display(),
            cfg.display()
        );
        println!(
            "rem or use NSSM / WinSW for log handling: nssm install ResHub \"{}\" --config \"{}\"",
            exe.display(),
            cfg.display()
        );
    } else {
        println!(
            "# save as /etc/systemd/system/reshub.service, then: systemctl enable --now reshub\n[Unit]\nDescription=ResHub\nAfter=network-online.target\n\n[Service]\nExecStart={} --config {}\nWorkingDirectory={}\nRestart=on-failure\nUser=reshub\nLimitNOFILE=65536\n\n[Install]\nWantedBy=multi-user.target",
            exe.display(),
            cfg.display(),
            dir.display()
        );
    }
}
