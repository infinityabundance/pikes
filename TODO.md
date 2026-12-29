# Pikes × Omarchy remaining programme (post-D194)

This is the concise, honest remaining-work tracker for the pinned Omarchy
Quattro programme. It does **not** replace the source-derived consumer matrix:
the governing roadmap is [`docs/Compatibility Atlas/Pikes-D186-Omarchy-Compatibility-Atlas.md`](docs/Compatibility%20Atlas/Pikes-D186-Omarchy-Compatibility-Atlas.md)
(rows S01–S12, I01–I05, Q01–Q15, E01–E18, H01–H07 and Phase 1–5 ordering),
with contracts in [`docs/contracts.md`](docs/contracts.md) and the
Laboratory/Target profiles and gates in
[`docs/compatibility-profile.md`](docs/compatibility-profile.md).

**Status today (D194):** bounded software-headless laboratory implementation
only; drop-in compatibility is a target and all Target gates remain
**OPEN / NOT MET**. The working-day court
(`./lab/run working-day-court`, `tests/working_day_court.rs`) records
**20 PASS / 3 SKIP / 6 BLOCKED / 0 FAIL** across 29 scenarios, all PASS lines
labeled `claim=pikes_only` software-headless 320x240. Evidence:
[`docs/evidence.md` D194](docs/evidence.md), contracts §95, decisions D194.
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
- [ ] **Stock Hyprland IPC/Lua closure for real scripts (OPEN; I02–I05,
  Q15).** Only the closed D191 query subset, D194 window-script dispatch
  closure and closed Lua binding subset are served; D193 adds the persistent
  external Lua runtime with bounded callbacks, timers, live window
  query/tag-derived state, closed `send_key_state` actions and pinned
  universal clipboard `SUPER+A/C/V/X`. Remaining consumer-validated forms:
  `layers`, `getprop`, `binds`, `instances`, `monitors all`, plain
  `activewindow`/`activeworkspace`, `switchxkblayout`, `reload`,
  `eval`/`keyword`/`configerrors`/`plugin` (fail-closed, bounded, out of
  authority), actual live device/layout data, `hl.on` event execution,
  `get_windows({tag})`/workspace modes, runtime `hl.config`, authority-owned
  window-rule/tag/pin effects, monitors, animations, gestures, autostart,
  arbitrary user callbacks, legacy unquoted multiword hyprctl dispatch and
  `hyprctl dispatch o.universal_paste`. Links: Atlas I01–I06/I15, Q01–Q15;
  `docs/contracts.md` §64/§92/§94/§95; audit Part 5.1.
- [ ] **Stock WM operations and rules (OPEN; I03, Q02, Q03, E01, E15).**
  D194 adds explicit `fullscreen_state` modes and focused-target bounded
  relative resize to the authority reducer. Remaining closed stock workflows:
  authority-owned window rules/placement and tag/pin effects (D193 derives
  active-window tags in the adapter only), minimize/restore, groups/tags,
  drag/resize and absolute/floating/maximized/non-focused resize beyond D185/
  D194, floating and fullscreen interactions, focus-special dispatch, general
  named workspace selectors, stock titlebar interactions via native bounded
  geometry/Lua facade (no C++ plugin ABI), multi-monitor behavior. Must share the existing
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
  timer cleanup). Image transfer, sweep/persist, watcher restart,
  `hyprctl dispatch o.universal_paste` routing, lock/permission behavior and
  differential gate remain open beyond the verified text paths.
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
- [ ] **Budget hygiene:** D194 deliberately revised one measured ceiling for
  the required Hyprland adapter stripped binary: authority 43,848/44,200,
  adapter Rust 5,733/5,750, Lua shim 1,129/1,160 lines in the single shim,
  deployment 55,992/56,300; authority stripped 4,280,432/4,300,000 B;
  deployment stripped 5,589,568/5,700,000 B; Hyprland adapter stripped
  539,856/550,000 B (revised 536,000 -> 550,000 B with rationale); renderer
  remains 1,979/1,980. Consolidate before further growth and never exclude
  test code, split the Lua shim to evade its line metric, minify, or move
  code to game counters. Lab memory ceiling is `16g`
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

## Verification snapshot (D194, bounded lab)

- `doctor-1798569857` PASS: `memory.max=17179869184`, swap 0, 2 CPUs, 256 PIDs.
- `lua-adapter-court-1798570411` PASS (213 records = 67 native + 95 aliases +
  51 globals, 39 skipped); `usability-court-1798570353` / `-1798570364` PASS;
  `working-day-court-1798570375` / `-1798570394` PASS 20/3/6/0 across 29
  scenarios (new `pinned_window_scripts` PASS; `window_width_notification`
  BLOCKED); `omarchy-court-1798570419` 9/0; `lock-court-1798570520` 4/0;
  `wm-court-1798570524` 2/0; `capture-court-1798570527` 1/0; all oom_kill=0.
- `test-1798570531`: 629 passed / 0 failed / 50 ignored (peak
  2,535,071,744 B, oom 0); `budget-1798570616` PASS (authority 43,848/44,200,
  adapter 5,733/5,750, Lua shim 1,129/1,160, deployment 55,992/56,300,
  stripped authority 4,280,432/4,300,000 B, deployment stripped
  5,589,568/5,700,000 B, Hyprland adapter stripped 539,856/550,000 B);
  `footprint-1798570631` `budget_verdict=yes`.
- Real-consumer PASS slice: foot/GTK3/Qt6 editing and terminal, DE/FR layouts,
  agent text, pinned universal clipboard (`SUPER+A/C/V/X` with real
  `wl-copy`/`wl-paste`, GTK3, foot `Ctrl+Shift+V`), two-foot WM/resize/focus,
  pinned window scripts (focus-app, window-tile omitted/explicit,
  tiled-fullscreen-toggle + worker-SIGKILL fullscreen recovery, maximized
  `fullscreen_state` client 1, window-width geometry restore) through the
  private `hyprctl` shim, D190 special workspace/qconsole pixels, worker
  SIGKILL recovery, lock input isolation and synthetic `send_key_state` lock
  refusal, unmodified Quickshell baseline/workspace/special events/
  global-shortcut menu/stock clipboard text, `hyprctl` closed reads, real Lua
  reload/last-known-good runtime, hostile callback redaction/timeout and
  adapter-loss auto-release. Everything beyond this is open/skipped/blocked as
  listed above.
