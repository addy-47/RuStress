use clap::{Parser, Subcommand};
use rustress::core::config::{Config, Mode, SandboxMode, Stage};
use rustress::core::config_file::config_path_from;
use rustress::core::constants::VERSION;
use rustress::core::duration::{parse_duration_ms, parse_duration_secs};
use rustress::core::threshold::Threshold;

/// Typed parser-layer errors. The parser never exits the process; `main`
/// prints the message on stderr and exits 2.
#[derive(Debug, thiserror::Error)]
pub enum CliError {
    #[error("{0}")]
    Config(String),
    // Carries the rejection reason only, never the raw `-H` argument:
    // header values are credentials and must not reach stderr.
    #[error("invalid -H header: {0}")]
    InvalidHeader(String),
    // Carries the rejection reason only, never the raw `--cookie` argument.
    #[error("invalid --cookie: {0}")]
    InvalidCookie(String),
    #[error("conflicting flags: {0}")]
    Conflict(String),
    #[error("invalid {flag}: {message}")]
    InvalidDuration { flag: &'static str, message: String },
    #[error("{0}")]
    InvalidThreshold(String),
    #[error("invalid environment variable {var}: {message}")]
    InvalidEnv { var: &'static str, message: String },
    #[error("{0}")]
    InvalidSandbox(String),
}

/// True when ANSI colour may be emitted: the destination is a terminal and
/// `NO_COLOR` is not set.
pub fn ansi_allowed(is_terminal: bool) -> bool {
    // Per no-color.org, NO_COLOR set to an empty string means unset.
    is_terminal && std::env::var_os("NO_COLOR").is_none_or(|value| value.is_empty())
}

/// Remove ANSI escape sequences from `text`.
pub fn strip_ansi(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch != '\x1b' {
            out.push(ch);
            continue;
        }
        match chars.peek() {
            Some('[') => {
                chars.next();
                for next in chars.by_ref() {
                    if ('\u{40}'..='\u{7e}').contains(&next) {
                        break;
                    }
                }
            }
            Some(_) => {
                chars.next();
            }
            None => {}
        }
    }
    out
}

const HELP_QUICKSTART: &str = concat!(
    "\n",
    "🚀 Quick Start:\n",
    "  rustress --url http://localhost:8080 --arrival-rate 100 --duration 30s  # Open-loop RPS mode\n",
    "  rustress --url http://localhost:8080 --vus 50 --duration 30s            # Closed-loop VUs mode\n",
    "\n",
    "💡 Examples:\n",
    "  rustress                                        # Launch interactive TUI\n",
    "  rustress -u http://localhost:8080               # TUI with pre-filled URL\n",
    "  rustress -u http://localhost:8080 -r 1000 -d 1m # Headless: 1000 RPS for 1m\n",
    "  rustress dummy --port 9090                      # Start test server on port 9090\n",
    "  rustress report -i results.csv                  # Show summary from CSV\n",
);

/// The `--help` banner: the themed banner from `tui::banner` (the single
/// source) plus the plain quick-start text. Cached because clap renders
/// help once per process; the theme is read from the environment on first
/// use, so `NO_COLOR` yields a plain banner and `RUSTRESS_THEME` recolours
/// it. Non-TTY stripping still happens in `main::parse_cli`.
fn help_banner() -> &'static str {
    static CACHE: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    CACHE.get_or_init(|| {
        format!(
            "{}{HELP_QUICKSTART}",
            rustress::tui::banner_from_theme(&rustress::tui::Theme::default())
        )
    })
}

#[derive(Parser, Debug)]
#[command(name = "rustress")]
#[command(version = VERSION)]
#[command(about = None)]
#[command(before_help = help_banner())]
pub struct Cli {
    /// Target URL
    #[arg(short, long)]
    pub url: Option<String>,

    /// Shell command to execute instead of HTTP requests (script mode)
    #[arg(long = "command")]
    pub script_command: Option<String>,

    /// HTTP method
    #[arg(short, long)]
    pub method: Option<String>,

    /// Request body or @file.json
    #[arg(short, long)]
    pub body: Option<String>,

    /// Target arrival rate in requests per second (open loop, canonical)
    ///
    /// Default 100; maximum 1000000. Must be greater than 0 in RPS mode.
    #[arg(long = "arrival-rate")]
    pub arrival_rate: Option<u32>,

    /// [deprecated: use --arrival-rate] Target RPS (open loop)
    ///
    /// Default 100; maximum 1000000. Must be greater than 0 in RPS mode.
    #[arg(short = 'r', long = "rate")]
    pub rate: Option<u32>,

    /// Number of virtual users (closed loop, canonical)
    ///
    /// Default 10; maximum 100000. Must be greater than 0 in Users mode.
    #[arg(long = "vus")]
    pub vus: Option<u32>,

    /// [deprecated: use --vus] Number of virtual users (closed loop)
    ///
    /// Default 10; maximum 100000. Must be greater than 0 in Users mode.
    #[arg(short = 'n', long = "users")]
    pub users: Option<u32>,

    /// Think time between iterations (closed loop; Go duration or bare ms)
    ///
    /// Default 0; maximum 300000ms (5m).
    #[arg(long = "think-time")]
    pub think_time: Option<String>,

    /// Test steady-state duration (Go duration e.g. 30s, 2m, 1h30m, or bare seconds)
    ///
    /// Default 30s; maximum 604800s (7d).
    #[arg(short, long)]
    pub duration: Option<String>,

    /// Ramp-up duration (Go duration or bare seconds)
    ///
    /// Default 0; maximum 604800s (7d).
    #[arg(long)]
    pub ramp_up: Option<String>,

    /// Ramp-down duration (Go duration or bare seconds)
    ///
    /// Default 0; maximum 604800s (7d).
    #[arg(long)]
    pub ramp_down: Option<String>,

    /// Multi-stage ramp step (`<duration>:<target>`), repeatable
    ///
    /// Example: `--stage 10s:50 --stage 30s:250 --stage 10s:0`.
    /// Conflicts with `--duration`, `--ramp-up`, and `--ramp-down` (exit 2).
    #[arg(long = "stage", action = clap::ArgAction::Append)]
    pub stages: Vec<String>,

    /// Request timeout (Go duration or bare seconds)
    ///
    /// Default 30s; maximum 300s (5m). A longer timeout holds in-flight permits
    /// (and their per-request buffers) resident for longer, and delays the
    /// drain barrier on shutdown.
    #[arg(long)]
    pub timeout: Option<String>,

    /// HTTP header (Key: Value), repeatable
    #[arg(short = 'H', long, action = clap::ArgAction::Append)]
    pub header: Vec<String>,

    /// Cookie header value (`name=value; name2=value2`), repeatable
    #[arg(long)]
    pub cookie: Vec<String>,

    /// Pass/fail threshold gate (`<metric><op><value>`), repeatable
    ///
    /// Example: `--threshold p95<500ms --threshold errors<1% --threshold dropped=0`.
    /// Evaluated against the authoritative post-drain snapshot. Breach exits 1;
    /// malformed expression exits 2 before workers spawn.
    #[arg(long = "threshold", action = clap::ArgAction::Append)]
    pub threshold: Vec<String>,

    /// Suppress the banner, progress bar and configuration preamble
    ///
    /// The final summary and the measurement-validity warning are still printed.
    #[arg(short, long, visible_alias = "no-progress")]
    pub quiet: bool,

    /// Emit the final summary as a single JSON document on stdout
    ///
    /// Banner and progress remain stderr/TTY-only. Combine with `--quiet` to
    /// emit only the JSON document.
    #[arg(long)]
    pub json: bool,

    /// Output file prefix for reports
    #[arg(long)]
    pub out: Option<String>,

    /// Max concurrent in-flight requests (open-loop/RPS mode only)
    ///
    /// Default 128; maximum 100000. This is the dominant peak-memory term on
    /// large responses: each in-flight request may retain its read buffer
    /// (~750 KB measured on 8 MB bodies), so 1000 in-flight requests can reach
    /// ~750 MB. Raise it deliberately.
    #[arg(long)]
    pub max_concurrency: Option<u32>,

    /// Max idle connections retained per host.
    ///
    /// Default 64; maximum 2000. Retained idle sockets are a secondary memory
    /// term behind `--max-concurrency`: each retained socket may keep its read
    /// buffer, so a high value retains more sockets and buffers for reuse.
    /// Higher values measure connection reuse more faithfully by avoiding
    /// handshakes.
    #[arg(long)]
    pub pool_max_idle_per_host: Option<u32>,

    /// Idle connection keep-alive timeout (Go duration or bare seconds)
    ///
    /// Default 15s; maximum 300s. A longer value keeps idle sockets (and their
    /// read buffers) resident longer after a burst; this is secondary to
    /// `--max-concurrency`.
    #[arg(long)]
    pub pool_idle_timeout: Option<String>,

    /// Skip TLS certificate verification (opt-in; default verifies certificates)
    #[arg(long)]
    pub insecure: bool,

    /// Path to a PEM CA certificate bundle for TLS verification
    #[arg(long)]
    pub cacert: Option<String>,

    /// Enable HTTP/2 negotiation and adaptive flow control
    #[arg(long)]
    pub http2: bool,

    /// Resident-memory ceiling in MiB (0 = off; maximum 1048576)
    ///
    /// Enforced via cgroup v2 `MemoryMax` under the Linux supervisor, or by
    /// the in-process RSS watchdog fallback. Never uses RLIMIT_AS/RLIMIT_RSS.
    #[arg(long)]
    pub max_rss_mb: Option<u64>,

    /// CPU-time ceiling in seconds (0 = off; maximum 604800)
    ///
    /// Enforced via `RLIMIT_CPU` on the supervised worker child.
    #[arg(long)]
    pub max_cpu_secs: Option<u64>,

    /// Tokio worker thread / CPU quota cap (0 = auto/unpinned; maximum 4096)
    #[arg(long)]
    pub cpus: Option<u32>,

    /// Native OS sandbox mode: `auto` (default), `strict`, or `off`
    #[arg(long)]
    pub sandbox: Option<String>,

    /// Config file path (TOML)
    #[arg(long)]
    pub config: Option<String>,

    /// Subcommands
    #[command(subcommand)]
    pub command: Option<Commands>,
}

#[derive(Subcommand, Debug)]
pub enum Commands {
    /// Start built-in test HTTP server
    Dummy {
        /// Port to listen on
        #[arg(short, long, default_value_t = 8080)]
        port: u16,
        /// Address to bind. Defaults to loopback; a non-loopback address
        /// exposes the dummy on that interface.
        #[arg(long, default_value = "127.0.0.1")]
        bind: std::net::IpAddr,
    },
    /// Export report from existing CSV/JSON data
    Report {
        /// Input file path
        #[arg(short, long)]
        input: String,
    },
}

impl Cli {
    /// Load config with precedence `CLI > env > file > defaults`.
    pub fn build_config(&self) -> Result<Config, CliError> {
        self.build_config_with_env(|key| std::env::var(key).ok())
    }

    /// Pure config builder taking an environment lookup closure for unit tests.
    pub fn build_config_with_env<F>(&self, env: F) -> Result<Config, CliError>
    where
        F: Fn(&str) -> Option<String>,
    {
        // Reject canonical+alias and open+closed conflicts explicitly (never last-one-wins).
        if self.url.is_some() && self.script_command.is_some() {
            return Err(CliError::Conflict(
                "cannot pass both --url and --command: choose one target source".to_string(),
            ));
        }
        if self.vus.is_some() && self.users.is_some() {
            return Err(CliError::Conflict(
                "cannot pass both --vus and deprecated alias --users".to_string(),
            ));
        }
        if self.arrival_rate.is_some() && self.rate.is_some() {
            return Err(CliError::Conflict(
                "cannot pass both --arrival-rate and deprecated alias --rate".to_string(),
            ));
        }
        let has_open = self.arrival_rate.is_some() || self.rate.is_some();
        let has_closed = self.vus.is_some() || self.users.is_some();
        if has_open && has_closed {
            return Err(CliError::Conflict(
                "cannot mix open-loop (--arrival-rate/--rate) and closed-loop (--vus/--users) flags"
                    .to_string(),
            ));
        }
        if !self.stages.is_empty() && has_closed {
            return Err(CliError::Conflict(
                "cannot combine --stage with closed-loop flags (--vus/--users); --stage is currently open-loop (RPS) only".to_string(),
            ));
        }
        if !self.stages.is_empty()
            && (self.duration.is_some() || self.ramp_up.is_some() || self.ramp_down.is_some())
        {
            return Err(CliError::Conflict(
                "cannot combine --stage with --duration, --ramp-up, or --ramp-down".to_string(),
            ));
        }

        // Tier 1 & 2: defaults -> unified user config -> explicit --config.
        // Sources merge per top-level key (explicit wins), then environment
        // overrides both, and CLI flags override everything.
        let (mut cfg, load_config_source) = merged_config_from_sources(
            self.config.as_deref(),
            env("RUSTRESS_TUI_CONFIG_DIR").as_deref(),
            env("XDG_CONFIG_HOME").as_deref(),
            env("HOME").as_deref(),
        )?;

        // Tier 3: environment variables (`RUSTRESS_*`).
        apply_env_overrides(&mut cfg, &env)?;

        // Tier 4: CLI flags override env and file config.
        if let Some(ref url) = self.url {
            cfg.url = url.clone();
        }
        if let Some(ref method) = self.method {
            cfg.method = method.clone();
        }
        if let Some(ref body) = self.body {
            cfg.body = Some(body.clone());
        }
        if let Some(ref out) = self.out {
            cfg.out_prefix = Some(out.clone());
        }
        if let Some(ref command) = self.script_command {
            cfg.command = Some(command.clone());
        }
        if let Some(rate) = self.arrival_rate.or(self.rate) {
            cfg.target_rps = rate;
            cfg.mode = Mode::Rps;
        }
        if let Some(users) = self.vus.or(self.users) {
            cfg.num_users = users;
            cfg.mode = Mode::Users;
        }
        if let Some(ref think_time) = self.think_time {
            cfg.think_time_ms = parse_cli_duration_ms("--think-time", think_time)?;
        }
        if let Some(ref dur) = self.duration {
            cfg.steady_dur_secs = parse_cli_duration_secs("--duration", dur)?;
        }
        if let Some(ref ramp) = self.ramp_up {
            cfg.ramp_up_secs = parse_cli_duration_secs("--ramp-up", ramp)?;
        }
        if let Some(ref ramp) = self.ramp_down {
            cfg.ramp_down_secs = parse_cli_duration_secs("--ramp-down", ramp)?;
        }
        if !self.stages.is_empty() {
            cfg.stages = self
                .stages
                .iter()
                .map(|raw| parse_cli_stage(raw))
                .collect::<Result<Vec<_>, _>>()?;
        }
        if let Some(ref timeout) = self.timeout {
            cfg.timeout_secs = parse_cli_duration_secs("--timeout", timeout)?;
        }
        if let Some(mc) = self.max_concurrency {
            cfg.max_concurrency = mc;
        }
        if let Some(p) = self.pool_max_idle_per_host {
            cfg.pool_max_idle_per_host = p;
        }
        if let Some(ref t) = self.pool_idle_timeout {
            cfg.pool_idle_timeout_secs = parse_cli_duration_secs("--pool-idle-timeout", t)?;
        }
        if self.insecure {
            cfg.insecure = true;
        }
        if let Some(ref cacert) = self.cacert {
            cfg.cacert = Some(cacert.clone());
        }
        if self.http2 {
            cfg.http2 = true;
        }
        if let Some(rss) = self.max_rss_mb {
            cfg.max_rss_mb = rss;
        }
        if let Some(cpu) = self.max_cpu_secs {
            cfg.max_cpu_secs = cpu;
        }
        if let Some(cpus) = self.cpus {
            cfg.cpus = cpus;
        }
        if let Some(ref sandbox) = self.sandbox {
            cfg.sandbox = parse_sandbox_mode(sandbox).map_err(CliError::InvalidSandbox)?;
        }

        // Parse headers. A header without ':' is a hard error, never a
        // silently dropped header.
        for h in &self.header {
            let Some((key, value)) = h.split_once(':') else {
                return Err(CliError::InvalidHeader(
                    "expected 'Key: Value' (missing ':')".to_string(),
                ));
            };
            if key.trim().is_empty() {
                return Err(CliError::InvalidHeader("empty header name".to_string()));
            }
            cfg.headers
                .insert(key.trim().to_string(), value.trim().to_string());
        }

        // `--cookie` is a raw Cookie header value: one or more `name=value`
        // pairs separated by ';'. It is applied after -H so it wins, and it
        // replaces every case variant of a Cookie key already in the config.
        if !self.cookie.is_empty() {
            let mut pairs = Vec::new();
            for raw in &self.cookie {
                let mut parsed = parse_cookie_header(raw)?;
                pairs.append(&mut parsed);
            }
            cfg.headers
                .retain(|name, _| !name.eq_ignore_ascii_case("cookie"));
            cfg.headers.insert("Cookie".to_string(), pairs.join("; "));
        }

        // A config file that carries load keys but neither target would
        // otherwise parse (url has a serde default) and silently drop the
        // operator into the TUI with those values pre-filled. The target
        // check runs after CLI flags so `--config partial.toml --url ...`
        // still works.
        if let Some(path) = load_config_source.as_deref() {
            let has_target = !cfg.url.is_empty()
                || cfg
                    .command
                    .as_deref()
                    .is_some_and(|command| !command.trim().is_empty());
            if !has_target {
                return Err(CliError::Config(format!(
                    "config file '{path}' supplies load options but neither url nor command; add one or remove the load keys"
                )));
            }
        }

        Ok(cfg)
    }

    /// Parse all repeatable `--threshold` expressions before workers spawn.
    pub fn parse_thresholds(&self) -> Result<Vec<Threshold>, CliError> {
        self.threshold
            .iter()
            .map(|raw| Threshold::parse(raw).map_err(CliError::InvalidThreshold))
            .collect()
    }
}

fn parse_cli_stage(raw: &str) -> Result<Stage, CliError> {
    let Some((dur_raw, target_raw)) = raw.split_once(':') else {
        return Err(CliError::InvalidDuration {
            flag: "--stage",
            message: format!("'{raw}' missing ':' (expected <duration>:<target>, e.g. 10s:50)"),
        });
    };
    let duration_secs = parse_cli_duration_secs("--stage", dur_raw.trim())?;
    let target = target_raw
        .trim()
        .parse::<u32>()
        .map_err(|e| CliError::InvalidDuration {
            flag: "--stage",
            message: format!("invalid target rate in '{raw}': {e}"),
        })?;
    Ok(Stage {
        duration_secs,
        target,
    })
}

fn parse_cli_duration_secs(flag: &'static str, raw: &str) -> Result<u64, CliError> {
    let dur =
        parse_duration_secs(raw).map_err(|message| CliError::InvalidDuration { flag, message })?;
    if dur.subsec_nanos() != 0 {
        return Err(CliError::InvalidDuration {
            flag,
            message: format!(
                "'{raw}' has a sub-second remainder; expected whole seconds (e.g. 1s, 30s, 2m, 1h30m)"
            ),
        });
    }
    Ok(dur.as_secs())
}

fn parse_cli_duration_ms(flag: &'static str, raw: &str) -> Result<u64, CliError> {
    let dur =
        parse_duration_ms(raw).map_err(|message| CliError::InvalidDuration { flag, message })?;
    let ms = u64::try_from(dur.as_millis()).map_err(|_| CliError::InvalidDuration {
        flag,
        message: format!("duration '{raw}' overflows milliseconds"),
    })?;
    Ok(ms)
}

fn parse_sandbox_mode(raw: &str) -> Result<SandboxMode, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "auto" => Ok(SandboxMode::Auto),
        "strict" => Ok(SandboxMode::Strict),
        "off" => Ok(SandboxMode::Off),
        other => Err(format!(
            "invalid --sandbox value '{other}' (expected auto, strict, or off)"
        )),
    }
}

fn parse_env_bool(var: &'static str, raw: &str) -> Result<bool, CliError> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" => Ok(true),
        "0" | "false" | "no" => Ok(false),
        other => Err(CliError::InvalidEnv {
            var,
            message: format!("invalid boolean '{other}' (expected true/false/1/0)"),
        }),
    }
}

fn parse_env_secs(var: &'static str, raw: &str) -> Result<u64, CliError> {
    let dur = parse_duration_secs(raw).map_err(|message| CliError::InvalidEnv { var, message })?;
    if dur.subsec_nanos() != 0 {
        return Err(CliError::InvalidEnv {
            var,
            message: format!("'{raw}' must be a whole number of seconds"),
        });
    }
    Ok(dur.as_secs())
}

fn parse_env_ms(var: &'static str, raw: &str) -> Result<u64, CliError> {
    let dur = parse_duration_ms(raw).map_err(|message| CliError::InvalidEnv { var, message })?;
    u64::try_from(dur.as_millis()).map_err(|_| CliError::InvalidEnv {
        var,
        message: format!("'{raw}' overflows milliseconds"),
    })
}

fn apply_env_overrides<F>(cfg: &mut Config, env: &F) -> Result<(), CliError>
where
    F: Fn(&str) -> Option<String>,
{
    let non_empty = |k: &str| env(k).filter(|v| !v.is_empty());

    if let Some(v) = non_empty("RUSTRESS_URL") {
        cfg.url = v;
    }
    if let Some(v) = non_empty("RUSTRESS_COMMAND") {
        cfg.command = Some(v);
    }
    if let Some(v) = non_empty("RUSTRESS_METHOD") {
        cfg.method = v;
    }
    if let Some(v) = non_empty("RUSTRESS_BODY") {
        cfg.body = Some(v);
    }
    if let Some(v) = non_empty("RUSTRESS_OUT") {
        cfg.out_prefix = Some(v);
    }
    let env_arrival_rate = non_empty("RUSTRESS_ARRIVAL_RATE");
    let env_rate = non_empty("RUSTRESS_RATE");
    let env_vus = non_empty("RUSTRESS_VUS");
    let env_users = non_empty("RUSTRESS_USERS");

    if env_arrival_rate.is_some() && env_rate.is_some() {
        return Err(CliError::Conflict(
            "cannot set both RUSTRESS_ARRIVAL_RATE and deprecated alias RUSTRESS_RATE".to_string(),
        ));
    }
    if env_vus.is_some() && env_users.is_some() {
        return Err(CliError::Conflict(
            "cannot set both RUSTRESS_VUS and deprecated alias RUSTRESS_USERS".to_string(),
        ));
    }
    let env_has_open = env_arrival_rate.is_some() || env_rate.is_some();
    let env_has_closed = env_vus.is_some() || env_users.is_some();
    if env_has_open && env_has_closed {
        return Err(CliError::Conflict(
            "cannot mix open-loop (RUSTRESS_ARRIVAL_RATE/RUSTRESS_RATE) and closed-loop (RUSTRESS_VUS/RUSTRESS_USERS) environment variables".to_string(),
        ));
    }

    if let Some((var, v)) = env_arrival_rate
        .map(|v| ("RUSTRESS_ARRIVAL_RATE", v))
        .or_else(|| env_rate.map(|v| ("RUSTRESS_RATE", v)))
    {
        cfg.target_rps = v.parse::<u32>().map_err(|e| CliError::InvalidEnv {
            var,
            message: e.to_string(),
        })?;
        cfg.mode = Mode::Rps;
    }
    if let Some((var, v)) = env_vus
        .map(|v| ("RUSTRESS_VUS", v))
        .or_else(|| env_users.map(|v| ("RUSTRESS_USERS", v)))
    {
        cfg.num_users = v.parse::<u32>().map_err(|e| CliError::InvalidEnv {
            var,
            message: e.to_string(),
        })?;
        cfg.mode = Mode::Users;
    }
    if let Some(v) = non_empty("RUSTRESS_THINK_TIME") {
        cfg.think_time_ms = parse_env_ms("RUSTRESS_THINK_TIME", &v)?;
    }
    if let Some(v) = non_empty("RUSTRESS_DURATION") {
        cfg.steady_dur_secs = parse_env_secs("RUSTRESS_DURATION", &v)?;
    }
    if let Some(v) = non_empty("RUSTRESS_RAMP_UP") {
        cfg.ramp_up_secs = parse_env_secs("RUSTRESS_RAMP_UP", &v)?;
    }
    if let Some(v) = non_empty("RUSTRESS_RAMP_DOWN") {
        cfg.ramp_down_secs = parse_env_secs("RUSTRESS_RAMP_DOWN", &v)?;
    }
    if let Some(v) = non_empty("RUSTRESS_TIMEOUT") {
        cfg.timeout_secs = parse_env_secs("RUSTRESS_TIMEOUT", &v)?;
    }
    if let Some(v) = non_empty("RUSTRESS_MAX_CONCURRENCY") {
        cfg.max_concurrency = v.parse::<u32>().map_err(|e| CliError::InvalidEnv {
            var: "RUSTRESS_MAX_CONCURRENCY",
            message: e.to_string(),
        })?;
    }
    if let Some(v) = non_empty("RUSTRESS_POOL_MAX_IDLE_PER_HOST") {
        cfg.pool_max_idle_per_host = v.parse::<u32>().map_err(|e| CliError::InvalidEnv {
            var: "RUSTRESS_POOL_MAX_IDLE_PER_HOST",
            message: e.to_string(),
        })?;
    }
    if let Some(v) = non_empty("RUSTRESS_POOL_IDLE_TIMEOUT") {
        cfg.pool_idle_timeout_secs = parse_env_secs("RUSTRESS_POOL_IDLE_TIMEOUT", &v)?;
    }
    if let Some(v) = non_empty("RUSTRESS_INSECURE") {
        cfg.insecure = parse_env_bool("RUSTRESS_INSECURE", &v)?;
    }
    if let Some(v) = non_empty("RUSTRESS_CACERT") {
        cfg.cacert = Some(v);
    }
    if let Some(v) = non_empty("RUSTRESS_HTTP2") {
        cfg.http2 = parse_env_bool("RUSTRESS_HTTP2", &v)?;
    }
    if let Some(v) = non_empty("RUSTRESS_MAX_RSS_MB") {
        cfg.max_rss_mb = v.parse::<u64>().map_err(|e| CliError::InvalidEnv {
            var: "RUSTRESS_MAX_RSS_MB",
            message: e.to_string(),
        })?;
    }
    if let Some(v) = non_empty("RUSTRESS_MAX_CPU_SECS") {
        cfg.max_cpu_secs = v.parse::<u64>().map_err(|e| CliError::InvalidEnv {
            var: "RUSTRESS_MAX_CPU_SECS",
            message: e.to_string(),
        })?;
    }
    if let Some(v) = non_empty("RUSTRESS_CPUS") {
        cfg.cpus = v.parse::<u32>().map_err(|e| CliError::InvalidEnv {
            var: "RUSTRESS_CPUS",
            message: e.to_string(),
        })?;
    }
    if let Some(v) = non_empty("RUSTRESS_SANDBOX") {
        cfg.sandbox = parse_sandbox_mode(&v).map_err(|message| CliError::InvalidEnv {
            var: "RUSTRESS_SANDBOX",
            message,
        })?;
    }

    Ok(())
}

/// Parse one `--cookie` argument into validated `name=value` pairs.
///
/// `split_once('=')` is deliberate: a base64 value such as `abc==` keeps its
/// padding. Invalid pairs are errors, never silently skipped.
fn parse_cookie_header(raw: &str) -> Result<Vec<String>, CliError> {
    let mut pairs = Vec::new();
    for segment in raw.split(';') {
        let segment = segment.trim();
        if segment.is_empty() {
            continue;
        }
        let Some((name, value)) = segment.split_once('=') else {
            return Err(CliError::InvalidCookie("expected name=value".to_string()));
        };
        let (name, value) = (name.trim(), value.trim());
        if name.is_empty() || value.is_empty() {
            return Err(CliError::InvalidCookie(
                "a pair needs a name and a value".to_string(),
            ));
        }
        if name.contains('\r')
            || name.contains('\n')
            || value.contains('\r')
            || value.contains('\n')
        {
            return Err(CliError::InvalidCookie(
                "control characters are not allowed".to_string(),
            ));
        }
        pairs.push(format!("{name}={value}"));
    }
    if pairs.is_empty() {
        return Err(CliError::InvalidCookie("no name=value pairs".to_string()));
    }
    Ok(pairs)
}

/// Load and layer the config sources: user `config.toml`, then an explicit
/// `--config` file, each merged per top-level key with the later source
/// winning. Missing optional user file = no layer; missing explicit file is
/// a hard error, never a silent fallback to defaults.
///
/// The boolean reports whether any file supplied load options (the `[tui]`
/// table alone does not count), so the caller can reject a target-less load
/// config instead of opening the TUI.
fn merged_config_from_sources(
    explicit: Option<&str>,
    config_dir_override: Option<&str>,
    xdg_config: Option<&str>,
    home: Option<&str>,
) -> Result<(Config, Option<String>), CliError> {
    let mut merged = toml::Table::new();
    let mut last_source: Option<String> = None;
    if let Some(path) =
        config_path_from(config_dir_override, xdg_config, home).filter(|path| path.exists())
        && let Some(table) = read_config_table(&path, false)?
    {
        last_source = Some(path.display().to_string());
        merged.extend(table);
    }
    if let Some(path) = explicit
        && let Some(table) = read_config_table(std::path::Path::new(path), true)?
    {
        last_source = Some(path.to_string());
        merged.extend(table);
    }
    if merged.is_empty() {
        return Ok((Config::default(), None));
    }
    let cfg: Config = toml::Value::Table(merged)
        .try_into()
        .map_err(|e: toml::de::Error| match &last_source {
            Some(path) => CliError::Config(format!("failed to parse config file '{path}': {e}")),
            None => CliError::Config(format!("failed to assemble config file layers: {e}")),
        })?;
    Ok((cfg, last_source))
}

/// Read one TOML config file into a table, stripping the `[tui]` section.
///
/// `required` distinguishes an explicitly named file (missing/unreadable is an
/// error) from the auto-discovered user file (absent means "no layer").
fn read_config_table(
    path: &std::path::Path,
    required: bool,
) -> Result<Option<toml::Table>, CliError> {
    let path = path.display().to_string();
    let contents = match std::fs::read_to_string(&path) {
        Ok(contents) => contents,
        Err(e) if !required && e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => {
            return Err(CliError::Config(format!(
                "failed to read config file '{path}': {e}"
            )));
        }
    };
    let mut table: toml::Table = toml::from_str(&contents)
        .map_err(|e| CliError::Config(format!("failed to parse config file '{path}': {e}")))?;
    if table.get("tui").is_some_and(|value| !value.is_table()) {
        return Err(CliError::Config(format!(
            "failed to parse config file '{path}': 'tui' must be a TOML table"
        )));
    }
    table.remove("tui");
    Ok(Some(table))
}

#[cfg(test)]
mod tests {
    use super::{parse_cookie_header, strip_ansi};

    #[test]
    fn ansi_sequences_are_stripped() {
        assert_eq!(strip_ansi("\x1b[1mhi\x1b[0m"), "hi");
    }

    #[test]
    fn a_cookie_value_may_hold_several_pairs() {
        let pairs = parse_cookie_header("sid=abc; theme=dark").expect("valid cookie");
        assert_eq!(pairs, vec!["sid=abc", "theme=dark"]);
    }

    #[test]
    fn base64_padding_is_not_split_away() {
        let pairs = parse_cookie_header("token=abc==").expect("valid cookie");
        assert_eq!(pairs, vec!["token=abc=="]);
    }

    #[test]
    fn a_pair_without_an_equals_sign_is_rejected() {
        assert!(parse_cookie_header("session").is_err());
    }

    #[test]
    fn empty_names_and_values_are_rejected() {
        assert!(parse_cookie_header("=value").is_err());
        assert!(parse_cookie_header("name=").is_err());
        assert!(parse_cookie_header("").is_err());
    }

    #[test]
    fn control_characters_are_rejected_before_reach_reqwest() {
        assert!(parse_cookie_header("name=va\rlue").is_err());
        assert!(parse_cookie_header("na\nme=value").is_err());
    }

    #[test]
    fn canonical_and_alias_conflicts_name_both_flags() {
        use clap::Parser;
        let cli = super::Cli::try_parse_from(["rustress", "--vus", "10", "--users", "20"]).unwrap();
        let err = cli.build_config_with_env(|_| None).unwrap_err().to_string();
        assert!(err.contains("--vus") && err.contains("--users"), "{err}");

        let cli = super::Cli::try_parse_from(["rustress", "--arrival-rate", "10", "--rate", "20"])
            .unwrap();
        let err = cli.build_config_with_env(|_| None).unwrap_err().to_string();
        assert!(
            err.contains("--arrival-rate") && err.contains("--rate"),
            "{err}"
        );

        let cli =
            super::Cli::try_parse_from(["rustress", "--arrival-rate", "10", "--vus", "5"]).unwrap();
        let err = cli.build_config_with_env(|_| None).unwrap_err().to_string();
        assert!(
            err.contains("--arrival-rate") && err.contains("--vus"),
            "{err}"
        );
    }

    #[test]
    fn duration_flags_accept_go_style_and_bare_numbers() {
        use clap::Parser;
        let cli = super::Cli::try_parse_from([
            "rustress",
            "--url",
            "http://127.0.0.1:8080",
            "--duration",
            "1m30s",
            "--timeout",
            "45",
            "--think-time",
            "250ms",
        ])
        .unwrap();
        let cfg = cli.build_config_with_env(|_| None).unwrap();
        assert_eq!(cfg.steady_dur_secs, 90);
        assert_eq!(cfg.timeout_secs, 45);
        assert_eq!(cfg.think_time_ms, 250);

        let bad = super::Cli::try_parse_from([
            "rustress",
            "--url",
            "http://127.0.0.1:8080",
            "--duration",
            "50x",
        ])
        .unwrap();
        let err = bad.build_config_with_env(|_| None).unwrap_err().to_string();
        assert!(err.contains("--duration"), "{err}");

        let subsec = super::Cli::try_parse_from([
            "rustress",
            "--url",
            "http://127.0.0.1:8080",
            "--duration",
            "500ms",
        ])
        .unwrap();
        let err = subsec
            .build_config_with_env(|_| None)
            .unwrap_err()
            .to_string();
        assert!(err.contains("--duration"), "{err}");
    }

    #[test]
    fn env_tier_sits_between_file_and_cli() {
        use clap::Parser;
        let dir = tempfile::tempdir().expect("tempdir");
        let cfg_path = dir.path().join("load.toml");
        std::fs::write(
            &cfg_path,
            r#"
url = "http://file.local"
method = "POST"
target_rps = 15
steady_dur_secs = 60
max_concurrency = 32
"#,
        )
        .expect("write config file");

        let cli = super::Cli::try_parse_from([
            "rustress",
            "--config",
            cfg_path.to_str().expect("utf8 path"),
            "--url",
            "http://cli.local",
            "--duration",
            "10s",
        ])
        .unwrap();
        let cfg = cli
            .build_config_with_env(|k| match k {
                "RUSTRESS_URL" => Some("http://env.local".to_string()),
                "RUSTRESS_ARRIVAL_RATE" => Some("42".to_string()),
                "RUSTRESS_DURATION" => Some("2m".to_string()),
                "RUSTRESS_INSECURE" => Some("true".to_string()),
                "RUSTRESS_MAX_RSS_MB" => Some("256".to_string()),
                _ => None,
            })
            .unwrap();
        // CLI overrides env and file
        assert_eq!(cfg.url, "http://cli.local");
        assert_eq!(cfg.steady_dur_secs, 10);
        // env overrides file and defaults
        assert_eq!(cfg.target_rps, 42);
        assert!(cfg.insecure);
        assert_eq!(cfg.max_rss_mb, 256);
        // file overrides defaults when env and CLI are unset
        assert_eq!(cfg.method, "POST");
        assert_eq!(cfg.max_concurrency, 32);
    }

    #[test]
    fn env_alias_preserves_var_name_and_rejects_conflicts() {
        use clap::Parser;
        let cli = super::Cli::try_parse_from(["rustress"]).unwrap();

        let err = cli
            .build_config_with_env(|k| match k {
                "RUSTRESS_RATE" => Some("not-a-number".to_string()),
                _ => None,
            })
            .unwrap_err()
            .to_string();
        assert!(err.contains("RUSTRESS_RATE"), "{err}");

        let err = cli
            .build_config_with_env(|k| match k {
                "RUSTRESS_ARRIVAL_RATE" => Some("10".to_string()),
                "RUSTRESS_RATE" => Some("20".to_string()),
                _ => None,
            })
            .unwrap_err()
            .to_string();
        assert!(
            err.contains("RUSTRESS_ARRIVAL_RATE") && err.contains("RUSTRESS_RATE"),
            "{err}"
        );

        let err = cli
            .build_config_with_env(|k| match k {
                "RUSTRESS_RATE" => Some("10".to_string()),
                "RUSTRESS_VUS" => Some("5".to_string()),
                _ => None,
            })
            .unwrap_err()
            .to_string();
        assert!(
            err.contains("RUSTRESS_RATE") && err.contains("RUSTRESS_VUS"),
            "{err}"
        );
    }

    #[test]
    fn stage_flag_parses_and_conflicts_with_single_stage_flags() {
        use clap::Parser;
        let cli = super::Cli::try_parse_from([
            "rustress",
            "--url",
            "http://127.0.0.1:8080",
            "--stage",
            "10s:50",
            "--stage",
            "1m:200",
        ])
        .unwrap();
        let cfg = cli.build_config_with_env(|_| None).unwrap();
        assert_eq!(cfg.stages.len(), 2);
        assert_eq!(cfg.stages[0].duration_secs, 10);
        assert_eq!(cfg.stages[0].target, 50);
        assert_eq!(cfg.stages[1].duration_secs, 60);
        assert_eq!(cfg.stages[1].target, 200);

        let conflict = super::Cli::try_parse_from([
            "rustress",
            "--url",
            "http://127.0.0.1:8080",
            "--stage",
            "10s:50",
            "--duration",
            "30s",
        ])
        .unwrap();
        let err = conflict
            .build_config_with_env(|_| None)
            .unwrap_err()
            .to_string();
        assert!(
            err.contains("--stage") && err.contains("--duration"),
            "{err}"
        );
    }

    #[test]
    fn a_load_config_without_a_target_is_an_error_not_a_tui_launch() {
        use clap::Parser;
        let dir = tempfile::tempdir().expect("tempdir");
        let config_dir = dir.path().join("rustress");
        std::fs::create_dir_all(&config_dir).expect("config dir");
        std::fs::write(config_dir.join("config.toml"), "target_rps = 5\n")
            .expect("write user config");
        let xdg = dir.path().to_str().expect("utf8").to_string();

        let cli = super::Cli::try_parse_from(["rustress"]).unwrap();
        let err = cli
            .build_config_with_env(|key| match key {
                "XDG_CONFIG_HOME" => Some(xdg.clone()),
                _ => None,
            })
            .unwrap_err()
            .to_string();
        assert!(err.contains("url") && err.contains("command"), "{err}");

        // A CLI target rescues the same partial file.
        let cli =
            super::Cli::try_parse_from(["rustress", "--url", "http://127.0.0.1:1/x"]).unwrap();
        let cfg = cli
            .build_config_with_env(|key| match key {
                "XDG_CONFIG_HOME" => Some(xdg.clone()),
                _ => None,
            })
            .expect("--url supplies the missing target");
        assert_eq!(cfg.target_rps, 5, "the file still contributes its keys");
    }
}
