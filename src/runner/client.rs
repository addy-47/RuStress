use std::time::Duration;

use reqwest::Client;

use crate::core::config::Config;
use crate::core::constants::{DEFAULT_TIMEOUT_SECS, MAX_IDLE_CONNS_PER_HOST};
use crate::core::error::RunnerError;

/// Build the HTTP client used for load generation.
///
/// # Connection pool sizing
///
/// `pool_max_idle_per_host` and `max_concurrency` bound **different things**
/// and are deliberately not derived from one another any more:
///
/// * `max_concurrency` — requests *executing* right now. Work, not memory.
/// * `pool_max_idle_per_host` — sockets *retained after* finishing. Memory.
///
/// They were previously conflated, so the idle pool inherited the in-flight
/// ceiling. That is wasteful, but measurement shows it is *not* what sets the
/// memory ceiling: holding this at 1000 and cutting the idle pool from 1000 to
/// 64 changed peak RSS by 0.6%. The term that actually dominates is
/// `max_concurrency`, because every in-flight request holds a hyper read buffer
/// sized to its body and reqwest exposes no knob to shrink it. See
/// `DEFAULT_MAX_CONCURRENCY` for that measurement.
///
/// Both are kept configurable because they pull in opposite directions for the
/// *measurement*, not just for memory. A larger idle pool means fewer TCP and
/// TLS handshakes, so a run measures steady-state throughput. A smaller one
/// means handshakes appear in the latency figures.
///
/// # TLS
///
/// Certificate verification is **enabled by default**. Callers may opt out
/// explicitly with `--insecure` / `cfg.insecure = true` for self-signed or
/// expired staging targets, or supply a custom CA bundle with `--cacert` /
/// `cfg.cacert`. HTTP/2 negotiation and adaptive flow control are enabled
/// when `--http2` / `cfg.http2 = true`.
pub fn build_client(cfg: &Config) -> Result<Client, RunnerError> {
    let timeout = if cfg.timeout_secs > 0 {
        Duration::from_secs(cfg.timeout_secs)
    } else {
        Duration::from_secs(DEFAULT_TIMEOUT_SECS)
    };

    let idle_per_host = cfg.pool_max_idle_per_host.max(1) as usize;
    let idle_timeout = Duration::from_secs(cfg.pool_idle_timeout_secs);

    let mut builder = Client::builder()
        .pool_max_idle_per_host(idle_per_host.min(MAX_IDLE_CONNS_PER_HOST))
        .pool_idle_timeout(Some(idle_timeout))
        .tcp_keepalive(Duration::from_secs(60))
        .timeout(timeout)
        .connect_timeout(timeout.min(Duration::from_secs(10)))
        .gzip(true)
        .brotli(true)
        .zstd(true);

    if cfg.insecure {
        builder = builder.danger_accept_invalid_certs(true);
    }

    if let Some(ref cacert_path) = cfg.cacert {
        let pem = std::fs::read(cacert_path).map_err(|e| {
            RunnerError::ClientBuild(format!("failed to read --cacert '{cacert_path}': {e}"))
        })?;
        let certs = reqwest::Certificate::from_pem_bundle(&pem).map_err(|e| {
            RunnerError::ClientBuild(format!("failed to parse --cacert '{cacert_path}': {e}"))
        })?;
        if certs.is_empty() {
            return Err(RunnerError::ClientBuild(format!(
                "no certificates found in --cacert '{cacert_path}'"
            )));
        }
        for cert in certs {
            builder = builder.add_root_certificate(cert);
        }
    }

    if cfg.http2 {
        builder = builder.http2_adaptive_window(true);
    }

    builder
        .build()
        .map_err(|e| RunnerError::ClientBuild(e.to_string()))
}
