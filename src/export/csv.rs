use std::fmt::Write as _;
use std::fs::File;
use std::io::BufWriter;

use crate::core::error::ExportError;
use crate::core::result::ExperimentResult;

/// CSV v2 column order.
///
/// `_ms` suffixes are milliseconds for both service time and end-to-end
/// latency; `origin` is the request label. Every column carries a value from
/// the result row; columns with no per-result source (URL, sent bytes, thread
/// counts, idle/connect times, data type) are absent rather than
/// constant-filled.
const CSV_HEADER: [&str; 10] = [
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

/// Format a duration as milliseconds with microsecond precision.
fn write_ms(buf: &mut String, duration: std::time::Duration) -> std::fmt::Result {
    write!(buf, "{:.3}", duration.as_micros() as f64 / 1000.0)
}

/// Write results to a CSV file, one row per result, reusing formatting buffers
/// so exporting 50k rows avoids redundant per-row String allocations.
pub fn export_csv(results: &[ExperimentResult], path: &str) -> Result<(), ExportError> {
    let file = File::create(path).map_err(|source| ExportError::Io {
        path: path.to_string(),
        source,
    })?;
    let mut wtr = csv::Writer::from_writer(BufWriter::new(file));
    wtr.write_record(CSV_HEADER)
        .map_err(|e| ExportError::Csv(e.to_string()))?;

    let mut ts_buf = String::with_capacity(24);
    let mut service_buf = String::with_capacity(16);
    let mut status_buf = String::with_capacity(8);
    let mut bytes_buf = String::with_capacity(16);
    let mut latency_buf = String::with_capacity(16);

    for r in results {
        ts_buf.clear();
        service_buf.clear();
        status_buf.clear();
        bytes_buf.clear();
        latency_buf.clear();

        write!(&mut ts_buf, "{}", r.timestamp.timestamp_millis())
            .map_err(|e| ExportError::Csv(e.to_string()))?;
        write_ms(&mut service_buf, r.service_time).map_err(|e| ExportError::Csv(e.to_string()))?;
        write!(&mut status_buf, "{}", r.status).map_err(|e| ExportError::Csv(e.to_string()))?;
        write!(&mut bytes_buf, "{}", r.bytes.max(0))
            .map_err(|e| ExportError::Csv(e.to_string()))?;
        write_ms(&mut latency_buf, r.latency).map_err(|e| ExportError::Csv(e.to_string()))?;

        let response_message = reqwest::StatusCode::from_u16(r.status)
            .ok()
            .and_then(|code| code.canonical_reason())
            .unwrap_or("");
        let failure_message = r.error.as_deref().unwrap_or("");
        let success_str = if r.success { "true" } else { "false" };

        wtr.write_record([
            ts_buf.as_str(),
            service_buf.as_str(),
            r.query.as_ref(),
            status_buf.as_str(),
            response_message,
            r.user_id.as_ref(),
            success_str,
            failure_message,
            bytes_buf.as_str(),
            latency_buf.as_str(),
        ])
        .map_err(|e| ExportError::Csv(e.to_string()))?;
    }

    wtr.flush().map_err(|e| ExportError::Csv(e.to_string()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::result::ExperimentResult;
    use chrono::Utc;
    use std::time::Duration;

    fn sample(status: u16, success: bool) -> ExperimentResult {
        ExperimentResult {
            timestamp: Utc::now(),
            latency: Duration::from_millis(11),
            service_time: Duration::from_millis(10),
            queue_wait: Duration::from_millis(1),
            status,
            success,
            bytes: 128,
            user_id: "user-1".into(),
            query: "custom".into(),
            error: None,
            response_body: None,
        }
    }

    #[test]
    fn export_csv_writes_header() {
        let dir = std::env::temp_dir().join("rustress-export-csv-header");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("out.csv");

        export_csv(&[], path.to_str().unwrap()).unwrap();

        let contents = std::fs::read_to_string(&path).unwrap();
        let header = contents.lines().next().unwrap();
        assert_eq!(header, CSV_HEADER.join(","));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn export_csv_writes_one_row_per_result() {
        let dir = std::env::temp_dir().join("rustress-export-csv-rows");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("out.csv");

        let results = vec![sample(200, true), sample(500, false)];
        export_csv(&results, path.to_str().unwrap()).unwrap();

        let contents = std::fs::read_to_string(&path).unwrap();
        let lines: Vec<&str> = contents.lines().collect();
        assert_eq!(lines.len(), 3, "expected header + 2 rows");
        assert!(lines[1].contains("200"));
        assert!(lines[2].contains("500"));
        assert!(lines[1].contains("10.000"), "service time is milliseconds");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn export_csv_separates_response_reason_and_failure_message() {
        let dir = std::env::temp_dir().join("rustress-export-csv-messages");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("messages.csv");

        let mut ok = sample(200, true);
        ok.error = None;
        let mut mid_body_fail = sample(500, false);
        mid_body_fail.error = Some("body stream reset".into());
        let mut transport_fail = sample(0, false);
        transport_fail.error = Some("connection refused".into());

        export_csv(&[ok, mid_body_fail, transport_fail], path.to_str().unwrap()).unwrap();

        let mut rdr = csv::Reader::from_path(&path).unwrap();
        let rows: Vec<csv::StringRecord> = rdr.records().map(Result::unwrap).collect();
        assert_eq!(rows.len(), 3);
        assert_eq!(&rows[0][4], "OK");
        assert_eq!(&rows[0][7], "");
        assert_eq!(&rows[1][4], "Internal Server Error");
        assert_eq!(&rows[1][7], "body stream reset");
        assert_eq!(&rows[2][4], "");
        assert_eq!(&rows[2][7], "connection refused");
        std::fs::remove_dir_all(&dir).ok();
    }
}
