//! Configuration, read from the environment by the binary.

use std::path::PathBuf;
use std::time::Duration;

use reqwest::Url;

/// Settings for one prio-push instance.
#[derive(Clone, Debug)]
pub struct Config {
    /// Address to listen on (`LISTEN`, default `0.0.0.0:8080`).
    pub listen: String,
    /// The sync server everything is forwarded to (`UPSTREAM`, required).
    pub upstream: Url,
    /// Path prefix the sync routes are mounted under (`PREFIX`, default empty).
    /// Normalized to `""` or `/<path>` without a trailing slash.
    pub prefix: String,
    /// Directory holding the SQLite database (`DATA_DIR`).
    pub data_dir: PathBuf,
    /// Accept `http://` push endpoints (`ALLOW_HTTP_ENDPOINTS`, dev only).
    pub allow_http_endpoints: bool,
    /// At most one push per device per window; pushes inside it are merged.
    pub coalesce: Duration,
    /// Delay before the second try of a failed push; doubled before the third.
    pub retry_backoff: Duration,
    /// Timeout of one push request.
    pub push_timeout: Duration,
    /// A registration not refreshed for this long is deleted.
    pub registration_ttl: Duration,
    /// Most devices kept per client id; registering one more drops the oldest.
    pub max_devices: usize,
}

/// Default `LISTEN`.
pub const DEFAULT_LISTEN: &str = "0.0.0.0:8080";
/// Default `DATA_DIR`.
pub const DEFAULT_DATA_DIR: &str = "/var/lib/prio-push";

impl Config {
    /// The spec's defaults for everything but the upstream and the data directory.
    pub fn new(upstream: Url, data_dir: PathBuf) -> Config {
        Config {
            listen: DEFAULT_LISTEN.to_string(),
            upstream,
            prefix: String::new(),
            data_dir,
            allow_http_endpoints: false,
            coalesce: Duration::from_secs(5),
            retry_backoff: Duration::from_secs(1),
            push_timeout: Duration::from_secs(10),
            registration_ttl: Duration::from_secs(30 * 24 * 60 * 60),
            max_devices: 20,
        }
    }

    /// Reads `LISTEN`, `UPSTREAM`, `PREFIX`, `DATA_DIR` and `ALLOW_HTTP_ENDPOINTS`.
    pub fn from_env() -> Result<Config, String> {
        Config::from_lookup(|k| std::env::var(k).ok())
    }

    fn from_lookup(get: impl Fn(&str) -> Option<String>) -> Result<Config, String> {
        let set = |k: &str| get(k).filter(|v| !v.trim().is_empty());
        let upstream = set("UPSTREAM").ok_or("UPSTREAM is required (the sync server's URL)")?;
        let upstream = parse_upstream(upstream.trim())?;
        let data_dir = set("DATA_DIR").unwrap_or_else(|| DEFAULT_DATA_DIR.to_string());
        let mut cfg = Config::new(upstream, PathBuf::from(data_dir));
        if let Some(listen) = set("LISTEN") {
            cfg.listen = listen.trim().to_string();
        }
        cfg.prefix = normalize_prefix(&get("PREFIX").unwrap_or_default())?;
        cfg.allow_http_endpoints = match get("ALLOW_HTTP_ENDPOINTS") {
            None => false,
            Some(v) => parse_bool(&v).ok_or("ALLOW_HTTP_ENDPOINTS must be true or false")?,
        };
        Ok(cfg)
    }
}

fn parse_upstream(s: &str) -> Result<Url, String> {
    let url = Url::parse(s).map_err(|e| format!("UPSTREAM is not a URL: {e}"))?;
    if !matches!(url.scheme(), "http" | "https") || !url.has_host() {
        return Err("UPSTREAM must be an http:// or https:// URL".into());
    }
    if url.query().is_some() || url.fragment().is_some() {
        return Err("UPSTREAM must not have a query or fragment".into());
    }
    Ok(url)
}

/// `""`, `"/"` → `""`; `"sync"`, `"/sync/"` → `"/sync"`.
pub(crate) fn normalize_prefix(s: &str) -> Result<String, String> {
    let trimmed = s.trim().trim_matches('/');
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    if trimmed.contains(['?', '#'])
        || trimmed.contains(char::is_whitespace)
        || trimmed.split('/').any(str::is_empty)
    {
        return Err("PREFIX must be a path such as /sync".into());
    }
    Ok(format!("/{trimmed}"))
}

fn parse_bool(s: &str) -> Option<bool> {
    match s.trim().to_ascii_lowercase().as_str() {
        "" | "0" | "false" | "no" | "off" => Some(false),
        "1" | "true" | "yes" | "on" => Some(true),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn from(vars: &[(&str, &str)]) -> Result<Config, String> {
        let map: HashMap<String, String> = vars
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        Config::from_lookup(|k| map.get(k).cloned())
    }

    #[test]
    fn defaults() {
        let cfg = from(&[("UPSTREAM", "http://prio-sync:8080")]).unwrap();
        assert_eq!(cfg.listen, "0.0.0.0:8080");
        assert_eq!(cfg.upstream.as_str(), "http://prio-sync:8080/");
        assert_eq!(cfg.prefix, "");
        assert_eq!(cfg.data_dir, PathBuf::from("/var/lib/prio-push"));
        assert!(!cfg.allow_http_endpoints);
        assert_eq!(cfg.coalesce, Duration::from_secs(5));
        assert_eq!(cfg.max_devices, 20);
    }

    #[test]
    fn reads_every_variable() {
        let cfg = from(&[
            ("UPSTREAM", "http://prio-sync:8080/base/"),
            ("LISTEN", "127.0.0.1:9000"),
            ("PREFIX", "/sync/"),
            ("DATA_DIR", "/data"),
            ("ALLOW_HTTP_ENDPOINTS", "true"),
        ])
        .unwrap();
        assert_eq!(cfg.listen, "127.0.0.1:9000");
        assert_eq!(cfg.upstream.path(), "/base/");
        assert_eq!(cfg.prefix, "/sync");
        assert_eq!(cfg.data_dir, PathBuf::from("/data"));
        assert!(cfg.allow_http_endpoints);
    }

    #[test]
    fn rejects_bad_values() {
        assert!(from(&[]).is_err());
        assert!(from(&[("UPSTREAM", "prio-sync:8080")]).is_err());
        assert!(from(&[("UPSTREAM", "ftp://prio-sync")]).is_err());
        assert!(from(&[("UPSTREAM", "http://prio-sync/?x=1")]).is_err());
        let up = ("UPSTREAM", "http://prio-sync");
        assert!(from(&[up, ("ALLOW_HTTP_ENDPOINTS", "maybe")]).is_err());
        assert!(from(&[up, ("PREFIX", "/a//b")]).is_err());
        assert!(from(&[up, ("PREFIX", "/a?b")]).is_err());
        assert!(from(&[up, ("PREFIX", "C:/Program Files/Git/sync")]).is_err());
    }

    #[test]
    fn normalizes_prefixes() {
        assert_eq!(normalize_prefix("").unwrap(), "");
        assert_eq!(normalize_prefix("/").unwrap(), "");
        assert_eq!(normalize_prefix("sync").unwrap(), "/sync");
        assert_eq!(normalize_prefix("/sync/").unwrap(), "/sync");
        assert_eq!(normalize_prefix("/a/b").unwrap(), "/a/b");
    }
}
