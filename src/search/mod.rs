pub mod providers;
pub mod torznab;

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
    /// Detail page; for providers that need a second request to obtain the magnet (1337x)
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

    pub async fn search(&self, q: Query) -> SearchResponse {
        let start = Instant::now();
        let key = format!("{}\0{}\0{}", q.q.trim().to_lowercase(), q.cat, q.providers);
        if let Some((t, v)) = self.cache.lock().unwrap().get(&key) {
            if t.elapsed() < Duration::from_secs(600) {
                return SearchResponse {
                    results: v.0.clone(),
                    errors: v.1.clone(),
                    took_ms: 0,
                };
            }
        }
        let wanted: Vec<String> = q.providers.split(',').map(|s| s.trim().to_lowercase()).filter(|s| !s.is_empty()).collect();
        let providers: Vec<Box<dyn Provider>> = self
            .providers()
            .into_iter()
            .filter(|p| wanted.is_empty() || wanted.contains(&p.name().to_lowercase()))
            .collect();
        let http = self.ctx.http();
        let timeout = Duration::from_millis(self.ctx.cfg().search.timeout_ms.max(1000));
        let mut errors = vec![];
        let mut futs = vec![];
        for p in &providers {
            let name = p.name();
            if self.is_open(&name) {
                errors.push(ProviderError {
                    provider: name,
                    message: "temporarily disabled after repeated failures".into(),
                });
                continue;
            }
            let (http, q) = (http.clone(), q.clone());
            futs.push(async move {
                let r = tokio::time::timeout(timeout, p.search(&http, &q)).await;
                (name, r)
            });
        }
        let mut all = vec![];
        for (name, r) in futures::future::join_all(futs).await {
            match r {
                Ok(Ok(v)) => {
                    self.record(&name, true);
                    all.extend(v);
                }
                Ok(Err(e)) => {
                    self.record(&name, false);
                    let timed_out = e.downcast_ref::<reqwest::Error>().map(|r| r.is_timeout()).unwrap_or(false);
                    let message = if timed_out { "timeout".to_string() } else { format!("{e:#}") };
                    errors.push(ProviderError { provider: name, message });
                }
                Err(_) => {
                    self.record(&name, false);
                    errors.push(ProviderError {
                        provider: name,
                        message: "timeout".into(),
                    });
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
            .chain(providers::DEFAULT_1337X_MIRRORS.iter().map(|s| s.to_string()).collect::<Vec<_>>().iter())
            .filter_map(|b| reqwest::Url::parse(b).ok()?.host_str().map(str::to_string))
            .collect();
        if !allowed.contains(&host) {
            anyhow::bail!("details host {host} is not a configured provider");
        }
        let html = self.ctx.http().get(url).send().await?.error_for_status()?.text().await?;
        providers::extract_magnet(&html).ok_or_else(|| anyhow::anyhow!("no magnet link on details page"))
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

fn norm_title(t: &str) -> String {
    t.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect()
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
            *h = h.to_lowercase();
        }
        if !cat.is_empty() && !r.category.is_empty() && r.category != cat {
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
    fn categories() {
        assert_eq!(map_category("Movies/HD"), "movie");
        assert_eq!(map_category("TV/HD"), "tv");
        assert_eq!(map_category("Anime - English-translated"), "anime");
        assert_eq!(map_category("Audio > FLAC"), "music");
        assert_eq!(map_category(""), "");
    }
}
