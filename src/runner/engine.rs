use std::sync::Arc;
use std::time::{Duration, Instant};

use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::core::config::{Config, Mode};
use crate::core::constants::{DRAIN_GRACE_SECS, STATS_UPDATE_INTERVAL_MS};
use crate::runner::client::build_client;
use crate::runner::executor::{execute_http, execute_script};
use crate::runner::ramp::current_rps;
use crate::runner::request::PreparedRequest;
use crate::runner::stats::{InflightGuard, RunStats};
use crate::templates::{CompiledTemplate, TemplateContext, TemplateEngine};

/// Interval used while waiting for in-flight work to drain.
const DRAIN_POLL_INTERVAL_MS: u64 = 20;

/// How far the open-loop schedule may lag before it resynchronises.
///
/// Beyond this the generator is not keeping up with the requested rate, and
/// catching up by replaying the backlog would queue work the schedule already
/// committed to sending.
const MAX_SCHEDULE_SLIP: Duration = Duration::from_secs(1);

/// The main load generation engine.
///
/// Owns scheduling only. Request execution lives in [`crate::runner::executor`]
/// and the reusable request plan in [`PreparedRequest`].
pub struct LoadEngine {
    /// Shared so a request task clones an `Arc`, not the headers and auth
    /// tokens inside a `Config`.
    cfg: Arc<Config>,
    client: reqwest::Client,
    /// Shared plan: spawn paths clone this `Arc` (one refcount), never the
    /// request's strings, headers, or body.
    prepared: Arc<PreparedRequest>,
    /// The script command compiled once at construction (`Some` only when
    /// the command contains a directive); rendered per request on
    /// `template_engine`, never recompiled.
    script_template: Option<CompiledTemplate>,
    template_engine: Arc<TemplateEngine>,
    stats: Arc<RunStats>,
    permits: Arc<tokio::sync::Semaphore>,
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
    ) -> anyhow::Result<Self> {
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
    ) -> anyhow::Result<Self> {
        Self::build(cfg, updates, retain_results)
    }

    fn build(
        cfg: Config,
        updates: tokio::sync::mpsc::Sender<crate::core::snapshot::StatsSnapshot>,
        retain_results: bool,
    ) -> anyhow::Result<Self> {
        // Validation lives here, not in the CLI, so that a library embedder
        // cannot bypass it. Without this call every bound in `Config` is inert
        // and an out-of-range `num_users` reaches `run_users` unbounded.
        if let Err(errors) = cfg.validate() {
            anyhow::bail!("invalid configuration:\n  - {}", errors.join("\n  - "));
        }
        // Retention precedence: an export prefix always retains per-request
        // results, whatever the explicit flag says.
        let retain_results = retain_results || cfg.out_prefix.is_some();
        let client = build_client(&cfg)?;
        let permits = Arc::new(tokio::sync::Semaphore::new(cfg.max_concurrency as usize));
        // One engine: two would duplicate function registration and keep two
        // independent compiled and file-cache maps for the same templates.
        let template_engine = Arc::new(TemplateEngine::new());
        // Compile the script command once, here: a bad script template
        // fails construction (startup), never the first request.
        let script_template = match cfg.command.as_deref() {
            Some(command) if command.contains("{{") => Some(
                template_engine
                    .compile(command)
                    .map_err(|e| anyhow::anyhow!("failed to compile script template: {e}"))?,
            ),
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

    /// Generate load until the run duration elapses or `cancel` fires.
    pub async fn run(&self, cancel: CancellationToken) {
        let ticker = self.spawn_stats_ticker(cancel.clone());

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

    /// Closed-loop mode: a fixed pool of virtual users, each looping.
    async fn run_users(&self, cancel: CancellationToken) {
        let total_duration = self.cfg.total_duration();
        let start = Instant::now();
        let spawn_interval = self.user_spawn_interval();

        let mut handles = Vec::with_capacity(self.cfg.num_users.min(1_024) as usize);
        for index in 0..self.cfg.num_users {
            if cancel.is_cancelled() {
                break;
            }
            if index > 0 && !spawn_interval.is_zero() {
                tokio::select! {
                    _ = tokio::time::sleep(spawn_interval) => {}
                    _ = cancel.cancelled() => break,
                }
            }
            handles.push(self.spawn_virtual_user(cancel.clone(), start, total_duration));
        }

        for handle in handles {
            if let Err(e) = handle.await {
                tracing::error!("virtual user task failed during drain: {e}");
            }
        }
    }

    /// Delay between virtual user spawns during ramp-up.
    fn user_spawn_interval(&self) -> Duration {
        if self.cfg.ramp_up_secs > 0 && self.cfg.num_users > 1 {
            Duration::from_secs_f64(self.cfg.ramp_up_secs as f64 / self.cfg.num_users as f64)
        } else {
            Duration::ZERO
        }
    }

    /// Spawn one looping virtual user.
    fn spawn_virtual_user(
        &self,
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
        // A static request renders nothing, so it must not pay for a UUID
        // or a context allocation per iteration.
        let needs_ctx = prepared.is_templated() || command_is_templated(&cfg);
        let user_id = if needs_ctx {
            Uuid::new_v4().to_string()
        } else {
            String::new()
        };

        tokio::spawn(async move {
            loop {
                if cancel.is_cancelled() || start.elapsed() > total_duration {
                    break;
                }

                let scheduled = Instant::now();
                let ctx = if needs_ctx {
                    TemplateContext::new(user_id.clone())
                } else {
                    TemplateContext::default()
                };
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
                    tokio::select! {
                        _ = tokio::time::sleep(Duration::from_millis(cfg.think_time_ms)) => {}
                        _ = cancel.cancelled() => break,
                    }
                }
            }
        })
    }

    /// Open-loop mode: schedule requests against a wall-clock timeline.
    ///
    /// Concurrency is capped by a semaphore permit acquired *before* spawning.
    /// When no permit is available the scheduled request is dropped and counted
    /// rather than queued, which keeps resident memory bounded and keeps the
    /// open-loop rate honest. A non-zero drop count is the signal that the
    /// generator, not the target, was the bottleneck.
    async fn run_rps(&self, cancel: CancellationToken) {
        let total_duration = self.cfg.total_duration();
        let start = Instant::now();
        let mut next_request_time = start;

        loop {
            if cancel.is_cancelled() || start.elapsed() >= total_duration {
                break;
            }

            let target_rps = current_rps(&self.cfg, start.elapsed().as_secs_f64());
            if target_rps <= 0.001 {
                tokio::select! {
                    _ = tokio::time::sleep(Duration::from_millis(100)) => {}
                    _ = cancel.cancelled() => break,
                }
                next_request_time = Instant::now();
                continue;
            }

            let period = Duration::from_secs_f64(1.0 / target_rps);
            self.absorb_schedule_slip(&mut next_request_time, period);
            self.dispatch_due_requests(&mut next_request_time, period, &cancel);
            sleep_until(next_request_time, &cancel).await;
        }

        self.await_drain().await;
    }

    /// Resynchronise the schedule after the generator falls behind.
    ///
    /// A backlog is never replayed: replaying it would queue requests the open
    /// loop already committed to sending, converting a generator limit into
    /// apparent target latency. Every slot skipped by the resynchronisation is
    /// counted as a shed request so the run reports what it actually did
    /// instead of silently under-reporting its request count.
    fn absorb_schedule_slip(&self, next_request_time: &mut Instant, period: Duration) {
        let now = Instant::now();
        let behind = now.saturating_duration_since(*next_request_time);
        if behind <= MAX_SCHEDULE_SLIP {
            return;
        }

        let period_ns = period.max(Duration::from_nanos(1)).as_nanos();
        let skipped = (behind.as_nanos() / period_ns).min(u64::MAX as u128) as u64;
        self.stats.record_scheduled_drops(skipped);
        *next_request_time = now;
    }

    /// Spawn every request whose scheduled time has arrived.
    fn dispatch_due_requests(
        &self,
        next_request_time: &mut Instant,
        period: Duration,
        cancel: &CancellationToken,
    ) {
        let now = Instant::now();
        while *next_request_time <= now {
            if cancel.is_cancelled() {
                return;
            }
            match self.permits.clone().try_acquire_owned() {
                Ok(permit) => {
                    self.spawn_scheduled(*next_request_time, permit, cancel.clone());
                }
                Err(_) => self.stats.record_scheduled_drop(),
            }
            *next_request_time += period;
        }
    }

    /// Spawn one open-loop request holding an owned concurrency permit.
    fn spawn_scheduled(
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
        // nothing renders, and the empty default context allocates nothing.
        let ctx = if prepared.is_templated() || command_is_templated(&cfg) {
            TemplateContext::new(Uuid::new_v4().to_string())
        } else {
            TemplateContext::default()
        };

        // Admitted here, at dispatch, strictly BEFORE spawning. Admitting
        // inside the task body would make a spawned-but-not-yet-polled task
        // invisible to the drain barrier, and the run would abandon it.
        let admitted = InflightGuard::admit(&stats);

        tokio::spawn(async move {
            let _permit = permit;
            let _admitted = admitted;
            if cfg.command.is_some() {
                execute_script(
                    &cfg,
                    &engine,
                    script_template.as_ref(),
                    &ctx,
                    scheduled,
                    &stats,
                    cancel,
                )
                .await;
            } else {
                execute_http(&client, &prepared, &engine, &ctx, scheduled, &stats, cancel).await;
            }
        });
    }

    /// Wait for all in-flight requests to finish after the schedule ends.
    ///
    /// The grace period is a backstop: requests now observe cancellation and
    /// release their drain permit promptly. It exists so no future execution
    /// path can hold terminal teardown hostage to a hung task.
    async fn await_drain(&self) {
        let started = Instant::now();
        while self.stats.inflight_count() > 0 {
            if started.elapsed() >= Duration::from_secs(DRAIN_GRACE_SECS) {
                tracing::warn!(
                    outstanding = self.stats.inflight_count(),
                    "drain grace period expired; abandoning outstanding requests"
                );
                break;
            }
            tokio::time::sleep(Duration::from_millis(DRAIN_POLL_INTERVAL_MS)).await;
        }
    }
}

/// Whether the script command needs per-request rendering.
fn command_is_templated(cfg: &Config) -> bool {
    cfg.command.as_deref().is_some_and(|c| c.contains("{{"))
}

/// Sleep until `deadline`, yielding immediately if it has already passed.
///
/// Returns at once on cancellation so a long low-RPS period cannot park the
/// scheduler; the caller observes the token at the top of its loop.
async fn sleep_until(deadline: Instant, cancel: &CancellationToken) {
    let wait = deadline.saturating_duration_since(Instant::now());
    if !wait.is_zero() {
        tokio::select! {
            _ = tokio::time::sleep(wait) => {}
            _ = cancel.cancelled() => {}
        }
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
