use super::{map_category, Provider, Query, SearchResult};
use crate::util::parse_size;
use async_trait::async_trait;
use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::Value;

pub const DEFAULT_1337X_MIRRORS: &[&str] = &["https://1337x.to"];

const TRACKERS: &str = "&tr=udp%3A%2F%2Ftracker.opentrackr.org%3A1337%2Fannounce&tr=udp%3A%2F%2Fopen.stealth.si%3A80%2Fannounce&tr=udp%3A%2F%2Ftracker.torrent.eu.org%3A451%2Fannounce&tr=udp%3A%2F%2Fexodus.desync.com%3A6969%2Fannounce";

pub fn make_magnet(hash: &str, name: &str) -> String {
    format!("magnet:?xt=urn:btih:{}&dn={}{}", hash.to_lowercase(), urlencoding::encode(name), TRACKERS)
}

pub fn builtin(name: &str, base: Option<String>) -> Option<Box<dyn Provider>> {
    let b = |d: &str| base.clone().unwrap_or_else(|| d.to_string()).trim_end_matches('/').to_string();
    Some(match name {
        "nyaa" => Box::new(Nyaa { base: b("https://nyaa.si") }),
        "yts" => Box::new(Yts { base: b("https://yts.mx") }),
        "apibay" => Box::new(ApiBay { base: b("https://apibay.org") }),
        "1337x" => Box::new(X1337 {
            base: b(DEFAULT_1337X_MIRRORS[0]),
        }),
        _ => return None,
    })
}

// ---------------------------------------------------------------- nyaa (RSS)
pub struct Nyaa {
    base: String,
}

#[async_trait]
impl Provider for Nyaa {
    fn name(&self) -> String {
        "nyaa".into()
    }
    async fn search(&self, http: &reqwest::Client, q: &Query) -> anyhow::Result<Vec<SearchResult>> {
        if !q.cat.is_empty() && !["anime", "music", "book", "software", "game", "other"].contains(&q.cat.as_str()) {
            return Ok(vec![]);
        }
        let c = match q.cat.as_str() {
            "anime" => "1_0",
            "music" => "2_0",
            "book" => "3_0",
            "software" | "game" => "6_0",
            _ => "0_0",
        };
        let xml = http
            .get(format!("{}/", self.base))
            .query(&[("page", "rss"), ("q", q.q.as_str()), ("c", c), ("f", "0")])
            .send()
            .await?
            .error_for_status()?
            .text()
            .await?;
        parse_nyaa(&xml)
    }
}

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

// ---------------------------------------------------------------- YTS (movies, JSON API)
pub struct Yts {
    base: String,
}

#[async_trait]
impl Provider for Yts {
    fn name(&self) -> String {
        "yts".into()
    }
    async fn search(&self, http: &reqwest::Client, q: &Query) -> anyhow::Result<Vec<SearchResult>> {
        if !q.cat.is_empty() && q.cat != "movie" {
            return Ok(vec![]);
        }
        let v: Value = http
            .get(format!("{}/api/v2/list_movies.json", self.base))
            .query(&[("query_term", q.q.as_str()), ("limit", "50")])
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        Ok(parse_yts(&v))
    }
}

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

// ---------------------------------------------------------------- apibay (The Pirate Bay JSON API)
pub struct ApiBay {
    base: String,
}

#[async_trait]
impl Provider for ApiBay {
    fn name(&self) -> String {
        "apibay".into()
    }
    async fn search(&self, http: &reqwest::Client, q: &Query) -> anyhow::Result<Vec<SearchResult>> {
        let cat = match q.cat.as_str() {
            "movie" | "tv" | "anime" => "200",
            "music" => "100",
            "software" => "300",
            "game" => "400",
            _ => "0",
        };
        let v: Value = http
            .get(format!("{}/q.php", self.base))
            .query(&[("q", q.q.as_str()), ("cat", cat)])
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        Ok(parse_apibay(&v))
    }
}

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

// ---------------------------------------------------------------- 1337x (HTML scrape, magnet resolved lazily)
pub struct X1337 {
    base: String,
}

#[async_trait]
impl Provider for X1337 {
    fn name(&self) -> String {
        "1337x".into()
    }
    async fn search(&self, http: &reqwest::Client, q: &Query) -> anyhow::Result<Vec<SearchResult>> {
        let path = match q.cat.as_str() {
            "movie" => format!("/category-search/{}/Movies/1/", urlencoding::encode(&q.q)),
            "tv" => format!("/category-search/{}/TV/1/", urlencoding::encode(&q.q)),
            "anime" => format!("/category-search/{}/Anime/1/", urlencoding::encode(&q.q)),
            "music" => format!("/category-search/{}/Music/1/", urlencoding::encode(&q.q)),
            "game" => format!("/category-search/{}/Games/1/", urlencoding::encode(&q.q)),
            "software" => format!("/category-search/{}/Apps/1/", urlencoding::encode(&q.q)),
            _ => format!("/search/{}/1/", urlencoding::encode(&q.q)),
        };
        let html = http.get(format!("{}{}", self.base, path)).send().await?.error_for_status()?.text().await?;
        let mut v = parse_1337x(&html, &self.base);
        let cat = q.cat.clone();
        for r in &mut v {
            r.category = cat.clone();
        }
        Ok(v)
    }
}

pub fn parse_1337x(html: &str, base: &str) -> Vec<SearchResult> {
    use scraper::{Html, Selector};
    let doc = Html::parse_document(html);
    let row = Selector::parse("table.table-list tbody tr").unwrap();
    let name = Selector::parse("td.name a[href^='/torrent/']").unwrap();
    let seeds = Selector::parse("td.seeds").unwrap();
    let leech = Selector::parse("td.leeches").unwrap();
    let size = Selector::parse("td.size").unwrap();
    let date = Selector::parse("td.coll-date").unwrap();
    let text = |e: Option<scraper::ElementRef>| e.map(|x| x.text().collect::<String>()).unwrap_or_default();
    let mut out = vec![];
    for tr in doc.select(&row) {
        let Some(a) = tr.select(&name).next() else { continue };
        let href = a.value().attr("href").unwrap_or_default();
        // size cell contains the size followed by the seeders count in a <span>
        let size_txt = tr.select(&size).next().and_then(|e| e.text().next()).unwrap_or_default().to_string();
        out.push(SearchResult {
            title: a.text().collect::<String>().trim().to_string(),
            details: Some(format!("{base}{href}")),
            seeders: text(tr.select(&seeds).next()).trim().parse().unwrap_or(0),
            leechers: text(tr.select(&leech).next()).trim().parse().unwrap_or(0),
            size: parse_size(&size_txt),
            published: Some(text(tr.select(&date).next()).trim().to_string()).filter(|s| !s.is_empty()),
            source: "1337x".into(),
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
