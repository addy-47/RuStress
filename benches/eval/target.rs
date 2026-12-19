//! Oracle target: a harness-owned axum server on an ephemeral loopback
//! port. It is never a system under test. Counters are server-side ground
//! truth for the grader.
//!
//! Honesty notes:
//! - "Accepted connections" is a proxy: the `ConnectInfo` peer address of
//!   each request, deduplicated. Keep-alive reuses one peer address per
//!   connection, so the distinct-peer count approximates connections. It
//!   is labelled `distinct_peers_proxy` everywhere, never exact.
//! - Bytes sent counts response body bytes only (not headers).
//! - `/infinite`, `/infinite-fast`, and `/chunked` stream after the handler returns, so
//!   their bytes are not counted here; graders do not check them.
//! - Every route drains the request body to EOF before it responds. A
//!   handler that responds without reading the body leaves unread bytes on
//!   the keep-alive connection and poisons the next request on it (the S17
//!   broken-pipe defect).
//! - Duration percentiles come from an HDR histogram (3 significant
//!   figures), so they are exact over every request instead of being
//!   truncated by a 20k FIFO. The arrival ring stays bounded at 20k
//!   entries because it only feeds the observed-rate window; its
//!   evictions are counted.
//! - Timing basis is handler-side: it starts when the handler runs (after
//!   the request body is drained) and stops when the response is built. It
//!   excludes socket write and network time, and is labelled as such in
//!   the report.

use axum::{
    Router,
    extract::{ConnectInfo, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::get,
};
use hdrhistogram::Histogram;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashSet, VecDeque},
    net::{SocketAddr, TcpListener, TcpStream},
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::sync::Mutex;

pub const RING_CAP: usize = 20_000;
pub const PEER_CAP: usize = 100_000;
pub const HEADER_VALUE_CAP: usize = 100_000;
pub const BIG_BODY_BYTES: usize = 8 * 1024 * 1024;
const MAX_SIZED_BYTES: usize = 16 * 1024 * 1024;

struct Inner {
    requests: u64,
    bytes_sent_body: u64,
    statuses: BTreeMap<u16, u64>,
    arrivals_ms: VecDeque<f64>,
    arrival_evictions: u64,
    /// Handler durations in microseconds. HDR keeps a bounded summary of
    /// the full distribution: unlike the old 20k FIFO, late requests do
    /// not evict early ones from the percentile.
    durations_us: Histogram<u64>,
    duration_samples: u64,
    peers: HashSet<SocketAddr>,
    peer_overflow: bool,
    /// Distinct `x-eval-user` header values (templated-header proof).
    header_values: HashSet<String>,
    header_overflow: bool,
    header_requests: u64,
}

impl Default for Inner {
    fn default() -> Self {
        Self {
            requests: 0,
            bytes_sent_body: 0,
            statuses: BTreeMap::new(),
            arrivals_ms: VecDeque::new(),
            arrival_evictions: 0,
            durations_us: Histogram::new(3).expect("HDR histogram init"),
            duration_samples: 0,
            peers: HashSet::new(),
            peer_overflow: false,
            header_values: HashSet::new(),
            header_overflow: false,
            header_requests: 0,
        }
    }
}

fn eval_user_header(headers: &axum::http::HeaderMap) -> Option<String> {
    headers
        .get("x-eval-user")
        .and_then(|v| v.to_str().ok())
        .map(str::to_string)
}

pub struct OracleState {
    inner: Mutex<Inner>,
    started: Instant,
    seq: AtomicU64,
}

impl OracleState {
    fn new() -> Self {
        Self {
            inner: Mutex::new(Inner::default()),
            started: Instant::now(),
            seq: AtomicU64::new(0),
        }
    }

    async fn begin(&self, peer: Option<SocketAddr>, eval_user: Option<String>) {
        let mut inner = self.inner.lock().await;
        inner.requests += 1;
        if let Some(value) = eval_user {
            inner.header_requests += 1;
            if inner.header_values.len() >= HEADER_VALUE_CAP {
                inner.header_overflow = true;
            } else {
                inner.header_values.insert(value);
            }
        }
        let at = self.started.elapsed().as_secs_f64() * 1000.0;
        if inner.arrivals_ms.len() >= RING_CAP {
            inner.arrivals_ms.pop_front();
            inner.arrival_evictions += 1;
        }
        inner.arrivals_ms.push_back(at);
        if let Some(peer) = peer {
            if inner.peers.len() >= PEER_CAP {
                inner.peer_overflow = true;
            } else {
                inner.peers.insert(peer);
            }
        }
    }

    async fn finish(&self, status: u16, body_bytes: u64, started: Instant) {
        let mut inner = self.inner.lock().await;
        inner.bytes_sent_body += body_bytes;
        *inner.statuses.entry(status).or_insert(0) += 1;
        let micros = started.elapsed().as_micros().max(1) as u64;
        // Recording can only fail past the histogram's trackable range
        // (auto-resizing u64 histogram); an ignored record is a sample
        // gap, never a wrong value.
        let _ = inner.durations_us.record(micros);
        inner.duration_samples += 1;
    }

    fn next_rand(&self) -> u64 {
        // Seeded splitmix64 over a per-server sequence: the /bimodal and
        // /error-mix draws are deterministic for a given arrival order.
        let n = self
            .seq
            .fetch_add(1, Ordering::Relaxed)
            .wrapping_add(0x5eed);
        let mut z = n.wrapping_add(0x9e37_79b9_7f4a_7c15);
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    pub async fn snapshot(&self) -> OracleSnapshot {
        let inner = self.inner.lock().await;
        let pct = |p: f64| {
            (inner.duration_samples > 0)
                .then(|| inner.durations_us.value_at_quantile(p / 100.0) as f64 / 1000.0)
        };
        let observed_rate = arrival_rate_from_ring(&inner.arrivals_ms);
        OracleSnapshot {
            requests: inner.requests,
            distinct_peers_proxy: inner.peers.len() as u64,
            peer_overflow: inner.peer_overflow,
            bytes_sent_body: inner.bytes_sent_body,
            statuses: inner
                .statuses
                .iter()
                .map(|(k, v)| (k.to_string(), *v))
                .collect(),
            p50_ms: pct(50.0),
            p95_ms: pct(95.0),
            p99_ms: pct(99.0),
            duration_samples_retained: inner.duration_samples,
            // The HDR histogram keeps distribution information forever;
            // no duration sample is ever evicted.
            duration_evictions: 0,
            arrival_evictions: inner.arrival_evictions,
            observed_arrival_rate: observed_rate,
            templated_header_requests: inner.header_requests,
            templated_header_distinct: inner.header_values.len() as u64,
            templated_header_overflow: inner.header_overflow,
            requested_pin_cpu: None,
            pinned_cpu: None,
            timing_basis: "handler-side (request body drained; excludes socket write/network)"
                .to_string(),
        }
    }
}

/// Compute the observed arrival rate (req/s) from the retained arrival ring.
/// Uses the retained window size minus one (fencepost: N arrivals span N-1
/// inter-arrival intervals) rather than total lifetime requests, preventing
/// inflation once `RING_CAP` starts evicting old timestamps.
pub fn arrival_rate_from_ring(arrivals_ms: &VecDeque<f64>) -> Option<f64> {
    if arrivals_ms.len() < 2 {
        return None;
    }
    let span_ms = match (arrivals_ms.front(), arrivals_ms.back()) {
        (Some(first), Some(last)) => last - first,
        _ => return None,
    };
    if span_ms <= 0.0 {
        return None;
    }
    Some((arrivals_ms.len() - 1) as f64 / (span_ms / 1000.0))
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct OracleSnapshot {
    pub requests: u64,
    /// Proxy for accepted connections (distinct keep-alive peer addrs).
    pub distinct_peers_proxy: u64,
    pub peer_overflow: bool,
    pub bytes_sent_body: u64,
    pub statuses: BTreeMap<String, u64>,
    pub p50_ms: Option<f64>,
    pub p95_ms: Option<f64>,
    pub p99_ms: Option<f64>,
    pub duration_samples_retained: u64,
    pub duration_evictions: u64,
    pub arrival_evictions: u64,
    pub observed_arrival_rate: Option<f64>,
    /// Requests carrying an `x-eval-user` header, and distinct values.
    pub templated_header_requests: u64,
    pub templated_header_distinct: u64,
    pub templated_header_overflow: bool,
    /// CPU the oracle serving thread was requested to pin to, and the
    /// CPU it actually verified pinned to (`None` = unpinned).
    #[serde(default)]
    pub requested_pin_cpu: Option<usize>,
    #[serde(default)]
    pub pinned_cpu: Option<usize>,
    /// What the percentile timing measures ("handler-side ..."), so a
    /// reader never mistakes it for client-observed wire latency.
    #[serde(default)]
    pub timing_basis: String,
}

#[derive(Deserialize)]
struct SizedQuery {
    bytes: Option<usize>,
}

async fn respond(
    state: &Arc<OracleState>,
    _peer: Option<SocketAddr>,
    started: Instant,
    status: StatusCode,
    body: Vec<u8>,
) -> Response {
    let len = body.len() as u64;
    state.finish(status.as_u16(), len, started).await;
    (status, body).into_response()
}

/// Consume the request body to EOF, discarding frames as they arrive.
///
/// A handler that responds without reading the body leaves unread bytes on
/// the keep-alive connection; the next request on that connection then hits
/// a broken pipe (S17 poison). Streaming the frames keeps memory bounded by
/// one frame, whatever the body size.
async fn drain_body(body: axum::body::Body) -> u64 {
    use futures_util::StreamExt;
    let mut stream = body.into_data_stream();
    let mut bytes = 0u64;
    while let Some(Ok(chunk)) = stream.next().await {
        bytes += chunk.len() as u64;
    }
    bytes
}

async fn sleep_respond(
    state: &Arc<OracleState>,
    peer: Option<SocketAddr>,
    eval_user: Option<String>,
    delay: Duration,
    body: Vec<u8>,
) -> Response {
    let started = Instant::now();
    state.begin(peer, eval_user).await;
    tokio::time::sleep(delay).await;
    respond(state, peer, started, StatusCode::OK, body).await
}

fn body64() -> Vec<u8> {
    vec![b'x'; 64]
}

async fn route_noop(
    State(state): State<Arc<OracleState>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: axum::http::HeaderMap,
    body: axum::body::Body,
) -> Response {
    let _ = drain_body(body).await;
    sleep_respond(
        &state,
        Some(peer),
        eval_user_header(&headers),
        Duration::ZERO,
        body64(),
    )
    .await
}

async fn route_flat50(
    State(state): State<Arc<OracleState>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: axum::http::HeaderMap,
    body: axum::body::Body,
) -> Response {
    let _ = drain_body(body).await;
    sleep_respond(
        &state,
        Some(peer),
        eval_user_header(&headers),
        Duration::from_millis(50),
        body64(),
    )
    .await
}

async fn route_bimodal(
    State(state): State<Arc<OracleState>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: axum::http::HeaderMap,
    body: axum::body::Body,
) -> Response {
    let _ = drain_body(body).await;
    let draw = state.next_rand() % 100;
    let delay = if draw < 95 {
        5
    } else if draw < 99 {
        50
    } else {
        500
    };
    sleep_respond(
        &state,
        Some(peer),
        eval_user_header(&headers),
        Duration::from_millis(delay),
        body64(),
    )
    .await
}

async fn route_stall(
    State(state): State<Arc<OracleState>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: axum::http::HeaderMap,
    body: axum::body::Body,
) -> Response {
    let _ = drain_body(body).await;
    // 500 ms pause in the last quarter of every 2 s window, else 5 ms.
    let phase = state.started.elapsed().as_millis() % 2000;
    let delay = if phase >= 1500 { 500 } else { 5 };
    sleep_respond(
        &state,
        Some(peer),
        eval_user_header(&headers),
        Duration::from_millis(delay),
        body64(),
    )
    .await
}

async fn route_sized(
    State(state): State<Arc<OracleState>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: axum::http::HeaderMap,
    Query(query): Query<SizedQuery>,
    body: axum::body::Body,
) -> Response {
    let _ = drain_body(body).await;
    let started = Instant::now();
    state.begin(Some(peer), eval_user_header(&headers)).await;
    let bytes = query.bytes.unwrap_or(64).min(MAX_SIZED_BYTES);
    respond(
        &state,
        Some(peer),
        started,
        StatusCode::OK,
        vec![b'x'; bytes],
    )
    .await
}

async fn route_chunked(
    State(state): State<Arc<OracleState>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: axum::http::HeaderMap,
    body: axum::body::Body,
) -> Response {
    let _ = drain_body(body).await;
    let started = Instant::now();
    state.begin(Some(peer), eval_user_header(&headers)).await;
    state.finish(200, 0, started).await;
    let stream = futures_util::stream::unfold(0usize, |sent| async move {
        if sent >= 8 {
            return None;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
        Some((
            Ok::<_, std::io::Error>(bytes::Bytes::from_static(&[b'x'; 64])),
            sent + 1,
        ))
    });
    (StatusCode::OK, axum::body::Body::from_stream(stream)).into_response()
}

async fn route_infinite(
    State(state): State<Arc<OracleState>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: axum::http::HeaderMap,
    body: axum::body::Body,
) -> Response {
    let _ = drain_body(body).await;
    let started = Instant::now();
    state.begin(Some(peer), eval_user_header(&headers)).await;
    state.finish(200, 0, started).await;
    let stream = futures_util::stream::unfold((), |_| async move {
        tokio::time::sleep(Duration::from_millis(100)).await;
        Some((
            Ok::<_, std::io::Error>(bytes::Bytes::from_static(&[b'x'; 64])),
            (),
        ))
    });
    (StatusCode::OK, axum::body::Body::from_stream(stream)).into_response()
}

static FAST_CHUNK: [u8; 65_536] = [b'x'; 65_536];

async fn route_infinite_fast(
    State(state): State<Arc<OracleState>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: axum::http::HeaderMap,
    body: axum::body::Body,
) -> Response {
    let _ = drain_body(body).await;
    let started = Instant::now();
    state.begin(Some(peer), eval_user_header(&headers)).await;
    state.finish(200, 0, started).await;
    let stream = futures_util::stream::unfold((), |_| async move {
        tokio::task::yield_now().await;
        Some((
            Ok::<_, std::io::Error>(bytes::Bytes::from_static(&FAST_CHUNK)),
            (),
        ))
    });
    (StatusCode::OK, axum::body::Body::from_stream(stream)).into_response()
}

async fn route_error_mix(
    State(state): State<Arc<OracleState>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: axum::http::HeaderMap,
    body: axum::body::Body,
) -> Response {
    let _ = drain_body(body).await;
    let started = Instant::now();
    state.begin(Some(peer), eval_user_header(&headers)).await;
    let draw = state.next_rand() % 100;
    let status = if draw < 60 {
        StatusCode::OK
    } else if draw < 80 {
        StatusCode::INTERNAL_SERVER_ERROR
    } else {
        StatusCode::TOO_MANY_REQUESTS
    };
    respond(&state, Some(peer), started, status, body64()).await
}

async fn route_big(
    State(state): State<Arc<OracleState>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: axum::http::HeaderMap,
    body: axum::body::Body,
) -> Response {
    let _ = drain_body(body).await;
    let started = Instant::now();
    state.begin(Some(peer), eval_user_header(&headers)).await;
    respond(
        &state,
        Some(peer),
        started,
        StatusCode::OK,
        vec![b'x'; BIG_BODY_BYTES],
    )
    .await
}

pub struct OracleServer {
    pub base_url: String,
    addr: SocketAddr,
    state: Arc<OracleState>,
    requested_pin_cpu: Option<usize>,
    pinned_cpu: Option<usize>,
    shutdown_tx: Option<tokio::sync::oneshot::Sender<()>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl OracleServer {
    /// Start the oracle on a dedicated single-threaded runtime whose
    /// thread is pinned to `requested_pin_cpu` when given (distinct
    /// from the generator pin; see `metrics::pin_plan`). A failed or
    /// absent pin leaves the oracle unpinned and is recorded on every
    /// snapshot (`requested_pin_cpu`/`pinned_cpu`), never hidden.
    pub async fn start(requested_pin_cpu: Option<usize>) -> anyhow::Result<Self> {
        let state = Arc::new(OracleState::new());
        let (ready_tx, ready_rx) =
            tokio::sync::oneshot::channel::<Result<(SocketAddr, Option<usize>), String>>();
        let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
        let thread_state = Arc::clone(&state);
        let thread = std::thread::Builder::new()
            .name("eval-oracle".to_string())
            .spawn(move || {
                let pinned =
                    requested_pin_cpu.filter(|cpu| crate::metrics::pin_current_thread(*cpu));
                let runtime = match tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    Ok(rt) => rt,
                    Err(e) => {
                        let _ = ready_tx.send(Err(format!("oracle runtime: {e}")));
                        return;
                    }
                };
                runtime.block_on(async move {
                    let app = Router::new()
                        .route("/noop", get(route_noop).post(route_noop))
                        .route("/flat50", get(route_flat50).post(route_flat50))
                        .route("/bimodal", get(route_bimodal).post(route_bimodal))
                        .route("/stall", get(route_stall).post(route_stall))
                        .route("/sized", get(route_sized).post(route_sized))
                        .route("/chunked", get(route_chunked).post(route_chunked))
                        .route("/infinite", get(route_infinite).post(route_infinite))
                        .route(
                            "/infinite-fast",
                            get(route_infinite_fast).post(route_infinite_fast),
                        )
                        .route("/error-mix", get(route_error_mix).post(route_error_mix))
                        .route("/big", get(route_big).post(route_big))
                        .with_state(Arc::clone(&thread_state));
                    let listener = match tokio::net::TcpListener::bind(("127.0.0.1", 0u16)).await {
                        Ok(l) => l,
                        Err(e) => {
                            let _ = ready_tx.send(Err(format!("oracle bind: {e}")));
                            return;
                        }
                    };
                    let addr = match listener.local_addr() {
                        Ok(a) => a,
                        Err(e) => {
                            let _ = ready_tx.send(Err(format!("oracle addr: {e}")));
                            return;
                        }
                    };
                    let serve = tokio::spawn(async move {
                        let svc = app.into_make_service_with_connect_info::<SocketAddr>();
                        if let Err(e) = axum::serve(listener, svc).await {
                            eprintln!("oracle server error: {e}");
                        }
                    });
                    let _ = ready_tx.send(Ok((addr, pinned)));
                    let _ = shutdown_rx.await;
                    serve.abort();
                });
            })
            .map_err(|e| anyhow::anyhow!("oracle thread spawn: {e}"))?;
        let (addr, pinned_cpu) = ready_rx
            .await
            .map_err(|_| anyhow::anyhow!("oracle thread ended before ready"))?
            .map_err(anyhow::Error::msg)?;
        Ok(Self {
            base_url: format!("http://{addr}"),
            addr,
            state,
            requested_pin_cpu,
            pinned_cpu,
            shutdown_tx: Some(shutdown_tx),
            thread: Some(thread),
        })
    }

    /// Loopback address the plain-HTTP oracle listens on.
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    pub async fn snapshot(&self) -> OracleSnapshot {
        let mut snap = self.state.snapshot().await;
        snap.requested_pin_cpu = self.requested_pin_cpu;
        snap.pinned_cpu = self.pinned_cpu;
        snap
    }

    pub fn shutdown(mut self) {
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(());
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Dev TLS terminator for the HTTPS scenario (S18).
///
/// The oracle stays plain HTTP. `socat` terminates TLS using a dev
/// certificate generated by the `openssl` CLI, and the harness hands the CA
/// to rustress via `--cacert`. No TLS crate is added and the release binary
/// gains nothing: both are host dev tools. When either tool is missing the
/// caller records S18 as skipped-unverified with the named reason, never a
/// silent pass.
pub struct TlsFront {
    pub base_url: String,
    pub ca_cert: PathBuf,
    child: Child,
    /// Dev CA/leaf material owned by this front. Dropping the front
    /// deletes the directory; nothing is left in /tmp.
    _cert_dir: tempfile::TempDir,
}

struct DevCa {
    ca_cert: PathBuf,
    server_cert: PathBuf,
    server_key: PathBuf,
}

impl TlsFront {
    pub fn start(upstream: SocketAddr) -> Result<Self, String> {
        if crate::metrics::which("socat").is_none() {
            return Err("socat not installed (needed to terminate TLS)".to_string());
        }
        if crate::metrics::which("openssl").is_none() {
            return Err("openssl CLI not installed (needed to generate a dev cert)".to_string());
        }
        let cert_dir = tempfile::Builder::new()
            .prefix("rustress-eval-tls-")
            .tempdir()
            .map_err(|e| format!("dev-cert tempdir: {e}"))?;
        let ca = dev_ca(cert_dir.path())
            .ok_or_else(|| "openssl dev-cert generation failed".to_string())?;
        // Reserve an ephemeral port, then hand it to socat.
        let probe = TcpListener::bind(("127.0.0.1", 0))
            .map_err(|e| format!("tls front bind probe: {e}"))?;
        let port = probe
            .local_addr()
            .map_err(|e| format!("tls front addr: {e}"))?
            .port();
        drop(probe);
        let listen = format!(
            "OPENSSL-LISTEN:{port},bind=127.0.0.1,reuseaddr,fork,cert={},key={},verify=0",
            ca.server_cert.display(),
            ca.server_key.display()
        );
        let child = Command::new("socat")
            .arg(&listen)
            .arg(format!("TCP:127.0.0.1:{}", upstream.port()))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            // Own process group: socat forks one child per connection,
            // and those children inherit the group, so Drop can kill them
            // all instead of leaving keep-alive holders behind.
            .process_group(0)
            .spawn()
            .map_err(|e| format!("spawn socat: {e}"))?;
        // Wait until socat accepts TCP (a bare connect is enough; the TLS
        // handshake it aborts is discarded).
        let mut up = false;
        for _ in 0..100 {
            if TcpStream::connect(("127.0.0.1", port)).is_ok() {
                up = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        if !up {
            let mut child = child;
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("socat did not start listening on 127.0.0.1:{port}"));
        }
        Ok(Self {
            base_url: format!("https://127.0.0.1:{port}"),
            ca_cert: ca.ca_cert.clone(),
            child,
            _cert_dir: cert_dir,
        })
    }
}

impl Drop for TlsFront {
    fn drop(&mut self) {
        // Kill the whole process group: the socat leader plus every
        // forked connection handler (which may still hold a keep-alive
        // socket). Reap the leader afterwards.
        //
        // The syscall is used directly: the shell `kill` command parses
        // "-<pgid>" as an option, leaves the group alive, and Drop then
        // blocks forever in wait() (observed). Negative pid = process
        // group.
        if !matches!(self.child.try_wait(), Ok(Some(_))) {
            let pgid = self.child.id() as i32;
            // SAFETY: plain syscall; a negative pid targets that group.
            let rc = unsafe { kill(-pgid, 9) }; // SIGKILL
            if rc != 0 {
                let _ = self.child.kill();
            }
        }
        let _ = self.child.wait();
    }
}

unsafe extern "C" {
    fn kill(pid: i32, sig: i32) -> i32;
}

/// Generate a dev CA and a 127.0.0.1 server cert inside `dir`. Returns None
/// when openssl fails. The caller owns `dir` (a TempDir), so the material is
/// deleted when the TLS front drops.
fn dev_ca(dir: &Path) -> Option<DevCa> {
    let ca_key = dir.join("ca.key");
    let ca_cert = dir.join("ca.pem");
    let server_key = dir.join("server.key");
    let server_csr = dir.join("server.csr");
    let server_cert = dir.join("server.pem");
    let ext = dir.join("server.ext");
    std::fs::write(&ext, "subjectAltName=IP:127.0.0.1\n").ok()?;
    let openssl = |args: &[&str]| -> bool {
        Command::new("openssl")
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    };
    if !openssl(&[
        "req",
        "-x509",
        "-newkey",
        "rsa:2048",
        "-sha256",
        "-days",
        "2",
        "-nodes",
        "-keyout",
        ca_key.to_str()?,
        "-out",
        ca_cert.to_str()?,
        "-subj",
        "/CN=rustress-eval-dev-ca",
    ]) {
        return None;
    }
    if !openssl(&[
        "req",
        "-newkey",
        "rsa:2048",
        "-nodes",
        "-keyout",
        server_key.to_str()?,
        "-out",
        server_csr.to_str()?,
        "-subj",
        "/CN=127.0.0.1",
    ]) {
        return None;
    }
    if !openssl(&[
        "x509",
        "-req",
        "-in",
        server_csr.to_str()?,
        "-CA",
        ca_cert.to_str()?,
        "-CAkey",
        ca_key.to_str()?,
        "-CAcreateserial",
        "-days",
        "2",
        "-sha256",
        "-extfile",
        ext.to_str()?,
        "-out",
        server_cert.to_str()?,
    ]) {
        return None;
    }
    Some(DevCa {
        ca_cert,
        server_cert,
        server_key,
    })
}
