//! ============================================================================
//! report_test — reports round-trip through real files
//! ============================================================================
//! Category     : Integration Test
//! Component    : `export::{export_csv, export_json, export_summary}` fed by a
//!                real engine run
//! Prerequisites: none (real `tempfile` directory on disk)
//! Execution    : cargo test --test report_test
//! Metrics      : CSV row count, CSV column values, JSON record count,
//!                summary JSON keys and their values
//! ============================================================================
//!
//! The exports used to be derived from the 50k retention ring rather than from
//! the authoritative counters, so any run longer than the ring emitted a second,
//! different set of numbers with nothing marking the file as partial. These
//! tests read real files back and check they agree with the live counters.

mod common;

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

use rustress::core::snapshot::StatsSnapshot;
use rustress::export::{export_csv, export_json, export_summary};
use tokio::process::Command;

use common::{Harness, cfg_for, dummy_server};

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
        "timeStamp",
        "elapsed",
        "label",
        "responseCode",
        "responseMessage",
        "threadName",
        "success",
        "failureMessage",
        "bytes",
        "Latency",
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
        assert_eq!(row[1], result.service_time.as_micros().to_string());
        assert_eq!(row[2], result.query);
        assert_eq!(row[3], result.status.to_string());
        assert_eq!(row[4], result.error.clone().unwrap_or_default());
        assert_eq!(row[5], result.user_id);
        assert_eq!(row[6], result.success.to_string());
        assert_eq!(row[7], result.error.clone().unwrap_or_default());
        assert_eq!(row[8], result.bytes.max(0).to_string());
        assert_eq!(row[9], result.latency.as_micros().to_string());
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

/// A run longer than the ring must export the counters, not the ring.
///
/// The failure this guards: percentiles recomputed from the retained window
/// would disagree with the run and nothing in the file would say which was
/// right. Here the executed count is deliberately far above the retained count.
#[test]
fn an_over_capacity_run_reports_counters_not_the_retained_window() {
    let executed = 3_000_000u64;
    let evicted = executed - 50_000;

    let mut snapshot = StatsSnapshot {
        requests: executed,
        success: executed,
        fail: 0,
        p50_service_ms: 12.5,
        p90_service_ms: 30.0,
        p95_service_ms: 44.0,
        p99_service_ms: 120.0,
        max_service_ms: 900.0,
        ..Default::default()
    };
    snapshot.dropped_results = evicted;

    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("big_summary.json");
    export_summary(50_000, &snapshot, path.to_str().unwrap()).expect("summary export");

    let summary: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).expect("read summary back"))
            .expect("summary must be valid JSON");
    assert_eq!(summary["total_requests"], executed);
    assert_eq!(summary["results_retained"], 50_000);
    assert_eq!(summary["results_evicted_from_ring"], evicted);
    assert_eq!(summary["p50_us"], 12_500);
    assert_eq!(summary["p99_us"], 120_000);
    assert_eq!(summary["max_us"], 900_000);
    assert_eq!(summary["measurement_valid"], true);
}

/// Spawn the real binary (the `cli_output_test.rs` harness pattern).
fn binary() -> Command {
    Command::new(env!("CARGO_BIN_EXE_rustress"))
}

/// Bound every subprocess: a hung target must fail the test, not the suite.
async fn binary_output(cmd: &mut Command) -> std::process::Output {
    tokio::time::timeout(Duration::from_secs(30), cmd.output())
        .await
        .expect("the CLI must finish within 30s")
        .expect("spawn the CLI")
}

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

/// The one exported file in `dir` whose name ends with `suffix`.
fn exported_file(dir: &Path, suffix: &str) -> PathBuf {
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
        "exactly one exported file must end with {suffix}: {found:?}"
    );
    found.pop().expect("count asserted above")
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
