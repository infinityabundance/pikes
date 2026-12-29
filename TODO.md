# Pikes × Omarchy remaining programme (post-D200)

This is the concise, honest remaining-work tracker for the pinned Omarchy
Quattro programme. It does **not** replace the source-derived consumer matrix:
the governing roadmap is [`docs/Compatibility Atlas/Pikes-D186-Omarchy-Compatibility-Atlas.md`](docs/Compatibility%20Atlas/Pikes-D186-Omarchy-Compatibility-Atlas.md)
(rows S01–S12, I01–I05, Q01–Q15, E01–E18, H01–H07 and Phase 1–5 ordering),
with contracts in [`docs/contracts.md`](docs/contracts.md) and the
Laboratory/Target profiles and gates in
[`docs/compatibility-profile.md`](docs/compatibility-profile.md).

**Status today (D200):** bounded software-headless laboratory implementation
only; drop-in compatibility is a target and all Target gates remain
**OPEN / NOT MET**. The working-day court
(`./lab/run working-day-court`, `tests/working_day_court.rs`) records
**26 PASS / 8 SKIP / 6 BLOCKED / 0 FAIL** across 40 scenarios, all PASS lines
labeled `claim=pikes_only` software-headless 320x240. Evidence:
[`docs/evidence.md` D200](docs/evidence.md), contracts §101, decisions D200.
No claim of differential Hyprland parity, stock Omarchy certification, physical
GPU/DRM/seat/login, or browser/portal/service compatibility.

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
  emits only closed `symbol universal_paste <id>`, adapter protocol v4
  (`hello 4`, v3 rejected) translates to alias `<prefix>-u` with bounded
  staged `action universal_paste <alias>` and `action=0|1` ack, alias book/
  authority swap on matching accepted install, retain last-known-good on
  rejected installs, clear on accepted no-symbol install/disconnect/
  replacement, expose `adapter_action_installed=0|1` and queue through the
  existing bounded alias path; control `omarchy-adapter-action
  universal_paste` and exact Hyprland `o.universal_paste` require WM/
  unlocked/installed/connected with bounded refusals. Evidence: exact GTK3
  `script-gtk-text`, real foot `script-foot-text`, direct real Hyprland IPC
  `ipc-foot-text`, locked refusal with no callback/queued dispatch/app-log/
  lock-key leak, worker-SIGKILL action/connection preservation,
  `key_state_ops=6`, no stuck modifiers in
  `working-day-court-1798571887`/`-1798571907` (`universal_paste_script`
  PASS, 21/3/6/0 across 30), contracts §96. Plain/`--shift-insert` still
  require absent `wtype` (BLOCKED/SKIP); no arbitrary symbol/action,
  clipboard image/sweep/persist or diagnose schema change is added.
- [ ] **Stock Hyprland IPC/Lua closure for real scripts (OPEN; I02–I05,
  Q15).** Only the closed D191 query subset, D194 window-script dispatch
  closure, D195 closed `o.universal_paste` dispatch, D196 bounded
  window-rule placement/tag policy, D197 closed `window.tag`/`special:
  minimized` move/exact pinned eval focus-template subset, D198 bounded
  grouping closure, D199 closed pop-out pin/geometry/z-order/batch subset
  and D200 allowlisted single-output `hl.on`/live-query/closed callback
  window dispatch subset and closed Lua binding subset are served;
  generalized `eval`/Lua/expressions remain rejected outside the closed
  template; D193 adds the persistent external Lua runtime with bounded
  callbacks, timers, live window query/tag-derived state, closed
  `send_key_state` actions and pinned universal clipboard `SUPER+A/C/V/X`.
  Remaining consumer-validated forms: `layers`, `getprop`, `binds`,
  `instances`, `monitors all`, plain `activewindow`/`activeworkspace`,
  `switchxkblayout`, `reload`, `eval`/`keyword`/`configerrors`/`plugin`
  (fail-closed, bounded, out of authority), actual live device/layout data,
  workspace modes/runtime `workspace_rule`, runtime
  `hl.config`/`exec_cmd`/`animation`, multi-output/monitor/layer/startup
  events, remaining window-rule monitor-relative expressions/pin/idle/
  opacity/titlebar effects, monitors,
  animations, gestures, autostart, arbitrary user callbacks, legacy
  unquoted multiword hyprctl dispatch and other pinned script action
  symbols. Links: Atlas I01–I06/I15, Q01–Q15;
  `docs/contracts.md` §64/§92/§94/§95/§96/§97/§98/§101; audit Part 5.1.
  D200 closes allowlisted single-output `hl.on` execution, live
  window/workspace/monitor queries and closed callback window/focus dispatch;
  multi-output/monitor/layer/startup events, workspace-mode callbacks needing
  runtime `workspace_rule`, runtime `hl.config`/`exec_cmd`/`animation`
  effects and arbitrary Lua remain explicitly deferred/ignored.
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
  window-pop/transparency/group/titlebar.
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
  rule `pin=true`, visual decoration/animations, pointer drag/resize,
  multi-monitor pinned coordinates.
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
  Events use the shared bounded `omarchy-state` diff polled every 100 ms only
  while callbacks are registered, with ordered queues, lock suppression,
  reload old-callback cancellation + `config.reloaded`, worker-SIGKILL
  baseline/state preservation and pcall-redacted errors. Evidence:
  `lua-adapter-court-1798579868` PASS 2/2 and
  `working-day-court-1798579825`/`-1798580033` (`lua_event_callbacks` PASS,
  **26/8/6/0 across 40**, `workspace_modes_callbacks` SKIP), contracts §101.
  Remaining open/deferred: monitor/layer/startup/multi-output events,
  workspace-mode callbacks requiring runtime `workspace_rule`, runtime
  `hl.config`/`hl.exec_cmd`/`hl.animation` effects, arbitrary Lua/commands in
  authority.
- [x] **Authority window tags and bounded pre-map placement policy (D196;
  I11/I06/I15).** The external Lua adapter now parses the pinned closed rule
  property allowlist (`+/-tag`, `float`, `center`, literal `size`/`move`,
  `fullscreen`, `maximize`, `border_size=0..20`, `no_initial_focus`,
  `tile=true`; match only `class`/`title`/`initial_title`/`tag`) and evaluates
  ordered rules with the existing bounded `rule_match.rs` matcher; unsupported
  expressions/pin/idle/no_screen_share/no_focus/opacity/rounding/no_shadow/
  no_anim/keep_aspect_ratio, xwayland/content/float/fullscreen/pin matches,
  dynamic workspace modes and titlebar/hyprbars fields are counted by reason
  and never approximated (base pinned: 74 rule records, 51 unsupported). The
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
  monitor-relative expressions, pin/idle_inhibit/opacity/rounding/titlebar
  effects, xwayland/content matches, dynamic workspace modes,
  distinct initial-title tracking (D200 closed live `get_windows({tag})`).
- [ ] **Stock WM operations and rules (OPEN; I03, Q02, Q03, E01, E15).**
  D194 adds explicit `fullscreen_state` modes and focused-target bounded
  relative resize to the authority reducer; D196 adds authority-owned tags and
  the bounded pre-map placement policy slice above; D197 adds stock
  minimize-to-dock/dock restore. Remaining closed stock
  workflows: monitor-relative/pin/idle/opacity rule effects and remaining rule
  match keys, drag/resize and maximized/non-focused resize beyond
  D185/D194/D199/D200, floating and fullscreen interactions, focus-special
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
  keymaps and D189 agent text are verified, no IME engine in authority.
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
- [ ] **Budget hygiene:** D200 measured authority 45,668/46,600 (unchanged),
  adapter Rust 7,747/7,920, Lua shim 1,768/1,810 lines in the single shim,
  client presentation 3,165/3,300, deployment 59,827/61,100; authority
  stripped 4,364,672/4,420,000 B, unstripped 37,183,872/37,300,000 B;
  deployment stripped 5,847,760/5,980,000 B; Lua adapter unstripped
  4,365,272/4,460,000 B, stripped 925,488/1,048,576 B; Hyprland adapter
  unstripped 2,128,440/2,170,000 B and stripped 557,600/570,000 B; renderer
  remains 1,979/1,980. D200 deliberately revised adapter Rust/Lua shim/
  deployment SLOC and Lua-adapter unstripped/deployment stripped binary
  ceilings with documented rationale. Consolidate before further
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

## Verification snapshot (D200, bounded lab)

- `doctor-1798579867` PASS: `memory.max=17179869184`, swap 0, 2 CPUs, 256 PIDs.
- `lua-adapter-court-1798579868` PASS 2/2 (230 records = 84 native + 95
  aliases + 51 globals, 22 skipped; pinned `unique_events=8 registrations=12
  deferred=11`; pinned qconsole/pop callbacks ok; live queries; closed
  dispatch real GTK3/Qt6/foot geometry/tags/pixels; reload/lock/worker-SIGKILL/
  hostile callback); `usability-court-1798579814` / `-1798580056` PASS;
  `working-day-court-1798579825` / `-1798580033` PASS 26/8/6/0 across 40
  scenarios (new `lua_event_callbacks` PASS with `40,50,200x120`/
  `60,60,200x120`/timer `70,70,180x100` geometry, tags `d200-gtk,d200-qt,
  moved2,special,fullscreen,unfull`, worker kill, reload cancel; honest
  `workspace_modes_callbacks` SKIP); `omarchy-court-1798579879` 9/0;
  `lock-court-1798579968` 4/0; `wm-court-1798579971` 2/0;
  `capture-court-1798579974` 1/0; all oom_kill=0.
- `test-1798579976`: 657 passed / 0 failed / 51 ignored (peak 523,407,360 B,
  oom 0); `budget-1798580079` PASS (authority 45,668/46,600, adapter
  7,747/7,920, Lua shim 1,768/1,810, deployment 59,827/61,100, stripped
  authority 4,364,672/4,420,000 B, deployment stripped 5,847,760/5,980,000 B,
  Hyprland adapter unstripped 2,128,440/2,170,000 B and stripped
  557,600/570,000 B, Lua adapter unstripped 4,365,272/4,460,000 B, stripped
  925,488/1,048,576 B; documented measured adapter/shim/deployment/Lua-binary
  revisions); `footprint-1798580099` `budget_verdict=yes`.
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
  D190 special workspace/qconsole pixels, worker SIGKILL recovery, lock input
  isolation and synthetic `send_key_state` lock refusal, unmodified
  Quickshell baseline/workspace/special events/global-shortcut menu/stock
  clipboard text, `hyprctl` closed reads, real Lua reload/last-known-good
  runtime, hostile callback redaction/timeout and adapter-loss auto-release.
  Everything beyond this is open/skipped/blocked as listed above.
