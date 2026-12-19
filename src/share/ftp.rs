use crate::ctx::Ctx;
use async_trait::async_trait;
use libunftp::auth::{AuthenticationError, Authenticator, Credentials, UserDetail};
use libunftp::storage::{Error, ErrorKind, Fileinfo, Metadata, Result, StorageBackend};
use std::fmt::{Debug, Display, Formatter};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use unftp_sbe_fs::Filesystem;

#[derive(Debug, Clone)]
pub struct FtpUser {
    pub name: String,
    pub admin: bool,
}

impl Display for FtpUser {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.name)
    }
}
impl UserDetail for FtpUser {}

pub struct DbAuth {
    ctx: Arc<Ctx>,
}

impl Debug for DbAuth {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        f.write_str("DbAuth")
    }
}

#[async_trait]
impl Authenticator<FtpUser> for DbAuth {
    async fn authenticate(&self, username: &str, creds: &Credentials) -> std::result::Result<FtpUser, AuthenticationError> {
        let pw = creds.password.clone().unwrap_or_default();
        match self.ctx.auth.login(&self.ctx.db, username, &pw).await {
            Some(role) => Ok(FtpUser {
                name: username.into(),
                admin: role == "admin",
            }),
            None => Err(AuthenticationError::BadPassword),
        }
    }
}

/// Filesystem storage that denies writes to non-admin users.
pub struct Storage {
    inner: Filesystem,
    ctx: Arc<Ctx>,
}

impl Debug for Storage {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        f.write_str("ReshubFtpStorage")
    }
}

fn deny() -> Error {
    Error::from(ErrorKind::PermissionDenied)
}

#[async_trait]
impl StorageBackend<FtpUser> for Storage {
    type Metadata = <Filesystem as StorageBackend<FtpUser>>::Metadata;

    fn supported_features(&self) -> u32 {
        StorageBackend::<FtpUser>::supported_features(&self.inner)
    }
    async fn metadata<P: AsRef<Path> + Send + Debug>(&self, u: &FtpUser, path: P) -> Result<Self::Metadata> {
        self.inner.metadata(u, path).await
    }
    async fn list<P: AsRef<Path> + Send + Debug>(&self, u: &FtpUser, path: P) -> Result<Vec<Fileinfo<PathBuf, Self::Metadata>>>
    where
        Self::Metadata: Metadata,
    {
        self.inner.list(u, path).await
    }
    async fn get<P: AsRef<Path> + Send + Debug>(&self, u: &FtpUser, path: P, start: u64) -> Result<Box<dyn tokio::io::AsyncRead + Send + Sync + Unpin>> {
        self.inner.get(u, path, start).await
    }
    async fn put<P: AsRef<Path> + Send + Debug, R: tokio::io::AsyncRead + Send + Sync + Unpin + 'static>(
        &self,
        u: &FtpUser,
        input: R,
        path: P,
        start: u64,
    ) -> Result<u64> {
        if !u.admin {
            return Err(deny());
        }
        let r = self.inner.put(u, input, path, start).await;
        self.ctx.emit(crate::ctx::Event::LibraryChanged);
        r
    }
    async fn del<P: AsRef<Path> + Send + Debug>(&self, u: &FtpUser, path: P) -> Result<()> {
        if !u.admin {
            return Err(deny());
        }
        self.inner.del(u, path).await
    }
    async fn mkd<P: AsRef<Path> + Send + Debug>(&self, u: &FtpUser, path: P) -> Result<()> {
        if !u.admin {
            return Err(deny());
        }
        self.inner.mkd(u, path).await
    }
    async fn rename<P: AsRef<Path> + Send + Debug>(&self, u: &FtpUser, from: P, to: P) -> Result<()> {
        if !u.admin {
            return Err(deny());
        }
        self.inner.rename(u, from, to).await
    }
    async fn rmd<P: AsRef<Path> + Send + Debug>(&self, u: &FtpUser, path: P) -> Result<()> {
        if !u.admin {
            return Err(deny());
        }
        self.inner.rmd(u, path).await
    }
    async fn cwd<P: AsRef<Path> + Send + Debug>(&self, u: &FtpUser, path: P) -> Result<()> {
        self.inner.cwd(u, path).await
    }
}

pub fn spawn(ctx: Arc<Ctx>) {
    let cfg = ctx.cfg().share.ftp;
    if !cfg.enabled {
        return;
    }
    let root = ctx.root.clone();
    let (lo, hi) = cfg
        .passive_ports
        .split_once('-')
        .and_then(|(a, b)| Some((a.trim().parse::<u16>().ok()?, b.trim().parse::<u16>().ok()?)))
        .unwrap_or((50000, 50100));
    let c2 = ctx.clone();
    let mut builder = libunftp::ServerBuilder::with_authenticator(
        Box::new(move || Storage {
            inner: Filesystem::new(root.clone()),
            ctx: c2.clone(),
        }),
        Arc::new(DbAuth { ctx: ctx.clone() }),
    )
    .greeting("ResHub FTP")
    .passive_ports(lo..hi.max(lo + 1))
    .idle_session_timeout(600);
    if !cfg.passive_host.is_empty() {
        builder = builder.passive_host(cfg.passive_host.as_str());
    }
    let server = match builder.build() {
        Ok(s) => s,
        Err(e) => {
            tracing::error!("FTP server: {e}");
            return;
        }
    };
    let listen = cfg.listen.clone();
    tokio::spawn(async move {
        tracing::info!("FTP listening on {listen}");
        if let Err(e) = server.listen(listen.clone()).await {
            tracing::error!("FTP server on {listen}: {e}");
        }
    });
}
