use super::{map_category, Provider, Query, SearchResult};
use crate::config::TorznabIndexer;
use async_trait::async_trait;
use quick_xml::events::Event;
use quick_xml::Reader;

pub struct Torznab {
    cfg: TorznabIndexer,
}

impl Torznab {
    pub fn new(cfg: TorznabIndexer) -> Self {
        Self { cfg }
    }
}

/// Newznab/Torznab category ids for our categories.
fn cat_ids(cat: &str) -> &'static str {
    match cat {
        "movie" => "2000",
        "tv" => "5000",
        "anime" => "5070",
        "music" => "3000",
        "book" => "7000",
        "software" => "4000",
        "game" => "1000,4050",
        _ => "",
    }
}

fn torznab_cat(id: &str) -> String {
    match id.chars().next() {
        Some('1') => "game".into(),
        Some('2') => "movie".into(),
        Some('3') => "music".into(),
        Some('4') => {
            if id.starts_with("405") {
                "game".into()
            } else {
                "software".into()
            }
        }
        Some('5') => {
            if id == "5070" {
                "anime".into()
            } else {
                "tv".into()
            }
        }
        Some('7') => "book".into(),
        Some('6') => "other".into(),
        _ => String::new(),
    }
}

#[async_trait]
impl Provider for Torznab {
    fn name(&self) -> String {
        if self.cfg.name.is_empty() {
            "torznab".into()
        } else {
            self.cfg.name.clone()
        }
    }

    async fn search(&self, http: &reqwest::Client, q: &Query) -> anyhow::Result<Vec<SearchResult>> {
        let mut params = vec![
            ("t", "search".to_string()),
            ("q", q.q.clone()),
            ("apikey", self.cfg.api_key.clone()),
            ("limit", "100".into()),
        ];
        let cats = cat_ids(&q.cat);
        if !cats.is_empty() {
            params.push(("cat", cats.into()));
        }
        let xml = http.get(&self.cfg.url).query(&params).send().await?.error_for_status()?.text().await?;
        parse(&xml, &self.name())
    }
}

pub fn parse(xml: &str, source: &str) -> anyhow::Result<Vec<SearchResult>> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);
    let mut out = vec![];
    let mut cur: Option<SearchResult> = None;
    let mut field = String::new();
    let mut cat_text = String::new();
    loop {
        match reader.read_event()? {
            Event::Start(e) => {
                let n = String::from_utf8_lossy(e.name().as_ref()).to_string();
                if n == "item" {
                    cur = Some(SearchResult {
                        source: source.into(),
                        ..Default::default()
                    });
                    cat_text.clear();
                } else if n == "error" {
                    anyhow::bail!("indexer error");
                }
                field = n;
                if let Some(r) = cur.as_mut() {
                    handle_attrs(r, &e, &mut cat_text);
                }
            }
            Event::Empty(e) => {
                let n = String::from_utf8_lossy(e.name().as_ref()).to_string();
                if n == "error" {
                    let desc = e
                        .attributes()
                        .flatten()
                        .find(|a| a.key.as_ref() == b"description")
                        .map(|a| String::from_utf8_lossy(&a.value).to_string())
                        .unwrap_or_default();
                    anyhow::bail!("indexer error: {desc}");
                }
                if let Some(r) = cur.as_mut() {
                    handle_attrs(r, &e, &mut cat_text);
                }
            }
            Event::Text(t) => {
                if let Some(r) = cur.as_mut() {
                    let v = t.unescape().map(|c| c.into_owned()).unwrap_or_default();
                    set_field(r, &field, v, &mut cat_text);
                }
            }
            Event::CData(t) => {
                if let Some(r) = cur.as_mut() {
                    let v = String::from_utf8_lossy(&t).to_string();
                    set_field(r, &field, v, &mut cat_text);
                }
            }
            Event::End(e) => {
                if e.name().as_ref() == b"item" {
                    if let Some(mut r) = cur.take() {
                        if r.category.is_empty() {
                            r.category = map_category(&cat_text);
                        }
                        if r.magnet.is_some() || r.torrent_url.is_some() {
                            out.push(r);
                        }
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

fn set_field(r: &mut SearchResult, field: &str, v: String, cat_text: &mut String) {
    match field {
        "title" => r.title = v,
        "link" => {
            if v.starts_with("magnet:") {
                r.magnet = Some(v)
            } else if r.torrent_url.is_none() {
                r.torrent_url = Some(v)
            }
        }
        "size" => r.size = v.trim().parse().unwrap_or(r.size),
        "pubDate" => r.published = Some(v),
        "category" => {
            cat_text.push_str(&v);
            cat_text.push(' ');
        }
        "comments" | "guid" if r.details.is_none() && v.starts_with("http") => r.details = Some(v),
        _ => {}
    }
}

fn handle_attrs(r: &mut SearchResult, e: &quick_xml::events::BytesStart, cat_text: &mut String) {
    let name = e.name();
    let local = String::from_utf8_lossy(name.as_ref()).to_string();
    let get = |k: &[u8]| {
        e.attributes()
            .flatten()
            .find(|a| a.key.as_ref() == k)
            .map(|a| a.unescape_value().map(|c| c.into_owned()).unwrap_or_default())
    };
    if local == "enclosure" {
        if let Some(u) = get(b"url") {
            if u.starts_with("magnet:") {
                r.magnet = Some(u)
            } else {
                r.torrent_url = Some(u)
            }
        }
        if let Some(l) = get(b"length").and_then(|l| l.parse().ok()) {
            if r.size == 0 {
                r.size = l;
            }
        }
    } else if local.ends_with(":attr") || local == "attr" {
        let (n, v) = (get(b"name").unwrap_or_default(), get(b"value").unwrap_or_default());
        match n.as_str() {
            "seeders" => r.seeders = v.parse().unwrap_or(0),
            "peers" => r.leechers = (v.parse::<i64>().unwrap_or(0) - r.seeders).max(0),
            "leechers" => r.leechers = v.parse().unwrap_or(0),
            "infohash" => r.info_hash = Some(v.to_lowercase()),
            "magneturl" => r.magnet = Some(v),
            "size" => r.size = v.parse().unwrap_or(r.size),
            "category" if r.category.is_empty() => {
                let c = torznab_cat(&v);
                if !c.is_empty() {
                    r.category = c;
                }
                cat_text.push_str(&v);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const XML: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0" xmlns:torznab="http://torznab.com/schemas/2015/feed">
<channel><title>Jackett</title>
<item>
  <title>Big Buck Bunny 2008 1080p BluRay x264</title>
  <guid>https://tracker.example/details/1</guid>
  <link>http://127.0.0.1:9117/dl/x/?jackett_apikey=k&amp;path=abc</link>
  <comments>https://tracker.example/details/1</comments>
  <pubDate>Mon, 01 Jan 2024 00:00:00 +0000</pubDate>
  <size>1073741824</size>
  <category>2040</category>
  <enclosure url="http://127.0.0.1:9117/dl/x/?jackett_apikey=k&amp;path=abc" length="1073741824" type="application/x-bittorrent" />
  <torznab:attr name="category" value="2040" />
  <torznab:attr name="seeders" value="42" />
  <torznab:attr name="peers" value="50" />
  <torznab:attr name="infohash" value="ABCDEF0123" />
  <torznab:attr name="magneturl" value="magnet:?xt=urn:btih:abcdef0123&amp;dn=bbb" />
</item>
<item><title>No links</title></item>
</channel></rss>"#;

    #[test]
    fn parses_jackett_feed() {
        let v = parse(XML, "jackett").unwrap();
        assert_eq!(v.len(), 1);
        let r = &v[0];
        assert_eq!(r.title, "Big Buck Bunny 2008 1080p BluRay x264");
        assert_eq!(r.seeders, 42);
        assert_eq!(r.leechers, 8);
        assert_eq!(r.size, 1073741824);
        assert_eq!(r.category, "movie");
        assert_eq!(r.info_hash.as_deref(), Some("abcdef0123"));
        assert!(r.magnet.as_deref().unwrap().starts_with("magnet:?xt=urn:btih:abcdef0123"));
        assert!(r.torrent_url.as_deref().unwrap().contains("jackett_apikey=k&path=abc"));
    }

    #[test]
    fn error_feed() {
        assert!(parse(r#"<error code="100" description="Invalid API Key"/>"#, "x").is_err());
    }
}
