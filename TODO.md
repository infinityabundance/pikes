# Pikes × Omarchy remaining programme (post-D192)

This is the concise, honest remaining-work tracker for the pinned Omarchy
Quattro programme. It does **not** replace the source-derived consumer matrix:
the governing roadmap is [`docs/Compatibility Atlas/Pikes-D186-Omarchy-Compatibility-Atlas.md`](docs/Compatibility%20Atlas/Pikes-D186-Omarchy-Compatibility-Atlas.md)
(rows S01–S12, I01–I05, Q01–Q15, E01–E18, H01–H07 and Phase 1–5 ordering),
with contracts in [`docs/contracts.md`](docs/contracts.md) and the
Laboratory/Target profiles and gates in
[`docs/compatibility-profile.md`](docs/compatibility-profile.md).

**Status today (D192):** bounded software-headless laboratory implementation
only; drop-in compatibility is a target and all Target gates remain
**OPEN / NOT MET**. The working-day court
(`./lab/run working-day-court`, `tests/working_day_court.rs`) records
**18 PASS / 3 SKIP / 5 BLOCKED / 0 FAIL** across 26 scenarios, all PASS lines
labeled `claim=pikes_only` software-headless 320x240. Evidence:
[`docs/evidence.md` D192](docs/evidence.md), contracts §93, decisions D192.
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
  served. Remaining consumer-validated forms: `layers`, `getprop`, `binds`,
  `instances`, `monitors all`, plain `activewindow`/`activeworkspace`,
  `switchxkblayout`, `reload`, `eval`/`keyword`/`configerrors`/`plugin`
  (fail-closed, bounded, out of authority), actual live device/layout data,
  event-driven persistent Lua runtime with bounded typed snapshot/query/actions
  (not the initial-load/record-only shim), window rules, monitors, animations,
  gestures, autostart, arbitrary callbacks, atomic last-known-good config.
  Links: Atlas I01–I05, Q01–Q15; `docs/contracts.md` §64/§92; audit Part 5.1.
- [ ] **Stock WM operations and rules (OPEN; I03, Q02, Q03, E01, E15).**
  Remaining closed stock workflows: window rules/placement, minimize/restore,
  groups/tags, drag/resize beyond D185 relative keyboard resize, floating and
  fullscreen interactions, focus-special dispatch, general named workspace
  selectors, stock titlebar interactions via native bounded geometry/Lua facade
  (no C++ plugin ABI), multi-monitor behavior. Must share the existing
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
- [ ] **Clipboard completion (Q06, E02):** image transfer, sweep/persist,
  watcher restart, lock/permission behavior and differential gate beyond the
  verified stock text history path.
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
- [ ] **Budget hygiene:** renderer is 1,979/1,980 SLOC and adapter Rust is
  4,397/4,400; deployment 54,236/54,400; authority stripped 4,288,576/4,300,000 B;
  deployment stripped 5,450,488/5,500,000 B. Consolidate before further growth
  and never exclude test code or move code to game counters. Lab memory ceiling
  is `16g` (`memory.max=17179869184`) per maintainer override; keep CPU/PIDs/
  jobs/network isolation and run everything only inside the bounded lab.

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

## Verification snapshot (D192, bounded lab)

- `doctor-1798565658` PASS: `memory.max=17179869184`, swap 0, 2 CPUs, 256 PIDs.
- `working-day-court-1798566851` / `-1798566874` and post-fmt `-1798567144`
  PASS: 18/3/5/0; peaks 604,532,736 B / 346,263,552 B / 348,237,824 B;
  oom_kill=0.
- `test-1798566754`: 623 passed / 0 failed / 50 ignored; `budget-1798566686`
  PASS; `footprint-1798566751` PASS; affected courts PASS.
- Real-consumer PASS slice: foot/GTK3/Qt6 editing and terminal, DE/FR layouts,
  agent text, two-foot WM/resize/focus, D190 special workspace/qconsole pixels,
  worker SIGKILL recovery, lock input isolation, unmodified Quickshell baseline/
  workspace/special events/global-shortcut menu/stock clipboard text, `hyprctl`
  closed reads, real Lua reload. Everything beyond this is open/skipped/blocked
  as listed above.
