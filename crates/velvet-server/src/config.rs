//! Configuration, read from the environment by the binary.

use std::path::PathBuf;
use std::time::Duration;

/// Settings for one velvet-server instance. Its `Debug` leaves `smtp_url` out
/// (it may hold a password).
#[derive(Clone)]
pub struct Config {
    /// Address to listen on (`LISTEN`, default `0.0.0.0:8080`).
    pub listen: String,
    /// Path prefix the sync routes are mounted under (`PREFIX`, default empty).
    /// Normalized to `""` or `/<path>` without a trailing slash.
    pub prefix: String,
    /// Directory holding the SQLite databases (`DATA_DIR`).
    pub data_dir: PathBuf,
    /// Accept `http://` push endpoints (`ALLOW_HTTP_ENDPOINTS`, dev only).
    pub allow_http_endpoints: bool,
    /// Push endpoint hosts allowed to register (`ENDPOINT_HOSTS`,
    /// comma-separated, lowercase). `None` allows any host. An entry
    /// `.example.com` allows the subdomains of `example.com`.
    pub endpoint_hosts: Option<Vec<String>>,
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
    /// Who may create accounts through the API (`SIGNUP`, default `closed`).
    pub signup: SignupMode,
    /// Take the client IP for rate limits from the rightmost
    /// `X-Forwarded-For` entry instead of the socket peer
    /// (`TRUST_FORWARDED`, default false; only behind a proxy that sets it).
    pub trust_forwarded: bool,
    /// Accounts: link lifetimes, rate limits, password rules and Argon2 cost.
    pub limits: Limits,
    /// The web app's address, which every emailed link points to (`WEB_URL`,
    /// required): `http(s)://` with a host, without a trailing `/`.
    pub web_url: String,
    /// The SMTP server, in lettre's URL form such as
    /// `smtps://user:pass@mail.example.com:465` (`SMTP_URL`). Set together
    /// with `smtp_from`, or neither: without them no email is sent.
    pub smtp_url: Option<String>,
    /// The sender address, such as `Velvet <velvet@example.com>` (`SMTP_FROM`).
    pub smtp_from: Option<String>,
}

impl std::fmt::Debug for Config {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Config")
            .field("listen", &self.listen)
            .field("prefix", &self.prefix)
            .field("data_dir", &self.data_dir)
            .field("allow_http_endpoints", &self.allow_http_endpoints)
            .field("endpoint_hosts", &self.endpoint_hosts)
            .field("coalesce", &self.coalesce)
            .field("retry_backoff", &self.retry_backoff)
            .field("push_timeout", &self.push_timeout)
            .field("registration_ttl", &self.registration_ttl)
            .field("max_devices", &self.max_devices)
            .field("signup", &self.signup)
            .field("trust_forwarded", &self.trust_forwarded)
            .field("limits", &self.limits)
            .field("web_url", &self.web_url)
            .field("smtp_url", &self.smtp_url.as_ref().map(|_| "<redacted>"))
            .field("smtp_from", &self.smtp_from)
            .finish()
    }
}

/// `SIGNUP`. Each mode allows what the one before it does: the operator
/// can always create accounts; `invite` adds signup with an invite code;
/// `open` adds signup without one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignupMode {
    Closed,
    Invite,
    Open,
}

impl SignupMode {
    pub fn as_str(self) -> &'static str {
        match self {
            SignupMode::Closed => "closed",
            SignupMode::Invite => "invite",
            SignupMode::Open => "open",
        }
    }

    fn parse(s: &str) -> Option<SignupMode> {
        match s.trim().to_ascii_lowercase().as_str() {
            "closed" => Some(SignupMode::Closed),
            "invite" => Some(SignupMode::Invite),
            "open" => Some(SignupMode::Open),
            _ => None,
        }
    }
}

/// The accounts' operator settings, each read from the environment variable
/// named on its field. Zero or unparsable values are start-up errors; the
/// password length and Argon2 costs can't go below their defaults.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Limits {
    /// `VERIFY_LINK_DAYS` [7]: lifetime of an email verification link.
    pub verify_link: Duration,
    /// `RESET_LINK_HOURS` [1]: lifetime of a password reset link.
    pub reset_link: Duration,
    /// `ADMIN_RESET_LINK_HOURS` [24]: lifetime of an operator's reset link.
    pub admin_reset_link: Duration,
    /// `SET_PASSWORD_LINK_DAYS` [7]: lifetime of an operator's set-password link.
    pub set_password_link: Duration,
    /// `INVITE_DAYS` [7]: lifetime of an invite.
    pub invite: Duration,
    /// `PAIRING_MINUTES` [10]: lifetime of a pairing grant.
    pub pairing: Duration,
    /// `UNCONFIRMED_DAYS` [7]: unconfirmed accounts and decoys are deleted after this.
    pub unconfirmed: Duration,
    /// `RATE_LOGIN_PER_MIN` [10]: logins per (IP, email) per minute.
    pub rate_login_per_min: u32,
    /// `RATE_LOGIN_IP_PER_MIN` [30]: logins per IP per minute, and as many
    /// reset requests.
    pub rate_login_ip_per_min: u32,
    /// `RATE_SIGNUP_PER_HOUR` [5]: signups per IP per hour.
    pub rate_signup_per_hour: u32,
    /// `RATE_RESET_PER_HOUR` [3]: reset requests per email per hour.
    pub rate_reset_per_hour: u32,
    /// `RATE_RESEND_PER_HOUR` [3]: verification resends per session per hour.
    pub rate_resend_per_hour: u32,
    /// `RATE_PAIR_PER_MIN` [10]: pairing redemptions per IP per minute.
    pub rate_pair_per_min: u32,
    /// `PASSWORD_MIN_LENGTH` [8, at least 8]: in characters.
    pub password_min_length: u32,
    /// `ARGON2_M_KIB` [19456, at least that]: Argon2id memory cost.
    pub argon2_m_kib: u32,
    /// `ARGON2_T` [2, at least that]: Argon2id iterations.
    pub argon2_t: u32,
    /// `ARGON2_P` [1, at least that]: Argon2id parallelism.
    pub argon2_p: u32,
    /// `REQUIRE_EMAIL_CONFIRMATION` [true]: only meaningful with SMTP.
    pub require_email_confirmation: bool,
    /// `HASH_CONCURRENCY` [available parallelism, at least 2]: password
    /// hashes (Argon2) running at once; each holds `argon2_m_kib` of memory.
    pub hash_concurrency: u32,
    /// `SYNC_WRITE_BUDGET_MIB` [256]: body memory, in MiB, that sync writes
    /// may hold at once; a write takes about its `Content-Length`.
    pub sync_write_budget_mib: u32,
    /// How long a request waits for hashing or write-budget permits before
    /// it gets `503 busy`. No environment variable; tests shorten it.
    pub permit_wait: Duration,
    /// `MAX_EVENT_STREAMS_PER_SESSION` [10]: live event streams per session;
    /// a new one closes the session's oldest. `0` turns the channel off.
    pub event_streams_per_session: u32,
    /// `MAX_EVENT_STREAMS_PER_ACCOUNT` [200]: per account, same rule.
    /// `0` turns the channel off.
    pub event_streams_per_account: u32,
    /// `MAX_EVENT_STREAMS` [10000]: server-wide; past it new streams get
    /// `503 busy`. `0` turns the channel off.
    pub event_streams: u32,
    /// Interval of the keep-alive comment on an event stream. No
    /// environment variable; tests shorten it.
    pub keepalive: Duration,
    /// How often an event stream checks that its session is still live. No
    /// environment variable; tests shorten it.
    pub liveness_check: Duration,
}

const MINUTE: u64 = 60;
const HOUR: u64 = 60 * MINUTE;
const DAY: u64 = 24 * HOUR;

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            verify_link: Duration::from_secs(7 * DAY),
            reset_link: Duration::from_secs(HOUR),
            admin_reset_link: Duration::from_secs(24 * HOUR),
            set_password_link: Duration::from_secs(7 * DAY),
            invite: Duration::from_secs(7 * DAY),
            pairing: Duration::from_secs(10 * MINUTE),
            unconfirmed: Duration::from_secs(7 * DAY),
            rate_login_per_min: 10,
            rate_login_ip_per_min: 30,
            rate_signup_per_hour: 5,
            rate_reset_per_hour: 3,
            rate_resend_per_hour: 3,
            rate_pair_per_min: 10,
            password_min_length: 8,
            argon2_m_kib: 19456,
            argon2_t: 2,
            argon2_p: 1,
            require_email_confirmation: true,
            hash_concurrency: std::thread::available_parallelism()
                .map_or(2, |n| n.get())
                .clamp(2, u32::MAX as usize) as u32,
            sync_write_budget_mib: 256,
            permit_wait: Duration::from_secs(5),
            event_streams_per_session: 10,
            event_streams_per_account: 200,
            event_streams: 10_000,
            keepalive: Duration::from_secs(25),
            liveness_check: Duration::from_secs(60),
        }
    }
}

impl Limits {
    fn from_lookup(set: impl Fn(&str) -> Option<String>) -> Result<Limits, String> {
        let d = Limits::default();
        // A positive whole number, at least `floor`; unset gives `default`.
        let num = |k: &str, default: u32, floor: u32| -> Result<u32, String> {
            let Some(v) = set(k) else {
                return Ok(default);
            };
            match v.trim().parse::<u32>() {
                Ok(n) if n >= floor.max(1) => Ok(n),
                Ok(_) if floor > 1 => Err(format!("{k} must be at least {floor}")),
                _ => Err(format!("{k} must be a positive whole number")),
            }
        };
        // A whole number, `0` included (it turns a feature off).
        let num0 = |k: &str, default: u32| -> Result<u32, String> {
            let Some(v) = set(k) else {
                return Ok(default);
            };
            v.trim()
                .parse::<u32>()
                .map_err(|_| format!("{k} must be a whole number"))
        };
        let dur = |k: &str, default: Duration, unit: u64| -> Result<Duration, String> {
            let default = u32::try_from(default.as_secs() / unit).unwrap_or(u32::MAX);
            Ok(Duration::from_secs(u64::from(num(k, default, 1)?) * unit))
        };
        let limits = Limits {
            verify_link: dur("VERIFY_LINK_DAYS", d.verify_link, DAY)?,
            reset_link: dur("RESET_LINK_HOURS", d.reset_link, HOUR)?,
            admin_reset_link: dur("ADMIN_RESET_LINK_HOURS", d.admin_reset_link, HOUR)?,
            set_password_link: dur("SET_PASSWORD_LINK_DAYS", d.set_password_link, DAY)?,
            invite: dur("INVITE_DAYS", d.invite, DAY)?,
            pairing: dur("PAIRING_MINUTES", d.pairing, MINUTE)?,
            unconfirmed: dur("UNCONFIRMED_DAYS", d.unconfirmed, DAY)?,
            rate_login_per_min: num("RATE_LOGIN_PER_MIN", d.rate_login_per_min, 1)?,
            rate_login_ip_per_min: num("RATE_LOGIN_IP_PER_MIN", d.rate_login_ip_per_min, 1)?,
            rate_signup_per_hour: num("RATE_SIGNUP_PER_HOUR", d.rate_signup_per_hour, 1)?,
            rate_reset_per_hour: num("RATE_RESET_PER_HOUR", d.rate_reset_per_hour, 1)?,
            rate_resend_per_hour: num("RATE_RESEND_PER_HOUR", d.rate_resend_per_hour, 1)?,
            rate_pair_per_min: num("RATE_PAIR_PER_MIN", d.rate_pair_per_min, 1)?,
            password_min_length: num(
                "PASSWORD_MIN_LENGTH",
                d.password_min_length,
                d.password_min_length,
            )?,
            argon2_m_kib: num("ARGON2_M_KIB", d.argon2_m_kib, d.argon2_m_kib)?,
            argon2_t: num("ARGON2_T", d.argon2_t, d.argon2_t)?,
            argon2_p: num("ARGON2_P", d.argon2_p, d.argon2_p)?,
            require_email_confirmation: match set("REQUIRE_EMAIL_CONFIRMATION") {
                None => d.require_email_confirmation,
                Some(v) => {
                    parse_bool(&v).ok_or("REQUIRE_EMAIL_CONFIRMATION must be true or false")?
                }
            },
            hash_concurrency: num("HASH_CONCURRENCY", d.hash_concurrency, 1)?,
            sync_write_budget_mib: num("SYNC_WRITE_BUDGET_MIB", d.sync_write_budget_mib, 1)?,
            permit_wait: d.permit_wait,
            event_streams_per_session: num0(
                "MAX_EVENT_STREAMS_PER_SESSION",
                d.event_streams_per_session,
            )?,
            event_streams_per_account: num0(
                "MAX_EVENT_STREAMS_PER_ACCOUNT",
                d.event_streams_per_account,
            )?,
            event_streams: num0("MAX_EVENT_STREAMS", d.event_streams)?,
            keepalive: d.keepalive,
            liveness_check: d.liveness_check,
        };
        // Each is above its floor; Argon2 also limits them together.
        argon2::Params::new(limits.argon2_m_kib, limits.argon2_t, limits.argon2_p, None)
            .map_err(|e| format!("ARGON2_M_KIB, ARGON2_T and ARGON2_P don't go together: {e}"))?;
        Ok(limits)
    }
}

/// Default `LISTEN`.
pub const DEFAULT_LISTEN: &str = "0.0.0.0:8080";
/// Default `DATA_DIR`.
pub const DEFAULT_DATA_DIR: &str = "/var/lib/velvet-server";

impl Config {
    /// The spec's defaults for everything but the data directory.
    pub fn new(data_dir: PathBuf) -> Config {
        Config {
            listen: DEFAULT_LISTEN.to_string(),
            prefix: String::new(),
            data_dir,
            allow_http_endpoints: false,
            endpoint_hosts: None,
            coalesce: Duration::from_secs(5),
            retry_backoff: Duration::from_secs(1),
            push_timeout: Duration::from_secs(10),
            registration_ttl: Duration::from_secs(30 * 24 * 60 * 60),
            max_devices: 20,
            signup: SignupMode::Closed,
            trust_forwarded: false,
            limits: Limits::default(),
            web_url: String::new(),
            smtp_url: None,
            smtp_from: None,
        }
    }

    /// Checks the settings that have no usable default: `WEB_URL` (and
    /// normalizes it), and `SMTP_URL` and `SMTP_FROM` set together.
    pub(crate) fn check(&mut self) -> Result<(), String> {
        self.web_url = normalize_web_url(&self.web_url)?;
        match (&self.smtp_url, &self.smtp_from) {
            (Some(_), None) => {
                Err("SMTP_URL is set but SMTP_FROM isn't; set both or neither".into())
            }
            (None, Some(_)) => {
                Err("SMTP_FROM is set but SMTP_URL isn't; set both or neither".into())
            }
            _ => Ok(()),
        }
    }

    /// Reads `LISTEN`, `PREFIX`, `DATA_DIR`, `ALLOW_HTTP_ENDPOINTS`,
    /// `ENDPOINT_HOSTS`, `SIGNUP`, `TRUST_FORWARDED`, `WEB_URL`, `SMTP_URL`,
    /// `SMTP_FROM` and the [`Limits`] variables.
    pub fn from_env() -> Result<Config, String> {
        Config::from_lookup(|k| std::env::var(k).ok())
    }

    fn from_lookup(get: impl Fn(&str) -> Option<String>) -> Result<Config, String> {
        let set = |k: &str| get(k).filter(|v| !v.trim().is_empty());
        let data_dir = set("DATA_DIR").unwrap_or_else(|| DEFAULT_DATA_DIR.to_string());
        let mut cfg = Config::new(PathBuf::from(data_dir));
        if let Some(listen) = set("LISTEN") {
            cfg.listen = listen.trim().to_string();
        }
        cfg.prefix = normalize_prefix(&get("PREFIX").unwrap_or_default())?;
        cfg.allow_http_endpoints = match get("ALLOW_HTTP_ENDPOINTS") {
            None => false,
            Some(v) => parse_bool(&v).ok_or("ALLOW_HTTP_ENDPOINTS must be true or false")?,
        };
        cfg.endpoint_hosts = get("ENDPOINT_HOSTS").and_then(|v| parse_hosts(&v));
        if let Some(v) = set("SIGNUP") {
            cfg.signup = SignupMode::parse(&v).ok_or("SIGNUP must be closed, invite or open")?;
        }
        cfg.trust_forwarded = match get("TRUST_FORWARDED") {
            None => false,
            Some(v) => parse_bool(&v).ok_or("TRUST_FORWARDED must be true or false")?,
        };
        cfg.web_url = set("WEB_URL").unwrap_or_default();
        cfg.smtp_url = set("SMTP_URL").map(|v| v.trim().to_string());
        cfg.smtp_from = set("SMTP_FROM").map(|v| v.trim().to_string());
        cfg.limits = Limits::from_lookup(set)?;
        cfg.check()?;
        Ok(cfg)
    }
}

/// `"ntfy.example.com, .Example.org"` → `["ntfy.example.com", ".example.org"]`;
/// nothing listed → `None` (any host).
pub(crate) fn parse_hosts(s: &str) -> Option<Vec<String>> {
    let hosts: Vec<String> = s
        .split(',')
        .map(|h| h.trim().to_ascii_lowercase())
        .filter(|h| !h.is_empty() && h != ".")
        .collect();
    (!hosts.is_empty()).then_some(hosts)
}

/// `"https://web.example/"` → `"https://web.example"`: `http(s)://` with a
/// host, the trailing `/` removed.
pub(crate) fn normalize_web_url(s: &str) -> Result<String, String> {
    const BAD: &str =
        "WEB_URL must be the web app's http(s):// address, such as https://velvet.example.com";
    let s = s.trim();
    if s.is_empty() {
        return Err("WEB_URL is required: the web app's address, used in emailed links".into());
    }
    let url = reqwest::Url::parse(s).map_err(|_| BAD)?;
    let has_host = url.host_str().is_some_and(|h| !h.is_empty());
    if !matches!(url.scheme(), "http" | "https") || !has_host {
        return Err(BAD.into());
    }
    Ok(s.trim_end_matches('/').to_string())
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

    /// `vars`, with `WEB_URL` set unless they name it.
    fn from(vars: &[(&str, &str)]) -> Result<Config, String> {
        let mut map: HashMap<String, String> = vars
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        map.entry("WEB_URL".into())
            .or_insert_with(|| "https://web.example".into());
        Config::from_lookup(|k| map.get(k).cloned())
    }

    #[test]
    fn web_url_is_required_and_smtp_comes_in_pairs() {
        let cfg = from(&[("WEB_URL", " https://velvet.example.com/app/ ")]).unwrap();
        assert_eq!(cfg.web_url, "https://velvet.example.com/app");
        assert_eq!((cfg.smtp_url, cfg.smtp_from), (None, None));
        assert_eq!(
            from(&[("WEB_URL", "http://localhost:8080")])
                .unwrap()
                .web_url,
            "http://localhost:8080"
        );
        for bad in [
            "",
            " ",
            "web.example",
            "ftp://web.example",
            "https://",
            "mailto:a@b.c",
        ] {
            let err = from(&[("WEB_URL", bad)]).expect_err(bad);
            assert!(err.contains("WEB_URL"), "{bad}: {err}");
        }
        let cfg = from(&[
            ("SMTP_URL", "smtps://u:p@mail.example.com:465"),
            ("SMTP_FROM", "Velvet <velvet@example.com>"),
        ])
        .unwrap();
        assert_eq!(
            cfg.smtp_url.as_deref(),
            Some("smtps://u:p@mail.example.com:465")
        );
        assert_eq!(
            cfg.smtp_from.as_deref(),
            Some("Velvet <velvet@example.com>")
        );
        let err = from(&[("SMTP_URL", "smtp://localhost")]).unwrap_err();
        assert!(err.contains("SMTP_FROM"), "{err}");
        let err = from(&[("SMTP_FROM", "velvet@example.com")]).unwrap_err();
        assert!(err.contains("SMTP_URL"), "{err}");
    }

    #[test]
    fn defaults() {
        let cfg = from(&[]).unwrap();
        assert_eq!(cfg.listen, "0.0.0.0:8080");
        assert_eq!(cfg.prefix, "");
        assert_eq!(cfg.data_dir, PathBuf::from("/var/lib/velvet-server"));
        assert!(!cfg.allow_http_endpoints);
        assert_eq!(cfg.endpoint_hosts, None);
        assert_eq!(cfg.coalesce, Duration::from_secs(5));
        assert_eq!(cfg.max_devices, 20);
        assert_eq!(cfg.signup, SignupMode::Closed);
        assert!(!cfg.trust_forwarded);
    }

    #[test]
    fn reads_every_variable() {
        let cfg = from(&[
            ("LISTEN", "127.0.0.1:9000"),
            ("PREFIX", "/sync/"),
            ("DATA_DIR", "/data"),
            ("ALLOW_HTTP_ENDPOINTS", "true"),
            ("ENDPOINT_HOSTS", " ntfy.example.com, .Example.org ,"),
            ("SIGNUP", "Invite"),
            ("TRUST_FORWARDED", "1"),
        ])
        .unwrap();
        assert_eq!(cfg.signup, SignupMode::Invite);
        assert!(cfg.trust_forwarded);
        assert_eq!(
            from(&[("SIGNUP", "open")]).unwrap().signup,
            SignupMode::Open
        );
        assert_eq!(cfg.listen, "127.0.0.1:9000");
        assert_eq!(cfg.prefix, "/sync");
        assert_eq!(cfg.data_dir, PathBuf::from("/data"));
        assert!(cfg.allow_http_endpoints);
        assert_eq!(
            cfg.endpoint_hosts,
            Some(vec!["ntfy.example.com".into(), ".example.org".into()])
        );
        // Set but empty: any host.
        let cfg = from(&[("ENDPOINT_HOSTS", " , ")]).unwrap();
        assert_eq!(cfg.endpoint_hosts, None);
    }

    #[test]
    fn old_allow_any_client_variable_is_ignored() {
        // The removed test flag `ALLOW_ANY_CLIENT`: an old `.env` that
        // still sets it starts the server as if it were absent.
        let plain = format!("{:?}", from(&[]).unwrap());
        for v in ["true", "maybe"] {
            let cfg = from(&[("ALLOW_ANY_CLIENT", v)]).expect(v);
            assert_eq!(format!("{cfg:?}"), plain, "{v}");
        }
    }

    #[test]
    fn rejects_bad_values() {
        assert!(from(&[("ALLOW_HTTP_ENDPOINTS", "maybe")]).is_err());
        assert!(
            from(&[("SIGNUP", "public")])
                .unwrap_err()
                .contains("SIGNUP")
        );
        assert!(
            from(&[("TRUST_FORWARDED", "maybe")])
                .unwrap_err()
                .contains("TRUST_FORWARDED")
        );
        assert!(from(&[("PREFIX", "/a//b")]).is_err());
        assert!(from(&[("PREFIX", "/a?b")]).is_err());
        assert!(from(&[("PREFIX", "C:/Program Files/Git/sync")]).is_err());
    }

    #[test]
    fn limits_have_defaults_and_floors() {
        let l = from(&[]).unwrap().limits;
        assert_eq!(l, Limits::default());
        assert_eq!(l.verify_link, Duration::from_secs(7 * 24 * 60 * 60));
        assert_eq!(l.reset_link, Duration::from_secs(60 * 60));
        assert_eq!(l.admin_reset_link, Duration::from_secs(24 * 60 * 60));
        assert_eq!(l.set_password_link, Duration::from_secs(7 * 24 * 60 * 60));
        assert_eq!(l.invite, Duration::from_secs(7 * 24 * 60 * 60));
        assert_eq!(l.pairing, Duration::from_secs(10 * 60));
        assert_eq!(l.unconfirmed, Duration::from_secs(7 * 24 * 60 * 60));
        assert_eq!(
            (
                l.rate_login_per_min,
                l.rate_login_ip_per_min,
                l.rate_signup_per_hour,
                l.rate_reset_per_hour,
                l.rate_resend_per_hour,
                l.rate_pair_per_min,
            ),
            (10, 30, 5, 3, 3, 10)
        );
        assert_eq!(l.password_min_length, 8);
        assert_eq!((l.argon2_m_kib, l.argon2_t, l.argon2_p), (19456, 2, 1));
        assert!(l.require_email_confirmation);
        assert!(l.hash_concurrency >= 2);
        assert_eq!(l.sync_write_budget_mib, 256);
        assert_eq!(l.permit_wait, Duration::from_secs(5));
        assert_eq!(
            (
                l.event_streams_per_session,
                l.event_streams_per_account,
                l.event_streams
            ),
            (10, 200, 10_000)
        );
        let l = from(&[
            ("MAX_EVENT_STREAMS", "0"),
            ("MAX_EVENT_STREAMS_PER_SESSION", "3"),
        ])
        .unwrap()
        .limits;
        assert_eq!((l.event_streams, l.event_streams_per_session), (0, 3));
        assert!(from(&[("MAX_EVENT_STREAMS", "many")]).is_err());

        let l = from(&[("HASH_CONCURRENCY", "1"), ("SYNC_WRITE_BUDGET_MIB", "8")])
            .unwrap()
            .limits;
        assert_eq!((l.hash_concurrency, l.sync_write_budget_mib), (1, 8));

        let l = from(&[
            ("PAIRING_MINUTES", "5"),
            ("RESET_LINK_HOURS", "2"),
            ("RATE_LOGIN_PER_MIN", "20"),
            ("PASSWORD_MIN_LENGTH", "12"),
            ("ARGON2_T", "3"),
            ("REQUIRE_EMAIL_CONFIRMATION", "false"),
        ])
        .unwrap()
        .limits;
        assert_eq!(l.pairing, Duration::from_secs(5 * 60));
        assert_eq!(l.reset_link, Duration::from_secs(2 * 60 * 60));
        assert_eq!(l.rate_login_per_min, 20);
        assert_eq!(l.password_min_length, 12);
        assert_eq!(l.argon2_t, 3);
        assert!(!l.require_email_confirmation);

        for (k, v) in [
            ("PASSWORD_MIN_LENGTH", "6"),
            ("ARGON2_T", "1"),
            ("ARGON2_M_KIB", "1024"),
            ("RATE_LOGIN_PER_MIN", "0"),
            ("INVITE_DAYS", "0"),
            ("VERIFY_LINK_DAYS", "seven"),
            ("RATE_PAIR_PER_MIN", "-1"),
            ("HASH_CONCURRENCY", "0"),
            ("SYNC_WRITE_BUDGET_MIB", "lots"),
            ("REQUIRE_EMAIL_CONFIRMATION", "maybe"),
        ] {
            let err = from(&[(k, v)]).expect_err(k);
            assert!(err.contains(k), "{k}={v}: {err}");
        }
    }

    #[test]
    fn argon2_parameters_are_checked_together() {
        // Each above its floor, but Argon2 needs 8 KiB of memory per lane.
        let err = from(&[("ARGON2_P", "4096")]).unwrap_err();
        assert!(
            err.contains("ARGON2_M_KIB") && err.contains("ARGON2_P"),
            "{err}"
        );
        assert!(from(&[("ARGON2_P", "16777216"), ("ARGON2_M_KIB", "4294967295")]).is_err());
        assert!(from(&[("ARGON2_P", "4"), ("ARGON2_M_KIB", "65536")]).is_ok());
    }

    #[test]
    fn debug_hides_the_smtp_url() {
        let cfg = from(&[
            ("SMTP_URL", "smtps://u:hunter2@mail.example.com:465"),
            ("SMTP_FROM", "Velvet <velvet@example.com>"),
        ])
        .unwrap();
        let shown = format!("{cfg:?}");
        assert!(!shown.contains("hunter2"), "{shown}");
        assert!(shown.contains("smtp_url: Some(\"<redacted>\")"), "{shown}");
        assert!(shown.contains("velvet@example.com"), "{shown}");
        let none = format!("{:?}", from(&[]).unwrap());
        assert!(none.contains("smtp_url: None"), "{none}");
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
