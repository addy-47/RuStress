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

/// Upper bound on one scheduler sleep while a ramp is in progress.
///
/// The target rate changes continuously during ramp-up and ramp-down, so a
/// sleep that lasts a whole low-rate period would dispatch against a stale
/// rate (and could sleep straight past the end of the run). Slicing wakes
/// the loop to recompute the rate instead. Cancellation still interrupts
/// any slice immediately.
const RAMP_SLEEP_SLICE: Duration = Duration::from_millis(50);

impl LoadEngine {
    /// Closed-loop mode: a fixed pool of virtual users, each looping.
    pub(crate) async fn run_users(&self, cancel: CancellationToken) {
        let total_duration = self.cfg.total_duration();
        let start = Instant::now();
        let end_time = deadline(start, total_duration);
        let spawn_interval = self.user_spawn_interval();

        let mut handles = Vec::with_capacity(self.cfg.num_users.min(1_024) as usize);
        for index in 0..self.cfg.num_users {
            if cancel.is_cancelled() || Instant::now() >= end_time {
                break;
            }
            if index > 0 && !spawn_interval.is_zero() {
                // Sleep to the absolute spawn slot, not one interval from
                // the previous (possibly late) wake-up: relative sleeps
                // accumulate timer overshoot, so later users spawn ever
                // later and can drift past the end of the run. A slot at
                // or past the deadline spawns nobody.
                let Some(slot) = spawn_interval
                    .checked_mul(index)
                    .and_then(|offset| start.checked_add(offset))
                else {
                    break;
                };
                if slot >= end_time {
                    break;
                }
                sleep_until(slot, &cancel, Duration::ZERO).await;
                if cancel.is_cancelled() || Instant::now() >= end_time {
                    break;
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
        let end_time = deadline(start, total_duration);
        let mut next_request_time = start;

        loop {
            if cancel.is_cancelled() || Instant::now() >= end_time {
                break;
            }

            let target_rps = current_rps(&self.cfg, start.elapsed().as_secs_f64());
            if target_rps <= 0.001 {
                // Idle tail of a ramp (or ramp-down): wait in slices and
                // never past the end of the run. An unclamped sleep here
                // parks the scheduler minutes past natural expiry when
                // the period of the last positive rate is huge.
                let wake = Instant::now()
                    .checked_add(RAMP_SLEEP_SLICE)
                    .unwrap_or(end_time)
                    .min(end_time);
                sleep_until(wake, &cancel, Duration::ZERO).await;
                next_request_time = Instant::now();
                continue;
            }

            let period = Duration::from_secs_f64(1.0 / target_rps).max(Duration::from_nanos(1));
            self.absorb_schedule_slip(&mut next_request_time, period, end_time);
            self.dispatch_due_requests(&mut next_request_time, period, &cancel, end_time);
            let slice = if self.in_ramp(start.elapsed()) {
                RAMP_SLEEP_SLICE
            } else {
                Duration::ZERO
            };
            sleep_until(next_request_time.min(end_time), &cancel, slice).await;
        }

        self.await_drain().await;
    }

    /// Whether `elapsed` falls in the ramp-up or ramp-down phase, where the
    /// target rate still changes with time and sleeps must stay sliced.
    fn in_ramp(&self, elapsed: Duration) -> bool {
        let ramp_up = Duration::from_secs(self.cfg.ramp_up_secs);
        if self.cfg.ramp_up_secs > 0 && elapsed < ramp_up {
            return true;
        }
        let steady_end = ramp_up.saturating_add(Duration::from_secs(self.cfg.steady_dur_secs));
        self.cfg.ramp_down_secs > 0 && elapsed >= steady_end && elapsed < self.cfg.total_duration()
    }

    /// Resynchronise the schedule after the generator falls behind.
    ///
    /// A backlog is never replayed: replaying it would queue requests the open
    /// loop already committed to sending, converting a generator limit into
    /// apparent target latency. Every slot skipped by the resynchronisation is
    /// counted as a shed request so the run reports what it actually did
    /// instead of silently under-reporting its request count. Slots at or
    /// after `end_time` were never scheduled by this run and are not counted.
    fn absorb_schedule_slip(
        &self,
        next_request_time: &mut Instant,
        period: Duration,
        end_time: Instant,
    ) {
        let now = Instant::now();
        let behind = now.saturating_duration_since(*next_request_time);
        if behind <= MAX_SCHEDULE_SLIP {
            return;
        }

        let period_ns = period.max(Duration::from_nanos(1)).as_nanos();
        let mut skipped = (behind.as_nanos() / period_ns).min(u64::MAX as u128) as u64;
        if *next_request_time < end_time {
            let until_end = end_time.saturating_duration_since(*next_request_time);
            let slots_before_end = (until_end.as_nanos().saturating_add(period_ns - 1) / period_ns)
                .min(u64::MAX as u128) as u64;
            skipped = skipped.min(slots_before_end);
        } else {
            skipped = 0;
        }
        self.stats.record_scheduled_drops(skipped);
        *next_request_time = now.min(end_time);
    }

    /// Spawn every request whose scheduled time has arrived.
    ///
    /// Dispatch stops at `end_time`: a slot scheduled at or after the end of
    /// the run is never sent and never counted as shed. On permit failure the
    /// whole remaining due batch is dropped and counted in one arithmetic
    /// step, never one synchronous iteration per missed slot — at 1M RPS a
    /// one-second backlog is a million iterations of permit attempts on the
    /// scheduler task itself.
    fn dispatch_due_requests(
        &self,
        next_request_time: &mut Instant,
        period: Duration,
        cancel: &CancellationToken,
        end_time: Instant,
    ) {
        let now = Instant::now();
        while *next_request_time <= now && *next_request_time < end_time {
            if cancel.is_cancelled() {
                return;
            }
            match self.permits.clone().try_acquire_owned() {
                Ok(permit) => {
                    self.spawn_scheduled(*next_request_time, permit, cancel.clone());
                    match next_request_time.checked_add(period) {
                        Some(next) => *next_request_time = next,
                        None => {
                            *next_request_time = end_time;
                            return;
                        }
                    }
                }
                Err(_) => {
                    let count = due_slot_count(*next_request_time, now, period, end_time);
                    if count > 0 {
                        self.stats.record_scheduled_drops(count);
                        *next_request_time =
                            advance_by_slots(*next_request_time, period, count, end_time);
                    }
                    return;
                }
            }
        }
    }
}

/// The instant a run starting at `start` ends. `checked_add` keeps a
/// saturated total duration from panicking; validation caps the total far
/// below overflow, so the fallback is defensive only.
fn deadline(start: Instant, total: Duration) -> Instant {
    start.checked_add(total).unwrap_or(start)
}

/// Number of schedule slots in `[next, now]` that also fall before
/// `end_time`, computed arithmetically.
fn due_slot_count(next: Instant, now: Instant, period: Duration, end_time: Instant) -> u64 {
    if next > now || next >= end_time {
        return 0;
    }
    let period_ns = period.max(Duration::from_nanos(1)).as_nanos();
    let due_up_to_now = (now.saturating_duration_since(next).as_nanos() / period_ns)
        .saturating_add(1)
        .min(u64::MAX as u128) as u64;
    let until_end = end_time.saturating_duration_since(next);
    let before_end = (until_end.as_nanos().saturating_add(period_ns - 1) / period_ns)
        .min(u64::MAX as u128) as u64;
    due_up_to_now.min(before_end)
}

/// `instant + count * period`, saturating to `fallback` on overflow.
fn advance_by_slots(instant: Instant, period: Duration, count: u64, fallback: Instant) -> Instant {
    let advance_ns = period.as_nanos().saturating_mul(count as u128);
    let advance = Duration::from_nanos(u64::try_from(advance_ns).unwrap_or(u64::MAX));
    instant.checked_add(advance).unwrap_or(fallback)
}

/// Sleep until `deadline`, yielding immediately if it has already passed.
///
/// Returns at once on cancellation so a long low-RPS period cannot park the
/// scheduler; the caller observes the token at the top of its loop. A
/// non-zero `max_slice` bounds this one sleep (the caller loops and
/// recomputes); callers clamp `deadline` to the run end themselves.
async fn sleep_until(deadline: Instant, cancel: &CancellationToken, max_slice: Duration) {
    let mut wait = deadline.saturating_duration_since(Instant::now());
    if !max_slice.is_zero() {
        wait = wait.min(max_slice);
    }
    if !wait.is_zero() {
        tokio::select! {
            _ = tokio::time::sleep(wait) => {}
            _ = cancel.cancelled() => {}
        }
    }
}
