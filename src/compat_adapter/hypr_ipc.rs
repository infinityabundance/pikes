//! Pure Hyprland IPC compatibility protocol/state logic (std only).
//!
//! This module is compiled directly into the standalone `pikes-compat-hypr`
//! external adapter process via `#[path = "../compat_adapter/hypr_ipc.rs"]`.
//! It never links the `pikes` crate, spawns processes, touches the filesystem
//! or opens sockets; all I/O lives in the thin binary target.
//!
//! Closed compatibility subset
//! ---------------------------
//! Request socket (`j/status`, `status`, `j/monitors`, `monitors`/`monitors all`,
//! `j/workspaces`, `j/clients`, `j/activewindow`, `activewindow`,
//! `j/activeworkspace`, `j/layers`, `j/instances`, `j/devices`, `devices`,
//! `plugin list[-j]`, `j/locked`, `locked`, `j/cursorpos`, `cursorpos`,
//! `j/version`, `version`, `binds`, `j/binds`, `dispatch <expr>`) is served
//! from a live authority `omarchy-state` snapshot (lock-sensitive monitor/
//! option/device queries and the installed `omarchy-binds` table fetch live).
//! `j/status`/`status` report the exact pinned Hyprland 0.57.2 `getStatus`
//! fields (`configProvider="lua"` and the authority-reported truthful backend
//! `wayland` for the nested parent-Wayland presenter or `error` otherwise; no
//! DRM presenter exists yet). `j/version`/`version` report truthful Pikes identity only
//! (`compositor=pikes`, Cargo package version, unknown commit/date; no
//! fabricated Hyprland metadata). Plain
//! `activewindow` returns the Hyprland window text or `Invalid`, plain
//! `monitors`/`devices` return bounded field-shaped text, `cursorpos` returns
//! the `"x, y"` form, `plugin list` truthfully reports no plugins and
//! `locked` reports authority lock state. Only the following closed dispatch
//! expressions are accepted and each maps to exactly one typed authority
//! control command:
//! * `o.workspaces.focus(<slot>[, "<monitor>"])`
//! * `o.workspaces.move_window(<slot>[, false])` (focused window; no focused
//!   window is a truthful no-op matching the pinned Lua callback's early
//!   return; reuses `omarchy-move-window <id> <slot> follow|nofollow`)
//! * `o.workspaces.move_to_monitor("l"|"r"|"u"|"d")` and
//!   `o.workspaces.move_window_to_monitor("l"|"r"|"u"|"d")` (single
//!   output has no monitor in any direction -> ok no-op, matching the pinned
//!   Lua `hl.get_monitor(direction)` early return)
//! * `hl.dsp.dpms({ action = "enable"|"disable"|"toggle"|"on"|"off",
//!   [monitor = "current"|"<output name>"] })` (omitted/empty action is
//!   toggle; monitor omitted, `current` or the live output name only; maps to
//!   `omarchy-dpms enable|disable|toggle`; unknown fields/actions/monitors fail
//!   closed. Lua `hl.dispatch(hl.dsp.dpms(...))` is not part of the shim's
//!   runtime dispatch subset.)
//! * `hl.dsp.focus({ workspace = "<N>" })`
//! * `hl.dsp.focus({ workspace = "r+1"|"r-1"|"m+1"|"m-1" })` -> authority
//!   `omarchy-workspace-relative +1|-1` (closed one-slot fixed-10-slot cyclic
//!   step; `m` and `r` coincide on the single output; no Hyprland >10
//!   workspace creation or named/empty workspaces)
//! * `hl.dsp.focus({ workspace = "previous_per_monitor" })` -> authority
//!   `omarchy-workspace-previous`
//! * `hl.dsp.focus({ monitor = "<name>"|"+1"|"-1" })` (single output:
//!   matching name and next/previous monitor are the identity ok no-op)
//! * `hl.dsp.focus({ window = "address:<hex>" })` and
//!   `hl.dsp.focus({ window = hl.get_window("address:<hex>") })`
//! * `hl.dsp.focus({ direction = "l"|"r"|"u"|"d" })`
//! * `hl.dsp.layout("togglesplit")` (other layout actions rejected)
//! * `hl.dsp.global("<app_id>:<name>")` (bounded `app_id:name` target validated
//!   with the shared adapter rule set -> authority `omarchy-global-shortcut
//!   <target>`, which emits a complete press/release activation pair to live
//!   matching global-shortcut resources; no live match is still an accepted
//!   dispatch `ok` and never claims the shortcut ran)
//! * `hl.dsp.window.swap({ direction = "l"|"r"|"u"|"d" })`
//! * `hl.dsp.window.set_prop({ prop = "no_anim", value = "1"|"unset",
//!   window = <window ref> })` (Pikes has no animations: ok no-op)
//! * `hl.dsp.window.move({ workspace = "<N>"|"r+1"|"r-1"|"m+1"|"m-1",
//!   follow = true|false, window = <window ref> })` (`follow` optional, default
//!   true; relative selectors resolve to the fixed-10-slot cyclic absolute
//!   target and reuse `omarchy-move-window`)
//! * `hl.dsp.workspace.toggle_special("<name>")` (bounded name,
//!   1..=32 ASCII alphanumeric/`_`/`-`)
//! * `hl.dsp.window.move({ workspace = "special:<name>", follow = true|false,
//!   window = <window ref> })` (`follow` optional, default true; explicit
//!   address + `follow = false` covers stock minimize/dock restore)
//! * `hl.dsp.window.tag({ tag = "+name"|"-name", window = <window ref> })`
//!   (bounded valid tag <=32 bytes, window optional focused snapshot window;
//!   maps to `omarchy-tag-window <id> +|-name`)
//! * `hl.dsp.window.close({ window = <window ref> })`
//! * `hl.dsp.window.drag()` and field-less `hl.dsp.window.resize()` (`ok`,
//!   pinned `CA::mouse` no-press semantics: ends any active pointer
//!   interaction via `omarchy-end-interaction` and never starts one; the
//!   interactive drag/resize starts only from a pressed mouse binding and
//!   field-bearing `hl.dsp.window.drag({...})` is rejected)
//! * `hl.dsp.window.float({ action = "toggle"|"on"|"off",
//!   window = <window ref> })` (`window` optional: focused snapshot window)
//! * `hl.dsp.window.fullscreen({ mode = "fullscreen"|"0"|"maximized"|"1",
//!   action = "toggle"|"set"|"unset", layout_aware = true|false,
//!   window = <window ref> })` (all fields optional: mode defaults to
//!   fullscreen, action to toggle, window to the focused snapshot window;
//!   single-mode actions route through the authority's synced both-axis
//!   fullscreen pair; `layout_aware` is validated and otherwise no-op because
//!   Pikes has no layout-specific fullscreen handler)
//! * `hl.dsp.window.fullscreen_state({ internal = <int>, client = <int>,
//!   action = "toggle"|"set"|"unset", layout_aware = true|false,
//!   window = <window ref> })` (internal/client required checked i32 values;
//!   `-1` keeps an axis, other values clamp 0..=2 in the authority; action
//!   defaults to set, window to the focused snapshot window; `layout_aware`
//!   is validated and otherwise no-op; pinned toggle/set/unset and
//!   past-equals-new pair semantics are applied atomically in the authority)
//!   and legacy `fullscreenstate <internal> <client>` (same pair action with
//!   focused window; `fullscreen [0|1|2] [toggle|set|unset]` uses the pinned
//!   single-mode toggle/set/unset semantics, mode 1 maximized and others
//!   fullscreen)
//! * `hl.dsp.window.resize({ x = <int>, y = <int>, relative = true,
//!   window = <window ref> })` (`relative` must be `true`, non-zero dx/dy
//!   within +/-1024, `window` optional; only the focused tiled window)
//! * `hl.dsp.window.resize({ x = <width>, y = <height>, [relative = false,]
//!   window = <window ref> })` (absolute floating content size, positive
//!   1..=16384, `window` optional)
//! * `hl.dsp.window.move({ x = <int>, y = <int>, [relative = true|false,]
//!   window = <window ref> })` (absolute floating position |coord| <= 16384,
//!   or relative delta within +/-1024 via `omarchy-float-move-rel`; `window`
//!   optional)
//! * `hl.dsp.window.center({ window = <window ref> })` (`window` optional;
//!   centers within the usable area)
//! * `hl.dsp.window.pin({ window = <window ref> })` (optional
//!   `action = "toggle"|"on"|"off"`, default toggle; floating only)
//! * `hl.dsp.window.alter_zorder({ mode = "top"|"bottom",
//!   window = <window ref> })` (`window` optional; floating only)
//! * `hl.dsp.cursor.move({ x = <int>, y = <int> })` (non-negative
//!   coordinates inside the live output geometry -> authority
//!   `omarchy-pointer-warp X Y`, reusing the production pointer-move path and
//!   its focus/hover/state-generation semantics; the pinned `hyprctl eval`
//!   `hl.dispatch(hl.dsp.cursor.move({...}))` wrapper is translated by the
//!   external shim)
//! * `o.universal_paste` (closed script-dispatch symbol -> authority
//!   `omarchy-adapter-action universal_paste` queued to the installed Lua
//!   callback alias; no arbitrary symbol/name accepted)
//! * `hl.dsp.exec_cmd("<command>")` (bounded printable trimmed command
//!   <=1024 bytes -> authority `session-exec <hex>`) and
//!   `hl.dsp.exec_cmd("<command>", { ... })` with the closed Hyprland 0.57.2
//!   exec-rule option subset `float`/`floating`, `no_initial_focus`, `size`
//!   (table `{ W, H }` or string `"W H"`, 1..=16384) and `workspace`
//!   (`"N"`/`"special:<name>"` with optional exact `" silent"`), emitted as
//!   the canonical placement spec (`session-exec <hex> placement <spec>`);
//!   an empty table means no placement and every other effect key, wrong
//!   type, duplicate or out-of-range value fails closed. The exact stock
//!   shell launcher keeps its locker-launcher role) and
//!   `hl.dsp.exit()` -> authority `quit`; legacy `workspace <slot>|r+1|r-1|m+1|m-1`,
//!   `focuswindow address:<hex>` and `exec <command>` map to the same typed
//!   actions. Non-launcher dispatch is refused while locked.
//! * `dispatch function(..)..end`: the exact closed multiline Lua dispatch
//!   function source (pinned Omarchy Dock function; printable ASCII plus
//!   embedded newlines/tabs, trimmed `function(` .. `end`, <=512 bytes) is
//!   forwarded unchanged to the persistent Lua adapter over its private eval
//!   socket (`dispatch_fn <hex>`); it is never evaluated here and no other
//!   multiline expression is accepted.
//!
//! `<window ref>` accepts the pinned Hyprland 0.57.2 window selector set over
//! the authority's mapped WM window list (snapshot order, first match):
//! trimmed `active` (focused window), `floating`/`tiled` (first window with
//! that float state on the focused window's workspace), `class:<re>`,
//! `initialclass:<re>`, `title:<re>`, `initialtitle:<re>`, `tag:<re>`
//! (bounded whole-string regex via `rule_match.rs`), `pid:<decimal>` (exact
//! decimal string equality), the existing `address:<hex>` superset (optional
//! `0x`, case-insensitive 1..=16 hex digits) and an unprefixed default
//! `class:<re>`. `hl.get_window("<selector>")` carries the same selectors.
//! Non-claims: Pikes has no window stable id, so `stableid:<hex>` is rejected
//! fail-closed; Pikes tracks no separate initial class/title (`j/clients`
//! reports `initialClass = class`, `initialTitle = title`), so
//! `initialclass:`/`initialtitle:` match the current app id/title; Hyprland's
//! input-blocked-below-fullscreen skip for `floating`/`tiled` is not modelled;
//! the Pikes window list contains only mapped toplevels, so no mapped skip is
//! needed. Selectors are bounded to 1040 bytes (longest prefix plus the
//! 1024-byte pattern bound) and reject control characters; unsupported or
//! over-budget regex syntax fails closed. Everything else is rejected explicitly:
//! relative/named workspaces (only the closed `r+1`, `r-1`, `m+1`, `m-1`
//! one-slot fixed-10-slot cyclic selectors and `previous_per_monitor` are
//! accepted; `special:<name>` is accepted only by the two commands above;
//! `hl.dsp.focus` still rejects it; no named/empty workspaces, monitor-relative
//! difference across outputs or Hyprland >10 workspace creation),
//! unknown/extra/duplicate fields, malformed/overflowing
//! integers, escapes, control characters, multiline non-function
//! expressions, other
//! `hl.dsp.layout` actions, other `hl.dsp.global` spellings, `hl.dsp.exec_cmd` option
//! keys outside the closed placement subset above,
//! `window.tag` missing sign/invalid/oversized name,
//! `hl.config`, `hl.window_rule`, arbitrary `eval` expressions (the pinned
//! minimize focus-without-warp template is translated by the external
//! `hyprctl` shim to the existing closed `hl.dsp.focus({ workspace = "N" })`
//! dispatch), raw shell/hyprctl strings and arbitrary text. Strings have no
//! escape syntax; backslashes are refused.
//!
//! Event socket (`<event>>>data\n`, no initial replay)
//! ------------------------------------------------
//! `diff_events` emits a deterministic, bounded sequence for changed fields.
//! Order: `monitorremoved`/`monitorremovedv2` then `monitoradded`/
//! `monitoraddedv2` when the output name changes (id 0, exact names and the
//! `Pikes Software Headless` description; no fabricated EDID data, no replay
//! while the output is unchanged), `configreloaded` (output/usable area),
//! new workspaces (`createworkspacev2>>name,name` — the decimal id for a
//! numbered workspace, `special:<name>` for a newly occupied named special —
//! before moves/active events), active workspace (`focusedmon` then
//! `focusedmonv2`, both `monitor,workspace`, then `workspacev2`), active
//! special workspace (`activespecial>>name,monitor` then
//! `activespecialv2>>name,name,monitor` with the `special:<name>` identity;
//! empty `activespecial>>,monitor` and `activespecialv2>>,,monitor` when no
//! special is shown), window closes, workspace moves
//! (`movewindowv2>>0x<id>,<addressable>,<display>`), floating changes, title
//! changes, new windows (`openwindow`), focus (`activewindowv2`, empty data
//! when focus becomes none), focused-workspace fullscreen aggregate
//! (`fullscreen`), and finally removed workspaces (`destroyworkspacev2`) after
//! closes/moves/switch. Named special workspaces report the addressable and
//! display name `special:<name>` and `type:"special"` with the `"id"` field
//! omitted entirely, matching pinned Hyprland 0.57.2 (`WorkspaceID` variant
//! where `numberedID()` is `nullopt` for specials) in `j/workspaces`,
//! `j/clients` and `monitors[].specialWorkspace`; no synthetic negative ids are
//! emitted in JSON or events. Non-claims: no `createworkspace` non-v2 event,
//! no `destroyworkspacev2` for specials, no `moveworkspace*` events.
//! A changed `session_id` (authority restart) emits only `closewindow` for
//! every previous window followed by `configreloaded`; old/new state semantics
//! are not mixed (clients re-query `j/*` after `configreloaded`). Titles and
//! classes are sanitized (control characters -> space; commas in classes ->
//! space) and bounded. The empty `activewindowv2>>` focus-clear event is
//! emitted for raw listeners; Quickshell 0.3.2 ignores its empty data for its
//! active-window model (known limitation, documented rather than fabricating a
//! nonzero ghost address).

use std::collections::BTreeMap;
use std::fmt::Write as _;

pub const MONITOR_DESCRIPTION: &str = "Pikes Software Headless";

#[path = "placement.rs"]
mod placement;
#[path = "rule_match.rs"]
mod rule_match;
#[path = "state.rs"]
mod state;
pub use state::*;

pub const ERR_INVALID: &str = "invalid request";
pub const ERR_UNSUPPORTED: &str = "unsupported request";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Left,
    Right,
    Up,
    Down,
}

impl Direction {
    pub fn label(self) -> &'static str {
        match self {
            Direction::Left => "left",
            Direction::Right => "right",
            Direction::Up => "up",
            Direction::Down => "down",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GetPropKind {
    Opacity,
    OpacityInactive,
}

impl GetPropKind {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "opacity" => Some(Self::Opacity),
            "opacity_inactive" => Some(Self::OpacityInactive),
            _ => None,
        }
    }

    pub fn token(self) -> &'static str {
        match self {
            Self::Opacity => "opacity",
            Self::OpacityInactive => "opacity_inactive",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    Status { json: bool },
    Monitors,
    MonitorsPlain { all: bool },
    Workspaces,
    Clients,
    ActiveWindow,
    ActiveWindowPlain,
    ActiveWorkspace,
    Layers,
    Instances,
    CursorPosJson,
    CursorPosPlain,
    GetOption(String),
    Devices,
    DevicesPlain,
    PluginList { json: bool },
    Version { json: bool },
    Locked { json: bool },
    GetProp { window: String, prop: GetPropKind },
    Binds { json: bool },
    Dispatch(String),
    Reload,
    ConfigErrors,
    SeterrorDisable,
    Unknown,
    Invalid,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DispatchAction {
    Noop,
    Workspace(u32),
    WorkspaceRelative(i32),
    WorkspacePrevious,
    FocusDirection(Direction),
    FocusWindow(u64),
    FocusCycle(bool),
    Group(&'static str),
    GroupActive(u32),
    GlobalShortcut(String),
    ToggleSplit,
    SwapDirection(Direction),
    MoveWindow {
        window: u64,
        workspace: u32,
        follow: bool,
    },
    ToggleSpecial(String),
    MoveWindowSpecial {
        window: u64,
        special: String,
        follow: bool,
    },
    CloseWindow(u64),
    ToggleFloat(u64),
    ToggleFullscreen(u64),
    SetFullscreen {
        window: u64,
        mode: &'static str,
    },
    SetFullscreenState {
        window: u64,
        internal: i32,
        client: i32,
        action: &'static str,
    },
    ResizeWindow {
        window: u64,
        x: i32,
        y: i32,
    },
    TagWindow {
        window: u64,
        tag: String,
        add: bool,
    },
    SetWindowOpaque {
        window: u64,
        opaque: Option<bool>,
    },
    PinWindow {
        window: u64,
        pinned: Option<bool>,
    },
    ResizeFloat {
        window: u64,
        width: u32,
        height: u32,
    },
    MoveFloat {
        window: u64,
        x: i32,
        y: i32,
    },
    MoveFloatRel {
        window: u64,
        x: i32,
        y: i32,
    },
    CenterFloat(u64),
    AlterZorder {
        window: u64,
        top: bool,
    },
    PointerWarp {
        x: i32,
        y: i32,
    },
    EndPointerInteraction,
    SendKeyState {
        mods: u32,
        keycode: u32,
        down: bool,
    },
    SendShortcut {
        mods: u32,
        keycode: u32,
    },
    Dpms {
        action: &'static str,
        monitor: Option<String>,
    },
    UniversalPaste,
    LaunchShellLauncher,
    ExecCommand {
        command: String,
        placement: Option<String>,
    },
    Exit,
}

/// Hex of the exact stock Omarchy shell launcher command the Hyprland
/// compatibility adapter may dispatch as a bounded locker-launcher role.
const LAUNCH_SHELL_LAUNCHER_HEX: &str = "6f6d61726368792d6c61756e63682d7368656c6c";

impl DispatchAction {
    /// Exact typed authority control line, or `None` for an ok no-op.
    pub fn authority_line(&self) -> Option<String> {
        match self {
            DispatchAction::Noop => None,
            DispatchAction::Workspace(n) => Some(format!("omarchy-workspace {n}")),
            DispatchAction::WorkspaceRelative(delta) => {
                Some(format!("omarchy-workspace-relative {delta:+}"))
            }
            DispatchAction::WorkspacePrevious => Some("omarchy-workspace-previous".to_string()),
            DispatchAction::FocusDirection(direction) => {
                Some(format!("omarchy-focus-direction {}", direction.label()))
            }
            DispatchAction::FocusWindow(id) => Some(format!("omarchy-focus-window {id}")),
            DispatchAction::FocusCycle(next) => Some(format!(
                "omarchy-focus {}",
                if *next { "next" } else { "prev" }
            )),
            DispatchAction::Group(action) => Some(format!("omarchy-group {action}")),
            DispatchAction::GroupActive(index) => Some(format!("omarchy-group active {index}")),
            DispatchAction::GlobalShortcut(target) => {
                Some(format!("omarchy-global-shortcut {target}"))
            }
            DispatchAction::ToggleSplit => Some("omarchy-toggle-split".to_string()),
            DispatchAction::SwapDirection(direction) => {
                Some(format!("omarchy-swap-direction {}", direction.label()))
            }
            DispatchAction::MoveWindow {
                window,
                workspace,
                follow,
            } => Some(format!(
                "omarchy-move-window {window} {workspace} {}",
                if *follow { "follow" } else { "nofollow" }
            )),
            DispatchAction::ToggleSpecial(name) => Some(format!("omarchy-toggle-special {name}")),
            DispatchAction::MoveWindowSpecial {
                window,
                special,
                follow,
            } => Some(format!(
                "omarchy-move-window {window} special:{special} {}",
                if *follow { "follow" } else { "nofollow" }
            )),
            DispatchAction::CloseWindow(id) => Some(format!("omarchy-close-window {id}")),
            DispatchAction::ToggleFloat(id) => Some(format!("omarchy-toggle-float {id}")),
            DispatchAction::ToggleFullscreen(id) => Some(format!("omarchy-toggle-fullscreen {id}")),
            DispatchAction::SetFullscreen { window, mode } => {
                Some(format!("omarchy-set-fullscreen {window} {mode}"))
            }
            DispatchAction::SetFullscreenState {
                window,
                internal,
                client,
                action,
            } => Some(format!(
                "omarchy-set-fullscreen-state {window} {internal} {client} {action}"
            )),
            DispatchAction::ResizeWindow { window, x, y } => {
                Some(format!("omarchy-resize-window {window} {x} {y}"))
            }
            DispatchAction::TagWindow { window, tag, add } => Some(format!(
                "omarchy-tag-window {window} {}{tag}",
                if *add { '+' } else { '-' }
            )),
            DispatchAction::SetWindowOpaque { window, opaque } => Some(format!(
                "omarchy-set-window-opaque {window} {}",
                match opaque {
                    None => "toggle",
                    Some(true) => "true",
                    Some(false) => "false",
                }
            )),
            DispatchAction::PinWindow { window, pinned } => Some(format!(
                "omarchy-pin-window {window} {}",
                match pinned {
                    None => "toggle",
                    Some(true) => "on",
                    Some(false) => "off",
                }
            )),
            DispatchAction::ResizeFloat {
                window,
                width,
                height,
            } => Some(format!("omarchy-float-resize {window} {width} {height}")),
            DispatchAction::MoveFloat { window, x, y } => {
                Some(format!("omarchy-float-move {window} {x} {y}"))
            }
            DispatchAction::MoveFloatRel { window, x, y } => {
                Some(format!("omarchy-float-move-rel {window} {x} {y}"))
            }
            DispatchAction::CenterFloat(window) => Some(format!("omarchy-float-center {window}")),
            DispatchAction::AlterZorder { window, top } => Some(format!(
                "omarchy-alter-zorder {window} {}",
                if *top { "top" } else { "bottom" }
            )),
            DispatchAction::PointerWarp { x, y } => Some(format!("omarchy-pointer-warp {x} {y}")),
            DispatchAction::EndPointerInteraction => Some("omarchy-end-interaction".to_string()),
            DispatchAction::SendKeyState {
                mods,
                keycode,
                down,
            } => Some(format!(
                "omarchy-key-state {mods} {keycode} {}",
                if *down { "down" } else { "up" }
            )),
            DispatchAction::SendShortcut { mods, keycode } => {
                Some(format!("omarchy-key-shortcut {mods} {keycode}"))
            }
            DispatchAction::Dpms { action, .. } => Some(format!("omarchy-dpms {action}")),
            DispatchAction::UniversalPaste => {
                Some("omarchy-adapter-action universal_paste".to_string())
            }
            DispatchAction::LaunchShellLauncher => Some(format!(
                "session-exec {LAUNCH_SHELL_LAUNCHER_HEX} role locker-launcher"
            )),
            DispatchAction::ExecCommand { command, placement } => {
                let mut hex = String::with_capacity(command.len() * 2);
                for byte in command.bytes() {
                    let _ = write!(hex, "{byte:02x}");
                }
                let mut line = format!("session-exec {hex}");
                if let Some(spec) = placement {
                    line.push_str(" placement ");
                    line.push_str(spec);
                }
                Some(line)
            }
            DispatchAction::Exit => Some("quit".to_string()),
        }
    }
}

/// Truthful `j/status` object with the exact pinned Hyprland 0.57.2
/// `getStatus` fields: `configProvider` and the authority-reported `backend`.
pub fn status_json(snapshot: &Snapshot) -> String {
    let backend = json_string(&snapshot.backend);
    format!("{{\"configProvider\":\"lua\",\"backend\":{backend}}}")
}

/// Truthful plain `status` reply: the same two pinned fields, one per line.
pub fn status_plain(snapshot: &Snapshot) -> String {
    format!("configProvider: lua\nbackend: {}\n", snapshot.backend)
}

/// Truthful `j/version` object: Pikes identity only. This build embeds no VCS
/// revision/date, so those fields are explicitly `unknown` rather than
/// fabricating Hyprland commit data.
pub fn version_json() -> String {
    format!(
        "{{\"compositor\":\"pikes\",\"version\":\"{}\",\"commit\":\"unknown\",\"date\":\"unknown\",\"branch\":\"unknown\",\"dirty\":false,\"tag\":\"\",\"commits\":0,\"flags\":[],\"configProvider\":\"lua\"}}",
        env!("CARGO_PKG_VERSION")
    )
}

/// Truthful plain `version` reply in the same spirit as Hyprland's.
pub fn version_plain() -> String {
    format!(
        "pikes {} (compositor: pikes, commit: unknown, date: unknown)",
        env!("CARGO_PKG_VERSION")
    )
}

/// Parse the bounded authority `omarchy-configerrors` reply (`ok`,
/// `config_error=<code|->`, `end`). Returns `Ok(None)` for a clean load and a
/// bounded truthful error line for a rejected load; malformed replies fail.
pub fn parse_config_errors_response(response: &str) -> Result<Option<String>, &'static str> {
    let mut lines = response.lines();
    if lines.next() != Some("ok") {
        return Err(ERR_UNSUPPORTED);
    }
    let mut code: Option<String> = None;
    let mut ended = false;
    for line in lines {
        if line == "end" {
            ended = true;
            break;
        }
        if code.is_some() {
            return Err(ERR_UNSUPPORTED);
        }
        let value = line.strip_prefix("config_error=").ok_or(ERR_UNSUPPORTED)?;
        if value == "-" {
            code = Some(String::new());
        } else if !value.is_empty()
            && value.len() <= 32
            && value
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        {
            code = Some(value.to_string());
        } else {
            return Err(ERR_UNSUPPORTED);
        }
    }
    if !ended {
        return Err(ERR_UNSUPPORTED);
    }
    match code.ok_or(ERR_UNSUPPORTED)? {
        code if code.is_empty() => Ok(None),
        code => Ok(Some(format!("config error: {code}"))),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BindEntry {
    pub modifiers: u32,
    pub keycode: u32,
    pub options: u8,
    pub key: String,
    pub description: String,
}

const PSEUDO_KEYS: [&str; 4] = ["mouse:272", "mouse:273", "mouse_down", "mouse_up"];

/// Parse the authority's bounded `omarchy-binds` export. Malformed, oversized,
/// truncated or incomplete (`included < total`) responses are rejected.
pub fn parse_binds_response(response: &str) -> Result<Vec<BindEntry>, &'static str> {
    (response.len() <= 32768 && response.starts_with("ok\n"))
        .then_some(())
        .ok_or(ERR_UNSUPPORTED)?;
    let num = |v: &str, max: u32| parse_u32_digits(v, max, "b").map_err(|_| ERR_UNSUPPORTED);
    let decode = |v: &str, max: usize| match v {
        "-" => Ok(String::new()),
        hex => decode_hex_text(hex, max).map_err(|_| ERR_UNSUPPORTED),
    };
    let mut entries = Vec::new();
    let mut end = None;
    for line in response.lines().skip(1) {
        end.is_none().then_some(()).ok_or(ERR_UNSUPPORTED)?;
        let f: Vec<&str> = line.split(' ').collect();
        match f.as_slice() {
            ["end", included, total] => {
                end = Some((num(included, 4096)? as usize, num(total, 4096)? as usize));
            }
            ["bind", mods, raw, options, key, desc] if entries.len() < 1024 => {
                let raw = num(raw, 0x3ff)?;
                let (keycode, fallback) = if raw < 0x3fb {
                    (raw + 8, format!("code:{}", raw + 8))
                } else {
                    let fallback = PSEUDO_KEYS.get(raw as usize - 0x3fb).copied().unwrap_or("");
                    (0, fallback.to_string())
                };
                let label = decode(key, MAX_TOKEN_BYTES)?;
                if !label.bytes().all(|b| (0x21..=0x7e).contains(&b)) {
                    return Err(ERR_UNSUPPORTED);
                }
                entries.push(BindEntry {
                    modifiers: num(mods, 0xff)?,
                    keycode,
                    options: num(options, 15)? as u8,
                    key: if label.is_empty() { fallback } else { label },
                    description: decode(desc, MAX_LABEL_BYTES)?,
                });
            }
            _ => return Err(ERR_UNSUPPORTED),
        }
    }
    let (included, total) = end.ok_or(ERR_UNSUPPORTED)?;
    (included == entries.len() && included == total)
        .then_some(entries)
        .ok_or(ERR_UNSUPPORTED)
}

/// Pinned Hyprland plain `binds` record shape. Plain `flags` is reported as
/// `0` (Hyprland's plain flags bitfield is not represented in authority state;
/// the pinned menu ignores it) while JSON booleans below stay truthful.
pub fn binds_plain(entries: &[BindEntry]) -> String {
    let mut out = String::new();
    for entry in entries {
        let _ = write!(
            out,
            "bind\n\tflags: 0\n\tmodmask: {}\n\tsubmap: \n\tkey: {}\n\tkeycode: {}\n\tcatchall: 0\n\tdescription: {}\n\tdispatcher: __lua\n\targ: \n",
            entry.modifiers,
            bounded_clean_text(&entry.key, MAX_LABEL_BYTES, false),
            entry.keycode,
            bounded_clean_text(&entry.description, MAX_LABEL_BYTES, false)
        );
    }
    out
}

pub fn binds_json(entries: &[BindEntry]) -> String {
    let items: Vec<String> = entries
        .iter()
        .map(|e| {
            format!(
                "{{\"locked\":{},\"mouse\":{},\"release\":false,\"repeat\":{},\"longPress\":false,\"non_consuming\":{},\"auto_consuming\":false,\"has_description\":{},\"modmask\":{},\"submap\":\"\",\"submap_universal\":\"\",\"key\":{},\"keycode\":{},\"catch_all\":false,\"description\":{},\"allow_input_capture\":false,\"dispatcher\":\"__lua\",\"arg\":\"\"}}",
                e.options & 1 != 0,
                e.options & 8 != 0,
                e.options & 2 != 0,
                e.options & 4 != 0,
                !e.description.is_empty(),
                e.modifiers,
                json_string(&e.key),
                e.keycode,
                json_string(&e.description)
            )
        })
        .collect();
    format!("[{}]", items.join(","))
}

/// `j/instances` response: the single truthful Pikes authority session as the
/// one live instance (signature supplied by the adapter runtime).
pub fn instances_json(snapshot: &Snapshot, signature: &str) -> String {
    let mut out = String::from("[{\"instance\":");
    push_json_string(&mut out, signature);
    let _ = write!(out, ",\"pid\":{},\"wl_socket\":", snapshot.pid);
    push_json_string(&mut out, &snapshot.wl_socket);
    let _ = write!(out, ",\"time\":{}}}]", snapshot.session_time);
    out
}

/// `j/layers` response in Hyprland's monitor -> level -> entries shape.
/// Only mapped authority layer surfaces are listed; `pid` is truthfully 0
/// (the authority does not track client process ids) and `onscreen` reflects
/// the committed visible scene. Addresses are deterministic synthetic ids.
/// `namespace` is a JSON string in each entry and matches `hyprctl -j layers`.
pub fn layers_json(snapshot: &Snapshot) -> String {
    let mut out = String::from("{");
    push_json_string(&mut out, &snapshot.output_name);
    out.push_str(":{\"levels\":{");
    for level in 0..4u8 {
        if level > 0 {
            out.push(',');
        }
        let _ = write!(out, "\"{level}\":[");
        let mut first = true;
        for layer in snapshot
            .layers
            .iter()
            .filter(|entry| entry.mapped && entry.layer == level)
        {
            if !first {
                out.push(',');
            }
            first = false;
            let (connection, surface) = layer
                .key
                .split_once(':')
                .and_then(|(c, s)| Some((c.parse::<u64>().ok()?, s.parse::<u64>().ok()?)))
                .unwrap_or((0, 0));
            let address = connection.wrapping_shl(32) | (surface & 0xffff_ffff);
            let _ = write!(out, "{{\"address\":\"0x{address:x}\",\"namespace\":");
            push_json_string(&mut out, &layer.namespace);
            let _ = write!(
                out,
                ",\"pid\":{},\"x\":{},\"y\":{},\"w\":{},\"h\":{},\"monitor\":0,\"monitorName\":",
                layer.pid, layer.x, layer.y, layer.width, layer.height
            );
            push_json_string(&mut out, &snapshot.output_name);
            let _ = write!(
                out,
                ",\"mapped\":true,\"onscreen\":{},\"order\":{}}}",
                layer.onscreen, layer.order
            );
        }
        out.push(']');
    }
    out.push_str("}}}");
    out
}

/// `j/monitors` response for the single software headless output.
/// `solitaryBlockedBy` carries Hyprland's `LOCK` blocker while the live
/// authority snapshot reports any non-unlocked lock phase (including a lost
/// locker) so the unmodified pinned `omarchy-hyprland-session-locked` script
/// exits 0 locked and 1 unlocked (`[]` is readable with no `WORKSPACE`).
fn monitor_metrics(snapshot: &Snapshot) -> (i64, i64, i64, i64, u64, u64) {
    let width = i64::from(snapshot.output_width);
    let height = i64::from(snapshot.output_height);
    let (ux, uy, uw, uh) = snapshot.usable_area;
    (
        i64::from(ux).clamp(0, i64::from(width)),
        i64::from(uy).clamp(0, i64::from(height)),
        (i64::from(width) - (i64::from(ux) + i64::from(uw))).clamp(0, i64::from(width)),
        (i64::from(height) - (i64::from(uy) + i64::from(uh))).clamp(0, i64::from(height)),
        ((u64::from(snapshot.output_width) * 127 + 240) / 480).max(1),
        ((u64::from(snapshot.output_height) * 127 + 240) / 480).max(1),
    )
}

pub fn monitors_json(snapshot: &Snapshot) -> String {
    let (left, top, right, bottom, physical_width, physical_height) = monitor_metrics(snapshot);
    let mut out = String::new();
    out.push_str("[{\"id\":0,\"name\":");
    push_json_string(&mut out, &snapshot.output_name);
    out.push_str(",\"description\":\"");
    out.push_str(MONITOR_DESCRIPTION);
    out.push_str("\",\"make\":\"Pikes\",\"model\":\"Software Headless\",\"serial\":\"\"");
    out.push_str(",\"x\":0,\"y\":0");
    let _ = write!(
        out,
        ",\"width\":{},\"height\":{},\"physicalWidth\":{},\"physicalHeight\":{}",
        snapshot.output_width, snapshot.output_height, physical_width, physical_height
    );
    let _ = write!(
        out,
        ",\"refreshRate\":60.0,\"scale\":{}.0,\"transform\":0,\"focused\":true,\"disabled\":false,\"mirrorOf\":\"none\",\"locked\":{},\"lockPhase\":",
        snapshot.output_scale, snapshot.locked
    );
    push_json_string(&mut out, &snapshot.lock_phase);
    out.push_str(if snapshot.locked || snapshot.lock_phase != "unlocked" {
        ",\"solitaryBlockedBy\":[\"LOCK\"]"
    } else {
        ",\"solitaryBlockedBy\":[]"
    });
    out.push_str(",\"activeWorkspace\":");
    push_workspace_identity(
        &mut out,
        snapshot,
        snapshot.workspace,
        snapshot.workspace as i32,
    );
    out.push('}');
    out.push_str(",\"specialWorkspace\":");
    match snapshot.specials.iter().find(|special| special.active) {
        Some(special) => {
            push_workspace_identity(&mut out, snapshot, special.workspace, special.id);
            out.push('}');
        }
        None => out.push_str("{\"address\":\"\",\"type\":\"\",\"name\":\"\"}"),
    }
    let _ = write!(out, ",\"reserved\":[{left},{top},{right},{bottom}]");
    let _ = write!(
        out,
        ",\"availableModes\":[\"{}x{}@60.00Hz\"],\"dpmsStatus\":{},\"vrr\":false}}]",
        snapshot.output_width, snapshot.output_height, snapshot.dpms_status
    );
    out
}

/// Plain `monitors`/`monitors all` text response in Hyprland's field shape.
/// Single software-headless output; `all` has the same truthful membership
/// because the authority advertises exactly one enabled output.
pub fn monitors_plain(snapshot: &Snapshot, _all: bool) -> String {
    let (left, top, right, bottom, physical_width, physical_height) = monitor_metrics(snapshot);
    let special = snapshot
        .specials
        .iter()
        .find(|entry| entry.active)
        .map(|entry| format!("special:{} ({})", entry.name, entry.name))
        .unwrap_or_default();
    format!(
        "Monitor {} (ID 0):\n\t{}x{}@60.00000 at 0x0\n\tdescription: {MONITOR_DESCRIPTION}\n\tmake: Pikes\n\tmodel: Software Headless\n\tphysical size (mm): {physical_width}x{physical_height}\n\tserial: \n\tactive workspace: {} ({})\n\tspecial workspace: {}\n\treserved: {left} {top} {right} {bottom}\n\tscale: {}.0\n\ttransform: 0\n\tfocused: yes\n\tdpmsStatus: {}\n\tvrr: false\n\tdisabled: no\n\tcurrentFormat: XRGB8888\n\tmirrorOf: none\n\n",
        snapshot.output_name,
        snapshot.output_width,
        snapshot.output_height,
        snapshot.workspace,
        snapshot.workspace,
        special,
        snapshot.output_scale,
        u8::from(snapshot.dpms_status)
    )
}

fn focused_window(snapshot: &Snapshot) -> Option<&WindowEntry> {
    let key = snapshot.focus.as_deref()?;
    snapshot.windows.iter().find(|entry| entry.key == key)
}

fn window_entry(snapshot: &Snapshot, id: u64) -> Option<&WindowEntry> {
    snapshot.windows.iter().find(|entry| entry.id == id)
}

/// Plain `activewindow` text response with the fields pinned Omarchy scripts
/// read (notably `pid:` and window/workspace identity).
pub fn active_window_plain(snapshot: &Snapshot) -> String {
    let Some(window) = focused_window(snapshot) else {
        return "Invalid\n".to_string();
    };
    format!(
        "Window {:x} -> {}:\n\tmapped: 1\n\thidden: 0\n\tvisible: {}\n\tacceptsInput: 1\n\tat: {},{}\n\tsize: {},{}\n\tworkspace: {} ({})\n\tfloating: {}\n\tmonitor: 0\n\tclass: {}\n\ttitle: {}\n\tinitialClass: {}\n\tinitialTitle: {}\n\tpid: {}\n\txwayland: 0\n\tpinned: {}\n\tfullscreen: {}\n\tfullscreenClient: {}\n\tfocusHistoryID: 0\n",
        window.id,
        bounded_clean_text(&window.title, MAX_LABEL_BYTES, false),
        u8::from(window.visible),
        window.x,
        window.y,
        window.width,
        window.height,
        window.workspace,
        window.workspace,
        u8::from(window.floating),
        bounded_clean_text(&window.app_id, MAX_LABEL_BYTES, true),
        bounded_clean_text(&window.title, MAX_LABEL_BYTES, false),
        bounded_clean_text(&window.app_id, MAX_LABEL_BYTES, true),
        bounded_clean_text(&window.title, MAX_LABEL_BYTES, false),
        window.pid,
        u8::from(window.pinned),
        window.fullscreen,
        window.fullscreen_client
    )
}

fn push_workspace_name_plain(out: &mut String, snapshot: &Snapshot, workspace: u32) {
    if let Some(special) = snapshot.specials.iter().find(|s| s.workspace == workspace) {
        out.push_str(&special.name);
    } else {
        let _ = write!(out, "{workspace}");
    }
}

fn push_workspace_name_json(out: &mut String, snapshot: &Snapshot, workspace: u32) {
    if let Some(special) = snapshot.specials.iter().find(|s| s.workspace == workspace) {
        push_json_string(out, &special.name);
    } else {
        let _ = write!(out, "\"{workspace}\"");
    }
}

fn workspace_stats(snapshot: &Snapshot, id: u32) -> (u32, bool) {
    let found = snapshot.workspaces.iter().find(|e| e.id == id);
    let windows = found.map_or(0, |e| e.windows);
    let list = &snapshot.windows;
    let fullscreen = list.iter().any(|w| w.workspace == id && w.fullscreen != 0);
    (windows, fullscreen)
}

/// Pinned Hyprland workspace object identity prefix: `address`, optional `id`,
/// `type` and `name` in the reference `HyprCtl` order. The address is the
/// stable workspace identity string (`<id>` for numbered workspaces, the
/// `special:<name>` identity for special workspaces). Pinned Hyprland omits
/// `id` for specials (`numberedID()` is `nullopt`), so a negative internal
/// special id emits no `id` field at all.
fn push_workspace_identity(out: &mut String, snapshot: &Snapshot, workspace: u32, id: i32) {
    let kind = if id < 0 { "special" } else { "normal" };
    out.push_str("{\"address\":");
    push_workspace_name_json(out, snapshot, workspace);
    if id >= 0 {
        let _ = write!(out, ",\"id\":{id}");
    }
    let _ = write!(out, ",\"type\":\"{kind}\",\"name\":");
    push_workspace_name_json(out, snapshot, workspace);
}

fn push_workspace_entry(out: &mut String, snapshot: &Snapshot, entry: (i32, u32, u32, bool)) {
    let (id, workspace, windows, hasfullscreen) = entry;
    push_workspace_identity(out, snapshot, workspace, id);
    out.push_str(",\"monitor\":");
    push_json_string(out, &snapshot.output_name);
    let layout = snapshot
        .workspaces
        .iter()
        .find(|entry| entry.id == workspace)
        .map(|entry| entry.layout)
        .unwrap_or(snapshot.wm_layout.as_str());
    let last = snapshot
        .windows
        .iter()
        .filter(|window| window.workspace == workspace)
        .max_by_key(|window| {
            (
                snapshot.focus.as_deref() == Some(window.key.as_str()),
                window.id,
            )
        });
    let _ = write!(
        out,
        ",\"monitorID\":0,\"windows\":{windows},\"hasfullscreen\":{hasfullscreen},\"lastwindow\":\""
    );
    match last {
        Some(window) => {
            let _ = write!(out, "0x{:x}\",\"lastwindowtitle\":", window.id);
            push_json_string(out, &window.title);
        }
        None => out.push_str("0x0\",\"lastwindowtitle\":\"\""),
    }
    let _ = write!(
        out,
        ",\"ispersistent\":false,\"tiledLayout\":\"{layout}\"}}"
    );
}

/// `j/workspaces` response: active workspace plus occupied workspaces and
/// occupied/active named special workspaces (negative id, `special:<name>`).
pub fn workspaces_json(snapshot: &Snapshot) -> String {
    let mut entries: Vec<(i32, u32, u32, bool)> = workspace_ids(snapshot)
        .into_iter()
        .map(|id| {
            let (windows, hasfullscreen) = workspace_stats(snapshot, id);
            (id as i32, id, windows, hasfullscreen)
        })
        .collect();
    for special in &snapshot.specials {
        if special.windows == 0 && !special.active {
            continue;
        }
        let (_, hasfullscreen) = workspace_stats(snapshot, special.workspace);
        entries.push((
            special.id,
            special.workspace,
            special.windows,
            hasfullscreen,
        ));
    }
    entries.sort_by_key(|entry| entry.0);
    let mut out = String::from("[");
    for (index, entry) in entries.into_iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        push_workspace_entry(&mut out, snapshot, entry);
    }
    out.push(']');
    out
}

/// `j/activeworkspace` response for the active normal workspace.
pub fn active_workspace_json(snapshot: &Snapshot) -> String {
    let ws = snapshot.workspace;
    let (windows, hasfullscreen) = workspace_stats(snapshot, ws);
    let mut out = String::new();
    push_workspace_entry(&mut out, snapshot, (ws as i32, ws, windows, hasfullscreen));
    out
}

/// Bounded window order (`MAX_WINDOWS`): insertion order by `(workspace, id,
/// key)` for `j/clients`, or by `id` for event diffs. One shared insertion
/// pass avoids instantiating generic map/sort code for the tiny window list.
fn ordered_windows(snapshot: &Snapshot, by_id: bool) -> Vec<&WindowEntry> {
    let mut ordered: Vec<&WindowEntry> = snapshot.windows.iter().collect();
    let less = |a: &WindowEntry, b: &WindowEntry| {
        if by_id {
            a.id < b.id
        } else {
            (a.workspace, a.id, a.key.as_str()) < (b.workspace, b.id, b.key.as_str())
        }
    };
    for index in 1..ordered.len() {
        let mut at = index;
        while at > 0 && less(ordered[at], ordered[at - 1]) {
            ordered.swap(at - 1, at);
            at -= 1;
        }
    }
    ordered
}

fn push_window_json(
    out: &mut String,
    snapshot: &Snapshot,
    window: &WindowEntry,
    focus_history_id: u32,
) {
    let _ = write!(out, "{{\"address\":\"0x{:x}\"", window.id);
    out.push_str(",\"title\":");
    push_json_string(out, &window.title);
    out.push_str(",\"class\":");
    push_json_string(out, &window.app_id);
    out.push_str(",\"initialClass\":");
    push_json_string(out, &window.app_id);
    out.push_str(",\"initialTitle\":");
    push_json_string(out, &window.title);
    let _ = write!(out, ",\"pid\":{},\"workspace\":", window.pid);
    let ws_id = workspace_id(snapshot, window.workspace);
    push_workspace_identity(out, snapshot, window.workspace, ws_id);
    out.push('}');
    let _ = write!(
        out,
        ",\"monitor\":0,\"at\":[{},{}],\"size\":[{},{}],\"floating\":{},\"fullscreen\":{},\"fullscreenClient\":{},\"pinned\":{},\"tags\":[",
            window.x,
            window.y,
            window.width,
            window.height,
            window.floating,
            window.fullscreen,
            window.fullscreen_client,
            window.pinned,
    );
    for (index, tag) in window.tags.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        push_json_string(out, tag);
    }
    let _ = write!(
        out,
        "],\"hidden\":false,\"mapped\":true,\"visible\":{},\"acceptsInput\":true,\"xwayland\":false,\"pinFullscreened\":false,\"fullscreenHandler\":\"default\",\"allowedOverFullscreen\":true,\"grouped\":[],\"swallowing\":\"0x0\",\"inhibitingIdle\":false,\"xdgTag\":\"\",\"xdgDescription\":\"\",\"contentType\":\"none\",\"tearingHint\":false,\"focusHistoryID\":{focus_history_id},\"stableId\":\"{}\"}}",
        window.visible,
        window.id
    );
}

/// `j/clients` response for current WM windows with synthetic stable addresses.
pub fn clients_json(snapshot: &Snapshot) -> String {
    let mut out = String::from("[");
    let mut history = 0u32;
    for (index, window) in ordered_windows(snapshot, false).into_iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        let focus_history_id = if snapshot.focus.as_deref() == Some(window.key.as_str()) {
            0
        } else {
            history += 1;
            history
        };
        push_window_json(&mut out, snapshot, window, focus_history_id);
    }
    out.push(']');
    out
}

/// Format bounded opacity thousandths as Hyprland's plain `getprop` text:
/// exact `1` for 1000, `0` for zero, otherwise trimmed three-decimal form.
pub fn format_opacity_milli(milli: u16) -> String {
    if milli == 1000 {
        return "1".to_string();
    }
    if milli == 0 {
        return "0".to_string();
    }
    let mut text = format!("0.{milli:03}");
    while text.ends_with('0') {
        text.pop();
    }
    text
}

/// Authoritative effective opacity for one live window reference.
pub fn getprop_response(
    snapshot: &Snapshot,
    window_ref: &str,
    prop: GetPropKind,
) -> Result<String, &'static str> {
    if !valid_window_ref_token(window_ref) {
        return Err(ERR_UNSUPPORTED);
    }
    let id = parse_window_ref(window_ref, snapshot)?;
    let window = window_entry(snapshot, id).ok_or(ERR_UNSUPPORTED)?;
    let milli = match prop {
        GetPropKind::Opacity => window.opacity_active_milli,
        GetPropKind::OpacityInactive => window.opacity_inactive_milli,
    };
    if milli > 1000 {
        return Err(ERR_UNSUPPORTED);
    }
    Ok(format_opacity_milli(milli))
}

/// `j/activewindow` response: focused client object, or `{}` when none.
pub fn active_window_json(snapshot: &Snapshot) -> String {
    let Some(window) = focused_window(snapshot) else {
        return "{}".to_string();
    };
    let mut out = String::new();
    push_window_json(&mut out, snapshot, window, 0);
    out
}

/// `j/cursorpos` response from authority-owned pointer coordinates.
pub fn cursorpos_json(snapshot: &Snapshot) -> String {
    let (x, y) = (snapshot.pointer_x, snapshot.pointer_y);
    format!("{{\"x\":{x},\"y\":{y}}}")
}

fn option_bool_json(option: &str, value: bool) -> String {
    format!("{{\"option\":\"{option}\",\"int\":0,\"bool\":{value}}}")
}

fn option_str_json(option: &str, value: &str) -> String {
    format!("{{\"option\":\"{option}\",\"int\":0,\"str\":\"{value}\"}}")
}

/// Truthful authority-backed `getoption` JSON for the closed option set.
/// Values that the authority cannot determine (an unrecognized installed
/// keymap layout) are refused rather than fabricated.
pub fn getoption_json(snapshot: &Snapshot, name: &str) -> Result<String, &'static str> {
    match name {
        "decoration:rounding" => Ok(format!(
            "{{\"option\":\"decoration:rounding\",\"int\":{}}}",
            snapshot.decoration_rounding
        )),
        "general:gaps_out" => {
            let n = snapshot.wm_gaps_out;
            Ok(format!(
                "{{\"option\":\"general:gaps_out\",\"int\":{n},\"css\":\"{n} {n} {n} {n}\"}}"
            ))
        }
        "animations:enabled" => Ok(option_bool_json(name, snapshot.animations_enabled)),
        "input:kb_layout" => {
            let layout = snapshot.keymap_layout.as_deref().ok_or(ERR_UNSUPPORTED)?;
            Ok(option_str_json(name, layout))
        }
        "input:kb_variant" => {
            let variant = snapshot
                .keymap_variant
                .as_deref()
                .filter(|_| snapshot.keymap_layout.is_some())
                .ok_or(ERR_UNSUPPORTED)?;
            Ok(option_str_json(name, variant))
        }
        "general:layout" => {
            if snapshot.wm_layout.is_empty() {
                return Err(ERR_UNSUPPORTED);
            }
            Ok(option_str_json(name, &snapshot.wm_layout))
        }
        "misc:disable_autoreload" => Ok(option_bool_json(name, snapshot.misc_disable_autoreload)),
        "debug:suppress_errors" => Ok(option_bool_json(name, snapshot.debug_suppress_errors)),
        "decoration:blur:enabled" => Ok(option_bool_json(name, snapshot.decoration_blur)),
        "decoration:shadow:enabled" => Ok(option_bool_json(name, snapshot.decoration_shadow)),
        _ => Err(ERR_UNSUPPORTED),
    }
}

fn active_workspace_fullscreen(snapshot: &Snapshot) -> bool {
    let special = snapshot.specials.iter().find(|s| s.active);
    let ws = special.map_or(snapshot.workspace, |s| s.workspace);
    let list = &snapshot.windows;
    list.iter().any(|w| w.workspace == ws && w.fullscreen != 0)
}

/// Deterministic bounded Hyprland event lines (`event>>data`, no newline).
pub fn diff_events(previous: &Snapshot, next: &Snapshot) -> Vec<String> {
    if previous.session_id != next.session_id {
        let mut ids: Vec<u64> = previous.windows.iter().map(|window| window.id).collect();
        ids.sort_unstable();
        ids.dedup();
        let mut events: Vec<String> = ids
            .into_iter()
            .map(|id| format!("closewindow>>0x{id:x}"))
            .collect();
        events.push("configreloaded>>".to_string());
        return events;
    }
    let mut events = Vec::new();
    if previous.output_name != next.output_name {
        events.push(format!("monitorremoved>>{}", previous.output_name));
        events.push(format!(
            "monitorremovedv2>>0,{},{}",
            previous.output_name, MONITOR_DESCRIPTION
        ));
        events.push(format!("monitoradded>>{}", next.output_name));
        events.push(format!(
            "monitoraddedv2>>0,{},{}",
            next.output_name, MONITOR_DESCRIPTION
        ));
    }
    if previous.output_name != next.output_name
        || previous.output_width != next.output_width
        || previous.output_height != next.output_height
        || previous.output_scale != next.output_scale
        || previous.usable_area != next.usable_area
    {
        events.push("configreloaded>>".to_string());
    }
    let previous_workspaces = workspace_ids(previous);
    let next_workspaces = workspace_ids(next);
    for id in next_workspaces.difference(&previous_workspaces) {
        events.push(format!("createworkspacev2>>{id},{id}"));
    }
    for special in &next.specials {
        if special.windows > 0 && !previous.specials.iter().any(|old| old.name == special.name) {
            events.push(format!("createworkspacev2>>{0},{0}", special.name));
        }
    }
    if previous.workspace != next.workspace {
        events.push(format!(
            "focusedmon>>{},{}",
            next.output_name, next.workspace
        ));
        events.push(format!(
            "focusedmonv2>>{},{}",
            next.output_name, next.workspace
        ));
        events.push(format!(
            "workspacev2>>{},{}",
            next.workspace, next.workspace
        ));
    }
    let previous_special = previous.specials.iter().find(|special| special.active);
    let next_special = next.specials.iter().find(|special| special.active);
    if previous_special.map(|special| special.name.as_str())
        != next_special.map(|special| special.name.as_str())
    {
        let name = next_special.map_or("", |special| special.name.as_str());
        events.push(format!("activespecial>>{name},{}", next.output_name));
        events.push(format!(
            "activespecialv2>>{name},{name},{}",
            next.output_name
        ));
    }
    let previous_windows = ordered_windows(previous, true);
    let next_windows = ordered_windows(next, true);
    for old in &previous_windows {
        if !next_windows.iter().any(|new| new.id == old.id) {
            events.push(format!("closewindow>>0x{:x}", old.id));
        }
    }
    for window in &next_windows {
        let Some(old) = previous_windows.iter().find(|old| old.id == window.id) else {
            continue;
        };
        if old.workspace != window.workspace {
            let mut event = format!("movewindowv2>>0x{:x},", window.id);
            push_workspace_name_plain(&mut event, next, window.workspace);
            event.push(',');
            push_workspace_name_plain(&mut event, next, window.workspace);
            events.push(event);
        }
        if old.floating != window.floating {
            events.push(format!(
                "changefloatingmode>>0x{:x},{}",
                window.id,
                u8::from(window.floating)
            ));
        }
        if old.title != window.title {
            events.push(format!(
                "windowtitlev2>>0x{:x},{}",
                window.id,
                bounded_clean_text(&window.title, MAX_LABEL_BYTES, false)
            ));
        }
    }
    for window in &next_windows {
        if !previous_windows.iter().any(|old| old.id == window.id) {
            let mut event = format!("openwindow>>0x{:x},", window.id);
            push_workspace_name_plain(&mut event, next, window.workspace);
            let _ = write!(
                event,
                ",{},{}",
                bounded_clean_text(&window.app_id, MAX_LABEL_BYTES, true),
                bounded_clean_text(&window.title, MAX_LABEL_BYTES, false)
            );
            events.push(event);
        }
    }
    let previous_focus = focus_window_id(previous);
    let next_focus = focus_window_id(next);
    if previous_focus != next_focus {
        match next_focus {
            Some(id) => events.push(format!("activewindowv2>>0x{id:x}")),
            None => events.push("activewindowv2>>".to_string()),
        }
    }
    if active_workspace_fullscreen(previous) != active_workspace_fullscreen(next) {
        events.push(format!(
            "fullscreen>>{}",
            u8::from(active_workspace_fullscreen(next))
        ));
    }
    for id in previous_workspaces.difference(&next_workspaces) {
        events.push(format!("destroyworkspacev2>>{id},{id}"));
    }
    events
}

/// Classify one raw request-socket payload (no trailing newline expected).
/// Only a `dispatch ` payload may carry the embedded newlines/tabs of a
/// multiline Lua function; every other request stays strict single-line.
pub fn classify_request(bytes: &[u8]) -> Request {
    if bytes.len() > MAX_REQUEST_BYTES {
        return Request::Invalid;
    }
    let Ok(text) = std::str::from_utf8(bytes) else {
        return Request::Invalid;
    };
    if let Some(expression) = text.strip_prefix("dispatch ") {
        if expression.is_empty() || !expression.bytes().all(dispatch_function_byte) {
            return Request::Invalid;
        }
        return Request::Dispatch(expression.to_string());
    }
    if text.is_empty() || text.chars().any(char::is_control) {
        return Request::Invalid;
    }
    if let Some(name) = text.strip_prefix("j/getoption ") {
        return if name.is_empty() {
            Request::Unknown
        } else {
            Request::GetOption(name.to_string())
        };
    }
    if let Some(rest) = text.strip_prefix("getprop ") {
        let mut parts = rest.split_whitespace();
        let (Some(window), Some(prop), None) = (parts.next(), parts.next(), parts.next()) else {
            return Request::Unknown;
        };
        return match GetPropKind::parse(prop) {
            Some(prop) if valid_window_ref_token(window) => Request::GetProp {
                window: window.to_string(),
                prop,
            },
            _ => Request::Unknown,
        };
    }
    match text {
        "j/status" => Request::Status { json: true },
        "status" => Request::Status { json: false },
        "j/monitors" | "j/monitors all" => Request::Monitors,
        "monitors" => Request::MonitorsPlain { all: false },
        "monitors all" => Request::MonitorsPlain { all: true },
        "j/workspaces" => Request::Workspaces,
        "j/clients" => Request::Clients,
        "j/activewindow" => Request::ActiveWindow,
        "activewindow" => Request::ActiveWindowPlain,
        "j/activeworkspace" => Request::ActiveWorkspace,
        "j/layers" => Request::Layers,
        "j/instances" => Request::Instances,
        "j/cursorpos" => Request::CursorPosJson,
        "cursorpos" => Request::CursorPosPlain,
        "j/devices" => Request::Devices,
        "devices" => Request::DevicesPlain,
        "plugin list -j" | "j/plugin list" => Request::PluginList { json: true },
        "plugin list" => Request::PluginList { json: false },
        "j/version" => Request::Version { json: true },
        "version" => Request::Version { json: false },
        "j/locked" => Request::Locked { json: true },
        "locked" => Request::Locked { json: false },
        "j/binds" => Request::Binds { json: true },
        "binds" => Request::Binds { json: false },
        "reload" => Request::Reload,
        "configerrors" => Request::ConfigErrors,
        "seterror disable" => Request::SeterrorDisable,
        _ => Request::Unknown,
    }
}

const MAX_REL_STEP: i32 = 1024;

#[derive(Debug)]
enum FieldValue {
    Str(String),
    Bool(bool),
    Int(i32),
    WindowCall(String),
    /// Closed `{ positive-int, positive-int }` pair (exec_cmd `size`).
    Pair(u32, u32),
}

struct ExprParser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> ExprParser<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, pos: 0 }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn skip_spaces(&mut self) {
        while self.peek() == Some(b' ') {
            self.pos += 1;
        }
    }

    fn starts_with(&self, literal: &str) -> bool {
        self.bytes[self.pos..].starts_with(literal.as_bytes())
    }

    fn expect(&mut self, literal: &str) -> Result<(), &'static str> {
        if self.starts_with(literal) {
            self.pos += literal.len();
            Ok(())
        } else {
            Err(ERR_UNSUPPORTED)
        }
    }

    fn parse_ident(&mut self) -> Result<String, &'static str> {
        let start = self.pos;
        while let Some(byte) = self.peek() {
            if byte.is_ascii_alphabetic() || byte == b'_' {
                self.pos += 1;
            } else {
                break;
            }
        }
        if self.pos == start {
            return Err(ERR_UNSUPPORTED);
        }
        let text =
            std::str::from_utf8(&self.bytes[start..self.pos]).map_err(|_| ERR_UNSUPPORTED)?;
        Ok(text.to_string())
    }

    fn parse_string(&mut self) -> Result<String, &'static str> {
        if self.peek() != Some(b'"') {
            return Err(ERR_UNSUPPORTED);
        }
        self.pos += 1;
        let start = self.pos;
        while let Some(byte) = self.peek() {
            if byte == b'"' {
                let text = std::str::from_utf8(&self.bytes[start..self.pos])
                    .map_err(|_| ERR_UNSUPPORTED)?;
                self.pos += 1;
                return Ok(text.to_string());
            }
            if !(0x20..=0x7e).contains(&byte) || byte == b'\\' {
                return Err(ERR_INVALID);
            }
            self.pos += 1;
        }
        Err(ERR_UNSUPPORTED)
    }

    fn parse_keyword_bool(&mut self) -> Result<bool, &'static str> {
        let value = if self.starts_with("true") {
            self.pos += 4;
            true
        } else if self.starts_with("false") {
            self.pos += 5;
            false
        } else {
            return Err(ERR_UNSUPPORTED);
        };
        if let Some(byte) = self.peek() {
            if byte.is_ascii_alphanumeric() || byte == b'_' {
                return Err(ERR_UNSUPPORTED);
            }
        }
        Ok(value)
    }

    fn parse_field_value(&mut self) -> Result<FieldValue, &'static str> {
        self.skip_spaces();
        if self.peek() == Some(b'"') {
            return Ok(FieldValue::Str(self.parse_string()?));
        }
        if self.starts_with("hl.get_window") {
            self.pos += "hl.get_window".len();
            self.skip_spaces();
            self.expect("(")?;
            self.skip_spaces();
            let selector = self.parse_string()?;
            self.skip_spaces();
            self.expect(")")?;
            return Ok(FieldValue::WindowCall(selector));
        }
        if self.peek() == Some(b'{') {
            self.pos += 1;
            self.skip_spaces();
            let width = self.parse_exec_dim_token()?;
            self.skip_spaces();
            self.expect(",")?;
            self.skip_spaces();
            let height = self.parse_exec_dim_token()?;
            self.skip_spaces();
            self.expect("}")?;
            return Ok(FieldValue::Pair(width, height));
        }
        if self.starts_with("true") || self.starts_with("false") {
            return Ok(FieldValue::Bool(self.parse_keyword_bool()?));
        }
        if matches!(self.peek(), Some(b'-') | Some(b'0'..=b'9')) {
            let start = self.pos;
            if self.peek() == Some(b'-') {
                self.pos += 1;
            }
            while self.peek().is_some_and(|byte| byte.is_ascii_digit()) {
                self.pos += 1;
            }
            let raw =
                std::str::from_utf8(&self.bytes[start..self.pos]).map_err(|_| ERR_UNSUPPORTED)?;
            return Ok(FieldValue::Int(parse_int_token(raw)?));
        }
        Err(ERR_UNSUPPORTED)
    }

    fn parse_exec_dim_token(&mut self) -> Result<u32, &'static str> {
        let start = self.pos;
        while self.peek().is_some_and(|byte| byte.is_ascii_digit()) {
            self.pos += 1;
        }
        if self.pos == start {
            return Err(ERR_UNSUPPORTED);
        }
        let raw = std::str::from_utf8(&self.bytes[start..self.pos]).map_err(|_| ERR_UNSUPPORTED)?;
        parse_exec_dim(raw)
    }

    fn parse_fields(&mut self) -> Result<BTreeMap<String, FieldValue>, &'static str> {
        self.skip_spaces();
        self.expect("{")?;
        let mut fields = BTreeMap::new();
        loop {
            self.skip_spaces();
            if self.peek() == Some(b'}') {
                self.pos += 1;
                return Ok(fields);
            }
            if fields.len() >= MAX_DISPATCH_FIELDS {
                return Err(ERR_UNSUPPORTED);
            }
            let name = self.parse_ident()?;
            self.skip_spaces();
            self.expect("=")?;
            let value = self.parse_field_value()?;
            if fields.insert(name, value).is_some() {
                return Err(ERR_UNSUPPORTED);
            }
            self.skip_spaces();
            match self.peek() {
                Some(b',') => {
                    self.pos += 1;
                    self.skip_spaces();
                    if self.peek() == Some(b'}') {
                        return Err(ERR_UNSUPPORTED);
                    }
                }
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(fields);
                }
                _ => return Err(ERR_UNSUPPORTED),
            }
        }
    }

    fn finish(&mut self) -> Result<(), &'static str> {
        self.skip_spaces();
        if self.pos == self.bytes.len() {
            Ok(())
        } else {
            Err(ERR_UNSUPPORTED)
        }
    }
}

fn parse_workspace_arg(value: &str, snapshot: &Snapshot) -> Result<u32, &'static str> {
    if value.is_empty()
        || value.len() > 4
        || !value.bytes().all(|b| b.is_ascii_digit())
        || (value.len() > 1 && value.starts_with('0'))
    {
        return Err(ERR_UNSUPPORTED);
    }
    let workspace: u32 = value.parse().map_err(|_| ERR_UNSUPPORTED)?;
    if workspace == 0 || workspace > snapshot.workspace_count {
        return Err(ERR_UNSUPPORTED);
    }
    Ok(workspace)
}

/// Resolve the closed pinned relative workspace selectors `r+1`, `r-1`,
/// `m+1` and `m-1` into a signed one-slot delta and the fixed-slot cyclic
/// absolute target. `m` and `r` coincide on the single output; Hyprland's
/// >10 workspace creation and named/empty selectors are not modelled.
fn relative_workspace(value: &str, snapshot: &Snapshot) -> Option<(i32, u32)> {
    let count = snapshot.workspace_count.max(1);
    let delta = match (value, snapshot.workspace) {
        ("r+1" | "m+1", ws) if (1..=count).contains(&ws) => 1,
        ("r-1" | "m-1", ws) if (1..=count).contains(&ws) => -1,
        _ => return None,
    };
    let ws = i64::from(snapshot.workspace);
    let slot = (ws - 1 + i64::from(delta)).rem_euclid(i64::from(count)) + 1;
    Some((delta, slot as u32))
}

/// Address hex of a syntactically valid bounded window reference token.
fn window_ref_hex(value: &str) -> Option<&str> {
    let raw = value.strip_prefix("address:")?;
    let hex = raw
        .strip_prefix("0x")
        .or_else(|| raw.strip_prefix("0X"))
        .unwrap_or(raw);
    (!hex.is_empty() && hex.len() <= 16 && hex.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .then_some(hex)
}

pub fn valid_window_ref_token(value: &str) -> bool {
    value.len() <= 80 && window_ref_hex(value).is_some()
}

/// Resolve one pinned Hyprland window selector against the mapped WM window
/// list in snapshot order (first match). See the module notes for the closed
/// selector set and documented non-claims.
fn parse_window_ref(value: &str, snapshot: &Snapshot) -> Result<u64, &'static str> {
    let selector = value.trim_matches(' ');
    if selector.is_empty()
        || selector.len() > rule_match::MAX_PATTERN_BYTES + 16
        || selector.chars().any(char::is_control)
    {
        return Err(ERR_UNSUPPORTED);
    }
    let focused = snapshot.windows.iter().find(|window| window.focused);
    if selector.starts_with("active") {
        return focused.map(|window| window.id).ok_or(ERR_UNSUPPORTED);
    }
    if selector.starts_with("floating") || selector.starts_with("tiled") {
        let want_float = selector.starts_with("floating");
        let workspace = focused.ok_or(ERR_UNSUPPORTED)?.workspace;
        return snapshot
            .windows
            .iter()
            .find(|window| window.floating == want_float && window.workspace == workspace)
            .map(|window| window.id)
            .ok_or(ERR_UNSUPPORTED);
    }
    if selector.starts_with("stableid:") {
        return Err(ERR_UNSUPPORTED);
    }
    if selector.starts_with("address:") {
        let hex = window_ref_hex(selector).ok_or(ERR_UNSUPPORTED)?;
        let id = u64::from_str_radix(hex, 16).map_err(|_| ERR_UNSUPPORTED)?;
        if id == 0 || !snapshot.windows.iter().any(|window| window.id == id) {
            return Err(ERR_UNSUPPORTED);
        }
        return Ok(id);
    }
    if let Some(raw) = selector.strip_prefix("pid:") {
        if raw.is_empty()
            || (raw.len() > 1 && raw.starts_with('0'))
            || !raw.bytes().all(|byte| byte.is_ascii_digit())
        {
            return Err(ERR_UNSUPPORTED);
        }
        let pid: u32 = raw.parse().map_err(|_| ERR_UNSUPPORTED)?;
        return snapshot
            .windows
            .iter()
            .find(|window| window.pid == pid)
            .map(|window| window.id)
            .ok_or(ERR_UNSUPPORTED);
    }
    let (pattern, field) = [
        ("class:", 0u8),
        ("initialclass:", 0),
        ("title:", 1),
        ("initialtitle:", 1),
        ("tag:", 2),
    ]
    .into_iter()
    .find_map(|(prefix, field)| selector.strip_prefix(prefix).map(|rest| (rest, field)))
    .unwrap_or((selector, 0));
    let matcher = rule_match::Matcher::compile(pattern).map_err(|_| ERR_UNSUPPORTED)?;
    for window in &snapshot.windows {
        let matched = match field {
            0 => matcher.is_full_match(&window.app_id),
            1 => matcher.is_full_match(&window.title),
            _ => window.tags.iter().try_fold(false, |found, tag| {
                if found {
                    return Ok(true);
                }
                matcher.is_full_match(tag)
            }),
        }
        .map_err(|_| ERR_UNSUPPORTED)?;
        if matched {
            return Ok(window.id);
        }
    }
    Err(ERR_UNSUPPORTED)
}

fn expect_str(value: &FieldValue) -> Result<&str, &'static str> {
    let FieldValue::Str(text) = value else {
        return Err(ERR_UNSUPPORTED);
    };
    Ok(text)
}

fn expect_bool(value: &FieldValue) -> Result<bool, &'static str> {
    let FieldValue::Bool(flag) = value else {
        return Err(ERR_UNSUPPORTED);
    };
    Ok(*flag)
}

fn parse_int_token(raw: &str) -> Result<i32, &'static str> {
    let digits = raw.strip_prefix('-').unwrap_or(raw);
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(ERR_UNSUPPORTED);
    }
    raw.parse::<i32>().map_err(|_| ERR_UNSUPPORTED)
}

fn parse_dim_token(raw: &str) -> Result<u32, &'static str> {
    let value = parse_int_token(raw)?;
    if value <= 0 || value as u32 > MAX_DIM {
        return Err(ERR_UNSUPPORTED);
    }
    Ok(value as u32)
}

fn parse_exec_dim(raw: &str) -> Result<u32, &'static str> {
    if raw.is_empty()
        || (raw.len() > 1 && raw.starts_with('0'))
        || !raw.bytes().all(|byte| byte.is_ascii_digit())
    {
        return Err(ERR_UNSUPPORTED);
    }
    let value: u32 = raw.parse().map_err(|_| ERR_UNSUPPORTED)?;
    (1..=MAX_DIM)
        .contains(&value)
        .then_some(value)
        .ok_or(ERR_UNSUPPORTED)
}

fn parse_optional_window_token(
    token: Option<&str>,
    snapshot: &Snapshot,
) -> Result<u64, &'static str> {
    match token {
        Some(token) => parse_window_ref(token, snapshot),
        None => focus_window_id(snapshot).ok_or(ERR_UNSUPPORTED),
    }
}

fn split_exact_pair(rest: &str) -> Result<(&str, &str), &'static str> {
    let args = rest.strip_prefix("exact ").ok_or(ERR_UNSUPPORTED)?;
    args.split_once(',').ok_or(ERR_UNSUPPORTED)
}

fn expect_int(value: &FieldValue) -> Result<i32, &'static str> {
    let FieldValue::Int(value) = value else {
        return Err(ERR_UNSUPPORTED);
    };
    Ok(*value)
}

/// Bound field set: every required key present and no unknown keys.
fn require_fields(
    fields: &BTreeMap<String, FieldValue>,
    required: &[&str],
    allowed: &[&str],
) -> Result<(), &'static str> {
    let ok = required.iter().all(|key| fields.contains_key(*key))
        && fields.keys().all(|key| allowed.contains(&key.as_str()));
    ok.then_some(()).ok_or(ERR_UNSUPPORTED)
}

fn short_direction(value: &str) -> Result<Direction, &'static str> {
    match value {
        "l" => Ok(Direction::Left),
        "r" => Ok(Direction::Right),
        "u" => Ok(Direction::Up),
        "d" => Ok(Direction::Down),
        _ => Err(ERR_UNSUPPORTED),
    }
}

fn finish_call(parser: &mut ExprParser<'_>) -> Result<(), &'static str> {
    parser.skip_spaces();
    parser.expect(")")?;
    parser.finish()
}

fn single_string_action(
    parser: &mut ExprParser<'_>,
    accept: impl FnOnce(&str) -> bool,
) -> Result<String, &'static str> {
    parser.skip_spaces();
    let value = parser.parse_string()?;
    finish_call(parser)?;
    accept(&value).then_some(value).ok_or(ERR_UNSUPPORTED)
}

/// Convert the parsed closed exec_cmd option table into the canonical
/// placement spec. Unknown keys, wrong value types, duplicate semantic fields
/// (`float` + `floating`) and out-of-range values all fail closed.
fn exec_options_spec(
    fields: &BTreeMap<String, FieldValue>,
) -> Result<Option<String>, &'static str> {
    if fields.is_empty() {
        return Ok(None);
    }
    let (mut float, mut no_focus, mut size, mut workspace) = (None, None, None, None);
    for (key, value) in fields {
        match key.as_str() {
            "float" | "floating" => {
                if float.is_some() {
                    return Err(ERR_UNSUPPORTED);
                }
                float = Some(expect_bool(value)?);
            }
            "no_initial_focus" => no_focus = Some(expect_bool(value)?),
            "size" => {
                size = Some(match value {
                    FieldValue::Str(text) => {
                        let (width, height) = text.split_once(' ').ok_or(ERR_UNSUPPORTED)?;
                        (parse_exec_dim(width)?, parse_exec_dim(height)?)
                    }
                    FieldValue::Pair(width, height) => (*width, *height),
                    _ => return Err(ERR_UNSUPPORTED),
                });
            }
            "workspace" => {
                workspace =
                    Some(placement::workspace_item(expect_str(value)?).ok_or(ERR_UNSUPPORTED)?);
            }
            _ => return Err(ERR_UNSUPPORTED),
        }
    }
    let mut items = Vec::new();
    if let Some(float) = float {
        items.push(format!("float={}", u8::from(float)));
    }
    if let Some(no_focus) = no_focus {
        items.push(format!("nofocus={}", u8::from(no_focus)));
    }
    if let Some((width, height)) = size {
        items.push(format!("size={width}x{height}"));
    }
    if let Some(workspace) = workspace {
        items.push(workspace);
    }
    let spec = items.join(",");
    placement::validate_spec(&spec).map_err(|_| ERR_UNSUPPORTED)?;
    Ok(Some(spec))
}

fn parse_window_field(value: &FieldValue, snapshot: &Snapshot) -> Result<u64, &'static str> {
    match value {
        FieldValue::Str(selector) | FieldValue::WindowCall(selector) => {
            parse_window_ref(selector, snapshot)
        }
        FieldValue::Bool(_) | FieldValue::Int(_) | FieldValue::Pair(..) => Err(ERR_UNSUPPORTED),
    }
}

fn resolve_window_field(
    fields: &BTreeMap<String, FieldValue>,
    snapshot: &Snapshot,
) -> Result<u64, &'static str> {
    match fields.get("window") {
        Some(value) => parse_window_field(value, snapshot),
        None => focus_window_id(snapshot).ok_or(ERR_UNSUPPORTED),
    }
}

fn checked_exec_command(
    command: &str,
    placement: Option<String>,
) -> Result<DispatchAction, &'static str> {
    if command.is_empty()
        || command.len() > 1024
        || command.chars().any(char::is_control)
        || command.trim() != command
    {
        return Err(ERR_UNSUPPORTED);
    }
    if let Some(spec) = placement.as_deref() {
        placement::validate_spec(spec).map_err(|_| ERR_UNSUPPORTED)?;
    }
    Ok(DispatchAction::ExecCommand {
        command: command.to_string(),
        placement,
    })
}

fn parse_mods_mask(text: &str) -> Result<u32, &'static str> {
    if text.is_empty() || text.len() > MAX_TOKEN_BYTES {
        return Err(ERR_UNSUPPORTED);
    }
    let mut mods = 0u32;
    for token in text.split(' ') {
        if token.is_empty() {
            return Err(ERR_UNSUPPORTED);
        }
        mods |= parse_modifier(token).ok_or(ERR_UNSUPPORTED)?;
    }
    if mods == 0 || mods & !MOD_ALLOWED_MASK != 0 {
        return Err(ERR_UNSUPPORTED);
    }
    Ok(mods)
}

fn parse_key_name(token: &str) -> Result<u32, &'static str> {
    if token.is_empty() || token.len() > MAX_TOKEN_BYTES {
        return Err(ERR_UNSUPPORTED);
    }
    let keycode = parse_key_token(token).ok_or(ERR_UNSUPPORTED)?;
    if is_pointer_pseudo_keycode(keycode) {
        return Err(ERR_UNSUPPORTED);
    }
    Ok(keycode)
}

fn parse_sendshortcut(rest: &str) -> Result<DispatchAction, &'static str> {
    let mut fields = rest.split(',');
    let (Some(mods), Some(key), Some(window), None) =
        (fields.next(), fields.next(), fields.next(), fields.next())
    else {
        return Err(ERR_UNSUPPORTED);
    };
    let mods = parse_mods_mask(mods.trim_matches(' '))?;
    let keycode = parse_key_name(key.trim_matches(' '))?;
    match window.trim_matches(' ') {
        "" | "activewindow" => {}
        _ => return Err(ERR_UNSUPPORTED),
    }
    Ok(DispatchAction::SendShortcut { mods, keycode })
}

fn fullscreen_dispatch(
    snapshot: &Snapshot,
    window: u64,
    mode: u8,
    action: Option<&str>,
) -> Result<DispatchAction, &'static str> {
    if action.is_none() && mode == 2 {
        return Ok(DispatchAction::ToggleFullscreen(window));
    }
    let current = window_entry(snapshot, window).ok_or(ERR_UNSUPPORTED)?;
    let label = if mode == 1 { "maximized" } else { "fullscreen" };
    let mode = match (action.unwrap_or("toggle"), current.fullscreen == mode) {
        ("toggle", true) | ("unset", true) => "none",
        ("toggle", false) | ("set", false) => label,
        ("set", true) | ("unset", false) => return Ok(DispatchAction::Noop),
        _ => return Err(ERR_UNSUPPORTED),
    };
    Ok(DispatchAction::SetFullscreen { window, mode })
}

/// Parse one closed safe dispatch expression against the current snapshot.
pub fn parse_dispatch(
    expression: &str,
    snapshot: &Snapshot,
) -> Result<DispatchAction, &'static str> {
    if expression.is_empty()
        || expression.len() > MAX_DISPATCH_BYTES
        || !expression.bytes().all(|byte| (0x20..=0x7e).contains(&byte))
        || expression.as_bytes().contains(&b'\\')
    {
        return Err(ERR_INVALID);
    }
    let trimmed = expression.trim_matches(' ');
    if trimmed.is_empty() {
        return Err(ERR_INVALID);
    }
    if trimmed == "o.universal_paste" {
        return Ok(DispatchAction::UniversalPaste);
    }
    if matches!(
        trimmed,
        "hl.dsp.exec_cmd(\"omarchy-launch-shell\")" | "hl.dsp.exec_cmd('omarchy-launch-shell')"
    ) {
        return Ok(DispatchAction::LaunchShellLauncher);
    }
    if trimmed == "hl.dsp.exit()" {
        return Ok(DispatchAction::Exit);
    }
    if let Some(rest) = trimmed.strip_prefix("hl.dsp.exec_cmd(") {
        let mut parser = ExprParser::new(rest.as_bytes());
        parser.skip_spaces();
        let command = parser.parse_string()?;
        parser.skip_spaces();
        let placement = if parser.peek() == Some(b',') {
            parser.pos += 1;
            let fields = parser.parse_fields()?;
            exec_options_spec(&fields)?
        } else {
            None
        };
        finish_call(&mut parser)?;
        return checked_exec_command(&command, placement);
    }
    if let Some(rest) = trimmed.strip_prefix("workspace ") {
        let rest = rest.trim_matches(' ');
        if let Some((delta, _)) = relative_workspace(rest, snapshot) {
            return Ok(DispatchAction::WorkspaceRelative(delta));
        }
        return Ok(DispatchAction::Workspace(parse_workspace_arg(
            rest, snapshot,
        )?));
    }
    if let Some(rest) = trimmed.strip_prefix("sendshortcut ") {
        return parse_sendshortcut(rest);
    }
    if let Some(rest) = trimmed.strip_prefix("focuswindow ") {
        let window = parse_window_ref(rest.trim_matches(' '), snapshot)?;
        return Ok(DispatchAction::FocusWindow(window));
    }
    for (prefix, kind) in [("togglefloating ", 0u8), ("pin ", 1), ("centerwindow ", 2)] {
        if let Some(rest) = trimmed.strip_prefix(prefix) {
            let window = parse_window_ref(rest.trim_matches(' '), snapshot)?;
            return Ok(match kind {
                0 => DispatchAction::ToggleFloat(window),
                1 => DispatchAction::PinWindow {
                    window,
                    pinned: None,
                },
                _ => DispatchAction::CenterFloat(window),
            });
        }
    }
    if let Some(rest) = trimmed.strip_prefix("alterzorder ") {
        let (mode, window) = rest.split_once(' ').ok_or(ERR_UNSUPPORTED)?;
        let top = match mode {
            "top" => true,
            "bottom" => false,
            _ => return Err(ERR_UNSUPPORTED),
        };
        return Ok(DispatchAction::AlterZorder {
            window: parse_window_ref(window.trim_matches(' '), snapshot)?,
            top,
        });
    }
    if let Some(rest) = trimmed.strip_prefix("tagwindow ") {
        let (tag, window) = rest.split_once(' ').ok_or(ERR_UNSUPPORTED)?;
        let add = match tag.as_bytes().first() {
            Some(b'+') => true,
            Some(b'-') => false,
            _ => return Err(ERR_UNSUPPORTED),
        };
        if !valid_window_tag(&tag[1..]) {
            return Err(ERR_UNSUPPORTED);
        }
        return Ok(DispatchAction::TagWindow {
            window: parse_window_ref(window.trim_matches(' '), snapshot)?,
            tag: tag[1..].to_string(),
            add,
        });
    }
    if let Some(rest) = trimmed.strip_prefix("exec ") {
        return checked_exec_command(rest.trim_matches(' '), None);
    }
    if let Some(rest) = trimmed.strip_prefix("fullscreenstate ") {
        let mut tokens = rest.split(' ');
        let internal = parse_int_token(tokens.next().ok_or(ERR_UNSUPPORTED)?)?;
        let client = parse_int_token(tokens.next().ok_or(ERR_UNSUPPORTED)?)?;
        if tokens.next().is_some() {
            return Err(ERR_UNSUPPORTED);
        }
        let window = focus_window_id(snapshot).ok_or(ERR_UNSUPPORTED)?;
        let current = window_entry(snapshot, window).ok_or(ERR_UNSUPPORTED)?;
        // Pinned legacy `fullscreenstate` calls the pair action directly, so
        // an exact non-zero pair repeats as set/unset to clear both axes.
        let pair = (
            i32::from(current.fullscreen),
            i32::from(current.fullscreen_client),
        );
        let clears = pair != (0, 0) && pair == (internal, client);
        let action = if clears { "unset" } else { "set" };
        return Ok(DispatchAction::SetFullscreenState {
            window,
            internal,
            client,
            action,
        });
    }
    if trimmed == "fullscreen" || trimmed.starts_with("fullscreen ") {
        let mut tokens = trimmed.strip_prefix("fullscreen ").unwrap_or("").split(' ');
        let mode = if tokens.next() == Some("1") { 1u8 } else { 2u8 };
        let action = tokens.next();
        if tokens.next().is_some() {
            return Err(ERR_UNSUPPORTED);
        }
        let window = focus_window_id(snapshot).ok_or(ERR_UNSUPPORTED)?;
        return fullscreen_dispatch(snapshot, window, mode, action);
    }
    if let Some(rest) = trimmed.strip_prefix("resizewindowpixel ") {
        let (dims, window) = split_exact_pair(rest)?;
        let mut tokens = dims.split(' ');
        let width = parse_dim_token(tokens.next().ok_or(ERR_UNSUPPORTED)?)?;
        let height = parse_dim_token(tokens.next().ok_or(ERR_UNSUPPORTED)?)?;
        if tokens.next().is_some() {
            return Err(ERR_UNSUPPORTED);
        }
        return Ok(DispatchAction::ResizeFloat {
            window: parse_window_ref(window, snapshot)?,
            width,
            height,
        });
    }
    if let Some(rest) = trimmed.strip_prefix("movewindowpixel ") {
        let (coords, window) = split_exact_pair(rest)?;
        let mut tokens = coords.split(' ');
        let x = parse_int_token(tokens.next().ok_or(ERR_UNSUPPORTED)?)?;
        let y = parse_int_token(tokens.next().ok_or(ERR_UNSUPPORTED)?)?;
        if tokens.next().is_some() || x.unsigned_abs() > MAX_DIM || y.unsigned_abs() > MAX_DIM {
            return Err(ERR_UNSUPPORTED);
        }
        return Ok(DispatchAction::MoveFloat {
            window: parse_window_ref(window, snapshot)?,
            x,
            y,
        });
    }
    if let Some(rest) = trimmed.strip_prefix("resizeactive ") {
        let tokens: Vec<&str> = rest.split(' ').collect();
        let (exact, tail) = if tokens.first() == Some(&"exact") {
            (true, &tokens[1..])
        } else {
            (false, &tokens[..])
        };
        if !(2..=3).contains(&tail.len()) {
            return Err(ERR_UNSUPPORTED);
        }
        let window = parse_optional_window_token(tail.get(2).copied(), snapshot)?;
        if exact {
            return Ok(DispatchAction::ResizeFloat {
                window,
                width: parse_dim_token(tail[0])?,
                height: parse_dim_token(tail[1])?,
            });
        }
        let (x, y) = (parse_int_token(tail[0])?, parse_int_token(tail[1])?);
        if (x == 0 && y == 0)
            || x.unsigned_abs() > MAX_REL_STEP as u32
            || y.unsigned_abs() > MAX_REL_STEP as u32
        {
            return Err(ERR_UNSUPPORTED);
        }
        return Ok(DispatchAction::ResizeWindow { window, x, y });
    }
    if let Some(rest) = trimmed.strip_prefix("moveactive ") {
        let tokens: Vec<&str> = rest.split(' ').collect();
        if !(2..=3).contains(&tokens.len()) {
            return Err(ERR_UNSUPPORTED);
        }
        let x = parse_int_token(tokens[0])?;
        let y = parse_int_token(tokens[1])?;
        if x.unsigned_abs() > MAX_DIM || y.unsigned_abs() > MAX_DIM {
            return Err(ERR_UNSUPPORTED);
        }
        let window = parse_optional_window_token(tokens.get(2).copied(), snapshot)?;
        return Ok(DispatchAction::MoveFloat { window, x, y });
    }
    if let Some(rest) = trimmed.strip_prefix("o.workspaces.") {
        let mut parser = ExprParser::new(rest.as_bytes());
        let method = parser.parse_ident()?;
        parser.skip_spaces();
        parser.expect("(")?;
        let action = match method.as_str() {
            "focus" | "move_window" => {
                parser.skip_spaces();
                let start = parser.pos;
                while parser.peek().is_some_and(|byte| byte.is_ascii_digit()) {
                    parser.pos += 1;
                }
                let slot_text = std::str::from_utf8(&parser.bytes[start..parser.pos])
                    .map_err(|_| ERR_UNSUPPORTED)?;
                let workspace = parse_workspace_arg(slot_text, snapshot)?;
                parser.skip_spaces();
                let extra = parser.peek() == Some(b',');
                if extra {
                    parser.pos += 1;
                    parser.skip_spaces();
                }
                if method == "focus" {
                    if extra && parser.parse_string()? != snapshot.output_name {
                        return Err(ERR_UNSUPPORTED);
                    }
                    finish_call(&mut parser)?;
                    DispatchAction::Workspace(workspace)
                } else {
                    let follow = if extra {
                        if parser.parse_keyword_bool()? {
                            return Err(ERR_UNSUPPORTED);
                        }
                        false
                    } else {
                        true
                    };
                    finish_call(&mut parser)?;
                    match focus_window_id(snapshot) {
                        Some(window) => DispatchAction::MoveWindow {
                            window,
                            workspace,
                            follow,
                        },
                        None => DispatchAction::Noop,
                    }
                }
            }
            "move_to_monitor" | "move_window_to_monitor" => {
                single_string_action(&mut parser, |value| short_direction(value).is_ok())?;
                DispatchAction::Noop
            }
            _ => return Err(ERR_UNSUPPORTED),
        };
        return Ok(action);
    }
    let mut parser = ExprParser::new(trimmed.as_bytes());
    if !parser.starts_with("hl.dsp.") {
        return Err(ERR_UNSUPPORTED);
    }
    parser.pos += "hl.dsp.".len();
    let mut path = Vec::new();
    loop {
        path.push(parser.parse_ident()?);
        if parser.peek() == Some(b'.') {
            parser.pos += 1;
        } else {
            break;
        }
        if path.len() >= 4 {
            return Err(ERR_UNSUPPORTED);
        }
    }
    parser.skip_spaces();
    parser.expect("(")?;
    let path: Vec<&str> = path.iter().map(String::as_str).collect();
    if parser.peek() == Some(b')') {
        parser.pos += 1;
        parser.finish()?;
        if matches!(path.as_slice(), ["window", "drag"] | ["window", "resize"]) {
            return Ok(DispatchAction::EndPointerInteraction);
        }
        let window = focus_window_id(snapshot).ok_or(ERR_UNSUPPORTED)?;
        return match path.as_slice() {
            ["window", "close"] => Ok(DispatchAction::CloseWindow(window)),
            ["window", "bring_to_top"] => Ok(DispatchAction::AlterZorder { window, top: true }),
            ["window", "cycle_next"] => Ok(DispatchAction::FocusCycle(true)),
            ["group", "toggle"] => Ok(DispatchAction::Group("toggle")),
            ["group", "next"] => Ok(DispatchAction::Group("next")),
            ["group", "prev"] => Ok(DispatchAction::Group("prev")),
            _ => Err(ERR_UNSUPPORTED),
        };
    }
    if path.as_slice() == ["workspace", "toggle_special"] {
        let name = single_string_action(&mut parser, valid_special_name)?;
        return Ok(DispatchAction::ToggleSpecial(name));
    }
    if path.as_slice() == ["layout"] {
        single_string_action(&mut parser, |action| action == "togglesplit")?;
        return Ok(DispatchAction::ToggleSplit);
    }
    if path.as_slice() == ["global"] {
        let target =
            single_string_action(&mut parser, |target| global_target_parts(target).is_some())?;
        return Ok(DispatchAction::GlobalShortcut(target));
    }
    let fields = parser.parse_fields()?;
    finish_call(&mut parser)?;
    match path.as_slice() {
        ["focus"] => {
            if fields.len() != 1 {
                return Err(ERR_UNSUPPORTED);
            }
            let (key, value) = fields.iter().next().ok_or(ERR_UNSUPPORTED)?;
            match key.as_str() {
                "workspace" => {
                    let workspace = expect_str(value)?;
                    if let Some((delta, _)) = relative_workspace(workspace, snapshot) {
                        Ok(DispatchAction::WorkspaceRelative(delta))
                    } else if workspace == "previous_per_monitor" {
                        Ok(DispatchAction::WorkspacePrevious)
                    } else {
                        Ok(DispatchAction::Workspace(parse_workspace_arg(
                            workspace, snapshot,
                        )?))
                    }
                }
                "monitor" => {
                    let monitor = expect_str(value)?;
                    if monitor == snapshot.output_name || matches!(monitor, "+1" | "-1") {
                        Ok(DispatchAction::Noop)
                    } else {
                        Err(ERR_UNSUPPORTED)
                    }
                }
                "direction" => {
                    short_direction(expect_str(value)?).map(DispatchAction::FocusDirection)
                }
                "window" => Ok(DispatchAction::FocusWindow(parse_window_field(
                    value, snapshot,
                )?)),
                _ => Err(ERR_UNSUPPORTED),
            }
        }
        ["window", "set_prop"] => {
            require_fields(
                &fields,
                &["prop", "value", "window"],
                &["prop", "value", "window"],
            )?;
            let window = parse_window_field(&fields["window"], snapshot)?;
            match expect_str(&fields["prop"])? {
                "no_anim" => match expect_str(&fields["value"])? {
                    "1" | "unset" => Ok(DispatchAction::Noop),
                    _ => Err(ERR_UNSUPPORTED),
                },
                "opaque" => {
                    let opaque = match expect_str(&fields["value"])? {
                        "true" => Some(true),
                        "false" => Some(false),
                        "toggle" => None,
                        _ => return Err(ERR_UNSUPPORTED),
                    };
                    Ok(DispatchAction::SetWindowOpaque { window, opaque })
                }
                _ => Err(ERR_UNSUPPORTED),
            }
        }
        ["window", "move"] => {
            if fields.contains_key("out_of_group") || fields.contains_key("into_group") {
                if fields.len() != 1 {
                    return Err(ERR_UNSUPPORTED);
                }
                if let Some(value) = fields.get("out_of_group") {
                    return expect_bool(value)?
                        .then_some(DispatchAction::Group("move-out"))
                        .ok_or(ERR_UNSUPPORTED);
                }
                let target = match expect_str(&fields["into_group"])? {
                    "l" => "move-into left",
                    "r" => "move-into right",
                    "u" => "move-into up",
                    "d" => "move-into down",
                    _ => return Err(ERR_UNSUPPORTED),
                };
                return Ok(DispatchAction::Group(target));
            }
            if fields.contains_key("workspace") {
                require_fields(&fields, &["workspace"], &["workspace", "window", "follow"])?;
                let workspace_arg = expect_str(&fields["workspace"])?;
                let follow = match fields.get("follow") {
                    Some(value) => expect_bool(value)?,
                    None => true,
                };
                let window = resolve_window_field(&fields, snapshot)?;
                if let Some(name) = workspace_arg.strip_prefix("special:") {
                    if !valid_special_name(name) {
                        return Err(ERR_UNSUPPORTED);
                    }
                    return Ok(DispatchAction::MoveWindowSpecial {
                        window,
                        special: name.to_string(),
                        follow,
                    });
                }
                let workspace = match relative_workspace(workspace_arg, snapshot) {
                    Some((_, target)) => target,
                    None => parse_workspace_arg(workspace_arg, snapshot)?,
                };
                Ok(DispatchAction::MoveWindow {
                    window,
                    workspace,
                    follow,
                })
            } else {
                let relative = fields
                    .get("relative")
                    .map(expect_bool)
                    .transpose()?
                    .unwrap_or(false);
                require_fields(&fields, &["x", "y"], &["x", "y", "relative", "window"])?;
                let x = expect_int(&fields["x"])?;
                let y = expect_int(&fields["y"])?;
                let window = resolve_window_field(&fields, snapshot)?;
                if relative {
                    if x.unsigned_abs() > MAX_REL_STEP as u32
                        || y.unsigned_abs() > MAX_REL_STEP as u32
                    {
                        return Err(ERR_UNSUPPORTED);
                    }
                    return Ok(DispatchAction::MoveFloatRel { window, x, y });
                }
                if x.unsigned_abs() > MAX_DIM || y.unsigned_abs() > MAX_DIM {
                    return Err(ERR_UNSUPPORTED);
                }
                Ok(DispatchAction::MoveFloat { window, x, y })
            }
        }
        ["window", "tag"] => {
            require_fields(&fields, &["tag"], &["tag", "window"])?;
            let raw = expect_str(&fields["tag"])?;
            let (add, name) = match raw.as_bytes().first() {
                Some(b'+') => (true, &raw[1..]),
                Some(b'-') => (false, &raw[1..]),
                _ => return Err(ERR_UNSUPPORTED),
            };
            if !valid_window_tag(name) {
                return Err(ERR_UNSUPPORTED);
            }
            let window = resolve_window_field(&fields, snapshot)?;
            Ok(DispatchAction::TagWindow {
                window,
                tag: name.to_string(),
                add,
            })
        }
        ["window", "close"] => {
            require_fields(&fields, &[], &["window"])?;
            Ok(DispatchAction::CloseWindow(resolve_window_field(
                &fields, snapshot,
            )?))
        }
        ["window", "cycle_next"] => {
            require_fields(&fields, &[], &["next"])?;
            Ok(DispatchAction::FocusCycle(match fields.get("next") {
                None => true,
                Some(value) => expect_bool(value)?,
            }))
        }
        ["group", "active"] => {
            require_fields(&fields, &["index"], &["index"])?;
            let index = expect_int(&fields["index"])?;
            if !(1..=8).contains(&index) {
                return Err(ERR_UNSUPPORTED);
            }
            Ok(DispatchAction::GroupActive(index as u32))
        }
        ["window", "float"] => {
            require_fields(&fields, &["action"], &["action", "window"])?;
            let action = expect_str(&fields["action"])?;
            let window = resolve_window_field(&fields, snapshot)?;
            let floating = window_entry(snapshot, window)
                .ok_or(ERR_UNSUPPORTED)?
                .floating;
            match action {
                "toggle" => Ok(DispatchAction::ToggleFloat(window)),
                "on" if floating => Ok(DispatchAction::Noop),
                "off" if !floating => Ok(DispatchAction::Noop),
                "on" | "off" => Ok(DispatchAction::ToggleFloat(window)),
                _ => Err(ERR_UNSUPPORTED),
            }
        }
        ["window", "fullscreen"] => {
            require_fields(&fields, &[], &["mode", "window", "action", "layout_aware"])?;
            let mode = match fields.get("mode").map(expect_str).transpose()? {
                None | Some("fullscreen" | "0") => 2u8,
                Some("maximized" | "1") => 1u8,
                Some(_) => return Err(ERR_UNSUPPORTED),
            };
            let action = fields.get("action").map(expect_str).transpose()?;
            let _ = fields.get("layout_aware").map(expect_bool).transpose()?;
            let window = resolve_window_field(&fields, snapshot)?;
            fullscreen_dispatch(snapshot, window, mode, action.as_deref())
        }
        ["window", "fullscreen_state"] => {
            require_fields(
                &fields,
                &["internal", "client"],
                &["internal", "client", "window", "action", "layout_aware"],
            )?;
            let internal = expect_int(&fields["internal"])?;
            let client = expect_int(&fields["client"])?;
            let action = match fields.get("action").map(expect_str).transpose()? {
                None | Some("set") => "set",
                Some("toggle") => "toggle",
                Some("unset") => "unset",
                Some(_) => return Err(ERR_UNSUPPORTED),
            };
            let _ = fields.get("layout_aware").map(expect_bool).transpose()?;
            let window = resolve_window_field(&fields, snapshot)?;
            Ok(DispatchAction::SetFullscreenState {
                window,
                internal,
                client,
                action,
            })
        }
        ["window", "resize"] => {
            let relative = fields
                .get("relative")
                .map(expect_bool)
                .transpose()?
                .unwrap_or(false);
            require_fields(&fields, &["x", "y"], &["x", "y", "relative", "window"])?;
            let x = expect_int(&fields["x"])?;
            let y = expect_int(&fields["y"])?;
            if relative {
                if (x == 0 && y == 0)
                    || x.unsigned_abs() > MAX_REL_STEP as u32
                    || y.unsigned_abs() > MAX_REL_STEP as u32
                {
                    return Err(ERR_UNSUPPORTED);
                }
                let window = resolve_window_field(&fields, snapshot)?;
                if focus_window_id(snapshot) != Some(window) {
                    return Err(ERR_UNSUPPORTED);
                }
                return Ok(DispatchAction::ResizeWindow { window, x, y });
            }
            if x <= 0 || y <= 0 || x as u32 > MAX_DIM || y as u32 > MAX_DIM {
                return Err(ERR_UNSUPPORTED);
            }
            let window = resolve_window_field(&fields, snapshot)?;
            Ok(DispatchAction::ResizeFloat {
                window,
                width: x as u32,
                height: y as u32,
            })
        }
        ["window", "pin"] => {
            require_fields(&fields, &[], &["action", "window"])?;
            let pinned = match fields.get("action") {
                None => None,
                Some(value) => match expect_str(value)? {
                    "toggle" => None,
                    "on" => Some(true),
                    "off" => Some(false),
                    _ => return Err(ERR_UNSUPPORTED),
                },
            };
            let window = resolve_window_field(&fields, snapshot)?;
            Ok(DispatchAction::PinWindow { window, pinned })
        }
        ["window", "center"] => {
            require_fields(&fields, &[], &["window"])?;
            let window = resolve_window_field(&fields, snapshot)?;
            Ok(DispatchAction::CenterFloat(window))
        }
        ["window", "swap"] => {
            require_fields(&fields, &["direction"], &["direction"])?;
            Ok(DispatchAction::SwapDirection(short_direction(expect_str(
                &fields["direction"],
            )?)?))
        }
        ["window", "alter_zorder"] => {
            require_fields(&fields, &["mode"], &["mode", "window"])?;
            let top = match expect_str(&fields["mode"])? {
                "top" => true,
                "bottom" => false,
                _ => return Err(ERR_UNSUPPORTED),
            };
            let window = resolve_window_field(&fields, snapshot)?;
            Ok(DispatchAction::AlterZorder { window, top })
        }
        ["dpms"] => {
            require_fields(&fields, &[], &["action", "monitor"])?;
            let action = match fields.get("action").map(expect_str).transpose()? {
                None | Some("") | Some("toggle") => "toggle",
                Some("enable" | "on") => "enable",
                Some("disable" | "off") => "disable",
                Some(_) => return Err(ERR_UNSUPPORTED),
            };
            let monitor = match fields.get("monitor").map(expect_str).transpose()? {
                None => None,
                Some(m) if m == "current" || m == snapshot.output_name => Some(m.to_string()),
                Some(_) => return Err(ERR_UNSUPPORTED),
            };
            Ok(DispatchAction::Dpms { action, monitor })
        }
        ["cursor", "move"] => {
            require_fields(&fields, &["x", "y"], &["x", "y"])?;
            let (x, y) = (expect_int(&fields["x"])?, expect_int(&fields["y"])?);
            if !(0..snapshot.output_width as i32).contains(&x)
                || !(0..snapshot.output_height as i32).contains(&y)
            {
                return Err(ERR_UNSUPPORTED);
            }
            Ok(DispatchAction::PointerWarp { x, y })
        }
        ["send_key_state"] => {
            require_fields(
                &fields,
                &["mods", "key", "state"],
                &["mods", "key", "state", "window"],
            )?;
            let mods = parse_mods_mask(expect_str(&fields["mods"])?)?;
            let keycode = parse_key_name(expect_str(&fields["key"])?)?;
            let down = match expect_str(&fields["state"])? {
                "down" => true,
                "up" => false,
                _ => return Err(ERR_UNSUPPORTED),
            };
            if let Some(window) = fields.get("window") {
                match expect_str(window)? {
                    "" | "activewindow" => {}
                    _ => return Err(ERR_UNSUPPORTED),
                }
            }
            Ok(DispatchAction::SendKeyState {
                mods,
                keycode,
                down,
            })
        }
        _ => Err(ERR_UNSUPPORTED),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex_encode(value: &str) -> String {
        let mut out = String::new();
        for byte in value.as_bytes() {
            out.push_str(&format!("{byte:02x}"));
        }
        out
    }

    #[derive(Clone)]
    struct StateWin {
        key: &'static str,
        id: u64,
        ws: u32,
        focused: bool,
        visible: bool,
        app: &'static str,
        title: &'static str,
        floating: bool,
        fullscreen: u8,
    }

    fn state_text(
        session: &str,
        active: u32,
        focus: Option<&str>,
        locked: bool,
        usable: (u32, u32, u32, u32),
        windows: &[StateWin],
    ) -> String {
        let mut out = String::from("ok\n");
        out.push_str("v=1\n");
        out.push_str(&format!("session_id={session}\n"));
        out.push_str("pid=1000\nwl_socket=wayland-0\nsession_time=1700000000\n");
        out.push_str("output_name=HEADLESS-1\n");
        out.push_str("output_width=320\noutput_height=240\noutput_scale=1\n");
        out.push_str("wm=1\n");
        out.push_str("wm_layout=dwindle\nwm_gaps_in=0\nwm_gaps_out=0\nwm_border_size=0\n");
        out.push_str(
            "decoration_rounding=0\nanimations_enabled=0\ndecoration_blur=0\ndecoration_shadow=0\n",
        );
        out.push_str("misc_disable_autoreload=1\ndebug_suppress_errors=0\n");
        out.push_str("keymap_layout=us\nkeymap_variant=\n");
        out.push_str(&format!("workspace={active}\nworkspace_count=10\n"));
        for ws in 1..=10u32 {
            let count = windows.iter().filter(|w| w.ws == ws).count();
            out.push_str(&format!(
                "workspace_entry={ws},{},{count}\n",
                u8::from(ws == active)
            ));
        }
        out.push_str(&format!("focus_key={}\n", focus.unwrap_or("-")));
        out.push_str("focus_app_hex=\nfocus_title_hex=\n");
        out.push_str("pointer_x=-1\npointer_y=-1\n");
        out.push_str(&format!(
            "locked={}\nlock_phase={}\ndpms_status=1\nbackend=error\n",
            u8::from(locked),
            if locked { "locked" } else { "unlocked" }
        ));
        out.push_str(
            "theme_source=default\ntheme_background=-\ntheme_foreground=-\ntheme_accent=-\n",
        );
        out.push_str(&format!(
            "usable_area={},{},{},{}\nlayers_mapped=0\n",
            usable.0, usable.1, usable.2, usable.3
        ));
        for window in windows {
            out.push_str(&format!(
                "window={},{},0,0,320,240,{},{},{},{}\n",
                window.key,
                window.ws,
                u8::from(window.focused),
                u8::from(window.visible),
                hex_encode(window.app),
                hex_encode(window.title)
            ));
            out.push_str(&format!(
                "window_meta={},{},{},{},{}\n",
                window.key,
                window.id,
                u8::from(window.floating),
                window.fullscreen,
                window.fullscreen
            ));
            out.push_str(&format!("window_pin={},0\n", window.key));
            out.push_str(&format!("window_pid={},77\n", window.key));
        }
        out.push_str(&format!(
            "windows_total={}\nwindows_emitted={}\ntruncated=0\nend\n",
            windows.len(),
            windows.len()
        ));
        out
    }

    fn win(
        id: u64,
        key: &str,
        ws: u32,
        app: &str,
        title: &str,
        floating: bool,
        fullscreen: bool,
    ) -> WindowEntry {
        WindowEntry {
            key: key.to_string(),
            id,
            workspace: ws,
            x: 0,
            y: 0,
            width: 160,
            height: 240,
            focused: false,
            visible: ws == 1,
            app_id: app.to_string(),
            title: title.to_string(),
            floating,
            fullscreen: if fullscreen { 2 } else { 0 },
            fullscreen_client: if fullscreen { 2 } else { 0 },
            pinned: false,
            pid: 0,
            tags: Vec::new(),
            opacity_active_milli: 1000,
            opacity_inactive_milli: 1000,
            opaque: false,
        }
    }

    fn snap(
        session: &str,
        active: u32,
        focus: Option<&str>,
        windows: Vec<WindowEntry>,
    ) -> Snapshot {
        let mut workspaces = Vec::new();
        for ws in 1..=10u32 {
            workspaces.push(WorkspaceEntry {
                id: ws,
                active: ws == active,
                windows: windows.iter().filter(|w| w.workspace == ws).count() as u32,
                layout: "dwindle",
            });
        }
        Snapshot {
            generation: 0,
            session_id: session.to_string(),
            pid: 1000,
            wl_socket: "wayland-0".to_string(),
            session_time: 1_700_000_000,
            output_name: "HEADLESS-1".to_string(),
            output_width: 320,
            output_height: 240,
            output_scale: 1,
            wm: true,
            workspace: active,
            workspace_count: 10,
            workspaces,
            specials: Vec::new(),
            focus: focus.map(str::to_string),
            pointer_x: -1,
            pointer_y: -1,
            locked: false,
            lock_phase: "unlocked".to_string(),
            dpms_status: true,
            backend: "error".to_string(),
            wm_layout: "dwindle".to_string(),
            wm_gaps_in: 0,
            wm_gaps_out: 0,
            wm_border_size: 0,
            decoration_rounding: 0,
            animations_enabled: false,
            decoration_blur: false,
            decoration_shadow: false,
            misc_disable_autoreload: true,
            debug_suppress_errors: false,
            keymap_layout: Some("us".to_string()),
            keymap_variant: Some(String::new()),
            usable_area: (0, 0, 320, 240),
            layers: Vec::new(),
            windows,
            windows_total: 0,
            truncated: false,
        }
    }

    fn parse_ok(text: &str) -> Snapshot {
        parse_state_response(text).expect("parse state")
    }

    #[test]
    fn parses_scrolling_layout_negative_coordinates_and_json_tiled_layout() {
        let base = state_text(
            "0123456789abcdef",
            1,
            Some("1:10"),
            false,
            (0, 0, 320, 240),
            &[StateWin {
                key: "1:10",
                id: 7,
                ws: 1,
                focused: true,
                visible: true,
                app: "pikes.alpha",
                title: "alpha",
                floating: false,
                fullscreen: 0,
            }],
        );
        let text = base
            .replace("wm_layout=dwindle", "wm_layout=scrolling")
            .replace(
                "workspace_entry=1,1,1\n",
                "workspace_entry=1,1,1,scrolling\n",
            )
            .replace(
                "window=1:10,1,0,0,320,240,",
                "window=1:10,1,-124,12,320,240,",
            );
        let snapshot = parse_ok(&text);
        assert_eq!(snapshot.wm_layout, "scrolling");
        assert_eq!(snapshot.workspaces[0].layout, "scrolling");
        assert_eq!(snapshot.workspaces[1].layout, "dwindle");
        assert_eq!(snapshot.windows[0].x, -124);
        assert_eq!(snapshot.windows[0].y, 12);
        assert_eq!(
            active_workspace_json(&snapshot),
            "{\"address\":\"1\",\"id\":1,\"type\":\"normal\",\"name\":\"1\",\"monitor\":\"HEADLESS-1\",\"monitorID\":0,\"windows\":1,\"hasfullscreen\":false,\"lastwindow\":\"0x7\",\"lastwindowtitle\":\"alpha\",\"ispersistent\":false,\"tiledLayout\":\"scrolling\"}"
        );
        assert!(workspaces_json(&snapshot).contains("\"tiledLayout\":\"scrolling\""));
        assert_eq!(
            getoption_json(&snapshot, "general:layout"),
            Ok("{\"option\":\"general:layout\",\"int\":0,\"str\":\"scrolling\"}".to_string())
        );
        // Bare three-field workspace entries remain accepted as dwindle.
        let legacy = parse_ok(&base);
        assert_eq!(legacy.workspaces[0].layout, "dwindle");
        let bad = base.replace("workspace_entry=1,1,1\n", "workspace_entry=1,1,1,master\n");
        assert!(parse_state_response(&bad).is_err());
    }

    #[test]
    fn parses_extended_state_and_window_meta() {
        let text = state_text(
            "0123456789abcdef",
            2,
            Some("1:10"),
            false,
            (0, 24, 320, 216),
            &[
                StateWin {
                    key: "1:10",
                    id: 7,
                    ws: 1,
                    focused: false,
                    visible: false,
                    app: "pikes.alpha",
                    title: "alpha-title",
                    floating: true,
                    fullscreen: 0,
                },
                StateWin {
                    key: "1:11",
                    id: 0x1a,
                    ws: 2,
                    focused: true,
                    visible: true,
                    app: "pikes.beta",
                    title: "beta,title",
                    floating: false,
                    fullscreen: 2,
                },
            ],
        );
        let snapshot = parse_ok(&text);
        assert_eq!(snapshot.session_id, "0123456789abcdef");
        assert_eq!(snapshot.output_name, "HEADLESS-1");
        assert_eq!((snapshot.output_width, snapshot.output_height), (320, 240));
        assert_eq!(snapshot.output_scale, 1);
        assert_eq!(snapshot.workspace, 2);
        assert_eq!(snapshot.workspace_count, 10);
        assert_eq!(snapshot.focus.as_deref(), Some("1:10"));
        assert!(!snapshot.locked);
        assert_eq!(snapshot.usable_area, (0, 24, 320, 216));
        assert_eq!((snapshot.pointer_x, snapshot.pointer_y), (-1, -1));
        assert_eq!(snapshot.windows.len(), 2);
        assert_eq!(snapshot.windows[0].id, 7);
        assert_eq!(snapshot.windows[0].app_id, "pikes.alpha");
        assert!(snapshot.windows[0].floating);
        assert_eq!(snapshot.windows[1].id, 0x1a);
        assert_eq!(snapshot.windows[1].title, "beta,title");
        assert_eq!(snapshot.windows[1].fullscreen, 2);
        assert_eq!(snapshot.windows[1].fullscreen_client, 2);
        assert_eq!(snapshot.windows[1].pid, 77);
        assert_eq!(snapshot.wm_gaps_out, 0);
        assert_eq!(snapshot.keymap_layout.as_deref(), Some("us"));
        assert_eq!(snapshot.workspaces[0].windows, 1);
        assert_eq!(snapshot.workspaces[1].windows, 1);
    }

    #[test]
    fn parses_and_reports_authority_window_tags_truthfully() {
        let base = state_text(
            "0123456789abcdef",
            1,
            Some("1:10"),
            false,
            (0, 0, 320, 240),
            &[StateWin {
                key: "1:10",
                id: 7,
                ws: 1,
                focused: true,
                visible: true,
                app: "foot",
                title: "foot",
                floating: false,
                fullscreen: 0,
            }],
        );
        let tagged = base.replace(
            "window_meta=1:10,7,0,0,0\n",
            "window_meta=1:10,7,0,0,0\nwindow_tags=1:10,terminal*,rule-float*\n",
        );
        let snapshot = parse_ok(&tagged);
        assert_eq!(
            snapshot.windows[0].tags,
            vec!["terminal*".to_string(), "rule-float*".to_string()]
        );
        let clients = clients_json(&snapshot);
        assert!(
            clients.contains(
                "\"pinned\":false,\"tags\":[\"terminal*\",\"rule-float*\"],\"hidden\":false"
            ),
            "clients={clients}"
        );
        let active = active_window_json(&snapshot);
        assert!(active.contains("\"tags\":[\"terminal*\",\"rule-float*\"]"));
        assert!(active.contains("\"pinned\":false"));
        for bad in [
            tagged.replace("window_tags=1:10", "window_tags=1:11"),
            tagged.replace("rule-float*", "bad/tag"),
            tagged.replace("rule-float*", "bad tag"),
            base.replace("window=", "window_tags=1:10,terminal*\nwindow="),
        ] {
            assert!(parse_state_response(&bad).is_err(), "accepted {bad:?}");
        }
    }

    #[test]
    fn rejects_malformed_state() {
        let base = state_text(
            "0123456789abcdef",
            1,
            None,
            false,
            (0, 0, 320, 240),
            &[StateWin {
                key: "1:10",
                id: 1,
                ws: 1,
                focused: true,
                visible: true,
                app: "a",
                title: "b",
                floating: false,
                fullscreen: 0,
            }],
        );
        assert!(parse_state_response("err x").is_err());
        assert!(parse_state_response(&base.replace("v=1", "v=2")).is_err());
        assert!(parse_state_response(&base.replace("end\n", "")).is_err());
        assert!(parse_state_response(&base.replace("session_id=0123456789abcdef\n", "")).is_err());
        let no_meta: String = base
            .lines()
            .filter(|line| !line.starts_with("window_meta="))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(parse_state_response(&no_meta).is_err());
        // Control characters in hex label text are rejected.
        let control_hex = hex_encode("a\nb");
        let with_control = base.replace(&hex_encode("b"), &control_hex);
        assert!(parse_state_response(&with_control).is_err());
        // Zero and duplicate window ids are rejected.
        assert!(
            parse_state_response(&base.replace("window_meta=1:10,1,", "window_meta=1:10,0,"))
                .is_err()
        );
        // Fullscreen modes are strictly 0/1/2; lock/keymap consistency holds.
        assert!(parse_state_response(
            &base.replace("window_meta=1:10,1,0,0,0", "window_meta=1:10,1,0,3,0")
        )
        .is_err());
        assert!(parse_state_response(
            &base.replace("window_meta=1:10,1,0,0,0", "window_meta=1:10,1,0,0,3")
        )
        .is_err());
        assert!(parse_state_response(
            &base.replace("window_meta=1:10,1,0,0,0", "window_meta=1:10,1,0,0")
        )
        .is_err());
        assert!(
            parse_state_response(&base.replace("lock_phase=unlocked", "lock_phase=locked"))
                .is_err()
        );
        // A lost locker keeps `locked=1` with phase `lost` and is accepted.
        let lost = base
            .replace("locked=0", "locked=1")
            .replace("lock_phase=unlocked", "lock_phase=lost");
        let lost_snapshot = parse_state_response(&lost).expect("lost lock state");
        assert!(lost_snapshot.locked);
        assert_eq!(lost_snapshot.lock_phase, "lost");
        assert!(
            parse_state_response(&base.replace("keymap_variant=", "keymap_variant=-")).is_err()
        );
        // DPMS status is required and strictly 0/1.
        assert!(parse_state_response(&base.replace("dpms_status=1\n", "")).is_err());
        assert!(parse_state_response(&base.replace("dpms_status=1", "dpms_status=2")).is_err());
        let dpms_off = parse_state_response(&base.replace("dpms_status=1", "dpms_status=0"))
            .expect("dpms off state");
        assert!(!dpms_off.dpms_status);
        // Backend is required and strictly one of the closed Hyprland tokens.
        assert!(parse_state_response(&base.replace("backend=error\n", "")).is_err());
        assert!(parse_state_response(&base.replace("backend=error", "backend=unknown")).is_err());
        let wayland = parse_state_response(&base.replace("backend=error", "backend=wayland"))
            .expect("wayland backend state");
        assert_eq!(wayland.backend, "wayland");
        let drm = parse_state_response(&base.replace("backend=error", "backend=drm"))
            .expect("drm backend state");
        assert_eq!(drm.backend, "drm");
        // Pointer coordinates are required, signed, bounded and digits-only.
        assert!(parse_state_response(&base.replace("pointer_x=-1\n", "")).is_err());
        assert!(parse_state_response(&base.replace("pointer_y=-1\n", "")).is_err());
        assert!(parse_state_response(&base.replace("pointer_x=-1", "pointer_x=+1")).is_err());
        assert!(parse_state_response(&base.replace("pointer_x=-1", "pointer_x=1x")).is_err());
        assert!(parse_state_response(&base.replace("pointer_y=-1", "pointer_y=99999")).is_err());
        // Oversized response is rejected.
        let huge = format!("{base}{}", "x".repeat(MAX_STATE_RESPONSE_BYTES));
        assert!(parse_state_response(&huge).is_err());
    }

    #[test]
    fn formats_status_monitors_workspaces_and_clients_json() {
        // Lock phase truthfulness (`lost` carries LOCK, unlock clears it) is
        // exercised below across parsed live snapshots.
        let mut snapshot = snap(
            "s1",
            1,
            Some("1:11"),
            vec![
                win(2, "1:11", 1, "pikes.beta", "beta\"title\\x", false, true),
                win(1, "1:10", 1, "pikes.alpha", "alpha-title", false, false),
                win(3, "1:12", 3, "pikes.gamma", "gamma", false, false),
            ],
        );
        // Status has the exact pinned getStatus fields with the truthful backend.
        assert_eq!(
            status_json(&snapshot),
            "{\"configProvider\":\"lua\",\"backend\":\"error\"}"
        );
        assert_eq!(
            status_plain(&snapshot),
            "configProvider: lua\nbackend: error\n"
        );
        snapshot.backend = "wayland".to_string();
        assert_eq!(
            status_json(&snapshot),
            "{\"configProvider\":\"lua\",\"backend\":\"wayland\"}"
        );
        assert_eq!(
            status_plain(&snapshot),
            "configProvider: lua\nbackend: wayland\n"
        );
        snapshot.backend = "drm".to_string();
        assert_eq!(
            status_json(&snapshot),
            "{\"configProvider\":\"lua\",\"backend\":\"drm\"}"
        );
        snapshot.backend = "error".to_string();
        let monitors = monitors_json(&snapshot);
        assert!(monitors.starts_with("[{\"id\":0,\"name\":\"HEADLESS-1\""));
        assert!(monitors.contains("\"description\":\"Pikes Software Headless\""));
        assert!(monitors.contains("\"width\":320,\"height\":240"));
        assert!(monitors.contains("\"physicalWidth\":85,\"physicalHeight\":64"));
        assert!(monitors.contains("\"refreshRate\":60.0,\"scale\":1.0"));
        assert!(monitors.contains("\"focused\":true,\"disabled\":false"));
        assert!(monitors.contains("\"locked\":false,\"lockPhase\":\"unlocked\""));
        assert!(monitors.contains("\"solitaryBlockedBy\":[]"));
        assert!(!monitors.contains("\"LOCK\""));
        assert!(monitors.contains(
            "\"activeWorkspace\":{\"address\":\"1\",\"id\":1,\"type\":\"normal\",\"name\":\"1\"}"
        ));
        assert!(monitors
            .contains("\"specialWorkspace\":{\"address\":\"\",\"type\":\"\",\"name\":\"\"}"));
        assert!(monitors.contains("\"reserved\":[0,0,0,0]"));
        assert!(monitors.contains("\"availableModes\":[\"320x240@60.00Hz\"]"));
        assert!(!monitors.contains("\"hardwareDetails\""));
        snapshot.usable_area = (0, 24, 320, 216);
        snapshot.locked = true;
        snapshot.lock_phase = "locked".to_string();
        let monitors = monitors_json(&snapshot);
        assert!(monitors.contains("\"reserved\":[0,24,0,0]"));
        assert!(monitors.contains("\"locked\":true,\"lockPhase\":\"locked\""));
        assert!(monitors.contains("\"solitaryBlockedBy\":[\"LOCK\"]"));
        snapshot.lock_phase = "lost".to_string();
        let lost = monitors_json(&snapshot);
        assert!(lost.contains("\"locked\":true,\"lockPhase\":\"lost\""));
        assert!(lost.contains("\"solitaryBlockedBy\":[\"LOCK\"]"));
        snapshot.locked = false;
        snapshot.lock_phase = "unlocked".to_string();
        let unlocked = monitors_json(&snapshot);
        assert!(unlocked.contains("\"solitaryBlockedBy\":[]"));

        let workspaces = workspaces_json(&snapshot);
        assert_eq!(
            workspaces,
            "[{\"address\":\"1\",\"id\":1,\"type\":\"normal\",\"name\":\"1\",\"monitor\":\"HEADLESS-1\",\"monitorID\":0,\"windows\":2,\"hasfullscreen\":true,\"lastwindow\":\"0x2\",\"lastwindowtitle\":\"beta\\\"title\\\\x\",\"ispersistent\":false,\"tiledLayout\":\"dwindle\"},{\"address\":\"3\",\"id\":3,\"type\":\"normal\",\"name\":\"3\",\"monitor\":\"HEADLESS-1\",\"monitorID\":0,\"windows\":1,\"hasfullscreen\":false,\"lastwindow\":\"0x3\",\"lastwindowtitle\":\"gamma\",\"ispersistent\":false,\"tiledLayout\":\"dwindle\"}]"
        );
        assert!(workspaces.contains("\"address\":\"1\""));

        snapshot.workspace = 1;
        snapshot.windows[0].pid = 4321;
        snapshot.windows[2].fullscreen = 1;
        snapshot.windows[2].fullscreen_client = 1;
        let clients = clients_json(&snapshot);
        assert!(clients.contains("\"pid\":4321"));
        assert!(clients.contains("\"fullscreen\":1,\"fullscreenClient\":1"));
        assert!(clients.starts_with("[{\"address\":\"0x1\""));
        assert!(clients.contains("\"title\":\"alpha-title\""));
        assert!(clients.contains("\"class\":\"pikes.alpha\",\"initialClass\":\"pikes.alpha\""));
        assert!(clients.contains(
            "\"workspace\":{\"address\":\"1\",\"id\":1,\"type\":\"normal\",\"name\":\"1\"}"
        ));
        assert!(clients.contains("\"at\":[0,0],\"size\":[160,240]"));
        assert!(clients.contains("\"floating\":false,\"fullscreen\":0,\"fullscreenClient\":0"));
        assert!(clients.contains("\"focusHistoryID\":1"));
        assert!(clients.contains("\"visible\":true,\"acceptsInput\":true,\"xwayland\":false"));
        assert!(clients.contains("\"fullscreenHandler\":\"default\""));
        assert!(clients.contains("\"visible\":false"));
        assert!(clients.contains("\"stableId\":\"1\""));
        assert!(clients.contains("\"address\":\"0x2\""));
        assert!(clients.contains("beta\\\"title\\\\x"));
        assert!(clients.contains("\"fullscreen\":2,\"fullscreenClient\":2"));
        assert!(clients.contains("\"focusHistoryID\":0"));
        assert!(clients.contains("\"stableId\":\"2\""));
        assert!(clients.contains("\"address\":\"0x3\""));
        assert!(clients.contains(
            "\"workspace\":{\"address\":\"3\",\"id\":3,\"type\":\"normal\",\"name\":\"3\"}"
        ));
        // Sorted by workspace then window id, deterministic focus history ids.
        let pos1 = clients.find("\"address\":\"0x1\"").unwrap();
        let pos2 = clients.find("\"address\":\"0x2\"").unwrap();
        let pos3 = clients.find("\"address\":\"0x3\"").unwrap();
        assert!(pos1 < pos2 && pos2 < pos3);
        snapshot.windows[2].fullscreen = 2;
        snapshot.windows[2].fullscreen_client = 0;
        assert!(clients_json(&snapshot).contains("\"fullscreen\":2,\"fullscreenClient\":0"));
        snapshot.windows[2].fullscreen = 0;

        // activewindow is the exact focused client object, or `{}`.
        let active = active_window_json(&snapshot);
        assert!(active.starts_with("{\"address\":\"0x2\""));
        assert!(active.contains("\"focusHistoryID\":0"));
        assert_eq!(active_window_json(&snap("s1", 1, None, Vec::new())), "{}");

        // activeworkspace is the active workspace entry matching j/workspaces.
        assert_eq!(
            active_workspace_json(&snapshot),
            "{\"address\":\"1\",\"id\":1,\"type\":\"normal\",\"name\":\"1\",\"monitor\":\"HEADLESS-1\",\"monitorID\":0,\"windows\":2,\"hasfullscreen\":true,\"lastwindow\":\"0x2\",\"lastwindowtitle\":\"beta\\\"title\\\\x\",\"ispersistent\":false,\"tiledLayout\":\"dwindle\"}"
        );
        snapshot.workspace = 3;
        assert_eq!(
            active_workspace_json(&snapshot),
            "{\"address\":\"3\",\"id\":3,\"type\":\"normal\",\"name\":\"3\",\"monitor\":\"HEADLESS-1\",\"monitorID\":0,\"windows\":1,\"hasfullscreen\":false,\"lastwindow\":\"0x3\",\"lastwindowtitle\":\"gamma\",\"ispersistent\":false,\"tiledLayout\":\"dwindle\"}"
        );

        // cursorpos JSON and plain forms carry signed authority coordinates.
        snapshot.pointer_x = -12;
        snapshot.pointer_y = 84;
        assert_eq!(cursorpos_json(&snapshot), "{\"x\":-12,\"y\":84}");
        assert_eq!(
            format!("{}, {}", snapshot.pointer_x, snapshot.pointer_y),
            "-12, 84"
        );
    }

    #[test]
    fn getoption_json_reports_authority_values_and_refuses_unknown_keymap() {
        let mut snapshot = snap("s1", 1, None, Vec::new());
        snapshot.wm_layout = "dwindle".to_string();
        snapshot.wm_gaps_out = 12;
        snapshot.keymap_layout = Some("de".to_string());
        snapshot.keymap_variant = Some("nodeadkeys".to_string());
        snapshot.misc_disable_autoreload = true;
        assert_eq!(
            getoption_json(&snapshot, "general:gaps_out"),
            Ok("{\"option\":\"general:gaps_out\",\"int\":12,\"css\":\"12 12 12 12\"}".to_string())
        );
        assert_eq!(
            getoption_json(&snapshot, "input:kb_layout"),
            Ok("{\"option\":\"input:kb_layout\",\"int\":0,\"str\":\"de\"}".to_string())
        );
        assert_eq!(
            getoption_json(&snapshot, "input:kb_variant"),
            Ok("{\"option\":\"input:kb_variant\",\"int\":0,\"str\":\"nodeadkeys\"}".to_string())
        );
        assert_eq!(
            getoption_json(&snapshot, "general:layout"),
            Ok("{\"option\":\"general:layout\",\"int\":0,\"str\":\"dwindle\"}".to_string())
        );
        assert_eq!(
            getoption_json(&snapshot, "animations:enabled"),
            Ok("{\"option\":\"animations:enabled\",\"int\":0,\"bool\":false}".to_string())
        );
        assert_eq!(
            getoption_json(&snapshot, "misc:disable_autoreload"),
            Ok("{\"option\":\"misc:disable_autoreload\",\"int\":0,\"bool\":true}".to_string())
        );
        assert_eq!(
            getoption_json(&snapshot, "decoration:rounding"),
            Ok("{\"option\":\"decoration:rounding\",\"int\":0}".to_string())
        );
        snapshot.keymap_layout = None;
        snapshot.keymap_variant = None;
        assert_eq!(
            getoption_json(&snapshot, "input:kb_layout"),
            Err(ERR_UNSUPPORTED)
        );
        assert_eq!(
            getoption_json(&snapshot, "input:kb_variant"),
            Err(ERR_UNSUPPORTED)
        );
        assert_eq!(
            getoption_json(&snapshot, "input:kb_options"),
            Err(ERR_UNSUPPORTED)
        );
    }

    #[test]
    fn events_open_title_focus_move_float_fullscreen_close() {
        let empty = snap("s1", 1, None, Vec::new());
        let alpha = win(1, "1:10", 1, "pikes.alpha", "alpha-title", false, false);
        let opened = snap("s1", 1, Some("1:10"), vec![alpha.clone()]);
        assert_eq!(
            diff_events(&empty, &opened),
            vec![
                "openwindow>>0x1,1,pikes.alpha,alpha-title".to_string(),
                "activewindowv2>>0x1".to_string(),
            ]
        );

        let mut renamed = alpha.clone();
        renamed.title = "alpha-title-2".to_string();
        let renamed_snap = snap("s1", 1, Some("1:10"), vec![renamed]);
        assert_eq!(
            diff_events(&opened, &renamed_snap),
            vec!["windowtitlev2>>0x1,alpha-title-2".to_string()]
        );

        let mut floated = alpha.clone();
        floated.floating = true;
        let floated_snap = snap("s1", 1, Some("1:10"), vec![floated.clone()]);
        assert_eq!(
            diff_events(&opened, &floated_snap),
            vec!["changefloatingmode>>0x1,1".to_string()]
        );
        let mut unfloated = floated.clone();
        unfloated.floating = false;
        let unfloated_snap = snap("s1", 1, Some("1:10"), vec![unfloated]);
        assert_eq!(
            diff_events(&floated_snap, &unfloated_snap),
            vec!["changefloatingmode>>0x1,0".to_string()]
        );

        let mut full = alpha.clone();
        full.fullscreen = 2;
        let full_snap = snap("s1", 1, Some("1:10"), vec![full]);
        assert_eq!(
            diff_events(&opened, &full_snap),
            vec!["fullscreen>>1".to_string()]
        );
        assert_eq!(
            diff_events(&full_snap, &opened),
            vec!["fullscreen>>0".to_string()]
        );

        let beta = win(2, "1:11", 1, "pikes.beta", "beta-title", false, false);
        let both_focus_b = snap("s1", 1, Some("1:11"), vec![alpha.clone(), beta.clone()]);
        let both_focus_a = snap("s1", 1, Some("1:10"), vec![alpha.clone(), beta.clone()]);
        assert_eq!(
            diff_events(&both_focus_a, &both_focus_b),
            vec!["activewindowv2>>0x2".to_string()]
        );
        let none_focus = snap("s1", 1, None, vec![alpha.clone(), beta]);
        assert_eq!(
            diff_events(&both_focus_a, &none_focus),
            vec!["activewindowv2>>".to_string()]
        );

        // Move to workspace 2 without following: new workspace is created
        // before movewindowv2; focus falls to none (empty activewindowv2).
        let moved = win(1, "1:10", 2, "pikes.alpha", "alpha-title", false, false);
        let moved_snap = snap("s1", 1, None, vec![moved]);
        assert_eq!(
            diff_events(&opened, &moved_snap),
            vec![
                "createworkspacev2>>2,2".to_string(),
                "movewindowv2>>0x1,2,2".to_string(),
                "activewindowv2>>".to_string(),
            ]
        );

        // Close the last window on the active workspace: close then focus clear.
        assert_eq!(
            diff_events(&opened, &empty),
            vec![
                "closewindow>>0x1".to_string(),
                "activewindowv2>>".to_string()
            ]
        );
    }

    #[test]
    fn events_workspace_switch_create_destroy_order() {
        let ws1 = snap("s1", 1, None, Vec::new());
        let ws2 = snap("s1", 2, None, Vec::new());
        assert_eq!(
            diff_events(&ws1, &ws2),
            vec![
                "createworkspacev2>>2,2".to_string(),
                "focusedmon>>HEADLESS-1,2".to_string(),
                "focusedmonv2>>HEADLESS-1,2".to_string(),
                "workspacev2>>2,2".to_string(),
                "destroyworkspacev2>>1,1".to_string(),
            ]
        );
        assert_eq!(
            diff_events(&ws2, &ws1),
            vec![
                "createworkspacev2>>1,1".to_string(),
                "focusedmon>>HEADLESS-1,1".to_string(),
                "focusedmonv2>>HEADLESS-1,1".to_string(),
                "workspacev2>>1,1".to_string(),
                "destroyworkspacev2>>2,2".to_string(),
            ]
        );
        // Close last window on a non-active occupied workspace: close first,
        // then destroy the now-empty workspace.
        let a = win(1, "1:10", 1, "a", "a", false, false);
        let b = win(2, "1:11", 2, "b", "b", false, false);
        let before = snap("s1", 1, Some("1:10"), vec![a.clone(), b]);
        let after = snap("s1", 1, Some("1:10"), vec![a]);
        assert_eq!(
            diff_events(&before, &after),
            vec![
                "closewindow>>0x2".to_string(),
                "destroyworkspacev2>>2,2".to_string(),
            ]
        );
    }

    #[test]
    fn events_output_change_and_session_restart_recovery() {
        let mut prev = snap(
            "s1",
            1,
            Some("1:10"),
            vec![
                win(2, "1:11", 1, "b", "b", false, false),
                win(1, "1:10", 1, "a", "a", false, false),
            ],
        );
        let mut next = prev.clone();
        next.usable_area = (0, 24, 320, 216);
        assert_eq!(
            diff_events(&prev, &next),
            vec!["configreloaded>>".to_string()]
        );
        prev.usable_area = (0, 24, 320, 216);
        // Session restart: close only previous windows then configreloaded;
        // new-session windows are not mixed into the old event stream.
        let restarted = snap(
            "s2",
            2,
            Some("1:90"),
            vec![win(9, "1:90", 2, "new", "new", false, false)],
        );
        assert_eq!(
            diff_events(&prev, &restarted),
            vec![
                "closewindow>>0x1".to_string(),
                "closewindow>>0x2".to_string(),
                "configreloaded>>".to_string(),
            ]
        );
    }

    #[test]
    fn events_monitor_identity_change_emits_removed_and_added_pairs() {
        let previous = snap("s1", 1, None, Vec::new());
        assert!(diff_events(&previous, &previous).is_empty());
        let mut next = previous.clone();
        next.output_name = "HEADLESS-2".to_string();
        assert_eq!(
            diff_events(&previous, &next),
            vec![
                "monitorremoved>>HEADLESS-1".to_string(),
                "monitorremovedv2>>0,HEADLESS-1,Pikes Software Headless".to_string(),
                "monitoradded>>HEADLESS-2".to_string(),
                "monitoraddedv2>>0,HEADLESS-2,Pikes Software Headless".to_string(),
                "configreloaded>>".to_string(),
            ]
        );
        assert_eq!(
            diff_events(&next, &previous),
            vec![
                "monitorremoved>>HEADLESS-2".to_string(),
                "monitorremovedv2>>0,HEADLESS-2,Pikes Software Headless".to_string(),
                "monitoradded>>HEADLESS-1".to_string(),
                "monitoraddedv2>>0,HEADLESS-1,Pikes Software Headless".to_string(),
                "configreloaded>>".to_string(),
            ]
        );
    }

    #[test]
    fn version_query_is_truthful_pikes_identity() {
        let version = env!("CARGO_PKG_VERSION");
        assert_eq!(
            version_json(),
            format!(
                "{{\"compositor\":\"pikes\",\"version\":\"{version}\",\"commit\":\"unknown\",\"date\":\"unknown\",\"branch\":\"unknown\",\"dirty\":false,\"tag\":\"\",\"commits\":0,\"flags\":[],\"configProvider\":\"lua\"}}"
            )
        );
        assert!(!version_json().contains("Hyprland") && !version_json().contains("hyprland"));
        assert_eq!(
            version_plain(),
            format!("pikes {version} (compositor: pikes, commit: unknown, date: unknown)")
        );
        assert!(!version_plain().contains("Hyprland") && !version_plain().contains("hyprland"));
    }

    #[test]
    fn events_sanitize_control_and_class_commas() {
        let mut bad = win(1, "1:10", 1, "bad,class\nx", "line\nbreak\r", false, false);
        bad.app_id = "bad,class\nx".to_string();
        bad.title = "line\nbreak\r".to_string();
        let previous = snap("s1", 1, None, Vec::new());
        let next = snap("s1", 1, Some("1:10"), vec![bad]);
        let events = diff_events(&previous, &next);
        assert_eq!(
            events,
            vec![
                "openwindow>>0x1,1,bad class x,line break ".to_string(),
                "activewindowv2>>0x1".to_string(),
            ]
        );
        for line in events {
            assert!(!line.contains('\n') && !line.contains('\r'));
        }
    }

    #[test]
    fn dispatch_closed_subset_maps_to_typed_commands() {
        let mut alpha = win(0x1a, "1:10", 1, "pikes.alpha", "alpha", false, false);
        alpha.focused = true;
        let snapshot = snap("s1", 1, Some("1:10"), vec![alpha]);
        let cases: &[(&str, Option<&str>)] = &[
            (
                "o.workspaces.focus(2, \"HEADLESS-1\")",
                Some("omarchy-workspace 2"),
            ),
            ("hl.dsp.focus({ workspace = \"1\" })", Some("omarchy-workspace 1")),
            ("hl.dsp.focus({ monitor = \"HEADLESS-1\" })", None),
            ("hl.dsp.focus({ window = \"address:0x1a\" })", Some("omarchy-focus-window 26")),
            ("hl.dsp.focus({ window = \"address:1a\" })", Some("omarchy-focus-window 26")),
            (
                "hl.dsp.focus({ window = hl.get_window(\"address:0x1a\") })",
                Some("omarchy-focus-window 26"),
            ),
            (
                "hl.dsp.focus({ window = hl.get_window(\"address:1A\") })",
                Some("omarchy-focus-window 26"),
            ),
            (
                "hl.dsp.focus({ direction = \"l\" })",
                Some("omarchy-focus-direction left"),
            ),
            (
                "hl.dsp.focus({ direction = \"r\" })",
                Some("omarchy-focus-direction right"),
            ),
            (
                "hl.dsp.focus({ direction = \"u\" })",
                Some("omarchy-focus-direction up"),
            ),
            (
                "hl.dsp.focus({ direction = \"d\" })",
                Some("omarchy-focus-direction down"),
            ),
            (
                "hl.dsp.window.set_prop({ prop = \"no_anim\", value = \"1\", window = \"address:0x1a\" })",
                None,
            ),
            (
                "hl.dsp.window.set_prop({ prop = \"no_anim\", value = \"unset\", window = hl.get_window(\"address:1a\") })",
                None,
            ),
            (
                "hl.dsp.window.set_prop({ prop = \"opaque\", value = \"true\", window = \"address:0x1a\" })",
                Some("omarchy-set-window-opaque 26 true"),
            ),
            (
                "hl.dsp.window.set_prop({ window = \"address:1a\", prop = \"opaque\", value = \"false\" })",
                Some("omarchy-set-window-opaque 26 false"),
            ),
            (
                "hl.dsp.window.set_prop({ prop = \"opaque\", value = \"toggle\", window = \"address:0x1a\" })",
                Some("omarchy-set-window-opaque 26 toggle"),
            ),
            (
                "hl.dsp.window.move({ workspace = \"2\", window = \"address:0x1a\" })",
                Some("omarchy-move-window 26 2 follow"),
            ),
            (
                "hl.dsp.workspace.toggle_special(\"scratchpad\")",
                Some("omarchy-toggle-special scratchpad"),
            ),
            (
                "hl.dsp.workspace.toggle_special(\"qconsole\")",
                Some("omarchy-toggle-special qconsole"),
            ),
            (
                "hl.dsp.window.move({ workspace = \"special:scratchpad\", follow = false, window = \"address:0x1a\" })",
                Some("omarchy-move-window 26 special:scratchpad nofollow"),
            ),
            (
                "hl.dsp.window.move({ workspace = \"special:qconsole\", follow = false, window = \"address:0x1a\" })",
                Some("omarchy-move-window 26 special:qconsole nofollow"),
            ),
            (
                "hl.dsp.window.move({ workspace = \"special:qconsole\", window = hl.get_window(\"address:1a\") })",
                Some("omarchy-move-window 26 special:qconsole follow"),
            ),
            (
                "hl.dsp.window.move({ workspace = \"2\", follow = false, window = \"address:0x1a\" })",
                Some("omarchy-move-window 26 2 nofollow"),
            ),
            (
                "hl.dsp.window.move({ window = hl.get_window(\"address:0x1a\"), workspace = \"2\", follow = true })",
                Some("omarchy-move-window 26 2 follow"),
            ),
            (
                "hl.dsp.window.tag({ tag = \"+omarchy-minimized-from-1\", window = \"address:0x1a\" })",
                Some("omarchy-tag-window 26 +omarchy-minimized-from-1"),
            ),
            (
                "hl.dsp.window.tag({ tag = \"-omarchy-minimized-from-1\", window = \"address:0x1a\" })",
                Some("omarchy-tag-window 26 -omarchy-minimized-from-1"),
            ),
            (
                "hl.dsp.window.tag({ tag = \"+rule-float\" })",
                Some("omarchy-tag-window 26 +rule-float"),
            ),
            (
                "hl.dsp.window.tag({ window = hl.get_window(\"address:1a\"), tag = \"-rule-float\" })",
                Some("omarchy-tag-window 26 -rule-float"),
            ),
            (
                "hl.dsp.window.close({ window = \"address:0x1a\" })",
                Some("omarchy-close-window 26"),
            ),
            ("hl.dsp.window.close()", Some("omarchy-close-window 26")),
            (
                "hl.dsp.window.bring_to_top()",
                Some("omarchy-alter-zorder 26 top"),
            ),
            (
                "hl.dsp.window.cycle_next()",
                Some("omarchy-focus next"),
            ),
            (
                "hl.dsp.window.cycle_next({ next = false })",
                Some("omarchy-focus prev"),
            ),
            (
                "hl.dsp.window.cycle_next({ next = true })",
                Some("omarchy-focus next"),
            ),
            (
                "hl.dsp.window.move({ out_of_group = true })",
                Some("omarchy-group move-out"),
            ),
            (
                "hl.dsp.window.move({ into_group = \"l\" })",
                Some("omarchy-group move-into left"),
            ),
            (
                "hl.dsp.window.move({ into_group = \"r\" })",
                Some("omarchy-group move-into right"),
            ),
            ("hl.dsp.group.toggle()", Some("omarchy-group toggle")),
            ("hl.dsp.group.next()", Some("omarchy-group next")),
            ("hl.dsp.group.prev()", Some("omarchy-group prev")),
            (
                "hl.dsp.group.active({ index = 2 })",
                Some("omarchy-group active 2"),
            ),
            ("hl.dsp.layout(\"togglesplit\")", Some("omarchy-toggle-split")),
            (
                "hl.dsp.window.swap({ direction = \"l\" })",
                Some("omarchy-swap-direction left"),
            ),
            (
                "hl.dsp.window.swap({ direction = \"r\" })",
                Some("omarchy-swap-direction right"),
            ),
            (
                "hl.dsp.window.swap({ direction = \"u\" })",
                Some("omarchy-swap-direction up"),
            ),
            (
                "hl.dsp.window.swap({direction = \"d\"})",
                Some("omarchy-swap-direction down"),
            ),
            (
                "hl.dsp.window.move({ workspace = \"2\" })",
                Some("omarchy-move-window 26 2 follow"),
            ),
            (
                "hl.dsp.window.move({ workspace = \"special:scratchpad\", follow = false })",
                Some("omarchy-move-window 26 special:scratchpad nofollow"),
            ),
            ("togglefloating address:0x1a", Some("omarchy-toggle-float 26")),
            ("pin address:0x1a", Some("omarchy-pin-window 26 toggle")),
            ("centerwindow address:0x1a", Some("omarchy-float-center 26")),
            (
                "alterzorder top address:0x1a",
                Some("omarchy-alter-zorder 26 top"),
            ),
            (
                "alterzorder bottom address:1a",
                Some("omarchy-alter-zorder 26 bottom"),
            ),
            (
                "tagwindow +pop address:0x1a",
                Some("omarchy-tag-window 26 +pop"),
            ),
            (
                "tagwindow -pop address:0x1a",
                Some("omarchy-tag-window 26 -pop"),
            ),
            (
                "hl.dsp.window.float({ action = \"toggle\", window = \"address:0x1a\" })",
                Some("omarchy-toggle-float 26"),
            ),
            (
                "hl.dsp.window.float({ action = \"on\", window = \"address:0x1a\" })",
                Some("omarchy-toggle-float 26"),
            ),
            (
                "hl.dsp.window.float({ action = \"off\", window = \"address:0x1a\" })",
                None,
            ),
            (
                "hl.dsp.window.fullscreen({ mode = \"fullscreen\", window = \"address:0x1a\" })",
                Some("omarchy-toggle-fullscreen 26"),
            ),
            (
                "hl.dsp.window.fullscreen({ window = \"address:0x1a\", layout_aware = false })",
                Some("omarchy-toggle-fullscreen 26"),
            ),
            (
                "hl.dsp.window.float({ action = \"on\" })",
                Some("omarchy-toggle-float 26"),
            ),
            ("hl.dsp.window.float({ action = \"off\" })", None),
            (
                "hl.dsp.window.fullscreen({ mode = \"fullscreen\" })",
                Some("omarchy-toggle-fullscreen 26"),
            ),
            ("fullscreen", Some("omarchy-toggle-fullscreen 26")),
            ("fullscreen 0", Some("omarchy-toggle-fullscreen 26")),
            ("fullscreen 2", Some("omarchy-toggle-fullscreen 26")),
            (
                "fullscreen 1",
                Some("omarchy-set-fullscreen 26 maximized"),
            ),
            (
                "fullscreen 1 set",
                Some("omarchy-set-fullscreen 26 maximized"),
            ),
            ("fullscreen 1 unset", None),
            ("fullscreen 0 set", Some("omarchy-set-fullscreen 26 fullscreen")),
            ("fullscreen 0 unset", None),
            (
                "hl.dsp.window.fullscreen_state({ internal = 0, client = 0 })",
                Some("omarchy-set-fullscreen-state 26 0 0 set"),
            ),
            (
                "hl.dsp.window.fullscreen_state({ internal = 0, client = 1 })",
                Some("omarchy-set-fullscreen-state 26 0 1 set"),
            ),
            (
                "hl.dsp.window.fullscreen_state({ internal = 0, client = 2 })",
                Some("omarchy-set-fullscreen-state 26 0 2 set"),
            ),
            (
                "hl.dsp.window.fullscreen_state({ internal = 2, client = 2, action = \"set\", window = \"address:0x1a\" })",
                Some("omarchy-set-fullscreen-state 26 2 2 set"),
            ),
            (
                "hl.dsp.window.fullscreen_state({ internal = 1, client = 0, action = \"toggle\", layout_aware = false })",
                Some("omarchy-set-fullscreen-state 26 1 0 toggle"),
            ),
            (
                "hl.dsp.window.fullscreen_state({ internal = 0, client = -1, action = \"unset\", layout_aware = true })",
                Some("omarchy-set-fullscreen-state 26 0 -1 unset"),
            ),
            (
                "hl.dsp.window.fullscreen_state({ internal = 3, client = -2, action = \"set\" })",
                Some("omarchy-set-fullscreen-state 26 3 -2 set"),
            ),
            (
                "fullscreenstate 0 0",
                Some("omarchy-set-fullscreen-state 26 0 0 set"),
            ),
            (
                "fullscreenstate 0 1",
                Some("omarchy-set-fullscreen-state 26 0 1 set"),
            ),
            (
                "fullscreenstate 0 2",
                Some("omarchy-set-fullscreen-state 26 0 2 set"),
            ),
            (
                "fullscreenstate 2 1",
                Some("omarchy-set-fullscreen-state 26 2 1 set"),
            ),
            (
                "fullscreenstate -1 2",
                Some("omarchy-set-fullscreen-state 26 -1 2 set"),
            ),
            (
                "hl.dsp.window.resize({ x = -80, y = 0, relative = true })",
                Some("omarchy-resize-window 26 -80 0"),
            ),
            (
                "hl.dsp.window.resize({ window = \"address:0x1a\", x = 10, y = 0, relative = true })",
                Some("omarchy-resize-window 26 10 0"),
            ),
            (
                "hl.dsp.window.resize({ window = hl.get_window(\"address:1a\"), x = 0, y = -25, relative = true })",
                Some("omarchy-resize-window 26 0 -25"),
            ),
            (
                "hl.dsp.window.resize({ window = \"address:0x1a\", x = 200, y = 120 })",
                Some("omarchy-float-resize 26 200 120"),
            ),
            (
                "hl.dsp.window.resize({ x = 1300, y = 900 })",
                Some("omarchy-float-resize 26 1300 900"),
            ),
            (
                "hl.dsp.window.resize({ window = \"address:0x1a\", x = 200, y = 120, relative = false })",
                Some("omarchy-float-resize 26 200 120"),
            ),
            (
                "hl.dsp.window.move({ window = \"address:0x1a\", x = 40, y = 50 })",
                Some("omarchy-float-move 26 40 50"),
            ),
            (
                "hl.dsp.window.move({ x = -10, y = 20 })",
                Some("omarchy-float-move 26 -10 20"),
            ),
            (
                "hl.dsp.window.move({ window = \"address:0x1a\", x = 36, y = 36, relative = true })",
                Some("omarchy-float-move-rel 26 36 36"),
            ),
            (
                "hl.dsp.window.center({ window = \"address:0x1a\" })",
                Some("omarchy-float-center 26"),
            ),
            (
                "hl.dsp.window.center({})",
                Some("omarchy-float-center 26"),
            ),
            (
                "hl.dsp.window.pin({ window = \"address:0x1a\" })",
                Some("omarchy-pin-window 26 toggle"),
            ),
            (
                "hl.dsp.window.pin({ action = \"on\" })",
                Some("omarchy-pin-window 26 on"),
            ),
            (
                "hl.dsp.window.pin({ window = \"address:0x1a\", action = \"off\" })",
                Some("omarchy-pin-window 26 off"),
            ),
            (
                "hl.dsp.window.alter_zorder({ window = \"address:0x1a\", mode = \"top\" })",
                Some("omarchy-alter-zorder 26 top"),
            ),
            (
                "hl.dsp.window.alter_zorder({ mode = \"bottom\" })",
                Some("omarchy-alter-zorder 26 bottom"),
            ),
            (
                "hl.dsp.global(\"omarchy:menu.root\")",
                Some("omarchy-global-shortcut omarchy:menu.root"),
            ),
            (
                "hl.dsp.global(\"omarchy:panelAt.right:1\")",
                Some("omarchy-global-shortcut omarchy:panelAt.right:1"),
            ),
            (
                "o.universal_paste",
                Some("omarchy-adapter-action universal_paste"),
            ),
        ];
        for (expression, expected) in cases {
            let action = parse_dispatch(expression, &snapshot)
                .unwrap_or_else(|err| panic!("{expression:?} rejected: {err}"));
            let line = action.authority_line();
            assert_eq!(line.as_deref(), *expected, "expression {expression:?}");
        }
        let mut floating = snapshot.clone();
        floating.windows[0].floating = true;
        assert_eq!(
            parse_dispatch(
                "hl.dsp.window.float({ action = \"on\", window = \"address:0x1a\" })",
                &floating
            )
            .unwrap(),
            DispatchAction::Noop
        );
        assert_eq!(
            parse_dispatch(
                "hl.dsp.window.float({ action = \"off\", window = \"address:0x1a\" })",
                &floating
            )
            .unwrap(),
            DispatchAction::ToggleFloat(0x1a)
        );
    }

    #[test]
    fn dispatch_fieldless_window_drag_and_resize_end_interaction() {
        let mut alpha = win(0x1a, "1:10", 1, "pikes.alpha", "alpha", false, false);
        alpha.focused = true;
        let snapshot = snap("s1", 1, Some("1:10"), vec![alpha]);
        for expression in ["hl.dsp.window.drag()", "hl.dsp.window.resize()"] {
            let action = parse_dispatch(expression, &snapshot)
                .unwrap_or_else(|err| panic!("{expression:?} rejected: {err}"));
            assert_eq!(action, DispatchAction::EndPointerInteraction);
            assert_eq!(
                action.authority_line().as_deref(),
                Some("omarchy-end-interaction")
            );
        }
        // Pinned CA::mouse no-press semantics need no focused window.
        let empty = snap("s1", 1, None, vec![]);
        for expression in ["hl.dsp.window.drag()", "hl.dsp.window.resize()"] {
            assert_eq!(
                parse_dispatch(expression, &empty).unwrap(),
                DispatchAction::EndPointerInteraction,
                "{expression:?}"
            );
        }
        for expression in [
            "hl.dsp.window.drag({})",
            "hl.dsp.window.drag({ window = \"address:0x1a\" })",
            "hl.dsp.window.resize({})",
            "hl.dispatch(hl.dsp.window.drag())",
            "hl.dispatch(hl.dsp.window.resize())",
        ] {
            assert!(
                parse_dispatch(expression, &snapshot).is_err(),
                "accepted {expression:?}"
            );
        }
    }

    #[test]
    fn dispatch_pinned_workspace_replay_forms_map_and_reject() {
        let mut alpha = win(0x1a, "1:10", 1, "pikes.alpha", "alpha", false, false);
        alpha.focused = true;
        let snapshot = snap("s1", 1, Some("1:10"), vec![alpha.clone()]);
        for (expression, expected) in [
            (
                "o.workspaces.move_window(3)",
                Some("omarchy-move-window 26 3 follow"),
            ),
            (
                "o.workspaces.move_window(3, false)",
                Some("omarchy-move-window 26 3 nofollow"),
            ),
            (
                "o.workspaces.move_window( 3 , false )",
                Some("omarchy-move-window 26 3 nofollow"),
            ),
            (
                "hl.dsp.focus({ workspace = \"m+1\" })",
                Some("omarchy-workspace-relative +1"),
            ),
            (
                "hl.dsp.focus({ workspace = \"m-1\" })",
                Some("omarchy-workspace-relative -1"),
            ),
            (
                "hl.dsp.focus({ workspace = \"r+1\" })",
                Some("omarchy-workspace-relative +1"),
            ),
            (
                "hl.dsp.focus({ workspace = \"r-1\" })",
                Some("omarchy-workspace-relative -1"),
            ),
            (
                "hl.dsp.focus({ workspace = \"previous_per_monitor\" })",
                Some("omarchy-workspace-previous"),
            ),
            ("hl.dsp.focus({ monitor = \"+1\" })", None),
            ("hl.dsp.focus({ monitor = \"-1\" })", None),
        ] {
            let action = parse_dispatch(expression, &snapshot)
                .unwrap_or_else(|err| panic!("{expression:?} rejected: {err}"));
            assert_eq!(
                action.authority_line().as_deref(),
                expected,
                "{expression:?}"
            );
        }
        for expression in [
            "o.workspaces.move_to_monitor(\"l\")",
            "o.workspaces.move_to_monitor(\"r\")",
            "o.workspaces.move_to_monitor(\"u\")",
            "o.workspaces.move_to_monitor(\"d\")",
            "o.workspaces.move_window_to_monitor(\"l\")",
            "o.workspaces.move_window_to_monitor(\"r\")",
            "o.workspaces.move_window_to_monitor(\"u\")",
            "o.workspaces.move_window_to_monitor(\"d\")",
        ] {
            assert_eq!(
                parse_dispatch(expression, &snapshot).expect("single-output no-op"),
                DispatchAction::Noop,
                "{expression:?}"
            );
        }
        let no_focus = snap("s1", 1, None, vec![alpha]);
        assert_eq!(
            parse_dispatch("o.workspaces.move_window(3)", &no_focus),
            Ok(DispatchAction::Noop)
        );
        let rejected = [
            "o.workspaces.move_window()",
            "o.workspaces.move_window(0)",
            "o.workspaces.move_window(11)",
            "o.workspaces.move_window(03)",
            "o.workspaces.move_window(-1)",
            "o.workspaces.move_window(3, true)",
            "o.workspaces.move_window(3, 4)",
            "o.workspaces.move_window(3, \"false\")",
            "o.workspaces.move_window(3, false, extra)",
            "o.workspaces.move_window(3,)",
            "o.workspaces.move_window(3) extra",
            "o.workspaces.move_window(3, false) extra",
            "o.workspaces.move_window(3, false",
            "o.workspaces.move_window3",
            "o.workspaces.focus(2, \"HEADLESS-1\", 1)",
            "o.workspaces.focus(2, \"HEADLESS-1\"",
            "o.workspaces.move_to_monitor()",
            "o.workspaces.move_to_monitor(\"x\")",
            "o.workspaces.move_to_monitor(\"left\")",
            "o.workspaces.move_to_monitor(\"l\", \"r\")",
            "o.workspaces.move_to_monitor(\"l\") extra",
            "o.workspaces.move_to_monitor(l)",
            "o.workspaces.move_to_monitor('l')",
            "o.workspaces.move_to_monitor(true)",
            "o.workspaces.move_window_to_monitor()",
            "o.workspaces.move_window_to_monitor(\"x\")",
            "o.workspaces.move_window_to_monitor(\"l\"",
            "o.workspaces.unknown(1)",
            "hl.dsp.focus({ workspace = \"m+2\" })",
            "hl.dsp.focus({ workspace = \"m-2\" })",
            "hl.dsp.focus({ workspace = \"e+1\" })",
            "hl.dsp.focus({ workspace = \"m+0\" })",
            "hl.dsp.focus({ workspace = \"m\" })",
            "hl.dsp.focus({ workspace = \"previous\" })",
            "hl.dsp.focus({ workspace = \"previous_per_monitor \" })",
            "hl.dsp.focus({ monitor = \"+2\" })",
            "hl.dsp.focus({ monitor = \"-2\" })",
            "hl.dsp.focus({ monitor = \"1\" })",
            "hl.dsp.focus({ monitor = \"next\" })",
            "hl.dsp.focus({ monitor = +1 })",
            "hl.dsp.focus({ workspace = \"m+1\", monitor = \"HEADLESS-1\" })",
        ];
        for expression in rejected {
            assert!(
                parse_dispatch(expression, &snapshot).is_err(),
                "expression must be rejected: {expression:?}"
            );
        }
    }

    #[test]
    fn dispatch_relative_workspace_selectors_focus_and_move() {
        let mut alpha = win(0x1a, "1:10", 1, "pikes.alpha", "alpha", false, false);
        alpha.focused = true;
        let beta = win(0x1b, "1:11", 1, "pikes.beta", "beta", false, false);
        let snapshot = snap("s1", 1, Some("1:10"), vec![alpha.clone(), beta.clone()]);
        for (selector, delta) in [("r+1", 1), ("r-1", -1), ("m+1", 1), ("m-1", -1)] {
            let expression = format!("hl.dsp.focus({{ workspace = \"{selector}\" }})");
            let action = parse_dispatch(&expression, &snapshot)
                .unwrap_or_else(|err| panic!("{expression:?} rejected: {err}"));
            assert_eq!(
                action,
                DispatchAction::WorkspaceRelative(delta),
                "{selector}"
            );
            let line = action.authority_line();
            assert_eq!(
                line.as_deref(),
                Some(if delta > 0 {
                    "omarchy-workspace-relative +1"
                } else {
                    "omarchy-workspace-relative -1"
                }),
                "{selector}"
            );
        }
        for (selector, expected) in [("r+1", 2u32), ("r-1", 10), ("m+1", 2), ("m-1", 10)] {
            let expression = format!(
                "hl.dsp.window.move({{ workspace = \"{selector}\", window = \"address:0x1a\" }})"
            );
            assert_eq!(
                parse_dispatch(&expression, &snapshot).unwrap(),
                DispatchAction::MoveWindow {
                    window: 0x1a,
                    workspace: expected,
                    follow: true,
                },
                "{selector}"
            );
        }
        let on_ten = snap("s1", 10, Some("1:10"), vec![alpha, beta]);
        for (selector, expected) in [("r+1", 1u32), ("r-1", 9), ("m+1", 1), ("m-1", 9)] {
            let expression = format!("hl.dsp.window.move({{ workspace = \"{selector}\" }})");
            assert_eq!(
                parse_dispatch(&expression, &on_ten).unwrap(),
                DispatchAction::MoveWindow {
                    window: 0x1a,
                    workspace: expected,
                    follow: true,
                },
                "snapshot workspace 10 {selector}"
            );
        }
        assert_eq!(
            parse_dispatch(
                "hl.dsp.window.move({ workspace = \"r+1\", follow = false, window = \"address:0x1b\" })",
                &snapshot
            ),
            Ok(DispatchAction::MoveWindow {
                window: 0x1b,
                workspace: 2,
                follow: false,
            })
        );
        for (expression, expected) in [
            ("workspace r+1", DispatchAction::WorkspaceRelative(1)),
            ("workspace m-1", DispatchAction::WorkspaceRelative(-1)),
        ] {
            assert_eq!(
                parse_dispatch(expression, &snapshot),
                Ok(expected),
                "{expression}"
            );
        }
        for selector in [
            "r+0", "r+01", "r+11", "r+99", "r+2", "r*x", "e+1", "name:x", "r+", "r++1", "R+1",
            "m+10", "r-10",
        ] {
            for template in [
                "hl.dsp.focus({ workspace = \"{}\" })",
                "hl.dsp.window.move({ workspace = \"{}\" })",
                "workspace {}",
            ] {
                let expression = template.replace("{}", selector);
                assert!(
                    parse_dispatch(&expression, &snapshot).is_err(),
                    "accepted relative selector {selector:?}: {expression:?}"
                );
            }
        }
        for selector in [" m+1", "m+1 ", "r+1 "] {
            for template in [
                "hl.dsp.focus({ workspace = \"{}\" })",
                "hl.dsp.window.move({ workspace = \"{}\" })",
            ] {
                let expression = template.replace("{}", selector);
                assert!(
                    parse_dispatch(&expression, &snapshot).is_err(),
                    "accepted whitespace selector {selector:?}: {expression:?}"
                );
            }
        }
        for selector in ["r+1", "r-1", "m+1", "m-1"] {
            let expression =
                format!("hl.dsp.focus({{ workspace = \"{selector}\", monitor = \"HEADLESS-1\" }})");
            assert!(parse_dispatch(&expression, &snapshot).is_err());
        }
    }

    #[test]
    fn dispatch_focused_omission_integer_bounds_and_target_rules() {
        let mut alpha = win(0x1a, "1:10", 1, "pikes.alpha", "alpha", false, false);
        alpha.focused = true;
        let mut beta = win(0x1b, "1:11", 1, "pikes.beta", "beta", false, false);
        beta.focused = false;
        let snapshot = snap("s1", 1, Some("1:10"), vec![alpha.clone(), beta]);
        for (expression, expected) in [
            (
                "hl.dsp.window.resize({ x = 1024, y = 0, relative = true })",
                "omarchy-resize-window 26 1024 0",
            ),
            (
                "hl.dsp.window.resize({ x = 0, y = -1024, relative = true })",
                "omarchy-resize-window 26 0 -1024",
            ),
            (
                "hl.dsp.window.fullscreen_state({ internal = 0, client = 2, window = \"address:0x1b\" })",
                "omarchy-set-fullscreen-state 27 0 2 set",
            ),
            (
                "hl.dsp.window.float({ action = \"on\", window = \"address:0x1b\" })",
                "omarchy-toggle-float 27",
            ),
        ] {
            let action = parse_dispatch(expression, &snapshot)
                .unwrap_or_else(|err| panic!("{expression:?} rejected: {err}"));
            assert_eq!(action.authority_line().as_deref(), Some(expected));
        }
        let no_focus = snap("s1", 1, None, vec![alpha.clone()]);
        let rejected = [
            "hl.dsp.window.float({ action = \"off\" })",
            "hl.dsp.window.fullscreen({ mode = \"fullscreen\" })",
            "hl.dsp.window.fullscreen_state({ internal = 0, client = 2 })",
            "hl.dsp.window.resize({ x = 10, y = 0, relative = true })",
            "fullscreenstate 0 2",
        ];
        for expression in rejected {
            assert!(
                parse_dispatch(expression, &no_focus).is_err(),
                "no focused window must reject {expression:?}"
            );
        }
        let rejected = [
            "hl.dsp.window.resize({ x = 1025, y = 0, relative = true })",
            "hl.dsp.window.resize({ x = -1025, y = 0, relative = true })",
            "hl.dsp.window.resize({ x = 0, y = 1025, relative = true })",
            "hl.dsp.window.resize({ x = 0, y = 0, relative = true })",
            "hl.dsp.window.resize({ x = 1.5, y = 0, relative = true })",
            "hl.dsp.window.resize({ x = \"10\", y = 0, relative = true })",
            "hl.dsp.window.resize({ x = true, y = 0, relative = true })",
            "hl.dsp.window.resize({ x = 2147483648, y = 0, relative = true })",
            "hl.dsp.window.resize({ x = -2147483649, y = 0, relative = true })",
            "hl.dsp.window.resize({ x = 10, y = 0, relative = false })",
            "hl.dsp.window.resize({ x = 10, y = 0, relative = \"false\" })",
            "hl.dsp.window.resize({ x = 10, y = 0 })",
            "hl.dsp.window.resize({ x = 10, relative = true })",
            "hl.dsp.window.resize({ y = 10, relative = true })",
            "hl.dsp.window.resize({ x = 10, y = 0, relative = true, extra = 1 })",
            "hl.dsp.window.resize({ x = 10, y = 0, relative = true, window = \"address:0x1b\" })",
            "hl.dsp.window.resize({ x = 10, y = 0, relative = true, window = true })",
            "hl.dsp.window.fullscreen_state({ internal = 0, client = \"2\" })",
            "hl.dsp.window.fullscreen_state({ internal = 0, client = 2147483648 })",
            "hl.dsp.window.fullscreen_state({ internal = \"0\", client = 2 })",
            "hl.dsp.window.fullscreen_state({ client = 2 })",
            "hl.dsp.window.fullscreen_state({ internal = 0 })",
            "hl.dsp.window.fullscreen_state({ internal = 0, client = 2, extra = 1 })",
            "hl.dsp.window.fullscreen_state({ internal = 0, client = 2, window = 1 })",
            "hl.dsp.window.fullscreen_state({ internal = 0, client = 2, action = \"bogus\" })",
            "hl.dsp.window.fullscreen_state({ internal = 0, client = 2, action = 1 })",
            "hl.dsp.window.fullscreen_state({ internal = 0, client = 2, layout_aware = \"true\" })",
            "hl.dsp.window.fullscreen_state({ internal = 0, client = 2, layout_aware = 1 })",
            "hl.dsp.window.fullscreen_state({ internal = 2147483648, client = 2 })",
            "hl.dsp.window.fullscreen_state({ internal = 0, client = 2, window = \"address:0xdeadbeef\" })",
            "fullscreenstate 0",
            "fullscreenstate 0 2 0",
            "fullscreenstate  0 2",
            "fullscreenstate 0 x",
            "fullscreenstate 0 99999999999",
            "hl.dsp.window.resize({ x = 10, y = 0, relative = true, window = \"address:0xdeadbeef\" })",
            "hl.dsp.window.set_prop({ prop = \"opaque\", value = \"1\", window = \"address:0x1a\" })",
            "hl.dsp.window.set_prop({ prop = \"opacity\", value = \"0.5\", window = \"address:0x1a\" })",
            "hl.dsp.window.set_prop({ prop = \"opaque\", value = \"toggle\", window = \"address:0xdeadbeef\" })",
            "hl.dsp.window.set_prop({ prop = \"opaque\", value = \"toggle\" })",
            "o.universal_paste()",
            "o.universal_paste extra",
            "o.universal_paste2",
        ];
        for expression in rejected {
            assert!(
                parse_dispatch(expression, &snapshot).is_err(),
                "expression must be rejected: {expression:?}"
            );
        }
    }

    #[test]
    fn dispatch_key_state_and_legacy_sendshortcut_map_bounded_forms() {
        let snapshot = snap("s1", 1, None, vec![]);
        for (expression, expected) in [
            (
                "hl.dsp.send_key_state({ mods = \"SHIFT ALT\", key = \"L\", state = \"down\", window = \"activewindow\" })",
                "omarchy-key-state 9 38 down",
            ),
            (
                "hl.dsp.send_key_state({ mods = \"SHIFT ALT\", key = \"L\", state = \"up\", window = \"activewindow\" })",
                "omarchy-key-state 9 38 up",
            ),
            (
                "hl.dsp.send_key_state({ mods = \"CTRL\", key = \"V\", state = \"down\" })",
                "omarchy-key-state 4 47 down",
            ),
            (
                "hl.dsp.send_key_state({key=\"d\",mods=\"ALT SHIFT\",state=\"up\",window=\"\"})",
                "omarchy-key-state 9 32 up",
            ),
            (
                "hl.dsp.send_key_state({ mods = \"SUPER CONTROL ALT SHIFT\", key = \"TAB\", state = \"down\", window = \"activewindow\" })",
                "omarchy-key-state 77 15 down",
            ),
            ("sendshortcut SHIFT ALT,L,", "omarchy-key-shortcut 9 38"),
            ("sendshortcut SHIFT ALT,D,", "omarchy-key-shortcut 9 32"),
            (
                "sendshortcut  CTRL , RETURN , activewindow ",
                "omarchy-key-shortcut 4 28",
            ),
            (
                "sendshortcut SHIFT ALT,L,activewindow",
                "omarchy-key-shortcut 9 38",
            ),
            ("sendshortcut  SHIFT,L,", "omarchy-key-shortcut 1 38"),
        ] {
            let action = parse_dispatch(expression, &snapshot)
                .unwrap_or_else(|_| panic!("rejected {expression:?}"));
            assert_eq!(action.authority_line().as_deref(), Some(expected));
        }
        for expression in [
            "hl.dsp.send_key_state({ mods = \"CTRL\", key = \"V\", state = \"pressed\" })",
            "hl.dsp.send_key_state({ mods = \"CTRL\", key = \"V\", state = \"Down\" })",
            "hl.dsp.send_key_state({ mods = \"\", key = \"V\", state = \"down\" })",
            "hl.dsp.send_key_state({ mods = \"SHIFT  ALT\", key = \"V\", state = \"down\" })",
            "hl.dsp.send_key_state({ mods = \"HYPER\", key = \"V\", state = \"down\" })",
            "hl.dsp.send_key_state({ mods = \"CTRL\", key = \"\", state = \"down\" })",
            "hl.dsp.send_key_state({ mods = \"CTRL\", key = \"NOPE\", state = \"down\" })",
            "hl.dsp.send_key_state({ mods = \"CTRL\", key = \"mouse_down\", state = \"down\" })",
            "hl.dsp.send_key_state({ mods = \"CTRL\", key = \"mouse:272\", state = \"down\" })",
            "hl.dsp.send_key_state({ mods = \"CTRL\", key = \"code:1027\", state = \"down\" })",
            "hl.dsp.send_key_state({ mods = \"CTRL\", key = \"V\", state = \"down\", window = \"address:0x1a\" })",
            "hl.dsp.send_key_state({ mods = \"CTRL\", key = \"V\", state = \"down\", window = \"class:foot\" })",
            "hl.dsp.send_key_state({ mods = \"CTRL\", key = \"V\", state = \"down\", window = \"1\" })",
            "hl.dsp.send_key_state({ mods = \"CTRL\", key = \"V\", state = \"down\", window = 1 })",
            "hl.dsp.send_key_state({ mods = \"CTRL\", key = \"V\", state = \"down\", window = true })",
            "hl.dsp.send_key_state({ mods = \"CTRL\", key = \"V\" })",
            "hl.dsp.send_key_state({ mods = \"CTRL\", state = \"down\" })",
            "hl.dsp.send_key_state({ key = \"V\", state = \"down\" })",
            "hl.dsp.send_key_state({ mods = \"CTRL\", key = \"V\", state = \"down\", extra = 1 })",
            "hl.dsp.send_key_state({ mods = \"CTRL\", key = \"V\", state = \"down\", mods = \"CTRL\" })",
            "hl.dsp.send_key_state({ mods = 4, key = \"V\", state = \"down\" })",
            "hl.dsp.send_key_state({ mods = \"CTRL\", key = \"V\\x\", state = \"down\" })",
            "hl.dsp.send_key_state({ mods = \"CTRL\", key = \"V\", state = \"down\" }) extra",
            "hl.dsp.send_key_state({ mods = \"CTRL\", key = \"V\", state = \"down\" })\n",
            "sendshortcut SHIFT ALT,L",
            "sendshortcut SHIFT ALT,L,,",
            "sendshortcut SHIFT ALT,L,extra",
            "sendshortcut SHIFT ALT,L,activewindow extra",
            "sendshortcut SHIFT ALT,L,1",
            "sendshortcut ,L,",
            "sendshortcut SHIFT,,",
            "sendshortcut SHIFT,NOPE,",
            "sendshortcut SHIFT,mouse_down,",
            "sendshortcut SHIFT,mouse:272,",
            "sendshortcut SHIFT  ALT,L,",
            "sendshortcut SHIFT,ALT,L,",
            "sendshortcut SHIFT,L",
            "sendshortcut",
            "sendshortcut SHIFT,L,\\x",
        ] {
            assert!(
                parse_dispatch(expression, &snapshot).is_err(),
                "expression must be rejected: {expression:?}"
            );
        }
        let overlong_mods = format!(
            "hl.dsp.send_key_state({{ mods = \"{}\", key = \"L\", state = \"down\" }})",
            "SHIFT ".repeat(12)
        );
        assert!(parse_dispatch(&overlong_mods, &snapshot).is_err());
        let overlong_key = format!("sendshortcut SHIFT,{},activewindow", "L".repeat(65));
        assert!(parse_dispatch(&overlong_key, &snapshot).is_err());
        let multiline =
            "hl.dsp.send_key_state({ mods = \"CTRL\", key = \"V\", state = \"down\" })\n";
        assert!(parse_dispatch(multiline, &snapshot).is_err());
    }

    #[test]
    fn dispatch_legacy_pixel_resize_and_move_forms_map_and_reject() {
        let mut alpha = win(0x1a, "1:10", 1, "pikes.alpha", "alpha", false, false);
        alpha.focused = true;
        let beta = win(0x1b, "1:11", 1, "pikes.beta", "beta", false, false);
        let snapshot = snap("s1", 1, Some("1:10"), vec![alpha.clone(), beta]);
        for (expression, expected) in [
            (
                "resizewindowpixel exact 200 120,address:0x1a",
                "omarchy-float-resize 26 200 120",
            ),
            (
                "resizewindowpixel exact 1300 900,address:1b",
                "omarchy-float-resize 27 1300 900",
            ),
            (
                "movewindowpixel exact 40 50,address:0x1a",
                "omarchy-float-move 26 40 50",
            ),
            (
                "movewindowpixel exact -10 20,address:1b",
                "omarchy-float-move 27 -10 20",
            ),
            (
                "resizeactive exact 200 120 address:0x1a",
                "omarchy-float-resize 26 200 120",
            ),
            (
                "resizeactive exact 200 120",
                "omarchy-float-resize 26 200 120",
            ),
            (
                "resizeactive 10 0 address:0x1a",
                "omarchy-resize-window 26 10 0",
            ),
            ("resizeactive -10 0", "omarchy-resize-window 26 -10 0"),
            (
                "resizeactive 10 0 address:0x1b",
                "omarchy-resize-window 27 10 0",
            ),
            (
                "moveactive 40 50 address:0x1a",
                "omarchy-float-move 26 40 50",
            ),
            ("moveactive -10 20", "omarchy-float-move 26 -10 20"),
            ("moveactive 40 50 address:1b", "omarchy-float-move 27 40 50"),
        ] {
            let action = parse_dispatch(expression, &snapshot)
                .unwrap_or_else(|err| panic!("{expression:?} rejected: {err}"));
            assert_eq!(action.authority_line().as_deref(), Some(expected));
        }
        let rejected = [
            "resizewindowpixel 200 120,address:0x1a",
            "resizewindowpixel exact 0 120,address:0x1a",
            "resizewindowpixel exact -1 120,address:0x1a",
            "resizewindowpixel exact 16385 120,address:0x1a",
            "resizewindowpixel exact 200 120,address:0xdeadbeef",
            "resizewindowpixel exact 200 120,0x1a",
            "resizewindowpixel exact 200 120 address:0x1a",
            "resizewindowpixel exact 200 120,address:0x1a extra",
            "resizewindowpixel exact 200  120,address:0x1a",
            "movewindowpixel 40 50,address:0x1a",
            "movewindowpixel exact 16385 0,address:0x1a",
            "movewindowpixel exact 40 50,address:0xdeadbeef",
            "movewindowpixel exact 40 50",
            "movewindowpixel exact 40 50,address:0x1a extra",
            "resizeactive exact 0 10",
            "resizeactive exact 10 16385",
            "resizeactive exact 10",
            "resizeactive exactly 10 10",
            "resizeactive 0 0",
            "resizeactive 1025 0",
            "resizeactive 0 -1025",
            "resizeactive 10 10 extra extra",
            "resizeactive 10 10 address:0xdeadbeef",
            "moveactive 10",
            "moveactive 16385 0",
            "moveactive 10 20 extra extra",
            "moveactive 10 20 address:0xdeadbeef",
        ];
        for expression in rejected {
            assert!(
                parse_dispatch(expression, &snapshot).is_err(),
                "expression must be rejected: {expression:?}"
            );
        }
        let no_focus = snap("s1", 1, None, vec![alpha]);
        assert!(parse_dispatch("resizeactive 10 0", &no_focus).is_err());
        assert!(parse_dispatch("resizeactive exact 10 10", &no_focus).is_err());
        assert!(parse_dispatch("moveactive 10 20", &no_focus).is_err());
        assert!(parse_dispatch("moveactive 10 20 address:0x1a", &no_focus).is_ok());
    }

    #[test]
    fn dispatch_cursor_move_maps_bounded_warp_and_rejects_invalid() {
        let snapshot = snap("s1", 1, None, vec![]);
        for (expression, expected) in [
            (
                "hl.dsp.cursor.move({ x = 160, y = 120 })",
                "omarchy-pointer-warp 160 120",
            ),
            ("hl.dsp.cursor.move({x=0,y=0})", "omarchy-pointer-warp 0 0"),
            (
                "hl.dsp.cursor.move( { x = 319 , y = 239 } )",
                "omarchy-pointer-warp 319 239",
            ),
        ] {
            assert_eq!(
                parse_dispatch(expression, &snapshot).map(|action| action.authority_line()),
                Ok(Some(expected.to_string())),
                "expression {expression:?}"
            );
        }
        for bad in [
            "hl.dsp.cursor.move({ x = -1, y = 10 })",
            "hl.dsp.cursor.move({ x = 10, y = -1 })",
            "hl.dsp.cursor.move({ x = 320, y = 10 })",
            "hl.dsp.cursor.move({ x = 10, y = 240 })",
            "hl.dsp.cursor.move({ x = 10 })",
            "hl.dsp.cursor.move({ y = 10 })",
            "hl.dsp.cursor.move({ x = 1.5, y = 2 })",
            "hl.dsp.cursor.move({ x = \"10\", y = 2 })",
            "hl.dsp.cursor.move({ x = true, y = 2 })",
            "hl.dsp.cursor.move({ x = 10, y = 2, extra = 1 })",
            "hl.dsp.cursor.move({ x = 10, x = 11, y = 2 })",
            "hl.dsp.cursor.move({ x = 999999999999, y = 2 })",
            "hl.dsp.cursor.move({ x = 10, y = 2 }) extra",
            "hl.dispatch(hl.dsp.cursor.move({ x = 10, y = 2 }))",
            "hl.dsp.cursor.warp({ x = 10, y = 2 })",
            "hl.dsp.cursor.move({ x = 10, y = 2 }) \n",
        ] {
            assert!(parse_dispatch(bad, &snapshot).is_err(), "accepted {bad:?}");
        }
    }

    #[test]
    fn dispatch_rejects_open_ended_expressions_and_bad_input() {
        let snapshot = snap(
            "s1",
            1,
            Some("1:10"),
            vec![win(0x1a, "1:10", 1, "a", "b", false, false)],
        );
        let rejected = [
            "",
            "hyprctl dispatch workspace 2",
            "hl.dsp.focus({ workspace = \"m+2\" })",
            "hl.dsp.focus({ workspace = \"special:scratchpad\" })",
            "hl.dsp.workspace.toggle_special(\"\")",
            "hl.dsp.workspace.toggle_special(\"special:scratchpad\")",
            "hl.dsp.workspace.toggle_special(\"bad name\")",
            "hl.dsp.workspace.toggle_special(\"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\")",
            "hl.dsp.workspace.toggle_special({ name = \"scratchpad\" })",
            "hl.dsp.focus({ workspace = \"0\" })",
            "hl.dsp.focus({ workspace = \"11\" })",
            "hl.dsp.focus({ workspace = \"01\" })",
            "hl.dsp.focus({ workspace = 1 })",
            "hl.dsp.focus({ monitor = \"DVI-1\" })",
            "hl.dsp.focus({ window = \"address:0xdeadbeef\" })",
            "hl.dsp.focus({ window = \"address:0\" })",
            "hl.dsp.focus({ window = \"address:0x\" })",
            "hl.dsp.focus({ window = \"address:00000000000000001\" })",
            "hl.dsp.focus({ window = \"class:pikes.alpha\" })",
            "hl.dsp.focus({ window = hl.get_window(\"class:pikes.alpha\") })",
            "hl.dsp.focus({ direction = \"left\" })",
            "hl.dsp.focus(function() return 1 end)",
            "hl.dsp.exec_cmd(\"unterminated)",
            "hl.dsp.exec_cmd(\"\")",
            "hl.dsp.layout(\"dwindle\")",
            "hl.dsp.layout(\"toggle_split\")",
            "hl.dsp.layout(\"\")",
            "hl.dsp.layout('togglesplit')",
            "hl.dsp.layout(\"togglesplit\", \"extra\")",
            "hl.dsp.layout(\"togglesplit\", {})",
            "hl.dsp.layout({ action = \"togglesplit\" })",
            "hl.dsp.layout()",
            "hl.dsp.global(\"fullscreen\")",
            "hl.dsp.global(\"\")",
            "hl.dsp.global(\"omarchy\")",
            "hl.dsp.global(\":menu.root\")",
            "hl.dsp.global(\"omarchy:\")",
            "hl.dsp.global(\"omarchy:bad name\")",
            "hl.dsp.global(\"omarchy:bad;name\")",
            "hl.dsp.global(\"omarchy:bad/name\")",
            "hl.dsp.global(\"omarchy:bad'name\")",
            "hl.dsp.global(\"omarchy:bad\\\\name\")",
            "hl.dsp.global(\"omarchy:menu.root\", \"extra\")",
            "hl.dsp.global({ target = \"omarchy:menu.root\" })",
            "hl.dsp.global('omarchy:menu.root')",
            "hl.dsp.global(42)",
            "hl.dsp.window.alter_zorder({ window = \"address:0x1a\" })",
            "hl.dsp.window.pin({ window = \"address:0x1a\", action = \"set\" })",
            "hl.dsp.window.tag({ window = \"address:0x1a\" })",
            "hl.dsp.window.tag({ tag = \"omarchy-minimized-from-1\", window = \"address:0x1a\" })",
            "hl.dsp.window.tag({ tag = \"+\", window = \"address:0x1a\" })",
            "hl.dsp.window.tag({ tag = \"+bad name\", window = \"address:0x1a\" })",
            "hl.dsp.window.tag({ tag = \"+aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\", window = \"address:0x1a\" })",
            "hl.dsp.window.tag({ tag = \"+ok\", window = \"address:0xdeadbeef\" })",
            "hl.dsp.window.tag({ tag = \"+ok\", tag = \"+dup\", window = \"address:0x1a\" })",
            "hl.dsp.window.tag({ tag = \"+ok\", window = \"address:0x1a\", extra = 1 })",
            "hl.dsp.window.tag({ tag = true, window = \"address:0x1a\" })",
            "hl.dsp.window.tags({ tag = \"+ok\", window = \"address:0x1a\" })",
            "hl.dsp.window.resize({ window = \"address:0x1a\", x = 1 })",
            "hl.dsp.window.resize({ x = 0, y = 10 })",
            "hl.dsp.window.resize({ x = 10, y = -1 })",
            "hl.dsp.window.resize({ x = 16385, y = 10 })",
            "hl.dsp.window.resize({ x = 10, y = 10, extra = 1 })",
            "hl.dsp.window.move({ x = 16385, y = 0 })",
            "hl.dsp.window.move({ x = 1025, y = 0, relative = true })",
            "hl.dsp.window.move({ x = 0, y = -1025, relative = true })",
            "hl.dsp.window.move({ x = 10, y = 0, relative = \"true\" })",
            "hl.dsp.window.alter_zorder({ mode = \"side\" })",
            "hl.dsp.window.center({ window = \"address:0x1a\", extra = 1 })",
            "hl.config({ general = {} })",
            "hl.window_rule({})",
            "eval hl.config({})",
            "hl.dsp.window.move({ workspace = \"special:\", window = \"address:0x1a\" })",
            "hl.dsp.window.move({ workspace = \"special:bad name\", window = \"address:0x1a\" })",
            "hl.dsp.window.move({ workspace = \"2\", follow = \"false\", window = \"address:0x1a\" })",
            "hl.dsp.window.move({ workspace = \"2\", follow = false, window = \"address:0x1a\", monitor = \"HEADLESS-1\" })",
            "hl.dsp.window.move({ workspace = \"2\", workspace = \"3\", window = \"address:0x1a\" })",
            "hl.dsp.window.close({ window = \"address:0x1a\", extra = true })",
            "hl.dsp.group.active({ index = 0 })",
            "hl.dsp.group.active({ index = 9 })",
            "hl.dsp.group.active({ index = 1, extra = 2 })",
            "hl.dsp.group.toggle({})",
            "hl.dsp.window.move({ out_of_group = false })",
            "hl.dsp.window.move({ into_group = \"x\" })",
            "hl.dsp.window.move({ into_group = \"l\", x = 1 })",
            "hl.dsp.window.swap()",
            "hl.dsp.window.swap({})",
            "hl.dsp.window.swap({ direction = \"left\" })",
            "hl.dsp.window.swap({ direction = \"x\" })",
            "hl.dsp.window.swap({ direction = true })",
            "hl.dsp.window.swap({ direction = \"l\", extra = 1 })",
            "hl.dsp.window.swap({ direction = \"l\", window = \"address:0x1a\" })",
            "hl.dsp.window.swap({ direction = \"l\", direction = \"r\" })",
            "hl.dsp.window.swap({ direction = \"l\" }, {})",
            "hl.dsp.window.float({ window = \"address:0x1a\" })",
            "hl.dsp.window.float({ action = \"on\", window = \"address:0x1a\", extra = true })",
            "hl.dsp.window.fullscreen({ mode = \"maximized\", action = \"bogus\", window = \"address:0x1a\" })",
            "hl.dsp.window.fullscreen({ layout_aware = 1, window = \"address:0x1a\" })",
            "hl.dsp.window.fullscreen({ mode = \"side\", window = \"address:0x1a\" })",
            "fullscreen 1 bogus",
            "fullscreen 0 set extra",
            "hl.dsp.window.set_prop({ prop = \"border\", value = \"1\", window = \"address:0x1a\" })",
            "hl.dsp.window.set_prop({ prop = \"no_anim\", value = \"0\", window = \"address:0x1a\" })",
            "hl.dsp.window.set_prop({ prop = \"no_anim\", value = \"1\", window = \"address:0x1a\", extra = true })",
            "o.workspaces.focus(2, \"DVI-1\")",
            "o.workspaces.focus(0, \"HEADLESS-1\")",
            "o.workspaces.focus(11, \"HEADLESS-1\")",
            "o.workspaces.focus(2, \"HEADLESS-1\") extra",
            "hl.dsp.focus({ monitor = \"HEADLESS-1\", direction = \"l\" })",
            "hl.dsp.focus({})",
            "hl.dsp.focus({ workspace = \"1\", })",
            "hl.dsp.focus({ workspace = \"HEADLESS-\\x31\" })",
            "hl.dsp.focus({ workspace = \"1\" })\n",
            "hl.dsp.focus({ workspace = '1' })",
            "hl.dsp.focus({ workspace = \"1\""
        ];
        for expression in rejected {
            assert!(
                parse_dispatch(expression, &snapshot).is_err(),
                "expression must be rejected: {expression:?}"
            );
        }
        let long = format!("hl.dsp.global(\"omarchy:{}\")", "a".repeat(129));
        assert!(
            parse_dispatch(&long, &snapshot).is_err(),
            "overlong global target must be rejected"
        );
        let app_long = format!("hl.dsp.global(\"{}:root\")", "a".repeat(129));
        assert!(
            parse_dispatch(&app_long, &snapshot).is_err(),
            "overlong app_id must be rejected"
        );
        // Only the exact stock shell launcher expression maps to the bounded
        // authority locker-launcher session role; all other exec_cmd forms
        // remain rejected above.
        let launcher = parse_dispatch("hl.dsp.exec_cmd(\"omarchy-launch-shell\")", &snapshot)
            .expect("exact stock shell launcher dispatch");
        assert_eq!(launcher, DispatchAction::LaunchShellLauncher);
        assert_eq!(
            launcher.authority_line().as_deref(),
            Some(
                format!(
                    "session-exec {} role locker-launcher",
                    hex_encode("omarchy-launch-shell")
                )
                .as_str()
            )
        );
        // Backslash escapes anywhere are refused as invalid input.
        assert_eq!(
            parse_dispatch("hl.dsp.focus({ workspace = \"1\\\"\" })", &snapshot),
            Err(ERR_INVALID)
        );
        assert_eq!(
            parse_dispatch("hl.dsp.focus({ workspace = \"1\" })\r", &snapshot),
            Err(ERR_INVALID)
        );
        // Unknown extra top-level suffix after a valid expression fails.
        assert!(parse_dispatch(
            "hl.dsp.focus({ workspace = \"1\" }); os.execute(\"x\")",
            &snapshot
        )
        .is_err());
    }

    #[test]
    fn special_workspace_state_json_and_events_represent_named_specials() {
        let base = state_text(
            "s1",
            1,
            Some("1:10"),
            false,
            (0, 0, 320, 240),
            &[StateWin {
                key: "1:10",
                id: 1,
                ws: 11,
                focused: true,
                visible: true,
                app: "pikes.alpha",
                title: "alpha-title",
                floating: false,
                fullscreen: 0,
            }],
        );
        let active =
            parse_ok(&base.replace("focus_key=", "special_entry=11,scratchpad,1,1\nfocus_key="));
        assert_eq!(active.specials.len(), 1);
        assert_eq!(active.specials[0].id, -1);
        assert_eq!(active.specials[0].name, "special:scratchpad");
        assert!(active.specials[0].active);
        assert!(monitors_json(&active).contains(
            "\"specialWorkspace\":{\"address\":\"special:scratchpad\",\"type\":\"special\",\"name\":\"special:scratchpad\"}"
        ));
        assert!(workspaces_json(&active).contains(
            "{\"address\":\"special:scratchpad\",\"type\":\"special\",\"name\":\"special:scratchpad\",\"monitor\":\"HEADLESS-1\",\"monitorID\":0,\"windows\":1,\"hasfullscreen\":false,\"lastwindow\":\"0x1\",\"lastwindowtitle\":\"alpha-title\",\"ispersistent\":false,\"tiledLayout\":\"dwindle\"}"
        ));
        assert!(clients_json(&active).contains(
            "\"workspace\":{\"address\":\"special:scratchpad\",\"type\":\"special\",\"name\":\"special:scratchpad\"}"
        ));
        // Pinned Hyprland omits "id" for special workspaces in every JSON
        // shape; no synthetic negative id is emitted anywhere.
        assert!(!monitors_json(&active).contains("\"id\":-1"));
        assert!(!workspaces_json(&active).contains("\"id\":-"));
        assert!(!clients_json(&active).contains("\"id\":-1"));
        assert!(workspaces_json(&active).contains("\"id\":1,\"type\":\"normal\""));
        let inactive =
            parse_ok(&base.replace("focus_key=", "special_entry=11,scratchpad,0,1\nfocus_key="));
        assert!(monitors_json(&inactive)
            .contains("\"specialWorkspace\":{\"address\":\"\",\"type\":\"\",\"name\":\"\"}"));
        assert_eq!(
            diff_events(&inactive, &active),
            vec![
                "activespecial>>special:scratchpad,HEADLESS-1".to_string(),
                "activespecialv2>>special:scratchpad,special:scratchpad,HEADLESS-1".to_string(),
            ]
        );
        assert_eq!(
            diff_events(&active, &inactive),
            vec![
                "activespecial>>,HEADLESS-1".to_string(),
                "activespecialv2>>,,HEADLESS-1".to_string(),
            ]
        );
        let mut normal_window = active.clone();
        normal_window.specials[0].active = false;
        normal_window.windows[0].workspace = 1;
        normal_window.focus = None;
        let mut special_window = normal_window.clone();
        special_window.windows[0].workspace = 11;
        special_window.focus = Some("1:10".to_string());
        special_window.specials[0].active = true;
        assert_eq!(
            diff_events(&normal_window, &special_window),
            vec![
                "activespecial>>special:scratchpad,HEADLESS-1".to_string(),
                "activespecialv2>>special:scratchpad,special:scratchpad,HEADLESS-1".to_string(),
                "movewindowv2>>0x1,special:scratchpad,special:scratchpad".to_string(),
                "activewindowv2>>0x1".to_string(),
            ]
        );
        // Two named specials keep internal sequential negative ids for
        // ordering/filters while their emitted identity omits "id"; an
        // inactive empty special is omitted from j/workspaces while an active
        // empty one is listed, and switching specials emits the event pair.
        let two = parse_ok(&base.replace(
            "focus_key=",
            "special_entry=11,scratchpad,0,1\nspecial_entry=12,qconsole,1,0\nfocus_key=",
        ));
        assert_eq!(two.specials.len(), 2);
        assert_eq!(two.specials[0].id, -1);
        assert_eq!(two.specials[1].id, -2);
        assert_eq!(two.specials[1].name, "special:qconsole");
        assert!(monitors_json(&two).contains(
            "\"specialWorkspace\":{\"address\":\"special:qconsole\",\"type\":\"special\",\"name\":\"special:qconsole\"}"
        ));
        let list = workspaces_json(&two);
        assert!(list.contains(
            "{\"address\":\"special:scratchpad\",\"type\":\"special\",\"name\":\"special:scratchpad\""
        ));
        assert!(list.contains(
            "{\"address\":\"special:qconsole\",\"type\":\"special\",\"name\":\"special:qconsole\""
        ));
        assert!(!list.contains("\"id\":-1"));
        assert!(!list.contains("\"id\":-2"));
        let empty_active = parse_ok(&base.replace("window=1:10,11,", "window=1:10,12,").replace(
            "focus_key=",
            "special_entry=11,scratchpad,0,0\nspecial_entry=12,qconsole,1,1\nfocus_key=",
        ));
        let empty_list = workspaces_json(&empty_active);
        assert!(!empty_list.contains("\"address\":\"special:scratchpad\""));
        assert!(empty_list.contains("\"address\":\"special:qconsole\""));
        assert!(!empty_list.contains("\"id\":-"));
        assert_eq!(
            diff_events(&inactive, &two),
            vec![
                "activespecial>>special:qconsole,HEADLESS-1".to_string(),
                "activespecialv2>>special:qconsole,special:qconsole,HEADLESS-1".to_string(),
            ]
        );
        // A newly appearing named special is announced with createworkspacev2
        // using its addressable/display name before movewindowv2.
        let mut newly_special = inactive.clone();
        newly_special.specials[0].windows = 1;
        newly_special.windows[0].workspace = 11;
        let mut without_new_special = newly_special.clone();
        without_new_special.specials.clear();
        without_new_special.windows[0].workspace = 1;
        assert_eq!(
            diff_events(&without_new_special, &newly_special),
            vec![
                "createworkspacev2>>special:scratchpad,special:scratchpad".to_string(),
                "movewindowv2>>0x1,special:scratchpad,special:scratchpad".to_string(),
            ]
        );
        // Invalid special state is rejected: out-of-range id, bad name,
        // multiple active specials and unknown window workspace.
        assert!(parse_state_response(
            &base.replace("focus_key=", "special_entry=12,scratchpad,1,1\nfocus_key=")
        )
        .is_err());
        assert!(parse_state_response(
            &base.replace("focus_key=", "special_entry=11,bad name,1,1\nfocus_key=")
        )
        .is_err());
        assert!(parse_state_response(&base.replace(
            "focus_key=",
            "special_entry=11,a,1,1\nspecial_entry=12,b,1,0\nfocus_key="
        ))
        .is_err());
        assert!(parse_state_response(&base.replace(
            "focus_key=",
            "special_entry=11,a,0,1\nspecial_entry=13,b,0,0\nfocus_key="
        ))
        .is_err());
    }

    #[test]
    fn parses_layer_lines_and_serves_truthful_layers_and_instances() {
        let base = state_text("0123456789abcdef", 1, None, false, (0, 0, 320, 240), &[]);
        let ns = hex_encode("org.omarchy.screensaver");
        let layer_line = format!("layer=1:10,{ns},3,10,20,100,40,1,1,7\n");
        let unmapped = format!("layer=1:11,{ns},2,0,0,0,0,0,0,8\n");
        let text = base.replace(
            "windows_total=",
            &format!("{layer_line}{unmapped}windows_total="),
        );
        let snapshot = parse_ok(&text);
        assert_eq!(snapshot.pid, 1000);
        assert_eq!(snapshot.wl_socket, "wayland-0");
        assert_eq!(snapshot.session_time, 1_700_000_000);
        assert_eq!(snapshot.layers.len(), 2);
        assert_eq!(snapshot.layers[0].namespace, "org.omarchy.screensaver");
        assert_eq!((snapshot.layers[0].x, snapshot.layers[0].y), (10, 20));
        assert_eq!(
            (snapshot.layers[0].width, snapshot.layers[0].height),
            (100, 40)
        );
        assert!(snapshot.layers[0].mapped && snapshot.layers[0].onscreen);
        assert_eq!(snapshot.layers[0].order, 7);
        let layers = layers_json(&snapshot);
        assert!(layers.starts_with("{\"HEADLESS-1\":{\"levels\":{\"0\":["));
        assert!(layers.contains("\"namespace\":\"org.omarchy.screensaver\""));
        assert!(layers.contains("\"pid\":0"));
        assert!(layers.contains("\"x\":10,\"y\":20,\"w\":100,\"h\":40"));
        assert!(layers.contains("\"monitor\":0,\"monitorName\":\"HEADLESS-1\""));
        assert!(layers.contains("\"mapped\":true,\"onscreen\":true"));
        assert_eq!(layers.matches("org.omarchy.screensaver").count(), 1);
        assert!(layers.contains("\"2\":[]"));
        assert_eq!(
            instances_json(&snapshot, "sig-1"),
            "[{\"instance\":\"sig-1\",\"pid\":1000,\"wl_socket\":\"wayland-0\",\"time\":1700000000}]"
        );
        for bad in [
            format!("layer=1:10,{ns},4,0,0,1,1,1,1,1\n"),
            format!("layer=1:10,{ns},2,0,0,1,1,2,0,1\n"),
            format!("layer=1:10,{ns},2,0,0,1,1,0,1,1\n"),
            "layer=1:10,zz,2,0,0,1,1,1,1,1\n".to_string(),
            "layer=1:10,00,2,0,0,1,1,1\n".to_string(),
            format!("layer=1:10,{ns},2,0,0,1,1,1,1,1\nlayer=1:10,{ns},2,0,0,1,1,1,1,2\n"),
            format!("layer=1:10,{ns},2,-99999,0,1,1,1,1,1\n"),
        ] {
            let bad_text = base.replace("windows_total=", &format!("{bad}windows_total="));
            assert!(parse_state_response(&bad_text).is_err(), "accepted {bad:?}");
        }
        for missing in [
            "pid=1000\n",
            "wl_socket=wayland-0\n",
            "session_time=1700000000\n",
        ] {
            assert!(
                parse_state_response(&base.replace(missing, "")).is_err(),
                "accepted missing {missing:?}"
            );
        }
        assert!(parse_state_response(&base.replace("pid=1000", "pid=0")).is_err());
        assert!(parse_state_response(&base.replace("pid=1000", "pid=+1")).is_err());
    }

    #[test]
    fn fullscreen_state_and_typed_action_semantics_are_pinned() {
        let mut window = win(0x1a, "1:10", 1, "foot", "term", false, false);
        window.fullscreen = 1;
        window.fullscreen_client = 0;
        let snapshot = snap("s1", 1, Some("1:10"), vec![window.clone()]);
        let line = |expression: &str, snapshot: &Snapshot| {
            parse_dispatch(expression, snapshot)
                .unwrap_or_else(|err| panic!("{expression:?} rejected: {err}"))
                .authority_line()
        };
        assert_eq!(
            line(
                "hl.dsp.window.fullscreen({ mode = \"maximized\", action = \"set\", window = \"address:0x1a\" })",
                &snapshot
            )
            .as_deref(),
            None,
            "set at the current internal mode is a no-op"
        );
        assert_eq!(
            line(
                "hl.dsp.window.fullscreen({ mode = \"maximized\", action = \"unset\", window = \"address:0x1a\" })",
                &snapshot
            )
            .as_deref(),
            Some("omarchy-set-fullscreen 26 none")
        );
        let mut tiled = snapshot.clone();
        tiled.windows[0].fullscreen = 0;
        assert_eq!(
            line(
                "hl.dsp.window.fullscreen({ mode = \"maximized\", action = \"unset\", window = \"address:0x1a\" })",
                &tiled
            ),
            None,
            "unset away from the current mode is a no-op"
        );
        assert_eq!(
            line("hl.dsp.window.fullscreen({ mode = \"1\", action = \"set\", window = \"address:0x1a\" })", &tiled)
                .as_deref(),
            Some("omarchy-set-fullscreen 26 maximized")
        );
        assert_eq!(
            line("hl.dsp.window.fullscreen({ mode = \"0\", action = \"set\", window = \"address:0x1a\" })", &tiled)
                .as_deref(),
            Some("omarchy-set-fullscreen 26 fullscreen")
        );
        assert_eq!(
            line(
                "hl.dsp.window.fullscreen({ window = \"address:0x1a\", layout_aware = false })",
                &tiled
            )
            .as_deref(),
            Some("omarchy-toggle-fullscreen 26"),
            "pinned default mode and layout_aware are accepted"
        );
        assert_eq!(
            line("fullscreen", &tiled).as_deref(),
            Some("omarchy-toggle-fullscreen 26")
        );
        assert_eq!(
            line("fullscreen 1", &tiled).as_deref(),
            Some("omarchy-set-fullscreen 26 maximized")
        );
        assert_eq!(
            line("fullscreen 1 unset", &snapshot).as_deref(),
            Some("omarchy-set-fullscreen 26 none")
        );
        assert_eq!(
            line("fullscreen 0 unset", &tiled),
            None,
            "legacy fullscreen unset away from fullscreen is a no-op"
        );
        assert_eq!(
            line("fullscreenstate 1 0", &snapshot).as_deref(),
            Some("omarchy-set-fullscreen-state 26 1 0 unset")
        );
        let mut split = snapshot;
        split.windows[0].fullscreen = 2;
        split.windows[0].fullscreen_client = 1;
        assert_eq!(
            line("fullscreenstate 2 1", &split).as_deref(),
            Some("omarchy-set-fullscreen-state 26 2 1 unset")
        );
        assert_eq!(
            line("fullscreenstate 0 2", &split).as_deref(),
            Some("omarchy-set-fullscreen-state 26 0 2 set")
        );
        assert_eq!(
            line("fullscreen 0 unset", &split).as_deref(),
            Some("omarchy-set-fullscreen 26 none"),
            "legacy single-mode unset uses the internal mode"
        );
        assert_eq!(
            line("fullscreen 1 unset", &split),
            None,
            "legacy single-mode unset ignores a distinct client mode"
        );
        assert!(clients_json(&split).contains("\"fullscreen\":2,\"fullscreenClient\":1"));
        let active = active_window_json(&split);
        assert!(active.contains("\"fullscreen\":2,\"fullscreenClient\":1"));
        let plain = active_window_plain(&split);
        assert!(plain.contains("\tfullscreen: 2\n"), "{plain}");
        assert!(plain.contains("\tfullscreenClient: 1\n"), "{plain}");
        let parsed = parse_ok(
            &state_text(
                "0123456789abcdef",
                1,
                Some("1:10"),
                false,
                (0, 0, 320, 240),
                &[StateWin {
                    key: "1:10",
                    id: 0x1a,
                    ws: 1,
                    focused: true,
                    visible: true,
                    app: "foot",
                    title: "foot",
                    floating: false,
                    fullscreen: 2,
                }],
            )
            .replace("window_meta=1:10,26,0,2,2", "window_meta=1:10,26,0,2,1"),
        );
        assert_eq!(parsed.windows[0].fullscreen, 2);
        assert_eq!(parsed.windows[0].fullscreen_client, 1);
    }

    #[test]
    fn plain_queries_and_extended_dispatch_forms_are_truthful() {
        let mut window = win(0x1a, "1:10", 1, "foot", "term", false, false);
        window.pid = 4242;
        let snapshot = snap("s1", 1, Some("1:10"), vec![window.clone()]);
        let monitors = monitors_plain(&snapshot, false);
        assert!(monitors.starts_with("Monitor HEADLESS-1 (ID 0):\n"));
        assert!(monitors.contains("\t320x240@60.00000 at 0x0\n"));
        assert!(monitors.contains("\tfocused: yes\n"));
        assert!(monitors_plain(&snapshot, true).contains("\t320x240@"));
        let active = active_window_plain(&snapshot);
        assert!(active.starts_with("Window 1a -> term:\n"));
        assert!(active.contains("\tpid: 4242\n"));
        assert_eq!(
            active_window_plain(&snap("s1", 1, None, Vec::new())),
            "Invalid\n"
        );
        assert_eq!(
            classify_request(b"plugin list -j"),
            Request::PluginList { json: true }
        );
        assert_eq!(
            classify_request(b"j/locked"),
            Request::Locked { json: true }
        );
        assert_eq!(
            parse_dispatch(
                "hl.dsp.window.fullscreen({ mode = \"maximized\", action = \"toggle\", window = \"address:0x1a\" })",
                &snapshot
            )
            .expect("maximized toggle")
            .authority_line()
            .as_deref(),
            Some("omarchy-set-fullscreen 26 maximized")
        );
        let mut maximized = snapshot.clone();
        maximized.windows[0].fullscreen = 1;
        assert_eq!(
            parse_dispatch(
                "hl.dsp.window.fullscreen({ mode = \"maximized\", action = \"toggle\", window = \"address:0x1a\" })",
                &maximized
            )
            .expect("maximized unset")
            .authority_line()
            .as_deref(),
            Some("omarchy-set-fullscreen 26 none")
        );
        assert_eq!(
            parse_dispatch("hl.dsp.exec_cmd(\"true\")", &snapshot)
                .expect("exec command")
                .authority_line()
                .as_deref(),
            Some("session-exec 74727565")
        );
        assert_eq!(
            parse_dispatch("hl.dsp.exit()", &snapshot)
                .expect("exit")
                .authority_line()
                .as_deref(),
            Some("quit")
        );
        assert_eq!(
            parse_dispatch("workspace 2", &snapshot),
            Ok(DispatchAction::Workspace(2))
        );
        assert_eq!(
            parse_dispatch("focuswindow address:0x1a", &snapshot),
            Ok(DispatchAction::FocusWindow(0x1a))
        );
        assert_eq!(
            parse_dispatch("o.workspaces.focus(2)", &snapshot),
            Ok(DispatchAction::Workspace(2))
        );
    }

    #[test]
    fn request_classification_is_bounded_and_strict() {
        assert_eq!(
            classify_request(b"j/status"),
            Request::Status { json: true }
        );
        assert_eq!(classify_request(b"status"), Request::Status { json: false });
        assert_eq!(classify_request(b"status extra"), Request::Unknown);
        assert_eq!(classify_request(b"status\n"), Request::Invalid);
        assert_eq!(classify_request(b"status\t"), Request::Invalid);
        assert_eq!(classify_request(b"status\r"), Request::Invalid);
        assert_eq!(classify_request(b"j/monitors"), Request::Monitors);
        assert_eq!(classify_request(b"j/monitors all"), Request::Monitors);
        assert_eq!(
            classify_request(b"monitors"),
            Request::MonitorsPlain { all: false }
        );
        assert_eq!(
            classify_request(b"monitors all"),
            Request::MonitorsPlain { all: true }
        );
        assert_eq!(
            classify_request(b"plugin list -j"),
            Request::PluginList { json: true }
        );
        assert_eq!(
            classify_request(b"j/locked"),
            Request::Locked { json: true }
        );
        assert_eq!(classify_request(b"devices"), Request::DevicesPlain);
        assert_eq!(classify_request(b"j/workspaces"), Request::Workspaces);
        assert_eq!(classify_request(b"j/clients"), Request::Clients);
        assert_eq!(classify_request(b"j/activewindow"), Request::ActiveWindow);
        assert_eq!(
            classify_request(b"j/activeworkspace"),
            Request::ActiveWorkspace
        );
        assert_eq!(classify_request(b"j/layers"), Request::Layers);
        assert_eq!(classify_request(b"j/instances"), Request::Instances);
        assert_eq!(
            classify_request(b"j/version"),
            Request::Version { json: true }
        );
        assert_eq!(
            classify_request(b"version"),
            Request::Version { json: false }
        );
        assert_eq!(classify_request(b"j/version extra"), Request::Unknown);
        assert_eq!(classify_request(b"version extra"), Request::Unknown);
        assert_eq!(classify_request(b"j/version\n"), Request::Invalid);
        assert_eq!(classify_request(b"j/cursorpos"), Request::CursorPosJson);
        assert_eq!(classify_request(b"cursorpos"), Request::CursorPosPlain);
        assert_eq!(classify_request(b"j/devices"), Request::Devices);
        assert_eq!(
            classify_request(b"j/getoption general:gaps_out"),
            Request::GetOption("general:gaps_out".to_string())
        );
        assert_eq!(classify_request(b"j/getoption "), Request::Unknown);
        assert_eq!(classify_request(b"reload"), Request::Reload);
        assert_eq!(classify_request(b"configerrors"), Request::ConfigErrors);
        assert_eq!(classify_request(b"reload extra"), Request::Unknown);
        assert_eq!(classify_request(b"configerrors extra"), Request::Unknown);
        assert_eq!(
            classify_request(b"activewindow"),
            Request::ActiveWindowPlain
        );
        assert_eq!(classify_request(b"activeworkspace"), Request::Unknown);
        assert_eq!(
            classify_request(b"dispatch hl.dsp.focus({ workspace = \"1\" })"),
            Request::Dispatch("hl.dsp.focus({ workspace = \"1\" })".to_string())
        );
        assert_eq!(classify_request(b"j/unknown"), Request::Unknown);
        assert_eq!(classify_request(b"workspace 2"), Request::Unknown);
        assert_eq!(classify_request(b"j/status\n"), Request::Invalid);
        assert_eq!(classify_request(b"j/status\t"), Request::Invalid);
        assert_eq!(classify_request(b"cursorpos\n"), Request::Invalid);
        assert_eq!(classify_request(b"j/status\r"), Request::Invalid);
        assert_eq!(classify_request(b"j/status\0"), Request::Invalid);
        assert_eq!(classify_request(b""), Request::Invalid);
        assert_eq!(classify_request(&[0xff, 0xfe]), Request::Invalid);
        let oversized = vec![b'a'; MAX_REQUEST_BYTES + 1];
        assert_eq!(classify_request(&oversized), Request::Invalid);
        assert_eq!(
            parse_config_errors_response("ok\nconfig_error=-\nend\n"),
            Ok(None)
        );
        assert_eq!(
            parse_config_errors_response("ok\nconfig_error=lua_error\nend\n"),
            Ok(Some("config error: lua_error".to_string()))
        );
        for bad in [
            "",
            "ok\nend\n",
            "err x\n",
            "ok\nconfig_error=Bad\nend\n",
            "ok\nconfig_error=\nend\n",
            "ok\nconfig_error=lua_error\nconfig_error=locked\nend\n",
            "ok\nconfig_error=lua_error\n",
            "ok\nconfig_error=aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\nend\n",
        ] {
            assert!(
                parse_config_errors_response(bad).is_err(),
                "accepted {bad:?}"
            );
        }
    }

    const DOCK_FUNCTION: &str = "function()\n      local window = hl.get_window(\"address:0x1a2b\")\n      if window and window.floating then\n        hl.dispatch(hl.dsp.window.alter_zorder({ mode = \"top\", window = window }))\n      end\n    end";

    #[test]
    fn multiline_dispatch_request_is_forwarded_only_as_a_closed_function() {
        assert_eq!(
            classify_request(format!("dispatch {DOCK_FUNCTION}").as_bytes()),
            Request::Dispatch(DOCK_FUNCTION.to_string())
        );
        assert_eq!(
            classify_request(
                b"dispatch function()\n\tlocal w = hl.get_window(\"address:0x1\")\nend"
            ),
            Request::Dispatch(
                "function()\n\tlocal w = hl.get_window(\"address:0x1\")\nend".to_string()
            )
        );
        for bad in [
            "dispatch ",
            "dispatch function()\nend\r",
            "dispatch function()\u{7} end",
            "dispatch function()\0 end",
            "dispatch function() \u{1b} end",
            "dispatch \u{7}",
        ] {
            assert_eq!(
                classify_request(bad.as_bytes()),
                Request::Invalid,
                "{bad:?}"
            );
        }
        assert_eq!(
            classify_request(b"dispatch function() end"),
            Request::Dispatch("function() end".to_string())
        );
        assert_eq!(
            classify_request(b"dispatch hl.dsp.focus({ workspace = \"1\" })"),
            Request::Dispatch("hl.dsp.focus({ workspace = \"1\" })".to_string())
        );
        for strict in [
            "j/status\n",
            "j/status\t",
            "workspace 2\n",
            "getprop address:0x1 opacity\n",
        ] {
            assert_eq!(
                classify_request(strict.as_bytes()),
                Request::Invalid,
                "non-dispatch {strict:?}"
            );
        }
        assert_eq!(classify_request(&[0xff, 0xfe]), Request::Invalid);
        let oversized = format!("dispatch {}", "a".repeat(MAX_REQUEST_BYTES));
        assert_eq!(classify_request(oversized.as_bytes()), Request::Invalid);
    }

    #[test]
    fn closed_dispatch_function_source_is_validated_without_evaluation() {
        assert_eq!(valid_dispatch_function(DOCK_FUNCTION), Some(DOCK_FUNCTION));
        assert_eq!(
            valid_dispatch_function("  \n function() end \t"),
            Some("function() end")
        );
        for bad in [
            "",
            "hl.dsp.focus({ workspace = \"2\" })",
            "function() hl.dsp.window.center({}) ",
            "function() append",
            "function() endx",
            "function()\r\nend",
            "function()\u{7}end",
            "function() \u{e9} end",
            " end",
            "function()end();",
        ] {
            assert_eq!(valid_dispatch_function(bad), None, "accepted {bad:?}");
        }
        let long = format!("function() {} end", "a".repeat(MAX_DISPATCH_FUNCTION_BYTES));
        assert_eq!(valid_dispatch_function(&long), None);
        let at_bound = format!(
            "function() {}\nend",
            "a".repeat(MAX_DISPATCH_FUNCTION_BYTES - 15)
        );
        assert_eq!(at_bound.len(), MAX_DISPATCH_FUNCTION_BYTES);
        assert_eq!(valid_dispatch_function(&at_bound), Some(at_bound.as_str()));
    }

    #[test]
    fn parses_and_reports_authority_window_pin_truthfully() {
        let base = state_text(
            "s1",
            1,
            Some("1:10"),
            false,
            (0, 0, 320, 240),
            &[StateWin {
                key: "1:10",
                id: 10,
                ws: 1,
                focused: true,
                visible: true,
                app: "pikes.alpha",
                title: "alpha",
                floating: true,
                fullscreen: 0,
            }],
        );
        let unpinned = parse_ok(&base);
        assert!(!unpinned.windows[0].pinned);
        assert!(clients_json(&unpinned).contains("\"pinned\":false"));
        let pinned = parse_ok(&base.replace("window_pin=1:10,0", "window_pin=1:10,1"));
        assert!(pinned.windows[0].pinned);
        assert!(clients_json(&pinned).contains("\"pinned\":true"));
        assert!(active_window_json(&pinned).contains("\"pinned\":true"));
        assert!(
            parse_state_response(&base.replace("window_pin=1:10,0", "window_pin=1:10,2")).is_err()
        );
        assert!(
            parse_state_response(&base.replace("window_pin=1:10,0", "window_pin=1:11,1")).is_err()
        );
    }

    #[test]
    fn parses_window_opacity_and_formats_getprop_truthfully() {
        assert_eq!(format_opacity_milli(1000), "1");
        assert_eq!(format_opacity_milli(985), "0.985");
        assert_eq!(format_opacity_milli(960), "0.96");
        assert_eq!(format_opacity_milli(750), "0.75");
        assert_eq!(format_opacity_milli(500), "0.5");
        assert_eq!(format_opacity_milli(0), "0");
        let base = state_text(
            "s1",
            1,
            Some("1:10"),
            false,
            (0, 0, 320, 240),
            &[StateWin {
                key: "1:10",
                id: 0x1a,
                ws: 1,
                focused: true,
                visible: true,
                app: "foot",
                title: "foot",
                floating: false,
                fullscreen: 0,
            }],
        );
        let default = parse_ok(&base);
        assert_eq!(default.windows[0].opacity_active_milli, 1000);
        assert_eq!(default.windows[0].opacity_inactive_milli, 1000);
        assert_eq!(
            getprop_response(&default, "address:0x1a", GetPropKind::Opacity),
            Ok("1".to_string())
        );
        let with_opacity = parse_ok(&base.replace(
            "window_pin=1:10,0",
            "window_pin=1:10,0\nwindow_opacity=1:10,985,960,0",
        ));
        assert_eq!(
            getprop_response(&with_opacity, "address:1a", GetPropKind::Opacity),
            Ok("0.985".to_string())
        );
        assert_eq!(
            getprop_response(&with_opacity, "address:0x1a", GetPropKind::OpacityInactive),
            Ok("0.96".to_string())
        );
        for bad in [
            "window_opacity=1:10,1001,960,0",
            "window_opacity=1:10,985,960,2",
            "window_opacity=1:10,985,960",
            "window_opacity=1:11,985,960,0",
        ] {
            assert!(
                parse_state_response(&base.replace("window_pin=1:10,0", bad)).is_err(),
                "accepted {bad:?}"
            );
        }
        assert_eq!(
            getprop_response(&default, "class:foot", GetPropKind::Opacity),
            Err(ERR_UNSUPPORTED)
        );
        assert_eq!(
            getprop_response(&default, "address:0x1b", GetPropKind::Opacity),
            Err(ERR_UNSUPPORTED)
        );
        assert_eq!(
            classify_request(b"getprop address:0x1a opacity"),
            Request::GetProp {
                window: "address:0x1a".to_string(),
                prop: GetPropKind::Opacity
            }
        );
        assert_eq!(
            classify_request(b"getprop address:0x1a opacity_inactive"),
            Request::GetProp {
                window: "address:0x1a".to_string(),
                prop: GetPropKind::OpacityInactive
            }
        );
        for bad in [
            &b"getprop address:0x1a border"[..],
            &b"getprop class:foot opacity"[..],
            &b"getprop address:0x1a"[..],
            &b"getprop address:0x1a opacity extra"[..],
        ] {
            assert_eq!(classify_request(bad), Request::Unknown, "accepted {bad:?}");
        }
    }

    #[test]
    fn binds_request_classification_is_exact() {
        assert_eq!(classify_request(b"binds"), Request::Binds { json: false });
        assert_eq!(classify_request(b"j/binds"), Request::Binds { json: true });
        assert_eq!(classify_request(b"binds\n"), Request::Invalid);
        for bad in [
            &b"binds extra"[..],
            &b"j/binds extra"[..],
            &b"bind"[..],
            &b"j/bind"[..],
        ] {
            assert_eq!(classify_request(bad), Request::Unknown, "accepted {bad:?}");
        }
    }

    #[test]
    fn binds_response_parser_is_bounded_and_resolves_keys() {
        let parsed = parse_binds_response(
            "ok\nbind 64 17 0 - -\nbind 64 1019 8 - -\nbind 0 1021 0 - -\nbind 64 12 1 636f64653a3230 526573697a65\nend 4 4\n",
        )
        .expect("parse binds");
        assert_eq!(
            parsed,
            vec![
                BindEntry {
                    modifiers: 64,
                    keycode: 25,
                    options: 0,
                    key: "code:25".to_string(),
                    description: String::new(),
                },
                BindEntry {
                    modifiers: 64,
                    keycode: 0,
                    options: 8,
                    key: "mouse:272".to_string(),
                    description: String::new(),
                },
                BindEntry {
                    modifiers: 0,
                    keycode: 0,
                    options: 0,
                    key: "mouse_down".to_string(),
                    description: String::new(),
                },
                BindEntry {
                    modifiers: 64,
                    keycode: 20,
                    options: 1,
                    key: "code:20".to_string(),
                    description: "Resize".to_string(),
                },
            ]
        );
        assert_eq!(parse_binds_response("ok\nend 0 0\n"), Ok(Vec::new()));
        for bad in [
            "",
            "err\nend 0 0\n",
            "ok\n",
            "ok\nbind 64 17 0 - -\nend 0 0\n",
            "ok\nbind 64 17 0 - -\nend 1 2\n",
            "ok\nbind 64 17 0 - -\n",
            "ok\nbind 64 17 0 - -\nend 1 1\nextra\n",
            "ok\nbind 64 17 0 zz -\nend 1 1\n",
            "ok\nbind 64 17 0 20 -\nend 1 1\n",
            "ok\nbind 64 17 0 - 0a\nend 1 1\n",
            "ok\nbind 64 17 0 ff -\nend 1 1\n",
            "ok\nbind 64 4000 0 - -\nend 1 1\n",
            "ok\nbind 64 17 16 - -\nend 1 1\n",
            "ok\nbind 64 17 0 -\nend 1 1\n",
        ] {
            assert!(parse_binds_response(bad).is_err(), "accepted {bad:?}");
        }
        let mut oversized = String::from("ok\n");
        while oversized.len() <= 32 * 1024 {
            oversized.push_str("bind 64 17 0 - -\n");
        }
        assert!(parse_binds_response(&oversized).is_err());
        let mut many = String::from("ok\n");
        for _ in 0..1025 {
            many.push_str("bind 64 17 0 - -\n");
        }
        many.push_str("end 1025 1025\n");
        assert!(parse_binds_response(&many).is_err());
    }

    #[test]
    fn binds_plain_and_json_match_pinned_hyprland_shape() {
        let entries = [
            BindEntry {
                modifiers: 64,
                keycode: 25,
                options: 15,
                key: "W".to_string(),
                description: "Close".to_string(),
            },
            BindEntry {
                modifiers: 0,
                keycode: 0,
                options: 0,
                key: "TAB".to_string(),
                description: String::new(),
            },
        ];
        assert_eq!(
            binds_plain(&entries),
            "bind\n\tflags: 0\n\tmodmask: 64\n\tsubmap: \n\tkey: W\n\tkeycode: 25\n\tcatchall: 0\n\tdescription: Close\n\tdispatcher: __lua\n\targ: \nbind\n\tflags: 0\n\tmodmask: 0\n\tsubmap: \n\tkey: TAB\n\tkeycode: 0\n\tcatchall: 0\n\tdescription: \n\tdispatcher: __lua\n\targ: \n"
        );
        assert_eq!(
            binds_json(&entries),
            "[{\"locked\":true,\"mouse\":true,\"release\":false,\"repeat\":true,\"longPress\":false,\"non_consuming\":true,\"auto_consuming\":false,\"has_description\":true,\"modmask\":64,\"submap\":\"\",\"submap_universal\":\"\",\"key\":\"W\",\"keycode\":25,\"catch_all\":false,\"description\":\"Close\",\"allow_input_capture\":false,\"dispatcher\":\"__lua\",\"arg\":\"\"},{\"locked\":false,\"mouse\":false,\"release\":false,\"repeat\":false,\"longPress\":false,\"non_consuming\":false,\"auto_consuming\":false,\"has_description\":false,\"modmask\":0,\"submap\":\"\",\"submap_universal\":\"\",\"key\":\"TAB\",\"keycode\":0,\"catch_all\":false,\"description\":\"\",\"allow_input_capture\":false,\"dispatcher\":\"__lua\",\"arg\":\"\"}]"
        );
        let stock: Vec<BindEntry> = (0..252)
            .map(|index| BindEntry {
                modifiers: 64,
                keycode: 20 + (index % 60),
                options: index as u8 & 15,
                key: "code:20".to_string(),
                description: "Resize window".to_string(),
            })
            .collect();
        assert!(binds_json(&stock).len() < 256 * 1024);
        assert!(binds_plain(&stock).len() < 256 * 1024);
        let weird = [BindEntry {
            modifiers: 0,
            keycode: 15,
            options: 0,
            key: "a\"b".to_string(),
            description: "x\ny".to_string(),
        }];
        let plain = binds_plain(&weird);
        assert!(plain.contains("\tkey: a\"b\n\tkeycode: 15\n"));
        assert!(plain.contains("\tdescription: x y\n"));
        let json = binds_json(&weird);
        assert!(json.contains("\"key\":\"a\\\"b\""));
        assert!(json.contains("\"description\":\"x\\ny\""));
        assert_eq!(binds_plain(&[]), "");
        assert_eq!(binds_json(&[]), "[]");
    }

    #[test]
    fn window_selectors_follow_pinned_hyprland_semantics() {
        let mut focused = win(
            0x1a,
            "1:10",
            1,
            "chrome-example.com__default",
            "Portal Title",
            false,
            false,
        );
        focused.focused = true;
        focused.pid = 0;
        let mut floating = win(0x1b, "1:11", 1, "kitty", "Terminal", true, false);
        floating.pid = 77;
        floating.tags = vec!["terminal*".to_string(), "rule-float".to_string()];
        let mut other = win(
            0x1c,
            "2:20",
            2,
            "chrome-exampleXcom__default",
            "Other",
            false,
            false,
        );
        other.pid = 78;
        other.tags = vec!["portal".to_string()];
        let mut off_workspace = win(0x30, "2:30", 2, "off", "off", true, false);
        off_workspace.pid = 99;
        let snapshot = snap(
            "s1",
            1,
            Some("1:10"),
            vec![off_workspace, focused, floating, other],
        );
        assert_eq!(parse_window_ref("address:0x1a", &snapshot), Ok(0x1a));
        assert_eq!(parse_window_ref("address:1A", &snapshot), Ok(0x1a));
        assert_eq!(parse_window_ref("address:0X1a", &snapshot), Ok(0x1a));
        assert_eq!(
            parse_window_ref("address:0xdeadbeef", &snapshot),
            Err(ERR_UNSUPPORTED)
        );
        assert_eq!(
            parse_window_ref("address:0", &snapshot),
            Err(ERR_UNSUPPORTED)
        );
        assert_eq!(parse_window_ref("pid:0", &snapshot), Ok(0x1a));
        assert_eq!(parse_window_ref("pid:77", &snapshot), Ok(0x1b));
        assert_eq!(parse_window_ref("pid:78", &snapshot), Ok(0x1c));
        for bad in ["pid:077", "pid:7x", "pid:", "pid:+77", "pid:999"] {
            assert_eq!(
                parse_window_ref(bad, &snapshot),
                Err(ERR_UNSUPPORTED),
                "{bad:?}"
            );
        }
        assert_eq!(
            parse_window_ref("class:^chrome-example[.]com__.*$", &snapshot),
            Ok(0x1a)
        );
        assert_eq!(
            parse_window_ref("^chrome-example[.]com__.*$", &snapshot),
            Ok(0x1a)
        );
        let x_only = snap("s1", 1, None, vec![snapshot.windows[3].clone()]);
        assert_eq!(
            parse_window_ref("class:^chrome-example[.]com__.*$", &x_only),
            Err(ERR_UNSUPPORTED)
        );
        assert_eq!(parse_window_ref("class:kitty", &snapshot), Ok(0x1b));
        assert_eq!(
            parse_window_ref("class:kit", &snapshot),
            Err(ERR_UNSUPPORTED)
        );
        assert_eq!(parse_window_ref(" kitty ", &snapshot), Ok(0x1b));
        assert_eq!(parse_window_ref("title:Portal.*", &snapshot), Ok(0x1a));
        assert_eq!(
            parse_window_ref("title:Portal", &snapshot),
            Err(ERR_UNSUPPORTED)
        );
        assert_eq!(
            parse_window_ref("initialclass:^chrome-example[.]com__default$", &snapshot),
            Ok(0x1a)
        );
        assert_eq!(
            parse_window_ref("initialtitle:Portal.*", &snapshot),
            Ok(0x1a)
        );
        assert_eq!(parse_window_ref("tag:terminal.*", &snapshot), Ok(0x1b));
        assert_eq!(parse_window_ref("tag:rule-float", &snapshot), Ok(0x1b));
        assert_eq!(parse_window_ref("tag:portal", &snapshot), Ok(0x1c));
        assert_eq!(
            parse_window_ref("tag:absent", &snapshot),
            Err(ERR_UNSUPPORTED)
        );
        for bad in [
            "stableid:1a",
            "class:a{2}",
            "class:(",
            "class:\\w",
            "class:\u{7}",
            " ",
        ] {
            assert_eq!(
                parse_window_ref(bad, &snapshot),
                Err(ERR_UNSUPPORTED),
                "{bad:?}"
            );
        }
        let too_complex = format!("class:{}", "a".repeat(600));
        assert_eq!(
            parse_window_ref(&too_complex, &snapshot),
            Err(ERR_UNSUPPORTED)
        );
        let too_long = format!("class:{}", "a".repeat(1036));
        assert_eq!(parse_window_ref(&too_long, &snapshot), Err(ERR_UNSUPPORTED));
        assert_eq!(parse_window_ref("active", &snapshot), Ok(0x1a));
        assert_eq!(parse_window_ref(" active ", &snapshot), Ok(0x1a));
        assert_eq!(parse_window_ref("floating", &snapshot), Ok(0x1b));
        assert_eq!(parse_window_ref("tiled", &snapshot), Ok(0x1a));
        let mut no_focus_windows = snapshot.windows.clone();
        for window in &mut no_focus_windows {
            window.focused = false;
        }
        let no_focus = snap("s1", 1, None, no_focus_windows);
        for selector in ["active", "floating", "tiled"] {
            assert_eq!(
                parse_window_ref(selector, &no_focus),
                Err(ERR_UNSUPPORTED),
                "{selector:?}"
            );
        }
        let tiled_only = snap(
            "s1",
            1,
            Some("1:10"),
            vec![snapshot.windows[0].clone(), snapshot.windows[1].clone()],
        );
        assert_eq!(parse_window_ref("tiled", &tiled_only), Ok(0x1a));
        assert_eq!(
            parse_window_ref("floating", &tiled_only),
            Err(ERR_UNSUPPORTED)
        );
        let mut first = win(0x2a, "1:10", 1, "same", "same", false, false);
        first.focused = true;
        let second = win(0x1b, "1:11", 1, "same", "same", false, false);
        let ordered = snap("s1", 1, Some("1:10"), vec![first, second]);
        assert_eq!(parse_window_ref("class:same", &ordered), Ok(0x2a));
        assert_eq!(parse_window_ref("title:same", &ordered), Ok(0x2a));
        let action = parse_dispatch("hl.dsp.window.close({ window = \"pid:77\" })", &snapshot)
            .expect("close by pid");
        assert_eq!(
            action.authority_line().as_deref(),
            Some("omarchy-close-window 27")
        );
        let action = parse_dispatch("hl.dsp.focus({ window = \"tag:portal\" })", &snapshot)
            .expect("focus by tag");
        assert_eq!(
            action.authority_line().as_deref(),
            Some("omarchy-focus-window 28")
        );
    }

    #[test]
    fn exec_cmd_closed_placement_options_parse_canonical_wire() {
        let snapshot = parse_ok(&state_text("s1", 1, None, false, (0, 0, 320, 240), &[]));
        let cases = [
            (
                "hl.dsp.exec_cmd(\"true\")",
                format!("session-exec {}", hex_encode("true")),
            ),
            (
                "hl.dsp.exec_cmd(\"true\", {})",
                format!("session-exec {}", hex_encode("true")),
            ),
            (
                "hl.dsp.exec_cmd(\"true\", { float = true })",
                format!("session-exec {} placement float=1", hex_encode("true")),
            ),
            (
                "hl.dsp.exec_cmd(\"true\", { floating = false, no_initial_focus = true, size = { 1280, 800 }, workspace = \"special:qconsole silent\" })",
                format!(
                    "session-exec {} placement float=0,nofocus=1,size=1280x800,ws=special:71636f6e736f6c65:1",
                    hex_encode("true")
                ),
            ),
            (
                "hl.dsp.exec_cmd(\"true\", { workspace = \"2\", size = \"1920 1080\" })",
                format!(
                    "session-exec {} placement size=1920x1080,ws=slot:2:0",
                    hex_encode("true")
                ),
            ),
            (
                "hl.dsp.exec_cmd(\"true\", { workspace = \"10 silent\" })",
                format!(
                    "session-exec {} placement ws=slot:10:1",
                    hex_encode("true")
                ),
            ),
        ];
        for (expression, expected) in cases {
            let action = parse_dispatch(expression, &snapshot).expect(expression);
            assert_eq!(
                action.authority_line().as_deref(),
                Some(expected.as_str()),
                "{expression}"
            );
        }
        assert_eq!(
            parse_dispatch("hl.dsp.exec_cmd(\"omarchy-launch-shell\")", &snapshot),
            Ok(DispatchAction::LaunchShellLauncher)
        );
        let launcher = parse_dispatch(
            "hl.dsp.exec_cmd(\"omarchy-agent --pick\", { workspace = \"special:qconsole silent\" })",
            &snapshot,
        )
        .expect("qconsole agent dispatch");
        assert_eq!(
            launcher.authority_line().as_deref(),
            Some(
                format!(
                    "session-exec {} placement ws=special:71636f6e736f6c65:1",
                    hex_encode("omarchy-agent --pick")
                )
                .as_str()
            )
        );
        for bad in [
            "hl.dsp.exec_cmd(\"true\", { opacity = \"1 1\" })",
            "hl.dsp.exec_cmd(\"true\", { tag = \"+x\" })",
            "hl.dsp.exec_cmd(\"true\", { float = \"true\" })",
            "hl.dsp.exec_cmd(\"true\", { float = true, floating = false })",
            "hl.dsp.exec_cmd(\"true\", { float = true, float = false })",
            "hl.dsp.exec_cmd(\"true\", { no_initial_focus = 1 })",
            "hl.dsp.exec_cmd(\"true\", { size = { 0, 100 } })",
            "hl.dsp.exec_cmd(\"true\", { size = { 16385, 100 } })",
            "hl.dsp.exec_cmd(\"true\", { size = { 100 } })",
            "hl.dsp.exec_cmd(\"true\", { size = \"1920 1080 extra\" })",
            "hl.dsp.exec_cmd(\"true\", { size = \"1920  1080\" })",
            "hl.dsp.exec_cmd(\"true\", { workspace = \"0\" })",
            "hl.dsp.exec_cmd(\"true\", { workspace = \"11\" })",
            "hl.dsp.exec_cmd(\"true\", { workspace = \"special:\" })",
            "hl.dsp.exec_cmd(\"true\", { workspace = \"special:bad name\" })",
            "hl.dsp.exec_cmd(\"true\", { workspace = \"special:qconsole noisy\" })",
            "hl.dsp.exec_cmd(\"true\", { workspace = 2 })",
            "hl.dsp.exec_cmd(\"true\", { float = true, })",
            "hl.dsp.exec_cmd(\"true\", { float = true } extra)",
            "hl.dsp.exec_cmd(\"true\", { float = true }, { float = false })",
        ] {
            assert_eq!(
                parse_dispatch(bad, &snapshot),
                Err(ERR_UNSUPPORTED),
                "{bad:?}"
            );
        }
        assert_eq!(
            parse_dispatch("hl.dsp.exec_cmd(\"true\", { float = true)", &snapshot),
            Err(ERR_UNSUPPORTED)
        );
    }
}
