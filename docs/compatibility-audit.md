# Pinned Omarchy Quattro source audit (laboratory, read-only)

> **Scope and status.** This audit is of the **pinned sparse Omarchy Quattro
> v4.6.3 fixture** (`470ba00c2fc246eaa5903863d9a81c48225687e1`) inside the
> bounded primary image (`./lab/run shell -- ...`, read-only). It is **source
> inspection, not live unmodified Omarchy shell execution**. D143/D144 later
> add bounded live unmodified-shell courts (4 layers; then 5 layers incl dock
> with the external closed Hyprland IPC adapter) and D146 adds the real-shell
> `ActiveWindow`/`ToplevelManager` court (`omarchy-court-1798492589` PASS 4/0)
> and D147 adds bounded layer/layer-popup `wl_surface` input-region pointer
> routing (`omarchy-court-1798493272` PASS 4/0; real bar middle-click PASS via
> shell ToplevelManager, `pointer_focus=1:2`/`bar_key=1:2`, panel `1:8`), D153
> extends bounded input-region routing to toplevels/xdg popups/subsurfaces
> (deterministic fixtures; post-commit existing real-app/shell/browser courts
> PASS `real-apps-court-1798502290` 2/0, `omarchy-court-1798502297` 6/0,
> `browser-court-1798502374` 1/0), D158 makes more than 64 positive ordered
> input-region ops fail closed click-through with explicit overflow and an
> early 65-op per-`wl_region` cap in custom dispatch (default
> `tests/input_region.rs` 10 tests, `tests/agent_input.rs` target-bound
> regression, `real-apps-court-1798509224` 2/0, omarchy rerun
> `omarchy-court-1798509371` 7/0; `docs/contracts.md` §67), D148
> adds bounded authority `hyprland_toplevel_mapping_manager_v1` v1 and D149
> adds bounded authority `hyprland_focus_grab_manager_v1` v1 with real-shell
> dock-menu outside-click dismissal (`omarchy-court-1798495397` PASS 5/0,
> `warn_hyprland_focus_grab=0`) recorded in
> `docs/evidence.md`/`docs/contracts.md`, but full live shell/plugin/config/IPC
> execution remains **NOT RUN / OPEN**. No source file in the Omarchy fixture
> was modified. Anything not directly observed in the fixture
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
| Clipboard | `plugins/clipboard/Clipboard.qml`, `capture.sh`, `persist.sh`, `sweep.sh` | `wl-paste` and `wl-copy` (`Clipboard.qml:453,465` runs `wl-paste --type text|image --watch capture.sh ...`; `capture.sh:32,137,143` uses `wl-paste --list-types`/`--type`; `persist.sh:10,17,24` uses `wl-paste`/`wl-copy`), `Quickshell.execDetached`, history under `~/.local/state/omarchy`; pinned image now ships `wl-clipboard 1:2.3.0-1` (D124); no direct stock-shell data-control client beyond `wl-clipboard` observed |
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

**D150 implementation update:** Pikes now advertises bounded
`hyprland_global_shortcuts_manager_v1` v1 from the exact official BSD XML
using pinned `wayland-scanner =0.31.11` (no new crate): 16 global/4
per-connection managers, 256 global/128 per-connection/64 per-manager
shortcuts, bounded printable metadata, duplicate `app_id+id` `already_taken`
(0), manager destroy keeps shortcuts, destroy/disconnect cleanup, generic
`app_id:name` trigger with first-colon split and realtime split timestamps,
lock suppression and bounded release pairing. Typed
`BindingAction::GlobalShortcut` plus `rec <mod> <keycode> global <target>` /
`hl.dsp.global` shim classification and translation are implemented without
putting Lua/commands in the authority. Default
`tests/hyprland_global_shortcuts.rs` (2 tests), bindings/compat focused tests;
real Lua court `lua-adapter-court-1798496600` PASS 1/0 installs
`records=140 native=44 aliases=58 globals=38 skipped=112` (`global:51`
removed; `keys_unsupported:13`, `option_unsupported:38`); all four real
unmodified-shell leaves of `omarchy-court-1798496608` PASS 5/0 register
exactly 46 shortcuts and report `warn_global_shortcut_protocol=0`. D151
adds the combined real-shell + pinned Omarchy Lua live trigger court
(`omarchy-court-1798497197` PASS 6/0): synthetic `SUPER + SPACE` installed
by the real Lua adapter triggers the real shell's `GlobalShortcut.pressed`
and opens the real menu overlay without `qs ipc` summon, synthetic Escape
closes it byte-exact, and worker SIGKILL preserves bindings/46 shortcuts and
allows a post-recovery trigger. General Hyprland dispatch/Lua and
`hyprctl` remain NOT implemented; second-press toggle under exclusive layer
keyboard focus is not claimed; full behavioral
`behavior.global_shortcuts.workflow` certification remains OPEN.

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

Implementation status (D149): **IMPLEMENTED bounded authority subset** — Pikes
advertises `hyprland_focus_grab_manager_v1` v1 from the exact official XML
(`protocols/hyprland/hyprland-focus-grab-v1.xml`, BSD, pinned
`wayland-scanner =0.31.11`, no new crate/lock change). Bounds 16 global/4 per
connection managers, 32 global/8 per connection/4 per manager grabs, 32
pending+committed surfaces per grab; same-connection live `wl_surface`
whitelist; pending derived from committed; empty/non-empty commit
activation/deactivation; one active grab globally (`cleared` to replaced grab);
manager destroy keeps grab objects; grab destroy deactivates without
`cleared`; surface destroy/unmap removal; lock clears and blocks activation;
keyboard precedence lock > active grab target > existing focus while authority
WM shortcuts do not steal keys; pointer press outside the whitelist clears
and consumes the press (motion does not). Contract `docs/contracts.md` §59;
default `tests/hyprland_focus_grab.rs` 8 tests; all three real unmodified-shell
leaf summaries in `omarchy-court-1798495397` PASS 5/0 record
`warn_hyprland_focus_grab=0`, and
`unmodified_omarchy_shell_focus_grab_dock_menu_outside_click` opens the real
dock settings menu, closes it via an outside synthetic pointer press returning
the output to its baseline hash, reopens it, preserves the grab across worker
SIGKILL epoch 1→2 and closes via outside click after recovery. Remaining
limits: same-surface whitelist only (no ancestor/descendant matching), software
headless 320x240 only, not every PopupCard/plugin menu, and the differential
`behavior.focus_grab.interaction` gate has not been rerun.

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
- `hyprland_focus_grab_manager_v1`: **IMPLEMENTED bounded authority subset
  (D149)** — observed Quickshell shell consumers `Ui/PopupCard.qml:89` and
  `plugins/dock/DockWindow.qml:395` use `HyprlandFocusGrab`; Pikes advertises
  v1 from exact official XML, bounded managers/grabs/surfaces, same-connection
  live surface whitelist, single active grab, input/lock integration per
  `docs/contracts.md` §59. Default `tests/hyprland_focus_grab.rs` (8 tests);
  all three real unmodified-shell leaves of `omarchy-court-1798495397` PASS
  5/0 report `warn_hyprland_focus_grab=0` and the real dock settings menu opens
  then closes from an outside pointer press (`pointer_focus=1:6`) with output
  returning baseline and grab preserved across worker epoch 1→2. D150
  implements bounded `hyprland_global_shortcuts_manager_v1` v1 registration/
  typed bindings with 46 registered shortcuts and
  `warn_global_shortcut_protocol=0` in all four real-shell leaves of
  `omarchy-court-1798496608` PASS 5/0; D151 adds the combined real-shell +
  Lua live global-shortcut court `omarchy-court-1798497197` PASS 6/0; no
  full shell certification.
- `hyprland_toplevel_mapping_manager_v1`: **IMPLEMENTED bounded authority
  subset (D148)** — Quickshell binary binds it and stock shell reads
  `Hyprland.toplevels[i].wayland` (`shell/plugins/dock/Dock.qml:100`). Pikes
  now advertises `hyprland_toplevel_mapping_manager_v1` v1 from the exact
  official XML (`protocols/hyprland/hyprland-toplevel-mapping-v1.xml`, pinned
  `wayland-scanner =0.31.11`, no new lock crate) and maps same-connection
  live/non-closed wlr foreign-toplevel handles to authority stable synthetic
  `0x<window_id>` addresses (same as `pikes-compat-hypr`), with `failed` for
  closed/stale/unknown/wrong-connection targets, 16/4 managers, 64
  handles/manager, over-limit protocol error and one-shot/destroy cleanup
  docs/contracts.md §58; D149 adds separate bounded focus grab in §59). Both real unmodified-shell courts
  (`omarchy-court-1798493913` PASS 4/0) record
  `warn_hyprland_toplevel_mapping=0`; default `tests/hyprland_mapping.rs`
  (3 tests) proves real-client binding/mapping/failures/bounds. Pikes still
  does not advertise `ext_foreign_toplevel_list_v1`; the ext request fails
  closed (`failed`), and no real-shell internal handle-request/Dock-mapping
  proof or full mapping behavioral row is claimed.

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
  `lock/Service.qml:889`) → `ext_idle_notifier_v1`; D154 implements the
  bounded authority `ext-idle-notify-v1` v2 notification subset and D233
  implements standard `zwp_idle_inhibit_manager_v1` v1 surface-bound
  inhibitors **within their own protocol scopes only** (real unmodified-shell
  `IdleMonitor` idle/active/re-arm observed in `omarchy-court-1798503624`
  PASS 7/0 with `warn_idle_notify=0`; `docs/contracts.md` §63/§129).
  Standard idle inhibition is now Implemented with bounded 64/16 inhibitors,
  16/4 managers, alive same-connection surface validation, visibility-honored
  suppression, surface-destroy/disconnect cleanup, lock/worker-recovery
  preservation and fresh full timeout re-arm on release. Logind/PAM
  inhibitor, sleep and lock-authentication integration is **Missing** and
  Environment blocked (no system bus/logind/PAM/seatd/DRM in the bounded
  container); screensaver/lock process orchestration and `screensaver.py`
  DBus ScreenSaver inhibitors remain unimplemented. Native idle notification
  and surface-bound inhibit are not credited as logind/PAM compatibility.
- Foreign toplevel: `Quickshell.Wayland ToplevelManager` in
  `services/AppLibrary.qml:279`, `bar/widgets/ActiveWindow.qml:12`,
  `plugins/agents/Panel.qml:1320`; Quickshell binary binds
  `zwlr_foreign_toplevel_manager_v1`/`ext_foreign_toplevel_handle_v1`.
  `ext_foreign_toplevel_list_v1` and `zwlr_foreign_toplevel_manager_v1` are
  required; D146 now implements only the bounded
  `zwlr_foreign_toplevel_manager_v1` v3 authority global with real-shell
  `ActiveWindow`/`ToplevelManager` court evidence
  (`omarchy-court-1798492589` PASS 4/0; D147 applies committed layer/layer-popup
  input regions and real bar middle-click PASS via shell ToplevelManager in
  `omarchy-court-1798493272` with `pointer_focus=1:2`/`bar_key=1:2`, panel
  `1:8` empty-region overlay skipped),
  `ext_foreign_toplevel_list_v1` remains absent.
- Capture/screencopy: `ScreencopyView` (`restart-cover.qml:48`); Quickshell
  binary binds `zwlr_screencopy_manager_v1`, `ext_image_copy_capture_manager_v1`,
  `ext_output_image_capture_source_manager_v1`, `ext_image_capture_source_v1`.
  Standard screen-capture protocol compatibility and the stock screenshot/
  region/annotation workflow (`grim`/`slurp`/`omasnap`/`hyprpicker`/`omarchy-
  capture-*`) are **Missing** required functionality and Environment blocked
  (tools/assets absent from the pinned primary image). Native Pikes capture is
  Implemented only within its own native API scope and is never credited as
  upstream protocol or stock-workflow compatibility.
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
`wl-clipboard` utilities (`Clipboard.qml:453,465` launches `wl-paste --type
text|image --watch capture.sh ...`; `capture.sh` calls `wl-paste --list-types`;
`persist.sh` calls `wl-paste --list-types`/`wl-copy`); `wl-paste --watch`
requires a data-control manager, while no other direct data-control client was
observed in this sparse shell audit. The pinned image now ships
`wl-clipboard 1:2.3.0-1` (`wl-clipboard 2.3.0`, D124). Pikes D121/D124–D128
implement the lean `wl_data_device_manager` v3 +
`zwp_primary_selection_device_manager_v1` v1 mediation subset (scoped
user-action/keyboard-focus-enter ownership, explicit empty-selection state,
focus-scoped offers, fd forwarding, lock cancellation and in-flight boundary,
borrowed/owned offer bounds, no payload storage/history/DnD, deterministic
exhaustion notification/recovery) and privileged
`zwlr_data_control_manager_v1` v2 + `ext_data_control_manager_v1` v1 sharing
the same authority state, omitted by default, **visible per client** only to
clients matching an explicit `--trusted-data-control` fail-closed executable
allowlist (not inherited from Hyprland; unauthorized direct bind raises a clean
protocol error only on that connection; same-UID executable trust is not
hostile isolation). Real pinned `wl-copy`/`wl-paste`/`--watch`
round-trip/clear/no-hang are reproduced in isolated Pikes container sessions
(`tests/clipboard_tools.rs`, `clipboard-court-1798456906`) and the QEMU TCG
guest (`nested-court-1798457087`); D184 now executes the stock
Omarchy clipboard plugin's fresh-history text path inside the unmodified
pinned Quickshell shell (`omarchy-court-1798546757` PASS 9/0: explicit
`--trusted-data-control /usr/bin/wl-copy,/usr/bin/wl-paste` allowlist,
`wl-paste --watch capture.sh` capture into `clipboard-history.json`, pinned
`omarchy-clipboard-paste-text` roundtrip observed by `wl-paste`, pinned
`SUPER+CTRL+V` overlay open/render and synthetic Escape close byte-exact).
Image entries, `sweep.sh` python3 path, owner-exit `persist.sh`, DBus and the
separate differential `behavior.clipboard.transfer` gate pass remain
**PENDING/OPEN**. D122 changes `zxdg_decoration_manager_v1` to minimal
server-side negotiation (border ring only, no titlebar) verified against the
pinned Hyprland 0.57.2 guest probes. D129 adds only an explicit authorized
per-window capture agent primitive (not a shell/desktop requirement, no
continuous service, no GPU capture/authority encoder, no pixels in
status/journal/diagnose/events).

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
  core. The external compatibility adapter owns the real-Lua path and
  represents unsupported constructs explicitly (existing Part A/B ownership
  rule). The live check below was performed in the bounded lab (D82).

### 5.1 Measured real-Lua load and required API subset (D82, fresh)

Measured inside the bounded lab with the pinned system Lua runtime (no host
execution; `./lab/run shell -- sh /pikes/lab/lua_audit.sh`, artifact
`shell-1798353369`, and `./lab/run lua-adapter-court`, artifact
`lua-adapter-court-1798353357`; D90 added trusted/discovery mode separation
and D95 bounded subprocess completion status):

- **Runtime pin:** `/usr/sbin/lua`, `Lua 5.5.1` (`lua 5.5.1-1` in
  `lab/image-packages.lock`; also a Hyprland 0.57.2 dependency, so Hyprland's
  Lua is 5.5.x). This work does **not** claim Lua 5.4 behavioral compatibility;
  the shim refuses any runtime whose banner is not `Lua 5.5`.
- **What loads:** the unmodified pinned `config/hypr/hyprland.lua` (copied
  byte-identically to a private `HOME`; 9 files, 9,383 bytes, content hash
  identical to the pinned source) is evaluated by real Lua 5.5.1 through the
  bounded recording shim (`src/compat_adapter/hl_shim.lua`): discovery/audit
  mode `load_status=ok`, 618 recorded shim lines and **252 `hl.bind` calls**
  with two load-time `io.popen` hardware probes denied without execution;
  trusted live-config mode `trusted_load_status=ok`, 624 recorded lines, 252
  bind calls, and four bounded read `io.popen` probes executed
  (`omarchy-hw-aarch64-apple`, `omarchy-hw-nvidia`, `omarchy-hw-nvidia-display`,
  `omarchy-hw-nvidia-gsp`; timeout/output cap/remainder-drain, real
  exit/signal/timeout status preserved on `handle:close()`, process-group/temp
  cleanup, no write popen; `lua-adapter-court-1798353357` verifies exact/cap
  output, exit 0/7, signal 15 and bounded-timeout status+no-replay). Both modes
  deny `os.execute`, write-mode `io.open` and `os.remove`;
  36 `io.open` calls are reads (0 write attempts); `os.execute`/`os.remove`
  executions at load time = 0. Static source occurrence counts in the pinned
  Lua are `require` 91, `io.open` 23, `package.` 14, `io.popen` 3,
  `os.execute` 3, `os.remove` 2, `dofile` 2, `load(` 4, `pcall` 1.
- **Static API surface:** 30 distinct `hl.*` function/table names and 39
  `hl.*` tokens (including `hl.dsp.*` namespaces) occur in pinned
  `config/hypr` + `default/hypr`. The static names are the 30 `hl.*` entries
  listed in `lua-static-hl-functions.txt` (animation, bind, config, curve,
  device, dispatch, dsp, env, exec_cmd,
  exec_scheduled_prop_refresh_immediately, gesture, get_active_monitor,
  get_active_window, get_active_workspace, get_config, get_monitor,
  get_monitors, get_window, get_windows, get_workspace,
  get_workspace_windows, get_workspaces, layer_rule, monitor, on, plugin,
  timer, unbind, window_rule, workspace_rule).
- **Actually triggered at load (15 top-level names + dispatch descriptors):**
  `hl.bind`=252, `hl.window_rule`=76, `hl.on`=23, `hl.animation`=18,
  `hl.env`=15, `hl.layer_rule`=7, `hl.gesture`=7, `hl.config`=5,
  `hl.curve`=5, `hl.get_config`=3, `hl.get_windows`=2, and 1 each of
  `hl.monitor`, `hl.workspace_rule`, `hl.get_workspace`,
  `hl.get_active_monitor`; `hl.dsp.exec_cmd`=95, `hl.dsp.global`=51,
  `hl.dsp.focus`=11, `hl.dsp.group.*`=12, `hl.dsp.workspace.toggle_special`=2,
  `hl.dsp.layout`=1 and `hl.dsp.window.*`=34 (close/float/fullscreen/move/
  resize/swap/cycle/zorder/drag). Callback-only/untaken names at load:
  `hl.dispatch`, `hl.exec_cmd`, `hl.timer`, `hl.unbind`, `hl.device`,
  `hl.plugin` (`hyprbars`/`load`), `hl.get_active_window`,
  `hl.get_active_workspace`, `hl.get_monitors`, `hl.get_monitor`,
  `hl.get_workspace_windows`, `hl.get_workspaces`,
  `hl.exec_scheduled_prop_refresh_immediately` (15 static names).
- **Events/callbacks registered, not executed at load:** 23 `hl.on` calls
  registering 16 distinct events: `hyprland.start` 3, `workspace.created` 2,
  `window.open` 2, `window.move_to_workspace` 2, `monitor.added` 2,
  `config.reloaded` 2, and 1 each of `workspace.special_active`,
  `workspace.move_to_monitor`, `window.update_rules`, `window.destroy`,
  `window.active`, `monitor.removed`, `monitor.layout_changed`,
  `monitor.focused`, `layer.opened`, `layer.closed`. The adapter records
  registrations only: autostart/start callbacks are never executed and are
  never replayed on renderer restart.
- **Declaration-only vs callback/exec classification of the 252 binds (D88,
  fresh `shell-1798338083`):** **44 native** (Omarchy default chords mapped
  onto the shared authority `WmCommand` vocabulary: `ALT+TAB`/
  `ALT+SHIFT+TAB` focus prev/next, `SUPER+LEFT/RIGHT/UP/DOWN` directional
  focus, `SUPER+SHIFT+LEFT/RIGHT/UP/DOWN` directional swap, `SUPER+Q`/`SUPER+W`
  close, `SUPER+F` fullscreen, `SUPER+T` float, `SUPER+code:10..19` workspace
  1..10, `SUPER+SHIFT+code:10..19` move window to 1..10 with follow,
  `SUPER+SHIFT+ALT+code:10..19` silent move without follow), **96 exec** (external command
  strings / dispatch exec_cmd; 58 of those survive key/option validation as
  adapter aliases, including `SUPER+RETURN` → `omarchy-launch-terminal`), and
  **112 unsupported** explicitly skipped: `global:51`, `dispatch:31`,
  `callback_expression:8`, `callback_lua:7`, `window_move:5`,
  `focus_workspace:5`, `window_move_workspace:2`, `focus_monitor:2`,
  `window_fullscreen:1`. Additional option/key filtering in the adapter
  leaves **102 installed records = 44 native + 58 aliases** and **150
  skipped** with explicit reasons (`option_unsupported:27`,
  `keys_unsupported:11`, plus the classes above), zero duplicate-chord
  shadows on the unmodified config. Workspace slots 1..10 are now native; no
  `workspace_slot_out_of_range` skips remain. D90 keeps per-configure default
  `follow=true` or explicit `follow=false` (`o.workspaces.move_window(slot,
  follow)` emits `follow ~= false`; scratchpad/qconsole binds pass
  `follow=false`), and installed configured tables replace the authority
  default shortcut table entirely (unbound chords pass to the focused client;
  failed reload/adapter loss keeps last-known-good).
- **Unsupported/live gaps still open:** D193 executes bounded persistent
  external Lua binding callbacks/timers/live window queries/tag derivation
  and closed `send_key_state` actions (including the 7 formerly skipped
  `callback_lua` binds), but `hl.on` event callbacks remain recorded-only and
  never executed, and workspace modes/`get_windows({tag})`, runtime
  `hl.config`, authority-owned window-rule/tag/pin effects (D196 later closes
  the bounded rule placement/tag slice; expressions/pin remain deferred) and arbitrary Lua
  function closures beyond the bounded callback table remain deferred.
  General special/group/layout/monitor/shell dispatch constructors (D183
  implements only the bounded named special-workspace
  `toggle_special`/`workspace="special:<name>"` move subset), mouse/device
  bind options (`locked`/`repeating` accepted for exec/global per D180 §84),
  workspaces beyond 10, window rules/monitors/layers/animations/curves/
  gestures/env effects (recorded by the shim, not applied by the authority),
  autostart callbacks, `hyprctl`/`.socket*`/`omarchy-shell` IPC, Quickshell,
  `jis.lua` KP_Add/asciicircum, real IME/Fcitx, plugin ABI, XWayland,
  arbitrary user Lua modules that need host APIs beyond the bounded shim, and
  load-time shell execution remain open. `omarchy-launch-terminal` invokes
  caller. `omarchy-launch-terminal` invokes
  `omarchy-cmd-terminal-cwd`, which logs a nonfatal `hyprctl: command not
  found` in the lab and falls back to `$HOME`; no `hyprctl` compatibility is
  claimed. Trusted live-config mode runs only bounded read `io.popen` probes
  during config evaluation (D95 preserves real exit/signal/timeout completion
  status on `handle:close()` while truncating over-cap output and draining the
  remainder with process-group/temp cleanup); discovery/audit mode never runs
  them, and `os.execute`/write popen/write io.open/`os.remove` remain denied in
  both modes. The adapter's config acceptance proves real Lua evaluated the
  unmodified pinned config and that the validated keybinding subset was
  installed atomically; it is **not** a claim that every Omarchy config side
  effect/window rule/autostart/theme/monitor/Quickshell feature works.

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
- **Laboratory note (D144, later decision):** `pikes-compat-hypr` (separate
  external std-only process, `src/bin/pikes-compat-hypr.rs` +
  `src/compat_adapter/hypr_ipc.rs`) now serves only the closed subset:
  `.socket.sock` `j/status`, `j/monitors`, `j/workspaces`, `j/clients`; closed
  dispatch mapping (`o.workspaces.focus`, `hl.dsp.focus` workspace/monitor/
  window/direction, `hl.dsp.window.set_prop(no_anim)` no-op/move/close/float/
  fullscreen) over typed authority commands; `.socket2.sock` closed events
  (no initial replay). `hyprctl` binary/commands remain absent in the pinned
  primary image; `keyword`/`reload`/`setcursor`/`eval`/`hyprsunset`/arbitrary
  Lua/shell execution are NOT implemented; bounded D150
  `hyprland_global_shortcuts_v1` registration/typed bindings implemented
  (46 registered shortcuts, `warn_global_shortcut_protocol=0` in all four
  real-shell leaves of `omarchy-court-1798496608` PASS 5/0; D151 combined
  real-shell+Lua live trigger court `omarchy-court-1798497197` PASS 6/0)
  (D149 implements bounded authority `hyprland_focus_grab_manager_v1`
  v1 with `warn_hyprland_focus_grab=0` in all real-shell leaves of
  `omarchy-court-1798495397` PASS 5/0 including real dock-settings-menu
  outside-click dismissal; D148 implements bounded authority
  `hyprland_toplevel_mapping_manager_v1` v1; authority
  `zwlr_foreign_toplevel_manager_v1` v3 is separate D146 with real-shell
  ActiveWindow court `omarchy-court-1798492589` PASS 4/0), no
  `startup-cover.sock`, no
  `omarchy-shell` IPC. Real unmodified shell court `omarchy-court-1798487378`
  observes `Quickshell.Hyprland` connected with 5 settled layers incl dock
  `omarchy-dock` (see `docs/contracts.md` §54, `docs/evidence.md` D144).

## 7. Behavioral capability audit summary

| Capability | Pinned fixture evidence | Lab execution status |
|---|---|---|
| Clipboard transfer | `plugins/clipboard/{Clipboard.qml,capture.sh,persist.sh}` uses `wl-paste`/`wl-copy` including `wl-paste --watch` (requires data-control); pinned image ships `wl-clipboard 1:2.3.0-1`; D184 executes the stock plugin text path in the real unmodified shell (image/sweep/persist/differential gate not proven) | **OPEN in differential gate; Pikes real-utility/lean mediation IMPLEMENTED (D121/D124–D128)** — `wl_data_device_manager` v3 + `zwp_primary_selection_device_manager_v1` v1 serial-authorized (user-action with bounded same-action selection reuse max 4 per D135, or scoped strictly single-use keyboard focus-enter) ownership, explicit empty-selection state machine, focus offers/fd forwarding, primary selection, source destroy/cancel, lock fail-closed clear/cancel + documented in-flight fd boundary, fresh-session isolation, worker-replacement preservation, bounded sources/devices/mimes/offers (128/conn, 512 global; explicit `selection(NULL)` notification while deferred, duplicate suppression, deterministic resume after destroy/disconnect), DnD cleanly rejected (`start_drag` no-op), and conditional `zwlr_data_control_manager_v1` v2 + `ext_data_control_manager_v1` v1 behind a fail-closed `SO_PEERCRED` + `/proc/<pid>/exe` allowlist sharing the same state with per-client registry visibility (unauthorized clients see no global; direct bind raises protocol error on that connection only; bind-time defense retained). Real pinned `wl-copy`/`wl-paste`/`--watch` round-trip/replace/clear-no-hang/worker-recovery/legacy-focus tests pass in container (`tests/clipboard_selection.rs` 13/13, `tests/clipboard_tools.rs` 2/2, `clipboard-court-1798456906`) and guest TCG (`nested-court-1798457087`); D134/D135 add real unmodified Chromium 159.0.8154.112 clipboard interop with pinned `wl-paste`/`wl-copy` (`browser-court-1798462657` PASS, `clipboard-court-1798462576` PASS) using bounded same-action selection-serial reuse (max 4; popup grabs/focus-enter remain strict single-use). D184 test-only real-shell court `omarchy-court-1798546757` PASS 9/0 executes the stock keepLoaded `omarchy.clipboard` plugin text path through the pinned unmodified shell with explicit data-control allowlist `/usr/bin/wl-copy,/usr/bin/wl-paste`: watcher captured `pikes-stock-clipboard-e2e` into 1-entry history JSON, pinned paste helper re-copied it and independent `wl-paste` returned exact text, pinned `SUPER+CTRL+V` opened the stock overlay layer (layer 3, namespace len 17, `0,0,320,240`, 76,800 changed pixels) and synthetic Escape closed it byte-exact. Differential `behavior.clipboard.transfer` row stays OPEN (not re-run as a pass); image entries, `sweep.sh` python3 path, owner-exit `persist.sh`, DBus/notifications/tray and history/sync/AI/DnD remain unverified; same-UID executable allowlist is not hostile isolation |
| Subsurface composition | No direct shell QML use observed; real toolkits/apps depend on `wl_subcompositor`; Pikes now implements minimal synchronized/desynchronized wl_subsurface with parent-relative below/above stacking (D109/D114/D119) | **IMPLEMENTED minimal subset** — deterministic real-client sync/desync/position/parent-relative stacking/clipping/destroy/role/cycle/limit/worker-recovery probes in `tests/surface_hierarchy.rs` (20/20 incl. below/above opaque parent, pointer hits, recovery, atomic locked child removal) + `./lab/run surface-hierarchy-court`; full unmodified toolkit/shell composition probe and layer-shell subsurface composition remain **OPEN** |
| xdg popups/window geometry/decorations | Stock apps/toolkits depend on `xdg_popup`, `set_window_geometry`, `xdg-decoration`; reviewer P0/P1 reported app termination/ignored geometry/absent negotiation/grab ownership | **IMPLEMENTED minimal subset (D109–D111, D113, D119, D122)** — real SHM-client deterministic positioner/configure/ack/serial-authorized grab (bounded reusable provenance registry: user pointer/keyboard press only, focus-enter/notification rejected, same hierarchy root-tree target, lock transitions clear, single-use)/dismissal/nested-chain/reposition/parent-retirement, popup keyboard focus with parent leave/held-key restore, shadow/geometry/input/oracle, minimal server-side decoration negotiation always answering `server_side` matching pinned Hyprland 0.57.2 (existing border ring only; tiled/floating draw, fullscreen suppressed; no titlebar/content inset/toolkit; mode errors + xdg-configure ordering documented deviations), border pixel oracle and ignored recovery court; reference verified by `wmprobe` in minimal and pinned Omarchy configs (guest `compat-court-1798412376` + Pikes `compat-court-1798412478`); D133 adds a bounded **real GTK3 3.24.52 + Qt6 6.12.1** fixture court (`tests/real_apps_court.rs`, `./lab/run real-apps-court`, `real-apps-court-1798460759` PASS 10/10, software-headless) covering fixed-size frameless form input, real `GtkMenu` popup capture/pointer/keyboard/dismissal, toolkit clipboard GTK↔Qt, animation, worker recovery, stale target and lock rejection; D134 adds an optional pinned **real unmodified Chromium 159.0.8154.112** layer and bounded court (`tests/browser_court.rs`, `./lab/run browser-court`, `browser-court-1798462657` PASS 9/9, software-headless, fixed 320x240 local file page) covering native `<select>` popup layer capture/keyboard selection, in-page menu, form input, clipboard with pinned wl-clipboard, animation, worker recovery, stale target, lock rejection and redaction; still no Firefox/Electron or general browser suite, no broad desktop-menu/toolkit suite, no SSD titlebar/toolkit; clipboard behavioral row remains OPEN/NOT PROVEN in the differential gate |
| Global shortcuts | `shell.qml:1886` + `default/omarchy/shortcuts` + Quickshell `_GlobalShortcuts` → `hyprland_global_shortcuts_manager_v1` | **IMPLEMENTED bounded authority registration/typed-binding subset (D150), full behavioral certification OPEN** — official XML/global v1, 16/4 managers, 256/128/64 shortcuts, printable metadata bounds, duplicate `already_taken` (0), manager destroy keeps shortcuts, destroy/disconnect cleanup, exact `app_id:name` first-colon trigger with realtime split timestamps/timestamped pressed+released, lock suppression, bounded release pairing; typed `BindingAction::GlobalShortcut`, wire `rec ... global <target>`, Lua shim `hl.dsp.global` classification/translation; default `tests/hyprland_global_shortcuts.rs` 2 tests plus bindings/compat tests; real Lua court `lua-adapter-court-1798496600` installs `records=140 native=44 aliases=58 globals=38 skipped=112` (`global:51` removed); all four real-shell leaves of `omarchy-court-1798496608` PASS 5/0 register exactly 46 shortcuts and report `warn_global_shortcut_protocol=0`; D151 combined real-shell+Lua live trigger court `omarchy-court-1798497197` PASS 6/0 (real pinned Lua `SUPER+SPACE` -> `omarchy:menu.root` opens menu overlay `1:11`/`0xda11c57e5b5866d2`/76,749 px, synthetic Escape closes baseline `0xa00175f971e8d64b`, worker epoch 1→2 preserves bindings/46 shortcuts and post-recovery trigger `1:12`/`0xda11c57e5b5866d2` works, final baseline byte-exact); no general dispatch/Lua; `docs/contracts.md` §60/§61 |
| Focus grab | `PopupCard.qml:89`, `DockWindow.qml:395` → `hyprland_focus_grab_manager_v1` | **IMPLEMENTED bounded authority subset (D149), full behavioral certification OPEN** — `hyprland_focus_grab_manager_v1` v1 advertised from exact official XML; bounded 16/4 managers, 32 global/8 conn/4 per-manager grabs, 32 pending+committed surfaces per grab, same-connection live `wl_surface` whitelist, pending/committed add/remove/duplicate semantics, single global active grab with `cleared` to replaced grab, manager destroy keeps grab, grab destroy deactivates without `cleared`, surface destroy/unmap removal, lock clears/blocks activation, lock > active grab target > existing keyboard focus, WM shortcuts do not steal keys, outside pointer press clears and is consumed while motion does not (`docs/contracts.md` §59). Default `tests/hyprland_focus_grab.rs` 8 tests; real unmodified-shell `omarchy-court-1798495397` PASS 5/0 reports `warn_hyprland_focus_grab=0` in all three leaves and `unmodified_omarchy_shell_focus_grab_dock_menu_outside_click` opens the real dock settings menu (key `1:8`, geometry `0,33,320,207`, open click `(160,213)`, opened hash `0x4d9b02bcb083480a`/`open_diff_pixels=18269`), outside click `(160,29)` on background `pointer_focus=1:6` consumed, output returns baseline `0xaddb42e1e641ed7b`/`closed_diff_pixels=0` without shell hide IPC, reopen matches open, worker SIGKILL epoch 1→2 preserves grab and post-recovery outside click closes. Limits: same-surface whitelist only, not every PopupCard/plugin popup, software-headless 320x240, differential `behavior.focus_grab.interaction` gate not rerun |
| Night light | `nightlight/Service.qml:51,60` + `hyprctl hyprsunset`; `hyprsunset` missing in image | **OPEN** — requires renderer/backend color transform probe |
| Layer-shell stock shell | `PanelWindow` bar/dock/background/overlays/lock; real waybar subset court exists separately | **PARTIAL bring-up / OPEN for full stock shell** — D143 real unmodified shell court observes 4 startup layers + menu overlay `1:10` (`omarchy-court-1798483632` PASS 2/2); D144 with external closed Hyprland IPC adapter observes 5 settled base layers incl dock `omarchy-dock` and notifications panel Overlay plus menu overlay/lock/worker-recovery (`omarchy-court-1798487378` PASS 3/0); D202 `hyprctl -j layers` exposes the real mapped registry (5 shell layers incl `omarchy-bar`/`omarchy-dock`, locked onscreen false, unmap filtered, `pid:0` honest unknown; D205 now emits verified accept-peer layer connection pid, mock/unverifiable still 0) with pinned `omarchy-debug-idle` jq shape proof (`working-day-court-1798583736`/`-1798584015`, `hypr_ipc_adapter` real layer client); real waybar Pikes `layer-court` 2/2 is separate subset evidence; full layer-shell/IME/v5/dock/menu item functionality remains OPEN/not fully exercised |
| Dwindle layout + gaps/borders + tiled states reference | Pinned Hyprland 0.57.2 + unmodified Omarchy config guest `compat-court-1798386085` (320×240, N=1..5) | **REFERENCE OBSERVED / PIKES D103–D105 IMPLEMENTED (minimal)** — Omarchy config sets `general.layout=dwindle`, `gaps_in=5`, `gaps_out=10`, `border_size=2`, `active_border.colors.1=33ccff`, `inactive_border=595959`, `force_split=2`, `preserve_split=true`; reference geometry N1..5 recorded and Pikes configured via the pinned Lua adapter matched 15/15 compared rows (`dwindle_reference_compare=matched=15 mismatched=0`); reference configure sends tiled edges `5 6 7 8` plus maximized `1`/activated `4`; Pikes v2 clients get `5 6 7 8` + `4` for tiled windows, D172 sends xdg maximized `1` for its native `SUPER+ALT+F` mode (initial `0 0 []`), v1 omit tiled edges. Minimal closed dwindle semantics only: no `force_split`/`smart_split`/`split_bias`/`preserve_split=false`/`use_active_for_splits`/manual resize/layoutmsg/master/scrolling/pseudotile, no decoration/gradient/per-side gaps/rules; limited 320×240 N1..5 probe, no full layout parity claim |
| Config acceptance | `config/hypr/hyprland.lua` + 4,524-line Lua subset; reference guest minimal Lua config no configerrors | **PARTIAL** — real pinned Lua 5.5.1 external adapter loads the unmodified config (discovery `load_status=ok` 2 probes denied; trusted `trusted_load_status=ok` 4 bounded probes executed; 252 bind calls) and atomically installs 140 validated records (44 native/58 aliases/38 globals) plus closed style config (`general.layout=dwindle`, `gaps_in=5`, `gaps_out=10`, `border_size=2`, `33ccff`/`595959`); 112 binds/kinds explicitly skipped (`global:51` removed; `keys_unsupported:13`, `option_unsupported:38`); configured table replaces defaults, unbound chords pass through; window rules/monitors/autostart/hyprctl/Quickshell/config semantics remain **OPEN** (`lua-adapter-court-1798385730`, `lua-adapter-court-1798353357`, `shell-1798353369`) |
| Hyprland IPC semantic | `.socket`/`.socket2`, `hyprctl` commands and `omarchy-shell` IPC observed; agent has none of these endpoints | **PARTIAL closed subset via external `pikes-compat-hypr` (D144/D183/D191/D202), gate OPEN** — serves `.socket.sock` `j/status`/`j/monitors`/`j/workspaces`/`j/clients` plus D191 `j/activewindow`/`j/activeworkspace`/`j/cursorpos`/`cursorpos` (focused client object or `{}`, active workspace entry, signed authority pointer `x`/`y`; plain `activewindow`/`activeworkspace` still rejected), closed dispatch mapping (`o.workspaces.focus`, `hl.dsp.focus` workspace/monitor/window/direction, `hl.dsp.window.set_prop(no_anim)` no-op/move/close/float/fullscreen, D183 `hl.dsp.workspace.toggle_special("<name>")` and `hl.dsp.window.move({workspace="special:<name>", follow, window})`) and `.socket2.sock` closed events (`createworkspacev2`/`focusedmon`/`workspacev2`/`closewindow`/`movewindowv2`/`changefloatingmode`/`windowtitlev2`/`openwindow`/`activewindowv2`/D183 `activespecial`+`activespecialv2`/`fullscreen`/`configreloaded`/`destroyworkspacev2`) over authority state/typed commands; D183 reports named special workspaces with sequential synthetic negative ids in `j/workspaces`, `j/clients` and `monitors[].specialWorkspace`; strict request/signature/interval/socket/queue/log bounds, lock check + authority guard (`toggle_special` and special move reject `err locked`), explicit rejections; real unmodified shell court `omarchy-court-1798487378` observes `Quickshell.Hyprland` connected/5 layers incl dock/workspace/window/lock/recovery; `omarchy-court-1798545017` 7/0 and D184 `omarchy-court-1798546480`/`-1798546757` 9/0 prove real-shell consumption of `activespecial`/`activespecialv2` through pinned `SUPER+code:49`/`SUPER+S` (Bar.qml bar-only repaint 8293 px and byte-exact hide) with exact special monitor/workspace JSON; default `tests/hypr_ipc_adapter.rs` 4 tests incl D183 special state/events/dispatch/lock; D202 adds truthful `j/layers` (nested monitor/levels shape from authority `LayerRegistry`, mapped/onscreen/geometry, honest `pid:0`, synthetic address, locked/unlocked/unmap truth), single-entry truthful `j/instances` (authority pid/wl_socket/session time + adapter signature), local `plugin list -j` `[]` (no C++ plugin ABI), bounded `--instance <name>`/`0` matching current signature (env or single-live discovery; wrong/malformed/mismatch reject bounded), and four closed boolean getoptions (`misc.disable_autoreload`/`debug.suppress_errors` dotted aliases + `decoration:blur:enabled`/`decoration:shadow:enabled`, all false), with additive bounded `omarchy-state` `pid`/`wl_socket`/`session_time`/`layer=` lines and strict parser; D203 closes `hyprctl reload` as a bounded single-flight authority/Lua-adapter transaction (`reload <token>`/`reload_ok`/`reload_error <closed reason>`, 4000 ms deadline, atomic candidate swap, last-known-good retention, old timer/callback cancellation, once-only `config.reloaded`, lock reject/isolation, worker/disconnect cancellation) and truthful plain `configerrors` (clean empty or bounded `config error: <code>`, no `-j`, no config contents) through the external adapter/shim, with `lua-adapter-court-1798585357` 3/0 real Lua/pinned shim/foot proof and `working-day-court-1798585952`/`-1798585991` `hyprctl_reload` PASS (28/12/6/0 across 46). **Gaps/open:** no general `hyprctl` binary/commands or general query/dispatch/event set (D191 closes activewindow/activeworkspace/cursorpos, D202 closes layers/instances/plugin list/`--instance`/extended getoptions, D203 closes bounded reload/configerrors; D205 closes live monitor `locked`/`lockPhase`, verified client/layer `pid`, exact `fullscreen`/`fullscreenClient` 0/1/2, authority-backed `getoption` (effective gaps/layout/keymap) and installed-keymap `devices` with bounded refusal; `getprop` closed subset, `binds`/`monitors all`/plain activewindow/activeworkspace remain unmodeled), no `keyword`/`setcursor`/`eval`/`hyprsunset`, no Lua/shell execution, bounded D150 `hyprland_global_shortcuts_v1` registration/typed bindings implemented separately (46 registered shortcuts, `warn_global_shortcut_protocol=0` in all four real-shell leaves of `omarchy-court-1798496608` PASS 5/0; D151 combined real-shell+Lua live trigger court `omarchy-court-1798497197` PASS 6/0) (D149 implements bounded authority `hyprland_focus_grab_manager_v1` v1 with `warn_hyprland_focus_grab=0` in all real-shell leaves of `omarchy-court-1798495397` PASS 5/0 including real dock-settings-menu outside-click dismissal; D148 implements bounded authority `hyprland_toplevel_mapping_manager_v1` v1; authority `zwlr_foreign_toplevel_manager_v1` v3 is separate D146 with real-shell `ActiveWindow`/`ToplevelManager` court `omarchy-court-1798492589` PASS 4/0), no `startup-cover.sock`, no `omarchy-shell` IPC, no DBus/PipeWire/services, no full shell; multi-monitor special workspaces, focus-special dispatch and general named workspace selectors remain unsupported; Pikes native adapter remains slice-only |
| Fullscreen/focus reference behavior | Pinned Hyprland 0.57.2 guest probe `compat-court-1798353205` (real foot A/B/C; default minimal config vs unmodified pinned Omarchy config loaded read-only, `omarchy_config_ready=1`/empty configerrors) | **REFERENCE OBSERVED / PIKES D96 IMPLEMENTED** — pinned Omarchy config sets `misc:on_focus_under_fullscreen = int: 1 set: true`: explicit focus A from fullscreen B makes A `fullscreen=2` at 0,0 active and B `fullscreen=0` tiled; mapping C behind fullscreen B makes C `fullscreen=2` focused; focusing A transfers fullscreen to A and unfullscreens C. Default minimal Hyprland config sets option int 2 (`set: false`) and only unfullscreens B without transferring fullscreen. Pikes implements option-1 takeover atomically (explicit/window/cycle/directional/API focus, rollback and worker recovery) and D102 also matches the observed mapping-C-while-fullscreen takeover atomically (new regular window fullscreen+focused, prior fullscreen cleared, one layout-intent gen; zero/exhausted usable area never steals), removing the former map-behind no-steal difference; limited probe scope, no full shell/IPC/Xwayland/physical-GPU parity claim |

Executable contract lines live in `lab/compat_behavior_court.sh`
(`./lab/run compat-behavior`, currently `result=OPEN open=9 pass=0`). Presence
of globals/object graph never yields PASS; required behavioral observation
values must be `verified:<outcome>[:<mechanism>]` in the differential gate.

## 8. Explicit non-claims / unverified items

- This is a **sparse-fixture source audit**, not live unmodified Omarchy shell,
  plugin, theme, PAM lock or IPC execution. D143/D144 add bounded live
  unmodified-shell courts (4 layers; then 5 layers incl dock with the external
  closed Hyprland IPC adapter subset), D146 adds a bounded real-shell
  `ActiveWindow`/`ToplevelManager` court (`omarchy-court-1798492589` PASS 4/0;
  D147 later resolves bar middle-click PASS via shell ToplevelManager in
  `omarchy-court-1798493272`) and D149 adds bounded authority focus grab with
  real-shell dock-menu outside-click dismissal in `omarchy-court-1798495397`
  PASS 5/0 (`warn_hyprland_focus_grab=0`) recorded in `docs/evidence.md`, but they
  do not make this audit live execution or a full shell/drop-in claim.
- `scripts/`, `test/` acceptance suites and full theme assets/fonts/icons are
  not in the sparse fixture paths audited; upstream acceptance tests were not
  run.
- `hyprsunset` is not installed; its runtime protocol usage is unverified
  (hyprsunset/CTM is provisional/hypothesis). `wl-clipboard 1:2.3.0-1` is now
  installed and exercised as real `wl-copy`/`wl-paste`/`--watch` against
  isolated Pikes container and QEMU TCG guest sessions (D124); D184 adds a
  test-only real-shell proof of the stock `omarchy.clipboard` plugin's
  fresh-history text capture (`capture.sh` watcher/history file), pinned
  paste-helper roundtrip and overlay open/render/close in the unmodified
  pinned shell (`omarchy-court-1798546757` PASS 9/0), while image entries,
  `sweep.sh` python3 path, owner-exit `persist.sh`, DBus and the differential
  `behavior.clipboard.transfer` gate remain unverified/OPEN; no clipboard
  history/sync/AI/DnD is implemented. Capture (D129) is an explicit authorized
  agent primitive only: no continuous screenshot service, no GPU-backed
  capture (honest `capture_unavailable`), no authority image encoder, and no
  captured pixels/hashes in status/journal/diagnose/events.
- Per-client minimum protocol versions are provisional floors pending live
  client probes; advertising a version does not prove behavior.
- `HyprlandWindow` surface extensions remain pending live shell verification;
  D148 implements bounded authority `hyprland_toplevel_mapping_manager_v1` v1
  (`docs/contracts.md` §58; both real-shell courts in
  `omarchy-court-1798493913` PASS 4/0 record
  `warn_hyprland_toplevel_mapping=0`); D146's real-shell court
  `omarchy-court-1798492589` PASS 4/0 covers bounded authority
  `zwlr_foreign_toplevel_manager_v1` v3 via `ActiveWindow`/`ToplevelManager`
  (D147 resolves bar middle-click PASS via shell ToplevelManager in
  `omarchy-court-1798493272`), while D144's external adapter serves only the
  closed `.socket.sock`/`.socket2.sock` subset in `docs/contracts.md` §54 and
  D149 implements bounded authority `hyprland_focus_grab_manager_v1` v1
  (`docs/contracts.md` §59; real-shell dock-menu outside-click dismissal in
  `omarchy-court-1798495397` PASS 5/0, `warn_hyprland_focus_grab=0`); D150
  implements bounded authority `hyprland_global_shortcuts_manager_v1` v1
  registration/typed bindings (`docs/contracts.md` §60; 46 registered
  shortcuts and `warn_global_shortcut_protocol=0` in all four real-shell
  leaves of `omarchy-court-1798496608` PASS 5/0; D151 combined real-shell+Lua
  live trigger court `omarchy-court-1798497197` PASS 6/0).
- The D82/D90 vertical slice adds a separate external adapter process/binary
  and authority native binding records + a private adapter socket; the
  authority still links no Lua runtime, no `hyprctl`/IPC event socket, no
  QML/Quickshell engine and no arbitrary command execution. D144 adds a
  separate std-only external `pikes-compat-hypr` process for the closed
  `.socket.sock`/`.socket2.sock` subset (no Lua/shell; authority links none);
  no `hyprctl` binary/commands, general IPC/event emulation or full shell. Trusted live-config
  mode permits only bounded read `io.popen` probes inside the adapter process
  (timeout/output cap/remainder-drain, real exit/signal/timeout completion
  status on `handle:close()`, process-group/temp cleanup); discovery/audit mode denies them
  without execution, `os.execute`/write popen/write io.open/`os.remove` remain
  denied in both modes, no binding-table clear/removal operation exists, and
  renderer recovery never replays side effects. Full unmodified Omarchy config
  compatibility (all dispatch/global callbacks, window rules, monitors,
  animations, autostart, `hyprctl`, Quickshell, PAM/lock UI) remains OPEN.
- The Hyprland 0.57.2 fullscreen/focus observation (`compat-court-1798353205`)
  is a committed `lab/compat_court.sh` guest probe (QEMU TCG, three real foot
  clients, default minimal config vs unmodified pinned Omarchy config). It is
  one bounded reference observation, not full Omarchy shell/Quickshell/IPC/
  autostart/Xwayland runtime or a Hyprland parity claim; the compat gate
  remains FAIL honestly. Pikes D96 implements the pinned-Omarchy option-1
  fullscreen takeover and D102 extends it to mapping a new regular window
  while fullscreen (matching the observed C-fullscreen/focused result), so the
  former map-behind no-steal difference is removed. D99–D102 nested fixes add
  no compatibility claim beyond the bounded guest court: epoch-fenced nested
  input (same-executable allowlist + current-epoch single-use token, not a
  same-uid sandbox), aggregate-only input logs, intentional parent/escape close
  with explicit restart and bounded backpressure, scoped
  `zwp_keyboard_shortcuts_inhibit_manager_v1` behavior verified against the
  pinned Hyprland 0.57.2 guest parent, and three non-interchangeable
  presentation evidence levels (never physical on software/nested/synthetic
  guest paths). Real seat hotplug and parent backpressure induction in guest
  remain explicit gaps; hidden/visible SIGSTOP stall detection with old-worker
  `SIGCONT` fencing is now induced in guest at the bounded 2 s TCG watchdog
  (D118) and the production 500 ms default is verified hostless; the parent
  hidden-placement rule is synthetic guest Hyprland evidence and Pikes
  implements no window rules/placement logic (D117).
- D103–D105 add only the minimal deterministic dwindle tree, closed
  gaps/border style config from the pinned Omarchy Lua config, solid focus
  border rings/gap composition in software/GL/nested, and `xdg_wm_base` v2
  tiled configure states. The reference comparison (`compat-court-1798386085`)
  is limited to the 320×240 guest probe with N=1..5 in pinned Omarchy config
  and configure-state/geometry observations; it does not claim full dwindle
  rule parity (force_split modes, smart_split, split_bias, preserve_split=false,
  manual resize/layoutmsg, focal-history directional focus), server-side/
  full decoration/toolkit,
  gradients/animations/rules/monitors, or Omarchy shell/IPC/Xwayland/physical
  GPU support. The compat gate remains separate and honestly FAIL/OPEN.
- D109–D122 add only a minimal deterministic authority surface hierarchy for
  xdg-shell v3 popups/positioners/grab/configure/ack/reposition,
  wl_subsurface sync/desync/position/parent-relative stacking/clipping/input,
  xdg window geometry (shadows excluded from layout/input) and minimal
  server-side xdg-decoration negotiation (border ring only, no titlebar; D122),
  flattened via IPC v6 (`src_x/src_y` + clip); D121 adds lean clipboard/primary
  selection mediation in `src/session/selection.rs` (fd forwarding only, no
  payload storage/history/DnD).
  D113 binds grab serials to connection/seat/event ownership and gives the
  topmost grabbing popup keyboard focus; D114 gives genuine parent-relative
  below/above stacking; D115 makes locked/unlocked synchronized hierarchy
  commits atomic under layer/snapshot exhaustion; D116 separates nested worker
  liveness from parent callback progress; D117 supplies a stable per-session
  nested app_id so parent rules can preserve hidden placement across worker
  epochs (no Pikes placement/window-rule logic); D118 adds genuine hidden/
  visible SIGSTOP stall detection with old-worker SIGCONT fencing; D119 makes
  locked hierarchy child removal atomic with `RetainCommits` and replaces
  broad serial acceptance with the bounded reusable provenance/root-tree
  authorization registry (lock transitions clear grants). D121 adds lean
  clipboard/primary selection mediation (`tests/clipboard_selection.rs`
  13/13, `tests/clipboard_tools.rs` 2/2, `clipboard-court-1798456906` PASS,
  real pinned `wl-clipboard 2.3.0`; D124–D128 add data-control per-client
  visibility/allowlist, offer exhaustion notification/recovery, empty-
  selection state/offer lifetime/in-flight fd boundary and guest
  `nested-court-1798457087` wl_clipboard_phase; stock Omarchy plugin/Quickshell
  plugin path remains OPEN) and D122 adds minimal server-side decoration
  negotiation (border ring only; reference wmprobe evidence from pinned
  Hyprland 0.57.2 guest `compat-court-1798420087` and Pikes
  `compat-court-1798420174`; deliberate set/unset xdg-configure ordering
  difference). Evidence includes deterministic real Wayland SHM clients
  (`tests/surface_hierarchy.rs` 20/20,
  `surface-hierarchy-court-1798456908` PASS with
  `decoration_mode=server_side`, `test-1798456846` 385 passed/35 ignored,
  `nested-court-1798457087` PASS) plus existing foot/waybar/Quickshell-slice
  courts; D129 adds explicit authorized per-window capture (`capture_window`
  `capture-court-1798456908` PASS; no continuous service/GPU capture/
  authority encoder); D133 adds bounded real GTK3 3.24.52 + Qt6 6.12.1
  fixture-client evidence (`tests/real_apps_court.rs`,
  `./lab/run real-apps-court`, `real-apps-court-1798460759` PASS 10/10,
  fixed-size frameless windows, software-headless); D134–D135 add an optional
  pinned real unmodified Chromium 159.0.8154.112 layer and bounded local
  file-page court (`tests/browser_court.rs`, `./lab/run browser-court`,
  `browser-court-1798462657` PASS 9/9 historical; D141 `browser-court-1798478670`
  PASS 10/10 with capture-driven control detection from captured pixels and
  `real-apps-court-1798481392` PASS 2/2 with a real GTK3 3.24.52 +
  gtk-layer-shell 0.10.1 layer bar/menu/submenu/null-buffer/worker-recovery
  oracle, software-headless, 320x240; native select popup PASS, clipboard with
  pinned wl-clipboard via bounded same-action selection-serial reuse); no full
  desktop menu framework, no Firefox/Electron or general browser compatibility
  suite, no broad GTK/Qt toolkit compatibility claim, no SSD titlebar/widget
  toolkit, no full layer-shell/IME/subsurfaces (bounded `get_popup` layer
  popups D138/D139 plus D141 real GTK layer-bar and D143 unmodified shell menu
  overlay bring-up only), no Pikes window rules, no clipboard history/sync/AI
  or DnD; `behavior.clipboard.transfer` remains **OPEN** (the D184 real-shell
  stock-plugin text path is proven in `omarchy-court`, but the differential
  behavioral gate has not been re-run as a pass and image/sweep/persist paths
  remain unproven). D137 adds a
  guest-only bounded nested agent-desktop comparison court (`./lab/run
  nested-bench`), and D142 (`5582694`) extends it to `--trials N` default 10
  isolated alternating paired trials (`nested-bench-1798482560` PASS 10/10
  complete pairs in the same QEMU TCG/llvmpipe guest, parent Hyprland 0.57.2:
  13 median wins for Pikes including startup_total 2031.500 vs 5964 ms ratio
  0.341, visible compositor PSS 15897 vs 130231 KiB ratio 0.122 and visible
  idle CPU 20 vs 315 ms ratio 0.063; one honest zero-denominator numeric loss
  `hidden_idle_cpu_ms` Pikes 20 ms vs Hyprland 0 ms with 8 zero-denom trials;
  all functional counts 10/10, Hyprland hidden target-bound task NOT_RUN and
  recovery `not_applicable`; historical single-run `nested-bench-1798471974`
  remains recorded in `docs/evidence.md`). Bounded synthetic-guest results
  from one guest/one foot workload, not native/hardware performance;
  Hyprland reference includes its full desktop compositor stack/private dbus/
  `hyprctl` dispatch while Pikes is minimal core; no browser/Omarchy shell. D143
  (`2859d84`) adds a test-only bounded bring-up of the actual unmodified pinned
  `/usr/share/omarchy/shell` tree at software-headless 320x240
  (`omarchy-court-1798483632` PASS 2/2): four startup layers/usable
  `0,26,320,214`, `qs ipc` ping ok, 44 plugins, `omarchy.bar` enabled+active,
  `omarchy.menu` overlay layer `1:10` scene stack 4 kind overlay with output
  hash change, hide/reopen, worker SIGKILL recovery epoch 1→2 byte-exact
  `diff_pixels=0` with shell PID/connections unchanged. D143 explicit gaps:
  no `HYPRLAND_INSTANCE_SIGNATURE`/`hyprctl`, so `Quickshell.Hyprland` monitors/
  workspaces/toplevels/active-window, dock, shortcuts/dispatch and `hyprctl`
  commands NOT RUN; `omarchy-shell` CLI not used (pinned image lacks `socat`,
  direct `qs ipc`); no DBus/PipeWire/NetworkManager/UPower/PAM/polkit/network/
  audio/tray, no `python3`/agent collectors; full menu item functionality and
  synthetic keyboard Escape NOT verified/run; no physical GPU/DRM/input/seat/
  login. D144 (`3d77332`/`67da531`/`abae9d3`) adds the separate external closed
  `pikes-compat-hypr` adapter, additive `omarchy-state` fields and typed window
  commands, and the real-shell IPC court (`omarchy-court-1798487378` PASS 3/0,
  25.74 s, peak 290,684,928 B, oom 0): signature `pikes-hypr-court`, 5 settled
  base layers incl dock `omarchy-dock`/notifications panel Overlay,
  `Quickshell.Hyprland` connected, `warn_hyprland_instance_signature_unset=0`/
  `warn_hyprland_ipc_errors=0`/missing-socket warning 0, workspace dispatch/
  events/byte-exact return, real window focus/move/float/fullscreen/close/
  refusals (exact 68,480 px diff), lock refusal, menu overlay, worker SIGKILL
  recovery epoch 1→2 with unchanged shell/adapter PIDs/active connection ids
  and `diff_pixels=0` (commits 86→101/scene_generation 95→110 advanced;
  accepted connections 45→47 due transient shell connections), post-recovery
  requests/ping/menu/workspace reaction. D144 still has no `hyprctl` binary/
  commands (`hyprctl` absent in pinned primary image; expected warnings
  `hyprctl=8`, global-shortcut=46 historical, DBus=8, PipeWire=1, network=1,
  `python3`=25, `inotifywait`=1, theme-state=1, Qt ABI=1 may vary); bounded
  D150 `hyprland_global_shortcuts_v1` registration/typed bindings implemented
  (46 registered shortcuts and `warn_global_shortcut_protocol=0` in all four
  real-shell leaves of `omarchy-court-1798496608` PASS 5/0; D151 combined
  real-shell+Lua live trigger court `omarchy-court-1798497197` PASS 6/0)
  (D149 implements bounded authority
  `hyprland_focus_grab_manager_v1` v1 with `warn_hyprland_focus_grab=0` in all
  three real-shell leaf summaries of `omarchy-court-1798495397` PASS 5/0,
  including real dock-settings-menu outside-click dismissal with open hash
  `0x4d9b02bcb083480a`/`open_diff_pixels=18269`, outside click `(160,29)` on
  background `pointer_focus=1:6` consumed and closed baseline
  `0xaddb42e1e641ed7b`/`closed_diff_pixels=0`, reopen match, worker epoch 1→2
  grab preservation and post-recovery outside click close; D148 implements
  bounded authority `hyprland_toplevel_mapping_manager_v1` v1 with
  `warn_hyprland_toplevel_mapping=0` in both real-shell courts of
  `omarchy-court-1798493913` PASS 4/0; D146 adds bounded authority
  `zwlr_foreign_toplevel_manager_v1` v3 with real-shell ActiveWindow court
  `omarchy-court-1798492589` PASS 4/0; D147 resolves bar middle-click PASS via
  shell ToplevelManager in `omarchy-court-1798493272`), no
  `startup-cover.sock`, no DBus/PipeWire/services (D147 bar pointer/middle-click
  PASS), no physical GPU/DRM/input/seat/login; `tests/hypr_ipc_adapter.rs` tests raw
  Quickshell-style sockets against the real authority/WM/lock fixture (not
  real Quickshell). Default suite final `test-1798487408` 439 passed/0 failed/
  42 ignored (pre-court `test-1798486467` 439/0/41; earlier
  `test-1798485389` 426/0/41). The compat gate was not rerun and remains
  separate honestly FAIL/OPEN.

### D150 audit update — bounded `hyprland_global_shortcuts_v1` (v1) and typed global bindings

- **Implementation:** official BSD XML `protocols/hyprland/hyprland-global-
  shortcuts-v1.xml` generated with pinned `wayland-scanner =0.31.11`
  (no new crate); new `src/session/global_shortcuts.rs` advertises bounded
  `hyprland_global_shortcuts_manager_v1` v1 (16 global/4 per-connection
  managers; 256 global/128 per-connection/64 per-manager shortcuts; bounded
  printable metadata; duplicate `app_id+id` `already_taken` 0; manager destroy
  keeps shortcuts; exact `app_id:name` first-colon trigger with realtime split
  timestamps; lock suppression; bounded 32 release pairings). Typed
  `BindingAction::GlobalShortcut`, adapter wire `rec <mod> <keycode> global
  <target>`, `hl.dsp.global` shim classification/translation/encode and
  `bindings_globals`/shortcut status counts are implemented; authority retains
  validation and existing focus-grab/lock input gating.
- **Measured evidence:** default `test-1798496559` **508 passed / 0 failed /
  44 ignored**; focused `shell-1798496554` PASS
  (`hyprland_global_shortcuts` 2/0, `compat_lua_adapter` 19/0, bindings global
  unit 1/0); real Lua adapter court `lua-adapter-court-1798496600` PASS 1/0
  with `lua_bind_calls=252`, `records=140 native=44 aliases=58 globals=38
  skipped=112` and `global:51` removed (38 installed; `keys_unsupported:13`,
  `option_unsupported:38`); all four real unmodified-shell leaves of
  `omarchy-court-1798496608` PASS 5/0 register exactly 46 shortcuts and report
  `warn_global_shortcut_protocol=0` (previous 46 warnings gone), no shell
  errors.
- **Budget/footprint:** `budget-1798496664` PASS / `footprint-1798496677`
  `budget_verdict=yes`: authority 41,137/41,200 SLOC in 46 files,
  `session/mod.rs` raw 6,805/6,830 (deliberate measured revision 6,800→6,830),
  deployment 50,054/50,200, adapter Rust 3,506/3,550, Lua shim 777/800,
  renderer 1,936/1,980, nested 1,214/1,225, client presentation 2,261/2,360,
  deps 64/70/125; binaries within unchanged ceilings (unstripped 35,371,792/
  35,650,000 B, stripped 4,039,720/4,100,000 B, deployment stripped
  5,149,344/5,185,000 B; ready RSS 4,780/6,144 KiB, baseline 4,732/6,144 KiB;
  idle CPU 0/ctx 0).
- **Non-claims:** bounded authority registration/trigger/typed-binding subset
  only; no general Hyprland dispatch/Lua or arbitrary commands in the
  authority; no `hyprctl`; no `ext-idle-notify-v1`; D150 had no combined
  real-shell + Lua-adapter live global-shortcut trigger evidence (shells ran
  with Hypr IPC adapter only; Lua court verified shim translation/install not
  live trigger) — D151 closes that gap in the D151 audit update below; no
  physical GPU/DRM/input/seat/login; software-headless 320x240 only; no full
  Omarchy shell certification, no full `behavior.global_shortcuts.workflow`
  certification and no general compatibility certification. See
  `docs/decisions.md` D150/D151, `docs/evidence.md` D150/D151,
  `docs/contracts.md` §60/§61.

### D151 audit update — combined real-shell + pinned Omarchy Lua live global-shortcut trigger court

- **Scope:** test/docs only: new ignored court
  `unmodified_omarchy_shell_global_shortcut_opens_menu` in
  `tests/omarchy_court.rs` plus isolated Lua-fixture helpers and D151 docs.
  No production `src/`, protocol, dependency or `Cargo.lock` change.
- **Measured evidence:** `omarchy-court-1798497197` PASS **6 passed / 0
  failed / 0 ignored** (62.34 s, container peak 358,559,744 B, oom 0; new leaf
  `elapsed_ms=17965`): isolated unmodified pinned config copy 9 files/9,383 B/
  FNV-1a64 `882acb64fc679115`; trusted Lua adapter `records=140 native=44
  aliases=58 globals=38 skipped=112 duplicate_shadows=0`, `bindings_mode=
  configured`; real shell 46 registered shortcuts/1 manager and
  `warn_global_shortcut_protocol=0`; synthetic `SUPER+SPACE` (modifiers 64,
  keycode 57, press/release consumed, no `qs ipc` summon/hide for opening)
  opened real menu overlay `1:11` order 5 geometry `0,0,320,240` with output
  hash `0xda11c57e5b5866d2` (baseline `0xa00175f971e8d64b`, 76,749 px diff);
  synthetic Escape closed it byte-exact (0 diff); worker SIGKILL epoch 1→2
  preserved shell/Lua/Hypr adapter PIDs and accepted/active identity,
  `bindings_mode=configured`/`140/44/58/38` and `global_shortcuts=46` with
  recovered output byte-exact (`recover_us=4426`, `recovery_wall_ms=11`);
  post-recovery `SUPER+SPACE` opened overlay `1:12` order 6 same hash/diff and
  Escape returned final baseline byte-exact; expected non-global warnings
  remain (`hyprctl=7`, DBus 8, PipeWire 1, network 1, python3 25, inotifywait
  1, theme-state 1, Qt ABI 1); focused `shell-1798497171` PASS 1/0;
  `test-1798497270` 508 passed / 0 failed / 45 ignored (44 prior + new
  ignored court); `doctor-1798496977` PASS; `fmt-1798497194` PASS; final
  `fmt-1798497469` PASS after docs; `clippy-1798497486` PASS; budget/
  footprint NOT RUN (production `src/` unchanged).
- **Non-claims:** no second-press toggle while exclusive menu layer keyboard
  focus is active (authority suppresses adapter bindings under layer keyboard
  focus; close used synthetic Escape as recorded); no general Hyprland
  dispatch/Lua, arbitrary commands, `hyprctl` or `ext-idle-notify-v1`; no
  physical GPU/DRM/input/seat/login; software-headless 320x240 only; no full
  Omarchy shell/desktop or general compatibility certification; full
  `behavior.global_shortcuts.workflow` remains OPEN.

### D155 audit update — bounded external `hyprctl` multi-call shim in `pikes-compat-hypr`

- **Observed source facts:** pinned unmodified shell startup invokes exactly
  `hyprctl -j --batch "getoption decoration:rounding ; getoption general:gaps_out ; getoption animations:enabled"`
  (`shell/Commons/Style.qml:509`), `hyprctl hyprsunset temperature`
  (`shell/plugins/services/nightlight/Service.qml:60`) and
  `hyprctl -j devices` (`shell/plugins/bar/widgets/KeyboardLayout.qml:134`).
  Historical real-shell logs (`omarchy-court-1798503624`) recorded missing-
  binary warnings 4–7 per leaf (`warn_hyprctl_missing`). Other pinned scripts
  use `hyprctl -j monitors`/`clients`/`workspaces`/`status`, `dispatch`,
  `switchxkblayout`, `binds`, `instances`, `eval`, `reload`, `keyword`,
  `output`, etc.; these remain outside the bounded subset unless previously
  mapped.
- **Implementation:** new pure `src/compat_adapter/hyprctl.rs` (std-only, no
  I/O/process/Lua/shell/unsafe) + multi-call argv[0] `hyprctl` wiring in
  `src/bin/pikes-compat-hypr.rs`; existing adapter server mode unchanged.
  Closed subset: forwarded `-j status|monitors|workspaces|clients`,
  `dispatch <expr>` to existing closed mapping/lock semantics, local
  `-j getoption NAME` / `-j --batch` for six closed options, `-j devices`
  synthetic single fixed static-US `pikes-seat0` keyboard
  (`pikesSynthetic:true`, empty mice/tablets/touch/switches), all else
  explicit nonzero rejection incl `hyprsunset` nonzero/no stdout. Env
  (`XDG_RUNTIME_DIR` absolute + valid `HYPRLAND_INSTANCE_SIGNATURE`) only for
  socket-forwarded commands; no `/tmp`/host fallback; bounded args/timeouts/
  reads/stderr; no spawn/Lua/shell/logging. `docs/contracts.md` §64.
- **Measured evidence:** default `tests/hypr_ipc_adapter.rs` 3 tests PASS
  (`shell-1798504264`); pure unit `shell-1798504260` 17/0; default suite
  `test-1798504376` 538 passed/0 failed/46 ignored; real-shell
  `omarchy-court-1798504301` PASS 7/0 with `warn_hyprctl_missing=0` in all
  six leaves (was 4/7/6/7/4/7 in `omarchy-court-1798503624`), and real effect
  of zero `general:gaps_out` changing notification panel geometry from
  `-79,0,399,240` to `-74,0,394,240`; `budget-1798504428` PASS,
  `footprint-1798504459` `budget_verdict=yes` (adapter Rust 3,935/4,030
  SLOC; Hypr adapter 1,848,240/1,925,000 B and 515,176/536,000 B; deployment
  stripped 5,229,352/5,340,000 B; authority unchanged 41,629/42,500 SLOC).
- **Non-claims:** bounded closed shim only; no general `hyprctl`/Hyprland
  emulation; no `keyword`/`reload`/`setcursor`/`eval`/`output`/
  `switchxkblayout`/`hyprsunset` mutation or layout switching; no physical
  devices; no host Hyprland/`/tmp` fallback, no Lua/shell/process spawn; no
  full Omarchy shell/desktop certification; remaining pinned script uses fail
  closed.

### D168/D169 audit update — hierarchy interaction routing and Omarchy `SUPER+J`

- **D168 source-backed contract:** reviewer refinement found that
  `hierarchy_generation` (capture/input precondition) fingerprinted geometry
  only, so a committed input-region change without geometry movement could let
  a stale precondition resolve to a different surface inside the same
  authorized hierarchy. `capture_hierarchy_layers` now reuses each visible
  layer's existing `committed_input_region` and hashes presence/overflow/
  ordered add-subtract rectangles into the same generation; content, snapshot,
  worker recovery and desktop placement remain excluded and layout generation
  is unchanged. Evidence: `test-1798520075` 581/0/46,
  `capture-court-1798520225` PASS, `agent-input-court-1798520229` PASS.
- **D169 source-backed contract:** pinned
  `default/hypr/bindings/tiling.lua` binds `SUPER + J` to
  `hl.dsp.layout("togglesplit")`. Pinned Hyprland 0.57.2
  `CDwindleAlgorithm::toggleSplit` flips the focused node's immediate parent
  `splitTop` and rejects a lone node or focused fullscreen window; floating
  windows have no dwindle node. Pikes adds `WmCommand::ToggleSplit` over the
  existing dwindle tree (immediate parent only), accepts `toggle_split` in the
  closed binding vocabulary, and maps only
  `hl.dsp.layout("togglesplit")` in the external Lua shim. Real unmodified
  pinned Lua court `lua-adapter-court-1798521323` PASS reports
  `records=141 native=45 aliases=58 globals=38 skipped=111` (`dispatch:30`) and
  real `SUPER+J` pinned-style two-window geometry 296x101 at y=12/127 then
  restored 141x216 with zero adapter dispatches; real unmodified shell court
  `omarchy-court-1798521337` 7/0 PASS; default suite
  `test-1798521418` 582/0/46; `budget-1798521498` PASS;
  `footprint-1798521560` `budget_verdict=yes`. `hl.dsp.layout` through the
  Hyprland `hyprctl` dispatch shim remains explicitly unsupported; remaining
  observable bindings (`scratchpad`, minimize, groups, workspace layout cycle,
  mouse resize/drag, window rules and multi-output) remain open.
- **D170/D171 audit update — manifest reconciliation and relative workspace
  navigation:** `requirements-v3.tsv` now classifies observed
  `hyprland_toplevel_mapping_manager_v1` as required with D148/real-shell
  evidence; all nine required behavioural rows remain OPEN with current
  partial-evidence reasons (`compat-behavior-1798521681` 9/0 OPEN by design,
  gate/court self-tests PASS). Pinned `default/hypr/bindings/tiling.lua`
  `m+1`/`m-1`/`previous_per_monitor` now map to
  `WmCommand::SwitchWorkspaceRelative`/`SwitchWorkspacePrevious` with one
  `last_workspace` history slot; real unmodified pinned Lua court
  `lua-adapter-court-1798522322` PASS installs `records=144 native=48 aliases=58
  globals=38 skipped=108` and triggers all three bindings with zero adapter
  `omarchy-court-1798522422` 7/0 PASS; `test-1798522337` 583/0/46;
  `budget-1798522488` PASS; `footprint-1798522545` `budget_verdict=yes`.
- **D172 audit update — maximized fullscreen mode:** Pinned
  `default/hypr/bindings/tiling.lua` `SUPER+ALT+F` ->
  `hl.dsp.window.fullscreen({ mode = "maximized" })` now maps to
  `WmCommand::ToggleMaximized` over the existing reducer with a three-state
  `FullscreenMode` (`None`/`Maximized`/`Fullscreen`), work-area geometry,
  shared fullscreen stack/focus semantics and xdg configure state `1`;
  real unmodified pinned Lua court `lua-adapter-court-1798523168` PASS installs
  `records=145 native=49 aliases=58 globals=38 skipped=107`
  (`window_fullscreen` removed) and triggers real `SUPER+ALT+F` 300x220 at
  `(10,10)` then restored 141x216 with zero adapter dispatches;
  `omarchy-court-1798523184` 7/0 PASS; `test-1798523251` 584/0/46;
  `budget-1798523404` PASS; `footprint-1798523418` `budget_verdict=yes`.
  Remaining observable bindings (`scratchpad`, minimize, groups, workspace
  layout cycle, mouse resize/drag, window rules and multi-output) remain open.
- **D173 follow-up — takeover mode preservation, client maximize and
  consolidation:** Pinned Hyprland 0.57.2 `FocusState.cpp`/`Window.cpp` show
  focus/map takeover transfers the existing workspace fullscreen
  `FSMODE_INTERNAL` and `requestClientFullscreen` handles maximize separately.
  Pikes now preserves the covering mode on all takeover paths, routes xdg
  `set/unset_maximized` and `set/unset_fullscreen` through one explicit-mode
  reducer, mutates split toggles in place, and caches the static capabilities
  document. Fresh `test-1798524395` 585/0/46;
  `lua-adapter-court-1798524480` PASS; `omarchy-court-1798524494` 7/0 PASS;
  `native-commands-court-1798524554` PASS; `budget-1798524559` PASS;
  `footprint-1798524615` `budget_verdict=yes`. Controlled release perf-court:
  pre-optimization six runs `large_response/frames_per_s_min` 2085.92–2188.36,
  post-optimization five runs 2854.02–3163.56 (~+42%) with control throughput
  ~25.6–29.1k vs ~15.7–16.8k req/s; thresholds unchanged and earlier transient
  failure recorded. Remaining observable and behavioural gaps stay open.
- **D174 follow-up — xdg-shell configure responses and pre-map modes:**
  xdg-shell requires a configure response for maximize/unmaximize and
  fullscreen/unfullscreen requests even when state is unchanged or maximize is
  ignored in fullscreen; pinned Hyprland 0.57.2 ignores pre-map maximize and
  deduplicates same-state application. Pikes now answers every state request
  with a configure of authoritative state, retains one bounded pre-map mode
  applied on first map, and keeps locked requests from mutating state. Fresh
  `test-1798527326` 587/0/46; `lua-adapter-court-1798527521` PASS;
  `omarchy-court-1798527531` 7/0 PASS; `native-commands-court-1798527511` PASS;
  `budget-1798527446` PASS; `footprint-1798527505` `budget_verdict=yes`.
  Remaining observable and behavioural gaps stay open.
- **D175 follow-up — XKB keymap descriptor interoperability and binding
  keycode range:** pinned `xkbcli` 1.13.3 US/de output resolves
  `Shift`/`Control`/`Mod1`/`Mod4` to masks 1/4/8/64; Pikes now retains a
  validated sealed-memfd keymap descriptor with an expanded self-contained US
  fallback, bounded trusted-source staged `keymap <total> <offset> <hex>`
  install (D187 explicit start/offset and lifecycle discard) with
  atomic replacement/last-known-good/keyboard-capability/epoch fencing,
  per-send fresh file descriptions for clients, modifier-map canonicalization
  for binding dispatch, parent nested-worker keymap forwarding, bounded
  status diagnostics, and binding/adapter keycode range `1..=0x3ff` with
  shift-10 packed chords plus Delete/Home/End/PgUp/PgDn/F-key/keypad/media/
  XF86 tokens. Fresh `test-1798535258` 592/0/46;
  `lua-adapter-court-1798535367` PASS (154/49/66/39, skipped 98);
  `omarchy-court-1798535367` 7/0 PASS; `nested-court-1798535473` PASS
  (guest `keymap_events=1`); `budget-1798535306` PASS;
  `footprint-1798535367` `budget_verdict=yes`. Native guest seat broker has
  no layout source and uses the default US fallback; no system XKB database,
  compose/dead keys, multi-layout groups or layout engine is claimed.
  Remaining observable and behavioural gaps stay open.
- **D177 usability follow-up — everyday real-application court:**
  `tests/usability_court.rs` + `tests/fixtures/terminal_keys.c` and
  `./lab/run usability-court` establish the first permanent real-application
  everyday-usability court (software-headless, trusted input source). Observed
  PASSes cover real GTK3/Qt6 typing/Delete/Backspace/Home/End/arrows/selection,
  real foot F1/F5/F12/arrows/Escape/Ctrl+C/Ctrl+D exact PTY bytes, compiled
  `us` keypad KP7..KP0/add/subtract/multiply/divide/decimal with Num Lock
  on/off, real `de`/`fr` keymap installs with SurfaceClient descriptor bytes,
  German `über`/`äöüß`, AltGr Mod5 `@€`, GTK dead-key compose `éw`, French
  `éà`, live us→de held-key switch, worker-kill recovery and lock input
  isolation with exact app logs; Omarchy pinned install 154/49/66/39 skipped
  98 and safe modified `ALT+XF86AudioRaiseVolume`/`ALT+XF86MonBrightnessUp`/
  `SUPER+CTRL+PRINT` dispatch proof via real `pikes-compat-lua`. Observed
  honest gaps: plain single-token pinned volume/brightness/PRINT chords are
  skipped by the configured-chord policy (requires modifier, only
  `description` option) and actual audio/brightness/screenshot system effects
  are explicitly SKIPped (no audio/DBus/backlight/UPower/hyprsunset/omasnap/
  slurp; grim only in optional compat layer). `real-apps-court` has an
  unrelated existing keyboard-popup assertion failure (Down activates Option
  Beta, test expects Alpha; observed twice). Fresh
  `usability-court-1798538227` PASS 3/3 deterministic, `test-1798538357`
  592/0/47, `budget-1798538403` PASS, `footprint-1798538410`
  `budget_verdict=yes`, `lock-court-1798538281` PASS 4/0,
  `lua-adapter-court-1798538285` PASS, `omarchy-court-1798538414` PASS 7/0;
  see `docs/decisions.md` D177, `docs/evidence.md` D177 and
  `docs/contracts.md` §82.
- **D179 follow-up — modifier-less non-typing bindings:** adapter
  `parse_chord` now accepts bare dedicated non-typing keys (`XF86*`,
  PRINT/PRINTSCREEN/SYSRQ, PAUSE, MENU/COMPOSE) while bare typing keys,
  F-keys and `code:N` still fail; authority `validate_chord` allows
  `modifiers == 0` only for the matching non-typing keycode set. Pinned
  unmodified Omarchy config now installs `records=158 native=49 aliases=69
  globals=40 skipped=94` (`keys_unsupported:2`, `option_unsupported:38`),
  adding bare `PRINT`/`XF86Calculator`/`XF86Display`/`XF86PowerOff`;
  `usability-court` proves bare `XF86AudioRaiseVolume`/`XF86MonBrightnessUp`/
  `PRINT` dispatch to safe proof commands (`0->3` queued, exact proof lines).
  Pinned media defaults with `locked`/`repeating` options remain SKIPped and
  actual audio/brightness/screenshot effects remain unverified. (D180
  supersedes the option SKIP: configured `locked`/`repeating` exec/global
  records are now accepted; pinned install is `188/49/88/51 skipped=64` with
  `keys_unsupported:10`, and the usability court proves locked/repeating
  dispatch and lock isolation.) Fresh
  `lua-adapter-court-1798539714` PASS, `omarchy-court-1798539877` 7/0 PASS,
  `usability-court-1798540023` PASS deterministic, `test-1798539940`
  595/0/47, `budget-1798539816` PASS, `footprint-1798540016`
  `budget_verdict=yes`; see `docs/decisions.md` D179, `docs/evidence.md`
  D179 and `docs/contracts.md` §83.
- **D180 follow-up — configured locked/repeating binding options:** adapter
  shim distinguishes truthy/false `locked`/`repeating` values; protocol
  accepts `description`/`locked`/`repeating` (unknown still
  `option_unsupported`, native options rejected/skipped) and encodes an
  optional sixth bounded `rec` field while preserving five-field records;
  authority validates option bits only on alias/global records, dispatches
  locked-flagged bindings while locked without key-event leakage to ordinary
  or lock clients, runs a bounded `MAX_KEYS_DOWN` repeat timer reusing the
  seat 600 ms/25 Hz constants with re-resolution on each tick, clears repeat/
  consumed state on release/generation/lock/input reset, and lets only the
  explicit locked-flagged global path emit while locked with bounded release
  pairing. Pinned unmodified Omarchy install is now `records=188 native=49
  aliases=88 globals=51 skipped=64` (`keys_unsupported:10`, no
  `option_unsupported`: 8 `switch:*` lid binds remain unsupported, mouse
  options remain unsupported). `usability-court` proves locked+repeating hold
  repeats/stops, locked dispatch with real GTK log and lock-client key events
  unchanged, non-locked/locked=false/unbound keys lock-client-only, and
  unlock resumes with no key leak; actual audio/brightness/media/screenshot
  effects remain SKIP. Fresh `lua-adapter-court-1798540908` PASS,
  `omarchy-court-1798540929` 7/0 PASS, `lock-court-1798540989` 4/0 PASS,
  `usability-court-1798540919`/`-1798541053` PASS 1/1 each, `test-1798541061`
  599/0/47, `budget-1798541003` PASS (`ADAPTER_RUST_SLOC_BUDGET` measured
  revision 4,030→4,090), `footprint-1798541140` `budget_verdict=yes`; see
  `docs/decisions.md` D180, `docs/evidence.md` D180 and `docs/contracts.md`
  §84.
- **D181 follow-up — pointer-wheel workspace bindings:** adapter accepts
  closed `mouse_down`/`mouse_up` chord tokens mapped to reserved
  pseudo-keycodes 0x3fd/0x3fe (above Linux input `KEY_MAX`, inside the 10-bit
  range; `code:N` collisions rejected). Authority excludes pseudo-keycodes
  from physical key matching, matches only vertical pointer axis events with
  canonical depressed modifiers when WM/configured table active and unlocked,
  consumes matched axes and dispatches the existing native/alias/global
  action (pinned `workspace_rel:±1` reuses D171); unmatched/horizontal/
  wrong-modifier/wrong-button/no-table/locked axes keep existing delivery
  (locked only to the lock client); target-bound agent axes stay targeted;
  bindings survive worker recovery and generation replacement. Pinned
  unmodified Omarchy install is now `records=190 native=51 aliases=88
  globals=51 skipped=62` (`keys_unsupported:8`, only the 8 `switch:*` lid
  binds; no `option_unsupported`). Fresh `lua-adapter-court-1798541563` PASS,
  `omarchy-court-1798541596` 7/0 PASS, `lock-court-1798541592` 4/0 PASS,
  `wm-court-1798541594` 2/0 PASS,
  `usability-court-1798541579`/`-1798541585` PASS 1/1 each,
  `test-1798541786` 602/0/47, `budget-1798541718` PASS,
  `footprint-1798541779` `budget_verdict=yes`; see `docs/decisions.md` D181,
  `docs/evidence.md` D181 and `docs/contracts.md` §85.
- **D185 follow-up — keyboard window resizing with bounded split weights:**
  pinned `default/hypr/bindings/tiling.lua:67-80` has 12 relative
  `hl.dsp.window.resize({x, y, relative = true})` binds (±100/±25/±300, no
  `locked`/`repeating`, no window target) and line 86 is mouse resize
  `hl.dsp.window.resize()` with `{mouse=true}`. The shim now classifies only
  bounded relative keyboard resize as native `resize:<x>:<y>` and records
  mouse/other forms as explicit `window_resize`; the adapter protocol adds
  `NativeAction::Resize` (canonical parse/wire token, ±1024 px per axis,
  nonzero); authority `WmCommand::Resize` adjusts the deepest matching dwindle
  split ratio in place (fixed-point 0.1..=1.9, default 1.0, first child
  `ratio/2`), preserves full coverage/no-overlap determinism/focus, leaves
  floating/fullscreen/maximized/lone/inactive-axis unchanged, advances
  layout intent/cache and survives worker replacement; lock suppresses it
  without WM state change. Pinned unmodified Omarchy install is now
  `records=213 native=67 aliases=95 globals=51 skipped=39` (D193 moves the 7
  `callback_lua` binds to callback aliases; remaining reasons
  `callback_expression:8`, `dispatch:15`, `focus_monitor:2`,
  `keys_unsupported:8`, `window_move:5`, `window_resize:1`; no
  `option_unsupported`, `lua-adapter-court-1798569152`); D180 policy keeps
  native options explicitly skipped
  (`option_unsupported`) and authority-rejected (`invalid_options`). Real
  unmodified pinned Lua court `lua-adapter-court-1798548719` PASS proves real
  foot `SUPER+code:20`/`code:21` geometry `12+141,167+141 -> 12+41,67+241 ->
  12+141,167+141`, exact boundary pixels, worker-kill preservation and zero
  adapter dispatches; `usability-court-1798548826`/`-1798548841` repeat real
  foot geometry/pixel oracle; real-SHM `tests/input_source.rs` covers exact
  geometry/pixels, clamping, vertical split, worker recovery and lock
  suppression; `wm-court-1798548716` 2/0, `omarchy-court-1798548731` 9/0,
  `lock-court-1798548848` 4/0, `capture-court-1798548852` 1/0,
  `test-1798549003` 613/0/49, `budget-1798549154` PASS,
  `footprint-1798549209` `budget_verdict=yes`; see `docs/decisions.md` D185,
  `docs/evidence.md` D185 and `docs/contracts.md` §87. Mouse drag/resize,
  floating/fullscreen/maximized keyboard resize, grouping, multi-monitor and
  live Hyprland differential resize remain open.
- **D188 follow-up — derived focused/remembered-focus/visible truth:**
  `inspect workspace`/`inspect surface`/validate delta, status `wm_layout` and
  `omarchy-state` now report `focused` from the actual ordinary keyboard
  recipient (`SessionState::focused_window`, at most one, zero while locked or
  when a layer/panel/popup/focus-grab owns input), per-workspace
  `remembered_focus` distinctly (workspace field renamed and window boolean
  added), and `visible` from accepted composed-scene membership
  (`core.visible`). Status `wm_focus` remains remembered effective WM focus;
  `keyboard_focus` remains actual seat focus. Hyprland IPC
  `activewindowv2`/`j/clients` and `pikes omarchy-adapter` consume the same
  single `focus_key` truth (strict parser and real-shell court remain green).
  New `tests/focus_reporting.rs` 2/2 plus `core::input` unit 1/1 prove empty/
  two-workspace at-most-one focused, special show/hide, exclusive layer zero
  focus, lock zero focus/false visibility, unlock restore, worker SIGKILL
  exact reporting and close/fallback/empty across inspect/status/omarchy-state.
  Fresh `test-1798559139` 617/0/49, `wm-court-1798558916` 2/0,
  `lock-court-1798558921` 4/0, `lua-adapter-court-1798558931` PASS,
  `omarchy-court-1798558940` 9/0, `usability-court-1798559031`/
  `-1798559040` PASS 1/0 each, `budget-1798559191` PASS,
  `footprint-1798559199` `budget_verdict=yes`; `./lab/run hyprland-court` does
  not exist (default `hypr_ipc_adapter` 4/4 + real-shell IPC leaves cover the
  closed adapter). No protocol/version/diagnose-schema change; see
  `docs/decisions.md` D188, `docs/evidence.md` D188 and
  `docs/contracts.md` §89.
- **D189 follow-up — layout-independent bounded agent text:** `pikes input
  ... text STRING` now resolves 1..=64 UTF-8 bytes outside the authority into
  a bounded distinct-character table + alphabet-index sequence and sends one
  atomic `text` action; unsupported controls (except newline/tab), empty/
  oversized payloads and `--modifiers` are rejected explicitly (never silently
  substituted). The authority requires unlocked D188 actual ordinary focused
  target + keyboard object, synthesizes/structurally validates a deterministic
  ONE_LEVEL temporary keymap on reserved input keycodes `0x300..=0x33f`, sends
  it and zero modifiers only to the focused client connection's keyboards,
  delivers ordered press/release pairs and restores the active human keymap
  and real modifiers/held state without mutating authority input state. Input
  responses add `delivery=dispatched|none`, `acceptance=unconfirmed` and
  `text_chars`; journal/status/diagnose/events remain redacted. New default
  `tests/text_input.rs` and `session::keymap`/`core::control` unit tests plus
  real-app `usability-court` scenarios prove exact `yz r@example.com {a}/b-c`,
  `ß ü @ €` and mixed punctuation/Unicode under real compiled `us`/`de`/`fr`
  layouts in GTK3 3.24.52, Qt6 6.12.1 and foot 1.29.0 (physical layout
  probes, scoped oracle keymaps, lock engaging/locked zero delivery, exclusive
  layer, worker SIGKILL recovery). Chromium SKIP: no chromium binary/package in
  the pinned primary image and optional browser layer not built (no package
  additions). GtkEntry/QLineEdit are single-line; terminal raw UTF-8 bytes are
  exact; no physical GPU/DRM/input/seat/login claim. Protocol v7 unchanged;
  `MAX_CAPABILITIES_BYTES` deliberately revised 30 → 32 KiB (measured
  31,182 B) for the required text contract/schema metadata; see
  `docs/decisions.md` D189, `docs/evidence.md` D189 and
  `docs/contracts.md` §90.
- **D190 follow-up — dimmed underlying workspace beneath active special
  workspace:** pinned `/usr/share/omarchy/default/hypr/qconsole.lua` (v4.6.3
  `470ba00c...`) defines qconsole as a dimmed overlay with `dim_special=0.6`
  (L35-39), `special:qconsole` `gaps_in=0`/per-side `gaps_out`/`no_border=true`
  (L56-65), `share=0.5`/`box=2`/`alone()=tiled<=1` sizing (L7,13,74-82,112-118);
  pinned Hyprland `Renderer.cpp` draws normal windows, a full-screen black
  `dim_special` rect, special windows, then undimmed Top/Overlay layers, and
  keeps both special+normal visible with focus transfer. D190 implements this
  as a minimal scene-composition extension: bounded per-layer `LayerMeta.dim`
  (internal worker IPC v8), `SPECIAL_DIM_ALPHA=153=round(0.6*255)` on current
  normal-workspace windows and Background/Bottom layers, `0` on active special
  windows/Top/Overlay/lock, overlay z-order normal tiled < normal floating <
  special tiled < special floating; qconsole work area is the pinned
  top-centered half-height panel (`wide=min(width,2*tall)` for <=1 tiled
  window else full width, side `(width-wide)/2`, border 0, gaps_in 0) with
  existing floating-rect fallback for floating windows; scratchpad/normal keep
  global gaps/border. Visibility truth stays coherent: underlying normal
  workspace windows are now composed `visible: true`/counted while special is
  shown (they remain unfocused and receive no input; `displayed_windows` is
  effective-workspace-only), actual `focused` remains at most the special's
  window, remembered focus/hide restoration/empty auto-hide/workspace
  navigation/Quickshell `activespecial` events/lock frame replacement/worker
  SIGKILL recovery unchanged. Independent real-client/recovery/lock pixel
  oracles (`tests/wm.rs`), real-foot Omarchy Lua court
  `lua-adapter-court-1798561719` (panel `40,0,240x120` over dimmed
  `12,12,296x216`, exact `dim_color(153)` pixel, byte-exact hide restore),
  real-shell `omarchy-court-1798561858` 9/0 (outside-bar dim diff 68,075 px),
  full test `test-1798562264` 621/0/49, `budget-1798562152`/`footprint-1798562211`
  PASS with no ceiling revision. Paired Hyprland reference probe **SKIP**:
  `compat-court-1798562132` reference-container BLOCKED exit 134
  `CBackend::create() failed!` (no authorized new image build); static pinned
  config/source used instead. Non-claims: qconsole slide animations,
  `workspace.created` agent seeding, general window rules/callbacks,
  multi-monitor scale/reserved areas, semi-transparent ARGB compositing-order
  parity, physical GPU/DRM/seat/login not verified/implemented. See
  `docs/decisions.md` D190, `docs/evidence.md` D190 and `docs/contracts.md`
  §91.
- **D192 follow-up — scripted Omarchy working-day acceptance court:**
  `tests/working_day_court.rs` (`./lab/run working-day-court`) runs a bounded
  software-headless working day against real unmodified consumers and emits
  `working-day-court-summary.txt`: 26 scenario lines = **18 PASS / 3 SKIP /
  5 BLOCKED / 0 FAIL**, two deterministic runs (`working-day-court-
  1798566851`/`-1798566874`, 18/3/5/0, peaks 604,532,736 B and 346,263,552 B,
  oom_kill=0). PASS (`claim=pikes_only`): foot PTY key/numpad bytes, GTK3/Qt6
  editing logs, DE/FR keymaps and Unicode/AltGr restore, `pikes control input
  text` under US/DE/FR, two-foot tiling/split/swap/maximize/fullscreen/
  workspace/D185 resize pixel oracle/D188 focus-remembered-visible truth,
  `SUPER+S` scratchpad + D190 qconsole dim 153/panel `40,0,240x120`/hide
  byte-exact, worker SIGKILL recovery with retained real app connection/
  window/keymap/frame and 4 ms detect / 4 ms recover wall, lock input
  isolation/text refusal/unlock resume, unmodified Quickshell 0.3.2 shell
  baseline/workspace and special events/`SUPER+SPACE` menu/stock clipboard
  history, private `hyprctl` read queries (`activewindow`/`activeworkspace`/
  `cursorpos` plain+JSON), Lua adapter reload (valid gen2, malformed keeps
  last-known-good). SKIP `file_manager`, `theme_live_apply`,
  `physical_gpu_drm_seat_login`; BLOCKED `browser_workflow`,
  `notifications_and_portal`, `screenshot_and_capture_tools`,
  `idle_inhibitors_and_logind`, `differential_vs_hyprland` (no pinned
  Hyprland reference container/guest in primary image; no new image build
  authorized; no parity claimed). A genuine renderer defect was fixed:
  `src/backend/worker.rs::finish_scene` now marks full-output damage when the
  max layer dim changes (empty special show/hide stale background), with
  default regression `tests/renderer_dim_recompose.rs`; software dim-background
  calculation consolidated. Lab memory ceiling is now `16g`
  (`memory.max=17179869184` in all fresh runs); authority 43,428/43,600,
  renderer 1,979/1,980, adapter 4,397/4,400, deployment 54,236/54,400 SLOC;
  full `test-1798566754` 623/0/50. No full stock Omarchy, browser, portal,
  physical or differential Hyprland certification claim. See
  `docs/decisions.md` D192, `docs/evidence.md` D192 and `docs/contracts.md`
  §93.
- **D193 follow-up — persistent external Lua runtime and universal clipboard:**
  pinned `default/hypr/bindings/clipboard.lua` defines `send_shortcut_once`
  (`hl.dispatch(hl.dsp.send_key_state({mods,key,state="down"}))` plus a 50 ms
  one-shot `hl.timer` for `state="up"`), `active_window_is_terminal` checking
  `window.tags` with trailing `*` stripped for `"terminal"`, and binds
  `SUPER+A/C/V/X` (with `o.universal_paste` on `SUPER+V`); pinned
  `default/hypr/apps/terminals.lua` derives `+terminal` from a full-match
  class regex over Alacritty/kitty/ghostty/foot/…/`org.omarchy.*`/`TUI.*`.
  D193 keeps all Lua and callback execution in the external
  `pikes-compat-lua` process with a single `src/compat_adapter/hl_shim.lua`
  `--serve` loop: bounded callback table (128), timers (32, 1..=60000 ms,
  oneshot/repeat), pcall-bounded/redacted errors, bounded stdout line sink,
  atomic candidate-runtime reload that retains the old runtime and bindings on
  rejected/malformed config and clears old timers on swap, and process-group
  termination on quit/drop. `hl.on` is still recorded only (event execution
  deferred). Live `hl.get_active_window()`/`hl.get_window(id)` read a bounded
  adapter snapshot from `omarchy-state` with class/title/workspace/geometry/
  flags/tags; the shim emits bounded `rule` records (match
  class/title/initial_title/tag + tag `+/-name`) compiled by the std-only
  bounded full-match matcher `src/compat_adapter/rule_match.rs` (closed PCRE
  subset, pattern 1024 B, 512 nodes, 8192-step budget, match limits); the
  adapter derives active-window tags and does not yet apply rules in the
  authority (tags/pin/authority-owned rules remain open). Closed
  `send_key_state` accepts only `A/C/V/X` and `SHIFT/CTRL/ALT/SUPER`, emitting
  `action key_state` lines translated to authority
  `key <token> <mods> <keycode> <down|up>`; other dispatch kinds remain
  rejected and runtime `hl.config` is counted `runtime_config_ignored`. The
  authority validates/queues typed key lines outside install (queue 16, held 8,
  1000 ms deadline, duplicate/stale/mismatch rejection, counters), requires WM
  enabled + unlocked + live toplevel/mapped layer focus, delivers explicit
  temporary modifiers without merging physical state or mutating `InputState`,
  uses clipboard-only serial provenance (no popup-grab authorization), and
  auto-releases on up/timeout/lock/focus change/target or adapter disconnect.
  Pinned install counts are now `records=213 native=67 aliases=95 globals=51
  skipped=39`. Fresh real-app proof: `usability-court-1798569159`/`-1798569169`
  (GTK3 copy observed by real `wl-paste` = `hello`; real `wl-copy` sentinel
  pasted into GTK entry = `paste-sentinel`; terminal-tagged foot exact bytes
  `terminal-paste` via synthetic `CTRL+SHIFT+V`; no stuck modifiers; lock
  refuses key_state with no leak; adapter kill releases; reload cancels old
  timer; hostile `error(...)` redacted and callback continues; infinite-loop
  callback times out while authority input stays responsive; malformed reload
  keeps old runtime) and `working-day-court-1798569180`/`-1798569196`
  (`universal_clipboard` PASS, 19/3/5/0 across 27 scenarios). Explicit
  deferred non-claims: `hl.on` event execution, workspace modes /
  `get_windows({tag})`, runtime `hl.config`, authority-owned tags/pin,
  `hyprctl dispatch o.universal_paste` (closed by D195), `jis.lua`
  KP_Add/asciicircum, real IME/Fcitx, plugin ABI and XWayland. See
  `docs/decisions.md` D193,
  `docs/evidence.md` D193 and `docs/contracts.md` §94.
- **D194 follow-up — pinned Omarchy window-script dispatch closure:**
  verified pinned consumers `bin/omarchy-hyprland-focus-app:21-34`,
  `bin/omarchy-hyprland-window-tile:8-12`,
  `bin/omarchy-hyprland-window-tiled-fullscreen-toggle:7-15` and
  `bin/omarchy-hyprland-window-width:16-18,53-70` (pinned Omarchy
  `470ba00c2fc246eaa5903863d9a81c48225687e1`). The external Hyprland adapter
  closes the focused-window omission (snapshot `focus_key` join, reject with
  no focused window), checked signed integer field parsing,
  `hl.dsp.window.fullscreen_state({ internal = 0, client = 0|1|2[, window] })`
  plus legacy closed `fullscreenstate 0 0|1|2` mapping to authority
  `omarchy-set-fullscreen <id> none|maximized|fullscreen`, and
  `hl.dsp.window.resize({ x, y, relative = true[, window] })` bounded to
  non-zero ±1024 deltas and focused-target equality mapping to
  `omarchy-resize-window <id> dx dy`. Authority commands reject no-WM,
  locked, invalid id/mode/delta, unknown window and non-focused resize
  before mutating; `WmCommand::ResizeWindow` reuses the D185 split-ratio
  reducer and `SetFullscreenMode` is unchanged. `hyprctl.rs` production parser
  is unchanged (one bounded quoted expression argument; `-i`/`--instance`
  and unquoted multiword legacy argv still rejected). No window-rule/tag/pin
  state or diagnose schema change was added. Real unmodified scripts execute
  end-to-end in `working-day-court` (`pinned_window_scripts` PASS: focus-app
  moves focus to `foot-two` with `focusHistoryID=0`; window-tile omitted and
  explicit forms restore exact tiled geometry; fullscreen toggle enters
  `0,0,320x240`/`fullscreenClient=2`, survives presentation-worker SIGKILL
  recovery with layout/state preserved, and restores tiled geometry/pixels;
  `fullscreen_state` client 1 maximizes to `10,36,300x194`; window-width save
  writes the `141` state file then fails only at unavailable
  notification/D-Bus, while real restore exits 0 and restores exact
  width/geometry `141`). Notification effect is an explicit BLOCKED
  `window_width_notification` line. Fresh runs: `usability-court-1798570353`/
  `-1798570364`, `working-day-court-1798570375`/`-1798570394` (20/3/6/0 across
  29 scenarios), `lua-adapter-court-1798570411`, `omarchy-court-1798570419`
  9/0, `lock-court-1798570520` 4/0, `wm-court-1798570524` 2/0,
  `capture-court-1798570527` 1/0, full `test-1798570531` 629/0/50,
  `budget-1798570616` PASS (authority 43,848/44,200; adapter 5,733/5,750;
  deployment 55,992/56,300; Hyprland stripped 539,856/550,000 B with
  documented measured ceiling revision) and `footprint-1798570631`
  `budget_verdict=yes`, all oom_kill=0. Deferred/non-claims remain: no
  window-rule/tag/pin, no legacy `resizeactive` or unquoted multiword
  hyprctl dispatch, no absolute/floating/fullscreen/maximized or non-focused
  resize, no notification effect, `fullscreenClient` JSON boolean-derived
  (`2` for any non-None mode; maximized verified by authority geometry), and
  no differential Hyprland/physical/full-certification claim. See
  `docs/decisions.md` D194, `docs/evidence.md` D194 and `docs/contracts.md`
  §95.
- **D195 follow-up — closed `o.universal_paste` dispatch through installed
  callback action:** pinned `bin/omarchy-clipboard-paste-text:70-75` runs
  `hyprctl dispatch 'o.universal_paste'` for `--universal` (plain/
  `--shift-insert` use absent `wtype`, BLOCKED/SKIP); pinned
  `default/hypr/bindings/clipboard.lua:47-49` defines the same closure used
  by `SUPER+V`. The Lua shim now interns only `o.universal_paste` when it is
  a function and emits one closed record `symbol\tuniversal_paste\t<id>`;
  adapter protocol is v4 (`hello 4`, v3 rejected) with strict closed symbol
  parsing, closed action alias `<prefix>-u` -> callback target, staged
  install line `action universal_paste <alias>` and optional `action=0|1`
  ack; alias book swaps on matching success, retains last-known-good on
  rejected ack, clears on accepted install without symbol and blocks while
  uncertain. Authority `adapter_ipc.rs` stores one bounded alias, swaps only
  on accepted install, clears on disconnect/replacement, reports
  `adapter_action_installed=0|1` and queues `dispatch <alias>` via the
  existing bounded alias path (`adapter_disconnected`/`action_unavailable`/
  `adapter_busy`, no blocking). Control command
  `omarchy-adapter-action universal_paste` requires `wm_control_ready()`
  (`err wm disabled`/`err locked`), rejects unknown/malformed actions and
  returns `ok adapter-action universal_paste` or bounded errors; Hyprland IPC
  accepts only exact trimmed `o.universal_paste` -> that line (rejects
  `o.universal_paste()`, extra text, `o.universal_paste2`,
  `hl.dsp.send_key_state(...)`); `hyprctl.rs` parser unchanged. Real pinned
  script proof in `working-day-court` new `universal_paste_script` PASS:
  `working-day-court-1798571887`/`-1798571907` **21 PASS / 3 SKIP / 6 BLOCKED
  / 0 FAIL across 30 scenarios**; real GTK3 entry exact `script-gtk-text`,
  lock refusal with no callback/queued dispatch/app change/lock-key leak and
  unlock focus restore, presentation-worker SIGKILL preserving action and
  connection, real foot exact `script-foot-text`, direct real Hyprland IPC
  `dispatch o.universal_paste` -> `ok` exact `ipc-foot-text`, physical `z`
  appends, measured `key_state_ops=6`, no stuck modifiers. Default
  `test-1798571930` 633/0/50; `lua-adapter-court-1798571435`,
  `usability-court-1798571476`/`-1798571696`, `omarchy-court-1798571595`
  9/0, `lock-court-1798571689` 4/0, `wm-court-1798571691` 2/0,
  `capture-court-1798571692` 1/0; `budget-1798571535` PASS (authority
  43,951/44,200; adapter Rust 5,834/5,950 with documented revision
  5,750 -> 5,950; Lua shim 1,144/1,160; deployment 56,196/56,300) and
  `footprint-1798571811` `budget_verdict=yes`, all oom_kill=0. Non-claims:
  no arbitrary symbol/action/alias/name, no other script action, plain/
  `--shift-insert` `wtype` absent (BLOCKED/SKIP), no clipboard image/sweep/
  persist, no `jis.lua`/IME, no diagnose schema change (`field_count=76`), no
  differential Hyprland/physical/full-certification claim. See
  `docs/decisions.md` D195, `docs/evidence.md` D195 and `docs/contracts.md`
  §96.
- **D196 follow-up — authority-owned window tags and bounded pre-map
  placement policy:** pinned Omarchy v4.6.3 rules load through
  `default/hypr/helpers.lua:366-406` (`o.window` -> `hl.window_rule`) from
  `default/hypr/apps/*.lua`, `windows.lua` and `qconsole.lua`; verified
  `system.lua:2-4,26-28`, `terminals.lua:5-8`, `pip.lua:2-10`,
  `games.lua:8-17`, `1password.lua:1`, `bitwarden.lua:1`, `localsend.lua:3-4`,
  `captive-portal.lua:4-5`, `webcam-overlay.lua:3-14,18-22`, `browser.lua:4`,
  `omarchy-shell.lua:27`, `moonlight.lua:1`, `retroarch.lua:1-4` and
  `windows.lua:3-16`. The Lua shim emits only a closed 16-field rule record
  (match keys `class`/`title`/`initial_title`/`tag`; properties `+/-tag`,
  `float`, `center`, literal `size`/`move`, `fullscreen`, `maximize`,
  `border_size=0..20`, `no_initial_focus`, `tile=true`), counts every
  unsupported match/property by closed reason (base pinned: 74 rule records;
  51 unsupported counted, including `match_xwayland:1`/`match_content:1` rule
  drops and `move_expression:5`/`size_expression:3`), and never approximates
  expressions. `policy.rs` evaluates ordered rules with the existing bounded
  `rule_match.rs` whole-string matcher (tags accumulate, `tile=true` forces
  tiled, per-property last match wins, matching unsupported counts sum). The
  existing private adapter socket (protocol v4, optional `cfg window.rules`)
  gains closed bounded `policy?`/`policy` lines; the authority stages at most 4
  bounded pre-map `PendingMap`s (200 ms deadline, 4 pending, coalescing) only
  when WM is unlocked and adapter rules are active, validates token/generation/
  unlocked/connected, applies tags/floating rect (size clamped to usable area,
  move clamped inside, center), per-window border override/ring and initial
  fullscreen/maximized mode atomically, and falls back deterministically to
  default tiled/focused on no adapter/rules, malformed/stale/timeout/disconnect/
  reload/full/queue-full/client-cancel/lock. `omarchy-state` adds optional
  `window_tags` (4-field `window_meta` unchanged); adapter state parses it
  strictly and uses authority tags; Hyprland clients/activewindow JSON emits
  truthful authority `tags` with `pinned:false`. Real evidence:
  `working-day-court-1798573302`/`-1798573711` **22 PASS / 4 SKIP / 6 BLOCKED
  / 0 FAIL across 32 scenarios** (`window_rule_policy` PASS: real GTK3
  float+center+size `200x120`+border0 -> `60,60,200x120`, foot
  move+size `20,30,180x100`, `tile=true` -> `12,12,296x216`, fullscreen
  `0,0,320x240`, maximize `10,10,300x220`, exact configures/tags/pixels,
  worker-SIGKILL preservation; `rules=81`, `rule_unsupported total=56`;
  honest `window_rule_unsupported` SKIP line); default `test-1798573611`
  639/0/50; `lua-adapter-court-1798573481` PASS (`adapter_rules=74`,
  213/67/95/51 skipped 39); `usability-court-1798573598`/`-1798573701`,
  `omarchy-court-1798573494` 9/0, `lock-court-1798573583` 4/0,
  `wm-court-1798573587` 2/0, `capture-court-1798573596` 1/0;
  `budget-1798573445` PASS and `footprint-1798573479` `budget_verdict=yes`
  with documented measured revisions (authority 44,817/45,700; adapter Rust
  6,430/6,560; Lua shim 1,237/1,270; deployment 57,658/58,900; stripped
  authority 4,328,560/4,420,000 B; Lua adapter unstripped
  3,347,664/3,420,000 B), all oom_kill=0. Non-claims: monitor-relative
  expressions, pin, idle_inhibit, no_screen_share/no_focus, opacity/rounding/
  no_shadow/no_anim/keep_aspect_ratio, xwayland/content/float/fullscreen/pin
  matches, dynamic workspace modes, `get_windows({tag})`, plugin/titlebar
  fields, distinct initial-title tracking; no diagnose schema change
  (`field_count=76`) and no differential Hyprland/physical/full-certification
  claim. See `docs/decisions.md` D196, `docs/evidence.md` D196 and
  `docs/contracts.md` §97.
- **D197 follow-up — stock Omarchy minimize-to-dock and dock restore:**
  pinned `bin/omarchy-hyprland-window-minimize:1-48` (bound to Super+M at
  `default/hypr/bindings/tiling.lua:35`) and `bin/omarchy-dock`
  `restore_minimized` (~63-70) now run end-to-end through the closed
  compatibility surface. Hyprland IPC accepts only
  `hl.dsp.window.tag({ tag = "+name"|"-name", window = <ref> })` (required
  sign, bounded D196 tag charset/length 1..=32, optional focused snapshot
  window; malformed/oversized/unknown rejected) -> authority
  `omarchy-tag-window <id> +/-name` -> `WmCommand::TagWindow` reducer with
  bounds/count/bytes, idempotent duplicate add/absent remove, explicit
  overflow error, no geometry/focus change and truthful
  `window_tags`/clients/activewindow tags. Explicit-address
  normal/`special:<name>` `window.move` with `follow` reuses the existing
  D183/D196 reducer for `special:minimized` hide/restore. `hyprctl.rs`
  recognizes only the exact normalized pinned 10-line focus-without-warp
  eval template (one digits-only non-zero workspace id) and translates it
  to existing `hl.dsp.focus({ workspace = "N" })`; all other eval strings and
  raw socket eval fail closed with bounded errors, with no Lua evaluation or
  pointer warp anywhere. Newly occupied named special workspaces now emit
  `createworkspacev2>>-<id>,special:<name>` before move events so the real
  shell tracks `special:minimized` cleanly. Real pinned-script proof in
  `working-day-court` new `minimize_dock_restore` PASS
  (`working-day-court-1798575045`/`-1798575219`, **23 PASS / 5 SKIP / 6
  BLOCKED / 0 FAIL across 34 scenarios**): authority/client tag
  `omarchy-minimized-from-1`, hidden `special:minimized` membership,
  `12,38,296x190` geometry, hidden/restored pixel oracle, eval focus return,
  worker-SIGKILL preservation (pid/epoch changed), real
  `omarchy-dock visibility off` exact restore with retained tag, multi-window
  exact restore, second minimize old-tag replacement to from-2 and workspace-2
  restore, lock/malformed bounded refusal; `dock_glass_sync` explicit SKIP
  for external glass/restart side effect. Default `test-1798575248` 643/0/50;
  `lua-adapter-court-1798575068`, `usability-court-1798574981`/
  `-1798574997`, `omarchy-court-1798575076` 9/0, `lock-court-1798575167`
  4/0, `wm-court-1798575172` 2/0, `capture-court-1798575175` 1/0;
  `budget-1798575297` PASS and `footprint-1798575358` `budget_verdict=yes`
  with documented measured Hyprland adapter/deployment binary ceiling
  revisions, all oom_kill=0. Non-claims: general eval/Lua/expressions,
  pointer warp, external dock glass/restart-hyprctl, shell-config refresh
  side effect, window-pop/transparency/group/titlebar, monitor-relative
  rules, diagnose schema change (`field_count=76`) and differential/physical/
  full certification. See `docs/decisions.md` D197, `docs/evidence.md` D197
  and `docs/contracts.md` §98.
- **D198 follow-up — bounded stock Hyprland window groups:** pinned
  `default/hypr/bindings/tiling.lua:88-106` binds (group.toggle 1,
  window.move out_of_group 1, into_group l/r/u/d 4, group.next 3, group.prev
  3, group.active index 1..5 5; no options) now classify closed native through
  `hl_shim.lua`/`protocol.rs`/`core/bindings.rs` as `group_toggle`,
  `group_next`, `group_prev`, `group_move_out`, `group_active:<1..8>` and
  `move_into_group:<left|right|up|down>`; malformed/leading-zero/out-of-range/
  extra fields/options fail closed, and runtime `hyprctl`/Lua group dispatch
  remains unsupported/not used. At D198 pinned install was **230 records = 84
  native + 95 aliases + 51 globals, 22 skipped**
  (`callback_expression:8,dispatch:3,focus_monitor:2,keys_unsupported:8,
  window_resize:1`; no `option_unsupported`), eliminating all 12 group
  dispatch and 5 `window_move` skips. **D227 current truth:** **232 records
  = 86 native + 95 aliases + 51 globals, 20 skipped**
  (`callback_expression:8,dispatch:2,focus_monitor:2,keys_unsupported:8`;
  no `option_unsupported`/`window_resize`): exact stock
  `SUPER+mouse:272/273` `window.drag()`/`window.resize()` with
  `{mouse=true}` install natively and interactive floating drag/resize is
  implemented (tiled bounded refusal; see `docs/decisions.md` D227 and
  `docs/contracts.md` §123). Pure `core/wm.rs` owns bounded per-
  workspace ordered groups (8 groups, 8 members, tiled-only) with one dwindle
  cell represented by the active member: only active member is composed/
  configured/input/focus-visible (inactive hidden with zero layout rect,
  retaining order/metadata), toggle create/disassemble, active-group map
  join, next/prev wrap, bounded active selection, directional move-in,
  move-out, collapse at <=1, detach on float/workspace move/close, special
  workspace slots, layout equality and worker-SIGKILL/lock invariants. Real
  evidence: `tests/wm.rs` real SHM configured-binding exact solid pixels/
  full-cell vs split, hidden/config/focus, recovery and lock isolation;
  `usability-court-1798576301`/`-1798576682` and
  `working-day-court-1798576313`/`-1798576691` (**24 PASS / 6 SKIP / 6
  BLOCKED / 0 FAIL across 36**) real foot + real pinned Lua adapter group
  scenarios exact `12,12,296x216` vs `12+141,167+141`, pixel gap, typed PTY
  active-member oracle, worker-SIGKILL recovery and honest
  `window_grouping_visual` SKIP. `lua-adapter-court-1798576860` PASS,
  `omarchy-court-1798576969` 9/0, `lock-court-1798577062` 4/0,
  `wm-court-1798577063` 2/0, `capture-court-1798577064` 1/0,
  `test-1798576715` 647/0/50, `budget-1798576775` PASS (authority
  45,296/45,700; adapter Rust 6,536/6,560; Lua shim 1,269/1,270; deployment
  58,244/58,900; stripped authority 4,355,504/4,420,000 B; deployment
  stripped 5,718,480/5,820,000 B; no revisions), `footprint-1798576786`
  `budget_verdict=yes`, all oom_kill=0. Explicit non-claims: group titlebar/
  groupbar visual decoration/animations/plugins, runtime `hyprctl`/Lua group
  dispatch, drag/mouse group visuals, multi-monitor/workspace-mode grouping,
  differential/physical/full certification; no diagnose schema change
  (`field_count=76`). See `docs/decisions.md` D198, `docs/evidence.md` D198
  and `docs/contracts.md` §99.
- **D199 follow-up — bounded stock pop-out window workflow:** pinned
  `bin/omarchy-hyprland-window-pop` reads `activewindow -j` `.pinned`/
  `.address` and drives one `hyprctl --batch` of closed
  `hl.dsp.window.float/ resize(absolute)/center|move(absolute)/pin/
  alter_zorder(top)/tag(+pop)` commands. Authority `core/wm.rs` now owns
  bounded floating-only pin state (visible on every workspace above
  tiled/floating/fullscreen, undimmed over special, preserved across
  worker recovery/lock), checked/clamped absolute floating size/move/center
  reusing D196 rect overrides, and floating `alter_zorder top|bottom`;
  `session/control.rs`
  exposes closed lock/no-WM/bounds-checked `omarchy-pin-window`,
  `omarchy-float-resize`, `omarchy-float-move`, `omarchy-float-center`,
  `omarchy-alter-zorder`; `omarchy-state` adds forward-compatible
  `window_pin=KEY,0|1` (4-field `window_meta` unchanged) and Hypr JSON
  emits truthful `pinned:true|false`. `hypr_ipc.rs` accepts only closed
  pin/absolute geometry/center/alter_zorder forms; `hyprctl` shim adds
  bounded non-JSON `--batch` dispatch (<=32 chunks, one `ok`/bounded error
  line per command, structural/mixed/oversized/too-many rejected) while
  preserving `-j --batch getoption`. Real proof: `working-day-court`
  `window_pop` PASS via real pinned script/private shim/real foot
  (`working-day-court-1798577966`/`-1798578295`, **25 PASS / 7 SKIP / 6
  BLOCKED / 0 FAIL across 38**; default `2,28,316x210`, explicit
  `42,62,196x116`, batch `6/6 ok`, exact unpop geometry/pixels, workspace
  visibility, worker SIGKILL, lock/malformed bounded), real SHM integration
  `hypr_ipc_window_pop_pin_geometry_zorder_and_batch`, pure WM and adapter
  unit tests. `test-1798578080` 651/0/50, `lua-adapter-court-1798578193`
  PASS, `omarchy-court-1798578199` 9/0, `lock-court-1798578292` 4/0,
  `wm-court-1798578294` 2/0, `capture-court-1798578295` 1/0,
  `budget-1798578355` PASS (authority 45,668/46,600; adapter Rust
  6,732/6,870; Lua shim 1,269/1,270; deployment 58,812/60,000; documented
  measured SLOC/Hypr binary revisions), `footprint-1798578353`
  `budget_verdict=yes`, all oom_kill=0. Explicit non-claims: stock legacy
  fallback dispatch forms, rule `pin=true` effects, visual decoration/
  animations, pointer drag/resize, multi-monitor pinned coordinates,
  arbitrary eval/dispatch, diagnose schema change (`field_count=76`),
  differential/physical/full certification. See `docs/decisions.md` D199,
  `docs/evidence.md` D199 and `docs/contracts.md` §100.
- **D200 follow-up — persistent Lua event callbacks, live queries and closed
  runtime dispatch:** the single external shim now executes `hl.on` for the
  closed single-output allowlist (`window.open`, `window.destroy`,
  `window.move_to_workspace`, `window.update_rules`, `window.active`,
  `window.fullscreen`, `workspace.special_active`, `workspace.created`,
  `config.reloaded`; pinned `unique_events=8 registrations=12`, deferred 11
  monitor/layer/startup events counted with reasons), with bounded
  registrations/callbacks, pcall-redacted errors, v2 monitor/workspace/window
  state projection and live `get_active_window`/`get_window`/
  `get_windows({tag|class|title})`/`get_workspace`/`get_workspace_windows`/
  `get_workspaces`/`get_active_workspace`/`get_active_monitor`/`get_monitors`/
  `get_monitor` queries (truthful empty/nil under lock/no-WM/absence; single
  `HEADLESS-1`). The adapter consumes the D208 generation-stamped bounded
  `omarchy-watch` long-poll feed only while event callbacks are registered (no
  watch/polling without callbacks; no 100 ms polling), baselines the first snapshot, emits ordered
  bounded diffs (64 events/poll, 64 queue depth), drops event callbacks under
  lock, swaps/cancels old callbacks on reload with one `config.reloaded`, and
  preserves baseline/state across worker SIGKILL. Closed callback dispatch
  extends `send_key_state` with `focus` and `window.tag/center/move/resize/
  float/fullscreen` (max 64 actions/callback) mapped to existing closed ctl
  commands with bounded lock/no-WM/unknown-window refusal; runtime
  `hl.exec_cmd`/`hl.workspace_rule`/`hl.animation` are counted ignored and
  `hl.config` remains `runtime_config_ignored`. Real proof:
  `lua-adapter-court-1798579868` PASS 2/2 (pinned qconsole/pop callbacks ok,
  live queries, real GTK3/Qt6/foot exact geometry/tags/pixels, reload cancel,
  lock refusal, worker SIGKILL baseline/state, hostile callback redacted) and
  `working-day-court-1798579825`/`-1798580033` **26 PASS / 8 SKIP / 6 BLOCKED
  / 0 FAIL across 40** (`lua_event_callbacks` PASS with exact
  `40,50,200x120`/`60,60,200x120`/timer `70,70,180x100` geometry and tags
  `d200-gtk,d200-qt,moved2,special,fullscreen,unfull`; honest
  `workspace_modes_callbacks` SKIP). `test-1798579976` 657/0/51,
  `usability-court-1798579814`/`-1798580056` PASS,
  `omarchy-court-1798579879` 9/0, `lock-court-1798579968` 4/0,
  `wm-court-1798579971` 2/0, `capture-court-1798579974` 1/0,
  `budget-1798580079` PASS (adapter Rust 7,747/7,920; Lua shim 1,768/1,810;
  deployment 59,827/61,100; Lua adapter 4,365,272/4,460,000 B unstripped and
  925,488/1,048,576 B stripped; deployment stripped 5,847,760/5,980,000 B;
  documented measured revisions), `footprint-1798580099`
  `budget_verdict=yes`, all oom_kill=0. Explicit non-claims: monitor/layer/
  startup/multi-output events, workspace-mode callbacks needing runtime
  `workspace_rule`, runtime `hl.config`/`exec_cmd`/`animation` effects,
  arbitrary Lua/commands/eval in authority, diagnose schema change
  (`field_count=76`), differential/physical/full certification. See
  `docs/decisions.md` D200, `docs/evidence.md` D200 and `docs/contracts.md`
  §101.
- **D201 follow-up — per-window opacity rules, opaque override and stock
  transparency toggle:** the closed shim rule allowlist now includes exact
  `opacity` forms (`"0.985 0.96"`, `"1 1"`, `"0.75 0.75"`, `"1.0 override
  1.0 override"`; 2-4 tokens, 0..=1, <=3 fractional digits, <=64 B) with
  `override` precedence; malformed values are counted `opacity` unsupported
  and never approximated. Pinned base install is 74 rule records with
  `rule_unsupported=47` (opacity supported, no opacity reason; D196 was 51);
  loading pinned `toggles/window-opaque.lua` adds rule 75 with the same 47
  unsupported. Authority `core/wm.rs` owns per-window active/inactive
  thousandths, independent `opaque` override (`1000/1000`, preserves rule
  values), bounded post-map tag re-evaluation (max 4 pending, token/
  generation/unlocked/window checks, preserves tag order/dynamic tags,
  recomputes rule tags/opacity, rejects overflow, no feedback loop) and
  `omarchy-set-window-opaque`; `session/surface.rs` selects active/inactive
  from D188 ordinary focus truth (lock/control-lock inactive, unlock preview),
  `session/status.rs` exposes `window_opacity=KEY,active,inactive,opaque`,
  and IPC v9/renderer/worker/GL compose and preserve opacity (XRGB dim+
  opacity, border, premultiplied ARGB, damage recompose, reuse equality,
  no opaque occlusion unless 1000). Adapter `protocol.rs`/`policy.rs`
  support optional tags on policy requests and 14-field opacity results;
  `hypr_ipc.rs`/`hyprctl.rs` add closed address-only `getprop` for
  `opacity`/`opacity_inactive` with exact `1`/`0`/trimmed decimal formatting
  and `hl.dsp.window.set_prop({prop="opaque", value="true|false|toggle"})`;
  `state.rs` parses bounded `window_opacity` and emits `window.update_rules`.
  Real pinned `bin/omarchy-hyprland-window-transparency-toggle` proof in
  `working-day-court-1798582997`/`-1798583024` (`window_transparency_toggle`
  PASS; **27 PASS / 10 SKIP / 6 BLOCKED / 0 FAIL across 43**): getprop
  0.985/0.96 -> opaque 1/1 -> restore 0.985/0.96, active 985/inactive 960/o
  opaque-source pixel oracles, real GTK tag re-eval 1000/1000 -> 985/960,
  window-opaque rule 1/1 undimmed, pinned inactive cycle, special dim+
  opacity exact, group active-member/roundtrip exact, worker SIGKILL,
  exact lock frame/script no-op/dispatch refusal/unlock frame restore.
  `compat_lua_adapter` real-SHM active/inactive/tag-eval/opaque/recovery/
  lock test, `hypr_ipc_adapter` getprop/set_prop real-shim test,
  `omarchy_commands` bounded control tests; `test-1798582877` 665/0/51;
  `budget-1798582927` PASS and `footprint-1798582963` `budget_verdict=yes`
  (documented measured revisions), all oom_kill=0. Explicit non-claims:
  window/layer blur, backdrop-filter and frosted-glass/`window-glassy.lua`
  visual effects are not rendered (`window_blur`/`window_glassy_toggle` SKIP;
  only closed opacity including `0.75 0.75` formatting unit-tested),
  monitor-relative/pin/idle/rounding/titlebar rules remain unsupported/
  counted, no diagnose schema change (`field_count=76`), no differential/
  physical/full certification. See `docs/decisions.md` D201,
  `docs/evidence.md` D201 and `docs/contracts.md` §102.
- **D203 follow-up — bounded `hyprctl reload` transaction and truthful
  `configerrors`:** pinned `omarchy-restart-hyprctl` (and its shell bar/dock
  `sync_glass` startup callers) plus pinned agent instructions for plain
  `hyprctl reload` + `hyprctl configerrors` are now closed through the
  external Hyprland adapter/`hyprctl` shim with no new crate/daemon/protocol
  version (v4) or diagnose schema change (`field_count=76`). The authority
  transaction is single-flight (`busy` on concurrent), bounded at a 4000 ms
  adapter deadline (5000 ms ctl waiter), asynchronous without blocking
  input/presentation/lock, refuses reload while locked while preserving lock
  state/isolation, requires connected+installed adapter, cancels on worker
  recovery/disconnect/replacement, and ignores/counts stale/malformed/late
  outcomes. The external real-Lua adapter runs its existing bounded
  candidate prepare/validate/atomic-install path on `reload <token>`,
  returning one closed `reload_ok <token>` or `reload_error <token>
  <reason>`, swapping atomically on acceptance (binding generation/count
  updates, old timer/callback cancellation, once-only `config.reloaded`)
  and retaining last-known-good runtime/bindings on rejection/timeout/
  malformed/hostile config; plain `configerrors` reports clean empty stdout
  or one bounded `config error: <code>` line with no config contents/secrets
  (`-j`/extra args rejected, `--instance` mismatch bounded nonzero). Real
  proof: `lua-adapter-court-1798585357` PASS 3/0 (real Lua 5.5.1 + real
  pinned config + real private-PATH shim + real foot rule/tag/input,
  malformed `lua_error`, hostile `lua_timeout` with 2 ms authority input,
  old timer/callback cancellation, worker SIGKILL preservation, locked
  reject with exact lock/input isolation, post-unlock reload) and
  `working-day-court-1798585952`/`-1798585991` PASS **28 PASS / 12 SKIP /
  6 BLOCKED / 0 FAIL across 46** (`hyprctl_reload` PASS, real startup
  `sync-glass` reloads, valid/malformed/restore, `configerrors` truth,
  `--instance 0`/match/wrong reject); `omarchy-court-1798586019` 9/0,
  `test-1798586121` 669/0/52, `budget-1798586206` PASS (authority
  46,480/47,050; adapter Rust 8,710/8,890 after measured revision;
  deployment 61,655/62,000; Lua adapter 4,515,168/4,610,000 B unstripped
  after measured revision), `footprint-1798586242` `budget_verdict=yes`, all
  `oom_kill=0`. Explicit non-claims: no `hyprctl eval`/`keyword`/arbitrary
  Lua or commands in authority; reload-guard eval pause/resume side effects
  and Python typing helper not run; no physical GPU/DRM/seat/login,
  multi-instance/multi-output or differential/full certification. This does
  not promote any gate above; drop-in compatibility remains OPEN/NOT MET. See
  `docs/decisions.md` D203, `docs/evidence.md` D203 and `docs/contracts.md`
  §104.
- **D204 follow-up — ordinary keycode pool and multi-phase agent text
  injection (supersedes D189 keycode/size details):** review found D189's
  temporary keymap used input keycodes `0x300+index` (XKB `0x308`+, above the
  conventional ≤255 range accepted by constrained clients such as Chromium),
  with one 64-character phase and no explicit structural-key reservation.
  D204 allocates from a **48-key ordinary typing pool** (`2..=13`,`16..=27`,
  `30..=41`,`43`,`44..=53`,`57`; XKB `10..=65`), reserves input 28/15 (XKB
  36 `<RTRN>`/23 `<TAB>`) with real Return/Tab keysyms in every phase keymap,
  and uses up to **9** ONE_LEVEL keymaps (432 distinct) inside one atomic
  authority operation; `\n`/`\t` map to reserved codes. `MAX_INPUT_TEXT_BYTES`
  64 -> 1024, `MAX_CONTROL_REQUEST_BYTES` 400 -> 4096 (line 4112), sequence
  indices ≥64 use `~`+two alphabet chars; unsupported controls/oversize/
  >432-unique reject explicitly before any delivery. Injection sends per-phase
  keymap + zero modifiers only to the focused connection's keyboards, delivers
  ordered press/release directly through `keyboard.key` (bypassing configured
  binding/global-shortcut/adapter/WM dispatch without mutating authority
  `InputState`), and restores the human keymap descriptor and real
  modifiers/held state on success/failure; lock/focus/no-target checks,
  worker-SIGKILL recovery and redaction are preserved. Responses keep
  `delivery`/`acceptance=unconfirmed`/`text_chars`, never application
  acceptance. Real read-back evidence: `usability-court-1798590010` PASS
  (`layouts=us,de,fr multiline=true multi_phase=130`) with real GTK3 3.24.52,
  new real GTK3 multiline `GtkTextView` fixture (`tests/fixtures/gtk_multiline.c`),
  Qt6 6.12.1 and foot 1.29.0 exact logs/PTY bytes incl. emoji and multiline;
  `working-day-court-1798589973` PASS 28/12/6/0 across 46; real unmodified
  Chromium 159.0.8154.112 `browser-court-1798589917` PASS 11/11
  (`agent_text_layouts=us,de,fr`, `agent_text_multi_phase=130`, BMP payloads
  exact); Chromium non-BMP emoji explicit
  **SKIP** (`U1F600` Chromium 159 host converter check failure inserts U+FE00;
  not claimed). Default `tests/text_input.rs` covers ordinary pool/phase
  boundaries, shortcut bypass with held Shift, lock/focus/no-target, worker
  recovery and redaction; `test-1798590055` 670/0/52,
  `budget-1798590143` PASS (authority 46,600/47,050; deployment 61,776/62,000;
  no budget ceiling revisions) and `footprint-1798590205`
  `budget_verdict=yes`. Protocol v7 and diagnose schema (`field_count=76`)
  unchanged; no new crate/dependency/package/browser image. This does not
  promote any gate above; drop-in compatibility remains OPEN/NOT MET. See
  `docs/decisions.md` D204, `docs/evidence.md` D204 and `docs/contracts.md`
  §105.
- **D205 follow-up — truthful lock/pid/config/devices/fullscreen:** review
  found `monitors -j` lacked authoritative lock state and lock-sensitive reads
  could use the adapter's cached snapshot; `clients`/`activewindow` hardcoded
  `pid:0`; `getoption`/`devices` returned fixed constants/US; and fullscreen
  flattened maximized into 0/2. D205 adds live `monitors` `locked`/
  `lockPhase` (bounded `err monitors unavailable` when authority is
  unreachable), accept-time `SO_PEERCRED` connection pids emitted as JSON
  `pid` and `layer_pid`/`window_pid` (real GTK3/Qt6/foot/Quickshell equality;
  mock/unverifiable honest 0), live authority `getoption` for all closed
  options (effective `general:gaps_out` int+css, `general:layout`, keymap
  layout/variant, truthful booleans/rounding; unknown options/layout/variant
  refused), installed-keymap `devices` layout/variant/active_keymap with
  bounded English/German/French/UK labels and honest empty for unknown
  keymaps, and exact `fullscreen`/`fullscreenClient` 0=None/1=Maximized/
  2=Fullscreen in JSON/state/Lua. Fresh bounded lab evidence:
  `hypr_ipc_adapter` 12/12 (real input-source compiled `de(nodeadkeys)`/`fr`,
  gaps=10 getoption, real pids/fullscreen, cached-after-quit bounded errors),
  `usability-court-1798591244`/`-1798591262`/`-1798591271` PASS,
  `working-day-court-1798591712`/`-1798592325` PASS 28/12/6/0 across 46,
  `omarchy-court-1798592113` PASS 9/0 (real shell layer pid, monitor lock,
  pinned-config panel 399/-79 vs default 394/-74), `lock-court-1798592213`
  4/0, `wm-court-1798592217` 2/0, `capture-court-1798592221` 1/0,
  `lua-adapter-court-1798592196` 3/0, `test-1798592628` 672/0/52,
  `budget-1798592486` PASS, `footprint-1798592522` `budget_verdict=yes`
  (deliberate measured ~2% ceiling revisions for adapter Rust 9,003/9,190,
  deployment 62,150/63,400 SLOC, adapter/Hyprland/deployment bytes), all
  `oom_kill=0`, `memory.max=17179869184`, `field_count=76`. Lock court passes
  4/0 with no lock failure reproduced; an unrelated cumulative-accepted race
  in `omarchy_court` was corrected to non-regression with unchanged active
  connection ids. Non-claims: no physical device enumeration/layout switching,
  bounded keymap marker recognition only (custom keymaps unknown), cached
  `clients`/`layers`/`workspaces` are not lock evidence, no full shell/
  drop-in certification; gate remains OPEN/NOT MET. See `docs/decisions.md`
  D205, `docs/evidence.md` D205 and `docs/contracts.md` §106.

**D206 reload boundary audit update:** reload commit and adapter runtime
activation are now distinct protocol v5 boundaries (`hello 5`, `ok stage` /
`activate` / authority `ok install gen=G` / `active I R`). Authority stages
validated candidates without active mutation, commits atomically only after
adapter activation request, rolls back all pre-commit failures to
last-known-good and reports post-commit activation acknowledgement loss as
explicit `committed_activation_failed` (ctl result, status phase/partial/
cause/counters and `configerrors`), never a plain rejection. Deterministic
fake-adapter fault matrix and real Lua lab-hook faults (`prepare_error`,
`staged_error`, `staged_exit`, `committed_exit`) prove rejected reloads keep
old bindings/WM state, `config.reloaded` fires once only on accepted
activation, worker SIGKILL in committed phase completes on late `active`, and
reconnect converges. Fresh 16 GiB evidence: `lua-adapter-court-1798594033`
4/0, `working-day-court` passes 28/12/6/0, `omarchy-court-1798594242` 9/0,
`lock-court` 4/0, `wm-court` 2/0, `capture-court` 1/0, `usability-court` ×2,
full `test-1798593965` 673/0/53, `budget-1798594389` PASS,
`footprint-1798594457` `budget_verdict=yes`, all oom_kill=0, diagnose schema
unchanged (`field_count=76`). See `docs/contracts.md` §107, `docs/decisions.md`
D206 and `docs/evidence.md` D206.

**D207/D208 adapter transport audit update:** D207 makes Hyprland `reload` a
bounded nonblocking pending transaction; D208 replaces both adapters' 100 ms
state polling with the bounded generation-stamped `omarchy-watch` long-poll
feed (`50..=2000` ms, one pending watch per connection, 8-connection cap,
timer-hook deadline, generation wake, full-close cancel, unchanged 32 KiB cap,
`omarchy-state` byte-compatible with `state_generation=N` on watch responses).
Title/app_id/pointer-coordinate changes now advance the authority generation
in addition to existing state transitions. Measured pre/post at D207 HEAD:
Hyprland event latency 95/101 ms → 2/5 ms and idle CPU/context switches
1,570,773 ns / 348 → 0 / 0 per 1000 ms; Lua adapter+child 101 ms → 2 ms, idle
CPU 1,897,977 ns → 149,582 ns and switches 47 → 20 per 1000 ms; no-callback
Lua `control_accepted_delta=1` over 2300 ms. Fresh 16 GiB lab:
`lua-adapter-court-1798597598` 6/0, `test-1798598032` 679/0/55,
usability ×2/working-day ×2 28/12/6/0/omarchy 9/0/lock 4/0/wm 2/0/capture 1/0,
`budget-1798598129` PASS, `footprint-1798598196` `budget_verdict=yes`, all
`oom_kill=0`, `field_count=76`; deliberate measured ~2% ceiling revisions
(adapter Rust 9,721/9,900, deployment 63,478/64,700, Lua unstripped
5,686,584/5,800,000 B, Hyprland 2,598,208/2,650,000 B and 645,336/660,000 B,
deployment stripped 6,085,792/6,210,000 B). Ordered event semantic contracts
and lock/reload/recovery behavior are unchanged. See `docs/contracts.md` §109,
`docs/decisions.md` D208 and `docs/evidence.md` D208.

**D209 window-rule expression and pin audit update:** the closed shim rule
surface now includes the pinned monitor/window-relative `size`/`move`
expressions and boolean `pin` (20-field rule record with escaped `size_expr`/
`move_expr`/`pin`; legacy 6/16/17/19 accepted; literal integer pairs
unchanged; malformed envelope/values still counted by closed reason). The new
pure adapter `rule_expr.rs` evaluator accepts only the documented bounded
arithmetic grammar over `monitor_w/h`/`window_w/h`, min/max, unary and
parentheses (≤64 bytes/≤64 tokens/≤16 depth, ≤9+9 digit decimals, no unknown
names/division by zero/non-finite), uses deterministic round-half-away-from-
zero (explicit approximation pending a live differential reference), resolves
size before move with `window_w/h` from resolved size (0/0 absent) and
validates 1..=4096 / ±16384. Policy requests carry strict monitor logical
dimensions on 8/9 fields (legacy 6/7 fail closed with bounded
`missing_monitor` rejection), results emit 15 fields with `pinned` (legacy
12/14 default false), and authority `WindowPolicy.pinned` applies only when
floating. Pinned base config is now **74 rules/36 unsupported** (from 47:
`size_expression:3`, `move_expression:5`, `pin:3` removed; remaining full
reason list in `docs/contracts.md` §110), pinned+7 closed rules is 38 with no
pin/expression/opacity reason, and `window_rule_unsupported` stays an honest
SKIP for idle_inhibit/keep_aspect_ratio/no_dim/no_anim/no_blur/no_shadow/
no_screen_share/no_focus/rounding/stay_focused/suppress_event/workspace,
xwayland/content/float/fullscreen/pin matches, workspace modes and
plugin/titlebar fields. Real pinned proof in
`working-day-court-1798600137`/`-1798600167` PASS **29/12/6/0 across 47**
(`window_rule_expressions`: real unmodified pinned config + Lua 5.5.1 +
external Hyprland adapter + real GTK3/foot, `WebcamOverlay-small` outer
`242,157,38x43`/inner `244,159,34x39` border 2, `pinned:true`/`floating:true`,
`no_initial_focus`, workspace-2 exact pixels with foot hidden, worker-SIGKILL
preservation, `rule_unsupported=36`). Validation:
`test-1798600265` 684/0/55, `lua-adapter-court-1798600022` 6/0,
`omarchy-court-1798600043` 9/0, `budget-1798599934` PASS,
`footprint-1798600197` `budget_verdict=yes`, all oom_kill=0,
`field_count=76`; deliberate measured adapter Rust ceiling 9,900 -> 10,400
(10,206 measured) after consolidation; no live differential reference,
multi-output/scaling, workspace modes, arbitrary Lua/eval in authority or
physical/drop-in claim. See `docs/contracts.md` §110,
`docs/decisions.md` D209 and `docs/evidence.md` D209.

**D210 workspace-mode and eval-socket audit update:** the external Lua adapter
adds a private bounded `lua-eval.sock` (validated absolute euid-owned
owner-only runtime dir, stale same-uid socket unlink with symlink/dir/
non-socket checks, `0600`, nonblocking poll integration, same-uid
`SO_PEERCRED`, one connection, ≤128-byte printable line, bounded replies,
clean-exit/`Drop` removal). Grammar is strict `workspace_mode <1..10>
<dwindle|floating|scrolling>`; scrolling is refused before any invoke
(`err unsupported_layout`), locked/no-WM/missing snapshot `err locked`, busy
`err busy`, malformed `err malformed`, timeout `err timeout` with runtime
kill, runtime death `err runtime_ended`, reload `err reload`. Accepted
invokes send `state` + strict `invoke <seq> workspace_mode <ws> <mode>` with
a 1000 ms deadline while still forwarding action lines and holding queued
callbacks/events/timers; the shim captures `o.workspace_mode`, runs it under
`in_callback=true`/action count 0/`pcall`, and emits redacted `invoked <seq>
ok|error|unavailable`. Runtime `hl.on` allowlisted registration emits
`on <event> <id>` and updates the watch feed events; runtime
`hl.workspace_rule` accepts only the closed pinned dwindle no-op
(`workspace_rule_dwindle`); window dispatch accepts `relative=false`
absolute resize/move and relative move (`action window move_rel`, ±1024).
New closed authority `omarchy-float-move-rel` validates WM/unlocked/id/
floating/non-fullscreen/±1024, keeps `(0,0)` a no-op, reconstructs the outer
floating rect via `Wm::floating_outer_rect_for` (rect_for + per-window
border), checks ±16384 and reuses clamped `SetFloatPosition`. The `hyprctl`
shim accepts only the exact pinned single-line saved-layout template
alongside the unchanged focus template, validates the runtime dir and socket
collisions, forwards with 1500 ms/128-byte bounds, returns exit 0/empty
stdout on `ok` and bounded `eval rejected: ...` otherwise, with no Lua/shell
spawn or `.socket.sock` protocol change. Real pinned proof:
`working-day-court-1798602249`/`-1798602725` PASS **30/12/6/0 across 48**
(`workspace_modes_runtime`: real pinned toggle/current/default, saved
`1.lua`, reload gen 6->7, existing foot outer `58,38,204x163`/inner
`60,40,200x159` with both mode tags/floating and `clients -j` truth, second
foot arranged by runtime `window.open`, worker-SIGKILL preservation, locked/
scrolling/malformed bounded refusals without file/state mutation, unlock
resume and exact dwindle split `12,12,141x216` + `167,12,141x216`;
honest `workspace_modes_scrolling` SKIP). Validation: `test-1798602798`
690/0/55, `lua-adapter-court-1798602859` 6/0, `omarchy-court-1798602878`
9/0, `budget-1798602668` PASS, `footprint-1798602720`
`budget_verdict=yes`, all oom_kill=0, `field_count=76`; deliberate measured
revisions adapter Rust 10,400 -> 11,050 (10,837), Lua shim 1,835 -> 1,935
(1,896), deployment 64,700 -> 66,000 (64,708), Lua adapter binaries
5,800,000/1,048,576 -> 6,080,000/1,100,000 B. Scrolling/other non-dwindle
layouts, dynamic runtime window rules, first-frame open rules/cascade,
runtime `hl.config`/shadow/opacity visual effects, titlebars, default-setter
side effects and multi-output remain deferred/OPEN; no differential,
physical or drop-in claim. See `docs/contracts.md` §111,
`docs/decisions.md` D210 and `docs/evidence.md` D210.

**D212 stock interaction defaults audit update:** the external Hyprland IPC
adapter's `monitors_json` now projects live authoritative lock state into
Hyprland-compatible `solitaryBlockedBy` (`["LOCK"]` when the parsed snapshot
has `locked` or `lock_phase` != `unlocked`, i.e. `engaging`/`locked`/`lost`;
`[]` when unlocked) while retaining Pikes' additive `locked`/`lockPhase`
fields. `state.rs` already parsed `locked`/`lock_phase` with the invariant
`locked == (lock_phase != "unlocked")` and accepted `lost`; every `j/monitors`
request already fetches a fresh authority snapshot, so unlock/lost/worker
recovery are never stale. The real unmodified pinned
`/usr/share/omarchy/bin/omarchy-hyprland-session-locked` script through the
real private-path `hyprctl` shim and `pikes-compat-hypr` exits 1 unlocked, 0
active lock, 1 after unlock, 0 after a real `pikes lock-client` process
SIGKILL (phase `lost`), and 0 after worker SIGKILL in `lost`. Authority
pointer routing (`src/session/wayland.rs`) keeps one focus mechanism: button
presses on ordinary tiled/floating WM roots and stock `follow_mouse=1` hover
into a different root call the existing atomic
`wm_handle_command(WmCommand::FocusWindow(root))`; guards require WM enabled,
unlocked session, no held pointer buttons/drag, no focus grab, no keyboard
layer focus (exclusive/on-demand), no topmost grabbing popup and a visible WM
root. Layer click-focus/restore, popup/grab semantics and authenticated
target-bound agent input are unchanged; no pointer warp/drag/border is added.
Seat repeat constants are stock pinned `default/hypr/input.lua`
`repeat_rate=40`/`repeat_delay=250`, shared by `wl_keyboard.repeat_info` and
the authority repeating-binding scheduler (`BINDING_REPEAT_DELAY_MS=250`,
`BINDING_REPEAT_INTERVAL_MS=25`); unbound application keys receive one
authority press/release and repeat client-side, while repeating bindings are
consumed with no duplicate/leaked events and stop on release/lock/unlock/
generation. `ModifierMap::from_keymap` derives the Num Lock real-modifier
mask from the installed keymap's `key` declaring `Num_Lock`/`0xff7f` and its
`modifier_map` (standard Mod2=16, 0 if absent; no layout database), and
`apply_default_numlock()` sets the locked bit at startup, before re-sending
keymaps/modifiers after an accepted keymap install, and for new keyboards;
explicit broker/input-source `modifiers` updates still own the full state and
can toggle Num Lock off/on, and status `modifiers_active` excludes locked
state. Real pinned lab proof: `working-day-court-1798613780`/`-1798614019`
PASS **32/12/6/0 across 50** (`lock_reporting` exits `1/0/1/0` and worker-
recovery exit 0, `pointer_focus` real typed `abcdf`, `numeric_keypad
default_numlock=on` exact digit/navigation/re-enable bytes);
`usability-court-1798613767` PASS (`key_repeat` first repeat 251 ms, 6
repeated bytes, stop on release); `layer-court-1798613812` 2/0;
`lock-court-1798613815` 4/0; `lua-adapter-court-1798613819` 6/0;
`omarchy-court-1798613839` 9/0; `test-1798614358` 690/0/55;
`budget-1798613928` PASS and
`footprint-1798614016` `budget_verdict=yes` with all ceilings unchanged,
oom_kill=0, `field_count=76`, deps 64/70/125. Non-stock `follow_mouse`/
`mouse_refocus` values, runtime `numlock_by_default` configuration, mouse
drag/border, cursor policy, layout metadata/`switchxkblayout`, scrolling
layouts, multi-output and any differential/physical/drop-in claim remain
OPEN/not made. See `docs/contracts.md` §112, `docs/decisions.md` D212 and
`docs/evidence.md` D212.

**D213 truthful Lua acknowledgements, eval deadline and rule dimension audit update:** the external Lua adapter now records closed per-invocation `ActionCounts` (`accepted`/`rejected`/`uncertain`) on the single pending call, classifying authority `ok`/deliberate no-op as accepted, bounded non-`ok` authority responses plus local validation/unknown or invalid window/workspace/locked precheck, malformed runtime action lines and shim `action_rejected` as rejected, and ctl transport errors/timeouts or runtime loss mid-invoke as uncertain. The eval client receives only a closed truthful token (`ok`, `err rejected`, `err partial`, `err lua_error`, `err uncertain`, `err partial_uncertain`, `err timeout_uncertain`, `err cancelled`, plus existing `err busy|locked|unsupported_layout|runtime_unavailable|runtime_ended|unavailable|malformed|timeout`); `workspace_mode` logs bounded `result=... accepted/rejected/uncertain` summaries and ordinary callbacks keep their protocol with a bounded summary only when operations occurred. The `hyprctl` eval shim succeeds only on exact `ok`, so the unmodified pinned workspace layout toggle writes no saved mode file after rejected/partial/uncertain/timeout/cancelled eval; no atomic rollback of applied authority operations or external Lua filesystem effects is claimed. One eval client now carries a 300 ms accept-to-complete receive deadline checked in `service_eval` and `next_poll_timeout` (no busy-spin): expiry logs `eval_request_rejected reason=receive_timeout`, best-effort replies `err timeout` and closes/clears; EOF/disconnect logs `reason=disconnect` and clears cleanly; malformed/oversize/trailing remain `err malformed`; idle adapter adds no wakeup. `rule_expr::ExprVars` stores optional window dimensions and reading `window_w`/`window_h` while unknown returns `WINDOW_SIZE_UNKNOWN` instead of zero; `policy.rs` resolves size first, uses resolved size or actual dims for move, and emits the optional 16th `deferred` result flag only when unknown dimensions blocked a property. Authority policy requests are 10/11-field with strict `- -` unknown or real inner logical dimensions from `Wm::rect_for` (legacy 8/9 accepted as unknown; legacy results 12/14/15 accepted); post-map/tag/deferred eval carries real dimensions and one bounded deferred post-map apply via `Wm::apply_window_rule_placement` requires window presence, unlocked session, same generation/connection/workspace, otherwise increments explicit `adapter_policy_unsupported`; pre-map never guesses a zero-derived coordinate. Real pinned lab proof: `working-day-court-1798615765`/`-1798615805` PASS **34/12/6/0 across 52** (`window_rule_deferred` real foot pre-map `deferred=1 window=-`, post-map `deferred=0 window=213x160`, final geometry `67,10,213x160`, configured `213x160`, zero-window coordinate absent, worker SIGKILL preserved; `workspace_mode_ack_truthful` invalid action `err rejected` bounded with stock toggle saving no mode file; D209/D210 scenarios retained); `lua-adapter-court-1798615470` 6/0; `usability-court-1798615485` PASS; `omarchy-court-1798615615` 9/0; `lock-court-1798615702` 4/0; `test-1798615918` 694/0/55; `budget-1798615837` PASS and `footprint-1798615906` `budget_verdict=yes` with deliberate measured authority 47,621/48,500 and adapter Rust 11,154/11,400 SLOC revisions and no other ceiling change, oom_kill=0, `field_count=76`, deps 64/70/125. No atomic rollback, live differential Hyprland geometry/rounding reference, dynamic runtime window rules/open rules, scrolling/non-dwindle layouts, multi-output or physical/drop-in claim is made. See `docs/contracts.md` §113, `docs/decisions.md` D213 and `docs/evidence.md` D213.

**D214 runtime named window rules and stock open-rule audit update:** the external Lua rule engine now supports `workspace` match (`1..=10` exact slots or `r<a-b>` with `1..=10` endpoints; numeric ids converted; special/named workspaces and large ranges such as `r[1-2147483647]` rejected/counted as `match_workspace`), `modal` boolean match (`modal=false` matches ordinary toplevels truthfully; `modal=true` matches nothing; invalid `match_modal` counted), `negative:` class/title/initial_title patterns (`RuleMatcher` inverts whole-string matches; empty/nested/invalid rejected; existing bounded `(?:...)` groups and 8,192-step budget unchanged; rule pattern node limit 2,048 inside 1,024-byte bound while direct `Matcher` stays 512), named `name` (1..=64 ASCII `[A-Za-z0-9_.-]`) + `enabled` replace/disable/remove semantics, and a backward-compatible 26-field shim rule line appending `name`/`enabled`/`match_workspace`/`match_modal`/`size_expr_raw`/`move_expr_raw` (legacy 6/16/17/19/20 accepted; rule fields bounded 1,024 after unescape). String `size`/`move` pairs are accepted as two whitespace-separated expressions (`<=128` total, `<=64` each, strict grammar/no controls) parsed by `rule_expr::parse_expression_pair` consuming two expressions and evaluated by the existing deterministic size-before-move round-half-away-from-zero evaluator; malformed string shapes count `size_expression`/`move_expression` unsupported. Runtime `hl.window_rule` during callback/loaded accepts only named add/replace/`enabled=false` operations via the same closed rule encoding (bound `<=4096` bytes), rejects/logs invalid name/enabled/match/shape/large shapes, ignores/counts anonymous runtime rules (so `set_up_floating` calls never add rules), and `pikes-compat-lua.rs` updates its in-memory compiled rule vector by name (replace/disable/missing no-op, compile errors/overflow rejected, `MAX_WINDOW_RULES=512`, bounded logs). No authority message or rollback is claimed; updates affect subsequent pre-map and tag evaluations until reload replaces the rule set from the new load report. Real pinned `workspace-modes.lua` proof: `working-day-court-1798632147`/`-1798632175` PASS **34/12/6/0 across 52** (`workspace_modes_runtime`: saved `1.lua` load report 78 rules/38 unsupported, first new foot first-frame outer `58,38,205x163`/inner+configured `60,40,201x159` with `omarchy-mode-opened*`+floated+workspace tags, cascade-1 outer `94,74,205x163`/inner `96,76,201x159`, runtime rule replaced `rules=78` then dwindle disabled `rules=77` with post-dwindle opened window tiled, reload cascade reset documented, worker/lock/malformed/scrolling-refusal paths retained; D209 74 rules/36 unsupported unchanged); `lua-adapter-court-1798632129` 6/0; `usability-court-1798632203` PASS; `omarchy-court-1798632215` 9/0; `lock-court-1798632309` 4/0; `test-1798632073` 700/0/55; `budget-1798632314` PASS and `footprint-1798632322` `budget_verdict=yes` with deliberate measured adapter Rust 11,497/11,800 and Lua shim 2,022/2,100 ceiling revisions and no other ceiling change, oom_kill=0, `field_count=76`, deps 64/70/125. Remaining gaps (other rule properties/match keys, special workspaces/large ranges, runtime config/shadow/opacity/titlebars, scrolling/non-dwindle layouts, live differential Hyprland rounding reference, multi-output and physical/drop-in) stay OPEN/not claimed. See `docs/contracts.md` §114, `docs/decisions.md` D214 and `docs/evidence.md` D214.

**D215 startup hooks, bounded events, applied `hl.env` and runtime `exec_cmd` audit update:** the external Lua adapter event allowlist, load/runtime registration and shim argument construction now include `hyprland.start`, `layer.opened`, `layer.closed`, `monitor.added`, `monitor.removed`, `monitor.layout_changed`, `monitor.focused` and `workspace.move_to_monitor`. Arguments are truthful and bounded: no arguments for `hyprland.start`/`monitor.layout_changed`, `{namespace,key}` from hex payload for layer events, live snapshot monitor object for added/focused, `{name,description}` for removed, existing workspace+monitor for `workspace.move_to_monitor`; absent single-output focus/move transitions are never synthesized. Pure `state::diff_state_events` emits layer opened/closed for mapped/unmapped or namespace-changed layers, `monitor.layout_changed` on output geometry/scale/usable-area/mapped-layer-signature change, `monitor.removed`+`monitor.added` on output-name change, and closes mapped layers on session change, preserving bounded ordered queues/drop accounting/lock suppression. On the first successful adapter install only, after the watch snapshot is available, the adapter enqueues `monitor.added` then `hyprland.start`; reload commits only `config.reloaded`; a reconnecting adapter is documented as a fresh config load. `hl.env(name,value)` is validated (name regex <=64, printable value <=512, no controls/DEL, <=64 entries/4096 total, duplicate replace), reported by load/runtime `env` records (hex values), invalid/limit calls counted `env_rejected` without failing install, stored per installed runtime/config, atomically swapped on commit, retained last-known-good on rejection, applied only to adapter-spawned alias/runtime children via explicit `Command::envs`, cleared at process exit and logged by name only (never value). Runtime `hl.exec_cmd`/`hl.dispatch(hl.dsp.exec_cmd(...))` accepts a printable 1..=1024-byte command, emits `action exec_cmd <hex>`, rejects/counts non-empty options and invalid/control commands, and the adapter spawns `/bin/sh -c` with state/lock refusal, `MAX_CHILDREN=16`, process group 0, null stdio, installed env, bounded outcome logging (no command contents) and accepted/rejected action accounting; load-time `hl.exec_cmd` stays recorded-only; all children are reaped and process groups killed on graceful exit/`Drop`. Court isolation uses a private Omarchy root mirror with recording stubs only for the pinned autostart command names (`sleep` intercepts only exact `sleep 2`, stock files untouched); composite working-day/omarchy/usability fixtures assert the stubs ran once and no duplicate shell. Real pinned proof: `lua-adapter-court-1798633763` (7/0, `d215-startup`: envs=19 env_rejected=0, 9 autostart commands in verified order, 14 stubs, reload_replay=no); `working-day-court-1798633781`/`-1798633811` 34/12/6/0 across 52; `usability-court-1798633840` PASS; `omarchy-court-1798633851` 9/0; `lock-court-1798633940` 4/0; `test-1798633697` 706/0/56; `budget-1798633944` PASS; `footprint-1798633949` `budget_verdict=yes`; all oom_kill=0, `field_count=76`, deps 64/70/125; deliberate measured adapter Rust 11,827/12,200, Lua shim 2,129/2,200, deployment 65,914/67,500 SLOC/line and Lua-adapter/deployment binary ceiling revisions with all other ceilings unchanged. Remaining open: multi-output monitor focus/removed and workspace.move_to_monitor emission, authority-end monitor removal, `exec_cmd` placement options, runtime workspace_rule/config/animation effects, arbitrary Lua/commands in authority, physical/drop-in and differential certification. See `docs/contracts.md` §115, `docs/decisions.md` D215 and `docs/evidence.md` D215.

**D217 Performance Atlas baseline evidence-surface update:** `./lab/run
perf-baseline` establishes the first Pikes-only whole-deployment baseline court
(`perf-baseline-1798635120`/`-1798635125` PASS, release, software-headless
320x240) over the real pinned config + external Lua/Hyprland adapters + real
GTK3/foot clients with correctness oracles first (config 230/84/95/51 as
measured at D217; D227 current truth 232/86/95/51 skipped 20, 14
startup stubs once, disjoint geometry, exact frame rect, GTK `entry=a`,
broker/ctl/agent input, reload gen 1->4, `ppm_p6` captures) and verified
same-session process-tree PSS/RSS/USS (totals 32,985/46,888/26,572 and
32,684/46,972/25,956 KiB), idle 661,467/20 and 793,056/20 ns/ctx, timing
distributions and 4,800 B changed / 60,900 B damage / 307,264 B full-frame
write pixel baseline. No production behaviour or gate changed; paired
Hyprland comparison remains BLOCKED and physical/input-to-photon claims absent.
Fresh lab: `test-1798635061` 711/0/57, `working-day-court-1798635132`
34/12/6/0 across 52, `lua-adapter-court-1798635163` 7/0, `omarchy-court-
1798635180`/`-1798635297` 8/9 with different pre-existing timing-sensitive
real-shell oracle failures (reported, not hidden), `budget-1798635401` PASS,
`footprint-1798635414` `budget_verdict=yes`, `oom_kill=0`, `field_count=76`,
deps 64/70/125. See `docs/contracts.md` §116, `docs/decisions.md` D217 and
`docs/evidence.md` D217.

**D219 monotonic manifest, Hyprland IPC ordering and three-boundary perf audit
update:** the working-day court now consumes the versioned monotonic manifest
`lab/compat-requirements/working-day-manifest.tsv` and validates exact scenario
set, no duplicates/unknown/missing, per-scenario minimum rank, required PASS,
honest reasons, fail=0, summary consistency and bounded duration instead of
count-based incompleteness assertions (52 scenarios, 34/12/6/0; pure parser/
validator test). The intermittent real-shell dock disappearance was traced to
a Quickshell stale `j/clients` response re-parsed after `closewindow`
(transient wl-clipboard toplevel resurrected, dock `occupied` true and tucked,
bar-only pixels); the external `pikes-compat-hypr` adapter now orders watch
state before requests and gates event flush on a bounded 250 ms response-drain
state, with deterministic delayed-write and unconsumed-response regression
tests; five consecutive final `omarchy-court` runs (`1798652048`,
`1798652136`, `1798652229`, `1798652320`, `1798652420`) are 9/0 PASS and the
strict pixel/focus oracles are unchanged. `tests/perf_baseline.rs` and
`tests/common/perf.rs` now dynamically discover/classify descendants including
the persistent Lua interpreter and report Authority/Complete compositor/
Complete desktop boundaries (authority 4,165/6,348/3,064 and 4,188/6,336/
3,120 KiB; compositor 10,588/18,380/8,140 and 10,774/18,636/8,372 KiB;
desktop workload clients only 34,253/49,672/27,556 and 34,434/49,856/27,780
KiB; Lua interpreter 1,519/2,828/1,352 and 1,521/2,820/1,352 KiB; idle
compositor 238,874/20 and 222,807/21 ns/ctx; cgroup sampled peaks 41,926,656/
42,520,576 B; oom_kill 0) with no equality claim and no Quickshell/Omarchy
service claim. `test-1798651900` 826/0/57; `working-day-court-1798651983`/
`-1798652012` 34/12/6/0; `perf-baseline-1798651966`/`-1798651975` PASS;
`budget-1798651878` PASS (Hyprland adapter 2,649,024/2,650,000 B unstripped,
652,280/660,000 B stripped; no budget revision); `footprint-1798652608`
`budget_verdict=yes`, deps 64/70/125, `field_count=76`. No authority/renderer/
diagnose-schema change; paired Hyprland comparison remains BLOCKED. See
`docs/contracts.md` §117, `docs/decisions.md` D219 and `docs/evidence.md`
D219.

**D221 bounded fair Hyprland IPC reactor, seven-way manifest and accounting
audit update:** `src/bin/pikes-compat-hypr.rs` now uses nonblocking `poll(2)`
POLLIN/POLLOUT request/event state machines with bounded fairness budgets,
queues and explicit deadlines (500 ms receive/admission, 40 ms unknown-request
settle, 1000 ms response write, 250 ms post-write drain, 4 KiB accepted-socket
`SO_SNDBUF`), removes the D219 global 250 ms response-drain barrier and the
blocking 500 ms write/2 s completeness stalls, disconnects stalled silent/
partial clients, evicts or explicitly rejects at the 16-request ceiling
(`request_evicted reason=connection_ceiling` / `err overloaded`) and bounds
event subscribers (ceiling 8, 64 KiB queue, fair POLLOUT flush, drop/reject
markers with healthy-subscriber and reconnect recovery). The Quickshell
phantom-toplevel consistency hold is now narrow per-`SO_PEERCRED`-pid, anchored
at a fixed 250 ms deadline never extended by overlapping requests, never
holding other processes, cleared only when queued events are flushed; closure
is documented as a bounded proxy, not a protocol acknowledgement. Under two
overlapping slow readers the unrelated event subscriber's latency is baseline
median 117 us/worst 161 us vs stress median 243 us/worst 395 us (all 5 stress
events delivered during the 420 ms storm), versus pre-fix D219 baseline
99/121 us vs stress 340,002/340,025 us (0/5; intentionally failing
`shell-1798657220`; fixed artifact `test-1798658295`). `tests/hypr_ipc_adapter.rs`
is 27/0 with stalled/fragmented/half-closed/large-response/overload/event-
saturation stress cases and retained D219 race regressions; three consecutive
`omarchy-court` runs `omarchy-court-1798657978`/`-1798658061`/`-1798658147`
are **9/0 PASS** with strict real-shell oracles unchanged. The working-day
manifest is v2 with seven-way classification and orthogonal implementation/
environment fields (`verified_parity=0 implemented=34 partial=3 missing=5
environment_blocked=8 unverified=2 not_applicable=0` across 52;
`theme_live_apply` = Missing + Environment blocked), a monotonic promotion gate
(PASS under SKIP/BLOCKED minimum rejected, unknown/inconsistent classification
rejected, regression rejected), and the non-PASS real-manifest assertion
removed; `working-day-court-1798657901`/`-1798657933` PASS 34/12/6/0 across
52. Perf accounting renames the third boundary to **Compositor + application
workload** (Quickshell/Omarchy services not launched), labels sums as a
conservative aggregate of per-role maxima with a separate single-pass sample,
and preserves cgroup side-by-side reconciliation without equality claims
(`perf-baseline-1798657962`/`-1798657972` PASS). Unstripped binary size is now
a non-gating diagnostic; stripped sizes/SLOC/deps/RSS/idle/allocations/pixel
movement/latency remain strict (adapter Rust 12,593/12,850, deployment
66,680/68,000, Hyprland stripped 683,368/697,000 B, unstripped diagnostic ref
3,035,000 B; authority 47,621/48,500 unchanged). Validation: `test-1798658295`
888 passed/0 failed/57 ignored executions (780 unique contracts = 723 passed +
57 ignored; 3 shared perf tests execute in 56 targets),
`usability-court-1798658259` PASS, `lock-court-1798658271` 4/0,
`lua-adapter-court-1798658276` 7/0, `budget-1798658241` PASS,
`footprint-1798658256` `budget_verdict=yes`, deps 64/70/125, `field_count=76`,
all oom_kill=0. No authority/renderer/worker/Lua-adapter/dependency/image/
schema change; paired Hyprland comparison remains BLOCKED. See
`docs/contracts.md` §118, `docs/decisions.md` D221 and `docs/evidence.md`
D221. D223 subsequently deletes the speculative framing machinery in favour of
Hyprland `readRequest()` drain-to-EAGAIN/EOF semantics, replaces the 16-request
fixed rejection ceiling with explicit kernel listen backlogs plus 128 active
slots and bounded eviction/overload, adds the overlapping-request/own-event
hold regression, and explicitly tests/documents the residual synchronous
authority stall; D221 statistics are corrected to 8 baseline / 5 contention
samples, p95=max, assertion worst<150 ms, median-to-median ~1,399x (not 861x
median-to-max). See `docs/contracts.md` §119, `docs/decisions.md` D223 and
`docs/evidence.md` D223.

**D224 protocol-level classification and IPC coverage audit update:** the
working-day manifest now records `idle_inhibitors_and_logind` as `Partial` /
`Partial` / `Environment blocked` (native `ext-idle-notify-v1` v2 and, since
D233, standard `zwp_idle_inhibit_manager_v1` v1 surface-bound idle inhibition
Implemented in their own protocol scopes; logind/PAM inhibitor/sleep/
authentication integration Missing), `screenshot_and_capture_tools` as `Missing` / `Missing` /
`Environment blocked` (standard `wlr-screencopy`/`ext-image-copy-capture`
protocol and stock screenshot workflow Missing; native Pikes capture Implemented
only in native scope), and `physical_gpu_drm_seat_login` as `Missing` / `Missing`
/ `Environment blocked` (production seat/login and full logind/PAM integration
Missing, not merely hardware unverified). Disabled-by-default stock-selectable
features remain required deferred capabilities, never excluded. Two source-
evidenced exclusions in `requirements-v3.tsv` are reclassified to
`required_app_interop` (`protocol.hyprland_toplevel_export_manager_v1` for the
stock-selected preview share picker, `protocol.zwlr_virtual_pointer_manager_v1`
for Omasnap scrolling capture; pinned package versions still unverified), while
the full ~244-entry exclusion re-audit remains open. IPC request coverage is
tracked in `lab/compat-requirements/ipc-request-coverage.tsv`: D221 reviewer
baseline 36/65 answered (55.4%, 29 remaining) retained with its source and
acceptance-is-not-parity caveat; independently verified Hyprland 0.57.2 socket1
source inventory (commit `11cbc6c`, `src/ipc/s1/Commands.cpp`) enumerates 38
builtin requests (10 answered, 4 partial, 24 not answered) with a consistency
test. Lock-test configure synchronisation and determinism changes are recorded
in `docs/decisions.md` D224, `docs/evidence.md` D224 and `docs/contracts.md`
§120 (`doctor-1798661317`, focused 25/25 `shell-1798661560`, `test-1798661574`
893/0/57, `working-day-court-1798661688`/`-1798661720` 34/12/6/0,
`omarchy-court-1798661752`/`-1798661844`/`-1798661930` 9/0 each,
`usability-court-1798662023` PASS, `lock-court-1798662036` 4/0,
`lua-adapter-court-1798662041` 7/0, `budget-1798662060` PASS,
`footprint-1798662078` `budget_verdict=yes`, all `oom_kill=0`).

**D225 session-owned application launch/startup lifecycle update:** this
corrects the D215 audit description of adapter-owned children. The session
authority now owns bounded launch/process lifetime through generic
`session-exec`/`session-env` control primitives (`src/session/exec.rs`,
`control.rs`, `adapter_ipc.rs`, `status.rs`): up to 128 live `sh -c` children
with null stdio, process group 0, nonblocking reap, explicit
`err exec full|spawn_failed|invalid|usage|locked`, a bounded session env store
(64 entries/4,096 bytes combined, names <=64, values <=512 printable
non-control, values never logged) committed only on accepted install/reload
activation plus runtime `hl.env` updates, per-session startup-index
deduplication (1..=4096) so reconnecting/restarted adapters skip completed
startup launches while runtime `exec_cmd`/aliases remain repeatable and a new
authority session runs startup again, and clean authority-shutdown TERM/KILL
of tracked process groups. The external Lua adapter removes `MAX_CHILDREN=16`,
child tracking and kill-on-exit/`Drop`; adapter SIGKILL/graceful termination/
replacement leaves applications alive and does not replay startup. Direct
locked `session-exec` is `err exec locked`; only authority-dispatched locked
allows grant one one-shot token. Install wire adds bounded `env <name>
<hex-value>` records (`invalid_env`/`no_install` on violation, staged/rejected
candidates never apply; `MAX_ADAPTER_LINE_BYTES` 1,024 -> 1,200 to fit).
Regression proofs: >16 launches (24 startup plus 128 live direct children with
explicit full rejection), adapter kill/replacement survival, startup once per
authority session, repeatable runtime exec with env, env wire validation,
locked refusal, no raw command/env leakage. Bounded lab:
`doctor-1798664347` PASS; `fmt-fix-1798664350`/`fmt-1798664354`/
`clippy-1798664358` PASS; focused `shell-1798664402` 76/0;
`test-1798664417` 897/0/57; `working-day-court-1798664534`/`-1798664571`
34/12/6/0 across 52; `omarchy-court-1798664599` 8/1 on the pre-existing
shell-owned notifications-layer remap race then `-1798664691`/`-1798664780`/
`-1798664868` three consecutive 9/0; `usability-court-1798664960` PASS;
`lock-court-1798664972` 4/0; `lua-adapter-court-1798664975` 7/0;
`budget-1798664994` PASS; `footprint-1798665066` `budget_verdict=yes`; all
oom_kill=0, `field_count=76`, deps 64/70/125. See `docs/contracts.md` §121,
`docs/decisions.md` D225 and `docs/evidence.md` D225.

**D232 stock scrolling layout audit update:** the historical scrolling refusal
and `workspace_modes_scrolling` SKIP are superseded by the bounded D232
implementation: authority generic per-workspace layout enum/default/overrides,
config-validated `scrolling.column_width` (0.49 pinned, 0.10..=1.00 accepted),
deterministic columns/stacking/camera fit/gaps/rounding, focus wrap/swap/
relative resize and fullscreen/maximized/floating/group/special transitions,
closed typed control commands, closed shim workspace-rule/config translation,
atomic install `wl`/config reset/retention, truthful state 4th layout field/
Hypr `tiledLayout`/signed coordinates, and real pinned config + GTK3/Qt6/foot
`workspace_modes_scrolling` PASS. Unit/adapter tests pass; no live differential
reference, no gestures/advanced layoutmsg/column-width lists/follow/focus-fit
options, no tiled pointer drag-resize and no non-covering fullscreen strip;
full parity is not claimed. See `docs/contracts.md` §128, `docs/decisions.md`
D232 and `docs/evidence.md` D232.

**D234 bounded window-rule enforcement audit update:** the five pinned stock
window-rule properties `no_follow_mouse`, `no_dim`, `idle_inhibit`,
`keep_aspect_ratio` and `no_screen_share` are Implemented behaviorally in the
external Lua adapter/authority (closed rule/policy wire preserving legacy
encodings; authority per-window policy/state across tag/rule/reload, lock and
worker recovery; hover-focus refusal vs explicit click; exact 153-alpha
dim exclusion; idle inhibitors sharing D233 suppression/fresh re-arm and
status counters; deterministic floating content-box aspect resize; bounded
`CaptureUnavailable` native per-window capture denial). Pinned install remains
232 records (86 native/95 aliases/51 globals/20 skipped) and pinned
`rule_unsupported` drops 36 -> 22 with exact remaining reasons; rounding/
no_shadow/no_anim/no_blur/no_glow/no_wobble/no_focus/decorate/
focus_on_activate/stay_focused/suppress_event/scroll_touchpad/xwayland/
content/float/fullscreen/pin matches/workspace/titlebar/hyprbars remain
counted unsupported (never approximated). Manifest `window_rule_unsupported`
stays honest SKIP/Partial/Partial and `window_rule_enforcement` is PASS; real
pinned GTK3/foot geometry/pixel/capture/idle/hover/recovery proof and usability
hot/empty-reload proof pass (`working-day` 36/11/6/0 across 53; full suite 971
passed/0 failed/60 ignored). Native `no_screen_share` capture denial does not
implement remote-session/gliff/portal/screencopy protocols or agent-input
effects; no live differential rounding reference, floating keyboard relative
resize or physical claim. See `docs/contracts.md` §130, `docs/decisions.md`
D234 and `docs/evidence.md` D234.

**D237 protected session launch environment and identity audit update:** the
D225 launch overlay now has final protected enforcement after base/config
overlays (`WAYLAND_DISPLAY` absolute canonical session socket,
`XDG_RUNTIME_DIR` canonical session runtime, `WAYLAND_SOCKET`/`DISPLAY`
removed, `HYPRLAND_INSTANCE_SIGNATURE` registered adapter signature or
removed, `DBUS_SESSION_BUS_ADDRESS` explicit `--session-bus-address` or
removed); authority env is unchanged and user overlays cannot override.
`session-identity signature <sig>` is bounded/idempotent with conflicting
replacement rejected; real `pikes-compat-hypr` registers at startup. Shutdown
signals only `/proc/<pgid>/stat` start-time/pgid-verified records; startup
accepted-once is distinguished from unknown service readiness. New
default `tests/session_env.rs` proves two concurrent conflicting-env sessions
isolate real foot/GTK clients and cross-session input refusal; full suite
981/0/60, working-day 36/11/6/0 twice, omarchy 10/0 thrice, budget 51,984/
52,250 SLOC held firm, `field_count=76`. Limits: no DBus/X11 service
fabrication, no forced kernel PGID reuse, 50 ms reaping timer remains,
unverifiable detached descendants preserved. See `docs/contracts.md` §132,
`docs/decisions.md` D237 and `docs/evidence.md` D237.

**D240 consumer-level IPC request audit update:** the unpublished D221 36-of-65
reviewer set is not reconstructed or substituted; it remains metadata in
`ipc-request-coverage.tsv`. A new independent consumer enumeration
(`lab/compat-requirements/ipc-consumer-requests.tsv`, 65 request forms, 113
exact pinned fixture citations verified by `lab/ipc_consumer_audit.sh`) records
seven-way classification with orthogonal implementation/environment and five
request dimensions. Honest status: 41 Implemented, 9 Partial, 15 Missing
(includes `binds`, extended input getoption, keyword, `seterror`, hyprsunset,
`switchxkblayout`, eval env/monitor/config/window_rule, relative resize/move,
pid/class close selectors), 3 Missing rows also Environment blocked
(hyprsunset), **0 Verified parity** because no pinned differential oracle
exists. Plain `monitors`/`monitors all`/`activewindow`/`devices`,
`plugin list[-j]`, `j/monitors all`, `j/locked`/`locked`, live lock-sensitive
monitor/device reads, typed fullscreen `mode`+`action`, bounded simple
`exec_cmd`/legacy `exec`/`workspace`/`focuswindow` and `exit` are Implemented;
locked dispatch refuses all newly accepted non-launcher forms and spawns
nothing. Upstream 38-command tracker is 12 answered / 4 partial / 22 not
answered. `omarchy-court` notification-remap synchronization is now
state-convergent (10/0 x3); full suite 995/0/61, working-day 36/11/6/0,
budget/footprint PASS. Request acceptance is never differential parity; the
Atlas remains zero verified-parity pending the pinned Hyprland oracle. See
`docs/contracts.md` §135, `docs/decisions.md` D240 and `docs/evidence.md` D240.

**D241 relative floating move/resize audit update:** pinned
`hl.dsp.window.move({..., relative = true})` (+/-1024 via existing
`omarchy-float-move-rel`) and `hl.dsp.window.resize({..., relative = false})`
(absolute via existing `omarchy-float-resize`) are Implemented in the external
adapter with real geometry/lock/workspace preservation tests. Inventory Q49/Q55
move to Implemented: current honest consumer counts 43 Implemented / 7 Partial /
15 Missing (3 also Environment blocked), zero Verified parity. Full suite
995/0/61, working-day 36/11/6/0, omarchy 10/0, budget/footprint PASS. See
`docs/contracts.md` §136, `docs/decisions.md` D241 and `docs/evidence.md` D241.

**D242 consumer audit and authorized oracle progress:** `ipc_consumer_audit.sh`
now verifies pinned revision metadata, exact schema, contiguous unclassified/
missing/duplicate IDs, classification/environment/dimension consistency,
evidence paths, citation line content tokens and dynamic/transitive scan counts
(`rows=65 citations=115 content_matches=65 verdict=PASS`). Q47 `no_anim` is now
honestly Partial (current no-op is not parity); consumer counts 42 Implemented /
8 Partial / 15 Missing, zero Verified parity. Maintainer authorization is now
recorded: pinned Hyprland and browser image locks verify; direct container
Hyprland stays BLOCKED (no DRM/seat); the disposable QEMU TCG guest executes
real pinned Hyprland 0.57.2 (`compat-court-1798730517` `result=RAN`, real
hyprctl/foot/grim/protocol observations). This is minimal-guest reference
execution, not yet the complete stock Omarchy/Quickshell oracle; no parity
claim. Full programme is in `TODO.md` §D242.

**D243 eval env audit update:** pinned `eval hl.env(<name>, <value>, true)`
(Q42) is Implemented: the Hyprland shim parses only the closed printable
no-escape single-line template and sends bounded hex `env <name> <value>` (64/512
limits, `-` for empty) over the private eval socket; `protocol.rs` parses
`EvalRequest::Env`; the Lua adapter checks lock/env limits and forwards
`session-env <name> <hex> runtime` to the authority, with a real launched-child
proof and malformed-env refusal. `ipc_consumer_audit.sh` remains
`rows=65 citations=115 content_matches=65 verdict=PASS`. Current honest consumer
counts are **43 Implemented / 8 Partial / 14 Missing** (3 also Environment
blocked), **0 Verified parity**. Remaining Partial/Missing gaps include `binds`,
extended `input:*` getoption, keyword mutations/`seterror`, `hyprsunset`
(Environment blocked), `switchxkblayout`, eval
`hl.monitor`/`hl.config`/`hl.window_rule`, `pid:`/`class:` close selectors,
fullscreen_state beyond internal=0 and Partial no_anim/command-option forms.
See `docs/contracts.md` §138, `docs/decisions.md` D243 and `docs/evidence.md`
D243.

**D246 audit coverage update:** `ipc_consumer_audit.sh` now requires a
recognised consumer marker on every fixture citation line, at least one
request-token match per row, and universal evidence validation (existing
`src/`/`tests/`/`docs/`/`lab/` path or `working-day-court <scenario>` present
in `tests/working_day_court.rs`); unknown/bypass strings fail. Q49's third
citation was corrected to `workspace-modes.lua:175`. The audit now emits an
explicit uncovered candidate report (`lab/compat-requirements/ipc-consumer-uncovered.tsv` plus `/lab/out/ipc-consumer-uncovered.tsv`):
`rows=65 citations=115 content_matches=65 hyprctl_files=111 dispatch_files=44
dynamic_lines=75 companion_lines=75 uncovered_dynamic=17
uncovered_companion=53 verdict=PASS`. `PIKES_IPC_CENSUS_GATE=1`/`--gate` fails
while those candidates remain (verified `shell-1798736223` FAIL); no companion
or dynamic coverage is fabricated. Q47 remains Partial, Q42 Implemented,
counts remain **43 Implemented / 8 Partial / 14 Missing** (3 Environment
blocked), **0 Verified parity**. Evidence existence cannot prove classification
semantics. See `docs/contracts.md` §141, `docs/decisions.md` D246 and
`docs/evidence.md` D246.

**D247 real stock-shell desktop workflow update:** `lab/compat_court.sh`
stages real unmodified Quickshell 0.3.2/Qt6/QML/plugin closure and the pinned
unmodified Omarchy `shell`/`config`/`default`/`themes`/`bin` trees into the
disposable guest runtime share and launches the stock `shell.qml` against real
pinned Hyprland 0.57.2 with the pinned Omarchy Lua config
(`compat-court-1798738045`, `result=RAN`, `omarchy_config_ready=1`, five
layer-shell namespaces `omarchy-background`, `omarchy-bar-mist`,
`omarchy-bar`, `omarchy-dock`, `omarchy-notifications`; real Quickshell IPC
ping; real `foot`; Hyprland workspace 1 -> 2; `grim` before/after). The same
unmodified shell runs under Pikes in the `pikes` phase (four base layers,
`global_shortcuts=46`, IPC ping, foot, native workspace 1 -> 2). New separate
`compat-observation/2` records and `desktop-compare.txt` report MATCH for
`behavior.layer_shell.stock_shell`, `workspace.active`, `client.count` and
`client.foot.mapped`, DIFF for `workspace.count` (2 vs 10), UNKNOWN for
unexercised config/IPC/behavior rows and DIFF/missing protocol globals; the
existing reference/pikes observations, comparator, gate and self-test are
unchanged. This is a bounded first desktop workflow (direct shell launch,
no services/active theme assets/wallpaper/menu/clipboard/global-shortcut
trigger/Pikes Hyprland-IPC adapter in this phase), **not full stock desktop
certification**. Consumer inventory counts remain **43 Implemented / 8
Partial / 14 Missing** (3 Environment blocked) and **0 Verified parity**. See
`docs/contracts.md` §142, `docs/decisions.md` D247 and `docs/evidence.md`
D247.

**D248 extended desktop workflow update:** `lab/compat_court.sh` now also
stages the existing pinned `wl-copy`/`wl-paste`/`png2pnm` into the guest
runtime share, activates the pinned unmodified tokyo-night theme state on
both sides, exercises the stock shell's real `qs ipc` menu overlay
open/hide and a real `wl-copy`/`wl-paste` clipboard roundtrip, and samples
rendered-frame theme pixels (`compat-court-1798738981`, `--mode all` PASS,
141 s, `oom_kill=0`). The Pikes desktop workflow now runs the established
external `pikes-compat-hypr` and `pikes-compat-lua` adapters with the real
`hyprctl` shim queries/dispatch and trusted data-control allowlist; the
unmodified shell maps the same five layers as the guest with usable area
`0,26,320,214` and 46 global shortcuts. Both sides report active
`tokyo-night` theme with identical `colors.toml` sha256 and `name_failed=0`;
menu-open theme pixels show identical foreground/accent counts (`2111`/`46`)
with different background counts (46324 guest vs 59674 Pikes) recorded
honestly; guest clipboard plugin history remains blocked by missing
`perl`/`jq`. `desktop-compare.txt` is now `rows=88 match=26 diff=56
unknown=6 architectural_difference=0` (four additional MATCH rows:
`config.accepted`, `ipc.surface`, `ipc.hyprctl`,
`behavior.clipboard.transfer`); `workspace.count` remains DIFF 2 vs 10 and
the wallpapers/global-shortcut-trigger/services/input/visual-parity gaps
remain open. Wallpaper assets are absent from the pinned sparse fixture (24
`colors.toml`, 0 non-`colors.toml`) and were not invented. This is still
not full stock desktop certification or visual parity; consumer inventory
counts remain **43 Implemented / 8 Partial / 14 Missing** (3 Environment
blocked and **0 Verified parity**. See `docs/contracts.md` §143,
`docs/decisions.md` D248 and `docs/evidence.md` D248.

**D250 deployment scaffolding update:** added three independent Docker Compose
deployments (`deploy/oracle`, `deploy/comparison`, `deploy/pikes`) with
independent project names/image tags/Dockerfiles/pins/volumes/limits,
pinned Omarchy/Hyprland/Quickshell/QEMU/guest inputs, guest initramfs builders,
entrypoint/guest scripts, comparison workload/harness and a POSIX sh/awk
static validator (`deploy/validate.sh`). Bounded-lab static validation
`shell-1798741350` PASS=48/0 (no host Docker/Compose; runtime build/QEMU/VNC/
interactive desktop NOT RUN, no parity/differential/visual/performance claim).
See `docs/decisions.md` D250, `docs/contracts.md` §145 and `docs/evidence.md`
D250. Atlas remains at 0 Verified parity with consumer counts unchanged.

**D249 clipboard-history/shortcut/launcher update:** `lab/compat_court.sh`
now stages the minimal measured `jq`/`perl`/`setpriv`/GNU `mktemp`/`timeout`
closure into the guest runtime share (`4569` entries, `612,874,930 B`,
+37 files/+15,829,839 B over D248), so the unmodified stock Omarchy
clipboard plugin path runs under real Hyprland: `capture.sh` direct probe
`ok`, helper probe `"ok"`, `wl-copy`/`wl-paste` roundtrip `yes`, real
clipboard-history.json captured with payload `pikes-guest-clipboard-d249`
(sha256 `a742bb5e...`), `qs_capture_errors=0`. The bounded workflow also
triggers the stock shell's registered `omarchy:menu.root` global shortcut
on both sides: Hyprland's real Lua dispatcher `hl.dsp.global(...)` opens
and toggles closed the real `omarchy-menu` layer with shell alive
throughout (46 shortcut entries, 252 Hyprland binds), while Pikes'
existing synthetic `SUPER+SPACE` chord (`synthetic-modifiers 64`,
`synthetic-key 57` consumed) opens/changes/hides the stock shell menu with
`global_shortcuts=46`. The stock `omarchy-launch-shell` path remains
blocked and was not fabricated: guest preconditions report
`systemd-cat=missing`, `/run/systemd=missing`, `uwsm=missing`, session D-Bus
`missing` (`logger` present), so both sides keep direct Quickshell launch.
`compat-court-1798740329` (`--mode all` PASS, 164 s, `oom_kill=0`) gives
`desktop-compare.txt` `rows=88 match=27 diff=56 unknown=5
architectural_difference=0` with `behavior.global_shortcuts.workflow` and
strengthened `behavior.clipboard.transfer` MATCH; `workspace.count` remains
DIFF (2 vs 10), focus-grab/night-light/subsurface/waybar rows remain
UNKNOWN, and wallpaper assets/services/virtual input/physical GPU/visual
parity/full desktop certification remain open. Consumer inventory counts
remain **43 Implemented / 8 Partial / 14 Missing** (3 Environment blocked)
and **0 Verified parity**. See `docs/contracts.md` §144,
`docs/decisions.md` D249 and `docs/evidence.md` D249.
