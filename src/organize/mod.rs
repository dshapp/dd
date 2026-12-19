pub mod classify;
pub mod parser;

use crate::ctx::{Ctx, Event};
use crate::error::{ApiResult, AppError};
use crate::library::Library;
use crate::util;
use classify::{Classification, FileInfo};
use regex::Regex;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::sync::{mpsc, Mutex};

pub struct Organizer {
    ctx: Arc<Ctx>,
    library: Arc<Library>,
    lock: Mutex<()>,
}

#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct LogEntry {
    pub id: i64,
    pub batch: String,
    pub task_id: Option<i64>,
    pub from_path: String,
    pub to_path: String,
    pub mode: String,
    pub category: String,
    pub title: String,
    pub method: String,
    pub state: String,
    pub created_at: String,
}

#[derive(Debug, Serialize)]
pub struct Plan {
    pub source: String,
    pub classification: Classification,
    pub target: String,
}

impl Organizer {
    pub fn new(ctx: Arc<Ctx>, library: Arc<Library>) -> Arc<Self> {
        Arc::new(Self {
            ctx,
            library,
            lock: Mutex::new(()),
        })
    }

    /// Consume finished task ids and organize them.
    pub fn start(self: &Arc<Self>, mut rx: mpsc::UnboundedReceiver<i64>) {
        let me = self.clone();
        tokio::spawn(async move {
            if let Err(e) = me.recover().await {
                tracing::error!("organize recovery: {e:#}");
            }
            // also pick up finished-but-unorganized tasks from before a restart
            if let Ok(ids) = sqlx::query_as::<_, (i64,)>("SELECT id FROM tasks WHERE status='complete' AND auto_organize=1 AND organized_path IS NULL")
                .fetch_all(&me.ctx.db)
                .await
            {
                if me.ctx.cfg().organize.auto {
                    for (id,) in ids {
                        me.organize_task_logged(id).await;
                    }
                }
            }
            while let Some(id) = rx.recv().await {
                me.organize_task_logged(id).await;
            }
        });
    }

    async fn organize_task_logged(&self, id: i64) {
        if let Err(e) = self.organize_task(id).await {
            tracing::warn!("organize task {id}: {e}");
            self.ctx.notice("error", format!("整理任务 {id} 失败: {e}"));
        }
    }

    /// Finish or roll back moves interrupted by a crash.
    async fn recover(&self) -> anyhow::Result<()> {
        let rows = sqlx::query_as::<_, LogEntry>("SELECT * FROM organize_log WHERE state='pending'")
            .fetch_all(&self.ctx.db)
            .await?;
        for r in rows {
            let (from, to) = (PathBuf::from(&r.from_path), PathBuf::from(&r.to_path));
            let state = if to.exists() && (!from.exists() || r.mode != "move") {
                "done"
            } else if from.exists() {
                if to.exists() {
                    let _ = util::remove_any(&to).await; // half copied
                }
                "failed"
            } else {
                "failed"
            };
            sqlx::query("UPDATE organize_log SET state=? WHERE id=?")
                .bind(state)
                .bind(r.id)
                .execute(&self.ctx.db)
                .await?;
        }
        Ok(())
    }

    fn ignore_res(&self) -> Vec<Regex> {
        self.ctx.cfg().organize.ignore_patterns.iter().filter_map(|p| Regex::new(p).ok()).collect()
    }

    fn collect_files(&self, path: &Path) -> Vec<FileInfo> {
        let ign = self.ignore_res();
        if path.is_file() {
            let size = path.metadata().map(|m| m.len()).unwrap_or(0);
            return vec![FileInfo {
                rel: path.file_name().unwrap().to_string_lossy().into_owned(),
                size,
            }];
        }
        walkdir::WalkDir::new(path)
            .into_iter()
            .flatten()
            .filter(|e| e.file_type().is_file())
            .filter_map(|e| {
                let rel = util::rel_path(path, e.path())?;
                if ign.iter().any(|r| r.is_match(&rel)) {
                    return None;
                }
                Some(FileInfo {
                    rel,
                    size: e.metadata().map(|m| m.len()).unwrap_or(0),
                })
            })
            .collect()
    }

    pub async fn classify(&self, name: &str, files: &[FileInfo]) -> Classification {
        let cfg = self.ctx.cfg();
        let rule = classify::rule_classify(name, files);
        if !cfg.ai.enabled || (!cfg.ai.always && rule.confidence >= cfg.ai.threshold) {
            return rule;
        }
        let key = format!("ai:{}:{}", cfg.ai.model, name);
        if let Ok(Some((v,))) = sqlx::query_as::<_, (String,)>("SELECT value FROM kv_cache WHERE key=?")
            .bind(&key)
            .fetch_optional(&self.ctx.db)
            .await
        {
            if let Ok(c) = serde_json::from_str(&v) {
                return c;
            }
        }
        match classify::ai_classify(&self.ctx.http(), &cfg, name, files, &rule).await {
            Ok(c) => {
                let _ = sqlx::query("INSERT OR REPLACE INTO kv_cache(key, value, created_at) VALUES (?,?,?)")
                    .bind(&key)
                    .bind(serde_json::to_string(&c).unwrap())
                    .bind(util::now())
                    .execute(&self.ctx.db)
                    .await;
                c
            }
            Err(e) => {
                tracing::warn!("AI classify failed for {name:?}, using rules: {e:#}");
                rule
            }
        }
    }

    /// Library-relative destination directory for a classification.
    pub fn target_dir(&self, c: &Classification) -> PathBuf {
        let cfg = self.ctx.cfg();
        let mut p = PathBuf::from(util::sanitize_name(&cfg.category_dir(&c.category)));
        let title = util::sanitize_name(&c.title);
        match c.category.as_str() {
            "movie" | "music" => p.push(match c.year {
                Some(y) => format!("{title} ({y})"),
                None => title,
            }),
            "tv" | "anime" => {
                p.push(title);
                p.push(format!("Season {:02}", c.season.unwrap_or(1)));
            }
            _ => p.push(title),
        }
        p
    }

    fn final_target(&self, src: &Path, c: &Classification) -> PathBuf {
        let dir = self.ctx.root.join(self.target_dir(c));
        let name = src.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        // a directory's files are merged into the target directory itself (so new episodes join
        // an existing season folder); a single file is placed inside it
        if src.is_dir() {
            dir
        } else {
            dir.join(util::sanitize_name(&name))
        }
    }

    pub async fn plan(&self, src: &Path) -> Plan {
        let name = src.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let files = self.collect_files(src);
        let c = self.classify(&name, &files).await;
        let target = self.final_target(src, &c);
        Plan {
            source: src.to_string_lossy().into(),
            target: target.to_string_lossy().into(),
            classification: c,
        }
    }

    pub async fn organize_task(&self, id: i64) -> ApiResult<String> {
        let t: crate::download::Task = sqlx::query_as("SELECT * FROM tasks WHERE id=?")
            .bind(id)
            .fetch_optional(&self.ctx.db)
            .await?
            .ok_or_else(|| AppError::NotFound(format!("task {id}")))?;
        if t.organized_path.is_some() {
            return Err(AppError::Conflict("task already organized".into()));
        }
        let dir = self.ctx.incoming.join(id.to_string());
        // a task directory holds either one file or one top level folder (BT); organize that entry
        let mut entries: Vec<PathBuf> = std::fs::read_dir(&dir)
            .map_err(|_| AppError::NotFound("downloaded files not found".into()))?
            .flatten()
            .map(|e| e.path())
            .filter(|p| !p.extension().map(|e| e == "aria2").unwrap_or(false))
            .collect();
        if entries.is_empty() {
            return Err(AppError::NotFound("no downloaded files".into()));
        }
        entries.sort();
        let src = if entries.len() == 1 {
            entries.remove(0)
        } else {
            // several top level files: wrap them into a folder named after the task
            let wrap = dir.join(util::sanitize_name(if t.name.is_empty() { "download" } else { &t.name }));
            tokio::fs::create_dir_all(&wrap).await?;
            for e in entries {
                tokio::fs::rename(&e, wrap.join(e.file_name().unwrap())).await?;
            }
            wrap
        };
        let to = self.organize_path(&src, Some(id), None).await?;
        sqlx::query("UPDATE tasks SET status='organized', organized_path=? WHERE id=?")
            .bind(&to)
            .bind(id)
            .execute(&self.ctx.db)
            .await?;
        let mode = self.ctx.cfg().organize.move_mode;
        if mode == "move" {
            let _ = tokio::fs::remove_dir_all(&dir).await;
        }
        Ok(to)
    }

    /// Classify and move/link/copy 'src' into the library. Returns the library relative destination.
    pub async fn organize_path(&self, src: &Path, task_id: Option<i64>, manual: Option<Classification>) -> ApiResult<String> {
        let _g = self.lock.lock().await;
        let name = src.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let files = self.collect_files(src);
        let c = match manual {
            Some(c) => c,
            None => self.classify(&name, &files).await,
        };
        let target = self.final_target(src, &c);
        let mode = self.ctx.cfg().organize.move_mode;
        let batch = util::random_hex(8);
        let src_is_dir = src.is_dir();
        let mut moved: Vec<(PathBuf, PathBuf)> = vec![];
        if src_is_dir {
            // move each file individually so it merges into an existing title/season directory
            let ign = self.ignore_res();
            for f in &files {
                if ign.iter().any(|r| r.is_match(&f.rel)) {
                    continue;
                }
                moved.push((src.join(&f.rel), target.join(&f.rel)));
            }
        } else {
            moved.push((src.to_path_buf(), target.clone()));
        }
        if moved.is_empty() {
            return Err(AppError::bad("nothing to organize (all files ignored)"));
        }
        // identical files already in the library are not stored twice; name clashes with different content get " (n)"
        let mut dups = vec![];
        let mut resolved = vec![];
        for (from, to) in moved {
            if to.exists() && util::same_content(&from, &to).await {
                dups.push(from);
            } else {
                let to = util::unique_path(&to);
                resolved.push((from, to));
            }
        }
        if !dups.is_empty() {
            tracing::info!("{} file(s) already in library with identical content, skipped", dups.len());
            if mode == "move" {
                for d in &dups {
                    let _ = tokio::fs::remove_file(d).await;
                }
            }
        }
        let moved = resolved;
        let now = util::now();
        for (from, to) in &moved {
            let r = sqlx::query("INSERT INTO organize_log(batch, task_id, from_path, to_path, mode, category, title, method, state, created_at) VALUES (?,?,?,?,?,?,?,?, 'pending', ?)")
                .bind(&batch)
                .bind(task_id)
                .bind(from.to_string_lossy().to_string())
                .bind(to.to_string_lossy().to_string())
                .bind(&mode)
                .bind(&c.category)
                .bind(&c.title)
                .bind(&c.method)
                .bind(&now)
                .execute(&self.ctx.db)
                .await?;
            let res = match mode.as_str() {
                "copy" => util::copy_tree(from, to, false).await,
                "hardlink" => util::copy_tree(from, to, true).await,
                _ => util::move_path(from, to).await,
            };
            let state = if res.is_ok() { "done" } else { "failed" };
            sqlx::query("UPDATE organize_log SET state=? WHERE id=?")
                .bind(state)
                .bind(r.last_insert_rowid())
                .execute(&self.ctx.db)
                .await?;
            if let Err(e) = res {
                tracing::error!("organize {} -> {}: {e}", from.display(), to.display());
                return Err(e.into());
            }
            self.library.index_path(to).await;
        }
        if mode == "move" && src_is_dir {
            let _ = tokio::fs::remove_dir_all(src).await;
        }
        let target = if src_is_dir {
            target
        } else {
            moved.first().map(|m| m.1.clone()).unwrap_or(target)
        };
        let rel = util::rel_path(&self.ctx.root, &target).unwrap_or_default();
        tracing::info!("organized {name:?} -> {rel} ({} via {})", c.category, c.method);
        self.ctx.emit(Event::Organized {
            task_id,
            to: rel.clone(),
            category: c.category.clone(),
        });
        self.ctx.emit(Event::LibraryChanged);
        Ok(rel)
    }

    /// Organize everything lying in the incoming directory that does not belong to an active task.
    pub async fn organize_incoming(&self) -> ApiResult<Vec<String>> {
        let active: Vec<(i64,)> = sqlx::query_as(&format!("SELECT id FROM tasks WHERE status IN {}", crate::download::ACTIVE_STATES))
            .fetch_all(&self.ctx.db)
            .await?;
        let active: Vec<String> = active.into_iter().map(|(i,)| i.to_string()).collect();
        let mut out = vec![];
        let entries: Vec<PathBuf> = std::fs::read_dir(&self.ctx.incoming)?.flatten().map(|e| e.path()).collect();
        for p in entries {
            let name = p.file_name().unwrap().to_string_lossy().to_string();
            if active.contains(&name) || name.starts_with('.') || name.ends_with(".aria2") {
                continue;
            }
            if let Ok(id) = name.parse::<i64>() {
                // finished task directory
                if p.is_dir() {
                    match self.organize_task(id).await {
                        Ok(r) => out.push(r),
                        Err(AppError::NotFound(_)) => {
                            // orphan task dir: organize its contents
                            let inner: Vec<PathBuf> = std::fs::read_dir(&p)?.flatten().map(|e| e.path()).collect();
                            for i in inner {
                                if let Ok(r) = self.organize_path(&i, None, None).await {
                                    out.push(r);
                                }
                            }
                            let _ = tokio::fs::remove_dir(&p).await;
                        }
                        Err(e) => tracing::warn!("{e}"),
                    }
                }
                continue;
            }
            match self.organize_path(&p, None, None).await {
                Ok(r) => out.push(r),
                Err(e) => tracing::warn!("organize {}: {e}", p.display()),
            }
        }
        Ok(out)
    }

    pub async fn log(&self, limit: i64) -> ApiResult<Vec<LogEntry>> {
        Ok(sqlx::query_as::<_, LogEntry>("SELECT * FROM organize_log ORDER BY id DESC LIMIT ?")
            .bind(limit)
            .fetch_all(&self.ctx.db)
            .await?)
    }

    /// Undo a whole organize batch: move files back to where they came from.
    pub async fn undo(&self, batch: &str) -> ApiResult<usize> {
        let _g = self.lock.lock().await;
        let rows = sqlx::query_as::<_, LogEntry>("SELECT * FROM organize_log WHERE batch=? AND state='done' ORDER BY id DESC")
            .bind(batch)
            .fetch_all(&self.ctx.db)
            .await?;
        if rows.is_empty() {
            return Err(AppError::NotFound("nothing to undo".into()));
        }
        let mut n = 0;
        for r in &rows {
            let (from, to) = (PathBuf::from(&r.from_path), PathBuf::from(&r.to_path));
            if !to.exists() {
                continue;
            }
            let res = if r.mode == "move" {
                util::move_path(&to, &util::unique_path(&from)).await
            } else {
                util::remove_any(&to).await
            };
            res?;
            if let Some(rel) = util::rel_path(&self.ctx.root, &to) {
                self.library.forget(&rel).await;
            }
            prune_empty_dirs(to.parent(), &self.ctx.root);
            sqlx::query("UPDATE organize_log SET state='undone' WHERE id=?")
                .bind(r.id)
                .execute(&self.ctx.db)
                .await?;
            n += 1;
        }
        if let Some(tid) = rows[0].task_id {
            sqlx::query("UPDATE tasks SET status='complete', organized_path=NULL WHERE id=?")
                .bind(tid)
                .execute(&self.ctx.db)
                .await?;
        }
        self.ctx.emit(Event::LibraryChanged);
        Ok(n)
    }

    /// Re-file an item already inside the library under a different category/title.
    pub async fn reclassify(&self, rel: &str, c: Classification) -> ApiResult<String> {
        if !classify::CATEGORIES.contains(&c.category.as_str()) {
            return Err(AppError::bad("unknown category"));
        }
        let src = util::safe_join(&self.ctx.root, rel)?;
        if !src.exists() || src == self.ctx.root {
            return Err(AppError::NotFound(rel.into()));
        }
        let parent = src.parent().map(Path::to_path_buf);
        // reclassification always moves, regardless of the configured mode
        let target = self.final_target(&src, &c);
        let _g = self.lock.lock().await;
        let dest = if src.is_dir() { target.clone() } else { util::unique_path(&target) };
        if src.is_dir() {
            for e in walkdir::WalkDir::new(&src).into_iter().flatten().filter(|e| e.file_type().is_file()) {
                let r = e.path().strip_prefix(&src).unwrap();
                util::move_path(e.path(), &util::unique_path(&dest.join(r))).await?;
            }
            let _ = tokio::fs::remove_dir_all(&src).await;
        } else {
            util::move_path(&src, &dest).await?;
        }
        self.library.forget_prefix(rel).await;
        self.library.index_path(&dest).await;
        prune_empty_dirs(parent.as_deref(), &self.ctx.root);
        let to = util::rel_path(&self.ctx.root, &dest).unwrap_or_default();
        sqlx::query("INSERT INTO organize_log(batch, task_id, from_path, to_path, mode, category, title, method, state, created_at) VALUES (?,NULL,?,?,'move',?,?,'manual','done',?)")
            .bind(util::random_hex(8))
            .bind(src.to_string_lossy().to_string())
            .bind(dest.to_string_lossy().to_string())
            .bind(&c.category)
            .bind(&c.title)
            .bind(util::now())
            .execute(&self.ctx.db)
            .await?;
        self.ctx.emit(Event::LibraryChanged);
        Ok(to)
    }
}

/// Remove now-empty directories walking up towards (but never including) root.
pub fn prune_empty_dirs(mut dir: Option<&Path>, root: &Path) {
    while let Some(d) = dir {
        if d == root || !d.starts_with(root) {
            break;
        }
        if std::fs::remove_dir(d).is_err() {
            break;
        }
        dir = d.parent();
    }
}
