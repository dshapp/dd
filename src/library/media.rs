//! ffprobe metadata, thumbnails and on-demand HLS transcoding.
use crate::ctx::Ctx;
use crate::error::{ApiResult, AppError};
use crate::util;
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::{Notify, Semaphore};

pub const SEGMENT_SECS: f64 = 6.0;

pub struct HlsSession {
    pub dir: PathBuf,
    pub last_access: Mutex<Instant>,
    pub child: tokio::sync::Mutex<Option<tokio::process::Child>>,
    pub start_segment: Mutex<u64>,
}

pub struct Media {
    ctx: Arc<Ctx>,
    wake: Notify,
    thumb_sem: Semaphore,
    pub sessions: Mutex<HashMap<String, Arc<HlsSession>>>,
    pub hw: Mutex<Option<String>>,
}

impl Media {
    pub fn new(ctx: Arc<Ctx>) -> Arc<Self> {
        let jobs = ctx.cfg().transcode.max_jobs.max(1);
        let m = Arc::new(Self {
            ctx,
            wake: Notify::new(),
            thumb_sem: Semaphore::new(jobs),
            sessions: Mutex::new(HashMap::new()),
            hw: Mutex::new(None),
        });
        let me = m.clone();
        tokio::spawn(async move { me.detect_hw().await });
        let me = m.clone();
        tokio::spawn(async move { me.reaper().await });
        m
    }

    pub fn wake(&self) {
        self.wake.notify_one();
    }

    pub fn transcode_available(&self) -> bool {
        self.ctx.ffmpeg.is_some() && self.ctx.cfg().transcode.enabled && self.ctx.cfg().profile != "lowmem"
    }

    /// Background worker filling in duration / resolution / codecs of new media.
    pub fn start_prober(self: Arc<Self>) {
        if self.ctx.ffprobe.is_none() {
            tracing::info!("ffprobe not found: media details & transcoding decisions limited");
            return;
        }
        tokio::spawn(async move {
            loop {
                let rows: Vec<(i64, String)> = sqlx::query_as("SELECT id, rel_path FROM library_items WHERE probed=0 AND kind IN ('video','audio') LIMIT 20")
                    .fetch_all(&self.ctx.db)
                    .await
                    .unwrap_or_default();
                if rows.is_empty() {
                    let _ = tokio::time::timeout(Duration::from_secs(300), self.wake.notified()).await;
                    continue;
                }
                for (id, rel) in rows {
                    let p = self.ctx.root.join(&rel);
                    let info = self.probe(&p).await;
                    let (dur, w, h, vc, ac) = match &info {
                        Some(v) => parse_probe(v),
                        None => (None, None, None, None, None),
                    };
                    let _ = sqlx::query("UPDATE library_items SET probed=1, duration=?, width=?, height=?, vcodec=?, acodec=? WHERE id=?")
                        .bind(dur)
                        .bind(w)
                        .bind(h)
                        .bind(vc)
                        .bind(ac)
                        .bind(id)
                        .execute(&self.ctx.db)
                        .await;
                }
            }
        });
    }

    pub async fn probe(&self, p: &Path) -> Option<Value> {
        let bin = self.ctx.ffprobe.as_ref()?;
        let out = tokio::time::timeout(
            Duration::from_secs(30),
            util::command(bin)
                .args(["-v", "error", "-print_format", "json", "-show_format", "-show_streams"])
                .arg(p)
                .output(),
        )
        .await
        .ok()?
        .ok()?;
        serde_json::from_slice(&out.stdout).ok()
    }

    fn thumb_path(&self, id: i64) -> PathBuf {
        self.ctx.data_dir.join("thumbs").join(format!("{}", id % 256)).join(format!("{id}.jpg"))
    }

    /// Get (generating if needed) a JPEG thumbnail for an image or video.
    pub async fn thumbnail(&self, id: i64, src: &Path, kind: &str, mtime: i64) -> ApiResult<PathBuf> {
        let out = self.thumb_path(id);
        if let Ok(md) = std::fs::metadata(&out) {
            let tm = md
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);
            if tm >= mtime {
                return Ok(out);
            }
        }
        if !self.ctx.cfg().transcode.thumbnails {
            return Err(AppError::NotFound("thumbnails disabled".into()));
        }
        let _permit = self.thumb_sem.acquire().await.map_err(|e| AppError::Internal(e.into()))?;
        tokio::fs::create_dir_all(out.parent().unwrap()).await?;
        // releases often ship a poster/cover image next to the media: prefer it (works without ffmpeg)
        if matches!(kind, "video" | "audio") {
            if let Some(poster) = sibling_poster(src) {
                if self.image_thumb(&poster, &out).await.is_ok() {
                    return Ok(out);
                }
            }
        }
        match kind {
            "image" => {
                let (s, o) = (src.to_path_buf(), out.clone());
                let res = tokio::task::spawn_blocking(move || -> anyhow::Result<()> {
                    let img = image::ImageReader::open(&s)?.with_guessed_format()?.decode()?;
                    let t = img.thumbnail(400, 400).to_rgb8();
                    t.save_with_format(&o, image::ImageFormat::Jpeg)?;
                    Ok(())
                })
                .await
                .map_err(|e| AppError::Internal(e.into()))?;
                if res.is_err() {
                    // formats the image crate can't decode (heic, raw...) -> try ffmpeg
                    self.ffmpeg_thumb(src, &out, 0.0).await?;
                }
            }
            "video" => {
                let dur: Option<f64> = sqlx::query_as::<_, (Option<f64>,)>("SELECT duration FROM library_items WHERE id=?")
                    .bind(id)
                    .fetch_optional(&self.ctx.db)
                    .await?
                    .and_then(|r| r.0);
                let at = dur.map(|d| (d * 0.1).min(300.0)).unwrap_or(10.0);
                if self.ffmpeg_thumb(src, &out, at).await.is_err() {
                    self.ffmpeg_thumb(src, &out, 0.0).await?;
                }
            }
            "audio" => self.ffmpeg_thumb(src, &out, -1.0).await?,
            _ => return Err(AppError::NotFound("no thumbnail".into())),
        }
        Ok(out)
    }

    async fn image_thumb(&self, src: &Path, out: &Path) -> anyhow::Result<()> {
        let (s, o) = (src.to_path_buf(), out.to_path_buf());
        tokio::task::spawn_blocking(move || -> anyhow::Result<()> {
            let img = image::ImageReader::open(&s)?.with_guessed_format()?.decode()?;
            img.thumbnail(400, 400).to_rgb8().save_with_format(&o, image::ImageFormat::Jpeg)?;
            Ok(())
        })
        .await?
    }

    async fn ffmpeg_thumb(&self, src: &Path, out: &Path, at: f64) -> ApiResult<()> {
        let bin = self.ctx.ffmpeg.as_ref().ok_or_else(|| AppError::NotFound("ffmpeg not available".into()))?;
        let mut c = util::command(bin);
        c.args(["-y", "-v", "error"]);
        if at > 0.0 {
            c.args(["-ss", &format!("{at:.1}")]);
        }
        c.arg("-i").arg(src);
        if at < 0.0 {
            c.args(["-an", "-map", "0:v:0?"]); // embedded cover art
        }
        c.args(["-frames:v", "1", "-vf", "scale='min(400,iw)':-2", "-q:v", "5"]).arg(out);
        let st = tokio::time::timeout(Duration::from_secs(60), c.status())
            .await
            .map_err(|_| AppError::Internal(anyhow::anyhow!("thumbnail timeout")))??;
        if !st.success() || !out.exists() {
            return Err(AppError::NotFound("could not create thumbnail".into()));
        }
        Ok(())
    }

    async fn detect_hw(&self) {
        let pref = self.ctx.cfg().transcode.hw_accel;
        let Some(ff) = self.ctx.ffmpeg.clone() else { return };
        if pref == "none" {
            return;
        }
        let out = match util::command(&ff).args(["-hide_banner", "-encoders"]).output().await {
            Ok(o) => String::from_utf8_lossy(&o.stdout).to_string(),
            Err(_) => return,
        };
        let cands: Vec<(&str, &str)> = vec![
            ("videotoolbox", "h264_videotoolbox"),
            ("nvenc", "h264_nvenc"),
            ("qsv", "h264_qsv"),
            ("vaapi", "h264_vaapi"),
        ];
        for (name, enc) in cands {
            if (pref == "auto" || pref == name) && out.contains(enc) {
                if name == "vaapi" && !Path::new("/dev/dri/renderD128").exists() {
                    continue;
                }
                if name == "videotoolbox" && !cfg!(target_os = "macos") {
                    continue;
                }
                // verify the encoder actually works on this machine
                let ok = util::command(&ff)
                    .args([
                        "-v",
                        "error",
                        "-f",
                        "lavfi",
                        "-i",
                        "color=c=black:s=256x256:d=0.1",
                        "-c:v",
                        enc,
                        "-f",
                        "null",
                        "-",
                    ])
                    .status()
                    .await
                    .map(|s| s.success())
                    .unwrap_or(false);
                if ok {
                    tracing::info!("hardware video encoder: {enc}");
                    *self.hw.lock().unwrap() = Some(enc.to_string());
                    return;
                }
            }
        }
    }

    pub fn video_encoder(&self) -> String {
        self.hw.lock().unwrap().clone().unwrap_or_else(|| "libx264".into())
    }

    /// Kill idle transcoding sessions.
    async fn reaper(&self) {
        loop {
            tokio::time::sleep(Duration::from_secs(15)).await;
            let idle: Vec<(String, Arc<HlsSession>)> = {
                let mut m = self.sessions.lock().unwrap();
                let keys: Vec<String> = m
                    .iter()
                    .filter(|(_, s)| s.last_access.lock().unwrap().elapsed() > Duration::from_secs(90))
                    .map(|(k, _)| k.clone())
                    .collect();
                keys.into_iter().filter_map(|k| m.remove(&k).map(|s| (k, s))).collect()
            };
            for (k, s) in idle {
                tracing::info!("stopping idle transcode {k}");
                if let Some(mut c) = s.child.lock().await.take() {
                    let _ = c.kill().await;
                }
                let _ = tokio::fs::remove_dir_all(&s.dir).await;
            }
        }
    }

    /// Whether a browser can play this file directly.
    pub fn browser_playable(ext: &str, vcodec: Option<&str>, acodec: Option<&str>) -> bool {
        let container_ok = matches!(
            ext,
            "mp4" | "m4v" | "webm" | "mov" | "mp3" | "m4a" | "aac" | "ogg" | "oga" | "opus" | "wav" | "flac"
        );
        let v_ok = vcodec.map(|v| matches!(v, "h264" | "vp8" | "vp9" | "av1" | "mjpeg" | "png")).unwrap_or(true);
        let a_ok = acodec
            .map(|a| matches!(a, "aac" | "mp3" | "opus" | "vorbis" | "flac" | "pcm_s16le" | "pcm_s24le" | "alac"))
            .unwrap_or(true);
        container_ok && v_ok && a_ok
    }

    /// Start (or reuse) an HLS session for an item beginning at a given segment.
    pub async fn hls_session(&self, id: i64, src: &Path, vcodec: Option<&str>, start_seg: u64) -> ApiResult<Arc<HlsSession>> {
        if !self.transcode_available() {
            return Err(AppError::NotImplemented("transcoding unavailable (ffmpeg not found or disabled)".into()));
        }
        let key = id.to_string();
        let existing = self.sessions.lock().unwrap().get(&key).cloned();
        if let Some(s) = &existing {
            *s.last_access.lock().unwrap() = Instant::now();
            let cur = *s.start_segment.lock().unwrap();
            // reuse while the requested segment is produced already or coming soon
            let produced = count_segments(&s.dir);
            if start_seg >= cur && start_seg <= cur + produced + 4 {
                return Ok(s.clone());
            }
        }
        let max = self.ctx.cfg().transcode.max_jobs.max(1);
        if existing.is_none() && self.sessions.lock().unwrap().len() >= max {
            return Err(AppError::Unavailable("too many concurrent transcodes".into()));
        }
        let dir = self.ctx.data_dir.join("hls").join(&key);
        let s = match existing {
            Some(s) => {
                if let Some(mut c) = s.child.lock().await.take() {
                    let _ = c.kill().await;
                }
                s
            }
            None => {
                let s = Arc::new(HlsSession {
                    dir: dir.clone(),
                    last_access: Mutex::new(Instant::now()),
                    child: tokio::sync::Mutex::new(None),
                    start_segment: Mutex::new(0),
                });
                self.sessions.lock().unwrap().insert(key.clone(), s.clone());
                s
            }
        };
        let _ = tokio::fs::remove_dir_all(&dir).await;
        tokio::fs::create_dir_all(&dir).await?;
        let ff = self.ctx.ffmpeg.clone().unwrap();
        let copy_video = vcodec == Some("h264");
        let enc = self.video_encoder();
        let mut c = util::command(&ff);
        c.args(["-v", "error", "-nostdin"]);
        let start = start_seg as f64 * SEGMENT_SECS;
        if start > 0.0 {
            c.args(["-ss", &format!("{start:.3}")]);
        }
        c.arg("-i").arg(src);
        c.args(["-map", "0:v:0?", "-map", "0:a:0?", "-sn"]);
        if copy_video {
            c.args(["-c:v", "copy"]);
        } else {
            c.args(["-c:v", &enc]);
            if enc == "libx264" {
                c.args(["-preset", "veryfast", "-crf", "23"]);
            } else {
                c.args(["-b:v", "6M"]);
            }
            c.args(["-pix_fmt", "yuv420p", "-vf", "scale='min(1920,iw)':-2"]);
            c.args(["-force_key_frames", &format!("expr:gte(t,n_forced*{SEGMENT_SECS})")]);
        }
        c.args(["-c:a", "aac", "-ac", "2", "-b:a", "160k"]);
        c.args([
            "-f",
            "hls",
            "-hls_time",
            &format!("{SEGMENT_SECS}"),
            "-hls_list_size",
            "0",
            "-hls_playlist_type",
            "event",
        ]);
        c.args(["-start_number", &start_seg.to_string(), "-hls_segment_filename"]);
        c.arg(dir.join("seg%d.ts"));
        c.arg(dir.join("live.m3u8"));
        c.stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
        let child = c.spawn().map_err(|e| AppError::Internal(e.into()))?;
        *s.child.lock().await = Some(child);
        *s.start_segment.lock().unwrap() = start_seg;
        *s.last_access.lock().unwrap() = Instant::now();
        Ok(s)
    }

    pub async fn stop_session(&self, id: i64) {
        let s = self.sessions.lock().unwrap().remove(&id.to_string());
        if let Some(s) = s {
            if let Some(mut c) = s.child.lock().await.take() {
                let _ = c.kill().await;
            }
            let _ = tokio::fs::remove_dir_all(&s.dir).await;
        }
    }
}

/// poster/cover/folder image beside a media file: "<stem>.jpg", "<stem>-poster.jpg", "poster.jpg", "cover.jpg", "folder.jpg".
pub fn sibling_poster(media: &Path) -> Option<PathBuf> {
    let dir = media.parent()?;
    let stem = media.file_stem()?.to_string_lossy().to_string();
    let mut names = vec![];
    for ext in ["jpg", "jpeg", "png", "webp"] {
        names.push(format!("{stem}.{ext}"));
        names.push(format!("{stem}-poster.{ext}"));
    }
    for base in ["poster", "cover", "folder", "fanart"] {
        for ext in ["jpg", "jpeg", "png", "webp"] {
            names.push(format!("{base}.{ext}"));
        }
    }
    names.into_iter().map(|n| dir.join(n)).find(|p| p.is_file())
}

fn count_segments(dir: &Path) -> u64 {
    std::fs::read_dir(dir)
        .map(|r| r.flatten().filter(|e| e.file_name().to_string_lossy().ends_with(".ts")).count() as u64)
        .unwrap_or(0)
}

/// Static VOD playlist covering the whole duration; segments are produced on demand.
pub fn vod_playlist(duration: f64, token: &str) -> String {
    let n = (duration / SEGMENT_SECS).ceil().max(1.0) as u64;
    let mut s = format!(
        "#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-TARGETDURATION:{}\n#EXT-X-MEDIA-SEQUENCE:0\n#EXT-X-PLAYLIST-TYPE:VOD\n",
        SEGMENT_SECS.ceil() as u64 + 1
    );
    for i in 0..n {
        let len = if i == n - 1 { duration - SEGMENT_SECS * i as f64 } else { SEGMENT_SECS };
        s.push_str(&format!("#EXTINF:{:.3},\nseg{i}.ts?token={token}\n", len.max(0.1)));
    }
    s.push_str("#EXT-X-ENDLIST\n");
    s
}

pub type ProbeInfo = (Option<f64>, Option<i64>, Option<i64>, Option<String>, Option<String>);

pub fn parse_probe(v: &Value) -> ProbeInfo {
    let dur = v.pointer("/format/duration").and_then(Value::as_str).and_then(|s| s.parse().ok());
    let streams = v.get("streams").and_then(Value::as_array).cloned().unwrap_or_default();
    let video = streams
        .iter()
        .find(|s| s.get("codec_type").and_then(Value::as_str) == Some("video") && s.pointer("/disposition/attached_pic").and_then(Value::as_i64) != Some(1));
    let audio = streams.iter().find(|s| s.get("codec_type").and_then(Value::as_str) == Some("audio"));
    (
        dur,
        video.and_then(|s| s.get("width")).and_then(Value::as_i64),
        video.and_then(|s| s.get("height")).and_then(Value::as_i64),
        video.and_then(|s| s.get("codec_name")).and_then(Value::as_str).map(str::to_string),
        audio.and_then(|s| s.get("codec_name")).and_then(Value::as_str).map(str::to_string),
    )
}

/// Convert SRT subtitles to WebVTT.
pub fn srt_to_vtt(srt: &str) -> String {
    let srt = srt.trim_start_matches('\u{feff}').replace("\r\n", "\n");
    let mut out = String::from("WEBVTT\n\n");
    for line in srt.lines() {
        if line.contains("-->") {
            out.push_str(&line.replace(',', "."));
        } else {
            out.push_str(line);
        }
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn playlist() {
        let p = vod_playlist(13.0, "t");
        assert!(p.contains("seg0.ts?token=t"));
        assert!(p.contains("seg2.ts"));
        assert!(!p.contains("seg3.ts"));
        assert!(p.contains("#EXTINF:1.000"));
        assert!(p.ends_with("#EXT-X-ENDLIST\n"));
    }

    #[test]
    fn playable() {
        assert!(Media::browser_playable("mp4", Some("h264"), Some("aac")));
        assert!(!Media::browser_playable("mkv", Some("h264"), Some("aac")));
        assert!(!Media::browser_playable("mp4", Some("hevc"), Some("aac")));
        assert!(!Media::browser_playable("mp4", Some("h264"), Some("ac3")));
    }

    #[test]
    fn poster_lookup() {
        let d = tempfile::tempdir().unwrap();
        let v = d.path().join("Movie.mkv");
        std::fs::write(&v, "x").unwrap();
        assert_eq!(sibling_poster(&v), None);
        std::fs::write(d.path().join("cover.png"), "x").unwrap();
        assert_eq!(sibling_poster(&v), Some(d.path().join("cover.png")));
        std::fs::write(d.path().join("Movie-poster.jpg"), "x").unwrap();
        assert_eq!(sibling_poster(&v), Some(d.path().join("Movie-poster.jpg")));
    }

    #[test]
    fn srt() {
        let v = srt_to_vtt("1\r\n00:00:01,000 --> 00:00:02,500\r\nHello, world\r\n");
        assert!(v.starts_with("WEBVTT"));
        assert!(v.contains("00:00:01.000 --> 00:00:02.500"));
        assert!(v.contains("Hello, world"));
    }

    #[test]
    fn probe_parse() {
        let v: Value = serde_json::from_str(r#"{"format":{"duration":"61.5"},"streams":[{"codec_type":"video","codec_name":"mjpeg","width":1,"height":1,"disposition":{"attached_pic":1}},{"codec_type":"video","codec_name":"hevc","width":3840,"height":2160,"disposition":{"attached_pic":0}},{"codec_type":"audio","codec_name":"eac3"}]}"#).unwrap();
        let (d, w, h, vc, ac) = parse_probe(&v);
        assert_eq!(
            (d, w, h, vc.as_deref(), ac.as_deref()),
            (Some(61.5), Some(3840), Some(2160), Some("hevc"), Some("eac3"))
        );
    }
}
