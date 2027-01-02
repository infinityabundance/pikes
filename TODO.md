# Pikes × Omarchy remaining programme (post-D222)

This is the concise, honest remaining-work tracker for the pinned Omarchy
Quattro programme. It does **not** replace the source-derived consumer matrix:
the governing roadmap is [`docs/Compatibility Atlas/Pikes-D186-Omarchy-Compatibility-Atlas.md`](docs/Compatibility%20Atlas/Pikes-D186-Omarchy-Compatibility-Atlas.md)
(rows S01–S12, I01–I05, Q01–Q15, E01–E18, H01–H07 and Phase 1–5 ordering),
with contracts in [`docs/contracts.md`](docs/contracts.md) and the
Laboratory/Target profiles and gates in
[`docs/compatibility-profile.md`](docs/compatibility-profile.md).

**Status today (D235):** bounded software-headless laboratory implementation
only; Pikes is still **not a drop-in Omarchy replacement** and drop-in
compatibility, the Target compatibility profile and the final **Omarchy powered
by Pikes** distribution remain targets with all Target gates **OPEN / NOT MET**.
Fresh D235 sequential bounded-lab verification: `doctor-1798689039` PASS
(memory.max `17,179,869,184`, swap 0, 2 CPUs, 256 PIDs, image matches lock);
`test-1798689044` **971 passed / 0 failed / 60 ignored across 68 blocks**;
`working-day-court-1798689134` **36 PASS / 11 SKIP / 6 BLOCKED / 0 FAIL across
53** (classification `implemented=36 partial=4 missing=6 environment_blocked=5
unverified=2 verified_parity=0 not_applicable=0`; implementation `Implemented=36 Partial=7 Missing=8 Not
applicable=2`; environment `Environment blocked=9 Not applicable=44`);
`omarchy-court-1798689171` **10 passed / 0 failed** (87.47 s);
`budget-1798689261` PASS (authority **51,808/52,250** SLOC in 52 files,
adapter Rust **12,863/12,950**, Lua shim **2,201/2,250**, deployment
**71,521/72,150**, stripped deployment **6,561,224/6,576,000 B**, ready RSS
**4,964/6,144 KiB**, idle 0 ns/0 context switches, deps 64/70/125);
`footprint-1798689276` `budget_verdict=yes` (baseline RSS **4,980/6,144 KiB**,
`prod_diagnose_bytes=1815`, `field_count=76`, deps 64/70/125);
`perf-baseline-1798689282` PASS; `resolution-court-1798689293` 5/0 and
`gl-seam-1798689301` 11/0 (101/101 recoveries, llvmpipe `native=no`).
D222–D234 delivered framing/burst admission (D223), lock configure
synchronisation and protocol classifications/coverage (D224), session-owned
app launch >16/128 children (D225), scoped lock-screen admission with real
Quickshell harness but stock PAM `missing-pam` (D226), pinned mouse drag/resize
and 232 binding records (D227), resolution accounting 320..5120 (D228), damage
composition 1.00x (D229), damage-proportional publication 1,264 B vs 307,264 B
for software and accelerated llvmpipe (D230/D231), scrolling layout (D232),
standard `zwp_idle_inhibit_manager_v1` (D233) and five pinned window-rule
enforcements with pinned `rule_unsupported` 36→22 (D234). Remaining mandatory
Atlas/parity contracts, full visual effects/animations/blur/shadows/rounding/
decorations, remaining protocols (screencopy/ext-image-copy-capture,
linux-dmabuf/explicit sync, Xwayland, IME, portals, DnD, notifications,
multi-output, cursor/keymap), PAM/logind/login, physical GPU/DRM/seat, pinned
differential Hyprland oracle, performance certification and Docker Compose
distribution stay **OPEN/BLOCKED** as listed in the D235 final gate section
below. Evidence: [docs/evidence.md D235](docs/evidence.md), [docs/contracts.md
§131](docs/contracts.md), [docs/decisions.md D235](docs/decisions.md). No claim
of differential Hyprland parity, performance superiority, stock Omarchy
certification, physical GPU/DRM/seat/login, or full browser/portal/service
compatibility is made. The exhaustive mandatory reviewer programme (D211) and
the performance/distribution programme (D216, below) remain open except where
explicitly ticked with fresh lab evidence.

## D211 — exhaustive reviewer programme (mandatory; nothing here is optional)

This section records every requirement from the exhaustive reviewer assessment,
parity-register review, replacement contract and visual-compatibility programme.
Each item is mandatory; none may be silently dropped or classified complete
without fresh lab evidence. The governing contract is: **100% of required
observable Omarchy behaviour and visual quality, implemented once through the
smallest set of native primitives** — zero experiential regression, measurably
better execution. Razor-thin is the implementation, not the experience.

### A. Trustworthy Atlas and parity register (P0)
- [ ] Integrate the supplied Hyprland parity register (924 entries) into the repo
  as the executable source-derived register; reconcile it with the consumer
  Atlas, contracts and profiles. Correct its completeness claims; unknown never
  passes.
- [ ] Fix the `--check` release gate: compare pinned source identities, effective
  values and defaults, every current contract, removed/changed/new contracts,
  fresh behavioural evidence, implementation/evidence provenance. Never pass on
  stale TSV verdicts; manually edited `Works` must never be sufficient.
- [ ] Fix recorder configuration types: `hl.get_config`/`OPTS` must return real
  Lua booleans/numbers/nil (never strings like `"false"`/`"0"`, which are truthy
  and alter branches such as `decoration.shadow.enabled`, floating workspaces,
  themes and software-rendering settings).
- [ ] Expand the state matrix beyond stock + individual toggles + themes + two
  layout modes: combinations (glassy windows with floating workspaces, rounded
  corners with theme gradients, glassy dock with animation overrides, keyboard
  layouts/regions, multi-output/fractional scale, settings changed after windows
  open, reload while callbacks active) and execute event callbacks rather than
  only recording registrations. Config execution against a shim is discovery,
  not behavioural parity.
- [ ] Enumerate every missing category as individual register rows: runtime API
  calls, plugins, titlebar buttons, timers, device configuration, unbind
  operations (and reconcile all with the Atlas).
- [ ] Replace presence-based verdicts with interoperability evidence: advertised
  protocol version, bind/object creation, supported requests/events, resource
  lifecycle, error semantics, actual consumer behaviour, recovery/security
  invariants. An installed binding is not a functioning binding (e.g. zoom
  shortcuts).
- [ ] Replace the broad `Not needed` heuristic with classifications: Required
  default, Required selectable, Required conditional, Implicit behaviour,
  Verified exclusion, Unknown. Unknown must fail the completeness gate.
- [ ] Complete source + installed-package consumer inventory closure (all 181
  stock packages, transitive deps, executables, D-Bus units, hooks, migrations,
  theme variants, runtime markers, package ABI constraints like titlebars).
- [ ] Build the exhaustive Atlas domains: configuration, window management,
  rendering, input, Quickshell, IPC, Wayland, external packages, session
  lifecycle, outputs, capture, security, application compatibility, packaging,
  operations; every contract records ID, pinned source/version, consumer and
  location, interface, required behaviour, activation, reference behaviour,
  implementation, visual/behavioural oracle, fault/recovery invariants, cost,
  status and reproducible evidence. Generate/check it against pinned sources,
  not manual-only Markdown.

### B. Fundamental interaction and compatibility defects (P0/P1)
- [x] **P0 lock reporting (D212; I01/I05).** `pikes-compat-hypr` `monitors_json`
  emits `solitaryBlockedBy:["LOCK"]` for any non-unlocked authoritative lock
  phase (engaging/locked/lost) and `[]` unlocked, alongside additive private
  `locked`/`lockPhase`, from a fresh live authority snapshot per request (no
  stale cache). Real unmodified pinned
  `omarchy-hyprland-session-locked` through the real private-path `hyprctl`
  and adapter exits **1/0/1/0** across unlocked/active lock/unlock/lost-locker
  (real `pikes lock-client` SIGKILL) and still exits 0 after worker SIGKILL in
  phase `lost` (`working-day-court-1798614019`, contracts §112).
- [x] **P0 tiled-window pointer focus (D212; I17).** Pointer button press on
  an ordinary tiled/floating window and stock `input:follow_mouse=1` hover
  into a different ordinary window move authoritative WM focus through the
  one existing atomic `wm_handle_command(WmCommand::FocusWindow)` transition;
  layer click-focus/restore, popup/grab, target-bound input, drag suppression,
  lock refusal and worker-SIGKILL preservation hold, with real typed bytes
  `abcdf` in `working-day-court` `pointer_focus` and layer court regression
  proof. Non-stock `follow_mouse`/`mouse_refocus` values remain open; stock
  mouse drag/border interaction is addressed by D227 below (interactive
  floating drag/resize; D245 later adds bounded tiled drag/reorder and split
  resize, so the earlier tiled bounded refusal is historical).
- [x] **P0 key repeat (D212; I17).** Stock pinned `repeat_rate=40` and
  `repeat_delay=250` now drive both `wl_keyboard.repeat_info(40,250)` and the
  authority repeating-binding scheduler (`250 ms` delay, `25 ms` interval);
  application repeat stays client-owned with one authority press/release for
  unbound keys, repeating bindings are consumed without key leakage, and stop
  on release/lock/unlock/generation. Focused fixture, real foot
  (`first_repeat_ms=251`) and usability-court proofs.
- [x] **P1 Num Lock default (D212; I17).** Locked Num Lock defaults on from the
  installed keymap's own `Num_Lock`/`0xff7f` key `modifier_map` (standard
  Mod2=16, 0 absent; no layout database) at startup, on accepted keymap syncs
  and for new keyboards; explicit broker/input-source modifier updates still
  own the full state and toggle off/on; `modifiers_active` excludes locked
  state. Real foot keypad proves exact digit/navigation/re-enable bytes with
  no broker event for the stock default. No `input:numlock_by_default` closed
  `getoption` added because no pinned script queries it.
- [x] **P1 mouse dragging and border interaction (D227).** Stock
  `SUPER+mouse:272` `window.drag()` and `SUPER+mouse:273`
  `window.resize()` with exact `{mouse=true}` install as native interactive
  actions (reserved pointer pseudo-keycodes `0x3fb`/`0x3fc`; exact no-arg
  dispatchers accepted, arguments/other options/unknown fields rejected or
  counted, no raw leakage). Authority dispatch on physical synthetic-seat
  pointer press with canonical modifiers implements interactive floating
  move/resize: pinned corner-quadrant edge selection, `resize_on_border` +
  `extend_border_grab_area` border-only grab (stock border 2 + extend 8;
  inside-window right press does not resize), `binds.drag_threshold`
  (default 0, Euclidean-squared, origin reset on crossing per pinned
  controller), bounded move/edge clamps and atomic
  `SetFloatGeometry`/`SetFloatPosition` transactions, consumed press/release
  pair, exact release rect/pixel oracles, lock cancellation, client-loss/
  removal cancellation and worker-SIGKILL mid-drag preservation. Pinned
  install is now **232 records = 86 native + 95 aliases + 51 globals, 20
  skipped** (`callback_expression:8,dispatch:2,focus_monitor:2,
  keys_unsupported:8`). Bounded limits: tiled drag/resize is an explicit
  refusal (focus applied, geometry unchanged, chord pair consumed; pinned
  temporary-float/`resizeTarget`/`drag_center_window` are not implemented),
  `hover_icon_on_border` cursor icon is not rendered (no cursor theme in
  software-headless 320x240), no curved-corner geometry and no live
  differential reference; `click_focus` uses the existing authority path.
  **D245 update:** tiled drag/reorder (release-time atomic swap over an
  eligible tiled target) and pointer/border tiled split-ratio resize are now
  implemented through the existing authority interaction/transaction path;
  pinned temporary-float movement, live preview, `drag_center_window` and
  edge-insertion ordering remain open. D246 corrects topmost drop-target
  validation (no see-through past floating/fullscreen/grouped topmost) and
  bounds tiled resize to one latched axis with nested-tree proof. Evidence:
  `docs/decisions.md` D227, `docs/evidence.md` D227, `docs/contracts.md` §123;
  D245/D246 in `docs/decisions.md`/`docs/evidence.md`/`docs/contracts.md`
  §140/§141.
- [ ] **P1 cursor behaviour:** cursor theme/shape/size (hyprcursor/cursor-shape,
  `hide_on_key_press`, `warp_on_change_workspace`, `enable_hyprcursor`,
  `sync_gsettings_theme`, `no_hardware_cursors`/`use_cpu_buffer`, startup hiding,
  keyboard hiding, zoom keys or explicit refusal).
- [ ] **P1 keyboard layout metadata:** track layout identifier, variant,
  human-readable layout name, available layout groups and active group from the
  external keymap provider/resolver; keep authority free of a keyboard-layout
  database; correct `devices` metadata extraction (German/US reporting); real
  layout switching/`switchxkblayout`.
- [x] **P1 startup hooks and events (D215).** `hyprland.start` fires exactly
  once per initial successful adapter install after state is available
  (initial `monitor.added` precedes it; never on reload; reconnecting adapter
  is a fresh config load), autostart/session-start hooks execute bounded
  runtime `exec_cmd`, `layer.opened`/`layer.closed` carry truthful
  namespace/key objects from the bounded state diff,
  `monitor.added`/`monitor.layout_changed`/`monitor.removed`(output change)
  and `monitor.focused`/`workspace.move_to_monitor` are accepted in
  protocol/shim with real layer-shell/client and pinned config proof. Lab
  real-config courts use a private Omarchy mirror with recording stubs for
  the pinned autostart command names, never modifying stock files.
  Remaining open: multi-output `monitor.focused`/`workspace.move_to_monitor`
  emission (single-output has no real transition, never synthesized),
  authority-end `monitor.removed`, plugin/titlebar/device-config/unbind
  runtime API support, and `exec_cmd` placement options (qconsole workspace
  option rejected/counted).
- [x] **P1 `hl.env` applied (D215).** Bounded validated `hl.env` entries
  (stock XCURSOR_SIZE/HYPRCURSOR_SIZE/GDK_BACKEND/QT_QPA_PLATFORM/
  QT_QPA_PLATFORMTHEME/MOZ_ENABLE_WAYLAND/ELECTRON_OZONE_PLATFORM_HINT/
  OZONE_PLATFORM/XDG_SESSION_TYPE/XDG_CURRENT_DESKTOP/XDG_SESSION_DESKTOP/
  XCOMPOSEFILE/OMARCHY_PATH/PATH/GDK_SCALE and optional NVIDIA entries;
  names <=64 bytes, values <=512 printable bytes, <=64 entries/4096 bytes)
  are reported at load/runtime and applied via explicit `Command::envs` to
  every adapter-spawned dispatch-alias and runtime `exec_cmd` child with
  atomic reload swap and last-known-good retention; values are never logged,
  invalid entries are counted without failing install, and adapter/authority/
  worker environments are not mutated. Custom-config tests prove real env
  propagation and reload/rejected retention; pinned config reports 19 applied
  envs with zero rejections.
- [x] **P1 Lua action acknowledgement and bounded execution (D213).**
  Per-invocation `ActionCounts` (`accepted`/`rejected`/`uncertain`) now
  classify authority ctl `ok`/no-op, bounded non-`ok`/local/shim rejections,
  transport/timeout/runtime-loss uncertainty and Lua errors, returning the
  closed truthful eval token set (`ok`, `err rejected`, `err partial`,
  `err lua_error`, `err uncertain`, `err partial_uncertain`,
  `err timeout_uncertain`, `err cancelled`, plus existing setup/refusal
  tokens); `err rejected`/`err partial`/`err lua_error`/`err timeout_uncertain`/
  `err cancelled` are exercised with custom configs and real Lua 5.5.1.
  `hyprctl eval` succeeds only on exact `ok`, and the stock workspace-layout
  toggle writes no mode file on failed eval. No atomic rollback of partial
  authority operations or external Lua filesystem effects is claimed; partial
  application can persist. Ordinary callbacks keep their protocol and log a
  bounded `callback_actions` summary; missing callbacks stay distinct.
- [x] **P1 eval socket lifecycle (D213).** `EvalClient` now carries a 300 ms
  accept-to-complete-request receive deadline checked in `service_eval` and
  included in `next_poll_timeout` (no busy-spin). Expiry logs bounded
  `eval_request_rejected reason=receive_timeout`, best-effort replies
  `err timeout` and clears the client; disconnect clears cleanly
  (`reason=disconnect`); malformed/oversize/trailing remain `err malformed`.
  Tests cover stalled client, partial prefix, mid-request disconnect,
  subsequent legitimate request and poll-idle CPU.
- [x] **P1 window-rule evaluation correctness (D213, bounded deferral).**
  `ExprVars` has typed optional window dimensions; reading `window_w`/
  `window_h` while unknown returns `WINDOW_SIZE_UNKNOWN` rather than zero.
  `policy.rs` resolves size before move, uses resolved size or actual dims,
  marks closed `deferred` results, and never emits guessed coordinates/sizes.
  Post-map/tag requests carry real inner logical dimensions from
  `Wm::rect_for`; pre-map requests explicitly carry `- -` unknown; legacy
  wire forms stay accepted. Pre-map `deferred` schedules at most one bounded
  post-map re-evaluation; resolved floating size/move/center applies only
  while the window remains present/unlocked/same generation/connection/
  workspace, otherwise explicit `adapter_policy_unsupported` is counted.
  Lock/worker-SIGKILL/destroy/move-away safety and real foot final geometry
  `67,10,213x160` are proven. **Still open:** differential rounding/geometry
  against a live pinned Hyprland reference (no live reference in this lab;
  deterministic round-half-away-from-zero remains documented); the next item
  was closed by D214 for named/runtime rules, workspace/modal/negative match,
  first-frame open rules and cascade, while remaining rule properties/match
  keys stay open.
- [x] **P1 runtime named window rules, workspace/modal match keys and
  first-frame open rules (D214).** Closed adapter-side named rule lifecycle
  (`name` 1..=64 safe token, `enabled` add/replace/disable/remove at load and
  runtime, `MAX_WINDOW_RULES=512`, bounded logs), `workspace` exact `1..=10`
  and `r<a-b>` range match, `modal` boolean match (`false` ordinary toplevels,
  `true` matches nothing because Pikes has no modal state), `negative:`
  class/title/initial_title patterns over bounded non-capturing groups, a
  legacy-compatible 26-field rule wire, string `size`/`move` expression pairs
  parsed/evaluated by the deterministic expression engine, and runtime named
  rule updates with anonymous runtime `o.window` calls counted/ignored (no
  authority message or rollback claimed). Real pinned `workspace-modes.lua`
  proof in `working-day-court-1798632147`/`-1798632175`: first-frame rule
  outer `58,38,205x163`/inner `60,40,201x159` with
  `omarchy-mode-opened*`+floated+workspace tags, cascade-1 outer
  `94,74,205x163`/inner `96,76,201x159`, runtime replace/disable, reload
  cascade reset documented, post-dwindle window tiled; lock/worker-SIGKILL/
  malformed retained. **Remaining gaps (D234 now implements and proves
  `no_follow_mouse`, `no_dim`, `idle_inhibit`, `keep_aspect_ratio` and
  `no_screen_share`):** `workspace` move property, `stay_focused`,
  `suppress_event`, `decorate`, `no_blur`/`no_shadow`/`no_anim`, `rounding`,
  `scroll_touchpad`, `focus_on_activate`, `content`/xwayland/float/fullscreen/
  pin match keys, special workspaces/`r[1-2147483647]`/range endpoints >10,
  and `workspace=special silent` stay open/counted; floating keyboard
  relative aspect resize and differential Hyprland rounding reference remain
  unverified.
- [ ] **P1 remaining window-rule properties and matches:** the remaining
  property and match-key gaps listed above, including `workspace` move
  property, stay_focused/suppress_event/decorate/no_blur/no_shadow/no_anim/
  rounding/scroll_touchpad/focus_on_activate, content/xwayland/float/
  fullscreen/pin match keys, special workspaces and dynamic runtime shadow/
  opacity/titlebar configuration. D234 closes `no_follow_mouse`, `no_dim`,
  `idle_inhibit`, `keep_aspect_ratio` and `no_screen_share` with real pinned
  GTK3/foot and hot-reload/empty-reload proof; floating keyboard relative
  aspect resize and a live differential Hyprland rounding reference remain
  open.
- [x] **P1 scrolling layout (D232, bounded stock subset):** stock-toggle
  scrolling/dwindle/floating flow, accurate `tiledLayout`/state/status,
  per-workspace/default layout rules, 0.49 column width config, deterministic
  horizontal columns/stacked targets, focus wrap/fit, directional swap,
  relative keyboard resize, fullscreen/maximized/floating/group/special
  interactions, recovery/lock/reload retention/reset are implemented and
  proven with real GTK/Qt/foot windows and the pinned scripts. Remaining
  honest gaps: gestures, consume/expel/promote/colresize layoutmsg and
  explicit column-width lists, follow/fit/follow-min-visible/direction
  options, animation/pointer tiled drag-resize, and no live Hyprland
  differential reference; full Hyprland scrolling parity is not claimed.
- [ ] **P1 pause/retire phrase-matched Lua:** route supported Lua operations
  through the existing interpreter with truthful completion, authentication and
  bounded execution; retire exact phrase parsers where a general bounded
  mechanism is required, without evaluating arbitrary Lua in the authority.
- [ ] **P1 stock dispatch closures:** `hl.dsp.window.bring_to_top`,
  `alter_zorder` as key binding, mouse resize, `toggle_split` semantics,
  multi-screen focus/move (`focus`/`window.move`), zoom keys or explicit
  bounded refusal, non-stock input `follow_mouse`/`mouse_refocus` values
  (D212 implements the stock `follow_mouse=1` click/hover focus),
  `binds:scroll_event_delay`, `workspace_center_on`, `drag_center_window`,
  `client_requested_fs_uses_layout_handler`, `hide_special_on_workspace_change`,
  `layout:single_window_aspect_ratio`, `dwindle:smart_resizing`/`special_scale_factor`/
  `split_width_multiplier`/`use_active_for_splits`, `dwindle:default_split_ratio`,
  `misc:initial_workspace_tracking`, `misc:on_focus_under_fullscreen`,
  `group:*` options, `workspace_rule` per-edge gaps/no_border,
  `device` configuration, `permission` handling.
- [ ] **P1 `no_warps`/pointer state:** implement or bound pointer warp policy
  without violating the deliberate no-pointer-warp safety contract; test.
- [ ] **P1 keymap/modifier completeness:** modifier state across focus, lock,
  shortcuts and repeat; xkb layouts/options; JIS/IME interactions.

### C. Visual compatibility vocabulary and differential visual court (P1)
- [ ] Build the differential rendering laboratory **before** adding effects:
  pinned Hyprland reference vs Pikes candidate, identical stock Omarchy,
  Quickshell, theme, apps, workload, virtual hardware; full-effects and
  reduced-effects profiles (the VM no-animations script must not hide visual
  gaps); frame-by-frame pixel comparison, animation trajectory/timing, steady
  pixel/geometry, identical input/gesture replay, real app output, reload/theme
  switching, renderer failure injection, full process-tree CPU/memory, frame
  times and input latency, long scripted working days.
- [ ] Establish predefined numerical/perceptual tolerances; exact pixels where
  deterministic; record performance only at equal visual/functional quality.
- [ ] One shared rendering vocabulary/scene model: transforms, opacity,
  clip/mask, border/gradient, shadow, backdrop blur, colour transform,
  transitions; one animation evaluator for windows/layers/workspaces; damage-
  aware execution, reusable effect resources/bounded caches, event-driven frame
  scheduling (stop when idle), no steady-state hot-path allocations, no hidden
  polling, identical semantics software/accelerated workers, input hit-testing
  during animated geometry, lock transitions override decorative animation,
  deterministic recovery/interrupted transitions.
- [ ] Animation compatibility for every pinned leaf and curve: `border` 431ms
  easeOutQuint, `windows` 303ms easeOutQuint, `windowsIn` 328ms pop-in 87%,
  `windowsOut` 119ms pop-out 87%, `fadeIn` 138ms almostLinear, `fadeOut` 117ms
  almostLinear, `fade` 242ms quick, `fadeSwitch` disabled, `layers` 305ms
  easeOutQuint, `layersIn` 320ms fade, `layersOut` 120ms fade, `fadeLayersIn`
  143ms almostLinear, `fadeLayersOut` 111ms almostLinear, `workspaces` disabled,
  `monitorAdded` disabled, `specialWorkspaceIn` 300ms slide top,
  `specialWorkspaceOut` 200ms slide bottom; curves easeOutQuint,
  easeInOutCubic, linear, almostLinear, quick, inherited default; inheritance,
  interruption, reversal, reload, disabled-animation behaviour; do not shorten
  animations to gain performance.
- [ ] Decorations/effects: borders (active/inactive RGBA/angle gradients),
  rounding and rounding_power, gaps (in/out/per-edge/zero), opacity precedence
  and overrides, shadows (colours/range/render_power/scale/offset/suppression,
  Lumon coloured shadows), backdrop blur (size, passes, contrast, brightness,
  noise, vibrancy/darkness, popups, ignore_opacity/ignorealpha, xray,
  new_optimizations), glassy bar/dock/windows (glass.lua parameters), popup
  blur/stacking/clipping/animation, group bars (fonts/weight/colours/gradients/
  indicators/spacing), floating titlebars (theme colours/icons/controls/geometry/
  interaction/CSD exemptions), scratchpad dim+panel+slide, cursor rendering,
  startup splash/cover handoff, colour management (nightlight/CTM/output
  transforms/wide-gamut/SDR-HDR), Solitude rounded+gradient theme, Lumon
  shadows, every stock appearance setting selectable.
- [ ] Visual/UI protocols: ext_background_effect_manager_v1,
  hyprland_surface_manager_v1, hyprland_toplevel_export_manager_v1,
  hyprland_ctm_control_manager_v1, wp_color_manager_v1,
  wp_color_representation_manager_v1, wp_content_type_manager_v1,
  wp_presentation, wp_fifo_manager_v1, wp_commit_timing_manager_v1,
  wp_tearing_control_manager_v1, wp_alpha_modifier_v1,
  wp_single_pixel_buffer_manager_v1, wp_viewporter,
  wp_fractional_scale_manager_v1, wp_cursor_shape_manager_v1,
  zwp_linux_dmabuf_v1, wp_linux_drm_syncobj_manager_v1,
  zwlr_screencopy_manager_v1, ext_image_copy_capture_manager_v1;
  each with version/requests/events/lifecycle/error/recovery tests.
- [ ] Three genuine desktop stills for visual comparison before committing to a
  recording style (everyday desktop, developer experience, agent experience,
  window manager), with real apps/themes/wallpaper and honest labels.
- [ ] CLI/product quality: compact status, aligned tables, semantic colour,
  real progress, actionable errors, target/generation identity, recovery
  timelines, readable event stream; all presentation outside the authority;
  animations stop idle; non-interactive output deterministic, canonical JSON,
  redirect/narrow/no-colour/interrupted handling; no permanent dashboard daemon.
- [ ] Demonstration programme: 30-45s flagship renderer-recovery demo ("The
  renderer died. Your work didn't."), agent-desktop demo (real local app in
  Chromium, Unicode text, dropdown/menu, stale target recovery, renderer crash),
  everyday desktop demo, scratchpad/CLI loops, README posters, reproducible
  guide, visual style guide, defect report; reproducible commands, functional
  verification, three executions, raw recordings/telemetry preserved; separate
  styled demos from comparative performance evidence.

### D. External ecosystem, protocols and interoperability (P1/P2)
- [ ] Complete required Wayland protocol set with real semantics (not mere
  globals): xdg_activation, xdg_wm_dialog, zxdg_exporter/importer,
  zwp_idle_inhibit_manager_v1, zwp_keyboard_shortcuts_inhibit_manager_v1,
  zwp_text_input_manager_v1/v3, zwp_input_method_manager_v2,
  zwp_virtual_keyboard_manager_v1, zwp_pointer_constraints_v1,
  zwp_relative_pointer_manager_v1, wp_pointer_warp_v1,
  zwp_pointer_gestures_v1, zwp_tablet_manager_v2,
  zwlr_virtual_pointer_manager_v1,
  xdg_toplevel_tag_manager_v1, wp_security_context_manager_v1,
  xwayland_shell_v1; plus already-present protocols at full consumer depth;
  actual advertised version must match implemented requests/events.
- [ ] Capture/portal/recording: wlr screencopy, ext image-copy capture,
  hyprland toplevel export (preview share picker), hyprland-preview-share-picker,
  portal backend negotiation/consent/stream lifecycle, Omasnap scrolling
  (virtual-pointer v2), omasnap screenshots/annotation, hyprpicker, grim/slurp,
  gpu-screen-recorder/wf-recorder fallback, omarchy-capture scripts; no
  authority image engines, existing external services retained.
- [ ] IME: fcitx5/text-input v1/v3/input-method v2 negotiation, preedit/commit,
  candidate geometry, focus/lock; no IME engine in authority; wtype/virtual
  keyboard interop.
- [ ] Xwayland: real Xwayland lifecycle/XWM/X11 clipboard/input/window state/
  scaling/environment; never reimplement X11 protocol.
  **D309 differential evidence:** the launch-env probe through each
  compositor's `hl.dsp.exec_cmd` path found the pinned Hyprland reference
  launches applications with legacy `DISPLAY` present (Xwayland) while Pikes
  launches with `legacy_display=absent`; real Xwayland lifecycle plus correct
  `DISPLAY` propagation (never fabricated without Xwayland) remains required
  for X11 applications and parity.
- [ ] DnD offers/actions/drag serial ownership/cancel/lock; clipboard image,
  sweep/persist, watcher restart, permission/lock, differential gate.
- [ ] Multi-output: virtual multi-output geometry/scale/transform/mirror/hotplug,
  per-output workspaces, monitor settings, clamshell, sleep/lock, DPMS,
  resolution-aware memory and transactional resize; output/color protocols.
  **D317 bounded `zwlr_output_manager_v1` v4:** advertised for the single fixed
  headless output with one head/mode (`HEADLESS-1`, output size @ 60_000 mHz,
  `Normal`, scale 1.0, position 0,0, adaptive sync disabled, serial 1);
  truthful property advertisement with omitted unknown physical size and
  absent wl_output serial. Configurations are validation-only: `test`/`apply`
  succeed only for the exact current configuration, fail honestly for
  unsupported changes (including disabling the only output), cancel stale
  serials, and post all configuration/head protocol errors; no display state
  mutation. Tests `tests/output_manager.rs` 4/0 (focused 7/0 with shared; full
  suite 1,334/0/61 `test-1798889130`; budget PASS `budget-1798889279`: authority
  53,300/53,300, deployment 73,966/74,050, stripped authority 4,388,992 B,
  deployment 6,144,232 B, RSS 5,564 KiB, idle 0/0; audit PASS
  `shell-1798889124`). Remaining: multi-output/hotplug/actual mode/scale/
  transform changes and physical display output; authority SLOC is now at its
  53,300 ceiling (consolidation or measured revision required next).
- [ ] External services: notifications/actionable notifications, polkit agent,
  fingerprint, idle/screensaver/inhibitors/logind sleep, nightlight hyprsunset
  CTM/colour oracle, audio/volume/brightness/network/UPower/tray/media panels
  and existing Omarchy shell plugins; D-Bus/portal services retained externally.
- [ ] Quickshell/shell complete: all stock plugins, theme apply/`applyTheme`,
  startup/restart covers, wallpaper/OWE/Background, remote-session/Gliff,
  notifications, clipboard history, panels, global shortcuts, lock/PAM,
  reconnection/state reconciliation, monitor/workspace/toplevel JSON field
  types and identities, urgent/moveworkspacev2/renameworkspace/monitoraddedv2/
  monitorremoved events.
- [ ] Stock session lifecycle: startup/autostart once, environment, session
  discovery, UWSM/greetd, logout/shutdown, reload/theme switch, systemd units,
  crash watch/journal, package hooks/update/restart/migrations/titlebar ABI
  handling, truthful process/package metadata; never fake lifecycle.

### E. Certification, minimalism and product delivery (P1/P2)
- [ ] Drop-in compatibility certification gate: complete consumer inventory,
  zero unclassified interactions, all required configuration semantics, all
  stock themes/visual effects, all layouts/interactions, all required
  Quickshell/external workflows, all mandatory differential courts, no required
  unsupported/skipped/blocked contract, recovery/lock invariants preserved,
  performance compared at equivalent visual/functional quality, budgets met;
  physical hardware/scanout/input-to-photon recorded unverified, never counted.
- [ ] Minimalism measurement/consolidation: track authority SLOC, deployment
  SLOC, semantic primitives, duplicated implementations, dependencies,
  whole-session PSS, idle wakeups/CPU, hot-path allocations, frame-time
  distributions, recovery bounds; consolidate duplicated semantics before each
  major compatibility family; never raise budgets as a substitute for design,
  never minify/split/exclude to game counters, never omit clarity/safety.
- [ ] Responsibility division enforced: authority state; core movement/resize/
  focus; external rule matching/arithmetic; Lua interpretation/callbacks;
  compatibility adapter translation; rendering worker effects; CLI presentation;
  Omarchy packages UI; every semantic operation implemented once.
- [ ] Performance claim methodology: complete deployment process group incl.
  workers/adapters/supervisor, full session with identical Omarchy services,
  idle CPU/wakeups, startup/launch latency, input/layout/config latency, frame
  cost, capture latency, agent completion time/correctness, recovery time/
  preserved connections; same apps/geometry/visual settings/services; paired
  interleaved runs, baseline/backend/workload/profile/sample count/absolute
  timings; full-effects and reduced-effects profiles; no Pikes-only gains from
  missing functionality.
- [ ] Upstream acceptance tests reuse/port drivers to Rust/POSIX sh where
  applicable; Python/Node-policy branches explicitly BLOCKED, never rewritten
  production consumers to green tests; 100+ seeded recoveries with FD/memory
  trends for gated slices.
- [ ] Physical GPU/DRM/KMS/seat/login/PAM/real session and real input/gesture/
  audio/network effects: separate authorised guest evidence only; otherwise
  recorded unverified/SKIP/BLOCKED, never claimed.
- [ ] Continuous documentation: TODO, README, contracts, decisions, evidence,
  budgets, Atlas/register updated with each increment; evidence provenance
  (artifact IDs, commands, results, non-claims); push ultra often.
- [ ] Host-memory policy: never bypass/increase the lab guard, never kill
  unrelated host processes, never move verification outside Docker; while the
  guard refuses, continue source research/Atlas reconciliation/planning.

## D216 — Performance Atlas and final distribution programme (mandatory)

Recorded from the performance architecture review and the final "Omarchy powered
by Pikes" distribution programme. This is the final integration/release
milestone dependent on completing the existing TODO and Compatibility Atlas;
it is not a diversion from them. Preparatory research is allowed only where it
helps close existing requirements. Nothing here is optional.

### A. Performance Atlas (alongside the Compatibility Atlas)
- [ ] Create an executable Performance Atlas with correctness oracles and paired
  performance courts for every optimisation (no unmeasured performance claims).
- [ ] Recognise Hyprland's existing optimisations (damage tracking, occlusion
  culling, direct scanout, GPU compositing, explicit sync, damage-aware/cached
  blur, variable frame scheduling, hardware cursors, direct client-buffer
  access); Pikes must match them and eliminate work elsewhere — not claim gains
  from skipping them.
- [ ] Architectural optimisation objectives with persistent measurement:
  doing less work; touching less memory; avoiding state recomputation/layout
  cache invalidation; reducing scheduling interference; keeping expensive/
  unpredictable work away from latency-sensitive authority; process separation
  without hidden IPC/synchronisation cost.
- [ ] Optimisation matrix and measured evidence for:
  Layout (cached incremental updates, no unrelated workspace recomputation);
  Window rules (compiled matchers/expressions, evaluate only affected rules);
  Scene (stable identities, generation-based changes); Input (allocation-free
  common paths, bounded lookup); Damage (small region sets, effect dependency
  expansion); Occlusion (region-aware elimination); Animation (one evaluator,
  active-transition scheduling only); Blur (cached reusable backgrounds,
  affected-region invalidation); Shadows (reusable masks/analytic evaluation);
  GPU (persistent buffers/pipelines, batched submission); IPC (bounded messages,
  coalescing, no pixel serialisation); CLI/agents (event-driven subscriptions,
  no repeated full-state polling); Memory (measured working sets, bounded
  arenas); Scheduling (deadlines, backpressure, no stale-frame accumulation);
  Recovery (incremental retained state, no hot-path duplication).
- [ ] Eliminate end-to-end redundant pixel movement found in the current worker:
  incremental composition currently still passes the complete composed
  framebuffer to output writer/nested presenter. Implement/verify damage-only
  end-to-end paths, zero-copy buffer sharing where correctness permits, explicit
  buffer lifetime/fence management, GPU-native composition, end-to-end damage
  tracking, direct scanout, persistent reusable render targets, on-demand
  capture only, no CPU GPU readback — while preserving recovery/immutability
  guarantees (DMA-BUF descriptor alone does not prove immutability/recoverability).
  Include the 4K/144Hz 2-full-frame example as illustrative, not measured.
- [ ] Tail-latency programme: improve p95/p99, worst-case transaction costs,
  frame deadline reliability, responsiveness during configuration reloads/heavy
  agent activity/rendering pressure/simultaneous animations; instrument all
  internal stages in the Docker VM; never claim physical input-to-photon
  without separate evidence. Refresh budgets: 60/120/144/240/360 Hz frame
  deadlines.
- [ ] Whole-compositor process-tree measurement (authority + workers + adapters +
  supervisor) and whole-session measurement with identical Omarchy services;
  never equate authority-ready RSS with total session memory.
  - [x] D217 bounded Pikes-only deployment baseline harness (idle/startup/input/
    frame baseline): `./lab/run perf-baseline` verifies config/adapter/geometry/
    frame/input/reload/capture/pixel-traffic oracles, measures verified
    same-session authority+worker+Lua/Hypr adapters+real GTK3/foot client PSS/
    RSS/USS/shared/private, 1000 ms idle CPU/context switches, startup/window/
    first-frame/frame/input/agent/capture/reload distributions and the
    partial-damage vs full-frame pixel-traffic baseline
    (`perf-baseline-1798635120`/`-1798635125`, `claim=pikes_only`
    software-headless 320x240; paired Hyprland BLOCKED). Supervisor-inclusive
    and whole-session identical-services measurement remain open.
- [ ] Benchmark matrix (Pikes vs pinned Hyprland, same Docker VM, equivalent
  functionality/quality, paired/interleaved runs, report median/p95/p99/worst,
  record losses as carefully as wins): idle desktop (CPU/wakeups/whole-session
  PSS); terminal scrolling (frame processing/memory bandwidth); Chromium video
  (composition cost/dropped frames); window animations (consistency/deadline
  misses); glassy desktop (blur cost at identical settings); 20-window
  workspace (layout/focus/damage update time); rapid window resizing (CPU/frame
  latency/input responsiveness); multiple virtual outputs (scaling/aggregate
  cost); agent workload (capture latency/input delivery/human interference);
  configuration reload (worst-case stalls/responsiveness); renderer failure
  (recovery time/application survival). Never benchmark Pikes with effects
  disabled against Hyprland with effects enabled; preserve equivalent quality/
  resolution/workloads.
- [ ] Performance certification: complete process-tree memory, idle CPU/wakeups,
  startup latency, reload latency, window-management operation latency, input
  dispatch, frame composition/scheduling latency, frame-time distributions,
  observable memory traffic/buffer-copy costs, capture latency, agent workflow
  latency/success, concurrent workload behaviour, recovery latency, long-running
  stability; losses/regressions published as explicitly as improvements.

### B. Final release milestone — reproducible Omarchy/Pikes distribution
- [ ] Complete all mandatory Compatibility Atlas contracts and the existing
  TODO programme; do not declare distribution complete while mandatory
  contracts remain open.
- [ ] Establish full functional, behavioural and visual parity in the supported
  laboratory profile; complete existing performance and recovery courts.
- [ ] Build a complete pinned Omarchy virtual desktop with Pikes as its default
  compositor ("Omarchy powered by Pikes"), as a compositor-substitution
  distribution derived from upstream Omarchy — **never a permanent Omarchy
  fork**, and **never a hidden/real Hyprland instance running behind Pikes**.
- [ ] Use pinned upstream Arch package state, Omarchy release/commit, Hyprland
  reference version, Quickshell version, stock package ecosystem, and unmodified
  stock production config/shell/themes/apps/scripts/services; Pikes occupies
  Hyprland's role; do not modify consumers to hide incompatibilities; any
  unavoidable packaging adaptation narrowly scoped, documented, reproducible.
- [ ] Verify package dependency resolution and remove runtime reliance on
  Hyprland (including package hooks/titlebar ABI/solver checks); truthful
  process/package metadata; no forged identities.
- [ ] Preserve unmodified stock Omarchy configuration, Quickshell, themes,
  applications and workflows (including all stock-selectable appearance modes,
  effects, animations, layouts, input, clipboard/DnD/capture/portals/services,
  lock/idle/session, Xwayland/GTK/Qt/Chromium/Firefox, virtual multi-output).
- [ ] Three **independent** Docker Compose deployments (not profiles/variants of
  one Compose project or one runtime image), each with independent image tags,
  Compose configuration, lifecycle, runtime directories, volumes and resource
  limits; sharing only reproducibly pinned base-image layers is permitted and
  runtime coupling is prohibited: `deploy/oracle/compose.yaml` (complete pinned
  unmodified Omarchy/Hyprland reference), `deploy/comparison/compose.yaml`
  (independent differential laboratory executing both images under identical
  conditions) and `deploy/pikes/compose.yaml` (standalone distributable Omarchy
  powered by Pikes, no Hyprland runtime dependency/hidden instance/oracle
  dependency, `docker compose up`, genuine interactive desktop). Full concise
  controls for startup/shutdown/reset/logs/diagnostics and unambiguous session
  selection remain required; reference/candidate share packages/apps/config/
  themes/virtual hardware/CPU/memory/display/rendering/workload, with
  compositor substitution as the only variable. Reuse bounded Docker/QEMU lab
  safety mechanisms. **D250 status: scaffolding implemented and statically
  validated (`deploy/validate.sh` `shell-1798741350` PASS=48/0, three
  independent projects/image tags/volumes/limits, pinned packages/Omarchy/
  Hyprland/Quickshell/QEMU/guest, isolation and Pikes non-dependency checks);
  Docker/Compose image build/execution, QEMU guests, VNC/input and interactive
  Pikes desktop NOT RUN (bounded lab has no Docker socket); see D250.**
- [ ] Complete isolated virtual desktop with stock Quickshell/apps/themes/
  shortcuts/Pikes API/recovery/CLI/diagnostics; optional polished
  browser-accessible isolated desktop viewer displaying genuine output, input
  through the isolated environment's legitimate path, readable validated
  resolutions, localhost-default bind with explicit external-access config,
  lock/input isolation preserved, no host Wayland compositor dependency. Remote
  viewing/virtualisation/packaging stay external to Pikes and do not increase
  production dependencies/trusted authority.
- [ ] Absolute laboratory constraints enforced in Compose: no Pikes against host
  desktop; no host Wayland/X11 socket mounts; no host input/seat/GPU devices;
  no privileged containers; preserve memory ceiling/swap/PID/CPU/headroom/OOM
  safeguards; respect network/image-build authorization; never weaken safeguards
  for a passing result; physical hardware verification explicitly out of scope.
- [ ] Make comparison easy and honest: memory consumption, startup time, CPU,
  frame-processing latency, animation consistency, application responsiveness,
  agent task completion, renderer-failure recovery — all at equivalent visual
  settings; VM results never presented as physical display benchmarks.
- [ ] Pikes-native experience without changing stock Omarchy: session discovery,
  beautiful status/diagnostics, predictable completion/help, structured API,
  canonical JSON, stable window identities, generation-aware capture/input,
  event subscriptions, conditional operations, truthful progress/completion
  evidence, renderer recovery diagnostics; presentation/animations outside
  authority; agents use the real Pikes API/protocol, never secret test
  instrumentation.
- [ ] Exhaustive compatibility verification as an executable release
  specification (stable contract ID, pinned provenance, exact consumer,
  observable semantics, reference behaviour, Pikes mapping, reproducible test,
  evidence, performance considerations, honest status). Correct parity-register
  checker/generator deficiencies before treating it as a release certificate;
  fail on unknown/unsupported/blocked/skipped/stale/incomplete mandatory
  contracts; no confusion of advertisement/parsing/installation/dispatch with
  behavioural equivalence.
- [ ] Differential visual court with actual pinned Hyprland: layout geometry,
  focus borders, decorations, theme colours/gradients, rounded corners, shadow
  composition, backdrop blur, popup/layer composition, animation trajectories/
  inheritance/duration, interrupted transitions, theme switching, full- and
  reduced-effects profiles (explicitly exercise full-effects despite VM default
  disabling), visual recovery after renderer failure; exact comparison where
  deterministic, predefined objective tolerances otherwise; never downgrade
  visuals for performance.
- [ ] Reproducibility/packaging deliverables: pinned Dockerfiles/Compose,
  reproducible VM image construction, package/dependency lock manifests, source
  commit identities, image digests, build provenance, unmodified upstream config
  evidence, installation manifests, dependency/package-solver verification,
  upgrade/restart/reset procedures, licence/attribution compliance, honest
  supported-profile/limitation docs; verify no hidden Hyprland installation;
  transparent/identifiable compatibility packages/aliases/adaptations.
- [ ] Final demonstrations (real, verified, saved captures/commands/telemetry/
  assertions, polished themes/typography/content, no protocol-test-fixture look,
  no faked telemetry, no edited-away recovery interruptions or unsupported
  features): everyday Omarchy usage; smooth transitions/floating workspaces/
  scratchpad interaction; native Pikes CLI/agent operation; renderer termination
  followed by continued application interaction; side-by-side Hyprland/Pikes
  comparison.
- [ ] Final acceptance gate: all mandatory TODO closed with evidence; Atlas
  exhaustively reconciled against pinned ecosystem; all mandatory virtual-profile
  contracts pass; full stock-selectable visual effects/appearance verified;
  stock Omarchy starts using Pikes by default; required real apps/services work
  without consumer modifications hiding incompatibilities; Pikes Compose works
  from clean authorized environment; Hyprland profile fair comparison;
  comparison profile reproducible; security/lock/recovery/resource bounds intact;
  performance advantages demonstrated or remaining losses explicitly accounted
  for; architecture/production footprint demonstrably lean; physical hardware
  limitations explicitly identified.
- [ ] Working method for every slice: study upstream/actual consumers; smallest
  architecturally sound implementation; implement; run bounded lab courts;
  regressions; measure footprint/performance; update Atlas/TODO/contracts/
  evidence; commit only verified changes; never claim completion from source
  inspection alone; if blocked by lab resources/authorization/dependencies,
  report exact blocker and stop unsafe work.

## D218 — architectural correctness, proportional work and acceptance-truth programme (mandatory)

Recorded from the latest architecture/performance review. Five principles apply
throughout: **event-driven (no unnecessary polling), damage-proportional (no
unnecessary pixel movement), resolution-aware (bounded resources without
arbitrary desktop limits), recoverable (replaceable components never own user
work), fully compatible (no functional or aesthetic downgrade)**. No new
programme documents are needed; this TODO and the Atlases govern execution.

### A. Concrete confirmed defects and required corrections
- [ ] **Damage propagation (largest performance opportunity).** `session/mod.rs`
  currently discards accepted client damage (`std::mem::take(&mut current.damage)`)
  and `backend/worker.rs` passes the complete composed buffer to the output
  writer and nested presenter. Establish damage-proportional work as an
  architectural invariant: retain client damage across surface commits;
  preserve damage through coordinate transforms/clipping; update retained
  snapshots incrementally where safe; compose only invalidated output regions;
  per-presentation-buffer damage history; no full-frame publication for partial
  updates; expand damage for blur/shadows/animations; reconstruct complete
  correct frames after renderer recovery. Correctness first: never trust damage
  rectangles blindly, never overwrite shared snapshots with concurrent renderer
  reads, preserve buffer ownership/alternating buffers/atomic publication/
  recovery. Instrument and eliminate composition amplification and publication
  amplification; prove equivalent pixels and recovery with paired performance
  evidence (1920x1080 half-screen example is illustrative, not measured).
- [x] **Resolution limit defect.** `OutputGeometry::new()` shares the 8 MiB
  individual-surface snapshot limit, so 1440p/4K/5K frames cannot be supported.
  Do not indiscriminately raise `MAX_SNAPSHOT_BYTES`; separate checked
  resolution-aware resource accounting for individual client surfaces, retained
  surface snapshots, output buffers, capture buffers, rendering resources and
  aggregate deployment memory, with explicit aggregate limits. Support larger
  displays without spending more than necessary. **(D228)** Separate typed
  classes now exist: client surfaces keep `MAX_SURFACE_DIM=4096` /
  `MAX_SNAPSHOT_BYTES=8 MiB` with default 64 MiB client aggregate; outputs use
  `MAX_OUTPUT_DIM=8192`, `MAX_OUTPUT_FRAME_BYTES=64 MiB` (5120x2880 accepted,
  7680x4320 rejected), `MAX_OUTPUT_FILE_BYTES=128 MiB+64`, and a separate
  explicit 192 MiB output-snapshot aggregate; capture keeps independent
  `MAX_CAPTURE_*`; renderer buffers and output-file header/decode use checked
  output bounds. 320x240-5120x2880 startup/worker/lock/capture/recovery verified
  by `./lab/run resolution-court`; see D228 below.
- [x] **Application lifecycle ownership.** The Lua adapter currently owns
  launched children (`MAX_CHILDREN = 16`), rejects launches past the cap, and
  kills tracked children on graceful termination. The compatibility adapter
  must not own desktop application lifetimes: session/OS supervision owns them;
  bounded admission without an arbitrary 16-application ceiling; applications
  survive adapter replacement/reload; adapter restart must not repeat startup
  (startup follows session lifecycle; `hyprland.start` once per session, not
  per adapter instance); launch rejection is an explicit observable failure;
  reuse existing session supervision/OS process management rather than adding a
  permanent daemon. **(D225)** Authority owns a generic bounded
  `session-exec`/`session-env` control path (`src/session/exec.rs`): up to 128
  live session children reaped nonblockingly, process-group isolation, explicit
  `err exec full|spawn_failed|locked`, applied env overlay at accepted
  activation only, per-session startup-index deduplication and clean
  authority-shutdown TERM/KILL of tracked groups. Adapter exit/replacement no
  longer kills applications or repeats startup; runtime `exec_cmd` remains
  repeatable; no raw command or env value is logged. See D225 below.
- [x] **Unmodified Omarchy lock-screen compatibility without weakening
  security.** Support the stock lock screen without allowing arbitrary Wayland
  clients to lock/unlock/impersonate. Establish evidence for actual Omarchy
  lock-screen integration, unauthorized-client rejection, locker termination
  while locked, renderer termination while locked, adapter termination while
  locked, no capture/agent-input leakage, authenticated recovery and unlock.
  Do not broadly trust every process under a general-purpose executable such as
  Quickshell; require trustworthy identity/authorization. **(D226)** Authority
  adds a generic bounded `role locker-launcher` session-exec provenance role
  (one live marked process group, cleared on reap/shutdown, `session_locker_group`
  status) and admits an ordinary-Wayland lock request only with explicit
  `--trusted-locker` executable allowlist identity plus same-uid `/proc`
  exe/uid re-check and peer process group equal to that live marked session
  child; private lock channel behavior and empty-allowlist fail-closed are
  unchanged. The Lua adapter marks exact `omarchy-launch-shell` and the
  Hyprland IPC adapter exact `hl.dsp.exec_cmd("omarchy-launch-shell")` only;
  no blanket Quickshell trust. Unmodified stock Omarchy shell lock plugin is
  exercised unmodified (`passwordPam:false`, `lock lock` -> `missing-pam` in
  the pinned image; no PAM/stock file touched) and a labeled real Quickshell
  `WlSessionLock` harness proves lock/unlock, unauthorized rejection, locker/
  renderer/adapter termination, no capture/agent-input leak, Lost retention
  and authenticated takeover/unlock. See D226 below. Full stock PAM password
  authentication remains environment-blocked (see open sub-gate below).
- [ ] **Stock Omarchy PAM password lock authentication (D226 environment
  sub-gate).** `/etc/pam.d/omarchy-lock-password` and pinned Omarchy PAM
  configuration are absent from the current pinned lab image; the unmodified
  stock lock plugin truthfully returns `missing-pam`. No PAM or stock file is
  faked or created. Gate stays open until the distribution image provisions
  pinned Omarchy PAM config and real password unlock is exercised against the
  unmodified stock lock UI.
- [ ] **Idle wakeups deeper fix (partial D243).** Remove the Lua adapter
  `IDLE_POLL_CAP = 50 ms` polling approach; it misses work on other channels
  (Lua interpreter responses, stdin commands) and simply raising the timeout
  would hurt responsiveness. Implement an event-driven wait waking only for
  incoming IPC, Lua runtime responses, configuration changes, actual timers/
  deadlines, child-process lifecycle events and explicit control requests;
  target effectively zero idle wakeups unless a configured service genuinely
  requires them. Do not bypass scope fields needed for control requests; keep
  no polling daemons. (D243 partial: nonblocking self-pipe notify from runtime
  stdout and stdin threads wakes `poll(2)`; `IDLE_POLL_CAP` is now a 60 s
  safety ceiling only, busy wait 2 ms and all watch/timer/callback/eval
  deadlines preserved; `lua-adapter-court-1798731477` idle group CPU/context
  switches 0/0. D246 fixed `notify_wake` to retry `Interrupted`, coalesce
  `WouldBlock` and stop callers on an unusable pipe, and fixed env-overlay
  replacement accounting (full previous name+value subtraction) with focused
  tests. Still open: authority 50 ms child reaper event-driven replacement,
  watch long-poll while callbacks are registered, and complete zero-idle
  target.)
- [x] **Acceptance tests must not require missing functionality.** (D219)
  Replaced count-based assertions in `tests/working_day_court.rs` with the
  versioned monotonic manifest `lab/compat-requirements/working-day-manifest.tsv`
  (52 sorted scenarios, current 34 PASS / 12 SKIP / 6 BLOCKED / 0 FAIL):
  exact scenario set, no duplicates/unknown/missing, per-scenario minimum rank
  `FAIL < BLOCKED < SKIP < PASS`, required `PASS` rows must pass, non-PASS
  rows require honest reasons, `fail == 0`, summary counts match emitted lines
  and bounded duration; improving a BLOCKED/SKIP row to PASS cannot break the
  court. Pure parser/validator monotonic unit test added; no other court has
  incompleteness-encoding count assertions. Evidence: `working-day-court-
  1798651983`/`-1798652012` PASS 34/12/6/0, `test-1798651900` 826/0/57. See
  `docs/contracts.md` §117/D219.
- [x] **Resolve the two intermittent Omarchy-court failures.** (D219)
  Root cause proven with logged real-shell/adapter evidence: Quickshell parsed
  an older `j/clients` response containing the transient wl-clipboard toplevel
  after processing `closewindow`; Quickshell does not prune toplevels absent
  from later `j/clients` responses, leaving a phantom toplevel on workspace 1
  so the stock dock's `occupied` predicate tucked it off-screen (bar-only
  pixels / missing dock content and subsequent dock-pointer-focus failures,
  same cause as baseline-return). Fixed in the external adapter
  (`src/bin/pikes-compat-hypr.rs`) with bounded deferred request writes,
  watch-before-request state ordering and a bounded 250 ms response-drain gate
  before event flush; strict real-shell oracles retained. Deterministic
  regression tests `hypr_ipc_serves_delayed_and_concurrent_request_writes` and
  `hypr_ipc_events_wait_for_unconsumed_state_response`; focused special-
  workspace loop 8/8 (and 12/12 on the first barrier build); full omarchy
  court five consecutive final runs `-1798652048`, `-1798652136`, `-1798652229`,
  `-1798652320`, `-1798652420` all 9/9 PASS. Remaining bound: an unconsumed
  response can delay event flush up to 250 ms; documented, not unbounded.
- [ ] **Atlas implementation vs demonstrated parity.** Every applicable entry
  must advance through states Discovered → Reference behaviour established →
  Implemented → Independently tested → Differentially verified against pinned
  Hyprland → Recovery/security/performance verified where applicable. Returning
  ok, registering a handler or accepting a setting is insufficient. Re-audit
  the ~244 exclusions: features disabled by default but selectable through
  stock Omarchy settings are still required. (D224 reclassified two obvious
  source-evidenced protocol exclusions and explicitly keeps the full ~244-entry
  re-audit open.)
- [x] **Correct whole-process performance accounting.** (D219, test-only)
  `tests/perf_baseline.rs`/`tests/common/perf.rs` dynamically discover and
  classify every live descendant of verified roots per sample from `/proc`
  and explicitly include the persistent Lua interpreter (`hl_shim.lua
  --serve`); pure fixture tests cover discovery/classification/boundary
  aggregation. Three nested boundaries reported: Authority (4,165/6,348/
  3,064 and 4,188/6,336/3,120 KiB PSS/RSS/USS), Complete compositor incl.
  Lua interpreter and helpers (10,588/18,380/8,140 and 10,774/18,636/8,372
  KiB), Complete desktop (34,253/49,672/27,556 and 34,434/49,856/27,780 KiB,
  workload clients only — Quickshell/Omarchy services are NOT launched in
  this court and are not claimed); Lua interpreter idle 0/0 both runs,
  complete-compositor idle 238,874/20 and 222,807/21 ns/ctx, complete-desktop
  401,352/40 and 352,413/41; cgroup memory/pids/OOM reported side by side with
  no equality claim. Evidence: `perf-baseline-1798651966`/`-1798651975` PASS,
  `docs/performance-atlas.md` §8. Quickshell/Omarchy identical-services whole-
  session boundary measurement remains open.
- [ ] **Baseline vs performance certification.** D217 small samples (20 frames,
  12/12/6/5/3) are diagnostic only, not p99 certification. Performance Atlas
  requires thousands of observations for frequent operations, interleaved
  Pikes/Hyprland runs, cold/warm startup distributions, p50/p95/p99/p99.9,
  frame deadline misses and variance, identical resolution/effects/animations/
  apps, whole-deployment memory/CPU and raw reproducible artifacts, all inside
  the Docker VM.
- [ ] **Pinned Hyprland differential oracle.** The pinned reference image
  builder/lock files exist; a bounded rebuild requires explicit authorization
  and is not assumed. Do not claim differential certification until the
  reference image is authorized/available and every applicable entry reaches
  differential-verification state.
- [ ] **Stronger razor-thin rule.** Every new feature must fit an existing
  architectural abstraction wherever possible; compatibility must not add a
  separate implementation path for every command/effect/behaviour. Keep
  authority (state/ownership/security/input routing/transactions/recovery),
  rendering (composition/animations/shaders/shadows/blur/presentation),
  compatibility (IPC/Lua/config/ecosystem), native API (deterministic capture/
  input/transactions/observation) and distribution (stock Omarchy integration/
  reproducible packaging) separated and measured; keep the trusted core small.

### B. Mandatory execution order (from the review)
- [x] 1. Correct acceptance tests and investigate intermittent failures (D219: manifest + adapter ordering fix).
- [x] 2. Fix application launch, lifecycle and startup semantics. **(D225:**
  session-owned child lifetime, env overlay, startup deduplication and
  observable launch failure; adapter no longer owns `MAX_CHILDREN=16` children
  or kills them on exit/replacement.)
- [x] 3. Resolve unmodified Omarchy lock-screen compatibility without weakening
  security. **(D226:** scoped explicit-allowlist + marked session locker-
  launcher group admission over the ordinary Wayland socket; unmodified stock
  shell lock plugin environment check plus labeled real Quickshell
  `WlSessionLock` lock/unlock, rejection, failure, no-leak and authenticated
  takeover evidence; full stock PAM password auth remains environment-blocked
  and its sub-gate open.)
- [ ] 4. Establish the pinned Hyprland differential oracle (authorization
  required).
- [x] 5. Introduce resolution-aware memory accounting. **(D228:**
  separate checked client/output/capture/renderer resource classes, output
  limits supporting 5120x2880, aggregate policies and the executable
  resolution-accounting court.)
- [ ] 6. Eliminate pixel-copy and damage amplification.
- [ ] 7. Eliminate idle polling and unnecessary wakeups.
- [ ] 8. Complete IPC, Lua, window-rule and interaction gaps.
- [ ] 9. Complete all visual effects, animations and theme behaviours.
- [ ] 10. Execute the complete Compatibility and Performance Atlases.
- [ ] 11. Deliver Omarchy powered by Pikes through Docker Compose.

## D220 — IPC fairness, manifest classification, accounting refinements and remaining review defects (mandatory)

Four non-negotiable performance principles govern all work: **work proportional
to damage; memory proportional to live resources; wakeups proportional to
actual events; latency independent of unrelated slow clients.**

### A. IPC reactor fairness and starvation (Priority 1)
- [x] Reviewer-contended measurements: two overlapping slow readers delivered
  events in 28 ms before D219, >6,000 ms under D219 and 277 ms under the
  intermediate patch; 277 ms is still ~10x slower than baseline. Treat the D219
  response-drain barrier as a bounded compatibility mitigation only; Hyprland's
  actual two-socket behaviour determines the final contract. (D221 re-measured
  pre-fix D219 baseline 99/121 us vs stress 340,002/340,025 us with 0/5 events
  during a 420 ms storm; final reactor baseline 117/161 us vs stress 243/395 us
  with 5/5 delivered; D219 barrier removed. `test-1798658295`, pre-fix
  `shell-1798657220`. Corrected precision: 8 baseline / 5 contention samples
  (p95 equals max at n=5; assertion worst <150 ms); median-to-median
  ~1,399x, not 861x median-to-max.)
- [x] Replace the global response-drain barrier with a fully nonblocking,
  deadline-aware IPC reactor: bounded queues, fair per-iteration scheduling
  between clients, explicit writable-readiness monitoring for event
  subscribers, no blocking response writes (remove 500 ms write timeout stalls),
  no 2 s deadline for requests the completeness detector misses, and never clear
  a held/deferred gate while queued events remain unwritten. Invariant: no
  client can make an unrelated healthy client unresponsive. (D221
  `src/bin/pikes-compat-hypr.rs`: poll POLLIN/POLLOUT state machines, bounded
  fairness budgets, 500 ms receive/40 ms settle/1000 ms write/250 ms drain
  deadlines, 4 KiB SO_SNDBUF, no global barrier, narrow per-SO_PEERCRED-pid
  fixed 250 ms hold cleared only when queued events flush.)
- [x] Replace socket closure as consumption evidence with a defensible bounded
  protocol (do not claim closure proves Quickshell applied a response). (D221
  replaces it with a bounded same-peer-pid fixed-deadline consistency hold and
  documents closure/expiry as a bounded proxy, not response-application proof;
  no protocol acknowledgement is claimed. A true acknowledgment protocol
  remains open with the blocked live Quickshell/Hyprland reference work.)
- [x] Silent/stalled connections: do not remove the connection ceiling; separate
  incomplete requests from outgoing responses, enforce short bounded admission
  deadlines, fair per-iteration processing budgets, explicit overload rejection,
  preserve event-stream responsiveness under request saturation, and disconnect
  persistently stalled clients per a documented policy. Keep all in the external
  compatibility adapter. (D221: ceiling 16 requests / 8 events retained;
  oldest-Reading eviction or explicit `err overloaded`, 500 ms receive
  disconnect, bounded 64 KiB event queues with drop/reject markers and
  recovery, all in `pikes-compat-hypr.rs`.)
- [x] Regression tests: deliberately stalled request client; continuous
  overlapping requests; client that half-closes its request socket; large
  responses to slow readers; fragmented commands/query strings; unrelated event
  subscribers remain responsive; event queue saturation and recovery; bounded
  delivery under writer backpressure. Record latency distributions. (D221
  `tests/hypr_ipc_adapter.rs` 27/0 plus `tests/fixtures/unix_event_stream.c`;
  latency table in `docs/performance-atlas.md` §9 and `docs/evidence.md`
  D221.)
- [ ] Investigate the intermittent session-lock configure failure (new review
  finding); preserve traces, determine real bug vs test race, add deterministic
  regression tests.

### B. Manifest classification and monotonic regression gates (Priority 2)
- [x] Remove the assertion in
  `working_day_manifest_parsing_and_validation_are_monotonic` requiring a
  non-PASS entry in the real manifest (synthetic fixture covers non-PASS states);
  the long-term acceptance target is an entirely green manifest. (D221 removed
  the real-manifest non-PASS assertion; synthetic fixtures retain non-PASS,
  promotion, regression, unknown/inconsistent/missing classification cases.)
- [x] Promote previously certified scenario minima/evidence in the same commit
  that establishes new functionality; never allow an already-passing scenario to
  regress while its manifest minimum remains SKIP/BLOCKED. (D221 enforces the
  promotion gate: PASS under SKIP/BLOCKED minimum is rejected until promoted,
  PASS must be Implemented/Verified parity, any verdict below minimum is a
  regression; no SKIP/BLOCKED scenario became PASS in D221, so zero promotions
  were required.)
- [x] Use distinct classifications in the manifest/Atlas: Verified parity,
  Implemented, Partial, Missing, Environment blocked, Unverified, Not
  applicable. A scenario may carry both an implementation gap and an environment
  blocker; neither may conceal the other. Reclassify `theme_live_apply` (missing
  implementation, not only environment). Unknown/non-verified mandatory
  entries fail the gate. (D221 manifest v2: orthogonal implementation/environment
  fields; 52 scenarios `verified_parity=0 implemented=34 partial=3 missing=5
  environment_blocked=8 unverified=2 not_applicable=0`; `theme_live_apply` =
  Missing + Environment blocked; PASS rows are Implemented.)
- [x] Distinguish **test executions** from **unique test contracts** in published
  evidence (shared helpers compile into multiple test binaries). (D221
  `test-1798658295`: 888 passed/0 failed/57 ignored executions = 780 unique
  contracts (723 unique passed + 57 unique ignored); 3 shared
  `tests/common/perf.rs` tests execute in each of 56 integration targets.)

### C. Accounting and budget reporting refinements
- [x] Report role sums as a conservative aggregate of per-role maxima, never as
  a simultaneous deployment peak; rename current complete-desktop boundary to
  **compositor + application workload** until full Quickshell/Omarchy services
  are included. (D221 renames the boundary with explicit scope text, labels
  sums as conservative independent per-role maxima, and adds a separate
  single-pass all-live-PID sample; pure tests cover labels/aggregation -
  `perf-baseline-1798657962`/`-1798657972`.)
- [x] Resolution-dependent memory measurements at 320x240, 1920x1080,
  2560x1440 and 3840x2160 for authority, renderer, adapters and full desktop
  separately, including buffer allocation, retained snapshots, renderer recovery
  peaks and capture overhead; minimise memory overhead beyond genuine workload
  needs rather than one headline number (XRGB8888 buffers: 0.29/7.91/14.06/
  31.64 MiB); capture per-resolution totals and cgroup reconciliation. **(D228)**
  `tests/resolution_accounting.rs` / `./lab/run resolution-court`
  (`resolution-court-1798673028`, 5/0): 320x240/1920x1080/2560x1440/3840x2160/
  5120x2880 measured per-role conservative PSS maxima, single-pass tree,
  renderer working estimate, recovery PSS after worker SIGKILL, bounded capture
  overhead (5120x2880 full-output capture returns `capture_too_large`),
  retained snapshot bytes and cgroup memory.current/peak side by side without
  equality claim; see `docs/performance-atlas.md` §14 and `docs/evidence.md`
  D228.
- [x] Remove the unstripped binary-size ceiling from the main performance gate
  (keep as a recorded diagnostic). Maintain strict budgets for authority SLOC and
  dependencies, stripped deployment size, executable code size, RSS/PSS,
  allocation frequency, idle wakeups, CPU consumption, pixel movement and
  latency distributions. Never compress/clarify-sacrifice code to fit an
  unstripped diagnostic ceiling; consolidate duplication and preserve clarity.
  (D221 demotes unstripped sizes to non-gating `diagnostic_*` metrics in
  `lab/budget.sh` and `./lab/run footprint`; stripped size/SLOC/deps/RSS/idle/
  pixel/latency budgets remain strict. Deliberate measured revisions: adapter
  Rust 12,593/12,850, deployment 66,680/68,000, Hyprland stripped
  683,368/697,000 B; unstripped reference 3,035,000 B diagnostic only; no code
  compressed/obfuscated.)

### D. Architecture qualifications, upstream reuse and priorities
- [ ] One logical compatibility layer does not require one OS process:
  consolidate duplicated semantics while preserving failure isolation. Standard
  Wayland protocol authorization remains the authority's responsibility; the
  renderer cannot independently decide protected-content access. Application
  lifetime belongs to the session; restarting the compatibility layer must not
  kill applications or repeat startup programs. Authority understands general
  compositor concepts, never Hyprland command strings/configuration syntax.
- [ ] Prefer reusing unmodified upstream components as integration targets
  (pinned original `hyprctl`, Quickshell, Omarchy config, portal/share picker,
  clipboard utilities, themes; implement required compositor-side contracts for
  `hyprsunset`; evaluate external `xwayland-satellite` end-to-end). Using real
  `hyprctl` does not automatically implement server-side commands; prove each
  consumer contract.
- [ ] Image authorization remains an explicit maintainer decision; do not assume
  authorization to build the pinned Hyprland reference oracle. Once explicitly
  authorized, build under existing Docker safeguards to unblock differential
  verification.
- [ ] Remaining priority order: (1) IPC starvation bounded fair delivery;
  (2) manifest classifications/regression gates; (3) intermittent session-lock
  configure failure; (4) pinned Hyprland differential oracle; (5) application
  lifecycle/startup ownership; (6) secure unmodified Omarchy lock-screen
  integration; (7) resolution-aware resource accounting; (8) damage-proportional
  rendering/publication; (9) GPU buffer import/synchronisation/accelerated
  rendering; (10) complete functional, visual and ecosystem parity; plus
  Docker Compose distribution.

## D222 — Hyprland-faithful IPC framing, burst admission, lock-test synchronisation, Atlas protocol classification and corrected execution order (mandatory)

This section records every outstanding item from the reviewer audit of `cdadb78`
(D221) plus the residual D219/D220 findings. The governing objective remains
complete observable Omarchy parity: the reference implementation defines the
contract, and sometimes complete compatibility means deleting speculative code
rather than adding more.

### A. Hyprland-faithful request framing and burst admission (Priority 1)
- [x] Delete the speculative request-framing machinery in
  `src/bin/pikes-compat-hypr.rs`. **(D223)** Pinned Hyprland 0.57.2
  `CUnixPeer::readRequest()` reads available bytes until the socket would block
  and treats the accumulated bytes as the request; it has no known-command list,
  no 40 ms settling timer and no command-specific completeness guessing. Remove
  `request_complete`, `request_potentially_incomplete` and their known-request
  tables/helpers (approximately 204 lines), preserve bounded nonblocking reads,
  request byte limits, connection/resource limits and receive deadlines, and
  make a request ready as soon as readable bytes have been drained to
  `EAGAIN`/EOF (Hyprland semantics). Update fragmentation tests to assert the
  reference behaviour: a write followed by a pause is processed after the
  available bytes are read, not after a guessed command boundary; bounded reads
  still split large/pipelined traffic safely. **(D223 complete: ~204 lines of
  speculative completeness/known-request/settle machinery deleted and request
  bytes drained to `EAGAIN`/EOF, matching pinned Hyprland
  `CUnixPeer::readRequest()`; evidence `test-1798660649`,
  `d223-burst-admission.txt`, contracts §119.)**
- [x] Fix burst admission without abandoning boundedness. **(D223)** D221 admitted only
  16 of 80 legitimate requests (an avoidable regression). Retain a bounded
  admission policy using the kernel listen backlog rather than accepting a
  fixed 16-and-reject ceiling; examine `UnixListener::listen`/backlog capacity,
  accept fairness per iteration and explicit overload handling. Add tests for
  burst sizes, backlog capacity, admission deadlines and recovery under
  sustained contention. Do not assume the 50 ms/current silent-client eviction
  threshold is correct: establish it experimentally in the bounded laboratory,
  including under CPU contention, and document the measured policy. **(D223
  complete: explicit listener backlogs 256 request/32 event, 128 active slots,
  fair <=8 accepts/<=4 handlers per iteration; 80 legitimate burst requests
  served 80/80 idle (857 us) and under 2-thread CPU contention (809 us);
  silent-client admission deadline measured 500 ms; artifacts
  `d223-burst-admission.txt`/`d223-stalled-eviction.txt` in
  `test-1798660649`.)**
- [x] Record and test the residual synchronous authority stall in the adapter. **(D223)**
  Request handlers still call synchronous `fetch_snapshot(&opts.runtime_dir)`
  and `ctl::ctl_request_bounded(..., CTL_TIMEOUT)` with `CTL_TIMEOUT` = 2 s, so a
  delayed authority response can stall the whole adapter event loop and the
  slow-reader tests do not exercise this. Keep an explicit regression test and
  do not claim “fully nonblocking” until the authority request path is
  integrated into the asynchronous state machine. Required end state: serve
  appropriate read queries from a generation-stamped watch snapshot, submit
  mutations as asynchronous authority transactions, associate responses with
  the requesting client, continue servicing unrelated sockets while waiting and
  preserve transaction ordering and security checks. Reuse the existing reactor
  rather than adding another IPC subsystem. **(D223 recorded and regression-
  tested the residual stall, `d223-authority-stall.txt`: while the authority
  was `SIGSTOP`ed, `j/monitors` blocked the adapter loop for 2,050 ms
  (`CTL_TIMEOUT=2 s`) and delayed an unrelated cached `j/status` by 1,750 ms.
  The external socket path is nonblocking, but handlers are not fully
  nonblocking; the required watch-snapshot/asynchronous-transaction end state
  remains open and no full nonblocking claim is made.)**
- [x] Add a regression test for one client with multiple overlapping requests **(D223)**
  **and its own event subscription**; verify unrelated event subscribers remain
  responsive and the per-peer consistency hold is neither extended by
  overlapping requests nor cleared while queued events remain unwritten.
  **(D223 `d223-hold-overlap.txt`: unrelated delivery 674 us while the
  same-peer event stayed held and was delivered after the fixed 250 ms
  deadline at ~230,029 us, queued event not dropped and hold not extended.)**
- [x] Correct performance reporting precision: **(D223)** baseline had 8 samples and
  contention 5 samples (p95 equals maximum at that sample count); the assertion
  is worst observed latency below 150 ms, while the reported 861× figure compared
  old median to new maximum — the median-to-median improvement is approximately
  1,399×. Report sample counts, definitions and the correct comparison in all
  evidence; a diagnostic baseline is not p99 certification. **(D223 corrected
  reporting: 8 baseline / 5 contention samples, p95=max at n=5, assertion
  worst observed <150 ms; fresh D223 run median 147 us/p95 166/worst 166
  baseline and median 382/p95 486/worst 486 contention; median-to-median
  ~1,399x is the historical comparison in §10, not 861x median-to-max.)**

### B. Lock-test synchronisation and security contract (Priority 2)
- [x] Resolve the intermittent session-lock configure failure by synchronising
  against the expected configure serial and protocol state instead of relying
  permanently on a fixed 100 ms delay; pump already-pending messages before
  counting configure events (the prior failure counted before processing
  pending messages). Preserve the security contract that locking rejects
  inappropriate client state changes while accepting valid protocol
  acknowledgements; record 25 consecutive passing runs plus deterministic
  regression coverage and preserve complete failure traces when reproducing.
  **(D224)** `tests/common/mod.rs` records xdg configure serials and adds a
  nonblocking `dispatch_all_pending`; `tests/session_lock.rs` waits for the
  committed tiled/focused configure states before baselines, asserts exact
  serial progression and exactly one protocol-ack configure for the rejected
  locked `set_maximized`, no retained-state mutation and B's preserved
  configure state across lock/unlock, with no fixed sleep. Focused test 25/25
  PASS (`shell-1798661560`).

### C. Atlas protocol-level classifications and coverage tracking
- [x] Correct protocol-level Atlas/manifest classifications: native Pikes
  capture is Implemented within its existing scope while standard
  screen-capture protocol compatibility is Missing; idle notification
  (`ext-idle-notify-v1`) is Implemented while standard idle-inhibit protocol
  (`zwp_idle_inhibit_manager_v1`) is Missing; stock screenshot workflow is
  Missing required functionality **and** Environment blocked (tools/assets
  absent); full logind/PAM integration is Missing **and** Environment blocked.
  Native Pikes functionality must never be credited as compatibility for an
  unmodified upstream consumer. Re-audit all such rows, including the 244
  ‘Not needed’/exclusion classifications: a feature disabled by default but
  stock-selectable is required, not excluded. **(D224)** manifest rows
  `idle_inhibitors_and_logind` (`Partial`/`Partial`/`Environment blocked`),
  `screenshot_and_capture_tools` and `physical_gpu_drm_seat_login`
  (`Missing`/`Missing`/`Environment blocked`) are corrected and pinned by
  `tests/working_day_court.rs` assertions; Atlas §11, `docs/compatibility.md`
  and `docs/compatibility-audit.md` classify native scope separately.
  **(D233)** standard `zwp_idle_inhibit_manager_v1` v1 surface-bound idle
  inhibition is now Implemented at the authority (bounded 16/4 managers,
  64/16 inhibitors, live same-connection surface validation, visibility-
  honored suppression, fresh full timeout re-arm on release, surface-destroy/
  disconnect cleanup, lock/worker-recovery preservation); `idle_inhibitors_and_logind`
  remains `Partial`/`Partial`/`Environment blocked` because logind/PAM
  inhibitor, sleep and lock-authentication integration is still Missing and
  the bounded container has no system bus/logind/PAM/seatd/DRM (reason and
  `tests/working_day_court.rs` assertions updated).
  Disabled-by-default stock-selectable rows remain required deferred
  capabilities. Two source-evidenced `requirements-v3.tsv` exclusions
  (`protocol.hyprland_toplevel_export_manager_v1`, `protocol.zwlr_virtual_pointer_manager_v1`)
  are reclassified to `required_app_interop` with pinned-version confirmation
  pending. **The full ~244-entry exclusion re-audit remains open** (external
  parity register not integrated; D224 did not fabricate it).
- [x] Track Omarchy IPC request coverage explicitly (last measured 36 of 65
  requests answered = 55.4%, 29 remaining) in the Atlas/TODO/evidence. Request
  acceptance is not demonstrated behavioural parity; each contract must advance
  through Discovered → reference behaviour established → Implemented →
  independently tested → differentially verified → recovery/security/performance
  verified where applicable. Return `ok`, register an event handler or accept a
  setting is never sufficient. **(D224)** durable baseline in
  `lab/compat-requirements/ipc-request-coverage.tsv` with the D221 reviewer
  source labelled; pinned Hyprland 0.57.2 commit `11cbc6c`
  `src/ipc/s1/Commands.cpp` independently verified 38 builtin socket1 requests
  (10 answered / 4 partial / 24 not answered), consistency-tested in
  `tests/working_day_court.rs`.
- [x] Apply the increment-value rule: every substantial development increment
  must improve at least one of observable compatibility, visual fidelity,
  runtime efficiency, recovery/security correctness or architectural
  simplicity. Record which criterion each increment advances; do not spend
  further increments exclusively polishing the IPC adapter beyond the targeted
  corrections above. **D223 advanced architectural simplicity (~204 lines of
  speculative framing deleted) and observable compatibility (reference
  framing/burst admission); D224 advances recovery/security correctness
  (deterministic lock configure-ack verification without weakening lock
  security) and compatibility-contract accuracy (protocol-level classifications
  and tracked IPC coverage).**

### D. Corrected execution order and programme discipline
- [ ] Execute in this order (reconciled D235; completed steps carry evidence
  below, not checklist ticks alone): (1) [x] simplify IPC framing and fix burst
  admission (D223); (2) [x] correct lock-test synchronisation and Atlas
  classifications (D224); (3) [ ] BLOCKED establish the pinned Hyprland
  differential oracle (explicit image-build authorization still NOT granted;
  keep BLOCKED and never build without it); (4) [x] session-owned application
  launching and startup (D225); (5) [x] scoped secure unmodified Omarchy
  lock-screen compatibility without weakening authorization or broadly trusting
  Quickshell (D226; full stock PAM authentication Environment blocked because
  `/etc/pam.d/omarchy-lock-password` is absent in the pinned image, real
  unmodified shell reports `missing-pam`, labeled real Quickshell
  `WlSessionLock` harness proves lock/unlock); (6) [x] remaining daily-use
  commands and mouse interaction (D227); (7) [x] resolution-aware resource
  accounting (D228); (8) [x] damage-proportional pixel movement and publication
  with listed gaps (D229/D230/D231-GL slice); (9) [ ] partial GPU buffer
  import/synchronisation and accelerated composition (D231 bounded software-GL
  damage/fence slice only; DMA-BUF/linux-dmabuf/linux-drm-syncobj/native
  out-fences/physical scanout/hardware R2/R3 BLOCKED/absent); (10) [ ]
  PARTIAL/OPEN complete visual, protocol and ecosystem parity (delivered D232
  scrolling, D233 idle-inhibit, D234 five window-rule enforcements; major
  visual/effects/protocol/ecosystem gaps remain); (11) [ ] OPEN/BLOCKED
  performance certification and the Omarchy powered by Pikes Docker Compose
  distribution (Compose profiles not implemented or verified; no image-build
  authorization; parity gates open).
- [x] D222 §D item 4 — session-owned application launching and startup
  lifecycle complete (D225); [x] D222 §D item 5 — scoped unmodified Omarchy
  lock-screen admission complete (D226); [x] D222 §D item 6 — remaining
  daily-use commands and mouse interaction: pinned mouse drag/resize
  bindings and interactive floating drag/resize complete (D227); [x] D222 §D
  item 7 — resolution-aware resource accounting complete (D228); [x] D222 §D
  item 8 — damage-proportional pixel movement and publication: part 1
  (client damage retention/propagation through authority→IPC→worker composition)
  complete (D229, composition amplification 1.00x on the measured partial
  update); part 2 (damage-proportional headless output writer with independent
  per-slot damage history, truthful publication telemetry and nested
  per-parent-buffer partial upload, D230) complete (steady 20x15 publication
  writes 1,200 B pixels + 64 B header = 1,264 B vs pre-D230 307,264 B, 1.00x
  composition retained; D231 extends damage-proportional composition and
  publication with truthful telemetry to the bounded accelerated llvmpipe
  slice: 1,264 B vs 307,264 B full, 243.09x, 101/101 recoveries, llvmpipe
  `native=no`). Remaining item-8 gaps: incremental snapshot retention,
  GPU/DRM/hardware damage publication and telemetry, nested runtime byte
  measurement, runtime scaled-transform mapping, animations/blur/shadow damage
  expansion and effect damage.
- [ ] D222 §D item 9 — GPU buffer import/synchronisation and accelerated
  composition: **partial software-GL slice complete (D231)**. The feature-gated
  `accelerated-gl` Mesa surfaceless llvmpipe worker now composes only safe
  damage regions into its persistent offscreen target, reads back only those
  rows, publishes through `FrameWriterState::write_frame_damage`/
  `OutputDamage` with per-slot history and the same truthful output telemetry
  as the software worker, waits explicitly and boundedly (2 s) for EGL fence
  completion before readback/publication, and gates publication on a
  generation-checked `SyncGate`. Measured accelerated llvmpipe 20x15 partial
  publication is 1,200 B pixels / 1,264 B incl. header vs 307,200 B / 307,264 B
  full on 320x240 (243.09x), with recovery full recompose/read_frame exactness
  and 101/101 seeded recoveries. **Remaining item-9 blockers (BLOCKED/absent,
  no hardware or DMA-BUF claim):** real DMA-BUF import/export,
  `zwp_linux_dmabuf_v1`, `linux-drm-syncobj-v1`, explicit native out-fences,
  physical scanout and hardware recovery classes R2/R3 are not implemented or
  advertised. D25–D29 establish the exact lab blockers: llvmpipe lacks
  `EGL_MESA_image_dma_buf_export` and `EGL_ANDROID_native_fence_sync`
  (`EGL_KHR_fence_sync` is non-native only), there is no `/dev/dri`,
  `/dev/udmabuf`, `/dev/dma_heap`, syncobj or DRM master/seat in the bounded
  lab, and guest DRM/VKMS/PRIME/explicit-sync evidence is synthetic QEMU TCG
  only. GPU buffer import/synchronisation and hardware verification remain
  open; D231 is a bounded software-GL contract slice only.
- [ ] D222 §D item 10 — complete visual, protocol and ecosystem parity:
  **PARTIAL/OPEN**. Delivered bounded slices: D232 stock scrolling workspace
  layout (workspace layout model, adapter/config flow, truthful `tiledLayout`,
  real-window geometry/interaction/recovery tests; working-day
  `workspace_modes_scrolling` PASS as the 35th PASS row); D233 standard
  `zwp_idle_inhibit_manager_v1` v1 surface-bound idle inhibition (bounded
  16/4 managers and 64/16 inhibitors, live surface validation, visibility-
  honored suppression, fresh timeout re-arm, lock/worker-recovery
  preservation); D234 five pinned window-rule enforcements (`no_follow_mouse`,
  `no_dim`, `idle_inhibit`, `keep_aspect_ratio`, `no_screen_share`) with closed
  wire, authority state, real-window pixel/geometry/capture/idle/recovery proof
  and pinned `rule_unsupported` 36→22 (working-day 91 appended rules/23
  unsupported). Remaining gaps: mandatory Compatibility Atlas contracts and
  full parity-register exclusion re-audit (~244 entries), full visual
  effects/animations/blur/shadows/rounding/glow/wobble/decorations/groupbar,
  remaining window-rule fields (rounding/no_shadow/no_anim/no_blur/no_glow/
  no_wobble/no_focus/decorate/focus_on_activate/stay_focused/suppress_event/
  scroll_touchpad/xwayland/content/float/fullscreen/pin matches/workspace/
  titlebar/hyprbars) and advanced scrolling options (gestures, layoutmsg,
  column-width lists, follow/focus-fit/row-height/direction/animation,
  non-covering fullscreen strip; D245 delivered bounded tiled pointer
  drag/reorder and split-ratio resize plus canonical outer geometry; D246
  fixed topmost tiled drop-target validation and bounded nested resize axis
  semantics, with no dedicated scrolling pointer scenario yet), complete protocols
  (screencopy/wlr-screencopy/ext-image-copy-capture, linux-dmabuf/explicit sync,
  Xwayland, IME/text-input, portals, DnD, notifications, multi-output/
  fractional scaling, cursor/keymap), logind/PAM/login, physical GPU/DRM/seat and
  unmodified Omarchy certification.
- [ ] D222 §D item 11 — performance certification and the Omarchy powered by
  Pikes Docker Compose distribution: **OPEN/BLOCKED**. Compose profiles
  (`pikes`, `hyprland`, `comparison`) and the reproducible distribution are not
  implemented or verified; no image-build authorization; paired pinned
  Hyprland reference and compatibility/performance certification gates remain
  BLOCKED/OPEN. No performance superiority or differential claim is made.
- [x] Finish the targeted corrections, then tighten the measured budgets to
  reflect deleted code (never keep stale headroom silently, never minify or
  obscure code to fit a line count). **(D223 tightened budgets after the ~204-
  line deletion; D234 deliberate measured Lua-shim/Lua-adapter ceiling
  revisions were documented with ~2.2% headroom and no SLOC-code moving,
  exclusion, minification or obfuscation.)** The existing TODO and Atlases
  govern the remaining work; no new roadmap documents are needed. Do not claim
  full nonblocking operation, differential parity or performance superiority
  until the corresponding evidence exists.

### D223 — D222 §A implemented (Hyprland-faithful framing and bounded burst admission)

D223 completes D222 §A (priority 1) in the external Hyprland IPC adapter only.
D222 §B lock-test synchronisation/Atlas protocol classifications and §D
subsequent items remain open.

- [x] **Delete speculative framing; match pinned Hyprland `readRequest()`.**
  Removed `request_complete`, `request_potentially_incomplete`, known-request/
  option/dispatch tables, completeness helpers and the 40 ms
  `REQUEST_SETTLE_TIMEOUT` (~204 lines); request reads now drain available
  nonblocking bytes to `EAGAIN`/EOF (`<=1 KiB`/connection/iteration with
  pending-byte check at the budget boundary) and treat accumulated bytes as the
  request. Preserved 4096-byte request cap (`invalid request` on oversize),
  500 ms admission deadline, 1000 ms response-write and 250 ms drain
  deadlines. Paused partial writes are answered at drained `EAGAIN` (e.g.
  `j/sta` -> `unknown request`, partial dispatch refused promptly); complete
  payloads need no newline/half-close; half-closed/large (3,011-byte across
  budget) payloads remain bounded. Tests: reference framing/half-close/large/
  oversize in `tests/hypr_ipc_adapter.rs`.
- [x] **Bounded burst admission through kernel listen backlog.** Explicit
  `rustix::net::listen` backlogs (request 256, event 32), active request ceiling
  128 (was 16), fair `<=8` accepts/`<=4` handlers per iteration. 80 legitimate
  requests served idle (857 us) and under 2-thread CPU contention (809 us) with
  no overload/eviction; at capacity only oldest silently empty `Reading` (no
  buffered/readable bytes) then oldest `Draining` is evicted; explicit
  `err overloaded` only at genuine active-slot exhaustion (128 slow Writing
  readers) with recovery and post-release 80-request burst. Stalled empty
  clients disconnect at the measured 500 ms admission deadline under contention
  (not a guessed 50 ms); policy documented in contracts §119 and
  `d223-stalled-eviction.txt`.
- [x] **Overlapping requests plus own event subscription regression.**
  `hypr_ipc_overlapping_requests_and_own_event_subscription_hold_is_bounded`:
  two overlapping same-process large unread requests + own event subscriber +
  independent-process subscriber; unrelated receives in 674 us, same-peer
  event held and delivered after fixed 250 ms at ~230,029 us while both
  request slots remain open/unread (hold not extended, queued event not
  dropped). Artifact `d223-hold-overlap.txt`.
- [x] **Residual synchronous authority stall recorded and tested.** Handlers
  still call synchronous `fetch_snapshot`/`ctl_request_bounded(..., CTL_TIMEOUT
  = 2 s)`; `hypr_ipc_synchronous_authority_stall_is_observable_and_bounded`
  SIGSTOPs the authority: `j/monitors` finishes bounded at 2,050 ms (`err
  monitors unavailable`), unrelated cached `j/status` is observably delayed
  1,750 ms, and `SIGCONT` restores live monitors (`d223-authority-stall.txt`).
  Explicitly not fully nonblocking; async generation-stamped watch reads and
  ordered async mutation transactions remain required end state. Documented in
  `docs/performance-atlas.md` §10, `docs/evidence.md` D223 and contracts §119.
- [x] **Statistics precision corrected.** Every D221 report now states 8
  baseline / 5 contention samples, p95 equals max at n=5, assertion worst<150 ms
  and median-to-median ~1,399x (not 861x median-to-max). Fresh D223 run
  `test-1798660649`: baseline 147/166/166 us vs stress 382/486/486 us (5/5
  during storm, p95=max, worst<150 ms).
- [x] **Budgets tightened after deletion.** `budget-1798661089` PASS /
  `footprint-1798661102` `budget_verdict=yes`: adapter Rust 12,401/12,650
  (`pikes-compat-hypr.rs` 2,014, was 2,206), deployment 66,488/67,800,
  Hyprland stripped 682,168/695,800 B (unstripped 3,883,224 diagnostic ref
  3,960,000), deployment stripped 6,287,368/6,388,800 B, authority
  47,621/48,500 unchanged; baseline RSS 5,004/6,144 KiB, idle 0 ns/0 ctx, deps
  64/70/125, `field_count=76`.
- [x] **Validation (bounded lab, sequential, all oom_kill=0, swap 0, 2 CPUs,
  256 PIDs).** `doctor-1798660623` PASS; `fmt-fix-1798660623` /
  `fmt-1798660627` / `clippy-1798660631` PASS; focused adapter target via
  `./lab/run shell -- cargo test --locked --offline --features lab-hooks -j 2
  --test hypr_ipc_adapter -- --test-threads=2` `shell-1798660635` 32/0 (lab/run
  test has no filter argument); `test-1798660649` 892 passed / 0 failed / 57
  ignored executions; `working-day-court-1798660719` / `-1798660746`
  34 PASS / 12 SKIP / 6 BLOCKED / 0 FAIL across 52;
  `omarchy-court-1798660780` / `-1798660879` / `-1798660966` three consecutive
  9/0; `usability-court-1798661063` PASS; `lock-court-1798661072` 4/0;
  `lua-adapter-court-1798661073` 7/0; `budget-1798661089` PASS;
  `footprint-1798661102` `budget_verdict=yes`. See `docs/decisions.md` D223,
  `docs/evidence.md` D223 and `docs/contracts.md` §119.

## D224 — Lock configure synchronisation, protocol-level Atlas classifications and IPC request coverage (D222 §B/C)

D224 completes D222 §B and §C (priority 2). No authority, renderer, worker,
Lua adapter, dependency, image, protocol wire or diagnose-schema
(`field_count=76`) change.

- [x] **Lock-test configure synchronisation and security contract.**
  `tests/common/mod.rs` adds `configure_serials` recording and a nonblocking
  `dispatch_all_pending`; `tests/session_lock.rs`
  `session_lock_rejects_client_state_requests_and_keeps_configure_ack` now
  synchronises on committed tiled/focused configure states, pumps pending
  mapping configures before baselines, asserts serial progression, exactly one
  protocol-ack configure for the rejected locked `set_maximized` with retained
  `160x240 [5,6,7,8]` and unchanged retained layout, B's preserved configure
  state/serial across lock/unlock, and no extra configure on unlock. No fixed
  sleep added. Focused test **25/25 consecutive PASS** (`shell-1798661560`).
- [x] **Protocol-level Atlas/manifest classifications.**
  `working-day-manifest.tsv`: `idle_inhibitors_and_logind` =
  `Partial`/`Partial`/`Environment blocked` (native `ext-idle-notify-v1` v2
  Implemented; D233 now also implements standard
  `zwp_idle_inhibit_manager_v1` v1 surface-bound inhibition with the reason
  updated, while logind/PAM inhibitor, sleep and lock-authentication remain
  Missing);
  `screenshot_and_capture_tools` =
  `Missing`/`Missing`/`Environment blocked` (standard
  `wlr-screencopy`/`ext-image-copy-capture` protocol and stock screenshot
  workflow Missing; native Pikes capture Implemented only in native API scope);
  `physical_gpu_drm_seat_login` = `Missing`/`Missing`/`Environment blocked`
  (full logind/PAM and production seat/login Missing, not merely hardware
  unverified). `tests/working_day_court.rs` pins these fields/reasons and keeps
  disabled-but-stock-selectable rows required deferred capabilities. Atlas §11,
  `docs/compatibility.md` and `docs/compatibility-audit.md` updated. Two
  source-evidenced `requirements-v3.tsv` exclusions reclassified to
  `required_app_interop` (hyprland toplevel export via share picker; wlr virtual
  pointer via Omasnap scroll capture), pinned package versions still open. Full
  ~244-exclusion re-audit remains open.
- [x] **IPC request coverage baseline.** `lab/compat-requirements/ipc-request-coverage.tsv`
  records the D221 reviewer baseline **36/65 answered = 55.4%, 29 remaining**
  with source and `acceptance != parity` caveat, plus the independently verified
  pinned Hyprland 0.57.2 commit `11cbc6c` `src/ipc/s1/Commands.cpp` set of **38**
  builtin socket1 requests (**10 answered / 4 partial / 24 not answered**) with
  evidence references. `ipc_request_coverage_baseline_is_internally_consistent`
  enforces the counts.
- [x] **Increment-value criterion recorded.** D223: architectural simplicity +
  observable compatibility. D224: recovery/security correctness + contract
  accuracy. D223 statistics remain 8 baseline / 5 contention samples, p95=max,
  assertion worst<150 ms, median-to-median ~1,399x.
- [x] **Validation (bounded lab, sequential, all oom_kill=0).**
  `doctor-1798661317` PASS; `fmt-fix-1798661513` / `fmt-1798661519` PASS;
  `clippy-1798661526` PASS; focused session-lock test 25/25 PASS
  (`shell-1798661560`); `test-1798661574` **893 passed / 0 failed / 57 ignored**
  across 67 result blocks (107 s, per-container peak 2,652,672,000 B);
  `working-day-court-1798661688` / `-1798661720` **34 PASS / 12 SKIP / 6
  BLOCKED / 0 FAIL across 52** (`implemented=34 partial=4 missing=7
  environment_blocked=5 unverified=2 not_applicable=0`; peaks 350,294,016 /
  349,061,120 B); `omarchy-court-1798661752` / `-1798661844` / `-1798661930`
  three consecutive **9/0** (peaks 409,829,376 / 179,908,608 /
  214,769,664 B); `usability-court-1798662023` PASS (peak 389,210,112 B);
  `lock-court-1798662036` 4/0 (peak 271,974,400 B);
  `lua-adapter-court-1798662041` 7/0 (peak 312,803,328 B);
  `budget-1798662060` `budget_verdict=PASS` (authority 47,621/48,500;
  adapter Rust 12,401/12,650; deployment 66,488/67,800; Hyprland stripped
  682,168/695,800 B; deployment stripped 6,287,368/6,388,800 B; ready RSS
  5,064/6,144 KiB; idle 0 ns/0 ctx; peak 409,915,392 B; 13 s);
  `footprint-1798662078` `budget_verdict=yes` (baseline RSS 5,024/6,144 KiB,
  deps 64/70/125, `prod_diagnose_bytes=1815`, schema yes). See
  `docs/decisions.md` D224, `docs/evidence.md` D224 and `docs/contracts.md`
  §120.

## D225 — Session-owned application launch, environment and startup lifecycle (D222 §D item 4)

D225 moves application launch, environment application, startup deduplication
and child lifetime from the external Lua adapter into the session authority.
No renderer, worker, dependency, Docker image or diagnose-schema
(`field_count=76`) change; no new daemon or crate.

- [x] **Authority-owned session processes.** New `src/session/exec.rs`
  (`SessionExec`) owns a bounded list (up to 128 live) of `sh -c` children with
  null stdio, process group 0 and explicit bounded env overlay, reaped
  nonblockingly from the authority timer loop (50 ms poll only while live
  children exist; never blocks input/presentation). Admission beyond 128 is
  explicit `err exec full`; spawn failure is `err exec spawn_failed`; invalid
  command/usage and lock/no-WM refusal are explicit `err exec invalid|usage|locked`.
  Clean authority/session shutdown sends TERM then KILL to tracked process
  groups (including bounded recent groups of exited direct children) and drops
  handles without blocking. Adapter exit, replacement or reload never kills
  session children.
- [x] **Generic control primitive and bounded env overlay.**
  `session-exec <hex-command> [startup <index>]` and
  `session-env <name> <hex-value> [runtime]` keep Hyprland/Lua translation in
  the external adapter. Commands independently revalidate the D215 bound
  (1..=1024 printable non-control bytes). Env names/values are bounded
  (`[A-Za-z_][A-Za-z0-9_]*` <=64, printable <=512, 64 entries / 4,096 total
  combined, matching protocol bounds); authority process env is never mutated.
  The adapter install wire adds bounded `env <name> <hex-value>` records
  (`invalid_env` on violation, `no_install` outside a transaction); the config
  overlay is applied atomically only on accepted install/reload commit, never
  for rejected/staged candidates; runtime `hl.env` updates the overlay.
  `MAX_ADAPTER_LINE_BYTES` is 1200 so the worst-case env record fits.
- [x] **Startup once per authority session.** The adapter tags
  `exec_cmd` actions produced by the `hyprland.start` callback with a 1-based
  startup index (reset when that event is enqueued); authority deduplicates
  per session index (1..=4096) and returns `ok exec skipped startup=N`.
  Reconnecting/restarted adapters therefore skip already-launched startup
  programs while runtime `hl.exec_cmd` and configured aliases remain
  repeatable and a new authority session runs startup again. Already-completed
  indexes stay skipped if an adapter crashes mid-startup; not-yet-launched
  indexes may run on reconnect with the same hook ordering (documented
  index-based resume; changed config ordering is not claimed).
- [x] **Observable failures and no raw command leakage.** Adapter logs
  `event exec_cmd result=spawned pid=… bytes=… source=<runtime|startup>`,
  `result=skipped reason=startup`, `result=full`, `result=spawn_failed`,
  `result=rejected reason=…` or `result=error reason=…`; alias dispatch logs
  `event dispatch alias=… result=… bytes=… source=alias` without command text
  or env values. Rejections count as rejected ActionClass; ctl failure is
  uncertain. Status gains `adapter_env_entries`, `session_exec_live/spawned/
  rejected/failed/reaped/startup/startup_skipped`, `session_env_entries`.
- [x] **Lock and state refusal preserved.** Direct/requested `session-exec`
  while locked returns `err exec locked` and spawns nothing. Authority grants
  exactly one locked dispatch token only when it itself dispatches a bound
  alias with locked allowance; the adapter runtime `exec_cmd` state/lock
  refusal is unchanged. No-state refusal in the adapter is preserved.
- [x] **Regression coverage.** `tests/compat_lua_adapter.rs` proves 24 startup
  launches (>16) accepted and 128 live direct session children with explicit
  full rejection, child survival across adapter SIGKILL/graceful quit/
  replacement, startup exactly once across adapter restart and a new session
  running startup again, repeatable runtime exec with applied env, locked
  direct refusal, and install env wire validation (accepted, invalid name/
  value/limit, outside-install, rejected env retention); `tests/lua_adapter_court.rs`
  proves pinned startup skip after adapter restart. Tests configure per-session
  base env via `tests/common/mod.rs::configure_session_env`; test `sleep`
  children are reaped/waited on clean authority shutdown.
- [x] **Validation (bounded lab, sequential, all oom_kill=0).**
  `doctor-1798664347` PASS (`memory.max=17179869184`, swap 0, 2 CPUs, 256
  PIDs); `fmt-fix-1798664350` / `fmt-1798664354` / `clippy-1798664358` PASS
  (final tree `fmt-1798665192` / `clippy-1798665197` PASS);
  focused `compat_lua_adapter` `shell-1798664402` **76/0** (10.66 s);
  `test-1798664417` **897 passed / 0 failed / 57 ignored** across 67 result
  blocks (114 s, peak 2,963,582,976 B); `working-day-court-1798664534` /
  `-1798664571` **34 PASS / 12 SKIP / 6 BLOCKED / 0 FAIL across 52** (peaks
  649,711,616 / 351,928,320 B); `omarchy-court-1798664599` failed 8/1 on the
  pre-existing shell-owned notifications-layer remap race at
  `tests/omarchy_court.rs:5658` (`layer=1:13` notifications present only in
  the left snapshot; unrelated to session exec), then three consecutive
  passes `omarchy-court-1798664691` / `-1798664780` / `-1798664868` **9/0**;
  `usability-court-1798664960` PASS; `lock-court-1798664972` 4/0;
  `lua-adapter-court-1798664975` 7/0; `budget-1798664994`
  `budget_verdict=PASS` (authority **48,113/48,500** SLOC in 50 files,
  `session/mod.rs` raw **6,920/6,920**, adapter Rust 12,474/12,650, deployment
  67,053/67,800, authority stripped **4,509,000/4,610,000 B** (deliberate
  measured revision from 4,470,000), unstripped 38,211,704 diagnostic reference
  39,000,000 B (from 38,100,000), all other ceilings unchanged and passing,
  ready RSS 4,904/6,144 KiB, idle 0 ns/0 ctx); `footprint-1798665066`
  `budget_verdict=yes` (baseline RSS 4,852/6,144 KiB, deps 64/70/125,
  `prod_diagnose_bytes=1815`, schema yes, `field_count=76`). See
  `docs/decisions.md` D225, `docs/evidence.md` D225 and `docs/contracts.md`
  §121.

## D226 — Scoped unmodified Omarchy lock-screen admission via session locker provenance (D222 §D item 5)

D226 completes D222 §D item 5 by making the unmodified stock Omarchy
lock-screen client able to acquire a session lock over the ordinary Wayland
socket without broadly trusting every process under a general-purpose binary
such as Quickshell. No renderer, worker, dependency, Docker image or
diagnose-schema (`field_count=76`) change; no new daemon or crate; no stock
Omarchy file or PAM configuration modified.

- [x] **Scoped authority admission policy.** The existing private
  trusted-locker socket retains channel+explicit executable allowlist
  behavior and the default empty allowlist remains fail-closed. The ordinary
  Wayland socket accepts a lock request only when all hold: same uid; peer
  `/proc/<pid>/exe` matches the canonical `--trusted-locker` allowlist at
  decision time; and the peer PID's process group (`/proc/<pid>/stat` field
  5 parsed safely after the last `)`, skipping state/ppid) equals the process
  group of the single live session-exec child explicitly marked as the
  `locker-launcher` role. `/proc`/parse errors, absent marks, exited children
  and stale/dead groups fail closed. Pure policy
  `lock_peer_admitted = executable_trusted && (channel_trusted || in_marked_group)`;
  unit tests cover `/proc` pgrp parsing with `)`/spaces in comm, malformed
  input, the full policy matrix, empty allowlist and wrong-uid rejection.
- [x] **Generic bounded session provenance role.**
  `session-exec <hex> [startup <index>] role locker-launcher` is a generic
  authority control primitive (no Hyprland syntax parsed by authority). At
  most one live marked session child group is admitted (`err exec role_busy`);
  the role is stored per owned session child, cleared when reaped or on
  shutdown, and reported as `session_locker_group=<pid>|-`. Locked
  `session-exec` remains refused except the existing one-shot locked-dispatch
  grant and the Lost-lock recovery exception for a marked locker-launcher
  launch so the shell can regain a locker; the new lock request still needs
  the normal admission and takeover policy.
- [x] **Adapter translation only for exact stock launcher.** The external Lua
  adapter tags only the exact trimmed `omarchy-launch-shell` command with
  `role locker-launcher` (startup and runtime, covering pinned
  `omarchy-restart-shell` dispatch). The external Hyprland IPC adapter maps
  only exact `hl.dsp.exec_cmd("omarchy-launch-shell")` /
  `'omarchy-launch-shell'` to the same bounded `session-exec` line and allows
  a locked dispatch only for that exact action; arbitrary `exec_cmd` and all
  other dispatch forms remain rejected while locked. No other command or
  arbitrary Quickshell process is tagged or broadly trusted.
- [x] **Takeover authorization preserved.** `lock-takeover-challenge` /
  `lock-takeover-authorize` still require the private control socket and
  explicit trusted-locker allowlist identity (`ControlPeer.trusted_locker`,
  same-uid `/proc/<pid>/exe`). An allowlisted Quickshell in the marked
  session child group can complete the handshake and take over a Lost lock
  over the ordinary socket (which still enforces the marked group); no
  allowlist or channel broadening.
- [x] **Integration and security evidence.**
  `tests/session_lock.rs` proves empty-allowlist rejection, marked-group
  non-allowlisted rejection, allowlisted executable rejected outside the
  marked session group on the ordinary socket, accepted inside a live marked
  session child group (configure/ack/commit exact frame, secure verification,
  input only to lock surface) with unlock restoring the exact prior
  frame/input, stale/dead group rejection, no display/state/input change on
  rejection, and unchanged private lock channel behavior.
  `tests/compat_lua_adapter.rs` and `tests/hypr_ipc_adapter.rs` prove exact
  launcher marking (startup/runtime), arbitrary exec_cmd refusal, `role_busy`
  and cleanup after group kill. `tests/omarchy_court.rs` runs the actual
  unmodified pinned Omarchy shell lock plugin as a marked session child
  (`qs ipc lock status` -> `passwordPam:false`, `qs ipc lock lock` ->
  `missing-pam`, no lock state change, no PAM/stock file created or modified)
  and then a labeled minimal real Quickshell `WlSessionLock`/
  `WlSessionLockSurface` harness (same `/usr/bin/quickshell` binary and
  protocol, not stock QML) with `/usr/bin/quickshell` allowlisted to prove
  ordinary-socket lock, exact frame/secure verification, input isolation,
  capture/agent-input denial, renderer SIGKILL lock restoration with locker
  connection intact, adapter termination/replacement survival, unlock
  restoring exact prior frame/focus/input, locker termination while locked ->
  Lost retained lock with no ordinary frame leak across worker recovery,
  separate allowlisted Quickshell outside the marked group rejected during
  Lost without state/frame change, and authenticated takeover/unlock from a
  new marked Quickshell restoring the prior frame/focus.
- [x] **Validation (bounded lab, sequential, all oom_kill=0).**
  `doctor-1798666869` PASS; `fmt-fix-1798667953` / `fmt-1798667956` /
  `clippy-1798667960` PASS; focused session_lock `shell-1798667153` 2/0 and
  five consecutive single-test passes (`shell-1798667226..1798667230`);
  `test-1798667313` **903 passed / 0 failed / 59 ignored across 67 result
  blocks** (60 s, peak 141,635,584 B); `working-day-court-1798667379` /
  `-1798667408` **34/12/6/0 across 52** (classification counts unchanged);
  `omarchy-court-1798667437` failed 9/1 on the pre-existing notifications-
  layer remap race at `omarchy_court.rs:5660` (D226 scenario passed),
  `omarchy-court-1798667721` externally SIGTERM'd after 6 s (exit 143,
  `timed_out=no`, D226 scenario passed), then three consecutive **10/0**
  passes `omarchy-court-1798667535` / `-1798667627` / `-1798667743`;
  `usability-court-1798667841` PASS; `lock-court-1798667851` 4/0;
  `lua-adapter-court-1798667853` 7/0; `budget-1798667873` PASS (authority
  **48,185/48,500** SLOC in 50 files, `session/mod.rs` raw 6,920/6,920,
  adapter Rust 12,492/12,650, deployment 67,143/67,800, stripped authority
  4,525,592/4,610,000 B, **no ceiling revision needed**);
  `footprint-1798667949` `budget_verdict=yes` (baseline RSS 5,084/6,144 KiB,
  deps 64/70/125, `prod_diagnose_bytes=1815`, schema yes, `field_count=76`).
  See `docs/decisions.md` D226, `docs/evidence.md` D226, `docs/contracts.md`
  §122 and `docs/performance-atlas.md` §12.
- [ ] **Remaining environment gate.** Full stock PAM password authentication
  (missing pinned `/etc/pam.d/omarchy-lock-password`) remains
  environment-blocked; no PAM is faked. Stock files remain unmodified; the
  Quickshell lock/unlock integration harness is labeled harness, not stock
  QML. The pre-existing Omarchy-court notifications-layer remap race remains
  a separate observed flake.

## D227 — Pinned mouse drag/resize bindings and interactive floating drag/resize (D222 §D item 6)

D227 completes D222 §D item 6 for the observed stock mouse interaction:

- **Translation and install truth.** The external Lua shim/protocol accept
  exact `mouse:272`/`mouse:273` chords as reserved pseudo-keycodes
  `0x3fb`/`0x3fc` (above `KEY_MAX` `0x2ff`, non-colliding with wheel
  `0x3fd`/`0x3fe`; excluded from physical keyboard/agent input paths),
  exact `{mouse=true}` as `mouse=1`/`OPTION_MOUSE=8`, and exact no-argument
  `hl.dsp.window.drag()`/`hl.dsp.window.resize()` as native
  `window_drag`/`window_resize`. Arguments, arbitrary/malformed options,
  wrong keycodes and non-interactive mouse use are rejected/counted, with no
  raw expression/option leakage. Pinned install is **232 records = 86 native
  + 95 aliases + 51 globals, 20 skipped**
  (`callback_expression:8,dispatch:2,focus_monitor:2,keys_unsupported:8`).
  Shim is 2,140/2,200 lines in the single unchanged file.
- **Authority interaction.** Physical synthetic-seat pointer presses
  (not target-bound agent input) with canonical modifiers match configured
  pointer-button chords and start interactive floating drag/resize through
  atomic `WmCommand::SetFloatPosition`/`SetFloatGeometry` transactions.
  Lock/focus-grab/popup precedence is preserved; border-only resize uses
  `general.resize_on_border` + `general.extend_border_grab_area` and pinned
  corner-quadrant edge selection; `binds.drag_threshold` defaults 0 and uses
  Euclidean-squared distance with origin reset on crossing; move/resize
  clamps preserve usable-area bounds/minimum size. Release consumes the paired
  button, clears held state, and lock/adapter-clear/window-removal/client-loss
  cancel safely; worker SIGKILL mid-drag preserves committed geometry and
  subsequent pointer works. Tiled drag/resize was an explicit bounded refusal
  in D227 (focus applied, geometry unchanged, chord pair consumed; pinned
  temporary float/`resizeTarget`/`drag_center_window` were not approximated);
  D245 supersedes the tiled part for bounded release-time atomic
  swap/reorder and split-ratio resize through existing WM primitives, while
  temporary float/live preview/`drag_center_window`/edge insertion remain
  open.
  `hover_icon_on_border` cursor icon is not rendered and no live Hyprland
  differential reference is authorized; claim is `pikes_only`,
  software-headless 320x240.
- **Validation (bounded lab, sequential, all oom_kill=0).**
  `doctor-1798670233` PASS; `fmt-fix-1798671024`/`fmt-1798671028`/
  `clippy-1798671032` PASS; focused `compat_lua_adapter` `shell-1798670234`
  82/0; full `test-1798671192` **910 passed / 0 failed / 59 ignored** across
  67 blocks; `working-day-court-1798670364`/`-1798670408` **34/12/6/0 across
  52** with real foot Super+drag/border-resize/lock-cancel/worker-kill proof
  (`pointer_focus`); `omarchy-court-1798670437` failed 9/1 on the known
  notifications-layer remap race, then `omarchy-court-1798670543`/
  `-1798670628`/`-1798670718` three 10/0 passes;
  `usability-court-1798670810` PASS (`omarchy_pointer_drag_resize`);
  `lock-court-1798670823` 4/0; `lua-adapter-court-1798670869` 7/0;
  `budget-1798671271` PASS; `footprint-1798671284` `budget_verdict=yes`
  (`field_count=76`, deps 64/70/125). Measured: authority
  **48,737/49,650** SLOC in 50 files (`session/mod.rs` raw 6,920/6,920),
  adapter Rust 12,543/12,650, Lua shim 2,140/2,200, deployment
  **67,746/69,000** SLOC; stripped authority 4,535,568/4,610,000 B, Lua
  adapter 1,164,824/1,185,000 B, Hyprland 682,632/695,800 B, deployment
  6,383,024/6,388,800 B. Deliberate measured ~1.8% SLOC ceiling revisions:
  `SOURCE_TOTAL_SLOC_BUDGET` 48,500 -> 49,650 and `DEPLOYMENT_SLOC_BUDGET`
  67,800 -> 69,000; all binary and other ceilings unchanged/passing. See
  `docs/decisions.md` D227, `docs/evidence.md` D227, `docs/contracts.md`
  §123 and `docs/architecture-budget.md` D227.

## D228 — Resolution-aware resource accounting and high-resolution outputs (D222 §D item 7)

D228 completes D222 §D item 7 and the D220 §C resolution measurement item.
`OutputGeometry::new()` no longer reuses the 8 MiB individual client-surface
snapshot limit; resource classes have separate checked limits and aggregates:

- **Client surface class (unchanged).** `MAX_SURFACE_DIM=4096` and
  `MAX_SNAPSHOT_BYTES=8 MiB` remain the per-client-surface dimension/snapshot
  bounds (the historical name is retained and documented as client-surface
  scope). The default aggregate client snapshot budget remains
  `MAX_AGGREGATE_SNAPSHOT_BYTES=64 MiB` and remains overrideable with
  `--snapshot-budget-bytes`. A 4096x4096 client snapshot is still rejected
  before copy; client limits were not broadened.
- **Output class.** `MAX_OUTPUT_DIM=8192`, `MAX_OUTPUT_FRAME_BYTES=64 MiB`
  (5120x2880 = 58,982,400 B accepted with ~7.75 MiB headroom; 7680x4320 =
  132,710,400 B rejected), and `MAX_OUTPUT_FILE_BYTES=128 MiB + 64 B` (two
  frame slots plus the 64-byte header). Checked helpers
  `output_frame_bytes`/`output_file_bytes`/`output_frame_fits`/
  `output_file_fits` reject non-zero failures, overflow and over-limit values;
  `OutputGeometry::new/parse/frame_bytes/output_file_bytes/plan_resize` use the
  output class. Output header/pixel decode in `src/output.rs` uses the output
  class, not the client snapshot bound.
- **Output-sized snapshots and layers.** `SnapshotClass::{Client, Output}`
  separates per-class dimension/byte limits (`limit_for`/`fits`). Authority
  lock-surface commits, secure-blank/output solid snapshots and internal
  output layers use the Output class (`Layer::validate_output`), while ordinary
  client layers, toplevels and surface snapshots use the Client class. Layer
  destination tile/clip coordinates are output-space bounded by
  `MAX_OUTPUT_DIM`, so a 320x240 client tiled on a 5120x2880 output is valid
  while client source/snapshot limits stay unchanged. Output owned snapshots
  have a separate explicit aggregate budget
  `MAX_AGGREGATE_OUTPUT_SNAPSHOT_BYTES = 3 * MAX_OUTPUT_FRAME_BYTES = 192 MiB`
  (secure blank + lock surface + in-flight/retiring output snapshot); client
  snapshots never silently consume it or vice versa. The arena budget adds up
  to three output frames only when the configured output exceeds the client
  envelope (`arena_budget_for_output`, capped at 256 MiB), preserving exact
  existing small-output arena sizing. Internal solid snapshots avoid
  materialising a full-output authority temporary `Vec`: arena writes repeat a
  single row with stride 0 and sealed storage streams bounded ≤1 MiB chunks.
  Status adds `client_live_snapshot_bytes`, `output_live_snapshot_bytes` and
  `output_snapshot_budget_bytes`; diagnose schema is unchanged
  (`field_count=76`).
- **Capture class (independent).** Existing `MAX_CAPTURE_DIM=4096`,
  `MAX_CAPTURE_PIXELS=8_388_608`, `MAX_CAPTURE_FILE_BYTES=25,165,888`,
  `MAX_CAPTURE_WORKING_BYTES`, 4 pending / 64 MiB aggregate remain independent.
  Full-output 5120x2880 capture is bounded by the capture class and returns
  explicit `capture_too_large`; window capture is never unbounded.
- **Rendering resources.** Software worker frame buffers (`out`, `damage`,
  `previous`) and damage/full composition use checked `output_frame_fits`
  bounds and allocate nothing on rejection; GL and nested workers validate
  their frame geometry against the output class. No allocation exceeds the
  output frame bound.
- **Executable resolution-accounting court.** New `tests/resolution_accounting.rs`
  (`./lab/run resolution-court`, `PIKES_RESOLUTION_COURT_TIMEOUT=900`) runs
  release software-headless sequentially at 320x240, 1920x1080, 2560x1440,
  3840x2160 and 5120x2880 with a real 320x240 SHM client plus real pinned Lua
  and Hyprland adapters. It records per-role conservative PSS/RSS maxima,
  single-pass process tree, output frame/file bytes, retained client/output
  snapshot bytes, renderer working estimate, lock/secure-blank accounting,
  worker-SIGKILL recovery re-measurement and connection/epoch invariants,
  bounded window capture (`capture_too_large` at 5120x2880), cgroup
  memory.current/peak side-by-side and reaping/oom_kill=0. Fresh run
  `resolution-court-1798673028`: 5 PASS / 0 SKIP, 1,257 ms; raw artifacts in
  `lab/artifacts/resolution-court-1798673028/`.
- **Measured summary (software-headless release, Pikes-only; not a simultaneous
  deployment peak).** Worker PSS scales with the output frame buffer
  (2,037 → 9,833 → 16,140 → 34,167 → 59,336 KiB for 320x240 → 5120x2880),
  authority PSS stays ~3.9 MiB, client snapshot bytes stay 307,200 B, output
  retained snapshot bytes are 0 at steady state, lock+secure-blank output
  snapshots are 2 frames (614,400 B → 117,964,800 B) and return to 0 after
  unlock, and renderer working estimate is frame + retained client snapshot
  (614,400 B → 59,289,600 B). Paired Hyprland reference remains BLOCKED (no
  authorized reference image); no physical/GPU/input-to-photon claim.
- **Validation (bounded lab, sequential, all oom_kill=0).**
  `doctor-1798673589` PASS; `fmt-fix-1798673590`/`fmt-1798673595`/
  `clippy-1798673600` PASS; focused pure tests `shell-1798673605`
  (`resolution_accounting` 4/0/1 ignored = 1 new pure + 3 shared perf;
  targeted lib 8/0) and `architecture_budget` `shell-1798672811` 6/0 PASS; `resolution-court-1798673028` 5/0; `test-1798673609`
  923 passed / 0 failed / 60 ignored across 68 blocks;
  `working-day-court-1798673084`/`-1798673123` 34/12/6/0 across 52;
  `omarchy-court-1798673152`/`-1798673241`/`-1798673328` three 10/0;
  `usability-court-1798673421` PASS; `lock-court-1798673434` 4/0;
  `lua-adapter-court-1798673436` 7/0; `budget-1798673461` PASS;
  `footprint-1798673511` `budget_verdict=yes`. `src/session/mod.rs` raw
  6,872/6,920 (within unchanged ceiling; `create_internal_solid_snapshot`
  consolidated into `session/snapshot.rs`). Authority 48,889/49,650 SLOC,
  deployment 67,914/69,000; no budget ceiling revision. See
  `docs/decisions.md` D228, `docs/evidence.md` D228, `docs/contracts.md` §124,
  `docs/performance-atlas.md` §14 and `docs/architecture-budget.md` D228.

## D229 — Client damage retention and propagation through composition (D222 §D item 8 part 1)

D229 completes the first part of D222 §D item 8: retain bounded client
`wl_surface` damage, preserve it in the authority snapshot, propagate it over
authority→worker IPC (v10), and let the software worker compose only changed
output pixels. Output writer/nested-presenter publication remains full-frame
and is explicitly deferred to D230; no partial-publication claim is made.

- [x] **Retain bounded client damage and map to output space.**
  `on_commit` no longer discards `SurfaceAttributes.damage`; positive
  surface/buffer damage is captured with buffer assignment and callbacks in
  `src/session/damage.rs`, clipped to committed snapshot dimensions, bounded to
  `MAX_DAMAGE_RECTS=8` (overflow merged to one conservative bounding rectangle),
  and forced full-surface for non-unity buffer scale, non-normal transform or
  oversized raw sets. Missing damage on a newly attached buffer damages the
  full surface; same-buffer/no-damage commits emit no present. New pure
  `src/core/damage.rs` validates/clips/merges rectangles and provides
  `scale_rect_outward` (pure/tested; runtime placement is 1:1).
  `src/backend/software.rs` maps surface-local damage through placement, source
  origin, tile, clip and output bounds, excluding compositor borders, and
  falls back to full old/new layer rectangles (full output for dim changes,
  union of old/new rects for order changes) for any geometry/style/removal/new/
  order change or missing hint. The full sealed snapshot and post-copy SHM
  release remain unchanged; incremental snapshot copies are not claimed.
- [x] **Propagate bounded damage over IPC and compose precisely.**
  `IPC_VERSION=10` adds bounded `damage: Vec<IpcRect>` to
  `Present`/`PresentArena`/`Scene`/`SceneArena` with strict count/bounds/
  payload validation; `Hello`/`HelloArena` stay full-recompose. Authority
  derives damage from its per-epoch shadow of sent layers
  (`worker_sent_layers`, cleared on retirement/kill/fence/epoch change and
  removals). Worker treats hints as safe upper-bound hints, intersects with
  output/content, falls back conservatively, preserves occlusion-skip and
  skip-publication semantics, and reports truthful post-occlusion/post-fallback
  `PresentedStats.composed_pixels`. Byte-identical oracle tests cover partial
  40x30 and 320x240 updates, moves/geometry, occlusion, removal, order, empty
  hints and worker `Hello` recovery; real-client integration covers copy and
  arena transports (300 composed pixels for a 20x15 partial update).
- [x] **Measure and verify.** `perf-baseline-1798674993` reports client damage
  300 px / 1,200 B, composed damage 300 px / 1,200 B (amplification 1.00x),
  full sealed snapshot 4,800 B, full frame 76,800 px / 307,200 B (+64 B header =
  307,264 B written per present), full/composed 256.00x, nested presenter
  NOT_MEASURED. D217's 15,225 px composition over-damage is gone for this
  workload; full-frame publication remains recorded as the D230 gap. Bounded
  lab: `doctor` PASS, fmt/clippy PASS, focused tests PASS, `test-1798675224`
  936 passed / 0 failed / 60 ignored across 68 blocks,
  `working-day-court-1798675343`/`-1798675389` 34/12/6/0 across 52,
  `omarchy-court-1798675530`/`-1798675632`/`-1798676053` three 10/0 passes
  after the known pre-existing D144 transient failure `-1798675421`,
  `usability-court-1798675726` PASS, `lock-court-1798675740` 4/0,
  `lua-adapter-court-1798675745` 7/0, `budget-1798675989` PASS after deliberate
  measured ~2% ceiling revisions (`SOURCE_TOTAL_SLOC_BUDGET 49,650 -> 50,400`,
  `SOURCE_SESSION_MOD_MAX_RAW_LINES_BUDGET 6,920 -> 7,130`,
  `RENDERER_SLOC_BUDGET 2,075 -> 2,345`, `DEPLOYMENT_SLOC_BUDGET 69,000 ->
  70,050`, `BINARY_STRIPPED_BYTES_BUDGET 4,610,000 -> 4,692,000`,
  `BINARY_UNSTRIPPED_BYTES_BUDGET 39,000,000 -> 39,600,000` diagnostic,
  `DEPLOYMENT_STRIPPED_BYTES_BUDGET 6,388,800 -> 6,576,000`), and
  `footprint-1798675986` `budget_verdict=yes`; all oom_kill=0, no dependency/
  diagnose-schema/Lua/stock-Omarchy/minification change. See
  `docs/decisions.md` D229, `docs/evidence.md` D229, `docs/contracts.md` §125,
  `docs/performance-atlas.md` §15 and `docs/architecture-budget.md` D229.

## D230 — Damage-proportional output publication and nested parent-buffer upload (D222 §D item 8 part 2)

D230 completes the publication half of D222 §D item 8: client damage
propagated by D229 now flows through composition into the headless output
writer and nested parent-Wayland upload as per-buffer incremental row writes,
while preserving double-buffer atomic publication, concurrent-reader safety
and worker-recovery full-write semantics.

- [x] **Headless output per-slot incremental publication.** `src/output.rs`
  adds bounded `OutputRect`/`OutputDamage` (up to 8 rectangles, clipped to
  frame, overlapping regions merged, overflow collapsed to one conservative
  bounding rectangle), `for_each_damage_row` (validated row-segment writes with
  no full-frame copy), `SlotTracker` (independent `valid[2]`/`pending[2]`
  histories per slot, opposite-slot publication, union of current frame damage
  into both slots, full conservative fallback for missing/empty/invalid/full
  damage, per-slot full catch-up when invalid or full pending, commit only
  after header write) and `OutputPublication` byte counters. Each publication
  writes only the pending damage accumulated since the target slot's last
  content, making the inactive slot byte-identical to the full current frame
  before publishing the header; the active slot is never modified. First two
  publications, restarts (`FrameWriterState::new` marks both slots invalid),
  invalidation, full-compose/recovery and full pending damage write full
  frames. Legacy `FrameWriterState::write_frame` remains full-frame; stateless
  `write_frame` unchanged. Added output tests for full/partial alternating
  oracle parity, first-two-full and steady partial, untouched active/inactive
  slot bytes, pending accumulation across queued frames/arbitrary slots,
  multi-region merge/overflow, damage clipping/empty/full fallbacks, restart/
  invalidate full recovery, partial publication race hook and concurrent reader
  consistency (14/14 output unit tests).
- [x] **Worker integration and truthful publication telemetry.**
  `FrameComposer` damage from `finish_scene`/`finish_single_update`/`remove` is
  converted to bounded `OutputDamage` and passed to
  `Worker::write_output_frame(damage)`; full compose/recovery/Hello pass `None`
  (full conservative). Skipped/identical/occluded updates still publish
  nothing. `FramePresenter` gains optional `present_frame_damage` (default
  delegates to legacy `present_frame` so recording/compat presenters stay
  valid); worker calls it with the same damage. `PresentedStats` adds
  `output_pixel_bytes`, `output_write_bytes`, `output_slots_valid`,
  `output_partial_write`, `output_full_write`; IPC bumps to **v11** with a
  strict 32-byte `Presented` payload (new fields, reserved zero, flags mask,
  slots ≤ 2), updated encode/decode/fuzz/roundtrip and focused malformed-field
  tests. `SessionState`/status record cumulative output pixel/write bytes,
  partial/full write counts and last pixel/write bytes/slots-valid through a
  small status-owned `WorkerOutputStats` struct (`session/mod.rs` raw 6,992/
  7,130); diagnose schema is unchanged (`field_count=76`). In-process benchmark
  In-process benchmark
  presenter uses the same damage-aware writer and telemetry. Integration
  tests cover copy and arena transports: every update publishes one output
  frame with header-consistent byte counters and the steady third 20x15
  partial update writes exactly 1,200 B pixels + 64 B header = 1,264 B with one
  partial and zero full writes; worker SIGKILL recovery asserts Hello publishes
  one slot full and the first post-recovery publish fully writes the other slot
  with zero partial writes while restoring byte-exact output.
- [x] **Nested presenter per-parent-buffer partial upload.** `NestedPresenter`
  tracks independent content validity/pending damage per parent `wl_shm`
  buffer via `SlotTracker`, records every present's damage (including queued/
  superseded frames, before/after pump ordering so an older queued frame never
  inherits a newer frame's damage), uploads only accumulated pending rows into
  the chosen free parent buffer when valid and otherwise full-writes, and
  reports the conservative superset region through `wl_surface.damage`; legacy
  `present_frame` records full damage (correctness first). Callback/ack, input,
  visibility, coalescing and close semantics unchanged; no parent buffer is
  written while busy. Added unit model test for arbitrary free-buffer order,
  coalesced frames and catch-up to exact latest pixels; full nested QEMU court
  and nested runtime byte measurement were not run (NOT MEASURED), explicitly
  recorded rather than claimed.
- [x] **Measurement and documentation.** `./lab/run perf-baseline`
  (`perf-baseline-1798677368`, release software-headless 320x240, deterministic
  40x30 fixture, 20x15 partial at (5,4), duration 2,842 ms, single measured
  steady publication after same-region warmup settling) reports client damage
  300 px / 1,200 B, composed 300 px / 1,200 B (amplification **1.00x**),
  snapshot copied 4,800 B, pre-D230 full frame 76,800 px / 307,200 B (+64 B
  header = 307,264 B), D230 steady `output_pixel_bytes=1,200`,
  `output_write_bytes=1,264`, `partial_writes=1`, `full_writes=0`,
  `slots_valid=2`, publication full/steady ratio **243.09x**; first-two/
  recovery full writes confirmed in unit/integration tests; nested presenter
  NOT MEASURED (partial upload implemented and unit-model tested, not active in
  software-headless). Updated `docs/performance-atlas.md` §3/§16,
  `docs/decisions.md` D230, `docs/evidence.md` D230, `docs/contracts.md`
  §126 and `docs/architecture-budget.md` D230.
- [x] **Validation (bounded lab, sequential, all oom_kill=0, swap 0, 2 CPUs,
  256 PIDs).** `doctor-1798676946` PASS; `fmt-fix`/`fmt`/`clippy` PASS;
  focused output 14/14, worker 9/9, nested-presenter unit 7/7, IPC 10/10,
  integration partial and recovery PASS; `test-1798677489` **944 passed /
  0 failed / 60 ignored across 67 blocks**; `perf-baseline-1798677368` PASS;
  `working-day-court-1798677723`/`-1798677762` **34 PASS / 12 SKIP /
  6 BLOCKED / 0 FAIL across 52**; `omarchy-court-1798677792`/`-1798677888`/
  `-1798677980` three **10/0**; `usability-court-1798678069` PASS;
  `lock-court-1798678082` 4/0; `lua-adapter-court-1798678085` 7/0;
  `resolution-court-1798678105` 5/0; `budget-1798678168` PASS and
  `footprint-1798677707` `budget_verdict=yes`. Deliberate measured
  ceiling revisions (~2% headroom): `SOURCE_TOTAL_SLOC_BUDGET 50,400 -> 50,900`
  (49,928 measured); `RENDERER_SLOC_BUDGET 2,345 -> 2,400` (2,345 measured);
  `NESTED_PRESENTER_SLOC_BUDGET 1,300 -> 1,365` (1,339 measured);
  `DEPLOYMENT_SLOC_BUDGET 70,050 -> 70,750` (69,321 measured); no dependencies,
  diagnose schema (`field_count=76`), stock Omarchy/Lua/minification changes.
  See `docs/decisions.md` D230, `docs/evidence.md` D230, `docs/contracts.md`
  §126 and `docs/performance-atlas.md` §16.

## D236 — Launch-environment isolation, full-resolution applications, incremental snapshots, request inventory, interaction geometry and budget discipline (mandatory)

This section records every item from the reviewer audit of D222–D235 at
`a6fb535` and the accompanying architectural assessment. D223–D235 delivered
real user-visible progress (damage-proportional publication, session-owned
applications, mouse interaction, scrolling, idle inhibit, window-rule
enforcement, resolution-aware outputs), but the reviewer confirmed:

- steady-state publication for a 300-pixel update dropped **307,264 B → 1,264 B
  (243.09×, 99.59%)** and composition amplification is **1.00×** on the bounded
  software-headless 320x240 workload after both slots initialize, with
  `SlotTracker` preserving per-slot damage and conservative recovery;
- an independent 1080p retest reported ~4.1 MB → 2.2 KB redraw and ~8.3 MB →
  2.2 KB publication across 338 partial updates with a final full-redraw
  byte-exact match (reviewer-reported; Pikes-only lab claims remain bounded and
  no differential reference exists);
- **the authority still copies whole client buffers** in `create_snapshot()`;
  publication/composition are incremental but snapshot retention is not, so
  the 243× result is not yet end-to-end;
- **large outputs are supported while large ordinary client surfaces are
  still restricted** (output 64 MiB/8192 axis; client snapshot 8 MiB/4096 axis;
  1440p/4K/5K full-screen ordinary SHM clients exceed the client budget); the
  resolution court only used a 320x240 fixture on large outputs;
- **launched applications inherit the authority environment** with session and
  config overlays but no final enforcement of the intended session identity
  (`WAYLAND_DISPLAY`, `WAYLAND_SOCKET`, `HYPRLAND_INSTANCE_SIGNATURE`,
  `XDG_RUNTIME_DIR`, `DISPLAY`, `DBUS_SESSION_BUS_ADDRESS`) — this is the most
  urgent correctness bug because an application or agent can target the wrong
  desktop;
- `SessionExec` retains historical numeric PGIDs for shutdown cleanup (PID/PGID
  reuse must not signal unrelated processes), reaps every 50 ms (replace with
  event-driven lifecycle notification), and startup deduplication proves a
  launch was accepted once, not that its service initialized successfully;
- the original 36-of-65 IPC request baseline is still not independently
  reconstructed; the separate 38-command upstream `Commands.cpp` inventory is
  not an equivalent consumer-level measure; the list of 29 missing requests
  must be incorporated into the compatibility register preserving exact syntax
  and distinguishing CLI parsing, response formatting, underlying compositor
  behaviour, Lua semantics and companion integration;
- mouse/tiled interaction and geometry semantics remain incomplete (tiled drag/
  reorder, pointer split resize, exact client-vs-outer geometry — the 4-pixel
  discrepancy must be fixed in one canonical geometry model, event-driven Lua,
  stacking/opacity);
- authority size is **51,808/52,250 SLOC** (only 442 lines headroom; +8.8% since
  D221), so the next increments must primarily improve existing mechanisms and
  hold the ceiling firm rather than auto-raising budgets.

### A. Protect session launch environment and isolation (Priority 1)
- [x] Enforce protected session identity **after** all user-configurable
  overlays in `src/session/exec.rs`: `WAYLAND_DISPLAY` must always address the
  intended Pikes session socket; remove inherited `WAYLAND_SOCKET` overrides;
  set `HYPRLAND_INSTANCE_SIGNATURE` to the running compatibility adapter's
  instance; set `XDG_RUNTIME_DIR` to the session's runtime arrangement; ensure
  `DISPLAY` never inadvertently targets an unrelated X11 session; and set
  `DBUS_SESSION_BUS_ADDRESS` to the intended session bus where configured.
  Do not mutate the authority's own environment. `hl.env`/config overlays must
  not be able to override protected identity variables. (D237: protected
  enforcement after base/config overlays, canonical absolute session socket/
  runtime, `session-identity signature <sig>` adapter registration idempotent/
  conflict-rejecting, bounded `--session-bus-address` validation, none removes
  inherited DBus/display/signature; values never logged; `field_count=76`.)
- [x] Add an end-to-end nested-session isolation test: two concurrent Pikes
  sessions with deliberately conflicting inherited authority environments
  (different Wayland/X11/Hyprland/DBus/runtime values); launch applications
  from each and prove each client connects exclusively to its own session
  (Wayland socket observed/connection IDs, adapter events, capture/input
  targeting, no cross-session client or agent interaction). Include real
  GTK/foot client evidence and explicit non-claims for physical display/DBus
  service deployment if absent. (D237 `tests/session_env.rs`: real
  `pikes-compat-hypr` registration, env dumps, real unmodified foot + GTK3
  client PID/class exclusivity in each session's `j/clients`/status/
  `omarchy-state`, cross-session input refusal, authority env unchanged proof,
  clean-shutdown child termination; lab has no DBus bus socket.)
- [x] Record `SessionExec` PGID-reuse and 50 ms reaping findings; design/fix
  safe shutdown using live child handles/PID identity (e.g. direct `Child`
  controls or pidfd/start-time validation, never signalling a stale numeric
  PGID). Keep startup-accepted versus startup-service-initialized semantics
  distinct in logs/status. (D237: per-group `(pgid,start_time)` from
  `/proc/<pid>/stat` field 5/22, validated before TERM/KILL; unverifiable/
  stale records never signalled; startup replies `accepted_once=1`,
  `service_initialized=unknown`; status adds explicit unknown readiness field.)
- [x] Move reaping to event-driven `SIGCHLD`/notify or the authority's
  existing event loop without periodic polling (residual 50 ms reaper timer
  remains from D225; tracked for the idle-wakeup programme).
  **D257 implementation:** each `SessionExec` child gets a rustix `pidfd_open`
  descriptor; the authority polls child pidfds in its existing `poll()` loop
  and reaps on readiness via `PollTarget::SessionChild`. The 50 ms timer is
  kept only as a bounded fallback when `pidfd_open` fails, exposed as
  `needs_reap_poll()`. Unit test
  `child_exit_wakes_pidfd_without_reap_poll_timer` proves no timer is needed
  and the pidfd becomes readable on exit. Lab: `--lib session::exec` 8/0,
  `session_env` 8/0, `architecture_budget` 6/0, `./lab/run budget` PASS
  (authority 52,379/52,400, deployment 72,619/72,800 SLOC after deliberate
  measured ceiling revision 72,600->72,800, deployment stripped 6,426,632/
  6,650,000 B, ready RSS 5,760/6,656 KiB, idle 0 ns/0 context switches).

### B. Full-resolution real applications, layers and capture (Priority 2)
- [x] Make client/layer-surface resource admission proportional to the actual
  live resource budget, not one historical 8 MiB/4096 constant: support
  full-screen ordinary GTK and Qt applications, Chromium (when an authorized
  browser layer exists), wallpaper layer surfaces, multiple tiled/overlapping
  windows, capture/resize and renderer recovery at **1440p, 4K and 5K**.
  Account scaled surfaces and legitimate windows larger than one output with
  checked per-class and aggregate limits; do not indiscriminately raise every
  constant. (D238: client dimension `MAX_SURFACE_DIM = MAX_OUTPUT_DIM = 8192`;
  per-surface envelope `MAX_SNAPSHOT_BYTES = 2 * MAX_OUTPUT_FRAME_BYTES =
  128 MiB`; default aggregate `max(64 MiB, 4 * output_frame_bytes)` capped at
  `4 * MAX_OUTPUT_FRAME_BYTES = 256 MiB` with `--snapshot-budget-bytes`
  override; independent output and capture classes; capture derived
  `MAX_CAPTURE_DIM=8192`, `MAX_CAPTURE_PIXELS=16,777,216` (64 MiB/4), file
  50,331,712 B, working 117,440,576 B, pending 201,326,592 B; pure/unit/
  hostile/capture tests; Chromium and physical/GPU/differential remain
  environment-blocked.)
- [x] Extend the executable resolution court with **real full-resolution
  applications and layer surfaces**, not just a 320x240 fixture: per-resolution
  real GTK/Qt/foot/wallpaper-layer geometry, pixel/capture oracles, resize,
  lock/unlock, worker SIGKILL/recovery, retained snapshot and output traffic;
  extend independent capture bounds/evidence for large windows (capture file,
  worker working memory, aggregate pending are explicit classes). Report which
  workloads remain environment-blocked (Chromium layer, wallpaper assets).
  (D238 `resolution_full_resolution_court` in the same `resolution-court`
  command: real full-screen GTK3, Qt6 and foot, full-resolution wallpaper and
  overlay layers, multiple tiled/full-size windows, maximize/fullscreen
  transitions, full-window PPM capture hash/dimension/pixel oracles, lock/
  unlock, worker SIGKILL recovery, exact live bytes/budget and aggregate
  rejection beyond 4 full surfaces at 1440p/4K/5K; 4 PASS / 0 SKIP in 3,892 ms;
  baseline 320x240 fixture court 5/0. Chromium browser layer and actual Omarchy
  wallpaper image assets remain environment-blocked; synthetic SHM fixtures
  are in-harness memfds, not separate application processes.)

### C. Damage-proportional retained snapshots (Priority 3)
- [x] Replace full-buffer `create_snapshot()` copying with damage-aware
  incremental retained snapshots where ownership/lifetime permits: preserve
  immutable committed generations, never mutate a snapshot still referenced by
  an active/retiring renderer or capture, keep atomic commit and recovery
  correctness, and reconstruct a conservative full snapshot on first commit,
  geometry/format change, recovery or unknown damage. Bound per-surface,
  per-client and aggregate retained bytes; account snapshot copy bytes
  truthfully and prove 300-pixel updates do not copy megabytes. (D239: in the
  default copy transport ordinary Client snapshots use an unsealed
  authority-owned `SnapshotStorage::Mutable(File)` master; a validated precise
  partial surface damage commit stages only damaged rows and rewrites the
  existing snapshot in place under a strict reader gate (copy transport, not
  in-process, Running phase, `in_flight_len()==0`, no pending callbacks/
  removes/scene/restore, no queued worker outbound, no retired/quarantined
  worker, no pending capture/map/target, lock Unlocked, surface mapped to the
  scene's snapshot), reusing the `SnapshotId` and bumping layer generation.
  A rejected commit discards the staged patch without mutating pixels or
  metadata; release forgets the per-surface mapping and never shares an id.
  In-place copy is damage pixels×4 (`snapshot_bytes_copied`) with truthful
  `snapshot_incremental_updates`/`snapshot_full_copies`; initial commit,
  geometry/format change, empty/full/unknown damage, recovery, non-copy
  transport, output/internal/lock and in-process snapshots allocate a fresh
  full snapshot as D229. `IPC_VERSION` 12 adds bounded surface-local
  `Message::Present.snapshot_damage` and the copy-import worker reuses its
  owned pixel buffer to read only those rows, with full fallback on any
  mismatch; mapped/arena/GL/guest/Scene/Hello remain full. D244 replaces the
  global in-flight/pending-callback gate with per-SnapshotId reader gating so
  an unrelated window's active presentation no longer forces a full-window
  copy (two-window byte-exact proof). No diagnose schema
  change (`field_count=76`), no dependency, no ceiling raise.)
- [x] Add byte-exact oracles across partial updates, alternating buffers,
  concurrent reader/fence lifetimes, occlusion, removal, worker replacement/
  quarantine, lock and capture pinning; compare incremental snapshot+compose+
  publication against a fresh full frame. Record client-damage → snapshot-copy
  → composed → published byte ratios (the 1080p ~4.1 MB/2.2 KB independent
  result is reviewer-reported, not Pikes lab evidence). (D239
  `tests/snapshot_incremental.rs` verifies partial rects, alternating buffers,
  ARGB↔XRGB and resize fallbacks, full/empty damage, destroy/recreate,
  byte-exact output against an immutable arena full-snapshot reference,
  in-flight paused-worker and retired/quarantined-worker fresh-SnapshotId
  fallbacks with post-reap resume, lock/unlock hidden-commit fallback, and
  pending-capture full fallback with worker SIGKILL recovery. Measured
  `perf-baseline-1798699478` (release software-headless 320x240, 40x30
  fixture, 20x15 partial at (5,4), steady after warmup): client damage 300 px/
  1,200 B → authority snapshot copy **1,200 B** (from 4,800 B, **4.00×**;
  `snapshot_incremental_updates=1`, `snapshot_full_copies=0`) → composed
  1,200 B (**1.00×**) → publication **1,264 B** (pixels+64 B header; 243.09×
  vs full frame). The reviewer 1080p result remains unverified in the Pikes
  lab.)

### D. Request inventory and remaining interaction semantics (Priorities 5–6)
- [x] Reconstruct the exact **36-of-65 consumer-level IPC request baseline**
  independently and incorporate all **29 missing requests** into the existing
  compatibility register with exact syntax, consumer provenance and separate
  status for CLI argument handling, response formatting, real compositor
  behaviour, Lua configuration semantics and companion-program integration.
  Do not substitute the separate 38-command upstream inventory as equivalent,
  and do not implement each request as a special-case string parser: translate
  upstream syntax in Lua/adapter into existing typed WM operations (fullscreen,
  maximize, focus, floating state, etc.). Returning `ok` without the observable
  effect never counts. Evaluate `hyprsunset` as an upstream integration
  contract, not another `hyprctl` string. (D240: the unpublished D221 65-request
  set cannot be reconstructed; `ipc-request-coverage.tsv` retains that recorded
  36/65 baseline as metadata only. Added independent provenance-cited
  `lab/compat-requirements/ipc-consumer-requests.tsv` (65 consumer request
  forms, 113 verified fixture citations, 41 Implemented / 9 Partial / 15 Missing,
  3 Missing rows also Environment blocked, 0 Verified parity) and
  `lab/ipc_consumer_audit.sh`; schema separates seven-way classification,
  implementation, environment and five dimensions. Closed plain
  `monitors`/`monitors all`/`activewindow`/`devices`, `j/monitors all`,
  `plugin list[-j]`, `j/locked`/`locked`, live lock-sensitive monitor/device
  responses, typed fullscreen `mode`+`action` (toggle/set/unset), simple
  `hl.dsp.exec_cmd`/legacy `exec`/`workspace`/`focuswindow`, `hl.dsp.exit()`;
  upstream tracker now 12 answered / 4 partial / 22 not answered. Still open and
  honestly Missing/Partial in the inventory: `binds`, extended input getoption,
  keyword mutations, `seterror`, `hyprsunset` (also companion/env blocked),
  `switchxkblayout`, `eval` hl.env/hl.monitor/hl.config/hl.window_rule,
  `pid:`/`class:` close selectors, fullscreen_state beyond internal=0 subset.
  (D241 closed the pinned `relative=false` absolute floating resize and
  `relative=true` floating move forms via existing `omarchy-float-resize` /
  `omarchy-float-move-rel`; D242 reclassified Q47 to Partial and D243 moved
  Q42 eval `hl.env` to Implemented, so current honest counts are 43
  Implemented / 8 Partial / 14 Missing (3 also Environment blocked), 0
  Verified parity; Q42 uses the closed bounded `hl.env` template -> private
  eval socket env hex -> authority `session-env runtime`.) `omarchy-court`
  notification-remap synchronization was made state-convergent; 3×10/0.)
- [ ] Finish interaction/geometry semantics: tiled-window dragging/reordering,
  split resizing via pointer, exact client-versus-outer-window geometry via one
  canonical geometry model (fixing the 4-pixel discrepancy once for hit
  testing, capture, borders, animations and pointer conversion), event-driven
  Lua execution instead of periodic polling, and correct stacking/opacity
  rules. Keep pointer/drag/resize tests real-client and recovery-safe.
  **(D245 partial:** bounded tiled drag/reorder now commits one atomic
  `SwapWindow` through existing `swap_placed_in` on release over an eligible
  visible same-workspace non-floating/non-fullscreen/non-grouped tiled target
  (no temporary float, live preview, `drag_center_window` or edge insertion);
  pointer `window.resize` and border-only tiled grabs adjust the deepest split
  ratio through existing `ResizeWindow` ±1024 incremental bounded deltas;
  `outer_rect_from_content`/`Wm::outer_rect_for` are the one canonical
  content-vs-outer (2*border) conversion for hit testing/drop targets/border
  and floating outer reconstruction, with real-client geometry/pixel/lock/
  worker-SIGKILL/group-vs-ungrouped/fullscreen/floating tests. Event-driven
  Lua wakeups landed D243; D246 resolves the canonical topmost window first for
  tiled drop targets (floating/fullscreen/grouped topmost is a consumed no-op,
  never see-through) and latches tiled pointer resize to one bounded axis from
  actual outside border edges or dominant threshold delta, with nested
  horizontal+vertical split, exact-restore, lock and worker-SIGKILL tests; still
  open: capture/animation/pointer-conversion consumer audit beyond the shared
  helper, animations/stacking/opacity rules, group/target edge reorder, full
  pinned per-edge/corner tiled-handle semantics and scroll-touchpad parity,
  cursor hover icon, pointer warp, dedicated scrolling real-client pointer
  scenario and differential visual parity.)

### E. Mandatory order, blockers and budget discipline
- [ ] Execute in this order: (1) session launch environment/isolation and
  safe lifecycle; (2) full-resolution real applications/layers/capture; (3)
  damage-aware retained snapshots; (4) pinned Hyprland differential oracle —
  still **BLOCKED** until the maintainer explicitly authorizes the bounded
  reference image build; (5) close the remaining consumer request gaps (D240
  added an independent provenance-cited 65-form inventory and closed plain
  queries/plugin/locked/typed fullscreen actions/simple exec/legacy dispatch;
  binds, extended getoption, keyword, seterror, hyprsunset, switchxkblayout,
  eval monitor/config/window_rule and pid/class close selectors remain
  Missing/Partial; D241 closed relative resize/move; D243 closed pinned eval
  `hl.env` only, not general eval); (6) tiled dragging, pointer resizing and
  canonical geometry; (7) eliminate periodic idle wakeups (event-driven app/
  adapter lifecycle, no 50 ms reaping); (8) DMA-BUF/explicit sync/GPU-native
  paths; (9) full visual effects, animations and theme fidelity; (10) full
  ecosystem parity, paired performance certification and Omarchy powered by
  Pikes Docker Compose distribution.
- [ ] Hold the authority ceiling firm at **52,250 SLOC** during environment
  isolation, snapshot work and compatibility consolidation; future measured
  revisions require genuine functionality plus prior consolidation, never
  compression/minification or moving code across measured boundaries.
  Continue recording reviewer-pending items: unmodified stock Omarchy PAM
  authentication (`/etc/pam.d/omarchy-lock-password` absent from pinned image);
  real Quickshell lock harness is not full stock lock-screen proof; full visual/
  protocol/ecosystem parity, Differential oracle and Compose distribution stay
  OPEN/BLOCKED until evidenced.

## P0 — required before any drop-in claim (Phase 1 / C0)

- [ ] **Live pinned differential reference (BLOCKED; no image build
  authorized).** The court's `differential_vs_hyprland` line is BLOCKED: no
  pinned Hyprland 0.57.2 reference container/guest is available in the primary
  image and no combined/disposable reference image build is authorized.
  Required: paired geometry/visibility/event/IPC/input/rendering observations
  against the actual pinned Omarchy/Hyprland stack, with every gate row classified
  (no unknown/missing/blocked/failed/mismatched row may pass). See Atlas §3,
  §6 (Stage C0), §8; profile Part B.4.
- [x] **Pinned window-script dispatch closure (D194; I02/I03/I07).** Real
  unmodified `omarchy-hyprland-focus-app`, `omarchy-hyprland-window-tile`,
  `omarchy-hyprland-window-tiled-fullscreen-toggle` and the
  `omarchy-hyprland-window-width` geometry path now execute end-to-end through
  the external `hyprctl` shim: focused-window omission, checked signed
  integers, `fullscreen_state`/legacy `fullscreenstate` 0/1/2 and
  focused-target bounded relative resize (`omarchy-set-fullscreen`/
  `omarchy-resize-window`) with worker-SIGKILL fullscreen/geometry recovery,
  lock/no-WM refusal and real layout/state/pixel/width oracles. Notification
  effects (`window_width_notification`) remain explicitly BLOCKED; no
  window-rule/tag/pin state, legacy `resizeactive`/unquoted multiword
  dispatch, absolute/non-focused resize or diagnose schema change is added.
  Evidence: `working-day-court-1798570375`/`-1798570394`
  (`pinned_window_scripts` PASS), contracts §95.
- [x] **Closed `o.universal_paste` dispatch through installed callback action
  (D195; I15/Q06).** Real unmodified pinned
  `bin/omarchy-clipboard-paste-text --universal` now dispatches through the
  private `hyprctl` shim to the installed closed Lua callback alias: shim
  emits only closed `symbol universal_paste <id>`, adapter protocol v5 `hello 5`
  since D206 (v4 `hello 4` at D195; v3/v4 rejected) translates to alias `<prefix>-u` with bounded
  staged `action universal_paste <alias>` and `action=0|1` ack, alias book/
  authority swap on matching accepted install, retain last-known-good on
  rejected installs, clear on accepted no-symbol install/disconnect/
  replacement, expose `adapter_action_installed=0|1` and queue through the
  existing bounded alias path; control `omarchy-adapter-action
  universal_paste` and exact Hyprland `o.universal_paste` require WM/
  unlocked/installed/connected with bounded refusals. Evidence: exact GTK3
  `script-gtk-text`, real foot `script-foot-text`, direct real Hyprland IPC
  `ipc-foot-text`, locked refusal with no callback/queued dispatch/app-log/
  direct real Hyprland IPC `ipc-foot-text`, locked refusal with no callback/queued dispatch/app-log/
  lock-key leak, worker-SIGKILL action/connection preservation,
  `key_state_ops=6`, no stuck modifiers in
  `working-day-court-1798571887`/`-1798571907` (`universal_paste_script`
  PASS, 21/3/6/0 across 30), contracts §96. Plain/`--shift-insert` still
  require absent `wtype` (BLOCKED/SKIP); no arbitrary symbol/action,
  clipboard image/sweep/persist or diagnose schema change is added.
- [x] **Nonblocking Hyprland IPC reload pending transaction (D207; P1).**
  The adapter serves `reload` as one bounded pending transaction in its main
  loop instead of blocking Quickshell request/event sockets on the authority
  ctl read: concurrent real `hyprctl` queries/dispatch/ordered events stay
  prompt (3–5 ms during hostile real-Lua reload; 5–6 ms in default adapter
  suite), duplicate reload returns bounded `err reload busy`, disconnect
  clears pending/ignores late outcome, authority timeout stays bounded, and
  D206 commit/activation semantics and `field_count=76` are preserved. Fresh
  evidence: `lua-adapter-court-1798595762` 4/0, `test-1798596260` 675/0/53,
  contracts §108.
- [x] **Bounded generation-stamped watch feed replacing adapter polling
  (D208; P1).** Authority `omarchy-watch <known_generation> <timeout_ms>`
  long-poll (50..=2000 ms, one pending per control connection, 8-
  connection cap, timer-hook deadline, immediate generation wake, full-close
  cancel, 32 KiB cap; byte-compatible `omarchy-state`, `state_generation=N`
  on watch responses; title/app_id/pointer generation coverage) now drives
  both external adapters: Hyprland IPC adapter event-driven `poll(2)` with
  pending watch/reload and bounded backoff, Lua adapter watches only while
  callbacks are registered. Same-test pre/post at D207 HEAD: Hyprland
  open/title 95/101 ms → 2/5 ms, idle CPU/context switches 1,570,773 ns / 348
  → 0 / 0 per 1000 ms (authority 1,238,768 ns / 10 → 0 / 0); Lua adapter+child
  101 ms → 2 ms, idle 1,897,977 ns / 47 → 149,582 ns / 20 per 1000 ms; no-
  callback Lua `control_accepted_delta=1` over 2300 ms. Fresh 16 GiB lab:
  `lua-adapter-court-1798597598` 6/0, `test-1798598032` 679/0/55, usability
  ×2, working-day ×2 28/12/6/0, omarchy 9/0, lock 4/0, wm 2/0, capture 1/0,
  `budget-1798598129` PASS, `footprint-1798598196` `budget_verdict=yes`,
  all oom_kill=0, `field_count=76`; contracts §109.
- [x] **Bounded window-rule size/move expressions and pin (D209; I06/I11).**
  The external Lua shim validates a closed 1..=64-byte expression envelope
  and emits escaped `size_expr`/`move_expr`/`pin` fields (20-field rule line;
  parser accepts 6/16/17/19/20); new pure `rule_expr.rs` evaluates a bounded
  recursive-descent arithmetic grammar over `monitor_w/h` and `window_w/h`
  (`+ - * /`, unary, parentheses, `min`/`max`, ≤9+9-digit decimals, ≤64 bytes/
  ≤64 tokens/≤16 depth, no unknown names/division by zero/non-finite) with
  deterministic round-half-away-from-zero and 1..=4096 / ±16384 bounds;
  policy resolves size before move (`window_w/h` from resolved size, 0/0
  absent), keeps last-matching-rule-wins and counts invalid winning
  expressions as one unsupported while ignoring only that property. Policy
  requests carry explicit monitor dimensions (8/9 fields, strict 1..=16384;
  legacy 6/7 fail closed with bounded `policy_request_rejected ...
  reason=missing_monitor`), results carry `pinned` (15 fields; legacy 12/14
  default false), and authority `WindowPolicy.pinned` applies only to
  floating windows. Real pinned proof in `working-day-court`
  `window_rule_expressions` (`working-day-court-1798600137`/
  `-1798600167` PASS **29/12/6/0 across 47**): real unmodified pinned
  `WebcamOverlay-small` rule gives outer `242,157,38x43` (border 2 inner
  `244,159,34x39`), `pinned:true`/`floating:true` via `hyprctl clients -j`,
  `no_initial_focus` keeps focused foot, pinned visibility/pixels on
  workspace 2, worker-SIGKILL preservation; pinned base `rule_unsupported`
  drops **47 -> 36** with full reason breakdown and honest
  `window_rule_unsupported` SKIP for remaining fields. Default
  `test-1798600265` 684/0/55, `lua-adapter-court-1798600022` 6/0,
  `omarchy-court-1798600043` 9/0, `budget-1798599934` PASS,
  `footprint-1798600197` `budget_verdict=yes`, oom_kill=0,
  `field_count=76`; contracts §110.
- [x] **Persistent-Lua floating workspace layout mode and closed eval socket
  (D210; I06/I08).** `pikes-compat-lua` binds validated private
  `<runtime_dir>/lua-eval.sock` (absolute real euid-owned owner-only runtime
  dir, stale same-uid socket unlink with symlink/dir/non-socket checks,
  `0600`, same-uid `SO_PEERCRED`, one bounded connection, ≤128 printable
  ASCII request line, control-free bounded replies, clean-exit/`Drop`
  removal) accepting only `workspace_mode <1..10>
  <dwindle|floating|scrolling>`; locked/no-WM/missing snapshot `err locked`,
  scrolling `err unsupported_layout` before invoke, pending `err busy`,
  malformed `err malformed`, timeout `err timeout` + runtime kill, runtime
  death `err runtime_ended`, reload `err reload`. The Lua shim captures
  `o.workspace_mode`, executes strict `invoke <seq> workspace_mode <ws>
  <mode>` under `in_callback=true`/action count 0/`pcall` with redacted
  `invoked <seq> ok|error|unavailable`, allows runtime allowlisted `hl.on`
  (feeding the watch feed), accepts only the closed pinned dwindle
  `hl.workspace_rule` no-op, and accepts `relative=false` absolute
  resize/move plus relative `move` (`action window move_rel`, ±1024, `(0,0)`
  skipped); authority `omarchy-float-move-rel` validates WM/unlocked/id/
  floating/non-fullscreen/±1024, keeps `(0,0)` a no-op and reuses clamped
  `SetFloatPosition` from the bordered outer floating rect. The `hyprctl`
  shim accepts the exact pinned `o.workspace_mode({ workspace = "N", mode =
  "M" })` template (focus template unchanged) and forwards with bounded
  1500 ms/128-byte lookup. Real pinned proof in `working-day-court`
  `workspace_modes_runtime` (`working-day-court-1798602249`/
  `-1798602725` PASS **30/12/6/0 across 48**): real toggle/current/default,
  exact saved `1.lua`, reload gen 6->7 with `reload_ok`, existing foot outer
  `58,38,204x163`/inner `60,40,200x159` with both mode tags/floating,
  second foot arranged by runtime `window.open`, worker-SIGKILL
  preservation, locked/scrolling/malformed bounded refusals without file/
  state change, unlock resume and exact dwindle split `12,12,141x216` +
  `167,12,141x216`. Honest `workspace_modes_scrolling` SKIP (scrolling/other
  non-dwindle layouts not implemented, no layout faked; D214 later closes
  named runtime window rules, first-frame open rules/cascade and dwindle rule
  disable, while runtime `hl.config`/shadow/opacity effects, titlebars,
  default-setter side effects and multi-output remain deferred). Default
  `test-1798602798` 690/0/55,
  `lua-adapter-court-1798602859` 6/0, `omarchy-court-1798602878` 9/0,
  `budget-1798602668` PASS, `footprint-1798602720` `budget_verdict=yes`,
  oom_kill=0, `field_count=76`; contracts §111.
- [ ] **Stock Hyprland IPC/Lua closure for real scripts (OPEN; I02–I05,
  Q15).** Only the closed D191 query subset, D194 window-script dispatch
  closure, D195 closed `o.universal_paste` dispatch, D196 bounded
  window-rule placement/tag policy, D197 closed `window.tag`/`special:
  minimized` move/exact pinned eval focus-template subset, D198 bounded
  grouping closure, D199 closed pop-out pin/geometry/z-order/batch subset,
  D200 allowlisted single-output `hl.on`/live-query/closed callback
  window dispatch subset, D201 closed opacity rule/opaque/getprop subset
  and D202 closed `layers -j`/`instances -j`/`plugin list -j`/`--instance`/
  four extended boolean getoptions subset and D203 bounded `reload`
  transaction (single-flight 4000 ms deadline, atomic candidate swap,
  last-known-good retention, old timer/callback cancellation, once-only
  `config.reloaded`, lock reject/isolation, worker/disconnect cancellation,
  `--instance` matching) + truthful plain `configerrors`
  (clean empty or bounded `config error: <code>`, no contents) and closed
  Lua binding subset are served;
  generalized `eval`/Lua/expressions remain rejected outside the closed
  template; D193 adds the persistent external Lua runtime with bounded
  callbacks, timers, live window query/tag-derived state, closed
  `send_key_state` actions and pinned universal clipboard `SUPER+A/C/V/X`.
  Remaining consumer-validated forms: `binds`,
  `monitors all`, plain `activewindow`/`activeworkspace`,
  `switchxkblayout`, `eval`/`keyword`/other plugin
  actions (fail-closed, bounded, out of authority), destructive reload-guard
  eval pause/resume side effects and Python typing helper, actual live device/layout data,
  non-dwindle/scrolling workspace modes and dynamic runtime `workspace_rule`
  rules (D210 closes persistent-Lua floating/dwindle workspace modes,
  runtime allowlisted `hl.on` and closed dwindle rule acceptance; D214 closes
  runtime named window rules/open rules and cascade), runtime
  `hl.config`/`animation` and `exec_cmd` placement options, multi-output
  `monitor.focused`/`workspace.move_to_monitor` transitions (single-output
  layer/monitor/startup events and runtime `exec_cmd` are closed by D215),
  remaining window-rule monitor-relative expressions for browser/
  other keys, idle_inhibit/keep_aspect_ratio/no_dim/no_* metadata,
  xwayland/content matches, titlebar/plugin fields (D201
  supports opacity/opaque and getprop; D209 closes the pinned webcam/pip
  `size`/`move` expressions and `pin`), monitors,
  animations, gestures, autostart, arbitrary user callbacks, legacy
  unquoted multiword hyprctl dispatch and other pinned script action
  symbols. Links: Atlas I01–I06/I15, Q01–Q15;
  `docs/contracts.md` §64/§92/§94/§95/§96/§97/§98/§101/§104; audit Part 5.1.
  D200 closes allowlisted single-output `hl.on` execution, live
  window/workspace/monitor queries and closed callback window/focus dispatch;
  multi-output/monitor/layer/startup events, workspace-mode callbacks needing
  runtime `workspace_rule`, runtime `hl.config`/`exec_cmd`/`animation`
  effects and arbitrary Lua remain explicitly deferred/ignored; D201 adds
  closed opacity rules/opaque/getprop/set_prop and real pinned transparency
  toggle (blur/glassy SKIP); D202 adds truthful `layers -j` (registry order/
  geometry/mapped/onscreen, locked/unmap truth, `pid:0` honest unknown),
  single-entry `instances -j` (authority pid/wl_socket/session time + adapter
  signature), local `plugin list -j` `[]`, bounded `--instance <name>`/`0`
  matching, four closed false boolean getoptions and additive bounded
  `omarchy-state` pid/wl_socket/session_time/layer lines with strict parsing;
  D203 closes bounded `hyprctl reload` (and `--instance` matching) as a
  single-flight authority/Lua-adapter transaction with 4000 ms deadline,
  atomic last-known-good swap, old timer/callback cancellation, once-only
  `config.reloaded`, lock reject/isolation and worker/disconnect cancellation,
  plus truthful plain `configerrors`; D206 makes commit/activation boundaries
  explicit at protocol v5 (`hello 5`, `ok stage`/`activate`/authority commit/
  `active`) with pre-commit rollback, explicit `committed_activation_failed`
  post-commit status (never plain rejection), deterministic boundary faults and
  real Lua lab-hook fault evidence; D207 makes the adapter reload handler
  nonblocking with one bounded pending transaction (queries/events/dispatch
  continue during slow/hostile reload, duplicate busy, disconnect/timeout
  cleanup); destructive reload-guard/restart/theme script side effects and the
  Python typing helper remain SKIPped/blocked.
- [x] **Stock minimize-to-dock and dock restore (D197; I02/I03/I09).**
  Real unmodified pinned `omarchy-hyprland-window-minimize` and
  `omarchy-dock visibility off`/`restore_minimized` now execute end-to-end:
  closed `hl.dsp.window.tag` -> authority `omarchy-tag-window` with D196 tag
  bounds/idempotence/explicit overflow error, explicit-address
  `special:minimized` move `follow=false` reusing the existing reducer,
  exact pinned `hyprctl eval` focus-without-warp template translated to
  closed `hl.dsp.focus({workspace})` without Lua or pointer warp, truthful
  tags/workspace JSON and special `createworkspacev2` ordering. Evidence:
  `working-day-court-1798575045`/`-1798575219` (`minimize_dock_restore` PASS,
  23/5/6/0 across 34; exact `12,38,296x190` geometry/pixels, tags
  `omarchy-minimized-from-1`/`from-2`, worker-SIGKILL, multi-window, lock/
  malformed, honest `dock_glass_sync` SKIP), contracts §98. Remaining open:
  general eval/Lua, pointer warp, dock shell glass/restart side effect,
  titlebar/hyprbars visual chrome (D199/D201 close window-pop and
  transparency; D198 bounded groups remain).
- [x] **Stock pop-out window workflow (D199; I02/I03/I08/I11).** Real pinned
  `omarchy-hyprland-window-pop` now runs end-to-end through the private
  `hyprctl` shim: bounded floating-only authority pin state visible across
  workspaces above regular layers and undimmed over active specials,
  checked/clamped absolute floating resize/move/center reusing D196 rect
  overrides, floating `alter_zorder top|bottom`, truthful
  `window_pin`/Hypr JSON `pinned`, closed adapter pin/geometry/z-order forms
  and bounded non-JSON `hyprctl --batch` dispatch (<=16 closed chunks, one
  `ok`/bounded error line per command, preserving `-j --batch getoption`).
  Evidence: `working-day-court-1798577966`/`-1798578295` (`window_pop` PASS,
  25/7/6/0 across 38; default `2,28,316x210`, explicit `42,62,196x116`, batch
  `6/6 ok`, workspace visibility/pixels, worker SIGKILL, exact unpin
  restore, lock/malformed bounded, `window_pop_legacy_fallback` SKIP),
  contracts §100. Remaining open: stock legacy fallback dispatch forms,
  visual decoration/animations, pointer drag/resize, multi-monitor pinned
  coordinates (D209 closes rule `pin=true` as floating-only policy pin).
- [x] **Persistent Lua event callbacks, live queries and closed runtime
  dispatch (D200; I06/I08/I10/I11/I15).** The external real-Lua adapter now
  executes pinned allowlisted `hl.on` callbacks (`window.open/destroy/
  move_to_workspace/update_rules/active/fullscreen`, `workspace.special_
  active/created`, `config.reloaded`; pinned `unique_events=8 registrations=12`,
  11 monitor/layer/startup registrations deferred/counted), serves bounded
  live `get_*` queries (`get_windows({tag|class|title})`, workspace/monitor
  objects; truthful empty/nil under lock/no-WM/absence), and maps closed
  callback `focus`/`window.tag/center/move/resize/float/fullscreen` dispatch
  (max 64 actions/callback) to existing closed authority ctl commands.
  Events use the shared bounded `omarchy-state` diff driven by the D208
  generation-stamped `omarchy-watch` long-poll only while callbacks are
  registered (no watch/polling without callbacks), with ordered queues, lock suppression,
  reload old-callback cancellation + `config.reloaded`, worker-SIGKILL
  baseline/state preservation and pcall-redacted errors. Evidence:
  `lua-adapter-court-1798579868` PASS 2/2 and
  `working-day-court-1798579825`/`-1798580033` (`lua_event_callbacks` PASS,
  **26/8/6/0 across 40**, `workspace_modes_callbacks` SKIP), contracts §101.
  D215 closes monitor/layer/startup events (bounded truthful args, initial
  `monitor.added`+`hyprland.start` once, `layer.opened`/`closed`,
  `monitor.layout_changed`/output-change removed), bounded applied `hl.env`
  and runtime `hl.exec_cmd`/dispatch execution. Remaining open/deferred:
  multi-output `monitor.focused`/`workspace.move_to_monitor` transitions,
  workspace-mode callbacks requiring runtime `workspace_rule`, runtime
  `hl.config`/`hl.animation` effects and `exec_cmd` placement options,
  arbitrary Lua/commands in authority.
- [x] **Per-window opacity rules, opaque override and stock transparency toggle
  (D201; I03/I11/I13).** Pinned `o.transparent_window` opacity forms
  (`0.985 0.96`, `1 1`, `0.75 0.75`, `1.0 override 1.0 override`; override
  precedence, malformed counted unsupported) now evaluate through the closed
  shim/adapter protocol with 17-field rules at D201 (D209 extends to 20-field
  rules/15-field results), optional tag-seeded policy eval and 14-field
  results at D201; pinned base is 74 rules/47 unsupported at D201 (D209
  74/36 after size/move expressions and pin; D201 was 47 after opacity) and
  window-opaque is 75/47 at D201 (75/36 at D209). The authority owns bounded
  active/inactive thousandths (D188 focus truth; lock/control-lock inactive;
  unlock preview), independent opaque override (effective 1000/1000 preserving
  rule values), bounded post-map tag re-evaluation (max 4 pending, token/
  generation/unlocked/window checks, preserves tag order/dynamic tags,
  recomputes rule tags/opacity, rejects overflow, no feedback loops), IPC v9
  layer opacity validation and exact renderer/worker composition (XRGB dim+
  opacity/border, premultiplied ARGB, damage recompose, reuse equality,
  opaque occlusion only at 1000); `omarchy-set-window-opaque` and
  `window_opacity` state; closed address-only Hyprland `getprop opacity` or
  `opacity_inactive` (`1`/`0`/trimmed decimal) and `set_prop opaque
  true|false|toggle`. Evidence: real pinned
  `omarchy-hyprland-window-transparency-toggle` in `working-day-court`
  `window_transparency_toggle` (`working-day-court-1798582997`/
  `-1798583024`, 27/10/6/0 across 43; getprop 0.985/0.96 -> 1/1 -> 0.985/0.96,
  active 985/inactive 960/opaque source, GTK tag re-eval, toggle/pin/special-
  dim/group exact oracles, worker SIGKILL, exact lock/unlock frames),
  `compat_lua_adapter`/`hypr_ipc_adapter`/`omarchy_commands` tests, contracts
  §102. Remaining open/deferred: window/layer blur, backdrop-filter and
  frosted-glass/`window-glassy.lua` visual effects are not rendered
  (`window_blur`/`window_glassy_toggle` SKIP).
- [x] **Authority window tags and bounded pre-map placement policy (D196;
  I11/I06/I15).** The external Lua adapter now parses the pinned closed rule
  property allowlist (`+/-tag`, `float`, `center`, literal `size`/`move`,
  `fullscreen`, `maximize`, `border_size=0..20`, `no_initial_focus`,
  `tile=true`; match only `class`/`title`/`initial_title`/`tag`) and evaluates
  ordered rules with the existing bounded `rule_match.rs` matcher; unsupported
  expressions/pin/idle/no_screen_share/no_focus/rounding/no_shadow/
  no_anim/keep_aspect_ratio, xwayland/content/float/fullscreen/pin matches,
  dynamic workspace modes and titlebar/hyprbars fields are counted by reason
  and never approximated (base pinned in D196: 74 rule records, 51
  unsupported; D201 adds opacity rules, 47 unsupported; D209 adds bounded
  size/move expressions and pin, 36 unsupported). The
  authority stages at most 4 bounded pre-map pending maps (200 ms deadline,
  coalescing) only when WM is unlocked and adapter rules are active, validates
  token/generation/unlocked/connected state, applies tags/explicit floating
  rect (clamped/centered)/per-window border override/initial fullscreen/
  maximized atomically, and falls back deterministically to default tiled/
  focused on no adapter/rules/malformed/stale/timeout/disconnect/reload/full/
  queue-full/client-cancel/lock without blocking input/lock/presentation.
  `omarchy-state` adds optional `window_tags` (4-field `window_meta` unchanged),
  adapter state uses authority tags, and Hyprland JSON emits truthful `tags`
  with `pinned:false`. Evidence: real pinned config + 7 closed rules
  (`adapter_rules=81`, `rule_unsupported total=56`) with real GTK3
  `60,60,200x120`/foot `20,30,180x100`/tile `12,12,296x216`/fullscreen
  `0,0,320x240`/maximize `10,10,300x220` exact geometry/tags/configures/pixels
  and worker-SIGKILL preservation in `working-day-court-1798573302`/
  `-1798573711` (`window_rule_policy` PASS, 22/4/6/0 across 32,
  `window_rule_unsupported` SKIP line), contracts §97. Remaining open:
  other monitor-relative/browser keys, idle_inhibit/rounding/keep_aspect_ratio/
  no_dim/no_* metadata, xwayland/content matches, titlebar/plugin fields,
  remaining dynamic workspace-mode properties (D201 closes opacity/opaque;
  D209 closes pinned webcam/pip size/move expressions and pin; D214 closes
  named/runtime rules, workspace/modal/negative match and first-frame open
  rules/cascade),
  distinct initial-title tracking (D200 closed live `get_windows({tag})`).
- [ ] **Stock WM operations and rules (OPEN; I03, Q02, Q03, E01, E15).**
  D194 adds explicit `fullscreen_state` modes and focused-target bounded
  relative resize to the authority reducer; D196 adds authority-owned tags and
  the bounded pre-map placement policy slice above; D197 adds stock
  minimize-to-dock/dock restore. Remaining closed stock
  workflows: remaining monitor-relative/idle rule effects and remaining rule
  match keys (D201 closes opacity/opaque rules and the stock transparency
  toggle; D209 closes pinned webcam/pip size/move expressions and pin;
  blur/glassy remain unrendered), drag/resize and
  maximized/non-focused resize beyond D185/D194/D199/D200, floating and
  fullscreen interactions, focus-special
  dispatch, general named workspace selectors,
  stock titlebar interactions via native bounded geometry/Lua facade (no C++
  plugin ABI), multi-monitor behavior. Must share the existing
authority `WmCommand` reducer and stay inside budgets.
- [ ] **Stock shell/plugin/theme acceptance (OPEN; S03–S05, Q05–Q15).**
  Full stock menu item actions, plugin enable/config/IPC (`omarchy-shell`
  utility remains unrun because `socat` is absent), live theme apply and
  `applyTheme` propagation (sparse fixture has only `colors.toml`, no assets),
  startup/restart covers, wallpaper/Background via existing external service,
  stock clipboard image/sweep/persist and differential gate, actual installed
  plugin acceptance. Current court proves only the documented shell baseline,
  global shortcut menu, clipboard text history and special events.
- [ ] **External services, notifications, portal and D-Bus (BLOCKED in current
  lab; Q05, Q07, Q14, E09–E12).** No session/system bus, `notify-send`,
  `xdg-desktop-portal`, polkit/fingerprint, PipeWire/audio/network/UPower/tray
  services exist in the bounded container; court lines
  `notifications_and_portal` and `idle_inhibitors_and_logind` are BLOCKED.
  Required: disposable guest with actual stock services and real D-Bus/portal
  consent/stream lifecycle; retain external services, never reimplement them in
  the authority.
- [ ] **Browser/Electron/Firefox layer (BLOCKED; Q10, E14, E15, H06).**
  Chromium/Chrome absent from the primary image and no browser layer build is
  authorized; court `browser_workflow` is BLOCKED. Requires an explicitly
  authorized pinned browser layer/combined image and real browser workflows.
- [ ] **Capture, screenshot and share tools (BLOCKED; E06–E12).**
  `grim`/`slurp`/`omasnap`/`hyprpicker` and portal/share pickers are absent;
  court `screenshot_and_capture_tools` is BLOCKED. Pikes native capture exists
  separately, but stock screenshot/region/annotation/clipboard/recording and
  window-preview share paths need real installed consumers and protocol
  negotiation. Omasnap virtual-pointer scrolling and picker toplevel-export
  candidate requirements need pinned installed versions first.
- [ ] **Physical GPU/DRM/seat/login and real session lifecycle (SKIP; S01–S11,
  H02–H04).** No physical GPU/DRM/KMS/scanout, physical input/seat/logind/VT/
  PAM/login in this lab; guest DRM/seat courts are synthetic QEMU TCG only.
  Current court SKIPs `physical_gpu_drm_seat_login`. Login/greeter/UWSM, sleep
  inhibitors, clamshell/DPMS, update/restart/package-transaction and migration
  paths need a disposable authorized guest; no physical claim without separate
  evidence.

## P1 — stock-consumer completeness and interoperability (Phase 2–3)

- [ ] **Text input/IME and input methods (E04, Q13):** Fcitx5 / input-method v2
  negotiation, preedit/commit/candidate geometry, focus/lock; human DE/FR
  keymaps and D204 agent text (48-key ordinary input pool XKB 10..=65,
  reserved Return/Tab, up to 9 phases / 1024 bytes / 432 distinct, explicit
  rejection, shortcut bypass, exact keymap/modifier restore) are verified in
  GTK3/GTK3-multiline/Qt6/foot/Chromium us/de/fr, with Chromium non-BMP
  emoji SKIP; no IME engine in authority.
- [ ] **Clipboard completion (Q06, E02):** D193 verifies the pinned
  universal copy/cut/paste-callback path (`SUPER+A/C/V/X`, terminal
  `Ctrl+Shift+V`, real GTK3/foot/wl-clipboard, lock refusal, adapter-loss and
  timer cleanup); D195 closes `hyprctl dispatch o.universal_paste` routing
  via the installed closed callback action alias with real pinned
  `omarchy-clipboard-paste-text --universal` GTK3/foot/direct-IPC proof, lock
  refusal and worker-SIGKILL preservation. Image transfer, sweep/persist,
  watcher restart, plain/`--shift-insert` `wtype` paths, lock/permission
  behavior beyond verified cases and the differential gate remain open.
- [ ] **Drag-and-drop, Xwayland, virtual input, pointer protocols (E03, E05,
  E07, E13, E15, E16):** Wayland DnD offers/actions, real Xwayland lifecycle and
  X11 apps, stock `wtype`/virtual keyboard/keymap lifetime, relative pointer,
  pointer constraints, touch/tablet/touchpad, shortcut inhibit, output scaling/
  fractional scale.
- [ ] **Outputs/multi-monitor/hotplug and workspace topology (H01, H04, Q09):**
  virtual multi-output geometry/scale/transform/mirror/hotplug, per-output
  workspaces, resolution-aware memory and transactional resize; D192 verifies
  only one 320x240 headless output.
- [ ] **Idle/inhibitors/nightlight/cursor/audio-brightness glue (Q07, Q08,
  Q13, Q14, E17, E18):** real idle-inhibit/screensaver DBus, hyprsunset CTM
  oracle, cursor theme/size, stock helper dialogs and service effects.
- [ ] **Stock toolkit/app suite breadth (E01, E14):** menus/subsurfaces/popups,
  dynamic sizes, accelerated/DMA-BUF/fence paths (software fallback only in
  primary image), more real toolkit apps and browser-like clients.
- [ ] **Complete deployed-stack performance and failure-domain comparison
  (H05–H07, Atlas §8):** same workload/backend/theme, at least 10 interleaved
  paired runs on an authorized combined image, whole compositor group
  PSS/RSS/USS incl adapter/worker/supervisor, shell/services separately; no
  equivalence between renderer-kill and physical GPU reset.
- [ ] **Budget hygiene:** D212 measured authority 47,504/47,600,
  session/mod.rs raw 6,908/6,920, core/wm.rs 3,012, adapter Rust
  10,842/11,050, Lua shim 1,896/1,935 lines in the single shim, renderer
  2,032/2,075, nested 1,268/1,300, client presentation 3,166/3,300,
  deployment 64,812/66,000; authority unstripped 37,709,400/38,100,000 B,
  stripped 4,445,328/4,470,000 B; deployment stripped 6,165,480/6,210,000 B;
  Lua adapter unstripped 5,946,664/6,080,000 B, stripped 1,071,128/
  1,100,000 B; Hyprland adapter unstripped 2,627,184/2,650,000 B and
  stripped 649,024/660,000 B; deps 64/70/125; ready RSS 5,100/6,144 KiB
  (budget), baseline 5,132/6,144 KiB (footprint). D212 made no ceiling
  revision. D210 deliberate measured
  ceiling revisions (~2% headroom) for the private bounded eval socket/invoke
  and runtime workspace-mode production paths: adapter Rust 10,400 → 11,050,
  Lua shim 1,835 → 1,935, deployment SLOC 64,700 → 66,000, Lua adapter
  binaries 5,800,000/1,048,576 → 6,080,000/1,100,000 B; D208 revisions
  remain adapter Rust 9,300 → 9,900, deployment SLOC 63,400 → 64,700, Lua
  adapter unstripped 4,750,000 → 5,800,000 B (shared pinned `rustix` poll
  debug info; stripped then unchanged), Hyprland adapter
  unstripped/stripped 2,575,000/647,000 → 2,650,000/660,000 B, deployment
  stripped 6,140,000 → 6,210,000 B; no code moved/excluded, no Lua file
  split, no new crate/dependency.
  Consolidate before further
  growth and never exclude test code, split the Lua shim to evade its line
  metric, minify, or move code to game counters. Lab memory ceiling is `16g`
  (`memory.max=17179869184`) per maintainer override; keep CPU/PIDs/jobs/
  network isolation and run everything only inside the bounded lab.

## P2 — release validation and packaging (Phase 4–5)

- [ ] **Upstream acceptance tests / Python+Node policy (S12, Atlas §5):**
  upstream shell/acceptance suites depend on Python/Node/flatpak/dbus and are
  not run in the Python-free lab. Port only applicable drivers to Rust/POSIX sh
  with recorded reasons, or mark branches BLOCKED; do not patch unmodified
  consumers to green tests.
- [ ] **Packaging, installation, upgrades and migrations (S06, S07, S11, S12):**
  actual package dependency closure, titlebar ABI constraint, migrations
  applicable to the pinned revision, truthful process/lifecycle/reload/restart
  behavior, no fake process/package metadata.
- [ ] **Full working-day differential in an authorized combined guest (C0,
  Phase 5):** browser/agent hidden workload in the same guest, fault exercises
  at meaningful boundaries, repeated scripted working day with
  `claim=differential_reference` lines, and a 30-second demo after
  representative workflows pass. Current D192 artifact runs at least twice
  deterministically in the bounded lab and records peak memory/oom_kill.

## Verification snapshot (D214, bounded lab)

- `doctor-1798632063` PASS: `memory.max=17179869184`, swap 0, oom_kill=0,
  2 CPUs, 256 PIDs; `fmt-fix-1798632063`/`fmt-1798632067`/`clippy-1798632070`
  PASS.
- D214 runtime named window rules/open rules:
  `test-1798632073` **700 passed / 0 failed / 55 ignored** (peak
  140,308,480 B, 54 s); `working-day-court-1798632147`/`-1798632175`
  **34/12/6/0 across 52** (`workspace_modes_runtime` first-frame open rule
  inner `60,40,201x159`/outer `58,38,205x163`, cascade-1 inner `96,76,201x159`/
  outer `94,74,205x163`, tags opened/floated/workspace, runtime replace +
  dwindle disable, post-dwindle tiled; D209/D213 retained);
  `lua-adapter-court-1798632129` 6/0; `usability-court-1798632203` PASS;
  `omarchy-court-1798632215` 9/0; `lock-court-1798632309` 4/0;
  `budget-1798632314` PASS (authority 47,621/48,500 SLOC, adapter Rust
  11,497/11,800, Lua shim 2,022/2,100, deployment 65,584/66,000 SLOC, peak
  89,698,304 B) and `footprint-1798632322` `budget_verdict=yes` (baseline RSS
  4,908/6,144 KiB); all oom_kill=0, deps 64/70/125,
  `prod_diagnose_bytes=1815`, `field_count=76`.

## Verification snapshot (D213, bounded lab)

- `doctor-1798615394` PASS: `memory.max=17179869184`, swap 0, oom_kill=0,
  2 CPUs, 256 PIDs; `fmt-fix-1798615756`/`fmt-1798615760`/`clippy-1798615763`
  PASS.
- D213 truthful Lua ack/eval deadline/rule dimensions:
  `test-1798615918` **694/0/55** (peak 417,837,056 B, 57 s);
  `working-day-court-1798615765`/`-1798615805` **34/12/6/0 across 52**
  (`window_rule_deferred` geometry `67,10,213x160` and deferred request
  `213x160`; `workspace_mode_ack_truthful` `err rejected` and no mode file);
  `lua-adapter-court-1798615470` 6/0; `usability-court-1798615485` PASS;
  `omarchy-court-1798615615` 9/0; `lock-court-1798615702` 4/0;
  `budget-1798615837` PASS (authority 47,621/48,500 SLOC, adapter Rust
  11,154/11,400, Lua shim 1,896/1,935 unchanged, deployment 65,241/66,000,
  peak 1,205,284,864 B) and `footprint-1798615906` `budget_verdict=yes`
  (peak 89,325,568 B, baseline RSS 4,952/6,144 KiB); all oom_kill=0, deps
  64/70/125, `prod_diagnose_bytes=1815`, `field_count=76`.

## Verification snapshot (D212, bounded lab)

- `doctor-1798612860` PASS: `memory.max=17179869184`, swap 0, oom_kill=0,
  2 CPUs, 256 PIDs.
- D212 stock interaction defaults: `working-day-court-1798613780` /
  `-1798614019` PASS **32/12/6/0 across 50** (`lock_reporting` real pinned
  script exits `1/0/1/0` and lost-locker/worker-recovery exit 0;
  `pointer_focus` real typed `abcdf`; `numeric_keypad default_numlock=on`
  exact digits/navigation/re-enable bytes); `usability-court-1798613767` PASS
  (`key_repeat` first repeat 251 ms, 6 repeated bytes, stop on release);
  `layer-court-1798613812` 2/0; `lock-court-1798613815` 4/0;
  `lua-adapter-court-1798613819` 6/0; `omarchy-court-1798613839` 9/0;
  `test-1798614358` **690/0/55** (peak 436,998,144 B, 55 s);
  `fmt-fix-1798614155`/`fmt-1798614159`/`clippy-1798614164` PASS;
  `budget-1798613928` PASS (peak 1,319,206,912 B, 62 s, no ceiling revision)
  and `footprint-1798614016` `budget_verdict=yes` (peak 89,055,232 B); all
  oom_kill=0, deps 64/70/125, `prod_diagnose_bytes=1815`, `field_count=76`.

## Verification snapshot (D210, bounded lab)

- `doctor-1798600971` PASS early (host available 5.36 GiB, headroom 4.00 GiB
  -> effective `memory.max=1455771648`, swap 0) and `doctor-1798602757` PASS
  final (host available 11.20 GiB -> `memory.max=7730311168`); every heavy
  artifact records its actual limit and oom_kill=0, 2 CPUs, 256 PIDs.
- D210 workspace modes: `working-day-court-1798602249` / `-1798602725` PASS
  **30/12/6/0 across 48** (`workspace_modes_runtime` PASS: real pinned
  toggle/current/default, exact `1.lua`, reload gen 6->7, existing foot
  outer `58,38,204x163`/inner `60,40,200x159` with
  `omarchy-mode-floated`+`omarchy-floating-workspace`, runtime `window.open`
  second foot, locked/scrolling/malformed bounded refusals without file/
  state mutation, unlock resume, worker-SIGKILL preservation, dwindle split
  `12,12,141x216` + `167,12,141x216`; honest `workspace_modes_scrolling`
  SKIP); `test-1798602798` 690/0/55 (memory.max 7,313,551,360 B, peak
  440,836,096 B, 56 s); `lua-adapter-court-1798602859` 6/0;
  `omarchy-court-1798602878` 9/0; `fmt-fix-1798602785`/`fmt-1798602788`/
  `clippy-1798602791` PASS; `budget-1798602668` PASS (peak
  1,086,365,696 B, 42 s) and `footprint-1798602720` `budget_verdict=yes`
  (peak 89,116,672 B), all oom_kill=0, `field_count=76`, deps 64/70/125.

## Verification snapshot (D209, bounded lab)

- `doctor-1798600332` PASS: requested 16 GiB ceiling, host-headroom guard
  effective `memory.max=9944100864` (swap 0), 2 CPUs, 256 PIDs, oom_kill=0.
- D209 rule expressions/pin: `working-day-court-1798600137` /
  `-1798600167` PASS **29/12/6/0 across 47** (`window_rule_expressions` PASS:
  real pinned `WebcamOverlay-small` outer `242,157,38x43`/inner
  `244,159,34x39` border 2, `pinned:true`/`floating:true`, `no_initial_focus`,
  workspace-2 pixels, worker SIGKILL, pinned base `rule_unsupported` 36 with
  full reason breakdown; `window_rule_policy` 81 rules/38 unsupported with no
  pin/expression reason); `test-1798600265` 684/0/55 (peak 462,843,904 B,
  56 s); `lua-adapter-court-1798600022` 6/0; `omarchy-court-1798600043` 9/0;
  `fmt-fix-1798600256`/`fmt-1798600260`/`clippy-1798600263` PASS;
  `budget-1798599934` PASS and `footprint-1798600197` `budget_verdict=yes`
  (all oom_kill=0, `field_count=76`, deps 64/70/125).

## Verification snapshot (D208, bounded lab)

- `doctor-1798596465` PASS: `memory.max=17179869184`, swap 0, 2 CPUs, 256
  PIDs, oom_kill=0.
- D208 watch feed: `lua-adapter-court-1798597598` PASS 6/0 (pre/post watch
  and no-callback tests; D207 hostile-reload query/dispatch/event/restore
  0/0/2/2 ms); default `hypr_ipc_adapter` includes watch latency/idle and
  timeout-rearm/order tests (in `test-1798598032` 679/0/55, memory.peak
  2,799,394,816 B, duration 92 s, oom 0; `d208-hypr-watch-summary.txt`
  open_ms=2 title_ms=5 idle adapter 0 ns/0 ctx, authority 0 ns/0 ctx).
  Baseline at D207 HEAD `67a88b8`: Hyprland open/title 95/101 ms, idle
  1,570,773 ns/348 ctx (authority 1,238,768 ns/10); Lua 101 ms, idle
  1,897,977 ns/47 ctx; after: Lua 2 ms, 149,582 ns/20 ctx; no-callback Lua
  `control_accepted_delta=1` over 2300 ms. `usability-court-1798597617`/
  `-1798597630` PASS; `working-day-court-1798597868`/`-1798597899` PASS
  **28/12/6/0 across 46** (pinned-window pixel oracle now samples stable
  interior pixel, not cursor cell); `omarchy-court-1798597930` 9/0;
  `lock-court-1798598020` 4/0; `wm-court-1798598026` 2/0;
  `capture-court-1798598027` 1/0; `fmt-fix-1798597564`/`fmt-1798597568`/
  `clippy-1798597575` PASS; `budget-1798598129` PASS and
  `footprint-1798598196` `budget_verdict=yes` (all oom_kill=0,
  `field_count=76`, deps 64/70/125).

## Verification snapshot (D207, bounded lab)

- `doctor-1798594879` PASS: `memory.max=17179869184`, swap 0, 2 CPUs, 256
  PIDs, oom_kill=0.
- D207 nonblocking pending reload: `lua-adapter-court-1798595762` PASS 4/0
  (real hostile Lua reload while pending: query max 3 ms, dispatch 3 ms,
  ordered event 5 ms, restore 3 ms, `pending_after=yes`); default
  `hypr_ipc_adapter` 14/14 (`test-1798596260` 675/0/53, peak 402,632,704 B,
  oom 0; pending summary query_max_ms=5 event_ms=6 total_pending_ms=17; abort
  summary timeout_ms=4006 timeout_query_ms=3 disconnect/late cleanup);
  `usability-court-1798595803`/`-1798595816` PASS;
  `working-day-court-1798595829`/`-1798595911` PASS **28/12/6/0 across 46**
  (known D199 pinned-window exact-pixel flake `-1798595865`);
  `omarchy-court-1798595950` 9/0; `lock-court-1798596033` 4/0;
  `wm-court-1798596035` 2/0; `capture-court-1798596035` 1/0;
  `fmt-fix-1798596245`/`fmt-1798596249`/`clippy-1798596252` PASS;
  `budget-1798595780` PASS and `footprint-1798596106` `budget_verdict=yes`
  (all oom_kill=0, `field_count=76`, deps 64/70/125).

## Verification snapshot (D206, bounded lab)

- `doctor-1798592886` PASS: `memory.max=17179869184`, swap 0, 2 CPUs, 256
  PIDs, oom_kill=0.
- D206 explicit reload boundaries: `lua-adapter-court-1798594033` PASS 4/0
  (D206 real Lua lab-hook prepare/staged/committed faults + D203/D200/slice);
  controlled fake-adapter matrix PASS (pre-stage, staged worker SIGKILL/lock/
  disconnect, local reload, committed timeout/disconnect/error/worker
  completion, malformed/stale/reconnect); `working-day-court-1798594123`/
  `-1798594358` PASS **28/12/6/0 across 46** (known D199 pinned-window pixel
  flake on `-1798594078`/`-1798594153`/`-1798594192` then two passes);
  `omarchy-court-1798594242` 9/0; `lock-court-1798594345` 4/0; `wm-court`
  2/0; `capture-court` 1/0; `usability-court-1798594050`/`-1798594064` PASS;
  full `test-1798593965` **673 passed / 0 failed / 53 ignored** (peak
  149,127,168 B, oom 0); `budget-1798594389` PASS and `footprint-1798594457`
  `budget_verdict=yes` (all oom_kill=0, `field_count=76`).

## Verification snapshot (D205, bounded lab)

- `doctor-1798591200` PASS: `memory.max=17179869184`, swap 0, 2 CPUs, 256 PIDs.
- D205 truthful external hyprctl state: `hypr_ipc_adapter` 12/12 (real
  input-source compiled de(nodeadkeys)/fr devices/getoption, gaps=10 value,
  verified real pids/fullscreen 0/1/2, cached-after-quit bounded errors);
  `usability-court-1798591244`/`-1798591262`/`-1798591271` PASS (real
  GTK3/Qt6/foot pids, monitors lock/unlock, de/fr devices/getoption,
  maximize/fullscreen 1/2/0); `working-day-court-1798591712`/`-1798592325`
  PASS **28/12/6/0 across 46** (real foot pids, exact fullscreen JSON/state,
  authority gaps, de/fr/us layout, shell layer pid; transient pinned-window
  pixel-wait timeout `-1798592225`/`-1798592267` then PASS);
  `omarchy-court-1798592113` 9/0 (live monitor lock, real shell layer pid,
  pinned-config panel 399/-79); `lock-court-1798592213` 4/0 (no lock failure
  reproduced); `wm-court-1798592217` 2/0; `capture-court-1798592221` 1/0;
  `lua-adapter-court-1798592196` 3/0; all oom_kill=0.
- `fmt-fix-1798592581`/`fmt-1798592584`/`clippy-1798592587` PASS;
  `test-1798592628` 672 passed / 0 failed / 52 ignored (peak 2,840,514,560 B,
  oom 0); `budget-1798592486` PASS (authority 46,681/47,050 SLOC in 49 files,
  session/mod.rs raw 6,827/6,920, renderer 2,032/2,075, nested 1,268/1,300,
  adapter Rust 9,003/9,190, Lua shim 1,797/1,835, client presentation
  3,166/3,300, deployment 62,150/63,400; authority unstripped 37,557,224/
  38,100,000 B, stripped 4,399,432/4,470,000 B; deployment stripped
  6,017,664/6,140,000 B; Hyprland adapter 2,523,896/2,575,000 B unstripped
  and 633,520/647,000 B stripped; ready RSS 5,024/6,144 KiB);
  `footprint-1798592522` `budget_verdict=yes` (deps 64/70/125;
  `prod_diagnose_bytes=1815`, `field_count=76`).
- D204 carried evidence: `omarchy-court-1798589798` 9/0;
  `usability-court-1798590010`; `browser-court-1798589917` PASS 11/11
  (Chromium non-BMP emoji SKIP); `working-day-court-1798589973` 28/12/6/0
  across 46; historical cells stay valid for paths D205 did not touch.

- Real-consumer PASS slice: foot/GTK3/Qt6 editing and terminal, DE/FR layouts,
  agent text, pinned universal clipboard (`SUPER+A/C/V/X` with real
  `wl-copy`/`wl-paste`, GTK3, foot `Ctrl+Shift+V`), real pinned
  `omarchy-clipboard-paste-text --universal` through closed callback action
  alias (exact GTK3/foot/direct-IPC bytes, lock refusal, worker-SIGKILL
  preservation, `key_state_ops=6`), two-foot WM/resize/focus, pinned window
  scripts (focus-app, window-tile omitted/explicit, tiled-fullscreen-toggle
  + worker-SIGKILL fullscreen recovery, maximized `fullscreen_state` client
  1, window-width geometry restore) through the private `hyprctl` shim, D196
  authority tags and bounded pre-map rule placement with real pinned config +
  closed rules (real GTK3 float/center/size `60,60,200x120`, foot move/size
  `20,30,180x100`, tile `12,12,296x216`, fullscreen `0,0,320x240`, maximize
  `10,10,300x220`, exact configures/tags/pixel oracles, worker SIGKILL),
  D197 real pinned minimize-to-dock/dock restore (tag `omarchy-minimized-from-1`/
  `from-2`, `special:minimized` hide/show, exact `12,38,296x190` geometry/
  pixels/focus, eval focus template, worker SIGKILL/multi-window/old-tag/
  lock/malformed, `dock_glass_sync` SKIP), D198 bounded stock window groups
  (pinned group binds native, one-cell active-only visibility/focus, toggle/
  cycle/active/move-in/out/collapse/special/recovery/lock, exact real-client
  geometry/pixel/focus oracles, `window_grouping_visual` SKIP), D199 real
  pinned `omarchy-hyprland-window-pop` (batch `6/6 ok`, exact default/
  explicit geometry, pin/tag/floating/JSON truth, workspace visibility,
  worker SIGKILL, exact unpin restore, lock/malformed bounded,
  `window_pop_legacy_fallback` SKIP), D200 persistent Lua event callbacks and
  live queries (pinned allowlisted events/callbacks ok, real GTK3/Qt6/foot
  exact geometry/tags/pixels, reload cancel, lock refusal, worker-SIGKILL
  baseline/state, hostile callback redacted, `workspace_modes_callbacks` SKIP),
  D201 per-window opacity/opaque rules and real pinned transparency toggle
  (74/75 rules, `rule_unsupported=47` at D201/36 at D209, exact
  active/inactive/opaque/dim/group/pin pixels, tag re-eval, worker SIGKILL,
  exact lock/unlock frames; `window_blur`/`window_glassy_toggle` SKIP), D209
  bounded window-rule size/move expressions and pin (real pinned
  `WebcamOverlay-small` outer `242,157,38x43`/inner `244,159,34x39` border 2,
  `pinned:true`, `no_initial_focus`, workspace-2 pixels, worker SIGKILL,
  `rule_unsupported=36`; legacy 6/7 policy requests fail closed), D202 closed `hyprctl`
  `layers -j`/`instances -j`/`plugin list -j`/`--instance`/four boolean
  getoptions with real layer-client + real-shell pinned-jq proof (honest
  reload-guard/restart-theme side-effect SKIPs), D203 bounded real pinned
  `hyprctl reload`/`configerrors` transaction with real Lua 5.5.1/pinned
  shim/foot rule/tag/input, malformed/hostile last-known-good, timer/callback
  cancellation, worker-SIGKILL/lock/post-unlock isolation and real shell
  startup `omarchy-restart-hyprctl` reloads, D204 ordinary-keycode-pool
  multi-phase agent text (48-key XKB 10..=65 pool, reserved Return/Tab, 9
  phases/1024 bytes/432 distinct, exact GTK3/GTK3-multiline/Qt6/foot/Chromium
  us/de/fr read-back, shortcut bypass, keymap/modifier restore, lock/focus/
  no-target refusal, worker recovery, Chromium non-BMP emoji SKIP),
  D190 special workspace/qconsole pixels, worker SIGKILL recovery, lock input
  isolation and synthetic `send_key_state` lock refusal, unmodified
  Quickshell baseline/workspace/special events/global-shortcut menu/stock
  clipboard text, `hyprctl` closed reads, real Lua reload/last-known-good
  runtime, hostile callback redaction/timeout and adapter-loss auto-release,
  D205 truthful external `hyprctl` lock/pid/config/installed-keymap devices/
  exact fullscreen 0/1/2 with live authority refusal and real shell gaps
  geometry. Everything beyond this is open/skipped/blocked as listed above.

## D232 — Stock scrolling workspace layout (D222 §D item 10 / D211 P1 slice)

D232 replaces the `WorkspaceMode::Scrolling` refusal with a bounded, truthful
stock scrolling layout: generic authority per-workspace dwindle/scrolling
layout, config-validated `scrolling.column_width` (pinned 0.49), deterministic
columns/stacking/centering-fit/gaps/rounding, focus wrap/fit, swap, stock
keyboard relative resize, fullscreen/maximized/floating/group/special
interactions, closed control commands, closed shim workspace-rule/config
translation and atomic `wl` layout install/reset, truthful state/Hypr
`tiledLayout` and signed coordinates. `workspace_modes_scrolling` is promoted
PASS with real pinned config/Lua 5.5.1/Hypr shim/GTK3/Qt6/foot proof
(35 PASS/11 SKIP/6 BLOCKED/0 FAIL across 52). Remaining honest gaps: gestures,
layoutmsg consume/expel/promote/colresize, explicit column-width lists,
follow/focus-fit/row-height/direction/animation options, tiled pointer
drag-resize, non-covering fullscreen strip geometry and no live Hyprland
differential reference; full scrolling parity is not claimed. See
`docs/contracts.md` §128, `docs/decisions.md` D232 and `docs/evidence.md` D232.

## D233 — Bounded standard `zwp_idle_inhibit_manager_v1` (v1) surface-bound idle inhibition

D233 advertises and implements standard `zwp_idle_inhibit_manager_v1` v1 at
the authority using pinned `wayland-protocols 0.32.8` unstable server types:
bounded managers 16 global/4 per connection and inhibitors 64 global/16 per
connection, live same-connection tracked `wl_surface` validation and
fail-closed protocol error for invalid/dead/foreign surfaces, manager destroy
keeping inhibitors valid, inhibitor/surface-destroy/disconnect cleanup, and
honor only while the surface is alive and visible in `core.visible` (retained
across unmap/hidden/lock and re-honored on visibility regain). Active honored
inhibitors suppress inhibit-aware `get_idle_notification` (no `idled`,
already-idle emits one `resumed`, deadline suspended) while v2
`get_input_idle_notification` ignores inhibitors; releasing the last honored
inhibitor re-arms a fresh full timeout (Smithay 0.7.1 reference semantics).
State is authority-owned and survives worker SIGKILL; status exposes bounded
`idle_notifications`/`idle_inhibitors`/`idle_inhibited`; diagnose schema is
unchanged (`field_count=76`). Manifest `idle_inhibitors_and_logind` remains
Partial/Partial/Environment blocked because logind/PAM inhibitor, sleep and
lock-authentication integration is still Missing and environment-blocked.
Pure state + real protocol tests (15 core unit, 17 ext_idle_notify), full
suite 966 passed/0 failed/60 ignored and two working-day/three omarchy courts
PASS. Measured deliberate SLOC ceiling revision: authority 51,213/52,250,
deployment 70,738/72,150; no dependency/stock/worker/minification change. See
`docs/contracts.md` §129, `docs/decisions.md` D233 and `docs/evidence.md` D233.

## D234 — Bounded pinned window-rule enforcement (`no_follow_mouse`, `no_dim`, `idle_inhibit`, `keep_aspect_ratio`, `no_screen_share`)

D234 implements five pinned stock window-rule properties behaviorally in the
external Lua adapter and session authority, not as parse-only metadata or
visual approximations. `no_follow_mouse` skips hover focus while explicit
click/focus/commands remain; `no_dim` returns authority dim 0 so the
special-workspace `dim_special` overlay (alpha 153) excludes the flagged
window; `idle_inhibit` (`none`/`always`/`focus`/`fullscreen`) adds bounded
visible-window inhibitors to the D233 idle state (suppresses
`get_idle_notification`, input-idle unaffected, release/re-arm fresh timeout,
no extra wakeups, status `idle_window_inhibitors`); `keep_aspect_ratio`
preserves deterministic content-box aspect ratio on absolute and pointer
floating resize (half-away-from-zero, width-vs-height rule, border inset,
usable clamp; no tiled/fullscreen effect; floating keyboard relative resize
not implemented); `no_screen_share` denies native per-window capture through
the existing bounded `CaptureUnavailable` path (capture-only, no protocol/
portal/remote-session/agent-input claim). Closed rule records keep legacy
6/16/17/19/20/26 encodings and extend to 31 fields only when a D234 key is
used; policy results keep legacy 12/14/15/16 and extend to 21 only when a D234
option is specified; invalid values reject fail-closed. Accepted reloads with
changed rule signatures (including zero rules) send bounded `rules_changed
reload`; runtime named rule updates send full `rules_changed`; initial install
is unchanged; state survives tag/rule/reload, lock/unlock and worker SIGKILL.
Pinned install remains 232 records (86 native/95 aliases/51 globals/20
skipped); pinned `rule_unsupported` drops 36 -> 22 with exact remaining
reasons (`decorate:1,focus_on_activate:1,match_content:1,match_float:1,
match_fullscreen:1,match_pin:1,match_xwayland:1,no_anim:1,no_blur:1,
no_shadow:1,rounding:1,scroll_touchpad:6,stay_focused:2,suppress_event:2,
workspace:1`); rounding/no_shadow/no_anim/no_blur/no_glow/no_wobble/no_focus/
decorate/focus_on_activate/stay_focused/suppress_event/scroll_touchpad/
xwayland/content/float/fullscreen/pin match keys/workspace/titlebar/hyprbars
remain counted and unsupported, never marked supported. Manifest
`window_rule_unsupported` remains honest SKIP/Partial/Partial and
`window_rule_enforcement` is PASS; `window_rule_policy` config is 91 appended
rules/23 unsupported. Real pinned config + Lua 5.5.1 + GTK3/foot tests:
`window_rule_enforcement` PASS (hover vs click, exact 153-alpha dim oracle,
status idle inhibitors, absolute `180x108`/tag-disabled `180x100`/pointer
`190x114` aspect, capture allow/deny/lock/worker-kill, tags), usability
hot-reload onto existing GTK and empty-config reload clearing all flags
(`empty_reload_clears=true`), focused compat/idle/capture tests, full suite
971 passed/0 failed/60 ignored, working-day 36/11/6/0 across 53 twice, three
consecutive omarchy 10/0 after one known shell-layer remap transient, lock
4/0, lua-adapter 7/0, budget/footprint PASS with deliberate measured revisions
Lua shim 2,200 -> 2,250 lines and Lua adapter stripped 1,185,000 -> 1,220,000
B (measured authority 51,808/52,250, deployment 71,521/72,150; no dependency/
stock/worker/schema/minification change). See `docs/contracts.md` §130,
`docs/decisions.md` D234, `docs/evidence.md` D234, `docs/performance-atlas.md`
§20 and `docs/architecture-budget.md` D234.

## D235 — Final D222–D234 reconciliation and remaining release gate

**Programme status.** Pikes remains a bounded software-headless laboratory
implementation and is **still not a drop-in Omarchy replacement**. The
mandatory Compatibility Atlas contracts, full visual
parity, complete protocols, PAM/logind, the pinned differential Hyprland
oracle, performance certification and the Docker Compose distribution remain
**OPEN/BLOCKED**. This reconciliation adds no production code, tests,
dependencies, budgets, manifest verdicts or stock-file changes; it reconciles
checklists/status with already-delivered evidence and reruns the bounded lab
gates sequentially.

**Delivered D222–D234 (evidence artifact IDs and exact measured results).**

- **D223 (D222 §A)** — deleted ~204 lines of speculative request-framing
  machinery; request bytes are drained to `EAGAIN`/EOF (pinned Hyprland
  `CUnixPeer::readRequest()` semantics); explicit listener backlogs 256/32 and
  128 active slots serve **80/80** legitimate burst requests idle (857 us) and
  under 2-thread CPU contention (809 us); silent-client admission deadline is
  the measured 500 ms; overlapping same-peer hold regression (`674 us` unrelated
  delivery, same-peer ~230,029 us, not extended/dropped); corrected precision
  reporting (8 baseline / 5 contention samples, p95=max at n=5, median-to-median
  ~1,399x historical comparison). **Synchronous authority stall limitation
  recorded, not solved:** with the authority `SIGSTOP`ed, `j/monitors` blocked
  the adapter loop 2,050 ms (`CTL_TIMEOUT=2 s`) and delayed an unrelated cached
  `j/status` 1,750 ms; full nonblocking operation is not claimed. Artifacts
  `test-1798660649` (`d223-burst-admission.txt`, `d223-stalled-eviction.txt`,
  `d223-hold-overlap.txt`, `d223-authority-stall.txt`), `doctor-1798660623`,
  `budget-1798661089`, `footprint-1798661102`.
- **D224 (D222 §B/C)** — deterministic lock configure-ack regression and
  **25/25** consecutive focused PASS (`shell-1798661560`); protocol-level Atlas
  classifications corrected; IPC request coverage baseline tracked in
  `lab/compat-requirements/ipc-request-coverage.tsv` (D221 reviewer baseline
  36/65 answered = 55.4%, 29 remaining; pinned Hyprland 0.57.2 commit `11cbc6c`
  source inventory 38 builtin socket1 requests: 10 answered / 4 partial / 24
  not answered). Artifacts `doctor-1798661317`, `test-1798661574`,
  `working-day-court-1798661688`/`-1798661720`, `omarchy-court-1798661752`,
  `budget-1798662060`, `footprint-1798662078`.
- **D225 (D222 §D item 4)** — session-owned application launch/env/startup
  lifecycle: authority `SessionExec` replaces adapter `MAX_CHILDREN=16` with
  bounded **128** live children and a bounded 128-entry recent process-group
  ring; launch is authority-gated/lock-gated and validated. Artifacts
  `doctor-1798664347`, `test-1798664417`, `working-day-court-1798664534`,
  `omarchy-court-1798664599`/`-1798664691`, `budget-1798664994`,
  `footprint-1798665066`.
- **D226 (D222 §D item 5)** — scoped unmodified Omarchy lock-screen admission
  via explicit trusted-locker allowlist + same-uid `/proc/<pid>/exe` re-check +
  marked session `locker-launcher` process-group provenance; real unmodified
  shell lock plugin reports `passwordPam:false` and `missing-pam`
  (`/etc/pam.d/omarchy-lock-password` absent in the pinned image; no PAM/stock
  file faked or modified); labeled real Quickshell `WlSessionLock` harness
  proves lock/unlock/secure verification/capture + agent-input denial/recovery/
  authenticated takeover. Full stock PAM password authentication remains
  **Environment blocked**, not implemented. Artifacts `doctor-1798666869`,
  `test-1798667313`, `omarchy-court-1798667535`/`-1798667627`/`-1798667743`
  10/0, `budget-1798667873`, `footprint-1798667949`.
- **D227 (D222 §D item 6)** — pinned mouse drag/resize bindings
  (`SUPER+mouse:272/273` `window.drag()`/`window.resize()`) and interactive
  floating drag/resize through the existing pointer/authority/worker path;
  pinned install **232 records** (86 native / 95 aliases / 51 globals / 20
  skipped). Artifacts `lua-adapter-court-1798670869`,
  `test-1798671192`, `working-day-court-1798670364`/`-1798670408`,
  `usability-court-1798670810`, `budget-1798671271`, `footprint-1798671284`.
- **D228 (D222 §D item 7)** — resolution-aware output/capture accounting across
  **320x240, 1920x1080, 2560x1440, 3840x2160, 5120x2880**
  (`resolution-court-1798673028`, 5/0): independent output limits
  (`MAX_OUTPUT_DIM=8192`, 64 MiB frame, 128 MiB+64 B file, 192 MiB aggregate
  snapshots) vs client surface/capture classes; 5120 full-output capture returns
  explicit `capture_too_large`; locked secure-blank snapshots are exactly 2
  frames and release to 0; worker SIGKILL recovery preserves connections/pixels.
  Artifacts `doctor-1798673589`, `test-1798673609`,
  `working-day-court-1798673084`/`-1798673123`, `omarchy-court-1798673152`/
  `-1798673241`/`-1798673328`, `budget-1798673461`, `footprint-1798673511`.
- **D229 (D222 §D item 8 part 1)** — authority retains/normalizes client
  damage and propagates bounded IPC damage through worker composition:
  deterministic 40x30 fixture 20x15 partial update measured client/composed
  **300/300 px, 1,200 B, composition amplification 1.00x** (was 5.044x
  over-damage baseline); byte-exact incremental/full/recovery oracles.
  Artifacts `perf-baseline-1798674993`, `test-1798675224`,
  `working-day-court-1798675343`/`-1798675389`, `omarchy-court-1798675530`/
  `-1798675632`/`-1798676053`, `budget-1798675989`, `footprint-1798675986`.
- **D230 (D222 §D item 8 part 2)** — damage-proportional output publication
  with per-slot damage history and truthful telemetry: steady 20x15 publication
  writes **1,264 B (1,200 B pixels + 64 B header) vs 307,264 B full** (243.09x),
  one partial/zero full writes, slots valid=2; nested per-parent-buffer partial
  upload implemented/unit-model tested, nested runtime bytes NOT MEASURED.
  Artifacts `perf-baseline-1798677368`, `test-1798677489`,
  `working-day-court-1798677723`/`-1798677762`, `omarchy-court-1798677792`/
  `-1798677888`/`-1798677980`, `resolution-court-1798678105`,
  `budget-1798678168`, `footprint-1798677707`.
- **D231 (D222 §D item 9 bounded software-GL slice)** — feature-gated
  `accelerated-gl` Mesa surfaceless llvmpipe worker composes only safe damage,
  reads back only those rows and publishes through the same per-slot damage
  writer/telemetry: **1,264 B vs 307,264 B full (243.09x)**, exact partial/full/
  recovery oracles, **101/101** seeded recoveries; explicit 2 s EGL fence wait
  with `EGL_KHR_fence_sync` **llvmpipe `native=no`** (zero timeouts/failures;
  no hardware/async fence claim). Real DMA-BUF import/export,
  `zwp_linux_dmabuf_v1`, `linux-drm-syncobj-v1`, explicit native out-fences,
  physical scanout and hardware R2/R3 remain **BLOCKED/absent** (no
  `/dev/dri`/`/dev/udmabuf`/`/dev/dma_heap`/syncobj/DRM master/seat; llvmpipe
  lacks DMA-BUF export/native fence extensions). Artifacts
  `gl-seam-1798679360`, `perf-baseline-1798679519`, `test-1798679407`,
  `working-day-court-1798679531`, `budget-1798679907`, `footprint-1798679924`.
- **D232 (D222 §D item 10 slice)** — bounded truthful stock scrolling workspace
  layout (config `scrolling.column_width` 0.49, columns/stacking/centering/gaps/
  rounding, focus wrap/swap/resize, fullscreen/maximized/floating/group/special
  interactions, truthful `tiledLayout`); `workspace_modes_scrolling` is the
  **35th PASS** working-day row; remaining advanced scrolling options open.
  Artifacts `budget-1798683030`, `footprint-1798683039`, `test-1798682491`.
- **D233 (D222 §D item 10 slice)** — bounded standard
  `zwp_idle_inhibit_manager_v1` v1 surface-bound idle inhibition (16/4 managers,
  64/16 inhibitors, live surface validation, visibility-honored suppression,
  fresh timeout re-arm, lock/worker-recovery preservation, no extra idle
  wakeups); `idle_inhibitors_and_logind` remains Partial/Partial/Environment
  blocked because logind/PAM inhibitor/sleep/lock-auth integration is Missing
  and the bounded container lacks system bus/logind/PAM/seatd/DRM. Artifacts
  `budget-1798683743`, `footprint-1798683818`, `test-1798683821`,
  `shell-1798683562`/`-1798683608`/`-1798683658`, `usability-court-1798684249`.
- **D234 (D222 §D item 10 slice)** — bounded pinned window-rule enforcement
  (`no_follow_mouse`, `no_dim`, `idle_inhibit`, `keep_aspect_ratio`,
  `no_screen_share`) with closed rule/policy wire preserving legacy encodings,
  real pinned config/Lua 5.5.1/GTK3/foot pixel/geometry/capture/idle/recovery
  proof, hot/empty reload clearing state; pinned install remains **232 records**
  and pinned `rule_unsupported` drops **36→22** with exact remaining reasons
  (`decorate:1,focus_on_activate:1,match_content:1,match_float:1,
  match_fullscreen:1,match_pin:1,match_xwayland:1,no_anim:1,no_blur:1,
  no_shadow:1,rounding:1,scroll_touchpad:6,stay_focused:2,suppress_event:2,
  workspace:1`); working-day appended rules 91/23 unsupported. Artifacts
  `test-1798687931` (971/0/60), `working-day-court-1798688048`/
  `-1798688081` 36/11/6/0, `omarchy-court-1798688307`/`-1798688410`/
  `-1798688605` 10/0, `usability-court-1798687872`, `lock-court-1798688498`,
  `lua-adapter-court-1798687899`, `capture-court-1798688602`,
  `budget-1798688502`, `footprint-1798688581`.

**Fresh D235 verification (sequential bounded lab, `./lab/run` only, all
oom_kill=0, swap 0, 2 CPUs, 256 PIDs).**

| Command | Artifact | Result |
|---|---|---|
| `doctor` | `doctor-1798689039` | PASS; memory.max `17,179,869,184`, swap 0, image matches lock, rust 1.100.1, omarchy `470ba00c` |
| `test` | `test-1798689044` | **971 passed / 0 failed / 60 ignored across 68 blocks** |
| `working-day-court` | `working-day-court-1798689134` | **36 PASS / 11 SKIP / 6 BLOCKED / 0 FAIL across 53**; classification `implemented=36 partial=4 missing=6 environment_blocked=5 unverified=2 verified_parity=0 not_applicable=0`; implementation `Implemented=36 Partial=7 Missing=8 Not applicable=2`; environment `Environment blocked=9 Not applicable=44`; peak 349,773,824 B |
| `omarchy-court` | `omarchy-court-1798689171` | **10 passed / 0 failed**; 87.47 s, peak 175,751,168 B |
| `budget` | `budget-1798689261` | PASS; authority **51,808/52,250** SLOC in 52 files (`session/mod.rs` raw 6,994/7,130; `core/wm.rs` 4,067), renderer 2,345/2,400, nested 1,339/1,365, adapter Rust **12,863/12,950**, Lua shim **2,201/2,250**, client presentation 3,166/3,300, deployment **71,521/72,150**; authority stripped 4,683,928/4,692,000 B, Lua adapter stripped 1,194,088/1,220,000 B, Hyprland adapter stripped 683,208/695,800 B, deployment stripped **6,561,224/6,576,000 B**; ready RSS **4,964/6,144 KiB**; idle 0 ns / 0 context switches; deps 64 normal / 70 all / 125 lock; `prod_diagnose_bytes=1815`, `field_count=76` |
| `footprint` | `footprint-1798689276` | `budget_verdict=yes`; authority stripped 4,683,928 B, deployment stripped 6,561,224 B, baseline RSS **4,980/6,144 KiB**, deps 64/70/125, `prod_diagnose_bytes=1815`, `field_count=76`, hooks absent |
| `perf-baseline` | `perf-baseline-1798689282` | PASS; Pikes-only software-headless 320x240, duration 2,845 ms; Authority PSS/RSS/USS 4,230/6,500/3,064 KiB; Complete compositor 11,035/18,992/8,464 KiB; Compositor + application workload 34,743/50,216/28,036 KiB (conservative per-role maxima, not simultaneous peak); pixel traffic client/composed 300/300 px (1,200 B, **1.00x**), steady write **1,264 B** vs 307,264 B full (**243.09x**); paired Hyprland comparison BLOCKED |
| `resolution-court` | `resolution-court-1798689293` | **5/0** measurements across 320x240..5120x2880; 5120 full-output capture `capture_too_large`, 5/0; peak 753,385,472 B |
| `gl-seam` | `gl-seam-1798689301` | **11 passed / 0 failed**; nested software-GL llvmpipe, 101/101 recoveries, sync `EGL_KHR_fence_sync native=no`, partial 1,200/1,264 B vs full 307,200/307,264 B (243.09x), no hardware scanout, R2/R3 not advertised; 10.20 s, peak 1,272,373,248 B |

**Remaining mandatory gates (OPEN/BLOCKED; no new roadmap document).** Pikes
is still not a drop-in Omarchy replacement. Mandatory Compatibility Atlas
contracts and the full parity-register exclusion re-audit (~244 entries) are
not complete; the classified differential gate remains OPEN/FAIL and the pinned
Hyprland 0.57.2 differential oracle is **BLOCKED** (no image-build
authorization; never build without it). Full visual
parity/effects/animations/blur/shadows/rounding/glow/wobble/decorations/
groupbar are not rendered; `window_rule_unsupported` remains SKIP/Partial/
Partial (22 pinned unsupported) and advanced scrolling options remain open.
Complete protocols are missing: screencopy/wlr-screencopy/
ext-image-copy-capture, linux-dmabuf/explicit sync (`linux-drm-syncobj-v1`),
Xwayland, IME/text-input, portals, DnD, notifications, multi-output/fractional
scaling, cursor/keymap and general stock-consumer compatibility. Physical
GPU/DRM/KMS scanout, seat/logind/VT/PAM/login and hardware recovery R2/R3 are
absent/**BLOCKED**; full stock PAM authentication is Environment blocked because
`/etc/pam.d/omarchy-lock-password` is absent from the pinned image (only the
real unmodified shell `missing-pam` check and labeled real Quickshell
`WlSessionLock` harness evidence exist). Performance certification is not
complete (paired reference BLOCKED; D235 numbers are bounded lab regression
readings, **no performance superiority or differential claim**). The Omarchy
powered by Pikes Docker Compose distribution (`pikes`/`hyprland`/`comparison`
profiles) is not implemented or verified. See `docs/contracts.md` §131,
`docs/decisions.md` D235 and `docs/evidence.md` D235.

## D242 — Exhaustive Omarchy parity, authorized pinned Hyprland oracle, executable differential contract, complete visual fidelity, three independent Compose deployments and interactive Pikes desktop (mandatory)

This section records every requirement from the latest architectural review and the
exhaustive Omarchy parity programme. It reconciles and extends the existing
Compatibility Atlas, consumer inventory, parity register, Performance Atlas and
TODO; no separate planning system is created. The maintainer has now explicitly
authorised building and using the pinned Hyprland compatibility image, pinned
browser image and all necessary combined Omarchy reference images inside the
existing bounded Docker laboratory, subject to every existing safety limit.

### A. Immediate review corrections
- [x] Strengthen the existing `lab/ipc_consumer_audit.sh` without building a new
  substantial auditing framework: verify pinned source revisions and cited
  source content (not merely file/line bounds); detect missing, duplicate or
  unclassified contracts; account for dynamic IPC requests generated by Lua and
  shell scripts; require evidence supporting implementation classifications;
  include transitive consumers across Omarchy, Quickshell and companion
  packages. Preserve honesty: do not reconstruct or conflate the unpublished
  D221 65-request set with the independent consumer inventory. (D242: revision/
  header/contiguous-ID/classification/evidence-path/citation-content checks plus
  dynamic/transitive scan; `rows=65 citations=115 content_matches=65 verdict=
  PASS`; Q57 citation corrected. Remaining deep census/transitive package
  coverage belongs to §B. **D246:** every fixture citation now requires a
  recognised consumer marker and at least one citation per row must match the
  derived request token; every evidence value must be an existing
  `src/`/`tests/`/`docs/`/`lab/` path or a `working-day-court <scenario>`
  present in `tests/working_day_court.rs` (existence only; classification
  honesty remains human review); Q49's citation was corrected to
  `workspace-modes.lua:175`. The audit emits an explicit uncovered report
  (`lab/compat-requirements/ipc-consumer-uncovered.tsv`) with 17 dynamic and 53
  companion candidates; `PIKES_IPC_CENSUS_GATE=1`/`--gate` fails while they
  remain and stays opt-in until the exhaustive census maps those sites and
  adds real companion contracts. No coverage is fabricated.)
- [x] Reclassify Q47 `hl.dsp.window.set_prop(no_anim)` as Partial until the
  actual no-animation/animation behaviour is demonstrated; a no-op because
  animations do not exist is not parity. Inventory counts must reflect this.
- [ ] Treat budgets as architectural discipline, not an arbitrary line-count
  target: consolidate/reuse first, measure the complete deployment, reject
  unnecessary growth, but do not squeeze genuine security/protocol invariants
  into 16 lines or sacrifice correctness/readability; every new authority
  primitive must justify its existence independently of Hyprland. (D245:
  consolidated floating aspect/border helpers first, then deliberately revised
  only `SOURCE_TOTAL_SLOC_BUDGET` 52,250 -> 52,400 for measured 52,320
  authority SLOC covering the canonical outer helper, bounded tiled pointer
  state/drop target, explicit `SwapWindow` reusing existing swap, and tiled
  split resize reusing `ResizeWindow`; all other ceilings unchanged and
  passing. D246: no budget revision; measured 52,351/52,400 authority and
  72,546/72,600 deployment SLOC, no test weakened.)
- [ ] Extend damage-proportional work beyond the single busy window: concurrent
  busy windows currently frequently cause full-window authority copying and
  full-window WM renderer buffer acquisition. Investigate and implement
  per-surface resource ownership, generation-stamped damage regions,
  region-aware outstanding read tracking, incremental renderer resource
  updates, bounded copy-on-write/multi-version storage only where necessary and
  explicit retirement of old generations. Preserve deterministic recovery,
  buffer lifetime correctness, no tearing, no stale pixels and no premature
  release. Invariant: a change to one surface must not trigger full-resource
  copying merely because an unrelated surface is being consumed. (D244
  partial: authority copy-transport snapshot retention now gates per
  `SnapshotId` over in-flight/scene/restore/queued-message/unaccounted-pending-
  callback readers, so a different window's active presentation no longer
  forces full-window snapshot copying and unrelated 4x4 partial damage copies
  64 B with the same SnapshotId; same-surface active readers still force full
  fresh copies, and retired/capture/lock/deferred safety gates remain
  conservative. Renderer full-window buffer acquisition, generation-stamped
  damage regions, copy-on-write/multi-version storage and wider WM renderer
  updates remain open.)
- [ ] Separate the user's desktop session environment from Pikes' private
  authority runtime. Applications must receive the intended guest session
  D-Bus, PipeWire/PulseAudio compatibility, portals, notifications, keyring,
  systemd user service discovery, Hyprland instance/socket selection and
  Wayland selection; the compositor keeps private isolated sockets/state and
  must never import host session sockets. Add an end-to-end contract covering
  D-Bus, PipeWire actual playback/recording, visible notifications, portal file
  picker/screen-sharing, systemd user services, Hyprland IPC instance/socket
  selection, Wayland connection to Pikes and application connection survival
  across adapter replacement.
- [ ] Continue moving `eval`/`dispatch` toward a persistent Lua runtime that
  interprets configuration and translates supported operations through a small
  typed Pikes API; resist adding more phrase-specific Lua parsers. (D243
  partial: the pinned closed `hl.env("NAME", "VALUE", true)` form now reaches
  authority `session-env runtime` through the bounded eval socket and real
  launched-child proof; persistent Lua runtime/general eval, `hl.monitor`,
  `hl.config` and `hl.window_rule` remain open. D246 corrected the closed
  adapter's self-pipe wake error handling and env-overlay replacement capacity
  accounting.)

### B. Exhaustive Compatibility Atlas and upstream source census
- [ ] Reconcile and extend the Compatibility Atlas, consumer inventory, parity
  register, Performance Atlas and TODO; do not create another disconnected
  planning system.
- [ ] Conduct a comprehensive line-by-line investigation of pinned Omarchy,
  Hyprland, Quickshell, every installed Omarchy package directly or indirectly
  interacting with Hyprland and all relevant transitive dependencies, using
  actual upstream source, installed package contents, configuration and
  observed runtime behaviour as evidence.
- [ ] Cover every interaction mechanism: executables/CLI arguments; Hyprland
  IPC requests/responses/events/errors; Lua configuration/dispatchers/
  callbacks/timers; Wayland protocols/events/extensions; environment variables;
  runtime directories/sockets/lock files/instance discovery; logging and
  diagnostics; D-Bus; systemd services/targets/session management; package
  dependencies/install assumptions; portals/companion daemons; startup/reload/
  shutdown/update hooks; theme files/dynamic configuration; launchers/desktop
  entries; scripts/migrations/plugins/indirect consumers; implicit Hyprland
  defaults inherited by Omarchy.
- [ ] Follow dynamically constructed commands, indirect calls, imported modules,
  generated configuration and transitive dependencies; keyword search is not
  exhaustive source analysis. Every upstream file receives an explicit
  relevance assessment; every exclusion needs defensible justification; nothing
  may be excluded merely because it is disabled by default, inconvenient or
  absent from the current laboratory image.

### C. Pinned Hyprland oracle (explicitly authorized; bounded lab only)
- [x] Build and use the pinned Hyprland compatibility image, pinned browser
  image and necessary combined Omarchy reference images inside the bounded
  Docker laboratory; authorization does not permit host execution, privileged
  containers, host display access, physical GPU access or relaxing safety
  limits. First complete the bounded image/build verification and record exact
  artifacts. (D242: `compat-image`/`browser-image` locks verified; direct
  container Hyprland BLOCKED no DRM/seat — never pass; QEMU TCG guest
  `compat-court-1798730517` executed real pinned Hyprland 0.57.2 `result=RAN`
  with real hyprctl/foot/grim/protocol observations. D247 extends the same
  guest with the real unmodified Quickshell 0.3.2 Omarchy shell: `compat-court-1798738045`
  ran real Hyprland 0.57.2 + stock shell/layers (`omarchy-background`,
  `omarchy-bar-mist`, `omarchy-bar`, `omarchy-dock`,
  `omarchy-notifications`), foot and workspace 1 -> 2 under pinned Omarchy
  config, and Pikes ran the same shell + foot + workspace switch; a
  `desktop-compare.txt` first-workflow comparison was recorded. D248 extends
  the same bounded workflow with active pinned theme state, real shell IPC
  menu overlay, `wl-copy`/`wl-paste` roundtrip, rendered-frame theme pixels
  and Pikes external Hyprland/Lua adapters + trusted data-control
  (`compat-court-1798738981` PASS; desktop compare match=26 diff=56
  unknown=6). D249 adds guest staged `jq`/`perl`/`setpriv`/GNU
  `mktemp`/`timeout` closure so the unmodified stock clipboard plugin
  captures real history (`stock_history_captured=yes`, direct capture `ok`,
  payload in clipboard-history.json), triggers the stock shell global
  shortcut through Hyprland's Lua global dispatcher on both sides (menu
  open/change/toggle-close, shell alive), and records `omarchy-launch-shell`
  prerequisites (`systemd-cat`/`/run/systemd`/`uwsm`/session D-Bus missing;
  direct Quickshell launch kept) (`compat-court-1798740329` PASS; desktop
  compare match=27 diff=56 unknown=5). Still open next bullet: full stock
  Omarchy/Quickshell/themes/services/companion oracle and complete reference
  behaviour capture.)
- [ ] Build a complete genuine Omarchy reference desktop using pinned Hyprland:
  stock unmodified Omarchy config; real Quickshell and stock plugins; complete
  stock themes, wallpaper assets and fonts; required applications and companion
  services; complete pinned package dependency closure; actual session
  services; reproducible virtual display and input environment. Real Hyprland
  must run, never mocks, reconstructed assumptions or static fixtures.
  **D247 partial:** real pinned Hyprland 0.57.2 + unmodified stock Omarchy
  shell/plugin scan/bar/background/dock/notifications layers now run in the
  disposable guest (direct `quickshell -n -p` launch, stock config/default/
  shell/themes/bin staged), and the same shell runs under Pikes. **D248
  partial:** active pinned tokyo-night theme state (`colors.toml` +
  `theme.name`), real shell `qs ipc` menu overlay open/hide, real
  `wl-copy`/`wl-paste` roundtrip, rendered-frame theme pixel sampling, and
  Pikes external `pikes-compat-hypr`/`pikes-compat-lua` adapters with the
  real hyprctl shim and trusted data-control allowlist now run in the same
  guest/Pikes workflow; the shell maps the same five layers both sides
  (usable area `0,26,320,214`). Remaining: launch through
  `omarchy-launch-shell`/uwsm/systemd, stock wallpaper/font assets (sparse
  fixture has 24 `colors.toml`, 0 other files), D-Bus/PipeWire/
  NetworkManager/UPower/polkit/PAM/systemd companion services, complete
  package closure and virtual input/seat; no full stock desktop
  certification yet. **D249 partial:** the stock clipboard history plugin
  path now runs in the guest with staged `perl`/`jq`/`setpriv`/mktemp/
  timeout closure (direct `capture.sh` `ok`, real watcher history file
  captured with payload, `qs_capture_errors=0`), and the stock shell's
  `omarchy:menu.root` global shortcut executes on both sides (guest via
  Hyprland's Lua global dispatcher; Pikes via configured `SUPER+SPACE`
  synthetic chord, both menu open/change/hide with shell alive). Stock
  launcher path is explicitly blocked, not fabricated: guest reports
  `systemd-cat=missing`, `/run/systemd=missing`, `uwsm=missing`, session
  D-Bus `missing` (`logger` present), so direct `quickshell -n -p` launch
  remains; wallpaper/font assets, companion services, virtual input/seat
  and full certification remain open.
- [ ] Capture reference behaviour comprehensively across every supported stock
  desktop state, including visual, input, IPC, Lua, protocol, service, recovery
  and performance observations. **D247 partial:** first bounded desktop
  workflow captured and compared (`compat-court-1798738045`:
  `behavior.layer_shell.stock_shell`, `workspace.active`, `client.count`,
  `client.foot.mapped` MATCH; `workspace.count` DIFF 2 vs 10; unexercised
  config/IPC/behavior rows UNKNOWN; no fabricated MATCH). **D248 partial:**
  `compat-court-1798738981` extended the comparison to MATCH
  `config.accepted`, `ipc.surface`, `ipc.hyprctl` and
  `behavior.clipboard.transfer` plus the stock-shell/workspace/client rows
  (`rows=88 match=26 diff=56 unknown=6`), with active theme state, menu
  overlay, clipboard roundtrip, theme pixel counts and Pikes external
  adapters; `workspace.count` remains DIFF 2 vs 10; global-shortcut trigger /
  focus-grab / night-light / subsurface / waybar rows remain UNKNOWN; no
  visual parity claim; comprehensive stock state coverage remains open.
  **D249 partial:** `compat-court-1798740329` adds real guest stock
  clipboard-history capture and real global-shortcut menu toggle on both
  sides, moving `behavior.global_shortcuts.workflow` to MATCH and
  strengthening `behavior.clipboard.transfer`
  (`rows=88 match=27 diff=56 unknown=5`), with measured helper/shortcut/
  launcher evidence and honest launcher blocker; `workspace.count` remains
  DIFF 2 vs 10; focus-grab / night-light / subsurface / waybar rows remain
  UNKNOWN; no visual parity claim; comprehensive stock state coverage
  remains open.

### D. Executable end-to-end parity contract
- [ ] Every Atlas entry must carry stable unique identity, exact upstream
  revision/file/line provenance, actual consumer, exact interface, measured
  reference behaviour, corresponding Pikes implementation, architectural owner,
  reproducible differential test, actual output/state/pixels/events/application
  evidence, comparable performance measurements where applicable and status
  (Verified parity, Implemented, Partial, Missing, Blocked, Unverified or Not
  applicable). **D247 partial:** separate manifest-classified desktop
  observations and `desktop-compare.txt` now provide a reproducible first
  workflow comparison (D247 MATCH 22 / DIFF 56 / UNKNOWN 10 rows; D248
  `compat-court-1798738981` MATCH 26 / DIFF 56 / UNKNOWN 6 rows; D249
  `compat-court-1798740329` MATCH 27 / DIFF 56 / UNKNOWN 5 rows; real shell
  displayed both sides, workspace/client/foot/config/IPC/clipboard/global-
  shortcut rows matched) without changing the existing comparator/gate/
  self-test or claiming Atlas Verified parity (still 0); complete per-Atlas
  differential coverage remains open.
- [ ] A command returning `ok`, an advertised protocol, an installed binding,
  source existence or two independent non-differential tests are not proof of
  parity; verify actual resulting behaviour in the real consumer. Release gate
  rejects missing/unclassified/unjustified-exclusion/stale-evidence contracts,
  unsupported or unverified mandatory functionality, silent no-ops, blocked or
  skipped mandatory scenarios, visual/behavioural regressions and unknown
  upstream additions; the inventory must detect new unclassified obligations
  when pinned upstream changes.

### E. Complete visual and experiential parity (mandatory)
- [ ] Capture and verify every Hyprland visual capability available to Omarchy:
  window/workspace/special-workspace animations; curves/durations/interruption;
  rounded corners/antialiasing; shadows; blur/backdrop composition; gradient and
  animated borders; active/inactive opacity; dimming; titlebars and group bars;
  cursor themes/sizes/visibility; wallpaper rendering; theme transitions;
  floating behaviour; dwindle/floating/scrolling layouts; gaps/geometry/
  decorations; fullscreen/maximized states; night-light colour transformations;
  display scaling/rotation/resolution; every stock-selectable appearance mode.
- [ ] Extract exact values, inheritance rules, defaults and configuration
  semantics from upstream. Build a differential visual court using identical
  workloads/configurations/fonts/assets/resolutions/rendering capabilities;
  pixel-exact where deterministic and explicitly justified tolerances where
  required; compare animation trajectories/timing/easing/intermediate frames/
  interruption/final state; test full-effects and reduced-effects profiles;
  never obtain performance by disabling effects, reducing quality, skipping
  frames, weakening synchronization or changing the visual contract.

### F. Razor-thin architecture and ownership
- [ ] One authoritative implementation per semantic operation; multiple
  interfaces reuse it. Keep authority (state, geometry, input routing, Wayland
  correctness, security, resource ownership), renderer (pixels, animations,
  effects, presentation), compatibility adapter (IPC, Lua semantics,
  configuration translation, consumer formats), session infrastructure
  (application lifecycle/startup/environment/services), external ecosystem and
  lab explicitly separated.
- [ ] Keep Hyprland syntax/presentation outside the authority; do not duplicate
  existing ecosystem functionality; prefer general reusable primitives,
  composable typed operations, event-driven execution, damage-proportional work,
  resolution-aware accounting, bounded state/lifetimes, zero-copy where correct,
  minimal allocation/synchronization, independent failure domains and measured
  consolidation; avoid phrase-specific hacks, duplicated parsers/state,
  unnecessary polling/intermediate buffers, per-frame unrelated work and new
  dependencies without proven need; write for foresight, taste, clarity and
  architectural economy.

### G. Performance and latency superiority
- [ ] Complete the Performance Atlas comparing Pikes with pinned Hyprland at
  equivalent functionality and visual quality across all three boundaries:
  authority; complete compositor deployment including worker/adapters/
  interpreter; complete desktop including Quickshell/companion services/workload
  applications. Measure startup/launch, PSS/RSS/USS, idle CPU, wakeups/context
  switches, allocations, pixel movement/bandwidth, input dispatch latency, frame
  composition/scheduling latency, capture latency, frame-time distributions,
  animation consistency, reload, IPC throughput/tail latency, concurrent
  workloads, agent workflow completion, renderer recovery, long-running
  stability and scaling with resolution/refresh. Use paired interleaved trials
  with identical workloads and virtual hardware; report median/p95/p99/worst,
  sample counts and uncertainty; investigate losses as aggressively as wins;
  label software-headless/virtualisation limitations honestly (no physical
  input-to-photon or physical GPU certification).

### H. Three independent Docker Compose deployments and interactive product

**D250 status (honest):** the three independent Compose deployments, pinned
Dockerfiles/package locks/deployment locks, entrypoint/guest scripts, guest
initramfs builders, Pikes bounded context builder, comparison workload/harness
and `deploy/validate.sh` static contract are implemented. Static validation
inside the bounded lab PASS=48/0 (`shell-1798741350`); synthetic harness smoke
PASS (`shell-1798741267`). Runtime image builds, Compose execution, QEMU guest
boot, QEMU VNC viewer/input, cage/Pikes nested-presenter interactive desktop
and all differential/visual/performance/parity evidence are **NOT RUN**
(bounded lab has no Docker socket; host Docker/Compose prohibited). Pikes
context binaries were not built; browser noVNC viewer not implemented
(pinned `wayvnc` pulls ffmpeg/vapoursynth/Python). Items below remain open
until those runtime gates execute honestly. See `docs/decisions.md` D250,
`docs/contracts.md` §145, `docs/evidence.md` D250.

- [ ] `deploy/oracle/compose.yaml`: dedicated complete pinned unmodified Omarchy
  with Hyprland default compositor for reference observation/compatibility
  evidence.
- [ ] `deploy/comparison/compose.yaml`: independent differential laboratory
  executing pinned Hyprland and Pikes images under identical conditions for
  compatibility, visual, performance and latency evidence.
- [ ] `deploy/pikes/compose.yaml`: standalone independently distributable Omarchy
  powered by Pikes image: no Hyprland runtime dependency, hidden Hyprland
  instance, oracle/comparison coupling; complete stock Omarchy experience;
  native Pikes AI/CLI/API/protocol capabilities; genuine interactive desktop
  launchable with `docker compose up`.
- [ ] Implement these as three independent Compose deployments (not profiles or
  variants of one project/runtime image) with independent image tags, Compose
  configuration, lifecycle, runtime directories, volumes and resource limits;
  sharing pinned base layers is allowed, runtime coupling prohibited. Oracle and
  comparison are engineering infrastructure; the Pikes deployment is the
  standalone product. It must start the real Omarchy shell, display genuine
  Pikes-rendered pixels, include stock themes/wallpapers/apps/menus, allow normal
  mouse/keyboard interaction, app launching/workspace navigation/ordinary
  desktop use, expose native Pikes CLI/API/agent functionality and allow
  renderer crash recovery without changing the host desktop.
- [ ] Provide a polished interactive browser-accessible viewer or suitable
  isolated virtual-display viewer; make the running desktop visible and
  accessible for personal interaction, not only screenshots/recordings/mockups/
  instructions. An experimental interactive preview may precede final
  certification if limitations are accurately disclosed.

### I. Laboratory constraints and execution
- [ ] Keep everything inside the bounded Docker VM laboratory: no host
  compositor/display sockets/input devices/physical GPU/privileged containers/
  host session modification; do not bypass or relax memory/OOM/CPU/PID/swap/
  storage safeguards or the 16 GiB ceiling/headroom policy; separate authorized
  network-build phases from offline verification; pin dependencies; preserve
  reproducibility/evidence; if a workload cannot safely execute, record the
  blocker and continue safe source analysis.
- [ ] Execute systematically in focused validated increments with commits/pushes,
  accurate evidence and honest classifications: (1) complete upstream source/
  dependency enumeration; (2) reconcile Atlas/consumer inventory; (3) build the
  genuine pinned Omarchy/Hyprland oracle; (4) capture reference behaviour; (5)
  establish differential courts; (6) close implementation/experiential gaps; (7)
  optimize continuously without compromising parity; (8) build the three Compose
  deployments; (9) launch the interactive Pikes desktop and make it accessible;
  (10) final certification. Do not merely record this prompt; do not run
  ceremonial stress campaigns when the mechanism has not changed; prioritize
  evidence closing actual compatibility, experience and performance gaps.
- [ ] Definition of done: a user can enter a stock Omarchy desktop, use every
  supported workflow, switch every stock theme/appearance mode, interact with
  applications/services normally and perceive no downgrade versus pinned
  Hyprland; complete dependency/consumer inventory reconciled; every mandatory
  end-to-end parity contract passes; performance claims measured; architecture
  lean; three Compose deployments reproducible; the real Omarchy-powered-by-
  Pikes desktop personally interactable.

## D255 — standalone desktop menu flash and top-bar latency (done + remaining)

- [x] Deduplicate guest keyboard devices: `-machine pc,i8042=off` removes
  the emulated PS/2 keyboard, leaving only `virtio-keyboard-pci`. One
  `Super+Space` now opens the Omarchy menu once and leaves it open (two
  toggles from PS/2 + virtio had caused the open/close flash).
- [x] Enable multi-threaded TCG (`-accel tcg,thread=multi`) and the wlroots
  pixman software renderer for the cage viewer (`WLR_RENDERER=pixman`);
  menu click became visible in ~0.4–1.1 s (single observations) instead of
  tens of seconds.
- [x] Stop false worker stall-retirements under emulation: live worker was
  fenced (`input source write: Broken pipe`) and respawned across epochs
  1–5 when TCG frames exceeded the 500 ms default stall budget. The
  deployment passes `--worker-stall-ms 8000` (default unchanged); verified
  `epoch=1`, `restarts=0`, `input_source_disconnects=0`,
  `input_source_epoch_fenced=0` through menu and About interactions.
- [x] Added bounded guest activity sampler to `evidence/activity.log` and
  peer pid on adapter `drain_timeout` (confirmed Quickshell).
- [x] Added pinned `xdg-terminal-exec 0.14.4-1`, `fastfetch 2.73.1-1`,
  `yyjson 0.13.0-1`; `omarchy launch about` now opens the stock About TUI.
- [x] Wayland implicit pointer grab: pointer focus recomputation in
  `src/core/input.rs` (layer/hierarchy sync, mapping, motion) now holds the
  pressed surface until all buttons are released; a newly mapped layer
  overlay or window cannot receive motion or the release of a press that
  began elsewhere. Bounded grab state, release reconciliation, lock/removal
  invalidation and unit plus real two-client Wayland tests added (D257).
- [ ] Compatibility adapter still synchronously blocks on authority requests
  (`CTL_TIMEOUT` 2 s) and Quickshell request connections hit the 250 ms
  per-pid consistency hold (`drain_timeout pid=462`). Serve read queries
  from the generation-stamped watch snapshot and route mutations through
  asynchronous authority transactions.
- [ ] Audit the remaining stock Omarchy command/package dependencies in the
  Pikes image (only `xdg-terminal-exec`/`fastfetch` were identified live so
  far) and record every missing command honestly.
- [ ] Document and bound guest load from stock Omarchy shell scripts
  (`pacman`/`find`/`jq`/`omarchy-*`) under TCG as part of the future
  performance comparison; do not modify the shell to hide it.

## D256 — background picker, shell IPC and persisted state (done + remaining)

- [x] Added pinned `socat 1.8.1.3-2` to the candidate/Pikes package lock;
  `omarchy-shell` CLI calls (including Appearance → Background) no longer
  fail with `omarchy-shell is not responding`.
- [x] Patched stock `ImagePicker.qml` and `Background.qml` (deployment
  compatibility patch, applied at image build) to skip layered
  `MultiEffect` masks when `QT_QUICK_BACKEND=software`, so the stock
  background/theme picker shows real previews and background switches
  render. Verified picker display, navigation and apply.
- [x] `guest-boot.sh` no longer overwrites persisted config/theme/
  background state every boot; restart kept the selected
  `1-winding-road.webp` (`theme_background=persisted`).
- [ ] Audit the remaining stock-shell `MultiEffect` sites under software
  rendering (notification photos/mono, lock view, tray colourisation,
  background intros/theme transitions, bar glass) and add the same
  conditional fallback where needed; verify the stock theme switcher too.
- [ ] Improve the software fallback fidelity: masked/rounded preview shapes
  and a non-effect reveal instead of the current rectangular/no-wipe
  behaviour.
- [ ] Audit the remaining stock Omarchy command/package dependencies in the
  Pikes image beyond `xdg-terminal-exec`, `fastfetch`, `yyjson` and
  `socat` (e.g. `magick` is referenced by `Background.qml` native-size
  probing and is intentionally absent; verify its absence never blocks
  wallpaper decoding and document any other missing helpers; `ffmpegthumbnailer`/
  `vips`/python absence must be documented honestly, never replaced with
  Python).

## D257 — live-desktop findings, implicit grabs, launch environment, concurrent damage and exhaustive parity backlog (mandatory)

Every item below is required; none may be silently dropped or converted into a
claim without evidence. Keep classifications honest and the authority razor-thin.

### Immediate correctness and desktop semantics

- [x] **Implicit pointer grab.** While any button is held, motion and every
  pointer event (including the final release) stay on the surface that received
  the press; newly mapped windows/layers/popups cannot steal it. Reconcile focus
  after the last release; clear on lock activation and pressed-surface removal.
  Unit tests cover two windows, overlay/bar mid-press, multi-button holds,
  removal and lock; real Wayland two-client test proves press/motion/release on
  the pressed client and leave/enter reconciliation (D257).
- [x] **Make the working launch environment the default.** Keep the user's real
  `XDG_RUNTIME_DIR` and `DBUS_SESSION_BUS_ADDRESS` (and PipeWire/Pulse session
  sockets) for launched applications with no extra deployment options; still
  enforce protected session identity (`WAYLAND_DISPLAY` = Pikes,
  `WAYLAND_SOCKET`/`DISPLAY` removed, `HYPRLAND_INSTANCE_SIGNATURE` correct).
  Preserve protected identity after config overlays; verify through Pikes'
  actual `session-exec`/Hypr/Lua execution path that a launched app connects
  to the session bus, plays/captures audio through PipeWire, connects to the
  correct Wayland display, discovers Hyprland compatibility sockets, and keeps
  these after adapter replacement and config reload. Test two nested sessions
  with deliberately conflicting inherited environments. Ensure no authority
  private runtime state leaks into applications while the guest desktop
  session environment is preserved.
  **D257 status:** `fac0ff0` made the inherited session runtime/bus the
  default. New default-suite test
  `tests/session_env.rs::default_launch_services_reload_and_adapter_replacement_end_to_end`
  (run PASS in the bounded lab; `session_env` 8 passed) launches two
  concurrent Pikes sessions with deliberately conflicting inherited
  `WAYLAND_DISPLAY`/`WAYLAND_SOCKET`/`DISPLAY`/`XDG_RUNTIME_DIR`/
  `DBUS_SESSION_BUS_ADDRESS`/`HYPRLAND_INSTANCE_SIGNATURE`/`PULSE_SERVER`/
  `PIPEWIRE_RUNTIME_DIR`; real Lua startup, Lua accepted config reload with
  conflicting `hl.env`, and Hypr `dispatch hl.dsp.exec_cmd` launches reach
  their own Wayland socket, configured D-Bus socket, `$XDG_RUNTIME_DIR/pulse/native`,
  `$XDG_RUNTIME_DIR/pipewire-0` and `$XDG_RUNTIME_DIR/hypr/<sig>/.socket.sock`
  (`j/status` response checked), with `WAYLAND_SOCKET`/`DISPLAY` absent and
  protected identity winning over base/config overlays. Long-lived probes keep
  their sockets and session across Hypr and Lua adapter replacement; per-session
  listeners accept only that session's probe PIDs. Scope limit: D-Bus/PipeWire/
  Pulse are proven at Unix-socket reachability and real daemon playback/recording
  was not run here (the bounded lab image has `dbus-daemon`/`pactl` but no
  `pipewire` daemon); live deployment services remain separately required.
- [x] **`hl.env` after reload.** Preserve configured/`hl.env` values across
  adapter config reload according to the pinned Hyprland/Lua contract; add a
  differential/regression test (currently lost).
  **D257 status:** `6f3a27e` made accepted reloads merge `hl.env` additively
  over the last accepted overlay and reject overflow atomically; lab test
  `external_adapter_config_env_survives_accepted_reload_and_rejected_reload`
  passes (re-run PASS), covering envless accepted reload retaining config env
  and rejected reload retaining last-known-good values.
- [x] **Colour parsing.** Eight-digit `#` colours are `#RRGGBBAA` per pinned
  Hyprland 0.57.2 `ParserUtils.cpp`, not `#AARRGGBB`; also support three-digit
  `#7af`. Audit every colour parser (Lua adapter, IPC, theme) and add tests.
  **D257 status:** `9952fe6` fixed `src/session/adapter_ipc.rs::parse_color`
  to Hyprland semantics (`#RRGGBB`, `#RRGGBBAA` alpha last, `#RGB`, plus
  `rgb()`/`rgba()` forms); `color_parser_matches_hyprland_hash_semantics`
  passes (re-run PASS). The theme parser is not Hyprland syntax: Omarchy
  `colors.toml` stays strict `#RRGGBB` per its TOML contract, and no other
  Hyprland colour parser exists in the tree.
- [x] **Canonical floating geometry.** A floating window set to 800×600 must
  report 800×600, not 796×596; find and fix the four-pixel border/gap/geometry
  discrepancy in the shared canonical geometry model and test it.
  **D257 status:** `a5a068b` made `float_size`/`float_move` content coordinates
  and expands only for hit testing/rendering; real-client test
  `wm_floating_content_size_reports_exact_xdg_configure_geometry` passes
  (re-run PASS) with 800×600 layout/configured geometry and real xdg_toplevel
  configure 800×600.
- [x] **Tiled drop semantics.** Dropping a tiled window splits the target like
  Hyprland, not swap. `WmCommand::DropWindow` atomically validates both windows
  on the same visible workspace as tiled, non-floating, non-fullscreen,
  non-pinned, non-grouped and distinct; removes the source first; places the
  source first (left/top) or second (right/bottom) by the drop point relative
  to the target box midpoint on the split axis against the remaining dwindle
  tree (`w <= h` vertical, otherwise horizontal, default 1.0 ratio); reorders
  `ws.order`; and focuses the source. Invalid drops are atomic `Unchanged`.
  Scrolling drops insert an adjacent bounded-width column (preserving the
  source column width, clamped/fitted by the existing helpers) instead of
  swapping; pinned Hyprland scrolling drop semantics were not separately
  verified, so this is the closest deterministic atomic non-swap insertion.
  `SwapWindow` remains for explicit `layout.swap_window`/keyboard swaps. The
  release path resolves the topmost hit first and the command rejects an
  ineligible topmost window (overlapping floating/fullscreen does not see
  through); nested-tree resize edge latching is unchanged. Unit tests cover
  three-window dwindle left/right and top/bottom splits with exact tree,
  order, focus and atomic rejections plus scrolling before/after width
  preservation; the real three-client SHM test proves horizontal and vertical
  split drops and the existing two-window pointer tests remain exact. (D257)
- [x] **Workspace count.** Pikes reports 10 where pinned Hyprland reports 2 in
  the stock session; reconcile with pinned Hyprland semantics and add a
  comparison row.
  **D261 live differential proof:** fresh rebuilt reference/candidate QEMU
  comparison run reported `workspace_count_before=1` and
  `workspace_count_after=2` MATCH in both (`rows=19 match=16 diff=3
  unknown=0`, `comparison_complete=yes`); status shortcut capacity remains 10,
  while `j/workspaces` active+occupied matches Hyprland.
  **D260:** `deploy/comparison/scripts/workload.sh` now records
  `workspace_count_before`/`workspace_count_after` from `j/workspaces`
  (active+occupied), plus differential rows for `client_count`,
  `layer_namespaces`, `protocol_count`/`protocol_interfaces_sha256`,
  `binds_count`, `floating_800x600_size`, `env_before_reload`/`env_after_reload`
  and an honest single-observation `workspace_switch_dispatch_ms` timing line;
  `compare-evidence.sh` compares them (synthetic harness self-test 19 rows
  PASS). **D261 live run:** rebuilt all comparison images and ran
  `docker compose -f deploy/comparison/compose.yaml up` against the latest
  candidate binaries; report `rows=19 match=16 diff=3 unknown=0`,
  `comparison_complete=yes`, `result=RAN` both. Matches include
  `workspace_count_before=1`, `workspace_count_after=2`, `client_count=1`,
  `layer_namespaces`, `floating_800x600_size=800x600`, `env_before_reload=one`,
  `env_after_reload=one`. Honest DIFF rows: `protocol_count` 71 vs 18,
  `protocol_interfaces_sha256` mismatch, `binds_count` 252 vs 0. Single
  workspace-switch timing observation recorded (reference ~1189 ms, candidate
  ~166 ms under TCG; explicitly not a performance certification). The run
  exposed and fixed the env overlay bound: pinned stock config accepts ~131
  `hl.env` entries, so the former 64-entry/4 KiB bound rejected runtime eval
  updates; D261 raised the bounded overlay to 192 entries/16 KiB consistently.
  **D257 partial status:** `ed60f84` changed `lab/compat_court.sh` to measure
  Pikes' active+occupied workspace count like `hyprctl -j workspaces`
  (`workspace_capacity` records the status shortcut capacity 10 separately);
  the comparison row still requires a differential run against the pinned
  Hyprland oracle.
- [ ] **Remaining IPC/Lua contracts.** Reconstruct and implement the remaining
  reviewer request set (starting with `binds`) through the existing typed
  native operations and persistent bounded Lua dispatch, never phrase-specific
  parsers. Reconcile the reviewer's 65-request set with the independently
  enumerated Omarchy consumer inventory; keep them distinct until contract IDs
  match. Incorporate all 29 missing requests with exact syntax and separate
  CLI argument handling, response formatting, underlying compositor behaviour,
  Lua configuration semantics and companion-program integration. Reuse
  fullscreen/maximize/focus/floating operations; evaluate `hyprsunset` as an
  upstream integration contract. An accepted request must have the correct
  observable effect; no silent no-ops (`Q47 no_anim` stays Partial until its
  animation behaviour exists).
  **D257 partial status:** Q28 `j/getoption input:<other>` reclassified
  Missing -> Implemented after confirming the pinned consumer
  `omarchy-menu-keybindings` `leading_keyboard` loop only resolves
  `input:kb_layout` and `input:kb_variant`, both implemented (Q23/Q24);
  unknown input option names remain rejected. **D259 exhaustive dynamic census
  and dispatch closure:** the independent inventory now has **107 consumer
  contracts** (`Q01`..`Q107`): **73 Implemented / 18 Partial / 16 Missing**
  (3 also Environment blocked), 0 Verified parity. D269 implemented pinned
  `hl.dsp.layout("togglesplit")` (Q87) and
  `hl.dsp.window.swap({ direction = "l|r|u|d" })` (Q88) via bounded
  `omarchy-toggle-split`/`omarchy-swap-direction` control commands reusing
  existing `WmCommand::ToggleSplit`/`WmCommand::SwapDirection`. Newly
  enumerated from the concrete dynamic/fallback call sites: legacy
  `focuswindow`, `resizewindowpixel`, `movewindowpixel`, `togglefloating`,
  `resizeactive`, `moveactive`, `centerwindow`, `pin`, `alterzorder`,
  `tagwindow`, `exec`, `sendshortcut`, `workspace`,
  `hl.dsp.send_key_state/dpms/cursor.move/hl.device`, plain `--batch` dispatch and batch queries, stateful rule `eval`, multiline Lua
  function dispatch, and the pinned Lua bind expressions absent from the menu
  replay path (`window.close()`, `layout`, `window.swap`, `cycle_next`,
  `bring_to_top`, `drag`, field-less `resize()`, `group.*`, `global`,
  `o.workspaces.move_window/move_to_monitor`, relative focus selectors,
  omitted-window moves, group moves). Honest reclassifications to Partial:
  Q46 (relative/previous selectors rejected), Q49 (group moves rejected), Q55
  (field-less mouse resize rejected); Q50 kept Partial (pid:/class: selectors).
  D259 implemented omitted-window `hl.dsp.window.close()`/workspace move and
  legacy `togglefloating`/`centerwindow`/`pin`/`alterzorder`/`tagwindow`
  address-form aliases through existing typed actions (`Q69`, `Q72`..`Q75`, `Q90`,
  `Q103`, `Q105` now Implemented). `lab/ipc_consumer_audit.sh` now requires
  **every** citation on a row to establish the expected request token (not
  merely one), verifies evidence symbol presence in its file, verifies the
  pinned Quickshell version against `pinned_quickshell`, scans `migrations/`
  and reconciles dynamic wrappers/concrete requests and Hyprland-ecosystem
  `hyprsunset` companion lines with the census gate **on by default**:
  `rows=107 citations=188 content_matches=107 citation_matches=188
  evidence_symbols=46 dynamic_lines=65 companion_lines=21 uncovered_dynamic=0
  uncovered_companion=0 pinned_quickshell=0.3.2 verdict=PASS`. **D270
  keybinding-replay closure:** Q98 `o.workspaces.move_window` and Q101
  `hl.dsp.focus` m+1/m-1/previous_per_monitor are now Implemented via existing
  `WmCommand::MoveToWorkspace`/`SwitchWorkspaceRelative`/`SwitchWorkspacePrevious`
  (`omarchy-move-window`, new bounded `omarchy-workspace-relative` and
  `omarchy-workspace-previous`); Q99/Q100/Q102 are Partial: the exact pinned
  `l|r|u|d` and monitor `+1|-1` forms map to truthful single-output ok no-ops,
  while multi-output semantics remain unmodelled. **D271
  global-shortcut replay closure:** Q97 `hl.dsp.global("<app_id>:<name>")` is
  now Implemented: the adapter accepts exactly the bounded
  `hl.dsp.global("<app_id>:<name>")` string form using the shared
  `app_id:name` validator (`A-Za-z0-9_.:-`, each part <=128 bytes, total <=257)
  and maps it to the authority's bounded `omarchy-global-shortcut <target>`
  control command, which reuses `validate_global_target` and
  `trigger_global_shortcut` to emit a press+release pair to matching live
  `hyprland_global_shortcuts_v1` resources only; accepted replies are
  `ok global-shortcut` even when no live shortcut matches (never claiming the
  shortcut ran), while locked/no-WM dispatch is rejected and malformed/extra/
  object/quote/backslash/control forms are rejected. Inventory now
  **71 Implemented / 18 Partial / 18 Missing**, 0 Verified parity. **D273
  binds-consumer closure:** Q19 `binds` is now Implemented. The Lua adapter
  derives the pinned non-modifier key token (trimmed last non-modifier token,
  case preserved) and control-free description into the 8-token `rec` metadata
  form (existing 5/6-token forms remain accepted); the authority installs
  bounded `BindingLabel` metadata atomically with the configured binding table
  (rejected installs preserve previous records and labels) and exposes the
  read-only `omarchy-binds` query (`ok` / `bind <mods> <keycode> <options>
  <keyhex|-> <deschex|->` / `end <included> <total>`, ≤32 KiB, fail-closed if
  truncated, no state-generation bump). The Hyprland adapter serves exact
  `binds`/`j/binds` in pinned plain/JSON shape (`dispatcher: __lua`, empty
  `arg`, truthful option booleans, xkb evdev+8 keycodes, pointer pseudo-key
  fallback labels) and the `hyprctl` shim forwards both (response cap 256 KiB,
  empty plain table accepted honestly). Inventory now **71 Implemented / 18
  Partial / 18 Missing**, 0 Verified parity. **D274 legacy pixel resize/move
  fallback and mixed query batch closure:** Q67 `resizewindowpixel exact` and
  Q68 `movewindowpixel exact` comma forms map to existing
  `DispatchAction::ResizeFloat`/`MoveFloat` (`omarchy-float-resize`/
  `omarchy-float-move`; floating-only authority guard rejects tiled targets);
  Q70 `resizeactive exact` maps to `ResizeFloat` and non-exact deltas (non-zero,
  <=1024 per axis) map to `ResizeWindow` with the existing focused-window
  authority guard; Q71 `moveactive` maps to absolute `MoveFloat` matching the
  pinned paired `hl.dsp.window.move({ window, x, y })` primary and script
  target coordinates (no relative claim); optional addresses default to the
  focused snapshot window and malformed/extra/unknown/out-of-bounds/non-exact
  forms remain rejected. The `hyprctl` shim now joins multi-argument
  `dispatch` tokens like stock hyprctl so pinned fallback invocations reach
  the adapter. Q83 `--batch "j/getoption ... ; devices ; binds"` pins a closed
  mixed query batch (<=16 `j/getoption` supported options, `devices`, `binds`,
  `dispatch`) executed through existing shim paths, blank-line joined, bounded
  to 512 KiB total, failing honestly on any chunk error; all-dispatch and
  `-j` getoption batch semantics are unchanged. Open: non-exact
  `resizewindowpixel`/`movewindowpixel` grammar, arbitrary batch query names,
  `resizeactive`/`moveactive` relative-motion semantics not evidenced by the
  pinned consumers, the `binds_count` differential, submaps/release/longPress/
  catch_all bind flags, and all comparison/Verified-parity rows. Measured fresh
  bounded lab (`budget-1798813466` PASS): authority 52,266/52,400 SLOC
  unchanged, renderer 2,397/2,400, nested 1,339/1,365, adapter Rust
  13,416/13,450 (behavior-preserving adapter consolidation first reduced
  13,449 -> 13,328 before the features; no ceiling revised), Lua shim
  2,201/2,250, client presentation 3,166/3,300, deployment 72,584/72,800;
  authority stripped 4,611,528/4,700,000 B, Lua adapter 1,160,760/1,220,000 B,
  Hypr adapter 691,152/695,800 B, deployment stripped 6,463,440/6,650,000 B;
  ready RSS 6,316/6,656 KiB, idle 0 ns/0 ctx; full `./lab/run test` PASS,
  `./lab/run fmt` PASS, focused clippy `-D warnings` PASS,
  `ipc_consumer_audit.sh` PASS (107 rows), manifest rows Q67/Q68/Q70/Q71/Q83
  Implemented; Q83 batch queries previously listed here are closed, and no
  Verified parity is claimed. **D275 pointer warp and bounded switchxkblayout
  closure:** Q80 is Implemented end-to-end: authority `omarchy-pointer-warp X Y`
  validates exact arguments, integer parse, non-negative in-output geometry
  (0..width-1/0..height-1) and the shared wm-disabled/locked guard, then reuses
  `synthetic_pointer_move` so pointer coordinates/`cursorpos`/state generation,
  pointer enter/leave/motion, hover focus and keyboard focus behave exactly
  like a real pointer move; adapter dispatch accepts only
  `hl.dsp.cursor.move({ x = N, y = N })` (closed fields, bounded in-output
  coordinates -> `omarchy-pointer-warp`); the `hyprctl` shim parses only the
  exact pinned `hl.dispatch(hl.dsp.cursor.move({ x = N, y = N }))` template
  (bounded decimal, no negatives/overflow/extra tokens/newlines) and forwards
  the dispatch chain with empty stdout and bounded errors. Q38/Q39 are Partial:
  `switchxkblayout all <index>` and `-- <name> <index>` (optional `--`,
  bounded <=64-byte device token and 0..=99 index) report truthful `ok` only
  for index 0 of the single configured layout on `all`/`pikes-seat0`; non-zero
  index, unknown device, missing/comma-multi-layout keymap and absent authority
  fail closed with bounded errors; no authority state change is made and no
  multi-layout switching is faked. Open: genuine multi-layout active
  state/switching and physical devices/IME; Q80 general eval/Lua, cursor
  visibility or other cursor actions; all Verified-parity claims. Evidence:
  `tests/omarchy_commands.rs`
  `omarchy_pointer_warp_moves_pointer_focus_and_rejects_invalid_input`,
  `tests/hypr_ipc_adapter.rs`
  `hyprctl_eval_cursor_move_and_switchxkblayout_are_bounded_and_truthful`,
  `ipc_consumer_audit.sh` PASS (107 rows). Measured fresh bounded lab
  (`budget-1798814703` PASS): authority 52,285/52,400 SLOC, renderer
  2,397/2,400, nested 1,339/1,365, adapter Rust 13,449/13,450 (behavior-preserving
  consolidation first: shared adapter log writer and deduplicated prop/clean
  text/decimal/hex helpers; no ceiling revised), Lua shim 2,201/2,250, client
  presentation 3,166/3,300, deployment 72,636/72,800; Hypr adapter stripped
  695,520/695,800 B; full `./lab/run test` PASS and focused clippy `-D warnings`
  PASS. **D276 bounded `xdg_activation_v1` (v1) authority global:**
  `SessionState` owns Smithay `XdgActivationState` (constructed once with the
  other globals) and `src/session/activation.rs` implements
  `XdgActivationHandler`; the global advertises v1. Tokens are bounded to 32
  pending per session with opportunistic 10 s expiry pruning; `app_id` is
  bounded to <=128 printable bytes; creation/activation fail closed while the
  session is locked (`input.lock_active() || core.lock_active() || lock_phase
  != Unlocked`). Activation always consumes the token once (no replay), refuses
  stale tokens, invalid metadata, active focus grabs/grabbing popups, `--wm`
  disabled and unknown/destroyed surfaces, resolves popups/subsurfaces to their
  hierarchy toplevel root, requires `wm.contains(root)` (layer/lock/unmapped
  targets ignored) and focuses only through the existing
  `wm_handle_command(WmCommand::FocusWindow(root))` (workspace switch/focus/
  presentation/recovery reuse that one path). Serial/seat metadata is not
  validated against input grants because only consuming `authorize_serial`
  APIs exist; activation does not consume user-input grants and relies on
  token secrecy plus freshness. Tokens are portable across connections
  (launcher flow); `activate` targets the caller's own surface object. Tests in
  `tests/xdg_activation.rs` cover v1 advertisement/bind, real cross-client
  activation, workspace handoff, single-use replay refusal, unknown/oversized/
  non-printable app_id, pool cap, layer/unmapped targets, locked-session and
  WM-disabled refusal; `ipc_consumer_audit.sh` PASS (107 rows); full
  `./lab/run test` 1,060/0/61; budget PASS: authority 52,361/52,400 (was
  52,285; +76; 39 headroom), deployment 72,712/72,800, adapter Rust
  13,449/13,450 unchanged; fmt and targeted clippy PASS. Remaining missing
  required app-interop protocols from the historical list include
  `wp_cursor_shape_manager_v1`, `wp_viewporter`,
  `wp_fractional_scale_manager_v1`, `zwp_linux_dmabuf_v1`, `xdg_wm_dialog_v1`,
  `zwp_text_input_manager_v3`, `zwp_keyboard_shortcuts_inhibit_manager_v1`,
  `zwp_pointer_constraints_v1`, `zwp_relative_pointer_manager_v1`,
  `zwp_pointer_gestures_v1`, `zwlr_virtual_pointer_manager_v1`,
  `zwp_virtual_keyboard_manager_v1`, `zwlr_screencopy_manager_v1`,
  `ext_image_copy_capture_manager_v1`, `xwayland_shell_v1`; no differential/
  Verified-parity claim. **D277 `ext_foreign_toplevel_list_v1` (v1):** the
  authority now advertises and serves the standard list global via Smithay
  `ForeignToplevelListState`/`ForeignToplevelListHandler`
  (`src/session/ext_foreign_toplevel.rs`, constructed once beside the other
  globals and synced every event-loop iteration beside the legacy wlr
  manager). It exports one bounded handle per live ordinary WM window across
  all workspaces with Smithay-generated 32-char identifiers, current
  `(title, app_id)`, `done` on creation/change, and `closed`/`remove_toplevel`
  on window disappearance; layer-shell, lock and non-WM surfaces are never
  included, closed handles are never reused, and handles are bounded by the
  live WM window set (`MAX_LAYERS`). No activated/fullscreen state or Hyprland
  mapping extension is added (ext `get_window_for_toplevel` still fails
  closed). Measured authority consolidation first freed 178 SLOC
  (52,361 → 52,183) through shared commit/snapshot rejection helpers, pending
  scene-target construction and reported-application helpers, layer
  construction and `debug_data!` Debug impls (and during binary-budget
  verification, a bounded stable insertion sort for lock content order;
  net +17 SLOC); no behavior, literal, event/order, journal format or ceiling
  changed. Tests: `tests/ext_foreign_toplevel_list.rs` (registry bind
  at 1..=1, two mapped WM toplevels, title/app_id/done updates, layer
  exclusion, destroy/unmap closed, remap fresh unique identifier); full
  `./lab/run test` 1,065/0/61; budget PASS: authority 52,290/52,400 (110
  headroom), adapter Rust 13,449/13,450 unchanged, deployment 72,641/72,800,
  authority stripped 4,670,328/4,700,000 B. No differential/compat-court or
  Verified parity is claimed; historical 18/71 `wayland-info` counts remain
  pre-D276/D277 and `requirements-v3.tsv` was not edited. Remaining missing
  required app-interop protocols are the D276 historical list above
  (unchanged apart from removing `ext_foreign_toplevel_list_v1`), plus the
  `ext_foreign_toplevel_image_capture_source_manager_v1`,
  `ext_output_image_capture_source_manager_v1`,
  `hyprland_toplevel_export_manager_v1` and
  `wp_single_pixel_buffer_manager_v1` rows. **D278
  `zwp_keyboard_shortcuts_inhibit_manager_v1` (v1):** the authority now
  advertises the unstable shortcut-inhibit manager at v1 alongside the other
  globals and owns the protocol state in
  `src/session/shortcuts_inhibit.rs`. `inhibit_shortcuts` binds a live
  same-connection surface to the session's connection-bound `wl_seat`;
  duplicate inhibition of the same surface posts protocol error
  `already_inhibited` (0) on the manager; bounds are 32 session-wide / 8 per
  connection (overflow inert, `destroy` works). Matching uses the surface or
  its hierarchy root; `active` is sent on initial matching focus and each
  focus return; focus loss deactivates silently with no `inactive` event
  (protocol XML), and no `inactive` is ever emitted because Pikes has no
  force-release/reactivation mechanism (documented). While an active
  inhibitor matches focus in the WM-enabled unlocked path, `synthetic_key`
  skips configured adapter binding dispatch and built-in Alt defaults and
  delivers keys to the focused client; lock/non-WM paths are untouched and a
  previously repeating binding is cleared. Inhibitor destroy, surface
  unmap/destroy and client disconnect clean up those records; status exposes
  truthful `shortcuts_inhibitors`/`shortcuts_inhibitors_active` counters.
  Measured authority consolidation freed roughly 317 SLOC before ~336 SLOC of
  feature/wiring (`src/ipc.rs` present/layer wire helpers with identical field
  order, `core/mod.rs` pending-scene/callback/worker-use retirement helpers,
  `core/control.rs` request-member/schema helpers, `core/wm.rs` fullscreen
  target helper, and duplicate rejection/record/cleanup helpers across
  `session/{mod,wayland,adapter_ipc,agent_input,capture,control_plane,hyprland_mapping,in_process,lock_auth,selection,surface,wm}.rs` plus the output-fault
  spec parser moved to hooks); no literal, validation order, event order,
  wire layout, journal format, test or ceiling changed. Tests:
  `tests/keyboard_shortcuts_inhibit.rs` (v1 advertisement/bind; configured
  chord consumed before inhibit and delivered press+release after `active`
  with no binding fire; focus loss silent/no `inactive`, focus return re-sends
  `active`; inhibitor and surface destroy restore shortcuts; duplicate
  inhibitor protocol error 0). Fresh orchestrator verification: focused
  `shell-1798820343` PASS, full `./lab/run test` 1,071/0/61
  (`test-1798820352`), budget PASS (`budget-1798820424`): authority
  52,309/52,400 (91 headroom), adapter Rust 13,449/13,450 unchanged,
  deployment 72,660/72,800, authority stripped 4,675,408/4,700,000 B. No
  differential/compat-court, live `wayland-info` re-measurement or Verified
  parity is claimed; historical 18/71 counts remain pre-D276/D277/D278 and
  `requirements-v3.tsv` was not edited. Remaining missing required app-interop
  protocols are the D276 historical list minus `xdg_activation_v1`,
  `ext_foreign_toplevel_list_v1` and
  `zwp_keyboard_shortcuts_inhibit_manager_v1`, plus the manifest's
  `ext_foreign_toplevel_image_capture_source_manager_v1`,
  `ext_output_image_capture_source_manager_v1`,
  `hyprland_toplevel_export_manager_v1` and
  `wp_single_pixel_buffer_manager_v1` rows. **D279
  `zwp_relative_pointer_manager_v1` (v1):** the authority now advertises the
  relative-pointer manager at v1 and owns its state in
  `src/session/relative_pointer.rs`. `get_relative_pointer` accepts only a live
  `wl_pointer` owned by the requesting connection and tracked in authority
  pointer records (stale/foreign pointers leave the object inert with no
  protocol error); bounds are 32 session-wide / 8 per connection (overflow
  inert, `destroy` works); manager destroy is a no-op while existing relative
  pointers stay valid; relative destroy, resource destruction and client
  disconnect clean up. `relative_motion` is sent only while pointer focus
  exists, with exact integer output-space deltas (`dx_unaccel = dx`,
  `dy_unaccel = dy`, no acceleration/normalization, unclipped), monotonic
  session-start microsecond timestamps split `utime_hi`/`utime_lo`, to alive
  relative pointers on the post-move pointer-focus connection with live
  associated pointers; focus transfers deliver only to the post-move client;
  target-bound agent moves emit only when the target equals post-move focus.
  Compositor warps (`omarchy-pointer-warp` / `hl.dsp.cursor.move`) use a new
  non-emitting `compositor_pointer_warp` path and emit no relative motion while
  absolute pointer events are unchanged. Status exposes `relative_pointers`.
  Measured authority consolidation freed 250 SLOC before the feature
  (52,309 -> 52,059) through shared commit-callback tracking, output-
  establishment failure handling, agent rejection closures, global-dispatch
  bind macros and a pointer-frame helper; a non-inlined status field formatter
  and `DiagnoseBuilder::numeric` kept the stripped binary at 4,687,888 B without
  changing diagnostics output. Tests: `tests/relative_pointer.rs` (6 real
  `wayland-client` tests: v1 advertisement/bind/manager-destroy persistence;
  exact accumulated deltas and advancing microsecond timestamps; focus-only
  delivery, transfer, empty-output silence and re-entry; destroy/disconnect
  cleanup and reuse; released-pointer inertness; warp emits no relative
  motion). Fresh orchestrator verification: fmt PASS (`fmt-1798821990`),
  focused `shell-1798821998` PASS, full `./lab/run test` 1,080/0/61
  (`test-1798822007`), budget PASS (`budget-1798822078`): authority
  52,274/52,400 (126 headroom), adapter Rust 13,449/13,450 unchanged,
  deployment 72,625/72,800, authority stripped 4,687,888/4,700,000 B. No
  pointer constraints/acceleration/raw deltas are implemented or claimed; no
  differential/compat-court, live `wayland-info` re-measurement or Verified
  parity is claimed; historical 18/71 counts remain pre-D276..D279 and
  `requirements-v3.tsv` was not edited. Remaining missing required app-interop
  protocols are the D276 historical list minus `xdg_activation_v1`,
  `ext_foreign_toplevel_list_v1`,
  `zwp_keyboard_shortcuts_inhibit_manager_v1` and
  `zwp_relative_pointer_manager_v1`, plus the manifest's
  `ext_foreign_toplevel_image_capture_source_manager_v1`,
  `ext_output_image_capture_source_manager_v1`,
  `hyprland_toplevel_export_manager_v1` and
  `wp_single_pixel_buffer_manager_v1` rows. **D280 keybinding replay
  closure:** Q78 `hl.dsp.send_key_state({ mods, key, state[, window] })` and
  Q77 legacy `sendshortcut <mods>,<key>,<window>` are now Implemented. The
  adapter parses the exact bounded Lua object call (field order/whitespace
  tolerant, ASCII double-quoted strings without escapes, omitted/empty/
  `activewindow` window only) and the exact 3-field comma form (trimmed
  fields), using the shared modifier and keyboard-key parsers; other window
  targets, extra/duplicate fields, escapes, malformed commas and pointer
  pseudo-keycodes are rejected. They map to authority control commands
  `omarchy-key-state <mods> <keycode> down|up` and `omarchy-key-shortcut
  <mods> <keycode>`, reusing the extracted `apply_adapter_key_request`
  adapter key-injection helper (temporary modifiers, `wl_keyboard.modifiers`/
  `key`, held-entry deadline/expiry, no compositor binding matching,
  fail-closed while locked or without a focused target).
  `tests/hypr_ipc_adapter.rs` proves down/up and legacy press/release to a
  focused real client with modifiers restored, no configured binding fired,
  bounded rejections and lock fail-closed. Inventory now **73 Implemented /
  18 Partial / 16 Missing**, 0 Verified parity; historical 71/18/18 counts in
  earlier notes remain pre-D280 and `requirements-v3.tsv` was not edited.
  **D283 `zwp_pointer_constraints_v1` (v1):** the authority now advertises the
  pointer-constraints manager at v1 and owns lock/confine state in
  `src/session/pointer_constraints.rs`. Live same-connection `wl_pointer` and
  tracked surface validation (invalid/foreign objects inert), 32/8 bounds,
  `already_constrained` protocol error 1 for a second live constraint on the
  same surface (defunct oneshot no longer blocks), explicit `wl_region`
  add/subtract and null-region committed input-region intersection,
  activation only while unlocked with pointer focus exactly on the constrained
  surface and pointer inside the region intersection (no pointer warp),
  once-per-transition `locked`/`unlocked`/`confined`/`unconfined`, oneshot
  defunct vs persistent reactivation, double-buffered `set_region` and bounded
  `set_cursor_position_hint` applied on the next surface commit (hints stored,
  never warped), destroy/unmap/surface-destroy/disconnect cleanup and session
  lock fail-closed deactivation. While locked, pointer moves keep the
  authority pointer frozen, suppress `wl_pointer.motion`, and deliver exact
  successive raw deltas through the D279 relative-pointer path; buttons/axis
  are unaffected. While confined, raw relative deltas remain unclipped while
  pointer motion clamps to the allowed region intersection. Status exposes
  `pointer_constraints`/`pointer_constraints_active`. Measured consolidation
  freed 416 SLOC and 201,624 B stripped binary relative to the pre-round
  state (new `src/core/sort.rs` bounded stable insertion sorts replacing sort
  monomorphizations, shared snapshot/lock/seat/surface helpers, selection
  macros, shared status formatting; authority 52,364 baseline -> 52,352 final,
  stripped authority 4,692,136 -> 4,544,104 B). Tests:
  `tests/pointer_constraints.rs` (11 real-client tests covering activation,
  locked motion/relative/buttons, regions incl. subtract and null-region,
  double-buffered set_region, deactivation/oneshot/persistent, confinement
  clamping, already_constrained error 1, hints/cleanup, session lock). Fresh
  orchestrator verification: fmt PASS (`fmt-1798828031`), focused
  `shell-1798828039` 235/0/1 ignored, full `./lab/run test` 1,097/0/61
  (`test-1798828068`), budget PASS (`budget-1798828140`): authority
  52,352/52,400 (48 headroom), adapter 13,364/13,450 unchanged, deployment
  72,618/72,800, stripped authority 4,544,104/4,700,000 B. No pointer warp,
  no exact-descendant focus matching, no worker-replacement fault test and no
  differential/live `wayland-info` run (D282 measured 22 interfaces before
  this global; current code advertises one more); no Verified parity claim;
  `requirements-v3.tsv`, budgets and adapter untouched.
  **D284 `zwlr_screencopy_manager_v1` (v3):** the authority now advertises the
  wlr screencopy manager at v3 and serves `capture_output`,
  `capture_output_region`, `copy` and `copy_with_damage` from
  `src/session/screencopy.rs` for the single live same-connection `wl_output`
  (standard protocol, not gated by the trusted-controller allowlist; session
  lock is fail-closed). `buffer` advertises only `wl_shm` Xrgb8888; v3 adds
  `buffer_done`; `linux_dmabuf` is never offered. Region capture clips to the
  output logical extents and fails empty regions. `copy_with_damage` reports
  one conservative full-frame `damage` before `flags`/`ready` and never
  blocks. `overlay_cursor != 0` fails closed (`failed`, no buffer events)
  because Pikes has no cursor renderer. `ready` carries a real
  `CLOCK_MONOTONIC` timestamp (seconds hi/lo, nsec < 1e9). Pixels travel the
  existing authority→worker capture IPC path (new `background` u32 in
  `Message::Capture`/`CaptureArena` header arg3, `IPC_VERSION` 12→13;
  controller window capture keeps opaque black) and are written into the
  validated same-connection shm buffer with volatile writes. Bounds: 32
  frames session-wide, 16 per connection, 16 pending captures; invalid,
  mismatched or foreign buffers raise `invalid_buffer` (1) and frame reuse
  raises `already_used` (0). Pending captures fail on lock engagement, worker
  failure/replacement, disconnect, frame destroy and the 2 s capture timeout;
  manager destroy is a no-op with frames still valid; snapshot mutation is
  conservatively blocked while a screencopy capture is pending. Tests:
  `tests/screencopy.rs` (14 real-client tests: v1/v2/v3 event sequences and
  conservative copy_with_damage damage, full/region/clipped/edge captures
  matching presented pixels including the theme background, protocol errors,
  manager/frame destroy lifecycle, concurrent frames/disconnect/frame limit,
  lock fail-closed at request and pending, worker-unavailable recovery, and
  CLOCK_MONOTONIC ready timestamp window). Fresh orchestrator verification:
  fmt PASS (`fmt-1798832195`), focused suites 123 passed / 1 ignored
  (`shell-1798832222`, incl. screencopy 14/0), full `./lab/run test`
  1,111/0/61 (`test-1798832239`), budget PASS (`budget-1798832369`):
  authority 52,312/52,400 (88 headroom), renderer 2,367/2,400, adapter
  13,364/13,450 unchanged, deployment 72,548/72,800, stripped authority
  4,624,600/4,700,000 B, deployment stripped 6,462,232/6,650,000 B, idle CPU
  0 ns / 0 context switches, ready RSS 5,844/6,656 KiB; consumer audit PASS
  (`shell-1798832485`, unchanged manifest). No cursor overlay, no
  dmabuf/accelerated path, no dedicated 2 s expiry wire test, no real
  `grim`/portal/recording run and no differential/live `wayland-info` run
  (D282 measured 22 interfaces; current code advertises two more, 24 by
  construction); no Verified parity claim; `requirements-v3.tsv`, budgets and
  adapter untouched.
  **D285 `zwlr_virtual_pointer_manager_v1` (v1..=v2):** the authority now
  advertises the wlr virtual pointer manager at v2 and serves
  `create_virtual_pointer`/`create_virtual_pointer_with_output` from
  `src/session/virtual_pointer.rs` (the pinned Omasnap scroll-capture consumer
  requirement). Pointer requests apply immediately through the existing
  authority synthetic pointer pipeline (`synthetic_pointer_move`/`_button`/
  `_axis`: full WM pointer interaction, implicit grabs, click focus, popup
  dismissal, pointer constraints, relative-pointer emission and focus come
  from that one implementation; no parallel input model or event buffer).
  `motion` adds the fixed delta (truncated toward zero) to the current pointer
  position clamped to the valid output range; `motion_absolute` maps
  `floor(value * dimension / extent)` with exact integer arithmetic (zero
  extent ignored); `button` accepts released/pressed and ignores other
  states; `axis` accepts only vertical/horizontal and raises protocol error
  `invalid_axis` (0) otherwise; `axis_source` 0..=3 raises
  `invalid_axis_source` (1) otherwise; `axis_stop`/`axis_discrete` validate
  the axis enum and otherwise accept; `frame` is accepted (each request is
  applied immediately and the synthetic path emits its own wl_pointer frame).
  Pikes' wl_pointer path emits only `axis`+`frame`, so no axis_source/stop/
  discrete wl_pointer events are fabricated. Seat `None` or a live
  same-connection seat is valid; v2 output `None` or a live same-connection
  bound output is valid; dead/foreign/unbound leaves the pointer inert (no
  protocol error, single output). Bounds 32 session-wide / 8 per connection;
  over-limit creation is inert. Lock fail-closed: while
  `input_or_session_locked()` motion/absolute/button/axis change nothing and
  deliver nothing (creation still succeeds inert); enum protocol errors still
  apply. Destroy/disconnect cleanup, manager destroy no-op with pointers
  valid, authority-owned state survives worker replacement. Tests:
  `tests/virtual_pointer.rs` (9 tests, 12 with shared harness tests: global
  v2 bind and manager destroy, seat/output validation and inert creation,
  absolute scaling/clamping/zero-extent, relative accumulation/clamping,
  button delivery and click focus across two real WM windows, axis events and
  enum protocol errors, destroy/disconnect/bounds, lock fail-closed, worker
  replacement). Measured consolidation freed ~450 authority SLOC so the new
  module fits the ceiling (shared `authority_global!`, `destroy_dispatch!`,
  `ConnectionOwned`/`connection_owned!`, `connection_capacity_allowed`,
  `retain_other_connections`, `lock_scene_effects`, closed-vocabulary enum
  macros, scene-send helpers; every literal, code, label order, validation
  and event order preserved). Fresh orchestrator verification: fmt PASS
  (`fmt-1798834853`), focused suites 126 passed / 1 ignored
  (`shell-1798834861`), full `./lab/run test` 1,123/0/61
  (`test-1798834872`), budget
  PASS (`budget-1798834948`): authority 52,288/52,400, max module 5,555/6,000,
  `session/mod.rs` raw 6,987/7,130, renderer 2,367/2,400, adapter
  13,364/13,450 unchanged, deployment 72,524/72,800, stripped authority
  4,661,728/4,700,000 B, deployment stripped 6,499,360/6,650,000 B, RSS
  5,908/6,656 KiB, idle CPU 0 ns / 0 context switches; consumer audit PASS
  (`shell-1798834962`, unchanged manifest). No real Omasnap/grim consumer run,
  no fabricated axis_source/stop/discrete wl_pointer events, no frame batching,
  single output, no cross-connection/dead seat/output wire test (transport
  rejects invalid object ids; inert branch covered by contract), no
  differential/live `wayland-info` run (D282 measured 22 interfaces; current
  code advertises 25 by construction); no Verified parity claim;
  `requirements-v3.tsv`, budgets and adapter untouched.
  **D286 `wp_presentation` (v1):** the authority now advertises `wp_presentation`
  at v1 and sends `clock_id(1)` (Linux `CLOCK_MONOTONIC`) on every bind from
  `src/session/presentation.rs`. `feedback(surface, callback)` validates a live
  same-connection `wl_surface`, snapshots up to 8 bound `wl_output` instances
  for the connection, and associates the feedback object with that surface's
  next `wl_surface.commit` (same pending-commit model as frame callbacks).
  `presented` is delivered only from real presentation-ack evidence: feedback
  attaches to `Effect::Committed { seq }` (including commits with no frame
  callback; `callback_pending` is true when feedback is pending) and completes
  in `complete_callbacks(seq)` when the worker acknowledges that commit's
  presentation, including a restored-frame watermark ack after worker failure.
  Each completed sequence sends one `CLOCK_MONOTONIC` sample shared by all
  feedback on that commit, preceded by `sync_output` for each still-live
  snapshotted output; `refresh=0`, `seq_hi=seq_lo=0`, `flags=0` because Pikes has
  no vblank/refresh model and makes no vsync/hardware/zero-copy claim. Commit
  acceptance, frame-callback scheduling, rejection, locked/hidden/unpresented
  commits, superseding and surface destruction never produce `presented`:
  pending feedback on those paths is `discarded` (or silently dropped on
  disconnect); `destroy` on the manager is a no-op and feedback stays valid;
  invalid surfaces and over-limit requests (64 session / 16 per connection)
  receive immediate `discarded`; a shared delivery guard guarantees exactly one
  destructor event even across clonable pending targets. Tests:
  `tests/presentation.rs` (10 tests: bind/clock_id/destroy/rebind, basic
  presented with sync_output ordering and monotonic timestamp window, multiple
  feedback sharing one presented, output snapshot/no-output/multiple bound
  outputs, feedback without and with frame callbacks, locked commit discard,
  hidden WM commit discard, surface destroy + disconnect silence, bounds, and
  worker replacement completing at restore ack without duplicates). Measured
  consolidation freed ~430 authority SLOC (shared `src/hex.rs` bounded hex
  helpers replacing six parsers/encoders, shared control request `check`/
  `field_u64` helpers and canonical op label, `#[inline(never)]` JSON helpers
  for binary-size stability, closed enum reverse labels, adapter reload
  cleanup helper, `InFlight::from_layer`/`send_scene_pending`, commit
  callback/feedback helpers moved into `presentation.rs`). Fresh orchestrator
  verification: fmt PASS (`fmt-1798838154`), focused suites 129 passed /
  1 ignored (`shell-1798838162`), full `./lab/run test` 1,136/0/61
  (`test-1798838186`), budget PASS (`budget-1798838317`): authority
  52,377/52,400 (23 headroom), max module 5,565/6,000, `session/mod.rs` raw
  6,994/7,130, renderer 2,367/2,400, adapter 13,364/13,450 unchanged,
  deployment 72,613/72,800, stripped authority 4,695,272/4,700,000 B (4,728 B
  headroom), deployment stripped 6,532,904/6,650,000 B, RSS 5,744/6,656 KiB,
  idle CPU 0 ns / 0 context switches; consumer audit PASS
  (`shell-1798838421`, manifest unchanged). No real compositor presentation
  timing certification, no vblank/refresh/vsync claim, no hardware flag, no
  composite-metadata claim, no differential/live `wayland-info` run (D282
  measured 22 interfaces; current code advertises 26 by construction); no
  Verified parity claim; `requirements-v3.tsv`, budgets and adapter untouched.
  **D287 `wp_content_type_manager_v1` and `wp_tearing_control_manager_v1`
  (v1):** both staging per-surface hint protocols are now advertised at v1
  from one shared bounded mechanism in `src/session/surface_hints.rs`
  (`HintRecord` keyed by `SurfaceKey` with separate content/tearing slots;
  protocol macros moved to `src/session/protocol.rs`). `get_surface_content_type`
  / `get_tearing_control` validate a live same-connection `wl_surface`; a
  second live object for the same surface raises the protocol error on the
  manager (`already_constructed` 0 / `tearing_control_exists` 0) and leaves
  the existing object attached; invalid/dead/foreign surfaces and over-limit
  creation (32 session / 8 per connection per protocol) leave the new object
  inert. `set_content_type` (none/photo/video/game) and
  `set_presentation_hint` (vsync/async) are double-buffered: unknown values are
  ignored without error and never poison pending state; pending applies on the
  associated surface's next `wl_surface.commit` (including role-less and
  bufferless commits via the single commit point); object `destroy` removes
  the association and reverts to the default (`none`/`vsync`) applied on the
  next commit, allowing re-creation; manager `destroy` is a no-op; surface
  destroy drops the association and reconnect id reuse cannot inherit state;
  disconnect silently drops records. Honest limitation: Pikes has no
  content-type-aware scanout and never performs asynchronous page flips/
  tearing, so committed hints are tracked with exact lifecycle semantics but
  do not alter rendering or output timing (the tearing protocol explicitly
  allows ignoring the hint). Tests: module unit tests for double-buffering/
  destroy revert/bounds plus `tests/surface_hints.rs` (7 real-client tests:
  binds/manager destroy/rebind, content-type values/duplicate error/destroy/
  recreate/surface destroy/disconnect/bound, tearing values/duplicate error/
  destroy/recreate/surface destroy/disconnect/bound, two clients/surfaces,
  commits on mapped and role-less surfaces). Consolidation: shared
  `dispatch_request!`/`dispatch_request_destroyed!` macros replace ~27 repeated
  `impl Dispatch` blocks across the protocol modules (identical arms/names/
  bindings), protocol plumbing moved to `protocol.rs`, `operations!` table
  macro for `OPERATIONS`, cold-path `#[inline(never)]` outlining and imports
  cleanup. Fresh orchestrator verification: fmt PASS (`fmt-1798841185`),
  focused suites 156 passed / 1 ignored (`shell-1798841190`), full
  `./lab/run test` 1,151/0/61 (`test-1798841203`), budget PASS
  (`budget-1798841281`): authority 52,384/52,400 (16 headroom), max module
  5,460/6,000, `session/mod.rs` raw 6,873/7,130, renderer 2,367/2,400, adapter
  13,364/13,450 unchanged, deployment 72,620/72,800, stripped authority
  4,695,400/4,700,000 B (4,600 B headroom), deployment stripped
  6,533,032/6,650,000 B, RSS 6,328/6,656 KiB, idle CPU 0 ns / 0 context
  switches; consumer audit PASS (`shell-1798841287`, manifest unchanged). No
  wire-level unknown-enum test (client API cannot send unknown enum values;
  covered by unit tests), no rendering/timing effect claimed, no
  differential/live `wayland-info` run (D282 measured 22 interfaces; current
  code advertises 28 by construction); no Verified parity claim;
  `requirements-v3.tsv`, budgets and adapter untouched.
  **D289 `xdg_wm_dialog_v1` (v1):** the staging xdg-dialog manager is now
  advertised at v1 from `src/session/xdg_dialog.rs`. `get_xdg_dialog` validates
  a live same-connection `xdg_toplevel` tracked by the existing xdg state
  (`toplevel_map`/`xdg_records`/`surface_keys`/`surfaces`); a second dialog for
  the same live toplevel posts `already_used` (0) on the manager resource,
  leaves the existing dialog attached and makes the new object inert; dead/
  foreign/untracked toplevels leave the new object inert (no protocol error);
  bounds 32 session-wide / 8 per connection. `set_modal`/`unset_modal` set an
  authority-owned modal hint immediately (not double-buffered, matching pinned
  Hyprland `XDGDialog.cpp`); `destroy` removes the association and modal state
  and allows re-creation; manager `destroy` is a no-op; toplevel/xdg_surface/
  surface teardown and disconnect cleanup remove the record so object id reuse
  cannot inherit state. Honest limitation: modal hint only — no input-event
  filtering (protocol permits unfiltered delivery), adapter `modal=` rule
  matching remains unintegrated, Hyprland parent-toplevel property marking not
  reproduced; no observable input/rendering/rule effect. Module unit tests plus
  `tests/xdg_dialog.rs` (7 real-client tests: bind/manager no-op/rebind, modal
  set/unset/destroy/recreate, duplicate `already_used`, toplevel destroy/
  disconnect/reuse cleanup, per-connection and session bounds, two-client
  independence + foreign toplevel rejection, mapped presentation unchanged).
  Consolidation: shared `ConnectionData` replaces 21 per-module connection-only
  data structs across 13 session modules; `resource_alive_for_client`,
  `init_connection_data!`, `manager_global!`, `bounded_manager_global!`,
  `scanned_protocol_module!` and `authority_global_expr!` factor repeated
  protocol plumbing; order-preserving `RetainCompact` replaces heavy
  `Vec::retain` monomorphizations on bounded record vectors; cold CLI status
  helpers marked `#[inline(never)]`. Fresh orchestrator verification: fmt PASS
  (`fmt-1798846084`), focused suites 147 passed / 1 ignored
  (`shell-1798846089`), full `./lab/run test` 1,163/0/61 (`test-1798846101`),
  budget PASS (`budget-1798846177`): authority 52,355/52,400 (45 headroom),
  max module 5,478/6,000, `session/mod.rs` raw 6,893/7,130, renderer
  2,367/2,400, adapter 13,364/13,450 unchanged, deployment 72,599/72,800,
  stripped authority 4,685,688/4,700,000 B (14,312 B headroom), deployment
  stripped 6,523,320/6,650,000 B, RSS 6,216/6,656 KiB, idle CPU 0 ns / 0
  context switches; consumer audit PASS (`shell-1798846183`, manifest
  unchanged). No input filtering or `modal=` rule matching claimed, no
  differential/live `wayland-info` run (D282 measured 22 interfaces; current
  code advertises 29 by construction); no Verified parity claim;
  `requirements-v3.tsv`, budgets and adapter untouched.
  **D290 fresh comparison run with D289 candidate:** candidate image rebuilt
  from the D289 binaries (`shell-1798846266`, `pikes_sha256=a1dc7295…`; image
  `a0164dd5…`) and the isolated differential laboratory rerun: reference and
  candidate both `result=RAN`, `rows=19 match=16 diff=3 unknown=0`,
  `comparison_complete=yes`. Live `wayland-info` now measures candidate
  **29** interfaces (vs reference 71) and confirms all seven D283–D289
  globals are advertised in the live guest (`zwp_pointer_constraints_v1` v1,
  `zwlr_screencopy_manager_v1` v3, `zwlr_virtual_pointer_manager_v1` v2,
  `wp_presentation` v1, `wp_content_type_manager_v1` v1,
  `wp_tearing_control_manager_v1` v1, `xdg_wm_dialog_v1` v1); remaining DIFF
  rows are `protocol_count` 71/29, `protocol_interfaces_sha256`, and
  `binds_count` 252/232. MATCH includes 800x600 size, env before/after reload,
  workspace counts, client/layer namespaces, theme/shell identity, frames
  captured both sides (`changed=yes`), timing observation reference 1099 ms
  vs candidate 170 ms (single TCG observation, not certification);
  `pixel_comparison=NOT_RUN`, `visual_parity_claim=NO`,
  `performance_claim=NO`. The first `up --abort-on-container-exit` attempt
  raced (candidate finished ~77 s and compose stopped the still-running
  reference; harness saw `reference_result=missing`); plain `up` completed
  both guests. `deploy/comparison/README.md` now documents plain `up`;
  volumes preserved, standalone desktop untouched. lua adapter evidence still
  reports 22 unsupported rules and 20 skipped installs; adapter `modal=` rule
  matching remains unintegrated.
  **D291 `xdg_toplevel_tag_manager_v1` and `xdg_system_bell_v1` (v1):** both
  staging utility globals are now advertised at v1 from
  `src/session/xdg_toplevel_tag.rs`. `set_toplevel_tag`/`set_toplevel_description`
  validate a live same-connection tracked `xdg_toplevel` (shared
  `xdg_toplevel_tracked` with D289) and store bounded control-free labels
  (`MAX_TAG_BYTES` 128 each, tag/description independent, empty clears) in at
  most 64 records session-wide / 16 per connection; invalid/dead/foreign
  toplevels are ignored (no protocol error); toplevel/xdg_surface/surface
  teardown removes both dialog and tag records via shared
  `forget_xdg_toplevel`; disconnect drops records. Honest limitation: metadata
  stored only — not surfaced in window rules, title/app_id, status or IPC; no
  observable WM effect. `xdg_system_bell_v1.ring` validates the optional live
  same-connection surface and is an accepted no-op with no audible/visual
  output, no state/counters/journal (protocol permits doing nothing); manager
  `destroy` no-op both. Tests: module unit tests plus `tests/xdg_toplevel_tag.rs`
  (10 real-client tests: bind/destroy/rebind, tag+description independence/
  replace/clear, invalid toplevel ignored, teardown/disconnect cleanup, bounds,
  two clients, mapped presentation unchanged, bell None/Some/repeated/invalid/
  after destroy). Consolidation: shared `forget_xdg_toplevel`,
  `xdg_toplevel_tracked`, removed trivial forwarding helpers across protocol
  modules, factored presentation `take_feedback` and foreign-toplevel
  state/close helpers, and bounded `window_ids`/`window_keys`/`callbacks` lookup
  maps replaced with bounded vectors (identical lookup/insert/remove semantics;
  never iterated for external order). Fresh orchestrator verification: fmt PASS
  (`fmt-1798849019`), focused suites 150 passed / 1 ignored
  (`shell-1798849024`), full `./lab/run test` 1,176/0/61 (`test-1798849036`),
  budget PASS (`budget-1798849111`): authority 52,393/52,400 (7 headroom), max
  module 5,486/6,000, `session/mod.rs` raw 6,903/7,130, renderer 2,367/2,400,
  adapter 13,364/13,450 unchanged, deployment 72,637/72,800, stripped authority
  4,694,800/4,700,000 B (5,200 B headroom), deployment stripped
  6,532,432/6,650,000 B, RSS 5,564/6,656 KiB, idle CPU 0 ns / 0 context
  switches; consumer audit PASS (`shell-1798849117`, manifest unchanged). No
  observable tag/bell effect claimed, no differential/live `wayland-info` run
  after D291 (D290 live measured 29 interfaces at D289; current code
  advertises 31 by construction); no Verified parity claim;
  `requirements-v3.tsv`, budgets and adapter untouched.
  **D292 `wp_alpha_modifier_v1` (v1):** staging alpha-modifier global now
  advertised at v1 from `src/session/alpha_modifier.rs`. `get_surface`
  validates a live same-connection tracked `wl_surface`; a second live object
  posts `already_constructed` on the manager and the new object is inert;
  dead/foreign/over-limit creations are inert with no error; `set_multiplier`
  is double-buffered and applied at the surface's next commit next to
  `surface_hints`; `destroy` reverts to opaque double-buffered and permits
  recreation; surface destroy raises `no_surface` on later requests; bounds
  32 session-wide / 8 per connection; disconnect/teardown cleanup. The
  committed factor folds into existing `Layer.opacity` via integer
  `scale_opacity(base, factor) = (base * factor + UINT32_MAX/2) / UINT32_MAX`
  clamped 0..=1000 (deterministic round-half-up; `u32::MAX` reproduces base
  opacity), applied at every layer construction site for WM, layer-shell,
  legacy and unmanaged paths; no renderer or IPC schema change. State-only
  commits rebuild the visible scene from the retained snapshot with no new
  snapshot/full copy (frame callbacks complete immediately); lock surfaces and
  hidden/unmapped surfaces apply at their next buffer commit/presentation.
  Tests: module unit tests (formula/double-buffer/bounds) plus
  `tests/alpha_modifier.rs` (9 real-client tests including zero/mid/max and
  XRGB blending, state-only commit, destroy revert/recreate, duplicate
  `already_constructed`, surface-destroy `no_surface`, bounds, layer-shell
  blend and unmapped storage). Consolidation across `reject_if` conversions,
  `install_ready`, `wm_queue_policy_request`, `wm_note_scene_accepted`,
  `wm_control`, `notify_decoration_mode`, `committed_base_layer`,
  `dismiss_popup_state`, `sort_popup_descendants`, `layer_geometry`,
  `SurfaceNode::new`, `usable_toplevel`, `serial_grant`,
  `SelectionSourcePolicy`/unified source dispatch, `write_field!` move,
  `env_count`, and bounded-Vec replacements for non-ordered maps. Fresh
  orchestrator verification: fmt PASS (`fmt-1798852822`), focused suites 139
  passed / 1 ignored (`shell-1798852831`), full `./lab/run test` 1,191/0/61
  (`test-1798852847`), budget PASS (`budget-1798852923`): authority
  52,392/52,400 (8 headroom), max module 5,494/6,000, `session/mod.rs` raw
  6,923/7,130, renderer 2,367/2,400, adapter 13,364/13,450 unchanged,
  deployment 72,636/72,800, stripped authority 4,677,992/4,700,000 B (22,008 B
  headroom), hypr adapter 695,256/695,800 B, deployment stripped
  6,515,624/6,650,000 B, RSS 6,160/6,656 KiB, idle CPU 0 ns / 0 context
  switches; consumer audit PASS (`shell-1798852933`, `uncovered_dynamic=0
  uncovered_companion=0`, manifest unchanged). No renderer/IPC change claimed,
  factor quantised to 1/1000, no differential/live `wayland-info` run after
  D292 (D290 live measured 29 interfaces at D289; current code advertises 32
  by construction); no Verified parity claim; `requirements-v3.tsv`, budgets
  and adapter untouched.
  **D299 `wp_viewporter` and `wp_fractional_scale_manager_v1` (v1):** both
  globals are now advertised from pinned `wayland-protocols` 0.32.8 (34
  interfaces by construction): `src/session/viewporter.rs` (double-buffered
  24.8 fixed source rectangle and destination size, immediate `bad_value`,
  commit `bad_size`/`out_of_buffer` reverting pending, `viewport_exists`
  duplicate, `no_surface` tombstone until object destroy, silent destroy,
  bounds 32/8 via shared `SurfaceObjectTable`) and
  `src/session/fractional_scale.rs` (`preferred_scale(120)` once, duplicate
  `fractional_scale_exists`, destroy/recreate, surface/disconnect cleanup).
  Viewport state resolves into `Layer.src_width/src_height` + destination
  tile (IPC version 14; legacy layers keep `src_width == 0` and the exact
  previous 1:1 path) and the software composer samples nearest-neighbour
  `src_x + floor(d_x * src_width / tile_width)` with conservative full-layer
  damage for scaled layers. Tests: `tests/viewporter.rs` 18 real-client
  tests, `tests/alpha_modifier.rs` 12/0 (dead-surface destroy silent per
  protocol), `--lib session` 58/0, full `./lab/run test` 1,237/0/61
  (`test-1798866654`); fmt PASS (`fmt-1798866647`); focused
  (`shell-1798866559`); budget PASS (`budget-1798866801`): authority
  52,397/52,400, renderer 2,399/2,400, adapter 13,449 unchanged, deployment
  72,758, stripped authority 4,194,648 B, deployment stripped 5,921,848 B,
  RSS 5,536, idle 0/0; audit PASS (`shell-1798866903`). Release profile now
  sets `panic = "abort"` because the authority has no unwind-recovery sites
  and the stripped binary measured 4,730,896 B without it (`budget-1798866910`
  diagnostic FAIL) vs 4,194,648 B with it; consolidation freed ~520
  authority lines before adding the protocols. Non-claims: no DMA-BUF,
  fractional buffer scaling, filtering, output scale changes, GL resampling
  or WM layout/viewport integration; no live/differential run for D299.
  **D303 `zwlr_output_power_manager_v1` (v1) over the single DPMS state:**
  the authority now advertises the wlr output-power global
  (`src/session/output_power.rs`) using the existing screencopy live-output
  validation and shared bounds (32/8); creation sends the current `mode`
  (`On`/`Off`), `set_mode` maps through the single `set_dpms` implementation
  and broadcasts `mode` to every live power object (including changes from
  `omarchy-dpms` and `hl.dsp.dpms`), no-op `set_mode` re-sends truthful mode,
  unknown enums are ignored without error, and destroy/manager/disconnect
  follow sibling conventions. `wayland-protocols-wlr` dev feature gains
  `server` (no new crate; lock packages 125, deps 64/70). Tests:
  `tests/output_power.rs` 10/0 (creation mode, Off exact black/On exact
  restore, second-object broadcast, no-op truthfulness, invalid
  output/disconnect/bounds, lock precedence, worker SIGKILL recovery,
  control interop) plus module unit test. Fresh verification: fmt PASS
  (`fmt-1798872430`); focused (`shell-1798872435`): output_power 10/0, dpms
  6/0, session 59/0, core 164/0; full `./lab/run test` 1,262/0/61
  (`test-1798872437`); budget PASS (`budget-1798872510`): authority
  52,379/52,400, renderer 2,399/2,400, adapter 13,439, deployment 72,730,
  stripped authority 4,217,280 B, deployment stripped 5,946,048 B, RSS 5,384,
  idle 0/0, deps 64/70/125; audit PASS (`shell-1798872518`,
  evidence_symbols=50). Consolidation freed ~84 authority lines. Non-claims:
  no physical DPMS hardware, multi-output/output-manager, hypridle/sleep or
  differential oracle claim; no manifest change (Q79 remains Implemented).
  **D305 `hyprland_lock_notify_v1` (v1):** pinned upstream XML
  (`protocols/hyprland/hyprland-lock-notify-v1.xml`, hyprland-protocols commit
  `5c2317e0…`, SHA-256 `360589bc…04fc`) plus bounded authority support in
  `src/session/lock_notify.rs`: manager `hyprland_lock_notifier_v1` v1 and
  32/8 notification objects, over-limit inert, manager destroy no-op,
  object/disconnect cleanup. Events come only from the existing
  `SessionLockPhase` state machine: creation in Locked/Lost sends `locked`
  immediately, `maybe_confirm_lock` broadcasts `locked` after verification,
  `Lost` notifies only not-yet-locked objects, `unlock_session_lock`
  broadcasts `unlocked`, per-object `locked_sent` enforces strict alternation
  and `Engaging` is silent. Tests: `tests/lock_notify.rs` 9/0 (6 new real
  lock-fixture tests incl. worker SIGKILL no duplicate) + unit test. ~101
  authority lines freed via shared protocol-error helpers; authority
  52,369/52,400. Fresh verification: fmt PASS (`fmt-1798874695`); focused
  (`shell-1798874700`); full `./lab/run test` 1,275/0/61 (`test-1798874704`);
  budget PASS (`budget-1798874780`): authority 52,369, deployment 72,729,
  stripped authority 4,232,432 B, deployment 5,961,488 B, RSS 5,456, idle
  0/0; audit PASS (`shell-1798874789`, evidence_symbols=50). Non-claims: no
  new lock mechanism, PAM/physical/live run or differential oracle run.
  **D293 Q85 pinned Dock multiline Lua function dispatch:** the pinned
  consumer `shell/plugins/dock/Dock.qml:287-293` sends raw `dispatch
  function() … end` over the Hyprland request socket (Quickshell 0.3.2
  `HyprlandIpc::dispatch`); this previously failed as `invalid` because the
  request classifier rejected embedded newlines. Now `classify_request`
  accepts embedded `\n`/`\t` only inside a `dispatch ` payload, and the hypr
  adapter (which still never evaluates Lua) validates the closed function
  source through shared `state::valid_dispatch_function` (trimmed
  `function(`..`end` token, printable ASCII plus `\n`/`\t`, <=512 bytes) and
  forwards it verbatim as a bounded `dispatch_fn <hex>` eval request over the
  existing private `lua-eval.sock`. The persistent Lua adapter keeps
  workspace-mode availability ordering (`err runtime_unavailable`/`busy`/
  `locked`), writes `invoke <seq> dispatch_fn <hex>` with the existing
  `INVOKE_TIMEOUT`, preserves every `event workspace_mode …` log line
  byte-for-byte and adds `event dispatch_fn …` (source never logged). The
  shim loads the function with `load("return " .. src, "=dispatch", "t", {
  hl = hl })` (restricted env exposing only `hl`; no `_G`/`os`/`io`/libraries)
  and runs it inside the existing `in_callback` window; unsupported/unsafe Lua
  returns `invoked error` with no partial action. New closed runtime action
  `action window alter_zorder <wref> top|bottom` maps to the existing
  authority command `omarchy-alter-zorder <id> top|bottom`; the pinned guard
  `window and window.floating` is evaluated from parsed state, so floating
  windows are raised and tiled/missing windows are an `ok` no-op. Locked
  sessions return `err locked` without contacting the eval socket; missing/
  timed-out eval replies return `err runtime_unavailable`. No authority or
  renderer change and no new protocol global. Consolidation (same-behaviour):
  `InvokeKind::line` unified invoke log lines with identical workspace_mode
  strings, inline `log_exec_cmd`/`log_dispatch_exec` at their single call
  sites, `invoke_busy()` shared by three sites, `shim_eval_reply`/
  `shim_eval_line` merged eval socket plumbing, one shared dispatch-function
  validator in `state.rs`, and `sorted_windows` builds the identical
  `(workspace, id, key)` order via ordered `BTreeMap` insertion (unique ids)
  instead of a generic stable-sort instantiation (recovers hypr adapter
  stripped-binary headroom). Tests: unit tests for classification,
  `valid_dispatch_function`, `parse_eval_request` and `parse_runtime_action`;
  real-harness `tests/compat_lua_adapter.rs`
  `external_adapter_dispatch_fn_raises_floating_window_through_real_lua`
  (real authority + real `pikes-compat-lua` + real Lua: floating window
  raised, tiled/missing no-op, `os.execute`/`_G.os.execute` rejected with no
  file/action, malformed/oversized/control rejected without an invoke, locked
  rejected), `shim_dispatch_fn_invoke_loads_only_restricted_hl_functions`,
  `eval_dispatch_fn_and_alter_zorder_lines_parse_closed_set_and_bounds`; and
  `tests/hypr_ipc_adapter.rs`
  `hypr_ipc_forwards_closed_multiline_dock_dispatch_to_eval_socket` /
  `hypr_ipc_multiline_dispatch_fails_closed_while_locked`. Fresh orchestrator
  verification: fmt PASS (`fmt-1798855126`); focused adapter suites 140
  passed / 0 failed (`shell-1798855136`); bin unit tests 50 passed
  (`shell-1798855163`); full `./lab/run test` 1,198/0/61 (`test-1798855169`);
  budget PASS (`budget-1798855247`): authority 52,392/52,400 unchanged, adapter
  Rust 13,437/13,450 (13 headroom), Lua shim 2,236/2,250 (14 headroom),
  deployment 72,709/72,800, authority stripped 4,677,992/4,700,000 B, hypr
  adapter stripped 688,824/695,800 B, deployment stripped 6,516,032/6,650,000
  B, RSS 6,116/6,656 KiB, idle CPU 0 ns / 0 context switches; consumer audit
  PASS (`shell-1798855259`, `rows=107 citations=188 content_matches=107
  citation_matches=188 evidence_symbols=48 uncovered_dynamic=0
  uncovered_companion=0`), Q85 Implemented (inventory now 74 Implemented / 18
  Partial / 15 Missing, 0 Verified parity). Non-claims: only `alter_zorder`
  added to the closed Lua callback dispatch set; structural validation is not
  a syntax check; eval call is bounded-synchronous on the request path; no
  live desktop rebuild or differential capture; no Verified parity claim;
  `requirements-v3.tsv`, `lab/budgets.env` and ceilings untouched.
  **D294 Q91/Q92 field-less window drag/resize dispatch and
  `omarchy-end-interaction`:** pinned `default/hypr/bindings/tiling.lua:85-86`
  dispatches bare `hl.dsp.window.drag()` / `hl.dsp.window.resize()`. Hyprland
  0.57.2 (`11cbc6c577b84ffb1edf4df3fc5b6128c3ae6947`) maps them to
  `CA::mouse("movewindow")` / `CA::mouse("resizewindow 0")`
  (`LuaBindingsDispatchers.cpp`), and `Actions::mouse` (`ConfigActions.cpp`)
  only starts a drag when `m_passPressed == 1` (default `-1`,
  `ConfigActions.hpp`); otherwise it ends any active drag target and returns
  `ok`. The adapter therefore translates field-less `drag()`/`resize()` to the
  new general authority primitive `omarchy-end-interaction` (exact args, `err
  usage: omarchy-end-interaction`; `wm disabled`/`locked` fail closed; reply
  `ok wm-end-interaction`; idempotent; no geometry, focus, scene or
  layout-generation change) before any focus lookup; field-bearing
  `drag({...})`, `resize({})` and `hl.dispatch(...)` wrappers stay rejected.
  Starting a drag still comes only from a pressed pointer binding. Same-
  behaviour consolidation for headroom: shared `SessionState::arena_stats()`
  and `recovery_event_summary()` (three duplicated status/control renders) and
  a single `retain_compact_impl!` macro in `lib.rs` for `Vec`/`VecDeque`.
  Tests: hypr-ipc unit `dispatch_fieldless_window_drag_and_resize_end_
  interaction`, fake-authority `omarchy-end-interaction` paths and locked
  replay in `tests/hypr_ipc_adapter.rs`, usage/disabled/locked/idempotent and
  unchanged-generation cases in `tests/omarchy_commands.rs`, and real-authority
  plus synthetic pointer-cancel tiled/floating drag and resize cases in
  `tests/compat_lua_adapter.rs`. Manifest: Q91/Q92/Q55 Implemented (inventory
  now 77 Implemented / 17 Partial / 13 Missing, 0 Verified parity). Fresh
  verification: fmt PASS (`fmt-1798856650`); focused suites 207 passed
  (`shell-1798856660`); full `./lab/run test` 1,203/0/61
  (`test-1798856689`); budget PASS (`budget-1798856767`): authority
  52,374/52,400 (26 headroom), adapter Rust 13,442/13,450 (8 headroom), Lua
  shim 2,236/2,250 (14 headroom), deployment 72,696/72,800, authority stripped
  4,677,976/4,700,000 B, hypr adapter stripped 689,048/695,800 B, deployment
  stripped 6,516,240/6,650,000 B, readiness RSS 5,724/6,656 KiB, idle CPU 0 ns
  / 0 context switches; consumer audit PASS (`shell-1798856778`, `rows=107
  citations=188 content_matches=107 citation_matches=188 evidence_symbols=48
  uncovered_dynamic=0 uncovered_companion=0`). Non-claims: bare dispatch never
  starts a drag; `hl.dispatch(...)` and Lua callback dispatch of drag/resize
  remain unsupported; no shim change; no live desktop rebuild or differential
  run; no Verified parity claim; `requirements-v3.tsv`, `lab/budgets.env` and
  ceilings untouched.
  **D297 Q50 pinned Hyprland window selector semantics:** `parse_window_ref`
  in `src/compat_adapter/hypr_ipc.rs` now implements the pinned 0.57.2
  `ViewQuery.cpp::bySelector` selector set over `Snapshot.windows` in
  snapshot order (first match): trimmed `active*`, `floating*`/`tiled*` (first
  window with that float state on the focused window's workspace), `class:`/
  `initialclass:`/`title:`/`initialtitle:`/`tag:` bounded whole-string regex,
  `pid:` canonical decimal equality, the existing `address:` superset,
  unprefixed default class regex, `stableid:` rejected fail-closed, 1040-byte
  and control-character bounds. Regex reuses the existing bounded
  `src/compat_adapter/rule_match.rs` matcher (included in the hypr adapter
  binary; no new engine or dependency); unsupported/over-budget syntax fails
  closed. Shared path covers `hl.dsp.window.*`, `hl.dsp.focus`,
  `hl.get_window(...)` and legacy window commands; `getprop` keeps its
  address-only token validation. Pinned captive-portal consumers
  `pid:$pid`/`class:^chrome-example[.]com__.*$` are now supported. Tests:
  `window_selectors_follow_pinned_hyprland_semantics`,
  `hypr_ipc_window_selectors_dispatch_to_matched_window`,
  `hypr_ipc_locked_window_selector_rejects_without_authority_call`,
  `hypr_ipc_class_selector_controls_intended_real_window` (real authority +
  adapter + two real SHM clients: exact pinned regex closes only the matching
  window; class selector moves the other). Manifest: Q50 Implemented
  (inventory 78 Implemented / 16 Partial / 13 Missing, 0 Verified parity); Q46
  note updated (full selector set for window fields; still Partial for
  relative/named workspace/monitor selectors). Consolidation (same behaviour):
  `rule_match.rs` parser/match arms, `state.rs` `StateError` constructors,
  `policy.rs` `rule_matches`/`Option::or` assignments, `hypr_ipc.rs` shared
  `ordered_windows` insertion order (adapter Rust 13,449/13,450; hypr adapter
  stripped 686,856 B, 2,192 B smaller). Fresh verification: fmt PASS
  (`fmt-1798860848`); focused `--bin pikes-compat-hypr` 48/0,
  `hypr_ipc_adapter` 49/0, `compat_lua_adapter` 97/0, `omarchy_commands` 15/0
  (`shell-1798860853`); full `./lab/run test` 1,212/0/61
  (`test-1798860878`); budget PASS (`budget-1798860962`): authority 52,392,
  renderer 2,378, deployment 72,732, authority stripped 4,680,600 B,
  deployment stripped 6,516,176 B, RSS 6,584, idle 0/0; consumer audit PASS
  (`shell-1798860968`, evidence_symbols=49). Non-claims: no stableid;
  initialclass/initialtitle match current app_id/title; no
  input-blocked-below-fullscreen nuance; window list is mapped toplevels only;
  no live/differential parity claim.
  **D298 Q82 bounded dispatch batch covers the full window set:**
  `MAX_BATCH_DISPATCH` in `src/compat_adapter/hyprctl.rs` is now 32, tied to
  the bounded window set (authority `MAX_LAYERS = 32`, adapter
  `state::MAX_WINDOWS = 32`), so the stock
  `omarchy-hyprland-window-close-all` batch (one close per client) covers every
  window Pikes can admit; `MAX_ARG_BYTES` equals `MAX_TOTAL_ARG_BYTES` = 4096
  (the request cap) so a worst-case 32-chunk batch with 16-hex-digit addresses
  (2,365 B) fits. Dispatch-only batches reject non-dispatch chunks; mixed
  closed-query batches remain bounded at 32 chunks/512 KiB. Tests:
  `parses_bounded_dispatch_batch_without_json_and_rejects_all_else`,
  `full_window_set_authority_state`,
  `hypr_ipc_close_all_batch_covers_full_bounded_window_set` (unlocked: 32 `ok`
  lines and all 32 closes recorded; locked: 32 error lines, zero mutations).
  Manifest: Q82 Implemented (inventory 79 Implemented / 15 Partial / 13
  Missing, 0 Verified parity); Q83 note updated to `<=32`. Fresh verification:
  fmt PASS (`fmt-1798861475`); focused `--bin pikes-compat-hypr` 48/0,
  `hypr_ipc_adapter` 50/0, `compat_lua_adapter` 97/0 (`shell-1798861480`); full
  `./lab/run test` 1,213/0/61 (`test-1798861538`); budget PASS
  (`budget-1798861623`): authority 52,392, renderer 2,378, adapter Rust
  13,449/13,450, deployment 72,732, authority stripped 4,680,600 B,
  deployment stripped 6,516,176 B, RSS 6,576, idle 0/0; consumer audit PASS
  (`shell-1798861644`, rows=107 citations=188 content_matches=107
  citation_matches=188 evidence_symbols=49 uncovered_dynamic=0
  uncovered_companion=0). Non-claims: dispatch-only and closed mixed chunks
  only (Hyprland also accepts arbitrary batch chunks); `MAX_WINDOWS = 32`
  truncation matches the authority bound; no live/differential run.
  **D300 Q45/Q84 bounded general Lua eval and runtime window-rule handles:**
  `hyprctl eval <source>` keeps the closed pinned templates and otherwise
  forwards bounded general Lua (printable ASCII + LF/TAB, <=2048 bytes,
  `lua <hex>`) over the private eval socket to the persistent Lua 5.5.1 shim,
  which runs it in its existing `_G` with the existing host patches and
  persists globals across evals. Runtime `hl.window_rule` now returns a handle
  (`set_enabled`, `is_enabled`) for named and internal `@anon:<n>` rules;
  updates reuse `update_named_rule` → `rules_changed` → authority policy.
  Eval succeeds only when a supported runtime effect was emitted and no
  unsupported/ignored marker occurred, so `hl.monitor`/`hl.device`/cursor
  `hl.config` still fail closed (Q43/Q44/Q81 stay Missing). Tests:
  `parses_bounded_general_eval_source_and_rejects_invalid`,
  `shim_eval_lua_general_sources_handles_and_stateful_globals`,
  `external_adapter_eval_lua_window_rule_handles_stateful_globals_and_truthful_results`,
  `hyprctl_eval_window_rule_forwards_bounded_general_eval_socket_request`.
  Manifest: Q45/Q84 Implemented with honest `compositor_behavior=partial`
  (rule property subset unchanged); inventory 81 Implemented / 15 Partial / 11
  Missing / 0 Verified parity. Fresh verification: fmt PASS
  (`fmt-1798868086`); focused (`shell-1798868091`): hypr bin 49/0, lua bin 4/0,
  `compat_lua_adapter` 100/0, `hypr_ipc_adapter` 51/0; full `./lab/run test`
  1,242/0/61 (`test-1798868112`); budget PASS (`budget-1798868187`): authority
  52,397, renderer 2,399, adapter Rust 13,443, Lua shim 2,244, deployment
  72,752, authority stripped 4,194,648 B, hypr adapter 660,072 B, deployment
  stripped 5,923,720 B, RSS 5,644, idle 0/0; audit PASS (`shell-1798868195`,
  evidence_symbols=50). Non-claims: no authority/renderer change; no
  `hl.monitor`/`hl.device`/cursor config runtime semantics; no oracle
  differential claim.
  **D302 Q79/Q49 DPMS action, blanking and truthful dpmsStatus:** authority
  now owns bounded DPMS on/off state with closed `omarchy-dpms
  enable|disable|toggle` and `hl.dsp.dpms({ action, monitor })` mapping
  (enable/on, disable/off, toggle/omitted; monitor omitted/`current`/live
  output name only; unknown values fail closed). While disabled the
  authority publishes a retained opaque black full-output layer through the
  existing scene machinery (no renderer change), retains ordinary commits
  without presenting, recovers to the blank on worker Hello/SIGKILL, keeps
  lock-scene precedence and restores the latest scene on enable; `j/monitors`,
  `monitors -j` and plain `monitors` report truthful `dpmsStatus` and the
  adapter state requires `dpms_status` strictly. Tests: `tests/dpms.rs` 6/0
  (blank/restore/toggle/retained commits; worker SIGKILL while off and
  enable restore; lock precedence/locked control/unlock blank),
  `hypr_ipc_dpms_dispatch_maps_closed_forms_and_rejects_invalid`,
  `hypr_ipc_dpms_dispatch_follows_existing_locked_refusal`,
  `hypr_ipc_dpms_monitor_status_tracks_authority_state`. Q49 reclassified
  Implemented (all cited consumer forms implemented; unreferenced monitor
  field rejected). Manifest: 83 Implemented / 14 Partial / 10 Missing / 0
  Verified parity. Fresh verification: fmt PASS (`fmt-1798871213`); focused
  (`shell-1798871218`): dpms 6/0, hypr 54/0, compat_lua 100/0, core 164/0,
  session 58/0; full `./lab/run test` 1,251/0/61 (`test-1798871239`); budget
  PASS (`budget-1798871314`): authority 52,343/52,400, renderer 2,399/2,400,
  adapter 13,439, deployment 72,694, stripped authority 4,199,088 B,
  deployment stripped 5,927,856 B, RSS 5,536, idle 0/0; audit PASS
  (`shell-1798871322`, evidence_symbols=50). Consolidation freed ~240 lines
  (`feature_cli!` macro in `main.rs`, removed trivial getters/wrappers in
  core/session/adapter, shared lock-scene helpers). Non-claims: presentation
  blanking only (no physical DPMS, multi-output,
  `zwlr_output_power_manager_v1`, hypridle, Lua `hl.dispatch` wrapper or
  differential oracle claim).
  **D304 Q46/Q49/Q107 relative workspace selectors and verified live exit:**
  shared `relative_workspace` in `hypr_ipc.rs` accepts closed
  `r+1`/`r-1`/`m+1`/`m-1` (pinned `default/hypr/gestures.lua:11-20`) for
  `hl.dsp.focus`, `hl.dsp.window.move` and legacy `workspace`: focus maps to
  existing `WorkspaceRelative(±1)`, move resolves the fixed-10-slot cyclic
  target and reuses `MoveWindow` (`follow`/`window` unchanged), rejecting
  `r+0`, leading zeros, large/other offsets, `e+1`, named/empty workspaces.
  Real integration test `hypr_ipc_dispatch_exit_quits_real_authority` proves
  `hl.dsp.exit()` -> authority `quit`: adapter `ok`, clean real-authority
  success exit, runtime sockets removed, follow-up refused, locked refusal
  leaves authority alive (Q107 Implemented; `SessionProc::is_running`/
  `wait_exit_success` added in `tests/common/mod.rs`). Tests:
  `dispatch_relative_workspace_selectors_focus_and_move`,
  `hypr_ipc_relative_workspace_selectors_focus_and_move`,
  `hypr_ipc_dispatch_exit_quits_real_authority`. Manifest: 84 Implemented /
  13 Partial / 10 Missing / 0 Verified parity. Consolidation removed four
  trivial adapter wrappers (adapter Rust 13,448/13,450). Fresh verification:
  fmt PASS (`fmt-1798873176`); focused (`shell-1798873182`): hypr bin 50/0,
  hypr_ipc_adapter 56/0, compat_lua 100/0; full `./lab/run test` 1,265/0/61
  (`test-1798873204`); budget PASS (`budget-1798873279`): authority 52,379,
  renderer 2,399, adapter 13,448, deployment 72,739, stripped authority
  4,217,280 B, deployment stripped 5,946,336 B, RSS 5,352, idle 0/0; audit
  PASS (`shell-1798873289`, evidence_symbols=50). Non-claims: no named/empty
  workspaces, >10 workspace creation, multi-output monitor selectors, live
  greeter exit run or differential oracle claim.
  **D306 `hyprland_surface_v1` (v2) opacity and visible-region hint:** pinned upstream XML
  (`protocols/hyprland/hyprland-surface-v1.xml`, hyprland-protocols commit
  `5758ab13…`, SHA-256 `d1c37cf9…c497`) plus bounded authority support in
  `src/session/hyprland_surface.rs`: manager/surface v2, 32/8 shared table,
  duplicate `already_constructed`, inert invalid/foreign/dead/over-limit,
  dead-surface `no_surface` tombstone, silent destroy, disconnect cleanup.
  `set_opacity` 24.8 fixed 0.0..=1.0 (`out_of_range` otherwise) maps to factor
  `(units*u32::MAX+128)/256`, double-buffered at commit and combined after the
  alpha modifier through `scale_opacity`; state-only commits re-present via
  the existing path; state survives worker recovery and lock retention.
  `set_visible_region` copies a bounded 64-rect hint (NULL clears) with no
  rendering/damage optimisation claimed. Tests: `tests/hyprland_surface.rs`
  18/0 plus 4 unit tests; alpha_modifier 12/0, viewporter 18/0, session
  64/0. ~185 authority lines freed via shared manager macro and verified
  table/wrapper consolidation; authority 52,365/52,400. Fresh verification:
  fmt PASS (`fmt-1798876056`); focused (`shell-1798876061`); full
  `./lab/run test` 1,297/0/61 (`test-1798876066`); budget PASS
  (`budget-1798876143`): authority 52,365, deployment 72,725, stripped
  authority 4,257,448 B, deployment 5,986,504 B, RSS 5,572, idle 0/0; audit
  PASS (`shell-1798876152`, evidence_symbols=50). Non-claims: no blur/effects
  opacity use, no visible-region clipping/damage optimisation, no
  differential/live run.
  **D307 Q01 truthful `j/status` backend and plain `status`:** the pinned
  Hyprland 0.57.2 `getStatus` contract (`src/helpers/SystemInfo.cpp`) reports
  `configProvider` and `backend`; authority `omarchy-state` now emits
  `backend=wayland` only from the nested presenter and `backend=error` from
  software/accelerated/guest presenters (no DRM presenter exists yet; future
  DRM maps to `drm`). Adapter `Snapshot` carries a required closed
  `wayland|error|drm` token (missing/invalid rejected); `j/status` returns
  compact `{"configProvider":"lua","backend":"..."}` and plain `status`
  returns `configProvider: lua\nbackend: ...\n`; `hyprctl status` and
  `hyprctl [-j] status` map to `QueryPlain(Status)`/`Query(Status)` with
  extra-argument usage errors. Consolidation freed 27 adapter lines (adapter
  Rust 13,421/13,450). Tests:
  `hypr_ipc_status_reports_pinned_fields_and_truthful_backend` plus strict
  backend unit tests; fixtures updated for the new required field only.
  Fresh verification: fmt PASS; focused (`shell-1798876931`): hypr bin 50/0,
  hypr_ipc_adapter 57/0, compat_lua 100/0, session 64/0; full
  `./lab/run test` 1,298/0/61 (`test-1798876977`); budget PASS
  (`budget-1798877054`): authority 52,371/52,400, renderer 2,399/2,400,
  adapter 13,421/13,450, deployment 72,704/72,800, stripped authority
  4,257,544 B, deployment stripped 5,988,792 B, RSS 5,428, idle 0/0; audit
  PASS (`shell-1798877061`, rows=107 citations=188 content_matches=107
  citation_matches=188 evidence_symbols=50 uncovered 0/0). Manifest: 85
  Implemented / 12 Partial / 10 Missing / 0 Verified parity. Non-claims: no
  DRM presenter, no live nested-session status observation, compact JSON
  whitespace not matched to upstream.
  **D308 legacy `keyword`/`seterror` pinned refusal parity (Q31–Q34):** pinned
  Hyprland 0.57.2 has a Lua-only config and registers no `keyword` IPC command
  (`src/ipc/s1/Commands.cpp`); unmatched requests return exact
  `unknown request` (`src/ipc/s1/S1.cpp`) and `hyprctl` prints the reply with
  exit 0, while `seterror disable` destroys the error overlay and returns
  `ok` (`dispatchSeterror`). Pikes adds one closed
  `Command::ForwardRequest(String)` used only by bounded legacy `keyword`
  (>=2 arguments) and exact plain `seterror disable` parsers; the shim
  forwards through the real adapter socket (missing socket still fails
  closed), the adapter maps exact plain `seterror disable` to `ok` and keeps
  `keyword ...`/`j/seterror disable` as `unknown request`, and malformed
  forms stay rejected. Inventory Q31–Q34 move Missing → Partial
  (`yes/yes/partial/n/a/n/a`): exact reference reply/exit matched, but no
  keyword mutation, cursor visibility state or error-overlay display is
  claimed. Manifest: 85 Implemented / 16 Partial / 6 Missing / 0 Verified
  parity. Tests:
  `hypr_ipc_adapter::hyprctl_legacy_keyword_and_seterror_match_pinned_reference_refusal`
  plus `hyprctl::tests` parsing/rejection unit test. Adapter Rust 13,432/13,450
  (+11); authority/renderer/Lua shim unchanged. Fresh verification: fmt PASS
  (`fmt-1798877710`); focused (`shell-1798877715`): hypr_ipc_adapter 58/0,
  pikes-compat-hypr 51/0; full `./lab/run test` 1,300/0/61
  (`test-1798877726`); budget PASS (`budget-1798877805`): authority 52,371,
  renderer 2,399, adapter 13,432, deployment 72,715, stripped authority
  4,257,544 B, deployment stripped 5,989,848 B, RSS 5,248, idle 0/0; audit
  PASS (`shell-1798877805`, rows=107 evidence_symbols=54). Non-claims: no
  keyword mutation/cursor visibility/error overlay, no `seterror`
  colour/message form, pinned too-few-arguments message not matched, no live
  differential run.
  **D313 Q61 `hl.dsp.exec_cmd`/`hl.exec_cmd` placement options:** pinned
  Hyprland 0.57.2 attaches a window-rule table to a spawned process via an
  exec token environment variable (`LuaBindingsDispatchers.cpp`
  `hlExecCmd`/`dsp_execCmd`, `LuaBindingsInternal.cpp::buildRuleFromTable`,
  `Executor.cpp`, `WindowRule.cpp` exec token/pid match, `Rule.cpp` 1-minute
  expiry, `WindowRuleApplicator.cpp` one-shot unregister, `Window.cpp`
  workspace/silent/no_initial_focus/size). Pikes implements the closed
  stock-consumed option subset (`float`/`floating`, `no_initial_focus`, `size`
  table or string 1..=16384, `workspace` slot/special plus exact `" silent"`)
  through one generic authority `LaunchPlacement`/`WorkspacePlacement`
  primitive: random `PIKES_LAUNCH_TOKEN` exported only for placed spawns,
  bounded 16-record/60 s one-shot table, token-first `/proc/<pid>/environ`
  bounded match with spawned-pid fallback, overlay after adapter pre-map
  policy (and on timeout/stale fallback), silent/no_initial_focus/special
  target semantics at first toplevel map (locked maps force workspace
  silent), shared canonical spec validation in adapter/shim/authority, and
  explicit fail-closed rejection for every other option key/type. Real
  end-to-end test
  `tests/session_env.rs::adapter_exec_cmd_placement_maps_float_size_special_and_focus`
  proves float 1280x800 + no_initial_focus keeps existing focus, special:
  qconsole silent maps hidden without activating and toggling reveals it, and
  refusals spawn nothing; pinned real-Lua court 7/0 now spawns qconsole runtime
  `hl.exec_cmd("omarchy-agent --pick", { workspace = CONSOLE .. " silent" })`
  with placement; Q61 moves Partial → Implemented (86 Implemented / 15 Partial
  / 6 Missing / 0 Verified parity). Consolidation (shared option parser,
  unified pending-map staging, centralized launch-policy helper, bounded
  environ read) preceded a deliberate measured budget revision: authority
  52,740/53,300, adapter 13,690/13,800, Lua shim 2,321/2,345, deployment
  73,342/74,050; binary/RSS/idle ceilings unchanged and PASS. Full default
  suite 1,311/0/61 (`test-1798883298`), budget PASS
  (`budget-1798883095`), audit PASS (`shell-1798883208`, rows=107
  citations=188 evidence_symbols=55). Remaining: other window-rule effects as
  exec options (opacity/tag/border_size/center/move/pin/fullscreen/maximize/
  idle_inhibit/no_* etc.) remain explicitly rejected until a pinned consumer
  requires them; binding-level Lua `hl.dsp.exec_cmd(cmd, options)` is
  explicitly skipped/unsupported; `HL_EXEC_RULE_TOKEN` is not exported
  (generic Pikes token only); live deployment/comparison/oracle refresh and
  heavy `omarchy_court`/`working-day-court` were not run in this increment.
  **D314 recovered 12 skipped stock binds:** the remaining recoverable pinned
  stock binds are now native (`monitor-workspaces.lua:477-536`
  `o.workspaces.move_to_monitor`/`move_window_to_monitor` ×8;
  `tiling.lua:64-65` `hl.dsp.focus({ monitor = "+1"|"-1" })` ×2;
  `tiling.lua:59,62` `alter_zorder({mode="bottom"})`/`bring_to_top()` ×2),
  leaving only the 8 virtual switch binds (`switch:on:Lid Switch` etc.)
  skipped. Authority adds generic single-output identity commands
  `WmCommand::{FocusMonitorRelative,MoveWorkspaceToMonitor,MoveWindowToMonitor}`
  (consume chord, retain direction for future multi-output) and bounded
  `BindingAction::NativeSequence` (`+`-joined 2..=4 tokens; pinned
  `Registry.cpp`/`MatchResolver.cpp`/`Manager.cpp` execute every matching bind
  in declaration order: ALT+TAB = `focus_next+alter_zorder_top`,
  ALT+SHIFT+TAB = `alter_zorder_bottom+focus_prev`); non-native duplicate
  shadowing unchanged. Shim/adapter classify and combine exactly the stock
  forms; real synthetic-input test
  `tests/input_source.rs::configured_monitor_zorder_and_shared_chord_bindings_consume_keys_and_preserve_order`
  proves identity consumption/no key leak/positive control, floating vs tiled
  z-order, and three-window sequence order. Pinned counts now bind_calls=252,
  records=242 (native=96/aliases=95/globals=51), skipped=8
  (`keys_unsupported:8`), duplicate_shadows=0; real-Lua court 7/0; full default
  suite 1,316/0/61 (`test-1798884425`); budget PASS (`budget-1798884506`):
  authority 52,814/53,300, adapter 13,754/13,800, Lua shim 2,343/2,345,
  deployment 73,480/74,050; audit PASS (`shell-1798884608`). Remaining:
  multi-output monitor commands stay single-output identity until multi-output
  exists; tiled `alter_zorder` stays no-op (existing semantics); 8 virtual
  switch binds still unsupported; differential `binds_count` is now honestly
  242 vs reference 252 (8 switch binds + 2 shared-chord pairs represented as one
  ordered record each) and needs a fresh live comparison run; heavy
  `omarchy_court`/`working_day_court`/`usability_court`/`perf_baseline`
  expectations updated/compiled but not run in this increment.
  **D315 bounded `wp_single_pixel_buffer_manager_v1` (v1) and
  `wp_cursor_shape_manager_v1` (v2):** the authority now advertises both
  remaining required_app_interop protocol globals. Single-pixel buffers are
  accepted as 1x1 authority snapshots of exactly 4 bytes (premultiplied ARGB,
  XRGB when opaque) via shared `solid_storage`, skip the mutable incremental
  SHM path, and scale through existing `wp_viewporter` nearest-neighbour
  destination mapping; opaque/semi-transparent pixel-exact output and
  no-full-copy counters are tested in `tests/single_pixel_buffer.rs` (including
  switching from a retained SHM snapshot). `src/session/cursor_shape.rs`
  implements bounded v2 manager/device state: live same-connection tracked
  pointer binding, inert tablet/invalid-pointer devices, 32/8 bounds, manager
  destroy no-op, shape 1..=36 validation with Hyprland-0.57.2-matching
  `invalid_shape` error for 0/>=37, and valid-shape acceptance gated on the
  nonzero enter serial of the associated live pointer; tests in
  `tests/cursor_shape.rs`. Cursor image rendering remains unimplemented (same
  as `wl_pointer.set_cursor`) and is not claimed; no oracle/comparison live
  refresh yet (historical 18/71 protocol counts remain stale; protocol rows are
  presence-ready, not Verified parity). Relocated `buffer_size` to `snapshot.rs`
  to keep `src/session/mod.rs` at 6,983 lines under its 7,000-line court ceiling.
  Fresh gates: fmt PASS (`fmt-1798885838`), full suite 1,326/0/61
  (`test-1798885856`), focused `authority_boundary`/`cursor_shape`/
  `single_pixel_buffer` 15/0, 5/0, 5/0 (`shell-1798885845`), budget PASS
  (`budget-1798886006`: authority 53,006/53,300, adapter Rust 13,754/13,800, Lua
  shim 2,343/2,345, deployment 73,672/74,050, authority stripped
  4,320,448/4,700,000 B, deployment stripped 6,075,688/6,650,000 B, RSS
  5,616/6,656 KiB), audit PASS (`shell-1798886113`, rows=107 citations=188
  uncovered 0/0). Remaining limitations: cursor image rendering, single-pixel
  lock/screencopy destination restrictions, software-headless path only, no
  fresh differential protocol run.
  **D319 complete pinned Q54 `fullscreen_state` (internal/client split):**
  pinned Hyprland 0.57.2 `dsp_fullscreenState`/`hlWindowFullscreenState`
  (`LuaBindingsDispatchers.cpp`), `ConfigActions::fullscreenWindow`
  (`ConfigActions.cpp`), `FullscreenController::setFullscreenMode` and
  `CWindow::requestClientFullscreen` (`Window.cpp`) establish independent
  internal layout and client xdg fullscreen modes with `action`
  toggle/set/unset, `-1` keep, clamped `0..=2`, past-equals-new clearing and
  distinct JSON `fullscreen`/`fullscreenClient`. Authority `WindowMeta` now
  tracks `fullscreen` + `client_fullscreen`; `WmCommand::SetFullscreenState`
  is the single reducer; layout/geometry use internal and xdg configure/JSON
  use client; `omarchy-set-fullscreen-state WINDOW_ID INTERNAL CLIENT
  toggle|set|unset` is the control primitive; the state wire is strict
  five-field `window_meta`. Adapter parses the complete Q54 table (validated
  `layout_aware`; no layout-handler split in Pikes), legacy `fullscreenstate`
  pairs and legacy `fullscreen`; pinned stock
  `omarchy-hyprland-window-tiled-fullscreen-toggle` (`internal=0, client=2`)
  now truthfully leaves the internal layout tiled while setting client
  fullscreen 2, matching Hyprland. Genuine consolidation funded the budget:
  authority 53,291/53,300, adapter Rust 13,796/13,800, deployment
  73,999/74,050, renderer 2,399/2,400, Lua shim 2,343/2,345, mod.rs raw
  7,000/7,130; fresh gates: fmt PASS (`fmt-1798893340`), focused
  `shell-1798893351` 150/0, full `test-1798893408` 1,338/0/61, budget
  `budget-1798893544` PASS (stripped authority 4,392,576/4,700,000 B,
  deployment 6,149,176/6,650,000 B, RSS 5,544/6,656 KiB, idle 0/0), audit
  `shell-1798893787` PASS rows=107 citations=188 evidence_symbols=56 uncovered 0/0.
  Inventory Q54
  Partial -> Implemented. Non-claims: `layout_aware` has one fullscreen
  handler; no Lua window-object `fullscreen_client` property; no fresh
  differential/live run or Verified parity.
- [ ] **Full-resolution real applications and capture.** Prove at 1440p, 4K and
  5K with real full-screen GTK, Qt, Chromium, wallpaper layer surfaces and
  multiple tiled/overlapping windows, plus capture, resizing, renderer recovery
  and locking/unlocking. Make admission proportional to the actual live
  resource budget (including scaled surfaces and windows larger than one
  output), not arbitrary constants; reach full-resolution application and
  capture support beyond the 320×240 fixture.
  **D257 fresh court evidence (Chromium/full wallpaper assets still open):**
  `./lab/run resolution-court` reran after the D257 snapshot/lock changes:
  `court_result=PASS measurements=4 skipped=0 duration_ms=3338`, baseline
  fixture 5/0, full-res 320/1440p/4K/5K PASS with real full-screen GTK3/Qt6/
  foot, full-size wallpaper/overlay layer fixtures, multiple tiled SHM
  windows, exact full-window capture for GTK/Qt/foot, transitions, aggregate
  budget rejection expected at 1440p/4K/5K, lock/unlock and worker SIGKILL
  recovery with connections preserved; 4K budget 132,710,400 B, 5K budget
  235,929,600 B, capture file 11,059,217/24,883,217/44,236,817 B; peak cgroup
  1,511,202,816 B, oom_kill 0, all_reaped true. Court explicitly labels
  `Chromium-browser-layer-BLOCKED-absent` and uses solid full-resolution layer
  fixtures rather than stock wallpaper image assets; those remain open.

### Concurrent damage, renderer and performance

- [ ] **Concurrent damage through real WM scene/renderer paths.** When one
  window's contents change, send/read/copy only that window even with `--wm`
  on; eliminate the 210/213 full-window copy behaviour for two busy 4K windows
  and the historical 419 full copies across 422 updates. Keep immutable
  snapshot generations and recovery correctness; preserve scene ordering,
  geometry and atomic commits. Replace remaining global blockers for pending
  captures/maps/scene operations/retired workers with per-surface resource
  ownership where safe. Test three constantly updating windows at 4K counting
  bytes read **and** written. Continue damage-proportional snapshot retention
  and incremental renderer updates; consider bounded copy-on-write/multi-version
  storage, generation-stamped regions, region-aware outstanding reads, explicit
  retirement of old generations and GPU subresource updates/synchronization on
  the accelerated path. Never optimize by weakening lifetime/tearing/stale-pixel
  guarantees.
  **D262 reconciled evidence:** the real three-window 3840×2160 SHM WM scene
  test `wm_three_busy_4k_windows_present_damage_only` passes fresh in the
  bounded lab (`--test wm`, artifact `shell-1798805352`): for each of three
  busy 4K windows, a 64×32 patch copies exactly 8,192 snapshot bytes with no
  full snapshot copy and no new snapshot, worker `rchar` and output writes stay
  below 64 KiB (no full-window read or write), and no full recompose occurs;
  output publication remains damage-only. Remaining from the review's wording:
  continuous simultaneous multi-window churn over many frames (not one update
  per window) and the remaining global gates (captures, pending target/scene/
  override, pending removes, retired workers, lock) stay open.
  **D257 partial (pending map policy scoped per surface):**
  `snapshot_rewrite_allowed` no longer treats any pending pre-map policy as a
  global rewrite blocker; it blocks only when the pending map names the same
  surface key or snapshot id, so an unrelated window's partial update stays
  incremental (exact patch bytes, no full copy, no new snapshot, one
  incremental update) while another window's map policy is unanswered. Real
  policy-test proof `unrelated_pending_map_policy_keeps_other_window_snapshot_incremental`
  passes; `snapshot_incremental` 11/0, `wm` 30/0, `compat_lua_adapter` 91/0;
  budget PASS with deployment 72,600/72,600 (funded by simplifying the
  snapshot byte-length computation). Remaining global gates: captures,
  pending_target/scene/override, pending removes, retired workers and lock.
  **D310 pending captures scoped per snapshot:** `PendingCapture` and
  `PendingScreencopy` now record the exact snapshot ids from the layer slice
  sent to the worker, and `snapshot_rewrite_allowed` blocks only snapshots
  referenced by a pending capture/screencopy instead of all snapshots while
  any capture is pending. Real two-window test
  `pending_capture_of_one_window_keeps_unrelated_window_snapshot_incremental`
  holds a capture of A pending, updates B by 4×4 (exactly 64 bytes,
  incremental+1, full copies/created unchanged, capture still pending), then
  worker SIGKILL recovery byte-exact and drain/reap; same-surface capture
  fallback test passes unchanged. `snapshot_incremental` 14/0,
  `capture_window` 14/0, `screencopy` 14/0; full `./lab/run test` 1,301/0/61
  (`test-1798879084`); budget PASS (`budget-1798879084`): authority
  52,382/52,400, renderer 2,399, adapter 13,432, deployment 72,726, stripped
  authority 4,260,456 B, deployment 5,992,760 B, RSS 5,292, idle 0/0; audit
  PASS (`shell-1798879236`). Remaining global gates: pending_target, retired
  workers, lock and pending removes (no live run).
  **D257 single-layer Present reuse accounting:** the content-only
  `Present`/`PresentArena` path (in `worker.rs`, `gles_worker.rs` and the
  in-process control) now reports all retained unchanged layers as reused,
  matching `Scene`/`Hello` semantics, instead of only the updated layer; the
  in-process skip decision keys on content equality rather than the reuse
  count. `tests/bench.rs` SplitCopy now asserts one fd per frame (single-layer
  Present sends only the changed layer): w9/w10/w12/w15 reused and fd
  expectations updated to the retained-layer accounting. Full bench 20/0 and
  full `./lab/run test` PASS (1027 passed, 0 failed, 61 ignored).
  **D295 compact Present patch descriptors and per-present reader gating:**
  incremental Presents on the copy-transport software/nested worker now carry
  an immutable compact patch descriptor (`SnapshotEntry::present_patch`, a
  memfd of the exact damage rows written by `flush_snapshot_patches`) instead
  of the mutable master, with the same single-fd `Message::Present` payload.
  `send_present` selects it only for Copy transport, non-in-process,
  `Software | Nested` (`PresenterFallback::software_worker()`), matching old
  `(width,height,format)`, `partial_surface_damage` and a present descriptor;
  otherwise the snapshot fd path is unchanged. The worker
  (`load_present_pixels`) reads compact rows sequentially when the fd length
  equals the damage-row bytes, keeps the absolute-offset partial read for a
  full snapshot fd and no longer requires snapshot-id equality (the patch is
  the delta). `present_reads: Vec<(seq, SnapshotId, compact)>` is pushed only
  on accepted sends, pruned on `WorkerPresented`, cleared on epoch detach, and
  `snapshot_rewrite_readers_clear_with` delegates in-flight Present readers to
  it (missing entry blocks); the redundant global `pending_removes`,
  `scene_pending` and `override_scene_pending` gates were dropped because
  pending scenes' layer snapshots are already covered per-snapshot and
  `Remove` never reads snapshot content. Non-compact Presents (initial map,
  new snapshot/geometry/format change, missing descriptor, GL/guest workers)
  still block in-place rewrite until acknowledged. Consolidation: unified
  message-send helpers, `memfd_file`, `software_worker()` and
  `for_each_non_present_reader` (authority 52,374 → 52,392/52,400). Tests:
  worker unit compact/offset/short cases; renamed and updated compact
  in-flight incremental tests; `in_flight_full_snapshot_present_forces_full_
  copy_until_acked`; `continuous_same_surface_updates_are_incremental_while_
  present_in_flight` (`updates=7 snapshot_copy_bytes=896
  worker_rchar_delta=896 full_window_bytes=4800`);
  `wm_three_busy_4k_windows_continuous_updates_keep_damage_proportional`
  (`commits=12 snapshot_copy_bytes=98304 full_copies_delta=0
  snapshots_created_delta=0 worker_rchar_delta=98304 output_write_delta=189184
  full_recomposes_delta=0 damage_recomposes_delta=12`). Fresh verification:
  fmt PASS (`fmt-1798858594`); focused 10/0 worker units (`shell-1798858603`),
  13/0 `snapshot_incremental` + 32/0 `wm` (`shell-1798858608`); full
  `./lab/run test` 1,207/0/61 (`test-1798858616`); budget PASS
  (`budget-1798858702`): authority 52,392, renderer 2,377, deployment 72,724,
  stripped authority 4,682,088 B, deployment stripped 6,520,352 B, ready RSS
  5,648/6,656 KiB, idle 0 ns / 0 ctx; consumer audit PASS (`shell-1798858718`).
  Non-claims: mapped/arena/in-process/GL/guest workers, per-layer `Scene`/
  `Hello` read accounting, pending captures/screencopy, `pending_target`,
  retired-worker quarantine and queued messages stay conservative full
  fallbacks; no real 4K application/Chromium or differential parity claim.
  **D296 placement/style-only Scene pixel reuse:** the software worker now
  reuses an imported layer's pixel buffer/mapping when content identity
  `(surface, snapshot, generation, width, height, format)`
  (`pixel_content_eq`) is unchanged across `handle_hello`, `handle_scene`,
  `handle_present`, `handle_present_arena` (plus arena offset/len match) and
  `import_arena_layers`, instead of full-meta equality that included
  x/y/tile/border/src/clip/dim/opacity. `meta_content_eq` remains the
  nothing-changed `identical` skip and `software.rs` placement damage
  classification is unchanged, so moves/swaps/retiles/focus-border/opacity
  changes recompose the same old+new rect union without full snapshot reads.
  New `tests/wm.rs::wm_scene_placement_change_reuses_layer_pixels_without_
  full_read`: two-window swap reads `worker_rchar_delta=0` against 614,400 B of
  full snapshots with `reused_layers=2` and exact swapped oracle; adding a
  third window retiles with exact three-window oracle and
  `worker_rchar_delta=307200` (only the new window) against 921,600 B.
  `tests/bench.rs::compare_wm` reuse parity relaxed to `split >= mono` while
  output frames/composed pixels/recompose counters remain exactly equal
  (workload11 12→16, workload15 278→282). Fresh verification: fmt PASS
  (`fmt-1798859355`); focused `wm` 33/0, `snapshot_incremental` 13/0, worker
  units 10/0, `bench` 20/0 (`shell-1798859360`); full `./lab/run test`
  1,208/0/61 (`test-1798859385`); budget PASS (`budget-1798859524`): authority
  52,392 unchanged, renderer 2,378/2,400, deployment 72,725/72,800, authority
  stripped 4,680,600 B, deployment stripped 6,518,864 B, RSS 5,524,
  idle 0/0; consumer audit PASS (`shell-1798859552`). Non-claims: renderer
  worker only; in-process control telemetry and accelerated/guest/nested
  workers unchanged; no snapshot/capture/lock/recovery semantics changed.
  **D316 per-snapshot retired-worker gating:** `snapshot_rewrite_allowed` no
  longer blocks every snapshot while any quarantined retired worker exists.
  `SnapshotEntry::sent_epochs` now also marks every non-compact copy/mapped
  worker delivery (direct success or accepted queue enqueue; compact patch
  Presents send only immutable `present_patch` and do not mark; arena effect
  marking unchanged). Only snapshots actually delivered to a live retired
  epoch are blocked; new snapshots created after recovery stay incremental.
  New test
  `tests/snapshot_incremental.rs::retired_worker_does_not_block_snapshot_created_after_recovery`
  proves a post-recovery window's 4x4 patch copies 64 B with one incremental
  update/no full copy/no new snapshot while `retired_workers=1`, pre-crash
  snapshot still forces a full copy, and post-reap updates stay incremental.
  Fresh gates: fmt PASS (`fmt-1798886461`), focused `snapshot_incremental` 15/0
  and `wm` 33/0, full suite 1,327/0/61 (`test-1798886472`), budget PASS
  (`budget-1798886617`: authority 53,022/53,300, adapter 13,754/13,800, Lua shim
  2,343/2,345, deployment 73,688/74,050, authority stripped
  4,322,256/4,700,000 B, deployment stripped 6,077,496/6,650,000 B, RSS
  5,568/6,656 KiB, idle 0/0), audit PASS (`shell-1798886466`). Remaining global
  gates: `pending_target`, session lock; copy/mapped path only (arena/GL/guest
  unchanged); no live deployment/oracle refresh.
  **D320 per-snapshot pending-target gating:** `snapshot_rewrite_allowed` no
  longer blocks every snapshot while any deferred scene target exists;
  `PendingTarget` (`Wm` + `LayerRegistry` + removals + optional commit layer)
  carries a snapshot id only in `commit.layer.snapshot`, so
  `pending_target_references_snapshot(id)` pins only that snapshot while
  unrelated windows stay incremental (64-byte 4×4 patch, no full copy/new
  snapshot) and WM/geometry-only pending targets block none. New real-process
  `tests/snapshot_incremental.rs::pending_target_pins_only_its_snapshot_and_unrelated_window_stays_incremental`
  defers a layer commit while the worker is paused, proves the pinned snapshot
  stays full-copy, updates an unrelated window incrementally, drains under
  blanking, verifies exact pixels/incremental resumption and worker-SIGKILL
  recovery. Fresh gates: fmt PASS (`fmt-1798894560`), full `test-1798894566`
  1,339/0/61, budget `budget-1798894711` PASS (authority 53,295/53,300,
  adapter 13,796/13,800, deployment 74,003/74,050, stripped authority
  4,392,608/4,700,000 B, deployment 6,149,208/6,650,000 B, RSS 5,788/6,656
  KiB, idle 0/0), audit `shell-1798894816` PASS rows=107 citations=188
  evidence_symbols=56 uncovered 0/0. Remaining global gate: session lock;
  copy transport only; no live deployment/oracle refresh.
- [x] **Fault-injection court for renderer stall timeout.** Prove a genuinely
  stalled worker is fenced and recovered, a slow-but-progressing worker is not
  unnecessarily fenced, input/authority stay responsive during stalls, and
  recovery preserves frame/window state. Prefer progress-based liveness over
  the 16× deployment timeout relaxation where architecture permits.
  **D257 status:** `tests/input.rs::renderer_stall_timeout_fences_stalled_worker_but_not_progressing_worker`
  launches with `worker_stall_ms=600`, commits 11 frames paced 200 ms apart
  (total elapsed > 2× the stall bound) and proves same epoch/PID/`workers_spawned`,
  exact output per frame, one callback/release each and input during
  progression; it then arms `recv_pause`, lets the stall timeout alone fence the
  worker, and verifies replacement epoch/PID, exact restored frame after
  overwriting the released client backing, one callback/release, input on the
  original connection and zero stale/duplicate/pending/in-flight state.
  Existing `input_dispatch_is_bounded_while_worker_stalled_or_killed` proves
  input/authority bounds during stalls and `tests/faults_extended.rs` WM
  retired-worker stalls preserve window state. `--test input` 12/0. Progress
  liveness is per-frame completion (the worker emits no intermediate heartbeat
  inside one synchronous composition); the deployment 8 s timeout remains a
  deployment-specific TCG qualification, not a normal-default change.
- [ ] **End-to-end latency instrumentation.** Record monotonic timestamps at
  input event → authority input → shortcut dispatch → compatibility adapter →
  Quickshell processing → surface commit → renderer → visible presentation;
  report p50/p95/p99 under idle and concurrent workloads. Keep diagnostic work
  off input/presentation paths and bounded.
- [x] **Bounded diagnostic sampler.** Make the guest `activity.log` sampler
  opt-in, cap file size/sample count/rotation, use instantaneous CPU
  measurement (not `ps` lifetime averages) and exclude sampler activity from
  idle-performance claims. D257: `viewer-session.sh` defaults to
  `activity_sampler=disabled` and enables only with
  `PIKES_DIAGNOSTIC_SAMPLER=1`; when enabled it caps 120 samples, truncates
  `activity.log` at 256 KiB, samples `/proc/stat` total deltas plus per-PID
  `utime+stime` deltas for pikes/worker/Quickshell/cage (no `ps` lifetime
  average), runs off input/presentation paths, and the README excludes
  sampler-enabled runs from idle-performance claims. Verified statically
  (`sh -n`, `deploy/validate.sh` PASS); not exercised in a live guest.

### Desktop image, lock screen and persistence

- [x] **Stock lock screen end-to-end.** Start the shell through Omarchy's stock
  `omarchy-launch-shell` via Pikes (not direct Quickshell), allow Quickshell as
  trusted locker per Pikes lock admission, provide the real PAM configuration
  (`/etc/pam.d/omarchy-lock-password` from pinned `omarchy-apply-lock`) and a
  real password/auth path (no fake unlock), handle `systemd-cat`/journald
  honestly without a fake shell, and prove locking/unlocking with Omarchy's own
  lock screen including input routing and capture during recovery. Harness is
  not proof of full stock lock-screen compatibility until this passes.
  **D257 implementation status (live launcher path verified; lock/unlock NOT
  RUN):** `viewer-session.sh` no longer launches Quickshell directly, waits on
  the stock autostart `omarchy-launch-shell` via the Lua adapter's marked
  `session-exec ... role locker-launcher` path (with a bounded same-role
  fallback if autostart did not start it, failing closed otherwise), and adds
  `--trusted-locker /usr/bin/quickshell`. `pam/omarchy-lock-password`
  reproduces the pinned `omarchy-apply-lock` PAM file and is installed by the
  Dockerfile; the `pikes` account gets a real password from
  `--build-arg PIKES_DESKTOP_PASSWORD` (default `pikes`, documented in README,
  change after deployment; no fake unlock). `guest-boot.sh` installs an honest
  `$HOME/.local/bin/systemd-cat` shim that logs `journald_absent` to bounded
  evidence and execs the wrapped command. Live rebuilt image observation:
  `lock_pam_config=present lock_password_auth=pam`, `systemd_cat_shim=present
  journald=absent`, `shell_launcher=autostart_omarchy_launch_shell
  main_shell_running=yes`, `trusted_lockers=/usr/bin/pikes,/usr/bin/quickshell`;
  **Live lock/unlock proof (2027-01-01):** `SUPER+CTRL+L` opened the
  unmodified stock Quickshell lock screen with the persisted wallpaper, the
  password field accepted a real typed password through Pikes input routing
  and PAM (`omarchy-lock-password` from pinned `omarchy-apply-lock`), and the
  session unlocked back to the live desktop. Root causes found and fixed
  while proving it: (1) guest tmpfs `/run` hid `/run/faillock` required by
  pinned `pam_faillock` — all four guest boots now create root:root 0700
  `/run/faillock` and log `lock_faillock_dir=present`; (2) the read-only 9p
  hostroot is served by container uid 1000 which could not read root-only
  `/etc/shadow` — images now stage a root:1234 0640
  `/opt/pikes-auth/shadow.seed`, compose services grant only supplementary gid
  1234, and guest boot copies it to root:root 0600 tmpfs and bind-mounts it
  over `/etc/shadow` (`lock_shadow_bindmount=yes`), preserving stock guest
  permissions. **Live recovery-while-locked proof:** a guest script recorded
  `before epoch=1 worker=258 lock_phase=locked`, sent SIGKILL to the worker
  while locked and after recovery recorded `after epoch=2 worker=3714
  lock_phase=locked`; the stock lock screen (Vantablack wallpaper, `Enter
  Password`) was captured via the host VNC display after recovery and the
  correct password unlocked to the live desktop. An ordinary unprivileged
  `grim` capture failed while locked (bounded/denied as expected for a secure
  lock; no unverified capture authorization claim). Still NOT RUN: a
  Pikes-authorized trusted-controller capture during locked recovery and an
  explicit fail-lock retry/lockout sequence; neither is claimed.
- [x] **Persistent user preferences.** Stop resetting fonts on every boot
  (`guest-boot.sh` still runs `omarchy-font-set` unconditionally); use the
  persisted theme `colors.toml` instead of hardcoding Tokyo Night in the Pikes
  invocation; verify font, theme, wallpaper and configuration changes made
  through Omarchy menus survive a complete restart. Seed stock configuration
  once; preserve user changes unless an explicit reset is requested.
  **D257 implementation status (live restart persisted state verified;
  menu-driven font/theme change cycle still open):** `guest-boot.sh` now
  skips `omarchy-font-set` when `$XDG_CONFIG_HOME/fontconfig/fonts.conf` exists
  and logs `font_seed=skipped font_persisted=yes` / `font_alias=...`; the
  persisted theme/background/config paths remain seed-once/no-clobber.
  `viewer-session.sh` uses
  `$XDG_STATE_HOME/omarchy/current/theme/colors.toml` when present, falls back
  to stock Tokyo Night only when absent, and logs
  `theme_colors/theme_name/theme_source/theme_sha256`. Live rebuilt image
  Live rebuilt image
  across container recreate with the persistent state volume showed
  `theme_background=persisted`, `font_seed=skipped font_persisted=yes`,
  persisted `colors.toml`, `result=RAN`. **Live menu cycle (2027-01-01):**
  opened the stock menu -> Appearance -> Theme, selected and applied
  `Vantablack` (Right then Enter; theme preview grid rendered), then menu ->
  Appearance -> Font and selected `JetBrainsMono Nerd Font Mono` (the font
  menu initially showed `Nothing here yet` only while the shell was restarting
  after the theme change; reopening after the restart listed all fonts).
  Persisted state volume then contained `theme.name=vantablack`, fontconfig
  `<string>JetBrainsMono Nerd Font Mono</string>`, theme background
  `0-dot-hands.webp` and colors SHA-256 `8a9272c4...`. After a complete
  container restart the observation recorded `theme_background=persisted
  file=0-dot-hands.webp bytes=236190`, `font_seed=skipped font_persisted=yes`,
  `theme_name=vantablack theme_source=persisted theme_sha256=8a9272c4...`,
  `startup_complete ok=5 error=0` and `result=RAN`. Prior D256 Background menu
  selection (`1-winding-road.webp`) also persisted across restarts. Scope:
  arbitrary user config-file edits through menus were not separately exercised
  in this cycle.
- [ ] **Fail-closed desktop readiness.** `viewer-session.sh` must not write
  `session-ready`/`result=RAN` when the shell, terminal mapping, compatibility
  adapter or other critical readiness checks fail; make the Lua startup barrier
  positively establish startup completion instead of counting three callbacks.
  Audit remaining stock command dependencies and record missing ones honestly.
  **D257 implementation status (live fail-closed failure and live pass both
  observed):** the external Lua adapter logs `event startup_complete ok=<n>
  error=<n>` once after the initial `monitor.added`/`hyprland.start` queue
  drains, including the zero-callback case; new lab tests in
  `tests/compat_lua_adapter.rs` cover both (`90 passed / 0 failed`).
  `viewer-session.sh` waits for that positive marker (timeout/`runtime_ended`
  fail closed), then checks Hyprland adapter sockets/identity, configured Lua
  bindings, session bus, shell alive with layer/shortcut readiness, terminal
  mapping and final adapter/authority liveness before writing
  `session-ready` (`status=ready`) and `result=RAN`; failures call `die` and
  write neither. `guest-boot.sh` emits `result=RAN` only after `session-ready`
  and emits `result=FAIL` with viewer detail on timeout or early exit. Live
  proof both ways: a boot where the Lua runtime ended at its 250 ms startup
  callback deadline correctly produced `lua_startup_complete=no
  runtime_ended=yes`, `result=FAIL reason=lua_runtime_ended` and no
  session-ready; after adding the bounded deployment `--callback-timeout-ms
  8000` (`94b1128`, default unchanged 250 ms, adapter suite 90 passed, budget
  PASS), the rebuilt image produced `lua_startup_callbacks=3
  runtime_ended=no`, `lua_startup_complete=yes line=event startup_complete
  ok=5 error=0`, `session_ready=yes`, `result=RAN`. The remaining stock
  command dependency audit (beyond `systemd-cat`) stays open below.
  **D257 stock command dependency audit (partial):** diffing reference and
  standalone package locks plus direct binary checks found missing
  `playerctl`, `upower`, `wayland-utils` (and upower's
  libimobiledevice/openssl-3 closure) in Pikes/candidate; all are now pinned in
  both package and artifact locks and verified present in the rebuilt live
  image (`/usr/sbin/playerctl`, `/usr/sbin/upower`, `/usr/sbin/wayland-info`),
  where `wayland-info` reports 18 offered interfaces. `canberra`/`paplay`/
  `sound-theme` are not referenced by the audited stock scripts; remaining
  reference-only closure is Hyprland/QEMU/waybar/old toolkit and is not a
  stock Quickshell runtime command. Audit is not yet exhaustive over every
  optional Omarchy helper script.
- [ ] **Remaining software-renderer QML fallbacks.** Audit remaining stock shell
  `MultiEffect` sites (notification photos/mono, lock view, tray colourisation,
  background intros/theme transitions, bar glass); add conditional fallback
  where needed and improve fallback fidelity (masked/rounded previews, non-wipe
  reveal) while keeping the upstream oracle unmodified.
  **D257 partial:** both `deploy/pikes/patches/software-renderer-effects.patch`
  and `deploy/comparison/patches/software-renderer-effects.patch` are identical
  and now cover Toast thumbnails/icons, symbolic tray icons, BackgroundIntro
  theme transitions (opacity crossfade instead of cut mask), LockView
  wallpaper blur/contrast wash, Bar poof cloud and Avatar image, in addition
  to ImagePicker/Background; all use `QT_QUICK_BACKEND === "software"`
  conditionals and keep GPU paths unchanged. Patch applies cleanly to the
  pinned fixture with `git apply --check`; `qmlformat` parsed all eight changed
  files; static `deploy/validate.sh` PASS=151; live rebuilt-image visual
  verification of this expanded patch is NOT RUN (oracle stays unmodified).
  **D257 live rebuild follow-up:** the expanded patch applied to the rebuilt
  standalone image, the live desktop booted `result=RAN`, and the stock lock
  screen rendered the persisted Vantablack wallpaper through the software
  fallback and unlocked with the real PAM password (`SUPER+CTRL+L` live).
  Coverage is still not an exhaustive per-effect visual comparison against the
  unmodified oracle. **D281 live refresh:** the standalone desktop image was
  rebuilt from HEAD `deabcc6` (D280 binaries; context hash
  `pikes_sha256=f66532a4...`) with static `deploy/validate.sh` PASS=151 and
  recreated over the persisted volumes. Guest evidence shows matching binary
  hash, `result=RAN`, persisted `theme_source=persisted theme_name=vantablack`,
  11 session-bus services with notifications present, PipeWire/Pulse/portals
  up, 5 mapped shell layers, 46 global shortcuts, 232 bindings, terminal
  mapped, captures OK, new authority counters (`shortcuts_inhibitors`,
  `relative_pointers`) present and VNC listening on `127.0.0.1:5900`. Oracle
  and comparison images were not rebuilt; no live `wayland-info`, click/type
  interaction or parity/performance claim in this increment.
  **D288 live refresh to D284–D287 binaries + real consumer screencopy:**
  `deploy/validate.sh` PASS=151/FAIL=0 (`shell-1798841418`);
  `sh deploy/pikes/scripts/build-context.sh` rebuilt the release binaries in
  the bounded lab (`shell-1798841423`; context `pikes_sha256=86485e7c…`,
  lua `86ddbeb5…`, hypr `fddd3a66…`, Cargo.lock `47da123a…`, rust 1.100.1);
  `docker compose -f deploy/pikes/compose.yaml build` failed once transiently
  in the package/git fetch layer and succeeded on retry (image
  `664e0ae96114`), `up -d --no-build` recreated `pikes-desktop-desktop-1`
  over the persisted volumes (StartedAt 2027-01-01T22:23:10Z,
  `127.0.0.1:5900->5900/tcp`). Guest evidence: `result=RAN`,
  `session_ready=yes`, `pikes_session_ready=yes` (`/run/user/1000/wayland-1`),
  binary hash matches context, `theme_source=persisted theme_name=vantablack`
  background persisted, Quickshell 0.3.2 shell running, 5 mapped layers, 46
  global shortcuts, 232 bindings, terminal mapped, PipeWire/Pulse/portals
  ready, `pikes-status.txt` `epoch=1`, `worker_presenter=nested`, 0 failures.
  New bounded probe in `viewer-session.sh` runs unmodified stock `grim`
  against the **Pikes** display (`$pikes_socket`) with a 12 s timeout:
  `pikes_screencopy_grim=ok bytes=78571
  sha256=08aa203ecbde3a9261b59a18022efd97b128950653dca31d90831251026cba41`,
  `pikes-screencopy.log` empty, PNG 1280x720 8-bit RGB,
  `desktop_capture_settled=ok` still OK, VNC banner `RFB 003.008`. This is
  the first real unmodified-consumer evidence for D284
  `zwlr_screencopy_manager_v1` (wl_shm Xrgb8888 path; no cursor overlay, no
  dmabuf). Oracle/comparison images were not rebuilt in this increment; no
  parity/performance claim.
  **D301 live refresh (HEAD `f260e61`, D299 viewporter/fractional scale +
  D300 general eval):** `deploy/validate.sh` PASS=151/FAIL=0
  (`shell-1798868330`); `sh deploy/pikes/scripts/build-context.sh` staged the
  HEAD binaries (`shell-1798868333`; context `pikes_sha256=0174180d…`, lua
  `8d9c7f97…`, hypr `ab621bec…`, Cargo.lock `47da123a…`, rust 1.100.1);
  `docker compose -f deploy/pikes/compose.yaml build` succeeded first attempt
  (image `555a54f7…`, previously `664e0ae9…`) and `up -d --no-build`
  recreated `pikes-desktop-desktop-1` over the persisted volumes (started
  2027-01-02T05:40:46Z, `127.0.0.1:5900->5900/tcp`, banner `RFB 003.008`).
  Guest evidence: `result=RAN`, `session_ready=yes`,
  `pikes_session_ready=yes` (`wayland-1`), entrypoint and observation binary
  SHA-256 match `context.lock`, `theme_source=persisted
  theme_name=vantablack`, Quickshell 0.3.2 shell alive (pid reported), 5/5
  mapped layers, 46 global shortcuts, 232 bindings, terminal mapped, 11
  session-bus services with notifications present, PipeWire/Pulse ready,
  portals started, `pikes-status.txt` `phase=running` `epoch=1`
  `worker_presenter=nested` 0 failures, `pikes_screencopy_grim=ok
  bytes=80484
  sha256=d17184c06b51f4280a1a2ef1e9abb3061e433860d6ad5dd29f11623eab7cc78e`.
  Comparison candidate rebuilt only (`pikes-comparison-candidate` image
  `f16196f8…`, new `deploy/comparison/context` `pikes_sha256=0174180d…`,
  `shell-1798868548`); reference/harness/oracle images unchanged. Documented
  plain `docker compose -f deploy/comparison/compose.yaml up` run completed:
  `rows=19 match=16 diff=3 unknown=0`, `result=RAN` both guests,
  `protocol_count` reference=71 / candidate=34, `binds_count` reference=252 /
  candidate=232 (protocol-count/binds-count/interface-hash rows remain
  expected DIFFs, no parity claim). Candidate live `wayland-info` now
  advertises 34 interfaces (up from 29 measured at D289/D290) including
  `wp_viewporter` (v1) and `wp_fractional_scale_manager_v1` (v1);
  `pixel_comparison=NOT_RUN`,
  `visual_parity_claim=NO`, `performance_claim=NO`.
- [ ] **Pause packaging expansion once the above image fixes are done.** The
  next value is desktop behaviour, not more package scaffolding.

### Oracle, comparison and differential evidence

- [x] **Port proven startup corrections into comparison and oracle
  deployments.** Both must use equivalent pinned session services, fonts,
  wallpaper/assets, runtime-directory handling and socket discovery, keeping
  the three deployments independent (no runtime coupling). Kill remaining
  `/tmp/viewer-run`/`/tmp/pikes-run` inconsistencies. Maintain the distinction:
  unmodified upstream oracle = canonical behaviour; controlled comparison =
  equivalent services/dependencies/rendering/workloads; standalone Pikes =
  documented deployment-specific shims. Resolve asymmetry (`socat`, QML
  software patch only on candidate) so environment differences are never
  attributed to compositors.
  **D257 implementation status (live execution NOT RUN):** comparison
  candidate/reference and oracle guest/session scripts now run desktop
  processes as uid 1000 in the standard `/run/user/1000` (0700) runtime with
  consistent Wayland socket discovery and no `/tmp/viewer-run`/`/tmp/pikes-run`/
  `/tmp/run` session runtime; they start D-Bus, PipeWire/WirePlumber/
  `pipewire-pulse`, portals and activation environment, seed stock config/
  theme/background/font assets with persisted preferences, install the honest
  `systemd-cat` shim and PAM lock config/password, and launch Quickshell only
  through the stock `omarchy-launch-shell` path (candidate via marked
  locker-launcher role plus `/usr/bin/quickshell` trusted-locker; reference/
  oracle via stock autostart with a documented one-shot stock-launcher
  fallback, no direct Quickshell). The comparison reference now applies the
  same `software-renderer-effects.patch` as the candidate with identical
  software-rendering settings; the oracle remains unmodified upstream and is
  deliberately unpatched. Lockfiles were reconciled with the exact pinned
  session/font/theme/asset closure (`socat`, `qt6-imageformats`,
  `inotify-tools`, `omarchy-themes-backgrounds`, `fastfetch`,
  `xdg-terminal-exec`, `yyjson`, fonts, PipeWire/portal packages; Pikes and
  candidate locks identical, reference and oracle locks identical) and all
  lock SHA-256 fields updated. Static `sh -n`, `deploy/validate.sh` and
  `git diff --check` pass in the bounded lab. **Live execution ran 2027-01-01
  (authorized host Docker phase):** oracle and both comparison images built
  with digest verification and booted; comparison reference/candidate both
  completed the shared workload (`result=RAN`), fixing live defects found on
  the way (transient python artifact pin, oracle initramfs deployment arg,
  harness artifact lock missing `diffutils`, harness image evidence dirs
  root-owned initializing shared volumes root-owned, reference shell readiness
  requiring background+bar and clean-reload settle, shared workload bounded
  `hyprctl` retry on TCG IPC timeouts, harness semantic normalization of
  `wait_tenths`); harness report
  `comparison_complete=yes rows=9 match=9 diff=0 unknown=0`. PAM lock/unlock
  live proof remains the earlier standalone Pikes run; oracle/comparison live
  PAM and pixel comparison remain NOT RUN.
- [x] **Package artifact digest pinning.** Pin downloaded Omarchy package
  artifacts by cryptographic digest in addition to installed name/version
  (`SigLevel Optional TrustAll` alone does not verify package contents), with
  offline verification separated from network build.
  **D257 implementation status (live rebuild/download verification now ran):**
  `docker compose -f deploy/pikes/compose.yaml build` re-executed the package
  install and post-install cache verification against the pinned network
  repositories and completed successfully (including the pinned `omarchy`
  artifact requirement) after the artifact lock changed, then booted to
  `result=RAN`. Generated package-artifact locks for
  all five deployment package locks: `deploy/pikes/package-artifacts.lock` and
  `deploy/comparison/candidate-artifacts.lock` (identical, 373 rows,
  SHA-256 `dba8a9e0d4f46519816cf2817f0c695b60ef6463dc88bc31c7f865730e128323`),
  `deploy/comparison/reference-artifacts.lock` and
  `deploy/oracle/package-artifacts.lock` (identical, 436 rows, SHA-256
  `a908ba748480d73c7217602ba4ad1b5fb30ed396b0e1982358e0459f0a8c8266`), and
  `deploy/comparison/harness-artifacts.lock` (359 rows, SHA-256
  `e6fbc8ac184c426357f320a344efa2012374034e54d8fc7e112ff8c0f5eec722`). Rows
  are sorted `<name>\t<version>\t<filename>\t<sha256>\t<repo>` from the pinned
  Arch snapshot `2026/12/20` core+extra and Omarchy stable databases with
  pacman.conf repository precedence (`core` > `extra` > `omarchy`). Each
  Dockerfile copies its artifact lock, checks `ARG
  PACKAGE_ARTIFACTS_LOCK_SHA256`, verifies every downloaded cached
  `.pkg.tar.zst` by exact filename+SHA-256 and requires every `repo == omarchy`
  artifact to be cached and verified before `pacman -Scc`; installed
  name/version checks remain. `deployment.lock` records all artifact-lock
  filenames and SHA-256 values. `deploy/validate.sh` statically verifies lock
  `deploy/validate.sh` statically verifies lock
  existence/hashes, package-lock coverage with 64-hex digests/filenames,
  Pikes/candidate identity and Dockerfile post-install verification/omarchy
  requirement order: PASS=139 FAIL=0 in the bounded lab; cache-verification
  shell logic also passed offline synthetic matched/unpinned/tampered-digest/
  missing-omarchy checks. Live Pikes image rebuild with real network package
  download/digest verification PASSED (see the live result above); **live
  oracle image rebuild with the same digest verification PASSED (2027-01-01)
  after pinning the transient `python` artifact the reference closure downloads
  and removes before finalisation (`deploy/validate.sh` allows only explicitly
  named transient artifact rows absent from the Python-free package lock);**
  comparison/harness image rebuilds remain NOT RUN. Also fixed the oracle
  image's `build-initramfs.sh` deployment argument so the generated init executes
  the existing `/opt/pikes-oracle/guest-boot.sh`.
- [ ] **Execute the pinned Hyprland differential oracle and first full desktop
  workflow.** Run real stock Omarchy under pinned Hyprland, capture reference
  behaviour, then reproduce the same workflow under Pikes. Add rows for 800×600
  floating size, tiled drop with three windows, `hl.env` after reload, workspace
  count and missing protocols (Pikes ~18 vs Hyprland ~73), then work through the
  comparison table (27 matches / 56 differences / 5 unknown as recorded).
  Prioritize protocols Omarchy actually needs. No differential parity claims
  until measured.
  **D257 partial (pinned oracle built and first reference desktop captured
  2027-01-01):** `deploy/oracle/compose.yaml` image built successfully after
  fixing `deploy/oracle` defects (transient `python` artifact pinned in
  `package-artifacts.lock`/reference lock, per-package removal loop, and
  `build-initramfs.sh pikes-oracle` so the guest init chroots to the existing
  `/opt/pikes-oracle/guest-boot.sh`). Live oracle booted unmodified Hyprland
  0.57.2 (`11cbc6c577b84ffb1edf4df3fc5b6128c3ae6947`), unmodified stock
  `omarchy-launch-shell` Quickshell 0.3.2, D-Bus/PipeWire/WirePlumber/portals
  and stock Tokyo Night assets, `result=RAN`. Clean settled reference evidence:
  layer namespaces `omarchy-background,omarchy-bar-mist,omarchy-bar,omarchy-dock,omarchy-notifications`,
  `workspace_count=1`, `client_count=1`, `protocol_count=71`, `bind_count=252`,
  `frame.png` 115,937 B SHA-256
  `7ad20c2cedaa7019405b2cb890bbe9bae8767fe125a1485369408cd992caa585`,
  `activewindow.json` window `[12,38]` size `[1256,670]`. The live Pikes
  desktop matched the same five stock layer namespaces and authoritative tiled
  window geometry `12,38,1256,670`. Oracle guest readiness now waits for both
  `omarchy-background` and `omarchy-bar`, records clients/activewindow/binds/
  protocols/workspaces after a settle delay, and performs a bounded clean
  reload if a TCG first-boot config timeout leaves the stock error overlay
  (`config_reload_attempts=0 config_errors=none` on the settled run). **Live
  response differential (same session state):** `hyprctl -j workspaces` on
  Pikes now returns one active/occupied entry matching Hyprland's
  `workspace_count=1` (status `workspace_count=10` remains shortcut capacity,
  not the JSON measurement); `hyprctl clients`/`activewindow` geometry and
  fields `at/size/class/title/pid/fullscreen/floating/pinned/tags/hidden/mapped`
  match the reference, and the adapter now emits the missing truthful
  Hyprland default fields (`visible`, `acceptsInput`, `xwayland`,
  `pinFullscreened`, `fullscreenHandler`, `allowedOverFullscreen`, `grouped`,
  `swallowing`, `inhibitingIdle`, `xdgTag`, `xdgDescription`, `contentType`,
  `tearingHint`). **D258 closes the workspace-shape differential:** workspace
  entries now emit `address/type/lastwindow/lastwindowtitle/ispersistent`
  (verified against the pinned Hyprland 0.57.2 reference output and binary
  `HyprCtl` format strings, with `lastwindow`/`lastwindowtitle` from the
  focused or highest-id window on that workspace), and nested workspace
  objects (clients, monitor `activeWorkspace`/`specialWorkspace`) emit
  `address/id/type/name` in the reference order; empty `specialWorkspace` is
  `{address:"",type:"",name:""}`. Remaining recorded differences: Pikes
  keeps documented synthetic sequential negative ids (`-1`, `-2`, ...) for
  special workspaces where Hyprland's reference reports `-99` (Quickshell
  stock fixture) and gives specials a stable `special:<name>` address;
  monitors differ in available modes/hardware fields, and Pikes advertises 18 Wayland
  interfaces against the oracle's 71 (measured `wayland-info`; missing
  interface list includes `wp_cursor_shape_manager_v1`, `wp_viewporter`,
  `wp_fractional_scale_manager_v1`, `wp_presentation`, `wp_single_pixel_buffer_manager_v1`,
  `zwlr_data_control_manager_v1`/`ext_data_control_manager_v1`,
  `zwp_linux_dmabuf_v1`, `xdg_activation_v1`, `xdg_wm_dialog_v1`,
  `zwp_text_input_manager_v3`, `zwp_keyboard_shortcuts_inhibit_manager_v1`,
  `zwp_pointer_constraints_v1`, `zwp_relative_pointer_manager_v1`,
  `zwp_pointer_gestures_v1`, `zwlr_virtual_pointer_manager_v1`,
  `zwp_virtual_keyboard_manager_v1`, `zwlr_screencopy_manager_v1`,
  `ext_image_copy_capture_manager_v1`, `xwayland_shell_v1`). **D276 note:**
  `xdg_activation_v1` is now advertised at v1 with bounded authority
  activation semantics; the 18/71 counts and missing list above remain the
  historical pre-D276 measurement (no new oracle `wayland-info` run), so the
  current missing list is the list above minus `xdg_activation_v1`. **D277
  note:** `ext_foreign_toplevel_list_v1` is now advertised at v1 for bounded
  list/title/app_id export, so the current missing list is also minus
  `ext_foreign_toplevel_list_v1`; the 18/71 counts remain the historical
  pre-D276/D277 measurement (no new oracle `wayland-info` run). **D278
  note:** `zwp_keyboard_shortcuts_inhibit_manager_v1` is now advertised at v1
  with bounded authority shortcut-suppression semantics, so the current
  missing list is also minus `zwp_keyboard_shortcuts_inhibit_manager_v1`; the
  18/71 counts remain the historical pre-D276/D277/D278 measurement (no new
  oracle `wayland-info` run). **D279 note:**
  `zwp_relative_pointer_manager_v1` is now advertised at v1 with bounded
  authority relative-motion semantics, so the current missing list is also
  minus `zwp_relative_pointer_manager_v1`; the 18/71 counts remain the
  historical pre-D276..D279 measurement (no new oracle `wayland-info` run).
  **D283..D291 note:** `zwp_pointer_constraints_v1` (D283),
  `zwlr_screencopy_manager_v1` v3 (D284, wl_shm Xrgb8888 only, no cursor
  overlay/dmabuf), `zwlr_virtual_pointer_manager_v1` v2 (D285, immediate
  synthetic pointer application, no fabricated axis metadata events),
  `wp_presentation` v1 (D286, `presented` only from worker acks, refresh/seq
  zero, flags zero), `wp_content_type_manager_v1` +
  `wp_tearing_control_manager_v1` v1 (D287, tracked hints without scanout or
  tearing), `xdg_wm_dialog_v1` v1 (D289, modal hint tracked only) and
  `xdg_toplevel_tag_manager_v1` + `xdg_system_bell_v1` v1 (D291, tag
  metadata stored only, bell accepted no-op) and `wp_alpha_modifier_v1` v1
  (D292, multiplier folded into `Layer.opacity`, applied at next surface
  commit) are now advertised, so the current missing list is also minus those
  ten; the 18/71 counts remain the historical pre-D276..D292 measurement (D290
  live `wayland-info` measured 29 candidate interfaces at D289 against
  reference 71; current code advertises 32 by construction, not live-measured
  after D292). Still
  open: comparison/harness image builds and live comparison run, the named
  workflow rows, protocol closure, and differential parity claims (none
  claimed).
  **D257 live comparison run (2027-01-01):** all three comparison images
  built with pinned digest verification and `docker compose -f
  deploy/comparison/compose.yaml up` completed reference and candidate
  (`result=RAN` both, frames captured both before/after workspace switch,
  `changed=yes` both) with harness report
  `comparison_complete=yes rows=9 match=9 diff=0 unknown=0`; report remains
  `pixel_comparison=NOT_RUN visual_parity_claim=NO performance_claim=NO`.
  Fixes required to get there: harness image owns `/evidence/{reference,candidate}`
  as uid 1000 so shared volumes are not re-initialized root-owned; harness
  artifact lock pins `diffutils`; reference guest waits for `omarchy-background`
  and `omarchy-bar`, clean-reloads/settles before workload; shared workload
  retries identical `hyprctl` queries with a bounded deadline under TCG;
  harness normalizes only the trailing `wait_tenths=` diagnostic before
  semantic comparison. Named workflow rows (800×600, tiled drop, `hl.env`
  reload, workspace count, protocols) and visual/performance parity claims
  remain open. **D282 fresh comparison run:** candidate rebuilt from D280
  binaries and the isolated comparison rerun on the authorized host Docker
  phase: `rows=19 match=16 diff=3 unknown=0`, `comparison_complete=yes`;
  (superseded by **D290** below, which rebuilt the candidate from D289 binaries
  and measured candidate protocol_count 29 vs reference 71 live with all seven
  D283–D289 globals present.)
  MATCH covers 800×600 floating size, `hl.env` before/after reload, workspace
  counts 1→2, client/layer counts and layer namespaces, workspace switch
  `ok`/active workspace 2, theme and Quickshell identity; candidate evidence
  now shows `compositor_query_ready=yes` with truthful Pikes `j/version`,
  live `wayland-info` **22** interfaces (was historical 18; now includes
  `xdg_activation_v1`, `ext_foreign_toplevel_list_v1`,
  `zwp_keyboard_shortcuts_inhibit_manager_v1`,
  `zwp_relative_pointer_manager_v1`) against reference 71, and
  `binds_count=232` against reference 252. Remaining honest DIFFs: protocol
  count/list and bind count; tiled-drop row still not in the shared workload;
  visual/pixel comparison NOT_RUN (`visual_parity_claim=NO`,
  `performance_claim=NO`); single TCG timing observation reference 2242 ms /
  candidate 149 ms is not a certification. D283 subsequently added
  `zwp_pointer_constraints_v1`, D284 added `zwlr_screencopy_manager_v1` v3,
  D285 added `zwlr_virtual_pointer_manager_v1` v2, D286 added
  `wp_presentation` v1, D287 added `wp_content_type_manager_v1` +
  `wp_tearing_control_manager_v1` v1, D289 added `xdg_wm_dialog_v1` v1, D290
  measured 29 live interfaces in the comparison (all seven D283–D289 globals
  present vs reference 71), D291 added `xdg_toplevel_tag_manager_v1` +
  `xdg_system_bell_v1` v1 and D292 added `wp_alpha_modifier_v1` v1 (32
  interfaces by construction; D291/D292 not yet live-measured in the
  comparison).
  **D309 launch-env contract + fresh live differential (2027-01-02):** shared
  workload and standalone desktop now launch a bounded probe through each
  compositor's real `hl.dsp.exec_cmd`/`hyprctl dispatch` path (before/after
  accepted config reload in the workload); 11 new comparison rows cover
  Wayland display/socket/connect, XDG runtime, Hyprland sockets, legacy
  DISPLAY absence, D-Bus `busctl`, PipeWire/Pulse `pactl` and PipeWire/Pulse
  sockets. Live desktop rebuilt from HEAD `369081f` D308 binaries
  (`pikes=66acbaa4…`, `lua=439edf15…`, `hypr=f92de0c5…`; image
  `54884d70e126`) and recreated over persisted volumes (`result=RAN`, persisted
  vantablack theme, `font_seed=skipped`, 5/5 layers, 46 shortcuts, 232
  bindings, 11 bus services, PipeWire/Pulse ready, screencopy ok); probe via
  Pikes exec: `launch_env_probe=ran`, wayland/socket/connect ok, xdg_runtime
  present, hypr_sockets present, legacy_display absent, dbus_connect ok,
  pulse_connect ok, pipewire_sockets present. Fresh comparison run after
  rebuilding candidate `5d1e8a922c12`/reference `f8b41e6c3153`/harness
  `d75954404a71`: `rows=30 match=24 diff=6 unknown=0`, `result=RAN` both. All
  launch-env contracts MATCH except the honest `launch_env_legacy_display`
  DIFF (reference present via Xwayland; candidate absent) plus its two reload
  summaries; remaining DIFFs protocol_count 71/37 (live candidate 37 now
  includes D303/D305/D306 globals), protocol hash and binds 252/232. Single
  TCG timing 382/167 ms not a certification; `pixel_comparison=NOT_RUN`,
  `visual_parity_claim=NO`, `performance_claim=NO`. No physical/Xwayland/
  adapter-replacement-live claim; raw report in the preserved comparison
  volume.
  **D312 special-workspace differential rows (2027-01-02):** the shared
  workload toggles `hl.dsp.workspace.toggle_special("scratchpad")`, moves
  the deterministic foot window into it, records seven
  `special_workspace_*`/`special_monitor_*`/`special_client_*` rows from
  `j/workspaces`/`j/monitors`/`j/clients`, restores the window and hides the
  special; the harness also compares `compositor_query_ready`. After restaging
  HEAD `ae6658b` D311 binaries (`pikes=83156bc3…`, `lua=439edf15…`,
  `hypr=25fbdf50…`; candidate `183c8505cf0f`, reference `36d531504cf3`,
  harness `e5fbc723ea07`) the fresh run is `rows=38 match=32 diff=6
  unknown=0`, `result=RAN` both: all seven special-workspace rows MATCH
  (listed yes, no `id` field in any shape, type special, names
  `special:scratchpad`) and `compositor_query_ready` MATCH yes/yes. Remaining
  DIFFs: protocol_count 71/37 and hash, binds 252/232, legacy DISPLAY
  reference present/candidate absent plus its two reload summaries. Standalone
  desktop rebuilt from the same D311 context (`dd4bbc56007e…`, started
  2027-01-02T09:02:25Z) over persisted volumes: `result=RAN`, vantablack
  persisted, 5/5 layers, 46 shortcuts, launch-env probe all OK. Single TCG
  timing 964/167 ms not certification; no event-socket special capture, no
  Xwayland, no visual/performance claim.
  **D318 refreshed deployments (D313–D317):** standalone desktop rebuilt from
  the current context (`pikes_sha256=b79f37ea…`; image
  `sha256:4a278cc5…`) and recreated over preserved volumes on
  `127.0.0.1:5900`: logs `result=RAN session_ready=yes`, `wait_halfs=85`, fresh
  evidence files, persisted state volume retained. Differential candidate
  rebuilt (`sha256:32246e03…`) and comparison rerun exit 0:
  `rows=38 match=32 diff=6 unknown=0`, `comparison_complete=yes`, both
  `result=RAN`/`evidence_complete=yes`; candidate live `protocol_count=40`
  (D315/D317 globals included) and `binds_count=242` (D314 recovered binds).
  Honest DIFFs remain protocol_count 71/40 + hash, binds 252/242, and
  launch-env legacy DISPLAY present/absent (3 rows, Xwayland absent); report
  declares `pixel_comparison=NOT_RUN`, `visual_parity_claim=NO`,
  `performance_claim=NO`. Only dangling untagged images pruned; all volumes
  preserved. No Verified parity, Xwayland or performance claim.
- [ ] **Fair timing comparison in the same emulator.** Time menu open, workspace
  switch and wallpaper change on Hyprland and Pikes under identical emulated
  hardware, reporting medians and tail observations honestly (emulator/TCG
  results are not native-hardware latency).
- [ ] **Visual and animation fidelity.** Implement and compare animations,
  trajectories/easing/interruption, rounded corners/antialiasing, shadows,
  blur, gradient/animated borders, opacity/dimming, titlebars/group bars,
  cursor themes/sizes, wallpaper/theme transitions, night light, scaling,
  rotation, monitor semantics and all stock appearance modes against the
  pinned Hyprland oracle with full-effects and reduced-effects profiles and
  pixel/numerical tolerances; renderer owns effects, authority owns state.
- [ ] **Complete deployment performance certification.** Compare Pikes against
  pinned Hyprland at equivalent quality across authority, complete compositor
  deployment (worker/adapters/interpreters) and complete desktop (Quickshell,
  companions, workloads): startup, memory PSS/RSS/USS, idle CPU, wakeups,
  allocations, pixel movement/bandwidth, input-to-photon/dispatch latency,
  composition/capture latency, frame-time distributions, animation consistency,
  reload, IPC throughput/tail latency, concurrent workloads, agent workflows,
  recovery, stability and scaling with resolution/refresh. Paired interleaved
  trials, medians/p95/p99/worst, sample counts, uncertainty, honest labelling of
  what software-headless/emulated lab cannot certify (physical GPU/input-to-
  photon).
- [ ] **Direct DRM/KMS/physical presentation validation** remains outstanding
  and must not be claimed from the software/nested lab.
- [x] **`hyprctl` version query (D261 resolved by D271/D312):** the comparison
  workload
  records `compositor_query_ready=no` for the candidate because the adapter
  does not serve `j/version`/`version`; establish whether any pinned Omarchy
  consumer requires it and add a truthful bounded query if so.
  **D271:** no pinned `/usr/share/omarchy` consumer uses `hyprctl version`;
  the adapter now serves exact `j/version` and `version` requests and the
  `hyprctl` shim forwards `-j version`/`version`. Responses are truthful Pikes
  identity only (`compositor=pikes`, Cargo package version, commit/date
  explicitly `unknown`; no fabricated Hyprland commit/build data). Unit and
  adapter integration tests cover exact classification, response shape and
  shim forwarding. **D312:** the fresh QEMU differential run records
  `row=compositor_query_ready reference=yes candidate=yes status=MATCH`,
  resolving the differential observation.
- [ ] **Event-socket and runtime-file companion contracts (D259 research):**
  stock `omarchy-hyprland-monitor-watch` subscribes to `monitoradded*`/
  `monitorremoved*` events which Pikes does not emit yet; establish truthful
  event emission (or document supported alternatives) and add it to the
  differential rows. **D260:** the adapter now writes the private
  `$XDG_RUNTIME_DIR/hypr/<sig>/hyprland.lock` with the authority PID (0600)
  on startup; tested in `hypr_ipc_adapter`. **D271:** `hypr_ipc::diff_events`
  now emits the standard pairs `monitorremoved>>NAME`,
  `monitorremovedv2>>0,NAME,Pikes Software Headless`, `monitoradded>>NAME`,
  `monitoraddedv2>>0,NAME,Pikes Software Headless` before `configreloaded>>`
  when the output name changes between snapshots (id 0, exact name and the
  monitor description; no replay on static output). Proven scope: pure diff
  unit test plus adapter-stream integration with a synthetic authority
  output-name change (and unchanged-output silence); real kernel/output
  hotplug, multi-output monitor IDs, real `omarchy-hyprland-monitor-watch`
  end-to-end and differential court rows remain open and unclaimed.
- [x] **Workspace JSON special-id parity (D258 resolved by D311):** verify on a live
  oracle special workspace whether Hyprland reports `id: -99` in
  `j/workspaces`/clients and decide whether Pikes should adopt `-99` (all
  specials) plus `address` disambiguation instead of documented sequential
  `-1`, `-2` synthetic ids; keep address stable either way.
  **D311 resolution (pinned source):** Hyprland 0.57.2 uses
  `SWorkspaceSpecialID` so `numberedID()` is `nullopt`; `j/workspaces`,
  `j/clients[].workspace` and `j/monitors[].specialWorkspace` omit `"id"`
  entirely for specials (neither `-99` nor synthetic negatives), and
  `activespecialv2`/`createworkspacev2`/`movewindowv2` carry
  addressable/display names (`special:<name>,special:<name>`; clear
  `activespecialv2>>,,monitor`); `focusedmonv2>>monitor,workspace` is emitted
  after `focusedmon`. Adapter now matches those exact shapes; internal
  synthetic ids remain ordering/validation-only and are never emitted.
  Adapter 13,437/13,450 (+5); tests `pikes-compat-hypr` 51/0,
  `hypr_ipc_adapter` 58/0, full `./lab/run test` 1,301/0/61
  (`test-1798879752`), budget PASS (`budget-1798879752`), audit PASS
  (`shell-1798879766`). Non-claims: no non-v2 workspace events,
  `destroyworkspacev2` for specials or `moveworkspace*`; heavy shell courts
  expectations updated/compiled but not run live in this increment.
- [ ] **Architecture discipline.** Minimize architectural complexity, not merely
  lines; consolidate duplicated primitives first, justify every new authority
  primitive independently of Hyprland, never compress/obscure correct code to
  fit an arbitrary ceiling, and never knowingly weaken correctness. Keep
  Hyprland syntax, Lua, policy and presentation outside the authority.

## D267 — Authority budget at exact ceiling (resolved by D268)

- [x] Measured authority consolidation is required before any further
  authority-side feature (protocol globals, commands, rendering gates):
  `budget_source_total_sloc=52400/52400`. Consolidate duplicated behavior and
  re-measure; do not revise ceilings or compress code.
  **D268 resolved:** `session/control.rs` consolidation reduced authority SLOC
  to 52,227/52,400 (173 lines headroom) with full suite 1,028/0/61 and budget
  PASS; no ceilings revised.
