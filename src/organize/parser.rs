//! guessit-style release name parser.
use once_cell::sync::Lazy;
use regex::Regex;
use serde::Serialize;

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct ParsedName {
    pub title: String,
    pub year: Option<u32>,
    pub season: Option<u32>,
    pub episode: Option<u32>,
    pub resolution: Option<String>,
    pub group: Option<String>,
    /// Anime style "[Group] Title - 01" naming
    pub anime_style: bool,
    pub complete_season: bool,
}

static BRACKETS_LEAD: Lazy<Regex> = Lazy::new(|| Regex::new(r"^\s*[\[【]([^\]】]+)[\]】]\s*").unwrap());
static SXXEXX: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)\bS(\d{1,2})[ ._-]?E(\d{1,4})(?:-?E?\d{1,4})?\b").unwrap());
static NXNN: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)\b(\d{1,2})x(\d{2,3})\b").unwrap());
static SEASON_ONLY: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)\b(?:S(\d{1,2})|Season[ ._-]?(\d{1,2}))\b").unwrap());
static CN_SEASON: Lazy<Regex> = Lazy::new(|| Regex::new(r"第([一二三四五六七八九十\d]{1,3})季").unwrap());
static CN_EP: Lazy<Regex> = Lazy::new(|| Regex::new(r"第(\d{1,4})[集话話]").unwrap());
static ANIME_EP: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?:\s-\s|\[|【|\s)(\d{1,4})(?:v\d)?(?:\s?[-~]\s?\d{1,4}(?:v\d)?)?(?:\s|\]|】|$|\.)").unwrap());
static YEAR: Lazy<Regex> = Lazy::new(|| Regex::new(r"\b((?:19|20)\d{2})\b").unwrap());
static RES: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)\b(2160p|1080p|1080i|720p|576p|480p|4k|uhd)\b").unwrap());
static NOISE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)\b(2160p|1080p|1080i|720p|576p|480p|4k|uhd|hdr10?\+?|hdr|dv|dovi|sdr|blu-?ray|bdrip|brrip|bdremux|remux|web-?dl|webrip|web|hdtv|dvdrip|dvd|hdrip|x26[45]|h\.?26[45]|hevc|avc|aac\d?(\.\d)?|ac3|e-?ac-?3|ddp?\d?(\.\d)?|dts(-hd)?|truehd|atmos|flac|10bit|8bit|hi10p|proper|repack|extended|unrated|imax|complete|multi|dual|subbed|dubbed|internal|limited|nf|amzn|dsnp|hmax|atvp|cr|baha|chs|cht|gb|big5|简体|繁体|简繁|中字|双语|国语|粤语|内封|内嵌|外挂)\b").unwrap()
});
static EXT: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)\.[a-z0-9]{2,4}$").unwrap());
static PAREN_GROUP: Lazy<Regex> = Lazy::new(|| Regex::new(r"[\[【(（][^\]】)）]*[\]】)）]").unwrap());
static TRAIL_GROUP: Lazy<Regex> = Lazy::new(|| Regex::new(r"-([A-Za-z0-9]+)$").unwrap());

fn cn_num(s: &str) -> Option<u32> {
    if let Ok(n) = s.parse() {
        return Some(n);
    }
    let digit = |c: char| "零一二三四五六七八九".chars().position(|d| d == c).map(|v| v as u32);
    let cs: Vec<char> = s.chars().collect();
    match cs.as_slice() {
        ['十'] => Some(10),
        ['十', b] => Some(10 + digit(*b)?),
        [a, '十'] => Some(digit(*a)? * 10),
        [a, '十', b] => Some(digit(*a)? * 10 + digit(*b)?),
        [a] => digit(*a),
        _ => None,
    }
}

pub fn parse(name: &str) -> ParsedName {
    let mut p = ParsedName::default();
    let mut s = name.trim().to_string();
    if EXT.is_match(&s) && !s.ends_with(')') {
        let e = crate::util::ext_of(&s);
        if crate::util::file_kind(&e) != "other" || e == "torrent" {
            s = EXT.replace(&s, "").to_string();
        }
    }
    if let Some(c) = BRACKETS_LEAD.captures(&s) {
        let g = c[1].trim().to_string();
        // "[2023]" style leading year is not a group
        if !(g.len() == 4 && g.chars().all(|c| c.is_ascii_digit())) {
            p.group = Some(g);
            s = s[c.get(0).unwrap().end()..].to_string();
        }
    }
    p.resolution = RES.find(&s).map(|m| m.as_str().to_lowercase());

    // the earliest structural marker (SxxExx / year / quality) ends the title
    let mut cut = s.len();
    if let Some(c) = SXXEXX.captures(&s) {
        p.season = c[1].parse().ok();
        p.episode = c[2].parse().ok();
        cut = cut.min(c.get(0).unwrap().start());
    } else if let Some(c) = NXNN.captures(&s) {
        p.season = c[1].parse().ok();
        p.episode = c[2].parse().ok();
        cut = cut.min(c.get(0).unwrap().start());
    } else if let Some(c) = SEASON_ONLY.captures(&s) {
        p.season = c.get(1).or(c.get(2)).and_then(|m| m.as_str().parse().ok());
        p.complete_season = true;
        cut = cut.min(c.get(0).unwrap().start());
    }
    if let Some(c) = CN_SEASON.captures(&s) {
        p.season = p.season.or(cn_num(&c[1]));
        cut = cut.min(c.get(0).unwrap().start());
    }
    if let Some(c) = CN_EP.captures(&s) {
        p.episode = p.episode.or(c[1].parse().ok());
        p.season = p.season.or(Some(1));
        cut = cut.min(c.get(0).unwrap().start());
    }
    // years: take the last plausible one that is not at the very start (titles like "2001 A Space Odyssey")
    let years: Vec<_> = YEAR.captures_iter(&s).filter_map(|c| c.get(1)).filter(|m| m.start() > 0).collect();
    if let Some(m) = years.last() {
        let y: u32 = m.as_str().parse().unwrap_or(0);
        if (1900..=2100).contains(&y) {
            p.year = Some(y);
            cut = cut.min(m.start());
        }
    }
    if let Some(m) = NOISE.find(&s) {
        cut = cut.min(m.start());
    }
    // anime: "[Group] Title - 01 [1080p]"
    if p.group.is_some() && p.episode.is_none() {
        let head = &s[..cut.min(s.len())];
        if let Some(c) = ANIME_EP.captures_iter(head).last() {
            let m = c.get(1).unwrap();
            let n: u32 = m.as_str().parse().unwrap_or(0);
            if p.year != Some(n) && n < 2000 {
                p.episode = Some(n);
                p.anime_style = true;
                cut = cut.min(c.get(0).unwrap().start());
            }
        }
    }
    let mut title = s[..cut.min(s.len())].to_string();
    title = PAREN_GROUP.replace_all(&title, " ").to_string();
    if p.group.is_none() {
        if let Some(c) = TRAIL_GROUP.captures(s.trim()) {
            p.group = Some(c[1].to_string());
        }
    }
    let dotted = title.matches('.').count() >= 2 || title.matches('_').count() >= 2;
    if dotted {
        title = title.replace(['.', '_'], " ");
    }
    title = title.trim_matches(|c: char| c.is_whitespace() || "-–._[]()+&|".contains(c)).to_string();
    title = title.split_whitespace().collect::<Vec<_>>().join(" ");
    if title.is_empty() {
        // e.g. "[Group][Title][01]" - use the first bracket that is not group/number
        title = PAREN_GROUP
            .find_iter(&s)
            .map(|m| m.as_str().trim_matches(|c| "[]【】()（）".contains(c)).trim().to_string())
            .find(|t| !t.is_empty() && !t.chars().all(|c| c.is_ascii_digit()) && !NOISE.is_match(t))
            .unwrap_or_else(|| name.to_string());
    }
    p.title = title;
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(name: &str, title: &str, year: Option<u32>, s: Option<u32>, e: Option<u32>) {
        let p = parse(name);
        assert_eq!(
            (p.title.as_str(), p.year, p.season, p.episode),
            (title, year, s, e),
            "parsing {name:?} -> {p:?}"
        );
    }

    #[test]
    fn movies() {
        t("The.Matrix.1999.1080p.BluRay.x264-GROUP.mkv", "The Matrix", Some(1999), None, None);
        t("Inception (2010) [1080p] [BluRay] [YTS.MX]", "Inception", Some(2010), None, None);
        t("Blade Runner 2049 2017 2160p UHD BluRay x265", "Blade Runner 2049", Some(2017), None, None);
        t("2001.A.Space.Odyssey.1968.REMASTERED.1080p", "2001 A Space Odyssey", Some(1968), None, None);
        t(
            "Oppenheimer.2023.IMAX.2160p.WEB-DL.DDP5.1.Atmos.HDR.H.265",
            "Oppenheimer",
            Some(2023),
            None,
            None,
        );
        t("Big Buck Bunny", "Big Buck Bunny", None, None, None);
        t(
            "流浪地球2.The.Wandering.Earth.II.2023.2160p.WEB-DL",
            "流浪地球2 The Wandering Earth II",
            Some(2023),
            None,
            None,
        );
        t("Dune Part Two 2024 1080p WEBRip x264 AAC", "Dune Part Two", Some(2024), None, None);
        t("Spirited.Away.2001.JAPANESE.1080p.BluRay", "Spirited Away", Some(2001), None, None);
        t("Avatar.The.Way.of.Water.2022.HDR.2160p", "Avatar The Way of Water", Some(2022), None, None);
    }

    #[test]
    fn tv() {
        t("Breaking.Bad.S05E14.720p.HDTV.x264-IMMERSE.mkv", "Breaking Bad", None, Some(5), Some(14));
        t("The Office (US) S02E01 1080p", "The Office", None, Some(2), Some(1));
        t("Game.of.Thrones.S08.1080p.BluRay", "Game of Thrones", None, Some(8), None);
        t("Friends.10x05.The.One.Where.mkv", "Friends", None, Some(10), Some(5));
        t("Shogun.2024.S01E03.1080p.WEB.h264", "Shogun", Some(2024), Some(1), Some(3));
        t("Severance Season 2 Complete 1080p", "Severance", None, Some(2), None);
        t("三体.第1集.2023.4K.mp4", "三体", Some(2023), Some(1), Some(1));
        t("繁花 第二季 第12集", "繁花", None, Some(2), Some(12));
        t("The.Last.of.Us.S01E01-E02.2160p", "The Last of Us", None, Some(1), Some(1));
        t("Chernobyl.S01E05.Vichnaya.Pamyat.1080p", "Chernobyl", None, Some(1), Some(5));
    }

    #[test]
    fn anime() {
        let p = parse("[SubsPlease] Sousou no Frieren - 01 (1080p) [ABCD1234].mkv");
        assert_eq!(p.title, "Sousou no Frieren");
        assert_eq!(p.episode, Some(1));
        assert!(p.anime_style);
        assert_eq!(p.group.as_deref(), Some("SubsPlease"));
        let p = parse("[Lilith-Raws] Kusuriya no Hitorigoto - 12 [Baha][WEB-DL][1080p][AVC AAC][CHT][MP4]");
        assert_eq!(p.title, "Kusuriya no Hitorigoto");
        assert_eq!(p.episode, Some(12));
        let p = parse("【喵萌奶茶屋】★04月新番★[葬送的芙莉莲][05][1080p][简体]");
        assert_eq!(p.episode, Some(5));
        assert!(!p.title.is_empty());
        let p = parse("[TestSubs] Frieren Test - 01-02 [1080p]");
        assert_eq!((p.title.as_str(), p.episode, p.anime_style), ("Frieren Test", Some(1), true));
        let p = parse("[VCB-Studio] Mushishi [01-26][Ma10p_1080p]");
        assert_eq!((p.title.as_str(), p.episode, p.anime_style), ("Mushishi", Some(1), true));
        let p = parse("[Erai-raws] One Piece - 1100 [1080p].mkv");
        assert_eq!(p.title, "One Piece");
        assert_eq!(p.episode, Some(1100));
    }

    #[test]
    fn misc() {
        let p = parse("ubuntu-24.04-desktop-amd64.iso");
        assert!(p.title.to_lowercase().contains("ubuntu"));
        assert_eq!(p.year, None);
        let p = parse("Pink Floyd - The Dark Side of the Moon (1973) [FLAC]");
        assert_eq!(p.title, "Pink Floyd - The Dark Side of the Moon");
        assert_eq!(p.year, Some(1973));
        assert_eq!(cn_num("十二"), Some(12));
        assert_eq!(cn_num("二十"), Some(20));
    }
}
