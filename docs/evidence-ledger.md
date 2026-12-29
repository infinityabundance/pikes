> **Archive note (D160):** This file preserves the former detailed README
> and evidence ledger through D159, including its receipts, tables and history
> unchanged. The current concise overview is the root `README.md`. Paths and
> links below are preserved as written for the repository root at the time.

![Pikes](docs/pikes.png)

# Pikes

**Pikes — a razor-thin, Rust-native, crash-resilient compositor core with
Hyprland drop-in compatibility, replaceable rendering and deterministic
recovery.**

**Development status: drop-in compatibility is a target until achieved.**
The current checkout is a bounded, headless laboratory implementation; the
release requirement for Omarchy Quattro (stock acceptance tests, supported
Hyprland workflows/config/IPC translation, Omarchy shell/Quickshell
integration, themes/dotfiles and visual effects) is the **Target compatibility
profile** in `docs/compatibility-profile.md` and remains **OPEN / NOT MET**.
The separate **Laboratory profile** there records what is implemented and
tested today. Excluding a feature from the Pikes core does not exclude it from
Pikes: Hyprland config (including only the validated Lua subset required by
pinned Omarchy, never unrestricted Lua in core), `hyprctl`/IPC/event sockets
and Quickshell integration belong to an external compatibility adapter, and
composition/essential visual effects (animations, rounding, blur) belong to
the replaceable renderer/presenter — not the persistent authority. The
external adapter now has a bounded **real pinned Lua 5.5.1** vertical slice
(loads the unmodified pinned Omarchy Hyprland Lua config through a recording
shim and installs a validated keybinding subset; see D82–D84 and
`./lab/run lua-adapter-court`); full Omarchy config semantics, `hyprctl`/IPC,
Quickshell and arbitrary Lua callbacks remain open. An external closed
Hyprland IPC adapter (`pikes-compat-hypr`, D144) now serves the observed
unmodified Omarchy shell subset. Client-only inspection/control presentation
(D145, binary-only `src/cli/**`) includes `pikes status`, `pikes wait`
(condition-based waits with explicit timeout/superseded/resync outcomes),
`pikes events --follow --jsonl` and `pikes watch`, with zero authority-side
presentation work. The Hyprland C++ plugin ABI is permanently excluded.

Pikes is an independent native-Rust display system being developed for Omarchy
Quattro. The positioning above is the target direction, not a claim of
completed Hyprland compatibility or real Hyprland fallback execution: there is
no full Hyprland emulator, no login/PAM implementation and no host/login
configuration change. Pikes does not claim invention of compositor crash
recovery; Arcan's 2017 Crash-Resilient Wayland Compositing is acknowledged as
prior art (`docs/upstreams.md` §3.1). Pikes's distinction is the persistent
deterministic authority with authority-owned scene/focus/security, replaceable
workers, epoch-fenced resources, bounded recovery, fail-closed locking and
reproducible courts. The target architecture keeps a persistent **session
authority** (owning accepted Wayland connections, protocol objects, committed
scene state and worker epochs) while a separately killable **presentation
worker** composes and presents frames. Clients keep their Wayland connection
and do not reconnect when the worker fails and is replaced.

Stage 1 architecture/positioning/control-plane documents: the **Laboratory vs
Target compatibility contracts** (`pikes-omarchy-lab-profile/1` and
`pikes-omarchy-target-profile/1`, including the acceptance matrix and open
gates) are in `docs/compatibility-profile.md`; positioning, prior art and
layer ownership (including the external compatibility adapter boundary and
renderer-owned visual effects) are in `docs/positioning.md`; the native typed
Observe/Diagnose/Propose/Validate/Apply capability contract is in
`docs/control-plane.md`. Implemented today: bounded read-only Observe/
Diagnose (`status`, `journal`, `omarchy-state`, canonical 76-field `diagnose`
+ `--schema` and the schema-consuming external journal export lab fixture) and
the P1 canonical six-operation local control protocol vertical slice
(`capabilities`, `inspect`, `events`, `validate`, `apply`, `rollback`, D88
protocol v3 with eight closed shared-vocabulary actions over the same
`WmCommand` reducer as bindings/Lua: reversible `layout.move_window` (optional
boolean `follow`, absent=false; CLI `--follow|--no-follow`; one atomic
move/workspace transaction), `layout.swap_window`, `focus.window`,
`focus.direction`, `workspace.switch`
(1..=10), `window.toggle_float`, `window.toggle_fullscreen` and irreversible
`window.close`; explicit stable targets, separate
authority-state/layout/presentation generations, bounded rollback history,
session-and-layout-generation-bound mutations, explicit local
same-UID trust only with no delegated agent permissions, and honest
`accepted`/`worker_confirmed`/`parent_acknowledged`/`parent_presentation_confirmed`/`physical_presentation_confirmed`
confirmation levels; `docs/contracts.md` §32/§33/§34/§36, D58/D59/D62/D63/D66/D69/D73). The control protocol is v5 with the six frozen layout/observation operations plus two explicit authorized agent primitives: `capture` (`pikes capture`, worker-materialized PPM fd via `SCM_RIGHTS`, generation/freshness metadata, default-deny trusted-controller executable+capture capability, rejected while locked/stale/unknown/destroyed/oversized, no pixel logs, no continuous screenshot service and honest GPU/guest `capture_unavailable`; §42/D129) and target-bound `input` (`pikes input`, closed atomic window-local pointer/key actions bound to stable `window_id` + exact session + optional layout/geometry generation, default-deny trusted-controller `input` capability, occlusion/exclusive-focus rejection and popup-grab preservation, temporary modifiers restored, WM shortcut bypass, lock rejection at authority root, worker-independent delivery, truthful `dispatched`/`accepted`/`consumed` status + event counts + pre-dispatch content/geometry generations, redacted `agent_input` journal with action kind/outcome/`window_id` only; §43/D131). D133 adds a bounded real GTK3 3.24.52 + Qt6 6.12.1 fixture-client workload court (`./lab/run real-apps-court`, `tests/real_apps_court.rs`, offline-compiled C/C++ fixtures, software-headless; §44) covering form input, real `GtkMenu` popup capture/pointer/keyboard/dismissal, toolkit clipboard GTK↔Qt, animation, worker recovery, stale targets, lock rejection and log redaction; not Chromium/Firefox/Electron/nested/physical. D134–D135 add an optional pinned real unmodified Chromium 159.0.8154.112 browser layer (`./lab/run browser-image`, explicit network phase; primary/compat pins unchanged) and bounded offline court (`./lab/run browser-court`, `tests/browser_court.rs`, fixed local `file://` page, 320x240 software-headless; §45) covering startup/map/capture, target-bound form fill/submit, native `<select>` popup and custom menu, pinned `wl-paste`/`wl-copy` clipboard, animation, presentation-worker SIGKILL recovery, stale targets, lock rejection and redaction; a minimal bounded same-action selection-serial reuse (max 4) fixes real Chromium primary+clipboard ownership while popup grabs/focus-enter remain strictly single-use; no Firefox/Electron/general browser/GPU/nested/physical claim. D136 adds a separate dedicated 100,000-recovery primitives campaign (`./lab/run primitives-campaign`, `tests/primitives_campaign.rs`; §46) across four new sub-courts (`primitive_input` 30,000, `primitive_capture` 25,000, `primitive_clipboard` 25,000, `primitive_lock_hidden` 20,000) exercising authorized/rejected target-bound input, capture authorization/fd ownership, clipboard serials/ownership, lock/hidden-workspace rejection and state preservation across worker kills; the existing `faults-extended` integrated 100,000 suite is unchanged and separately runnable; headless software-worker synthetic clients only, no physical GPU/DRM/nested/browser claim. D137 adds a guest-only bounded nested agent-desktop comparison court (`./lab/run nested-bench`, `src/backend/nested_bench.rs` behind `nested-court`, `lab/nested_court.sh --mode bench`; §47) in the same parent Hyprland 0.57.2 + uinput + llvmpipe QEMU TCG guest comparing the nested Pikes baseline against a PR-style nested Hyprland 0.57.2 reference; the reference now launches inside the same software-only guest via a private-namespace `/dev/dri` device-number swap (`swap_nodes`, parent DRM master/namespace untouched), yielding `COMPARED_QEMU_TCG_SYNTHETIC` ratios from one N=1 synthetic guest run (`nested-bench-1798471974`: Pikes lower startup total 0.328x, visible compositor RSS 0.164x / PSS 0.124x, visible idle CPU 0.080x, visible uinput task 0.102x, hidden total RSS 0.248x; hidden idle CPU 20 ms vs Hyprland 0 ms recorded as a zero-denominator numeric loss; Hyprland hidden task NOT_RUN and recovery not_applicable capability differences); synthetic guest only, small sample, not native performance or physical GPU/input. D138 adds the bounded layer-shell `get_popup` popup subset (`xdg_surface.get_popup(parent=NULL)` + lazy `NodeRole::Layer` root + layer-relative/output-constrained configure + layer-band stacking/input + popup grabs/keyboard focus + unmap/destroy/disconnect/lock `popup_done` + worker-recovery preservation; §48) with `tests/layer_popups.rs` 10/10, default suite `test-1798473837` 404 passed/39 ignored, real waybar/foot `layer-court-1798473722` and `surface-hierarchy-court-1798473728` PASS, and a deliberate measured stripped-binary ceiling revision (`budget-1798474048` PASS, `footprint-1798474060` `budget_verdict=yes`; no real Omarchy shell menu court, full layer-shell/IME, physical GPU/DRM/input or separate popup subsystem claimed). D139 spans `3432a92` and `f9a73a4` and adds shared allocation-free `SurfaceMapping` surface-local coordinates across placement/hit-testing/capture/agent input, popup null-buffer lifecycle correction, complete mixed popup+subsurface subtree retirement, nested layer-popup output-rect constraint inheritance, hierarchy depth bounds, strict single-use paired press/release popup-grab authorization and graceful denied-grab dismissal (§49; `test-1798477340` 417 passed/39 ignored, `budget-1798477304` PASS/`footprint-1798477337` `budget_verdict=yes`, deliberate measured ceiling revisions authority 38,600→39,400, deployment 43,400→44,200, unstripped 33,500,000→34,000,000 B). D140 adds independent 1080p+ authorized-capture bounds (`MAX_CAPTURE_DIM=4096`, 8,388,608 px, PPM ≤25,165,888 B / ~24 MiB, worker working ≤~56 MiB, 4 pending / 64 MiB aggregate pending metadata, six capabilities limit fields; `5d4014a`, §50; `test-1798477758` 422 passed/39 ignored, `capture-court-1798477755` PASS, `budget-1798477945` PASS/`footprint-1798477952` `budget_verdict=yes`; software-headless synthetic only, no real Omarchy/Quickshell shell, real 4K app court or physical GPU/capture/DRM/input/seat claimed). D141 adds test-only real-application oracles (§44/§45/§51): capture-driven Chromium control detection from captured pixels (`browser-court-1798478670` PASS 10/10, `elapsed_ms=6367`, detected input/submit/toggle/beta, ±8 CSS-color tolerance with size/density checks) and a real GTK3 3.24.52 + gtk-layer-shell 0.10.1 layer-bar fixture with real GtkMenu/submenu, popup grabs/focus, dismissal, null-buffer and worker SIGKILL recovery (`real-apps-court-1798481392` PASS 2/2, layer-bar 1743 ms). D142 extends the guest-only nested comparison harness to `--trials N` default 10 alternating isolated paired trials with per-trial fresh state, aggregate medians/PSS/deltas and honest wins/losses (`5582694`, §47/§52; `nested-bench-1798482560` PASS 10/10 complete pairs: 13 median wins and one honest zero-denominator `hidden_idle_cpu_ms` loss; one QEMU TCG synthetic guest, one foot workload, not hardware/native). D143 adds a test-only unmodified pinned `/usr/share/omarchy/shell` bring-up court (`2859d84`, §28/§53; `omarchy-court-1798483632` PASS 2/2: 4 real layers/usable `0,26,320,214`, ping ok, 44 plugins, `omarchy.bar` enabled+active, `omarchy.menu` overlay layer `1:10` scene stack 4 kind overlay/hash change, hide/reopen, worker SIGKILL epoch 1→2 byte-exact `diff_pixels=0` with shell PID/connections unchanged; explicit gaps: Hyprland IPC/`hyprctl`/`Quickshell.Hyprland` monitors/workspaces/toplevels/active-window/dock/shortcuts/dispatch NOT RUN, `omarchy-shell` CLI not used because pinned image lacks `socat`, no DBus/PipeWire/NetworkManager/UPower/PAM/polkit/network/audio/tray/python3 collectors, full menu item functionality and synthetic input NOT RUN). D143 was test-only with no budget revision; D144 spans `3d77332`/`67da531`/`abae9d3` and adds additive `omarchy-state` fields (`session_id`, `output_name=HEADLESS-1`, output width/height/scale=1, per-window `window_meta`) + typed window ctl commands, the standalone external std-only `pikes-compat-hypr` closed Hyprland IPC adapter (§54: `j/status`/`j/monitors`/`j/workspaces`/`j/clients`, closed dispatch mapping, bounded `.socket2.sock` events, strict rejections, lock check + authority guard) and the real unmodified-shell IPC court (`omarchy-court-1798487378` PASS 3/0, 25.74 s, peak 290,684,928 B, oom 0: signature `pikes-hypr-court`, 5 settled layers incl dock `omarchy-dock`/notifications panel Overlay, `Quickshell.Hyprland` connected, `warn_hyprland_instance_signature_unset=0`/`warn_hyprland_ipc_errors=0`, workspace/window/lock/menu/worker-recovery with unchanged shell/adapter PIDs/active connection ids and `diff_pixels=0`; commits 86→101/scene_generation 95→110 advanced and accepted connections grew 45→47 due transient shell connections, so no `no client commit`/exact accepted-connection claim; D143's 4-layer scope with signature unset/`hyprctl` absent remains distinct). Measured fresh `budget-1798486526` PASS / `footprint-1798486537` `budget_verdict=yes`: authority 38,965/39,400 SLOC in 42 files, adapter Rust 3,466/3,550 (Lua 1,599 + Hyprland 1,867), deployment 45,581/46,400, authority stripped 3,748,536/3,780,000 B, Hyprland adapter 1,708,912/1,760,000 and 492,704/512,000 B, deployment stripped 4,856,416/4,950,000 B, ready RSS 4,876/6,144 budget / 5,004/6,144 baseline; final default suite `test-1798487408` **439 passed / 0 failed / 42 ignored**. Explicit non-claims: `bar_pointer_click=NOT_RUN`, no `hyprctl` binary/commands, no ToplevelManager/foreign-toplevel/mapping/focus-grab/global-shortcut protocols, no `startup-cover.sock`, no DBus/PipeWire/services, no full desktop/menu-item/drop-in certification. D145 spans `6ff4550`/`164151c` and adds binary-only client presentation (`src/cli/**`: `mod`/`style`/`status`/`wait`/`events`/`watch`; excluded from authority SLOC, separately budgeted by `CLIENT_PRESENTATION_SLOC_BUDGET`, included in deployment SLOC/footprint): `pikes status` (fail-closed health from existing `ctl status`, plain stable line/TTY styled block/compact client-derived `pikes-status/1` JSON), `pikes wait` (`worker-confirmed --transaction TXN` scanning retained events from `oldest_sequence-1`, `renderer-running [--epoch N]`, `locked|unlocked`, `content-changed --window ID --after GEN`; ~50ms monotonic polling; strict timeout default 5s max 300s; exit 0 satisfied/1 error-rejected-resync/2 superseded/124 explicit timeout outcome, never timeout-as-failure; `pikes-wait/1`), `pikes events --follow/--jsonl` (canonical event records one compact JSON line, explicit `{"type":"resync",...}` control lines, tail semantics/resumable cursor, bounded paging, human stderr resync warnings; `events` without these flags unchanged), and `pikes watch` (`--once` matches status, continuous changed-frame dedupe, no spinner/clear/alt-screen; `pikes-watch/1`); UX policy `--color auto|always|never`/`NO_COLOR`/`TERM=dumb`/`--no-animation`/TTY detection, control-char sanitizer, strict `ms|s|m` durations, TTY-only delayed ASCII spinner without fake percentages, no cursor hide/alt-screen/raw mode, and no ANSI in `--json`/`--jsonl`. No authority/protocol/policy change and no new crate/dependency; only `control_cli.rs` 7-SLOC events intercept + `main.rs` dispatch/usage wiring (+17 authority SLOC). Validation: status slice `test-1798488543` 461/0/42, `budget-1798488592` PASS, `footprint-1798488609` yes; extension `test-1798489419` **483 passed / 0 failed / 42 ignored**, `budget-1798489466` PASS, `footprint-1798489489` yes (15 `cli_presentation` integration + 28 `--bin pikes` unit). Measured: client presentation 2,261/2,360 SLOC (`wait` 856, `status` 430, `events` 381, `mod` 249, `style` 206, `watch` 139), authority 38,993/39,400 SLOC in 42 files (`control_cli` 1,243/1,260), renderer 1,936/1,980, nested 1,214/1,225, adapter 3,466/3,550, deployment 47,870/48,000 (38,993+1,936+1,214+3,466+2,261; 130 headroom), authority unstripped 34,268,824/35,650,000 B (revised) / stripped 3,877,064/3,920,000 B, Lua adapter 2,074,800/2,500,000 and 615,176/1,048,576 B, Hyprland adapter 1,708,912/1,760,000 and 492,704/512,000 B, deployment stripped 4,984,944/5,185,000 B (revised), ready RSS 4,900/6,144 budget / 5,104/6,144 baseline, deps 64/70/125. Deliberate measured revisions: `DEPLOYMENT_SLOC_BUDGET` 46,400->48,000, `CLIENT_PRESENTATION_SLOC_BUDGET` new 795->2,360, `BINARY_STRIPPED_BYTES_BUDGET` 3,780,000->3,920,000 B, `BINARY_UNSTRIPPED_BYTES_BUDGET` 34,000,000->35,650,000 B, `DEPLOYMENT_STRIPPED_BYTES_BUDGET` 4,950,000->5,185,000 B; authority/renderer/nested/adapter/RSS ceilings unchanged; no code moved to game counters. D145 non-claims: no PTY-based TTY auto pretty/spinner test (NOT RUN in a PTY; policy/spinner unit-tested, `--color always`/non-TTY integration tested); no full-screen TTY dashboard; no session discovery (`--runtime-dir` required); existing control commands keep original plain/TTY output; no completions/per-command help for pre-existing commands; Ctrl+C uses default termination (no explicit handler, no raw mode/cursor hide/alt screen); wait transaction only observes retained/future bounded journal events; `pikes-status/1`/`pikes-wait/1`/`pikes-watch/1` are client-derived convenience schemas. Permanent architecture regression budgets
(production SLOC, authority RSS, idle CPU, normal-frame allocations/copying,
dependencies, binary size, control-plane interference and repeated statistical
performance targets) are documented in `docs/architecture-budget.md` and gated
by `./lab/run budget`/`footprint`/`perf-court` and
`tests/architecture_budget.rs` (D67/D73). The optional Propose/model/LLM stage,
general config transactions and an agent proposal engine are NOT IMPLEMENTED.

**Current milestone: M0 vertical slice plus M1 headless synthetic seat/input,
M1.1 real terminal app court, M1.2 minimal opt-in keyboard WM court, M1.3
minimal real layer-shell panel/theme court, M1.4 fail-closed secure session
locking court, a guest-only seat broker/virtual-device kernel input court
(uinput/evdev inside the disposable QEMU guest, D50/§26), M2 Steps 0/(a), a
bounded accelerated-to-software presenter fallback preserving connections/
scene/input/lock state (D51/§27), a bounded P0 simplified session-supervisor
contract with reauthentication after session start, non-destructive health,
proven process retirement, production session environment preservation for
authority/fallback with generation-specific private runtime subdirs and a
labeled contract-only Hyprland handoff (D60/§30, D70), a P0 integrated
100,000-recovery extended campaign covering lock, fallback, layer,
input-source and Omarchy paths (D57/§31), a bounded M2(c) guest seam
experiment, and M2 pre-work.**
M2 Step 0 added the pinned accelerated lab image and a non-default,
compile-only Smithay seam probe (`c8b68d2`). M2 step (a) (`333e6d4`) adds a
non-default, feature-gated **software-GL worker contract experiment**
(`accelerated-gl`, Mesa surfaceless llvmpipe) that imports sealed-SHM
snapshots, composes and reads back through `GlesRenderer`, and passes a
101-recovery court — it is **not hardware acceleration**, has no DRM/KMS
scanout and is not R2/R3. The working tree adds a read-only feature-gated
EGL/software capability probe (`./lab/run egl-caps`, observed facts in
`docs/evidence.md`/D27), re-verifies the 100,000-recovery extended court on
`cfac67b` (100,000/100,000, counts identical to `667438e`/`d56f290`), and records
**M2(b) DMA-BUF/explicit-sync, M2(c) atomic DRM/KMS/VKMS and Hardware court as
BLOCKED for production/physical** with a bounded plan and authorization
procedure in `docs/m2-hardware-plan.md`. The committed tree adds a **QEMU TCG
guest lab** (`c18a0aa`/`846f1fe`): `./lab/run drm-image` builds pinned
immutable guest artifacts and `./lab/run drm-court` boots a bounded,
network-disabled guest to qualify VKMS/virtio-gpu DRM capabilities and run a
9-item synthetic DRM recovery court. The working tree adds the bounded
**guest-only Smithay DRM stack seam experiment** (`./lab/run
drm-smithay-seam`, non-default feature `drm-smithay-seam`, D31): Smithay
0.7.1 `DrmDevice`/`GbmDevice`/`EGLDisplay`/`GlesRenderer`/`DrmCompositor`
instantiate and commit on virtio-gpu + VKMS with exact writeback verification
and one worker kill/reacquire cycle. The working tree also adds the bounded
**integrated guest session court** (`./lab/run drm-session-court`, non-default
feature `drm-session-court`, D36): a real guest `wayland-client` → persistent
production Pikes authority → authority-spawned replaceable guest DRM worker
over the production worker IPC → VKMS atomic scanout + writeback with captured
CRTC and writeback out-fences → separate independent writeback oracle, across
idle/submit/after_flip/retiring/handoff kills and a second-client disconnect
during paused recovery; D38 adds strict BeforeCommit/AfterCommit ownership
(fatal/quarantined epoch on submission uncertainty, no blind retry or fake
retirement), exact `ENOENT` `GETFB2` retirement proof, a deterministic
13-case `--fault-matrix` (`./lab/run drm-session-court --fault-matrix`) and a
tests-only scalar software-compositor oracle. D39 adds a deterministic
guest-only VKMS writeback pending-job failure-boundary fixture
(`./lab/run drm-wb-crash`, 13 fixed one-guest-per-case points): killing/closing
a client while its writeback capture is pending permanently wedges writeback
out-fences for that boot while scanout stays healthy (no kernel oops in the
13 single-shot cases); source-fb keeper ownership or draining before close
avoids it, and no kernel fix is claimed. D43 validates that guest-only
source-framebuffer keeper workaround under arbitrary worker termination:
`drm-wb-crash` now runs 18 fixed cases (0 oops, 9 writeback healthy/exact,
4/4 asserted-healthy keeper cases healthy; an explicit writeback-connector-
disable commit still wedges and is recorded honestly) and
`./lab/run drm-session-court --keeper-pending` kills the real presentation
worker inside the pending-writeback capture window with the real client,
persistent authority, replacement worker and independent writeback oracle
(exact restored A/B, clean keeper lifecycle, no guest oops/WARN/taint). All
guest results are
**synthetic virtual-kernel evidence**, not physical GPU/R2/R3, and the
production DRM worker is not promoted; the keeper is a guest-test-only
workaround (no DRM ownership moved into the production authority/core), and
the VKMS writeback-window kernel limitation remains unfixed and is not solved
by D38/D39/D43. The working tree also adds the
**M1.1 real terminal application court** (`./lab/run app-court`, D40): one real,
unmodified Wayland terminal (`foot 1.29.0-2` + DejaVu Sans Mono, pinned in the
current `-m1.5-quickshell` image) runs under the production
authority on the headless software output, receives synthetic `wl_keyboard`
input through a real PTY to `/bin/sh`, and keeps its terminal process,
connection identity, focus and exact displayed pixels across idle and active
presentation-worker kills. Minimal protocol additions were a
`wl_data_device_manager` v3 object graph (later expanded by D121/D124–D128 to
lean clipboard/primary selection fd mediation with real pinned `wl-clipboard
2.3.0`, per-client visible conditional trusted data-control, deterministic
offer-exhaustion notification/recovery and no history/DnD), an expanded
static basic-US keymap subset and toplevel-only scene role handling. This is
one terminal only: **no broad application compatibility, GPU/DRM/EGL, physical
seat/input (session lock only as the bounded M1.4 subset), Omarchy/Quickshell
shell compatibility or diagnostic/model process**. The working tree also adds **M1.2 minimal authority-owned keyboard
tiling, focus and workspace management** (`./lab/run wm-court`,
`./lab/run native-commands-court`, `tests/wm_court.rs`, `tests/wm.rs`,
opt-in `--wm` session flag, D41/D88): ten workspaces, deterministic dwindle
binary-tree tiling over the usable area with minimal closed gaps/focus border
config from the pinned Omarchy Lua config (D103–D105), deterministic bounded floating/fullscreen
geometry/stacking, directional focus/swap, close request and a shared typed
`WmCommand` reducer, authority-owned `Alt+h/l` focus, `Alt+Shift+h/l` swap,
`Alt+arrows` directional focus/swap, `Alt+1..9/0` workspace-switch,
`Alt+Shift+1..9/0` followed move-to-workspace, `Alt+q` close, `Alt+f` float and
`Alt+Return` fullscreen shortcuts consumed before client dispatch (D90: a
validated configured Lua binding table atomically replaces the default Alt
table; unbound chords pass through and failed reload/adapter loss keeps
last-known-good), D94 usable-area geometry/focus presentability (map/focus/
scene/input/configure/floating/fullscreen/status use the same `(output, usable
area)` source; exhausted usable area maps a hidden zero-size unfocused window
with no configure/input, fullscreen still covers output, panel release restores
it), D91/D96 focus invariant and fullscreen takeover (explicit/window/cycle/
directional/API focus on an obscured target atomically transfers fullscreen to
the target, matching pinned Hyprland+Omarchy option 1 in guest probe
`compat-court-1798353205`; mapping behind fullscreen does not steal focus — an
explicit documented Pikes difference; rollback/worker recovery preserve it),
xdg_toplevel tile/float/fullscreen geometry and native-endian `u32` tiled-edge
`5 6 7 8` (v2 clients)/`activated`/`fullscreen` configures with xdg-shell configure/ack
enforcement, destination tile clipping metadata (IPC v5 with atomic
`Scene`/`SceneArena` transactions, explicit authority stacking order,
unchanged-layer import reuse and damage-limited recomposition; D45), atomic all-or-nothing layout/visibility/
commit transactions under in-flight backpressure (one coalesced bounded target),
hidden-animation isolation (no worker repaint/IPC for hidden-only commits), and
hidden-workspace snapshot retention that survives idle and active
presentation-worker kills with unmodified `foot` terminals plus deterministic
SHM clients. D45 also separates surface unmap from destroy so an `xdg_toplevel`
can unmap and remap on the same protocol objects (including under D42
transaction saturation and worker recovery) with normative xdg-shell remap
configure/ack, and worker layers are stored/composed in authority order
(verified against the tests-only scalar oracle) rather than sorted by surface
id. This is **minimal keyboard tiling/focus/workspaces
only and opt-in**: deterministic minimal float/fullscreen/ten-workspace
semantics shared by bindings/Lua/control-plane, minimal closed gaps/border
config only, no configurable floating rules or full WM config, no seat/login (and no session lock
beyond the bounded M1.4 subset), no physical GPU/input, no multi-output or
broad WM/Hyprland/Quickshell compatibility. The working tree also adds **M1.3
minimal real layer-shell panel, exclusive zones, explicit stacking, Omarchy
theme colors and worker-crash survival** (`./lab/run layer-court`, D46): the
production authority advertises `zwlr_layer_shell_v1` v4 (minimal panel
subset; D138 adds layer-rooted `get_popup` popups, still no IME/v5) and
`zxdg_output_manager_v1` v3; real unmodified
`waybar 0.16.0-3` configured from pinned Omarchy tokyo-night `colors.toml`
maps on a 24 px top exclusive zone, reserves usable area `(0,24,320,216)`,
renders exact theme-colored panel/root pixels, stacks in explicit authority
order (background < bottom < regular < top < overlay, stable insertion order
within a layer), routes pointer/keyboard by layer interactivity, persists
across WM workspaces, and survives idle + active presentation-worker kills
byte-exactly with a real unmodified `foot` terminal below it (2/2 court,
unchanged panel/foot PIDs/connections, post-recovery PTY proofs `ef`/`gh`).
`--theme PATH` reads only three exact `#RRGGBB` keys via a bounded parser and
`lab/theme_panel_config.sh` is a POSIX `sh`+`awk` fixture adapter. D138 adds
the layer-shell `get_popup` popup subset (§48): a parent-NULL xdg_popup is
attached to a lazy authority layer root, configured/constrained relative to
the layer surface and output rectangle, composed immediately above its parent
within the layer band, routed/grabbed through the existing popup/input path,
and retired with `popup_done` on layer unmap/destroy/disconnect/lock with
worker-recovery preservation (10 `tests/layer_popups.rs` tests; real waybar/
foot court regressions PASS). This remains a **minimal layer-shell subset**:
no IME/input-method, v5 exclusive-edge, output selection/removal/`closed`,
layer-shell subsurfaces, real Omarchy/Quickshell menu court, GTK/Quickshell
shell, full Omarchy session/theme engine or multi-output/hotplug. The working tree also adds **M1.4 fail-closed
`ext-session-lock-v1` session locking** (`./lab/run lock-court`, D48): the
production authority advertises `ext_session_lock_manager_v1` v1 plus the
lock/lock-surface v1 handshake and owns a fail-closed lock state machine
(`Unlocked`/`Engaging`/`Locked`/`Lost`). On a granted lock, ordinary input
is suppressed and an opaque authority secure blank is presented before any
lock content; `locked` is sent only after every relevant output has a
committed matching lock surface and the current worker epoch has presented
the secure scene. The lock scene (secure blank + lock surfaces) sits above
all WM/layer/panel content; ordinary clients stay connected with hidden
retained commits/callbacks/releases and retained layout/workspace/focus/panel
state. Input (including synthetic `ctl.sock` and held physical state D34)
routes only to lock surfaces; WM shortcuts are not consumed; unlock restores
prior focus/pointer and clean held state. A dirty old worker epoch is fenced
on lock acquisition; stale/duplicate completions are rejected; worker
SIGKILL during acquisition/locked/client-loss/unlock recovers the authority's
secure or restored scene on a new epoch with no replacement client
connections, and saturation coalesces lock/unlock scenes boundedly. Lock
client SIGKILL/disconnect/protocol-error/destroy without valid
`unlock_and_destroy` **never unlocks**: the session stays locked with the last
lock content or opaque blank, second lock requests receive `finished`, and
only the owning lock's valid unlock restores the exact normal scene. Lock
requests require a configured trusted-locker executable on a private
`<socket>-lock` channel with SO_PEERCRED same-uid matching (default
fail-closed: no policy rejects all lock requests with no state/display/input
change); worker retirement/fencing is non-blocking with a bounded
retired-worker quarantine (never reuses an unreaped epoch's resources); and a
`Lost` lock can leave only through a new trusted locker's one-shot
authenticated takeover handshake (real authentication is delegated to the
trusted locker; the authority owns identity/channel checks and fail-closed
state). Default `tests/session_lock.rs` (13 tests, no real apps) and
`./lab/run lock-court` (4/4: real foot + waybar behind a lock client with
PTY/panel/input proofs, real `pikes lock-client` process SIGKILL + output
monitor, worker kills/stale/duplicate/unlock-transition/saturation matrix,
authenticated takeover + quarantine fence) establish this in the bounded
headless software lab. The separate guest-only seat fixture (`./lab/run
seat-court`, D50/§26) runs virtual uinput keyboard/pointer devices through the
real guest kernel evdev path into the neutral authority input-source IPC; it
is a **guest-only seat fixture, not a production seat manager** and uses no
host/physical device. This is a **bounded fail-closed lock subset only**: no
PAM implementation or credential handling in the authority (delegated to the
trusted locker; the fixture credential file is test-only), no physical input,
no production seatd/logind/libseat/VT switching or seat manager, no
multi-output evidence or GPU/DRM/physical presentation. The working tree also
adds **M1.5 native Omarchy adapter + real Quickshell 0.3.2 shell slice +
end-to-end desktop recovery court** (`./lab/run omarchy-court`, D52/§28):
pinned Arch `quickshell 0.3.2-1` (Qt6 runtime/QML modules + PAM/polkit
libraries, no Python) runs the Pikes-authored minimal QML bar slice
`lab/omarchy-slice/shell.qml` as a top layer-shell panel with exact theme
colors from the pinned `colors.toml`; the separate production-neutral
`pikes omarchy-adapter` process translates a bounded authority
`omarchy-state` snapshot (workspace/focus/app_id/title/lock/three colors)
into a newline-JSON state/event protocol and submits only typed
`omarchy-workspace`/`omarchy-focus` ctl commands (rejected while locked or
without `--wm`). `./lab/run omarchy-court` (historical slice court 1/1;
D143 adds a second ignored unmodified-shell test, final 2/2) runs real
Quickshell + adapter + two real unmodified foot terminals + lock fixture and
proves
workspace/focus/theme pixels, QML pointer-click workspace switch, PTY typing,
and byte-exact desktop/lock restoration across idle/active/locked worker
kills with unchanged Quickshell/adapter/foot PIDs and connection ids. This is
only the closed adapter subset and one Pikes-authored slice. D143/§53 later
added a bounded bring-up of the **actual unmodified pinned
`/usr/share/omarchy/shell` tree** at software-headless 320x240: four startup
layers/usable `0,26,320,214`, `qs ipc` ping ok, 44 plugins, `omarchy.bar`
enabled+active, `omarchy.menu` overlay layer `1:10` (scene stack 4, kind
overlay, output hash changes), hide/reopen, and worker SIGKILL recovery
(epoch 1→2, shell PID/connections unchanged, byte-exact `diff_pixels=0`;
`omarchy-court-1798483632` PASS 2/2); D143's scope was explicitly 4 layers
with `HYPRLAND_INSTANCE_SIGNATURE` unset and `hyprctl` absent. D144 adds the
separate external `pikes-compat-hypr` closed Hyprland IPC adapter and a
real-shell IPC court (`omarchy-court-1798487378` PASS 3/0, 25.74 s, peak
290,684,928 B, oom 0): signature `pikes-hypr-court`, 5 settled base
layers/usable `0,26,320,214` including dock `omarchy-dock` and notifications
panel Overlay, `Quickshell.Hyprland` connected
(`warn_hyprland_instance_signature_unset=0`/`warn_hyprland_ipc_errors=0`),
workspace/window/lock/menu/worker-recovery with unchanged shell/adapter PIDs/
active connection ids and recovered output `diff_pixels=0` (commits 86→101/
scene_generation 95→110 advanced; accepted connections 45→47 due transient
shell connections). Explicit gaps remain: no `hyprctl` binary/commands
(`hyprctl` absent in pinned primary image), no ToplevelManager/foreign-toplevel/
`hyprland_toplevel_mapping_v1`/`hyprland_focus_grab_v1`/
`hyprland_global_shortcuts_v1` protocols, no `startup-cover.sock`, no
`omarchy-shell` CLI because the pinned image lacks `socat` (direct `qs ipc`
used); no DBus/PipeWire/NetworkManager/UPower/PAM/polkit/network/audio/tray,
no `python3`/agent collectors; menu overlay layer/scene/output observed but
full menu item functionality and `bar_pointer_click`/synthetic keyboard input
NOT verified/run; plugin host/registry, `applyTheme`, PAM lock UI,
notifications/tray/OSD/clipboard/idle plugins, theme assets/portals/Xwayland,
physical GPU/input/seatd/logind/VT, and most of the `docs/compatibility.md`
matrix remain `NOT IMPLEMENTED`; gate G4 remains open. There is still no hardware
GPU/DRM/EGL presentation, physical seat/input, or diagnostic/model process.
This is not a daily-driver compositor yet.

## What works now (executed in the bounded Docker lab)

- **External real-Lua compatibility adapter vertical slice** (`src/bin/pikes-compat-lua.rs`,
  `src/compat_adapter/{protocol.rs,hl_shim.lua}`, `src/core/bindings.rs`,
  `src/session/adapter_ipc.rs`, `tests/lua_adapter_court.rs`,
  `tests/compat_lua_adapter.rs`, `./lab/run lua-adapter-court`, `lab/lua_audit.sh`,
  `docs/contracts.md` §37, D82–D90): the pinned system Lua 5.5.1 runs in a
  separate adapter process/binary (never linked into the authority) over the
  unmodified pinned Omarchy `config/hypr/hyprland.lua` via a bounded recording
  `hl.*` shim. Measured audit (`shell-1798353369`): discovery/audit load
  `load_status=ok` (618 records, 2 `io.popen` probes denied without execution);
  trusted live-config `trusted_load_status=ok` (624 records, 4 bounded read
  `io.popen` hardware probes executed); 252 `hl.bind` calls; 30 static `hl.*`
  names/39 tokens; 23 `hl.on` registrations recorded (never executed/autostart
  never replayed); `os.execute`, write popen/write io.open and `os.remove`
  denied in both modes. Adapter validation installs **102 records = 44 native
  + 58 aliases**, explicitly skipping 150 unsupported binds; native tokens
  include directional focus/swap, close, float, fullscreen, workspace slots
  1..10 and follow/no-follow move. Configured tables replace defaults entirely
  and unbound chords reach the focused client; trusted `io.popen` is bounded by
  timeout, 65,536-byte output cap with remainder drain, real exit/signal/timeout
  completion status on `handle:close()` (D95) and adapter process-group/temp
  cleanup, a hung subprocess cannot affect the authority and renderer recovery
  never replays side effects. `SUPER+RETURN` from Omarchy's own config dispatches
  `omarchy-launch-terminal` asynchronously and opens a real unmodified foot
  terminal (typing verified); configured workspace/focus/swap/move/follow
  shortcuts execute directly in Rust with zero adapter/Lua round trips; renderer idle+
  active kill preserves windows/bindings/config without autostart/terminal
  replay; lock isolates bindings; adapter kill keeps existing windows/native
  bindings and drops alias events bounded (<500 ms) with explicit counters;
  adapter restart/reload reinstall atomically and malformed/hostile configs
  keep last-known-good (`lua-adapter-court-1798353357`, PASS 1/1). Complete
  buffered adapter IPC lines are scheduled across bounded zero-timeout poll
  iterations (no lost responses after the kernel socket drains), the binding
  table supports a 1,024-record hard ceiling with sorted packed-key binary
  search (release 100k lookups: mean 68.5 ns / p99 70 ns), aliases are
  generation-bound/non-reused with token-echoed acknowledgements and
  fail-closed dispatch uncertainty, and malformed/incomplete install
  transactions reject the whole transaction while retaining last-known-good
  (fragmented 127/128/129/251/1024 installs and lost/delayed/mismatched/duplicate
  ack regressions in `test-1798334393`). External commands live only in the
  adapter; authority stores opaque alias tokens and never interprets Lua/shell;
  agents use the native typed API, not Lua.
- **Canonical six-operation control protocol + reversible layout transaction
  vertical slice** (`src/core/control.rs`, `src/session/control_plane.rs`,
  `src/control_cli.rs`, `pikes capabilities|inspect|events|validate|apply|
  rollback`, `tests/control_plane.rs`, `./lab/run control-plane-court`,
  `docs/contracts.md` §34, D63/D66/D69/D76): one versioned (`pikes-control` v2)
  canonical typed JSON protocol over the existing nonblocking private same-uid
  `ctl.sock` (`control <json>`), shared by the authority, CLI (`--json` emits
  canonical response unchanged; human summaries otherwise) and local adapters.
  Three separate stamps are exposed: `authority_state_generation` (observable
  state), `layout_generation` (layout intent only — not content/presentation/
  worker recovery/input-held state) and `presentation_seq` (worker presented
  frames).
  `capabilities` is generated from the canonical operation/action/schema/
  bound tables (including explicit unsupported actions/capabilities);
  `inspect` returns one atomic snapshot stamped with `authority_session_id`,
  `authority_state_generation`, `layout_generation` and `presentation_seq` for
  workspace, scene, renderer, resources, policies, recovery, metrics and
  surface; windows carry a stable monotonic never-reused `window_id` (with
  `--explain` typed decision codes, verified-fact flags and explicit
  unavailable evidence; bounded untrusted app_id/title metadata is JSON-escaped
  and never journaled);
  `events --since N` is a bounded poll-only journal history with dropped/
  missed/resync/has-more and applied vs presented-verified milestones;
  `validate` is a pure dry-run with predicted WM delta + generation;
  `capabilities` also exposes the local same-UID private-socket CLI trust
  boundary (no delegated/scoped agent permissions implemented/advertised),
  frozen six operations and `confirmation_levels` (`accepted`,
  `worker_confirmed` available; `parent_acknowledged` available only with the
  non-default nested-presenter feature from actual parent frame callbacks/
  wl_buffer releases (parent-side progress, not display proof);
  `parent_presentation_confirmed` unavailable/never emitted because no parent
  presentation feedback protocol is bound; `physical_presentation_confirmed`
  unavailable/never emitted on software headless, nested or synthetic guest
  paths);
  `apply` accepts the eight closed action forms (`move`, `swap --direction`,
  `focus`, `focus-direction --direction`, `workspace N`, `float`,
  `fullscreen`, `close`, or canonical action JSON) with explicit targets and
  session/layout-generation preconditions (`stale_session`/
  `stale_layout_generation`/`unknown_window`/`not_focused`/`no_target`/
  `no_change`/`locked`/`wm_disabled`/`busy`/`deferred` reject with no state
  change); reversible actions execute through the shared `WmCommand` reducer
  and D42 atomic WM transaction path; `window.close` sends only
  `xdg_toplevel.close` (`status:"close_requested"`, `reversible:false`, layout
  updates on actual unmap/destroy). `rollback TXN --if-layout-gen G --session ID`
  applies the atomic inverse when the transaction is reversible (close and
  rollback records rejected `irreversible_transaction`), current layout intent
  equals its after-state (not content/presentation), the explicit window id is
  alive/non-reused and the session unlocked, with a bounded 16-record history
  that is not portable across authority sessions and explicit errors. Journal/events
  include `session_id`/`layout_generation`/`presentation_seq`/
  `confirmation_level`, distinguish applied/rolled_back (`accepted`) from
  worker scene-ack `worker_confirmed` milestones (ack watermark >=
  transaction scene generation only while the committed layout generation and
  session stay exact, the transaction is committed/unlocked and layout intent
  is unchanged; any layout/security transition records bounded
  `outcome=presentation_superseded` with committed vs current layout generation
  and expires pending, while renderer restart with unchanged layout generation
  preserves eligibility), and never claim
  kernel scanout. No LLM/model/inference/network/
  arbitrary command execution; production-only (no lab-hooks); only one
  reversible layout action slice with an explicit stable `window_id`.
  `./lab/run control-plane-court` **4/4** (real foot + deterministic fixtures,
  worker recovery, byte-exact rollback pixels, stalled reader fairness,
  hostile/bounded requests, busy-desktop conditional layout with explicit
  presentation evidence, A→B→A supersession and lock-before-presentation) and
  `tests/control_plane.rs` 9 default tests pass.
- **Permanent architecture budgets and presentation extraction** (`lab/budgets.env`,
  `lab/budget.sh`, `tests/architecture_budget.rs`, `tests/bench.rs`,
  `tests/perf_court.rs`, `docs/architecture-budget.md`,
  `./lab/run budget`/`footprint`/`perf-court`, D67/D71/D73/D84/D85/D86):
  executable regression gates for trusted production SLOC (fresh
  `budget-1798459058`: authority **37,919/38,600 SLOC in 42 files** (D132
  deliberate measured ceiling; per-module ≤6,000; focused `control.rs`
  3,007/3,060, `control_presentation.rs` 448/475, `control_plane.rs`
  2,021/2,050, `control_cli.rs` 1,236/1,260; `session/mod.rs` raw 6,764/6,800; D132
  revision covers the explicit target-bound input protocol/authority dispatch/
  CLI; earlier D130 covered per-client data-control visibility/offer exhaustion
  and authorized window-capture auth/protocol/worker materialization), renderer
  **1,943/1,980**, nested presenter **1,214/1,225**, complete deployment
  **42,675/43,400**; external real-Lua adapter measured separately:
  **1,599/1,600** Rust SLOC + **753/800** shim lines +
  **2,074,800/2,500,000 B** unstripped / **615,176/1,048,576 B** stripped),
  authority ready RSS (**5,120/6,144 KiB**; footprint baseline 5,152 KiB),
  400 ms idle CPU/context switches (observed **0/0 ns/switches**), steady-state
  arena allocations/copying (minflt 0, one slot per frame, zero retiring slots,
  exact snapshot volume), dependency count (64 normal/70 all/125 lock),
  authority binary size (**33,114,760/33,500,000 B** unstripped /
  **3,677,880/3,680,000 B** stripped; combined deployment stripped
  **4,293,056/4,300,000 B**; fresh `footprint-1798459106`), release
  control-plane interference outer safety ceilings (2 sustained readers; fresh
  `budget-1798459058`: 618 ok/0 err; base frame p50/p99 125.4/273.4 µs →
  concurrent 185.7/265.5 µs within allowed 51,367.2 µs; input p99 42.5→97.4 µs
  within 250,000 µs) and D73 tightened statistical targets (5 patterns × 5
  interleaved paired trials: frame p50 delta ≤1 ms, p99 delta ≤2 ms,
  concurrent frame p99 ≤5 ms, input p99 ≤2 ms, control p99 ≤2 ms with 0
  errors, ≥1,000 frames/s and ≥5,000 control requests/s; fresh
  `budget-1798459058` perf phase: worst pooled frame p50 delta 242,704 ns / p99
  delta 447,557 ns, worst frame p99 572,070 ns, input p99 515,024 ns, control
  p99 707,203 ns, zero errors, min 2,650.84 frames/s and 23,921.14 control req/s;
  1024-binding release lookup mean 64.4 ns / p99 60 ns; fairness investigation
  found no material starvation and left D35 budgets unchanged; full `bench`
  `bench-1798457005` 17/17 PASS). Trusted authority artifact footprint is
  distinguished from complete deployment footprint (split authority+worker RSS
  ~7.1 MiB idle) in `docs/architecture-budget.md`. Prose/schema descriptions
  and capabilities rendering live in presentation-only
  `src/core/control_presentation.rs`; typed validation and canonical JSON stay
  in the authority. These are lab regression bounds, not hardware or real-time
  guarantees.
- **Read-only structured diagnostic control plane + external journal export
  fixture** (`ctl diagnose` / `pikes diagnose --runtime-dir DIR`, `pikes
  diagnose --schema`, `lab/journal_export.sh`, `tests/diagnose.rs`,
  `docs/contracts.md` §32/§33, D59/D62): production default builds return a
  deterministic, closed-schema, ASCII diagnostic record bounded to
  `MAX_DIAGNOSE_BYTES = 4096` (76 fields from the single canonical Rust schema
  in `src/core/diagnose.rs`: fault/recovery classification, opaque
  session/authority/epoch/presenter identity without raw paths/PIDs,
  `authority_session_id`, monotonic `authority_state_generation` covering
  accepted authoritative state transitions, worker epoch/scene
  generation/last-presented counters, outstanding resource-ownership counts,
  configured identifiers only, recovery duration counters and separate
  `lock_outputs_committed` vs `lock_outputs_secure_verified` evidence) over the
  existing nonblocking bounded `ctl.sock` path. Client metadata/titles/app_id,
  input keycodes/commands, pixels, clipboard, credentials, env, paths and
  error text are omitted (redacted by construction). `pikes diagnose --schema`
  emits the bounded machine-readable canonical schema; the external
  `lab/journal_export.sh` POSIX sh+awk **lab fixture** (not a production
  protocol) derives its allowlist/numeric/required/JSON projection from that
  schema via `--schema PATH` (no duplicated field list), enforces input/output
  byte caps and strict validation, and rejects hostile/unknown/malformed/
  oversized/schema-mismatched input without shell evaluation. `./lab/run
  footprint` proves the default no-lab-hooks release binary includes `diagnose`
  and schema/export support while hook strings stay absent; no LLM/inference,
  daemon or systemd dependency exists.
- **P0 simplified session supervisor / emergency fallback contract** (`pikes
  session-supervisor`, argv0 alias `pikes-session`, `src/core/session_supervisor.rs`,
  `src/supervisor.rs`, `src/session/admission.rs`, `docs/contracts.md` §30,
  D60/D64/D65/D70/D74/D75): separate bounded process (not in authority/frame/
  input path) launching one fresh Pikes authority while preserving the real
  desktop environment and the user's existing `XDG_RUNTIME_DIR` for
  applications/D-Bus/PipeWire. Each launch atomically creates a unique private
  0700 per-launch namespace `l-<12hex>` under `--runtime-root` holding the
  per-generation 0700 runtime subdirs, admission gate, logs, pid files and
  default receipt (repeated/concurrent launches and stale entries never
  collide; no deterministic `$XDG_RUNTIME_DIR/pikes/authority-1`). The child's
  internal runtime path is passed via `{runtime-dir}` and its Wayland socket is
  exposed as an absolute `WAYLAND_DISPLAY` **only for the authority/session-children
  role** while `XDG_RUNTIME_DIR` remains the user's; the fallback compositor
  role is a native session with no `WAYLAND_DISPLAY`/`WAYLAND_SOCKET`/
  `HYPRLAND_*` and its own fresh private `{runtime-dir}`. Retired launch dirs
  get bounded keep-last-8 retention only with an exact proven-retirement marker
  (never active/unproven/unrelated/symlink targets). The explicit
  `--isolated-test-env` flag selects the cleared-env private fixture
  environment used by lab tests and courts. Monitoring
  readiness/health via the control socket never kills on missed probes. A
  private supervisor-created admission gate (`PIKES_ADMISSION_GATE_DIR`, exact
  markers `pre_admission`/`admit`/`admitted`) keeps all client-facing listeners
  (Wayland, trusted-locker, input-source) absent until deterministic release;
  status reports truthful `admission=pre_admission|admitted`; standalone
  launches without the gate are admitted immediately. The verified admission
  boundary (not a status poll) latches a begun session; later authority
  termination requires trusted reauthentication
  (`auth_required`/`reauthentication_required`, exit 3, no restart/fallback),
  independent of cached lock state. One startup fallback is allowed only with
  the explicit `--freshly-authenticated-startup` trusted-context assertion
  (argv only; env spoof ignored; not a production authentication mechanism),
  either an explicit `SpawnFailed` state (authority could not spawn; no process
  created; distinct from `Unknown`) or confirmed pre-admission death with
  **positive unreleased proof** (exact gate `pre_admission`, no `admit`/
  `admitted`, no release sent, no client-facing listener artifact,
  `startup_fallback_proof` recorded) and fail-closed proven process-group
  retirement (unreadable/unparseable `/proc` is unknown/unproven, children/
  grandchildren); released/admitted/unknown/ambiguous evidence and running
  crashes fail closed; renderer/worker crashes recover within the existing
  authority session. Fallback failure fails closed (no rollback/loop).
  `./lab/run session-fallback-court` **13/13** is explicitly a **labeled
  contract test** with a POSIX sh fixture (`lab/session-supervisor-fixture.sh`).
  In addition, the bounded QEMU TCG compat guest now runs the real in-guest
  supervisor fallback path launching real pinned Hyprland 0.57.2 through a
  guest fallback wrapper, verifying role-specific env (no parent
  `WAYLAND_DISPLAY`/`WAYLAND_SOCKET`/`HYPRLAND_*`/`PIKES_*`/`DISPLAY`/
  `XAUTHORITY`, preserved `XDG_RUNTIME_DIR`), Wayland socket, `hyprctl` and
  real `foot` mapping (`compat-court-1798324429`); host/physical/PAM/login
  supervisor fallback remains NOT RUN.
- Pure deterministic session core (`src/core/mod.rs`, no unsafe/I/O/clocks):
  commits, presentation intents, in-flight uses, callback bookkeeping, sealed
  snapshot lifetimes, worker epochs, bounded restart/backoff to `Degraded`,
  restoration watermark with queued intervening commits, reconciled removals
  and removal acknowledgements.
- Persistent session authority (`pikes session`) with real Wayland/SHM clients
  on a headless `HEADLESS-1` output (default 320×240; startup
  `--output-size WxH` is validated by D93): `wl_compositor`,
  `wl_surface`, `wl_shm` (ARGB8888/XRGB8888), `wl_output`, a minimal direct
  `xdg-shell` subset (`xdg_wm_base` v3 global: toplevels, v2/v1 compatible
  configures, popups/positioners with grabs/reposition/nested chains, xdg
  window geometry) plus minimal server-side `zxdg_decoration_manager_v1`
  negotiation (existing compositor border ring only, no titlebar/toolkit;
  pinned Hyprland 0.57.2 reference-probed) and implemented
  `wl_subcompositor`/`wl_subsurface` (sync/desync, position, sibling stacking,
  parent-window clipping, role/cycle/limit errors) through one authority-owned
  surface hierarchy with IPC v6 scene `src_x/src_y`+clip metadata and
  deterministic worker recovery (D109–D122; contracts §39/§41: popup grab
  serials owned per connection/seat/event with topmost-grabbing-popup keyboard
  focus, genuine parent-relative subsurface stacking, atomic locked/unlocked
  synchronized hierarchy commits under resource exhaustion), the M1 synthetic
  headless `wl_seat` v5 keyboard + pointer subset (no `wl_touch`, no physical
  devices; contract in `docs/contracts.md` §17), and lean
  `wl_data_device_manager` v3 + `zwp_primary_selection_device_manager_v1` v1
  clipboard/primary selection mediation (D121/D124–D128; contract §40):
  serial-authorized ownership (user-action serial or scoped single-use
  keyboard focus-enter grant only for the focused eligible client/seat),
  explicit empty-selection focus state machine, focus-scoped offers,
  source destroy/replacement cancellation, deterministic offer-exhaustion
  notification (`Delivery::Deferred`: explicit `selection(NULL)` on transition/
  focus enter, duplicate suppression, retry/recovery after destroy/disconnect),
  receiver fd forwarded to the source `send` event with no authority payload
  storage/copy/logging, lock cancellation/no disclosure with documented
  in-flight fd boundary, fresh-session isolation, worker-replacement
  preservation, bounded sources/devices/mimes/offers and conditional
  privileged `zwlr_data_control_manager_v1` v2/`ext_data_control_manager_v1`
  v1 sharing the same state behind an explicit fail-closed
  `--trusted-data-control` executable allowlist (omitted by default and
  **visible per client** through wayland-server `can_view`; unauthorized
  clients see no global, a direct bind raises a clean protocol error only on
  that connection, bind-time authorization remains defense in depth; same-UID
  executable trust is not hostile isolation). DnD is not implemented
  (`start_drag` clean no-op); there is no clipboard history/sync/AI/manager
  and no SSD titlebar/widget toolkit; D138 adds the bounded layer-shell
  `get_popup` popup subset (§48) while real Omarchy/Quickshell shell menus
  remain untested. The pinned image now ships `wl-clipboard 1:2.3.0-1` and real
  `wl-copy`/`wl-paste`/`--watch` are exercised in isolated container and QEMU
  TCG guest sessions; the stock Omarchy clipboard plugin/Quickshell shell is
  not executed. D129 adds the explicit authorized on-demand per-window
  `capture` agent primitive (`pikes capture`, protocol v5; worker-materialized
  PPM P6 via memfd/`SCM_RIGHTS`, stable window id, window-local hierarchy/
  content coordinates including attached popups/subsurfaces and excluding
  unrelated windows/panels/borders, hidden workspaces, explicit content/
  geometry generation + `fresh_worker`/`unavailable` freshness metadata,
  default-deny controller allowlist/capability, locked/stale/unknown/destroyed/
  oversized rejection, lock/worker-failure fail-closed, no pixels in status/
  journal/diagnose/events/logs, honest GPU/guest unavailable; no continuous
  screenshot service or authority image encoder — contract §42). D131 adds
  the second explicit authorized agent primitive `input` (`pikes input`,
  protocol v5; closed window-local pointer move/click/axis and atomic key taps
  bound to a stable `window_id`, exact session and optional layout/geometry
  generation; default-deny `--trusted-controller PATH,input` capability;
  authoritative placement mapping, occlusion/layer/exclusive-focus rejection
  instead of redirection, popup-grab focus/serial preservation, temporary
  modifiers restored, WM shortcut bypass, lock-phase rejection at the authority
  root, worker-independent recovery-time delivery, truthful dispatched-event
  counts and pre-dispatch generations, redacted `agent_input` journal —
  contract §43). Output establishment
  is guarded per epoch: a worker is spawned only after that epoch's output
  generation is successfully created, initialized and published; rotation
  failures are deterministic and reportable.
- M1 synthetic headless seat/input: authority-owned focus/serials/keys/
  modifiers/pointer state survives presentation-worker replacement and stall/
  kill. `wl_seat` v5 advertises pointer+keyboard only (`name=pikes-seat0`);
  `wl_keyboard` sends an `XKB_V1` static minimal keymap over a sealed memfd
  (tiny fixed evdev subset, no full XKB layout database) plus `enter`/`leave`/
  `key`/`modifiers`/`repeat_info`; `wl_pointer` sends `enter`/`leave`/`motion`/
  `button`/`axis`/`frame` (cursor not rendered). Deterministic focus policy:
  keyboard follows the most recently mapped xdg_toplevel; pointer hit-tests
  mapped toplevel geometry in compositor stacking order. Synthetic injection
  is only through private `ctl.sock` test hooks (`synthetic-key`,
  `synthetic-modifiers`, `synthetic-pointer-move`, `synthetic-pointer-button`,
  `synthetic-pointer-axis`) with bounded arguments/state, no `/dev/input`,
  evdev/libinput/udev/seat manager, and no host device reads. Keys/buttons/
  modifiers are physical seat-wide authority state: press/release/modifier
  transitions update it even without focus (an unfocused release clears held
  state), while focus only gates protocol delivery; `wl_keyboard.enter` reports
  the accurate physical held-key set and no per-client phantom held state
  exists (D34). `tests/input.rs` (7 real-client tests) proves the event/order/
  serial court, disconnect cleanup, focus/input preservation across held
  worker recovery, bounded input dispatch while a worker is stalled or killed,
  unfocused-release/focus-move physical-state accuracy, and bounded control-
  plane churn with idle-slot reaping; the static keymap is validated once with
  `xkbcli compile-keymap` (rc=0; expanded in M1.1 to a static basic-US
  alphanumeric subset for real terminal typing).
- **M1.1 real terminal application court** (`./lab/run app-court`, `tests/app_terminal.rs`,
  `tests/app_protocol.rs`, D40): the pinned lab image adds `foot 1.29.0-2` and
  `ttf-dejavu`; an **unmodified foot binary** connects to the production
  authority over a real Wayland socket, spawns `/bin/sh` in its real PTY
  (fixture script prints `PIKES-TERMINAL-READY`, appends input lines to a proof
  file and prints `MARKER:<line>`), and is driven only through the existing
  private `synthetic-key`/`synthetic-modifiers` hooks. Idle and active
  (`restore_pause` before restore ack) worker `SIGKILL`s replace the worker,
  extend the epoch, restore **byte-exact** pre-kill terminal pixels from the
  authority snapshot, and keep the terminal PID/connection id/focus unchanged;
  `a b c Return` → proof `abc`, then `d e Backspace Return` → `d` and
  `buffer`, `d e Backspace Return` → `d` and
  `Shift+a Return` → `A` over the same connection. Default `./lab/run test`
  includes 10 focused `app_protocol` tests without foot (data-device manager
  v3/versions, expanded keymap + `xkbcli`, non-toplevel commit guard, raw
  xdg-shell configure/ack state-machine tests, and D45 unmap/remap identity
  with fresh remap configure/ack and consumed-watermark checks), **199 passed + 11
  ignored** in total (including M1.3 `layer_shell` tests, M1.4 `session_lock`
  tests, the 5 `input_source` tests, 10 `authority_boundary` tests, D47
  multi-window WM benchmark tests and D51 presenter/fallback tests);
  `app-court` 2/2, FD 12/12,
  RSS delta ≤4 KiB. One terminal only — no broad app compatibility, no
  clipboard/primary selection exercise in this fixture; D133 separately adds
  bounded real GTK3 3.24.52 + Qt6 6.12.1 fixture clients (`./lab/run
  real-apps-court`, `docs/contracts.md` §44; fixed-size frameless windows,
  software-headless), and D134 adds an optional pinned real unmodified
  Chromium 159.0.8154.112 layer with a bounded local file-page court
  (`./lab/run browser-court`, `docs/contracts.md` §45; 320x240 software-
  headless, startup/form/native-popup/clipboard/animation/worker-kill/stale/
  lock/redaction), but there is still no full toolkit/desktop menu or general
  browser suite and no Firefox/Electron/nested/physical claim, no GPU/seat (and
  only the bounded M1.4 lock subset); minimal popups/subsurfaces/window
  geometry/server-side border-ring decoration and lean clipboard/primary
  selection mediation (including real pinned `wl-clipboard 2.3.0` container/
  guest court) are covered separately by the D109–D127 tests/courts
  (`./lab/run clipboard-court`, `./lab/run surface-hierarchy-court`,
  `./lab/run nested-court`).
- **M1.2 minimal keyboard tiling, focus and workspaces** (`./lab/run wm-court`,
  `tests/wm.rs`, `tests/wm_court.rs`, opt-in `--wm`, `docs/contracts.md` §21,
  D41): pure renderer-free `src/core/wm.rs` (`#![deny(unsafe_code)]`) owns
  ten workspaces and up to 16 windows with stable per-workspace order and
  remembered focus, deterministic bounded floating/fullscreen state, a closed
  shared `WmCommand` reducer and close requests. Tiling is deterministic and
  gapless outside configured `gaps_in`/`gaps_out` and focus borders: a single
  window fills the usable area inset by `gaps_out` (default 320×240; startup
  `--output-size WxH` validated per D93); a deterministic dwindle tree splits
  the focused/else last-presentable anchor leaf side-by-side when `w>h` else
  top/bottom, with removal collapsing into the sibling and swap/workspace/
  float/fullscreen preserving/restoring tiling; floating windows use a bounded
  centered 2/3 usable-area rect cascaded 16 px, fullscreen uses the full output
  (suppressing gaps/border), stacking is tiled < floating < fullscreen
  (layer top/overlay still above). Minimal style config from the adapter sets
  `gaps_in`/`gaps_out`/`border_size`/active/inactive solid colors; border rings
  and gap background compose identically in software/GL/nested.
  The authority sends tile-size + `5 6 7 8` tiled-edge (bound v2) + `activated`/
  `fullscreen` xdg_toplevel configures on the existing serial/ack path, tags layers with destination tile + border metadata so the
  software/GL worker clips `min(source,tile)` without snapshot copies, and
  excludes non-current workspaces' layers/snapshots retained in core while
  excluding them from the worker scene, `Hello` restoration and input
  hit-testing (hidden commits complete callbacks immediately and never wake the
  worker, present frames or bump the scene generation). Layout/visibility/
  workspace/focus/commit/remove changes are one atomic core transaction, one
  generation, one `Scene`/`SceneArena` message and one composed frame; admission
  backpressure (`MAX_IN_FLIGHT=64`/`MAX_PENDING_CALLBACKS=128`) defers the whole
  transaction into a single coalesced pending target and retries when budget
  frees without advancing WM/input/configures partially. The xdg-shell subset
  enforces initial configure ack before buffer commit (`unconfigured_buffer`),
  monotonic serial ack consumption (`invalid_serial` for zero/never-sent/
  duplicate/stale), multiple pending configures and destroy-before-ack cleanup.
  Bound shortcuts (`Alt+h/l`, `Alt+Shift+h/l`, `Alt+arrows`,
  `Alt+Shift+arrows`, `Alt+1..9/0`, `Alt+Shift+1..9/0`, `Alt+q`, `Alt+f`,
  `Alt+Return`) are consumed on the authority input path before client
  dispatch; configured Lua native tokens share the same reducer; unbound keys
  keep the M1 physical/focus-gated semantics. `./lab/run test` includes 13
  focused `wm` tests (including the D44
  consumed-key pending-candidate regression and D45 unmap/remap-under-
  saturation/recovery plus reuse/damage counters) and 10 `app_protocol` tests
  (199 passed + 11 ignored total; M1.3 adds 5 `layer_shell` tests and 2 ignored
  `layer_court` tests; M1.4 adds 13 `session_lock` tests, 5 `input_source`
  tests and 4 ignored `lock_court` tests; D49 adds non-blocking quarantine and
  trusted-locker/takeover coverage; D50/§26 adds guest-only seat broker/
  virtual-device kernel input and input-source IPC coverage; D51/§27 adds 6
  `core::presenter` unit tests, 4 `fallback` tests and 6 ignored
  `fallback_court` scenarios; D47 adds 6 multi-window WM bench tests, 14
  bench total); the extended court's new 100,000-recovery
  WM suite (`./lab/run faults-extended --suite wm`, D44) passes
  100,000/100,000 across seven WM courts/four shards (32 sessions, 625.99 s
  test wall, 0 failed invariants; `docs/evidence.md`). D45 (IPC v4) keeps
  scene layer vectors/worker layers in explicit authority bottom→top stacking
  order (WM window order; deterministic ascending `SurfaceKey` unmanaged),
  reuses unchanged layer imports without reimport, and damages only the
  clipped old/new rect union on content-only updates (full recompose on
  order/membership change/`Hello`; identical/covered updates skip publication),
  with `worker_reused_layers`/`worker_last_composed_pixels` counters exposed
  in status; unmap/remap works on the same objects across hidden workspaces,
  worker replacement and transaction saturation. `./lab/run wm-court`
  passes 2/2 with
  two real unmodified `foot` terminals tiled `160×240` (foot rounds its source
  to its cell grid, observed `156×234`), PTY proofs `ab`/`cd`, exact solid
  workspace/hidden-retention oracles, pointer tile hit-testing,
  move/swap/destroy/close re-tiling and idle+active worker-kill recovery with
  byte-exact restored pixels, unchanged connection IDs/PIDs/focus/order and
  post-recovery proofs `ef`/`g`. Opt-in minimal WM only — not a production WM.
  D92 caches the generation-stamped authoritative layout per output/usable area
  and takes clone-free content/locked-retained commit paths (no WM clone, layout
  recomputation, input sync or configure sync when geometry/focus is unchanged;
  visible/hidden commit tests and `wm_layout_recomputes`/`wm_layout_cache_reuses`
  status counters); D93 adds validated startup `--output-size WxH` geometry
  (640×480 and 500×300 tests + explicit invalid/oversize rejection); D94 keys
  map/focus/scene/input/configure/floating/fullscreen/status on the same usable
  area with presentability/zero-area policy and a real panel-exhaustion
  regression; D96 implements atomic fullscreen focus takeover (explicit focus
  transfers fullscreen to the target) and D102 matches pinned Omarchy option-1
  map takeover too (new presentable regular window while fullscreen becomes
  fullscreen+focused in one layout-intent transaction; zero-area never steals);
  runtime transactional
  `output.resize` remains OPEN/not advertised. Measurements and artifact IDs are
  in `docs/decisions.md` D92–D96 and `docs/evidence.md`.
- **M1.3 real layer-shell panel and theme court** (`./lab/run layer-court`,
  `tests/layer_shell.rs`, `tests/layer_court.rs`, `src/core/layer.rs`,
  `src/core/theme.rs`, D46): production authority advertises
  `zwlr_layer_shell_v1` v4 (`background`/`bottom`/`top`/`overlay`,
  `set_layer`, `destroy`, `on_demand`; no v5/popups/IME) and
  `zxdg_output_manager_v1` v3. Minimal layer-shell state/geometry/struts/
  configure-ack/error handling lives in pure `core/layer.rs` plus
  `session/wayland.rs`; explicit stacking integrates into IPC v4
  `LayerMeta.stack`/worker order as background < bottom < regular < top <
  overlay with stable insertion order inside a layer. Positive exclusive
  zones reserve only for normative single-edge anchors, combine by edge max,
  clamp to the configured output (default 320×240), and drive atomic usable-area WM retiling via
  D42 `PendingTarget` (panel changes deferred/coalesced under backpressure).
  The pinned `-m3-layer` image adds real unmodified `waybar 0.16.0-3`
  (`gtk-layer-shell 0.10.1-1`; `yambar` unavailable at snapshot);
  `lab/theme_panel_config.sh` emits deterministic static waybar config/style
  from the pinned Omarchy `themes/tokyo-night/colors.toml` (`#1a1b26`,
  `#a9b1d6`, `#7aa2f7`), and `pikes session --theme PATH` derives the root
  background from the same bounded three-key parser. Scenario 1 checks the
  real 320×24 top panel, exact theme background/accent/foreground pixel
  regions, usable `(0,24,320,216)`, a real foot terminal tiled below, exact
  workspace-2 theme root, idle+active worker kill byte-exact restoration,
  unchanged PIDs/connections, post-recovery input proofs `ef`/`gh` and panel
  click/liveness; scenario 2 byte-checks an independent scalar full-output
  oracle across background/bottom (opposite-id insertion order)/regular/
  top(real panel + opposite-id)/overlay, damage recomposition, workspace
  layer retention, and exclusive/on-demand/none pointer-keyboard routing.
  Both ignored by default; `./lab/run layer-court` 2/2. Non-claims: one real
  panel + one real terminal, headless software only; no GTK/Quickshell shell,
  full Omarchy theme/session, popups/IME/input-method, multi-output/hotplug,
  physical GPU/seat/logind or broad app/Hyprland compatibility (the bounded
  M1.4 lock subset is separate).
- **M1.4 fail-closed secure session locking** (`./lab/run lock-court`,
  `tests/session_lock.rs`, `tests/lock_court.rs`, `src/core/lock.rs`, D48):
  production authority `ext-session-lock-v1` v1 subset
  (`ext_session_lock_manager_v1`/`ext_session_lock_v1`/
  `ext_session_lock_surface_v1`) with pure handshake/state helpers and
  authority-owned `Unlocked`/`Engaging`/`Locked`/`Lost` lock state that
  survives worker replacement. Per-output committed lock-surface evidence plus
  current-worker presented scene-generation ack gates `locked`; before that
  an opaque authority secure blank (solid `[0x00,0x00,0x00,0xFF]`) and
  suppressed ordinary input fail closed. Lock scenes always sit above all
  WM/layer/panel content; ordinary connections remain valid with retained
  hidden scene/layout/workspace/focus state. Input is lock-only with D34
  held-state consistency and clean unlock enter; unlock restores the exact
  normal scene and focus. Client loss/destroy/protocol error without valid
  `unlock_and_destroy` is fail-closed `Lost` (retained lock content or blank,
  no second lock, no input focus; only a new trusted locker completing the
  one-shot authenticated takeover handshake can take over and then unlock);
  `destroy` while locked is `invalid_destroy`, premature `unlock_and_destroy`
  is `invalid_unlock`. Worker fencing on lock grant is non-blocking with bounded
  quarantine, stale/duplicate completion rejection, worker SIGKILL recovery
  at acquisition/locked/client-loss/unlock and bounded saturation coalescing
  are covered by 13 default tests plus the 4-scenario `./lab/run lock-court`
  (real foot/waybar + lock-client process SIGKILL + worker-recovery matrix +
  authenticated takeover/quarantine fence; artifacts `lab/artifacts/lock-court-*`
  with inner `lock-court-*.txt` summaries). Honest limits: no PAM/password
  handling in the authority (delegated to the trusted locker; fixture credential
  file is test-only), no physical input or seatd/logind/libseat/VT switching,
  no production seat manager (the separate §26 guest-only uinput/evdev seat
  fixture is not a production seat manager), one headless software output
  only, no GPU/DRM/physical claim.
- **M1.4 guest-local seat broker and virtual-device kernel input**
  (`./lab/run seat-court`, `src/backend/seat_{broker,client,court}.rs`,
  `tests/input_source.rs`, D50, `docs/contracts.md` §26): a **guest-only**,
  non-default `seat-court` feature fixture inside the disposable QEMU TCG
  guest (no host input/devices/network). A replaceable guest-local seat broker
  creates real virtual keyboard/pointer devices via `/dev/uinput`, opens the
  kernel-created `/dev/input/event*` evdev nodes, normalizes and delivers
  bounded typed events over a private same-uid `input.sock` to the thin
  authority, which owns focus/serials/held state/WM/lock routing and remains
  neutral (no evdev/libinput/udev/DRM tokens in production core/session). The
  guest court proves real kernel-input delivery to a deterministic SHM
  client, stacking/tile routing, fail-closed lock interaction (input reaches
  only the trusted lock client; ordinary proofs unchanged; lock-client SIGKILL
  stays `Lost`), worker-kill recovery with held key/broker restart without
  client reconnect or unlock, broker disconnect/stall isolation, and bounded
  FD/RSS. It is explicitly **not** seatd/logind/libseat/VT switching/DRM-master
  mediation or a production seat manager; the guest client is a deterministic
  SHM fixture, not real foot inside the guest.
- Bounded structured diagnostic journal (`src/core/journal.rs`, contract
  `docs/contracts.md` §18, decision D33): a closed typed event enum records
  redacted recovery/fault/supervision lifecycle metadata (client connect/
  disconnect opaque ids, worker spawn/schedule/failure/retire/refusal, epoch
  transitions, output-establishment failure, restoration start/complete with
  detection/restore durations, stale/duplicate rejection, snapshot budget/
  rejection, IPC rejection, outbound backpressure drops, fault injection/
  release, seat/focus lifecycle and input command kind/outcome only — never
  keycodes/keysyms/buttons/coordinates, pixels, clipboard, credentials, env,
  paths or raw fds) in a fixed preallocated 128-record overwrite-oldest ring
  (record path allocation-free, bounded 64-record snapshot read, explicit
  `journal_dropped`/`journal_total` accounting). A private `ctl.sock` test/control
  hook `journal` returns a bounded ASCII snapshot (32 KiB response cap); control
  connections are nonblocking/incremental with bounded pending count and line
  length, per-iteration accept/service/write budgets, round-robin slot service
  and monotonic idle/lifetime deadlines with bounded reaping, so stalled
  readers, idle sockets or sustained hostile churn cannot monopolize an event-
  loop iteration or block input/presentation (D35). Release isolated
  `journal_ring_record` primitive measured mean 20.1 ns/op p50 20 p99 21
  (`bench-1798212295`). It is **observational metadata only,
  in-memory only (no disk sink)**; there is still no diagnostic process/model/
  proposal path.
- Replaceable software worker (`pikes worker`) over bounded `SOCK_SEQPACKET` +
  `SCM_RIGHTS` IPC with reusable send/recv buffers. Client SHM is validated,
  copied into an authority-owned snapshot at commit (a sealed memfd under the
  default `copy` transport, or a page-aligned slot in a persistent arena under
  `arena`), the client buffer is released immediately, and restores read only
  the authority snapshot — never released/overwritten client memory.
- Recovery evidence: one real client connection survives kills at running,
  recv, after-import, before-completion, after-completion and startup
  boundaries; restored output is verified by exact pixels + header epoch/PID;
  duplicate/stale/superseded completions are rejected; commits during
  restoration are presented after watermark callbacks, removals are
  reconciled, and removal acknowledgements advance the presentation watermark;
  second clients keep progressing; 101 seeded recoveries run on **both copy and
  arena transports** in the fault court with constant FD count and bounded RSS.
  The separately invoked extended court has three independent 100,000-recovery
  suites: the legacy headless default passes **100,000/100,000** across seven
  court and four deterministic shards (32 long-lived sessions, superseded
  headless records `667438e`/`d56f290`/`cfac67b`), the new
  **WM-enabled suite** (`./lab/run faults-extended --suite wm`, D44) passes
  **100,000/100,000** across seven WM courts/four shards (32 sessions,
  625.99 s test wall, 0 failed invariants, 2,164 invalid configure/ack cases,
  42,204 hidden commits/checks, 83,386 workspace switches, 11,106
  pending-window kills), and the separate **integrated suite**
  (`./lab/run faults-extended --suite integrated`, D57) passes
  **100,000/100,000** on the current tree across seven new-path courts/four
  shards (100,000 recoveries, 52 sessions, 389.58 s test wall, 0 forbidden/
  unlocked/mixed frames, 0 failed invariants; deterministic software headless
  SHM fixtures + synthetic input brokers; software-GL `llvmpipe` fallback
  scenarios; software headless only).
- Snapshot transport selection: `--snapshot-transport copy|mapped|arena`
  (default `copy`; worker `--arena-fd` for arena). The arena transport creates
  one authority memfd sized from the snapshot budget (capped at 64 MiB), maps
  it read-only once in the worker, passes `(offset, len)` with zero per-frame
  descriptors, and retires a published slot only after every reader epoch has
  acknowledged a superseding operation that no longer references it or its
  worker process has been reaped (authority worker-scene shadow + explicit
  quarantine). Historical reader epochs are pruned to the current, live-retired
  and queued epochs (`reader_epoch_entries` stays bounded), and queued arena
  references pin their slot/shadow state at enqueue before socket transmission
  (`de5b589`).
- Hostile SHM inputs (oversized geometry, 64 MiB over-budget buffer without
  copying, truncated pool SIGBUS, malformed stride, unsupported format) are
  contained to the offending connection/commit; a good client continues.
- Damage-based incremental composition (`src/backend/software.rs`,
  `src/backend/worker.rs`, `src/backend/gles_worker.rs`): persistent
  `FrameComposer` with the unchanged full-frame `compose_views_into`/`compose_views`
  path as an independent pixel oracle. Layers are kept in the authority's
  explicit bottom→top stacking order (IPC v4 `Scene`/`SceneArena` vectors and
  `LayerMeta.stack`; never sorted by surface id) and overlapping-order output is
  checked against the independent scalar oracle (D45). Unchanged
  `(surface, snapshot, generation, geometry/tile/format)` layers reuse their
  worker import without reimport (arena reuse also requires the same
  offset/len); content-only `Scene`/`Present` updates recompose only the clipped
  union of old/new rects (full recompose on order/membership change, uninitialized
  history or `Hello`; `Presented.stats` counters `worker_full_recomposes`,
  `worker_damage_recomposes`, `worker_skipped_composes`, `worker_reused_layers`,
  `worker_last_composed_pixels` exposed in status). Empty damage or damage fully
  covered by a higher valid opaque Xrgb8888 layer skips composition and output
  write while still updating layer state and acknowledging completion
  (callbacks/releases occur once; output header `seq`/pixels stay unchanged);
  `Remove` completes and reveals only when visible; `Hello`/`HelloArena`
  recovery forces full recomposition including empty background. XRGB row-copy
  forces output alpha `0xFF`; ARGB and malformed layers are never assumed opaque.
  Monolithic and direct benchmark controls use the same damage/occlusion
  semantics and assert oracle parity.
- Bounded outbound backpressure (`src/session/mod.rs`): a nonblocking
  authority→worker send that returns `WouldBlock` queues the message with owned
  descriptors in a FIFO capped at `MAX_OUTBOUND_WORKER_MESSAGES = 256` instead
  of failing the epoch. Bookkeeping (`sent_epochs`, worker shadow, IPC counters)
  applies only on actual socket send; the queue drains each loop and via
  `POLLOUT`, clears on epoch failure/retire/cleanup, and leaves the stall
  deadline unchanged. This fixes epoch restarts when a paused worker's receive
  queue fills at the lab's `net.unix.max_dgram_qlen=10` (~11th send).
- Bounded Docker lab (`lab/`) with a pinned sparse Omarchy v4.6.3 fixture on a
  pinned Arch snapshot, no Python, network disabled for execution, cgroup v2
  limits verified by `doctor`, plus a tiny-budget OOM classification court, a
  split-vs-monolithic benchmark with a pipelined workload court, and a
  separately invoked extended recovery court with deterministic shards,
  duration cap and JSON receipts.
- M2 Step 0 accelerated seam probe and pinned image (`c8b68d2`, **compile-only**):
  the lab image `pikes-lab-omarchy:4.6.3-arch2026-12-20-m2` (190 packages, no
  Python/`llvm-lit`) adds Mesa/GBM, libdrm, seatd/libseat, libglvnd
  EGL/GLES, systemd-libs/libudev and libinput; `./lab/run doctor` verifies
  pkg-config presence/versions for `gbm egl glesv2 libdrm libseat libudev
  libinput`. A non-default `accelerated-seam` feature enables Smithay 0.7.1
  `backend_drm`/`backend_gbm`/`backend_egl`/`backend_session_libseat`/
  `backend_udev`/`renderer_gl` and compiles `src/backend/accelerated_probe.rs`
  (custom `Element + RenderElement<GlesRenderer>` with authority metadata,
  custom `ExportFramebuffer<GbmBuffer>`, worker allocator/exporter/compositor
  aliases, frame/import/DRM/libseat/udev typechecks, compile-time `Send`
  assertions). Observed bounds: `GlesRenderer` and `LibSeatSession` are
  `!Send`/`!Sync`; `DrmDeviceFd` is `Send+Sync`; `DrmDevice` is empirically
  `Send+Sync` in pinned 0.7.1 (not an upstream guarantee); the probe
  element/token and worker aliases are `Send`. No runtime path exists behind
  `accelerated-seam`; always-on `tests/authority_boundary.rs` enforces that
  authority/pure-core sources carry no renderer/DRM/EGL/GBM/seat tokens and
  that the probe is cfg-gated under `src/backend`. `./lab/run seam` runs
  offline feature clippy plus the probe and boundary tests.
- M2 step (a) software-GL worker experiment (`333e6d4`, **non-default feature
  `accelerated-gl`**): a worker-owned `GlesRenderer`/surfaceless EGL context
  (Mesa llvmpipe, no `/dev/dri`/display socket/network) imports the authority's
  sealed-SHM snapshot via `import_memory`, draws a 1x1 exact XRGB background
  plus layers into an offscreen 320×240 target, reads back with
  `copy_framebuffer` (rows top-to-bottom, output alpha forced `0xFF`) and
  writes the existing output file. The authority stays neutral
  (`--presenter software|accelerated|auto`, `worker_presenter=` in status,
  clear error without the feature, authority-boundary tests; now 10 total)
  and shares the software worker's fault helpers/one-shot duplicate/stale
  semantics. D51 adds whole-scene `Scene`/`SceneArena` support and the
  configured theme background to the GL worker for lock/WM/theme pixel parity.
  Feature `tests/accelerated_gl.rs` proves a real-client pixel oracle and
  two-process ownership (output PID == worker PID != authority PID), 101
  seeded recoveries with unchanged connection/callbacks, zero stale/duplicate
  effects and no new authority full-frame copy (76,800 B/frame snapshot),
  restore-during-commit, second-client progress plus disconnect, and
  monolithic-vs-split GL timing. `./lab/run gl-seam` runs feature clippy + GL
  lib oracle + `egl_probe` lib test + boundary + release `accelerated_gl`
  (5 tests; newest `gl-seam-1798256619`: 22 s, peak 533,319,680 B,
  `oom_kill=0`, 101/101 recoveries p50 61 ms). **Software llvmpipe only — no
  hardware acceleration, no scanout, not R2/R3**; ARGB blending is not
  byte-exact tested and GL composition is full-frame (occlusion skip only).
- **Bounded accelerated-to-software presenter fallback** (`./lab/run
  fallback-court`, `tests/fallback.rs`, `tests/fallback_court.rs`, D51/§27):
  `--presenter accelerated` (llvmpipe software-GL) is the preferred presenter
  with automatic one-way fallback to the software SHM worker. Pure
  deterministic policy (`src/core/presenter.rs`, 9 unit tests): immediate
  fallback on first failure before a verified `Running` restoration
  (`startup_failure`), or on 3 consecutive runtime failures without an
  intervening verified restoration (`consecutive_failures`), or on a bounded
  failure-rate budget of 5 failures within a 60 s sliding window held in a
  fixed 8-entry ring (`failure_rate`) even across successful restorations; a
  single accelerated crash recovers on accelerated and resets the streak; no
  flapping/re-promotion; later software failures use the existing bounded
  `MAX_RESTART_ATTEMPTS=4` -> `Degraded` path. The authority switches only
  the worker `--presenter` label through the existing failure/epoch/output/
  `Hello` restoration path, so clients keep their connections/IDs/PIDs, WM/
  layer/panel/theme/focus state, retained snapshots, callbacks/releases and
  fail-closed authority-owned lock state; stale completions remain rejected;
  exact XRGB8888 bytes match between accelerated and software for solid/
  theme/terminal/lock scenes. Closed journal `presenter_fallback`, status
  counters (`presenter_preferred`, `worker_presenter`, `presenter_transitions`,
  `presenter_failures`, `fallback_threshold=3`, `presenter_failures_in_window`,
  `presenter_failure_window_ms=60000`, `presenter_failure_budget=5`,
  `fallback_used`, `fallback_reason` (including `failure_rate`), `fallback_epoch`,
  `fallback_spawns`) and a lab-only (`lab-hooks`) `--test-presenter-fail
  MODE[:KIND][:COUNT]`/ctl hook support the 7-scenario `fallback-court` (real
  foot/waybar: baseline/single-kill/stale, initial and replacement startup
  failures with connected panel+terminal, repeated runtime failures + bounded
  software degradation, locked fallback/unlock/locked software degradation,
  lock-engagement fail-closed convergence, and five restore-crash cycles
  triggering the failure-rate budget with no flap). Honest limits: llvmpipe
  software-GL only (no hardware/DRM/physical/R2/R3), no automatic re-promotion,
  no guest fallback target, and no real Hyprland fallback execution (the P0
  session supervisor below is a separate contract-only path); full 100k/bench NOT RUN
  (bounded 1000/1000 headless+WM shards and 101x2 faults ran).
- **M1.5 native Omarchy adapter and real Quickshell shell slice**
  (`./lab/run omarchy-court`, `tests/omarchy_adapter.rs`,
  `tests/omarchy_court.rs`, `src/omarchy.rs`, `lab/omarchy-slice/shell.qml`,
  D52/§28): image `pikes-lab-omarchy:4.6.3-arch2026-12-20-m1.5-quickshell`
  (358 packages, no Python) adds pinned `quickshell 0.3.2-1` + Qt6 6.12.1
  runtime/QML modules + PAM/polkit libraries. Authority adds bounded
  `title`/`app_id` display labels, `theme_foreground`/`theme_accent` status
  fields, and closed ctl commands `omarchy-state`, `omarchy-workspace N`,
  `omarchy-focus next|prev` (validated, `--wm`+unlocked gated, no arbitrary
  execution). The separate native adapter process is production-neutral (no
  renderer/DRM/EGL/GBM/seat tokens, no process spawn, no unsafe): bounded
  state parse/JSON escape + diff events (`wm/workspace/focus/windows/lock/
  theme/panel`), `--once`/`--watch`/`--workspace`/`--focus`, optional bounded
  event log off by default. The real Quickshell process runs a minimal
  `ShellRoot`/`PanelWindow` slice (namespace `pikes-omarchy-slice`, top, 24 px
  exclusive zone, usable `(0,24,320,216)`) rendering ten workspace blocks,
  focus/lock label and status chip in exact theme colors, parsing adapter
  stdout and switching workspace from QML `MouseArea` -> `execDetached`
  adapter. The 1/1 court runs real Quickshell + adapter + two real unmodified
  `foot 1.29.0-2` terminals (titles `pikes-t1`/`pikes-t2`, app_id
  `pikes.foot`) + lock fixture: Alt+h and adapter focus switch with byte-exact
  panel band equality, adapter workspace 2 + exact root theme, real pointer
  click workspace switch, PTY proofs `cd`/`ab,ef,gh,ij,kl,mn`, idle SIGKILL,
  active `restore_pause`+kill, locked SIGKILL and unlock byte-exact restore
  with unchanged shell/adapter/foot PIDs and connections `1,2,3`
  (`1,2,3,4` locked), truthful locked state with adapter commands rejected,
  FD 21->23, RSS 7528->8012 KiB, elapsed ~1 s (newest
  `omarchy-court-1798258057`). Honest limits: Pikes-authored minimal slice only
  (not fixture `shell/shell.qml`/plugins), no general Hyprland IPC/
  `Quickshell.Hyprland` compatibility (D144 adds only the closed external
  subset §54)/`omarchy-shell` IPC/PAM lock UI/theme assets/live theme apply/portals/idle/
  notifications/Xwayland/multi-output/physical GPU/input; Quickshell emits a
  non-fatal Qt 6.12.0-vs-6.12.1 package warning. (D143 later adds a bounded
  unmodified pinned shell bring-up test — see D143 and §53; D144 later adds
  the separate external closed Hyprland IPC adapter subset and real-shell IPC
  court — see D144 and §54; full shell/plugins/general Hyprland IPC/`hyprctl`/
  menu-item functionality remain not supported.)
  Image `image-1798257119`;
  doctor `doctor-1798257998`; pre-RC default suite is **216 passed + 12
  ignored** in the bounded lab (run with `--features lab-hooks`; production
  `./lab/run build` compiles without hooks); authority boundary 13/13.
- Integrated guest session court (working tree, **non-default feature
  `drm-session-court`**, D36, `docs/contracts.md` §19): joins the existing
  components inside the bounded QEMU TCG guest: a separate real
  `wayland-client 0.31.14` process commits deterministic SHM frames to the
  persistent production authority (`--presenter guest --snapshot-transport
  copy`), which spawns replaceable guest DRM workers through its existing
  worker supervision/IPC; the worker owns VKMS `card0`/master, composes
  committed snapshots into a fresh dumb framebuffer (honest CPU copy), performs
  a scanout atomic commit (the `submit` kill boundary, with CRTC out-fence)
  followed by a scanout+writeback capture commit, and retires the previous
  framebuffer only after `FLIP_COMPLETE`+`VBLANK`+CRTC out-fence+writeback
  out-fence evidence (`RMFB`+`GETFB2 ENOENT`+`DESTROY_DUMB`; closes the D31
  out-fence retirement gap in the direct guest path). A separate oracle process
  owns its `dma_heap/system` mapping, clears it per worker handshake and
  verifies exact 640×480 A/restored-A/B pixels itself (independence limitation
  documented: worker holds a writable dma-buf fd for PRIME import). The
  coordinator holds no DRM fd; it kills the real worker at seeded `idle`,
  `submit`, `after_flip`, `retiring` and `handoff` boundaries plus a second
  client disconnect during paused recovery, asserting unchanged connection
  identity/accepted count, focus/seat and callbacks/releases, restored A exact
  and distinct B exact, stale/duplicate counters, worker evidence ordering and
  retirement gates, bounded journal, FD growth 0 and RSS growth ≤192 KiB.
  Default `./lab/run drm-session-court` PASS (`drm-session-court-1798216851`:
  16 recoveries, 39 verified frames, boundaries
  `after_flip:3,handoff:3,idle:4,retiring:3,submit:3`, guest wall 13 s, serial
  53,042 B); seeded `--seed 20261226` PASS
  (`drm-session-court-1798216866`); four 256-cycle stress runs PASS
  (`1798216274`,`1798216419`,`1798216559`,`1798216703`, 204 submit kills).
  A synthetic VKMS kernel limitation was found (killing a client with a pending
  writeback composer job can fault `vkms_composer_worker` and wedge writeback
  out-fences) and mitigated by splitting scanout from writeback capture, so
  scheduled `submit` kills avoid the writeback-pending window; the worker
  keeps a bounded retry for transient cleanup races. D39's deterministic
  `./lab/run drm-wb-crash` matrix (`drm-wb-crash-1798222698`, 13 fresh TCG
  guests) confirms the distinction: an arbitrary kill/close while a writeback
  job is pending wedges writeback out-fences for that boot without a kernel
  oops in these single-shot runs (scanout still works; a source-fb keeper or
  draining completion avoids it), so the court's writeback-oracle
  verification depends on VKMS writeback health and does not claim
  arbitrary-crash recovery inside that window. D43 validates the bounded
  **guest-test-only source-fb keeper** (`src/backend/drm_session_keeper.rs`,
  internal `pikes drm-session-keeper`): one keeper process owns 4 source
  framebuffers on VKMS across worker epochs, workers compose into its shared
  dma-buf pages and never remove those FBs; it owns no authority/client/input/
  scene state and nothing moves into the production authority/core.
  `drm-wb-crash` now has 18 fixed cases (`drm-wb-crash-1798238642`: 0 oops,
  18 scanout ok, 9 writeback ok/exact, 4/4 asserted-healthy keeper cases
  healthy at after-flip/at-vblank/pending-job/close-fd; the explicit
  writeback-connector-disable commit still wedges and is recorded as an
  honest boundary, not asserted healthy). `./lab/run drm-session-court
  --keeper-pending` kills the real worker at `capture_submit`/
  `capture_after_flip`/`capture_at_vblank` with pending writeback evidence
  (seeds 20261225/20261226: 16/16 recoveries each, 32 exact oracle frames,
  keeper handshakes = epochs, clean release, kernel taint/oops/WARN delta 0,
  FD growth 0). Default court/fault-matrix receipts and behavior are
  unchanged. **Guest-only, synthetic virtual-kernel, not a production DRM
  backend or kernel fix, no seat/logind/VT/lock, no physical scanout, not
  R2/R3; TCG timings are not native.**
- QEMU TCG guest lab and synthetic DRM court (`c18a0aa`, `846f1fe`,
  **non-default feature `drm-court`**, behind `libc 0.2.192`):
  `./lab/run drm-image` is the explicit bounded network phase that caches pinned
  guest artifacts (`linux 7.3.9.arch1-1`, static `busybox 1.36.1-4`,
  deterministic initramfs, kernel config, 10-module closure incl. `uinput.ko`;
  pins and hashes in `lab/guest.lock`); `./lab/run drm-court` runs offline with **no `/dev/kvm`, no
  privileged container, no host devices/GPU/modules and no network** (`-accel
  tcg`, 512 MiB/2 vCPU guest, read-only 9p staging of the current binary + ldd
  closure, serial receipts, timeouts, teardown). Flags `--probe|--court|--mode`,
  `--seed` (default `20261225`), `--count` (32; bound `1..=4096`),
  `--max-seconds` (60; bound `1..=300`); guest timeout 300 s, container
  timeout 360 s.
  Capability qualification (`drm-court-1798205229`): VKMS `card0` supports
  atomic `TEST_ONLY`/commit, page-flip/vblank/sequence, in/out fence, writeback
  exact pixel and PRIME udmabuf/`dma_heap/system`, but **lacks syncobj
  (`EOPNOTSUPP`) and CRC**; virtio-gpu `card1`/`renderD128` supports atomic,
  page-flip/vblank, in/out fence and binary+timeline syncobj (incl. importing
  DRM out-fence), but **cannot PRIME-import udmabuf/dma_heap (`ENODEV`), has no
  writeback or CRC**; cross-driver `virtio_gpu→vkms` PRIME OK,
  `vkms→virtio_gpu` `ENODEV`; vgem absent; future timeline-point export
  `EINVAL`. Dead-epoch kill-during-B buffers are quarantined and then reclaimed
  only after the worker is conclusively reaped and a replacement worker
  acquires DRM master, with forwarded out-fence/writeback-fence evidence
  (fence-signaled → reclaim by evidence; otherwise drop-only owner-death no
  reuse; never rewritten/reused; deferred assertion 0). Exhaustion/fault
  fixtures cover dmabuf/FB/syncobj pool cap refusal, quarantine saturation
  (32 buffers/39,321,600 B, 33rd refused, reuse rejected), bounded fence-wait
  timeout and unsignaled-fence paths, and post-reclamation stale/duplicate
  rejection. The 9-item court (`drm-court-1798207958`, synthetic virtual-kernel,
  guest 21 s, container 23 s, peak 428,367,872 B, `oom_kill=0`) passes: VKMS
  atomic modeset; FB retirement only after flip+vblank+out-fence with retired
  reuse `EINVAL`; out-fence signaled, second nonblock commit `EBUSY`, stale
  token rejected, master-close pending-flip close 23 ms; coordinator holds no
  DRM fds (33 spawns/32 replacements, 6 handoffs reaped); udmabuf+dma_heap via
  `SCM_RIGHTS` → PRIME VKMS scanout with exact writeback oracle, 32 reimports,
  overwrite-after-release exact, quarantine never reused; syncobj/out-fence/
  IN_FENCE ordering; stale/oversized/extra-fd/duplicate rejects
  (`release_by_evidence=96 release_stale=0 reused_quarantined=0`); 32 seeded
  recoveries / 96 verified frames restoring A exact then B exact; 38
  quarantined buffers reclaimed by fence evidence, peak 2 buffers/2,457,600 B,
  deferred 0; pools 16 each; coordinator post-warmup FD growth 0 (bound 48),
  RSS growth 136 KiB (bound 128 MiB); court wall 16,991 ms. Sustained
  `--court --seed 20261225 --count 500 --max-seconds 280`
  (`drm-court-1798207983`): one coordinator, 500/500 recoveries / 1500 verified
  frames (100 per boundary), exact oracle, 600/600 quarantined reclaimed by
  fence evidence, deferred 0, `release_stale=0`, `reused_quarantined=0`, FD
  growth 0, RSS growth 188 KiB, court wall 194,356 ms (guest 197 s, container
  198 s, serial 442,131 B, `oom_kill=0`). Feature-gated `drm-court` modules
  stay under `src/backend/`; `tests/authority_boundary.rs` (7 tests) excludes
  DRM/EGL/GBM/renderer tokens from production core; default tests pass 81 + 1
  ignored (feature lib tests 39), boundary 7/7, faults 101/101, seam/gl-seam
  PASS. **All guest results are SYNTHETIC VIRTUAL-KERNEL evidence; TCG timings
  are not native performance; no physical GPU, real scanout, seat/logind/lock,
  production DRM worker, Wayland client in the guest, or R2/R3.**
- M2(c) guest Smithay DRM stack seam experiment (working tree, **non-default
  feature `drm-smithay-seam`**, D31): `src/backend/drm_smithay_seam.rs` implements
  a guest coordinator (no DRM fds/master) plus replaceable workers owning DRM
  master, `GbmDevice`/`EGLDisplay`/`GlesRenderer` and `DrmCompositor`. A
  guest-only `GuestSession` opens DRM directly and acquires master via Smithay
  `acquire_master_lock` (no libseat/logind/VT; production `LibSeatSession` is a
  distinct, unverified path). Candidate order `renderD128 → card1 → card0`:
  `renderD128` constructs GBM/EGL but GBM buffer allocation fails `EACCES`
  (`errno=13`, recorded `UNSUPPORTED`); `card1` (virtio-gpu primary) succeeds
  with GBM `SCANOUT|RENDERING` allocation OK. `DrmCompositor` uses
  `GbmAllocator<DrmDeviceFd>`, `cursor_gbm=None`, `[Xrgb8888]`,
  `renderer_formats=80`, and a custom `SeamExporter`
  (`ExportFramebuffer<GbmBuffer>`: `PRIME_FD_TO_HANDLE` + `ADDFB2` on VKMS;
  stock `GbmFramebufferExporter` is same-node only). Two atomic commits
  (`render_frame`/`queue_frame`/`frame_submitted`) with vblank via
  `DrmDeviceNotifier` are captured by the VKMS writeback connector (fb read via
  `GETCRTC` only as oracle helper) into a coordinator-owned `dma_heap/system`
  target: full-frame XRGB8888 exact 307,200 pixels for A `0x51a7` and B
  `0x51a8`. One kill/reacquire cycle: epoch-1 pid 100 `SIGKILL` (detect ~25 ms),
  epoch-2 pid 111 reacquires master and verifies B exact; coordinator survives
  with no DRM fd/master. Same-device GBM dma-buf import works and coordinator
  dma-buf survives worker death, but foreign `dma_heap/system` import through
  `GlesRenderer` fails (`Failed to convert between dmabuf and EGLImage`).
  Smithay 0.7.1 `DrmEvent` exposes vblank only (no out-fence API; VKMS
  `syncobj_cap=0`); compile assertions `GlesRenderer !Send/!Sync`,
  `DrmDeviceFd`/`DrmDevice Send+Sync`, `LibSeatSession !Send`. Latest
  `./lab/run drm-smithay-seam` PASS (`drm-smithay-seam-1798209206`, synthetic,
  `ok=48 unsupported=2 failed=0`, court wall 5,581 ms, guest 9 s, container
  12 s, serial 11,596 B, peak 1,063,137,280 B, `oom_kill=0`); immutable guest
  image/`lab/guest.lock` unchanged (Mesa runtime staged via 9p + disposable
  guest symlinks). **Guest-only experiment, not a production backend, not
  promoted; no physical GPU/R2/R3.**
- M2 pre-work EGL/software capability probe (working tree, **non-default
  feature `accelerated-gl`**): `src/backend/egl_probe.rs` + `pikes egl-caps` +
  `./lab/run egl-caps` (read-only, network none) initialize the existing
  surfaceless EGL/GlesRenderer path and report capabilities/device nodes. In
  the default no-device lab (`egl-caps-1798202052`): EGL 1.5 Mesa/llvmpipe
  (`OpenGL ES 3.2 Mesa 26.3.2-arch1.1`); DMA-BUF **import** extensions and
  formats advertised (114 texture/80 render; ARGB8888/XRGB8888 Linear present);
  `EGL_KHR_fence_sync` present (create ok, `native=no`);
  **`EGL_MESA_image_dma_buf_export` and `EGL_ANDROID_native_fence_sync`
  absent**, so DMA-BUF export is not attempted; only one `0:software=true`
  EGLDevice without `EGL_EXT_device_drm`; `/dev/dri`, `/dev/udmabuf`,
  `/dev/dma_heap` absent, no DRM/syncobj nodes; render/card open fails ENOENT
  and GBM device creation was not attempted. **Exact fact:** llvmpipe
  surfaceless EGL cannot export a real dma-buf fd in the default lab. Probe
  only — no DMA-BUF/explicit-sync protocol and no hardware claim;
  `docs/m2-hardware-plan.md` lists the BLOCKED stages and authorization needed.

## What is not implemented or proven

- M2 Step 0 is compile-only. M2 step (a) adds only a nested software-GL
  (llvmpipe/surfaceless EGL) worker contract experiment: still no hardware
  acceleration, GPU/DRM/KMS/VKMS presentation or scanout, physical output,
  device-loss/fence behavior, DMA-BUF, seat/master reacquisition or R2/R3
  recovery claim. ARGB8888 blending is not covered by the byte-exact oracle
  (fixture XRGB8888), GL composition is full-frame (occlusion skip preserved),
  and split software-GL is slower (303.34 vs 263.79 µs/frame) and higher
  latency (p50 190.56 vs 146.16 µs) than its monolithic control. Feature test
  binaries link only `libc`/`libgcc_s`/`ld-linux` (EGL is `dlopen`ed at runtime
  by Smithay). The working-tree EGL probe is read-only capability reporting,
  not an accelerated backend.
- **M2(b) DMA-BUF/explicit sync, M2(c) atomic DRM/KMS/VKMS and Hardware court
  are BLOCKED and NOT IMPLEMENTED for production/physical** (see
  `docs/m2-hardware-plan.md`): no `EGL_MESA_image_dma_buf_export` on llvmpipe;
  no `/dev/dri`, `/dev/udmabuf`, `/dev/dma_heap` or syncobj/native-fence device
  nodes in the host lab; no DRM master/seat, private logind/libseat manager or
  privileged VKMS module loading; no authorized render-node/physical-hardware
  environment. The QEMU TCG guest lab executes synthetic VKMS/virtio-gpu
  qualification, the 9-item raw-ioctl recovery court and the bounded Smithay
  `drm-smithay-seam` experiment (`DrmDevice`/`GbmDevice`/`EGLDisplay`/
  `GlesRenderer`/`DrmCompositor`, exact VKMS writeback, one kill/reacquire), but
  it still uses no `LibSeatSession`/logind seat, no VT pause/resume, no
  production out-fence reporting (Smithay `DrmEvent` has none; the guest direct
  worker closes the gap only for its raw-ioctl path), no generic foreign
  DMA-BUF `GlesRenderer` import, no protocol integration, no real physical
  scanout, and no production DRM worker. The integrated guest session court
  does put a real Wayland client, the production authority and a replaceable
  guest DRM worker together inside the guest, but with CPU dumb-buffer
  composition and a synthetic VKMS kernel; VKMS/virtio-gpu results are
  synthetic/virtual-kernel only and never satisfy the Hardware court or
  R2/R3.
- No hardware/nested accelerated DRM/GPU presentation (only the non-default
  software-GL experiment and its llvmpipe-to-software fallback; no automatic
  re-promotion to accelerated), DMA-BUF import/leases,
  fences, direct scanout, presentation-time, fractional scale or multi-output.
- No **physical** seat, keyboard/pointer input, hotplug, touch/tablet,
  relative-pointer, grabs, key repeat timers, full XKB layout/compose database,
  cursor rendering, DnD, clipboard history/sync/AI/manager, continuous
  screenshot service, GPU-backed capture or authority image encoder, SSD
  titlebar/widget toolkit, layer-shell popups beyond the D138 `get_popup`
  subset or full layer-shell;
  minimal xdg popups/subsurfaces/window geometry and minimal server-side
  border-ring decoration (D109–D116, D122), layer-shell `get_popup` popups
  (D138/§48), lean clipboard/primary
  selection fd mediation with per-client data-control visibility/offer
  exhaustion recovery (D121/D124–D128) and the explicit authorized on-demand
  per-window capture agent primitive (D129) are implemented and tested,
  including real pinned `wl-clipboard 2.3.0` utilities in isolated Pikes
  container/guest sessions; the stock Omarchy clipboard plugin/Quickshell
  shell remains untested. M1.1 advertises a static basic-US
  keymap subset; M1.3 adds the minimal layer-shell panel subset and D138 the
  layer-rooted popup subset, three-
  color theme/root background and static waybar adapter. Real applications
  tested are unmodified `foot`, `waybar`, (D133, software-headless
  fixed-size fixtures) GTK3 3.24.52 + Qt6 6.12.1 clients, and (D134, optional
  pinned layer, software-headless fixed local file page) unmodified Chromium
  159.0.8154.112, so no broad app/browser compatibility is claimed. The M1
  `wl_seat` v5 is synthetic/headless
  only, with a minimal deterministic focus policy and private-control-socket
  test injection; it does not claim evdev/libinput/udev/logind/seatd,
  login/session integration, or nested/physical presentation. M1.4 adds only
  the bounded fail-closed session-lock subset and the separate §26 guest-only
  uinput/evdev seat fixture (D50); authentication/PAM UI, physical input,
  seatd/logind/libseat/VT switching, production seat management and DRM-master
  mediation remain unimplemented.
- **No broad window management**: M1.2 `--wm` is an opt-in minimal keyboard
  tiling/focus/workspace layer (10 workspaces, deterministic dwindle tiling,
  minimal closed gaps/focus border config, deterministic
  bounded per-window float/fullscreen/directional focus/close, default Alt
  table replaced entirely by any validated configured table, atomic follow
  move-to-workspace, D94 usable-area focus geometry, D96 fullscreen focus
  takeover). The external real-Lua adapter can install a validated subset of
  Omarchy keybinding records (44 native actions + 58 opaque external-command
  aliases from the pinned config) plus closed style config atomically into the authority, with bounded
  trusted read `io.popen` probes preserving real exit/signal/timeout status vs
  discovery denial; there is no general Hyprland
  config parser, full bind syntax/
  mousebinds/options, arbitrary layouts, per-side gaps/gradients/decoration,
  tags/special workspaces, multi-output/hotplug, layer-shell subsurfaces/
  full layer-shell/IME (the bounded `get_popup` popup subset is D138/§48),
  window rules, focus/urgency stacks or Hyprland/Quickshell compatibility. WM
  regular tiles remain non-overlapping; explicit overlapping layer stacking is
  now exercised by M1.3 real waybar +
  deterministic layer clients and verified against the independent scalar
  oracle. The default session mode remains unmanaged stacked toplevels.
- No session-lock beyond the bounded M1.4 fail-closed subset (no PAM/
  credential handling in the authority—delegated to the trusted locker—no
  physical input, seatd/logind/libseat/VT switching, or production seat
  manager; the §26 guest-only uinput/evdev seat fixture is not a production
  seat manager or host/physical device); no idle, portals/screen-sharing or
  Xwayland; no continuous screenshot capture service (only the explicit
  bounded authorized per-window `capture` agent primitive, D129).
- No full Omarchy shell/Hyprland integration and **no real Hyprland
  execution as a Pikes/Omarchy session**: M1.5 provides the bounded native
  adapter subset (`omarchy-state`/workspace/focus) and the Pikes-authored
  minimal QML slice in real Quickshell 0.3.2; D141 adds test-only
  capture-driven Chromium and real GTK3 + gtk-layer-shell layer-bar oracles
  (`docs/contracts.md` §51). D143 adds a bounded test-only bring-up of the
  actual unmodified pinned `/usr/share/omarchy/shell` tree at software-headless
  320x240 (D143 scope: four startup layers/usable `0,26,320,214`, `qs ipc`
  ping ok, 44 plugins, `omarchy.bar` enabled+active, `omarchy.menu` overlay
  layer `1:10` scene stack 4 kind overlay/output hash change, hide/reopen,
  worker SIGKILL recovery epoch 1→2 byte-exact `diff_pixels=0` with shell
  PID/connections unchanged; `omarchy-court-1798483632` PASS 2/2; explicit D143
  gaps: `HYPRLAND_INSTANCE_SIGNATURE` unset/`hyprctl` absent so
  `Quickshell.Hyprland` monitors/workspaces/toplevels/active-window, dock,
  global shortcuts, dispatch and `hyprctl` commands NOT RUN). D144 adds the
  separate external closed Hyprland IPC adapter `pikes-compat-hypr` (additive
  `omarchy-state` fields + typed window commands; §54) and a real-shell IPC
  court (`omarchy-court-1798487378` PASS 3/0, 25.74 s, peak 290,684,928 B,
  oom 0): signature `pikes-hypr-court`, 5 settled base layers/usable
  `0,26,320,214` including dock `omarchy-dock`/notifications panel Overlay,
  `Quickshell.Hyprland` connected (`warn_hyprland_instance_signature_unset=0`/
  `warn_hyprland_ipc_errors=0`), workspace/window/lock/menu/worker-recovery
  with unchanged shell/adapter PIDs/active connection ids and byte-exact
  output `diff_pixels=0` (commits 86→101/scene_generation 95→110 advanced and
  accepted connections 45→47 due transient shell connections). Remaining gaps:
  `bar_pointer_click=NOT_RUN`; no `hyprctl` binary/commands; no ToplevelManager/
  foreign-toplevel/`hyprland_toplevel_mapping_v1`/`hyprland_focus_grab_v1`/
  `hyprland_global_shortcuts_v1` protocols; no `startup-cover.sock`;
  `omarchy-shell` CLI not used because pinned image lacks `socat` (direct
  `qs ipc`); no DBus/PipeWire/NetworkManager/UPower/PAM/polkit/network/audio/
  tray, no `python3`/agent collectors; menu overlay layer/scene/output
  observed but full menu item functionality and synthetic keyboard input NOT
  verified/run; D82–D84 add only the
  external real-Lua 5.5.1 keybinding/config-load vertical slice (102 validated
  records, 150 explicit skips; no window-rule/monitor/animation/gesture/
  autostart/callback semantics, no `hyprctl`/IPC/Quickshell translation); the P0 session supervisor
  is a separate contract-only path (fresh-auth startup fallback only, reauth
  after session start, non-destructive probes, proven process retirement)
  tested with a POSIX sh fixture (no Hyprland launch into the supervisor, no
  full Hyprland compatibility/emulator, no login/PAM implementation, no
  host/login changes; the separate D68 differential court runs the real pinned
  Hyprland 0.57.2 reference only inside the bounded synthetic QEMU TCG guest);
  the plugin host/registry, `omarchy-shell` Unix-socket IPC
  (`applyTheme`/bar widgets/plugin targets; direct `qs ipc` bring-up used by
  D143/D144), general `Quickshell.Hyprland`/Hyprland IPC/`hyprctl`/Lua dispatch
  compatibility (D144 serves only the closed subset in §54: `j/status`/
  `j/monitors`/`j/workspaces`/`j/clients`, closed dispatch mapping, bounded
  `.socket2.sock` events; `Quickshell.Hyprland` connected in the real-shell
  court), lock plugin/PAM UI, theme `shell.toml`/assets/live apply, portals,
  idle, notifications, tray, stock clipboard plugin execution, IME,
  Xwayland, multi-output/fractional scaling and physical GPU/DRM/input/seatd/
  logind/VT remain unimplemented (lean clipboard/primary selection mediation
  D121/D124–D128 is tested separately with deterministic clients and real
  pinned `wl-clipboard 2.3.0` in isolated container/guest sessions; no
  history/sync/AI or DnD; explicit authorized per-window capture D129 is a
  bounded agent primitive, not a shell feature or continuous service). The fixture is sparse and upstream tests rely on Python/Node;
  gate G4 remains open.
- No diagnostic/model process, model/inference runtime, optional Propose/
  proposal engine or general Propose/Validate/Apply config transaction
  framework (`docs/control-plane.md`). Implemented today: read-only Observe/
  Diagnose (`status`, `omarchy-state`, redacted `journal`, canonical-schema
  `diagnose`/`--schema`, schema-consuming external lab export fixture) and the
  P1 local control protocol v5 slice (six frozen
  `capabilities`/`inspect`/`events`/`validate`/`apply`/`rollback` operations
  plus explicit authorized `capture` §42 and target-bound `input` §43 agent
  primitives) with eight closed shared-vocabulary actions (seven reversible +
  irreversible close) and a
  bounded in-memory transaction/rollback history. The bounded journal remains
  in-memory observational metadata only (no durable incident history, no real
  system-journal integration, no TSDB, no network/LLM integration); additional
  actions, config/presenter/policy mutations, agent proposal engine and
  model integration remain unimplemented/open.
- Actual Omarchy shell/plugin preservation, Xwayland, real Hyprland fallback
  integration (a real pinned 0.57.2 reference now executes only in the
  bounded synthetic QEMU TCG guest, D68), production PAM/seat/logind,
  physical GPU/DRM/scanout, multi-output, stock clipboard plugin/Quickshell
  shell clipboard workflow and IME transfer remain open gates (real pinned
  `wl-clipboard 2.3.0` utility transfer is proven only in isolated Pikes
  sessions); the version-pinned included/excluded
  surface tables and current evidence mapping are in
  `docs/compatibility-profile.md`.
- Against an **equivalent monolithic Wayland baseline** (real client + same
  authority/protocol/snapshot copy/composition/output, in-process presentation
  with memory snapshots), fresh paired release runs (bounded 2-CPU software SHM
  headless lab; not GPU/DRM evidence; 3 baseline samples `bench-1798218799/809/813`
  and 5 optimized samples `bench-1798218819/829/832/834/837`) reduced absolute
  CPU on every path: direct 19.60→**14.48**, monolithic 42.85→**33.68**, split
  copy 63.31→**53.11**, mapped 78.98→**68.38**, split arena 50.98→**39.06**
  µs/frame (medians; see §Performance and D37). The original **absolute** 5%
  figure (~46.47 µs/frame) is met by arena's absolute CPU, and monolithic is
  below the 35.41 µs stretch target, but the **relative** 5% split CPU budget
  remains **FAIL** (arena median +17.4%, range 13.3–17.9%): the serial
  single-buffer client alone pays ~2.9 µs/frame extra for the separate
  release-before-completion flush/wakeup, exceeding the ~1.68 µs 5% allowance
  at the optimized baseline, and server split-only delta is ~2.4 µs/frame. The
  shared-memory IPC ring remains **NOT INTRODUCED**; copy remains default and
  mapped remains negative. All paths still copy 76,800 snapshot bytes per
  frame. See `docs/evidence.md`, `docs/m2-hardware-plan.md` and
  D12/D16/D17/D19/D20/D21/D22/D23/D24/D25/D26/D27/D37 in `docs/decisions.md`.

## Performance and workloads

**Latest fresh paired sample (D47, release, bounded 2-CPU software SHM
headless lab, 320×240 output; not GPU/DRM evidence):** five back-to-back
paired `./lab/run bench` samples (`bench-1798248062/072/079/087/095`, 14/14
tests each) report medians: single-surface direct **14.00**, monolithic
**32.30** (32.00–33.31), split copy **53.47** (51.34–54.23), mapped **69.61**,
arena **39.35** µs/frame (39.28–40.60; +22.9% median overhead vs monolithic,
range 18.1–25.7%). The prior single-surface ~39 µs arena result is preserved
within noise (39.06 D37/f65e482, 38.64 D45; the later 42.67/34.32 ledger
sample is not reproduced; `split_cpu_budget_5pct` remains informational
FAIL). New multi-window WM/transaction court (`workload9`–`workload14`, six
paired tests against an equivalent in-process monolithic control with
equivalent reuse/damage/skip logic): CPU/frame medians mono/arena/copy —
two-window single updater **37.73/40.98/61.90** (arena +8.4%, 1.69×
throughput; copy +67.0%, 0.97×); three-window all updaters
**29.52/32.23/50.80** (+9.8%, 1.74×; +75.8%, 0.92×); focus/swap/workspace
interleaved (600 commits + 30 transactions) **34.04/36.12/54.45** (+5.0%,
1.17×; +55.7%, 0.71×); sparse 40×30 updater **13.35/17.79/22.74** (+32.6%,
1.64×; +70.3%, 1.16×); hidden-workspace animation (zero output frames/IPC)
**26.47/25.75/37.08** (−1.9%, 0.99×; +40.3%, 0.62×); static three-window idle
**0 CPU/0 ctx** all modes. All modes matched exact output/snapshot/worker-
stat/hidden/WM-counter parity and oracle pixels; damage workloads used
zero full recomposes and tile-only composed pixels. Full definitions, ranges,
sd, ctx/minflt/RSS/FD tables and non-claims are in `docs/evidence.md` (D47)
and `docs/contracts.md` §24; `docs/decisions.md` D47 records methodology and
coalesced/deferred non-pairing. Coalesced/deferred under backpressure is
covered functionally by `tests/wm.rs` / `faults-extended --suite wm`, not
timed here. The D37 history below is retained as prior optimized 5-sample
context, not the current tree's numbers:

Fresh back-to-back release runs (bounded 2-CPU software SHM headless lab,
1×160×120 fixture over 320×240; **not GPU/DRM evidence**; baseline 3 samples
`bench-1798218799/809/813`, optimized 5 samples
`bench-1798218819/829/832/834/837`) report medians (ranges): direct
19.60→**14.48** µs/frame; monolithic 42.85→**33.68** (32.83–34.49; client 15.24
+ server 18.44); split copy 63.31→**53.11** (52.23–54.11; +56.0% relative,
`+47.7%→+57.7%`); split mapped 78.98→**68.38** (66.70–69.14; +103.2%); split
arena 50.98→**39.06** (38.69–39.53; **+17.4%**, range 13.3–17.9%; client 18.10
+ authority 11.78 + worker 9.16; `minflt=0`, `ipc_fds=0`,
`arena_allocations=5200`, `arena_retiring_slots=0`). The original absolute 5%
figure (~46.47 µs/frame) is met by absolute CPU, but relative
`split_cpu_budget_5pct` remains **FAIL** (see D37 and the floor analysis below).
Workload rows below are optimized medians over the same 5 runs:

| Workload (optimized release medians) | Mode | Throughput | CPU µs/frame (client + server/authority+worker) | p50/p99 µs | Volume/nonvol ctx/frame |
|---|---|---:|---|---:|---|
| 2 clients ×4 buffers, 1000 frames/client, warm 8 | monolithic control | 64,738.8 fps | 25.60 (12.55 + 12.94) | 70.6/115.8 | 0.227/0.001 |
| 2 clients ×4 buffers, 1000 frames/client, warm 8 | split arena | 77,233.9 fps (**1.19×**) | 29.53 (12.94 + 16.59) | 67.2/113.6 | 1.589/0.001 |
| 1 client ×4 buffers, 2000 frames, warm 8 | monolithic control | 50,331.4 fps | 28.54 (12.50 + 16.04) | 53.5/77.7 | 0.251/0.003 |
| 1 client ×4 buffers, 2000 frames, warm 8 | split arena | 73,083.5 fps (**1.43×**) | 33.19 (13.63 + 19.69) | 44.7/81.4 | 1.940/0.003 |
| Occluded hidden bottom, 2 clients, 1500 frames, static opaque top | monolithic control | 72,920.0 fps | 22.64 (13.50 + 9.14) | 28.1/49.2 | 0.994/0.001 |
| Occluded hidden bottom, 2 clients, 1500 frames, static opaque top | split arena | 73,731.1 fps (**0.99×**) | 25.41 (13.55 + 11.86) | 28.4/55.9 | 1.990/0.001 |
| Static desktop idle, 400 ms | both | — | server/worker CPU 0 ns (0.0 µs/s) | — | 0/0 |

- **Workload interpretation:** shared-path optimizations lowered absolute CPU
  for both modes, so the pipelined parallelism advantage narrowed to 1.19×
  (workload2) and 1.43× (workload3) with total split CPU/frame still higher;
  occluded hidden updates are now ~parity (0.99×) and still preserve output
  header `seq`/pixels, callbacks/releases exactly once, connection IDs and
  `arena_retiring_slots=0`; idle CPU is zero on both; monolithic has no
  recovery. Concurrent recovery (split arena; monolithic `recovery=N/A`) ran
  2 clients ×4 buffers, epoch 1→2, workers_spawned 1→2, detect 25 µs,
  detect→running 504 µs, kill→verified output 0.6 ms, accepted connections 2
  (IDs 1,2), stale/duplicates 0, final pixels oracle-verified.
- **Composition/publication microbenchmarks (optimized medians/ranges):**
  release, 20,000 ops: full compose **5.36** (5.20–5.73) vs baseline 19.55;
  damage compose **1.31** (1.30–1.46) vs 5.63; write_frame **4.85** (4.67–6.28)
  vs 5.62; damage_plus_write **6.17** (6.07–6.71) vs 11.49 µs/op. Output
  publication is full-frame for every visible update (no partial path).
- **Backpressure:** saturation test (copy and arena), 80 attempts with
  `MAX_IN_FLIGHT=64`, paused worker (`recv_pause`, stall 5 s, retire grace 3 s):
  accepted 64, rejected 16, max in-flight 64, `workers_spawned` 2→2 with no
  worker restart; copy FDs 12→75 peak→12 (worker 5→6→5), authority RSS
  3,728→4,004 KiB, drain 2.1 ms; arena FDs 12/12/12 and 5/5/5, RSS
  4,004→9,220 KiB, drain 1.6 ms, `arena_free_bytes=67,031,040`; final output
  verified. Without the outbound queue this scenario restarted the worker; the
  queue kept the epoch intact. Lab finding: `net.unix.max_dgram_qlen=10` fills
  the receive queue around the 11th authority send. Queue is FIFO ≤256
  messages with owned descriptors, bookkeeping only on actual send, drained
  each loop and via `POLLOUT`, cleared on epoch failure/retire/cleanup; stall
  deadline unchanged.
- **Isolated primitives:** release, 100,000 iterations (mean ns/op; not
  end-to-end frame latency): `session_core_commit_running` 57.3,
  `session_core_worker_presented_running` 49.4,
  `ipc_encode_message_into_present` 22.3, `ipc_decode_message_present` 29.4,
  `arena_slot_allocator_alloc` 37.6, `arena_slot_allocator_free` 37.6,
  `damage_rect_union_clip` 23.0, `journal_ring_record` 20.1.
- **Budget floor (measured):** at the optimized 33.68 µs monolithic baseline
the 5% allowance is ~1.68 µs/frame. The serial single-buffer client alone
pays ~2.86 µs/frame extra (18.10 vs 15.24) for the separate
release-before-completion flush/wakeup, and server split-only delta is ~2.44
µs/frame (20.88 vs 18.44: IPC send/recv, completion round-trip, extra flush and
shadow bookkeeping). Even a zero-cost server transport cannot meet 5% on this
serial workload without changing client release/callback batching, which was
rejected because it harms real single-buffer pipelining and fault-court
progress expectations; the shared-memory IPC ring stays **NOT INTRODUCED**.
- **Suite status (fresh verification for D51):** `./lab/run doctor` PASS
  (`doctor-1798256564`); `./lab/run test` passes **199 passed + 11 ignored**
  (84 lib incl. 6 new presenter unit tests, 10 `app_protocol`, 10
  `authority_boundary`, 14 bench, **4 new `fallback`**, 1 faults, 8 hostile,
  7 input, 5 `input_source`, 22 integration, 4 journal, 5 `layer_shell`,
  13 `session_lock`, 12 wm; 23 s, peak 74,756,096 B, `oom_kill=0`, artifact
  `test-1798256575`); ignored 2 `app_terminal`, 1 `faults_extended`, 2
  `layer_court`, 4 `lock_court`, 2 `wm_court`. `./lab/run fmt-fix`, `fmt`,
  `clippy` pass (`fmt-fix-1798256565`, `fmt-1798256566`, `clippy-1798256567`);
  feature `accelerated-gl` clippy + GL/egl/boundary/accelerated tests pass in
  `gl-seam` (`gl-seam-1798256619`, 101/101 recoveries, 22 s, peak
  533,319,680 B) and `seam` (`seam-1798256641`). `./lab/run faults` passes
  101/101 copy + 101/101 arena (`faults-1798256598`). New `./lab/run
  fallback-court` passes **6/6** (`fallback-court-1798256614`, 5 s, peak
  247,259,136 B); `app-court` 2/2 (`app-court-1798256653`), `wm-court` 2/2
  (`wm-court-1798256654`), `layer-court` 2/2 (`layer-court-1798256655`),
  `lock-court` 4/4 (`lock-court-1798256656`). Bounded extended smokes pass
  **1000/1000** headless debug (`faults-extended-1798256664`) and **1000/1000**
  WM debug (`faults-extended-1798256674`); the full 100,000/100,000 campaign
  is **NOT RUN** after the supervisor state-machine change (separate gate).
  Short guest synthetic `drm-session-court --count 2` passes
  `./lab/run drm-session-court --count 2` passes
  (`drm-session-court-1798256695`, QEMU TCG/VKMS only, not physical).
  `./lab/run bench` is NOT RUN (steady-state hot path unchanged). A
  **shared-memory IPC ring is NOT INTRODUCED**; copy remains the default
  transport and no hardware acceleration/GPU/DRM/physical/scanout evidence is
  claimed.
- **Suite status (fresh verification for M1.5):** `./lab/run image` built
  `pikes-lab-omarchy:4.6.3-arch2026-12-20-m1.5-quickshell` id
  `sha256:6d8af236…` (358 packages, `packages_sha256 6211d54d…`, no python;
  `image-1798257119`); `./lab/run doctor` PASS (`doctor-1798257998`);
  `fmt-fix`/`fmt`/`clippy` PASS (`fmt-fix-1798257998`, `fmt-1798257999`,
  `clippy-1798258000`); `./lab/run test` passes **208 passed + 12 ignored**
  (89 lib incl. 5 adapter unit tests, 11 authority_boundary incl. adapter
  neutrality/no-exec check, 3 new `omarchy_adapter`, existing app/WM/layer/
  lock/fallback/hostile/etc.; 23 s, peak 76,451,840 B, `oom_kill=0`;
  `test-1798258023`). `./lab/run faults` passes **101/101 copy + 101/101
  arena** (`faults-1798258051`); `app-court` 2/2
  (`app-court-1798258053`), `wm-court` 2/2 (`wm-court-1798258054`),
  `layer-court` 2/2 (`layer-court-1798258055`), `lock-court` 4/4
  (`lock-court-1798258055`), `fallback-court` 6/6
  (`fallback-court-1798258058`), new `omarchy-court` **1/1 PASS**
  (`omarchy-court-1798258057`, ~1 s, 968 ms inner, real Quickshell 0.3.2 +
  adapter + two real foot + lock fixture). Bounded extended smokes pass
  **1000/1000** headless debug (`faults-extended-1798258061`, 9,732 ms) and
  **1000/1000** WM debug (`faults-extended-1798258071`, 12,494 ms); short
  synthetic guest `drm-session-court --count 2 --max-seconds 60` PASS
  (`drm-session-court-1798258084`, QEMU TCG/VKMS only, not physical).
  `seam`/`gl-seam` NOT RUN (shared composer/worker code unchanged); full
  100,000 recovery campaigns and `bench` NOT RUN (recovery state machines and
  steady-state hot path unchanged; bounded smokes/courts cover the diff).

## Pre-RC hardening status (D53–D55)

- **Input-source trust/replacement:** `input.sock` is default fail-closed;
  startup `--trusted-input-source PATH` entries (≤8) authorize broker
  executables by peer uid + `/proc/<pid>/exe` checked at accept and re-checked
  at hello completion. New connections wait in bounded pending handshake slots
  (2, 2 s timeout) and never displace the active source; only identity + valid
  `hello` swaps atomically after releasing old held physical state (D34).
  `tests/input_source.rs` 7/7 covers fail-closed policy, untrusted same-uid
  executable rejection, stalled/malformed/partial pending, bounded slots and
  valid replacement with held-key release; documented TOCTOU limits remain.
- **Production hook compile-out:** non-default `lab-hooks` feature gates all
  synthetic input and fault-injection commands/flags (ctl `synthetic-*`,
  `arm-fault`, `arm-output-fault`, `release-fault`, `test-presenter-fail`;
  session/worker test flags and worker fault points). Default `./lab/run
  build` and clippy compile without hooks; lab test/court commands enable the
  features they need. `./lab/run footprint` confirms the default release binary
  lacks distinctive hook strings and rejects hook flags/ctl commands.
- **Presenter failure-rate budget:** in addition to startup-immediate and
  3-consecutive rules, 5 failures within a 60 s sliding window (fixed 8-entry
  ring; monotonic timestamps supplied only on failure transitions) trigger
  one-way `failure_rate` fallback across successful restorations; isolated slow
  failures stay accelerated. `fallback-court` 7/7 includes five restore-crash
  cycles (336 ms) with connection continuity and no flap.
- **Module/budget/footprint:** `src/session/mod.rs` 9065 -> 6719 lines with
  extracted `control/status/input_source/trust/lock_auth/hooks/in_process/
  snapshot` modules; budgets and line map in `docs/architecture-budget.md`.
  Fresh `./lab/run footprint` (`footprint-1798289443`): default release
  (`debug = 1`) **26,236,808 bytes** unstripped vs **2,395,000 bytes** stripped
  deployment copy; `ldd` only `libgcc_s`/`libc`/`ld-linux`; 64 normal / 70
  all-edge unique crates; ready/no-client authority RSS 4124 KiB. Fresh
  bounded-lab validation: doctor PASS; fmt/clippy (default, `lab-hooks`,
  `lock-fixture`)/build PASS; test **216 passed + 12 ignored** (with
  `--features lab-hooks`); faults 101/101 copy+arena; app/wm/layer 2/2 each;
  lock 4/4; fallback 7/7; omarchy 1/1; seam 13/13; gl-seam 5/5 (101/101
  recoveries); bounded headless+WM extended smokes 1000/1000 each; short
  synthetic guest drm-session-court 2/2 and seat-court PASS. `bench` and full
  100k campaigns NOT RUN (reasons in `docs/evidence.md`). Honest non-claims
  unchanged: no production PAM/login, no physical input/seatd/logind/VT or
  production seat manager, no GPU/DRM/physical scanout, no real Hyprland
  execution/fallback (P0 below adds only a separate contract-test supervisor),
  no LLM/runtime integration. (D55 footprint/test counts here are historical;
  fresh P0 numbers are in the next section.)

## P0 simplified session-supervisor status (D60/D70/D74/D75/D79)

- **Separate bounded process:** `pikes session-supervisor --runtime-root DIR`
  (or argv0 `pikes-session`) with pure deterministic policy in
  `src/core/session_supervisor.rs` (14 default unit tests, fixed 64-entry
  receipt ring, no clocks/IO/process/unsafe) and process glue in
  `src/supervisor.rs` (unique atomically created 0700 per-launch namespace
  `l-<12hex>` under `--runtime-root` holding per-generation runtime subdirs,
  gate, logs, pids and default receipt; preserved user `XDG_RUNTIME_DIR`/HOME/
  XDG config-data-cache-state/D-Bus/PipeWire/locale/themes; role-specific
  `WAYLAND_DISPLAY` — authority absolute `<authority-dir>/wayland-0`, fallback
  native none; stale compositor variables stripped; bounded keep-last-8
  proven-retired launch retention with exact marker and symlink-safe
  fail-closed pruning; explicit `--isolated-test-env` fixture mode; explicit
  `SpawnFailed` vs `Unknown`; positive early-exit proof; non-destructive
  probes; fail-closed process-group retirement proof; no shell eval, bounded
  absolute argv, no new crate, separate from authority/frame/input paths).
  Static guard:
  `tests/authority_boundary.rs::session_supervisor_policy_is_pure_and_process_separate`.
- **Simplified policy (removed cached unlock/freshness/restart/rollback):**
  health is observational (`starting`/`healthy`/`temporarily_unresponsive`/
  `degraded`/`confirmed_terminated`/`pending_retirement`); a missed/error probe
  or readiness timeout never kills/restarts/falls back and preserves the
  session. The verified admission boundary latches `session_begun=1`; any later
  authority termination requires trusted reauthentication
  (`auth_required`/`reauthentication_required`, exit 3, no restart/fallback)
  regardless of cached unlocked state or lock acquisition between polls. One
  startup fallback is allowed only with the explicit trusted
  `--freshly-authenticated-startup` assertion (argv only; env spoof ignored;
  not a production authentication mechanism), either explicit `SpawnFailed`
  (authority could not spawn; no process created; distinct from `Unknown`) or
  confirmed pre-admission death with **positive unreleased proof** (exact gate
  `pre_admission`, no `admit`/`admitted`, no release token sent, no
  `wayland-0`/`wayland-0-lock`/`input.sock` artifact), and fail-closed
  process-group retirement proof (direct child reaped + bounded `/proc` pgrp
  inspection covering children/grandchildren; unreadable/unparseable `/proc`
  is unknown/unproven; survivors block fallback). Released/admitted/unknown/
  ambiguous evidence and running crashes fail closed; renderer/worker crashes
  recover inside the existing authority session. Fallback failure fails closed;
  no rollback/loop. Only an explicitly configured
  `--authorized-terminate-unresponsive-ms` path may terminate a hung authority
  and still fails closed. Repeated/concurrent launches and stale entries never
  collide; bounded retention prunes only proven-retired directories with the
  exact marker (keep ≤8, symlink-safe, fail-closed), never active/unproven/
  unrelated. The receipt records `env_policy=production|isolated_test_fixture`,
  `launch_dir` and `startup_fallback_proof`.
- **Contract court:** `./lab/run session-fallback-court` **13/13**
  (`session-fallback-court-1798324410`, artifacts
  `lab/artifacts/session-fallback-court-*`): healthy; fresh-auth startup
  fallback + role-specific production env/user `XDG_RUNTIME_DIR`/authority
  absolute `WAYLAND_DISPLAY`/fallback native ownership/refusal spoof; lock+
  death between polls reauth; missed probe preserves session; surviving
  stubborn child/grandchild blocks fallback + bounded cleanup; fallback failure
  bounded no loop; authorized hung termination fail-closed; spawn-failed
  taxonomy; unique per-launch namespace; early-exit positive-proof
  contradiction matrix; bounded retired-launch retention with active/unproven/
  unrelated/symlink preservation and concurrent/repeated launches. Explicitly
  labeled **contract test** using `lab/session-supervisor-fixture.sh`; never
  presented as real Hyprland.
- **Real Hyprland fallback-role verification (guest):** the primary
  unprivileged container still lacks `/dev/dri`, `/dev/input`, seatd/logind/VT
  and parent Wayland (container attempt exit 134 `CBackend::create() failed!`).
  The bounded synthetic QEMU TCG compat guest (virtio-gpu/VKMS + llvmpipe)
  now runs the real in-guest `pikes session-supervisor` early-exit fallback
  path with real pinned Hyprland 0.57.2 as the fallback role through a guest
  wrapper: `compat-court-1798324429` observed supervisor exit 0,
  `fallback_exited_clean`, `admission=pre_admission`, `session_begun=0`,
  `fallback_used=1`, `startup_fallback_proof=pre_admission_unreleased`,
  `env_policy=production`, retirement+cleanup proven, forbidden fallback env
  count 0, `XDG_RUNTIME_DIR=/tmp/run`, Hyprland ready/socket `wayland-1`,
  `hyprctl` ok, real `foot` mapped and PNG captured. Guest-only harness; no
  host/physical GPU/PAM/login/real desktop claim.
- **Fresh validation (bounded lab, D79/D80/D81):** doctor PASS; fmt-fix/fmt/
  clippy default + feature (`lock-fixture,lab-hooks,accelerated-gl`) PASS; test
  **278 passed + 0 failed + 30 ignored** (`test-1798324330`; session_supervisor
  15, policy 14 + fake-`/proc` 6, session_fallback_court 13 ignored);
  faults 101/101 copy+arena; app/wm/layer 2/2 each; lock 4/4; fallback 7/7;
  omarchy 1/1; control-plane 4/4; session-fallback-court 13/13; bounded
  integrated smoke 1000/1000; compat self-tests PASS, `compat-court --mode all`
  PASS (`compat-court-1798324429`), real gate `compat-gate-1798324464` FAIL
  honestly (53 required, 13 match, 40 failed, behavioral 0/9, provenance
  missing); budget PASS (`budget-1798324467`: 34 files, 25,758/26,500 SLOC,
  `session/mod.rs` 6,971 raw, deps 64/70/125, binary 28,205,176/2,873,552 B,
  ready RSS 4,700 KiB, idle 0 ns/0 switches, perf court PASS); footprint
  (`footprint-1798324500`): unstripped **28,205,176 B** / stripped
  **2,873,552 B**, 64 normal / 70 all-edge crates, all hook strings absent,
  production supervisor `/bin/false` fail-closed exit 3/outcome auth_required,
  ready RSS 4,680 KiB. `bench` and full 100k NOT RUN (control acks remain off
  the frame/input hot path; budget ran outer interference + perf court;
  recovery state machines unchanged; bounded integrated 1000/1000 smoke covers
  the control-state diff). Full evidence in
  `docs/evidence.md`.

## Stage 1 architecture freeze and diagnostic control-plane status (D58–D59; contracts superseded by D61–D62 below)

- **Version-pinned compatibility profile:** `docs/compatibility-profile.md`
  was split by D61 into the **Laboratory profile**
  (`pikes-omarchy-lab-profile/1`, Part A: what this checkout implements/tests/
  excludes today, retaining all D58 facts) and the **Target compatibility
  profile** (`pikes-omarchy-target-profile/1`, Part B: release requirement
  for Omarchy Quattro `v4.6.3` commit
  `470ba00c2fc246eaa5903863d9a81c48225687e1`, with an acceptance matrix whose
  unimplemented rows are honestly OPEN). Both pin the observed Hyprland
  package `extra/hyprland 0.57.2-5` (queryable at the pinned snapshot, not
  installed/run). The target architecture separates an external compatibility
  adapter (Hyprland config incl. validated required Lua subset, `hyprctl`/IPC/
  event translation, Quickshell integration, themes/dotfiles), razor-thin
  Hyprland/QML/Lua-aware-free core (typed scene/protocol/security/ownership/
  recovery), and replaceable renderer/presenter owning composition/presentation
  and essential visual effects (animations/rounding/blur evaluated against
  compatibility+performance budgets; **not** persistent authority and **not**
  blanket-excluded from Pikes). Hyprland C++ plugin ABI remains permanently
  excluded. Acceptance criterion “actual Omarchy shell and supported
  workflows” is **OPEN / NOT MET**; **drop-in compatibility is a target until
  achieved**.
- **Positioning/prior art:** `docs/positioning.md` adopts the reviewer
  positioning statement verbatim, acknowledges Arcan 2017 “Crash-Resilient
  Wayland Compositing” prior art, states the narrower architectural/measured
  Pikes claims, the layer table (Pikes core / presenters / Omarchy adapter /
  Hyprland fallback / optional future diagnostic LLM) and the maxim
  “Malleable by intelligence. Governed by invariants.”; AI stays in the
  optional control plane, never the execution path; no automotive/safety-
  critical certification; Omarchy Quattro is the first flagship integration.
- **Control plane:** `docs/control-plane.md` documents Observe/Diagnose as
  implemented read-only today and Propose/Validate/Apply+Verify as explicitly
  open with a closed action enum, evidence IDs, scope, preconditions, expected
  state generation, proposal-only default, generation-checked atomic apply,
  outcome/rollback records, versioned declarative config and explicit
  authorization for higher-risk changes; no arbitrary commands/pixels/
  keystrokes/clipboard/credentials/memory, lock disabling or buffer-retirement
  bypass; zero LLM inference/deps in core/frame path and no extra idle wakeups.
- **Diagnose/export implementation:** D62 supersedes the original 73-field
  form with a single canonical 76-field typed schema in
  `src/core/diagnose.rs` rendered through a validating builder; production
  `ctl diagnose` / `pikes diagnose --runtime-dir DIR` returns the bounded
  closed redacted record (≤4096 bytes; sample 1815 bytes) with opaque
  `authority_session_id`, monotonic `authority_state_generation` and separate
  `lock_outputs_committed`/`lock_outputs_secure_verified`; `pikes diagnose
  --schema` emits the bounded machine-readable schema; the external
  `lab/journal_export.sh` lab fixture (not a production protocol) requires
  `--schema PATH` and derives all field lists from it; `tests/diagnose.rs` has
  **7** default tests with boundary/footprint assertions.
- **Historical D58/D59 validation (superseded by D61–D62 fresh validation
  below):** doctor PASS (`doctor-1798295058`), fmt-fix/fmt/clippy PASS, test
  241 passed + 19 ignored (`test-1798295361`), faults 101/101 copy+arena,
  courts green, integrated smoke 1000/1000 (`faults-extended-1798295281`),
  footprint `footprint-1798295401` (26,601,312/2,486,160 bytes, 1714-byte
  diagnose); bench/full 100k/guest courts NOT RUN with the reasons in
  `docs/evidence.md`.

## Target compatibility contract and diagnose refinements status (D61–D62)

- **Laboratory vs Target contracts:** `docs/compatibility-profile.md` now
  contains Part A Laboratory profile (implemented/tested today, with evidence
  mapping and explicit failures/limits) and Part B Target compatibility
  profile (release requirement, architecture ownership boundary and acceptance
  matrix with honest OPEN rows for stock Omarchy acceptance tests, supported
  Hyprland workflows/config/validated Lua subset, `hyprctl`/IPC/event
  translation, Quickshell/shell/plugins, themes/dotfiles, visual effects,
  Xwayland, real Hyprland execution, PAM/seat/logind and physical
  GPU/input/scanout). Drop-in compatibility is a target until achieved.
- **Diagnose/session/state/lock/schema refinements:** `src/core/diagnose.rs`
  is the single canonical 76-field schema (version/order/kinds/required/
  exported/bounds) rendered through a fail-closed validating builder; add
  standalone `pikes diagnose --schema`; `lab/journal_export.sh` is a lab
  fixture requiring `--schema PATH` with no duplicated field list. Status and
  diagnose report opaque per-session `authority_session_id` and monotonic
  `authority_state_generation`; committed lock surfaces
  (`lock_outputs_committed`) are distinct from verified secure presentation
  (`lock_outputs_secure_verified`, the exact `locked` gate predicate), tested
  in engaging/locked/recovery/lost states. No new dependencies/daemon/model/
  LLM; no actual Omarchy shell/fixture plugins, Hyprland config/Lua/IPC
  translation, visual effects, Xwayland, real Hyprland execution, PAM/seat/
  logind, physical GPU/input or Propose/Validate/Apply transaction.
- **Fresh validation (bounded lab, this tree, artifacts `lab/artifacts/`):**
  doctor PASS (`doctor-1798302472`); fmt-fix/fmt/clippy PASS
  (`fmt-fix-1798302486`, `fmt-1798302488`, `fmt-1798302867`,
  `clippy-1798302489`, `clippy-1798302868`) and feature
  `lock-fixture,lab-hooks,accelerated-gl` clippy PASS (`shell-1798302710`);
  test **242 passed + 0 failed + 19 ignored** (`test-1798302640`; lib 105 incl.
  2 canonical diagnose unit tests, `tests/diagnose.rs` 7); faults **101/101
  copy + 101/101 arena** (`faults-1798302730`); app/wm/layer courts 2/2 each
  (`app-court-1798302738`, `wm-court-1798302739`, `layer-court-1798302739`),
  lock 4/4 (`lock-court-1798302740`), fallback 7/7
  (`fallback-court-1798302751`), omarchy 1/1 (`omarchy-court-1798302771`),
  session-fallback 7/7 contract (`session-fallback-court-1798302773`);
  bounded integrated smoke **1000/1000** debug, wall 12,551 ms, peak
  541,130,752 B, `oom_kill=0`, `forbidden_frames_total=0`
  (`faults-extended-1798302790`); short guest `drm-session-court --count 2`
  **PASS** (`drm-session-court-1798302848`, synthetic guest VKMS/writeback
  oracle only, not physical GPU/R2/R3); footprint (`footprint-1798302826`):
  unstripped **26,645,712 bytes** / stripped **2,492,712 bytes** (2.38 MiB),
  64 normal / 70 all-edge crates, hook strings absent,
  `prod_diagnose=yes` (1815 bytes), `prod_diagnose_schema=yes`,
  `prod_diagnose_export=yes`, ready RSS 3520 KiB. `bench` and full 100k NOT
  RUN (no steady-state frame/composition/renderer/input-dispatch hot-path or
  recovery state-machine change; single O(1) authority state counter bump and
  off-path read-only diagnose/status changes); real Hyprland / actual Omarchy
  shell / Xwayland / PAM / physical GPU **NOT RUN (gates OPEN)**.

## P1 native control-plane vertical slice status (D63/D66/D69/D76)

- **Implemented scope:** one canonical versioned typed local protocol
  (`pikes-control` v3 in `src/core/control.rs`, handler in
  `src/session/control_plane.rs`, D88 shared command vocabulary; v2 was the
  single-action slice) exposes six operations over the existing
  private same-uid `ctl.sock`: `capabilities`, `inspect`, `events`, `validate`,
  `apply`, `rollback`, with identical canonical JSON from CLI `--json` and
  authority/API (`pikes capabilities|inspect|events|validate|apply|rollback`,
  documented in `docs/contracts.md` §34 and `docs/control-plane.md`).
  `inspect` atomically snapshots workspace/scene/renderer/resources/policies/
  recovery/metrics/surface stamped with `authority_session_id`,
  `authority_state_generation`, `layout_generation` (layout intent only) and
  `presentation_seq` (worker presented frames); windows carry stable,
  monotonic, never-reused `window_id`s; surface `--explain` returns typed
  decision codes, `*_verified` evidence flags and explicit unavailable
  evidence. `events --since N` exposes bounded journal-backed lifecycles with
  dropped/missed/resync/has-more, `layout_generation`/`presentation_seq` and
  separate `applied` vs worker-ack `worker_confirmed` milestones
  (ack watermark >= transaction scene generation only with exact committed
  layout generation/session, committed unlocked state and unchanged layout
  intent; any layout/security/session transition records explicit bounded
  `presentation_superseded` with committed vs current layout generation and
  expires pending; renderer restart with unchanged layout generation preserves
  pending eligibility). `validate` is a pure dry-run with predicted delta + layout/state
  generations (`presentation_independent=true`); `apply move WINDOW_ID
  `apply` accepts the eight closed action forms with explicit targets and
  session-and-layout-generation-checked atomic D42 WM transactions
  (`stale_session`/`stale_layout_generation`/`unknown_window`/`not_focused`/
  `no_target`/`no_change`/`locked`/`wm_disabled`/`busy`/`deferred` rejections);
  reversible actions share the `WmCommand` reducer; `window.close` returns
  `status:"close_requested"`/`reversible:false` and is irreversible.
  `rollback TXN --if-layout-gen G --session ID` restores workspace/order/focus/
  floating/fullscreen state, layout, visibility and byte-exact output pixels
  when the transaction is reversible, current layout intent (not content/
  presentation) equals its after-state, the explicit window id is alive/
  non-reused and the session unlocked (bounded 16-record history; explicit
  errors otherwise; close rollback `irreversible_transaction`). Busy-desktop
  regression tests cover high-rate visible content updates, video-like
  animation, hidden-window animation, destroyed targets, layout/focus/workspace
  changes, lock/unlock, authority restart and renderer restart. No LLM/
  inference/network/arbitrary commands; production code (no lab-hooks); this is
  a minimal WM action set — general config transactions, proposal engine and
  model integration remain open. D94–D96 fresh validation: default test
  **316 passed / 32 ignored** (`test-1798353284`, includes usable-area
  panel-exhausted map/focus regression and fullscreen takeover recovery);
  control-plane court 4/4 (`control-plane-court-1798353428`), native-commands
  court 1/1 (`native-commands-court-1798353429`), wm-court 2/2
  (`wm-court-1798353387`), lua-adapter court 1/1
  (`lua-adapter-court-1798353357`), budget PASS (`budget-1798353436`:
  authority 28,120/28,500 SLOC, renderer 1,605/1,800, adapter 1,598/1,600,
  shim 730/800, deployment 31,323/32,000 SLOC / 3,557,024/4,194,304 B
  stripped), faults-extended integrated smoke 1000/1000, DRM TCG guest court
  PASS (`drm-session-court-1798353513`).
- **Fresh validation (bounded lab, this tree, artifacts `lab/artifacts/`):**
  doctor PASS (`doctor-1798352473`); fmt-fix/fmt/clippy PASS
  (`fmt-fix-1798353283`, `fmt-1798353340`, `clippy-1798353340`) and feature
  `accelerated-gl,lock-fixture,lab-hooks` clippy PASS (`shell-1798353347`);
  test **316 passed + 0 failed + 32 ignored** (`test-1798353284`;
  `tests/control_plane.rs` 11 incl. D96 takeover validate/apply/rollback,
  `tests/wm.rs` 20 incl. D94 panel-exhausted and D96 takeover recovery,
  `tests/compat_lua_adapter.rs` 14); faults **101/101 copy + 101/101 arena**
  (`faults-1798353381`); app/wm/layer courts 2/2 each
  (`app-court-1798353386`, `wm-court-1798353387`, `layer-court-1798353387`),
  lock 4/4 (`lock-court-1798353391`), fallback 7/7
  (`fallback-court-1798353393`), omarchy 1/1 (`omarchy-court-1798353414`),
  session-fallback 13/13 contract (`session-fallback-court-1798353419`),
  control-plane court **4/4** (`control-plane-court-1798353428`;
  native-commands court 1/1 `native-commands-court-1798353429`); bounded
  integrated smoke **1000/1000** (`faults-extended-1798353496`, wall 4,584 ms,
  `forbidden_frames_total=0`); short guest `drm-session-court --count 2`
  **PASS** (`drm-session-court-1798353513`; synthetic guest VKMS/writeback
  oracle only, TCG, not physical GPU/R2/R3); budget PASS (`budget-1798353436`,
  37 files 28,120/28,500 SLOC, ready RSS 4,520 KiB, idle 0 ns/0 switches,
  perf court PASS); footprint (`footprint-1798353478`): unstripped
  **28,754,656 bytes** / stripped **2,953,256 bytes** (2.82 MiB), adapter
  **1,988,688 / 603,768 B**, 64 normal / 70 all-edge crates, hook strings
  absent, baseline RSS 4,504 KiB; perf-court PASS (`perf-court-1798353479`);
  bench **17/17** PASS (`bench-1798353480`). Full 100k NOT RUN
  (recovery/epoch/fencing state machines unchanged; bounded integrated 1000
  smoke and all courts pass); real Hyprland / actual Omarchy shell / Xwayland /
  PAM / physical GPU **NOT RUN (gates OPEN)**; pinned Hyprland 0.57.2 guest
  probe `compat-court-1798353205` ran with unmodified pinned Omarchy config
  loaded read-only (`omarchy_config_ready=1`, option
  `misc:on_focus_under_fullscreen=1`) for D96 option-1 fullscreen takeover;
  limited guest probe only, compat gate remains FAIL honestly; D102 removes the
  former map-behind no-steal difference by matching the observed mapping-C
  fullscreen+focused takeover atomically.
- **D99–D102 nested reviewer fixes (fresh validation):** epoch-fenced per-worker
  nested input tokens (single-use/current-epoch; trust boundary same-executable
  + token, not same-uid sandbox), aggregate-only input logs (raw keycodes/
  modifiers/coordinates removed from nested logs, fixture and status),
  intentional parent-close/Ctrl+Alt+Escape lifecycle with no auto-respawn and
  explicit private ctl `restart-presenter`, bounded parent backpressure,
  scoped `zwp_keyboard_shortcuts_inhibit_manager_v1` with real pinned guest
  parent verification/release-on-close and seat capability lifecycle, three
  presentation evidence levels (worker/parent/physical-never) and fullscreen
  map takeover. Fresh bounded lab: doctor PASS (`doctor-1798380785`),
  fmt/fmt-fix/clippy (+feature clippy) PASS (`fmt-fix-1798380545`,
  `fmt-1798380547`, `clippy-1798380548`, `shell-1798380555`,
  `shell-1798380563`), default suite **328 passed / 0 failed / 32 ignored**
  (`test-1798380574`), faults **101/101 copy + 101/101 arena**
  (`faults-1798380620`), all courts PASS (app/wm/layer/lock/fallback/omarchy/
  session-fallback/control-plane/lua-adapter/native-commands, fresh artifacts
  `*-1798380631..1798380676`), integrated 1,000 smoke **1000/1000**
  (`faults-extended-1798380681`), guest seat-court PASS
  (`seat-court-1798380698`), TCG drm-session-court count 2 PASS
  (`drm-session-court-1798380709`), budget PASS (`budget-1798380722`: authority
  28,631/29,000, renderer 1,733/1,800, nested presenter 1,133/1,200, adapter
  1,598/1,600, shim 730/800, deployment 33,095/34,000, ready RSS 4,660 KiB,
  idle 0/0), footprint PASS (`footprint-1798380758`: authority 28,998,928 /
  2,997,264 B stripped, adapter 1,988,688 / 603,768 B, combined 3,601,032/
  4,194,304 B, baseline RSS 4,504 KiB, deps 64/70/125), perf-court PASS
  (`perf-court-1798380759`), bench **17/17** (`bench-1798380760`), nested guest
  court PASS (`nested-court-1798380786` seed 20261225 guest wall 162 s +
  repeat `nested-court-1798380363` seed 20261226): parent shortcut inhibit
  protocol present, focused `SUPER+G` reaches nested Pikes without executing
  parent binding, inhibitor released on close, parent close/escape no
  auto-respawn + explicit restart byte-exact restore, presentation
  `worker_confirmed=1 parent_acknowledged=1 parent_presentation_confirmed=0 physical=0`, worker log
  redaction ok. Full 100k and real seat hotplug/backpressure/SIGSTOP
  induction NOT RUN (gaps documented); compat-court guest NOT RUN (no compat
  script change; pinned `compat-court-1798353205` reference remains).

## D103–D105 dwindle layout parity, minimal gaps/borders and xdg-shell tiled states (fresh bounded lab)

- **Implemented:** pure deterministic binary dwindle tree in `src/core/wm.rs`
  (focused/else last-presentable anchor split side-by-side when `w>h` else
  top/bottom; collapse/swap/workspace re-insert/float/fullscreen
  preserve/restore tiling) as the default/only layout (`layout_label=dwindle`);
  closed `WmConfig` (`gaps_in`/`gaps_out` ≤100, `border_size` ≤20,
  active/inactive RGB) installed atomically with bindings through adapter
  protocol v3 (`hello 3`, optional `cfg key value` lines, shim `cfgval`) from
  the pinned Omarchy Lua config (`general.layout=dwindle`, 5/10/2,
  `33ccff`/`595959`; defaults zero); solid focus border rings + gap background
  composed deterministically in software/GL/nested (IPC v5 layer border
  metadata, status/control `inspect policies` fields, fullscreen suppresses
  border/gaps, layers/lock none); `xdg_wm_base` v3 global (later D109–D112)
  sends native-endian `u32` tiled-edge states `5 6 7 8` for tiled
  non-fullscreen v2 clients (omitted for v1), `2` fullscreen, `4` activated,
  dedup/clear on float/fullscreen/unmap/
  remap. Honest limits: minimal dwindle/gaps/borders only, no force_split/
  smart_split/split_bias/preserve_split=false/manual resize/layoutmsg/master/
  scrolling/pseudotile, no decoration/gradient/per-side gaps/animation/rules/
  monitors, initial configure remains `0 0 []`, no maximized state `1`;
  floating rect unchanged; synthetic QEMU TCG guest Hyprland/llvmpipe only.
- **Reference differential:** `compat-court-1798386085` (`--mode all`, pinned
  Hyprland 0.57.2 `11cbc6c577b84ffb1edf4df3fc5b6128c3ae6947` + unmodified
  pinned Omarchy config, guest 320×240): `omarchy_config_ready=1`, empty
  configerrors, options `general.layout=dwindle`, gaps_in=5, gaps_out=10,
  border_size=2, force_split=2, preserve_split=true; reference N1..5 geometry
  matched by Pikes configured through the pinned Lua adapter:
  `dwindle_reference_compare=matched=15 mismatched=0 missing=0
  reference_rows=15`; reference configures `5 6 7 8 1 4`, Pikes
  `5 6 7 8 4`; comparison remains 88 rows 13 MATCH/67 DIFF/7 UNKNOWN/1 ARCH
  DIFFERENCE; release compat gate remains separate honest FAIL/OPEN.
- **Nested guest court:** `nested-court-1798385828` PASS (seed 20261225,
  17 screenshots, 54 transcript lines): three real windows dwindle-tiled
  1280×720 (`foot-a:0,0,640x720 foot-b:640,0,640x360
  seat-client:640,360,640x360`), pinned Lua style `5/10/2` active `33ccff`
  inactive `595959`, exact active/inactive border+gap pixels before/after
  worker kill (`lua_style_pixels ... focus_geom=962,367,306,341
  inactive_geom=647,367,301,341`), `SUPER+RETURN` fourth terminal, full
  interactive transcript steps.
- **Fresh validation:** doctor PASS (`doctor-1798385776`); fmt-fix/fmt PASS;
  clippy PASS (`clippy-1798385606`), feature seam 15/15
  (`seam-1798385611`), GL seam 6/6 incl. border parity
  (`gl-seam-1798385628`); default suite **331 passed / 0 failed / 32 ignored**
  (`test-1798385673`; `tests/wm.rs` 21, `compat_lua_adapter` 16,
  `control_plane` 11, `architecture_budget` 4, `bench` 17,
  `presenter_nested` 6); faults **101/101 copy + 101/101 arena**
  (`faults-1798385727`); courts PASS: wm 2/2 (`wm-court-1798385729`),
  lua-adapter 1/1 (`lua-adapter-court-1798385730`), native-commands 1/1
  (`native-commands-court-1798385739`), control-plane 4/4
  (`control-plane-court-1798385740`), app 2/2 (`app-court-1798385748`),
  layer 2/2 (`layer-court-1798385749`), lock 4/4 (`lock-court-1798385750`),
  fallback 7/7 (`fallback-court-1798385752`), omarchy 1/1
  (`omarchy-court-1798385758`), session-fallback 13/13
  (`session-fallback-court-1798385760`); integrated 1,000 smoke
  **1000/1000** (`faults-extended-1798385482`, wall 12,683 ms,
  `forbidden_frames_total=0`); TCG guest `drm-session-court --count 2` PASS
  (`drm-session-court-1798386156`, synthetic VKMS/writeback only); budget PASS
  (`budget-1798385776`: authority **29,166/29,250 SLOC** in 37 files, 84
  headroom, deliberate documented +250 ceiling; renderer 1,787/1,800, nested
  presenter 1,133/1,200, adapter Rust 1,599/1,600, shim 753/800, deployment
  33,685/34,000, focused control ceilings hold, ready RSS 4,592/6,144 KiB,
  idle 0/0, perf-court PASS `perf-court-1798385818`); footprint PASS
  (`footprint-1798385813`: authority 29,171,264/3,025,544 B stripped, adapter
  2,074,800/615,176 B, combined 3,640,720/4,194,304 B, baseline RSS
  4,740 KiB, deps 64/70); bench 17/17 (`bench-1798385813`). Full 100k and
  compat release gate NOT RUN (recovery/epoch state machines unchanged;
  bounded smoke and courts pass; gate remains honest FAIL/OPEN); real
  Omarchy shell/IPC/Xwayland/physical GPU NOT RUN.

## D106–D108 lock admission, atomic adapter install ack and precise presentation evidence (fresh bounded lab)

- **Implemented:** reducer-level ordinary scene/config lock admission
  (`StateError::Locked` for `WmTransaction`/`Commit` while `lock_active` or an
  override scene is pending) rejects adapter style+bindings reloads whole with
  `err install token=<t> reason=locked` across Engaging/Locked/Lost/recovering,
  retaining last-known-good style/bindings and preserve-only secure lock
  pixels; atomic staged binding+config admission through the existing WM/scene
  transaction before `ok install` (`reason=deferred` with rolled-back pending
  target under in-flight full/pending backpressure, no mixed new-bindings/
  old-layout state, retry commits together); five precise presentation levels
  `accepted`, `worker_confirmed`, `parent_acknowledged` (parent callback/buffer
  release; progress only), `parent_presentation_confirmed` (unavailable/never
  emitted: no parent presentation feedback protocol bound) and
  `physical_presentation_confirmed` (always false/unavailable on
  software/nested/synthetic; nested byte-exact screenshots are integration
  evidence only). Nested log/status/control rename to `parent_acknowledged`.
  No budgets raised: consolidation offset additions.
- **Fresh validation (see `docs/evidence.md` and `docs/architecture-budget.md`):**
  doctor `doctor-1798389377` PASS; fmt-fix/fmt PASS (`fmt-fix-1798389494`,
  `fmt-1798389496`); clippy `clippy-1798389395`, seam `seam-1798389781` 15/15,
  gl-seam `gl-seam-1798389796` 6/6, nested feature clippy `shell-1798390236`
  PASS; default suite `test-1798389497` **335 passed / 0 failed / 32 ignored**;
  faults `faults-1798389674` **101/101 copy + 101/101 arena**; courts PASS:
  app `app-court-1798389700`, wm `wm-court-1798389701`, layer
  `layer-court-1798389702`, lock `lock-court-1798389676` 4/4, fallback
  `fallback-court-1798389702` 7/7, omarchy `omarchy-court-1798389701` 1/1,
  session-fallback `session-fallback-court-1798389703` 13/13, control-plane
  `control-plane-court-1798389687` 4/4, lua-adapter
  `lua-adapter-court-1798389681` 1/1, native-commands
  `native-commands-court-1798389686` 1/1; budget `budget-1798389729` PASS
  (authority **29,215/29,250** in 37 files, 35 headroom; renderer
  1,787/1,800; nested presenter 1,133/1,200; adapter 1,599/1,600; shim
  753/800; deployment 33,734/34,000; ready RSS 4,796/6,144 KiB; idle 0/0),
  footprint `footprint-1798389730` PASS (authority 29,177,496 / 3,024,976 B
  stripped; adapter 2,074,800 / 615,176 B; combined 3,640,152/4,194,304 B;
  baseline RSS 4,604 KiB; deps 64/70/125), perf-court `perf-court-1798389783`
  PASS, bench `bench-1798389784` 17/17; integrated suite
  `faults-extended-1798389831` **100,000/100,000** PASS (accidentally full,
  not just 1,000 smoke); nested-court `nested-court-1798390237` PASS (seed
  20261225, guest wall 161 s, 17 screenshots, 54 transcript lines; evidence
  accepted=1 worker_confirmed=1 parent_acknowledged=1
  parent_presentation_confirmed=0 physical=0 level=parent_acknowledged); TCG
  `drm-session-court-1798389830` `--count 2` PASS. Honest limits: synthetic
  guest Hyprland 0.57.2 + llvmpipe + virtio-gpu under QEMU TCG only; no
  physical presentation/parent presentation feedback/parent-desktop security;
  no full Omarchy shell/IPC/Xwayland; no LLM/model/provider; legacy headless
  100k suite NOT RUN (recovery/epoch state machines unchanged).

## External real-Lua compatibility adapter vertical slice status (D82–D95)

- **Strategy:** real pinned Lua 5.5.1 in the external adapter (no Lua subset
  reimplementation, no Lua linked in authority); required `hl.*` API subset
  measured empirically (`shell-1798353369`) and recorded in
  `docs/compatibility-audit.md` §5.1 and `docs/contracts.md` §37.
- **Command:** `./lab/run lua-adapter-court` (`tests/lua_adapter_court.rs`,
  feature `lock-fixture,lab-hooks`, `lua-adapter-court-1798353357`) **PASS 1/1**:
  unmodified pinned config byte-identical copy + real Lua 5.5.1 load (252
  bind calls) → atomic 102 records (44 native/58 aliases, 150 explicit skips);
  configured binding table replaces defaults/unbound pass-through; trusted
  bounded read `io.popen` completion matrix (D95: exact/cap/remainder-drain,
  exit 0/7, signal 15, bounded-timeout status, no replay) vs discovery denial;
  follow/no-follow moves; Omarchy `SUPER+RETURN` → real foot window + typing;
  native configured shortcuts direct in Rust with zero adapter dispatches;
  worker idle/active kills preserve windows/bindings/config with no autostart/
  terminal replay; lock isolation; adapter kill/restart; valid reload;
  malformed/loop/oversized config last-known-good. Audit command:
  `./lab/run shell -- sh /pikes/lab/lua_audit.sh` → `shell-1798353369`
  (discovery 2 probes denied, trusted 4 probes executed). D88/D90 add shared
  native directional/close/float/fullscreen/workspace-1..10 and follow tokens;
  D95 preserves real subprocess exit/signal/timeout completion status on
  `handle:close()` while keeping timeout/cap/drain/process-group/temp bounds.
  D85/D86 hardening: scheduled buffered IPC (≤16 complete lines per bounded
  iteration, zero-timeout continuation while a complete buffered line remains),
  1,024-binding hard ceiling with sorted packed-key binary lookup, fragmented
  installs at 127/128/129/251/1024 bindings, whole-transaction rejection with
  last-known-good, generation-bound `c<nonce>-<token>-<index>` aliases and
  token-echoed acks with fail-closed dispatch while installation status is
  uncertain (pure `AliasBook` matrix + deterministic real-adapter lost/delayed/
  mismatched/duplicate-ack process regression). Fallback-court assertion D87
  asserts the observed `unlocked` diagnostic label without weakening
  fail-closed checks (`session-fallback-court-1798353419` 13/13 PASS).
- **Default suite:** `tests/compat_lua_adapter.rs` 14 tests + `core::bindings`
  unit tests + `architecture_budget` 3 tests + `tests/bench.rs` 1024-binding
  lookup measurement; fresh default suite **316 passed + 0 failed + 32
  ignored** (`test-1798353284`), fixed `faults` **101/101 copy + 101/101 arena**
  (`faults-1798353381`), all courts green, integrated smoke **1000/1000**
  (`faults-extended-1798353496`). Budget/footprint: `budget-1798353436` PASS
  (authority **28,120/28,500 SLOC**, `session/mod.rs` 6,368/6,600 raw; adapter
  **1,598/1,600 SLOC**, bin 790 + protocol 808, shim 730/800; authority binary
  28,754,656 B / 2,953,256 B stripped, adapter 1,988,688 B / 603,768 B; ready
  RSS 4,520 KiB; deployment 31,323/32,000 SLOC / 3,557,024/4,194,304 B),
  `footprint-1798353478` PASS (hook strings absent; baseline RSS 4,504 KiB;
  deps unchanged 64/70/125).
- **Honest open gates / non-claims:** bounded config-load/keybinding slice
  only — no full Omarchy config semantics (window rules, monitors, layers,
  animations, curves, gestures, env effects, timers, arbitrary Lua callbacks,
  autostart execution), no `hyprctl`/Hyprland IPC/`omarchy-shell`/Quickshell,
  no PAM/Xwayland/portals/clipboard-history-sync/IME/physical GPU/DRM/seat/login
  (lean clipboard/primary selection mediation D121/D124–D127 is separate and
  not exercised by this adapter slice); no Lua
  5.4 claim; trusted `io.popen` is bounded read-only (discovery denies;
  `os.execute`/write popen/write io.open/`os.remove` denied; no binding-table
  clear operation), preserves real exit/signal/timeout completion status
  (D95; output beyond cap truncated and remainder drained), external command
  side effects are trusted-config/adapter-owned and not transactional, and
  renderer recovery never replays them; agents use the native typed API, never
  generated Lua.

## Differential compatibility court and release gate status (D68/D72/D77/D78)

- **Pinned optional reference layer:** `./lab/run compat-image` builds/verifies
  the optional `pikes-lab-omarchy:4.6.3-arch2026-12-20-m1.5-quickshell-compat-hyprland0.57.2`
  layer (`lab/hyprland.lock`, `lab/hyprland-packages.lock`; real pinned
  `hyprland 0.57.2-5`, `aquamarine 0.16.0-1`, `grim 1.5.0-2`,
  `wayland-utils 1.3.0-1`; primary image/guest pins unchanged). The explicit
  network phase is bounded to the pinned package closure.
- **Optional pinned browser layer (D134):** `./lab/run browser-image` builds
  `pikes-lab-omarchy:4.6.3-arch2026-12-20-m1.5-quickshell-wlclipboard-browser-chromium159.0.8154.112`
  (`lab/browser.lock`, `lab/browser-packages.lock`; real unmodified `chromium
  159.0.8154.112-1`, 369 packages/10 added; no Python; primary/compat pins
  unchanged); `./lab/run browser-court` runs the offline software-headless
  fixed-local-file-page workload/recovery court.
- **Real reference execution result:** the unprivileged container attempt is
  **BLOCKED** (`CBackend::create() failed!`, exit 134; no `/dev/dri`,
  seatd/logind or parent Wayland). In the bounded disposable **QEMU TCG
  guest** the real unmodified pinned **Hyprland 0.57.2 RAN** on a synthetic
  virtio-gpu output (`Virtual-2`, 320×240) with Mesa **llvmpipe** software GL
  and guest-local `seatd`: Wayland socket `wayland-1`, `.socket*` IPC,
  **73** Wayland globals from real `wayland-info`, real unmodified `foot`
  mapped, and a real `grim` 320×240 PNG (5585 B, valid magic/IHDR). This is
  synthetic guest DRM/software rendering, **not** physical GPU/scanout or an
  Omarchy session.
- **Semantic/behavioral differential harness and classification:**
  `./lab/run compat-court --mode self-test|reference|guest|pikes|compare|all`
  defines `compat-observation/2`, a predicate-aware comparator
  (`compat-compare/4`) and fixture-backed harness self-test (labeled
  harness-contract-only, **not** Hyprland evidence). The tracked
  `lab/compat-requirements/requirements-v3.tsv` (`compat-requirements/3`)
  explicitly classifies all 88 observed row ids into `required_omarchy` (21),
  `required_app_interop` (32), `optional` (28), `intentional_exclusion` (6)
  and `pikes_advantage` (1), with 53 `required_for_gate=yes` (39
  `version_ge:<min>`, 9 `behavioral:<allowed>`, 5 `exact`). Acceptance is
  behavioral and client-required version interoperability, not identical
  implementation: `version_ge` floors allow Pikes to differ from Hyprland's
  advertised version; each `behavioral:<allowed>` row requires explicit
  `verified:<outcome>[:<mechanism>]` end-to-end evidence on both sides with an
  outcome in that row's success vocabulary (equal outcomes; mechanism ignored),
  and never accepts presence-only/object-graph/global tokens or matching
  failure/timeout/error outcomes. Required behavioral rows that match also need
  fresh paired-court provenance (`compat-behavioral-evidence/1`, 900 s bound,
  script/manifest hashes, run id and exact values), so a static comparison
  report alone fails. Unknown/unsupported predicates, missing evidence and
  unclassified rows fail the gate. Fresh `--mode all`
  (`compat-court-1798324429`, peak 1,461,104,640 B, `oom_kill=0`): self-test
  PASS, container BLOCKED, guest real Hyprland 0.57.2 RAN plus real supervisor
  fallback-role env verification `fallback_hyprland_env_verified=yes`, Pikes
  observation PASS, diagnostic comparison **88 rows: 13 MATCH, 67 DIFF,
  7 UNKNOWN, 1 ARCHITECTURAL_DIFFERENCE** (`recovery.worker_restart` is a
  Pikes architecture advantage, not equivalence). Real Omarchy shell/plugins/
  config/IPC/Xwayland, host/PAM/physical-GPU supervisor fallback and
  performance comparison remain **NOT RUN / OPEN**. Pinned sparse-fixture source audit
  (`docs/compatibility-audit.md`) provisionally reclassifies
  `hyprland_global_shortcuts_manager_v1` and
  `hyprland_focus_grab_manager_v1` as `required_omarchy` (observed stock shell
  use) and `hyprland_ctm_control_manager_v1` as provisional `required_omarchy`
  pending live `hyprsunset`/shell confirmation.
- **Fail-closed release compatibility gate:** `./lab/run compat-gate [--self-test | --reference PATH --pikes PATH [--behavioral-evidence PATH]]`
  validates observation/report schema, manifest predicates/classification and
  counts, behavior success vocabularies and fresh paired-court provenance, and
  fails when any gating required row is DIFF/UNKNOWN/missing/behavior-not-
  proven/provenance-invalid/version-below-floor, any observed row is
  UNCLASSIFIED, or inputs/reports are empty/incomplete/truncated/inconsistent;
  optional/intentional_exclusion/pikes_advantage non-matches are reported
  non-gating. Gate self-test (`compat-gate-1798324426`) PASS (33 fixture cases
  covering semantic version, matching timeout/error/fail FAIL, behavioral
  presence-only fail, mechanism-equivalent pass, config equivalence/diff,
  provenance missing/stale/forged/static FAIL and fresh evidence PASS,
  unknown predicate, harness-contract only). Fresh gate on the real observation
  pair (`compat-gate-1798324464`) is **FAIL** (honest open state):
  required_total=53, required_match=13, required_failed=40 (29 missing values,
  3 behavioral not proven, 7 UNKNOWN, 1 DIFF), behavioral 0/9 proven,
  provenance missing, unclassified=0. No requirement was weakened to force a
  pass; see `docs/contracts.md` §35.1/§35.2, D72/D77/D78/D80,
  `docs/compatibility-audit.md` and `docs/evidence.md`.
- **Executable behavioral court contracts:** `./lab/run compat-behavior`
  runs one contract per required behavioral capability (clipboard, subsurfaces,
  global shortcuts, focus grab, night light, stock-shell layer, config/IPC
  semantic) against the pinned fixture read-only and reports honest statuses
  plus an honest all-OPEN `behavioral-evidence.txt` (`compat-behavioral-evidence/1`).
  It is currently **OPEN 9/9, 0 PASS** (`compat-behavior-1798324427`, exit 3):
  no end-to-end behavioral probe is proven for Pikes yet and presence/global
  evidence is never a pass. D121 adds deterministic-client clipboard/primary
  selection transfer evidence, D124–D126 add real pinned `wl-clipboard 2.3.0`
  container/guest utility evidence plus data-control allowlist/empty-selection/
  offer-lifetime behavior, and D122 adds server-side decoration negotiation
  with pinned-Hyprland reference probes; the stock Omarchy clipboard plugin/
  Quickshell shell is not executed, so `behavior.clipboard.transfer` remains
  OPEN (`compat-behavior-1798420084`, `wl-paste=yes`, `wl-copy=yes`); real
  waybar Pikes layer-court is separate subset evidence, not stock Omarchy
  shell behavior.

## Nested presentation backend vertical slice status (D97–D102, D116–D118)

The replaceable worker architecture now has a non-default nested presentation
mode: `session --presenter nested --output-size 1280x720` with
`worker --presenter nested` (feature `nested-presenter`, using the already
pinned `wayland-client`; no new crate and no graphics framework). The worker
connects to the parent compositor from inherited `WAYLAND_DISPLAY`, creates a
fixed 1280×720 `xdg_toplevel` titled `pikes` with a stable per-session app_id
`pikes-<sid>` (derived from the authority-supplied neutral session id and
stable across worker epochs; bounded ≤22 bytes), and presents the shared software
worker's already-composed XRGB8888 frames through double-buffered `wl_shm`
buffers. The authority stays neutral (only the existing presenter label/code
and `--input-socket` plumbing; no parent Wayland logic in core/session). A
dedicated parent queue thread forwards real `wl_seat` keyboard/pointer events
as bounded normalized lines to the existing trusted `input.sock` protocol
(`pikes-nested`); input-source authentication/fail-closed policy is unchanged
and no synthetic `ctl` hooks are used on the main input path. Inner lock
routing/isolation remains authority-owned and explicitly does **not** secure
the parent desktop. Worker failure/replacement preserves the inner session
(connections, connection IDs/PIDs, committed scene, focus/workspace/lock,
epochs and client contents) while recreating the outer parent window/client
identity (address string may be reused by the parent; PID changes).

`./lab/run nested-court` runs the bounded offline QEMU TCG guest court: pinned
compat guest rootfs + virtio-gpu 1280×720 + guest seatd + llvmpipe, real
pinned Hyprland 0.57.2 parent compositor, real guest uinput keyboard/pointer
(`pikes-vkbd`/`pikes-vmouse`), real unmodified `foot` terminals and the
deterministic seat-client fixture, `hyprctl`/`grim` outer-window geometry and
pixel comparison against the inner headless output, keyboard typing/pointer
click/workspace/focus/float/fullscreen shortcuts through parent input, worker SIGKILLs across five scenarios (idle, active, recovering pause + paused replacement, locked, Lua-active) preserving
inner connections/PIDs/proofs with restored byte-exact outer pixels and
continued typing, parent-close and Ctrl+Alt+Escape intentional close with no
auto-respawn and explicit `restart-presenter` byte-exact restore, focused
scoped shortcut inhibition/release-on-close, per-epoch input token fencing,
inner lock fail-closed/input-isolation plus explicit parent desktop activity
during lock, and external Lua configured-binding launch (`SUPER+RETURN` real
foot) with recovery continuation. D116 adds hidden-presenter liveness
separation: `present_frame` is nonblocking, at most one latest composed frame
is pending/coalesced, at most two frame callbacks are outstanding, callback
progress (not buffer release) is the informational 2 s visibility signal, and
hiding the parent window via workspace switch for two cycles causes no worker
restart/epoch advance/window recreation while retaining latest content for
byte-exact show and immediate SIGKILL-while-hidden recovery. D117 adds the
stable per-session app_id and verifies parent-enforced hidden placement without
any court `hyprctl move`: the guest parent Hyprland 0.57.2 rule
`hl.window_rule({ match = { class = "pikes-<sid>" }, workspace = "1 silent" })`
puts replacement windows back on hidden workspace 1 while the active workspace
stays 2, with no focus theft/visible entry and preserved inner connections/PIDs;
Pikes authority contains no parent placement logic. D118 adds genuine hidden
and visible `SIGSTOP` stall detection through the normal authority watchdog
(bounded 2 s court timeout for TCG; production default 500 ms verified hostless
in `tests/integration.rs`), replacing the worker with a new epoch/PID and
demonstrating that `SIGCONT` of the old worker cannot publish or attach.
Fresh evidence: `nested-court-1798410724` (seed 20261225, PASS, guest wall
253 s) with 29 PNG screenshots + 70-line transcript under
`lab/artifacts/nested-court-*/guest-out/`; default suite `test-1798410524`
**360 passed/33 ignored/0 failed**; budget `budget-1798410659` PASS (authority
33,247/33,500, renderer 1,753/1,800, nested presenter 1,214/1,225 (sole
measured revision 1,200→1,225 for bounded app_id derivation), adapter
1,599/1,600, deployment 37,813/38,000). Honest limits: the parent is a
synthetic guest Hyprland + llvmpipe + virtio-gpu under QEMU TCG, input is
synthetic guest uinput, not a physical/host desktop; hidden is induced by
workspace switch (not every occlusion/minimize policy), idle CPU ticks are TCG
observations, the guest SIGSTOP watchdog is 2 s while production 500 ms is
hostless-verified, inner lock is not parent-desktop security, and the parent
placement rule is synthetic guest evidence (Pikes implements no window rules);
no runtime resize, no physical GPU/scanout, no full Omarchy shell/IPC/
Xwayland, no LLM; real seat hotplug/backpressure, full 100k and parents lacking
shortcut-inhibit protocol (use honest no-global-inhibition fallback) remain
unverified/documented. See `docs/contracts.md` §38, D97–D102/D116–D118 and the
`docs/evidence.md` record.

## Nested agent-desktop comparison court (D137; repeated paired trials D142)

`./lab/run nested-bench [--seed N] [--max-seconds N] [--trials N]` runs the
guest-only bounded comparison court inside the same QEMU TCG guest, parent
Hyprland 0.57.2, guest uinput/seatd and llvmpipe environment as `nested-court`
(`lab/nested_court.sh --mode bench`; bench coordinator
`src/backend/nested_bench.rs` behind non-default `nested-court`; no
production authority behavior/image pin change and no new crate; D142 later
changes this harness only). D137's historical single-run setup used the gated
`nested-bench` CLI arm/stub in `main.rs` (authority 37,962/38,600 SLOC,
stripped authority 3,678,296/3,680,000 B, deployment stripped
4,293,472/4,300,000 B, `budget-1798472545` PASS / `footprint-1798472591`
`budget_verdict=yes`); D142 leaves `main.rs` and production sources unchanged.
Both candidates use minimal raw setups (no Omarchy shell/adapter/Quickshell)
and the same unmodified staged `foot` marker workload at 1280×720 with the
same parent hidden-workspace rule. The Pikes nested baseline measures cold
startup (authority/outer/foot/total), process-tree RSS+PSS visible/hidden,
2 s idle CPU visible/hidden, visible uinput and target-bound control input
task, hidden target-bound task and parent workspace/focus, wrong-target
`not_focused` rejection, hidden placement stability and hidden nested
presenter SIGKILL recovery (detection, outer recreation, restored frame,
resumed typing, preserved inner PIDs/connections/placement). A nested
unmodified pinned Hyprland 0.57.2 reference runs in the same guest with
PR-style private-bus minimal Lua config using a private mount namespace and
`swap_nodes` `/dev/dri` device-node swap (parent DRM master/namespace
untouched; bounded `bind_owner`/`bind_free`/`hide_cards`/`hide_all_dri`
variants and DRM dumb/EGL-dmabuf probes are recorded in the receipt). If it
cannot map an outer window the receipt records `reference_status=SKIP|FAIL`
with exact bounded logs and `comparison_status=NOT_RUN_REFERENCE_*` and
computes **no ratios, wins or losses**. When it maps, the run emits
`COMPARED_QEMU_TCG_SYNTHETIC` ratios with explicit zero-denominator
semantics. D142 extends this to `--trials N` (default 10, 1..=64) isolated
alternating paired trials (even reference-first, odd Pikes-first), fresh
per-trial `<base>/trial-NN` runtime/fixtures/logs/markers, aggregate
medians/p95 nearest-rank/population SD/paired deltas/ratio-of-medians and
per-trial paired ratios over complete pairs only; incomplete pairs report
`NOT_RUN_INCOMPLETE_PAIRS` with no fabricated ratios/wins/losses. Final
fresh `nested-bench-1798482560` PASS 10/10 complete pairs (guest wall 426 s,
container 438 s, build 8 s, serial 150,362 B, memory.peak 2,194,862,080 B,
qemu_exit 0, OOM 0): 13 metric median wins for Pikes (startup_total median
2031.500 vs 5964 ms ratio 0.341; visible compositor PSS 15897 vs 130231 KiB
ratio 0.122; visible idle CPU 20 vs 315 ms ratio 0.063; etc.) and one honest
numeric loss for `hidden_idle_cpu_ms` (Pikes median 20 ms vs Hyprland 0 ms,
ratio `NOT_RUN_denominator_zero`, paired n=2 median 3.000, 8 zero-denominator
trials). Historical single-run `nested-bench-1798471974` remains recorded in
`docs/evidence.md`. Manifest bounds now `PIKES_NESTED_BENCH_TIMEOUT=1500`,
`PIKES_GUEST_NESTED_BENCH_TRIALS=10`,
`PIKES_GUEST_NESTED_BENCH_MAX_SECONDS=900`, and
`PIKES_GUEST_NESTED_BENCH_TIMEOUT=1020` (bench-mode timeout bug fixed).
Evidence is QEMU TCG/llvmpipe synthetic only, one guest, repeated paired
trials not hardware/native, not physical GPU/DRM/input/login or Omarchy shell
compatibility; Hyprland includes its full desktop compositor stack, private
dbus daemon and `hyprctl` foot dispatch while Pikes is minimal core without
shell/adapter; one inner foot workload; nested browser NOT RUN (not staged);
Hyprland hidden target-bound task remains NOT_RUN and recovery
`not_applicable` (capability differences, not a timing race). See
`docs/contracts.md` §47/§52, D137/D142 and the `docs/evidence.md` records.

## Layer-shell popups (D138)

D138 implements the layer-shell popup path needed before unmodified Omarchy
shell menus (`docs/contracts.md` §48): `xdg_surface.get_popup(parent=NULL)`
creates an unparented bounded hierarchy popup node (commit without a parent
posts `xdg_surface.not_constructed`), and
`zwlr_layer_surface_v1.get_popup` attaches it to a lazily created
`NodeRole::Layer` root before initial commit (same-client live validation;
invalid requests post `invalid_surface_state`; already-parented popups
rejected). Layer popups configure relative to the layer surface's placed
rectangle and constrain to the output rectangle (menus may extend over
panels), compose immediately above their layer surface within the layer band
(background < bottom < regular windows < top < overlay; later same-layer
surfaces remain above earlier popups), route pointer/popup-local coordinates,
support existing user-action-serial popup grabs/keyboard focus/dismissal and
`on_demand` click-to-focus into the parent layer, and retire with
`popup_done` in reverse creation order on layer unmap/destroy, wl_surface
destroy, client disconnect and lock (no stale unlock resurrection); layer
unmap retains the root for remap. Lock rejects/dismisses layer-popup commits
and grabs; worker SIGKILL recovery preserves the authority-owned popup scene
and client connection. No new crate, session field or separate popup
subsystem; `zwlr_layer_shell_v1` stays v4 (no v5 exclusive-edge).

Validation: `tests/layer_popups.rs` 10/10; `./lab/run test`
(`test-1798473837`) **404 passed / 0 failed / 39 ignored**; real-client
regressions `layer-court-1798473722` PASS (waybar + foot) and
`surface-hierarchy-court-1798473728` PASS; `fmt-1798473832` /
`clippy-1798473820` PASS; deliberate measured budget revision and gates
`budget-1798474048` PASS / `footprint-1798474060` `budget_verdict=yes`
(authority 38,413/38,600 SLOC, stripped 3,710,400/3,780,000 B; deployment
43,169/43,400 SLOC, stripped 4,325,576/4,400,000 B; ready RSS
5,024/6,144 KiB budget / 5,052 KiB baseline). Non-claims: software-headless
SHM/worker synthetic only; no real Omarchy/Quickshell shell menu court,
physical GPU/DRM/input/seat/login, full layer-shell/subsurfaces/IME;
layer-popup `reposition`/reactive reconstrain shares the existing geometry
path but lacks a dedicated layer test; depth-limit not directly tested (node
bound is). See `docs/contracts.md` §48, D138 and `docs/evidence.md`.

## Surface-local coordinates and popup/grab correctness (D139)

D139 spans two commits: `3432a92` introduces one pure allocation-free
`SurfaceMapping` in `src/core/surface.rs` (visible output rectangle +
surface-local origin; `InputRect` re-export) shared by placement,
hit-testing, pointer-local delivery, capture content coordinates and
authorized agent input, including tile-clamped WM mapping that preserves the
geometry origin and capture pixel ↔ physical/authorized-input
correspondence. `f9a73a4` fixes popup null-buffer lifecycle (initial/pre-map
`attach(NULL)` preserves node/configured/applied state and callbacks without
`popup_done`; a mapped popup unmaps/dismisses once; dismissed nodes never
resurrect), complete mixed popup+subsurface subtree retirement retaining the
layer root, layer-rooted popup subsurface input ordering, nested layer popup
output-rect constraint inheritance, hierarchy depth bounds on attach/pending
edges, and bounded paired key press/release single-use popup-grab
authorization where consuming one invalidates both and denied grabs dismiss
the popup subtree gracefully (structural violations keep `invalid_grab`).

Validation: coordinate commit artifacts `budget-1798476327` PASS,
`test-1798476205` PASS (410 passed / 0 failed / 39 ignored),
`capture-court-1798476278` PASS, `agent-input-court-1798476281` PASS,
`real-apps-court-1798476284` 10/10 PASS, `browser-court-1798476290` 9/9 PASS;
popup bundle `budget-1798477304` PASS, `footprint-1798477337`
`budget_verdict=yes`, `test-1798477340` **417 passed / 0 failed / 39 ignored**,
`layer-court-1798477207` PASS, `surface-hierarchy-court-1798477204` PASS,
`real-apps-court-1798477211` 10/10 PASS, `browser-court-1798477217` 9/9 PASS.
Deliberate measured `lab/budgets.env` revision: authority SLOC
38,600→**39,400**, deployment 43,400→**44,200**, unstripped authority
33,500,000→**34,000,000 B**; measured authority 38,744 SLOC in 42 files,
deployment 43,500, unstripped 33,566,088 B, stripped 3,739,936/3,780,000 B,
deployment stripped 4,355,112/4,400,000 B, ready RSS 5,196/6,144 KiB baseline
(recorded in the budget comment; final artifacts `budget-1798477304` ready
5,264 KiB / `footprint-1798477337` baseline 5,284 KiB stayed under the
ceiling). Non-claims: bounded software-headless SHM/worker synthetic only;
no real Omarchy/Quickshell shell, physical GPU/DRM/scanout or physical
input/seat/logind/VT/PAM. See `docs/contracts.md` §49, D139 and
`docs/evidence.md`.

## Capture bounds for 1080p+ windows (D140)

D140 (`5d4014a`) raises authorized window capture beyond the old
1024×1024/1,048,576-pixel ceiling with independent checked bounds in
`src/core/mod.rs`: `MAX_CAPTURE_DIM=4096`, `MAX_CAPTURE_PIXELS=8_388_608`,
PPM file ≤25,165,888 B (~24 MiB), worker transient working memory ≤~56 MiB
(xRGB compose + PPM), 4 pending captures and 64 MiB aggregate pending payload
metadata. Checked helpers are shared by authority, worker and IPC; the worker
rejects over-bound geometry before allocating/composing/writing output;
pending aggregate accounting rejects with `busy`; no authority pixel
allocation or permanent framebuffer is added; `capabilities.limits` schema
exposes `max_capture_dim`, `max_capture_pixels`, `max_capture_file_bytes`,
`max_capture_working_bytes`, `max_pending_captures` and
`max_pending_capture_bytes`. `tests/capture_window.rs` adds 4096×2049 pixel
overage via edge subsurfaces → `capture_too_large` (no fd/pixels/healthy
connection) and a full 1920×1080 PPM header/pixels/length/hash oracle with
`fresh_worker` and bounded idle RSS (printed `image_bytes=6220817
authority_rss_before_kib=16744 after=16752 worker_rss_before=23036
after=23100`).

Validation (fresh on committed tree): `budget-1798477945` PASS (authority
38,822/39,400 SLOC in 42 files, deployment 43,571/44,200, unstripped
33,571,856/34,000,000 B, stripped 3,739,608/3,780,000 B, deployment stripped
4,354,784/4,400,000 B, ready RSS 5,048/6,144 KiB, deps 64/70/125, renderer
1,936/1,980, adapter 1,599/1,600, nested presenter 1,214/1,225),
`footprint-1798477952` `budget_verdict=yes` with baseline RSS 5,184/6,144 KiB,
`test-1798477758` **422 passed / 0 failed / 39 ignored**,
`capture-court-1798477755` PASS, `agent-input-court-1798477823` PASS,
`real-apps-court-1798477879` 10/10 PASS; recorded `fmt-1798477739` and
`clippy-1798477725` PASS (cited as recorded, not rerun for this documentation
change). Non-claims: a direct >4096 dimension integration case is unreachable
(`MAX_SURFACE_DIM=4096` and layer validation rejects larger placed tiles), so
dimension overage is unit-covered while pixel overage is end-to-end;
bounded software-headless synthetic only; no physical GPU/capture/DRM
evidence and no real 4K application court. See `docs/contracts.md` §50, D140
and `docs/evidence.md`.

## Real-application oracles: capture-driven Chromium and real GTK layer-shell bar (D141)

D141 spans `6c0a7a9` and `cc4b6ef`, both test-only (`tests/browser_court.rs`,
`tests/fixtures/gtk_layer_bar.c`, `tests/real_apps_court.rs`; no production,
dependency, image or budget change). `tests/browser_court.rs` adds pure
captured-pixel helpers (`CapturedPixels`, `PixelRect`, 4-connected
`find_solid_color` with ±8 per-channel tolerance, `detect_dark_border`,
defensive size/density checks, `rect_pixel_diff`) and a capture-driven
form/menu scenario after Scenario 3: it captures a fresh 320x240 Chromium
frame, detects the input border, blue submit button, green custom toggle and
beta row `#cccccc` from pixels instead of scripted coordinates, types
`CaptureDriven7`, checks title plus localized input-rect pixel diff, clicks
the detected submit center, checks `submit=CaptureDriven7` plus hash/content
change, opens the custom menu via the detected toggle, clicks the detected
beta center and checks `custom=Two` with beta pixels gone; unrelated keys/
buttons/enters, `keys_down`/modifiers 0 and raw-leak list are verified. Final
`browser-court-1798478670` PASS 10/10 (`elapsed_ms=6367`, Chromium
159.0.8154.112, native select PASS, `agent_input_events=10`,
`typed_key_events=48`, `chromium_rss_kib=212488`, peak 235,200,512 B, oom 0;
detected `input=(125,30) submit=(65,70) toggle=(234,110) beta=(234,171)`;
recorded `fmt-1798478602`, `fmt-1798478666`, `clippy-1798478606` PASS).
`tests/fixtures/gtk_layer_bar.c` is a real GTK3 3.24.52 + gtk-layer-shell
0.10.1 layer bar compiled offline with gcc/pkg-config (`pikes-gtk-layer-bar`,
Top layer, anchors top+sides, 320x24, exclusive zone 24, keyboard OnDemand,
real `GtkMenu` `One`/`More` with real submenu `Sub A`/`Sub B`); new ignored
test `real_gtk_layer_shell_bar_menu_submenu_recovery` verifies layout/usable
`0,24,320,216`, exact bar pixels `#203040`/button `#2e7d32`, menu/submenu
scene geometry and constraint, item/Escape/outside-click dismissals, 5 menu
opens/2 submenu maps, byte-exact bar-only pixels, no resurrection, focus
return and hidden-scene worker SIGKILL recovery (`epoch 1->2`, worker
98->134, connection preserved, post-recovery `Sub B`). Final
`real-apps-court-1798481392` PASS 2/2: matrix summary 10/10 3379 ms plus
layer-bar 1743 ms (`toolkits=gtk3-3.24.52+gtk-layer-shell-0.10.1 bar=320x24
zone=24 menus=5 popup_layers=2 recovery_epoch=1->2`; recorded
`fmt-1798481366`, `fmt-1798481384`, `clippy-1798481389` PASS). Non-claims:
software-headless synthetic only; fixed local Chromium page/320x240/one
Chromium with CSS-color detection within ±8 plus defensive checks; GTK
fixture is not waybar/Quickshell/Mousepad/Chromium; `gtk-layer-shell` requests
width 0 for left+right anchors and Pikes configures 320x24; no physical GPU,
Firefox/Electron/general browser, nested/parent-hidden or full layer-shell/
toolkit coverage. See `docs/contracts.md` §44/§45/§51, D141 and
`docs/evidence.md`.

## Repeated alternating paired nested trials (D142)

D142 (`5582694`) extends the guest-only `nested-bench` harness
(`src/backend/nested_bench.rs`, `lab/nested_court.sh`, `lab/run`,
`lab/manifest.env`; no production authority, `src/main.rs`, image pin,
dependency or `lab/budgets.env` change) to `--trials N` default 10 (1..=64)
isolated alternating paired trials under `<base>/trial-NN` with fresh
runtime/fixtures/logs/markers (even reference-first, odd Pikes-first), bounded
cleanup/workspace restore, per-trial metric snapshots and aggregate statistics
over complete pairs only (median average of middle two for even n; p95
nearest-rank `ceil(0.95n)`, n=10=max; population SD divisor n; paired delta
Pikes−Hyprland; ratio-of-medians primary; per-trial paired ratio when
Hyprland>0 plus zero-denominator count). Reference SKIP/FAIL is recorded
honestly; Pikes failure stops; incomplete pairs report
`NOT_RUN_INCOMPLETE_PAIRS` with no fabricated ratios/wins/losses; timeout
fails with trial index/completed count. Manifest defaults:
`PIKES_NESTED_BENCH_TIMEOUT=1500`, `PIKES_GUEST_NESTED_BENCH_TRIALS=10`,
`PIKES_GUEST_NESTED_BENCH_MAX_SECONDS=900`,
`PIKES_GUEST_NESTED_BENCH_TIMEOUT=1020`; bench-mode timeout bug fixed. Receipt
schema `nested-bench/1` adds trial counts/aggregate metrics/compact
`trial_records`; bounded 49-column `nested-bench-trials.tsv` and copied
`trial-NN-hypr-nested-attempt-M.log`; `NON_CLAIMS` updated to
`repeated_paired_trials_same_single_guest_not_hardware`. Final fresh
`nested-bench-1798482560` PASS 10/10 complete pairs (guest_wall 426 s,
container 438 s, build 8 s, serial 150,362 B, memory.peak 2,194,862,080 B,
qemu_exit 0, timed_out no, OOM kills 0). Aggregate n=10 medians Pikes vs
Hyprland: startup_total 2031.500 vs 5964 ms (ratio 0.341; paired 0.353
[0.174..0.646]); startup_outer 1485.500 vs 4393.500 ms (0.338);
visible_startup_peak_pss 22603.500 vs 132043 KiB (0.171); visible_total_rss
38650 vs 173344 KiB (0.223); visible_total_pss 22756 vs 136704 KiB (0.166);
visible_compositor_rss 27052 vs 161488 KiB (0.168); visible_compositor_pss
15897 vs 130231 KiB (0.122); visible_idle_cpu_ms 20 vs 315 (0.063);
visible_uinput_task_ms 10 vs 120 (0.083); hidden_total_rss 46344 vs 177780
KiB (0.261); hidden_total_pss 30065 vs 141174 KiB (0.213);
hidden_compositor_rss 34702 vs 165890 KiB (0.209); hidden_compositor_pss
23166.500 vs 134657 KiB (0.172); hidden_idle_cpu_ms Pikes 20 ms vs Hyprland
0 ms, ratio `NOT_RUN_denominator_zero` (paired n=2 median 3.000
[3.000..3.000], zero-denom trials 8) → honest numeric LOSS. Functional counts
10/10: Pikes visible_uinput_task_ok, visible_control_task_ok, hidden_task_ok,
hidden_stable, hidden_task_parent_focus_unchanged, wrong_target_rejected,
wrong_target_wrong_window_delivery=no, wrong_target_proof_unchanged,
recovery_status=PASS, recovery_latest_inner_restored_byte_exact,
recovery_inner_connection_preserved, recovery_no_client_reconnect,
recovery_hidden_placement_preserved; Hyprland visible_uinput_task_ok,
hidden_focus_unchanged, hidden_focus_stolen=no,
hidden_task_parent_focus_unchanged, hidden_alive, hidden_foot_alive,
hidden_rule_installed, recovery_outer_window_gone,
recovery_inner_session_lost; Hyprland hidden target-bound task NOT_RUN all
trials, recovery `not_applicable`. Recorded `fmt-1798482551`,
`clippy-1798482553`, `shell-1798482553` PASS; smoke
`nested-bench-1798481944` PASS 2/2; initial full `nested-bench-1798482067`
PASS 10/10. Non-claims: one synthetic QEMU TCG llvmpipe guest, same parent
Hyprland 0.57.2, one foot workload, no browser/Omarchy shell/adapter, not
hardware/native; Hyprland reference includes full compositor stack/private
dbus/`hyprctl` foot dispatch, Pikes minimal core; p95 nearest-rank n=10
equals max; documented asymmetries. See `docs/contracts.md` §47/§52, D142 and
`docs/evidence.md`.

## Unmodified Omarchy shell bring-up court (D143)

D143 (`2859d84`) is test-only in `tests/omarchy_court.rs` (no production/
adapter/worker, dependency, image or budget change): new ignored test
`unmodified_omarchy_shell_layer_ipc_menu_worker_recovery` (run by
`./lab/run omarchy-court`) launches the actual unmodified pinned
`/usr/share/omarchy/shell` via `quickshell -n -p /usr/share/omarchy/shell`
against Pikes `--wm --theme` on software-headless 320x240 with isolated
HOME/XDG/runtime, `OMARCHY_PATH=/usr/share/omarchy`, and direct
`qs ipc -n -p /usr/share/omarchy/shell call --` (not the `omarchy-shell` CLI
because the pinned image lacks `socat`). Verified: four startup layers with
usable `0,26,320,214` (bar `1:2` Top anchors=13 req 0x26 zone=26 geom
0,0,320,26 keyboard=0 ns_len=11 `omarchy-bar`; bottom `1:4` Bottom anchors=13
req 0x39 zone=-1 geom 320x39 ns_len=16; background `1:6` Background anchors=15
geom 320x240 ns_len=18; panel `1:8` Top anchors=11 req 399x0 zone=-1 geom
-79,0,399x240 ns_len=21); ping `ok`, 44 plugins, `omarchy.bar`
enabled+active, `omarchy.menu` enabled/known kind `menu`; toggle opens real
Overlay layer `1:10` (layer=3, anchors=15, req 0x0, zone=-1, keyboard=1, geom
0,0,320,240, ns_len=12 `omarchy-menu`) at highest scene stack index 4 kind
overlay, output hash changes (`0x1907840007c5b6ab` → `0xa68f06dce29e521b`, bar
non-bg 5656, full non-bg 29964, distinct colors 538), overlay render checks
pass; hide returns to 4 layers/base scene/baseline hash; reopen works. Worker
SIGKILL with menu open: epoch 1→2, worker PID 124→1871, shell PID 125
unchanged, accepted/active/connection ids 6/1/1 unchanged, layout/scene match
pre-kill, recovered output epoch 2 byte-exact `diff_pixels=0` with no client
commit, `commits` 44→44, `scene_generation` 46→46, `recovery_recover_us=6412`,
post-recovery ping/hide/reopen/hide ok. Shell log clean of fatal errors with
counted expected warnings: Hyprland signature unset=1, Hyprland IPC errors=6,
`hyprctl` missing=4, DBus unavailable=8, PipeWire=1, network=1, `python3`
missing=25, `inotifywait` missing=1, theme state=1, Qt ABI mismatch=1;
`socat_present=false`, `omarchy_shell_cli_used=false`, descendants reaped,
session quit, `elapsed_ms=2479`. Final `omarchy-court-1798483632` PASS 2/2
(`test result: ok. 2 passed; 0 failed`), container 4 s, peak 259,010,560 B,
oom 0; earlier `omarchy-court-1798483578` PASS 2/2; `doctor-1798483466`,
`fmt-1798483575`, `clippy-1798483577`, `fmt-1798483620`,
`fmt-1798483629` PASS; default suite `test-1798483713` **422 passed / 0
failed / 41 ignored** (ignored 39→41 for new ignored tests in `real_apps_court`
and `omarchy_court`). Non-claims/gaps: not a full Omarchy desktop;
`HYPRLAND_INSTANCE_SIGNATURE` unset and `hyprctl` absent, so
`Quickshell.Hyprland` monitors/workspaces/toplevels/active-window, dock,
global shortcuts, dispatch and `hyprctl` commands NOT RUN; `omarchy-shell` CLI
not used (no `socat`); no DBus/PipeWire/NetworkManager/UPower/PAM/polkit/
network/audio/tray, no `python3`/agent collectors; no physical GPU/DRM/input/
seat/login; menu overlay layer/scene/output observed but full menu item
functionality NOT verified because Hyprland IPC is absent; synthetic keyboard
Escape NOT RUN; pinned unmodified Omarchy shell 4.6.3 tree at 320x240
software-headless only. See `docs/contracts.md` §28/§53, D143 and
`docs/evidence.md`.

## External Hyprland IPC adapter and real-shell IPC court (D144)

D144 spans `3d77332`/`67da531`/`abae9d3`: `omarchy-state` is extended
additively (v=1 unchanged: `session_id`, `output_name=HEADLESS-1`,
`output_width`, `output_height`, `output_scale=1`, and per-window
`window_meta=<conn:surf>,<window_id>,<floating>,<fullscreen>` immediately after
each `window=` line with atomic truncation so a window without meta is never
emitted; the old adapter parser ignores additive keys); closed typed ctl
commands `omarchy-focus-window ID`, `omarchy-focus-direction left|right|up|down`,
`omarchy-move-window ID WORKSPACE [follow|nofollow]`, `omarchy-close-window ID`,
`omarchy-toggle-float ID`, `omarchy-toggle-fullscreen ID` reuse `WmCommand`/
`Direction`, the shared WM/lock guard, strict parsing and unknown/non-WM/id
rejection (`err wm disabled`/`err locked`/`err unknown window`;
`tests/omarchy_commands.rs`). A standalone std-only external adapter
`pikes-compat-hypr` (`src/bin/pikes-compat-hypr.rs` + pure
`src/compat_adapter/hypr_ipc.rs`; no `pikes::`, I/O/process, Lua or shell
execution) serves only the closed `.socket.sock` `j/status`/`j/monitors`/
`j/workspaces`/`j/clients` responses, a closed dispatch mapping
(`o.workspaces.focus`, `hl.dsp.focus` workspace/monitor/window/direction,
`hl.dsp.window.set_prop(no_anim)` no-op/move/close/float/fullscreen) and bounded
`.socket2.sock` events (no initial replay; deterministic ordering; sanitized
titles/classes; `createworkspacev2` before window/workspace events,
`focusedmon`/`workspacev2`, `openwindow`, `activewindowv2` incl. empty
focus-clear, `movewindowv2`, `changefloatingmode`, `windowtitlev2`,
`fullscreen`, `configreloaded`, `destroyworkspacev2`; `session_id` change
closes previous windows + `configreloaded`). CLI
`--runtime-dir DIR --signature SIG [--interval-ms N] [--log PATH]`; signature
1..=64 `[A-Za-z0-9._-]`; interval 20..=1000 strictly; socket dir strictly
`<XDG_RUNTIME_DIR>/hypr/<SIG>` (absolute runtime dir required, no `/tmp`
fallback), dirs 0700/sockets 0600, symlink/dir collisions refused, stale socket
unlink/rebind; initial bounded `omarchy-state` fetch, 2 s ctl timeout/64 KiB
cap; single-threaded nonblocking loops; request max 4096 B, one
request/connection, Quickshell-like no-EOF-required response in one write no
trailing newline, balanced-parenthesis dispatch completion; event clients max
8/nonblocking/64 KiB queue/slow-or-overflow drop; log ≤64 KiB closed tokens
(no titles/app_ids/raw expressions). Explicitly rejects relative/special/named
workspaces, `maximized`, unknown/extra/duplicate fields, escapes, control
chars, multiline Lua functions, `hl.dsp.layout/global/exec_cmd`,
`alter_zorder/pin/tag/resize/center`, `hl.config/hl.window_rule/eval`, raw
shell/`hyprctl` strings, arbitrary text and unknown addresses; lock check before
dispatch + authority lock guard. Default `tests/hypr_ipc_adapter.rs` covers raw
Quickshell-style sockets against the real authority/WM/lock fixture including
stale-socket restart and lock refusal, but not real Quickshell (separate
court). `tests/omarchy_court.rs` adds ignored
`unmodified_omarchy_shell_consumes_external_hyprland_ipc_adapter` (existing slice
and D143 tests unchanged), final `omarchy-court-1798487378` PASS 3/0 (25.74 s,
container 27 s, peak 290,684,928 B, oom 0; artifact
`lab/artifacts/omarchy-court-1798487378/omarchy-court-real-omarchy-shell-hyprland-ipc.txt`):
real unmodified pinned shell + `Quickshell.Hyprland` with signature
`pikes-hypr-court`, `j/status` exact, `j/monitors` HEADLESS-1 320x240 focused
active 1 reserved `[0,0,0,0]` before shell / `[0,26,0,0]` after exclusive zone,
`j/workspaces` workspace 1, `j/clients` []; 5 settled base layers/usable
`0,26,320,214`: bar Top(2) order 0 anchors 13 req 0x26 zone 26 geom 0,0 320x26
ns_len 11; bottom Bottom(1) order 1 anchors 13 req 0x39 zone -1 geom 0,0 320x39
ns_len 16; background Background(0) order 2 anchors 15 geom 320x240 ns_len 18;
notifications panel Overlay(3) order 3/4 anchors 11 req 399x0 zone -1 geom
-79,0 399x240 ns_len 21; dock Top(2) order 3/4 anchors 14 req 0x207 zone 0 geom
0,33 320x207 ns_len 12 (`omarchy-dock`); panel/dock async insertion order may
swap and notifications may remap after fullscreen toggle (test re-reads settled
layout/scene and asserts distinct insertion slots 0..=4); dock maps and panel
moves to Overlay because IPC supplies monitor/workspace state and startup
completes (D143 had 4 layers without IPC). `qs ipc shell ping`=ok, 44 plugins,
`omarchy.bar` enabled+active; shell log clean of fatal errors with
`warn_hyprland_instance_signature_unset=0`, `warn_hyprland_ipc_errors=0`,
missing-hyprland-socket warning 0 and expected gaps `hyprctl=8`,
global-shortcut=46, DBus=8, PipeWire=1, network=1, `python3`=25,
`inotifywait`=1, theme-state=1, Qt ABI=1 (warning counts may vary). Workspace
IPC `dispatch o.workspaces.focus(2, "HEADLESS-1")` -> ok, authority workspace 2,
`j/monitors` active 2, `j/workspaces` ws2 windows 0/no ws1, events
`createworkspacev2>>2,2|focusedmon>>HEADLESS-1,2|workspacev2>>2,2|destroyworkspacev2>>1,1`
(plus initial `configreloaded>>` on usable change), shell bar band/output
changes (`initial_output_hash=0x77a7b65bccdbeb0f`, initial bar band
`0x1c73b2cc78b46a98`, ws2 bar `0x45be648c3549333f`, ws2 output
`0xe71d6e12e30a84dc`); `dispatch hl.dsp.focus({ workspace = "1" })` -> ok and
shell returned byte-exact to initial hash `0x77a7b65bccdbeb0f`; minute-rollover
alignment helper may sleep up to 10 s near a boundary (bounded). Window path:
real `WmFixtureClient` key `45:11`, `window_id=2`, address `0x2`, title
`pikes-hypr-title`, app_id `pikes.hypr`; authority WM tiled at `0,26` 320x214
configured active; `j/clients`/`j/workspaces` fields; events
`openwindow>>0x2,1,pikes.hypr,pikes-hypr-title`, `activewindowv2>>0x2`; output
diff exactly 68,480 px = 320x214 and exact HYPR_WIN_COL pixels;
`window_bar_changed=false` honestly (workspace 1 already active/full-opacity
slot; bar stats valid); verified focus, `set_prop no_anim` no-op, move
follow/nofollow, float toggle, fullscreen toggle (`fullscreen>>1`/`0`), close
(`closewindow>>0x2`), refusals (`exec_cmd`, special workspace, unknown address,
multiline -> non-ok, no pwn file `/tmp/pikes-hypr-ipc-court-pwned`, state
unchanged, shell alive), real `LockFixtureClient` lock (adapter reads answered,
mutating dispatch `err locked`, state unchanged, unlock restored scene,
shell/adapter PIDs unchanged). Menu + worker recovery: menu overlay opened/
hidden with IPC; worker SIGKILL with menu open: epoch 1->2, worker pid
131->1683, shell pid 133 unchanged, adapter pid 132 unchanged,
`active_connections=1`/`active_connection_ids=1`; layout/scene restored;
recovered output byte-exact `diff_pixels=0` (hash `0x123434f228651bb2`),
`recover_us=5405`, `detect_us=0`; commits 86->101 and scene_generation 95->110
(shell committed frames during/after recovery; do not claim no client commit);
accepted connections grew 45->47 due transient unmodified-shell Wayland
connections during recovery (test asserts non-regression plus unchanged active
ids; initial accepted connections=22). Post-recovery adapter requests, ping,
menu hide/reopen, workspace 2 dispatch and bar reaction ok.
Validation: `fmt-1798485355`/`clippy-1798485360`/`shell-1798485376`(4)/
`shell-1798485386`(3 old adapter)/`test-1798485389` 426/0/41;
`fmt-1798486460`/`clippy-1798486462`/`shell-1798486463`(2 integration + 10
unit)/`test-1798486467` 439/0/41 pre-court; `budget-1798486526` PASS,
`footprint-1798486537` `budget_verdict=yes`; `fmt-1798487375`/
`clippy-1798487377` PASS, `omarchy-court-1798487378` PASS 3/0,
`test-1798487408` 439/0/42. Measured `budget-1798486526`/`footprint-1798486537`:
authority 38,965/39,400 SLOC in 42 files, renderer 1,936/1,980, nested
presenter 1,214/1,225, adapter Rust 3,466/3,550 (Lua 1,599 + Hyprland 1,867:
hypr_ipc 1,200 + bin 667), shim 753/800, deployment 45,581/46,400; authority
unstripped 33,604,168/34,000,000 B and stripped 3,748,536/3,780,000 B; Lua
adapter 2,074,800/2,500,000 and 615,176/1,048,576 B; Hyprland adapter
1,708,912/1,760,000 and 492,704/512,000 B; deployment stripped
4,856,416/4,950,000 B; ready RSS 4,876/6,144 budget / 5,004/6,144 baseline;
idle CPU 0/10,000,000 ns, ctx 0/20; deps 64/70/125; Hyprland adapter ldd same
four libs, no Lua linkage. Deliberate `lab/budgets.env` revisions:
`ADAPTER_RUST_SLOC_BUDGET` 1,600->3,550, `DEPLOYMENT_SLOC_BUDGET`
44,200->46,400, `DEPLOYMENT_STRIPPED_BYTES_BUDGET` 4,400,000->4,950,000, new
`HYPR_ADAPTER_BINARY_UNSTRIPPED_BYTES_BUDGET=1,760,000` and
`HYPR_ADAPTER_BINARY_STRIPPED_BYTES_BUDGET=512,000`; authority SLOC/binary
ceilings unchanged; no code moved/excluded to game counters; no new crate/deps.
Non-claims: `bar_pointer_click=NOT_RUN`; no `hyprctl` binary/commands; no
ToplevelManager/foreign-toplevel/`hyprland_toplevel_mapping_v1`/
`hyprland_focus_grab_v1`/`hyprland_global_shortcuts_v1` protocols; no
`startup-cover.sock` adapter; no DBus/PipeWire/NetworkManager/UPower/PAM/
polkit/network/audio/tray or `python3`/agent collectors; no physical
GPU/DRM/input/seat/login; software-headless 320x240 only; menu overlay layer/
scene/output observed but full menu item functionality not exercised; no full
desktop/drop-in certification. D143 scope remains distinct (4 layers, signature
unset, `hyprctl` absent). See `docs/contracts.md` §54 and `docs/evidence.md`
D144.

## Client-only CLI presentation (D145)

D145 spans `6ff4550`/`164151c` and lives only in the binary (`src/cli/**`;
`src/lib.rs` never links it): `pikes status`, `pikes wait`,
`pikes events --follow/--jsonl` and `pikes watch` poll existing read-only
endpoints and add no authority protocol, watcher, thread, queue or steady-state
work. Existing `events` without `--follow/--jsonl` and all other control CLI
commands/canonical `--json` outputs are unchanged. Terminal policy:
`--color auto|always|never`, `NO_COLOR`, `TERM=dumb` ASCII/plain fallback,
`--no-animation`, TTY auto pretty for `status`/`watch`, plain stable key=value
for non-TTY, no ANSI/spinner in `--json`/`--jsonl`, sanitized display text
(control/ESC stripping), strict `ms|s|m` durations, TTY-only delayed (~120ms,
~8Hz) ASCII spinner without percentages, no raw mode/cursor hide/alternate
screen. `status` fails closed on missing lock state; `wait` prints structured
success, `superseded` (exit 2), `resync_required` (exit 1) or explicit
`timeout` (exit 124, not proof of failure); `events --jsonl` emits canonical
event records and explicit `{"type":"resync",...}` control lines on history
gaps, human follow warnings go to stderr; `watch` dedupes changed frames.
Validation: `fmt-1798489414`, `clippy-1798489346`, `shell-1798489354` (15
integration), `shell-1798489360` (28 unit), `test-1798489419` **483 passed /
0 failed / 42 ignored**, `budget-1798489466` PASS, `footprint-1798489489`
`budget_verdict=yes`; status slice `test-1798488543` 461/0/42,
`budget-1798488592`, `footprint-1798488609`.

Measured `budget-1798489466`/`footprint-1798489489`: client presentation
**2,261/2,360 SLOC** (`wait.rs` 856, `status.rs` 430, `events.rs` 381,
`mod.rs` 249, `style.rs` 206, `watch.rs` 139; 99 headroom ~4.4%); authority
**38,993/39,400 SLOC** (42 files, 407 headroom; `control_cli.rs` 1,243/1,260;
+17 main/control_cli wiring); renderer 1,936/1,980; nested presenter
1,214/1,225; adapter Rust 3,466/3,550; deployment **47,870/48,000**
(38,993+1,936+1,214+3,466+2,261; 130 headroom); authority unstripped
**34,268,824/35,650,000 B** (revised; ~4.0% headroom), stripped
**3,877,064/3,920,000 B** (unchanged ceiling; 42,936 B ~1.1% headroom); Lua
adapter 2,074,800/2,500,000 and 615,176/1,048,576 B; Hyprland adapter
1,708,912/1,760,000 and 492,704/512,000 B; deployment stripped
**4,984,944/5,185,000 B** (revised; ~4.0% headroom); ready RSS 4,900/6,144
budget / 5,104/6,144 baseline; idle CPU 0/10,000,000 ns, ctx 0/20; deps
64/70/125. Deliberate measured `lab/budgets.env` revisions: status slice
`DEPLOYMENT_SLOC_BUDGET` 46,400->48,000, `CLIENT_PRESENTATION_SLOC_BUDGET` new
795, `BINARY_STRIPPED_BYTES_BUDGET` 3,780,000->3,920,000 B; extension
`CLIENT_PRESENTATION_SLOC_BUDGET` 795->2,360,
`BINARY_UNSTRIPPED_BYTES_BUDGET` 34,000,000->35,650,000 B,
`DEPLOYMENT_STRIPPED_BYTES_BUDGET` 4,950,000->5,185,000 B; authority/
renderer/nested/adapter/RSS ceilings unchanged; no code moved/excluded to game
counters and no new crate/dependency. Client presentation is compiled into the
pikes binary, not the authority hot path/state; separate SLOC accounting keeps
it out of trusted authority totals while deployment SLOC/footprint includes it.

Non-claims: interactive PTY/TTY auto pretty+spinner path NOT RUN in a PTY
(policy/spinner unit-tested; `--color always`/non-TTY integration tested); no
full-screen TTY dashboard; no session discovery (`--runtime-dir` required);
pre-existing control commands keep original plain/TTY output (reviewed
dry-run/apply/inspect layouts not rewritten); no shell completions or
per-command help for pre-existing commands; Ctrl+C uses default signal
termination (no explicit handler; no raw mode/cursor hide/alternate screen;
spinner line cleared on normal completion); `wait --for worker-confirmed`
observes only retained/future bounded journal events (ring retention; resync
explicit); `pikes-status/1`, `pikes-wait/1`, `pikes-watch/1` are client-derived
convenience schemas, not canonical authority control schemas. See
`docs/control-plane.md`, `docs/contracts.md` §55, `docs/decisions.md` D145 and
`docs/evidence.md` D145.

## Lab usage

Everything builds/tests inside the bounded Docker lab; do not run Cargo on the
host. There is no Python anywhere.

```sh
./lab/run doctor     # verify Docker, cgroup limits, host reserve, pins, isolation
./lab/run build      # cargo build --locked --offline (bounded, network disabled)
./lab/run test       # unit + boundary + integration + hostile + faults + bench + app_protocol + wm + layer_shell + layer_popups + session_lock + input_source + fallback + omarchy_adapter + session_supervisor + diagnose + control_plane + surface_hierarchy + presenter_nested + omarchy_commands + hypr_ipc_adapter + cli_presentation tests with --features lab-hooks (483 passed + 42 ignored; court/extended targets ignored; current test-1798489419). Production ./lab/run build has no lab hooks; direct cargo test without the feature skips/does not satisfy hook-dependent tests.
./lab/run app-court  # M1.1 real unmodified foot terminal app court with worker-kill state preservation
./lab/run real-apps-court # D133/D141 bounded offline-compiled real GTK3 3.24.52 + Qt6 6.12.1 fixture workload court plus D141 real GTK3 + gtk-layer-shell 0.10.1 layer-bar menu/submenu/null-buffer/worker-recovery oracle (form/popup/clipboard/animation/worker-kill/stale-target/lock/redaction; software-headless; matrix NOT Chromium/Firefox/Electron/nested/physical; timeout PIKES_REAL_APPS_COURT_TIMEOUT=420)
./lab/run browser-image [--force] # explicit bounded network phase: build/verify optional pinned Chromium 159.0.8154.112 browser layer on the primary image (primary/compat pins unchanged; no Python)
./lab/run browser-court # offline bounded real unmodified Chromium workload court on the optional pinned browser layer (startup/map/capture, form fill, capture-driven detected controls form+menu scenario D141, native select popup + custom menu, wl-paste/wl-copy clipboard, animation, worker-kill recovery, stale target, lock, redaction; software-headless 320x240 fixed file page; NOT Firefox/Electron/nested/physical/general browser; timeout PIKES_BROWSER_COURT_TIMEOUT=600)
./lab/run wm-court   # M1.2 minimal authority tiling/focus/workspace court with real foot terminals + worker-kill recovery
./lab/run layer-court # M1.3 real unmodified waybar panel + Omarchy theme + foot terminal; exclusive zone/stacking/input + worker-kill survival
./lab/run lock-court  # M1.4 fail-closed ext-session-lock court: real foot/waybar lock/input/unlock, lock-client SIGKILL, worker kills/stale/duplicate/saturation, authenticated takeover/quarantine fence (feature lock-fixture)
./lab/run fallback-court  # D51/D54 bounded accelerated-to-software presenter fallback court: real foot/waybar under accelerated-gl (llvmpipe), startup/runtime/lock/lock-engagement/failure-rate fallback, connection/scene/input/lock preservation (non-default accelerated-gl + lab-hooks)
./lab/run footprint  # default release (no lab-hooks) unstripped vs stripped size, ldd, dependency counts, hook-string/flag/ctl absence, read-only diagnose/export checks and authority RSS baseline
./lab/run omarchy-court  # M1.5 native Omarchy adapter + real Quickshell 0.3.2 QML shell slice + two real foot terminals + lock fixture (theme/focus/workspace pixels, pointer-click workspace switch, idle/active/locked worker kills, unchanged PIDs/connections) plus D143 bounded unmodified pinned /usr/share/omarchy/shell bring-up (4 layers/usable 0,26,320,214, qs ipc ping/listPlugins 44, omarchy.bar/menu, overlay layer 1:10, hide/reopen, worker SIGKILL recovery epoch 1->2 byte-exact) and D144 external closed Hyprland IPC adapter real-shell court (signature pikes-hypr-court, 5 settled layers incl dock omarchy-dock/notifications panel Overlay, Quickshell.Hyprland connected, j/status/monitors/workspaces/clients, closed dispatch mapping, bounded .socket2.sock events, workspace/window/lock/refusals/menu/worker SIGKILL recovery diff_pixels=0 with unchanged shell/adapter PIDs/active connection ids; explicit no hyprctl binary/commands, foreign-toplevel/mapping/focus-grab/global-shortcut protocol, startup-cover, DBus/PipeWire/service, full menu-item/bar_pointer_click gaps; feature lock-fixture)
./lab/run omarchy    # alias for omarchy-court
./lab/run control-plane-court  # P1 canonical six-operation control protocol + reversible layout transaction court: capabilities/inspect/events/validate/apply/rollback, gen/stale/lock rejection, applied vs presented-verified with presentation_superseded binding, worker recovery, byte-exact rollback, A→B→A supersession and lock-before-presentation (real foot + deterministic fixtures), hostile/bounded requests (feature lock-fixture,lab-hooks)
./lab/run session-fallback-court  # P0 simplified session-supervisor contract court (13 scenarios): fresh-auth startup fallback + role-specific production env/user XDG_RUNTIME_DIR ownership, reauth after lock/session start, non-destructive missed probes, retirement proof/stubborn survivor, fallback failure bounded, authorized hung termination, spawn-failed taxonomy, unique per-launch runtime namespace, early-exit positive-proof contradiction matrix, bounded retired-launch retention (feature lock-fixture,lab-hooks; labeled contract test, NOT real Hyprland execution)
./lab/run compat-image  # explicit bounded network phase: build/verify optional pinned Hyprland 0.57.2 reference layer (primary image unchanged)
./lab/run compat-court [--mode self-test|reference|guest|pikes|compare|all]  # differential compatibility court foundation: fixture self-test (harness only), real pinned Hyprland container/guest attempt, Pikes observation, manifest-classified typed comparison (diagnostic)
./lab/run compat-gate [--self-test | --reference PATH --pikes PATH [--behavioral-evidence PATH]]  # fail-closed release compatibility gate (compat-requirements/3 predicates, compat-compare/4, compat-gate/2 + fresh paired-court provenance): required-row DIFF/UNKNOWN/missing/behavior-not-proven/provenance-invalid/version-below-floor, unclassified rows, or empty/incomplete/malformed observations/reports FAIL; --self-test is fixture-only harness contract
./lab/run compat-behavior  # executable behavioral court contracts for required behavioral rows; reports honest OPEN until real end-to-end probes execute (presence is never a pass)
./lab/run seat-court  # M1.4 guest-only seat broker + virtual-device kernel input court (uinput/evdev in QEMU TCG; lock isolation, broker restart, worker kill; feature seat-court)
./lab/run nested-court [--seed N] [--max-seconds N]  # replaceable nested 1280x720 parent-Wayland presenter court in pinned QEMU TCG guest: real Hyprland 0.57.2 parent + virtio-gpu/llvmpipe + guest uinput/evdev + guest seatd, real foot terminals + deterministic client, parent keyboard/pointer/shortcuts, stable per-session app_id + parent window rule hidden placement (no court hyprctl move) across repeated hidden kills, genuine hidden+visible SIGSTOP stall detection with old-worker SIGCONT fencing, six worker SIGKILLs across scenarios with inner-session preservation vs outer-window recreation, two hidden-presenter hide/show cycles via parent workspace switch (callback-only informational visibility, bounded pending/coalescing, idle CPU/RSS, byte-exact latest on show, no restart/window recreation) + SIGKILL-while-hidden recovery, per-epoch input token fencing, intentional parent-close/Ctrl+Alt+Escape no-respawn + explicit `restart-presenter`, focused scoped shortcut inhibition/release-on-close, parent-presentation-confirmed evidence (never physical), inner lock isolation (not parent-desktop security), external Lua binding launch/recovery, log-redaction scan, screenshots/transcript artifacts (features nested-court,lab-hooks; 900 s bound)
./lab/run nested-bench [--seed N] [--max-seconds N] [--trials N]  # D137/D142 guest-only bounded nested agent-desktop comparison court in the same parent Hyprland 0.57.2 + uinput + llvmpipe QEMU TCG guest: nested Pikes baseline vs nested pinned Hyprland 0.57.2 PR-style reference (private-namespace swap_nodes DRM device-node binding), default 10 alternating isolated paired trials (1..=64) with per-trial fresh state, aggregate medians/p95/population SD/deltas and honest wins/losses (incomplete pairs NOT_RUN_INCOMPLETE_PAIRS, no fabricated ratios; reference SKIP/FAIL recorded honestly); emits reference PASS/COMPARED_QEMU_TCG_SYNTHETIC or honest SKIP/FAIL; synthetic guest only (one guest, one foot workload, no browser/shell/adapter), not native performance/physical; manifest PIKES_NESTED_BENCH_TIMEOUT=1500, guest max 900 s, guest timeout 1020 s, trials 10
./lab/run faults     # seeded 100+ recovery court (copy and arena transports)
./lab/run faults-extended [--suite headless|wm|integrated|all] [--shard S] [--shards N] [--max-seconds S] [--timeout S] [--debug]
                     # separately invoked 100,000-recovery headless (default), WM-enabled or integrated new-path suite (release; receipts)
./lab/run primitives-campaign [--shard S] [--shards N] [--max-seconds S] [--timeout S] [--debug]
                     # dedicated 100,000-recovery primitives campaign (input 30k/capture 25k/clipboard 25k/lock-hidden 20k; new ignored court; release+lab-hooks; receipts; existing faults-extended suites unchanged)
./lab/run bench      # release benchmark + microbenchmarks + single/multi-window WM workload courts (17 tests, incl. workload15 large-workspace content/layout + attached adapter CPU)
./lab/run oom-court  # disposable 64 MiB cgroup OOM classification court
./lab/run reserve-selftest  # budget/headroom formula with mocked small hosts
./lab/run fmt        # cargo fmt --check
./lab/run fmt-fix    # cargo fmt --all in the bounded container (repo writable)
./lab/run clippy     # cargo clippy --all-targets -- -D warnings
./lab/run seam       # offline feature-gated accelerated-seam clippy + probe/boundary tests
./lab/run gl-seam    # feature-gated software-GL worker pixel/recovery/control court + egl_probe test (non-default accelerated-gl)
./lab/run egl-caps   # feature-gated read-only EGL/software capability probe (no devices, network none)
./lab/run drm-smithay-seam  # guest-only offline Smithay DRM stack seam experiment (feature drm-smithay-seam)
./lab/run drm-session-court [--seed N] [--count N] [--max-seconds N] [--fault-matrix] [--keeper-pending]  # integrated guest session court (feature drm-session-court)
./lab/run drm-wb-crash [--case ID]  # deterministic VKMS writeback pending-job boundary guest fixture (18 fixed cases incl. 5 keeper-source cases; feature drm-session-court)
./lab/run shell -- sh -c '...'   # read-only command inside the bounded container
./lab/run clean [--image] [--target] [--cargo]
```

Session/worker options include `--wm` (opt-in minimal keyboard tiling/focus/
workspace mode; default unmanaged), `--theme PATH` (bounded three-key Omarchy
`colors.toml` root background; worker `--background RRGGBB|#RRGGBB`), `--snapshot-transport copy|mapped|arena`
(default `copy`), `--presenter software|accelerated|auto|guest|nested` on `session`
(default `software`; `accelerated` requires the non-default `accelerated-gl`
feature and falls back once to software on startup/3-consecutive-failure/
5-failures-in-60 s-budget criteria; `auto` resolves accelerated only when
compiled with the feature; `guest` requires the non-default
`drm-session-court` feature with `--snapshot-transport copy`; `nested`
requires the non-default `nested-presenter` feature and fixed
`--output-size 1280x720` (no runtime resize) and uses the parent compositor
from inherited `WAYLAND_DISPLAY`; `--input-source` is default fail-closed and
accepts broker identity only via bounded `--trusted-input-source PATH`
allowlist entries; the lab-only `--test-presenter-fail MODE[:KIND][:COUNT]`
hook requires the non-default `lab-hooks` feature; `--presenter software|accelerated|guest|nested`
on `worker`, with `--input-socket PATH` passed only for the trusted nested
input-source bridge),
`pikes session-supervisor --runtime-root DIR [--freshly-authenticated-startup]
[--authority PATH] [--authority-arg ARG]... [--fallback PATH]
[--fallback-arg ARG]... [--fallback-ready-file NAME]
[--authorized-terminate-unresponsive-ms N] [--isolated-test-env]`
(also argv0 alias `pikes-session`; separate bounded supervisor for a unique
per-launch runtime namespace, preserved user session env/`XDG_RUNTIME_DIR` and
role-specific `WAYLAND_DISPLAY` (authority absolute, fallback native none), bounded proven-retired launch retention, positive early-exit proof, health reporting, SpawnFailed/reauth-required
taxonomy, proven-retirement startup fallback, D60/D70/D74/D75/§30) and
`pikes egl-caps`
(requires the same feature; read-only capability probe) and worker
`--arena-fd`; `./lab/run drm-image` builds/caches pinned QEMU guest artifacts
(explicit network phase) and `./lab/run drm-court` runs offline synthetic
VKMS/virtio-gpu qualification and the 9-item DRM court (`--probe`, `--court`,
`--mode`, `--seed`, `--count`, `--max-seconds`); `./lab/run drm-smithay-seam`
runs the bounded guest-only Smithay DRM stack seam experiment (synthetic
virtual-kernel, `mode=smith-seam` selected via staged config; no immutable guest
image/`guest.lock` change); `./lab/run drm-session-court` runs the integrated
guest session court (synthetic virtual-kernel QEMU TCG: real Wayland client →
persistent authority → replaceable guest DRM worker → VKMS → independent
writeback oracle; defaults seed `20261225`, count `16`, max-seconds `180`, bounds
`1..=256`/`1..=300`; `--keeper-pending` selects the guest-only source-fb
keeper pending-writeback kill-window validation mode, mutually exclusive with
`--fault-matrix`; immutable guest image/`guest.lock` unchanged);
`./lab/run drm-wb-crash` runs the D39/D43 deterministic guest-only VKMS
writeback pending-job failure-boundary matrix (one fresh TCG guest per fixed
case, 18 cases incl. 5 keeper-source cases; observed oopses recorded rather
than hidden; not physical GPU/R2/R3);
`./lab/run compat-image` builds/verifies the optional pinned Hyprland reference
layer (explicit bounded network phase; primary image unchanged) and
`./lab/run compat-court --mode ...` runs the differential compatibility
foundation (offline; fixture self-test, container reference attempt, bounded
QEMU TCG guest real-Hyprland reference, Pikes observation, semantic/behavioral
manifest-classified diagnostic comparison), `./lab/run compat-gate ...` runs the
fail-closed release compatibility gate (or fixture-only gate self-test), and
`./lab/run compat-behavior` runs the executable behavioral court contracts
(honest OPEN/contract-only status; presence is never a pass).
`./lab/run bench` runs all five paths
including `wayland_split_arena`, `./lab/run app-court` runs the bounded offline
unmodified `foot` terminal app court (idle and active `restore_pause`
worker-kill state-preservation scenarios; artifacts under
`lab/artifacts/app-court-*`, timeout `PIKES_APP_COURT_TIMEOUT=300`),
`./lab/run wm-court` runs the bounded offline M1.2 minimal WM court (two real
unmodified `foot` terminals tiled/focused/workspace-switched, deterministic
solid clients for exact pixel oracles, pointer tile hit-testing, destroy/close
re-tiling and idle+active worker-kill layout/workspace/focus preservation;
artifacts under `lab/artifacts/wm-court-*`, timeout
`PIKES_WM_COURT_TIMEOUT=300`), `./lab/run layer-court` runs the bounded offline
M1.3 real waybar + foot layer-shell/theme court (exclusive zone, stacking
scalar oracle, pointer/keyboard interactivity, workspace retention and idle+
active worker-kill byte-exact recovery; artifacts under
artifacts under `lab/artifacts/layer-court-*`, timeout `PIKES_LAYER_COURT_TIMEOUT=360`),
`./lab/run lock-court` runs the bounded offline M1.4 fail-closed session-lock
court with the non-default `lock-fixture` feature (real foot + waybar behind a
deterministic lock client, real `pikes lock-client` process SIGKILL, worker
kills at acquisition/locked/unlock/client-loss, stale/duplicate completions,
saturation/backpressure and byte-exact restore; artifacts under
`lab/artifacts/lock-court-*` with inner `lock-court-*.txt` summaries, timeout
`PIKES_LOCK_COURT_TIMEOUT=480`), `./lab/run omarchy-court` (alias `omarchy`)
runs the bounded offline M1.5 native adapter + real Quickshell 0.3.2 QML slice
court (real Quickshell layer-shell panel, two real unmodified foot terminals,
adapter process, theme/focus/workspace pixels, QML pointer-click workspace
switch, idle/active/locked worker kills + unlock byte-exact restore and
unchanged PIDs/connections; offline, `lock-fixture` feature, artifacts under
`lab/artifacts/omarchy-court-*` with inner summary/JSONL/quickshell logs,
timeout `PIKES_OMARCHY_COURT_TIMEOUT=720`), `./lab/run seat-court` runs the bounded
offline M1.4 guest-only seat broker and virtual-device kernel input court with
the non-default `seat-court` feature (QEMU TCG guest: `/dev/uinput` virtual
keyboard/pointer → real guest evdev → seat broker → neutral authority
`input.sock` → deterministic SHM `wl_seat` client; overlapping stacking,
WM tile routing, fail-closed lock isolation, broker kill/restart, worker kill
recovery with held key, exact 320×240 pixel oracles and FD/RSS bounds;
artifacts under `lab/artifacts/seat-court-*`, timeout
`PIKES_SEAT_COURT_TIMEOUT=480`), and
`./lab/run faults` runs the seeded court on copy and arena. `./lab/run faults-extended` runs deterministic contiguous
shards (`--shard S --shards N`) for `--suite headless` (default; 100,000
headless recoveries), `--suite wm` (100,000 WM-enabled recoveries across the
seven M1.2/D42 courts), `--suite integrated` (D57/§31; 100,000 new-path
recoveries across seven integrated lock/fallback/layer/input-source/Omarchy/
mixed courts, compiled with `lab-hooks,accelerated-gl`), or `--suite all`
(legacy headless+WM, 200,000; integrated is separate) and writes
`faults-extended-shard-<S>-of-<N>.json` / `faults-extended-wm-shard-...json` /
`faults-extended-integrated-shard-...json` / `faults-extended-all-shard-...json`
receipts with per-court counters, WM coverage and integrated new-path hit
counters under the artifact directory; `--max-seconds` stops after the
current recovery with an `INCOMPLETE` non-zero receipt, and
`PIKES_EXTENDED_TIMEOUT=7200` bounds each shard (`--timeout` overrides;
`--debug` selects the debug profile). `./lab/run primitives-campaign` runs
the separate dedicated **100,000-recovery** primitives campaign
(`tests/primitives_campaign.rs`, `#[ignore]`, D136/§46) across four new
sub-courts exercising the agent/clipboard/lock boundaries: `primitive_input`
(30,000; authorized target-bound pointer/key actions, seeded rejections with no
wrong-window delivery, paused-recovery delivery, stable ids/connections),
`primitive_capture` (25,000; authorized hierarchy capture/fd ownership, stale/
invalid/locked/hidden/recovering rejections, exact PPM oracle, post-recovery
new epoch), `primitive_clipboard` (25,000; authorized input serials, focus
offer refresh, exact fd payload transfer, bounded serial reuse, single-use
focus-enter, owner disconnect/lock clearing, selection preserved across
recovery) and `primitive_lock_hidden` (20,000; lock phases rejecting
input/capture/selection, worker kill while engaging/locked, recovered-frame
checks, unlock restore with fresh generation/serial, hidden workspace
separation). Shards partition the 100,000 schedule deterministically
(`PIKES_PRIMITIVES_SHARD`/`PIKES_PRIMITIVES_SHARDS`) and write
`primitives-campaign-shard-<S>-of-<N>.json` receipts
(`PIKES_ARTIFACT_DIR`; `--max-seconds` cap yields `INCOMPLETE` and non-zero exit);
`PIKES_PRIMITIVES_CAMPAIGN_TIMEOUT=3600` bounds each shard. It uses headless
software workers and synthetic Wayland clients only (no physical
GPU/DRM/nested/browser/parent-hidden claim). `./lab/run image` and
`./lab/run fetch` are the explicit
limited-network phases;
execution and tests run offline (`--network=none`) with 4 GiB RAM, zero swap,
2 CPUs, 256 PIDs, 2 Cargo jobs and 2 test threads by default (lowered
automatically to preserve host reserve). Run artifacts and cgroup metrics are
written under `lab/artifacts/<run>/` (gitignored).

## Repository layout

```text
Cargo.toml Cargo.lock
src/
  lib.rs, main.rs        # session / worker / omarchy-adapter / ctl process modes
  lock_fixture.rs        # non-default lock-fixture test client (`pikes lock-client`)
  omarchy.rs             # M1.5 production-neutral native adapter (bounded state JSON/events + typed commands)
  bin/{pikes-compat-lua.rs,pikes-compat-hypr.rs} # external real-Lua and Hyprland IPC compatibility adapter processes
  compat_adapter/{protocol.rs,hl_shim.lua,hypr_ipc.rs} # external adapter protocol/parser + bounded Lua shim (no authority linkage)
  core/mod.rs            # pure deterministic reducer (deny unsafe)
  core/input.rs          # pure authority-owned synthetic seat/input focus/serials (deny unsafe)
  core/wm.rs             # pure deterministic M1.2 tiling/focus/workspace/keybinding state (deny unsafe)
  core/layer.rs          # pure M1.3 layer-shell state/geometry/struts/order/stacking (deny unsafe)
  core/theme.rs          # bounded three-key Omarchy colors.toml parser (deny unsafe)
  core/lock.rs           # pure M1.4 ext-session-lock handshake/constants/secure blank key (deny unsafe)
  core/presenter.rs      # pure neutral presenter mode + bounded one-way fallback policy (deny unsafe)
  core/session_supervisor.rs # pure deterministic session-supervisor policy + bounded receipt (deny unsafe)
  supervisor.rs          # separate pikes session-supervisor / pikes-session process (unique per-launch 0700 runtime namespace, preserved user XDG_RUNTIME_DIR/HOME/config/DBus/PipeWire, role-specific WAYLAND_DISPLAY (authority absolute, fallback native none), bounded proven-retired launch retention, positive early-exit proof, SpawnFailed taxonomy, --isolated-test-env fixture mode, non-destructive probes, process-group retirement, receipt)
  arena.rs               # authority-owned persistent snapshot arena
  ipc.rs                 # bounded SEQPACKET + SCM_RIGHTS framing (reused buffers)
  output.rs              # headless frame file with torn-frame detection
  backend/software.rs    # software composition, damage/occlusion, full-frame oracle
  backend/worker.rs      # replaceable worker, persistent composer, fault points
  backend/accelerated_probe.rs # M2 Step 0 compile-only seam probe (non-default feature)
  backend/gles_worker.rs # M2 step (a) software-GL worker (non-default accelerated-gl)
  backend/drm_session_*.rs # integrated guest session court: coordinator/worker/oracle/real client/keeper (non-default drm-session-court)
  backend/drm_wb_crash.rs # guest-only deterministic VKMS writeback pending-job boundary fixture (non-default drm-session-court)
  backend/egl_probe.rs   # read-only EGL/software capability probe (non-default accelerated-gl)
  backend/drm_probe.rs   # guest VKMS/virtio-gpu capability probe (non-default drm-court)
  backend/drm_court.rs   # guest DRM recovery court coordinator (non-default drm-court)
  backend/drm_court_worker.rs # replaceable guest DRM worker fixture (non-default drm-court)
  backend/drm_smithay_seam.rs # guest Smithay DRM stack seam experiment (non-default drm-smithay-seam)
  backend/seat_broker.rs # guest-only seat broker: uinput virtual devices + evdev read/normalize (non-default seat-court)
  backend/seat_client.rs # guest-only deterministic SHM wl_seat proof client (non-default seat-court)
  backend/seat_court.rs  # guest-only seat/input court coordinator: stacking, WM, lock isolation, recovery (non-default seat-court)
  session/mod.rs         # authority event loop orchestration, supervision, snapshots, outbound queue (<=7000 lines)
  session/wayland.rs     # Smithay handlers + minimal xdg-shell toplevel v1/v2 + synthetic wl_seat v5 subset + bounded title/app_id
  session/{control,control_plane,status,input_source,trust,lock_auth,in_process,snapshot}.rs # extracted control-plane/format/trust/snapshot helpers
  control_cli.rs         # canonical six-operation CLI parsing/human rendering (--json emits canonical response; events --follow/--jsonl intercept)
  cli/{mod,style,status,wait,events,watch}.rs # D145 binary-only client presentation (excluded from authority SLOC, separately budgeted, no authority linkage; status/wait/events follow/watch)
  core/control.rs        # single canonical control protocol schema/action/error/limits/JSON parser+builder (deny unsafe)
  session/hooks.rs       # lab-hooks-only synthetic input/fault dispatch and test types
  ctl.rs                 # private control socket client
tests/
  common/mod.rs          # real wayland-client fixtures (incl. pipelined multi-buffer) + session helpers
  authority_boundary.rs  # always-on authority/pure-core source boundary checks
  integration.rs         # recovery, boundary kills, stale/duplicate completions, occlusion
  hostile.rs             # malformed SHM, truncation, lifecycle during recovery
  input.rs               # M1 synthetic seat/keyboard/pointer court + recovery/stall dispatch
  app_protocol.rs        # M1.1 focused protocol tests (data-device graph, keymap, toplevel role guard, xdg-shell configure/ack matrix, D45 unmap/remap)
  app_terminal.rs        # ignored M1.1 unmodified foot terminal court (run via ./lab/run app-court)
  real_apps_court.rs     # ignored D133/D141 real GTK3/Qt6 fixture workload court + real GTK3 + gtk-layer-shell 0.10.1 layer-bar menu/submenu/null-buffer/worker-recovery oracle (run via ./lab/run real-apps-court; fixtures gtk_app.c/qt_app.cpp/gtk_layer_bar.c compiled offline in lab)
  browser_court.rs       # ignored D134/D141 real unmodified Chromium workload court including capture-driven detected-control form/menu scenario (run via ./lab/run browser-court on the optional pinned browser layer; fixture chromium_page.html is a local file:// page)
  primitives_campaign.rs # ignored D136 dedicated 100,000-recovery primitives campaign (input/capture/clipboard/lock-hidden; run via ./lab/run primitives-campaign; receipts/sharding)
  wm.rs                  # M1.2 minimal WM tiling/focus/workspace/configures/recovery integration tests
  wm_court.rs            # ignored M1.2 real-foot WM + worker-kill recovery court (run via ./lab/run wm-court)
  layer_shell.rs         # M1.3 deterministic SHM layer-shell protocol/stacking/zones/input/backpressure tests
  layer_popups.rs        # D138 layer-shell get_popup popups: configure/stacking/pointer/keyboard/grab/serial/lock/recovery/protocol errors (default suite)
  layer_court.rs         # ignored M1.3 real waybar + foot theme/stacking/input/worker-kill court (run via ./lab/run layer-court)
  session_lock.rs        # M1.4 default-suite ext-session-lock protocol/input/error/client-loss/stale/unlock tests
  lock_court.rs          # ignored M1.4 real-app/process-SIGKILL/worker-recovery/saturation lock court (run via ./lab/run lock-court)
  input_source.rs        # M1.4 default-suite neutral authority input-source IPC protocol/state/lock/focus/isolation tests
  fallback.rs            # D51 default-suite presenter fallback/status/hook/parser tests (no accelerated feature)
  presenter_nested.rs    # D97 default-suite neutral nested presenter label/CLI/fixed-geometry/feature-gating tests
  fallback_court.rs      # ignored D51 feature-gated real foot/waybar accelerated-to-software fallback court (run via ./lab/run fallback-court)
  omarchy_adapter.rs     # M1.5 default-suite adapter state/commands/watch/fail-closed tests
  omarchy_commands.rs    # D144 default-suite additive omarchy-state/window meta and typed window ctl command tests
  hypr_ipc_adapter.rs    # D144 default-suite raw Quickshell-style sockets against real authority/WM/lock fixture (closed j/* queries, dispatch, events, stale-socket restart, lock refusal)
  cli_presentation.rs    # D145 default-suite client CLI presentation: status plain/JSON/colour/lock/recovery, wait conditions/timeouts/superseded/content-changed, events --jsonl/follow, watch once/dedupe
  omarchy_court.rs       # ignored M1.5 real Quickshell slice + adapter + two foot + lock worker-kill recovery court, D143 unmodified pinned /usr/share/omarchy/shell layer/IPC/menu/worker-recovery court, and D144 real-shell external closed Hyprland IPC adapter court (run via ./lab/run omarchy-court)
  session_supervisor.rs  # default-suite supervisor regressions (16 tests: reauth after session start, fresh-auth startup fallback/spawn-failed/role-specific env, unique per-launch runtime ownership + preserved user XDG_RUNTIME_DIR/authority absolute WAYLAND_DISPLAY, positive early-exit proof matrix, delayed pre-admission exit without control endpoint never releasing the gate, bounded retired-launch retention, retirement fail-closed, fallback failure, argv0 alias)
  control_plane.rs       # default-suite canonical control protocol: capabilities/CLI parity, inspect all targets + surface --explain, validate purity/prediction, stale/apply/events/rollback lifecycle, recovery, byte-exact restore, locked/no-wm/hostile/bounds/fairness, A→B→A presentation supersession, lock-before-presentation, pending confirmation across renderer restart
  control_plane_court.rs # ignored P1 court: real foot reversible slice + deterministic fixtures, worker recovery, byte-exact rollback pixels, supersession/window-gone, hostile/bounded requests, stalled readers, A→B→A and lock-before-presentation presentation supersession (run via ./lab/run control-plane-court)
  diagnose.rs            # default-suite canonical `diagnose` schema/alignment, session id/state generation, committed-vs-verified lock evidence, recovery counters, stalled-ctl responsiveness and schema-driven export-fixture tests
  session_fallback_court.rs # ignored P0 contract court (13 scenarios): fresh-auth startup fallback/env ownership, reauth after lock/session start, missed probe preservation, retirement proof, fallback failure, authorized hung termination, spawn-failed taxonomy, unique per-launch runtime namespace, early-exit proof and retention (run via ./lab/run session-fallback-court)
  faults.rs              # seeded 100+ recovery court + FD/RSS trends
  faults_extended.rs     # ignored 100,000-recovery headless, WM-enabled and integrated new-path suites (suites, shards, duration cap, receipts)
  accelerated_gl.rs      # feature-gated software-GL pixel oracle, recovery court, control timing
  bench.rs               # monolithic vs split + pipelined/occluded/idle/recovery/saturation/primitive court
  perf_court.rs          # ignored D73 repeated interleaved paired statistical control-plane performance court (run via ./lab/run perf-court / budget)
lab/                     # bounded Docker launcher, pins, package manifest, guest.lock
  browser_image.sh       # D134 explicit bounded network builder for the optional pinned Chromium browser layer (lab/browser.lock, lab/browser-packages.lock)
  nested_court.sh        # D97 bounded QEMU TCG guest nested presenter court + D137/D142 `--mode bench` nested agent-desktop comparison (default 10 alternating paired trials, manifests 1500/1020/900/10; pinned compat rootfs, parent Hyprland 0.57.2, virtio-gpu/llvmpipe, guest seatd, real uinput, grim/hyprctl, artifacts)
  session-supervisor-fixture.sh # P0 POSIX sh contract fixture: pre-admission/contradictory-gate authority, fallback-* and stubborn process-group survivor (NOT real Hyprland, no host effect)
  journal_export.sh      # external bounded/redacted POSIX sh+awk diagnose->JSON lab export fixture consuming `pikes diagnose --schema` (offline-tested, not a daemon, not a production protocol)
  omarchy-slice/shell.qml # M1.5 Pikes-authored minimal real Quickshell QML bar slice
docs/
  upstreams.md           # pinned sources, observed facts vs hypotheses
  decisions.md           # numbered decisions, risks, reversal conditions
  contracts.md           # executed M0 contracts and limits
  evidence.md            # commands, results, artifacts, known losses
  architecture-budget.md # architectural budgets, module line map, stripped/unstripped footprint
  compatibility.md       # audited Omarchy v4.6.3 integration matrix
  compatibility-profile.md # Laboratory vs Target compatibility contracts, architecture ownership boundary, acceptance matrix, evidence mapping, open gates
  positioning.md         # positioning statement, Arcan prior art, layer ownership, AI/control-plane boundaries
  control-plane.md       # native typed Observe/Diagnose/Validate/Apply+Verify/rollback + capture/input agent primitives (P1 six frozen ops + eight closed shared-vocabulary actions, seven reversible + irreversible close; Propose/model/general config transactions open)
  smithay-seam.md        # source audit: DRM/exporter/seat seam for accelerated worker
  accelerated-recovery.md # cited research: DMA-BUF/sync/DRM/seat/GPU-reset recovery seam
  m2-hardware-plan.md    # BLOCKED bounded M2(b)/(c)/Hardware court stages, evidence matrix, authorization
```

## License

Apache-2.0 (see `LICENSE`). Upstream pins and their provenance are recorded in
`docs/upstreams.md`.
