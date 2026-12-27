//! Extended recovery court (three independent 100,000-recovery suites).
//!
//! Invoked only through `./lab/run faults-extended ...`; the test is `#[ignore]`
//! so the routine `./lab/run test` suite stays fast.
//!
//! Suites (`PIKES_COURT_SUITE` / `--suite`):
//! - `headless` (default, compatibility): the original unmanaged seven courts
//!   (100,000 recoveries) over copy/arena headless SHM transport.
//! - `wm`: seven WM-enabled adversarial courts (100,000 recoveries) exercising
//!   the M1.2/D42 tiled scene, workspace/focus/swap, hidden retention, retired
//!   arena reuse, atomic transaction saturation/backpressure, output
//!   establishment failures and mixed transitions on real Wayland clients.
//! - `integrated`: seven integrated new-path courts (100,000 recoveries)
//!   covering fail-closed session lock cycles and authenticated takeover, the
//!   presenter failure-rate/fallback policy and authority supervision,
//!   layer-shell panel stacking/exclusive zones/theme, trusted input-source
//!   handshake/replacement/isolation, native Omarchy adapter state/commands,
//!   and mixed adversarial combinations of the new paths (D57).
//! - `all`: run both legacy suites for the same shard partition (200,000
//!   recoveries); the integrated suite is selected explicitly with
//!   `--suite integrated`.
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
//!   directory) as `faults-extended-shard-<S>-of-<N>.json` (headless, legacy
//!   name), `faults-extended-wm-shard-<S>-of-<N>.json`,
//!   `faults-extended-integrated-shard-<S>-of-<N>.json` or
//!   `faults-extended-all-shard-<S>-of-<N>.json`.
//!
//! All statuses are honest: PASS means the full requested shard count completed
//! with every invariant checked. Both suites are headless software-worker
//! SHM/arena courts (the WM suite uses the opt-in `--wm` authority mode); they
//! are not GPU, DRM or physical-presentation evidence.

mod common;

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::Write;
use std::net::Shutdown;
use std::ops::Range;
use std::os::fd::AsFd;
use std::os::unix::fs::FileExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use common::{
    expected_empty_output, expected_output, expected_solid_scene, fixture_pixels,
    parse_layer_layout, parse_usable_area, parse_wm_layout, solid_pixels, wait_until,
    FixtureClient, FixtureLayer, LayerFixtureClient, LockFixtureClient, PipelinedClient,
    SessionProc, SolidLayer, SolidPipelinedClient, WmFixtureClient, WmLayoutEntry, FIXTURE_HEIGHT,
    FIXTURE_STRIDE, FIXTURE_WIDTH,
};
use pikes::core::presenter::{FallbackReason, PresenterFallback, PresenterMode, PresenterOutcome};
use pikes::core::theme::{parse_omarchy_colors, rgb_to_xrgb_bytes, xrgb_bytes_to_hex};
use pikes::core::{FailureReason, OUTPUT_WIDTH};
use pikes::output::OutputHeader;
use rustix::event::{poll, PollFd, PollFlags, Timespec};
use rustix::process::{kill_process, Pid, Signal};
use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::{
    wl_buffer, wl_callback, wl_compositor, wl_registry, wl_shm, wl_shm_pool, wl_surface,
};
use wayland_client::{delegate_noop, Connection, Dispatch, EventQueue, QueueHandle};
use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base};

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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum IntegratedCourt {
    LockCycles,
    LockLossTakeover,
    FallbackPolicy,
    LayerPanel,
    InputSource,
    OmarchyAdapter,
    MixedAdversarial,
}

impl IntegratedCourt {
    const ALL: [IntegratedCourt; 7] = [
        IntegratedCourt::LockCycles,
        IntegratedCourt::LockLossTakeover,
        IntegratedCourt::FallbackPolicy,
        IntegratedCourt::LayerPanel,
        IntegratedCourt::InputSource,
        IntegratedCourt::OmarchyAdapter,
        IntegratedCourt::MixedAdversarial,
    ];

    fn name(self) -> &'static str {
        match self {
            IntegratedCourt::LockCycles => "integrated_lock_cycles",
            IntegratedCourt::LockLossTakeover => "integrated_lock_loss_takeover",
            IntegratedCourt::FallbackPolicy => "integrated_fallback_policy",
            IntegratedCourt::LayerPanel => "integrated_layer_panel",
            IntegratedCourt::InputSource => "integrated_input_source",
            IntegratedCourt::OmarchyAdapter => "integrated_omarchy_adapter",
            IntegratedCourt::MixedAdversarial => "integrated_mixed_adversarial",
        }
    }

    fn total(self) -> u64 {
        match self {
            IntegratedCourt::LockCycles => 15_000,
            IntegratedCourt::LockLossTakeover => 10_000,
            IntegratedCourt::FallbackPolicy => 15_000,
            IntegratedCourt::LayerPanel => 15_000,
            IntegratedCourt::InputSource => 15_000,
            IntegratedCourt::OmarchyAdapter => 10_000,
            IntegratedCourt::MixedAdversarial => 20_000,
        }
    }

    fn id(self) -> u64 {
        match self {
            IntegratedCourt::LockCycles => 21,
            IntegratedCourt::LockLossTakeover => 22,
            IntegratedCourt::FallbackPolicy => 23,
            IntegratedCourt::LayerPanel => 24,
            IntegratedCourt::InputSource => 25,
            IntegratedCourt::OmarchyAdapter => 26,
            IntegratedCourt::MixedAdversarial => 27,
        }
    }
}

fn seed_for_integrated(court: IntegratedCourt, global_index: u64) -> u64 {
    seed_for_id(court.id(), global_index)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Suite {
    Headless,
    Wm,
    Integrated,
    All,
}

impl Suite {
    fn parse(raw: &str) -> Self {
        match raw {
            "headless" => Suite::Headless,
            "wm" => Suite::Wm,
            "integrated" => Suite::Integrated,
            "all" => Suite::All,
            other => panic!("PIKES_COURT_SUITE must be headless|wm|integrated|all, got {other:?}"),
        }
    }

    fn name(self) -> &'static str {
        match self {
            Suite::Headless => "headless",
            Suite::Wm => "wm",
            Suite::Integrated => "integrated",
            Suite::All => "all",
        }
    }

    fn runs_headless(self) -> bool {
        matches!(self, Suite::Headless | Suite::All)
    }

    fn runs_wm(self) -> bool {
        matches!(self, Suite::Wm | Suite::All)
    }

    fn runs_integrated(self) -> bool {
        matches!(self, Suite::Integrated)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WmCourt {
    StaticTiled,
    ContinuousSwitch,
    MultiTiled,
    RetiredArenaHidden,
    TransactionBackpressure,
    OutputFaultSwitch,
    MixedAdversarial,
}

impl WmCourt {
    const ALL: [WmCourt; 7] = [
        WmCourt::StaticTiled,
        WmCourt::ContinuousSwitch,
        WmCourt::MultiTiled,
        WmCourt::RetiredArenaHidden,
        WmCourt::TransactionBackpressure,
        WmCourt::OutputFaultSwitch,
        WmCourt::MixedAdversarial,
    ];

    fn name(self) -> &'static str {
        match self {
            WmCourt::StaticTiled => "wm_static_tiled",
            WmCourt::ContinuousSwitch => "wm_continuous_switch",
            WmCourt::MultiTiled => "wm_multi_tiled",
            WmCourt::RetiredArenaHidden => "wm_retired_arena_hidden",
            WmCourt::TransactionBackpressure => "wm_transaction_backpressure",
            WmCourt::OutputFaultSwitch => "wm_output_fault_switch",
            WmCourt::MixedAdversarial => "wm_mixed_adversarial",
        }
    }

    fn total(self) -> u64 {
        match self {
            WmCourt::StaticTiled => 20_000,
            WmCourt::ContinuousSwitch => 20_000,
            WmCourt::MultiTiled => 20_000,
            WmCourt::RetiredArenaHidden => 10_000,
            WmCourt::TransactionBackpressure => 10_000,
            WmCourt::OutputFaultSwitch => 10_000,
            WmCourt::MixedAdversarial => 10_000,
        }
    }

    fn id(self) -> u64 {
        match self {
            WmCourt::StaticTiled => 11,
            WmCourt::ContinuousSwitch => 12,
            WmCourt::MultiTiled => 13,
            WmCourt::RetiredArenaHidden => 14,
            WmCourt::TransactionBackpressure => 15,
            WmCourt::OutputFaultSwitch => 16,
            WmCourt::MixedAdversarial => 17,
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

fn seed_for_id(court_id: u64, global_index: u64) -> u64 {
    mix64(
        BASE_SEED
            ^ court_id
                .wrapping_mul(0xD1B5_4A32_D192_ED03)
                .wrapping_add(global_index.wrapping_mul(0x9E37_79B9_7F4A_7C15)),
    )
}

fn seed_for(court: Court, global_index: u64) -> u64 {
    seed_for_id(court.id(), global_index)
}

fn seed_for_wm(court: WmCourt, global_index: u64) -> u64 {
    seed_for_id(court.id(), global_index)
}

struct ShardConfig {
    suite: Suite,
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
        let suite = Suite::parse(
            &std::env::var("PIKES_COURT_SUITE").unwrap_or_else(|_| "headless".to_string()),
        );
        let receipt_dir = std::env::var_os("PIKES_ARTIFACT_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        Self {
            suite,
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
    hidden_commits: u64,
    wm_commands: u64,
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
        self.hidden_commits += other.hidden_commits;
        self.wm_commands += other.wm_commands;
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
    hidden_commits: u64,
    wm_commands: u64,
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
        self.hidden_commits += other.hidden_commits;
        self.wm_commands += other.wm_commands;
    }
}

#[derive(Clone, Copy, Default)]
struct WmCounts {
    workspace_switches: u64,
    focus_commands: u64,
    swap_commands: u64,
    pending_window_kills: u64,
    hidden_commits: u64,
    hidden_isolated_checks: u64,
    configure_cases: u64,
    configure_invalid_cases: u64,
    mixed_frame_checks: u64,
    layout_checks: u64,
    tx_accepted_observed: u64,
    tx_deferred_observed: u64,
    tx_coalesced_observed: u64,
    hidden_commits_observed: u64,
    wm_commands_observed: u64,
    coalesced_scene_observed: u64,
}

impl WmCounts {
    fn merge(&mut self, other: &WmCounts) {
        self.workspace_switches += other.workspace_switches;
        self.focus_commands += other.focus_commands;
        self.swap_commands += other.swap_commands;
        self.pending_window_kills += other.pending_window_kills;
        self.hidden_commits += other.hidden_commits;
        self.hidden_isolated_checks += other.hidden_isolated_checks;
        self.configure_cases += other.configure_cases;
        self.configure_invalid_cases += other.configure_invalid_cases;
        self.mixed_frame_checks += other.mixed_frame_checks;
        self.layout_checks += other.layout_checks;
        self.tx_accepted_observed += other.tx_accepted_observed;
        self.tx_deferred_observed += other.tx_deferred_observed;
        self.tx_coalesced_observed += other.tx_coalesced_observed;
        self.hidden_commits_observed += other.hidden_commits_observed;
        self.wm_commands_observed += other.wm_commands_observed;
        self.coalesced_scene_observed += other.coalesced_scene_observed;
    }
}

#[derive(Clone, Copy, Default)]
struct IntegratedCounts {
    // Expected status-backed counters (verified against status deltas).
    lock_unlocks: u64,
    lock_takeovers: u64,
    lock_takeover_authorized: u64,
    lock_takeover_rejected_auth: u64,
    lock_takeover_challenges: u64,
    lock_rejected_requests: u64,
    lock_rejected_unauthorized: u64,
    lock_surface_commits: u64,
    input_source_accepted: u64,
    input_source_rejected: u64,
    input_source_disconnects: u64,
    input_source_events: u64,
    presenter_failures: u64,
    // New-path hit counters.
    lock_cycles: u64,
    lock_loss_cycles: u64,
    lock_worker_kills_idle: u64,
    lock_worker_kills_active: u64,
    lock_stale_duplicate_injections: u64,
    lock_forbidden_frames: u64,
    lock_loss_events: u64,
    lock_takeover_attempts: u64,
    lock_takeover_rejections: u64,
    lock_takeover_successes: u64,
    lock_unauthorized_rejections: u64,
    lock_auth_rejections: u64,
    lock_second_lock_rejections: u64,
    lock_input_isolated_checks: u64,
    fallback_policy_cases: u64,
    fallback_policy_triggers: u64,
    fallback_policy_rate_triggers: u64,
    fallback_policy_consecutive_triggers: u64,
    fallback_policy_startup_triggers: u64,
    fallback_policy_slow_checks: u64,
    fallback_policy_no_flap_checks: u64,
    fallback_authority_recoveries: u64,
    fallback_authority_locked_recoveries: u64,
    fallback_real_accelerated_scenarios: u64,
    fallback_real_accelerated_fallbacks: u64,
    fallback_real_accelerated_no_flap: u64,
    layer_maps: u64,
    layer_zone_changes: u64,
    layer_theme_checks: u64,
    layer_hidden_checks: u64,
    layer_unmap_remaps: u64,
    layer_stacking_checks: u64,
    layer_recovery_checks: u64,
    layer_saturation_checks: u64,
    layer_forbidden_frames: u64,
    input_source_attaches: u64,
    input_source_replacements: u64,
    input_source_rejections_hit: u64,
    input_source_detaches_hit: u64,
    input_source_pending_checks: u64,
    input_source_handshake_checks: u64,
    input_source_worker_kills: u64,
    input_source_locked_checks: u64,
    input_source_held_releases: u64,
    input_source_policy_checks: u64,
    omarchy_observations: u64,
    omarchy_commands: u64,
    omarchy_commands_locked_rejected: u64,
    omarchy_workspace_updates: u64,
    omarchy_focus_updates: u64,
    omarchy_window_updates: u64,
    omarchy_theme_checks: u64,
    omarchy_locked_checks: u64,
    omarchy_recovery_checks: u64,
    mixed_workspace_switches: u64,
    mixed_focus_swaps: u64,
    mixed_hidden_events: u64,
    mixed_configure_invalid: u64,
    mixed_lock_cycles: u64,
    mixed_layer_transitions: u64,
    mixed_client_churn: u64,
    mixed_saturation_checks: u64,
    mixed_saturation_deferrals: u64,
    mixed_saturation_coalesced: u64,
    mixed_worker_kills: u64,
    mixed_boundary_kills: u64,
    mixed_output_faults: u64,
    mixed_input_events: u64,
    mixed_frame_checks: u64,
    mixed_forbidden_frames: u64,
    mixed_stale_duplicate_rejections: u64,
    mixed_configure_valid: u64,
    mixed_remaps: u64,
}

impl IntegratedCounts {
    fn merge(&mut self, other: &IntegratedCounts) {
        macro_rules! merge_fields {
            ($($field:ident),* $(,)?) => {
                $(self.$field += other.$field;)*
            };
        }
        merge_fields!(
            lock_unlocks,
            lock_takeovers,
            lock_takeover_authorized,
            lock_takeover_rejected_auth,
            lock_takeover_challenges,
            lock_rejected_requests,
            lock_rejected_unauthorized,
            lock_surface_commits,
            input_source_accepted,
            input_source_rejected,
            input_source_disconnects,
            input_source_events,
            presenter_failures,
            lock_cycles,
            lock_loss_cycles,
            lock_worker_kills_idle,
            lock_worker_kills_active,
            lock_stale_duplicate_injections,
            lock_forbidden_frames,
            lock_loss_events,
            lock_takeover_attempts,
            lock_takeover_rejections,
            lock_takeover_successes,
            lock_unauthorized_rejections,
            lock_auth_rejections,
            lock_second_lock_rejections,
            lock_input_isolated_checks,
            fallback_policy_cases,
            fallback_policy_triggers,
            fallback_policy_rate_triggers,
            fallback_policy_consecutive_triggers,
            fallback_policy_startup_triggers,
            fallback_policy_slow_checks,
            fallback_policy_no_flap_checks,
            fallback_authority_recoveries,
            fallback_authority_locked_recoveries,
            fallback_real_accelerated_scenarios,
            fallback_real_accelerated_fallbacks,
            fallback_real_accelerated_no_flap,
            layer_maps,
            layer_zone_changes,
            layer_theme_checks,
            layer_hidden_checks,
            layer_unmap_remaps,
            layer_stacking_checks,
            layer_recovery_checks,
            layer_saturation_checks,
            layer_forbidden_frames,
            input_source_attaches,
            input_source_replacements,
            input_source_rejections_hit,
            input_source_detaches_hit,
            input_source_pending_checks,
            input_source_handshake_checks,
            input_source_worker_kills,
            input_source_locked_checks,
            input_source_held_releases,
            input_source_policy_checks,
            omarchy_observations,
            omarchy_commands,
            omarchy_commands_locked_rejected,
            omarchy_workspace_updates,
            omarchy_focus_updates,
            omarchy_window_updates,
            omarchy_theme_checks,
            omarchy_locked_checks,
            omarchy_recovery_checks,
            mixed_workspace_switches,
            mixed_focus_swaps,
            mixed_hidden_events,
            mixed_configure_invalid,
            mixed_lock_cycles,
            mixed_layer_transitions,
            mixed_client_churn,
            mixed_saturation_checks,
            mixed_saturation_deferrals,
            mixed_saturation_coalesced,
            mixed_worker_kills,
            mixed_boundary_kills,
            mixed_output_faults,
            mixed_input_events,
            mixed_frame_checks,
            mixed_forbidden_frames,
            mixed_stale_duplicate_rejections,
            mixed_configure_valid,
            mixed_remaps,
        );
    }

    fn forbidden_frames(&self) -> u64 {
        self.lock_forbidden_frames + self.layer_forbidden_frames + self.mixed_forbidden_frames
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
    wm: WmCounts,
    integrated: IntegratedCounts,
    wall_ms: u128,
}

impl CourtStats {
    fn new(court: Court, expected: u64) -> Self {
        Self::new_named(court.name(), expected)
    }

    fn new_wm(court: WmCourt, expected: u64) -> Self {
        Self::new_named(court.name(), expected)
    }

    fn new_integrated(court: IntegratedCourt, expected: u64) -> Self {
        Self::new_named(court.name(), expected)
    }

    fn new_named(name: &'static str, expected: u64) -> Self {
        Self {
            name,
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
            wm: WmCounts::default(),
            integrated: IntegratedCounts::default(),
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
        wm_session: &WmCounts,
    ) {
        self.sessions += 1;
        self.counts.merge(&counts);
        self.observed.merge(&observed);
        self.trend.merge(&trend);
        self.arena_quarantine_reclaims += arena_deltas.quarantine_reclaims;
        self.arena_direct_reclaims += arena_deltas.direct_reclaims;
        self.arena_reuses += arena_deltas.reuses;
        self.arena_allocations += arena_deltas.allocations;
        self.wm.merge(wm_session);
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
        hidden_commits: delta(before, after, "hidden_commits"),
        wm_commands: delta(before, after, "wm_commands"),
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
        ("hidden_commits", counts.hidden_commits, obs.hidden_commits),
        ("wm_commands", counts.wm_commands, obs.wm_commands),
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
    let wm_session = WmCounts {
        tx_accepted_observed: delta(baseline, final_status, "wm_tx_accepted"),
        tx_deferred_observed: delta(baseline, final_status, "wm_tx_deferred"),
        tx_coalesced_observed: delta(baseline, final_status, "wm_tx_coalesced"),
        hidden_commits_observed: delta(baseline, final_status, "hidden_commits"),
        wm_commands_observed: delta(baseline, final_status, "wm_commands"),
        coalesced_scene_observed: delta(baseline, final_status, "scene_coalesced"),
        ..WmCounts::default()
    };
    court.merge_session(counts, obs, summary, &arena_deltas, &wm_session);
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

fn wm_wait_callback_once(client: &mut WmFixtureClient, seq: u64, what: &str) {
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
// WM-enabled extended suite (100,000 recoveries on the M1.2/D42 paths).
// ---------------------------------------------------------------------------

const WM_W: u32 = FIXTURE_WIDTH;
const WM_H: u32 = FIXTURE_HEIGHT;
const WM_KEY_1: u32 = 2;
const WM_KEY_2: u32 = 3;
const WM_KEY_3: u32 = 4;
const WM_KEY_X: u32 = 45;
const WM_KEY_H: u32 = 35;
const WM_KEY_L: u32 = 38;
const WM_MOD_ALT: u32 = 8;
const WM_MOD_ALT_SHIFT: u32 = 9;
const WM_BACKGROUND: [u8; 4] = [0x20, 0x18, 0x10, 0xFF];
const WM_RETIRED_ARENA_BYTES: u64 = 6 * ARENA_SLOT_BYTES;
const WM_BACKPRESSURE_ATTEMPTS: usize = 66; // > MAX_IN_FLIGHT (64)

fn wm_fresh_color(mut color: [u8; 4], previous: Option<[u8; 4]>) -> [u8; 4] {
    color[3] = 0xFF;
    while Some(color) == previous || color == WM_BACKGROUND {
        color[0] = color[0].wrapping_add(0x35);
        color[1] ^= 0x29;
        color[2] = color[2].wrapping_add(0x47);
    }
    color
}

fn wm_seeded_color(seed: u64, previous: Option<[u8; 4]>) -> [u8; 4] {
    let v = mix64(seed);
    wm_fresh_color(
        [
            (v & 0xFF) as u8,
            ((v >> 8) & 0xFF) as u8,
            ((v >> 16) & 0xFF) as u8,
            0xFF,
        ],
        previous,
    )
}

fn wm_junk_color(color: [u8; 4]) -> [u8; 4] {
    wm_fresh_color(
        [color[0] ^ 0xAA, color[1] ^ 0x55, color[2] ^ 0x33, 0xFF],
        Some(color),
    )
}

#[derive(Clone)]
enum WmNode {
    Leaf(usize),
    Split {
        split_top: bool,
        first: Box<WmNode>,
        second: Box<WmNode>,
    },
}

impl WmNode {
    fn contains(&self, id: usize) -> bool {
        match self {
            Self::Leaf(k) => *k == id,
            Self::Split { first, second, .. } => first.contains(id) || second.contains(id),
        }
    }

    fn first_leaf(&self) -> Option<usize> {
        match self {
            Self::Leaf(k) => Some(*k),
            Self::Split { first, .. } => first.first_leaf(),
        }
    }

    fn leaf_box(&self, id: usize, x: f64, y: f64, w: f64, h: f64) -> Option<(f64, f64, f64, f64)> {
        match self {
            Self::Leaf(k) => (*k == id).then_some((x, y, w, h)),
            Self::Split {
                split_top,
                first,
                second,
            } => {
                if *split_top {
                    first
                        .leaf_box(id, x, y, w, h / 2.0)
                        .or_else(|| second.leaf_box(id, x, y + h / 2.0, w, h - h / 2.0))
                } else {
                    first
                        .leaf_box(id, x, y, w / 2.0, h)
                        .or_else(|| second.leaf_box(id, x + w / 2.0, y, w - w / 2.0, h))
                }
            }
        }
    }

    fn layout(&self, x: f64, y: f64, w: f64, h: f64, out: &mut Vec<(usize, i32, i32, u32, u32)>) {
        match self {
            Self::Leaf(k) => {
                let x0 = x.round() as i32;
                let y0 = y.round() as i32;
                let x1 = (x + w).round() as i32;
                let y1 = (y + h).round() as i32;
                out.push((*k, x0, y0, (x1 - x0).max(0) as u32, (y1 - y0).max(0) as u32));
            }
            Self::Split {
                split_top,
                first,
                second,
            } => {
                if *split_top {
                    first.layout(x, y, w, h / 2.0, out);
                    second.layout(x, y + h / 2.0, w, h - h / 2.0, out);
                } else {
                    first.layout(x, y, w / 2.0, h, out);
                    second.layout(x + w / 2.0, y, w - w / 2.0, h, out);
                }
            }
        }
    }

    fn insert_at(self, anchor: usize, id: usize, split_top: bool) -> Self {
        match self {
            Self::Leaf(k) if k == anchor => Self::Split {
                split_top,
                first: Box::new(Self::Leaf(k)),
                second: Box::new(Self::Leaf(id)),
            },
            Self::Split {
                split_top: st,
                first,
                second,
            } => {
                if first.contains(anchor) {
                    Self::Split {
                        split_top: st,
                        first: Box::new(first.insert_at(anchor, id, split_top)),
                        second,
                    }
                } else if second.contains(anchor) {
                    Self::Split {
                        split_top: st,
                        first,
                        second: Box::new(second.insert_at(anchor, id, split_top)),
                    }
                } else {
                    Self::Split {
                        split_top: st,
                        first,
                        second,
                    }
                }
            }
            other => other,
        }
    }

    fn remove_leaf(self, id: usize) -> (Option<Self>, bool) {
        match self {
            Self::Leaf(k) => {
                if k == id {
                    (None, true)
                } else {
                    (Some(Self::Leaf(k)), false)
                }
            }
            Self::Split {
                split_top,
                first,
                second,
            } => {
                let (new_first, hit) = first.remove_leaf(id);
                if hit {
                    return match new_first {
                        Some(f) => (
                            Some(Self::Split {
                                split_top,
                                first: Box::new(f),
                                second,
                            }),
                            true,
                        ),
                        None => (Some(*second), true),
                    };
                }
                let Some(first) = new_first else {
                    return (None, false);
                };
                let (new_second, hit2) = second.remove_leaf(id);
                if hit2 {
                    return match new_second {
                        Some(s) => (
                            Some(Self::Split {
                                split_top,
                                first: Box::new(first),
                                second: Box::new(s),
                            }),
                            true,
                        ),
                        None => (Some(first), true),
                    };
                }
                let Some(second) = new_second else {
                    return (None, false);
                };
                (
                    Some(Self::Split {
                        split_top,
                        first: Box::new(first),
                        second: Box::new(second),
                    }),
                    false,
                )
            }
        }
    }

    fn swap_leaves(self, a: usize, b: usize) -> Self {
        match self {
            Self::Leaf(k) => Self::Leaf(if k == a {
                b
            } else if k == b {
                a
            } else {
                k
            }),
            Self::Split {
                split_top,
                first,
                second,
            } => Self::Split {
                split_top,
                first: Box::new(first.swap_leaves(a, b)),
                second: Box::new(second.swap_leaves(a, b)),
            },
        }
    }
}

#[derive(Clone)]
struct WmTestModel {
    current: usize,
    order: [Vec<usize>; 2],
    trees: [Option<WmNode>; 2],
    focus: [Option<usize>; 2],
    colors: Vec<[u8; 4]>,
    keys: Vec<String>,
}

impl WmTestModel {
    fn new(colors: Vec<[u8; 4]>) -> Self {
        let n = colors.len();
        Self {
            current: 0,
            order: [Vec::new(), Vec::new()],
            trees: [None, None],
            focus: [None, None],
            colors,
            keys: vec![String::new(); n],
        }
    }

    fn window_count(&self) -> usize {
        self.order[0].len() + self.order[1].len()
    }

    fn map(&mut self, id: usize) {
        let ws = self.current;
        assert!(!self.order[ws].contains(&id));
        let hint = self.focus[ws];
        let Some(tree) = self.trees[ws].take() else {
            self.trees[ws] = Some(WmNode::Leaf(id));
            self.order[ws].push(id);
            self.focus[ws] = Some(id);
            self.keys[id].clear();
            return;
        };
        let anchor = hint
            .filter(|k| tree.contains(*k))
            .or_else(|| {
                self.order[ws]
                    .iter()
                    .rev()
                    .copied()
                    .find(|k| tree.contains(*k))
            })
            .or_else(|| tree.first_leaf())
            .expect("non-empty tree leaf");
        let split_top = tree
            .leaf_box(anchor, 0.0, 0.0, OUTPUT_WIDTH as f64, 240.0)
            .is_some_and(|(_, _, w, h)| w <= h);
        self.trees[ws] = Some(tree.insert_at(anchor, id, split_top));
        self.order[ws].push(id);
        self.focus[ws] = Some(id);
        self.keys[id].clear();
    }

    fn remove(&mut self, id: usize) -> bool {
        for ws in 0..2 {
            let Some(index) = self.order[ws].iter().position(|w| *w == id) else {
                continue;
            };
            self.order[ws].remove(index);
            if let Some(tree) = self.trees[ws].take() {
                self.trees[ws] = tree.remove_leaf(id).0;
            }
            if self.focus[ws] == Some(id) {
                self.focus[ws] = if self.order[ws].is_empty() {
                    None
                } else {
                    Some(self.order[ws][index.min(self.order[ws].len() - 1)])
                };
            } else if self.focus[ws].is_some_and(|f| !self.order[ws].contains(&f)) {
                self.focus[ws] = self.order[ws].last().copied();
            }
            return true;
        }
        false
    }

    fn switch(&mut self, ws: usize) {
        assert!(ws < 2);
        if ws == self.current {
            return;
        }
        self.current = ws;
        if self.focus[ws].is_none_or(|f| !self.order[ws].contains(&f)) {
            self.focus[ws] = self.order[ws].last().copied();
        }
    }

    fn focus_step(&mut self, previous: bool) {
        let ws = self.current;
        let n = self.order[ws].len();
        if n == 0 {
            return;
        }
        let index = self.focus[ws]
            .and_then(|f| self.order[ws].iter().position(|w| *w == f))
            .unwrap_or(if previous { n - 1 } else { 0 });
        let next = if previous {
            (index + n - 1) % n
        } else {
            (index + 1) % n
        };
        self.focus[ws] = Some(self.order[ws][next]);
    }

    fn swap_step(&mut self, previous: bool) {
        let ws = self.current;
        let n = self.order[ws].len();
        if n < 2 {
            return;
        }
        let focused = self.focus[ws].expect("swap requires focused window");
        let index = self.order[ws].iter().position(|w| *w == focused).unwrap();
        let neighbor = if previous {
            (index + n - 1) % n
        } else {
            (index + 1) % n
        };
        let other = self.order[ws][neighbor];
        self.order[ws].swap(index, neighbor);
        if let Some(tree) = self.trees[ws].take() {
            self.trees[ws] = Some(tree.swap_leaves(focused, other));
        }
        self.focus[ws] = Some(focused);
    }

    fn geometry(&self, ws: usize, id: usize) -> (i32, i32, u32, u32) {
        let Some(tree) = self.trees[ws].as_ref() else {
            return (0, 0, 0, 0);
        };
        let mut out = Vec::new();
        tree.layout(0.0, 0.0, OUTPUT_WIDTH as f64, 240.0, &mut out);
        out.into_iter()
            .find_map(|(k, x, y, w, h)| (k == id).then_some((x, y, w, h)))
            .unwrap_or((0, 0, 0, 0))
    }

    fn expected_ws(&self, ws: usize) -> Vec<u8> {
        let mut layers = Vec::with_capacity(self.order[ws].len());
        for id in &self.order[ws] {
            let (x, y, tile_w, tile_h) = self.geometry(ws, *id);
            layers.push(SolidLayer {
                x,
                y,
                tile_w,
                tile_h,
                src_w: WM_W,
                src_h: WM_H,
                color: self.colors[*id],
            });
        }
        expected_solid_scene(&layers)
    }

    fn expected(&self) -> Vec<u8> {
        self.expected_ws(self.current)
    }

    fn focused_key(&self) -> String {
        self.focus[self.current]
            .map(|id| self.keys[id].clone())
            .unwrap_or_else(|| "-".to_string())
    }
}

fn wm_capture_keys(model: &mut WmTestModel, status: &BTreeMap<String, String>) {
    let layout = parse_wm_layout(status).expect("parse wm_layout for key capture");
    let mut index = 0usize;
    for ws in 0..2 {
        for id in &model.order[ws] {
            let entry = layout
                .get(index)
                .unwrap_or_else(|| panic!("layout missing window {id}: {layout:?}"));
            model.keys[*id] = entry.key();
            index += 1;
        }
    }
    assert_eq!(index, layout.len(), "unexpected extra layout entries");
}

fn wm_layout_error(model: &WmTestModel, st: &BTreeMap<String, String>) -> Option<String> {
    if field(st, "wm_enabled") != "1" || field(st, "workspace_count") != "10" {
        return Some(format!("wm_enabled/workspace_count unexpected: {st:?}"));
    }
    let Ok(layout) = parse_wm_layout(st) else {
        return Some("wm_layout parse error".to_string());
    };
    if layout.len() != model.window_count() {
        return Some(format!(
            "layout len {} != model {}",
            layout.len(),
            model.window_count()
        ));
    }
    if field_u64(st, "wm_windows") != model.window_count() as u64 {
        return Some(format!("wm_windows {} != model", field(st, "wm_windows")));
    }
    let visible_count = model.order[model.current].len();
    if field_u64(st, "wm_visible") != visible_count as u64 {
        return Some(format!(
            "wm_visible {} != {visible_count}",
            field(st, "wm_visible")
        ));
    }
    if field_u64(st, "workspace") != (model.current + 1) as u64 {
        return Some(format!(
            "workspace {} != {}",
            field(st, "workspace"),
            model.current + 1
        ));
    }
    let focus_key = model.focused_key();
    if !focus_key.is_empty() {
        if field(st, "wm_focus") != focus_key {
            return Some(format!("wm_focus {} != {focus_key}", field(st, "wm_focus")));
        }
        let expected_keyboard = if visible_count == 0 { "-" } else { &focus_key };
        if field(st, "keyboard_focus") != expected_keyboard {
            return Some(format!(
                "keyboard_focus {} != {expected_keyboard}",
                field(st, "keyboard_focus")
            ));
        }
    } else if model.focus[model.current].is_none()
        && (field(st, "wm_focus") != "-" || field(st, "keyboard_focus") != "-")
    {
        return Some(format!(
            "empty workspace focus expected '-' got wm_focus={} keyboard_focus={}",
            field(st, "wm_focus"),
            field(st, "keyboard_focus")
        ));
    }
    let mut index = 0usize;
    for ws in 0..2 {
        for id in &model.order[ws] {
            let entry: &WmLayoutEntry = &layout[index];
            index += 1;
            let (x, y, tile_w, tile_h) = model.geometry(ws, *id);
            let focused = model.focus[ws] == Some(*id);
            let visible = ws == model.current;
            let expected = format!(
                "ws={} x={x} y={y} tile={tile_w}x{tile_h} src={WM_W}x{WM_H} focused={focused} visible={visible}",
                ws + 1
            );
            let got = format!(
                "ws={} x={} y={} tile={}x{} src={}x{} focused={} visible={} key={}",
                entry.workspace,
                entry.x,
                entry.y,
                entry.tile_w,
                entry.tile_h,
                entry.src_w,
                entry.src_h,
                entry.focused,
                entry.visible,
                entry.key()
            );
            if entry.workspace != ws + 1
                || entry.x != x
                || entry.y != y
                || entry.tile_w != tile_w
                || entry.tile_h != tile_h
                || entry.src_w != WM_W
                || entry.src_h != WM_H
                || entry.focused != focused
                || entry.visible != visible
            {
                return Some(format!(
                    "layout entry {index} expected [{expected}] got [{got}]"
                ));
            }
            if !model.keys[*id].is_empty() && entry.key() != model.keys[*id] {
                return Some(format!(
                    "layout key {} != model {}",
                    entry.key(),
                    model.keys[*id]
                ));
            }
            if visible
                && (entry.configured_w != tile_w
                    || entry.configured_h != tile_h
                    || entry.configured_active != focused)
            {
                return Some(format!(
                    "visible configure expected {tile_w}x{tile_h} active={focused} got {}x{} active={} (layer {id})",
                    entry.configured_w, entry.configured_h, entry.configured_active
                ));
            }
        }
    }
    None
}

fn wait_wm_layout(sess: &SessionProc, model: &WmTestModel, what: &str) -> BTreeMap<String, String> {
    let deadline = Instant::now() + T;
    loop {
        let st = sess.status();
        if let Some(err) = wm_layout_error(model, &st) {
            if Instant::now() >= deadline {
                panic!("timeout waiting for WM layout {what}: {err}; status={st:?}");
            }
            std::thread::sleep(POLL);
        } else {
            return st;
        }
    }
}

fn assert_wm_layout(model: &WmTestModel, st: &BTreeMap<String, String>, what: &str) {
    if let Some(err) = wm_layout_error(model, st) {
        panic!("{what}: WM layout invariant failed: {err}; status={st:?}");
    }
}

#[allow(clippy::too_many_arguments)]
fn assert_wm_quiet(
    model: &WmTestModel,
    st: &BTreeMap<String, String>,
    counts: &Counts,
    active: u64,
    conn_ids: &str,
    snapshots: u64,
    wm: &mut WmCounts,
    what: &str,
) {
    assert_stable_fields(st, counts, active, conn_ids, snapshots, what);
    assert_eq!(field(st, "phase"), "running", "{what}: phase");
    assert_eq!(field(st, "restoring"), "0", "{what}: restoring");
    assert_eq!(field(st, "wm_enabled"), "1", "{what}: wm_enabled");
    assert_eq!(
        field(st, "workspace_count"),
        "10",
        "{what}: workspace_count"
    );
    assert_eq!(field(st, "wm_tx_pending"), "0", "{what}: wm_tx_pending");
    assert_eq!(field(st, "scene_pending"), "0", "{what}: scene_pending");
    assert_eq!(
        field(st, "pending_scene_callbacks"),
        "0",
        "{what}: pending_scene_callbacks"
    );
    assert_eq!(
        field(st, "scene_generation"),
        field(st, "scene_acked_generation"),
        "{what}: scene generation not acknowledged"
    );
    assert_wm_layout(model, st, what);
    wm.layout_checks += 1;
    wm.configure_cases += model.order[model.current].len() as u64;
}

fn wait_wm_quiet(sess: &SessionProc, what: &str) -> BTreeMap<String, String> {
    fast_wait_status(sess, what, T, |s| {
        field(s, "phase") == "running"
            && field(s, "restoring") == "0"
            && field(s, "in_flight") == "0"
            && field(s, "pending_callbacks") == "0"
            && field(s, "pending_removes") == "0"
            && field(s, "wm_tx_pending") == "0"
            && field(s, "scene_pending") == "0"
            && field(s, "pending_scene_callbacks") == "0"
            && field(s, "scene_generation") == field(s, "scene_acked_generation")
            && field(s, "retired_workers") == "0"
    })
}

fn wm_synth_modifiers(sess: &SessionProc, depressed: u32) {
    let response = sess.ctl(&format!("synthetic-modifiers {depressed} 0 0 0"));
    assert!(
        response.starts_with("ok"),
        "synthetic-modifiers {depressed} failed: {response}"
    );
}

fn wm_shortcut(sess: &SessionProc, depressed: u32, keycode: u32, counts: &mut Counts) {
    wm_synth_modifiers(sess, depressed);
    let press = sess.ctl(&format!("synthetic-key {keycode} pressed"));
    assert!(
        press.starts_with("ok") && press.contains("consumed"),
        "bound key {keycode} press not consumed: {press}"
    );
    let release = sess.ctl(&format!("synthetic-key {keycode} released"));
    if !(release.starts_with("ok") && release.contains("consumed")) {
        let st = sess.status();
        panic!(
            "bound key {keycode} release not consumed: press={press} release={release} pending={} deferred={} coalesced={} accepted={} epoch={} phase={} inflight={} pending_cb={} committed={}",
            field(&st, "wm_tx_pending"),
            field(&st, "wm_tx_deferred"),
            field(&st, "wm_tx_coalesced"),
            field(&st, "wm_tx_accepted"),
            field(&st, "epoch"),
            field(&st, "phase"),
            field(&st, "in_flight"),
            field(&st, "pending_callbacks"),
            field(&st, "commits"),
        );
    }
    wm_synth_modifiers(sess, 0);
    counts.wm_commands += 1;
}

fn wm_switch_workspace(sess: &SessionProc, ws: usize, counts: &mut Counts) {
    let key = match ws {
        0 => WM_KEY_1,
        1 => WM_KEY_2,
        2 => WM_KEY_3,
        _ => panic!("unsupported workspace {ws}"),
    };
    wm_shortcut(sess, WM_MOD_ALT, key, counts);
}

fn wm_focus(sess: &SessionProc, next: bool, counts: &mut Counts) {
    wm_shortcut(
        sess,
        WM_MOD_ALT,
        if next { WM_KEY_L } else { WM_KEY_H },
        counts,
    );
}

fn wm_swap(sess: &SessionProc, next: bool, counts: &mut Counts) {
    wm_shortcut(
        sess,
        WM_MOD_ALT_SHIFT,
        if next { WM_KEY_L } else { WM_KEY_H },
        counts,
    );
}

#[derive(Clone, Copy, Default)]
struct WmOutputPos {
    epoch: u64,
    seq: u64,
}

/// Verify the output equals `expected`, flagging any newly published frame
/// that differs (a mixed or partial workspace frame) immediately. Worker
/// frame sequences restart per epoch, so identity is `(epoch, seq)`.
fn wm_verify_output(
    sess: &SessionProc,
    expect_epoch: Option<u64>,
    expected: &[u8],
    pos: &mut WmOutputPos,
    counts: &mut Counts,
    wm: &mut WmCounts,
    what: &str,
) -> OutputHeader {
    let deadline = Instant::now() + T;
    loop {
        if let Some((header, pixels)) = sess.read_output() {
            let epoch_ok = expect_epoch.is_none_or(|epoch| header.epoch == epoch);
            if epoch_ok && (header.epoch != pos.epoch || header.seq > pos.seq) {
                wm.mixed_frame_checks += 1;
                assert!(
                    pixels == expected,
                    "{what}: unexpected/mixed frame at seq {} epoch {} (len {})",
                    header.seq,
                    header.epoch,
                    pixels.len()
                );
                *pos = WmOutputPos {
                    epoch: header.epoch,
                    seq: header.seq,
                };
                if header.seq > 0 {
                    counts.pixel_checks += 1;
                    return header;
                }
            }
            if epoch_ok
                && header.epoch == pos.epoch
                && header.seq == pos.seq
                && header.seq > 0
                && pixels == expected
            {
                counts.pixel_checks += 1;
                return header;
            }
        }
        if Instant::now() >= deadline {
            let got = sess.read_output().map(|(h, _)| h);
            panic!(
                "timeout waiting for WM output {what}: expected epoch={expect_epoch:?} pos=({},{}) got={got:?}",
                pos.epoch, pos.seq
            );
        }
        std::thread::sleep(POLL);
    }
}

fn wm_visible_commit(
    _sess: &SessionProc,
    client: &mut WmFixtureClient,
    color: [u8; 4],
    counts: &mut Counts,
    what: &str,
) -> u64 {
    let before_release = client.released_count();
    let seq = client
        .commit_solid(color, WM_W, WM_H, T)
        .unwrap_or_else(|e| panic!("{what}: commit_solid failed: {e}"));
    assert_eq!(
        client.callback_count(seq),
        1,
        "{what}: callback count for seq {seq}"
    );
    assert_eq!(
        client.released_count(),
        before_release + 1,
        "{what}: release count after seq {seq}"
    );
    counts.commits += 1;
    counts.callbacks += 1;
    counts.releases += 1;
    seq
}

#[allow(clippy::too_many_arguments)]
fn wm_hidden_commit(
    sess: &SessionProc,
    client: &mut WmFixtureClient,
    model: &mut WmTestModel,
    id: usize,
    color: [u8; 4],
    pos: WmOutputPos,
    counts: &mut Counts,
    wm: &mut WmCounts,
    quiet: bool,
    what: &str,
) {
    assert!(
        !model.order[model.current].contains(&id),
        "{what}: hidden commit target window {id} is visible"
    );
    let before = if quiet {
        wait_wm_quiet(sess, &format!("{what} pre-hidden"))
    } else {
        sess.status()
    };
    let before_header = sess.read_output().expect("{what}: output").0;
    assert_eq!(before_header.seq, pos.seq, "{what}: baseline output seq");
    assert_eq!(
        before_header.epoch, pos.epoch,
        "{what}: baseline output epoch"
    );
    wm_visible_commit(sess, client, color, counts, what);
    client
        .overwrite_backing(wm_junk_color(color), WM_W, WM_H)
        .unwrap_or_else(|e| panic!("{what}: overwrite hidden backing: {e}"));
    counts.overwrites += 1;
    let after = if quiet {
        wait_wm_quiet(sess, &format!("{what} post-hidden"))
    } else {
        sess.status()
    };
    assert_wm_layout(model, &after, what);
    assert_eq!(
        field_u64(&after, "hidden_commits"),
        field_u64(&before, "hidden_commits") + 1,
        "{what}: hidden_commits delta"
    );
    assert_eq!(
        field(&after, "scene_generation"),
        field(&before, "scene_generation"),
        "{what}: hidden commit changed scene_generation"
    );
    assert_eq!(
        field(&after, "presented_seq"),
        field(&before, "presented_seq"),
        "{what}: hidden commit presented a frame"
    );
    assert_eq!(
        field(&after, "ipc_messages"),
        field(&before, "ipc_messages"),
        "{what}: hidden commit sent worker IPC"
    );
    assert_eq!(
        field(&after, "worker_pid"),
        field(&before, "worker_pid"),
        "{what}: hidden commit changed worker"
    );
    assert_eq!(
        field(&after, "workspace"),
        field(&before, "workspace"),
        "{what}: hidden commit changed workspace"
    );
    assert_eq!(
        field(&after, "wm_focus"),
        field(&before, "wm_focus"),
        "{what}: hidden commit changed focus"
    );
    assert_eq!(
        state_field(&after, "wm_layout"),
        state_field(&before, "wm_layout"),
        "{what}: hidden commit changed layout"
    );
    let out = sess.read_output().expect("{what}: post-hidden output");
    assert_eq!(
        out.0.seq, pos.seq,
        "{what}: hidden commit published output frame"
    );
    assert_eq!(
        out.0.epoch, pos.epoch,
        "{what}: hidden commit changed output epoch"
    );
    model.colors[id] = color;
    counts.hidden_commits += 1;
    wm.hidden_commits += 1;
    wm.hidden_isolated_checks += 1;
}

// ---------------------------------------------------------------------------
// WM Court 3: multi-client tiled updates with focus cycling, swaps and
// hidden-workspace commits.
// ---------------------------------------------------------------------------

fn run_wm_multi_court(range: Range<u64>, deadline: &Deadline, court: &mut CourtStats) {
    if range.is_empty() || deadline.expired() {
        return;
    }
    let len = range_len(&range);
    let mut sess = SessionProc::launch_wm_with_transport_and_timing(1000, 3000, "copy");
    wait_running_epoch(&sess, 1, "wm multi initial running");
    let baseline = sess.status();
    let mut counts = Counts::default();
    let mut wm = WmCounts::default();
    let mut pos = WmOutputPos::default();
    let colors = vec![
        wm_fresh_color([0x10, 0x20, 0x30, 0xFF], None),
        wm_fresh_color([0x40, 0x50, 0x60, 0xFF], None),
        wm_fresh_color([0x70, 0x80, 0x90, 0xFF], None),
        wm_fresh_color([0xA0, 0xB0, 0xC0, 0xFF], None),
    ];
    let mut model = WmTestModel::new(colors);
    let mut a = WmFixtureClient::connect(&sess.socket_path, true).expect("wm multi a");
    let mut b = WmFixtureClient::connect(&sess.socket_path, true).expect("wm multi b");
    let mut c = WmFixtureClient::connect(&sess.socket_path, true).expect("wm multi c");
    let mut d = WmFixtureClient::connect(&sess.socket_path, true).expect("wm multi d");
    counts.accepted_connections += 4;
    model.map(0);
    wm_visible_commit(
        &sess,
        &mut a,
        model.colors[0],
        &mut counts,
        "wm multi a map",
    );
    model.map(1);
    wm_visible_commit(
        &sess,
        &mut b,
        model.colors[1],
        &mut counts,
        "wm multi b map",
    );
    let st = wait_wm_layout(&sess, &model, "wm multi ws1 layout");
    wm_capture_keys(&mut model, &st);
    a.wait_toplevel_configure(160, 240, false, T)
        .expect("wm multi a tiled configure");
    b.wait_toplevel_configure(160, 240, true, T)
        .expect("wm multi b tiled configure");
    wm.configure_cases += 2;
    wm_switch_workspace(&sess, 1, &mut counts);
    model.switch(1);
    wm.workspace_switches += 1;
    let _ = wait_wm_layout(&sess, &model, "wm multi ws2 empty");
    model.map(2);
    wm_visible_commit(
        &sess,
        &mut c,
        model.colors[2],
        &mut counts,
        "wm multi c map",
    );
    model.map(3);
    wm_visible_commit(
        &sess,
        &mut d,
        model.colors[3],
        &mut counts,
        "wm multi d map",
    );
    let st = wait_wm_layout(&sess, &model, "wm multi ws2 layout");
    wm_capture_keys(&mut model, &st);
    wm_switch_workspace(&sess, 0, &mut counts);
    model.switch(0);
    wm.workspace_switches += 1;
    let _ = wait_wm_layout(&sess, &model, "wm multi back ws1");
    let expected_initial = model.expected();
    let initial = wm_verify_output(
        &sess,
        Some(1),
        &expected_initial,
        &mut pos,
        &mut counts,
        &mut wm,
        "wm multi initial output",
    );
    let quiet = wait_wm_quiet(&sess, "wm multi initial quiet");
    let conn_ids = field(&quiet, "active_connection_ids").to_string();
    assert_eq!(initial.epoch, 1);
    assert_wm_quiet(
        &model,
        &quiet,
        &counts,
        4,
        &conn_ids,
        4,
        &mut wm,
        "wm multi initial",
    );
    for (client, id) in [(&a, 0usize), (&b, 1), (&c, 2), (&d, 3)] {
        client
            .overwrite_backing(wm_junk_color(model.colors[id]), WM_W, WM_H)
            .expect("wm multi initial overwrite");
    }
    counts.overwrites += 4;
    let mut current_epoch = 1u64;
    let mut current_pid = field_u64(&baseline, "worker_pid") as u32;
    let mut trend = TrendCollector::new(len);

    for (ordinal, global_index) in range.enumerate() {
        if deadline.expired() {
            break;
        }
        let mut rng = SplitMix64(seed_for_wm(WmCourt::MultiTiled, global_index));
        let pre = wait_wm_quiet(&sess, "wm multi pre");
        let gen0 = field_u64(&pre, "scene_generation");
        // Visible client update.
        let visible_id = model.focus[0].expect("wm multi visible focus");
        let new_color = wm_seeded_color(rng.next(), Some(model.colors[visible_id]));
        match visible_id {
            0 => wm_visible_commit(&sess, &mut a, new_color, &mut counts, "wm multi update a"),
            1 => wm_visible_commit(&sess, &mut b, new_color, &mut counts, "wm multi update b"),
            other => panic!("unexpected visible id {other}"),
        };
        model.colors[visible_id] = new_color;
        let expected = model.expected();
        wm_verify_output(
            &sess,
            Some(current_epoch),
            &expected,
            &mut pos,
            &mut counts,
            &mut wm,
            "wm multi visible update",
        );
        match visible_id {
            0 => a.overwrite_backing(wm_junk_color(new_color), WM_W, WM_H),
            1 => b.overwrite_backing(wm_junk_color(new_color), WM_W, WM_H),
            _ => unreachable!(),
        }
        .expect("wm multi visible overwrite");
        counts.overwrites += 1;
        let live = wait_wm_quiet(&sess, "wm multi live quiet");
        assert_wm_layout(&model, &live, "wm multi live layout");
        assert_eq!(
            field_u64(&live, "scene_generation"),
            gen0 + 1,
            "wm multi visible update generation"
        );
        // Hidden-workspace commit: retained only, no repaint/IPC/generation.
        let hidden_id = if (rng.next() & 1) == 0 { 2 } else { 3 };
        let hidden_color = wm_seeded_color(rng.next(), Some(model.colors[hidden_id]));
        match hidden_id {
            2 => wm_hidden_commit(
                &sess,
                &mut c,
                &mut model,
                2,
                hidden_color,
                pos,
                &mut counts,
                &mut wm,
                true,
                "wm multi hidden c",
            ),
            3 => wm_hidden_commit(
                &sess,
                &mut d,
                &mut model,
                3,
                hidden_color,
                pos,
                &mut counts,
                &mut wm,
                true,
                "wm multi hidden d",
            ),
            _ => unreachable!(),
        }
        let gen_hidden = field_u64(&sess.status(), "scene_generation");
        assert_eq!(
            gen_hidden,
            gen0 + 1,
            "wm multi hidden commit changed generation"
        );
        // Focus or swap shortcut on the visible workspace.
        let cmd = rng.next() % 4;
        let old_focus = model.focus[0].expect("wm multi focus");
        let gen_cmd0 = gen_hidden;
        match cmd {
            0 | 1 => {
                let next = cmd == 1;
                wm_focus(&sess, next, &mut counts);
                model.focus_step(!next);
                wm.focus_commands += 1;
                let st = wait_wm_layout(&sess, &model, "wm multi focus layout");
                let new_focus = model.focus[0].expect("wm multi new focus");
                match new_focus {
                    0 => a
                        .wait_toplevel_configure(160, 240, true, T)
                        .expect("wm multi a active configure"),
                    1 => b
                        .wait_toplevel_configure(160, 240, true, T)
                        .expect("wm multi b active configure"),
                    _ => unreachable!(),
                }
                match old_focus {
                    0 => a
                        .wait_toplevel_configure(160, 240, false, T)
                        .expect("wm multi a inactive configure"),
                    1 => b
                        .wait_toplevel_configure(160, 240, false, T)
                        .expect("wm multi b inactive configure"),
                    _ => unreachable!(),
                }
                wm.configure_cases += 2;
                assert_eq!(
                    field_u64(&st, "scene_generation"),
                    gen_cmd0,
                    "wm multi focus change bumped scene generation"
                );
                let out = sess.read_output().expect("wm multi focus output");
                assert_eq!(out.0.seq, pos.seq, "wm multi focus change published frame");
                assert_eq!(out.0.epoch, pos.epoch);
            }
            2 | 3 => {
                let next = cmd == 3;
                wm_swap(&sess, next, &mut counts);
                model.swap_step(!next);
                wm.swap_commands += 1;
                let _ = wait_wm_layout(&sess, &model, "wm multi swap layout");
                let expected_swap = model.expected();
                wm_verify_output(
                    &sess,
                    Some(current_epoch),
                    &expected_swap,
                    &mut pos,
                    &mut counts,
                    &mut wm,
                    "wm multi swap output",
                );
                let st = wait_wm_quiet(&sess, "wm multi swap quiet");
                assert_eq!(
                    field_u64(&st, "scene_generation"),
                    gen_cmd0 + 1,
                    "wm multi swap generation"
                );
            }
            _ => unreachable!(),
        }
        let expected_final = model.expected();
        // Kill and restore the exact tiled scene/layout/focus/configures.
        counts.spawns += 1;
        counts.restarts += 1;
        let t0 = Instant::now();
        kill_pid(current_pid);
        let next_epoch = current_epoch + 1;
        let st = wait_running_epoch(&sess, next_epoch, "wm multi recovery");
        let header = wm_verify_output(
            &sess,
            Some(next_epoch),
            &expected_final,
            &mut pos,
            &mut counts,
            &mut wm,
            "wm multi recovery output",
        );
        let worker_pid = field_u64(&st, "worker_pid") as u32;
        assert_ne!(worker_pid, current_pid, "wm multi pid unchanged");
        assert_eq!(header.pid, worker_pid, "wm multi recovered output pid");
        let verified_ms = t0.elapsed().as_millis() as u64;
        let quiet = wait_wm_quiet(&sess, "wm multi recovery quiet");
        assert_wm_quiet(
            &model,
            &quiet,
            &counts,
            4,
            &conn_ids,
            4,
            &mut wm,
            "wm multi recovery",
        );
        assert_eq!(
            field(&quiet, "scene_generation"),
            field(&quiet, "scene_acked_generation"),
            "wm multi recovery generation ack"
        );
        let focused_id = model.focus[0].expect("wm multi focused id");
        match focused_id {
            0 => wm_check_input_routing(
                &sess,
                &mut a,
                &mut [&mut b, &mut c, &mut d],
                "wm multi input routing",
            ),
            1 => wm_check_input_routing(
                &sess,
                &mut b,
                &mut [&mut a, &mut c, &mut d],
                "wm multi input routing",
            ),
            _ => unreachable!(),
        }
        court.observe_status(&quiet, false);
        court.record_recovery(
            field_u64(&quiet, "last_detect_us"),
            field_u64(&quiet, "last_recover_us"),
            verified_ms,
        );
        trend.maybe_sample(ordinal as u64, &sess);
        current_epoch = next_epoch;
        current_pid = worker_pid;
    }
    let final_status = sess.status();
    finish_session(court, counts, &baseline, &final_status, trend, "wm_multi");
    court.wm.merge(&wm);
    sess.quit();
}

// ---------------------------------------------------------------------------
// WM Court 4: retired-worker resume/arena reuse with hidden retained snapshots
// shown on switch-back after overwritten released backing.
// ---------------------------------------------------------------------------

fn run_wm_retired_arena_court(range: Range<u64>, deadline: &Deadline, court: &mut CourtStats) {
    if range.is_empty() || deadline.expired() {
        return;
    }
    const STALL_MS: u64 = 12;
    const RETIRE_GRACE_MS: u64 = 1500;
    let len = range_len(&range);
    let mut sess =
        SessionProc::launch_wm_arena_with_budget(STALL_MS, RETIRE_GRACE_MS, WM_RETIRED_ARENA_BYTES);
    wait_running_epoch(&sess, 1, "wm retired initial running");
    let baseline = sess.status();
    let arena_bytes = field_u64(&baseline, "arena_bytes");
    assert_eq!(
        arena_bytes, WM_RETIRED_ARENA_BYTES,
        "wm retired arena capacity changed"
    );
    let mut counts = Counts::default();
    let mut wm = WmCounts::default();
    let mut pos = WmOutputPos::default();
    let colors = vec![
        wm_fresh_color([0x20, 0x30, 0x40, 0xFF], None),
        wm_fresh_color([0x60, 0x70, 0x80, 0xFF], None),
    ];
    let mut model = WmTestModel::new(colors);
    let mut a = WmFixtureClient::connect(&sess.socket_path, true).expect("wm retired a");
    let mut c = WmFixtureClient::connect(&sess.socket_path, true).expect("wm retired c");
    counts.accepted_connections += 2;
    model.map(0);
    wm_visible_commit(
        &sess,
        &mut a,
        model.colors[0],
        &mut counts,
        "wm retired a map",
    );
    let st = wait_wm_layout(&sess, &model, "wm retired a layout");
    wm_capture_keys(&mut model, &st);
    wm_switch_workspace(&sess, 1, &mut counts);
    model.switch(1);
    wm.workspace_switches += 1;
    let _ = wait_wm_layout(&sess, &model, "wm retired ws2 empty");
    model.map(1);
    wm_visible_commit(
        &sess,
        &mut c,
        model.colors[1],
        &mut counts,
        "wm retired c map",
    );
    let st = wait_wm_layout(&sess, &model, "wm retired c layout");
    wm_capture_keys(&mut model, &st);
    wm_switch_workspace(&sess, 0, &mut counts);
    model.switch(0);
    wm.workspace_switches += 1;
    let _ = wait_wm_layout(&sess, &model, "wm retired back ws1");
    let expected_initial = model.expected();
    let initial = wm_verify_output(
        &sess,
        Some(1),
        &expected_initial,
        &mut pos,
        &mut counts,
        &mut wm,
        "wm retired initial output",
    );
    let quiet = wait_wm_quiet(&sess, "wm retired initial quiet");
    let conn_ids = field(&quiet, "active_connection_ids").to_string();
    assert_eq!(initial.epoch, 1);
    assert_wm_quiet(
        &model,
        &quiet,
        &counts,
        2,
        &conn_ids,
        2,
        &mut wm,
        "wm retired initial",
    );
    assert_eq!(
        field_u64(&quiet, "arena_free_bytes"),
        arena_bytes - 2 * ARENA_SLOT_BYTES,
        "wm retired initial arena free"
    );
    a.overwrite_backing(wm_junk_color(model.colors[0]), WM_W, WM_H)
        .expect("wm retired initial overwrite a");
    c.overwrite_backing(wm_junk_color(model.colors[1]), WM_W, WM_H)
        .expect("wm retired initial overwrite c");
    counts.overwrites += 2;
    let mut current_epoch = 1u64;
    let mut current_pid = field_u64(&baseline, "worker_pid") as u32;
    let completed_before = court.completed;
    let mut trend = TrendCollector::new(len);

    for (ordinal, global_index) in range.enumerate() {
        if deadline.expired() {
            break;
        }
        let mut rng = SplitMix64(seed_for_wm(WmCourt::RetiredArenaHidden, global_index));
        sess.arm_fault("before_completion_stale_exit");
        let t0 = Instant::now();
        counts.spawns += 1;
        counts.restarts += 1;
        kill_pid(current_pid);
        let paused_epoch = current_epoch + 1;
        let st_paused = wait_running_epoch(&sess, paused_epoch, "wm retired paused running");
        let paused_pid = field_u64(&st_paused, "worker_pid") as u32;
        assert_ne!(paused_pid, current_pid, "wm retired paused pid");
        let expected_before = model.expected();
        let paused_restore = wm_verify_output(
            &sess,
            Some(paused_epoch),
            &expected_before,
            &mut pos,
            &mut counts,
            &mut wm,
            "wm retired paused restore",
        );
        assert_eq!(paused_restore.pid, paused_pid);

        // Visible frame committed under the paused worker (released at snapshot,
        // callback deferred until the replacement restore watermark).
        let a_new = wm_seeded_color(rng.next(), Some(model.colors[0]));
        let (seq, released_before) = a
            .begin_solid(a_new, WM_W, WM_H)
            .expect("wm retired async begin");
        a.wait_released(released_before + 1, T)
            .expect("wm retired async release");
        counts.commits += 1;
        counts.releases += 1;
        model.colors[0] = a_new;
        let marker = wait_marker_for_epoch(&sess, paused_epoch, "wm retired stale_exit marker");
        let expected_a = model.expected();
        let paused_out = wm_verify_output(
            &sess,
            Some(paused_epoch),
            &expected_a,
            &mut pos,
            &mut counts,
            &mut wm,
            "wm retired paused visible frame",
        );
        assert_eq!(paused_out.pid, paused_pid);
        a.overwrite_backing(wm_junk_color(a_new), WM_W, WM_H)
            .expect("wm retired overwrite a");
        counts.overwrites += 1;
        // Hidden C commit while the worker is paused: retained, no IPC/frame.
        let c_hidden = wm_seeded_color(rng.next(), Some(model.colors[1]));
        wm_hidden_commit(
            &sess,
            &mut c,
            &mut model,
            1,
            c_hidden,
            pos,
            &mut counts,
            &mut wm,
            false,
            "wm retired hidden during pause",
        );

        // Stall deadline retires the paused epoch alive and spawns a replacement.
        counts.spawns += 1;
        counts.restarts += 1;
        let replacement_epoch = paused_epoch + 1;
        let st_rep = wait_running_epoch(&sess, replacement_epoch, "wm retired replacement running");
        assert_eq!(
            field_u64(&st_rep, "retired_workers"),
            1,
            "wm retired worker not quarantined alive"
        );
        let replacement_pid = field_u64(&st_rep, "worker_pid") as u32;
        assert_ne!(replacement_pid, paused_pid, "wm retired replacement pid");
        let restored = wm_verify_output(
            &sess,
            Some(replacement_epoch),
            &expected_a,
            &mut pos,
            &mut counts,
            &mut wm,
            "wm retired replacement restore",
        );
        assert_eq!(restored.pid, replacement_pid);
        wm_wait_callback_once(&mut a, seq, "wm retired deferred callback");
        counts.callbacks += 1;

        // Pressure commits while the retired reader lives: its held slots stay
        // quarantined and arena slots/reuse remain bounded.
        let a_press = wm_seeded_color(rng.next(), Some(model.colors[0]));
        wm_visible_commit(&sess, &mut a, a_press, &mut counts, "wm retired pressure a");
        model.colors[0] = a_press;
        wm_verify_output(
            &sess,
            Some(replacement_epoch),
            &model.expected(),
            &mut pos,
            &mut counts,
            &mut wm,
            "wm retired pressure visible",
        );
        a.overwrite_backing(wm_junk_color(a_press), WM_W, WM_H)
            .expect("wm retired overwrite pressure a");
        counts.overwrites += 1;
        let c_press = wm_seeded_color(rng.next(), Some(model.colors[1]));
        wm_hidden_commit(
            &sess,
            &mut c,
            &mut model,
            1,
            c_press,
            pos,
            &mut counts,
            &mut wm,
            false,
            "wm retired pressure hidden",
        );
        let pressure = sess.status();
        assert_eq!(field_u64(&pressure, "retired_workers"), 1);
        assert_eq!(field_u64(&pressure, "snapshots"), 2);
        assert_eq!(
            field_u64(&pressure, "live_snapshot_bytes"),
            2 * u64::from(WM_W) * u64::from(WM_H) * 4,
            "wm retired live snapshot bytes"
        );
        assert_eq!(
            field_u64(&pressure, "arena_retiring_slots"),
            2,
            "wm retired reader slots not quarantined"
        );
        assert_eq!(
            field_u64(&pressure, "arena_free_bytes"),
            arena_bytes - 4 * ARENA_SLOT_BYTES,
            "wm retired arena free while retired alive"
        );
        assert!(
            field_u64(&pressure, "reader_epoch_entries") <= 4,
            "wm retired reader epochs unbounded: {}",
            field_u64(&pressure, "reader_epoch_entries")
        );
        assert_wm_layout(&model, &pressure, "wm retired pressure layout");
        wm.layout_checks += 1;
        wm.configure_cases += 1;
        court.observe_status(&pressure, true);

        // Release the retired worker: stale completion rejected, slots reclaimed.
        release_marker(&marker);
        let stale_before = counts.stale;
        let stale_status = fast_wait_status(&sess, "wm retired stale completion", T, |s| {
            field_u64(s, "stale_rejected") > stale_before
        });
        assert_eq!(
            field_u64(&stale_status, "stale_rejected"),
            stale_before + 1,
            "wm retired stale completion delta"
        );
        counts.stale += 1;
        let reaped = fast_wait_status(&sess, "wm retired slots reclaimed", T, |s| {
            field_u64(s, "retired_workers") == 0 && field_u64(s, "arena_retiring_slots") == 0
        });
        assert_eq!(
            field_u64(&reaped, "arena_free_bytes"),
            arena_bytes - 2 * ARENA_SLOT_BYTES,
            "wm retired arena free after reap"
        );
        assert_eq!(field_u64(&reaped, "snapshots"), 2);
        assert!(
            field_u64(&reaped, "reader_epoch_entries") <= 4,
            "wm retired reader epochs after reap: {}",
            field_u64(&reaped, "reader_epoch_entries")
        );
        let after_stale = wm_verify_output(
            &sess,
            Some(replacement_epoch),
            &model.expected(),
            &mut pos,
            &mut counts,
            &mut wm,
            "wm retired output after stale resume",
        );
        assert_eq!(after_stale.pid, replacement_pid);
        court.observe_status(&reaped, true);

        // Switch to ws2: hidden retained snapshot (overwritten backing) shows
        // exactly; then switch back to ws1.
        wm_switch_workspace(&sess, 1, &mut counts);
        model.switch(1);
        wm.workspace_switches += 1;
        let _ = wait_wm_layout(&sess, &model, "wm retired ws2 layout");
        let expected_hidden = model.expected();
        let ws2_hdr = wm_verify_output(
            &sess,
            Some(replacement_epoch),
            &expected_hidden,
            &mut pos,
            &mut counts,
            &mut wm,
            "wm retired hidden retained output",
        );
        assert_eq!(ws2_hdr.pid, replacement_pid);
        wm_switch_workspace(&sess, 0, &mut counts);
        model.switch(0);
        wm.workspace_switches += 1;
        let _ = wait_wm_layout(&sess, &model, "wm retired final ws1 layout");
        let expected_back = model.expected();
        let back_hdr = wm_verify_output(
            &sess,
            Some(replacement_epoch),
            &expected_back,
            &mut pos,
            &mut counts,
            &mut wm,
            "wm retired switch back output",
        );
        assert_eq!(back_hdr.pid, replacement_pid);
        let final_quiet = wait_wm_quiet(&sess, "wm retired iteration quiet");
        assert_wm_quiet(
            &model,
            &final_quiet,
            &counts,
            2,
            &conn_ids,
            2,
            &mut wm,
            "wm retired iteration end",
        );
        assert_eq!(
            field_u64(&final_quiet, "arena_free_bytes"),
            arena_bytes - 2 * ARENA_SLOT_BYTES,
            "wm retired iteration arena free"
        );
        wm_check_input_routing(&sess, &mut a, &mut [&mut c], "wm retired input routing");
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
        "wm retired quarantine reclaims {quarantine_reclaims} < completed {completed_local}"
    );
    assert!(
        arena_reuses >= completed_local,
        "wm retired arena reuses {arena_reuses} < completed {completed_local}"
    );
    finish_session(court, counts, &baseline, &final_status, trend, "wm_retired");
    court.wm.merge(&wm);
    sess.quit();
}

fn state_field<'a>(st: &'a BTreeMap<String, String>, key: &str) -> &'a str {
    field(st, key)
}

fn wm_check_input_routing(
    sess: &SessionProc,
    focused: &mut WmFixtureClient,
    others: &mut [&mut WmFixtureClient],
    what: &str,
) {
    let before_focused = focused.key_count();
    let before_others: Vec<usize> = others.iter().map(|c| c.key_count()).collect();
    let press = sess.ctl(&format!("synthetic-key {WM_KEY_X} pressed"));
    assert!(
        press.starts_with("ok") && press.contains("applied"),
        "{what}: focused key press not applied: {press}"
    );
    let release = sess.ctl(&format!("synthetic-key {WM_KEY_X} released"));
    assert!(
        release.starts_with("ok") && release.contains("applied"),
        "{what}: focused key release not applied: {release}"
    );
    focused
        .wait_key_count(before_focused + 2, T)
        .unwrap_or_else(|e| panic!("{what}: focused client key: {e}"));
    for (client, before) in others.iter_mut().zip(before_others) {
        client
            .drain_now()
            .unwrap_or_else(|e| panic!("{what}: drain unfocused: {e}"));
        assert_eq!(
            client.key_count(),
            before,
            "{what}: unbound key leaked to unfocused client"
        );
    }
}

// ---------------------------------------------------------------------------
// WM Court 1: static two-window tiled scene, persistent arena snapshots.
// ---------------------------------------------------------------------------

fn run_wm_static_court(range: Range<u64>, deadline: &Deadline, court: &mut CourtStats) {
    if range.is_empty() || deadline.expired() {
        return;
    }
    let len = range_len(&range);
    let mut sess = SessionProc::launch_wm_with_transport("arena");
    wait_running_epoch(&sess, 1, "wm static initial running");
    let baseline = sess.status();
    let arena_bytes = field_u64(&baseline, "arena_bytes");
    assert!(arena_bytes > 0, "wm static arena missing");
    let mut counts = Counts::default();
    let mut wm = WmCounts::default();
    let mut pos = WmOutputPos::default();
    let colors = vec![
        wm_fresh_color([0x10, 0x20, 0x30, 0xFF], None),
        wm_fresh_color([0x40, 0x50, 0x60, 0xFF], None),
    ];
    let mut model = WmTestModel::new(colors);
    let mut a = WmFixtureClient::connect(&sess.socket_path, true).expect("wm static a");
    let mut b = WmFixtureClient::connect(&sess.socket_path, true).expect("wm static b");
    counts.accepted_connections += 2;
    model.map(0);
    wm_visible_commit(
        &sess,
        &mut a,
        model.colors[0],
        &mut counts,
        "wm static a map",
    );
    model.map(1);
    wm_visible_commit(
        &sess,
        &mut b,
        model.colors[1],
        &mut counts,
        "wm static b map",
    );
    let st = wait_wm_layout(&sess, &model, "wm static initial layout");
    wm_capture_keys(&mut model, &st);
    a.wait_toplevel_configure(160, 240, false, T)
        .expect("wm static a configure");
    b.wait_toplevel_configure(160, 240, true, T)
        .expect("wm static b configure");
    wm.configure_cases += 2;
    let expected = model.expected();
    let initial = wm_verify_output(
        &sess,
        Some(1),
        &expected,
        &mut pos,
        &mut counts,
        &mut wm,
        "wm static initial output",
    );
    let initial_pid = field_u64(&baseline, "worker_pid") as u32;
    assert_eq!(initial.pid, initial_pid, "wm static initial pid");
    let quiet = wait_wm_quiet(&sess, "wm static initial quiet");
    let conn_ids = field(&quiet, "active_connection_ids").to_string();
    assert_wm_quiet(
        &model,
        &quiet,
        &counts,
        2,
        &conn_ids,
        2,
        &mut wm,
        "wm static initial",
    );
    let arena_free = field_u64(&quiet, "arena_free_bytes");
    assert_eq!(arena_free, arena_bytes - 2 * ARENA_SLOT_BYTES);
    let gen_fixed = field_u64(&quiet, "scene_generation");
    a.overwrite_backing(wm_junk_color(model.colors[0]), WM_W, WM_H)
        .expect("wm static a overwrite");
    b.overwrite_backing(wm_junk_color(model.colors[1]), WM_W, WM_H)
        .expect("wm static b overwrite");
    counts.overwrites += 2;
    let cfg_a = a.configure_count();
    let cfg_b = b.configure_count();
    let mut current_epoch = 1u64;
    let mut current_pid = initial_pid;
    let mut trend = TrendCollector::new(len);

    for (ordinal, global_index) in range.enumerate() {
        if deadline.expired() {
            break;
        }
        let _rng = SplitMix64(seed_for_wm(WmCourt::StaticTiled, global_index));
        counts.spawns += 1;
        counts.restarts += 1;
        let t0 = Instant::now();
        kill_pid(current_pid);
        let epoch_after = current_epoch + 1;
        let st = wait_running_epoch(&sess, epoch_after, "wm static recovery");
        let header = wm_verify_output(
            &sess,
            Some(epoch_after),
            &expected,
            &mut pos,
            &mut counts,
            &mut wm,
            "wm static recovery",
        );
        let worker_pid = field_u64(&st, "worker_pid") as u32;
        assert_ne!(worker_pid, current_pid, "wm static worker pid unchanged");
        assert_eq!(header.pid, worker_pid, "wm static recovered output pid");
        let verified_ms = t0.elapsed().as_millis() as u64;
        let quiet = wait_wm_quiet(&sess, "wm static recovery quiet");
        assert_wm_quiet(
            &model,
            &quiet,
            &counts,
            2,
            &conn_ids,
            2,
            &mut wm,
            "wm static recovery",
        );
        assert_eq!(
            field_u64(&quiet, "scene_generation"),
            gen_fixed,
            "wm static idle recovery changed scene_generation"
        );
        assert_eq!(
            field_u64(&quiet, "arena_free_bytes"),
            arena_free,
            "wm static arena free drifted"
        );
        assert_eq!(
            a.configure_count(),
            cfg_a,
            "wm static recovery reconfigured a"
        );
        assert_eq!(
            b.configure_count(),
            cfg_b,
            "wm static recovery reconfigured b"
        );
        wm_check_input_routing(&sess, &mut b, &mut [&mut a], "wm static recovery input");
        court.observe_status(&quiet, true);
        court.record_recovery(
            field_u64(&quiet, "last_detect_us"),
            field_u64(&quiet, "last_recover_us"),
            verified_ms,
        );
        trend.maybe_sample(ordinal as u64, &sess);
        current_epoch = epoch_after;
        current_pid = worker_pid;
    }
    let final_status = sess.status();
    let completed_local = court.completed;
    let _ = completed_local;
    finish_session(court, counts, &baseline, &final_status, trend, "wm_static");
    court.wm.merge(&wm);
    sess.quit();
}

// ---------------------------------------------------------------------------
// WM Court 2: continuous single-client updates with workspace switches during
// restoration (single coalesced pending scene per recovery).
// ---------------------------------------------------------------------------

fn run_wm_continuous_court(range: Range<u64>, deadline: &Deadline, court: &mut CourtStats) {
    if range.is_empty() || deadline.expired() {
        return;
    }
    let len = range_len(&range);
    let mut sess = SessionProc::launch_wm_with_transport_and_timing(1000, 3000, "copy");
    wait_running_epoch(&sess, 1, "wm continuous initial running");
    let baseline = sess.status();
    let mut counts = Counts::default();
    let mut wm = WmCounts::default();
    let mut pos = WmOutputPos::default();
    let colors = vec![
        wm_fresh_color([0x11, 0x21, 0x31, 0xFF], None),
        wm_fresh_color([0x41, 0x51, 0x61, 0xFF], None),
    ];
    let mut model = WmTestModel::new(colors);
    let mut a = WmFixtureClient::connect(&sess.socket_path, true).expect("wm continuous a");
    let mut c = WmFixtureClient::connect(&sess.socket_path, true).expect("wm continuous c");
    counts.accepted_connections += 2;
    model.map(0);
    wm_visible_commit(
        &sess,
        &mut a,
        model.colors[0],
        &mut counts,
        "wm continuous a map",
    );
    let st = wait_wm_layout(&sess, &model, "wm continuous a layout");
    wm_capture_keys(&mut model, &st);
    wm_switch_workspace(&sess, 1, &mut counts);
    model.switch(1);
    let st = wait_wm_layout(&sess, &model, "wm continuous ws2");
    let _ = st;
    model.map(1);
    wm_visible_commit(
        &sess,
        &mut c,
        model.colors[1],
        &mut counts,
        "wm continuous c map",
    );
    let st = wait_wm_layout(&sess, &model, "wm continuous c layout");
    wm_capture_keys(&mut model, &st);
    wm_switch_workspace(&sess, 0, &mut counts);
    model.switch(0);
    let expected_initial = model.expected();
    let initial = wm_verify_output(
        &sess,
        Some(1),
        &expected_initial,
        &mut pos,
        &mut counts,
        &mut wm,
        "wm continuous initial output",
    );
    let quiet = wait_wm_quiet(&sess, "wm continuous initial quiet");
    let conn_ids = field(&quiet, "active_connection_ids").to_string();
    assert_eq!(initial.epoch, 1);
    assert_wm_quiet(
        &model,
        &quiet,
        &counts,
        2,
        &conn_ids,
        2,
        &mut wm,
        "wm continuous initial",
    );
    a.overwrite_backing(wm_junk_color(model.colors[0]), WM_W, WM_H)
        .expect("wm continuous initial overwrite a");
    c.overwrite_backing(wm_junk_color(model.colors[1]), WM_W, WM_H)
        .expect("wm continuous initial overwrite c");
    counts.overwrites += 2;
    let mut current_epoch = 1u64;
    let mut current_pid = field_u64(&baseline, "worker_pid") as u32;
    let mut trend = TrendCollector::new(len);

    for (ordinal, global_index) in range.enumerate() {
        if deadline.expired() {
            break;
        }
        let mut rng = SplitMix64(seed_for_wm(WmCourt::ContinuousSwitch, global_index));
        let current_ws = model.current;
        let other_ws = 1 - current_ws;
        let visible_id = model.focus[current_ws].expect("visible focus");
        let new_color = wm_seeded_color(rng.next(), Some(model.colors[visible_id]));
        let pre_gen = field_u64(
            &wait_wm_quiet(&sess, "wm continuous pre"),
            "scene_generation",
        );
        if visible_id == 0 {
            wm_visible_commit(
                &sess,
                &mut a,
                new_color,
                &mut counts,
                "wm continuous update a",
            );
        } else {
            wm_visible_commit(
                &sess,
                &mut c,
                new_color,
                &mut counts,
                "wm continuous update c",
            );
        }
        model.colors[visible_id] = new_color;
        let expected_current = model.expected();
        wm_verify_output(
            &sess,
            Some(current_epoch),
            &expected_current,
            &mut pos,
            &mut counts,
            &mut wm,
            "wm continuous live update",
        );
        if visible_id == 0 {
            a.overwrite_backing(wm_junk_color(new_color), WM_W, WM_H)
                .expect("wm continuous overwrite a");
        } else {
            c.overwrite_backing(wm_junk_color(new_color), WM_W, WM_H)
                .expect("wm continuous overwrite c");
        }
        counts.overwrites += 1;
        let st_live = wait_wm_layout(&sess, &model, "wm continuous live layout");
        assert_eq!(
            field_u64(&st_live, "scene_generation"),
            pre_gen + 1,
            "wm continuous visible update generation"
        );

        // Kill the worker with restore_pause and switch workspace while the
        // Hello restoration is paused; the switch becomes one coalesced scene.
        counts.spawns += 1;
        counts.restarts += 1;
        sess.arm_fault("restore_pause");
        let t0 = Instant::now();
        kill_pid(current_pid);
        let next_epoch = current_epoch + 1;
        let marker = wait_marker_for_epoch(&sess, next_epoch, "wm continuous restore marker");
        let paused = fast_wait_status(&sess, "wm continuous restore paused", T, |s| {
            field_u64(s, "epoch") == next_epoch
                && field(s, "phase") == "recovering"
                && field(s, "restoring") == "1"
        });
        let paused_header = wm_verify_output(
            &sess,
            Some(next_epoch),
            &expected_current,
            &mut pos,
            &mut counts,
            &mut wm,
            "wm continuous paused restore",
        );
        assert_eq!(paused_header.epoch, next_epoch);
        let gen_paused = field_u64(&paused, "scene_generation");
        wm_switch_workspace(&sess, other_ws, &mut counts);
        model.switch(other_ws);
        wm.workspace_switches += 1;
        let pending = wait_wm_layout(&sess, &model, "wm continuous switch pending");
        assert_eq!(field(&pending, "phase"), "recovering");
        assert_eq!(field(&pending, "restoring"), "1");
        assert_eq!(field(&pending, "scene_pending"), "1");
        assert_eq!(field(&pending, "pending_scene_callbacks"), "0");
        assert_eq!(field(&pending, "wm_tx_pending"), "0");
        assert_eq!(
            field_u64(&pending, "scene_generation"),
            gen_paused + 1,
            "wm continuous switch during restore generation"
        );
        assert_eq!(
            sess.read_output()
                .expect("wm continuous paused output")
                .0
                .seq,
            paused_header.seq,
            "switch during restore published before release"
        );
        release_marker(&marker);
        let expected_other = model.expected();
        let final_header = wm_verify_output(
            &sess,
            Some(next_epoch),
            &expected_other,
            &mut pos,
            &mut counts,
            &mut wm,
            "wm continuous final switched scene",
        );
        assert_eq!(
            final_header.seq,
            paused_header.seq + 1,
            "one coalesced pending scene frame per recovery switch"
        );
        let st = wait_running_epoch(&sess, next_epoch, "wm continuous recovery running");
        let worker_pid = field_u64(&st, "worker_pid") as u32;
        assert_ne!(worker_pid, current_pid, "wm continuous pid unchanged");
        assert_eq!(
            final_header.pid, worker_pid,
            "wm continuous final output pid"
        );
        let verified_ms = t0.elapsed().as_millis() as u64;
        let quiet = wait_wm_quiet(&sess, "wm continuous recovery quiet");
        assert_wm_quiet(
            &model,
            &quiet,
            &counts,
            2,
            &conn_ids,
            2,
            &mut wm,
            "wm continuous recovery",
        );
        assert_eq!(
            field_u64(&quiet, "scene_generation"),
            pre_gen + 2,
            "wm continuous generation after update+switch"
        );
        assert_eq!(
            field_u64(&quiet, "scene_coalesced"),
            field_u64(&paused, "scene_coalesced"),
            "single pending scene must not report coalescing"
        );
        if model.focus[model.current] == Some(0) {
            wm_check_input_routing(&sess, &mut a, &mut [&mut c], "wm continuous input");
        } else {
            wm_check_input_routing(&sess, &mut c, &mut [&mut a], "wm continuous input");
        }
        court.observe_status(&quiet, false);
        court.record_recovery(
            field_u64(&quiet, "last_detect_us"),
            field_u64(&quiet, "last_recover_us"),
            verified_ms,
        );
        trend.maybe_sample(ordinal as u64, &sess);
        current_epoch = next_epoch;
        current_pid = worker_pid;
        let _ = rng;
    }
    let final_status = sess.status();
    finish_session(
        court,
        counts,
        &baseline,
        &final_status,
        trend,
        "wm_continuous",
    );
    court.wm.merge(&wm);
    sess.quit();
}

// ---------------------------------------------------------------------------
// WM Court 5: atomic WM transaction admission saturation / backpressure with
// coalesced pending transactions and a worker failure during saturation.
// ---------------------------------------------------------------------------

fn wait_solid_complete(client: &mut SolidPipelinedClient, what: &str) {
    let deadline = Instant::now() + T;
    loop {
        client
            .pump(Duration::from_millis(1))
            .unwrap_or_else(|e| panic!("{what}: solid pump: {e}"));
        let submitted = client.submitted_frames();
        if client.processed_callbacks() == submitted as usize
            && client.release_total() == submitted
            && client.pending_callbacks() == 0
            && !client.has_in_use_buffers()
        {
            return;
        }
        if Instant::now() >= deadline {
            panic!(
                "{what}: solid client timeout submitted={} callbacks={} releases={} pending={}",
                submitted,
                client.processed_callbacks(),
                client.release_total(),
                client.pending_callbacks()
            );
        }
    }
}

fn run_wm_backpressure_court(range: Range<u64>, deadline: &Deadline, court: &mut CourtStats) {
    if range.is_empty() || deadline.expired() {
        return;
    }
    let len = range_len(&range);
    let mut sess = SessionProc::launch_wm_with_transport_and_timing(5000, 3000, "arena");
    wait_running_epoch(&sess, 1, "wm bp initial running");
    let baseline = sess.status();
    let mut counts = Counts::default();
    let mut wm = WmCounts::default();
    let mut pos = WmOutputPos::default();
    let colors = vec![
        wm_fresh_color([0x13, 0x23, 0x33, 0xFF], None),
        wm_fresh_color([0x43, 0x53, 0x63, 0xFF], None),
        wm_fresh_color([0x73, 0x83, 0x93, 0xFF], None),
        wm_fresh_color([0xA3, 0xB3, 0xC3, 0xFF], None),
    ];
    let mut model = WmTestModel::new(colors);
    let mut a =
        SolidPipelinedClient::connect(&sess.socket_path, WM_W, WM_H, 16).expect("wm bp client a");
    let mut b = WmFixtureClient::connect(&sess.socket_path, true).expect("wm bp client b");
    let mut c = WmFixtureClient::connect(&sess.socket_path, true).expect("wm bp client c");
    let mut d = WmFixtureClient::connect(&sess.socket_path, true).expect("wm bp client d");
    counts.accepted_connections += 4;
    model.map(0);
    a.submit_solid(model.colors[0]).expect("wm bp a submit");
    counts.commits += 1;
    wait_solid_complete(&mut a, "wm bp a map");
    counts.callbacks += 1;
    counts.releases += 1;
    let st = wait_wm_layout(&sess, &model, "wm bp a layout");
    wm_capture_keys(&mut model, &st);
    model.map(1);
    wm_visible_commit(&sess, &mut b, model.colors[1], &mut counts, "wm bp b map");
    let st = wait_wm_layout(&sess, &model, "wm bp b layout");
    wm_capture_keys(&mut model, &st);
    wm_switch_workspace(&sess, 1, &mut counts);
    model.switch(1);
    wm.workspace_switches += 1;
    let _ = wait_wm_layout(&sess, &model, "wm bp ws2 empty");
    model.map(2);
    wm_visible_commit(&sess, &mut c, model.colors[2], &mut counts, "wm bp c map");
    model.map(3);
    wm_visible_commit(&sess, &mut d, model.colors[3], &mut counts, "wm bp d map");
    let st = wait_wm_layout(&sess, &model, "wm bp ws2 layout");
    wm_capture_keys(&mut model, &st);
    wm_switch_workspace(&sess, 0, &mut counts);
    model.switch(0);
    wm.workspace_switches += 1;
    let _ = wait_wm_layout(&sess, &model, "wm bp back ws1");
    let expected_initial = model.expected();
    let initial = wm_verify_output(
        &sess,
        Some(1),
        &expected_initial,
        &mut pos,
        &mut counts,
        &mut wm,
        "wm bp initial output",
    );
    let quiet = wait_wm_quiet(&sess, "wm bp initial quiet");
    let conn_ids = field(&quiet, "active_connection_ids").to_string();
    assert_eq!(initial.epoch, 1);
    assert_wm_quiet(
        &model,
        &quiet,
        &counts,
        4,
        &conn_ids,
        4,
        &mut wm,
        "wm bp initial",
    );
    let arena_bytes = field_u64(&quiet, "arena_bytes");
    let arena_free_initial = field_u64(&quiet, "arena_free_bytes");
    assert_eq!(arena_free_initial, arena_bytes - 4 * ARENA_SLOT_BYTES);
    b.overwrite_backing(wm_junk_color(model.colors[1]), WM_W, WM_H)
        .expect("wm bp initial overwrite b");
    c.overwrite_backing(wm_junk_color(model.colors[2]), WM_W, WM_H)
        .expect("wm bp initial overwrite c");
    d.overwrite_backing(wm_junk_color(model.colors[3]), WM_W, WM_H)
        .expect("wm bp initial overwrite d");
    counts.overwrites += 3;
    let mut current_epoch = 1u64;
    let mut current_pid = field_u64(&baseline, "worker_pid") as u32;
    let mut trend = TrendCollector::new(len);

    for (ordinal, global_index) in range.enumerate() {
        if deadline.expired() {
            break;
        }
        let mut rng = SplitMix64(seed_for_wm(WmCourt::TransactionBackpressure, global_index));
        let pre = wait_wm_quiet(&sess, "wm bp pre");
        let gen0 = field_u64(&pre, "scene_generation");
        let accepted_before = field_u64(&pre, "wm_tx_accepted");
        let deferred_before = field_u64(&pre, "wm_tx_deferred");
        let coalesced_before = field_u64(&pre, "wm_tx_coalesced");
        assert_eq!(
            field_u64(&pre, "arena_free_bytes"),
            arena_free_initial,
            "wm bp pre arena free drifted"
        );
        // Replace the idle worker with a recv_pause worker; it restores ws1,
        // then stalls on the first received Scene.
        sess.arm_fault("recv_pause");
        counts.spawns += 1;
        counts.restarts += 1;
        kill_pid(current_pid);
        let paused_epoch = current_epoch + 1;
        let st_paused = wait_running_epoch(&sess, paused_epoch, "wm bp paused running");
        let paused_pid = field_u64(&st_paused, "worker_pid") as u32;
        assert_ne!(paused_pid, current_pid, "wm bp paused pid");
        let expected_ws1 = model.expected();
        let restored = wm_verify_output(
            &sess,
            Some(paused_epoch),
            &expected_ws1,
            &mut pos,
            &mut counts,
            &mut wm,
            "wm bp paused restore",
        );
        assert_eq!(restored.pid, paused_pid);
        let paused_quiet = wait_wm_quiet(&sess, "wm bp paused quiet");
        assert_eq!(
            field_u64(&paused_quiet, "scene_generation"),
            gen0,
            "wm bp idle recovery changed generation"
        );
        assert_wm_layout(&model, &paused_quiet, "wm bp paused layout");
        let b_conf_before = b.configure_count();
        let d_conf_before = d.configure_count();

        // Attempts beyond MAX_IN_FLIGHT are rejected atomically; accepted
        // visible transactions fill the in-flight and callback budgets.
        let mut prev = model.colors[0];
        let mut try_colors = Vec::with_capacity(WM_BACKPRESSURE_ATTEMPTS);
        for i in 0..WM_BACKPRESSURE_ATTEMPTS {
            let color = wm_seeded_color(rng.next().wrapping_add(i as u64), Some(prev));
            try_colors.push(color);
            prev = color;
        }
        let submitted_before = a.submitted_frames();
        let released_before = a.release_total();
        let callbacks_before = a.processed_callbacks();
        let mut idx = 0usize;
        let mut saw_marker = false;
        let submit_deadline = Instant::now() + T;
        while idx < WM_BACKPRESSURE_ATTEMPTS {
            a.dispatch_pending_and_absorb()
                .expect("wm bp dispatch during submit");
            while a.has_free_buffer() && idx < WM_BACKPRESSURE_ATTEMPTS {
                a.submit_solid(try_colors[idx])
                    .expect("wm bp saturation submit");
                idx += 1;
                if !saw_marker {
                    let marker = wait_marker_for_epoch(&sess, paused_epoch, "wm bp recv marker");
                    assert!(marker.exists());
                    saw_marker = true;
                }
            }
            if idx < WM_BACKPRESSURE_ATTEMPTS {
                if Instant::now() >= submit_deadline {
                    panic!("wm bp submit timeout at idx {idx}");
                }
                a.pump(Duration::from_millis(1))
                    .expect("wm bp pump during submit");
            }
        }
        let saturation_deadline = Instant::now() + T;
        let saturated = loop {
            a.dispatch_pending_and_absorb()
                .expect("wm bp dispatch saturation");
            let st = sess.status();
            let rejected = field_u64(&st, "rejected_commits");
            let inflight = field_u64(&st, "in_flight");
            let pending = field_u64(&st, "pending_callbacks");
            if rejected == counts.rejected + (WM_BACKPRESSURE_ATTEMPTS - 64) as u64
                && inflight == 64
                && pending == 64
                && a.release_total() - released_before == WM_BACKPRESSURE_ATTEMPTS as u64
                && a.processed_callbacks() - callbacks_before == WM_BACKPRESSURE_ATTEMPTS - 64
                && a.pending_callbacks() == 64
            {
                break st;
            }
            if Instant::now() >= saturation_deadline {
                panic!(
                    "wm bp saturation timeout: st={st:?} submitted_delta={} released_delta={} callbacks_delta={}",
                    a.submitted_frames() - submitted_before,
                    a.release_total() - released_before,
                    a.processed_callbacks() - callbacks_before
                );
            }
            a.pump(Duration::from_millis(1))
                .expect("wm bp pump saturation");
        };
        assert_eq!(
            a.submitted_frames() - submitted_before,
            WM_BACKPRESSURE_ATTEMPTS as u64
        );
        assert_eq!(field_u64(&saturated, "workers_spawned"), 1 + counts.spawns);
        assert_eq!(field_u64(&saturated, "worker_pid"), u64::from(paused_pid));
        assert_eq!(field_u64(&saturated, "epoch"), paused_epoch);
        assert_eq!(field_u64(&saturated, "commits"), counts.commits + 64);
        assert_eq!(
            field_u64(&saturated, "rejected_commits"),
            counts.rejected + (WM_BACKPRESSURE_ATTEMPTS - 64) as u64
        );
        assert_eq!(
            field_u64(&saturated, "scene_generation"),
            gen0 + 64,
            "wm bp saturation generation"
        );
        assert_eq!(
            field_u64(&saturated, "scene_acked_generation"),
            gen0,
            "wm bp stalled worker acked a scene"
        );
        assert_eq!(
            field_u64(&saturated, "wm_tx_accepted"),
            accepted_before + 64,
            "wm bp accepted transaction count"
        );
        assert_eq!(
            field_u64(&saturated, "wm_tx_deferred"),
            deferred_before,
            "wm bp unexpected deferral during commits"
        );
        assert_eq!(
            field_u64(&saturated, "snapshots"),
            64 + 3,
            "wm bp live snapshots at saturation"
        );
        // The restored A snapshot is still referenced by the stalled epoch and
        // was replaced by the first saturation commit: its arena slot stays
        // quarantined until that epoch is killed/reaped.
        assert_eq!(
            field_u64(&saturated, "arena_retiring_slots"),
            1,
            "wm bp saturated retiring snapshot slot"
        );
        assert_wm_layout(&model, &saturated, "wm bp saturated layout");
        let sat_out = sess.read_output().expect("wm bp saturated output");
        assert_eq!(sat_out.0.seq, pos.seq);
        assert_eq!(sat_out.0.epoch, pos.epoch);
        assert!(sat_out.1 == expected_ws1);
        assert_eq!(b.configure_count(), b_conf_before);
        assert_eq!(d.configure_count(), d_conf_before);

        // Coalesced pending WM target while saturated: two swaps + workspace
        // switch rejected atomically and kept as one pending candidate.
        let mut intended = model.clone();
        intended.colors[0] = try_colors[63];
        let swap_next = (rng.next() & 1) == 0;
        wm_swap(&sess, swap_next, &mut counts);
        intended.swap_step(!swap_next);
        wm.swap_commands += 1;
        let st1 = sess.status();
        assert_eq!(field(&st1, "wm_tx_pending"), "1");
        assert_eq!(field_u64(&st1, "workspace"), 1);
        assert_eq!(field_u64(&st1, "wm_tx_deferred"), deferred_before + 1);
        assert_eq!(field_u64(&st1, "wm_tx_coalesced"), coalesced_before);
        assert_eq!(field_u64(&st1, "scene_generation"), gen0 + 64);
        assert_eq!(field_u64(&st1, "wm_tx_accepted"), accepted_before + 64);
        assert_wm_layout(&model, &st1, "wm bp first pending");
        wm_switch_workspace(&sess, 1, &mut counts);
        intended.switch(1);
        wm.workspace_switches += 1;
        let st2 = sess.status();
        assert_eq!(field(&st2, "wm_tx_pending"), "1");
        assert_eq!(field_u64(&st2, "workspace"), 1);
        assert_eq!(field_u64(&st2, "wm_tx_deferred"), deferred_before + 2);
        assert_eq!(field_u64(&st2, "wm_tx_coalesced"), coalesced_before + 1);
        assert_eq!(field_u64(&st2, "scene_generation"), gen0 + 64);
        assert_wm_layout(&model, &st2, "wm bp second pending");
        let focus_next = (rng.next() & 1) == 0;
        wm_focus(&sess, focus_next, &mut counts);
        intended.focus_step(!focus_next);
        wm.focus_commands += 1;
        let st3 = sess.status();
        assert_eq!(field(&st3, "wm_tx_pending"), "1");
        assert_eq!(field_u64(&st3, "workspace"), 1);
        assert_eq!(field_u64(&st3, "wm_tx_deferred"), deferred_before + 3);
        assert_eq!(field_u64(&st3, "wm_tx_coalesced"), coalesced_before + 2);
        assert_eq!(field_u64(&st3, "scene_generation"), gen0 + 64);
        let model_focus = model.focused_key();
        assert_eq!(field(&st3, "wm_focus"), model_focus);
        assert_eq!(field(&st3, "keyboard_focus"), model_focus);
        assert_wm_layout(&model, &st3, "wm bp third pending");
        assert_eq!(b.configure_count(), b_conf_before);
        assert_eq!(d.configure_count(), d_conf_before);
        let paused_out = sess.read_output().expect("wm bp pending output");
        assert_eq!(paused_out.0.seq, pos.seq);

        // Kill the stalled worker while transactions/windows are pending; the
        // pending target is accepted and the replacement restores it exactly.
        wm.pending_window_kills += 1;
        counts.spawns += 1;
        counts.restarts += 1;
        let t0 = Instant::now();
        kill_pid(paused_pid);
        let final_epoch = paused_epoch + 1;
        let st_final = wait_running_epoch(&sess, final_epoch, "wm bp final running");
        let final_pid = field_u64(&st_final, "worker_pid") as u32;
        assert_ne!(final_pid, paused_pid, "wm bp final pid unchanged");
        let expected_ws2 = intended.expected();
        let final_header = wm_verify_output(
            &sess,
            Some(final_epoch),
            &expected_ws2,
            &mut pos,
            &mut counts,
            &mut wm,
            "wm bp converged ws2 output",
        );
        assert_eq!(final_header.pid, final_pid);
        let verified_ms = t0.elapsed().as_millis() as u64;
        let quiet = wait_wm_quiet(&sess, "wm bp converged quiet");
        counts.commits += 64;
        counts.rejected += (WM_BACKPRESSURE_ATTEMPTS - 64) as u64;
        counts.callbacks += WM_BACKPRESSURE_ATTEMPTS as u64;
        counts.releases += WM_BACKPRESSURE_ATTEMPTS as u64;
        wait_solid_complete(&mut a, "wm bp converged solid client");
        assert_eq!(a.processed_callbacks(), a.submitted_frames() as usize);
        assert_eq!(a.release_total(), a.submitted_frames());
        assert_eq!(
            field_u64(&quiet, "scene_generation"),
            gen0 + 65,
            "wm bp converged generation (64 accepted + 1 pending)"
        );
        assert_eq!(
            field_u64(&quiet, "wm_tx_accepted"),
            accepted_before + 65,
            "wm bp converged accepted transactions"
        );
        assert_eq!(
            field_u64(&quiet, "wm_tx_deferred"),
            deferred_before + 3,
            "wm bp converged deferred transactions"
        );
        assert_eq!(
            field_u64(&quiet, "wm_tx_coalesced"),
            coalesced_before + 2,
            "wm bp converged coalesced transactions"
        );
        assert_eq!(field_u64(&quiet, "snapshots"), 4);
        assert_eq!(field_u64(&quiet, "arena_retiring_slots"), 0);
        assert_eq!(
            field_u64(&quiet, "arena_free_bytes"),
            arena_free_initial,
            "wm bp converged arena free"
        );
        assert!(
            field_u64(&quiet, "reader_epoch_entries") <= 8,
            "wm bp reader epochs unbounded: {}",
            field_u64(&quiet, "reader_epoch_entries")
        );
        assert_wm_quiet(
            &intended,
            &quiet,
            &counts,
            4,
            &conn_ids,
            4,
            &mut wm,
            "wm bp converged",
        );
        if intended.current == 1 && intended.focus[1] == Some(2) {
            wm_check_input_routing(
                &sess,
                &mut c,
                &mut [&mut b, &mut d],
                "wm bp converged input",
            );
        } else {
            wm_check_input_routing(
                &sess,
                &mut d,
                &mut [&mut b, &mut c],
                "wm bp converged input",
            );
        }
        court.observe_status(&quiet, true);
        // Return to ws1 with the coalesced swaps applied and verify it.
        model = intended;
        wm_switch_workspace(&sess, 0, &mut counts);
        model.switch(0);
        wm.workspace_switches += 1;
        let _ = wait_wm_layout(&sess, &model, "wm bp return ws1 layout");
        let expected_back = model.expected();
        let back_header = wm_verify_output(
            &sess,
            Some(final_epoch),
            &expected_back,
            &mut pos,
            &mut counts,
            &mut wm,
            "wm bp return ws1 output",
        );
        assert_eq!(back_header.pid, final_pid);
        let back_quiet = wait_wm_quiet(&sess, "wm bp return quiet");
        assert_wm_quiet(
            &model,
            &back_quiet,
            &counts,
            4,
            &conn_ids,
            4,
            &mut wm,
            "wm bp return",
        );
        assert_eq!(
            field_u64(&back_quiet, "scene_generation"),
            gen0 + 66,
            "wm bp return generation"
        );
        assert_eq!(
            field_u64(&back_quiet, "arena_free_bytes"),
            arena_free_initial
        );
        court.record_recovery(
            field_u64(&quiet, "last_detect_us"),
            field_u64(&quiet, "last_recover_us"),
            verified_ms,
        );
        trend.maybe_sample(ordinal as u64, &sess);
        current_epoch = final_epoch;
        current_pid = final_pid;
    }
    let final_status = sess.status();
    wait_solid_complete(&mut a, "wm bp final solid client");
    assert_eq!(a.processed_callbacks(), a.submitted_frames() as usize);
    assert_eq!(a.release_total(), a.submitted_frames());
    finish_session(
        court,
        counts,
        &baseline,
        &final_status,
        trend,
        "wm_backpressure",
    );
    court.wm.merge(&wm);
    sess.quit();
}

// ---------------------------------------------------------------------------
// WM Court 6: output-establishment failures under WM transactions / workspace
// switches (create/invalidate/publish refusal, retry, restored WM state).
// ---------------------------------------------------------------------------

fn run_wm_output_fault_court(range: Range<u64>, deadline: &Deadline, court: &mut CourtStats) {
    if range.is_empty() || deadline.expired() {
        return;
    }
    let stages = ["create", "invalidate", "publish"];
    let len = range_len(&range);
    let mut sess = SessionProc::launch_wm(1500, 2000, None);
    wait_running_epoch(&sess, 1, "wm output initial running");
    let baseline = sess.status();
    let mut counts = Counts::default();
    let mut wm = WmCounts::default();
    let mut pos = WmOutputPos::default();
    let colors = vec![
        wm_fresh_color([0x12, 0x22, 0x32, 0xFF], None),
        wm_fresh_color([0x42, 0x52, 0x62, 0xFF], None),
    ];
    let mut model = WmTestModel::new(colors);
    let mut a = WmFixtureClient::connect(&sess.socket_path, true).expect("wm output a");
    let mut b = WmFixtureClient::connect(&sess.socket_path, true).expect("wm output b");
    counts.accepted_connections += 2;
    model.map(0);
    wm_visible_commit(
        &sess,
        &mut a,
        model.colors[0],
        &mut counts,
        "wm output a map",
    );
    let st = wait_wm_layout(&sess, &model, "wm output a layout");
    wm_capture_keys(&mut model, &st);
    wm_switch_workspace(&sess, 1, &mut counts);
    model.switch(1);
    wm.workspace_switches += 1;
    let _ = wait_wm_layout(&sess, &model, "wm output ws2 empty");
    model.map(1);
    wm_visible_commit(
        &sess,
        &mut b,
        model.colors[1],
        &mut counts,
        "wm output b map",
    );
    let st = wait_wm_layout(&sess, &model, "wm output b layout");
    wm_capture_keys(&mut model, &st);
    wm_switch_workspace(&sess, 0, &mut counts);
    model.switch(0);
    wm.workspace_switches += 1;
    let _ = wait_wm_layout(&sess, &model, "wm output back ws1");
    let expected_initial = model.expected();
    let initial = wm_verify_output(
        &sess,
        Some(1),
        &expected_initial,
        &mut pos,
        &mut counts,
        &mut wm,
        "wm output initial",
    );
    let quiet = wait_wm_quiet(&sess, "wm output initial quiet");
    let conn_ids = field(&quiet, "active_connection_ids").to_string();
    assert_eq!(initial.epoch, 1);
    assert_wm_quiet(
        &model,
        &quiet,
        &counts,
        2,
        &conn_ids,
        2,
        &mut wm,
        "wm output initial",
    );
    a.overwrite_backing(wm_junk_color(model.colors[0]), WM_W, WM_H)
        .expect("wm output initial overwrite a");
    b.overwrite_backing(wm_junk_color(model.colors[1]), WM_W, WM_H)
        .expect("wm output initial overwrite b");
    counts.overwrites += 2;
    let mut current_epoch = 1u64;
    let mut current_pid = field_u64(&baseline, "worker_pid") as u32;
    let mut trend = TrendCollector::new(len);

    for (ordinal, global_index) in range.enumerate() {
        if deadline.expired() {
            break;
        }
        let mut rng = SplitMix64(seed_for_wm(WmCourt::OutputFaultSwitch, global_index));
        let target_ws = 1 - model.current;
        let pre = wait_wm_quiet(&sess, "wm output pre");
        let gen0 = field_u64(&pre, "scene_generation");
        // WM transaction: switch workspace before the output failure.
        wm_switch_workspace(&sess, target_ws, &mut counts);
        model.switch(target_ws);
        wm.workspace_switches += 1;
        let _ = wait_wm_layout(&sess, &model, "wm output switched layout");
        let expected_target = model.expected();
        wm_verify_output(
            &sess,
            Some(current_epoch),
            &expected_target,
            &mut pos,
            &mut counts,
            &mut wm,
            "wm output switched scene",
        );
        let switched = wait_wm_quiet(&sess, "wm output switched quiet");
        assert_eq!(field_u64(&switched, "scene_generation"), gen0 + 1);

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
        let refused = fast_wait_status(&sess, "wm output spawn refusal", T, |s| {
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
            "wm output retry epoch established"
        );
        assert_eq!(
            field_u64(&refused, "workers_spawned"),
            counts.spawns,
            "wm output refused epoch spawned a worker"
        );
        assert_eq!(
            field_u64(&refused, "restarts"),
            counts.restarts,
            "wm output refusal restart count"
        );
        assert_eq!(
            field_u64(&refused, "scene_generation"),
            gen0 + 1,
            "wm output refusal changed scene_generation"
        );
        assert_wm_layout(&model, &refused, "wm output refusal layout");
        assert_eq!(
            field(&refused, "wm_focus"),
            model.focused_key(),
            "wm output refusal focus"
        );
        assert_eq!(field(&refused, "keyboard_focus"), model.focused_key());
        let st = wait_running_epoch(&sess, retry_epoch, "wm output recovery");
        let header = wm_verify_output(
            &sess,
            Some(retry_epoch),
            &expected_target,
            &mut pos,
            &mut counts,
            &mut wm,
            "wm output recovery",
        );
        let worker_pid = field_u64(&st, "worker_pid") as u32;
        assert_ne!(worker_pid, current_pid, "wm output pid unchanged");
        assert_eq!(header.pid, worker_pid, "wm output recovered pid");
        let verified_ms = t0.elapsed().as_millis() as u64;
        let quiet = wait_wm_quiet(&sess, "wm output recovery quiet");
        assert_wm_quiet(
            &model,
            &quiet,
            &counts,
            2,
            &conn_ids,
            2,
            &mut wm,
            "wm output recovery",
        );
        assert_eq!(
            field_u64(&quiet, "scene_generation"),
            gen0 + 1,
            "wm output recovery changed scene_generation"
        );
        assert_eq!(
            field_u64(&quiet, "output_epoch"),
            retry_epoch,
            "wm output_epoch after recovery"
        );

        // Post-recovery continuous update over the same connection.
        let new_color = wm_seeded_color(rng.next(), Some(model.colors[target_ws]));
        match target_ws {
            0 => wm_visible_commit(&sess, &mut a, new_color, &mut counts, "wm output post a"),
            1 => wm_visible_commit(&sess, &mut b, new_color, &mut counts, "wm output post b"),
            _ => unreachable!(),
        };
        model.colors[target_ws] = new_color;
        let expected_after = model.expected();
        wm_verify_output(
            &sess,
            Some(retry_epoch),
            &expected_after,
            &mut pos,
            &mut counts,
            &mut wm,
            "wm output post-recovery commit",
        );
        match target_ws {
            0 => a.overwrite_backing(wm_junk_color(new_color), WM_W, WM_H),
            1 => b.overwrite_backing(wm_junk_color(new_color), WM_W, WM_H),
            _ => unreachable!(),
        }
        .expect("wm output post overwrite");
        counts.overwrites += 1;
        let post = wait_wm_quiet(&sess, "wm output post quiet");
        assert_wm_layout(&model, &post, "wm output post layout");
        assert_eq!(
            field_u64(&post, "scene_generation"),
            gen0 + 2,
            "wm output post update generation"
        );
        match target_ws {
            0 => wm_check_input_routing(&sess, &mut a, &mut [&mut b], "wm output input routing"),
            1 => wm_check_input_routing(&sess, &mut b, &mut [&mut a], "wm output input routing"),
            _ => unreachable!(),
        }
        court.observe_status(&quiet, false);
        court.record_recovery(
            field_u64(&quiet, "last_detect_us"),
            field_u64(&quiet, "last_recover_us"),
            verified_ms,
        );
        trend.maybe_sample(ordinal as u64, &sess);
        current_epoch = retry_epoch;
        current_pid = worker_pid;
    }
    let final_status = sess.status();
    finish_session(court, counts, &baseline, &final_status, trend, "wm_output");
    court.wm.merge(&wm);
    sess.quit();
}

// ---------------------------------------------------------------------------
// WM Court 7: mixed adversarial WM transitions (workspace/focus/swap, hidden
// animation, destroy/disconnect during restoration, configure/ack invalid
// cases, and worker kills during pending restoration scene transactions).
// ---------------------------------------------------------------------------

#[derive(Default)]
struct RawXdgState {
    configure_serials: Vec<u32>,
    released: u32,
    callbacks: u32,
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for RawXdgState {
    fn event(
        _state: &mut Self,
        _registry: &wl_registry::WlRegistry,
        _event: wl_registry::Event,
        _data: &GlobalListContents,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_buffer::WlBuffer, ()> for RawXdgState {
    fn event(
        state: &mut Self,
        _buffer: &wl_buffer::WlBuffer,
        event: wl_buffer::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        if matches!(event, wl_buffer::Event::Release) {
            state.released = state.released.saturating_add(1);
        }
    }
}

impl Dispatch<wl_callback::WlCallback, ()> for RawXdgState {
    fn event(
        state: &mut Self,
        _callback: &wl_callback::WlCallback,
        event: wl_callback::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        if matches!(event, wl_callback::Event::Done { .. }) {
            state.callbacks = state.callbacks.saturating_add(1);
        }
    }
}

impl Dispatch<xdg_wm_base::XdgWmBase, ()> for RawXdgState {
    fn event(
        _state: &mut Self,
        wm_base: &xdg_wm_base::XdgWmBase,
        event: xdg_wm_base::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        if let xdg_wm_base::Event::Ping { serial } = event {
            wm_base.pong(serial);
        }
    }
}

impl Dispatch<xdg_surface::XdgSurface, ()> for RawXdgState {
    fn event(
        state: &mut Self,
        _xdg_surface: &xdg_surface::XdgSurface,
        event: xdg_surface::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        // Deliberately do not ack: these mixed cases drive invalid ack/commit.
        if let xdg_surface::Event::Configure { serial } = event {
            state.configure_serials.push(serial);
        }
    }
}

delegate_noop!(RawXdgState: ignore wl_compositor::WlCompositor);
delegate_noop!(RawXdgState: ignore xdg_toplevel::XdgToplevel);
delegate_noop!(RawXdgState: ignore wl_surface::WlSurface);
delegate_noop!(RawXdgState: ignore wl_shm::WlShm);
delegate_noop!(RawXdgState: ignore wl_shm_pool::WlShmPool);

struct RawXdgClient {
    conn: Connection,
    queue: EventQueue<RawXdgState>,
    state: RawXdgState,
    qh: QueueHandle<RawXdgState>,
    _compositor: wl_compositor::WlCompositor,
    _wm_base: xdg_wm_base::XdgWmBase,
    shm: wl_shm::WlShm,
    surface: wl_surface::WlSurface,
    xdg_surface: xdg_surface::XdgSurface,
    _toplevel: xdg_toplevel::XdgToplevel,
    buffers: Vec<(File, wl_shm_pool::WlShmPool, wl_buffer::WlBuffer)>,
}

impl RawXdgClient {
    fn connect(socket_path: &Path) -> Result<Self, String> {
        let stream = std::os::unix::net::UnixStream::connect(socket_path)
            .map_err(|e| format!("connect: {e}"))?;
        let conn = Connection::from_socket(stream).map_err(|e| format!("from_socket: {e:?}"))?;
        let (globals, queue) =
            registry_queue_init::<RawXdgState>(&conn).map_err(|e| format!("globals: {e:?}"))?;
        let qh = queue.handle();
        let compositor: wl_compositor::WlCompositor = globals
            .bind(&qh, 4..=4, ())
            .map_err(|e| format!("bind compositor: {e:?}"))?;
        let shm: wl_shm::WlShm = globals
            .bind(&qh, 1..=1, ())
            .map_err(|e| format!("bind shm: {e:?}"))?;
        let wm_base: xdg_wm_base::XdgWmBase = globals
            .bind(&qh, 1..=1, ())
            .map_err(|e| format!("bind wm_base: {e:?}"))?;
        let surface = compositor.create_surface(&qh, ());
        let xdg_surface = wm_base.get_xdg_surface(&surface, &qh, ());
        let toplevel = xdg_surface.get_toplevel(&qh, ());
        toplevel.set_title("pikes-raw-xdg".to_string());
        toplevel.set_app_id("pikes.raw.xdg".to_string());
        surface.commit();
        conn.flush().map_err(|e| format!("flush: {e:?}"))?;
        let mut client = Self {
            conn,
            queue,
            state: RawXdgState::default(),
            qh,
            _compositor: compositor,
            _wm_base: wm_base,
            shm,
            surface,
            xdg_surface,
            _toplevel: toplevel,
            buffers: Vec::new(),
        };
        client.pump_until(
            |s| !s.configure_serials.is_empty(),
            Duration::from_secs(5),
            "raw initial configure",
        )?;
        Ok(client)
    }

    fn initial_serial(&self) -> u32 {
        *self
            .state
            .configure_serials
            .last()
            .expect("raw configure serial")
    }

    fn pump_until<F: FnMut(&RawXdgState) -> bool>(
        &mut self,
        mut pred: F,
        timeout: Duration,
        what: &str,
    ) -> Result<(), String> {
        let deadline = Instant::now() + timeout;
        loop {
            self.queue
                .dispatch_pending(&mut self.state)
                .map_err(|e| format!("dispatch: {e:?}"))?;
            if pred(&self.state) {
                return Ok(());
            }
            if Instant::now() >= deadline {
                return Err(format!("timeout waiting for {what}"));
            }
            let Some(guard) = self.queue.prepare_read() else {
                continue;
            };
            let fd = guard.connection_fd();
            let mut pfds = [PollFd::from_borrowed_fd(fd, PollFlags::IN)];
            let ts = Timespec {
                tv_sec: 0,
                tv_nsec: 5_000_000,
            };
            let ready = matches!(poll(&mut pfds, Some(&ts)), Ok(n) if n > 0);
            if ready {
                match guard.read() {
                    Ok(_) => {}
                    Err(wayland_client::backend::WaylandError::Io(e))
                        if e.kind() == std::io::ErrorKind::WouldBlock => {}
                    Err(e) => return Err(format!("read: {e:?}")),
                }
            } else {
                drop(guard);
            }
        }
    }

    fn ack_serial(&mut self, serial: u32) -> Result<(), String> {
        self.xdg_surface.ack_configure(serial);
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    fn commit_solid(&mut self, color: [u8; 4]) -> Result<(), String> {
        let pixels = solid_pixels(color, WM_W, WM_H);
        let size = pixels.len();
        let fd = rustix::fs::memfd_create(
            "pikes-raw-xdg-shm",
            rustix::fs::MemfdFlags::CLOEXEC | rustix::fs::MemfdFlags::ALLOW_SEALING,
        )
        .map_err(|e| format!("memfd: {e}"))?;
        rustix::fs::ftruncate(&fd, size as u64).map_err(|e| format!("ftruncate: {e}"))?;
        let file = File::from(fd);
        file.write_all_at(&pixels, 0)
            .map_err(|e| format!("write pixels: {e}"))?;
        let pool = self
            .shm
            .create_pool(file.as_fd(), size as i32, &self.qh, ());
        let buffer = pool.create_buffer(
            0,
            WM_W as i32,
            WM_H as i32,
            (WM_W * 4) as i32,
            wl_shm::Format::Xrgb8888,
            &self.qh,
            (),
        );
        self.surface.attach(Some(&buffer), 0, 0);
        self.surface.damage(0, 0, WM_W as i32, WM_H as i32);
        let _callback = self.surface.frame(&self.qh, ());
        self.surface.commit();
        self.buffers.push((file, pool, buffer));
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    fn wait_protocol_error(&mut self, timeout: Duration) -> Option<(u32, String)> {
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(err) = self.conn.protocol_error() {
                return Some((err.code, err.object_interface.clone()));
            }
            let _ = self.queue.dispatch_pending(&mut self.state);
            if let Some(err) = self.conn.protocol_error() {
                return Some((err.code, err.object_interface.clone()));
            }
            if Instant::now() >= deadline {
                return None;
            }
            let Some(guard) = self.queue.prepare_read() else {
                continue;
            };
            let fd = guard.connection_fd();
            let mut pfds = [PollFd::from_borrowed_fd(
                fd,
                PollFlags::IN | PollFlags::HUP | PollFlags::ERR,
            )];
            let ts = Timespec {
                tv_sec: 0,
                tv_nsec: 5_000_000,
            };
            let ready = matches!(poll(&mut pfds, Some(&ts)), Ok(n) if n > 0);
            if ready {
                let _ = guard.read();
            } else {
                drop(guard);
            }
        }
    }
}

const WM_RAW_COLOR: [u8; 4] = [0x33, 0x44, 0x55, 0xFF];

struct WmMixed {
    sess: SessionProc,
    model: WmTestModel,
    a: WmFixtureClient,
    b: WmFixtureClient,
    c: WmFixtureClient,
    temp: Option<WmFixtureClient>,
    counts: Counts,
    wm: WmCounts,
    pos: WmOutputPos,
    current_epoch: u64,
    current_pid: u32,
    conn_ids: String,
    arena: bool,
    arena_free_initial: u64,
    baseline: BTreeMap<String, String>,
}

impl WmMixed {
    fn new(transport: &str) -> Self {
        let arena = transport == "arena";
        let sess = SessionProc::launch_wm_with_transport_and_timing(2000, 3000, transport);
        wait_running_epoch(&sess, 1, "wm mixed initial running");
        let baseline = sess.status();
        let mut counts = Counts::default();
        let mut wm = WmCounts::default();
        let colors = vec![
            wm_fresh_color([0x14, 0x24, 0x34, 0xFF], None),
            wm_fresh_color([0x44, 0x54, 0x64, 0xFF], None),
            wm_fresh_color([0x74, 0x84, 0x94, 0xFF], None),
            wm_fresh_color([0xA4, 0xB4, 0xC4, 0xFF], None),
        ];
        let mut model = WmTestModel::new(colors);
        let mut a = WmFixtureClient::connect(&sess.socket_path, true).expect("wm mixed a");
        let mut b = WmFixtureClient::connect(&sess.socket_path, true).expect("wm mixed b");
        let mut c = WmFixtureClient::connect(&sess.socket_path, true).expect("wm mixed c");
        counts.accepted_connections += 3;
        model.map(0);
        wm_visible_commit(
            &sess,
            &mut a,
            model.colors[0],
            &mut counts,
            "wm mixed a map",
        );
        let st = wait_wm_layout(&sess, &model, "wm mixed a layout");
        wm_capture_keys(&mut model, &st);
        model.map(1);
        wm_visible_commit(
            &sess,
            &mut b,
            model.colors[1],
            &mut counts,
            "wm mixed b map",
        );
        let st = wait_wm_layout(&sess, &model, "wm mixed b layout");
        wm_capture_keys(&mut model, &st);
        a.wait_toplevel_configure(160, 240, false, T)
            .expect("wm mixed a tiled configure");
        b.wait_toplevel_configure(160, 240, true, T)
            .expect("wm mixed b tiled configure");
        wm.configure_cases += 2;
        wm_switch_workspace(&sess, 1, &mut counts);
        model.switch(1);
        wm.workspace_switches += 1;
        let _ = wait_wm_layout(&sess, &model, "wm mixed ws2 empty");
        model.map(2);
        wm_visible_commit(
            &sess,
            &mut c,
            model.colors[2],
            &mut counts,
            "wm mixed c map",
        );
        let st = wait_wm_layout(&sess, &model, "wm mixed ws2 layout");
        wm_capture_keys(&mut model, &st);
        c.wait_toplevel_configure(320, 240, true, T)
            .expect("wm mixed c full configure");
        wm.configure_cases += 1;
        wm_switch_workspace(&sess, 0, &mut counts);
        model.switch(0);
        wm.workspace_switches += 1;
        let _ = wait_wm_layout(&sess, &model, "wm mixed back ws1");
        let mut pos = WmOutputPos::default();
        let expected = model.expected();
        let initial = wm_verify_output(
            &sess,
            Some(1),
            &expected,
            &mut pos,
            &mut counts,
            &mut wm,
            "wm mixed initial output",
        );
        let quiet = wait_wm_quiet(&sess, "wm mixed initial quiet");
        let conn_ids = field(&quiet, "active_connection_ids").to_string();
        assert_eq!(initial.epoch, 1);
        assert_wm_quiet(
            &model,
            &quiet,
            &counts,
            3,
            &conn_ids,
            3,
            &mut wm,
            "wm mixed initial",
        );
        let arena_free_initial = field_u64(&quiet, "arena_free_bytes");
        if arena {
            let arena_bytes = field_u64(&quiet, "arena_bytes");
            assert_eq!(arena_free_initial, arena_bytes - 3 * ARENA_SLOT_BYTES);
        }
        for (client, id) in [(&a, 0usize), (&b, 1), (&c, 2)] {
            client
                .overwrite_backing(wm_junk_color(model.colors[id]), WM_W, WM_H)
                .expect("wm mixed initial overwrite");
        }
        counts.overwrites += 3;
        let current_epoch = 1u64;
        let current_pid = field_u64(&quiet, "worker_pid") as u32;
        Self {
            sess,
            model,
            a,
            b,
            c,
            temp: None,
            counts,
            wm,
            pos,
            current_epoch,
            current_pid,
            conn_ids,
            arena,
            arena_free_initial,
            baseline,
        }
    }

    fn verify(&mut self, epoch: Option<u64>, expected: &[u8], what: &str) -> OutputHeader {
        wm_verify_output(
            &self.sess,
            epoch,
            expected,
            &mut self.pos,
            &mut self.counts,
            &mut self.wm,
            what,
        )
    }

    fn layout(&self, what: &str) -> BTreeMap<String, String> {
        wait_wm_layout(&self.sess, &self.model, what)
    }

    fn commit_visible(&mut self, id: usize, color: [u8; 4], what: &str) {
        match id {
            0 => {
                wm_visible_commit(&self.sess, &mut self.a, color, &mut self.counts, what);
            }
            1 => {
                wm_visible_commit(&self.sess, &mut self.b, color, &mut self.counts, what);
            }
            2 => {
                wm_visible_commit(&self.sess, &mut self.c, color, &mut self.counts, what);
            }
            3 => {
                let temp = self.temp.as_mut().expect("wm mixed temp client");
                wm_visible_commit(&self.sess, temp, color, &mut self.counts, what);
            }
            other => panic!("unexpected mixed client id {other}"),
        }
        self.model.colors[id] = color;
        let expected = self.model.expected();
        self.verify(Some(self.current_epoch), &expected, what);
        match id {
            0 => self.a.overwrite_backing(wm_junk_color(color), WM_W, WM_H),
            1 => self.b.overwrite_backing(wm_junk_color(color), WM_W, WM_H),
            2 => self.c.overwrite_backing(wm_junk_color(color), WM_W, WM_H),
            3 => self
                .temp
                .as_ref()
                .expect("wm mixed temp")
                .overwrite_backing(wm_junk_color(color), WM_W, WM_H),
            _ => unreachable!(),
        }
        .unwrap_or_else(|e| panic!("{what}: overwrite visible backing: {e}"));
        self.counts.overwrites += 1;
        let st = wait_wm_quiet(&self.sess, what);
        assert_wm_layout(&self.model, &st, what);
    }

    fn hidden_c(&mut self, color: [u8; 4], quiet: bool, what: &str) {
        let pos = self.pos;
        wm_hidden_commit(
            &self.sess,
            &mut self.c,
            &mut self.model,
            2,
            color,
            pos,
            &mut self.counts,
            &mut self.wm,
            quiet,
            what,
        );
    }

    fn switch(&mut self, ws: usize, verify_output: bool, what: &str) -> BTreeMap<String, String> {
        wm_switch_workspace(&self.sess, ws, &mut self.counts);
        self.model.switch(ws);
        self.wm.workspace_switches += 1;
        let st = self.layout(what);
        if verify_output {
            let expected = self.model.expected();
            self.verify(Some(self.current_epoch), &expected, what);
        }
        st
    }

    fn create_temp_visible(&mut self, color: [u8; 4], what: &str) {
        let mut temp = WmFixtureClient::connect(&self.sess.socket_path, true)
            .unwrap_or_else(|e| panic!("{what}: temp connect: {e}"));
        self.counts.accepted_connections += 1;
        self.model.map(3);
        wm_visible_commit(&self.sess, &mut temp, color, &mut self.counts, what);
        self.model.colors[3] = color;
        let st = wait_wm_layout(&self.sess, &self.model, what);
        wm_capture_keys(&mut self.model, &st);
        temp.overwrite_backing(wm_junk_color(color), WM_W, WM_H)
            .unwrap_or_else(|e| panic!("{what}: temp overwrite: {e}"));
        self.counts.overwrites += 1;
        let expected = self.model.expected();
        self.verify(Some(self.current_epoch), &expected, what);
        let quiet = wait_wm_quiet(&self.sess, what);
        assert_wm_layout(&self.model, &quiet, what);
        self.temp = Some(temp);
    }

    fn raw_invalid(&mut self, kind: u8, strategy: u8, what: &str) {
        let before = wait_wm_quiet(&self.sess, &format!("{what} pre"));
        let before_seq = self.sess.read_output().expect("raw pre output").0;
        assert_eq!(before_seq.seq, self.pos.seq);
        assert_eq!(before_seq.epoch, self.pos.epoch);
        let mut raw = RawXdgClient::connect(&self.sess.socket_path)
            .unwrap_or_else(|e| panic!("{what}: raw connect: {e}"));
        self.counts.accepted_connections += 1;
        if kind == 0 {
            raw.commit_solid(WM_RAW_COLOR)
                .unwrap_or_else(|e| panic!("{what}: raw commit: {e}"));
            let error = raw
                .wait_protocol_error(T)
                .unwrap_or_else(|| panic!("{what}: missing unconfigured_buffer error"));
            assert_eq!(error.0, 3, "{what}: unconfigured_buffer code");
            assert_eq!(
                error.1, "xdg_surface",
                "{what}: unconfigured_buffer interface"
            );
        } else {
            let serial = raw.initial_serial();
            match strategy % 3 {
                0 => raw.ack_serial(0).expect("raw ack 0 request"),
                1 => raw
                    .ack_serial(serial.wrapping_add(1000))
                    .expect("raw never-sent ack request"),
                _ => {
                    raw.ack_serial(serial).expect("raw valid ack request");
                    raw.ack_serial(serial).expect("raw duplicate ack request");
                }
            }
            let error = raw
                .wait_protocol_error(T)
                .unwrap_or_else(|| panic!("{what}: missing invalid_serial error"));
            assert_eq!(error.0, 4, "{what}: invalid_serial code");
            assert_eq!(error.1, "xdg_surface", "{what}: invalid_serial interface");
        }
        self.wm.configure_invalid_cases += 1;
        drop(raw);
        let disc = fast_wait_status(&self.sess, what, T, |s| {
            field_u64(s, "active_connections") == 3
                && field(s, "active_connection_ids") == self.conn_ids
                && field_u64(s, "accepted_connections") == self.counts.accepted_connections
        });
        let after = wait_wm_quiet(&self.sess, &format!("{what} post"));
        assert_eq!(
            field_u64(&after, "commits"),
            field_u64(&before, "commits"),
            "{what}: invalid raw client changed commits"
        );
        assert_eq!(
            field_u64(&after, "snapshots"),
            field_u64(&before, "snapshots"),
            "{what}: invalid raw client changed snapshots"
        );
        assert_eq!(
            field(&after, "scene_generation"),
            field(&before, "scene_generation"),
            "{what}: invalid raw client changed generation"
        );
        assert_eq!(field_u64(&disc, "active_connections"), 3);
        assert_wm_layout(&self.model, &after, what);
        let after_out = self.sess.read_output().expect("raw post output");
        assert_eq!(after_out.0.seq, self.pos.seq);
        assert_eq!(after_out.0.epoch, self.pos.epoch);
    }

    fn wait_retile_configure(&mut self, what: &str) {
        let focus_id = self.model.focus[0].expect("wm mixed ws1 focus after retile");
        let (active, inactive) = match focus_id {
            0 => (&mut self.a, &mut self.b),
            1 => (&mut self.b, &mut self.a),
            other => panic!("{what}: unexpected retiled focus id {other}"),
        };
        active
            .wait_toplevel_configure(160, 240, true, T)
            .unwrap_or_else(|e| panic!("{what}: focused retile configure: {e}"));
        inactive
            .wait_toplevel_configure(160, 240, false, T)
            .unwrap_or_else(|e| panic!("{what}: unfocused retile configure: {e}"));
        self.wm.configure_cases += 2;
    }

    fn kill_idle_restore(&mut self, what: &str) -> (Instant, BTreeMap<String, String>) {
        self.counts.spawns += 1;
        self.counts.restarts += 1;
        let t0 = Instant::now();
        kill_pid(self.current_pid);
        let next_epoch = self.current_epoch + 1;
        let st = wait_running_epoch(&self.sess, next_epoch, what);
        let expected = self.model.expected();
        let header = self.verify(Some(next_epoch), &expected, what);
        let worker_pid = field_u64(&st, "worker_pid") as u32;
        assert_ne!(worker_pid, self.current_pid, "{what}: worker pid unchanged");
        assert_eq!(header.pid, worker_pid, "{what}: recovered pid");
        self.current_epoch = next_epoch;
        self.current_pid = worker_pid;
        let quiet = wait_wm_quiet(&self.sess, what);
        (t0, quiet)
    }

    fn end_iteration(
        &mut self,
        ordinal: u64,
        verified_ms: u64,
        court: &mut CourtStats,
        trend: &mut TrendCollector,
        what: &str,
    ) {
        let quiet = wait_wm_quiet(&self.sess, what);
        assert_wm_quiet(
            &self.model,
            &quiet,
            &self.counts,
            3,
            &self.conn_ids,
            3,
            &mut self.wm,
            what,
        );
        if self.arena {
            assert_eq!(
                field_u64(&quiet, "arena_free_bytes"),
                self.arena_free_initial,
                "{what}: arena free drifted"
            );
            assert_eq!(
                field_u64(&quiet, "arena_retiring_slots"),
                0,
                "{what}: arena retiring slots"
            );
        }
        let focused_id = self.model.focus[0].expect("wm mixed ws1 focus");
        match focused_id {
            0 => wm_check_input_routing(
                &self.sess,
                &mut self.a,
                &mut [&mut self.b, &mut self.c],
                what,
            ),
            1 => wm_check_input_routing(
                &self.sess,
                &mut self.b,
                &mut [&mut self.a, &mut self.c],
                what,
            ),
            other => panic!("{what}: unexpected focused id {other}"),
        }
        court.observe_status(&quiet, self.arena);
        court.record_recovery(
            field_u64(&quiet, "last_detect_us"),
            field_u64(&quiet, "last_recover_us"),
            verified_ms,
        );
        trend.maybe_sample(ordinal, &self.sess);
    }
}

impl WmMixed {
    #[allow(clippy::type_complexity)]
    fn pause_restore(
        &mut self,
        what: &str,
    ) -> (
        Instant,
        u64,
        u32,
        PathBuf,
        BTreeMap<String, String>,
        OutputHeader,
    ) {
        self.sess.arm_fault("restore_pause");
        self.counts.spawns += 1;
        self.counts.restarts += 1;
        let t0 = Instant::now();
        kill_pid(self.current_pid);
        let next_epoch = self.current_epoch + 1;
        let marker = wait_marker_for_epoch(&self.sess, next_epoch, what);
        let paused = fast_wait_status(&self.sess, what, T, |s| {
            field_u64(s, "epoch") == next_epoch
                && field(s, "phase") == "recovering"
                && field(s, "restoring") == "1"
                && field_u64(s, "worker_pid") > 0
        });
        let paused_pid = field_u64(&paused, "worker_pid") as u32;
        assert_ne!(paused_pid, self.current_pid, "{what}: paused pid");
        let expected = self.model.expected();
        let paused_hdr = self.verify(Some(next_epoch), &expected, what);
        assert_eq!(paused_hdr.pid, paused_pid, "{what}: paused output pid");
        (t0, next_epoch, paused_pid, marker, paused, paused_hdr)
    }
}

fn run_wm_mixed_session(
    indices: &[u64],
    transport: &str,
    deadline: &Deadline,
    court: &mut CourtStats,
) {
    if indices.is_empty() || deadline.expired() {
        return;
    }
    let mut m = WmMixed::new(transport);
    let mut trend = TrendCollector::new(indices.len() as u64);
    for (ordinal, global_index) in indices.iter().enumerate() {
        if deadline.expired() {
            break;
        }
        let mut rng = SplitMix64(seed_for_wm(WmCourt::MixedAdversarial, *global_index));
        let kind = (rng.next() % 9) as u8;
        let what = format!("wm mixed kind {kind} iter {global_index}");
        match kind {
            0 => {
                // Hidden animation interleaved with an idle kill, then hidden
                // retained contents shown on switch-back.
                let pre = wait_wm_quiet(&m.sess, &format!("{what} pre"));
                let gen0 = field_u64(&pre, "scene_generation");
                let c1 = wm_seeded_color(rng.next(), Some(m.model.colors[2]));
                m.hidden_c(c1, true, &format!("{what} hidden 1"));
                let c2 = wm_seeded_color(rng.next(), Some(m.model.colors[2]));
                m.hidden_c(c2, true, &format!("{what} hidden 2"));
                assert_eq!(
                    field_u64(&m.sess.status(), "scene_generation"),
                    gen0,
                    "{what}: hidden animation bumped generation"
                );
                let (t0, quiet) = m.kill_idle_restore(&format!("{what} recovery"));
                assert_eq!(
                    field_u64(&quiet, "scene_generation"),
                    gen0,
                    "{what}: recovery bumped generation"
                );
                assert_wm_layout(&m.model, &quiet, &what);
                let _ = m.switch(1, true, &format!("{what} switch ws2"));
                let st2 = wait_wm_quiet(&m.sess, &format!("{what} ws2 quiet"));
                assert_eq!(field_u64(&st2, "scene_generation"), gen0 + 1);
                assert_wm_layout(&m.model, &st2, &what);
                let _ = m.switch(0, true, &format!("{what} switch ws1"));
                let st3 = wait_wm_quiet(&m.sess, &format!("{what} ws1 quiet"));
                assert_eq!(field_u64(&st3, "scene_generation"), gen0 + 2);
                assert_wm_layout(&m.model, &st3, &what);
                m.end_iteration(
                    ordinal as u64,
                    t0.elapsed().as_millis() as u64,
                    court,
                    &mut trend,
                    &what,
                );
            }
            1 => {
                // One workspace switch during paused Hello restoration.
                let (t0, next_epoch, _paused_pid, marker, paused, paused_hdr) =
                    m.pause_restore(&format!("{what} paused"));
                let gen_paused = field_u64(&paused, "scene_generation");
                let st = m.switch(1, false, &format!("{what} switch during restore"));
                assert_eq!(field(&st, "restoring"), "1");
                assert_eq!(field(&st, "scene_pending"), "1");
                assert_eq!(field(&st, "pending_scene_callbacks"), "0");
                assert_eq!(field(&st, "wm_tx_pending"), "0");
                assert_eq!(field_u64(&st, "scene_generation"), gen_paused + 1);
                assert_wm_layout(&m.model, &st, &what);
                assert_eq!(
                    m.sess.read_output().expect("wm mixed output").0.seq,
                    paused_hdr.seq
                );
                release_marker(&marker);
                let expected = m.model.expected();
                let final_hdr = m.verify(Some(next_epoch), &expected, &format!("{what} final"));
                assert_eq!(final_hdr.seq, paused_hdr.seq + 1);
                let st_run = wait_running_epoch(&m.sess, next_epoch, &what);
                let worker_pid = field_u64(&st_run, "worker_pid") as u32;
                assert_ne!(worker_pid, m.current_pid, "{what}: pid unchanged");
                m.current_epoch = next_epoch;
                m.current_pid = worker_pid;
                assert_eq!(final_hdr.pid, worker_pid);
                let quiet = wait_wm_quiet(&m.sess, &what);
                assert_eq!(field_u64(&quiet, "scene_generation"), gen_paused + 1);
                assert_wm_layout(&m.model, &quiet, &what);
                let _ = m.switch(0, true, &format!("{what} back ws1"));
                let back = wait_wm_quiet(&m.sess, &what);
                assert_eq!(field_u64(&back, "scene_generation"), gen_paused + 2);
                assert_wm_layout(&m.model, &back, &what);
                m.end_iteration(
                    ordinal as u64,
                    t0.elapsed().as_millis() as u64,
                    court,
                    &mut trend,
                    &what,
                );
            }
            2 => {
                // Repeated alternating switches during restoration coalesce to
                // one final atomic scene frame.
                let (t0, next_epoch, _paused_pid, marker, paused, paused_hdr) =
                    m.pause_restore(&format!("{what} paused"));
                let gen_paused = field_u64(&paused, "scene_generation");
                let coalesced_paused = field_u64(&paused, "scene_coalesced");
                for (i, ws) in [1usize, 0, 1, 0, 1].into_iter().enumerate() {
                    let step = (i + 1) as u64;
                    let st = m.switch(ws, false, &format!("{what} switch {step}"));
                    assert_eq!(field(&st, "restoring"), "1");
                    assert_eq!(field(&st, "scene_pending"), "1");
                    assert_eq!(field(&st, "pending_scene_callbacks"), "0");
                    assert_eq!(field(&st, "wm_tx_pending"), "0");
                    assert_eq!(field_u64(&st, "scene_generation"), gen_paused + step);
                    assert_wm_layout(&m.model, &st, &what);
                    assert_eq!(
                        m.sess.read_output().expect("wm mixed output").0.seq,
                        paused_hdr.seq
                    );
                }
                let st_after = m.sess.status();
                assert_eq!(
                    field_u64(&st_after, "scene_coalesced"),
                    coalesced_paused + 4,
                    "{what}: repeated restoration switches did not coalesce"
                );
                release_marker(&marker);
                let expected = m.model.expected();
                let final_hdr = m.verify(Some(next_epoch), &expected, &format!("{what} final"));
                assert_eq!(final_hdr.seq, paused_hdr.seq + 1);
                let st_run = wait_running_epoch(&m.sess, next_epoch, &what);
                let worker_pid = field_u64(&st_run, "worker_pid") as u32;
                assert_ne!(worker_pid, m.current_pid, "{what}: pid unchanged");
                m.current_epoch = next_epoch;
                m.current_pid = worker_pid;
                assert_eq!(final_hdr.pid, worker_pid);
                let quiet = wait_wm_quiet(&m.sess, &what);
                assert_eq!(field_u64(&quiet, "scene_generation"), gen_paused + 5);
                assert_wm_layout(&m.model, &quiet, &what);
                let _ = m.switch(0, true, &format!("{what} back ws1"));
                let back = wait_wm_quiet(&m.sess, &what);
                assert_eq!(field_u64(&back, "scene_generation"), gen_paused + 6);
                assert_wm_layout(&m.model, &back, &what);
                m.end_iteration(
                    ordinal as u64,
                    t0.elapsed().as_millis() as u64,
                    court,
                    &mut trend,
                    &what,
                );
            }
            3 => {
                // Live visible update + swap + focus change, then idle kill.
                let focus_id = m.model.focus[0].expect("wm mixed focus");
                let color = wm_seeded_color(rng.next(), Some(m.model.colors[focus_id]));
                m.commit_visible(focus_id, color, &format!("{what} live update"));
                let pre = wait_wm_quiet(&m.sess, &what);
                let gen0 = field_u64(&pre, "scene_generation");
                let swap_next = (rng.next() & 1) == 0;
                wm_swap(&m.sess, swap_next, &mut m.counts);
                m.model.swap_step(!swap_next);
                m.wm.swap_commands += 1;
                let _ = m.layout(&format!("{what} swap layout"));
                let expected = m.model.expected();
                m.verify(
                    Some(m.current_epoch),
                    &expected,
                    &format!("{what} swap output"),
                );
                let st_swap = wait_wm_quiet(&m.sess, &what);
                assert_eq!(field_u64(&st_swap, "scene_generation"), gen0 + 1);
                assert_wm_layout(&m.model, &st_swap, &what);
                let old_focus = m.model.focus[0].expect("wm mixed old focus");
                let focus_next = (rng.next() & 1) == 0;
                wm_focus(&m.sess, focus_next, &mut m.counts);
                m.model.focus_step(!focus_next);
                m.wm.focus_commands += 1;
                let st_focus = wait_wm_layout(&m.sess, &m.model, &format!("{what} focus"));
                let new_focus = m.model.focus[0].expect("wm mixed new focus");
                assert_ne!(new_focus, old_focus, "{what}: focus did not change");
                let (_, _, nw, nh) = m.model.geometry(0, new_focus);
                let (_, _, ow, oh) = m.model.geometry(0, old_focus);
                match new_focus {
                    0 => {
                        m.a.wait_toplevel_configure(nw as i32, nh as i32, true, T)
                            .expect("wm mixed a active configure")
                    }
                    1 => {
                        m.b.wait_toplevel_configure(nw as i32, nh as i32, true, T)
                            .expect("wm mixed b active configure")
                    }
                    _ => panic!("{what}: bad focus id"),
                }
                match old_focus {
                    0 => {
                        m.a.wait_toplevel_configure(ow as i32, oh as i32, false, T)
                            .expect("wm mixed a inactive configure")
                    }
                    1 => {
                        m.b.wait_toplevel_configure(ow as i32, oh as i32, false, T)
                            .expect("wm mixed b inactive configure")
                    }
                    _ => panic!("{what}: bad old focus id"),
                }
                m.wm.configure_cases += 2;
                assert_eq!(
                    field_u64(&st_focus, "scene_generation"),
                    gen0 + 1,
                    "{what}: focus change bumped generation"
                );
                let out = m.sess.read_output().expect("wm mixed focus output");
                assert_eq!(out.0.seq, m.pos.seq);
                assert_eq!(out.0.epoch, m.pos.epoch);
                let (t0, quiet) = m.kill_idle_restore(&format!("{what} recovery"));
                assert_eq!(field_u64(&quiet, "scene_generation"), gen0 + 1);
                assert_wm_layout(&m.model, &quiet, &what);
                m.end_iteration(
                    ordinal as u64,
                    t0.elapsed().as_millis() as u64,
                    court,
                    &mut trend,
                    &what,
                );
            }
            4 => {
                // Destroy a visible third window during paused restoration: the
                // removal and re-tile coalesce into one pending scene.
                let temp_color = wm_seeded_color(rng.next(), Some(m.model.colors[3]));
                m.create_temp_visible(temp_color, &format!("{what} temp map"));
                let (t0, next_epoch, _paused_pid, marker, paused, paused_hdr) =
                    m.pause_restore(&format!("{what} paused"));
                let gen_paused = field_u64(&paused, "scene_generation");
                let mut temp = m.temp.take().expect("{what}: temp client");
                temp.destroy_surface()
                    .unwrap_or_else(|e| panic!("{what}: destroy temp surface: {e}"));
                m.model.remove(3);
                let st = m.layout(&format!("{what} destroy layout"));
                assert_eq!(field(&st, "restoring"), "1");
                assert_eq!(field(&st, "scene_pending"), "1");
                assert_eq!(field(&st, "pending_scene_callbacks"), "0");
                assert_eq!(field(&st, "wm_tx_pending"), "0");
                assert_eq!(field_u64(&st, "wm_windows"), 3);
                assert_eq!(field_u64(&st, "workspace"), 1);
                assert_eq!(field_u64(&st, "active_connections"), 4);
                assert_eq!(field_u64(&st, "scene_generation"), gen_paused + 1);
                assert_wm_layout(&m.model, &st, &what);
                m.wait_retile_configure(&what);
                assert_eq!(
                    m.sess.read_output().expect("wm mixed output").0.seq,
                    paused_hdr.seq
                );
                release_marker(&marker);
                let expected = m.model.expected();
                let final_hdr = m.verify(Some(next_epoch), &expected, &format!("{what} final"));
                assert_eq!(final_hdr.seq, paused_hdr.seq + 1);
                let st_run = wait_running_epoch(&m.sess, next_epoch, &what);
                let worker_pid = field_u64(&st_run, "worker_pid") as u32;
                assert_ne!(worker_pid, m.current_pid, "{what}: pid unchanged");
                m.current_epoch = next_epoch;
                m.current_pid = worker_pid;
                assert_eq!(final_hdr.pid, worker_pid);
                drop(temp);
                let _ = fast_wait_status(&m.sess, &what, T, |s| {
                    field_u64(s, "active_connections") == 3
                        && field(s, "active_connection_ids") == m.conn_ids
                        && field_u64(s, "accepted_connections") == m.counts.accepted_connections
                });
                let quiet = wait_wm_quiet(&m.sess, &what);
                assert_eq!(field_u64(&quiet, "scene_generation"), gen_paused + 1);
                assert_wm_layout(&m.model, &quiet, &what);
                m.end_iteration(
                    ordinal as u64,
                    t0.elapsed().as_millis() as u64,
                    court,
                    &mut trend,
                    &what,
                );
            }
            5 => {
                // Disconnect a visible third window during paused restoration.
                let temp_color = wm_seeded_color(rng.next(), Some(m.model.colors[3]));
                m.create_temp_visible(temp_color, &format!("{what} temp map"));
                let (t0, next_epoch, _paused_pid, marker, paused, paused_hdr) =
                    m.pause_restore(&format!("{what} paused"));
                let gen_paused = field_u64(&paused, "scene_generation");
                let temp = m.temp.take().expect("{what}: temp client");
                drop(temp);
                m.model.remove(3);
                let st = fast_wait_status(&m.sess, &what, T, |s| {
                    field_u64(s, "active_connections") == 3
                        && field_u64(s, "wm_windows") == 3
                        && field(s, "restoring") == "1"
                        && field(s, "scene_pending") == "1"
                });
                assert_eq!(field(&st, "pending_scene_callbacks"), "0");
                assert_eq!(field(&st, "wm_tx_pending"), "0");
                assert_eq!(field_u64(&st, "workspace"), 1);
                assert_eq!(field(&st, "active_connection_ids"), m.conn_ids.as_str());
                assert_eq!(
                    field_u64(&st, "accepted_connections"),
                    m.counts.accepted_connections
                );
                assert_eq!(field_u64(&st, "scene_generation"), gen_paused + 1);
                assert_wm_layout(&m.model, &st, &what);
                m.wait_retile_configure(&what);
                assert_eq!(
                    m.sess.read_output().expect("wm mixed output").0.seq,
                    paused_hdr.seq
                );
                release_marker(&marker);
                let expected = m.model.expected();
                let final_hdr = m.verify(Some(next_epoch), &expected, &format!("{what} final"));
                assert_eq!(final_hdr.seq, paused_hdr.seq + 1);
                let st_run = wait_running_epoch(&m.sess, next_epoch, &what);
                let worker_pid = field_u64(&st_run, "worker_pid") as u32;
                assert_ne!(worker_pid, m.current_pid, "{what}: pid unchanged");
                m.current_epoch = next_epoch;
                m.current_pid = worker_pid;
                assert_eq!(final_hdr.pid, worker_pid);
                let quiet = wait_wm_quiet(&m.sess, &what);
                assert_eq!(field_u64(&quiet, "scene_generation"), gen_paused + 1);
                assert_wm_layout(&m.model, &quiet, &what);
                m.end_iteration(
                    ordinal as u64,
                    t0.elapsed().as_millis() as u64,
                    court,
                    &mut trend,
                    &what,
                );
            }
            6 => {
                // Invalid configure/ack: unconfigured buffer commit (code 3).
                let pre = wait_wm_quiet(&m.sess, &format!("{what} pre"));
                let gen0 = field_u64(&pre, "scene_generation");
                m.raw_invalid(0, 0, &format!("{what} raw"));
                assert_wm_layout(&m.model, &m.sess.status(), &what);
                let (t0, quiet) = m.kill_idle_restore(&format!("{what} recovery"));
                assert_eq!(field_u64(&quiet, "scene_generation"), gen0);
                assert_wm_layout(&m.model, &quiet, &what);
                m.end_iteration(
                    ordinal as u64,
                    t0.elapsed().as_millis() as u64,
                    court,
                    &mut trend,
                    &what,
                );
            }
            7 => {
                // Invalid configure/ack serial (zero/never-sent/duplicate, code 4).
                let pre = wait_wm_quiet(&m.sess, &format!("{what} pre"));
                let gen0 = field_u64(&pre, "scene_generation");
                let strategy = (rng.next() % 3) as u8;
                m.raw_invalid(1, strategy, &format!("{what} raw"));
                assert_wm_layout(&m.model, &m.sess.status(), &what);
                let (t0, quiet) = m.kill_idle_restore(&format!("{what} recovery"));
                assert_eq!(field_u64(&quiet, "scene_generation"), gen0);
                assert_wm_layout(&m.model, &quiet, &what);
                m.end_iteration(
                    ordinal as u64,
                    t0.elapsed().as_millis() as u64,
                    court,
                    &mut trend,
                    &what,
                );
            }
            8 => {
                // Kill the paused worker while a workspace switch is pending in
                // the restoration scene transaction; replacement restores it.
                let (t0, next_epoch, _paused_pid, marker, paused, paused_hdr) =
                    m.pause_restore(&format!("{what} paused"));
                let gen_paused = field_u64(&paused, "scene_generation");
                let st = m.switch(1, false, &format!("{what} switch during restore"));
                assert_eq!(field(&st, "restoring"), "1");
                assert_eq!(field(&st, "scene_pending"), "1");
                assert_eq!(field(&st, "pending_scene_callbacks"), "0");
                assert_eq!(field(&st, "wm_tx_pending"), "0");
                assert_eq!(field_u64(&st, "scene_generation"), gen_paused + 1);
                assert_wm_layout(&m.model, &st, &what);
                assert_eq!(
                    m.sess.read_output().expect("wm mixed output").0.seq,
                    paused_hdr.seq
                );
                let paused_pid = field_u64(&paused, "worker_pid") as u32;
                m.wm.pending_window_kills += 1;
                m.counts.spawns += 1;
                m.counts.restarts += 1;
                let before_kill = m.sess.status();
                assert_eq!(field_u64(&before_kill, "epoch"), next_epoch);
                assert_eq!(field(&before_kill, "restoring"), "1");
                assert_eq!(field(&before_kill, "scene_pending"), "1");
                assert_eq!(field_u64(&before_kill, "worker_pid"), u64::from(paused_pid));
                kill_pid(paused_pid);
                let final_epoch = next_epoch + 1;
                let st_run = wait_running_epoch(&m.sess, final_epoch, &what);
                let final_pid = field_u64(&st_run, "worker_pid") as u32;
                assert_ne!(final_pid, paused_pid, "{what}: paused pid unchanged");
                assert_ne!(final_pid, m.current_pid, "{what}: old pid unchanged");
                let expected = m.model.expected();
                let final_hdr = m.verify(Some(final_epoch), &expected, &format!("{what} final"));
                assert_eq!(final_hdr.pid, final_pid);
                m.current_epoch = final_epoch;
                m.current_pid = final_pid;
                let quiet = wait_wm_quiet(&m.sess, &what);
                assert_eq!(field_u64(&quiet, "scene_generation"), gen_paused + 1);
                assert_wm_layout(&m.model, &quiet, &what);
                assert_wm_quiet(
                    &m.model,
                    &quiet,
                    &m.counts,
                    3,
                    &m.conn_ids,
                    3,
                    &mut m.wm,
                    &what,
                );
                let _ = m.switch(0, true, &format!("{what} back ws1"));
                let back = wait_wm_quiet(&m.sess, &what);
                assert_eq!(field_u64(&back, "scene_generation"), gen_paused + 2);
                assert_wm_layout(&m.model, &back, &what);
                let _ = marker;
                m.end_iteration(
                    ordinal as u64,
                    t0.elapsed().as_millis() as u64,
                    court,
                    &mut trend,
                    &what,
                );
            }
            _ => unreachable!(),
        }
    }
    let final_status = wait_wm_quiet(&m.sess, "wm mixed final quiet");
    let WmMixed {
        mut sess,
        baseline,
        counts,
        wm,
        ..
    } = m;
    finish_session(
        court,
        counts,
        &baseline,
        &final_status,
        trend,
        &format!("wm_mixed_{transport}"),
    );
    court.wm.merge(&wm);
    sess.quit();
}

fn run_wm_mixed_court(range: Range<u64>, deadline: &Deadline, court: &mut CourtStats) {
    if range.is_empty() || deadline.expired() {
        return;
    }
    let copy: Vec<u64> = range.clone().filter(|idx| idx % 2 == 0).collect();
    let arena: Vec<u64> = range.clone().filter(|idx| idx % 2 == 1).collect();
    if !copy.is_empty() && !deadline.expired() {
        run_wm_mixed_session(&copy, "copy", deadline, court);
    }
    if !arena.is_empty() && !deadline.expired() {
        run_wm_mixed_session(&arena, "arena", deadline, court);
    }
}

// ---------------------------------------------------------------------------
// Integrated new-path suite (D57). Seven courts, 100,000 recoveries total.
// ---------------------------------------------------------------------------

const INTEGRATED_THEME_PATH: &str = "/usr/share/omarchy/themes/tokyo-night/colors.toml";
const INT_KEY_A: u32 = 30;
const INT_KEY_B: u32 = 48;
const INT_KEY_X: u32 = 45;
const INT_KEY_1: u32 = 2;
const INT_KEY_2: u32 = 3;
const INT_MOD_ALT: u32 = 8;
const INT_ANCHOR_TOP_LEFT: u32 = 1 | 4;
const INT_ANCHOR_TOP_SIDES: u32 = 1 | 4 | 8;
const SECURE_BLANK: [u8; 4] = [0x00, 0x00, 0x00, 0xFF];
const INT_SAT_ATTEMPTS: usize = 66; // > MAX_IN_FLIGHT (64)

#[derive(Clone)]
struct ThemeExpect {
    bg: [u8; 4],
    bg_hex: String,
    fg_hex: String,
    accent_hex: String,
}

fn load_theme(path: &Path) -> ThemeExpect {
    let text = fs::read_to_string(path).expect("read pinned theme");
    let colors = parse_omarchy_colors(&text).expect("parse pinned theme");
    let bg = rgb_to_xrgb_bytes(colors.background);
    let fg = rgb_to_xrgb_bytes(colors.foreground);
    let accent = rgb_to_xrgb_bytes(colors.accent);
    let _ = (fg, accent);
    ThemeExpect {
        bg,
        bg_hex: xrgb_bytes_to_hex(bg),
        fg_hex: xrgb_bytes_to_hex(fg),
        accent_hex: xrgb_bytes_to_hex(accent),
    }
}

fn integrated_scene_bg(bg: [u8; 4], layers: &[SolidLayer]) -> Vec<u8> {
    let mut out = vec![0u8; (OUTPUT_WIDTH * 240 * 4) as usize];
    let base = [bg[0], bg[1], bg[2], 0xFF];
    for chunk in out.as_chunks_mut::<4>().0 {
        chunk.copy_from_slice(&base);
    }
    for layer in layers {
        let w = layer.tile_w.min(layer.src_w) as i32;
        let h = layer.tile_h.min(layer.src_h) as i32;
        for oy in layer.y..layer.y.saturating_add(h) {
            if !(0..240).contains(&oy) {
                continue;
            }
            for ox in layer.x..layer.x.saturating_add(w) {
                if ox < 0 || ox >= OUTPUT_WIDTH as i32 {
                    continue;
                }
                let i = ((oy as usize) * OUTPUT_WIDTH as usize + ox as usize) * 4;
                out[i] = layer.color[0];
                out[i + 1] = layer.color[1];
                out[i + 2] = layer.color[2];
                out[i + 3] = 0xFF;
            }
        }
    }
    out
}

fn int_full_scene(color: [u8; 4]) -> Vec<u8> {
    expected_solid_scene(&[SolidLayer {
        x: 0,
        y: 0,
        tile_w: OUTPUT_WIDTH,
        tile_h: 240,
        src_w: OUTPUT_WIDTH,
        src_h: 240,
        color,
    }])
}

fn int_color(seed: u64, avoid: &[[u8; 4]]) -> [u8; 4] {
    let v = mix64(seed);
    let mut color = [
        ((v & 0xFF) as u8) | 1,
        (((v >> 8) & 0xFF) as u8) | 1,
        (((v >> 16) & 0xFF) as u8) | 1,
        0xFF,
    ];
    while avoid.contains(&color) || color == SECURE_BLANK {
        color[0] = color[0].wrapping_add(0x35);
        color[1] ^= 0x29;
        color[2] = color[2].wrapping_add(0x47);
    }
    color
}

fn int_ctl_ok(sess: &SessionProc, command: &str) -> String {
    let response = sess.ctl(command);
    assert!(
        response.starts_with("ok"),
        "ctl {command:?} failed: {response}"
    );
    response
}

fn int_synth_modifiers(sess: &SessionProc, depressed: u32) {
    let response = int_ctl_ok(sess, &format!("synthetic-modifiers {depressed} 0 0 0"));
    assert!(
        response.contains("applied") || response.contains("no-focus"),
        "modifiers unexpected: {response}"
    );
}

fn int_synth_key(sess: &SessionProc, keycode: u32) -> String {
    let press = int_ctl_ok(sess, &format!("synthetic-key {keycode} pressed"));
    let release = int_ctl_ok(sess, &format!("synthetic-key {keycode} released"));
    assert!(
        press.contains("applied") || press.contains("consumed") || press.contains("no-focus"),
        "key press {keycode} unexpected: {press}"
    );
    assert!(
        release.contains("applied") || release.contains("consumed") || release.contains("no-focus"),
        "key release {keycode} unexpected: {release}"
    );
    press
}

fn int_shortcut(sess: &SessionProc, depressed: u32, keycode: u32, counts: &mut Counts) {
    int_synth_modifiers(sess, depressed);
    let press = int_ctl_ok(sess, &format!("synthetic-key {keycode} pressed"));
    assert!(
        press.contains("consumed"),
        "bound key {keycode} press not consumed: {press}"
    );
    let release = int_ctl_ok(sess, &format!("synthetic-key {keycode} released"));
    assert!(
        release.contains("consumed"),
        "bound key {keycode} release not consumed: {release}"
    );
    int_synth_modifiers(sess, 0);
    counts.wm_commands += 1;
}

fn int_wait_phase(sess: &SessionProc, phase: &str, what: &str) -> BTreeMap<String, String> {
    let expect_locked = phase != "unlocked";
    fast_wait_status(sess, what, T, |s| {
        field(s, "lock_phase") == phase
            && field(s, "locked") == if expect_locked { "1" } else { "0" }
    })
}

fn int_wait_quiet(sess: &SessionProc, what: &str) -> BTreeMap<String, String> {
    fast_wait_status(sess, what, T, |s| {
        field(s, "phase") == "running"
            && field(s, "restoring") == "0"
            && field(s, "in_flight") == "0"
            && field(s, "pending_callbacks") == "0"
            && field(s, "pending_removes") == "0"
            && field(s, "retired_workers") == "0"
    })
}

fn int_wait_allow_output(
    sess: &SessionProc,
    min_epoch: u64,
    allowed: &[Vec<u8>],
    what: &str,
) -> OutputHeader {
    let deadline = Instant::now() + T;
    loop {
        if let Some((header, pixels)) = sess.read_output() {
            if header.epoch >= min_epoch && header.seq > 0 && allowed.iter().any(|p| p == &pixels) {
                return header;
            }
        }
        if Instant::now() >= deadline {
            let got = sess.read_output();
            let header = got.as_ref().map(|(h, _)| h);
            let sample = got.as_ref().map(|(_, p)| p[..p.len().min(4)].to_vec());
            let want: Vec<u8> = allowed
                .first()
                .map(|p| p[..p.len().min(4)].to_vec())
                .unwrap_or_default();
            let st = sess.status();
            panic!(
                "timeout waiting for allowed output {what}: header={header:?} got={sample:?} want={want:?} phase={} lock_phase={} locked={} restoring={} in_flight={} state_gen={} scene_gen={} last_error={} accepted={} active={} presenter={}",
                field(&st, "phase"),
                field(&st, "lock_phase"),
                field(&st, "locked"),
                field(&st, "restoring"),
                field(&st, "in_flight"),
                field(&st, "scene_acked_generation"),
                field(&st, "scene_generation"),
                field(&st, "last_worker_error"),
                field(&st, "accepted_connections"),
                field(&st, "active_connection_ids"),
                field(&st, "worker_presenter")
            );
        }
        std::thread::sleep(POLL);
    }
}

fn int_wait_output_pixels(
    sess: &SessionProc,
    min_epoch: u64,
    expected: &[u8],
    what: &str,
) -> OutputHeader {
    int_wait_allow_output(sess, min_epoch, &[expected.to_vec()], what)
}

fn int_check_output_allowed(
    sess: &SessionProc,
    allowed: &[Vec<u8>],
    forbidden: &mut u64,
    what: &str,
) {
    if let Some((header, pixels)) = sess.read_output() {
        if !allowed.iter().any(|p| p == &pixels) {
            *forbidden += 1;
            panic!(
                "{what}: forbidden frame observed at epoch {} seq {} (bytes sample {:?})",
                header.epoch,
                header.seq,
                &pixels[..pixels.len().min(8)]
            );
        }
    } else {
        panic!("{what}: output unreadable while checking allowed frames");
    }
}

fn int_parse_nonce(response: &str) -> u64 {
    response
        .lines()
        .find_map(|line| {
            let trimmed = line.trim();
            let start = trimmed.find("nonce=")? + "nonce=".len();
            trimmed[start..]
                .split_whitespace()
                .next()
                .and_then(|value| value.parse::<u64>().ok())
        })
        .unwrap_or_else(|| panic!("missing ctl nonce in {response:?}"))
}

fn int_key_press_release(sess: &SessionProc, key: u32) {
    int_synth_key(sess, key);
}

fn int_connect_seat(sess: &SessionProc) -> FixtureClient {
    let mut client = FixtureClient::connect_with_seat(&sess.socket_path, 5).expect("seat client");
    client.wait_seat_capabilities(T).expect("seat caps");
    client.wait_keymap_count(1, T).expect("keymap");
    client
}

fn int_commit_fixture(client: &mut FixtureClient, frame: u32, counts: &mut Counts, what: &str) {
    let before_release = client.released_count();
    let seq = client
        .begin_frame(frame)
        .unwrap_or_else(|e| panic!("{what}: begin frame {frame}: {e}"));
    client
        .wait_callback(seq, T)
        .unwrap_or_else(|e| panic!("{what}: callback: {e}"));
    assert_eq!(client.callback_count(seq), 1, "{what}: callback once");
    client
        .wait_released(before_release + 1, T)
        .unwrap_or_else(|e| panic!("{what}: release: {e}"));
    assert_eq!(
        client.released_count(),
        before_release + 1,
        "{what}: release count"
    );
    counts.commits += 1;
    counts.callbacks += 1;
    counts.releases += 1;
}

fn int_assert_status_deltas(
    baseline: &BTreeMap<String, String>,
    final_status: &BTreeMap<String, String>,
    hits: &IntegratedCounts,
    what: &str,
) {
    let checks: [(&str, u64, u64); 12] = [
        (
            "lock_unlocks",
            hits.lock_unlocks,
            delta(baseline, final_status, "lock_unlocks"),
        ),
        (
            "lock_takeovers",
            hits.lock_takeovers,
            delta(baseline, final_status, "lock_takeovers"),
        ),
        (
            "lock_takeover_authorized",
            hits.lock_takeover_authorized,
            delta(baseline, final_status, "lock_takeover_authorized"),
        ),
        (
            "lock_takeover_rejected_auth",
            hits.lock_takeover_rejected_auth,
            delta(baseline, final_status, "lock_takeover_rejected_auth"),
        ),
        (
            "lock_takeover_challenges",
            hits.lock_takeover_challenges,
            delta(baseline, final_status, "lock_takeover_challenges"),
        ),
        (
            "lock_rejected_requests",
            hits.lock_rejected_requests,
            delta(baseline, final_status, "lock_rejected_requests"),
        ),
        (
            "lock_rejected_unauthorized",
            hits.lock_rejected_unauthorized,
            delta(baseline, final_status, "lock_rejected_unauthorized"),
        ),
        (
            "lock_surface_commits",
            hits.lock_surface_commits,
            delta(baseline, final_status, "lock_surface_commits"),
        ),
        (
            "input_source_accepted",
            hits.input_source_accepted,
            delta(baseline, final_status, "input_source_accepted"),
        ),
        (
            "input_source_rejected",
            hits.input_source_rejected,
            delta(baseline, final_status, "input_source_rejected"),
        ),
        (
            "input_source_disconnects",
            hits.input_source_disconnects,
            delta(baseline, final_status, "input_source_disconnects"),
        ),
        (
            "input_source_events",
            hits.input_source_events,
            delta(baseline, final_status, "input_source_events"),
        ),
    ];
    for (key, expected, observed) in checks {
        assert_eq!(
            observed, expected,
            "{what}: integrated status delta {key} expected {expected} observed {observed}"
        );
    }
}

fn int_finish_session(
    court: &mut CourtStats,
    counts: Counts,
    baseline: &BTreeMap<String, String>,
    final_status: &BTreeMap<String, String>,
    trend: TrendCollector,
    hits: &IntegratedCounts,
    what: &str,
) {
    assert_observed_matches(&observed_delta(baseline, final_status), &counts, what);
    int_assert_status_deltas(baseline, final_status, hits, what);
    finish_session(court, counts, baseline, final_status, trend, what);
}

struct FakeBroker {
    stream: UnixStream,
}

impl FakeBroker {
    fn connect(sess: &SessionProc) -> Self {
        let stream = UnixStream::connect(sess.input_socket_path()).expect("connect input.sock");
        let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
        Self { stream }
    }

    fn hello(&mut self, caps: &str, name: &str) {
        self.send(&format!("hello caps={caps} name={name}"));
    }

    fn send(&mut self, line: &str) {
        self.stream
            .write_all(line.as_bytes())
            .and_then(|_| self.stream.write_all(b"\n"))
            .and_then(|_| self.stream.flush())
            .unwrap_or_else(|e| panic!("send {line:?}: {e}"));
    }

    fn raw(&mut self, bytes: &[u8]) {
        self.stream.write_all(bytes).expect("raw write");
        self.stream.flush().expect("raw flush");
    }

    fn disconnect(self) {
        let _ = self.stream.shutdown(Shutdown::Both);
    }
}

fn int_run_adapter(sess: &SessionProc, args: &[&str]) -> (bool, String, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_pikes"))
        .arg("omarchy-adapter")
        .arg("--runtime-dir")
        .arg(&sess.runtime_dir)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .expect("run pikes omarchy-adapter");
    (
        output.status.success(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

fn int_adapter_once(sess: &SessionProc) -> String {
    let (ok, stdout, stderr) = int_run_adapter(sess, &["--once"]);
    assert!(ok, "adapter --once failed: {stderr}");
    assert!(
        stdout.starts_with("{\"type\":\"state\""),
        "unexpected adapter state: {stdout}"
    );
    stdout
}

fn int_assert_no_forbidden(hits: &IntegratedCounts, what: &str) {
    assert_eq!(
        hits.forbidden_frames(),
        0,
        "{what}: forbidden/leaked frames observed: lock={} layer={} mixed={}",
        hits.lock_forbidden_frames,
        hits.layer_forbidden_frames,
        hits.mixed_forbidden_frames
    );
}

// Court 21: fail-closed lock cycles with worker kill (idle and active/
// recovering), exact lock/ordinary restoration, input isolation and stale/
// duplicate completion rejection while locked.
fn run_integrated_lock_cycles(range: Range<u64>, deadline: &Deadline, court: &mut CourtStats) {
    if range.is_empty() || deadline.expired() {
        return;
    }
    let len = range_len(&range);
    let mut sess = SessionProc::launch(1000, 3000, None);
    wait_running_epoch(&sess, 1, "integrated lock initial running");
    let baseline = sess.status();
    let mut counts = Counts::default();
    let mut hits = IntegratedCounts::default();
    let mut ordinary = int_connect_seat(&sess);
    counts.accepted_connections += 1;
    let mut ordinary_frame = 1u32;
    int_commit_fixture(
        &mut ordinary,
        ordinary_frame,
        &mut counts,
        "lock ordinary initial",
    );
    let init = int_wait_output_pixels(
        &sess,
        1,
        &expected_output(ordinary_frame),
        "lock ordinary initial",
    );
    let ordinary_id = sess.status()["active_connection_ids"].clone();
    assert_eq!(ordinary_id, "1", "lock ordinary connection id");
    assert_eq!(init.pid, field_u64(&baseline, "worker_pid") as u32);
    let mut current_epoch = 1u64;
    let mut current_pid = field_u64(&baseline, "worker_pid") as u32;
    let mut trend = TrendCollector::new(len);

    for (ordinal, global_index) in range.enumerate() {
        if deadline.expired() {
            break;
        }
        let mut rng = SplitMix64(seed_for_integrated(
            IntegratedCourt::LockCycles,
            global_index,
        ));
        let mode = rng.next() % 3;
        let lock_color = int_color(rng.next(), &[SECURE_BLANK]);
        let lock_color2 = int_color(rng.next(), &[SECURE_BLANK, lock_color]);
        let hidden_commit = (rng.next() & 3) == 0;
        let input_check = (rng.next() & 3) == 0;
        let trigger = Instant::now();
        let mut lock =
            LockFixtureClient::connect(&sess.lock_socket_path, input_check).expect("lock client");
        counts.accepted_connections += 1;
        lock.request_lock().expect("request lock");
        lock.get_lock_surface().expect("get lock surface");
        let configure = lock.wait_lock_configure(T).expect("lock configure");
        assert_ne!(configure.serial, 0, "lock configure serial");
        assert_eq!((configure.width, configure.height), (320, 240));
        assert_eq!(lock.lock_locked_count(), 0, "locked before commit");
        let engaging = fast_wait_status(&sess, "lock engaging", T, |s| {
            field(s, "lock_phase") == "engaging"
                && field(s, "locked") == "1"
                && field_u64(s, "lock_outputs_secure_verified") == 0
        });
        let _ = engaging;
        int_wait_output_pixels(
            &sess,
            current_epoch,
            &int_full_scene(SECURE_BLANK),
            "secure blank while engaging",
        );
        lock.ack_configure(configure.serial).expect("ack configure");
        lock.commit_lock_solid(lock_color, 320, 240, T)
            .expect("lock commit");
        lock.wait_locked(T).expect("locked event");
        assert_eq!(lock.lock_locked_count(), 1, "locked once");
        let locked = fast_wait_status(&sess, "lock locked", T, |s| {
            field(s, "lock_phase") == "locked"
                && field(s, "locked") == "1"
                && field_u64(s, "lock_outputs_secure_verified") == 1
                && field_u64(s, "lock_content_layers") == 1
        });
        assert_eq!(field_u64(&locked, "lock_surfaces"), 1);
        hits.lock_surface_commits += 1;
        int_wait_output_pixels(
            &sess,
            current_epoch,
            &int_full_scene(lock_color),
            "lock content output",
        );
        let mut allowed = vec![int_full_scene(SECURE_BLANK), int_full_scene(lock_color)];
        int_check_output_allowed(&sess, &allowed, &mut hits.lock_forbidden_frames, "locked");
        if input_check {
            lock.wait_keyboard_enter_count(1, T)
                .expect("lock keyboard enter");
            let focus = fast_wait_status(&sess, "lock focus", T, |s| {
                field(s, "lock_surface_keys") != "-"
                    && field(s, "keyboard_focus") == field(s, "lock_surface_keys")
            });
            assert_ne!(field(&focus, "lock_surface_keys"), "-");
            let ordinary_before = ordinary.key_events().len();
            let lock_before = lock.key_events().len();
            int_key_press_release(&sess, INT_KEY_A);
            lock.wait_key_count(lock_before + 2, T)
                .expect("lock receives keys");
            ordinary
                .pump(Duration::from_millis(5))
                .expect("ordinary pump");
            assert_eq!(
                ordinary.key_events().len(),
                ordinary_before,
                "ordinary key leaked while locked"
            );
            hits.lock_input_isolated_checks += 1;
        }
        if hidden_commit {
            ordinary_frame += 1;
            int_commit_fixture(
                &mut ordinary,
                ordinary_frame,
                &mut counts,
                "lock hidden ordinary commit",
            );
            counts.hidden_commits += 1;
            int_check_output_allowed(
                &sess,
                &allowed,
                &mut hits.lock_forbidden_frames,
                "hidden commit while locked",
            );
            int_wait_output_pixels(
                &sess,
                current_epoch,
                &int_full_scene(lock_color),
                "locked after hidden commit",
            );
        }
        let t_kill = Instant::now();
        let mut restored_lock_color = lock_color;
        match mode {
            0 => {
                counts.spawns += 1;
                counts.restarts += 1;
                kill_pid(current_pid);
                let next = current_epoch + 1;
                let st = wait_running_epoch(&sess, next, "lock idle kill recovery");
                assert_eq!(field(&st, "lock_phase"), "locked");
                assert_eq!(field(&st, "locked"), "1");
                assert_eq!(field_u64(&st, "lock_outputs_secure_verified"), 1);
                assert!(field(&st, "active_connection_ids").contains(&ordinary_id));
                let pid = field_u64(&st, "worker_pid") as u32;
                assert_ne!(pid, current_pid, "lock idle replacement pid");
                current_epoch = next;
                current_pid = pid;
                hits.lock_worker_kills_idle += 1;
                int_wait_output_pixels(
                    &sess,
                    current_epoch,
                    &int_full_scene(lock_color),
                    "lock restored after idle kill",
                );
            }
            1 => {
                counts.spawns += 1;
                counts.restarts += 1;
                sess.arm_fault("restore_pause");
                kill_pid(current_pid);
                let next = current_epoch + 1;
                let marker = wait_marker_for_epoch(&sess, next, "lock restore_pause marker");
                let paused = fast_wait_status(&sess, "lock paused restore", T, |s| {
                    field_u64(s, "epoch") == next
                        && field(s, "phase") == "recovering"
                        && field(s, "restoring") == "1"
                });
                assert_eq!(field(&paused, "lock_phase"), "locked");
                int_check_output_allowed(
                    &sess,
                    &allowed,
                    &mut hits.lock_forbidden_frames,
                    "locked restore paused",
                );
                int_wait_output_pixels(
                    &sess,
                    current_epoch,
                    &int_full_scene(lock_color),
                    "lock content while restore paused",
                );
                release_marker(&marker);
                let st = wait_running_epoch(&sess, next, "lock restore_pause recovery");
                let pid = field_u64(&st, "worker_pid") as u32;
                assert_ne!(pid, current_pid, "lock restore_pause replacement pid");
                current_epoch = next;
                current_pid = pid;
                hits.lock_worker_kills_active += 1;
                int_wait_output_pixels(
                    &sess,
                    current_epoch,
                    &int_full_scene(lock_color),
                    "lock restored after active kill",
                );
            }
            _ => {
                let fault = if rng.next() & 1 == 0 {
                    "before_completion_duplicate"
                } else {
                    "before_completion_stale_epoch"
                };
                counts.spawns += 1;
                counts.restarts += 1;
                sess.arm_fault(fault);
                kill_pid(current_pid);
                let next = current_epoch + 1;
                let st = wait_running_epoch(&sess, next, "lock completion fault replacement");
                let pid = field_u64(&st, "worker_pid") as u32;
                assert_ne!(pid, current_pid, "lock completion fault replacement pid");
                current_epoch = next;
                current_pid = pid;
                int_wait_output_pixels(
                    &sess,
                    current_epoch,
                    &int_full_scene(lock_color),
                    "lock restored before stale/duplicate injection",
                );
                let (seq, released_before) = lock
                    .begin_lock_solid(lock_color2, 320, 240)
                    .expect("lock update begin");
                let marker = wait_marker_path(&sess, "lock stale/duplicate marker");
                release_marker(&marker);
                lock.wait_callback_and_release(seq, released_before, T)
                    .expect("lock update callback/release");
                assert_eq!(lock.callback_count(seq), 1, "lock update callback once");
                int_wait_output_pixels(
                    &sess,
                    current_epoch,
                    &int_full_scene(lock_color2),
                    "lock update after stale/duplicate",
                );
                if fault == "before_completion_duplicate" {
                    counts.dups += 1;
                } else {
                    counts.stale += 1;
                }
                fast_wait_status(&sess, "lock stale/dup counters", T, |s| {
                    field_u64(s, "stale_rejected") == counts.stale
                        && field_u64(s, "duplicates_ignored") == counts.dups
                        && field_u64(s, "in_flight") == 0
                        && field_u64(s, "pending_callbacks") == 0
                });
                hits.lock_surface_commits += 1;
                hits.lock_stale_duplicate_injections += 1;
                hits.lock_worker_kills_idle += 1;
                restored_lock_color = lock_color2;
                allowed = vec![
                    int_full_scene(SECURE_BLANK),
                    int_full_scene(restored_lock_color),
                ];
            }
        }
        let verified_ms = t_kill.elapsed().as_millis() as u64;
        assert_eq!(
            restored_lock_color,
            if mode == 2 { lock_color2 } else { lock_color }
        );
        let quiet_locked = fast_wait_status(&sess, "lock post-kill quiet", T, |s| {
            field(s, "lock_phase") == "locked"
                && field(s, "phase") == "running"
                && field(s, "restoring") == "0"
                && field(s, "in_flight") == "0"
                && field(s, "pending_callbacks") == "0"
                && field(s, "retired_workers") == "0"
        });
        assert_eq!(field(&quiet_locked, "lock_surfaces"), "1");
        assert_eq!(field_u64(&quiet_locked, "lock_content_layers"), 1);
        lock.unlock_and_destroy().expect("unlock and destroy");
        int_wait_phase(&sess, "unlocked", "lock unlocked");
        hits.lock_unlocks += 1;
        hits.lock_cycles += 1;
        int_wait_output_pixels(
            &sess,
            current_epoch,
            &expected_output(ordinary_frame),
            "ordinary restored after unlock",
        );
        let unlocked = fast_wait_status(&sess, "lock unlock quiet", T, |s| {
            field(s, "lock_phase") == "unlocked"
                && field_u64(s, "lock_surfaces") == 0
                && field_u64(s, "lock_content_layers") == 0
                && field_u64(s, "lock_outputs_secure_verified") == 0
        });
        assert!(field(&unlocked, "active_connection_ids").contains(&ordinary_id));
        drop(lock);
        let clean = fast_wait_status(&sess, "lock connection cleanup", T, |s| {
            field_u64(s, "active_connections") == 1
                && field(s, "active_connection_ids") == ordinary_id
                && field_u64(s, "accepted_connections") == counts.accepted_connections
        });
        assert_eq!(field(&clean, "phase"), "running");
        court.observe_status(&clean, false);
        court.record_recovery(
            field_u64(&clean, "last_detect_us"),
            field_u64(&clean, "last_recover_us"),
            verified_ms,
        );
        ordinary
            .drain_events()
            .unwrap_or_else(|e| panic!("lock ordinary drain: {e}"));
        let _ = trigger;
        trend.maybe_sample(ordinal as u64, &sess);
    }
    let final_status = int_wait_quiet(&sess, "integrated lock final quiet");
    int_finish_session(
        court,
        counts,
        &baseline,
        &final_status,
        trend,
        &hits,
        "integrated_lock_cycles",
    );
    court.integrated.merge(&hits);
    int_assert_no_forbidden(&hits, "integrated_lock_cycles");
    assert!(hits.lock_cycles > 0, "lock cycles hit counter");
    assert!(hits.lock_surface_commits > 0);
    sess.quit();
}

// Court 22: trusted lock-client loss -> permanent lost secure state, rejected
// untrusted/unauthenticated takeovers, authenticated trusted takeover and
// unlock, worker kills during lost/takeover, bounded second-lock rejection.
fn run_integrated_lock_loss_takeover(
    range: Range<u64>,
    deadline: &Deadline,
    court: &mut CourtStats,
) {
    if range.is_empty() || deadline.expired() {
        return;
    }
    let len = range_len(&range);
    let mut sess = SessionProc::launch(1000, 3000, None);
    wait_running_epoch(&sess, 1, "integrated loss initial running");
    let baseline = sess.status();
    let mut counts = Counts::default();
    let mut hits = IntegratedCounts::default();
    let mut ordinary = int_connect_seat(&sess);
    counts.accepted_connections += 1;
    let mut ordinary_frame = 1u32;
    int_commit_fixture(
        &mut ordinary,
        ordinary_frame,
        &mut counts,
        "loss ordinary initial",
    );
    int_wait_output_pixels(
        &sess,
        1,
        &expected_output(ordinary_frame),
        "loss ordinary initial",
    );
    let ordinary_id = sess.status()["active_connection_ids"].clone();
    let mut current_epoch = 1u64;
    let mut current_pid = field_u64(&baseline, "worker_pid") as u32;
    let mut trend = TrendCollector::new(len);

    for (ordinal, global_index) in range.enumerate() {
        if deadline.expired() {
            break;
        }
        let mut rng = SplitMix64(seed_for_integrated(
            IntegratedCourt::LockLossTakeover,
            global_index,
        ));
        let lock_color1 = int_color(rng.next(), &[SECURE_BLANK]);
        let lock_color2 = int_color(rng.next(), &[SECURE_BLANK, lock_color1]);
        let hidden_commit = (rng.next() & 3) == 0;
        let kill_lost = (rng.next() & 1) == 0;
        let kill_takeover = (rng.next() & 3) == 0;
        let trigger = Instant::now();
        let mut lock =
            LockFixtureClient::connect(&sess.lock_socket_path, false).expect("loss lock client");
        counts.accepted_connections += 1;
        let _ = lock
            .lock_and_commit(lock_color1, 320, 240, T)
            .expect("loss initial lock");
        lock.wait_locked(T).expect("loss initial locked");
        int_wait_output_pixels(
            &sess,
            current_epoch,
            &int_full_scene(lock_color1),
            "loss initial lock output",
        );
        hits.lock_surface_commits += 1;
        // Trusted locker loss without unlocking -> permanent fail-closed lost.
        drop(lock);
        let lost = fast_wait_status(&sess, "lock client loss", T, |s| {
            field(s, "lock_phase") == "lost"
                && field(s, "locked") == "1"
                && field(s, "lock_owner") == "-"
                && field(s, "keyboard_focus") == "-"
                && field(s, "pointer_focus") == "-"
                && field_u64(s, "lock_content_layers") == 1
                && field_u64(s, "active_connections") == 1
        });
        assert_eq!(field(&lost, "active_connection_ids"), ordinary_id);
        hits.lock_loss_events += 1;
        hits.lock_loss_cycles += 1;
        int_wait_output_pixels(
            &sess,
            current_epoch,
            &int_full_scene(lock_color1),
            "retained lost lock output",
        );
        let allowed_lost = vec![int_full_scene(SECURE_BLANK), int_full_scene(lock_color1)];
        int_check_output_allowed(
            &sess,
            &allowed_lost,
            &mut hits.lock_forbidden_frames,
            "lost retained",
        );
        if hidden_commit {
            ordinary_frame += 1;
            int_commit_fixture(
                &mut ordinary,
                ordinary_frame,
                &mut counts,
                "loss hidden ordinary commit",
            );
            counts.hidden_commits += 1;
            int_wait_output_pixels(
                &sess,
                current_epoch,
                &int_full_scene(lock_color1),
                "lost after hidden ordinary commit",
            );
        }
        // Ordinary input has no focus in Lost.
        let ordinary_keys_before = ordinary.key_events().len();
        let press = int_ctl_ok(&sess, &format!("synthetic-key {INT_KEY_A} pressed"));
        assert!(press.contains("no-focus"), "lost press: {press}");
        let release = int_ctl_ok(&sess, &format!("synthetic-key {INT_KEY_A} released"));
        assert!(release.contains("no-focus"), "lost release: {release}");
        ordinary
            .pump(Duration::from_millis(2))
            .expect("ordinary pump");
        assert_eq!(
            ordinary.key_events().len(),
            ordinary_keys_before,
            "lost input leaked"
        );
        assert_eq!(sess.status()["keys_down"], "0");
        // Untrusted channel attempt rejected.
        let mut untrusted = LockFixtureClient::connect(&sess.socket_path, false)
            .expect("untrusted takeover client");
        counts.accepted_connections += 1;
        untrusted.request_lock().expect("untrusted lock request");
        untrusted.wait_finished(T).expect("untrusted finished");
        assert_eq!(untrusted.lock_locked_count(), 0);
        drop(untrusted);
        fast_wait_status(&sess, "untrusted cleanup", T, |s| {
            field_u64(s, "active_connections") == 1
                && field(s, "active_connection_ids") == ordinary_id
        });
        hits.lock_takeover_attempts += 1;
        hits.lock_takeover_rejections += 1;
        hits.lock_unauthorized_rejections += 1;
        // Trusted connection without authenticated takeover rejected.
        let mut no_auth = LockFixtureClient::connect(&sess.lock_socket_path, false)
            .expect("no-auth takeover client");
        counts.accepted_connections += 1;
        no_auth.request_lock().expect("no-auth lock request");
        no_auth.wait_finished(T).expect("no-auth finished");
        assert_eq!(no_auth.lock_locked_count(), 0);
        drop(no_auth);
        fast_wait_status(&sess, "no-auth cleanup", T, |s| {
            field_u64(s, "active_connections") == 1
                && field(s, "active_connection_ids") == ordinary_id
        });
        hits.lock_takeover_attempts += 1;
        hits.lock_takeover_rejections += 1;
        hits.lock_auth_rejections += 1;
        hits.lock_takeover_rejected_auth += 1;
        assert_eq!(sess.status()["lock_phase"], "lost");
        // Wrong nonce consumes the one-shot challenge; replay is rejected.
        let challenge = int_ctl_ok(&sess, "lock-takeover-challenge");
        let nonce = int_parse_nonce(&challenge);
        hits.lock_takeover_challenges += 1;
        let wrong = sess.ctl("lock-takeover-authorize 0");
        assert!(!wrong.starts_with("ok"), "wrong nonce accepted: {wrong}");
        let replay = sess.ctl(&format!("lock-takeover-authorize {nonce}"));
        assert!(
            !replay.starts_with("ok"),
            "replayed nonce accepted: {replay}"
        );
        hits.lock_auth_rejections += 2;
        hits.lock_takeover_rejections += 2;
        hits.lock_takeover_rejected_auth += 2;
        assert_eq!(sess.status()["lock_phase"], "lost");
        if kill_lost {
            counts.spawns += 1;
            counts.restarts += 1;
            let t = Instant::now();
            kill_pid(current_pid);
            let next = current_epoch + 1;
            let st = wait_running_epoch(&sess, next, "lost worker kill recovery");
            let pid = field_u64(&st, "worker_pid") as u32;
            assert_ne!(pid, current_pid, "lost worker replacement pid");
            current_epoch = next;
            current_pid = pid;
            assert_eq!(field(&st, "lock_phase"), "lost");
            assert_eq!(field(&st, "locked"), "1");
            int_wait_output_pixels(
                &sess,
                current_epoch,
                &int_full_scene(lock_color1),
                "lost restored after worker kill",
            );
            let _ = t;
            hits.lock_worker_kills_idle += 1;
        }
        // Valid authenticated trusted takeover with a fresh lock surface.
        let challenge = int_ctl_ok(&sess, "lock-takeover-challenge");
        let nonce = int_parse_nonce(&challenge);
        hits.lock_takeover_challenges += 1;
        int_ctl_ok(&sess, &format!("lock-takeover-authorize {nonce}"));
        hits.lock_takeover_authorized += 1;
        let mut new_lock =
            LockFixtureClient::connect(&sess.lock_socket_path, false).expect("takeover locker");
        counts.accepted_connections += 1;
        new_lock.request_lock().expect("takeover lock request");
        let engaging = fast_wait_status(&sess, "takeover engaging", T, |s| {
            field(s, "lock_phase") == "engaging"
                && field_u64(s, "lock_takeovers") == hits.lock_takeovers + 1
                && field_u64(s, "lock_content_layers") == 0
        });
        let _ = engaging;
        hits.lock_takeovers += 1;
        hits.lock_takeover_attempts += 1;
        hits.lock_takeover_successes += 1;
        int_wait_output_pixels(
            &sess,
            current_epoch,
            &int_full_scene(SECURE_BLANK),
            "takeover secure blank",
        );
        if kill_takeover {
            counts.spawns += 1;
            counts.restarts += 1;
            kill_pid(current_pid);
            let next = current_epoch + 1;
            let st = wait_running_epoch(&sess, next, "takeover worker kill recovery");
            let pid = field_u64(&st, "worker_pid") as u32;
            assert_ne!(pid, current_pid, "takeover kill replacement pid");
            current_epoch = next;
            current_pid = pid;
            assert_eq!(field(&st, "lock_phase"), "engaging");
            assert_eq!(field_u64(&st, "lock_surfaces"), 0);
            int_wait_output_pixels(
                &sess,
                current_epoch,
                &int_full_scene(SECURE_BLANK),
                "takeover blank after kill",
            );
            hits.lock_worker_kills_active += 1;
        }
        new_lock.get_lock_surface().expect("takeover lock surface");
        let configure = new_lock.wait_lock_configure(T).expect("takeover configure");
        new_lock
            .ack_configure(configure.serial)
            .expect("takeover ack");
        new_lock
            .commit_lock_solid(lock_color2, 320, 240, T)
            .expect("takeover commit");
        new_lock.wait_locked(T).expect("takeover locked");
        int_wait_output_pixels(
            &sess,
            current_epoch,
            &int_full_scene(lock_color2),
            "takeover lock frame",
        );
        hits.lock_surface_commits += 1;
        let locked = fast_wait_status(&sess, "takeover locked", T, |s| {
            field(s, "lock_phase") == "locked"
                && field(s, "locked") == "1"
                && field_u64(s, "lock_takeovers") == hits.lock_takeovers
                && field_u64(s, "lock_takeover_authorized") == hits.lock_takeover_authorized
        });
        assert_eq!(field_u64(&locked, "lock_unlocks"), hits.lock_unlocks);
        // Second lock while locked rejected with finished.
        let mut second =
            LockFixtureClient::connect(&sess.lock_socket_path, false).expect("second lock client");
        counts.accepted_connections += 1;
        second.request_lock().expect("second lock request");
        second.wait_finished(T).expect("second lock finished");
        assert_eq!(second.lock_locked_count(), 0);
        drop(second);
        hits.lock_rejected_requests += 3;
        hits.lock_rejected_unauthorized += 1;
        hits.lock_second_lock_rejections += 1;
        let before_unlock = sess.status();
        assert!(field_u64(&before_unlock, "lock_rejected_requests") >= hits.lock_rejected_requests);
        // New owner unlock restores exact ordinary scene and connection.
        new_lock.unlock_and_destroy().expect("takeover unlock");
        int_wait_phase(&sess, "unlocked", "takeover unlocked");
        hits.lock_unlocks += 1;
        int_wait_output_pixels(
            &sess,
            current_epoch,
            &expected_output(ordinary_frame),
            "ordinary restored after takeover unlock",
        );
        drop(new_lock);
        let clean = fast_wait_status(&sess, "takeover cleanup", T, |s| {
            field(s, "lock_phase") == "unlocked"
                && field_u64(s, "active_connections") == 1
                && field(s, "active_connection_ids") == ordinary_id
                && field_u64(s, "accepted_connections") == counts.accepted_connections
        });
        assert_eq!(field_u64(&clean, "lock_surfaces"), 0);
        assert_eq!(field_u64(&clean, "lock_content_layers"), 0);
        let verified_ms = trigger.elapsed().as_millis() as u64;
        court.observe_status(&clean, false);
        court.record_recovery(
            field_u64(&clean, "last_detect_us"),
            field_u64(&clean, "last_recover_us"),
            verified_ms,
        );
        ordinary
            .drain_events()
            .unwrap_or_else(|e| panic!("loss ordinary drain: {e}"));
        trend.maybe_sample(ordinal as u64, &sess);
    }
    let final_status = int_wait_quiet(&sess, "integrated loss final quiet");
    int_finish_session(
        court,
        counts,
        &baseline,
        &final_status,
        trend,
        &hits,
        "integrated_lock_loss_takeover",
    );
    court.integrated.merge(&hits);
    int_assert_no_forbidden(&hits, "integrated_lock_loss_takeover");
    assert!(hits.lock_loss_cycles > 0);
    assert!(hits.lock_takeover_successes > 0);
    assert!(hits.lock_takeover_rejections > 0);
    sess.quit();
}

fn fallback_policy_case(kind: u64, rng: &mut SplitMix64, hits: &mut IntegratedCounts) {
    hits.fallback_policy_cases += 1;
    match kind % 5 {
        0 => {
            // Rapid restore->crash cycles: 5 failures in the 60 s window trigger
            // the failure-rate budget even though each prior recovery succeeded.
            let mut policy = PresenterFallback::new(PresenterMode::Accelerated);
            policy.on_worker_running();
            let base = mix64(rng.next()) % 10_000;
            let mut epoch = 2u64;
            for i in 0..5u64 {
                let outcome = policy.on_worker_failed(FailureReason::Exit, epoch, base + i * 1_000);
                if i < 4 {
                    assert_eq!(outcome, PresenterOutcome::Stay);
                    assert!(!policy.fallback_used());
                    policy.on_worker_running();
                } else {
                    match outcome {
                        PresenterOutcome::Fallback {
                            from,
                            to,
                            reason,
                            failures,
                            epoch: fallback_epoch,
                        } => {
                            assert_eq!(from, PresenterMode::Accelerated);
                            assert_eq!(to, PresenterMode::Software);
                            assert_eq!(reason, FallbackReason::FailureRate);
                            assert_eq!(failures, 5);
                            assert_eq!(fallback_epoch, epoch);
                        }
                        PresenterOutcome::Stay => panic!("failure rate did not trigger fallback"),
                    }
                }
                epoch += 1;
            }
            assert!(policy.fallback_used());
            assert_eq!(policy.current(), PresenterMode::Software);
            assert_eq!(policy.fallback_reason(), Some(FallbackReason::FailureRate));
            assert_eq!(policy.transitions(), 1);
            for _ in 0..3 {
                let again = policy.on_worker_failed(FailureReason::Stall, epoch, base + 10_000);
                assert_eq!(again, PresenterOutcome::Stay, "fallback flapped");
                epoch += 1;
            }
            assert_eq!(policy.transitions(), 1);
            hits.fallback_policy_triggers += 1;
            hits.fallback_policy_rate_triggers += 1;
            hits.fallback_policy_no_flap_checks += 1;
        }
        1 => {
            // Three consecutive failures without a verified restoration.
            let mut policy = PresenterFallback::new(PresenterMode::Accelerated);
            policy.on_worker_running();
            let base = mix64(rng.next()) % 10_000;
            let mut epoch = 2u64;
            for i in 0..3u64 {
                let outcome = policy.on_worker_failed(FailureReason::Stall, epoch, base + i * 10);
                if i < 2 {
                    assert_eq!(outcome, PresenterOutcome::Stay);
                    assert!(!policy.fallback_used());
                } else {
                    match outcome {
                        PresenterOutcome::Fallback {
                            reason, failures, ..
                        } => {
                            assert_eq!(reason, FallbackReason::ConsecutiveFailures);
                            assert_eq!(failures, 3);
                        }
                        PresenterOutcome::Stay => panic!("consecutive failures did not fall back"),
                    }
                }
                epoch += 1;
            }
            assert_eq!(policy.current(), PresenterMode::Software);
            assert_eq!(policy.transitions(), 1);
            for _ in 0..3 {
                assert_eq!(
                    policy.on_worker_failed(FailureReason::Exit, epoch, base + 10_000),
                    PresenterOutcome::Stay,
                    "fallback flapped"
                );
                epoch += 1;
            }
            hits.fallback_policy_triggers += 1;
            hits.fallback_policy_consecutive_triggers += 1;
            hits.fallback_policy_no_flap_checks += 1;
        }
        2 => {
            // Startup failure before any verified running restoration.
            let mut policy = PresenterFallback::new(PresenterMode::Accelerated);
            let base = mix64(rng.next()) % 10_000;
            let outcome = policy.on_worker_failed(FailureReason::SpawnFailed, 2, base);
            match outcome {
                PresenterOutcome::Fallback {
                    from,
                    to,
                    reason,
                    failures,
                    epoch,
                } => {
                    assert_eq!(from, PresenterMode::Accelerated);
                    assert_eq!(to, PresenterMode::Software);
                    assert_eq!(reason, FallbackReason::StartupFailure);
                    assert_eq!(failures, 1);
                    assert_eq!(epoch, 2);
                }
                PresenterOutcome::Stay => panic!("startup failure did not fall back"),
            }
            assert_eq!(policy.transitions(), 1);
            assert_eq!(
                policy.on_worker_failed(FailureReason::Exit, 3, base + 1),
                PresenterOutcome::Stay
            );
            hits.fallback_policy_triggers += 1;
            hits.fallback_policy_startup_triggers += 1;
            hits.fallback_policy_no_flap_checks += 1;
        }
        3 => {
            // Isolated failures separated by more than the 60 s window stay
            // accelerated permanently (no flapping).
            let mut policy = PresenterFallback::new(PresenterMode::Accelerated);
            policy.on_worker_running();
            let base = mix64(rng.next()) % 10_000;
            for i in 0..5u64 {
                let now = base + i * 60_001;
                assert_eq!(
                    policy.on_worker_failed(FailureReason::Exit, 2 + i, now),
                    PresenterOutcome::Stay,
                    "slow separated failure triggered fallback"
                );
                policy.on_worker_running();
            }
            assert_eq!(policy.current(), PresenterMode::Accelerated);
            assert_eq!(policy.transitions(), 0);
            assert!(!policy.fallback_used());
            hits.fallback_policy_slow_checks += 1;
            hits.fallback_policy_no_flap_checks += 1;
        }
        _ => {
            // Software/guest preferences have no fallback target and never
            // transition; every FailureReason counts toward the same policy.
            let preferred = if rng.next() & 1 == 0 {
                PresenterMode::Software
            } else {
                PresenterMode::Guest
            };
            let mut policy = PresenterFallback::new(preferred);
            policy.on_worker_running();
            for (i, reason) in [
                FailureReason::Exit,
                FailureReason::Stall,
                FailureReason::Protocol,
                FailureReason::SpawnFailed,
                FailureReason::WorkerError,
            ]
            .into_iter()
            .enumerate()
            {
                assert_eq!(
                    policy.on_worker_failed(reason, 2 + i as u64, i as u64 * 1000),
                    PresenterOutcome::Stay
                );
            }
            assert_eq!(policy.current(), preferred);
            assert_eq!(policy.transitions(), 0);
            assert!(!policy.fallback_used());
            hits.fallback_policy_no_flap_checks += 1;
        }
    }
}

#[cfg(feature = "accelerated-gl")]
fn run_fallback_real_accelerated(hits: &mut IntegratedCounts) {
    // 1. Startup/readiness failure falls back immediately to software; a
    // client connects and commits on the fallback with exact output.
    {
        let mut sess =
            SessionProc::launch_gl_with_test_presenter_fail(1000, 3000, "accelerated:exit_start:1");
        let status = fast_wait_status(&sess, "real fallback startup", T, |s| {
            field(s, "phase") == "running"
                && field(s, "worker_presenter") == "software"
                && field(s, "fallback_used") == "1"
                && field(s, "fallback_reason") == "startup_failure"
        });
        assert_eq!(field(&status, "presenter_preferred"), "accelerated");
        assert_eq!(field_u64(&status, "presenter_transitions"), 1);
        assert_eq!(field_u64(&status, "fallback_spawns"), 1);
        let mut counts = Counts::default();
        let mut client =
            FixtureClient::connect(&sess.socket_path).expect("fallback startup client");
        counts.accepted_connections += 1;
        int_commit_fixture(&mut client, 1, &mut counts, "real fallback startup commit");
        let epoch = field_u64(&sess.status(), "epoch");
        int_wait_output_pixels(
            &sess,
            epoch,
            &expected_output(1),
            "real startup fallback output",
        );
        sess.quit();
    }
    // 2. Runtime consecutive failures while unlocked preserve connections and exact scene.
    {
        let mut sess = SessionProc::launch_gl(1000, 3000, None);
        sess.wait_epoch_running(1, T);
        let mut client =
            FixtureClient::connect(&sess.socket_path).expect("fallback runtime client");
        int_commit_fixture(
            &mut client,
            1,
            &mut Counts::default(),
            "real fallback runtime initial",
        );
        int_wait_output_pixels(&sess, 1, &expected_output(1), "real runtime initial output");
        sess.set_test_presenter_fail("accelerated:2");
        sess.kill_worker(Signal::KILL);
        let status = fast_wait_status(&sess, "real fallback consecutive", T, |s| {
            field(s, "phase") == "running"
                && field(s, "worker_presenter") == "software"
                && field(s, "fallback_used") == "1"
                && field(s, "fallback_reason") == "consecutive_failures"
        });
        assert_eq!(field_u64(&status, "presenter_transitions"), 1);
        assert_eq!(field_u64(&status, "accepted_connections"), 1);
        let epoch = field_u64(&status, "epoch");
        int_wait_output_pixels(
            &sess,
            epoch,
            &expected_output(1),
            "real consecutive fallback output",
        );
        int_commit_fixture(
            &mut client,
            2,
            &mut Counts::default(),
            "real fallback runtime commit",
        );
        int_wait_output_pixels(
            &sess,
            epoch,
            &expected_output(2),
            "real fallback post-cur commit",
        );
        sess.quit();
    }
    // 3. Runtime fallback while locked preserves fail-closed lock and exact unlock scene.
    {
        let mut sess = SessionProc::launch_gl(1000, 3000, None);
        sess.wait_epoch_running(1, T);
        let mut client = FixtureClient::connect(&sess.socket_path).expect("fallback locked client");
        int_commit_fixture(
            &mut client,
            1,
            &mut Counts::default(),
            "real fallback locked initial",
        );
        int_wait_output_pixels(&sess, 1, &expected_output(1), "real locked initial output");
        let lock_color = [0x12, 0x34, 0x56, 0xFF];
        let mut lock =
            LockFixtureClient::connect(&sess.lock_socket_path, false).expect("real lock");
        let _ = lock
            .lock_and_commit(lock_color, 320, 240, T)
            .expect("real lock commit");
        lock.wait_locked(T).expect("real lock locked");
        int_wait_output_pixels(&sess, 1, &int_full_scene(lock_color), "real lock output");
        sess.set_test_presenter_fail("accelerated:2");
        sess.kill_worker(Signal::KILL);
        let status = fast_wait_status(&sess, "real fallback locked", T, |s| {
            field(s, "phase") == "running"
                && field(s, "worker_presenter") == "software"
                && field(s, "fallback_used") == "1"
                && field(s, "lock_phase") == "locked"
        });
        assert_eq!(field(&status, "fallback_reason"), "consecutive_failures");
        let epoch = field_u64(&status, "epoch");
        int_wait_output_pixels(
            &sess,
            epoch,
            &int_full_scene(lock_color),
            "real locked fallback output",
        );
        int_check_output_allowed(
            &sess,
            &[int_full_scene(lock_color), int_full_scene(SECURE_BLANK)],
            &mut hits.lock_forbidden_frames,
            "real locked fallback",
        );
        lock.unlock_and_destroy().expect("real lock unlock");
        fast_wait_status(&sess, "real unlock", T, |s| {
            field(s, "lock_phase") == "unlocked"
        });
        int_wait_output_pixels(&sess, epoch, &expected_output(1), "real unlocked restore");
        sess.quit();
    }
    // 4. Failure-rate budget across five crash->restore->activity cycles, then
    // a software failure stays on software with one transition (no flap).
    {
        let mut sess = SessionProc::launch_gl(1000, 3000, None);
        sess.wait_epoch_running(1, T);
        let mut client = FixtureClient::connect(&sess.socket_path).expect("fallback rate client");
        int_commit_fixture(&mut client, 1, &mut Counts::default(), "real rate initial");
        int_wait_output_pixels(&sess, 1, &expected_output(1), "real rate initial output");
        let mut epoch = 1u64;
        let mut frame = 1u32;
        for i in 0..5u64 {
            sess.kill_worker(Signal::KILL);
            epoch += 1;
            let st = fast_wait_status(&sess, "real rate recovery", T, |s| {
                field(s, "phase") == "running"
                    && field(s, "restoring") == "0"
                    && field(s, "worker_pid") != "0"
                    && field(s, "fallback_used") == if i == 4 { "1" } else { "0" }
            });
            if i == 4 {
                assert_eq!(field(&st, "fallback_reason"), "failure_rate");
                assert_eq!(field(&st, "worker_presenter"), "software");
                assert_eq!(field_u64(&st, "presenter_transitions"), 1);
            } else {
                assert_eq!(field(&st, "worker_presenter"), "accelerated");
            }
            int_wait_output_pixels(
                &sess,
                epoch,
                &expected_output(frame),
                "real rate restore output",
            );
            frame += 1;
            int_commit_fixture(
                &mut client,
                frame,
                &mut Counts::default(),
                "real rate activity",
            );
            int_wait_output_pixels(
                &sess,
                epoch,
                &expected_output(frame),
                "real rate activity output",
            );
        }
        sess.kill_worker(Signal::KILL);
        let after = fast_wait_status(&sess, "real rate software", T, |s| {
            field(s, "phase") == "running" && field(s, "fallback_used") == "1"
        });
        assert_eq!(field(&after, "worker_presenter"), "software");
        assert_eq!(field_u64(&after, "presenter_transitions"), 1);
        hits.fallback_real_accelerated_no_flap += 1;
        sess.quit();
    }
    hits.fallback_real_accelerated_scenarios += 4;
    hits.fallback_real_accelerated_fallbacks += 4;
}

// Court 23: presenter failure-rate/fallback policy (pure deterministic
// transitions) plus real authority supervision recoveries (software worker
// kill/restore preserving connections, scene and lock state), with bounded
// real accelerated fallback scenarios when compiled with accelerated-gl.
fn run_integrated_fallback_policy(range: Range<u64>, deadline: &Deadline, court: &mut CourtStats) {
    if range.is_empty() || deadline.expired() {
        return;
    }
    let len = range_len(&range);
    let mut sess = SessionProc::launch(1000, 3000, None);
    wait_running_epoch(&sess, 1, "integrated fallback initial running");
    let baseline = sess.status();
    assert_eq!(field(&baseline, "presenter_preferred"), "software");
    assert_eq!(field(&baseline, "worker_presenter"), "software");
    let mut counts = Counts::default();
    let mut hits = IntegratedCounts::default();
    let mut ordinary = int_connect_seat(&sess);
    counts.accepted_connections += 1;
    let ordinary_frame = 1u32;
    int_commit_fixture(
        &mut ordinary,
        ordinary_frame,
        &mut counts,
        "fallback ordinary initial",
    );
    int_wait_output_pixels(
        &sess,
        1,
        &expected_output(ordinary_frame),
        "fallback ordinary initial",
    );
    let ordinary_id = sess.status()["active_connection_ids"].clone();
    let mut current_epoch = 1u64;
    let mut current_pid = field_u64(&baseline, "worker_pid") as u32;
    let mut trend = TrendCollector::new(len);

    for (ordinal, global_index) in range.enumerate() {
        if deadline.expired() {
            break;
        }
        let mut rng = SplitMix64(seed_for_integrated(
            IntegratedCourt::FallbackPolicy,
            global_index,
        ));
        let kind = rng.next() % 5;
        fallback_policy_case(kind, &mut rng, &mut hits);
        let locked_mode = (rng.next() & 3) == 0;
        let restore_pause = (rng.next() & 1) == 0;
        let trigger = Instant::now();
        let t_kill = Instant::now();
        if locked_mode {
            let lock_color = int_color(rng.next(), &[SECURE_BLANK]);
            let mut lock = LockFixtureClient::connect(&sess.lock_socket_path, false)
                .expect("fallback lock client");
            counts.accepted_connections += 1;
            let _ = lock
                .lock_and_commit(lock_color, 320, 240, T)
                .expect("fallback lock commit");
            lock.wait_locked(T).expect("fallback lock locked");
            hits.lock_surface_commits += 1;
            int_wait_output_pixels(
                &sess,
                current_epoch,
                &int_full_scene(lock_color),
                "fallback lock frame",
            );
            counts.spawns += 1;
            counts.restarts += 1;
            hits.presenter_failures += 1;
            kill_pid(current_pid);
            let next = current_epoch + 1;
            let st = wait_running_epoch(&sess, next, "fallback locked recovery");
            assert_eq!(field(&st, "lock_phase"), "locked");
            assert_eq!(field(&st, "locked"), "1");
            assert_eq!(field(&st, "worker_presenter"), "software");
            let pid = field_u64(&st, "worker_pid") as u32;
            assert_ne!(pid, current_pid, "fallback locked pid");
            current_epoch = next;
            current_pid = pid;
            int_wait_output_pixels(
                &sess,
                current_epoch,
                &int_full_scene(lock_color),
                "fallback locked restored",
            );
            let verified_ms = t_kill.elapsed().as_millis() as u64;
            lock.unlock_and_destroy().expect("fallback unlock");
            int_wait_phase(&sess, "unlocked", "fallback unlocked");
            hits.lock_unlocks += 1;
            int_wait_output_pixels(
                &sess,
                current_epoch,
                &expected_output(ordinary_frame),
                "fallback ordinary after unlock",
            );
            drop(lock);
            fast_wait_status(&sess, "fallback lock cleanup", T, |s| {
                field_u64(s, "active_connections") == 1
                    && field(s, "active_connection_ids") == ordinary_id
                    && field_u64(s, "accepted_connections") == counts.accepted_connections
            });
            hits.fallback_authority_locked_recoveries += 1;
            court.record_recovery(
                field_u64(&sess.status(), "last_detect_us"),
                field_u64(&sess.status(), "last_recover_us"),
                verified_ms,
            );
        } else {
            counts.spawns += 1;
            counts.restarts += 1;
            hits.presenter_failures += 1;
            if restore_pause {
                sess.arm_fault("restore_pause");
                kill_pid(current_pid);
                let next = current_epoch + 1;
                let marker = wait_marker_for_epoch(&sess, next, "fallback restore marker");
                int_wait_output_pixels(
                    &sess,
                    current_epoch,
                    &expected_output(ordinary_frame),
                    "fallback old frame while paused",
                );
                release_marker(&marker);
                let st = wait_running_epoch(&sess, next, "fallback restore recovery");
                let pid = field_u64(&st, "worker_pid") as u32;
                assert_ne!(pid, current_pid, "fallback restore pid");
                current_epoch = next;
                current_pid = pid;
            } else {
                kill_pid(current_pid);
                let next = current_epoch + 1;
                let st = wait_running_epoch(&sess, next, "fallback idle recovery");
                let pid = field_u64(&st, "worker_pid") as u32;
                assert_ne!(pid, current_pid, "fallback idle pid");
                current_epoch = next;
                current_pid = pid;
            }
            let st = int_wait_quiet(&sess, "fallback quiet");
            assert_eq!(field(&st, "worker_presenter"), "software");
            assert_eq!(field(&st, "presenter_preferred"), "software");
            assert_eq!(field_u64(&st, "presenter_transitions"), 0);
            assert_eq!(field_u64(&st, "fallback_used"), 0);
            assert_eq!(field(&st, "fallback_reason"), "-");
            int_wait_output_pixels(
                &sess,
                current_epoch,
                &expected_output(ordinary_frame),
                "fallback ordinary restored",
            );
            let verified_ms = t_kill.elapsed().as_millis() as u64;
            assert!(field(&st, "active_connection_ids").contains(&ordinary_id));
            hits.fallback_authority_recoveries += 1;
            court.record_recovery(
                field_u64(&st, "last_detect_us"),
                field_u64(&st, "last_recover_us"),
                verified_ms,
            );
        }
        ordinary
            .drain_events()
            .unwrap_or_else(|e| panic!("fallback ordinary drain: {e}"));
        let _ = trigger;
        trend.maybe_sample(ordinal as u64, &sess);
    }
    let final_status = int_wait_quiet(&sess, "integrated fallback final quiet");
    int_finish_session(
        court,
        counts,
        &baseline,
        &final_status,
        trend,
        &hits,
        "integrated_fallback_policy",
    );
    court.integrated.merge(&hits);
    assert!(hits.fallback_policy_cases > 0);
    assert!(hits.fallback_policy_triggers > 0);
    assert!(hits.fallback_authority_recoveries + hits.fallback_authority_locked_recoveries > 0);
    sess.quit();

    #[cfg(feature = "accelerated-gl")]
    {
        let mut real_hits = IntegratedCounts::default();
        run_fallback_real_accelerated(&mut real_hits);
        int_assert_no_forbidden(&real_hits, "integrated_fallback_policy_real");
        assert!(real_hits.fallback_real_accelerated_scenarios >= 4);
        court.integrated.merge(&real_hits);
        court.sessions += 4;
    }
}

fn int_layer_expected_scene(
    theme: &ThemeExpect,
    panel_color: [u8; 4],
    zone: u32,
    overlay_color: Option<[u8; 4]>,
    win_colors: &[[u8; 4]; 2],
    ws_zero: usize,
) -> Vec<u8> {
    let mut layers = Vec::new();
    if ws_zero == 0 {
        layers.push(SolidLayer {
            x: 0,
            y: zone as i32,
            tile_w: 160,
            tile_h: 240 - zone,
            src_w: 160,
            src_h: 216,
            color: win_colors[0],
        });
        layers.push(SolidLayer {
            x: 160,
            y: zone as i32,
            tile_w: 160,
            tile_h: 240 - zone,
            src_w: 160,
            src_h: 216,
            color: win_colors[1],
        });
    }
    layers.push(SolidLayer {
        x: 0,
        y: 0,
        tile_w: 320,
        tile_h: zone,
        src_w: 320,
        src_h: 24,
        color: panel_color,
    });
    if let Some(color) = overlay_color {
        layers.push(SolidLayer {
            x: 0,
            y: 0,
            tile_w: 100,
            tile_h: 50,
            src_w: 100,
            src_h: 50,
            color,
        });
    }
    integrated_scene_bg(theme.bg, &layers)
}

fn int_layer_saturation_scene(window: [u8; 4], panel: Option<([u8; 4], u32, u32)>) -> Vec<u8> {
    let mut layers = Vec::new();
    let zone = panel.as_ref().map(|p| p.1).unwrap_or(0);
    layers.push(SolidLayer {
        x: 0,
        y: zone as i32,
        tile_w: 320,
        tile_h: 240 - zone,
        src_w: 160,
        src_h: 120,
        color: window,
    });
    if let Some((color, panel_zone, panel_src_h)) = panel {
        layers.push(SolidLayer {
            x: 0,
            y: 0,
            tile_w: 320,
            tile_h: panel_zone,
            src_w: 320,
            src_h: panel_src_h,
            color,
        });
    }
    expected_solid_scene(&layers)
}

fn int_layer_saturation_extra() -> IntegratedCounts {
    let mut hits = IntegratedCounts::default();
    let mut sess = SessionProc::launch_wm_with_transport_and_timing(5000, 3000, "copy");
    wait_running_epoch(&sess, 1, "layer sat initial running");
    let window_color = [0x22, 0x33, 0x44, 0xFF];
    let panel_color = [0x1A, 0x2B, 0x3C, 0xFF];
    let panel_color2 = [0x3C, 0x2B, 0x1A, 0xFF];
    let mut client =
        SolidPipelinedClient::connect(&sess.socket_path, 160, 120, 8).expect("layer sat client");
    client
        .submit_solid(window_color)
        .expect("layer sat initial submit");
    wait_until(
        || {
            let _ = client.pump(Duration::from_millis(2));
            client.processed_callbacks() >= 1
        },
        T,
        "layer sat initial callback",
    )
    .expect("layer sat initial presented");
    let mut panel = LayerFixtureClient::connect(
        &sess.socket_path,
        FixtureLayer::Top,
        "pikes-sat-panel",
        false,
    )
    .expect("layer sat panel");
    panel.set_anchor(INT_ANCHOR_TOP_SIDES);
    panel.set_size(0, 24);
    panel.set_exclusive_zone(24);
    panel.set_keyboard_interactivity(0);
    let cfg = panel.handshake(T).expect("layer sat panel handshake");
    assert_eq!((cfg.width, cfg.height), (320, 24));
    panel
        .commit_solid(panel_color, 320, 24, T)
        .expect("layer sat panel commit");
    let panel_key = {
        let deadline = Instant::now() + T;
        loop {
            let st = sess.status();
            let layers = parse_layer_layout(&st).expect("layer sat layout");
            if layers.len() == 1 && layers[0].mapped && layers[0].configured {
                break layers[0].key();
            }
            assert!(Instant::now() < deadline, "layer sat panel timeout: {st:?}");
            std::thread::sleep(Duration::from_millis(3));
        }
    };
    let expected_before = int_layer_saturation_scene(window_color, Some((panel_color, 24, 24)));
    int_wait_output_pixels(&sess, 1, &expected_before, "layer sat initial output");
    let quiet = wait_wm_quiet(&sess, "layer sat initial quiet");
    let gen_before = field_u64(&quiet, "scene_generation");
    let usable_before = field(&quiet, "usable_area").to_string();
    let deferred_before = field_u64(&quiet, "wm_tx_deferred");
    let coalesced_before = field_u64(&quiet, "wm_tx_coalesced");
    sess.arm_fault("recv_pause");
    kill_pid(field_u64(&quiet, "worker_pid") as u32);
    let st_paused = wait_running_epoch(&sess, 2, "layer sat paused");
    assert!(field_u64(&st_paused, "worker_pid") > 0);
    let restored_hdr = int_wait_output_pixels(&sess, 2, &expected_before, "layer sat restored");
    let _ = wait_wm_quiet(&sess, "layer sat restored quiet");
    let mut prev = window_color;
    let mut try_colors = Vec::with_capacity(INT_SAT_ATTEMPTS);
    for i in 0..INT_SAT_ATTEMPTS {
        let v = mix64(0x5151_5151 ^ i as u64);
        let mut c = [
            ((v & 0xFF) as u8) | 1,
            (((v >> 8) & 0xFF) as u8) | 1,
            (((v >> 16) & 0xFF) as u8) | 1,
            0xFF,
        ];
        while c == prev || c == panel_color || c == panel_color2 {
            c[0] = c[0].wrapping_add(0x35);
        }
        try_colors.push(c);
        prev = c;
    }
    let released_before = client.release_total();
    let callbacks_before = client.processed_callbacks();
    let mut idx = 0usize;
    let mut marker_seen = false;
    let submit_deadline = Instant::now() + T;
    while idx < INT_SAT_ATTEMPTS {
        client
            .dispatch_pending_and_absorb()
            .expect("layer sat dispatch");
        while client.has_free_buffer() && idx < INT_SAT_ATTEMPTS {
            client
                .submit_solid(try_colors[idx])
                .expect("layer sat submit");
            idx += 1;
            if !marker_seen {
                let _ = wait_marker_for_epoch(&sess, 2, "layer sat recv marker");
                marker_seen = true;
            }
        }
        if idx < INT_SAT_ATTEMPTS {
            assert!(Instant::now() < submit_deadline, "layer sat submit timeout");
            client
                .pump(Duration::from_millis(1))
                .expect("layer sat pump");
        }
    }
    let saturated = loop {
        client
            .dispatch_pending_and_absorb()
            .expect("layer sat drain");
        let st = sess.status();
        if field_u64(&st, "in_flight") == 64
            && field_u64(&st, "pending_callbacks") == 64
            && field_u64(&st, "rejected_commits") >= (INT_SAT_ATTEMPTS - 64) as u64
            && client.release_total().saturating_sub(released_before) == INT_SAT_ATTEMPTS as u64
            && client.processed_callbacks() - callbacks_before == INT_SAT_ATTEMPTS - 64
            && client.pending_callbacks() == 64
        {
            break st;
        }
        assert!(
            Instant::now() < submit_deadline,
            "layer sat state timeout: {st:?}"
        );
        client
            .pump(Duration::from_millis(1))
            .expect("layer sat drain pump");
    };
    assert_eq!(field_u64(&saturated, "scene_generation"), gen_before + 64);
    assert_eq!(field(&saturated, "usable_area"), usable_before);
    // Unmap the panel and issue a fresh remap handshake while still saturated:
    // both coalesce into the bounded pending target without touching accepted
    // state or publishing an intermediate frame.
    panel.unmap().expect("layer sat panel unmap");
    let deferred = sess.status();
    assert_eq!(field(&deferred, "wm_tx_pending"), "1");
    assert_eq!(field_u64(&deferred, "wm_tx_deferred"), deferred_before + 1);
    assert_eq!(field(&deferred, "usable_area"), usable_before);
    assert_eq!(field_u64(&deferred, "scene_generation"), gen_before + 64);
    assert_eq!(
        sess.read_output().expect("layer sat deferred output").0.seq,
        restored_hdr.seq
    );
    let cfgs = panel.configure_count();
    panel.set_anchor(INT_ANCHOR_TOP_SIDES);
    panel.set_size(0, 24);
    panel.set_exclusive_zone(24);
    panel.set_keyboard_interactivity(0);
    panel
        .state_only_commit()
        .expect("layer sat remap state commit");
    let coalesced = sess.status();
    assert_eq!(field(&coalesced, "wm_tx_pending"), "1");
    assert_eq!(field_u64(&coalesced, "wm_tx_deferred"), deferred_before + 2);
    assert_eq!(
        field_u64(&coalesced, "wm_tx_coalesced"),
        coalesced_before + 1
    );
    assert_eq!(field(&coalesced, "usable_area"), usable_before);
    let marker = wait_marker_for_epoch(&sess, 2, "layer sat release marker");
    release_marker(&marker);
    let converged = fast_wait_status(&sess, "layer sat converged", T, |s| {
        field(s, "phase") == "running"
            && field(s, "restoring") == "0"
            && field_u64(s, "in_flight") == 0
            && field_u64(s, "pending_callbacks") == 0
            && field(s, "wm_tx_pending") == "0"
            && field(s, "scene_generation") == field(s, "scene_acked_generation")
            && field_u64(s, "retired_workers") == 0
    });
    assert_eq!(field_u64(&converged, "scene_generation"), gen_before + 65);
    assert_eq!(field_u64(&converged, "wm_tx_deferred"), deferred_before + 2);
    assert_eq!(
        field_u64(&converged, "wm_tx_coalesced"),
        coalesced_before + 1
    );
    panel
        .wait_configure_count(cfgs + 1, T)
        .expect("layer sat remap configure");
    let remap_cfg = panel.last_configure().expect("layer sat remap configure");
    panel
        .ack_configure(remap_cfg.serial)
        .expect("layer sat remap ack");
    panel
        .commit_solid(panel_color2, 320, 24, T)
        .expect("layer sat remap commit");
    wait_layer_mapped(&sess, &panel_key, true, "layer sat remapped");
    wait_solid_complete(&mut client, "layer sat client drain");
    assert_eq!(
        client.processed_callbacks(),
        client.submitted_frames() as usize
    );
    assert_eq!(client.release_total(), client.submitted_frames());
    let expected_final = int_layer_saturation_scene(try_colors[63], Some((panel_color2, 24, 24)));
    int_wait_output_pixels(&sess, 2, &expected_final, "layer sat final output");
    hits.layer_saturation_checks += 1;
    hits.layer_unmap_remaps += 1;
    hits.layer_maps += 1;
    hits.layer_stacking_checks += 1;
    hits.layer_recovery_checks += 1;
    hits.layer_forbidden_frames += 0;
    int_assert_no_forbidden(&hits, "layer_saturation_extra");
    sess.quit();
    hits
}

#[allow(clippy::too_many_arguments)]
fn int_layer_wait_layouts(
    sess: &SessionProc,
    zone: u32,
    overlay_mapped: bool,
    ws_zero: usize,
    panel_key: &str,
    overlay_key: &str,
    win_keys: &[String; 2],
    what: &str,
) -> BTreeMap<String, String> {
    let deadline = Instant::now() + T;
    loop {
        let st = sess.status();
        let layers = parse_layer_layout(&st).expect("parse layer layout");
        let wm = parse_wm_layout(&st).expect("parse wm layout");
        let panel_ok = layers.len() == 2
            && layers.iter().any(|e| {
                e.key() == panel_key
                    && e.layer == 2
                    && e.exclusive_zone == zone as i32
                    && e.req_h == zone
                    && e.mapped
                    && e.configured
                    && e.width == 320
                    && e.height == zone
                    && e.x == 0
                    && e.y == 0
            });
        let overlay_ok = layers.iter().any(|e| {
            e.key() == overlay_key
                && e.layer == 3
                && e.mapped == overlay_mapped
                && (!overlay_mapped
                    || (e.configured && e.width == 100 && e.height == 50 && e.x == 0 && e.y == 0))
        });
        let usable_ok = parse_usable_area(&st).ok() == Some((0, zone as i32, 320, 240 - zone));
        let wm_ok = wm.len() == 2
            && wm.iter().any(|e| e.key() == win_keys[0])
            && wm.iter().any(|e| e.key() == win_keys[1])
            && wm.iter().all(|e| {
                let visible = ws_zero == 0;
                e.visible == visible
                    && e.src_w == 160
                    && e.src_h == 216
                    && (!visible
                        || (e.x == if e.key() == win_keys[0] { 0 } else { 160 }
                            && e.y == zone as i32
                            && e.tile_w == 160
                            && e.tile_h == 240 - zone
                            && e.configured_w == 160
                            && e.configured_h == 240 - zone))
            });
        if st.get("phase").map(String::as_str) == Some("running")
            && field_u64(&st, "workspace") == (ws_zero as u64) + 1
            && panel_ok
            && overlay_ok
            && usable_ok
            && wm_ok
        {
            return st;
        }
        if Instant::now() >= deadline {
            panic!("{what}: layer/WM layout timeout; status={st:?}");
        }
        std::thread::sleep(Duration::from_millis(3));
    }
}

#[allow(clippy::too_many_arguments)]
fn int_kill_recover_scene(
    sess: &SessionProc,
    counts: &mut Counts,
    expected: &[u8],
    restore_pause: bool,
    epoch: &mut u64,
    pid: &mut u32,
    forbidden: Option<&mut u64>,
    what: &str,
) -> u64 {
    let t0 = Instant::now();
    counts.spawns += 1;
    counts.restarts += 1;
    if restore_pause {
        sess.arm_fault("restore_pause");
        kill_pid(*pid);
        let next = *epoch + 1;
        let marker = wait_marker_for_epoch(sess, next, &format!("{what} marker"));
        let allowed = vec![expected.to_vec()];
        if let Some(f) = forbidden {
            int_check_output_allowed(sess, &allowed, f, &format!("{what} paused"));
        }
        int_wait_output_pixels(sess, *epoch, expected, &format!("{what} paused output"));
        release_marker(&marker);
        let st = wait_running_epoch(sess, next, &format!("{what} recovery"));
        let new_pid = field_u64(&st, "worker_pid") as u32;
        assert_ne!(new_pid, *pid, "{what}: replacement pid");
        *epoch = next;
        *pid = new_pid;
    } else {
        kill_pid(*pid);
        let next = *epoch + 1;
        let st = wait_running_epoch(sess, next, &format!("{what} recovery"));
        let new_pid = field_u64(&st, "worker_pid") as u32;
        assert_ne!(new_pid, *pid, "{what}: replacement pid");
        *epoch = next;
        *pid = new_pid;
    }
    int_wait_output_pixels(sess, *epoch, expected, &format!("{what} restored"));
    t0.elapsed().as_millis() as u64
}

// Court 24: layer-shell panel/layer clients, exclusive zones, theme colors,
// workspace/hidden transitions, unmap/remap, exact stacking oracle and worker
// kill recovery (plus a bounded saturation unmap/remap subcase per shard).
fn run_integrated_layer_panel(range: Range<u64>, deadline: &Deadline, court: &mut CourtStats) {
    if range.is_empty() || deadline.expired() {
        return;
    }
    let theme_path = Path::new(INTEGRATED_THEME_PATH);
    assert!(theme_path.exists(), "pinned theme missing");
    let theme = load_theme(theme_path);
    let len = range_len(&range);
    let mut sess = SessionProc::launch_wm_with_theme(theme_path);
    wait_running_epoch(&sess, 1, "integrated layer initial running");
    let baseline = sess.status();
    assert_eq!(field(&baseline, "theme_background"), theme.bg_hex);
    assert_eq!(field(&baseline, "theme_foreground"), theme.fg_hex);
    assert_eq!(field(&baseline, "theme_accent"), theme.accent_hex);
    assert_eq!(field(&baseline, "theme_source"), "file");
    let mut counts = Counts::default();
    let mut hits = IntegratedCounts::default();
    let panel_color = [0x1A, 0x2B, 0x3C, 0xFF];
    let mut overlay_color = [0x91, 0xA2, 0xB3, 0xFF];
    let mut win_colors = [[0x70u8, 0x80, 0x90, 0xFF], [0x74, 0x84, 0x94, 0xFF]];
    let mut current_zone = 24u32;
    let mut overlay_mapped = true;
    let mut panel = LayerFixtureClient::connect(
        &sess.socket_path,
        FixtureLayer::Top,
        "pikes-int-panel",
        false,
    )
    .expect("integrated panel");
    panel.set_anchor(INT_ANCHOR_TOP_SIDES);
    panel.set_size(0, 24);
    panel.set_exclusive_zone(24);
    panel.set_keyboard_interactivity(0);
    let cfg = panel.handshake(T).expect("panel handshake");
    assert_eq!((cfg.width, cfg.height), (320, 24));
    panel
        .commit_solid(panel_color, 320, 24, T)
        .expect("panel commit");
    counts.accepted_connections += 1;
    counts.commits += 1;
    counts.callbacks += 1;
    counts.releases += 1;
    hits.layer_maps += 1;
    let mut overlay = LayerFixtureClient::connect(
        &sess.socket_path,
        FixtureLayer::Overlay,
        "pikes-int-overlay",
        false,
    )
    .expect("integrated overlay");
    overlay.set_anchor(INT_ANCHOR_TOP_LEFT);
    overlay.set_size(100, 50);
    overlay.set_exclusive_zone(0);
    overlay.set_keyboard_interactivity(0);
    let ocfg = overlay.handshake(T).expect("overlay handshake");
    assert_eq!((ocfg.width, ocfg.height), (100, 50));
    overlay
        .commit_solid(overlay_color, 100, 50, T)
        .expect("overlay commit");
    counts.accepted_connections += 1;
    counts.commits += 1;
    counts.callbacks += 1;
    counts.releases += 1;
    hits.layer_maps += 1;
    let mut a = WmFixtureClient::connect(&sess.socket_path, false).expect("layer win a");
    let mut b = WmFixtureClient::connect(&sess.socket_path, false).expect("layer win b");
    counts.accepted_connections += 2;
    a.commit_solid(win_colors[0], 160, 216, T)
        .expect("layer win a commit");
    counts.commits += 1;
    counts.callbacks += 1;
    counts.releases += 1;
    b.commit_solid(win_colors[1], 160, 216, T)
        .expect("layer win b commit");
    counts.commits += 1;
    counts.callbacks += 1;
    counts.releases += 1;
    let (panel_key, overlay_key, win_keys) = {
        let deadline = Instant::now() + T;
        loop {
            let st = sess.status();
            let layers = parse_layer_layout(&st).expect("layer layout");
            let wm = parse_wm_layout(&st).expect("wm layout");
            if layers.len() == 2 && layers.iter().all(|e| e.mapped && e.configured) && wm.len() == 2
            {
                let panel_key = layers
                    .iter()
                    .find(|e| e.layer == 2)
                    .expect("panel entry")
                    .key();
                let overlay_key = layers
                    .iter()
                    .find(|e| e.layer == 3)
                    .expect("overlay entry")
                    .key();
                break (panel_key, overlay_key, [wm[0].key(), wm[1].key()]);
            }
            assert!(
                Instant::now() < deadline,
                "layer initial layout timeout: {st:?}"
            );
            std::thread::sleep(Duration::from_millis(3));
        }
    };
    let conn_ids = sess.status()["active_connection_ids"].clone();
    let initial_expected = int_layer_expected_scene(
        &theme,
        panel_color,
        current_zone,
        Some(overlay_color),
        &win_colors,
        0,
    );
    int_layer_wait_layouts(
        &sess,
        current_zone,
        true,
        0,
        &panel_key,
        &overlay_key,
        &win_keys,
        "layer initial",
    );
    int_wait_output_pixels(&sess, 1, &initial_expected, "layer initial output");
    hits.layer_theme_checks += 1;
    hits.layer_stacking_checks += 1;
    let mut current_epoch = 1u64;
    let mut current_pid = field_u64(&baseline, "worker_pid") as u32;
    let mut trend = TrendCollector::new(len);
    for (ordinal, global_index) in range.enumerate() {
        if deadline.expired() {
            break;
        }
        let mut rng = SplitMix64(seed_for_integrated(
            IntegratedCourt::LayerPanel,
            global_index,
        ));
        let action = rng.next() % 4;
        let restore_pause = (rng.next() & 1) == 0;
        let hidden_update = (rng.next() & 1) == 0;
        let t0 = Instant::now();
        let verified_ms;
        match action {
            0 => {
                // Workspace switch hides windows; panel/overlay retained across
                // recovery; hidden window update shown on workspace switch back.
                int_shortcut(&sess, INT_MOD_ALT, INT_KEY_2, &mut counts);
                let hidden_expected = int_layer_expected_scene(
                    &theme,
                    panel_color,
                    current_zone,
                    Some(overlay_color),
                    &win_colors,
                    1,
                );
                int_layer_wait_layouts(
                    &sess,
                    current_zone,
                    true,
                    1,
                    &panel_key,
                    &overlay_key,
                    &win_keys,
                    "layer ws2",
                );
                int_wait_output_pixels(
                    &sess,
                    current_epoch,
                    &hidden_expected,
                    "layer hidden ws2 scene",
                );
                hits.layer_hidden_checks += 1;
                verified_ms = int_kill_recover_scene(
                    &sess,
                    &mut counts,
                    &hidden_expected,
                    restore_pause,
                    &mut current_epoch,
                    &mut current_pid,
                    Some(&mut hits.layer_forbidden_frames),
                    "layer hidden recovery",
                );
                hits.layer_recovery_checks += 1;
                hits.layer_stacking_checks += 1;
                if hidden_update {
                    let new_color =
                        int_color(rng.next(), &[panel_color, overlay_color, win_colors[1]]);
                    a.commit_solid(new_color, 160, 216, T)
                        .expect("layer hidden window update");
                    counts.commits += 1;
                    counts.callbacks += 1;
                    counts.releases += 1;
                    counts.hidden_commits += 1;
                    win_colors[0] = new_color;
                    fast_wait_status(&sess, "layer hidden update counted", T, |s| {
                        field_u64(s, "hidden_commits") == counts.hidden_commits
                            && field_u64(s, "scene_generation") > 0
                    });
                    int_wait_output_pixels(
                        &sess,
                        current_epoch,
                        &hidden_expected,
                        "layer hidden update kept hidden output",
                    );
                    hits.layer_hidden_checks += 1;
                }
                int_shortcut(&sess, INT_MOD_ALT, INT_KEY_1, &mut counts);
                let visible_expected = int_layer_expected_scene(
                    &theme,
                    panel_color,
                    current_zone,
                    Some(overlay_color),
                    &win_colors,
                    0,
                );
                int_layer_wait_layouts(
                    &sess,
                    current_zone,
                    true,
                    0,
                    &panel_key,
                    &overlay_key,
                    &win_keys,
                    "layer ws1 back",
                );
                int_wait_output_pixels(
                    &sess,
                    current_epoch,
                    &visible_expected,
                    "layer ws1 restored scene",
                );
            }
            1 => {
                // Exclusive zone change retiles windows atomically.
                let new_zone = if current_zone == 24 { 12 } else { 24 };
                let before_cfgs = panel.configure_count();
                panel.set_exclusive_zone(new_zone as i32);
                panel.set_size(0, new_zone);
                panel.state_only_commit().expect("panel state-only commit");
                panel
                    .wait_configure_count(before_cfgs + 1, T)
                    .expect("panel reconfigure");
                let cfg = panel.last_configure().expect("panel configure");
                assert_eq!((cfg.width, cfg.height), (320, new_zone));
                panel.ack_configure(cfg.serial).expect("panel ack");
                current_zone = new_zone;
                let expected = int_layer_expected_scene(
                    &theme,
                    panel_color,
                    current_zone,
                    Some(overlay_color),
                    &win_colors,
                    0,
                );
                int_layer_wait_layouts(
                    &sess,
                    current_zone,
                    true,
                    0,
                    &panel_key,
                    &overlay_key,
                    &win_keys,
                    "layer zone change",
                );
                int_wait_output_pixels(&sess, current_epoch, &expected, "layer zone scene");
                hits.layer_zone_changes += 1;
                hits.layer_theme_checks += 1;
                hits.layer_stacking_checks += 1;
                verified_ms = int_kill_recover_scene(
                    &sess,
                    &mut counts,
                    &expected,
                    restore_pause,
                    &mut current_epoch,
                    &mut current_pid,
                    Some(&mut hits.layer_forbidden_frames),
                    "layer zone recovery",
                );
                hits.layer_recovery_checks += 1;
            }
            2 => {
                // Unmap and remap overlay with fresh configure/ack; stacking
                // oracle checks no intermediate mixed frame is presented.
                overlay.unmap().expect("overlay unmap");
                int_layer_wait_layouts(
                    &sess,
                    current_zone,
                    false,
                    0,
                    &panel_key,
                    &overlay_key,
                    &win_keys,
                    "layer overlay unmapped",
                );
                let without = int_layer_expected_scene(
                    &theme,
                    panel_color,
                    current_zone,
                    None,
                    &win_colors,
                    0,
                );
                int_wait_output_pixels(
                    &sess,
                    current_epoch,
                    &without,
                    "layer overlay unmapped output",
                );
                overlay.set_anchor(INT_ANCHOR_TOP_LEFT);
                overlay.set_size(100, 50);
                overlay.set_exclusive_zone(0);
                overlay.set_keyboard_interactivity(0);
                let ocfg = overlay.handshake(T).expect("overlay remap handshake");
                assert_eq!((ocfg.width, ocfg.height), (100, 50));
                let new_color = int_color(
                    rng.next(),
                    &[panel_color, win_colors[0], win_colors[1], overlay_color],
                );
                overlay
                    .commit_solid(new_color, 100, 50, T)
                    .expect("overlay remap commit");
                counts.commits += 1;
                counts.callbacks += 1;
                counts.releases += 1;
                overlay_color = new_color;
                overlay_mapped = true;
                hits.layer_maps += 1;
                let expected = int_layer_expected_scene(
                    &theme,
                    panel_color,
                    current_zone,
                    Some(overlay_color),
                    &win_colors,
                    0,
                );
                int_layer_wait_layouts(
                    &sess,
                    current_zone,
                    true,
                    0,
                    &panel_key,
                    &overlay_key,
                    &win_keys,
                    "layer overlay remapped",
                );
                int_wait_output_pixels(
                    &sess,
                    current_epoch,
                    &expected,
                    "layer overlay remapped output",
                );
                hits.layer_unmap_remaps += 1;
                hits.layer_stacking_checks += 1;
                verified_ms = int_kill_recover_scene(
                    &sess,
                    &mut counts,
                    &expected,
                    restore_pause,
                    &mut current_epoch,
                    &mut current_pid,
                    Some(&mut hits.layer_forbidden_frames),
                    "layer remap recovery",
                );
                hits.layer_recovery_checks += 1;
            }
            _ => {
                let expected = int_layer_expected_scene(
                    &theme,
                    panel_color,
                    current_zone,
                    if overlay_mapped {
                        Some(overlay_color)
                    } else {
                        None
                    },
                    &win_colors,
                    0,
                );
                int_layer_wait_layouts(
                    &sess,
                    current_zone,
                    overlay_mapped,
                    0,
                    &panel_key,
                    &overlay_key,
                    &win_keys,
                    "layer plain",
                );
                int_wait_output_pixels(&sess, current_epoch, &expected, "layer plain output");
                hits.layer_theme_checks += 1;
                hits.layer_stacking_checks += 1;
                verified_ms = int_kill_recover_scene(
                    &sess,
                    &mut counts,
                    &expected,
                    restore_pause,
                    &mut current_epoch,
                    &mut current_pid,
                    Some(&mut hits.layer_forbidden_frames),
                    "layer plain recovery",
                );
                hits.layer_recovery_checks += 1;
            }
        }
        let st = int_wait_quiet(&sess, "layer quiet");
        assert_eq!(field_u64(&st, "active_connections"), 4);
        assert_eq!(field(&st, "active_connection_ids"), conn_ids.as_str());
        assert_eq!(
            field_u64(&st, "accepted_connections"),
            counts.accepted_connections
        );
        assert_eq!(field(&st, "theme_background"), theme.bg_hex);
        assert_eq!(field(&st, "theme_foreground"), theme.fg_hex);
        assert_eq!(field(&st, "theme_accent"), theme.accent_hex);
        court.observe_status(&st, false);
        court.record_recovery(
            field_u64(&st, "last_detect_us"),
            field_u64(&st, "last_recover_us"),
            verified_ms.max(t0.elapsed().as_millis() as u64),
        );
        a.drain_now().expect("layer win a drain");
        b.drain_now().expect("layer win b drain");
        trend.maybe_sample(ordinal as u64, &sess);
    }
    let final_status = int_wait_quiet(&sess, "integrated layer final quiet");
    int_finish_session(
        court,
        counts,
        &baseline,
        &final_status,
        trend,
        &hits,
        "integrated_layer_panel",
    );
    court.integrated.merge(&hits);
    int_assert_no_forbidden(&hits, "integrated_layer_panel");
    assert!(hits.layer_zone_changes > 0);
    assert!(hits.layer_unmap_remaps > 0);
    assert!(hits.layer_theme_checks > 0);
    assert!(hits.layer_stacking_checks > 0);
    sess.quit();
    let extra = int_layer_saturation_extra();
    court.integrated.merge(&extra);
    court.sessions += 1;
    assert!(extra.layer_saturation_checks > 0);
    int_assert_no_forbidden(&extra, "integrated_layer_panel_saturation");
}

// Court 25: trusted input-source broker attach/replace/detach/stall/malformed
// attempts, handshake-before-replace invariants, held-key release consistency,
// lock input isolation and worker kills while locked/unlocked.
fn run_integrated_input_source(range: Range<u64>, deadline: &Deadline, court: &mut CourtStats) {
    if range.is_empty() || deadline.expired() {
        return;
    }
    let len = range_len(&range);
    let mut sess = SessionProc::launch_with_input_source(1000, 3000);
    wait_running_epoch(&sess, 1, "integrated input initial running");
    let baseline = sess.status();
    assert_eq!(field(&baseline, "input_source_enabled"), "1");
    assert_eq!(field(&baseline, "input_source_policy"), "configured");
    let mut counts = Counts::default();
    let mut hits = IntegratedCounts::default();
    let mut ordinary = int_connect_seat(&sess);
    counts.accepted_connections += 1;
    int_commit_fixture(&mut ordinary, 1, &mut counts, "input ordinary initial");
    int_wait_output_pixels(&sess, 1, &expected_output(1), "input ordinary initial");
    let ordinary_id = sess.status()["active_connection_ids"].clone();
    let mut current_epoch = 1u64;
    let mut current_pid = field_u64(&baseline, "worker_pid") as u32;
    let mut trend = TrendCollector::new(len);
    let mut active: Option<FakeBroker> = None;
    let mut active_name = String::new();
    let mut expected_client_keys = 0usize;

    for (ordinal, global_index) in range.enumerate() {
        if deadline.expired() {
            break;
        }
        let mut rng = SplitMix64(seed_for_integrated(
            IntegratedCourt::InputSource,
            global_index,
        ));
        if active.is_none() {
            let mut broker = FakeBroker::connect(&sess);
            let name = format!("seat-{global_index}-a");
            broker.hello("keyboard,pointer", &name);
            fast_wait_status(&sess, "input attach", T, |s| {
                field(s, "input_source_connected") == "1" && field(s, "input_source_name") == name
            });
            hits.input_source_accepted += 1;
            hits.input_source_attaches += 1;
            active = Some(broker);
            active_name = name;
        }
        let action = rng.next() % 8;
        let restore_pause = (rng.next() & 1) == 0;
        let trigger = Instant::now();
        let mut locked_kill = false;
        let mut t_kill = Instant::now();
        match action {
            0 => {
                let broker = active.as_mut().expect("active broker");
                broker.send(&format!("key {INT_KEY_A} pressed"));
                broker.send(&format!("key {INT_KEY_A} released"));
                hits.input_source_events += 2;
                expected_client_keys += 2;
                ordinary
                    .wait_key_count(expected_client_keys, T)
                    .expect("input delivered key A");
            }
            1 => {
                let broker = active.as_mut().expect("active broker");
                broker.send(&format!("key {INT_KEY_A} pressed"));
                hits.input_source_events += 1;
                expected_client_keys += 1;
                wait_status_exact(&sess, "input held key", T, |s| field(s, "keys_down") == "1");
                ordinary
                    .wait_key_count(expected_client_keys, T)
                    .expect("input held press");
                let name = format!("seat-{global_index}-b");
                let mut replacement = FakeBroker::connect(&sess);
                replacement.hello("keyboard,pointer", &name);
                fast_wait_status(&sess, "input replacement", T, |s| {
                    field(s, "input_source_name") == name
                        && field(s, "input_source_connected") == "1"
                        && field(s, "keys_down") == "0"
                });
                hits.input_source_accepted += 1;
                hits.input_source_disconnects += 1;
                hits.input_source_replacements += 1;
                hits.input_source_held_releases += 1;
                expected_client_keys += 1;
                ordinary
                    .wait_key_count(expected_client_keys, T)
                    .expect("input old held release");
                assert_eq!(
                    ordinary.key_events().last().map(|e| (e.key, e.state)),
                    Some((INT_KEY_A, 0)),
                    "replacement must release old held key"
                );
                active = Some(replacement);
                active_name = name;
            }
            2 => {
                let before_rejected = hits.input_source_rejected;
                let mut partial1 = FakeBroker::connect(&sess);
                wait_status_exact(&sess, "input pending 1", T, |s| {
                    field(s, "input_source_pending") == "1"
                });
                let mut partial2 = FakeBroker::connect(&sess);
                wait_status_exact(&sess, "input pending 2", T, |s| {
                    field(s, "input_source_pending") == "2"
                });
                let excess = FakeBroker::connect(&sess);
                fast_wait_status(&sess, "input pending excess", T, |s| {
                    field_u64(s, "input_source_rejected") > before_rejected
                });
                drop(excess);
                partial1.raw(b"");
                partial2.raw(b"");
                partial1.disconnect();
                partial2.disconnect();
                fast_wait_status(&sess, "input pending drained", T, |s| {
                    field(s, "input_source_pending") == "0"
                        && field_u64(s, "input_source_rejected") == before_rejected + 3
                });
                hits.input_source_rejected += 3;
                hits.input_source_rejections_hit += 3;
                hits.input_source_pending_checks += 1;
                let broker = active.as_mut().expect("active broker");
                broker.send(&format!("key {INT_KEY_B} pressed"));
                broker.send(&format!("key {INT_KEY_B} released"));
                hits.input_source_events += 2;
                expected_client_keys += 2;
                ordinary
                    .wait_key_count(expected_client_keys, T)
                    .expect("active broker works after pending churn");
            }
            3 => {
                let mut bad = FakeBroker::connect(&sess);
                bad.send("hello caps=touch name=bad");
                fast_wait_status(&sess, "input bad hello rejected", T, |s| {
                    field_u64(s, "input_source_rejected") == hits.input_source_rejected + 1
                });
                hits.input_source_rejected += 1;
                hits.input_source_rejections_hit += 1;
                hits.input_source_handshake_checks += 1;
                let st = sess.status();
                assert_eq!(field(&st, "input_source_connected"), "1");
                assert_eq!(field(&st, "input_source_name"), active_name);
                drop(bad);
            }
            4 => {
                let broker = active.as_mut().expect("active broker");
                broker.send("pointer-move not-a-number 4");
                fast_wait_status(&sess, "input malformed active rejected", T, |s| {
                    field(s, "input_source_connected") == "0"
                        && field_u64(s, "input_source_rejected") == hits.input_source_rejected + 1
                        && field_u64(s, "input_source_disconnects")
                            == hits.input_source_disconnects + 1
                });
                hits.input_source_rejected += 1;
                hits.input_source_rejections_hit += 1;
                hits.input_source_disconnects += 1;
                hits.input_source_handshake_checks += 1;
                active = None;
                active_name.clear();
            }
            5 => {
                let broker = active.take().expect("active broker");
                broker.disconnect();
                fast_wait_status(&sess, "input detached", T, |s| {
                    field(s, "input_source_connected") == "0"
                        && field_u64(s, "input_source_disconnects")
                            == hits.input_source_disconnects + 1
                });
                hits.input_source_disconnects += 1;
                hits.input_source_detaches_hit += 1;
                let name = format!("seat-{global_index}-c");
                let mut fresh = FakeBroker::connect(&sess);
                fresh.hello("keyboard,pointer", &name);
                fast_wait_status(&sess, "input reconnect", T, |s| {
                    field(s, "input_source_connected") == "1"
                        && field(s, "input_source_name") == name
                });
                hits.input_source_accepted += 1;
                hits.input_source_attaches += 1;
                fresh.send(&format!("key {INT_KEY_B} pressed"));
                fresh.send(&format!("key {INT_KEY_B} released"));
                hits.input_source_events += 2;
                expected_client_keys += 2;
                ordinary
                    .wait_key_count(expected_client_keys, T)
                    .expect("input after reconnect");
                active = Some(fresh);
                active_name = name;
            }
            6 => {
                let lock_color = int_color(rng.next(), &[SECURE_BLANK]);
                let mut lock = LockFixtureClient::connect(&sess.lock_socket_path, true)
                    .expect("input lock client");
                counts.accepted_connections += 1;
                let _ = lock
                    .lock_and_commit(lock_color, 320, 240, T)
                    .expect("input lock commit");
                lock.wait_locked(T).expect("input lock locked");
                hits.lock_surface_commits += 1;
                int_wait_output_pixels(
                    &sess,
                    current_epoch,
                    &int_full_scene(lock_color),
                    "input lock frame",
                );
                lock.wait_keyboard_enter_count(1, T)
                    .expect("input lock keyboard enter");
                let ordinary_before = ordinary.key_events().len();
                {
                    let broker = active.as_mut().expect("active broker");
                    broker.send(&format!("key {INT_KEY_B} pressed"));
                    broker.send(&format!("key {INT_KEY_B} released"));
                }
                hits.input_source_events += 2;
                lock.wait_key_count(2, T)
                    .expect("input lock receives broker keys");
                ordinary
                    .pump(Duration::from_millis(5))
                    .expect("ordinary pump");
                assert_eq!(
                    ordinary.key_events().len(),
                    ordinary_before,
                    "locked input leaked"
                );
                hits.lock_input_isolated_checks += 1;
                hits.input_source_locked_checks += 1;
                // Worker kill while locked: lock state, lock scene and the
                // active broker survive; no unlock on broker state changes.
                t_kill = Instant::now();
                counts.spawns += 1;
                counts.restarts += 1;
                hits.presenter_failures += 1;
                let next = current_epoch + 1;
                if restore_pause {
                    sess.arm_fault("restore_pause");
                    kill_pid(current_pid);
                    let marker = wait_marker_for_epoch(&sess, next, "input lock restore marker");
                    int_wait_output_pixels(
                        &sess,
                        current_epoch,
                        &int_full_scene(lock_color),
                        "input lock paused output",
                    );
                    release_marker(&marker);
                } else {
                    kill_pid(current_pid);
                }
                let st = wait_running_epoch(&sess, next, "input lock kill recovery");
                let pid = field_u64(&st, "worker_pid") as u32;
                assert_ne!(pid, current_pid, "input lock replacement pid");
                assert_eq!(field(&st, "lock_phase"), "locked");
                assert_eq!(field(&st, "input_source_connected"), "1");
                assert_eq!(field(&st, "input_source_name"), active_name);
                current_epoch = next;
                current_pid = pid;
                int_wait_output_pixels(
                    &sess,
                    current_epoch,
                    &int_full_scene(lock_color),
                    "input lock restored",
                );
                lock.unlock_and_destroy().expect("input lock unlock");
                int_wait_phase(&sess, "unlocked", "input lock unlocked");
                hits.lock_unlocks += 1;
                int_wait_output_pixels(
                    &sess,
                    current_epoch,
                    &expected_output(1),
                    "input ordinary restored",
                );
                drop(lock);
                fast_wait_status(&sess, "input lock cleanup", T, |s| {
                    field_u64(s, "active_connections") == 1
                        && field(s, "active_connection_ids") == ordinary_id
                        && field_u64(s, "accepted_connections") == counts.accepted_connections
                });
                hits.input_source_worker_kills += 1;
                locked_kill = true;
            }
            _ => {
                let stalled = FakeBroker::connect(&sess);
                wait_status_exact(&sess, "input stalled pending", T, |s| {
                    field(s, "input_source_pending") == "1"
                });
                hits.input_source_pending_checks += 1;
                hits.input_source_handshake_checks += 1;
                {
                    let broker = active.as_mut().expect("active broker");
                    broker.send(&format!("key {INT_KEY_A} pressed"));
                    broker.send(&format!("key {INT_KEY_A} released"));
                }
                hits.input_source_events += 2;
                expected_client_keys += 2;
                ordinary
                    .wait_key_count(expected_client_keys, T)
                    .expect("active works with stalled pending");
                t_kill = Instant::now();
                counts.spawns += 1;
                counts.restarts += 1;
                hits.presenter_failures += 1;
                if restore_pause {
                    sess.arm_fault("restore_pause");
                }
                kill_pid(current_pid);
                let next = current_epoch + 1;
                if restore_pause {
                    let marker = wait_marker_for_epoch(&sess, next, "input stalled restore marker");
                    int_wait_output_pixels(
                        &sess,
                        current_epoch,
                        &expected_output(1),
                        "input stalled paused output",
                    );
                    release_marker(&marker);
                }
                let st = wait_running_epoch(&sess, next, "input stalled recovery");
                let pid = field_u64(&st, "worker_pid") as u32;
                assert_ne!(pid, current_pid, "input stalled replacement pid");
                current_epoch = next;
                current_pid = pid;
                int_wait_output_pixels(
                    &sess,
                    current_epoch,
                    &expected_output(1),
                    "input restored with stalled pending",
                );
                drop(stalled);
                fast_wait_status(&sess, "input stalled drained", T, |s| {
                    field(s, "input_source_pending") == "0"
                        && field_u64(s, "input_source_rejected") == hits.input_source_rejected + 1
                });
                hits.input_source_rejected += 1;
                hits.input_source_rejections_hit += 1;
                hits.input_source_worker_kills += 1;
                locked_kill = true;
            }
        }
        if !locked_kill {
            let expected = expected_output(1);
            t_kill = Instant::now();
            counts.spawns += 1;
            counts.restarts += 1;
            hits.presenter_failures += 1;
            if restore_pause {
                sess.arm_fault("restore_pause");
                kill_pid(current_pid);
                let next = current_epoch + 1;
                let marker = wait_marker_for_epoch(&sess, next, "input restore marker");
                int_wait_output_pixels(&sess, current_epoch, &expected, "input paused output");
                release_marker(&marker);
                let st = wait_running_epoch(&sess, next, "input restore recovery");
                let pid = field_u64(&st, "worker_pid") as u32;
                assert_ne!(pid, current_pid, "input restore replacement pid");
                current_epoch = next;
                current_pid = pid;
            } else {
                kill_pid(current_pid);
                let next = current_epoch + 1;
                let st = wait_running_epoch(&sess, next, "input idle recovery");
                let pid = field_u64(&st, "worker_pid") as u32;
                assert_ne!(pid, current_pid, "input idle replacement pid");
                current_epoch = next;
                current_pid = pid;
            }
            int_wait_output_pixels(
                &sess,
                current_epoch,
                &expected,
                "input ordinary restored after kill",
            );
            hits.input_source_worker_kills += 1;
        }
        let verified_ms = t_kill.elapsed().as_millis() as u64;
        let st = int_wait_quiet(&sess, "input quiet");
        assert_eq!(field_u64(&st, "active_connections"), 1);
        assert_eq!(field(&st, "active_connection_ids"), ordinary_id);
        assert_eq!(
            field_u64(&st, "accepted_connections"),
            counts.accepted_connections
        );
        if active.is_some() {
            assert_eq!(field(&st, "input_source_connected"), "1");
            assert_eq!(field(&st, "input_source_name"), active_name);
        } else {
            assert_eq!(field(&st, "input_source_connected"), "0");
        }
        assert_eq!(
            field_u64(&st, "input_source_accepted"),
            hits.input_source_accepted
        );
        assert_eq!(
            field_u64(&st, "input_source_rejected"),
            hits.input_source_rejected
        );
        assert_eq!(
            field_u64(&st, "input_source_disconnects"),
            hits.input_source_disconnects
        );
        assert_eq!(
            field_u64(&st, "input_source_events"),
            hits.input_source_events
        );
        court.observe_status(&st, false);
        court.record_recovery(
            field_u64(&st, "last_detect_us"),
            field_u64(&st, "last_recover_us"),
            verified_ms,
        );
        ordinary
            .drain_events()
            .unwrap_or_else(|e| panic!("input ordinary drain: {e}"));
        let _ = trigger;
        trend.maybe_sample(ordinal as u64, &sess);
    }
    let final_status = int_wait_quiet(&sess, "integrated input final quiet");
    int_finish_session(
        court,
        counts,
        &baseline,
        &final_status,
        trend,
        &hits,
        "integrated_input_source",
    );
    if let Some(broker) = active.take() {
        broker.disconnect();
    }
    assert!(hits.input_source_replacements > 0);
    assert!(hits.input_source_rejections_hit > 0);
    assert!(hits.input_source_pending_checks > 0);
    assert!(hits.input_source_locked_checks > 0);
    assert!(hits.input_source_held_releases > 0);
    sess.quit();

    // Bounded fail-closed policy check on a separate no-policy session.
    let mut fail_closed = SessionProc::launch_input_source_no_policy(1000, 3000);
    fail_closed.wait_epoch_running(1, T);
    let base = fail_closed.status();
    assert_eq!(field(&base, "input_source_policy"), "none");
    let mut rejected = FakeBroker::connect(&fail_closed);
    rejected.hello("keyboard,pointer", "untrusted");
    fast_wait_status(&fail_closed, "input no-policy reject", T, |s| {
        field_u64(s, "input_source_rejected") == 1 && field(s, "input_source_connected") == "0"
    });
    let st = fail_closed.status();
    assert_eq!(field_u64(&st, "input_source_accepted"), 0);
    assert_eq!(field_u64(&st, "input_source_pending"), 0);
    drop(rejected);
    fail_closed.quit();
    hits.input_source_policy_checks += 1;
    court.integrated.merge(&hits);
    court.sessions += 1;
}

fn wait_status_exact<F>(
    sess: &SessionProc,
    what: &str,
    timeout: Duration,
    mut pred: F,
) -> BTreeMap<String, String>
where
    F: FnMut(&BTreeMap<String, String>) -> bool,
{
    fast_wait_status(sess, what, timeout, |s| pred(s))
}

fn int_omarchy_scene(theme: &ThemeExpect, colors: &[[u8; 4]; 2], ws_zero: usize) -> Vec<u8> {
    let mut layers = Vec::new();
    if ws_zero == 0 {
        layers.push(SolidLayer {
            x: 0,
            y: 0,
            tile_w: 160,
            tile_h: 240,
            src_w: 160,
            src_h: 240,
            color: colors[0],
        });
        layers.push(SolidLayer {
            x: 160,
            y: 0,
            tile_w: 160,
            tile_h: 240,
            src_w: 160,
            src_h: 240,
            color: colors[1],
        });
    }
    integrated_scene_bg(theme.bg, &layers)
}

fn int_omarchy_wait_layout(
    sess: &SessionProc,
    ws_zero: usize,
    focus: usize,
    keys: &[String; 2],
    what: &str,
) -> BTreeMap<String, String> {
    let deadline = Instant::now() + T;
    loop {
        let st = sess.status();
        let layout = parse_wm_layout(&st).expect("omarchy wm layout");
        let focus_key = if ws_zero == 0 {
            keys[focus].clone()
        } else {
            "-".to_string()
        };
        let layout_ok = layout.len() == 2
            && layout.iter().any(|e| e.key() == keys[0])
            && layout.iter().any(|e| e.key() == keys[1])
            && layout.iter().all(|e| {
                let id = if e.key() == keys[0] { 0 } else { 1 };
                let visible = ws_zero == 0;
                e.workspace == 1
                    && e.src_w == 160
                    && e.src_h == 240
                    && e.visible == visible
                    && e.focused == (id == focus)
                    && e.x == if id == 0 { 0 } else { 160 }
                    && e.y == 0
                    && e.tile_w == 160
                    && e.tile_h == 240
                    && (!visible
                        || (e.configured_w == 160
                            && e.configured_h == 240
                            && e.configured_active == (id == focus)))
            });
        if st.get("phase").map(String::as_str) == Some("running")
            && field_u64(&st, "workspace") == (ws_zero as u64) + 1
            && field(&st, "wm_focus") == focus_key
            && field(&st, "keyboard_focus") == focus_key
            && layout_ok
        {
            return st;
        }
        if Instant::now() >= deadline {
            panic!("{what}: omarchy layout timeout; status={st:?}");
        }
        std::thread::sleep(Duration::from_millis(3));
    }
}

#[allow(clippy::too_many_arguments)]
fn int_check_adapter_state(
    state: &str,
    theme: &ThemeExpect,
    ws_zero: usize,
    focus: usize,
    keys: &[String; 2],
    colors: &[[u8; 4]; 2],
    titles: &[String; 2],
    apps: &[String; 2],
    locked: bool,
    what: &str,
) {
    assert!(state.contains("\"wm\":true"), "{what}: wm flag: {state}");
    assert!(
        state.contains(&format!("\"workspace\":{}", ws_zero + 1)),
        "{what}: workspace: {state}"
    );
    assert!(state.contains("\"workspaceCount\":10"));
    let windows_on_ws = if ws_zero == 0 { 2 } else { 0 };
    assert!(
        state.contains(&format!(
            "\"id\":{},\"active\":true,\"windows\":{windows_on_ws}",
            ws_zero + 1
        )),
        "{what}: active workspace entry: {state}"
    );
    if ws_zero == 0 {
        assert!(
            state.contains(&format!("\"focus\":{{\"id\":\"{}\"", keys[focus])),
            "{what}: focus key: {state}"
        );
    } else {
        assert!(
            state.contains("\"focus\":null"),
            "{what}: null focus: {state}"
        );
    }
    let theme_part = format!(
        "\"theme\":{{\"source\":\"file\",\"background\":\"#{}\",\"foreground\":\"#{}\",\"accent\":\"#{}\"}}",
        theme.bg_hex, theme.fg_hex, theme.accent_hex
    );
    assert!(state.contains(&theme_part), "{what}: theme part: {state}");
    assert!(
        state.contains(&format!(
            "\"locked\":{locked},\"lockPhase\":\"{}\"",
            if locked { "locked" } else { "unlocked" }
        )),
        "{what}: lock state: {state}"
    );
    for id in 0..2 {
        let visible = ws_zero == 0;
        let marker = format!(
            "\"id\":\"{}\",\"workspace\":1,\"x\":{},\"y\":0,\"width\":160,\"height\":240,\"focused\":{},\"visible\":{visible},\"appId\":\"{}\",\"title\":\"{}\"",
            keys[id],
            if id == 0 { 0 } else { 160 },
            id == focus,
            apps[id],
            titles[id]
        );
        assert!(
            state.contains(&marker),
            "{what}: window {id} marker: {state}"
        );
        let _ = colors[id];
    }
    assert!(
        state.contains("\"windowsTotal\":2"),
        "{what}: windowsTotal: {state}"
    );
}

// Court 26: native Omarchy adapter state/command consistency across worker
// kills, lock rejection, workspace/focus/theme/window updates.
fn run_integrated_omarchy_adapter(range: Range<u64>, deadline: &Deadline, court: &mut CourtStats) {
    if range.is_empty() || deadline.expired() {
        return;
    }
    let theme_path = Path::new(INTEGRATED_THEME_PATH);
    assert!(theme_path.exists(), "pinned theme missing");
    let theme = load_theme(theme_path);
    let len = range_len(&range);
    let mut sess = SessionProc::launch_wm_with_theme(theme_path);
    wait_running_epoch(&sess, 1, "integrated omarchy initial running");
    let baseline = sess.status();
    assert_eq!(field(&baseline, "theme_background"), theme.bg_hex);
    assert_eq!(field(&baseline, "theme_foreground"), theme.fg_hex);
    assert_eq!(field(&baseline, "theme_accent"), theme.accent_hex);
    assert_eq!(field(&baseline, "theme_source"), "file");
    let mut counts = Counts::default();
    let mut hits = IntegratedCounts::default();
    let mut a = WmFixtureClient::connect(&sess.socket_path, true).expect("omarchy a");
    let mut b = WmFixtureClient::connect(&sess.socket_path, true).expect("omarchy b");
    counts.accepted_connections += 2;
    let mut apps = ["pikes.alpha".to_string(), "pikes.beta".to_string()];
    let mut titles = ["alpha-title".to_string(), "beta-title".to_string()];
    let mut colors = [[0x11u8, 0x22, 0x33, 0xFF], [0x44, 0x55, 0x66, 0xFF]];
    a.set_title(&titles[0]);
    a.set_app_id(&apps[0]);
    b.set_title(&titles[1]);
    b.set_app_id(&apps[1]);
    a.commit_solid(colors[0], 160, 240, T)
        .expect("omarchy a commit");
    counts.commits += 1;
    counts.callbacks += 1;
    counts.releases += 1;
    b.commit_solid(colors[1], 160, 240, T)
        .expect("omarchy b commit");
    counts.commits += 1;
    counts.callbacks += 1;
    counts.releases += 1;
    let keys = {
        let deadline = Instant::now() + T;
        loop {
            let st = sess.status();
            let layout = parse_wm_layout(&st).expect("omarchy layout");
            if layout.len() == 2 {
                break [layout[0].key(), layout[1].key()];
            }
            assert!(
                Instant::now() < deadline,
                "omarchy initial layout timeout: {st:?}"
            );
            std::thread::sleep(Duration::from_millis(3));
        }
    };
    let win_keys = [keys[0].clone(), keys[1].clone()];
    let mut current_ws = 0usize;
    let mut focus = 1usize;
    let st = int_omarchy_wait_layout(&sess, current_ws, focus, &win_keys, "omarchy initial");
    let _ = st;
    let expected = int_omarchy_scene(&theme, &colors, current_ws);
    int_wait_output_pixels(&sess, 1, &expected, "omarchy initial output");
    let initial_state = int_adapter_once(&sess);
    hits.omarchy_observations += 1;
    hits.omarchy_theme_checks += 1;
    int_check_adapter_state(
        &initial_state,
        &theme,
        current_ws,
        focus,
        &win_keys,
        &colors,
        &titles,
        &apps,
        false,
        "omarchy initial",
    );
    let conn_ids = sess.status()["active_connection_ids"].clone();
    let mut current_epoch = 1u64;
    let mut current_pid = field_u64(&baseline, "worker_pid") as u32;
    let mut trend = TrendCollector::new(len);

    for (ordinal, global_index) in range.enumerate() {
        if deadline.expired() {
            break;
        }
        let mut rng = SplitMix64(seed_for_integrated(
            IntegratedCourt::OmarchyAdapter,
            global_index,
        ));
        let action = rng.next() % 5;
        let restore_pause = (rng.next() & 1) == 0;
        let trigger = Instant::now();
        let mut locked_kill = false;
        let mut t_kill = Instant::now();
        match action {
            0 => {
                let target_ws = (current_ws + 1 + (rng.next() % 2) as usize) % 3;
                let (ok, stdout, stderr) =
                    int_run_adapter(&sess, &["--workspace", &(target_ws + 1).to_string()]);
                assert!(ok, "adapter workspace command failed: {stderr}");
                assert!(stdout.contains(&format!("ok wm-workspace {}", target_ws + 1)));
                current_ws = target_ws;
                counts.wm_commands += 1;
                hits.omarchy_commands += 1;
                hits.omarchy_workspace_updates += 1;
                int_omarchy_wait_layout(&sess, current_ws, focus, &win_keys, "omarchy ws");
                let expected = int_omarchy_scene(&theme, &colors, current_ws);
                int_wait_output_pixels(&sess, current_epoch, &expected, "omarchy ws output");
            }
            1 => {
                if current_ws != 0 {
                    let (ok, _, stderr) = int_run_adapter(&sess, &["--workspace", "1"]);
                    assert!(ok, "adapter workspace 1 failed: {stderr}");
                    current_ws = 0;
                    counts.wm_commands += 1;
                    hits.omarchy_commands += 1;
                    hits.omarchy_workspace_updates += 1;
                    int_omarchy_wait_layout(
                        &sess,
                        current_ws,
                        focus,
                        &win_keys,
                        "omarchy back ws1",
                    );
                    let expected = int_omarchy_scene(&theme, &colors, current_ws);
                    int_wait_output_pixels(
                        &sess,
                        current_epoch,
                        &expected,
                        "omarchy back ws1 output",
                    );
                }
                let dir = if rng.next() & 1 == 0 { "next" } else { "prev" };
                let (ok, stdout, stderr) = int_run_adapter(&sess, &["--focus", dir]);
                assert!(ok, "adapter focus command failed: {stderr}");
                assert!(stdout.contains(&format!("ok wm-focus {dir}")));
                focus = 1 - focus;
                counts.wm_commands += 1;
                hits.omarchy_commands += 1;
                hits.omarchy_focus_updates += 1;
                int_omarchy_wait_layout(&sess, current_ws, focus, &win_keys, "omarchy focus");
                let expected = int_omarchy_scene(&theme, &colors, current_ws);
                int_wait_output_pixels(&sess, current_epoch, &expected, "omarchy focus output");
            }
            2 => {
                let id = (rng.next() & 1) as usize;
                let title = format!("win-{global_index}-{id}");
                let app = format!("pikes.dyn{id}");
                let new_color = int_color(rng.next(), &colors);
                match id {
                    0 => {
                        a.set_title(&title);
                        a.set_app_id(&app);
                        a.commit_solid(new_color, 160, 240, T)
                            .expect("omarchy a update");
                    }
                    _ => {
                        b.set_title(&title);
                        b.set_app_id(&app);
                        b.commit_solid(new_color, 160, 240, T)
                            .expect("omarchy b update");
                    }
                }
                counts.commits += 1;
                counts.callbacks += 1;
                counts.releases += 1;
                if current_ws != 0 {
                    counts.hidden_commits += 1;
                }
                colors[id] = new_color;
                titles[id] = title;
                apps[id] = app;
                hits.omarchy_window_updates += 1;
                let expected = int_omarchy_scene(&theme, &colors, current_ws);
                int_omarchy_wait_layout(&sess, current_ws, focus, &win_keys, "omarchy update");
                int_wait_output_pixels(&sess, current_epoch, &expected, "omarchy update output");
            }
            3 => {
                // Pure observation of authority state via the adapter.
                let expected = int_omarchy_scene(&theme, &colors, current_ws);
                int_wait_output_pixels(&sess, current_epoch, &expected, "omarchy observe output");
                hits.omarchy_theme_checks += 1;
            }
            _ => {
                let lock_color = int_color(rng.next(), &[SECURE_BLANK]);
                let mut lock = LockFixtureClient::connect(&sess.lock_socket_path, false)
                    .expect("omarchy lock client");
                counts.accepted_connections += 1;
                let _ = lock
                    .lock_and_commit(lock_color, 320, 240, T)
                    .expect("omarchy lock commit");
                lock.wait_locked(T).expect("omarchy lock locked");
                hits.lock_surface_commits += 1;
                int_wait_output_pixels(
                    &sess,
                    current_epoch,
                    &int_full_scene(lock_color),
                    "omarchy lock frame",
                );
                // Adapter state remains truthful while locked; commands rejected.
                let locked_state = int_adapter_once(&sess);
                hits.omarchy_observations += 1;
                assert!(locked_state.contains("\"locked\":true"));
                assert!(locked_state.contains("\"lockPhase\":\"locked\""));
                assert!(locked_state.contains(&format!("\"workspace\":{}", current_ws + 1)));
                assert!(locked_state.contains("\"windowsTotal\":2"));
                for (args, needle) in [
                    (["--workspace", "2"], "locked"),
                    (["--focus", "next"], "locked"),
                ] {
                    let (ok, out, err) = int_run_adapter(&sess, &args);
                    assert!(!ok, "adapter command must fail while locked: {args:?}");
                    assert!(
                        out.contains(needle) || err.contains(needle),
                        "unexpected locked command error: out={out} err={err}"
                    );
                    hits.omarchy_commands_locked_rejected += 1;
                }
                hits.omarchy_locked_checks += 1;
                t_kill = Instant::now();
                counts.spawns += 1;
                counts.restarts += 1;
                hits.presenter_failures += 1;
                let next = current_epoch + 1;
                if restore_pause {
                    sess.arm_fault("restore_pause");
                    kill_pid(current_pid);
                    let marker = wait_marker_for_epoch(&sess, next, "omarchy lock restore marker");
                    int_wait_output_pixels(
                        &sess,
                        current_epoch,
                        &int_full_scene(lock_color),
                        "omarchy lock paused output",
                    );
                    release_marker(&marker);
                } else {
                    kill_pid(current_pid);
                }
                let st = wait_running_epoch(&sess, next, "omarchy lock recovery");
                let pid = field_u64(&st, "worker_pid") as u32;
                assert_ne!(pid, current_pid, "omarchy lock replacement pid");
                assert_eq!(field(&st, "lock_phase"), "locked");
                current_epoch = next;
                current_pid = pid;
                int_wait_output_pixels(
                    &sess,
                    current_epoch,
                    &int_full_scene(lock_color),
                    "omarchy lock restored",
                );
                lock.unlock_and_destroy().expect("omarchy lock unlock");
                int_wait_phase(&sess, "unlocked", "omarchy unlocked");
                hits.lock_unlocks += 1;
                let expected = int_omarchy_scene(&theme, &colors, current_ws);
                int_wait_output_pixels(
                    &sess,
                    current_epoch,
                    &expected,
                    "omarchy ordinary restored",
                );
                drop(lock);
                fast_wait_status(&sess, "omarchy lock cleanup", T, |s| {
                    field_u64(s, "active_connections") == 2
                        && field(s, "active_connection_ids") == conn_ids.as_str()
                        && field_u64(s, "accepted_connections") == counts.accepted_connections
                });
                hits.omarchy_recovery_checks += 1;
                locked_kill = true;
            }
        }
        if !locked_kill {
            let expected = int_omarchy_scene(&theme, &colors, current_ws);
            t_kill = Instant::now();
            hits.presenter_failures += 1;
            let _ = int_kill_recover_scene(
                &sess,
                &mut counts,
                &expected,
                restore_pause,
                &mut current_epoch,
                &mut current_pid,
                None,
                "omarchy recovery",
            );
            hits.omarchy_recovery_checks += 1;
        }
        let verified_ms = t_kill.elapsed().as_millis() as u64;
        let st = int_wait_quiet(&sess, "omarchy quiet");
        assert_eq!(field_u64(&st, "active_connections"), 2);
        assert_eq!(field(&st, "active_connection_ids"), conn_ids.as_str());
        assert_eq!(
            field_u64(&st, "accepted_connections"),
            counts.accepted_connections
        );
        assert_eq!(field(&st, "theme_background"), theme.bg_hex);
        let state = int_adapter_once(&sess);
        hits.omarchy_observations += 1;
        hits.omarchy_theme_checks += 1;
        int_check_adapter_state(
            &state,
            &theme,
            current_ws,
            focus,
            &win_keys,
            &colors,
            &titles,
            &apps,
            false,
            "omarchy post-recovery",
        );
        court.observe_status(&st, false);
        court.record_recovery(
            field_u64(&st, "last_detect_us"),
            field_u64(&st, "last_recover_us"),
            verified_ms.max(trigger.elapsed().as_millis() as u64),
        );
        a.drain_now().expect("omarchy a drain");
        b.drain_now().expect("omarchy b drain");
        trend.maybe_sample(ordinal as u64, &sess);
    }
    let final_status = int_wait_quiet(&sess, "integrated omarchy final quiet");
    int_finish_session(
        court,
        counts,
        &baseline,
        &final_status,
        trend,
        &hits,
        "integrated_omarchy_adapter",
    );
    court.integrated.merge(&hits);
    assert!(hits.omarchy_observations > 0);
    assert!(hits.omarchy_commands > 0);
    assert!(hits.omarchy_commands_locked_rejected > 0);
    assert!(hits.omarchy_workspace_updates > 0);
    assert!(hits.omarchy_focus_updates > 0);
    assert!(hits.omarchy_window_updates > 0);
    assert!(hits.omarchy_theme_checks > 0);
    sess.quit();
}

struct IntMixed {
    sess: SessionProc,
    model: WmTestModel,
    a: WmFixtureClient,
    b: WmFixtureClient,
    c: WmFixtureClient,
    panel: LayerFixtureClient,
    panel_color: [u8; 4],
    broker: FakeBroker,
    counts: Counts,
    wm: WmCounts,
    hits: IntegratedCounts,
    pos: WmOutputPos,
    current_epoch: u64,
    current_pid: u32,
    conn_ids: String,
    panel_key: String,
    baseline: BTreeMap<String, String>,
}

impl IntMixed {
    fn new() -> Self {
        let sess = SessionProc::launch_with_input_source_wm(5000, 3000);
        wait_running_epoch(&sess, 1, "integrated mixed initial running");
        let baseline = sess.status();
        let mut counts = Counts::default();
        let mut wm = WmCounts::default();
        let mut hits = IntegratedCounts::default();
        let colors = vec![
            wm_fresh_color([0x14, 0x24, 0x34, 0xFF], None),
            wm_fresh_color([0x44, 0x54, 0x64, 0xFF], None),
            wm_fresh_color([0x74, 0x84, 0x94, 0xFF], None),
            wm_fresh_color([0xA4, 0xB4, 0xC4, 0xFF], None),
            wm_fresh_color([0xC4, 0xD4, 0xE4, 0xFF], None),
        ];
        let mut model = WmTestModel::new(colors);
        let mut a = WmFixtureClient::connect(&sess.socket_path, true).expect("mixed a");
        let mut b = WmFixtureClient::connect(&sess.socket_path, true).expect("mixed b");
        let mut c = WmFixtureClient::connect(&sess.socket_path, true).expect("mixed c");
        counts.accepted_connections += 3;
        model.map(0);
        wm_visible_commit(&sess, &mut a, model.colors[0], &mut counts, "mixed a map");
        let st = wait_wm_layout(&sess, &model, "mixed a layout");
        wm_capture_keys(&mut model, &st);
        model.map(1);
        wm_visible_commit(&sess, &mut b, model.colors[1], &mut counts, "mixed b map");
        let st = wait_wm_layout(&sess, &model, "mixed b layout");
        wm_capture_keys(&mut model, &st);
        wm_switch_workspace(&sess, 1, &mut counts);
        model.switch(1);
        wm.workspace_switches += 1;
        hits.mixed_workspace_switches += 1;
        let _ = wait_wm_layout(&sess, &model, "mixed ws2 empty");
        model.map(2);
        wm_visible_commit(&sess, &mut c, model.colors[2], &mut counts, "mixed c map");
        let st = wait_wm_layout(&sess, &model, "mixed c layout");
        wm_capture_keys(&mut model, &st);
        wm_switch_workspace(&sess, 0, &mut counts);
        model.switch(0);
        wm.workspace_switches += 1;
        hits.mixed_workspace_switches += 1;
        let _ = wait_wm_layout(&sess, &model, "mixed back ws1");
        // Layer panel (zone 0, Top) is retained across all transitions.
        let panel_color = [0x1A, 0x2B, 0x3C, 0xFF];
        let mut panel = LayerFixtureClient::connect(
            &sess.socket_path,
            FixtureLayer::Top,
            "pikes-mixed-panel",
            false,
        )
        .expect("mixed panel");
        panel.set_anchor(INT_ANCHOR_TOP_SIDES);
        panel.set_size(0, 24);
        panel.set_exclusive_zone(0);
        panel.set_keyboard_interactivity(0);
        let cfg = panel.handshake(T).expect("mixed panel handshake");
        assert_eq!((cfg.width, cfg.height), (320, 24));
        panel
            .commit_solid(panel_color, 320, 24, T)
            .expect("mixed panel commit");
        counts.accepted_connections += 1;
        counts.commits += 1;
        counts.callbacks += 1;
        counts.releases += 1;
        hits.layer_maps += 1;
        let panel_key = {
            let deadline = Instant::now() + T;
            loop {
                let st = sess.status();
                let layers = parse_layer_layout(&st).expect("mixed layer layout");
                if layers.len() == 1 && layers[0].mapped && layers[0].configured {
                    break layers[0].key();
                }
                assert!(Instant::now() < deadline, "mixed panel timeout: {st:?}");
                std::thread::sleep(Duration::from_millis(3));
            }
        };
        let mut broker = FakeBroker::connect(&sess);
        broker.hello("keyboard,pointer", "mixed-seat");
        fast_wait_status(&sess, "mixed broker attach", T, |s| {
            field(s, "input_source_connected") == "1"
                && field(s, "input_source_name") == "mixed-seat"
        });
        hits.input_source_accepted += 1;
        hits.input_source_attaches += 1;
        let mut mixed = Self {
            sess,
            model,
            a,
            b,
            c,
            panel,
            panel_color,
            broker,
            counts,
            wm,
            hits,
            pos: WmOutputPos::default(),
            current_epoch: 1,
            current_pid: field_u64(&baseline, "worker_pid") as u32,
            conn_ids: String::new(),
            panel_key,
            baseline,
        };
        let st = wait_wm_quiet(&mixed.sess, "mixed initial quiet");
        assert_eq!(field_u64(&st, "snapshots"), 4);
        mixed.conn_ids = field(&st, "active_connection_ids").to_string();
        assert_eq!(field_u64(&st, "active_connections"), 4);
        let expected = mixed.scene(Some(mixed.panel_color));
        mixed.verify(Some(1), &expected, "mixed initial output");
        mixed
            .a
            .overwrite_backing(wm_junk_color(mixed.model.colors[0]), WM_W, WM_H)
            .expect("mixed overwrite a");
        mixed
            .b
            .overwrite_backing(wm_junk_color(mixed.model.colors[1]), WM_W, WM_H)
            .expect("mixed overwrite b");
        mixed
            .c
            .overwrite_backing(wm_junk_color(mixed.model.colors[2]), WM_W, WM_H)
            .expect("mixed overwrite c");
        mixed.counts.overwrites += 3;
        mixed
    }

    fn scene(&self, panel: Option<[u8; 4]>) -> Vec<u8> {
        let ws = self.model.current;
        let mut layers = Vec::with_capacity(self.model.order[ws].len() + 1);
        for id in &self.model.order[ws] {
            let (x, y, tile_w, tile_h) = self.model.geometry(ws, *id);
            layers.push(SolidLayer {
                x,
                y,
                tile_w,
                tile_h,
                src_w: WM_W,
                src_h: WM_H,
                color: self.model.colors[*id],
            });
        }
        if let Some(color) = panel {
            layers.push(SolidLayer {
                x: 0,
                y: 0,
                tile_w: 320,
                tile_h: 24,
                src_w: 320,
                src_h: 24,
                color,
            });
        }
        expected_solid_scene(&layers)
    }

    fn verify(&mut self, epoch: Option<u64>, expected: &[u8], what: &str) -> OutputHeader {
        let header = wm_verify_output(
            &self.sess,
            epoch,
            expected,
            &mut self.pos,
            &mut self.counts,
            &mut self.wm,
            what,
        );
        self.hits.mixed_frame_checks += 1;
        header
    }

    fn layout(&self, what: &str) -> BTreeMap<String, String> {
        wait_wm_layout(&self.sess, &self.model, what)
    }

    fn commit_visible(&mut self, id: usize, color: [u8; 4], what: &str) {
        match id {
            0 => wm_visible_commit(&self.sess, &mut self.a, color, &mut self.counts, what),
            1 => wm_visible_commit(&self.sess, &mut self.b, color, &mut self.counts, what),
            2 => wm_visible_commit(&self.sess, &mut self.c, color, &mut self.counts, what),
            _ => panic!("mixed visible commit unexpected id {id}"),
        };
        self.model.colors[id] = color;
        let expected = self.scene(Some(self.panel_color));
        self.verify(Some(self.current_epoch), &expected, what);
        match id {
            0 => self.a.overwrite_backing(wm_junk_color(color), WM_W, WM_H),
            1 => self.b.overwrite_backing(wm_junk_color(color), WM_W, WM_H),
            _ => self.c.overwrite_backing(wm_junk_color(color), WM_W, WM_H),
        }
        .unwrap_or_else(|e| panic!("{what}: overwrite backing: {e}"));
        self.counts.overwrites += 1;
        let st = wait_wm_quiet(&self.sess, what);
        assert_wm_layout(&self.model, &st, what);
    }

    fn hidden(&mut self, id: usize, color: [u8; 4], what: &str) {
        let pos = self.pos;
        match id {
            0 => wm_hidden_commit(
                &self.sess,
                &mut self.a,
                &mut self.model,
                0,
                color,
                pos,
                &mut self.counts,
                &mut self.wm,
                true,
                what,
            ),
            1 => wm_hidden_commit(
                &self.sess,
                &mut self.b,
                &mut self.model,
                1,
                color,
                pos,
                &mut self.counts,
                &mut self.wm,
                true,
                what,
            ),
            _ => wm_hidden_commit(
                &self.sess,
                &mut self.c,
                &mut self.model,
                2,
                color,
                pos,
                &mut self.counts,
                &mut self.wm,
                true,
                what,
            ),
        }
        self.hits.mixed_hidden_events += 1;
    }

    fn switch(&mut self, ws: usize, verify_output: bool, what: &str) -> BTreeMap<String, String> {
        wm_switch_workspace(&self.sess, ws, &mut self.counts);
        self.model.switch(ws);
        self.wm.workspace_switches += 1;
        self.hits.mixed_workspace_switches += 1;
        let st = self.layout(what);
        if verify_output {
            let expected = self.scene(Some(self.panel_color));
            self.verify(Some(self.current_epoch), &expected, what);
        }
        st
    }

    fn kill_idle_restore(&mut self, what: &str) -> (Instant, BTreeMap<String, String>) {
        self.counts.spawns += 1;
        self.counts.restarts += 1;
        self.hits.mixed_worker_kills += 1;
        self.hits.presenter_failures += 1;
        let t0 = Instant::now();
        kill_pid(self.current_pid);
        let next_epoch = self.current_epoch + 1;
        let st = wait_running_epoch(&self.sess, next_epoch, what);
        let expected = self.scene(Some(self.panel_color));
        let header = self.verify(Some(next_epoch), &expected, what);
        let worker_pid = field_u64(&st, "worker_pid") as u32;
        assert_ne!(worker_pid, self.current_pid, "{what}: worker pid unchanged");
        assert_eq!(header.pid, worker_pid, "{what}: recovered pid");
        self.current_epoch = next_epoch;
        self.current_pid = worker_pid;
        let quiet = wait_wm_quiet(&self.sess, what);
        (t0, quiet)
    }

    #[allow(clippy::type_complexity)]
    fn pause_restore(
        &mut self,
        what: &str,
    ) -> (
        Instant,
        u64,
        u32,
        PathBuf,
        BTreeMap<String, String>,
        OutputHeader,
    ) {
        self.sess.arm_fault("restore_pause");
        self.counts.spawns += 1;
        self.counts.restarts += 1;
        self.hits.mixed_worker_kills += 1;
        self.hits.presenter_failures += 1;
        let t0 = Instant::now();
        kill_pid(self.current_pid);
        let next_epoch = self.current_epoch + 1;
        let marker = wait_marker_for_epoch(&self.sess, next_epoch, what);
        let paused = fast_wait_status(&self.sess, what, T, |s| {
            field_u64(s, "epoch") == next_epoch
                && field(s, "phase") == "recovering"
                && field(s, "restoring") == "1"
                && field_u64(s, "worker_pid") > 0
        });
        let paused_pid = field_u64(&paused, "worker_pid") as u32;
        assert_ne!(paused_pid, self.current_pid, "{what}: paused pid");
        let expected = self.scene(Some(self.panel_color));
        let paused_hdr = self.verify(Some(next_epoch), &expected, what);
        assert_eq!(paused_hdr.pid, paused_pid, "{what}: paused output pid");
        (t0, next_epoch, paused_pid, marker, paused, paused_hdr)
    }

    fn end_iteration(
        &mut self,
        ordinal: u64,
        verified_ms: u64,
        court: &mut CourtStats,
        trend: &mut TrendCollector,
        what: &str,
    ) {
        let quiet = wait_wm_quiet(&self.sess, what);
        assert_stable_fields(&quiet, &self.counts, 4, &self.conn_ids, 4, what);
        assert_wm_layout(&self.model, &quiet, what);
        assert_eq!(field(&quiet, "phase"), "running");
        assert_eq!(field(&quiet, "wm_tx_pending"), "0");
        assert_eq!(field(&quiet, "scene_pending"), "0");
        assert_eq!(field(&quiet, "pending_scene_callbacks"), "0");
        assert_eq!(
            field(&quiet, "scene_generation"),
            field(&quiet, "scene_acked_generation")
        );
        assert_eq!(field(&quiet, "input_source_connected"), "1");
        let focused_id = self.model.focus[self.model.current].expect("mixed focused id");
        let focused_key = self.model.keys[focused_id].clone();
        assert_eq!(field(&quiet, "wm_focus"), focused_key);
        assert_eq!(field(&quiet, "keyboard_focus"), focused_key);
        let before_a = self.a.key_count();
        let before_b = self.b.key_count();
        let before_c = self.c.key_count();
        self.broker.send(&format!("key {INT_KEY_X} pressed"));
        self.broker.send(&format!("key {INT_KEY_X} released"));
        self.hits.mixed_input_events += 2;
        self.hits.input_source_events += 2;
        match focused_id {
            0 => self
                .a
                .wait_key_count(before_a + 2, T)
                .expect("mixed a broker keys"),
            1 => self
                .b
                .wait_key_count(before_b + 2, T)
                .expect("mixed b broker keys"),
            2 => self
                .c
                .wait_key_count(before_c + 2, T)
                .expect("mixed c broker keys"),
            _ => panic!("mixed unexpected focused id {focused_id}"),
        }
        self.a.drain_now().expect("mixed a drain");
        self.b.drain_now().expect("mixed b drain");
        self.c.drain_now().expect("mixed c drain");
        if focused_id != 0 {
            assert_eq!(self.a.key_count(), before_a, "mixed unfocused a leaked key");
        }
        if focused_id != 1 {
            assert_eq!(self.b.key_count(), before_b, "mixed unfocused b leaked key");
        }
        if focused_id != 2 {
            assert_eq!(self.c.key_count(), before_c, "mixed unfocused c leaked key");
        }
        court.observe_status(&quiet, false);
        court.record_recovery(
            field_u64(&quiet, "last_detect_us"),
            field_u64(&quiet, "last_recover_us"),
            verified_ms,
        );
        trend.maybe_sample(ordinal, &self.sess);
    }
}

// Court 27: mixed adversarial combinations of the new paths: workspace/focus/
// swap, hidden animation, lock/unlock, layer/panel transitions, churn/remap,
// configure/ack invalid cases, saturation/backpressure deferral/coalescing,
// worker kill boundaries, output faults and input-source events.
fn run_integrated_mixed_adversarial(
    range: Range<u64>,
    deadline: &Deadline,
    court: &mut CourtStats,
) {
    if range.is_empty() || deadline.expired() {
        return;
    }
    let mut m = IntMixed::new();
    let len = range_len(&range);
    let mut trend = TrendCollector::new(len);
    for (ordinal, global_index) in range.enumerate() {
        if deadline.expired() {
            break;
        }
        let mut rng = SplitMix64(seed_for_integrated(
            IntegratedCourt::MixedAdversarial,
            global_index,
        ));
        let kind = rng.next() % 9;
        let what = format!("integrated mixed kind {kind} iter {global_index}");
        match kind {
            0 => {
                if m.model.current != 0 {
                    m.switch(0, true, &format!("{what} to ws1"));
                }
                let focus_id = m.model.focus[0].expect("mixed ws1 focus");
                let color = wm_seeded_color(rng.next(), Some(m.model.colors[focus_id]));
                m.commit_visible(focus_id, color, &format!("{what} live update"));
                let pre = wait_wm_quiet(&m.sess, &what);
                let gen0 = field_u64(&pre, "scene_generation");
                let swap_next = (rng.next() & 1) == 0;
                wm_swap(&m.sess, swap_next, &mut m.counts);
                m.model.swap_step(!swap_next);
                m.wm.swap_commands += 1;
                m.hits.mixed_focus_swaps += 1;
                let _ = m.layout(&format!("{what} swap layout"));
                let expected = m.scene(Some(m.panel_color));
                m.verify(
                    Some(m.current_epoch),
                    &expected,
                    &format!("{what} swap output"),
                );
                let st_swap = wait_wm_quiet(&m.sess, &what);
                assert_eq!(field_u64(&st_swap, "scene_generation"), gen0 + 1);
                assert_wm_layout(&m.model, &st_swap, &what);
                let old_focus = m.model.focus[0].expect("mixed old focus");
                let focus_next = (rng.next() & 1) == 0;
                wm_focus(&m.sess, focus_next, &mut m.counts);
                m.model.focus_step(!focus_next);
                m.wm.focus_commands += 1;
                m.hits.mixed_focus_swaps += 1;
                let st_focus = wait_wm_layout(&m.sess, &m.model, &format!("{what} focus"));
                let new_focus = m.model.focus[0].expect("mixed new focus");
                assert_ne!(new_focus, old_focus, "{what}: focus did not change");
                let (_, _, nw, nh) = m.model.geometry(0, new_focus);
                let (_, _, ow, oh) = m.model.geometry(0, old_focus);
                match new_focus {
                    0 => {
                        m.a.wait_toplevel_configure(nw as i32, nh as i32, true, T)
                            .expect("mixed a active configure")
                    }
                    1 => {
                        m.b.wait_toplevel_configure(nw as i32, nh as i32, true, T)
                            .expect("mixed b active configure")
                    }
                    _ => panic!("{what}: bad focus"),
                }
                match old_focus {
                    0 => {
                        m.a.wait_toplevel_configure(ow as i32, oh as i32, false, T)
                            .expect("mixed a inactive configure")
                    }
                    1 => {
                        m.b.wait_toplevel_configure(ow as i32, oh as i32, false, T)
                            .expect("mixed b inactive configure")
                    }
                    _ => panic!("{what}: bad old focus"),
                }
                m.hits.mixed_configure_valid += 2;
                assert_eq!(field_u64(&st_focus, "scene_generation"), gen0 + 1);
                let (t0, quiet) = m.kill_idle_restore(&format!("{what} recovery"));
                assert_eq!(field_u64(&quiet, "scene_generation"), gen0 + 1);
                m.end_iteration(
                    ordinal as u64,
                    t0.elapsed().as_millis() as u64,
                    court,
                    &mut trend,
                    &what,
                );
            }
            1 => {
                if m.model.current != 1 {
                    m.switch(1, true, &format!("{what} to ws2"));
                }
                let pre = wait_wm_quiet(&m.sess, &what);
                let gen0 = field_u64(&pre, "scene_generation");
                let c1 = wm_seeded_color(rng.next(), Some(m.model.colors[0]));
                m.hidden(0, c1, &format!("{what} hidden a"));
                let c2 = wm_seeded_color(rng.next(), Some(m.model.colors[1]));
                m.hidden(1, c2, &format!("{what} hidden b"));
                assert_eq!(field_u64(&m.sess.status(), "scene_generation"), gen0);
                let (t0, quiet) = m.kill_idle_restore(&format!("{what} recovery"));
                assert_eq!(field_u64(&quiet, "scene_generation"), gen0);
                m.switch(0, true, &format!("{what} back ws1"));
                m.end_iteration(
                    ordinal as u64,
                    t0.elapsed().as_millis() as u64,
                    court,
                    &mut trend,
                    &what,
                );
            }
            2 => {
                let lock_color = int_color(rng.next(), &[SECURE_BLANK]);
                let mut lock = LockFixtureClient::connect(&m.sess.lock_socket_path, true)
                    .expect("mixed lock client");
                m.counts.accepted_connections += 1;
                let _ = lock
                    .lock_and_commit(lock_color, 320, 240, T)
                    .expect("mixed lock commit");
                lock.wait_locked(T).expect("mixed lock locked");
                m.hits.lock_surface_commits += 1;
                int_wait_output_pixels(
                    &m.sess,
                    m.current_epoch,
                    &int_full_scene(lock_color),
                    "mixed lock frame",
                );
                m.verify(
                    Some(m.current_epoch),
                    &int_full_scene(lock_color),
                    "mixed lock frame verify",
                );
                let allowed = vec![int_full_scene(lock_color), int_full_scene(SECURE_BLANK)];
                int_check_output_allowed(
                    &m.sess,
                    &allowed,
                    &mut m.hits.mixed_forbidden_frames,
                    "mixed locked",
                );
                let before_a = m.a.key_count();
                let before_b = m.b.key_count();
                let before_c = m.c.key_count();
                m.broker.send(&format!("key {INT_KEY_X} pressed"));
                m.broker.send(&format!("key {INT_KEY_X} released"));
                m.hits.input_source_events += 2;
                m.hits.mixed_input_events += 2;
                lock.wait_key_count(2, T).expect("mixed lock broker keys");
                m.a.drain_now().expect("mixed a drain");
                m.b.drain_now().expect("mixed b drain");
                m.c.drain_now().expect("mixed c drain");
                assert_eq!(m.a.key_count(), before_a, "mixed locked a leak");
                assert_eq!(m.b.key_count(), before_b, "mixed locked b leak");
                assert_eq!(m.c.key_count(), before_c, "mixed locked c leak");
                m.hits.lock_input_isolated_checks += 1;
                let hidden_id = m.model.focus[m.model.current].expect("mixed lock hidden focus");
                let new_color = wm_seeded_color(rng.next(), Some(m.model.colors[hidden_id]));
                match hidden_id {
                    0 => {
                        m.a.commit_solid(new_color, WM_W, WM_H, T)
                            .expect("mixed lock hidden a")
                    }
                    1 => {
                        m.b.commit_solid(new_color, WM_W, WM_H, T)
                            .expect("mixed lock hidden b")
                    }
                    _ => {
                        m.c.commit_solid(new_color, WM_W, WM_H, T)
                            .expect("mixed lock hidden c")
                    }
                };
                m.counts.commits += 1;
                m.counts.callbacks += 1;
                m.counts.releases += 1;
                m.counts.hidden_commits += 1;
                m.hits.mixed_hidden_events += 1;
                m.model.colors[hidden_id] = new_color;
                fast_wait_status(&m.sess, "mixed lock hidden commit counted", T, |s| {
                    field_u64(s, "hidden_commits") == m.counts.hidden_commits
                });
                int_check_output_allowed(
                    &m.sess,
                    &allowed,
                    &mut m.hits.mixed_forbidden_frames,
                    "mixed locked hidden commit",
                );
                int_wait_output_pixels(
                    &m.sess,
                    m.current_epoch,
                    &int_full_scene(lock_color),
                    "mixed locked after hidden commit",
                );
                m.counts.spawns += 1;
                m.counts.restarts += 1;
                m.hits.mixed_worker_kills += 1;
                m.hits.presenter_failures += 1;
                let t_kill = Instant::now();
                let restore_pause = (rng.next() & 1) == 0;
                let next_epoch = m.current_epoch + 1;
                if restore_pause {
                    m.sess.arm_fault("restore_pause");
                    kill_pid(m.current_pid);
                    let marker =
                        wait_marker_for_epoch(&m.sess, next_epoch, "mixed lock restore marker");
                    int_wait_output_pixels(
                        &m.sess,
                        m.current_epoch,
                        &int_full_scene(lock_color),
                        "mixed lock paused output",
                    );
                    release_marker(&marker);
                } else {
                    kill_pid(m.current_pid);
                }
                let st = wait_running_epoch(&m.sess, next_epoch, "mixed lock recovery");
                let pid = field_u64(&st, "worker_pid") as u32;
                assert_ne!(pid, m.current_pid, "mixed lock replacement pid");
                assert_eq!(field(&st, "lock_phase"), "locked");
                m.current_epoch = next_epoch;
                m.current_pid = pid;
                int_wait_output_pixels(
                    &m.sess,
                    m.current_epoch,
                    &int_full_scene(lock_color),
                    "mixed lock restored",
                );
                m.verify(
                    Some(m.current_epoch),
                    &int_full_scene(lock_color),
                    "mixed lock restored verify",
                );
                let verified_ms = t_kill.elapsed().as_millis() as u64;
                lock.unlock_and_destroy().expect("mixed lock unlock");
                int_wait_phase(&m.sess, "unlocked", "mixed unlocked");
                m.hits.lock_unlocks += 1;
                let expected = m.scene(Some(m.panel_color));
                m.verify(
                    Some(m.current_epoch),
                    &expected,
                    &format!("{what} unlock restore"),
                );
                drop(lock);
                fast_wait_status(&m.sess, "mixed lock cleanup", T, |s| {
                    field_u64(s, "active_connections") == 4
                        && field(s, "active_connection_ids") == m.conn_ids.as_str()
                        && field_u64(s, "accepted_connections") == m.counts.accepted_connections
                });
                m.hits.mixed_lock_cycles += 1;
                m.end_iteration(ordinal as u64, verified_ms, court, &mut trend, &what);
            }
            3 => {
                let new_color = wm_seeded_color(rng.next(), Some(m.panel_color));
                m.panel
                    .commit_solid(new_color, 320, 24, T)
                    .expect("mixed panel update");
                m.counts.commits += 1;
                m.counts.callbacks += 1;
                m.counts.releases += 1;
                m.panel_color = new_color;
                m.hits.layer_maps += 1;
                let expected = m.scene(Some(m.panel_color));
                m.verify(
                    Some(m.current_epoch),
                    &expected,
                    &format!("{what} panel update"),
                );
                m.panel.unmap().expect("mixed panel unmap");
                wait_layer_mapped(&m.sess, &m.panel_key, false, "mixed panel unmap");
                let without = m.scene(None);
                m.verify(
                    Some(m.current_epoch),
                    &without,
                    &format!("{what} panel unmapped"),
                );
                m.panel.set_anchor(INT_ANCHOR_TOP_SIDES);
                m.panel.set_size(0, 24);
                m.panel.set_exclusive_zone(0);
                m.panel.set_keyboard_interactivity(0);
                let cfg = m.panel.handshake(T).expect("mixed panel remap handshake");
                assert_eq!((cfg.width, cfg.height), (320, 24));
                let remap_color = wm_seeded_color(rng.next(), Some(new_color));
                m.panel
                    .commit_solid(remap_color, 320, 24, T)
                    .expect("mixed panel remap commit");
                m.counts.commits += 1;
                m.counts.callbacks += 1;
                m.counts.releases += 1;
                m.panel_color = remap_color;
                m.hits.layer_maps += 1;
                m.hits.layer_unmap_remaps += 1;
                m.hits.mixed_layer_transitions += 1;
                wait_layer_mapped(&m.sess, &m.panel_key, true, "mixed panel remap");
                let expected = m.scene(Some(m.panel_color));
                m.verify(
                    Some(m.current_epoch),
                    &expected,
                    &format!("{what} panel remapped"),
                );
                let (t0, _) = m.kill_idle_restore(&format!("{what} recovery"));
                m.end_iteration(
                    ordinal as u64,
                    t0.elapsed().as_millis() as u64,
                    court,
                    &mut trend,
                    &what,
                );
            }
            4 => {
                let tmp_color = wm_seeded_color(rng.next(), Some(m.model.colors[3]));
                let mut temp = WmFixtureClient::connect(&m.sess.socket_path, true)
                    .expect("mixed temp connect");
                m.counts.accepted_connections += 1;
                m.model.map(3);
                m.model.colors[3] = tmp_color;
                wm_visible_commit(
                    &m.sess,
                    &mut temp,
                    tmp_color,
                    &mut m.counts,
                    "mixed temp map",
                );
                let st = wait_wm_layout(&m.sess, &m.model, "mixed temp layout");
                wm_capture_keys(&mut m.model, &st);
                temp.overwrite_backing(wm_junk_color(tmp_color), WM_W, WM_H)
                    .expect("mixed temp overwrite");
                m.counts.overwrites += 1;
                let expected = m.scene(Some(m.panel_color));
                m.verify(Some(m.current_epoch), &expected, "mixed temp output");
                let (t0, next_epoch, _paused_pid, marker, _paused, paused_hdr) =
                    m.pause_restore(&format!("{what} paused"));
                temp.destroy_surface().expect("mixed temp destroy");
                m.model.remove(3);
                let st = m.layout(&format!("{what} destroy layout"));
                assert_eq!(field(&st, "restoring"), "1");
                assert_eq!(field(&st, "scene_pending"), "1");
                assert_eq!(field_u64(&st, "active_connections"), 5);
                assert_eq!(
                    m.sess.read_output().expect("mixed paused output").0.seq,
                    paused_hdr.seq
                );
                release_marker(&marker);
                let expected = m.scene(Some(m.panel_color));
                let final_hdr = m.verify(
                    Some(next_epoch),
                    &expected,
                    &format!("{what} destroy final"),
                );
                assert_eq!(final_hdr.seq, paused_hdr.seq + 1);
                let st_run = wait_running_epoch(&m.sess, next_epoch, &format!("{what} run"));
                let pid = field_u64(&st_run, "worker_pid") as u32;
                assert_ne!(pid, m.current_pid, "mixed churn pid");
                m.current_epoch = next_epoch;
                m.current_pid = pid;
                drop(temp);
                fast_wait_status(&m.sess, "mixed churn cleanup", T, |s| {
                    field_u64(s, "active_connections") == 4
                        && field(s, "active_connection_ids") == m.conn_ids.as_str()
                });
                m.hits.mixed_client_churn += 1;
                // Fresh connection remaps a new window id3, then is disconnected.
                let tmp2 = wm_seeded_color(rng.next(), Some(m.model.colors[3]));
                let mut temp2 = WmFixtureClient::connect(&m.sess.socket_path, true)
                    .expect("mixed temp2 connect");
                m.counts.accepted_connections += 1;
                m.model.map(3);
                m.model.colors[3] = tmp2;
                wm_visible_commit(&m.sess, &mut temp2, tmp2, &mut m.counts, "mixed temp2 map");
                let st = wait_wm_layout(&m.sess, &m.model, "mixed temp2 layout");
                wm_capture_keys(&mut m.model, &st);
                temp2
                    .overwrite_backing(wm_junk_color(tmp2), WM_W, WM_H)
                    .expect("mixed temp2 overwrite");
                m.counts.overwrites += 1;
                let expected = m.scene(Some(m.panel_color));
                m.verify(Some(m.current_epoch), &expected, "mixed temp2 output");
                drop(temp2);
                m.model.remove(3);
                fast_wait_status(&m.sess, "mixed temp2 cleanup", T, |s| {
                    field_u64(s, "active_connections") == 4
                        && field(s, "active_connection_ids") == m.conn_ids.as_str()
                        && field_u64(s, "accepted_connections") == m.counts.accepted_connections
                });
                let _ = m.layout(&format!("{what} temp2 removed layout"));
                let expected = m.scene(Some(m.panel_color));
                m.verify(
                    Some(m.current_epoch),
                    &expected,
                    &format!("{what} temp2 removed"),
                );
                m.hits.mixed_client_churn += 1;
                m.hits.mixed_remaps += 1;
                m.end_iteration(
                    ordinal as u64,
                    t0.elapsed().as_millis() as u64,
                    court,
                    &mut trend,
                    &what,
                );
            }
            5 => {
                let pre = wait_wm_quiet(&m.sess, &what);
                let gen0 = field_u64(&pre, "scene_generation");
                let mut raw = RawXdgClient::connect(&m.sess.socket_path)
                    .unwrap_or_else(|e| panic!("{what}: raw connect: {e}"));
                m.counts.accepted_connections += 1;
                if rng.next() & 1 == 0 {
                    raw.commit_solid(WM_RAW_COLOR)
                        .unwrap_or_else(|e| panic!("{what}: raw commit: {e}"));
                    let error = raw
                        .wait_protocol_error(T)
                        .unwrap_or_else(|| panic!("{what}: missing unconfigured_buffer error"));
                    assert_eq!(error, (3, "xdg_surface".to_string()));
                } else {
                    let serial = raw.initial_serial();
                    match rng.next() % 3 {
                        0 => raw.ack_serial(0).expect("raw ack 0"),
                        1 => raw
                            .ack_serial(serial.wrapping_add(1000))
                            .expect("raw never-sent ack"),
                        _ => {
                            raw.ack_serial(serial).expect("raw valid ack");
                            raw.ack_serial(serial).expect("raw duplicate ack");
                        }
                    }
                    let error = raw
                        .wait_protocol_error(T)
                        .unwrap_or_else(|| panic!("{what}: missing invalid_serial error"));
                    assert_eq!(error, (4, "xdg_surface".to_string()));
                }
                m.hits.mixed_configure_invalid += 1;
                m.wm.configure_invalid_cases += 1;
                drop(raw);
                fast_wait_status(&m.sess, "mixed raw cleanup", T, |s| {
                    field_u64(s, "active_connections") == 4
                        && field(s, "active_connection_ids") == m.conn_ids.as_str()
                        && field_u64(s, "accepted_connections") == m.counts.accepted_connections
                });
                let after = wait_wm_quiet(&m.sess, &what);
                assert_eq!(field_u64(&after, "commits"), field_u64(&pre, "commits"));
                assert_eq!(field_u64(&after, "snapshots"), field_u64(&pre, "snapshots"));
                assert_eq!(field_u64(&after, "scene_generation"), gen0);
                let expected = m.scene(Some(m.panel_color));
                m.verify(
                    Some(m.current_epoch),
                    &expected,
                    &format!("{what} raw output"),
                );
                let (t0, quiet) = m.kill_idle_restore(&format!("{what} recovery"));
                assert_eq!(field_u64(&quiet, "scene_generation"), gen0);
                m.end_iteration(
                    ordinal as u64,
                    t0.elapsed().as_millis() as u64,
                    court,
                    &mut trend,
                    &what,
                );
            }
            6 => {
                if m.model.current != 0 {
                    m.switch(0, true, &format!("{what} to ws1"));
                }
                let init_color = wm_seeded_color(rng.next(), Some(m.model.colors[4]));
                let mut client = SolidPipelinedClient::connect(&m.sess.socket_path, WM_W, WM_H, 8)
                    .expect("mixed sat client");
                m.counts.accepted_connections += 1;
                m.model.map(4);
                m.model.colors[4] = init_color;
                client
                    .submit_solid(init_color)
                    .expect("mixed sat initial submit");
                wait_until(
                    || {
                        let _ = client.pump(Duration::from_millis(2));
                        client.processed_callbacks() >= 1
                    },
                    T,
                    "mixed sat initial callback",
                )
                .expect("mixed sat initial presented");
                m.counts.commits += 1;
                m.counts.callbacks += 1;
                m.counts.releases += 1;
                let st = wait_wm_layout(&m.sess, &m.model, "mixed sat layout");
                wm_capture_keys(&mut m.model, &st);
                let expected = m.scene(Some(m.panel_color));
                m.verify(Some(m.current_epoch), &expected, "mixed sat initial output");
                let quiet = wait_wm_quiet(&m.sess, "mixed sat initial quiet");
                let gen0 = field_u64(&quiet, "scene_generation");
                m.sess.arm_fault("recv_pause");
                m.counts.spawns += 1;
                m.counts.restarts += 1;
                m.hits.mixed_worker_kills += 1;
                m.hits.presenter_failures += 1;
                let t0 = Instant::now();
                kill_pid(m.current_pid);
                let paused_epoch = m.current_epoch + 1;
                let st_paused = wait_running_epoch(&m.sess, paused_epoch, "mixed sat paused");
                let paused_pid = field_u64(&st_paused, "worker_pid") as u32;
                assert_ne!(paused_pid, m.current_pid, "mixed sat paused pid");
                m.current_epoch = paused_epoch;
                m.current_pid = paused_pid;
                let restored_expected = m.scene(Some(m.panel_color));
                m.verify(Some(paused_epoch), &restored_expected, "mixed sat restored");
                let verified_ms = t0.elapsed().as_millis() as u64;
                let _ = wait_wm_quiet(&m.sess, "mixed sat restored quiet");
                let visible_before = m.scene(Some(m.panel_color));
                let mut prev = m.model.colors[4];
                let mut try_colors = Vec::with_capacity(INT_SAT_ATTEMPTS);
                for i in 0..INT_SAT_ATTEMPTS {
                    let color = wm_seeded_color(rng.next().wrapping_add(i as u64), Some(prev));
                    try_colors.push(color);
                    prev = color;
                }
                let submitted_before = client.submitted_frames();
                let released_before = client.release_total();
                let callbacks_before = client.processed_callbacks();
                let mut idx = 0usize;
                let mut marker_seen = false;
                let submit_deadline = Instant::now() + T;
                while idx < INT_SAT_ATTEMPTS {
                    client
                        .dispatch_pending_and_absorb()
                        .expect("mixed sat dispatch");
                    while client.has_free_buffer() && idx < INT_SAT_ATTEMPTS {
                        client
                            .submit_solid(try_colors[idx])
                            .expect("mixed sat submit");
                        idx += 1;
                        if !marker_seen {
                            let _ = wait_marker_for_epoch(
                                &m.sess,
                                paused_epoch,
                                "mixed sat recv marker",
                            );
                            marker_seen = true;
                        }
                    }
                    if idx < INT_SAT_ATTEMPTS {
                        assert!(Instant::now() < submit_deadline, "mixed sat submit timeout");
                        client
                            .pump(Duration::from_millis(1))
                            .expect("mixed sat pump");
                    }
                }
                let saturated = loop {
                    client
                        .dispatch_pending_and_absorb()
                        .expect("mixed sat drain");
                    let st = m.sess.status();
                    let released = client.release_total().saturating_sub(released_before);
                    let rejected = field_u64(&st, "rejected_commits");
                    if rejected == m.counts.rejected + (INT_SAT_ATTEMPTS - 64) as u64
                        && field_u64(&st, "in_flight") == 64
                        && field_u64(&st, "pending_callbacks") == 64
                        && released == INT_SAT_ATTEMPTS as u64
                        && client.processed_callbacks() - callbacks_before == INT_SAT_ATTEMPTS - 64
                        && client.pending_callbacks() == 64
                    {
                        break st;
                    }
                    assert!(
                        Instant::now() < submit_deadline,
                        "mixed sat state timeout: {st:?}"
                    );
                    client
                        .pump(Duration::from_millis(1))
                        .expect("mixed sat drain pump");
                };
                assert_eq!(
                    client.submitted_frames() - submitted_before,
                    INT_SAT_ATTEMPTS as u64
                );
                assert_eq!(field_u64(&saturated, "scene_generation"), gen0 + 64);
                let sat_out = m.sess.read_output().expect("mixed sat output");
                assert_eq!(sat_out.0.seq, m.pos.seq);
                assert_eq!(sat_out.0.epoch, m.pos.epoch);
                assert!(sat_out.1 == visible_before);
                let swap_next = (rng.next() & 1) == 0;
                wm_swap(&m.sess, swap_next, &mut m.counts);
                m.model.swap_step(!swap_next);
                m.wm.swap_commands += 1;
                m.hits.mixed_focus_swaps += 1;
                let st1 = m.sess.status();
                assert_eq!(field(&st1, "wm_tx_pending"), "1");
                assert_eq!(field_u64(&st1, "scene_generation"), gen0 + 64);
                m.hits.mixed_saturation_deferrals += 1;
                wm_focus(&m.sess, true, &mut m.counts);
                m.model.focus_step(false);
                m.wm.focus_commands += 1;
                m.hits.mixed_focus_swaps += 1;
                let st2 = m.sess.status();
                assert_eq!(field(&st2, "wm_tx_pending"), "1");
                assert_eq!(field_u64(&st2, "scene_generation"), gen0 + 64);
                assert_eq!(
                    field_u64(&st2, "wm_tx_coalesced"),
                    field_u64(&st1, "wm_tx_coalesced") + 1
                );
                m.hits.mixed_saturation_coalesced += 1;
                let marker =
                    wait_marker_for_epoch(&m.sess, paused_epoch, "mixed sat release marker");
                release_marker(&marker);
                m.model.colors[4] = try_colors[63];
                let intended = m.scene(Some(m.panel_color));
                fast_wait_status(&m.sess, "mixed sat converged", T, |s| {
                    field(s, "phase") == "running"
                        && field(s, "restoring") == "0"
                        && field_u64(s, "in_flight") == 0
                        && field_u64(s, "pending_callbacks") == 0
                        && field(s, "wm_tx_pending") == "0"
                        && field(s, "scene_generation") == field(s, "scene_acked_generation")
                        && field_u64(s, "retired_workers") == 0
                });
                let final_hdr =
                    m.verify(Some(paused_epoch), &intended, "mixed sat converged output");
                assert_eq!(final_hdr.pid, paused_pid);
                wait_solid_complete(&mut client, "mixed sat drain");
                assert_eq!(
                    client.processed_callbacks(),
                    client.submitted_frames() as usize
                );
                assert_eq!(client.release_total(), client.submitted_frames());
                m.counts.commits += 64;
                m.counts.rejected += (INT_SAT_ATTEMPTS - 64) as u64;
                m.counts.callbacks += INT_SAT_ATTEMPTS as u64;
                m.counts.releases += INT_SAT_ATTEMPTS as u64;
                drop(client);
                m.model.remove(4);
                fast_wait_status(&m.sess, "mixed sat cleanup", T, |s| {
                    field_u64(s, "active_connections") == 4
                        && field(s, "active_connection_ids") == m.conn_ids.as_str()
                        && field_u64(s, "accepted_connections") == m.counts.accepted_connections
                });
                let _ = m.layout("mixed sat temp removed layout");
                let expected = m.scene(Some(m.panel_color));
                m.verify(
                    Some(paused_epoch),
                    &expected,
                    "mixed sat temp removed output",
                );
                m.hits.mixed_saturation_checks += 1;
                m.end_iteration(ordinal as u64, verified_ms, court, &mut trend, &what);
            }
            7 => {
                let stages = ["create", "invalidate", "publish"];
                let stage = stages[(rng.next() % 3) as usize];
                let armed = m.sess.ctl(&format!("arm-output-fault {stage}"));
                assert!(
                    armed.starts_with("ok"),
                    "mixed arm-output-fault failed: {armed}"
                );
                let refused_epoch = m.current_epoch + 1;
                let retry_epoch = refused_epoch + 1;
                m.counts.spawns += 1;
                m.counts.restarts += 2;
                m.counts.spawn_refusals += 1;
                m.counts.output_failures += 1;
                m.hits.mixed_worker_kills += 1;
                m.hits.mixed_output_faults += 1;
                m.hits.presenter_failures += 1;
                let needle = format!("refusing to spawn worker epoch {refused_epoch}");
                let t0 = Instant::now();
                kill_pid(m.current_pid);
                let refused = fast_wait_status(&m.sess, "mixed output refusal", T, |s| {
                    field(s, "phase") == "recovering"
                        && field_u64(s, "epoch") == retry_epoch
                        && field_u64(s, "spawn_refusals") == m.counts.spawn_refusals
                        && field_u64(s, "output_failures") == m.counts.output_failures
                        && field_u64(s, "worker_pid") == 0
                        && field(s, "last_worker_error").contains(&needle)
                        && field(s, "last_worker_error")
                            .contains("no output established for that epoch")
                });
                assert_eq!(field_u64(&refused, "output_epoch"), retry_epoch);
                assert_eq!(field_u64(&refused, "workers_spawned"), m.counts.spawns);
                let st = wait_running_epoch(&m.sess, retry_epoch, "mixed output recovery");
                let expected = m.scene(Some(m.panel_color));
                let header = m.verify(Some(retry_epoch), &expected, "mixed output recovery");
                let pid = field_u64(&st, "worker_pid") as u32;
                assert_ne!(pid, m.current_pid, "mixed output pid");
                assert_eq!(header.pid, pid);
                assert_eq!(field_u64(&st, "output_epoch"), retry_epoch);
                m.current_epoch = retry_epoch;
                m.current_pid = pid;
                m.end_iteration(
                    ordinal as u64,
                    t0.elapsed().as_millis() as u64,
                    court,
                    &mut trend,
                    &what,
                );
            }
            8 => {
                let sub = rng.next() % 4;
                let trigger = Instant::now();
                match sub {
                    0 => {
                        m.sess.arm_fault("before_ready_pause");
                        m.counts.spawns += 1;
                        m.counts.restarts += 1;
                        m.hits.mixed_worker_kills += 1;
                        m.hits.mixed_boundary_kills += 1;
                        m.hits.presenter_failures += 1;
                        kill_pid(m.current_pid);
                        let next = m.current_epoch + 1;
                        let _marker = wait_marker_for_epoch(&m.sess, next, "mixed submit marker");
                        let paused = fast_wait_status(&m.sess, "mixed submit paused", T, |s| {
                            field_u64(s, "epoch") == next && field_u64(s, "worker_pid") > 0
                        });
                        let paused_pid = field_u64(&paused, "worker_pid") as u32;
                        assert_ne!(paused_pid, m.current_pid, "mixed submit paused pid");
                        m.counts.spawns += 1;
                        m.counts.restarts += 1;
                        m.hits.presenter_failures += 1;
                        kill_pid(paused_pid);
                        let final_epoch = next + 1;
                        let st = wait_running_epoch(&m.sess, final_epoch, "mixed submit recovery");
                        let pid = field_u64(&st, "worker_pid") as u32;
                        assert_ne!(pid, paused_pid, "mixed submit final pid");
                        assert_ne!(pid, m.current_pid, "mixed submit old pid");
                        m.current_epoch = final_epoch;
                        m.current_pid = pid;
                        let expected = m.scene(Some(m.panel_color));
                        m.verify(
                            Some(final_epoch),
                            &expected,
                            "mixed submit recovered output",
                        );
                        m.end_iteration(
                            ordinal as u64,
                            trigger.elapsed().as_millis() as u64,
                            court,
                            &mut trend,
                            &what,
                        );
                    }
                    1 => {
                        let target = 1 - m.model.current;
                        let (t0, next, paused_pid, _marker, paused, paused_hdr) =
                            m.pause_restore(&format!("{what} handoff paused"));
                        let gen_paused = field_u64(&paused, "scene_generation");
                        let st = m.switch(target, false, &format!("{what} switch restoring"));
                        assert_eq!(field(&st, "restoring"), "1");
                        assert_eq!(field(&st, "scene_pending"), "1");
                        assert_eq!(field_u64(&st, "scene_generation"), gen_paused + 1);
                        assert_eq!(
                            m.sess.read_output().expect("mixed handoff output").0.seq,
                            paused_hdr.seq
                        );
                        m.counts.spawns += 1;
                        m.counts.restarts += 1;
                        m.hits.mixed_boundary_kills += 1;
                        m.hits.presenter_failures += 1;
                        m.wm.pending_window_kills += 1;
                        kill_pid(paused_pid);
                        let final_epoch = next + 1;
                        let st_run =
                            wait_running_epoch(&m.sess, final_epoch, "mixed handoff recovery");
                        let final_pid = field_u64(&st_run, "worker_pid") as u32;
                        assert_ne!(final_pid, paused_pid, "mixed handoff pid");
                        let expected = m.scene(Some(m.panel_color));
                        let final_hdr =
                            m.verify(Some(final_epoch), &expected, "mixed handoff final");
                        assert_eq!(final_hdr.pid, final_pid);
                        m.current_epoch = final_epoch;
                        m.current_pid = final_pid;
                        m.end_iteration(
                            ordinal as u64,
                            t0.elapsed().as_millis() as u64,
                            court,
                            &mut trend,
                            &what,
                        );
                    }
                    2 => {
                        let focus_id =
                            m.model.focus[m.model.current].expect("mixed after_flip focus");
                        m.sess.arm_fault("after_completion_pause");
                        m.counts.spawns += 1;
                        m.counts.restarts += 1;
                        m.hits.mixed_worker_kills += 1;
                        m.hits.mixed_boundary_kills += 1;
                        m.hits.presenter_failures += 1;
                        kill_pid(m.current_pid);
                        let mid = m.current_epoch + 1;
                        let st = wait_running_epoch(&m.sess, mid, "mixed after_flip arm");
                        let mid_pid = field_u64(&st, "worker_pid") as u32;
                        assert_ne!(mid_pid, m.current_pid, "mixed after_flip arm pid");
                        m.current_epoch = mid;
                        m.current_pid = mid_pid;
                        let old_expected = m.scene(Some(m.panel_color));
                        m.verify(Some(mid), &old_expected, "mixed after_flip arm restore");
                        let new_color = wm_seeded_color(rng.next(), Some(m.model.colors[focus_id]));
                        let (seq, released_before) = match focus_id {
                            0 => {
                                m.a.begin_solid(new_color, WM_W, WM_H)
                                    .expect("after_flip begin a")
                            }
                            1 => {
                                m.b.begin_solid(new_color, WM_W, WM_H)
                                    .expect("after_flip begin b")
                            }
                            _ => {
                                m.c.begin_solid(new_color, WM_W, WM_H)
                                    .expect("after_flip begin c")
                            }
                        };
                        match focus_id {
                            0 => {
                                m.a.wait_released(released_before + 1, T)
                                    .expect("after_flip release a")
                            }
                            1 => {
                                m.b.wait_released(released_before + 1, T)
                                    .expect("after_flip release b")
                            }
                            _ => {
                                m.c.wait_released(released_before + 1, T)
                                    .expect("after_flip release c")
                            }
                        }
                        let _marker = wait_marker_path(&m.sess, "mixed after_flip marker");
                        m.model.colors[focus_id] = new_color;
                        let new_expected = m.scene(Some(m.panel_color));
                        m.verify(
                            Some(m.current_epoch),
                            &new_expected,
                            "mixed after_flip paused new frame",
                        );
                        m.counts.spawns += 1;
                        m.counts.restarts += 1;
                        m.hits.presenter_failures += 1;
                        kill_pid(m.current_pid);
                        let final_epoch = m.current_epoch + 1;
                        let st2 =
                            wait_running_epoch(&m.sess, final_epoch, "mixed after_flip recovery");
                        let pid = field_u64(&st2, "worker_pid") as u32;
                        assert_ne!(pid, m.current_pid, "mixed after_flip final pid");
                        m.current_epoch = final_epoch;
                        m.current_pid = pid;
                        let final_expected = m.scene(Some(m.panel_color));
                        m.verify(
                            Some(final_epoch),
                            &final_expected,
                            "mixed after_flip recovered",
                        );
                        match focus_id {
                            0 => {
                                m.a.wait_callback(seq, T).expect("after_flip cb a");
                                assert_eq!(m.a.callback_count(seq), 1);
                            }
                            1 => {
                                m.b.wait_callback(seq, T).expect("after_flip cb b");
                                assert_eq!(m.b.callback_count(seq), 1);
                            }
                            _ => {
                                m.c.wait_callback(seq, T).expect("after_flip cb c");
                                assert_eq!(m.c.callback_count(seq), 1);
                            }
                        }
                        m.counts.commits += 1;
                        m.counts.callbacks += 1;
                        m.counts.releases += 1;
                        m.end_iteration(
                            ordinal as u64,
                            trigger.elapsed().as_millis() as u64,
                            court,
                            &mut trend,
                            &what,
                        );
                    }
                    _ => {
                        let focus_id =
                            m.model.focus[m.model.current].expect("mixed retiring focus");
                        m.sess.arm_fault("before_completion_stale_exit");
                        m.counts.spawns += 1;
                        m.counts.restarts += 1;
                        m.hits.mixed_worker_kills += 1;
                        m.hits.mixed_boundary_kills += 1;
                        m.hits.presenter_failures += 1;
                        kill_pid(m.current_pid);
                        let mid = m.current_epoch + 1;
                        let st = wait_running_epoch(&m.sess, mid, "mixed retiring arm");
                        let mid_pid = field_u64(&st, "worker_pid") as u32;
                        assert_ne!(mid_pid, m.current_pid, "mixed retiring arm pid");
                        m.current_epoch = mid;
                        m.current_pid = mid_pid;
                        let old_expected = m.scene(Some(m.panel_color));
                        m.verify(Some(mid), &old_expected, "mixed retiring arm restore");
                        let new_color = wm_seeded_color(rng.next(), Some(m.model.colors[focus_id]));
                        let (seq, released_before) = match focus_id {
                            0 => {
                                m.a.begin_solid(new_color, WM_W, WM_H)
                                    .expect("retiring begin a")
                            }
                            1 => {
                                m.b.begin_solid(new_color, WM_W, WM_H)
                                    .expect("retiring begin b")
                            }
                            _ => {
                                m.c.begin_solid(new_color, WM_W, WM_H)
                                    .expect("retiring begin c")
                            }
                        };
                        match focus_id {
                            0 => {
                                m.a.wait_released(released_before + 1, T)
                                    .expect("retiring release a")
                            }
                            1 => {
                                m.b.wait_released(released_before + 1, T)
                                    .expect("retiring release b")
                            }
                            _ => {
                                m.c.wait_released(released_before + 1, T)
                                    .expect("retiring release c")
                            }
                        }
                        let marker = wait_marker_path(&m.sess, "mixed retiring marker");
                        release_marker(&marker);
                        m.model.colors[focus_id] = new_color;
                        match focus_id {
                            0 => {
                                m.a.wait_callback(seq, T).expect("retiring cb a");
                                assert_eq!(m.a.callback_count(seq), 1);
                            }
                            1 => {
                                m.b.wait_callback(seq, T).expect("retiring cb b");
                                assert_eq!(m.b.callback_count(seq), 1);
                            }
                            _ => {
                                m.c.wait_callback(seq, T).expect("retiring cb c");
                                assert_eq!(m.c.callback_count(seq), 1);
                            }
                        }
                        m.counts.spawns += 1;
                        m.counts.restarts += 1;
                        m.hits.mixed_worker_kills += 1;
                        m.hits.presenter_failures += 1;
                        let final_epoch = mid + 1;
                        let st2 =
                            wait_running_epoch(&m.sess, final_epoch, "mixed retiring recovery");
                        let final_pid = field_u64(&st2, "worker_pid") as u32;
                        assert_ne!(final_pid, mid_pid, "mixed retiring final pid");
                        m.current_epoch = final_epoch;
                        m.current_pid = final_pid;
                        let new_expected = m.scene(Some(m.panel_color));
                        let final_hdr =
                            m.verify(Some(final_epoch), &new_expected, "mixed retiring final");
                        assert_eq!(final_hdr.pid, final_pid);
                        m.counts.commits += 1;
                        m.counts.callbacks += 1;
                        m.counts.releases += 1;
                        m.end_iteration(
                            ordinal as u64,
                            trigger.elapsed().as_millis() as u64,
                            court,
                            &mut trend,
                            &what,
                        );
                    }
                }
            }
            _ => unreachable!(),
        }
    }
    let final_status = wait_wm_quiet(&m.sess, "integrated mixed final quiet");
    assert_eq!(field_u64(&final_status, "active_connections"), 4);
    let IntMixed {
        mut sess,
        baseline,
        counts,
        wm,
        hits,
        ..
    } = m;
    int_finish_session(
        court,
        counts,
        &baseline,
        &final_status,
        trend,
        &hits,
        "integrated_mixed_adversarial",
    );
    court.wm.merge(&wm);
    court.integrated.merge(&hits);
    int_assert_no_forbidden(&hits, "integrated_mixed_adversarial");
    assert!(hits.mixed_workspace_switches > 0);
    assert!(hits.mixed_focus_swaps > 0);
    assert!(hits.mixed_hidden_events > 0);
    assert!(hits.mixed_configure_invalid > 0);
    assert!(hits.mixed_lock_cycles > 0);
    assert!(hits.mixed_layer_transitions > 0);
    assert!(hits.mixed_client_churn > 0);
    assert!(hits.mixed_saturation_checks > 0);
    assert!(hits.mixed_worker_kills > 0);
    assert!(hits.mixed_boundary_kills > 0);
    assert!(hits.mixed_output_faults > 0);
    assert!(hits.mixed_input_events > 0);
    assert!(hits.mixed_frame_checks > 0);
    sess.quit();
}

fn wait_layer_mapped(sess: &SessionProc, key: &str, mapped: bool, what: &str) {
    let deadline = Instant::now() + T;
    loop {
        let st = sess.status();
        let layers = parse_layer_layout(&st).expect("layer layout");
        if layers.len() == 1 && layers[0].key() == key && layers[0].mapped == mapped {
            return;
        }
        if Instant::now() >= deadline {
            panic!("{what}: layer mapped state timeout; status={st:?}");
        }
        std::thread::sleep(Duration::from_millis(3));
    }
}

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
    println!(
        "faults-extended: court={} wm_workspace_switches={} wm_focus_commands={} wm_swap_commands={} wm_pending_window_kills={} wm_hidden_commits={} wm_hidden_isolated_checks={} wm_configure_cases={} wm_configure_invalid_cases={} wm_mixed_frame_checks={} wm_layout_checks={} wm_tx_accepted_observed={} wm_tx_deferred_observed={} wm_tx_coalesced_observed={} wm_hidden_commits_observed={} wm_commands_observed={} wm_coalesced_scene_observed={}",
        c.name,
        c.wm.workspace_switches,
        c.wm.focus_commands,
        c.wm.swap_commands,
        c.wm.pending_window_kills,
        c.wm.hidden_commits,
        c.wm.hidden_isolated_checks,
        c.wm.configure_cases,
        c.wm.configure_invalid_cases,
        c.wm.mixed_frame_checks,
        c.wm.layout_checks,
        c.wm.tx_accepted_observed,
        c.wm.tx_deferred_observed,
        c.wm.tx_coalesced_observed,
        c.wm.hidden_commits_observed,
        c.wm.wm_commands_observed,
        c.wm.coalesced_scene_observed
    );
    let i = &c.integrated;
    println!(
        "faults-extended: court={} integrated lock_cycles={} lock_loss_cycles={} lock_worker_kills_idle={} lock_worker_kills_active={} lock_forbidden_frames={} lock_stale_dup_injections={} lock_loss_events={} lock_takeover_attempts={} lock_takeover_rejections={} lock_takeover_successes={} lock_unauthorized_rejections={} lock_auth_rejections={} lock_second_lock_rejections={} lock_input_isolated={} fallback_policy_cases={} fallback_policy_triggers={} fallback_policy_rate={} fallback_policy_consecutive={} fallback_policy_startup={} fallback_policy_slow={} fallback_policy_no_flap={} fallback_authority={} fallback_authority_locked={} fallback_real_accelerated={} layer_maps={} layer_zone_changes={} layer_theme_checks={} layer_hidden_checks={} layer_unmap_remaps={} layer_stacking_checks={} layer_recovery_checks={} layer_forbidden_frames={} input_source_attaches={} input_source_replacements={} input_source_pending={} input_source_handshake={} input_source_worker_kills={} input_source_locked={} input_source_held_releases={} input_source_policy={} omarchy_observations={} omarchy_commands={} omarchy_commands_locked_rejected={} omarchy_workspace_updates={} omarchy_focus_updates={} omarchy_window_updates={} omarchy_theme_checks={} omarchy_locked_checks={} omarchy_recovery_checks={} mixed_workspace_switches={} mixed_focus_swaps={} mixed_hidden_events={} mixed_configure_invalid={} mixed_lock_cycles={} mixed_layer_transitions={} mixed_client_churn={} mixed_saturation_checks={} mixed_saturation_deferrals={} mixed_saturation_coalesced={} mixed_worker_kills={} mixed_boundary_kills={} mixed_output_faults={} mixed_input_events={} mixed_frame_checks={} mixed_forbidden_frames={} mixed_configure_valid={} mixed_remaps={} forbidden_frames_total={}",
        c.name,
        i.lock_cycles,
        i.lock_loss_cycles,
        i.lock_worker_kills_idle,
        i.lock_worker_kills_active,
        i.lock_forbidden_frames,
        i.lock_stale_duplicate_injections,
        i.lock_loss_events,
        i.lock_takeover_attempts,
        i.lock_takeover_rejections,
        i.lock_takeover_successes,
        i.lock_unauthorized_rejections,
        i.lock_auth_rejections,
        i.lock_second_lock_rejections,
        i.lock_input_isolated_checks,
        i.fallback_policy_cases,
        i.fallback_policy_triggers,
        i.fallback_policy_rate_triggers,
        i.fallback_policy_consecutive_triggers,
        i.fallback_policy_startup_triggers,
        i.fallback_policy_slow_checks,
        i.fallback_policy_no_flap_checks,
        i.fallback_authority_recoveries,
        i.fallback_authority_locked_recoveries,
        i.fallback_real_accelerated_scenarios,
        i.layer_maps,
        i.layer_zone_changes,
        i.layer_theme_checks,
        i.layer_hidden_checks,
        i.layer_unmap_remaps,
        i.layer_stacking_checks,
        i.layer_recovery_checks,
        i.layer_forbidden_frames,
        i.input_source_attaches,
        i.input_source_replacements,
        i.input_source_pending_checks,
        i.input_source_handshake_checks,
        i.input_source_worker_kills,
        i.input_source_locked_checks,
        i.input_source_held_releases,
        i.input_source_policy_checks,
        i.omarchy_observations,
        i.omarchy_commands,
        i.omarchy_commands_locked_rejected,
        i.omarchy_workspace_updates,
        i.omarchy_focus_updates,
        i.omarchy_window_updates,
        i.omarchy_theme_checks,
        i.omarchy_locked_checks,
        i.omarchy_recovery_checks,
        i.mixed_workspace_switches,
        i.mixed_focus_swaps,
        i.mixed_hidden_events,
        i.mixed_configure_invalid,
        i.mixed_lock_cycles,
        i.mixed_layer_transitions,
        i.mixed_client_churn,
        i.mixed_saturation_checks,
        i.mixed_saturation_deferrals,
        i.mixed_saturation_coalesced,
        i.mixed_worker_kills,
        i.mixed_boundary_kills,
        i.mixed_output_faults,
        i.mixed_input_events,
        i.mixed_frame_checks,
        i.mixed_forbidden_frames,
        i.mixed_configure_valid,
        i.mixed_remaps,
        i.forbidden_frames()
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
    let prefix = match cfg.suite {
        Suite::Headless => "faults-extended".to_string(),
        Suite::Wm => "faults-extended-wm".to_string(),
        Suite::Integrated => "faults-extended-integrated".to_string(),
        Suite::All => "faults-extended-all".to_string(),
    };
    let path = cfg.receipt_dir.join(format!(
        "{prefix}-shard-{}-of-{}.json",
        cfg.shard, cfg.shards
    ));
    let mut out = String::new();
    out.push_str("{\n");
    out.push_str(&format!("  \"suite\": \"{}\",\n", cfg.suite.name()));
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
    for (idx, c) in courts.iter().enumerate() {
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
            "      \"resources\": {{\"snapshots_max\": {}, \"reader_epoch_max\": {}, \"outbound_peak_max\": {}, \"arena_retiring_max\": {}, \"arena_free_min\": {afree_min}, \"arena_free_max\": {afree_max}, \"arena_quarantine_reclaims\": {}, \"arena_direct_reclaims\": {}, \"arena_reuses\": {}, \"arena_allocations\": {}}},\n",
            c.snapshots_max,
            c.reader_epoch_max,
            c.outbound_peak_max,
            c.arena_retiring_max,
            c.arena_quarantine_reclaims,
            c.arena_direct_reclaims,
            c.arena_reuses,
            c.arena_allocations
        ));
        out.push_str(&format!(
            "      \"wm\": {{\"workspace_switches\": {}, \"focus_commands\": {}, \"swap_commands\": {}, \"pending_window_kills\": {}, \"hidden_commits\": {}, \"hidden_isolated_checks\": {}, \"configure_cases\": {}, \"configure_invalid_cases\": {}, \"mixed_frame_checks\": {}, \"layout_checks\": {}, \"tx_accepted_observed\": {}, \"tx_deferred_observed\": {}, \"tx_coalesced_observed\": {}, \"hidden_commits_observed\": {}, \"wm_commands_observed\": {}, \"coalesced_scene_observed\": {}}},\n",
            c.wm.workspace_switches,
            c.wm.focus_commands,
            c.wm.swap_commands,
            c.wm.pending_window_kills,
            c.wm.hidden_commits,
            c.wm.hidden_isolated_checks,
            c.wm.configure_cases,
            c.wm.configure_invalid_cases,
            c.wm.mixed_frame_checks,
            c.wm.layout_checks,
            c.wm.tx_accepted_observed,
            c.wm.tx_deferred_observed,
            c.wm.tx_coalesced_observed,
            c.wm.hidden_commits_observed,
            c.wm.wm_commands_observed,
            c.wm.coalesced_scene_observed
        ));
        let i = &c.integrated;
        out.push_str(&format!(
            "      \"integrated\": {{\"lock_cycles\": {}, \"lock_loss_cycles\": {}, \"lock_worker_kills_idle\": {}, \"lock_worker_kills_active\": {}, \"lock_forbidden_frames\": {}, \"lock_stale_duplicate_injections\": {}, \"lock_loss_events\": {}, \"lock_takeover_attempts\": {}, \"lock_takeover_rejections\": {}, \"lock_takeover_successes\": {}, \"lock_unauthorized_rejections\": {}, \"lock_auth_rejections\": {}, \"lock_second_lock_rejections\": {}, \"lock_input_isolated_checks\": {}, \"lock_unlocks\": {}, \"lock_takeovers\": {}, \"lock_takeover_authorized\": {}, \"lock_takeover_rejected_auth\": {}, \"lock_takeover_challenges\": {}, \"lock_rejected_requests\": {}, \"lock_rejected_unauthorized\": {}, \"lock_surface_commits\": {}, \"fallback_policy_cases\": {}, \"fallback_policy_triggers\": {}, \"fallback_policy_rate_triggers\": {}, \"fallback_policy_consecutive_triggers\": {}, \"fallback_policy_startup_triggers\": {}, \"fallback_policy_slow_checks\": {}, \"fallback_policy_no_flap_checks\": {}, \"fallback_authority_recoveries\": {}, \"fallback_authority_locked_recoveries\": {}, \"fallback_real_accelerated_scenarios\": {}, \"fallback_real_accelerated_fallbacks\": {}, \"fallback_real_accelerated_no_flap\": {}, \"layer_maps\": {}, \"layer_zone_changes\": {}, \"layer_theme_checks\": {}, \"layer_hidden_checks\": {}, \"layer_unmap_remaps\": {}, \"layer_stacking_checks\": {}, \"layer_recovery_checks\": {}, \"layer_saturation_checks\": {}, \"layer_forbidden_frames\": {}, \"input_source_attaches\": {}, \"input_source_replacements\": {}, \"input_source_rejections\": {}, \"input_source_detaches\": {}, \"input_source_pending_checks\": {}, \"input_source_handshake_checks\": {}, \"input_source_worker_kills\": {}, \"input_source_locked_checks\": {}, \"input_source_held_releases\": {}, \"input_source_policy_checks\": {}, \"input_source_accepted\": {}, \"input_source_events\": {}, \"input_source_disconnects\": {}, \"omarchy_observations\": {}, \"omarchy_commands\": {}, \"omarchy_commands_locked_rejected\": {}, \"omarchy_workspace_updates\": {}, \"omarchy_focus_updates\": {}, \"omarchy_window_updates\": {}, \"omarchy_theme_checks\": {}, \"omarchy_locked_checks\": {}, \"omarchy_recovery_checks\": {}, \"mixed_workspace_switches\": {}, \"mixed_focus_swaps\": {}, \"mixed_hidden_events\": {}, \"mixed_configure_invalid\": {}, \"mixed_lock_cycles\": {}, \"mixed_layer_transitions\": {}, \"mixed_client_churn\": {}, \"mixed_saturation_checks\": {}, \"mixed_saturation_deferrals\": {}, \"mixed_saturation_coalesced\": {}, \"mixed_worker_kills\": {}, \"mixed_boundary_kills\": {}, \"mixed_output_faults\": {}, \"mixed_input_events\": {}, \"mixed_frame_checks\": {}, \"mixed_forbidden_frames\": {}, \"mixed_stale_duplicate_rejections\": {}, \"mixed_configure_valid\": {}, \"mixed_remaps\": {}, \"forbidden_frames_total\": {}, \"presenter_failures\": {}}}\n",
            i.lock_cycles,
            i.lock_loss_cycles,
            i.lock_worker_kills_idle,
            i.lock_worker_kills_active,
            i.lock_forbidden_frames,
            i.lock_stale_duplicate_injections,
            i.lock_loss_events,
            i.lock_takeover_attempts,
            i.lock_takeover_rejections,
            i.lock_takeover_successes,
            i.lock_unauthorized_rejections,
            i.lock_auth_rejections,
            i.lock_second_lock_rejections,
            i.lock_input_isolated_checks,
            i.lock_unlocks,
            i.lock_takeovers,
            i.lock_takeover_authorized,
            i.lock_takeover_rejected_auth,
            i.lock_takeover_challenges,
            i.lock_rejected_requests,
            i.lock_rejected_unauthorized,
            i.lock_surface_commits,
            i.fallback_policy_cases,
            i.fallback_policy_triggers,
            i.fallback_policy_rate_triggers,
            i.fallback_policy_consecutive_triggers,
            i.fallback_policy_startup_triggers,
            i.fallback_policy_slow_checks,
            i.fallback_policy_no_flap_checks,
            i.fallback_authority_recoveries,
            i.fallback_authority_locked_recoveries,
            i.fallback_real_accelerated_scenarios,
            i.fallback_real_accelerated_fallbacks,
            i.fallback_real_accelerated_no_flap,
            i.layer_maps,
            i.layer_zone_changes,
            i.layer_theme_checks,
            i.layer_hidden_checks,
            i.layer_unmap_remaps,
            i.layer_stacking_checks,
            i.layer_recovery_checks,
            i.layer_saturation_checks,
            i.layer_forbidden_frames,
            i.input_source_attaches,
            i.input_source_replacements,
            i.input_source_rejections_hit,
            i.input_source_detaches_hit,
            i.input_source_pending_checks,
            i.input_source_handshake_checks,
            i.input_source_worker_kills,
            i.input_source_locked_checks,
            i.input_source_held_releases,
            i.input_source_policy_checks,
            i.input_source_accepted,
            i.input_source_events,
            i.input_source_disconnects,
            i.omarchy_observations,
            i.omarchy_commands,
            i.omarchy_commands_locked_rejected,
            i.omarchy_workspace_updates,
            i.omarchy_focus_updates,
            i.omarchy_window_updates,
            i.omarchy_theme_checks,
            i.omarchy_locked_checks,
            i.omarchy_recovery_checks,
            i.mixed_workspace_switches,
            i.mixed_focus_swaps,
            i.mixed_hidden_events,
            i.mixed_configure_invalid,
            i.mixed_lock_cycles,
            i.mixed_layer_transitions,
            i.mixed_client_churn,
            i.mixed_saturation_checks,
            i.mixed_saturation_deferrals,
            i.mixed_saturation_coalesced,
            i.mixed_worker_kills,
            i.mixed_boundary_kills,
            i.mixed_output_faults,
            i.mixed_input_events,
            i.mixed_frame_checks,
            i.mixed_forbidden_frames,
            i.mixed_stale_duplicate_rejections,
            i.mixed_configure_valid,
            i.mixed_remaps,
            i.forbidden_frames(),
            i.presenter_failures
        ));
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
#[ignore = "invoke via ./lab/run faults-extended"]
fn extended_court_shards() {
    assert_eq!(
        Court::ALL.iter().map(|c| c.total()).sum::<u64>(),
        100_000,
        "headless extended court totals must sum to 100,000"
    );
    assert_eq!(
        WmCourt::ALL.iter().map(|c| c.total()).sum::<u64>(),
        100_000,
        "WM extended court totals must sum to 100,000"
    );
    assert_eq!(
        IntegratedCourt::ALL.iter().map(|c| c.total()).sum::<u64>(),
        100_000,
        "integrated extended court totals must sum to 100,000"
    );
    let cfg = ShardConfig::from_env();
    let deadline = Deadline::new(cfg.max_seconds);
    let started = Instant::now();
    let mut courts: Vec<CourtStats> = Vec::new();
    let headless_offset = if cfg.suite.runs_headless() {
        let off = courts.len();
        courts.extend(
            Court::ALL
                .iter()
                .map(|court| CourtStats::new(*court, range_len(&cfg.slice(court.total())))),
        );
        Some(off)
    } else {
        None
    };
    let wm_offset = if cfg.suite.runs_wm() {
        let off = courts.len();
        courts.extend(
            WmCourt::ALL
                .iter()
                .map(|court| CourtStats::new_wm(*court, range_len(&cfg.slice(court.total())))),
        );
        Some(off)
    } else {
        None
    };
    let integrated_offset =
        if cfg.suite.runs_integrated() {
            let off = courts.len();
            courts.extend(IntegratedCourt::ALL.iter().map(|court| {
                CourtStats::new_integrated(*court, range_len(&cfg.slice(court.total())))
            }));
            Some(off)
        } else {
            None
        };
    if let Some(off) = headless_offset {
        for (i, court) in Court::ALL.iter().enumerate() {
            let idx = off + i;
            let range = cfg.slice(court.total());
            let t = Instant::now();
            if !deadline.expired() {
                match court {
                    Court::Static => run_static_court(range, &deadline, &mut courts[idx]),
                    Court::Continuous => run_continuous_court(range, &deadline, &mut courts[idx]),
                    Court::Multi => run_multi_court(range, &deadline, &mut courts[idx]),
                    Court::RetiredArena => {
                        run_retired_arena_court(range, &deadline, &mut courts[idx])
                    }
                    Court::Backpressure => {
                        run_backpressure_court(range, &deadline, &mut courts[idx])
                    }
                    Court::OutputFault => {
                        run_output_fault_court(range, &deadline, &mut courts[idx])
                    }
                    Court::Mixed => run_mixed_court(range, &deadline, &mut courts[idx]),
                }
            }
            courts[idx].wall_ms = t.elapsed().as_millis();
        }
    }
    if let Some(off) = wm_offset {
        for (i, court) in WmCourt::ALL.iter().enumerate() {
            let idx = off + i;
            let range = cfg.slice(court.total());
            let t = Instant::now();
            if !deadline.expired() {
                match court {
                    WmCourt::StaticTiled => run_wm_static_court(range, &deadline, &mut courts[idx]),
                    WmCourt::ContinuousSwitch => {
                        run_wm_continuous_court(range, &deadline, &mut courts[idx])
                    }
                    WmCourt::MultiTiled => run_wm_multi_court(range, &deadline, &mut courts[idx]),
                    WmCourt::RetiredArenaHidden => {
                        run_wm_retired_arena_court(range, &deadline, &mut courts[idx])
                    }
                    WmCourt::TransactionBackpressure => {
                        run_wm_backpressure_court(range, &deadline, &mut courts[idx])
                    }
                    WmCourt::OutputFaultSwitch => {
                        run_wm_output_fault_court(range, &deadline, &mut courts[idx])
                    }
                    WmCourt::MixedAdversarial => {
                        run_wm_mixed_court(range, &deadline, &mut courts[idx])
                    }
                }
            }
            courts[idx].wall_ms = t.elapsed().as_millis();
        }
    }
    if let Some(off) = integrated_offset {
        for (i, court) in IntegratedCourt::ALL.iter().enumerate() {
            let idx = off + i;
            let range = cfg.slice(court.total());
            let t = Instant::now();
            if !deadline.expired() {
                match court {
                    IntegratedCourt::LockCycles => {
                        run_integrated_lock_cycles(range, &deadline, &mut courts[idx])
                    }
                    IntegratedCourt::LockLossTakeover => {
                        run_integrated_lock_loss_takeover(range, &deadline, &mut courts[idx])
                    }
                    IntegratedCourt::FallbackPolicy => {
                        run_integrated_fallback_policy(range, &deadline, &mut courts[idx])
                    }
                    IntegratedCourt::LayerPanel => {
                        run_integrated_layer_panel(range, &deadline, &mut courts[idx])
                    }
                    IntegratedCourt::InputSource => {
                        run_integrated_input_source(range, &deadline, &mut courts[idx])
                    }
                    IntegratedCourt::OmarchyAdapter => {
                        run_integrated_omarchy_adapter(range, &deadline, &mut courts[idx])
                    }
                    IntegratedCourt::MixedAdversarial => {
                        run_integrated_mixed_adversarial(range, &deadline, &mut courts[idx])
                    }
                }
            }
            courts[idx].wall_ms = t.elapsed().as_millis();
        }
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
        "faults-extended: suite={} shard={}/{} status={} expected={} completed={} remaining={} wall_ms={} profile={} receipt={}",
        cfg.suite.name(),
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
