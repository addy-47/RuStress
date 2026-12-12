# RuStress 0.1.2 — Core & Config Specification

> **Phase 1 target (0.1.3) — source of truth.** Where this text describes 0.1.2 behaviour that conflicts with the block below, the block wins and the described behaviour is a defect ticketed for removal. Locked decisions: `#[serde(deny_unknown_fields)]`; `saturating_add` in `total_duration()`; `MAX_DURATION_SECS` (604800) on steady/ramp-up/ramp-down and total; `MAX_THINK_TIME_MS` (300000), default `think_time_ms = 0`, dead `DEFAULT_THINK_TIME_MS` deleted; validate `headers.len() <= MAX_REQUEST_HEADERS`, non-empty valid method, non-blank `command`, non-empty host after scheme (bare `http://` rejected); dead pool constants deleted. Deviation sections below become the Phase 1 defect list, not accepted behaviour.


| Item | Value |
| :--- | :--- |
| Version | 0.1.2 |
| Status | Current-state (as-is) |
| Seam | Core & Config |
| Source files | `src/core/config.rs`, `src/core/constants.rs`, `src/core/mod.rs` |
| Cross-reference only | `src/core/snapshot.rs`, `src/core/result.rs` (metrics seam, not specced here) |
| Evidence tests | Unit tests in `src/core/config.rs`; `tests/config_test.rs` |
| Context rules | `PRODUCT.md`; `.agents/rules/architecture-invariants.md`; `.agents/rules/backend-contracts.md`; `.agents/rules/load-testing-domain.md` |

Code is the single source of truth for this spec.
If a rule or document disagrees with the code, this spec states the code behaviour.
Section 9 lists each disagreement with a file and line reference.
The author ran no cargo command for this spec.
Section 8 reports observed test coverage only.

## 1. Intent and scope

### 1.1 Intent

- The seam defines the load-test configuration contract.
- The seam defines every named numeric and string constant for the crate.
- Any embedder or operator uses this contract to build a runnable configuration.
- Validation rejects values that deadlock the engine or exhaust host resources (`src/core/config.rs:137-138`).

### 1.2 In scope

- `Mode` and `Config` public shapes (`src/core/config.rs:13-105`).
- `Config::default`, `Config::total_duration`, and `Config::validate` (`src/core/config.rs:107-221`).
- Serde defaults and serde names on `Config` and `Mode`.
- Every constant in `src/core/constants.rs:1-206`.
- The re-exports in `src/core/mod.rs:6-13` for `Config` and `Mode`.

### 1.3 Out of scope

- Runner scheduling, ramp shapes, permits, and task spawning.
- HTTP client behaviour, URL parsing at request time, and connection pooling.
- Template rendering, `@file` body reads, and header handling at request time.
- CLI flag definitions and CLI-to-file precedence in `src/cli/`.
- `StatsSnapshot` (`src/core/snapshot.rs:6-39`) and `ExperimentResult` (`src/core/result.rs:7-44`).
- Report export, TUI display, and terminal safety.

The out-of-scope items appear here only as named consumers or deviation evidence.

## 2. Vocabulary

### 2.1 Load modes

| Term | Meaning in code | Evidence |
| :--- | :--- | :--- |
| Open loop | Target RPS with time-based scheduling. Iterations start on a wall-clock schedule. | `Mode::Rps` comment, `src/core/config.rs:17` |
| Closed loop | Fixed virtual users loop. A new iteration starts only after the previous one finishes. | `Mode::Users` comment, `src/core/config.rs:20` |
| Script mode | HTTP mode is replaced by a shell `command`. The run needs no target URL. | `command` field, `src/core/config.rs:73-74`; test at `src/core/config.rs:329-341` |

- The code names open loop `Rps`.
- The code names closed loop `Users`.
- Serde writes these names as `"rps"` and `"users"` (`src/core/config.rs:15`).
- `Mode::Rps` is the derived default variant (`src/core/config.rs:18-19`).

### 2.2 Every `Config` field

| Field | Type | Meaning | Default source |
| :--- | :--- | :--- | :--- |
| `url` | `String` | Target URL. Empty string means no HTTP target. | `""` in `Config::default` (`src/core/config.rs:110`) |
| `method` | `String` | HTTP method text, for example `GET` or `POST`. The code checks no allowlist. | `"GET"` via `DEFAULT_METHOD` (`src/core/constants.rs:74`) |
| `body` | `Option<String>` | Request body text. The doc comment also names an `@file.json` form. This seam reads no file. | `None` (`src/core/config.rs:112`) |
| `headers` | `IndexMap<String, String>` | HTTP headers. Insertion order is preserved by `IndexMap`. | Empty map (`src/core/config.rs:113`) |
| `target_rps` | `u32` | Target requests per second in open-loop mode. | `100` via `DEFAULT_TARGET_RPS` (`src/core/constants.rs:83`) |
| `steady_dur_secs` | `u64` | Steady-state duration in seconds. | `30` via `DEFAULT_DURATION_SECS` (`src/core/constants.rs:80`) |
| `ramp_up_secs` | `u64` | Ramp-up duration in seconds. | `0` (`src/core/config.rs:116`) |
| `ramp_down_secs` | `u64` | Ramp-down duration in seconds. | `0` (`src/core/config.rs:117`) |
| `timeout_secs` | `u64` | Whole-request timeout in seconds. | `30` via `DEFAULT_TIMEOUT_SECS` (`src/core/constants.rs:77`) |
| `mode` | `Mode` | Load generation mode, `Rps` or `Users`. | `Mode::Rps` (`src/core/config.rs:119`) |
| `num_users` | `u32` | Virtual user count in closed-loop mode. | `10` via `DEFAULT_NUM_USERS` (`src/core/constants.rs:86`) |
| `think_time_ms` | `u64` | Pause between closed-loop iterations, in milliseconds. | `0` (`src/core/config.rs:121`) |
| `command` | `Option<String>` | Shell command for script mode. `Some(_)` marks script mode for URL validation. | `None` (`src/core/config.rs:122`) |
| `out_prefix` | `Option<String>` | Output file prefix for reports. This seam writes no file. | `None` (`src/core/config.rs:123`) |
| `max_concurrency` | `u32` | Maximum in-flight requests. The field doc restricts this bound to open-loop mode (`src/core/config.rs:79-84`). | `128` via `DEFAULT_MAX_CONCURRENCY` (`src/core/constants.rs:150`) |
| `pool_max_idle_per_host` | `u32` | Maximum idle connections retained per host after a request finishes. | `64` via `DEFAULT_POOL_MAX_IDLE_PER_HOST` (`src/core/constants.rs:176`) |
| `pool_idle_timeout_secs` | `u64` | Seconds an unused pooled connection stays warm. | `15` via `DEFAULT_POOL_IDLE_TIMEOUT_SECS` (`src/core/constants.rs:183`) |

- `Config` has 17 fields (`src/core/config.rs:26-105`).
- Every field is `pub`.
- No field carries a `#[serde(alias)]` attribute.
- The struct sets no `deny_unknown_fields` attribute.

### 2.3 Every named constant group

| Group | Constants | Lines |
| :--- | :--- | :--- |
| Identity | `VERSION`, `APP_NAME` | `src/core/constants.rs:2-5` |
| Request-body capture limits | `MAX_CAPTURED_BODY_BYTES`, `MAX_DRAINED_BODY_BYTES` | `src/core/constants.rs:16-20` |
| Result retention limits | `RESULT_RING_CAPACITY`, `MAX_TRACKED_ERROR_KEYS`, `MAX_CACHED_TEMPLATE_FILES`, `MAX_TEMPLATE_FILE_BYTES`, `ERROR_KEY_OVERFLOW_LABEL` | `src/core/constants.rs:30-51` |
| Scheduling limits | `MIN_ALLOWED_CONCURRENCY`, `MAX_ALLOWED_CONCURRENCY`, `MAX_ALLOWED_USERS`, `MAX_ALLOWED_RPS` | `src/core/constants.rs:57-67` |
| Defaults | `DEFAULT_METHOD`, `DEFAULT_TIMEOUT_SECS`, `DEFAULT_DURATION_SECS`, `DEFAULT_TARGET_RPS`, `DEFAULT_NUM_USERS`, `MAX_REQUEST_TIMEOUT_SECS`, `DRAIN_GRACE_SECS`, `DEFAULT_THINK_TIME_MS`, `STATS_CHANNEL_CAPACITY`, `DEFAULT_MAX_CONCURRENCY` | `src/core/constants.rs:73-150` |
| Connection pool | `MAX_IDLE_CONNS_PER_HOST`, `MAX_IDLE_CONNS`, `MAX_CONNS_PER_HOST`, `DEFAULT_POOL_MAX_IDLE_PER_HOST`, `DEFAULT_POOL_IDLE_TIMEOUT_SECS`, `MAX_POOL_IDLE_TIMEOUT_SECS` | `src/core/constants.rs:156-187` |
| Telemetry cadence | `STATS_UPDATE_INTERVAL_MS`, `PROGRESS_UPDATE_INTERVAL_MS` | `src/core/constants.rs:193-197` |
| Histogram bounds | `HISTOGRAM_LOW_US`, `HISTOGRAM_HIGH_US`, `HISTOGRAM_SIGFIGS` | `src/core/constants.rs:203-206` |

- Only the scheduling, timeout, and pool constants bound `Config` fields in `validate()`.
- The other groups are fixed internal bounds for other seams.
- Section 6 gives the value and stated reason for every constant.

## 3. User stories

| ID | Story |
| :--- | :--- |
| CC-1 | As an operator, I start from `Config::default()`. I set a URL. I get a runnable open-loop configuration. |
| CC-2 | As an embedder, I call `validate()` once. I receive every violation in one list. I fix all violations before I retry. |
| CC-3 | As an operator, I set `mode` to `Users`. I set `num_users` above zero. Zero users fails validation. |
| CC-4 | As an operator, I set `command` to `Some(_)`. I leave `url` empty. Validation skips the URL requirement. |
| CC-5 | As an operator, I load a partial TOML file. Missing fields take serde defaults. A missing `url` key fails deserialization. |
| CC-6 | As an operator, I set a field to its documented maximum. Validation accepts the maximum. Validation rejects maximum plus one for the tested fields. |
| CC-7 | As an embedder, I call `total_duration()`. I receive ramp-up plus steady plus ramp-down, in seconds. |
| CC-8 | As an operator, I raise `max_concurrency`. I raise in-flight requests only. I raise `pool_max_idle_per_host` to retain more idle sockets. |

## 4. Behaviour rules

### 4.1 Defaults and serde shape

- **CC-R1.** When no code sets a field, the system shall build `Config::default()` with `method` `"GET"`, `target_rps` `100`, `steady_dur_secs` `30`, `timeout_secs` `30`, `mode` `Rps`, `num_users` `10`, `max_concurrency` `128`, `pool_max_idle_per_host` `64`, and `pool_idle_timeout_secs` `15` (`src/core/config.rs:107-128`).
- **CC-R2.** When no code sets a field, the system shall build ramp durations and `think_time_ms` as `0`.
- **CC-R3.** When no code sets a field, the system shall build `url` as `""`, `body` as `None`, `command` as `None`, and `out_prefix` as `None`.
- **CC-R4.** When deserialization omits `method`, `target_rps`, `steady_dur_secs`, `timeout_secs`, `num_users`, `max_concurrency`, `pool_max_idle_per_host`, or `pool_idle_timeout_secs`, the system shall apply the same named default as `Config::default()` (`src/core/config.rs:31-104,232-262`).
- **CC-R5.** When deserialization omits `headers`, `ramp_up_secs`, `ramp_down_secs`, `think_time_ms`, or `mode`, the system shall apply the zero value, the empty map, or `Mode::Rps` (`src/core/config.rs:38-71`).
- **CC-R6.** When deserialization omits `body`, `command`, or `out_prefix`, these `Option` fields carry no `#[serde(default)]` attribute (`src/core/config.rs:34-35,73-77`).
- **CC-R7.** When deserialization omits `url`, the system shall fail deserialization. `url` is a plain `String` with no serde default attribute (`src/core/config.rs:27-28`).
- **CC-R8.** When serde writes `Mode`, the system shall write `"rps"` for `Rps` and `"users"` for `Users` (`src/core/config.rs:15-22`).

### 4.2 Duration arithmetic

- **CC-R9.** While a caller reads `total_duration()`, the system shall return `ramp_up_secs + steady_dur_secs + ramp_down_secs`, converted from seconds (`src/core/config.rs:133-135`).
- **CC-R10.** The code shall set no maximum for `ramp_up_secs`, `steady_dur_secs`, or `ramp_down_secs` in `validate()`.
- **CC-R11.** The code shall add the three `u64` values directly. The code performs no checked or saturating addition in this seam.

### 4.3 `validate()` rules per field

`validate()` checks fields in this fixed order: `target_rps`, `num_users`, `steady_dur_secs`, `max_concurrency`, `pool_max_idle_per_host`, `pool_idle_timeout_secs`, `timeout_secs`, then `url`/`command` (`src/core/config.rs:139-220`).

- **CC-R12.** If `mode` is `Rps` and `target_rps` is `0`, the system shall add the error `"target_rps must be greater than 0 in RPS mode"` (`src/core/config.rs:142-144`).
- **CC-R13.** If `target_rps` exceeds `1_000_000`, the system shall add an error that names the limit and the value. This check runs in both modes (`src/core/config.rs:145-150`).
- **CC-R14.** If `mode` is `Users` and `num_users` is `0`, the system shall add the error `"num_users must be greater than 0 in Users mode"` (`src/core/config.rs:152-154`).
- **CC-R15.** If `num_users` exceeds `100_000`, the system shall add an error that names the limit and the value. This check runs in both modes (`src/core/config.rs:155-160`).
- **CC-R16.** If `steady_dur_secs` is `0`, the system shall add an error in both modes and in script mode (`src/core/config.rs:162-164`).
- **CC-R17.** If `max_concurrency` is below `1`, the system shall add an error that names the minimum and the value (`src/core/config.rs:168-173`).
- **CC-R18.** If `max_concurrency` exceeds `100_000`, the system shall add an error that names the limit and the value (`src/core/config.rs:174-179`).
- **CC-R19.** The bounds in CC-R17 and CC-R18 run in both modes. The field doc states open-loop intent only (`src/core/config.rs:79-84`).
- **CC-R20.** If `pool_max_idle_per_host` is `0`, the system shall add an error (`src/core/config.rs:181-183`).
- **CC-R21.** If `pool_max_idle_per_host` exceeds `2_000`, the system shall add an error that names the limit and the value (`src/core/config.rs:184-189`).
- **CC-R22.** If `pool_idle_timeout_secs` exceeds `300`, the system shall add an error that names the limit and the value (`src/core/config.rs:190-195`).
- **CC-R23.** The code shall set no lower bound for `pool_idle_timeout_secs`. Zero passes this check.
- **CC-R24.** If `timeout_secs` is `0`, the system shall add an error (`src/core/config.rs:197-199`).
- **CC-R25.** If `timeout_secs` exceeds `300`, the system shall add an error that names the limit and the value (`src/core/config.rs:199-204`).
- **CC-R26.** The timeout checks use `else if`. One `timeout_secs` value produces at most one timeout error.

### 4.4 URL and script-mode rules

- **CC-R27.** If `url` is empty and `command` is `None`, the system shall add the error `"either url or command must be specified"` (`src/core/config.rs:206-207`).
- **CC-R28.** If `url` is empty and `command` is `Some(_)`, the system shall skip the scheme check (`src/core/config.rs:206-213`).
- **CC-R29.** If `url` is non-empty and lacks an `http://` or `https://` prefix, the system shall add an error that quotes the URL (`src/core/config.rs:208-213`).
- **CC-R30.** The scheme check in CC-R29 runs even when `command` is `Some(_)`. The branch tests `url` emptiness before it tests scheme (`src/core/config.rs:206-213`).
- **CC-R31.** While the system checks the scheme, the system shall compare the ASCII-lowercased URL prefix. `"HTTP://host"` passes (`src/core/config.rs:227-230`).
- **CC-R32.** The scheme check is prefix-only. The code parses no host, port, or path in this seam (`src/core/config.rs:223-230`).
- **CC-R33.** The presence test for `command` is `is_none()`. `Some("")` counts as present (`src/core/config.rs:206`).
- **CC-R34.** In script mode, the system shall still apply every numeric bound in CC-R12 to CC-R26. The code has no script-mode early return (`src/core/config.rs:139-220`; test at `src/core/config.rs:343-361`).

### 4.5 Fields with no validation rule

- **CC-R35.** The system shall apply no check in `validate()` to `method`, `body`, `headers`, `ramp_up_secs`, `ramp_down_secs`, `think_time_ms`, `command` content, or `out_prefix`.
- **CC-R36.** The system shall accept an empty `method` string. The code performs no method check.
- **CC-R37.** The system shall accept any `think_time_ms` value, including `u64::MAX`. No named maximum bounds this field in `validate()`.
- **CC-R38.** The system shall accept any header count and any header key or value text. `validate()` reads no header field.

## 5. Interface shape

### 5.1 Public types and functions

| Item | Shape | Location |
| :--- | :--- | :--- |
| `Mode` | `pub enum Mode { Rps, Users }`, derives `Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize` | `src/core/config.rs:13-22` |
| `Config` | `pub struct Config`, derives `Debug, Clone, Serialize, Deserialize`, 17 `pub` fields | `src/core/config.rs:24-105` |
| `Config::default` | `fn default() -> Self` via `impl Default for Config` | `src/core/config.rs:107-129` |
| `total_duration` | `pub fn total_duration(&self) -> Duration` | `src/core/config.rs:133-135` |
| `validate` | `pub fn validate(&self) -> Result<(), Vec<String>>` | `src/core/config.rs:139` |
| `has_http_scheme` | `fn has_http_scheme(url: &str) -> bool` (private) | `src/core/config.rs:227-230` |
| Default helpers | `default_method`, `default_target_rps`, `default_duration`, `default_timeout`, `default_num_users`, `default_max_concurrency`, `default_pool_max_idle_per_host`, `default_pool_idle_timeout` (all private) | `src/core/config.rs:232-262` |
| Re-exports | `pub use config::{Config, Mode};` | `src/core/mod.rs:11` |
| Constants module | `pub mod constants;` | `src/core/mod.rs:7` |

### 5.2 Invariants

- A configuration is valid only if `validate()` returns `Ok(())` (`src/core/config.rs:215-219`).
- Every field is `pub`. Rust type rules enforce no invariant on a constructed `Config`.
- `Config::default()` returns an invalid configuration. Its `url` is empty and `command` is `None`.
- Callers must call `validate()` themselves at this seam. This seam calls no validator internally.
- The doc comment states the leaf intent: `core` contains behaviour no wider than validation and serialisation (`src/core/mod.rs:3-4`).
- The scheme helper stays dependency-free by design. Full parsing belongs to the HTTP client (`src/core/config.rs:225-226`).

## 6. Constants and bounds table

Values below are exact code values. The "why" column restates only the doc comment in `src/core/constants.rs`.

| Name | Value | Type | Why (doc comment) | Location |
| :--- | :--- | :--- | :--- | :--- |
| `VERSION` | `env!("CARGO_PKG_VERSION")` | `&str` | Application version | `src/core/constants.rs:2` |
| `APP_NAME` | `"rustress"` | `&str` | Application name | `src/core/constants.rs:5` |
| `MAX_CAPTURED_BODY_BYTES` | `2_048` | `usize` | Max bytes of a response body retained for error diagnostics | `src/core/constants.rs:17` |
| `MAX_DRAINED_BODY_BYTES` | `8 * 1024 * 1024` | `u64` | Max bytes drained from one response body before drop | `src/core/constants.rs:20` |
| `RESULT_RING_CAPACITY` | `50_000` | `usize` | Per-request results retained for report export; fixed ring, memory independent of request count | `src/core/constants.rs:31` |
| `MAX_TRACKED_ERROR_KEYS` | `64` | `usize` | Max distinct error message keys before folding into a bucket | `src/core/constants.rs:34` |
| `MAX_CACHED_TEMPLATE_FILES` | `256` | `usize` | Max distinct files in template cache; bounds worst case to a few megabytes | `src/core/constants.rs:42` |
| `MAX_TEMPLATE_FILE_BYTES` | `64 * 1024 * 1024` | `u64` | Largest file the template cache reads into memory | `src/core/constants.rs:48` |
| `ERROR_KEY_OVERFLOW_LABEL` | `"(other)"` | `&str` | Label for error keys beyond `MAX_TRACKED_ERROR_KEYS` | `src/core/constants.rs:51` |
| `MIN_ALLOWED_CONCURRENCY` | `1` | `u32` | Lowest accepted `max_concurrency`; zero deadlocks the engine | `src/core/constants.rs:58` |
| `MAX_ALLOWED_CONCURRENCY` | `100_000` | `u32` | Highest accepted `max_concurrency` | `src/core/constants.rs:61` |
| `MAX_ALLOWED_USERS` | `100_000` | `u32` | Highest accepted `num_users` in closed-loop mode | `src/core/constants.rs:64` |
| `MAX_ALLOWED_RPS` | `1_000_000` | `u32` | Highest accepted `target_rps` in open-loop mode | `src/core/constants.rs:67` |
| `DEFAULT_METHOD` | `"GET"` | `&str` | Default HTTP method | `src/core/constants.rs:74` |
| `DEFAULT_TIMEOUT_SECS` | `30` | `u64` | Default request timeout in seconds | `src/core/constants.rs:77` |
| `DEFAULT_DURATION_SECS` | `30` | `u64` | Default test duration in seconds | `src/core/constants.rs:80` |
| `DEFAULT_TARGET_RPS` | `100` | `u32` | Default target RPS | `src/core/constants.rs:83` |
| `DEFAULT_NUM_USERS` | `10` | `u32` | Default virtual users | `src/core/constants.rs:86` |
| `MAX_REQUEST_TIMEOUT_SECS` | `300` | `u64` | Longest whole-request timeout; an unbounded timeout traps the TUI in raw mode | `src/core/constants.rs:95` |
| `DRAIN_GRACE_SECS` | `30` | `u64` | Grace after cancellation before the drain barrier stops waiting | `src/core/constants.rs:102` |
| `DEFAULT_THINK_TIME_MS` | `1000` | `u64` | Default think time in milliseconds | `src/core/constants.rs:105` |
| `STATS_CHANNEL_CAPACITY` | `64` | `usize` | Bounded stats channel; a stalled consumer must not retain every tick | `src/core/constants.rs:116` |
| `DEFAULT_MAX_CONCURRENCY` | `128` | `u32` | Default in-flight ceiling; sets peak memory on large bodies (measured table in doc comment) | `src/core/constants.rs:150` |
| `MAX_IDLE_CONNS_PER_HOST` | `2_000` | `usize` | Max idle connections per host | `src/core/constants.rs:157` |
| `MAX_IDLE_CONNS` | `2_000` | `usize` | Max total idle connections | `src/core/constants.rs:160` |
| `MAX_CONNS_PER_HOST` | `2_000` | `usize` | Max connections per host | `src/core/constants.rs:163` |
| `DEFAULT_POOL_MAX_IDLE_PER_HOST` | `64` | `usize` | Default idle connections per host; independent of `max_concurrency` | `src/core/constants.rs:176` |
| `DEFAULT_POOL_IDLE_TIMEOUT_SECS` | `15` | `u64` | Default seconds an unused connection stays warm | `src/core/constants.rs:183` |
| `MAX_POOL_IDLE_TIMEOUT_SECS` | `300` | `u64` | Upper bound on `pool_idle_timeout_secs` | `src/core/constants.rs:187` |
| `STATS_UPDATE_INTERVAL_MS` | `100` | `u64` | Stats update interval in milliseconds | `src/core/constants.rs:194` |
| `PROGRESS_UPDATE_INTERVAL_MS` | `200` | `u64` | Headless progress bar interval in milliseconds | `src/core/constants.rs:197` |
| `HISTOGRAM_LOW_US` | `1` | `u64` | Histogram low bound, 1 microsecond | `src/core/constants.rs:204` |
| `HISTOGRAM_HIGH_US` | `600_000_000` | `u64` | Histogram high bound, 10 minutes | `src/core/constants.rs:205` |
| `HISTOGRAM_SIGFIGS` | `3` | `u8` | Histogram significant figures | `src/core/constants.rs:206` |

- The file defines 34 constants.
- `validate()` imports 15 of these constants (`src/core/config.rs:5-11`).
- `validate()` applies `MAX_IDLE_CONNS_PER_HOST as u32` for the `pool_max_idle_per_host` ceiling (`src/core/config.rs:184`).
- `Config::default()` and the serde helpers read the `DEFAULT_*` constants listed in section 4.1.

## 7. Errors and failure paths

- **CC-E1.** When no rule fails, `validate()` returns `Ok(())` (`src/core/config.rs:215-217`).
- **CC-E2.** When any rule fails, `validate()` returns `Err(Vec<String>)`. Each string names one violated rule (`src/core/config.rs:218-219`).
- **CC-E3.** The system shall collect all violations. The code pushes errors into one vector. The code returns no error early (`src/core/config.rs:140-220`).
- **CC-E4.** Errors appear in the fixed check order of section 4.3. The code pushes in that order.
- **CC-E5.** Error text is plain formatted strings. Max errors embed the limit and the received value, for example `"target_rps must be at most {MAX_ALLOWED_RPS} (got {})"` (`src/core/config.rs:146-149`).
- **CC-E6.** The zero errors for `target_rps` and `num_users` embed no received value. The value is fixed at zero in those branches.
- **CC-E7.** The scheme error embeds the received URL (`src/core/config.rs:209-212`).
- **CC-E8.** `validate()` returns `Vec<String>`, not a typed error enum. This seam defines no error type (`src/core/config.rs:139`).
- **CC-E9.** Missing `url` in TOML fails at serde deserialization, before `validate()` runs (CC-R7).
- **CC-E10.** `total_duration()` performs unchecked `u64` addition (CC-R11). This seam defines no overflow error path.

## 8. Verification: observed test coverage

Coverage below is observed in source. The author executed no test for this spec.

### 8.1 Unit tests in `src/core/config.rs`

| Test | Lines | Rules covered |
| :--- | :--- | :--- |
| `test_default_config` | `src/core/config.rs:269-275` | CC-R1 (method, rate, duration, mode only) |
| `test_total_duration` | `src/core/config.rs:278-286` | CC-R9 (5 + 30 + 5 = 40) |
| `test_validate_empty_url_and_command` | `src/core/config.rs:289-292` | CC-R27 |
| `test_validate_rps_zero` | `src/core/config.rs:295-303` | CC-R12 |
| `test_validate_users_zero` | `src/core/config.rs:306-314` | CC-R14 |
| `test_validate_ok` | `src/core/config.rs:317-326` | Valid `Rps` baseline |
| `a_script_run_needs_no_url` | `src/core/config.rs:329-341` | CC-R28 |
| `a_script_run_still_validates_every_other_bound` | `src/core/config.rs:344-361` | CC-R34 (asserts exactly one error) |
| `the_scheme_check_is_case_insensitive` | `src/core/config.rs:364-375` | CC-R31 |
| `a_non_http_scheme_is_rejected` | `src/core/config.rs:378-390` | CC-R29 (`ftp://`, `file:///`, `//host`) |
| `every_documented_maximum_is_itself_accepted` | `src/core/config.rs:393-408` | CC-R13, CC-R15, CC-R18, CC-R25 at the maximum |
| `one_past_each_documented_maximum_is_rejected` | `src/core/config.rs:411-461` | CC-R13, CC-R15, CC-R18, CC-R25 at maximum + 1 |
| `the_minimum_concurrency_is_accepted_and_one_below_it_is_not` | `src/core/config.rs:464-478` | CC-R17 |

### 8.2 Integration tests in `tests/config_test.rs`

| Test | Lines | Rules covered |
| :--- | :--- | :--- |
| `zero_concurrency_is_rejected_at_construction` | `tests/config_test.rs:55-63` | CC-R17 via `LoadEngine::new` |
| `concurrency_above_the_ceiling_is_rejected_at_construction` | `tests/config_test.rs:68-73` | CC-R18 via `LoadEngine::new` |
| `zero_target_rps_is_rejected_at_construction` | `tests/config_test.rs:78-83` | CC-R12 via `LoadEngine::new` |
| `target_rps_above_the_ceiling_is_rejected_at_construction` | `tests/config_test.rs:88-93` | CC-R13 via `LoadEngine::new` |
| `zero_users_is_rejected_at_construction` | `tests/config_test.rs:97-103` | CC-R14 via `LoadEngine::new` |
| `users_above_the_ceiling_are_rejected_at_construction` | `tests/config_test.rs:107-113` | CC-R15 via `LoadEngine::new` |
| `zero_timeout_is_rejected_at_construction` | `tests/config_test.rs:118-123` | CC-R24 via `LoadEngine::new` |
| `zero_duration_is_rejected_at_construction` | `tests/config_test.rs:128-133` | CC-R16 via `LoadEngine::new` |
| `a_relative_url_is_rejected_at_construction` | `tests/config_test.rs:138-143` | CC-R29 via `LoadEngine::new` |
| `every_violation_is_reported_not_just_the_first` | `tests/config_test.rs:150-173` | CC-E3 (five fields named in one reason) |
| `a_valid_configuration_is_accepted` | `tests/config_test.rs:180-195` | Valid baseline via `LoadEngine::new` |
| `the_boundary_values_of_every_bound_are_accepted` | `tests/config_test.rs:202-230` | CC-R13, CC-R15, CC-R18, CC-R25, CC-R17 at bounds |
| `a_timeout_above_the_ceiling_is_rejected_at_construction` | `tests/config_test.rs:389-397` | CC-R25 via `LoadEngine::new` |
| `config_file_body_and_out_prefix_survive_a_cli_run_that_passes_neither` | `tests/config_test.rs:237-272` | Serde file fields for `body`, `out_prefix`, `url`, `target_rps`, `steady_dur_secs`, `max_concurrency`, `method`, `headers` |
| `an_explicit_flag_overrides_the_config_file` | `tests/config_test.rs:278-308` | CLI precedence (CLI seam, observed here only) |
| `the_users_flag_selects_closed_loop` | `tests/config_test.rs:312-317` | `Mode::Users` selection via CLI (CLI seam, observed here only) |

### 8.3 Observed coverage gaps

- No test in the two files above covers CC-R20 (`pool_max_idle_per_host` zero).
- No test in the two files above covers CC-R21 (`pool_max_idle_per_host` above `2_000`).
- No test in the two files above covers CC-R22 (`pool_idle_timeout_secs` above `300`).
- No test in the two files above covers CC-R23 (zero pool idle timeout passes).
- No test covers a bare `"http://"` prefix with no host (CC-R32).
- No test covers `Some("")` as `command` (CC-R33).
- No test covers `total_duration()` overflow (CC-R11).
- No test covers missing-`url` deserialization failure (CC-R7).
- A grep of `tests/` for `pool_max_idle_per_host` and `pool_idle_timeout_secs` returns no match.

## 9. Observed deviations vs rules

Each item states code behaviour first. The rule citation follows.

- **DV-1 — `think_time_ms` has no bound, no CLI flag, and an unused default constant.**
  The field has no check in `validate()` (`src/core/config.rs:69-71,139-220`).
  `DEFAULT_THINK_TIME_MS` is `1000` (`src/core/constants.rs:105`), but `Config::default()` sets `0` (`src/core/config.rs:121`) and serde uses plain `#[serde(default)]` (`src/core/config.rs:70`).
  No `think_time` field exists in `src/cli/args.rs:33-112`.
  This conflicts with `backend-contracts.md` §2 (every bounds-bearing field has a constant, a justified value, and a `validate()` rule) and `load-testing-domain.md` §4 rule 3 (every `Config` field is CLI-exposed).
- **DV-2 — Duration fields have no maximum.**
  `validate()` checks only `steady_dur_secs > 0` (`src/core/config.rs:162-164`).
  `ramp_up_secs` and `ramp_down_secs` have no check at all.
  `total_duration()` adds all three unchecked (`src/core/config.rs:133-135`).
  This conflicts with `backend-contracts.md` §2 and `architecture-invariants.md` §3 (a bound needs a named constant, a validation rule, and a crash-safety test).
- **DV-3 — Several fields have no validation rule.**
  `validate()` reads no `method`, `body`, `headers`, `ramp_*`, `think_time_ms`, `command` content, or `out_prefix` (`src/core/config.rs:139-220`).
  Header count and sizes carry no bound in this seam.
  This conflicts with `backend-contracts.md` §2 for bounds-bearing fields, and leaves the `architecture-invariants.md` §1 bounded-memory property unenforced at config level for headers.
- **DV-4 — Three constants have no use in `src/` beyond their definitions.**
  `DEFAULT_THINK_TIME_MS` (`src/core/constants.rs:105`), `MAX_IDLE_CONNS` (`src/core/constants.rs:160`), and `MAX_CONNS_PER_HOST` (`src/core/constants.rs:163`) match no other line in `src/` by grep.
  `validate()` imports none of the three (`src/core/config.rs:5-11`).
  This conflicts with `architecture-invariants.md` §3 (a bound is not finished until it has a validation rule).
- **DV-5 — `validate()` returns strings, not a typed error.**
  The signature is `Result<(), Vec<String>>` (`src/core/config.rs:139`).
  This seam defines no error enum.
  This conflicts with `backend-contracts.md` §1 (errors are typed at the library boundary).
- **DV-6 — No serde alias and no unknown-key rejection.**
  No field in `src/core/config.rs:26-105` carries `#[serde(alias)]`.
  The struct carries no `deny_unknown_fields` attribute.
  This conflicts with `backend-contracts.md` §2 (renames need `#[serde(alias)]`; user config files are a persisted contract).
- **DV-7 — Mode-irrelevant maxima still reject.**
  `target_rps` maximum runs in `Users` mode (`src/core/config.rs:145-150`).
  `num_users` maximum runs in `Rps` mode (`src/core/config.rs:155-160`).
  `max_concurrency` bounds run in `Users` mode (`src/core/config.rs:168-179`), although the field doc restricts the bound to open loop (`src/core/config.rs:79-84`).
  No rule citation marks this a defect. The behaviour is factual and asymmetric with the mode-gated zero checks (CC-R12, CC-R14).
- **DV-8 — `pool_idle_timeout_secs` has an upper bound only.**
  Zero passes validation (`src/core/config.rs:190-195` contains no lower-bound check).
  No rule in the three context files requires a lower bound. The gap is against the symmetry of CC-R20 and CC-R24 only.
- **DV-9 — The scheme check accepts a bare prefix.**
  `"http://"` with no host satisfies `has_http_scheme` (`src/core/config.rs:227-230`).
  The doc comment delegates full parsing to the HTTP client (`src/core/config.rs:225-226`).
  This is weaker than the CC-R29 error text, which promises an "absolute" URL (`src/core/config.rs:210`).
- **DV-10 — Script presence test accepts an empty command.**
  `Some("")` satisfies CC-R33 (`src/core/config.rs:206`).
  A non-empty bad `url` still fails when `command` is `Some(_)` (CC-R30).
  No context rule states the intended script-mode contract in this detail.
- **DV-11 — All fields are `pub`; invariants are opt-in at this seam.**
  Every field is public (`src/core/config.rs:26-105`).
  `Config::default()` yields an invalid value (empty `url`).
  `architecture-invariants.md` §2 requires construction through validating constructors. Enforcement sits outside this seam, in `LoadEngine::new` per `tests/config_test.rs:14-17`.

## 10. Open questions

- **OQ-1.** Should `think_time_ms` default to `1000` (`src/core/constants.rs:105`) or `0` (`src/core/config.rs:121`)? Open.
- **OQ-2.** Should ramp and steady durations gain named maxima? Open.
- **OQ-3.** What does `total_duration()` do on `u64` overflow under the release profile? Open. This seam has no guard.
- **OQ-4.** Should `method` have an allowlist or a non-empty rule? Open.
- **OQ-5.** Should `pool_idle_timeout_secs = 0` mean "keep nothing warm" by intent? Open.
- **OQ-6.** Should mode-irrelevant maxima (DV-7) reject, or should checks become mode-gated like the zero checks? Open.
- **OQ-7.** Should `command = Some("")` count as script mode? Open.
- **OQ-8.** Should a bare `"http://"` pass validation? Open.
- **OQ-9.** Should unknown TOML keys fail, and should renamed keys keep serde aliases? Open.
- **OQ-10.** Should unused constants `MAX_IDLE_CONNS` and `MAX_CONNS_PER_HOST` gain a consumer, a validation rule, or removal? Open.

## 11. Appendix: candidate ADRs embodied in this seam

- **Decouple in-flight requests from idle sockets.** Decision: `max_concurrency` bounds executing requests; `pool_max_idle_per_host` bounds retained sockets; defaults `128` and `64`. Reason: measured peak RSS tracks in-flight count on large bodies (`src/core/constants.rs:118-150,165-176`). Rejected: deriving the idle pool from `max_concurrency`.
- **Aggregate validation at construction.** Decision: `validate()` collects every violation into `Vec<String>` and returns all names at once. Reason: one-pass fixing for operators and embedders (`tests/config_test.rs:145-173`). Rejected: fail-fast on the first violation.
- **Dependency-free scheme prefix check.** Decision: `core` checks a lowercased `http://`/`https://` prefix only. Reason: `core` stays a leaf with zero subsystem knowledge (`src/core/config.rs:225-226`; `architecture-invariants.md` §1). Rejected: full URL parsing in `core`.
- **Script mode skips only the URL requirement.** Decision: `Some(command)` with empty `url` passes the URL rule; all numeric bounds still apply. Reason: script runs have no target URL but share engine safety bounds (`src/core/config.rs:329-361`). Rejected: skipping all validation in script mode.
