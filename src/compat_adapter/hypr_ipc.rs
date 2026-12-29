//! Pure Hyprland IPC compatibility protocol/state logic (std only).
//!
//! This module is compiled directly into the standalone `pikes-compat-hypr`
//! external adapter process via `#[path = "../compat_adapter/hypr_ipc.rs"]`.
//! It never links the `pikes` crate, spawns processes, touches the filesystem
//! or opens sockets; all I/O lives in the thin binary target.
//!
//! Closed compatibility subset
//! ---------------------------
//! Request socket (`j/status`, `j/monitors`, `j/workspaces`, `j/clients`,
//! `j/activewindow`, `j/activeworkspace`, `j/cursorpos`, `cursorpos`,
//! `dispatch <expr>`) is served from the last authority `omarchy-state`
//! snapshot. `j/activewindow` returns the focused client object or `{}`,
//! `j/activeworkspace` the active normal workspace entry, `j/cursorpos`
//! `{"x":<i32>,"y":<i32>}` and plain `cursorpos` the Hyprland `"x, y"`
//! form from authority-owned pointer coordinates. Only the following closed
//! dispatch expressions are accepted and each maps to exactly one typed
//! authority control command:
//! * `o.workspaces.focus(<slot>, "<monitor>")`
//! * `hl.dsp.focus({ workspace = "<N>" })`
//! * `hl.dsp.focus({ monitor = "<name>" })` (single output: matching name is ok)
//! * `hl.dsp.focus({ window = "address:<hex>" })` and
//!   `hl.dsp.focus({ window = hl.get_window("address:<hex>") })`
//! * `hl.dsp.focus({ direction = "l"|"r"|"u"|"d" })`
//! * `hl.dsp.window.set_prop({ prop = "no_anim", value = "1"|"unset",
//!   window = <window ref> })` (Pikes has no animations: ok no-op)
//! * `hl.dsp.window.move({ workspace = "<N>", follow = true|false,
//!   window = <window ref> })` (`follow` optional, default true)
//! * `hl.dsp.workspace.toggle_special("<name>")` (bounded name,
//!   1..=32 ASCII alphanumeric/`_`/`-`)
//! * `hl.dsp.window.move({ workspace = "special:<name>", follow = true|false,
//!   window = <window ref> })` (`follow` optional, default true)
//! * `hl.dsp.window.close({ window = <window ref> })`
//! * `hl.dsp.window.float({ action = "toggle"|"on"|"off",
//!   window = <window ref> })`
//! * `hl.dsp.window.fullscreen({ mode = "fullscreen",
//!   window = <window ref> })`
//!
//! `<window ref>` is `"address:<hex>"` (optional `0x`, 1..=16 hex digits) or
//! `hl.get_window("address:<hex>")`. Everything else is rejected explicitly:
//! relative/named workspaces (`special:<name>` is accepted only by the two
//! commands above; `hl.dsp.focus` still rejects it), `maximized`,
//! unknown/extra/duplicate fields, escapes, control characters, multiline Lua
//! functions, `hl.dsp.layout`,
//! `hl.dsp.global`, `hl.dsp.exec_cmd`, `alter_zorder`, `pin`, `tag`, `resize`,
//! `center`, `hl.config`, `hl.window_rule`, `eval`, raw shell/hyprctl strings
//! and arbitrary text. Strings have no escape syntax; backslashes are refused.
//!
//! Event socket (`<event>>>data\n`, no initial replay)
//! ------------------------------------------------
//! `diff_events` emits a deterministic, bounded sequence for changed fields.
//! Order: `configreloaded` (output/usable area), new workspaces
//! (`createworkspacev2`) before window/workspace events, active workspace
//! (`focusedmon` then `workspacev2`), active special workspace
//! (`activespecial>>name,monitor` then `activespecialv2>>name,id,monitor`;
//! empty name and id `0` when no special is shown), window closes, workspace
//! moves (`movewindowv2`), floating changes, title changes, new windows
//! (`openwindow`), focus (`activewindowv2`, empty data when focus becomes
//! none), focused-workspace fullscreen aggregate (`fullscreen`), and finally
//! removed workspaces (`destroyworkspacev2`) after closes/moves/switch.
//! Named special workspaces are reported with sequential synthetic negative
//! ids (`-1`, `-2`, ...) and their `special:<name>` workspace name in
//! `j/workspaces`, `j/clients` and `monitors[].specialWorkspace`.
//! A changed `session_id` (authority restart) emits only `closewindow` for
//! every previous window followed by `configreloaded`; old/new state semantics
//! are not mixed (clients re-query `j/*` after `configreloaded`). Titles and
//! classes are sanitized (control characters -> space; commas in classes ->
//! space) and bounded. The empty `activewindowv2>>` focus-clear event is
//! emitted for raw listeners; Quickshell 0.3.2 ignores its empty data for its
//! active-window model (known limitation, documented rather than fabricating a
//! nonzero ghost address).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

pub const STATUS_JSON: &str = "{\"configProvider\":\"lua\"}";
pub const MAX_STATE_RESPONSE_BYTES: usize = 64 * 1024;
pub const MAX_STATE_LINES: usize = 512;
pub const MAX_LINE_BYTES: usize = 4096;
pub const MAX_KEY_BYTES: usize = 64;
pub const MAX_LABEL_BYTES: usize = 256;
pub const MAX_WINDOWS: usize = 32;
pub const MAX_WORKSPACES: u32 = 32;
pub const MAX_WORKSPACE_WINDOWS: u32 = 4096;
pub const MAX_DIM: u32 = 16384;
pub const MAX_POINTER: u32 = 4096;
pub const MAX_TOKEN_BYTES: usize = 64;
pub const MAX_REQUEST_BYTES: usize = 4096;
pub const MAX_DISPATCH_BYTES: usize = 2048;
pub const MAX_DISPATCH_FIELDS: usize = 8;
pub const MAX_SPECIAL_WORKSPACES: usize = 8;
pub const MAX_SPECIAL_NAME_BYTES: usize = 32;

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
pub struct WorkspaceEntry {
    pub id: u32,
    pub active: bool,
    pub windows: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowEntry {
    pub key: String,
    pub id: u64,
    pub workspace: u32,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub focused: bool,
    pub visible: bool,
    pub app_id: String,
    pub title: String,
    pub floating: bool,
    pub fullscreen: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpecialWorkspace {
    pub workspace: u32,
    pub id: i32,
    pub name: String,
    pub windows: u32,
    pub active: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snapshot {
    pub session_id: String,
    pub output_name: String,
    pub output_width: u32,
    pub output_height: u32,
    pub output_scale: u32,
    pub wm: bool,
    pub workspace: u32,
    pub workspace_count: u32,
    pub workspaces: Vec<WorkspaceEntry>,
    pub specials: Vec<SpecialWorkspace>,
    pub focus: Option<String>,
    pub pointer_x: i32,
    pub pointer_y: i32,
    pub locked: bool,
    pub usable_area: (i32, i32, u32, u32),
    pub windows: Vec<WindowEntry>,
    pub windows_total: u32,
    pub truncated: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    Status,
    Monitors,
    Workspaces,
    Clients,
    ActiveWindow,
    ActiveWorkspace,
    CursorPosJson,
    CursorPosPlain,
    Dispatch(String),
    Unknown,
    Invalid,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DispatchAction {
    Noop,
    Workspace(u32),
    FocusDirection(Direction),
    FocusWindow(u64),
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
}

impl DispatchAction {
    /// Exact typed authority control line, or `None` for an ok no-op.
    pub fn authority_line(&self) -> Option<String> {
        match self {
            DispatchAction::Noop => None,
            DispatchAction::Workspace(n) => Some(format!("omarchy-workspace {n}")),
            DispatchAction::FocusDirection(direction) => {
                Some(format!("omarchy-focus-direction {}", direction.label()))
            }
            DispatchAction::FocusWindow(id) => Some(format!("omarchy-focus-window {id}")),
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
        }
    }
}

fn parse_u32_digits(value: &str, max: u32, what: &str) -> Result<u32, String> {
    if value.is_empty() || value.len() > 10 || !value.bytes().all(|b| b.is_ascii_digit()) {
        return Err(format!("invalid {what}"));
    }
    let parsed: u32 = value.parse().map_err(|_| format!("invalid {what}"))?;
    if parsed > max {
        return Err(format!("{what} out of range"));
    }
    Ok(parsed)
}

fn parse_i32_signed(value: &str, max: u32, what: &str) -> Result<i32, String> {
    let magnitude = parse_u32_digits(value.strip_prefix('-').unwrap_or(value), max, what)? as i32;
    let sign = if value.starts_with('-') { -1 } else { 1 };
    Ok(sign * magnitude)
}

fn parse_bool01(value: &str, what: &str) -> Result<bool, String> {
    match value {
        "0" => Ok(false),
        "1" => Ok(true),
        _ => Err(format!("invalid {what} flag")),
    }
}

fn validate_key(value: &str) -> Result<String, String> {
    if value.is_empty() || value.len() > MAX_KEY_BYTES {
        return Err("invalid surface key length".to_string());
    }
    let mut parts = value.split(':');
    let conn = parts.next().unwrap_or("");
    let surf = parts.next().unwrap_or("");
    if parts.next().is_some()
        || conn.is_empty()
        || surf.is_empty()
        || !conn.bytes().all(|b| b.is_ascii_digit())
        || !surf.bytes().all(|b| b.is_ascii_digit())
    {
        return Err("invalid surface key".to_string());
    }
    Ok(value.to_string())
}

fn valid_special_name(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= MAX_SPECIAL_NAME_BYTES
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

fn validate_token(value: &str, max: usize, what: &str) -> Result<String, String> {
    if value.is_empty()
        || value.len() > max
        || !value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b':'))
    {
        return Err(format!("invalid {what}"));
    }
    Ok(value.to_string())
}

fn hex_val(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn decode_hex_text(value: &str, max_bytes: usize) -> Result<String, String> {
    if !value.len().is_multiple_of(2) || value.len() > max_bytes.saturating_mul(2) {
        return Err("invalid hex text length".to_string());
    }
    let raw = value.as_bytes();
    let mut bytes = Vec::with_capacity(raw.len() / 2);
    let mut i = 0;
    while i < raw.len() {
        let hi = hex_val(raw[i]).ok_or_else(|| "invalid hex text".to_string())?;
        let lo = hex_val(raw[i + 1]).ok_or_else(|| "invalid hex text".to_string())?;
        bytes.push((hi << 4) | lo);
        i += 2;
    }
    let text = String::from_utf8(bytes).map_err(|_| "hex text is not utf-8".to_string())?;
    if text.chars().any(char::is_control) {
        return Err("hex text contains control characters".to_string());
    }
    Ok(text)
}

/// Parse the bounded `omarchy-state` response including output/session/window
/// metadata. Rejects oversized or malformed input; unknown bounded keys are
/// ignored for forward compatibility.
pub fn parse_state_response(response: &str) -> Result<Snapshot, String> {
    if response.len() > MAX_STATE_RESPONSE_BYTES {
        return Err("state response too large".to_string());
    }
    if !response.starts_with("ok\n") {
        return Err("missing ok header".to_string());
    }
    let mut version: Option<u32> = None;
    let mut session_id: Option<String> = None;
    let mut output_name: Option<String> = None;
    let mut output_width: Option<u32> = None;
    let mut output_height: Option<u32> = None;
    let mut output_scale: Option<u32> = None;
    let mut wm: Option<bool> = None;
    let mut workspace: Option<u32> = None;
    let mut workspace_count: Option<u32> = None;
    let mut workspaces: Vec<WorkspaceEntry> = Vec::new();
    let mut specials: Vec<SpecialWorkspace> = Vec::new();
    let mut focus: Option<Option<String>> = None;
    let mut pointer_x: Option<i32> = None;
    let mut pointer_y: Option<i32> = None;
    let mut locked: Option<bool> = None;
    let mut usable_area: Option<(i32, i32, u32, u32)> = None;
    let mut windows: Vec<WindowEntry> = Vec::new();
    let mut pending_meta: Option<(String, usize)> = None;
    let mut windows_total: Option<u32> = None;
    let mut windows_emitted: Option<u32> = None;
    let mut truncated: Option<bool> = None;
    let mut saw_end = false;
    let mut lines = 0usize;

    for line in response.lines().skip(1) {
        lines += 1;
        if lines > MAX_STATE_LINES {
            return Err("state response has too many lines".to_string());
        }
        if line.is_empty() {
            continue;
        }
        if saw_end {
            return Err("state response has data after end".to_string());
        }
        if line == "end" {
            if pending_meta.is_some() {
                return Err("window missing window_meta".to_string());
            }
            saw_end = true;
            continue;
        }
        if line.len() > MAX_LINE_BYTES {
            return Err("state line too long".to_string());
        }
        let Some((key, value)) = line.split_once('=') else {
            return Err("malformed state line".to_string());
        };
        if key.is_empty() || key.len() > 48 || value.len() > MAX_LINE_BYTES {
            return Err("malformed state key/value".to_string());
        }
        if key != "window_meta" && pending_meta.is_some() {
            return Err("window missing window_meta".to_string());
        }
        match key {
            "v" => version = Some(parse_u32_digits(value, 16, "version")?),
            "session_id" => {
                session_id = Some(validate_token(value, MAX_TOKEN_BYTES, "session_id")?)
            }
            "output_name" => {
                output_name = Some(validate_token(value, MAX_TOKEN_BYTES, "output_name")?)
            }
            "output_width" => {
                let width = parse_u32_digits(value, MAX_DIM, "output width")?;
                if width == 0 {
                    return Err("output width must be non-zero".to_string());
                }
                output_width = Some(width);
            }
            "output_height" => {
                let height = parse_u32_digits(value, MAX_DIM, "output height")?;
                if height == 0 {
                    return Err("output height must be non-zero".to_string());
                }
                output_height = Some(height);
            }
            "output_scale" => {
                let scale = parse_u32_digits(value, 16, "output scale")?;
                if scale == 0 {
                    return Err("output scale must be non-zero".to_string());
                }
                output_scale = Some(scale);
            }
            "wm" => wm = Some(parse_bool01(value, "wm")?),
            "workspace" => {
                let ws = parse_u32_digits(value, MAX_WORKSPACES, "workspace")?;
                if ws == 0 {
                    return Err("workspace must be non-zero".to_string());
                }
                workspace = Some(ws);
            }
            "workspace_count" => {
                let count = parse_u32_digits(value, MAX_WORKSPACES, "workspace_count")?;
                if count == 0 {
                    return Err("workspace_count must be non-zero".to_string());
                }
                workspace_count = Some(count);
            }
            "workspace_entry" => {
                if workspaces.len() >= MAX_WORKSPACES as usize {
                    return Err("too many workspace entries".to_string());
                }
                let fields: Vec<&str> = value.split(',').collect();
                if fields.len() != 3 {
                    return Err("malformed workspace_entry".to_string());
                }
                let id = parse_u32_digits(fields[0], MAX_WORKSPACES, "workspace id")?;
                if id == 0 {
                    return Err("workspace id must be non-zero".to_string());
                }
                let active = parse_bool01(fields[1], "workspace active")?;
                let windows =
                    parse_u32_digits(fields[2], MAX_WORKSPACE_WINDOWS, "workspace windows")?;
                workspaces.push(WorkspaceEntry {
                    id,
                    active,
                    windows,
                });
            }
            "special_entry" => {
                if specials.len() >= MAX_SPECIAL_WORKSPACES {
                    return Err("too many special workspaces".to_string());
                }
                let fields: Vec<&str> = value.split(',').collect();
                if fields.len() != 4 {
                    return Err("malformed special_entry".to_string());
                }
                let workspace = parse_u32_digits(fields[0], MAX_WORKSPACES, "special workspace")?;
                if !valid_special_name(fields[1]) {
                    return Err("invalid special workspace name".to_string());
                }
                let active = parse_bool01(fields[2], "special active")?;
                let windows =
                    parse_u32_digits(fields[3], MAX_WORKSPACE_WINDOWS, "special windows")?;
                let id = -(specials.len() as i32 + 1);
                specials.push(SpecialWorkspace {
                    workspace,
                    id,
                    name: format!("special:{}", fields[1]),
                    windows,
                    active,
                });
            }
            "focus_key" => {
                focus = Some(if value == "-" {
                    None
                } else {
                    Some(validate_key(value)?)
                });
            }
            "focus_app_hex" | "focus_title_hex" => {
                let _ = decode_hex_text(value, MAX_LABEL_BYTES)?;
            }
            "pointer_x" => pointer_x = Some(parse_i32_signed(value, MAX_POINTER, "pointer x")?),
            "pointer_y" => pointer_y = Some(parse_i32_signed(value, MAX_POINTER, "pointer y")?),
            "locked" => locked = Some(parse_bool01(value, "locked")?),
            "usable_area" => {
                let fields: Vec<&str> = value.split(',').collect();
                if fields.len() != 4 {
                    return Err("malformed usable_area".to_string());
                }
                let x = parse_u32_digits(fields[0], MAX_DIM, "usable x")? as i32;
                let y = parse_u32_digits(fields[1], MAX_DIM, "usable y")? as i32;
                let width = parse_u32_digits(fields[2], MAX_DIM, "usable width")?;
                let height = parse_u32_digits(fields[3], MAX_DIM, "usable height")?;
                usable_area = Some((x, y, width, height));
            }
            "window" => {
                if windows.len() >= MAX_WINDOWS {
                    return Err("too many window entries".to_string());
                }
                let fields: Vec<&str> = value.split(',').collect();
                if fields.len() != 10 {
                    return Err("malformed window entry".to_string());
                }
                let key = validate_key(fields[0])?;
                let ws = parse_u32_digits(fields[1], MAX_WORKSPACES, "window workspace")?;
                if ws == 0 {
                    return Err("window workspace must be non-zero".to_string());
                }
                let x = parse_u32_digits(fields[2], MAX_DIM, "window x")? as i32;
                let y = parse_u32_digits(fields[3], MAX_DIM, "window y")? as i32;
                let width = parse_u32_digits(fields[4], MAX_DIM, "window width")?;
                let height = parse_u32_digits(fields[5], MAX_DIM, "window height")?;
                let focused = parse_bool01(fields[6], "window focused")?;
                let visible = parse_bool01(fields[7], "window visible")?;
                let app_id = decode_hex_text(fields[8], MAX_LABEL_BYTES)?;
                let title = decode_hex_text(fields[9], MAX_LABEL_BYTES)?;
                windows.push(WindowEntry {
                    key,
                    id: 0,
                    workspace: ws,
                    x,
                    y,
                    width,
                    height,
                    focused,
                    visible,
                    app_id,
                    title,
                    floating: false,
                    fullscreen: false,
                });
                pending_meta = Some((fields[0].to_string(), windows.len() - 1));
            }
            "window_meta" => {
                let Some((pending_key, index)) = pending_meta.take() else {
                    return Err("window_meta without window".to_string());
                };
                let fields: Vec<&str> = value.split(',').collect();
                if fields.len() != 4 {
                    return Err("malformed window_meta".to_string());
                }
                if fields[0] != pending_key {
                    return Err("window_meta key mismatch".to_string());
                }
                if fields[1].is_empty()
                    || fields[1].len() > 20
                    || !fields[1].bytes().all(|b| b.is_ascii_digit())
                {
                    return Err("invalid window_meta id".to_string());
                }
                let id: u64 = fields[1]
                    .parse()
                    .map_err(|_| "invalid window_meta id".to_string())?;
                if id == 0 {
                    return Err("window_meta id must be non-zero".to_string());
                }
                if windows.iter().any(|window| window.id == id) {
                    return Err("duplicate window_meta id".to_string());
                }
                let window = &mut windows[index];
                window.id = id;
                window.floating = parse_bool01(fields[2], "window floating")?;
                window.fullscreen = parse_bool01(fields[3], "window fullscreen")?;
            }
            "windows_total" => {
                windows_total = Some(parse_u32_digits(
                    value,
                    MAX_WORKSPACE_WINDOWS,
                    "windows_total",
                )?)
            }
            "windows_emitted" => {
                windows_emitted = Some(parse_u32_digits(
                    value,
                    MAX_WINDOWS as u32,
                    "windows_emitted",
                )?)
            }
            "truncated" => truncated = Some(parse_bool01(value, "truncated")?),
            _ => {}
        }
    }
    if pending_meta.is_some() {
        return Err("window missing window_meta".to_string());
    }
    if !saw_end {
        return Err("missing end marker".to_string());
    }
    let version = version.ok_or_else(|| "missing version".to_string())?;
    if version != 1 {
        return Err("unsupported version".to_string());
    }
    let workspace_count = workspace_count.ok_or_else(|| "missing workspace_count".to_string())?;
    let workspace = workspace.ok_or_else(|| "missing workspace".to_string())?;
    if workspace > workspace_count {
        return Err("workspace out of range".to_string());
    }
    if workspaces.len() != workspace_count as usize {
        return Err("workspace_entry count mismatch".to_string());
    }
    let mut active_entries = 0usize;
    for (index, entry) in workspaces.iter().enumerate() {
        if entry.id != index as u32 + 1 {
            return Err("workspace ids must be contiguous from 1".to_string());
        }
        if entry.active {
            active_entries += 1;
        }
        if entry.active != (entry.id == workspace) {
            return Err("workspace active mismatch".to_string());
        }
    }
    if active_entries != 1 {
        return Err("exactly one active workspace required".to_string());
    }
    let mut active_special = 0usize;
    for (index, special) in specials.iter().enumerate() {
        if special.workspace != workspace_count + index as u32 + 1 {
            return Err("special workspace ids must follow normal workspaces".to_string());
        }
        if special.active {
            active_special += 1;
        }
    }
    if active_special > 1 {
        return Err("at most one active special workspace required".to_string());
    }
    for window in &windows {
        if window.workspace > workspace_count
            && !specials
                .iter()
                .any(|special| special.workspace == window.workspace)
        {
            return Err("window references unknown special workspace".to_string());
        }
    }
    let emitted = windows_emitted.ok_or_else(|| "missing windows_emitted".to_string())?;
    if emitted as usize != windows.len() {
        return Err("windows_emitted mismatch".to_string());
    }
    let windows_total = windows_total.ok_or_else(|| "missing windows_total".to_string())?;
    let truncated = truncated.ok_or_else(|| "missing truncated".to_string())?;
    Ok(Snapshot {
        session_id: session_id.ok_or_else(|| "missing session_id".to_string())?,
        output_name: output_name.ok_or_else(|| "missing output_name".to_string())?,
        output_width: output_width.ok_or_else(|| "missing output_width".to_string())?,
        output_height: output_height.ok_or_else(|| "missing output_height".to_string())?,
        output_scale: output_scale.ok_or_else(|| "missing output_scale".to_string())?,
        wm: wm.ok_or_else(|| "missing wm".to_string())?,
        workspace,
        workspace_count,
        workspaces,
        specials,
        focus: focus.ok_or_else(|| "missing focus_key".to_string())?,
        pointer_x: pointer_x.ok_or_else(|| "missing pointer_x".to_string())?,
        pointer_y: pointer_y.ok_or_else(|| "missing pointer_y".to_string())?,
        locked: locked.ok_or_else(|| "missing locked".to_string())?,
        usable_area: usable_area.ok_or_else(|| "missing usable_area".to_string())?,
        windows,
        windows_total,
        truncated,
    })
}

fn push_json_string(out: &mut String, value: &str) {
    out.push('"');
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => {
                use std::fmt::Write as _;
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

fn clamp_reserved(value: i64, max: i64) -> i64 {
    value.clamp(0, max)
}

fn synthetic_physical_mm(pixels: u32) -> u64 {
    // Synthetic 96 DPI physical size in millimetres (rounded, always nonzero).
    (u64::from(pixels) * 127 + 240) / 480
}

/// `j/status` response (Quickshell treats `configProvider=lua` as Lua mode).
pub fn status_json() -> String {
    STATUS_JSON.to_string()
}

/// `j/monitors` response for the single software headless output.
pub fn monitors_json(snapshot: &Snapshot) -> String {
    let width = i64::from(snapshot.output_width);
    let height = i64::from(snapshot.output_height);
    let (ux, uy, uw, uh) = snapshot.usable_area;
    let left = clamp_reserved(i64::from(ux), width);
    let top = clamp_reserved(i64::from(uy), height);
    let right = clamp_reserved(width - (i64::from(ux) + i64::from(uw)), width);
    let bottom = clamp_reserved(height - (i64::from(uy) + i64::from(uh)), height);
    let physical_width = synthetic_physical_mm(snapshot.output_width).max(1);
    let physical_height = synthetic_physical_mm(snapshot.output_height).max(1);
    let mut out = String::new();
    out.push_str("[{\"id\":0,\"name\":");
    push_json_string(&mut out, &snapshot.output_name);
    out.push_str(",\"description\":\"Pikes Software Headless\",\"make\":\"Pikes\",\"model\":\"Software Headless\",\"serial\":\"\"");
    out.push_str(",\"x\":0,\"y\":0");
    let _ = write!(
        out,
        ",\"width\":{},\"height\":{},\"physicalWidth\":{},\"physicalHeight\":{}",
        snapshot.output_width, snapshot.output_height, physical_width, physical_height
    );
    let _ = write!(
        out,
        ",\"refreshRate\":60.0,\"scale\":{}.0,\"transform\":0,\"focused\":true,\"disabled\":false,\"mirrorOf\":\"none\"",
        snapshot.output_scale
    );
    let _ = write!(
        out,
        ",\"activeWorkspace\":{{\"id\":{},\"name\":\"{}\"}}",
        snapshot.workspace, snapshot.workspace
    );
    out.push_str(",\"specialWorkspace\":");
    match snapshot.specials.iter().find(|special| special.active) {
        Some(special) => {
            let _ = write!(out, "{{\"id\":{},\"name\":", special.id);
            push_json_string(&mut out, &special.name);
            out.push('}');
        }
        None => out.push_str("{\"id\":0,\"name\":\"\"}"),
    }
    let _ = write!(out, ",\"reserved\":[{left},{top},{right},{bottom}]");
    let _ = write!(
        out,
        ",\"availableModes\":[\"{}x{}@60.00Hz\"],\"dpmsStatus\":true,\"vrr\":false}}]",
        snapshot.output_width, snapshot.output_height
    );
    out
}

fn workspace_ids(snapshot: &Snapshot) -> BTreeSet<u32> {
    let mut ids = BTreeSet::new();
    ids.insert(snapshot.workspace);
    for entry in &snapshot.workspaces {
        if entry.windows > 0 {
            ids.insert(entry.id);
        }
    }
    ids
}

fn workspace_id(snapshot: &Snapshot, workspace: u32) -> i32 {
    snapshot
        .specials
        .iter()
        .find(|special| special.workspace == workspace)
        .map_or(workspace as i32, |special| special.id)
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
    let windows = snapshot
        .workspaces
        .iter()
        .find(|entry| entry.id == id)
        .map_or(0, |entry| entry.windows);
    let fullscreen = snapshot
        .windows
        .iter()
        .any(|window| window.workspace == id && window.fullscreen);
    (windows, fullscreen)
}

fn push_workspace_entry(out: &mut String, snapshot: &Snapshot, entry: (i32, u32, u32, bool)) {
    let (id, workspace, windows, hasfullscreen) = entry;
    let _ = write!(out, "{{\"id\":{id},\"name\":");
    push_workspace_name_json(out, snapshot, workspace);
    out.push_str(",\"monitor\":");
    push_json_string(out, &snapshot.output_name);
    let _ = write!(
        out,
        ",\"monitorID\":0,\"windows\":{windows},\"hasfullscreen\":{hasfullscreen},\"tiledLayout\":\"dwindle\"}}"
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

fn sorted_windows(snapshot: &Snapshot) -> Vec<&WindowEntry> {
    let mut windows: Vec<&WindowEntry> = snapshot.windows.iter().collect();
    windows.sort_by_key(|window| (window.workspace, window.id, window.key.clone()));
    windows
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
    out.push_str(",\"pid\":0,\"workspace\":");
    let ws_id = workspace_id(snapshot, window.workspace);
    let _ = write!(out, "{{\"id\":{ws_id},\"name\":");
    push_workspace_name_json(out, snapshot, window.workspace);
    out.push('}');
    let _ = write!(
        out,
        ",\"monitor\":0,\"at\":[{},{}],\"size\":[{},{}],\"floating\":{},\"fullscreen\":{},\"fullscreenClient\":{},\"pinned\":false,\"tags\":[],\"hidden\":false,\"mapped\":true,\"focusHistoryID\":{focus_history_id},\"stableId\":\"{}\"",
            window.x,
            window.y,
            window.width,
            window.height,
            window.floating,
            if window.fullscreen { 2 } else { 0 },
            if window.fullscreen { 2 } else { 0 },
            window.id
    );
    out.push('}');
}

/// `j/clients` response for current WM windows with synthetic stable addresses.
pub fn clients_json(snapshot: &Snapshot) -> String {
    let mut out = String::from("[");
    let mut history = 0u32;
    for (index, window) in sorted_windows(snapshot).into_iter().enumerate() {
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

/// `j/activewindow` response: focused client object, or `{}` when none.
pub fn active_window_json(snapshot: &Snapshot) -> String {
    let key = snapshot.focus.as_deref();
    let window = key.and_then(|key| snapshot.windows.iter().find(|window| window.key == key));
    let Some(window) = window else {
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

/// Plain `cursorpos` response in Hyprland's `"x, y"` form.
pub fn cursorpos_plain(snapshot: &Snapshot) -> String {
    format!("{}, {}", snapshot.pointer_x, snapshot.pointer_y)
}

fn sanitize_event_text(value: &str, for_class: bool) -> String {
    let mut out = String::new();
    for ch in value.chars() {
        let mapped = if ch.is_control() || (for_class && ch == ',') {
            ' '
        } else {
            ch
        };
        let mut buf = [0u8; 4];
        let encoded = mapped.encode_utf8(&mut buf);
        if out.len() + encoded.len() > MAX_LABEL_BYTES {
            break;
        }
        out.push(mapped);
    }
    out
}

fn active_workspace_fullscreen(snapshot: &Snapshot) -> bool {
    let workspace = snapshot
        .specials
        .iter()
        .find(|special| special.active)
        .map(|special| special.workspace)
        .unwrap_or(snapshot.workspace);
    snapshot
        .windows
        .iter()
        .any(|window| window.workspace == workspace && window.fullscreen)
}

fn focus_window_id(snapshot: &Snapshot) -> Option<u64> {
    let key = snapshot.focus.as_deref()?;
    snapshot
        .windows
        .iter()
        .find(|window| window.key == key)
        .map(|window| window.id)
}

fn window_map(snapshot: &Snapshot) -> BTreeMap<u64, &WindowEntry> {
    snapshot
        .windows
        .iter()
        .map(|window| (window.id, window))
        .collect()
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
    if previous.workspace != next.workspace {
        events.push(format!(
            "focusedmon>>{},{}",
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
        let (name, id) = match next_special {
            Some(special) => (special.name.as_str(), special.id),
            None => ("", 0),
        };
        events.push(format!("activespecial>>{name},{}", next.output_name));
        events.push(format!("activespecialv2>>{name},{id},{}", next.output_name));
    }
    let previous_windows = window_map(previous);
    let next_windows = window_map(next);
    for id in previous_windows.keys() {
        if !next_windows.contains_key(id) {
            events.push(format!("closewindow>>0x{id:x}"));
        }
    }
    for (id, window) in &next_windows {
        if let Some(old) = previous_windows.get(id) {
            if old.workspace != window.workspace {
                let ws_id = workspace_id(next, window.workspace);
                let mut event = format!("movewindowv2>>0x{id:x},{ws_id},");
                push_workspace_name_plain(&mut event, next, window.workspace);
                events.push(event);
            }
        }
    }
    for (id, window) in &next_windows {
        if let Some(old) = previous_windows.get(id) {
            if old.floating != window.floating {
                events.push(format!(
                    "changefloatingmode>>0x{id:x},{}",
                    u8::from(window.floating)
                ));
            }
        }
    }
    for (id, window) in &next_windows {
        if let Some(old) = previous_windows.get(id) {
            if old.title != window.title {
                events.push(format!(
                    "windowtitlev2>>0x{id:x},{}",
                    sanitize_event_text(&window.title, false)
                ));
            }
        }
    }
    for (id, window) in &next_windows {
        if !previous_windows.contains_key(id) {
            let mut event = format!("openwindow>>0x{id:x},");
            push_workspace_name_plain(&mut event, next, window.workspace);
            let _ = write!(
                event,
                ",{},{}",
                sanitize_event_text(&window.app_id, true),
                sanitize_event_text(&window.title, false)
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
pub fn classify_request(bytes: &[u8]) -> Request {
    if bytes.len() > MAX_REQUEST_BYTES {
        return Request::Invalid;
    }
    let Ok(text) = std::str::from_utf8(bytes) else {
        return Request::Invalid;
    };
    if text.is_empty() || text.chars().any(char::is_control) {
        return Request::Invalid;
    }
    match text {
        "j/status" => Request::Status,
        "j/monitors" => Request::Monitors,
        "j/workspaces" => Request::Workspaces,
        "j/clients" => Request::Clients,
        "j/activewindow" => Request::ActiveWindow,
        "j/activeworkspace" => Request::ActiveWorkspace,
        "j/cursorpos" => Request::CursorPosJson,
        "cursorpos" => Request::CursorPosPlain,
        _ => match text.strip_prefix("dispatch ") {
            Some(expression) => Request::Dispatch(expression.to_string()),
            None => Request::Unknown,
        },
    }
}

#[derive(Debug)]
enum FieldValue {
    Str(String),
    Bool(bool),
    WindowCall(String),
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
        if self.starts_with("true") || self.starts_with("false") {
            return Ok(FieldValue::Bool(self.parse_keyword_bool()?));
        }
        Err(ERR_UNSUPPORTED)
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

fn parse_window_ref(value: &str, snapshot: &Snapshot) -> Result<u64, &'static str> {
    let raw = value.strip_prefix("address:").ok_or(ERR_UNSUPPORTED)?;
    let hex = raw
        .strip_prefix("0x")
        .or_else(|| raw.strip_prefix("0X"))
        .unwrap_or(raw);
    if hex.is_empty() || hex.len() > 16 || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(ERR_UNSUPPORTED);
    }
    let id = u64::from_str_radix(hex, 16).map_err(|_| ERR_UNSUPPORTED)?;
    if id == 0 || !snapshot.windows.iter().any(|window| window.id == id) {
        return Err(ERR_UNSUPPORTED);
    }
    Ok(id)
}

fn expect_str(value: &FieldValue) -> Result<&str, &'static str> {
    match value {
        FieldValue::Str(text) => Ok(text),
        _ => Err(ERR_UNSUPPORTED),
    }
}

fn expect_bool(value: &FieldValue) -> Result<bool, &'static str> {
    match value {
        FieldValue::Bool(flag) => Ok(*flag),
        _ => Err(ERR_UNSUPPORTED),
    }
}

fn parse_window_field(value: &FieldValue, snapshot: &Snapshot) -> Result<u64, &'static str> {
    match value {
        FieldValue::Str(selector) | FieldValue::WindowCall(selector) => {
            parse_window_ref(selector, snapshot)
        }
        FieldValue::Bool(_) => Err(ERR_UNSUPPORTED),
    }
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
    let mut parser = ExprParser::new(trimmed.as_bytes());
    if parser.starts_with("o.workspaces.focus") {
        parser.expect("o.workspaces.focus")?;
        parser.skip_spaces();
        parser.expect("(")?;
        parser.skip_spaces();
        let start = parser.pos;
        while parser.peek().is_some_and(|byte| byte.is_ascii_digit()) {
            parser.pos += 1;
        }
        let slot_text =
            std::str::from_utf8(&parser.bytes[start..parser.pos]).map_err(|_| ERR_UNSUPPORTED)?;
        let slot = parse_workspace_arg(slot_text, snapshot)?;
        parser.skip_spaces();
        parser.expect(",")?;
        parser.skip_spaces();
        let monitor = parser.parse_string()?;
        parser.skip_spaces();
        parser.expect(")")?;
        parser.finish()?;
        if monitor != snapshot.output_name {
            return Err(ERR_UNSUPPORTED);
        }
        return Ok(DispatchAction::Workspace(slot));
    }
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
    if path.as_slice() == ["workspace", "toggle_special"] {
        parser.skip_spaces();
        let name = parser.parse_string()?;
        parser.skip_spaces();
        parser.expect(")")?;
        parser.finish()?;
        if !valid_special_name(&name) {
            return Err(ERR_UNSUPPORTED);
        }
        return Ok(DispatchAction::ToggleSpecial(name));
    }
    let fields = parser.parse_fields()?;
    parser.skip_spaces();
    parser.expect(")")?;
    parser.finish()?;
    match path.as_slice() {
        ["focus"] => {
            if fields.len() != 1 {
                return Err(ERR_UNSUPPORTED);
            }
            let (key, value) = fields.iter().next().ok_or(ERR_UNSUPPORTED)?;
            match key.as_str() {
                "workspace" => Ok(DispatchAction::Workspace(parse_workspace_arg(
                    expect_str(value)?,
                    snapshot,
                )?)),
                "monitor" => {
                    if expect_str(value)? == snapshot.output_name {
                        Ok(DispatchAction::Noop)
                    } else {
                        Err(ERR_UNSUPPORTED)
                    }
                }
                "direction" => match expect_str(value)? {
                    "l" => Ok(DispatchAction::FocusDirection(Direction::Left)),
                    "r" => Ok(DispatchAction::FocusDirection(Direction::Right)),
                    "u" => Ok(DispatchAction::FocusDirection(Direction::Up)),
                    "d" => Ok(DispatchAction::FocusDirection(Direction::Down)),
                    _ => Err(ERR_UNSUPPORTED),
                },
                "window" => Ok(DispatchAction::FocusWindow(parse_window_field(
                    value, snapshot,
                )?)),
                _ => Err(ERR_UNSUPPORTED),
            }
        }
        ["window", "set_prop"] => {
            if fields.len() != 3
                || !fields.contains_key("prop")
                || !fields.contains_key("value")
                || !fields.contains_key("window")
            {
                return Err(ERR_UNSUPPORTED);
            }
            if expect_str(&fields["prop"])? != "no_anim" {
                return Err(ERR_UNSUPPORTED);
            }
            match expect_str(&fields["value"])? {
                "1" | "unset" => {}
                _ => return Err(ERR_UNSUPPORTED),
            }
            let _ = parse_window_field(&fields["window"], snapshot)?;
            Ok(DispatchAction::Noop)
        }
        ["window", "move"] => {
            if fields.len() < 2
                || fields.len() > 3
                || !fields.contains_key("workspace")
                || !fields.contains_key("window")
                || fields
                    .keys()
                    .any(|key| !matches!(key.as_str(), "workspace" | "window" | "follow"))
            {
                return Err(ERR_UNSUPPORTED);
            }
            let workspace_arg = expect_str(&fields["workspace"])?;
            let follow = match fields.get("follow") {
                Some(value) => expect_bool(value)?,
                None => true,
            };
            let window = parse_window_field(&fields["window"], snapshot)?;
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
            let workspace = parse_workspace_arg(workspace_arg, snapshot)?;
            Ok(DispatchAction::MoveWindow {
                window,
                workspace,
                follow,
            })
        }
        ["window", "close"] => {
            if fields.len() != 1 || !fields.contains_key("window") {
                return Err(ERR_UNSUPPORTED);
            }
            Ok(DispatchAction::CloseWindow(parse_window_field(
                &fields["window"],
                snapshot,
            )?))
        }
        ["window", "float"] => {
            if fields.len() != 2 || !fields.contains_key("action") || !fields.contains_key("window")
            {
                return Err(ERR_UNSUPPORTED);
            }
            let action = expect_str(&fields["action"])?;
            let window = parse_window_field(&fields["window"], snapshot)?;
            let floating = snapshot
                .windows
                .iter()
                .find(|entry| entry.id == window)
                .map(|entry| entry.floating)
                .ok_or(ERR_UNSUPPORTED)?;
            match action {
                "toggle" => Ok(DispatchAction::ToggleFloat(window)),
                "on" if floating => Ok(DispatchAction::Noop),
                "off" if !floating => Ok(DispatchAction::Noop),
                "on" | "off" => Ok(DispatchAction::ToggleFloat(window)),
                _ => Err(ERR_UNSUPPORTED),
            }
        }
        ["window", "fullscreen"] => {
            if fields.len() != 2 || !fields.contains_key("mode") || !fields.contains_key("window") {
                return Err(ERR_UNSUPPORTED);
            }
            if expect_str(&fields["mode"])? != "fullscreen" {
                return Err(ERR_UNSUPPORTED);
            }
            Ok(DispatchAction::ToggleFullscreen(parse_window_field(
                &fields["window"],
                snapshot,
            )?))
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
        fullscreen: bool,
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
        out.push_str("output_name=HEADLESS-1\n");
        out.push_str("output_width=320\noutput_height=240\noutput_scale=1\n");
        out.push_str("wm=1\n");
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
            "locked={}\nlock_phase={}\n",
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
                "window_meta={},{},{},{}\n",
                window.key,
                window.id,
                u8::from(window.floating),
                u8::from(window.fullscreen)
            ));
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
            fullscreen,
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
            });
        }
        Snapshot {
            session_id: session.to_string(),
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
            usable_area: (0, 0, 320, 240),
            windows,
            windows_total: 0,
            truncated: false,
        }
    }

    fn parse_ok(text: &str) -> Snapshot {
        parse_state_response(text).expect("parse state")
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
                    fullscreen: false,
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
                    fullscreen: true,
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
        assert!(snapshot.windows[1].fullscreen);
        assert_eq!(snapshot.workspaces[0].windows, 1);
        assert_eq!(snapshot.workspaces[1].windows, 1);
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
                fullscreen: false,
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
        assert_eq!(status_json(), "{\"configProvider\":\"lua\"}");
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
        let monitors = monitors_json(&snapshot);
        assert!(monitors.starts_with("[{\"id\":0,\"name\":\"HEADLESS-1\""));
        assert!(monitors.contains("\"description\":\"Pikes Software Headless\""));
        assert!(monitors.contains("\"width\":320,\"height\":240"));
        assert!(monitors.contains("\"physicalWidth\":85,\"physicalHeight\":64"));
        assert!(monitors.contains("\"refreshRate\":60.0,\"scale\":1.0"));
        assert!(monitors.contains("\"focused\":true,\"disabled\":false"));
        assert!(monitors.contains("\"activeWorkspace\":{\"id\":1,\"name\":\"1\"}"));
        assert!(monitors.contains("\"specialWorkspace\":{\"id\":0,\"name\":\"\"}"));
        assert!(monitors.contains("\"reserved\":[0,0,0,0]"));
        assert!(monitors.contains("\"availableModes\":[\"320x240@60.00Hz\"]"));
        assert!(!monitors.contains("\"address\""));
        snapshot.usable_area = (0, 24, 320, 216);
        let monitors = monitors_json(&snapshot);
        assert!(monitors.contains("\"reserved\":[0,24,0,0]"));

        let workspaces = workspaces_json(&snapshot);
        assert_eq!(
            workspaces,
            "[{\"id\":1,\"name\":\"1\",\"monitor\":\"HEADLESS-1\",\"monitorID\":0,\"windows\":2,\"hasfullscreen\":true,\"tiledLayout\":\"dwindle\"},{\"id\":3,\"name\":\"3\",\"monitor\":\"HEADLESS-1\",\"monitorID\":0,\"windows\":1,\"hasfullscreen\":false,\"tiledLayout\":\"dwindle\"}]"
        );
        assert!(!workspaces.contains("address"));

        snapshot.workspace = 1;
        let clients = clients_json(&snapshot);
        assert!(clients.starts_with("[{\"address\":\"0x1\""));
        assert!(clients.contains("\"title\":\"alpha-title\""));
        assert!(clients.contains("\"class\":\"pikes.alpha\",\"initialClass\":\"pikes.alpha\""));
        assert!(clients.contains("\"workspace\":{\"id\":1,\"name\":\"1\"}"));
        assert!(clients.contains("\"at\":[0,0],\"size\":[160,240]"));
        assert!(clients.contains("\"floating\":false,\"fullscreen\":0,\"fullscreenClient\":0"));
        assert!(clients.contains("\"focusHistoryID\":1"));
        assert!(clients.contains("\"stableId\":\"1\""));
        assert!(clients.contains("\"address\":\"0x2\""));
        assert!(clients.contains("beta\\\"title\\\\x"));
        assert!(clients.contains("\"fullscreen\":2,\"fullscreenClient\":2"));
        assert!(clients.contains("\"focusHistoryID\":0"));
        assert!(clients.contains("\"stableId\":\"2\""));
        assert!(clients.contains("\"address\":\"0x3\""));
        assert!(clients.contains("\"workspace\":{\"id\":3,\"name\":\"3\"}"));
        // Sorted by workspace then window id, deterministic focus history ids.
        let pos1 = clients.find("\"address\":\"0x1\"").unwrap();
        let pos2 = clients.find("\"address\":\"0x2\"").unwrap();
        let pos3 = clients.find("\"address\":\"0x3\"").unwrap();
        assert!(pos1 < pos2 && pos2 < pos3);

        // activewindow is the exact focused client object, or `{}`.
        let active = active_window_json(&snapshot);
        assert!(active.starts_with("{\"address\":\"0x2\""));
        assert!(active.contains("\"focusHistoryID\":0"));
        assert_eq!(active_window_json(&snap("s1", 1, None, Vec::new())), "{}");

        // activeworkspace is the active workspace entry matching j/workspaces.
        assert_eq!(
            active_workspace_json(&snapshot),
            "{\"id\":1,\"name\":\"1\",\"monitor\":\"HEADLESS-1\",\"monitorID\":0,\"windows\":2,\"hasfullscreen\":true,\"tiledLayout\":\"dwindle\"}"
        );
        snapshot.workspace = 3;
        assert_eq!(
            active_workspace_json(&snapshot),
            "{\"id\":3,\"name\":\"3\",\"monitor\":\"HEADLESS-1\",\"monitorID\":0,\"windows\":1,\"hasfullscreen\":false,\"tiledLayout\":\"dwindle\"}"
        );

        // cursorpos JSON and plain forms carry signed authority coordinates.
        snapshot.pointer_x = -12;
        snapshot.pointer_y = 84;
        assert_eq!(cursorpos_json(&snapshot), "{\"x\":-12,\"y\":84}");
        assert_eq!(cursorpos_plain(&snapshot), "-12, 84");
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
        full.fullscreen = true;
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
                "workspacev2>>2,2".to_string(),
                "destroyworkspacev2>>1,1".to_string(),
            ]
        );
        assert_eq!(
            diff_events(&ws2, &ws1),
            vec![
                "createworkspacev2>>1,1".to_string(),
                "focusedmon>>HEADLESS-1,1".to_string(),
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
                "hl.dsp.window.close({ window = \"address:0x1a\" })",
                Some("omarchy-close-window 26"),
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
    fn dispatch_rejects_open_ended_expressions_and_bad_input() {
        let snapshot = snap(
            "s1",
            1,
            Some("1:10"),
            vec![win(0x1a, "1:10", 1, "a", "b", false, false)],
        );
        let rejected = [
            "",
            "workspace 2",
            "hyprctl dispatch workspace 2",
            "hl.dsp.focus({ workspace = \"m+1\" })",
            "hl.dsp.focus({ workspace = \"r-1\" })",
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
            "hl.dsp.exec_cmd(\"rm -rf /\")",
            "hl.dsp.layout(\"dwindle\")",
            "hl.dsp.global(\"fullscreen\")",
            "hl.dsp.window.alter_zorder({ window = \"address:0x1a\" })",
            "hl.dsp.window.pin({ window = \"address:0x1a\" })",
            "hl.dsp.window.tag({ window = \"address:0x1a\" })",
            "hl.dsp.window.resize({ window = \"address:0x1a\", x = 1 })",
            "hl.dsp.window.center({ window = \"address:0x1a\" })",
            "hl.config({ general = {} })",
            "hl.window_rule({})",
            "eval hl.config({})",
            "hl.dsp.window.move({ workspace = \"special:\", window = \"address:0x1a\" })",
            "hl.dsp.window.move({ workspace = \"special:bad name\", window = \"address:0x1a\" })",
            "hl.dsp.window.move({ workspace = \"2\", follow = \"false\", window = \"address:0x1a\" })",
            "hl.dsp.window.move({ workspace = \"2\", follow = false, window = \"address:0x1a\", monitor = \"HEADLESS-1\" })",
            "hl.dsp.window.move({ workspace = \"2\", workspace = \"3\", window = \"address:0x1a\" })",
            "hl.dsp.window.close({ window = \"address:0x1a\", extra = true })",
            "hl.dsp.window.close({})",
            "hl.dsp.window.float({ window = \"address:0x1a\" })",
            "hl.dsp.window.float({ action = \"on\", window = \"address:0x1a\", extra = true })",
            "hl.dsp.window.fullscreen({ mode = \"maximized\", window = \"address:0x1a\" })",
            "hl.dsp.window.fullscreen({ window = \"address:0x1a\" })",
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
            "hl.dsp.focus({ workspace = \"1\"",
        ];
        for expression in rejected {
            assert!(
                parse_dispatch(expression, &snapshot).is_err(),
                "expression must be rejected: {expression:?}"
            );
        }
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
                fullscreen: false,
            }],
        );
        let active =
            parse_ok(&base.replace("focus_key=", "special_entry=11,scratchpad,1,1\nfocus_key="));
        assert_eq!(active.specials.len(), 1);
        assert_eq!(active.specials[0].id, -1);
        assert_eq!(active.specials[0].name, "special:scratchpad");
        assert!(active.specials[0].active);
        assert!(monitors_json(&active)
            .contains("\"specialWorkspace\":{\"id\":-1,\"name\":\"special:scratchpad\"}"));
        assert!(workspaces_json(&active).contains(
            "{\"id\":-1,\"name\":\"special:scratchpad\",\"monitor\":\"HEADLESS-1\",\"monitorID\":0,\"windows\":1,\"hasfullscreen\":false,\"tiledLayout\":\"dwindle\"}"
        ));
        assert!(clients_json(&active)
            .contains("\"workspace\":{\"id\":-1,\"name\":\"special:scratchpad\"}"));
        let inactive =
            parse_ok(&base.replace("focus_key=", "special_entry=11,scratchpad,0,1\nfocus_key="));
        assert!(monitors_json(&inactive).contains("\"specialWorkspace\":{\"id\":0,\"name\":\"\"}"));
        assert_eq!(
            diff_events(&inactive, &active),
            vec![
                "activespecial>>special:scratchpad,HEADLESS-1".to_string(),
                "activespecialv2>>special:scratchpad,-1,HEADLESS-1".to_string(),
            ]
        );
        assert_eq!(
            diff_events(&active, &inactive),
            vec![
                "activespecial>>,HEADLESS-1".to_string(),
                "activespecialv2>>,0,HEADLESS-1".to_string(),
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
                "activespecialv2>>special:scratchpad,-1,HEADLESS-1".to_string(),
                "movewindowv2>>0x1,-1,special:scratchpad".to_string(),
                "activewindowv2>>0x1".to_string(),
            ]
        );
        // Two named specials get sequential negative ids; an inactive empty
        // special is omitted from j/workspaces while an active empty one is
        // listed, and switching specials emits the matching event pair.
        let two = parse_ok(&base.replace(
            "focus_key=",
            "special_entry=11,scratchpad,0,1\nspecial_entry=12,qconsole,1,0\nfocus_key=",
        ));
        assert_eq!(two.specials.len(), 2);
        assert_eq!(two.specials[0].id, -1);
        assert_eq!(two.specials[1].id, -2);
        assert_eq!(two.specials[1].name, "special:qconsole");
        assert!(monitors_json(&two)
            .contains("\"specialWorkspace\":{\"id\":-2,\"name\":\"special:qconsole\"}"));
        let list = workspaces_json(&two);
        assert!(list.contains("{\"id\":-1,\"name\":\"special:scratchpad\""));
        assert!(list.contains("{\"id\":-2,\"name\":\"special:qconsole\""));
        let empty_active = parse_ok(&base.replace("window=1:10,11,", "window=1:10,12,").replace(
            "focus_key=",
            "special_entry=11,scratchpad,0,0\nspecial_entry=12,qconsole,1,1\nfocus_key=",
        ));
        assert!(!workspaces_json(&empty_active).contains("\"id\":-1,"));
        assert!(workspaces_json(&empty_active).contains("\"id\":-2,"));
        assert_eq!(
            diff_events(&inactive, &two),
            vec![
                "activespecial>>special:qconsole,HEADLESS-1".to_string(),
                "activespecialv2>>special:qconsole,-2,HEADLESS-1".to_string(),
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
    fn request_classification_is_bounded_and_strict() {
        assert_eq!(classify_request(b"j/status"), Request::Status);
        assert_eq!(classify_request(b"j/monitors"), Request::Monitors);
        assert_eq!(classify_request(b"j/workspaces"), Request::Workspaces);
        assert_eq!(classify_request(b"j/clients"), Request::Clients);
        assert_eq!(classify_request(b"j/activewindow"), Request::ActiveWindow);
        assert_eq!(
            classify_request(b"j/activeworkspace"),
            Request::ActiveWorkspace
        );
        assert_eq!(classify_request(b"j/cursorpos"), Request::CursorPosJson);
        assert_eq!(classify_request(b"cursorpos"), Request::CursorPosPlain);
        assert_eq!(classify_request(b"activewindow"), Request::Unknown);
        assert_eq!(classify_request(b"activeworkspace"), Request::Unknown);
        assert_eq!(
            classify_request(b"dispatch hl.dsp.focus({ workspace = \"1\" })"),
            Request::Dispatch("hl.dsp.focus({ workspace = \"1\" })".to_string())
        );
        assert_eq!(classify_request(b"j/unknown"), Request::Unknown);
        assert_eq!(classify_request(b"workspace 2"), Request::Unknown);
        assert_eq!(classify_request(b"j/status\n"), Request::Invalid);
        assert_eq!(classify_request(b"cursorpos\n"), Request::Invalid);
        assert_eq!(classify_request(b"j/status\r"), Request::Invalid);
        assert_eq!(classify_request(b"j/status\0"), Request::Invalid);
        assert_eq!(classify_request(b""), Request::Invalid);
        assert_eq!(classify_request(&[0xff, 0xfe]), Request::Invalid);
        let oversized = vec![b'a'; MAX_REQUEST_BYTES + 1];
        assert_eq!(classify_request(&oversized), Request::Invalid);
    }
}
