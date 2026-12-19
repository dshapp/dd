//! End-to-end: real aria2 downloads from a local HTTP server, then auto organize and serve.
use std::path::Path;
use std::time::Duration;

async fn start_file_server(dir: &Path) -> String {
    let app = axum::Router::new().fallback_service(tower_http::services::ServeDir::new(dir));
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    format!("http://{addr}")
}

async fn start_app(dir: &Path) -> (String, reshub::server::AppState) {
    let cfg = dir.join("reshub.toml");
    std::fs::write(
        &cfg,
        "[server]\ndata_dir='data'\n[library]\nroot='library'\nincoming='downloads'\nmin_free_space_mb=0\nwatch=false\n[aria2]\nsplit=8\nmin_split_size='1M'\nbt_trackers=[]\n[search]\nbuiltin=[]\n[share.smb]\nenabled=false\n",
    )
    .unwrap();
    let app = reshub::build(&cfg, true).await.unwrap();
    let st = app.state.clone();
    let router = reshub::server::router(app.state);
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(l, router).await.unwrap() });
    (format!("http://{addr}"), st)
}

fn pattern(n: usize) -> Vec<u8> {
    (0..n).map(|i| ((i * 31 + i / 7919) % 251) as u8).collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn download_organize_serve() {
    if reshub::util::which("aria2c").is_none() {
        eprintln!("aria2c not installed, skipping");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let srv_dir = tmp.path().join("srv");
    std::fs::create_dir_all(&srv_dir).unwrap();
    let content = pattern(24 * 1024 * 1024 + 123);
    let fname = "The.Matrix.1999.1080p.BluRay.x264-GRP.mp4";
    std::fs::write(srv_dir.join(fname), &content).unwrap();
    let files_url = start_file_server(&srv_dir).await;

    let app_dir = tmp.path().join("app");
    std::fs::create_dir_all(&app_dir).unwrap();
    let (base, st) = start_app(&app_dir).await;
    let pw = std::fs::read_to_string(app_dir.join("data/initial_admin_password.txt")).unwrap();
    let pw = pw.lines().find_map(|l| l.strip_prefix("password: ")).unwrap().to_string();

    let c = reqwest::Client::new();
    // auth required
    assert_eq!(c.get(format!("{base}/api/tasks")).send().await.unwrap().status(), 401);
    let bad = c
        .post(format!("{base}/api/auth/login"))
        .json(&serde_json::json!({"username":"admin","password":"nope"}))
        .send()
        .await
        .unwrap();
    assert_eq!(bad.status(), 401);
    let login: serde_json::Value = c
        .post(format!("{base}/api/auth/login"))
        .json(&serde_json::json!({"username":"admin","password":pw}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let token = login["token"].as_str().unwrap().to_string();

    // wait for aria2
    for _ in 0..100 {
        if st.dl.aria2.is_up() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(st.dl.aria2.is_up(), "aria2 did not start: {:?}", st.dl.aria2.last_error.lock().unwrap());

    let r: serde_json::Value = c
        .post(format!("{base}/api/tasks"))
        .bearer_auth(&token)
        .json(&serde_json::json!({"uris": [format!("{files_url}/{fname}")], "options": {"max_download_limit": "4M"}}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let id = r["added"][0]["id"].as_i64().unwrap_or_else(|| panic!("{r}"));

    // let it make progress, then simulate a crash of the download engine -> must resume, not restart
    let mut saw_partial = false;
    for _ in 0..100 {
        let t = st.dl.get(id).await.unwrap();
        if t.completed > 2 * 1024 * 1024 && t.completed < t.total {
            saw_partial = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(saw_partial, "never observed partial progress");
    st.dl.pause(id).await.unwrap();
    st.dl.aria2.restart();
    tokio::time::sleep(Duration::from_millis(500)).await;
    for _ in 0..100 {
        if st.dl.aria2.is_up() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let before = st.dl.get(id).await.unwrap().completed;
    st.dl.set_task_limit(id, "0").await.ok();
    st.dl.resume(id).await.unwrap();
    // remove the speed limit after restart via a fresh task option
    let _ = st.dl.set_task_limit(id, "0").await;

    // wait for completion + organize
    let mut task = st.dl.get(id).await.unwrap();
    for _ in 0..600 {
        task = st.dl.get(id).await.unwrap();
        if task.status == "organized" || task.status == "error" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(task.status, "organized", "task: {task:?}");
    assert!(before > 0);
    let rel = "Movies/The Matrix (1999)/The.Matrix.1999.1080p.BluRay.x264-GRP.mp4";
    let dest = st.ctx.root.join(rel);
    let got = std::fs::read(&dest).unwrap();
    assert_eq!(got.len(), content.len());
    assert!(got == content, "content mismatch after resume");
    assert!(!st.ctx.incoming.join(id.to_string()).exists(), "incoming task dir should be cleaned");

    // library listing + HTTP Range access
    let items: serde_json::Value = c
        .get(format!("{base}/api/library/items?q=Matrix"))
        .bearer_auth(&token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(items["total"], 1, "{items}");
    let enc: String = rel.split('/').map(|s| urlencoding::encode(s).into_owned()).collect::<Vec<_>>().join("/");
    let resp = c
        .get(format!("{base}/files/{enc}?token={token}"))
        .header("Range", "bytes=100-199")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 206);
    assert_eq!(resp.bytes().await.unwrap().as_ref(), &content[100..200]);
    // traversal is rejected
    let resp = c.get(format!("{base}/files/..%2F..%2Fetc%2Fpasswd?token={token}")).send().await.unwrap();
    assert!(resp.status().is_client_error());

    // WebDAV
    let resp = c
        .request(reqwest::Method::from_bytes(b"PROPFIND").unwrap(), format!("{base}/dav/Movies/"))
        .basic_auth("admin", Some(&pw))
        .header("Depth", "1")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 207);
    assert!(resp.text().await.unwrap().contains("The%20Matrix%20"));
    let resp = c
        .request(reqwest::Method::from_bytes(b"PROPFIND").unwrap(), format!("{base}/dav/"))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 401);

    // RSS feed
    let xml = c
        .get(format!("{base}/rss/library.xml?token={token}"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    let ch = rss::Channel::read_from(xml.as_bytes()).unwrap();
    assert_eq!(ch.items().len(), 1);
    let enclosure = ch.items()[0].enclosure().unwrap().url().to_string();
    let r = c.get(&enclosure).header("Range", "bytes=0-9").send().await.unwrap();
    assert_eq!(r.status(), 206);

    // organize log + undo moves the file back
    let log: serde_json::Value = c
        .get(format!("{base}/api/organize/log"))
        .bearer_auth(&token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let batch = log[0]["batch"].as_str().unwrap().to_string();
    let r = c.post(format!("{base}/api/organize/undo/{batch}")).bearer_auth(&token).send().await.unwrap();
    assert_eq!(r.status(), 200, "{}", r.text().await.unwrap());
    assert!(!dest.exists());
    assert!(!st.ctx.root.join("Movies").exists(), "empty dirs pruned");
    assert_eq!(st.dl.get(id).await.unwrap().status, "complete");

    // manual re-organize of the task through the API
    let r: serde_json::Value = c
        .post(format!("{base}/api/tasks/{id}/organize"))
        .bearer_auth(&token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(r["to"], rel);

    // classifier preview
    let p: serde_json::Value = c
        .post(format!("{base}/api/organize/preview"))
        .bearer_auth(&token)
        .json(&serde_json::json!({"name": "Breaking.Bad.S02E03.720p.mkv"}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(p["target"], "TV Shows/Breaking Bad/Season 02");

    // status endpoint
    let s: serde_json::Value = c
        .get(format!("{base}/api/system/status"))
        .bearer_auth(&token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(s["aria2"]["running"], true);
    st.dl.aria2.shutdown().await;
}
