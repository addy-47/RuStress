use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use std::time::Duration;

use crate::core::constants::{
    DEFAULT_DURATION_SECS, DEFAULT_MAX_CONCURRENCY, DEFAULT_METHOD, DEFAULT_NUM_USERS,
    DEFAULT_POOL_IDLE_TIMEOUT_SECS, DEFAULT_POOL_MAX_IDLE_PER_HOST, DEFAULT_TARGET_RPS,
    DEFAULT_TIMEOUT_SECS, MAX_ALLOWED_CONCURRENCY, MAX_ALLOWED_RPS, MAX_ALLOWED_USERS,
    MAX_CPU_SECS_LIMIT, MAX_CPUS_LIMIT, MAX_DURATION_SECS, MAX_IDLE_CONNS_PER_HOST,
    MAX_POOL_IDLE_TIMEOUT_SECS, MAX_RAMP_STAGES, MAX_REQUEST_HEADERS, MAX_REQUEST_TIMEOUT_SECS,
    MAX_RSS_MB_LIMIT, MAX_THINK_TIME_MS, MIN_ALLOWED_CONCURRENCY,
};
use crate::core::error::ConfigError;

/// Load generation mode.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// Open loop — target RPS with time-based scheduling.
    #[default]
    Rps,
    /// Closed loop — fixed number of virtual users looping.
    Users,
}

/// One stage in a multi-stage ramp profile (`--stage <dur>:<target>`).
///
/// The load generator linearly interpolates from the previous stage's target
/// (starting at 0 for the first stage) to `target` over `duration_secs`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stage {
    pub duration_secs: u64,
    pub target: u32,
}

/// Native OS sandbox enforcement mode (ADR-0001).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SandboxMode {
    /// Best-effort native OS isolation (cgroup v2 on Linux, watchdog fallback elsewhere).
    #[default]
    Auto,
    /// Require hard OS isolation; fail fast when unavailable.
    Strict,
    /// Disable the supervisor sandbox; Config bounds and caps remain active.
    Off,
}

/// Load test configuration.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    /// Target URL.
    #[serde(default)]
    pub url: String,

    /// HTTP method (GET, POST, etc.).
    #[serde(default = "default_method")]
    pub method: String,

    /// Request body (plain text or @file.json to read from file).
    pub body: Option<String>,

    /// HTTP headers.
    #[serde(default)]
    pub headers: IndexMap<String, String>,

    /// Target requests per second (open loop mode).
    #[serde(default = "default_target_rps", alias = "arrival_rate")]
    pub target_rps: u32,

    /// Steady state duration in seconds.
    #[serde(default = "default_duration")]
    pub steady_dur_secs: u64,

    /// Ramp-up duration in seconds.
    #[serde(default)]
    pub ramp_up_secs: u64,

    /// Ramp-down duration in seconds.
    #[serde(default)]
    pub ramp_down_secs: u64,

    /// Request timeout in seconds.
    #[serde(default = "default_timeout")]
    pub timeout_secs: u64,

    /// Load generation mode.
    #[serde(default)]
    pub mode: Mode,

    /// Number of virtual users (closed loop mode).
    #[serde(default = "default_num_users", alias = "vus")]
    pub num_users: u32,

    /// Think time between requests in milliseconds (closed loop mode).
    #[serde(default)]
    pub think_time_ms: u64,

    /// Shell command to execute (script mode).
    pub command: Option<String>,

    /// Output file prefix for reports.
    pub out_prefix: Option<String>,

    /// Max concurrent **in-flight** requests. Bounds work, not memory: it is
    /// the number of requests executing at once. **Open-loop (RPS) mode only.**
    ///
    /// Closed-loop (Users) mode is bounded by `num_users` alone, by design --
    /// a virtual user is the unit of concurrency there, and adding a second
    /// independent control would make the mode's throughput unexplainable.
    #[serde(default = "default_max_concurrency")]
    pub max_concurrency: u32,

    /// Max **idle** connections retained per host after a request finishes.
    ///
    /// A *different* bound from `max_concurrency`: that one limits requests
    /// executing, this one limits sockets retained afterwards. Retained sockets
    /// are not free -- each keeps a hyper read buffer sized for the largest
    /// body it has carried -- but measurement shows this is a secondary term.
    /// The dominant one is `max_concurrency`; see its docs for the numbers.
    ///
    /// Raising this reduces handshakes and measures connection reuse more
    /// faithfully; lowering it caps memory. It is a measurement trade-off, not
    /// a free win.
    #[serde(default = "default_pool_max_idle_per_host")]
    pub pool_max_idle_per_host: u32,

    /// How long an unused connection is kept warm, in seconds.
    #[serde(default = "default_pool_idle_timeout")]
    pub pool_idle_timeout_secs: u64,

    /// Opt-in: skip TLS certificate verification (default: verify certificates).
    #[serde(default)]
    pub insecure: bool,

    /// Opt-in: path to a PEM CA certificate bundle for TLS verification.
    #[serde(default)]
    pub cacert: Option<String>,

    /// Opt-in: enable HTTP/2 negotiation/adaptive flow control.
    #[serde(default)]
    pub http2: bool,

    /// Resident-set-size ceiling in MiB (0 = off). Enforced by cgroup v2
    /// `MemoryMax` under the supervisor, or by the in-process RSS watchdog.
    #[serde(default)]
    pub max_rss_mb: u64,

    /// CPU time ceiling in seconds (0 = off). Enforced via `RLIMIT_CPU` on
    /// the supervised worker child.
    #[serde(default)]
    pub max_cpu_secs: u64,

    /// Worker / CPU cap (0 = auto/unpinned). Caps Tokio worker threads and
    /// sets cgroup v2 `CPUQuota` when supervised.
    #[serde(default)]
    pub cpus: u32,

    /// Native OS sandbox mode (`auto`, `strict`, or `off`).
    #[serde(default)]
    pub sandbox: SandboxMode,

    /// Multi-stage ramp profile (`--stage <dur>:<target>`). When non-empty,
    /// overrides `ramp_up_secs` + `steady_dur_secs` + `ramp_down_secs`.
    #[serde(default)]
    pub stages: Vec<Stage>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            url: String::new(),
            method: default_method(),
            body: None,
            headers: IndexMap::new(),
            target_rps: default_target_rps(),
            steady_dur_secs: default_duration(),
            ramp_up_secs: 0,
            ramp_down_secs: 0,
            timeout_secs: default_timeout(),
            mode: Mode::default(),
            num_users: default_num_users(),
            think_time_ms: 0,
            command: None,
            out_prefix: None,
            max_concurrency: default_max_concurrency(),
            pool_max_idle_per_host: default_pool_max_idle_per_host(),
            pool_idle_timeout_secs: default_pool_idle_timeout(),
            insecure: false,
            cacert: None,
            http2: false,
            max_rss_mb: 0,
            max_cpu_secs: 0,
            cpus: 0,
            sandbox: SandboxMode::default(),
            stages: Vec::new(),
        }
    }
}

impl Config {
    /// Total test duration.
    pub fn total_duration(&self) -> Duration {
        if !self.stages.is_empty() {
            let secs = self
                .stages
                .iter()
                .map(|s| s.duration_secs)
                .fold(0u64, u64::saturating_add);
            return Duration::from_secs(secs);
        }
        Duration::from_secs(
            self.ramp_up_secs
                .saturating_add(self.steady_dur_secs)
                .saturating_add(self.ramp_down_secs),
        )
    }

    /// Validate configuration, rejecting values that would deadlock the engine
    /// or exhaust host resources.
    pub fn validate(&self) -> Result<(), ConfigError> {
        let mut errors = Vec::new();

        if self.mode == Mode::Rps && self.target_rps == 0 {
            errors.push("target_rps must be greater than 0 in RPS mode".into());
        }
        if self.target_rps > MAX_ALLOWED_RPS {
            errors.push(format!(
                "target_rps must be at most {MAX_ALLOWED_RPS} (got {})",
                self.target_rps
            ));
        }

        if self.mode == Mode::Users && self.num_users == 0 {
            errors.push("num_users must be greater than 0 in Users mode".into());
        }
        if self.num_users > MAX_ALLOWED_USERS {
            errors.push(format!(
                "num_users must be at most {MAX_ALLOWED_USERS} (got {})",
                self.num_users
            ));
        }

        if self.steady_dur_secs == 0 && self.stages.is_empty() {
            errors.push("steady_dur_secs must be greater than 0".into());
        }
        if !self.stages.is_empty() && self.mode == Mode::Users {
            errors.push("stages are currently supported only in open-loop (RPS) mode".into());
        }
        if self.stages.len() > MAX_RAMP_STAGES {
            errors.push(format!(
                "stages must contain at most {MAX_RAMP_STAGES} entries (got {})",
                self.stages.len()
            ));
        }
        for (i, stage) in self.stages.iter().enumerate() {
            if stage.duration_secs == 0 {
                errors.push(format!(
                    "stage {} duration_secs must be greater than 0",
                    i + 1
                ));
            }
            if stage.duration_secs > MAX_DURATION_SECS {
                errors.push(format!(
                    "stage {} duration_secs must be at most {MAX_DURATION_SECS} (got {})",
                    i + 1,
                    stage.duration_secs
                ));
            }
            let max_target = if self.mode == Mode::Users {
                MAX_ALLOWED_USERS
            } else {
                MAX_ALLOWED_RPS
            };
            if stage.target > max_target {
                errors.push(format!(
                    "stage {} target must be at most {max_target} (got {})",
                    i + 1,
                    stage.target
                ));
            }
        }
        if self.steady_dur_secs > MAX_DURATION_SECS {
            errors.push(format!(
                "steady_dur_secs must be at most {MAX_DURATION_SECS} (got {})",
                self.steady_dur_secs
            ));
        }
        if self.ramp_up_secs > MAX_DURATION_SECS {
            errors.push(format!(
                "ramp_up_secs must be at most {MAX_DURATION_SECS} (got {})",
                self.ramp_up_secs
            ));
        }
        if self.ramp_down_secs > MAX_DURATION_SECS {
            errors.push(format!(
                "ramp_down_secs must be at most {MAX_DURATION_SECS} (got {})",
                self.ramp_down_secs
            ));
        }
        let total_duration_secs = self.total_duration().as_secs();
        if total_duration_secs > MAX_DURATION_SECS {
            if !self.stages.is_empty() {
                errors.push(format!(
                    "total stage duration must be at most {MAX_DURATION_SECS} secs (got {total_duration_secs})"
                ));
            } else {
                errors.push(format!(
                    "total duration (ramp_up_secs + steady_dur_secs + ramp_down_secs) must be at most {MAX_DURATION_SECS} secs (got {total_duration_secs})"
                ));
            }
        }

        // A zero-permit semaphore deadlocks the engine: every request blocks
        // forever and the run never terminates.
        if self.max_concurrency < MIN_ALLOWED_CONCURRENCY {
            errors.push(format!(
                "max_concurrency must be at least {MIN_ALLOWED_CONCURRENCY} (got {})",
                self.max_concurrency
            ));
        }
        if self.max_concurrency > MAX_ALLOWED_CONCURRENCY {
            errors.push(format!(
                "max_concurrency must be at most {MAX_ALLOWED_CONCURRENCY} (got {})",
                self.max_concurrency
            ));
        }

        if self.pool_max_idle_per_host == 0 {
            errors.push("pool_max_idle_per_host must be greater than 0".into());
        }
        if self.pool_max_idle_per_host > MAX_IDLE_CONNS_PER_HOST as u32 {
            errors.push(format!(
                "pool_max_idle_per_host must be at most {MAX_IDLE_CONNS_PER_HOST} (got {})",
                self.pool_max_idle_per_host
            ));
        }
        if self.pool_idle_timeout_secs > MAX_POOL_IDLE_TIMEOUT_SECS {
            errors.push(format!(
                "pool_idle_timeout_secs must be at most {MAX_POOL_IDLE_TIMEOUT_SECS} (got {})",
                self.pool_idle_timeout_secs
            ));
        }

        if self.timeout_secs == 0 {
            errors.push("timeout_secs must be greater than 0".into());
        } else if self.timeout_secs > MAX_REQUEST_TIMEOUT_SECS {
            errors.push(format!(
                "timeout_secs must be at most {MAX_REQUEST_TIMEOUT_SECS} (got {})",
                self.timeout_secs
            ));
        }

        if !is_valid_http_token(&self.method) {
            errors.push(format!(
                "method must be a non-empty valid HTTP token (got {})",
                self.method
            ));
        }

        if self.headers.len() > MAX_REQUEST_HEADERS {
            errors.push(format!(
                "headers must contain at most {MAX_REQUEST_HEADERS} entries (got {})",
                self.headers.len()
            ));
        }

        // Static header syntax is an input error (exit 2 at the CLI), so it
        // is rejected here at construction rather than failing request
        // builds mid-run. Messages are rule-only: neither the header name
        // nor the value is echoed, as either may carry a credential.
        for (name, value) in &self.headers {
            if !is_valid_http_token(name) {
                errors.push("header name must be a valid HTTP token".into());
                continue;
            }
            if !is_valid_header_value(value) {
                errors.push("header value contains invalid control characters".into());
                continue;
            }
            if name.eq_ignore_ascii_case("cookie") && !is_valid_cookie_value(value) {
                errors.push("cookie header value must be name=value pairs".into());
            }
        }

        if self.think_time_ms > MAX_THINK_TIME_MS {
            errors.push(format!(
                "think_time_ms must be at most {MAX_THINK_TIME_MS} (got {})",
                self.think_time_ms
            ));
        }

        if self.max_rss_mb > MAX_RSS_MB_LIMIT {
            errors.push(format!(
                "max_rss_mb must be at most {MAX_RSS_MB_LIMIT} (got {})",
                self.max_rss_mb
            ));
        }
        if self.max_cpu_secs > MAX_CPU_SECS_LIMIT {
            errors.push(format!(
                "max_cpu_secs must be at most {MAX_CPU_SECS_LIMIT} (got {})",
                self.max_cpu_secs
            ));
        }
        if self.cpus > MAX_CPUS_LIMIT {
            errors.push(format!(
                "cpus must be at most {MAX_CPUS_LIMIT} (got {})",
                self.cpus
            ));
        }

        // A blank command is not script mode: `Some("")` must not satisfy
        // the url-or-command requirement or pass validation.
        let has_command = matches!(&self.command, Some(command) if !command.trim().is_empty());
        if let Some(command) = &self.command
            && command.trim().is_empty()
        {
            errors.push("command must not be blank".into());
        }

        // One target source. The engine branches on `command.is_some()` and
        // would silently run the script instead of the CLI's --url, whichever
        // tier supplied the other value (config.toml, RUSTRESS_COMMAND).
        if !self.url.is_empty() && has_command {
            errors
                .push("url and command are mutually exclusive; pass only one target source".into());
        }

        if self.url.is_empty() && !has_command {
            errors.push("either url or command must be specified".into());
        } else if !self.url.is_empty() && !has_http_scheme(&self.url) {
            errors.push(format!(
                "url must be absolute and start with http:// or https:// (got {})",
                redact_url_userinfo(&self.url)
            ));
        } else if !self.url.is_empty() && !has_http_host(&self.url) {
            errors.push(format!(
                "url must have a non-empty host after the scheme (got {})",
                redact_url_userinfo(&self.url)
            ));
        }

        if errors.is_empty() {
            Ok(())
        } else {
            Err(ConfigError::Invalid(errors))
        }
    }
}

/// Whether a URL carries an absolute HTTP scheme.
///
/// Kept dependency-free so `core` stays a leaf module; full parsing is left to
/// the HTTP client at request time.
fn has_http_scheme(url: &str) -> bool {
    let lowered = url.to_ascii_lowercase();
    lowered.starts_with("http://") || lowered.starts_with("https://")
}

/// Whether a URL has a non-empty host after its `http://`/`https://` scheme.
///
/// A bare scheme (`http://` with nothing after it) has no host to request.
/// Only the authority segment is inspected: userinfo is stripped, and the
/// host ends at the first `/`, `?`, or `#`. The authority itself must not
/// carry whitespace, controls, or a backslash. A bracketed (IPv6) host must
/// be terminated, and a present port must be numeric and within `0..=65535`.
fn has_http_host(url: &str) -> bool {
    let lowered = url.to_ascii_lowercase();
    let rest = match lowered
        .strip_prefix("https://")
        .or_else(|| lowered.strip_prefix("http://"))
    {
        Some(rest) => rest,
        None => return false,
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if authority.is_empty()
        || authority
            .chars()
            .any(|c| c == '\\' || c.is_whitespace() || c.is_control())
    {
        return false;
    }
    let host_port = authority.rsplit('@').next().unwrap_or_default();
    if host_port.is_empty() {
        return false;
    }
    if let Some(bracketed) = host_port.strip_prefix('[') {
        // IPv6 literal: a closing bracket terminates the host, and only an
        // optional `:port` may follow it.
        let Some(close) = bracketed.find(']') else {
            return false;
        };
        let (host, after) = bracketed.split_at(close);
        if host.is_empty() {
            return false;
        }
        let after = &after[1..];
        return after.is_empty() || after.strip_prefix(':').is_some_and(is_valid_port);
    }
    if host_port.contains(['[', ']']) {
        return false;
    }
    match host_port.split_once(':') {
        Some((host, port)) => !host.is_empty() && is_valid_port(port),
        None => true,
    }
}

/// Remove `user[:password]@` userinfo from a URL's authority.
///
/// Summary and history exports are ordinary world-readable files, and a URL
/// may embed credentials (`http://user:pass@host/`). The scheme, host, port,
/// path, query, and fragment are preserved; only the userinfo is dropped.
pub fn redact_url_userinfo(url: &str) -> String {
    let Some((scheme, rest)) = url.split_once("://") else {
        return url.to_string();
    };
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (authority, tail) = rest.split_at(end);
    match authority.rsplit_once('@') {
        Some((_userinfo, host)) => format!("{scheme}://{host}{tail}"),
        None => url.to_string(),
    }
}

/// Whether `port` is a numeric port in `0..=65535`.
fn is_valid_port(port: &str) -> bool {
    !port.is_empty()
        && port.bytes().all(|b| b.is_ascii_digit())
        && port.parse::<u32>().is_ok_and(|port| port <= 65535)
}

/// Whether a string is a valid HTTP token (RFC 9110 §5.6.2).
///
/// Checked with `std` only so `core` stays a leaf with no `http`-crate
/// dependency; the `tchar` set below is the same set `http::Method`
/// accepts. Empty strings and strings with separators, whitespace, controls,
/// or non-ASCII bytes are rejected.
fn is_valid_http_token(token: &str) -> bool {
    !token.is_empty()
        && token.bytes().all(|b| {
            b.is_ascii_alphanumeric()
                || matches!(
                    b,
                    b'!' | b'#'
                        | b'$'
                        | b'%'
                        | b'&'
                        | b'\''
                        | b'*'
                        | b'+'
                        | b'-'
                        | b'.'
                        | b'^'
                        | b'_'
                        | b'`'
                        | b'|'
                        | b'~'
                )
        })
}

/// Whether a static header value carries no control characters.
///
/// Mirrors what `http::HeaderValue` accepts: tab and visible ASCII plus
/// obs-text bytes are valid; other controls and DEL are not. Templated
/// values pass this static check on their literal text (directives are
/// visible ASCII); a render that produces controls is rejected when the
/// request is built.
fn is_valid_header_value(value: &str) -> bool {
    value
        .bytes()
        .all(|b| b == b'\t' || (0x20..=0x7e).contains(&b) || b >= 0x80)
}

/// Whether a `Cookie` header value is `name=value` pairs separated by `;`.
/// The CLI `--cookie` parser separately enforces non-empty name and value
/// for the `--cookie` flag shape; this check is the `Cookie` header syntax
/// gate for config/`-H` values and templated segments.
///
/// Templated segments are judged on the static text outside `{{...}}`:
/// a template-only segment (empty static text) defers to request build;
/// any other segment must contain a literal `=` in its static text, so a
/// template cannot smuggle a bareword segment past validation (the old
/// `{{` bypass). Tradeoff: the `=` alone passes, regardless of which side
/// a template fills (`session={{token}}`, `{{k}}={{v}}` pass). A template
/// that renders empty can then yield a malformed pair at request time;
/// rejecting empty static sides instead would also reject the legitimate
/// template-filled patterns, so that check is deliberately not done here.
fn is_valid_cookie_value(value: &str) -> bool {
    let mut pairs = 0;
    for segment in value.split(';') {
        let segment = segment.trim();
        if segment.is_empty() {
            continue;
        }
        let static_text = strip_template_spans(segment);
        if static_text.trim().is_empty() {
            pairs += 1;
            continue;
        }
        if !static_text.contains('=') {
            return false;
        }
        pairs += 1;
    }
    pairs > 0
}

/// The text of `segment` outside every `{{...}}` template span. An
/// unclosed `{{` swallows the rest of the segment as template text; the
/// template compile at request construction rejects it there.
fn strip_template_spans(segment: &str) -> String {
    let mut static_text = String::with_capacity(segment.len());
    let mut rest = segment;
    while let Some(start) = rest.find("{{") {
        static_text.push_str(&rest[..start]);
        let after_open = &rest[start + 2..];
        match after_open.find("}}") {
            Some(end) => rest = &after_open[end + 2..],
            None => {
                rest = "";
                break;
            }
        }
    }
    static_text.push_str(rest);
    static_text
}

fn default_method() -> String {
    DEFAULT_METHOD.to_string()
}

fn default_target_rps() -> u32 {
    DEFAULT_TARGET_RPS
}

fn default_duration() -> u64 {
    DEFAULT_DURATION_SECS
}

fn default_timeout() -> u64 {
    DEFAULT_TIMEOUT_SECS
}

fn default_num_users() -> u32 {
    DEFAULT_NUM_USERS
}

fn default_max_concurrency() -> u32 {
    DEFAULT_MAX_CONCURRENCY
}

fn default_pool_max_idle_per_host() -> u32 {
    DEFAULT_POOL_MAX_IDLE_PER_HOST as u32
}

fn default_pool_idle_timeout() -> u64 {
    DEFAULT_POOL_IDLE_TIMEOUT_SECS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_default_config() {
        let cfg = Config::default();
        assert_eq!(cfg.method, "GET");
        assert_eq!(cfg.target_rps, 100);
        assert_eq!(cfg.steady_dur_secs, 30);
        assert_eq!(cfg.mode, Mode::Rps);
    }

    #[test]
    fn test_total_duration() {
        let cfg = Config {
            ramp_up_secs: 5,
            steady_dur_secs: 30,
            ramp_down_secs: 5,
            ..Default::default()
        };
        assert_eq!(cfg.total_duration(), Duration::from_secs(40));
    }

    #[test]
    fn test_validate_empty_url_and_command() {
        let cfg = Config::default();
        assert!(cfg.validate().is_err());
    }

    #[test]
    fn test_validate_rps_zero() {
        let cfg = Config {
            url: "http://localhost".into(),
            target_rps: 0,
            mode: Mode::Rps,
            ..Default::default()
        };
        assert!(cfg.validate().is_err());
    }

    #[test]
    fn test_validate_users_zero() {
        let cfg = Config {
            command: Some("echo test".into()),
            num_users: 0,
            mode: Mode::Users,
            ..Default::default()
        };
        assert!(cfg.validate().is_err());
    }

    #[test]
    fn test_validate_ok() {
        let cfg = Config {
            url: "http://localhost:8080".into(),
            target_rps: 50,
            steady_dur_secs: 10,
            mode: Mode::Rps,
            ..Default::default()
        };
        assert!(cfg.validate().is_ok());
    }

    #[test]
    fn a_script_run_needs_no_url() {
        let cfg = Config {
            url: String::new(),
            command: Some("echo hello".into()),
            steady_dur_secs: 1,
            ..Default::default()
        };
        assert!(
            cfg.validate().is_ok(),
            "script mode has no target url to validate: {:?}",
            cfg.validate()
        );
    }

    #[test]
    fn a_script_run_still_validates_every_other_bound() {
        let cfg = Config {
            url: String::new(),
            command: Some("echo hello".into()),
            steady_dur_secs: 1,
            max_concurrency: 0,
            ..Default::default()
        };
        let errors = cfg
            .validate()
            .expect_err("a zero-permit semaphore must be rejected")
            .messages()
            .to_vec();
        assert_eq!(
            errors.len(),
            1,
            "expected exactly one violation: {errors:?}"
        );
        assert!(errors[0].contains("max_concurrency"), "{errors:?}");
    }

    #[test]
    fn the_scheme_check_is_case_insensitive() {
        let cfg = Config {
            url: "HTTP://localhost:8080/x".into(),
            steady_dur_secs: 1,
            ..Default::default()
        };
        assert!(
            cfg.validate().is_ok(),
            "a scheme is case-insensitive per RFC 3986: {:?}",
            cfg.validate()
        );
    }

    #[test]
    fn a_non_http_scheme_is_rejected() {
        for url in ["ftp://host/x", "file:///etc/passwd", "//host/x"] {
            let cfg = Config {
                url: url.into(),
                steady_dur_secs: 1,
                ..Default::default()
            };
            assert!(
                cfg.validate().is_err(),
                "{url} is not an absolute HTTP url and must be rejected at construction"
            );
        }
    }

    #[test]
    fn valid_authorities_are_accepted() {
        for url in [
            "http://user@host:8080",
            "http://[::1]:8080",
            "http://[::1]",
            "http://localhost",
            "http://example.com/path?q=1",
            "http://host:0",
            "http://host:65535",
            "https://user@host",
        ] {
            let cfg = Config {
                url: url.into(),
                steady_dur_secs: 1,
                ..Default::default()
            };
            assert!(
                cfg.validate().is_ok(),
                "{url} has a valid host and must be accepted: {:?}",
                cfg.validate()
            );
        }
    }

    #[test]
    fn invalid_authorities_are_rejected() {
        for url in [
            "http://:8080/",
            "http://user@:8080/",
            "http://ho st/",
            "http://[::1",
            r"http://ho\st/",
            "http://ho\tst/",
            "http://ho\u{1}st/",
            "http://host:abc/",
            "http://host:65536/",
            "http://host:/",
            "http://[]/",
            "http://[::1]junk/",
            "http://ho[st/",
        ] {
            let cfg = Config {
                url: url.into(),
                steady_dur_secs: 1,
                ..Default::default()
            };
            assert!(
                cfg.validate().is_err(),
                "{url} has an invalid authority and must be rejected"
            );
        }
    }

    #[test]
    fn every_documented_maximum_is_itself_accepted() {
        let cfg = Config {
            url: "http://localhost:8080".into(),
            target_rps: MAX_ALLOWED_RPS,
            num_users: MAX_ALLOWED_USERS,
            max_concurrency: MAX_ALLOWED_CONCURRENCY,
            steady_dur_secs: 1,
            timeout_secs: 1,
            ..Default::default()
        };
        assert!(
            cfg.validate().is_ok(),
            "a bound that rejects its own maximum is off by one: {:?}",
            cfg.validate()
        );
    }

    #[test]
    fn one_past_each_documented_maximum_is_rejected() {
        let cases: [(&str, Config); 4] = [
            (
                "target_rps",
                Config {
                    url: "http://localhost:8080".into(),
                    target_rps: MAX_ALLOWED_RPS + 1,
                    steady_dur_secs: 1,
                    ..Default::default()
                },
            ),
            (
                "num_users",
                Config {
                    url: "http://localhost:8080".into(),
                    num_users: MAX_ALLOWED_USERS + 1,
                    steady_dur_secs: 1,
                    ..Default::default()
                },
            ),
            (
                "max_concurrency",
                Config {
                    url: "http://localhost:8080".into(),
                    max_concurrency: MAX_ALLOWED_CONCURRENCY + 1,
                    steady_dur_secs: 1,
                    ..Default::default()
                },
            ),
            (
                "timeout_secs",
                Config {
                    url: "http://localhost:8080".into(),
                    timeout_secs: MAX_REQUEST_TIMEOUT_SECS + 1,
                    steady_dur_secs: 1,
                    ..Default::default()
                },
            ),
        ];

        for (field, cfg) in cases {
            let errors = cfg
                .validate()
                .err()
                .unwrap_or_else(|| panic!("{field} one past its maximum must be rejected"))
                .messages()
                .to_vec();
            assert!(
                errors.iter().any(|e| e.contains(field)),
                "the rejection must name {field}: {errors:?}"
            );
        }
    }

    #[test]
    fn the_minimum_concurrency_is_accepted_and_one_below_it_is_not() {
        let at_min = Config {
            url: "http://localhost:8080".into(),
            max_concurrency: MIN_ALLOWED_CONCURRENCY,
            steady_dur_secs: 1,
            ..Default::default()
        };
        assert!(at_min.validate().is_ok());

        let below = Config {
            max_concurrency: MIN_ALLOWED_CONCURRENCY - 1,
            ..at_min
        };
        assert!(below.validate().is_err());
    }

    #[test]
    fn an_unknown_serde_key_is_rejected() {
        let parsed: Result<Config, _> =
            serde_json::from_str(r#"{"url":"http://localhost","targt_rps":10}"#);
        let err = parsed.expect_err("a typo key must fail deserialization");
        assert!(
            err.to_string().contains("unknown field"),
            "the rejection must name the unknown field: {err}"
        );
    }

    #[test]
    fn total_duration_saturates_at_u64_extremes() {
        let cfg = Config {
            ramp_up_secs: u64::MAX,
            steady_dur_secs: u64::MAX,
            ramp_down_secs: u64::MAX,
            ..Default::default()
        };
        assert_eq!(cfg.total_duration(), Duration::from_secs(u64::MAX));
    }

    #[test]
    fn stages_are_rejected_in_users_mode() {
        let cfg = Config {
            url: "http://localhost:8080".into(),
            mode: Mode::Users,
            stages: vec![Stage {
                duration_secs: 10,
                target: 5,
            }],
            ..Default::default()
        };
        let errors = cfg
            .validate()
            .expect_err("stages must be rejected in closed-loop Users mode")
            .messages()
            .to_vec();
        assert!(
            errors.iter().any(|e| e.contains("stages")),
            "expected stages error: {errors:?}"
        );
    }

    #[test]
    fn ticket_05_bounds_reject_past_the_maximum_and_accept_it() {
        let base = Config {
            url: "http://localhost:8080".into(),
            steady_dur_secs: 1,
            ..Default::default()
        };

        let at_max = Config {
            steady_dur_secs: MAX_DURATION_SECS,
            think_time_ms: MAX_THINK_TIME_MS,
            ..base.clone()
        };
        assert!(
            at_max.validate().is_ok(),
            "each maximum itself must validate: {:?}",
            at_max.validate()
        );

        let cases: [(&str, Config); 6] = [
            (
                "steady_dur_secs",
                Config {
                    steady_dur_secs: MAX_DURATION_SECS + 1,
                    ..base.clone()
                },
            ),
            (
                "ramp_up_secs",
                Config {
                    ramp_up_secs: MAX_DURATION_SECS + 1,
                    ..base.clone()
                },
            ),
            (
                "ramp_down_secs",
                Config {
                    ramp_down_secs: MAX_DURATION_SECS + 1,
                    ..base.clone()
                },
            ),
            (
                "think_time_ms",
                Config {
                    think_time_ms: MAX_THINK_TIME_MS + 1,
                    ..base.clone()
                },
            ),
            (
                "method",
                Config {
                    method: "GE T".into(),
                    ..base.clone()
                },
            ),
            (
                "url",
                Config {
                    url: "http://".into(),
                    ..base.clone()
                },
            ),
        ];
        for (field, cfg) in cases {
            let errors = cfg
                .validate()
                .err()
                .unwrap_or_else(|| panic!("{field} past its bound must be rejected"))
                .messages()
                .to_vec();
            assert!(
                errors.iter().any(|e| e.contains(field)),
                "the rejection must name {field}: {errors:?}"
            );
        }

        let total_past_max = Config {
            steady_dur_secs: MAX_DURATION_SECS - 1,
            ramp_down_secs: 2,
            ..base.clone()
        };
        assert!(
            total_past_max
                .validate()
                .err()
                .is_some_and(|e| e.messages().iter().any(|m| m.contains("duration"))),
            "a total past the maximum must be rejected: {:?}",
            total_past_max.validate()
        );

        let mut many_headers = base.clone();
        for i in 0..=MAX_REQUEST_HEADERS {
            many_headers
                .headers
                .insert(format!("X-Extra-{i}"), "v".into());
        }
        assert!(
            many_headers
                .validate()
                .err()
                .is_some_and(|e| e.messages().iter().any(|m| m.contains("header"))),
            "more than {MAX_REQUEST_HEADERS} headers must be rejected"
        );

        let blank_command = Config {
            url: String::new(),
            command: Some("   ".into()),
            ..base
        };
        assert!(
            blank_command
                .validate()
                .err()
                .is_some_and(|e| e.messages().iter().any(|m| m.contains("command"))),
            "a blank command must be rejected: {:?}",
            blank_command.validate()
        );
    }

    #[test]
    fn header_validation_errors_do_not_echo_the_header_name() {
        let marker = "X-Api-Key-SENTINELNAME";
        let base = Config {
            url: "http://localhost:8080".into(),
            steady_dur_secs: 1,
            ..Default::default()
        };

        // Invalid header name (the space is not a token char).
        let mut bad_name = base.clone();
        bad_name.headers.insert(format!("{marker} Bad"), "v".into());
        let messages = bad_name
            .validate()
            .expect_err("an invalid header name must be rejected")
            .messages()
            .join("\n");
        assert!(
            !messages.contains(marker),
            "the header name must not be echoed: {messages}"
        );
        assert!(
            messages.contains("header name must be a valid HTTP token"),
            "the rule must be named: {messages}"
        );

        // Valid header name, invalid header value (control character).
        let mut bad_value = base;
        bad_value
            .headers
            .insert(marker.to_string(), "bad\u{1}value".into());
        let messages = bad_value
            .validate()
            .expect_err("an invalid header value must be rejected")
            .messages()
            .join("\n");
        assert!(
            !messages.contains(marker),
            "the header name must not be echoed: {messages}"
        );
        assert!(
            messages.contains("header value contains invalid control characters"),
            "the rule must be named: {messages}"
        );
    }

    #[test]
    fn cookie_mixed_static_and_template_segments_are_judged_on_static_text() {
        let base = Config {
            url: "http://localhost:8080".into(),
            steady_dur_secs: 1,
            ..Default::default()
        };
        let with_cookie = |value: &str| {
            let mut cfg = base.clone();
            cfg.headers.insert("Cookie".to_string(), value.to_string());
            cfg
        };

        // No `{{` bypass: a non-template-only segment must carry a literal
        // `=` in its static text (outside `{{...}}`). An `=` that exists
        // only inside a template does not count.
        for value in [
            "bareword-{{uuid}}",
            "session{{token}}",
            "session",
            "a=b; bad{{token}}",
            "a{{x='='}}b",
            "",
        ] {
            assert!(
                with_cookie(value).validate().is_err(),
                "cookie {value:?} has no literal `=` in its static text"
            );
        }

        // A literal `=` in the static text passes, regardless of which
        // side a template fills. A template-only segment defers to
        // request build.
        for value in [
            "a=b",
            "session={{token}}",
            "{{k}}={{v}}",
            "a=b{{suffix}}",
            "a{{token}}=b",
            "{{whole_pair}}",
            "a=b; {{whole_pair}}",
            "a=b; c=d",
        ] {
            assert!(
                with_cookie(value).validate().is_ok(),
                "cookie {value:?} must pass static validation: {:?}",
                with_cookie(value).validate()
            );
        }
    }

    #[test]
    fn url_and_command_together_are_rejected_naming_both() {
        let cfg = Config {
            url: "http://localhost:8080".into(),
            command: Some("echo hi".into()),
            steady_dur_secs: 1,
            ..Default::default()
        };
        let messages = cfg
            .validate()
            .expect_err("two target sources must be rejected")
            .messages()
            .join("\n");
        assert!(
            messages.contains("url") && messages.contains("command"),
            "the rejection must name both target sources: {messages}"
        );
    }

    #[test]
    fn a_blank_command_is_not_a_second_target() {
        let cfg = Config {
            url: "http://localhost:8080".into(),
            command: Some("   ".into()),
            steady_dur_secs: 1,
            ..Default::default()
        };
        let messages = cfg
            .validate()
            .expect_err("a blank command is still rejected")
            .messages()
            .join("\n");
        assert!(
            !messages.contains("mutually exclusive"),
            "blank command is a blank-command error, not a target conflict: {messages}"
        );
    }

    #[test]
    fn url_validation_errors_never_echo_userinfo() {
        let cfg = Config {
            url: "ftp://user:secret@example.com/x".into(),
            ..Default::default()
        };
        let err = cfg.validate().unwrap_err().to_string();
        assert!(!err.contains("secret"), "userinfo leaked: {err}");
        assert!(err.contains("example.com"), "host should stay: {err}");
    }

    #[test]
    fn exported_urls_drop_userinfo_but_keep_the_rest() {
        assert_eq!(
            redact_url_userinfo("http://user:pass@host:8080/x?q=1#frag"),
            "http://host:8080/x?q=1#frag"
        );
        assert_eq!(redact_url_userinfo("https://token@host"), "https://host");
        assert_eq!(
            redact_url_userinfo("http://host/path@not-authority"),
            "http://host/path@not-authority"
        );
        assert_eq!(redact_url_userinfo("not a url"), "not a url");
    }
}
