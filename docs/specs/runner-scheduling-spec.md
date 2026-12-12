# Runner and Scheduling Specification

> **Phase 1 target (0.1.3) — source of truth.** The block below supersedes 0.1.2 descriptions where they conflict. Locked decisions: shared async `shutdown_signal()` (ctrl_c + SIGTERM) races TUI and headless loops, exit `130` after drain; `run_rps` sleeps select on `cancelled()` (low-RPS cancellation cannot hang); `read_response` enforces `MAX_DRAINED_BODY_BYTES` (8 MiB) — exceed stops reading, records a failure, drops the socket; script path has zero `expect()` and no double truncation (marker preserved, UTF-8-safe cap); `JoinHandle` failures log via `tracing::error!`, never `let _ =`; engine holds `Arc<PreparedRequest>`, static body `bytes::Bytes`, headers pre-parsed `(HeaderName, HeaderValue)`; empty `@file` body maps to `(None, None)` with no Content-Type; one `Instant::now()` per request. Scheduling splits to `runner/scheduler.rs` in 1C/1D.


| Field | Value |
|---|---|
| Version | 0.1.2 |
| Status | Current-state (as-is) |
| Seam | Runner and scheduling (hot path) |
| Source files | `src/runner/engine.rs`, `src/runner/executor.rs`, `src/runner/client.rs`, `src/runner/ramp.rs`, `src/runner/controller.rs`, `src/runner/result_log.rs`, `src/runner/request.rs`, `src/runner/mod.rs` |
| Context files | `src/runner/stats.rs`, `src/core/config.rs`, `src/core/constants.rs`, `src/core/result.rs`, `src/templates/engine.rs` |

Code is the single source of truth (SSOT) for this document.
This document states observed behaviour only.
Flagged deviations state code behaviour against `.agents/rules/`.

## 2. Intent and Scope

### 2.1 Intent

The runner generates load in two modes.
`Mode::Rps` schedules requests on a wall-clock timeline.
`Mode::Users` runs a fixed pool of looping virtual users.
The runner executes HTTP requests and shell scripts.
The runner records one result per admitted request.
The runner counts requests that saturation prevents.
The runner stops on duration end or on a cancellation token.

### 2.2 In Scope

- Open-loop scheduling and slip handling.
- Closed-loop virtual-user looping and think time.
- Ramp maths in `ramp.rs`.
- HTTP client pool construction in `client.rs`.
- Request preparation in `request.rs`.
- HTTP and script execution in `executor.rs`.
- In-flight accounting and drain in `engine.rs` and `stats.rs`.
- Result retention in `result_log.rs`.
- Run lifecycle ownership in `controller.rs`.

### 2.3 Out of Scope

- Metrics aggregation and HDR histograms.
- `StatsSnapshot` field semantics beyond runner-populated fields.
- TUI rendering and terminal takeover.
- CLI flag parsing.
- Report file formats.
- Config validation rules except where the runner consumes them.
- Template function semantics beyond the runner render call path.

## 3. Vocabulary

**Open loop / RPS scheduling.**
Requests start at computed wall-clock times.
Completions do not gate later starts.
Saturation between schedule and start is possible.
`Mode::Rps` is the open-loop mode (`src/core/config.rs:13-22`).

**Closed loop / users.**
A fixed pool of virtual users loops.
Each virtual user starts its next iteration only after the previous iteration returns.
Think time may separate iterations.
`Mode::Users` is the closed-loop mode (`src/core/config.rs:13-22`).

**Ramp profile.**
A pure function of elapsed seconds, target RPS, and phase durations.
One linear ramp-up exists.
One steady phase exists.
One linear ramp-down exists.
The profile is `current_rps` in `src/runner/ramp.rs:9-40`.

**Drain.**
Waiting after the schedule ends until in-flight count reaches zero.
RPS mode polls with a grace bound.
Users mode joins every virtual-user handle.

**Shed / drop.**
A scheduled request does not start.
The runner increments `dropped_scheduled`.
The runner does not queue the request.
The runner does not record an `ExperimentResult` for a shed request.

**Inflight.**
Count of admitted requests not yet released.
Admission increments the count before task spawn or before execution.
`InflightGuard` drop decrements the count (`src/runner/stats.rs:116-134`).

**PreparedRequest.**
A reusable request plan built once from `Config`.
It holds the method, URL parts, body parts, and header parts.
`build` renders templated parts and returns a `reqwest` builder (`src/runner/request.rs:19-139`).

**ExperimentResult (as produced here).**
One record per admitted request that reaches a recording path.
Fields are `src/core/result.rs:7-44`.
The runner sets times, status, success, bytes, user id, query label, error, and captured body.
Section 5.10 states the values.

## 4. User Stories

**RS-1 — Open-loop run.**
An operator sets a target RPS and a duration.
The operator expects requests at the computed wall-clock rate.
The operator expects a drop count when saturation occurs.

**RS-2 — Closed-loop run.**
An operator sets a user count and a duration.
The operator expects each virtual user to loop until duration end or cancellation.
The operator may place think time between iterations.

**RS-3 — Ramp run.**
An operator sets ramp-up, steady, and ramp-down durations.
The operator expects the RPS value to follow the linear profile in §5.4.

**RS-4 — Saturation.**
An operator sets `max_concurrency` below offered need.
The operator expects shed requests to increment `dropped_scheduled`.
The operator expects no queue growth.

**RS-5 — Cancellation.**
An operator cancels the token during a run.
The operator expects scheduling and user spawning to stop.
The operator expects admitted work to record a cancelled failure or finish.
The operator expects the engine `run` call to return.

**RS-6 — Large or broken response body.**
An operator points the runner at a large or truncated body.
The operator expects streamed byte counting.
The operator expects only a bounded body prefix in the retained result.
The operator expects a mid-body error to count as failure.

**RS-7 — Library run control.**
An embedder or TUI calls `RunController::start`.
The embedder expects one run at a time.
The embedder expects `stop` to cancel and `shutdown` to join.
The embedder expects `poll` to return the newest pending snapshot.

## 5. Behaviour Rules

### 5.1 Construction

- `LoadEngine::new` MUST call `cfg.validate()` before engine construction (`src/runner/engine.rs:50-52`).
- Validation failure MUST return an `anyhow` error with all validation messages joined (`engine.rs:51`).
- `LoadEngine::new` MUST build the HTTP client through `build_client` (`engine.rs:53`).
- `LoadEngine::new` MUST create one semaphore with `cfg.max_concurrency` permits (`engine.rs:54`).
- `LoadEngine::new` MUST create one `TemplateEngine` behind `Arc` (`engine.rs:57`).
- `LoadEngine::new` MUST build one `PreparedRequest` from the config and that template engine (`engine.rs:60`).
- `LoadEngine::new` MUST create `RunStats` from the supplied snapshot channel (`engine.rs:63`).

### 5.2 Permit Before Spawn (RPS Mode)

- RPS dispatch MUST call `try_acquire_owned` before `tokio::spawn` (`engine.rs:256-259`).
- RPS dispatch MUST NOT await a permit.
- Permit failure MUST increment `dropped_scheduled` by one per due slot (`engine.rs:260`).
- Permit failure MUST NOT spawn a task.
- Permit failure MUST NOT record an `ExperimentResult`.
- The spawned task MUST hold the owned permit for its whole execution (`engine.rs:285-292`).
- `InflightGuard::admit` MUST run before spawn in RPS mode (`engine.rs:283`).
- The guard MUST move into the spawned task (`engine.rs:287`).

### 5.3 Wall-Clock Scheduling (RPS Mode)

- The loop MUST recompute `current_rps` from elapsed time each iteration (`engine.rs:208`).
- The loop MUST break on cancellation or on `start.elapsed() >= total_duration` (`engine.rs:204-206`).
- `total_duration` MUST equal ramp-up plus steady plus ramp-down (`src/core/config.rs:133-135`).
- A target RPS at or below `0.001` MUST sleep 100 ms (`engine.rs:209-212`).
- That idle branch MUST reset `next_request_time` to now (`engine.rs:211`).
- The dispatch period MUST equal `1.0 / target_rps` seconds (`engine.rs:215`).
- `sleep_until` MUST sleep only when the deadline is in the future (`engine.rs:317-322`).
- `dispatch_due_requests` MUST dispatch every slot with `next_request_time <= now` (`engine.rs:252`).
- Each due slot MUST advance `next_request_time` by one period, dispatched or dropped (`engine.rs:262`).
- Dispatch MUST stop the current burst on cancellation (`engine.rs:253-255`).

### 5.4 Schedule Slip

- Slip limit `MAX_SCHEDULE_SLIP` MUST be 1 second (`engine.rs:24`).
- Slip at or below 1 second MUST NOT resynchronise (`engine.rs:234-236`).
- Slip above 1 second MUST NOT replay the backlog (`engine.rs:231-242`).
- Slip above 1 second MUST add `behind / period` to `dropped_scheduled` (`engine.rs:238-240`).
- The skipped count MUST use integer nanosecond division (`engine.rs:238-239`).
- The skipped count MUST saturate at `u64::MAX` (`engine.rs:239`).
- Resynchronisation MUST set `next_request_time` to now (`engine.rs:241`).
- The period used for slip maths MUST be at least 1 nanosecond (`engine.rs:238`).

### 5.5 Ramp Maths (`current_rps`)

`current_rps(cfg, elapsed_secs)` is a pure function (`ramp.rs:9-40`).

- Ramp-up with `ramp_up_secs > 0` MUST return `target_rps * elapsed / ramp_up` while `elapsed < ramp_up` (`ramp.rs:13-17`).
- `ramp_up_secs == 0` MUST return full `target_rps` in the ramp-up branch (`ramp.rs:14-15`) — note: with zero ramp-up the branch condition `elapsed < 0` is false for elapsed ≥ 0, so this line is unreachable for non-negative elapsed.
- At `elapsed == ramp_up` the result MUST be full `target_rps` via steady or ramp-down start (`ramp.rs:21-35`).
- Steady phase MUST return full `target_rps` while `elapsed < ramp_up + steady` when that sum is non-zero (`ramp.rs:21-26`).
- Ramp-down MUST return `target_rps * (total - elapsed) / ramp_down` while `elapsed < total` and `ramp_down > 0` (`ramp.rs:29-35`).
- `ramp_down_secs == 0` after steady MUST return `0.0` (`ramp.rs:31-32`).
- Elapsed at or past total duration MUST return `0.0` (`ramp.rs:38-39`).
- A zero steady phase MUST pass from ramp-up peak into ramp-down (`ramp.rs:22-35`).
- `current_rps` MUST NOT read clocks, locks, or mutable state.

Conformance checks in `ramp.rs:57-162` cover no-ramp, ramp-up, steady, ramp-down, and phase boundaries.

### 5.6 Closed Loop (Users Mode)

- `run_users` MUST spawn virtual users sequentially in index order (`engine.rs:115-126`).
- Spawn delay MUST be `ramp_up_secs / num_users` seconds when ramp-up is non-zero and users exceed one (`engine.rs:134-140`).
- User zero MUST spawn with no delay (`engine.rs:119`).
- The spawn sleep MUST break the spawn loop on cancellation (`engine.rs:120-123`).
- The spawn loop MUST break before spawning when the token is cancelled (`engine.rs:116-118`).
- Each virtual user MUST receive a new UUID `user_id` (`engine.rs:154`).
- Each iteration MUST break when the token is cancelled or elapsed exceeds total duration (`engine.rs:158-160`).
- The elapsed test MUST use strict `>` against total duration (`engine.rs:158`).
- Each iteration MUST create a fresh `TemplateContext` with the same `user_id` (`engine.rs:163`).
- Each iteration MUST admit an `InflightGuard` inside the virtual-user task (`engine.rs:164`).
- Think time MUST apply after each executed iteration when `think_time_ms > 0` (`engine.rs:181-186`).
- The think-time sleep MUST break the loop on cancellation (`engine.rs:182-185`).
- `run_users` MUST await every spawned handle after the spawn loop (`engine.rs:128-130`).
- Handle await results MUST be discarded (`engine.rs:129`).
- Users mode MUST NOT acquire the `max_concurrency` semaphore.
- Users mode concurrency MUST be bounded only by `num_users` sequential loops.
- `max_concurrency` MUST still be validated in Users mode (`src/core/config.rs:168-179`).

### 5.7 Drain and Inflight Barrier

- RPS mode MUST call `await_drain` after the schedule loop (`engine.rs:221`).
- `await_drain` MUST poll `inflight_count` every 20 ms (`engine.rs:17`, `engine.rs:311`).
- `await_drain` MUST stop waiting at `DRAIN_GRACE_SECS` (30 s, `src/core/constants.rs:102`).
- Grace expiry MUST log a warning and abandon outstanding tasks (`engine.rs:304-310`).
- Abandoned RPS tasks MUST keep running detached; no handles are stored (`engine.rs:267-294`).
- Users mode MUST NOT call `await_drain`; it joins handles instead (`engine.rs:128-130`).
- `InflightGuard::admit` MUST increment before the guarded work (`stats.rs:122-127`).
- `InflightGuard` drop MUST decrement on every exit path (`stats.rs:130-134`).
- The Users-mode guard scope MUST include the think-time sleep (`engine.rs:164`, `engine.rs:181-186`).
- `RunStats::record_scheduled_drops` MUST ignore a zero count (`stats.rs:66-70`).
- `RunStats::record` MUST add to the collector before pushing to the ring (`stats.rs:78-81`).

### 5.8 Cancellation

- `LoadEngine::run` MUST pass the token to the stats ticker and to the mode loop (`engine.rs:75-81`).
- The ticker MUST publish one snapshot on cancellation and then break (`engine.rs:99-103`).
- `execute_http` MUST race the exchange against `cancel.cancelled()` (`executor.rs:74-82`).
- Cancellation in `execute_http` MUST produce status `0`, bytes `0`, error `"cancelled"` (`executor.rs:75-80`).
- `execute_script` MUST race the timed run against `cancel.cancelled()` (`executor.rs:205-221`).
- Cancellation in `execute_script` MUST record a script failure with error `"cancelled"` (`executor.rs:206-209`).
- Cancellation MUST still record exactly one result per admitted HTTP request (`executor.rs:89-101`).
- `LoadEngine::run` MUST publish a final snapshot after the mode returns (`engine.rs:86`).
- `LoadEngine::run` MUST abort the ticker task after that final publish (`engine.rs:87`).

### 5.9 Client Pool Construction

`build_client` is in `src/runner/client.rs:40-61`.

- Overall timeout MUST be `cfg.timeout_secs` when non-zero (`client.rs:41-45`).
- Overall timeout MUST fall back to `DEFAULT_TIMEOUT_SECS` (30 s, `constants.rs:77`) when zero (`client.rs:44`).
- `pool_max_idle_per_host` MUST derive from `cfg.pool_max_idle_per_host` only (`client.rs:47`).
- The idle value MUST be raised to at least 1 (`client.rs:47`).
- The idle value MUST be clamped to `MAX_IDLE_CONNS_PER_HOST` (2,000, `constants.rs:157`) (`client.rs:51`).
- Idle pool sizing MUST NOT derive from `max_concurrency` (`client.rs:12-24`).
- No code in `build_client` MUST set `max_idle` total or connections-per-host limits.
- `MAX_IDLE_CONNS` and `MAX_CONNS_PER_HOST` MUST remain unused by the runner (`constants.rs:160-163`).
- Idle timeout MUST be `cfg.pool_idle_timeout_secs` seconds (`client.rs:48`, `client.rs:52`).
- TCP keepalive MUST be a hard-coded 60 seconds (`client.rs:53`).
- Connect timeout MUST be `min(overall_timeout, 10 s)` (`client.rs:55`).
- Certificate verification MUST be disabled unconditionally (`client.rs:56`).
- Gzip MUST be enabled (`client.rs:57`).
- Brotli MUST be enabled (`client.rs:58`).
- Redirect policy MUST NOT be set in `build_client` (reqwest default applies).
- Builder failure MUST map to an `anyhow` error prefixed `failed to build HTTP client` (`client.rs:60`).

### 5.10 Executor: HTTP

- `execute_http` MUST set `actual_start` at entry (`executor.rs:42`).
- `queue_wait` MUST equal `actual_start - scheduled`, saturating at zero (`executor.rs:43`).
- Build failure MUST record a failed result with status `0` and bytes `0`, then return (`executor.rs:47-57`).
- `read_response` MUST loop on `response.chunk().await` (`executor.rs:123-144`).
- Byte counting MUST sum streamed chunk lengths (`executor.rs:126`).
- Byte counting MUST NOT use `content_length()`.
- Capture MUST retain at most `MAX_CAPTURED_BODY_BYTES` (2,048 bytes, `constants.rs:17`) bytes (`executor.rs:127-136`).
- Capture overflow MUST set the truncated flag (`executor.rs:131-136`).
- `read_response` MUST drain to EOF or stream error; it MUST NOT stop at a byte cap (`executor.rs:123-144`).
- `MAX_DRAINED_BODY_BYTES` MUST NOT be enforced in the runner (`constants.rs:20`; used only in `src/dummy/server.rs:143-148`).
- A mid-body stream error MUST set `HttpOutcome.error` and stop the loop (`executor.rs:139-142`).
- Streamed bytes delivered before the error MUST remain counted (`executor.rs:126`, `executor.rs:158`).
- `captured_body` MUST be `Some` only when `status >= 400` and capture is non-empty (`executor.rs:146`).
- Truncated capture for status ≥ 400 MUST append `TRUNCATION_MARKER` (`executor.rs:148-150`).
- `TRUNCATION_MARKER` MUST equal `"\n...[truncated]"` (`executor.rs:22`).
- Capture MUST decode with `String::from_utf8_lossy` (`executor.rs:147`).
- Success MUST equal `error.is_none() && (200..300).contains(&status)` (`executor.rs:88`).
- A 2xx response with a body error MUST record `success = false` (`executor.rs:88`).
- A non-2xx response with no error MUST record `success = false` (`executor.rs:88`).
- `latency` MUST equal now minus `scheduled` at record time (`executor.rs:91`).
- `service_time` MUST equal now minus `actual_start` at record time (`executor.rs:92`).
- `query` for HTTP results MUST equal `prepared.label` (`executor.rs:98`).
- Transport send error MUST produce status `0`, bytes `0`, no body, and a cleaned error string (`executor.rs:66-71`).
- `clean_error_msg` MUST strip after the last `": "` only when the message contains `dial`, `timeout`, or `connect` (`executor.rs:390-397`).

### 5.11 Executor: Script

- Script mode MUST trigger when `cfg.command.is_some()`, in both engine modes (`engine.rs:166`, `engine.rs:288`).
- The raw command MUST default to `""` when absent (`executor.rs:176`).
- A command containing `"{{"` MUST render through `engine.execute_str` per request (`executor.rs:180-196`).
- Render failure MUST record a script failure and MUST NOT run the raw text (`executor.rs:183-193`).
- A command without `"{{"` MUST run verbatim (`executor.rs:194-196`).
- Execution MUST wrap `run_script_capped` in `tokio::time::timeout(cfg.timeout_secs)` (`executor.rs:201-204`).
- Timeout MUST record error `"script timed out"` (`executor.rs:216-219`).
- Spawn or IO failure MUST record the error string as a script failure (`executor.rs:212-215`).
- The child MUST use `sh -c` with `kill_on_drop(true)` (`executor.rs:271-280`).
- Stdin MUST be `Stdio::null()` (`executor.rs:277`).
- Stdout MUST be drained in a spawned task and counted, not retained (`executor.rs:285-299`).
- Stderr MUST be retained up to `MAX_CAPTURED_BODY_BYTES` bytes (`executor.rs:304-324`).
- Stderr truncation MUST append `TRUNCATION_MARKER` inside `run_script_capped` (`executor.rs:329-332`).
- `execute_script` MUST then pass stderr through `truncate_capture` (`executor.rs:230-232`).
- `truncate_capture` MUST take at most 2,048 **chars**, not bytes (`executor.rs:385-387`).
- Success MUST be the child exit success flag (`executor.rs:223`).
- Success status MUST be `200` (`executor.rs:224-225`).
- Failure status MUST be the exit code as `u16`, or `500` when no code exists (`executor.rs:227`).
- Failure error MUST be the cleaned stderr (`executor.rs:229`).
- Failure `response_body` MUST be the truncated stderr, omitted when empty (`executor.rs:230-232`).
- Success `response_body` MUST be `None` (`executor.rs:230-232`).
- `bytes` MUST equal counted stdout bytes (`executor.rs:241`).
- `query` for completed scripts MUST be `"script"` (`executor.rs:243`).
- `query` for failed scripts MUST be `"shell"` (`executor.rs:356`).

### 5.12 PreparedRequest: Construction-Time Decisions

`PreparedRequest::new` is in `src/runner/request.rs:40-91`.

- Method MUST parse with `reqwest::Method::from_bytes` (`request.rs:41-42`).
- Invalid method MUST fail construction; it MUST NOT fall back to GET (`request.rs:42`).
- URL templating MUST be detected by substring `"{{"` only (`request.rs:44`, `request.rs:143-145`).
- `@file` bodies MUST load at construction through the template file cache (`request.rs:48-55`).
- Missing `@file` MUST fail construction (`request.rs:50-53`).
- Inline empty body `Some("")` MUST produce no static body and no template body (`request.rs:47`).
- `@file` content MUST pass through `split_template` (`request.rs:54`).
- `split_template` MUST classify the whole body static or templated by `"{{"` presence (`request.rs:152-158`).
- Header names MUST validate with `HeaderName::from_bytes` (`request.rs:66-67`).
- Invalid header name MUST fail construction (`request.rs:67`).
- Content-Type presence MUST be detected after header-name normalization (`request.rs:68-70`).
- Each header MUST classify static or templated by `"{{"` in its value (`request.rs:71-75`).
- `inject_content_type` MUST equal `carries_body && !has_content_type` (`request.rs:78-88`).
- `carries_body` MUST be true when a static or templated body exists (`request.rs:78`).
- `label` MUST be hard-coded to `"custom"` (`request.rs:89`).
- Construction MUST NOT compile any template.
- Construction MUST NOT call `execute_str`, `parse`, or `compile_once`.

### 5.13 PreparedRequest: Per-Request Work (As-Is)

`PreparedRequest::build` is in `src/runner/request.rs:105-139`.

Per request today, `build` performs all of the following:

- Clone `static_url` when the URL is not templated (`request.rs:111-114`).
- Render the URL through `engine.execute_str` when templated (`request.rs:112`).
- Reject an empty final URL with an error string (`request.rs:115-117`).
- Clone the `reqwest::Method` (`request.rs:119`).
- Apply each static header by name/value copy into the builder (`request.rs:121-123`).
- Render each templated header through `engine.execute_str` (`request.rs:124-126`).
- Clone the static body string into the builder (`request.rs:128-129`).
- Render the templated body through `engine.execute_str` (`request.rs:130-132`).
- Inject `content-type: application/json` when the construction flag is set (`request.rs:134-136`).

Deferral facts the operator must know:

- Template compilation is **deferred** to the first render of each distinct template string.
- Template compilation does **not** happen in `PreparedRequest::new`.
- First render goes through `compile_once` in `src/templates/engine.rs:70-92`.
- Repeat renders reuse the compiled template by source-string key (`engine.rs:71-73`).
- Each render still runs `preprocess` (three string replacements) (`templates/engine.rs:143-146`, `218-224`).
- Each render still performs a compiled-map read lookup and a template-map lookup (`engine.rs:71`, `95-99`).
- The compiled map has no eviction and no size cap in the template engine.
- `execute_str` MUST NOT construct a new minijinja `Environment` per call today; the single `Environment::new` call sits in `TemplateEngine::new` (`templates/engine.rs:56`).
- `PreparedRequest` clone per dispatched task MUST clone its strings and header vectors (`request.rs:19`, `engine.rs:153`, `engine.rs:276`).
- Script commands repeat the `"{{"` substring test and render per request (`executor.rs:180-182`).

### 5.14 ResultLog Ring

- `ResultLog::new(capacity)` MUST store `capacity.max(1)` (`result_log.rs:31-38`).
- Initial `VecDeque` allocation MUST be `min(capacity, 1_024)` (`result_log.rs:34`).
- Default capacity MUST be `RESULT_RING_CAPACITY` (50,000, `constants.rs:31`) (`result_log.rs:84-88`).
- `push` at capacity MUST evict the oldest entry first (`result_log.rs:44-45`).
- Each eviction MUST increment the dropped counter by one (`result_log.rs:46`).
- `push` MUST append after any eviction (`result_log.rs:48`).
- `to_vec` MUST return retained results oldest-first as clones (`result_log.rs:52-54`).
- `clear` MUST empty the buffer and reset the dropped counter (`result_log.rs:77-81`).
- The lock MUST be `parking_lot::Mutex` and MUST NOT be held across `.await` (`result_log.rs:19`, `43`).

### 5.15 RunStats Entry Points (Runner Side)

- `RunStats::record` MUST call `collector.add` then `results.push` (`stats.rs:78-81`).
- `RunStats::snapshot` MUST fill `inflight`, `dropped_scheduled`, and `dropped_results` (`stats.rs:85-91`).
- `RunStats::publish_snapshot` MUST use `try_send` and discard failure (`stats.rs:106-108`).
- The stats ticker MUST tick every `STATS_UPDATE_INTERVAL_MS` (100 ms, `constants.rs:194`) (`engine.rs:94-95`).
- `get_results` MUST return the ring contents oldest-first (`stats.rs:94-96`).

### 5.16 Controller Role

`RunController` is in `src/runner/controller.rs:34-133`.

- `start` MUST reject with an error when a run handle exists and is not finished (`controller.rs:55-57`).
- `start` MUST create a bounded channel at `STATS_CHANNEL_CAPACITY` (64, `constants.rs:116`) (`controller.rs:59`).
- `start` MUST map engine construction failure to a one-element `Vec<String>` (`controller.rs:60`).
- `start` MUST spawn `engine.run(cancel)` as one task (`controller.rs:64-69`).
- `start` MUST retain the shared `RunStats`, handle, token, and receiver (`controller.rs:73-76`).
- `poll` MUST drain all pending frames and return only the newest (`controller.rs:85-92`).
- `stop` MUST cancel the token only; it MUST NOT join or clear state (`controller.rs:96-100`).
- `shutdown` MUST cancel, await the handle, then clear token and receiver (`controller.rs:106-113`).
- `shutdown` MUST retain `stats` for a post-run summary read (`controller.rs:73`, `120-123`).
- `is_running` MUST report handle-present-and-not-finished (`controller.rs:116-118`).
- `Drop` MUST call `stop` only; it MUST NOT await the task (`controller.rs:126-133`).

## 6. Interface Shape

| Entry point | Signature (observed) | Meaning |
|---|---|---|
| `LoadEngine::new` | `fn new(cfg: Config, updates: mpsc::Sender<StatsSnapshot>) -> anyhow::Result<Self>` (`engine.rs:43-46`) | Validates config, builds client, semaphore, template engine, `PreparedRequest`, and `RunStats`. |
| `LoadEngine::run` | `async fn run(&self, cancel: CancellationToken)` (`engine.rs:75`) | Runs ticks, dispatches by mode, publishes a final frame, aborts the ticker. |
| `LoadEngine::stats` | `fn stats(&self) -> &Arc<RunStats>` (`engine.rs:70-72`) | Shared stats handle for UI and reporting. |
| `current_rps` | `pub fn current_rps(cfg: &Config, elapsed_secs: f64) -> f64` (`ramp.rs:9`) | Pure ramp value at elapsed time. |
| `build_client` | `pub fn build_client(cfg: &Config) -> anyhow::Result<Client>` (`client.rs:40`) | Builds the reqwest client from config knobs. |
| `PreparedRequest::new` | `pub fn new(cfg: &Config, engine: &TemplateEngine) -> anyhow::Result<Self>` (`request.rs:40`) | Decomposes config once; loads `@file` bodies. |
| `PreparedRequest::build` | `fn build(&self, client: &Client, engine: &TemplateEngine, ctx: &TemplateContext) -> Result<RequestBuilder, String>` (`request.rs:105-110`) | Renders templated parts per request; error is a recorded failure, not a run abort. |
| `PreparedRequest::is_templated` | `pub fn is_templated(&self) -> bool` (`request.rs:94-98`) | True when URL, body, or any header needs rendering. |
| `execute_http` | `pub async fn execute_http(client, prepared, engine, ctx, scheduled, stats, cancel)` (`executor.rs:33-41`) | Runs one HTTP exchange; records exactly one result on build, send, stream, cancel paths. |
| `execute_script` | `pub async fn execute_script(cfg, engine, ctx, scheduled, stats, cancel)` (`executor.rs:165-172`) | Runs one `sh -c` command under timeout; records exactly one result. |
| `RunStats::record` | `pub fn record(&self, result: ExperimentResult)` (`stats.rs:78`) | Folds into collector and ring. |
| `RunStats::record_scheduled_drop` | `pub fn record_scheduled_drop(&self)` (`stats.rs:56-58`) | Adds one shed request. |
| `RunStats::record_scheduled_drops` | `pub fn record_scheduled_drops(&self, count: u64)` (`stats.rs:66-70`) | Batch-adds shed requests; zero is a no-op. |
| `RunStats::publish_snapshot` | `pub fn publish_snapshot(&self)` (`stats.rs:106-108`) | Best-effort `try_send` of a snapshot. |
| `InflightGuard::admit` | `pub fn admit(stats: &Arc<RunStats>) -> Self` (`stats.rs:122-127`) | Increments inflight; drop decrements. |
| `ResultLog::push` | `pub fn push(&self, result: ExperimentResult)` (`result_log.rs:42`) | Evicts oldest at capacity; counts eviction. |
| `RunController::start` | `pub fn start(&mut self, cfg: Config) -> Result<(), Vec<String>>` (`controller.rs:54`) | Builds and spawns one run; rejects concurrent start. |
| `RunController::poll` | `pub fn poll(&mut self) -> Option<StatsSnapshot>` (`controller.rs:85`) | Drains pending frames; returns newest. |
| `RunController::stop` | `pub fn stop(&mut self)` (`controller.rs:96`) | Cancels token only. |
| `RunController::shutdown` | `pub async fn shutdown(&mut self)` (`controller.rs:106`) | Cancels and joins; retains stats. |

`ExperimentResult` as produced here: HTTP build-failure and transport-failure and cancelled results use status `0`, bytes `0`, `success=false`, `response_body=None` (`executor.rs:66-80`, `361-382`).
HTTP completed results use the final response status and streamed byte count (`executor.rs:89-101`).
Script failures before exit use status `0` and query `"shell"` (`executor.rs:343-382`).
Script completed failures use the exit code (or `500`) and query `"script"` (`executor.rs:223-246`).

## 7. Constants and Bounds

| Name | Value | Why | Location |
|---|---|---|---|
| `MAX_CAPTURED_BODY_BYTES` | 2,048 | Bounds retained error body and script stderr | `src/core/constants.rs:17` |
| `MAX_DRAINED_BODY_BYTES` | 8 MiB (8,388,608) | Named drain cap; not enforced in runner | `src/core/constants.rs:20` |
| `RESULT_RING_CAPACITY` | 50,000 | Default retained-result ring size | `src/core/constants.rs:31` |
| `MIN_ALLOWED_CONCURRENCY` | 1 | Zero-permit deadlock guard | `src/core/constants.rs:58` |
| `MAX_ALLOWED_CONCURRENCY` | 100,000 | Upper validation bound for permits | `src/core/constants.rs:61` |
| `MAX_ALLOWED_USERS` | 100,000 | Upper validation bound for virtual users | `src/core/constants.rs:64` |
| `MAX_ALLOWED_RPS` | 1,000,000 | Upper validation bound for target RPS | `src/core/constants.rs:67` |
| `DEFAULT_TIMEOUT_SECS` | 30 | Client timeout fallback and default config timeout | `src/core/constants.rs:77` |
| `MAX_REQUEST_TIMEOUT_SECS` | 300 | Validation bound for whole-request timeout | `src/core/constants.rs:95` |
| `DRAIN_GRACE_SECS` | 30 | RPS drain backstop bound | `src/core/constants.rs:102` |
| `STATS_CHANNEL_CAPACITY` | 64 | Bounded snapshot channel in controller | `src/core/constants.rs:116` |
| `DEFAULT_MAX_CONCURRENCY` | 128 | Default permit count; dominant memory ceiling | `src/core/constants.rs:150` |
| `MAX_IDLE_CONNS_PER_HOST` | 2,000 | Builder clamp and validation bound for idle pool | `src/core/constants.rs:157` |
| `MAX_IDLE_CONNS` | 2,000 | Named total idle bound; unused in runner | `src/core/constants.rs:160` |
| `MAX_CONNS_PER_HOST` | 2,000 | Named per-host bound; unused in runner | `src/core/constants.rs:163` |
| `DEFAULT_POOL_MAX_IDLE_PER_HOST` | 64 | Default idle pool per host | `src/core/constants.rs:176` |
| `DEFAULT_POOL_IDLE_TIMEOUT_SECS` | 15 | Default idle keep-warm time | `src/core/constants.rs:183` |
| `MAX_POOL_IDLE_TIMEOUT_SECS` | 300 | Validation bound for idle timeout | `src/core/constants.rs:187` |
| `STATS_UPDATE_INTERVAL_MS` | 100 | Stats ticker cadence | `src/core/constants.rs:194` |
| `TRUNCATION_MARKER` | `"\n...[truncated]"` | Marks a capture cut at the cap | `src/runner/executor.rs:22` |
| `DRAIN_POLL_INTERVAL_MS` | 20 (local const) | Drain polling cadence | `src/runner/engine.rs:17` |
| `MAX_SCHEDULE_SLIP` | 1 s (local const) | Resync threshold for open-loop schedule | `src/runner/engine.rs:24` |
| RPS idle threshold | `0.001` RPS (inline) | Below this the loop sleeps 100 ms | `src/runner/engine.rs:209` |
| RPS idle sleep | 100 ms (inline) | Idle-branch sleep duration | `src/runner/engine.rs:210` |
| TCP keepalive | 60 s (inline) | Socket keepalive in client builder | `src/runner/client.rs:53` |
| Connect timeout cap | 10 s (inline) | `min(timeout, 10s)` derivation | `src/runner/client.rs:55` |
| ResultLog prealloc cap | 1,024 (inline) | Initial ring allocation ceiling | `src/runner/result_log.rs:34` |
| VU handle prealloc cap | 1,024 (inline) | Initial handle-vec allocation ceiling | `src/runner/engine.rs:114` |
| Script stream buffer | 8 KiB (inline) | Stdout/stderr read chunk size | `src/runner/executor.rs:286`, `303` |

## 8. Errors and Failure Paths

**Construction errors.**
Invalid method, invalid header name, and missing `@file` must fail `PreparedRequest::new` (`request.rs:42`, `53`, `67`).
Invalid config must fail `LoadEngine::new` before any task spawns (`engine.rs:50-52`).
Client builder failure must fail `LoadEngine::new` (`client.rs:60`).

**Per-request build errors.**
Template render failure and empty URL must record one failed result with status `0` (`executor.rs:45-57`, `request.rs:115-117`).
Build errors must not abort the run.

**Transport errors.**
Connect, send, and TLS failures must record status `0`, bytes `0`, and the cleaned error (`executor.rs:66-71`).
No status code must enter `status_codes` for a send failure (`executor.rs:66-71`).

**Timeouts.**
HTTP timeouts surface as reqwest send or stream errors under `client.rs:54-55`.
Script timeouts must record `"script timed out"` and kill the child via `kill_on_drop` (`executor.rs:201-219`, `276`).

**Body errors.**
Mid-body stream errors must keep the status, keep delivered bytes, and force failure (`executor.rs:139-142`, `88`).
Capture for status < 400 must be discarded even when truncated (`executor.rs:146`).

**Saturation.**
Permit exhaustion must increment `dropped_scheduled` per due slot (`engine.rs:260`).
Slip above 1 s must batch-increment `dropped_scheduled` by skipped slots (`engine.rs:240`).
Saturation must not create a result record.

**Cancellation.**
HTTP cancellation must record status `0`, error `"cancelled"` (`executor.rs:75-80`).
Script cancellation must record a `"shell"` failure (`executor.rs:206-209`).

**Drain expiry.**
RPS drain at 30 s must warn and abandon outstanding tasks (`engine.rs:304-310`).

## 9. Verification (Observed Coverage Only)

| Rule area | Test / location | Observed coverage |
|---|---|---|
| Ramp maths, all phases and boundaries | `src/runner/ramp.rs:57-162` (unit) | No-ramp, ramp-up midpoint, steady, ramp-down, phase-boundary instants, zero-steady, zero-ramp-down. |
| Open-loop rate and zero excess drops | `tests/scheduling_test.rs:80-120` (`open_loop_executes_the_requested_rate`) | 100 RPS × 2 s within 15%; `dropped_scheduled == 0`; inflight returns to 0. |
| Saturation shed and ceiling | `tests/scheduling_test.rs:129-182` | Ceiling 2 vs 200 RPS stalled target; drops > 0; peak inflight equals ceiling exactly. |
| No false shedding | `tests/scheduling_test.rs:190-215` | Slow target with spare permits sheds nothing. |
| Mid-run cancellation and drain | `tests/scheduling_test.rs:223-273` | Scheduled work stops; inflight 0; counts settle after return. |
| Pre-cancelled run | `tests/scheduling_test.rs:280-305` | Returns promptly; inflight 0; drops 0. |
| Users final frame | `tests/scheduling_test.rs:313-342` | Last published frame equals final counters. |
| Script timeout kill | `tests/cancellation_test.rs:29-61` | `sleep 30` under 1 s timeout counts as failure with timed-out key. |
| In-flight HTTP cancellation | `tests/cancellation_test.rs:64-99` | 30 s handler cancelled at 300 ms; failure counted with cancelled key. |
| Chunked byte counting | `tests/throughput_bytes_test.rs:115-154` | 8 MiB chunked body with no content-length counted exactly. |
| Content-length byte counting | `tests/throughput_bytes_test.rs:161-181` | Sized body counted once, no double count. |
| Error-response bytes | `tests/throughput_bytes_test.rs:188-198` | 500 response bytes counted in full. |
| Truncated body is failure | `tests/error_path_test.rs:95-132` | 200 with short body: success 0, fail = requests, error recorded. |
| Refused connection | `tests/error_path_test.rs:139-160` | Transport error, empty status map, zero bytes. |
| Bounded error keys | `tests/error_path_test.rs:169-185` | Failures keyed within `MAX_TRACKED_ERROR_KEYS + 1`. |
| Closed-before-response | `tests/error_path_test.rs:193-201` | Empty reply counts as failure. |
| Partial bytes on truncation | `tests/error_path_test.rs:208-230` | 10 delivered bytes counted. |
| Default concurrency memory budget | `tests/concurrency_memory_test.rs:74-85` | Default 128 implies ≤ 128 MB worst case at 750 KB/in-flight. No live RSS relationship assertion exists (deliberate, file header lines 28-56). |
| Ring eviction and bounds | `src/runner/result_log.rs:113-225` (unit) | Capacity, eviction count, newest-retained, zero-capacity, growth past prealloc. |
| Inflight guard incl. panic | `src/runner/stats.rs:147-171` (unit) | Count returns to zero on drop and on panic. |
| Snapshot drop/eviction fields | `src/runner/stats.rs:174-187` (unit) | `dropped_scheduled` and `dropped_results` reported. |
| PreparedRequest construction | `src/runner/request.rs:195-418` (unit) | Method/header rejection, `@file` load, empty-body, content-type injection, split classification. |
| Script capture bounds | `src/runner/executor.rs:470-506` (unit) | `run_script_capped` stderr cap + marker; stdout counted not retained. |
| Template no-recompile | `src/templates/engine.rs:246-263` (unit) | Repeat renders do not grow compiled count. |

Not observed in the listed files:

- Direct `current_rps` integration through a live RPS run with ramp phases.
- Slip-above-1-second resync counting.
- `RunController` lifecycle against `DummyServer` (described in `controller.rs:15-18`; no matching test was read in the listed files).
- Users-mode think-time timing and spawn-interval timing.
- HTTP capture truncation marker on a live ≥ 400 response.
- Script `response_body` marker through `execute_script` (see §10, D8).

## 10. Observed Deviations vs `.agents/rules/`

**D1 — Template compilation is deferred, not construction-time.**
Rule: decide template compilation at construction; render only per request (`stack-conventions.md:28`).
Code: `PreparedRequest::new` compiles nothing (`request.rs:40-91`).
Code: first render compiles lazily through `compile_once` (`templates/engine.rs:70-92`).
Code: every render re-runs `preprocess` string replacements (`templates/engine.rs:143-146`, `218-224`).
Code: the compiled map grows without cap or eviction per distinct template string (`templates/engine.rs:46`).

**D2 — Stale rule text on per-request `Environment::new`.**
Rule text claims a known per-request `Environment::new()` gap (`stack-conventions.md:28`).
Code: `Environment::new()` runs only in `TemplateEngine::new` (`templates/engine.rs:56`).
Code: `execute_str` reuses the shared environment (`templates/engine.rs:143-147`).
Assessment: the rule sentence is stale against current code; D1 still stands.

**D3 — `max_concurrency` is inert in Users mode.**
Rule: closed mode is bounded by `num_users` alone (`load-testing-domain.md:39`); config docs state RPS-only (`config.rs:79-86`).
Code: the semaphore is built unconditionally (`engine.rs:54`) but acquired only in `dispatch_due_requests` (`engine.rs:256`).
Code: `spawn_virtual_user` never touches the semaphore (`engine.rs:143-189`).
Assessment: behaviour matches the stated design; the knob is silently ignored for Users runs.

**D4 — Empty-body inconsistency.**
Code: inline `Some("")` means no body and no content-type (`request.rs:47`, test `request.rs:332-342`).
Code: empty `@file` means an empty static body with content-type injection (`request.rs:48-57`, `78-88`; characterisation test `request.rs:406-418`).
Assessment: the two paths disagree; the test itself records this as unapproved.

**D5 — Pool constants defined but unused; drain cap unenforced.**
Code: `MAX_IDLE_CONNS` and `MAX_CONNS_PER_HOST` are defined (`constants.rs:160-163`) but `build_client` sets neither (`client.rs:50-59`).
Code: `MAX_DRAINED_BODY_BYTES` claims a drain cap (`constants.rs:19-20`) but `read_response` drains to EOF (`executor.rs:123-144`).
Code: the only enforcement sits in the dummy server (`src/dummy/server.rs:143-148`).
Code: connect timeout derives from overall timeout by `min(·, 10 s)` (`client.rs:55`); idle-per-host derives only from its own config field, clamped (`client.rs:47-51`).
Assessment: named bounds exist without runner enforcement; one derived value (connect timeout) exists despite the no-derivation stance for pool size (`client.rs:12-24`).

**D6 — Production `expect` calls in the script path.**
Rule: no silent fallbacks or swallowed errors (`stack-conventions.md:33-40`).
Code: `child.stdout.take().expect("stdout was piped")` (`executor.rs:282`).
Code: `child.stderr.take().expect("stderr was piped")` (`executor.rs:283`).
Code: stdout-task join failure collapses to `0` bytes via `unwrap_or(0)` (`executor.rs:326`).
Assessment: the `expect` calls panic on an invariant violation; the join fallback silently zeroes stdout bytes.

**D7 — Swallowed join results in engine and controller.**
Code: Users-mode handle results are discarded with `let _ =` (`engine.rs:129`).
Code: controller shutdown discards the handle result (`controller.rs:109`).
Code: snapshot publish discards `try_send` failure (`stats.rs:107`).
Assessment: the publish discard is documented design (`stats.rs:98-105`); the join discards hide task panics.

**D8 — Script truncation marker is stripped by a second truncation.**
Code: `run_script_capped` appends the marker past the cap (`executor.rs:329-332`).
Code: `execute_script` re-truncates by chars to 2,048 (`executor.rs:230-232`, `385-387`).
Effect: a full-cap ASCII stderr (2,048 bytes + 15-char marker) loses the marker in the recorded result.
Code: the char-based cap also permits up to 4×2,048 bytes for multibyte text (`executor.rs:386`).
Assessment: unit coverage tests `run_script_capped` directly (`executor.rs:471-486`), not the integrated `execute_script` path.

**D9 — Capture retained only for status ≥ 400.**
Code: `captured_body` is `None` below 400 regardless of truncation (`executor.rs:146-154`).
Effect: truncated 2xx/3xx bodies show no marker and no body in results.
Rule: truncation is counted and reported, never hidden (`telemetry-seams.md:22`).

**D10 — Controller `Drop` cancels but does not join.**
Code: `Drop` calls `stop()` only (`controller.rs:126-133`).
Effect: the engine task detaches on drop and runs until it observes cancellation.
Rule context: `shutdown` documents await-before-teardown (`controller.rs:104-105`); `Drop` cannot await.

**D11 — Per-request clones remain in `build`.**
Code: `PreparedRequest` derives `Clone` (`request.rs:19`) and is cloned per dispatch (`engine.rs:153`, `276`).
Code: static body and static URL are cloned per request (`request.rs:113`, `129`).
Rule caution: `Clone` on a per-request type is a cost decision (`stack-conventions.md:24`).

**D12 — Hard-coded labels and widths.**
Code: `label` is always `"custom"` (`request.rs:89`); script queries are `"script"`/`"shell"` (`executor.rs:243`, `356`).
Code: `bytes` is cast `u64 as i64` with no saturation (`executor.rs:96`, `241`); overflow needs > 9 EiB streamed, so risk is theoretical.
Code: script failure status casts exit code `as u16` (`executor.rs:227`).

## 11. Open Questions

**Q1.** Must `MAX_DRAINED_BODY_BYTES` cap runner draining, or must the constant be renamed/removed?
**Q2.** Must empty inline body and empty `@file` body unify, and which semantics win?
**Q3.** Must templates compile at `PreparedRequest::new`, or is lazy first-render compilation accepted with a bounded compiled cache?
**Q4.** Must the truncated-marker loss in `execute_script` (D8) be fixed by removing the second truncation?
**Q5.** Must capture below status 400 stay discarded (D9), or must truncation surface for all statuses?
**Q6.** Must `max_concurrency` stay inert in Users mode (D3), or must validation warn when Users mode sets it?
**Q7.** Must `MAX_IDLE_CONNS` / `MAX_CONNS_PER_HOST` wire into `build_client`, or must the constants be deleted?
**Q8.** Must redirect policy stay reqwest-default (builder sets none, `client.rs:50-59`), given success needs final 2xx (`executor.rs:88`)?
**Q9.** Must `query` remain hard-coded `"custom"`/`"script"`/`"shell"`, or must it carry a caller label?
**Q10.** Must RPS drain abandonment at 30 s (`engine.rs:304-310`) abort tasks, or is detached continuation accepted?

## 12. Appendix: Candidate ADRs Embodied in This Seam

- **ADR candidate A — Open-loop honesty by construction.** Permit-before-spawn, drop-and-count, slip resync without replay, and upfront `InflightGuard` admission (`engine.rs:231-294`). Saturation must surface as `dropped_scheduled`, never as queueing latency.
- **ADR candidate B — Bounded capture with streamed counting.** Stream every body to EOF for byte counts; retain only a 2,048-byte diagnostic prefix; mark truncation explicitly (`executor.rs:104-162`, `constants.rs:17`).
- **ADR candidate C — Cancellation-first teardown.** Every exchange races the token; drain is a bounded backstop, not the normal exit (`executor.rs:74-82`, `engine.rs:296-313`, `constants.rs:102`).
- **ADR candidate D — One plan, many renders.** `PreparedRequest` decides method, headers, body source, and content-type once; per-request work is render-and-send only (`request.rs:8-18`, `40-91`), with the D1 deferral noted.
