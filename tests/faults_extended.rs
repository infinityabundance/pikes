//! Extended recovery court (100,000 recoveries across seven courts).
//!
//! Invoked only through `./lab/run faults-extended ...`; the test is `#[ignore]`
//! so the routine `./lab/run test` suite stays fast.
//!
//! Shard/resume semantics:
//! - `PIKES_COURT_SHARD` (0-based, default 0) and `PIKES_COURT_SHARDS`
//!   (default 1) partition each court's ordered recovery schedule into
//!   contiguous ranges `[total*shard/shards, total*(shard+1)/shards)`.
//!   Every recovery is keyed by its global schedule index, so the union of all
//!   shards is the complete court schedule.
//! - Each shard is idempotent and independently runnable. It uses one
//!   long-lived authority session per court and transport (output-fault and
//!   mixed courts use multiple sessions because the fault/transport is fixed
//!   per session). Session counts are recorded in the receipt.
//! - `PIKES_COURT_MAX_SECONDS` (0 = unlimited) is a wall-clock duration cap.
//!   The shard stops cleanly after the current recovery, writes an INCOMPLETE
//!   receipt with completed/remaining counts and exits non-zero.
//! - A JSON receipt is written to `$PIKES_ARTIFACT_DIR` (or the current
//!   directory) as `faults-extended-shard-<S>-of-<N>.json`.
//!
//! All statuses are honest: PASS means the full requested shard count completed
//! with every invariant checked. This is a headless software-worker SHM/arena
//! court, not GPU, DRM or physical-presentation evidence.

mod common;

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use common::{
    expected_empty_output, fixture_pixels, FixtureClient, PipelinedClient, SessionProc,
    FIXTURE_HEIGHT, FIXTURE_STRIDE, FIXTURE_WIDTH,
};
use pikes::core::OUTPUT_WIDTH;
use pikes::output::OutputHeader;
use rustix::event::{poll, PollFd, PollFlags, Timespec};
use rustix::process::{kill_process, Pid, Signal};

const T: Duration = Duration::from_secs(20);
const POLL: Duration = Duration::from_micros(200);
const BASE_SEED: u64 = 0x5069_6b65_735f_6578; // "Pikes_ex"
const ARENA_SLOT_BYTES: u64 = 77_824;
const RETIRED_ARENA_BYTES: u64 = 323_584;
const BACKPRESSURE_ATTEMPTS: usize = 65; // > MAX_IN_FLIGHT (64)
const WARMUP_BOUND_SPAN_KIB: u64 = 8192;
const WARMUP_BOUND_GROWTH_KIB: u64 = 4096;
const WARMUP_BOUND_FD_SPAN: usize = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Court {
    Static,
    Continuous,
    Multi,
    RetiredArena,
    Backpressure,
    OutputFault,
    Mixed,
}

impl Court {
    const ALL: [Court; 7] = [
        Court::Static,
        Court::Continuous,
        Court::Multi,
        Court::RetiredArena,
        Court::Backpressure,
        Court::OutputFault,
        Court::Mixed,
    ];

    fn name(self) -> &'static str {
        match self {
            Court::Static => "static_snapshots",
            Court::Continuous => "continuous_updates",
            Court::Multi => "concurrent_multi_client",
            Court::RetiredArena => "retired_resume_arena_reuse",
            Court::Backpressure => "ipc_backpressure_saturation",
            Court::OutputFault => "output_establishment_failures",
            Court::Mixed => "mixed_adversarial",
        }
    }

    fn total(self) -> u64 {
        match self {
            Court::Static => 20_000,
            Court::Continuous => 20_000,
            Court::Multi => 20_000,
            Court::RetiredArena => 10_000,
            Court::Backpressure => 10_000,
            Court::OutputFault => 10_000,
            Court::Mixed => 10_000,
        }
    }

    fn id(self) -> u64 {
        match self {
            Court::Static => 1,
            Court::Continuous => 2,
            Court::Multi => 3,
            Court::RetiredArena => 4,
            Court::Backpressure => 5,
            Court::OutputFault => 6,
            Court::Mixed => 7,
        }
    }
}

#[derive(Clone, Copy)]
struct SplitMix64(u64);

impl SplitMix64 {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
}

fn mix64(mut z: u64) -> u64 {
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

fn seed_for(court: Court, global_index: u64) -> u64 {
    mix64(
        BASE_SEED
            ^ court
                .id()
                .wrapping_mul(0xD1B5_4A32_D192_ED03)
                .wrapping_add(global_index.wrapping_mul(0x9E37_79B9_7F4A_7C15)),
    )
}

struct ShardConfig {
    shard: u64,
    shards: u64,
    max_seconds: u64,
    receipt_dir: PathBuf,
    profile: &'static str,
}

impl ShardConfig {
    fn from_env() -> Self {
        let shard = env_u64("PIKES_COURT_SHARD", 0);
        let shards = env_u64("PIKES_COURT_SHARDS", 1);
        assert!(shards >= 1, "PIKES_COURT_SHARDS must be >= 1");
        assert!(
            shard < shards,
            "PIKES_COURT_SHARD ({shard}) must be < PIKES_COURT_SHARDS ({shards})"
        );
        let max_seconds = env_u64("PIKES_COURT_MAX_SECONDS", 0);
        let receipt_dir = std::env::var_os("PIKES_ARTIFACT_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        Self {
            shard,
            shards,
            max_seconds,
            receipt_dir,
            profile: if cfg!(debug_assertions) {
                "debug"
            } else {
                "release"
            },
        }
    }

    fn slice(&self, total: u64) -> Range<u64> {
        let start = ((u128::from(total) * u128::from(self.shard)) / u128::from(self.shards)) as u64;
        let end =
            ((u128::from(total) * u128::from(self.shard + 1)) / u128::from(self.shards)) as u64;
        start..end
    }
}

fn range_len(range: &Range<u64>) -> u64 {
    range.end.saturating_sub(range.start)
}

fn env_u64(name: &str, default: u64) -> u64 {
    match std::env::var(name) {
        Ok(raw) => raw
            .parse()
            .unwrap_or_else(|_| panic!("{name} must be an unsigned integer, got {raw:?}")),
        Err(_) => default,
    }
}

struct Deadline {
    cap: Option<Duration>,
    started: Instant,
}

impl Deadline {
    fn new(max_seconds: u64) -> Self {
        Self {
            cap: (max_seconds > 0).then(|| Duration::from_secs(max_seconds)),
            started: Instant::now(),
        }
    }

    fn expired(&self) -> bool {
        self.cap.is_some_and(|cap| self.started.elapsed() >= cap)
    }
}

#[derive(Clone, Copy, Default)]
struct Counts {
    commits: u64,
    callbacks: u64,
    releases: u64,
    pixel_checks: u64,
    overwrites: u64,
    spawns: u64,
    restarts: u64,
    spawn_refusals: u64,
    output_failures: u64,
    rejected: u64,
    stale: u64,
    dups: u64,
    accepted_connections: u64,
}

impl Counts {
    fn merge(&mut self, other: &Counts) {
        self.commits += other.commits;
        self.callbacks += other.callbacks;
        self.releases += other.releases;
        self.pixel_checks += other.pixel_checks;
        self.overwrites += other.overwrites;
        self.spawns += other.spawns;
        self.restarts += other.restarts;
        self.spawn_refusals += other.spawn_refusals;
        self.output_failures += other.output_failures;
        self.rejected += other.rejected;
        self.stale += other.stale;
        self.dups += other.dups;
        self.accepted_connections += other.accepted_connections;
    }
}

#[derive(Clone, Copy, Default)]
struct Observed {
    commits: u64,
    spawns: u64,
    restarts: u64,
    spawn_refusals: u64,
    output_failures: u64,
    rejected: u64,
    stale: u64,
    dups: u64,
    accepted_connections: u64,
}

impl Observed {
    fn merge(&mut self, other: &Observed) {
        self.commits += other.commits;
        self.spawns += other.spawns;
        self.restarts += other.restarts;
        self.spawn_refusals += other.spawn_refusals;
        self.output_failures += other.output_failures;
        self.rejected += other.rejected;
        self.stale += other.stale;
        self.dups += other.dups;
        self.accepted_connections += other.accepted_connections;
    }
}

#[derive(Default)]
struct Latencies {
    detect_us: Vec<u64>,
    recover_us: Vec<u64>,
    kill_ms: Vec<u64>,
}

impl Latencies {
    fn push(&mut self, detect_us: u64, recover_us: u64, kill_ms: u64) {
        self.detect_us.push(detect_us);
        self.recover_us.push(recover_us);
        self.kill_ms.push(kill_ms);
    }
}

#[derive(Clone, Copy, Default)]
struct TrendSummary {
    seen: bool,
    fd_min: usize,
    fd_max: usize,
    rss_min_kib: u64,
    rss_max_kib: u64,
    rss_span_max_kib: u64,
    rss_growth_max_kib: u64,
    samples: u64,
}

impl TrendSummary {
    fn merge(&mut self, other: &TrendSummary) {
        if !other.seen {
            return;
        }
        if !self.seen {
            *self = *other;
            return;
        }
        self.fd_min = self.fd_min.min(other.fd_min);
        self.fd_max = self.fd_max.max(other.fd_max);
        self.rss_min_kib = self.rss_min_kib.min(other.rss_min_kib);
        self.rss_max_kib = self.rss_max_kib.max(other.rss_max_kib);
        self.rss_span_max_kib = self.rss_span_max_kib.max(other.rss_span_max_kib);
        self.rss_growth_max_kib = self.rss_growth_max_kib.max(other.rss_growth_max_kib);
        self.samples += other.samples;
    }
}

struct TrendCollector {
    warmup: u64,
    every: u64,
    len: u64,
    samples: u64,
    seen: bool,
    fd_min: usize,
    fd_max: usize,
    rss_min: u64,
    rss_max: u64,
    rss_base: u64,
    rss_final: u64,
}

impl TrendCollector {
    fn new(len: u64) -> Self {
        let warmup = if len <= 1 {
            0
        } else {
            (len / 10).clamp(1, 64).min(len - 1)
        };
        Self {
            warmup,
            every: (len / 128).max(1),
            len,
            samples: 0,
            seen: false,
            fd_min: usize::MAX,
            fd_max: 0,
            rss_min: u64::MAX,
            rss_max: 0,
            rss_base: 0,
            rss_final: 0,
        }
    }

    fn maybe_sample(&mut self, ordinal: u64, sess: &SessionProc) {
        if ordinal < self.warmup {
            return;
        }
        if !ordinal.is_multiple_of(self.every) && ordinal + 1 != self.len {
            return;
        }
        let fd = sess.fd_count();
        let rss = sess.rss_kib();
        if !self.seen {
            self.seen = true;
            self.fd_min = fd;
            self.fd_max = fd;
            self.rss_min = rss;
            self.rss_max = rss;
            self.rss_base = rss;
        } else {
            self.fd_min = self.fd_min.min(fd);
            self.fd_max = self.fd_max.max(fd);
            self.rss_min = self.rss_min.min(rss);
            self.rss_max = self.rss_max.max(rss);
        }
        self.rss_final = rss;
        self.samples += 1;
    }

    fn finish(self, what: &str) -> TrendSummary {
        if !self.seen {
            return TrendSummary::default();
        }
        let span = self.rss_max.saturating_sub(self.rss_min);
        let growth = self.rss_final.saturating_sub(self.rss_base);
        if self.samples >= 2 {
            assert!(
                self.fd_max <= self.fd_min + WARMUP_BOUND_FD_SPAN,
                "{what}: authority FD count varied beyond bound: min={} max={} samples={}",
                self.fd_min,
                self.fd_max,
                self.samples
            );
            assert!(
                span <= WARMUP_BOUND_SPAN_KIB,
                "{what}: authority RSS span {span} KiB > {WARMUP_BOUND_SPAN_KIB} KiB (min={} max={} samples={})",
                self.rss_min,
                self.rss_max,
                self.samples
            );
            assert!(
                growth <= WARMUP_BOUND_GROWTH_KIB,
                "{what}: authority RSS grew {growth} KiB after warmup (base={} final={} samples={})",
                self.rss_base,
                self.rss_final,
                self.samples
            );
        }
        TrendSummary {
            seen: true,
            fd_min: self.fd_min,
            fd_max: self.fd_max,
            rss_min_kib: self.rss_min,
            rss_max_kib: self.rss_max,
            rss_span_max_kib: span,
            rss_growth_max_kib: growth,
            samples: self.samples,
        }
    }
}

struct CourtStats {
    name: &'static str,
    expected: u64,
    completed: u64,
    sessions: u64,
    counts: Counts,
    observed: Observed,
    latencies: Latencies,
    trend: TrendSummary,
    snapshots_max: u64,
    reader_epoch_max: u64,
    outbound_peak_max: u64,
    arena_retiring_max: u64,
    arena_free_min: u64,
    arena_free_max: u64,
    arena_free_seen: bool,
    arena_quarantine_reclaims: u64,
    arena_direct_reclaims: u64,
    arena_reuses: u64,
    arena_allocations: u64,
    wall_ms: u128,
}

impl CourtStats {
    fn new(court: Court, expected: u64) -> Self {
        Self {
            name: court.name(),
            expected,
            completed: 0,
            sessions: 0,
            counts: Counts::default(),
            observed: Observed::default(),
            latencies: Latencies::default(),
            trend: TrendSummary::default(),
            snapshots_max: 0,
            reader_epoch_max: 0,
            outbound_peak_max: 0,
            arena_retiring_max: 0,
            arena_free_min: 0,
            arena_free_max: 0,
            arena_free_seen: false,
            arena_quarantine_reclaims: 0,
            arena_direct_reclaims: 0,
            arena_reuses: 0,
            arena_allocations: 0,
            wall_ms: 0,
        }
    }

    fn record_recovery(&mut self, detect_us: u64, recover_us: u64, kill_ms: u64) {
        self.completed += 1;
        self.latencies.push(detect_us, recover_us, kill_ms);
    }

    fn observe_status(&mut self, st: &BTreeMap<String, String>, arena: bool) {
        self.snapshots_max = self.snapshots_max.max(field_u64(st, "snapshots"));
        self.reader_epoch_max = self
            .reader_epoch_max
            .max(field_u64(st, "reader_epoch_entries"));
        self.outbound_peak_max = self.outbound_peak_max.max(field_u64(st, "outbound_peak"));
        if arena {
            self.arena_retiring_max = self
                .arena_retiring_max
                .max(field_u64(st, "arena_retiring_slots"));
            let free = field_u64(st, "arena_free_bytes");
            if self.arena_free_seen {
                self.arena_free_min = self.arena_free_min.min(free);
                self.arena_free_max = self.arena_free_max.max(free);
            } else {
                self.arena_free_seen = true;
                self.arena_free_min = free;
                self.arena_free_max = free;
            }
        }
    }

    fn merge_session(
        &mut self,
        counts: Counts,
        observed: Observed,
        trend: TrendSummary,
        arena_deltas: &ArenaDeltas,
    ) {
        self.sessions += 1;
        self.counts.merge(&counts);
        self.observed.merge(&observed);
        self.trend.merge(&trend);
        self.arena_quarantine_reclaims += arena_deltas.quarantine_reclaims;
        self.arena_direct_reclaims += arena_deltas.direct_reclaims;
        self.arena_reuses += arena_deltas.reuses;
        self.arena_allocations += arena_deltas.allocations;
    }
}

struct ArenaDeltas {
    quarantine_reclaims: u64,
    direct_reclaims: u64,
    reuses: u64,
    allocations: u64,
}

fn field<'a>(st: &'a BTreeMap<String, String>, key: &str) -> &'a str {
    st.get(key)
        .unwrap_or_else(|| panic!("missing status field {key}"))
}

fn field_u64(st: &BTreeMap<String, String>, key: &str) -> u64 {
    let raw = field(st, key);
    raw.parse()
        .unwrap_or_else(|_| panic!("invalid status field {key}={raw:?}"))
}

fn delta(before: &BTreeMap<String, String>, after: &BTreeMap<String, String>, key: &str) -> u64 {
    field_u64(after, key).saturating_sub(field_u64(before, key))
}

fn fast_wait_status<F>(
    sess: &SessionProc,
    what: &str,
    timeout: Duration,
    mut pred: F,
) -> BTreeMap<String, String>
where
    F: FnMut(&BTreeMap<String, String>) -> bool,
{
    let deadline = Instant::now() + timeout;
    loop {
        let st = sess.status();
        if pred(&st) {
            return st;
        }
        if Instant::now() >= deadline {
            panic!(
                "timeout waiting for {what}; last status: phase={:?} epoch={:?} pid={:?} in_flight={:?} pending={:?} retired={:?} last_error={:?}",
                st.get("phase"),
                st.get("epoch"),
                st.get("worker_pid"),
                st.get("in_flight"),
                st.get("pending_callbacks"),
                st.get("retired_workers"),
                st.get("last_worker_error")
            );
        }
        std::thread::sleep(POLL);
    }
}

fn wait_running_epoch(sess: &SessionProc, epoch: u64, what: &str) -> BTreeMap<String, String> {
    fast_wait_status(sess, what, T, |s| {
        field(s, "phase") == "running"
            && field_u64(s, "epoch") == epoch
            && field_u64(s, "worker_pid") > 0
    })
}

fn wait_file_exists(path: &Path, what: &str) {
    let deadline = Instant::now() + T;
    loop {
        if path.exists() {
            return;
        }
        if Instant::now() >= deadline {
            panic!("timeout waiting for {what}: {}", path.display());
        }
        std::thread::sleep(POLL);
    }
}

fn wait_marker_path(sess: &SessionProc, what: &str) -> PathBuf {
    let deadline = Instant::now() + T;
    loop {
        let st = sess.status();
        let marker = field(&st, "fault_marker");
        if marker != "-" {
            let path = PathBuf::from(marker);
            if path.exists() {
                return path;
            }
        }
        if Instant::now() >= deadline {
            panic!("timeout waiting for fault marker ({what}); status: {st:?}");
        }
        std::thread::sleep(POLL);
    }
}

fn wait_marker_for_epoch(sess: &SessionProc, epoch: u64, what: &str) -> PathBuf {
    let deadline = Instant::now() + T;
    loop {
        let st = sess.status();
        if field_u64(&st, "epoch") == epoch
            && field_u64(&st, "worker_pid") > 0
            && field(&st, "fault_marker") != "-"
        {
            let path = PathBuf::from(field(&st, "fault_marker"));
            if path.exists() {
                return path;
            }
        }
        if Instant::now() >= deadline {
            panic!("timeout waiting for fault marker epoch {epoch} ({what}); status: {st:?}");
        }
        std::thread::sleep(POLL);
    }
}

fn release_marker(marker: &Path) {
    let mut release = marker.as_os_str().to_os_string();
    release.push(".release");
    fs::write(PathBuf::from(release), b"go\n").expect("write fault release");
}

fn kill_pid(pid: u32) {
    assert!(pid > 0, "worker pid before kill");
    let pid = Pid::from_raw(pid as i32).expect("valid worker pid");
    kill_process(pid, Signal::KILL).expect("SIGKILL worker");
}

struct Oracle {
    pixels: Vec<u8>,
    empty: Vec<u8>,
    last_frame: Option<u32>,
}

impl Oracle {
    fn new() -> Self {
        let pixels = expected_empty_output();
        let empty = pixels.clone();
        Self {
            pixels,
            empty,
            last_frame: None,
        }
    }

    fn prepare(&mut self, frame: Option<u32>) {
        match frame {
            None => {
                if self.last_frame.is_some() {
                    self.pixels.copy_from_slice(&self.empty);
                    self.last_frame = None;
                }
            }
            Some(frame) => {
                if self.last_frame == Some(frame) {
                    return;
                }
                let src = fixture_pixels(frame, FIXTURE_WIDTH, FIXTURE_HEIGHT);
                let row_bytes = FIXTURE_STRIDE as usize;
                for (row, src_row) in src.chunks_exact(row_bytes).enumerate() {
                    let di = row * OUTPUT_WIDTH as usize * 4;
                    self.pixels[di..di + row_bytes].copy_from_slice(src_row);
                }
                self.last_frame = Some(frame);
            }
        }
    }

    fn expected(&self) -> &[u8] {
        &self.pixels
    }
}

#[derive(Clone, Copy)]
struct OutSpec {
    epoch: u64,
    frame: Option<u32>,
}

fn verify_output_exact(
    sess: &SessionProc,
    oracle: &mut Oracle,
    expect: OutSpec,
    counts: &mut Counts,
    what: &str,
) -> OutputHeader {
    oracle.prepare(expect.frame);
    let expected = oracle.expected();
    let deadline = Instant::now() + T;
    loop {
        if let Some((header, pixels)) = sess.read_output() {
            if header.epoch == expect.epoch && header.seq > 0 && pixels == expected {
                counts.pixel_checks += 1;
                return header;
            }
        }
        if Instant::now() >= deadline {
            let got = sess.read_output().map(|(header, _)| header);
            panic!(
                "timeout waiting for verified output {what}: expected epoch={} frame={:?}; got {got:?}",
                expect.epoch, expect.frame
            );
        }
        std::thread::sleep(POLL);
    }
}

fn commit_and_verify(
    sess: &SessionProc,
    client: &mut FixtureClient,
    oracle: &mut Oracle,
    commit_frame: u32,
    output: OutSpec,
    counts: &mut Counts,
    what: &str,
) -> OutputHeader {
    let before_release = client.released_count();
    let seq = client
        .begin_frame(commit_frame)
        .unwrap_or_else(|e| panic!("{what}: begin frame {commit_frame}: {e}"));
    client
        .wait_callback(seq, T)
        .unwrap_or_else(|e| panic!("{what}: callback seq {seq}: {e}"));
    assert_eq!(
        client.callback_count(seq),
        1,
        "{what}: callback count for seq {seq}"
    );
    client
        .wait_released(before_release + 1, T)
        .unwrap_or_else(|e| panic!("{what}: release after seq {seq}: {e}"));
    assert_eq!(
        client.released_count(),
        before_release + 1,
        "{what}: release count after seq {seq}"
    );
    counts.commits += 1;
    counts.callbacks += 1;
    counts.releases += 1;
    verify_output_exact(sess, oracle, output, counts, what)
}

fn junk_frame(frame: u32) -> u32 {
    let junk = frame.wrapping_add(0x8000_0001);
    if junk == frame {
        frame ^ 1
    } else {
        junk
    }
}

fn overwrite_backing(client: &FixtureClient, frame: u32, counts: &mut Counts, what: &str) {
    let junk = junk_frame(frame);
    assert_ne!(junk, frame, "{what}: junk frame equals committed frame");
    client
        .overwrite_backing_without_commit(junk)
        .unwrap_or_else(|e| panic!("{what}: overwrite released backing: {e}"));
    counts.overwrites += 1;
}

fn assert_stable_fields(
    st: &BTreeMap<String, String>,
    counts: &Counts,
    active: u64,
    conn_ids: &str,
    snapshots: u64,
    what: &str,
) {
    assert_eq!(field(st, "phase"), "running", "{what}: phase");
    assert_eq!(
        field_u64(st, "epoch"),
        field(st, "epoch").parse::<u64>().expect("epoch"),
        "{what}: epoch parse"
    );
    assert_eq!(
        field_u64(st, "accepted_connections"),
        counts.accepted_connections,
        "{what}: accepted_connections"
    );
    assert_eq!(
        field_u64(st, "active_connections"),
        active,
        "{what}: active_connections"
    );
    assert_eq!(
        field(st, "active_connection_ids"),
        conn_ids,
        "{what}: active_connection_ids"
    );
    assert_eq!(field_u64(st, "commits"), counts.commits, "{what}: commits");
    assert_eq!(
        field_u64(st, "workers_spawned"),
        1 + counts.spawns,
        "{what}: workers_spawned"
    );
    assert_eq!(
        field_u64(st, "restarts"),
        counts.restarts,
        "{what}: restarts"
    );
    assert_eq!(
        field_u64(st, "spawn_refusals"),
        counts.spawn_refusals,
        "{what}: spawn_refusals"
    );
    assert_eq!(
        field_u64(st, "output_failures"),
        counts.output_failures,
        "{what}: output_failures"
    );
    assert_eq!(
        field_u64(st, "rejected_commits"),
        counts.rejected,
        "{what}: rejected_commits"
    );
    assert_eq!(
        field_u64(st, "stale_rejected"),
        counts.stale,
        "{what}: stale_rejected"
    );
    assert_eq!(
        field_u64(st, "duplicates_ignored"),
        counts.dups,
        "{what}: duplicates_ignored"
    );
    assert_eq!(field_u64(st, "in_flight"), 0, "{what}: in_flight");
    assert_eq!(
        field_u64(st, "pending_callbacks"),
        0,
        "{what}: pending_callbacks"
    );
    assert_eq!(
        field_u64(st, "retired_workers"),
        0,
        "{what}: retired_workers"
    );
    assert_eq!(
        field_u64(st, "pending_removes"),
        0,
        "{what}: pending_removes"
    );
    assert_eq!(field_u64(st, "snapshots"), snapshots, "{what}: snapshots");
    assert_eq!(
        field_u64(st, "arena_retiring_slots"),
        0,
        "{what}: arena_retiring_slots"
    );
}

fn assert_arena_stable(
    st: &BTreeMap<String, String>,
    arena_bytes: u64,
    expected_free: u64,
    reader_bound: u64,
    what: &str,
) {
    assert_eq!(field_u64(st, "ipc_fds_passed"), 0, "{what}: ipc fds");
    assert_eq!(
        field_u64(st, "arena_bytes"),
        arena_bytes,
        "{what}: arena_bytes"
    );
    assert_eq!(
        field_u64(st, "arena_free_bytes"),
        expected_free,
        "{what}: arena_free_bytes"
    );
    assert_eq!(
        field_u64(st, "arena_retiring_slots"),
        0,
        "{what}: arena_retiring_slots"
    );
    assert!(
        field_u64(st, "reader_epoch_entries") <= reader_bound,
        "{what}: reader_epoch_entries {} > {reader_bound}",
        field_u64(st, "reader_epoch_entries")
    );
}

fn observed_delta(before: &BTreeMap<String, String>, after: &BTreeMap<String, String>) -> Observed {
    Observed {
        commits: delta(before, after, "commits"),
        spawns: delta(before, after, "workers_spawned"),
        restarts: delta(before, after, "restarts"),
        spawn_refusals: delta(before, after, "spawn_refusals"),
        output_failures: delta(before, after, "output_failures"),
        rejected: delta(before, after, "rejected_commits"),
        stale: delta(before, after, "stale_rejected"),
        dups: delta(before, after, "duplicates_ignored"),
        accepted_connections: delta(before, after, "accepted_connections"),
    }
}

fn assert_observed_matches(obs: &Observed, counts: &Counts, what: &str) {
    let checks = [
        ("commits", counts.commits, obs.commits),
        ("workers_spawned", counts.spawns, obs.spawns),
        ("restarts", counts.restarts, obs.restarts),
        ("spawn_refusals", counts.spawn_refusals, obs.spawn_refusals),
        (
            "output_failures",
            counts.output_failures,
            obs.output_failures,
        ),
        ("rejected_commits", counts.rejected, obs.rejected),
        ("stale_rejected", counts.stale, obs.stale),
        ("duplicates_ignored", counts.dups, obs.dups),
        (
            "accepted_connections",
            counts.accepted_connections,
            obs.accepted_connections,
        ),
    ];
    for (key, expected, observed) in checks {
        assert_eq!(
            observed, expected,
            "{what}: status delta {key} expected {expected} observed {observed}"
        );
    }
}

fn finish_session(
    court: &mut CourtStats,
    counts: Counts,
    baseline: &BTreeMap<String, String>,
    final_status: &BTreeMap<String, String>,
    trend: TrendCollector,
    what: &str,
) {
    let obs = observed_delta(baseline, final_status);
    assert_observed_matches(&obs, &counts, what);
    let summary = trend.finish(what);
    let arena_deltas = ArenaDeltas {
        quarantine_reclaims: delta(baseline, final_status, "arena_quarantine_reclaims"),
        direct_reclaims: delta(baseline, final_status, "arena_direct_reclaims"),
        reuses: delta(baseline, final_status, "arena_reuses"),
        allocations: delta(baseline, final_status, "arena_allocations"),
    };
    court.merge_session(counts, obs, summary, &arena_deltas);
}

// ---------------------------------------------------------------------------
// Court 1: static scene with persistent snapshots (arena transport).
// ---------------------------------------------------------------------------

fn run_static_court(range: Range<u64>, deadline: &Deadline, court: &mut CourtStats) {
    if range.is_empty() || deadline.expired() {
        return;
    }
    let len = range_len(&range);
    let mut sess = SessionProc::launch_with_snapshot_transport("arena");
    wait_running_epoch(&sess, 1, "static initial running");
    let baseline = sess.status();
    let mut counts = Counts::default();
    let mut oracle = Oracle::new();
    let mut client = FixtureClient::connect(&sess.socket_path).expect("static client");
    counts.accepted_connections += 1;
    let initial = commit_and_verify(
        &sess,
        &mut client,
        &mut oracle,
        1,
        OutSpec {
            epoch: 1,
            frame: Some(1),
        },
        &mut counts,
        "static initial commit",
    );
    let initial_pid = field_u64(&baseline, "worker_pid") as u32;
    assert_eq!(initial.pid, initial_pid, "static initial output pid");
    let ids_status = sess.status();
    let conn_ids = field(&ids_status, "active_connection_ids").to_string();
    assert_eq!(field_u64(&ids_status, "active_connections"), 1);
    let arena_bytes = field_u64(&baseline, "arena_bytes");
    assert!(arena_bytes > 0, "static arena missing");
    let expected_free = arena_bytes - ARENA_SLOT_BYTES;
    assert_arena_stable(&ids_status, arena_bytes, expected_free, 2, "static initial");
    court.observe_status(&ids_status, true);
    overwrite_backing(&client, 1, &mut counts, "static initial overwrite");

    let mut current_epoch = 1u64;
    let mut current_pid = initial_pid;
    let mut trend = TrendCollector::new(len);
    for (ordinal, global_index) in range.enumerate() {
        if deadline.expired() {
            break;
        }
        let mut rng = SplitMix64(seed_for(Court::Static, global_index));
        let _ = rng.next();
        counts.spawns += 1;
        counts.restarts += 1;
        let t0 = Instant::now();
        kill_pid(current_pid);
        let epoch_after = current_epoch + 1;
        let st = wait_running_epoch(&sess, epoch_after, "static recovery");
        let header = verify_output_exact(
            &sess,
            &mut oracle,
            OutSpec {
                epoch: epoch_after,
                frame: Some(1),
            },
            &mut counts,
            "static recovery",
        );
        let worker_pid = field_u64(&st, "worker_pid") as u32;
        assert_ne!(worker_pid, current_pid, "static worker pid did not change");
        assert_eq!(header.pid, worker_pid, "static recovered output pid");
        let verified_ms = t0.elapsed().as_millis() as u64;
        assert_stable_fields(&st, &counts, 1, &conn_ids, 1, "static recovery");
        assert_arena_stable(&st, arena_bytes, expected_free, 2, "static recovery");
        court.observe_status(&st, true);
        court.record_recovery(
            field_u64(&st, "last_detect_us"),
            field_u64(&st, "last_recover_us"),
            verified_ms,
        );
        trend.maybe_sample(ordinal as u64, &sess);
        current_epoch = epoch_after;
        current_pid = worker_pid;
    }
    let final_status = sess.status();
    finish_session(court, counts, &baseline, &final_status, trend, "static");
    sess.quit();
}

// ---------------------------------------------------------------------------
// Court 2: continuous single-client updates around each kill/recovery.
// ---------------------------------------------------------------------------

fn run_continuous_court(range: Range<u64>, deadline: &Deadline, court: &mut CourtStats) {
    if range.is_empty() || deadline.expired() {
        return;
    }
    let len = range_len(&range);
    let mut sess = SessionProc::launch(1000, 3000, None);
    wait_running_epoch(&sess, 1, "continuous initial running");
    let baseline = sess.status();
    let mut counts = Counts::default();
    let mut oracle = Oracle::new();
    let mut client = FixtureClient::connect(&sess.socket_path).expect("continuous client");
    counts.accepted_connections += 1;
    let initial = commit_and_verify(
        &sess,
        &mut client,
        &mut oracle,
        1,
        OutSpec {
            epoch: 1,
            frame: Some(1),
        },
        &mut counts,
        "continuous initial commit",
    );
    let ids_status = sess.status();
    let conn_ids = field(&ids_status, "active_connection_ids").to_string();
    let mut current_epoch = 1u64;
    let initial_pid = field_u64(&baseline, "worker_pid") as u32;
    assert_eq!(initial.pid, initial_pid, "continuous initial pid");
    let mut current_pid = initial_pid;
    let mut frame = 1u32;
    let mut trend = TrendCollector::new(len);

    for (ordinal, global_index) in range.enumerate() {
        if deadline.expired() {
            break;
        }
        let mut rng = SplitMix64(seed_for(Court::Continuous, global_index));
        let _ = rng.next();
        frame += 1;
        commit_and_verify(
            &sess,
            &mut client,
            &mut oracle,
            frame,
            OutSpec {
                epoch: current_epoch,
                frame: Some(frame),
            },
            &mut counts,
            "continuous before kill",
        );
        overwrite_backing(&client, frame, &mut counts, "continuous overwrite");
        counts.spawns += 1;
        counts.restarts += 1;
        let t0 = Instant::now();
        kill_pid(current_pid);
        let epoch_after = current_epoch + 1;
        let st = wait_running_epoch(&sess, epoch_after, "continuous recovery");
        let header = verify_output_exact(
            &sess,
            &mut oracle,
            OutSpec {
                epoch: epoch_after,
                frame: Some(frame),
            },
            &mut counts,
            "continuous recovery",
        );
        let worker_pid = field_u64(&st, "worker_pid") as u32;
        assert_ne!(worker_pid, current_pid, "continuous pid unchanged");
        assert_eq!(header.pid, worker_pid, "continuous recovered output pid");
        let verified_ms = t0.elapsed().as_millis() as u64;
        assert_stable_fields(&st, &counts, 1, &conn_ids, 1, "continuous recovery");
        court.observe_status(&st, false);
        court.record_recovery(
            field_u64(&st, "last_detect_us"),
            field_u64(&st, "last_recover_us"),
            verified_ms,
        );
        trend.maybe_sample(ordinal as u64, &sess);
        current_epoch = epoch_after;
        current_pid = worker_pid;
    }
    let final_status = sess.status();
    finish_session(court, counts, &baseline, &final_status, trend, "continuous");
    sess.quit();
}

// ---------------------------------------------------------------------------
// Court 3: concurrent multi-client updates.
// ---------------------------------------------------------------------------

fn run_multi_court(range: Range<u64>, deadline: &Deadline, court: &mut CourtStats) {
    if range.is_empty() || deadline.expired() {
        return;
    }
    let len = range_len(&range);
    let mut sess = SessionProc::launch(1000, 3000, None);
    wait_running_epoch(&sess, 1, "multi initial running");
    let baseline = sess.status();
    let mut counts = Counts::default();
    let mut oracle = Oracle::new();
    let mut bottom = FixtureClient::connect(&sess.socket_path).expect("multi bottom");
    let mut top = FixtureClient::connect(&sess.socket_path).expect("multi top");
    counts.accepted_connections += 2;
    let mut bottom_frame = 1u32;
    let mut top_frame = 1_000_000u32;
    commit_and_verify(
        &sess,
        &mut bottom,
        &mut oracle,
        bottom_frame,
        OutSpec {
            epoch: 1,
            frame: Some(bottom_frame),
        },
        &mut counts,
        "multi bottom initial",
    );
    commit_and_verify(
        &sess,
        &mut top,
        &mut oracle,
        top_frame,
        OutSpec {
            epoch: 1,
            frame: Some(top_frame),
        },
        &mut counts,
        "multi top initial",
    );
    let ids_status = sess.status();
    let conn_ids = field(&ids_status, "active_connection_ids").to_string();
    let mut current_epoch = 1u64;
    let mut current_pid = field_u64(&baseline, "worker_pid") as u32;
    let mut trend = TrendCollector::new(len);

    for (ordinal, global_index) in range.enumerate() {
        if deadline.expired() {
            break;
        }
        let mut rng = SplitMix64(seed_for(Court::Multi, global_index));
        let first_is_bottom = (rng.next() & 1) == 0;
        if first_is_bottom {
            bottom_frame += 1;
            commit_and_verify(
                &sess,
                &mut bottom,
                &mut oracle,
                bottom_frame,
                OutSpec {
                    epoch: current_epoch,
                    frame: Some(top_frame),
                },
                &mut counts,
                "multi hidden bottom before kill",
            );
            overwrite_backing(&bottom, bottom_frame, &mut counts, "multi bottom overwrite");
        } else {
            top_frame += 1;
            commit_and_verify(
                &sess,
                &mut top,
                &mut oracle,
                top_frame,
                OutSpec {
                    epoch: current_epoch,
                    frame: Some(top_frame),
                },
                &mut counts,
                "multi visible top before kill",
            );
            overwrite_backing(&top, top_frame, &mut counts, "multi top overwrite");
        }

        counts.spawns += 1;
        counts.restarts += 1;
        let t0 = Instant::now();
        kill_pid(current_pid);
        let epoch_after = current_epoch + 1;
        let st = wait_running_epoch(&sess, epoch_after, "multi recovery");
        let header = verify_output_exact(
            &sess,
            &mut oracle,
            OutSpec {
                epoch: epoch_after,
                frame: Some(top_frame),
            },
            &mut counts,
            "multi recovery",
        );
        let worker_pid = field_u64(&st, "worker_pid") as u32;
        assert_ne!(worker_pid, current_pid, "multi pid unchanged");
        assert_eq!(header.pid, worker_pid, "multi recovered output pid");
        let verified_ms = t0.elapsed().as_millis() as u64;
        assert_stable_fields(&st, &counts, 2, &conn_ids, 2, "multi recovery");
        court.observe_status(&st, false);
        let detect = field_u64(&st, "last_detect_us");
        let recover = field_u64(&st, "last_recover_us");

        let second_is_bottom = first_is_bottom;
        if second_is_bottom {
            bottom_frame += 1;
            commit_and_verify(
                &sess,
                &mut bottom,
                &mut oracle,
                bottom_frame,
                OutSpec {
                    epoch: epoch_after,
                    frame: Some(top_frame),
                },
                &mut counts,
                "multi hidden bottom after recovery",
            );
            overwrite_backing(
                &bottom,
                bottom_frame,
                &mut counts,
                "multi bottom post-recovery overwrite",
            );
        } else {
            top_frame += 1;
            commit_and_verify(
                &sess,
                &mut top,
                &mut oracle,
                top_frame,
                OutSpec {
                    epoch: epoch_after,
                    frame: Some(top_frame),
                },
                &mut counts,
                "multi visible top after recovery",
            );
            overwrite_backing(
                &top,
                top_frame,
                &mut counts,
                "multi top post-recovery overwrite",
            );
        }
        let st2 = sess.status();
        assert_stable_fields(&st2, &counts, 2, &conn_ids, 2, "multi post update");
        court.record_recovery(detect, recover, verified_ms);
        trend.maybe_sample(ordinal as u64, &sess);
        current_epoch = epoch_after;
        current_pid = worker_pid;
    }
    let final_status = sess.status();
    finish_session(court, counts, &baseline, &final_status, trend, "multi");
    sess.quit();
}

// ---------------------------------------------------------------------------
// Court 4: retired-worker resume and arena slot reuse/quarantine.
// ---------------------------------------------------------------------------

fn run_retired_arena_court(range: Range<u64>, deadline: &Deadline, court: &mut CourtStats) {
    if range.is_empty() || deadline.expired() {
        return;
    }
    const STALL_MS: u64 = 12;
    const RETIRE_GRACE_MS: u64 = 1500;
    const BUDGET_BYTES: u64 = 320_000;
    let len = range_len(&range);
    let mut sess = SessionProc::launch_arena_with_budget(STALL_MS, RETIRE_GRACE_MS, BUDGET_BYTES);
    wait_running_epoch(&sess, 1, "retired initial running");
    let baseline = sess.status();
    let arena_bytes = field_u64(&baseline, "arena_bytes");
    assert_eq!(
        arena_bytes, RETIRED_ARENA_BYTES,
        "retired arena capacity changed"
    );
    let mut counts = Counts::default();
    let mut oracle = Oracle::new();
    let mut client = FixtureClient::connect(&sess.socket_path).expect("retired client");
    counts.accepted_connections += 1;
    let initial = commit_and_verify(
        &sess,
        &mut client,
        &mut oracle,
        1,
        OutSpec {
            epoch: 1,
            frame: Some(1),
        },
        &mut counts,
        "retired initial commit",
    );
    let ids_status = sess.status();
    let conn_ids = field(&ids_status, "active_connection_ids").to_string();
    let mut current_epoch = 1u64;
    let mut current_pid = field_u64(&baseline, "worker_pid") as u32;
    assert_eq!(initial.pid, current_pid, "retired initial pid");
    let mut frame = 1u32;
    let completed_before = court.completed;
    let mut trend = TrendCollector::new(len);

    for (ordinal, global_index) in range.enumerate() {
        if deadline.expired() {
            break;
        }
        let mut rng = SplitMix64(seed_for(Court::RetiredArena, global_index));
        let _ = rng.next();
        // Arm the replacement with stale_exit so the paused worker emits a
        // stale completion and exits when resumed (no retire-grace sleep).
        sess.arm_fault("before_completion_stale_exit");
        let t0 = Instant::now();
        counts.spawns += 1;
        counts.restarts += 1;
        kill_pid(current_pid);
        let paused_epoch = current_epoch + 1;
        let st_e1 = wait_running_epoch(&sess, paused_epoch, "retired stale_exit arm running");
        let paused_pid = field_u64(&st_e1, "worker_pid") as u32;
        assert_ne!(paused_pid, current_pid, "retired paused worker pid");
        let initial_restore = verify_output_exact(
            &sess,
            &mut oracle,
            OutSpec {
                epoch: paused_epoch,
                frame: Some(frame),
            },
            &mut counts,
            "retired arm restore",
        );
        assert_eq!(initial_restore.pid, paused_pid, "retired arm output pid");

        frame += 1;
        let new_frame = frame;
        let before_release = client.released_count();
        let seq = client
            .begin_frame(new_frame)
            .expect("retired stale_exit begin frame");
        client
            .wait_released(before_release + 1, T)
            .expect("retired stale_exit release");
        assert_eq!(client.released_count(), before_release + 1);
        let marker = wait_marker_for_epoch(&sess, paused_epoch, "retired stale_exit marker");
        let paused_output = verify_output_exact(
            &sess,
            &mut oracle,
            OutSpec {
                epoch: paused_epoch,
                frame: Some(new_frame),
            },
            &mut counts,
            "retired paused output",
        );
        assert_eq!(paused_output.pid, paused_pid, "retired paused output pid");
        overwrite_backing(&client, new_frame, &mut counts, "retired overwrite");
        let stale_before = counts.stale;

        // Stall deadline retires epoch paused_epoch alive and starts epoch+2.
        counts.spawns += 1;
        counts.restarts += 1;
        let replacement_epoch = paused_epoch + 1;
        let st = wait_running_epoch(&sess, replacement_epoch, "retired replacement running");
        assert_eq!(
            field_u64(&st, "retired_workers"),
            1,
            "retired worker not quarantined alive"
        );
        let replacement_pid = field_u64(&st, "worker_pid") as u32;
        assert_ne!(replacement_pid, paused_pid, "retired replacement pid");
        let allocations_start = field_u64(&st, "arena_allocations");
        let header = verify_output_exact(
            &sess,
            &mut oracle,
            OutSpec {
                epoch: replacement_epoch,
                frame: Some(new_frame),
            },
            &mut counts,
            "retired replacement restore",
        );
        assert_eq!(
            header.pid, replacement_pid,
            "retired replacement output pid"
        );
        wait_callback_once(
            &mut client,
            seq,
            "retired stale_exit callback after restore",
        );
        counts.commits += 1;
        counts.callbacks += 1;
        counts.releases += 1;

        // Three pressure commits replace snapshots while the retired reader
        // lives; its held slots must stay quarantined and reuse must proceed.
        for _ in 0..3 {
            frame += 1;
            commit_and_verify(
                &sess,
                &mut client,
                &mut oracle,
                frame,
                OutSpec {
                    epoch: replacement_epoch,
                    frame: Some(frame),
                },
                &mut counts,
                "retired pressure commit",
            );
        }
        let pressure = sess.status();
        assert_eq!(field_u64(&pressure, "retired_workers"), 1);
        assert_eq!(field_u64(&pressure, "snapshots"), 1);
        assert_eq!(
            field_u64(&pressure, "arena_retiring_slots"),
            2,
            "retired reader slots not quarantined"
        );
        assert_eq!(
            field_u64(&pressure, "arena_free_bytes"),
            arena_bytes - 3 * ARENA_SLOT_BYTES,
            "arena free bytes while retired worker lives"
        );
        assert!(
            field_u64(&pressure, "reader_epoch_entries") <= 4,
            "reader epochs unbounded while retired: {}",
            field_u64(&pressure, "reader_epoch_entries")
        );
        assert!(
            field_u64(&pressure, "arena_allocations") >= allocations_start + 3,
            "arena allocations did not grow under pressure"
        );
        court.observe_status(&pressure, true);

        // Let the retired worker resume: it emits a stale completion, exits and
        // is reaped; published output stays on the replacement generation.
        release_marker(&marker);
        let stale_status = fast_wait_status(&sess, "retired stale completion rejected", T, |s| {
            field_u64(s, "stale_rejected") > stale_before
        });
        assert_eq!(
            field_u64(&stale_status, "stale_rejected"),
            stale_before + 1,
            "retired stale completion delta"
        );
        counts.stale += 1;

        let reaped = fast_wait_status(&sess, "retired worker reaped and slot reclaimed", T, |s| {
            field_u64(s, "retired_workers") == 0 && field_u64(s, "arena_retiring_slots") == 0
        });
        assert_eq!(
            field_u64(&reaped, "arena_free_bytes"),
            arena_bytes - ARENA_SLOT_BYTES,
            "arena free bytes after retired reap"
        );
        assert!(
            field_u64(&reaped, "reader_epoch_entries") <= 2,
            "reader epochs after reap: {}",
            field_u64(&reaped, "reader_epoch_entries")
        );
        let after_stale = verify_output_exact(
            &sess,
            &mut oracle,
            OutSpec {
                epoch: replacement_epoch,
                frame: Some(frame),
            },
            &mut counts,
            "retired output after stale resume",
        );
        let after_pid = field_u64(&reaped, "worker_pid") as u32;
        assert_eq!(after_stale.epoch, replacement_epoch);
        assert_eq!(
            after_stale.pid, after_pid,
            "retired stale corrupted output pid"
        );
        assert_eq!(
            after_pid, replacement_pid,
            "replacement worker changed after stale resume"
        );
        court.observe_status(&reaped, true);

        // Distinct future frame over the original connection after reclaim.
        frame += 1;
        commit_and_verify(
            &sess,
            &mut client,
            &mut oracle,
            frame,
            OutSpec {
                epoch: replacement_epoch,
                frame: Some(frame),
            },
            &mut counts,
            "retired post-reap commit",
        );
        let final_iter = sess.status();
        assert_stable_fields(
            &final_iter,
            &counts,
            1,
            &conn_ids,
            1,
            "retired iteration end",
        );
        assert_arena_stable(
            &final_iter,
            arena_bytes,
            arena_bytes - ARENA_SLOT_BYTES,
            2,
            "retired iteration end",
        );
        court.record_recovery(
            field_u64(&reaped, "last_detect_us"),
            field_u64(&reaped, "last_recover_us"),
            t0.elapsed().as_millis() as u64,
        );
        trend.maybe_sample(ordinal as u64, &sess);
        current_epoch = replacement_epoch;
        current_pid = replacement_pid;
    }

    let final_status = sess.status();
    let completed_local = court.completed.saturating_sub(completed_before);
    let quarantine_reclaims = delta(&baseline, &final_status, "arena_quarantine_reclaims");
    let arena_reuses = delta(&baseline, &final_status, "arena_reuses");
    assert!(
        quarantine_reclaims >= completed_local,
        "retired quarantine reclaims {quarantine_reclaims} < completed {completed_local}"
    );
    assert!(
        arena_reuses >= completed_local,
        "arena slot reuse {arena_reuses} < completed {completed_local}"
    );
    finish_session(
        court,
        counts,
        &baseline,
        &final_status,
        trend,
        "retired_arena",
    );
    sess.quit();
}

// ---------------------------------------------------------------------------
// Court 5: IPC backpressure and saturation (arena transport + persistent
// recv_pause fault). One long-lived PipelinedClient; 65 commits per recovery
// (> MAX_IN_FLIGHT = 64), queued arena references pin slots until the paused
// worker is killed and the replacement restores the latest accepted frame.
// ---------------------------------------------------------------------------

fn poll_pipelined_one(client: &PipelinedClient, timeout: Duration) -> Result<bool, String> {
    let ts = Timespec {
        tv_sec: timeout.as_secs() as i64,
        tv_nsec: timeout.subsec_nanos() as i64,
    };
    let mut pfds = [PollFd::new(
        client.connection(),
        PollFlags::IN | PollFlags::HUP | PollFlags::ERR,
    )];
    let ready = poll(&mut pfds, Some(&ts)).map_err(|e| format!("poll: {e}"))?;
    if ready == 0 {
        return Ok(false);
    }
    Ok(pfds[0]
        .revents()
        .intersects(PollFlags::IN | PollFlags::HUP | PollFlags::ERR))
}

fn run_backpressure_court(range: Range<u64>, deadline: &Deadline, court: &mut CourtStats) {
    if range.is_empty() || deadline.expired() {
        return;
    }
    let len = range_len(&range);
    let mut sess =
        SessionProc::launch_with_transport_and_worker_fault(5000, 3000, "arena", "recv_pause");
    wait_running_epoch(&sess, 1, "backpressure initial running");
    let baseline = sess.status();
    let arena_bytes = field_u64(&baseline, "arena_bytes");
    assert!(arena_bytes > 0, "backpressure arena missing");
    let mut counts = Counts::default();
    let mut oracle = Oracle::new();
    let mut client = PipelinedClient::connect(&sess.socket_path, 4).expect("backpressure client");
    counts.accepted_connections += 1;
    let initial_hdr = verify_output_exact(
        &sess,
        &mut oracle,
        OutSpec {
            epoch: 1,
            frame: None,
        },
        &mut counts,
        "backpressure initial empty output",
    );
    let initial_pid = field_u64(&baseline, "worker_pid") as u32;
    assert_eq!(initial_hdr.pid, initial_pid, "backpressure initial pid");
    let ids_status = sess.status();
    let conn_ids = field(&ids_status, "active_connection_ids").to_string();
    let mut marker_path = PathBuf::from(field(&baseline, "fault_marker"));
    assert!(
        marker_path != Path::new("-"),
        "backpressure persistent fault marker path missing"
    );

    let mut current_epoch = 1u64;
    let mut current_pid = initial_pid;
    let mut current_frame: Option<u32> = None;
    let mut trend = TrendCollector::new(len);

    for (ordinal, global_index) in range.enumerate() {
        if deadline.expired() {
            break;
        }
        let mut rng = SplitMix64(seed_for(Court::Backpressure, global_index));
        let _ = rng.next();
        let pre_hdr = verify_output_exact(
            &sess,
            &mut oracle,
            OutSpec {
                epoch: current_epoch,
                frame: current_frame,
            },
            &mut counts,
            "backpressure pre-saturation output",
        );
        assert_eq!(pre_hdr.pid, current_pid, "backpressure pre pid");

        let base_frame = 1u32 + (ordinal as u32) * (BACKPRESSURE_ATTEMPTS as u32);
        let frames: Vec<u32> = (0..BACKPRESSURE_ATTEMPTS)
            .map(|i| base_frame + i as u32)
            .collect();
        let start_submitted = client.submitted_frames();
        let start_release = client.release_total();
        let mut idx = 0usize;
        let mut next_checkpoint = 16usize;
        let mut max_in_flight = 0u64;
        let mut max_outbound = 0u64;
        let submit_deadline = Instant::now() + T;
        while idx < BACKPRESSURE_ATTEMPTS {
            client
                .dispatch_pending_and_absorb()
                .expect("backpressure dispatch during submit");
            if client.has_free_buffer() {
                client.submit(frames[idx]).expect("backpressure submit");
                idx += 1;
                if idx >= next_checkpoint || idx == BACKPRESSURE_ATTEMPTS {
                    let st = sess.status();
                    let inflight = field_u64(&st, "in_flight");
                    assert!(
                        inflight <= 64,
                        "backpressure in_flight {inflight} > 64 at idx {idx}"
                    );
                    max_in_flight = max_in_flight.max(inflight);
                    let queued = field_u64(&st, "outbound_queued");
                    let peak = field_u64(&st, "outbound_peak");
                    assert!(
                        queued <= 64,
                        "backpressure outbound queue {queued} > 64 at idx {idx}"
                    );
                    assert!(
                        peak <= 64,
                        "backpressure outbound peak {peak} > 64 at idx {idx}"
                    );
                    max_outbound = max_outbound.max(peak);
                    assert_eq!(
                        field_u64(&st, "workers_spawned"),
                        1 + counts.spawns,
                        "backpressure worker restarted during saturation"
                    );
                    assert_eq!(
                        field_u64(&st, "restarts"),
                        counts.restarts,
                        "backpressure restart counter during saturation"
                    );
                    assert_eq!(
                        field_u64(&st, "epoch"),
                        current_epoch,
                        "backpressure epoch changed during saturation"
                    );
                    assert_eq!(
                        field_u64(&st, "worker_pid"),
                        u64::from(current_pid),
                        "backpressure worker pid changed during saturation"
                    );
                    next_checkpoint += 16;
                }
            } else {
                if Instant::now() >= submit_deadline {
                    panic!(
                        "backpressure submit timeout at idx {idx}; submitted_delta={}",
                        client.submitted_frames() - start_submitted
                    );
                }
                if poll_pipelined_one(&client, Duration::from_millis(20))
                    .expect("backpressure submit poll")
                {
                    client.read_now().expect("backpressure submit read");
                }
            }
        }

        let release_deadline = Instant::now() + T;
        loop {
            client
                .dispatch_pending_and_absorb()
                .expect("backpressure dispatch wait releases");
            let submitted = client.submitted_frames() - start_submitted;
            let released = client.release_total() - start_release;
            if submitted == BACKPRESSURE_ATTEMPTS as u64
                && released == BACKPRESSURE_ATTEMPTS as u64
                && client.pending_callbacks() == 64
            {
                break;
            }
            if Instant::now() >= release_deadline {
                panic!(
                    "backpressure release timeout: submitted_delta={submitted} released_delta={released} pending_callbacks={}",
                    client.pending_callbacks()
                );
            }
            if poll_pipelined_one(&client, Duration::from_millis(20))
                .expect("backpressure release poll")
            {
                client.read_now().expect("backpressure release read");
            }
        }

        let saturation = sess.status();
        let retiring = u64::from(current_frame.is_some());
        let occupied = 64 + retiring;
        assert_eq!(
            field_u64(&saturation, "in_flight"),
            64,
            "backpressure expected MAX_IN_FLIGHT"
        );
        assert_eq!(
            field_u64(&saturation, "pending_callbacks"),
            64,
            "backpressure pending callbacks at saturation"
        );
        assert_eq!(
            field_u64(&saturation, "rejected_commits"),
            counts.rejected + 1,
            "backpressure rejected commit count"
        );
        assert_eq!(
            field_u64(&saturation, "commits"),
            counts.commits + 64,
            "backpressure accepted commit count"
        );
        assert_eq!(
            field_u64(&saturation, "snapshots"),
            64,
            "backpressure live snapshots at saturation"
        );
        assert_eq!(
            field_u64(&saturation, "arena_retiring_slots"),
            retiring,
            "backpressure retiring slots at saturation"
        );
        assert_eq!(
            field_u64(&saturation, "arena_free_bytes"),
            arena_bytes - occupied * ARENA_SLOT_BYTES,
            "backpressure arena occupancy at saturation"
        );
        assert_eq!(
            field_u64(&saturation, "arena_allocations"),
            65 * (ordinal as u64 + 1),
            "backpressure arena allocations at saturation"
        );
        assert!(
            field_u64(&saturation, "reader_epoch_entries") <= 65,
            "backpressure reader epochs at saturation: {}",
            field_u64(&saturation, "reader_epoch_entries")
        );
        assert_eq!(
            field_u64(&saturation, "ipc_fds_passed"),
            0,
            "backpressure arena passed per-frame fd"
        );
        assert_eq!(
            field_u64(&saturation, "workers_spawned"),
            1 + counts.spawns,
            "backpressure worker restarted solely from backpressure"
        );
        assert_eq!(
            field_u64(&saturation, "restarts"),
            counts.restarts,
            "backpressure restarts solely from backpressure"
        );
        assert_eq!(
            field_u64(&saturation, "accepted_connections"),
            counts.accepted_connections
        );
        assert_eq!(field_u64(&saturation, "active_connections"), 1);
        assert_eq!(field(&saturation, "active_connection_ids"), conn_ids);
        max_outbound = max_outbound.max(field_u64(&saturation, "outbound_peak"));
        court.observe_status(&saturation, true);
        counts.commits += 64;
        counts.rejected += 1;

        wait_file_exists(&marker_path, "backpressure recv_pause marker");
        let last_accepted = frames[63];
        counts.spawns += 1;
        counts.restarts += 1;
        let t0 = Instant::now();
        kill_pid(current_pid);
        let next_epoch = current_epoch + 1;
        let st = wait_running_epoch(&sess, next_epoch, "backpressure recovery");
        let header = verify_output_exact(
            &sess,
            &mut oracle,
            OutSpec {
                epoch: next_epoch,
                frame: Some(last_accepted),
            },
            &mut counts,
            "backpressure recovery",
        );
        let worker_pid = field_u64(&st, "worker_pid") as u32;
        assert_ne!(worker_pid, current_pid, "backpressure pid unchanged");
        assert_eq!(header.pid, worker_pid, "backpressure recovered output pid");
        let verified_ms = t0.elapsed().as_millis() as u64;
        assert_stable_fields(&st, &counts, 1, &conn_ids, 1, "backpressure recovery");
        assert_arena_stable(
            &st,
            arena_bytes,
            arena_bytes - ARENA_SLOT_BYTES,
            2,
            "backpressure recovery",
        );
        court.observe_status(&st, true);

        let callback_deadline = Instant::now() + T;
        loop {
            client
                .dispatch_pending_and_absorb()
                .expect("backpressure dispatch callbacks");
            let released = client.release_total() - start_release;
            if client.pending_callbacks() == 0
                && released == BACKPRESSURE_ATTEMPTS as u64
                && client.submitted_frames() - start_submitted == BACKPRESSURE_ATTEMPTS as u64
            {
                break;
            }
            if Instant::now() >= callback_deadline {
                panic!(
                    "backpressure callback timeout: pending={} released_delta={}",
                    client.pending_callbacks(),
                    released
                );
            }
            if poll_pipelined_one(&client, Duration::from_millis(20))
                .expect("backpressure callback poll")
            {
                client.read_now().expect("backpressure callback read");
            }
        }
        for seq in start_submitted..start_submitted + BACKPRESSURE_ATTEMPTS as u64 {
            assert_eq!(
                client.callback_count(seq),
                1,
                "backpressure callback count for seq {seq}"
            );
        }
        assert!(
            client.releases_complete(),
            "backpressure releases incomplete after recovery"
        );
        assert!(
            !client.has_in_use_buffers(),
            "backpressure buffers still in use"
        );
        counts.callbacks += BACKPRESSURE_ATTEMPTS as u64;
        counts.releases += BACKPRESSURE_ATTEMPTS as u64;

        let marker_new = field(&st, "fault_marker");
        assert!(
            marker_new != "-",
            "backpressure replacement marker path missing"
        );
        marker_path = PathBuf::from(marker_new);
        court.record_recovery(
            field_u64(&st, "last_detect_us"),
            field_u64(&st, "last_recover_us"),
            verified_ms,
        );
        assert!(
            max_in_flight <= 64 && max_outbound <= 64,
            "backpressure bounded peaks: in_flight={max_in_flight} outbound={max_outbound}"
        );
        trend.maybe_sample(ordinal as u64, &sess);
        current_frame = Some(last_accepted);
        current_epoch = next_epoch;
        current_pid = worker_pid;
    }

    let final_status = sess.status();
    assert!(
        client.callback_counts_all_one(),
        "backpressure cumulative duplicate callbacks"
    );
    assert!(
        client.all_callbacks_once(),
        "backpressure cumulative callbacks not exactly once"
    );
    assert!(
        client.releases_complete(),
        "backpressure cumulative releases incomplete"
    );
    finish_session(
        court,
        counts,
        &baseline,
        &final_status,
        trend,
        "backpressure",
    );
    sess.quit();
}

// ---------------------------------------------------------------------------
// Court 6: output-establishment failures across create/invalidate/publish.
// One long-lived session per stage per shard using --fault-output-rotate
// STAGE:COUNT. The authority refuses to spawn the epoch whose output could not
// be established, then retries the next epoch after the existing 25 ms
// second-attempt backoff. No production backoff knob is changed.
// ---------------------------------------------------------------------------

fn run_output_fault_court(range: Range<u64>, deadline: &Deadline, court: &mut CourtStats) {
    if range.is_empty() || deadline.expired() {
        return;
    }
    let stages = ["create", "invalidate", "publish"];
    let len = range_len(&range);
    let mut sess = SessionProc::launch(1500, 2000, None);
    wait_running_epoch(&sess, 1, "output initial running");
    let baseline = sess.status();
    let mut counts = Counts::default();
    let mut oracle = Oracle::new();
    let mut client = FixtureClient::connect(&sess.socket_path).expect("output client");
    counts.accepted_connections += 1;
    let mut frame = 1u32;
    let initial = commit_and_verify(
        &sess,
        &mut client,
        &mut oracle,
        frame,
        OutSpec {
            epoch: 1,
            frame: Some(frame),
        },
        &mut counts,
        "output initial commit",
    );
    let ids_status = sess.status();
    let conn_ids = field(&ids_status, "active_connection_ids").to_string();
    let mut current_epoch = 1u64;
    let mut current_pid = field_u64(&baseline, "worker_pid") as u32;
    assert_eq!(initial.pid, current_pid, "output initial pid");
    let mut trend = TrendCollector::new(len);

    for (ordinal, global_index) in range.enumerate() {
        if deadline.expired() {
            break;
        }
        let stage = stages[(global_index % 3) as usize];
        let armed = sess.ctl(&format!("arm-output-fault {stage}"));
        assert!(
            armed.starts_with("ok"),
            "arm-output-fault {stage} failed: {armed}"
        );
        let refused_epoch = current_epoch + 1;
        let retry_epoch = refused_epoch + 1;
        counts.spawns += 1;
        counts.restarts += 2;
        counts.spawn_refusals += 1;
        counts.output_failures += 1;
        let needle = format!("refusing to spawn worker epoch {refused_epoch}");
        let t0 = Instant::now();
        kill_pid(current_pid);
        let refused = fast_wait_status(&sess, "output spawn refusal", T, |s| {
            field(s, "phase") == "recovering"
                && field_u64(s, "epoch") == retry_epoch
                && field_u64(s, "spawn_refusals") == counts.spawn_refusals
                && field_u64(s, "output_failures") == counts.output_failures
                && field_u64(s, "worker_pid") == 0
                && field(s, "last_worker_error").contains(&needle)
                && field(s, "last_worker_error").contains("no output established for that epoch")
        });
        assert_eq!(
            field_u64(&refused, "output_epoch"),
            retry_epoch,
            "output retry epoch established"
        );
        assert_eq!(
            field_u64(&refused, "workers_spawned"),
            counts.spawns,
            "output refused epoch spawned a worker"
        );
        assert_eq!(
            field_u64(&refused, "restarts"),
            counts.restarts,
            "output refusal restart count"
        );
        let st = wait_running_epoch(&sess, retry_epoch, "output recovery");
        let header = verify_output_exact(
            &sess,
            &mut oracle,
            OutSpec {
                epoch: retry_epoch,
                frame: Some(frame),
            },
            &mut counts,
            "output recovery",
        );
        let worker_pid = field_u64(&st, "worker_pid") as u32;
        assert_ne!(worker_pid, current_pid, "output worker pid unchanged");
        assert_eq!(header.pid, worker_pid, "output recovered pid");
        let verified_ms = t0.elapsed().as_millis() as u64;
        assert_stable_fields(&st, &counts, 1, &conn_ids, 1, "output recovery");
        assert_eq!(
            field_u64(&st, "output_epoch"),
            retry_epoch,
            "output_epoch after recovery"
        );
        court.observe_status(&st, false);
        frame += 1;
        commit_and_verify(
            &sess,
            &mut client,
            &mut oracle,
            frame,
            OutSpec {
                epoch: retry_epoch,
                frame: Some(frame),
            },
            &mut counts,
            "output post-recovery commit",
        );
        overwrite_backing(&client, frame, &mut counts, "output overwrite");
        let st2 = sess.status();
        assert_stable_fields(&st2, &counts, 1, &conn_ids, 1, "output post commit");
        court.record_recovery(
            field_u64(&st, "last_detect_us"),
            field_u64(&st, "last_recover_us"),
            verified_ms,
        );
        trend.maybe_sample(ordinal as u64, &sess);
        current_epoch = retry_epoch;
        current_pid = worker_pid;
    }
    let final_status = sess.status();
    finish_session(court, counts, &baseline, &final_status, trend, "output");
    sess.quit();
}

// ---------------------------------------------------------------------------
// Court 7: mixed adversarial transitions (copy and arena sessions per shard).
// Each deterministic scenario completes exactly one counted recovery (a
// verified restoration after the scenario's worker-failure trigger) plus any
// boundary/fault transitions listed below. Expected spawn/restart deltas are
// asserted per scenario and recorded in the receipt.
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
enum MixedKind {
    IdleKill,
    DuplicateCompletion,
    StaleEpochCompletion,
    StaleSeqCompletion,
    StaleExitRecovery,
    RecvPauseKill,
    AfterImportPauseKill,
    BeforeCompletionPauseKill,
    AfterCompletionPauseKill,
    BeforeReadySecondaryDisconnect,
    RestorePauseCommit,
    RestorePauseRemove,
    SecondaryClientUpdate,
}

const MIXED_KINDS: [MixedKind; 13] = [
    MixedKind::IdleKill,
    MixedKind::DuplicateCompletion,
    MixedKind::StaleEpochCompletion,
    MixedKind::StaleSeqCompletion,
    MixedKind::StaleExitRecovery,
    MixedKind::RecvPauseKill,
    MixedKind::AfterImportPauseKill,
    MixedKind::BeforeCompletionPauseKill,
    MixedKind::AfterCompletionPauseKill,
    MixedKind::BeforeReadySecondaryDisconnect,
    MixedKind::RestorePauseCommit,
    MixedKind::RestorePauseRemove,
    MixedKind::SecondaryClientUpdate,
];

fn mixed_kind(mut rng: SplitMix64) -> MixedKind {
    MIXED_KINDS[(rng.next() % MIXED_KINDS.len() as u64) as usize]
}

fn arm_and_replace_running(
    sess: &SessionProc,
    counts: &mut Counts,
    epoch: u64,
    pid: u32,
    fault: &str,
    what: &str,
) -> (u64, u32, BTreeMap<String, String>) {
    sess.arm_fault(fault);
    counts.spawns += 1;
    counts.restarts += 1;
    kill_pid(pid);
    let next = epoch + 1;
    let st = wait_running_epoch(sess, next, what);
    let worker_pid = field_u64(&st, "worker_pid") as u32;
    assert_ne!(worker_pid, pid, "{what}: replacement worker pid");
    (next, worker_pid, st)
}

fn begin_and_wait_marker(
    sess: &SessionProc,
    client: &mut FixtureClient,
    frame: u32,
    what: &str,
) -> (u64, PathBuf) {
    let before_release = client.released_count();
    let seq = client
        .begin_frame(frame)
        .unwrap_or_else(|e| panic!("{what}: begin frame {frame}: {e}"));
    client
        .wait_released(before_release + 1, T)
        .unwrap_or_else(|e| panic!("{what}: release after seq {seq}: {e}"));
    assert_eq!(
        client.released_count(),
        before_release + 1,
        "{what}: release count"
    );
    let marker = wait_marker_path(sess, what);
    (seq, marker)
}

fn wait_callback_once(client: &mut FixtureClient, seq: u64, what: &str) {
    client
        .wait_callback(seq, T)
        .unwrap_or_else(|e| panic!("{what}: callback seq {seq}: {e}"));
    assert_eq!(
        client.callback_count(seq),
        1,
        "{what}: callback count for seq {seq}"
    );
}

#[allow(clippy::too_many_arguments)]
fn finish_mixed_iteration(
    court: &mut CourtStats,
    sess: &SessionProc,
    counts: &Counts,
    primary_id: &str,
    arena: bool,
    arena_bytes: u64,
    expected_epoch: u64,
    expected_pid: u32,
    kill_ms: u64,
    what: &str,
    ordinal: u64,
    trend: &mut TrendCollector,
) {
    let st = fast_wait_status(sess, &format!("{what} quiescent"), T, |s| {
        field(s, "phase") == "running"
            && field_u64(s, "in_flight") == 0
            && field_u64(s, "pending_callbacks") == 0
            && field_u64(s, "pending_removes") == 0
            && field_u64(s, "retired_workers") == 0
    });
    assert_stable_fields(&st, counts, 1, primary_id, 1, what);
    assert_eq!(field_u64(&st, "epoch"), expected_epoch, "{what}: epoch");
    assert_eq!(
        field_u64(&st, "worker_pid"),
        u64::from(expected_pid),
        "{what}: worker_pid"
    );
    if arena {
        assert_arena_stable(&st, arena_bytes, arena_bytes - ARENA_SLOT_BYTES, 4, what);
    }
    court.observe_status(&st, arena);
    court.record_recovery(
        field_u64(&st, "last_detect_us"),
        field_u64(&st, "last_recover_us"),
        kill_ms,
    );
    trend.maybe_sample(ordinal, sess);
}

fn run_mixed_session(
    indices: &[u64],
    transport: &str,
    deadline: &Deadline,
    court: &mut CourtStats,
) {
    if indices.is_empty() || deadline.expired() {
        return;
    }
    let arena = transport == "arena";
    let mut sess = if arena {
        SessionProc::launch_with_transport_timing(2000, 3000, "arena")
    } else {
        SessionProc::launch(2000, 3000, None)
    };
    wait_running_epoch(&sess, 1, "mixed initial running");
    let baseline = sess.status();
    let arena_bytes = field_u64(&baseline, "arena_bytes");
    if arena {
        assert!(arena_bytes > 0, "mixed arena missing");
    }
    let mut counts = Counts::default();
    let mut oracle = Oracle::new();
    let mut primary = FixtureClient::connect(&sess.socket_path).expect("mixed primary");
    counts.accepted_connections += 1;
    let mut primary_frame = 1u32;
    let initial = commit_and_verify(
        &sess,
        &mut primary,
        &mut oracle,
        primary_frame,
        OutSpec {
            epoch: 1,
            frame: Some(primary_frame),
        },
        &mut counts,
        "mixed initial commit",
    );
    let ids_status = sess.status();
    let primary_id = field(&ids_status, "active_connection_ids").to_string();
    assert!(
        !primary_id.is_empty() && !primary_id.contains(','),
        "mixed primary connection id: {primary_id:?}"
    );
    let mut current_epoch = 1u64;
    let mut current_pid = field_u64(&baseline, "worker_pid") as u32;
    assert_eq!(initial.pid, current_pid, "mixed initial pid");
    let mut secondary_seq = 0u64;
    let mut trend = TrendCollector::new(indices.len() as u64);

    for (ordinal, global_index) in indices.iter().enumerate() {
        if deadline.expired() {
            break;
        }
        let kind = mixed_kind(SplitMix64(seed_for(Court::Mixed, *global_index)));
        let trigger = Instant::now();
        match kind {
            MixedKind::IdleKill => {
                overwrite_backing(&primary, primary_frame, &mut counts, "mixed idle overwrite");
                counts.spawns += 1;
                counts.restarts += 1;
                kill_pid(current_pid);
                let next = current_epoch + 1;
                let st = wait_running_epoch(&sess, next, "mixed idle recovery");
                let header = verify_output_exact(
                    &sess,
                    &mut oracle,
                    OutSpec {
                        epoch: next,
                        frame: Some(primary_frame),
                    },
                    &mut counts,
                    "mixed idle restore",
                );
                let worker_pid = field_u64(&st, "worker_pid") as u32;
                assert_ne!(worker_pid, current_pid, "mixed idle pid");
                assert_eq!(header.pid, worker_pid, "mixed idle output pid");
                current_epoch = next;
                current_pid = worker_pid;
                finish_mixed_iteration(
                    court,
                    &sess,
                    &counts,
                    &primary_id,
                    arena,
                    arena_bytes,
                    current_epoch,
                    current_pid,
                    trigger.elapsed().as_millis() as u64,
                    "mixed idle",
                    ordinal as u64,
                    &mut trend,
                );
            }
            MixedKind::DuplicateCompletion
            | MixedKind::StaleEpochCompletion
            | MixedKind::StaleSeqCompletion => {
                let (fault, stale_inc, dup_inc) = match kind {
                    MixedKind::DuplicateCompletion => ("before_completion_duplicate", 0, 1),
                    MixedKind::StaleEpochCompletion => ("before_completion_stale_epoch", 1, 0),
                    MixedKind::StaleSeqCompletion => ("before_completion_stale_seq", 0, 1),
                    _ => unreachable!(),
                };
                let (next, worker_pid, st) = arm_and_replace_running(
                    &sess,
                    &mut counts,
                    current_epoch,
                    current_pid,
                    fault,
                    "mixed completion fault arm",
                );
                let old_header = verify_output_exact(
                    &sess,
                    &mut oracle,
                    OutSpec {
                        epoch: next,
                        frame: Some(primary_frame),
                    },
                    &mut counts,
                    "mixed completion arm restore",
                );
                assert_eq!(old_header.pid, worker_pid, "mixed arm output pid");
                current_epoch = next;
                current_pid = worker_pid;
                let _ = st;
                primary_frame += 1;
                let (seq, marker) = begin_and_wait_marker(
                    &sess,
                    &mut primary,
                    primary_frame,
                    "mixed completion fault marker",
                );
                release_marker(&marker);
                wait_callback_once(&mut primary, seq, "mixed completion fault callback");
                verify_output_exact(
                    &sess,
                    &mut oracle,
                    OutSpec {
                        epoch: current_epoch,
                        frame: Some(primary_frame),
                    },
                    &mut counts,
                    "mixed completion fault output",
                );
                counts.commits += 1;
                counts.callbacks += 1;
                counts.releases += 1;
                counts.stale += stale_inc;
                counts.dups += dup_inc;
                let expected_stale = counts.stale;
                let expected_dups = counts.dups;
                fast_wait_status(&sess, "mixed completion fault counters", T, |s| {
                    field_u64(s, "stale_rejected") == expected_stale
                        && field_u64(s, "duplicates_ignored") == expected_dups
                        && field_u64(s, "in_flight") == 0
                        && field_u64(s, "pending_callbacks") == 0
                });
                overwrite_backing(
                    &primary,
                    primary_frame,
                    &mut counts,
                    "mixed completion overwrite",
                );
                finish_mixed_iteration(
                    court,
                    &sess,
                    &counts,
                    &primary_id,
                    arena,
                    arena_bytes,
                    current_epoch,
                    current_pid,
                    trigger.elapsed().as_millis() as u64,
                    "mixed completion fault",
                    ordinal as u64,
                    &mut trend,
                );
            }
            MixedKind::StaleExitRecovery => {
                let (next, worker_pid, st) = arm_and_replace_running(
                    &sess,
                    &mut counts,
                    current_epoch,
                    current_pid,
                    "before_completion_stale_exit",
                    "mixed stale_exit arm",
                );
                let old_header = verify_output_exact(
                    &sess,
                    &mut oracle,
                    OutSpec {
                        epoch: next,
                        frame: Some(primary_frame),
                    },
                    &mut counts,
                    "mixed stale_exit arm restore",
                );
                assert_eq!(old_header.pid, worker_pid, "mixed stale_exit arm pid");
                current_epoch = next;
                current_pid = worker_pid;
                let _ = st;
                primary_frame += 1;
                let (seq, marker) = begin_and_wait_marker(
                    &sess,
                    &mut primary,
                    primary_frame,
                    "mixed stale_exit marker",
                );
                release_marker(&marker);
                wait_callback_once(&mut primary, seq, "mixed stale_exit callback");
                counts.spawns += 1;
                counts.restarts += 1;
                let final_epoch = current_epoch + 1;
                let st2 = wait_running_epoch(&sess, final_epoch, "mixed stale_exit recovery");
                let final_header = verify_output_exact(
                    &sess,
                    &mut oracle,
                    OutSpec {
                        epoch: final_epoch,
                        frame: Some(primary_frame),
                    },
                    &mut counts,
                    "mixed stale_exit recovery",
                );
                let final_pid = field_u64(&st2, "worker_pid") as u32;
                assert_ne!(final_pid, current_pid, "mixed stale_exit final pid");
                assert_eq!(final_header.pid, final_pid, "mixed stale_exit output pid");
                counts.commits += 1;
                counts.callbacks += 1;
                counts.releases += 1;
                overwrite_backing(
                    &primary,
                    primary_frame,
                    &mut counts,
                    "mixed stale_exit overwrite",
                );
                current_epoch = final_epoch;
                current_pid = final_pid;
                finish_mixed_iteration(
                    court,
                    &sess,
                    &counts,
                    &primary_id,
                    arena,
                    arena_bytes,
                    current_epoch,
                    current_pid,
                    trigger.elapsed().as_millis() as u64,
                    "mixed stale_exit",
                    ordinal as u64,
                    &mut trend,
                );
            }
            MixedKind::RecvPauseKill
            | MixedKind::AfterImportPauseKill
            | MixedKind::BeforeCompletionPauseKill
            | MixedKind::AfterCompletionPauseKill => {
                let (fault, paused_new) = match kind {
                    MixedKind::RecvPauseKill => ("recv_pause", false),
                    MixedKind::AfterImportPauseKill => ("after_import_pause", false),
                    MixedKind::BeforeCompletionPauseKill => ("before_completion_pause", true),
                    MixedKind::AfterCompletionPauseKill => ("after_completion_pause", true),
                    _ => unreachable!(),
                };
                let old_frame = primary_frame;
                let (next, worker_pid, st) = arm_and_replace_running(
                    &sess,
                    &mut counts,
                    current_epoch,
                    current_pid,
                    fault,
                    "mixed boundary arm",
                );
                let old_header = verify_output_exact(
                    &sess,
                    &mut oracle,
                    OutSpec {
                        epoch: next,
                        frame: Some(old_frame),
                    },
                    &mut counts,
                    "mixed boundary arm restore",
                );
                assert_eq!(old_header.pid, worker_pid, "mixed boundary arm pid");
                current_epoch = next;
                current_pid = worker_pid;
                let _ = st;
                primary_frame += 1;
                let new_frame = primary_frame;
                let (seq, _marker) =
                    begin_and_wait_marker(&sess, &mut primary, new_frame, "mixed boundary marker");
                let paused_frame = if paused_new { new_frame } else { old_frame };
                verify_output_exact(
                    &sess,
                    &mut oracle,
                    OutSpec {
                        epoch: current_epoch,
                        frame: Some(paused_frame),
                    },
                    &mut counts,
                    "mixed boundary paused output",
                );
                overwrite_backing(&primary, new_frame, &mut counts, "mixed boundary overwrite");
                counts.spawns += 1;
                counts.restarts += 1;
                kill_pid(current_pid);
                let final_epoch = current_epoch + 1;
                let st2 = wait_running_epoch(&sess, final_epoch, "mixed boundary recovery");
                let final_header = verify_output_exact(
                    &sess,
                    &mut oracle,
                    OutSpec {
                        epoch: final_epoch,
                        frame: Some(new_frame),
                    },
                    &mut counts,
                    "mixed boundary recovery",
                );
                let final_pid = field_u64(&st2, "worker_pid") as u32;
                assert_ne!(final_pid, current_pid, "mixed boundary final pid");
                assert_eq!(final_header.pid, final_pid, "mixed boundary output pid");
                wait_callback_once(&mut primary, seq, "mixed boundary callback");
                counts.commits += 1;
                counts.callbacks += 1;
                counts.releases += 1;
                current_epoch = final_epoch;
                current_pid = final_pid;
                finish_mixed_iteration(
                    court,
                    &sess,
                    &counts,
                    &primary_id,
                    arena,
                    arena_bytes,
                    current_epoch,
                    current_pid,
                    trigger.elapsed().as_millis() as u64,
                    "mixed boundary",
                    ordinal as u64,
                    &mut trend,
                );
            }
            MixedKind::BeforeReadySecondaryDisconnect => {
                let mut secondary =
                    FixtureClient::connect(&sess.socket_path).expect("mixed secondary");
                counts.accepted_connections += 1;
                secondary_seq += 1;
                let secondary_frame = 1_000_000u32 + secondary_seq as u32;
                commit_and_verify(
                    &sess,
                    &mut secondary,
                    &mut oracle,
                    secondary_frame,
                    OutSpec {
                        epoch: current_epoch,
                        frame: Some(secondary_frame),
                    },
                    &mut counts,
                    "mixed secondary before_ready commit",
                );
                let two = sess.status();
                assert_eq!(
                    field_u64(&two, "accepted_connections"),
                    counts.accepted_connections
                );
                assert_eq!(field_u64(&two, "active_connections"), 2);
                assert_eq!(field_u64(&two, "snapshots"), 2);
                assert!(
                    field(&two, "active_connection_ids")
                        .split(',')
                        .any(|id| id == primary_id),
                    "mixed primary id missing with secondary"
                );
                counts.spawns += 1;
                counts.restarts += 1;
                sess.arm_fault("before_ready_pause");
                kill_pid(current_pid);
                let next = current_epoch + 1;
                let marker = wait_marker_for_epoch(&sess, next, "mixed before_ready marker");
                drop(secondary);
                let disc = fast_wait_status(
                    &sess,
                    "mixed secondary disconnect during recovery",
                    T,
                    |s| {
                        field_u64(s, "active_connections") == 1
                            && field_u64(s, "accepted_connections") == counts.accepted_connections
                    },
                );
                assert_eq!(
                    field(&disc, "active_connection_ids"),
                    primary_id,
                    "mixed primary id changed during secondary disconnect"
                );
                release_marker(&marker);
                let st = wait_running_epoch(&sess, next, "mixed before_ready recovery");
                let header = verify_output_exact(
                    &sess,
                    &mut oracle,
                    OutSpec {
                        epoch: next,
                        frame: Some(primary_frame),
                    },
                    &mut counts,
                    "mixed before_ready restore",
                );
                let worker_pid = field_u64(&st, "worker_pid") as u32;
                assert_ne!(worker_pid, current_pid, "mixed before_ready pid");
                assert_eq!(header.pid, worker_pid, "mixed before_ready output pid");
                current_epoch = next;
                current_pid = worker_pid;
                finish_mixed_iteration(
                    court,
                    &sess,
                    &counts,
                    &primary_id,
                    arena,
                    arena_bytes,
                    current_epoch,
                    current_pid,
                    trigger.elapsed().as_millis() as u64,
                    "mixed before_ready secondary disconnect",
                    ordinal as u64,
                    &mut trend,
                );
            }
            MixedKind::RestorePauseCommit => {
                let old_frame = primary_frame;
                counts.spawns += 1;
                counts.restarts += 1;
                sess.arm_fault("restore_pause");
                kill_pid(current_pid);
                let next = current_epoch + 1;
                let marker =
                    wait_marker_for_epoch(&sess, next, "mixed restore_pause commit marker");
                primary_frame += 1;
                let new_frame = primary_frame;
                let before_release = primary.released_count();
                let seq = primary
                    .begin_frame(new_frame)
                    .expect("mixed restore_pause commit begin");
                primary
                    .wait_released(before_release + 1, T)
                    .expect("mixed restore_pause release");
                assert_eq!(primary.released_count(), before_release + 1);
                let expected_commits = counts.commits + 1;
                fast_wait_status(&sess, "mixed restore commit accepted", T, |s| {
                    field_u64(s, "epoch") == next
                        && field(s, "phase") == "recovering"
                        && field_u64(s, "commits") == expected_commits
                        && field_u64(s, "pending_restore_commits") >= 1
                        && field_u64(s, "pending_callbacks") >= 1
                });
                overwrite_backing(
                    &primary,
                    new_frame,
                    &mut counts,
                    "mixed restore_pause overwrite",
                );
                verify_output_exact(
                    &sess,
                    &mut oracle,
                    OutSpec {
                        epoch: next,
                        frame: Some(old_frame),
                    },
                    &mut counts,
                    "mixed restore paused output",
                );
                release_marker(&marker);
                wait_callback_once(&mut primary, seq, "mixed restore commit callback");
                let st = wait_running_epoch(&sess, next, "mixed restore commit recovery");
                let header = verify_output_exact(
                    &sess,
                    &mut oracle,
                    OutSpec {
                        epoch: next,
                        frame: Some(new_frame),
                    },
                    &mut counts,
                    "mixed restore commit final output",
                );
                let worker_pid = field_u64(&st, "worker_pid") as u32;
                assert_ne!(worker_pid, current_pid, "mixed restore commit pid");
                assert_eq!(header.pid, worker_pid, "mixed restore commit output pid");
                counts.commits += 1;
                counts.callbacks += 1;
                counts.releases += 1;
                current_epoch = next;
                current_pid = worker_pid;
                finish_mixed_iteration(
                    court,
                    &sess,
                    &counts,
                    &primary_id,
                    arena,
                    arena_bytes,
                    current_epoch,
                    current_pid,
                    trigger.elapsed().as_millis() as u64,
                    "mixed restore_pause commit",
                    ordinal as u64,
                    &mut trend,
                );
            }
            MixedKind::RestorePauseRemove => {
                counts.spawns += 1;
                counts.restarts += 1;
                sess.arm_fault("restore_pause");
                kill_pid(current_pid);
                let next = current_epoch + 1;
                let marker =
                    wait_marker_for_epoch(&sess, next, "mixed restore_pause remove marker");
                primary
                    .destroy_surface()
                    .expect("mixed destroy surface during restore");
                fast_wait_status(&sess, "mixed restore remove queued", T, |s| {
                    field_u64(s, "epoch") == next && field_u64(s, "snapshots") == 0
                });
                release_marker(&marker);
                let settled = fast_wait_status(&sess, "mixed restore remove settled", T, |s| {
                    field_u64(s, "epoch") == next
                        && field(s, "phase") == "running"
                        && field_u64(s, "pending_removes") == 0
                        && field_u64(s, "in_flight") == 0
                        && field_u64(s, "pending_callbacks") == 0
                        && field_u64(s, "snapshots") == 0
                });
                let empty_header = verify_output_exact(
                    &sess,
                    &mut oracle,
                    OutSpec {
                        epoch: next,
                        frame: None,
                    },
                    &mut counts,
                    "mixed restore empty output",
                );
                let worker_pid = field_u64(&settled, "worker_pid") as u32;
                assert_ne!(worker_pid, current_pid, "mixed restore remove pid");
                assert_eq!(empty_header.pid, worker_pid, "mixed restore empty pid");
                primary
                    .create_role_surface()
                    .expect("mixed recreate surface after restore remove");
                primary_frame += 1;
                commit_and_verify(
                    &sess,
                    &mut primary,
                    &mut oracle,
                    primary_frame,
                    OutSpec {
                        epoch: next,
                        frame: Some(primary_frame),
                    },
                    &mut counts,
                    "mixed restore remove recommit",
                );
                overwrite_backing(
                    &primary,
                    primary_frame,
                    &mut counts,
                    "mixed restore remove overwrite",
                );
                current_epoch = next;
                current_pid = worker_pid;
                finish_mixed_iteration(
                    court,
                    &sess,
                    &counts,
                    &primary_id,
                    arena,
                    arena_bytes,
                    current_epoch,
                    current_pid,
                    trigger.elapsed().as_millis() as u64,
                    "mixed restore_pause remove",
                    ordinal as u64,
                    &mut trend,
                );
            }
            MixedKind::SecondaryClientUpdate => {
                let mut secondary =
                    FixtureClient::connect(&sess.socket_path).expect("mixed secondary update");
                counts.accepted_connections += 1;
                secondary_seq += 1;
                let secondary_frame = 1_000_000u32 + secondary_seq as u32;
                commit_and_verify(
                    &sess,
                    &mut secondary,
                    &mut oracle,
                    secondary_frame,
                    OutSpec {
                        epoch: current_epoch,
                        frame: Some(secondary_frame),
                    },
                    &mut counts,
                    "mixed secondary update commit",
                );
                let two = sess.status();
                assert_eq!(
                    field_u64(&two, "accepted_connections"),
                    counts.accepted_connections
                );
                assert_eq!(field_u64(&two, "active_connections"), 2);
                assert_eq!(field_u64(&two, "snapshots"), 2);
                assert!(
                    field(&two, "active_connection_ids")
                        .split(',')
                        .any(|id| id == primary_id),
                    "mixed primary id missing in secondary update"
                );
                primary_frame += 1;
                commit_and_verify(
                    &sess,
                    &mut primary,
                    &mut oracle,
                    primary_frame,
                    OutSpec {
                        epoch: current_epoch,
                        frame: Some(secondary_frame),
                    },
                    &mut counts,
                    "mixed primary hidden under secondary",
                );
                overwrite_backing(
                    &primary,
                    primary_frame,
                    &mut counts,
                    "mixed secondary update overwrite",
                );
                counts.spawns += 1;
                counts.restarts += 1;
                kill_pid(current_pid);
                let next = current_epoch + 1;
                let st = wait_running_epoch(&sess, next, "mixed secondary update recovery");
                let restored = verify_output_exact(
                    &sess,
                    &mut oracle,
                    OutSpec {
                        epoch: next,
                        frame: Some(secondary_frame),
                    },
                    &mut counts,
                    "mixed secondary restored top",
                );
                let worker_pid = field_u64(&st, "worker_pid") as u32;
                assert_ne!(worker_pid, current_pid, "mixed secondary update pid");
                assert_eq!(restored.pid, worker_pid, "mixed secondary restored pid");
                let two_after = sess.status();
                assert_eq!(
                    field_u64(&two_after, "accepted_connections"),
                    counts.accepted_connections
                );
                assert_eq!(field_u64(&two_after, "active_connections"), 2);
                assert_eq!(field_u64(&two_after, "snapshots"), 2);
                drop(secondary);
                let disc =
                    fast_wait_status(&sess, "mixed secondary disconnect after recovery", T, |s| {
                        field_u64(s, "active_connections") == 1
                            && field_u64(s, "accepted_connections") == counts.accepted_connections
                    });
                assert_eq!(
                    field(&disc, "active_connection_ids"),
                    primary_id,
                    "mixed primary id changed after secondary disconnect"
                );
                let revealed = verify_output_exact(
                    &sess,
                    &mut oracle,
                    OutSpec {
                        epoch: next,
                        frame: Some(primary_frame),
                    },
                    &mut counts,
                    "mixed primary revealed after disconnect",
                );
                assert_eq!(revealed.pid, worker_pid, "mixed revealed output pid");

                current_epoch = next;
                current_pid = worker_pid;
                finish_mixed_iteration(
                    court,
                    &sess,
                    &counts,
                    &primary_id,
                    arena,
                    arena_bytes,
                    current_epoch,
                    current_pid,
                    trigger.elapsed().as_millis() as u64,
                    "mixed secondary client update",
                    ordinal as u64,
                    &mut trend,
                );
            }
        }
    }
    let final_status = sess.status();
    finish_session(
        court,
        counts,
        &baseline,
        &final_status,
        trend,
        &format!("mixed_{transport}"),
    );
    sess.quit();
}

fn run_mixed_court(range: Range<u64>, deadline: &Deadline, court: &mut CourtStats) {
    if range.is_empty() || deadline.expired() {
        return;
    }
    let copy: Vec<u64> = range.clone().filter(|idx| idx % 2 == 0).collect();
    let arena: Vec<u64> = range.clone().filter(|idx| idx % 2 == 1).collect();
    if !copy.is_empty() && !deadline.expired() {
        run_mixed_session(&copy, "copy", deadline, court);
    }
    if !arena.is_empty() && !deadline.expired() {
        run_mixed_session(&arena, "arena", deadline, court);
    }
}

// ---------------------------------------------------------------------------
// Reporting and receipts.
// ---------------------------------------------------------------------------

fn percentile(sorted: &[u64], p: u64) -> u64 {
    if sorted.is_empty() {
        return 0;
    }
    let rank = ((sorted.len() as u64 * p).div_ceil(100)).max(1) as usize;
    sorted[rank.min(sorted.len()) - 1]
}

fn latency_stats(values: &[u64]) -> (u64, u64, u64, u64) {
    let mut sorted = values.to_vec();
    sorted.sort_unstable();
    (
        percentile(&sorted, 50),
        percentile(&sorted, 95),
        percentile(&sorted, 99),
        sorted.last().copied().unwrap_or(0),
    )
}

fn court_status(c: &CourtStats) -> &'static str {
    if c.completed == c.expected {
        "PASS"
    } else {
        "INCOMPLETE"
    }
}

fn print_court(c: &CourtStats) {
    let remaining = c.expected.saturating_sub(c.completed);
    println!(
        "faults-extended: court={} status={} expected={} completed={} remaining={} sessions={} wall_ms={} commits={} callbacks={} releases={} pixel_checks={} overwrites={} rejected_expected={} rejected_observed={} stale_expected={} stale_observed={} dup_expected={} dup_observed={} commits_observed={} spawns_expected={} spawns_observed={} restarts_expected={} restarts_observed={} spawn_refusals_expected={} spawn_refusals_observed={} output_failures_expected={} output_failures_observed={} accepted_expected={} accepted_observed={}",
        c.name,
        court_status(c),
        c.expected,
        c.completed,
        remaining,
        c.sessions,
        c.wall_ms,
        c.counts.commits,
        c.counts.callbacks,
        c.counts.releases,
        c.counts.pixel_checks,
        c.counts.overwrites,
        c.counts.rejected,
        c.observed.rejected,
        c.counts.stale,
        c.observed.stale,
        c.counts.dups,
        c.observed.dups,
        c.observed.commits,
        c.counts.spawns,
        c.observed.spawns,
        c.counts.restarts,
        c.observed.restarts,
        c.counts.spawn_refusals,
        c.observed.spawn_refusals,
        c.counts.output_failures,
        c.observed.output_failures,
        c.counts.accepted_connections,
        c.observed.accepted_connections
    );
    let (d50, d95, d99, dmax) = latency_stats(&c.latencies.detect_us);
    let (r50, r95, r99, rmax) = latency_stats(&c.latencies.recover_us);
    let (k50, k95, k99, kmax) = latency_stats(&c.latencies.kill_ms);
    println!(
        "faults-extended: court={} detect_us p50={d50} p95={d95} p99={d99} max={dmax} | recover_us p50={r50} p95={r95} p99={r99} max={rmax} | kill_to_verified_ms p50={k50} p95={k95} p99={k99} max={kmax}",
        c.name
    );
    let (afree_min, afree_max) = if c.arena_free_seen {
        (c.arena_free_min, c.arena_free_max)
    } else {
        (0, 0)
    };
    println!(
        "faults-extended: court={} resource fd_min={} fd_max={} rss_min_kib={} rss_max_kib={} rss_span_max_kib={} rss_growth_max_kib={} trend_samples={} snapshots_max={} reader_epoch_max={} outbound_peak_max={} arena_retiring_max={} arena_free_min={} arena_free_max={} arena_quarantine_reclaims={} arena_direct_reclaims={} arena_reuses={} arena_allocations={}",
        c.name,
        c.trend.fd_min,
        c.trend.fd_max,
        c.trend.rss_min_kib,
        c.trend.rss_max_kib,
        c.trend.rss_span_max_kib,
        c.trend.rss_growth_max_kib,
        c.trend.samples,
        c.snapshots_max,
        c.reader_epoch_max,
        c.outbound_peak_max,
        c.arena_retiring_max,
        afree_min,
        afree_max,
        c.arena_quarantine_reclaims,
        c.arena_direct_reclaims,
        c.arena_reuses,
        c.arena_allocations
    );
}

fn write_receipt(
    cfg: &ShardConfig,
    courts: &[CourtStats],
    status: &str,
    completed_total: u64,
    expected_total: u64,
    remaining_total: u64,
    wall: Duration,
) -> PathBuf {
    fs::create_dir_all(&cfg.receipt_dir).expect("create receipt directory");
    let path = cfg.receipt_dir.join(format!(
        "faults-extended-shard-{}-of-{}.json",
        cfg.shard, cfg.shards
    ));
    let mut out = String::new();
    out.push_str("{\n");
    out.push_str(&format!("  \"status\": \"{status}\",\n"));
    out.push_str(&format!("  \"profile\": \"{}\",\n", cfg.profile));
    out.push_str(&format!("  \"seed_base\": \"{:#x}\",\n", BASE_SEED));
    out.push_str(&format!("  \"shard\": {},\n", cfg.shard));
    out.push_str(&format!("  \"shards\": {},\n", cfg.shards));
    out.push_str(&format!("  \"max_seconds\": {},\n", cfg.max_seconds));
    out.push_str(&format!("  \"wall_ms\": {},\n", wall.as_millis()));
    out.push_str(&format!("  \"expected_recoveries\": {expected_total},\n"));
    out.push_str(&format!("  \"completed_recoveries\": {completed_total},\n"));
    out.push_str(&format!("  \"remaining_recoveries\": {remaining_total},\n"));
    out.push_str("  \"courts\": [\n");
    for (i, c) in courts.iter().enumerate() {
        let (d50, d95, d99, dmax) = latency_stats(&c.latencies.detect_us);
        let (r50, r95, r99, rmax) = latency_stats(&c.latencies.recover_us);
        let (k50, k95, k99, kmax) = latency_stats(&c.latencies.kill_ms);
        let (afree_min, afree_max) = if c.arena_free_seen {
            (c.arena_free_min, c.arena_free_max)
        } else {
            (0, 0)
        };
        out.push_str("    {\n");
        out.push_str(&format!("      \"name\": \"{}\",\n", c.name));
        out.push_str(&format!("      \"status\": \"{}\",\n", court_status(c)));
        out.push_str(&format!("      \"expected\": {},\n", c.expected));
        out.push_str(&format!("      \"completed\": {},\n", c.completed));
        out.push_str(&format!(
            "      \"remaining\": {},\n",
            c.expected.saturating_sub(c.completed)
        ));
        out.push_str(&format!("      \"sessions\": {},\n", c.sessions));
        out.push_str(&format!("      \"wall_ms\": {},\n", c.wall_ms));
        out.push_str(&format!("      \"commits\": {},\n", c.counts.commits));
        out.push_str(&format!(
            "      \"commits_observed\": {},\n",
            c.observed.commits
        ));
        out.push_str(&format!("      \"callbacks\": {},\n", c.counts.callbacks));
        out.push_str(&format!("      \"releases\": {},\n", c.counts.releases));
        out.push_str(&format!(
            "      \"pixel_checks\": {},\n",
            c.counts.pixel_checks
        ));
        out.push_str(&format!(
            "      \"buffer_overwrites\": {},\n",
            c.counts.overwrites
        ));
        out.push_str(&format!(
            "      \"rejected_commits_expected\": {},\n",
            c.counts.rejected
        ));
        out.push_str(&format!(
            "      \"rejected_commits_observed\": {},\n",
            c.observed.rejected
        ));
        out.push_str(&format!(
            "      \"stale_rejected_expected\": {},\n",
            c.counts.stale
        ));
        out.push_str(&format!(
            "      \"stale_rejected_observed\": {},\n",
            c.observed.stale
        ));
        out.push_str(&format!(
            "      \"duplicates_ignored_expected\": {},\n",
            c.counts.dups
        ));
        out.push_str(&format!(
            "      \"duplicates_ignored_observed\": {},\n",
            c.observed.dups
        ));
        out.push_str(&format!(
            "      \"workers_spawned_expected_delta\": {},\n",
            c.counts.spawns
        ));
        out.push_str(&format!(
            "      \"workers_spawned_observed_delta\": {},\n",
            c.observed.spawns
        ));
        out.push_str(&format!(
            "      \"restarts_expected_delta\": {},\n",
            c.counts.restarts
        ));
        out.push_str(&format!(
            "      \"restarts_observed_delta\": {},\n",
            c.observed.restarts
        ));
        out.push_str(&format!(
            "      \"spawn_refusals_expected_delta\": {},\n",
            c.counts.spawn_refusals
        ));
        out.push_str(&format!(
            "      \"spawn_refusals_observed_delta\": {},\n",
            c.observed.spawn_refusals
        ));
        out.push_str(&format!(
            "      \"output_failures_expected_delta\": {},\n",
            c.counts.output_failures
        ));
        out.push_str(&format!(
            "      \"output_failures_observed_delta\": {},\n",
            c.observed.output_failures
        ));
        out.push_str(&format!(
            "      \"accepted_connections_expected\": {},\n",
            c.counts.accepted_connections
        ));
        out.push_str(&format!(
            "      \"accepted_connections_observed\": {},\n",
            c.observed.accepted_connections
        ));
        out.push_str(&format!(
            "      \"detect_us\": {{\"p50\": {d50}, \"p95\": {d95}, \"p99\": {d99}, \"max\": {dmax}}},\n"
        ));
        out.push_str(&format!(
            "      \"recover_us\": {{\"p50\": {r50}, \"p95\": {r95}, \"p99\": {r99}, \"max\": {rmax}}},\n"
        ));
        out.push_str(&format!(
            "      \"kill_to_verified_ms\": {{\"p50\": {k50}, \"p95\": {k95}, \"p99\": {k99}, \"max\": {kmax}}},\n"
        ));
        out.push_str(&format!(
            "      \"trend\": {{\"fd_min\": {}, \"fd_max\": {}, \"rss_min_kib\": {}, \"rss_max_kib\": {}, \"rss_span_max_kib\": {}, \"rss_growth_max_kib\": {}, \"samples\": {}}},\n",
            c.trend.fd_min,
            c.trend.fd_max,
            c.trend.rss_min_kib,
            c.trend.rss_max_kib,
            c.trend.rss_span_max_kib,
            c.trend.rss_growth_max_kib,
            c.trend.samples
        ));
        out.push_str(&format!(
            "      \"resources\": {{\"snapshots_max\": {}, \"reader_epoch_max\": {}, \"outbound_peak_max\": {}, \"arena_retiring_max\": {}, \"arena_free_min\": {afree_min}, \"arena_free_max\": {afree_max}, \"arena_quarantine_reclaims\": {}, \"arena_direct_reclaims\": {}, \"arena_reuses\": {}, \"arena_allocations\": {}}}\n",
            c.snapshots_max,
            c.reader_epoch_max,
            c.outbound_peak_max,
            c.arena_retiring_max,
            c.arena_quarantine_reclaims,
            c.arena_direct_reclaims,
            c.arena_reuses,
            c.arena_allocations
        ));
        out.push_str("    }");
        if i + 1 == courts.len() {
            out.push('\n');
        } else {
            out.push_str(",\n");
        }
    }
    out.push_str("  ]\n}\n");
    fs::write(&path, out).unwrap_or_else(|e| panic!("write receipt {}: {e}", path.display()));
    path
}

#[test]
#[ignore = "invoke via ./lab/run faults-extended"]
fn extended_court_shards() {
    assert_eq!(
        Court::ALL.iter().map(|c| c.total()).sum::<u64>(),
        100_000,
        "extended court totals must sum to 100,000"
    );
    let cfg = ShardConfig::from_env();
    let deadline = Deadline::new(cfg.max_seconds);
    let started = Instant::now();
    let mut courts: Vec<CourtStats> = Court::ALL
        .iter()
        .map(|court| CourtStats::new(*court, range_len(&cfg.slice(court.total()))))
        .collect();
    for (i, court) in Court::ALL.iter().enumerate() {
        let range = cfg.slice(court.total());
        let t = Instant::now();
        if !deadline.expired() {
            match court {
                Court::Static => run_static_court(range, &deadline, &mut courts[i]),
                Court::Continuous => run_continuous_court(range, &deadline, &mut courts[i]),
                Court::Multi => run_multi_court(range, &deadline, &mut courts[i]),
                Court::RetiredArena => run_retired_arena_court(range, &deadline, &mut courts[i]),
                Court::Backpressure => run_backpressure_court(range, &deadline, &mut courts[i]),
                Court::OutputFault => run_output_fault_court(range, &deadline, &mut courts[i]),
                Court::Mixed => run_mixed_court(range, &deadline, &mut courts[i]),
            }
        }
        courts[i].wall_ms = t.elapsed().as_millis();
    }
    let wall = started.elapsed();
    for c in &courts {
        print_court(c);
    }
    let expected_total: u64 = courts.iter().map(|c| c.expected).sum();
    let completed_total: u64 = courts.iter().map(|c| c.completed).sum();
    let remaining_total = expected_total.saturating_sub(completed_total);
    let incomplete = courts.iter().any(|c| c.completed < c.expected);
    let status = if incomplete { "INCOMPLETE" } else { "PASS" };
    let receipt = write_receipt(
        &cfg,
        &courts,
        status,
        completed_total,
        expected_total,
        remaining_total,
        wall,
    );
    println!(
        "faults-extended: shard={}/{} status={} expected={} completed={} remaining={} wall_ms={} profile={} receipt={}",
        cfg.shard,
        cfg.shards,
        status,
        expected_total,
        completed_total,
        remaining_total,
        wall.as_millis(),
        cfg.profile,
        receipt.display()
    );
    if incomplete {
        let _ = std::io::stdout().flush();
        panic!(
            "INCOMPLETE shard={}/{} completed={} expected={} remaining={} receipt={}",
            cfg.shard,
            cfg.shards,
            completed_total,
            expected_total,
            remaining_total,
            receipt.display()
        );
    }
}
