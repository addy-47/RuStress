//! Per-trial process observation for the spawned load generator.
//!
//! Peak RSS is the kernel `VmHWM` (exact peak resident set) sampled from
//! `/proc/<pid>/status` every ~50 ms while the child runs; the last sample
//! before exit is retained. Because sampling is periodic, a very short
//! trial can miss a transient peak — `VmHWM` itself is a kernel high-water
//! mark, so every sample reads the true peak up to that instant.
//! CPU seconds are utime+stime clock ticks from `/proc/<pid>/stat`
//! (USER_HZ = 100 on Linux x86_64; recorded as an assumption in notes).
//! Open FDs are counted from `/proc/<pid>/fd` each sample.

use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

pub const USER_HZ: f64 = 100.0;
const POLL_INTERVAL: Duration = Duration::from_millis(50);
const OUTPUT_CAP_BYTES: usize = 2 * 1024 * 1024;

#[derive(Debug, Default, Clone)]
pub struct MonitoredRun {
    pub exit_code: Option<i32>,
    pub wall_secs: f64,
    pub peak_rss_kb: Option<u64>,
    pub last_rss_kb: Option<u64>,
    /// Best available CPU seconds: the exact post-exit `wait4` rusage when
    /// the child was reaped by this loop, else the last /proc sample.
    pub cpu_seconds: Option<f64>,
    /// CPU from the final `wait4` rusage only (microsecond resolution,
    /// includes the exit tail between the last 50 ms sample and exit).
    pub cpu_seconds_rusage: Option<f64>,
    pub max_fds: Option<u64>,
    pub stdout: String,
    pub stderr: String,
    pub output_truncated: bool,
    pub timed_out: bool,
    pub signalled: bool,
    pub pinned: bool,
    pub spawn_error: Option<String>,
}

struct Pump {
    handle: Option<std::thread::JoinHandle<(Vec<u8>, bool)>>,
}

fn spawn_pump(mut pipe: impl Read + Send + 'static) -> Pump {
    let handle = std::thread::spawn(move || {
        let mut buf: Vec<u8> = Vec::new();
        let mut chunk = [0u8; 8192];
        let mut truncated = false;
        loop {
            match pipe.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if buf.len() + n <= OUTPUT_CAP_BYTES {
                        buf.extend_from_slice(&chunk[..n]);
                    } else {
                        truncated = true;
                    }
                }
            }
        }
        (buf, truncated)
    });
    Pump {
        handle: Some(handle),
    }
}

pub fn taskset_available() -> bool {
    which("taskset").is_some()
}

/// CPU pin plan: `(generator, oracle)`.
///
/// Generator goes to the last CPU (via `taskset`, so only when taskset
/// exists); the oracle serving thread goes to the second-to-last CPU
/// (via `sched_setaffinity`, independent of taskset), so the two sets
/// are distinct whenever both exist. Hosts with fewer than 2 CPUs get
/// no oracle pin (sharing the single CPU is unavoidable); 0 CPUs
/// (unknown parallelism) pins nothing.
pub fn pin_plan(cpu_count: usize, taskset: bool) -> (Option<usize>, Option<usize>) {
    let generator = if taskset && cpu_count >= 1 {
        Some(cpu_count - 1)
    } else {
        None
    };
    let oracle = if cpu_count >= 2 {
        Some(cpu_count - 2)
    } else {
        None
    };
    (generator, oracle)
}

/// CPU for the harness main thread, kept distinct from the oracle pin so the
/// orchestration/monitoring thread never steals the oracle's core.
///
/// Prefers CPU 0; on a 2-CPU host the oracle owns 0, so the harness takes 1
/// (shared with the generator, the only alternative). 0 CPUs = unknown.
pub fn harness_pin(cpu_count: usize, oracle: Option<usize>) -> Option<usize> {
    if cpu_count == 0 {
        return None;
    }
    match oracle {
        Some(0) if cpu_count >= 2 => Some(1),
        Some(_) => Some(0),
        None => Some(0),
    }
}

/// glibc `cpu_set_t`: 1024 bits.
#[repr(C)]
struct CpuSet {
    bits: [u64; 16],
}

unsafe extern "C" {
    fn sched_setaffinity(pid: i32, size: usize, set: *const CpuSet) -> i32;
    fn sched_getaffinity(pid: i32, size: usize, set: *mut CpuSet) -> i32;
}

/// Pin the calling thread to `cpu` and verify. Returns true only when
/// the kernel reports the thread on exactly that CPU afterwards.
pub fn pin_current_thread(cpu: usize) -> bool {
    if cpu >= 1024 {
        return false;
    }
    let mut set = CpuSet { bits: [0; 16] };
    set.bits[cpu / 64] = 1u64 << (cpu % 64);
    // SAFETY: pid 0 is the calling thread; `set` outlives the call.
    let rc = unsafe { sched_setaffinity(0, std::mem::size_of::<CpuSet>(), &set) };
    if rc != 0 {
        return false;
    }
    let mut got = CpuSet { bits: [0; 16] };
    // SAFETY: pid 0 is the calling thread; `got` is writable storage.
    let rc =
        unsafe { sched_getaffinity(0, std::mem::size_of::<CpuSet>(), &mut got as *mut CpuSet) };
    rc == 0 && got.bits[cpu / 64] & (1u64 << (cpu % 64)) != 0
}

/// Which-like lookup over PATH plus the usual tool install dirs.
pub fn which(name: &str) -> Option<PathBuf> {
    if name.contains('/') {
        let p = PathBuf::from(name);
        return p.is_file().then_some(p);
    }
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();
    if let Some(home) = std::env::var_os("HOME") {
        let home = PathBuf::from(home);
        dirs.push(home.join(".cargo/bin"));
        dirs.push(home.join("go/bin"));
    }
    dirs.push(PathBuf::from("/usr/local/bin"));
    dirs.push(PathBuf::from("/usr/bin"));
    dirs.into_iter().map(|d| d.join(name)).find(|p| p.is_file())
}

/// Run a command, sample /proc while it runs, bound it by `timeout`.
/// `pin_cpu` prefixes `taskset -c <cpu>` when taskset exists.
/// `signal_after` sends SIGINT to the child once, after that delay.
pub fn run_monitored(
    program: &str,
    args: &[String],
    timeout: Duration,
    pin_cpu: Option<usize>,
    signal_after: Option<Duration>,
) -> MonitoredRun {
    let mut run = MonitoredRun::default();
    let pinned = pin_cpu.is_some() && taskset_available();
    run.pinned = pinned;

    let mut cmd = if pinned {
        let mut c = Command::new("taskset");
        c.arg("-c")
            .arg(pin_cpu.unwrap_or(0).to_string())
            .arg(program);
        c.args(args);
        c
    } else {
        let mut c = Command::new(program);
        c.args(args);
        c
    };
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let mut child: Child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            run.spawn_error = Some(format!("spawn {program}: {e}"));
            return run;
        }
    };
    let pid = child.id();
    // When taskset wraps the child, /proc sampled is the taskset pid;
    // taskset execs the target, so the pid stays the target's.
    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();
    let mut out_pump = stdout_pipe.map(spawn_pump);
    let mut err_pump = stderr_pipe.map(spawn_pump);

    let start = Instant::now();
    let mut signal_sent = false;
    let mut exit: Option<(Option<i32>, f64)> = None;
    loop {
        sample(pid, &mut run);
        match wait4_once(pid, true) {
            Wait4::Running => {}
            Wait4::Exited(code, cpu) => {
                exit = Some((code, cpu));
                break;
            }
            Wait4::Lost => {
                // Something else reaped the child; fall back to std.
                if let Ok(Some(s)) = child.try_wait() {
                    run.exit_code = s.code();
                }
                break;
            }
        }
        let elapsed = start.elapsed();
        if let Some(after) = signal_after
            && !signal_sent
            && elapsed >= after
        {
            send_signal(pid, "INT");
            signal_sent = true;
            run.signalled = true;
        }
        if elapsed >= timeout {
            run.timed_out = true;
            if let Err(e) = child.kill() {
                eprintln!("kill timed-out child {}: {e}", child.id());
            }
            if let Wait4::Exited(code, cpu) = wait4_once(pid, false) {
                exit = Some((code, cpu));
            }
            break;
        }
        std::thread::sleep(POLL_INTERVAL);
    }
    run.wall_secs = start.elapsed().as_secs_f64();
    if let Some((code, cpu)) = exit {
        run.exit_code = code;
        run.cpu_seconds_rusage = Some(cpu);
        // rusage is exact and covers the whole life; it supersedes the
        // 10 ms-tick /proc samples.
        run.cpu_seconds = Some(cpu);
    }
    if let Some(p) = out_pump.take().and_then(|p| p.handle)
        && let Ok((bytes, truncated)) = p.join()
    {
        run.stdout = String::from_utf8_lossy(&bytes).into_owned();
        run.output_truncated |= truncated;
    }
    if let Some(p) = err_pump.take().and_then(|p| p.handle)
        && let Ok((bytes, truncated)) = p.join()
    {
        run.stderr = String::from_utf8_lossy(&bytes).into_owned();
        run.output_truncated |= truncated;
    }
    run
}

/// Final post-exit accounting: this loop reaps the child with `wait4`
/// instead of `Child::wait`, so the kernel's exact rusage is available
/// (microsecond CPU, including the exit tail after the last /proc sample).
/// std's `Child` would consume that data, so once the handle is reaped the
/// rusage cannot be recovered — this is the "not reaped yet" path.
enum Wait4 {
    Running,
    Exited(Option<i32>, f64),
    /// The child is gone but not reapable by us (already reaped elsewhere).
    Lost,
}

fn wait4_once(pid: u32, nohang: bool) -> Wait4 {
    let mut status: i32 = 0;
    let mut usage = Rusage::default();
    let options = if nohang { 1 } else { 0 }; // WNOHANG
    // SAFETY: pid is a live direct child of this process; both out
    // pointers are valid writable storage for the duration of the call.
    let rc = unsafe { wait4(pid as i32, &mut status, options, &mut usage) };
    if rc == pid as i32 {
        use std::os::unix::process::ExitStatusExt;
        let code = std::process::ExitStatus::from_raw(status).code();
        let cpu = usage.utime_secs() + usage.stime_secs();
        Wait4::Exited(code, cpu)
    } else if rc == 0 {
        Wait4::Running
    } else if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
        // A signal interrupted the wait; the child is not lost. Retry.
        wait4_once(pid, nohang)
    } else {
        Wait4::Lost
    }
}

/// `struct rusage` for 64-bit Linux: two `timeval`s then 14 longs. The
/// eval harness is Linux-only (it already reads /proc and assumes USER_HZ).
#[repr(C)]
#[derive(Default)]
struct Timeval {
    tv_sec: i64,
    tv_usec: i64,
}

#[repr(C)]
#[derive(Default)]
struct Rusage {
    ru_utime: Timeval,
    ru_stime: Timeval,
    ru_maxrss: i64,
    ru_ixrss: i64,
    ru_idrss: i64,
    ru_isrss: i64,
    ru_minflt: i64,
    ru_majflt: i64,
    ru_nswap: i64,
    ru_inblock: i64,
    ru_oublock: i64,
    ru_msgsnd: i64,
    ru_msgrcv: i64,
    ru_nsignals: i64,
    ru_nvcsw: i64,
    ru_nivcsw: i64,
}

impl Rusage {
    fn utime_secs(&self) -> f64 {
        self.ru_utime.tv_sec as f64 + self.ru_utime.tv_usec as f64 / 1_000_000.0
    }
    fn stime_secs(&self) -> f64 {
        self.ru_stime.tv_sec as f64 + self.ru_stime.tv_usec as f64 / 1_000_000.0
    }
}

unsafe extern "C" {
    fn wait4(pid: i32, status: *mut i32, options: i32, rusage: *mut Rusage) -> i32;
}

fn send_signal(pid: u32, sig: &str) {
    let sent = Command::new("kill")
        .arg(format!("-{sig}"))
        .arg(pid.to_string())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    if let Err(e) = sent {
        eprintln!("kill -{sig} {pid}: {e}");
    }
}

fn sample(pid: u32, run: &mut MonitoredRun) {
    let base = Path::new("/proc").join(pid.to_string());
    if let Ok(status) = std::fs::read_to_string(base.join("status")) {
        for line in status.lines() {
            if let Some(v) = line.strip_prefix("VmRSS:")
                && let Some(kb) = parse_kb(v)
            {
                run.last_rss_kb = Some(kb);
            } else if let Some(v) = line.strip_prefix("VmHWM:")
                && let Some(kb) = parse_kb(v)
            {
                run.peak_rss_kb = Some(match run.peak_rss_kb {
                    Some(prev) => prev.max(kb),
                    None => kb,
                });
            }
        }
    }
    if let Ok(entries) = std::fs::read_dir(base.join("fd")) {
        let n = entries.count() as u64;
        run.max_fds = Some(match run.max_fds {
            Some(prev) => prev.max(n),
            None => n,
        });
    }
    if let Ok(stat) = std::fs::read_to_string(base.join("stat")) {
        // Fields after the parenthesised comm: field3 is token 0 here,
        // so utime (14) is token 11 and stime (15) is token 12.
        if let Some(close) = stat.rfind(')') {
            let rest: Vec<&str> = stat[close + 1..].split_whitespace().collect();
            if rest.len() > 12 {
                let ticks: u64 = rest[11].parse().unwrap_or(0) + rest[12].parse().unwrap_or(0);
                run.cpu_seconds = Some(ticks as f64 / USER_HZ);
            }
        }
    }
}

fn parse_kb(v: &str) -> Option<u64> {
    v.split_whitespace().next().and_then(|t| t.parse().ok())
}

/// PTY signal probe: drive the REAL TUI form under script(1).
///
/// Product seam (src/main.rs): the TUI runs only with no `--url`
/// (bare binary, form prefilled by rate/duration/out flags); any
/// `--url` routes headless, where raw mode is never taken and a
/// restore probe would be vacuous. So this probe spawns the binary
/// with prefill flags only, waits for the first frame, types the URL
/// into the PTY, sends Ctrl+R to start the run, waits for RUNNING,
/// then SIGINTs the child pid (recorded by the wrapper shell before
/// `wait`, which keeps the pid stable). The caller checks the exit
/// marker and that `stty -a` on the same PTY shows canonical+echo
/// restored (tokens `icanon`/`echo`, not `-icanon`/`-echo`).
///
/// CPU/rusage is not reported on this path: std reaps the `script`
/// supervisor here, so the exact post-exit accounting above does not
/// apply. The PTY probe grades terminal restoration, not CPU.
pub fn pty_signal_run(
    program: &str,
    prefill_args: &[String],
    url: &str,
    pidfile: &Path,
    signal_after: Duration,
    timeout: Duration,
) -> MonitoredRun {
    let mut run = MonitoredRun::default();
    // Foreground via a nested `sh -c` that records its own pid then
    // execs the binary: the pidfile holds the BINARY pid (for SIGINT),
    // stdin stays the PTY (a backgrounded job would get /dev/null
    // stdin from a non-interactive shell and fail the TTY check), and
    // the outer shell still runs the exit marker + stty probe after.
    let inner_script = format!(
        "echo $$ > {}; exec \"$@\"",
        shell_quote(&pidfile.display().to_string())
    );
    let inner = format!(
        "stty rows 40 cols 120; sh -c {script} sh {cmd}; ec=$?; \
         echo RUSTRESS_EXIT=$ec; stty -a",
        script = shell_quote(&inner_script),
        cmd = shell_line(program, prefill_args),
    );
    let mut child = match Command::new("script")
        .args(["-qec", &inner, "/dev/null"])
        .env("TERM", "xterm-256color")
        .env_remove("NO_COLOR")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    {
        Ok(c) => c,
        Err(e) => {
            run.spawn_error = Some(format!("spawn script: {e}"));
            return run;
        }
    };
    let mut stdin = child.stdin.take();
    // Live screen buffer: the probe waits on observable terminal
    // content ("RUSTRESS" first frame, then "RUNNING"), never on sleeps.
    let screen: Arc<Mutex<Vec<u8>>> = Arc::new(Mutex::new(Vec::new()));
    let reader = {
        let screen = Arc::clone(&screen);
        child.stdout.take().map(move |mut pipe| {
            std::thread::spawn(move || {
                let mut chunk = [0u8; 8192];
                loop {
                    match pipe.read(&mut chunk) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            if let Ok(mut buf) = screen.lock() {
                                let room = OUTPUT_CAP_BYTES.saturating_sub(buf.len());
                                buf.extend_from_slice(&chunk[..n.min(room)]);
                            }
                        }
                    }
                }
            })
        })
    };
    let mut err_pump = child.stderr.take().map(spawn_pump);
    let start = Instant::now();
    let mut typed = false;
    let mut running_seen = false;
    let mut sent = false;
    let mut exit_status = None;
    let form_cap = Duration::from_secs(10).min(timeout / 3);
    loop {
        let screen_text = {
            let buf = screen.lock().map(|b| b.clone()).unwrap_or_default();
            strip_csi(&String::from_utf8_lossy(&buf))
        };
        if !typed && (screen_flat_contains(&screen_text, "RUSTRESS") || start.elapsed() >= form_cap)
        {
            if let Some(w) = stdin.as_mut() {
                let _ = w.write_all(url.as_bytes());
                let _ = w.write_all(&[0x12]); // Ctrl+R starts the run
                let _ = w.flush();
            }
            typed = true;
        }
        if typed && !running_seen && screen_flat_contains(&screen_text, "RUNNING") {
            running_seen = true;
        }
        if !sent
            && typed
            && running_seen
            && start.elapsed() >= signal_after
            && let Ok(text) = std::fs::read_to_string(pidfile)
            && let Ok(pid) = text.trim().parse::<u32>()
        {
            send_signal(pid, "INT");
            sent = true;
            run.signalled = true;
        }
        match child.try_wait() {
            Ok(Some(s)) => {
                exit_status = Some(s);
                break;
            }
            Ok(None) => {}
            Err(_) => break,
        }
        if start.elapsed() >= timeout {
            run.timed_out = true;
            if let Err(e) = child.kill() {
                eprintln!("kill timed-out child {}: {e}", child.id());
            }
            if let Ok(s) = child.wait() {
                exit_status = Some(s);
            }
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    run.wall_secs = start.elapsed().as_secs_f64();
    if !typed {
        run.notes_hint_form_never_rendered();
    }
    if let Some(handle) = reader {
        let _ = handle.join();
    }
    {
        let buf = screen.lock().map(|b| b.clone()).unwrap_or_default();
        run.stdout = String::from_utf8_lossy(&buf).into_owned();
        if buf.len() >= OUTPUT_CAP_BYTES {
            run.output_truncated = true;
        }
    }
    if let Some(p) = err_pump.take().and_then(|p| p.handle)
        && let Ok((bytes, truncated)) = p.join()
    {
        run.stderr = String::from_utf8_lossy(&bytes).into_owned();
        run.output_truncated |= truncated;
    }
    // script -e is not used; the wrapper echo marker carries the real code.
    run.exit_code = run
        .stdout
        .rsplit("RUSTRESS_EXIT=")
        .next()
        .and_then(|tail| tail.lines().next())
        .and_then(|t| t.trim().parse::<i32>().ok())
        .or_else(|| exit_status.and_then(|s| s.code()));
    run
}

impl MonitoredRun {
    fn notes_hint_form_never_rendered(&mut self) {
        // The TUI form never rendered within the probe window; the
        // post-run stdout still carries whatever the binary printed,
        // and the grader's tui_entered conjunct fails the trial.
        self.stdout
            .push_str("\n[pty probe: TUI form never rendered]\n");
    }
}

/// Remove CSI sequences (`ESC [ params final`) from captured terminal
/// output. Ratatui diff-renders cells with cursor moves interleaved,
/// so needle checks read this stripped form (mirrors tests/tui_test.rs).
fn strip_csi(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(ch) = chars.next() {
        if ch != '\x1b' {
            out.push(ch);
            continue;
        }
        if let Some('[') = chars.next() {
            for next in chars.by_ref() {
                if ('\u{40}'..='\u{7e}').contains(&next) {
                    break;
                }
            }
        }
    }
    out
}

fn screen_flat_contains(screen_text: &str, needle: &str) -> bool {
    let flat: String = screen_text.chars().filter(|c| !c.is_whitespace()).collect();
    let needle_flat: String = needle.chars().filter(|c| !c.is_whitespace()).collect();
    flat.contains(&needle_flat)
}

fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

fn shell_line(program: &str, args: &[String]) -> String {
    let mut parts = vec![shell_quote(program)];
    parts.extend(args.iter().map(|a| shell_quote(a)));
    parts.join(" ")
}
