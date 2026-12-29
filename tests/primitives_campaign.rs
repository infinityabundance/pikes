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
//! - `primitive_input` (20,000): authorized target-bound pointer/key actions on
//!   two real tiled Wayland clients, truthful dispatched/status/generation
//!   metadata, wrong-session/old-layout/unknown-window/out-of-bounds/
//!   not-focused/wrong-version/invalid-action/hidden-workspace rejections with
//!   no wrong-window delivery, worker-independent delivery during paused
//!   recovery, stable window ids/connection ids/accepted connections across
//!   recovery, follow-up targeted delivery after recovery, and a post-recovery
//!   layout bump proving pre-kill generation-pinned requests reject.
//! - `primitive_capture` (20,000): authorized per-window hierarchy capture via
//!   out-of-band memfd/SCM_RIGHTS with exact PPM oracle verification,
//!   `fresh_worker`/new-epoch metadata, stale session/layout, unknown/destroyed/
//!   unmapped/invalid targets, hidden-workspace capture with retained hierarchy
//!   and hidden input rejection, occasional lock rejection, recovering-worker
//!   `capture_unavailable` (no fabricated pixels/fd), post-recovery capture
//!   with the new `worker_epoch`, no pixel/hash logging and bounded FD/RSS.
//! - `primitive_clipboard` (20,000): real client `wl_data_device` + primary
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
//! - `boundary_shell_protocols` (20,000): long-lived WM session with real
//!   Wayland clients over the D146-D151 authority boundaries: real
//!   `zwlr_foreign_toplevel_manager_v1` v3 handles (initial/changed
//!   title/app_id/activated/fullscreen/workspace events with done, occasional
//!   activate/close/fullscreen/closed-stale handling, durable handle identity
//!   across recovery); real `hyprland_toplevel_mapping_v1` exact hi/lo
//!   `0x<window_id>` mapping, one-shot cleanup, closed/stale failed and
//!   wrong-client fail-closed rejection across recovery; real
//!   `hyprland_focus_grab_v1` whitelist active/cleared, inside/outside pointer,
//!   motion, keyboard routing, grab/surface destroy, second-grab replacement
//!   and lock clearing; real `hyprland_global_shortcuts_v1` registration plus
//!   adapter-installed `rec 64 57 global omarchy:menu.root`, paired
//!   pressed/released timestamps, unknown/unrelated suppression, duplicate and
//!   bound rejection, destroy/disconnect cleanup and lock suppression; mapped
//!   layer `wl_surface.set_input_region` empty click-through, add/subtract/clear
//!   and committed state-only updates; occasional lock transition with grab
//!   clearing, shortcut suppression, foreign-control refusal and restoration
//!   preserving connection identity; D153 bounded toplevel
//!   `wl_surface.set_input_region` empty click-through (state-only commit,
//!   keyboard focus unchanged), restore-to-whole and held-empty-region
//!   persistence across worker SIGKILL/recovery; D154 bounded
//!   `ext-idle-notify-v1` v2 notification creation (timeout 0, alternating
//!   `get_idle_notification`/`get_input_idle_notification`), exactly one
//!   `idled`, coherent state across worker recovery with no duplicate event,
//!   one `resumed` on genuine seat activity, re-arm and clean destroy; bounded
//!   FD/RSS.
//!
//! D152 kept the union at exactly 100,000 (five 20,000 sub-courts) and its full
//! 100,000-recovery PASS remains historical. D156 keeps the same five 20,000
//! split (union exactly 100,000) and extends only the
//! `boundary_shell_protocols` sub-court with the D153 toplevel input-region and
//! D154 idle-notification boundaries; see `docs/decisions.md` D156.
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
use std::io::{BufRead, BufReader, Write};
use std::net::Shutdown;
use std::ops::Range;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use common::capture::{
    array_field, assert_capture_error, bool_field, capture_oracle_rgb, capture_raw,
    capture_request_json, str_field, u64_field, verify_capture_image, CaptureLayer, CaptureReply,
};
use common::surface::{pattern_pixels, SurfaceClient};
use common::{
    parse_layer_layout, solid_pixels, FixtureLayer, FixtureRegionRect, LockFixtureClient,
    SessionProc, WmFixtureClient,
};
use pikes::core::control::{
    validate_response_envelope, ControlAction, ControlCommand, InputAction, InputAxis,
    InspectTarget, JsonValue,
};
use pikes::core::{OUTPUT_HEIGHT, OUTPUT_WIDTH};
use rustix::event::{poll, PollFd, PollFlags, Timespec};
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

const APP_BND_A: &str = "pikes.prim.boundary.a";
const APP_BND_B: &str = "pikes.prim.boundary.b";
const BND_TITLE_A: &str = "BoundaryAlpha";
const BND_TITLE_B: &str = "BoundaryBeta";
const BND_COL_A: [u8; 4] = [0x30, 0x60, 0x90, 0xFF];
const BND_COL_B: [u8; 4] = [0x90, 0x60, 0x30, 0xFF];
const BND_LAYER_TOP_COL: [u8; 4] = [0x20, 0x80, 0x30, 0xFF];
const BND_LAYER_OVER_COL: [u8; 4] = [0x70, 0x30, 0x90, 0xFF];
const BND_LAYER_GRAB_COL: [u8; 4] = [0xE0, 0xE0, 0x10, 0xFF];
const BND_LAYER_TMP_COL: [u8; 4] = [0x10, 0xE0, 0xE0, 0xFF];
const BND_ANCHOR_TOP_LEFT: u32 = 1 | 4;
const BND_ANCHOR_BOTTOM_RIGHT: u32 = 2 | 8;
const BND_ANCHOR_BOTTOM_LEFT: u32 = 2 | 4;
const BND_MOD_SUPER: u32 = 64;
const BND_KEY_SPACE: u32 = 57;
const BND_KEY_COMMA: u32 = 51;
const BND_KEY_G: u32 = 34;
const BND_FOREIGN_STATE_ACTIVATED: u32 = 2;
const BND_FOREIGN_STATE_FULLSCREEN: u32 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PrimitiveCourt {
    Input,
    Capture,
    Clipboard,
    LockHidden,
    BoundaryShellProtocols,
}

impl PrimitiveCourt {
    const ALL: [PrimitiveCourt; 5] = [
        PrimitiveCourt::Input,
        PrimitiveCourt::Capture,
        PrimitiveCourt::Clipboard,
        PrimitiveCourt::LockHidden,
        PrimitiveCourt::BoundaryShellProtocols,
    ];

    fn name(self) -> &'static str {
        match self {
            PrimitiveCourt::Input => "primitive_input",
            PrimitiveCourt::Capture => "primitive_capture",
            PrimitiveCourt::Clipboard => "primitive_clipboard",
            PrimitiveCourt::LockHidden => "primitive_lock_hidden",
            PrimitiveCourt::BoundaryShellProtocols => "boundary_shell_protocols",
        }
    }

    fn total(self) -> u64 {
        match self {
            PrimitiveCourt::Input => 20_000,
            PrimitiveCourt::Capture => 20_000,
            PrimitiveCourt::Clipboard => 20_000,
            PrimitiveCourt::LockHidden => 20_000,
            PrimitiveCourt::BoundaryShellProtocols => 20_000,
        }
    }

    fn id(self) -> u64 {
        match self {
            PrimitiveCourt::Input => 31,
            PrimitiveCourt::Capture => 32,
            PrimitiveCourt::Clipboard => 33,
            PrimitiveCourt::LockHidden => 34,
            PrimitiveCourt::BoundaryShellProtocols => 35,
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
            boundary_recoveries,
            boundary_foreign_initial_events,
            boundary_foreign_titles,
            boundary_foreign_appids,
            boundary_foreign_states,
            boundary_foreign_activate,
            boundary_foreign_close,
            boundary_foreign_closed,
            boundary_foreign_stale_ignored,
            boundary_foreign_fullscreen,
            boundary_foreign_workspace,
            boundary_foreign_recovery,
            boundary_mapping_ok,
            boundary_mapping_failed,
            boundary_mapping_closed_failed,
            boundary_mapping_stale_failed,
            boundary_mapping_wrong_client_rejected,
            boundary_mapping_oneshot,
            boundary_mapping_recovery,
            boundary_mapping_cleanup,
            boundary_grab_activate,
            boundary_grab_cleared_outside,
            boundary_grab_commit_clear,
            boundary_grab_inside_pass,
            boundary_grab_motion_no_clear,
            boundary_grab_keyboard,
            boundary_grab_surface_destroy_clear,
            boundary_grab_destroy,
            boundary_grab_replace,
            boundary_grab_lock_clear,
            boundary_grab_recovery,
            boundary_grab_cleanup,
            boundary_shortcut_adapter_install,
            boundary_shortcut_register,
            boundary_shortcut_pressed,
            boundary_shortcut_released,
            boundary_shortcut_timestamp_ok,
            boundary_shortcut_unknown_target_no_event,
            boundary_shortcut_unrelated_chord_no_event,
            boundary_shortcut_duplicate_release_ignored,
            boundary_shortcut_duplicate_rejected,
            boundary_shortcut_bounds_rejected,
            boundary_shortcut_suppressed_lock,
            boundary_shortcut_destroy_cleanup,
            boundary_shortcut_disconnect_cleanup,
            boundary_shortcut_recovery,
            boundary_region_empty_clickthrough,
            boundary_region_add_hit,
            boundary_region_subtract_hole,
            boundary_region_commit_update,
            boundary_region_clear_whole,
            boundary_region_recovery,
            boundary_lock_transitions,
            boundary_lock_grab_cleared,
            boundary_lock_shortcut_suppressed,
            boundary_lock_foreign_refused,
            boundary_lock_kills_locked,
            boundary_lock_stale_cleanup,
            boundary_lock_restore,
            boundary_lock_connection_preserved,
            boundary_no_stale_checks,
            boundary_no_duplicate_checks,
            boundary_no_wrong_target_checks,
            boundary_no_reconnect_checks,
            boundary_no_leak_checks,
            boundary_cleanup_checks,
            boundary_toplevel_region_empty,
            boundary_toplevel_region_restored,
            boundary_toplevel_region_recovery,
            boundary_idle_created,
            boundary_idle_idled,
            boundary_idle_recovery,
            boundary_idle_resumed,
            boundary_idle_destroyed,
            boundary_idle_input_variant,
            forbidden_frames,
            reconnect_events,
            raw_leak_events,
            wrong_target_events,
            stale_completion_accepts,
        );
    };
}

macro_rules! for_each_boundary_count {
    ($m:ident) => {
        $m!(
            boundary_recoveries,
            boundary_foreign_initial_events,
            boundary_foreign_titles,
            boundary_foreign_appids,
            boundary_foreign_states,
            boundary_foreign_activate,
            boundary_foreign_close,
            boundary_foreign_closed,
            boundary_foreign_stale_ignored,
            boundary_foreign_fullscreen,
            boundary_foreign_workspace,
            boundary_foreign_recovery,
            boundary_mapping_ok,
            boundary_mapping_failed,
            boundary_mapping_closed_failed,
            boundary_mapping_stale_failed,
            boundary_mapping_wrong_client_rejected,
            boundary_mapping_oneshot,
            boundary_mapping_recovery,
            boundary_mapping_cleanup,
            boundary_grab_activate,
            boundary_grab_cleared_outside,
            boundary_grab_commit_clear,
            boundary_grab_inside_pass,
            boundary_grab_motion_no_clear,
            boundary_grab_keyboard,
            boundary_grab_surface_destroy_clear,
            boundary_grab_destroy,
            boundary_grab_replace,
            boundary_grab_lock_clear,
            boundary_grab_recovery,
            boundary_grab_cleanup,
            boundary_shortcut_adapter_install,
            boundary_shortcut_register,
            boundary_shortcut_pressed,
            boundary_shortcut_released,
            boundary_shortcut_timestamp_ok,
            boundary_shortcut_unknown_target_no_event,
            boundary_shortcut_unrelated_chord_no_event,
            boundary_shortcut_duplicate_release_ignored,
            boundary_shortcut_duplicate_rejected,
            boundary_shortcut_bounds_rejected,
            boundary_shortcut_suppressed_lock,
            boundary_shortcut_destroy_cleanup,
            boundary_shortcut_disconnect_cleanup,
            boundary_shortcut_recovery,
            boundary_region_empty_clickthrough,
            boundary_region_add_hit,
            boundary_region_subtract_hole,
            boundary_region_commit_update,
            boundary_region_clear_whole,
            boundary_region_recovery,
            boundary_lock_transitions,
            boundary_lock_grab_cleared,
            boundary_lock_shortcut_suppressed,
            boundary_lock_foreign_refused,
            boundary_lock_kills_locked,
            boundary_lock_stale_cleanup,
            boundary_lock_restore,
            boundary_lock_connection_preserved,
            boundary_no_stale_checks,
            boundary_no_duplicate_checks,
            boundary_no_wrong_target_checks,
            boundary_no_reconnect_checks,
            boundary_no_leak_checks,
            boundary_cleanup_checks,
            boundary_toplevel_region_empty,
            boundary_toplevel_region_restored,
            boundary_toplevel_region_recovery,
            boundary_idle_created,
            boundary_idle_idled,
            boundary_idle_recovery,
            boundary_idle_resumed,
            boundary_idle_destroyed,
            boundary_idle_input_variant,
        );
    };
}

fn boundary_totals_to_json(courts: &[PrimitiveCourtStats]) -> String {
    let mut parts = Vec::new();
    macro_rules! emit {
        ($($field:ident),* $(,)?) => {
            $(
                let total: u64 = courts.iter().map(|court| court.counts.$field).sum();
                parts.push(format!("\"{}\":{}", stringify!($field), total));
            )*
        };
    }
    for_each_boundary_count!(emit);
    format!("{{{}}}", parts.join(","))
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
    boundary_recoveries: u64,
    boundary_foreign_initial_events: u64,
    boundary_foreign_titles: u64,
    boundary_foreign_appids: u64,
    boundary_foreign_states: u64,
    boundary_foreign_activate: u64,
    boundary_foreign_close: u64,
    boundary_foreign_closed: u64,
    boundary_foreign_stale_ignored: u64,
    boundary_foreign_fullscreen: u64,
    boundary_foreign_workspace: u64,
    boundary_foreign_recovery: u64,
    boundary_mapping_ok: u64,
    boundary_mapping_failed: u64,
    boundary_mapping_closed_failed: u64,
    boundary_mapping_stale_failed: u64,
    boundary_mapping_wrong_client_rejected: u64,
    boundary_mapping_oneshot: u64,
    boundary_mapping_recovery: u64,
    boundary_mapping_cleanup: u64,
    boundary_grab_activate: u64,
    boundary_grab_cleared_outside: u64,
    boundary_grab_commit_clear: u64,
    boundary_grab_inside_pass: u64,
    boundary_grab_motion_no_clear: u64,
    boundary_grab_keyboard: u64,
    boundary_grab_surface_destroy_clear: u64,
    boundary_grab_destroy: u64,
    boundary_grab_replace: u64,
    boundary_grab_lock_clear: u64,
    boundary_grab_recovery: u64,
    boundary_grab_cleanup: u64,
    boundary_shortcut_adapter_install: u64,
    boundary_shortcut_register: u64,
    boundary_shortcut_pressed: u64,
    boundary_shortcut_released: u64,
    boundary_shortcut_timestamp_ok: u64,
    boundary_shortcut_unknown_target_no_event: u64,
    boundary_shortcut_unrelated_chord_no_event: u64,
    boundary_shortcut_duplicate_release_ignored: u64,
    boundary_shortcut_duplicate_rejected: u64,
    boundary_shortcut_bounds_rejected: u64,
    boundary_shortcut_suppressed_lock: u64,
    boundary_shortcut_destroy_cleanup: u64,
    boundary_shortcut_disconnect_cleanup: u64,
    boundary_shortcut_recovery: u64,
    boundary_region_empty_clickthrough: u64,
    boundary_region_add_hit: u64,
    boundary_region_subtract_hole: u64,
    boundary_region_commit_update: u64,
    boundary_region_clear_whole: u64,
    boundary_region_recovery: u64,
    boundary_lock_transitions: u64,
    boundary_lock_grab_cleared: u64,
    boundary_lock_shortcut_suppressed: u64,
    boundary_lock_foreign_refused: u64,
    boundary_lock_kills_locked: u64,
    boundary_lock_stale_cleanup: u64,
    boundary_lock_restore: u64,
    boundary_lock_connection_preserved: u64,
    boundary_no_stale_checks: u64,
    boundary_no_duplicate_checks: u64,
    boundary_no_wrong_target_checks: u64,
    boundary_no_reconnect_checks: u64,
    boundary_no_leak_checks: u64,
    boundary_cleanup_checks: u64,
    boundary_toplevel_region_empty: u64,
    boundary_toplevel_region_restored: u64,
    boundary_toplevel_region_recovery: u64,
    boundary_idle_created: u64,
    boundary_idle_idled: u64,
    boundary_idle_recovery: u64,
    boundary_idle_resumed: u64,
    boundary_idle_destroyed: u64,
    boundary_idle_input_variant: u64,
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
        expected_hierarchy_generation: None,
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
        InputAction::PointerClick {
            x: x as i32,
            y: y as i32,
            button,
        },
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
        InputAction::PointerMove {
            x: x as i32,
            y: y as i32,
        },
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
        InputAction::PointerAxis {
            x: x as i32,
            y: y as i32,
            axis,
            value,
        },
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
            x: x as i32,
            y: y as i32,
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
                    let (_, reply) = input_cmd(
                        &sess,
                        target_id,
                        &session,
                        Some(layout),
                        click(IN_W as i32, 5),
                    );
                    assert_input_error(&reply, "invalid_target");
                    counts.input_rejects_invalid_target += 1;
                    reply
                }
                4 => {
                    let (_, reply) = input_raw_json(
                        &sess,
                        &format!(
                            r#"{{"protocol_version":7,"op":"input","window_id":0,"expected_session_id":"{session}","action":{{"action":"pointer_move","x":1,"y":1}}}}"#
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
                            r#"{{"protocol_version":7,"op":"input","window_id":{target_id},"expected_session_id":"{session}","action":{{"action":"bogus"}}}}"#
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
                            r#"{{"protocol_version":7,"op":"input","window_id":{target_id},"action":{{"action":"pointer_move","x":1,"y":1}}}}"#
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
                        r#"{"protocol_version":7,"op":"capture","window_id":0}"#,
                    );
                    assert_capture_error(&r, "invalid_target");
                    counts.capture_rejects_invalid_target += 1;
                }
                4 => {
                    let r = capture_raw(
                        &sess.runtime_dir,
                        &format!(
                            r#"{{"protocol_version":7,"op":"capture","window_id":{window_id},"unexpected":1}}}}"#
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

mod bnd_mapping_generated {
    #![allow(dead_code, non_camel_case_types, unused_unsafe, unused_variables)]
    #![allow(non_upper_case_globals, non_snake_case, unused_imports)]
    #![allow(missing_docs, clippy::all)]

    pub mod client {
        use wayland_client;
        use wayland_client::protocol::*;
        use wayland_protocols::ext::foreign_toplevel_list::v1::client::*;
        use wayland_protocols_wlr::foreign_toplevel::v1::client::*;

        pub mod __interfaces {
            use wayland_client::backend as wayland_backend;
            use wayland_client::protocol::__interfaces::*;
            use wayland_protocols::ext::foreign_toplevel_list::v1::client::__interfaces::*;
            use wayland_protocols_wlr::foreign_toplevel::v1::client::__interfaces::*;

            wayland_scanner::generate_interfaces!(
                "protocols/hyprland/hyprland-toplevel-mapping-v1.xml"
            );
        }
        use self::__interfaces::*;

        wayland_scanner::generate_client_code!(
            "protocols/hyprland/hyprland-toplevel-mapping-v1.xml"
        );
    }
}

mod bnd_shortcuts_generated {
    #![allow(dead_code, non_camel_case_types, unused_unsafe, unused_variables)]
    #![allow(non_upper_case_globals, non_snake_case, unused_imports)]
    #![allow(missing_docs, clippy::all)]

    pub mod client {
        use wayland_client;
        use wayland_client::protocol::*;

        pub mod __interfaces {
            use wayland_client::backend as wayland_backend;
            use wayland_client::protocol::__interfaces::*;

            wayland_scanner::generate_interfaces!(
                "protocols/hyprland/hyprland-global-shortcuts-v1.xml"
            );
        }
        use self::__interfaces::*;

        wayland_scanner::generate_client_code!(
            "protocols/hyprland/hyprland-global-shortcuts-v1.xml"
        );
    }
}

use bnd_mapping_generated::client::hyprland_toplevel_mapping_manager_v1::{
    self as bnd_mapping_manager_proto, HyprlandToplevelMappingManagerV1,
};
use bnd_mapping_generated::client::hyprland_toplevel_window_mapping_handle_v1::{
    self as bnd_mapping_handle_proto, HyprlandToplevelWindowMappingHandleV1,
};
use bnd_shortcuts_generated::client::hyprland_global_shortcut_v1::{
    self as bnd_shortcut_proto, HyprlandGlobalShortcutV1,
};
use bnd_shortcuts_generated::client::hyprland_global_shortcuts_manager_v1::{
    self as bnd_shortcuts_manager_proto, HyprlandGlobalShortcutsManagerV1,
};
use wayland_client::backend::WaylandError;
use wayland_client::globals::{registry_queue_init, GlobalList, GlobalListContents};
use wayland_client::protocol::{wl_output, wl_registry, wl_seat};
use wayland_client::{
    delegate_noop, event_created_child, Connection, Dispatch, EventQueue, Proxy, QueueHandle,
};
use wayland_protocols::ext::idle_notify::v1::client::ext_idle_notification_v1::{
    self as bnd_idle_notification_proto, ExtIdleNotificationV1,
};
use wayland_protocols::ext::idle_notify::v1::client::ext_idle_notifier_v1::{
    self as bnd_idle_notifier_proto, ExtIdleNotifierV1,
};
use wayland_protocols_wlr::foreign_toplevel::v1::client::zwlr_foreign_toplevel_handle_v1::{
    self as bnd_wlr_handle_proto, ZwlrForeignToplevelHandleV1,
};
use wayland_protocols_wlr::foreign_toplevel::v1::client::zwlr_foreign_toplevel_manager_v1::{
    self as bnd_wlr_manager_proto, ZwlrForeignToplevelManagerV1,
};

#[derive(Clone, Debug, PartialEq, Eq)]
enum BndObsEvent {
    Title(String),
    AppId(String),
    State(Vec<u32>),
    OutputEnter(u32),
    OutputLeave(u32),
    Done,
    Closed,
    Parent,
}

struct BndHandleObs {
    proxy: ZwlrForeignToplevelHandleV1,
    title: Option<String>,
    app_id: Option<String>,
    states: Vec<u32>,
    outputs: Vec<u32>,
    done_count: u32,
    closed_count: u32,
    parent_seen: bool,
    events: Vec<BndObsEvent>,
}

impl BndHandleObs {
    fn new(proxy: ZwlrForeignToplevelHandleV1) -> Self {
        Self {
            proxy,
            title: None,
            app_id: None,
            states: Vec::new(),
            outputs: Vec::new(),
            done_count: 0,
            closed_count: 0,
            parent_seen: false,
            events: Vec::new(),
        }
    }
}

#[derive(Default)]
struct BndManagerState {
    handles: BTreeMap<u32, BndHandleObs>,
    order: Vec<u32>,
    finished_managers: Vec<u32>,
}

impl BndManagerState {
    fn handle_id_for_app(&self, app_id: &str) -> Option<u32> {
        self.handles.iter().find_map(|(id, obs)| {
            (obs.closed_count == 0 && obs.app_id.as_deref() == Some(app_id)).then_some(*id)
        })
    }

    fn handle(&self, id: u32) -> &BndHandleObs {
        self.handles
            .get(&id)
            .unwrap_or_else(|| panic!("missing boundary handle {id}"))
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for BndManagerState {
    fn event(
        _state: &mut Self,
        _proxy: &wl_registry::WlRegistry,
        _event: wl_registry::Event,
        _data: &GlobalListContents,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ZwlrForeignToplevelManagerV1, ()> for BndManagerState {
    fn event(
        state: &mut Self,
        proxy: &ZwlrForeignToplevelManagerV1,
        event: bnd_wlr_manager_proto::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        match event {
            bnd_wlr_manager_proto::Event::Toplevel { toplevel } => {
                let id = toplevel.id().protocol_id();
                state.order.push(id);
                state.handles.insert(id, BndHandleObs::new(toplevel));
            }
            bnd_wlr_manager_proto::Event::Finished => {
                state.finished_managers.push(proxy.id().protocol_id());
            }
            _ => {}
        }
    }

    event_created_child!(BndManagerState, ZwlrForeignToplevelManagerV1, [
        bnd_wlr_manager_proto::EVT_TOPLEVEL_OPCODE =>
            (ZwlrForeignToplevelHandleV1, ()),
    ]);
}

impl Dispatch<ZwlrForeignToplevelHandleV1, ()> for BndManagerState {
    fn event(
        state: &mut Self,
        proxy: &ZwlrForeignToplevelHandleV1,
        event: bnd_wlr_handle_proto::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        let id = proxy.id().protocol_id();
        let Some(obs) = state.handles.get_mut(&id) else {
            return;
        };
        match event {
            bnd_wlr_handle_proto::Event::Title { title } => {
                obs.title = Some(title.clone());
                obs.events.push(BndObsEvent::Title(title));
            }
            bnd_wlr_handle_proto::Event::AppId { app_id } => {
                obs.app_id = Some(app_id.clone());
                obs.events.push(BndObsEvent::AppId(app_id));
            }
            bnd_wlr_handle_proto::Event::State { state } => {
                let states: Vec<u32> = state
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|chunk| u32::from_ne_bytes(*chunk))
                    .collect();
                obs.states = states.clone();
                obs.events.push(BndObsEvent::State(states));
            }
            bnd_wlr_handle_proto::Event::OutputEnter { output } => {
                let output_id = output.id().protocol_id();
                if !obs.outputs.contains(&output_id) {
                    obs.outputs.push(output_id);
                }
                obs.events.push(BndObsEvent::OutputEnter(output_id));
            }
            bnd_wlr_handle_proto::Event::OutputLeave { output } => {
                let output_id = output.id().protocol_id();
                obs.outputs.retain(|id| *id != output_id);
                obs.events.push(BndObsEvent::OutputLeave(output_id));
            }
            bnd_wlr_handle_proto::Event::Done => {
                obs.done_count += 1;
                obs.events.push(BndObsEvent::Done);
            }
            bnd_wlr_handle_proto::Event::Closed => {
                obs.closed_count += 1;
                obs.events.push(BndObsEvent::Closed);
            }
            bnd_wlr_handle_proto::Event::Parent { .. } => {
                obs.parent_seen = true;
                obs.events.push(BndObsEvent::Parent);
            }
            _ => {}
        }
    }
}

delegate_noop!(BndManagerState: ignore wl_output::WlOutput);
delegate_noop!(BndManagerState: ignore wl_seat::WlSeat);

struct BndManagerClient {
    conn: Connection,
    event_queue: EventQueue<BndManagerState>,
    state: BndManagerState,
    globals: GlobalList,
    _managers: Vec<ZwlrForeignToplevelManagerV1>,
    output: wl_output::WlOutput,
    seat: wl_seat::WlSeat,
}

impl BndManagerClient {
    fn connect(socket_path: &Path) -> Result<Self, String> {
        let stream = std::os::unix::net::UnixStream::connect(socket_path)
            .map_err(|e| format!("connect manager: {e}"))?;
        let conn = Connection::from_socket(stream).map_err(|e| format!("from_socket: {e:?}"))?;
        let (globals, event_queue) =
            registry_queue_init::<BndManagerState>(&conn).map_err(|e| format!("globals: {e:?}"))?;
        let qh = event_queue.handle();
        let output: wl_output::WlOutput = globals
            .bind(&qh, 4..=4, ())
            .map_err(|e| format!("bind wl_output: {e:?}"))?;
        let seat: wl_seat::WlSeat = globals
            .bind(&qh, 5..=5, ())
            .map_err(|e| format!("bind wl_seat: {e:?}"))?;
        let manager: ZwlrForeignToplevelManagerV1 = globals
            .bind(&qh, 3..=3, ())
            .map_err(|e| format!("bind foreign toplevel manager: {e:?}"))?;
        conn.flush().map_err(|e| format!("flush: {e:?}"))?;
        let mut client = Self {
            conn,
            event_queue,
            state: BndManagerState::default(),
            globals,
            _managers: vec![manager],
            output,
            seat,
        };
        client.roundtrip()?;
        Ok(client)
    }

    fn advertised_version(&self, interface: &str) -> Option<u32> {
        self.globals.contents().with_list(|list| {
            list.iter()
                .find(|global| global.interface == interface)
                .map(|global| global.version)
        })
    }

    fn roundtrip(&mut self) -> Result<(), String> {
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))?;
        self.event_queue
            .roundtrip(&mut self.state)
            .map_err(|e| format!("roundtrip: {e:?}"))?;
        Ok(())
    }

    fn flush(&self) -> Result<(), String> {
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    fn drain_now(&mut self) -> Result<(), String> {
        for _ in 0..8 {
            self.event_queue
                .dispatch_pending(&mut self.state)
                .map_err(|e| format!("dispatch: {e:?}"))?;
            let Some(guard) = self.event_queue.prepare_read() else {
                continue;
            };
            let fd = guard.connection_fd();
            let mut pfds = [PollFd::from_borrowed_fd(fd, PollFlags::IN)];
            let ts = Timespec {
                tv_sec: 0,
                tv_nsec: 0,
            };
            let ready = matches!(poll(&mut pfds, Some(&ts)), Ok(n) if n > 0);
            if ready {
                match guard.read() {
                    Ok(_) => {}
                    Err(WaylandError::Io(e)) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                    Err(e) => return Err(format!("read: {e:?}")),
                }
            } else {
                drop(guard);
                break;
            }
        }
        self.event_queue
            .dispatch_pending(&mut self.state)
            .map_err(|e| format!("dispatch: {e:?}"))?;
        Ok(())
    }

    fn wait_until<F>(&mut self, timeout: Duration, mut pred: F, what: &str) -> Result<(), String>
    where
        F: FnMut(&BndManagerState) -> bool,
    {
        let deadline = Instant::now() + timeout;
        loop {
            self.event_queue
                .dispatch_pending(&mut self.state)
                .map_err(|e| format!("dispatch: {e:?}"))?;
            if pred(&self.state) {
                return Ok(());
            }
            if Instant::now() >= deadline {
                return Err(format!("timeout waiting for {what}"));
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            let ms = remaining.as_millis().clamp(1, 10) as i64;
            let ts = Timespec {
                tv_sec: 0,
                tv_nsec: ms * 1_000_000,
            };
            let Some(guard) = self.event_queue.prepare_read() else {
                continue;
            };
            let fd = guard.connection_fd();
            let mut pfds = [PollFd::from_borrowed_fd(fd, PollFlags::IN)];
            let ready = matches!(poll(&mut pfds, Some(&ts)), Ok(n) if n > 0);
            if ready {
                match guard.read() {
                    Ok(_) => {}
                    Err(WaylandError::Io(e)) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                    Err(e) => return Err(format!("read: {e:?}")),
                }
            } else {
                drop(guard);
            }
        }
    }

    fn proxy(&self, handle_id: u32) -> ZwlrForeignToplevelHandleV1 {
        self.state.handle(handle_id).proxy.clone()
    }

    fn activate(&self, handle_id: u32) -> Result<(), String> {
        self.proxy(handle_id).activate(&self.seat);
        self.flush()
    }

    fn close_window(&self, handle_id: u32) -> Result<(), String> {
        self.proxy(handle_id).close();
        self.flush()
    }

    fn set_fullscreen(&self, handle_id: u32) -> Result<(), String> {
        self.proxy(handle_id).set_fullscreen(Some(&self.output));
        self.flush()
    }

    fn unset_fullscreen(&self, handle_id: u32) -> Result<(), String> {
        self.proxy(handle_id).unset_fullscreen();
        self.flush()
    }

    fn destroy_handle(&self, handle_id: u32) -> Result<(), String> {
        self.proxy(handle_id).destroy();
        self.flush()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BndMappingOutcome {
    Address { hi: u32, lo: u32 },
    Failed,
}

#[derive(Default)]
struct BndMappingHandleObs {
    outcome: Option<BndMappingOutcome>,
    window_address_events: usize,
    failed_events: usize,
}

struct BndWlrHandleObs {
    proxy: ZwlrForeignToplevelHandleV1,
    app_id: Option<String>,
    closed: usize,
}

#[derive(Default)]
struct BndMappingState {
    wlr_handles: BTreeMap<u32, BndWlrHandleObs>,
    wlr_finished: Vec<u32>,
    mapping_handles: BTreeMap<u32, BndMappingHandleObs>,
}

impl BndMappingState {
    fn wlr_handle_id_for_app(&self, app_id: &str) -> Option<u32> {
        self.wlr_handles.iter().find_map(|(id, obs)| {
            (obs.closed == 0 && obs.app_id.as_deref() == Some(app_id)).then_some(*id)
        })
    }

    fn wlr_proxy(&self, handle_id: u32) -> Result<ZwlrForeignToplevelHandleV1, String> {
        self.wlr_handles
            .get(&handle_id)
            .map(|obs| obs.proxy.clone())
            .ok_or_else(|| format!("missing boundary wlr handle {handle_id}"))
    }

    fn mapping_outcome(&self, handle_id: u32) -> Option<BndMappingOutcome> {
        self.mapping_handles
            .get(&handle_id)
            .and_then(|obs| obs.outcome)
    }

    fn mapping_event_count(&self, handle_id: u32) -> usize {
        self.mapping_handles
            .get(&handle_id)
            .map(|obs| obs.window_address_events + obs.failed_events)
            .unwrap_or(0)
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for BndMappingState {
    fn event(
        _state: &mut Self,
        _proxy: &wl_registry::WlRegistry,
        _event: wl_registry::Event,
        _data: &GlobalListContents,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ZwlrForeignToplevelManagerV1, ()> for BndMappingState {
    fn event(
        state: &mut Self,
        proxy: &ZwlrForeignToplevelManagerV1,
        event: bnd_wlr_manager_proto::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        match event {
            bnd_wlr_manager_proto::Event::Toplevel { toplevel } => {
                let id = toplevel.id().protocol_id();
                state.wlr_handles.insert(
                    id,
                    BndWlrHandleObs {
                        proxy: toplevel,
                        app_id: None,
                        closed: 0,
                    },
                );
            }
            bnd_wlr_manager_proto::Event::Finished => {
                state.wlr_finished.push(proxy.id().protocol_id());
            }
            _ => {}
        }
    }

    event_created_child!(BndMappingState, ZwlrForeignToplevelManagerV1, [
        bnd_wlr_manager_proto::EVT_TOPLEVEL_OPCODE =>
            (ZwlrForeignToplevelHandleV1, ()),
    ]);
}

impl Dispatch<ZwlrForeignToplevelHandleV1, ()> for BndMappingState {
    fn event(
        state: &mut Self,
        proxy: &ZwlrForeignToplevelHandleV1,
        event: bnd_wlr_handle_proto::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        let id = proxy.id().protocol_id();
        let Some(obs) = state.wlr_handles.get_mut(&id) else {
            return;
        };
        match event {
            bnd_wlr_handle_proto::Event::AppId { app_id } => {
                obs.app_id = Some(app_id);
            }
            bnd_wlr_handle_proto::Event::Closed => {
                obs.closed += 1;
            }
            _ => {}
        }
    }
}

impl Dispatch<HyprlandToplevelMappingManagerV1, ()> for BndMappingState {
    fn event(
        _state: &mut Self,
        _proxy: &HyprlandToplevelMappingManagerV1,
        _event: bnd_mapping_manager_proto::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<HyprlandToplevelWindowMappingHandleV1, ()> for BndMappingState {
    fn event(
        state: &mut Self,
        proxy: &HyprlandToplevelWindowMappingHandleV1,
        event: bnd_mapping_handle_proto::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        let id = proxy.id().protocol_id();
        let obs = state.mapping_handles.entry(id).or_default();
        match event {
            bnd_mapping_handle_proto::Event::WindowAddress {
                address_hi,
                address,
            } => {
                obs.window_address_events += 1;
                obs.outcome = Some(BndMappingOutcome::Address {
                    hi: address_hi,
                    lo: address,
                });
            }
            bnd_mapping_handle_proto::Event::Failed => {
                obs.failed_events += 1;
                obs.outcome = Some(BndMappingOutcome::Failed);
            }
        }
    }
}

delegate_noop!(BndMappingState: ignore wl_seat::WlSeat);

struct BndMappingClient {
    conn: Connection,
    event_queue: EventQueue<BndMappingState>,
    state: BndMappingState,
    globals: GlobalList,
    wlr_manager: Option<ZwlrForeignToplevelManagerV1>,
    mapping_managers: Vec<HyprlandToplevelMappingManagerV1>,
}

impl BndMappingClient {
    fn connect(socket_path: &Path) -> Result<Self, String> {
        Self::connect_inner(socket_path, true)
    }

    fn connect_mapping_only(socket_path: &Path) -> Result<Self, String> {
        Self::connect_inner(socket_path, false)
    }

    fn connect_inner(socket_path: &Path, with_wlr: bool) -> Result<Self, String> {
        let stream = std::os::unix::net::UnixStream::connect(socket_path)
            .map_err(|e| format!("connect mapping: {e}"))?;
        let conn = Connection::from_socket(stream).map_err(|e| format!("from_socket: {e:?}"))?;
        let (globals, event_queue) =
            registry_queue_init::<BndMappingState>(&conn).map_err(|e| format!("globals: {e:?}"))?;
        let qh = event_queue.handle();
        let wlr_manager = if with_wlr {
            Some(
                globals
                    .bind(&qh, 3..=3, ())
                    .map_err(|e| format!("bind wlr foreign toplevel manager: {e:?}"))?,
            )
        } else {
            None
        };
        let manager: HyprlandToplevelMappingManagerV1 = globals
            .bind(&qh, 1..=1, ())
            .map_err(|e| format!("bind hyprland mapping manager: {e:?}"))?;
        conn.flush().map_err(|e| format!("flush: {e:?}"))?;
        let mut client = Self {
            conn,
            event_queue,
            state: BndMappingState::default(),
            globals,
            wlr_manager,
            mapping_managers: vec![manager],
        };
        client.roundtrip()?;
        Ok(client)
    }

    fn advertised_version(&self, interface: &str) -> Option<u32> {
        self.globals.contents().with_list(|list| {
            list.iter()
                .find(|global| global.interface == interface)
                .map(|global| global.version)
        })
    }

    fn wlr_handle_id_for_app(&self, app_id: &str) -> Option<u32> {
        self.state.wlr_handle_id_for_app(app_id)
    }

    fn mapping_manager(&self) -> &HyprlandToplevelMappingManagerV1 {
        self.mapping_managers
            .first()
            .expect("boundary mapping client has a mapping manager")
    }

    fn roundtrip(&mut self) -> Result<(), String> {
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))?;
        self.event_queue
            .roundtrip(&mut self.state)
            .map(|_| ())
            .map_err(|e| format!("roundtrip: {e:?}"))
    }

    fn flush(&self) -> Result<(), String> {
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    fn protocol_error(&self) -> Option<(u32, String)> {
        self.conn.protocol_error().map(|e| (e.code, e.message))
    }

    fn drain_now(&mut self) -> Result<(), String> {
        for _ in 0..8 {
            self.event_queue
                .dispatch_pending(&mut self.state)
                .map_err(|e| format!("dispatch: {e:?}"))?;
            let Some(guard) = self.event_queue.prepare_read() else {
                continue;
            };
            let fd = guard.connection_fd();
            let mut pfds = [PollFd::from_borrowed_fd(fd, PollFlags::IN)];
            let ts = Timespec {
                tv_sec: 0,
                tv_nsec: 0,
            };
            let ready = matches!(poll(&mut pfds, Some(&ts)), Ok(n) if n > 0);
            if ready {
                match guard.read() {
                    Ok(_) => {}
                    Err(WaylandError::Io(e)) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                    Err(e) => return Err(format!("read: {e:?}")),
                }
            } else {
                drop(guard);
                break;
            }
        }
        self.event_queue
            .dispatch_pending(&mut self.state)
            .map_err(|e| format!("dispatch: {e:?}"))?;
        Ok(())
    }

    fn pump_for(&mut self, duration: Duration) -> Result<(), String> {
        let deadline = Instant::now() + duration;
        loop {
            self.event_queue
                .dispatch_pending(&mut self.state)
                .map_err(|e| format!("dispatch: {e:?}"))?;
            if self.protocol_error().is_some() {
                return Ok(());
            }
            let now = Instant::now();
            if now >= deadline {
                return Ok(());
            }
            let remaining = deadline.saturating_duration_since(now);
            let ms = remaining.as_millis().clamp(1, 10) as i64;
            let ts = Timespec {
                tv_sec: 0,
                tv_nsec: ms * 1_000_000,
            };
            let Some(guard) = self.event_queue.prepare_read() else {
                continue;
            };
            let fd = guard.connection_fd();
            let mut pfds = [PollFd::from_borrowed_fd(fd, PollFlags::IN)];
            let ready = matches!(poll(&mut pfds, Some(&ts)), Ok(n) if n > 0);
            if ready {
                match guard.read() {
                    Ok(_) => {}
                    Err(WaylandError::Io(e)) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                    Err(e) => return Err(format!("read: {e:?}")),
                }
            } else {
                drop(guard);
            }
        }
    }

    fn wait_until<F>(&mut self, timeout: Duration, mut pred: F, what: &str) -> Result<(), String>
    where
        F: FnMut(&BndMappingState) -> bool,
    {
        let deadline = Instant::now() + timeout;
        loop {
            self.event_queue
                .dispatch_pending(&mut self.state)
                .map_err(|e| format!("dispatch: {e:?}"))?;
            if let Some((code, message)) = self.protocol_error() {
                return Err(format!(
                    "timeout waiting for {what}: protocol error {code} {message}"
                ));
            }
            if pred(&self.state) {
                return Ok(());
            }
            if Instant::now() >= deadline {
                return Err(format!("timeout waiting for {what}"));
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            let ms = remaining.as_millis().clamp(1, 10) as i64;
            let ts = Timespec {
                tv_sec: 0,
                tv_nsec: ms * 1_000_000,
            };
            let Some(guard) = self.event_queue.prepare_read() else {
                continue;
            };
            let fd = guard.connection_fd();
            let mut pfds = [PollFd::from_borrowed_fd(fd, PollFlags::IN)];
            let ready = matches!(poll(&mut pfds, Some(&ts)), Ok(n) if n > 0);
            if ready {
                match guard.read() {
                    Ok(_) => {}
                    Err(WaylandError::Io(e)) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                    Err(e) => return Err(format!("read: {e:?}")),
                }
            } else {
                drop(guard);
            }
        }
    }

    fn map_wlr(
        &mut self,
        wlr_handle_id: u32,
    ) -> Result<HyprlandToplevelWindowMappingHandleV1, String> {
        let proxy = self.state.wlr_proxy(wlr_handle_id)?;
        self.map_proxy(&proxy)
    }

    fn map_foreign_proxy(
        &mut self,
        proxy: &ZwlrForeignToplevelHandleV1,
    ) -> Result<HyprlandToplevelWindowMappingHandleV1, String> {
        self.map_proxy(proxy)
    }

    fn map_proxy(
        &mut self,
        proxy: &ZwlrForeignToplevelHandleV1,
    ) -> Result<HyprlandToplevelWindowMappingHandleV1, String> {
        let manager = self.mapping_manager().clone();
        let qh = self.event_queue.handle();
        let handle = manager.get_window_for_toplevel_wlr(proxy, &qh, ());
        let id = handle.id().protocol_id();
        if id == 0 {
            return Err("mapping handle creation failed (foreign/inert proxy)".to_string());
        }
        self.state
            .mapping_handles
            .insert(id, BndMappingHandleObs::default());
        self.flush()?;
        Ok(handle)
    }

    fn stop_wlr_manager(&self) -> Result<(), String> {
        let manager = self
            .wlr_manager
            .as_ref()
            .ok_or_else(|| "boundary mapping client has no wlr manager".to_string())?;
        manager.stop();
        self.flush()
    }
}

#[derive(Default)]
struct BndShortcutObs {
    pressed: Vec<(u32, u32, u32)>,
    released: Vec<(u32, u32, u32)>,
}

#[derive(Default)]
struct BndShortcutState {
    shortcuts: BTreeMap<u32, BndShortcutObs>,
}

impl BndShortcutState {
    fn pressed_count(&self, id: u32) -> usize {
        self.shortcuts
            .get(&id)
            .map(|obs| obs.pressed.len())
            .unwrap_or(0)
    }

    fn released_count(&self, id: u32) -> usize {
        self.shortcuts
            .get(&id)
            .map(|obs| obs.released.len())
            .unwrap_or(0)
    }

    fn pressed(&self, id: u32) -> Vec<(u32, u32, u32)> {
        self.shortcuts
            .get(&id)
            .map(|obs| obs.pressed.clone())
            .unwrap_or_default()
    }

    fn released(&self, id: u32) -> Vec<(u32, u32, u32)> {
        self.shortcuts
            .get(&id)
            .map(|obs| obs.released.clone())
            .unwrap_or_default()
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for BndShortcutState {
    fn event(
        _state: &mut Self,
        _proxy: &wl_registry::WlRegistry,
        _event: wl_registry::Event,
        _data: &GlobalListContents,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<HyprlandGlobalShortcutsManagerV1, ()> for BndShortcutState {
    fn event(
        _state: &mut Self,
        _proxy: &HyprlandGlobalShortcutsManagerV1,
        _event: bnd_shortcuts_manager_proto::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<HyprlandGlobalShortcutV1, ()> for BndShortcutState {
    fn event(
        state: &mut Self,
        proxy: &HyprlandGlobalShortcutV1,
        event: bnd_shortcut_proto::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        let obs = state.shortcuts.entry(proxy.id().protocol_id()).or_default();
        match event {
            bnd_shortcut_proto::Event::Pressed {
                tv_sec_hi,
                tv_sec_lo,
                tv_nsec,
            } => obs.pressed.push((tv_sec_hi, tv_sec_lo, tv_nsec)),
            bnd_shortcut_proto::Event::Released {
                tv_sec_hi,
                tv_sec_lo,
                tv_nsec,
            } => obs.released.push((tv_sec_hi, tv_sec_lo, tv_nsec)),
        }
    }
}

struct BndShortcutClient {
    conn: Connection,
    event_queue: EventQueue<BndShortcutState>,
    state: BndShortcutState,
    globals: GlobalList,
    managers: Vec<HyprlandGlobalShortcutsManagerV1>,
    shortcuts: BTreeMap<u32, HyprlandGlobalShortcutV1>,
}

impl BndShortcutClient {
    fn connect(socket_path: &Path) -> Result<Self, String> {
        let stream = std::os::unix::net::UnixStream::connect(socket_path)
            .map_err(|e| format!("connect shortcut: {e}"))?;
        let conn = Connection::from_socket(stream).map_err(|e| format!("from_socket: {e:?}"))?;
        let (globals, event_queue) = registry_queue_init::<BndShortcutState>(&conn)
            .map_err(|e| format!("globals: {e:?}"))?;
        let qh = event_queue.handle();
        let manager: HyprlandGlobalShortcutsManagerV1 = globals
            .bind(&qh, 1..=1, ())
            .map_err(|e| format!("bind global shortcuts manager: {e:?}"))?;
        conn.flush().map_err(|e| format!("flush: {e:?}"))?;
        let mut client = Self {
            conn,
            event_queue,
            state: BndShortcutState::default(),
            globals,
            managers: vec![manager],
            shortcuts: BTreeMap::new(),
        };
        client.roundtrip()?;
        Ok(client)
    }

    fn advertised_version(&self, interface: &str) -> Option<u32> {
        self.globals.contents().with_list(|list| {
            list.iter()
                .find(|global| global.interface == interface)
                .map(|global| global.version)
        })
    }

    fn register_shortcut(
        &mut self,
        manager_index: usize,
        id: &str,
        app_id: &str,
        description: &str,
        trigger_description: &str,
    ) -> Result<u32, String> {
        let manager = self
            .managers
            .get(manager_index)
            .cloned()
            .ok_or_else(|| format!("shortcut manager {manager_index} missing"))?;
        let qh = self.event_queue.handle();
        let shortcut = manager.register_shortcut(
            id.to_string(),
            app_id.to_string(),
            description.to_string(),
            trigger_description.to_string(),
            &qh,
            (),
        );
        let object_id = shortcut.id().protocol_id();
        self.shortcuts.insert(object_id, shortcut);
        self.state.shortcuts.entry(object_id).or_default();
        Ok(object_id)
    }

    fn destroy_shortcut(&mut self, id: u32) -> Result<(), String> {
        if let Some(shortcut) = self.shortcuts.remove(&id) {
            shortcut.destroy();
        }
        self.flush()
    }

    fn flush(&self) -> Result<(), String> {
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    fn roundtrip(&mut self) -> Result<(), String> {
        self.flush()?;
        self.event_queue
            .roundtrip(&mut self.state)
            .map(|_| ())
            .map_err(|e| format!("roundtrip: {e:?}"))
    }

    fn protocol_error(&self) -> Option<(u32, String)> {
        self.conn.protocol_error().map(|e| (e.code, e.message))
    }

    fn drain_now(&mut self) -> Result<(), String> {
        for _ in 0..8 {
            self.event_queue
                .dispatch_pending(&mut self.state)
                .map_err(|e| format!("dispatch: {e:?}"))?;
            let Some(guard) = self.event_queue.prepare_read() else {
                continue;
            };
            let fd = guard.connection_fd();
            let mut pfds = [PollFd::from_borrowed_fd(fd, PollFlags::IN)];
            let ts = Timespec {
                tv_sec: 0,
                tv_nsec: 0,
            };
            let ready = matches!(poll(&mut pfds, Some(&ts)), Ok(n) if n > 0);
            if ready {
                match guard.read() {
                    Ok(_) => {}
                    Err(WaylandError::Io(e)) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                    Err(e) => return Err(format!("read: {e:?}")),
                }
            } else {
                drop(guard);
                break;
            }
        }
        self.event_queue
            .dispatch_pending(&mut self.state)
            .map_err(|e| format!("dispatch: {e:?}"))?;
        Ok(())
    }

    fn pump_for(&mut self, duration: Duration) -> Result<(), String> {
        let deadline = Instant::now() + duration;
        loop {
            self.event_queue
                .dispatch_pending(&mut self.state)
                .map_err(|e| format!("dispatch: {e:?}"))?;
            if self.protocol_error().is_some() {
                return Ok(());
            }
            let now = Instant::now();
            if now >= deadline {
                return Ok(());
            }
            let remaining = deadline.saturating_duration_since(now);
            let ms = remaining.as_millis().clamp(1, 5) as i64;
            let ts = Timespec {
                tv_sec: 0,
                tv_nsec: ms * 1_000_000,
            };
            let Some(guard) = self.event_queue.prepare_read() else {
                continue;
            };
            let fd = guard.connection_fd();
            let mut pfds = [PollFd::from_borrowed_fd(fd, PollFlags::IN)];
            let ready = matches!(poll(&mut pfds, Some(&ts)), Ok(n) if n > 0);
            if ready {
                match guard.read() {
                    Ok(_) => {}
                    Err(WaylandError::Io(e)) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                    Err(e) => return Err(format!("read: {e:?}")),
                }
            } else {
                drop(guard);
            }
        }
    }

    fn wait_until<F>(&mut self, timeout: Duration, mut pred: F, what: &str) -> Result<(), String>
    where
        F: FnMut(&BndShortcutState) -> bool,
    {
        let deadline = Instant::now() + timeout;
        loop {
            self.event_queue
                .dispatch_pending(&mut self.state)
                .map_err(|e| format!("dispatch: {e:?}"))?;
            if let Some((code, message)) = self.protocol_error() {
                return Err(format!(
                    "timeout waiting for {what}: protocol error {code} {message}"
                ));
            }
            if pred(&self.state) {
                return Ok(());
            }
            if Instant::now() >= deadline {
                return Err(format!("timeout waiting for {what}"));
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            let ms = remaining.as_millis().clamp(1, 5) as i64;
            let ts = Timespec {
                tv_sec: 0,
                tv_nsec: ms * 1_000_000,
            };
            let Some(guard) = self.event_queue.prepare_read() else {
                continue;
            };
            let fd = guard.connection_fd();
            let mut pfds = [PollFd::from_borrowed_fd(fd, PollFlags::IN)];
            let ready = matches!(poll(&mut pfds, Some(&ts)), Ok(n) if n > 0);
            if ready {
                match guard.read() {
                    Ok(_) => {}
                    Err(WaylandError::Io(e)) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                    Err(e) => return Err(format!("read: {e:?}")),
                }
            } else {
                drop(guard);
            }
        }
    }

    fn wait_protocol_error(&mut self, timeout: Duration) -> Option<(u32, String)> {
        let _ = self.conn.flush();
        let deadline = Instant::now() + timeout;
        loop {
            let _ = self.pump_for(Duration::from_millis(5));
            if let Some(err) = self.protocol_error() {
                return Some(err);
            }
            if Instant::now() >= deadline {
                return None;
            }
        }
    }

    fn wait_events(
        &mut self,
        shortcut_id: u32,
        pressed: usize,
        released: usize,
        what: &str,
    ) -> Result<(), String> {
        self.wait_until(
            T,
            |state| {
                state.pressed_count(shortcut_id) == pressed
                    && state.released_count(shortcut_id) == released
            },
            what,
        )
    }
}

struct BndAdapterClient {
    stream: UnixStream,
    reader: BufReader<UnixStream>,
}

impl BndAdapterClient {
    fn connect(sess: &SessionProc) -> Self {
        let stream = UnixStream::connect(sess.runtime_dir.join("adapter.sock"))
            .expect("connect boundary adapter socket");
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .expect("adapter read timeout");
        stream
            .set_write_timeout(Some(Duration::from_secs(3)))
            .expect("adapter write timeout");
        let clone = stream.try_clone().expect("clone adapter socket");
        Self {
            stream,
            reader: BufReader::new(clone),
        }
    }

    fn send(&mut self, text: &str) {
        self.stream
            .write_all(text.as_bytes())
            .expect("write boundary adapter socket");
    }

    fn recv(&mut self) -> String {
        let mut line = String::new();
        self.reader
            .read_line(&mut line)
            .expect("read boundary adapter line");
        line
    }

    fn hello(&mut self) {
        self.send("hello 4\n");
        assert_eq!(self.recv(), "ok hello\n");
    }

    fn install(&mut self, token: u64, records: &[&str]) -> String {
        let mut text = format!("install {token} {}\n", records.len());
        for record in records {
            text.push_str(record);
            text.push('\n');
        }
        text.push_str(&format!("end {token}\n"));
        self.send(&text);
        self.recv()
    }

    fn disconnect(self) {
        let _ = self.stream.shutdown(Shutdown::Both);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BndIdleEvent {
    Idled,
    Resumed,
}

#[derive(Default)]
struct BndIdleObs {
    idled: usize,
    resumed: usize,
    events: Vec<BndIdleEvent>,
}

#[derive(Default)]
struct BndIdleState {
    notifications: BTreeMap<u32, BndIdleObs>,
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for BndIdleState {
    fn event(
        _state: &mut Self,
        _proxy: &wl_registry::WlRegistry,
        _event: wl_registry::Event,
        _data: &GlobalListContents,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ExtIdleNotifierV1, ()> for BndIdleState {
    fn event(
        _state: &mut Self,
        _proxy: &ExtIdleNotifierV1,
        _event: bnd_idle_notifier_proto::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ExtIdleNotificationV1, ()> for BndIdleState {
    fn event(
        state: &mut Self,
        proxy: &ExtIdleNotificationV1,
        event: bnd_idle_notification_proto::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        let id = proxy.id().protocol_id();
        let obs = state.notifications.entry(id).or_default();
        match event {
            bnd_idle_notification_proto::Event::Idled => {
                obs.idled += 1;
                obs.events.push(BndIdleEvent::Idled);
            }
            bnd_idle_notification_proto::Event::Resumed => {
                obs.resumed += 1;
                obs.events.push(BndIdleEvent::Resumed);
            }
            _ => {}
        }
    }
}

delegate_noop!(BndIdleState: ignore wl_seat::WlSeat);

struct BndIdleClient {
    conn: Connection,
    event_queue: EventQueue<BndIdleState>,
    state: BndIdleState,
    globals: GlobalList,
    seat: wl_seat::WlSeat,
    notifier: ExtIdleNotifierV1,
    notifications: BTreeMap<usize, (u32, ExtIdleNotificationV1)>,
}

impl BndIdleClient {
    fn connect(socket_path: &Path) -> Result<Self, String> {
        let stream = std::os::unix::net::UnixStream::connect(socket_path)
            .map_err(|e| format!("connect idle: {e}"))?;
        let conn = Connection::from_socket(stream).map_err(|e| format!("from_socket: {e:?}"))?;
        let (globals, event_queue) =
            registry_queue_init::<BndIdleState>(&conn).map_err(|e| format!("globals: {e:?}"))?;
        let qh = event_queue.handle();
        let seat: wl_seat::WlSeat = globals
            .bind(&qh, 5..=5, ())
            .map_err(|e| format!("bind wl_seat: {e:?}"))?;
        let notifier: ExtIdleNotifierV1 = globals
            .bind(&qh, 2..=2, ())
            .map_err(|e| format!("bind ext_idle_notifier_v1: {e:?}"))?;
        conn.flush().map_err(|e| format!("flush: {e:?}"))?;
        let mut client = Self {
            conn,
            event_queue,
            state: BndIdleState::default(),
            globals,
            seat,
            notifier,
            notifications: BTreeMap::new(),
        };
        client.roundtrip()?;
        Ok(client)
    }

    fn advertised_version(&self, interface: &str) -> Option<u32> {
        self.globals.contents().with_list(|list| {
            list.iter()
                .find(|global| global.interface == interface)
                .map(|global| global.version)
        })
    }

    fn roundtrip(&mut self) -> Result<(), String> {
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))?;
        self.event_queue
            .roundtrip(&mut self.state)
            .map_err(|e| format!("roundtrip: {e:?}"))?;
        Ok(())
    }

    fn create_notification(
        &mut self,
        label: usize,
        timeout: u32,
        input_variant: bool,
    ) -> Result<(), String> {
        let qh = self.event_queue.handle();
        let notification = if input_variant {
            self.notifier
                .get_input_idle_notification(timeout, &self.seat, &qh, ())
        } else {
            self.notifier
                .get_idle_notification(timeout, &self.seat, &qh, ())
        };
        let id = notification.id().protocol_id();
        self.state.notifications.insert(id, BndIdleObs::default());
        self.notifications.insert(label, (id, notification));
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    fn destroy_notification(&mut self, label: usize) -> Result<(), String> {
        let (id, notification) = self
            .notifications
            .remove(&label)
            .ok_or_else(|| format!("notification {label} missing"))?;
        self.state.notifications.remove(&id);
        notification.destroy();
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    fn notification_id(&self, label: usize) -> Result<u32, String> {
        self.notifications
            .get(&label)
            .map(|(id, _)| *id)
            .ok_or_else(|| format!("notification {label} missing"))
    }

    fn idled_count(&self, label: usize) -> usize {
        self.notification_id(label)
            .ok()
            .and_then(|id| self.state.notifications.get(&id))
            .map_or(0, |obs| obs.idled)
    }

    fn resumed_count(&self, label: usize) -> usize {
        self.notification_id(label)
            .ok()
            .and_then(|id| self.state.notifications.get(&id))
            .map_or(0, |obs| obs.resumed)
    }

    fn events(&self, label: usize) -> Vec<BndIdleEvent> {
        self.notification_id(label)
            .ok()
            .and_then(|id| self.state.notifications.get(&id))
            .map_or_else(Vec::new, |obs| obs.events.clone())
    }

    fn wait_idled(&mut self, label: usize, count: usize, timeout: Duration) -> Result<(), String> {
        let id = self.notification_id(label)?;
        self.wait_until(
            timeout,
            |state| {
                state
                    .notifications
                    .get(&id)
                    .is_some_and(|obs| obs.idled >= count)
            },
            &format!("boundary idle notification {label} idled count {count}"),
        )
    }

    fn wait_resumed(
        &mut self,
        label: usize,
        count: usize,
        timeout: Duration,
    ) -> Result<(), String> {
        let id = self.notification_id(label)?;
        self.wait_until(
            timeout,
            |state| {
                state
                    .notifications
                    .get(&id)
                    .is_some_and(|obs| obs.resumed >= count)
            },
            &format!("boundary idle notification {label} resumed count {count}"),
        )
    }

    fn drain_now(&mut self) -> Result<(), String> {
        self.event_queue
            .dispatch_pending(&mut self.state)
            .map_err(|e| format!("dispatch: {e:?}"))?;
        if let Some(guard) = self.event_queue.prepare_read() {
            let fd = guard.connection_fd();
            let mut pfds = [PollFd::from_borrowed_fd(fd, PollFlags::IN)];
            let ts = Timespec {
                tv_sec: 0,
                tv_nsec: 0,
            };
            let ready = matches!(poll(&mut pfds, Some(&ts)), Ok(n) if n > 0);
            if ready {
                match guard.read() {
                    Ok(_) => {}
                    Err(WaylandError::Io(e)) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                    Err(e) => return Err(format!("read: {e:?}")),
                }
            } else {
                drop(guard);
            }
        }
        self.event_queue
            .dispatch_pending(&mut self.state)
            .map_err(|e| format!("dispatch: {e:?}"))?;
        Ok(())
    }

    fn wait_until<F>(&mut self, timeout: Duration, mut pred: F, what: &str) -> Result<(), String>
    where
        F: FnMut(&BndIdleState) -> bool,
    {
        let deadline = Instant::now() + timeout;
        loop {
            self.event_queue
                .dispatch_pending(&mut self.state)
                .map_err(|e| format!("dispatch: {e:?}"))?;
            if pred(&self.state) {
                return Ok(());
            }
            if Instant::now() >= deadline {
                return Err(format!("timeout waiting for {what}"));
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            let ms = remaining.as_millis().clamp(1, 10) as i64;
            let ts = Timespec {
                tv_sec: 0,
                tv_nsec: ms * 1_000_000,
            };
            let Some(guard) = self.event_queue.prepare_read() else {
                continue;
            };
            let fd = guard.connection_fd();
            let mut pfds = [PollFd::from_borrowed_fd(fd, PollFlags::IN)];
            let ready = matches!(poll(&mut pfds, Some(&ts)), Ok(n) if n > 0);
            if ready {
                match guard.read() {
                    Ok(_) => {}
                    Err(WaylandError::Io(e)) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                    Err(e) => return Err(format!("read: {e:?}")),
                }
            } else {
                drop(guard);
            }
        }
    }
}

fn bnd_ctl_ok(sess: &SessionProc, command: &str) -> String {
    let response = sess.ctl(command);
    assert!(
        response.starts_with("ok"),
        "boundary ctl {command:?} failed: {response}"
    );
    response
}

fn bnd_synth_modifiers(sess: &SessionProc, depressed: u32) {
    let response = sess.ctl(&format!("synthetic-modifiers {depressed} 0 0 0"));
    assert!(
        response.starts_with("ok"),
        "boundary modifiers failed: {response}"
    );
}

fn bnd_chord(sess: &SessionProc, depressed: u32, keycode: u32) -> (String, String) {
    bnd_synth_modifiers(sess, depressed);
    let press = sess.ctl(&format!("synthetic-key {keycode} pressed"));
    let release = sess.ctl(&format!("synthetic-key {keycode} released"));
    bnd_synth_modifiers(sess, 0);
    (press, release)
}

fn bnd_timestamp_seconds(timestamp: (u32, u32, u32)) -> u64 {
    (u64::from(timestamp.0) << 32) | u64::from(timestamp.1)
}

fn bnd_check_timestamp(timestamp: (u32, u32, u32), what: &str) {
    let (_, _, nsec) = timestamp;
    let seconds = bnd_timestamp_seconds(timestamp);
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    assert!(nsec < 1_000_000_000, "{what}: invalid nsec {nsec}");
    assert!(seconds > 0, "{what}: zero seconds");
    assert!(
        seconds <= now + 5 && now <= seconds + 300,
        "{what}: timestamp seconds {seconds} not near now {now}"
    );
}

#[allow(clippy::too_many_arguments)]
fn bnd_map_layer(
    client: &mut SurfaceClient,
    label: usize,
    layer: FixtureLayer,
    anchor: Option<u32>,
    width: u32,
    height: u32,
    color: [u8; 4],
    region: Option<&[FixtureRegionRect]>,
) {
    client
        .create_layer_surface(label, layer, "pikes.prim.boundary")
        .expect("create boundary layer");
    if let Some(anchor) = anchor {
        client
            .layer_set_anchor(label, anchor)
            .expect("boundary layer anchor");
    }
    client
        .layer_set_size(label, width, height)
        .expect("boundary layer size");
    client
        .layer_set_exclusive_zone(label, 0)
        .expect("boundary layer exclusive zone");
    client
        .layer_set_keyboard_interactivity(label, 0)
        .expect("boundary layer keyboard");
    if let Some(rects) = region {
        client
            .set_input_region(label, rects)
            .expect("boundary layer region");
    }
    let before = client.layer_configures(label).len();
    client
        .commit_empty(label)
        .expect("boundary layer initial commit");
    client
        .wait_layer_configure(label, before + 1, T)
        .expect("boundary layer configure");
    let serial = *client
        .layer_configures(label)
        .last()
        .map(|configure| &configure.0)
        .expect("boundary layer configure serial");
    client
        .ack_layer_configure(label, serial)
        .expect("boundary layer ack");
    client
        .commit_solid(label, color, width, height)
        .expect("boundary layer map");
    client.roundtrip().expect("boundary layer roundtrip");
}

fn bnd_layer_key_by_geometry(
    sess: &SessionProc,
    layer: u32,
    x: i32,
    y: i32,
    width: u32,
    height: u32,
) -> String {
    let status = sess.status();
    let entries = parse_layer_layout(&status).expect("parse boundary layer_layout");
    entries
        .iter()
        .find(|entry| {
            entry.mapped
                && entry.layer == layer
                && entry.x == x
                && entry.y == y
                && entry.width == width
                && entry.height == height
        })
        .map(|entry| entry.key())
        .unwrap_or_else(|| {
            panic!(
                "missing boundary layer key layer={layer} rect=({x},{y},{width},{height}) in {:?}",
                entries
            )
        })
}

fn bnd_move_expect(sess: &SessionProc, x: i32, y: i32, expected: &str, what: &str) {
    bnd_ctl_ok(sess, &format!("synthetic-pointer-move {x} {y}"));
    fast_wait_status(sess, what, |status| {
        status_field(status, "pointer_focus") == expected
    });
}

fn bnd_window_key_for_point(ws: &JsonValue, x: i32, y: i32) -> String {
    for window in array_field(ws, "windows") {
        let (wx, wy, ww, wh) = entry_rect(window);
        if x >= wx && y >= wy && x < wx + ww as i32 && y < wy + wh as i32 {
            return str_field(window, "key").to_string();
        }
    }
    panic!("no boundary window contains point ({x},{y}): {ws:?}");
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct BndHandleSnap {
    done: u32,
    closed: u32,
    title: String,
    app_id: String,
    states: Vec<u32>,
    outputs: Vec<u32>,
    events_len: usize,
    parent_seen: bool,
}

fn bnd_foreign_snapshot(ft: &BndManagerClient) -> (Vec<u32>, BTreeMap<u32, BndHandleSnap>) {
    let handles = ft
        .state
        .handles
        .iter()
        .map(|(id, obs)| {
            (
                *id,
                BndHandleSnap {
                    done: obs.done_count,
                    closed: obs.closed_count,
                    title: obs.title.clone().unwrap_or_default(),
                    app_id: obs.app_id.clone().unwrap_or_default(),
                    states: obs.states.clone(),
                    outputs: obs.outputs.clone(),
                    events_len: obs.events.len(),
                    parent_seen: obs.parent_seen,
                },
            )
        })
        .collect();
    (ft.state.order.clone(), handles)
}

fn bnd_foreign_set_title(
    ft: &mut BndManagerClient,
    win: &mut WmFixtureClient,
    handle_id: u32,
    title: &str,
    counts: &mut PrimitiveCounts,
) {
    let before_done = ft.state.handle(handle_id).done_count;
    let before_events = ft.state.handle(handle_id).events.len();
    win.set_title(title);
    ft.wait_until(
        T,
        |state| {
            let obs = state.handle(handle_id);
            obs.title.as_deref() == Some(title)
                && obs.done_count > before_done
                && obs.events.last() == Some(&BndObsEvent::Done)
        },
        "boundary title event",
    )
    .expect("boundary title update");
    let obs = ft.state.handle(handle_id);
    let suffix = &obs.events[before_events..];
    assert!(
        suffix.contains(&BndObsEvent::Title(title.to_string())),
        "missing boundary title event: {suffix:?}"
    );
    assert_eq!(suffix.last(), Some(&BndObsEvent::Done));
    counts.boundary_foreign_titles += 1;
}

fn bnd_foreign_set_app_id(
    ft: &mut BndManagerClient,
    win: &mut WmFixtureClient,
    handle_id: u32,
    app_id: &str,
    counts: &mut PrimitiveCounts,
) {
    let before_done = ft.state.handle(handle_id).done_count;
    let before_events = ft.state.handle(handle_id).events.len();
    win.set_app_id(app_id);
    ft.wait_until(
        T,
        |state| {
            let obs = state.handle(handle_id);
            obs.app_id.as_deref() == Some(app_id)
                && obs.done_count > before_done
                && obs.events.last() == Some(&BndObsEvent::Done)
        },
        "boundary app_id event",
    )
    .expect("boundary app_id update");
    let obs = ft.state.handle(handle_id);
    let suffix = &obs.events[before_events..];
    assert!(
        suffix.contains(&BndObsEvent::AppId(app_id.to_string())),
        "missing boundary app_id event: {suffix:?}"
    );
    assert_eq!(suffix.last(), Some(&BndObsEvent::Done));
    counts.boundary_foreign_appids += 1;
}

fn bnd_foreign_wait_activated(
    ft: &mut BndManagerClient,
    active: u32,
    inactive: u32,
    counts: &mut PrimitiveCounts,
    what: &str,
) {
    let active_done = ft.state.handle(active).done_count;
    ft.wait_until(
        T,
        |state| {
            let a = state.handle(active);
            let b = state.handle(inactive);
            a.states.contains(&BND_FOREIGN_STATE_ACTIVATED)
                && !b.states.contains(&BND_FOREIGN_STATE_ACTIVATED)
                && a.done_count > active_done
        },
        what,
    )
    .unwrap_or_else(|error| panic!("{what}: {error}"));
    counts.boundary_foreign_states += 1;
}

fn bnd_trigger_menu_pair(
    sess: &SessionProc,
    scut: &mut BndShortcutClient,
    menu: u32,
    counts: &mut PrimitiveCounts,
    what: &str,
) {
    let pressed_before = scut.state.pressed_count(menu);
    let released_before = scut.state.released_count(menu);
    let (press, release) = bnd_chord(sess, BND_MOD_SUPER, BND_KEY_SPACE);
    assert!(
        press.contains("consumed"),
        "{what}: press not consumed: {press}"
    );
    assert!(
        release.contains("consumed"),
        "{what}: release not consumed: {release}"
    );
    scut.wait_events(menu, pressed_before + 1, released_before + 1, what)
        .unwrap_or_else(|error| panic!("{what}: {error}"));
    let pressed = scut.state.pressed(menu);
    let released = scut.state.released(menu);
    let last_pressed = *pressed.last().expect("menu pressed timestamp");
    let last_released = *released.last().expect("menu released timestamp");
    bnd_check_timestamp(last_pressed, "boundary menu pressed");
    bnd_check_timestamp(last_released, "boundary menu released");
    assert!(
        (bnd_timestamp_seconds(last_released), last_released.2)
            >= (bnd_timestamp_seconds(last_pressed), last_pressed.2),
        "{what}: released timestamp precedes pressed"
    );
    counts.boundary_shortcut_pressed += 1;
    counts.boundary_shortcut_released += 1;
    counts.boundary_shortcut_timestamp_ok += 1;
}

fn bnd_wait_connections_back(
    sess: &SessionProc,
    expected_accepted: u64,
    base_ids_sorted: &[u64],
    what: &str,
) {
    fast_wait_status(sess, what, |status| {
        status_u64(status, "accepted_connections") == expected_accepted
            && status_u64(status, "active_connections") == base_ids_sorted.len() as u64
            && sorted_ids(status) == base_ids_sorted
    });
}

fn bnd_map_expect_address(
    mapc: &mut BndMappingClient,
    app_id: &str,
    window_id: u64,
    what: &str,
    counts: &mut PrimitiveCounts,
) {
    let wlr_id = mapc
        .wlr_handle_id_for_app(app_id)
        .unwrap_or_else(|| panic!("{what}: missing wlr handle for {app_id}"));
    let handle = mapc
        .map_wlr(wlr_id)
        .unwrap_or_else(|error| panic!("{what}: map request failed: {error}"));
    let id = handle.id().protocol_id();
    mapc.wait_until(T, |state| state.mapping_outcome(id).is_some(), what)
        .unwrap_or_else(|error| panic!("{what}: {error}"));
    let expected = BndMappingOutcome::Address {
        hi: (window_id >> 32) as u32,
        lo: window_id as u32,
    };
    assert_eq!(
        mapc.state.mapping_outcome(id),
        Some(expected),
        "{what}: expected exact hi/lo for window id {window_id}"
    );
    assert_eq!(
        mapc.state.mapping_event_count(id),
        1,
        "{what}: mapping handle must emit exactly once"
    );
    mapc.drain_now().expect("boundary mapping one-shot drain");
    assert_eq!(
        mapc.state.mapping_event_count(id),
        1,
        "{what}: mapping handle is one-shot"
    );
    let BndMappingOutcome::Address { hi, lo } = expected else {
        unreachable!("expected address outcome");
    };
    let reconstructed = (u64::from(hi) << 32) | u64::from(lo);
    assert_eq!(
        format!("0x{reconstructed:x}"),
        format!("0x{window_id:x}"),
        "{what}: synthetic 0x<window_id> address space"
    );
    handle.destroy();
    mapc.roundtrip()
        .expect("boundary mapping handle destroy roundtrip");
    counts.boundary_mapping_ok += 1;
    counts.boundary_mapping_oneshot += 1;
    counts.boundary_mapping_cleanup += 1;
}

fn run_boundary_shell_protocols(
    range: Range<u64>,
    deadline: &Deadline,
    court: &mut PrimitiveCourtStats,
) {
    if range.is_empty() || deadline.expired() {
        return;
    }
    let len = range_len(&range);
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    wait_running_epoch(&sess, 1, "boundary initial running");
    wait_quiet(&sess, "boundary initial quiet");
    court.sessions += 1;

    let mut counts = PrimitiveCounts::default();
    let mut win_a = WmFixtureClient::connect(&sess.socket_path, false).expect("boundary window a");
    win_a.set_title(BND_TITLE_A);
    win_a.set_app_id(APP_BND_A);
    win_a
        .commit_solid(BND_COL_A, 160, 120, T)
        .expect("map boundary window a");
    wait_quiet(&sess, "boundary window a mapped");
    let mut win_b = WmFixtureClient::connect(&sess.socket_path, false).expect("boundary window b");
    win_b.set_title(BND_TITLE_B);
    win_b.set_app_id(APP_BND_B);
    win_b
        .commit_solid(BND_COL_B, 160, 120, T)
        .expect("map boundary window b");
    wait_quiet(&sess, "boundary window b mapped");
    let ws0 = inspect_workspace(&sess);
    assert!(window_visible(&ws0, APP_BND_A) && window_visible(&ws0, APP_BND_B));
    let a_id = window_id_from_ws(&ws0, APP_BND_A);
    let b_id = window_id_from_ws(&ws0, APP_BND_B);
    assert!(a_id > 0 && b_id > 0 && a_id != b_id);

    let mut ft = BndManagerClient::connect(&sess.socket_path).expect("boundary foreign manager");
    assert_eq!(
        ft.advertised_version("zwlr_foreign_toplevel_manager_v1"),
        Some(3)
    );
    ft.wait_until(
        T,
        |state| {
            state.handle_id_for_app(APP_BND_A).is_some()
                && state.handle_id_for_app(APP_BND_B).is_some()
        },
        "boundary initial foreign handles",
    )
    .expect("boundary sees both windows");
    let a_h = ft.state.handle_id_for_app(APP_BND_A).unwrap();
    let b_h = ft.state.handle_id_for_app(APP_BND_B).unwrap();
    ft.wait_until(
        T,
        |state| state.handle(a_h).done_count >= 1 && state.handle(b_h).done_count >= 1,
        "boundary initial handle done",
    )
    .expect("boundary initial done");
    let output_id = ft.output.id().protocol_id();
    for (handle_id, title, app_id, active) in [
        (a_h, BND_TITLE_A, APP_BND_A, false),
        (b_h, BND_TITLE_B, APP_BND_B, true),
    ] {
        let obs = ft.state.handle(handle_id);
        assert_eq!(obs.title.as_deref(), Some(title));
        assert_eq!(obs.app_id.as_deref(), Some(app_id));
        assert_eq!(obs.states.contains(&BND_FOREIGN_STATE_ACTIVATED), active);
        assert!(!obs.states.contains(&BND_FOREIGN_STATE_FULLSCREEN));
        assert_eq!(obs.outputs, vec![output_id]);
        assert!(!obs.parent_seen);
        assert_eq!(
            obs.events.len(),
            5,
            "initial boundary events={:?}",
            obs.events
        );
        assert_eq!(obs.events[0], BndObsEvent::Title(title.to_string()));
        assert_eq!(obs.events[1], BndObsEvent::AppId(app_id.to_string()));
        assert!(matches!(
            &obs.events[2],
            BndObsEvent::State(states)
                if states.contains(&BND_FOREIGN_STATE_ACTIVATED) == active
        ));
        assert_eq!(obs.events[3], BndObsEvent::OutputEnter(output_id));
        assert_eq!(obs.events[4], BndObsEvent::Done);
        counts.boundary_foreign_initial_events += 1;
    }

    let mut mapc = BndMappingClient::connect(&sess.socket_path).expect("boundary mapping client");
    assert_eq!(
        mapc.advertised_version("hyprland_toplevel_mapping_manager_v1"),
        Some(1)
    );
    assert_eq!(
        mapc.advertised_version("zwlr_foreign_toplevel_manager_v1"),
        Some(3)
    );
    mapc.wait_until(
        T,
        |state| {
            state.wlr_handle_id_for_app(APP_BND_A).is_some()
                && state.wlr_handle_id_for_app(APP_BND_B).is_some()
        },
        "boundary mapping wlr handles",
    )
    .expect("boundary mapping sees both windows");

    let mut sc = SurfaceClient::connect(&sess.socket_path, true).expect("boundary surface client");
    assert_eq!(
        sc.advertised_global_version("hyprland_focus_grab_manager_v1"),
        Some(1)
    );
    bnd_map_layer(
        &mut sc,
        10,
        FixtureLayer::Top,
        Some(BND_ANCHOR_TOP_LEFT),
        200,
        150,
        BND_LAYER_TOP_COL,
        None,
    );
    wait_quiet(&sess, "boundary top layer mapped");
    bnd_map_layer(
        &mut sc,
        11,
        FixtureLayer::Overlay,
        Some(BND_ANCHOR_TOP_LEFT),
        200,
        150,
        BND_LAYER_OVER_COL,
        Some(&[]),
    );
    wait_quiet(&sess, "boundary overlay layer mapped");
    bnd_map_layer(
        &mut sc,
        12,
        FixtureLayer::Overlay,
        Some(BND_ANCHOR_BOTTOM_RIGHT),
        80,
        60,
        BND_LAYER_GRAB_COL,
        None,
    );
    wait_quiet(&sess, "boundary grab layer mapped");
    let top_key = bnd_layer_key_by_geometry(&sess, 2, 0, 0, 200, 150);
    let over_key = bnd_layer_key_by_geometry(&sess, 3, 0, 0, 200, 150);
    let grab_key = bnd_layer_key_by_geometry(&sess, 3, 240, 180, 80, 60);
    assert!(top_key != over_key && top_key != grab_key && over_key != grab_key);
    let grab_surface = sc.surface_id(12).expect("boundary grab surface id");
    let focus_manager = sc
        .bind_focus_grab_manager()
        .expect("bind boundary focus grab manager");
    assert_eq!(focus_manager, 0);

    let mut adapter = BndAdapterClient::connect(&sess);
    adapter.hello();
    let installed = adapter.install(
        1,
        &[
            "rec 64 57 global omarchy:menu.root",
            "rec 64 51 global omarchy:absent",
        ],
    );
    assert_eq!(
        installed, "ok install token=1 gen=1 records=2 native=0 aliases=0 defaults=0\n",
        "boundary adapter install: {installed}"
    );
    counts.boundary_shortcut_adapter_install += 1;
    let adapter_status = sess.status();
    assert_eq!(status_field(&adapter_status, "bindings_installed"), "1");
    assert_eq!(status_field(&adapter_status, "bindings_mode"), "configured");
    assert_eq!(status_u64(&adapter_status, "bindings_records"), 2);
    assert_eq!(status_u64(&adapter_status, "bindings_native"), 0);
    assert_eq!(status_u64(&adapter_status, "bindings_aliases"), 0);
    assert_eq!(status_u64(&adapter_status, "bindings_globals"), 2);
    assert_eq!(status_u64(&adapter_status, "adapter_installs_ok"), 1);

    let mut scut = BndShortcutClient::connect(&sess.socket_path).expect("boundary shortcut client");
    assert_eq!(
        scut.advertised_version("hyprland_global_shortcuts_manager_v1"),
        Some(1)
    );
    let menu = scut
        .register_shortcut(
            0,
            "menu.root",
            "omarchy",
            "Boundary root menu",
            "SUPER + SPACE",
        )
        .expect("register boundary menu shortcut");
    scut.roundtrip().expect("boundary shortcut roundtrip");
    fast_wait_status(&sess, "boundary shortcut registered", |status| {
        status_field(status, "global_shortcuts") == "1"
            && status_field(status, "global_shortcut_managers") == "1"
    });
    counts.boundary_shortcut_register += 1;

    let mut idle = BndIdleClient::connect(&sess.socket_path).expect("boundary idle client");
    assert_eq!(
        idle.advertised_version("ext_idle_notifier_v1"),
        Some(2),
        "boundary ext_idle_notifier_v1 must advertise version 2"
    );

    let base_status = sess.status();
    let base_ids_sorted = sorted_ids(&base_status);
    let base_len = base_ids_sorted.len() as u64;
    let mut expected_accepted = status_u64(&base_status, "accepted_connections");
    let mut current_epoch = status_u64(&base_status, "epoch");
    let mut current_pid = status_u64(&base_status, "worker_pid") as u32;
    let mut trend = TrendCollector::new(len);

    for (ordinal, global_index) in range.clone().enumerate() {
        if deadline.expired() {
            break;
        }
        let mut rng = SplitMix64(seed_for_primitive(
            PrimitiveCourt::BoundaryShellProtocols,
            global_index,
        ));
        // Keep the long-lived xdg clients draining their event queues; the
        // server's per-client outgoing buffer is bounded (4 KiB), so a client
        // that never reads is disconnected once pending configures fill it.
        win_a
            .pump(Duration::from_millis(1))
            .expect("boundary window a drain");
        win_b
            .pump(Duration::from_millis(1))
            .expect("boundary window b drain");

        if global_index % 16 == 0 {
            let temp_app = format!("pikes.prim.boundary.tmp.{global_index}");
            let temp_title = format!("BoundaryTmp-{global_index}");
            let mut temp =
                WmFixtureClient::connect(&sess.socket_path, false).expect("boundary temp window");
            expected_accepted += 1;
            temp.set_title(&temp_title);
            temp.set_app_id(&temp_app);
            temp.commit_solid(BND_COL_A, 160, 120, T)
                .expect("map boundary temp window");
            wait_quiet(&sess, "boundary temp mapped");
            ft.wait_until(
                T,
                |state| state.handle_id_for_app(&temp_app).is_some(),
                "boundary temp foreign handle",
            )
            .expect("boundary temp handle");
            let temp_h = ft.state.handle_id_for_app(&temp_app).unwrap();
            ft.wait_until(
                T,
                |state| state.handle(temp_h).done_count >= 1,
                "boundary temp initial done",
            )
            .expect("boundary temp initial done");
            {
                let obs = ft.state.handle(temp_h);
                assert_eq!(obs.title.as_deref(), Some(temp_title.as_str()));
                assert_eq!(obs.app_id.as_deref(), Some(temp_app.as_str()));
                assert_eq!(obs.closed_count, 0);
            }
            mapc.wait_until(
                T,
                |state| state.wlr_handle_id_for_app(&temp_app).is_some(),
                "boundary temp wlr handle",
            )
            .expect("boundary temp wlr handle");
            let temp_wlr = mapc.wlr_handle_id_for_app(&temp_app).unwrap();
            let close_before = temp.close_count();
            ft.close_window(temp_h)
                .expect("boundary temp foreign close request");
            temp.wait_close(T).expect("boundary temp xdg close");
            assert!(temp.close_count() > close_before);
            counts.boundary_foreign_close += 1;
            if (global_index / 16).is_multiple_of(2) {
                temp.unmap().expect("boundary temp unmap");
            } else {
                temp.destroy_surface().expect("boundary temp destroy");
            }
            ft.wait_until(
                T,
                |state| state.handle(temp_h).closed_count == 1,
                "boundary temp foreign closed",
            )
            .expect("boundary temp foreign closed");
            {
                let obs = ft.state.handle(temp_h);
                assert_eq!(obs.closed_count, 1);
                assert_eq!(obs.events.last(), Some(&BndObsEvent::Closed));
            }
            counts.boundary_foreign_closed += 1;
            mapc.wait_until(
                T,
                |state| {
                    state
                        .wlr_handles
                        .get(&temp_wlr)
                        .is_some_and(|obs| obs.closed >= 1)
                },
                "boundary temp wlr closed",
            )
            .expect("boundary temp wlr closed");
            let closed_handle = mapc
                .map_wlr(temp_wlr)
                .expect("boundary closed mapping request");
            let closed_id = closed_handle.id().protocol_id();
            mapc.wait_until(
                T,
                |state| state.mapping_outcome(closed_id).is_some(),
                "boundary closed mapping failed",
            )
            .expect("boundary closed mapping outcome");
            assert_eq!(
                mapc.state.mapping_outcome(closed_id),
                Some(BndMappingOutcome::Failed)
            );
            assert!(mapc
                .state
                .mapping_handles
                .get(&closed_id)
                .is_some_and(|obs| obs.failed_events == 1));
            closed_handle.destroy();
            mapc.roundtrip()
                .expect("boundary closed mapping destroy roundtrip");
            counts.boundary_mapping_failed += 1;
            counts.boundary_mapping_closed_failed += 1;
            counts.boundary_mapping_cleanup += 1;

            let events_before = ft.state.handle(temp_h).events.len();
            let done_before = ft.state.handle(temp_h).done_count;
            let temp_close_before = temp.close_count();
            ft.close_window(temp_h).expect("boundary stale close");
            ft.activate(temp_h).expect("boundary stale activate");
            ft.set_fullscreen(temp_h)
                .expect("boundary stale fullscreen");
            ft.unset_fullscreen(temp_h)
                .expect("boundary stale unfullscreen");
            ft.roundtrip().expect("boundary stale roundtrip");
            ft.drain_now().expect("boundary stale drain");
            let obs = ft.state.handle(temp_h);
            assert_eq!(obs.closed_count, 1);
            assert_eq!(obs.done_count, done_before);
            assert_eq!(obs.events.len(), events_before);
            assert_eq!(temp.close_count(), temp_close_before);
            counts.boundary_foreign_stale_ignored += 1;
            ft.destroy_handle(temp_h)
                .expect("boundary temp handle destroy");
            ft.roundtrip()
                .expect("boundary temp handle destroy roundtrip");
            drop(temp);
            bnd_wait_connections_back(
                &sess,
                expected_accepted,
                &base_ids_sorted,
                "boundary temp window cleanup",
            );
            wait_quiet(&sess, "boundary temp window cleanup quiet");
        }

        let ws = inspect_workspace(&sess);
        assert_eq!(
            u64_field(&window_entry_from_ws(&ws, APP_BND_A), "window_id"),
            a_id
        );
        assert_eq!(
            u64_field(&window_entry_from_ws(&ws, APP_BND_B), "window_id"),
            b_id
        );
        assert!(window_visible(&ws, APP_BND_A) && window_visible(&ws, APP_BND_B));

        sc.set_input_region(11, &[])
            .expect("boundary overlay empty region");
        sc.commit_empty(11).expect("boundary overlay empty commit");
        bnd_move_expect(
            &sess,
            20,
            20,
            &top_key,
            "boundary empty overlay clickthrough top",
        );
        counts.boundary_region_empty_clickthrough += 1;
        let toplevel_key = bnd_window_key_for_point(&ws, 250, 100);
        bnd_move_expect(
            &sess,
            250,
            100,
            &toplevel_key,
            "boundary toplevel outside layers",
        );
        if global_index % 4 == 0 {
            sc.clear_input_region(11)
                .expect("boundary overlay clear region");
            sc.commit_empty(11).expect("boundary overlay clear commit");
            bnd_move_expect(
                &sess,
                150,
                120,
                &over_key,
                "boundary cleared region whole overlay",
            );
            counts.boundary_region_clear_whole += 1;
            sc.set_input_region(11, &[])
                .expect("boundary overlay re-empty region");
            sc.commit_empty(11)
                .expect("boundary overlay re-empty commit");
            bnd_move_expect(
                &sess,
                150,
                120,
                &top_key,
                "boundary re-emptied overlay clickthrough",
            );
            counts.boundary_region_empty_clickthrough += 1;
        }
        bnd_move_expect(&sess, 20, 20, &top_key, "boundary empty overlay add point");
        sc.set_input_region(11, &[FixtureRegionRect::add(0, 0, 100, 80)])
            .expect("boundary overlay add region");
        sc.commit_empty(11).expect("boundary overlay add commit");
        fast_wait_status(&sess, "boundary add update at pointer", |status| {
            status_field(status, "pointer_focus") == over_key
        });
        counts.boundary_region_commit_update += 1;
        bnd_move_expect(
            &sess,
            150,
            120,
            &top_key,
            "boundary add region outside fallthrough",
        );
        bnd_move_expect(&sess, 20, 20, &over_key, "boundary add region hit");
        counts.boundary_region_add_hit += 1;
        sc.set_input_region(
            11,
            &[
                FixtureRegionRect::add(0, 0, 100, 80),
                FixtureRegionRect::subtract(10, 10, 20, 20),
            ],
        )
        .expect("boundary overlay subtract region");
        sc.commit_empty(11)
            .expect("boundary overlay subtract commit");
        fast_wait_status(&sess, "boundary subtract update at pointer", |status| {
            status_field(status, "pointer_focus") == top_key
        });
        counts.boundary_region_commit_update += 1;
        bnd_move_expect(&sess, 5, 5, &over_key, "boundary subtract outside hole");
        bnd_move_expect(
            &sess,
            15,
            15,
            &top_key,
            "boundary subtract hole fallthrough",
        );
        counts.boundary_region_subtract_hole += 1;
        bnd_move_expect(&sess, 5, 5, &over_key, "boundary region recovery point");

        let toplevel_key_a = str_field(&window_entry_from_ws(&ws, APP_BND_A), "key").to_string();
        let toplevel_key_b = str_field(&window_entry_from_ws(&ws, APP_BND_B), "key").to_string();
        let toplevel_is_a = toplevel_key == toplevel_key_a;
        assert!(
            toplevel_is_a || toplevel_key == toplevel_key_b,
            "boundary exposed point key {toplevel_key} must name win_a or win_b ({toplevel_key_a}/{toplevel_key_b})"
        );
        let toplevel_hold_region = global_index % 32 == 8;
        if global_index % 8 == 0 {
            let keyboard_before = status_field(&sess.status(), "keyboard_focus").to_string();
            {
                let target = if toplevel_is_a {
                    &mut win_a
                } else {
                    &mut win_b
                };
                target
                    .set_input_region(&[])
                    .expect("boundary toplevel empty region");
                target
                    .commit_surface_state()
                    .expect("boundary toplevel empty state commit");
            }
            bnd_ctl_ok(&sess, "synthetic-pointer-move 250 100");
            fast_wait_status(
                &sess,
                "boundary toplevel empty region clickthrough",
                |status| status_field(status, "pointer_focus") != toplevel_key.as_str(),
            );
            assert_eq!(
                status_field(&sess.status(), "keyboard_focus"),
                keyboard_before.as_str(),
                "boundary toplevel empty pointer region must not alter keyboard focus"
            );
            counts.boundary_toplevel_region_empty += 1;
            if !toplevel_hold_region {
                {
                    let target = if toplevel_is_a {
                        &mut win_a
                    } else {
                        &mut win_b
                    };
                    target
                        .clear_input_region()
                        .expect("boundary toplevel restore region");
                    target
                        .commit_surface_state()
                        .expect("boundary toplevel restore state commit");
                }
                fast_wait_status(&sess, "boundary toplevel region restored focus", |status| {
                    status_field(status, "pointer_focus") == toplevel_key.as_str()
                });
                counts.boundary_toplevel_region_restored += 1;
                bnd_move_expect(
                    &sess,
                    5,
                    5,
                    &over_key,
                    "boundary toplevel region restore pointer",
                );
            }
        }

        let map_is_a = (rng.next() & 1) == 0;
        if map_is_a {
            bnd_map_expect_address(
                &mut mapc,
                APP_BND_A,
                a_id,
                "boundary pre mapping A",
                &mut counts,
            );
        } else {
            bnd_map_expect_address(
                &mut mapc,
                APP_BND_B,
                b_id,
                "boundary pre mapping B",
                &mut counts,
            );
        }
        if global_index % 32 == 0 {
            let mut stale = BndMappingClient::connect(&sess.socket_path)
                .expect("boundary stale mapping client");
            expected_accepted += 1;
            stale
                .wait_until(
                    T,
                    |state| state.wlr_handle_id_for_app(APP_BND_A).is_some(),
                    "boundary stale wlr handle",
                )
                .expect("boundary stale wlr handle");
            let stale_wlr = stale.wlr_handle_id_for_app(APP_BND_A).unwrap();
            let wlr_manager_id = stale
                .wlr_manager
                .as_ref()
                .expect("boundary stale wlr manager")
                .id()
                .protocol_id();
            stale.stop_wlr_manager().expect("boundary stop wlr manager");
            stale
                .wait_until(
                    T,
                    |state| state.wlr_finished.contains(&wlr_manager_id),
                    "boundary wlr manager finished",
                )
                .expect("boundary wlr manager finished");
            let stale_handle = stale
                .map_wlr(stale_wlr)
                .expect("boundary stale mapping request");
            let stale_id = stale_handle.id().protocol_id();
            stale
                .wait_until(
                    T,
                    |state| state.mapping_outcome(stale_id).is_some(),
                    "boundary stale mapping failed",
                )
                .expect("boundary stale mapping outcome");
            assert_eq!(
                stale.state.mapping_outcome(stale_id),
                Some(BndMappingOutcome::Failed)
            );
            stale_handle.destroy();
            stale
                .roundtrip()
                .expect("boundary stale mapping destroy roundtrip");
            counts.boundary_mapping_failed += 1;
            counts.boundary_mapping_stale_failed += 1;
            counts.boundary_mapping_cleanup += 1;
            drop(stale);
            bnd_wait_connections_back(
                &sess,
                expected_accepted,
                &base_ids_sorted,
                "boundary stale mapping cleanup",
            );

            let mut wrong = BndMappingClient::connect_mapping_only(&sess.socket_path)
                .expect("boundary wrong-client mapping client");
            expected_accepted += 1;
            let foreign_wlr = mapc
                .wlr_handle_id_for_app(APP_BND_A)
                .expect("boundary long-lived wlr handle");
            let foreign_proxy = mapc
                .state
                .wlr_proxy(foreign_wlr)
                .expect("boundary foreign wlr proxy");
            let (rejected, detail) = match wrong.map_foreign_proxy(&foreign_proxy) {
                Ok(handle) => {
                    let id = handle.id().protocol_id();
                    let died = wrong.roundtrip().is_err();
                    if !died {
                        let _ = wrong.pump_for(Duration::from_millis(50));
                    }
                    let outcome = wrong.state.mapping_outcome(id);
                    let error = wrong.protocol_error();
                    assert!(
                        !matches!(outcome, Some(BndMappingOutcome::Address { .. })),
                        "wrong-client mapping injection returned an address"
                    );
                    let rejected =
                        outcome == Some(BndMappingOutcome::Failed) || died || error.is_some();
                    (
                        rejected,
                        format!("id={id} outcome={outcome:?} died={died} error={error:?}"),
                    )
                }
                Err(error) => (true, format!("map error={error}")),
            };
            assert!(
                rejected,
                "wrong-client mapping handle must fail closed without an address: {detail}"
            );
            counts.boundary_mapping_wrong_client_rejected += 1;
            drop(wrong);
            bnd_wait_connections_back(
                &sess,
                expected_accepted,
                &base_ids_sorted,
                "boundary wrong-client mapping cleanup",
            );
            mapc.roundtrip()
                .expect("boundary mapping healthy after wrong-client");
        }

        let branch = (rng.next() % 8) as u8;
        match branch {
            0 | 1 => {
                let title = format!("Boundary-{global_index}-pre-{:04x}", rng.next() & 0xffff);
                bnd_foreign_set_title(&mut ft, &mut win_a, a_h, &title, &mut counts);
            }
            2 => {
                let alt = format!("{APP_BND_A}.alt.{global_index}");
                bnd_foreign_set_app_id(&mut ft, &mut win_a, a_h, &alt, &mut counts);
                bnd_foreign_set_app_id(&mut ft, &mut win_a, a_h, APP_BND_A, &mut counts);
            }
            3 => {
                if focused_window_id(&ws) == Some(a_id) {
                    bnd_ctl_ok(&sess, &format!("omarchy-focus-window {b_id}"));
                    bnd_foreign_wait_activated(
                        &mut ft,
                        b_h,
                        a_h,
                        &mut counts,
                        "boundary pre focus B",
                    );
                } else {
                    bnd_ctl_ok(&sess, &format!("omarchy-focus-window {a_id}"));
                    bnd_foreign_wait_activated(
                        &mut ft,
                        a_h,
                        b_h,
                        &mut counts,
                        "boundary pre focus A",
                    );
                }
            }
            4 => {
                if focused_window_id(&ws) != Some(a_id) {
                    bnd_ctl_ok(&sess, &format!("omarchy-focus-window {a_id}"));
                    bnd_foreign_wait_activated(
                        &mut ft,
                        a_h,
                        b_h,
                        &mut counts,
                        "boundary pre workspace focus A",
                    );
                }
                bnd_ctl_ok(&sess, &format!("omarchy-move-window {a_id} 2 nofollow"));
                bnd_foreign_wait_activated(
                    &mut ft,
                    b_h,
                    a_h,
                    &mut counts,
                    "boundary pre move hidden A",
                );
                bnd_ctl_ok(&sess, "omarchy-workspace 2");
                bnd_foreign_wait_activated(
                    &mut ft,
                    a_h,
                    b_h,
                    &mut counts,
                    "boundary pre workspace 2",
                );
                bnd_ctl_ok(&sess, "omarchy-workspace 1");
                bnd_foreign_wait_activated(
                    &mut ft,
                    b_h,
                    a_h,
                    &mut counts,
                    "boundary pre workspace 1",
                );
                bnd_ctl_ok(&sess, &format!("omarchy-move-window {a_id} 1 nofollow"));
                wait_quiet(&sess, "boundary pre workspace restore");
                counts.boundary_foreign_workspace += 1;
            }
            5 => {
                let done_b = ft.state.handle(b_h).done_count;
                ft.set_fullscreen(b_h).expect("boundary pre set fullscreen");
                ft.wait_until(
                    T,
                    |state| {
                        let obs = state.handle(b_h);
                        obs.states.contains(&BND_FOREIGN_STATE_FULLSCREEN)
                            && obs.done_count > done_b
                            && obs.events.last() == Some(&BndObsEvent::Done)
                    },
                    "boundary pre fullscreen state",
                )
                .expect("boundary pre fullscreen state");
                counts.boundary_foreign_states += 1;
                let ws_fs = inspect_workspace(&sess);
                assert_eq!(
                    window_entry_from_ws(&ws_fs, APP_BND_B)
                        .field("fullscreen")
                        .and_then(JsonValue::as_bool),
                    Some(true)
                );
                let done_b = ft.state.handle(b_h).done_count;
                ft.unset_fullscreen(b_h)
                    .expect("boundary pre unset fullscreen");
                ft.wait_until(
                    T,
                    |state| {
                        let obs = state.handle(b_h);
                        !obs.states.contains(&BND_FOREIGN_STATE_FULLSCREEN)
                            && obs.done_count > done_b
                            && obs.events.last() == Some(&BndObsEvent::Done)
                    },
                    "boundary pre unfullscreen state",
                )
                .expect("boundary pre unfullscreen state");
                counts.boundary_foreign_states += 1;
                wait_quiet(&sess, "boundary pre fullscreen restore");
                counts.boundary_foreign_fullscreen += 1;
            }
            6 => {
                if focused_window_id(&ws) != Some(a_id) {
                    bnd_ctl_ok(&sess, &format!("omarchy-focus-window {a_id}"));
                    bnd_foreign_wait_activated(
                        &mut ft,
                        a_h,
                        b_h,
                        &mut counts,
                        "boundary pre activate setup",
                    );
                }
                ft.activate(b_h)
                    .expect("boundary pre foreign activate handle");
                bnd_foreign_wait_activated(
                    &mut ft,
                    b_h,
                    a_h,
                    &mut counts,
                    "boundary pre activate B",
                );
                let ws_act = inspect_workspace(&sess);
                assert_eq!(focused_window_id(&ws_act), Some(b_id));
                counts.boundary_foreign_activate += 1;
            }
            7 => {
                let title = format!("Boundary-{global_index}-preb-{:04x}", rng.next() & 0xffff);
                bnd_foreign_set_title(&mut ft, &mut win_b, b_h, &title, &mut counts);
            }
            _ => unreachable!(),
        }

        bnd_trigger_menu_pair(
            &sess,
            &mut scut,
            menu,
            &mut counts,
            "boundary pre-kill menu",
        );
        let menu_p = scut.state.pressed_count(menu);
        let menu_r = scut.state.released_count(menu);
        let (press, release) = bnd_chord(&sess, BND_MOD_SUPER, BND_KEY_COMMA);
        assert!(
            press.contains("consumed") && release.contains("consumed"),
            "boundary unknown target chord must be consumed: {press} / {release}"
        );
        scut.drain_now().expect("boundary unknown target drain");
        assert_eq!(scut.state.pressed_count(menu), menu_p);
        assert_eq!(scut.state.released_count(menu), menu_r);
        counts.boundary_shortcut_unknown_target_no_event += 1;
        let (press, release) = bnd_chord(&sess, BND_MOD_SUPER, BND_KEY_G);
        assert!(
            !press.contains("consumed") && !release.contains("consumed"),
            "boundary unrelated chord must not be consumed: {press} / {release}"
        );
        scut.drain_now().expect("boundary unrelated chord drain");
        assert_eq!(scut.state.pressed_count(menu), menu_p);
        assert_eq!(scut.state.released_count(menu), menu_r);
        counts.boundary_shortcut_unrelated_chord_no_event += 1;
        if global_index % 4 == 0 {
            let before = scut.state.released_count(menu);
            let response = sess.ctl(&format!("synthetic-key {BND_KEY_SPACE} released"));
            assert!(
                response.starts_with("ok"),
                "boundary duplicate release response: {response}"
            );
            scut.drain_now().expect("boundary duplicate release drain");
            assert_eq!(scut.state.released_count(menu), before);
            counts.boundary_shortcut_duplicate_release_ignored += 1;
        }

        if global_index % 32 == 0 {
            let mut extra = BndShortcutClient::connect(&sess.socket_path)
                .expect("boundary absent shortcut client");
            expected_accepted += 1;
            let absent = extra
                .register_shortcut(0, "absent", "omarchy", "Boundary absent", "SUPER + COMMA")
                .expect("register boundary absent shortcut");
            extra
                .roundtrip()
                .expect("boundary absent shortcut roundtrip");
            fast_wait_status(&sess, "boundary absent shortcut registered", |status| {
                status_field(status, "global_shortcuts") == "2"
            });
            let main_p = scut.state.pressed_count(menu);
            let main_r = scut.state.released_count(menu);
            let (press, release) = bnd_chord(&sess, BND_MOD_SUPER, BND_KEY_COMMA);
            assert!(
                press.contains("consumed") && release.contains("consumed"),
                "boundary absent shortcut trigger chord: {press} / {release}"
            );
            extra
                .wait_events(absent, 1, 1, "boundary absent shortcut trigger")
                .expect("boundary absent shortcut trigger");
            let absent_pressed = extra.state.pressed(absent);
            let absent_released = extra.state.released(absent);
            bnd_check_timestamp(absent_pressed[0], "boundary absent pressed");
            bnd_check_timestamp(absent_released[0], "boundary absent released");
            counts.boundary_shortcut_pressed += 1;
            counts.boundary_shortcut_released += 1;
            counts.boundary_shortcut_timestamp_ok += 1;
            scut.drain_now().expect("boundary absent main drain");
            assert_eq!(scut.state.pressed_count(menu), main_p);
            assert_eq!(scut.state.released_count(menu), main_r);
            if (global_index / 32).is_multiple_of(2) {
                extra
                    .destroy_shortcut(absent)
                    .expect("boundary destroy absent shortcut");
                extra
                    .roundtrip()
                    .expect("boundary destroy absent roundtrip");
                fast_wait_status(&sess, "boundary shortcut destroy cleanup", |status| {
                    status_field(status, "global_shortcuts") == "1"
                });
                let absent_p = extra.state.pressed_count(absent);
                let absent_r = extra.state.released_count(absent);
                let (press, release) = bnd_chord(&sess, BND_MOD_SUPER, BND_KEY_COMMA);
                assert!(press.contains("consumed") && release.contains("consumed"));
                extra
                    .drain_now()
                    .expect("boundary destroyed shortcut drain");
                assert_eq!(extra.state.pressed_count(absent), absent_p);
                assert_eq!(extra.state.released_count(absent), absent_r);
                counts.boundary_shortcut_destroy_cleanup += 1;
                drop(extra);
            } else {
                drop(extra);
                fast_wait_status(&sess, "boundary shortcut disconnect cleanup", |status| {
                    status_field(status, "global_shortcuts") == "1"
                });
                let (press, release) = bnd_chord(&sess, BND_MOD_SUPER, BND_KEY_COMMA);
                assert!(press.contains("consumed") && release.contains("consumed"));
                scut.drain_now()
                    .expect("boundary disconnected shortcut drain");
                assert_eq!(scut.state.pressed_count(menu), main_p);
                assert_eq!(scut.state.released_count(menu), main_r);
                counts.boundary_shortcut_disconnect_cleanup += 1;
            }
            bnd_wait_connections_back(
                &sess,
                expected_accepted,
                &base_ids_sorted,
                "boundary absent shortcut cleanup",
            );
        }

        if global_index % 64 == 0 {
            let mut duplicate = BndShortcutClient::connect(&sess.socket_path)
                .expect("boundary duplicate shortcut client");
            expected_accepted += 1;
            duplicate
                .register_shortcut(0, "menu.root", "omarchy", "Dup", "Dup")
                .expect("send boundary duplicate registration");
            duplicate
                .flush()
                .expect("flush boundary duplicate registration");
            let error = duplicate
                .wait_protocol_error(T)
                .expect("boundary duplicate protocol error");
            assert_eq!(
                error.0, 0,
                "boundary duplicate must be already_taken: {error:?}"
            );
            drop(duplicate);
            bnd_wait_connections_back(
                &sess,
                expected_accepted,
                &base_ids_sorted,
                "boundary duplicate cleanup",
            );
            fast_wait_status(&sess, "boundary duplicate preserves shortcuts", |status| {
                status_field(status, "global_shortcuts") == "1"
            });
            counts.boundary_shortcut_duplicate_rejected += 1;
        }

        if global_index % 256 == 0 {
            let mut bounds = BndShortcutClient::connect(&sess.socket_path)
                .expect("boundary bounds shortcut client");
            expected_accepted += 1;
            for index in 0..64 {
                bounds
                    .register_shortcut(0, &format!("b{index}"), "bounds.app", "d", "t")
                    .expect("register boundary bounded shortcut");
            }
            bounds.roundtrip().expect("boundary 64 shortcut roundtrip");
            fast_wait_status(&sess, "boundary 64 shortcuts active", |status| {
                status_field(status, "global_shortcuts") == "65"
            });
            bounds
                .register_shortcut(0, "overflow", "bounds.app", "d", "t")
                .expect("send boundary overflow shortcut");
            let error = bounds
                .wait_protocol_error(T)
                .expect("boundary bounds protocol error");
            assert_eq!(error.0, 2, "boundary shortcut capacity error: {error:?}");
            drop(bounds);
            bnd_wait_connections_back(
                &sess,
                expected_accepted,
                &base_ids_sorted,
                "boundary bounds cleanup",
            );
            fast_wait_status(&sess, "boundary bounds cleanup counts", |status| {
                status_field(status, "global_shortcuts") == "1"
            });
            counts.boundary_shortcut_bounds_rejected += 1;
        }

        let do_lock = global_index % 16 == 0;
        if do_lock {
            let menu_p = scut.state.pressed_count(menu);
            let menu_r = scut.state.released_count(menu);
            bnd_synth_modifiers(&sess, BND_MOD_SUPER);
            let pre_press = sess.ctl(&format!("synthetic-key {BND_KEY_SPACE} pressed"));
            assert!(
                pre_press.contains("consumed"),
                "boundary lock pre-press not consumed: {pre_press}"
            );
            bnd_synth_modifiers(&sess, 0);
            scut.wait_events(menu, menu_p + 1, menu_r, "boundary lock pre-press event")
                .expect("boundary lock pre-press event");
            let last_pressed = *scut.state.pressed(menu).last().expect("pressed timestamp");
            bnd_check_timestamp(last_pressed, "boundary lock pre-press");
            counts.boundary_shortcut_pressed += 1;
            counts.boundary_shortcut_timestamp_ok += 1;
        }
        sc.create_focus_grab(0, 100).expect("boundary grab create");
        sc.focus_grab_add_surface(100, 12)
            .expect("boundary grab add");
        sc.focus_grab_commit(100).expect("boundary grab commit");
        fast_wait_status(&sess, "boundary grab active", |status| {
            status_field(status, "focus_grab_active") == "1"
                && status_u64(status, "focus_grab_grabs") == 1
        });
        counts.boundary_grab_activate += 1;
        sc.wait_until(
            |state| state.keyboard_enters.last().copied() == Some(grab_surface),
            T,
            "boundary grab keyboard enter",
        )
        .expect("boundary grab keyboard enter");
        bnd_move_expect(&sess, 260, 200, &grab_key, "boundary grab inside pointer");
        let buttons_before = sc.pointer_buttons().len();
        let inside_press = bnd_ctl_ok(
            &sess,
            &format!("synthetic-pointer-button {BTN_LEFT} pressed"),
        );
        assert!(
            !inside_press.contains("consumed"),
            "boundary grab inside click must pass: {inside_press}"
        );
        bnd_ctl_ok(
            &sess,
            &format!("synthetic-pointer-button {BTN_LEFT} released"),
        );
        sc.wait_until(
            |state| state.pointer_buttons.len() >= buttons_before + 2,
            T,
            "boundary grab inside click delivery",
        )
        .expect("boundary grab inside click delivery");
        assert_eq!(sc.focus_grab_cleared(100), 0);
        counts.boundary_grab_inside_pass += 1;
        bnd_move_expect(&sess, 150, 120, &top_key, "boundary grab outside motion");
        sc.roundtrip().expect("boundary grab motion roundtrip");
        assert_eq!(sc.focus_grab_cleared(100), 0);
        assert_eq!(status_field(&sess.status(), "focus_grab_active"), "1");
        counts.boundary_grab_motion_no_clear += 1;
        let keys_before = sc.keyboard_keys().len();
        let key_press = bnd_ctl_ok(&sess, &format!("synthetic-key {KEY_A} pressed"));
        assert!(
            !key_press.contains("consumed"),
            "boundary grab key must route to client: {key_press}"
        );
        bnd_ctl_ok(&sess, &format!("synthetic-key {KEY_A} released"));
        sc.wait_until(
            |state| state.keyboard_keys.len() >= keys_before + 2,
            T,
            "boundary grab key delivery",
        )
        .expect("boundary grab key delivery");
        assert_eq!(sc.keyboard_enters().last().copied(), Some(grab_surface));
        counts.boundary_grab_keyboard += 1;
        bnd_move_expect(&sess, 5, 5, &over_key, "boundary grab recovery pointer");

        if do_lock {
            let mut lock = LockFixtureClient::connect(&sess.lock_socket_path, false)
                .expect("boundary lock client");
            expected_accepted += 1;
            lock.lock_and_commit(LOCK_COL, OUTPUT_WIDTH, OUTPUT_HEIGHT, T)
                .expect("boundary lock and commit");
            lock.wait_locked(T).expect("boundary lock locked event");
            fast_wait_status(&sess, "boundary lock phase locked", |status| {
                status_field(status, "locked") == "1"
                    && status_field(status, "lock_phase") == "locked"
                    && status_u64(status, "lock_outputs_secure_verified") == 1
            });
            sc.wait_focus_grab_cleared(100, 1, T)
                .expect("boundary lock clears focus grab");
            fast_wait_status(&sess, "boundary lock grab cleared", |status| {
                status_field(status, "focus_grab_active") == "0"
            });
            counts.boundary_grab_lock_clear += 1;
            counts.boundary_lock_grab_cleared += 1;

            let p_before = scut.state.pressed_count(menu);
            let r_before = scut.state.released_count(menu);
            let (press, release) = bnd_chord(&sess, BND_MOD_SUPER, BND_KEY_SPACE);
            assert!(
                !press.contains("consumed"),
                "boundary lock shortcut press must be suppressed: {press}"
            );
            assert!(
                release.starts_with("ok"),
                "boundary lock shortcut release response: {release}"
            );
            scut.drain_now().expect("boundary lock shortcut drain");
            assert_eq!(scut.state.pressed_count(menu), p_before);
            assert_eq!(scut.state.released_count(menu), r_before);
            counts.boundary_shortcut_suppressed_lock += 1;
            counts.boundary_lock_shortcut_suppressed += 1;

            ft.wait_until(
                T,
                |state| {
                    let a = state.handle(a_h);
                    let b = state.handle(b_h);
                    !a.states.contains(&BND_FOREIGN_STATE_ACTIVATED)
                        && !b.states.contains(&BND_FOREIGN_STATE_ACTIVATED)
                },
                "boundary lock deactivates foreign handles",
            )
            .expect("boundary lock foreign deactivate");
            counts.boundary_foreign_states += 1;
            let events_a = ft.state.handle(a_h).events.len();
            let events_b = ft.state.handle(b_h).events.len();
            let done_a = ft.state.handle(a_h).done_count;
            let done_b = ft.state.handle(b_h).done_count;
            let close_before = win_b.close_count();
            ft.activate(b_h).expect("boundary locked activate ignored");
            ft.close_window(b_h).expect("boundary locked close ignored");
            ft.set_fullscreen(b_h)
                .expect("boundary locked fullscreen ignored");
            ft.unset_fullscreen(b_h)
                .expect("boundary locked unfullscreen ignored");
            ft.roundtrip().expect("boundary locked roundtrip");
            ft.drain_now().expect("boundary locked drain");
            assert_eq!(ft.state.handle(a_h).done_count, done_a);
            assert_eq!(ft.state.handle(b_h).done_count, done_b);
            assert_eq!(ft.state.handle(a_h).events.len(), events_a);
            assert_eq!(ft.state.handle(b_h).events.len(), events_b);
            assert!(!ft
                .state
                .handle(b_h)
                .states
                .contains(&BND_FOREIGN_STATE_FULLSCREEN));
            assert_eq!(win_b.close_count(), close_before);
            counts.boundary_lock_foreign_refused += 1;

            ft.drain_now().expect("boundary lock snapshot drain");
            let snapshot_before_kill = bnd_foreign_snapshot(&ft);
            let grab_clears_before = sc.focus_grab_cleared(100);
            counts.idle_kills += 1;
            let timing = kill_idle_and_recover(
                &sess,
                current_epoch,
                current_pid,
                expected_accepted,
                &base_ids_sorted,
                true,
                "boundary lock worker recovery",
            );
            current_epoch = timing.next_epoch;
            current_pid = timing.new_pid;
            let st = &timing.quiet;
            assert_eq!(status_field(st, "lock_phase"), "locked");
            assert_eq!(status_field(st, "locked"), "1");
            assert_eq!(status_u64(st, "lock_outputs_secure_verified"), 1);
            assert_connections_stable(
                st,
                expected_accepted,
                &base_ids_sorted,
                true,
                "boundary lock recovery connections",
            );
            counts.boundary_lock_kills_locked += 1;
            ft.drain_now().expect("boundary lock post snapshot drain");
            assert_eq!(
                bnd_foreign_snapshot(&ft),
                snapshot_before_kill,
                "boundary foreign handles must not churn across lock recovery"
            );
            counts.boundary_foreign_recovery += 1;
            assert_eq!(sc.focus_grab_cleared(100), grab_clears_before);
            assert_eq!(status_field(&sess.status(), "focus_grab_active"), "0");
            assert_eq!(status_field(&sess.status(), "global_shortcuts"), "1");
            bnd_map_expect_address(
                &mut mapc,
                APP_BND_A,
                a_id,
                "boundary locked recovery mapping",
                &mut counts,
            );
            counts.boundary_mapping_recovery += 1;
            let lock_recover_us = timing.started.elapsed().as_micros() as u64;

            lock.unlock_and_destroy().expect("boundary unlock");
            fast_wait_status(&sess, "boundary unlocked", |status| {
                status_field(status, "lock_phase") == "unlocked"
                    && status_field(status, "locked") == "0"
            });
            wait_quiet(&sess, "boundary unlock quiet");
            drop(lock);
            bnd_wait_connections_back(
                &sess,
                expected_accepted,
                &base_ids_sorted,
                "boundary lock client cleanup",
            );
            counts.boundary_lock_connection_preserved += 1;

            let released_before = scut.state.released_count(menu);
            let stray = sess.ctl(&format!("synthetic-key {BND_KEY_SPACE} released"));
            assert!(
                stray.starts_with("ok"),
                "boundary stale release response: {stray}"
            );
            bnd_synth_modifiers(&sess, 0);
            scut.drain_now().expect("boundary stale release drain");
            assert_eq!(scut.state.released_count(menu), released_before);
            counts.boundary_lock_stale_cleanup += 1;

            let ws_unlock = inspect_workspace(&sess);
            let focused = focused_window_id(&ws_unlock).expect("focused window after unlock");
            if focused == a_id {
                bnd_foreign_wait_activated(
                    &mut ft,
                    a_h,
                    b_h,
                    &mut counts,
                    "boundary unlock restores A",
                );
            } else {
                assert_eq!(focused, b_id);
                bnd_foreign_wait_activated(
                    &mut ft,
                    b_h,
                    a_h,
                    &mut counts,
                    "boundary unlock restores B",
                );
            }
            bnd_trigger_menu_pair(
                &sess,
                &mut scut,
                menu,
                &mut counts,
                "boundary post-unlock menu",
            );
            counts.boundary_shortcut_recovery += 1;
            sc.create_focus_grab(0, 105)
                .expect("boundary unlock fresh grab");
            sc.focus_grab_add_surface(105, 12)
                .expect("boundary unlock fresh grab add");
            sc.focus_grab_commit(105)
                .expect("boundary unlock fresh grab commit");
            fast_wait_status(&sess, "boundary unlock fresh grab active", |status| {
                status_field(status, "focus_grab_active") == "1"
            });
            counts.boundary_grab_activate += 1;
            sc.destroy_focus_grab(105)
                .expect("boundary unlock fresh grab destroy");
            fast_wait_status(&sess, "boundary unlock fresh grab inactive", |status| {
                status_field(status, "focus_grab_active") == "0"
            });
            counts.boundary_grab_destroy += 1;
            sc.destroy_focus_grab(100)
                .expect("boundary lock cleared grab destroy");
            fast_wait_status(&sess, "boundary lock grab cleanup", |status| {
                status_u64(status, "focus_grab_grabs") == 0
            });
            bnd_move_expect(&sess, 5, 5, &over_key, "boundary unlock region point");
            bnd_move_expect(&sess, 15, 15, &top_key, "boundary unlock region hole");
            counts.boundary_region_recovery += 1;
            let title = format!("Boundary-{global_index}-post-{:04x}", rng.next() & 0xffff);
            bnd_foreign_set_title(&mut ft, &mut win_a, a_h, &title, &mut counts);
            court.latencies.push(timing.detect_us, lock_recover_us);
            court.completed += 1;
            counts.post_recovery_verified += 1;
            counts.boundary_recoveries += 1;
            counts.boundary_lock_transitions += 1;
            counts.boundary_lock_restore += 1;
            counts.boundary_no_reconnect_checks += 1;
            counts.boundary_no_stale_checks += 1;
            counts.boundary_no_wrong_target_checks += 1;
            counts.boundary_no_duplicate_checks += 1;
        } else {
            let idle_exercise = global_index % 32 == 24;
            if idle_exercise {
                let input_variant = (global_index / 32).is_multiple_of(2);
                idle.create_notification(0, 0, input_variant)
                    .expect("boundary idle create notification");
                counts.boundary_idle_created += 1;
                if input_variant {
                    counts.boundary_idle_input_variant += 1;
                }
                idle.wait_idled(0, 1, T)
                    .expect("boundary idle notification idles promptly");
                idle.drain_now().expect("boundary idle initial drain");
                assert_eq!(
                    idle.idled_count(0),
                    1,
                    "boundary idle zero timeout must emit exactly one idled"
                );
                assert_eq!(
                    idle.resumed_count(0),
                    0,
                    "boundary idle must not resume without activity"
                );
                assert_eq!(idle.events(0), vec![BndIdleEvent::Idled]);
                counts.boundary_idle_idled += 1;
            }
            ft.drain_now().expect("boundary pre snapshot drain");
            let snapshot_before_kill = bnd_foreign_snapshot(&ft);
            let shortcut_count_before =
                status_field(&sess.status(), "global_shortcuts").to_string();
            let grab_clears_before = sc.focus_grab_cleared(100);
            let kill_paused = rng.next().is_multiple_of(8);
            let timing = if kill_paused {
                let (started, detect_us, next, marker, paused) = kill_paused_start(
                    &sess,
                    current_epoch,
                    current_pid,
                    "restore_pause",
                    true,
                    "boundary paused recovery",
                );
                assert_connections_stable(
                    &paused,
                    expected_accepted,
                    &base_ids_sorted,
                    false,
                    "boundary paused recovery connections",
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
                    &base_ids_sorted,
                    false,
                    "boundary paused release recovery",
                )
            } else {
                counts.idle_kills += 1;
                kill_idle_and_recover(
                    &sess,
                    current_epoch,
                    current_pid,
                    expected_accepted,
                    &base_ids_sorted,
                    false,
                    "boundary idle recovery",
                )
            };
            current_epoch = timing.next_epoch;
            current_pid = timing.new_pid;
            assert_eq!(status_u64(&timing.quiet, "epoch"), current_epoch);
            assert_eq!(status_field(&timing.quiet, "focus_grab_active"), "1");
            assert_eq!(
                status_field(&timing.quiet, "global_shortcuts"),
                shortcut_count_before.as_str()
            );
            let post_status = sess.status();
            assert_eq!(
                status_field(&post_status, "pointer_focus"),
                over_key.as_str(),
                "boundary region state must survive recovery"
            );
            if idle_exercise {
                idle.drain_now().expect("boundary idle post-recovery drain");
                assert_eq!(
                    idle.idled_count(0),
                    1,
                    "boundary idle must not duplicate idled across worker recovery"
                );
                assert_eq!(
                    idle.resumed_count(0),
                    0,
                    "boundary worker recovery must not resume idle without seat activity"
                );
                assert_eq!(
                    idle.events(0),
                    vec![BndIdleEvent::Idled],
                    "boundary idle events must be coherent across worker recovery"
                );
                counts.boundary_idle_recovery += 1;
            }
            bnd_move_expect(
                &sess,
                15,
                15,
                &top_key,
                "boundary post recovery region hole",
            );
            if idle_exercise {
                idle.wait_resumed(0, 1, T)
                    .expect("boundary idle resumes after genuine seat activity");
                idle.wait_idled(0, 2, T)
                    .expect("boundary idle zero timeout re-arms after resume");
                idle.drain_now().expect("boundary idle activity drain");
                assert_eq!(
                    idle.idled_count(0),
                    2,
                    "boundary idle timeout 0 must re-idle once after resume"
                );
                assert_eq!(
                    idle.resumed_count(0),
                    1,
                    "boundary idle must emit exactly one resumed per activity"
                );
                assert_eq!(
                    idle.events(0),
                    vec![
                        BndIdleEvent::Idled,
                        BndIdleEvent::Resumed,
                        BndIdleEvent::Idled
                    ],
                    "boundary idle events must alternate with no duplicate/spec-invalid event"
                );
                counts.boundary_idle_resumed += 1;
                idle.destroy_notification(0)
                    .expect("boundary idle destroy notification");
                idle.roundtrip().expect("boundary idle destroy roundtrip");
                counts.boundary_idle_destroyed += 1;
            }
            bnd_move_expect(
                &sess,
                5,
                5,
                &over_key,
                "boundary post recovery region point",
            );
            counts.boundary_region_recovery += 1;
            if toplevel_hold_region {
                bnd_ctl_ok(&sess, "synthetic-pointer-move 250 100");
                fast_wait_status(
                    &sess,
                    "boundary toplevel held empty region recovery clickthrough",
                    |status| status_field(status, "pointer_focus") != toplevel_key.as_str(),
                );
                counts.boundary_toplevel_region_recovery += 1;
                {
                    let target = if toplevel_is_a {
                        &mut win_a
                    } else {
                        &mut win_b
                    };
                    target
                        .clear_input_region()
                        .expect("boundary toplevel post-recovery restore region");
                    target
                        .commit_surface_state()
                        .expect("boundary toplevel post-recovery restore commit");
                }
                fast_wait_status(
                    &sess,
                    "boundary toplevel post-recovery region restored focus",
                    |status| status_field(status, "pointer_focus") == toplevel_key.as_str(),
                );
                counts.boundary_toplevel_region_restored += 1;
                bnd_move_expect(
                    &sess,
                    5,
                    5,
                    &over_key,
                    "boundary toplevel post-recovery restore pointer",
                );
            }
            ft.drain_now().expect("boundary post snapshot drain");
            assert_eq!(
                bnd_foreign_snapshot(&ft),
                snapshot_before_kill,
                "boundary foreign handles must not churn across recovery"
            );
            counts.boundary_foreign_recovery += 1;
            bnd_map_expect_address(
                &mut mapc,
                APP_BND_A,
                a_id,
                "boundary post-recovery mapping A",
                &mut counts,
            );
            counts.boundary_mapping_recovery += 1;
            assert_eq!(sc.focus_grab_cleared(100), grab_clears_before);
            assert_eq!(status_u64(&sess.status(), "focus_grab_grabs"), 1);
            counts.boundary_grab_recovery += 1;
            let nonlock_recover_us = timing.started.elapsed().as_micros() as u64;
            let action = rng.next() % 8;
            match action {
                0..=4 => {
                    bnd_move_expect(&sess, 150, 120, &top_key, "boundary grab outside point");
                    let buttons_before = sc.pointer_buttons().len();
                    let press = bnd_ctl_ok(
                        &sess,
                        &format!("synthetic-pointer-button {BTN_LEFT} pressed"),
                    );
                    assert!(
                        press.contains("consumed"),
                        "boundary outside click must be consumed: {press}"
                    );
                    bnd_ctl_ok(
                        &sess,
                        &format!("synthetic-pointer-button {BTN_LEFT} released"),
                    );
                    sc.wait_focus_grab_cleared(100, 1, T)
                        .expect("boundary outside click clears grab");
                    fast_wait_status(&sess, "boundary outside grab inactive", |status| {
                        status_field(status, "focus_grab_active") == "0"
                    });
                    sc.roundtrip().expect("boundary outside click roundtrip");
                    assert_eq!(sc.pointer_buttons().len(), buttons_before);
                    counts.boundary_grab_cleared_outside += 1;
                    sc.destroy_focus_grab(100)
                        .expect("boundary cleared grab destroy");
                }
                5 => {
                    sc.destroy_focus_grab(100)
                        .expect("boundary active grab destroy");
                    fast_wait_status(&sess, "boundary destroyed grab inactive", |status| {
                        status_field(status, "focus_grab_active") == "0"
                    });
                    sc.roundtrip().expect("boundary destroyed grab roundtrip");
                    assert_eq!(
                        sc.focus_grab_cleared(100),
                        0,
                        "destroyed grab must not receive cleared"
                    );
                    counts.boundary_grab_destroy += 1;
                }
                6 => {
                    sc.create_focus_grab(0, 101)
                        .expect("boundary replacement grab create");
                    sc.focus_grab_add_surface(101, 12)
                        .expect("boundary replacement add");
                    sc.focus_grab_commit(101)
                        .expect("boundary replacement commit");
                    sc.wait_focus_grab_cleared(100, 1, T)
                        .expect("boundary replacement clears old grab");
                    fast_wait_status(&sess, "boundary replacement active", |status| {
                        status_field(status, "focus_grab_active") == "1"
                    });
                    sc.roundtrip().expect("boundary replacement roundtrip");
                    assert_eq!(sc.focus_grab_cleared(101), 0);
                    counts.boundary_grab_replace += 1;
                    sc.destroy_focus_grab(101)
                        .expect("boundary replacement destroy");
                    sc.destroy_focus_grab(100)
                        .expect("boundary old grab destroy");
                    fast_wait_status(&sess, "boundary replacement cleanup", |status| {
                        status_field(status, "focus_grab_active") == "0"
                    });
                }
                7 => {
                    sc.focus_grab_remove_surface(100, 12)
                        .expect("boundary commit-clear remove");
                    sc.focus_grab_commit(100)
                        .expect("boundary commit-clear commit");
                    sc.wait_focus_grab_cleared(100, 1, T)
                        .expect("boundary commit empty clears grab");
                    fast_wait_status(&sess, "boundary commit-clear inactive", |status| {
                        status_field(status, "focus_grab_active") == "0"
                    });
                    counts.boundary_grab_commit_clear += 1;
                    sc.destroy_focus_grab(100)
                        .expect("boundary commit-clear grab destroy");
                }
                _ => unreachable!(),
            }
            fast_wait_status(&sess, "boundary grab post action cleanup", |status| {
                status_field(status, "focus_grab_active") == "0"
                    && status_u64(status, "focus_grab_grabs") == 0
            });
            if global_index % 16 == 8 {
                bnd_map_layer(
                    &mut sc,
                    14,
                    FixtureLayer::Overlay,
                    Some(BND_ANCHOR_BOTTOM_LEFT),
                    40,
                    30,
                    BND_LAYER_TMP_COL,
                    None,
                );
                wait_quiet(&sess, "boundary temp layer mapped");
                sc.create_focus_grab(0, 102)
                    .expect("boundary surface-destroy grab create");
                sc.focus_grab_add_surface(102, 14)
                    .expect("boundary surface-destroy add");
                sc.focus_grab_commit(102)
                    .expect("boundary surface-destroy commit");
                fast_wait_status(&sess, "boundary surface-destroy grab active", |status| {
                    status_field(status, "focus_grab_active") == "1"
                });
                sc.destroy_surface_group(14)
                    .expect("boundary temp layer destroy");
                sc.wait_focus_grab_cleared(102, 1, T)
                    .expect("boundary surface destroy clears grab");
                fast_wait_status(&sess, "boundary surface-destroy grab inactive", |status| {
                    status_field(status, "focus_grab_active") == "0"
                });
                counts.boundary_grab_surface_destroy_clear += 1;
                sc.destroy_focus_grab(102)
                    .expect("boundary surface-destroy grab destroy");
                fast_wait_status(&sess, "boundary temp layer cleanup", |status| {
                    status_u64(status, "focus_grab_grabs") == 0
                });
                wait_quiet(&sess, "boundary temp layer unmapped quiet");
            }
            bnd_trigger_menu_pair(
                &sess,
                &mut scut,
                menu,
                &mut counts,
                "boundary post-recovery menu",
            );
            counts.boundary_shortcut_recovery += 1;
            let title = format!("Boundary-{global_index}-post-{:04x}", rng.next() & 0xffff);
            bnd_foreign_set_title(&mut ft, &mut win_a, a_h, &title, &mut counts);
            court.latencies.push(timing.detect_us, nonlock_recover_us);
            court.completed += 1;
            counts.post_recovery_verified += 1;
            counts.boundary_recoveries += 1;
            counts.boundary_no_reconnect_checks += 1;
            counts.boundary_no_stale_checks += 1;
            counts.boundary_no_wrong_target_checks += 1;
            counts.boundary_no_duplicate_checks += 1;
        }
        fast_wait_status(&sess, "boundary end grab cleanup", |status| {
            status_field(status, "focus_grab_active") == "0"
                && status_u64(status, "focus_grab_grabs") == 0
        });
        assert_eq!(status_field(&sess.status(), "global_shortcuts"), "1");
        bnd_wait_connections_back(
            &sess,
            expected_accepted,
            &base_ids_sorted,
            "boundary end connections",
        );
        assert_eq!(status_u64(&sess.status(), "active_connections"), base_len);
        counts.boundary_cleanup_checks += 1;
        counts.boundary_grab_cleanup += 1;
        counts.boundary_no_leak_checks += 1;
        trend.maybe_sample(ordinal as u64, &sess);
    }

    if counts.boundary_recoveries == len {
        if range.clone().any(|index| index % 8 == 0) {
            assert!(
                counts.boundary_toplevel_region_empty > 0,
                "boundary toplevel empty-region click-through branch must be exercised"
            );
            assert!(
                counts.boundary_toplevel_region_restored > 0,
                "boundary toplevel region restore branch must be exercised"
            );
        }
        if range.clone().any(|index| index % 32 == 8) {
            assert!(
                counts.boundary_toplevel_region_recovery > 0,
                "boundary toplevel held empty-region recovery branch must be exercised"
            );
        }
        if range.clone().any(|index| index % 32 == 24) {
            assert!(
                counts.boundary_idle_created > 0,
                "boundary idle notification creation branch must be exercised"
            );
            assert!(
                counts.boundary_idle_idled > 0,
                "boundary idle notification idled branch must be exercised"
            );
            assert!(
                counts.boundary_idle_recovery > 0,
                "boundary idle notification recovery branch must be exercised"
            );
            assert!(
                counts.boundary_idle_resumed > 0,
                "boundary idle notification resumed branch must be exercised"
            );
            assert!(
                counts.boundary_idle_destroyed > 0,
                "boundary idle notification destroy branch must be exercised"
            );
        }
        if range.clone().any(|index| index % 64 == 24) {
            assert!(
                counts.boundary_idle_input_variant > 0,
                "boundary v2 get_input_idle_notification branch must be exercised"
            );
        }
    }
    drop(idle);
    drop(scut);
    drop(sc);
    drop(mapc);
    drop(ft);
    drop(win_a);
    drop(win_b);
    adapter.disconnect();
    sess.quit();
    court.trend.merge(trend.finish("boundary_shell_protocols"));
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
    out.push_str(&format!(
        "  \"boundary_counters_total\": {},\n",
        boundary_totals_to_json(courts)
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
                PrimitiveCourt::BoundaryShellProtocols => {
                    run_boundary_shell_protocols(range, &deadline, &mut courts[idx])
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
