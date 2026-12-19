use crate::server::AppState;
use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use base64::Engine;
use dav_server::{fakels::FakeLs, localfs::LocalFs, DavConfig, DavHandler, DavMethodSet};

pub fn handler(root: &std::path::Path) -> DavHandler {
    DavHandler::builder()
        .filesystem(LocalFs::new(root, false, false, cfg!(target_os = "macos")))
        .locksystem(FakeLs::new())
        .strip_prefix("/dav")
        .autoindex(true)
        .build_handler()
}

fn unauthorized() -> Response {
    (
        StatusCode::UNAUTHORIZED,
        [(header::WWW_AUTHENTICATE, "Basic realm=\"ResHub\", charset=\"UTF-8\"")],
        "authentication required",
    )
        .into_response()
}

/// WebDAV endpoint at /dav (HTTP Basic auth; viewers get read-only access).
pub async fn serve(State(st): State<AppState>, req: Request) -> Response {
    if !st.ctx.cfg().share.webdav {
        return StatusCode::NOT_FOUND.into_response();
    }
    let creds = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Basic "))
        .and_then(|b| base64::engine::general_purpose::STANDARD.decode(b.trim()).ok())
        .and_then(|b| String::from_utf8(b).ok())
        .and_then(|s| s.split_once(':').map(|(u, p)| (u.to_string(), p.to_string())));
    let Some((user, pw)) = creds else { return unauthorized() };
    let Some(role) = st.ctx.auth.login(&st.ctx.db, &user, &pw).await else {
        return unauthorized();
    };
    let mut cfg = DavConfig::new().principal(user);
    if role != "admin" {
        cfg = cfg.methods(DavMethodSet::WEBDAV_RO);
    }
    let resp = st.dav.handle_with(cfg, req).await;
    let (parts, body) = resp.into_parts();
    let changed = matches!(parts.status.as_u16(), 201 | 204);
    if changed && role == "admin" {
        st.ctx.emit(crate::ctx::Event::LibraryChanged);
    }
    Response::from_parts(parts, Body::new(body))
}
