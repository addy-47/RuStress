//! ============================================================================
//! export_honesty_test.rs — ticket 15: versioned honest exports, loopback dummy
//! ============================================================================
//! Category     : Integration Test
//! Component    : `rustress` binary `--out` export path; `dummy` subcommand
//! Prerequisites: none (real dummy target on an ephemeral port, real files)
//! Execution    : cargo test --test export_honesty_test
//!
//! Scenes are written against the Phase 1 target in
//! `docs/specs/export-dummy-spec.md`. The summary/CSV scenes drive the real
//! binary with `--out` and parse the files it writes — the production
//! caller, not the exporter functions in isolation. The dummy scene drives
//! the real `dummy` subcommand and probes its socket: `DummyServer` has no
//! `local_addr()` accessor today (and `run()` reports no bound address),
//! so the loopback property is pinned at the socket it actually binds;
//! see the baseline for the `local_addr()` expand step.
//! ============================================================================

mod common;

use std::net::{IpAddr, SocketAddr, TcpStream, UdpSocket};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use common::dummy_server;

/// Kill-on-drop wrapper so a panicking assertion cannot leak a dummy server.
struct ChildGuard(Child);

impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Run the real binary headless with `--out <prefix>` against the dummy
/// target; return the temp dir (kept alive by the caller) and exit code.
async fn run_with_out(dir: &std::path::Path) -> Option<i32> {
    let server = dummy_server().await;
    let prefix = dir.join("run");
    let out = tokio::time::timeout(
        Duration::from_secs(30),
        tokio::process::Command::new(env!("CARGO_BIN_EXE_rustress"))
            .args([
                "--url",
                &server.url("/fast"),
                "--rate",
                "20",
                "--duration",
                "1",
                "--quiet",
                "--out",
                prefix.to_str().unwrap(),
            ])
            .output(),
    )
    .await
    .expect("the export run must finish within 30s")
    .expect("spawn the CLI");
    out.status.code()
}

fn find_artifact(dir: &std::path::Path, suffix: &str) -> std::path::PathBuf {
    std::fs::read_dir(dir)
        .expect("read export dir")
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .find(|path| {
            path.to_string_lossy().ends_with(suffix)
                && (suffix != ".csv" || !path.to_string_lossy().ends_with("_summary.json"))
        })
        .expect("the binary must write the artifact")
}

// SCENE:   operator exports a completed run with --out and hands
//          summary.json to downstream tooling
// SEAM:    real binary `--out` -> summary.json file on disk
// ASSERTS: the summary parses as JSON with schema_version == 1 and carries
//          the authoritative snapshot fields: bytes > 0 (the dummy bodies
//          were counted), numeric mean_service_ms > 0 and
//          avg_queue_wait_ms >= 0, a status_codes object counting the
//          200s, an error_counts object, and measurement_valid true for
//          this clean run. total_requests > 0 guards against a silent
//          no-run passing the field checks.
// MUTANT:  keep the 12-field exporter (no schema_version, no bytes/means/
//          breakdowns); every new field reads back as JSON null and the
//          version assertion goes red (F-38, F-39; export half of F-11)
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_written_summary_is_versioned_and_complete() {
    let dir = tempfile::tempdir().expect("temp dir");
    let code = run_with_out(dir.path()).await;
    assert_eq!(code, Some(0), "a clean export run must exit 0");

    let path = find_artifact(dir.path(), "_summary.json");
    let summary: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).expect("read summary back"))
            .expect("summary must be valid JSON");

    assert_eq!(
        summary["schema_version"], 1,
        "summary.json must carry schema_version 1: {summary}"
    );
    let total_requests = summary["total_requests"]
        .as_u64()
        .expect("total_requests must be present");
    assert!(
        total_requests > 0,
        "the run must have executed requests, otherwise the fields prove nothing"
    );

    let bytes = summary["bytes"]
        .as_u64()
        .expect("bytes must be an integer field of the summary");
    assert!(
        bytes > 0,
        "bytes counted from the dummy response bodies must be positive, got {bytes}"
    );

    let mean_service_ms = summary["mean_service_ms"]
        .as_f64()
        .expect("mean_service_ms must be a numeric field of the summary");
    assert!(
        mean_service_ms > 0.0,
        "a run against /fast (10-50 ms) must report a positive mean service time, \
         got {mean_service_ms}"
    );

    let avg_queue_wait_ms = summary["avg_queue_wait_ms"]
        .as_f64()
        .expect("avg_queue_wait_ms must be a numeric field of the summary");
    assert!(
        avg_queue_wait_ms >= 0.0,
        "average queue wait cannot be negative, got {avg_queue_wait_ms}"
    );

    let ok_count = summary["status_codes"]["200"]
        .as_u64()
        .expect("status_codes must count the 200 responses");
    assert_eq!(
        ok_count, total_requests,
        "every request in this clean run returned 200"
    );

    assert!(
        summary["error_counts"].is_object(),
        "error_counts must ship as an object (empty on a clean run): {}",
        summary["error_counts"]
    );
    assert_eq!(
        summary["measurement_valid"], true,
        "a run with no shed requests is measurement-valid"
    );
}

// SCENE:   operator opens the CSV export of a real run
// SEAM:    real binary `--out` -> CSV file on disk
// ASSERTS: no placeholder column survives where a real value exists: if a
//          URL column is present, every data row's URL cell is non-empty;
//          if the column was dropped as dishonest, the assertion passes
//          by absence. Rows exist (one per retained result) so the check
//          cannot pass on an empty file.
// MUTANT:  keep the constant empty URL cell under a JMeter-shaped header;
//          the column is present and every row fails the non-empty check
//          (F-36)
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_csv_url_column_is_honest_or_absent() {
    let dir = tempfile::tempdir().expect("temp dir");
    let code = run_with_out(dir.path()).await;
    assert_eq!(code, Some(0), "a clean export run must exit 0");

    let path = find_artifact(dir.path(), ".csv");
    let mut reader = csv::Reader::from_path(&path).expect("open the exported csv");
    let headers = reader.headers().expect("csv must have a header row");
    let url_col = headers.iter().position(|h| h == "URL");

    let rows: Vec<csv::StringRecord> = reader
        .records()
        .collect::<Result<_, _>>()
        .expect("every csv row must parse");
    assert!(
        !rows.is_empty(),
        "the export run must retain results, or the URL check proves nothing"
    );

    if let Some(col) = url_col {
        let empty = rows.iter().filter(|row| row[col].is_empty()).count();
        assert_eq!(
            empty,
            0,
            "URL column is present but {empty} of {} rows carry the empty \
             placeholder instead of a real URL",
            rows.len()
        );
    }
}

// SCENE:   developer starts `rustress dummy` for a local rehearsal
// SEAM:    real binary `dummy` subcommand -> bound socket
// ASSERTS: the default bind is loopback-only: the server answers on
//          127.0.0.1 (upstream guard: the dummy really started) and a
//          connection to this host's non-loopback address is refused.
//          (After the backend adds a bound-address accessor such as
//          `DummyServer::local_addr()`, QA pins the accessor directly;
//          today `run()` binds and reports nothing, so the socket is
//          the only honest seam.)
// MUTANT:  keep binding 0.0.0.0:{port} in DummyServer::run; the
//          non-loopback probe connects successfully and the dummy is
//          exposed on every interface by default (F-38 dummy half)
#[test]
fn the_dummy_subcommand_binds_loopback_by_default() {
    // A host-local non-loopback address via the default-route trick (UDP
    // connect sends no traffic; it only selects the egress interface).
    let probe = UdpSocket::bind("0.0.0.0:0").expect("bind a UDP probe socket");
    probe
        .connect("8.8.8.8:80")
        .expect("select the default route");
    let external_ip: IpAddr = probe.local_addr().expect("read the probe address").ip();
    assert!(
        !external_ip.is_loopback(),
        "test environment has no non-loopback address to probe with: {external_ip}"
    );

    // Reserve a free port, then hand it to the dummy subcommand.
    let port = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("reserve a free port");
        listener
            .local_addr()
            .expect("read the reserved port")
            .port()
    };
    let child = Command::new(env!("CARGO_BIN_EXE_rustress"))
        .args(["dummy", "--port", &port.to_string()])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn the dummy subcommand");
    let _guard = ChildGuard(child);

    // Upstream guard: the dummy must actually come up on loopback first.
    let loopback = SocketAddr::from(([127, 0, 0, 1], port));
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    let mut up = false;
    while std::time::Instant::now() < deadline {
        if TcpStream::connect(loopback).is_ok() {
            up = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(up, "the dummy subcommand never came up on loopback:{port}");

    let external = SocketAddr::new(external_ip, port);
    assert!(
        TcpStream::connect_timeout(&external, Duration::from_secs(2)).is_err(),
        "the dummy must not answer on the non-loopback address {external_ip}; \
         its default bind must be loopback, not 0.0.0.0"
    );
}
