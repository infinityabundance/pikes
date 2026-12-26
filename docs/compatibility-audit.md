# Pinned Omarchy Quattro source audit (laboratory, read-only)

> **Scope and status.** This audit is of the **pinned sparse Omarchy Quattro
> v4.6.3 fixture** (`470ba00c2fc246eaa5903863d9a81c48225687e1`) inside the
> bounded primary image (`./lab/run shell -- ...`, read-only). It is **source
> inspection, not live unmodified Omarchy shell execution**. Live shell/
> plugin/config/IPC execution remains **NOT RUN / OPEN**. No source file in the
> Omarchy fixture was modified. Anything not directly observed in the fixture
> or the pinned Quickshell/Hyprland binaries is labeled **HYPOTHESIS** or
> **PENDING LIVE CHECK**. Presence of a protocol global or object graph is not
> behavioral compatibility (`docs/compatibility-profile.md` Part B,
> `docs/contracts.md` §35.2).

## 1. Fixture and pinned components inspected

Observed facts:

- `/usr/share/omarchy/shell/**` (QML shell, `Commons/`, `Ui/`, `plugins/`,
  `services/`), `/usr/share/omarchy/default/**` (Hyprland Lua defaults,
  omarchy default data such as `default/omarchy/shortcuts`), `/usr/share/omarchy/config/**`
  (`config/hypr/*.lua`, `config/omarchy/shell.json`, `config/hypr/hyprsunset.conf`,
  `config/foot/foot.ini`, `config/fcitx5/*`), `/usr/share/omarchy/bin/**`
  (`omarchy`, `omarchy-shell`, `omarchy-toggle-nightlight`, ...), and
  `/usr/share/omarchy/themes/*/colors.toml`.
- `quickshell 0.3.2-1`: QML modules under
  `/usr/lib/qt6/qml/Quickshell/{Hyprland,Wayland,Services,...}` including
  `Quickshell/Hyprland/_Ipc`, `_FocusGrab`, `_GlobalShortcuts`,
  `_SurfaceExtensions`; binary strings from `/usr/bin/quickshell`.
- Real pinned `Hyprland 0.57.2-5` is **not present in the primary image**; its
  Wayland globals are observed from the bounded QEMU TCG guest reference
  (`docs/contracts.md` §35) and its binary in the optional compat layer.

## 2. Observed shell plugin/service surface (source facts)

`/usr/share/omarchy/shell/plugins/README.md` lists first-party plugins. The
pinned fixture includes at least:

| Area | Fixture entry points | Observed dependencies |
|---|---|---|
| Bar / panels | `shell/plugins/bar/Bar.qml` | `Quickshell.Hyprland` (`Bar.qml:2`, `Hyprland.monitorFor`, `focusedMonitor`, `toplevels`, `workspaces`, `dispatch`), `PanelWindow` layer surfaces (`Bar.qml:1926`, `:1959`, `:2370`, `:2568`) |
| Dock | `shell/plugins/dock/Dock.qml`, `DockWindow.qml`, `DockMovePreview.qml` | `PanelWindow` (`DockWindow.qml:16`, `DockMovePreview.qml:13`), `Hyprland.toplevels[i].wayland` (`Dock.qml:100`), `HyprlandFocusGrab` (`DockWindow.qml:395`) |
| Background / intro / overlays | `plugins/background/Background.qml`, `services/BackgroundIntro.qml`, `Ui/OverlayWindow.qml`, `services/ShutdownCover.qml`, `restart-cover.qml` | `PanelWindow` (`Background.qml:460,635`, `OverlayWindow.qml:11`, `BackgroundIntro.qml:358`, `ShutdownCover.qml:124`, `restart-cover.qml:35`); `ScreencopyView` (`restart-cover.qml:48`) |
| Clipboard | `plugins/clipboard/Clipboard.qml`, `capture.sh`, `persist.sh`, `sweep.sh` | `wl-paste` and `wl-copy` (`capture.sh`, `persist.sh:17,24`), `Quickshell.execDetached`, history under `~/.local/state/omarchy`; `wl-paste`/`wl-copy` were **not installed** in the pinned lab image |
| Idle / lock | `plugins/services/idle/Service.qml`, `plugins/lock/Service.qml` | `IdleMonitor` (`services/idle/Service.qml:273`, `lock/Service.qml:889`), `WlSessionLock`/`WlSessionLockSurface` (`lock/Service.qml:492,526`), `Quickshell.Services.Pam` (`lock/Service.qml:4`), `PanelWindow` (`lock/Service.qml:560`) |
| Night light | `plugins/services/nightlight/Service.qml`, `bin/omarchy-toggle-nightlight`, `bin/omarchy-runs-hyprsunset`, `config/hypr/hyprsunset.conf` | `hyprctl hyprsunset temperature` / `identity` (`Service.qml:51-54,60`; `bin/omarchy-toggle-nightlight`), external `hyprsunset` process; `hyprsunset` was **not installed** in the pinned lab image |
| Notifications | `plugins/notifications/Service.qml` | `Quickshell.Services.Notifications`, `Hyprland.focusedMonitor`/`monitorFor`/`toplevels` (`Service.qml:33,106,113,1075,152,1192`), `PanelWindow` (`Service.qml:1658`) |
| Polkit / auth | `plugins/polkit/PolkitAgent.qml`, `plugins/lock/*` | `Quickshell.Services.Polkit`/`Pam`, `PanelWindow` (`PolkitAgent.qml:416`), `IdleMonitor` |
| Menu / emoji / overlays | `plugins/menu/*`, `plugins/emojis/*`, `plugins/image-picker/*`, `plugins/reminders/*` | `Quickshell.Hyprland`, `PanelWindow`, `ScreencopyView`/overlay patterns, external `omarchy`/`omarchy-shell` commands |
| App/window list | `services/AppLibrary.qml`, `plugins/bar/widgets/ActiveWindow.qml`, `plugins/agents/Panel.qml` | `Quickshell.Wayland ToplevelManager` (`AppLibrary.qml:279`, `ActiveWindow.qml:12`, `agents/Panel.qml:1320`) |
| Services | `shell/plugins/services/{battery,idle,media,nightlight,remote-session,system-update}` | `Quickshell.Io`, `Services.Pipewire`/`UPower`/`Mpris`, `ShellIpc`, shell IPC targets |

## 3. Hyprland-specific Wayland protocols (reclassification)

Real Hyprland 0.57.2 guest observation exposes nine Hyprland-private globals
(`hyprland_ctm_control_manager_v1` v2, `hyprland_focus_grab_manager_v1` v1,
`hyprland_global_shortcuts_manager_v1` v1, `hyprland_input_capture_manager_v1`
v2, `hyprland_lock_notifier_v1` v1, `hyprland_surface_manager_v1` v2,
`hyprland_toplevel_export_manager_v1` v2,
`hyprland_toplevel_mapping_manager_v1` v1,
`hyprland_workspace_image_capture_source_manager_v1` v1). Hyprland-specific
does **not** automatically mean scope creep; stock Omarchy dependency decides
the requirement. The three protocols identified for provisional reclassification
are:

### 3.1 `hyprland_global_shortcuts_manager_v1` — required_omarchy (observed)

Observed facts:

- `/usr/share/omarchy/shell/shell.qml:1875-1897` watches
  `$OMARCHY_PATH/default/omarchy/shortcuts` and instantiates
  `GlobalShortcut { appid: "omarchy"; name: ...; onPressed: ... }` for each
  entry (`shell.qml:1886`).
- `/usr/share/omarchy/default/omarchy/shortcuts` defines the registered
  shortcut set (`menu ...`, `panel omarchy.*`, `audio ...`, `brightness ...`,
  `ipc ...`, `panelAt ...`).
- Quickshell `Hyprland/_GlobalShortcuts` module exports `GlobalShortcut`; the
  `/usr/bin/quickshell` binary binds `hyprland_global_shortcuts_manager_v1` /
  `hyprland_global_shortcut_v1` and reports
  `The active compositor does not support hyprland_global_shortcuts_v1.`
- Omarchy's `default/hypr/helpers.lua` reads the same shortcuts file to decide
  bind dispatch (`helpers.lua` `shell_shortcut_registered`).

Conclusion: stock Omarchy's shortcut workflow genuinely depends on the protocol
(and on matching config/IPC dispatch). Manifest row reclassified from
`intentional_exclusion` to `required_omarchy` with predicate
`version_ge:1`; behavioral acceptance is the separate
`behavior.global_shortcuts.workflow` row. Implementation boundary: a thin
protocol handler translates into typed native shortcut registration; Hyprland
semantics must not spread through the deterministic authority/reducer, and
authority retains input/focus policy.

### 3.2 `hyprland_focus_grab_manager_v1` — required_omarchy (observed)

Observed facts:

- `/usr/share/omarchy/shell/Ui/PopupCard.qml:89` uses `HyprlandFocusGrab`
  (comment at `:21`: outside-click dismissal uses HyprlandFocusGrab).
- `/usr/share/omarchy/shell/plugins/dock/DockWindow.qml:395` uses
  `HyprlandFocusGrab` to close the dock menu on outside click.
- Quickshell `Hyprland/_FocusGrab` module exports `HyprlandFocusGrab`; binary
  strings bind `hyprland_focus_grab_manager_v1` / `hyprland_focus_grab_v1` and
  warn `The active compositor does not support the hyprland_focus_grab_v1 protocol. HyprlandFocusGrab will not work.`

Conclusion: stock Omarchy dock/popup focus interaction genuinely depends on the
protocol. Manifest row reclassified to `required_omarchy` with predicate
`version_ge:1`; behavioral acceptance is `behavior.focus_grab.interaction`.
Boundary: thin handler translates into typed native focus-grab semantics; the
authority retains focus/security invariants and input routing; the grab state
must not be baked into Hyprland-specific reducer branches.

### 3.3 `hyprland_ctm_control_manager_v1` — provisional required_omarchy

Observed facts:

- `/usr/share/omarchy/shell/plugins/services/nightlight/Service.qml:51-54,60`
  runs `hyprctl hyprsunset temperature` and `hyprctl hyprsunset identity` and
  probes `hyprctl hyprsunset temperature`.
- `/usr/share/omarchy/bin/omarchy-toggle-nightlight` uses the same
  `hyprctl hyprsunset` workflow; `config/hypr/hyprsunset.conf` configures
  `hyprsunset`.
- Quickshell 0.3.2 binary strings do **not** bind
  `hyprland_ctm_control_manager_v1`; the direct protocol consumer is the
  separate `hyprsunset` utility, which is **not installed** in the pinned
  lab image (`./lab/run compat-behavior` observed `hyprsunset=no`).
- Real Hyprland 0.57.2 exposes `hyprland_ctm_control_manager_v1` v2 in the
  guest reference observation.

**HYPOTHESIS / PENDING LIVE CHECK:** `hyprsunset` implements color temperature
control over `hyprland_ctm_control_manager_v1`; the pinned source audit cannot
prove the consumer link without `hyprsunset` source/binary or live shell
execution. The manifest row is therefore **provisionally** reclassified to
`required_omarchy` (`version_ge:1`), with behavioral acceptance
`behavior.night_light.color_adjust`. Boundary: color transform belongs in the
renderer/backend; a thin protocol handler/protocol translation maps the night
light workflow to a renderer-owned color transform; the authority carries no
color/CTM logic.

### 3.4 Other Hyprland-private protocols (kept excluded, with audit notes)

- `hyprland_input_capture_manager_v1`, `hyprland_lock_notifier_v1`,
  `hyprland_surface_manager_v1`, `hyprland_toplevel_export_manager_v1`,
  `hyprland_workspace_image_capture_source_manager_v1`: no direct stock
  Omarchy shell consumer was observed in the pinned sparse fixture. Quickshell
  binary binds `hyprland_surface_manager_v1` and
  `hyprland_toplevel_export_manager_v1`, and `HyprlandWindow` surface
  extensions exist, but no shell QML use of `HyprlandWindow`/`visibleMask` was
  observed. They remain `intentional_exclusion` with explicit re-audit notes.
- `hyprland_toplevel_mapping_manager_v1`: **HYPOTHESIS / PENDING LIVE CHECK** —
  Quickshell binary binds it, and stock shell reads `Hyprland.toplevels[i].wayland`
  (`shell/plugins/dock/Dock.qml:100`). Standard foreign-toplevel protocols are
  separately required (`ext_foreign_toplevel_list_v1`,
  `zwlr_foreign_toplevel_manager_v1`), but live unmodified shell execution is
  needed to confirm whether this private mapping protocol is genuinely
  required. Kept as a provisional `intentional_exclusion`; a live shell audit
  must revisit it before release.

## 4. Wayland protocol and global dependencies observed in the shell

Observed facts (source + Quickshell binary strings):

- Layer shell: `Quickshell.Wayland PanelWindow` across bar/dock/background/
  overlays/polkit/notifications/lock (`shell/plugins/bar/Bar.qml:1926,1959`;
  `dock/DockWindow.qml:16`; `background/Background.qml:460,635`;
  `Ui/OverlayWindow.qml:11`; `plugins/lock/Service.qml:560`).
  `zwlr_layer_shell_v1` required; real Hyprland exposes v5, Pikes v4; manifest
  floor `version_ge:4` (provisional pending live shell probe).
- Session lock: `WlSessionLock` / `WlSessionLockSurface`
  (`plugins/lock/Service.qml:492,526`), PAM via `Quickshell.Services.Pam`
  (`:4`), `ext_session_lock_manager_v1`.
- Idle: `IdleMonitor` in idle and lock services (`services/idle/Service.qml:273`,
  `lock/Service.qml:889`) → `ext_idle_notifier_v1`; Pikes does not implement it.
- Foreign toplevel: `Quickshell.Wayland ToplevelManager` in
  `services/AppLibrary.qml:279`, `bar/widgets/ActiveWindow.qml:12`,
  `plugins/agents/Panel.qml:1320`; Quickshell binary binds
  `zwlr_foreign_toplevel_manager_v1`/`ext_foreign_toplevel_handle_v1`.
  `ext_foreign_toplevel_list_v1` and `zwlr_foreign_toplevel_manager_v1` are
  required; Pikes misses both.
- Capture/screencopy: `ScreencopyView` (`restart-cover.qml:48`); Quickshell
  binary binds `zwlr_screencopy_manager_v1`, `ext_image_copy_capture_manager_v1`,
  `ext_output_image_capture_source_manager_v1`, `ext_image_capture_source_v1`.
- Quickshell binary also binds `wlr`/core protocol wrappers observed in the
  string audit: `zwlr_layer_shell_v1`, `zwp_idle_inhibit_manager_v1`,
  `zwp_keyboard_shortcuts_inhibit_manager_v1`, `zwp_linux_dmabuf_v1`,
  `ext_background_effect_manager_v1`, `ext_workspace_manager_v1`,
  `ext_session_lock_manager_v1`, `ext_idle_notifier_v1`.
- App-facing interfaces used by Quickshell/Qt/apps (`xdg_wm_base`,
  `wl_compositor`, `wl_shm`, `wl_seat`, `wl_output`, `wl_data_device_manager`,
  `wl_subcompositor`, `wp_viewporter`, `wp_fractional_scale_manager_v1`,
  `zxdg_decoration_manager_v1`, `wp_cursor_shape_manager_v1`,
  `zwp_text_input_*`, `wp_single_pixel_buffer_manager_v1`, etc.) come from the
  target profile and real Hyprland guest observation; a per-client minimum
  version probe remains **PENDING LIVE CHECK**. Manifest minima
  (`version_ge:<min>`) are provisional floors, not claims that advertising a
  version proves behavior.

Clipboard protocol note: the pinned Omarchy clipboard plugin uses the
`wl-clipboard` utilities (`capture.sh`, `persist.sh`), i.e. `wl_data_device`
selection transfer, not a direct data-control client in the inspected shell
files. `ext_data_control_manager_v1` / `zwlr_data_control_manager_v1` remain
required for clipboard-manager/utility interoperability in the target profile,
but no direct stock-shell data-control consumer was observed in this sparse
audit (mark as **PENDING LIVE CHECK**).

## 5. Configuration, Lua subset and keybindings

Observed facts:

- `/usr/share/omarchy/config/hypr/hyprland.lua` uses
  `dofile((os.getenv("OMARCHY_PATH") or "/usr/share/omarchy") .. "/default/hypr/bootstrap.lua")`,
  `require("default.hypr.omarchy")`, personal overrides, and
  `require("default.hypr.toggles")`.
- `/usr/share/omarchy/default/hypr/omarchy.lua` requires helpers, autostart,
  wide-gamut, monitors, monitor-workspaces, default bindings (media, clipboard,
  input-method, jis, tiling, utilities, dictation, optional applications),
  gestures, envs, looknfeel, qconsole, input, windows, pop, dictation-backend,
  optional current theme, and software-rendering.
- Default/config Hyprland Lua totals 4,524 lines. Observed language features
  include `local`, `function`, `if/then/else/elseif`, numeric/generic `for`,
  `while`, `repeat/until`, `pairs/ipairs`, `table`, `math`, `string`,
  `package.path`/`package.loaded`, `require`, `dofile`, `pcall`, `io.open`,
  `io.popen`, `os.getenv`, `os.execute`, `os.remove`, and `load`.
- Observed Hyprland Lua API surface: `hl.config`, `hl.dispatch`,
  `hl.on`, `hl.env`, `hl.exec_cmd`, `hl.monitor`, `hl.gesture`,
  `hl.layer_rule`, `hl.window_rule`, `hl.animation`, `hl.curve`, `hl.bind`,
  `hl.get_config`, `hl.get_workspace(s)`, `hl.get_windows`,
  `hl.get_monitor(s)`, `hl.get_active_window`, `hl.get_active_monitor`,
  `hl.timer`, and dispatch constructors `hl.dsp.*` (focus, window.move/resize/
  swap/fullscreen/close/float/tag/alter_zorder/cycle_next, workspace.move/
  toggle_special, group.next/prev, layout, dpms, send_key_state, ...).
- Observed Omarchy helper modules (`o.*`) are Lua libraries under
  `default/hypr/helpers.lua` and `*/paths.lua`, `require_all.lua`, etc., not
  Hyprland builtins: `o.bind` (227 calls), `o.window` (79), `o.launch`,
  `o.shell_quote`, `o.shell_succeeds`, `o.workspaces.*`, `o.bind_toggle`,
  `o.launch_on_start`, `o.floating_apps`, `o.transparent_window`,
  `o.region`, etc.
- Observed lifecycle/events: `hl.on("hyprland.start", ...)` (autostart.lua,
  helpers.lua:229, monitor-settings.lua:150, monitor-workspaces.lua:679),
  `window.open/move_to_workspace/destroy/active/fullscreen/update_rules`,
  `monitor.added/removed/layout_changed/focused`,
  `workspace.created/special_active/move_to_monitor`, `config.reloaded`,
  `layer.opened/closed`.
- Security/compatibility implication: the pinned config subset includes
  `io.popen`, `os.execute`, `hl.exec_cmd` and external `omarchy-*` processes.
  Unrestricted Lua/shell execution must **not** be embedded in the authority or
  core; the external compatibility adapter must translate only a validated,
  inventoried subset and reject/represent unsupported constructs explicitly
  (existing Part A/B ownership rule). The exact minimal Lua subset accepted by
  the real pinned shell remains **PENDING LIVE CHECK** (no live shell/config
  execution in this audit).

## 6. IPC surface, commands and events

Observed facts:

- **Hyprland IPC sockets.** Quickshell `Hyprland/_Ipc` exposes
  `requestSocketPath`/`eventSocketPath`; `/usr/bin/quickshell` strings contain
  `HYPRLAND_INSTANCE_SIGNATURE`, `/.socket.sock`, `/.socket2.sock`, and the
  `Hyprland` singleton with `monitors`, `workspaces`, `toplevels`,
  `focusedMonitor`, `focusedWorkspace`, `activeToplevel`, `monitorFor`,
  `refreshMonitors/refreshWorkspaces/refreshToplevels`, `dispatch`,
  `rawEvent`. Real guest reference observed both sockets and `hyprctl` working.
- **`omarchy-shell` IPC.** `/usr/share/omarchy/shell/shell.qml:1908-1925`
  creates `$XDG_RUNTIME_DIR/omarchy-shell-<md5-16>.sock` with
  unit-separator/record-separator framing and `IpcRegistry` dispatch;
  `/usr/share/omarchy/bin/omarchy-shell:76` derives the same socket path and
  sends target/method/args (with `socat` first, `qs ipc` fallback).
- **Observed `hyprctl` subcommands** across `shell/**` and `bin/**`:
  `monitors -j`, `workspaces -j`, `clients -j`, `devices -j`,
  `activewindow -j`, `activeworkspace -j`, `layers -j`, `binds`,
  `cursorpos -j`, `instances -j`, `getoption`/`-j --batch getoption`,
  `getprop`, `reload`, `keyword`, `dispatch` (including `hl.dsp.*` and
  `o.workspaces.*` Lua expressions), `eval`, `--batch`,
  `hyprsunset temperature|identity`, `plugin`/`plugin list` references in
  docs/bins. These are the observed IPC translation inputs; unsupported
  workflows must return explicit bounded errors, never pretend success.
- **Observed `omarchy-shell` targets/methods** (examples):
  `shell ping/listPlugins/summon/toggle/rescan/setPlugin/...`,
  `lock lock/status`, `idle status`, `osd close`, `image-selector open`,
  `omarchy.workspaces refresh`, `omarchy.dock refresh`,
  `omarchy.system-update clear`, `battery screen`, `nightlight status/enable/
  disable/refresh`, `media.*`, `notifications.*`.
- **Observed Hyprland events** (`hl.on`): listed in §5; the adapter translation
  must serve only observed event workflows and fail explicitly for the rest.

## 7. Behavioral capability audit summary

| Capability | Pinned fixture evidence | Lab execution status |
|---|---|---|
| Clipboard transfer | `plugins/clipboard/{Clipboard.qml,capture.sh,persist.sh}` uses `wl-paste`/`wl-copy`; both missing in pinned image | **OPEN** — no end-to-end transfer probe; Pikes has no `wl_data_device` transfer |
| Subsurface composition | No direct shell QML use observed; real toolkits/apps depend on `wl_subcompositor`; Pikes presence-only | **OPEN** — no synchronized-commit composition probe |
| Global shortcuts | `shell.qml:1886` + `default/omarchy/shortcuts` + Quickshell `_GlobalShortcuts` → `hyprland_global_shortcuts_manager_v1` | **OPEN** — requires unmodified stock shell execution |
| Focus grab | `PopupCard.qml:89`, `DockWindow.qml:395` → `hyprland_focus_grab_manager_v1` | **OPEN** — requires unmodified shell dock/popup focus probe |
| Night light | `nightlight/Service.qml:51,60` + `hyprctl hyprsunset`; `hyprsunset` missing in image | **OPEN** — requires renderer/backend color transform probe |
| Layer-shell stock shell | `PanelWindow` bar/dock/background/overlays/lock; real waybar subset court exists separately | **OPEN** for stock Omarchy shell; real waybar Pikes `layer-court` 2/2 is subset evidence only |
| Config acceptance | `config/hypr/hyprland.lua` + 4,524-line Lua subset; reference guest minimal Lua config no configerrors | **OPEN** — no Pikes validated translation behavior probe |
| Hyprland IPC semantic | `.socket`/`.socket2`, `hyprctl` commands and `omarchy-shell` IPC observed; agent has none of these endpoints | **OPEN** — Pikes native adapter is not Hyprland IPC |

Executable contract lines live in `lab/compat_behavior_court.sh`
(`./lab/run compat-behavior`, currently `result=OPEN open=9 pass=0`). Presence
of globals/object graph never yields PASS; required behavioral observation
values must be `verified:<outcome>[:<mechanism>]` in the differential gate.

## 8. Explicit non-claims / unverified items

- This is a **sparse-fixture source audit**, not live unmodified Omarchy shell,
  plugin, theme, PAM lock or IPC execution.
- `scripts/`, `test/` acceptance suites and full theme assets/fonts/icons are
  not in the sparse fixture paths audited; upstream acceptance tests were not
  run.
- `hyprsunset` and `wl-clipboard` are not installed; their runtime protocol
  usage is unverified (hyprsunset/CTM is provisional/hypothesis).
- Per-client minimum protocol versions are provisional floors pending live
  client probes; advertising a version does not prove behavior.
- `HyprlandWindow` surface extensions / `hyprland_toplevel_mapping_manager_v1`
  remain pending live shell verification.
- No production Rust authority/worker code was changed by this audit.
