# Export & Dummy Spec — RuStress

## Intent and scope

Exports turn a run into durable evidence: per-request CSV/JSON from the bounded retention ring, and a summary from authoritative counters. `dummy` is the production axum target RuStress rehearses against and the test suite stands up for real. The library root facade is covered here for its export surface.

## User stories

- **US-E1** As an operator, I want a versioned summary I can gate on, so reports stay parseable across releases.
- **US-E2** As an analyst, I want CSV columns that carry real values, so downstream tools never ingest placeholders.
- **US-E3** As a developer, I want a local target with known behaviour, so rehearsal and tests use the real thing.

## Behaviour rules

### Summary export

- **EX-1 (MUST)** `_summary.json` carries `schema_version: 1` and authoritative fields: totals (requests, success, failures, bytes), `mean_service_ms`, `avg_queue_wait_ms`, percentiles, `status_codes`, `error_counts`, `dropped_scheduled`, `results_evicted_from_ring` (retained-window size is reported, never used as a total), and `measurement_valid` read from the snapshot.
- **EX-1a (MUST) [future, not shipped]** `_summary.json` bumps to **`schema_version: 2`** (current shipped schema is v1; latency/`p99.9` fields already ship inside v1):
  - Explicit, consistent units (`_ms` or `_us`) on every timing field, clearly separating **`_service_`** (target) from **`_latency_`** (end-to-end: `queue_wait + service_time`).
  - Exposes `min` and `p99.9` alongside `p50`/`p90`/`p95`/`p99`/`max`/`mean`.
  - Includes run metadata: `url`, `method`, `load_model`, `target`, `duration`, `timestamp`, and `thresholds` evaluation results.
- **EX-2 (MUST)** Adding summary fields is compatible; renaming or removing is breaking and requires a schema version bump.

### CSV / JSON export

- **EX-3 (MUST)** CSV columns are: `timeStamp, elapsed, label, responseCode, responseMessage, threadName, success, failureMessage, bytes, Latency`. `elapsed` is service time; `Latency` is scheduled-to-complete latency. Every column carries a real per-row value; no placeholder columns exist. **[future]** CSV v2 column hygiene normalizes casing/units and pairs with the `ExperimentResult.query` → `ExperimentResult.origin` rename (`core-config-spec.md` CC-17), while `report` continues to accept prior layouts by header name.
- **EX-4 (MUST)** The `report` subcommand reads CSV columns **by header name** and accepts both the current 10-column layout and the legacy 17-column layout. A missing required column is an error, never a silent misread.
- **EX-5 (MUST)** Per-request exports draw only from the bounded retention ring (50,000 entries). A longer run exports its most recent window and says so via the eviction count in the summary. Totals never derive from the ring.
- **EX-6 (MUST)** File naming is `<prefix>_<timestamp>.csv`, `.json`, `_summary.json`, decided by the CLI caller; exporters take explicit paths.

### Dummy target

- **EX-7 (MUST)** `dummy` binds `127.0.0.1` by default on every start path (subcommand and library). A non-loopback bind requires explicit opt-in (`--bind` / `with_bind`).
- **EX-8 (MUST)** Routes: `/fast` (10–50 ms), `/medium` (100–300 ms), `/slow` (1000–2000 ms), `/spike` (95% 20 ms, 5% 2000 ms), `/error` (60% 200, 20% 429, 20% 500), `/big` (8 MB, 500), `/big-ok` (8 MB, 200), `/sized?bytes=N` (500 with exactly N bytes). All answer GET and POST. There is no `/random` route.
- **EX-9 (MUST)** `BIG_BODY_BYTES` is exported from the `dummy` module root.

### Library surface (export-relevant)

- **EX-10 (MUST)** Export functions return `ExportError`; the dummy server start returns `RunnerError`. No export path panics or exits the process.

## Decisions

- Schema versioning on the summary only; the JSON sample export keeps its bare-array round-trip shape. Rejected: wrapping samples in an envelope (breaks existing consumers for no contract gain).
- Honest columns over compatibility columns: placeholder JMeter-shaped columns were removed rather than filled with invented values; the reader accepts both layouts so old files remain reportable.

## Verification

- Export tests parse real files: schema version and field completeness, CSV header exactness and per-row values, report round-trip agreement (current and legacy layouts).
- Loopback bind test at the real bound socket; route behaviour via real HTTP.
- Crash-safety tests at `/sized` boundaries (capture cap exact-fit and one-past).

## Open questions

- Streaming export for very long runs (today: ring window only).
- Summary schema consumers beyond the bundled `report` subcommand.
