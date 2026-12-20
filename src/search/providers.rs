use super::{map_category, Provider, Query, SearchResult};
use crate::download::uri::magnet_hash;
use crate::util::parse_size;
use async_trait::async_trait;
use once_cell::sync::Lazy;
use quick_xml::events::{BytesStart, Event};
use quick_xml::Reader;
use regex::Regex;
use serde::Serialize;
use serde_json::{json, Value};

// ================================================================ catalog

/// A built-in search source. `mirrors` are tried in order until one answers;
/// a user-configured `search.base_urls.<name>` (comma separated) is tried first.
#[derive(Debug, Serialize)]
pub struct Builtin {
    pub name: &'static str,
    pub label: &'static str,
    pub mirrors: &'static [&'static str],
    /// Categories the site serves; empty = general purpose. Queries for other categories skip the site.
    pub cats: &'static [&'static str],
    /// Enabled in a fresh configuration
    pub default_on: bool,
    pub note: &'static str,
}

const ANIME: &[&str] = &["anime"];
const ACG: &[&str] = &["anime", "music", "book", "game", "software", "other"];

pub const CATALOG: &[Builtin] = &[
    // ---- general purpose
    Builtin {
        name: "knaben",
        label: "Knaben",
        mirrors: &["https://api.knaben.org"],
        cats: &[],
        default_on: true,
        note: "聚合 TPB、1337x、RARBG 镜像、Nyaa 等数十个站点的 JSON API",
    },
    Builtin {
        name: "apibay",
        label: "The Pirate Bay",
        mirrors: &["https://apibay.org"],
        cats: &[],
        default_on: true,
        note: "TPB 官方 JSON API",
    },
    Builtin {
        name: "torrentscsv",
        label: "Torrents-CSV",
        mirrors: &["https://torrents-csv.com"],
        cats: &[],
        default_on: true,
        note: "开源种子数据库 JSON API",
    },
    Builtin {
        name: "bitsearch",
        label: "BitSearch",
        mirrors: &["https://bitsearch.to", "https://bitsearch.eu"],
        cats: &[],
        default_on: true,
        note: "DHT 搜索引擎",
    },
    Builtin {
        name: "bt4g",
        label: "BT4G",
        mirrors: &["https://bt4gprx.com"],
        cats: &[],
        default_on: true,
        note: "DHT 搜索引擎（RSS）",
    },
    Builtin {
        name: "limetorrents",
        label: "LimeTorrents",
        mirrors: &["https://www.limetorrents.fun", "https://www.limetorrents.lol"],
        cats: &[],
        default_on: true,
        note: "RSS",
    },
    Builtin {
        name: "torrentdownloads",
        label: "TorrentDownloads",
        mirrors: &["https://www.torrentdownloads.pro"],
        cats: &[],
        default_on: true,
        note: "RSS",
    },
    Builtin {
        name: "kickass",
        label: "KickassTorrents",
        mirrors: &["https://kickasstorrents.to"],
        cats: &[],
        default_on: true,
        note: "磁力在详情页，下载时解析",
    },
    Builtin {
        name: "torrentkitty",
        label: "TorrentKitty",
        mirrors: &["https://www.torrentkitty.tv"],
        cats: &[],
        default_on: true,
        note: "DHT 搜索引擎，无做种数",
    },
    Builtin {
        name: "rutor",
        label: "Rutor",
        mirrors: &["https://rutor.info", "https://rutor.is"],
        cats: &[],
        default_on: true,
        note: "俄语综合站",
    },
    Builtin {
        name: "1337x",
        label: "1337x",
        mirrors: &["https://1337x.to", "https://www.1377x.to"],
        cats: &[],
        default_on: false,
        note: "常被 Cloudflare 拦截；磁力在详情页",
    },
    Builtin {
        name: "archive",
        label: "Internet Archive",
        mirrors: &["https://archive.org"],
        cats: &["movie", "tv", "music", "book", "software", "game", "other"],
        default_on: true,
        note: "公有领域 / 开放授权资源，提供官方种子",
    },
    // ---- movies / tv
    Builtin {
        name: "yts",
        label: "YTS",
        mirrors: &["https://movies-api.accel.li", "https://yts.mx", "https://yts.lt"],
        cats: &["movie"],
        default_on: true,
        note: "电影 JSON API",
    },
    // ---- anime / ACG
    Builtin {
        name: "nyaa",
        label: "Nyaa",
        mirrors: &["https://nyaa.si"],
        cats: ACG,
        default_on: true,
        note: "动漫 / 日系资源",
    },
    Builtin {
        name: "dmhy",
        label: "动漫花园",
        mirrors: &["https://share.dmhy.org"],
        cats: ACG,
        default_on: true,
        note: "RSS",
    },
    Builtin {
        name: "mikan",
        label: "蜜柑计划",
        mirrors: &["https://mikanani.me", "https://mikanime.tv"],
        cats: ANIME,
        default_on: true,
        note: "RSS",
    },
    Builtin {
        name: "bangumimoe",
        label: "萌番组",
        mirrors: &["https://bangumi.moe"],
        cats: ANIME,
        default_on: true,
        note: "JSON API",
    },
    Builtin {
        name: "acgrip",
        label: "ACG.RIP",
        mirrors: &["https://acg.rip"],
        cats: ANIME,
        default_on: true,
        note: "RSS",
    },
    Builtin {
        name: "kisssub",
        label: "爱恋动漫",
        mirrors: &["https://www.kisssub.org"],
        cats: ACG,
        default_on: true,
        note: "RSS",
    },
    Builtin {
        name: "comicat",
        label: "漫猫动漫",
        mirrors: &["https://comicat.org"],
        cats: ACG,
        default_on: true,
        note: "RSS",
    },
    Builtin {
        name: "subsplease",
        label: "SubsPlease",
        mirrors: &["https://subsplease.org"],
        cats: ANIME,
        default_on: true,
        note: "新番字幕组发布",
    },
    // ---- adult, off by default
    Builtin {
        name: "sukebei",
        label: "Sukebei (18+)",
        mirrors: &["https://sukebei.nyaa.si"],
        cats: &[],
        default_on: false,
        note: "成人内容",
    },
];

pub fn default_enabled() -> Vec<String> {
    CATALOG.iter().filter(|b| b.default_on).map(|b| b.name.to_string()).collect()
}

/// Every default mirror; used to whitelist detail-page hosts for `resolve`.
pub fn all_mirrors() -> impl Iterator<Item = &'static str> {
    CATALOG.iter().flat_map(|b| b.mirrors.iter().copied())
}

const TRACKERS: &str = "&tr=udp%3A%2F%2Ftracker.opentrackr.org%3A1337%2Fannounce&tr=udp%3A%2F%2Fopen.stealth.si%3A80%2Fannounce&tr=udp%3A%2F%2Ftracker.torrent.eu.org%3A451%2Fannounce&tr=udp%3A%2F%2Fexodus.desync.com%3A6969%2Fannounce";

pub fn make_magnet(hash: &str, name: &str) -> String {
    format!("magnet:?xt=urn:btih:{}&dn={}{}", hash.to_lowercase(), urlencoding::encode(name), TRACKERS)
}

/// Which built-in source serves `host` (configured mirrors first, then the catalog).
pub fn source_for_host(host: &str, base_urls: &std::collections::BTreeMap<String, String>) -> Option<String> {
    let host_of = |b: &str| reqwest::Url::parse(b.trim()).ok().and_then(|u| u.host_str().map(str::to_string));
    base_urls
        .iter()
        .find(|(_, v)| v.split(',').any(|b| host_of(b).as_deref() == Some(host)))
        .map(|(k, _)| k.clone())
        .or_else(|| {
            CATALOG
                .iter()
                .find(|b| b.mirrors.iter().any(|m| host_of(m).as_deref() == Some(host)))
                .map(|b| b.name.to_string())
        })
}

pub fn builtin(name: &str, base: Option<String>) -> Option<Box<dyn Provider>> {
    let info = CATALOG.iter().find(|b| b.name == name)?;
    let mut bases: Vec<String> = base
        .iter()
        .flat_map(|s| s.split(','))
        .map(|s| s.trim().trim_end_matches('/').to_string())
        .filter(|s| !s.is_empty())
        .collect();
    for m in info.mirrors {
        if !bases.iter().any(|b| b == m) {
            bases.push(m.to_string());
        }
    }
    Some(Box::new(Site { info, bases }))
}

pub struct Site {
    info: &'static Builtin,
    bases: Vec<String>,
}

#[async_trait]
impl Provider for Site {
    fn name(&self) -> String {
        self.info.name.into()
    }
    async fn search(&self, http: &reqwest::Client, q: &Query) -> anyhow::Result<Vec<SearchResult>> {
        if !q.cat.is_empty() && !self.info.cats.is_empty() && !self.info.cats.contains(&q.cat.as_str()) {
            return Ok(vec![]);
        }
        let mut last = None;
        for base in &self.bases {
            match search_at(self.info.name, http, base, q).await {
                Ok(mut v) => {
                    for r in &mut v {
                        r.source = self.info.name.into();
                    }
                    return Ok(v);
                }
                Err(e) => last = Some(e.context(base.clone())),
            }
        }
        Err(last.unwrap_or_else(|| anyhow::anyhow!("no base url")))
    }
}

async fn get_text(http: &reqwest::Client, url: &str) -> anyhow::Result<String> {
    Ok(http.get(url).send().await?.error_for_status()?.text().await?)
}

async fn get_json(http: &reqwest::Client, url: &str) -> anyhow::Result<Value> {
    Ok(http.get(url).send().await?.error_for_status()?.json().await?)
}

async fn search_at(name: &str, http: &reqwest::Client, base: &str, q: &Query) -> anyhow::Result<Vec<SearchResult>> {
    let text = q.q.trim();
    let e = urlencoding::encode(text).into_owned();
    let cat = q.cat.as_str();
    Ok(match name {
        "nyaa" | "sukebei" => {
            let c = match (name, cat) {
                ("nyaa", "anime") => "1_0",
                ("nyaa", "music") => "2_0",
                ("nyaa", "book") => "3_0",
                ("nyaa", "software" | "game") => "6_0",
                _ => "0_0",
            };
            let xml = http
                .get(format!("{base}/"))
                .query(&[("page", "rss"), ("q", text), ("c", c), ("f", "0")])
                .send()
                .await?
                .error_for_status()?
                .text()
                .await?;
            parse_nyaa(&xml)?
        }
        "yts" => parse_yts(&get_json(http, &format!("{base}/api/v2/list_movies.json?limit=50&query_term={e}")).await?),
        "apibay" => {
            let c = match cat {
                "movie" | "tv" | "anime" => "200",
                "music" => "100",
                "software" => "300",
                "game" => "400",
                _ => "0",
            };
            parse_apibay(&get_json(http, &format!("{base}/q.php?q={e}&cat={c}")).await?)
        }
        "1337x" => {
            let path = match cat {
                "movie" => format!("/category-search/{e}/Movies/1/"),
                "tv" => format!("/category-search/{e}/TV/1/"),
                "anime" => format!("/category-search/{e}/Anime/1/"),
                "music" => format!("/category-search/{e}/Music/1/"),
                "game" => format!("/category-search/{e}/Games/1/"),
                "software" => format!("/category-search/{e}/Apps/1/"),
                _ => format!("/search/{e}/1/"),
            };
            let mut v = parse_1337x(&get_text(http, &format!("{base}{path}")).await?, base);
            for r in &mut v {
                r.category = cat.to_string();
            }
            v
        }
        "knaben" => {
            let body = json!({
                "search_type": "100%", "search_field": "title", "query": text,
                "order_by": "seeders", "order_direction": "desc", "size": 100,
                "hide_unsafe": true, "hide_xxx": true
            });
            let v: Value = http.post(format!("{base}/v1")).json(&body).send().await?.error_for_status()?.json().await?;
            parse_knaben(&v)
        }
        "torrentscsv" => parse_torrents_csv(&get_json(http, &format!("{base}/service/search?size=100&q={e}")).await?),
        "bitsearch" => parse_bitsearch(&get_text(http, &format!("{base}/search?q={e}")).await?, base),
        "rutor" => parse_rutor(&get_text(http, &format!("{base}/search/0/0/000/0/{e}")).await?, base),
        "torrentkitty" => parse_torrentkitty(&get_text(http, &format!("{base}/search/{e}/")).await?, base),
        "kickass" => parse_kickass(&get_text(http, &format!("{base}/usearch/{e}/")).await?, base),
        "limetorrents" => feed(&get_text(http, &format!("{base}/searchrss/{e}/")).await?, base, false)?,
        "torrentdownloads" => feed(&get_text(http, &format!("{base}/rss.xml?type=search&search={e}")).await?, base, false)?,
        "bt4g" => feed(&get_text(http, &format!("{base}/search?q={e}&page=rss")).await?, base, false)?,
        "dmhy" => feed(&get_text(http, &format!("{base}/topics/rss/rss.xml?keyword={e}")).await?, base, true)?,
        "mikan" => feed(&get_text(http, &format!("{base}/RSS/Search?searchstr={e}")).await?, base, true)?,
        "acgrip" => feed(&get_text(http, &format!("{base}/page/1.xml?term={e}")).await?, base, true)?,
        "kisssub" | "comicat" => feed(&get_text(http, &format!("{base}/rss-{e}.xml")).await?, base, true)?,
        "bangumimoe" => {
            let v: Value = http
                .post(format!("{base}/api/v2/torrent/search"))
                .json(&json!({"query": text, "p": 1}))
                .send()
                .await?
                .error_for_status()?
                .json()
                .await?;
            parse_bangumimoe(&v, base)
        }
        "subsplease" => parse_subsplease(&get_json(http, &format!("{base}/api/?f=search&tz=UTC&s={e}")).await?),
        "archive" => {
            let mt = match cat {
                "movie" | "tv" => " AND mediatype:(movies)",
                "music" => " AND mediatype:(audio OR etree)",
                "book" => " AND mediatype:(texts)",
                "software" | "game" => " AND mediatype:(software)",
                _ => " AND mediatype:(movies OR audio OR etree OR texts OR software)",
            };
            let query = format!("title:({text}){mt}");
            let v: Value = http
                .get(format!("{base}/advancedsearch.php"))
                .query(&[
                    ("q", query.as_str()),
                    ("fl[]", "identifier"),
                    ("fl[]", "title"),
                    ("fl[]", "item_size"),
                    ("fl[]", "downloads"),
                    ("fl[]", "publicdate"),
                    ("fl[]", "mediatype"),
                    ("sort[]", "downloads desc"),
                    ("rows", "50"),
                    ("output", "json"),
                ])
                .send()
                .await?
                .error_for_status()?
                .json()
                .await?;
            parse_archive(&v, base)
        }
        _ => anyhow::bail!("unknown provider {name}"),
    })
}

// ================================================================ helpers

static HEX40: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)(?:^|[^0-9a-z])([0-9a-f]{40})(?:[^0-9a-z]|$)").unwrap());
static SIZE_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)(\d+(?:\.\d+)?)\s?([KMGT]i?B)\b").unwrap());
static SEEDS_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)seed(?:s|ers)?\W+(\d+)").unwrap());
static LEECH_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)leech(?:s|ers)?\W+(\d+)").unwrap());
static XL_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"[?&]xl=(\d+)").unwrap());

fn hex40(s: &str) -> Option<String> {
    HEX40.captures(s).map(|c| c[1].to_lowercase())
}

fn squash(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn jstr(v: &Value, k: &str) -> String {
    match v.get(k) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Array(a)) => a.first().map(|x| x.as_str().unwrap_or_default().to_string()).unwrap_or_default(),
        _ => String::new(),
    }
}

fn jnum(v: &Value, k: &str) -> i64 {
    match v.get(k) {
        Some(Value::Number(n)) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)).unwrap_or(0),
        Some(Value::String(s)) => s.trim().parse().unwrap_or(0),
        _ => 0,
    }
}

fn anime_cat(c: String) -> String {
    match c.as_str() {
        "music" | "book" | "game" | "software" | "tv" | "movie" => c,
        _ => "anime".into(),
    }
}

// ================================================================ generic torrent RSS

#[derive(Debug, Default, Clone)]
pub struct FeedItem {
    pub title: String,
    pub link: String,
    pub guid: String,
    pub pub_date: String,
    pub description: String,
    pub category: String,
    pub enclosure: String,
    pub size: u64,
    pub seeders: Option<i64>,
    pub leechers: Option<i64>,
    pub info_hash: String,
}

fn local(n: &[u8]) -> String {
    let s = String::from_utf8_lossy(n);
    s.rsplit(':').next().unwrap_or_default().to_string()
}

fn feed_attrs(it: &mut FeedItem, n: &str, e: &BytesStart) {
    let get = |k: &[u8]| {
        e.attributes().flatten().find(|a| a.key.as_ref() == k).map(|a| {
            a.unescape_value()
                .map(|c| c.into_owned())
                .unwrap_or_else(|_| String::from_utf8_lossy(&a.value).into_owned())
        })
    };
    match n {
        "enclosure" => {
            if let Some(u) = get(b"url") {
                it.enclosure = u;
            }
            if let Some(l) = get(b"length").and_then(|l| l.parse::<u64>().ok()) {
                if l > 1 && it.size == 0 {
                    it.size = l;
                }
            }
        }
        "content" if it.enclosure.is_empty() => {
            if let Some(u) = get(b"url") {
                it.enclosure = u;
            }
        }
        _ => {}
    }
}

fn feed_text(it: &mut FeedItem, field: &str, v: &str) {
    match field {
        "title" => it.title.push_str(v),
        "link" if it.link.is_empty() => it.link = v.trim().to_string(),
        "guid" => it.guid = v.trim().to_string(),
        "pubDate" | "date" => it.pub_date = v.trim().to_string(),
        "description" => it.description.push_str(v),
        "category" => it.category.push_str(v),
        "size" | "contentLength" => {
            let t = v.trim();
            it.size = t.parse().unwrap_or_else(|_| parse_size(t));
        }
        "seeders" | "seeds" => it.seeders = v.trim().parse().ok(),
        "leechers" | "peers" => it.leechers = v.trim().parse().ok(),
        "info_hash" | "infoHash" | "infohash" => it.info_hash = v.trim().to_string(),
        _ => {}
    }
}

pub fn parse_feed(xml: &str) -> anyhow::Result<Vec<FeedItem>> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);
    let mut out = vec![];
    let mut cur: Option<FeedItem> = None;
    let mut field = String::new();
    loop {
        let ev = match reader.read_event() {
            Ok(ev) => ev,
            Err(e) if out.is_empty() => return Err(e.into()),
            Err(_) => break, // keep what was parsed before the malformed part
        };
        match ev {
            Event::Start(e) => {
                let n = local(e.name().as_ref());
                if n == "item" {
                    cur = Some(FeedItem::default());
                } else if let Some(it) = cur.as_mut() {
                    feed_attrs(it, &n, &e);
                }
                field = n;
            }
            Event::Empty(e) => {
                if let Some(it) = cur.as_mut() {
                    feed_attrs(it, &local(e.name().as_ref()), &e);
                }
            }
            Event::Text(t) => {
                if let Some(it) = cur.as_mut() {
                    let v = t
                        .unescape()
                        .map(|c| c.into_owned())
                        .unwrap_or_else(|_| String::from_utf8_lossy(&t).into_owned());
                    feed_text(it, &field, &v);
                }
            }
            Event::CData(t) => {
                if let Some(it) = cur.as_mut() {
                    feed_text(it, &field, &String::from_utf8_lossy(&t));
                }
            }
            Event::End(e) => {
                if local(e.name().as_ref()) == "item" {
                    if let Some(it) = cur.take() {
                        out.push(it);
                    }
                }
                field.clear();
            }
            Event::Eof => break,
            _ => {}
        }
    }
    Ok(out)
}

fn absolute(base: &str, u: &str) -> String {
    let u = u.trim();
    if u.starts_with("//") {
        format!("https:{u}")
    } else if u.starts_with('/') {
        format!("{base}{u}")
    } else {
        u.to_string()
    }
}

/// Convert torrent RSS items (dmhy, mikan, acg.rip, kisssub, limetorrents, bt4g, …) into results.
pub fn feed_results(items: Vec<FeedItem>, base: &str, anime: bool) -> Vec<SearchResult> {
    let mut out = vec![];
    for it in items {
        let title = squash(&it.title);
        if title.is_empty() {
            continue;
        }
        let link = absolute(base, &it.link);
        let enc = absolute(base, &it.enclosure);
        let mut magnet = [&link, &enc].into_iter().find(|u| u.starts_with("magnet:")).cloned();
        let torrent_url = Some(enc.clone()).filter(|u| u.starts_with("http"));
        let mut hash = it.info_hash.trim().to_lowercase();
        if hash.is_empty() {
            hash = magnet
                .as_deref()
                .and_then(magnet_hash)
                .or_else(|| hex40(&enc))
                .or_else(|| hex40(&link))
                .unwrap_or_default();
        }
        if magnet.is_none() && hash.len() == 40 {
            magnet = Some(make_magnet(&hash, &title));
        }
        if magnet.is_none() && torrent_url.is_none() {
            continue;
        }
        let desc = &it.description;
        let size = if it.size > 1 {
            it.size
        } else {
            SIZE_RE.captures(desc).map(|c| parse_size(&format!("{}{}", &c[1], &c[2]))).unwrap_or(0)
        };
        let seeders = it.seeders.or_else(|| SEEDS_RE.captures(desc).and_then(|c| c[1].parse().ok())).unwrap_or(0);
        let leechers = it.leechers.or_else(|| LEECH_RE.captures(desc).and_then(|c| c[1].parse().ok())).unwrap_or(0);
        let category = map_category(&it.category);
        out.push(SearchResult {
            title,
            size,
            seeders,
            leechers,
            magnet,
            torrent_url,
            details: [link, absolute(base, &it.guid)].into_iter().find(|u| u.starts_with("http")),
            info_hash: Some(hash).filter(|h| !h.is_empty()),
            source: String::new(),
            category: if anime { anime_cat(category) } else { category },
            published: Some(it.pub_date).filter(|s| !s.is_empty()),
        });
    }
    out
}

fn feed(xml: &str, base: &str, anime: bool) -> anyhow::Result<Vec<SearchResult>> {
    Ok(feed_results(parse_feed(xml)?, base, anime))
}

// ================================================================ nyaa (RSS with nyaa: extensions)

pub fn parse_nyaa(xml: &str) -> anyhow::Result<Vec<SearchResult>> {
    let ch = rss::Channel::read_from(xml.as_bytes())?;
    let mut out = vec![];
    for it in ch.items() {
        let ext = it.extensions().get("nyaa");
        let get = |k: &str| {
            ext.and_then(|m| m.get(k))
                .and_then(|v| v.first())
                .and_then(|e| e.value.clone())
                .unwrap_or_default()
        };
        let hash = get("infoHash");
        let title = it.title().unwrap_or_default().to_string();
        if hash.is_empty() {
            continue;
        }
        out.push(SearchResult {
            magnet: Some(make_magnet(&hash, &title)),
            torrent_url: it.link().map(str::to_string),
            details: it.guid().map(|g| g.value().to_string()),
            info_hash: Some(hash.to_lowercase()),
            size: parse_size(&get("size")),
            seeders: get("seeders").parse().unwrap_or(0),
            leechers: get("leechers").parse().unwrap_or(0),
            category: map_category(&get("category")),
            published: it.pub_date().map(str::to_string),
            source: "nyaa".into(),
            title,
        });
    }
    Ok(out)
}

// ================================================================ YTS

pub fn parse_yts(v: &Value) -> Vec<SearchResult> {
    let mut out = vec![];
    for m in v.pointer("/data/movies").and_then(Value::as_array).into_iter().flatten() {
        let title = m.get("title_long").and_then(Value::as_str).unwrap_or_default();
        for t in m.get("torrents").and_then(Value::as_array).into_iter().flatten() {
            let hash = t.get("hash").and_then(Value::as_str).unwrap_or_default();
            if hash.is_empty() {
                continue;
            }
            let quality = t.get("quality").and_then(Value::as_str).unwrap_or_default();
            let typ = t.get("type").and_then(Value::as_str).unwrap_or_default();
            let codec = t.get("video_codec").and_then(Value::as_str).unwrap_or_default();
            let name = format!("{title} [{quality} {typ} {codec}] [YTS]").replace("  ", " ");
            out.push(SearchResult {
                magnet: Some(make_magnet(hash, &name)),
                torrent_url: t.get("url").and_then(Value::as_str).map(str::to_string),
                details: m.get("url").and_then(Value::as_str).map(str::to_string),
                info_hash: Some(hash.to_lowercase()),
                size: t.get("size_bytes").and_then(Value::as_u64).unwrap_or(0),
                seeders: t.get("seeds").and_then(Value::as_i64).unwrap_or(0),
                leechers: t.get("peers").and_then(Value::as_i64).unwrap_or(0),
                category: "movie".into(),
                published: t.get("date_uploaded").and_then(Value::as_str).map(str::to_string),
                source: "yts".into(),
                title: name,
            });
        }
    }
    out
}

// ================================================================ apibay (The Pirate Bay JSON API)

fn apibay_cat(c: &str) -> &'static str {
    match c {
        "205" | "208" => "tv",
        x if x.starts_with('2') => "movie",
        x if x.starts_with('1') => "music",
        x if x.starts_with('3') => "software",
        x if x.starts_with('4') => "game",
        "601" => "book",
        _ => "other",
    }
}

pub fn parse_apibay(v: &Value) -> Vec<SearchResult> {
    let mut out = vec![];
    for t in v.as_array().into_iter().flatten() {
        let s = |k: &str| t.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
        let hash = s("info_hash");
        if hash.is_empty() || hash.chars().all(|c| c == '0') {
            continue; // "No results returned" placeholder
        }
        let title = s("name");
        let id = s("id");
        out.push(SearchResult {
            magnet: Some(make_magnet(&hash, &title)),
            torrent_url: None,
            details: Some(format!("https://thepiratebay.org/description.php?id={id}")),
            info_hash: Some(hash.to_lowercase()),
            size: s("size").parse().unwrap_or(0),
            seeders: s("seeders").parse().unwrap_or(0),
            leechers: s("leechers").parse().unwrap_or(0),
            category: apibay_cat(&s("category")).into(),
            published: s("added")
                .parse::<i64>()
                .ok()
                .and_then(|ts| chrono::DateTime::from_timestamp(ts, 0))
                .map(|d| d.to_rfc3339()),
            source: "apibay".into(),
            title,
        });
    }
    out
}

// ================================================================ Knaben (meta search API)

pub fn parse_knaben(v: &Value) -> Vec<SearchResult> {
    let mut out = vec![];
    for h in v.get("hits").and_then(Value::as_array).into_iter().flatten() {
        let title = jstr(h, "title");
        let hash = jstr(h, "hash").to_lowercase();
        let magnet = Some(jstr(h, "magnetUrl"))
            .filter(|m| m.starts_with("magnet:"))
            .or_else(|| (hash.len() == 40).then(|| make_magnet(&hash, &title)));
        let torrent_url = Some(jstr(h, "link")).filter(|l| l.starts_with("http"));
        if title.is_empty() || (magnet.is_none() && torrent_url.is_none()) {
            continue;
        }
        out.push(SearchResult {
            size: h.get("bytes").and_then(Value::as_u64).unwrap_or(0),
            seeders: jnum(h, "seeders"),
            leechers: jnum(h, "peers"),
            magnet,
            torrent_url,
            details: Some(jstr(h, "details")).filter(|d| d.starts_with("http")),
            info_hash: Some(hash).filter(|h| !h.is_empty()),
            source: "knaben".into(),
            category: map_category(&jstr(h, "category")),
            published: Some(jstr(h, "date")).filter(|d| !d.is_empty()),
            title,
        });
    }
    out
}

// ================================================================ Torrents-CSV

pub fn parse_torrents_csv(v: &Value) -> Vec<SearchResult> {
    let mut out = vec![];
    for t in v.get("torrents").and_then(Value::as_array).into_iter().flatten() {
        let hash = jstr(t, "infohash").to_lowercase();
        let title = jstr(t, "name");
        if hash.is_empty() || title.is_empty() {
            continue;
        }
        out.push(SearchResult {
            magnet: Some(make_magnet(&hash, &title)),
            info_hash: Some(hash),
            size: jnum(t, "size_bytes").max(0) as u64,
            seeders: jnum(t, "seeders"),
            leechers: jnum(t, "leechers"),
            published: chrono::DateTime::from_timestamp(jnum(t, "created_unix"), 0).map(|d| d.to_rfc3339()),
            source: "torrentscsv".into(),
            title,
            ..Default::default()
        });
    }
    out
}

// ================================================================ bangumi.moe

pub fn parse_bangumimoe(v: &Value, base: &str) -> Vec<SearchResult> {
    let mut out = vec![];
    for t in v.get("torrents").and_then(Value::as_array).into_iter().flatten() {
        let title = jstr(t, "title");
        let hash = jstr(t, "infoHash").to_lowercase();
        let magnet = Some(jstr(t, "magnet"))
            .filter(|m| m.starts_with("magnet:"))
            .or_else(|| (hash.len() == 40).then(|| make_magnet(&hash, &title)));
        if title.is_empty() || magnet.is_none() {
            continue;
        }
        let id = jstr(t, "_id");
        out.push(SearchResult {
            size: parse_size(&jstr(t, "size")),
            seeders: jnum(t, "seeders"),
            leechers: jnum(t, "leechers"),
            magnet,
            details: (!id.is_empty()).then(|| format!("{base}/torrent/{id}")),
            info_hash: Some(hash).filter(|h| !h.is_empty()),
            source: "bangumimoe".into(),
            category: "anime".into(),
            published: Some(jstr(t, "publish_time")).filter(|d| !d.is_empty()),
            title,
            ..Default::default()
        });
    }
    out
}

// ================================================================ SubsPlease

pub fn parse_subsplease(v: &Value) -> Vec<SearchResult> {
    let mut out = vec![];
    for e in v.as_object().into_iter().flat_map(|o| o.values()) {
        let show = jstr(e, "show");
        let ep = jstr(e, "episode");
        for d in e.get("downloads").and_then(Value::as_array).into_iter().flatten() {
            let magnet = jstr(d, "magnet");
            if !magnet.starts_with("magnet:") {
                continue;
            }
            out.push(SearchResult {
                title: format!("[SubsPlease] {show} - {ep} ({}p)", jstr(d, "res")),
                size: XL_RE.captures(&magnet).and_then(|c| c[1].parse().ok()).unwrap_or(0),
                info_hash: magnet_hash(&magnet),
                magnet: Some(magnet),
                source: "subsplease".into(),
                category: "anime".into(),
                published: Some(jstr(e, "release_date")).filter(|d| !d.is_empty()),
                ..Default::default()
            });
        }
    }
    out
}

// ================================================================ Internet Archive

pub fn parse_archive(v: &Value, base: &str) -> Vec<SearchResult> {
    let mut out = vec![];
    for d in v.pointer("/response/docs").and_then(Value::as_array).into_iter().flatten() {
        let id = jstr(d, "identifier");
        if id.is_empty() {
            continue;
        }
        let title = Some(jstr(d, "title")).filter(|t| !t.is_empty()).unwrap_or_else(|| id.clone());
        let category = match jstr(d, "mediatype").as_str() {
            "movies" => "movie",
            "audio" | "etree" => "music",
            "texts" => "book",
            "software" => "software",
            _ => "other",
        };
        out.push(SearchResult {
            title,
            size: jnum(d, "item_size").max(0) as u64,
            torrent_url: Some(format!("{base}/download/{id}/{id}_archive.torrent")),
            details: Some(format!("{base}/details/{id}")),
            source: "archive".into(),
            category: category.into(),
            published: Some(jstr(d, "publicdate")).filter(|d| !d.is_empty()),
            ..Default::default()
        });
    }
    out
}

// ================================================================ HTML scrapers

use scraper::{ElementRef, Html, Selector};

fn sel(s: &str) -> Selector {
    Selector::parse(s).unwrap()
}

fn text_of(e: Option<ElementRef>) -> String {
    e.map(|x| squash(&x.text().collect::<String>())).unwrap_or_default()
}

fn magnet_result(magnet: String, title: String) -> SearchResult {
    let magnet = magnet.replace("&amp;", "&");
    SearchResult {
        info_hash: magnet_hash(&magnet),
        magnet: Some(magnet),
        title,
        ..Default::default()
    }
}

pub fn parse_1337x(html: &str, base: &str) -> Vec<SearchResult> {
    let doc = Html::parse_document(html);
    let (row, name, seeds, leech, size, date) = (
        sel("table.table-list tbody tr"),
        sel("td.name a[href^='/torrent/']"),
        sel("td.seeds"),
        sel("td.leeches"),
        sel("td.size"),
        sel("td.coll-date"),
    );
    let mut out = vec![];
    for tr in doc.select(&row) {
        let Some(a) = tr.select(&name).next() else { continue };
        let href = a.value().attr("href").unwrap_or_default();
        // size cell contains the size followed by the seeders count in a <span>
        let size_txt = tr.select(&size).next().and_then(|e| e.text().next()).unwrap_or_default().to_string();
        out.push(SearchResult {
            title: a.text().collect::<String>().trim().to_string(),
            details: Some(format!("{base}{href}")),
            seeders: text_of(tr.select(&seeds).next()).parse().unwrap_or(0),
            leechers: text_of(tr.select(&leech).next()).parse().unwrap_or(0),
            size: parse_size(&size_txt),
            published: Some(text_of(tr.select(&date).next())).filter(|s| !s.is_empty()),
            source: "1337x".into(),
            ..Default::default()
        });
    }
    out
}

pub fn parse_bitsearch(html: &str, base: &str) -> Vec<SearchResult> {
    let doc = Html::parse_document(html);
    let (card, title, meta, span, seeds, leech, magnet, torrent) = (
        sel("div.torrent-result-card"),
        sel("h3 a"),
        sel("div.torrent-result-meta"),
        sel("span"),
        sel("[data-swarm-field='seeders']"),
        sel("[data-swarm-field='leechers']"),
        sel("a[href^='magnet:']"),
        sel("a[href^='/download/torrent/']"),
    );
    let mut out = vec![];
    for c in doc.select(&card) {
        let Some(a) = c.select(&title).next() else { continue };
        let Some(m) = c.select(&magnet).next().and_then(|m| m.value().attr("href")) else {
            continue;
        };
        let mut r = magnet_result(m.to_string(), text_of(Some(a)));
        // first meta row: <span><i/><span>category</span></span> <span>…size…</span> <span>…date…</span>
        let info: Vec<String> = c
            .select(&meta)
            .next()
            .map(|m| m.children().filter_map(ElementRef::wrap).map(|s| text_of(s.select(&span).next())).collect())
            .unwrap_or_default();
        r.category = info.first().map(|s| map_category(s)).unwrap_or_default();
        r.size = info.get(1).map(|s| parse_size(s)).unwrap_or(0);
        r.published = info.get(2).cloned().filter(|s| !s.is_empty());
        r.seeders = text_of(c.select(&seeds).next()).parse().unwrap_or(0);
        r.leechers = text_of(c.select(&leech).next()).parse().unwrap_or(0);
        r.details = a.value().attr("href").map(|h| absolute(base, h));
        r.torrent_url = c.select(&torrent).next().and_then(|t| t.value().attr("href")).map(|h| absolute(base, h));
        out.push(r);
    }
    out
}

pub fn parse_rutor(html: &str, base: &str) -> Vec<SearchResult> {
    let doc = Html::parse_document(html);
    let (row, td, magnet, name, right, green, red) = (
        sel("tr.gai, tr.tum"),
        sel("td"),
        sel("a[href^='magnet:']"),
        sel("a[href^='/torrent/']"),
        sel("td[align='right']"),
        sel("span.green"),
        sel("span.red"),
    );
    let mut out = vec![];
    for tr in doc.select(&row) {
        let (Some(m), Some(a)) = (tr.select(&magnet).next(), tr.select(&name).next()) else {
            continue;
        };
        let mut r = magnet_result(m.value().attr("href").unwrap_or_default().to_string(), text_of(Some(a)));
        r.details = a.value().attr("href").map(|h| absolute(base, h));
        r.size = parse_size(&text_of(tr.select(&right).last()));
        r.seeders = text_of(tr.select(&green).next()).parse().unwrap_or(0);
        r.leechers = text_of(tr.select(&red).next()).parse().unwrap_or(0);
        r.published = Some(text_of(tr.select(&td).next())).filter(|s| !s.is_empty());
        out.push(r);
    }
    out
}

pub fn parse_torrentkitty(html: &str, base: &str) -> Vec<SearchResult> {
    let doc = Html::parse_document(html);
    let (row, name, size, date, magnet, info) = (
        sel("table#archiveResult tr"),
        sel("td.name"),
        sel("td.size"),
        sel("td.date"),
        sel("a[rel='magnet']"),
        sel("a[rel='information']"),
    );
    let mut out = vec![];
    for tr in doc.select(&row) {
        let (Some(n), Some(m)) = (tr.select(&name).next(), tr.select(&magnet).next()) else {
            continue;
        };
        let mut r = magnet_result(m.value().attr("href").unwrap_or_default().to_string(), text_of(Some(n)));
        r.size = parse_size(&text_of(tr.select(&size).next()));
        r.published = Some(text_of(tr.select(&date).next())).filter(|s| !s.is_empty());
        r.details = tr.select(&info).next().and_then(|a| a.value().attr("href")).map(|h| absolute(base, h));
        out.push(r);
    }
    out
}

pub fn parse_kickass(html: &str, base: &str) -> Vec<SearchResult> {
    let doc = Html::parse_document(html);
    let (row, name, size, seeds, leech, cat) = (
        sel("tr.odd, tr.even"),
        sel("a.cellMainLink"),
        sel("td.nobr.center"),
        sel("td.green"),
        sel("td.red"),
        sel("span.font11px strong a"),
    );
    let mut out = vec![];
    for tr in doc.select(&row) {
        let Some(a) = tr.select(&name).next() else { continue };
        out.push(SearchResult {
            title: text_of(Some(a)),
            details: a.value().attr("href").map(|h| absolute(base, h)),
            size: parse_size(&text_of(tr.select(&size).next())),
            seeders: text_of(tr.select(&seeds).next()).parse().unwrap_or(0),
            leechers: text_of(tr.select(&leech).next()).parse().unwrap_or(0),
            category: map_category(&text_of(tr.select(&cat).next())),
            source: "kickass".into(),
            ..Default::default()
        });
    }
    out
}

static MAGNET_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r#"magnet:\?xt=urn:bt[im]h:[^"'<>\s]+"#).unwrap());

pub fn extract_magnet(html: &str) -> Option<String> {
    MAGNET_RE.find(html).map(|m| m.as_str().replace("&amp;", "&"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Live check of every built-in source: `RESHUB_PROXY=socks5h://127.0.0.1:1086 cargo test live_sources -- --ignored --nocapture`
    #[tokio::test]
    #[ignore]
    async fn live_sources() {
        let http = crate::ctx::build_client(&std::env::var("RESHUB_PROXY").unwrap_or_default(), 25_000);
        let q = std::env::var("RESHUB_Q").unwrap_or_else(|_| "frieren".into());
        let futs = CATALOG.iter().map(|b| {
            let http = http.clone();
            let q = Query {
                q: q.clone(),
                ..Default::default()
            };
            async move { (b.name, builtin(b.name, None).unwrap().search(&http, &q).await) }
        });
        for (name, r) in futures::future::join_all(futs).await {
            match r {
                Ok(v) => {
                    let first = v
                        .first()
                        .map(|r| {
                            format!(
                                "{} | {}B s{} l{} mag={} tor={} det={}",
                                r.title,
                                r.size,
                                r.seeders,
                                r.leechers,
                                r.magnet.is_some(),
                                r.torrent_url.is_some(),
                                r.details.is_some()
                            )
                        })
                        .unwrap_or_default();
                    println!("OK   {name:<16} {:>4}  {first}", v.len());
                }
                Err(e) => println!("FAIL {name:<16} {e:#}"),
            }
        }
    }

    #[test]
    fn nyaa_rss() {
        let xml = r#"<?xml version="1.0" encoding="utf-8"?>
<rss xmlns:atom="http://www.w3.org/2005/Atom" xmlns:nyaa="https://nyaa.si/xmlns/nyaa" version="2.0">
<channel><title>Nyaa</title><link>https://nyaa.si/</link><description>x</description>
<item>
<title>[SubsPlease] Frieren - 01 (1080p) [ABCD1234].mkv</title>
<link>https://nyaa.si/download/1.torrent</link>
<guid isPermaLink="true">https://nyaa.si/view/1</guid>
<pubDate>Fri, 29 Sep 2023 10:00:00 -0000</pubDate>
<nyaa:seeders>1200</nyaa:seeders><nyaa:leechers>30</nyaa:leechers><nyaa:downloads>5000</nyaa:downloads>
<nyaa:infoHash>0123456789abcdef0123456789abcdef01234567</nyaa:infoHash>
<nyaa:categoryId>1_2</nyaa:categoryId><nyaa:category>Anime - English-translated</nyaa:category>
<nyaa:size>1.4 GiB</nyaa:size>
</item></channel></rss>"#;
        let v = parse_nyaa(xml).unwrap();
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].seeders, 1200);
        assert_eq!(v[0].category, "anime");
        assert_eq!(v[0].size, parse_size("1.4 GiB"));
        assert!(v[0].magnet.as_ref().unwrap().contains("0123456789abcdef"));
    }

    #[test]
    fn yts_json() {
        let v: Value = serde_json::from_str(r#"{"status":"ok","data":{"movie_count":1,"movies":[{"url":"https://yts.mx/movies/x","title_long":"Inception (2010)","torrents":[{"url":"https://yts.mx/torrent/download/H","hash":"ABCDEF","quality":"1080p","type":"bluray","video_codec":"x264","seeds":100,"peers":5,"size_bytes":2000000000,"date_uploaded":"2015-01-01"}]}]}}"#).unwrap();
        let r = parse_yts(&v);
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].title, "Inception (2010) [1080p bluray x264] [YTS]");
        assert_eq!(r[0].info_hash.as_deref(), Some("abcdef"));
        assert_eq!(r[0].seeders, 100);
    }

    #[test]
    fn apibay_json() {
        let v: Value = serde_json::from_str(r#"[{"id":"1","name":"Ubuntu 24.04 Desktop","info_hash":"AAAA","leechers":"3","seeders":"99","size":"5000000000","added":"1700000000","category":"303"},{"id":"0","name":"No results returned","info_hash":"0000000000000000000000000000000000000000","leechers":"0","seeders":"0","size":"0","category":"0"}]"#).unwrap();
        let r = parse_apibay(&v);
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].category, "software");
        assert_eq!(r[0].seeders, 99);
    }

    #[test]
    fn x1337_html() {
        let html = r#"<table class="table-list"><tbody><tr>
<td class="coll-1 name"><a href="/sub/1/0/" class="icon"></a><a href="/torrent/123/Some-Movie-2020/">Some Movie 2020 1080p</a></td>
<td class="coll-2 seeds">321</td><td class="coll-3 leeches">12</td><td class="coll-date">Jan. 1st '21</td>
<td class="coll-4 size mob-uploader">2.1 GB<span class="seeds">321</span></td></tr></tbody></table>"#;
        let r = parse_1337x(html, "https://1337x.to");
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].title, "Some Movie 2020 1080p");
        assert_eq!(r[0].seeders, 321);
        assert_eq!(r[0].details.as_deref(), Some("https://1337x.to/torrent/123/Some-Movie-2020/"));
        assert_eq!(r[0].size, parse_size("2.1 GB"));
        assert_eq!(
            extract_magnet(r#"<a href="magnet:?xt=urn:btih:ABC&amp;dn=x">"#).as_deref(),
            Some("magnet:?xt=urn:btih:ABC&dn=x")
        );
    }
}
