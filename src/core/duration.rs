//! Pure Go-style duration parser.
//!
//! Accepts compound duration strings such as `30s`, `2m`, `1h30m`, `500ms`,
//! `1h2m3s500ms`, and `0`. Bare numbers without a unit are interpreted as
//! seconds ([`parse_duration_secs`]) or milliseconds ([`parse_duration_ms`])
//! for backwards compatibility with pre-0.2 CLI flags.

use std::time::Duration;

const EXPECTED_FORMS: &str = "expected a duration like 500ms, 30s, 2m, 1h30m, or a bare number";

/// Parse a Go-style duration string, treating a bare number as **seconds**.
///
/// Rejects empty strings, negative values, unknown units, trailing garbage,
/// and arithmetic overflow.
pub fn parse_duration_secs(raw: &str) -> Result<Duration, String> {
    parse_duration(raw, BareUnit::Seconds)
}

/// Parse a Go-style duration string, treating a bare number as **milliseconds**.
///
/// Used for `--think-time`, which historically accepted bare milliseconds.
pub fn parse_duration_ms(raw: &str) -> Result<Duration, String> {
    parse_duration(raw, BareUnit::Milliseconds)
}

#[derive(Clone, Copy)]
enum BareUnit {
    Seconds,
    Milliseconds,
}

fn parse_duration(raw: &str, bare: BareUnit) -> Result<Duration, String> {
    let s = raw.trim();
    if s.is_empty() {
        return Err(format!("empty duration ({EXPECTED_FORMS})"));
    }
    if s.starts_with('-') {
        return Err(format!(
            "negative duration '{s}' is not allowed ({EXPECTED_FORMS})"
        ));
    }
    let s = s.strip_prefix('+').unwrap_or(s);
    if s.is_empty() {
        return Err(format!("invalid duration '{raw}' ({EXPECTED_FORMS})"));
    }

    // Fast path: bare integer with no unit suffix.
    if s.bytes().all(|b| b.is_ascii_digit()) {
        let val = s
            .parse::<u64>()
            .map_err(|_| format!("duration '{raw}' overflows ({EXPECTED_FORMS})"))?;
        return match bare {
            BareUnit::Seconds => Ok(Duration::from_secs(val)),
            BareUnit::Milliseconds => Ok(Duration::from_millis(val)),
        };
    }

    let mut rest = s;
    let mut total_nanos: u128 = 0;
    let mut parsed_any = false;

    while !rest.is_empty() {
        // Parse integer digits (and optional fractional part).
        let num_end = rest
            .bytes()
            .position(|b| !b.is_ascii_digit() && b != b'.')
            .unwrap_or(rest.len());
        if num_end == 0 {
            return Err(format!(
                "invalid duration '{raw}': unexpected '{}' ({EXPECTED_FORMS})",
                rest
            ));
        }
        let num_str = &rest[..num_end];
        rest = &rest[num_end..];

        // Parse unit letters (UTF-8 aware for 'µ').
        let unit_end = rest
            .char_indices()
            .find(|(_, c)| !c.is_alphabetic() && *c != 'µ')
            .map(|(i, _)| i)
            .unwrap_or(rest.len());
        let unit = &rest[..unit_end];
        rest = &rest[unit_end..];

        let unit_nanos: u128 = match unit {
            "ns" => 1,
            "us" | "µs" => 1_000,
            "ms" => 1_000_000,
            "s" => 1_000_000_000,
            "m" => 60 * 1_000_000_000,
            "h" => 3_600 * 1_000_000_000,
            "d" => 86_400 * 1_000_000_000,
            "" => {
                return Err(format!(
                    "invalid duration '{raw}': missing unit after '{num_str}' ({EXPECTED_FORMS})"
                ));
            }
            other => {
                return Err(format!(
                    "invalid duration '{raw}': unknown unit '{other}' ({EXPECTED_FORMS})"
                ));
            }
        };

        let component_nanos = parse_component_nanos(num_str, unit_nanos)
            .map_err(|msg| format!("invalid duration '{raw}': {msg} ({EXPECTED_FORMS})"))?;
        total_nanos = total_nanos
            .checked_add(component_nanos)
            .ok_or_else(|| format!("duration '{raw}' overflows ({EXPECTED_FORMS})"))?;
        parsed_any = true;
    }

    if !parsed_any {
        return Err(format!("invalid duration '{raw}' ({EXPECTED_FORMS})"));
    }

    let secs = u64::try_from(total_nanos / 1_000_000_000)
        .map_err(|_| format!("duration '{raw}' overflows ({EXPECTED_FORMS})"))?;
    let nanos = (total_nanos % 1_000_000_000) as u32;
    Ok(Duration::new(secs, nanos))
}

fn parse_component_nanos(num_str: &str, unit_nanos: u128) -> Result<u128, String> {
    if let Some((int_part, frac_part)) = num_str.split_once('.') {
        if frac_part.contains('.') || (int_part.is_empty() && frac_part.is_empty()) {
            return Err(format!("malformed number '{num_str}'"));
        }
        let whole: u128 = if int_part.is_empty() {
            0
        } else {
            int_part
                .parse()
                .map_err(|_| format!("number '{num_str}' overflows"))?
        };
        let mut total = whole
            .checked_mul(unit_nanos)
            .ok_or_else(|| format!("number '{num_str}' overflows"))?;
        if !frac_part.is_empty() {
            let frac_val: u128 = frac_part
                .parse()
                .map_err(|_| format!("number '{num_str}' overflows"))?;
            let scale = 10u128
                .checked_pow(frac_part.len() as u32)
                .ok_or_else(|| format!("number '{num_str}' has too many decimal digits"))?;
            let frac_nanos = frac_val
                .checked_mul(unit_nanos)
                .ok_or_else(|| format!("number '{num_str}' overflows"))?
                / scale;
            total = total
                .checked_add(frac_nanos)
                .ok_or_else(|| format!("number '{num_str}' overflows"))?;
        }
        Ok(total)
    } else {
        let whole: u128 = num_str
            .parse()
            .map_err(|_| format!("number '{num_str}' overflows"))?;
        whole
            .checked_mul(unit_nanos)
            .ok_or_else(|| format!("number '{num_str}' overflows"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_compound_and_single_durations() {
        assert_eq!(parse_duration_secs("30s").unwrap(), Duration::from_secs(30));
        assert_eq!(parse_duration_secs("2m").unwrap(), Duration::from_secs(120));
        assert_eq!(
            parse_duration_secs("1h30m").unwrap(),
            Duration::from_secs(5_400)
        );
        assert_eq!(
            parse_duration_secs("500ms").unwrap(),
            Duration::from_millis(500)
        );
        assert_eq!(
            parse_duration_secs("1h2m3s500ms").unwrap(),
            Duration::from_millis(3_723_500)
        );
        assert_eq!(
            parse_duration_secs("1.5s").unwrap(),
            Duration::from_millis(1_500)
        );
        assert_eq!(parse_duration_secs("0s").unwrap(), Duration::ZERO);
    }

    #[test]
    fn bare_numbers_respect_default_unit() {
        assert_eq!(parse_duration_secs("45").unwrap(), Duration::from_secs(45));
        assert_eq!(parse_duration_secs("0").unwrap(), Duration::ZERO);
        assert_eq!(
            parse_duration_ms("250").unwrap(),
            Duration::from_millis(250)
        );
        assert_eq!(
            parse_duration_ms("2s").unwrap(),
            Duration::from_millis(2_000)
        );
    }

    #[test]
    fn rejects_invalid_durations() {
        for bad in [
            "",
            "   ",
            "-5s",
            "10x",
            "abc",
            "5m10",
            "1.2.3s",
            "10s!",
            "999999999999999999999999999999s",
        ] {
            assert!(
                parse_duration_secs(bad).is_err(),
                "expected '{bad}' to be rejected"
            );
        }
    }

    #[test]
    fn parses_edge_case_prefixes_decimals_and_sub_ms_units() {
        assert_eq!(parse_duration_secs("+5s").unwrap(), Duration::from_secs(5));
        assert_eq!(
            parse_duration_secs(".5s").unwrap(),
            Duration::from_millis(500)
        );
        assert_eq!(parse_duration_secs("1.s").unwrap(), Duration::from_secs(1));
        assert_eq!(
            parse_duration_secs("250ns").unwrap(),
            Duration::from_nanos(250)
        );
        assert_eq!(
            parse_duration_secs("10us").unwrap(),
            Duration::from_micros(10)
        );
        assert_eq!(
            parse_duration_secs("10µs").unwrap(),
            Duration::from_micros(10)
        );
    }
}
