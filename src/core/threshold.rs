//! Pure threshold parser and evaluator for pass/fail CI gates.
//!
//! Thresholds are evaluated strictly against the authoritative post-drain
//! [`StatsSnapshot`], never the bounded retention ring.

use serde::{Deserialize, Serialize};

use crate::core::duration::parse_duration_ms;
use crate::core::snapshot::StatsSnapshot;

/// Metric targeted by a `--threshold` expression.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThresholdMetric {
    P50,
    P90,
    P95,
    P99,
    Max,
    Mean,
    QueueWait,
    Errors,
    Dropped,
    Rps,
}

impl ThresholdMetric {
    fn as_str(self) -> &'static str {
        match self {
            Self::P50 => "p50",
            Self::P90 => "p90",
            Self::P95 => "p95",
            Self::P99 => "p99",
            Self::Max => "max",
            Self::Mean => "mean",
            Self::QueueWait => "queue_wait",
            Self::Errors => "errors",
            Self::Dropped => "dropped",
            Self::Rps => "rps",
        }
    }
}

/// Comparison operator in a `--threshold` expression.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ThresholdOp {
    Lt,
    Le,
    Gt,
    Ge,
    Eq,
    Ne,
}

impl ThresholdOp {
    fn as_str(self) -> &'static str {
        match self {
            Self::Lt => "<",
            Self::Le => "<=",
            Self::Gt => ">",
            Self::Ge => ">=",
            Self::Eq => "=",
            Self::Ne => "!=",
        }
    }

    fn evaluate(self, actual: f64, target: f64) -> bool {
        match self {
            Self::Lt => actual < target,
            Self::Le => actual <= target,
            Self::Gt => actual > target,
            Self::Ge => actual >= target,
            Self::Eq => (actual - target).abs() <= f64::EPSILON * target.abs().max(1.0),
            Self::Ne => (actual - target).abs() > f64::EPSILON * target.abs().max(1.0),
        }
    }
}

/// Unit of the threshold target value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThresholdUnit {
    Ms,
    Percent,
    Count,
    Rps,
}

impl ThresholdUnit {
    fn as_str(self) -> &'static str {
        match self {
            Self::Ms => "ms",
            Self::Percent => "%",
            Self::Count => "",
            Self::Rps => "rps",
        }
    }
}

/// A parsed `--threshold <metric><op><value>` expression.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Threshold {
    pub raw: String,
    pub metric: ThresholdMetric,
    pub op: ThresholdOp,
    pub value: f64,
    pub unit: ThresholdUnit,
}

/// Result of evaluating a single [`Threshold`] against a [`StatsSnapshot`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ThresholdResult {
    pub expr: String,
    pub metric: String,
    pub op: String,
    pub actual: f64,
    pub target: f64,
    pub unit: String,
    pub passed: bool,
    pub message: String,
}

impl Threshold {
    /// Parse a threshold string such as `p95<500ms`, `errors<1%`, `dropped=0`,
    /// or `rps>=100`.
    pub fn parse(raw: &str) -> Result<Self, String> {
        let s = raw.trim();
        if s.is_empty() {
            return Err("empty threshold (expected e.g. p95<500ms, errors<1%, dropped=0)".into());
        }

        // Find the comparison operator (check two-char operators first).
        let (metric_str, op, val_str) = split_op(s).ok_or_else(|| {
            format!(
                "malformed threshold '{raw}': missing operator (<, <=, >, >=, =, !=); \
                 expected e.g. p95<500ms, errors<1%, dropped=0"
            )
        })?;

        let metric = match metric_str.trim().to_ascii_lowercase().as_str() {
            "p50" | "p50_ms" => ThresholdMetric::P50,
            "p90" | "p90_ms" => ThresholdMetric::P90,
            "p95" | "p95_ms" => ThresholdMetric::P95,
            "p99" | "p99_ms" => ThresholdMetric::P99,
            "max" | "max_ms" => ThresholdMetric::Max,
            "mean" | "mean_ms" | "avg" => ThresholdMetric::Mean,
            "queue_wait" | "queue_wait_ms" => ThresholdMetric::QueueWait,
            "errors" | "error" | "error_rate" | "fail" => ThresholdMetric::Errors,
            "dropped" | "dropped_scheduled" => ThresholdMetric::Dropped,
            "rps" => ThresholdMetric::Rps,
            other => {
                return Err(format!(
                    "malformed threshold '{raw}': unknown metric '{other}' \
                     (expected p50, p90, p95, p99, max, mean, queue_wait, errors, dropped, or rps)"
                ));
            }
        };

        let val_trimmed = val_str.trim();
        if val_trimmed.is_empty() {
            return Err(format!("malformed threshold '{raw}': missing target value"));
        }

        let (value, unit) = match metric {
            ThresholdMetric::P50
            | ThresholdMetric::P90
            | ThresholdMetric::P95
            | ThresholdMetric::P99
            | ThresholdMetric::Max
            | ThresholdMetric::Mean
            | ThresholdMetric::QueueWait => {
                let dur = parse_duration_ms(val_trimmed).map_err(|e| {
                    format!("malformed threshold '{raw}': invalid latency value ({e})")
                })?;
                (dur.as_secs_f64() * 1000.0, ThresholdUnit::Ms)
            }
            ThresholdMetric::Errors => {
                if let Some(pct) = val_trimmed.strip_suffix('%') {
                    let v = pct.trim().parse::<f64>().map_err(|_| {
                        format!("malformed threshold '{raw}': invalid percentage '{val_trimmed}'")
                    })?;
                    if !v.is_finite() || !(0.0..=100.0).contains(&v) {
                        return Err(format!(
                            "malformed threshold '{raw}': error percentage must be within 0..=100"
                        ));
                    }
                    (v, ThresholdUnit::Percent)
                } else {
                    let v = val_trimmed.parse::<f64>().map_err(|_| {
                        format!("malformed threshold '{raw}': invalid error value '{val_trimmed}'")
                    })?;
                    if !v.is_finite() || v < 0.0 {
                        return Err(format!(
                            "malformed threshold '{raw}': error count must be non-negative"
                        ));
                    }
                    (v, ThresholdUnit::Count)
                }
            }
            ThresholdMetric::Dropped => {
                let v = val_trimmed.parse::<f64>().map_err(|_| {
                    format!("malformed threshold '{raw}': invalid count '{val_trimmed}'")
                })?;
                if !v.is_finite() || v < 0.0 {
                    return Err(format!(
                        "malformed threshold '{raw}': dropped count must be non-negative"
                    ));
                }
                (v, ThresholdUnit::Count)
            }
            ThresholdMetric::Rps => {
                let v = val_trimmed.parse::<f64>().map_err(|_| {
                    format!("malformed threshold '{raw}': invalid rps value '{val_trimmed}'")
                })?;
                if !v.is_finite() || v < 0.0 {
                    return Err(format!(
                        "malformed threshold '{raw}': rps must be non-negative"
                    ));
                }
                (v, ThresholdUnit::Rps)
            }
        };

        Ok(Self {
            raw: s.to_string(),
            metric,
            op,
            value,
            unit,
        })
    }

    /// Evaluate this threshold against `snap` and the run's elapsed seconds.
    pub fn evaluate(&self, snap: &StatsSnapshot, elapsed_secs: f64) -> ThresholdResult {
        let actual = match self.metric {
            ThresholdMetric::P50 => snap.p50_service_ms,
            ThresholdMetric::P90 => snap.p90_service_ms,
            ThresholdMetric::P95 => snap.p95_service_ms,
            ThresholdMetric::P99 => snap.p99_service_ms,
            ThresholdMetric::Max => snap.max_service_ms,
            ThresholdMetric::Mean => snap.mean_service_ms,
            ThresholdMetric::QueueWait => snap.avg_queue_wait_ms,
            ThresholdMetric::Errors => match self.unit {
                ThresholdUnit::Percent => {
                    if snap.requests == 0 {
                        0.0
                    } else {
                        (snap.fail as f64 / snap.requests as f64) * 100.0
                    }
                }
                _ => snap.fail as f64,
            },
            ThresholdMetric::Dropped => snap.dropped_scheduled as f64,
            ThresholdMetric::Rps => {
                if elapsed_secs > 0.0 {
                    snap.requests as f64 / elapsed_secs
                } else {
                    0.0
                }
            }
        };

        let passed = self.op.evaluate(actual, self.value);
        let unit_s = self.unit.as_str();
        let message = if passed {
            format!(
                "PASS {}: actual {:.2}{unit_s} {} {:.2}{unit_s}",
                self.raw,
                actual,
                self.op.as_str(),
                self.value
            )
        } else {
            format!(
                "FAIL {}: actual {:.2}{unit_s} is not {} {:.2}{unit_s}",
                self.raw,
                actual,
                self.op.as_str(),
                self.value
            )
        };

        ThresholdResult {
            expr: self.raw.clone(),
            metric: self.metric.as_str().to_string(),
            op: self.op.as_str().to_string(),
            actual,
            target: self.value,
            unit: unit_s.to_string(),
            passed,
            message,
        }
    }
}

/// Evaluate all thresholds purely against `snap`.
pub fn evaluate_thresholds(
    thresholds: &[Threshold],
    snap: &StatsSnapshot,
    elapsed_secs: f64,
) -> Vec<ThresholdResult> {
    thresholds
        .iter()
        .map(|t| t.evaluate(snap, elapsed_secs))
        .collect()
}

fn split_op(s: &str) -> Option<(&str, ThresholdOp, &str)> {
    // Scan left-to-right for the first operator token.
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let two = s.get(i..i + 2);
        match two {
            Some("<=") => return Some((&s[..i], ThresholdOp::Le, &s[i + 2..])),
            Some(">=") => return Some((&s[..i], ThresholdOp::Ge, &s[i + 2..])),
            Some("!=") => return Some((&s[..i], ThresholdOp::Ne, &s[i + 2..])),
            Some("==") => return Some((&s[..i], ThresholdOp::Eq, &s[i + 2..])),
            _ => {}
        }
        match bytes[i] {
            b'<' => return Some((&s[..i], ThresholdOp::Lt, &s[i + 1..])),
            b'>' => return Some((&s[..i], ThresholdOp::Gt, &s[i + 1..])),
            b'=' => return Some((&s[..i], ThresholdOp::Eq, &s[i + 1..])),
            _ => {}
        }
        i += 1;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_snap() -> StatsSnapshot {
        StatsSnapshot {
            requests: 1000,
            success: 990,
            fail: 10,
            dropped_scheduled: 0,
            measurement_valid: true,
            p50_service_ms: 12.0,
            p90_service_ms: 40.0,
            p95_service_ms: 120.0,
            p99_service_ms: 480.0,
            max_service_ms: 900.0,
            mean_service_ms: 25.0,
            avg_queue_wait_ms: 2.0,
            ..Default::default()
        }
    }

    #[test]
    fn parses_all_supported_forms() {
        let t1 = Threshold::parse("p95<500ms").unwrap();
        assert_eq!(t1.metric, ThresholdMetric::P95);
        assert_eq!(t1.op, ThresholdOp::Lt);
        assert_eq!(t1.value, 500.0);
        assert_eq!(t1.unit, ThresholdUnit::Ms);

        let t2 = Threshold::parse("p99 <= 1s").unwrap();
        assert_eq!(t2.metric, ThresholdMetric::P99);
        assert_eq!(t2.op, ThresholdOp::Le);
        assert_eq!(t2.value, 1000.0);

        let t3 = Threshold::parse("errors<1.5%").unwrap();
        assert_eq!(t3.metric, ThresholdMetric::Errors);
        assert_eq!(t3.unit, ThresholdUnit::Percent);
        assert_eq!(t3.value, 1.5);

        let t4 = Threshold::parse("dropped=0").unwrap();
        assert_eq!(t4.metric, ThresholdMetric::Dropped);
        assert_eq!(t4.op, ThresholdOp::Eq);
        assert_eq!(t4.value, 0.0);

        let t5 = Threshold::parse("rps>=100").unwrap();
        assert_eq!(t5.metric, ThresholdMetric::Rps);
        assert_eq!(t5.op, ThresholdOp::Ge);
        assert_eq!(t5.value, 100.0);
    }

    #[test]
    fn rejects_malformed_thresholds() {
        for bad in [
            "",
            "p95",
            "unknown<10",
            "p95<",
            "p95<badunit",
            "errors<150%",
            "dropped<-1",
            "rps<nan",
        ] {
            assert!(Threshold::parse(bad).is_err(), "should reject '{bad}'");
        }
    }

    #[test]
    fn evaluates_pass_and_breach_against_snapshot() {
        let snap = sample_snap();
        let ts = [
            Threshold::parse("p95<200ms").unwrap(),
            Threshold::parse("p99<300ms").unwrap(),
            Threshold::parse("errors<=1%").unwrap(),
            Threshold::parse("dropped=0").unwrap(),
            Threshold::parse("rps>=100").unwrap(),
        ];
        let results = evaluate_thresholds(&ts, &snap, 5.0);
        assert!(results[0].passed);
        assert!(!results[1].passed);
        assert!(results[2].passed);
        assert!(results[3].passed);
        assert!(results[4].passed); // 1000 / 5 = 200 rps
    }

    #[test]
    fn zero_requests_yields_zero_error_rate() {
        let snap = StatsSnapshot::default();
        let t = Threshold::parse("errors<1%").unwrap();
        assert!(t.evaluate(&snap, 1.0).passed);
    }
}
