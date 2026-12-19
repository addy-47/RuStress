use std::time::Duration;

use crate::core::config::Config;

/// Calculate the current target RPS at a given elapsed time.
///
/// When `cfg.stages` is non-empty, linearly interpolates from the previous
/// stage's target (starting at `0.0` at `t = 0`) to each stage's `target`
/// over its `duration_secs`. Otherwise uses the classic linear ramp profile:
/// - Ramp-up: linearly increases from 0 to `target_rps`
/// - Steady state: constant `target_rps`
/// - Ramp-down: linearly decreases from `target_rps` to 0
pub fn current_rps(cfg: &Config, elapsed_secs: f64) -> f64 {
    if !cfg.stages.is_empty() {
        return stages_rps(&cfg.stages, elapsed_secs);
    }

    let total_ramp_secs = cfg.ramp_up_secs as f64;

    // Ramp-up phase
    if elapsed_secs < total_ramp_secs {
        if cfg.ramp_up_secs == 0 {
            return cfg.target_rps as f64;
        }
        return cfg.target_rps as f64 * (elapsed_secs / total_ramp_secs);
    }

    // Steady state
    let steady_end = cfg.ramp_up_secs.saturating_add(cfg.steady_dur_secs) as f64;
    if steady_end == 0.0 {
        // No steady phase, go to ramp-down
    } else if elapsed_secs < steady_end {
        return cfg.target_rps as f64;
    }

    // Ramp-down phase
    let total_dur = cfg
        .ramp_up_secs
        .saturating_add(cfg.steady_dur_secs)
        .saturating_add(cfg.ramp_down_secs) as f64;
    if elapsed_secs < total_dur {
        if cfg.ramp_down_secs == 0 {
            return 0.0;
        }
        let remaining = total_dur - elapsed_secs;
        return cfg.target_rps as f64 * (remaining / cfg.ramp_down_secs as f64);
    }

    // After test duration
    0.0
}

/// Pure multi-stage ramp evaluator (`target_at(elapsed) -> f64`).
fn stages_rps(stages: &[crate::core::config::Stage], elapsed_secs: f64) -> f64 {
    if elapsed_secs < 0.0 {
        return 0.0;
    }
    let mut cursor = 0.0_f64;
    let mut prev_target = 0.0_f64;
    for stage in stages {
        let dur = stage.duration_secs as f64;
        let next_target = stage.target as f64;
        let end = cursor + dur;
        if elapsed_secs < end {
            if dur <= 0.0 {
                return next_target;
            }
            let frac = ((elapsed_secs - cursor) / dur).clamp(0.0, 1.0);
            return prev_target + (next_target - prev_target) * frac;
        }
        cursor = end;
        prev_target = next_target;
    }
    0.0
}

/// Whether `elapsed` falls in a time-varying ramp phase where scheduler sleeps
/// must stay sliced (≤ 50 ms) to track the changing target rate. Flat plateau
/// stages (`prev_target == next_target`) return `false`.
pub fn in_ramp(cfg: &Config, elapsed: Duration) -> bool {
    if !cfg.stages.is_empty() {
        let elapsed_secs = elapsed.as_secs_f64();
        let mut cursor = 0.0_f64;
        let mut prev_target = 0u32;
        for stage in &cfg.stages {
            let end = cursor + stage.duration_secs as f64;
            if elapsed_secs < end {
                return prev_target != stage.target;
            }
            cursor = end;
            prev_target = stage.target;
        }
        return false;
    }
    let ramp_up = Duration::from_secs(cfg.ramp_up_secs);
    if cfg.ramp_up_secs > 0 && elapsed < ramp_up {
        return true;
    }
    let steady_end = ramp_up.saturating_add(Duration::from_secs(cfg.steady_dur_secs));
    cfg.ramp_down_secs > 0 && elapsed >= steady_end && elapsed < cfg.total_duration()
}

/// Active virtual users at `elapsed` in closed-loop mode.
///
/// Before ramp-down the whole pool is active. During ramp-down the pool thins
/// linearly from `num_users` to zero at the end of the run, so a closed-loop
/// run observes the same ramp shape as its open-loop target instead of holding
/// full concurrency until the deadline. A VU retires at its loop head, so an
/// iteration already in flight always finishes cleanly.
pub fn current_users(cfg: &Config, elapsed: Duration) -> u32 {
    if cfg.num_users == 0 || cfg.ramp_down_secs == 0 {
        return cfg.num_users;
    }
    let ramp_down_start = Duration::from_secs(cfg.ramp_up_secs.saturating_add(cfg.steady_dur_secs));
    if elapsed <= ramp_down_start {
        return cfg.num_users;
    }
    let into_ramp_down = elapsed.saturating_sub(ramp_down_start).as_secs_f64();
    let ramp_down = cfg.ramp_down_secs as f64;
    if into_ramp_down >= ramp_down {
        return 0;
    }
    let active = (cfg.num_users as f64) * (1.0 - into_ramp_down / ramp_down);
    active.floor().max(0.0) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(ramp_up: u64, steady: u64, ramp_down: u64, target: u32) -> Config {
        Config {
            url: "http://localhost".into(),
            target_rps: target,
            ramp_up_secs: ramp_up,
            steady_dur_secs: steady,
            ramp_down_secs: ramp_down,
            ..Default::default()
        }
    }

    #[test]
    fn test_no_ramp_immediate_full_rps() {
        let c = cfg(0, 10, 0, 100);
        assert_eq!(current_rps(&c, 0.0), 100.0);
        assert_eq!(current_rps(&c, 5.0), 100.0);
        assert_eq!(current_rps(&c, 9.9), 100.0);
    }

    #[test]
    fn test_ramp_up_linear() {
        let c = cfg(10, 10, 0, 100);
        let eps = 0.1;
        assert!((current_rps(&c, 5.0) - 50.0).abs() < eps);
        assert!((current_rps(&c, 10.0) - 100.0).abs() < eps);
    }

    #[test]
    fn test_steady_state() {
        let c = cfg(5, 20, 5, 200);
        assert_eq!(current_rps(&c, 5.0), 200.0);
        assert_eq!(current_rps(&c, 15.0), 200.0);
        assert_eq!(current_rps(&c, 24.9), 200.0);
    }

    #[test]
    fn test_ramp_down_linear() {
        let c = cfg(0, 10, 10, 100);
        let eps = 0.1;
        assert!((current_rps(&c, 15.0) - 50.0).abs() < eps);
        assert!(current_rps(&c, 19.9) < 10.0);
        assert_eq!(current_rps(&c, 20.0), 0.0);
    }

    #[test]
    fn test_full_ramp_profile() {
        let c = cfg(10, 20, 10, 100);
        let eps = 0.5;
        // Start: 0
        assert!(current_rps(&c, 0.0) < 1.0);
        // Mid ramp-up
        assert!((current_rps(&c, 5.0) - 50.0).abs() < eps);
        // Steady
        assert!((current_rps(&c, 15.0) - 100.0).abs() < eps);
        // Ramp-down
        assert!((current_rps(&c, 35.0) - 50.0).abs() < eps);
        // End
        assert_eq!(current_rps(&c, 40.0), 0.0);
        // Past end
        assert_eq!(current_rps(&c, 50.0), 0.0);
    }

    #[test]
    fn ramp_up_ends_exactly_at_the_full_rate() {
        let c = cfg(10, 5, 0, 100);
        assert!(
            (current_rps(&c, 9.999) - 99.99).abs() < 0.01,
            "the last instant of ramp-up must still be ramping"
        );
        assert_eq!(
            current_rps(&c, 10.0),
            100.0,
            "the instant ramp-up ends must already be the full rate"
        );
    }

    #[test]
    fn steady_ends_exactly_at_the_start_of_ramp_down() {
        let c = cfg(0, 10, 10, 100);
        assert_eq!(current_rps(&c, 9.999), 100.0);
        assert!(
            (current_rps(&c, 10.0) - 100.0).abs() < 0.01,
            "ramp-down must start from the full rate, not from zero"
        );
        assert!(
            (current_rps(&c, 10.001) - 99.999).abs() < 0.01,
            "the first instant past steady must have begun to decline"
        );
    }

    #[test]
    fn no_ramp_down_means_the_rate_stops_at_the_end_of_steady() {
        let c = cfg(5, 5, 0, 100);
        assert_eq!(
            current_rps(&c, 10.0),
            0.0,
            "with no ramp-down configured the generator must stop, not hold the \
             full rate until the caller notices"
        );
        assert_eq!(current_rps(&c, 11.0), 0.0);
    }

    #[test]
    fn a_run_with_no_steady_phase_ramps_straight_down_from_the_full_rate() {
        let c = cfg(0, 0, 10, 100);
        assert_eq!(current_rps(&c, 0.0), 100.0);
        assert!((current_rps(&c, 5.0) - 50.0).abs() < 0.1);
        assert_eq!(current_rps(&c, 10.0), 0.0);
    }

    #[test]
    fn ramp_up_with_no_steady_phase_still_reaches_the_full_rate() {
        let c = cfg(10, 0, 10, 100);
        assert!((current_rps(&c, 10.0) - 100.0).abs() < 0.1);
        assert!((current_rps(&c, 15.0) - 50.0).abs() < 0.1);
        assert_eq!(current_rps(&c, 20.0), 0.0);
    }

    #[test]
    fn multi_stage_profile_interpolates_between_targets() {
        use crate::core::config::Stage;
        let c = Config {
            url: "http://localhost".into(),
            stages: vec![
                Stage {
                    duration_secs: 10,
                    target: 100,
                },
                Stage {
                    duration_secs: 20,
                    target: 100,
                },
                Stage {
                    duration_secs: 10,
                    target: 0,
                },
            ],
            ..Default::default()
        };
        assert_eq!(c.total_duration(), Duration::from_secs(40));
        assert!((current_rps(&c, 0.0) - 0.0).abs() < 0.01);
        assert!((current_rps(&c, 5.0) - 50.0).abs() < 0.01);
        assert!((current_rps(&c, 10.0) - 100.0).abs() < 0.01);
        assert!((current_rps(&c, 20.0) - 100.0).abs() < 0.01);
        assert!((current_rps(&c, 35.0) - 50.0).abs() < 0.01);
        assert_eq!(current_rps(&c, 40.0), 0.0);
        assert!(in_ramp(&c, Duration::from_secs(5)));
        assert!(!in_ramp(&c, Duration::from_secs(15)));
        assert!(in_ramp(&c, Duration::from_secs(35)));
        assert!(!in_ramp(&c, Duration::from_secs(40)));
    }

    fn users_cfg(ramp_up: u64, steady: u64, ramp_down: u64, users: u32) -> Config {
        Config {
            url: "http://localhost".into(),
            mode: crate::core::config::Mode::Users,
            num_users: users,
            ramp_up_secs: ramp_up,
            steady_dur_secs: steady,
            ramp_down_secs: ramp_down,
            ..Default::default()
        }
    }

    #[test]
    fn users_thin_linearly_during_ramp_down() {
        let c = users_cfg(0, 10, 10, 20);
        assert_eq!(current_users(&c, Duration::from_secs(0)), 20);
        assert_eq!(
            current_users(&c, Duration::from_secs(10)),
            20,
            "ramp-down starts from the full pool"
        );
        assert_eq!(current_users(&c, Duration::from_secs(15)), 10);
        assert_eq!(current_users(&c, Duration::from_millis(17_500)), 5);
        assert_eq!(
            current_users(&c, Duration::from_secs(20)),
            0,
            "the pool reaches zero exactly at the end of the run"
        );
    }

    #[test]
    fn users_stay_full_without_ramp_down() {
        let c = users_cfg(0, 10, 0, 20);
        assert_eq!(current_users(&c, Duration::from_secs(10)), 20);
    }

    #[test]
    fn users_thin_only_after_ramp_up_and_steady() {
        let c = users_cfg(5, 5, 10, 20);
        assert_eq!(
            current_users(&c, Duration::from_secs(9)),
            20,
            "ramp-up and steady phases keep the whole pool"
        );
        assert_eq!(current_users(&c, Duration::from_secs(15)), 10);
    }
}
