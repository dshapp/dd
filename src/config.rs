use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

pub const MASK: &str = "******";

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Config {
    /// "default" or "lowmem" (low-memory devices: fewer threads/jobs, no transcoding)
    pub profile: String,
    pub server: ServerConfig,
    pub library: LibraryConfig,
    pub aria2: Aria2Config,
    pub search: SearchConfig,
    pub ai: AiConfig,
    pub tmdb: TmdbConfig,
    pub organize: OrganizeConfig,
    pub share: ShareConfig,
    pub transcode: TranscodeConfig,
    pub rss: RssConfig,
    /// Named proxies that search sources and downloads can refer to by name
    pub proxies: Vec<ProxyDef>,
}

/// Value of a proxy selector meaning "connect directly, ignore any default proxy".
pub const DIRECT: &str = "direct";

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
#[serde(default)]
pub struct ProxyDef {
    pub name: String,
    /// http://, https://, socks5:// or socks5h:// (DNS resolved by the proxy)
    pub url: String,
}

/// Download proxy rule: links matching `pattern` use `proxy`. First match wins.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
#[serde(default)]
pub struct ProxyRule {
    /// Comma separated: a domain (also matches subdomains, "*.x.com" accepted), "bt" for magnet/torrent tasks, or "*"
    pub pattern: String,
    /// Proxy name, a proxy URL, or "direct"
    pub proxy: String,
}

pub fn is_aria2_proxy(url: &str) -> bool {
    let l = url.trim().to_lowercase();
    l.starts_with("http://") || l.starts_with("https://") || l.starts_with("ftp://")
}

fn rule_matches(pattern: &str, host: Option<&str>, bt: bool) -> bool {
    pattern.split(',').map(|p| p.trim().to_lowercase()).filter(|p| !p.is_empty()).any(|p| {
        if p == "*" {
            return true;
        }
        if p == "bt" {
            return bt;
        }
        let d = p.trim_start_matches("*.").trim_start_matches('.');
        host.is_some_and(|h| h == d || h.ends_with(&format!(".{d}")))
    })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ServerConfig {
    pub listen: String,
    pub data_dir: String,
    /// External base URL used in RSS feeds, e.g. "http://nas.local:8080". Empty = derive from Host header.
    pub public_url: String,
    /// Tokio worker threads; 0 = min(cpu, 4)
    pub worker_threads: usize,
}
impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            listen: "0.0.0.0:8080".into(),
            data_dir: "./data".into(),
            public_url: String::new(),
            worker_threads: 0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct LibraryConfig {
    /// Organized media library root
    pub root: String,
    /// Where downloads land before organizing
    pub incoming: String,
    /// Refuse new downloads when free space (MB) is below this value
    pub min_free_space_mb: u64,
    /// Watch the library directory for external changes
    pub watch: bool,
}
impl Default for LibraryConfig {
    fn default() -> Self {
        Self {
            root: "./library".into(),
            incoming: "./downloads".into(),
            min_free_space_mb: 512,
            watch: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Aria2Config {
    /// Path to aria2c; empty = sidecar next to executable, then PATH
    pub path: String,
    /// 0 = pick a free port
    pub rpc_port: u16,
    pub max_concurrent: u32,
    pub split: u32,
    pub max_connection_per_server: u32,
    pub min_split_size: String,
    pub seed_ratio: f64,
    pub seed_time_min: u32,
    pub disk_cache: String,
    /// auto | none | prealloc | trunc | falloc
    pub file_allocation: String,
    pub max_download_limit: String,
    pub max_upload_limit: String,
    pub bt_trackers: Vec<String>,
    pub all_proxy: String,
    pub user_agent: String,
    /// BitTorrent / DHT listen port (TCP + UDP); forward it on your router for better speeds
    pub bt_listen_port: u16,
    pub extra_args: Vec<String>,
    /// Per-link proxy rules; links matching none use `all_proxy`
    pub proxy_rules: Vec<ProxyRule>,
}
impl Default for Aria2Config {
    fn default() -> Self {
        Self {
            path: String::new(),
            rpc_port: 0,
            max_concurrent: 5,
            split: 16,
            max_connection_per_server: 16,
            min_split_size: "1M".into(),
            seed_ratio: 0.0,
            seed_time_min: 0,
            disk_cache: "16M".into(),
            file_allocation: "auto".into(),
            max_download_limit: "0".into(),
            max_upload_limit: "0".into(),
            bt_trackers: vec![
                "udp://tracker.opentrackr.org:1337/announce".into(),
                "udp://open.demonii.com:1337/announce".into(),
                "udp://tracker.torrent.eu.org:451/announce".into(),
                "udp://exodus.desync.com:6969/announce".into(),
                "udp://open.stealth.si:80/announce".into(),
            ],
            all_proxy: String::new(),
            bt_listen_port: 51413,
            proxy_rules: vec![],
            user_agent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0 Safari/537.36".into(),
            extra_args: vec![],
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct TorznabIndexer {
    pub name: String,
    /// Torznab endpoint, e.g. http://127.0.0.1:9117/api/v2.0/indexers/all/results/torznab/api (Jackett)
    /// or http://127.0.0.1:9696/1/api (Prowlarr)
    pub url: String,
    pub api_key: String,
    pub enabled: bool,
}
impl Default for TorznabIndexer {
    fn default() -> Self {
        Self {
            name: String::new(),
            url: String::new(),
            api_key: String::new(),
            enabled: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SearchConfig {
    pub timeout_ms: u64,
    /// Default proxy for search & AI requests: a proxy name, a URL (http://, socks5://...) or empty for none
    pub proxy: String,
    /// Per-source proxy, source name -> proxy name / URL / "direct". Missing = `proxy`.
    pub source_proxy: BTreeMap<String, String>,
    /// Built-in providers, see `search::providers::CATALOG`
    pub builtin: Vec<String>,
    /// Mirror overrides, provider name -> base url (comma separated; tried before the built-in mirrors)
    pub base_urls: BTreeMap<String, String>,
    pub torznab: Vec<TorznabIndexer>,
    /// General web search engines used to find pages with magnet / torrent links
    pub engines: Vec<WebEngine>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct WebEngine {
    /// Source name shown in results; empty = kind
    pub name: String,
    /// brave | duckduckgo | bing | google | searxng
    pub kind: String,
    pub enabled: bool,
    /// Appended to the user's query, steers the engine towards download pages
    pub suffix: String,
    /// Result pages opened per search to extract links from
    pub max_pages: u32,
    /// google: Custom Search API key
    pub api_key: String,
    /// google: Programmable Search Engine id
    pub cx: String,
    /// searxng: instance base URL
    pub url: String,
}
impl Default for WebEngine {
    fn default() -> Self {
        Self {
            name: String::new(),
            kind: "brave".into(),
            enabled: true,
            suffix: "magnet torrent".into(),
            max_pages: 8,
            api_key: String::new(),
            cx: String::new(),
            url: String::new(),
        }
    }
}
impl Default for SearchConfig {
    fn default() -> Self {
        Self {
            timeout_ms: 10_000,
            proxy: String::new(),
            source_proxy: BTreeMap::new(),
            builtin: crate::search::providers::default_enabled(),
            base_urls: BTreeMap::new(),
            torznab: vec![],
            engines: vec![],
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AiConfig {
    pub enabled: bool,
    /// OpenAI compatible endpoint (OpenAI / DeepSeek / Ollama: http://127.0.0.1:11434/v1)
    pub base_url: String,
    pub api_key: String,
    pub model: String,
    /// Always ask the AI, even when rule-based confidence is high
    pub always: bool,
    /// Ask the AI when rule confidence is below this threshold
    pub threshold: f32,
    pub timeout_ms: u64,
}
impl Default for AiConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            base_url: "https://api.deepseek.com/v1".into(),
            api_key: String::new(),
            model: "deepseek-chat".into(),
            always: false,
            threshold: 0.75,
            timeout_ms: 30_000,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct TmdbConfig {
    pub api_key: String,
    pub language: String,
}
impl Default for TmdbConfig {
    fn default() -> Self {
        Self {
            api_key: String::new(),
            language: "zh-CN".into(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct OrganizeConfig {
    /// Organize completed downloads automatically
    pub auto: bool,
    /// move | hardlink | copy (hardlink keeps seeding possible)
    pub move_mode: String,
    /// category key -> directory name inside the library
    pub category_dirs: BTreeMap<String, String>,
    /// Regexes of files ignored when classifying
    pub ignore_patterns: Vec<String>,
}
impl Default for OrganizeConfig {
    fn default() -> Self {
        let dirs = [
            ("movie", "Movies"),
            ("tv", "TV Shows"),
            ("anime", "Anime"),
            ("music", "Music"),
            ("book", "Books"),
            ("software", "Software"),
            ("game", "Games"),
            ("image", "Pictures"),
            ("document", "Documents"),
            ("other", "Others"),
        ];
        Self {
            auto: true,
            move_mode: "move".into(),
            category_dirs: dirs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
            ignore_patterns: vec![
                r"(?i)\.(nfo|url|lnk|txt|exe\.txt)$".into(),
                r"(?i)(^|[\\/])sample([\\/]|\.|$)".into(),
                r"(?i)\.aria2$".into(),
                r"(?i)\.torrent$".into(),
            ],
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct FtpConfig {
    pub enabled: bool,
    pub listen: String,
    pub passive_ports: String,
    /// Public IP advertised for passive mode (empty = derive from control connection)
    pub passive_host: String,
}
impl Default for FtpConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            listen: "0.0.0.0:2121".into(),
            passive_ports: "50000-50100".into(),
            passive_host: String::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SmbConfig {
    pub enabled: bool,
    pub share_name: String,
    /// Path to Samba smbd (Linux). macOS uses 'sharing', Windows uses 'net share'.
    pub smbd_path: String,
    pub port: u16,
    pub guest: bool,
}
impl Default for SmbConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            share_name: "ResHub".into(),
            smbd_path: String::new(),
            port: 445,
            guest: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ShareConfig {
    pub webdav: bool,
    pub rss_feed: bool,
    pub ftp: FtpConfig,
    pub smb: SmbConfig,
}
impl Default for ShareConfig {
    fn default() -> Self {
        Self {
            webdav: true,
            rss_feed: true,
            ftp: FtpConfig::default(),
            smb: SmbConfig::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct TranscodeConfig {
    pub enabled: bool,
    pub ffmpeg_path: String,
    pub ffprobe_path: String,
    /// auto | none | videotoolbox | nvenc | qsv | vaapi
    pub hw_accel: String,
    pub max_jobs: usize,
    pub thumbnails: bool,
}
impl Default for TranscodeConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            ffmpeg_path: String::new(),
            ffprobe_path: String::new(),
            hw_accel: "auto".into(),
            max_jobs: 2,
            thumbnails: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct RssConfig {
    pub interval_min: u64,
}
impl Default for RssConfig {
    fn default() -> Self {
        Self { interval_min: 15 }
    }
}

impl Config {
    pub fn category_dir(&self, cat: &str) -> String {
        self.organize.category_dirs.get(cat).cloned().unwrap_or_else(|| {
            let mut c = cat.chars();
            match c.next() {
                Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
                None => "Others".into(),
            }
        })
    }

    pub fn masked(&self) -> Config {
        let mut c = self.clone();
        mask(&mut c.ai.api_key);
        mask(&mut c.tmdb.api_key);
        for t in &mut c.search.torznab {
            mask(&mut t.api_key);
        }
        for e in &mut c.search.engines {
            mask(&mut e.api_key);
        }
        c
    }

    /// Restore secrets the client sent back masked.
    pub fn restore_secrets(&mut self, old: &Config) {
        if self.ai.api_key == MASK {
            self.ai.api_key = old.ai.api_key.clone();
        }
        if self.tmdb.api_key == MASK {
            self.tmdb.api_key = old.tmdb.api_key.clone();
        }
        for (i, e) in self.search.engines.iter_mut().enumerate() {
            if e.api_key == MASK {
                e.api_key = old
                    .search
                    .engines
                    .iter()
                    .find(|o| o.kind == e.kind && o.name == e.name)
                    .or_else(|| old.search.engines.get(i))
                    .map(|o| o.api_key.clone())
                    .unwrap_or_default();
            }
        }
        for t in &mut self.search.torznab {
            if t.api_key == MASK {
                t.api_key = old
                    .search
                    .torznab
                    .iter()
                    .find(|o| o.url == t.url)
                    .map(|o| o.api_key.clone())
                    .unwrap_or_default();
            }
        }
    }

    fn apply_env(&mut self) {
        let env = |k: &str| std::env::var(format!("RESHUB_{k}")).ok().filter(|v| !v.is_empty());
        if let Some(v) = env("PROFILE") {
            self.profile = v;
        }
        if let Some(v) = env("LISTEN") {
            self.server.listen = v;
        }
        if let Some(v) = env("DATA_DIR") {
            self.server.data_dir = v;
        }
        if let Some(v) = env("PUBLIC_URL") {
            self.server.public_url = v;
        }
        if let Some(v) = env("LIBRARY_ROOT") {
            self.library.root = v;
        }
        if let Some(v) = env("INCOMING") {
            self.library.incoming = v;
        }
        if let Some(v) = env("ARIA2_PATH") {
            self.aria2.path = v;
        }
        if let Some(v) = env("FFMPEG_PATH") {
            self.transcode.ffmpeg_path = v;
        }
        if let Some(v) = env("AI_BASE_URL") {
            self.ai.base_url = v;
            self.ai.enabled = true;
        }
        if let Some(v) = env("AI_API_KEY") {
            self.ai.api_key = v;
            self.ai.enabled = true;
        }
        if let Some(v) = env("AI_MODEL") {
            self.ai.model = v;
        }
        if let Some(v) = env("TMDB_API_KEY") {
            self.tmdb.api_key = v;
        }
        if let Some(v) = env("PROXY") {
            self.search.proxy = v;
        }
    }

    /// Resolve a proxy selector to a proxy URL ("" = direct connection).
    /// `spec`: "" = use `default`, "direct" = none, a configured proxy name, or a literal proxy URL.
    pub fn resolve_proxy(&self, spec: &str, default: &str) -> String {
        let spec = spec.trim();
        if spec.is_empty() {
            return if default.trim().is_empty() {
                String::new()
            } else {
                self.resolve_proxy(default, "")
            };
        }
        if spec == DIRECT {
            return String::new();
        }
        if let Some(p) = self.proxies.iter().find(|p| p.name == spec) {
            return p.url.trim().to_string();
        }
        if spec.contains("://") {
            return spec.to_string();
        }
        tracing::warn!("unknown proxy \"{spec}\", connecting directly");
        String::new()
    }

    /// Proxy URL for a search source ("" = direct).
    pub fn search_proxy_for(&self, source: &str) -> String {
        let spec = self.search.source_proxy.get(source).map(String::as_str).unwrap_or("");
        self.resolve_proxy(spec, &self.search.proxy)
    }

    /// Default download proxy URL ("" = direct).
    pub fn download_default_proxy(&self) -> String {
        self.resolve_proxy(&self.aria2.all_proxy, "")
    }

    /// Proxy for one download: `explicit` (per task) wins, then the first matching rule.
    /// `None` = nothing specific, the engine-wide default applies.
    pub fn download_proxy_for(&self, uri: &str, kind: &str, explicit: &str) -> Option<String> {
        if !explicit.trim().is_empty() {
            return Some(self.resolve_proxy(explicit, &self.aria2.all_proxy));
        }
        let host = reqwest::Url::parse(uri).ok().and_then(|u| u.host_str().map(str::to_lowercase));
        let bt = matches!(kind, "magnet" | "torrent");
        let rule = self.aria2.proxy_rules.iter().find(|r| rule_matches(&r.pattern, host.as_deref(), bt))?;
        Some(self.resolve_proxy(&rule.proxy, &self.aria2.all_proxy))
    }

    /// aria2 only speaks HTTP/HTTPS/FTP proxies; return a message for every download proxy it cannot use.
    pub fn download_proxy_errors(&self) -> Vec<String> {
        let mut specs: Vec<(String, String)> = vec![("默认下载代理".into(), self.aria2.all_proxy.clone())];
        for r in &self.aria2.proxy_rules {
            specs.push((format!("规则 {}", r.pattern), r.proxy.clone()));
        }
        specs
            .into_iter()
            .filter_map(|(what, spec)| {
                let url = self.resolve_proxy(&spec, "");
                (!url.is_empty() && !is_aria2_proxy(&url)).then(|| format!("{what}：{url} 不是 HTTP 代理，aria2 只支持 http:// 代理"))
            })
            .collect()
    }

    /// Settings derived from the profile; applied at runtime only, never persisted.
    pub fn effective(&self) -> Config {
        let mut c = self.clone();
        if c.profile == "lowmem" {
            c.server.worker_threads = c.server.worker_threads.clamp(1, 2);
            c.aria2.max_concurrent = c.aria2.max_concurrent.min(2);
            c.aria2.disk_cache = "4M".into();
            c.aria2.split = c.aria2.split.min(8);
            c.transcode.max_jobs = 1;
            c.library.watch = false;
        }
        c
    }
}

fn mask(s: &mut String) {
    if !s.is_empty() {
        *s = MASK.into();
    }
}

pub fn load(path: &Path) -> anyhow::Result<Config> {
    let mut cfg: Config = if path.exists() {
        toml::from_str(&std::fs::read_to_string(path)?)?
    } else {
        let c = Config::default();
        save(path, &c)?;
        tracing::info!("wrote default config to {}", path.display());
        c
    };
    cfg.apply_env();
    Ok(cfg)
}

pub fn save(path: &Path, cfg: &Config) -> anyhow::Result<()> {
    if let Some(d) = path.parent() {
        if !d.as_os_str().is_empty() {
            std::fs::create_dir_all(d)?;
        }
    }
    let tmp = path.with_extension("toml.tmp");
    std::fs::write(&tmp, toml::to_string_pretty(cfg)?)?;
    std::fs::rename(tmp, path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn roundtrip_and_mask() {
        let mut c = Config::default();
        c.ai.api_key = "secret".into();
        let s = toml::to_string_pretty(&c).unwrap();
        let back: Config = toml::from_str(&s).unwrap();
        assert_eq!(back.ai.api_key, "secret");
        let mut m = c.masked();
        assert_eq!(m.ai.api_key, MASK);
        m.restore_secrets(&c);
        assert_eq!(m.ai.api_key, "secret");
        let partial: Config = toml::from_str("[server]\nlisten='127.0.0.1:1'").unwrap();
        assert_eq!(partial.server.listen, "127.0.0.1:1");
        assert_eq!(partial.aria2.split, 16);
    }

    #[test]
    fn proxy_resolution() {
        let mut c = Config {
            proxies: vec![ProxyDef {
                name: "clash".into(),
                url: "socks5h://127.0.0.1:1086".into(),
            }],
            ..Default::default()
        };
        c.search.proxy = "clash".into();
        c.search.source_proxy.insert("dmhy".into(), DIRECT.into());
        c.search.source_proxy.insert("yts".into(), "http://1.2.3.4:8080".into());
        assert_eq!(c.search_proxy_for("nyaa"), "socks5h://127.0.0.1:1086");
        assert_eq!(c.search_proxy_for("dmhy"), "");
        assert_eq!(c.search_proxy_for("yts"), "http://1.2.3.4:8080");
        c.search.proxy = String::new();
        assert_eq!(c.search_proxy_for("nyaa"), "");

        c.aria2.all_proxy = "clash".into();
        c.aria2.proxy_rules = vec![
            ProxyRule {
                pattern: "*.cn, baidu.com".into(),
                proxy: DIRECT.into(),
            },
            ProxyRule {
                pattern: "bt".into(),
                proxy: "http://9.9.9.9:1".into(),
            },
        ];
        assert_eq!(c.download_proxy_for("https://dl.example.cn/a.zip", "http", ""), Some(String::new()));
        assert_eq!(c.download_proxy_for("https://pan.baidu.com/x", "http", ""), Some(String::new()));
        assert_eq!(c.download_proxy_for("https://notbaidu.com/x", "http", ""), None);
        assert_eq!(c.download_proxy_for("magnet:?xt=urn:btih:aa", "magnet", ""), Some("http://9.9.9.9:1".into()));
        assert_eq!(
            c.download_proxy_for("https://pan.baidu.com/x", "http", "clash"),
            Some("socks5h://127.0.0.1:1086".into())
        );
        assert_eq!(c.download_default_proxy(), "socks5h://127.0.0.1:1086");

        let s = toml::to_string_pretty(&c).unwrap();
        let back: Config = toml::from_str(&s).unwrap();
        assert_eq!(back.proxies, c.proxies);
        assert_eq!(back.aria2.proxy_rules, c.aria2.proxy_rules);
        assert_eq!(back.search.source_proxy, c.search.source_proxy);
    }
}
