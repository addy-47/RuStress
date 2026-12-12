//! Open-loop and closed-loop scheduling loops for [`LoadEngine`].
//!
//! Split from `engine.rs` in Phase 1 (ticket 16): construction and spawn
//! helpers stay in `engine.rs`; the two scheduling loops live here as an
//! inherent impl block. Behaviour is unchanged by the move.

use std::time::{Duration, Instant};

use tokio_util::sync::CancellationToken;

use crate::runner::engine::LoadEngine;
use crate::runner::ramp::current_rps;

/// How far the open-loop schedule may lag before it resynchronises.
///
/// Beyond this the generator is not keeping up with the requested rate, and
/// catching up by replaying the backlog would queue work the schedule already
/// committed to sending.
const MAX_SCHEDULE_SLIP: Duration = Duration::from_secs(1);

impl LoadEngine {
    /// Closed-loop mode: a fixed pool of virtual users, each looping.
    pub(crate) async fn run_users(&self, cancel: CancellationToken) {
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
            handles.push(self.spawn_virtual_user(index, cancel.clone(), start, total_duration));
        }

        for handle in handles {
            if let Err(e) = handle.await {
                tracing::error!("virtual user task failed during drain: {e}");
            }
        }
    }

    /// Open-loop mode: schedule requests against a wall-clock timeline.
    ///
    /// Concurrency is capped by a semaphore permit acquired *before* spawning.
    /// When no permit is available the scheduled request is dropped and counted
    /// rather than queued, which keeps resident memory bounded and keeps the
    /// open-loop rate honest. A non-zero drop count is the signal that the
    /// generator, not the target, was the bottleneck.
    pub(crate) async fn run_rps(&self, cancel: CancellationToken) {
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
