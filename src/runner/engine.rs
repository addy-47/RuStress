use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::core::config::{Config, Mode};
use crate::core::constants::{DRAIN_GRACE_SECS, STATS_UPDATE_INTERVAL_MS};
use crate::core::error::RunnerError;
use crate::runner::client::build_client;
use crate::runner::executor::{execute_http, execute_script};
use crate::runner::ramp::current_users;
use crate::runner::request::PreparedRequest;
use crate::runner::stats::{InflightGuard, RunStats, TaskPanicGuard};
use crate::templates::{CompiledTemplate, TemplateContext, TemplateEngine};

/// Shared context for static open-loop requests: a stable non-empty
/// thread name for reports, initialized once and lent by reference —
/// no per-request clone, hence no per-request allocation. Templated
/// requests keep their per-request UUID context.
static OPEN_LOOP_CTX: OnceLock<TemplateContext> = OnceLock::new();

/// The main load generation engine.
///
/// Owns scheduling only. Request execution lives in [`crate::runner::executor`]
/// and the reusable request plan in [`PreparedRequest`].
pub struct LoadEngine {
    /// Shared so a request task clones an `Arc`, not the headers and auth
    /// tokens inside a `Config`.
    pub(crate) cfg: Arc<Config>,
    pub(crate) client: reqwest::Client,
    /// Shared plan: spawn paths clone this `Arc` (one refcount), never the
    /// request's strings, headers, or body.
    pub(crate) prepared: Arc<PreparedRequest>,
    /// The script command compiled once at construction (`Some` only when
    /// the command contains a directive); rendered per request on
    /// `template_engine`, never recompiled.
    pub(crate) script_template: Option<CompiledTemplate>,
    pub(crate) template_engine: Arc<TemplateEngine>,
    pub(crate) stats: Arc<RunStats>,
    pub(crate) permits: Arc<tokio::sync::Semaphore>,
}

impl LoadEngine {
    /// Create a new load engine bound to a stats channel.
    ///
    /// Per-request retention is enabled exactly when `cfg.out_prefix` is set
    /// (an export was requested); headless runs without `--out` and TUI runs
    /// pay no ring lock or clone per request.
    pub fn new(
        cfg: Config,
        updates: tokio::sync::mpsc::Sender<crate::core::snapshot::StatsSnapshot>,
    ) -> Result<Self, RunnerError> {
        let retain_results = cfg.out_prefix.is_some();
        Self::build(cfg, updates, retain_results)
    }

    /// Create a new load engine with explicit per-request retention.
    ///
    /// For library embedders that need retained samples without setting an
    /// export prefix on the config. Retention is the OR of this flag and
    /// `cfg.out_prefix.is_some()`: an export prefix always retains, even
    /// when this flag is `false`.
    pub fn new_with_retention(
        cfg: Config,
        updates: tokio::sync::mpsc::Sender<crate::core::snapshot::StatsSnapshot>,
        retain_results: bool,
    ) -> Result<Self, RunnerError> {
        Self::build(cfg, updates, retain_results)
    }

    fn build(
        cfg: Config,
        updates: tokio::sync::mpsc::Sender<crate::core::snapshot::StatsSnapshot>,
        retain_results: bool,
    ) -> Result<Self, RunnerError> {
        // Validation lives here, not in the CLI, so that a library embedder
        // cannot bypass it. Without this call every bound in `Config` is inert
        // and an out-of-range `num_users` reaches `run_users` unbounded.
        cfg.validate()?;
        // Retention precedence: an export prefix always retains per-request
        // results, whatever the explicit flag says.
        let retain_results = retain_results || cfg.out_prefix.is_some();
        let client = build_client(&cfg)?;
        let permits = Arc::new(tokio::sync::Semaphore::new(cfg.max_concurrency as usize));
        // One engine: two would duplicate function registration and keep two
        // independent compiled and file-cache maps for the same templates.
        let template_engine = Arc::new(TemplateEngine::new());
        // Compile the script command once, here: a bad script template
        // fails construction (startup), never the first request. Literal
        // file paths in the command preload through the same seam as the
        // HTTP parts (which do not share this compile site), so a missing
        // literal file fails construction here too.
        let script_template = match cfg.command.as_deref() {
            Some(command) if command.contains("{{") => {
                let compiled = template_engine
                    .compile(command)
                    .map_err(|source| RunnerError::ScriptTemplate { source })?;
                template_engine
                    .preload_literal_files(&compiled)
                    .map_err(|source| RunnerError::ScriptTemplate { source })?;
                Some(compiled)
            }
            _ => None,
        };

        Ok(Self {
            prepared: Arc::new(PreparedRequest::new(&cfg, &template_engine)?),
            script_template,
            client,
            template_engine,
            stats: Arc::new(RunStats::with_retention(updates, retain_results)),
            permits,
            cfg: Arc::new(cfg),
        })
    }

    /// Shared stats handle for the UI and post-run reporting.
    pub fn stats(&self) -> &Arc<RunStats> {
        &self.stats
    }

    /// If the in-process RSS watchdog cancelled this run, returns the observed
    /// resident memory in MiB at the time of the breach.
    pub fn rss_breach_mb(&self) -> Option<u64> {
        self.stats.rss_breach_mb()
    }

    /// Generate load until the run duration elapses, `cancel` fires, or the
    /// in-process RSS watchdog trips (`--max-rss-mb`).
    pub async fn run(&self, cancel: CancellationToken) {
        let ticker = self.spawn_stats_ticker(cancel.clone());
        let watchdog = if self.cfg.max_rss_mb > 0 {
            Some(self.spawn_rss_watchdog(cancel.clone()))
        } else {
            None
        };

        match self.cfg.mode {
            Mode::Users => self.run_users(cancel.clone()).await,
            Mode::Rps => self.run_rps(cancel.clone()).await,
        }

        // One final frame after either mode has fully drained. The ticker's
        // cancellation frame fires before Users-mode handles finish, so without
        // this the dashboard can end on a stale, undercounting snapshot.
        self.stats.publish_snapshot();
        ticker.abort();
        if let Err(e) = ticker.await
            && !e.is_cancelled()
        {
            tracing::error!("stats ticker task failed: {e}");
        }
        if let Some(watchdog) = watchdog {
            watchdog.abort();
            if let Err(e) = watchdog.await
                && !e.is_cancelled()
            {
                tracing::error!("rss watchdog task failed: {e}");
            }
        }
    }

    /// Sample resident memory at the stats cadence and cancel the run if it
    /// exceeds `cfg.max_rss_mb`. Library embedders rely on this when no binary
    /// supervisor is present (ADR-0001).
    fn spawn_rss_watchdog(&self, cancel: CancellationToken) -> tokio::task::JoinHandle<()> {
        let limit_mb = self.cfg.max_rss_mb;
        let limit_bytes = limit_mb.saturating_mul(1024 * 1024);
        let stats = Arc::clone(&self.stats);
        tokio::spawn(async move {
            let mut interval =
                tokio::time::interval(Duration::from_millis(STATS_UPDATE_INTERVAL_MS));
            loop {
                tokio::select! {
                    _ = interval.tick() => {
                        if let Some(bytes) = current_rss_bytes()
                            && bytes > limit_bytes
                        {
                            let observed_mb = bytes.div_ceil(1024 * 1024).max(1);
                            stats.record_rss_breach(observed_mb);
                            tracing::warn!(
                                observed_mb,
                                limit_mb,
                                "RSS watchdog ceiling exceeded; cancelling run"
                            );
                            cancel.cancel();
                            break;
                        }
                    }
                    _ = cancel.cancelled() => break,
                }
            }
        })
    }

    /// Emit a stats snapshot on a fixed cadence for the lifetime of the run.
    fn spawn_stats_ticker(&self, cancel: CancellationToken) -> tokio::task::JoinHandle<()> {
        let stats = Arc::clone(&self.stats);
        tokio::spawn(async move {
            let mut interval =
                tokio::time::interval(Duration::from_millis(STATS_UPDATE_INTERVAL_MS));
            loop {
                tokio::select! {
                    _ = interval.tick() => stats.publish_snapshot(),
                    _ = cancel.cancelled() => {
                        stats.publish_snapshot();
                        break;
                    }
                }
            }
        })
    }

    /// Delay between virtual user spawns during ramp-up.
    pub(crate) fn user_spawn_interval(&self) -> Duration {
        if self.cfg.ramp_up_secs > 0 && self.cfg.num_users > 1 {
            Duration::from_secs_f64(self.cfg.ramp_up_secs as f64 / self.cfg.num_users as f64)
        } else {
            Duration::ZERO
        }
    }

    /// Spawn one looping virtual user.
    pub(crate) fn spawn_virtual_user(
        &self,
        vu_index: u32,
        cancel: CancellationToken,
        start: Instant,
        total_duration: Duration,
    ) -> tokio::task::JoinHandle<()> {
        let cfg = Arc::clone(&self.cfg);
        let client = self.client.clone();
        let engine = Arc::clone(&self.template_engine);
        let stats = Arc::clone(&self.stats);
        let prepared = Arc::clone(&self.prepared);
        let script_template = self.script_template.clone();
        // A static request renders nothing, so it must not pay for a UUID.
        // It still needs a thread name for reports: one short stable id per
        // VU lifetime replaces the old default-empty context.
        let needs_ctx = prepared.is_templated() || command_is_templated(&cfg);
        let user_id = if needs_ctx {
            Uuid::new_v4().to_string()
        } else {
            format!("vu-{vu_index}")
        };

        tokio::spawn(async move {
            // One context per VU, reused every iteration: executors only
            // read it, and the id was already stable across iterations.
            let ctx = TemplateContext::new(user_id);
            loop {
                let elapsed = start.elapsed();
                if cancel.is_cancelled() || elapsed >= total_duration {
                    break;
                }
                // Ramp-down thins the pool: a VU retires once the linear
                // ride down has dropped the active count to its index. The
                // check is at the loop head, so an iteration already in
                // flight always finishes cleanly.
                if vu_index >= current_users(&cfg, elapsed) {
                    break;
                }

                let scheduled = Instant::now();
                let _admitted = InflightGuard::admit(&stats);

                if cfg.command.is_some() {
                    execute_script(
                        &cfg,
                        &engine,
                        script_template.as_ref(),
                        &ctx,
                        scheduled,
                        &stats,
                        cancel.clone(),
                    )
                    .await;
                } else {
                    execute_http(
                        &client,
                        &prepared,
                        &engine,
                        &ctx,
                        scheduled,
                        &stats,
                        cancel.clone(),
                    )
                    .await;
                }

                if cfg.think_time_ms > 0 {
                    // Think time must not extend a run past its total
                    // duration on natural expiry: wake at the earlier of
                    // think-time end and the run deadline, then the loop
                    // head observes the expiry and breaks. Cancellation
                    // behaviour is unchanged.
                    let think = Duration::from_millis(cfg.think_time_ms);
                    let remaining = total_duration.saturating_sub(start.elapsed());
                    tokio::select! {
                        _ = tokio::time::sleep(think.min(remaining)) => {}
                        _ = cancel.cancelled() => break,
                    }
                }
            }
        })
    }

    /// Spawn one open-loop request holding an owned concurrency permit.
    pub(crate) fn spawn_scheduled(
        &self,
        scheduled: Instant,
        permit: tokio::sync::OwnedSemaphorePermit,
        cancel: CancellationToken,
    ) {
        let client = self.client.clone();
        let engine = Arc::clone(&self.template_engine);
        let stats = Arc::clone(&self.stats);
        let prepared = Arc::clone(&self.prepared);
        let script_template = self.script_template.clone();
        let cfg = Arc::clone(&self.cfg);
        // Skip the UUID/context allocation entirely for a static request:
        // nothing renders. It still needs a thread name for reports, so
        // it borrows the process-wide static context by reference — a
        // pointer copy into the task, no clone and no allocation. Only
        // the templated path allocates its per-request UUID context.
        let owned_ctx = if prepared.is_templated() || command_is_templated(&cfg) {
            Some(TemplateContext::new(Uuid::new_v4().to_string()))
        } else {
            None
        };
        let static_ctx: &'static TemplateContext =
            OPEN_LOOP_CTX.get_or_init(|| TemplateContext::new("open-loop".to_string()));

        // Admitted here, at dispatch, strictly BEFORE spawning. Admitting
        // inside the task body would make a spawned-but-not-yet-polled task
        // invisible to the drain barrier, and the run would abandon it.
        let admitted = InflightGuard::admit(&stats);

        tokio::spawn(async move {
            let _permit = permit;
            let _admitted = admitted;
            // A detached task's panic is otherwise invisible (no one awaits
            // its handle): count it so the snapshot admits the lost result.
            // Declared after `_admitted`, so it drops first during unwind and
            // the inflight release below still runs.
            let _panic = TaskPanicGuard::new(&stats);
            let ctx: &TemplateContext = owned_ctx.as_ref().unwrap_or(static_ctx);
            if cfg.command.is_some() {
                execute_script(
                    &cfg,
                    &engine,
                    script_template.as_ref(),
                    ctx,
                    scheduled,
                    &stats,
                    cancel,
                )
                .await;
            } else {
                execute_http(&client, &prepared, &engine, ctx, scheduled, &stats, cancel).await;
            }
        });
    }

    /// Wait for all in-flight requests to finish after the schedule ends.
    ///
    /// Uses a `tokio::sync::Notify` drain barrier so completion wakes
    /// immediately without polling latency. The grace period is a backstop so
    /// no future execution path can hold terminal teardown hostage.
    pub(crate) async fn await_drain(&self) {
        if self.stats.inflight_count() == 0 {
            return;
        }
        if tokio::time::timeout(
            Duration::from_secs(DRAIN_GRACE_SECS),
            self.stats.wait_drained(),
        )
        .await
        .is_err()
        {
            self.abandon_outstanding();
        }
    }

    /// Record that the drain-grace backstop expired.
    ///
    /// Warns once with the outstanding count and freezes the totals, so a run
    /// that returns with work still alive reports exactly what it abandoned
    /// instead of drifting while late results land.
    pub(crate) fn abandon_outstanding(&self) {
        // Log the value the final snapshot will carry, not a pre-finalize
        // inflight sample that late completions may already have changed.
        let abandoned = self.stats.finalize_drain();
        tracing::warn!(
            outstanding = abandoned,
            "drain grace period expired; abandoning outstanding requests"
        );
    }
}

/// Whether the script command needs per-request rendering.
fn command_is_templated(cfg: &Config) -> bool {
    cfg.command.as_deref().is_some_and(|c| c.contains("{{"))
}

/// Read the current process resident set size (RSS) in bytes.
///
/// On Linux, parses `VmRSS:` (reported directly in KiB) from
/// `/proc/self/status` so no page-size assumption or `unsafe` FFI is needed.
/// Returns `None` on platforms where procfs is unavailable.
pub fn current_rss_bytes() -> Option<u64> {
    #[cfg(target_os = "linux")]
    {
        let status = std::fs::read_to_string("/proc/self/status").ok()?;
        for line in status.lines() {
            if let Some(rest) = line.strip_prefix("VmRSS:") {
                let kb: u64 = rest.split_whitespace().next()?.parse().ok()?;
                return Some(kb.saturating_mul(1024));
            }
        }
        None
    }
    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::constants::STATS_CHANNEL_CAPACITY;
    use crate::core::result::ExperimentResult;

    fn test_cfg() -> Config {
        Config {
            url: "http://127.0.0.1:9/x".to_string(),
            ..Config::default()
        }
    }

    fn sample() -> ExperimentResult {
        ExperimentResult {
            timestamp: chrono::Utc::now(),
            latency: Duration::from_millis(1),
            service_time: Duration::from_millis(1),
            queue_wait: Duration::ZERO,
            status: 200,
            success: true,
            bytes: 0,
            user_id: "u".into(),
            query: "custom".into(),
            error: None,
            response_body: None,
        }
    }

    /// Retention precedence: `new_with_retention(cfg, false)` with an
    /// export prefix still retains, because `out_prefix` implies export.
    #[test]
    fn out_prefix_retains_even_when_the_retention_flag_is_false() {
        let (tx, _rx) = tokio::sync::mpsc::channel(STATS_CHANNEL_CAPACITY);
        let mut cfg = test_cfg();
        cfg.out_prefix = Some("out".to_string());
        let engine = LoadEngine::new_with_retention(cfg, tx, false).expect("valid config");

        engine.stats().record(sample());

        assert_eq!(
            engine.stats().get_results().len(),
            1,
            "an export prefix must retain results even when the flag is false"
        );
    }

    #[test]
    fn no_flag_and_no_prefix_means_no_retention() {
        let (tx, _rx) = tokio::sync::mpsc::channel(STATS_CHANNEL_CAPACITY);
        let engine = LoadEngine::new_with_retention(test_cfg(), tx, false).expect("valid config");

        engine.stats().record(sample());

        assert!(engine.stats().get_results().is_empty());
    }

    /// A static open-loop request carries the shared non-empty thread
    /// name instead of the old empty default context.
    #[tokio::test]
    async fn a_static_scheduled_request_reports_the_open_loop_thread_name() {
        let (tx, _rx) = tokio::sync::mpsc::channel(STATS_CHANNEL_CAPACITY);
        let engine = LoadEngine::new_with_retention(test_cfg(), tx, true).expect("valid config");

        let permit = engine
            .permits
            .clone()
            .try_acquire_owned()
            .expect("permit available");
        engine.spawn_scheduled(Instant::now(), permit, CancellationToken::new());
        engine.await_drain().await;

        let results = engine.stats().get_results();
        assert_eq!(results.len(), 1, "the scheduled request must be recorded");
        assert_eq!(
            results[0].user_id, "open-loop",
            "a static RPS result must carry a stable non-empty thread name"
        );
    }

    /// The script command compiles at construction: a degenerate literal
    /// directive fails `LoadEngine::new`, not the first request.
    #[test]
    fn a_bad_script_template_fails_construction() {
        let (tx, _rx) = tokio::sync::mpsc::channel(STATS_CHANNEL_CAPACITY);
        let mut cfg = test_cfg();
        cfg.command = Some("echo {{ random_int(5, 5) }}".to_string());

        assert!(LoadEngine::new(cfg, tx).is_err());
    }
}
