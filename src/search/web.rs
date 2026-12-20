//! Web search engines (Brave, DuckDuckGo, Bing, Google Custom Search, SearXNG) as a search source:
//! ask the engine for pages about "<query> magnet torrent", then fetch the top result pages and
//! extract the magnet links and .torrent files they contain.

use super::{matches_query, Provider, Query, SearchResult};
use crate::config::WebEngine;
use crate::download::uri::magnet_hash;
use async_trait::async_trait;
use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::Value;
use std::time::Duration;

static MAGNET: Lazy<Regex> = Lazy::new(|| Regex::new(r#"(?i)magnet:\?xt=urn:bt[im]h:[^"'<>\s\\]+"#).unwrap());
static TORRENT_HREF: Lazy<Regex> = Lazy::new(|| Regex::new(r#"(?i)href\s*=\s*["']([^"']+?\.torrent(?:\?[^"']*)?)["']"#).unwrap());
static TITLE: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?is)<title[^>]*>(.*?)</title>").unwrap());
static TAG: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?s)<[^>]+>").unwrap());
static XL: Lazy<Regex> = Lazy::new(|| Regex::new(r"[?&]xl=(\d+)").unwrap());
/// Brave embeds its results as JS objects: {title:"...",url:"...",...}
static BRAVE_ITEM: Lazy<Regex> = Lazy::new(|| Regex::new(r#"\{title:"((?:[^"\\]|\\.)*)",url:"((?:[^"\\]|\\.)*)""#).unwrap());
static DDG_ITEM: Lazy<Regex> = Lazy::new(|| Regex::new(r#"(?s)class="result__a" href="([^"]+)"[^>]*>(.*?)</a>"#).unwrap());
static BING_ITEM: Lazy<Regex> = Lazy::new(|| Regex::new(r#"(?s)<li class="b_algo".*?<h2[^>]*>\s*<a[^>]*href="([^"]+)"[^>]*>(.*?)</a>"#).unwrap());

/// Kinds of engines, with a label for the UI.
pub const KINDS: &[(&str, &str)] = &[
    ("brave", "Brave Search"),
    ("duckduckgo", "DuckDuckGo"),
    ("bing", "Bing"),
    ("google", "Google（Custom Search API）"),
    ("searxng", "SearXNG（可聚合 Google 等）"),
];

/// Pages fetched per search; result pages beyond this are only used for their snippets.
const PAGE_TIMEOUT: Duration = Duration::from_secs(5);

pub struct WebSearch {
    cfg: WebEngine,
}

impl WebSearch {
    pub fn new(cfg: WebEngine) -> Self {
        Self { cfg }
    }
}

/// One hit returned by a search engine.
#[derive(Debug, Clone, PartialEq)]
pub struct Hit {
    pub title: String,
    pub url: String,
    /// Engine-side snippet text (may itself contain magnet links)
    pub snippet: String,
}

#[async_trait]
impl Provider for WebSearch {
    fn name(&self) -> String {
        if self.cfg.name.is_empty() {
            self.cfg.kind.clone()
        } else {
            self.cfg.name.clone()
        }
    }

    async fn search(&self, http: &reqwest::Client, q: &Query) -> anyhow::Result<Vec<SearchResult>> {
        let source = self.name();
        let text = q.q.trim();
        let query = format!("{text} {}", self.cfg.suffix.trim()).trim().to_string();
        let max_pages = self.cfg.max_pages.clamp(1, 20) as usize;
        let hits = engine_search(&self.cfg, http, &query, text, max_pages).await?;
        let mut out = vec![];
        // magnets that the engine shows right in its snippets, and hits that are themselves download links
        for h in &hits {
            out.extend(extract(&h.snippet, &h.title, &h.url, &source));
            if let Some(r) = direct_link(h, &source).filter(|r| matches_query(&r.title, text)) {
                out.push(r);
            }
        }
        // then open the most relevant result pages
        let pages: Vec<&Hit> = hits
            .iter()
            .filter(|h| h.url.starts_with("http") && direct_link(h, "").is_none())
            .filter(|h| matches_query(&h.title, text) || matches_query(&h.url, text))
            .take(max_pages)
            .collect();
        let source = source.as_str();
        let futs = pages.into_iter().map(|h| async move {
            let r = tokio::time::timeout(PAGE_TIMEOUT, fetch(http, &h.url)).await;
            match r {
                Ok(Ok(html)) => {
                    let page_title = TITLE.captures(&html).map(|c| clean(&c[1])).filter(|t| !t.is_empty());
                    extract(&html, page_title.as_deref().unwrap_or(&h.title), &h.url, source)
                }
                Ok(Err(e)) => {
                    tracing::debug!("{}: {e:#}", h.url);
                    vec![]
                }
                Err(_) => vec![],
            }
        });
        for v in futures::future::join_all(futs).await {
            out.extend(v);
        }
        Ok(out)
    }
}

async fn fetch(http: &reqwest::Client, url: &str) -> anyhow::Result<String> {
    let r = http.get(url).header("Accept-Language", "zh-CN,zh;q=0.9,en;q=0.8").send().await?;
    if r.status().as_u16() == 429 {
        let host = r.url().host_str().unwrap_or_default().to_string();
        anyhow::bail!("{host} 限流（429），请求过于频繁，稍后再试或换一个代理节点");
    }
    let r = r.error_for_status()?;
    let ct = r.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("").to_lowercase();
    if !ct.is_empty() && !ct.contains("html") && !ct.contains("text") {
        anyhow::bail!("not a web page ({ct})");
    }
    Ok(r.text().await?)
}

/// `text` is the user's query, used to pick which cloaked links are worth resolving (at most `max_pages`).
async fn engine_search(e: &WebEngine, http: &reqwest::Client, query: &str, text: &str, max_pages: usize) -> anyhow::Result<Vec<Hit>> {
    let enc = urlencoding::encode(query).into_owned();
    Ok(match e.kind.as_str() {
        "brave" => {
            let html = fetch(http, &format!("https://search.brave.com/search?q={enc}&source=web")).await?;
            let mut hits = parse_brave(&html);
            // result links are cloaked as /go/v1/...; each costs one more Brave request, so only resolve
            // the relevant ones that will actually be opened (plus hits whose snippet already has a magnet)
            hits.retain(|h| !extract_magnets_only(&h.snippet).is_empty() || matches_query(&h.title, text));
            hits.truncate(max_pages.max(hits.iter().filter(|h| !extract_magnets_only(&h.snippet).is_empty()).count()));
            let futs = hits.iter().map(|h| async move {
                if h.url.starts_with("/go/") {
                    let page = tokio::time::timeout(PAGE_TIMEOUT, fetch(http, &format!("https://search.brave.com{}", h.url))).await;
                    page.ok().and_then(|r| r.ok()).and_then(|p| brave_target(&p))
                } else {
                    Some(h.url.clone())
                }
            });
            let urls = futures::future::join_all(futs).await;
            for (h, u) in hits.iter_mut().zip(urls) {
                h.url = u.unwrap_or_default();
            }
            hits.retain(|h| h.url.starts_with("http") || !extract_magnets_only(&h.snippet).is_empty());
            hits
        }
        "duckduckgo" => {
            let r = http.get(format!("https://html.duckduckgo.com/html/?q={enc}")).send().await?;
            if r.status().as_u16() == 202 {
                anyhow::bail!("DuckDuckGo 暂时限制了请求（202），稍后再试");
            }
            parse_ddg(&r.error_for_status()?.text().await?)
        }
        "bing" => parse_bing(&fetch(http, &format!("https://www.bing.com/search?q={enc}&count=30")).await?),
        "google" => {
            if e.api_key.is_empty() || e.cx.is_empty() {
                anyhow::bail!("Google 需要填写 Custom Search API Key 与搜索引擎 ID (cx)");
            }
            let v: Value = http
                .get("https://www.googleapis.com/customsearch/v1")
                .query(&[("key", e.api_key.as_str()), ("cx", e.cx.as_str()), ("q", query), ("num", "10")])
                .send()
                .await?
                .error_for_status()?
                .json()
                .await?;
            json_hits(&v, "items", "link", "snippet")
        }
        "searxng" => {
            let base = e.url.trim().trim_end_matches('/');
            if base.is_empty() {
                anyhow::bail!("SearXNG 需要填写实例地址");
            }
            let v: Value = http
                .get(format!("{base}/search"))
                .query(&[("q", query), ("format", "json")])
                .send()
                .await?
                .error_for_status()?
                .json()
                .await?;
            json_hits(&v, "results", "url", "content")
        }
        k => anyhow::bail!("unknown search engine kind {k}"),
    })
}

/// A search hit that is a magnet link or a .torrent file rather than a web page.
fn direct_link(h: &Hit, source: &str) -> Option<SearchResult> {
    if h.url.starts_with("magnet:") {
        let hash = magnet_hash(&h.url)?;
        return Some(SearchResult {
            title: h.title.clone(),
            magnet: Some(h.url.clone()),
            info_hash: Some(hash),
            source: source.into(),
            ..Default::default()
        });
    }
    let path = h.url.split(['?', '#']).next().unwrap_or("").to_lowercase();
    path.ends_with(".torrent").then(|| SearchResult {
        title: h.title.clone(),
        torrent_url: Some(h.url.clone()),
        source: source.into(),
        ..Default::default()
    })
}

fn json_hits(v: &Value, list: &str, url: &str, snippet: &str) -> Vec<Hit> {
    let s = |o: &Value, k: &str| o.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
    v.get(list)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|o| Hit {
            title: s(o, "title"),
            url: s(o, url),
            snippet: s(o, snippet),
        })
        .filter(|h| !h.url.is_empty())
        .collect()
}

fn js_unescape(s: &str) -> String {
    serde_json::from_str::<String>(&format!("\"{s}\"")).unwrap_or_else(|_| s.to_string())
}

pub fn parse_brave(html: &str) -> Vec<Hit> {
    let caps: Vec<_> = BRAVE_ITEM.captures_iter(html).collect();
    let mut out: Vec<Hit> = vec![];
    for (i, c) in caps.iter().enumerate() {
        let url = js_unescape(&c[2]);
        if !(url.starts_with("/go/") || url.starts_with("http")) || url.contains("brave.com") {
            continue;
        }
        let start = c.get(0).unwrap().end();
        let end = caps.get(i + 1).map(|n| n.get(0).unwrap().start()).unwrap_or(html.len()).min(start + 4000);
        let snippet = js_unescape(&html[start..end]);
        if out.iter().any(|h| h.url == url) {
            continue;
        }
        out.push(Hit {
            title: clean(&js_unescape(&c[1])),
            url,
            snippet,
        });
    }
    out
}

/// The real target inside a Brave /go/ redirect page.
fn brave_target(page: &str) -> Option<String> {
    static URL: Lazy<Regex> = Lazy::new(|| Regex::new(r#"https?://[^"'<>\s\\]+"#).unwrap());
    URL.find_iter(page)
        .map(|m| m.as_str().replace("&amp;", "&"))
        .find(|u| !u.contains("brave.com") && !u.contains("brave.app") && !u.contains("w3.org"))
}

pub fn parse_ddg(html: &str) -> Vec<Hit> {
    DDG_ITEM
        .captures_iter(html)
        .filter_map(|c| {
            let href = c[1].replace("&amp;", "&");
            let url = reqwest::Url::parse(&format!("https:{}", href.trim_start_matches("https:")))
                .ok()
                .and_then(|u| u.query_pairs().find(|(k, _)| k == "uddg").map(|(_, v)| v.into_owned()))
                .unwrap_or(href);
            url.starts_with("http").then(|| Hit {
                title: clean(&c[2]),
                url,
                snippet: String::new(),
            })
        })
        .collect()
}

pub fn parse_bing(html: &str) -> Vec<Hit> {
    use base64::Engine;
    BING_ITEM
        .captures_iter(html)
        .map(|c| {
            let mut url = c[1].replace("&amp;", "&");
            // tracking links: /ck/a?...&u=a1<base64url of the target>
            if let Some(enc) = reqwest::Url::parse(&url)
                .ok()
                .and_then(|u| u.query_pairs().find(|(k, _)| k == "u").map(|(_, v)| v.into_owned()))
            {
                if let Some(b) = enc.strip_prefix("a1") {
                    if let Ok(d) = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(b.trim_end_matches('=')) {
                        url = String::from_utf8_lossy(&d).into_owned();
                    }
                }
            }
            Hit {
                title: clean(&c[2]),
                url,
                snippet: String::new(),
            }
        })
        .filter(|h| h.url.starts_with("http"))
        .collect()
}

fn clean(s: &str) -> String {
    let t = TAG.replace_all(s, "");
    let t = t
        .replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&nbsp;", " ");
    t.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn extract_magnets_only(text: &str) -> Vec<String> {
    MAGNET.find_iter(text).map(|m| m.as_str().replace("&amp;", "&")).collect()
}

/// Magnet links and .torrent files found in `html`. Results are titled by the magnet's `dn`, the link
/// text, or else `fallback_title`; `page` becomes the details link.
pub fn extract(html: &str, fallback_title: &str, page: &str, source: &str) -> Vec<SearchResult> {
    let mut out: Vec<SearchResult> = vec![];
    for m in MAGNET.find_iter(html).take(100) {
        let magnet = m.as_str().replace("&amp;", "&");
        let Some(hash) = magnet_hash(&magnet) else { continue };
        if out.iter().any(|r| r.info_hash.as_deref() == Some(hash.as_str())) {
            continue;
        }
        let dn = reqwest::Url::parse(&magnet)
            .ok()
            .and_then(|u| u.query_pairs().find(|(k, _)| k == "dn").map(|(_, v)| v.into_owned()))
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        // text of the <a> wrapping the magnet, when it is a link
        let link_text = html[m.end()..]
            .find('>')
            .filter(|&i| i < 400 && html[..m.start()].ends_with(['"', '\'']))
            .and_then(|i| html[m.end() + i + 1..].find("</a>").map(|j| clean(&html[m.end() + i + 1..m.end() + i + 1 + j])))
            .filter(|t| t.chars().count() > 3 && !t.to_lowercase().starts_with("magnet"));
        let title = dn.or(link_text).unwrap_or_else(|| fallback_title.to_string());
        out.push(SearchResult {
            title,
            size: XL.captures(&magnet).and_then(|c| c[1].parse().ok()).unwrap_or(0),
            magnet: Some(magnet),
            info_hash: Some(hash),
            details: page.starts_with("http").then(|| page.to_string()),
            source: source.to_string(),
            ..Default::default()
        });
    }
    let base = reqwest::Url::parse(page).ok();
    for c in TORRENT_HREF.captures_iter(html).take(50) {
        let href = c[1].replace("&amp;", "&");
        let Some(url) = base.as_ref().and_then(|b| b.join(&href).ok()).or_else(|| reqwest::Url::parse(&href).ok()) else {
            continue;
        };
        if !matches!(url.scheme(), "http" | "https") {
            continue;
        }
        let url = url.to_string();
        if out.iter().any(|r| r.torrent_url.as_deref() == Some(url.as_str())) {
            continue;
        }
        let file = url.split(['?', '#']).next().unwrap_or("").rsplit('/').next().unwrap_or("");
        let file = urlencoding::decode(file).map(|s| s.into_owned()).unwrap_or_default();
        let name = file.trim_end_matches(".torrent").replace(['.', '_'], " ");
        // generic names like "download.torrent" say nothing; use the page title instead
        let title = if name.trim().chars().count() > 8 {
            name.trim().to_string()
        } else {
            fallback_title.to_string()
        };
        out.push(SearchResult {
            title,
            torrent_url: Some(url),
            details: page.starts_with("http").then(|| page.to_string()),
            source: source.to_string(),
            ..Default::default()
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `RESHUB_PROXY=socks5h://127.0.0.1:1086 RESHUB_Q=... cargo test web_live -- --ignored --nocapture`
    #[tokio::test]
    #[ignore]
    async fn web_live() {
        let http = crate::ctx::build_client(&std::env::var("RESHUB_PROXY").unwrap_or_default(), 15_000);
        let q = std::env::var("RESHUB_Q").unwrap_or_else(|_| "peppa pig".into());
        for (kind, _) in KINDS.iter().take(3) {
            let e = WebEngine {
                kind: kind.to_string(),
                ..Default::default()
            };
            match engine_search(&e, &http, &format!("{q} magnet torrent"), &q, 8).await {
                Ok(h) => {
                    let rel = h.iter().filter(|x| matches_query(&x.title, &q) || matches_query(&x.url, &q)).count();
                    println!("{kind}: {} hits, {rel} relevant", h.len());
                    for x in h.iter().take(6) {
                        println!(
                            "   {} | {}",
                            x.title.chars().take(50).collect::<String>(),
                            x.url.chars().take(90).collect::<String>()
                        );
                    }
                }
                Err(err) => println!("{kind}: ERR {err:#}"),
            }
        }
    }

    #[test]
    fn extracts_magnets_and_torrents() {
        let html = r#"<title>Peppa Pig S01 - TPB</title>
            <a href="magnet:?xt=urn:btih:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA&amp;dn=Peppa.Pig.S01&amp;xl=1024">x</a>
            <p>magnet:?xt=urn:btih:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb</p>
            <a href='magnet:?xt=urn:btih:cccccccccccccccccccccccccccccccccccccccc'>Peppa Pig Season 2 1080p</a>
            <a href="/dl/Peppa_Pig_Season_5_Complete.torrent">t</a>
            <a href="https://x.org/download.torrent?id=3">t</a>"#;
        let v = extract(html, "Peppa Pig S01 - TPB", "https://tpb.party/torrent/1", "brave");
        assert_eq!(v.len(), 5);
        assert_eq!(v[0].title, "Peppa.Pig.S01");
        assert_eq!(v[0].size, 1024);
        assert_eq!(v[0].info_hash.as_deref(), Some("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"));
        assert_eq!(v[1].title, "Peppa Pig S01 - TPB");
        assert_eq!(v[2].title, "Peppa Pig Season 2 1080p");
        assert_eq!(v[3].torrent_url.as_deref(), Some("https://tpb.party/dl/Peppa_Pig_Season_5_Complete.torrent"));
        assert_eq!(v[3].title, "Peppa Pig Season 5 Complete");
        assert_eq!(v[4].title, "Peppa Pig S01 - TPB");
        assert!(v.iter().all(|r| r.details.as_deref() == Some("https://tpb.party/torrent/1")));
    }

    #[test]
    fn parses_engines() {
        let brave = r#"x{title:"Peppa \u003Cb>Pig\u003C/b>",url:"/go/v1/abc",description:"see magnet:?xt=urn:btih:dddddddddddddddddddddddddddddddddddddddd"},{title:"Brave",url:"https://search.brave.com/help"},{title:"B",url:"https://b.org/x"}"#;
        let h = parse_brave(brave);
        assert_eq!(h.len(), 2);
        assert_eq!(h[0].title, "Peppa Pig");
        assert_eq!(h[0].url, "/go/v1/abc");
        assert_eq!(extract_magnets_only(&h[0].snippet).len(), 1);
        assert_eq!(
            brave_target(r#"<a href="http://www.w3.org/2000/svg"></a><a href="https://tpb.party/torrent/1?a=1&amp;b=2">"#).as_deref(),
            Some("https://tpb.party/torrent/1?a=1&b=2")
        );

        let ddg = r#"<a rel="nofollow" class="result__a" href="//duckduckgo.com/l/?uddg=https%3A%2F%2Fexample.com%2Fp%3Fa%3D1&amp;rut=x">Ex <b>A</b></a>"#;
        assert_eq!(
            parse_ddg(ddg),
            vec![Hit {
                title: "Ex A".into(),
                url: "https://example.com/p?a=1".into(),
                snippet: String::new()
            }]
        );

        let t = Hit {
            title: "Peppa.Pig.S01".into(),
            url: "https://archive.org/download/P/P_archive.torrent".into(),
            snippet: String::new(),
        };
        assert_eq!(
            direct_link(&t, "ddg").unwrap().torrent_url.as_deref(),
            Some("https://archive.org/download/P/P_archive.torrent")
        );
        assert!(direct_link(
            &Hit {
                url: "https://x.org/a.html".into(),
                ..t.clone()
            },
            "ddg"
        )
        .is_none());

        let bing = r#"<li class="b_algo"><h2><a href="https://www.bing.com/ck/a?!&amp;u=a1aHR0cHM6Ly9leGFtcGxlLmNvbS94&amp;ntb=1">T</a></h2></li>"#;
        assert_eq!(parse_bing(bing)[0].url, "https://example.com/x");
    }
}
