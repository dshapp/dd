pub mod media;

use crate::ctx::{Ctx, Event};
use crate::error::{ApiResult, AppError};
use crate::util;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct Item {
    pub id: i64,
    pub rel_path: String,
    pub name: String,
    pub category: String,
    pub kind: String,
    pub ext: String,
    pub size: i64,
    pub mtime: i64,
    pub added_at: String,
    pub duration: Option<f64>,
    pub width: Option<i64>,
    pub height: Option<i64>,
    pub vcodec: Option<String>,
    pub acodec: Option<String>,
    pub probed: bool,
}

#[derive(Debug, Serialize)]
pub struct DirEntry {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
    pub mtime: i64,
    pub kind: String,
    pub id: Option<i64>,
    pub children: Option<usize>,
}

#[derive(Debug, Deserialize, Default)]
pub struct ItemQuery {
    #[serde(default)]
    pub q: String,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub sort: String,
    #[serde(default)]
    pub page: i64,
    #[serde(default)]
    pub size: i64,
}

/// SQL predicate matching sidecar files that should not appear as standalone library entries.
pub const SIDECAR_SQL: &str = "kind IN ('subtitle', 'torrent') OR (kind = 'image' AND (lower(name) LIKE 'poster.%' OR lower(name) LIKE 'cover.%' OR lower(name) LIKE 'folder.%' OR lower(name) LIKE 'fanart.%' OR lower(name) LIKE '%-poster.%' OR lower(name) LIKE 'backdrop.%'))";

pub struct Library {
    pub ctx: Arc<Ctx>,
    pub media: Arc<media::Media>,
}

fn mtime_of(md: &std::fs::Metadata) -> i64 {
    md.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

impl Library {
    pub fn new(ctx: Arc<Ctx>) -> Arc<Self> {
        let media = media::Media::new(ctx.clone());
        Arc::new(Self { ctx, media })
    }

    pub fn start(self: &Arc<Self>) {
        let me = self.clone();
        tokio::spawn(async move {
            match me.scan().await {
                Ok(n) => tracing::info!("library scan done: {n} files"),
                Err(e) => tracing::error!("library scan: {e:#}"),
            }
            me.media.clone().start_prober();
            if me.ctx.cfg().library.watch {
                if let Err(e) = me.clone().watch().await {
                    tracing::warn!("library watcher disabled: {e:#}");
                }
            }
        });
    }

    pub fn category_of(&self, rel: &str) -> String {
        let first = rel.split('/').next().unwrap_or("");
        let cfg = self.ctx.cfg();
        cfg.organize
            .category_dirs
            .iter()
            .find(|(_, d)| d.as_str() == first)
            .map(|(k, _)| k.clone())
            .unwrap_or_default()
    }

    /// Insert or refresh a single file in the index (or every file below a directory).
    pub async fn index_path(&self, p: &Path) {
        if p.is_dir() {
            for e in walkdir::WalkDir::new(p).into_iter().flatten().filter(|e| e.file_type().is_file()) {
                self.index_file(e.path()).await;
            }
        } else {
            self.index_file(p).await;
        }
    }

    async fn index_file(&self, p: &Path) {
        let Some(rel) = util::rel_path(&self.ctx.root, p) else { return };
        let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if rel.is_empty() || name.starts_with('.') || rel.split('/').any(|c| c.starts_with('.')) {
            return;
        }
        let Ok(md) = std::fs::metadata(p) else { return };
        let ext = util::ext_of(&name);
        let kind = util::file_kind(&ext);
        let r = sqlx::query(
            "INSERT INTO library_items(rel_path, name, category, kind, ext, size, mtime, added_at) VALUES (?,?,?,?,?,?,?,?)
             ON CONFLICT(rel_path) DO UPDATE SET size=excluded.size, mtime=excluded.mtime, category=excluded.category,
             probed=CASE WHEN library_items.mtime=excluded.mtime AND library_items.size=excluded.size THEN library_items.probed ELSE 0 END",
        )
        .bind(&rel)
        .bind(&name)
        .bind(self.category_of(&rel))
        .bind(kind)
        .bind(&ext)
        .bind(md.len() as i64)
        .bind(mtime_of(&md))
        .bind(util::now())
        .execute(&self.ctx.db)
        .await;
        if let Err(e) = r {
            tracing::warn!("index {rel}: {e}");
        }
        if matches!(kind, "video" | "audio" | "image") {
            self.media.wake();
        }
    }

    pub async fn forget(&self, rel: &str) {
        let _ = sqlx::query("DELETE FROM library_items WHERE rel_path=?").bind(rel).execute(&self.ctx.db).await;
    }

    pub async fn forget_prefix(&self, rel: &str) {
        let like = format!("{}/%", rel.replace('%', "\\%").replace('_', "\\_"));
        let _ = sqlx::query("DELETE FROM library_items WHERE rel_path=? OR rel_path LIKE ? ESCAPE '\\'")
            .bind(rel)
            .bind(like)
            .execute(&self.ctx.db)
            .await;
    }

    /// Full incremental scan: add new/changed files, drop vanished ones.
    pub async fn scan(&self) -> anyhow::Result<usize> {
        let root = self.ctx.root.clone();
        let files: Vec<(PathBuf, u64, i64)> = tokio::task::spawn_blocking(move || {
            walkdir::WalkDir::new(&root)
                .into_iter()
                .filter_entry(|e| e.depth() == 0 || !e.file_name().to_string_lossy().starts_with('.'))
                .flatten()
                .filter(|e| e.file_type().is_file())
                .filter_map(|e| {
                    let md = e.metadata().ok()?;
                    Some((e.into_path(), md.len(), mtime_of(&md)))
                })
                .collect()
        })
        .await?;
        let known: Vec<(String, i64, i64)> = sqlx::query_as("SELECT rel_path, size, mtime FROM library_items")
            .fetch_all(&self.ctx.db)
            .await?;
        let known: std::collections::HashMap<String, (i64, i64)> = known.into_iter().map(|(r, s, m)| (r, (s, m))).collect();
        let mut seen = std::collections::HashSet::new();
        for (p, size, mtime) in &files {
            let Some(rel) = util::rel_path(&self.ctx.root, p) else { continue };
            if known.get(&rel) != Some(&(*size as i64, *mtime)) {
                self.index_file(p).await;
            }
            seen.insert(rel);
        }
        let mut tx = self.ctx.db.begin().await?;
        for rel in known.keys().filter(|k| !seen.contains(*k)) {
            sqlx::query("DELETE FROM library_items WHERE rel_path=?").bind(rel).execute(&mut *tx).await?;
        }
        tx.commit().await?;
        Ok(files.len())
    }

    async fn watch(self: Arc<Self>) -> anyhow::Result<()> {
        use notify::{RecursiveMode, Watcher};
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<PathBuf>();
        let mut watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
            if let Ok(ev) = res {
                for p in ev.paths {
                    let _ = tx.send(p);
                }
            }
        })?;
        watcher.watch(&self.ctx.root, RecursiveMode::Recursive)?;
        tracing::info!("watching {}", self.ctx.root.display());
        // debounce: collect changed paths, process after 2s of quiet
        let mut pending = std::collections::HashSet::new();
        loop {
            tokio::select! {
                p = rx.recv() => match p { Some(p) => { pending.insert(p); } None => break },
                _ = tokio::time::sleep(Duration::from_secs(2)), if !pending.is_empty() => {
                    for p in pending.drain() {
                        if p.exists() {
                            self.index_path(&p).await;
                        } else if let Some(rel) = util::rel_path(&self.ctx.root, &p) {
                            self.forget_prefix(&rel).await;
                        }
                    }
                    self.ctx.emit(Event::LibraryChanged);
                }
            }
        }
        drop(watcher);
        Ok(())
    }

    pub async fn get(&self, id: i64) -> ApiResult<Item> {
        sqlx::query_as::<_, Item>("SELECT * FROM library_items WHERE id=?")
            .bind(id)
            .fetch_optional(&self.ctx.db)
            .await?
            .ok_or_else(|| AppError::NotFound(format!("item {id}")))
    }

    pub fn abs(&self, item: &Item) -> ApiResult<PathBuf> {
        util::safe_join(&self.ctx.root, &item.rel_path)
    }

    pub async fn query(&self, q: &ItemQuery) -> ApiResult<(Vec<Item>, i64)> {
        let size = if q.size <= 0 { 60 } else { q.size.min(500) };
        let page = q.page.max(1);
        let mut where_ = vec!["1=1".to_string()];
        let mut binds: Vec<String> = vec![];
        if !q.q.trim().is_empty() {
            let term = q.q.trim();
            if term.chars().count() >= 3 {
                where_.push("id IN (SELECT rowid FROM library_fts WHERE library_fts MATCH ?)".into());
                binds.push(format!("\"{}\"", term.replace('"', "\"\"")));
            } else {
                where_.push("rel_path LIKE ?".into());
                binds.push(format!("%{term}%"));
            }
        }
        if !q.category.is_empty() {
            where_.push("category = ?".into());
            binds.push(q.category.clone());
        }
        if !q.kind.is_empty() {
            where_.push("kind = ?".into());
            binds.push(q.kind.clone());
        } else {
            // sidecar files (subtitles, torrents, artwork) are shown inside folders, not as library entries
            where_.push(format!("NOT ({SIDECAR_SQL})"));
        }
        let order = match q.sort.as_str() {
            "name" => "name COLLATE NOCASE ASC",
            "size" => "size DESC",
            "mtime" => "mtime DESC",
            _ => "id DESC",
        };
        let w = where_.join(" AND ");
        let count_sql = format!("SELECT COUNT(*) FROM library_items WHERE {w}");
        let mut cq = sqlx::query_as::<_, (i64,)>(&count_sql);
        for b in &binds {
            cq = cq.bind(b);
        }
        let (total,) = cq.fetch_one(&self.ctx.db).await?;
        let sql = format!("SELECT * FROM library_items WHERE {w} ORDER BY {order} LIMIT ? OFFSET ?");
        let mut iq = sqlx::query_as::<_, Item>(&sql);
        for b in &binds {
            iq = iq.bind(b);
        }
        let items = iq.bind(size).bind((page - 1) * size).fetch_all(&self.ctx.db).await?;
        Ok((items, total))
    }

    pub async fn list_dir(&self, rel: &str) -> ApiResult<Vec<DirEntry>> {
        let dir = util::safe_join(&self.ctx.root, rel)?;
        if !dir.is_dir() {
            return Err(AppError::NotFound(rel.into()));
        }
        let mut out = vec![];
        let mut rd = tokio::fs::read_dir(&dir).await?;
        let mut rels = vec![];
        while let Some(e) = rd.next_entry().await? {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            let Ok(md) = e.metadata().await else { continue };
            let path = util::rel_path(&self.ctx.root, &e.path()).unwrap_or_default();
            let is_dir = md.is_dir();
            let children = if is_dir { std::fs::read_dir(e.path()).ok().map(|r| r.count()) } else { None };
            if !is_dir {
                rels.push(path.clone());
            }
            out.push(DirEntry {
                kind: if is_dir { "dir".into() } else { util::file_kind(&util::ext_of(&name)).into() },
                name,
                path,
                is_dir,
                size: md.len(),
                mtime: mtime_of(&md),
                id: None,
                children,
            });
        }
        // attach ids of indexed files
        if !rels.is_empty() {
            let like = if rel.trim_matches('/').is_empty() {
                "%".to_string()
            } else {
                format!("{}/%", rel.trim_matches('/'))
            };
            let ids: Vec<(i64, String)> = sqlx::query_as("SELECT id, rel_path FROM library_items WHERE rel_path LIKE ?")
                .bind(like)
                .fetch_all(&self.ctx.db)
                .await?;
            let map: std::collections::HashMap<String, i64> = ids.into_iter().map(|(i, r)| (r, i)).collect();
            for e in &mut out {
                e.id = map.get(&e.path).copied();
            }
            for e in out.iter_mut().filter(|e| !e.is_dir && e.id.is_none()) {
                // not indexed yet (e.g. created externally with watcher off)
                let p = self.ctx.root.join(&e.path);
                self.index_file(&p).await;
                e.id = sqlx::query_as::<_, (i64,)>("SELECT id FROM library_items WHERE rel_path=?")
                    .bind(&e.path)
                    .fetch_optional(&self.ctx.db)
                    .await?
                    .map(|r| r.0);
            }
        }
        out.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then_with(|| natural_cmp(&a.name, &b.name)));
        Ok(out)
    }

    pub async fn stats(&self) -> ApiResult<serde_json::Value> {
        let rows: Vec<(String, i64, i64)> = sqlx::query_as(&format!(
            "SELECT category, COUNT(*), COALESCE(SUM(size),0) FROM library_items WHERE NOT ({SIDECAR_SQL}) GROUP BY category"
        ))
        .fetch_all(&self.ctx.db)
        .await?;
        let kinds: Vec<(String, i64, i64)> = sqlx::query_as("SELECT kind, COUNT(*), COALESCE(SUM(size),0) FROM library_items GROUP BY kind")
            .fetch_all(&self.ctx.db)
            .await?;
        Ok(serde_json::json!({
            "categories": rows.into_iter().map(|(c, n, s)| serde_json::json!({"category": c, "count": n, "size": s})).collect::<Vec<_>>(),
            "kinds": kinds.into_iter().map(|(c, n, s)| serde_json::json!({"kind": c, "count": n, "size": s})).collect::<Vec<_>>(),
        }))
    }

    // ----- file management -----

    pub async fn mkdir(&self, rel: &str) -> ApiResult<()> {
        let p = util::safe_join(&self.ctx.root, rel)?;
        tokio::fs::create_dir_all(p).await?;
        Ok(())
    }

    pub async fn rename(&self, from: &str, to: &str) -> ApiResult<String> {
        let src = util::safe_join(&self.ctx.root, from)?;
        let dst = util::safe_join(&self.ctx.root, to)?;
        if src == self.ctx.root || !src.exists() {
            return Err(AppError::NotFound(from.into()));
        }
        if dst.exists() {
            return Err(AppError::Conflict(format!("{to} already exists")));
        }
        if dst.starts_with(&src) {
            return Err(AppError::bad("cannot move a folder into itself"));
        }
        util::move_path(&src, &dst).await?;
        self.forget_prefix(from.trim_matches('/')).await;
        self.index_path(&dst).await;
        self.ctx.emit(Event::LibraryChanged);
        Ok(util::rel_path(&self.ctx.root, &dst).unwrap_or_default())
    }

    pub async fn delete(&self, rel: &str) -> ApiResult<()> {
        let p = util::safe_join(&self.ctx.root, rel)?;
        if p == self.ctx.root || rel.trim_matches('/').is_empty() {
            return Err(AppError::bad("refusing to delete the library root"));
        }
        util::remove_any(&p).await?;
        self.forget_prefix(rel.trim_matches('/')).await;
        crate::organize::prune_empty_dirs(p.parent(), &self.ctx.root);
        self.ctx.emit(Event::LibraryChanged);
        Ok(())
    }
}

/// Natural ordering so "Episode 2" sorts before "Episode 10".
pub fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    let (mut ai, mut bi) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (ai.peek().copied(), bi.peek().copied()) {
            (None, None) => return std::cmp::Ordering::Equal,
            (None, _) => return std::cmp::Ordering::Less,
            (_, None) => return std::cmp::Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let mut na = String::new();
                while let Some(c) = ai.peek().copied().filter(char::is_ascii_digit) {
                    na.push(c);
                    ai.next();
                }
                let mut nb = String::new();
                while let Some(c) = bi.peek().copied().filter(char::is_ascii_digit) {
                    nb.push(c);
                    bi.next();
                }
                let (ta, tb) = (na.trim_start_matches('0'), nb.trim_start_matches('0'));
                let o = ta.len().cmp(&tb.len()).then_with(|| ta.cmp(tb));
                if o != std::cmp::Ordering::Equal {
                    return o;
                }
            }
            (Some(x), Some(y)) => {
                let o = x.to_lowercase().cmp(y.to_lowercase());
                if o != std::cmp::Ordering::Equal {
                    return o;
                }
                ai.next();
                bi.next();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::natural_cmp;
    #[test]
    fn natural() {
        let mut v = vec!["Ep 10", "Ep 2", "ep 1", "Ep 02b"];
        v.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(v, vec!["ep 1", "Ep 2", "Ep 02b", "Ep 10"]);
    }
}
