/// Application version.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

// ---------------------------------------------------------------------------
// Request-body capture limits
//
// A load generator points at servers it does not control. Without a hard cap
// on captured response bytes, a single 500 response carrying a multi-megabyte
// error page is buffered once per in-flight request, which is a trivial way to
// exhaust host memory. Capture is therefore bounded and truncation is reported.
// ---------------------------------------------------------------------------

/// Maximum bytes of a response body retained for error diagnostics.
pub const MAX_CAPTURED_BODY_BYTES: usize = 2_048;

/// Maximum bytes drained from a single response body before the rest is dropped.
pub const MAX_DRAINED_BODY_BYTES: u64 = 8 * 1024 * 1024;

/// Maximum overshoot above [`MAX_DRAINED_BODY_BYTES`] caused by one hyper
/// HTTP/1 read chunk arriving before the drain-cap check runs (128 KiB).
///
/// The executor counts wire bytes honestly as each `response.chunk().await`
/// delivers them and stops immediately once `bytes > MAX_DRAINED_BODY_BYTES`.
/// Because hyper's HTTP/1 decoder emits chunks up to ~64 KiB on loopback
/// (with headroom for larger coalesced reads up to 128 KiB), reported wire
/// bytes on a drain-cap breach may exceed `MAX_DRAINED_BODY_BYTES` by at most
/// one chunk, never by the rest of the stream.
pub const MAX_DRAIN_CHUNK_ALLOWANCE_BYTES: u64 = 128 * 1024;

/// Marker appended to a captured body or diagnostic sample cut at its cap, so
/// a truncated text is never mistaken for a complete one. Single source for
/// the executor capture path and the metrics sample path.
pub const TRUNCATION_MARKER: &str = "\n...[truncated]";

// ---------------------------------------------------------------------------
// Result retention limits
//
// Per-request results are retained for report export only. Retention is a
// fixed-capacity ring buffer so that resident memory is a function of the
// configured capacity, never of the number of requests executed.
// ---------------------------------------------------------------------------

/// Number of per-request results retained in memory for report export.
pub const RESULT_RING_CAPACITY: usize = 50_000;

/// Maximum distinct error message keys tracked before folding into a bucket.
pub const MAX_TRACKED_ERROR_KEYS: usize = 64;

/// Maximum distinct files held in the template file cache.
///
/// A template may build a path from a per-request UUID. Without a ceiling the
/// cache grows by one entry per request — the same unbounded-map failure the
/// error-key budget prevents. 256 covers ordinary token/body files. This caps
/// the entry *count* only: it does not by itself bound bytes (256 entries at
/// `MAX_TEMPLATE_FILE_BYTES` each would be 16 GiB per map). The aggregate byte
/// ceiling is `MAX_TEMPLATE_CACHE_TOTAL_BYTES`, shared across both cache maps.
pub const MAX_CACHED_TEMPLATE_FILES: usize = 256;

/// Largest file the template cache will read into memory.
///
/// `read_file` and `@file` bodies read target- or user-supplied paths. A large
/// file would otherwise be materialised in full once per distinct path.
pub const MAX_TEMPLATE_FILE_BYTES: u64 = 64 * 1024 * 1024;

/// Maximum total bytes retained by the template file cache, across both maps.
///
/// One file may be 64 MiB (`MAX_TEMPLATE_FILE_BYTES`), so a per-entry cap alone
/// still allows 256 x 64 MiB per map. This shared aggregate cap bounds retained
/// template bytes at 64 MiB whatever the request count or path cardinality:
/// one maximum-size file, or many small ones. Consumed by the template cache
/// (ticket 04).
///
/// The charge is computed while a file streams, line by line, against the
/// compact `CachedLines` layout (`Arc<str>` + `Box<[usize]>` offset table).
/// Each kept line charges `len + size_of::<usize>()`: its contiguous UTF-8
/// bytes plus one offset slot (8 bytes on 64-bit). The load aborts as soon as
/// the running charge would exceed the remaining budget. Nothing from that
/// load is then retained.
/// A one-character line charges 9 bytes (1 + 8), so 2M such lines fit in
/// ~18 MB while 8M such lines (~72 MB) exceed the 64 MiB cap and are refused.
pub const MAX_TEMPLATE_CACHE_TOTAL_BYTES: u64 = 64 * 1024 * 1024;

/// Maximum distinct compiled templates retained in a registry.
///
/// Template text may embed per-request values. Without a ceiling the compiled
/// registry grows by one entry per distinct text, unbounded at 1M requests.
/// 256 matches the file-cache entry cap and bounds retained compiled templates
/// independent of request count. Consumed by the template registries
/// (ticket 04).
///
/// Worst case: the compiled registry and the parsed-template registry are
/// each capped at this value, but both register into the one shared
/// minijinja `Environment` in `templates/engine.rs`. The environment therefore
/// holds at most 2 x 256 = 512 templates, not 256 in total.
pub const MAX_COMPILED_TEMPLATES: usize = 256;

/// Maximum characters retained from a response body as a diagnostic sample.
///
/// Samples exist for report export, not measurement. 200 characters keeps a
/// sample recognisable while bounding retention: at the 50,000-entry result
/// ring the worst case is 50,000 x 200 chars (at most ~40 MB as UTF-8),
/// independent of response-body size and request count.
pub const MAX_SAMPLE_CHARS: usize = 200;

/// Label used for error keys beyond `MAX_TRACKED_ERROR_KEYS`.
pub const ERROR_KEY_OVERFLOW_LABEL: &str = "(other)";

// ---------------------------------------------------------------------------
// Scheduling limits
// ---------------------------------------------------------------------------

/// Lowest accepted value for `max_concurrency`. Zero would deadlock the engine.
pub const MIN_ALLOWED_CONCURRENCY: u32 = 1;

/// Highest accepted value for `max_concurrency`.
pub const MAX_ALLOWED_CONCURRENCY: u32 = 100_000;

/// Highest accepted value for `num_users` in closed-loop mode.
pub const MAX_ALLOWED_USERS: u32 = 100_000;

/// Highest accepted value for `target_rps` in open-loop mode.
pub const MAX_ALLOWED_RPS: u32 = 1_000_000;

/// Longest accepted think time between closed-loop iterations, in milliseconds.
///
/// 300,000 ms (5 minutes) covers any realistic pause between a virtual user's
/// iterations. An unbounded value would park a virtual user — and the permits
/// and sockets it may hold — for an arbitrary duration. Think time retains no
/// per-request state, so this bounds time held, not bytes. Enforced by
/// `Config::validate` (ticket 05).
pub const MAX_THINK_TIME_MS: u64 = 300_000;

/// Longest accepted duration for one run stage or the whole run, in seconds.
///
/// 604,800 s is 7 days: long enough for a week-long soak, short enough that a
/// run cannot hold permits, sockets, and the terminal indefinitely, and small
/// enough that the stage sum cannot overflow `u64`. Enforced by
/// `Config::validate` on each stage and on the total (ticket 05).
pub const MAX_DURATION_SECS: u64 = 604_800;

/// Maximum number of request headers accepted in one configuration.
///
/// 128 covers ordinary header sets (auth, cookies, tracing, content headers)
/// with room to spare. The header map is retained for the whole run and
/// rendered per request, so an unbounded count would let a config file grow
/// per-request work and retained state without limit. This bounds the entry
/// count only; entry sizes keep their existing per-value handling. Enforced
/// by `Config::validate` (ticket 05).
pub const MAX_REQUEST_HEADERS: usize = 128;

// ---------------------------------------------------------------------------
// Defaults
// ---------------------------------------------------------------------------

/// Default HTTP method.
pub const DEFAULT_METHOD: &str = "GET";

/// Default request timeout in seconds.
pub const DEFAULT_TIMEOUT_SECS: u64 = 30;

/// Default test duration in seconds.
pub const DEFAULT_DURATION_SECS: u64 = 30;

/// Default target RPS.
pub const DEFAULT_TARGET_RPS: u32 = 100;

/// Default number of virtual users.
pub const DEFAULT_NUM_USERS: u32 = 10;

/// Longest accepted whole-request timeout, in seconds.
///
/// Requests are awaited by the drain barrier, which runs before the TUI tears
/// down the terminal. An unbounded timeout therefore turns a black-hole target
/// into an unbounded raw-mode session — the terminal failure this project
/// exists to prevent. 300s is long enough for a slow target and short enough
/// that quitting a run cannot hang indefinitely.
pub const MAX_REQUEST_TIMEOUT_SECS: u64 = 300;

/// Grace period after cancellation before the drain barrier stops waiting.
///
/// Requests are cancellation-aware, so this is a backstop, not the normal
/// exit: it bounds the wait if a future execution path is not. Teardown must
/// never depend on a task that can run forever.
pub const DRAIN_GRACE_SECS: u64 = 30;

/// Capacity of the stats-update channel between the engine and its consumer.
///
/// Bounded on purpose. An unbounded channel on this path is only safe while the
/// consumer keeps up, and nothing enforces that: a stalled consumer (a blocked
/// terminal, a suspended process) turns every tick into retained memory. Frames
/// are progress *hints* for the TUI and progress bar; the authoritative numbers
/// are read from the counters directly, so a dropped frame costs nothing. The
/// consumer drains all pending frames and keeps the newest, so a full channel
/// simply means the consumer is behind and the next tick supersedes this one.
pub const STATS_CHANNEL_CAPACITY: usize = 64;

/// Default ceiling on concurrently executing requests.
///
/// **This is the knob that sets peak memory on large responses.** Each
/// in-flight request holds a hyper HTTP/1 read buffer grown to service the
/// body it is reading, and reqwest 0.12 exposes no `http1_max_buf_size` knob,
/// so in-flight count is the only lever available. Measured at 500 RPS against
/// 8 MB bodies, varying this with the idle pool pinned at 1000 so the two
/// bounds could not be confused:
///
/// | max_concurrency | peak RSS | marginal per request |
/// |---|---|---|
/// | 8    | 53 MB  | |
/// | 32   | 77 MB  | |
/// | 64   | 121 MB | |
/// | 256  | 254 MB | |
/// | 1000 | 750 MB | ~750 KB |
///
/// The relationship is linear and only applies to large bodies: the same 1000
/// in-flight run against a tiny-body route peaked at 7.3 MB, because the
/// buffer never grows past what a small response needs. The cost appears
/// exactly when a load generator is doing its job.
///
/// The previous default of 1000 therefore permitted ~750 MB of resident
/// memory with no warning, which is the OOM this project exists to prevent.
/// 128 caps the worst case near 96 MB and is raised explicitly, with
/// `--max-concurrency`, by anyone whose target needs it.
///
/// Raising it is a real trade-off, not a free win: a slower target needs more
/// in-flight requests to sustain a given RPS, so a low ceiling makes the
/// generator the bottleneck. That surfaces honestly as `dropped_scheduled`,
/// which marks the run's latency figures invalid, rather than as silent
/// queueing.
pub const DEFAULT_MAX_CONCURRENCY: u32 = 128;

// ---------------------------------------------------------------------------
// Connection pool
// ---------------------------------------------------------------------------

/// Max idle connections per host.
pub const MAX_IDLE_CONNS_PER_HOST: usize = 2_000;

/// Default idle connections retained per host.
///
/// Independent of `max_concurrency`: the first bounds requests *executing*, the
/// second bounds sockets *retained*. Deriving one from the other made a run
/// that peaked at 1000 in-flight retain 1000 sockets, which is wasteful but
/// was measured to be a *secondary* term, not the dominant one. See
/// `DEFAULT_MAX_CONCURRENCY` for the term that actually sets the ceiling.
///
/// 64 keeps enough sockets warm for a steady-state run to measure connection
/// reuse rather than handshakes, which is the thing a load generator exists to
/// measure. Raising it trades memory for handshake-free latency figures.
pub const DEFAULT_POOL_MAX_IDLE_PER_HOST: usize = 64;

/// Default seconds an unused connection is kept warm.
///
/// The previous 90s outlived most of a test run, so a burst's sockets stayed
/// resident long past the burst. Short enough to release them, long enough to
/// hold connections warm across ordinary inter-request gaps.
pub const DEFAULT_POOL_IDLE_TIMEOUT_SECS: u64 = 15;

/// Upper bound on `pool_idle_timeout_secs`. Retaining sockets for minutes
/// defeats the purpose of bounding them.
pub const MAX_POOL_IDLE_TIMEOUT_SECS: u64 = 300;

// ---------------------------------------------------------------------------
// Telemetry cadence
// ---------------------------------------------------------------------------

/// Stats update interval in milliseconds.
pub const STATS_UPDATE_INTERVAL_MS: u64 = 100;

/// Headless progress bar update interval in milliseconds.
pub const PROGRESS_UPDATE_INTERVAL_MS: u64 = 200;

// ---------------------------------------------------------------------------
// Histogram bounds
// ---------------------------------------------------------------------------

/// Histogram range: 1 microsecond to 10 minutes, 3 significant figures.
pub const HISTOGRAM_LOW_US: u64 = 1;
pub const HISTOGRAM_HIGH_US: u64 = 600_000_000;
pub const HISTOGRAM_SIGFIGS: u8 = 3;

/// Number of histogram shards.
///
/// 16 covers a typical tokio worker pool (workers ≈ CPUs) with headroom, while
/// keeping the snapshot-time merge to 16 adds on a 100 ms tick — trivial next
/// to the 100 ms of recording it summarises. Memory is fixed: 16 HDR count
/// arrays, independent of request count.
pub const HISTOGRAM_SHARDS: usize = 16;

/// Lowest HTTP status code with a lock-free counter slot.
///
/// Real HTTP codes span 100..=599. That range gets one atomic counter per
/// code in the stats collector, so the common case records with no lock and
/// no allocation; out-of-range codes (script exit codes, boundary probes)
/// fall back to a cold mutex map.
pub const HTTP_STATUS_MIN: u16 = 100;

/// Number of lock-free HTTP status counters (codes 100..=599).
pub const HTTP_STATUS_COUNT: usize = 500;

// ---------------------------------------------------------------------------
// Sandbox resource-ceiling limits (ADR-0001)
// ---------------------------------------------------------------------------

/// Highest accepted value for `max_rss_mb` (1 TiB). Zero disables the ceiling.
pub const MAX_RSS_MB_LIMIT: u64 = 1_048_576;

/// Highest accepted value for `max_cpu_secs` (7 days). Zero disables the ceiling.
pub const MAX_CPU_SECS_LIMIT: u64 = MAX_DURATION_SECS;

/// Highest accepted value for `cpus` (Tokio worker / quota cap). Zero = auto.
pub const MAX_CPUS_LIMIT: u32 = 4_096;

/// Maximum number of stages in a multi-stage ramp profile (`--stage`).
pub const MAX_RAMP_STAGES: usize = 64;

// ---------------------------------------------------------------------------
// Local history store limits (ADR-0009)
// ---------------------------------------------------------------------------

/// Maximum number of run summaries retained in the local history store.
pub const MAX_HISTORY_ENTRIES: usize = 500;

/// Maximum serialized size of a single history summary file (1 MiB).
///
/// Bound arithmetic: 500 entries × 1 MiB would be 500 MiB if unconstrained,
/// so aggregate disk usage is independently capped by `MAX_HISTORY_TOTAL_BYTES`
/// (50 MiB). Reading each file with `.take(MAX_HISTORY_ENTRY_BYTES + 1)`
/// bounds peak per-file allocation in `HistoryStore::list()` to ~1 MiB even
/// if a user or attacker drops a multi-gigabyte `.json` file in the store.
pub const MAX_HISTORY_ENTRY_BYTES: u64 = 1_048_576;

/// Maximum aggregate size (in bytes) of all files in the local history store.
pub const MAX_HISTORY_TOTAL_BYTES: u64 = 52_428_800;

/// Maximum replay sparkline points stored per series (`rps`, `p99_ms`) inside
/// one `HistoryEntry` (ADR-0009).
///
/// Worst case raw payload per entry: 2 series x 60 points x 8 bytes = 960 B.
/// Across `MAX_HISTORY_ENTRIES` (500), worst case is ~500 KiB — well inside
/// `MAX_HISTORY_TOTAL_BYTES` (50 MiB).
pub const MAX_HISTORY_SPARKLINE_POINTS: usize = 60;

// ---------------------------------------------------------------------------
// Local collections store limits (L2-T3)
//
// Saved request collections live under the global XDG data directory. Each
// collection file may hold credentials (Authorization headers, cookies), so
// the store is owner-only and bounded on three axes: file count, per-file
// bytes, and aggregate bytes. Worst case for the default store:
// MAX_COLLECTIONS (64) x MAX_COLLECTION_ENTRY_BYTES (256 KiB) =
// MAX_COLLECTION_TOTAL_BYTES (16 MiB) on disk and in memory at once, because
// list() parses one bounded file at a time.
// ---------------------------------------------------------------------------

/// Maximum number of collection files retained by the default store.
pub const MAX_COLLECTIONS: usize = 64;

/// Hard ceiling on a caller-supplied collection-store entry bound.
///
/// `CollectionStore::with_bounds` may lower the count but never exceed this;
/// the aggregate byte cap still binds independently (128 x 256 KiB would be
/// 32 MiB, so `MAX_COLLECTION_TOTAL_BYTES` is what actually caps disk).
pub const MAX_COLLECTION_ENTRIES: usize = 128;

/// Maximum serialized size of one collection TOML file (256 KiB).
pub const MAX_COLLECTION_ENTRY_BYTES: u64 = 256 * 1024;

/// Maximum aggregate size of the collections store (16 MiB).
pub const MAX_COLLECTION_TOTAL_BYTES: u64 = 16 * 1024 * 1024;
