pub mod providers;
pub mod torznab;
pub mod web;

use crate::ctx::Ctx;
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct SearchResult {
    pub title: String,
    pub size: u64,
    pub seeders: i64,
    pub leechers: i64,
    pub magnet: Option<String>,
    pub torrent_url: Option<String>,
    /// Detail page; for providers that need a second request to obtain the magnet (1337x, kickass)
    pub details: Option<String>,
    pub info_hash: Option<String>,
    pub source: String,
    pub category: String,
    pub published: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct Query {
    pub q: String,
    /// movie | tv | anime | music | book | software | game | other | "" (all)
    #[serde(default)]
    pub cat: String,
    /// comma separated provider names; empty = all enabled
    #[serde(default)]
    pub providers: String,
}

#[async_trait]
pub trait Provider: Send + Sync {
    fn name(&self) -> String;
    async fn search(&self, http: &reqwest::Client, q: &Query) -> anyhow::Result<Vec<SearchResult>>;
}

#[derive(Debug, Serialize)]
pub struct SearchResponse {
    pub results: Vec<SearchResult>,
    pub errors: Vec<ProviderError>,
    pub took_ms: u128,
}

/// Progress events of a streaming search (`/api/search/stream`, NDJSON).
#[derive(Debug, Serialize, Clone)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SearchEvent {
    Start {
        providers: Vec<String>,
        cached: bool,
    },
    Provider {
        provider: String,
        count: usize,
        error: Option<String>,
        took_ms: u128,
        /// This provider's results (category-filtered, de-duplicated, hashes normalized), so clients
        /// can render them immediately instead of waiting for the final merged response.
        results: Vec<SearchResult>,
    },
}

#[derive(Debug, Serialize, Clone)]
pub struct ProviderError {
    pub provider: String,
    pub message: String,
}

#[derive(Default)]
struct Breaker {
    failures: u32,
    open_until: Option<Instant>,
}

type CacheEntry = (Instant, Arc<(Vec<SearchResult>, Vec<ProviderError>)>);

pub struct Search {
    ctx: Arc<Ctx>,
    cache: Mutex<HashMap<String, CacheEntry>>,
    breakers: Mutex<HashMap<String, Breaker>>,
}

impl Search {
    pub fn new(ctx: Arc<Ctx>) -> Arc<Self> {
        Arc::new(Self {
            ctx,
            cache: Mutex::new(HashMap::new()),
            breakers: Mutex::new(HashMap::new()),
        })
    }

    pub fn providers(&self) -> Vec<Box<dyn Provider>> {
        let cfg = self.ctx.cfg().search;
        let mut v: Vec<Box<dyn Provider>> = vec![];
        for t in cfg.torznab.iter().filter(|t| t.enabled && !t.url.is_empty()) {
            v.push(Box::new(torznab::Torznab::new(t.clone())));
        }
        for e in cfg.engines.iter().filter(|e| e.enabled) {
            v.push(Box::new(web::WebSearch::new(e.clone())));
        }
        for name in &cfg.builtin {
            let base = cfg.base_urls.get(name).cloned();
            if let Some(p) = providers::builtin(name, base) {
                v.push(p);
            }
        }
        v
    }

    pub fn provider_names(&self) -> Vec<String> {
        self.providers().iter().map(|p| p.name()).collect()
    }

    /// Query every selected provider concurrently and return the merged result.
    pub async fn search(&self, q: Query) -> SearchResponse {
        self.search_with(q, |_| {}).await
    }

    /// Like `search`, but reports each provider's outcome (including its results) through `on_event`
    /// as soon as it finishes, so clients can render results while slow sources are still running. The final merged
    /// response contains every result from every provider, de-duplicated.
    pub async fn search_with(&self, q: Query, mut on_event: impl FnMut(SearchEvent)) -> SearchResponse {
        let start = Instant::now();
        let wanted: Vec<String> = q.providers.split(',').map(|s| s.trim().to_lowercase()).filter(|s| !s.is_empty()).collect();
        let providers: Vec<Box<dyn Provider>> = self
            .providers()
            .into_iter()
            .filter(|p| wanted.is_empty() || wanted.contains(&p.name().to_lowercase()))
            .collect();
        let names: Vec<String> = providers.iter().map(|p| p.name()).collect();
        let key = format!("{}\0{}\0{}", q.q.trim().to_lowercase(), q.cat, names.join(","));
        let cached = self
            .cache
            .lock()
            .unwrap()
            .get(&key)
            .filter(|(t, _)| t.elapsed() < Duration::from_secs(600))
            .map(|(_, v)| v.clone());
        if let Some(v) = cached {
            on_event(SearchEvent::Start {
                providers: names,
                cached: true,
            });
            return SearchResponse {
                results: v.0.clone(),
                errors: v.1.clone(),
                took_ms: 0,
            };
        }
        on_event(SearchEvent::Start {
            providers: names,
            cached: false,
        });

        let cfg = self.ctx.cfg();
        // adult spam floods DHT indexes for many everyday CJK queries; hide it unless an adult source is enabled
        let allow_adult = cfg.search.builtin.iter().any(|b| b == "sukebei");
        let timeout = Duration::from_millis(self.ctx.cfg().search.timeout_ms.max(1000));
        let mut errors = vec![];
        let mut pending = futures::stream::FuturesUnordered::new();
        for p in &providers {
            let name = p.name();
            if self.is_open(&name) {
                let message = "连续失败，暂停 10 分钟".to_string();
                on_event(SearchEvent::Provider {
                    provider: name.clone(),
                    count: 0,
                    error: Some(message.clone()),
                    took_ms: 0,
                    results: vec![],
                });
                errors.push(ProviderError { provider: name, message });
                continue;
            }
            let (http, q) = (self.ctx.http_via(&cfg.search_proxy_for(&name)), q.clone());
            // web engines search first and then open result pages, so they get more time
            let limit = if cfg
                .search
                .engines
                .iter()
                .any(|e| e.enabled && (e.name == name || (e.name.is_empty() && e.kind == name)))
            {
                timeout * 2
            } else {
                timeout
            };
            pending.push(async move {
                let t = Instant::now();
                let r = tokio::time::timeout(limit, p.search(&http, &q)).await;
                (name, r, t.elapsed().as_millis())
            });
        }
        let mut all = vec![];
        while let Some((name, r, took_ms)) = futures::StreamExt::next(&mut pending).await {
            let outcome = match r {
                Ok(Ok(v)) => Ok(v),
                Ok(Err(e)) => {
                    let timed_out = e.chain().any(|c| c.downcast_ref::<reqwest::Error>().is_some_and(|r| r.is_timeout()));
                    Err(if timed_out { "timeout".to_string() } else { format!("{e:#}") })
                }
                Err(_) => Err("timeout".to_string()),
            };
            match outcome {
                Ok(v) => {
                    self.record(&name, true);
                    // some sources ignore queries they cannot handle (e.g. apibay with CJK text) and
                    // answer with a generic "top" list; drop anything whose title does not match
                    let v: Vec<SearchResult> = merge(v, &q.cat)
                        .into_iter()
                        .filter(|r| matches_query(&r.title, &q.q) && (allow_adult || !is_adult(&r.title)))
                        .collect();
                    on_event(SearchEvent::Provider {
                        provider: name,
                        count: v.len(),
                        error: None,
                        took_ms,
                        results: v.clone(),
                    });
                    all.extend(v);
                }
                Err(message) => {
                    self.record(&name, false);
                    on_event(SearchEvent::Provider {
                        provider: name.clone(),
                        count: 0,
                        error: Some(message.clone()),
                        took_ms,
                        results: vec![],
                    });
                    errors.push(ProviderError { provider: name, message });
                }
            }
        }
        let results = merge(all, &q.cat);
        let mut cache = self.cache.lock().unwrap();
        if cache.len() > 200 {
            cache.retain(|_, (t, _)| t.elapsed() < Duration::from_secs(600));
        }
        if !results.is_empty() {
            cache.insert(key, (Instant::now(), Arc::new((results.clone(), errors.clone()))));
        }
        SearchResponse {
            results,
            errors,
            took_ms: start.elapsed().as_millis(),
        }
    }

    /// Resolve a result that only has a details page into a magnet link.
    pub async fn resolve(&self, details: &str) -> anyhow::Result<String> {
        let url = reqwest::Url::parse(details)?;
        let host = url.host_str().unwrap_or_default().to_string();
        let allowed: Vec<String> = self
            .ctx
            .cfg()
            .search
            .base_urls
            .values()
            .flat_map(|v| v.split(',').map(|s| s.trim().to_string()).collect::<Vec<_>>())
            .chain(providers::all_mirrors().map(str::to_string))
            .filter_map(|b| reqwest::Url::parse(&b).ok()?.host_str().map(str::to_string))
            .collect();
        if !allowed.contains(&host) {
            anyhow::bail!("details host {host} is not a configured provider");
        }
        let cfg = self.ctx.cfg();
        let http = match providers::source_for_host(&host, &cfg.search.base_urls) {
            Some(source) => self.ctx.http_via(&cfg.search_proxy_for(&source)),
            None => self.ctx.http(),
        };
        let html = http.get(url).send().await?.error_for_status()?.text().await?;
        providers::extract_magnet(&html).ok_or_else(|| anyhow::anyhow!("no magnet link on details page"))
    }

    /// Forget past failures (e.g. after the proxy or source list changed) and drop cached results.
    pub fn reset(&self) {
        self.breakers.lock().unwrap().clear();
        self.cache.lock().unwrap().clear();
    }

    fn is_open(&self, name: &str) -> bool {
        let b = self.breakers.lock().unwrap();
        b.get(name).and_then(|b| b.open_until).map(|t| Instant::now() < t).unwrap_or(false)
    }

    fn record(&self, name: &str, ok: bool) {
        let mut m = self.breakers.lock().unwrap();
        let b = m.entry(name.to_string()).or_default();
        if ok {
            *b = Breaker::default();
        } else {
            b.failures += 1;
            if b.failures >= 5 {
                b.open_until = Some(Instant::now() + Duration::from_secs(600));
                b.failures = 0;
            }
        }
    }
}

/// Lowercase hex info-hash; 32-char base32 hashes (dmhy, SubsPlease) are converted so they de-duplicate
/// against the hex hashes other sources report.
pub fn normalize_hash(h: &str) -> String {
    let h = h.trim();
    if h.len() == 32 {
        let mut bits: u64 = 0;
        let mut n = 0;
        let mut out = String::with_capacity(40);
        for c in h.chars() {
            let Some(v) = "ABCDEFGHIJKLMNOPQRSTUVWXYZ234567".find(c.to_ascii_uppercase()) else {
                return h.to_lowercase();
            };
            bits = (bits << 5) | v as u64;
            n += 5;
            while n >= 4 {
                n -= 4;
                out.push(char::from_digit(((bits >> n) & 0xf) as u32, 16).unwrap());
            }
        }
        return out;
    }
    h.to_lowercase()
}

fn norm_title(t: &str) -> String {
    t.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect()
}

fn is_cjk(c: char) -> bool {
    matches!(c as u32, 0x3040..=0x30FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0xAC00..=0xD7AF)
}

/// Whether a result title is relevant to the query: every query term must occur in the title
/// (case/punctuation-insensitive, so "peppa pig" matches "Peppa.Pig.S01"). CJK terms of 3+ characters
/// only need ~60% of their characters present, tolerating simplified/traditional variants (猪/豬).
pub fn matches_query(title: &str, query: &str) -> bool {
    let t = norm_title(title);
    query
        .split(|c: char| c.is_whitespace() || c == ',' || c == '，')
        .map(norm_title)
        .filter(|w| !w.is_empty())
        .all(|w| {
            if t.contains(&w) {
                return true;
            }
            let chars: Vec<char> = w.chars().collect();
            if chars.len() >= 3 && chars.iter().all(|&c| is_cjk(c)) {
                let hit = chars.iter().filter(|&&c| t.contains(c)).count();
                return hit * 10 >= chars.len() * 6;
            }
            false
        })
}

static ADULT: once_cell::sync::Lazy<regex::Regex> = once_cell::sync::Lazy::new(|| {
    regex::Regex::new(r"(?i)\b(xxx|porn\w*|onlyfans|brazzers|hentai|milf|jav(hd)?)\b|淫|啪啪|阴毛|阴道|成人影院|自慰|做爱|爆乳|无码|av女优|鲍鱼|口交|内射|骚|裸聊|约炮|偷拍|国产直播").unwrap()
});

/// Obvious adult content (titles only; conservative keyword list).
pub fn is_adult(title: &str) -> bool {
    ADULT.is_match(title)
}

/// Guess a category from a release title when the source does not report one ("" = unknown).
pub fn infer_category(title: &str) -> &'static str {
    use once_cell::sync::Lazy;
    use regex::Regex;
    static MUSIC: Lazy<Regex> =
        Lazy::new(|| Regex::new(r"(?i)\b(flac|mp3|aac 320|320k|ape|alac|discography|album|single|ost|soundtrack)\b|专辑|原声|无损|アルバム").unwrap());
    static BOOK: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)\b(epub|mobi|azw3?|pdf|cbz|cbr|ebook|audiobook)\b|漫画|小说|电子书").unwrap());
    static SOFT: Lazy<Regex> = Lazy::new(|| {
        Regex::new(r"(?i)\.(iso|exe|dmg|apk|msi|pkg)\b|\b(x64|x86|amd64|arm64|win(dows)?\s?(7|10|11)|macos|portable|keygen|crack(ed)?)\b").unwrap()
    });
    static GAME: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)\b(fitgirl|dodi|codex|plaza|gog|elamigos|skidrow|empress|repack)\b|游戏").unwrap());
    static VIDEO: Lazy<Regex> = Lazy::new(|| {
        Regex::new(r"(?i)\b(2160p|1080p|1080i|720p|480p|4k|uhd|blu-?ray|bdrip|brrip|remux|web-?dl|webrip|hdtv|hdrip|dvdrip|x26[45]|h\.?26[45]|hevc|xvid|mkv|mp4|avi)\b").unwrap()
    });
    let p = crate::organize::parser::parse(title);
    let l = title.to_lowercase();
    let anime_hint = [
        "subsplease",
        "erai-raws",
        "lilith-raws",
        "nekomoe",
        "喵萌",
        "动漫",
        "番剧",
        "新番",
        "字幕组",
        "vcb-studio",
        "loli house",
        "lolihouse",
    ]
    .iter()
    .any(|w| l.contains(w));
    if anime_hint || p.anime_style {
        "anime"
    } else if GAME.is_match(title) {
        "game"
    } else if SOFT.is_match(title) {
        "software"
    } else if BOOK.is_match(title) {
        "book"
    } else if MUSIC.is_match(title) && !VIDEO.is_match(title) {
        "music"
    } else if p.season.is_some() || p.episode.is_some() || l.contains("全集") || l.contains("complete series") {
        "tv"
    } else if p.year.is_some() && VIDEO.is_match(title) {
        "movie"
    } else {
        ""
    }
}

/// Normalize the many date formats sources report (RFC 2822 variants, ISO, "12/29/2023", "08 Апр 24", …)
/// to RFC 3339 UTC so clients can sort by it. Unparseable dates are kept as-is.
pub fn normalize_date(s: &str) -> String {
    use chrono::{DateTime, NaiveDate, NaiveDateTime, SecondsFormat, Utc};
    let t = s.trim();
    let utc = |d: DateTime<chrono::FixedOffset>| d.with_timezone(&Utc).to_rfc3339_opts(SecondsFormat::Secs, true);
    let naive = |d: NaiveDateTime| d.and_utc().to_rfc3339_opts(SecondsFormat::Secs, true);
    if let Ok(d) = DateTime::parse_from_rfc3339(t) {
        return utc(d);
    }
    // "Sat,19 Dec 2026 12:40:09 -0000" (missing space) and "17 Dec 2026 20:25:19 +0200" (no weekday)
    let fixed = t.replacen(',', ", ", 1).replace(",  ", ", ");
    for c in [t, fixed.as_str()] {
        if let Ok(d) = DateTime::parse_from_rfc2822(c) {
            return utc(d);
        }
    }
    for f in ["%d %b %Y %H:%M:%S %z", "%a, %d %b %Y %H:%M:%S %z", "%Y-%m-%d %H:%M:%S %z"] {
        if let Ok(d) = DateTime::parse_from_str(t, f) {
            return utc(d);
        }
    }
    for f in ["%Y-%m-%d %H:%M:%S", "%Y-%m-%dT%H:%M:%S", "%Y-%m-%d %H:%M"] {
        if let Ok(d) = NaiveDateTime::parse_from_str(t, f) {
            return naive(d);
        }
    }
    for f in ["%Y-%m-%d", "%m/%d/%Y", "%Y/%m/%d", "%d.%m.%Y"] {
        if let Ok(d) = NaiveDate::parse_from_str(t, f) {
            return naive(d.and_hms_opt(0, 0, 0).unwrap());
        }
    }
    // rutor: "08 Апр 24"
    const RU: [&str; 12] = ["Янв", "Фев", "Мар", "Апр", "Май", "Июн", "Июл", "Авг", "Сен", "Окт", "Ноя", "Дек"];
    let parts: Vec<&str> = t.split_whitespace().collect();
    if let [d, m, y] = parts.as_slice() {
        if let (Ok(d), Some(m), Ok(y)) = (d.parse::<u32>(), RU.iter().position(|x| x == m), y.parse::<i32>()) {
            let y = if y < 100 { 2000 + y } else { y };
            if let Some(nd) = NaiveDate::from_ymd_opt(y, m as u32 + 1, d) {
                return naive(nd.and_hms_opt(0, 0, 0).unwrap());
            }
        }
    }
    t.to_string()
}

/// De-duplicate by info hash (or normalized title + rounded size), filter by category, sort by seeders.
pub fn merge(all: Vec<SearchResult>, cat: &str) -> Vec<SearchResult> {
    let mut map: HashMap<String, SearchResult> = HashMap::new();
    let mut order = vec![];
    for mut r in all {
        if r.info_hash.is_none() {
            r.info_hash = r.magnet.as_deref().and_then(crate::download::uri::magnet_hash);
        }
        if let Some(h) = &mut r.info_hash {
            *h = normalize_hash(h);
        }
        // many sources only know "video": refine empty / generic labels from the title
        if r.category.is_empty() || r.category == "other" || r.category == "movie" {
            let guess = infer_category(&r.title);
            if (r.category != "movie" && !guess.is_empty()) || (r.category == "movie" && matches!(guess, "tv" | "anime")) {
                r.category = guess.to_string();
            }
        }
        if let Some(p) = &mut r.published {
            *p = normalize_date(p);
        }
        // with a category selected, results of unknown type (general DHT indexes) are mostly noise
        if !cat.is_empty() && r.category != cat {
            continue;
        }
        let key = r
            .info_hash
            .clone()
            .unwrap_or_else(|| format!("{}:{}", norm_title(&r.title), r.size / (1024 * 1024)));
        match map.get_mut(&key) {
            Some(e) => {
                e.seeders = e.seeders.max(r.seeders);
                e.leechers = e.leechers.max(r.leechers);
                if e.magnet.is_none() {
                    e.magnet = r.magnet;
                }
                if e.torrent_url.is_none() {
                    e.torrent_url = r.torrent_url;
                }
                if e.size == 0 {
                    e.size = r.size;
                }
                if !e.source.split(", ").any(|s| s == r.source) {
                    e.source = format!("{}, {}", e.source, r.source);
                }
            }
            None => {
                order.push(key.clone());
                map.insert(key, r);
            }
        }
    }
    let mut v: Vec<SearchResult> = order.into_iter().filter_map(|k| map.remove(&k)).collect();
    v.sort_by_key(|r| std::cmp::Reverse(r.seeders));
    v
}

/// Map provider category strings to our category keys.
pub fn map_category(s: &str) -> String {
    let l = s.to_lowercase();
    let pick = |words: &[&str]| words.iter().any(|w| l.contains(w));
    if pick(&["anime", "动漫", "动画"]) {
        "anime"
    } else if pick(&["tv", "series", "episode", "剧"]) {
        "tv"
    } else if pick(&["movie", "film", "video", "电影", "hd"]) {
        "movie"
    } else if pick(&["music", "audio", "flac", "mp3", "lossless", "音乐"]) {
        "music"
    } else if pick(&["book", "ebook", "comic", "manga", "literature", "书"]) {
        "book"
    } else if pick(&["game", "游戏"]) {
        "game"
    } else if pick(&["app", "software", "application", "软件", "pc", "mac", "linux", "android"]) {
        "software"
    } else if l.is_empty() {
        ""
    } else {
        "other"
    }
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(title: &str, hash: Option<&str>, seeders: i64, src: &str) -> SearchResult {
        SearchResult {
            title: title.into(),
            info_hash: hash.map(Into::into),
            seeders,
            source: src.into(),
            size: 1 << 30,
            ..Default::default()
        }
    }

    #[test]
    fn merge_dedups_and_sorts() {
        let v = merge(
            vec![
                r("A", Some("AAA"), 5, "x"),
                r("A dup", Some("aaa"), 9, "y"),
                r("B.Movie", None, 20, "x"),
                r("b movie", None, 1, "z"),
                r("C", None, 7, "x"),
            ],
            "",
        );
        assert_eq!(v.len(), 3);
        assert_eq!(v[0].title, "B.Movie");
        assert_eq!(v[0].source, "x, z");
        let a = v.iter().find(|x| x.title == "A").unwrap();
        assert_eq!(a.seeders, 9);
    }

    #[test]
    fn base32_hash() {
        // RZHII4NSE3RRD233HN3UO3XMPA2AKLN5 == 8e4e8471b226e311eb7b3b77476eec7834052dbd (same dmhy / mikan release)
        assert_eq!(normalize_hash("RZHII4NSE3RRD233HN3UO3XMPA2AKLN5"), "8e4e8471b226e311eb7b3b77476eec7834052dbd");
        assert_eq!(
            normalize_hash("ABCDEF0123456789ABCDEF0123456789ABCDEF01"),
            "abcdef0123456789abcdef0123456789abcdef01"
        );
        let v = merge(
            vec![
                r("x", Some("RZHII4NSE3RRD233HN3UO3XMPA2AKLN5"), 1, "dmhy"),
                r("y", Some("8e4e8471b226e311eb7b3b77476eec7834052dbd"), 2, "mikan"),
            ],
            "",
        );
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].source, "dmhy, mikan");
    }

    #[test]
    fn relevance() {
        assert!(matches_query("[小猪佩奇] 第一季 1080p", "小猪佩奇"));
        assert!(matches_query("小豬佩奇 第8季", "小猪佩奇"));
        assert!(matches_query("Peppa.Pig.S08.1080p", "peppa pig"));
        assert!(matches_query("Peppa Pig S01", "Peppa  Pig"));
        assert!(!matches_query("The Odyssey (2026) [1080p]", "小猪佩奇"));
        assert!(!matches_query("Peppa Pig S01", "peppa pig s02"));
        assert!(matches_query("anything", "  "));
    }

    #[test]
    fn dates() {
        assert_eq!(normalize_date("Sat,19 Dec 2026 12:40:09 -0000"), "2026-12-19T12:40:09Z");
        assert_eq!(normalize_date("Fri, 30 Dec 2016 23:24:04 +0800"), "2016-12-30T15:24:04Z");
        assert_eq!(normalize_date("17 Dec 2026 20:25:19 +0200"), "2026-12-17T18:25:19Z");
        assert_eq!(normalize_date("2026-10-01T04:47:25+00:00"), "2026-10-01T04:47:25Z");
        assert_eq!(normalize_date("2015-11-01 00:14:39"), "2015-11-01T00:14:39Z");
        assert_eq!(normalize_date("2026-04-29"), "2026-04-29T00:00:00Z");
        assert_eq!(normalize_date("12/29/2023"), "2023-12-29T00:00:00Z");
        assert_eq!(normalize_date("08 Апр 24"), "2024-04-08T00:00:00Z");
        assert_eq!(normalize_date("yesterday"), "yesterday");
    }

    #[test]
    fn inferred_categories() {
        assert_eq!(infer_category("[SubsPlease] Sousou no Frieren S2 - 06 (1080p) [31F231BC].mkv"), "anime");
        assert_eq!(
            infer_category("[Erai-raws] Sousou no Frieren 2nd Season - 10 [1080p CR WEB-DL AVC AAC]"),
            "anime"
        );
        assert_eq!(infer_category("Peppa.Pig.S08.1080p.WEB-DL"), "tv");
        assert_eq!(infer_category("Inception 2010 1080p BluRay x264"), "movie");
        assert_eq!(infer_category("ubuntu-24.04.1-desktop-amd64.iso"), "software");
        assert_eq!(infer_category("Hans Zimmer - Inception OST (2010) FLAC"), "music");
        assert_eq!(infer_category("小猪佩奇"), "");
        let v = merge(vec![r("[SubsPlease] Frieren - 06 (1080p).mkv", None, 1, "x")], "movie");
        assert!(v.is_empty());
        let mut x = r("小猪佩奇第五季", None, 1, "bitsearch");
        x.category = "movie".into();
        assert_eq!(merge(vec![x], "")[0].category, "tv");
        assert!(merge(vec![r("Matrix Collection", None, 1, "bt4g")], "anime").is_empty());
    }

    #[test]
    fn adult() {
        assert!(is_adult("刚下海女学生，【小猪佩奇】肤白貌美，多场啪啪"));
        assert!(!is_adult("小猪佩奇 第8季 Peppa.Pig.S08"));
        assert!(!is_adult("Java Programming Course"));
    }

    #[test]
    fn categories() {
        assert_eq!(map_category("Movies/HD"), "movie");
        assert_eq!(map_category("TV/HD"), "tv");
        assert_eq!(map_category("Anime - English-translated"), "anime");
        assert_eq!(map_category("Audio > FLAC"), "music");
        assert_eq!(map_category(""), "");
    }
}
