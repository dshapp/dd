//! RSS: library feed output and subscriptions that auto-download matching items.
use crate::ctx::Ctx;
use crate::download::{AddOptions, Downloader};
use crate::error::ApiResult;
use crate::library::Item;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::Duration;

pub fn library_feed(items: &[Item], base: &str, token: &str, title: &str) -> String {
    let mut ch = rss::ChannelBuilder::default();
    ch.title(title.to_string())
        .link(base.to_string())
        .description("ResHub media library".to_string());
    let items: Vec<rss::Item> = items
        .iter()
        .map(|i| {
            let url = format!(
                "{base}/files/{}?token={token}",
                i.rel_path.split('/').map(|s| urlencoding::encode(s).into_owned()).collect::<Vec<_>>().join("/")
            );
            let mime = mime_guess::from_path(&i.name).first_or_octet_stream().to_string();
            let date = chrono::DateTime::parse_from_rfc3339(&i.added_at).map(|d| d.to_rfc2822()).ok();
            rss::ItemBuilder::default()
                .title(Some(i.name.clone()))
                .link(Some(url.clone()))
                .guid(Some(rss::GuidBuilder::default().value(format!("reshub-{}", i.id)).permalink(false).build()))
                .pub_date(date)
                .categories(vec![rss::CategoryBuilder::default().name(i.category.clone()).build()])
                .description(Some(i.rel_path.clone()))
                .enclosure(Some(
                    rss::EnclosureBuilder::default().url(url).length(i.size.to_string()).mime_type(mime).build(),
                ))
                .build()
        })
        .collect();
    ch.items(items);
    ch.build().to_string()
}

#[derive(Debug, Serialize, Deserialize, sqlx::FromRow)]
pub struct Subscription {
    #[serde(default)]
    pub id: i64,
    pub name: String,
    pub url: String,
    #[serde(default)]
    pub filter: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default)]
    pub initialized: bool,
    #[serde(default)]
    pub last_checked: Option<String>,
    #[serde(default)]
    pub last_error: Option<String>,
}
fn yes() -> bool {
    true
}

pub struct FeedItem {
    pub guid: String,
    pub title: String,
    pub link: String,
}

/// Extract downloadable links (magnet / torrent enclosure / link) from an RSS document.
pub fn parse_feed(xml: &str) -> anyhow::Result<Vec<FeedItem>> {
    let ch = rss::Channel::read_from(xml.as_bytes())?;
    Ok(ch
        .items()
        .iter()
        .filter_map(|it| {
            let title = it.title().unwrap_or_default().to_string();
            let link = it
                .enclosure()
                .map(|e| e.url().to_string())
                .filter(|u| !u.is_empty())
                .or_else(|| it.link().map(str::to_string))?;
            let guid = it.guid().map(|g| g.value().to_string()).unwrap_or_else(|| link.clone());
            Some(FeedItem { guid, title, link })
        })
        .collect())
}

pub async fn check(ctx: &Arc<Ctx>, dl: &Arc<Downloader>, sub: &Subscription) -> anyhow::Result<usize> {
    let xml = ctx.http().get(&sub.url).send().await?.error_for_status()?.text().await?;
    let items = parse_feed(&xml)?;
    let re = if sub.filter.trim().is_empty() {
        None
    } else {
        Some(Regex::new(&format!("(?i){}", sub.filter))?)
    };
    let mut added = 0;
    for it in items {
        let seen = sqlx::query("INSERT OR IGNORE INTO rss_seen(sub_id, guid) VALUES (?, ?)")
            .bind(sub.id)
            .bind(&it.guid)
            .execute(&ctx.db)
            .await?
            .rows_affected()
            == 0;
        if seen || !sub.initialized {
            // first check only marks the current backlog as seen
            continue;
        }
        if re.as_ref().map(|r| r.is_match(&it.title)).unwrap_or(true) {
            match dl.add_uri(&it.link, AddOptions::default(), true).await {
                Ok(t) => {
                    added += 1;
                    tracing::info!("rss {}: queued {} (task {})", sub.name, it.title, t.id);
                }
                Err(e) => tracing::warn!("rss {}: {} -> {e}", sub.name, it.title),
            }
        }
    }
    sqlx::query("UPDATE rss_subscriptions SET initialized=1, last_checked=?, last_error=NULL WHERE id=?")
        .bind(crate::util::now())
        .bind(sub.id)
        .execute(&ctx.db)
        .await?;
    Ok(added)
}

pub async fn check_all(ctx: &Arc<Ctx>, dl: &Arc<Downloader>) -> ApiResult<()> {
    let subs = sqlx::query_as::<_, Subscription>("SELECT * FROM rss_subscriptions WHERE enabled=1")
        .fetch_all(&ctx.db)
        .await?;
    for s in subs {
        if let Err(e) = check(ctx, dl, &s).await {
            tracing::warn!("rss {}: {e:#}", s.name);
            let _ = sqlx::query("UPDATE rss_subscriptions SET last_checked=?, last_error=? WHERE id=?")
                .bind(crate::util::now())
                .bind(format!("{e:#}"))
                .bind(s.id)
                .execute(&ctx.db)
                .await;
        }
    }
    Ok(())
}

pub fn spawn_poller(ctx: Arc<Ctx>, dl: Arc<Downloader>) {
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(20)).await;
        loop {
            let _ = check_all(&ctx, &dl).await;
            let mins = ctx.cfg().rss.interval_min.max(5);
            tokio::time::sleep(Duration::from_secs(mins * 60)).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn feed_roundtrip() {
        let items = vec![Item {
            id: 1,
            rel_path: "Movies/A B (2020)/a b.mkv".into(),
            name: "a b.mkv".into(),
            category: "movie".into(),
            kind: "video".into(),
            ext: "mkv".into(),
            size: 10,
            mtime: 0,
            added_at: "2024-01-01T00:00:00Z".into(),
            duration: None,
            width: None,
            height: None,
            vcodec: None,
            acodec: None,
            probed: true,
        }];
        let xml = library_feed(&items, "http://h:1", "tok", "ResHub");
        let parsed = parse_feed(&xml).unwrap();
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].link, "http://h:1/files/Movies/A%20B%20%282020%29/a%20b.mkv?token=tok");
        assert_eq!(parsed[0].guid, "reshub-1");
    }
}
