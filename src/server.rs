use crate::ctx::{Ctx, Event};
use crate::download::{AddOptions, Downloader};
use crate::error::{ApiResult, AppError};
use crate::library::{media, ItemQuery, Library};
use crate::organize::{classify::Classification, Organizer};
use crate::search::{Query as SearchQuery, Search};
use crate::share::{rss_feed, smb::Smb, webdav};
use crate::util;
use axum::body::Body;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{DefaultBodyLimit, FromRequestParts, Multipart, Path, Query, Request, State};
use axum::http::{header, request::Parts, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, delete, get, post, put};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;
use tower::ServiceExt;

#[derive(Clone)]
pub struct AppState {
    pub ctx: Arc<Ctx>,
    pub dl: Arc<Downloader>,
    pub search: Arc<Search>,
    pub lib: Arc<Library>,
    pub org: Arc<Organizer>,
    pub smb: Arc<Smb>,
    pub dav: dav_server::DavHandler,
}

// ------------------------------------------------------------------ auth extractors

#[derive(Debug, Clone)]
pub struct User {
    pub name: String,
    pub role: String,
    pub scope: String,
}

fn token_from(parts: &Parts) -> Option<String> {
    if let Some(v) = parts.headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()) {
        if let Some(t) = v.strip_prefix("Bearer ") {
            return Some(t.trim().to_string());
        }
    }
    parts.uri.query().and_then(|q| {
        q.split('&').find_map(|kv| {
            let (k, v) = kv.split_once('=')?;
            (k == "token").then(|| urlencoding::decode(v).map(|c| c.into_owned()).unwrap_or_default())
        })
    })
}

/// Any valid token, including read-only media/feed tokens (used by media URLs).
impl FromRequestParts<AppState> for User {
    type Rejection = AppError;
    async fn from_request_parts(parts: &mut Parts, st: &AppState) -> Result<Self, AppError> {
        let t = token_from(parts).ok_or(AppError::Unauthorized)?;
        let c = st.ctx.auth.decode(&t).ok_or(AppError::Unauthorized)?;
        Ok(User {
            name: c.sub,
            role: c.role,
            scope: c.scope,
        })
    }
}

/// A logged in web session (full API access, any role).
pub struct SessionUser(pub User);
impl FromRequestParts<AppState> for SessionUser {
    type Rejection = AppError;
    async fn from_request_parts(parts: &mut Parts, st: &AppState) -> Result<Self, AppError> {
        let u = User::from_request_parts(parts, st).await?;
        if u.scope != "session" {
            return Err(AppError::Unauthorized);
        }
        Ok(SessionUser(u))
    }
}

/// Logged in administrator.
pub struct Admin(pub User);
impl FromRequestParts<AppState> for Admin {
    type Rejection = AppError;
    async fn from_request_parts(parts: &mut Parts, st: &AppState) -> Result<Self, AppError> {
        let SessionUser(u) = SessionUser::from_request_parts(parts, st).await?;
        if u.role != "admin" {
            return Err(AppError::Forbidden);
        }
        Ok(Admin(u))
    }
}

// ------------------------------------------------------------------ router

pub fn router(st: AppState) -> Router {
    let api = Router::new()
        .route("/auth/login", post(login))
        .route("/auth/me", get(me))
        .route("/auth/password", post(change_password))
        .route("/auth/media-token", get(media_token))
        .route("/auth/feed-token", get(feed_token))
        .route("/users", get(list_users).post(upsert_user))
        .route("/users/{name}", delete(delete_user))
        .route("/search", get(search))
        .route("/search/providers", get(search_providers))
        .route("/search/builtin", get(search_builtin))
        .route("/search/engines", get(search_engine_kinds))
        .route("/search/stream", get(search_stream))
        .route("/search/resolve", post(search_resolve))
        .route("/tasks", get(list_tasks).post(add_tasks))
        .route("/tasks/torrent", post(add_torrent).layer(DefaultBodyLimit::max(64 * 1024 * 1024)))
        .route("/tasks/pause-all", post(pause_all))
        .route("/tasks/resume-all", post(resume_all))
        .route("/tasks/{id}", get(get_task).delete(delete_task))
        .route("/tasks/{id}/pause", post(pause_task))
        .route("/tasks/{id}/resume", post(resume_task))
        .route("/tasks/{id}/organize", post(organize_task))
        .route("/tasks/{id}/files", get(task_files).put(select_files))
        .route("/tasks/{id}/peers", get(task_peers))
        .route("/tasks/{id}/limit", put(task_limit))
        .route("/library/items", get(library_items))
        .route("/library/stats", get(library_stats))
        .route("/library/rescan", post(library_rescan))
        .route("/library/{id}", get(library_item))
        .route("/library/{id}/thumb", get(thumb))
        .route("/library/{id}/raw", get(raw_item))
        .route("/library/{id}/play", get(play_info))
        .route("/library/{id}/hls/{file}", get(hls))
        .route("/library/{id}/vtt", get(vtt))
        .route("/fs/list", get(fs_list))
        .route("/fs/mkdir", post(fs_mkdir))
        .route("/fs/rename", post(fs_rename))
        .route("/fs/delete", post(fs_delete))
        .route("/fs/upload", post(fs_upload).layer(DefaultBodyLimit::disable()))
        .route("/fs/reclassify", post(fs_reclassify))
        .route("/organize/run", post(organize_run))
        .route("/organize/preview", post(organize_preview))
        .route("/rss", get(rss_list).post(rss_add))
        .route("/rss/{id}", put(rss_update).delete(rss_delete))
        .route("/rss/{id}/check", post(rss_check))
        .route("/system/status", get(status))
        .route("/settings", get(get_settings).put(put_settings))
        .route("/proxies", get(list_proxies))
        .route("/ws", get(ws));
    Router::new()
        .nest("/api", api)
        .route("/rss/library.xml", get(rss_library))
        .route("/files/{*path}", get(serve_file).head(serve_file))
        .fallback(crate::web::static_handler)
        .layer(
            tower_http::compression::CompressionLayer::new().compress_when(
                tower_http::compression::predicate::SizeAbove::new(1024)
                    .and(tower_http::compression::predicate::NotForContentType::new("video/"))
                    .and(tower_http::compression::predicate::NotForContentType::new("audio/"))
                    .and(tower_http::compression::predicate::NotForContentType::new("image/"))
                    .and(tower_http::compression::predicate::NotForContentType::const_new("application/octet-stream"))
                    .and(tower_http::compression::predicate::NotForContentType::const_new("video/mp2t"))
                    // streamed search progress must not be buffered by the compressor
                    .and(tower_http::compression::predicate::NotForContentType::const_new("application/x-ndjson")),
            ),
        )
        // WebDAV streams its own bodies; keep it outside the compression layer
        .route("/dav", any(webdav::serve))
        .route("/dav/", any(webdav::serve))
        .route("/dav/{*path}", any(webdav::serve))
        .with_state(st)
}

use tower_http::compression::Predicate;

// ------------------------------------------------------------------ auth

#[derive(Deserialize)]
struct LoginReq {
    username: String,
    password: String,
}

async fn login(State(st): State<AppState>, Json(r): Json<LoginReq>) -> ApiResult<Json<Value>> {
    match st.ctx.auth.login(&st.ctx.db, &r.username, &r.password).await {
        Some(role) => {
            let token = st.ctx.auth.issue(&r.username, &role, "session", Duration::from_secs(7 * 86400));
            Ok(Json(json!({"token": token, "user": r.username, "role": role})))
        }
        None => {
            tokio::time::sleep(Duration::from_millis(500)).await;
            Err(AppError::Unauthorized)
        }
    }
}

async fn me(SessionUser(u): SessionUser) -> Json<Value> {
    Json(json!({"user": u.name, "role": u.role}))
}

#[derive(Deserialize)]
struct PwReq {
    old: String,
    new: String,
}

async fn change_password(State(st): State<AppState>, SessionUser(u): SessionUser, Json(r): Json<PwReq>) -> ApiResult<Json<Value>> {
    if r.new.len() < 6 {
        return Err(AppError::bad("password must have at least 6 characters"));
    }
    st.ctx.auth.login(&st.ctx.db, &u.name, &r.old).await.ok_or(AppError::Forbidden)?;
    crate::auth::set_password(&st.ctx.db, &u.name, &r.new, &u.role).await?;
    st.ctx.auth.invalidate();
    Ok(Json(json!({"ok": true})))
}

async fn media_token(State(st): State<AppState>, SessionUser(u): SessionUser) -> Json<Value> {
    Json(json!({"token": st.ctx.auth.issue(&u.name, &u.role, "media", Duration::from_secs(86400))}))
}

async fn feed_token(State(st): State<AppState>, SessionUser(u): SessionUser) -> Json<Value> {
    Json(json!({"token": st.ctx.auth.issue(&u.name, "viewer", "feed", Duration::from_secs(365 * 86400))}))
}

async fn list_users(State(st): State<AppState>, _a: Admin) -> ApiResult<Json<Value>> {
    let rows: Vec<(String, String)> = sqlx::query_as("SELECT name, role FROM users ORDER BY name").fetch_all(&st.ctx.db).await?;
    Ok(Json(json!(rows.into_iter().map(|(n, r)| json!({"name": n, "role": r})).collect::<Vec<_>>())))
}

#[derive(Deserialize)]
struct UserReq {
    name: String,
    password: String,
    role: String,
}

async fn upsert_user(State(st): State<AppState>, _a: Admin, Json(r): Json<UserReq>) -> ApiResult<Json<Value>> {
    if r.name.trim().is_empty() || r.password.len() < 6 || !["admin", "viewer"].contains(&r.role.as_str()) {
        return Err(AppError::bad("name required, password >= 6 chars, role admin|viewer"));
    }
    crate::auth::set_password(&st.ctx.db, r.name.trim(), &r.password, &r.role).await?;
    st.ctx.auth.invalidate();
    Ok(Json(json!({"ok": true})))
}

async fn delete_user(State(st): State<AppState>, Admin(me): Admin, Path(name): Path<String>) -> ApiResult<Json<Value>> {
    if name == me.name {
        return Err(AppError::bad("cannot delete yourself"));
    }
    sqlx::query("DELETE FROM users WHERE name=?").bind(name).execute(&st.ctx.db).await?;
    st.ctx.auth.invalidate();
    Ok(Json(json!({"ok": true})))
}

// ------------------------------------------------------------------ search

async fn search(State(st): State<AppState>, _u: SessionUser, Query(q): Query<SearchQuery>) -> ApiResult<Json<Value>> {
    if q.q.trim().is_empty() {
        return Err(AppError::bad("empty query"));
    }
    Ok(Json(serde_json::to_value(st.search.search(q).await).map_err(anyhow::Error::from)?))
}

async fn search_providers(State(st): State<AppState>, _u: SessionUser) -> Json<Value> {
    Json(json!(st.search.provider_names()))
}

/// Search every selected source and stream NDJSON lines: one `start`, one `provider` per source as it
/// finishes (carrying that source's results), then a `done` line carrying the merged, de-duplicated results of all sources.
async fn search_stream(State(st): State<AppState>, _u: SessionUser, Query(q): Query<SearchQuery>) -> ApiResult<Response> {
    if q.q.trim().is_empty() {
        return Err(AppError::bad("empty query"));
    }
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel::<String>();
    let search = st.search.clone();
    tokio::spawn(async move {
        let line = |v: &Value| format!("{v}\n");
        let tx2 = tx.clone();
        let res = search
            .search_with(q, move |e| {
                let _ = tx2.send(line(&json!(e)));
            })
            .await;
        let mut done = serde_json::to_value(&res).unwrap_or_default();
        done["type"] = json!("done");
        let _ = tx.send(line(&done));
    });
    let stream = futures::stream::unfold(rx, |mut rx| async move {
        rx.recv().await.map(|s| (Ok::<_, std::io::Error>(bytes::Bytes::from(s)), rx))
    });
    Ok(Response::builder()
        .header(header::CONTENT_TYPE, "application/x-ndjson; charset=utf-8")
        .header(header::CACHE_CONTROL, "no-cache")
        .header("x-accel-buffering", "no")
        .body(Body::from_stream(stream))
        .map_err(anyhow::Error::from)?)
}

async fn search_builtin(_u: SessionUser) -> Json<Value> {
    Json(json!(crate::search::providers::CATALOG))
}

async fn search_engine_kinds(_u: SessionUser) -> Json<Value> {
    Json(json!(crate::search::web::KINDS
        .iter()
        .map(|(k, l)| json!({"kind": k, "label": l}))
        .collect::<Vec<_>>()))
}

#[derive(Deserialize)]
struct ResolveReq {
    details: String,
}

async fn search_resolve(State(st): State<AppState>, _u: SessionUser, Json(r): Json<ResolveReq>) -> ApiResult<Json<Value>> {
    let m = st.search.resolve(&r.details).await.map_err(|e| AppError::bad(format!("{e:#}")))?;
    Ok(Json(json!({"magnet": m})))
}

// ------------------------------------------------------------------ tasks

#[derive(Deserialize)]
struct ListReq {
    #[serde(default)]
    filter: String,
}

async fn list_tasks(State(st): State<AppState>, _u: SessionUser, Query(q): Query<ListReq>) -> ApiResult<Json<Value>> {
    let tasks = st.dl.list(&q.filter).await?;
    let (live, global) = st.dl.live();
    Ok(Json(json!({"tasks": tasks, "live": live, "global": global, "engine": st.dl.aria2.is_up()})))
}

#[derive(Deserialize)]
struct AddReq {
    /// one or many links; also accepts newline separated text
    uris: Vec<String>,
    #[serde(default)]
    options: AddOptions,
    #[serde(default = "default_true")]
    auto_organize: bool,
}
fn default_true() -> bool {
    true
}

async fn add_tasks(State(st): State<AppState>, _a: Admin, Json(r): Json<AddReq>) -> ApiResult<Json<Value>> {
    let links: Vec<String> = r
        .uris
        .iter()
        .flat_map(|u| u.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_string).collect::<Vec<_>>())
        .collect();
    if links.is_empty() {
        return Err(AppError::bad("no links given"));
    }
    let mut added = vec![];
    let mut errors = vec![];
    for l in links {
        match st.dl.add_uri(&l, r.options.clone(), r.auto_organize).await {
            Ok(t) => added.push(t),
            Err(e) => errors.push(json!({"uri": l, "message": e.to_string()})),
        }
    }
    if added.is_empty() && errors.len() == 1 {
        return Err(AppError::bad(errors[0]["message"].as_str().unwrap_or("failed").to_string()));
    }
    Ok(Json(json!({"added": added, "errors": errors})))
}

async fn add_torrent(State(st): State<AppState>, _a: Admin, mut mp: Multipart) -> ApiResult<Json<Value>> {
    let mut files: Vec<(String, Vec<u8>)> = vec![];
    let mut opts = AddOptions::default();
    let mut auto = true;
    while let Some(f) = mp.next_field().await.map_err(|e| AppError::bad(e.to_string()))? {
        match f.name().unwrap_or("") {
            "options" => opts = serde_json::from_str(&f.text().await.unwrap_or_default()).unwrap_or_default(),
            "auto_organize" => auto = f.text().await.unwrap_or_default() != "false",
            _ => {
                let name = f.file_name().unwrap_or("upload.torrent").to_string();
                let data = f.bytes().await.map_err(|e| AppError::bad(e.to_string()))?;
                files.push((name, data.to_vec()));
            }
        }
    }
    let mut added = vec![];
    for (name, data) in files {
        added.push(st.dl.add_torrent(&data, &name, opts.clone(), auto).await?);
    }
    Ok(Json(json!({"added": added})))
}

async fn get_task(State(st): State<AppState>, _u: SessionUser, Path(id): Path<i64>) -> ApiResult<Json<Value>> {
    Ok(Json(json!(st.dl.get(id).await?)))
}

#[derive(Deserialize)]
struct DelReq {
    #[serde(default)]
    delete_files: bool,
}

async fn delete_task(State(st): State<AppState>, _a: Admin, Path(id): Path<i64>, Query(q): Query<DelReq>) -> ApiResult<Json<Value>> {
    st.dl.remove(id, q.delete_files).await?;
    Ok(Json(json!({"ok": true})))
}

async fn pause_task(State(st): State<AppState>, _a: Admin, Path(id): Path<i64>) -> ApiResult<Json<Value>> {
    st.dl.pause(id).await?;
    Ok(Json(json!({"ok": true})))
}

async fn resume_task(State(st): State<AppState>, _a: Admin, Path(id): Path<i64>) -> ApiResult<Json<Value>> {
    st.dl.resume(id).await?;
    Ok(Json(json!({"ok": true})))
}

async fn pause_all(State(st): State<AppState>, _a: Admin) -> ApiResult<Json<Value>> {
    st.dl.pause_all().await?;
    Ok(Json(json!({"ok": true})))
}

async fn resume_all(State(st): State<AppState>, _a: Admin) -> ApiResult<Json<Value>> {
    st.dl.resume_all().await?;
    Ok(Json(json!({"ok": true})))
}

async fn organize_task(State(st): State<AppState>, _a: Admin, Path(id): Path<i64>) -> ApiResult<Json<Value>> {
    let to = st.org.organize_task(id).await?;
    Ok(Json(json!({"to": to})))
}

async fn task_files(State(st): State<AppState>, _u: SessionUser, Path(id): Path<i64>) -> ApiResult<Json<Value>> {
    Ok(Json(st.dl.files(id).await?))
}

#[derive(Deserialize)]
struct SelectReq {
    select: String,
}

async fn select_files(State(st): State<AppState>, _a: Admin, Path(id): Path<i64>, Json(r): Json<SelectReq>) -> ApiResult<Json<Value>> {
    st.dl.select_files(id, &r.select).await?;
    Ok(Json(json!({"ok": true})))
}

async fn task_peers(State(st): State<AppState>, _u: SessionUser, Path(id): Path<i64>) -> ApiResult<Json<Value>> {
    Ok(Json(st.dl.peers(id).await?))
}

#[derive(Deserialize)]
struct LimitReq {
    limit: String,
}

async fn task_limit(State(st): State<AppState>, _a: Admin, Path(id): Path<i64>, Json(r): Json<LimitReq>) -> ApiResult<Json<Value>> {
    st.dl.set_task_limit(id, &r.limit).await?;
    Ok(Json(json!({"ok": true})))
}

// ------------------------------------------------------------------ library

async fn library_items(State(st): State<AppState>, _u: SessionUser, Query(q): Query<ItemQuery>) -> ApiResult<Json<Value>> {
    let (items, total) = st.lib.query(&q).await?;
    Ok(Json(json!({"items": items, "total": total})))
}

async fn library_stats(State(st): State<AppState>, _u: SessionUser) -> ApiResult<Json<Value>> {
    Ok(Json(st.lib.stats().await?))
}

async fn library_rescan(State(st): State<AppState>, _a: Admin) -> ApiResult<Json<Value>> {
    let n = st.lib.scan().await?;
    st.ctx.emit(Event::LibraryChanged);
    Ok(Json(json!({"files": n})))
}

async fn library_item(State(st): State<AppState>, _u: SessionUser, Path(id): Path<i64>) -> ApiResult<Json<Value>> {
    Ok(Json(json!(st.lib.get(id).await?)))
}

async fn thumb(State(st): State<AppState>, _u: User, Path(id): Path<i64>, req: Request) -> ApiResult<Response> {
    let item = st.lib.get(id).await?;
    let src = st.lib.abs(&item)?;
    let p = st.lib.media.thumbnail(id, &src, &item.kind, item.mtime).await?;
    let mut r = tower_http::services::ServeFile::new(p)
        .oneshot(req)
        .await
        .unwrap_or_else(|e| match e {})
        .map(Body::new);
    r.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("private, max-age=86400"));
    Ok(r)
}

async fn send_file(path: std::path::PathBuf, req: Request, download: bool) -> ApiResult<Response> {
    if !path.is_file() {
        return Err(AppError::NotFound("file".into()));
    }
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let mut r = tower_http::services::ServeFile::new(&path)
        .oneshot(req)
        .await
        .unwrap_or_else(|e| match e {})
        .map(Body::new);
    let disp = format!(
        "{}; filename*=UTF-8''{}",
        if download { "attachment" } else { "inline" },
        urlencoding::encode(&name)
    );
    if let Ok(v) = HeaderValue::from_str(&disp) {
        r.headers_mut().insert(header::CONTENT_DISPOSITION, v);
    }
    r.headers_mut().insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    Ok(r)
}

fn wants_download(req: &Request) -> bool {
    req.uri().query().map(|q| q.split('&').any(|kv| kv == "download=1")).unwrap_or(false)
}

async fn raw_item(State(st): State<AppState>, _u: User, Path(id): Path<i64>, req: Request) -> ApiResult<Response> {
    let item = st.lib.get(id).await?;
    let p = st.lib.abs(&item)?;
    let dl = wants_download(&req);
    send_file(p, req, dl).await
}

/// Direct file access by library path: /files/<path>?token=... (HTTP Range supported)
async fn serve_file(State(st): State<AppState>, _u: User, Path(path): Path<String>, req: Request) -> ApiResult<Response> {
    let p = util::safe_join(&st.ctx.root, &path)?;
    if p.is_dir() {
        let entries = st.lib.list_dir(&path).await?;
        let token = req
            .uri()
            .query()
            .and_then(|q| q.split('&').find(|kv| kv.starts_with("token=")))
            .unwrap_or("")
            .to_string();
        let mut html = format!("<!doctype html><meta charset=utf-8><title>{0}</title><h3>/{0}</h3><ul>", html_escape(&path));
        for e in entries {
            let href = format!(
                "/files/{}{}?{}",
                e.path.split('/').map(|s| urlencoding::encode(s).into_owned()).collect::<Vec<_>>().join("/"),
                if e.is_dir { "/" } else { "" },
                token
            );
            html.push_str(&format!(
                "<li><a href=\"{}\">{}{}</a></li>",
                href,
                html_escape(&e.name),
                if e.is_dir { "/" } else { "" }
            ));
        }
        return Ok(([(header::CONTENT_TYPE, "text/html; charset=utf-8")], html).into_response());
    }
    let dl = wants_download(&req);
    send_file(p, req, dl).await
}

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

async fn play_info(State(st): State<AppState>, u: SessionUser, Path(id): Path<i64>) -> ApiResult<Json<Value>> {
    let item = st.lib.get(id).await?;
    let token = st.ctx.auth.issue(&u.0.name, &u.0.role, "media", Duration::from_secs(86400));
    let mut item = item;
    if !item.probed && matches!(item.kind.as_str(), "video" | "audio") {
        if let Some(v) = st.lib.media.probe(&st.lib.abs(&item)?).await {
            let (d, w, h, vc, ac) = media::parse_probe(&v);
            item.duration = d;
            item.width = w;
            item.height = h;
            item.vcodec = vc;
            item.acodec = ac;
            let _ = sqlx::query("UPDATE library_items SET probed=1, duration=?, width=?, height=?, vcodec=?, acodec=? WHERE id=?")
                .bind(item.duration)
                .bind(item.width)
                .bind(item.height)
                .bind(&item.vcodec)
                .bind(&item.acodec)
                .bind(id)
                .execute(&st.ctx.db)
                .await;
        }
    }
    let playable = media::Media::browser_playable(&item.ext, item.vcodec.as_deref(), item.acodec.as_deref());
    // sidecar subtitles: same directory, same stem prefix
    let dir = item.rel_path.rsplit_once('/').map(|(d, _)| d.to_string()).unwrap_or_default();
    let stem = item.name.rsplit_once('.').map(|(s, _)| s.to_string()).unwrap_or(item.name.clone());
    let like = if dir.is_empty() { "%".to_string() } else { format!("{dir}/%") };
    let subs: Vec<(i64, String)> = sqlx::query_as("SELECT id, name FROM library_items WHERE kind='subtitle' AND ext IN ('srt','vtt') AND rel_path LIKE ?")
        .bind(like)
        .fetch_all(&st.ctx.db)
        .await?;
    let subs: Vec<Value> = subs
        .into_iter()
        .filter(|(_, n)| n.starts_with(&stem) || n.to_lowercase().starts_with(&stem.to_lowercase()))
        .map(|(sid, n)| json!({"id": sid, "name": n, "url": format!("/api/library/{sid}/vtt?token={token}")}))
        .collect();
    Ok(Json(json!({
        "item": item,
        "direct": format!("/api/library/{id}/raw?token={token}"),
        "download": format!("/api/library/{id}/raw?token={token}&download=1"),
        "hls": if st.lib.media.transcode_available() && item.kind == "video" { Some(format!("/api/library/{id}/hls/index.m3u8?token={token}")) } else { None },
        "browser_playable": playable,
        "subtitles": subs,
        "token": token,
    })))
}

async fn hls(State(st): State<AppState>, u: User, Path((id, file)): Path<(i64, String)>) -> ApiResult<Response> {
    let item = st.lib.get(id).await?;
    let src = st.lib.abs(&item)?;
    let token = st.ctx.auth.issue(&u.name, &u.role, "media", Duration::from_secs(86400));
    let copy = item.vcodec.as_deref() == Some("h264");
    if file == "index.m3u8" {
        if !copy {
            let dur = item
                .duration
                .ok_or_else(|| AppError::NotImplemented("unknown duration (ffprobe missing?)".into()))?;
            let pl = media::vod_playlist(dur, &token);
            return Ok((
                [(header::CONTENT_TYPE, "application/vnd.apple.mpegurl"), (header::CACHE_CONTROL, "no-cache")],
                pl,
            )
                .into_response());
        }
        // stream copy: segment boundaries follow source keyframes, so serve ffmpeg's own (growing) playlist
        let s = st.lib.media.hls_session(id, &src, item.vcodec.as_deref(), 0).await?;
        let pl_path = s.dir.join("live.m3u8");
        for _ in 0..150 {
            if let Ok(pl) = tokio::fs::read_to_string(&pl_path).await {
                if pl.contains(".ts") {
                    let pl: String = pl
                        .lines()
                        .map(|l| {
                            if l.ends_with(".ts") {
                                format!("{l}?token={token}\n")
                            } else {
                                format!("{l}\n")
                            }
                        })
                        .collect();
                    return Ok((
                        [(header::CONTENT_TYPE, "application/vnd.apple.mpegurl"), (header::CACHE_CONTROL, "no-cache")],
                        pl,
                    )
                        .into_response());
                }
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        return Err(AppError::Unavailable("transcoder did not start".into()));
    }
    let n: u64 = file
        .strip_prefix("seg")
        .and_then(|f| f.strip_suffix(".ts"))
        .and_then(|n| n.parse().ok())
        .ok_or_else(|| AppError::NotFound(file.clone()))?;
    let s = st.lib.media.hls_session(id, &src, item.vcodec.as_deref(), if copy { 0 } else { n }).await?;
    let seg = s.dir.join(format!("seg{n}.ts"));
    let pl_path = s.dir.join("live.m3u8");
    let name = format!("seg{n}.ts");
    for _ in 0..300 {
        *s.last_access.lock().unwrap() = std::time::Instant::now();
        let ready = tokio::fs::read_to_string(&pl_path)
            .await
            .map(|pl| pl.lines().any(|l| l == name))
            .unwrap_or(false);
        if ready {
            let data = tokio::fs::read(&seg).await?;
            return Ok(([(header::CONTENT_TYPE, "video/mp2t")], data).into_response());
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    Err(AppError::Unavailable("segment not ready".into()))
}

async fn vtt(State(st): State<AppState>, _u: User, Path(id): Path<i64>) -> ApiResult<Response> {
    let item = st.lib.get(id).await?;
    let bytes = tokio::fs::read(st.lib.abs(&item)?).await?;
    let text = decode_text(&bytes);
    let body = if item.ext == "vtt" { text } else { media::srt_to_vtt(&text) };
    Ok(([(header::CONTENT_TYPE, "text/vtt; charset=utf-8")], body).into_response())
}

/// Subtitles are often GBK/UTF-16 encoded.
fn decode_text(b: &[u8]) -> String {
    if b.starts_with(&[0xFF, 0xFE]) {
        let u: Vec<u16> = b[2..].as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
        return String::from_utf16_lossy(&u);
    }
    if b.starts_with(&[0xFE, 0xFF]) {
        let u: Vec<u16> = b[2..].as_chunks::<2>().0.iter().map(|c| u16::from_be_bytes(*c)).collect();
        return String::from_utf16_lossy(&u);
    }
    String::from_utf8_lossy(b).into_owned()
}

// ------------------------------------------------------------------ file manager

#[derive(Deserialize)]
struct PathQ {
    #[serde(default)]
    path: String,
}

async fn fs_list(State(st): State<AppState>, _u: SessionUser, Query(q): Query<PathQ>) -> ApiResult<Json<Value>> {
    Ok(Json(json!({"path": q.path.trim_matches('/'), "entries": st.lib.list_dir(&q.path).await?})))
}

async fn fs_mkdir(State(st): State<AppState>, _a: Admin, Json(q): Json<PathQ>) -> ApiResult<Json<Value>> {
    st.lib.mkdir(&q.path).await?;
    Ok(Json(json!({"ok": true})))
}

#[derive(Deserialize)]
struct RenameReq {
    from: String,
    to: String,
}

async fn fs_rename(State(st): State<AppState>, _a: Admin, Json(r): Json<RenameReq>) -> ApiResult<Json<Value>> {
    Ok(Json(json!({"path": st.lib.rename(&r.from, &r.to).await?})))
}

#[derive(Deserialize)]
struct DeleteReq {
    paths: Vec<String>,
}

async fn fs_delete(State(st): State<AppState>, _a: Admin, Json(r): Json<DeleteReq>) -> ApiResult<Json<Value>> {
    for p in &r.paths {
        st.lib.delete(p).await?;
    }
    Ok(Json(json!({"ok": true})))
}

async fn fs_upload(State(st): State<AppState>, _a: Admin, Query(q): Query<PathQ>, mut mp: Multipart) -> ApiResult<Json<Value>> {
    use tokio::io::AsyncWriteExt;
    let dir = util::safe_join(&st.ctx.root, &q.path)?;
    tokio::fs::create_dir_all(&dir).await?;
    let mut saved = vec![];
    while let Some(mut f) = mp.next_field().await.map_err(|e| AppError::bad(e.to_string()))? {
        let Some(name) = f.file_name().map(str::to_string) else { continue };
        // browsers send "folder/sub/file" for directory uploads
        let mut target = dir.clone();
        let parts: Vec<String> = name
            .split(['/', '\\'])
            .filter(|s| !s.is_empty() && *s != "." && *s != "..")
            .map(util::sanitize_name)
            .collect();
        for p in &parts {
            target.push(p);
        }
        if parts.is_empty() {
            continue;
        }
        if let Some(parent) = target.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }
        let target = util::unique_path(&target);
        let tmp = target.with_extension("rhpart");
        let mut out = tokio::fs::File::create(&tmp).await?;
        let res: Result<(), AppError> = async {
            while let Some(chunk) = f.chunk().await.map_err(|e| AppError::bad(e.to_string()))? {
                out.write_all(&chunk).await?;
            }
            out.flush().await?;
            Ok(())
        }
        .await;
        drop(out);
        if let Err(e) = res {
            let _ = tokio::fs::remove_file(&tmp).await;
            return Err(e);
        }
        tokio::fs::rename(&tmp, &target).await?;
        st.lib.index_path(&target).await;
        saved.push(util::rel_path(&st.ctx.root, &target).unwrap_or_default());
    }
    st.ctx.emit(Event::LibraryChanged);
    Ok(Json(json!({"saved": saved})))
}

#[derive(Deserialize)]
struct ReclassifyReq {
    path: String,
    category: String,
    title: String,
    #[serde(default)]
    year: Option<u32>,
    #[serde(default)]
    season: Option<u32>,
}

async fn fs_reclassify(State(st): State<AppState>, _a: Admin, Json(r): Json<ReclassifyReq>) -> ApiResult<Json<Value>> {
    let c = Classification {
        category: r.category,
        title: r.title,
        year: r.year,
        season: r.season,
        confidence: 1.0,
        method: "manual".into(),
    };
    Ok(Json(json!({"path": st.org.reclassify(&r.path, c).await?})))
}

// ------------------------------------------------------------------ organize

async fn organize_run(State(st): State<AppState>, _a: Admin) -> ApiResult<Json<Value>> {
    Ok(Json(json!({"organized": st.org.organize_incoming().await?})))
}

#[derive(Deserialize)]
struct PreviewReq {
    name: String,
    #[serde(default)]
    files: Vec<String>,
}

/// Classify a name (and optional file list) without touching the disk.
async fn organize_preview(State(st): State<AppState>, _u: SessionUser, Json(r): Json<PreviewReq>) -> ApiResult<Json<Value>> {
    let files: Vec<crate::organize::classify::FileInfo> = if r.files.is_empty() {
        vec![crate::organize::classify::FileInfo { rel: r.name.clone(), size: 1 }]
    } else {
        r.files
            .iter()
            .map(|f| crate::organize::classify::FileInfo { rel: f.clone(), size: 1 })
            .collect()
    };
    let c = st.org.classify(&r.name, &files).await;
    let dir = st.org.target_dir(&c);
    Ok(Json(
        json!({"classification": c, "target": dir.to_string_lossy().replace('\\', "/"), "parsed": crate::organize::parser::parse(&r.name)}),
    ))
}

// ------------------------------------------------------------------ rss

async fn rss_list(State(st): State<AppState>, _u: SessionUser) -> ApiResult<Json<Value>> {
    let rows = sqlx::query_as::<_, rss_feed::Subscription>("SELECT * FROM rss_subscriptions ORDER BY id")
        .fetch_all(&st.ctx.db)
        .await?;
    Ok(Json(json!(rows)))
}

async fn rss_add(State(st): State<AppState>, _a: Admin, Json(s): Json<rss_feed::Subscription>) -> ApiResult<Json<Value>> {
    if !s.url.starts_with("http") {
        return Err(AppError::bad("invalid feed url"));
    }
    if !s.filter.is_empty() {
        regex::Regex::new(&s.filter).map_err(|e| AppError::bad(format!("invalid filter regex: {e}")))?;
    }
    let r = sqlx::query("INSERT INTO rss_subscriptions(name, url, filter, enabled) VALUES (?,?,?,?)")
        .bind(&s.name)
        .bind(&s.url)
        .bind(&s.filter)
        .bind(s.enabled)
        .execute(&st.ctx.db)
        .await?;
    let id = r.last_insert_rowid();
    let (ctx, dl) = (st.ctx.clone(), st.dl.clone());
    tokio::spawn(async move {
        if let Ok(sub) = sqlx::query_as::<_, rss_feed::Subscription>("SELECT * FROM rss_subscriptions WHERE id=?")
            .bind(id)
            .fetch_one(&ctx.db)
            .await
        {
            let _ = rss_feed::check(&ctx, &dl, &sub).await;
        }
    });
    Ok(Json(json!({"id": id})))
}

async fn rss_update(State(st): State<AppState>, _a: Admin, Path(id): Path<i64>, Json(s): Json<rss_feed::Subscription>) -> ApiResult<Json<Value>> {
    if !s.filter.is_empty() {
        regex::Regex::new(&s.filter).map_err(|e| AppError::bad(format!("invalid filter regex: {e}")))?;
    }
    sqlx::query("UPDATE rss_subscriptions SET name=?, url=?, filter=?, enabled=? WHERE id=?")
        .bind(&s.name)
        .bind(&s.url)
        .bind(&s.filter)
        .bind(s.enabled)
        .bind(id)
        .execute(&st.ctx.db)
        .await?;
    Ok(Json(json!({"ok": true})))
}

async fn rss_delete(State(st): State<AppState>, _a: Admin, Path(id): Path<i64>) -> ApiResult<Json<Value>> {
    sqlx::query("DELETE FROM rss_subscriptions WHERE id=?").bind(id).execute(&st.ctx.db).await?;
    sqlx::query("DELETE FROM rss_seen WHERE sub_id=?").bind(id).execute(&st.ctx.db).await?;
    Ok(Json(json!({"ok": true})))
}

async fn rss_check(State(st): State<AppState>, _a: Admin, Path(id): Path<i64>) -> ApiResult<Json<Value>> {
    let sub = sqlx::query_as::<_, rss_feed::Subscription>("SELECT * FROM rss_subscriptions WHERE id=?")
        .bind(id)
        .fetch_one(&st.ctx.db)
        .await?;
    match rss_feed::check(&st.ctx, &st.dl, &sub).await {
        Ok(n) => Ok(Json(json!({"added": n}))),
        Err(e) => {
            let msg = format!("{e:#}");
            sqlx::query("UPDATE rss_subscriptions SET last_checked=?, last_error=? WHERE id=?")
                .bind(util::now())
                .bind(&msg)
                .bind(id)
                .execute(&st.ctx.db)
                .await?;
            Err(AppError::bad(msg))
        }
    }
}

#[derive(Deserialize)]
struct FeedQ {
    #[serde(default)]
    category: String,
    #[serde(default)]
    kind: String,
}

/// RSS feed of recently added library items, consumable by podcast apps / media players.
async fn rss_library(State(st): State<AppState>, u: User, headers: HeaderMap, Query(q): Query<FeedQ>) -> ApiResult<Response> {
    if !st.ctx.cfg().share.rss_feed {
        return Err(AppError::NotFound("rss feed disabled".into()));
    }
    let iq = ItemQuery {
        category: q.category.clone(),
        kind: q.kind,
        size: 200,
        ..Default::default()
    };
    let (items, _) = st.lib.query(&iq).await?;
    let base = base_url(&st, &headers);
    let token = st.ctx.auth.issue(&u.name, "viewer", "feed", Duration::from_secs(365 * 86400));
    let title = if q.category.is_empty() {
        "ResHub".to_string()
    } else {
        format!("ResHub - {}", q.category)
    };
    let xml = rss_feed::library_feed(&items, &base, &token, &title);
    Ok(([(header::CONTENT_TYPE, "application/rss+xml; charset=utf-8")], xml).into_response())
}

fn base_url(st: &AppState, headers: &HeaderMap) -> String {
    let p = st.ctx.cfg().server.public_url;
    if !p.is_empty() {
        return p.trim_end_matches('/').to_string();
    }
    let host = headers
        .get("x-forwarded-host")
        .or(headers.get(header::HOST))
        .and_then(|v| v.to_str().ok())
        .unwrap_or("localhost");
    let proto = headers.get("x-forwarded-proto").and_then(|v| v.to_str().ok()).unwrap_or("http");
    format!("{proto}://{host}")
}

// ------------------------------------------------------------------ system & settings

async fn status(State(st): State<AppState>, _a: Admin) -> ApiResult<Json<Value>> {
    let cfg = st.ctx.cfg();
    let a = &st.dl.aria2;
    let disk = |p: &std::path::Path| json!({"path": p.to_string_lossy(), "free": util::disk_free(p), "total": util::disk_total(p)});
    let (tasks,): (i64,) = sqlx::query_as(&format!("SELECT COUNT(*) FROM tasks WHERE status IN {}", crate::download::ACTIVE_STATES))
        .fetch_one(&st.ctx.db)
        .await?;
    let (files, bytes): (i64, i64) = sqlx::query_as("SELECT COUNT(*), COALESCE(SUM(size),0) FROM library_items")
        .fetch_one(&st.ctx.db)
        .await?;
    Ok(Json(json!({
        "version": env!("CARGO_PKG_VERSION"),
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "profile": cfg.profile,
        "uptime": st.ctx.started.elapsed().as_secs(),
        "aria2": {"running": a.is_up(), "version": a.version.lock().unwrap().clone(), "binary": a.binary.lock().unwrap().clone(), "error": a.last_error.lock().unwrap().clone()},
        "ffmpeg": {"path": st.ctx.ffmpeg, "ffprobe": st.ctx.ffprobe, "transcode": st.lib.media.transcode_available(), "hw_encoder": st.lib.media.hw.lock().unwrap().clone()},
        "ai": {"enabled": cfg.ai.enabled, "model": cfg.ai.model},
        "search": {"providers": st.search.provider_names()},
        "shares": {
            "http": "/files/",
            "webdav": if cfg.share.webdav { Some("/dav/") } else { None },
            "ftp": if cfg.share.ftp.enabled { Some(cfg.share.ftp.listen.clone()) } else { None },
            "rss": if cfg.share.rss_feed { Some("/rss/library.xml") } else { None },
            "smb": st.smb.status(),
        },
        "library": {"root": st.ctx.root, "files": files, "bytes": bytes, "disk": disk(&st.ctx.root)},
        "incoming": disk(&st.ctx.incoming),
        "active_tasks": tasks,
    })))
}

async fn list_proxies(State(st): State<AppState>, _a: Admin) -> Json<Value> {
    Json(json!(st.ctx.cfg().proxies))
}

async fn get_settings(State(st): State<AppState>, _a: Admin) -> Json<Value> {
    Json(json!(st.ctx.raw_cfg().masked()))
}

async fn put_settings(State(st): State<AppState>, _a: Admin, Json(mut new): Json<crate::config::Config>) -> ApiResult<Json<Value>> {
    let old = st.ctx.raw_cfg();
    new.restore_secrets(&old);
    let bad = new.download_proxy_errors();
    if !bad.is_empty() {
        return Err(AppError::bad(bad.join("；")));
    }
    // fields that need a process restart are kept but reported
    let mut restart = vec![];
    if new.server.listen != old.server.listen
        || new.server.data_dir != old.server.data_dir
        || new.library.root != old.library.root
        || new.library.incoming != old.library.incoming
    {
        restart.push("server/library paths");
    }
    if serde_json::to_value(&new.share.ftp).ok() != serde_json::to_value(&old.share.ftp).ok()
        || serde_json::to_value(&new.share.smb).ok() != serde_json::to_value(&old.share.smb).ok()
    {
        restart.push("ftp/smb");
    }
    crate::config::save(&st.ctx.cfg_path, &new)?;
    let aria_changed =
        serde_json::to_value(&new.aria2).ok() != serde_json::to_value(&old.aria2).ok() || new.download_default_proxy() != old.download_default_proxy();
    let search_changed = serde_json::to_value(&new.search).ok() != serde_json::to_value(&old.search).ok() || new.proxies != old.proxies;
    let only_limits = {
        let mut a = new.aria2.clone();
        a.max_download_limit = old.aria2.max_download_limit.clone();
        a.max_upload_limit = old.aria2.max_upload_limit.clone();
        a.max_concurrent = old.aria2.max_concurrent;
        serde_json::to_value(&a).ok() == serde_json::to_value(&old.aria2).ok()
    };
    st.ctx.set_cfg(new);
    if search_changed {
        // a new proxy / timeout / source list deserves a fresh chance for every source
        st.search.reset();
    }
    if aria_changed {
        if only_limits {
            st.dl.apply_global().await;
        } else {
            st.dl.aria2.restart();
        }
    }
    Ok(Json(json!({"ok": true, "restart_required": restart})))
}

// ------------------------------------------------------------------ websocket

async fn ws(State(st): State<AppState>, _u: SessionUser, up: WebSocketUpgrade) -> Response {
    up.on_upgrade(move |sock| ws_loop(st, sock))
}

async fn ws_loop(st: AppState, mut sock: WebSocket) {
    let mut rx = st.ctx.events.subscribe();
    let (live, global) = st.dl.live();
    let hello = Event::Tasks { tasks: json!(live), global };
    if sock.send(Message::Text(serde_json::to_string(&hello).unwrap().into())).await.is_err() {
        return;
    }
    loop {
        tokio::select! {
            ev = rx.recv() => match ev {
                Ok(e) => {
                    if sock.send(Message::Text(serde_json::to_string(&e).unwrap().into())).await.is_err() { break; }
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(_) => break,
            },
            m = sock.recv() => match m {
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                _ => {}
            }
        }
    }
}

pub fn ok_status() -> StatusCode {
    StatusCode::OK
}
