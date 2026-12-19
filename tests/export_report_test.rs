//! export_report_test — binary/engine exports agree with the run
//!
//! Category     : Integration Test
//! Component    : `export::{export_csv, export_json, export_summary}` and
//!                the binary `--out` / `report -i` paths -> files/stdout
//! Prerequisites: real dummy/axum targets on ephemeral ports, real tempfiles
//! Execution    : cargo test --test export_report_test

mod common;

use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use axum::Router;
use axum::extract::State;
use axum::routing::get;

use rustress::core::config::{Config, Mode};
use rustress::core::result::ExperimentResult;
use rustress::core::snapshot::StatsSnapshot;
use rustress::export::{export_csv, export_json, export_summary};

use common::{
    Harness, TestServer, binary, binary_output, cfg_for, dummy_server, exported_file, serve,
};

/// The value printed after `label` on its report line, parsed as a count.
fn printed_count(output: &str, label: &str) -> u64 {
    output
        .lines()
        .filter_map(|line| line.trim().strip_prefix(label))
        .next()
        .unwrap_or_else(|| panic!("report output must carry a '{label}' line: {output}"))
        .trim()
        .parse()
        .unwrap_or_else(|_| panic!("'{label}' must be followed by a count: {output}"))
}

/// Run the real binary headless with `--out <prefix>` against the dummy
/// target; return the temp dir (kept alive by the caller) and exit code.
async fn run_with_out(dir: &std::path::Path) -> Option<i32> {
    let server = dummy_server().await;
    let prefix = dir.join("run");
    let out = tokio::time::timeout(
        Duration::from_secs(30),
        binary()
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

/// Requests in the fixed workload: enough to prove counting, few enough to
/// stay exact under cancellation (one virtual user, 50 ms think time gives
/// the canceller a wide window after the last counted response).
const TARGET_REQUESTS: u64 = 10;

async fn handler_counted_ok(State(counter): State<Arc<AtomicU64>>) -> &'static str {
    counter.fetch_add(1, Ordering::Relaxed);
    "ok"
}

async fn counted_ok_server(counter: Arc<AtomicU64>) -> TestServer {
    serve(Router::new().route("/counted", get(handler_counted_ok).with_state(counter))).await
}

/// Run one virtual user against `url` until the server has counted exactly
/// `target` requests, then cancel inside the think-time window so the
/// executed count is deterministic. Returns (snapshot, retained, observed).
async fn run_until_server_count(
    url: &str,
    counter: &Arc<AtomicU64>,
    target: u64,
    out_prefix: Option<String>,
) -> (StatsSnapshot, Vec<ExperimentResult>, u64) {
    let cfg = Config {
        url: url.to_string(),
        mode: Mode::Users,
        num_users: 1,
        think_time_ms: 50,
        steady_dur_secs: 600,
        timeout_secs: 5,
        out_prefix,
        ..Default::default()
    };
    // Production-default harness: retention follows `out_prefix` exactly as
    // `LoadEngine::new` does in production, so this helper pins that wiring
    // (Some retains, None does not) rather than deriving it test-side.
    let harness = Harness::new_production_default(cfg).expect("engine");
    let stats = Arc::clone(harness.stats());
    let cancel = harness.cancel_token();

    let handle = tokio::spawn(async move {
        harness.run().await;
    });

    let deadline = Instant::now() + Duration::from_secs(15);
    while counter.load(Ordering::Relaxed) < target {
        assert!(
            Instant::now() < deadline,
            "the server counted only {} of {target} requests; the workload never happened",
            counter.load(Ordering::Relaxed)
        );
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    cancel.cancel();
    handle.await.expect("engine task must not panic");

    (
        stats.snapshot(),
        stats.get_results(),
        counter.load(Ordering::Relaxed),
    )
}

fn assert_counters_equal(a: &StatsSnapshot, b: &StatsSnapshot) {
    assert_eq!(a.requests, b.requests, "requests differ");
    assert_eq!(a.success, b.success, "success differs");
    assert_eq!(a.fail, b.fail, "fail differs");
    assert_eq!(a.bytes, b.bytes, "bytes differ");
    assert_eq!(
        a.dropped_scheduled, b.dropped_scheduled,
        "dropped_scheduled differs"
    );
    assert_eq!(
        a.dropped_results, b.dropped_results,
        "dropped_results differs"
    );
    assert_eq!(a.status_codes, b.status_codes, "status_codes differ");
    assert_eq!(
        a.measurement_valid, b.measurement_valid,
        "measurement_valid differs"
    );
    assert_eq!(a.inflight, 0, "run must drain before returning");
    assert_eq!(b.inflight, 0, "run must drain before returning");
}

// SCENE:   operator runs against the dummy /fast target and exports CSV/JSON/summary files
// SEAM:    LoadEngine run -> export_csv/export_json/export_summary -> files read back
// ASSERTS: CSV has the honest 10-column header and one row per result matching the retained rows; JSON round-trips; summary counters equal the live snapshot
// MUTANT:  derive the summary from the retention ring length instead of the authoritative counters; totals diverge from the snapshot
/// A report of a completed run must be readable and must agree with the run.
#[tokio::test]
async fn a_completed_run_reports_agree_with_its_live_counters() {
    let server = dummy_server().await;
    let mut cfg = cfg_for(&server.url("/fast"));
    cfg.target_rps = 25;
    cfg.steady_dur_secs = 1;
    let harness = Harness::new(cfg).expect("config should construct an engine");

    harness.run().await;

    let snapshot = harness.snapshot();
    let results = harness.results();
    assert!(
        snapshot.requests > 0,
        "the run must have executed requests, otherwise the report proves nothing"
    );

    let dir = tempfile::tempdir().expect("temp dir");
    let csv_path = dir.path().join("run.csv");
    let json_path = dir.path().join("run.json");
    let summary_path = dir.path().join("run_summary.json");

    export_csv(&results, csv_path.to_str().unwrap()).expect("csv export");
    export_json(&results, json_path.to_str().unwrap()).expect("json export");
    export_summary(results.len(), &snapshot, summary_path.to_str().unwrap())
        .expect("summary export");

    let csv = std::fs::read_to_string(&csv_path).expect("read csv back");
    let mut reader = csv::Reader::from_reader(csv.as_bytes());
    let headers = reader.headers().expect("csv must have a header");
    let expected_columns = [
        "timestamp_ms",
        "service_ms",
        "origin",
        "response_code",
        "response_message",
        "thread_name",
        "success",
        "failure_message",
        "bytes",
        "latency_ms",
    ];
    assert_eq!(
        headers.iter().collect::<Vec<_>>(),
        expected_columns.to_vec(),
        "the honest 10-column header is the file's contract with downstream tooling"
    );
    for removed in [
        "dataType",
        "sentBytes",
        "grpThreads",
        "allThreads",
        "URL",
        "IdleTime",
        "Connect",
    ] {
        assert!(
            !headers.iter().any(|header| header == removed),
            "placeholder column {removed} must be absent from the honest header"
        );
    }
    let rows: Vec<csv::StringRecord> = reader
        .records()
        .collect::<Result<_, _>>()
        .expect("every csv row must parse");
    assert_eq!(
        rows.len(),
        results.len(),
        "the CSV must hold one row per retained result"
    );
    for (row, result) in rows.iter().zip(&results) {
        assert_eq!(row[0], result.timestamp.timestamp_millis().to_string());
        assert_eq!(
            row[1],
            format!("{:.3}", result.service_time.as_micros() as f64 / 1000.0)
        );
        assert_eq!(row[2], result.query);
        assert_eq!(row[3], result.status.to_string());
        let expected_reason = reqwest::StatusCode::from_u16(result.status)
            .ok()
            .and_then(|code| code.canonical_reason())
            .unwrap_or("");
        assert_eq!(&row[4], expected_reason);
        assert_eq!(row[5], result.user_id);
        assert_eq!(row[6], result.success.to_string());
        assert_eq!(row[7], result.error.clone().unwrap_or_default());
        assert_eq!(row[8], result.bytes.max(0).to_string());
        assert_eq!(
            row[9],
            format!("{:.3}", result.latency.as_micros() as f64 / 1000.0)
        );
    }

    let json_text = std::fs::read_to_string(&json_path).expect("read json back");
    let decoded: Vec<rustress::core::result::ExperimentResult> =
        serde_json::from_str(&json_text).expect("json must deserialize back to results");
    assert_eq!(decoded.len(), results.len());
    let statuses: HashSet<u16> = decoded.iter().map(|r| r.status).collect();
    assert_eq!(statuses, HashSet::from([200]));

    let summary: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&summary_path).expect("read summary back"))
            .expect("summary must be valid JSON");
    assert_eq!(summary["total_requests"], snapshot.requests);
    assert_eq!(summary["total_success"], snapshot.success);
    assert_eq!(summary["total_fail"], snapshot.fail);
    assert_eq!(summary["dropped_scheduled"], 0);
    assert_eq!(summary["measurement_valid"], true);
    assert_eq!(summary["results_retained"], results.len());
    assert_eq!(summary["results_evicted_from_ring"], 0);
    let p50 = summary["p50_us"]
        .as_u64()
        .expect("p50_us must be an integer");
    let p99 = summary["p99_us"]
        .as_u64()
        .expect("p99_us must be an integer");
    assert!(
        p50 > 0,
        "a completed run must report a non-zero p50, got {p50}"
    );
    assert!(
        p50 <= p99,
        "p50 must not exceed p99 in the summary: {p50} vs {p99}"
    );
}

// SCENE:   operator saturates a run (200 rps, ceiling 2) against the dummy /medium route
// SEAM:    LoadEngine run -> export_summary -> summary.json dropped_scheduled/measurement_valid
// ASSERTS: the fixture actually sheds, and the written summary records dropped_scheduled > 0 with measurement_valid false
// MUTANT:  hardcode measurement_valid true in export_summary; a shed run presents void latency as target truth
/// The summary must state, not hide, that a run shed requests.
///
/// The measurement-validity rule is that a non-zero `dropped_scheduled` makes
/// the run's latency figures describe the generator rather than the target, and
/// that has to be visible in the artifact, not only in the terminal output.
#[tokio::test]
async fn a_shed_run_is_marked_invalid_in_the_written_summary() {
    let server = dummy_server().await;
    let mut cfg = cfg_for(&server.url("/medium"));
    cfg.target_rps = 200;
    cfg.steady_dur_secs = 1;
    cfg.max_concurrency = 2;
    let harness = Harness::new(cfg).expect("config should construct an engine");

    harness.run().await;

    let snapshot = harness.snapshot();
    assert!(
        snapshot.dropped_scheduled > 0,
        "two permits against the 100-300ms /medium route at 200 rps must saturate"
    );

    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("shed_summary.json");
    let results = harness.results();
    export_summary(results.len(), &snapshot, path.to_str().unwrap()).expect("summary export");

    let summary: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).expect("read summary back"))
            .expect("summary must be valid JSON");
    assert_eq!(summary["dropped_scheduled"], snapshot.dropped_scheduled);
    assert_eq!(
        summary["measurement_valid"], false,
        "a shed run must not present its latency figures as describing the target"
    );
}

// SCENE:   operator runs a headless load test with --out against the dummy
//          /error route, then summarises the exported CSV with `report -i`
// SEAM:    real binary headless run -> exported CSV/summary.json on disk ->
//          real binary `report -i <csv>` -> printed Total/Success/Failed
// ASSERTS: the report's Total Requests/Success/Failed equal the summary.json
//          counters (total_requests/total_success/total_fail) from the same
//          run, and the /error mix produced both successes and failures so
//          neither count is vacuous; summary.json is the oracle because the
//          dummy's 500/429/200 split is random, so no count is hardcoded
// MUTANT:  restore positional column indices in report_from_csv
//          (success = column 7, error = column 8); on the honest 10-column
//          export column 7 is failureMessage, so every row counts as failed
//          and the printed Success diverges from total_success
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn report_counts_agree_with_summary_json_after_a_headless_run() {
    let server = dummy_server().await;
    let dir = tempfile::tempdir().expect("temp dir");
    let prefix = dir.path().join("roundtrip");

    let out = binary_output(binary().args([
        "--url",
        &server.url("/error"),
        "--rate",
        "100",
        "--duration",
        "1",
        "--quiet",
        "--out",
        prefix.to_str().unwrap(),
    ]))
    .await;
    assert_eq!(
        out.status.code(),
        Some(0),
        "the headless run must complete: stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    let csv_path = exported_file(dir.path(), ".csv");
    let summary_path = exported_file(dir.path(), "_summary.json");
    let summary: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&summary_path).expect("read summary back"))
            .expect("summary must be valid JSON");
    let total = summary["total_requests"]
        .as_u64()
        .expect("total_requests must be an integer");
    let success = summary["total_success"]
        .as_u64()
        .expect("total_success must be an integer");
    let fail = summary["total_fail"]
        .as_u64()
        .expect("total_fail must be an integer");
    assert!(total > 0, "the run must have executed requests: {summary}");
    assert!(
        success > 0,
        "the /error mix must yield successes, otherwise the comparison is vacuous: {summary}"
    );
    assert!(
        fail > 0,
        "the /error mix must yield failures, otherwise the comparison is vacuous: {summary}"
    );

    let report = binary_output(binary().args(["report", "-i", csv_path.to_str().unwrap()])).await;
    assert_eq!(
        report.status.code(),
        Some(0),
        "the report run must complete: stderr: {}",
        String::from_utf8_lossy(&report.stderr)
    );
    let stdout = String::from_utf8_lossy(&report.stdout);
    assert_eq!(printed_count(&stdout, "Total Requests:"), total, "{stdout}");
    assert_eq!(printed_count(&stdout, "Success:"), success, "{stdout}");
    assert_eq!(printed_count(&stdout, "Failed:"), fail, "{stdout}");
}

// SCENE:   operator summarises a CSV written by the pre-0.1.3 exporter
//          (the 17-column JMeter layout) with `report -i`
// SEAM:    real binary `report -i <legacy.csv>` -> printed Total/Success/
//          Failed and Errors lines, over a hand-written fixture with known
//          rows (3 successes, 2 failures carrying distinct error text)
// ASSERTS: Total is 5, Success is 3, Failed is 2, and both failure messages
//          appear in the Errors section — the counts come from the columns
//          named `success`/`failureMessage`, wherever they sit in the row
// MUTANT:  read success/error positionally (columns 7/8, the 10-column
//          indices); in the 17-column layout column 7 is dataType ("text"),
//          so all 5 rows count as failed and the errors read as byte counts
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn report_reads_the_legacy_17_column_layout_by_header_name() {
    let dir = tempfile::tempdir().expect("temp dir");
    let csv_path = dir.path().join("legacy.csv");
    std::fs::write(
        &csv_path,
        concat!(
            "timeStamp,elapsed,label,responseCode,responseMessage,threadName,dataType,success,failureMessage,bytes,sentBytes,grpThreads,allThreads,URL,Latency,IdleTime,Connect\n",
            "1700000000000,1000,alpha,200,,user-1,text,true,,512,0,1,1,http://127.0.0.1/alpha,1100,0,3\n",
            "1700000001000,2000,beta,200,,user-2,text,true,,256,0,1,1,http://127.0.0.1/beta,2100,0,3\n",
            "1700000002000,3000,gamma,500,boom-gamma,user-3,text,false,boom-gamma,128,0,1,1,http://127.0.0.1/gamma,3100,0,3\n",
            "1700000003000,4000,delta,429,boom-delta,user-4,text,false,boom-delta,129,0,1,1,http://127.0.0.1/delta,4100,0,3\n",
            "1700000004000,5000,epsilon,200,,user-5,text,true,,999,0,1,1,http://127.0.0.1/epsilon,5100,0,3\n",
        ),
    )
    .expect("write legacy csv fixture");

    let report = binary_output(binary().args(["report", "-i", csv_path.to_str().unwrap()])).await;
    assert_eq!(
        report.status.code(),
        Some(0),
        "the report run must complete: stderr: {}",
        String::from_utf8_lossy(&report.stderr)
    );
    let stdout = String::from_utf8_lossy(&report.stdout);
    assert_eq!(printed_count(&stdout, "Total Requests:"), 5, "{stdout}");
    assert_eq!(printed_count(&stdout, "Success:"), 3, "{stdout}");
    assert_eq!(printed_count(&stdout, "Failed:"), 2, "{stdout}");
    assert!(
        stdout.contains("boom-gamma"),
        "the gamma failureMessage must reach the Errors section: {stdout}"
    );
    assert!(
        stdout.contains("boom-delta"),
        "the delta failureMessage must reach the Errors section: {stdout}"
    );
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

    let path = exported_file(dir.path(), "_summary.json");
    let summary: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).expect("read summary back"))
            .expect("summary must be valid JSON");

    assert_eq!(
        summary["schema_version"], 2,
        "summary.json must carry schema_version 2: {summary}"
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

    let path = exported_file(dir.path(), ".csv");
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

// SCENE:   operator runs the identical workload twice, once exporting and
//          once not (`--out`-equivalent seam: Config::out_prefix)
// SEAM:    LoadEngine run (Users, cancel-at-count) -> RunStats::snapshot()
// ASSERTS: snapshot counters are identical with and without export
//          retention, and both equal the server-observed count
// MUTANT:  fold totals through the retention ring (or skip counting when
//          not retaining); the no-export snapshot undercounts and the
//          equality assertions go red (F-23, ticket 11)
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn totals_are_identical_with_and_without_export_retention() {
    let counter_plain = Arc::new(AtomicU64::new(0));
    let server_plain = counted_ok_server(Arc::clone(&counter_plain)).await;
    let (plain, _retained_plain, observed_plain) = run_until_server_count(
        &server_plain.url("/counted"),
        &counter_plain,
        TARGET_REQUESTS,
        None,
    )
    .await;

    let counter_export = Arc::new(AtomicU64::new(0));
    let server_export = counted_ok_server(Arc::clone(&counter_export)).await;
    let (export, _retained_export, observed_export) = run_until_server_count(
        &server_export.url("/counted"),
        &counter_export,
        TARGET_REQUESTS,
        Some("retention-fixture".to_string()),
    )
    .await;

    assert_eq!(observed_plain, TARGET_REQUESTS);
    assert_eq!(observed_export, TARGET_REQUESTS);
    assert_eq!(
        plain.requests, TARGET_REQUESTS,
        "the no-export run must count every executed request: {plain:?}"
    );
    assert_eq!(plain.success, TARGET_REQUESTS);
    assert_eq!(plain.fail, 0);
    assert_eq!(
        plain.bytes,
        TARGET_REQUESTS * 2,
        "each `ok` response contributes exactly 2 streamed bytes"
    );
    assert_eq!(plain.dropped_scheduled, 0);
    assert_counters_equal(&plain, &export);
}

// SCENE:   operator runs without requesting an export
// SEAM:    LoadEngine run -> RunStats::get_results()
// ASSERTS: no per-request results are retained (the ring is not allocated
//          when exporting is not requested), while totals still count
// MUTANT:  allocate ResultLog unconditionally (0.1.2 behaviour), or drop
//          the `out_prefix` wiring in `LoadEngine::new`; the retained
//          length is TARGET_REQUESTS, not 0, and this goes red
//          (F-23, ticket 11). The helper enters through
//          `Harness::new_production_default` (= `LoadEngine::new`), so
//          this pins the production wiring; the explicit
//          `new_with_retention` seam is pinned separately below.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn requests_are_not_retained_without_an_export_prefix() {
    let counter = Arc::new(AtomicU64::new(0));
    let server = counted_ok_server(Arc::clone(&counter)).await;
    let (snapshot, retained, observed) =
        run_until_server_count(&server.url("/counted"), &counter, TARGET_REQUESTS, None).await;

    assert_eq!(observed, TARGET_REQUESTS);
    assert_eq!(snapshot.requests, TARGET_REQUESTS);
    assert!(
        retained.is_empty(),
        "without `--out` no ResultLog may be allocated, retained {} results",
        retained.len()
    );
}

// SCENE:   operator runs with an export requested
// SEAM:    LoadEngine run -> retained results -> CSV/JSON/summary files
// ASSERTS: all three report files are complete for the fixed workload:
//          header + TARGET_REQUESTS csv rows, TARGET_REQUESTS json records,
//          summary totals equal the snapshot counters
// MUTANT:  drop retention when exporting (or export from counters only
//          with an empty ring); csv/json row counts fall short and this
//          control goes red (ticket 11 preservation pin)
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn exported_reports_are_complete_when_retention_is_requested() {
    let counter = Arc::new(AtomicU64::new(0));
    let server = counted_ok_server(Arc::clone(&counter)).await;
    let (snapshot, retained, observed) = run_until_server_count(
        &server.url("/counted"),
        &counter,
        TARGET_REQUESTS,
        Some("retention-fixture".to_string()),
    )
    .await;

    assert_eq!(observed, TARGET_REQUESTS);
    assert_eq!(snapshot.requests, TARGET_REQUESTS);
    assert_eq!(
        retained.len() as u64,
        TARGET_REQUESTS,
        "an exporting run must retain every result of this short workload"
    );

    let dir = tempfile::tempdir().expect("temp dir");
    let csv_path = dir.path().join("run.csv");
    let json_path = dir.path().join("run.json");
    let summary_path = dir.path().join("run_summary.json");
    export_csv(&retained, csv_path.to_str().unwrap()).expect("csv export");
    export_json(&retained, json_path.to_str().unwrap()).expect("json export");
    export_summary(retained.len(), &snapshot, summary_path.to_str().unwrap())
        .expect("summary export");

    let csv = std::fs::read_to_string(&csv_path).expect("read csv back");
    assert_eq!(
        csv.lines().count() as u64,
        TARGET_REQUESTS + 1,
        "csv holds a header plus one row per retained result"
    );

    let decoded: Vec<ExperimentResult> =
        serde_json::from_str(&std::fs::read_to_string(&json_path).expect("read json back"))
            .expect("json must deserialize back to results");
    assert_eq!(decoded.len() as u64, TARGET_REQUESTS);

    let summary: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&summary_path).expect("read summary back"))
            .expect("summary must be valid JSON");
    assert_eq!(summary["total_requests"], TARGET_REQUESTS);
    assert_eq!(summary["total_success"], TARGET_REQUESTS);
    assert_eq!(summary["total_fail"], 0);
    assert_eq!(summary["results_retained"], TARGET_REQUESTS);
    assert_eq!(summary["dropped_scheduled"], 0);
    assert_eq!(summary["measurement_valid"], true);
}

// SCENE:   operator runs closed-loop Users mode against a static URL and
//          exports the retained rows to CSV
// SEAM:    LoadEngine (Users mode, retention harness) -> export_csv ->
//          CSV threadName column
// ASSERTS: every retained row's threadName is non-empty; users are real
//          threads of the run and must be named in the report
// MUTANT:  skip the user-id allocation for static requests (today: empty
//          ctx user_id) and copy it into threadName verbatim; every row's
//          threadName is "" and this test goes red (B10c)
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn users_mode_csv_rows_have_a_non_empty_thread_name() {
    let server = serve(Router::new().route("/fast", get(|| async { "ok" }))).await;
    let cfg = Config {
        url: server.url("/fast"),
        mode: Mode::Users,
        num_users: 2,
        think_time_ms: 10,
        steady_dur_secs: 1,
        timeout_secs: 5,
        ..Default::default()
    };
    let harness = Harness::new(cfg).expect("engine");
    harness.run().await;

    let snapshot = harness.snapshot();
    assert!(
        snapshot.requests > 0,
        "control: the users run must have executed requests"
    );
    let results = harness.results();
    assert!(
        !results.is_empty(),
        "control: retained rows must exist for the CSV to mean anything"
    );

    let dir = tempfile::tempdir().expect("temp dir");
    let csv_path = dir.path().join("users.csv");
    export_csv(&results, csv_path.to_str().unwrap()).expect("csv export");
    let csv = std::fs::read_to_string(csv_path).expect("read csv back");
    let mut reader = csv::Reader::from_reader(csv.as_bytes());
    let headers = reader.headers().expect("csv header").clone();
    let thread_idx = headers
        .iter()
        .position(|h| h == "thread_name")
        .expect("csv must carry a thread_name column");
    let rows: Vec<csv::StringRecord> = reader
        .records()
        .collect::<Result<_, _>>()
        .expect("every csv row must parse");
    assert_eq!(rows.len(), results.len());
    for row in &rows {
        assert!(
            !row[thread_idx].trim().is_empty(),
            "every Users-mode row must name its thread: {row:?}"
        );
    }
}
