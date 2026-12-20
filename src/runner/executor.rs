use std::time::{Duration, Instant};

use reqwest::Response;
use std::borrow::Cow;
use std::process::Stdio;

use tokio::io::AsyncReadExt;
use tokio::process::Command;
use tokio_util::sync::CancellationToken;

use crate::core::config::Config;
#[cfg(test)]
use crate::core::constants::MAX_DRAIN_CHUNK_ALLOWANCE_BYTES;
use crate::core::constants::{MAX_CAPTURED_BODY_BYTES, MAX_DRAINED_BODY_BYTES};
use crate::core::result::ExperimentResult;
use crate::runner::request::PreparedRequest;
use crate::runner::stats::RunStats;
use crate::templates::{CompiledTemplate, TemplateContext, TemplateEngine};

/// Appended to a captured body that was cut short at the capture cap, so a
/// truncated diagnostic is never mistaken for a complete one.
///
/// Re-exported from `core::constants` (the single definition site) so a report
/// consumer — or a test — can detect truncation from the constant rather than
/// by matching a string literal that will drift.
pub use crate::core::constants::TRUNCATION_MARKER;

/// Outcome of a single HTTP exchange, with body capture already bounded.
struct HttpOutcome {
    status: u16,
    bytes: u64,
    captured_body: Option<String>,
    error: Option<String>,
}

/// Execute a single HTTP request and fold the outcome into `stats`.
pub async fn execute_http(
    client: &reqwest::Client,
    prepared: &PreparedRequest,
    engine: &TemplateEngine,
    ctx: &TemplateContext,
    scheduled: Instant,
    stats: &RunStats,
    cancel: CancellationToken,
) {
    let actual_start = Instant::now();
    let queue_wait = actual_start.saturating_duration_since(scheduled);

    let request = match prepared.build(client, engine, ctx) {
        Ok(request) => request,
        Err(e) => {
            stats.record(failed_outcome(
                actual_start,
                scheduled,
                ctx,
                0,
                e.to_string(),
                None,
                stats.retains_results(),
            ));
            return;
        }
    };

    // Quit must not wait for a request timeout. On cancellation the request is
    // recorded as a failed result — admitted work is always counted — and the
    // InflightGuard releases the drain barrier immediately.
    let exchange = async {
        match request.send().await {
            Ok(response) => read_response(response).await,
            Err(e) => HttpOutcome {
                status: 0,
                bytes: 0,
                captured_body: None,
                error: Some(clean_error_msg(&e.to_string())),
            },
        }
    };
    let outcome = tokio::select! {
        _ = cancel.cancelled() => HttpOutcome {
            status: 0,
            bytes: 0,
            captured_body: None,
            error: Some("cancelled".to_string()),
        },
        outcome = exchange => outcome,
    };

    // A 2xx status alone is not a success. If the body stream failed, the
    // response was unusable, and counting it as a success lets a run report
    // 100% success against a target returning nothing but broken payloads
    // while `error_counts` disagrees with the headline number.
    let success = outcome.error.is_none() && (200..300).contains(&outcome.status);
    let finished = Instant::now();
    let retain = stats.retains_results();
    stats.record(ExperimentResult {
        timestamp: if retain {
            chrono::Utc::now()
        } else {
            chrono::DateTime::UNIX_EPOCH
        },
        latency: finished.saturating_duration_since(scheduled),
        service_time: finished.saturating_duration_since(actual_start),
        queue_wait,
        status: outcome.status,
        success,
        bytes: outcome.bytes as i64,
        user_id: if retain {
            ctx.user_id.clone().into()
        } else {
            Cow::Borrowed("")
        },
        query: if retain {
            Cow::Owned(prepared.label.clone())
        } else {
            Cow::Borrowed("")
        },
        error: outcome.error,
        response_body: outcome.captured_body,
    });
}

/// Drain a response body to EOF, counting bytes and capturing a bounded prefix.
///
/// The body is never fully materialised: bytes are counted as they stream past
/// so the throughput metric stays correct for chunked responses, which report
/// no `content-length`, and only the first [`MAX_CAPTURED_BODY_BYTES`] are
/// retained because a load generator cannot trust the size of a body from a
/// target it does not control.
///
/// Draining to EOF is deliberate up to [`MAX_DRAINED_BODY_BYTES`], so normal
/// responses keep connection reuse. Past that cap reading stops at once:
/// `bytes` stays honest to wire bytes actually read (at most
/// [`crate::core::constants::MAX_DRAIN_CHUNK_ALLOWANCE_BYTES`] past the cap for one hyper read chunk),
/// the chunk that crossed the cap is not retained, the outcome carries a
/// drain-cap failure (so `success` is false even for a 2xx status), and
/// dropping the `Response` below closes the dirty keep-alive socket instead of
/// reusing it.
async fn read_response(mut response: Response) -> HttpOutcome {
    let status = response.status().as_u16();
    let mut bytes = 0u64;
    let capture_enabled = status >= 400;
    // Lazy error-body capture: clean < 400 responses never allocate a 2 KiB
    // capture buffer or copy chunks into it.
    let mut captured: Vec<u8> = Vec::new();
    let mut truncated = false;
    let mut drain_cap_hit = false;
    let mut stream_error = None;

    loop {
        match response.chunk().await {
            Ok(Some(chunk)) => {
                bytes += chunk.len() as u64;
                if bytes > MAX_DRAINED_BODY_BYTES {
                    // Stop now and retain nothing from this chunk. `bytes`
                    // remains honest to the wire bytes actually read.
                    truncated = true;
                    drain_cap_hit = true;
                    stream_error = Some(format!(
                        "response body exceeded drain cap MAX_DRAINED_BODY_BYTES ({MAX_DRAINED_BODY_BYTES} bytes)"
                    ));
                    break;
                }
                if capture_enabled {
                    if captured.len() < MAX_CAPTURED_BODY_BYTES {
                        let room = MAX_CAPTURED_BODY_BYTES - captured.len();
                        let take = room.min(chunk.len());
                        captured.extend_from_slice(&chunk[..take]);
                        if take < chunk.len() {
                            truncated = true;
                        }
                    } else {
                        truncated = true;
                    }
                }
            }
            Ok(None) => break,
            Err(e) => {
                stream_error = Some(clean_error_msg(&e.to_string()));
                break;
            }
        }
    }
    // Past the drain cap this drops the unread body and closes the socket;
    // at EOF it returns the drained connection to the pool for reuse.
    drop(response);

    let captured_body = if !captured.is_empty() && (capture_enabled || stream_error.is_some()) {
        let mut text = String::from_utf8_lossy(&captured).into_owned();
        if truncated {
            text.push_str(TRUNCATION_MARKER);
        }
        Some(text)
    } else if stream_error.is_some() {
        if drain_cap_hit {
            Some(format!(
                "[body omitted on status {status}: exceeded drain cap {MAX_DRAINED_BODY_BYTES} bytes]{TRUNCATION_MARKER}"
            ))
        } else {
            Some(format!(
                "[body not buffered on status {status}]{TRUNCATION_MARKER}"
            ))
        }
    } else {
        None
    };

    HttpOutcome {
        status,
        bytes,
        captured_body,
        error: stream_error,
    }
}

/// Execute a single shell command via `sh -c` and fold the outcome into `stats`.
///
/// `script_template` is the command compiled once at engine construction
/// (`Some` only when the command contains a directive); per request it is
/// rendered on the owning engine, never recompiled. A bad script template
/// therefore fails engine construction, not the first request.
pub async fn execute_script(
    cfg: &Config,
    engine: &TemplateEngine,
    script_template: Option<&CompiledTemplate>,
    ctx: &TemplateContext,
    scheduled: Instant,
    stats: &RunStats,
    cancel: CancellationToken,
) {
    let actual_start = Instant::now();
    let queue_wait = actual_start.saturating_duration_since(scheduled);

    let raw = cfg.command.as_deref().unwrap_or_default();
    // A render error must fail the request. Falling back to the raw text would
    // hand an unrendered `{{ ... }}` string to `sh -c` and could run a command
    // the user never asked for, with no error recorded.
    let command = match script_template {
        Some(template) => match template.render(engine, ctx) {
            Ok(rendered) => rendered,
            Err(e) => {
                record_script_failure(
                    stats,
                    actual_start,
                    scheduled,
                    ctx,
                    format!("template render failed: {e}"),
                );
                return;
            }
        },
        None => raw.to_string(),
    };

    // A script has the same whole-request timeout as an HTTP exchange. Without
    // it a `sleep infinity` child keeps the drain barrier — and the terminal —
    // alive forever.
    let timed = tokio::time::timeout(
        Duration::from_secs(cfg.timeout_secs),
        run_script_capped(&command),
    );
    let output = tokio::select! {
        _ = cancel.cancelled() => {
            record_script_failure(stats, actual_start, scheduled, ctx, "cancelled".to_string());
            return;
        }
        result = timed => match result {
            Ok(Ok(output)) => output,
            Ok(Err(e)) => {
                record_script_failure(stats, actual_start, scheduled, ctx, e.to_string());
                return;
            }
            Err(_) => {
                record_script_failure(stats, actual_start, scheduled, ctx, "script timed out".to_string());
                return;
            }
        },
    };

    let success = output.success;
    let status = if success {
        200
    } else {
        output.code.unwrap_or(500) as u16
    };
    let error = (!success).then(|| clean_error_msg(&output.stderr));
    // `run_script_capped` already applied the single byte-capped truncation;
    // re-truncating here sliced the marker off a full-cap capture.
    let captured = (!success)
        .then(|| output.stderr.clone())
        .filter(|s| !s.is_empty());

    let retain = stats.retains_results();
    let finished = Instant::now();
    stats.record(ExperimentResult {
        timestamp: if retain {
            chrono::Utc::now()
        } else {
            chrono::DateTime::UNIX_EPOCH
        },
        latency: finished.saturating_duration_since(scheduled),
        service_time: finished.saturating_duration_since(actual_start),
        queue_wait,
        status,
        success,
        bytes: output.stdout_bytes as i64,
        user_id: if retain {
            ctx.user_id.clone().into()
        } else {
            Cow::Borrowed("")
        },
        query: if retain {
            Cow::Borrowed("script")
        } else {
            Cow::Borrowed("")
        },
        error,
        response_body: captured,
    });
}

/// Captured script result, with stdout counted but only stderr retained.
struct ScriptOutput {
    /// Total bytes the script wrote to stdout, counted as it streamed.
    stdout_bytes: u64,
    /// Exit status code, or 128 when the process was signalled.
    code: Option<i32>,
    /// Whether the process exited successfully.
    success: bool,
    /// Captured stderr, truncated to the capture cap.
    stderr: String,
}

/// Run `sh -c command`, counting stdout without retaining it.
///
/// `Command::output()` buffers *both* streams to EOF, so a script that prints
/// without bound exhausts host memory for as long as it runs. A target's
/// response body is attacker-controlled; a script's output is the same class of
/// input and gets the same treatment. stdout is drained and counted but
/// discarded -- only its length is a measurement, which is exactly the same
/// reasoning the HTTP path uses for a response body -- and stderr is retained
/// up to the capture cap so a failure still carries a diagnosable message.
async fn run_script_capped(command: &str) -> std::io::Result<ScriptOutput> {
    let mut child = Command::new("sh")
        .arg("-c")
        .arg(command)
        // Dropping the future on cancellation or timeout must kill the child,
        // otherwise it survives as an orphan and keeps the pipe open.
        .kill_on_drop(true)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;

    let mut stdout = child
        .stdout
        .take()
        .ok_or_else(|| std::io::Error::other("script stdout was not piped"))?;
    let mut stderr = child
        .stderr
        .take()
        .ok_or_else(|| std::io::Error::other("script stderr was not piped"))?;

    // Drain both pipes inline, in this future: dropping the future on
    // timeout/cancel cancels both readers with it. A detached spawn here
    // outlived the request whenever a grandchild kept the pipe open.
    let stdout_fut = async move {
        let mut buf = [0u8; 8 * 1024];
        let mut total = 0u64;
        loop {
            match stdout.read(&mut buf).await {
                Ok(0) => break,
                Ok(n) => total += n as u64,
                Err(e) => {
                    tracing::warn!("script stdout read failed: {e}");
                    break;
                }
            }
        }
        total
    };

    let stderr_fut = async move {
        let mut retained: Vec<u8> = Vec::new();
        let mut truncated = false;
        let mut stderr_buf = [0u8; 8 * 1024];
        loop {
            match stderr.read(&mut stderr_buf).await {
                Ok(0) => break,
                Ok(n) => {
                    if retained.len() < MAX_CAPTURED_BODY_BYTES {
                        let room = MAX_CAPTURED_BODY_BYTES - retained.len();
                        let take = room.min(n);
                        retained.extend_from_slice(&stderr_buf[..take]);
                        if take < n {
                            truncated = true;
                        }
                    } else {
                        truncated = true;
                    }
                }
                Err(e) => {
                    tracing::warn!("script stderr read failed: {e}");
                    break;
                }
            }
        }
        (retained, truncated)
    };

    let (stdout_bytes, (retained, truncated)) = tokio::join!(stdout_fut, stderr_fut);
    let status = child.wait().await?;

    let stderr = truncate_capture(&String::from_utf8_lossy(&retained), truncated);

    Ok(ScriptOutput {
        stdout_bytes,
        code: status.code(),
        success: status.success(),
        stderr,
    })
}

/// Record a script that failed before a usable exit status was produced.
fn record_script_failure(
    stats: &RunStats,
    actual_start: Instant,
    scheduled: Instant,
    ctx: &TemplateContext,
    reason: String,
) {
    stats.record(failed_outcome(
        actual_start,
        scheduled,
        ctx,
        0,
        reason,
        Some("shell".to_string()),
        stats.retains_results(),
    ));
}

/// Build a failed result for a request that never reached the wire.
fn failed_outcome(
    actual_start: Instant,
    scheduled: Instant,
    ctx: &TemplateContext,
    status: u16,
    error: String,
    query: Option<String>,
    retain: bool,
) -> ExperimentResult {
    let finished = Instant::now();
    ExperimentResult {
        timestamp: if retain {
            chrono::Utc::now()
        } else {
            chrono::DateTime::UNIX_EPOCH
        },
        latency: finished.saturating_duration_since(scheduled),
        service_time: finished.saturating_duration_since(actual_start),
        queue_wait: actual_start.saturating_duration_since(scheduled),
        status,
        success: false,
        bytes: 0,
        user_id: if retain {
            ctx.user_id.clone().into()
        } else {
            Cow::Borrowed("")
        },
        query: if retain {
            Cow::Owned(query.unwrap_or_else(|| "custom".to_string()))
        } else {
            Cow::Borrowed("")
        },
        error: Some(error),
        response_body: None,
    }
}

/// Bound a diagnostic string to the capture cap in bytes, without splitting
/// a character, and append the marker when the caller already truncated the
/// stream or this cut removes bytes. This is the one truncation applied to
/// script stderr, inside `run_script_capped`.
fn truncate_capture(text: &str, truncated: bool) -> String {
    let mut end = text.len().min(MAX_CAPTURED_BODY_BYTES);
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    let mut capped = text[..end].to_string();
    if truncated || end < text.len() {
        capped.push_str(TRUNCATION_MARKER);
    }
    capped
}

/// Strip redundant transport prefixes from a reqwest error message.
fn clean_error_msg(message: &str) -> String {
    let interesting =
        message.contains("dial") || message.contains("timeout") || message.contains("connect");
    if interesting && let Some(idx) = message.rfind(": ") {
        return message[idx + 2..].to_string();
    }
    message.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_error_msg_strips_transport_prefix() {
        assert_eq!(
            clean_error_msg("error sending request for url (http://x/): connection refused"),
            "connection refused"
        );
    }

    #[test]
    fn clean_error_msg_preserves_uninteresting_message() {
        let msg = "builder error: invalid header";
        assert_eq!(clean_error_msg(msg), msg);
    }

    #[test]
    fn truncate_capture_bounds_length() {
        let huge = "a".repeat(MAX_CAPTURED_BODY_BYTES * 4);
        let capped = truncate_capture(&huge, false);
        let retained = capped
            .strip_suffix(TRUNCATION_MARKER)
            .expect("a cut capture must carry the marker");
        assert_eq!(retained.len(), MAX_CAPTURED_BODY_BYTES);
    }

    #[test]
    fn truncate_capture_passes_short_text_through() {
        assert_eq!(truncate_capture("boom", false), "boom");
    }

    #[test]
    fn truncate_capture_marks_a_stream_truncated_capture() {
        assert_eq!(
            truncate_capture("boom", true),
            format!("boom{TRUNCATION_MARKER}")
        );
    }

    #[test]
    fn truncate_capture_respects_char_boundaries() {
        // 2,048 two-byte chars are 4,096 bytes; the byte cap retains 1,024.
        let multibyte = "é".repeat(MAX_CAPTURED_BODY_BYTES);
        let capped = truncate_capture(&multibyte, false);
        let retained = capped
            .strip_suffix(TRUNCATION_MARKER)
            .expect("a cut capture must carry the marker");
        assert_eq!(retained.len(), MAX_CAPTURED_BODY_BYTES);
        assert_eq!(retained.chars().count(), MAX_CAPTURED_BODY_BYTES / 2);
    }

    #[test]
    fn truncate_capture_at_exactly_the_cap_is_unchanged() {
        let text = "a".repeat(MAX_CAPTURED_BODY_BYTES);
        assert_eq!(
            truncate_capture(&text, false),
            text,
            "a capture of exactly the cap is complete and must pass through byte \
             for byte, marker or not"
        );
    }

    #[test]
    fn truncate_capture_never_splits_a_multibyte_character() {
        let multibyte = "é".repeat(MAX_CAPTURED_BODY_BYTES + 8);
        let capped = truncate_capture(&multibyte, false);
        let retained = capped
            .strip_suffix(TRUNCATION_MARKER)
            .expect("a cut capture must carry the marker");
        assert_eq!(retained.len(), MAX_CAPTURED_BODY_BYTES);
        assert_eq!(retained.chars().count(), MAX_CAPTURED_BODY_BYTES / 2);
        assert!(
            std::str::from_utf8(capped.as_bytes()).is_ok(),
            "a cut diagnostic must remain valid UTF-8; a split character is written \
             into a CSV and JSON report as a replacement glyph"
        );
    }

    #[test]
    fn a_truncated_capture_is_capped_in_bytes_not_chars() {
        let text = "a".repeat(MAX_CAPTURED_BODY_BYTES + 1);
        let capped = truncate_capture(&text, false);
        assert_eq!(
            capped.len(),
            MAX_CAPTURED_BODY_BYTES + TRUNCATION_MARKER.len()
        );
        assert_eq!(capped.matches(TRUNCATION_MARKER).count(), 1);
    }

    /// A script's output is untrusted input, exactly like a response body.
    /// `Command::output()` buffered it to EOF, so a script that printed without
    /// bound exhausted host memory. Real `sh`, no mock.
    #[tokio::test]
    async fn a_runaway_script_cannot_grow_the_capture() {
        let out = run_script_capped("head -c 200000 /dev/zero | tr '\\0' 'E' 1>&2; exit 1")
            .await
            .expect("script runs");

        assert!(!out.success, "exit 1 must be reported as a failure");
        assert_eq!(
            out.stderr.len(),
            MAX_CAPTURED_BODY_BYTES + TRUNCATION_MARKER.len(),
            "stderr capture must be exactly the cap plus the truncation marker"
        );
        assert!(
            out.stderr.ends_with(TRUNCATION_MARKER),
            "a truncated capture must say so explicitly"
        );
    }

    /// Read a response from a real socket server. No mock transport.
    async fn serve_router(
        router: axum::Router,
    ) -> (std::net::SocketAddr, tokio::task::JoinHandle<()>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind ephemeral port");
        let addr = listener.local_addr().expect("read bound address");
        let handle = tokio::spawn(async move {
            axum::serve(listener, router).await.unwrap_or_default();
        });
        (addr, handle)
    }

    // MUTANT: remove the drain-cap check in read_response; the over-cap case
    // becomes a success with the full body counted and this test goes red.
    #[tokio::test]
    async fn read_response_caps_draining_and_retains_only_error_captures() {
        use axum::{Router, http::StatusCode, routing::get};

        async fn at_cap() -> (StatusCode, Vec<u8>) {
            (StatusCode::OK, vec![b'x'; MAX_DRAINED_BODY_BYTES as usize])
        }
        async fn over_cap() -> (StatusCode, Vec<u8>) {
            (
                StatusCode::OK,
                vec![b'x'; MAX_DRAINED_BODY_BYTES as usize + 1],
            )
        }

        let router = Router::new()
            .route("/at-cap", get(at_cap))
            .route("/over-cap", get(over_cap));
        let (addr, handle) = serve_router(router).await;
        let client = reqwest::Client::new();

        let response = client
            .get(format!("http://{addr}/at-cap"))
            .send()
            .await
            .expect("at-cap request");
        let outcome = read_response(response).await;
        assert_eq!(outcome.status, 200);
        assert_eq!(
            outcome.bytes, MAX_DRAINED_BODY_BYTES,
            "a body of exactly the drain cap must drain in full"
        );
        assert!(
            outcome.error.is_none(),
            "exactly at the cap is not over it: {:?}",
            outcome.error
        );
        assert!(
            outcome.captured_body.is_none(),
            "a clean 200 over the capture cap must retain no body, got {:?}",
            outcome.captured_body.as_ref().map(|b| b.len())
        );

        let response = client
            .get(format!("http://{addr}/over-cap"))
            .send()
            .await
            .expect("over-cap request");
        let outcome = read_response(response).await;
        assert_eq!(outcome.status, 200);
        assert!(
            outcome.bytes > MAX_DRAINED_BODY_BYTES,
            "bytes delivered up to the crossing chunk stay counted, got {}",
            outcome.bytes
        );
        assert!(
            outcome.bytes <= MAX_DRAINED_BODY_BYTES + MAX_DRAIN_CHUNK_ALLOWANCE_BYTES,
            "honest wire bytes must stop within MAX_DRAIN_CHUNK_ALLOWANCE_BYTES ({}) past the cap ({}), got {}",
            MAX_DRAIN_CHUNK_ALLOWANCE_BYTES,
            MAX_DRAINED_BODY_BYTES,
            outcome.bytes
        );
        let error = outcome
            .error
            .expect("past the drain cap must record a failure");
        assert!(
            error.contains("drain cap"),
            "the failure must name the drain cap, got {error:?}"
        );
        let body = outcome
            .captured_body
            .expect("an over-cap capture must be retained with its marker");
        assert!(
            body.contains("exceeded drain cap"),
            "drain-cap placeholder must explain why body was omitted, got {body:?}"
        );
        assert!(body.ends_with(TRUNCATION_MARKER));

        handle.abort();
    }

    /// stdout is counted but never retained, because only its length is a
    /// measurement. Retaining it is the bug this replaced.
    #[tokio::test]
    async fn stdout_is_counted_but_not_retained() {
        let out = run_script_capped("head -c 5000 /dev/zero | tr '\\0' 'o'")
            .await
            .expect("script runs");

        assert!(out.success, "exit 0 must be reported as a success");
        assert_eq!(
            out.stdout_bytes, 5_000,
            "stdout bytes must be counted exactly"
        );
        assert!(
            out.stderr.is_empty(),
            "stderr must be empty for a clean script, got {} bytes",
            out.stderr.len()
        );
    }
}
