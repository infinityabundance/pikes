//! Bounded statistical control-plane performance court (D73).
//!
//! Runs repeated, interleaved paired trials against one release authority +
//! software presentation worker on the same arena backend and a real Wayland
//! SHM client. Each trial measures a baseline phase (no control-plane traffic)
//! and a concurrent phase (sustained control-plane load from separate driver
//! threads) in alternating order. Multiple control-load patterns are covered:
//! one sustained reader, several concurrent readers, large-response readers
//! (`capabilities`/inspect targets) and connection churn/idle-partial noise.
//!
//! Metrics:
//! - frame latency: client commit start -> independent observer reads a
//!   checksummed output header whose pixels match the independently predicted
//!   solid frame (includes Wayland commit, authority snapshot, worker
//!   presentation, callback/release waits and pixel verification);
//! - input dispatch latency: synthetic-key press/release ctl round-trip until
//!   the real Wayland client receives the key event (lab-hooks);
//! - control request latency/throughput/errors/response bytes from reader
//!   threads using the public bounded `pikes::ctl::control_request` client;
//! - authority+worker CPU (per-task schedstat ns, /proc ticks fallback),
//!   context switches and driver-process CPU.
//!
//! The outer catastrophic ceilings in `tests/bench.rs::control_plane_interference_bound`
//! remain; this court adds tighter statistical targets from `lab/budgets.env`.
//! These are lab regression gates for the bounded software-headless container,
//! not hardware or real-time guarantees.
//!
//! `#[ignore]` in the default suite; run with `./lab/run perf-court` (offline,
//! bounded, release profile).

mod common;

use std::fs::File;
use std::io::{Read, Write};
use std::net::Shutdown;
use std::os::unix::fs::FileExt;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use common::{expected_solid_scene, SessionProc, SolidLayer, WmFixtureClient};
use pikes::core::control::{validate_response_envelope, JsonValue};

const T: Duration = Duration::from_secs(10);
const KEYCODE: u32 = 45;
const FRAME_W: u32 = 320;
const FRAME_H: u32 = 240;
const MAX_STORED_LATENCIES: usize = 50_000;
const MAX_CTL_RESPONSE: usize = 64 * 1024;

fn budget_value(key: &str) -> u64 {
    let text = include_str!("../lab/budgets.env");
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some((name, value)) = line.split_once('=') {
            if name.trim() == key {
                return value
                    .trim()
                    .parse::<u64>()
                    .unwrap_or_else(|_| panic!("invalid budget {key}"));
            }
        }
    }
    panic!("missing budget {key}");
}

fn process_cpu_ns() -> u64 {
    let ts = rustix::time::clock_gettime(rustix::time::ClockId::ProcessCPUTime);
    (ts.tv_sec as u64)
        .saturating_mul(1_000_000_000)
        .saturating_add(ts.tv_nsec as u64)
}

fn proc_cpu_ticks(pid: u32) -> u64 {
    if pid == 0 {
        return 0;
    }
    let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) else {
        return 0;
    };
    let Some(close) = stat.rfind(')') else {
        return 0;
    };
    let fields: Vec<&str> = stat[close + 1..].split_whitespace().collect();
    let utime: u64 = fields.get(11).and_then(|v| v.parse().ok()).unwrap_or(0);
    let stime: u64 = fields.get(12).and_then(|v| v.parse().ok()).unwrap_or(0);
    utime.saturating_add(stime)
}

fn proc_schedstat_ns(pid: u32) -> Option<u64> {
    if pid == 0 {
        return None;
    }
    let entries = std::fs::read_dir(format!("/proc/{pid}/task")).ok()?;
    let mut total = 0u64;
    let mut seen = 0usize;
    for entry in entries.flatten() {
        let path = entry.path().join("schedstat");
        if let Ok(text) = std::fs::read_to_string(path) {
            if let Some(first) = text.split_whitespace().next() {
                if let Ok(ns) = first.parse::<u64>() {
                    total = total.saturating_add(ns);
                    seen += 1;
                }
            }
        }
    }
    if seen == 0 {
        None
    } else {
        Some(total)
    }
}

fn pair_schedstat_ns(a: u32, b: u32) -> Option<u64> {
    let sa = proc_schedstat_ns(a)?;
    let sb = if b != 0 && b != a {
        proc_schedstat_ns(b)?
    } else {
        0
    };
    Some(sa.saturating_add(sb))
}

fn proc_ctxt_switches(pid: u32) -> (u64, u64) {
    if pid == 0 {
        return (0, 0);
    }
    let status = std::fs::read_to_string(format!("/proc/{pid}/status")).unwrap_or_default();
    let mut voluntary = 0u64;
    let mut nonvoluntary = 0u64;
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix("voluntary_ctxt_switches:") {
            voluntary = rest
                .split_whitespace()
                .next()
                .and_then(|v| v.parse().ok())
                .unwrap_or(0);
        } else if let Some(rest) = line.strip_prefix("nonvoluntary_ctxt_switches:") {
            nonvoluntary = rest
                .split_whitespace()
                .next()
                .and_then(|v| v.parse().ok())
                .unwrap_or(0);
        }
    }
    (voluntary, nonvoluntary)
}

fn phase_cpu_ns(sess: &SessionProc, worker_pid: u32) -> (u64, &'static str) {
    match pair_schedstat_ns(sess.pid, worker_pid) {
        Some(ns) => (ns, "schedstat_ns"),
        None => {
            let ticks = proc_cpu_ticks(sess.pid).saturating_add(proc_cpu_ticks(worker_pid));
            (ticks.saturating_mul(10_000_000), "proc_ticks_10ms")
        }
    }
}

fn phase_ctx_switches(sess: &SessionProc, worker_pid: u32) -> u64 {
    let (v, n) = proc_ctxt_switches(sess.pid);
    let (wv, wn) = proc_ctxt_switches(worker_pid);
    v.saturating_add(n).saturating_add(wv).saturating_add(wn)
}

#[derive(Clone, Copy, Debug)]
struct Stats {
    p50_us: f64,
    p95_us: f64,
    p99_us: f64,
    max_us: f64,
}

fn stats_us(ns: &[u64]) -> Stats {
    let mut v: Vec<u64> = ns.to_vec();
    v.sort_unstable();
    let n = v.len();
    let pct = |p: usize| -> f64 {
        if n == 0 {
            return 0.0;
        }
        let rank = (n * p).div_ceil(100).max(1).min(n);
        v[rank - 1] as f64 / 1000.0
    };
    Stats {
        p50_us: pct(50),
        p95_us: pct(95),
        p99_us: pct(99),
        max_us: v.last().copied().unwrap_or(0) as f64 / 1000.0,
    }
}

#[derive(Clone, Copy, Debug)]
struct Spread {
    mean: f64,
    min: f64,
    max: f64,
    sd: f64,
}

fn spread(values: &[f64]) -> Spread {
    if values.is_empty() {
        return Spread {
            mean: 0.0,
            min: 0.0,
            max: 0.0,
            sd: 0.0,
        };
    }
    let n = values.len();
    let mean = values.iter().sum::<f64>() / n as f64;
    let sd = if n > 1 {
        (values.iter().map(|v| (v - mean) * (v - mean)).sum::<f64>() / (n - 1) as f64).sqrt()
    } else {
        0.0
    };
    let mut sorted = values.to_vec();
    sorted.sort_by(|a, b| a.total_cmp(b));
    Spread {
        mean,
        min: sorted[0],
        max: sorted[n - 1],
        sd,
    }
}

fn color_for(index: u64) -> [u8; 4] {
    // Unique deterministic XRGB colors for > 15M frames (three base-251 digits).
    let r = (index % 251) as u8 + 4;
    let g = ((index / 251) % 251) as u8 + 4;
    let b = ((index / (251 * 251)) % 251) as u8 + 4;
    [r, g, b, 0xFF]
}

fn expected_solid(color: [u8; 4]) -> Vec<u8> {
    expected_solid_scene(&[SolidLayer {
        x: 0,
        y: 0,
        tile_w: FRAME_W,
        tile_h: FRAME_H,
        src_w: FRAME_W,
        src_h: FRAME_H,
        color,
    }])
}

/// Read the published output header sequence without reading the full pixel
/// slot, then verify pixels through the checksummed `read_frame` only when the
/// header bytes change. This keeps observer overhead small and symmetric
/// across baseline/concurrent phases.
fn observe_expected(file: &File, expected: &[u8], what: &str) -> u64 {
    let deadline = Instant::now() + T;
    let max_pixels = (FRAME_W * FRAME_H * 4) as usize;
    let mut last_header = [0u8; 64];
    let mut attempt = 0u32;
    loop {
        let mut hdr = [0u8; 64];
        let read_ok = file.read_exact_at(&mut hdr, 0).is_ok();
        if read_ok && hdr != last_header {
            if let Ok(Some((header, pixels))) = pikes::output::read_frame(file, max_pixels) {
                last_header = hdr;
                if header.epoch >= 1 && pixels == expected {
                    return header.seq;
                }
            }
        }
        if Instant::now() >= deadline {
            panic!("timeout observing expected output frame ({what})");
        }
        attempt = attempt.wrapping_add(1);
        if attempt <= 8 {
            thread::yield_now();
        } else {
            thread::sleep(Duration::from_micros(20));
        }
    }
}

fn measure_frames(
    client: &mut WmFixtureClient,
    out_file: &File,
    color_counter: &mut u64,
    frames: usize,
    what: &str,
) -> Vec<u64> {
    let mut latencies = Vec::with_capacity(frames);
    for i in 0..frames {
        let color = color_for(*color_counter);
        *color_counter += 1;
        let expected = expected_solid(color);
        let start = Instant::now();
        client
            .commit_solid(color, FRAME_W, FRAME_H, T)
            .expect("measured solid commit");
        observe_expected(out_file, &expected, &format!("{what} frame {i}"));
        latencies.push(start.elapsed().as_nanos() as u64);
    }
    latencies
}

fn measure_input(
    sess: &SessionProc,
    client: &mut WmFixtureClient,
    samples: usize,
    what: &str,
) -> Vec<u64> {
    let pairs = samples.div_ceil(2);
    let mut latencies = Vec::with_capacity(pairs * 2);
    for _ in 0..pairs {
        for action in ["pressed", "released"] {
            let before = client.key_count();
            let start = Instant::now();
            let response = sess.ctl(&format!("synthetic-key {KEYCODE} {action}"));
            assert!(
                response.starts_with("ok"),
                "{what} synthetic-key {action}: {response:?}"
            );
            client
                .wait_key_count(before + 1, T)
                .unwrap_or_else(|e| panic!("{what} key {action}: {e}"));
            latencies.push(start.elapsed().as_nanos() as u64);
        }
    }
    latencies
}

fn window_info(sess: &SessionProc) -> (String, u64) {
    let response = sess.control(r#"{"op":"inspect","target":"workspace"}"#);
    let value = pikes::core::control::parse_json(&response, 32 * 1024)
        .expect("inspect workspace response parses");
    let windows = value
        .field("windows")
        .and_then(JsonValue::as_array)
        .expect("inspect workspace windows array");
    let window = windows
        .iter()
        .find(|w| w.field("visible").and_then(JsonValue::as_bool) == Some(true))
        .or_else(|| windows.first())
        .expect("at least one mapped fixture window");
    let key = window
        .field("key")
        .and_then(JsonValue::as_str)
        .expect("window key")
        .to_string();
    let window_id = window
        .field("window_id")
        .and_then(JsonValue::as_u64)
        .expect("window_id");
    (key, window_id)
}

fn mixed_requests(surface_key: &str, window_id: u64) -> Vec<String> {
    vec![
        r#"{"op":"inspect","target":"workspace"}"#.to_string(),
        r#"{"op":"inspect","target":"scene"}"#.to_string(),
        r#"{"op":"inspect","target":"renderer"}"#.to_string(),
        r#"{"op":"inspect","target":"resources"}"#.to_string(),
        r#"{"op":"inspect","target":"policies"}"#.to_string(),
        r#"{"op":"inspect","target":"recovery"}"#.to_string(),
        r#"{"op":"inspect","target":"metrics"}"#.to_string(),
        format!(
            r#"{{"op":"inspect","target":"surface","surface":"{surface_key}","explain":true}}"#
        ),
        r#"{"op":"events","since":0}"#.to_string(),
        format!(
            r#"{{"op":"validate","action":{{"action":"layout.move_window","window_id":{window_id},"target_workspace":2}}}}"#
        ),
    ]
}

fn large_requests() -> Vec<String> {
    vec![
        r#"{"op":"capabilities"}"#.to_string(),
        r#"{"op":"inspect","target":"scene"}"#.to_string(),
        r#"{"op":"inspect","target":"resources"}"#.to_string(),
        r#"{"op":"inspect","target":"recovery"}"#.to_string(),
        r#"{"op":"events","since":0}"#.to_string(),
    ]
}

struct ReaderOutcome {
    ok: u64,
    err: u64,
    bytes_total: u64,
    bytes_max: usize,
    latencies_ns: Vec<u64>,
}

fn spawn_reader(
    runtime_dir: PathBuf,
    requests: Arc<Vec<String>>,
    stop: Arc<AtomicBool>,
    recording: Arc<AtomicBool>,
    warm: Arc<AtomicUsize>,
    thread_id: usize,
) -> thread::JoinHandle<ReaderOutcome> {
    thread::spawn(move || {
        let mut ok = 0u64;
        let mut err = 0u64;
        let mut bytes_total = 0u64;
        let mut bytes_max = 0usize;
        let mut latencies = Vec::new();
        let mut validated = false;
        let mut index = thread_id.wrapping_mul(3);
        while !stop.load(Ordering::Relaxed) {
            let request = &requests[index % requests.len()];
            index = index.wrapping_add(1);
            let record = recording.load(Ordering::Relaxed);
            let start = Instant::now();
            match pikes::ctl::control_request(&runtime_dir, request) {
                Ok(response) => {
                    let elapsed = start.elapsed().as_nanos() as u64;
                    let trimmed = response.trim_end();
                    let good = if !validated {
                        validated = true;
                        validate_response_envelope(trimmed).is_ok()
                    } else {
                        trimmed.starts_with('{')
                            && trimmed.ends_with('}')
                            && response.len() <= MAX_CTL_RESPONSE
                    };
                    if record {
                        if good {
                            ok += 1;
                        } else {
                            err += 1;
                        }
                        bytes_total = bytes_total.saturating_add(response.len() as u64);
                        bytes_max = bytes_max.max(response.len());
                        if latencies.len() < MAX_STORED_LATENCIES {
                            latencies.push(elapsed);
                        }
                    }
                }
                Err(_) => {
                    if record {
                        err += 1;
                    }
                }
            }
            warm.fetch_add(1, Ordering::Relaxed);
        }
        ReaderOutcome {
            ok,
            err,
            bytes_total,
            bytes_max,
            latencies_ns: latencies,
        }
    })
}

struct NoiseOutcome {
    attempts: u64,
    partial: u64,
    idle: u64,
    garbage: u64,
    oversized: u64,
}

fn spawn_noise(
    runtime_dir: PathBuf,
    stop: Arc<AtomicBool>,
    warm: Arc<AtomicUsize>,
) -> thread::JoinHandle<NoiseOutcome> {
    thread::spawn(move || {
        let path = runtime_dir.join("ctl.sock");
        let mut held: Vec<UnixStream> = Vec::new();
        let mut held_at = Instant::now();
        let mut attempts = 0u64;
        let mut partial = 0u64;
        let mut idle = 0u64;
        let mut garbage = 0u64;
        let mut oversized = 0u64;
        let mut i = 0u64;
        while !stop.load(Ordering::Relaxed) {
            // Hold up to three partial/idle connections (occupying slots but
            // never completing a line) and recycle them faster than the
            // authority's 1 s idle deadline; deadline reaping itself is covered
            // by `tests/input.rs::control_plane_churn_is_bounded_and_idle_slots_are_reaped`.
            if held.len() < 3 || held_at.elapsed() >= Duration::from_millis(300) {
                held.clear();
                held_at = Instant::now();
                for slot in 0..3 {
                    if let Ok(mut stream) = UnixStream::connect(&path) {
                        let _ = stream.set_nonblocking(true);
                        match slot {
                            0 => {
                                if stream.write_all(b"jour").is_ok() {
                                    partial += 1;
                                }
                            }
                            1 => idle += 1,
                            _ => {
                                if stream.write_all(b"st").is_ok() {
                                    partial += 1;
                                }
                            }
                        }
                        held.push(stream);
                        attempts += 1;
                    }
                }
            }
            match i % 6 {
                0 => {
                    if let Ok(mut stream) = UnixStream::connect(&path) {
                        let _ = stream.write_all(&[b'A'; 640]);
                        let _ = stream.shutdown(Shutdown::Write);
                        oversized += 1;
                        attempts += 1;
                    }
                }
                1 => {
                    if let Ok(mut stream) = UnixStream::connect(&path) {
                        let _ = stream.write_all(b"journal\n");
                        let _ = stream.shutdown(Shutdown::Write);
                        let mut buf = [0u8; 32];
                        let _ = stream.read(&mut buf);
                        attempts += 1;
                    }
                }
                2 => {
                    if let Ok(mut stream) = UnixStream::connect(&path) {
                        let _ = stream.write_all(&[0xff, 0xfe, b' ', b'g', b'a', b'r', b'\n']);
                        let _ = stream.shutdown(Shutdown::Write);
                        let mut buf = [0u8; 32];
                        let _ = stream.read(&mut buf);
                        garbage += 1;
                        attempts += 1;
                    }
                }
                3 => {
                    if let Ok(stream) = UnixStream::connect(&path) {
                        let _ = stream.shutdown(Shutdown::Write);
                        attempts += 1;
                    }
                }
                4 => {
                    if let Ok(mut stream) = UnixStream::connect(&path) {
                        let _ = stream.write_all(b"status\n");
                        let _ = stream.shutdown(Shutdown::Write);
                        let mut buf = [0u8; 32];
                        let _ = stream.read(&mut buf);
                        attempts += 1;
                    }
                }
                _ => {
                    if let Ok(mut stream) = UnixStream::connect(&path) {
                        let _ = stream.write_all(b"no-such-command\n");
                        let _ = stream.shutdown(Shutdown::Write);
                        let mut buf = [0u8; 32];
                        let _ = stream.read(&mut buf);
                        attempts += 1;
                    }
                }
            }
            i += 1;
            warm.fetch_add(1, Ordering::Relaxed);
            thread::sleep(Duration::from_millis(1));
        }
        NoiseOutcome {
            attempts,
            partial,
            idle,
            garbage,
            oversized,
        }
    })
}

struct PatternSpec {
    name: &'static str,
    mixed_threads: usize,
    large_threads: usize,
    noise_threads: usize,
}

const PATTERNS: &[PatternSpec] = &[
    PatternSpec {
        name: "single_reader",
        mixed_threads: 1,
        large_threads: 0,
        noise_threads: 0,
    },
    PatternSpec {
        name: "multi_reader",
        mixed_threads: 4,
        large_threads: 0,
        noise_threads: 0,
    },
    PatternSpec {
        name: "large_response",
        mixed_threads: 0,
        large_threads: 3,
        noise_threads: 0,
    },
    PatternSpec {
        name: "many_connections",
        mixed_threads: 0,
        large_threads: 6,
        noise_threads: 0,
    },
    PatternSpec {
        name: "connection_churn",
        mixed_threads: 1,
        large_threads: 0,
        noise_threads: 1,
    },
];

struct ControlResult {
    ok: u64,
    err: u64,
    bytes_total: u64,
    bytes_max: usize,
    latencies_ns: Vec<u64>,
    wall_ns: u64,
    noise_attempts: u64,
    noise_partial: u64,
    noise_idle: u64,
    noise_garbage: u64,
    noise_oversized: u64,
}

struct PhaseResult {
    frames_ns: Vec<u64>,
    inputs_ns: Vec<u64>,
    frame_wall_ns: u64,
    wall_ns: u64,
    cpu_ns: u64,
    cpu_source: &'static str,
    ctx_switches: u64,
    driver_cpu_ns: u64,
    control: ControlResult,
}

struct TrialResult {
    base: PhaseResult,
    conc: PhaseResult,
}

struct PhaseEnv<'a> {
    sess: &'a SessionProc,
    worker_pid: u32,
    client: &'a mut WmFixtureClient,
    out_file: &'a File,
    mixed: &'a Arc<Vec<String>>,
    large: &'a Arc<Vec<String>>,
    color_counter: u64,
    frames: usize,
    inputs: usize,
}

impl PhaseEnv<'_> {
    fn run_phase(&mut self, pattern: Option<&PatternSpec>, what: &str) -> PhaseResult {
        match pattern {
            None => {
                let phase_start = Instant::now();
                let (cpu0, cpu_source) = phase_cpu_ns(self.sess, self.worker_pid);
                let ctx0 = phase_ctx_switches(self.sess, self.worker_pid);
                let drv0 = process_cpu_ns();
                let frame_start = Instant::now();
                let frame_lat = measure_frames(
                    self.client,
                    self.out_file,
                    &mut self.color_counter,
                    self.frames,
                    what,
                );
                let frame_wall_ns = frame_start.elapsed().as_nanos() as u64;
                let input_lat = measure_input(self.sess, self.client, self.inputs, what);
                let (cpu1, _) = phase_cpu_ns(self.sess, self.worker_pid);
                let ctx1 = phase_ctx_switches(self.sess, self.worker_pid);
                let drv1 = process_cpu_ns();
                let wall_ns = phase_start.elapsed().as_nanos() as u64;
                PhaseResult {
                    frames_ns: frame_lat,
                    inputs_ns: input_lat,
                    frame_wall_ns,
                    wall_ns,
                    cpu_ns: cpu1.saturating_sub(cpu0),
                    cpu_source,
                    ctx_switches: ctx1.saturating_sub(ctx0),
                    driver_cpu_ns: drv1.saturating_sub(drv0),
                    control: ControlResult {
                        ok: 0,
                        err: 0,
                        bytes_total: 0,
                        bytes_max: 0,
                        latencies_ns: Vec::new(),
                        wall_ns,
                        noise_attempts: 0,
                        noise_partial: 0,
                        noise_idle: 0,
                        noise_garbage: 0,
                        noise_oversized: 0,
                    },
                }
            }
            Some(spec) => {
                let stop = Arc::new(AtomicBool::new(false));
                let recording = Arc::new(AtomicBool::new(false));
                let warm = Arc::new(AtomicUsize::new(0));
                let mut readers = Vec::new();
                let mut total_threads = 0usize;
                for t in 0..spec.mixed_threads {
                    total_threads += 1;
                    readers.push(spawn_reader(
                        self.sess.runtime_dir.clone(),
                        Arc::clone(self.mixed),
                        Arc::clone(&stop),
                        Arc::clone(&recording),
                        Arc::clone(&warm),
                        t,
                    ));
                }
                for t in 0..spec.large_threads {
                    total_threads += 1;
                    readers.push(spawn_reader(
                        self.sess.runtime_dir.clone(),
                        Arc::clone(self.large),
                        Arc::clone(&stop),
                        Arc::clone(&recording),
                        Arc::clone(&warm),
                        spec.mixed_threads + t,
                    ));
                }
                let mut noise_handles = Vec::new();
                for _ in 0..spec.noise_threads {
                    total_threads += 1;
                    noise_handles.push(spawn_noise(
                        self.sess.runtime_dir.clone(),
                        Arc::clone(&stop),
                        Arc::clone(&warm),
                    ));
                }
                // Wait until every reader/noise thread has made bounded
                // progress before measuring so control traffic is sustained
                // from frame 0.
                let warm_target = 2 * total_threads.max(1);
                let warm_deadline = Instant::now() + T;
                while warm.load(Ordering::Relaxed) < warm_target {
                    if Instant::now() >= warm_deadline {
                        panic!("{what}: control load threads did not make progress");
                    }
                    thread::sleep(Duration::from_millis(1));
                }
                let active_start = Instant::now();
                recording.store(true, Ordering::Relaxed);
                let (cpu0, cpu_source) = phase_cpu_ns(self.sess, self.worker_pid);
                let ctx0 = phase_ctx_switches(self.sess, self.worker_pid);
                let drv0 = process_cpu_ns();
                let frame_start = Instant::now();
                let frame_lat = measure_frames(
                    self.client,
                    self.out_file,
                    &mut self.color_counter,
                    self.frames,
                    what,
                );
                let frame_wall_ns = frame_start.elapsed().as_nanos() as u64;
                let input_lat = measure_input(self.sess, self.client, self.inputs, what);
                let (cpu1, _) = phase_cpu_ns(self.sess, self.worker_pid);
                let ctx1 = phase_ctx_switches(self.sess, self.worker_pid);
                let drv1 = process_cpu_ns();
                let wall_ns = active_start.elapsed().as_nanos() as u64;
                recording.store(false, Ordering::Relaxed);
                stop.store(true, Ordering::Relaxed);
                let mut control = ControlResult {
                    ok: 0,
                    err: 0,
                    bytes_total: 0,
                    bytes_max: 0,
                    latencies_ns: Vec::new(),
                    wall_ns,
                    noise_attempts: 0,
                    noise_partial: 0,
                    noise_idle: 0,
                    noise_garbage: 0,
                    noise_oversized: 0,
                };
                for handle in readers {
                    let outcome = handle.join().expect("control reader thread");
                    control.ok = control.ok.saturating_add(outcome.ok);
                    control.err = control.err.saturating_add(outcome.err);
                    control.bytes_total = control.bytes_total.saturating_add(outcome.bytes_total);
                    control.bytes_max = control.bytes_max.max(outcome.bytes_max);
                    control.latencies_ns.extend(outcome.latencies_ns);
                }
                for handle in noise_handles {
                    let outcome = handle.join().expect("control noise thread");
                    control.noise_attempts =
                        control.noise_attempts.saturating_add(outcome.attempts);
                    control.noise_partial = control.noise_partial.saturating_add(outcome.partial);
                    control.noise_idle = control.noise_idle.saturating_add(outcome.idle);
                    control.noise_garbage = control.noise_garbage.saturating_add(outcome.garbage);
                    control.noise_oversized =
                        control.noise_oversized.saturating_add(outcome.oversized);
                }
                PhaseResult {
                    frames_ns: frame_lat,
                    inputs_ns: input_lat,
                    frame_wall_ns,
                    wall_ns,
                    cpu_ns: cpu1.saturating_sub(cpu0),
                    cpu_source,
                    ctx_switches: ctx1.saturating_sub(ctx0),
                    driver_cpu_ns: drv1.saturating_sub(drv0),
                    control,
                }
            }
        }
    }
}

fn frame_rate(phase: &PhaseResult) -> f64 {
    phase.frames_ns.len() as f64 / (phase.frame_wall_ns as f64 / 1e9)
}

fn control_rate(control: &ControlResult) -> f64 {
    control.ok as f64 / (control.wall_ns as f64 / 1e9).max(1e-9)
}

fn cpu_ms_per_frame(phase: &PhaseResult) -> f64 {
    phase.cpu_ns as f64 / phase.frames_ns.len().max(1) as f64 / 1e6
}

struct Gate {
    failures: Vec<String>,
}

impl Gate {
    fn check_le(&mut self, pattern: &str, name: &str, value: u64, limit: u64) {
        let ok = value <= limit;
        println!(
            "perf_court: target pattern={pattern} name={name} value={value} limit={limit} ok={}",
            if ok { "yes" } else { "no" }
        );
        if !ok {
            self.failures
                .push(format!("{pattern}/{name}: value {value} > limit {limit}"));
        }
    }

    fn check_ge(&mut self, pattern: &str, name: &str, value_bits: f64, limit: f64) {
        let ok = value_bits >= limit;
        println!(
            "perf_court: target pattern={pattern} name={name} value={value_bits:.2} limit={limit:.2} ok={}",
            if ok { "yes" } else { "no" }
        );
        if !ok {
            self.failures.push(format!(
                "{pattern}/{name}: value {value_bits:.2} < limit {limit:.2}"
            ));
        }
    }
}

fn delta_ns(conc_us: f64, base_us: f64) -> u64 {
    let d = (conc_us - base_us) * 1000.0;
    if d <= 0.0 {
        0
    } else {
        d as u64
    }
}

#[test]
#[ignore = "bounded statistical performance court; run with ./lab/run perf-court"]
fn control_plane_performance_court() {
    let trials = budget_value("PERF_COURT_TRIALS") as usize;
    let frames = budget_value("PERF_COURT_FRAMES_PER_PHASE") as usize;
    let inputs = budget_value("PERF_COURT_INPUT_SAMPLES") as usize;
    let frame_p50_delta_ns = budget_value("PERF_COURT_FRAME_P50_DELTA_NS");
    let frame_p99_delta_ns = budget_value("PERF_COURT_FRAME_P99_DELTA_NS");
    let frame_p99_ceiling_ns = budget_value("PERF_COURT_FRAME_P99_CEILING_NS");
    let input_p99_ceiling_ns = budget_value("PERF_COURT_INPUT_P99_CEILING_NS");
    let control_p99_ceiling_ns = budget_value("PERF_COURT_CONTROL_P99_CEILING_NS");
    let control_errors_budget = budget_value("PERF_COURT_CONTROL_ERRORS_BUDGET");
    let min_fps = budget_value("PERF_COURT_MIN_FRAMES_PER_SECOND") as f64;
    let min_control_rps = budget_value("PERF_COURT_MIN_CONTROL_REQUESTS_PER_SECOND") as f64;
    assert!(trials >= 5, "perf court needs at least 5 paired trials");
    assert!(
        frames >= 50,
        "perf court needs at least 50 frames per phase"
    );
    assert!(inputs >= 20, "perf court needs at least 20 input samples");

    let mut sess = SessionProc::launch_wm_with_transport("arena");
    sess.wait_epoch_running(1, T);
    let mut client = WmFixtureClient::connect(&sess.socket_path, true).expect("wm fixture client");
    let initial = [0x10, 0x20, 0x30, 0xFF];
    client
        .commit_solid(initial, FRAME_W, FRAME_H, T)
        .expect("initial solid commit");
    let initial_expected = expected_solid(initial);
    sess.wait_output_raw(1, &initial_expected, T, "initial perf-court output");
    client
        .wait_keyboard_enter_count(1, T)
        .expect("initial keyboard enter");
    let quiescent = |s: &std::collections::BTreeMap<String, String>| {
        s.get("phase").is_some_and(|v| v == "running")
            && s.get("in_flight").is_some_and(|v| v == "0")
            && s.get("restoring").is_some_and(|v| v == "0")
            && s.get("pending_callbacks").is_some_and(|v| v == "0")
    };
    sess.wait_status(quiescent, T, "initial perf-court quiescent");
    let worker_pid = sess.worker_pid();
    assert!(worker_pid > 0, "worker pid");
    let fd_start = sess.fd_count();

    let (surface_key, window_id) = window_info(&sess);
    let mixed = Arc::new(mixed_requests(&surface_key, window_id));
    let large = Arc::new(large_requests());
    let out_file = File::open(&sess.output_path).expect("open headless output");
    let profile = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    };
    println!(
        "perf_court: profile={profile} backend=software_arena patterns={} trials={trials} frames_per_phase={frames} input_samples_per_phase={inputs} requests_mixed={} requests_large={} surface={surface_key} window_id={window_id}",
        PATTERNS.len(),
        mixed.len(),
        large.len()
    );
    println!(
        "perf_court: budgets frame_p50_delta_ns={frame_p50_delta_ns} frame_p99_delta_ns={frame_p99_delta_ns} frame_p99_ceiling_ns={frame_p99_ceiling_ns} input_p99_ceiling_ns={input_p99_ceiling_ns} control_p99_ceiling_ns={control_p99_ceiling_ns} control_errors_budget={control_errors_budget} min_frames_per_second={min_fps} min_control_requests_per_second={min_control_rps}"
    );

    let mut env = PhaseEnv {
        sess: &sess,
        worker_pid,
        client: &mut client,
        out_file: &out_file,
        mixed: &mixed,
        large: &large,
        color_counter: 1,
        frames,
        inputs,
    };
    let mut gate = Gate {
        failures: Vec::new(),
    };
    let mut completed_trials = 0usize;
    for (pattern_index, spec) in PATTERNS.iter().enumerate() {
        let mut results = Vec::with_capacity(trials);
        for trial in 0..trials {
            let baseline_first = (pattern_index + trial) % 2 == 0;
            let order = if baseline_first {
                "baseline_first"
            } else {
                "concurrent_first"
            };
            let (base, conc) = if baseline_first {
                let base = env.run_phase(None, &format!("{} trial {trial} baseline", spec.name));
                let conc = env.run_phase(
                    Some(spec),
                    &format!("{} trial {trial} concurrent", spec.name),
                );
                (base, conc)
            } else {
                let conc = env.run_phase(
                    Some(spec),
                    &format!("{} trial {trial} concurrent", spec.name),
                );
                let base = env.run_phase(None, &format!("{} trial {trial} baseline", spec.name));
                (base, conc)
            };
            let base_frame = stats_us(&base.frames_ns);
            let conc_frame = stats_us(&conc.frames_ns);
            let base_input = stats_us(&base.inputs_ns);
            let conc_input = stats_us(&conc.inputs_ns);
            let conc_control = stats_us(&conc.control.latencies_ns);
            println!(
                "perf_court: trial pattern={} trial={trial} order={order} frames={frames} input_samples={inputs} base_frame_p50_us={:.1} base_frame_p95_us={:.1} base_frame_p99_us={:.1} base_frame_max_us={:.1} base_frames_per_s={:.1} conc_frame_p50_us={:.1} conc_frame_p95_us={:.1} conc_frame_p99_us={:.1} conc_frame_max_us={:.1} conc_frames_per_s={:.1} base_input_p50_us={:.1} base_input_p99_us={:.1} base_input_max_us={:.1} conc_input_p50_us={:.1} conc_input_p99_us={:.1} conc_input_max_us={:.1} conc_control_ok={} conc_control_err={} conc_control_p50_us={:.1} conc_control_p95_us={:.1} conc_control_p99_us={:.1} conc_control_max_us={:.1} conc_control_per_s={:.1} conc_control_max_bytes={} conc_control_bytes_total={} noise_attempts={} noise_partial={} noise_idle={} noise_garbage={} noise_oversized={} base_cpu_ms_per_frame={:.4} conc_cpu_ms_per_frame={:.4} cpu_source={} base_ctx_switches={} conc_ctx_switches={} base_driver_cpu_ms={:.1} conc_driver_cpu_ms={:.1} base_wall_ms={:.1} conc_wall_ms={:.1}",
                spec.name,
                base_frame.p50_us,
                base_frame.p95_us,
                base_frame.p99_us,
                base_frame.max_us,
                frame_rate(&base),
                conc_frame.p50_us,
                conc_frame.p95_us,
                conc_frame.p99_us,
                conc_frame.max_us,
                frame_rate(&conc),
                base_input.p50_us,
                base_input.p99_us,
                base_input.max_us,
                conc_input.p50_us,
                conc_input.p99_us,
                conc_input.max_us,
                conc.control.ok,
                conc.control.err,
                conc_control.p50_us,
                conc_control.p95_us,
                conc_control.p99_us,
                conc_control.max_us,
                control_rate(&conc.control),
                conc.control.bytes_max,
                conc.control.bytes_total,
                conc.control.noise_attempts,
                conc.control.noise_partial,
                conc.control.noise_idle,
                conc.control.noise_garbage,
                conc.control.noise_oversized,
                cpu_ms_per_frame(&base),
                cpu_ms_per_frame(&conc),
                conc.cpu_source,
                base.ctx_switches,
                conc.ctx_switches,
                base.driver_cpu_ns as f64 / 1e6,
                conc.driver_cpu_ns as f64 / 1e6,
                base.wall_ns as f64 / 1e6,
                conc.wall_ns as f64 / 1e6,
            );
            results.push(TrialResult { base, conc });
        }

        // Aggregate per-pattern statistics and paired spreads across trials.
        let mut base_frames_all = Vec::new();
        let mut conc_frames_all = Vec::new();
        let mut base_inputs_all = Vec::new();
        let mut conc_inputs_all = Vec::new();
        let mut control_all = Vec::new();
        let mut base_f_p50 = Vec::new();
        let mut base_f_p99 = Vec::new();
        let mut conc_f_p50 = Vec::new();
        let mut conc_f_p99 = Vec::new();
        let mut p50_deltas = Vec::new();
        let mut p99_deltas = Vec::new();
        let mut conc_i_p99 = Vec::new();
        let mut conc_c_p99 = Vec::new();
        let mut control_rates = Vec::new();
        let mut fps_values = Vec::new();
        let mut base_cpu_values = Vec::new();
        let mut conc_cpu_values = Vec::new();
        let mut base_ctx_values = Vec::new();
        let mut conc_ctx_values = Vec::new();
        let mut control_ok_total = 0u64;
        let mut control_err_total = 0u64;
        let mut control_max_bytes = 0usize;
        let mut noise_attempts = 0u64;
        let mut noise_partial = 0u64;
        let mut noise_idle = 0u64;
        let mut noise_garbage = 0u64;
        let mut noise_oversized = 0u64;
        for result in &results {
            let bf = stats_us(&result.base.frames_ns);
            let cf = stats_us(&result.conc.frames_ns);
            let bi = stats_us(&result.base.inputs_ns);
            let ci = stats_us(&result.conc.inputs_ns);
            let cc = stats_us(&result.conc.control.latencies_ns);
            base_frames_all.extend_from_slice(&result.base.frames_ns);
            conc_frames_all.extend_from_slice(&result.conc.frames_ns);
            base_inputs_all.extend_from_slice(&result.base.inputs_ns);
            conc_inputs_all.extend_from_slice(&result.conc.inputs_ns);
            control_all.extend_from_slice(&result.conc.control.latencies_ns);
            base_f_p50.push(bf.p50_us);
            base_f_p99.push(bf.p99_us);
            conc_f_p50.push(cf.p50_us);
            conc_f_p99.push(cf.p99_us);
            p50_deltas.push((cf.p50_us - bf.p50_us).max(0.0));
            p99_deltas.push((cf.p99_us - bf.p99_us).max(0.0));
            let _ = bi.p50_us;
            conc_i_p99.push(ci.p99_us);
            conc_c_p99.push(cc.p99_us);
            control_rates.push(control_rate(&result.conc.control));
            fps_values.push(frame_rate(&result.conc));
            base_cpu_values.push(cpu_ms_per_frame(&result.base));
            conc_cpu_values.push(cpu_ms_per_frame(&result.conc));
            base_ctx_values.push(result.base.ctx_switches as f64);
            conc_ctx_values.push(result.conc.ctx_switches as f64);
            control_ok_total = control_ok_total.saturating_add(result.conc.control.ok);
            control_err_total = control_err_total.saturating_add(result.conc.control.err);
            control_max_bytes = control_max_bytes.max(result.conc.control.bytes_max);
            noise_attempts = noise_attempts.saturating_add(result.conc.control.noise_attempts);
            noise_partial = noise_partial.saturating_add(result.conc.control.noise_partial);
            noise_idle = noise_idle.saturating_add(result.conc.control.noise_idle);
            noise_garbage = noise_garbage.saturating_add(result.conc.control.noise_garbage);
            noise_oversized = noise_oversized.saturating_add(result.conc.control.noise_oversized);
        }
        let pooled_base_frame = stats_us(&base_frames_all);
        let pooled_conc_frame = stats_us(&conc_frames_all);
        let pooled_base_input = stats_us(&base_inputs_all);
        let pooled_conc_input = stats_us(&conc_inputs_all);
        let pooled_control = stats_us(&control_all);
        let p50_delta = spread(&p50_deltas);
        let p99_delta = spread(&p99_deltas);
        let conc_f_p50_spread = spread(&conc_f_p50);
        let conc_f_p99_spread = spread(&conc_f_p99);
        let base_f_p50_spread = spread(&base_f_p50);
        let base_f_p99_spread = spread(&base_f_p99);
        let input_p99_spread = spread(&conc_i_p99);
        let control_p99_spread = spread(&conc_c_p99);
        let control_rate_spread = spread(&control_rates);
        let fps_spread = spread(&fps_values);
        let base_cpu_spread = spread(&base_cpu_values);
        let conc_cpu_spread = spread(&conc_cpu_values);
        let base_ctx_spread = spread(&base_ctx_values);
        let conc_ctx_spread = spread(&conc_ctx_values);
        println!(
            "perf_court: aggregate pattern={} trials={} order_alternating=yes pooled_base_frame_p50_us={:.1} pooled_base_frame_p95_us={:.1} pooled_base_frame_p99_us={:.1} pooled_conc_frame_p50_us={:.1} pooled_conc_frame_p95_us={:.1} pooled_conc_frame_p99_us={:.1} pooled_conc_frame_max_us={:.1} base_frame_p50_us_mean={:.1} base_frame_p50_us_sd={:.1} base_frame_p99_us_mean={:.1} base_frame_p99_us_sd={:.1} base_frame_p99_us_min={:.1} base_frame_p99_us_max={:.1} conc_frame_p50_us_mean={:.1} conc_frame_p50_us_sd={:.1} conc_frame_p99_us_mean={:.1} conc_frame_p99_us_sd={:.1} conc_frame_p99_us_min={:.1} conc_frame_p99_us_max={:.1} frame_p50_delta_us_mean={:.1} frame_p50_delta_us_sd={:.1} frame_p50_delta_us_min={:.1} frame_p50_delta_us_max={:.1} frame_p99_delta_us_mean={:.1} frame_p99_delta_us_sd={:.1} frame_p99_delta_us_min={:.1} frame_p99_delta_us_max={:.1} pooled_base_input_p50_us={:.1} pooled_base_input_p99_us={:.1} pooled_conc_input_p50_us={:.1} pooled_conc_input_p99_us={:.1} pooled_conc_input_max_us={:.1} conc_input_p99_us_mean={:.1} conc_input_p99_us_sd={:.1} conc_input_p99_us_min={:.1} conc_input_p99_us_max={:.1} control_ok={} control_err={} pooled_control_p50_us={:.1} pooled_control_p95_us={:.1} pooled_control_p99_us={:.1} pooled_control_max_us={:.1} conc_control_p99_us_mean={:.1} conc_control_p99_us_sd={:.1} conc_control_p99_us_max={:.1} control_per_s_mean={:.1} control_per_s_min={:.1} control_max_bytes={} frames_per_s_mean={:.1} frames_per_s_min={:.1} frames_per_s_max={:.1} base_cpu_ms_per_frame_mean={:.4} conc_cpu_ms_per_frame_mean={:.4} base_ctx_switches_mean={:.1} conc_ctx_switches_mean={:.1} noise_attempts={} noise_partial={} noise_idle={} noise_garbage={} noise_oversized={}",
            spec.name,
            trials,
            pooled_base_frame.p50_us,
            pooled_base_frame.p95_us,
            pooled_base_frame.p99_us,
            pooled_conc_frame.p50_us,
            pooled_conc_frame.p95_us,
            pooled_conc_frame.p99_us,
            pooled_conc_frame.max_us,
            base_f_p50_spread.mean,
            base_f_p50_spread.sd,
            base_f_p99_spread.mean,
            base_f_p99_spread.sd,
            base_f_p99_spread.min,
            base_f_p99_spread.max,
            conc_f_p50_spread.mean,
            conc_f_p50_spread.sd,
            conc_f_p99_spread.mean,
            conc_f_p99_spread.sd,
            conc_f_p99_spread.min,
            conc_f_p99_spread.max,
            p50_delta.mean,
            p50_delta.sd,
            p50_delta.min,
            p50_delta.max,
            p99_delta.mean,
            p99_delta.sd,
            p99_delta.min,
            p99_delta.max,
            pooled_base_input.p50_us,
            pooled_base_input.p99_us,
            pooled_conc_input.p50_us,
            pooled_conc_input.p99_us,
            pooled_conc_input.max_us,
            input_p99_spread.mean,
            input_p99_spread.sd,
            input_p99_spread.min,
            input_p99_spread.max,
            control_ok_total,
            control_err_total,
            pooled_control.p50_us,
            pooled_control.p95_us,
            pooled_control.p99_us,
            pooled_control.max_us,
            control_p99_spread.mean,
            control_p99_spread.sd,
            control_p99_spread.max,
            control_rate_spread.mean,
            control_rate_spread.min,
            control_max_bytes,
            fps_spread.mean,
            fps_spread.min,
            fps_spread.max,
            base_cpu_spread.mean,
            conc_cpu_spread.mean,
            base_ctx_spread.mean,
            conc_ctx_spread.mean,
            noise_attempts,
            noise_partial,
            noise_idle,
            noise_garbage,
            noise_oversized,
        );

        // Tight statistical targets derived from repeated paired measurement.
        let pooled_p50_delta_ns = delta_ns(pooled_conc_frame.p50_us, pooled_base_frame.p50_us);
        let pooled_p99_delta_ns = delta_ns(pooled_conc_frame.p99_us, pooled_base_frame.p99_us);
        let worst_trial_p50_delta_ns = p50_deltas.iter().fold(0.0f64, |acc, v| acc.max(*v));
        let worst_trial_p50_delta_ns = (worst_trial_p50_delta_ns * 1000.0).round() as u64;
        let worst_trial_p99_delta_ns = p99_deltas.iter().fold(0.0f64, |acc, v| acc.max(*v));
        let worst_trial_p99_delta_ns = (worst_trial_p99_delta_ns * 1000.0).round() as u64;
        gate.check_le(
            spec.name,
            "frame_p50_pooled_delta_ns",
            pooled_p50_delta_ns,
            frame_p50_delta_ns,
        );
        gate.check_le(
            spec.name,
            "frame_p50_worst_trial_delta_ns",
            worst_trial_p50_delta_ns,
            frame_p50_delta_ns,
        );
        gate.check_le(
            spec.name,
            "frame_p99_pooled_delta_ns",
            pooled_p99_delta_ns,
            frame_p99_delta_ns,
        );
        gate.check_le(
            spec.name,
            "frame_p99_worst_trial_delta_ns",
            worst_trial_p99_delta_ns,
            frame_p99_delta_ns,
        );
        gate.check_le(
            spec.name,
            "frame_p99_pooled_ceiling_ns",
            (pooled_conc_frame.p99_us * 1000.0).round() as u64,
            frame_p99_ceiling_ns,
        );
        gate.check_le(
            spec.name,
            "frame_p99_worst_trial_ceiling_ns",
            (conc_f_p99_spread.max * 1000.0).round() as u64,
            frame_p99_ceiling_ns,
        );
        gate.check_le(
            spec.name,
            "input_p99_pooled_ceiling_ns",
            (pooled_conc_input.p99_us * 1000.0).round() as u64,
            input_p99_ceiling_ns,
        );
        gate.check_le(
            spec.name,
            "input_p99_worst_trial_ceiling_ns",
            (input_p99_spread.max * 1000.0).round() as u64,
            input_p99_ceiling_ns,
        );
        gate.check_le(
            spec.name,
            "control_p99_pooled_ceiling_ns",
            (pooled_control.p99_us * 1000.0).round() as u64,
            control_p99_ceiling_ns,
        );
        gate.check_le(
            spec.name,
            "control_p99_worst_trial_ceiling_ns",
            (control_p99_spread.max * 1000.0).round() as u64,
            control_p99_ceiling_ns,
        );
        gate.check_le(
            spec.name,
            "control_errors",
            control_err_total,
            control_errors_budget,
        );
        if control_ok_total == 0 {
            gate.failures.push(format!(
                "{}/control_requests: no successful control requests",
                spec.name
            ));
        }
        gate.check_ge(
            spec.name,
            "control_requests_per_s_min",
            control_rate_spread.min,
            min_control_rps,
        );
        gate.check_ge(spec.name, "frames_per_s_min", fps_spread.min, min_fps);
        assert!(noise_attempts > 0 || spec.noise_threads == 0);
        let _ = (
            noise_partial,
            noise_idle,
            noise_garbage,
            noise_oversized,
            base_ctx_spread.sd,
            conc_ctx_spread.sd,
            control_p99_spread.mean,
            control_p99_spread.sd,
            input_p99_spread.mean,
            input_p99_spread.sd,
            conc_cpu_spread.sd,
            base_cpu_spread.sd,
        );
        completed_trials += results.len();
    }

    // Cross-pattern invariants: no worker/connection churn, no client rejects,
    // no leaked control slots or authority file descriptors.
    assert_eq!(
        sess.worker_pid(),
        worker_pid,
        "worker changed under control load"
    );
    let status = sess.wait_status(
        |s| quiescent(s) && s.get("control_pending").is_some_and(|v| v == "0"),
        T,
        "perf-court final quiescent with drained control slots",
    );
    assert_eq!(status["accepted_connections"], "1");
    assert_eq!(status["active_connections"], "1");
    assert_eq!(status["rejected_commits"], "0");
    assert_eq!(status["stale_rejected"], "0");
    assert_eq!(status["duplicates_ignored"], "0");
    let fd_end = sess.fd_count();
    println!(
        "perf_court: invariants worker_pid_unchanged=yes accepted_connections={} active_connections={} rejected_commits={} stale_rejected={} duplicates_ignored={} control_pending={} control_accepted={} control_reaped={} fd_start={} fd_end={}",
        status["accepted_connections"],
        status["active_connections"],
        status["rejected_commits"],
        status["stale_rejected"],
        status["duplicates_ignored"],
        status["control_pending"],
        status.get("control_accepted").cloned().unwrap_or_default(),
        status.get("control_reaped").cloned().unwrap_or_default(),
        fd_start,
        fd_end,
    );
    println!(
        "perf_court: completed trials={} patterns={}",
        completed_trials,
        PATTERNS.len()
    );
    sess.quit();
    assert!(
        fd_end <= fd_start + 8,
        "authority fd count grew from {fd_start} to {fd_end} under control load"
    );
    if !gate.failures.is_empty() {
        println!("perf_court: budget=FAIL failures={}", gate.failures.len());
        for failure in &gate.failures {
            println!("perf_court: failure {failure}");
        }
        panic!(
            "perf court target breach ({} failures): {}",
            gate.failures.len(),
            gate.failures.join("; ")
        );
    }
    println!("perf_court: budget=PASS");
}
