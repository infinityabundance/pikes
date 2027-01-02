# Pikes ↔ Omarchy Quattro compatibility contracts (laboratory vs target)

> **Drop-in compatibility is a target until achieved.** This document
> establishes two separate contracts: the **Laboratory profile** (what the
> current checkout actually implements and tests in the bounded lab today) and
> the **Target compatibility profile** (what must work for release against the
> pinned Omarchy Quattro release and stock acceptance tests). Excluding a
> feature from the Pikes core does **not** exclude it from Pikes entirely;
> compatibility translation, Quickshell integration and visual effects belong
> to the external compatibility adapter or replaceable renderer, not to the
> persistent authority.

- **Contracts:** `pikes-omarchy-lab-profile/1` (Part A, this tree) and
  `pikes-omarchy-target-profile/1` (Part B, release requirement), split by D61
  from the single Stage 1 `pikes-omarchy-profile/1` freeze (D58). All Part A
  facts from `profile/1` are retained; Part B is the release requirement and
  is currently **OPEN / NOT MET**.
- **Target:** Omarchy Quattro `v4.6.3`, commit
  `470ba00c2fc246eaa5903863d9a81c48225687e1` (`lab/omarchy.lock`).
- **Hyprland reference version:** `extra/hyprland 0.57.2-5` is pinned in the
  optional compatibility-reference layer (`lab/hyprland.lock`,
  `pikes-lab-omarchy:4.6.3-arch2026-12-20-m1.5-quickshell-compat-hyprland0.57.2`,
  `sha256:a7c5b81120956684eebed5148195482ef3af6e75f6dc095ded0acb1130a86341`,
  verified from the pinned snapshot). Real unmodified Hyprland 0.57.2 executes
  as the **reference** only inside the bounded disposable QEMU TCG guest
  (synthetic virtio-gpu/VKMS + Mesa llvmpipe; no physical GPU/seat; see
  `docs/contracts.md` §35, D68 and `docs/evidence.md`). The unprivileged
  container attempt is **BLOCKED** (no `/dev/dri`, seatd socket, logind or
  parent Wayland; `CBackend::create() failed!`, exit 134). Real Hyprland
  *supervisor fallback* now also executes inside that same bounded QEMU TCG
  guest: the real Pikes supervisor early-exit fallback path launches real
  pinned Hyprland as the fallback compositor role through a guest wrapper,
  verifying role-specific env (no `WAYLAND_DISPLAY`/`WAYLAND_SOCKET`/
  `HYPRLAND_*`/`PIKES_*`/`DISPLAY`/`XAUTHORITY`, preserved `XDG_RUNTIME_DIR`),
  Wayland socket, `hyprctl` and real `foot` mapping (D79; synthetic guest DRM/
  llvmpipe, not host/desktop/PAM/seat). No general Hyprland IPC emulation or
  drop-in session support is claimed; D144 provides only the closed external
  Hyprland IPC subset recorded in Part A/§54.
- **Pinned lab environment:** primary image
  `pikes-lab-omarchy:4.6.3-arch2026-12-20-m1.5-quickshell`
  (`sha256:6d8af2364b78cb2f99ea2b384d88fe053f212f5201ff28bfe2a16c8109ad9356`;
  Arch snapshot `2026/12/20`; Rust `1.100.1`; `quickshell 0.3.2-1`,
  `waybar 0.16.0-3`, `foot 1.29.0-2`; no Python) plus the optional
  compatibility-reference layer above (`hyprland 0.57.2-5`,
  `aquamarine 0.16.0-1`, `wayland-utils 1.3.0-1`, `grim 1.5.0-2`; primary
  `PIKES_IMAGE_TAG`/`lab/image.lock` unchanged) and optional browser workload
  layer `pikes-lab-omarchy:4.6.3-arch2026-12-20-m1.5-quickshell-wlclipboard-browser-chromium159.0.8154.112`
  (`sha256:b5ca6518…`, `chromium 159.0.8154.112-1`, `lab/browser.lock`,
  `./lab/run browser-image`; primary/compat pins unchanged).
- **Scope:** Part A statuses are bounded-lab evidence only; software/headless
  presentation and synthetic input are not hardware/physical claims. The
  observed Omarchy surface audit remains `docs/compatibility.md`; the pinned
  sparse-fixture source audit (observed facts vs hypotheses, Hyprland-specific
  protocol reclassification, Lua/IPC/plugin dependencies) is
  `docs/compatibility-audit.md` (**source inspection only; D143/D144 add
  bounded live unmodified-shell courts recorded below, not full shell**).
  Compatibility acceptance uses
  semantic/behavioral predicates (`compat-requirements/3`): protocol versions
  are floors (`version_ge:<min>`), behavioral capabilities require explicit
  end-to-end `verified:<outcome>[:<mechanism>]` evidence with an outcome in the
  row's explicit success vocabulary plus fresh paired-court provenance
  (`compat-behavioral-evidence/1`), and presence of a global/object graph or
  matching failure/timeout outcomes is never behavioral compatibility.
  D177 adds a bounded everyday real-application usability court
  (`./lab/run usability-court`, `tests/usability_court.rs`,
  `docs/contracts.md` §82) covering real GTK3/Qt6 editing, foot function/
  control bytes, keypad/NumLock, real `de`/`fr` layouts with AltGr and dead-key
  compose, live layout switching, worker recovery, lock isolation and Omarchy
  media/PRINT token install/dispatch proof; actual audio/brightness/screenshot
  system effects and plain single-token media/PRINT chords remain explicitly
  SKIPped with reasons. D179 adds modifier-less non-typing bindings: bare
  `XF86*`, PRINT/PRINTSCREEN/SYSRQ, PAUSE and MENU/COMPOSE are accepted by
  the adapter and validated by the authority only for non-typing keycodes
  (bare typing keys/F-keys/`code:N` still rejected); pinned install is
  `158 records (49 native/69 aliases/40 globals), skipped=94
  (keys_unsupported:2, option_unsupported:38)` and `usability-court` proves
  bare media/brightness/PRINT dispatch to safe proof commands while
  actual system effects remain SKIP (D179 baseline; `docs/contracts.md`
  §83). D180 accepts configured `locked`/`repeating` options for exec/global
  records end to end (truthy/false option encoding, optional bounded sixth
  `rec` field, authority option-bit validation limited to alias/global,
  locked-flagged dispatch while locked without key-event leakage, bounded
  600 ms/25 Hz repeat timer (D212 supersedes these defaults with stock
  250 ms/40 Hz), and locked-authorised global shortcut
  pressed/released emission): pinned install is `188 records (49 native/88
  aliases/51 globals), skipped=64 (keys_unsupported:10, no
  option_unsupported)`; `usability-court` proves locked+repeating repeat/
  stop, locked dispatch with GTK log and lock-client key events unchanged,
  non-locked/`locked=false`/unbound lock-client-only routing and clean
  unlock resume; the 8 `switch:*` lid binds, mouse options and actual
  audio/brightness/media/screenshot system effects remain SKIP
  (`docs/contracts.md` §84). D181 adds closed `mouse_down`/`mouse_up`
  tokens mapped to reserved pseudo-keycodes matched only on vertical pointer
  axis events: pinned install is `190 records (51 native/88 aliases/51
  globals), skipped=62 (keys_unsupported:8)` and the authority consumes
  matched vertical axes to dispatch existing native/alias actions (pinned
  `SUPER+mouse_down/up` relative workspace) while unmatched/horizontal/
  wrong-modifier/wrong-button/unbound/locked axes pass through or route only
  to the lock client; other mouse options/buttons/gestures and physical
  wheel injection remain SKIP (`docs/contracts.md` §85).

# Part A — Laboratory profile (`pikes-omarchy-lab-profile/1`, implemented today)

What the current checkout **actually implements, tests and excludes** at HEAD
`e2afe4e` plus this change (D61/D62). This profile is deliberately minimal and
closed: adding a supported protocol/command/event surface, relaxing an
exclusion or claiming an open gate requires a new decision, focused tests/courts
and updated evidence.

## A.1 Wayland application protocols

| Surface | Current status (lab profile) | Evidence / limit |
|---|---|---|
| `wl_compositor` v5, `wl_surface`, `wl_shm` (`ARGB8888`/`XRGB8888`), `wl_output` | **SUPPORTED subset** | One headless `HEADLESS-1` output, default 320×240 scale 1; startup `--output-size WxH` validated against the output class (non-zero, ≤8192/axis, frame ≤64 MiB, double-buffered output file ≤128 MiB+64 B; 5120×2880 accepted, 7680×4320 explicitly rejected; tested 320×240/640×480/500×300 and 1920×1080/2560×1440/3840×2160/5120×2880, D228); SHM only; client snapshots remain independently bounded at 4096×4096 / 8 MiB with a separate default 64 MiB client aggregate; authority output-sized lock/secure-blank snapshots use the separate explicit 192 MiB output aggregate; capture remains independently ≤4096/axis and 8,388,608 px. Runtime resize OPEN/not advertised. No GPU/DRM/scanout. |
| `xdg_wm_base` v3 (toplevel, popup, positioner, window geometry) + `zxdg_decoration_manager_v1` v1 | **SUPPORTED minimal subset (D109–D111, D113, D122)** | Toplevel configures/acks, tile-size/`activated`/fullscreen/tiled states, unmap/remap; xdg_popup/positioner v3 subset (anchor/gravity/offset, flip/slide/resize deterministic constraints, configure/ack, reposition/ack, reactive reconstrain on accepted layout changes, popup_done, topmost-destroy check, popup grab serials owned by connection/seat/surface through the bounded reusable provenance registry (D119: genuine user pointer-button/keyboard-key actions authorize; focus-enter/notification rejected; serial surface must share the popup's hierarchy root tree; lock engage/Locked/Lost/unlock clear grants; single-use; D139/§49: paired genuine key press/release shares strict single-use grab authorization—consuming one invalidates both, unpaired release is clipboard-only—and denied grabs gracefully dismiss the popup subtree without protocol error/disconnect while structural violations keep `invalid_grab`), pointer capture, topmost grabbing popup wl_keyboard focus with parent leave and accurate held-key restore on dismissal/lock, nested chains, parent/surface lifetime); `set_window_geometry` clamped to surface+subsurface bounds, shadows excluded from content/input, geometry-only commits; minimal server-side decoration negotiation always resolves to `server_side` matching pinned Hyprland 0.57.2 (existing compositor border ring around geometry/tile via `WmConfig` gaps/border in `--wm`, none in unmanaged; tiled/floating draw the ring, fullscreen suppresses it; no titlebar/content inset/widget toolkit); `set_mode`/`unset_mode` emit `xdg_surface.configure` after initial configure and deduplicate decoration configures (deliberate protocol-response difference from Hyprland's observed no xdg-configure-on-setMode; reference verified by `wmprobe` in minimal and pinned Omarchy configs, guest `compat-court-1798412376` + Pikes `compat-court-1798412478`). Minimal deviations/limits: no full desktop menu framework, outside-click dismissal consumes the click, no dynamic parent-size reflow, no SSD titlebar/toolkit; `xdg_surface.get_popup(parent=NULL)` and layer-shell `get_popup` popups are supported per D138/§48; D139/§49 fixes popup null-buffer lifecycle distinction (pre-map attach(NULL) preserves node/configured/applied state; mapped unmap once/no resurrection), complete mixed popup+subsurface subtree retirement, nested layer-output constraint inheritance, hierarchy depth bounds including pending edges, and graceful denied-grab dismissal. |
| `xdg_wm_base` v2 tiled-edge compatibility note | **SUPPORTED subset** | v2/v1 clients remain supported (`xdg_wm_base` v3 global); tiled edge states `5 6 7 8` only for version ≥2 clients; v1 gets only fullscreen/activated. Global advertises 3 (reposition supported for v3 clients). |
| `wl_seat` v5 keyboard + pointer | **SUPPORTED subset (synthetic)** | Authority-owned focus/serials/held state; retained validated XKB keymap descriptor (expanded self-contained US fallback; trusted-source staged `keymap` install with atomic replacement/last-known-good and per-send independent fd, D175); no `wl_touch`, no physical devices; synthetic test input via private `ctl.sock` lab hooks (`lab-hooks` build) plus explicit authorized target-bound `input` control primitive (D131, default-deny trusted-controller `input` capability, locked-session fail-closed, redacted journal). Guest uinput/evdev broker is a **guest-only fixture** (D50/§26), not a production seat manager. D212 sets stock `wl_keyboard.repeat_info(40,250)` and keymap-derived locked Num Lock default (`input:numlock_by_default=true`, Mod2 from the installed keymap; explicit broker modifiers still own full state), and moves authoritative WM focus on ordinary tiled/floating pointer click and stock `follow_mouse=1` hover through the existing atomic focus transition (guarded by lock/grab/drag/layer/popup/hidden). |
| `wl_surface.set_input_region` (`wl_region` add/subtract) | **SUPPORTED bounded subset for mapped layer surfaces, layer popups, toplevels, xdg popups and subsurfaces (D147, D153, D158)** | Committed `SurfaceAttributes.input_region` is converted to bounded pure `SurfaceInputRegion` (ordered add/subtract; up to 64 positive rectangles evaluated exactly; non-positive ops skipped; more than 64 positive ordered ops fail closed with explicit overflow and click-through rather than truncating; `None` whole surface; `Some(empty)`/overflow click-through) and applied in layer/layer-popup (D147) and toplevel/xdg-popup/subsurface (D153) pointer hit testing with mapping-local coordinates (window-geometry origins, clipped subsurface origins, popup offsets); keyboard focus, stacking, lock surfaces and popup-grab capture unchanged, and pointer constraints/cursor shape/touch are unchanged/unsupported. D153 keeps WM existing-window content-only commits on the clone-free fast path unless the committed region changed (targeted toplevel refresh). D158 supersedes the old truncation with explicit fail-closed overflow, adds an early per-`wl_region` 65-positive-op cap in custom `wl_region` dispatch (non-positive ops skipped before accumulation; 65th sets `last_worker_error` `input region overflow: fail-closed` and is stored; further ops ignored), and recovers cleanly with a valid/cleared region. Default `tests/input_region.rs` (10 tests: 2 D147 + 5 D153 + 3 D158 deterministic real Wayland SHM client tests), pure `src/core/input.rs` unit tests and a D158 `tests/agent_input.rs` target-bound no-dispatch regression; D147 real unmodified shell court `omarchy-court-1798493272` PASS 4/0 (`pointer_focus=1:2`/`bar_key=1:2` over empty-region panel `1:8`, `close_click=PASS` via shell ToplevelManager); post-commit D153 validation addendum reran existing courts unchanged on `f1049d4` (software-headless synthetic): `real-apps-court-1798502290` PASS 2/0 (GTK3/Qt6 matrix 10/10 + GTK3 layer-bar menus/recovery), `omarchy-court-1798502297` PASS 6/0 (unmodified shell ToplevelManager pointer focus/close/recovery, focus grab, global shortcut, IPC adapter), `browser-court-1798502374` PASS 1/0 (Chromium matrix 10/10); no new D153-specific toolkit `set_input_region` assertions. D158 fresh validation: `input_region` 10/0, `agent_input` regression 1/0, full `test-1798509079` 556/0/46, `real-apps-court-1798509224` PASS 2/0, omarchy rerun `omarchy-court-1798509371` PASS 7/0 after initial transient connection-count `omarchy-court-1798509232` FAIL 5/2. `docs/contracts.md` §57, §67. |
| `hyprland_focus_grab_manager_v1` v1 | **SUPPORTED bounded authority subset (D149)** | Official `protocols/hyprland/hyprland-focus-grab-v1.xml` (BSD, exact upstream) generated with pinned `wayland-scanner =0.31.11` (existing lock, no new crate). Bounds: 16 global/4 per-connection managers, 32 global/8 per-connection/4 per-manager grabs, 32 pending+committed surfaces per grab; manager destroy keeps grab objects valid; over-limit requests fail closed with protocol error/destroy. Whitelist accepts only same-connection live `wl_surface` keys (wrong-client/dead/untracked ignored), pending derived from committed, duplicate add ignored, remove/commit semantics; empty/non-empty commit activates/deactivates, one active focus grab globally (clearing another emits `cleared`), grab destroy deactivates without `cleared`, surface destroy/unmap removal switches keyboard target or clears. Input: lock > active grab target > existing keyboard focus, WM shortcuts do not steal keys during grab, pointer press outside whitelist consumes and clears with `cleared`, motion does not clear, lock clears and blocks activation; single per-loop sync/prune. Default `tests/hyprland_focus_grab.rs` (8 tests); all three real unmodified-shell leaf summaries `warn_hyprland_focus_grab=0` in `omarchy-court-1798495397` PASS 5/0 including real dock-settings-menu outside-click dismissal; `docs/contracts.md` §59. |
| `hyprland_global_shortcuts_manager_v1` v1 | **SUPPORTED bounded authority registration/typed-binding subset (D150)** | Official `protocols/hyprland/hyprland-global-shortcuts-v1.xml` (BSD, exact upstream) generated with pinned `wayland-scanner =0.31.11` (existing lock, no new crate). Manager/requests/events per XML; bounds 16 global/4 per-connection managers, 256 global/128 per-connection/64 per-manager shortcuts, printable ASCII id/app_id <=128 B and description/trigger <=256 B, duplicate `app_id+id` `already_taken` (0), invalid 1/capacity 2 fail closed; manager destroy keeps shortcuts, destroy/disconnect cleanup; exact app_id/id matching, generic `app_id:name` trigger with first-colon split and realtime split timestamps, locked suppression except explicit locked-flagged configured bindings (D180 §84), bounded 32 release pairings clear on release/lock/disconnect; no threads/timers. Typed `BindingAction::GlobalShortcut`, adapter wire `rec <mod> <keycode> global <target>`, Lua shim `hl.dsp.global` classification and translate/encode, counts globals separately (`aliases` only aliases, `records` all); release pairing alongside WM `release_consumed`. Default `tests/hyprland_global_shortcuts.rs` (2 tests), focused bindings/compat tests; real Lua court `lua-adapter-court-1798496600` installs pinned config globals (`records=140 native=44 aliases=58 globals=38 skipped=112`, `global:51` gone); all four real unmodified-shell leaves of `omarchy-court-1798496608` PASS 5/0 record 46 registered shortcuts and `warn_global_shortcut_protocol=0`; D151 combined real-shell+Lua live trigger court `omarchy-court-1798497197` PASS 6/0 (real pinned Lua `SUPER+SPACE` -> `omarchy:menu.root` opens menu overlay `1:11`/`0xda11c57e5b5866d2`/76,749 px, synthetic Escape closes baseline `0xa00175f971e8d64b`, worker epoch 1→2 preserves 140/44/58/38 + 46 shortcuts and post-recovery trigger `1:12` opens/closes baseline; second-press toggle under exclusive layer keyboard focus not claimed); no general dispatch/Lua; `docs/contracts.md` §60/§61. |
| `ext_idle_notifier_v1` v2 / `ext_idle_notification_v1` v2 | **SUPPORTED bounded authority subset (D154, D233)** | Pinned `wayland-protocols 0.32.8` staging server types (no new crate/XML copy); global v2 with `destroy`, `get_idle_notification` (inhibit-aware) and v2 `get_input_idle_notification` (ignores surface-bound inhibitors); pure `src/core/idle.rs` monotonic ms deadlines, idled/resumed without duplicates/resumed-before-idled, timeout restart on activity/after resumed, timeout 0 prompt idle, 64 global/16 per-connection notification records; 16 global/4 per-connection managers; over-limit/foreign-seat fail closed with manager protocol error; manager destroy keeps notifications valid, notification destroy/disconnect cleanup; activity only from genuine seat input (lab synthetic hooks/trusted input source), not agent target-bound input/layout/control/lock transitions; lock doesn't clear notifications, worker recovery preserves authority state/connection; once-per-loop bounded sync and earliest deadline in poll budget, no threads/busy poll, zero work with no records. Default `tests/ext_idle_notify.rs` 17 tests + 15 core unit tests; real unmodified-shell `unmodified_omarchy_shell_idle_monitor_tracks_idle_and_seat_activity` in `omarchy-court-1798503624` PASS 7/0 observes IdleMonitor `idle:true` -> synthetic seat input `idle:false` -> re-armed `idle:true` through `qs ipc call -- idle status`; all real-shell leaves record `warn_idle_notify=0`; `docs/contracts.md` §63, §129. Non-claims: no presence sensor, no logind/PAM/screensaver/lock process or GUI integration. |
| `zwp_idle_inhibit_manager_v1` v1 / `zwp_idle_inhibitor_v1` v1 | **SUPPORTED bounded authority surface-bound subset (D233)** | Pinned `wayland-protocols 0.32.8` unstable server types; `create_inhibitor` validates a live same-connection tracked `wl_surface` (invalid/dead/foreign fail closed with manager protocol error code 0 and no state) and binds the inhibitor record to its authority `SurfaceKey`; records are bounded to 64 global/16 per connection and managers 16 global/4 per connection; manager destroy leaves inhibitor objects valid; surface destroy removes its inhibitors; disconnect drops all connection manager/inhibitor records; honored iff the surface is alive and in the authority visible scene, retained across unmap/hidden-workspace/lock and re-honored on regaining visibility. Active honored inhibitors suppress `get_idle_notification` (`idled` never emitted, already-idle notification emits one `resumed` and becomes non-idle, deadline suspended), while `get_input_idle_notification` ignores inhibitors; releasing the last honored inhibitor re-arms a fresh full timeout (Smithay 0.7.1 reference semantics). Authority-owned state survives worker SIGKILL; no extra poll deadline/wakeup while suspended. Status exposes `idle_notifications`, `idle_inhibitors`, `idle_inhibited`; diagnose schema unchanged (`field_count=76`). Default `tests/ext_idle_notify.rs` 17 tests + 15 core unit tests; `docs/contracts.md` §129. Non-claims: no logind/PAM inhibitor, sleep, screensaver/lock process or physical idle claim; bounded surface-visible single-output scope only. |
| `hyprland_toplevel_mapping_manager_v1` v1 | **SUPPORTED bounded authority subset (D148)** | Official Hyprland/Quickshell XML in `protocols/hyprland/`; generated with pinned `wayland-scanner =0.31.11` (existing lock, no new crate). Maps same-connection live/non-closed wlr foreign-toplevel handles to authority stable synthetic `0x<window_id>` addresses (`window_id_for(key)`, same as `pikes-compat-hypr`), `failed` for unknown/closed/stale/unmapped/wrong-connection; 16 global/4 per-connection managers, 64 handles per manager, over-limit protocol error; one-shot handles, manager destroy keeps handles valid until destroy, disconnect cleanup; lock is metadata-only; Pikes does not advertise `ext_foreign_toplevel_list_v1` so ext request initializes handle and emits `failed`. Default `tests/hyprland_mapping.rs` (3 tests); both real unmodified-shell courts `omarchy-court-1798493913` PASS 4/0 with `warn_hyprland_toplevel_mapping=0`; `docs/contracts.md` §58. |
| `zwlr_layer_shell_v1` v4 | **SUPPORTED subset (D138 layer popups, D139 correctness)** | Panel/background/bottom/top/overlay, `set_layer`, `destroy`, `on_demand`, top/left/right/left-right/top-sides anchors; `get_popup` for a parent-NULL `xdg_popup` (unparented commit rejected with `xdg_surface.not_constructed`; same-client live layer/popup validation, lazy layer hierarchy root, layer-relative configure/constraint against the output rectangle, popup compose immediately above its parent within the layer band, pointer/popup-local routing, popup grabs with existing user-action serial provenance/focus/dismissal, `popup_done` on layer unmap/destroy/wl_surface destroy/disconnect/lock, worker-recovery preservation). D139/§49 fixes mixed popup+subsurface subtree retirement retaining the layer root, layer-rooted popup subsurface input ordering with scene stack index/clip, nested layer popup output-rect constraint inheritance (toplevel-rooted nested popups keep usable area), hierarchy depth bounds on attach/pending edges, and graceful denied-grab popup dismissal. No v5 exclusive-edge, no layer-shell subsurfaces, no IME/input-method, no output selection/removal/`closed`. D141/§51 adds a real unmodified GTK3 3.24.52 + `gtk-layer-shell 0.10.1` layer-bar fixture (`pikes-gtk-layer-bar`, Top layer, 320x24, zone 24, keyboard on-demand) with a real `GtkMenu`/submenu, popup grab focus/pointer routing, item/Escape/outside-click dismissal, null-buffer lifecycle and worker SIGKILL recovery (`real-apps-court-1798481392` PASS, layer-bar 1743 ms, software-headless synthetic); D143/§53 additionally observes the real unmodified pinned Omarchy shell's layer stack, including its overlay menu layer, at 320x240, but full menu item functionality and full stock shell/layer-shell coverage remain unverified. |
| `zxdg_output_manager_v1` v3 | **SUPPORTED subset** | Output name/metadata for real `waybar` detection; single fixed output. |
| `ext_session_lock_manager_v1` v1, `ext_session_lock_v1` v1, `ext_session_lock_surface_v1` v1 | **SUPPORTED fail-closed subset** | Authority-owned `Unlocked`/`Engaging`/`Locked`/`Lost`, opaque secure blank, per-output committed evidence plus separate verified-secure presentation evidence (D62), input isolation, fail-closed client-loss, trusted-locker executable/channel policy, delegated-auth one-shot takeover. D212 projects live authority lock state truthfully into external `monitors -j` `solitaryBlockedBy` (`["LOCK"]` for engaging/locked/lost, `[]` unlocked; additive private `locked`/`lockPhase` kept) so the unmodified pinned `omarchy-hyprland-session-locked` exits 1/0/1/0 across unlocked/locked/unlock/lost and 0 after worker recovery in `lost`. No PAM/credentials in authority; no multi-output. D226 adds scoped ordinary-socket admission for the unmodified Omarchy lock screen: explicit `--trusted-locker` executable allowlist plus same-uid `/proc/<pid>/exe` re-check plus peer process group matching the single live marked session-exec `locker-launcher` group (`/proc/<pid>/stat` field 5, fail-closed on errors/stale groups/empty allowlist); private channel+allowlist unchanged; adapters mark only exact `omarchy-launch-shell` / `hl.dsp.exec_cmd("omarchy-launch-shell")`; real Quickshell `WlSessionLock` harness (labeled harness) proves lock/unlock, rejection, renderer/locker/adapter failure, no capture/agent-input leak and authenticated takeover; stock shell lock plugin unmodified reports `missing-pam` (no PAM in pinned image); `docs/contracts.md` §122, `docs/decisions.md` D226. |
| `wl_data_device_manager` v3 + `zwp_primary_selection_device_manager_v1` v1 + conditional `zwlr_data_control_manager_v1` v2 / `ext_data_control_manager_v1` v1 | **SUPPORTED lean mediation subset (D121/D124–D126), NOT clipboard-manager/toolkit/stock-plugin compatibility** | Serial-authorized ownership (genuine user-action serials may authorize a bounded same-action selection burst of max 4 updates for the same connection/seat/focused surface per D135 — real Chromium sets primary+clipboard with one Ctrl+C serial; `FocusEnterClipboard` remains narrowly scoped and strictly single-use only for the currently focused eligible connection/seat; popup grabs remain strict user-action-only and strictly single-use; focus loss/disconnect/seat destroy/lock invalidate), explicit per-device empty-selection focus state machine (`Pending`/`Empty`/`Active`; focus enter always notifies offer or `selection(NULL)`, clear/source destroy sends NULL once, no duplicates, no empty `wl-paste` hang), focus-scoped offers, source destroy/replacement cancellation (`cancelled`), receiver fd forwarded to source `send` with **no authority payload storage/copy/logging**, primary selection mirror, bounded offer lifetime (128/connection, 512 global) with deterministic exhaustion (`Delivery::Deferred`, explicit `selection(NULL)` notification on transition/focus enter, duplicate-NULL suppression while deferred, stale receive closed, backend destructor on client destroy/disconnect, recovery after destroy/disconnect), lock cancels all ownership/offers and exposes `selection(NULL)` (no pre-lock restore; in-flight already-forwarded fd boundary documented), fresh-session non-persistence, worker-replacement preservation, bounded sources/devices/mimes. Privileged data-control shares the same `SelectionState`, globals omitted by default and **visible per client** via wayland-server `GlobalDispatch::can_view` only to clients whose accept-time `SO_PEERCRED` uid + canonical `/proc/<pid>/exe` match `--trusted-data-control PATH` (max 8); unauthorized clients do not see the globals, direct bind produces a clean protocol error only on the adversarial connection (bind-time check retained as defense in depth, no inert object, no ordinary-client termination); same-UID executable trust is not hostile same-UID isolation and is not reused unmodified as an agent permission system; policy not inherited from Hyprland. DnD **not implemented** (`start_drag` clean no-op). Tests `tests/clipboard_selection.rs` 13/13, real pinned `wl-clipboard 2.3.0` `tests/clipboard_tools.rs` 2/2, `clipboard-court-1798456906` PASS (`data_control_per_client_visibility=yes`, `offer_over_cap_cleared=1`, `offer_over_cap_suppressed=11`, `offer_resumed=yes`, `real_app_clipboard=wl-copy+wl-paste+watch_court`), guest `nested-court-1798457087` PASS with guest wl-clipboard phase; real coverage includes these pinned utilities in isolated Pikes sessions; D184 test-only real-shell court `omarchy-court-1798546757` PASS 9/0 now executes the stock keepLoaded `omarchy.clipboard` plugin text path in the unmodified pinned shell with explicit `--trusted-data-control /usr/bin/wl-copy,/usr/bin/wl-paste` allowlist (watcher capture into 1-entry `clipboard-history.json`, pinned paste-helper roundtrip observed by independent `wl-paste`, pinned `SUPER+CTRL+V` overlay layer open/full render/Escape byte-exact close). Image entries, `sweep.sh` python3 path, owner-exit `persist.sh`, DBus/notifications/tray and the differential `behavior.clipboard.transfer` PASS remain unverified/OPEN. |
| `wl_subcompositor` v1 / `wl_subsurface` v1 | **SUPPORTED minimal subset (D109, D114)** | Synchronized/desynchronized commits (sync children applied atomically with parent commit and atomic locked/unlocked admission), double-buffered position, sibling `place_above`/`place_below` and parent-relative stacking (children before the parent marker compose below the parent, after compose above; `place_above/below(parent)` and sibling reorder update on next hierarchy commit), clipping to parent window rectangle/output (deliberate deterministic contract), pointer hit-testing without keyboard focus, role/cycle/limit errors (`bad_parent`/`bad_surface`), destroy/parent retirement, bounded node/depth/child limits. Deferred pre-role parents adopted; subsurfaces under layer-shell/lock/roleless parents are released hidden. Behavioral row `behavior.subsurface.composition` has deterministic real-client evidence in `tests/surface_hierarchy.rs` (including below/above opaque parent, pointer layer hits and worker-kill exact recovery) but full toolkit/shell composition coverage remains OPEN (no full real-app suite). |

**Needed for real applications / fixture shell — NOT IMPLEMENTED today:**
drag-and-drop (selection/primary lean mediation is D121/D124–D126; no
clipboard history/sync/AI), `zwp_text_input`/IME, and
complete stock-shell ToplevelManager consumers beyond bounded
`hyprland_toplevel_mapping_manager_v1` v1 (D148 implements mapping manager v1
with ext request fail-closed; authority `zwlr_foreign_toplevel_manager_v1` v3
D146 has real unmodified-shell `ActiveWindow`/`ToplevelManager` court evidence
`omarchy-court-1798492589` PASS 4/0; D147 applies layer/layer-popup input
regions so real bar middle-click closes via shell ToplevelManager in
`omarchy-court-1798493272` PASS 4/0 (`pointer_focus=1:2`/`bar_key=1:2`,
panel `1:8`, `close_click=PASS`); D148 both real-shell courts
`omarchy-court-1798493913` PASS 4/0 record `warn_hyprland_toplevel_mapping=0`),
screencopy /
`ext-image-copy-capture`, `xdg-desktop-portal` integration,
`wp_fractional_scale_v1`/viewporter, multi-output/hotplug/mode/transform/scale
metadata, `wl_touch`, xdg-output beyond the single v3 subset, and **Xwayland
(`NOT IMPLEMENTED`)**.

## A.2 Minimal keyboard WM (not full keybindings)

| Surface | Current status (lab profile) | Evidence / limit |
|---|---|---|
| Fixed workspaces | **SUPPORTED subset (opt-in `--wm`)** | Ten workspaces (`WORKSPACE_COUNT=10`), deterministic switching `1..=10`, hidden-workspace scene/order/focus retention. |
| Tiling / floating / fullscreen / close | **SUPPORTED minimal subset (opt-in `--wm`, D103–D105)** | Deterministic pure dwindle binary tree (focused/else last-presentable anchor split side-by-side when `w>h` else top/bottom; collapse/swap/workspace re-insert/float/fullscreen preserve/restore tiling), minimal closed gaps/border config from the pinned Omarchy Lua adapter (`gaps_in=5`, `gaps_out=10`, `border_size=2`, active `33ccff`, inactive `595959`; defaults zero), solid border rings + gap background composed identically in software/GL/nested, deterministic bounded floating rect (2/3 usable area centered/cascaded 16 px, excluded from tiling, stacks above tiled), full-output fullscreen (suppresses gaps/border; stacks above floating, layer top/overlay above), D172 native maximized mode (workspace work area = usable area minus `gaps_out`; same covering stack/focus/border-suppression semantics, toggle restores prior tiled/floating geometry), D173 fullscreen/maximized takeover preserves the covering window's mode and xdg client `set/unset_maximized` uses the same reducer, directional focus by rect-center geometry, `xdg_toplevel.close` request (client may ignore; layout updates on unmap/destroy), D94 usable-area geometry source and D91/D96 focus invariant: a focused window is never completely covered by a higher-stacked/fullscreen window and must have a presentable in-output rect; zero/exhausted usable area makes a newly mapped window hidden/zero-size with no focus/configure/input (fullscreen still covers output), panel release restores it; explicit/window/cycle/directional/API focus on an obscured target performs atomic D96 fullscreen takeover (transfer fullscreen to target, clear covering fullscreen), and D102 maps a new presentable regular window while fullscreen into focused fullscreen (clearing prior fullscreen window(s)) in one layout-intent transaction matching pinned Hyprland+Omarchy option 1 (zero/exhausted usable area never steals), swap never focuses obscured, unfullscreen/toggle and worker kill/restore preserve the invariant (`tests/wm.rs` 21). Pinned reference differential (`compat-court-1798386085`, 320×240 N=1..5 unmodified Omarchy config): `dwindle_reference_compare=matched=15 mismatched=0`. D185 adds keyboard relative window resizing over the existing dwindle tree: bounded fixed-point split weights (ratio 0.1..=1.9, default 1.0, first child `ratio/2`), deepest matching-axis split in place, ±1024 px per-axis deltas, no gaps/overlaps, full work-area coverage, focus preserved, lone/floating/fullscreen/maximized unchanged; `SUPER+code:20`/`code:21` with pinned style resizes `12+141,167+141 <-> 12+41,67+241` with exact boundary pixels, survives worker replacement and is suppressed while locked (`tests/wm_court`/`lua-adapter-court-1798548719`/`usability-court-1798548826`/`-1798548841`; `docs/contracts.md` §87). D227 adds interactive floating mouse drag/resize via pinned stock `SUPER+mouse:272/273` `window.drag()`/`window.resize()` with exact `{mouse=true}` and `resize_on_border`/`extend_border_grab_area`/`drag_threshold` semantics (`docs/contracts.md` §123; no `hover_icon_on_border` cursor icon/curved corners). D245 adds bounded tiled pointer drag/reorder (release-time atomic `SwapWindow` through existing `swap_placed_in` on an eligible tiled drop target) and tiled pointer/border split-ratio resize through existing `ResizeWindow`, plus canonical `Wm::outer_rect_for` content-vs-outer geometry (`docs/contracts.md` §140; temporary-float drag, live preview and edge-insertion handles remain open). D232 adds **bounded authoritative scrolling layout** (generic per-workspace dwindle/scrolling, column_width default 0.49 config 0.10..=1.00, deterministic horizontal columns/stacked targets, fullscreen-on-one-column, fit/center camera offset, horizontal-primary gaps/border rounding, focus wrap/fit, swap, stock keyboard relative column/row resize, fullscreen/maximized/floating/group/special interactions, truthful status/state/Hypr `tiledLayout`, stock toggle/current/default/rule flow and reload retention/reset; real GTK3/Qt6/foot D232 proof). Honest limits: D245 adds bounded tiled pointer drag/reorder and split-ratio resize (not temporary-float dragging, live preview or edge-insertion ordering), no gestures/layoutmsg consume/expel/promote/colresize/explicit column-width lists/follow/focus-fit/row-height/direction/animation options or non-covering fullscreen strip; no force_split/smart_split/split_bias/master/pseudotile, no floating/fullscreen/maximized keyboard resize, no per-side gaps/gradients/rounding/shadows/animations, no monitors/visual rules, floating rect simplified; no live differential scrolling reference and full Hyprland scrolling parity is not claimed; initial configure remains `0 0 []` (D172/D173 emit xdg maximized state `1` for native and client maximized modes). |
| Focus and swap shortcuts | **SUPPORTED default table replaced by configured table (opt-in `--wm`, D90)** | Default table active only before a configured install: `Alt+h/l` focus, `Alt+Shift+h/l` swap, `Alt+arrows` directional focus, `Alt+Shift+arrows` directional swap, `Alt+1..9/0` workspace 1..9/10, `Alt+Shift+1..9/0` move-to-workspace (`follow=true`), `Alt+q` close, `Alt+f` float, `Alt+Return` fullscreen. A validated configured adapter table atomically REPLACES defaults entirely; unbound chords pass through to focused client, failed reload/adapter loss keeps last-known-good configured table. Configured native tokens share the same `WmCommand` reducer (`move_workspace` no-follow / `move_workspace_follow`). D96/D102 fullscreen-focus/map policy matches pinned Hyprland+Omarchy option 1: explicit hidden focus atomically transfers fullscreen to the target (one transaction/rollback), and mapping a new regular window while fullscreen makes it fullscreen+focused atomically; pinned Omarchy config guest probe `compat-court-1798353205` (`misc:on_focus_under_fullscreen=int: 1 set: true`) makes A fullscreen/focused and B tiled and mapping C fullscreen/focused, while default Hyprland option 2 only unfullscreens B; no full parity claim. |
| xdg configure/ack enforcement | **SUPPORTED** | Initial ack required before buffer commit; `unconfigured_buffer`/`invalid_serial`; serial monotonicity across unmap/remap; atomic all-or-nothing scene transactions with bounded coalesced deferred target. `xdg_wm_base` v2 sends native-endian `u32` tiled edge states `5 6 7 8` for tiled non-fullscreen windows (omitted for v1 clients), `2` fullscreen, `1` maximized (D172 native binding and D173 client `set_maximized`), `4` activated; dedup and clear on float/fullscreen/unmap/remap; initial configure `0 0 []` (documented deviation). Client `set_fullscreen`/`unset_fullscreen`/`set_maximized`/`unset_maximized` map onto the shared explicit-mode reducer; every request receives a configure response including repeated, policy-rejected, pre-map (bounded pending mode applied on first map) and locked requests (D174). |
| Configurable keybindings / Hyprland bind syntax / mousebinds / layouts / gaps / tags / special workspaces | **PARTIAL — validated external Lua keybinding + minimal style subset (D172 adds `SUPER+ALT+F` maximized)** | External real pinned Lua 5.5.1 adapter (`pikes-compat-lua`, protocol v5 `hello 5` since D206 (v4 `hello 4` at D195)/`cfg`/closed action record) loads the unmodified pinned `config/hypr/hyprland.lua` through a bounded host shim and atomically installs validated native/alias/global records plus closed style config (`lua-adapter-court-1798524480`: 145 records = 49 native + 58 aliases + 38 globals, 107 binds explicitly skipped (`dispatch:30`, `keys_unsupported:15`; `focus_workspace`, `window_fullscreen` removed); pinned style 5/10/2 active `33ccff` inactive `595959`; configured table replaces defaults/unbound pass-through, trusted bounded read `io.popen` exact/cap/real exit 0/7/signal 15/bounded-timeout status/no-replay vs discovery denial, verified `SUPER+RETURN` → real foot, configured workspace 1..10/relative/previous/focus/swap/move/follow/toggle_split/close/float/fullscreen/maximized shortcuts direct in Rust with zero adapter dispatches; real `SUPER+J` changes pinned-style two-window 141x216 side-by-side to 296x101 stacked and back, `SUPER+ALT+F` maximizes to 300x220 at (10,10) and restores 141x216, `SUPER+TAB`/`SUPER+SHIFT+TAB`/`SUPER+CTRL+TAB` transition workspaces, adapter-kill/renderer-restart/lock/reload). The shared `tests/native_commands_court.rs` (`./lab/run native-commands-court`, `native-commands-court-1798385739`) adds real-foot deterministic coverage of ten workspaces, float/fullscreen/directional focus, close honored/ignored irreversible, client set/unset fullscreen, lock rejects and worker recovery. Bounded vertical wheel `mouse_down`/`mouse_up` binds use reserved pseudo-keycodes matched only on vertical pointer axis events (D181, `docs/contracts.md` §85; D183 adds bounded named special-workspace `workspace.toggle_special("<name>")` and `window.move({ workspace = "special:<name>", follow })`; `lua-adapter-court-1798544929` installs `194 records = 55 native + 88 aliases + 51 globals`, skips 58 (`dispatch:28`, `keys_unsupported:8`, no `window_move_workspace`; `docs/contracts.md` §86) and proves real-foot `SUPER+S`/`SUPER+ALT+S`/`code:49` scratchpad/qconsole move/toggle/restore and worker recovery with zero adapter dispatches; D184 real-shell `omarchy-court-1798546757` PASS 9/0 proves the pinned unmodified shell consumes `activespecial`/`activespecialv2` from `SUPER+code:49`/`SUPER+S` through Bar.qml console-bar repaint (8293 bar-only pixels) and byte-exact hide while Workspaces.qml filters special ids; D185 adds the 12 pinned relative keyboard `window.resize` binds (`tiling.lua:67-80`, ±100/±25/±300, no options) as native `resize:<x>:<y>` records and leaves mouse resize `tiling.lua:86` explicit `window_resize`; D227 current pinned install is **`records=232 native=86 aliases=95 globals=51 skipped=20`** (`callback_expression:8`, `dispatch:2`, `focus_monitor:2`, `keys_unsupported:8`; no `option_unsupported`/`window_resize`) in `lua-adapter-court-1798670869`, installing exact stock `SUPER+mouse:272/273` `window.drag()`/`window.resize()` with `{mouse=true}` as native interactive actions and implementing floating drag/resize (`working-day-court-1798670364`/`-1798670408`, `usability-court-1798670810`; tiled refusal bounded); the prior D185 measurement was `records=230 native=84 aliases=95 globals=51 skipped=22` (`dispatch:15`, `window_move:5`, `window_resize:1`) in `lua-adapter-court-1798569152`; the 7 pinned callback-Lua binds (`clipboard.lua` SUPER+A/C/V/X, `input-method.lua` CTRL+SPACE with `non_consuming`, `utilities.lua` zoom) now install as callback aliases and execute in the persistent external runtime, with real-foot `SUPER+code:20`/`code:21` geometry `12+141,167+141 -> 12+41,67+241 -> 12+141,167+141`, exact boundary pixels, worker-kill preservation and zero adapter dispatches; `usability-court-1798548826`/`-1798548841` repeat the real-foot geometry/pixel oracle); D190 implements the observed pinned qconsole overlay model: while a named special (scratchpad/qconsole) is shown the underlying normal workspace stays composed/visible dimmed by `decoration.dim_special = 0.6` (`qconsole.lua:35-39`, per-layer dim alpha `153`), active special windows/above layers undimmed on top, `special:qconsole` panel geometry (`qconsole.lua:7,13,56-65,112-118`: half usable height, centered `wide=min(width,2*tall)` single tiled window else full width, top-anchored, `gaps_in=0`, no border), focus stays on the special's actual window, empty toggle/hide focus restore/Quickshell events/worker recovery/lock unchanged (`tests/wm.rs` real-SHM dimmed pixel oracle + recovery/lock, real-foot `lua-adapter-court-1798561719` qconsole `40,0,240x120` over dimmed `12,12,296x216`, real-shell `omarchy-court-1798561858` 9/0; `docs/contracts.md` §91). Paired Hyprland reference probe SKIP/BLOCKED (`compat-court-1798562132` `CBackend::create() failed!`, no authorized image build). D193 adds the persistent external Lua `--serve` runtime in the single `hl_shim.lua` (bounded 128-callback table, 32 timers 1..=60000 ms oneshot/repeat, `pcall` error redaction, bounded stdout sink, atomic candidate-runtime reload keeping old runtime/bindings on rejected/malformed config and clearing old timers on swap, process-group kill on quit/drop). Live `hl.get_active_window()`/`hl.get_window(id)` use a bounded adapter-supplied authority state snapshot (class/title/workspace/geometry/flags/tags); bounded `rule` records from `hl.window_rule` (match class/title/initial_title/tag + tag `+/-name`) compile through the std-only bounded full-match matcher (`src/compat_adapter/rule_match.rs`, closed PCRE subset, step/node/pattern caps) so the active window derives tags such as `terminal*` from pinned `apps/terminals.lua`; nil is returned when no ordinary focused toplevel exists (including layer focus/locked). Closed `hl.dispatch(hl.dsp.send_key_state({mods,key,state}))` accepts only `A/C/V/X` with `SHIFT/CTRL/ALT/SUPER` and emits bounded `action key_state` lines that the adapter translates to authority `key <token> <mods> <keycode> <down|up>` requests; other dispatch kinds remain rejected with explicit action records. The authority accepts only typed key lines outside install (bounded queue 16, held max 8, 1000 ms deadline, duplicate/stale/mismatch rejection, counters `adapter_key_queued/dropped/rejected/pending`), requires WM enabled, unlocked, live ordinary toplevel or mapped layer focus, sends explicit temporary modifiers (never merges physical held SUPER), never mutates `InputState`, uses clipboard-only serial provenance (no popup-grab authorization) and auto-releases on up/timeout/lock/focus change/target disconnect/adapter disconnect. Runtime `hl.config` remains no-authority-effect and is counted `runtime_config_ignored`. Proven end-to-end with real `wl-copy`/`wl-paste` + GTK3 fixture + foot under the pinned `clipboard.lua` and `terminals.lua` rules: SUPER+A/C copy observed by `wl-paste`, SUPER+V pastes sentinel into GTK (`entry=paste-sentinel`), terminal-tagged foot receives exact bytes via synthetic Ctrl+Shift+V, no stuck synthetic modifiers, physical typing continues; lock refuses key_state with no leak to lock client/GTK, adapter kill between down/up auto-releases, reload cancels pending old timer, hostile `error(...)` is bounded/redacted and callback continues, infinite-loop callback times out while authority input stays responsive. Full Hyprland bind syntax/mousebinds beyond vertical wheel and stock pointer-button drag/resize options, `hl.on` event callback execution (recorded only, deferred), workspace modes/`get_windows({tag})`, runtime `hl.config` effects, authority-owned window-rule placement/tag slice (D196: closed shim match class/title/initial_title/tag and `+/-tag`, float, center, literal size/move, border_size 0..20, fullscreen, maximize, tile=true, no_initial_focus; 74 pinned rule records and 51 unsupported counted; ordered bounded rule evaluation, <=4 pending pre-map maps with 200 ms/fallback, authority tags/floating rect/border/mode state, optional `window_tags` and truthful Hypr JSON `tags`/`pinned:false`), while expression/pin/idle/titlebar rule effects (D201 closes opacity/opaque rules, bounded tag-triggered re-evaluation and the stock transparency toggle; blur/glassy remain unrendered), arbitrary layouts/gaps/general special workspaces (only bounded named toggle/move/focus-isolation + pinned dimmed overlay/qconsole panel subset), qconsole slide animations/`workspace.created` seeding, tiled mouse drag/resize (explicit bounded refusal), `hover_icon_on_border` cursor icon and floating/fullscreen/maximized keyboard resize, window rules/monitors/animations/gestures/autostart, general `hyprctl`/Hyprland IPC/Quickshell beyond the closed D144/D155/D191/D194/D195 subset, `jis.lua` KP_Add/asciicircum, real IME/Fcitx, plugin ABI and XWayland remain **NOT IMPLEMENTED/DEFERRED**; trusted `io.popen` is read-only bounded, `os.execute`/write-mode popen/io.open/`os.remove` remain denied. D195 closes `hyprctl dispatch o.universal_paste` through the installed callback alias: shim interns only the pinned `o.universal_paste` function as closed `symbol universal_paste <id>`, protocol v4 `hello 4` translates it to alias `<prefix>-u` with staged `action universal_paste <alias>` and optional `action=0|1` ack, the authority stores one bounded alias (`adapter_action_installed`, swap on accepted install/last-known-good on rejected/clear on no-symbol or disconnect) and queues `dispatch <alias>` via the existing bounded alias path; authority control `omarchy-adapter-action universal_paste` requires WM/unlocked/installed/connected and maps exact Hyprland `o.universal_paste` (`o.universal_paste()`/extra/`o.universal_paste2`/arbitrary names rejected). Real pinned `bin/omarchy-clipboard-paste-text --universal` delivers exact GTK3 `script-gtk-text`, exact foot `script-foot-text`, direct IPC `dispatch o.universal_paste` `ipc-foot-text`, lock refusal without callback/queued-dispatch/app-log/lock-key leak, and worker-SIGKILL action/connection preservation in `working-day-court-1798571887`/`-1798571907` (21/3/6/0 across 30 scenarios); plain/`--shift-insert` `wtype` remain absent/BLOCKED-SKIP. |

## A.3 Minimal monitor, theme and layer subset

| Surface | Current status (lab profile) | Evidence / limit |
|---|---|---|
| Monitor | **SINGLE OUTPUT, STARTUP-CONFIGURABLE GEOMETRY** | `HEADLESS-1`, default 320×240 (validated `--output-size WxH` at session/worker startup against output-class bounds ≤8192/axis and ≤64 MiB/frame; 5120×2880 accepted; D93/D228), scale 1, `Pikes`/`Software Headless`; software/headless (and pinned software-GL `llvmpipe` accelerated fallback path). No hardware GPU/DRM/KMS/physical scanout. |
| Monitor configuration / mode / transform / fractional scale / VRR / hotplug / multi-monitor | **NOT IMPLEMENTED** | Startup `--output-size WxH` geometry only (output-class bounds tested/rejected explicitly; 320×240–5120×2880 supported, 7680×4320 rejected); no runtime `output.resize` action, no Hyprland monitor rules, no `wl_output` mode/scale control, no `xdg-output` beyond v3 subset, no hotplug/multi-monitor. |
| Window rules | **NOT IMPLEMENTED** | No floating/tiling rules, tags, workspace assignment rules, opacity, blur, rounding, shadows, animations, layer rules, `no_xwayland`, or Hyprland app-rule Lua. Only the deterministic opt-in `--wm` tiling/visibility/focus behavior exists. |
| Theme | **SUPPORTED minimal subset** | Bounded parser reads only `background`, `foreground`, `accent` exact `#RRGGBB` keys from a pinned `colors.toml` via `--theme PATH`; default background fallback; no assets/fonts/icons, no live theme switching, no theme engine. |
| Layer placement/stacking | **SUPPORTED minimal subset** | Explicit background < bottom < regular toplevels < top < overlay stacking; single-edge exclusive zones, per-edge max and usable-area clamp; bounded `zwlr_layer_shell_v1` v4 subset. |

## A.4 Native adapter / control protocol and external Hyprland IPC subset

**Important:** `pikes omarchy-adapter` remains a **Pikes-native closed
protocol** adapter for the Pikes-authored shell slice; it does not itself
create `.socket.sock`/`.socket2.sock`, speak `hyprctl` request/response syntax,
serve `Quickshell.Hyprland` or implement Hyprland dispatch/event compatibility.
D144 adds a **separate external** std-only process `pikes-compat-hypr` (§54)
that serves only the closed Hyprland IPC subset below over authority
`omarchy-state` and typed commands; D155 adds a bounded multi-call `hyprctl`
CLI shim mode to that same binary for the observed closed local/forwarded
subset (§64). There is still no general Hyprland emulation, no general
`hyprctl` compatibility and no drop-in shell/desktop claim.

| Surface | Current status (lab profile) | Actual protocol / limit |
|---|---|---|
| Authority control queries | **SUPPORTED read-only** (`status`, `diagnose`, `journal`, `omarchy-state`) | Private mode-0600 `<runtime>/ctl.sock`, newline `key=value`, bounded (`status` ≤32 KiB response cap; `omarchy-state` ≤16 KiB; `diagnose` ≤4 KiB closed schema; `journal` ≤16 KiB/64 records). D144 makes `omarchy-state` additive (v=1 unchanged): `session_id`, `output_name=HEADLESS-1`, `output_width`, `output_height`, `output_scale=1`, and per-window `window_meta=<conn:surf>,<window_id>,<floating>,<fullscreen>` immediately after each `window=` line with atomic truncation so a window without meta is never emitted; the existing `pikes omarchy-adapter` parser ignores additive keys. |
| Canonical native control-plane protocol (P1 vertical slice, D63/D66/D69/D88/D90/D91/D94/D96/D129/D131/D139/D140/D159/D165/D168/D188/D189/D204) | **SUPPORTED** (`control <json>` / `pikes capabilities|inspect|events|validate|apply|rollback|capture|input`) | `pikes-control` v7 (D165 lossless 64-bit JSON: identifiers/generations/epochs/transactions/sequences/timestamps/opaque event payloads are canonical decimal strings, other `u64`/`i64` stay numbers within safe-integer range and become decimal strings outside it; D159 added signed window-relative hierarchy capture bounds/fields `origin_x`/`origin_y`/`hierarchy_generation`, optional `expected_hierarchy_generation` precondition and `stale_hierarchy_generation` error, and signed i32 window-relative input coordinates (D168/§74 extends `hierarchy_generation` with committed input-region presence/overflow/ordered rectangles); D131 added explicit authorized target-bound `input`; D129 added explicit authorized `capture`; D88 added closed action set; v2 was single-action slice) canonical typed JSON over the same private same-uid `ctl.sock`: six frozen operations plus the two explicit agent-primitive exceptions (default-deny explicit controller executable allowlist + per-capability bits + unlocked session; `capture` worker-materialized PPM fd/SCM_RIGHTS, ≤4 KiB metadata, D140/§50 independent bounds: max 4096 per axis, 8,388,608 px, PPM ≤25,165,888 B (~24 MiB), worker working ≤~56 MiB, 4 pending / 64 MiB aggregate pending payload metadata, 2 s, with six new `capabilities.limits` capture fields; D159/§68 capture bounds cover the complete mapped hierarchy including popups outside parent geometry with signed origins and deterministic nonzero `hierarchy_generation` over geometry plus committed input-routing state (D168/§74), independent of content/snapshot/worker recovery/desktop placement; `input` closed atomic signed window-relative pointer/key/text actions bound to stable `window_id` + required exact session + optional layout/geometry/hierarchy generation, authority placement mapping/occlusion rejection, popup-outside negative-coordinate routing, popup/exclusive focus semantics, temporary modifiers restored, WM shortcut bypass, lock rejection at authority root, worker-independent delivery, truthful dispatched/consumed status + pre-dispatch content/geometry/hierarchy generations, `delivery`/`acceptance=unconfirmed` (+`text_chars` for text), ≤4 KiB metadata, redacted `agent_input` journal with action kind/outcome/window_id only; D189/§90 layout-independent bounded CLI-resolved text; D204/§105 supersedes its keycode/size details with a 48-key ordinary input pool (XKB 10..=65, excluding structural/modifier keys), dedicated reserved Return input 28/XKB 36 and Tab input 15/XKB 23 with real Return/Tab keysyms in every phase keymap, up to 9 ONE_LEVEL phases (432 distinct), 1..=1024 UTF-8 bytes, ≤432 distinct, explicit rejection of unsupported controls/oversize/overflow before any delivery, `~`-escaped sequence indices ≥64, per-phase keymap+zero modifiers scoped to the focused client connection with ordered press/release bypassing configured bindings/global shortcuts and restoring human keymap/modifiers/held state, unlocked D188 actual ordinary focus + keyboard object required, no authority layout engine/input-state mutation, delivery=dispatched/acceptance=unconfirmed preserved); §42/§43/§68/§90/§105), atomic inspect of **10 workspaces** with `floating`/`fullscreen` window flags stamped (D188/§89: `focused` = actual ordinary keyboard recipient at most one/zero allowed, per-workspace `remembered_focus` distinct, `visible` = composed-scene membership; `wm_focus` remains remembered effective WM focus, `keyboard_focus` actual seat focus) with `authority_session_id`/authority-state/layout/presentation generations plus stable never-reused `window_id`s (workspace/scene/renderer/resources/policies/recovery/metrics/surface + `--explain` with confirmation vocabulary), bounded journal-backed events (`since`/dropped/resync, per-event `session_id`/`layout_generation`/`presentation_seq`/`confirmation_level`), pure dry-run validate (optional session/layout generation, `presentation_independent`), session-and-layout-generation-checked atomic apply of eight closed actions over the shared `WmCommand` reducer: reversible `layout.move_window` (optional boolean `follow`, absent=false; CLI `--follow|--no-follow`; one atomic move/workspace transaction, rollback/provider recovery exact), `layout.swap_window`, `focus.window`, `focus.direction`, `workspace.switch` (`1..=10`), `window.toggle_float`, `window.toggle_fullscreen`, plus irreversible `window.close` (`status:"close_requested"`, no fake undo) with explicit targets and bounded reversible rollback history (16 records, not portable across authority sessions, layout-intent supersession; `stale_session`/`stale_layout_generation`/`unknown_window`/`window_gone`/`not_focused`/`no_target`/`no_change`/`irreversible_transaction` errors; `policies` exposes `bindings_mode`/`bindings_generation`/`bindings_records`/`bindings_defaults_active`; journal adds `binding_table`). Layout generation advances only on layout/security intent, never content/presentation/worker-recovery. Authorization is explicitly local same-UID private-socket CLI trust only for observation/mutations; no delegated/per-agent/general scoped permission model is implemented or advertised (the scoped capabilities are `explicit_trusted_controller_exe_capabilities_capture_and_input` for explicit capture/input controllers; executable trust is not hostile same-UID isolation). Confirmation levels: `accepted` (authoritative transaction committed), `worker_confirmed` (worker ack watermark >= transaction scene generation with unchanged layout intent), `parent_acknowledged` (parent frame callback/wl_buffer release in builds with `nested-presenter`; progress only, not display proof), `parent_presentation_confirmed` (actual parent presentation feedback protocol; **unavailable/never emitted because none is bound**), and `physical_presentation_confirmed` (**unavailable and never emitted on software headless/nested/synthetic guest paths**). Requests ≤4096 B (D204; control line 4112), responses ≤32 KiB (caps 32/32 KiB; D189 deliberate capabilities 30→32 KiB at measured 31,182 B), no LLM/network/arbitrary commands; unsupported actions fail explicitly. Permanent budgets/gates in `docs/architecture-budget.md` (`./lab/run budget`). |
| Authority typed commands | **SUPPORTED closed set** (`omarchy-workspace 1..10`, `omarchy-focus next|prev`, `omarchy-focus-window ID`, `omarchy-focus-direction left|right|up|down`, `omarchy-move-window ID WORKSPACE [follow|nofollow]`, `omarchy-close-window ID`, `omarchy-toggle-float ID`, `omarchy-toggle-fullscreen ID`, `lock-takeover-challenge`, `lock-takeover-authorize NONCE`, `quit`) | Requires `--wm` and `Unlocked` for workspace/focus/window commands; invalid/extra arguments, out-of-range workspace, non-numeric/unknown window id, `--wm` disabled or non-`Unlocked` lock state return explicit `err ...` (`err wm disabled`, `err locked`, `err unknown window`, usage/invalid/range errors). D144 window commands reuse `WmCommand`/`Direction`, shared WM/lock guard and id-based target validation; no arbitrary command execution/Lua/shell/path lookup. Unknown commands return `err unknown command` (lab hooks absent in production). |
| Shell-facing adapter protocol | **SUPPORTED closed newline JSON** | `pikes omarchy-adapter --runtime-dir DIR (--once | --watch [--interval-ms 20..1000] [--log PATH] | --workspace N | --focus next|prev)` emits `{"type":"state",...}`, `{"type":"event","name":...}`, `{"type":"error","message":...}`. Closed event names: `wm_changed`, `workspace_changed`, `focus_changed`, `windows_changed`, `lock_changed`, `theme_changed`, `panel_changed`. D144 additive `omarchy-state` keys are ignored by this parser. |
| Private external compatibility-adapter IPC (`adapter.sock`, D82/D83/D85/D86/D90/D104/D105) | **SUPPORTED bounded native record + closed style-config protocol (not Hyprland IPC)** | Private 0600 `<runtime>/adapter.sock`, same-UID peer check, one active bounded nonblocking connection with scheduled complete-line batches (≤16 lines/iteration, zero-timeout continuation while buffered complete lines remain), line protocol `hello 5` since D206 (v4 `hello 4` at D195; v3/v4 rejected) / atomic staged `install <token>`/`rec`/`cfg <key> <value>`/`action universal_paste <alias>`/`end <token>` with bounded records (≤1024 bindings, sorted packed-key binary lookup, closed native action enum or opaque generation-bound alias token ≤64 B, `move_workspace:<0..9>` no-follow and `move_workspace_follow:<0..9>` follow) and closed style keys (`general.layout` only `dwindle`, `gaps_in`/`gaps_out` ≤100, `border_size` ≤20, `active_border`/`.colors.1`/`inactive_border` 6-hex `rgb`/`rgba`; ≤16 entries) / token-echoing `ok install token=.. gen=.. records=.. native=.. aliases=.. defaults=0` or `err install token=.. reason=..`, whole-transaction rejection retaining last-known-good bindings+config; D195 adds one closed bounded action alias (`action universal_paste <alias>` only inside a pending install with `no_install`/`duplicate_action`/`invalid_action`/`invalid_alias`, alias <=64 B, optional `action=0|1` ack, pending/ack mismatch `Inconsistent`, swap on accepted install, last-known-good on rejected install/ack, clear on accepted install without symbol and on disconnect/replacement, `adapter_action_installed=0|1`, dispatch failures `adapter action unavailable`/`adapter disconnected`/`adapter busy` through the bounded `dispatch <alias>` queue); D196 adds optional staged `cfg window.rules <n>` (0..512, never into `WmConfig`) plus closed bounded `policy? <token> <generation> <workspace> <class-hex> <title-hex>` authority->adapter and 12-field `policy <token> <generation> <tags-hex> <float> <center> <size> <move> <mode> <border> <focus> <unsupported>` adapter->authority lines with strict token/generation/workspace/hex/tag/size/move/mode/border/unsupported bounds and counters (`adapter_rules`, `adapter_policy_requests/ok/coalesced/malformed/stale/unsupported/replies_dropped`, `adapter_policy_pending`, `adapter_policy_fallback_<kind>`); changed WM config/bindings install is admitted through the same WM/scene transaction before `ok install`, otherwise rejected whole as `reason=locked` (during Engaging/Locked/Lost/override or lock recovery) or `reason=deferred` (pending/backpressured scene) with no mixed bindings/config and bounded one pending install; configured install replaces defaults atomically (`bindings_mode=configured`, `bindings_defaults_active=0`) / asynchronous `dispatch <alias>` events; adapter swaps aliases only on matching token acknowledgement and drops uncertain external dispatches explicitly; no adapter connected/full buffer drops alias events explicitly (bounded/counted) while native bindings continue. External commands stay in the adapter process; the authority stores no command strings and never spawns Lua/shell for bindings. `./lab/run lua-adapter-court`, `tests/compat_lua_adapter.rs`. |
| Hyprland IPC queries (`.socket.sock` JSON requests; D155/D191/D202 closed `hyprctl` query forwarding; D203 bounded `reload`/`configerrors`) | **PARTIAL closed subset via external `pikes-compat-hypr` (D144/D155/D191/D202/D203)** | The standalone external adapter serves only `j/status` (`{"configProvider":"lua"}`), `j/monitors` (single synthetic `HEADLESS-1` from authority state, numeric activeWorkspace id/name, reserved clamped from usable area), `j/workspaces` (active+occupied sorted numeric, monitor `HEADLESS-1`, monitorID 0, windows, `hasfullscreen`, `tiledLayout:dwindle`), `j/clients` (deterministic synthetic stable `address:"0x<window_id>"`, class/title/app_id, pid 0, workspace/monitor, at/size, floating/fullscreen flags, focus history, stableId), D191 `j/activewindow` (focused client object or `{}`), `j/activeworkspace` (active workspace entry in the same `j/workspaces` shape), `j/cursorpos` (`{"x":<i32>,"y":<i32>}`) and plain `cursorpos` (`"<x>, <y>"` from authority `pointer_x`/`pointer_y`); D201 adds closed address-only `getprop opacity` or `opacity_inactive` (`1`/`0`/trimmed three-decimal text) and `set_prop opaque true/false/toggle`/`omarchy-set-window-opaque`; D202 adds truthful `j/layers` (nested monitor/levels object from authority `LayerRegistry`, mapped/onscreen/geometry/order, `pid:0` honest unknown, deterministic synthetic address, locked onscreen false/unmap filtered), truthful single-entry `j/instances` (authority pid/wl_socket/session time + adapter `--signature`), local `plugin list -j` `[]`, bounded `--instance <name>`/`0` current-instance matching (env or single-live discovery; wrong/malformed/mismatch fail closed), and four extended closed boolean getoption names (`misc:disable_autoreload`, `debug:suppress_errors` plus pinned dotted aliases, `decoration:blur:enabled`, `decoration:shadow:enabled`, truthful false) over additive bounded `omarchy-state` `pid`/`wl_socket`/`session_time`/`layer=` lines; D203 adds exact `reload` (single-flight authority/Lua-adapter transaction, 4000 ms deadline, atomic candidate swap, last-known-good retention, old timer/callback cancellation, once-only `config.reloaded`, lock reject/isolation, worker/disconnect cancellation) and plain `configerrors` (clean empty exit 0 or bounded `config error: <code>`, no `-j`, no config contents). Unknown -> `unknown request`; malformed/oversized -> `invalid request`. D155/D191/D202 add multi-call `hyprctl` forwarding for closed `-j status|monitors|workspaces|clients|activewindow|activeworkspace|layers|instances` (flag before/after), `plugin list -j`, bounded `--instance`, and `cursorpos [-j]` (optional flag before/after, strict validated response), plus local `-j getoption`/`--batch` ten closed options and synthetic `-j devices` (see next row). **Not implemented:** no general `hyprctl` binary/commands (the `hyprctl` package remains absent in the pinned primary image), no `monitors all`/`binds`/`eval`, plain `activewindow`/`activeworkspace` still rejected, no Hyprland plugin ABI/loading, no layer client pid tracking (`pid:0`), no multi-instance scope, no general query set/drop-in `hyprctl` compatibility; socket dir strictly `<XDG_RUNTIME_DIR>/hypr/<SIG>` (0700 dirs/0600 sockets; absolute runtime dir required, no `/tmp` fallback), signature 1..=64 `[A-Za-z0-9._-]`. Evidence: default `tests/hypr_ipc_adapter.rs` 11 tests and `pikes-compat-hypr` unit 27/0 (D202 real layer client/instances/plugin/options; D203 typed reload/configerrors forwarding); real-shell court `omarchy-court-1798586019` PASS 9/0 with `warn_hyprctl_missing=0`; `working-day-court-1798585952`/`-1798585991` 28/12/6/0 across 46 proves D202 layers/instances/plugin/options/`--instance` and D203 `hyprctl_reload`/`configerrors` + real startup `omarchy-restart-hyprctl` reloads; `lua-adapter-court-1798585357` PASS 3/0 real Lua 5.5.1/real pinned shim/foot reload + hostile/lock/recovery; §54/§64/§92/§103/§104/D144/D155/D191/D194/D195/D202/D203. |
| Hyprland IPC commands (`dispatch`, `keyword`, `reload`, `setcursor`, etc.) | **PARTIAL closed dispatch subset via external `pikes-compat-hypr` (D144/D155)** | Only closed typed mapping: `o.workspaces.focus(<slot>, "<output_name>")` -> `omarchy-workspace N`; `hl.dsp.focus({workspace="N"})`; `hl.dsp.focus({monitor="HEADLESS-1"})` no-op; `hl.dsp.focus({window="address:<hex>"})` and `hl.get_window(...)` form -> `omarchy-focus-window`; `hl.dsp.focus({direction="l"|"r"|"u"|"d"})` -> `omarchy-focus-direction`; `hl.dsp.window.set_prop(no_anim "1"|"unset")` no-op; `hl.dsp.window.move({workspace="N"|"special:<name>", follow=true|false optional default true, window=...})`; `hl.dsp.workspace.toggle_special("<name>")` (D183); `hl.dsp.window.close`; `hl.dsp.window.float({action="toggle"|"on"|"off"[, window]})`; `hl.dsp.window.fullscreen({mode="fullscreen"[, window]})`; D194 `hl.dsp.window.fullscreen_state({internal=0, client=0|1|2[, window]})` and legacy `fullscreenstate 0 0|1|2`; D194 `hl.dsp.window.resize({x, y, relative=true[, window]})` (focused-only, nonzero ±1024, checked signed integer fields, omitted-window snapshot-focus resolution); D195 exact trimmed `o.universal_paste` -> authority `omarchy-adapter-action universal_paste` queued to the installed closed callback alias (no arbitrary symbol/name). Address optional `0x` + 1..=16 hex resolves to snapshot `window_id`; special names are 1..=32 ASCII alphanumeric/`_`/`-`. Explicitly rejects relative/named workspaces (`special:<name>` only in `toggle_special`/`window.move`; `hl.dsp.focus` special still rejected), `maximized`, unknown/extra/duplicate fields, escapes, control chars, multiline Lua functions, `hl.dsp.layout/global/exec_cmd`, `alter_zorder/pin/tag/center`, legacy `resizeactive`, `o.universal_paste()`, `o.universal_paste extra`, `o.universal_paste2`, `hl.dsp.send_key_state(...)`, absolute/floating/fullscreen/maximized/non-focused resize, `hl.config/hl.window_rule/eval`, raw shell/`hyprctl` strings, arbitrary text and unknown addresses. Dispatch returns exact `ok` only when authority response starts with `ok`, else bounded safe `err ...`/`unsupported request`/`authority unavailable`; lock check precedes dispatch plus authority lock guard (`err locked` observed). D155 multi-call `hyprctl dispatch <expr>` forwards only this closed mapping and exits nonzero with bounded stderr unless the adapter returns exact `ok` (including `err locked`/`authority unavailable`). **Not implemented:** no general `hyprctl` commands (`hyprsunset` is explicitly rejected nonzero with no stdout), `keyword`/`reload`/`setcursor`/`eval`/`switchxkblayout`, arbitrary Lua/shell execution or client command strings. Evidence: `tests/hypr_ipc_adapter.rs` 5 tests (raw/closing sockets, shim dispatch/refusal/lock, stale-socket restart, D183 special workspace state/JSON/events/dispatch and lock refusal, D194 fullscreen_state/resize/focused-defaults/rejections and lock refusal), `omarchy-court-1798504301`/`-1798571595` PASS (real shell dispatch/bar/output/refusal/lock path, `warn_hyprctl_missing=0`), `working-day-court-1798571887`/`-1798571907` pinned_window_scripts + `universal_paste_script` PASS (21/3/6/0 across 30); §54/§64/§86/D144/D155/D183/D194/D195. |
| External `hyprctl` CLI multi-call shim (D155) | **SUPPORTED closed local/forwarded subset via `pikes-compat-hypr` argv[0]=`hyprctl`** | Pure `src/compat_adapter/hyprctl.rs` (std-only, no I/O/process/Lua/shell/unsafe) parses bounded args (16/2048 B/4096 B printable ASCII), formats blank-line `\n\n` batch chunks for `-j --batch "getoption A ; getoption B ..."` (only semicolon-separated `getoption`, max 8, closed options `decoration:rounding`, `general:gaps_out`, `animations:enabled`, `input:kb_layout`, `input:kb_variant`, `general:layout` plus `misc:disable_autoreload`/`debug:suppress_errors`/`decoration:blur:enabled`/`decoration:shadow:enabled`, with D205 live authority values/refusal of unknown values), returns `-j devices` with `pikesSynthetic:true`/single `pikes-seat0` stub shape and D205 installed-keymap `layout`/`variant`/`active_keymap` (honest empty for unknown keymaps) plus empty mice/tablets/touch/switches, and forwards `dispatch <expr>`/closed `-j` queries (D191 adds `-j activewindow|activeworkspace` and `cursorpos [-j]` with strict signed/JSON response validation) over the validated runtime socket (same 2 s timeout/64 KiB cap). Local commands need no env; forwarded commands require absolute `XDG_RUNTIME_DIR` + valid `HYPRLAND_INSTANCE_SIGNATURE`, reject symlink/dir collisions, no `/tmp` or host fallback; `hyprsunset ...` and all unsupported/malformed/control/oversize invocations fail closed nonzero with bounded sanitized stderr and empty stdout; no process spawn/Lua/shell/raw arg-title logging. Default `tests/hypr_ipc_adapter.rs` 5 tests; pure unit 20 tests (`shell-1798570350`); real-shell court `omarchy-court-1798563612`/`-1798570419` PASS 9/0 with `warn_hyprctl_missing=0` in all leaves; D194 quoted dispatch expressions (`hl.dsp.window.float({ action = "off" })`, `hl.dsp.window.fullscreen_state({ internal = 0, client = 1 })`, `hl.dsp.window.resize({...})`) and D195 `dispatch 'o.universal_paste'` forward exactly, while `-i`/`--instance`, `-j dispatch`, extra args and unquoted multiword legacy dispatch remain rejected and historical zero-`gaps_out` panel geometry `-74,0,394,240` (D205 live authority config yields pinned-config `gaps_out=10` panel `-79,0,399,240` and default 0 `-74,0,394,240`); budget/footprint `budget-1798571535` PASS / `footprint-1798571811` `budget_verdict=yes`. Non-claims: no general `hyprctl`, mutating keywords/reload/eval/output/switchxkblayout/hyprsunset, plain `activewindow`/`activeworkspace`, physical devices/layout switching or drop-in shell certification; §64/§92/D155/D191/D195. |
| Hyprland events (`.socket2.sock`) | **PARTIAL closed subset via external `pikes-compat-hypr` (D144)** | Event socket `.socket2.sock` emits `event>>data\n` with no initial replay (initial state via `j/*`), deterministic diff ordering, titles/classes sanitized (control chars/class commas -> space, ≤256 bytes): `createworkspacev2>>id,id` before window/workspace events for a new workspace; `focusedmon>>HEADLESS-1,ws`; `workspacev2>>ws,ws`; `closewindow>>0x..`; `movewindowv2>>0x..,ws,ws`; `changefloatingmode>>0x..,0|1`; `windowtitlev2>>0x..,title`; `openwindow>>0x..,ws,class,title`; `activewindowv2>>0x..` and empty `activewindowv2>>` on focus-clear (raw listeners only; Quickshell 0.3.2 ignores empty data for its active model — known limitation, no ghost non-zero address); D183 `activespecial>>name,monitor` then `activespecialv2>>name,id,monitor` (empty name and id `0` when none is shown; synthetic sequential negative ids `-1`, `-2`, ... with `special:<name>` identities in `j/workspaces`, `j/clients` and `monitors[].specialWorkspace`); focused-workspace aggregate `fullscreen>>1/0`; `configreloaded>>` on output/usable change; `destroyworkspacev2>>id,id` after closes/moves/switch; `session_id` change closes previous windows + `configreloaded>>`. Event clients max 8, nonblocking 64 KiB per-client queue, slow/overflow dropped. **Not implemented:** no initial replay; no `urgent`, `moveworkspacev2`, `activelayout`, `screencast`, `monitoradded*`/`monitorremoved*` or general Hyprland event set; no `omarchy-shell` IPC; no `startup-cover.sock` (shell logs bounded QLocalSocket ServerNotFoundError retries). Evidence: `omarchy-court-1798487378` workspace/window/recovery events, `tests/hypr_ipc_adapter.rs` D183 special events, §54/§86/D144/D183. |
| Omarchy shell IPC targets (`omarchy-shell` `shell`/plugin targets/`applyTheme`) | **NOT IMPLEMENTED** | No `omarchy-shell` Unix-socket framing, no plugin IPC targets, no `applyTheme`, no Quickshell plugin host. D143/D144 use direct `qs ipc -n -p /usr/share/omarchy/shell call --` because the pinned primary image lacks `socat`; shell `startup-cover.sock` is not served. |

## A.5 Omarchy shell and plugins in the lab

| Surface | Current status (lab profile) | Evidence / limit |
|---|---|---|
| Omarchy shell / plugin preservation | **PARTIAL bring-up only — gate OPEN** | A **Pikes-authored minimal Quickshell 0.3.2 QML slice** (`lab/omarchy-slice/shell.qml`) is still tested (`./lab/run omarchy-court` 1/1). D143/§53 adds a bounded bring-up of the **actual unmodified pinned `/usr/share/omarchy/shell` tree** via `quickshell -n -p /usr/share/omarchy/shell` against Pikes `--wm --theme` at software-headless 320x240; D143's scope was **four startup layers** with usable area `0,26,320,214` and `HYPRLAND_INSTANCE_SIGNATURE` unset/`hyprctl` absent (`omarchy-court-1798483632` PASS 2/2: `shell ping` ok, 44 plugins, `omarchy.bar` enabled/active, `omarchy.menu` overlay layer `1:10`, hide/reopen, worker SIGKILL recovery bucket byte-exact). D144/§54 adds a **separate external closed Hyprland IPC adapter** (`pikes-compat-hypr`, signature `pikes-hypr-court`) and a real-shell IPC court (`omarchy-court-1798487378` PASS 3 passed / 0 failed, 25.74 s, container 27 s, `memory.peak=290,684,928 B`, oom 0): **five settled base layers**/usable `0,26,320,214` including dock `omarchy-dock` (Top(2), anchors 14, req 0x207, zone 0, geom 0,33 320x207, ns_len 12), notifications panel Overlay(3), bar Top(2), bottom Bottom(1), background Background(0); panel/dock async insertion order may swap and notifications may remap after fullscreen toggle (test re-reads settled layout/scene, distinct insertion slots 0..=4); `qs ipc` ping ok, 44 plugins, `omarchy.bar` enabled+active; `Quickshell.Hyprland` connected (`warn_hyprland_instance_signature_unset=0`, `warn_hyprland_ipc_errors=0`, missing-socket warning 0); workspace dispatch `o.workspaces.focus(2, "HEADLESS-1")` -> authority workspace 2, `j/monitors` active 2, `j/workspaces` ws2 windows 0/no ws1, events/bar-output changes and byte-exact return to baseline hash on `hl.dsp.focus({ workspace = "1" })`; real window focus/move/float/fullscreen/close/refusals with exact 68,480 px diff; real lock refusal and scene restore; menu overlay and worker SIGKILL recovery (epoch 1→2, shell/adapter PIDs unchanged, active connection ids unchanged, layout/scene restored, recovered output byte-exact `diff_pixels=0`; commits 86→101 and scene_generation 95→110 advanced during recovery; accepted connections 45→47 due transient shell connections). Gaps/non-claims remain: D155 adds only a bounded external multi-call `hyprctl` shim via private PATH symlink (closed local/forwarded subset; all six real-shell leaves of `omarchy-court-1798504301` PASS 7/0 record `warn_hyprctl_missing=0`, was 4–7 in `omarchy-court-1798503624`, and real zero-gaps notification panel geometry `-74,0,394,240`); general `hyprctl` binary/commands remain absent (the `hyprctl` package is absent in the pinned primary image; other expected warnings DBus=8, PipeWire=1, network=1, `python3`=25, `inotifywait`=1, theme-state=1, Qt ABI=1 may vary); D146 authority `zwlr_foreign_toplevel_manager_v1` v3 has real-shell `ActiveWindow`/`ToplevelManager` court `omarchy-court-1798492589` PASS 4/0 (hidden baseline, title/app_id/fallback/focus/close/hide, worker epoch 1→2; D147 layer/layer-popup input regions make the empty-region panel `1:8` click-through so real bar `1:2` middle-click closes via shell ToplevelManager in `omarchy-court-1798493272` PASS 4/0); bounded D150 `hyprland_global_shortcuts_v1` registration/typed bindings implemented (46 registered shortcuts, `warn_global_shortcut_protocol=0` in all four real-shell leaves of `omarchy-court-1798496608` PASS 5/0; D151 combined real-shell+Lua live trigger court `omarchy-court-1798497197` PASS 6/0; D149 implements bounded authority `hyprland_focus_grab_manager_v1` v1 with `warn_hyprland_focus_grab=0` in all real-shell leaves of `omarchy-court-1798495397` PASS 5/0 including real dock-settings-menu outside-click dismissal; D148 implements bounded authority `hyprland_toplevel_mapping_manager_v1` v1 and both real-shell courts record `warn_hyprland_toplevel_mapping=0` in `omarchy-court-1798493913` PASS 4/0); no `startup-cover.sock` adapter; `omarchy-shell` CLI not used because pinned image lacks `socat` (direct `qs ipc` used); no DBus/PipeWire/NetworkManager/UPower/PAM/polkit/network/audio/tray, no `python3`/agent collectors; menu overlay layer/scene/output observed but full menu item functionality not exercised; D147 real bar pointer/middle-click PASS via shell ToplevelManager in `omarchy-court-1798493272`; no physical GPU/DRM/input/seat/login; D154 implements bounded authority `ext-idle-notify-v1` v2: the real unmodified shell's `IdleMonitor` observes idle/active/re-arm through `qs ipc call -- idle status` in `omarchy-court-1798503624` PASS 7/0 with `warn_idle_notify=0` in all real-shell leaves (isolated `shell.json` `screensaver=1 lock=0`; screensaver/lock process actions remain absent); D184 adds real-shell special-workspace event consumption (`activespecial`/`activespecialv2` from pinned `SUPER+code:49`/`SUPER+S`, bar-only repaint and byte-exact hide) and the stock `omarchy.clipboard` plugin fresh-history text path (watcher capture, history JSON, paste-helper roundtrip, pin `SUPER+CTRL+V` overlay open/render and Escape close) in `omarchy-court-1798546757` PASS 9/0; plugin host/registry, `applyTheme`, PAM lock UI, notifications/tray/OSD, clipboard image/sweep/persist paths remain **NOT SUPPORTED/UNVERIFIED**; no full desktop/drop-in certification. |
| Real applications under Pikes | **PARTIAL, narrow** | Real unmodified `foot 1.29.0-2` (terminal app + PTY input) and `waybar 0.16.0-3` (layer-shell panel) pass their courts; real `quickshell 0.3.2-1` runs the Pikes-authored slice plus D143 bounded unmodified shell bring-up (4 layers) and D144 external closed Hyprland IPC adapter real-shell court (5 layers incl dock, `Quickshell.Hyprland` connected). D133 adds a bounded real **GTK3 3.24.52 + Qt6 6.12.1** fixture court (`./lab/run real-apps-court`, `real-apps-court-1798460759`, 10/10 scenarios, software-headless): fixed-size frameless form entry/submit via target-bound input, real `GtkMenu` popup capture/pointer/keyboard/dismissal, toolkit clipboard GTK↔Qt, 50 ms animation, worker SIGKILL recovery, stale target lifecycle, lock rejection and log redaction. D141/§51 extends this court (`real-apps-court-1798481392` PASS 2/2) with a real GTK3 + `gtk-layer-shell 0.10.1` layer bar (`pikes-gtk-layer-bar`, 320x24, zone 24, keyboard on-demand), real `GtkMenu` with real submenu (`Sub A`/`Sub B`), popup grab focus/pointer routing, item/Escape/outside-click dismissals, byte-exact bar-only pixels, null-buffer popup lifecycle and hidden-scene worker SIGKILL recovery (`epoch 1->2`, connection preserved, post-recovery `Sub B`; layer-bar elapsed 1743 ms). D134 adds an optional pinned **real unmodified Chromium 159.0.8154.112** layer and bounded court (`./lab/run browser-image`, `./lab/run browser-court`): 9/9 historical `browser-court-1798462657` and D141/§51 `browser-court-1798478670` PASS 10/10 (software-headless, 320x240, fixed local `file://` page) adds capture-driven control detection from captured pixels (input/submit/toggle/beta, ±8 CSS-color tolerance with defensive size/density checks) to the existing startup/map/capture, target-bound form fill/submit, native `<select>` popup layer capture + keyboard selection and in-page custom menu, Chromium↔real `wl-paste`/`wl-copy` clipboard (D135 bounded same-action selection-serial reuse), animation, worker SIGKILL recovery, stale target lifecycle, lock rejection and redaction. **NOT RUN/not claimed:** Firefox, Electron, nested/parent-hidden, physical GPU/presentation, waybar/Quickshell/Mousepad/stock shell menu item functionality, general browser/browser-chrome/video/Web-Store compatibility, broad desktop-menu/titlebar compatibility. No broad application/browser compatibility claim. |

## A.6 Unsupported operations fail explicitly (lab profile contract)

Any operation outside the lab profile must fail with an **explicit bounded
error**; unsupported operations must never return a success-shaped response,
silently no-op a compatibility request, pretend to have executed a Hyprland
command/query, or open an emulation socket. Verified behavior:

| Layer | Explicit failure behavior |
|---|---|
| Authority `ctl.sock` | Unknown command → `err unknown command\n`; malformed/extra args and invalid/out-of-range workspace/focus → `err usage: ...` / `err invalid ...` / `err workspace out of range`; `--wm` disabled or locked state → `err wm disabled` / `err locked`; oversized line → `err control line too long`; oversized response → `err response too large`; all bounded by nonblocking per-iteration budgets, idle/lifetime deadlines and max 8 pending connections. |
| `pikes session` / worker CLI | Unknown flags/arguments rejected with explicit `unknown ... argument` and nonzero exit (`lab-hooks` flags reject as unknown in production builds). |
| Wayland protocols | Invalid popup parent/positioner/grab/geometry/decoration requests post their normative bounded errors (`invalid_popup_parent`, `invalid_positioner`, `invalid_grab`, `not_the_topmost_popup`, `invalid_size`, `invalid_input`, `invalid_mode`, `already_constructed`, `orphaned`); valid popups/subsurfaces/geometry/decoration never terminate clients. Roleless/cursor surfaces complete/release callbacks without composing; layer-shell `get_popup` popups are implemented (D138/§48; unparented popup commit posts `xdg_surface.not_constructed`, invalid layer `get_popup` posts `invalid_surface_state`), and D139/§49 makes denied popup grabs dismiss the popup subtree gracefully without protocol error/disconnect while structural grab violations keep `invalid_grab`; unsupported layer-shell variants are not fabricated; selection requests without a valid user-action serial/focus/seat/connection are ignored silently (no disclosure/termination), DnD `start_drag` is a clean no-op, invalid selection mime/offer/action masks are ignored or post the bounded protocol error, and no protocol success is fabricated for unimplemented capabilities. |
| Native adapter | Malformed/unknown/inconsistent authority state is rejected (bounded response validation; `{"type":"error",...}` or nonzero exit); `--workspace`/`--focus` validation failure returns the authority `err` response and nonzero exit; no arbitrary command/path/shell execution. |
| Canonical control protocol | Closed JSON requests reject unknown/duplicate/malformed/over-bound input (`invalid_request`/`invalid_action`/`invalid_target`/`unsupported_version`; missing/malformed `expected_session_id` or `expected_layout_generation` on apply/rollback is `invalid_request`, missing/malformed `expected_session_id` on input is `invalid_request`, wrong session `stale_session`, stale optional `expected_layout_generation` `stale_layout_generation`, stale optional `expected_hierarchy_generation` `stale_hierarchy_generation` with expected/current hierarchy stamps; input also rejects `unauthorized`/`locked`/`unknown_window`/`window_gone`/`not_focused`/`no_target`/`state_rejected` and signed out-of-hierarchy coordinates `invalid_target` without state change); unsupported actions return `unsupported_action` with supported set; mutations reject `wm_disabled`/`locked`/`busy`/`stale_session`/`stale_layout_generation`/`unknown_window`/`deferred`; rollback rejects `transaction_not_found`/`already_rolled_back`/`irreversible_transaction`/`window_gone`/`transaction_superseded`; no state change on rejection, no panic, no arbitrary command execution; `physical_presentation_confirmed` never claimed on software headless/nested/synthetic guest paths. |
| `diagnose` / export | Extra arguments → `err usage: diagnose\n`; `pikes diagnose --schema` is standalone bounded schema output; export fixture requires `--schema PATH`, rejects unknown/duplicate/malformed fields, forbidden value characters, missing framing, non-numeric numeric fields, missing required fields, schema/version mismatch, oversized input/output with nonzero exit and no record. |
| Hyprland IPC compatibility | The separate external `pikes-compat-hypr` serves only the closed `.socket.sock`/`.socket2.sock` subset in §54 (strict `j/*` queries, closed dispatch mapping, bounded events); malformed/oversized/unknown requests return `invalid request`/`unknown request`/bounded `err ...`/`unsupported request`/`authority unavailable`, and mutating dispatch is refused while locked. D155 adds a bounded multi-call `hyprctl` CLI shim in the same binary (§64) for only closed local `getoption`/`--batch`/synthetic `devices` and forwarded closed `-j` queries/`dispatch`; all other commands (`hyprsunset`, keyword/reload/eval/switchxkblayout, etc.), malformed/control/oversize args and missing/invalid env/socket/authority fail closed nonzero with bounded stderr and empty stdout. No general `hyprctl` binary/commands or general Hyprland endpoint exists; callers expecting general `hyprctl`, arbitrary dispatch/Lua/eval, unsupported events or `omarchy-shell` IPC are not silently satisfied. |

## A.7 Laboratory exclusions / deliberate limits

- **Hyprland C++ plugin ABI** — permanently excluded from both profiles (no
  plugin loading, binary or source ABI compatibility, C++ headers/static hooks).
- **Unrestricted Lua in the core/authority/worker** — no Lua runtime in the
  persistent authority; no `hyprland.lua`/`default/hypr/*.lua` execution in
  core. The **external** compatibility adapter (`pikes-compat-lua`) runs the
  pinned system Lua 5.5.1 process with a bounded recording shim and installs
  only validated native/alias binding records; the authority links no Lua
  runtime and executes no Lua. Full Omarchy config semantics and arbitrary Lua
  callbacks remain outside the implemented slice.
- **No complete historical Hyprland config compatibility in the lab** — the
  external real-Lua adapter only loads the pinned Omarchy config and installs
  a validated keybinding subset; it does not apply exec-once/exec rules,
  environment, monitor rules, window/layer rules, animations/gestures,
  plugin configuration or Hyprland version quirks, and does not execute
  autostart/callback side effects.
- **No full Omarchy shell/plugin support, general Hyprland IPC/`hyprctl`/event
  socket emulation, Xwayland, portals, PAM/login/seat/logind/VT, physical
  GPU/DRM/input, multi-output/hotplug, clipboard history/sync/AI, DnD or IME,
  or visual effects** in the lab. D143 exercises the actual unmodified pinned
  Omarchy shell tree only for bounded layer/IPC-ping/listPlugins/menu-overlay/
  worker-recovery bring-up at software-headless 320x240 (D143's 4-layer scope
  had `HYPRLAND_INSTANCE_SIGNATURE` unset and `hyprctl` absent). D144/§54 adds
  only the separate external closed `pikes-compat-hypr` subset: signature
  `pikes-hypr-court` + adapter, `j/status`/`j/monitors`/`j/workspaces`/
  `j/clients`, closed dispatch mapping and bounded `.socket2.sock` events; the
  real-shell court observes 5 layers including dock (`omarchy-dock`),
  notifications panel Overlay, `Quickshell.Hyprland` connected and workspace/
  window/lock/recovery behavior. Still absent/not run: general `hyprctl` binary/
  commands (D155 adds only the bounded external multi-call `hyprctl` shim for
  the closed local/forwarded subset; all real-shell leaves of
  `omarchy-court-1798504301` record `warn_hyprctl_missing=0`), bounded D150
  `hyprland_global_shortcuts_v1`
  registration/typed bindings (46 registered shortcuts and
  `warn_global_shortcut_protocol=0` in all four real-shell leaves of
  `omarchy-court-1798496608` PASS 5/0; D151 combined real-shell+Lua live
  trigger court `omarchy-court-1798497197` PASS 6/0)
  (D149 implements bounded authority `hyprland_focus_grab_manager_v1` v1 with
  default `tests/hyprland_focus_grab.rs` 8 tests and `warn_hyprland_focus_grab=0`
  in all real-shell leaves of `omarchy-court-1798495397` PASS 5/0 including
  real dock-settings-menu outside-click dismissal; D148 implements bounded
  authority `hyprland_toplevel_mapping_manager_v1` v1
  with `warn_hyprland_toplevel_mapping=0` in both real-shell courts of
  `omarchy-court-1798493913` PASS 4/0; authority
  `zwlr_foreign_toplevel_manager_v1` v3 D146 has real-shell ActiveWindow court
  `omarchy-court-1798492589` PASS 4/0; D147 applies layer/layer-popup input
  regions so real bar middle-click closes via shell ToplevelManager in
  `omarchy-court-1798493272` PASS 4/0 (`pointer_focus=1:2`/`bar_key=1:2`,
  panel `1:8`, `close_click=PASS`); D153 applies committed toplevel/xdg-popup/
  subsurface input regions with deterministic fixtures plus post-commit
  existing real-app/shell/browser court regression PASS
  (`real-apps-court-1798502290` 2/0, `omarchy-court-1798502297` 6/0,
  `browser-court-1798502374` 1/0; no new D153-specific court)),
  `startup-cover.sock`, `omarchy-shell` CLI (pinned image lacks `socat`),
  DBus/PipeWire/NetworkManager/UPower/PAM/polkit/network/audio/tray, Python
  collectors, full menu item functionality and synthetic
  input. Minimal deterministic xdg popups/subsurfaces/
  window geometry and server-side border-ring decoration negotiation
  (D109–D112, D122) plus lean clipboard/primary selection fd mediation
  (D121/D124–D126, D128: real pinned `wl-clipboard 2.3.0` in isolated
  container/guest sessions, per-client data-control visibility and
  deterministic offer-exhaustion notification/recovery, conditional trusted
  data-control) are implemented with tests. D129 adds only an explicit
  authorized on-demand per-window capture agent primitive (default-deny
  controller allowlist/capability, worker-materialized PPM via SCM_RIGHTS,
  generation/freshness metadata, hierarchy/content-only coordinates, lock/
  worker-failure fail-closed, honest GPU/guest `capture_unavailable`, no pixel
  logs); D159/§68 makes capture bounds and input coordinates signed
  window-relative over the complete mapped hierarchy (popups outside parent
  geometry included, hierarchy generation/precondition/error added; D168/§74
  includes committed input-region routing in the hierarchy generation); D140/§50
  raises capture to independent 1080p+ bounds (max 4096
  per axis / 8,388,608 px / PPM ≤25,165,888 B / worker working ≤~56 MiB /
  4 pending / 64 MiB aggregate pending payload metadata, software-headless
  synthetic only); there is **no continuous screenshot service, GPU-backed
  capture, clipboard history/sync or authority image encoder**. D133 adds bounded
  real GTK3 3.24.52 + Qt6 6.12.1 fixture-client evidence and D134 adds an
  optional pinned real unmodified Chromium 159.0.8154.112 layer with a
  bounded fixed local file-page court (software-headless only, 320x240,
  targeted control input/capture, worker recovery/stale/lock/redaction); no
  Firefox/Electron suite, no general browser/desktop/video/Web-Store
  compatibility, no broad desktop-menu/toolkit compatibility, no SSD
  titlebar/widget toolkit, or full layer-shell/subsurfaces are claimed; D184
  proves the stock clipboard plugin text path and real-shell special event
  consumption only (image/sweep/persist/differential gate unverified); D138 adds only the
  bounded layer-shell `get_popup` popup subset with synthetic SHM/protocol
  tests; D139 adds shared surface-local coordinate ownership plus popup/grab
  correctness (§49), and D140 adds independent 1080p+ capture bounds (§50),
  both with bounded software-headless synthetic evidence only. D141/§51 adds
  test-only capture-driven Chromium and real GTK3 + gtk-layer-shell bar
  oracles (software-headless synthetic). D142/§52 extends `nested-bench` to
  10 alternating paired synthetic QEMU TCG trials in one guest
  (`nested-bench-1798482560`, 13 median wins and one honest zero-denominator
  hidden-idle-CPU loss; one foot workload, no browser/shell, documented
  asymmetries, not hardware/native). D143/§53 exercises the actual unmodified
  pinned Omarchy shell tree only for bounded layer/IPC-ping/menu-overlay/
  worker-recovery bring-up at 320x240 (D143's 4-layer scope had
  `HYPRLAND_INSTANCE_SIGNATURE` unset and no adapter); D144/§54 adds the
  separate external closed Hyprland IPC adapter subset and observes 5 layers
  including dock with `Quickshell.Hyprland` connected, while D155 adds only the bounded external
  multi-call `hyprctl` shim (closed local/forwarded subset; no general
  `hyprctl`) and bounded D150
  `hyprland_global_shortcuts_v1` registration/typed bindings are implemented
  (46 registered shortcuts, `warn_global_shortcut_protocol=0` in all four
  real-shell leaves of `omarchy-court-1798496608` PASS 5/0; D151 combined
  real-shell+Lua live trigger court `omarchy-court-1798497197` PASS 6/0)
  (D149 implements bounded authority `hyprland_focus_grab_manager_v1` v1 with
  `warn_hyprland_focus_grab=0` in all real-shell leaves of
  `omarchy-court-1798495397` PASS 5/0 including real dock-settings-menu
  outside-click dismissal; D148 implements bounded authority
  `hyprland_toplevel_mapping_manager_v1` v1 with
  `warn_hyprland_toplevel_mapping=0` in both real-shell courts of
  `omarchy-court-1798493913` PASS 4/0; D146 authority
  `zwlr_foreign_toplevel_manager_v1` v3 has real-shell ActiveWindow court
  `omarchy-court-1798492589` PASS 4/0,
  D147 bar middle-click PASS via shell ToplevelManager in
  `omarchy-court-1798493272`), startup-cover,
  service, full menu-item and synthetic-input gaps remain. Chromium
  `--no-sandbox --test-type` are bounded-container test-only flags, not a
  production configuration.
- **Not production-ready:** `--wm` is opt-in and minimal; default session mode
  is unmanaged stacked toplevels; software/headless and pinned llvmpipe
  fallback only.

## A.8 Laboratory evidence mapping

| Capability (lab section) | Current implementation | Evidence (courts / records / commits) |
|---|---|---|
| Persistent authority + replaceable worker + recovery | `src/core`, `src/session`, software worker | 100,000 recovery campaign `69490ae`; faults 101/101 copy+arena; `docs/contracts.md` §1–§11, §31; `docs/evidence.md` |
| Synthetic seat/input, focus, keymap descriptor, control fairness | `src/core/input.rs`, `src/session/wayland.rs`, `src/session/keymap.rs`, hooks (lab only) | `d8c9fa6` (M1 seat/input), `274d3b8` (D34/D35), D175, `tests/input.rs`/`tests/input_source.rs`, `docs/contracts.md` §17/§80 |
| Real terminal application | minimal xdg-shell/data-device graph, foot court | `4a2e270` (M1.1), `./lab/run app-court` 2/2, `docs/contracts.md` §20 |
| Real GTK3/Qt6 application workload (bounded fixtures) | real unmodified GTK3 3.24.52 + Qt6 6.12.1 processes, offline-compiled `tests/fixtures/{gtk_app.c,qt_app.cpp}` and D141 `gtk_layer_bar.c` (GTK3 + gtk-layer-shell 0.10.1) under `tests/real_apps_court.rs`, production `--wm` + capture/input controller, independent app logs as oracle | D133/D141, `docs/contracts.md` §44/§51, `./lab/run real-apps-court` `real-apps-court-1798460759` PASS (10/10, `toolkits=gtk3-3.24.52+qt6-6.12.1`, `gtk_capture_dimensions=300x220`, layers 1/2, 15 redacted `agent_input` events), `budget-1798460799` PASS (authority 37,931/38,600 SLOC, stripped unchanged 3,677,880 B), regressions `agent-input-court-1798460947`, `clipboard-court-1798460949`, `app-court-1798460952`, `capture-court-1798460955`, `lock-court-1798460956`; D141 `real-apps-court-1798481392` PASS 2/2: matrix summary 10/10 (`elapsed_ms=3379`) plus real GTK3 + gtk-layer-shell 0.10.1 layer bar `pikes-gtk-layer-bar` 320x24 zone 24 keyboard on-demand, real GtkMenu/submenu, 5 menu opens/2 submenu maps, activations, dismissals, byte-exact bar-only pixels and hidden-scene worker SIGKILL recovery `epoch 1->2` (`elapsed_ms=1743`), recorded `fmt-1798481366`/`fmt-1798481384`/`clippy-1798481389` PASS; **software-headless synthetic real-toolkit fixtures only**; Firefox/Electron/waybar/Quickshell/Mousepad/nested/parent-hidden/physical GPU/presentation NOT RUN and broad compatibility not claimed |
| Real unmodified Chromium workload (optional pinned browser layer, bounded local page) | `lab/browser_image.sh`, `lab/browser.lock`, `lab/browser-packages.lock`, `tests/browser_court.rs`, `tests/fixtures/chromium_page.html`, production `--wm` + capture/input controller, page JS title/console oracle, real `wl-paste`/`wl-copy` | D134–D135/D141, `docs/contracts.md` §45/§51, `./lab/run browser-image --force` `browser-image-1798461372` PASS (`chromium 159.0.8154.112-1`, 10 added/369 locked packages, no Python), historical `./lab/run browser-court` `browser-court-1798462657` PASS 9/9 (5,875 ms, peak 158,650,368 B, oom_kill=0, native select PASS, `chromium=Chromium 159.0.8154.112 Arch Linux`, `backend=software-headless`), current D141 `browser-court-1798478670` PASS 10/10 (`elapsed_ms=6367`, captured-pixel control detection `input=(125,30) submit=(65,70) toggle=(234,110) beta=(234,171)` with 4-connected ±8 CSS-color tolerance and size/density checks; `agent_input_events=10`, `typed_key_events=48`, `chromium_rss_kib=212488`, peak 235,200,512 B, oom 0; earlier `browser-court-1798478610` PASS 10/10 before moving Scenario 2b after Scenario 3; recorded `fmt-1798478602`/`fmt-1798478666`/`clippy-1798478606` PASS), `test-1798462432` 394 passed/38 ignored (historical), `test-1798483713` 422 passed/41 ignored (D141–D143 historical), D144 current `test-1798487408` 439 passed/42 ignored, D140 `budget-1798477945`/`footprint-1798477952` unchanged (no production change); **software-headless fixed 320x240 local file page only**; detection depends on fixture CSS colors within ±8; Firefox/Electron/nested/parent-hidden/physical GPU/general browser compatibility NOT RUN and not claimed |
| Minimal WM tiling/focus/workspaces + xdg configure/ack | `src/core/wm.rs` (D103–D105 pure dwindle tree, minimal gaps/border config), `--wm`, IPC v5 border metadata | `22366db` (M1.2), `b547d84` (D42), `f65e482` (D45), D103–D105, `./lab/run wm-court` 2/2 (`wm-court-1798385729`), `compat-court-1798386085` dwindle compare 15/15, §21 |
| Layer-shell panel, exclusive zones, stacking, theme, and `get_popup` popups | `src/core/layer.rs`, `src/core/theme.rs`, `src/session/surface.rs` (lazy `NodeRole::Layer`, layer-relative popup geometry/stacking/dismissal, shared `SurfaceMapping`/subtree retirement/depth), `src/core/input.rs` (`LayerPopupInputSurface` band ordering, paired key-serial grants), `tests/fixtures/gtk_layer_bar.c`, `tests/real_apps_court.rs`, `tests/layer_shell.rs`, `tests/layer_popups.rs`, `tests/layer_court.rs`, `tests/surface_hierarchy.rs` | M1.3/D46, D138/§48, D139/§49, D141/§51, D143/§53, D144/§54; `./lab/run layer-court` 2/2 (`layer-court-1798477207`), `tests/layer_popups.rs` expanded (`test-1798477340` 417 passed/0 failed/39 ignored; D140 `test-1798477758` 422 passed/0 failed/39 ignored; D141–D143 `test-1798483713` 422 passed/0 failed/41 ignored; D144 `test-1798487408` 439 passed/0 failed/42 ignored), `surface-hierarchy-court-1798477204` PASS, D141 `real-apps-court-1798481392` PASS 2/2 with real GTK3 + gtk-layer-shell 0.10.1 bar (menu/submenu, null-buffer, worker recovery, layer-bar 1743 ms), D143 real unmodified Omarchy shell 4 startup layers/menu overlay `1:10`/worker recovery (`omarchy-court-1798483632` PASS 2/2), D144 real unmodified Omarchy shell 5 settled base layers incl dock `omarchy-dock`/notifications panel Overlay with external closed Hyprland IPC adapter (`omarchy-court-1798487378` PASS 3/0, 25.74 s, peak 290,684,928 B, oom 0), `budget-1798477304` PASS / `footprint-1798477337` `budget_verdict=yes`, D140 `budget-1798477945` PASS / `footprint-1798477952` `budget_verdict=yes`, D144 `budget-1798486526` PASS / `footprint-1798486537` `budget_verdict=yes`; minimal panel+popup subset only, no full layer-shell/stock shell menu item functionality, no physical GPU/DRM/input |
| Fail-closed session lock + trusted-locker takeover/quarantine | `src/core/lock.rs`, `src/session/lock_auth.rs`, `ext-session-lock-v1` subset | `6fb5d58` (M1.4), `7028f38` (D49), `./lab/run lock-court` 4/4, §25 |
| Guest-local seat broker | guest-only uinput/evdev fixture | `81a9764` (D50), `./lab/run seat-court`, §26 |
| Accelerated→software presenter fallback | `src/core/presenter.rs`, bounded llvmpipe path | `3405a85` (D51/D54), `./lab/run fallback-court` 7/7, §27 |
| Native Omarchy adapter + Quickshell slice / unmodified pinned shell bring-up | `src/omarchy.rs`, `lab/omarchy-slice/shell.qml`, `tests/omarchy_court.rs` | `9b0bc15` (M1.5), `./lab/run omarchy-court` historical slice 1/1; D143/§53 unmodified shell test (`omarchy-court-1798483632` PASS 2/2, `elapsed_ms=2479`, container 4 s, oom 0: four layers/usable `0,26,320,214`, ping ok, 44 plugins, `omarchy.bar` enabled+active, `omarchy.menu` overlay `1:10` scene stack 4 kind overlay/hash change, hide/reopen, worker SIGKILL epoch 1→2 with shell PID/connections unchanged and recovered output epoch 2 `diff_pixels=0`, expected warning counts, `socat_present=false`; D143 explicit gaps: `HYPRLAND_INSTANCE_SIGNATURE` unset/`hyprctl`/`Quickshell.Hyprland`/dock/shortcuts/dispatch NOT RUN); D144 real-shell IPC court (`omarchy-court-1798487378` PASS 3/0, 25.74 s, peak 290,684,928 B, oom 0: signature `pikes-hypr-court`, 5 settled base layers incl dock `omarchy-dock`, notifications panel Overlay, `Quickshell.Hyprland` connected, `warn_hyprland_instance_signature_unset=0`/`warn_hyprland_ipc_errors=0`/missing-socket warning 0, workspace/window/refusal/lock/menu/worker-SIGKILL recovery with unchanged PIDs/active connection ids and `diff_pixels=0` though commits 86→101/scene_generation 95→110 advanced and accepted connections grew 45→47); D146 real-shell ToplevelManager follow-up (`omarchy-court-1798492589` PASS 4/0, 39 s, peak 292,270,080 B, oom 0): enables `omarchy.active-window` via `qs ipc`, hidden baseline, window/title/app_id fallback/second-window focus/authority close/hide, worker SIGKILL epoch 1→2 with unchanged width/bar hash/no stale close (`diff_pixels=0`); D147 layer/layer-popup input-region support (`omarchy-court-1798493272` PASS 4/0, `pointer_focus=1:2`/`bar_key=1:2`, panel `1:8`, `close_click=PASS` via shell ToplevelManager) resolves that bar middle-click gap; remaining gaps: general `hyprctl` binary/commands absent (D155 adds bounded external multi-call shim only); bounded D150 `hyprland_global_shortcuts_v1` registration/typed bindings are implemented (46 registered shortcuts, `warn_global_shortcut_protocol=0` in all four real-shell leaves of `omarchy-court-1798496608` PASS 5/0; D151 combined real-shell+Lua live trigger court `omarchy-court-1798497197` PASS 6/0) (D149 implements bounded authority `hyprland_focus_grab_manager_v1` v1 with `warn_hyprland_focus_grab=0` in all real-shell leaves of `omarchy-court-1798495397` PASS 5/0 including real dock-settings-menu outside-click dismissal; D148 implements bounded authority `hyprland_toplevel_mapping_manager_v1` v1 and both real-shell courts record `warn_hyprland_toplevel_mapping=0` in `omarchy-court-1798493913` PASS 4/0), no `startup-cover.sock`, no DBus/PipeWire/network/audio/tray/python3 collectors, full menu item functionality still NOT RUN; D147 bar pointer/middle-click PASS in `omarchy-court-1798493272`; pinned unmodified shell 4.6.3 at 320x240 software-headless only |
| External Hyprland IPC compatibility adapter (D144) | `src/bin/pikes-compat-hypr.rs` + `src/compat_adapter/hypr_ipc.rs` (std-only thin process + pure parser, no `pikes::`/I/O/process/Lua/shell execution); `tests/hypr_ipc_adapter.rs`; `tests/omarchy_commands.rs`; `lab/budget.sh`/`lab/run footprint`/`lab/budgets.env` | D144 (`3d77332` + `67da531` + `abae9d3`), `docs/contracts.md` §54, `docs/evidence.md` D144. Closed `.socket.sock` queries `j/status`/`j/monitors`/`j/workspaces`/`j/clients`, closed dispatch mapping (`o.workspaces.focus`, `hl.dsp.focus` workspace/monitor/window/direction, `hl.dsp.window.set_prop(no_anim)` no-op/move/close/float/fullscreen), bounded `.socket2.sock` events (no initial replay); strict `XDG_RUNTIME_DIR/hypr/<SIG>` layout (0700/0600), signature 1..=64 `[A-Za-z0-9._-]`, interval 20..=1000, request ≤4096 B, event clients ≤8/64 KiB queue, log ≤64 KiB closed tokens, 2 s ctl timeout/64 KiB cap; lock check + authority guard. Validation `fmt-1798485355`/`clippy-1798485360`/`shell-1798485376`/`shell-1798485386`/`test-1798485389` (426/0/41), `fmt-1798486460`/`clippy-1798486462`/`shell-1798486463`/`test-1798486467` (439/0/41 pre-court), `budget-1798486526` PASS, `footprint-1798486537` `budget_verdict=yes`, `fmt-1798487375`/`clippy-1798487377`, `omarchy-court-1798487378` PASS 3/0/25.74 s, final `test-1798487408` 439/0/42; measured authority 38,965/39,400 SLOC, adapter Rust 3,466/3,550 (Lua 1,599 + Hyprland 1,867), deployment 45,581/46,400, Hyprland adapter 1,708,912/1,760,000 and 492,704/512,000 B, deployment stripped 4,856,416/4,950,000 B, ready RSS 4,876/6,144 budget / 5,004/6,144 baseline; **closed subset only**; D155 adds bounded external multi-call `hyprctl` shim (closed local/forwarded subset, no general `hyprctl`; `omarchy-court-1798504301` PASS 7/0 `warn_hyprctl_missing=0`; adapter Rust 3,935/4,030 SLOC, Hypr binary 1,848,240/1,925,000 and 515,176/536,000 B, `budget-1798504428` PASS / `footprint-1798504459` `budget_verdict=yes`); bounded D150 `hyprland_global_shortcuts_v1` registration/typed bindings are implemented separately (46 registered shortcuts, `warn_global_shortcut_protocol=0` in all four real-shell leaves of `omarchy-court-1798496608`; D151 combined real-shell+Lua live trigger court `omarchy-court-1798497197` PASS 6/0); bounded authority `hyprland_toplevel_mapping_manager_v1` v1 D148, `hyprland_focus_grab_manager_v1` v1 D149 and (D150 global) are separate authority protocols with `warn_hyprland_toplevel_mapping=0`/`warn_hyprland_focus_grab=0`/`warn_global_shortcut_protocol=0` in the real-shell courts, no DBus/PipeWire/services, no full shell/drop-in (authority `zwlr_foreign_toplevel_manager_v1` v3 is separate D146, real-shell ActiveWindow court `omarchy-court-1798492589` PASS 4/0) |
| Repeated paired synthetic nested comparison | `src/backend/nested_bench.rs` (`nested-court` feature harness), `lab/nested_court.sh --mode bench`, `lab/run nested-bench`, `lab/manifest.env` | D137/D142, `docs/contracts.md` §47/§52, `fmt-1798482551`/`clippy-1798482553`/`shell-1798482553` PASS, smoke `nested-bench-1798481944` PASS 2/2, initial full `nested-bench-1798482067` PASS 10/10, final `nested-bench-1798482560` PASS 10/10 complete pairs (`elapsed` guest_wall 426 s/container 438 s, `memory.peak=2194862080 B`, oom 0): 14 metrics, 13 median wins for Pikes (startup_total ratio 0.341, visible compositor PSS 0.122, visible idle CPU 0.063 etc), one honest zero-denominator numeric loss (`hidden_idle_cpu_ms` Pikes 20 ms vs Hyprland 0 ms, `NOT_RUN_denominator_zero`, 8 zero-denom trials), all functional counts 10/10 (Hyprland hidden task NOT_RUN, recovery not_applicable); **one actual QEMU TCG llvmpipe guest, same parent Hyprland 0.57.2, one foot workload, no browser/Omarchy shell/adapter, not hardware/native** |
| Pre-RC trust/budget/boundary/footprint | `src/session/input_source.rs`, `tests/authority_boundary.rs`, `docs/architecture-budget.md` | `5f08960` (D53–D55), `./lab/run footprint`, §29 |
| Simplified session supervisor (deterministic admission gate, fail-closed `/proc` retirement, unique per-launch 0700 runtime ownership, preserved user `XDG_RUNTIME_DIR`/session env, role-specific `WAYLAND_DISPLAY` (authority absolute, fallback native none), bounded proven-retired launch retention, positive early-exit proof, live-control-socket gate release, explicit `SpawnFailed` vs `Unknown` taxonomy) | `src/core/session_supervisor.rs`, `src/supervisor.rs`, `src/session/admission.rs`, POSIX sh fixture | D60/D64/D65/D70/D74/D75/D79/D120, `./lab/run session-fallback-court` 13/13 twice (`session-fallback-court-1798410611`, `session-fallback-court-1798410620`, contract-only), `tests/session_supervisor.rs` 16/16 (`test-1798410524`), §30; real guest fallback-role env verification in `compat-court-1798324429` (QEMU TCG synthetic guest) |
| Read-only diagnostic control plane + schema + journal export fixture | `src/core/diagnose.rs` (canonical schema), `ctl diagnose`/`pikes diagnose`, `pikes diagnose --schema`, `lab/journal_export.sh`, `tests/diagnose.rs` | D58/D59 + D62, `docs/contracts.md` §32/§33, `docs/evidence.md` records; open gates in Part B |
| Canonical control protocol (six frozen operations + explicit capture and target-bound input) + shared-command reversible transactions (session/layout-generation-bound, explicit window targets, confirmation levels) | `src/core/control.rs` (typed schema/JSON, protocol v5), `src/core/control_presentation.rs` (presentation-only descriptions/capabilities), `src/core/wm.rs` (shared reducer), `src/core/mod.rs` (checked capture bounds), `src/session/{control_plane,capture,agent_input,window_identity,wm}.rs`, `src/control_cli.rs`, `pikes capabilities|inspect|events|validate|apply|rollback|capture|input`, `tests/control_plane.rs`, `tests/control_plane_court.rs`, `tests/native_commands_court.rs`, `tests/capture_window.rs`, `tests/capture_court.rs`, `tests/agent_input.rs`, `tests/agent_input_court.rs` | D63/D66/D69/D88/D90/D91/D94/D96/D129/D131/D140, `docs/contracts.md` §34/§42/§43/§50, `docs/control-plane.md`, `control-plane-court-1798456951` 4/4, `native-commands-court-1798456957` 1/1, D140 `capture-court-1798477755` PASS, `capture_window` 10/10 (`test-1798477758` 422 passed/0 failed/39 ignored; includes 4096×2049 pixel overage rejection and 1920×1080 full oracle), `agent-input-court-1798477823` PASS, `docs/evidence.md` records; eight closed actions over the shared `WmCommand` reducer (move with optional atomic follow/swap/focus/workspace/float/fullscreen reversible, close irreversible), D96 obscured `focus.window` validates/applies as atomic fullscreen takeover with exact rollback (`focus.direction` no-candidate `no_target`); explicit capture/input scoped controller capabilities (default deny, no delegated agent identity; same-UID exe trust not hostile isolation), capture independent bounds D140/§50 (4096 dim, 8,388,608 px, PPM ≤25,165,888 B, worker working ≤~56 MiB, 4 pending / 64 MiB aggregate pending metadata, six new capabilities limit fields), no continuous service/GPU capture, no general input stream/application persistence claim; `physical_presentation_confirmed` unavailable on software/nested/synthetic guest paths; D102 map takeover verified by `tests/wm.rs`/`tests/control_plane.rs` |
| External real-Lua compatibility adapter vertical slice | `src/bin/pikes-compat-lua.rs`, `src/compat_adapter/{protocol.rs,hl_shim.lua}`, `src/core/bindings.rs`, `src/session/adapter_ipc.rs`, `./lab/run lua-adapter-court`, `lab/lua_audit.sh`, `tests/compat_lua_adapter.rs` | D82/D83/D84/D85/D86/D88/D90/D95, `docs/contracts.md` §37, `lua-adapter-court-1798353357`, `shell-1798353369`; real pinned Lua 5.5.1 loads unmodified config and installs 140 records (44 native/58 alias/38 globals, 112 explicitly skipped; `global:51` removed via D150); configured table replaces defaults/unbound pass-through; trusted bounded read `io.popen` (4 load probes + 8 completion-matrix probes; real exit/signal/timeout status) vs discovery denial (2); shared directional/close/float/fullscreen/workspace-1..10/follow wire tokens run directly in Rust; external commands async via adapter; authority native shortcuts/lock/renderer-restart preserved; full config semantics/hyprctl/Quickshell/callbacks OPEN |
| Replaceable nested 1280×720 parent-Wayland presenter backend | `src/backend/nested_worker.rs` (feature `nested-presenter`), neutral authority mode/plumbing + stable per-session `PIKES_SESSION_ID` app_id, parent wl_seat→trusted `input.sock` bridge with per-worker-epoch single-use token fencing, guest court/input fixtures (feature `nested-court`) | D97–D102/D116/D117/D118, `docs/contracts.md` §38, `./lab/run nested-court` PASS (`nested-court-1798410724` seed 20261225, guest wall 253 s, 29 screenshots, 70 transcript lines): pinned guest Hyprland 0.57.2 parent + virtio-gpu/llvmpipe + uinput, real foot terminals + deterministic client, keyboard/pointer/shortcuts/float/fullscreen, stable app_id `pikes-dff00bdcbc945f77` and parent rule (`hl.window_rule({ match = { class = "pikes-dff00bdcbc945f77" }, workspace = "1 silent" })`) placing replacement outer windows on hidden workspace 1 with no `hyprctl` move/focus theft/visible entry across repeated hidden kills while preserving inner connections/PIDs/content, genuine hidden+visible `SIGSTOP` stall detection (2 s bounded TCG watchdog; hidden detect 2,002,604 µs/visible 2,002,420 µs) with new epoch/PID and old-worker `SIGCONT` fenced/stale-rejected or retired, two hide/show cycles via parent workspace switch (callback-only 2 s informational hidden detection, pending max 1/coalesced, idle CPU, byte-exact latest on show), hidden SIGKILL recovery, six worker SIGKILLs preserving inner state while recreating outer window, parent-close/Ctrl+Alt+Escape intentional close with no auto-respawn then explicit `restart-presenter` restore, focused scoped `zwp_keyboard_shortcuts_inhibit_manager_v1` SUPER+G delivery/release, per-epoch input token validation, worker-confirmed + parent-confirmed but never physical evidence, log redaction scan ok, inner lock input isolation and explicit non-parent-desktop security; QEMU TCG synthetic parent only, no physical GPU/host devices/runtime resize; hidden detection is informational callback progress (buffer release not presentation), workspace-switch hide is not all occlusion/minimize policies; production 500 ms stall default verified hostless (`test-1798410524`), real seat hotplug/backpressure guest induction gaps documented |
| D103–D105 dwindle layout, minimal gaps/borders, adapter style config and xdg-shell tiled states | `src/core/wm.rs` (`DwindleNode`, `WmConfig`, border inset), `src/core/mod.rs` `BorderStyle`, `src/ipc.rs` v5, `src/backend/{software,gles_worker,worker,nested_worker}.rs` border ring, `src/session/{wm,adapter_ipc,status,control_plane,mod,wayland}.rs`, `src/compat_adapter/{protocol.rs,hl_shim.lua}`, `examples/wmprobe.rs` | D103–D105, `docs/contracts.md` §21/§37, `./lab/run compat-court --mode all` (`compat-court-1798386085`: pinned Hyprland 0.57.2 + Omarchy, `dwindle_reference_compare=matched=15 mismatched=0`), `./lab/run nested-court` PASS (`nested-court-1798385828`: 3 real windows dwindle 1280×720, exact active/inactive border+gap pixels before/after worker kill), `gl-seam-1798385628` (GL border parity), default suite 331 passed/32 ignored; minimal closed subset only, no full layout/decoration/animation/rules config, synthetic guest only |
| D109–D122 surface hierarchy: minimal xdg-shell v3 popups/positioners, wl_subsurfaces, xdg window geometry and server-side border-ring xdg-decoration; serial provenance/same-root-tree authorization + keyboard focus, parent-relative stacking, atomic locked/unlocked synchronized hierarchy commits and atomic locked child removal; lean clipboard/primary selection fd mediation | `src/core/surface.rs` (pure positioner/window-geometry math, `#![deny(unsafe_code)]`), `src/session/surface.rs` (authority hierarchy/flattening/parent-relative stacking/pointer regions/serial-authorized grabs/popup keyboard focus/atomic admission+removal/lock/hidden/recovery), `src/session/{wayland,mod,wm}.rs`, `src/core/{mod,input}.rs`, `src/ipc.rs` v6, `src/backend/{software,gles_worker,worker,nested_worker}.rs`, `tests/common/surface.rs`, `tests/surface_hierarchy.rs`, `tests/surface_hierarchy_court.rs` | D109–D122, `docs/contracts.md` §39/§40/§41, default suite `test-1798413239` 370 passed/0 failed/34 ignored (`surface_hierarchy` 20/20: serial cross-client/wrong-seat/reuse/stale/focus-enter/unrelated-surface matrix, popup keyboard focus/leave/restore, parent-relative stacking/pointer/recovery, locked/unlocked synchronized commit atomicity under 32-layer and snapshot-budget exhaustion, locked/Engaging/Lost/recovering synchronized child-unmap removal atomicity without resurrection/release/callback issues), `surface-hierarchy-court-1798412611` PASS (`decoration_mode=server_side`, 8 cycles/8 recoveries, fd 17/17, RSS 8,720 KiB), `faults-1798412609` 101/101 copy+arena, `budget-1798412667` PASS (authority 34,162/34,800 SLOC, stripped 3,432,880/3,584,000 B, ready RSS 4,872/6,144 KiB), `nested-court-1798412773` PASS; minimal deterministic subset only, no full desktop menu toolkit, no SSD titlebars/widget toolkit, no unmodified GTK/Qt/Firefox suite and no stock Omarchy clipboard plugin/Quickshell shell execution at this stage (D121–D127 later added real pinned `wl-clipboard 2.3.0` isolated container/guest utility evidence and conditional trusted data-control; D184 later executes the stock plugin text path in the real unmodified shell; differential behavioral row still OPEN) and no clipboard history/sync/AI/DnD |
| D121–D130 lean clipboard/primary selection mediation, real pinned wl-clipboard/data-control compatibility, per-client visibility/offer-exhaustion recovery, explicit authorized per-window capture and minimal server-side decoration negotiation | `src/session/selection.rs` (single selection state, per-client can_view visibility, allowlist, Deferred/empty state, fd forwarding), `src/session/capture.rs` (capture authorization/select/bounds/generations/memfd/SCM_RIGHTS/PPM validation), `src/session/surface.rs` (hierarchy capture layers), `src/session/{wayland,mod}.rs`, `src/core/{input,control,control_presentation,mod,journal}.rs`, `src/ipc.rs` v7, `src/backend/{worker,gles_worker,drm_session_worker}.rs`, `src/{main,ctl,control_cli}.rs`, `tests/clipboard_selection.rs` 13/13, `tests/clipboard_tools.rs` 2/2, `tests/capture_window.rs` 10/10 (D140), `tests/{clipboard_court,capture_court}.rs`, `tests/common/{surface,mod,data_control,capture}.rs`, `tests/surface_hierarchy.rs`, `tests/surface_hierarchy_court.rs`, `lab/{nested_court.sh,compat_behavior_court.sh,image.lock,manifest.env,run}`, `examples/wmprobe.rs`, `lab/compat_court.sh` | D121–D130/D140, `docs/contracts.md` §40/§41/§42/§50, `test-1798456846` 385 passed/0 failed/35 ignored, D140 `test-1798477758` 422 passed/0 failed/39 ignored, `capture-court-1798477755` PASS (plus D140 1080p oracle and 4096×2049 pixel-overage rejection), `clipboard-court-1798456906` PASS (8 cycles, 32 transfers, 9 worker-kill recoveries, fd 16..36, RSS 9,752 KiB, per-client visibility, offer clear/suppress/resume, real wl-clipboard), `capture-court-1798456908` PASS (exact hierarchy oracle, hidden workspace, modes/generations/freshness, CLI 0600+hash, auth/lock/worker failure, no pixel logs), real pinned `wl-clipboard 1:2.3.0-1` container + guest `nested-court-1798457087` PASS (`wl_clipboard_phase` oracle/second/clear/watch/worker recovery), `surface-hierarchy-court-1798456908` PASS (`decoration_mode=server_side`), `budget-1798456960`/`footprint-1798457003` PASS (authority 36,528/37,200 SLOC, deployment 41,284/42,100, stripped 3,635,760/3,680,000 B, unstripped 32,965,072/33,500,000 B, ready RSS 4,972/6,144 KiB), `faults` 101/101 copy+arena, integrated 1,000/10,000 PASS, `drm-session-court-1798457076` guest TCG PASS; no titlebar/toolkit, no history/sync/AI/DnD/continuous capture/GPU capture; D184 executes the stock Omarchy clipboard plugin text path in the real unmodified shell (`omarchy-court-1798546757` PASS 9/0), while image/sweep/persist paths and the differential behavioral row remain OPEN |
| Permanent architecture regression budgets (production SLOC, authority RSS, idle CPU, normal-frame allocations/copying, dependencies, binary size, control-plane interference) | `lab/budgets.env`, `lab/budget.sh`, `tests/architecture_budget.rs`, `tests/bench.rs` (`control_plane_interference_bound`), `./lab/run budget`/`footprint`, `docs/architecture-budget.md` | D67/D71/D89–D140/D144, D144 `budget-1798486526` PASS (authority 38,965/39,400 SLOC (435 headroom; D139 deliberate measured revision 38,600→39,400 for coordinate/popup correctness; D144 ceiling unchanged), renderer 1,936/1,980, session/mod raw 6,770/6,800, nested presenter 1,214/1,225, adapter Rust 3,466/3,550 (Lua 1,599 + Hyprland 1,867; D144 revision 1,600→3,550), shim 753/800, deployment 45,581/46,400 (D144 revision 44,200→46,400), ready RSS 4,876/6,144 KiB, idle 0/0), D144 `footprint-1798486537` PASS (`budget_verdict=yes`; authority stripped 3,748,536/3,780,000 B, unstripped 33,604,168/34,000,000 B (D139 deliberate revision 33,500,000→34,000,000), Lua adapter 2,074,800/2,500,000 and 615,176/1,048,576 B, Hyprland adapter 1,708,912/1,760,000 and 492,704/512,000 B, combined stripped 4,856,416/4,950,000 B (D144 revision 4,400,000→4,950,000), baseline RSS 5,004 KiB, deps 64/70/125, hook strings absent), D140 `budget-1798477945`/`footprint-1798477952` PASS historically (authority 38,822/39,400 SLOC, adapter 1,599/1,600, deployment 43,571/44,200, authority stripped 3,739,608/3,780,000 B, unstripped 33,571,856/34,000,000 B, combined stripped 4,354,784/4,400,000 B, baseline RSS 5,184 KiB), D139 `budget-1798477304`/`footprint-1798477337` PASS (authority 38,744/39,400 SLOC, deployment 43,500/44,200, unstripped 33,566,088/34,000,000 B, stripped 3,739,936/3,780,000 B, deployment stripped 4,355,112/4,400,000 B), gates are lab regression bounds, not hardware/real-time guarantees |
| Differential compatibility court foundation + semantic/behavioral gate | `lab/compat_court.sh`, `lab/compat_behavior_court.sh`, `lab/compat-fixtures/*`, `lab/compat-requirements/requirements-v3.tsv`, `lab/hyprland_image.sh`, `lab/hyprland.lock`, `./lab/run compat-image`/`compat-court`/`compat-gate`/`compat-behavior` | D68/D72/D77/D78/D80, `docs/contracts.md` §35/§35.1/§35.2, `docs/compatibility-audit.md`; fresh real observation pair `compat-court-1798324429` (guest real Hyprland RAN, real supervisor fallback-role env verified + Pikes observation; `compat-compare/4` 88 rows = 13 MATCH / 67 DIFF / 7 UNKNOWN / 1 ARCHITECTURAL_DIFFERENCE); gate `compat-gate-1798324464` **FAIL** (53 required, 13 MATCH, 40 failed; behavioral 9 required, 0 proven, provenance missing); comparator/gate self-tests PASS 33 cases (harness contract only); `compat-behavior` OPEN 9/9 with honest OPEN evidence; real Omarchy shell/workflows still OPEN |

# Part B — Target compatibility profile (`pikes-omarchy-target-profile/1`, release requirement)

**Status: OPEN / NOT MET.** Drop-in compatibility is a target until achieved.
This section is the release requirement for Omarchy Quattro; it is not a claim
about the current lab implementation.

## B.1 Release requirement and target workflows

Release target: **Omarchy Quattro `v4.6.3` commit
`470ba00c2fc246eaa5903863d9a81c48225687e1`** runs its stock acceptance tests
and supported workflows on Pikes with the pinned Omarchy/Hyprland surface,
themes and dotfiles, and an existing user Hyprland configuration translated
through a validated compatibility adapter. Required target workflows:

1. **Stock Omarchy acceptance tests** pass against Pikes (upstream acceptance
   tests are observed to use a nested headless Hyprland and disposable VM; the
   Pikes lab remains Python-free and does not embed Python — acceptance
   execution is an explicit release gate, not silently skipped or stubbed).
2. **Essential keybindings, workspaces, tiling and focus** behave as Omarchy
   users expect: workspace switching, tiling/layout behavior, focus and swap
   shortcuts, and configurable keybindings/mousebinds through validated
   translation.
3. **Required window rules and monitor config subset:** the pinned Omarchy
   configuration's window rules (workspace assignment, floating, layer rules,
   opacity/corner radius where required) and monitor configuration subset
   (outputs/modes/scale/transform) are applied through validated translation;
   unsupported rules fail explicitly rather than being silently ignored.
4. **Hyprland IPC queries/commands/events translated only for supported
   workflows:** `hyprctl` queries/commands and `.socket.sock`/`.socket2.sock`
   events actually observed in the pinned Omarchy shell/plugins are served by
   the external adapter with explicit bounded errors for unsupported
   queries/commands; no pretend compatibility.
5. **Omarchy shell and Quickshell integration:** fixture
   `/usr/share/omarchy/shell/**`, plugins, `omarchy-shell` IPC targets,
   `Quickshell.Hyprland` integration, notification/tray/OSD/idle/lock UI paths
   used by the pinned release work unmodified through the adapter/renderer
   split.
6. **Themes and dotfiles preserved:** pinned themes (`colors.toml`, assets,
   fonts/icons) and user dotfiles are preserved and applied; no erasure of
   user environment/config by authority/fallback paths.
7. **Existing user Hyprland config compatibility via validated translation:**
   the pinned Omarchy configuration plus common user configs are parsed by the
   external compatibility adapter into a validated typed configuration; an
   unsupported key/rule/command is reported explicitly and never silently
   coerced or executed as arbitrary code.
8. **Validated Lua configuration subset required by the pinned Omarchy
   release:** the pinned release's actually required Lua configuration subset
   is inventoried and translated by the **external adapter** only. Unrestricted
   Lua is never embedded in or evaluated by the Pikes core/authority/worker.
9. **Visual effects evaluated against genuine compatibility requirement and
   performance budget:** animations, rounding, blur and related essential
   effects are owned by the replaceable renderer/presenter (or adapter-provided
   parameters), not the persistent authority; each effect is accepted only if
   required for compatibility and measured within the performance budget.
   They are not blanket-excluded from Pikes.
10. **Wayland application surface completeness needed by stock Omarchy apps
    and shell:** DnD, clipboard history/sync/manager behavior, IME/text-input,
    complete stock ToplevelManager consumers beyond bounded mapping
    (D149 bounded authority focus grab removes the focus-grab warning in
    all real-shell leaves of `omarchy-court-1798495397` PASS 5/0 including real
    dock-settings-menu outside-click dismissal; D148 implements authority
    `hyprland_toplevel_mapping_manager_v1` v1 with
    both real-shell courts `warn_hyprland_toplevel_mapping=0` in
    `omarchy-court-1798493913` PASS 4/0; authority
    `zwlr_foreign_toplevel_manager_v1` v3 D146 has real-shell
    ActiveWindow court `omarchy-court-1798492589` PASS 4/0; D147 resolves
    bar middle-click PASS via shell ToplevelManager in `omarchy-court-1798493272`),
    server-side titlebars/widget toolkit,
    layer-shell popups beyond the bounded `get_popup` subset, layer-shell
    subsurfaces/IME/input-method,
    server-side titlebars/widget toolkit,
    (minimal xdg popups/subsurfaces and minimal server-side border-ring
    decoration plus lean clipboard/primary selection mediation are implemented
    per D109–D111/D121/D122/D124–D126, and layer-shell `get_popup` popups per
    D138 §48; pinned `wl-clipboard 2.3.0` utilities are exercised in isolated
    Pikes container/guest sessions and D184 executes the stock
    `omarchy.clipboard` plugin fresh-history text path in the real unmodified
    shell (`omarchy-court-1798546757` PASS 9/0), while image/sweep/persist
    paths and the differential behavioral gate remain OPEN; bounded
    `ext-idle-notify-v1` v2 is implemented per D154,
    while screencopy/capture, portals, fractional scale/viewporter,
    multi-output/hotplug and touch remain required as actually needed by the
    pinned release).
11. **Xwayland** for stock applications/configurations that require it.
12. **Real Hyprland fallback/rollback execution** from the separate session
    supervisor, preserving the existing Hyprland login option and not touching
    live host login/configuration automatically.
13. **Production session/auth | physical platform:** real PAM/login trusted
    locker integration, seat manager/logind/seatd/VT, physical input and
    GPU/DRM/KMS/scanout are separate release gates; they are not satisfied by
    the lab software/synthetic fixtures.

## B.2 Architecture split (target ownership boundary)

| Component | Owns | Must not own / must not do |
|---|---|---|
| **External compatibility adapter** (separate process(es), off the presentation/input hot path) | Validated translation of Hyprland configuration, including the **real pinned Lua 5.5.1 runtime** executing unmodified pinned Omarchy Lua through a bounded host-API recording shim (no Lua subset reimplementation, no Lua in core) and emitting validated native/alias binding records; `hyprctl`/HTTP/IPC query/command/event translation for supported workflows; Quickshell/`omarchy-shell` integration; theme/dotfile translation; unsupported-operation explicit errors and bounded external-command dispatch | No persistent scene/epoch/security/lock ownership; no arbitrary command execution in the authority; authority never stores shell/command strings; never blocks input/presentation; no Lua/QML runtime in the authority; cannot bypass authority validation or retire client resources; external side effects are trusted-config/adapter-owned and not transactional |
| **Pikes core / session authority** (razor-thin, Rust-native, persistent) | Typed scene state, protocol semantics, security/lock truth, client connections and ownership, epochs/outstanding uses/resource retirement, deterministic recovery, bounded control-plane observation | **Hyprland/QML/Lua-aware-free:** no Hyprland config parser, no QML/Quickshell engine, no Lua runtime, no `hyprctl` emulation, no arbitrary command execution, no visual-effect logic in the persistent authority |
| **Replaceable renderer / presenter** (killable/replaceable process) | Composition, presentation/scanout, essential visual effects (animations, rounding, blur, opacity/shadows as required by compatibility budgets), completion evidence for its epoch | No authority state (scene/focus/lock/security/epochs); failure must be recoverable without client reconnect; effects must not force extra full-frame copies solely for recovery or violate measured performance budgets |
| **Permanently excluded** | — | **Hyprland C++ plugin ABI** (no plugin loading, binary/source ABI compatibility, C++ headers or static plugin hooks) is outside both profiles and outside Pikes |

Excluding a capability from the core is an ownership decision, not a blanket
exclusion from Pikes: config translation, IPC translation, Quickshell
integration and visual effects are realized outside the persistent authority.

## B.3 Acceptance matrix (target workflow → required target behavior → current lab status → evidence/gate)

| Target workflow | Required target behavior | Current lab status | Evidence / court / gate |
|---|---|---|---|
| Omarchy Quattro pin | `v4.6.3` commit `470ba00c2fc246eaa5903863d9a81c48225687e1` as acceptance baseline | Pin recorded; fixture sparse; real pinned Hyprland 0.57.2 reference runs only in the bounded synthetic QEMU TCG guest (no physical GPU); production integration OPEN | `lab/omarchy.lock`, `lab/hyprland.lock`, `docs/compatibility.md`; PARTIAL (pin + guest reference only) |
| Stock Omarchy acceptance tests | Upstream acceptance workflows pass against Pikes on pinned release | **OPEN** — not run; upstream tests rely on Python/Node; Pikes lab is Python-free | No acceptance court; gate OPEN |
| Essential keybindings/workspaces/tiling/focus | Configurable Hyprland-compatible keybindings/mousebinds, workspaces, tiling/layout/focus workflows | **PARTIAL** — opt-in `--wm` (10 workspaces, deterministic dwindle tiling matching pinned Omarchy reference for tested N=1..5, minimal gaps/border config from pinned Lua config, deterministic float/fullscreen/directional focus/close, default Alt table replaced by configured table, atomic follow move, D94 usable-area focus geometry, D96/D102 fullscreen focus/map takeover, xdg-shell tiled states for v2 clients) plus atomically installed validated native/alias binding records from the external real-Lua adapter of unmodified pinned Omarchy keybindings (`SUPER+RETURN` opens foot; configured workspace/focus/swap/move/follow/close/float/fullscreen native shortcuts share the Rust `WmCommand` reducer); D185 adds bounded keyboard relative `window.resize` split weights (§87); D227 adds exact stock `SUPER+mouse:272/273` drag/resize options and interactive floating mouse drag/resize (tiled refusal bounded; §123; current pinned install 232/86/95/51, 20 skipped); full Hyprland bind options/mousebinds beyond vertical wheel `mouse_down`/`mouse_up` (D181, §85) and stock pointer-button drag/resize/floating fullscreen-or-maximized keyboard resize/arbitrary layouts/tags/decoration remain **OPEN** | `tests/wm.rs` 21/21, `tests/control_plane.rs` 11/11, `tests/native_commands_court.rs` (`native-commands-court-1798385739`), `tests/wm_court.rs`, `./lab/run wm-court` 2/2 (`wm-court-1798385729`), `./lab/run lua-adapter-court` 1/1 (`lua-adapter-court-1798385730`), `compat-court-1798386085` dwindle compare 15/15; full gate OPEN |
| Window rules and monitor config subset | Pinned Omarchy/user required window rules and monitor config subset applied through validated translation | **PARTIAL — D196/D201/D209 closed authority window-rule placement/tag/opacity/expression/pin slice; monitor config and remaining rules OPEN** — the external Lua adapter parses the pinned closed property allowlist (match only `class`/`title`/`initial_title`/`tag`; `+/-tag`, `float`, `center`, literal or bounded-expression `size`/`move`, `fullscreen`, `maximize`, `border_size=0..20`, `no_initial_focus`, `tile=true`, `opacity`, boolean `pin`) and evaluates ordered rules with the existing bounded `rule_match.rs` matcher; the pure `rule_expr.rs` evaluator accepts only closed arithmetic over `monitor_w/h`/`window_w/h` with `+ - * /`, unary, `min`/`max`, parentheses, ≤64 bytes/≤64 tokens/≤16 depth, deterministic round-half-away-from-zero and 1..=4096/±16384 bounds (size before move, `window_w/h` from resolved size or D213 typed unknown; invalid winning expressions count unsupported and ignore only that property; D213 reading unknown `window_w`/`window_h` returns a distinguishable error instead of zero). Policy requests carry explicit monitor dimensions (8/9 fields; legacy 6/7 fail closed; D213 10/11-field requests carry strict window dimensions `- -` unknown or real inner logical `w h` with legacy 8/9 accepted as unknown), results emit 15-field `pinned` plus D213 optional 16th `deferred` flag (legacy 12/14/15 accepted), and `WindowPolicy.pinned` applies only to floating windows. D213 pre-map replies that need unknown window dimensions return `deferred=true`, schedule at most one bounded post-map eval with real inner logical dimensions from `Wm::rect_for`, and apply only resolved floating size/move/center when the window still exists, is unlocked, same generation/connection/workspace, otherwise count explicit `adapter_policy_unsupported` (no wrong zero-derived coordinate, no loop). D209 real pinned config is **74 rules/36 unsupported** (D196 51, D201 47): webcam-overlay/pip expressions and pin are supported; remaining deferred fields are idle_inhibit/keep_aspect_ratio/no_dim/no_anim/no_blur/no_shadow/no_screen_share/no_focus/rounding/stay_focused/suppress_event/workspace, xwayland/content/float/fullscreen/pin match keys, dynamic workspace modes and titlebar/plugin fields (D210 later proves the pinned floating workspace layout mode, default/current queries, saved-mode reload and runtime `window.open` callback arrangement through the persistent Lua runtime; scrolling/other non-dwindle layouts and dynamic open rules remain OPEN). The authority stages <=4 bounded pre-map pending maps (200 ms deadline/coalescing), validates token/generation/unlocked/connected state, applies authority tags/explicit floating rect (clamped/centered)/border override/initial fullscreen/maximized/pin atomically, and falls back deterministically on no adapter/rules/malformed/stale/timeout/disconnect/reload/full/queue-full/client-cancel/lock; `omarchy-state` optional `window_tags` and Hypr JSON truthful `tags`/`pinned` are preserved. Real proof: `working-day-court-1798600137`/`-1798600167` **29/12/6/0 across 47** (`window_rule_expressions` PASS: real pinned `WebcamOverlay-small` outer `242,157,38x43`/inner `244,159,34x39` border 2, `pinned:true`, `no_initial_focus`, workspace-2 visibility/pixels, worker SIGKILL, `rule_unsupported=36`; `window_rule_policy` 81 rules/38 unsupported); D213 `working-day-court-1798615765`/`-1798615805` **34/12/6/0 across 52** (`window_rule_deferred` real foot pre-map `deferred=1 window=-`, post-map `deferred=0 window=213x160`, final geometry `67,10,213x160`, configured `213x160`, zero-window coordinate absent, worker SIGKILL preserved; D209/D210 scenarios retained); D214 `working-day-court-1798632147`/`-1798632175` **34/12/6/0 across 52** (named open rule `name`/`enabled`, `workspace`/`modal`/negative match, string size/move pairs, runtime rule replace/disable; first-frame rule outer `58,38,205x163`/inner `60,40,201x159`, cascade-1 outer `94,74,205x163`/inner `96,76,201x159`, dwindle disable/post-dwindle tiled window) | `tests/compat_lua_adapter.rs` 65/65, `test-1798632073` 700/0/55, `docs/contracts.md` §97/§102/§110/§113/§114; full gate OPEN |
| Hyprland config translation | External adapter parses/validates pinned Omarchy/user config; unsupported keys fail explicitly | **PARTIAL** — external real-Lua adapter loads unmodified pinned config and validates/installs keybinding subset; trusted config mode runs bounded read `io.popen` (4 hardware probes; real exit/signal/timeout completion status on `handle:close()`) while discovery/audit mode denies without executing; unsupported binds explicitly counted/skipped; window rules (D196 bounded property/placement/tag slice: 74 pinned records, 51 unsupported counted), monitors/animations/gestures/autostart/hyprctl remain untranslated/OPEN | `docs/compatibility-audit.md` §5.1, `docs/contracts.md` §37/§97, `lua-adapter-court-1798353357`, `shell-1798353369`; full gate OPEN |
| Validated Lua config subset | External adapter runs the pinned real Lua 5.5.1 runtime and implements only the required Hyprland Lua API subset, producing validated typed records; never Lua in core | **PARTIAL** — pinned API inventory measured (`shell-1798353369`: 30 `hl.*` names/39 tokens; 252 bind calls; discovery records 618/2 denied probes, trusted records 624/4 load probes; completion matrix 8 trusteds/1 denied with real exit/signal/timeout status); unmodified pinned config loads with real Lua 5.5.1 and installs 140 validated records (44 native/58 aliases/38 globals) with 112 explicit skips (`global:51` removed; `keys_unsupported:13`, `option_unsupported:38`); verified configured `SUPER+RETURN`/native workspace 1..10/focus/swap/move/follow/close/float/fullscreen shortcuts/worker/lock/adapter-kill/reload (`lua-adapter-court-1798353357`) | Gate OPEN for full config semantics/callbacks/monitors/hyprctl/Quickshell; bounded D196 window-rule property/placement/tag slice (74 pinned records, 51 unsupported counted) and bounded slice court PASS |
| Existing user config compatibility | Validated translation of common user Hyprland configs; unsupported operations explicit errors | **OPEN** — not implemented | Gate OPEN |
| Hyprland IPC queries/commands/events | External adapter serves observed `hyprctl` queries/commands and `.socket.sock`/`.socket2.sock` events for supported workflows | **PARTIAL — closed external `pikes-compat-hypr` subset (D144/D191/D202/D203), gate OPEN**: D202 adds truthful `j/layers`/`j/instances`, `plugin list -j` `[]`, bounded `--instance <name>`/`0` current-instance matching and four extended closed boolean getoptions over additive `omarchy-state` pid/wl_socket/session_time/layer lines (real layer-client, locked/unmap truth, real-shell working-day + pinned jq proofs); D203 adds bounded single-flight `hyprctl reload` (`reload <token>`/`reload_ok`/`reload_error <reason>`, 4000 ms deadline, atomic last-known-good swap, old timer/callback cancellation, once-only `config.reloaded`, lock reject/isolation, worker/disconnect cancellation, `--instance` match) and truthful plain `configerrors` (clean empty or bounded `config error: <code>`, no `-j`/contents) proven with real Lua 5.5.1/pinned shim/foot (`lua-adapter-court-1798585357` 3/0) and `working-day-court-1798585952`/`-1798585991` (`hyprctl_reload` PASS, 28/12/6/0 across 46); `.socket.sock` `j/status` (`{"configProvider":"lua"}`), `j/monitors` (synthetic HEADLESS-1), `j/workspaces` (active+occupied numeric), `j/clients` (stable `0x<window_id>` addresses), D191 `j/activewindow`/`j/activeworkspace`/`j/cursorpos`/`cursorpos` from authority pointer state (plain `activewindow`/`activeworkspace` still rejected); closed dispatch mapping (`o.workspaces.focus`, `hl.dsp.focus` workspace/monitor/window/direction, `hl.dsp.window.set_prop(no_anim)` no-op/move/close/float/fullscreen plus D201 `set_prop opaque`/`getprop opacity` or `opacity_inactive`) over typed authority commands; `.socket2.sock` closed events (createworkspacev2/focusedmon/workspacev2/closewindow/movewindowv2/changefloatingmode/windowtitlev2/openwindow/activewindowv2/fullscreen/configreloaded/destroyworkspacev2), no initial replay, strict rejections, lock check+authority guard. **Gaps:** no general `hyprctl` binary/commands (D155/D191/D202 add only the bounded external multi-call shim for closed local `getoption`/`plugin list -j`/synthetic `devices` and forwarded closed `-j` queries/`--instance`/`dispatch`, all real-shell leaves `warn_hyprctl_missing=0` in `omarchy-court-1798583889` PASS 9/0), no general query/dispatch/event set, no keyword/setcursor, eval only bounded focus/workspace-mode templates (D213 succeeds only on exact `ok`; rejected/partial/uncertain/timeout/cancelled fail bounded with no saved workspace-mode file), no general Lua/shell execution; reload is only the bounded D203 transaction and configerrors only the bounded D203 query; bounded D150 `hyprland_global_shortcuts_v1` registration/typed bindings are implemented separately (46 registered shortcuts, `warn_global_shortcut_protocol=0` in all four real-shell leaves of `omarchy-court-1798496608` PASS 5/0; D151 combined real-shell+Lua live trigger court `omarchy-court-1798497197` PASS 6/0) (D149 implements bounded authority `hyprland_focus_grab_manager_v1` v1 with `warn_hyprland_focus_grab=0` in all real-shell leaves of `omarchy-court-1798495397` PASS 5/0 including real dock-settings-menu outside-click dismissal; D148 separates bounded authority `hyprland_toplevel_mapping_manager_v1` v1; authority `zwlr_foreign_toplevel_manager_v1` v3 D146 has real-shell ActiveWindow evidence), no `startup-cover.sock`, no `omarchy-shell` IPC, no DBus/PipeWire/services | `./lab/run omarchy-court` `omarchy-court-1798586019` PASS 9/0 (`warn_hyprctl_missing=0`, real zero-gaps panel `-74,0,394,240`): signature `pikes-hypr-court`, 5 layers incl dock/`Quickshell.Hyprland` connected, workspace/window/refusal/lock/menu/worker-recovery evidence; default `tests/hypr_ipc_adapter.rs` 11 tests; D202 `working-day-court-1798583736`/`-1798584015` real layers/instances/plugin/options/`--instance`; D203 `working-day-court-1798585952`/`-1798585991` (28/12/6/0 across 46) `hyprctl_reload`/`configerrors` + real startup reloads and `lua-adapter-court-1798585357` 3/0 real Lua/pinned shim/foot reload/hostile/lock/recovery; D144/D155/D191/D202/D203/D212/D213/§54/§64/§92/§103/§104/§112/§113; **gate remains OPEN** |
| Omarchy shell / Quickshell integration | Fixture `/usr/share/omarchy/shell/**`, plugins, `omarchy-shell` IPC, `Quickshell.Hyprland` work unmodified | **PARTIAL bring-up / gate OPEN** — Pikes-authored QML slice; D143 bounded unmodified pinned `/usr/share/omarchy/shell` bring-up at 320x240: D143 scope was 4 layers/usable `0,26,320,214`, `qs ipc` ping ok, 44 plugins, `omarchy.bar` enabled+active, `omarchy.menu` overlay layer `1:10` scene overlay/hash change, hide/reopen, worker SIGKILL recovery epoch 1→2 byte-exact (`omarchy-court-1798483632` PASS 2/2; `HYPRLAND_INSTANCE_SIGNATURE` unset/`hyprctl` absent). D144 adds the external closed Hyprland IPC adapter and real-shell court (`omarchy-court-1798487378` PASS 3/0, 25.74 s, peak 290,684,928 B, oom 0): 5 settled base layers/usable `0,26,320,214` incl dock `omarchy-dock` and notifications panel Overlay, `Quickshell.Hyprland` connected (`warn_hyprland_instance_signature_unset=0`, `warn_hyprland_ipc_errors=0`, missing-socket warning 0), workspace dispatch/events/byte-exact return, real window path with exact 68,480 px diff, lock refusal, menu overlay and worker SIGKILL epoch 1→2 with unchanged shell/adapter PIDs/active connection ids and recovered output `diff_pixels=0` (commits 86→101/scene_generation 95→110 advanced; accepted connections 45→47). **Gaps:** no general `hyprctl` binary/commands (D155 adds only the bounded external multi-call shim via private PATH symlink; all six real-shell leaves of `omarchy-court-1798504301` PASS 7/0 record `warn_hyprctl_missing=0`, was 4–7 in `omarchy-court-1798503624`, and real zero-gaps panel geometry `-74,0,394,240`; other expected warnings DBus=8, PipeWire=1, network=1, `python3`=25, `inotifywait`=1, theme-state=1, Qt ABI=1 may vary); bounded D150 `hyprland_global_shortcuts_v1` registration/typed bindings implemented (46 registered shortcuts, `warn_global_shortcut_protocol=0` in all four real-shell leaves of `omarchy-court-1798496608` PASS 5/0; D151 combined real-shell+Lua live trigger court `omarchy-court-1798497197` PASS 6/0) (D149 implements bounded authority `hyprland_focus_grab_manager_v1` v1 with `warn_hyprland_focus_grab=0` in all real-shell leaves of `omarchy-court-1798495397` PASS 5/0 including real dock-settings-menu outside-click dismissal; D148 implements bounded authority `hyprland_toplevel_mapping_manager_v1` v1 with `warn_hyprland_toplevel_mapping=0` in both real-shell courts of `omarchy-court-1798493913` PASS 4/0; D146 authority `zwlr_foreign_toplevel_manager_v1` v3 has real-shell ActiveWindow court `omarchy-court-1798492589` PASS 4/0; D147 resolves bar middle-click PASS via shell ToplevelManager in `omarchy-court-1798493272`); no `startup-cover.sock`; `omarchy-shell` CLI not used because pinned image lacks `socat` (direct `qs ipc`); no DBus/PipeWire/NetworkManager/UPower/PAM/polkit/network/audio/tray, no `python3`/agent collectors; menu overlay layer/scene/output observed but full menu item functionality not exercised; D147 real bar pointer/middle-click PASS via shell ToplevelManager (`omarchy-court-1798493272`, `pointer_focus=1:2`/`bar_key=1:2`, panel `1:8`, `close_click=PASS`); no physical GPU/DRM/input/seat/login; D184 adds real-shell special event consumer and stock clipboard plugin text path (`omarchy-court-1798546757` PASS 9/0) | `./lab/run omarchy-court` (`omarchy-court-1798493913` PASS 4/0 D148 real-shell mapping warning=0; `omarchy-court-1798493272` PASS 4/0 D147 real-shell ToplevelManager/ActiveWindow; `omarchy-court-1798492589` PASS 4/0 D146; `omarchy-court-1798487378` PASS 3/0 D144; `omarchy-court-1798483632` PASS 2/2 D143; slice court historical), D52/D143/D144/D146/D147/D148, `docs/contracts.md` §28/§53/§54/§56/§57/§58, final `test-1798494045` 495 passed/0 failed/43 ignored; D226 scoped ordinary-socket lock-screen admission for the unmodified shell lock plugin via explicit `--trusted-locker` allowlist + marked session `locker-launcher` group, real unmodified shell `missing-pam` environment check and labeled real Quickshell `WlSessionLock` lock/unlock/recovery/takeover harness (`omarchy-court-1798667535`/`-1798667627`/`-1798667743` 10/0); full stock PAM password auth remains environment-blocked; **gate G4 OPEN** |
| Themes/dotfiles preserved | Pinned Omarchy themes/assets/fonts/icons and user dotfiles preserved and applied | **OPEN** — only 3-key `colors.toml` parser (`background`/`foreground`/`accent`), no assets/fonts/icons/live apply | `tests/layer_shell.rs`, `./lab/run layer-court` 2/2 (minimal); gate OPEN |
| Wayland app protocol completeness | DnD/clipboard-manager utilities/IME/foreign-toplevel/idle/capture/portals/fractional-scale/multi-output/touch/layer-shell popups beyond `get_popup` and broad real-app toolkit coverage | **OPEN** — minimal popups/subsurfaces/window geometry/server-side border-ring decoration subset (D109–D111, D122), layer-shell `get_popup` popups (D138/§48, D139/§49 correctness), independent 1080p+ bounded per-window capture (D140/§50, software-headless synthetic), lean clipboard/primary selection mediation (D121/D124–D126) including real pinned `wl-clipboard 2.3.0` isolated container/guest court and conditional trusted data-control, and D141 real-application oracles (capture-driven Chromium and real GTK3 + gtk-layer-shell layer bar, software-headless synthetic) are implemented; DnD/history/sync, full stock Omarchy shell menu item functionality/plugins/`omarchy-shell` IPC remain absent/untested; D184 proves the stock clipboard plugin text capture/history/paste/overlay path and real-shell special event consumption (`omarchy-court-1798546757` PASS 9/0), while clipboard image/sweep/persist and differential gate remain OPEN. D143 brings up unmodified shell layers/IPC ping/menu overlay and worker recovery (4 layers, signature unset/`hyprctl` absent); D144 adds only the external closed Hyprland IPC subset (5 layers incl dock, `Quickshell.Hyprland` connected, workspace/window/lock/recovery); D155 adds only the bounded external multi-call `hyprctl` shim (no general `hyprctl`), bounded D150 `hyprland_global_shortcuts_v1` registration/typed bindings (46 registered shortcuts, `warn_global_shortcut_protocol=0` in all four real-shell leaves of `omarchy-court-1798496608` PASS 5/0; D151 combined real-shell+Lua live trigger court `omarchy-court-1798497197` PASS 6/0) (D149 bounded authority `hyprland_focus_grab_manager_v1` v1 removes the focus-grab warning in all real-shell leaves of `omarchy-court-1798495397` PASS 5/0 including real dock-settings-menu outside-click dismissal), `startup-cover.sock`, DBus/PipeWire/service and `bar_pointer_click` gaps (D146 adds authority `zwlr_foreign_toplevel_manager_v1` v3 with real-shell ActiveWindow court `omarchy-court-1798492589` PASS 4/0; D147 adds bounded layer/layer-popup input-region pointer routing so bar middle-click PASS in `omarchy-court-1798493272`, and D153 applies committed toplevel/xdg-popup/subsurface input regions with deterministic fixtures plus post-commit existing real-app/shell/browser court regression PASS (`real-apps-court-1798502290` 2/0, `omarchy-court-1798502297` 6/0, `browser-court-1798502374` 1/0; no new D153-specific court); D148 adds bounded authority `hyprland_toplevel_mapping_manager_v1` v1 with `warn_hyprland_toplevel_mapping=0` in both real-shell courts of `omarchy-court-1798493913` PASS 4/0); behavioral row remains OPEN | Part A.1/A.4/A.5, `docs/contracts.md` §44/§45/§51/§53/§54; gates OPEN |
| Xwayland | Stock X11 applications integrated | **OPEN** — not implemented | Gate OPEN |
| Visual effects (animations/rounding/blur/opacity/shadows) | Renderer/presenter-owned effects accepted where required by compatibility and within performance budgets; not core state | **OPEN** — not implemented; **not excluded from Pikes**; ownership is renderer/presenter/adapter only | No visual court/budget claim; gate OPEN |
| Real Hyprland execution/fallback | Supervisor starts/stops real Hyprland fallback safely with fresh-auth startup proof, positive unreleased pre-admission proof, reauth after admission, fail-closed retirement proof, role-specific preserved env | **PARTIAL / gate OPEN** — real unmodified pinned Hyprland 0.57.2 reference executes in a bounded QEMU TCG guest (virtio-gpu + llvmpipe; foot mapped; grim 320×240 PNG); the real in-guest supervisor fallback path launches real Hyprland as fallback role with verified role env (no parent `WAYLAND_DISPLAY`/`HYPRLAND_*`, preserved `XDG_RUNTIME_DIR`, socket/hyprctl/foot/PNG evidence; `compat-court-1798324429`); unprivileged-container attempt is BLOCKED (`CBackend::create() failed!`, exit 134); host/PAM/login/physical-GPU supervisor fallback remains NOT RUN/contract-only | `docs/contracts.md` §30/§35/D68/D79, `compat-court-1798324429`; `./lab/run session-fallback-court` 13/13 contract; D60/D64/D65/D74/D75/D79/§30; gate OPEN |
| Differential compatibility court + release gate | Version-pinned typed observations/comparator for identical workflow fixtures against real Hyprland and Pikes, classified explicitly from the versioned manifest into required_omarchy/required_app_interop/optional/intentional_exclusion/pikes_advantage; semantic predicates (`exact`, `version_ge:<min>`, `behavioral:<allowed success vocabulary>`) plus fresh paired-court provenance (`compat-behavioral-evidence/1`) and fail-closed release gate rejects required-row DIFF/UNKNOWN/missing/non-proven behavior, matching failures, stale/forged/static evidence and empty/incomplete/unclassified observations | **GATE FAIL (honest)** — harness self-tests PASS 33 cases (fixture-only, not Hyprland evidence); fresh real reference + Pikes observation (`compat-court-1798324429`, guest RAN, real Hyprland 0.57.2 + real supervisor fallback-role env verified): 88 rows = 13 MATCH, 67 DIFF, 7 UNKNOWN, 1 ARCHITECTURAL_DIFFERENCE; classification manifest `compat-requirements/3` 88 rows (21 required_omarchy, 32 required_app_interop, 28 optional, 6 intentional_exclusion, 1 pikes_advantage); release gate `compat-gate-1798324464` (`compat-gate/2`) **FAIL**: 53 required_for_gate rows (39 version_ge, 9 behavioral, 5 exact), 13 MATCH, 40 failed (29 missing values, 3 behavioral not proven, 7 UNKNOWN, 1 DIFF); 0 unclassified; behavioral required rows 0/9 proven, provenance missing; 3 Hyprland-specific protocols provisionally reclassified required_omarchy per pinned source audit; `compat-behavior` OPEN 9/9; Omarchy shell/config/keybinding/layer behavioral courts still OPEN | `docs/contracts.md` §35.1/§35.2, D72/D77/D78/D80, `docs/compatibility-audit.md`, `docs/evidence.md`, `lab/compat-requirements/requirements-v3.tsv`, `lab/compat_behavior_court.sh`; full workflow matrix gate **OPEN / FAIL** |
| Omarchy lock plugin / PAM lock UI | Real Omarchy lock UI works over fail-closed lock protocol and trusted auth | **PARTIAL — D226 scoped ordinary-socket admission + real unmodified shell lock-plugin environment check + labeled real Quickshell `WlSessionLock` harness; full stock PAM password UI/auth environment-blocked** — unmodified stock `plugins/lock/Service.qml` runs as a marked session child and truthfully reports `passwordPam:false` / `lock lock` -> `missing-pam` because `/etc/pam.d/omarchy-lock-password` is absent in the pinned image (no PAM/stock file faked or modified); a minimal real `/usr/bin/quickshell` `WlSessionLock`/`WlSessionLockSurface` harness (labeled harness, not stock QML) in a marked, allowlisted session group proves ordinary-Wayland lock/configure/ack/commit exact frame, secure verification, input isolation, capture/agent-input denial, renderer SIGKILL lock restore, adapter termination/replacement survival, unlock restore, locker termination Lost retention without ordinary frame leak, rejection of an allowlisted Quickshell outside the marked group, and authenticated takeover/unlock; `omarchy-court-1798667535`/`-1798667627`/`-1798667743` 10/0, `session_lock` provenance test, `docs/contracts.md` §122 | `tests/session_lock.rs`, `tests/omarchy_court.rs`, `./lab/run omarchy-court` 10/0, `./lab/run lock-court` 4/4 (subset), `docs/decisions.md` D226; full stock PAM gate OPEN (environment-blocked) |
| Production PAM/login/seat/logind/VT/physical input | Real session/auth/seat lifecycle and physical devices | **OPEN** — not implemented; guest seat/uinput fixture is synthetic | D50/§26; gates OPEN |
| GPU/DRM/KMS/physical scanout | Hardware presentation and physical output evidence | **OPEN** — headless software + pinned llvmpipe software-GL fallback only; guest VKMS is synthetic guest evidence | `docs/evidence.md`; gates OPEN |
| Hyprland C++ plugin ABI | — | **EXCLUDED (permanent, not a target)** | Both profiles exclude plugin loading/ABI |
| Drop-in compatibility acceptance | Omarchy v4.6.3 workflows/shell/config/themes preserved on Pikes | **OPEN / NOT MET** | **Drop-in compatibility is a target until achieved.** |

## B.4 Gates open and non-claims

The target acceptance criterion ("actual Omarchy shell and supported workflows"
plus stock acceptance tests) is **OPEN / NOT MET**. The classified release
compatibility gate is currently **FAIL** (`compat-gate-1798321612`, fresh real
observation pair `compat-court-1798321586`): 53 gating required rows
(`required_omarchy` 21 + `required_app_interop` 32), only 13 MATCH, 40 failed
(29 missing values, 3 behavioral not proven, 7 UNKNOWN, 1 DIFF; 18
`required_omarchy` failures and 22 `required_app_interop` failures),
0 unclassified; `optional` 28 DIFF, `intentional_exclusion` 6 DIFF and
`pikes_advantage` 1 ARCHITECTURAL_DIFFERENCE are reported but non-gating.
Semantic `version_ge` rows matched where Pikes meets the provisional floor
(e.g. `wl_compositor` 5>=4 vs reference 6, `xdg_wm_base` 1>=1 vs 7,
`wl_seat` 5>=5 vs 9, `zwlr_layer_shell_v1` 4>=4 vs 5); those version matches
are **not** behavioral claims (clipboard/subsurface/layer behavioral rows
remain UNKNOWN/not proven; D121 adds deterministic-client selection evidence,
D124–D126 add real pinned `wl-clipboard 2.3.0` container/guest utility
evidence and data-control allowlist/empty-selection/offer-lifetime behavior,
and D122 adds server-side decoration negotiation with pinned-Hyprland
reference probes; the differential behavioral court is not re-run as a pass
and `behavior.clipboard.transfer` remains OPEN: D184 proves the stock
Omarchy clipboard plugin text path in the real unmodified shell via
`omarchy-court`, but the differential behavioral gate was not re-run as a
pass and image/sweep/persist/differential reference workflows remain
unproven). Required behavioral rows (9: clipboard transfer,
subsurface composition, global shortcuts workflow, focus grab interaction,
night light color adjust, stock-shell layer behavior, config acceptance, IPC
surface/hyprctl semantic) are 0 proven (D149 bounded authority focus grab and
real-shell dock-menu outside-click dismissal are separate §59 authority
court evidence; this differential gate was not re-run after D149);
`config.accepted`/`ipc.*` are DIFF
`required_behavior_not_proven`. In the last recorded gate run, missing
required rows were 29 protocol globals (text-input/capture/screencopy/idle/
foreign-toplevel [D146 adds authority `zwlr_foreign_toplevel_manager_v1` v3
with real-shell `ActiveWindow`/`ToplevelManager` court
`omarchy-court-1798492589` PASS 4/0; this differential gate was not re-run after
D146]/output/layer/capture/decoration/dmabuf/viewporter/
fractional-scale/primary-selection/xwayland_shell and the three reclassified
Hyprland-specific protocols), plus `workspace.count` DIFF,
`layer.waybar.mapped` UNKNOWN, and the open behavioral courts
(`./lab/run compat-behavior` OPEN 9/9). The fresh D121–D127 Pikes observation
(`compat-court-1798420174`, `wayland_info_lines=34`) advertises
`wl_data_device_manager` v3 + `zwp_primary_selection_device_manager_v1=1` and
`zxdg_decoration_manager_v1=1`, with data-control globals omitted by default
(conditional on `--trusted-data-control`); guest reference
`compat-court-1798420087` RAN, `compat-behavior-1798420084` remains OPEN 9/0
(`wl-paste=yes`, `wl-copy=yes`, `hyprsunset=no`); the differential gate was not
re-run and these additions do not claim full stock-plugin behavioral
acceptance. Open gates are
the open rows above plus: Wayland app surface completeness; Xwayland; production
PAM/login/seat/logind/VT; real Hyprland fallback integration (reference-only guest execution exists); GPU/physical validation;
Hyprland config/IPC translation beyond the bounded external real-Lua keybinding slice and D144 closed external Hyprland IPC subset; full Quickshell/unmodified shell plugins, `omarchy-shell` IPC targets/`applyTheme`, full `Quickshell.Hyprland`/Hyprland IPC/`hyprctl` compatibility and full menu item functionality (D143 provides bounded 4-layer bring-up with signature unset/`hyprctl` absent; D144 provides closed `j/*`/dispatch/event subset with 5 layers incl dock and `Quickshell.Hyprland` connected, but no `hyprctl` binary/commands or general Hyprland dispatch/Lua (bounded D150 `hyprland_global_shortcuts_v1` registration/typed bindings implemented with 46 registered shortcuts and `warn_global_shortcut_protocol=0` in all four real-shell leaves of `omarchy-court-1798496608` PASS 5/0; D151 combined real-shell+Lua live trigger court `omarchy-court-1798497197` PASS 6/0; D149 bounded authority focus grab removes the focus-grab warning in all real-shell leaves of `omarchy-court-1798495397` PASS 5/0 including real dock-settings-menu outside-click dismissal), startup-cover, DBus/PipeWire/services or full menu-item functionality; D146 authority `zwlr_foreign_toplevel_manager_v1` v3 has real-shell ActiveWindow court `omarchy-court-1798492589` PASS 4/0; D147 resolves bar middle-click PASS via shell ToplevelManager in `omarchy-court-1798493272`; D148 implements bounded authority `hyprland_toplevel_mapping_manager_v1` v1 with `warn_hyprland_toplevel_mapping=0` in both real-shell courts of `omarchy-court-1798493913` PASS 4/0);
themes/dotfiles; visual effects; and the control-plane
Propose/model-diagnostics plus general config/action transactions
(`docs/control-plane.md`: Observe/Diagnose and the P1 six-operation
capabilities/inspect/events/validate/apply/rollback vertical slice for eight
closed shared-vocabulary explicit-target actions (seven reversible + close
irreversible) are implemented in the lab; the
optional Propose stage, model/LLM runtime, proposal engine and general
configuration transactions remain NOT IMPLEMENTED). Control-plane
authorization is local same-UID private-socket CLI trust only (no delegated/
scoped agent permissions implemented or advertised), mutations require
session+layout-generation binding, and `physical_presentation_confirmed` is
unavailable/never emitted on software headless/nested/synthetic guest paths;
permanent regression
budgets are documented in
`docs/architecture-budget.md` and are lab gates, not hardware/real-time
claims.

Honest non-claims for this tree (D137–D144 added to the same
synthetic-guest/software-headless limits; D139 coordinate/popup correctness,
D140 1080p+ capture bounds and D141 capture-driven Chromium/GTK layer-bar
oracles are bounded software-headless synthetic evidence only, with no real
4K application court and no physical GPU/capture/DRM/input/seat evidence;
D143 exercises the actual unmodified pinned Omarchy shell tree only for
bounded 4-layer/IPC-ping/listPlugins/menu-overlay/worker-recovery bring-up at
320x240 with signature unset/`hyprctl` absent; D144 adds only the separate
external closed Hyprland IPC adapter subset and real-shell 5-layer court incl
dock/`Quickshell.Hyprland` connected, workspace/window/lock/recovery, not a
full Omarchy desktop or full menu item functionality): **no full Omarchy shell/plugin support
(`omarchy-shell` IPC targets/`applyTheme`, plugin host, general
`Quickshell.Hyprland`/Hyprland IPC/event-socket/`hyprctl` emulation; D144 serves
only the closed `j/status`/`j/monitors`/`j/workspaces`/`j/clients`, closed
dispatch mapping and bounded `.socket2.sock` events in §54, with no `hyprctl`
binary/commands and no `startup-cover.sock` (D150 implements bounded
`hyprland_global_shortcuts_manager_v1` v1 registration/typed bindings; 46
registered shortcuts and `warn_global_shortcut_protocol=0` in all four
real-shell leaves of `omarchy-court-1798496608`; D151 combined real-shell+Lua
live trigger court `omarchy-court-1798497197` PASS 6/0)
(D149 implements bounded authority
`hyprland_focus_grab_manager_v1` v1 with `warn_hyprland_focus_grab=0` in all
real-shell leaves of `omarchy-court-1798495397` PASS 5/0 including real
dock-settings-menu outside-click dismissal; D148 implements bounded authority
`hyprland_toplevel_mapping_manager_v1` v1 with `warn_hyprland_toplevel_mapping=0`
in both real-shell courts of `omarchy-court-1798493913` PASS 4/0); D146's
authority
`zwlr_foreign_toplevel_manager_v1` v3 has real-shell ActiveWindow court
`omarchy-court-1798492589` PASS 4/0; D147 resolves bar middle-click PASS via shell ToplevelManager in `omarchy-court-1798493272`); D143's shell bring-up records explicit
gaps (`HYPRLAND_INSTANCE_SIGNATURE` unset/`hyprctl` absent); D144 observes 5
layers incl dock and `Quickshell.Hyprland` connected but still records no
`hyprctl` binary/commands; bounded D150 `hyprland_global_shortcuts_v1`
registration/typed bindings implemented (46 registered shortcuts and
`warn_global_shortcut_protocol=0` in all four real-shell leaves of
`omarchy-court-1798496608`; D151 combined real-shell+Lua live trigger court
`omarchy-court-1798497197` PASS 6/0) (D149 implements
bounded authority `hyprland_focus_grab_manager_v1` v1 with
`warn_hyprland_focus_grab=0` in all real-shell leaves of
`omarchy-court-1798495397` PASS 5/0 including real dock-settings-menu
outside-click dismissal; D148 implements bounded authority
`hyprland_toplevel_mapping_manager_v1` v1 with `warn_hyprland_toplevel_mapping=0`
in both real-shell courts of
`omarchy-court-1798493913` PASS 4/0; authority `zwlr_foreign_toplevel_manager_v1`
v3 D146 real-shell ActiveWindow court `omarchy-court-1798492589` PASS 4/0;
D147 resolves bar middle-click PASS via shell ToplevelManager in
`omarchy-court-1798493272`), no `omarchy-shell` CLI because pinned image lacks `socat`, no
DBus/PipeWire/NetworkManager/UPower/PAM/polkit/network/audio/tray, no
`python3`/agent collectors, full menu item functionality NOT RUN (D147 bar pointer/middle-click PASS in `omarchy-court-1798493272`), no physical GPU/DRM/input/seat/login; only the bounded
external real-Lua 5.5.1 compatibility-adapter vertical slice (unmodified
pinned config load + validated native/alias keybinding records, real
`SUPER+RETURN` terminal, worker/lock/adapter-kill/reload court) — no full
Omarchy config compatibility, monitor config/monitors/animations/gestures/
autostart semantics (D196 closes only the bounded window-rule placement/tag
slice), arbitrary Lua callbacks, or Lua in the authority; no general
`hyprctl`/Hyprland IPC/event socket emulation; no Xwayland; no visual effects; real Hyprland executed only as a
bounded synthetic-QEMU-TCG guest reference (not as a Pikes/Omarchy session or
fallback, no physical GPU); the nested presenter court's parent is likewise a
synthetic QEMU TCG guest Hyprland 0.57.2 + llvmpipe with synthetic guest
uinput, not a host/physical desktop; nested inner lock does not secure the
parent desktop and worker replacement preserves inner session state while
recreating the outer parent window/client identity (the replacement keeps the
stable per-session app_id so parent rules can place it; Pikes implements the
bounded D196 authority rule/placement slice, while the nested presenter court's
hidden-placement rule remains synthetic guest Hyprland evidence; guest SIGSTOP detection uses a bounded 2 s TCG watchdog while
production default 500 ms is verified hostless; D137/D142's
`./lab/run nested-bench` comparison court launches a PR-style nested
Hyprland 0.57.2 reference in the same software-only guest via a
private-namespace `/dev/dri` device-number swap (parent DRM master/namespace
untouched; private dbus/full desktop stack included on the Hyprland side),
now running `--trials N` default 10 isolated alternating paired trials and
recording `COMPARED_QEMU_TCG_SYNTHETIC` aggregates from one synthetic TCG guest
(`nested-bench-1798482560` 10/10 complete pairs: 13 median wins and one honest
zero-denominator hidden-idle-CPU loss; historical single-run
`nested-bench-1798471974` remains recorded); these are bounded synthetic-guest
observations with documented asymmetries (one foot workload, no browser/shell,
Hyprland hidden target-bound task NOT_RUN and recovery `not_applicable`), not
native/hardware performance, and the compat gate status is unchanged); no
runtime nested resize;
no PAM/
seat/logind/VT/physical input; no physical GPU/DRM/KMS/scanout; no model/LLM
inference or provider integration; no Propose/proposal-engine or general
Propose/Validate/Apply config transaction framework (only the P1 closed
six-operation local control protocol and its eight closed shared-vocabulary actions
(seven reversible + close irreversible)
slice are implemented); the differential compatibility court is a foundation
(comparator/fixtures + semantic/behavioral classification manifest
`compat-requirements/3` + one guest-real reference observation) and its
fail-closed release gate is currently **FAIL** (53 required_for_gate rows:
13 MATCH, 40 failed, behavioral 0/9 proven; 0 unclassified); the pinned
Omarchy audit is source inspection of a sparse fixture, not live shell
functionality (D143/D144 add bounded live unmodified-shell courts recorded in
Part A, not full shell); behavioral court contracts are OPEN (9/9) and presence of
protocols/object graphs is not behavioral compatibility; the manifest is a
provisional taxonomy/minima tied to the pinned target profile and must evolve
with live shell/client evidence, and harness/gate self-tests are fixture
contracts only (not Hyprland/Omarchy evidence); no claim of inventing compositor crash recovery
(Arcan 2017 prior art); no automotive/safety-critical certification.**
Drop-in compatibility is a target until achieved.

**D192 working-day court status update:** bounded scripted working-day court
`./lab/run working-day-court` (`tests/working_day_court.rs`,
`working-day-court-1798566851`/`-1798566874`) exercises real foot 1.29.0,
GTK3 3.24.52, Qt6 6.12.1, DE/FR keymaps, agent text input, two real terminals
for WM/resize/focus/special-workspace D190 dim/qconsole, worker SIGKILL
recovery, lock input isolation, the unmodified pinned Quickshell 0.3.2 shell
with `pikes-compat-hypr`/`pikes-compat-lua` (baseline, workspace/special
`activespecial` events, `SUPER+SPACE` menu geometry, stock clipboard history),
`hyprctl` closed read queries and real Lua reload. Artifact totals: 26
scenarios = **18 PASS / 3 SKIP / 5 BLOCKED / 0 FAIL**, all PASS lines labeled
`claim=pikes_only` software-headless 320x240 slice evidence. SKIP: file
manager, live theme apply, physical GPU/DRM/seat/login. BLOCKED: browser
workflow (Chromium/Chrome absent, no browser layer build authorized),
notifications/portal (no D-Bus/portal services), screenshot/capture tools
(grim/slurp/omasnap/hyprpicker absent), idle inhibitors/logind, and
`differential_vs_hyprland` (no live pinned Hyprland reference; only the
closed compat subset is exercised; no parity claim). A genuine renderer bug
was fixed (full-output damage when max layer `dim` changes; regression
`tests/renderer_dim_recompose.rs`). This does **not** promote any gate above:
drop-in compatibility and all listed open gates remain OPEN/NOT MET. Lab
memory ceiling is the maintainer-required `16g` (`memory.max=17179869184`).
See `docs/decisions.md` D192, `docs/evidence.md` D192 and `docs/contracts.md`
§93.

**D194 pinned window-script status update:** the closed external Hyprland IPC
adapter now resolves omitted `window` to the snapshot focused window, parses
checked signed integer fields, accepts `hl.dsp.window.fullscreen_state({
internal = 0, client = 0|1|2[, window] })` and legacy `fullscreenstate 0
0|1|2`, and accepts focused-target bounded relative
`hl.dsp.window.resize({ x, y, relative = true[, window] })`; authority commands
`omarchy-set-fullscreen` and `omarchy-resize-window` share the existing
`SetFullscreenMode`/D185 split-ratio reducer and reject no-WM, locked, invalid
id/mode/delta, unknown and non-focused resize without mutation. Real pinned
`omarchy-hyprland-focus-app`, `omarchy-hyprland-window-tile`,
`omarchy-hyprland-window-tiled-fullscreen-toggle` and the
`omarchy-hyprland-window-width` geometry path execute end-to-end through the
private `hyprctl` shim (`working-day-court-1798570375`/`-1798570394`, **20 PASS / 3 SKIP / 6 BLOCKED /
0 FAIL across 29 scenarios**, all PASS lines `claim=pikes_only`; fullscreen
geometry `0,0,320x240` survives worker SIGKILL, maximized
`10,36,300x194`, resize restores width `141`). Notification effects are
explicitly BLOCKED (no user D-Bus/notify-send; `window_width_notification`),
and legacy `resizeactive`/unquoted multiword dispatch remain rejected. Default
tests `test-1798570531` 629/0/50; `budget-1798570616` PASS (authority
43,848/44,200; adapter 5,733/5,750; deployment 55,992/56,300; Hyprland
stripped 539,856/550,000 B with documented revision); `footprint-1798570631`
`budget_verdict=yes`. This does not promote any gate above; drop-in
compatibility remains OPEN/NOT MET. See `docs/decisions.md` D194,
`docs/evidence.md` D194 and `docs/contracts.md` §95.

**D195 closed universal-paste status update:** `hyprctl dispatch
'o.universal_paste'` now routes through the installed Lua callback alias
without arbitrary names. The shim interns only the pinned
`o.universal_paste` function as closed `symbol universal_paste <id>`;
private adapter protocol v4 (`hello 4`, v3 rejected) translates it to closed
alias `<prefix>-u` and staged `action universal_paste <alias>` with optional
`action=0|1` ack, and `AliasBook`/authority swap only on matching success,
retain last-known-good on rejected installs, clear on accepted no-symbol
install/disconnect/replacement and report `adapter_action_installed=0|1`.
Authority `omarchy-adapter-action universal_paste` requires WM/unlocked/
installed/connected and queues through the existing bounded alias dispatch.
Real unmodified pinned `bin/omarchy-clipboard-paste-text --universal` now
delivers exact GTK3 (`script-gtk-text`), foot (`script-foot-text`) and direct
real Hyprland IPC (`dispatch o.universal_paste` -> `ipc-foot-text`) bytes,
refuses while locked with no callback/queued dispatch/app change/lock-key
leak, and preserves the action/connection across presentation-worker
SIGKILL (`working-day-court-1798571887`/`-1798571907`, **21 PASS / 3 SKIP /
6 BLOCKED / 0 FAIL across 30 scenarios**, `universal_paste_script` PASS,
`key_state_ops=6`). Default `test-1798571930` 633/0/50;
`budget-1798571535` PASS (authority 43,951/44,200; adapter Rust 5,834/5,950
with documented measured revision 5,750 -> 5,950; Lua shim 1,144/1,160;
deployment 56,196/56,300) and `footprint-1798571811` `budget_verdict=yes`.
Plain/`--shift-insert` paths still require absent `wtype` (BLOCKED/SKIP);
no arbitrary symbol/action, clipboard image/sweep/persist, `jis.lua`/IME,
diagnose schema change (`field_count=76`) or differential Hyprland/physical
claim. This does not promote any gate above. See `docs/decisions.md` D195,
`docs/evidence.md` D195 and `docs/contracts.md` §96.

**D196 authority window-tags and bounded pre-map placement policy status
update:** the pinned Omarchy window-rule surface is now authority-owned for
the highest-breadth closed property slice: the external Lua shim emits only a
closed 16-field rule record (match keys `class/title/initial_title/tag`;
properties `+/-tag`, `float`, `center`, literal `size`/`move`, `fullscreen`,
`maximize`, `border_size=0..20`, `no_initial_focus`, `tile=true`), counts every
unsupported property/match by closed reason (base pinned 74 rule records; 51
unsupported counted), and evaluates ordered rules with the existing bounded
`rule_match.rs` matcher. The authority stages at most 4 bounded pre-map
`PendingMap`s (200 ms deadline, coalescing) only when WM is unlocked and adapter
rules are active, validates token/generation/unlocked/connected state, applies
authority-owned tags, explicit floating geometry (clamped/centered), per-window
border override and initial fullscreen/maximized mode atomically, and falls
back deterministically to default tiled/focused on no adapter/rules/malformed/
stale/timeout/disconnect/reload/full/queue-full/client-cancel/lock without
blocking input/lock/presentation. `omarchy-state` adds optional `window_tags`
(4-field `window_meta` unchanged); adapter state uses authority tags; Hyprland
clients/activewindow JSON emits truthful `tags` with `pinned:false`. Real
pinned-config + real GTK3/foot proof in `working-day-court` scenario
`window_rule_policy` PASS (`working-day-court-1798573302`/`-1798573711`, **22
PASS / 4 SKIP / 6 BLOCKED / 0 FAIL across 32 scenarios**, `rules=81`,
`rule_unsupported total=56`): GTK float+center+size `200x120`+border0 ->
`60,60,200x120`, foot move+size `20,30,180x100`, tile `12,12,296x216`,
fullscreen `0,0,320x240`, maximize `10,10,300x220`, exact configures/tags/
pixels, worker-SIGKILL preservation, honest `window_rule_unsupported` SKIP
line. Default `test-1798573611` 639/0/50; `lua-adapter-court-1798573481` PASS
(`adapter_rules=74`, 213/67/95/51 skipped 39); `usability-court-1798573598`/
`-1798573701`, `omarchy-court-1798573494` 9/0, `lock-court-1798573583` 4/0,
`wm-court-1798573587` 2/0, `capture-court-1798573596` 1/0;
`budget-1798573445` PASS (authority 44,817/45,700; adapter Rust 6,430/6,560;
Lua shim 1,237/1,270; deployment 57,658/58,900; stripped authority
4,328,560/4,420,000 B; Lua adapter unstripped 3,347,664/3,420,000 B) and
`footprint-1798573479` `budget_verdict=yes`. Explicitly deferred/SKIP:
monitor-relative expressions, pin/idle_inhibit/no_screen_share/no_focus/
opacity/rounding/no_shadow/no_anim/keep_aspect_ratio, xwayland/content/float/
fullscreen/pin match keys, dynamic workspace modes, `get_windows({tag})`,
plugin/titlebar fields, distinct initial-title tracking; no diagnose schema
change (`field_count=76`). This does not promote any gate above; drop-in
compatibility remains OPEN/NOT MET. See `docs/decisions.md` D196,
`docs/evidence.md` D196 and `docs/contracts.md` §97.

**D197 stock minimize-to-dock and dock restore status update:** the observed
pinned `omarchy-hyprland-window-minimize` and `omarchy-dock` restore path now
runs end-to-end through the closed adapter/authority surface. `window.tag`
(`+/-name` required, bounded D196 tag charset/length, optional focused
snapshot window) maps to authority `omarchy-tag-window` with bounded
`WmCommand::TagWindow` idempotent add/remove and explicit overflow error;
existing explicit-address `window.move` to `special:minimized` with
`follow=false` is reused; `hyprctl eval` accepts only the exact normalized
pinned focus-without-warp template and translates it to the existing closed
`hl.dsp.focus({ workspace = "N" })` (no Lua evaluation/pointer warp; all
other eval rejected with bounded errors); newly occupied named special
workspaces emit `createworkspacev2` before move events. Real pinned-script
proof in `working-day-court` scenario `minimize_dock_restore` PASS
(`working-day-court-1798575045`/`-1798575219`, **23 PASS / 5 SKIP / 6
BLOCKED / 0 FAIL across 34 scenarios**): tags/workspace hidden/restored
geometry `12,38,296x190` and pixels, eval focus return, worker-SIGKILL
preservation, multi-window exact restore, workspace-2 old-tag replacement,
lock/malformed bounded refusal; external `dock_glass_sync` explicitly SKIP
(background=none fixture). Default `test-1798575248` 643/0/50; courts
`lua-adapter-court-1798575068`, `usability-court-1798574981`/
`-1798574997`, `omarchy-court-1798575076` 9/0, `lock-court-1798575167` 4/0,
`wm-court-1798575172` 2/0, `capture-court-1798575175` 1/0;
`budget-1798575297` PASS (authority 44,914/45,700 SLOC; adapter Rust
6,508/6,560; Lua shim 1,237/1,270; deployment 57,834/58,900; Hyprland
adapter unstripped 2,087,720/2,130,000 B, stripped 550,248/562,000 B;
deployment stripped 5,698,520/5,820,000 B; documented measured revisions) and
`footprint-1798575358` `budget_verdict=yes`, all oom_kill=0. Explicit
non-claims: general eval/Lua/expressions, pointer warp, external dock
glass/restart, shell-config refresh side effect, window-pop/transparency/
group/titlebar, monitor-relative rules, diagnose schema change
(`field_count=76`), differential/physical/full certification. This does not
promote any gate above; drop-in compatibility remains OPEN/NOT MET. See
`docs/decisions.md` D197, `docs/evidence.md` D197 and `docs/contracts.md`
§98.

**D198 bounded stock window grouping status update:** pinned
`default/hypr/bindings/tiling.lua:88-106` group binds now install as native
records (`group_toggle/next/prev/move_out`, `group_active:1..8`,
`move_into_group:<direction>`) and the pure authority WM implements bounded
ordered per-workspace groups (8 groups/8 members, tiled-only) with one tile
cell per group and only the active member shown/configured/focused; inactive
members retain metadata and are hidden from compose/layout/input; toggle/
map-join/cycle/active/move-in/out/collapse/float/workspace/special/recovery/
lock invariants are covered by pure tests, real SHM configured-binding tests
(exact solid pixels/focus/recovery/lock) and real foot + real pinned adapter
scenarios in `usability-court-1798576301`/`-1798576682` and
`working-day-court-1798576313`/`-1798576691` (**24 PASS / 6 SKIP / 6 BLOCKED
/ 0 FAIL across 36**; geometry `12,12,296x216` grouped vs
`12+141,167+141` split, background-gap pixel and typed PTY active-member
oracles, worker SIGKILL, explicit `window_grouping_visual` SKIP). Pinned
install at D198 was **230 records = 84 native + 95 aliases + 51 globals, 22
skipped** (`callback_expression:8,dispatch:3,focus_monitor:2,
keys_unsupported:8,window_resize:1`). **D227 current truth is 232 records =
86 native + 95 aliases + 51 globals, 20 skipped** (`callback_expression:8,
dispatch:2,focus_monitor:2,keys_unsupported:8`) with interactive floating
mouse drag/resize and tiled bounded refusal (`docs/decisions.md` D227,
`docs/contracts.md` §123). `lua-adapter-court-1798576860` PASS, `omarchy-court-
1798576969` 9/0, `lock-court-1798577062` 4/0, `wm-court-1798577063` 2/0,
`capture-court-1798577064` 1/0, `test-1798576715` 647/0/50,
`budget-1798576775` PASS (authority 45,296/45,700; adapter Rust 6,536/6,560;
Lua shim 1,269/1,270; deployment 58,244/58,900; all binary ceilings
unchanged) and `footprint-1798576786` `budget_verdict=yes`, all oom_kill=0.
Explicit non-claims: group visual titlebar/groupbar/animations/plugins,
runtime `hyprctl`/Lua group dispatch, drag/mouse group visuals, multi-
monitor/workspace-mode grouping, diagnose schema change (`field_count=76`),
differential/physical/full certification. This does not promote any gate
above; drop-in compatibility remains OPEN/NOT MET. See
`docs/decisions.md` D198, `docs/evidence.md` D198 and `docs/contracts.md`
§99.

**D199 bounded stock pop-out window workflow status update:** pinned
`bin/omarchy-hyprland-window-pop` now runs end-to-end through the private
`hyprctl` shim and closed adapter/authority surface: bounded floating-only
pin state (visible on every workspace above regular layers, undimmed over
special overlays, preserved across worker SIGKILL/lock), checked/clamped
absolute floating resize/move, usable-area center, floating `alter_zorder
top|bottom` and truthful `window_pin`/Hypr JSON `pinned`; closed
`hl.dsp.window.pin`/absolute resize/move/center/alter_zorder forms and
bounded non-JSON `hyprctl --batch` dispatch (<=32 chunks, one `ok`/bounded
error line per command). Real pinned-script proof in `working-day-court`
scenario `window_pop` (`working-day-court-1798577966`/`-1798578295`, **25
PASS / 7 SKIP / 6 BLOCKED / 0 FAIL across 38**): batch `6/6 ok`, default
clamped/centered `2,28,316x210`, explicit `42,62,196x116`, pin/tag/floating/
JSON truth, pinned visibility/pixels on workspace 2, worker-SIGKILL
frame/state preservation, exact unpin restore, lock refusal and bounded
malformed batch with honest `window_pop_legacy_fallback` SKIP. `test-
1798578080` 651/0/50; `usability-court-1798578172`/`-1798578182` PASS;
`lua-adapter-court-1798578193` PASS; `omarchy-court-1798578199` 9/0;
`lock-court-1798578292` 4/0; `wm-court-1798578294` 2/0;
`capture-court-1798578295` 1/0; `budget-1798578355` PASS (authority
45,668/46,600; adapter Rust 6,732/6,870; Lua shim 1,269/1,270; deployment
58,812/60,000; Hyprland adapter 2,126,000/2,170,000 B unstripped and
557,952/570,000 B stripped; documented measured revisions) and
`footprint-1798578353` `budget_verdict=yes`, all oom_kill=0. Explicit
non-claims: stock legacy fallback dispatch forms, rule `pin = true`
effects, visual decoration/animations, pointer drag/resize, multi-monitor
pinned coordinates, arbitrary eval/dispatch, diagnose schema change
(`field_count=76`), differential/physical/full certification. This does not
promote any gate above; drop-in compatibility remains OPEN/NOT MET. See
`docs/decisions.md` D199, `docs/evidence.md` D199 and `docs/contracts.md`
§100.

**D200 persistent Lua event/query/dispatch status update:** the external real
Lua adapter now executes pinned allowlisted `hl.on` callbacks for
`window.open/destroy/move_to_workspace/update_rules/active/fullscreen`,
`workspace.special_active/created` and `config.reloaded` (pinned
`unique_events=8 registrations=12`, `deferred=11` monitor/layer/startup
registrations counted with reasons), serves bounded live queries
`get_active_window`/`get_window`/`get_windows({tag|class|title})`/
`get_workspace`/`get_workspace_windows`/`get_workspaces`/
`get_active_workspace`/`get_active_monitor`/`get_monitors`/`get_monitor`
(truthful empty/nil under lock/no-WM/absence; single `HEADLESS-1`), and
accepts closed callback dispatch `send_key_state`/`focus`/`window.tag/
center/move/resize/float/fullscreen` mapped to existing closed authority ctl
commands with bounded lock/no-WM/unknown-window refusal. Events come from a
shared bounded `omarchy-state` diff driven by the D208 generation-stamped
`omarchy-watch` long-poll feed only while callbacks are registered (no watch
without callbacks), with ordered bounded queues, lock suppression, reload swap/
old-callback cancellation + `config.reloaded`, and worker-SIGKILL baseline/
state preservation; errors are pcall-redacted. Runtime `hl.config`,
`hl.exec_cmd`, `hl.workspace_rule` and `hl.animation` are explicitly ignored/
counted. Real proof: `lua-adapter-court-1798579868` PASS 2/2 and
`working-day-court-1798579825`/`-1798580033` **26 PASS / 8 SKIP / 6 BLOCKED /
0 FAIL across 40** (`lua_event_callbacks` PASS on real GTK3/Qt6/foot exact
geometry/pixels/tags, reload cancel, worker kill; `workspace_modes_callbacks`
SKIP); `test-1798579976` 657/0/51; `usability-court-1798579814`/
`-1798580056` PASS; `omarchy-court-1798579879` 9/0;
`lock-court-1798579968` 4/0; `wm-court-1798579971` 2/0;
`capture-court-1798579974` 1/0; `budget-1798580079` PASS (adapter Rust
7,747/7,920; Lua shim 1,768/1,810; deployment 59,827/61,100; Lua adapter
4,365,272/4,460,000 B unstripped and 925,488/1,048,576 B stripped;
Hyprland adapter 2,128,440/2,170,000 B and 557,600/570,000 B; documented
measured revisions) and `footprint-1798580099` `budget_verdict=yes`, all
oom_kill=0. Explicit non-claims: monitor/layer/startup/multi-output events,
workspace-mode callbacks needing runtime `workspace_rule`, runtime config/
`exec_cmd`/animation effects, arbitrary Lua/commands/eval in authority,
diagnose schema change (`field_count=76`), differential/physical/full
certification. This does not promote any gate above; drop-in compatibility
remains OPEN/NOT MET. See `docs/decisions.md` D200, `docs/evidence.md` D200
and `docs/contracts.md` §101.

**D201 per-window opacity rules and stock transparency toggle status
update:** the closed rule allowlist now supports exact `opacity` forms
(`0.985 0.96`, `1 1`, `0.75 0.75`, `1.0 override 1.0 override`; malformed
counted unsupported) with `override` precedence; pinned base config is 74
rules with `rule_unsupported=47` (opacity supported; no opacity reason) and
loading pinned `window-opaque.lua` gives 75 rules/47 unsupported. The
authority owns per-window active/inactive opacity in thousandths, an
independent `opaque` override forcing effective 1000/1000 while preserving
rule values, and bounded post-map tag re-evaluation (max 4 pending,
token/generation/unlocked/window validation, preserves tag order/dynamic
tags, recomputes rule tags/opacity, rejects overflow, no feedback loop).
Active/inactive follows D188 ordinary focus truth (lock/control-lock
inactive, post-unlock preview); IPC v9, software/GL/worker composition and
damage recompose preserve opacity (XRGB dim+opacity, border, premultiplied
ARGB, opaque occlusion only at 1000) and survive worker SIGKILL; lock hides
ordinary windows regardless of opacity, refuses mutation and restores exact
pre-lock opacity/frame. Closed adapter surfaces add address-only
`getprop opacity|opacity_inactive` with exact `1`/`0`/trimmed-decimal
formatting and `hl.dsp.window.set_prop({prop="opaque", value="true|false|
toggle"})`/`omarchy-set-window-opaque`, plus `window_opacity` state and
`window.update_rules` events. Real pinned
`bin/omarchy-hyprland-window-transparency-toggle` proof in
`working-day-court-1798582997`/`-1798583024` (`window_transparency_toggle`
PASS; **27 PASS / 10 SKIP / 6 BLOCKED / 0 FAIL across 43**): getprop
0.985/0.96 -> 1/1 -> 0.985/0.96, active 985/inactive 960/opaque-source
exact pixels, real GTK tag re-eval, window-opaque rule undimmed, pinned
inactive/special-dim/group/pin interactions, worker SIGKILL, exact
lock/unlock frames and locked script/dispatch refusal.
`compat_lua_adapter` real-SHM active/inactive/tag-eval/opaque/recovery/
lock test, `hypr_ipc_adapter` getprop/set_prop real-shim test,
`omarchy_commands` bounded control tests; `test-1798582877` 665/0/51;
`lua-adapter-court-1798582580` PASS; `usability-court-1798582592`/
`-1798582602` PASS; `omarchy-court-1798582614` 9/0;
`lock-court-1798582711` 4/0; `wm-court-1798582714` 2/0;
`capture-court-1798583187` 1/0; `budget-1798582927` PASS (authority
46,129/47,050; adapter Rust 8,181/8,350; Lua shim 1,797/1,835; deployment
60,775/62,000; documented measured revisions) and `footprint-1798582963`
`budget_verdict=yes`, all oom_kill=0. Explicit non-claims: window/layer
blur, backdrop-filter and frosted-glass/`window-glassy.lua` effects are not
rendered (`window_blur`/`window_glassy_toggle` SKIP); monitor-relative/pin/
idle/rounding/titlebar rules remain unsupported/counted; arbitrary
Lua/commands/eval in authority, diagnose schema change (`field_count=76`)
and differential/physical/full certification remain unverified. This does
not promote any gate above; drop-in compatibility remains OPEN/NOT MET. See
`docs/decisions.md` D201, `docs/evidence.md` D201 and `docs/contracts.md`
§102.

**D203 bounded reload/configerrors status update:** pinned
`bin/omarchy-restart-hyprctl:20-28,45` (`hyprctl "${instance[@]}" reload`)
and its shell bar/dock `sync_glass` startup callers
(`bin/omarchy-bar:286-299`, `bin/omarchy-dock:131-148,164,171`,
`Bar.qml:857-867`, `Dock.qml:32,404`), plus pinned agent expectations for
plain `hyprctl reload` then `hyprctl configerrors`, now have a closed
bounded surface through the external Hyprland adapter/`hyprctl` shim
without new crate/daemon/protocol version or diagnose schema change
(`field_count=76`). The authority owns a single-flight asynchronous reload
transaction (4000 ms deadline, 5000 ms ctl waiter, locked reject preserving
lock isolation, connected+installed adapter requirement, worker-recovery/
disconnect/replacement cancellation, bounded stale/malformed outcome
rejection); the external real-Lua adapter runs the existing bounded
candidate prepare/validate/atomic-install path on closed `reload <token>`
and replies exactly one `reload_ok <token>` or `reload_error <token>
<closed reason>`, updating generation/counts, cancelling old timers/
callbacks, firing `config.reloaded` once on acceptance and keeping
last-known-good runtime/bindings on any rejection/timeout/malformed/hostile
config. Plain `configerrors` is truthful/bounded (clean empty exit 0 or one
`config error: <code>` line, no `-j`, no config contents/secrets);
`--instance` mismatch/malformed/extra fails closed. Real evidence:
`lua-adapter-court-1798585357` PASS 3/0 (real Lua 5.5.1 + real pinned
config + real private-PATH shim + real foot rule/tag/input, malformed
`lua_error`, hostile `lua_timeout` with 2 ms authority input, timer/callback
cancellation, worker SIGKILL preservation, locked reject/isolation,
post-unlock reload); `working-day-court-1798585952`/`-1798585991` PASS
**28 PASS / 12 SKIP / 6 BLOCKED / 0 FAIL across 46** (`hyprctl_reload`
PASS, valid/malformed/restore, `configerrors` clean/`lua_error`,
`--instance 0`/match/wrong bounded reject, startup pinned reloads;
`reload_guard_script_side_effects` honest SKIP; `typing_setup.py`
blocked/not run); `omarchy-court-1798586019` 9/0;
`test-1798586121` 669/0/52; `budget-1798586206` PASS and
`footprint-1798586242` `budget_verdict=yes` (authority 46,480/47,050;
adapter Rust 8,710/8,890 after measured revision; deployment 61,655/62,000;
Lua adapter 4,515,168/4,610,000 B unstripped after measured revision), all
`oom_kill=0`. Explicit non-claims: no `hyprctl eval`/`keyword`/arbitrary
Lua or commands in authority; reload-guard eval side effects and Python
typing helper not run; no physical GPU/DRM/seat/login, multi-instance/
multi-output or differential/full certification. This does not promote any
gate above; drop-in compatibility remains OPEN/NOT MET. See
`docs/decisions.md` D203, `docs/evidence.md` D203 and `docs/contracts.md`
§104.

### D205 compatibility follow-up — truthful external hyprctl state

Review found the external `hyprctl` shim/adapter reported unverified or
stale values: `monitors -j` omitted lock state and lock-sensitive reads could
answer from the cached poll snapshot; `clients`/`activewindow` hardcoded
`pid:0`; `getoption`/`devices` returned fixed zero/US constants; fullscreen
flattened maximized (1) into 0/2. D205 adds additive bounded `omarchy-state`
fields (live `lock_phase`, effective WM config, keymap layout/variant,
accept-time `SO_PEERCRED` connection pids as `layer_pid`/`window_pid`, exact
`window_meta` fullscreen 0/1/2), live per-request `monitors` lock fields
(`locked`/`lockPhase`; bounded `err monitors unavailable` when authority is
unreachable), live `getoption`/`devices` from authority (effective
`general:gaps_out` int+css, layout, installed-keymap layout/variant,
truthful booleans/rounding; unknown option/layout/variant refused), verified
`pid` in `clients`/`activewindow`/`layers` (real GTK3/Qt6/foot/Quickshell
pids; mock/unverifiable honest 0), installed-keymap `devices` labels with
honest empty for unknown keymaps, and exact `fullscreen`/`fullscreenClient`
0=None/1=Maximized/2=Fullscreen. Real shell Style batch refresh now reflects
authority gaps (pinned config `gaps_out=10` -> panel 399 px/x=-79; default 0
-> 394/-74). Validation inside the 16 GiB lab (`doctor-1798591200` PASS,
all `oom_kill=0`): `usability-court-1798591244`/`-1798591262`/`-1798591271`
PASS, `working-day-court-1798591712`/`-1798592325` PASS 28/12/6/0 across 46,
`lua-adapter-court-1798592196` 3/0, `omarchy-court-1798592113` 9/0,
`lock-court-1798592213` 4/0, `wm-court-1798592217` 2/0,
`capture-court-1798592221` 1/0, `test-1798592628` 672/0/52,
`budget-1798592486` PASS and `footprint-1798592522` `budget_verdict=yes`
with documented deliberate measured ~2% ceiling revisions (adapter Rust
9,003/9,190; deployment 62,150/63,400 SLOC; adapter/Hyprland/deployment
bytes); diagnose schema stays `field_count=76`. Non-claims: no physical
device enumeration/layout switching (`pikesSynthetic:true` stub markers
remain), keymap recognition limited to compiled `pc_<layout>(<variant>)_inet`
markers and default Pikes keymap (custom keymaps honest unknown), cached
`clients`/`layers`/`workspaces` are not lock evidence, no full shell or
drop-in certification; gates remain OPEN/NOT MET. See `docs/decisions.md`
D205, `docs/evidence.md` D205 and `docs/contracts.md` §106.

### D206 reload boundary profile update

Private adapter protocol v5 (`hello 5`; v4/v3 rejected) makes reload boundaries
explicit: authority stages/validates the candidate without active mutation,
commits atomically only on adapter `activate`, and distinguishes adapter
runtime activation (`active I R`) from authority commit. Pre-commit failures
(malformed/hostile candidate, lock, worker recovery, staged disconnect or
deadline, adapter error) retain last-known-good bindings/config/runtime and
never fire `config.reloaded`; post-commit activation acknowledgement loss is
explicit `committed_activation_failed` in ctl result, status
(`adapter_reload_phase`, `adapter_reload_partial`, bounded cause/counters) and
`configerrors`, never a plain rejection. Fresh 16 GiB lab:
`lua-adapter-court-1798594033` 4/0, `usability-court` ×2,
`working-day-court-1798594123`/`-1798594358` 28/12/6/0,
`omarchy-court-1798594242` 9/0, `lock-court` 4/0, `wm-court` 2/0,
`capture-court` 1/0, full `test-1798593965` 673/0/53,
`budget-1798594389` PASS, `footprint-1798594457` `budget_verdict=yes`,
all oom_kill=0, `memory.max=17179869184`, diagnose schema unchanged
(`field_count=76`). Deliberate measured SLOC revisions: authority
47,164/47,600 and adapter Rust 9,206/9,300; all binary/deployment ceilings
unchanged. See `docs/contracts.md` §107 and `docs/decisions.md` D206.

**D208 watch feed transport update:** the authority now exposes a bounded
generation-stamped `omarchy-watch <known_generation> <timeout_ms>` long-poll
(50..=2000 ms, one pending watch per connection, 8-connection cap, immediate
generation wake, full-close cancel, unchanged 32 KiB cap; `omarchy-state`
remains byte-compatible, watch responses add `state_generation=N`), with
title/app_id/pointer-coordinate generation coverage added to existing state
transitions. Both external adapters consume it instead of 100 ms polling:
the Hyprland IPC adapter is event-driven `poll(2)` with pending watch/reload
and bounded backoff, and the Lua adapter watches only while callbacks are
registered. Same-test pre/post at D207 HEAD: Hyprland open/title latency
95/101 ms → 2/5 ms, idle adapter CPU/context switches 1,570,773 ns / 348 →
0 / 0 per 1000 ms (authority 1,238,768 ns / 10 → 0 / 0); Lua adapter+child
callback 101 ms → 2 ms, idle CPU 1,897,977 ns → 149,582 ns and switches
47 → 20 per 1000 ms; no-callback control `control_accepted_delta=1` over
2300 ms. Fresh 16 GiB lab: `test-1798598032` 679/0/55,
`lua-adapter-court-1798597598` 6/0, usability ×2, working-day ×2 28/12/6/0,
omarchy 9/0, lock 4/0, wm 2/0, capture 1/0, `budget-1798598129` PASS,
`footprint-1798598196` `budget_verdict=yes`, all oom_kill=0, deliberately
measured ~2% ceiling revisions (adapter Rust 9,721/9,900, deployment
63,478/64,700, Lua unstripped 5,686,584/5,800,000 B, Hyprland
2,598,208/2,650,000 B and 645,336/660,000 B, deployment stripped
6,085,792/6,210,000 B), `field_count=76`. This does not promote any gate;
drop-in compatibility remains OPEN/NOT MET. See `docs/contracts.md` §109,
`docs/decisions.md` D208 and `docs/evidence.md` D208.

**D209 rule expression and pin update:** the external Lua adapter now emits
20-field rule records (legacy 6/16/17/19 accepted) with escaped `size_expr`/
`move_expr`/`pin`, evaluates bounded monitor/window-relative size/move
expressions with deterministic round-half-away-from-zero (size before move;
`window_w/h` from resolved size, 0/0 absent), sends/accepts explicit monitor
dimensions on 8/9-field policy requests (legacy 6/7 fail closed with bounded
`missing_monitor` rejection), and carries `pinned` in 15-field policy results
(legacy 12/14 default false); authority applies rule pin only to floating
windows. Real unmodified pinned config base is **74 rules/36 unsupported**
(was 47); webcam-overlay/pip expressions and pin are supported, remaining
idle/no_*/rounding/workspace/xwayland/content/titlebar fields stay counted
and the honest `window_rule_unsupported` SKIP lists them. Fresh bounded lab:
`test-1798600265` 684/0/55, `lua-adapter-court-1798600022` 6/0,
`omarchy-court-1798600043` 9/0, `working-day-court-1798600137`/
`-1798600167` 29/12/6/0 across 47 (`window_rule_expressions` real pinned
`WebcamOverlay-small` outer `242,157,38x43`/inner `244,159,34x39` border 2,
`pinned:true`, `no_initial_focus`, workspace-2 pixels, worker SIGKILL,
`rule_unsupported=36`), `budget-1798599934` PASS,
`footprint-1798600197` `budget_verdict=yes`, all oom_kill=0,
`field_count=76`; deliberate measured adapter Rust ceiling 9,900 -> 10,400
(10,206 measured) after consolidation. No live differential reference for
rounding/window-size semantics, multi-output/scaling, workspace modes or
physical/GPU/drop-in claim. See `docs/contracts.md` §110,
`docs/decisions.md` D209 and `docs/evidence.md` D209.

**D210 workspace-mode and eval-socket update:** the persistent external Lua
runtime now executes the unmodified pinned `o.workspace_mode` through a
validated private `lua-eval.sock` (strict `workspace_mode <1..10>
<dwindle|floating|scrolling>`, same-uid peer, one bounded connection, 1000 ms
pending invoke, `err locked`/`err unsupported_layout`/`err busy`/`err timeout`/
`err runtime_ended`/`err reload`), while the `hyprctl` shim accepts only the
exact pinned saved-layout template (focus template unchanged) and runtime
shim primitives add allowlisted `hl.on` registration (starting the watch
feed), the closed pinned dwindle `hl.workspace_rule` no-op, relative window
moves and `relative=false` absolute resize/move. New closed authority
`omarchy-float-move-rel` uses the bordered outer floating rect and existing
clamping. Real unmodified pinned proof in
`working-day-court-1798602249`/`-1798602725` **30/12/6/0 across 48**
(`workspace_modes_runtime`: toggle floating saves exact `1.lua`, reload gen
6->7, existing foot outer `58,38,204x163`/inner `60,40,200x159` with mode
tags, second foot arranged by runtime `window.open`, lock/scrolling/malformed
refusals, worker-SIGKILL preservation, dwindle split `12,12,141x216` +
`167,12,141x216`; honest `workspace_modes_scrolling` SKIP). Fresh bounded
lab: `test-1798602798` 690/0/55, `lua-adapter-court-1798602859` 6/0,
`omarchy-court-1798602878` 9/0, `budget-1798602668` PASS,
`footprint-1798602720` `budget_verdict=yes`, all oom_kill=0,
`field_count=76`; deliberate measured adapter Rust 10,400 -> 11,050
(10,837), Lua shim 1,835 -> 1,935 (1,896), deployment 64,700 -> 66,000
(64,708), Lua adapter binaries 5,800,000/1,048,576 -> 6,080,000/1,100,000 B.
Scrolling/other non-dwindle layouts, dynamic runtime window rules,
first-frame open rules/cascade, runtime `hl.config`/shadow/opacity/titlebars,
default-setter side effects and multi-output remain OPEN/not claimed. See
`docs/contracts.md` §111, `docs/decisions.md` D210 and `docs/evidence.md`
D210.

**D213 truthful Lua acknowledgements, eval deadline and rule dimension
update:** the external Lua adapter now keeps closed per-invocation
`ActionCounts` (`accepted`/`rejected`/`uncertain`) on the single pending call
and returns only a closed truthful eval token: `ok`, `err rejected`,
`err partial`, `err lua_error`, `err uncertain`, `err partial_uncertain`,
`err timeout_uncertain`, `err cancelled`, plus existing `err busy`,
`err locked`, `err unsupported_layout`, `err runtime_unavailable`,
`err runtime_ended`, `err unavailable`, `err malformed`, `err timeout`. A
successful `pcall` no longer implies success; the `hyprctl` eval shim succeeds
only on exact `ok`, so the unmodified pinned workspace layout toggle writes no
mode file on rejected/partial/uncertain/timeout/cancelled eval. No atomic
rollback of already-applied operations or external Lua filesystem effects is
claimed. One eval client now carries a 300 ms accept-to-complete receive
deadline checked in the poll loop (`next_poll_timeout`), logging
`eval_request_rejected reason=receive_timeout`, best-effort `err timeout` and
clean close/clear (EOF/disconnect `reason=disconnect` clean; no idle wakeup).
`rule_expr::ExprVars` stores typed optional window dimensions and reading
`window_w`/`window_h` while unknown returns `WINDOW_SIZE_UNKNOWN` instead of
zero; policy results add an optional 16th `deferred` flag and requests accept
10/11-field strict window dimensions (`- -` unknown) with legacy encodings
accepted; authority post-map/tag/deferred eval carries real inner logical
dimensions from `Wm::rect_for` and one bounded deferred post-map apply via
`Wm::apply_window_rule_placement` gated on presence/unlocked/generation/
connection/workspace with explicit `adapter_policy_unsupported` otherwise.
Fresh bounded lab: `doctor-1798615394` PASS `memory.max=17179869184`;
`test-1798615918` 694/0/55; `working-day-court-1798615765`/`-1798615805`
**34/12/6/0 across 52** (`window_rule_deferred` final `67,10,213x160`,
`workspace_mode_ack_truthful` invalid action `err rejected` with no saved mode
file); `lua-adapter-court-1798615470` 6/0; `usability-court-1798615485` PASS;
`omarchy-court-1798615615` 9/0; `lock-court-1798615702` 4/0;
`budget-1798615837` PASS; `footprint-1798615906` `budget_verdict=yes`; all
`oom_kill=0`, `field_count=76`; deliberate measured authority 47,621/48,500 and
adapter Rust 11,154/11,400 SLOC revisions with no other ceiling change. No
atomic rollback, live differential Hyprland rounding reference, dynamic runtime
window rules/open rules, scrolling layouts, multi-output or physical/drop-in
claim. See `docs/contracts.md` §113, `docs/decisions.md` D213 and
`docs/evidence.md` D213.

**D212 interaction defaults update:** the external Hyprland adapter now
emits truthful `solitaryBlockedBy` in `j/monitors` (`["LOCK"]` for any
non-unlocked authoritative lock phase including `lost`, `[]` unlocked) from a
live per-request authority snapshot while keeping private `locked`/`lockPhase`;
the unmodified pinned `omarchy-hyprland-session-locked` exits 1 unlocked, 0
locked, 1 after unlock, 0 in lost-locker phase (real lock-client SIGKILL) and
0 after worker SIGKILL recovery. Pointer button presses on ordinary tiled/
floating windows and stock `follow_mouse=1` hover focus move authoritative WM
focus through the existing atomic `WmCommand::FocusWindow` transition, never
stealing focus from exclusive/on-demand layers, grabs, popups, drags or a
locked session, and preserving layer click-focus/restore and target-bound
agent input. Seat repeat uses stock `repeat_rate=40`/`repeat_delay=250` for
both `wl_keyboard.repeat_info` and the repeating-binding scheduler (app key
repeat stays client-owned; no duplicate events), and locked Num Lock defaults
on from the installed keymap's own Num_Lock modifier_map at startup, on keymap
sync and for new keyboards while explicit broker modifier updates can toggle
it off/on. Fresh bounded lab: `test-1798614358` 690/0/55,
`working-day-court-1798613780`/`-1798614019` **32/12/6/0 across 50**,
`usability-court-1798613767`, `layer-court-1798613812` 2/0,
`lock-court-1798613815` 4/0, `lua-adapter-court-1798613819` 6/0,
`omarchy-court-1798613839` 9/0, `budget-1798613928` PASS,
`footprint-1798614016` `budget_verdict=yes`, all oom_kill=0,
`field_count=76`, no ceiling revision. Non-stock `follow_mouse`/`mouse_refocus`
values, runtime `numlock_by_default` configuration, mouse drag/border, cursor
policy, layout metadata, scrolling layouts, multi-output and differential/
physical claims remain OPEN/not made. See `docs/contracts.md` §112,
`docs/decisions.md` D212 and `docs/evidence.md` D212.

**D214 runtime named window rules and stock open-rule update:** the external
Lua adapter rule engine now supports closed `workspace` match (`1..=10`
slots or `r<a-b>` with `1..=10` endpoints; special/large ranges rejected and
counted), `modal` boolean match (`false` matches ordinary toplevels, `true`
matches nothing), `negative:` class/title/initial_title patterns over the
existing bounded non-capturing matcher with a rule-specific 2,048-node
budget, named rule identity (`1..=64` safe token) with same-name replacement
and `enabled=false` disable/removal, a backward-compatible 26-field rule line
(legacy 6/16/17/19/20 accepted), and string `size`/`move` expression pairs
(<=128 total/<=64 each, strict two-expression parser, deterministic
round-half-away-from-zero). Runtime `hl.window_rule` during callback/loaded
accepts only named add/replace/`enabled=false` operations through the same
closed rule encoding and updates the adapter's in-memory ordered rule set
(replace/disable/missing/bounded 512, malformed/overflow logged/rejected);
anonymous runtime `o.window` calls remain counted/ignored and never add
rules, with no authority message or rollback claim. Real unmodified pinned
`workspace-modes.lua` proof in `working-day-court-1798632147` /
`-1798632175` **34/12/6/0 across 52** (`workspace_modes_runtime`: saved
`1.lua` load report 78 rules/38 unsupported, first newly opened foot
first-frame floating at outer `58,38,205x163`/inner+configured `60,40,201x159`
with tags `omarchy-mode-opened*`+`omarchy-mode-floated`+
`omarchy-floating-workspace`, cascade-1 rule outer `94,74,205x163`/inner
`96,76,201x159`, runtime rule replace/disable, reload cascade reset documented,
post-dwindle window tiles normally; D209/D213 scenarios retained). Fresh
bounded lab: `doctor-1798632063` PASS `memory.max=17179869184`;
`test-1798632073` 700/0/55; `lua-adapter-court-1798632129` 6/0;
`usability-court-1798632203` PASS; `omarchy-court-1798632215` 9/0;
`lock-court-1798632309` 4/0; `budget-1798632314` PASS;
`footprint-1798632322` `budget_verdict=yes`; all `oom_kill=0`;
`field_count=76`; deliberate measured adapter Rust 11,497/11,800 and Lua
shim 2,022/2,100 SLOC/line ceiling revisions with no other ceiling change.
Remaining window-rule gaps: other properties/match keys (workspace move
property, keep_aspect_ratio/no_dim/no_follow_mouse/stay_focused/
suppress_event/no_screen_share/idle_inhibit/decorate/no_blur/no_shadow/
no_anim/rounding/scroll_touchpad/focus_on_activate, content/xwayland/float/
fullscreen/pin match keys), special workspaces/large ranges, runtime
`hl.config`/shadow/opacity/titlebars, scrolling/non-dwindle layouts, live
differential Hyprland rounding reference, multi-output and physical/drop-in
claims remain OPEN/not made. See `docs/contracts.md` §114,
`docs/decisions.md` D214 and `docs/evidence.md` D214.

**D215 startup/event/env/exec update:** the external Lua adapter allowlist and
shim now cover `hyprland.start`, `layer.opened`/`layer.closed`,
`monitor.added`/`monitor.removed`/`monitor.layout_changed`/`monitor.focused`
and `workspace.move_to_monitor` with truthful bounded arguments (layer
namespace/key, live monitor object or removed name, empty startup/layout
arguments); the pure state diff emits bounded layer opened/closed and monitor
layout/output-change removed/added events; initial `monitor.added` is
enqueued before `hyprland.start` exactly once after the first successful
install and snapshot (reload only `config.reloaded`; reconnecting adapter is
fresh load); bounded `hl.env` entries are applied at load/runtime via
`Command::envs` to dispatch-alias and runtime `exec_cmd` children with atomic
reload swap/last-known-good retention and no value logging; and bounded
runtime `hl.exec_cmd`/`hl.dispatch(hl.dsp.exec_cmd(...))` commands spawn
through the session authority's `session-exec` path since D225 (correcting
this D215 adapter-owned statement) with lock refusal, bounded session
admission (128 live; no arbitrary 16 ceiling), process groups, null stdio,
applied session env, per-session startup dedup and clean authority-shutdown
cleanup; load-time `hl.exec_cmd` remains recorded-only and non-empty
placement options are rejected/counted.
Real pinned autostart is isolated in court fixtures by a private Omarchy
mirror with recording stubs for the pinned command names (stock files
untouched); pinned proof verifies 9 commands in order, 14 stub invocations,
19 applied envs, zero rejections, no reload replay and no duplicate shell in
working-day/omarchy/usability scenarios. Fresh bounded lab:
`doctor-1798633687`, `test-1798633697` 706/0/56,
`lua-adapter-court-1798633763` 7/0, `working-day-court-1798633781`/
`-1798633811` 34/12/6/0 across 52, `usability-court-1798633840` PASS,
`omarchy-court-1798633851` 9/0, `lock-court-1798633940` 4/0,
`budget-1798633944` PASS, `footprint-1798633949` `budget_verdict=yes`;
deliberate measured adapter Rust 11,827/12,200, Lua shim 2,129/2,200,
deployment 65,914/67,500 and Lua adapter/deployment binary ceilings only.
Multi-output monitor focus/removed and workspace.move_to_monitor emission,
authority-end removal, `exec_cmd` placement options, runtime workspace_rule/
config/animation effects and physical/drop-in claim remain OPEN. See
`docs/contracts.md` §115, `docs/decisions.md` D215 and `docs/evidence.md`
D215.

**D217 Performance Atlas baseline evidence-surface update:** added the bounded
Pikes-only whole-deployment baseline court `./lab/run perf-baseline`
(`perf-baseline-1798635120`/`-1798635125`, both PASS). It verifies real pinned
config (230/84/95/51 records as measured then; D227 current truth 232/86/95/51 skipped 20 + 14 startup stubs once), real Lua/Hypr adapters,
real GTK3/foot clients, geometry/frame/input/reload/capture/pixel-traffic
oracles, then records verified 7-pid process-tree PSS/RSS/USS/shared/private
(totals 32,985/46,888/26,572 and 32,684/46,972/25,956 KiB), 1000 ms idle
661,467/20 and 793,056/20 ns/ctx, startup/window/frame/input/capture/reload
distributions and the 4,800 B changed vs 60,900 B damage vs 307,264 B
full-frame-write pixel baseline. No production/compatibility behaviour, budget
or gate changed; paired Hyprland comparison remains **BLOCKED** and physical/
input-to-photon claims remain absent. See `docs/contracts.md` §116,
`docs/decisions.md` D217, `docs/evidence.md` D217 and
`docs/performance-atlas.md` §7.

**D219 monotonic acceptance manifest, Hyprland IPC ordering and corrected
three-boundary baseline update:** working-day acceptance now validates the
versioned monotonic manifest `lab/compat-requirements/working-day-manifest.tsv`
(52 scenarios; 34 PASS / 12 SKIP / 6 BLOCKED, exact set/minimum rank/required
PASS/reasons/summary consistency; no count-based incompleteness assertions),
with `working-day-court-1798651983`/`-1798652012` PASS. The intermittent
real-shell dock failure root cause (stale `j/clients` response parsed after
`closewindow`, resurrecting a transient toplevel and tucking the stock dock)
was fixed at the external Hyprland adapter boundary with bounded request-write
queuing, watch-before-request ordering and a 250 ms response-drain event-flush
gate; deterministic regression tests added and five consecutive full
`omarchy-court` runs (`1798652048`, `1798652136`, `1798652229`, `1798652320`,
`1798652420`) are **9/0 PASS**. `perf-baseline` now dynamically discovers/
classifies all descendants including the persistent Lua interpreter and reports
Authority, Complete compositor and Complete desktop (workload clients only; no
Quickshell/Omarchy service claim) boundaries with cgroup reconciliation:
`perf-baseline-1798651966`/`-1798651975` PASS; `test-1798651900` 826/0/57;
`budget-1798651878` PASS with no budget revision (Hyprland adapter 2,649,024/
2,650,000 B unstripped, 976 B headroom); `footprint-1798652608`
`budget_verdict=yes`, deps 64/70/125, `field_count=76`. Paired Hyprland
comparison remains **BLOCKED**; physical/input-to-photon/drop-in claims remain
absent. See `docs/contracts.md` §117, `docs/decisions.md` D219,
`docs/evidence.md` D219 and `docs/performance-atlas.md` §8.

**D221 bounded fair Hyprland IPC reactor, seven-way manifest and accounting
refinement update:** the external Hyprland IPC adapter now provides nonblocking
`poll(2)` POLLIN/POLLOUT request/event state machines with bounded fairness
budgets/queues and explicit deadlines (500 ms receive/admission, 40 ms
unknown-request settle, 1000 ms response write, 250 ms post-write drain, 4 KiB
accepted-socket `SO_SNDBUF`), removes the D219 global 250 ms response-drain
event barrier and blocking 500 ms write/2 s completeness stalls, bounds the
16-request and 8-event ceilings with explicit overload rejection/eviction,
stalled-client disconnect and drop accounting, and preserves the Quickshell
phantom-toplevel consistency only via a narrow per-`SO_PEERCRED`-pid fixed
250 ms hold (never extended by overlapping requests, never holding other
processes, cleared only when queued events are flushed; closure is a bounded
proxy, not proof of response application). Under two overlapping slow readers
unrelated event latency is baseline median 117 us/worst 161 us vs stress median
243 us/worst 395 us with 5/5 delivered during the 420 ms storm (pre-fix D219
baseline 99/121 us vs stress 340,002/340,025 us, 0/5; `test-1798658295`).
`tests/hypr_ipc_adapter.rs` 27/0 covers stalled/fragmented/half-closed/
large-response/overload/event-saturation cases and retains D219 race
regressions; three consecutive `omarchy-court` runs
`omarchy-court-1798657978`/`-1798658061`/`-1798658147` are 9/0 PASS with strict
oracles unchanged. The working-day manifest is v2 with seven-way classification
(`verified_parity=0 implemented=34 partial=3 missing=5 environment_blocked=8
unverified=2 not_applicable=0` across 52; `theme_live_apply` = Missing +
Environment blocked), orthogonal implementation/environment fields, a monotonic
promotion/regression gate and no real-manifest non-PASS assertion (target:
entirely green manifest); `working-day-court-1798657901`/`-1798657933` PASS
34/12/6/0 across 52. Perf accounting renames the third boundary to
**Compositor + application workload** (Quickshell/Omarchy services not
launched), reports role/boundary sums as a conservative aggregate of per-role
maxima plus a separate single-pass sample, and keeps cgroup reconciliation side
by side without equality claims (`perf-baseline-1798657962`/`-1798657972`
PASS). Unstripped binary sizes are non-gating diagnostics; stripped sizes/SLOC/
deps/RSS/idle/allocations/pixel movement/latency stay strict (adapter Rust
12,593/12,850, deployment 66,680/68,000, Hyprland stripped 683,368/697,000 B,
unstripped diagnostic ref 3,035,000 B; authority 47,621/48,500 unchanged).
Validation: `test-1798658295` 888 passed/0 failed/57 ignored executions (780
unique contracts = 723 passed + 57 ignored; 3 shared perf tests execute in 56
targets), `usability-court-1798658259` PASS, `lock-court-1798658271` 4/0,
`lua-adapter-court-1798658276` 7/0, `budget-1798658241` PASS,
`footprint-1798658256` `budget_verdict=yes`, deps 64/70/125, `field_count=76`,
all oom_kill=0. No authority/renderer/worker/Lua-adapter/dependency/image/
schema change; paired Hyprland comparison remains BLOCKED and physical/drop-in
claims remain absent. See `docs/contracts.md` §118, `docs/decisions.md` D221
and `docs/evidence.md` D221.

## B.5 Profile change policy

- Both contracts are closed and versioned. Adding a supported surface,
  relaxing an exclusion, or changing Part A/Part B requires a new decision,
  focused tests/courts and updated evidence mapping in `docs/evidence.md`.
- Excluding a capability from the core does not exclude it from Pikes: it must
  be placed in the external compatibility adapter or replaceable
  renderer/presenter with explicit ownership, bounds and performance budget.
- Fail-closed/explicit bounded errors for unsupported operations are part of
  both profiles; compatibility must never be faked. Required rows may not be
  downgraded to optional/intentional_exclusion merely to pass the release gate;
  manifest/category/predicate changes require a decision, evidence and the gate
  re-run. Adding a required behavioral row requires an executable behavioral
  court contract and real end-to-end evidence; presence-only/global/object-graph
  observations never satisfy a behavioral row. Version floors are provisional
  client-interoperability minima, not reproduction of Hyprland's advertised
  versions or proof of behavior.
- Part A describes the bounded lab only; Part B is a release requirement and
  is not a production-readiness, Hyprland-emulation or security-certification
  claim until its gates have fresh evidence.

**D223 Hyprland-faithful request framing and bounded burst admission (D222 §A)
update:** the external Hyprland adapter now drains request bytes to `EAGAIN`/EOF
and treats the accumulated bytes as the request (pinned `CUnixPeer::readRequest()`
semantics), deleting speculative completeness/known-request/settle machinery
(~204 lines) around unchanged bounded nonblocking reads (1 KiB/iteration),
4096-byte request cap, 500 ms admission deadline, 1000 ms write and 250 ms drain
deadlines, and 4 KiB `SO_SNDBUF`. Paused partial writes are handled at drained
`EAGAIN`; half-closed/large/oversized payloads remain bounded. Explicit kernel
listen backlogs (256 request / 32 event) back 128 active request slots with
fair `<=8` accepts / `<=4` handlers: 80 legitimate requests are served idle and
under CPU contention (857/809 us), silent clients disconnect at the measured
500 ms admission deadline under contention (not a guessed 50 ms), and explicit
`err overloaded` occurs only at genuine active-slot exhaustion with recovery.
Overlapping same-peer requests plus own event subscription regression proves
unrelated subscriber delivery (674 us), fixed 250 ms hold not extended by
overlap, and queued event delivery (~230,029 us) while both request slots stay
open. Residual synchronous authority handlers (`fetch_snapshot` /
`ctl_request_bounded`, `CTL_TIMEOUT=2 s`) remain an explicitly tested limitation
(authority SIGSTOP: `j/monitors` 2,050 ms bounded, unrelated cached `j/status`
1,750 ms, recovery after SIGCONT); no fully nonblocking claim. D221 statistics
corrected to 8 baseline / 5 contention samples, p95=max at n=5, assertion
worst<150 ms, median-to-median ~1,399x (not 861x median-to-max). Fresh
bounded lab: `test-1798660649` 892/0/57, focused `shell-1798660635` 32/0,
`working-day-court-1798660719`/`-1798660746` 34/12/6/0 across 52,
`omarchy-court-1798660780`/`-1798660879`/`-1798660966` 9/0 each,
`usability-court-1798661063` PASS, `lock-court-1798661072` 4/0,
`lua-adapter-court-1798661073` 7/0, `budget-1798661089` PASS,
`footprint-1798661102` `budget_verdict=yes`; budgets tightened after deletion
(adapter Rust 12,401/12,650, deployment 66,488/67,800, Hyprland stripped
682,168/695,800 B, deployment stripped 6,287,368/6,388,800 B, authority
47,621/48,500 unchanged), all oom_kill=0, `field_count=76`, deps 64/70/125. No
authority/renderer/worker/Lua-adapter/dependency/image/wire/schema change; D222
§B remains open; paired Hyprland comparison remains BLOCKED. See
`docs/contracts.md` §119 and `docs/decisions.md` D223.

**D225 application lifecycle ownership update:** applications are now owned by
the session authority, not the external Lua adapter. The authority provides
generic `session-exec`/`session-env` primitives with bounded 128-live `sh -c`
children, process groups, nonblocking reap, explicit launch failures
(`full`/`spawn_failed`/`locked`/invalid), bounded session env overlay applied
only at accepted activation (values never logged), per-session startup-index
deduplication and clean authority-shutdown TERM/KILL cleanup. Adapter removal
of `MAX_CHILDREN=16`/child ownership/kill-on-exit means adapter exit,
replacement or reload never kills desktop applications or replays startup;
runtime `exec_cmd` and alias dispatch remain repeatable and a new authority
session runs startup again. Validation: `doctor-1798664347` PASS; focused
`compat_lua_adapter` `shell-1798664402` 76/0; `test-1798664417` 897/0/57;
`working-day-court-1798664534`/`-1798664571` 34/12/6/0 across 52;
`omarchy-court-1798664599` 8/1 pre-existing shell-layer remap flake then
`-1798664691`/`-1798664780`/`-1798664868` three consecutive 9/0;
`usability-court-1798664960` PASS; `lock-court-1798664972` 4/0;
`lua-adapter-court-1798664975` 7/0; `budget-1798664994` PASS;
`footprint-1798665066` `budget_verdict=yes`; all oom_kill=0, `field_count=76`,
deps 64/70/125. See `docs/contracts.md` §121, `docs/decisions.md` D225 and
`docs/evidence.md` D225.

**D232 bounded stock scrolling layout update:** per-workspace `dwindle`/
`scrolling` layout, bounded scrolling column width, deterministic geometry/
interactions, closed control commands and shim/config/wire translation are
implemented; `workspace_modes_scrolling` is promoted PASS/Implemented with
real pinned config + real GTK3/Qt6/foot proof (35 PASS/11 SKIP/6 BLOCKED/0
FAIL across 52). Advanced scrolling options/gestures, tiled pointer resize,
non-covering fullscreen strip and live differential reference remain open; no
full scrolling parity claim. See `docs/contracts.md` §128 and evidence D232.

**D237 protected session launch identity update:** `SessionExec` applies
protected `WAYLAND_DISPLAY` (absolute canonical session socket),
`XDG_RUNTIME_DIR` (canonical session runtime), removal of `WAYLAND_SOCKET`/
`DISPLAY`, registered adapter `HYPRLAND_INSTANCE_SIGNATURE`, and configured/
removed `DBUS_SESSION_BUS_ADDRESS` after all overlays without mutating the
authority environment; `session-identity signature <sig>` registers adapter
identity idempotently and rejects conflicts; PGID shutdown validates
`/proc/<pid>/stat` start time+pgid; duplicate startup reports `accepted_once=1`
and unknown service readiness. Real two-session foot/GTK isolation proof and
full bounded validation passed with authority held at 51,984/52,250 SLOC and
`field_count=76`; no DBus/X11 service deployment, forced kernel PGID reuse or
physical claim. See `docs/contracts.md` §132, `docs/decisions.md` D237 and
`docs/evidence.md` D237.
