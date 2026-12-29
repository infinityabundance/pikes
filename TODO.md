# Pikes × Omarchy remaining programme (post-D193)

This is the concise, honest remaining-work tracker for the pinned Omarchy
Quattro programme. It does **not** replace the source-derived consumer matrix:
the governing roadmap is [`docs/Compatibility Atlas/Pikes-D186-Omarchy-Compatibility-Atlas.md`](docs/Compatibility%20Atlas/Pikes-D186-Omarchy-Compatibility-Atlas.md)
(rows S01–S12, I01–I05, Q01–Q15, E01–E18, H01–H07 and Phase 1–5 ordering),
with contracts in [`docs/contracts.md`](docs/contracts.md) and the
Laboratory/Target profiles and gates in
[`docs/compatibility-profile.md`](docs/compatibility-profile.md).

**Status today (D193):** bounded software-headless laboratory implementation
only; drop-in compatibility is a target and all Target gates remain
**OPEN / NOT MET**. The working-day court
(`./lab/run working-day-court`, `tests/working_day_court.rs`) records
**19 PASS / 3 SKIP / 5 BLOCKED / 0 FAIL** across 27 scenarios, all PASS lines
labeled `claim=pikes_only` software-headless 320x240. Evidence:
[`docs/evidence.md` D193](docs/evidence.md), contracts §94, decisions D193.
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
- [ ] **Stock Hyprland IPC/Lua closure for real scripts (OPEN; I02–I05,
  Q15).** Only the closed D191 query subset and closed Lua binding subset are
  served; D193 adds the persistent external Lua runtime with bounded callbacks,
  timers, live window query/tag-derived state, closed `send_key_state` actions
  and pinned universal clipboard `SUPER+A/C/V/X`. Remaining consumer-validated
  forms: `layers`, `getprop`, `binds`, `instances`, `monitors all`, plain
  `activewindow`/`activeworkspace`, `switchxkblayout`, `reload`,
  `eval`/`keyword`/`configerrors`/`plugin` (fail-closed, bounded, out of
  authority), actual live device/layout data, `hl.on` event execution,
  `get_windows({tag})`/workspace modes, runtime `hl.config`, authority-owned
  window-rule/tag/pin effects, monitors, animations, gestures, autostart,
  arbitrary user callbacks and `hyprctl dispatch o.universal_paste`.
  Links: Atlas I01–I06/I15, Q01–Q15; `docs/contracts.md` §64/§92/§94; audit
  Part 5.1.
- [ ] **Stock WM operations and rules (OPEN; I03, Q02, Q03, E01, E15).**
  Remaining closed stock workflows: authority-owned window rules/placement and
  tag/pin effects (D193 derives active-window tags in the adapter only),
  minimize/restore, groups/tags, drag/resize beyond D185 relative keyboard
  resize, floating and fullscreen interactions, focus-special dispatch, general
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
- [ ] **Budget hygiene:** D193 deliberately revised measured ceilings after
  consolidating shared state/ctl/rule matcher code: authority 43,755/44,200,
  adapter Rust 5,608/5,750 (Lua shim 1,129/1,160 lines in the single shim),
  deployment 55,774/56,300; authority stripped 4,276,984/4,300,000 B;
  deployment stripped 5,580,560/5,700,000 B; renderer remains 1,979/1,980.
  Consolidate before further growth and never exclude test code, split the Lua
  shim to evade its line metric, minify, or move code to game counters. Lab
  memory ceiling is `16g` (`memory.max=17179869184`) per maintainer override;
  keep CPU/PIDs/jobs/network isolation and run everything only inside the
  bounded lab.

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

## Verification snapshot (D193, bounded lab)

- `doctor-1798568543` PASS: `memory.max=17179869184`, swap 0, 2 CPUs, 256 PIDs.
- `lua-adapter-court-1798569152` PASS (213 records = 67 native + 95 aliases +
  51 globals, 39 skipped); `usability-court-1798569159` / `-1798569169` PASS
  (universal clipboard + runtime robustness + lock/adapter-loss/timeout);
  `working-day-court-1798569180` / `-1798569196` PASS 19/3/5/0 across 27
  scenarios; `omarchy-court-1798569213` 9/0; `lock-court-1798569295` 4/0;
  `wm-court-1798569298` 2/0; `capture-court-1798569299` 1/0; all oom_kill=0.
- `test-1798569309`: 626 passed / 0 failed / 50 ignored (peak
  2,642,362,368 B, oom 0); `budget-1798569396` PASS (authority 43,755/44,200,
  adapter 5,608/5,750, Lua shim 1,129/1,160, deployment 55,774/56,300,
  stripped authority 4,276,984/4,300,000 B, deployment stripped
  5,580,560/5,700,000 B); `footprint-1798569429` `budget_verdict=yes`.
- Real-consumer PASS slice: foot/GTK3/Qt6 editing and terminal, DE/FR layouts,
  agent text, pinned universal clipboard (`SUPER+A/C/V/X` with real
  `wl-copy`/`wl-paste`, GTK3, foot `Ctrl+Shift+V`), two-foot WM/resize/focus,
  D190 special workspace/qconsole pixels, worker SIGKILL recovery, lock input
  isolation and synthetic `send_key_state` lock refusal, unmodified Quickshell
  baseline/workspace/special events/global-shortcut menu/stock clipboard text,
  `hyprctl` closed reads, real Lua reload/last-known-good runtime, hostile
  callback redaction/timeout and adapter-loss auto-release. Everything beyond
  this is open/skipped/blocked as listed above.
