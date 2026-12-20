use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::time::Duration;

/// Result of a single request execution.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExperimentResult {
    /// Time this request completed, in UTC.
    pub timestamp: DateTime<Utc>,

    /// Total latency from scheduled time to response completion.
    #[serde(with = "duration_serde")]
    pub latency: Duration,

    /// Service time from actual request start to response.
    #[serde(with = "duration_serde")]
    pub service_time: Duration,

    /// Queue wait time (scheduled vs actual start).
    #[serde(with = "duration_serde")]
    pub queue_wait: Duration,

    /// HTTP status code (or script exit code).
    pub status: u16,

    /// Whether the request was successful.
    pub success: bool,

    /// Response body size in bytes.
    pub bytes: i64,

    /// Virtual user ID. `Cow` keeps the common literal labels allocation-free.
    pub user_id: Cow<'static, str>,

    /// Origin label of this request (CSV `origin` column).
    ///
    /// Serialized as `origin` in schema v2. The Rust field keeps its old
    /// name so the in-tree test suite and embedders compile; `query` is
    /// accepted on deserialization as the legacy alias.
    #[serde(rename = "origin", alias = "query", default = "default_query")]
    pub query: Cow<'static, str>,

    /// Error message (if any).
    pub error: Option<String>,

    /// Response body (captured for errors and HTTP >= 400).
    pub response_body: Option<String>,
}

fn default_query() -> Cow<'static, str> {
    Cow::Borrowed("custom")
}

/// Serde serialization for Duration as microseconds (u64).
mod duration_serde {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    use std::time::Duration;

    pub fn serialize<S>(dur: &Duration, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let micros = u64::try_from(dur.as_micros()).unwrap_or(u64::MAX);
        micros.serialize(serializer)
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<Duration, D::Error>
    where
        D: Deserializer<'de>,
    {
        let micros = u64::deserialize(deserializer)?;
        Ok(Duration::from_micros(micros))
    }
}
