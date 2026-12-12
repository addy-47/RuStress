# Export, Dummy Server & Public Library Surface — Current-State Spec

> **Phase 1 target (0.1.3) — source of truth.** The block below supersedes 0.1.2 descriptions where they conflict. Locked decisions: `summary.json` carries `schema_version: 1` plus bytes, `mean_service_ms`, `avg_queue_wait_ms`, `status_codes`, `error_counts`, and reads `measurement_valid` from the snapshot; CSV drops the false JMeter-compatibility claim and placeholder columns (honest headers or real values); `/random` route documentation deleted (route does not exist); dummy binds loopback by default with explicit opt-in for other addresses; `BIG_BODY_BYTES` re-exported from `dummy`. Library errors typed via `thiserror` (`core/error.rs`); `anyhow`/`String`/`Vec<String>` leave library signatures.


- Version: `0.1.2` (`Cargo.toml:3`)
- Status: Current-state (as-is). Code is the single source of truth (SSOT).
- Seam: Export, Dummy & Public Library Surface
- Source files:
  - `src/export/mod.rs`
  - `src/export/csv.rs`
  - `src/export/json.rs`
  - `src/export/summary.rs`
  - `src/dummy/mod.rs`
  - `src/dummy/server.rs`
  - `src/lib.rs`
- Context files read:
  - `PRODUCT.md`
  - `.agents/rules/backend-contracts.md`
  - `.agents/rules/telemetry-seams.md` (§5 and related clauses)
  - `src/core/result.rs`, `src/core/snapshot.rs`, `src/core/constants.rs` (field and constant definitions)
  - `src/cli/commands/headless.rs:206-230` (only production caller of the exporters)
  - `tests/report_test.rs`, `tests/public_api_test.rs`, `tests/crash_safety_test.rs`

## 1. Intent & scope

### 1.1 Intent

- The export seam writes per-request samples and run aggregates to files.
- The dummy seam provides a real, built-in HTTP target for self-testing.
- The library root (`src/lib.rs`) defines the public Rust API surface.

### 1.2 In scope

- CSV export of a caller-supplied result slice (`src/export/csv.rs`).
- JSON export of the same slice (`src/export/json.rs`).
- `summary.json` export from a `StatsSnapshot` plus a retained count (`src/export/summary.rs`).
- The eight dummy routes and the `DummyServer::router()` / `DummyServer::run()` entry points (`src/dummy/server.rs`).
- Public re-exports and the documented library example (`src/lib.rs`).

### 1.3 Out of scope

- The retention ring itself. The ring lives in `src/runner/result_log.rs`.
  This spec states only the ring semantics that the export seam depends on.
- Counter collection and percentile computation. Those live in `src/metrics/`.
- File naming policy. The exporters take a full path. Naming lives in the
  CLI headless path (`src/cli/commands/headless.rs:211-226`). See §5.6.
- TUI rendering of the same counters. The TUI is not in this seam.
- HTTP client behaviour. The dummy is a server. The runner is the client.

## 2. Vocabulary

- **Retention ring**: a fixed-capacity, overwrite-oldest buffer of
  `ExperimentResult` values (`src/runner/result_log.rs:7`). Capacity is
  `RESULT_RING_CAPACITY` by default (`src/core/constants.rs:31`).
- **Retained results**: the slice the caller passes to CSV/JSON export.
  The exporters write exactly this slice, in slice order.
- **Eviction**: removal of the oldest retained result when the ring is
  full (`src/runner/result_log.rs:44-46`). The eviction count is
  `StatsSnapshot.dropped_results` (`src/core/snapshot.rs:18`).
- **Authoritative counters**: the `StatsSnapshot` fields. Totals and
  percentiles in `summary.json` come from the snapshot, never from the ring.
- **`summary.json` authority fields**: `total_requests`, `total_success`,
  `total_fail`, `dropped_scheduled`, `results_retained`,
  `results_evicted_from_ring`, `measurement_valid`. See §5.4.
- **Sample window**: the CSV/JSON files. In a run longer than the ring,
  the sample window holds only the most recent results.
- **Dummy route**: one row of the route table in `DummyServer::router()`
  (`src/dummy/server.rs:29-40`).
- **Capture cap**: `MAX_CAPTURED_BODY_BYTES = 2_048`
  (`src/core/constants.rs:17`). The dummy `/sized` route exists to probe
  this boundary. The cap logic is not in this seam.

## 3. User stories

- **EX-1** As an operator, I export a finished run to CSV so that
  downstream JMeter-compatible tooling reads one row per retained result.
- **EX-2** As an operator, I export a finished run to JSON so that a
  script reads the same retained results back as typed records.
- **EX-3** As an operator, I read `summary.json` so that run totals and
  percentiles describe the whole run, not only the retained window.
- **EX-4** As an operator, I see `measurement_valid: false` in
  `summary.json` when the generator shed scheduled requests, so that I
  do not trust latency figures that describe the generator.
- **EX-5** As an operator, I see `results_evicted_from_ring` in
  `summary.json`, so that I know the CSV/JSON files are partial samples.
- **EX-6** As a developer, I run the built-in dummy target so that I
  rehearse a load run against a known server before I touch a real one.
- **EX-7** As a test author, I bind `DummyServer::router()` on an
  ephemeral port so that parallel tests need no guessed port numbers.
- **EX-8** As a library embedder, I construct `Config` and `LoadEngine`
  from the crate root so that I drive the engine without the CLI binary.

## 4. Behaviour rules — general

- **BR-G1** The exporters MUST write only to the path the caller passes.
  No exporter constructs a file name. (`src/export/csv.rs:25`,
  `src/export/json.rs:4`, `src/export/summary.rs:11`)
- **BR-G2** The exporters MUST NOT read global state, the ring, or any
  counter store directly. CSV/JSON read the passed slice only.
  Summary reads the passed snapshot and the passed retained count only.
- **BR-G3** The exporters MUST NOT create parent directories.
  A path in a missing directory MUST fail (see §8).
- **BR-G4** The exporters MUST NOT write atomically. No temporary file
  and rename step exists in this seam.
- **BR-G5** The exporters MUST truncate an existing destination file.
  CSV uses `csv::Writer::from_path` (`src/export/csv.rs:26`).
  JSON and summary use `std::fs::write` (`src/export/json.rs:6`,
  `src/export/summary.rs:27`).

## 5. Behaviour rules — exports

### 5.1 CSV export

- **BR-C1** The CSV file MUST start with one header row.
  The header has exactly 17 columns, in this order
  (`src/export/csv.rs:4-22`):

  `timeStamp, elapsed, label, responseCode, responseMessage, threadName,
  dataType, success, failureMessage, bytes, sentBytes, grpThreads,
  allThreads, URL, Latency, IdleTime, Connect`

- **BR-C2** The exporter MUST write exactly one data row per element of
  the input slice, in slice order (`src/export/csv.rs:29-50`).
  An empty slice MUST produce a file with only the header row.
- **BR-C3** Each row MUST map fields as follows (`src/export/csv.rs:31-49`):

  | # | Column | Value |
  | :--- | :--- | :--- |
  | 1 | `timeStamp` | `timestamp.timestamp_millis()` as decimal |
  | 2 | `elapsed` | `service_time.as_micros()` as decimal |
  | 3 | `label` | `query` |
  | 4 | `responseCode` | `status` as decimal |
  | 5 | `responseMessage` | `error`, or empty string if `None` |
  | 6 | `threadName` | `user_id` |
  | 7 | `dataType` | constant `"text"` |
  | 8 | `success` | `success` as `true` / `false` |
  | 9 | `failureMessage` | same value as column 5 (duplicated) |
  | 10 | `bytes` | `max(bytes, 0)` as decimal |
  | 11 | `sentBytes` | constant `"0"` |
  | 12 | `grpThreads` | constant `"1"` |
  | 13 | `allThreads` | constant `"1"` |
  | 14 | `URL` | constant empty string |
  | 15 | `Latency` | `latency.as_micros()` as decimal |
  | 16 | `IdleTime` | constant `"0"` |
  | 17 | `Connect` | constant `"0"` |

- **BR-C4** `elapsed` MUST come from `service_time`.
  `Latency` MUST come from total `latency`. The two values MUST NOT be
  swapped (`src/export/csv.rs:33,46`).
- **BR-C5** `queue_wait` and `response_body` MUST NOT appear in the CSV.
  No column carries them (`src/export/csv.rs:31-49`).
- **BR-C6** A negative `bytes` value MUST be written as `0`
  (`src/export/csv.rs:41`).
- **BR-C7** The writer MUST quote fields only as the `csv` crate decides
  by default. This seam sets no quoting, delimiter, or terminator option
  (`src/export/csv.rs:26`).

### 5.2 JSON export

- **BR-J1** The JSON file MUST contain one top-level JSON array.
  The array MUST hold one object per element of the input slice, in
  slice order (`src/export/json.rs:5`).
- **BR-J2** The exporter MUST pretty-print the JSON
  (`serde_json::to_string_pretty`, `src/export/json.rs:5`).
- **BR-J3** An empty slice MUST produce the file content `[]`
  (pretty-printed empty array).
- **BR-J4** Each object MUST serialize the `ExperimentResult` fields
  under their Rust field names (`src/core/result.rs:7-44`):

  | JSON field | Rust type | Encoding |
  | :--- | :--- | :--- |
  | `timestamp` | `DateTime<Utc>` | chrono serde default (RFC 3339 string) |
  | `latency` | `Duration` | integer microseconds (`u64`) |
  | `service_time` | `Duration` | integer microseconds (`u64`) |
  | `queue_wait` | `Duration` | integer microseconds (`u64`) |
  | `status` | `u16` | integer |
  | `success` | `bool` | `true` / `false` |
  | `bytes` | `i64` | integer (no clamping in JSON) |
  | `user_id` | `String` | string |
  | `query` | `String` | string; deserializes to `"custom"` if absent |
  | `error` | `Option<String>` | string or `null` |
  | `response_body` | `Option<String>` | string or `null` |

  The Duration encoding is defined at `src/core/result.rs:51-69`.
  The `query` default is at `src/core/result.rs:36,46-48`.

- **BR-J5** The exporter MUST serialize the full slice in memory before
  it opens the destination (`src/export/json.rs:5-6`).
  A serialization failure MUST therefore leave any existing destination
  file untouched.

### 5.3 Summary export — source of numbers

- **BR-S1** Totals and percentiles MUST come from the passed
  `StatsSnapshot`, never from the retained slice
  (`src/export/summary.rs:13-24`).
- **BR-S2** `results_retained` MUST equal the caller-passed
  `results_len` argument (`src/export/summary.rs:17`).
  In the CLI path the caller passes `results.len()`
  (`src/cli/commands/headless.rs:226`).
- **BR-S3** The function MUST NOT recompute percentiles from retained
  results. The doc comment states this rationale
  (`src/export/summary.rs:6-10`).

### 5.4 Summary export — exact field list

- **BR-S4** The `summary.json` object MUST contain exactly these
  12 fields (`src/export/summary.rs:12-25`):

  | JSON field | Source | Type |
  | :--- | :--- | :--- |
  | `total_requests` | `snap.requests` | `u64` |
  | `total_success` | `snap.success` | `u64` |
  | `total_fail` | `snap.fail` | `u64` |
  | `dropped_scheduled` | `snap.dropped_scheduled` | `u64` |
  | `results_retained` | passed `results_len` | `usize` |
  | `results_evicted_from_ring` | `snap.dropped_results` | `u64` |
  | `measurement_valid` | `snap.dropped_scheduled == 0` | `bool` |
  | `p50_us` | `snap.p50_service_ms * 1000.0` cast to `u64` | `u64` |
  | `p90_us` | `snap.p90_service_ms * 1000.0` cast to `u64` | `u64` |
  | `p95_us` | `snap.p95_service_ms * 1000.0` cast to `u64` | `u64` |
  | `p99_us` | `snap.p99_service_ms * 1000.0` cast to `u64` | `u64` |
  | `max_us` | `snap.max_service_ms * 1000.0` cast to `u64` | `u64` |

- **BR-S5** Percentile conversion MUST truncate toward zero.
  The cast `(ms * 1000.0) as u64` discards the fractional part
  (`src/export/summary.rs:20-24`).
- **BR-S6** `measurement_valid` MUST be `true` exactly when
  `dropped_scheduled == 0`. Ring evictions MUST NOT affect it
  (`src/export/summary.rs:19`).
- **BR-S7** The summary MUST NOT contain a schema version field.
  No `version` key exists in the object (`src/export/summary.rs:12-25`).
- **BR-S8** The summary MUST NOT contain `bytes`, `inflight`,
  `mean_service_ms`, `avg_queue_wait_ms`, `status_codes`,
  `error_counts`, or `response_samples`, although `StatsSnapshot`
  carries all of them (`src/core/snapshot.rs:10-38`).
- **BR-S9** The file MUST be pretty-printed JSON
  (`src/export/summary.rs:27`). Field order in the file is not
  specified by this seam.

### 5.5 Ring window semantics (as depended on by export)

- **BR-R1** The ring MUST evict the oldest entry when full and MUST
  count each eviction (`src/runner/result_log.rs:44-46`).
- **BR-R2** Retained results MUST be exported oldest first.
  `to_vec()` copies the buffer in order
  (`src/runner/result_log.rs:51-54`).
- **BR-R3** After eviction, the exported window MUST hold the most
  recent results only. Early results MUST NOT appear in CSV/JSON.
- **BR-R4** Eviction MUST be visible to report consumers through
  `results_evicted_from_ring`. CSV and JSON carry no eviction marker.
- **BR-R5** The exporters MUST NOT enforce ring capacity.
  They write whatever slice the caller passes, of any length.

### 5.6 File naming (CLI caller, not the exporters)

- **BR-N1** The exporters MUST NOT apply any naming rule (BR-G1).
- **BR-N2** The production CLI caller MUST build names as
  `{prefix}_{timestamp}`, where timestamp is UTC formatted
  `%Y%m%d-%H%M%S` (`src/cli/commands/headless.rs:211-212`).
- **BR-N3** The CLI caller MUST write three files from one base name,
  in this order (`src/cli/commands/headless.rs:214-227`):
  1. `{base}.csv`
  2. `{base}.json`
  3. `{base}_summary.json`
- **BR-N4** The CLI caller MUST print each written path (same lines).
- **BR-N5** The timestamp resolution is one second. Two runs in the
  same second with the same prefix MUST collide on the same names.
  No collision check exists in the caller.

### 5.7 Write failure — sequence and partial files

- **BR-F1** Each exporter MUST return `Err` on the first I/O or
  serialization failure and MUST stop at that point
  (`src/export/csv.rs:26-52`, `src/export/json.rs:5-6`,
  `src/export/summary.rs:27`).
- **BR-F2** In the CLI caller, a failed CSV write MUST abort the
  sequence. No JSON or summary file is then written, because the
  caller propagates with `?` after each step
  (`src/cli/commands/headless.rs:216,221,226`).
- **BR-F3** A CSV failure mid-stream MAY leave a partial CSV file.
  The writer writes row by row and flushes at the end
  (`src/export/csv.rs:29-52`). No cleanup of the partial file exists.
- **BR-F4** A JSON or summary serialization failure MUST leave the
  destination untouched, because serialization completes before the
  write call (BR-J5; `src/export/summary.rs:27`).
- **BR-F5** An I/O failure during `std::fs::write` MAY leave a
  truncated destination file. No cleanup or rename exists.
- **BR-F6** No exporter MUST attach error context. Errors propagate
  bare, with no `.context(...)` call in this seam.

## 6. Behaviour rules — dummy server

### 6.1 Route table

- **BR-D1** `DummyServer::router()` MUST register exactly these eight
  routes (`src/dummy/server.rs:29-40`):

  | Route | Methods | Status behaviour | Body behaviour |
  | :--- | :--- | :--- | :--- |
  | `/fast` | GET, POST | always 200 | `fast: {ms}ms`; sleep 10–49 ms first |
  | `/medium` | GET, POST | always 200 | `medium: {ms}ms`; sleep 100–299 ms first |
  | `/slow` | GET, POST | always 200 | `slow: {ms}ms`; sleep 1000–1999 ms first |
  | `/spike` | GET, POST | always 200 | 95%: sleep 20 ms, body `spike: 20ms`. 5%: sleep 2000 ms, body `spike: 2000ms` |
  | `/error` | GET, POST | 20% 500, 20% 429, 60% 200 | `error: 500` / `error: 429` / `ok: 200`; no sleep |
  | `/big` | GET, POST | always 500 | exactly `BIG_BODY_BYTES` bytes of `x` |
  | `/big-ok` | GET, POST | always 200 | exactly `BIG_BODY_BYTES` bytes of `x` |
  | `/sized?bytes=N` | GET, POST | 500 if `N <= cap`; 400 if `N > cap` | `N` bytes of `x` (500 case); refusal text (400 case) |

- **BR-D2** Every route MUST answer GET and POST with the same handler
  (`src/dummy/server.rs:31-38`). Handlers MUST ignore the method, the
  request body, and request headers.
- **BR-D3** No `/random` route MUST exist. The router registers none
  (`src/dummy/server.rs:29-40`). See deviation D-1.
- **BR-D4** Delays MUST use `rand::thread_rng().gen_range` with an
  exclusive upper bound (`src/dummy/server.rs:64,70,76`).
  Actual ranges: `/fast` 10..50, `/medium` 100..300, `/slow` 1000..2000.
- **BR-D5** `/spike` MUST draw `r` from `0..100`. Values below 95 MUST
  take the fast branch (`src/dummy/server.rs:82-89`).
- **BR-D6** `/error` MUST draw `r` from `0..100`. Values below 20 MUST
  return 500, values 20–39 MUST return 429, the rest MUST return 200
  (`src/dummy/server.rs:93-100`).
- **BR-D7** `/big` MUST return status 500 with a body of exactly
  `BIG_BODY_BYTES` byte values `b'x'` (`src/dummy/server.rs:109-114`).
- **BR-D8** `/big-ok` MUST return status 200 with the same body shape
  as `/big` (`src/dummy/server.rs:117-119`).
- **BR-D9** `/sized` MUST read its size from the `bytes` query
  parameter, never from a path parameter
  (`src/dummy/server.rs:121-142`). The doc comment states the reason:
  no dependence on route-pattern syntax (`src/dummy/server.rs:135-136`).
- **BR-D10** `/sized` with `bytes` greater than
  `MAX_DRAINED_BODY_BYTES` MUST return 400 with body
  `bytes must not exceed {MAX_DRAINED_BODY_BYTES}`
  (`src/dummy/server.rs:145-151`).
- **BR-D11** `/sized` with `bytes` at or below the cap MUST return 500
  with a body of exactly `bytes` byte values `b'x'`. `bytes=0` MUST
  therefore return 500 with an empty body (`src/dummy/server.rs:152`).
- **BR-D12** `/sized` without a parseable `bytes` parameter is rejected
  by axum's `Query` extractor before the handler runs. The handler
  contains no manual handling for this case
  (`src/dummy/server.rs:140-142`). The exact rejection body is axum's,
  not this seam's. See open question Q-4.
- **BR-D13** Other HTTP methods and unknown paths are answered by axum
  routing defaults (no handler registers them). The exact responses
  are not specified in this seam. See open question Q-4.

### 6.2 Server lifecycle and the `router()` seam

- **BR-D14** `DummyServer::router()` MUST build the route table without
  binding a socket (`src/dummy/server.rs:16-40`).
  The caller owns binding, so the caller can bind port 0 and read back
  the OS-assigned address (`src/dummy/server.rs:18-22`).
- **BR-D15** The router MUST carry unit state: `.with_state(())`
  (`src/dummy/server.rs:39`).
- **BR-D16** `DummyServer::new(port)` MUST store the port unchanged
  (`src/dummy/server.rs:12-14`).
- **BR-D17** `DummyServer::run()` MUST bind `0.0.0.0:{port}` and serve
  until the server stops or fails (`src/dummy/server.rs:42-60`).
  It MUST NOT report the bound address. Port 0 is therefore useless
  through `run()`; callers that need an assigned port MUST use
  `router()` (see the doc comment at `src/dummy/server.rs:18-22`).
- **BR-D18** `run()` MUST log one line per route at startup
  (`src/dummy/server.rs:46-54`).
- **BR-D19** `run()` MUST return `Ok(())` only after `axum::serve`
  ends. A bind or serve failure MUST return `Err`
  (`src/dummy/server.rs:56-59`).
- **BR-D20** This seam MUST NOT provide a shutdown handle, state, or
  per-request logging in the handlers.

## 7. Behaviour rules — public library surface

- **BR-L1** The crate root MUST publish these modules as `pub mod`:
  `cli`, `core`, `dummy`, `export`, `metrics`, `runner`, `templates`,
  `tui` (`src/lib.rs:41-48`).
- **BR-L2** The crate root MUST re-export exactly five types
  (`src/lib.rs:50-53`):
  - `rustress::Config` (from `core::config`)
  - `rustress::Mode` (from `core::config`)
  - `rustress::ExperimentResult` (from `core::result`)
  - `rustress::StatsSnapshot` (from `core::snapshot`)
  - `rustress::LoadEngine` (from `runner`)
- **BR-L3** The export module MUST re-export `export_csv`,
  `export_json`, `export_summary` at `rustress::export::`
  (`src/export/mod.rs:7-9`). The submodules `csv`, `json`, `summary`
  MUST also be public (`src/export/mod.rs:3-5`).
- **BR-L4** The dummy module MUST re-export `DummyServer` at
  `rustress::dummy::DummyServer` (`src/dummy/mod.rs:5`).
  `BIG_BODY_BYTES` MUST be reachable as
  `rustress::dummy::server::BIG_BODY_BYTES`; the `dummy` module does
  not re-export it (`src/dummy/server.rs:156`).
- **BR-L5** The documented example in `src/lib.rs` MUST be a
  `no_run` doctest (`src/lib.rs:22`). It MUST construct a `Config`
  with `..Default::default()`, open a channel of capacity
  `STATS_CHANNEL_CAPACITY`, call `LoadEngine::new(cfg, tx)?`, and
  await `engine.run(...)` (`src/lib.rs:28-37`).
  The example MUST NOT execute under `cargo test --doc` beyond
  compilation. It targets `http://127.0.0.1:8080/fast`
  (`src/lib.rs:29`), so a runnable form needs a dummy server.
- **BR-L6** The crate MUST publish both a library and a binary named
  `rustress` (`Cargo.toml:16-22`). The subsystem table in the crate
  docs MUST list all eight modules (`src/lib.rs:9-18`).

## 8. Interface shape

### 8.1 Exporter functions

| Function | Signature | Meaning |
| :--- | :--- | :--- |
| `export_csv` | `fn(&[ExperimentResult], &str) -> anyhow::Result<()>` | Writes header + one JMeter-shaped row per result to `path` |
| `export_json` | `fn(&[ExperimentResult], &str) -> anyhow::Result<()>` | Writes the slice as a pretty JSON array |
| `export_summary` | `fn(usize, &StatsSnapshot, &str) -> anyhow::Result<()>` | Writes the 12-field aggregate object; first arg is the retained count |

Signatures: `src/export/csv.rs:25`, `src/export/json.rs:4`,
`src/export/summary.rs:11`.

### 8.2 `DummyServer`

| Item | Signature | Meaning |
| :--- | :--- | :--- |
| `DummyServer` | `pub struct` with private `port: u16` | Built-in target server handle |
| `new` | `fn new(port: u16) -> Self` | Stores the port; binds nothing |
| `router` | `pub fn router() -> Router` (associated fn, no `self`) | Builds the eight-route table without binding |
| `run` | `pub async fn run(&self) -> anyhow::Result<()>` | Binds `0.0.0.0:port` and serves until stopped or failed |
| `BIG_BODY_BYTES` | `pub const usize = 8 * 1024 * 1024` | Exact body size of `/big` and `/big-ok` |

Locations: `src/dummy/server.rs:7,12,29,42,156`.

### 8.3 Library root

| Item | Path | Meaning |
| :--- | :--- | :--- |
| `Config`, `Mode` | `rustress::Config`, `rustress::Mode` | Engine configuration and mode enum |
| `ExperimentResult` | `rustress::ExperimentResult` | One per-request result record |
| `StatsSnapshot` | `rustress::StatsSnapshot` | Authoritative counters snapshot |
| `LoadEngine` | `rustress::LoadEngine` | Load generation engine |

Locations: `src/lib.rs:50-53`.

## 9. Constants & bounds

| Constant | Value | Location | Role in this seam |
| :--- | :--- | :--- | :--- |
| `JMETER_HEADER` | 17 column names | `src/export/csv.rs:4-22` | CSV header row, fixed order |
| `BIG_BODY_BYTES` | `8 * 1024 * 1024` (8 MiB) | `src/dummy/server.rs:156` | `/big` and `/big-ok` body size |
| `MAX_DRAINED_BODY_BYTES` | `8 * 1024 * 1024` (8 MiB) | `src/core/constants.rs:20` | Upper bound for `/sized?bytes=N`; larger values get 400 |
| `MAX_CAPTURED_BODY_BYTES` | `2_048` | `src/core/constants.rs:17` | Capture boundary that `/sized` probes; not enforced in this seam |
| `RESULT_RING_CAPACITY` | `50_000` | `src/core/constants.rs:31` | Default retained window; bounds CSV/JSON size in CLI runs |

- **BR-B1** `BIG_BODY_BYTES` and `MAX_DRAINED_BODY_BYTES` MUST both
  equal 8 MiB today. No code ties the two constants together
  symbolically. `/big` uses the former; the `/sized` cap uses the latter.
- No bound in this seam limits the number of results an exporter
  writes. The input slice length or the snapshot counters alone decide
  the output size.

## 10. Errors & failure paths

- **BR-E1** All three exporters MUST return `anyhow::Result<()>`
  (`src/export/csv.rs:25`, `src/export/json.rs:4`,
  `src/export/summary.rs:11`). No typed error enum exists in this seam.
- **BR-E2** A destination in a missing directory, or a destination the
  process cannot open, MUST surface as `Err` from the first failing
  call (BR-F1, BR-F2). No directory is created automatically.
- **BR-E3** `DummyServer::run()` MUST return `Err` on bind failure
  (for example, port already in use) and on serve failure
  (`src/dummy/server.rs:56-57`).
- **BR-E4** A `/sized` request over the drain cap MUST NOT allocate the
  requested body. The handler returns 400 before constructing any body
  vector (`src/dummy/server.rs:145-151`).
- **BR-E5** No exporter MUST panic on empty input. Empty CSV yields a
  header-only file; empty JSON yields `[]`; summary with a default
  snapshot yields zero counts and `measurement_valid: true`.

## 11. Verification — observed coverage only

Coverage below is what the named test files actually assert.
This spec ran no tests.

### 11.1 Unit tests inside the seam

| Test | Location | Asserts |
| :--- | :--- | :--- |
| `export_csv_writes_jmeter_header` | `src/export/csv.rs:80` | Header row equals the 17 joined column names |
| `export_csv_writes_one_row_per_result` | `src/export/csv.rs:94` | Header + 2 rows; rows contain `200` and `500` |
| `export_json_round_trips` | `src/export/json.rs:34` | One record round-trips; `status == 200` |
| `summary_reports_authoritative_counts_not_ring_length` | `src/export/summary.rs:36` | `total_requests`, `p50_us`, `p99_us`, `results_evicted_from_ring` from snapshot |
| `summary_marks_a_shed_run_as_invalid` | `src/export/summary.rs:63` | `measurement_valid == false` and `dropped_scheduled == 42` when shed |

### 11.2 `tests/report_test.rs`

| Test | Asserts |
| :--- | :--- |
| `a_completed_run_reports_agree_with_its_live_counters` (`tests/report_test.rs:29`) | CSV header order, one row per retained result, `200` in every row; JSON decodes to the same count and statuses; summary totals equal the snapshot, `measurement_valid == true`, `results_evicted_from_ring == 0`, `0 < p50_us <= p99_us` |
| `a_shed_run_is_marked_invalid_in_the_written_summary` (`tests/report_test.rs:117`) | A saturated run writes `dropped_scheduled > 0` and `measurement_valid == false` |
| `an_over_capacity_run_reports_counters_not_the_retained_window` (`tests/report_test.rs:154`) | With 3,000,000 executed and 50,000 retained, summary shows counters, eviction count, and `p50_us`/`p99_us`/`max_us` conversions |

### 11.3 `tests/public_api_test.rs`

- **Observed**: version string shape (`:14`), `Config` serde round-trip
  (`:24`), `ExperimentResult` serde round-trip (`:42`), TOML config
  shape (`:73`), default `Config` validity (`:102`).
- **Not observed in this file**: any import through the crate-root
  re-exports of BR-L2. All imports use submodule paths
  (`rustress::core::config::...`, `rustress::core::result::...`).
  The root re-export `rustress::StatsSnapshot` is exercised elsewhere
  (`tests/scheduling_test.rs:329`, `tests/tui_run_test.rs:38`), outside
  the three files named for this mapping.

### 11.4 `tests/crash_safety_test.rs` (dummy and ring parts only)

| Test | Asserts (relevant part) |
| :--- | :--- |
| `body_of_exactly_the_capture_cap_is_complete_not_truncated` (`:59`) | `/sized?bytes=2048` serves a 2048-byte body the engine captures whole |
| `body_one_byte_past_the_capture_cap_is_marked_truncated` (`:97`) | `/sized?bytes=2049` serves 2049 bytes; capture truncates with marker |
| `an_oversized_body_is_drained_to_eof_and_every_byte_is_counted` (`:129`) | `/sized?bytes=100000` serves exactly 100,000 bytes |
| `retention_ring_holds_capacity_under_100k_results` (`:169`) | 100,000 pushes into capacity 16 retain 16, evict 99,984 |
| `error_status_is_recorded_alongside_the_captured_body` (`:253`) | `/sized` 500 status survives capture |
| `every_dispatched_request_produces_exactly_one_result` (`:284`) | `/sized?bytes=4096` run retains one result per request while under capacity |
| `an_oversized_fixture_request_is_refused_rather_than_served` (`:323`) | `/sized?bytes={cap+1}` returns 400, per BR-D10 |

### 11.5 Gaps observed in the mapped files

- No test in the mapped files asserts CSV column values beyond the
  header string and the presence of `200` / `500` substrings.
  Columns 11–14 and 16–17 (BR-C3 constants) are unasserted.
- No test in the mapped files covers write failure (BR-F1–BR-F6),
  missing directories, or partial files.
- No test in the mapped files exercises `/fast`, `/medium`, `/slow`,
  `/spike`, `/error`, `/big`, or `/big-ok` route behaviour directly.
  Only `/sized` and `/fast` (in `report_test.rs`) appear.
- No test in the mapped files asserts the exact 12-field summary key
  set (BR-S4). Tests assert individual keys only.
- No test in the mapped files asserts the summary percentile fields
  `p90_us` and `p95_us`.

## 12. Observed deviations vs `.agents/rules/backend-contracts.md`

Each item states the rule, then the contradicting code.

- **D-1 `/random` route does not exist.**
  Rule: routes include `/random` (`backend-contracts.md:28`).
  Code: `router()` registers eight routes and no `/random`
  (`src/dummy/server.rs:29-40`). `README.md:136` also lists `/random`.
- **D-2 Library errors are `anyhow`, not typed.**
  Rule: "Errors are typed (`thiserror`) at the library boundary;
  `anyhow` context is CLI-layer only" (`backend-contracts.md:13`).
  Code: all three exporters and `DummyServer::run()` return
  `anyhow::Result<()>` (`src/export/csv.rs:25`,
  `src/export/json.rs:4`, `src/export/summary.rs:11`,
  `src/dummy/server.rs:42`). These are public library functions.
- **D-3 File naming is not part of the export contract in code.**
  Rule: "Outputs: `<prefix>_<timestamp>.csv` … `.json`, and
  `_summary.json`" (`backend-contracts.md:23`).
  Code: exporters accept any caller path and apply no naming
  (BR-G1). The naming rule lives only in the CLI caller
  (`src/cli/commands/headless.rs:211-226`), so a library embedder
  bypasses it with no guardrail.
- **D-4 No schema version in any report.**
  Rule: "Schema changes are versioned and announced"
  (`backend-contracts.md:24`).
  Code: neither `summary.json` (BR-S7), nor the JSON array (BR-J1),
  nor the CSV (BR-C1) carries a version marker.
- **D-5 `summary.json` omits most authoritative snapshot fields.**
  Rule: summary carries "authoritative `StatsSnapshot` counters"
  (`backend-contracts.md:23`).
  Code: `bytes`, `mean_service_ms`, `avg_queue_wait_ms`,
  `status_codes`, `error_counts`, and `response_samples` are absent
  (BR-S8). Only totals, validity, and service-time percentiles ship.
- **D-6 Startup log overstates delay ranges by one millisecond.**
  Code log claims `/fast` 10–50 ms, `/medium` 100–300 ms,
  `/slow` 1000–2000 ms (`src/dummy/server.rs:47-49`).
  Code reality: exclusive ranges end at 49 / 299 / 1999 (BR-D4).
- **D-7 Dummy binds all interfaces, not loopback.**
  Code: `run()` binds `0.0.0.0:{port}` (`src/dummy/server.rs:45`).
  The stated purpose is local self-testing (`src/dummy/mod.rs:1`),
  and no rule in `backend-contracts.md` §4 requires loopback.
  Recorded as an observed exposure, not a rule breach.
- **D-8 CSV placeholder columns contradict the "JMeter-compatible"
  claim.** Doc: "JMeter-compatible CSV" (`src/export/csv.rs:3`).
  Code: `URL` is always empty, `sentBytes`/`IdleTime`/`Connect` are
  always `0`, and thread counts are always `1` (BR-C3).
- **D-9 `BIG_BODY_BYTES` has no module-level re-export.**
  `src/dummy/mod.rs:5` re-exports only `DummyServer`.
  The constant is public only through `dummy::server`
  (`src/dummy/server.rs:156`). Tests import it by that long path
  (`tests/throughput_bytes_test.rs:27`).

Deviations D-1, D-2, D-3, D-4, D-6, D-8, D-9 are factual mismatches
between rule text and code. D-5 is a partial conformance gap.
D-7 is an observed risk with no contradicting rule.

## 13. Open questions

- **Q-1** Was `/random` removed deliberately, or is it missing by
  accident? No code or doc in the seam states this.
- **Q-2** Should CSV placeholder columns carry real values (`URL`,
  sent bytes, thread counts), or is the current constant output the
  intended contract? Open.
- **Q-3** Should `summary.json` gain `bytes`, `mean_service_ms`,
  status distribution, and a schema `version` field? Open.
- **Q-4** What exact response bodies do axum 0.7 defaults emit for
  unknown paths, disallowed methods, and unparseable `/sized` queries
  (BR-D12, BR-D13)? Not specified in this seam. Open.
- **Q-5** Is one-second timestamp collision (BR-N5) acceptable, or
  must repeated same-prefix runs in one second keep separate files?
  Open.
- **Q-6** Should `BIG_BODY_BYTES` and `MAX_DRAINED_BODY_BYTES` share
  one constant? Today both equal 8 MiB by coincidence of value
  (BR-B1). Open.
- **Q-7** Must the dummy bind loopback only (D-7)? Open.
- **Q-8** Should export failures clean up partial files (BR-F3,
  BR-F5), or is a partial artifact acceptable? Open.

## 14. Appendix — candidate ADRs embodied in this seam

- **ADR candidate A — Summary authority split.** `summary.json` totals
  and percentiles come from `StatsSnapshot` counters, while CSV/JSON
  export only the retained ring window, and the summary states both
  counts (`results_retained`, `results_evicted_from_ring`).
  Embodied at `src/export/summary.rs:6-19`.
- **ADR candidate B — `router()` testability seam.** The dummy exposes
  its route table without binding, so tests bind ephemeral ports and
  read back the assigned address. Embodied at
  `src/dummy/server.rs:16-29`.
- **ADR candidate C — Exact-size fixture via query parameter.**
  `/sized?bytes=N` serves an exactly sized 500 body, sized through a
  query parameter rather than a path parameter, capped at the drain
  limit so the fixture cannot become the hazard it detects.
  Embodied at `src/dummy/server.rs:127-153`.
