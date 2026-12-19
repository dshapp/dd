use base64::Engine;

pub struct Parsed {
    pub uri: String,
    /// http | ftp | sftp | magnet | torrent-url | metalink
    pub kind: String,
}

pub enum Fetched {
    Magnet(String),
    Torrent(Vec<u8>),
}

/// Validate a user supplied download link and normalize vendor specific schemes
/// (thunder://, flashget://, qqdl://) to their real URL.
pub fn normalize(raw: &str) -> Result<Parsed, String> {
    let mut s = raw.trim().to_string();
    for _ in 0..3 {
        let lower = s.to_lowercase();
        if let Some(rest) = lower.strip_prefix("thunder://").map(|_| &s[10..]) {
            let d = decode_b64(rest)?;
            s = d.trim_start_matches("AA").trim_end_matches("ZZ").to_string();
        } else if lower.starts_with("flashget://") {
            let rest = s[11..].split('&').next().unwrap_or("").to_string();
            let d = decode_b64(&rest)?;
            s = d.trim_start_matches("[FLASHGET]").trim_end_matches("[FLASHGET]").to_string();
        } else if lower.starts_with("qqdl://") {
            s = decode_b64(&s[7..])?;
        } else {
            break;
        }
    }
    let lower = s.to_lowercase();
    let kind = if lower.starts_with("magnet:?") {
        if !lower.contains("xt=urn:btih:") && !lower.contains("xt=urn:btmh:") {
            return Err("magnet link has no BitTorrent info hash".into());
        }
        "magnet"
    } else if lower.starts_with("http://") || lower.starts_with("https://") {
        let path = lower.split(['?', '#']).next().unwrap_or("");
        if path.ends_with(".torrent")
            || lower.contains("/torznab/")
            || lower.contains("jackett_apikey")
            || lower.contains("/download?apikey")
            || lower.contains("t=download")
        {
            "torrent-url"
        } else if path.ends_with(".metalink") || path.ends_with(".meta4") {
            "metalink"
        } else {
            "http"
        }
    } else if lower.starts_with("ftp://") || lower.starts_with("ftps://") {
        "ftp"
    } else if lower.starts_with("sftp://") {
        "sftp"
    } else if lower.len() == 40 && lower.chars().all(|c| c.is_ascii_hexdigit()) {
        s = format!("magnet:?xt=urn:btih:{lower}");
        "magnet"
    } else if lower.starts_with("ed2k://") {
        return Err("ed2k links are not supported".into());
    } else {
        return Err(format!("unsupported link: {}", raw.chars().take(80).collect::<String>()));
    };
    Ok(Parsed { uri: s, kind: kind.into() })
}

fn decode_b64(s: &str) -> Result<String, String> {
    let s = s.trim().trim_end_matches('/');
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(s)
        .or_else(|_| base64::engine::general_purpose::STANDARD_NO_PAD.decode(s))
        .map_err(|_| "invalid encoded link".to_string())?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

pub fn magnet_name(m: &str) -> Option<String> {
    let q = m.split_once('?')?.1;
    q.split('&').find_map(|kv| {
        let (k, v) = kv.split_once('=')?;
        (k == "dn").then(|| urlencoding::decode(&v.replace('+', " ")).map(|c| c.into_owned()).unwrap_or_default())
    })
}

pub fn magnet_hash(m: &str) -> Option<String> {
    let lower = m.to_lowercase();
    let i = lower.find("urn:btih:")? + 9;
    Some(lower[i..].split('&').next()?.to_string())
}

pub fn name_from_url(u: &str) -> String {
    let no_query = u.split(['?', '#']).next().unwrap_or("");
    // drop scheme://host so a bare host never becomes a file name
    let path = match no_query.find("://") {
        Some(i) => no_query[i + 3..].split_once('/').map(|(_, p)| p).unwrap_or(""),
        None => no_query,
    };
    let last = path.trim_end_matches('/').rsplit('/').next().unwrap_or("");
    if last.is_empty() {
        return String::new();
    }
    urlencoding::decode(last).map(|c| c.into_owned()).unwrap_or_else(|_| last.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds() {
        assert_eq!(normalize("https://x.com/a.iso").unwrap().kind, "http");
        assert_eq!(normalize("https://x.com/a.torrent?x=1").unwrap().kind, "torrent-url");
        assert_eq!(normalize("ftp://x.com/a").unwrap().kind, "ftp");
        assert_eq!(normalize("magnet:?xt=urn:btih:abc&dn=Foo+Bar").unwrap().kind, "magnet");
        assert!(normalize("magnet:?dn=x").is_err());
        assert!(normalize("ed2k://|file|").is_err());
        assert!(normalize("javascript:alert(1)").is_err());
        let h = normalize("0123456789abcdef0123456789ABCDEF01234567").unwrap();
        assert_eq!(h.kind, "magnet");
    }

    #[test]
    fn thunder() {
        let inner = base64::engine::general_purpose::STANDARD.encode("AAhttp://example.com/file.zipZZ");
        let p = normalize(&format!("thunder://{inner}")).unwrap();
        assert_eq!(p.uri, "http://example.com/file.zip");
    }

    #[test]
    fn names() {
        assert_eq!(magnet_name("magnet:?xt=urn:btih:abc&dn=Foo+Bar%201").as_deref(), Some("Foo Bar 1"));
        assert_eq!(magnet_hash("magnet:?xt=urn:btih:ABC&dn=x").as_deref(), Some("abc"));
        assert_eq!(name_from_url("https://a.com/x/%E4%B8%AD.zip?q=1"), "中.zip");
        assert_eq!(name_from_url("https://a.com/"), "");
    }
}
