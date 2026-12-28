//! Dedicated extended primitives campaign (100,000 seeded recoveries).
//!
//! Invoked only through `./lab/run primitives-campaign ...`; the test is
//! `#[ignore]` so the routine `./lab/run test` suite stays fast. The existing
//! `tests/faults_extended.rs` 100,000-recovery suites are unchanged and remain
//! separately runnable; this campaign adds a dedicated schedule over the
//! security/resource-ownership boundaries added by the control-plane v5 agent
//! primitives and clipboard/lock paths.
//!
//! Sub-courts (the union totals exactly 100,000 scheduled recoveries; each
//! iteration performs one presentation-worker SIGKILL/recovery):
//! - `primitive_input` (30,000): authorized target-bound pointer/key actions on
//!   two real tiled Wayland clients, truthful dispatched/status/generation
//!   metadata, wrong-session/old-layout/unknown-window/out-of-bounds/
//!   not-focused/wrong-version/invalid-action/hidden-workspace rejections with
//!   no wrong-window delivery, worker-independent delivery during paused
//!   recovery, stable window ids/connection ids/accepted connections across
//!   recovery, follow-up targeted delivery after recovery, and a post-recovery
//!   layout bump proving pre-kill generation-pinned requests reject.
//! - `primitive_capture` (25,000): authorized per-window hierarchy capture via
//!   out-of-band memfd/SCM_RIGHTS with exact PPM oracle verification,
//!   `fresh_worker`/new-epoch metadata, stale session/layout, unknown/destroyed/
//!   unmapped/invalid targets, hidden-workspace capture with retained hierarchy
//!   and hidden input rejection, occasional lock rejection, recovering-worker
//!   `capture_unavailable` (no fabricated pixels/fd), post-recovery capture
//!   with the new `worker_epoch`, no pixel/hash logging and bounded FD/RSS.
//! - `primitive_clipboard` (25,000): real client `wl_data_device` + primary
//!   selection driven by authorized control-plane input key/pointer serials,
//!   focus-change offer refresh, exact payload fd transfers, bounded same-action
//!   selection serial reuse (4 accepted uses then silent over-bound rejection),
//!   wrong-connection/wrong-seat serial rejection, single-use focus-enter
//!   grants, owner disconnect clearing, lock clearing + locked set rejection +
//!   post-unlock fresh serial / old-serial stale, selection preservation across
//!   worker recovery and no raw payload in Pikes status/diagnose/journal/events.
//! - `primitive_lock_hidden` (20,000): trusted lock transitions combined with
//!   target-bound input/capture/clipboard rejection in engaging/locked phases,
//!   worker kill during engaging or locked (idle or paused restore), lock
//!   phase/scene/connection preservation, secure-blank/lock-color recovered
//!   frame checks (forbidden-frame counting), unlock ordinary-frame restoration
//!   and fresh generation input/capture/selection, stale pre-lock generation and
//!   serial rejection, hidden-workspace capture/input separation, and bounded
//!   FD/RSS trends.
//!
//! Shard/resume semantics:
//! - `PIKES_PRIMITIVES_SHARD` (0-based, default 0) and `PIKES_PRIMITIVES_SHARDS`
//!   (default 1) partition each court's ordered recovery schedule into
//!   contiguous ranges `[total*shard/shards, total*(shard+1)/shards)`. Every
//!   recovery is keyed by its global schedule index and court id, so the union
//!   of all shards is the complete 100,000-recovery schedule.
//! - Each shard is idempotent and independently runnable with one long-lived
//!   authority session per sub-court.
//! - `PIKES_PRIMITIVES_MAX_SECONDS` (0 = unlimited) caps wall time. The shard
//!   stops cleanly after the current recovery, writes an INCOMPLETE receipt
//!   with completed/remaining counts and exits non-zero.
//! - A JSON receipt is written to `$PIKES_ARTIFACT_DIR` (or the current
//!   directory) as `primitives-campaign-shard-<S>-of-<N>.json`.
//!
//! All statuses are honest: PASS means the full requested shard count completed
//! with every invariant checked and zero forbidden-frame/reconnect/wrong-target/
//! raw-leak/stale-completion counters. This is a headless software-worker
//! synthetic-Wayland-client/authority-path campaign; it is not physical GPU,
//! DRM/KMS/scanout, nested-parent-hidden-placement, real-toolkit, browser or
//! login-session evidence. Paused-restore recovery latencies include the
//! harness hold while the replacement worker is paused.

mod common;

use std::collections::BTreeMap;
use std::fs;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use common::capture::{
    array_field, assert_capture_error, bool_field, capture_oracle_rgb, capture_raw,
    capture_request_json, str_field, u64_field, verify_capture_image, CaptureLayer, CaptureReply,
};
use common::surface::{pattern_pixels, SurfaceClient};
use common::{solid_pixels, LockFixtureClient, SessionProc};
use pikes::core::control::{
    validate_response_envelope, ControlAction, ControlCommand, InputAction, InputAxis,
    InspectTarget, JsonValue,
};
use pikes::core::{OUTPUT_HEIGHT, OUTPUT_WIDTH};
use rustix::process::Signal;

const T: Duration = Duration::from_secs(20);
const POLL: Duration = Duration::from_micros(200);
const BASE_SEED: u64 = 0x5069_6b65_735f_7072; // "Pikes_pr"
const WARMUP_BOUND_SPAN_KIB: u64 = 8192;
const WARMUP_BOUND_GROWTH_KIB: u64 = 4096;
const WARMUP_BOUND_FD_SPAN: usize = 4;

const TEXT_MIME: &str = "text/plain;charset=utf-8";
const BINARY_MIME: &str = "image/png";
const KEY_A: u32 = 30;
const KEY_H: u32 = 35;
const KEY_I: u32 = 23;
const MOD_SHIFT: u32 = 1;
const MOD_ALT: u32 = 8;
const BTN_LEFT: u32 = 272;
const LOCK_COL: [u8; 4] = [0x12, 0x34, 0x56, 0xFF];
const SECURE_BLANK: [u8; 4] = [0x00, 0x00, 0x00, 0xFF];

const APP_IN_A: &str = "pikes.prim.input.a";
const APP_IN_B: &str = "pikes.prim.input.b";
const IN_W: u32 = 120;
const IN_H: u32 = 90;

const APP_CAP: &str = "pikes.prim.capture.target";
const APP_CAP_TMP: &str = "pikes.prim.capture.tmp";
const APP_CAP_UNMAP: &str = "pikes.prim.capture.unmap";
const CAP_W: u32 = 96;
const CAP_H: u32 = 72;

const APP_CLIP_A: &str = "pikes.prim.clip.a";
const APP_CLIP_B: &str = "pikes.prim.clip.b";
const APP_CLIP_TMP: &str = "pikes.prim.clip.tmp";
const CLIP_W: u32 = 100;
const CLIP_H: u32 = 80;

const APP_LOCK_A: &str = "pikes.prim.lock.a";
const APP_LOCK_B: &str = "pikes.prim.lock.b";
const LOCK_WA: u32 = 120;
const LOCK_HA: u32 = 90;
const LOCK_WB: u32 = 100;
const LOCK_HB: u32 = 80;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PrimitiveCourt {
    Input,
    Capture,
    Clipboard,
    LockHidden,
}

impl PrimitiveCourt {
    const ALL: [PrimitiveCourt; 4] = [
        PrimitiveCourt::Input,
        PrimitiveCourt::Capture,
        PrimitiveCourt::Clipboard,
        PrimitiveCourt::LockHidden,
    ];

    fn name(self) -> &'static str {
        match self {
            PrimitiveCourt::Input => "primitive_input",
            PrimitiveCourt::Capture => "primitive_capture",
            PrimitiveCourt::Clipboard => "primitive_clipboard",
            PrimitiveCourt::LockHidden => "primitive_lock_hidden",
        }
    }

    fn total(self) -> u64 {
        match self {
            PrimitiveCourt::Input => 30_000,
            PrimitiveCourt::Capture => 25_000,
            PrimitiveCourt::Clipboard => 25_000,
            PrimitiveCourt::LockHidden => 20_000,
        }
    }

    fn id(self) -> u64 {
        match self {
            PrimitiveCourt::Input => 31,
            PrimitiveCourt::Capture => 32,
            PrimitiveCourt::Clipboard => 33,
            PrimitiveCourt::LockHidden => 34,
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

fn seed_for_primitive(court: PrimitiveCourt, global_index: u64) -> u64 {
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
        let shard = env_u64("PIKES_PRIMITIVES_SHARD", 0);
        let shards = env_u64("PIKES_PRIMITIVES_SHARDS", 1);
        assert!(shards >= 1, "PIKES_PRIMITIVES_SHARDS must be >= 1");
        assert!(
            shard < shards,
            "PIKES_PRIMITIVES_SHARD ({shard}) must be < PIKES_PRIMITIVES_SHARDS ({shards})"
        );
        let max_seconds = env_u64("PIKES_PRIMITIVES_MAX_SECONDS", 0);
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

#[derive(Default)]
struct Latencies {
    detect_us: Vec<u64>,
    recover_us: Vec<u64>,
    verify_after_detect_us: Vec<u64>,
}

impl Latencies {
    fn push(&mut self, detect_us: u64, recover_us: u64) {
        self.detect_us.push(detect_us);
        self.recover_us.push(recover_us);
        self.verify_after_detect_us
            .push(recover_us.saturating_sub(detect_us));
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
    fn merge(&mut self, other: TrendSummary) {
        if !other.seen {
            return;
        }
        if !self.seen {
            *self = other;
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

macro_rules! for_each_primitive_count {
    ($m:ident) => {
        $m!(
            idle_kills,
            active_kills,
            paused_kills,
            pre_ready_paused_kills,
            paused_recovery_actions,
            post_recovery_verified,
            stale_pre_kill_rejects,
            input_pointer_clicks,
            input_keys,
            input_moves,
            input_axes,
            input_rejects_stale_session,
            input_rejects_stale_layout,
            input_rejects_unknown_window,
            input_rejects_invalid_target,
            input_rejects_not_focused,
            input_rejects_unsupported_version,
            input_rejects_invalid_action,
            input_rejects_invalid_request,
            input_hidden_workspace_checks,
            input_hidden_rejects,
            input_journal_redaction_checks,
            captures_ok,
            captures_fresh_worker,
            captures_recovering_unavailable,
            capture_rejects_stale_session,
            capture_rejects_stale_layout,
            capture_rejects_unknown_window,
            capture_rejects_window_gone,
            capture_rejects_invalid_target,
            capture_rejects_invalid_request,
            capture_rejects_unsupported_version,
            capture_rejects_locked,
            capture_hidden_ok,
            capture_hidden_input_rejects,
            capture_no_leak_checks,
            capture_stale_completion_checks,
            clipboard_serial_sets,
            primary_serial_sets,
            clipboard_serial_reuse_ok,
            clipboard_serial_over_bound_rejects,
            clipboard_focus_offer_refresh,
            clipboard_transfers,
            clipboard_primary_transfers,
            clipboard_bytes_transferred,
            clipboard_wrong_connection_rejects,
            clipboard_wrong_seat_rejects,
            clipboard_owner_disconnect_clears,
            clipboard_focus_enter_accepts,
            clipboard_focus_enter_single_use_rejects,
            clipboard_lock_clears,
            clipboard_locked_set_rejects,
            clipboard_preserved_across_recovery,
            clipboard_post_unlock_fresh,
            clipboard_post_unlock_stale_rejects,
            clipboard_no_leak_checks,
            lock_cycles,
            lock_engaging_checks,
            lock_locked_checks,
            lock_kills_engaging,
            lock_kills_locked,
            lock_input_rejects,
            lock_capture_rejects,
            lock_clipboard_clears,
            lock_clipboard_rejects,
            lock_clipboard_sets,
            lock_state_preserved,
            lock_unlocks,
            lock_post_unlock_inputs,
            lock_post_unlock_captures,
            lock_post_unlock_stale_rejects,
            lock_post_unlock_stale_selection_rejects,
            lock_post_unlock_fresh_selection,
            lock_hidden_checks,
            lock_hidden_capture_ok,
            lock_hidden_input_rejects,
            lock_hidden_commits,
            lock_forbidden_frame_checks,
            lock_unlock_frame_checks,
            forbidden_frames,
            reconnect_events,
            raw_leak_events,
            wrong_target_events,
            stale_completion_accepts,
        );
    };
}

#[derive(Clone, Copy, Default)]
struct PrimitiveCounts {
    idle_kills: u64,
    active_kills: u64,
    paused_kills: u64,
    pre_ready_paused_kills: u64,
    paused_recovery_actions: u64,
    post_recovery_verified: u64,
    stale_pre_kill_rejects: u64,
    input_pointer_clicks: u64,
    input_keys: u64,
    input_moves: u64,
    input_axes: u64,
    input_rejects_stale_session: u64,
    input_rejects_stale_layout: u64,
    input_rejects_unknown_window: u64,
    input_rejects_invalid_target: u64,
    input_rejects_not_focused: u64,
    input_rejects_unsupported_version: u64,
    input_rejects_invalid_action: u64,
    input_rejects_invalid_request: u64,
    input_hidden_workspace_checks: u64,
    input_hidden_rejects: u64,
    input_journal_redaction_checks: u64,
    captures_ok: u64,
    captures_fresh_worker: u64,
    captures_recovering_unavailable: u64,
    capture_rejects_stale_session: u64,
    capture_rejects_stale_layout: u64,
    capture_rejects_unknown_window: u64,
    capture_rejects_window_gone: u64,
    capture_rejects_invalid_target: u64,
    capture_rejects_invalid_request: u64,
    capture_rejects_unsupported_version: u64,
    capture_rejects_locked: u64,
    capture_hidden_ok: u64,
    capture_hidden_input_rejects: u64,
    capture_no_leak_checks: u64,
    capture_stale_completion_checks: u64,
    clipboard_serial_sets: u64,
    primary_serial_sets: u64,
    clipboard_serial_reuse_ok: u64,
    clipboard_serial_over_bound_rejects: u64,
    clipboard_focus_offer_refresh: u64,
    clipboard_transfers: u64,
    clipboard_primary_transfers: u64,
    clipboard_bytes_transferred: u64,
    clipboard_wrong_connection_rejects: u64,
    clipboard_wrong_seat_rejects: u64,
    clipboard_owner_disconnect_clears: u64,
    clipboard_focus_enter_accepts: u64,
    clipboard_focus_enter_single_use_rejects: u64,
    clipboard_lock_clears: u64,
    clipboard_locked_set_rejects: u64,
    clipboard_preserved_across_recovery: u64,
    clipboard_post_unlock_fresh: u64,
    clipboard_post_unlock_stale_rejects: u64,
    clipboard_no_leak_checks: u64,
    lock_cycles: u64,
    lock_engaging_checks: u64,
    lock_locked_checks: u64,
    lock_kills_engaging: u64,
    lock_kills_locked: u64,
    lock_input_rejects: u64,
    lock_capture_rejects: u64,
    lock_clipboard_clears: u64,
    lock_clipboard_rejects: u64,
    lock_clipboard_sets: u64,
    lock_state_preserved: u64,
    lock_unlocks: u64,
    lock_post_unlock_inputs: u64,
    lock_post_unlock_captures: u64,
    lock_post_unlock_stale_rejects: u64,
    lock_post_unlock_stale_selection_rejects: u64,
    lock_post_unlock_fresh_selection: u64,
    lock_hidden_checks: u64,
    lock_hidden_capture_ok: u64,
    lock_hidden_input_rejects: u64,
    lock_hidden_commits: u64,
    lock_forbidden_frame_checks: u64,
    lock_unlock_frame_checks: u64,
    forbidden_frames: u64,
    reconnect_events: u64,
    raw_leak_events: u64,
    wrong_target_events: u64,
    stale_completion_accepts: u64,
}

impl PrimitiveCounts {
    fn merge(&mut self, other: &PrimitiveCounts) {
        macro_rules! merge {
            ($($field:ident),* $(,)?) => {
                $(self.$field += other.$field;)*
            };
        }
        for_each_primitive_count!(merge);
    }

    fn forbidden_frames(&self) -> u64 {
        self.forbidden_frames
    }

    fn zero_invariant_total(&self) -> u64 {
        self.forbidden_frames
            + self.reconnect_events
            + self.raw_leak_events
            + self.wrong_target_events
            + self.stale_completion_accepts
    }

    fn to_json(self) -> String {
        let mut out = String::from("{");
        let mut first = true;
        macro_rules! emit {
            ($($field:ident),* $(,)?) => {
                $(
                    if !first {
                        out.push(',');
                    }
                    first = false;
                    out.push_str(&format!("\"{}\":{}", stringify!($field), self.$field));
                )*
            };
        }
        for_each_primitive_count!(emit);
        out.push('}');
        out
    }
}

struct PrimitiveCourtStats {
    name: &'static str,
    expected: u64,
    completed: u64,
    sessions: u64,
    counts: PrimitiveCounts,
    latencies: Latencies,
    trend: TrendSummary,
    wall_ms: u128,
}

impl PrimitiveCourtStats {
    fn new(court: PrimitiveCourt, expected: u64) -> Self {
        Self {
            name: court.name(),
            expected,
            completed: 0,
            sessions: 0,
            counts: PrimitiveCounts::default(),
            latencies: Latencies::default(),
            trend: TrendSummary::default(),
            wall_ms: 0,
        }
    }
}

fn canonical_exe() -> PathBuf {
    fs::canonicalize(std::env::current_exe().expect("current test exe"))
        .expect("canonical test exe")
}

fn controller_spec() -> String {
    format!("{},capture,input", canonical_exe().display())
}

fn status_field<'a>(st: &'a BTreeMap<String, String>, key: &str) -> &'a str {
    st.get(key)
        .unwrap_or_else(|| panic!("missing status field {key}"))
}

fn status_u64(st: &BTreeMap<String, String>, key: &str) -> u64 {
    let raw = status_field(st, key);
    raw.parse()
        .unwrap_or_else(|_| panic!("invalid status field {key}={raw:?}"))
}

fn sorted_ids(st: &BTreeMap<String, String>) -> Vec<u64> {
    let mut ids: Vec<u64> = status_field(st, "active_connection_ids")
        .split(',')
        .filter(|part| !part.is_empty())
        .map(|part| {
            part.parse::<u64>()
                .unwrap_or_else(|_| panic!("invalid connection id {part:?}"))
        })
        .collect();
    ids.sort_unstable();
    ids
}

fn assert_connections_stable(
    st: &BTreeMap<String, String>,
    expected_accepted: u64,
    base_ids: &[u64],
    allow_extra: bool,
    what: &str,
) {
    let accepted = status_u64(st, "accepted_connections");
    assert_eq!(
        accepted, expected_accepted,
        "{what}: accepted_connections changed (unexpected client reconnect)"
    );
    let ids = sorted_ids(st);
    let mut base = base_ids.to_vec();
    base.sort_unstable();
    if allow_extra {
        for id in &base {
            assert!(
                ids.contains(id),
                "{what}: base connection id {id} missing from active ids {ids:?}"
            );
        }
    } else {
        assert_eq!(ids, base, "{what}: active connection ids changed");
    }
    assert_eq!(
        status_u64(st, "active_connections"),
        ids.len() as u64,
        "{what}: active_connections count mismatch"
    );
}

fn wait_quiet(sess: &SessionProc, what: &str) -> BTreeMap<String, String> {
    sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("restoring").is_some_and(|v| v == "0")
                && s.get("in_flight").is_some_and(|v| v == "0")
                && s.get("pending_callbacks").is_some_and(|v| v == "0")
                && s.get("wm_tx_pending").is_some_and(|v| v == "0")
        },
        T,
        what,
    )
}

fn fast_wait_status<F>(sess: &SessionProc, what: &str, mut pred: F) -> BTreeMap<String, String>
where
    F: FnMut(&BTreeMap<String, String>) -> bool,
{
    let deadline = Instant::now() + T;
    loop {
        let st = sess.status();
        if pred(&st) {
            return st;
        }
        if Instant::now() >= deadline {
            panic!(
                "timeout waiting for {what}; last status: phase={:?} epoch={:?} pid={:?} lock={:?} restoring={:?} in_flight={:?}",
                st.get("phase"),
                st.get("epoch"),
                st.get("worker_pid"),
                st.get("lock_phase"),
                st.get("restoring"),
                st.get("in_flight")
            );
        }
        std::thread::sleep(POLL);
    }
}

fn wait_running_epoch(sess: &SessionProc, epoch: u64, what: &str) -> BTreeMap<String, String> {
    fast_wait_status(sess, what, |s| {
        status_field(s, "phase") == "running"
            && status_u64(s, "epoch") == epoch
            && status_u64(s, "worker_pid") > 0
    })
}

fn wait_marker_for_epoch(sess: &SessionProc, epoch: u64, what: &str) -> PathBuf {
    let deadline = Instant::now() + T;
    loop {
        let st = sess.status();
        if status_u64(&st, "epoch") == epoch
            && status_u64(&st, "worker_pid") > 0
            && status_field(&st, "fault_marker") != "-"
        {
            let path = PathBuf::from(status_field(&st, "fault_marker"));
            if path.exists() {
                return path;
            }
        }
        if Instant::now() >= deadline {
            panic!("timeout waiting fault marker epoch {epoch} ({what}); status: {st:?}");
        }
        std::thread::sleep(POLL);
    }
}

fn release_marker(marker: &Path) {
    let mut release = marker.as_os_str().to_os_string();
    release.push(".release");
    fs::write(PathBuf::from(release), b"go\n").expect("write fault release");
}

struct KillTiming {
    started: Instant,
    detect_us: u64,
    next_epoch: u64,
    new_pid: u32,
    quiet: BTreeMap<String, String>,
}

fn kill_idle_and_recover(
    sess: &SessionProc,
    current_epoch: u64,
    current_pid: u32,
    expected_accepted: u64,
    base_ids: &[u64],
    allow_extra: bool,
    what: &str,
) -> KillTiming {
    let started = Instant::now();
    let next = current_epoch + 1;
    sess.kill_worker(Signal::KILL);
    let _ = fast_wait_status(sess, what, |s| {
        status_u64(s, "epoch") >= next || status_field(s, "phase") == "recovering"
    });
    let detect_us = started.elapsed().as_micros() as u64;
    let _ = wait_running_epoch(sess, next, what);
    let quiet = wait_quiet(sess, what);
    let new_pid = status_u64(&quiet, "worker_pid") as u32;
    assert_ne!(new_pid, current_pid, "{what}: replacement pid unchanged");
    assert_connections_stable(&quiet, expected_accepted, base_ids, allow_extra, what);
    KillTiming {
        started,
        detect_us,
        next_epoch: next,
        new_pid,
        quiet,
    }
}

fn kill_paused_start(
    sess: &SessionProc,
    current_epoch: u64,
    current_pid: u32,
    fault: &str,
    restore_pause: bool,
    what: &str,
) -> (Instant, u64, u64, PathBuf, BTreeMap<String, String>) {
    let started = Instant::now();
    let next = current_epoch + 1;
    sess.arm_fault(fault);
    sess.kill_worker(Signal::KILL);
    let marker = wait_marker_for_epoch(sess, next, what);
    let detect_us = started.elapsed().as_micros() as u64;
    let paused = fast_wait_status(sess, what, |s| {
        status_u64(s, "epoch") == next
            && status_u64(s, "worker_pid") > 0
            && status_field(s, "phase") == "recovering"
            && (!restore_pause || status_field(s, "restoring") == "1")
    });
    assert_ne!(
        status_u64(&paused, "worker_pid") as u32,
        current_pid,
        "{what}: paused replacement pid unchanged"
    );
    (started, detect_us, next, marker, paused)
}

#[allow(clippy::too_many_arguments)]
fn release_paused_and_recover(
    sess: &SessionProc,
    started: Instant,
    detect_us: u64,
    next: u64,
    marker: &Path,
    current_pid: u32,
    expected_accepted: u64,
    base_ids: &[u64],
    allow_extra: bool,
    what: &str,
) -> KillTiming {
    release_marker(marker);
    let _ = wait_running_epoch(sess, next, what);
    let quiet = wait_quiet(sess, what);
    let new_pid = status_u64(&quiet, "worker_pid") as u32;
    assert_ne!(new_pid, current_pid, "{what}: replacement pid unchanged");
    assert_connections_stable(&quiet, expected_accepted, base_ids, allow_extra, what);
    KillTiming {
        started,
        detect_us,
        next_epoch: next,
        new_pid,
        quiet,
    }
}

fn inspect_workspace(sess: &SessionProc) -> JsonValue {
    sess.control_cmd(&ControlCommand::Inspect {
        target: InspectTarget::Workspace,
    })
}

fn window_entry_from_ws(ws: &JsonValue, app_id: &str) -> JsonValue {
    array_field(ws, "windows")
        .iter()
        .find(|window| window.field("app_id").and_then(JsonValue::as_str) == Some(app_id))
        .cloned()
        .unwrap_or_else(|| panic!("window {app_id} missing from inspect workspace: {ws:?}"))
}

fn window_id_from_ws(ws: &JsonValue, app_id: &str) -> u64 {
    u64_field(&window_entry_from_ws(ws, app_id), "window_id")
}

fn window_visible(ws: &JsonValue, app_id: &str) -> bool {
    window_entry_from_ws(ws, app_id)
        .field("visible")
        .and_then(JsonValue::as_bool)
        .unwrap_or_else(|| panic!("window {app_id} missing visible field"))
}

fn focused_window_id(ws: &JsonValue) -> Option<u64> {
    array_field(ws, "windows")
        .iter()
        .find(|window| window.field("focused").and_then(JsonValue::as_bool) == Some(true))
        .and_then(|window| window.field("window_id").and_then(JsonValue::as_u64))
}

fn i64_field(value: &JsonValue, name: &str) -> i64 {
    value
        .field(name)
        .and_then(JsonValue::as_i64)
        .unwrap_or_else(|| panic!("missing/non-i64 field {name}: {value:?}"))
}

fn entry_rect(entry: &JsonValue) -> (i32, i32, u32, u32) {
    (
        i64_field(entry, "x") as i32,
        i64_field(entry, "y") as i32,
        u64_field(entry, "width") as u32,
        u64_field(entry, "height") as u32,
    )
}

fn assert_tiled_layout(ws: &JsonValue, app_a: &str, app_b: &str, need_w: u32, need_h: u32) {
    let ra = entry_rect(&window_entry_from_ws(ws, app_a));
    let rb = entry_rect(&window_entry_from_ws(ws, app_b));
    assert!(
        ra.2 >= need_w && ra.3 >= need_h,
        "{app_a} tile {}x{} smaller than content {need_w}x{need_h}",
        ra.2,
        ra.3
    );
    assert!(
        rb.2 >= need_w && rb.3 >= need_h,
        "{app_b} tile {}x{} smaller than content {need_w}x{need_h}",
        rb.2,
        rb.3
    );
    let x_overlap = ra.0 < rb.0 + rb.2 as i32 && rb.0 < ra.0 + ra.2 as i32;
    let y_overlap = ra.1 < rb.1 + rb.3 as i32 && rb.1 < ra.1 + ra.3 as i32;
    assert!(
        !(x_overlap && y_overlap),
        "tiled windows overlap: {app_a}={ra:?} {app_b}={rb:?}"
    );
}

fn apply_and_refresh(
    sess: &SessionProc,
    action: ControlAction,
    what: &str,
) -> (String, u64, JsonValue) {
    let ws = inspect_workspace(sess);
    let session = str_field(&ws, "authority_session_id").to_string();
    let layout = u64_field(&ws, "layout_generation");
    let response = sess.control_cmd(&ControlCommand::Apply {
        action,
        expected_layout_generation: layout,
        expected_session_id: session.clone(),
    });
    assert!(
        bool_field(&response, "ok"),
        "{what}: apply action failed: {response:?}"
    );
    wait_quiet(sess, what);
    let ws2 = inspect_workspace(sess);
    let session2 = str_field(&ws2, "authority_session_id").to_string();
    let layout2 = u64_field(&ws2, "layout_generation");
    (session2, layout2, ws2)
}

fn ensure_focus_app(sess: &SessionProc, app_id: &str) -> (String, u64) {
    let ws = inspect_workspace(sess);
    let session = str_field(&ws, "authority_session_id").to_string();
    let layout = u64_field(&ws, "layout_generation");
    let focused = array_field(&ws, "windows").iter().any(|window| {
        window.field("app_id").and_then(JsonValue::as_str) == Some(app_id)
            && window.field("focused").and_then(JsonValue::as_bool) == Some(true)
    });
    if focused {
        return (session, layout);
    }
    let window_id = window_id_from_ws(&ws, app_id);
    let response = sess.control_cmd(&ControlCommand::Apply {
        action: ControlAction::FocusWindow { window_id },
        expected_layout_generation: layout,
        expected_session_id: session.clone(),
    });
    assert!(
        bool_field(&response, "ok"),
        "focus {app_id} failed: {response:?}"
    );
    wait_quiet(sess, "focus applied");
    let ws2 = inspect_workspace(sess);
    let session2 = str_field(&ws2, "authority_session_id").to_string();
    let layout2 = u64_field(&ws2, "layout_generation");
    assert!(
        layout2 > layout,
        "focus change must advance layout generation ({layout} -> {layout2})"
    );
    (session2, layout2)
}

fn input_cmd(
    sess: &SessionProc,
    window_id: u64,
    session: &str,
    layout: Option<u64>,
    action: InputAction,
) -> (String, JsonValue) {
    let command = ControlCommand::Input {
        window_id,
        expected_layout_generation: layout,
        expected_session_id: session.to_string(),
        action,
    };
    let raw = sess.control(&command.render_request_json());
    let value = validate_response_envelope(raw.trim())
        .unwrap_or_else(|e| panic!("non-canonical input response {raw:?}: {e}"));
    (raw, value)
}

fn input_raw_json(sess: &SessionProc, request: &str) -> (String, JsonValue) {
    let raw = sess.control(request);
    let value = validate_response_envelope(raw.trim())
        .unwrap_or_else(|e| panic!("non-canonical raw input response {raw:?}: {e}"));
    (raw, value)
}

fn assert_input_error(reply: &JsonValue, code: &str) {
    assert!(!bool_field(reply, "ok"), "expected error {code}: {reply:?}");
    assert_eq!(str_field(reply, "op"), "input");
    assert_eq!(str_field(reply, "error"), code);
}

fn assert_input_ok(
    reply: &JsonValue,
    expected_action: &str,
    expected_window_id: u64,
    expected_layout: u64,
) -> u64 {
    assert!(bool_field(reply, "ok"), "input failed: {reply:?}");
    assert_eq!(str_field(reply, "op"), "input");
    assert_eq!(str_field(reply, "input_action"), expected_action);
    assert_eq!(u64_field(reply, "window_id"), expected_window_id);
    let events = u64_field(reply, "dispatched_events");
    let dispatched = bool_field(reply, "dispatched");
    match str_field(reply, "status") {
        "dispatched" => {
            assert!(
                dispatched,
                "dispatched status must set dispatched=true: {reply:?}"
            );
            assert!(
                events > 0,
                "dispatched status must report events: {reply:?}"
            );
        }
        "accepted" => {
            assert!(
                !dispatched,
                "accepted status must not claim dispatch: {reply:?}"
            );
            assert_eq!(
                events, 0,
                "accepted status must report zero events: {reply:?}"
            );
        }
        "consumed" => {
            assert!(
                dispatched,
                "consumed status must set dispatched=true: {reply:?}"
            );
            assert!(events > 0, "consumed status must report events: {reply:?}");
        }
        other => panic!("unexpected input status {other:?}: {reply:?}"),
    }
    assert_eq!(
        u64_field(reply, "geometry_generation"),
        expected_layout,
        "input geometry_generation must equal current layout generation"
    );
    let content = u64_field(reply, "content_generation");
    assert!(content > 0, "input content_generation must be nonzero");
    assert!(
        reply.field("presented").is_none() && reply.field("committed").is_none(),
        "input response must never claim commit/presentation: {reply:?}"
    );
    events
}

fn pattern_oracle(tag: u8, width: u32, height: u32) -> Vec<u8> {
    let layers = [CaptureLayer::pattern(
        0,
        0,
        width,
        height,
        0,
        0,
        width,
        height,
        pattern_pixels(tag, width, height),
    )
    .clipped(0, 0, width, height)];
    capture_oracle_rgb(width, height, &layers)
}

#[allow(clippy::too_many_arguments)]
fn capture_window_ok(
    sess: &SessionProc,
    window_id: u64,
    width: u32,
    height: u32,
    tag: u8,
    expected_session: Option<&str>,
    expected_layout: Option<u64>,
    expected_epoch: u64,
) -> CaptureReply {
    let reply = capture_raw(
        &sess.runtime_dir,
        &capture_request_json(window_id, expected_layout, expected_session),
    );
    assert!(
        bool_field(&reply.value, "ok"),
        "capture failed: {}",
        reply.raw
    );
    let oracle = pattern_oracle(tag, width, height);
    verify_capture_image(&reply, width, height, &oracle);
    assert_eq!(str_field(&reply.value, "freshness"), "fresh_worker");
    assert_eq!(
        str_field(&reply.value, "materializer"),
        "presentation_worker"
    );
    assert_eq!(u64_field(&reply.value, "window_id"), window_id);
    assert_eq!(
        u64_field(&reply.value, "worker_epoch"),
        expected_epoch,
        "capture must be materialized by the current worker epoch"
    );
    assert_eq!(u64_field(&reply.value, "layers"), 1);
    let geometry = u64_field(&reply.value, "geometry_generation");
    let layout = u64_field(&reply.value, "layout_generation");
    assert_eq!(
        geometry, layout,
        "geometry_generation must equal layout_generation"
    );
    if let Some(expected) = expected_layout {
        assert_eq!(
            geometry, expected,
            "capture geometry generation precondition"
        );
    }
    let _ = u64_field(&reply.value, "content_generation");
    reply
}

#[derive(Default)]
struct ContentGen {
    last: Option<u64>,
    dirty: bool,
}

impl ContentGen {
    fn note_commit(&mut self) {
        self.dirty = true;
    }

    fn check_value(&mut self, value: &JsonValue, what: &str) -> u64 {
        let cg = u64_field(value, "content_generation");
        assert!(cg > 0, "{what}: zero content generation");
        if let Some(last) = self.last {
            if self.dirty {
                assert_ne!(
                    cg, last,
                    "{what}: content generation did not change after a content commit"
                );
            } else {
                assert_eq!(
                    cg, last,
                    "{what}: content generation changed without a content commit"
                );
            }
        }
        self.last = Some(cg);
        self.dirty = false;
        cg
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ClientCounts {
    pointer_enters: usize,
    pointer_leaves: usize,
    pointer_motions: usize,
    pointer_buttons: usize,
    keyboard_enters: usize,
    keyboard_leaves: usize,
    keyboard_keys: usize,
    keyboard_modifiers: usize,
    data_selection_events: usize,
    primary_selection_events: usize,
}

fn drain_client(client: &mut SurfaceClient) {
    let _ = client.pump(Duration::from_millis(1));
}

fn client_counts(client: &SurfaceClient) -> ClientCounts {
    ClientCounts {
        pointer_enters: client.pointer_enters().len(),
        pointer_leaves: client.pointer_leaves().len(),
        pointer_motions: client.pointer_motions().len(),
        pointer_buttons: client.pointer_buttons().len(),
        keyboard_enters: client.keyboard_enters().len(),
        keyboard_leaves: client.keyboard_leaves().len(),
        keyboard_keys: client.keyboard_keys().len(),
        keyboard_modifiers: client.keyboard_modifiers().len(),
        data_selection_events: client.data_selection_events().len(),
        primary_selection_events: client.primary_selection_events().len(),
    }
}

fn assert_no_new_events(before: &ClientCounts, after: &ClientCounts, what: &str) {
    assert_eq!(
        after.pointer_enters, before.pointer_enters,
        "{what}: pointer enter leak"
    );
    assert_eq!(
        after.pointer_leaves, before.pointer_leaves,
        "{what}: pointer leave leak"
    );
    assert_eq!(
        after.pointer_motions, before.pointer_motions,
        "{what}: pointer motion leak"
    );
    assert_eq!(
        after.pointer_buttons, before.pointer_buttons,
        "{what}: pointer button leak"
    );
    assert_eq!(
        after.keyboard_enters, before.keyboard_enters,
        "{what}: keyboard enter leak"
    );
    assert_eq!(
        after.keyboard_leaves, before.keyboard_leaves,
        "{what}: keyboard leave leak"
    );
    assert_eq!(
        after.keyboard_keys, before.keyboard_keys,
        "{what}: keyboard key leak"
    );
    assert_eq!(
        after.keyboard_modifiers, before.keyboard_modifiers,
        "{what}: keyboard modifier leak"
    );
    assert_eq!(
        after.data_selection_events, before.data_selection_events,
        "{what}: clipboard selection event leak"
    );
    assert_eq!(
        after.primary_selection_events, before.primary_selection_events,
        "{what}: primary selection event leak"
    );
}

fn assert_no_unrelated_delivery(
    before: &ClientCounts,
    after: &ClientCounts,
    allow_pointer_leave: bool,
    what: &str,
) {
    assert_eq!(
        after.pointer_enters, before.pointer_enters,
        "{what}: unrelated pointer enter"
    );
    assert_eq!(
        after.pointer_motions, before.pointer_motions,
        "{what}: unrelated pointer motion"
    );
    assert_eq!(
        after.pointer_buttons, before.pointer_buttons,
        "{what}: unrelated pointer button"
    );
    if !allow_pointer_leave {
        assert_eq!(
            after.pointer_leaves, before.pointer_leaves,
            "{what}: unrelated pointer leave"
        );
    }
    assert_eq!(
        after.keyboard_enters, before.keyboard_enters,
        "{what}: unrelated keyboard enter"
    );
    assert_eq!(
        after.keyboard_leaves, before.keyboard_leaves,
        "{what}: unrelated keyboard leave"
    );
    assert_eq!(
        after.keyboard_keys, before.keyboard_keys,
        "{what}: unrelated keyboard key"
    );
    assert_eq!(
        after.keyboard_modifiers, before.keyboard_modifiers,
        "{what}: unrelated keyboard modifier"
    );
    assert_eq!(
        after.data_selection_events, before.data_selection_events,
        "{what}: unrelated selection event"
    );
    assert_eq!(
        after.primary_selection_events, before.primary_selection_events,
        "{what}: unrelated primary selection event"
    );
}

fn pick_local_coords(
    rng: &mut SplitMix64,
    origin_x: i32,
    origin_y: i32,
    width: u32,
    height: u32,
    last_global: Option<(i32, i32)>,
) -> (u32, u32) {
    assert!(width > 0 && height > 0);
    let mut x = (rng.next() % u64::from(width)) as u32;
    let y = (rng.next() % u64::from(height)) as u32;
    for _ in 0..8 {
        let gx = origin_x + x as i32;
        let gy = origin_y + y as i32;
        if last_global != Some((gx, gy)) {
            break;
        }
        x = (x + 1) % width;
    }
    (x, y)
}

fn map_toplevel(
    client: &mut SurfaceClient,
    label: usize,
    app_id: &str,
    geometry: (i32, i32, u32, u32),
    tag: u8,
    width: u32,
    height: u32,
) -> Result<(), String> {
    client.create_toplevel(label, app_id)?;
    client.set_window_geometry(
        label,
        geometry.0,
        geometry.1,
        geometry.2 as i32,
        geometry.3 as i32,
    )?;
    client.commit_empty(label)?;
    client.wait_configure(label, 1, T)?;
    client.ack_latest_configure(label)?;
    client.commit_pattern(label, tag, width, height)
}

#[allow(clippy::too_many_arguments)]
fn click_and_verify(
    sess: &SessionProc,
    target: &mut SurfaceClient,
    other: &mut SurfaceClient,
    target_id: u64,
    session: &str,
    layout: u64,
    x: u32,
    y: u32,
    button: u32,
    what: &str,
) -> JsonValue {
    drain_client(target);
    drain_client(other);
    let before_t = client_counts(target);
    let before_o = client_counts(other);
    let (_, reply) = input_cmd(
        sess,
        target_id,
        session,
        Some(layout),
        InputAction::PointerClick { x, y, button },
    );
    let events = assert_input_ok(&reply, "pointer_click", target_id, layout);
    assert!(
        events >= 3,
        "{what}: pointer click dispatched_events={events}"
    );
    target
        .wait_until(
            |s| s.pointer_buttons.len() >= before_t.pointer_buttons + 2,
            T,
            what,
        )
        .unwrap_or_else(|e| panic!("{what}: {e}"));
    let buttons = &target.pointer_buttons()[before_t.pointer_buttons..];
    assert_eq!(buttons[0].1, button, "{what}: press button");
    assert!(buttons[0].2, "{what}: press state");
    assert_eq!(buttons[1].1, button, "{what}: release button");
    assert!(!buttons[1].2, "{what}: release state");
    let enters = &target.pointer_enters()[before_t.pointer_enters..];
    let motions = &target.pointer_motions()[before_t.pointer_motions..];
    let last_pos = motions
        .last()
        .copied()
        .or_else(|| enters.last().map(|event| (event.1, event.2)));
    assert_eq!(
        last_pos,
        Some((f64::from(x), f64::from(y))),
        "{what}: target pointer coordinates"
    );
    if let Some(last_enter) = enters.last() {
        assert_eq!(
            last_enter.0,
            target.surface_id(1).expect("target surface id"),
            "{what}: pointer enter surface"
        );
        assert_eq!(
            (last_enter.1, last_enter.2),
            (f64::from(x), f64::from(y)),
            "{what}: pointer enter coordinates"
        );
    }
    let _ = other.pump(Duration::from_millis(1));
    assert_no_unrelated_delivery(&before_o, &client_counts(other), true, what);
    reply
}

#[allow(clippy::too_many_arguments)]
fn key_and_verify(
    sess: &SessionProc,
    target: &mut SurfaceClient,
    other: &mut SurfaceClient,
    target_id: u64,
    session: &str,
    layout: u64,
    keycode: u32,
    modifiers: u32,
    what: &str,
) -> JsonValue {
    drain_client(target);
    drain_client(other);
    let before_t = client_counts(target);
    let before_o = client_counts(other);
    let (_, reply) = input_cmd(
        sess,
        target_id,
        session,
        Some(layout),
        InputAction::Key { keycode, modifiers },
    );
    let events = assert_input_ok(&reply, "key", target_id, layout);
    assert!(events >= 2, "{what}: key dispatched_events={events}");
    target
        .wait_until(
            |s| s.keyboard_keys.len() >= before_t.keyboard_keys + 2,
            T,
            what,
        )
        .unwrap_or_else(|e| panic!("{what}: {e}"));
    let keys = &target.keyboard_keys()[before_t.keyboard_keys..];
    assert_eq!((keys[0].1, keys[0].2), (keycode, true), "{what}: key press");
    assert_eq!(
        (keys[1].1, keys[1].2),
        (keycode, false),
        "{what}: key release"
    );
    if modifiers != 0 {
        target
            .wait_until(
                |s| s.keyboard_modifiers.len() >= before_t.keyboard_modifiers + 2,
                T,
                what,
            )
            .unwrap_or_else(|e| panic!("{what}: {e}"));
        let mods = &target.keyboard_modifiers()[before_t.keyboard_modifiers..];
        assert_eq!(
            mods.first().map(|m| m.1),
            Some(modifiers),
            "{what}: modifier apply"
        );
        assert_eq!(
            mods.last().map(|m| m.1),
            Some(0),
            "{what}: modifier restore"
        );
    }
    let st = sess.status();
    assert_eq!(
        status_field(&st, "modifiers_active"),
        "0",
        "{what}: modifiers active"
    );
    assert_eq!(status_field(&st, "keys_down"), "0", "{what}: keys down");
    let _ = other.pump(Duration::from_millis(1));
    assert_no_unrelated_delivery(&before_o, &client_counts(other), true, what);
    reply
}

#[allow(clippy::too_many_arguments)]
fn move_and_verify(
    sess: &SessionProc,
    target: &mut SurfaceClient,
    other: &mut SurfaceClient,
    target_id: u64,
    session: &str,
    layout: u64,
    x: u32,
    y: u32,
    what: &str,
) -> JsonValue {
    drain_client(target);
    drain_client(other);
    let before_t = client_counts(target);
    let before_o = client_counts(other);
    let (_, reply) = input_cmd(
        sess,
        target_id,
        session,
        Some(layout),
        InputAction::PointerMove { x, y },
    );
    let events = assert_input_ok(&reply, "pointer_move", target_id, layout);
    assert!(
        events >= 1,
        "{what}: pointer move dispatched_events={events}"
    );
    target
        .wait_until(
            |s| {
                s.pointer_motions.len() > before_t.pointer_motions
                    || s.pointer_enters.len() > before_t.pointer_enters
            },
            T,
            what,
        )
        .unwrap_or_else(|e| panic!("{what}: {e}"));
    let enters = &target.pointer_enters()[before_t.pointer_enters..];
    let motions = &target.pointer_motions()[before_t.pointer_motions..];
    let last_pos = motions
        .last()
        .copied()
        .or_else(|| enters.last().map(|event| (event.1, event.2)));
    assert_eq!(
        last_pos,
        Some((f64::from(x), f64::from(y))),
        "{what}: pointer move coordinates"
    );
    let _ = other.pump(Duration::from_millis(1));
    assert_no_unrelated_delivery(&before_o, &client_counts(other), true, what);
    reply
}

#[allow(clippy::too_many_arguments)]
fn axis_and_verify(
    sess: &SessionProc,
    target: &mut SurfaceClient,
    other: &mut SurfaceClient,
    target_id: u64,
    session: &str,
    layout: u64,
    x: u32,
    y: u32,
    axis: InputAxis,
    value: i32,
    what: &str,
) -> JsonValue {
    drain_client(target);
    drain_client(other);
    let before_t = client_counts(target);
    let before_o = client_counts(other);
    let (_, reply) = input_cmd(
        sess,
        target_id,
        session,
        Some(layout),
        InputAction::PointerAxis { x, y, axis, value },
    );
    let events = assert_input_ok(&reply, "pointer_axis", target_id, layout);
    assert!(
        events >= 1,
        "{what}: pointer axis dispatched_events={events}"
    );
    target
        .wait_until(
            |s| {
                s.pointer_motions.len() > before_t.pointer_motions
                    || s.pointer_enters.len() > before_t.pointer_enters
            },
            T,
            what,
        )
        .unwrap_or_else(|e| panic!("{what}: {e}"));
    let enters = &target.pointer_enters()[before_t.pointer_enters..];
    let motions = &target.pointer_motions()[before_t.pointer_motions..];
    let last_pos = motions
        .last()
        .copied()
        .or_else(|| enters.last().map(|event| (event.1, event.2)));
    assert_eq!(
        last_pos,
        Some((f64::from(x), f64::from(y))),
        "{what}: pointer axis position"
    );
    let _ = other.pump(Duration::from_millis(1));
    assert_no_unrelated_delivery(&before_o, &client_counts(other), true, what);
    reply
}

fn input_key_serial(
    sess: &SessionProc,
    client: &mut SurfaceClient,
    window_id: u64,
    session: &str,
    layout: u64,
    keycode: u32,
) -> u32 {
    drain_client(client);
    let before = client.keyboard_keys().len();
    let (_, reply) = input_cmd(
        sess,
        window_id,
        session,
        Some(layout),
        InputAction::Key {
            keycode,
            modifiers: 0,
        },
    );
    assert_input_ok(&reply, "key", window_id, layout);
    client
        .wait_until(
            |s| s.keyboard_keys.len() >= before + 2,
            T,
            "input key serial delivery",
        )
        .expect("input key serial delivery");
    let keys = &client.keyboard_keys()[before..];
    assert_eq!((keys[0].1, keys[0].2), (keycode, true));
    assert_eq!((keys[1].1, keys[1].2), (keycode, false));
    keys[0].0
}

fn input_pointer_serial(
    sess: &SessionProc,
    client: &mut SurfaceClient,
    window_id: u64,
    session: &str,
    layout: u64,
    x: u32,
    y: u32,
) -> u32 {
    drain_client(client);
    let before = client.pointer_buttons().len();
    let (_, reply) = input_cmd(
        sess,
        window_id,
        session,
        Some(layout),
        InputAction::PointerClick {
            x,
            y,
            button: BTN_LEFT,
        },
    );
    assert_input_ok(&reply, "pointer_click", window_id, layout);
    client
        .wait_until(
            |s| s.pointer_buttons.len() >= before + 2,
            T,
            "input pointer serial delivery",
        )
        .expect("input pointer serial delivery");
    let buttons = &client.pointer_buttons()[before..];
    assert_eq!(buttons[0].1, BTN_LEFT);
    assert!(buttons[0].2);
    assert_eq!(buttons[1].1, BTN_LEFT);
    assert!(!buttons[1].2);
    buttons[0].0
}

fn receive_from_source(
    receiver: &mut SurfaceClient,
    source: &mut SurfaceClient,
    offer_id: u32,
    mime_type: &str,
    source_label: usize,
) -> Result<Vec<u8>, String> {
    let expected = source.source_sends(source_label).len() + 1;
    let read_fd = receiver.begin_receive_offer(offer_id, mime_type)?;
    source.wait_source_send(source_label, expected, T, "clipboard source send")?;
    receiver.read_received(read_fd, T)
}

fn receive_primary_from_source(
    receiver: &mut SurfaceClient,
    source: &mut SurfaceClient,
    offer_id: u32,
    mime_type: &str,
    source_label: usize,
) -> Result<Vec<u8>, String> {
    let expected = source.primary_source_sends(source_label).len() + 1;
    let read_fd = receiver.begin_receive_primary_offer(offer_id, mime_type)?;
    source.wait_primary_source_send(source_label, expected, T, "primary source send")?;
    receiver.read_received(read_fd, T)
}

fn drain_new_offers(client: &mut SurfaceClient, data_from: &mut usize, primary_from: &mut usize) {
    let data_events: Vec<Option<u32>> = client.data_selection_events()[*data_from..].to_vec();
    for id in data_events.into_iter().flatten() {
        client.destroy_offer(id);
    }
    *data_from = client.data_selection_events().len();
    let primary_events: Vec<Option<u32>> =
        client.primary_selection_events()[*primary_from..].to_vec();
    for id in primary_events.into_iter().flatten() {
        client.destroy_primary_offer(id);
    }
    *primary_from = client.primary_selection_events().len();
}

fn assert_no_pixel_leak(sess: &SessionProc, hash: &str) {
    let texts = [
        ("status", sess.ctl("status")),
        ("diagnose", sess.ctl("diagnose")),
        ("journal", sess.ctl("journal")),
        (
            "events",
            sess.control(&ControlCommand::Events { since: 0 }.render_request_json()),
        ),
    ];
    for (name, text) in texts {
        assert!(!text.contains("P6\n"), "{name} leaked encoded pixels");
        assert!(
            !text.contains("image_hash") && !text.contains("image_bytes"),
            "{name} leaked capture metadata"
        );
        assert!(!text.contains(hash), "{name} leaked image hash {hash}");
    }
}

fn assert_no_clipboard_payload_leak(sess: &SessionProc, payload: &str) {
    let texts = [
        ("status", sess.ctl("status")),
        ("diagnose", sess.ctl("diagnose")),
        ("journal", sess.ctl("journal")),
        (
            "events",
            sess.control(&ControlCommand::Events { since: 0 }.render_request_json()),
        ),
    ];
    for (name, text) in texts {
        assert!(
            !text.contains(payload),
            "{name} leaked raw clipboard payload"
        );
    }
}

fn assert_input_redaction(sess: &SessionProc) {
    let events_text = sess.control(&ControlCommand::Events { since: 0 }.render_request_json());
    let events = validate_response_envelope(events_text.trim())
        .expect("canonical events JSON for redaction check");
    let mut agent_events = 0usize;
    for event in array_field(&events, "events") {
        if event.field("kind").and_then(JsonValue::as_str) == Some("agent_input") {
            agent_events += 1;
            assert!(
                event.field("keycode").is_none()
                    && event.field("button").is_none()
                    && event.field("x").is_none()
                    && event.field("y").is_none()
                    && event.field("modifiers").is_none()
                    && event.field("text").is_none(),
                "agent_input event leaked raw input fields: {event:?}"
            );
            assert!(event
                .field("window_id")
                .and_then(JsonValue::as_u64)
                .is_some());
            assert!(event.field("outcome").and_then(JsonValue::as_str).is_some());
            assert!(event
                .field("input_action")
                .and_then(JsonValue::as_str)
                .is_some());
        }
    }
    assert!(agent_events > 0, "expected agent_input journal events");
    let journal = sess.ctl("journal");
    let diagnose = sess.ctl("diagnose");
    let status = sess.ctl("status");
    for (name, text) in [
        ("events", events_text.as_str()),
        ("journal", journal.as_str()),
        ("diagnose", diagnose.as_str()),
        ("status", status.as_str()),
    ] {
        assert!(
            !text.contains("keycode"),
            "{name} leaked raw keycode field name"
        );
    }
    for (name, text) in [
        ("events", events_text.as_str()),
        ("journal", journal.as_str()),
    ] {
        assert!(
            !text.contains("button") && !text.contains("modifiers"),
            "{name} leaked raw input field names"
        );
    }
}

fn seeded_color(seed: u64) -> [u8; 4] {
    let v = mix64(seed);
    let color = [
        ((v & 0xFF) as u8) | 1,
        (((v >> 8) & 0xFF) as u8) | 1,
        (((v >> 16) & 0xFF) as u8) | 1,
        0xFF,
    ];
    if color == SECURE_BLANK || color == LOCK_COL {
        [0x33, 0x44, 0x55, 0xFF]
    } else {
        color
    }
}

fn wait_output_solid(sess: &SessionProc, min_epoch: u64, color: [u8; 4], what: &str) -> u64 {
    let expected = solid_pixels(color, OUTPUT_WIDTH, OUTPUT_HEIGHT);
    let deadline = Instant::now() + T;
    loop {
        if let Some((header, pixels)) = sess.read_output() {
            if header.epoch >= min_epoch && header.seq > 0 && pixels == expected {
                return header.epoch;
            }
        }
        if Instant::now() >= deadline {
            let got = sess
                .read_output()
                .map(|(header, pixels)| (header.epoch, header.seq, pixels == expected));
            panic!("timeout waiting output solid {what}; got {got:?}");
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn wait_output_not_solid(sess: &SessionProc, min_epoch: u64, forbidden: [u8; 4], what: &str) {
    let solid = solid_pixels(forbidden, OUTPUT_WIDTH, OUTPUT_HEIGHT);
    let deadline = Instant::now() + T;
    loop {
        if let Some((header, pixels)) = sess.read_output() {
            if header.epoch >= min_epoch && header.seq > 0 && pixels != solid {
                return;
            }
        }
        if Instant::now() >= deadline {
            panic!("timeout waiting output not solid {what}");
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn next_pattern_tag(current: u8, global_index: u64) -> u8 {
    let mut tag = current
        .wrapping_add(1)
        .wrapping_add((global_index & 0x1f) as u8);
    if tag == current || tag == 0 {
        tag = current.wrapping_add(1);
        if tag == 0 {
            tag = 1;
        }
    }
    tag
}

// ---------------------------------------------------------------------------
// Court 1: primitive_input (30,000 recoveries)
// ---------------------------------------------------------------------------
fn run_primitive_input(range: Range<u64>, deadline: &Deadline, court: &mut PrimitiveCourtStats) {
    if range.is_empty() || deadline.expired() {
        return;
    }
    let len = range_len(&range);
    let mut sess = SessionProc::launch_wm_with_controller_spec(1000, 3000, &controller_spec());
    wait_running_epoch(&sess, 1, "primitive input initial running");
    wait_quiet(&sess, "primitive input initial quiet");
    court.sessions += 1;

    let mut counts = PrimitiveCounts::default();
    let mut a = SurfaceClient::connect(&sess.socket_path, true).expect("connect input a");
    map_toplevel(&mut a, 1, APP_IN_A, (0, 0, IN_W, IN_H), 11, IN_W, IN_H).expect("map input a");
    wait_quiet(&sess, "input a mapped");
    let mut b = SurfaceClient::connect(&sess.socket_path, true).expect("connect input b");
    map_toplevel(&mut b, 1, APP_IN_B, (0, 0, IN_W, IN_H), 12, IN_W, IN_H).expect("map input b");
    wait_quiet(&sess, "input b mapped");

    let ws = inspect_workspace(&sess);
    let a_id = window_id_from_ws(&ws, APP_IN_A);
    let b_id = window_id_from_ws(&ws, APP_IN_B);
    assert_tiled_layout(&ws, APP_IN_A, APP_IN_B, IN_W, IN_H);
    let base_status = sess.status();
    let base_ids = sorted_ids(&base_status);
    let expected_accepted = status_u64(&base_status, "accepted_connections");
    let mut current_epoch = status_u64(&base_status, "epoch");
    let mut current_pid = status_u64(&base_status, "worker_pid") as u32;
    let mut trend = TrendCollector::new(len);
    let mut cg_a = ContentGen::default();
    let mut cg_b = ContentGen::default();
    let mut last_pointer_global: Option<(i32, i32)> = None;

    for (ordinal, global_index) in range.enumerate() {
        if deadline.expired() {
            break;
        }
        let mut rng = SplitMix64(seed_for_primitive(PrimitiveCourt::Input, global_index));
        let ws = inspect_workspace(&sess);
        let mut session = str_field(&ws, "authority_session_id").to_string();
        let mut layout = u64_field(&ws, "layout_generation");
        assert_eq!(
            u64_field(&window_entry_from_ws(&ws, APP_IN_A), "window_id"),
            a_id
        );
        assert_eq!(
            u64_field(&window_entry_from_ws(&ws, APP_IN_B), "window_id"),
            b_id
        );
        assert!(window_visible(&ws, APP_IN_A) && window_visible(&ws, APP_IN_B));
        assert_tiled_layout(&ws, APP_IN_A, APP_IN_B, IN_W, IN_H);

        let target_is_a = (rng.next() & 1) == 0;
        let (target_app, other_app, target_id, other_id) = if target_is_a {
            (APP_IN_A, APP_IN_B, a_id, b_id)
        } else {
            (APP_IN_B, APP_IN_A, b_id, a_id)
        };
        let target_entry = window_entry_from_ws(&ws, target_app);
        let (tx, ty, _, _) = entry_rect(&target_entry);

        // Reborrow the clients for this iteration's target/other roles; the
        // disjoint splits end at the closing brace of this block.
        let action_roll = rng.next() % 10;
        {
            let (target, other) = if target_is_a {
                (&mut a, &mut b)
            } else {
                (&mut b, &mut a)
            };
            let cg = if target_is_a { &mut cg_a } else { &mut cg_b };
            match action_roll {
                0..=3 => {
                    let button = [BTN_LEFT, 273, 274][(rng.next() % 3) as usize];
                    let (x, y) =
                        pick_local_coords(&mut rng, tx, ty, IN_W, IN_H, last_pointer_global);
                    let reply = click_and_verify(
                        &sess,
                        target,
                        other,
                        target_id,
                        &session,
                        layout,
                        x,
                        y,
                        button,
                        "input core click",
                    );
                    cg.check_value(&reply, "input core click");
                    last_pointer_global = Some((tx + x as i32, ty + y as i32));
                    counts.input_pointer_clicks += 1;
                }
                4..=6 => {
                    let (session2, layout2) = ensure_focus_app(&sess, target_app);
                    session = session2;
                    layout = layout2;
                    let keycode = [KEY_A, KEY_H, KEY_I][(rng.next() % 3) as usize];
                    let modifiers = [0, MOD_SHIFT, MOD_ALT][(rng.next() % 3) as usize];
                    let reply = key_and_verify(
                        &sess,
                        target,
                        other,
                        target_id,
                        &session,
                        layout,
                        keycode,
                        modifiers,
                        "input core key",
                    );
                    cg.check_value(&reply, "input core key");
                    counts.input_keys += 1;
                }
                7..=8 => {
                    let (x, y) =
                        pick_local_coords(&mut rng, tx, ty, IN_W, IN_H, last_pointer_global);
                    let reply = move_and_verify(
                        &sess,
                        target,
                        other,
                        target_id,
                        &session,
                        layout,
                        x,
                        y,
                        "input core move",
                    );
                    cg.check_value(&reply, "input core move");
                    last_pointer_global = Some((tx + x as i32, ty + y as i32));
                    counts.input_moves += 1;
                }
                _ => {
                    let (x, y) =
                        pick_local_coords(&mut rng, tx, ty, IN_W, IN_H, last_pointer_global);
                    let axis = if rng.next() & 1 == 0 {
                        InputAxis::Vertical
                    } else {
                        InputAxis::Horizontal
                    };
                    let value = [-1, 1, 2][(rng.next() % 3) as usize];
                    let reply = axis_and_verify(
                        &sess,
                        target,
                        other,
                        target_id,
                        &session,
                        layout,
                        x,
                        y,
                        axis,
                        value,
                        "input core axis",
                    );
                    cg.check_value(&reply, "input core axis");
                    last_pointer_global = Some((tx + x as i32, ty + y as i32));
                    counts.input_axes += 1;
                }
            }
            let _ = other.pump(Duration::from_millis(1));
            let _ = target.pump(Duration::from_millis(1));

            // Seed one rejection boundary with no wrong-window delivery.
            let reject_roll = rng.next() % 10;
            let before_t = client_counts(target);
            let before_o = client_counts(other);
            let click = |x, y| InputAction::PointerClick {
                x,
                y,
                button: BTN_LEFT,
            };
            let rejected = match reject_roll {
                0 => {
                    let (_, reply) = input_cmd(&sess, target_id, "wrongsession", None, click(5, 5));
                    assert_input_error(&reply, "stale_session");
                    counts.input_rejects_stale_session += 1;
                    reply
                }
                1 => {
                    let stale = if layout == 0 { 1 } else { layout - 1 };
                    let (_, reply) =
                        input_cmd(&sess, target_id, &session, Some(stale), click(5, 5));
                    assert_input_error(&reply, "stale_layout_generation");
                    counts.input_rejects_stale_layout += 1;
                    reply
                }
                2 => {
                    let (_, reply) = input_cmd(&sess, 9_999_999, &session, None, click(1, 1));
                    assert_input_error(&reply, "unknown_window");
                    counts.input_rejects_unknown_window += 1;
                    reply
                }
                3 => {
                    let (_, reply) =
                        input_cmd(&sess, target_id, &session, Some(layout), click(IN_W, 5));
                    assert_input_error(&reply, "invalid_target");
                    counts.input_rejects_invalid_target += 1;
                    reply
                }
                4 => {
                    let (_, reply) = input_raw_json(
                        &sess,
                        &format!(
                            r#"{{"protocol_version":5,"op":"input","window_id":0,"expected_session_id":"{session}","action":{{"action":"pointer_move","x":1,"y":1}}}}"#
                        ),
                    );
                    assert_input_error(&reply, "invalid_target");
                    counts.input_rejects_invalid_target += 1;
                    reply
                }
                5 => {
                    let (session2, layout2) = ensure_focus_app(&sess, other_app);
                    session = session2;
                    layout = layout2;
                    let _ = target.pump(Duration::from_millis(1));
                    let _ = other.pump(Duration::from_millis(1));
                    let before_t = client_counts(target);
                    let before_o = client_counts(other);
                    let (_, reply) = input_cmd(
                        &sess,
                        target_id,
                        &session,
                        Some(layout),
                        InputAction::Key {
                            keycode: KEY_A,
                            modifiers: 0,
                        },
                    );
                    assert_input_error(&reply, "not_focused");
                    let _ = target.pump(Duration::from_millis(1));
                    let _ = other.pump(Duration::from_millis(1));
                    assert_no_new_events(
                        &before_t,
                        &client_counts(target),
                        "input not-focused target",
                    );
                    assert_no_new_events(
                        &before_o,
                        &client_counts(other),
                        "input not-focused focused client",
                    );
                    counts.input_rejects_not_focused += 1;
                    reply
                }
                6 => {
                    let (_, reply) = input_raw_json(
                        &sess,
                        &format!(
                            r#"{{"protocol_version":4,"op":"input","window_id":{target_id},"expected_session_id":"{session}","action":{{"action":"pointer_move","x":1,"y":1}}}}"#
                        ),
                    );
                    assert_input_error(&reply, "unsupported_version");
                    counts.input_rejects_unsupported_version += 1;
                    reply
                }
                7 => {
                    let (_, reply) = input_raw_json(
                        &sess,
                        &format!(
                            r#"{{"protocol_version":5,"op":"input","window_id":{target_id},"expected_session_id":"{session}","action":{{"action":"bogus"}}}}"#
                        ),
                    );
                    assert_input_error(&reply, "invalid_action");
                    counts.input_rejects_invalid_action += 1;
                    reply
                }
                8 => {
                    let (_, reply) = input_raw_json(
                        &sess,
                        &format!(
                            r#"{{"protocol_version":5,"op":"input","window_id":{target_id},"action":{{"action":"pointer_move","x":1,"y":1}}}}"#
                        ),
                    );
                    assert_input_error(&reply, "invalid_request");
                    counts.input_rejects_invalid_request += 1;
                    reply
                }
                _ => {
                    let (session2, layout2, _ws2) = apply_and_refresh(
                        &sess,
                        ControlAction::SwitchWorkspace {
                            target_workspace: 2,
                        },
                        "input hidden switch",
                    );
                    session = session2;
                    layout = layout2;
                    let ws_h = inspect_workspace(&sess);
                    assert!(!window_visible(&ws_h, target_app));
                    let _ = target.pump(Duration::from_millis(1));
                    let _ = other.pump(Duration::from_millis(1));
                    let before_t = client_counts(target);
                    let before_o = client_counts(other);
                    let (_, reply) =
                        input_cmd(&sess, target_id, &session, Some(layout), click(5, 5));
                    assert_input_error(&reply, "no_target");
                    let _ = target.pump(Duration::from_millis(1));
                    let _ = other.pump(Duration::from_millis(1));
                    assert_no_new_events(&before_t, &client_counts(target), "input hidden target");
                    assert_no_new_events(&before_o, &client_counts(other), "input hidden other");
                    let (_session3, _layout3, _ws3) = apply_and_refresh(
                        &sess,
                        ControlAction::SwitchWorkspace {
                            target_workspace: 1,
                        },
                        "input hidden back",
                    );
                    let ws_b = inspect_workspace(&sess);
                    assert!(window_visible(&ws_b, target_app) && window_visible(&ws_b, other_app));
                    counts.input_hidden_workspace_checks += 1;
                    counts.input_hidden_rejects += 1;
                    reply
                }
            };
            let _ = rejected;
            if reject_roll != 5 && reject_roll != 9 {
                let _ = target.pump(Duration::from_millis(1));
                let _ = other.pump(Duration::from_millis(1));
                assert_no_new_events(&before_t, &client_counts(target), "input rejection target");
                assert_no_new_events(&before_o, &client_counts(other), "input rejection other");
            }
        }

        // Current authoritative metadata before the worker kill.
        let ws_pre = inspect_workspace(&sess);
        session = str_field(&ws_pre, "authority_session_id").to_string();
        layout = u64_field(&ws_pre, "layout_generation");
        assert!(window_visible(&ws_pre, target_app));
        let pre_kill_layout = layout;
        let pre_kill_session = session.clone();

        let mut kill_roll = rng.next() % 8;
        if kill_roll == 4 && global_index % 2 != 0 {
            kill_roll = 0;
        }
        let timing = match kill_roll {
            4 => {
                // Commit content immediately before SIGKILL so the kill lands
                // while a frame/commit is pending.
                let commit_tag = next_pattern_tag((global_index & 0x3f) as u8 + 1, global_index);
                {
                    let (target, _) = if target_is_a {
                        (&mut a, &mut b)
                    } else {
                        (&mut b, &mut a)
                    };
                    target
                        .commit_pattern(1, commit_tag, IN_W, IN_H)
                        .expect("input active commit before kill");
                }
                if target_is_a {
                    cg_a.note_commit();
                } else {
                    cg_b.note_commit();
                }
                counts.active_kills += 1;
                kill_idle_and_recover(
                    &sess,
                    current_epoch,
                    current_pid,
                    expected_accepted,
                    &base_ids,
                    false,
                    "input active kill recovery",
                )
            }
            5 | 6 => {
                let (fault, restore) = if kill_roll == 5 {
                    ("before_ready_pause", false)
                } else {
                    ("restore_pause", true)
                };
                let (started, detect_us, next, marker, paused) = kill_paused_start(
                    &sess,
                    current_epoch,
                    current_pid,
                    fault,
                    restore,
                    "input paused recovery",
                );
                assert_connections_stable(
                    &paused,
                    expected_accepted,
                    &base_ids,
                    false,
                    "input paused connections",
                );
                // Authority input dispatch is worker-independent while the
                // replacement worker is paused in recovery/restore.
                let ws_p = inspect_workspace(&sess);
                let (px, py, _, _) = entry_rect(&window_entry_from_ws(&ws_p, target_app));
                let (cx, cy) = pick_local_coords(&mut rng, px, py, IN_W, IN_H, last_pointer_global);
                {
                    let (target, other) = if target_is_a {
                        (&mut a, &mut b)
                    } else {
                        (&mut b, &mut a)
                    };
                    let reply = click_and_verify(
                        &sess,
                        target,
                        other,
                        target_id,
                        &pre_kill_session,
                        pre_kill_layout,
                        cx,
                        cy,
                        BTN_LEFT,
                        "input paused recovery click",
                    );
                    if target_is_a {
                        cg_a.check_value(&reply, "input paused recovery");
                    } else {
                        cg_b.check_value(&reply, "input paused recovery");
                    }
                    counts.paused_recovery_actions += 1;
                }
                last_pointer_global = Some((px + cx as i32, py + cy as i32));
                if restore {
                    counts.paused_kills += 1;
                } else {
                    counts.pre_ready_paused_kills += 1;
                }
                release_paused_and_recover(
                    &sess,
                    started,
                    detect_us,
                    next,
                    &marker,
                    current_pid,
                    expected_accepted,
                    &base_ids,
                    false,
                    "input paused release recovery",
                )
            }
            _ => {
                counts.idle_kills += 1;
                kill_idle_and_recover(
                    &sess,
                    current_epoch,
                    current_pid,
                    expected_accepted,
                    &base_ids,
                    false,
                    "input idle kill recovery",
                )
            }
        };
        current_epoch = timing.next_epoch;
        current_pid = timing.new_pid;
        assert_eq!(status_u64(&timing.quiet, "epoch"), current_epoch);

        let ws_r = inspect_workspace(&sess);
        session = str_field(&ws_r, "authority_session_id").to_string();
        layout = u64_field(&ws_r, "layout_generation");
        assert_eq!(
            layout, pre_kill_layout,
            "worker recovery must preserve layout generation"
        );
        assert_eq!(session, pre_kill_session);
        assert_eq!(
            u64_field(&window_entry_from_ws(&ws_r, APP_IN_A), "window_id"),
            a_id
        );
        assert_eq!(
            u64_field(&window_entry_from_ws(&ws_r, APP_IN_B), "window_id"),
            b_id
        );
        assert!(window_visible(&ws_r, target_app));

        // First verified recovered continued operation: targeted input reaches
        // the same target under the preserved layout generation.
        let follow_x;
        let follow_y;
        {
            let (tx2, ty2, _, _) = entry_rect(&window_entry_from_ws(&ws_r, target_app));
            let (cx, cy) = pick_local_coords(&mut rng, tx2, ty2, IN_W, IN_H, last_pointer_global);
            follow_x = tx2 + cx as i32;
            follow_y = ty2 + cy as i32;
            let (target, other) = if target_is_a {
                (&mut a, &mut b)
            } else {
                (&mut b, &mut a)
            };
            let reply = click_and_verify(
                &sess,
                target,
                other,
                target_id,
                &session,
                layout,
                cx,
                cy,
                BTN_LEFT,
                "input post-recovery click",
            );
            if target_is_a {
                cg_a.check_value(&reply, "input post-recovery click");
            } else {
                cg_b.check_value(&reply, "input post-recovery click");
            }
            counts.post_recovery_verified += 1;
            counts.input_pointer_clicks += 1;
        }
        last_pointer_global = Some((follow_x, follow_y));
        let recover_us = timing.started.elapsed().as_micros() as u64;
        court.latencies.push(timing.detect_us, recover_us);
        court.completed += 1;

        // A post-recovery layout-changing focus command advances layout
        // generation; pre-kill generation-pinned request is stale and rejected.
        let focused = focused_window_id(&ws_r);
        let bump_focus = if focused == Some(target_id) {
            other_id
        } else if focused == Some(other_id) {
            target_id
        } else {
            a_id
        };
        let (session_bump, layout_bump, _ws_bump) = apply_and_refresh(
            &sess,
            ControlAction::FocusWindow {
                window_id: bump_focus,
            },
            "input post-recovery layout bump",
        );
        assert!(
            layout_bump > pre_kill_layout,
            "post-recovery focus change must advance layout generation"
        );
        {
            let (target, other) = if target_is_a {
                (&mut a, &mut b)
            } else {
                (&mut b, &mut a)
            };
            let _ = target.pump(Duration::from_millis(1));
            let _ = other.pump(Duration::from_millis(1));
            let before_t = client_counts(target);
            let before_o = client_counts(other);
            let (_, reply) = input_cmd(
                &sess,
                target_id,
                &session_bump,
                Some(pre_kill_layout),
                InputAction::PointerClick {
                    x: 5,
                    y: 5,
                    button: BTN_LEFT,
                },
            );
            assert_input_error(&reply, "stale_layout_generation");
            assert_eq!(
                u64_field(&reply, "expected_layout_generation"),
                pre_kill_layout
            );
            assert_eq!(u64_field(&reply, "current_layout_generation"), layout_bump);
            let _ = target.pump(Duration::from_millis(1));
            let _ = other.pump(Duration::from_millis(1));
            assert_no_new_events(
                &before_t,
                &client_counts(target),
                "input stale pre-kill target",
            );
            assert_no_new_events(
                &before_o,
                &client_counts(other),
                "input stale pre-kill other",
            );
            counts.stale_pre_kill_rejects += 1;
        }
        if global_index % 256 == 0 {
            assert_input_redaction(&sess);
            counts.input_journal_redaction_checks += 1;
        }
        trend.maybe_sample(ordinal as u64, &sess);
    }

    sess.quit();
    court.trend.merge(trend.finish("primitive_input"));
    court.counts.merge(&counts);
    assert_eq!(counts.forbidden_frames(), 0);
    assert_eq!(counts.zero_invariant_total(), 0);
}

// ---------------------------------------------------------------------------
// Court 2: primitive_capture (25,000 recoveries)
// ---------------------------------------------------------------------------
fn run_primitive_capture(range: Range<u64>, deadline: &Deadline, court: &mut PrimitiveCourtStats) {
    if range.is_empty() || deadline.expired() {
        return;
    }
    let len = range_len(&range);
    let mut sess = SessionProc::launch_wm_with_controller_spec(1000, 3000, &controller_spec());
    wait_running_epoch(&sess, 1, "primitive capture initial running");
    wait_quiet(&sess, "primitive capture initial quiet");
    court.sessions += 1;

    let mut counts = PrimitiveCounts::default();
    let mut target = SurfaceClient::connect(&sess.socket_path, true).expect("connect capture");
    map_toplevel(
        &mut target,
        1,
        APP_CAP,
        (0, 0, CAP_W, CAP_H),
        41,
        CAP_W,
        CAP_H,
    )
    .expect("map capture target");
    wait_quiet(&sess, "capture target mapped");
    let ws0 = inspect_workspace(&sess);
    let window_id = window_id_from_ws(&ws0, APP_CAP);
    let base_status = sess.status();
    let base_ids = sorted_ids(&base_status);
    let base_ids_sorted = base_ids.clone();
    let mut expected_accepted = status_u64(&base_status, "accepted_connections");
    let mut current_epoch = status_u64(&base_status, "epoch");
    let mut current_pid = status_u64(&base_status, "worker_pid") as u32;
    let mut trend = TrendCollector::new(len);
    let mut tag: u8 = 41;
    let mut cg = ContentGen::default();

    for (ordinal, global_index) in range.enumerate() {
        if deadline.expired() {
            break;
        }
        let mut rng = SplitMix64(seed_for_primitive(PrimitiveCourt::Capture, global_index));
        let ws = inspect_workspace(&sess);
        let session = str_field(&ws, "authority_session_id").to_string();
        let mut layout = u64_field(&ws, "layout_generation");
        let entry_t = window_entry_from_ws(&ws, APP_CAP);
        assert_eq!(u64_field(&entry_t, "window_id"), window_id);
        assert!(window_visible(&ws, APP_CAP));

        // Periodic content-only commit (small, bounded buffer growth): oracle
        // and content_generation must follow committed content.
        if global_index % 16 == 0 {
            let new_tag = next_pattern_tag(tag, global_index);
            target
                .commit_pattern(1, new_tag, CAP_W, CAP_H)
                .expect("capture content commit");
            wait_quiet(&sess, "capture content commit");
            tag = new_tag;
            cg.note_commit();
            let ws2 = inspect_workspace(&sess);
            layout = u64_field(&ws2, "layout_generation");
        }

        let (req_session, req_layout) = if global_index % 16 == 0 {
            (None, None)
        } else {
            (Some(session.as_str()), Some(layout))
        };
        let core = capture_window_ok(
            &sess,
            window_id,
            CAP_W,
            CAP_H,
            tag,
            req_session,
            req_layout,
            current_epoch,
        );
        cg.check_value(&core.value, "capture core");
        counts.captures_ok += 1;
        counts.captures_fresh_worker += 1;
        counts.capture_stale_completion_checks += 1;

        // Seeded rejections; periodic temporary target destroy/unmap plus
        // optional lock engagement/rejection.
        if global_index % 64 == 0 {
            map_toplevel(&mut target, 100, APP_CAP_TMP, (0, 0, 64, 48), 90, 64, 48)
                .expect("map temp capture destroy");
            wait_quiet(&sess, "temp capture destroy mapped");
            let ws_t = inspect_workspace(&sess);
            let tmp_id = window_id_from_ws(&ws_t, APP_CAP_TMP);
            let _ = capture_window_ok(&sess, tmp_id, 64, 48, 90, None, None, current_epoch);
            target
                .destroy_surface_group(100)
                .expect("destroy temp capture target");
            wait_quiet(&sess, "temp capture destroy gone");
            let dead = capture_raw(&sess.runtime_dir, &capture_request_json(tmp_id, None, None));
            assert_capture_error(&dead, "unknown_window");
            counts.capture_rejects_unknown_window += 1;
            let ws_after = inspect_workspace(&sess);
            layout = u64_field(&ws_after, "layout_generation");
        } else if global_index % 64 == 32 {
            map_toplevel(&mut target, 101, APP_CAP_UNMAP, (0, 0, 64, 48), 91, 64, 48)
                .expect("map temp capture unmap");
            wait_quiet(&sess, "temp capture unmap mapped");
            let ws_t = inspect_workspace(&sess);
            let unmap_id = window_id_from_ws(&ws_t, APP_CAP_UNMAP);
            target.commit_null(101).expect("unmap temp capture target");
            wait_quiet(&sess, "temp capture unmapped");
            let gone = capture_raw(
                &sess.runtime_dir,
                &capture_request_json(unmap_id, None, None),
            );
            assert_capture_error(&gone, "window_gone");
            counts.capture_rejects_window_gone += 1;
            target
                .destroy_surface_group(101)
                .expect("destroy temp unmap target");
            wait_quiet(&sess, "temp capture unmap destroyed");
            let ws_after = inspect_workspace(&sess);
            layout = u64_field(&ws_after, "layout_generation");
        } else {
            match rng.next() % 8 {
                0 => {
                    let r = capture_raw(
                        &sess.runtime_dir,
                        &capture_request_json(window_id, Some(layout), Some("wrongsession")),
                    );
                    assert_capture_error(&r, "stale_session");
                    counts.capture_rejects_stale_session += 1;
                }
                1 => {
                    let stale = if layout == 0 { 1 } else { layout - 1 };
                    let r = capture_raw(
                        &sess.runtime_dir,
                        &capture_request_json(window_id, Some(stale), Some(&session)),
                    );
                    assert_capture_error(&r, "stale_layout_generation");
                    counts.capture_rejects_stale_layout += 1;
                }
                2 => {
                    let r = capture_raw(
                        &sess.runtime_dir,
                        &capture_request_json(9_999_999, None, None),
                    );
                    assert_capture_error(&r, "unknown_window");
                    counts.capture_rejects_unknown_window += 1;
                }
                3 => {
                    let r = capture_raw(
                        &sess.runtime_dir,
                        r#"{"protocol_version":5,"op":"capture","window_id":0}"#,
                    );
                    assert_capture_error(&r, "invalid_target");
                    counts.capture_rejects_invalid_target += 1;
                }
                4 => {
                    let r = capture_raw(
                        &sess.runtime_dir,
                        &format!(
                            r#"{{"protocol_version":5,"op":"capture","window_id":{window_id},"unexpected":1}}"#
                        ),
                    );
                    assert_capture_error(&r, "invalid_request");
                    counts.capture_rejects_invalid_request += 1;
                }
                5 => {
                    let r = capture_raw(
                        &sess.runtime_dir,
                        &format!(
                            r#"{{"protocol_version":4,"op":"capture","window_id":{window_id}}}"#
                        ),
                    );
                    assert_capture_error(&r, "unsupported_version");
                    counts.capture_rejects_unsupported_version += 1;
                }
                6 => {
                    let stale = layout.saturating_add(97);
                    let r = capture_raw(
                        &sess.runtime_dir,
                        &capture_request_json(window_id, Some(stale), Some(&session)),
                    );
                    assert_capture_error(&r, "stale_layout_generation");
                    counts.capture_rejects_stale_layout += 1;
                }
                _ => {
                    let r = capture_raw(
                        &sess.runtime_dir,
                        &capture_request_json(window_id, None, Some("wrongsession")),
                    );
                    assert_capture_error(&r, "stale_session");
                    counts.capture_rejects_stale_session += 1;
                }
            }
        }

        // Hidden workspace: capture retains hierarchy/content; target-bound
        // pointer input to hidden target rejects without redirect.
        if global_index % 8 == 4 {
            let (sess_h, layout_h, _ws_h) = apply_and_refresh(
                &sess,
                ControlAction::SwitchWorkspace {
                    target_workspace: 2,
                },
                "capture hidden switch",
            );
            assert_eq!(sess_h, session);
            assert!(layout_h > layout, "workspace switch must advance layout");
            let ws_h = inspect_workspace(&sess);
            assert_eq!(
                u64_field(&window_entry_from_ws(&ws_h, APP_CAP), "workspace"),
                1
            );
            assert!(!window_visible(&ws_h, APP_CAP));
            let hidden = capture_window_ok(
                &sess,
                window_id,
                CAP_W,
                CAP_H,
                tag,
                Some(&sess_h),
                Some(layout_h),
                current_epoch,
            );
            cg.check_value(&hidden.value, "capture hidden");
            assert_eq!(u64_field(&hidden.value, "geometry_generation"), layout_h);
            counts.capture_hidden_ok += 1;
            let _ = target.pump(Duration::from_millis(1));
            let before_hidden = client_counts(&target);
            let (_, hidden_in) = input_cmd(
                &sess,
                window_id,
                &sess_h,
                Some(layout_h),
                InputAction::PointerClick {
                    x: 3,
                    y: 4,
                    button: BTN_LEFT,
                },
            );
            assert_input_error(&hidden_in, "no_target");
            let _ = target.pump(Duration::from_millis(1));
            assert_no_new_events(
                &before_hidden,
                &client_counts(&target),
                "capture hidden input rejection",
            );
            counts.capture_hidden_input_rejects += 1;
            let (sess_b, _layout_b, _ws_b) = apply_and_refresh(
                &sess,
                ControlAction::SwitchWorkspace {
                    target_workspace: 1,
                },
                "capture hidden back",
            );
            assert_eq!(sess_b, session);
            let ws_b = inspect_workspace(&sess);
            assert!(window_visible(&ws_b, APP_CAP));
        }

        // Occasional lock cycle: capture in engaging/locked rejects `locked`.
        if global_index % 128 == 64 {
            let mut lock =
                LockFixtureClient::connect(&sess.lock_socket_path, false).expect("capture lock");
            expected_accepted += 1;
            lock.request_lock().expect("capture lock request");
            let engaging = fast_wait_status(&sess, "capture lock engaging", |s| {
                status_field(s, "lock_phase") == "engaging"
                    && status_field(s, "locked") == "1"
                    && status_u64(s, "lock_outputs_secure_verified") == 0
            });
            assert_connections_stable(
                &engaging,
                expected_accepted,
                &base_ids,
                true,
                "capture lock engaging",
            );
            let engaging_cap = capture_raw(
                &sess.runtime_dir,
                &capture_request_json(window_id, None, None),
            );
            assert_capture_error(&engaging_cap, "locked");
            counts.capture_rejects_locked += 1;
            lock.get_lock_surface().expect("capture lock surface");
            let configure = lock.wait_lock_configure(T).expect("capture lock configure");
            assert_ne!(configure.serial, 0);
            lock.ack_configure(configure.serial)
                .expect("capture ack lock configure");
            lock.commit_lock_solid(LOCK_COL, OUTPUT_WIDTH, OUTPUT_HEIGHT, T)
                .expect("capture commit lock solid");
            lock.wait_locked(T).expect("capture lock locked event");
            let locked_cap = capture_raw(
                &sess.runtime_dir,
                &capture_request_json(window_id, None, None),
            );
            assert_capture_error(&locked_cap, "locked");
            counts.capture_rejects_locked += 1;
            lock.unlock_and_destroy().expect("capture unlock");
            sess.wait_status(
                |s| {
                    s.get("lock_phase").is_some_and(|v| v == "unlocked")
                        && s.get("locked").is_some_and(|v| v == "0")
                },
                T,
                "capture unlock",
            );
            wait_quiet(&sess, "capture unlock quiet");
            drop(lock);
            fast_wait_status(&sess, "capture lock cleanup", |s| {
                status_u64(s, "active_connections") == base_ids.len() as u64
                    && sorted_ids(s) == base_ids_sorted
                    && status_u64(s, "accepted_connections") == expected_accepted
            });
            let ws_l = inspect_workspace(&sess);
            layout = u64_field(&ws_l, "layout_generation");
            let post_lock = capture_window_ok(
                &sess,
                window_id,
                CAP_W,
                CAP_H,
                tag,
                Some(&session),
                Some(layout),
                current_epoch,
            );
            cg.check_value(&post_lock.value, "capture post-lock");
            counts.captures_ok += 1;
            counts.captures_fresh_worker += 1;
        }

        let ws_pre = inspect_workspace(&sess);
        let pre_session = str_field(&ws_pre, "authority_session_id").to_string();
        let pre_layout = u64_field(&ws_pre, "layout_generation");
        layout = pre_layout;

        let mut roll = rng.next() % 8;
        if roll == 4 && global_index % 2 != 0 {
            roll = 0;
        }
        let timing = match roll {
            4 => {
                let new_tag = next_pattern_tag(tag, global_index);
                target
                    .commit_pattern(1, new_tag, CAP_W, CAP_H)
                    .expect("capture active commit before kill");
                tag = new_tag;
                cg.note_commit();
                counts.active_kills += 1;
                kill_idle_and_recover(
                    &sess,
                    current_epoch,
                    current_pid,
                    expected_accepted,
                    &base_ids,
                    false,
                    "capture active kill recovery",
                )
            }
            5 | 6 => {
                let (fault, restore) = if roll == 5 {
                    ("before_ready_pause", false)
                } else {
                    ("restore_pause", true)
                };
                let (started, detect_us, next, marker, paused) = kill_paused_start(
                    &sess,
                    current_epoch,
                    current_pid,
                    fault,
                    restore,
                    "capture paused recovery",
                );
                assert_connections_stable(
                    &paused,
                    expected_accepted,
                    &base_ids,
                    false,
                    "capture paused connections",
                );
                let unavailable = capture_raw(
                    &sess.runtime_dir,
                    &capture_request_json(window_id, None, None),
                );
                assert_capture_error(&unavailable, "capture_unavailable");
                assert_eq!(str_field(&unavailable.value, "freshness"), "unavailable");
                assert!(unavailable.image.is_none());
                counts.captures_recovering_unavailable += 1;
                if restore {
                    counts.paused_kills += 1;
                } else {
                    counts.pre_ready_paused_kills += 1;
                }
                release_paused_and_recover(
                    &sess,
                    started,
                    detect_us,
                    next,
                    &marker,
                    current_pid,
                    expected_accepted,
                    &base_ids,
                    false,
                    "capture paused release recovery",
                )
            }
            _ => {
                counts.idle_kills += 1;
                kill_idle_and_recover(
                    &sess,
                    current_epoch,
                    current_pid,
                    expected_accepted,
                    &base_ids,
                    false,
                    "capture idle kill recovery",
                )
            }
        };
        current_epoch = timing.next_epoch;
        current_pid = timing.new_pid;

        let ws_r = inspect_workspace(&sess);
        assert_eq!(str_field(&ws_r, "authority_session_id"), pre_session);
        assert_eq!(
            u64_field(&ws_r, "layout_generation"),
            pre_layout,
            "capture worker recovery must preserve layout generation"
        );
        assert_eq!(
            u64_field(&window_entry_from_ws(&ws_r, APP_CAP), "window_id"),
            window_id
        );
        let recovered = capture_window_ok(
            &sess,
            window_id,
            CAP_W,
            CAP_H,
            tag,
            Some(&pre_session),
            Some(pre_layout),
            current_epoch,
        );
        cg.check_value(&recovered.value, "capture post-recovery");
        assert_eq!(u64_field(&recovered.value, "worker_epoch"), current_epoch);
        counts.captures_ok += 1;
        counts.captures_fresh_worker += 1;
        counts.capture_stale_completion_checks += 1;
        counts.post_recovery_verified += 1;
        let recover_us = timing.started.elapsed().as_micros() as u64;
        court.latencies.push(timing.detect_us, recover_us);
        court.completed += 1;

        if global_index % 128 == 96 {
            let hash = str_field(&recovered.value, "image_hash").to_string();
            assert_no_pixel_leak(&sess, &hash);
            counts.capture_no_leak_checks += 1;
        }
        trend.maybe_sample(ordinal as u64, &sess);
    }

    sess.quit();
    court.trend.merge(trend.finish("primitive_capture"));
    court.counts.merge(&counts);
    assert_eq!(counts.forbidden_frames(), 0);
    assert_eq!(counts.zero_invariant_total(), 0);
}

// ---------------------------------------------------------------------------
// Court 3: primitive_clipboard (25,000 recoveries)
// ---------------------------------------------------------------------------
fn run_primitive_clipboard(
    range: Range<u64>,
    deadline: &Deadline,
    court: &mut PrimitiveCourtStats,
) {
    if range.is_empty() || deadline.expired() {
        return;
    }
    let len = range_len(&range);
    let mut sess = SessionProc::launch_wm_with_controller_spec(1000, 3000, &controller_spec());
    wait_running_epoch(&sess, 1, "primitive clipboard initial running");
    wait_quiet(&sess, "primitive clipboard initial quiet");
    court.sessions += 1;

    let mut counts = PrimitiveCounts::default();
    let mut a = SurfaceClient::connect(&sess.socket_path, true).expect("connect clip a");
    map_toplevel(
        &mut a,
        1,
        APP_CLIP_A,
        (0, 0, CLIP_W, CLIP_H),
        51,
        CLIP_W,
        CLIP_H,
    )
    .expect("map clip a");
    wait_quiet(&sess, "clip a mapped");
    let mut b = SurfaceClient::connect(&sess.socket_path, true).expect("connect clip b");
    map_toplevel(
        &mut b,
        1,
        APP_CLIP_B,
        (0, 0, CLIP_W, CLIP_H),
        52,
        CLIP_W,
        CLIP_H,
    )
    .expect("map clip b");
    wait_quiet(&sess, "clip b mapped");

    let ws = inspect_workspace(&sess);
    let a_id = window_id_from_ws(&ws, APP_CLIP_A);
    let b_id = window_id_from_ws(&ws, APP_CLIP_B);
    assert_tiled_layout(&ws, APP_CLIP_A, APP_CLIP_B, CLIP_W, CLIP_H);
    let base_status = sess.status();
    let base_ids = sorted_ids(&base_status);
    let base_ids_sorted = base_ids.clone();
    let mut expected_accepted = status_u64(&base_status, "accepted_connections");
    let mut current_epoch = status_u64(&base_status, "epoch");
    let mut current_pid = status_u64(&base_status, "worker_pid") as u32;
    let mut trend = TrendCollector::new(len);
    let mut a_data_idx = a.data_selection_events().len();
    let mut a_prim_idx = a.primary_selection_events().len();
    let mut b_data_idx = b.data_selection_events().len();
    let mut b_prim_idx = b.primary_selection_events().len();

    for (ordinal, global_index) in range.enumerate() {
        if deadline.expired() {
            break;
        }
        let mut rng = SplitMix64(seed_for_primitive(PrimitiveCourt::Clipboard, global_index));
        let owner_is_a = !rng.next().is_multiple_of(4);
        let (owner_app, owner_id, receiver_id) = if owner_is_a {
            (APP_CLIP_A, a_id, b_id)
        } else {
            (APP_CLIP_B, b_id, a_id)
        };
        let ws = inspect_workspace(&sess);
        assert_eq!(
            u64_field(&window_entry_from_ws(&ws, APP_CLIP_A), "window_id"),
            a_id
        );
        assert_eq!(
            u64_field(&window_entry_from_ws(&ws, APP_CLIP_B), "window_id"),
            b_id
        );
        assert!(window_visible(&ws, APP_CLIP_A) && window_visible(&ws, APP_CLIP_B));
        assert_tiled_layout(&ws, APP_CLIP_A, APP_CLIP_B, CLIP_W, CLIP_H);
        let (mut session, mut layout) = ensure_focus_app(&sess, owner_app);
        let is_lock_iteration = global_index % 128 == 64;
        let is_over_bound = global_index % 16 == 0;
        let is_wrong_conn = global_index % 16 == 8;
        let transfer_iter = global_index % 8 == 0;
        let primary_transfer_iter = global_index % 16 == 0;
        let recovery_roll = rng.next() % 8;
        let clip_payload = format!("prim-clip-{global_index}-{:016x}", rng.next()).into_bytes();
        let primary_payload =
            format!("prim-primary-{global_index}-{:016x}", rng.next()).into_bytes();
        let include_binary = rng.next().is_multiple_of(4);
        let binary_payload: Vec<u8> = (0..24u8)
            .map(|index| {
                index
                    .wrapping_mul(7)
                    .wrapping_add((global_index & 0xff) as u8)
            })
            .collect();
        let key_serial_mode = !rng.next().is_multiple_of(4);

        {
            let (owner, receiver) = if owner_is_a {
                (&mut a, &mut b)
            } else {
                (&mut b, &mut a)
            };
            drain_client(owner);
            drain_client(receiver);
            owner.create_source_label(10).expect("clipboard source 10");
            owner
                .source_offer_mime(10, TEXT_MIME)
                .expect("clipboard source text");
            if include_binary {
                owner
                    .source_offer_mime(10, BINARY_MIME)
                    .expect("clipboard source binary");
                owner.set_source_payload(10, BINARY_MIME, &binary_payload);
            }
            owner.set_source_payload(10, TEXT_MIME, &clip_payload);
            owner
                .create_primary_source_label(11)
                .expect("primary source 11");
            owner
                .primary_source_offer_mime(11, TEXT_MIME)
                .expect("primary source text");
            owner.set_primary_source_payload(11, TEXT_MIME, &primary_payload);

            let serial = if key_serial_mode {
                let keycode = [KEY_A, KEY_H, KEY_I][(rng.next() % 3) as usize];
                input_key_serial(&sess, owner, owner_id, &session, layout, keycode)
            } else {
                let x = (rng.next() % u64::from(CLIP_W)) as u32;
                let y = (rng.next() % u64::from(CLIP_H)) as u32;
                input_pointer_serial(&sess, owner, owner_id, &session, layout, x, y)
            };

            let before_owner_data = owner.data_selection_events().len();
            owner
                .set_selection_source(Some(10), serial)
                .expect("set clipboard selection");
            let offer_owner = owner
                .wait_data_offer(before_owner_data + 1, T, "owner clipboard offer")
                .expect("owner clipboard offer");
            let mimes = owner.offer_mimes(offer_owner);
            assert!(mimes.contains(&TEXT_MIME.to_string()));
            if include_binary {
                assert!(mimes.contains(&BINARY_MIME.to_string()));
            }
            counts.clipboard_serial_sets += 1;

            let before_owner_primary = owner.primary_selection_events().len();
            owner
                .set_primary_selection_source(Some(11), serial)
                .expect("set primary selection");
            owner
                .wait_primary_offer(before_owner_primary + 1, T, "owner primary offer")
                .expect("owner primary offer");
            counts.primary_serial_sets += 1;

            if is_over_bound {
                let before = owner.data_selection_events().len();
                owner
                    .set_selection_source(Some(10), serial)
                    .expect("bounded reuse clipboard");
                owner
                    .wait_data_offer(before + 1, T, "bounded reuse clipboard offer")
                    .expect("bounded reuse clipboard offer");
                counts.clipboard_serial_reuse_ok += 1;
                let before = owner.primary_selection_events().len();
                owner
                    .set_primary_selection_source(Some(11), serial)
                    .expect("bounded reuse primary");
                owner
                    .wait_primary_offer(before + 1, T, "bounded reuse primary offer")
                    .expect("bounded reuse primary offer");
                counts.clipboard_serial_reuse_ok += 1;
                let before = owner.data_selection_events().len();
                owner
                    .set_selection_source(Some(10), serial)
                    .expect("over-bound reuse request");
                owner
                    .pump(Duration::from_millis(2))
                    .expect("pump over-bound reuse");
                assert_eq!(
                    owner.data_selection_events().len(),
                    before,
                    "over-bound serial reuse must not change selection"
                );
                counts.clipboard_serial_over_bound_rejects += 1;
            }

            if is_lock_iteration {
                let pre_lock_session = session.clone();
                let pre_lock_layout = layout;
                let _ = owner.pump(Duration::from_millis(1));
                let owner_data_at_lock = owner.data_selection_events().len();
                let owner_primary_at_lock = owner.primary_selection_events().len();
                let mut lock = LockFixtureClient::connect(&sess.lock_socket_path, false)
                    .expect("clipboard lock client");
                expected_accepted += 1;
                lock.request_lock().expect("clipboard lock request");
                let engaging = fast_wait_status(&sess, "clipboard lock engaging", |s| {
                    status_field(s, "lock_phase") == "engaging"
                        && status_field(s, "locked") == "1"
                        && status_u64(s, "lock_outputs_secure_verified") == 0
                });
                assert_connections_stable(
                    &engaging,
                    expected_accepted,
                    &base_ids,
                    true,
                    "clipboard lock engaging",
                );
                owner
                    .wait_source_cancelled(10, 1, T, "clipboard lock cancelled source")
                    .expect("clipboard lock cancelled source");
                owner
                    .wait_primary_source_cancelled(
                        11,
                        1,
                        T,
                        "clipboard lock cancelled primary source",
                    )
                    .expect("clipboard lock cancelled primary source");
                assert_eq!(
                    owner
                        .wait_selection_event(owner_data_at_lock + 1, T, "clipboard lock clear")
                        .expect("clipboard lock clear"),
                    None
                );
                assert_eq!(
                    owner
                        .wait_primary_selection_event(
                            owner_primary_at_lock + 1,
                            T,
                            "primary lock clear",
                        )
                        .expect("primary lock clear"),
                    None
                );
                counts.clipboard_lock_clears += 1;

                let _ = owner.pump(Duration::from_millis(1));
                owner
                    .create_source_label(12)
                    .expect("locked clipboard source 12");
                owner
                    .source_offer_mime(12, TEXT_MIME)
                    .expect("locked clipboard source mime");
                owner.set_source_payload(12, TEXT_MIME, b"locked-attempt");
                let ev_before = owner.data_selection_events().len();
                owner
                    .set_selection_source(Some(12), serial)
                    .expect("locked set_selection request");
                owner
                    .pump(Duration::from_millis(2))
                    .expect("pump locked set_selection");
                assert_eq!(
                    owner.data_selection_events().len(),
                    ev_before,
                    "selection set while engaging must be rejected"
                );
                counts.clipboard_locked_set_rejects += 1;

                lock.get_lock_surface().expect("clipboard lock surface");
                let configure = lock
                    .wait_lock_configure(T)
                    .expect("clipboard lock configure");
                assert_ne!(configure.serial, 0);
                lock.ack_configure(configure.serial)
                    .expect("clipboard ack lock");
                lock.commit_lock_solid(LOCK_COL, OUTPUT_WIDTH, OUTPUT_HEIGHT, T)
                    .expect("clipboard commit lock solid");
                lock.wait_locked(T).expect("clipboard lock locked event");
                fast_wait_status(&sess, "clipboard lock locked", |s| {
                    status_field(s, "lock_phase") == "locked"
                        && status_field(s, "locked") == "1"
                        && status_u64(s, "lock_surfaces") == 1
                });

                let paused = rng.next().is_multiple_of(4);
                let timing = if paused {
                    let (started, detect_us, next, marker, paused_st) = kill_paused_start(
                        &sess,
                        current_epoch,
                        current_pid,
                        "restore_pause",
                        true,
                        "clipboard lock paused recovery",
                    );
                    assert_eq!(status_field(&paused_st, "lock_phase"), "locked");
                    assert_connections_stable(
                        &paused_st,
                        expected_accepted,
                        &base_ids,
                        true,
                        "clipboard lock paused",
                    );
                    counts.paused_kills += 1;
                    release_paused_and_recover(
                        &sess,
                        started,
                        detect_us,
                        next,
                        &marker,
                        current_pid,
                        expected_accepted,
                        &base_ids,
                        true,
                        "clipboard lock paused release",
                    )
                } else {
                    counts.idle_kills += 1;
                    kill_idle_and_recover(
                        &sess,
                        current_epoch,
                        current_pid,
                        expected_accepted,
                        &base_ids,
                        true,
                        "clipboard lock idle recovery",
                    )
                };
                current_epoch = timing.next_epoch;
                current_pid = timing.new_pid;
                let locked_state = &timing.quiet;
                assert_eq!(status_field(locked_state, "lock_phase"), "locked");
                assert_eq!(status_field(locked_state, "locked"), "1");
                assert_eq!(status_u64(locked_state, "lock_surfaces"), 1);
                assert_eq!(status_u64(locked_state, "lock_content_layers"), 1);
                assert_eq!(status_u64(locked_state, "lock_outputs_secure_verified"), 1);
                counts.lock_state_preserved += 1;

                let ev_before = owner.data_selection_events().len();
                owner
                    .set_selection_source(Some(12), serial)
                    .expect("locked set_selection request after recovery");
                owner
                    .pump(Duration::from_millis(2))
                    .expect("pump locked set_selection after recovery");
                assert_eq!(
                    owner.data_selection_events().len(),
                    ev_before,
                    "selection set while locked must be rejected after recovery"
                );
                counts.clipboard_locked_set_rejects += 1;

                lock.unlock_and_destroy().expect("clipboard unlock");
                sess.wait_status(
                    |s| {
                        s.get("lock_phase").is_some_and(|v| v == "unlocked")
                            && s.get("locked").is_some_and(|v| v == "0")
                    },
                    T,
                    "clipboard unlock",
                );
                wait_quiet(&sess, "clipboard unlock quiet");
                drop(lock);
                fast_wait_status(&sess, "clipboard lock cleanup", |s| {
                    status_u64(s, "active_connections") == base_ids.len() as u64
                        && sorted_ids(s) == base_ids_sorted
                        && status_u64(s, "accepted_connections") == expected_accepted
                });
                let ws_u = inspect_workspace(&sess);
                let session_u = str_field(&ws_u, "authority_session_id").to_string();
                let layout_u = u64_field(&ws_u, "layout_generation");
                assert!(layout_u > pre_lock_layout);
                assert_eq!(session_u, pre_lock_session);
                owner
                    .destroy_source_label(12)
                    .expect("destroy locked clipboard source 12");
                drain_client(owner);

                owner
                    .create_source_label(13)
                    .expect("post-unlock stale clipboard source 13");
                owner
                    .source_offer_mime(13, TEXT_MIME)
                    .expect("post-unlock stale source mime");
                owner.set_source_payload(13, TEXT_MIME, b"stale-after-unlock");
                let ev_before = owner.data_selection_events().len();
                owner
                    .set_selection_source(Some(13), serial)
                    .expect("old serial after unlock");
                owner
                    .pump(Duration::from_millis(2))
                    .expect("pump old serial after unlock");
                assert_eq!(
                    owner.data_selection_events().len(),
                    ev_before,
                    "pre-lock serial must be stale after unlock"
                );
                counts.clipboard_post_unlock_stale_rejects += 1;
                owner
                    .destroy_source_label(13)
                    .expect("destroy stale clipboard source 13");

                let (session_u, layout_u) = ensure_focus_app(&sess, owner_app);
                let fresh_serial =
                    input_key_serial(&sess, owner, owner_id, &session_u, layout_u, KEY_H);
                owner
                    .create_source_label(14)
                    .expect("fresh post-unlock source 14");
                owner
                    .source_offer_mime(14, TEXT_MIME)
                    .expect("fresh post-unlock source mime");
                owner.set_source_payload(14, TEXT_MIME, b"fresh-after-unlock");
                let before_data = owner.data_selection_events().len();
                owner
                    .set_selection_source(Some(14), fresh_serial)
                    .expect("fresh selection after unlock");
                owner
                    .wait_data_offer(before_data + 1, T, "fresh offer after unlock")
                    .expect("fresh offer after unlock");
                counts.clipboard_post_unlock_fresh += 1;
                owner
                    .destroy_source_label(14)
                    .expect("destroy fresh source 14");
                owner
                    .destroy_source_label(10)
                    .expect("destroy pre-lock clipboard source 10");
                owner
                    .destroy_primary_source_label(11)
                    .expect("destroy pre-lock primary source 11");

                let recover_us = timing.started.elapsed().as_micros() as u64;
                court.latencies.push(timing.detect_us, recover_us);
                counts.post_recovery_verified += 1;
                court.completed += 1;
            } else {
                // Focus change refreshes offers: owner loses, receiver gains the
                // same source; wrong-connection serial is rejected silently.
                let owner_data_before_switch = owner.data_selection_events().len();
                let owner_primary_before_switch = owner.primary_selection_events().len();
                let recv_data_before = receiver.data_selection_events().len();
                let recv_primary_before = receiver.primary_selection_events().len();
                let (session2, layout2, _ws2) = apply_and_refresh(
                    &sess,
                    ControlAction::FocusWindow {
                        window_id: receiver_id,
                    },
                    "clipboard focus receiver",
                );
                assert!(layout2 > layout, "focus change must advance layout");
                session = session2;
                layout = layout2;
                assert_eq!(
                    owner
                        .wait_selection_event(
                            owner_data_before_switch + 1,
                            T,
                            "owner clipboard focus loss",
                        )
                        .expect("owner clipboard focus loss"),
                    None
                );
                assert_eq!(
                    owner
                        .wait_primary_selection_event(
                            owner_primary_before_switch + 1,
                            T,
                            "owner primary focus loss",
                        )
                        .expect("owner primary focus loss"),
                    None
                );
                let offer_receiver = receiver
                    .wait_data_offer(recv_data_before + 1, T, "receiver clipboard offer")
                    .expect("receiver clipboard offer");
                let receiver_mimes = receiver.offer_mimes(offer_receiver);
                assert!(receiver_mimes.contains(&TEXT_MIME.to_string()));
                if include_binary {
                    assert!(receiver_mimes.contains(&BINARY_MIME.to_string()));
                }
                let offer_receiver_primary = receiver
                    .wait_primary_offer(recv_primary_before + 1, T, "receiver primary offer")
                    .expect("receiver primary offer");
                assert!(receiver
                    .primary_offer_mimes(offer_receiver_primary)
                    .contains(&TEXT_MIME.to_string()));
                counts.clipboard_focus_offer_refresh += 1;

                if is_wrong_conn {
                    receiver
                        .create_source_label(12)
                        .expect("wrong-connection source");
                    receiver
                        .source_offer_mime(12, TEXT_MIME)
                        .expect("wrong-connection mime");
                    receiver.set_source_payload(12, TEXT_MIME, b"wrong-connection");
                    let before = receiver.data_selection_events().len();
                    receiver
                        .set_selection_source(Some(12), serial)
                        .expect("wrong-connection serial request");
                    receiver
                        .pump(Duration::from_millis(2))
                        .expect("pump wrong-connection");
                    assert_eq!(
                        receiver.data_selection_events().len(),
                        before,
                        "wrong-connection serial must be rejected"
                    );
                    counts.clipboard_wrong_connection_rejects += 1;
                    receiver
                        .destroy_source_label(12)
                        .expect("destroy wrong-connection source");
                }

                let recv_data_len_before_kill = receiver.data_selection_events().len();
                let owner_cancel_before = owner.source_cancelled_count(10);
                let owner_primary_cancel_before = owner.primary_source_cancelled_count(11);
                let pre_kill_session = session.clone();
                let pre_kill_layout = layout;

                let timing = match recovery_roll {
                    6 | 7 => {
                        let (fault, restore) = if recovery_roll == 6 {
                            ("restore_pause", true)
                        } else {
                            ("before_ready_pause", false)
                        };
                        let (started, detect_us, next, marker, paused) = kill_paused_start(
                            &sess,
                            current_epoch,
                            current_pid,
                            fault,
                            restore,
                            "clipboard paused recovery",
                        );
                        assert_connections_stable(
                            &paused,
                            expected_accepted,
                            &base_ids,
                            false,
                            "clipboard paused connections",
                        );
                        let _ = receiver.pump(Duration::from_millis(1));
                        assert_eq!(
                            receiver.data_selection_events().last().copied().flatten(),
                            Some(offer_receiver),
                            "receiver offer must remain during paused recovery"
                        );
                        assert_eq!(
                            owner.source_cancelled_count(10),
                            owner_cancel_before,
                            "source cancelled during paused recovery"
                        );
                        if restore {
                            counts.paused_kills += 1;
                        } else {
                            counts.pre_ready_paused_kills += 1;
                        }
                        release_paused_and_recover(
                            &sess,
                            started,
                            detect_us,
                            next,
                            &marker,
                            current_pid,
                            expected_accepted,
                            &base_ids,
                            false,
                            "clipboard paused release",
                        )
                    }
                    5 => {
                        let new_tag =
                            next_pattern_tag((global_index & 0x3f) as u8 + 1, global_index);
                        receiver
                            .commit_pattern(1, new_tag, CLIP_W, CLIP_H)
                            .expect("clipboard active commit before kill");
                        counts.active_kills += 1;
                        kill_idle_and_recover(
                            &sess,
                            current_epoch,
                            current_pid,
                            expected_accepted,
                            &base_ids,
                            false,
                            "clipboard active kill recovery",
                        )
                    }
                    _ => {
                        counts.idle_kills += 1;
                        kill_idle_and_recover(
                            &sess,
                            current_epoch,
                            current_pid,
                            expected_accepted,
                            &base_ids,
                            false,
                            "clipboard idle kill recovery",
                        )
                    }
                };
                current_epoch = timing.next_epoch;
                current_pid = timing.new_pid;

                let ws_after = inspect_workspace(&sess);
                assert_eq!(
                    str_field(&ws_after, "authority_session_id"),
                    pre_kill_session
                );
                assert_eq!(
                    u64_field(&ws_after, "layout_generation"),
                    pre_kill_layout,
                    "clipboard recovery must preserve layout generation"
                );
                let _ = receiver.pump(Duration::from_millis(1));
                assert!(
                    receiver.data_selection_events().len() >= recv_data_len_before_kill,
                    "receiver selection events lost across recovery"
                );
                assert_eq!(
                    receiver.data_selection_events().last().copied().flatten(),
                    Some(offer_receiver),
                    "receiver offer must survive worker recovery"
                );
                assert!(receiver
                    .offer_mimes(offer_receiver)
                    .contains(&TEXT_MIME.to_string()));
                assert_eq!(
                    owner.source_cancelled_count(10),
                    owner_cancel_before,
                    "source cancelled by worker recovery"
                );
                assert_eq!(
                    owner.primary_source_cancelled_count(11),
                    owner_primary_cancel_before,
                    "primary source cancelled by worker recovery"
                );
                if transfer_iter {
                    let got = receive_from_source(receiver, owner, offer_receiver, TEXT_MIME, 10)
                        .expect("post-recovery clipboard transfer");
                    assert_eq!(got, clip_payload);
                    counts.clipboard_transfers += 1;
                    counts.clipboard_bytes_transferred += got.len() as u64;
                    if include_binary {
                        let gotb =
                            receive_from_source(receiver, owner, offer_receiver, BINARY_MIME, 10)
                                .expect("post-recovery binary transfer");
                        assert_eq!(gotb, binary_payload);
                        counts.clipboard_transfers += 1;
                        counts.clipboard_bytes_transferred += gotb.len() as u64;
                    }
                }
                if primary_transfer_iter {
                    let gotp = receive_primary_from_source(
                        receiver,
                        owner,
                        offer_receiver_primary,
                        TEXT_MIME,
                        11,
                    )
                    .expect("post-recovery primary transfer");
                    assert_eq!(gotp, primary_payload);
                    counts.clipboard_primary_transfers += 1;
                    counts.clipboard_bytes_transferred += gotp.len() as u64;
                }
                counts.clipboard_preserved_across_recovery += 1;
                let recover_us = timing.started.elapsed().as_micros() as u64;
                court.latencies.push(timing.detect_us, recover_us);
                counts.post_recovery_verified += 1;
                court.completed += 1;

                if global_index % 256 == 0 {
                    let needle = String::from_utf8_lossy(&clip_payload).into_owned();
                    assert_no_clipboard_payload_leak(&sess, &needle);
                    counts.clipboard_no_leak_checks += 1;
                }

                owner
                    .destroy_source_label(10)
                    .expect("destroy clipboard source 10");
                owner
                    .destroy_primary_source_label(11)
                    .expect("destroy primary source 11");
            }
        }

        // Periodic temporary client probe: wrong-seat serial rejection and
        // owner-disconnect selection clearing without touching A/B identities.
        if global_index % 128 == 32 {
            let mut temp =
                SurfaceClient::connect(&sess.socket_path, true).expect("connect temp clip");
            expected_accepted += 1;
            map_toplevel(
                &mut temp,
                1,
                APP_CLIP_TMP,
                (0, 0, CLIP_W, CLIP_H),
                90,
                CLIP_W,
                CLIP_H,
            )
            .expect("map temp clip");
            wait_quiet(&sess, "temp clip mapped");
            let ws_t = inspect_workspace(&sess);
            let temp_id = window_id_from_ws(&ws_t, APP_CLIP_TMP);
            let (session_t, layout_t) = ensure_focus_app(&sess, APP_CLIP_TMP);
            temp.create_extra_seat_data_device()
                .expect("temp extra seat device");
            let _ = temp.pump(Duration::from_millis(2));
            temp.create_source_label(1).expect("temp wrong-seat source");
            temp.source_offer_mime(1, TEXT_MIME)
                .expect("temp wrong-seat mime");
            temp.set_source_payload(1, TEXT_MIME, b"temp-wrong-seat");
            let wrong_seat_serial =
                input_key_serial(&sess, &mut temp, temp_id, &session_t, layout_t, KEY_A);
            let _ = temp.pump(Duration::from_millis(2));
            let ev_before = temp.data_selection_events().len();
            temp.set_selection_source_extra_seat(Some(1), wrong_seat_serial)
                .expect("wrong-seat selection request");
            let _ = temp.pump(Duration::from_millis(2));
            assert_eq!(
                temp.data_selection_events().len(),
                ev_before,
                "wrong-seat serial must be rejected"
            );
            counts.clipboard_wrong_seat_rejects += 1;

            let owner_serial =
                input_key_serial(&sess, &mut temp, temp_id, &session_t, layout_t, KEY_H);
            temp.create_source_label(2).expect("temp owner source");
            temp.source_offer_mime(2, TEXT_MIME)
                .expect("temp owner mime");
            temp.set_source_payload(2, TEXT_MIME, b"temp-owner-disconnect");
            let before_offer = temp.data_selection_events().len();
            temp.set_selection_source(Some(2), owner_serial)
                .expect("temp owner selection");
            temp.wait_data_offer(before_offer + 1, T, "temp owner offer")
                .expect("temp owner offer");
            let _ = b.pump(Duration::from_millis(1));
            let before_b = b.data_selection_events().len();
            let _ = apply_and_refresh(
                &sess,
                ControlAction::FocusWindow { window_id: b_id },
                "temp focus receiver",
            );
            let temp_offer = b
                .wait_data_offer(before_b + 1, T, "temp receiver offer")
                .expect("temp receiver offer");
            let b_drop_base = b.data_selection_events().len();
            drop(temp);
            assert_eq!(
                b.wait_selection_event(b_drop_base + 1, T, "owner disconnect clear")
                    .expect("owner disconnect clear"),
                None,
                "owner disconnect must clear selection"
            );
            assert!(b
                .receive_offer(temp_offer, TEXT_MIME, T)
                .expect("disconnected temp offer closed")
                .is_empty());
            counts.clipboard_owner_disconnect_clears += 1;
            fast_wait_status(&sess, "temp clip cleanup", |s| {
                status_u64(s, "active_connections") == base_ids.len() as u64
                    && sorted_ids(s) == base_ids_sorted
                    && status_u64(s, "accepted_connections") == expected_accepted
            });
        }

        // Periodic focus-enter clipboard grant single-use check on A.
        if global_index % 128 == 96 {
            let ws_f = inspect_workspace(&sess);
            let focused = focused_window_id(&ws_f);
            if focused == Some(a_id) {
                let _ = apply_and_refresh(
                    &sess,
                    ControlAction::FocusWindow { window_id: b_id },
                    "focus-enter away",
                );
            }
            let enter_before = a.keyboard_enter_serials().len();
            let _ = apply_and_refresh(
                &sess,
                ControlAction::FocusWindow { window_id: a_id },
                "focus-enter to a",
            );
            a.wait_until(
                |s| s.keyboard_enter_serials.len() > enter_before,
                T,
                "a focus enter serial",
            )
            .expect("a focus enter serial");
            let enter_serial = *a
                .keyboard_enter_serials()
                .last()
                .expect("a keyboard enter serial");
            a.create_source_label(20)
                .expect("focus-enter clipboard source 20");
            a.source_offer_mime(20, TEXT_MIME)
                .expect("focus-enter clipboard mime 20");
            a.set_source_payload(20, TEXT_MIME, b"focus-enter-grant");
            let before = a.data_selection_events().len();
            a.set_selection_source(Some(20), enter_serial)
                .expect("focus-enter selection request");
            a.wait_data_offer(before + 1, T, "focus-enter selection offer")
                .expect("focus-enter selection offer");
            counts.clipboard_focus_enter_accepts += 1;
            a.create_source_label(21)
                .expect("focus-enter reuse source 21");
            a.source_offer_mime(21, TEXT_MIME)
                .expect("focus-enter reuse mime 21");
            a.set_source_payload(21, TEXT_MIME, b"focus-enter-reuse");
            let before_reuse = a.data_selection_events().len();
            a.set_selection_source(Some(21), enter_serial)
                .expect("focus-enter reuse request");
            a.pump(Duration::from_millis(2))
                .expect("pump focus-enter reuse");
            assert_eq!(
                a.data_selection_events().len(),
                before_reuse,
                "focus-enter clipboard grant must be single-use"
            );
            counts.clipboard_focus_enter_single_use_rejects += 1;
            a.destroy_source_label(20)
                .expect("destroy focus-enter source 20");
            a.destroy_source_label(21)
                .expect("destroy focus-enter source 21");
        }

        drain_new_offers(&mut a, &mut a_data_idx, &mut a_prim_idx);
        drain_new_offers(&mut b, &mut b_data_idx, &mut b_prim_idx);
        trend.maybe_sample(ordinal as u64, &sess);
    }

    sess.quit();
    court.trend.merge(trend.finish("primitive_clipboard"));
    court.counts.merge(&counts);
    assert_eq!(counts.forbidden_frames(), 0);
    assert_eq!(counts.zero_invariant_total(), 0);
}

// ---------------------------------------------------------------------------
// Court 4: primitive_lock_hidden (20,000 recoveries)
// ---------------------------------------------------------------------------
fn run_primitive_lock_hidden(
    range: Range<u64>,
    deadline: &Deadline,
    court: &mut PrimitiveCourtStats,
) {
    if range.is_empty() || deadline.expired() {
        return;
    }
    let len = range_len(&range);
    let mut sess = SessionProc::launch_wm_with_controller_spec(1000, 3000, &controller_spec());
    wait_running_epoch(&sess, 1, "primitive lock initial running");
    wait_quiet(&sess, "primitive lock initial quiet");
    court.sessions += 1;

    let mut counts = PrimitiveCounts::default();
    let mut a = SurfaceClient::connect(&sess.socket_path, true).expect("connect lock a");
    map_toplevel(
        &mut a,
        1,
        APP_LOCK_A,
        (0, 0, LOCK_WA, LOCK_HA),
        61,
        LOCK_WA,
        LOCK_HA,
    )
    .expect("map lock a");
    wait_quiet(&sess, "lock a mapped");
    let mut b = SurfaceClient::connect(&sess.socket_path, true).expect("connect lock b");
    map_toplevel(
        &mut b,
        1,
        APP_LOCK_B,
        (0, 0, LOCK_WB, LOCK_HB),
        62,
        LOCK_WB,
        LOCK_HB,
    )
    .expect("map lock b");
    wait_quiet(&sess, "lock b mapped");
    let ws = inspect_workspace(&sess);
    let a_id = window_id_from_ws(&ws, APP_LOCK_A);
    let b_id = window_id_from_ws(&ws, APP_LOCK_B);
    assert_tiled_layout(&ws, APP_LOCK_A, APP_LOCK_B, LOCK_WA, LOCK_HB);
    let base_status = sess.status();
    let base_ids = sorted_ids(&base_status);
    let base_ids_sorted = base_ids.clone();
    let mut expected_accepted = status_u64(&base_status, "accepted_connections");
    let mut current_epoch = status_u64(&base_status, "epoch");
    let mut current_pid = status_u64(&base_status, "worker_pid") as u32;
    let mut trend = TrendCollector::new(len);
    let mut a_data_idx = a.data_selection_events().len();
    let mut a_prim_idx = a.primary_selection_events().len();
    let mut b_data_idx = b.data_selection_events().len();
    let mut b_prim_idx = b.primary_selection_events().len();
    let tag_a: u8 = 61;
    let mut tag_b: u8 = 62;
    let mut cg_a = ContentGen::default();
    let mut cg_b = ContentGen::default();
    let mut last_pointer_global: Option<(i32, i32)> = None;

    for (ordinal, global_index) in range.enumerate() {
        if deadline.expired() {
            break;
        }
        let mut rng = SplitMix64(seed_for_primitive(PrimitiveCourt::LockHidden, global_index));
        let lock_color = seeded_color(rng.next());
        let hidden_choice = rng.next() % 3;
        let kill_engaging = rng.next().is_multiple_of(5);
        let paused_kill = rng.next().is_multiple_of(4);
        let hidden_commit = rng.next().is_multiple_of(8);
        let ws = inspect_workspace(&sess);
        assert_eq!(
            u64_field(&window_entry_from_ws(&ws, APP_LOCK_A), "window_id"),
            a_id
        );
        assert_eq!(
            u64_field(&window_entry_from_ws(&ws, APP_LOCK_B), "window_id"),
            b_id
        );
        assert!(window_visible(&ws, APP_LOCK_A) && window_visible(&ws, APP_LOCK_B));
        assert_tiled_layout(&ws, APP_LOCK_A, APP_LOCK_B, LOCK_WA, LOCK_HB);
        let (session, layout) = ensure_focus_app(&sess, APP_LOCK_A);
        let pre_lock_session = session.clone();
        let pre_lock_layout = layout;
        drain_client(&mut a);
        drain_client(&mut b);

        a.create_source_label(10).expect("lock pre-lock source 10");
        a.source_offer_mime(10, TEXT_MIME)
            .expect("lock pre-lock source mime");
        let pre_lock_payload =
            format!("prim-lock-pre-{global_index}-{:016x}", rng.next()).into_bytes();
        a.set_source_payload(10, TEXT_MIME, &pre_lock_payload);
        let serial = input_key_serial(&sess, &mut a, a_id, &session, layout, KEY_A);
        let before_data = a.data_selection_events().len();
        a.set_selection_source(Some(10), serial)
            .expect("lock pre-lock selection");
        a.wait_data_offer(before_data + 1, T, "lock pre-lock offer")
            .expect("lock pre-lock offer");
        counts.lock_clipboard_sets += 1;
        let _ = a.pump(Duration::from_millis(1));
        let _ = b.pump(Duration::from_millis(1));

        let owner_data_at_lock = a.data_selection_events().len();
        let mut lock =
            LockFixtureClient::connect(&sess.lock_socket_path, false).expect("lock client");
        expected_accepted += 1;
        lock.request_lock().expect("lock request");
        let engaging = fast_wait_status(&sess, "lock engaging", |s| {
            status_field(s, "lock_phase") == "engaging"
                && status_field(s, "locked") == "1"
                && status_u64(s, "lock_outputs_secure_verified") == 0
        });
        assert_connections_stable(
            &engaging,
            expected_accepted,
            &base_ids,
            true,
            "lock engaging",
        );
        counts.lock_engaging_checks += 1;
        a.wait_source_cancelled(10, 1, T, "lock cancelled pre-lock source")
            .expect("lock cancelled pre-lock source");
        assert_eq!(
            a.wait_selection_event(owner_data_at_lock + 1, T, "lock cleared clipboard")
                .expect("lock cleared clipboard"),
            None
        );
        counts.lock_clipboard_clears += 1;

        let _ = a.pump(Duration::from_millis(1));
        let _ = b.pump(Duration::from_millis(1));
        let before_a = client_counts(&a);
        let before_b = client_counts(&b);
        let engaging_capture = capture_raw(
            &sess.runtime_dir,
            &capture_request_json(a_id, Some(pre_lock_layout), Some(&pre_lock_session)),
        );
        assert_capture_error(&engaging_capture, "locked");
        counts.lock_capture_rejects += 1;
        let (_, engaging_input) = input_cmd(
            &sess,
            a_id,
            &session,
            Some(pre_lock_layout),
            InputAction::PointerClick {
                x: 5,
                y: 5,
                button: BTN_LEFT,
            },
        );
        assert_input_error(&engaging_input, "locked");
        counts.lock_input_rejects += 1;
        a.create_source_label(11)
            .expect("locked engaging source 11");
        a.source_offer_mime(11, TEXT_MIME)
            .expect("locked engaging source mime");
        a.set_source_payload(11, TEXT_MIME, b"locked-engaging-attempt");
        let ev_before = a.data_selection_events().len();
        a.set_selection_source(Some(11), serial)
            .expect("locked engaging selection request");
        a.pump(Duration::from_millis(2))
            .expect("pump locked engaging selection");
        assert_eq!(
            a.data_selection_events().len(),
            ev_before,
            "selection while engaging must be rejected"
        );
        counts.lock_clipboard_rejects += 1;
        a.destroy_source_label(11)
            .expect("destroy locked engaging source 11");
        let _ = a.pump(Duration::from_millis(1));
        let _ = b.pump(Duration::from_millis(1));
        assert_no_new_events(&before_a, &client_counts(&a), "lock engaging rejection A");
        assert_no_new_events(&before_b, &client_counts(&b), "lock engaging rejection B");

        if kill_engaging {
            let timing = if paused_kill {
                let (started, detect_us, next, marker, paused_st) = kill_paused_start(
                    &sess,
                    current_epoch,
                    current_pid,
                    "restore_pause",
                    true,
                    "lock engaging paused recovery",
                );
                assert_eq!(status_field(&paused_st, "lock_phase"), "engaging");
                assert_eq!(status_field(&paused_st, "locked"), "1");
                assert_connections_stable(
                    &paused_st,
                    expected_accepted,
                    &base_ids,
                    true,
                    "lock engaging paused",
                );
                release_paused_and_recover(
                    &sess,
                    started,
                    detect_us,
                    next,
                    &marker,
                    current_pid,
                    expected_accepted,
                    &base_ids,
                    true,
                    "lock engaging paused release",
                )
            } else {
                kill_idle_and_recover(
                    &sess,
                    current_epoch,
                    current_pid,
                    expected_accepted,
                    &base_ids,
                    true,
                    "lock engaging idle recovery",
                )
            };
            current_epoch = timing.next_epoch;
            current_pid = timing.new_pid;
            let st = &timing.quiet;
            assert_eq!(status_field(st, "lock_phase"), "engaging");
            assert_eq!(status_field(st, "locked"), "1");
            assert_eq!(status_u64(st, "lock_outputs_secure_verified"), 0);
            assert_connections_stable(
                st,
                expected_accepted,
                &base_ids,
                true,
                "lock engaging post recovery",
            );
            wait_output_solid(
                &sess,
                current_epoch,
                SECURE_BLANK,
                "lock engaging secure blank",
            );
            counts.lock_forbidden_frame_checks += 1;
            let recover_us = timing.started.elapsed().as_micros() as u64;
            court.latencies.push(timing.detect_us, recover_us);
            counts.post_recovery_verified += 1;
            court.completed += 1;
            counts.lock_kills_engaging += 1;
            counts.lock_state_preserved += 1;
            if paused_kill {
                counts.paused_kills += 1;
            } else {
                counts.idle_kills += 1;
            }

            lock.get_lock_surface().expect("lock surface");
            let configure = lock.wait_lock_configure(T).expect("lock configure");
            assert_ne!(configure.serial, 0);
            assert_eq!(
                (configure.width, configure.height),
                (OUTPUT_WIDTH, OUTPUT_HEIGHT)
            );
            lock.ack_configure(configure.serial)
                .expect("ack lock configure");
            lock.commit_lock_solid(lock_color, OUTPUT_WIDTH, OUTPUT_HEIGHT, T)
                .expect("commit lock solid");
            lock.wait_locked(T).expect("lock locked event");
            let locked = fast_wait_status(&sess, "lock locked", |s| {
                status_field(s, "lock_phase") == "locked"
                    && status_field(s, "locked") == "1"
                    && status_u64(s, "lock_outputs_secure_verified") == 1
                    && status_u64(s, "lock_surfaces") == 1
                    && status_u64(s, "lock_content_layers") == 1
            });
            assert_connections_stable(
                &locked,
                expected_accepted,
                &base_ids,
                true,
                "lock locked after engaging kill",
            );
            counts.lock_locked_checks += 1;
        } else {
            lock.get_lock_surface().expect("lock surface");
            let configure = lock.wait_lock_configure(T).expect("lock configure");
            assert_ne!(configure.serial, 0);
            assert_eq!(
                (configure.width, configure.height),
                (OUTPUT_WIDTH, OUTPUT_HEIGHT)
            );
            lock.ack_configure(configure.serial)
                .expect("ack lock configure");
            lock.commit_lock_solid(lock_color, OUTPUT_WIDTH, OUTPUT_HEIGHT, T)
                .expect("commit lock solid");
            lock.wait_locked(T).expect("lock locked event");
            let locked = fast_wait_status(&sess, "lock locked", |s| {
                status_field(s, "lock_phase") == "locked"
                    && status_field(s, "locked") == "1"
                    && status_u64(s, "lock_outputs_secure_verified") == 1
                    && status_u64(s, "lock_surfaces") == 1
                    && status_u64(s, "lock_content_layers") == 1
            });
            assert_connections_stable(&locked, expected_accepted, &base_ids, true, "lock locked");
            counts.lock_locked_checks += 1;

            let _ = a.pump(Duration::from_millis(1));
            let _ = b.pump(Duration::from_millis(1));
            let before_a = client_counts(&a);
            let before_b = client_counts(&b);
            let locked_capture = capture_raw(
                &sess.runtime_dir,
                &capture_request_json(a_id, Some(pre_lock_layout), Some(&pre_lock_session)),
            );
            assert_capture_error(&locked_capture, "locked");
            counts.lock_capture_rejects += 1;
            let (_, locked_input) = input_cmd(
                &sess,
                a_id,
                &session,
                Some(pre_lock_layout),
                InputAction::Key {
                    keycode: KEY_A,
                    modifiers: MOD_SHIFT,
                },
            );
            assert_input_error(&locked_input, "locked");
            counts.lock_input_rejects += 1;
            a.create_source_label(11).expect("locked source 11");
            a.source_offer_mime(11, TEXT_MIME)
                .expect("locked source mime");
            a.set_source_payload(11, TEXT_MIME, b"locked-attempt");
            let ev_before = a.data_selection_events().len();
            a.set_selection_source(Some(11), serial)
                .expect("locked selection request");
            a.pump(Duration::from_millis(2))
                .expect("pump locked selection");
            assert_eq!(
                a.data_selection_events().len(),
                ev_before,
                "selection while locked must be rejected"
            );
            counts.lock_clipboard_rejects += 1;
            a.destroy_source_label(11)
                .expect("destroy locked source 11");
            let _ = a.pump(Duration::from_millis(1));
            let _ = b.pump(Duration::from_millis(1));
            assert_no_new_events(&before_a, &client_counts(&a), "lock locked rejection A");
            assert_no_new_events(&before_b, &client_counts(&b), "lock locked rejection B");

            if hidden_commit {
                tag_b = next_pattern_tag(tag_b, global_index);
                b.commit_pattern(1, tag_b, LOCK_WB, LOCK_HB)
                    .expect("locked hidden ordinary commit");
                cg_b.note_commit();
                counts.lock_hidden_commits += 1;
                wait_quiet(&sess, "lock hidden commit quiet");
                wait_output_solid(&sess, current_epoch, lock_color, "lock hidden commit frame");
                counts.lock_forbidden_frame_checks += 1;
            }

            let timing = if paused_kill {
                let (started, detect_us, next, marker, paused_st) = kill_paused_start(
                    &sess,
                    current_epoch,
                    current_pid,
                    "restore_pause",
                    true,
                    "lock locked paused recovery",
                );
                assert_eq!(status_field(&paused_st, "lock_phase"), "locked");
                assert_eq!(status_field(&paused_st, "locked"), "1");
                assert_connections_stable(
                    &paused_st,
                    expected_accepted,
                    &base_ids,
                    true,
                    "lock locked paused",
                );
                release_paused_and_recover(
                    &sess,
                    started,
                    detect_us,
                    next,
                    &marker,
                    current_pid,
                    expected_accepted,
                    &base_ids,
                    true,
                    "lock locked paused release",
                )
            } else {
                kill_idle_and_recover(
                    &sess,
                    current_epoch,
                    current_pid,
                    expected_accepted,
                    &base_ids,
                    true,
                    "lock locked idle recovery",
                )
            };
            current_epoch = timing.next_epoch;
            current_pid = timing.new_pid;
            let st = &timing.quiet;
            assert_eq!(status_field(st, "lock_phase"), "locked");
            assert_eq!(status_field(st, "locked"), "1");
            assert_eq!(status_u64(st, "lock_outputs_secure_verified"), 1);
            assert_eq!(status_u64(st, "lock_surfaces"), 1);
            assert_eq!(status_u64(st, "lock_content_layers"), 1);
            assert_connections_stable(
                st,
                expected_accepted,
                &base_ids,
                true,
                "lock locked post recovery",
            );
            wait_output_solid(
                &sess,
                current_epoch,
                lock_color,
                "lock locked recovered frame",
            );
            counts.lock_forbidden_frame_checks += 1;
            let recover_us = timing.started.elapsed().as_micros() as u64;
            court.latencies.push(timing.detect_us, recover_us);
            counts.post_recovery_verified += 1;
            court.completed += 1;
            counts.lock_kills_locked += 1;
            counts.lock_state_preserved += 1;
            if paused_kill {
                counts.paused_kills += 1;
            } else {
                counts.idle_kills += 1;
            }
        }

        // Locked frame must equal the current seeded lock color (no ordinary
        // content frame while locked).
        if kill_engaging {
            wait_output_solid(
                &sess,
                current_epoch,
                lock_color,
                "lock locked frame after engage",
            );
            counts.lock_forbidden_frame_checks += 1;
        }

        lock.unlock_and_destroy().expect("unlock");
        sess.wait_status(
            |s| {
                s.get("lock_phase").is_some_and(|v| v == "unlocked")
                    && s.get("locked").is_some_and(|v| v == "0")
            },
            T,
            "lock unlocked",
        );
        wait_quiet(&sess, "lock unlock quiet");
        drop(lock);
        fast_wait_status(&sess, "lock client cleanup", |s| {
            status_u64(s, "active_connections") == base_ids.len() as u64
                && sorted_ids(s) == base_ids_sorted
                && status_u64(s, "accepted_connections") == expected_accepted
        });
        counts.lock_unlocks += 1;
        counts.lock_cycles += 1;

        let ws_u = inspect_workspace(&sess);
        let session_u = str_field(&ws_u, "authority_session_id").to_string();
        let layout_u = u64_field(&ws_u, "layout_generation");
        assert_eq!(session_u, pre_lock_session);
        assert!(
            layout_u > pre_lock_layout,
            "unlock must advance layout generation"
        );
        wait_output_not_solid(&sess, current_epoch, lock_color, "unlock ordinary frame");
        counts.lock_unlock_frame_checks += 1;

        let _ = a.pump(Duration::from_millis(1));
        let _ = b.pump(Duration::from_millis(1));
        let before_a = client_counts(&a);
        let before_b = client_counts(&b);
        let (_, stale_input) = input_cmd(
            &sess,
            a_id,
            &session_u,
            Some(pre_lock_layout),
            InputAction::PointerClick {
                x: 1,
                y: 1,
                button: BTN_LEFT,
            },
        );
        assert_input_error(&stale_input, "stale_layout_generation");
        let stale_capture = capture_raw(
            &sess.runtime_dir,
            &capture_request_json(a_id, Some(pre_lock_layout), Some(&session_u)),
        );
        assert_capture_error(&stale_capture, "stale_layout_generation");
        counts.lock_post_unlock_stale_rejects += 2;
        let _ = a.pump(Duration::from_millis(1));
        let _ = b.pump(Duration::from_millis(1));
        assert_no_new_events(&before_a, &client_counts(&a), "lock stale post-unlock A");
        assert_no_new_events(&before_b, &client_counts(&b), "lock stale post-unlock B");

        let (session_u, layout_u) = ensure_focus_app(&sess, APP_LOCK_A);
        assert_eq!(session_u, pre_lock_session);
        let ws_in = inspect_workspace(&sess);
        let (ax, ay, _, _) = entry_rect(&window_entry_from_ws(&ws_in, APP_LOCK_A));
        let (px, py) = pick_local_coords(&mut rng, ax, ay, LOCK_WA, LOCK_HA, last_pointer_global);
        let reply = click_and_verify(
            &sess,
            &mut a,
            &mut b,
            a_id,
            &session_u,
            layout_u,
            px,
            py,
            BTN_LEFT,
            "lock fresh post-unlock input",
        );
        cg_a.check_value(&reply, "lock fresh post-unlock input");
        last_pointer_global = Some((ax + px as i32, ay + py as i32));
        counts.lock_post_unlock_inputs += 1;
        let fresh_cap = capture_window_ok(
            &sess,
            a_id,
            LOCK_WA,
            LOCK_HA,
            tag_a,
            Some(&session_u),
            Some(layout_u),
            current_epoch,
        );
        cg_a.check_value(&fresh_cap.value, "lock fresh post-unlock capture");
        counts.lock_post_unlock_captures += 1;
        counts.captures_ok += 1;
        counts.captures_fresh_worker += 1;

        a.create_source_label(12)
            .expect("post-unlock stale serial source 12");
        a.source_offer_mime(12, TEXT_MIME)
            .expect("post-unlock stale serial mime");
        a.set_source_payload(12, TEXT_MIME, b"pre-lock-serial-stale");
        let ev_before = a.data_selection_events().len();
        a.set_selection_source(Some(12), serial)
            .expect("stale serial after unlock request");
        a.pump(Duration::from_millis(2))
            .expect("pump stale serial after unlock");
        assert_eq!(
            a.data_selection_events().len(),
            ev_before,
            "pre-lock serial must not authorize selection after unlock"
        );
        counts.lock_post_unlock_stale_selection_rejects += 1;
        a.destroy_source_label(12)
            .expect("destroy stale serial source 12");

        let fresh_serial = input_key_serial(&sess, &mut a, a_id, &session_u, layout_u, KEY_H);
        a.create_source_label(13)
            .expect("post-unlock fresh source 13");
        a.source_offer_mime(13, TEXT_MIME)
            .expect("post-unlock fresh mime");
        a.set_source_payload(13, TEXT_MIME, b"post-unlock-fresh");
        let before = a.data_selection_events().len();
        a.set_selection_source(Some(13), fresh_serial)
            .expect("fresh serial selection after unlock");
        a.wait_data_offer(before + 1, T, "fresh post-unlock offer")
            .expect("fresh post-unlock offer");
        counts.lock_post_unlock_fresh_selection += 1;
        a.destroy_source_label(13)
            .expect("destroy post-unlock fresh source 13");
        a.destroy_source_label(10)
            .expect("destroy pre-lock source 10");

        // Hidden workspace/placement separation: capture retains hierarchy for
        // hidden targets; targeted input rejects without redirect.
        if hidden_choice == 1 {
            let (sess_h, layout_h, _ws_h) = apply_and_refresh(
                &sess,
                ControlAction::SwitchWorkspace {
                    target_workspace: 2,
                },
                "lock hidden switch",
            );
            assert_eq!(sess_h, pre_lock_session);
            let ws_h = inspect_workspace(&sess);
            assert!(!window_visible(&ws_h, APP_LOCK_A));
            assert!(!window_visible(&ws_h, APP_LOCK_B));
            let hidden_cap = capture_window_ok(
                &sess,
                a_id,
                LOCK_WA,
                LOCK_HA,
                tag_a,
                Some(&sess_h),
                Some(layout_h),
                current_epoch,
            );
            cg_a.check_value(&hidden_cap.value, "lock hidden capture A");
            counts.lock_hidden_capture_ok += 1;
            let _ = a.pump(Duration::from_millis(1));
            let _ = b.pump(Duration::from_millis(1));
            let before_cap_a = client_counts(&a);
            let before_cap_b = client_counts(&b);
            let (_, hidden_in) = input_cmd(
                &sess,
                a_id,
                &sess_h,
                Some(layout_h),
                InputAction::PointerClick {
                    x: 3,
                    y: 4,
                    button: BTN_LEFT,
                },
            );
            assert_input_error(&hidden_in, "no_target");
            let _ = a.pump(Duration::from_millis(1));
            let _ = b.pump(Duration::from_millis(1));
            assert_no_new_events(&before_cap_a, &client_counts(&a), "lock hidden input A");
            assert_no_new_events(&before_cap_b, &client_counts(&b), "lock hidden input B");
            counts.lock_hidden_input_rejects += 1;
            let (sess_b, _layout_b, _ws_b) = apply_and_refresh(
                &sess,
                ControlAction::SwitchWorkspace {
                    target_workspace: 1,
                },
                "lock hidden back",
            );
            assert_eq!(sess_b, pre_lock_session);
            let ws_b = inspect_workspace(&sess);
            assert!(window_visible(&ws_b, APP_LOCK_A) && window_visible(&ws_b, APP_LOCK_B));
            counts.lock_hidden_checks += 1;
        } else if hidden_choice == 2 {
            let (sess_h, layout_h, _ws_h) = apply_and_refresh(
                &sess,
                ControlAction::MoveWindow {
                    window_id: b_id,
                    target_workspace: 2,
                    follow: false,
                },
                "lock move B hidden",
            );
            assert_eq!(sess_h, pre_lock_session);
            let ws_h = inspect_workspace(&sess);
            assert!(!window_visible(&ws_h, APP_LOCK_B));
            assert!(window_visible(&ws_h, APP_LOCK_A));
            let hidden_cap = capture_window_ok(
                &sess,
                b_id,
                LOCK_WB,
                LOCK_HB,
                tag_b,
                Some(&sess_h),
                Some(layout_h),
                current_epoch,
            );
            cg_b.check_value(&hidden_cap.value, "lock hidden capture B");
            counts.lock_hidden_capture_ok += 1;
            let _ = a.pump(Duration::from_millis(1));
            let _ = b.pump(Duration::from_millis(1));
            let before_cap_a = client_counts(&a);
            let before_cap_b = client_counts(&b);
            let (_, hidden_in) = input_cmd(
                &sess,
                b_id,
                &sess_h,
                Some(layout_h),
                InputAction::PointerClick {
                    x: 3,
                    y: 4,
                    button: BTN_LEFT,
                },
            );
            assert_input_error(&hidden_in, "no_target");
            let _ = a.pump(Duration::from_millis(1));
            let _ = b.pump(Duration::from_millis(1));
            assert_no_new_events(&before_cap_a, &client_counts(&a), "lock hidden input A");
            assert_no_new_events(&before_cap_b, &client_counts(&b), "lock hidden input B");
            counts.lock_hidden_input_rejects += 1;
            let (sess_b, _layout_b, _ws_b) = apply_and_refresh(
                &sess,
                ControlAction::MoveWindow {
                    window_id: b_id,
                    target_workspace: 1,
                    follow: false,
                },
                "lock move B back",
            );
            assert_eq!(sess_b, pre_lock_session);
            let ws_b = inspect_workspace(&sess);
            assert!(window_visible(&ws_b, APP_LOCK_B));
            counts.lock_hidden_checks += 1;
        }

        drain_new_offers(&mut a, &mut a_data_idx, &mut a_prim_idx);
        drain_new_offers(&mut b, &mut b_data_idx, &mut b_prim_idx);
        trend.maybe_sample(ordinal as u64, &sess);
    }

    sess.quit();
    court.trend.merge(trend.finish("primitive_lock_hidden"));
    court.counts.merge(&counts);
    assert_eq!(counts.forbidden_frames(), 0);
    assert_eq!(counts.zero_invariant_total(), 0);
}

fn percentile(sorted: &[u64], pct: usize) -> u64 {
    if sorted.is_empty() {
        return 0;
    }
    let idx = ((sorted.len() - 1) * pct) / 100;
    sorted[idx]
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

fn print_court(c: &PrimitiveCourtStats) {
    let (d50, d95, d99, dmax) = latency_stats(&c.latencies.detect_us);
    let (r50, r95, r99, rmax) = latency_stats(&c.latencies.recover_us);
    let (p50, p95, p99, pmax) = latency_stats(&c.latencies.verify_after_detect_us);
    println!(
        "PIKES-PRIMITIVES court={} status={} expected={} completed={} remaining={} sessions={} wall_ms={}",
        c.name,
        if c.completed == c.expected { "PASS" } else { "INCOMPLETE" },
        c.expected,
        c.completed,
        c.expected.saturating_sub(c.completed),
        c.sessions,
        c.wall_ms
    );
    println!(
        "PIKES-PRIMITIVES court={} detect_us p50={d50} p95={d95} p99={d99} max={dmax} | recover_us p50={r50} p95={r95} p99={r99} max={rmax} | verify_after_detect_us p50={p50} p95={p95} p99={p99} max={pmax}",
        c.name
    );
    println!(
        "PIKES-PRIMITIVES court={} resource fd_min={} fd_max={} rss_min_kib={} rss_max_kib={} rss_span_max_kib={} rss_growth_max_kib={} trend_samples={}",
        c.name,
        c.trend.fd_min,
        c.trend.fd_max,
        c.trend.rss_min_kib,
        c.trend.rss_max_kib,
        c.trend.rss_span_max_kib,
        c.trend.rss_growth_max_kib,
        c.trend.samples
    );
    println!(
        "PIKES-PRIMITIVES court={} zero_invariants forbidden_frames={} reconnect_events={} raw_leak_events={} wrong_target_events={} stale_completion_accepts={}",
        c.name,
        c.counts.forbidden_frames(),
        c.counts.reconnect_events,
        c.counts.raw_leak_events,
        c.counts.wrong_target_events,
        c.counts.stale_completion_accepts
    );
}

fn write_receipt(
    cfg: &ShardConfig,
    courts: &[PrimitiveCourtStats],
    status: &str,
    completed_total: u64,
    expected_total: u64,
    remaining_total: u64,
    wall: Duration,
) -> PathBuf {
    fs::create_dir_all(&cfg.receipt_dir).expect("create receipt directory");
    let path = cfg.receipt_dir.join(format!(
        "primitives-campaign-shard-{}-of-{}.json",
        cfg.shard, cfg.shards
    ));
    let mut out = String::new();
    out.push_str("{\n");
    out.push_str("  \"suite\": \"primitives\",\n");
    out.push_str(&format!("  \"status\": \"{status}\",\n"));
    out.push_str(&format!("  \"profile\": \"{}\",\n", cfg.profile));
    out.push_str(&format!("  \"seed_base\": \"{:#x}\",\n", BASE_SEED));
    out.push_str(&format!("  \"shard\": {},\n", cfg.shard));
    out.push_str(&format!("  \"shards\": {},\n", cfg.shards));
    out.push_str(&format!("  \"max_seconds\": {},\n", cfg.max_seconds));
    out.push_str(&format!("  \"wall_ms\": {},\n", wall.as_millis()));
    out.push_str(&format!(
        "  \"campaign_total_recoveries\": {},\n",
        100_000u64
    ));
    out.push_str(&format!("  \"expected_recoveries\": {expected_total},\n"));
    out.push_str(&format!("  \"completed_recoveries\": {completed_total},\n"));
    out.push_str(&format!("  \"remaining_recoveries\": {remaining_total},\n"));
    let forbidden: u64 = courts.iter().map(|c| c.counts.forbidden_frames()).sum();
    let frame_checks: u64 = courts
        .iter()
        .map(|c| c.counts.lock_forbidden_frame_checks)
        .sum();
    let reconnect: u64 = courts.iter().map(|c| c.counts.reconnect_events).sum();
    let raw_leak: u64 = courts.iter().map(|c| c.counts.raw_leak_events).sum();
    let wrong_target: u64 = courts.iter().map(|c| c.counts.wrong_target_events).sum();
    let stale_accepts: u64 = courts
        .iter()
        .map(|c| c.counts.stale_completion_accepts)
        .sum();
    out.push_str(&format!("  \"forbidden_frames_total\": {forbidden},\n"));
    out.push_str(&format!("  \"frame_checks_total\": {frame_checks},\n"));
    out.push_str(&format!("  \"reconnect_events_total\": {reconnect},\n"));
    out.push_str(&format!("  \"raw_leak_events_total\": {raw_leak},\n"));
    out.push_str(&format!(
        "  \"wrong_target_events_total\": {wrong_target},\n"
    ));
    out.push_str(&format!(
        "  \"stale_completion_accepts_total\": {stale_accepts},\n"
    ));
    out.push_str("  \"non_claims\": [\"headless_software_worker_synthetic_wayland_clients_authority_path\", \"no_physical_gpu_drm_scanout\", \"no_nested_parent_hidden_placement_in_campaign\", \"no_real_toolkit_or_browser_in_campaign\", \"paused_restore_latencies_include_harness_hold\"],\n");
    out.push_str("  \"courts\": [\n");
    for (idx, c) in courts.iter().enumerate() {
        let (d50, d95, d99, dmax) = latency_stats(&c.latencies.detect_us);
        let (r50, r95, r99, rmax) = latency_stats(&c.latencies.recover_us);
        let (p50, p95, p99, pmax) = latency_stats(&c.latencies.verify_after_detect_us);
        out.push_str("    {\n");
        out.push_str(&format!("      \"name\": \"{}\",\n", c.name));
        out.push_str(&format!(
            "      \"status\": \"{}\",\n",
            if c.completed == c.expected {
                "PASS"
            } else {
                "INCOMPLETE"
            }
        ));
        out.push_str(&format!("      \"expected\": {},\n", c.expected));
        out.push_str(&format!("      \"completed\": {},\n", c.completed));
        out.push_str(&format!(
            "      \"remaining\": {},\n",
            c.expected.saturating_sub(c.completed)
        ));
        out.push_str(&format!("      \"sessions\": {},\n", c.sessions));
        out.push_str(&format!("      \"wall_ms\": {},\n", c.wall_ms));
        out.push_str(&format!(
            "      \"detect_us\": {{\"p50\": {d50}, \"p95\": {d95}, \"p99\": {d99}, \"max\": {dmax}}},\n"
        ));
        out.push_str(&format!(
            "      \"recover_us\": {{\"p50\": {r50}, \"p95\": {r95}, \"p99\": {r99}, \"max\": {rmax}}},\n"
        ));
        out.push_str(&format!(
            "      \"verify_after_detect_us\": {{\"p50\": {p50}, \"p95\": {p95}, \"p99\": {p99}, \"max\": {pmax}}},\n"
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
        out.push_str(&format!("      \"counters\": {},\n", c.counts.to_json()));
        out.push_str(
            "      \"non_claims\": [\"headless_software_worker_synthetic_wayland_clients\"]\n",
        );
        out.push_str("    }");
        if idx + 1 == courts.len() {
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
#[ignore = "invoke via ./lab/run primitives-campaign"]
fn primitives_campaign() {
    assert_eq!(
        PrimitiveCourt::ALL
            .map(|court| court.total())
            .into_iter()
            .sum::<u64>(),
        100_000,
        "primitives campaign court totals must sum to 100,000"
    );
    let cfg = ShardConfig::from_env();
    let deadline = Deadline::new(cfg.max_seconds);
    let started = Instant::now();
    let mut courts: Vec<PrimitiveCourtStats> = PrimitiveCourt::ALL
        .iter()
        .map(|court| PrimitiveCourtStats::new(*court, range_len(&cfg.slice(court.total()))))
        .collect();
    for (idx, court) in PrimitiveCourt::ALL.iter().enumerate() {
        let range = cfg.slice(court.total());
        let t = Instant::now();
        if !range.is_empty() && !deadline.expired() {
            match court {
                PrimitiveCourt::Input => run_primitive_input(range, &deadline, &mut courts[idx]),
                PrimitiveCourt::Capture => {
                    run_primitive_capture(range, &deadline, &mut courts[idx])
                }
                PrimitiveCourt::Clipboard => {
                    run_primitive_clipboard(range, &deadline, &mut courts[idx])
                }
                PrimitiveCourt::LockHidden => {
                    run_primitive_lock_hidden(range, &deadline, &mut courts[idx])
                }
            }
        }
        courts[idx].wall_ms = t.elapsed().as_millis();
    }
    let wall = started.elapsed();
    for c in &courts {
        print_court(c);
    }
    let expected_total: u64 = courts.iter().map(|c| c.expected).sum();
    let completed_total: u64 = courts.iter().map(|c| c.completed).sum();
    let remaining_total = expected_total.saturating_sub(completed_total);
    let incomplete = courts.iter().any(|c| c.completed < c.expected);
    let zero_bad = courts.iter().any(|c| c.counts.zero_invariant_total() > 0);
    let status = if incomplete {
        "INCOMPLETE"
    } else if zero_bad {
        "FAIL"
    } else {
        "PASS"
    };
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
        "primitives-campaign: suite=primitives shard={}/{} status={} expected={} completed={} remaining={} wall_ms={} profile={} receipt={}",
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
    if incomplete || zero_bad {
        let _ = std::io::Write::flush(&mut std::io::stdout());
        panic!(
            "{status} shard={}/{} completed={} expected={} remaining={} forbidden_frames={} reconnect={} raw_leak={} stale_accepts={} receipt={}",
            cfg.shard,
            cfg.shards,
            completed_total,
            expected_total,
            remaining_total,
            courts.iter().map(|c| c.counts.forbidden_frames()).sum::<u64>(),
            courts.iter().map(|c| c.counts.reconnect_events).sum::<u64>(),
            courts.iter().map(|c| c.counts.raw_leak_events).sum::<u64>(),
            courts
                .iter()
                .map(|c| c.counts.stale_completion_accepts)
                .sum::<u64>(),
            receipt.display()
        );
    }
}
