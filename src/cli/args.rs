use clap::{Parser, Subcommand};
use rustress::core::config::{Config, Mode};
use rustress::core::constants::VERSION;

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

const HELP_BANNER: &str = concat!(
    "\x1b[38;2;196;248;245m██████╗ ██╗   ██╗███████╗████████╗██████╗ ███████╗███████╗\x1b[0m\n",
    "\x1b[38;2;173;226;224m██╔══██╗██║   ██║██╔════╝╚══██╔══╝██╔══██╗██╔════╝██╔════╝\x1b[0m\n",
    "\x1b[38;2;150;204;203m██████╔╝██║   ██║███████╗   ██║   ██████╔╝█████╗  ███████╗\x1b[0m\n",
    "\x1b[38;2;127;182;182m██╔══██╗██║   ██║╚════██║   ██║   ██╔══██╗██╔══╝  ╚════██║\x1b[0m\n",
    "\x1b[38;2;104;160;161m██║  ██║╚██████╔╝███████║   ██║   ██║  ██║███████╗███████║\x1b[0m\n",
    "\x1b[38;2;79;137;139m╚═╝  ╚═╝ ╚═════╝ ╚══════╝   ╚═╝   ╚═╝  ╚═╝╚══════╝╚══════╝\x1b[0m\n",
    "\x1b[38;2;196;248;245m            v",
    env!("CARGO_PKG_VERSION"),
    " | High-Performance Load Testing Engine\x1b[0m\n",
    "\n",
    "🚀 Quick Start:\n",
    "  rustress --url http://localhost:8080 --rate 100 --duration 30    # RPS mode\n",
    "  rustress --url http://localhost:8080 --users 50 --duration 30   # Users mode\n",
    "\n",
    "💡 Examples:\n",
    "  rustress                              # Launch interactive TUI\n",
    "  rustress -u http://localhost:8080     # TUI with pre-filled URL\n",
    "  rustress -u http://localhost:8080 -r 1000 -d 60  # Headless: 1000 RPS for 60s\n",
    "  rustress dummy --port 9090            # Start test server on port 9090\n",
    "  rustress report -i results.csv        # Show summary from CSV\n",
);

#[derive(Parser, Debug)]
#[command(name = "rustress")]
#[command(version = VERSION)]
#[command(about = None)]
#[command(before_help = HELP_BANNER)]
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

    /// Target RPS (open loop)
    ///
    /// Default 100; maximum 1000000. Must be greater than 0 in RPS mode.
    #[arg(short, long, conflicts_with = "users")]
    pub rate: Option<u32>,

    /// Number of virtual users (closed loop)
    ///
    /// Default 10; maximum 100000. Must be greater than 0 in Users mode.
    #[arg(short = 'n', long)]
    pub users: Option<u32>,

    /// Think time between iterations in milliseconds (closed loop)
    ///
    /// Default 0; maximum 300000.
    #[arg(long = "think-time")]
    pub think_time: Option<u64>,

    /// Test duration in seconds
    ///
    /// Default 30; maximum 604800.
    #[arg(short, long)]
    pub duration: Option<u64>,

    /// Ramp-up duration in seconds
    ///
    /// Default 0; maximum 604800.
    #[arg(long)]
    pub ramp_up: Option<u64>,

    /// Ramp-down duration in seconds
    ///
    /// Default 0; maximum 604800.
    #[arg(long)]
    pub ramp_down: Option<u64>,

    /// Request timeout in seconds
    ///
    /// Default 30; maximum 300. A longer timeout holds in-flight permits
    /// (and their per-request buffers) resident for longer, and delays the
    /// drain barrier on shutdown.
    #[arg(long)]
    pub timeout: Option<u64>,

    /// HTTP header (Key: Value), repeatable
    #[arg(short = 'H', long, action = clap::ArgAction::Append)]
    pub header: Vec<String>,

    /// Cookie header value (`name=value; name2=value2`), repeatable
    #[arg(long)]
    pub cookie: Vec<String>,

    /// Suppress the banner, progress bar and configuration preamble
    ///
    /// The final summary and the measurement-validity warning are still printed.
    #[arg(short, long, visible_alias = "no-progress")]
    pub quiet: bool,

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

    /// Seconds an unused connection is kept warm
    ///
    /// Default 15; maximum 300. A longer value keeps idle sockets (and their
    /// read buffers) resident longer after a burst; this is secondary to
    /// `--max-concurrency`.
    #[arg(long)]
    pub pool_idle_timeout: Option<u64>,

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
    /// Load config from file if specified, then override with CLI flags.
    pub fn build_config(&self) -> Result<Config, CliError> {
        // Start with defaults or load from file
        let mut cfg = match self.config {
            Some(ref path) => load_config_file(path)?,
            None => Config::default(),
        };

        // CLI flags override file config
        if let Some(ref url) = self.url {
            cfg.url = url.clone();
        }

        // Only override what the user actually passed. Assigning these
        // unconditionally erased the config file's body and output prefix, so
        // `--config load.toml` silently sent bodyless requests and exported
        // nothing while reporting a clean run.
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
        if let Some(rate) = self.rate {
            cfg.target_rps = rate;
            cfg.mode = Mode::Rps;
        }
        if let Some(users) = self.users {
            cfg.num_users = users;
            cfg.mode = Mode::Users;
        }
        if let Some(think_time) = self.think_time {
            cfg.think_time_ms = think_time;
        }
        if let Some(dur) = self.duration {
            cfg.steady_dur_secs = dur;
        }
        if let Some(ramp) = self.ramp_up {
            cfg.ramp_up_secs = ramp;
        }
        if let Some(ramp) = self.ramp_down {
            cfg.ramp_down_secs = ramp;
        }
        if let Some(timeout) = self.timeout {
            cfg.timeout_secs = timeout;
        }
        if let Some(mc) = self.max_concurrency {
            cfg.max_concurrency = mc;
        }
        if let Some(p) = self.pool_max_idle_per_host {
            cfg.pool_max_idle_per_host = p;
        }
        if let Some(t) = self.pool_idle_timeout {
            cfg.pool_idle_timeout_secs = t;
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

        Ok(cfg)
    }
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

/// Load a Config from a TOML file the user named explicitly.
///
/// A missing or malformed file is an error, not a warning. Falling back to
/// defaults produces an empty `url`, which silently routes the run into the
/// interactive TUI instead of reporting the typo.
fn load_config_file(path: &str) -> Result<Config, CliError> {
    let contents = std::fs::read_to_string(path)
        .map_err(|e| CliError::Config(format!("failed to read config file '{path}': {e}")))?;
    toml::from_str::<Config>(&contents)
        .map_err(|e| CliError::Config(format!("failed to parse config file '{path}': {e}")))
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
}
