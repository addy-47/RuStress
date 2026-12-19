//! Native OS sandbox supervisor (ADR-0001).
//!
//! When a resource ceiling (`--max-rss-mb`, `--max-cpu-secs`, `--cpus`) or
//! `--sandbox=strict` is requested, the binary re-execs itself as a worker
//! child under `systemd-run --user --scope` on Linux (with `MemoryMax`,
//! `CPUQuota`, and optional `ulimit -t` for `RLIMIT_CPU`).
//!
//! `RLIMIT_RSS` (unenforced on Linux since 2.6.24) and `RLIMIT_AS` (caps
//! virtual arenas, not RSS) are **strictly banned** and never used here.

use std::process::Command;

use rustress::core::config::{Config, SandboxMode};
use rustress::runner::controller::ShutdownSignals;

/// Internal environment sentinel marking a re-exec'd worker child process.
pub const WORKER_ENV: &str = "RUSTRESS_SANDBOX_WORKER";

/// Supervisor decision returned by [`select_sandbox_plan`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SandboxPlan {
    /// Run directly in the current process (no supervisor re-exec).
    Direct,
    /// Re-exec worker under `systemd-run --user --scope`.
    SystemdScope,
    /// Hard OS isolation unavailable; `--sandbox=auto` falls back to the
    /// in-process RSS watchdog + Tokio worker cap with a stderr warning.
    FallbackWatchdog(String),
    /// Hard OS isolation unavailable; `--sandbox=strict` fails fast (exit 2).
    Unavailable(String),
}

/// True when the current process is already the supervised worker child.
pub fn is_sandbox_worker() -> bool {
    std::env::var_os(WORKER_ENV).is_some_and(|v| v == "1")
}

/// Pure sandbox selection logic (unit-tested independently of host OS).
pub fn select_sandbox_plan(
    mode: SandboxMode,
    max_rss_mb: u64,
    max_cpu_secs: u64,
    cpus: u32,
    systemd_available: bool,
    unavailable_reason: &str,
) -> SandboxPlan {
    let has_ceiling = max_rss_mb > 0 || max_cpu_secs > 0 || cpus > 0;
    match mode {
        SandboxMode::Off => SandboxPlan::Direct,
        SandboxMode::Auto => {
            if !has_ceiling {
                SandboxPlan::Direct
            } else if systemd_available {
                SandboxPlan::SystemdScope
            } else {
                SandboxPlan::FallbackWatchdog(unavailable_reason.to_string())
            }
        }
        SandboxMode::Strict => {
            if systemd_available {
                SandboxPlan::SystemdScope
            } else {
                SandboxPlan::Unavailable(unavailable_reason.to_string())
            }
        }
    }
}

/// Build arguments for `systemd-run --user --scope ...` wrapping `exe` and
/// its original CLI arguments.
///
/// Uses `MemoryMax=<N>M` and `CPUQuota=<cpus*100>%` (cgroup v2), and wraps with
/// `sh -c "ulimit -t <secs> && exec \"$@\""` for kernel `RLIMIT_CPU` when
/// `max_cpu_secs > 0` (zero `unsafe`, no `RLIMIT_AS`/`RLIMIT_RSS`).
pub fn build_systemd_scope_args(
    exe: &str,
    raw_args: &[String],
    max_rss_mb: u64,
    max_cpu_secs: u64,
    cpus: u32,
) -> Vec<String> {
    let mut args = vec![
        "--user".to_string(),
        "--scope".to_string(),
        "--quiet".to_string(),
    ];
    if max_rss_mb > 0 {
        args.push("-p".to_string());
        args.push(format!("MemoryMax={max_rss_mb}M"));
    }
    if cpus > 0 {
        let quota = u64::from(cpus).saturating_mul(100);
        args.push("-p".to_string());
        args.push(format!("CPUQuota={quota}%"));
    }
    args.push("--".to_string());
    if max_cpu_secs > 0 {
        args.push("sh".to_string());
        args.push("-c".to_string());
        args.push(format!("ulimit -t {max_cpu_secs} && exec \"$@\""));
        args.push("rustress-sandbox".to_string());
    }
    args.push(exe.to_string());
    args.extend(raw_args.iter().cloned());
    args
}

/// Probe whether `systemd-run --user --scope` is usable on this host.
pub fn probe_systemd_user_scope() -> (bool, String) {
    #[cfg(target_os = "linux")]
    {
        match Command::new("systemd-run")
            .args(["--user", "--scope", "--quiet", "--", "true"])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::piped())
            .output()
        {
            Ok(out) if out.status.success() => (true, String::new()),
            Ok(out) => {
                let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
                let reason = if err.is_empty() {
                    "systemd-run --user --scope is not available in this session".to_string()
                } else {
                    format!("systemd-run --user --scope failed: {err}")
                };
                (false, reason)
            }
            Err(e) => (false, format!("systemd-run is not available: {e}")),
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        (
            false,
            "cgroup v2 user scopes require Linux systemd-run".to_string(),
        )
    }
}

/// Evaluate the sandbox plan for `cfg`. If supervision is needed, runs the
/// child worker under `systemd-run --user --scope` and returns `Some(exit_code)`
/// for the supervisor to exit with. Returns `None` to continue executing in the
/// current process.
pub fn maybe_supervise(cfg: &Config) -> Option<i32> {
    if is_sandbox_worker() {
        return None;
    }

    let has_ceiling = cfg.max_rss_mb > 0 || cfg.max_cpu_secs > 0 || cfg.cpus > 0;
    let should_probe =
        cfg.sandbox == SandboxMode::Strict || (cfg.sandbox == SandboxMode::Auto && has_ceiling);
    let (systemd_ok, reason) = if should_probe {
        probe_systemd_user_scope()
    } else {
        (false, String::new())
    };

    match select_sandbox_plan(
        cfg.sandbox,
        cfg.max_rss_mb,
        cfg.max_cpu_secs,
        cfg.cpus,
        systemd_ok,
        &reason,
    ) {
        SandboxPlan::Direct => None,
        SandboxPlan::FallbackWatchdog(why) => {
            eprintln!(
                "warning: hard OS sandbox unavailable ({why}); \
                 falling back to in-process RSS watchdog + Tokio worker cap"
            );
            None
        }
        SandboxPlan::Unavailable(why) => {
            eprintln!(
                "error: --sandbox=strict requires hard OS isolation, which is unavailable ({why}).\n\
                 Use --sandbox=auto for watchdog fallback or --sandbox=off to disable."
            );
            Some(2)
        }
        SandboxPlan::SystemdScope => {
            let exit_code = run_supervised_child(cfg);
            Some(exit_code)
        }
    }
}

fn run_supervised_child(cfg: &Config) -> i32 {
    let exe = match std::env::current_exe() {
        Ok(p) => p.to_string_lossy().into_owned(),
        Err(e) => {
            eprintln!("error: failed to resolve current executable for sandbox: {e}");
            return 1;
        }
    };
    let raw_args: Vec<String> = std::env::args().skip(1).collect();
    let scope_args =
        build_systemd_scope_args(&exe, &raw_args, cfg.max_rss_mb, cfg.max_cpu_secs, cfg.cpus);

    let rt = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("error: failed to start supervisor runtime: {e}");
            return 1;
        }
    };

    rt.block_on(async move {
        // Register signals BEFORE spawning the worker so a signal arriving
        // immediately after spawn is captured and forwarded cleanly.
        let mut signals = ShutdownSignals::new();

        let mut child = match tokio::process::Command::new("systemd-run")
            .args(&scope_args)
            .env(WORKER_ENV, "1")
            .stdin(std::process::Stdio::inherit())
            .stdout(std::process::Stdio::inherit())
            .stderr(std::process::Stdio::inherit())
            .kill_on_drop(true)
            .spawn()
        {
            Ok(c) => c,
            Err(e) => {
                eprintln!("error: failed to launch systemd-run sandbox scope: {e}");
                return 1;
            }
        };

        let mut sent_term = false;
        let status = loop {
            tokio::select! {
                res = child.wait() => {
                    break res;
                }
                _ = signals.wait() => {
                    if !sent_term {
                        forward_signal(child.id(), "-TERM");
                        sent_term = true;
                    } else {
                        forward_signal(child.id(), "-KILL");
                    }
                }
            }
        };

        match status {
            Ok(st) => map_child_exit(st, cfg),
            Err(e) => {
                eprintln!("error: failed waiting for sandboxed worker: {e}");
                1
            }
        }
    })
}

fn forward_signal(pid: Option<u32>, signal: &str) {
    #[cfg(unix)]
    if let Some(pid) = pid
        && let Err(e) = Command::new("kill")
            .args([signal, &pid.to_string()])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
    {
        tracing::warn!(
            pid,
            signal,
            "failed to forward signal to sandboxed worker: {e}"
        );
    }
    #[cfg(not(unix))]
    {
        let _unused = (pid, signal);
    }
}

fn map_child_exit(status: std::process::ExitStatus, cfg: &Config) -> i32 {
    if let Some(code) = status.code() {
        return code;
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(sig) = status.signal() {
            match sig {
                9 if cfg.max_rss_mb > 0 => {
                    eprintln!(
                        "resource ceiling reached: worker killed (SIGKILL) at --max-rss-mb {}; \
                         lower --max-concurrency/--arrival-rate or raise --max-rss-mb",
                        cfg.max_rss_mb
                    );
                    return 1;
                }
                24 if cfg.max_cpu_secs > 0 => {
                    eprintln!(
                        "resource ceiling reached: worker exceeded --max-cpu-secs {}s (SIGXCPU); \
                         lower --duration/--arrival-rate or raise --max-cpu-secs",
                        cfg.max_cpu_secs
                    );
                    return 1;
                }
                _ => {
                    eprintln!("sandboxed worker terminated by signal {sig}");
                    return 1;
                }
            }
        }
    }
    #[cfg(not(unix))]
    {
        let _unused = cfg;
    }
    1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sandbox_plan_selection_matrix() {
        // Off always runs directly.
        assert_eq!(
            select_sandbox_plan(SandboxMode::Off, 512, 60, 2, true, ""),
            SandboxPlan::Direct
        );
        // Auto with no ceiling runs directly even if systemd is absent.
        assert_eq!(
            select_sandbox_plan(SandboxMode::Auto, 0, 0, 0, false, "no systemd"),
            SandboxPlan::Direct
        );
        // Auto with ceiling uses systemd when available, else watchdog fallback.
        assert_eq!(
            select_sandbox_plan(SandboxMode::Auto, 512, 0, 0, true, ""),
            SandboxPlan::SystemdScope
        );
        assert_eq!(
            select_sandbox_plan(SandboxMode::Auto, 512, 0, 0, false, "no cgroup"),
            SandboxPlan::FallbackWatchdog("no cgroup".into())
        );
        // Strict always requires systemd.
        assert_eq!(
            select_sandbox_plan(SandboxMode::Strict, 0, 0, 0, true, ""),
            SandboxPlan::SystemdScope
        );
        assert_eq!(
            select_sandbox_plan(SandboxMode::Strict, 0, 0, 0, false, "no systemd"),
            SandboxPlan::Unavailable("no systemd".into())
        );
    }

    #[test]
    fn systemd_scope_args_encode_memory_cpu_and_rlimit_cpu() {
        let args = build_systemd_scope_args(
            "/usr/bin/rustress",
            &["--url".into(), "http://127.0.0.1:8080".into()],
            512,
            120,
            2,
        );
        assert!(args.contains(&"--user".to_string()));
        assert!(args.contains(&"--scope".to_string()));
        assert!(args.contains(&"MemoryMax=512M".to_string()));
        assert!(args.contains(&"CPUQuota=200%".to_string()));
        assert!(args.iter().any(|a| a.contains("ulimit -t 120")));
        assert!(args.ends_with(&[
            "/usr/bin/rustress".to_string(),
            "--url".to_string(),
            "http://127.0.0.1:8080".to_string()
        ]));
    }
}
