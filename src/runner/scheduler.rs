//! Open-loop and closed-loop scheduling loops for [`LoadEngine`].
//!
//! Split from `engine.rs` in Phase 1 (ticket 16): construction and spawn
//! helpers stay in `engine.rs`; the two scheduling loops live here as an
//! inherent impl block. Behaviour is unchanged by the move.

use std::time::{Duration, Instant};

use tokio_util::sync::CancellationToken;

use crate::core::constants::{DEFAULT_MAX_CONCURRENCY, DRAIN_GRACE_SECS};
use crate::runner::engine::LoadEngine;
use crate::runner::ramp::{current_rps, in_ramp};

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

/// Oldest lateness a slot may reach while dispatch waits for a permit.
///
/// Measured on one pinned core at 20k RPS (ticket 07): wake lateness is
/// routinely 1–5 ms at a 50 µs period, with occasional 20–40 ms stalls
/// where nothing in the generator runs. Permits are held by spawned
/// tasks whose queue-plus-service time is ~1 ms at p50, so they recycle
/// within ~200 µs of the scheduler parking whenever it gets CPU. The
/// old code shed the whole due burst on first permit failure, counting
/// those stalls as saturation at ~25% CPU. Now dispatch parks on the
/// semaphore (no requests queue: in-flight stays permit-bounded, and a
/// dispatched slot keeps its scheduled time, so any wait lands in
/// `queue_wait`/`latency`) until the oldest due slot reaches this bound.
/// Past it, only the expired slots are shed and counted; younger due
/// slots stay dispatchable. A target that cannot recycle a permit
/// within the bound at the concurrency ceiling sheds exactly as before.
///
/// The bound is enforced after *every* acquire — including a try-acquire
/// that succeeds right after a late wake, and a waited acquire the
/// biased select polls before its expiry sleep (ADR-0008): slots
/// scheduled earlier than `now - PERMIT_WAIT_MAX_LATENESS` are shed
/// arithmetically before anything spawns, so a stall between wake and
/// poll can never dispatch a past-bound slot.
const PERMIT_WAIT_MAX_LATENESS: Duration = Duration::from_millis(100);

/// Outcome of one bounded permit-recycle wait in `dispatch_due_requests`.
enum PermitWait {
    /// A permit recycled; the caller enforces the lateness bound before
    /// dispatching (the select may poll this branch after the deadline).
    Acquired(tokio::sync::OwnedSemaphorePermit),
    /// The oldest due slot reached the lateness bound: shed expired
    /// slots, then retry for the younger ones still due.
    Expired,
    /// The run was cancelled (or the semaphore closed, which cannot
    /// happen while the engine holds it): stop dispatching.
    Cancelled,
}

impl LoadEngine {
    /// Closed-loop mode: a fixed pool of virtual users, each looping.
    ///
    /// During ramp-down the pool thins linearly (see
    /// [`crate::runner::ramp::current_users`]); in-flight iterations finish
    /// cleanly. The handle join is bounded by the same
    /// [`DRAIN_GRACE_SECS`] backstop as open-loop drain, and a timeout
    /// finalizes the totals so late results cannot drift them.
    pub(crate) async fn run_users(&self, cancel: CancellationToken) {
        if self.cfg.max_concurrency != DEFAULT_MAX_CONCURRENCY {
            tracing::warn!(
                max_concurrency = self.cfg.max_concurrency,
                num_users = self.cfg.num_users,
                "max_concurrency is inert in Users mode; num_users is the sole concurrency bound"
            );
        }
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

        // The VU loops retire on ramp-down and on cancellation at their loop
        // head, so the join is bounded by one in-flight iteration. The grace
        // backstop is the same teardown guarantee open-loop mode gives: a
        // stuck request can never hold the run (and the terminal) hostage.
        let drain = async {
            for handle in handles.iter_mut() {
                if let Err(e) = handle.await {
                    if e.is_panic() {
                        self.stats.record_task_panic();
                    }
                    tracing::error!("virtual user task failed during drain: {e}");
                }
            }
        };
        if tokio::time::timeout(Duration::from_secs(DRAIN_GRACE_SECS), drain)
            .await
            .is_err()
        {
            // The grace backstop fired: a stuck VU must not outlive the run in
            // library-embedder mode, so abort what the join never reached.
            for handle in &handles {
                handle.abort();
            }
            self.abandon_outstanding();
        }
    }

    /// Open-loop mode: schedule requests against a wall-clock timeline.
    ///
    /// Concurrency is capped by a semaphore permit acquired *before* spawning.
    /// On permit exhaustion the scheduler may park up to
    /// [`PERMIT_WAIT_MAX_LATENESS`] awaiting a recycle (ADR-0008) — work is
    /// never queued beyond that bound: a slot still past the bound at
    /// acquire time is dropped and counted, never dispatched late. A
    /// dispatched slot keeps its scheduled instant, so any wait is visible
    /// in `queue_wait`/`latency`. In-flight work stays permit-bounded, so
    /// resident memory stays bounded and the open-loop rate stays honest.
    /// A non-zero drop count is the signal that the generator, not the
    /// target, was the bottleneck.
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
            self.dispatch_due_requests(&mut next_request_time, period, &cancel, end_time)
                .await;
            let slice = if in_ramp(&self.cfg, start.elapsed()) {
                RAMP_SLEEP_SLICE
            } else {
                Duration::ZERO
            };
            sleep_until(next_request_time.min(end_time), &cancel, slice).await;
        }

        self.await_drain().await;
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
    /// the run is never sent and never counted as shed. On permit failure
    /// the scheduler parks until a permit recycles or the oldest due slot
    /// reaches [`PERMIT_WAIT_MAX_LATENESS`]; a late wake makes a whole
    /// burst due at once (50 µs period vs millisecond wake lateness on one
    /// core), and shedding that burst on first failure counted timer
    /// granularity as saturation. Past the bound only the expired slots
    /// are dropped and counted, arithmetically and in one step — never one
    /// synchronous iteration per missed slot, which at 1M RPS turns a
    /// one-second backlog into a million permit attempts on the scheduler
    /// task itself. Younger due slots then retry the acquire. The bound
    /// is rechecked after every acquire (try or waited) against a fresh
    /// clock, so no path dispatches a slot scheduled earlier than
    /// `now - PERMIT_WAIT_MAX_LATENESS` (ADR-0008). An expiry at or past
    /// `end_time` sheds every remaining slot before `end_time` and exits:
    /// the tail has no next park to wait for.
    async fn dispatch_due_requests(
        &self,
        next_request_time: &mut Instant,
        period: Duration,
        cancel: &CancellationToken,
        end_time: Instant,
    ) {
        let mut now = Instant::now();
        while *next_request_time <= now && *next_request_time < end_time {
            if cancel.is_cancelled() {
                return;
            }
            match self.permits.clone().try_acquire_owned() {
                Ok(permit) => {
                    // A late wake can hand this branch a burst whose oldest
                    // slots are already past the bound (the 1 s slip check
                    // in `absorb_schedule_slip` does not resync them):
                    // shed those before spawning anything (ADR-0008).
                    now = Instant::now();
                    self.shed_slots_past_bound(next_request_time, period, end_time, now);
                    if *next_request_time > now || *next_request_time >= end_time {
                        return;
                    }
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
                    // The timer bounds the park; the bound is then enforced
                    // again after the acquire against a fresh clock, which
                    // also covers a park the biased select resolves late.
                    let bound_deadline = next_request_time
                        .checked_add(PERMIT_WAIT_MAX_LATENESS)
                        .unwrap_or(end_time)
                        .min(end_time);
                    match self
                        .await_permit_recycle(bound_deadline, cancel, end_time)
                        .await
                    {
                        PermitWait::Acquired(permit) => {
                            now = Instant::now();
                            if *next_request_time >= end_time || cancel.is_cancelled() {
                                return;
                            }
                            // Enforce the bound on this path too: the
                            // biased select polls acquire before the
                            // expiry sleep, so a scheduler stalled past
                            // the deadline still lands here with a permit
                            // for a past-bound slot. Shed those slots
                            // arithmetically; dispatch only within bound.
                            // The acquired permit is released unused when
                            // no due slot remains within the bound.
                            self.shed_slots_past_bound(next_request_time, period, end_time, now);
                            if *next_request_time > now || *next_request_time >= end_time {
                                continue;
                            }
                            self.spawn_scheduled(*next_request_time, permit, cancel.clone());
                            match next_request_time.checked_add(period) {
                                Some(next) => *next_request_time = next,
                                None => {
                                    *next_request_time = end_time;
                                    return;
                                }
                            }
                        }
                        PermitWait::Expired => {
                            now = Instant::now();
                            if now >= end_time {
                                // Tail expiry: the bound deadline clamped
                                // to `end_time` can fire while tail slots
                                // are still within the bound, so the
                                // past-bound shed counts none of them and
                                // the loop would re-park on the same past
                                // deadline — a busy-spin until wall time
                                // passes slot+bound, burning the core the
                                // permit holders need to finish. The run
                                // is over: count every remaining slot
                                // before `end_time` and exit dispatch.
                                // Slots at/after `end_time` were never
                                // scheduled by this run.
                                self.shed_slots_up_to(
                                    next_request_time,
                                    period,
                                    end_time,
                                    end_time,
                                );
                                return;
                            }
                            // Shed only slots past the bound at expiry;
                            // younger due slots may still dispatch this
                            // call. Overshoot past `bound_deadline` sheds
                            // correspondingly more — the same rule the
                            // acquire path enforces.
                            let before = *next_request_time;
                            self.shed_slots_past_bound(next_request_time, period, end_time, now);
                            if *next_request_time == before {
                                // Oldest slot exactly at the bound cutoff:
                                // expiry fired at its deadline, so shed up
                                // to it. Expiry always progresses or exits.
                                self.shed_slots_up_to(
                                    next_request_time,
                                    period,
                                    bound_deadline,
                                    end_time,
                                );
                            }
                        }
                        PermitWait::Cancelled => return,
                    }
                }
            }
        }
    }

    /// Drop and count every due slot at or before `up_to`, in one
    /// arithmetic step, resuming at the first slot after it.
    fn shed_slots_up_to(
        &self,
        next_request_time: &mut Instant,
        period: Duration,
        up_to: Instant,
        end_time: Instant,
    ) {
        let count = due_slot_count(*next_request_time, up_to, period, end_time);
        if count > 0 {
            self.stats.record_scheduled_drops(count);
            *next_request_time = advance_by_slots(*next_request_time, period, count, end_time);
        }
    }

    /// Shed arithmetically every due slot scheduled earlier than
    /// `now - PERMIT_WAIT_MAX_LATENESS` (ADR-0008).
    ///
    /// Called after every acquire — try or waited — and on wait expiry,
    /// always against the caller's fresh `now`, so the bound holds even
    /// when the scheduler was stalled past its timer deadline before it
    /// could poll. Slots scheduled exactly at the cutoff are within the
    /// bound (lateness equal to it, not past it) and stay dispatchable;
    /// `due_slot_count` counts inclusively, hence the one-nanosecond
    /// step back from the cutoff.
    fn shed_slots_past_bound(
        &self,
        next_request_time: &mut Instant,
        period: Duration,
        end_time: Instant,
        now: Instant,
    ) {
        let Some(cutoff) = now.checked_sub(PERMIT_WAIT_MAX_LATENESS) else {
            return;
        };
        let Some(up_to) = cutoff.checked_sub(Duration::from_nanos(1)) else {
            return;
        };
        self.shed_slots_up_to(next_request_time, period, up_to, end_time);
    }

    /// Park until a permit recycles, `deadline` passes, or the run is
    /// cancelled. The sleep is clamped to `end_time` so a wait at the run
    /// boundary cannot outlive the schedule.
    async fn await_permit_recycle(
        &self,
        deadline: Instant,
        cancel: &CancellationToken,
        end_time: Instant,
    ) -> PermitWait {
        tokio::select! {
            biased;
            _ = cancel.cancelled() => PermitWait::Cancelled,
            permit = self.permits.clone().acquire_owned() => match permit {
                Ok(permit) => PermitWait::Acquired(permit),
                Err(_) => PermitWait::Cancelled,
            },
            _ = sleep_until(deadline.min(end_time), cancel, Duration::ZERO) => PermitWait::Expired,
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
