# Pikes ↔ Omarchy Quattro compatibility profile (version-pinned, Stage 1 freeze)

- **Profile version:** `pikes-omarchy-profile/1` (frozen by D58, this tree).
- **Target:** Omarchy Quattro `v4.6.3`, commit
  `470ba00c2fc246eaa5903863d9a81c48225687e1` (`lab/omarchy.lock`).
- **Hyprland version target observed:** `extra/hyprland 0.57.2-5` is queryable
  in the pinned Arch snapshot's sync database (`lab/image.lock`), **not
  installed and NOT RUN** (see `docs/contracts.md` §30, D60). This profile
  makes no compatibility assumption beyond that observed package revision and
  does not claim Hyprland execution, IPC emulation or drop-in session support.
- **Pinned lab environment:** image
  `pikes-lab-omarchy:4.6.3-arch2026-12-20-m1.5-quickshell`
  (`sha256:6d8af2364b78cb2f99ea2b384d88fe053f212f5201ff28bfe2a16c8109ad9356`;
  Arch snapshot `2026/12/20`; Rust `1.100.1`; `quickshell 0.3.2-1`,
  `waybar 0.16.0-3`, `foot 1.29.0-2`; no Python).
- **Scope of this profile:** what the current checkout **actually implements,
  tests and excludes** for the audited `docs/compatibility.md` surfaces. The
  source audit of the pinned Omarchy fixture remains `docs/compatibility.md`.
  Statuses below are bounded-lab evidence only; software/headless presentation
  and synthetic input are not hardware/physical claims.

## 1. Included surfaces (supported subset, with explicit limits)

### 1.1 Wayland application protocols

| Surface | Current status (`profile/1`) | Evidence / limit |
|---|---|---|
| `wl_compositor` v5, `wl_surface`, `wl_shm` (`ARGB8888`/`XRGB8888`), `wl_output` | **SUPPORTED subset** | One fixed headless `HEADLESS-1` 320×240 scale 1 output; SHM only; max 4096×4096/snapshot, bounded aggregate snapshot budget. No GPU/DRM/scanout. |
| `xdg_wm_base` v1 toplevel subset | **SUPPORTED subset** | Toplevel only; configures/acks, tile-size/`activated`, unmap/remap with fresh configure/ack, toplevel-only scene role. `get_popup` rejected with `invalid_surface_state`; no CSD (`xdg-decoration` absent); no roleless/cursor/subsurface composition. |
| `wl_seat` v5 keyboard + pointer | **SUPPORTED subset (synthetic)** | Authority-owned focus/serials/held state; static minimal keymap; no `wl_touch`, no physical devices; synthetic input only via private `ctl.sock` lab hooks (`lab-hooks` build). Guest uinput/evdev broker is a **guest-only fixture** (D50/§26), not a production seat manager. |
| `zwlr_layer_shell_v1` v4 | **SUPPORTED subset** | Panel/background/bottom/top/overlay, `set_layer`, `destroy`, `on_demand`, top/left/right/left-right/top-sides anchors; no v5 exclusive-edge, no popups/popup grabs, no IME/input-method, no output selection/removal/`closed`. |
| `zxdg_output_manager_v1` v3 | **SUPPORTED subset** | Output name/metadata for real `waybar` detection; single fixed output. |
| `ext_session_lock_manager_v1` v1, `ext_session_lock_v1` v1, `ext_session_lock_surface_v1` v1 | **SUPPORTED fail-closed subset** | Authority-owned `Unlocked`/`Engaging`/`Locked`/`Lost`, opaque secure blank, per-output committed evidence, input isolation, fail-closed client-loss, trusted-locker executable/channel policy, delegated-auth one-shot takeover. No PAM/credentials in authority; no multi-output. |
| `wl_data_device_manager` v3 object graph | **PARTIAL — object graph only** | `wl_data_source`/`wl_data_device` exist so real `foot` initializes; **no selection/primary offers, data transfer, DnD or clipboard contents**. |
| `wl_subcompositor` v1 | **PRESENCE ONLY** | Global exists from Smithay state; synchronized subsurface composition is not implemented. |

**Needed for real applications / fixture shell — NOT IMPLEMENTED today:**
`xdg_popup`/popup grabs, subsurfaces, client-side decorations
(`xdg-decoration`), clipboard/primary selection transfer and DnD,
`zwp_text_input`/IME, `wlr-foreign-toplevel-management` (or Hyprland
`ToplevelManager` backend), `ext-idle-notify-v1`, screencopy /
`ext-image-copy-capture`, `xdg-desktop-portal` integration,
`wp_fractional_scale_v1`/viewporter, multi-output/hotplug/mode/transform/scale
metadata, `wl_touch`, xdg-output beyond the single v3 subset, and **Xwayland
(`NOT IMPLEMENTED`)**.

### 1.2 Essential keybindings, workspaces, tiling and focus

| Surface | Current status (`profile/1`) | Evidence / limit |
|---|---|---|
| Fixed workspaces | **SUPPORTED subset (opt-in `--wm`)** | Exactly 3 workspaces (`WORKSPACE_COUNT=3`), deterministic switching and hidden-workspace scene retention. |
| Tiling | **SUPPORTED minimal subset (opt-in `--wm`)** | Deterministic gapless non-overlapping equal columns; last window absorbs remainder; tile clipping metadata; no floating/gaps/layout algorithms. |
| Focus and swap shortcuts | **SUPPORTED fixed set (opt-in `--wm`)** | `Alt+h/l` focus, `Alt+Shift+h/l` swap, `Alt+1/2/3` workspace, `Alt+Shift+1/2/3` move-to-workspace. Consumed on authority input path before client dispatch. |
| xdg configure/ack enforcement | **SUPPORTED** | Initial ack required before buffer commit; `unconfigured_buffer`/`invalid_serial`; serial monotonicity across unmap/remap; atomic all-or-nothing scene transactions with bounded coalesced deferred target. |
| Configurable keybindings / Hyprland bind syntax / mousebinds / layouts / floating / gaps / tags / special workspaces | **NOT IMPLEMENTED** | No user WM config parser or Hyprland config execution; `--wm` is not the default session mode and Pikes is not a production WM. |

### 1.3 Window-rule and monitor subset

| Surface | Current status (`profile/1`) | Evidence / limit |
|---|---|---|
| Monitor | **FIXED SINGLE OUTPUT** | `HEADLESS-1`, 320×240, scale 1, `Pikes`/`Software Headless`; software/headless (and pinned software-GL `llvmpipe` accelerated fallback path). No hardware GPU/DRM/KMS/physical scanout. |
| Monitor configuration / mode / transform / fractional scale / VRR / hotplug / multi-monitor | **NOT IMPLEMENTED** | No Hyprland monitor rules, no `wl_output` mode/scale control, no `xdg-output` beyond v3 subset. |
| Window rules | **NOT IMPLEMENTED** | No floating/tiling rules, tags, workspace assignment rules, opacity, blur, rounding, shadows, animations, layer rules, `no_xwayland`, or Hyprland app-rule Lua. Only the deterministic opt-in `--wm` tiling/visibility/focus behavior exists. |
| Theme | **SUPPORTED minimal subset** | Bounded parser reads only `background`, `foreground`, `accent` exact `#RRGGBB` keys from a pinned `colors.toml` via `--theme PATH`; default background fallback; no assets/fonts/icons, no live theme switching, no theme engine. |
| Layer placement/stacking | **SUPPORTED minimal subset** | Explicit background < bottom < regular toplevels < top < overlay stacking; single-edge exclusive zones, per-edge max and usable-area clamp; bounded `zwlr_layer_shell_v1` v4 subset. |

### 1.4 Hyprland IPC queries/commands/events (translated only where needed)

**Important:** the current adapter uses a **Pikes-native closed protocol**, not
Hyprland IPC emulation. It does not create `.socket.sock`/`.socket2.sock`, does
not speak `hyprctl` request/response syntax, does not serve `Quickshell.Hyprland`
and does not implement Hyprland dispatch/event compatibility. Compatibility
translation is limited to the closed typed surface below.

| Surface | Current status (`profile/1`) | Actual protocol / limit |
|---|---|---|
| Authority control queries | **SUPPORTED read-only** (`status`, `diagnose`, `journal`, `omarchy-state`) | Private mode-0600 `<runtime>/ctl.sock`, newline `key=value`, bounded (`status` ≤32 KiB response cap; `omarchy-state` ≤16 KiB; `diagnose` ≤4 KiB closed fields; `journal` ≤16 KiB/64 records). |
| Authority typed commands | **SUPPORTED closed set** (`omarchy-workspace 1..3`, `omarchy-focus next|prev`, `lock-takeover-challenge`, `lock-takeover-authorize NONCE`, `quit`) | Requires `--wm` and `Unlocked` for workspace/focus; invalid/extra arguments, out-of-range workspace, `--wm` disabled or non-`Unlocked` lock state return explicit `err ...`. Unknown commands return `err unknown command` (lab hooks absent in production). |
| Shell-facing adapter protocol | **SUPPORTED closed newline JSON** | `pikes omarchy-adapter --runtime-dir DIR (--once | --watch [--interval-ms 20..1000] [--log PATH] | --workspace N | --focus next|prev)` emits `{"type":"state",...}`, `{"type":"event","name":...}`, `{"type":"error","message":...}`. Closed event names: `wm_changed`, `workspace_changed`, `focus_changed`, `windows_changed`, `lock_changed`, `theme_changed`, `panel_changed`. State fields: version, wm, workspace/workspaceCount/workspaces, focus, windows (bounded, title/app_id bounded), locked/lockPhase, theme{source,background,foreground,accent}, usableArea, layersMapped, windowsTotal, truncated. |
| Hyprland IPC queries (`hyprctl monitors/workspaces/clients/devices/activewindow`, JSON queries) | **NOT EMULATED** | No Hyprland IPC socket, no `hyprctl` shim, no general query/command dispatcher; unsupported queries simply have no compatible endpoint. |
| Hyprland IPC commands (`dispatch`, `keyword`, `reload`, `setcursor`, etc.) | **NOT EMULATED** | Only the closed typed `omarchy-workspace`/`omarchy-focus` commands exist. No arbitrary command execution, Lua evaluation, shell/path lookup or Hyprland keyword application in the authority. |
| Hyprland events (`.socket2.sock`) | **NOT EMULATED** | No Hyprland event socket or event-name compatibility; only the closed Pikes adapter diff events above. |
| Omarchy shell IPC targets (`omarchy-shell` `shell`/plugin targets/`applyTheme`) | **NOT IMPLEMENTED** | No `omarchy-shell` Unix-socket framing, no plugin IPC targets, no `applyTheme`, no Quickshell plugin host. |

### 1.5 Omarchy shell and plugins preserved through tested integration

| Surface | Current status (`profile/1`) | Evidence / limit |
|---|---|---|
| Omarchy shell / plugin preservation | **OPEN — NOT MET** | Only a **Pikes-authored minimal Quickshell 0.3.2 QML slice** (`lab/omarchy-slice/shell.qml`: one top layer-shell `PanelWindow`, three workspace blocks, focus label, lock/status chip, typed adapter process/`SplitParser`, `MouseArea` workspace clicks) is tested (`./lab/run omarchy-court` 1/1). The fixture `/usr/share/omarchy/shell/**`, plugins, `omarchy-shell` IPC, `Quickshell.Hyprland`, PAM lock UI, notification/tray/OSD/clipboard/idle plugins are **NOT RUN and NOT SUPPORTED**. |
| Real applications under Pikes | **PARTIAL, narrow** | Real unmodified `foot 1.29.0-2` (terminal app + PTY input) and `waybar 0.16.0-3` (layer-shell panel) pass their courts; real `quickshell 0.3.2-1` runs only the Pikes-authored slice. No broad application compatibility claim. |

## 2. Excluded (out of profile, by design)

- **Hyprland C++ plugin ABI** (no plugin loading, binary or source ABI
  compatibility, no C++ headers/static plugin hooks).
- **Arbitrary Hyprland Lua execution in the core** (no Lua runtime in the
  authority/core/worker, no config script evaluation, no `hyprland.lua` or
  `default/hypr/*.lua` execution).
- **Hyprland visual effects** (blur, shadows, rounding, animations, opacity,
  dimming, screencopy effects, decorations).
- **Complete historical config compatibility** (no import/parse of arbitrary
  historical Hyprland configs, exec-once/exec rules, environment, monitor
  rules, plugin configuration or Hyprland version quirks).
- **Xwayland, portals, real session/login/seat management** (not in profile).

## 3. Unsupported operations fail explicitly (no pretend compatibility)

Contract requirement for `profile/1`: any operation outside this profile must
fail with an **explicit bounded error**; unsupported operations must never
return a success-shaped response, silently no-op a compatibility request,
pretend to have executed a Hyprland command/query, or open an emulation socket.

Current behavior (verified in the code/tests):

| Layer | Explicit failure behavior |
|---|---|
| Authority `ctl.sock` | Unknown command → `err unknown command\n`; malformed/extra args and invalid/out-of-range workspace/focus → `err usage: ...` / `err invalid ...` / `err workspace out of range`; `--wm` disabled or locked state → `err wm disabled` / `err locked`; oversized line → `err control line too long`; oversized response → `err response too large`; all bounded by nonblocking per-iteration budgets, idle/lifetime deadlines and max 8 pending connections. |
| `pikes session` / worker CLI | Unknown flags/arguments are rejected with an explicit `unknown ... argument` error and nonzero exit (`lab-hooks` flags reject as unknown in production builds). |
| Wayland protocols | Unsupported `xdg_surface.get_popup` posts `xdg_wm_base` error `invalid_surface_state`; unsupported surfaces (roleless/cursor/subsurface) complete/release callbacks without composing; no protocol success is fabricated for unimplemented roles. |
| Native adapter | Malformed/unknown/inconsistent authority state is rejected (bounded response validation; `{"type":"error",...}` or nonzero exit); `--workspace`/`--focus` validation failure returns the authority `err` response and nonzero exit; no arbitrary command/path/shell execution. |
| `diagnose` / export | Extra arguments → `err usage: diagnose\n`; export adapter rejects unknown/duplicate/malformed fields, forbidden value characters, missing framing, non-numeric numeric fields, unsupported version, oversized input/output with nonzero exit and no record. |
| Hyprland IPC compatibility | No Hyprland IPC/socket endpoint exists; a caller expecting `hyprctl`/`.socket.sock`/`.socket2.sock` or `omarchy-shell` gets no compatible server and cannot be silently satisfied. |

## 4. Acceptance criterion and gates open

**Acceptance criterion ("actual Omarchy shell and supported workflows"):**
**OPEN / NOT MET today.** The version-pinned profile is frozen, and the
implemented subset has reproducible lab evidence, but the actual Omarchy
Quickshell shell and its supported workflows are not preserved/executed under
Pikes.

Gates open:

1. **G4 / actual Omarchy shell:** run fixture `/usr/share/omarchy/shell/**` and
   its plugins against Pikes; audit actual IPC calls/events/globals; preserve
   shell workflows. Current coverage is only the Pikes-authored minimal QML
   slice.
2. **Wayland app surface completeness:** popups, subsurfaces, CSD/titlebars,
   clipboard/primary transfer, IME/text-input, foreign-toplevel, idle-notify,
   screencopy/capture, portals, fractional scale/viewporter, multi-output/
   hotplug, touch.
3. **Xwayland:** not implemented.
4. **Production session/auth:** real PAM/login/seat manager/logind/seatd/VT;
   authority delegates auth but no production integration exists.
5. **Real Hyprland execution/fallback:** contract-only supervisor; package
   queryable at pinned snapshot, not installed/run; gate OPEN (D60/§30).
6. **GPU/physical validation:** no hardware GPU/DRM/KMS/scanout; only headless
   software and bounded llvmpipe software-GL fallback evidence.
7. **Control-plane transactions:** Propose/Validate/Apply/rollback typed
   transaction interface and model-optional diagnostic process are **NOT
   IMPLEMENTED** (`docs/control-plane.md`); only read-only Observe/Diagnose
   paths exist.
8. **Complete historical config / Hyprland plugin ABI / Lua / visual effects:**
   permanently excluded from `profile/1` (a future profile revision would need
   its own decision and courts).

## 5. Current evidence mapping

| Capability (profile section) | Current implementation | Evidence (courts / records / commits) |
|---|---|---|
| Persistent authority + replaceable worker + recovery | `src/core`, `src/session`, software worker | 100,000 recovery campaign `69490ae`; faults 101/101 copy+arena; `docs/contracts.md` §1–§11, §31; `docs/evidence.md` |
| Synthetic seat/input, focus, static keymap, control fairness | `src/core/input.rs`, `src/session/wayland.rs`, hooks (lab only) | `d8c9fa6` (M1 seat/input), `274d3b8` (D34/D35), `tests/input.rs`/`tests/input_source.rs`, `docs/contracts.md` §17 |
| Real terminal application | minimal xdg-shell/data-device graph, foot court | `4a2e270` (M1.1), `./lab/run app-court` 2/2, `docs/contracts.md` §20 |
| Minimal WM tiling/focus/workspaces + xdg configure/ack | `src/core/wm.rs`, `--wm`, atomic `Scene`/`SceneArena` IPC v4 | `22366db` (M1.2), `b547d84` (D42), `f65e482` (D45), `./lab/run wm-court` 2/2, §21 |
| Layer-shell panel, exclusive zones, stacking, theme | `src/core/layer.rs`, `src/core/theme.rs`, waybar court | `730be54` (M1.3), `./lab/run layer-court` 2/2, §23 |
| Fail-closed session lock + trusted-locker takeover/quarantine | `src/core/lock.rs`, `src/session/lock_auth.rs`, `ext-session-lock-v1` subset | `6fb5d58` (M1.4), `7028f38` (D49), `./lab/run lock-court` 4/4, §25 |
| Guest-local seat broker | guest-only uinput/evdev fixture | `81a9764` (D50), `./lab/run seat-court`, §26 |
| Accelerated→software presenter fallback | `src/core/presenter.rs`, bounded llvmpipe path | `3405a85` (D51/D54), `./lab/run fallback-court` 7/7, §27 |
| Native Omarchy adapter + minimal Quickshell slice | `src/omarchy.rs`, `lab/omarchy-slice/shell.qml` | `9b0bc15` (M1.5), `./lab/run omarchy-court` 1/1, §28 |
| Pre-RC trust/budget/boundary/footprint | `src/session/input_source.rs`, `tests/authority_boundary.rs`, `docs/architecture-budget.md` | `5f08960` (D53–D55), `./lab/run footprint`, §29 |
| Simplified session supervisor (reauth after session start, non-destructive health, retirement proof, production fallback env) | `src/core/session_supervisor.rs`, `src/supervisor.rs`, POSIX sh fixture | D60 (this change), `./lab/run session-fallback-court` 7/7 (contract-only), §30 |
| Read-only diagnostic control plane + journal export adapter | `ctl diagnose`/`pikes diagnose`, `lab/journal_export.sh`, `tests/diagnose.rs` | D58/D59 (this change), `docs/contracts.md` §32, `docs/evidence.md` record; open gates above |

## 6. Profile change policy

- `profile/1` is closed: adding a supported protocol/command/event surface,
  relaxing an exclusion, or claiming an open gate requires a new decision,
  focused tests/courts and an updated evidence mapping (no silent expansion).
- Fail-closed and bounded-error behavior is part of the profile; an
  unsupported operation must remain an explicit error until a profile revision
  implements and tests it.
- This document is descriptive of the bounded lab; it is not a
  production-readiness, Hyprland-emulation or security-certification claim.
