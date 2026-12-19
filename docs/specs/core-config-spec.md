# Core & Config Spec — RuStress

## Intent and scope

`core` is the leaf module: configuration, named bounds, typed errors, per-request results, and the authoritative snapshot type. It contains no subsystem knowledge and imports nothing from feature modules. This spec covers `Config`, its serde shape, `validate()`, and the constants contract.

## User stories

- **US-C1** As an operator, I want a TOML config file with strict keys, so that a typo fails loudly instead of silently running defaults.
- **US-C2** As a library embedder, I want construction to reject every invalid bound, so the engine can never run with a deadlocking or unbounded configuration.
- **US-C3** As a maintainer, I want every bound named once, so memory worst cases are auditable in one file.

## Vocabulary

- **Mode::Rps** — open-loop scheduling at `target_rps` arrivals per second.
- **Mode::Users** — closed-loop scheduling with `num_users` virtual users.
- **Bound** — a named constant in `core/constants.rs` that caps a field, collection, cache, pool, or retained byte count.

## Behaviour rules

### Defaults and serde

- **CC-1 (MUST)** `Config` deserialises with `deny_unknown_fields`. An unknown TOML key is a hard error.
- **CC-2 (MUST)** Field defaults: method `GET`; duration 30 s; target RPS 100; users 10; timeout 30 s; think time 0 ms; max concurrency 128; pool idle per host 64; pool idle timeout 15 s; ramps 0.
- **CC-3 (MUST)** A field rename keeps the old key working via `#[serde(alias)]` for one release, with a changelog entry.

### Duration arithmetic

- **CC-4 (MUST)** `total_duration()` uses saturating addition. Overflow is impossible; validation rejects out-of-range totals before scheduling.

### Validation (`validate()` returns `ConfigError::Invalid(Vec<String>)` listing every violation)

- **CC-5 (MUST)** `target_rps` is > 0 in RPS mode and ≤ 1,000,000.
- **CC-6 (MUST)** `num_users` is > 0 in Users mode and ≤ 100,000.
- **CC-7 (MUST)** `steady_dur_secs` is > 0 and ≤ 604,800 (7 days). `ramp_up_secs` and `ramp_down_secs` are each ≤ 604,800, and the saturating total is ≤ 604,800.
- **CC-8 (MUST)** `think_time_ms` ≤ 300,000.
- **CC-9 (MUST)** `timeout_secs` is > 0 and ≤ 300.
- **CC-10 (MUST)** `max_concurrency` is ≥ 1 and ≤ 100,000. Zero would deadlock the permit semaphore.
- **CC-11 (MUST)** `pool_max_idle_per_host` is > 0 and ≤ 2,000. `pool_idle_timeout_secs` ≤ 300.
- **CC-12 (MUST)** `headers` holds at most 128 entries.
- **CC-13 (MUST)** `method` is a non-empty RFC 9110 token.
- **CC-14 (MUST)** When `command` is present it is non-blank after trimming. `Some("")` never counts as script mode.
- **CC-15 (MUST)** `url` or `command` is present. A present URL has an `http://` or `https://` scheme and a non-empty host: port-only authorities (`http://:8080`), userinfo with empty host, whitespace/control/backslash in the authority, unterminated bracketed hosts, and non-numeric or out-of-range ports are rejected.

### Snapshot and result types

- **CC-16 (MUST)** `StatsSnapshot` carries `measurement_valid`, computed once by the collector (`dropped_scheduled == 0`). Consumers read it; nobody recomputes it.
- **CC-17 (MUST)** 0.1.3 baseline: `ExperimentResult.query` carries the origin label (`custom`, `script`, or `shell`), exported as the CSV `label` column. **[0.2.0 planned]** Rename to `ExperimentResult.origin` (keeping `#[serde(alias = "query")]` during migration) so the field name matches its meaning.

## Bounds table (contractual values)

| Bound | Value | Meaning |
|---|---|---|
| `MAX_CAPTURED_BODY_BYTES` | 2,048 | Response body retained for diagnostics |
| `MAX_DRAINED_BODY_BYTES` | 8 MiB | Response body drained before the socket is dropped |
| `RESULT_RING_CAPACITY` | 50,000 | Retained results when exporting |
| `MAX_TRACKED_ERROR_KEYS` | 64 | Distinct error keys before the overflow bucket |
| `MAX_CACHED_TEMPLATE_FILES` | 256 | Template cache entries, both maps combined |
| `MAX_TEMPLATE_CACHE_TOTAL_BYTES` | 64 MiB | Aggregate template cache retained bytes |
| `MAX_TEMPLATE_FILE_BYTES` | 64 MiB | Largest single template file read |
| `MAX_COMPILED_TEMPLATES` | 256 | Compiled templates per registry (two registries share one environment) |
| `MAX_REQUEST_HEADERS` | 128 | Configured request headers |
| `MAX_DURATION_SECS` | 604,800 | Per-stage and total duration ceiling |
| `MAX_THINK_TIME_MS` | 300,000 | Think-time ceiling |
| `MAX_REQUEST_TIMEOUT_SECS` | 300 | Per-request timeout ceiling |
| `DRAIN_GRACE_SECS` | 30 | Drain backstop after cancellation |
| `STATS_CHANNEL_CAPACITY` | 64 | Bounded stats-frame channel |
| `HISTOGRAM_LOW_US` / `HIGH_US` / `SIGFIGS` | 1 / 600,000,000 / 3 | HDR histogram range and precision |
| `HISTOGRAM_SHARDS` | 16 | Histogram shards merged at snapshot |
| `MAX_HISTORY_ENTRIES` **[0.2.0 planned]** | 500 | Local TUI history store entry cap (ADR-0009) |
| `MAX_HISTORY_TOTAL_BYTES` **[0.2.0 planned]** | 50 MiB | Local TUI history store aggregate byte cap (ADR-0009) |

## Errors

- Library boundaries return typed errors from `core::error` (`ConfigError`, `TemplateError`, `RunnerError`, `ExportError`). `ConfigError::Invalid` carries all violation messages; `messages()` exposes them; `Display` reproduces the `invalid configuration:` list format.

## Verification

- Unit tests per validation rule, including boundary accept/reject pairs and host edge cases.
- Integration tests at the binary seam for TOML strictness and exit code 2 on invalid configuration.
- Positive controls: every ceiling accepts its exact maximum and ordinary mid-range workloads.

## Open questions / 0.2.0 planned additions

- Environment-variable precedence tier (`CLI > env > file > defaults`) is locked for 0.2.0 (`docs/cli-and-sandbox-spec.md`); 0.1.3 baseline is `CLI > file > defaults`.
- TLS defaults shift to certificate verification enabled (`--insecure`, `--cacert`, `--http2` opt-in).
- Multi-stage ramp config (`--stages`) and sandbox ceiling bounds (`--max-rss-mb`, `--max-cpu-secs`, `--cpus`, `--sandbox`) land in 0.1.5–0.1.9.
