//! Rule based classification + optional OpenAI-compatible LLM refinement.
use super::parser::{self, ParsedName};
use crate::config::Config;
use crate::util::{ext_of, file_kind};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;

pub const CATEGORIES: &[&str] = &["movie", "tv", "anime", "music", "book", "software", "game", "image", "document", "other"];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Classification {
    pub category: String,
    pub title: String,
    pub year: Option<u32>,
    pub season: Option<u32>,
    pub confidence: f32,
    /// rule | ai | manual
    pub method: String,
}

#[derive(Debug, Clone)]
pub struct FileInfo {
    pub rel: String,
    pub size: u64,
}

/// Summarize the content of a download: bytes per file kind.
pub fn kind_profile(files: &[FileInfo]) -> HashMap<&'static str, u64> {
    let mut m = HashMap::new();
    for f in files {
        *m.entry(file_kind(&ext_of(&f.rel))).or_insert(0) += f.size.max(1);
    }
    m
}

pub fn rule_classify(name: &str, files: &[FileInfo]) -> Classification {
    // a single loose file: classify by its stem so any extension never leaks into the title
    let stem;
    let name = if files.len() == 1 && files[0].rel == name {
        stem = std::path::Path::new(name)
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| name.to_string());
        stem.as_str()
    } else {
        name
    };
    let p: ParsedName = parser::parse(name);
    let prof = kind_profile(files);
    let total: u64 = prof.values().sum::<u64>().max(1);
    let (dominant, dom_bytes) = prof
        .iter()
        .filter(|(k, _)| **k != "subtitle")
        .max_by_key(|(_, v)| **v)
        .map(|(k, v)| (*k, *v))
        .unwrap_or(("other", 0));
    let share = dom_bytes as f32 / total as f32;
    let lname = name.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| lname.contains(w));
    let video_files = files.iter().filter(|f| file_kind(&ext_of(&f.rel)) == "video").count();
    let audio_files = files.iter().filter(|f| file_kind(&ext_of(&f.rel)) == "audio").count();

    let (cat, conf): (&str, f32) = match dominant {
        "video" => {
            if p.anime_style
                || has(&[
                    "anime",
                    "番剧",
                    "新番",
                    "bdrip][",
                    "[baha]",
                    "subsplease",
                    "erai-raws",
                    "lilith-raws",
                    "nekomoe",
                    "喵萌",
                    "动漫",
                ])
            {
                ("anime", 0.85)
            } else if p.season.is_some() || p.episode.is_some() || video_files >= 4 && p.year.is_none() {
                ("tv", if p.season.is_some() { 0.9 } else { 0.7 })
            } else if p.year.is_some() && video_files <= 3 {
                ("movie", 0.85)
            } else if video_files == 1 {
                ("movie", 0.6)
            } else {
                ("tv", 0.5)
            }
        }
        "audio" => ("music", if audio_files >= 1 { 0.9 } else { 0.7 }),
        "book" => ("book", 0.9),
        "image" => ("image", 0.8),
        "document" => ("document", 0.7),
        "software" => {
            if has(&["game", "fitgirl", "dodi", "codex", "plaza", "gog", "repack", "游戏", "steam"]) {
                ("game", 0.75)
            } else {
                ("software", 0.8)
            }
        }
        "archive" => {
            if has(&["game", "fitgirl", "dodi", "codex", "游戏"]) {
                ("game", 0.6)
            } else if has(&["comic", "manga", "epub", "漫画"]) {
                ("book", 0.6)
            } else if has(&["flac", "mp3", "album", "discography", "ost"]) {
                ("music", 0.6)
            } else {
                ("software", 0.4)
            }
        }
        _ => ("other", 0.3),
    };
    let conf = if share < 0.6 { conf * 0.8 } else { conf };
    let title = if p.title.is_empty() { name.to_string() } else { p.title.clone() };
    Classification {
        category: cat.into(),
        title,
        year: p.year,
        season: if matches!(cat, "tv" | "anime") { p.season.or(Some(1)) } else { None },
        confidence: conf,
        method: "rule".into(),
    }
}

/// Ask an OpenAI compatible chat completion endpoint to classify a download.
pub async fn ai_classify(http: &reqwest::Client, cfg: &Config, name: &str, files: &[FileInfo], hint: &Classification) -> anyhow::Result<Classification> {
    let ai = &cfg.ai;
    let mut sample: Vec<String> = files.iter().take(30).map(|f| format!("{} ({} MB)", f.rel, f.size / 1024 / 1024)).collect();
    if files.len() > 30 {
        sample.push(format!("... and {} more files", files.len() - 30));
    }
    let system = format!(
        "You organize a media library. Classify a downloaded item into exactly one category from: {}. \
         movie=feature films; tv=TV series/shows/documentary series; anime=Japanese/Chinese animation series or films; music=albums/tracks; \
         book=ebooks/comics/audiobooks; software=applications/OS images; game=video games; image=photo sets; document=office docs/courses; other=anything else. \
         Return the clean canonical title (no quality/codec/group tags, keep original language if no well-known English title; for Chinese content prefer the Chinese title), \
         release year if known, season number for series. Respond ONLY with JSON: {{\"category\":string,\"title\":string,\"year\":number|null,\"season\":number|null,\"confidence\":number}}",
        CATEGORIES.join(", ")
    );
    let user = format!(
        "Name: {name}\nFiles:\n{}\nRule-based guess: category={}, title={}, year={:?}, season={:?}",
        sample.join("\n"),
        hint.category,
        hint.title,
        hint.year,
        hint.season
    );
    let body = json!({
        "model": ai.model,
        "temperature": 0,
        "response_format": {"type": "json_object"},
        "messages": [{"role": "system", "content": system}, {"role": "user", "content": user}]
    });
    let url = format!("{}/chat/completions", ai.base_url.trim_end_matches('/'));
    let mut last_err = anyhow::anyhow!("no attempt");
    for _ in 0..2 {
        let mut req = http.post(&url).timeout(std::time::Duration::from_millis(ai.timeout_ms)).json(&body);
        if !ai.api_key.is_empty() {
            req = req.bearer_auth(&ai.api_key);
        }
        let res = async {
            let v: Value = req.send().await?.error_for_status()?.json().await?;
            let content = v
                .pointer("/choices/0/message/content")
                .and_then(Value::as_str)
                .ok_or_else(|| anyhow::anyhow!("empty AI response"))?;
            parse_ai_json(content)
        }
        .await;
        match res {
            Ok(c) => return Ok(c),
            Err(e) => last_err = e,
        }
    }
    Err(last_err)
}

pub fn parse_ai_json(content: &str) -> anyhow::Result<Classification> {
    // tolerate markdown fences or leading prose
    let start = content.find('{').ok_or_else(|| anyhow::anyhow!("no JSON in AI response"))?;
    let end = content.rfind('}').ok_or_else(|| anyhow::anyhow!("no JSON in AI response"))?;
    let v: Value = serde_json::from_str(&content[start..=end])?;
    let category = v.get("category").and_then(Value::as_str).unwrap_or("").to_lowercase();
    if !CATEGORIES.contains(&category.as_str()) {
        anyhow::bail!("AI returned unknown category {category:?}");
    }
    let title = v.get("title").and_then(Value::as_str).unwrap_or("").trim().to_string();
    if title.is_empty() {
        anyhow::bail!("AI returned empty title");
    }
    let num = |k: &str| {
        v.get(k)
            .and_then(|x| x.as_u64().or_else(|| x.as_str().and_then(|s| s.parse().ok())))
            .map(|n| n as u32)
    };
    Ok(Classification {
        category,
        title,
        year: num("year").filter(|y| (1870..=2100).contains(y)),
        season: num("season").filter(|s| *s < 200),
        confidence: v.get("confidence").and_then(Value::as_f64).unwrap_or(0.8) as f32,
        method: "ai".into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(rel: &str, mb: u64) -> FileInfo {
        FileInfo {
            rel: rel.into(),
            size: mb * 1024 * 1024,
        }
    }

    #[test]
    fn rules() {
        let c = rule_classify(
            "The.Matrix.1999.1080p.BluRay.x264-GROUP",
            &[f("The.Matrix.1999.1080p.mkv", 8000), f("a.srt", 1)],
        );
        assert_eq!((c.category.as_str(), c.title.as_str(), c.year), ("movie", "The Matrix", Some(1999)));
        let c = rule_classify(
            "Breaking.Bad.S05.1080p",
            &(1..=8).map(|i| f(&format!("Breaking.Bad.S05E0{i}.mkv"), 1000)).collect::<Vec<_>>(),
        );
        assert_eq!((c.category.as_str(), c.season), ("tv", Some(5)));
        let c = rule_classify("[SubsPlease] Frieren - 01 (1080p)", &[f("x.mkv", 1400)]);
        assert_eq!(c.category, "anime");
        let c = rule_classify(
            "Pink Floyd - The Dark Side of the Moon (1973) [FLAC]",
            &(1..=9).map(|i| f(&format!("{i}.flac"), 30)).collect::<Vec<_>>(),
        );
        assert_eq!(c.category, "music");
        let c = rule_classify("ubuntu-24.04-desktop-amd64.iso", &[f("ubuntu-24.04-desktop-amd64.iso", 5000)]);
        assert_eq!(c.category, "software");
        let c = rule_classify("Some Book", &[f("book.epub", 2)]);
        assert_eq!(c.category, "book");
        let c = rule_classify("Holiday", &[f("1.jpg", 3), f("2.jpg", 3)]);
        assert_eq!(c.category, "image");
        let c = rule_classify("Cyberpunk 2077 FitGirl Repack", &[f("setup.exe", 50), f("data.bin", 40000)]);
        assert_eq!(c.category, "other");
        let c = rule_classify("10Mb.dat", &[f("10Mb.dat", 10)]);
        assert_eq!(c.title, "10Mb");
    }

    #[test]
    fn ai_json() {
        let c = parse_ai_json("Sure!\n```json\n{\"category\":\"Movie\",\"title\":\"流浪地球2\",\"year\":\"2023\",\"season\":null,\"confidence\":0.95}\n```")
            .unwrap();
        assert_eq!((c.category.as_str(), c.title.as_str(), c.year), ("movie", "流浪地球2", Some(2023)));
        assert!(parse_ai_json(r#"{"category":"weird","title":"x"}"#).is_err());
        assert!(parse_ai_json("no json").is_err());
    }
}
