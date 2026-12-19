//! cli_layer2_test — Layer 2 CLI/config/storage contracts at the real seams
//!
//! Category     : Integration Test (real binary process, public API, tempfiles,
//!                real PTY)
//! Component    : `cli::{args, sandbox}`, unified config loading,
//!                `export::{csv, json, summary}`, `history`, `collections`
//! Prerequisites: real axum/dummy targets on ephemeral ports; `python3` with
//!                its standard `pty`/`termios` modules for the PTY scene;
//!                `systemd-run --user --scope` for the sandbox supervisor
//! Execution    : cargo test --test cli_layer2_test

mod common;

use std::path::{Path, PathBuf};
use std::process::Command;

use common::dummy_server;

// ---------------------------------------------------------------------------
// Isolation: every binary spawn gets fresh XDG/HOME/RUSTRESS_* locations.
// ---------------------------------------------------------------------------

/// Fresh config/data tempdirs plus a binary command that can only see them.
///
/// The tempdirs live as long as this guard, and `HOME` points inside one of
/// them, so no test can read or write the developer's real state.
struct IsolatedEnv {
    _config: tempfile::TempDir,
    _data: tempfile::TempDir,
    config_home: PathBuf,
    data_home: PathBuf,
}

/// Every `RUSTRESS_*` variable the binary reads. Cleared before a spawn so a
/// developer shell or a previous test can never leak into this one.
const RUSTRESS_ENV: [&str; 27] = [
    "RUSTRESS_URL",
    "RUSTRESS_COMMAND",
    "RUSTRESS_METHOD",
    "RUSTRESS_BODY",
    "RUSTRESS_OUT",
    "RUSTRESS_ARRIVAL_RATE",
    "RUSTRESS_RATE",
    "RUSTRESS_VUS",
    "RUSTRESS_USERS",
    "RUSTRESS_THINK_TIME",
    "RUSTRESS_DURATION",
    "RUSTRESS_RAMP_UP",
    "RUSTRESS_RAMP_DOWN",
    "RUSTRESS_TIMEOUT",
    "RUSTRESS_MAX_CONCURRENCY",
    "RUSTRESS_POOL_MAX_IDLE_PER_HOST",
    "RUSTRESS_POOL_IDLE_TIMEOUT",
    "RUSTRESS_INSECURE",
    "RUSTRESS_CACERT",
    "RUSTRESS_HTTP2",
    "RUSTRESS_MAX_RSS_MB",
    "RUSTRESS_MAX_CPU_SECS",
    "RUSTRESS_CPUS",
    "RUSTRESS_SANDBOX",
    "RUSTRESS_DATA_DIR",
    "RUSTRESS_THEME",
    "RUSTRESS_TUI_CONFIG_DIR",
];

impl IsolatedEnv {
    fn new() -> Self {
        Self {
            _config: tempfile::tempdir().expect("config tempdir"),
            _data: tempfile::tempdir().expect("data tempdir"),
            config_home: PathBuf::new(),
            data_home: PathBuf::new(),
        }
        .with_paths()
    }

    fn with_paths(mut self) -> Self {
        self.config_home = self._config.path().to_path_buf();
        self.data_home = self._data.path().to_path_buf();
        self
    }

    /// The user config file path the unified loader must read.
    fn user_config(&self) -> PathBuf {
        self.config_home.join("rustress").join("config.toml")
    }

    /// A `rustress` command pinned to this guard's tempdirs.
    fn command(&self) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_rustress"));
        cmd.env("XDG_CONFIG_HOME", &self.config_home)
            .env("XDG_DATA_HOME", &self.data_home)
            .env("RUSTRESS_DATA_DIR", self.data_home.join("rustress-data"))
            .env("HOME", self.data_home.join("home"))
            .env("NO_COLOR", "1");
        for key in RUSTRESS_ENV {
            cmd.env_remove(key);
        }
        cmd
    }
}

/// Run the binary synchronously and return its complete output.
fn run_sync(env: &IsolatedEnv, args: &[&str]) -> std::process::Output {
    env.command()
        .args(args)
        .output()
        .expect("spawn the rustress binary")
}

/// Run the binary on a multi-thread runtime so the in-test target keeps
/// serving while the child process runs.
async fn run_async(
    env: &IsolatedEnv,
    args: &[&str],
    extra_env: &[(&str, &str)],
) -> std::process::Output {
    let mut cmd = tokio::process::Command::from(env.command());
    cmd.args(args);
    for (key, value) in extra_env {
        cmd.env(key, value);
    }
    cmd.output().await.expect("run the rustress binary")
}

fn stderr_of(out: &std::process::Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

fn stdout_of(out: &std::process::Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// The one file in `dir` whose name ends with `suffix`.
fn one_file(dir: &Path, suffix: &str) -> PathBuf {
    let mut found: Vec<PathBuf> = std::fs::read_dir(dir)
        .expect("read export dir")
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .is_some_and(|name| name.to_string_lossy().ends_with(suffix))
        })
        .collect();
    assert_eq!(
        found.len(),
        1,
        "expected one file ending {suffix}: {found:?}"
    );
    found.pop().expect("count asserted above")
}

// ---------------------------------------------------------------------------
// 1. --url and --command are mutually exclusive
// ---------------------------------------------------------------------------

// SCENE:   operator passes both --url and --command
// SEAM:    real binary -> clap/config conflict -> process exit code + stderr
// ASSERTS: exit exactly 2 before any run, stderr names both --url and --command
// MUTANT:  let the command silently win (today); the run exits 0 and the test
//          goes red
#[test]
fn test_command_and_url_conflict_exits_2() {
    let env = IsolatedEnv::new();
    let out = run_sync(
        &env,
        &[
            "--url",
            "http://127.0.0.1:1",
            "--command",
            "echo hi",
            "--duration",
            "1",
            "--quiet",
        ],
    );

    let stderr = stderr_of(&out);
    assert_eq!(
        out.status.code(),
        Some(2),
        "two target sources is a usage error: stdout={} stderr={stderr}",
        stdout_of(&out)
    );
    assert!(
        stderr.contains("--url") && stderr.contains("--command"),
        "the diagnostic must name both flags: {stderr}"
    );
}

// ---------------------------------------------------------------------------
// 2. A config-file command conflicts with a CLI --url
// ---------------------------------------------------------------------------

// SCENE:   user config.toml carries command = "echo HIJACKED"; the operator
//          also passes --url on the command line
// SEAM:    real binary -> unified config load -> CLI merge -> conflict check
// ASSERTS: exit exactly 2 before any run, stderr names both url and command
// MUTANT:  let the CLI url overwrite the config command (or vice versa); the
//          hijack command runs and the test goes red
#[test]
fn test_config_command_and_cli_url_conflict_exits_2() {
    let env = IsolatedEnv::new();
    std::fs::create_dir_all(env.user_config().parent().expect("config parent"))
        .expect("create user config dir");
    std::fs::write(env.user_config(), "command = \"echo HIJACKED\"\n").expect("write user config");

    let out = run_sync(
        &env,
        &["--url", "http://127.0.0.1:1/", "--duration", "1", "--quiet"],
    );

    let stderr = stderr_of(&out).to_lowercase();
    assert_eq!(
        out.status.code(),
        Some(2),
        "a config command plus a CLI url is a usage error: stdout={} stderr={}",
        stdout_of(&out),
        stderr_of(&out)
    );
    assert!(
        stderr.contains("url") && stderr.contains("command"),
        "the diagnostic must name both url and command: {stderr}"
    );
}

// ---------------------------------------------------------------------------
// 3. Schema v2 summary, CSV, and sample JSON
// ---------------------------------------------------------------------------

// SCENE:   operator runs 20 rps for 1 s against the reference target with
//          --out <tempdir>/run --quiet
// SEAM:    real binary -> engine -> StatsSnapshot -> exporter files on disk
// ASSERTS: summary schema_version 2 with _service_ms/_latency_ms fields
//          (min..p99_9), task_panics/abandoned_at_drain 0,
//          results_evicted_from_ring, run metadata and thresholds; CSV v2
//          header; sample JSON uses origin and legacy query still deserializes
// MUTANT:  keep the v1 summary (_us keys, no metadata) and the legacy CSV
//          header; the schema_version and header assertions go red
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_summary_json_v2_and_csv_v2_headers() {
    let server = dummy_server().await;
    let target = server.url("/fast");
    let dir = tempfile::tempdir().expect("export tempdir");
    let prefix = dir.path().join("run");

    let env = IsolatedEnv::new();
    let out = run_async(
        &env,
        &[
            "--url",
            &target,
            "--arrival-rate",
            "20",
            "--duration",
            "1",
            "--out",
            prefix.to_str().expect("utf8 prefix"),
            "--threshold",
            "p99<60000ms",
            "--quiet",
        ],
        &[],
    )
    .await;
    assert_eq!(
        out.status.code(),
        Some(0),
        "the run must complete: stderr={}",
        stderr_of(&out)
    );

    // --- summary JSON ------------------------------------------------------
    let summary_path = one_file(dir.path(), "_summary.json");
    let summary: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&summary_path).expect("read summary"))
            .expect("summary is JSON");

    assert_eq!(
        summary["schema_version"], 2,
        "summary must be schema v2: {summary}"
    );
    for key in [
        "min_service_ms",
        "p50_service_ms",
        "p90_service_ms",
        "p95_service_ms",
        "p99_service_ms",
        "p99_9_service_ms",
        "max_service_ms",
        "mean_service_ms",
        "min_latency_ms",
        "p50_latency_ms",
        "p90_latency_ms",
        "p95_latency_ms",
        "p99_latency_ms",
        "p99_9_latency_ms",
        "max_latency_ms",
        "mean_latency_ms",
    ] {
        assert!(
            summary.get(key).is_some(),
            "summary v2 must carry {key}: {summary}"
        );
    }
    if let Some(object) = summary.as_object() {
        for key in object.keys() {
            assert!(
                !key.ends_with("_us"),
                "v2 uses _ms units; v1 key {key} must be gone: {summary}"
            );
        }
    }
    assert_eq!(summary["task_panics"], 0, "clean run: {summary}");
    assert_eq!(summary["abandoned_at_drain"], 0, "clean run: {summary}");
    assert!(
        summary.get("results_evicted_from_ring").is_some(),
        "the summary must say how much of the ring was evicted: {summary}"
    );

    // Run metadata.
    assert_eq!(
        summary["url"],
        target.as_str(),
        "run metadata url: {summary}"
    );
    assert_eq!(summary["method"], "GET", "run metadata method: {summary}");
    assert!(
        summary["load_model"].is_string(),
        "run metadata load_model: {summary}"
    );
    match &summary["target"] {
        target_value if target_value.is_u64() => assert_eq!(
            target_value.as_u64(),
            Some(20),
            "run metadata target is the arrival rate: {summary}"
        ),
        target_value => assert!(
            target_value.as_str().unwrap_or_default().contains("20"),
            "run metadata target must describe 20 rps: {summary}"
        ),
    }
    assert_eq!(
        summary["duration_secs"], 1,
        "run metadata duration: {summary}"
    );
    assert!(
        summary.get("timestamp").is_some(),
        "run metadata timestamp: {summary}"
    );
    assert!(
        summary.get("thresholds").is_some(),
        "thresholds slot: {summary}"
    );

    // --- CSV v2 header -----------------------------------------------------
    let csv_path = one_file(dir.path(), ".csv");
    let csv_text = std::fs::read_to_string(&csv_path).expect("read csv");
    let header = csv_text.lines().next().expect("csv header");
    assert_eq!(
        header,
        "timestamp_ms,service_ms,origin,response_code,response_message,thread_name,success,failure_message,bytes,latency_ms"
    );

    // --- sample JSON: origin, with legacy query via serde alias ------------
    let json_path = std::fs::read_dir(dir.path())
        .expect("read export dir")
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .find(|path| {
            path.extension().and_then(|e| e.to_str()) == Some("json")
                && !path
                    .file_name()
                    .is_some_and(|name| name.to_string_lossy().ends_with("_summary.json"))
        })
        .expect("a sample JSON export must exist");
    let samples: Vec<serde_json::Value> =
        serde_json::from_str(&std::fs::read_to_string(&json_path).expect("read samples"))
            .expect("samples are JSON");
    assert!(!samples.is_empty(), "the run retained no samples");
    for sample in &samples {
        assert!(
            sample.get("origin").is_some(),
            "sample JSON must name the origin field: {sample}"
        );
        assert!(
            sample.get("query").is_none(),
            "origin is the v2 name; query must not be emitted: {sample}"
        );
    }

    let mut legacy = samples[0].clone();
    let origin = legacy
        .as_object_mut()
        .expect("sample object")
        .remove("origin")
        .expect("origin exists");
    legacy["query"] = origin;
    let decoded: rustress::ExperimentResult = serde_json::from_value(legacy)
        .expect("legacy 'query' must deserialize through the serde alias");
    let _ = decoded;
}

// ---------------------------------------------------------------------------
// 3. report accepts v2, v1 (10-col), and legacy (17-col) CSV by header
// ---------------------------------------------------------------------------

// SCENE:   operator runs `rustress report -i` on real CSV files in each
//          historical layout
// SEAM:    real binary -> report subcommand -> CSV header-name mapping
// ASSERTS: exit 0 for v2, v1 10-col, and legacy 17-col fixtures
// MUTANT:  map columns by position (or require 'elapsed'); the v2 file fails
//          with "missing required column" and the test goes red
#[test]
fn test_report_accepts_v2_v1_and_legacy_csv_by_header() {
    let dir = tempfile::tempdir().expect("tempdir");
    let env = IsolatedEnv::new();

    let v2 = dir.path().join("v2.csv");
    std::fs::write(
        &v2,
        "timestamp_ms,service_ms,origin,response_code,response_message,thread_name,success,failure_message,bytes,latency_ms\n\
         1700000000000,10,GET /fast,200,OK,vu-1,true,,128,12\n",
    )
    .expect("write v2 fixture");

    let v1 = dir.path().join("v1.csv");
    std::fs::write(
        &v1,
        "timeStamp,elapsed,label,responseCode,responseMessage,threadName,success,failureMessage,bytes,Latency\n\
         1700000000000,10,GET /fast,200,OK,vu-1,true,,128,12\n",
    )
    .expect("write v1 fixture");

    let legacy = dir.path().join("legacy.csv");
    std::fs::write(
        &legacy,
        "timeStamp,elapsed,label,responseCode,responseMessage,threadName,dataType,success,failureMessage,bytes,sentBytes,grpThreads,allThreads,URL,Latency,IdleTime,Connect\n\
         1700000000000,10,GET /fast,200,OK,vu-1,text,true,,128,0,1,1,http://127.0.0.1:1/fast,12,0,0\n",
    )
    .expect("write legacy fixture");

    for (layout, path) in [("v2", &v2), ("v1", &v1), ("legacy", &legacy)] {
        let out = run_sync(&env, &["report", "-i", path.to_str().expect("utf8 path")]);
        assert_eq!(
            out.status.code(),
            Some(0),
            "report must accept the {layout} layout by header name: stdout={} stderr={}",
            stdout_of(&out),
            stderr_of(&out)
        );
        assert!(
            stdout_of(&out).contains("Total Requests: 1"),
            "{layout} report must count its one row: {}",
            stdout_of(&out)
        );
    }
}

// ---------------------------------------------------------------------------
// 4. Unified config auto-load and precedence
// ---------------------------------------------------------------------------

// SCENE:   user config.toml (with a [tui] table and an invalid target_rps)
//          competes with --config, RUSTRESS_*, and CLI flags
// SEAM:    real binary -> unified config loader -> Config::validate
// ASSERTS: user config auto-loads (invalid sentinel is rejected naming
//          target_rps); --config overrides it; RUSTRESS_* overrides --config;
//          CLI overrides RUSTRESS_*; defaults apply with no file/env
// MUTANT:  read only an explicit --config file (today); the auto-load run
//          exits 0 instead of 2 and the test goes red
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_config_toml_auto_load_and_precedence() {
    let server = dummy_server().await;
    let target = server.url("/fast");
    let env = IsolatedEnv::new();

    // User config: invalid target_rps sentinel (proves the file was applied),
    // a timeout, and the [tui] table the unified loader must tolerate.
    std::fs::create_dir_all(env.user_config().parent().expect("config parent"))
        .expect("create user config dir");
    std::fs::write(
        env.user_config(),
        "url = \"http://127.0.0.1:1/user\"\n\
         target_rps = 0\n\
         timeout_secs = 11\n\
         [tui]\n\
         persisted_theme = \"light\"\n",
    )
    .expect("write user config");

    // Tier 4 (auto-load): the user file's target_rps=0 must reach validation.
    let out = run_async(&env, &["--url", &target, "--duration", "1", "--quiet"], &[]).await;
    assert_eq!(
        out.status.code(),
        Some(2),
        "the user config.toml must auto-load: stdout={} stderr={}",
        stdout_of(&out),
        stderr_of(&out)
    );
    assert!(
        stderr_of(&out).contains("target_rps"),
        "the auto-loaded invalid value must be named: {}",
        stderr_of(&out)
    );

    // Tier 3 (--config beats the user file): a valid explicit file starts a run.
    let explicit = env._config.path().join("explicit.toml");
    std::fs::write(&explicit, "target_rps = 5\n").expect("write explicit config");
    let explicit_arg = explicit.to_str().expect("utf8 path").to_string();
    let out = run_async(
        &env,
        &[
            "--config",
            &explicit_arg,
            "--url",
            &target,
            "--duration",
            "1",
            "--quiet",
        ],
        &[],
    )
    .await;
    assert_eq!(
        out.status.code(),
        Some(0),
        "--config must beat the user config.toml: stdout={} stderr={}",
        stdout_of(&out),
        stderr_of(&out)
    );

    // Tier 2 (env beats --config): an invalid env sentinel must win.
    let out = run_async(
        &env,
        &[
            "--config",
            &explicit_arg,
            "--url",
            &target,
            "--duration",
            "1",
            "--quiet",
        ],
        &[("RUSTRESS_ARRIVAL_RATE", "0")],
    )
    .await;
    assert_eq!(
        out.status.code(),
        Some(2),
        "RUSTRESS_* must beat --config: stdout={} stderr={}",
        stdout_of(&out),
        stderr_of(&out)
    );
    assert!(
        stderr_of(&out).contains("target_rps"),
        "the env-sourced invalid value must be named: {}",
        stderr_of(&out)
    );

    // Tier 1 (CLI beats env): a valid CLI rate wins over the invalid env one.
    let out = run_async(
        &env,
        &[
            "--url",
            &target,
            "--arrival-rate",
            "5",
            "--duration",
            "1",
            "--quiet",
        ],
        &[("RUSTRESS_ARRIVAL_RATE", "0")],
    )
    .await;
    assert_eq!(
        out.status.code(),
        Some(0),
        "CLI must beat RUSTRESS_*: stdout={} stderr={}",
        stdout_of(&out),
        stderr_of(&out)
    );

    // Tier 0 (defaults): no file, no env, no rate flag -> default rate runs.
    let fresh = IsolatedEnv::new();
    let out = run_async(
        &fresh,
        &["--url", &target, "--duration", "1", "--quiet"],
        &[],
    )
    .await;
    assert_eq!(
        out.status.code(),
        Some(0),
        "defaults must produce a valid run: stdout={} stderr={}",
        stdout_of(&out),
        stderr_of(&out)
    );
}

// ---------------------------------------------------------------------------
// 5. Collections store: 0600 files, 0700 dir, round-trip, traversal, bounds
// ---------------------------------------------------------------------------

// SCENE:   operator saves a collection holding an Authorization header under
//          XDG_DATA_HOME (fresh tempdir)
// SEAM:    rustress::collections::{Collection, CollectionStore} public API
// ASSERTS: file exists under rustress/collections/ with mode 0600 (dir 0700),
//          reload round-trips verbatim, '../evil' is rejected, bounds prune
// MUTANT:  write with default umask (today's theme persistence ignores
//          permissions) and join the raw id; the mode and traversal
//          assertions go red
//
// The API surface asserted here is the storage contract the ticket names:
// `CollectionStore` mirrors the existing `HistoryStore` (new/with_bounds/
// save/load/list) and `Collection` carries the saved request fields
// (url, method, headers, body).
#[test]
fn test_collections_store_0600_permissions_and_bounds() {
    let root = tempfile::tempdir().expect("tempdir");
    let dir = root.path().join("rustress").join("collections");
    let store = rustress::collections::CollectionStore::new(dir.clone());

    let mut saved = rustress::collections::Collection::new("team-api");
    saved.url = "http://127.0.0.1:1/charge".to_string();
    saved.method = "POST".to_string();
    saved.headers.insert(
        "Authorization".to_string(),
        "Bearer sk-test-abc123".to_string(),
    );

    let path = store.save(&saved).expect("save the collection");
    assert!(
        path.starts_with(&dir),
        "a collection file must live under the collections dir: {path:?}"
    );

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let file_mode = std::fs::metadata(&path)
            .expect("collection metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(
            file_mode, 0o600,
            "collection files carry credentials and must be owner-only"
        );
        let dir_mode = std::fs::metadata(&dir)
            .expect("collections dir metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(dir_mode, 0o700, "the collections dir must be owner-only");
    }

    let loaded = store.load("team-api").expect("reload the collection");
    assert_eq!(loaded.url, saved.url, "round-trip url");
    assert_eq!(loaded.method, saved.method, "round-trip method");
    assert_eq!(
        loaded.headers.get("Authorization"),
        Some(&"Bearer sk-test-abc123".to_string()),
        "round-trip must preserve the credential verbatim"
    );

    let traversal = rustress::collections::Collection::new("../evil");
    assert!(
        store.save(&traversal).is_err(),
        "a path-traversal id must be rejected"
    );
    assert!(
        !root.path().join("evil.json").exists(),
        "a rejected id must never write outside the store"
    );

    // Bounds: entry cap prunes oldest, exactly like the history store.
    let bounded_dir = root.path().join("bounded");
    let bounded = rustress::collections::CollectionStore::with_bounds(bounded_dir, 1, 4096);
    let mut first = rustress::collections::Collection::new("first");
    first.url = "http://127.0.0.1:1/first".to_string();
    let mut second = rustress::collections::Collection::new("second");
    second.url = "http://127.0.0.1:1/second".to_string();
    bounded.save(&first).expect("save first");
    bounded.save(&second).expect("save second");
    assert_eq!(
        bounded.list().len(),
        1,
        "the entry cap must bound the store"
    );
}

// ---------------------------------------------------------------------------
// 6. History list skips corrupt JSON
// ---------------------------------------------------------------------------

// SCENE:   runs dir holds one valid history entry and one corrupt file
// SEAM:    rustress::history::{HistoryEntry, HistoryStore}::list
// ASSERTS: the valid entry is returned and the corrupt file only drops itself
// MUTANT:  let the serde error escape / fail the whole list; the test reds
#[test]
fn test_history_skips_corrupt_json_gracefully() {
    use rustress::core::config::Config;
    use rustress::core::snapshot::StatsSnapshot;
    use rustress::history::{HistoryEntry, HistoryStore};

    let root = tempfile::tempdir().expect("tempdir");
    let runs = root.path().join("rustress").join("runs");
    std::fs::create_dir_all(&runs).expect("create runs dir");
    let store = HistoryStore::new(runs.clone());

    let cfg = Config {
        url: "http://127.0.0.1:1/x".to_string(),
        steady_dur_secs: 1,
        ..Default::default()
    };
    let snapshot = StatsSnapshot {
        requests: 3,
        success: 3,
        ..Default::default()
    };
    let entry = HistoryEntry::from_run(&cfg, &snapshot);
    store.save(&entry).expect("save the valid entry");
    std::fs::write(runs.join("broken.json"), "{broken").expect("write corrupt fixture");

    let listed = store.list();
    assert_eq!(
        listed.len(),
        1,
        "one corrupt file must not hide or fail the valid entry"
    );
    assert_eq!(listed[0].id, entry.id);
}

// ---------------------------------------------------------------------------
// 7. PTY: a SIGKILLed sandboxed worker still restores the terminal
// ---------------------------------------------------------------------------

/// Python PTY driver: raw terminal -> SIGKILL the sandbox worker -> the
/// supervisor must exit non-zero AND the terminal must be restored.
///
/// It keeps the slave fd open so the termios state survives the child, and it
/// finds the worker by the sandbox sentinel in `/proc/<pid>/environ`.
const PTY_DRIVER: &str = r##"
import fcntl, os, pty, signal, struct, subprocess, sys, termios, time

bin_path = sys.argv[1]
deadline = time.time() + 30
master, slave = pty.openpty()
fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", 40, 120, 0, 0))
proc = subprocess.Popen([bin_path, "--sandbox=strict"], stdin=slave,
                        stdout=slave, stderr=slave, start_new_session=True)

def attrs():
    return termios.tcgetattr(slave)

def raw_now():
    return not (attrs()[3] & termios.ECHO)

while time.time() < deadline and proc.poll() is None and not raw_now():
    time.sleep(0.05)
if not raw_now():
    os.set_blocking(master, False)
    try:
        out = os.read(master, 65536)
    except OSError:
        out = b""
    print("driver: TUI never entered raw mode (exit=%r); pty output=%r"
          % (proc.poll(), out[-2000:]))
    if proc.poll() is None:
        proc.kill()
    sys.exit(1)

def descendants(root):
    children = {}
    for pid in os.listdir("/proc"):
        if not pid.isdigit():
            continue
        try:
            with open("/proc/%s/stat" % pid, "rb") as f:
                data = f.read()
            ppid = int(data.rsplit(b")", 1)[1].split()[1])
            children.setdefault(ppid, []).append(int(pid))
        except (OSError, IndexError, ValueError):
            continue
    seen, stack = [], [root]
    while stack:
        for child in children.get(stack.pop(), []):
            seen.append(child)
            stack.append(child)
    return seen

worker = None
while time.time() < deadline and proc.poll() is None:
    for pid in descendants(proc.pid):
        try:
            with open("/proc/%d/environ" % pid, "rb") as f:
                env = f.read()
        except OSError:
            continue
        if b"RUSTRESS_SANDBOX_WORKER=1" in env:
            worker = pid
            break
    if worker is not None:
        break
    time.sleep(0.05)
if worker is None:
    print("driver: no sandbox worker found (supervisor exit=%r)" % (proc.poll(),))
    if proc.poll() is None:
        proc.kill()
    sys.exit(1)

os.kill(worker, signal.SIGKILL)
try:
    code = proc.wait(timeout=10)
except subprocess.TimeoutExpired:
    proc.kill()
    proc.wait()
    print("driver: supervisor did not exit after the worker SIGKILL")
    sys.exit(1)

lflag = attrs()[3]
echo_on = bool(lflag & termios.ECHO)
canon = bool(lflag & termios.ICANON)
print("driver: supervisor exit=%r echo=%d icanon=%d"
      % (code, echo_on, canon))
if code == 0:
    print("driver: a SIGKILLed worker must make the supervisor exit non-zero")
    sys.exit(1)
if not (echo_on and canon):
    print("driver: terminal not restored (ECHO/ICANON still off)")
    sys.exit(1)
sys.exit(0)
"##;

// SCENE:   TUI runs under a real PTY inside the sandbox supervisor; the
//          sandboxed worker is SIGKILLed
// SEAM:    supervisor re-exec (ADR-0001) -> worker SIGKILL -> parent exit and
//          terminal termios on the PTY
// ASSERTS: supervisor exits non-zero and the PTY has ECHO and ICANON back on
// MUTANT:  let the supervisor just wait and exit without touching termios
//          (today); the terminal stays raw and the test goes red
#[cfg(unix)]
#[test]
fn test_pty_sigkill_restores_terminal() {
    let env = IsolatedEnv::new();
    let dir = tempfile::tempdir().expect("driver tempdir");
    let driver = dir.path().join("pty_driver.py");
    std::fs::write(&driver, PTY_DRIVER).expect("write the pty driver");

    let mut cmd = Command::new("python3");
    cmd.arg(&driver).arg(env!("CARGO_BIN_EXE_rustress"));
    cmd.env("XDG_CONFIG_HOME", &env.config_home)
        .env("XDG_DATA_HOME", &env.data_home)
        .env("RUSTRESS_DATA_DIR", env.data_home.join("rustress-data"))
        .env("HOME", env.data_home.join("home"))
        .env("NO_COLOR", "1");

    let out = cmd.output().expect("spawn python3 (the PTY driver)");
    assert!(
        out.status.success(),
        "PTY scene failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

// SCENE:   operator passes a URL containing userinfo credentials and exports
//          schema-v2 summary artifacts
// SEAM:    real binary -> headless run -> export_summary_v2 -> _summary.json
// ASSERTS: exit 0, schema_version == 2, summary url omits userinfo, and
//          neither username nor password appears anywhere in _summary.json
// MUTANT:  serialize raw cfg.url instead of redact_url_userinfo(&cfg.url) in
//          build_summary_v2_value; the secret leaks into _summary.json and this
//          end-to-end test goes red
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_summary_v2_redacts_url_userinfo_end_to_end() {
    let server = dummy_server().await;
    let clean_url = server.url("/fast");
    let secret_user = "alice";
    let secret_pass = "s3cr3t-pass";
    let cred_url = clean_url.replacen(
        "http://",
        &format!("http://{secret_user}:{secret_pass}@"),
        1,
    );

    let dir = tempfile::tempdir().expect("tempdir");
    let prefix = dir.path().join("run");
    let prefix_arg = prefix.to_str().expect("utf8 prefix").to_string();
    let env = IsolatedEnv::new();

    let out = run_async(
        &env,
        &[
            "--url",
            &cred_url,
            "--arrival-rate",
            "5",
            "--duration",
            "1",
            "--out",
            &prefix_arg,
            "--quiet",
        ],
        &[],
    )
    .await;
    assert_eq!(
        out.status.code(),
        Some(0),
        "run with userinfo URL must succeed: stdout={} stderr={}",
        stdout_of(&out),
        stderr_of(&out)
    );

    let summary_path = one_file(dir.path(), "_summary.json");
    let summary_text = std::fs::read_to_string(&summary_path).expect("read summary");
    let summary: serde_json::Value =
        serde_json::from_str(&summary_text).expect("summary must be valid JSON");

    assert_eq!(summary["schema_version"], 2);
    assert_eq!(
        summary["url"],
        clean_url.as_str(),
        "exported summary url must strip userinfo credentials: {summary}"
    );
    assert!(
        !summary_text.contains(secret_pass),
        "password must never appear in exported _summary.json: {summary_text}"
    );
    assert!(
        !summary_text.contains(secret_user),
        "username must never appear in exported _summary.json: {summary_text}"
    );
}
