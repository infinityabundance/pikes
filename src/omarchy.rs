//! Native Omarchy adapter process (M1.5).
//!
//! This is a small, production-neutral translation process between the Pikes
//! authority's bounded private control state and a minimal Omarchy-style shell
//! slice. It owns no scene, security, input, worker or epoch state: every read
//! is an authority `omarchy-state` control query and every mutation is a typed
//! authority command (`omarchy-workspace N`, `omarchy-focus next|prev`) that
//! the authority validates and rejects while locked or with `--wm` disabled.
//!
//! The adapter speaks a small newline-delimited JSON protocol on stdout for
//! the real Quickshell slice (`lab/omarchy-slice/shell.qml`) and never executes
//! commands, evaluates shell fragments or embeds arbitrary client text: title
//! and app_id arrive hex-encoded from the authority, are length-bounded and are
//! JSON-escaped. It is NOT a general Hyprland emulator or Hyprland IPC socket
//! implementation; only the closed interface subset documented in
//! `docs/contracts.md` §28 is supported.

use std::fmt::Write as _;
use std::fs::OpenOptions;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::ctl::ctl_request;

pub const ADAPTER_PROTOCOL_VERSION: u32 = 1;
pub const DEFAULT_POLL_MS: u64 = 100;
pub const MIN_POLL_MS: u64 = 20;
pub const MAX_POLL_MS: u64 = 1000;
pub const MAX_STATE_RESPONSE_BYTES: usize = 64 * 1024;
pub const MAX_STATE_LINES: usize = 512;
pub const MAX_LINE_BYTES: usize = 4096;
pub const MAX_KEY_BYTES: usize = 32;
pub const MAX_LABEL_BYTES: usize = 256;
pub const MAX_WINDOWS: usize = 32;
pub const MAX_WORKSPACES: usize = 32;
pub const MAX_EVENT_LOG_BYTES: usize = 256 * 1024;
pub const MAX_LAYERS_REPORTED: u32 = 64;

/// Omarchy `Commons/Color.qml` palette fallbacks when no theme file is parsed.
pub const DEFAULT_BACKGROUND: &str = "#101315";
pub const DEFAULT_FOREGROUND: &str = "#cacccc";
pub const DEFAULT_ACCENT: &str = "#cacccc";

/// Closed command enum accepted by the adapter control path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AdapterCommand {
    Workspace(u32),
    FocusNext,
    FocusPrev,
}

impl AdapterCommand {
    /// Exact authority control line for this typed command. Never accepts raw
    /// user text: callers parse and bound values before constructing this.
    pub fn authority_line(self) -> String {
        match self {
            AdapterCommand::Workspace(n) => format!("omarchy-workspace {n}"),
            AdapterCommand::FocusNext => "omarchy-focus next".to_string(),
            AdapterCommand::FocusPrev => "omarchy-focus prev".to_string(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkspaceEntry {
    pub id: u32,
    pub active: bool,
    pub windows: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowEntry {
    pub id: String,
    pub workspace: u32,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub focused: bool,
    pub visible: bool,
    pub app_id: String,
    pub title: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThemeState {
    pub source: String,
    pub background: Option<String>,
    pub foreground: Option<String>,
    pub accent: Option<String>,
}

fn css_color(value: &Option<String>, default: &str) -> String {
    value
        .as_ref()
        .map(|hex| format!("#{hex}"))
        .unwrap_or_else(|| default.to_string())
}

impl ThemeState {
    fn background_css(&self) -> String {
        css_color(&self.background, DEFAULT_BACKGROUND)
    }

    fn foreground_css(&self) -> String {
        css_color(&self.foreground, DEFAULT_FOREGROUND)
    }

    fn accent_css(&self) -> String {
        css_color(&self.accent, DEFAULT_ACCENT)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snapshot {
    pub wm: bool,
    pub workspace: u32,
    pub workspace_count: u32,
    pub workspaces: Vec<WorkspaceEntry>,
    pub focus: Option<String>,
    pub focus_app: String,
    pub focus_title: String,
    pub locked: bool,
    pub lock_phase: String,
    pub theme: ThemeState,
    pub usable_area: (i32, i32, u32, u32),
    pub layers_mapped: u32,
    pub windows: Vec<WindowEntry>,
    pub windows_total: u32,
    pub truncated: bool,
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

fn parse_bool01(value: &str, what: &str) -> Result<bool, String> {
    match value {
        "0" => Ok(false),
        "1" => Ok(true),
        _ => Err(format!("invalid {what} flag")),
    }
}

fn parse_u32_bounded(value: &str, max: u32, what: &str) -> Result<u32, String> {
    let parsed: u32 = value
        .parse()
        .map_err(|_| format!("invalid {what} number"))?;
    if parsed > max {
        return Err(format!("{what} out of range"));
    }
    Ok(parsed)
}

fn parse_i32_nonneg(value: &str, max: i32, what: &str) -> Result<i32, String> {
    let parsed: i32 = value
        .parse()
        .map_err(|_| format!("invalid {what} number"))?;
    if parsed < 0 || parsed > max {
        return Err(format!("{what} out of range"));
    }
    Ok(parsed)
}

fn parse_i32_signed_bounded(value: &str, max: i32, what: &str) -> Result<i32, String> {
    let parsed: i32 = value
        .parse()
        .map_err(|_| format!("invalid {what} number"))?;
    if parsed.unsigned_abs() > max as u32 {
        return Err(format!("{what} out of range"));
    }
    Ok(parsed)
}

fn validate_hex_rgb(value: &str) -> Result<String, String> {
    if value.len() != 6 || !value.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("invalid theme color".to_string());
    }
    Ok(value.to_ascii_lowercase())
}

fn parse_theme_color(value: &str) -> Result<Option<String>, String> {
    if value == "-" {
        Ok(None)
    } else {
        validate_hex_rgb(value).map(Some)
    }
}

/// Parse the bounded key=value state response from the authority
/// (`omarchy-state`). Rejects oversized responses, missing/invalid required
/// fields and malformed numbers/labels; ignores unknown bounded keys.
pub fn parse_state_response(response: &str) -> Result<Snapshot, String> {
    if response.len() > MAX_STATE_RESPONSE_BYTES {
        return Err("state response too large".to_string());
    }
    if !response.starts_with("ok\n") {
        return Err("missing ok header".to_string());
    }
    let mut version: Option<u32> = None;
    let mut wm: Option<bool> = None;
    let mut workspace: Option<u32> = None;
    let mut workspace_count: Option<u32> = None;
    let mut workspaces: Vec<WorkspaceEntry> = Vec::new();
    let mut focus_key: Option<Option<String>> = None;
    let mut focus_app: Option<String> = None;
    let mut focus_title: Option<String> = None;
    let mut locked: Option<bool> = None;
    let mut lock_phase: Option<String> = None;
    let mut theme_source: Option<String> = None;
    let mut theme_background: Option<Option<String>> = None;
    let mut theme_foreground: Option<Option<String>> = None;
    let mut theme_accent: Option<Option<String>> = None;
    let mut usable_area: Option<(i32, i32, u32, u32)> = None;
    let mut layers_mapped: Option<u32> = None;
    let mut windows: Vec<WindowEntry> = Vec::new();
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
        match key {
            "v" => version = Some(parse_u32_bounded(value, 16, "version")?),
            "wm" => wm = Some(parse_bool01(value, "wm")?),
            "workspace" => {
                let ws = parse_u32_bounded(value, MAX_WORKSPACES as u32, "workspace")?;
                if ws == 0 {
                    return Err("workspace must be non-zero".to_string());
                }
                workspace = Some(ws);
            }
            "workspace_count" => {
                let count = parse_u32_bounded(value, MAX_WORKSPACES as u32, "workspace_count")?;
                if count == 0 {
                    return Err("workspace_count must be non-zero".to_string());
                }
                workspace_count = Some(count);
            }
            "workspace_entry" => {
                if workspaces.len() >= MAX_WORKSPACES {
                    return Err("too many workspace entries".to_string());
                }
                let fields: Vec<&str> = value.split(',').collect();
                if fields.len() != 3 && fields.len() != 4 {
                    return Err("malformed workspace_entry".to_string());
                }
                let id = parse_u32_bounded(fields[0], MAX_WORKSPACES as u32, "workspace id")?;
                if id == 0 {
                    return Err("workspace id must be non-zero".to_string());
                }
                let active = parse_bool01(fields[1], "workspace active")?;
                let windows =
                    parse_u32_bounded(fields[2], MAX_WINDOWS as u32, "workspace windows")?;
                workspaces.push(WorkspaceEntry {
                    id,
                    active,
                    windows,
                });
            }
            "focus_key" => {
                focus_key = Some(if value == "-" {
                    None
                } else {
                    Some(validate_key(value)?)
                });
            }
            "focus_app_hex" => focus_app = Some(decode_hex_text(value, MAX_LABEL_BYTES)?),
            "focus_title_hex" => focus_title = Some(decode_hex_text(value, MAX_LABEL_BYTES)?),
            "locked" => locked = Some(parse_bool01(value, "locked")?),
            "lock_phase" => {
                if !matches!(value, "unlocked" | "engaging" | "locked" | "lost") {
                    return Err("invalid lock_phase".to_string());
                }
                lock_phase = Some(value.to_string());
            }
            "theme_source" => {
                if !matches!(value, "file" | "default") {
                    return Err("invalid theme_source".to_string());
                }
                theme_source = Some(value.to_string());
            }
            "theme_background" => theme_background = Some(parse_theme_color(value)?),
            "theme_foreground" => theme_foreground = Some(parse_theme_color(value)?),
            "theme_accent" => theme_accent = Some(parse_theme_color(value)?),
            "usable_area" => {
                let fields: Vec<&str> = value.split(',').collect();
                if fields.len() != 4 {
                    return Err("malformed usable_area".to_string());
                }
                let x = parse_i32_nonneg(fields[0], 4096, "usable x")?;
                let y = parse_i32_nonneg(fields[1], 4096, "usable y")?;
                let width = parse_u32_bounded(fields[2], 4096, "usable width")?;
                let height = parse_u32_bounded(fields[3], 4096, "usable height")?;
                usable_area = Some((x, y, width, height));
            }
            "layers_mapped" => {
                layers_mapped = Some(parse_u32_bounded(
                    value,
                    MAX_LAYERS_REPORTED,
                    "layers_mapped",
                )?)
            }
            "windows_total" => {
                windows_total = Some(parse_u32_bounded(value, 4096, "windows_total")?)
            }
            "windows_emitted" => {
                windows_emitted = Some(parse_u32_bounded(
                    value,
                    MAX_WINDOWS as u32,
                    "windows_emitted",
                )?)
            }
            "truncated" => truncated = Some(parse_bool01(value, "truncated")?),
            "window" => {
                if windows.len() >= MAX_WINDOWS {
                    return Err("too many window entries".to_string());
                }
                let fields: Vec<&str> = value.split(',').collect();
                if fields.len() != 10 {
                    return Err("malformed window entry".to_string());
                }
                let id = validate_key(fields[0])?;
                let ws = parse_u32_bounded(fields[1], MAX_WORKSPACES as u32, "window workspace")?;
                if ws == 0 {
                    return Err("window workspace must be non-zero".to_string());
                }
                let x = parse_i32_signed_bounded(fields[2], 4096, "window x")?;
                let y = parse_i32_signed_bounded(fields[3], 4096, "window y")?;
                let width = parse_u32_bounded(fields[4], 4096, "window width")?;
                let height = parse_u32_bounded(fields[5], 4096, "window height")?;
                let focused = parse_bool01(fields[6], "window focused")?;
                let visible = parse_bool01(fields[7], "window visible")?;
                let app_id = decode_hex_text(fields[8], MAX_LABEL_BYTES)?;
                let title = decode_hex_text(fields[9], MAX_LABEL_BYTES)?;
                windows.push(WindowEntry {
                    id,
                    workspace: ws,
                    x,
                    y,
                    width,
                    height,
                    focused,
                    visible,
                    app_id,
                    title,
                });
            }
            _ => {
                // Forward-compatible: bounded unknown keys are ignored.
            }
        }
    }
    if !saw_end {
        return Err("missing end marker".to_string());
    }
    let version = version.ok_or_else(|| "missing version".to_string())?;
    if version != 1 {
        return Err(format!("unsupported version {version}"));
    }
    let wm = wm.ok_or_else(|| "missing wm".to_string())?;
    let workspace = workspace.ok_or_else(|| "missing workspace".to_string())?;
    let workspace_count = workspace_count.ok_or_else(|| "missing workspace_count".to_string())?;
    if workspaces.len() != workspace_count as usize {
        return Err("workspace_entry count mismatch".to_string());
    }
    for (index, entry) in workspaces.iter().enumerate() {
        if entry.id != index as u32 + 1 {
            return Err("workspace ids must be contiguous from 1".to_string());
        }
        if entry.active != (entry.id == workspace) {
            return Err("workspace active flag mismatch".to_string());
        }
    }
    if workspace > workspace_count {
        return Err("workspace exceeds workspace_count".to_string());
    }
    let focus = focus_key.ok_or_else(|| "missing focus_key".to_string())?;
    let focus_app = focus_app.ok_or_else(|| "missing focus_app_hex".to_string())?;
    let focus_title = focus_title.ok_or_else(|| "missing focus_title_hex".to_string())?;
    let locked = locked.ok_or_else(|| "missing locked".to_string())?;
    let lock_phase = lock_phase.ok_or_else(|| "missing lock_phase".to_string())?;
    if locked != (lock_phase != "unlocked") {
        return Err("locked flag disagrees with lock_phase".to_string());
    }
    let theme_source = theme_source.ok_or_else(|| "missing theme_source".to_string())?;
    let theme = ThemeState {
        source: theme_source,
        background: theme_background.ok_or_else(|| "missing theme_background".to_string())?,
        foreground: theme_foreground.ok_or_else(|| "missing theme_foreground".to_string())?,
        accent: theme_accent.ok_or_else(|| "missing theme_accent".to_string())?,
    };
    let usable_area = usable_area.ok_or_else(|| "missing usable_area".to_string())?;
    let layers_mapped = layers_mapped.ok_or_else(|| "missing layers_mapped".to_string())?;
    let windows_emitted = windows_emitted.ok_or_else(|| "missing windows_emitted".to_string())?;
    if windows.len() != windows_emitted as usize {
        return Err("window entry count mismatch".to_string());
    }
    let windows_total = windows_total.ok_or_else(|| "missing windows_total".to_string())?;
    if windows_total < windows_emitted {
        return Err("windows_total below windows_emitted".to_string());
    }
    let truncated = truncated.ok_or_else(|| "missing truncated".to_string())?;
    if !truncated && windows_total != windows_emitted {
        return Err("window total mismatch without truncation".to_string());
    }
    if let Some(key) = focus.as_ref() {
        let found = windows.iter().find(|window| &window.id == key);
        match found {
            Some(window) if window.focused && window.visible => {}
            Some(_) if truncated => {}
            Some(_) => return Err("focus key does not name a focused visible window".to_string()),
            None if truncated => {}
            None => return Err("focus key missing from window list".to_string()),
        }
    }
    Ok(Snapshot {
        wm,
        workspace,
        workspace_count,
        workspaces,
        focus,
        focus_app,
        focus_title,
        locked,
        lock_phase,
        theme,
        usable_area,
        layers_mapped,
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
            c if c.is_control() || c == '\u{7f}' => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

fn push_opt_string(out: &mut String, value: Option<&str>) {
    match value {
        Some(value) => push_json_string(out, value),
        None => out.push_str("null"),
    }
}

/// Render one deterministic shell slice state line (newline-delimited JSON).
pub fn format_state_json(snapshot: &Snapshot) -> String {
    let mut out = String::new();
    out.push_str("{\"type\":\"state\"");
    let _ = write!(out, ",\"version\":{ADAPTER_PROTOCOL_VERSION}");
    let _ = write!(out, ",\"wm\":{}", snapshot.wm);
    let _ = write!(out, ",\"workspace\":{}", snapshot.workspace);
    let _ = write!(out, ",\"workspaceCount\":{}", snapshot.workspace_count);
    out.push_str(",\"workspaces\":[");
    for (index, entry) in snapshot.workspaces.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        let _ = write!(
            out,
            "{{\"id\":{},\"active\":{},\"windows\":{}}}",
            entry.id, entry.active, entry.windows
        );
    }
    out.push_str("],\"focus\":");
    match snapshot.focus.as_ref() {
        Some(key) => {
            let (app_id, title) = snapshot
                .windows
                .iter()
                .find(|window| &window.id == key)
                .map(|window| (window.app_id.as_str(), window.title.as_str()))
                .unwrap_or((snapshot.focus_app.as_str(), snapshot.focus_title.as_str()));
            out.push_str("{\"id\":");
            push_json_string(&mut out, key);
            out.push_str(",\"appId\":");
            push_json_string(&mut out, app_id);
            out.push_str(",\"title\":");
            push_json_string(&mut out, title);
            out.push('}');
        }
        None => out.push_str("null"),
    }
    out.push_str(",\"windows\":[");
    for (index, window) in snapshot.windows.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        out.push_str("{\"id\":");
        push_json_string(&mut out, &window.id);
        let _ = write!(out, ",\"workspace\":{}", window.workspace);
        let _ = write!(out, ",\"x\":{},\"y\":{}", window.x, window.y);
        let _ = write!(
            out,
            ",\"width\":{},\"height\":{}",
            window.width, window.height
        );
        let _ = write!(
            out,
            ",\"focused\":{},\"visible\":{}",
            window.focused, window.visible
        );
        out.push_str(",\"appId\":");
        push_json_string(&mut out, &window.app_id);
        out.push_str(",\"title\":");
        push_json_string(&mut out, &window.title);
        out.push('}');
    }
    let _ = write!(out, "],\"locked\":{},\"lockPhase\":", snapshot.locked);
    push_json_string(&mut out, &snapshot.lock_phase);
    out.push_str(",\"theme\":{\"source\":");
    push_json_string(&mut out, &snapshot.theme.source);
    out.push_str(",\"background\":");
    push_json_string(&mut out, &snapshot.theme.background_css());
    out.push_str(",\"foreground\":");
    push_json_string(&mut out, &snapshot.theme.foreground_css());
    out.push_str(",\"accent\":");
    push_json_string(&mut out, &snapshot.theme.accent_css());
    let (ux, uy, uw, uh) = snapshot.usable_area;
    let _ = write!(
        out,
        "}},\"usableArea\":{{\"x\":{ux},\"y\":{uy},\"width\":{uw},\"height\":{uh}}}"
    );
    let _ = write!(
        out,
        ",\"layersMapped\":{},\"windowsTotal\":{},\"truncated\":{}",
        snapshot.layers_mapped, snapshot.windows_total, snapshot.truncated
    );
    out.push('}');
    out
}

/// Bounded diff events describing a state transition (ordered and closed).
pub fn diff_events(previous: &Snapshot, next: &Snapshot) -> Vec<String> {
    let mut events = Vec::new();
    if previous.wm != next.wm {
        events.push(format!(
            "{{\"type\":\"event\",\"name\":\"wm_changed\",\"enabled\":{}}}",
            next.wm
        ));
    }
    if previous.workspace != next.workspace || previous.workspace_count != next.workspace_count {
        events.push(format!(
            "{{\"type\":\"event\",\"name\":\"workspace_changed\",\"from\":{},\"to\":{},\"count\":{}}}",
            previous.workspace, next.workspace, next.workspace_count
        ));
    }
    if previous.focus != next.focus
        || previous.focus_app != next.focus_app
        || previous.focus_title != next.focus_title
    {
        let mut line = String::from("{\"type\":\"event\",\"name\":\"focus_changed\",\"from\":");
        push_opt_string(&mut line, previous.focus.as_deref());
        line.push_str(",\"to\":");
        push_opt_string(&mut line, next.focus.as_deref());
        line.push_str(",\"appId\":");
        push_json_string(&mut line, &next.focus_app);
        line.push_str(",\"title\":");
        push_json_string(&mut line, &next.focus_title);
        line.push('}');
        events.push(line);
    }
    if previous.windows != next.windows
        || previous.windows_total != next.windows_total
        || previous.truncated != next.truncated
    {
        events.push(format!(
            "{{\"type\":\"event\",\"name\":\"windows_changed\",\"total\":{},\"emitted\":{},\"visible\":{}}}",
            next.windows_total,
            next.windows.len(),
            next.windows.iter().filter(|window| window.visible).count()
        ));
    }
    if previous.locked != next.locked || previous.lock_phase != next.lock_phase {
        events.push(format!(
            "{{\"type\":\"event\",\"name\":\"lock_changed\",\"locked\":{},\"phase\":\"{}\"}}",
            next.locked, next.lock_phase
        ));
    }
    if previous.theme != next.theme {
        let mut line = String::from("{\"type\":\"event\",\"name\":\"theme_changed\",\"source\":");
        push_json_string(&mut line, &next.theme.source);
        line.push_str(",\"background\":");
        push_json_string(&mut line, &next.theme.background_css());
        line.push_str(",\"foreground\":");
        push_json_string(&mut line, &next.theme.foreground_css());
        line.push_str(",\"accent\":");
        push_json_string(&mut line, &next.theme.accent_css());
        line.push('}');
        events.push(line);
    }
    if previous.layers_mapped != next.layers_mapped || previous.usable_area != next.usable_area {
        let (x, y, w, h) = next.usable_area;
        events.push(format!(
            "{{\"type\":\"event\",\"name\":\"panel_changed\",\"layersMapped\":{},\"usableArea\":{{\"x\":{x},\"y\":{y},\"width\":{w},\"height\":{h}}}}}",
            next.layers_mapped
        ));
    }
    events
}

/// Query and validate the authority's bounded Omarchy state snapshot.
pub fn fetch_snapshot(runtime_dir: &Path) -> Result<Snapshot, String> {
    let response = ctl_request(runtime_dir, "omarchy-state")
        .map_err(|e| format!("ctl omarchy-state failed: {e}"))?;
    parse_state_response(&response)
}

/// Submit one typed adapter command through the authority's private control
/// socket. The authority remains the owner of state, lock and validation.
pub fn send_command(runtime_dir: &Path, command: AdapterCommand) -> Result<String, String> {
    let line = command.authority_line();
    let response =
        ctl_request(runtime_dir, &line).map_err(|e| format!("ctl {line} failed: {e}"))?;
    if response.starts_with("ok") {
        Ok(response)
    } else {
        Err(response.trim_end().to_string())
    }
}

struct EventLog {
    file: std::fs::File,
    written: usize,
}

impl EventLog {
    fn open(path: &Path) -> Result<Self, String> {
        let file = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(path)
            .map_err(|e| format!("open adapter log {}: {e}", path.display()))?;
        Ok(Self { file, written: 0 })
    }

    fn write_line(&mut self, line: &str) {
        let needed = line.len() + 1;
        if self.written.saturating_add(needed) > MAX_EVENT_LOG_BYTES {
            return;
        }
        if self.file.write_all(line.as_bytes()).is_ok() && self.file.write_all(b"\n").is_ok() {
            self.written += needed;
        }
    }
}

fn emit_line(line: &str, log: &mut Option<EventLog>) -> io::Result<()> {
    if let Some(log) = log.as_mut() {
        log.write_line(line);
    }
    let mut stdout = io::stdout().lock();
    stdout.write_all(line.as_bytes())?;
    stdout.write_all(b"\n")?;
    stdout.flush()
}

// Keeps the error-line construction bounded and JSON-safe.
fn json_escape(value: &str) -> String {
    let mut out = String::new();
    push_json_string(&mut out, value);
    out
}

fn parse_workspace_arg(value: &str) -> Result<u32, String> {
    let workspace: u32 = value
        .parse()
        .map_err(|_| "invalid workspace number".to_string())?;
    if workspace == 0 || workspace > MAX_WORKSPACES as u32 {
        return Err("workspace out of range".to_string());
    }
    Ok(workspace)
}

fn parse_focus_arg(value: &str) -> Result<AdapterCommand, String> {
    match value {
        "next" => Ok(AdapterCommand::FocusNext),
        "prev" => Ok(AdapterCommand::FocusPrev),
        _ => Err("focus must be next or prev".to_string()),
    }
}

fn run_watch(
    runtime_dir: &Path,
    interval_ms: u64,
    log_path: Option<PathBuf>,
) -> Result<(), String> {
    if !(MIN_POLL_MS..=MAX_POLL_MS).contains(&interval_ms) {
        return Err(format!(
            "--interval-ms must be in {MIN_POLL_MS}..={MAX_POLL_MS}"
        ));
    }
    let mut log = match log_path {
        Some(path) => Some(EventLog::open(&path)?),
        None => None,
    };
    let mut previous: Option<Snapshot> = None;
    let mut last_error: Option<String> = None;
    loop {
        match fetch_snapshot(runtime_dir) {
            Ok(snapshot) => {
                last_error = None;
                if previous.as_ref() != Some(&snapshot) {
                    let mut lines = Vec::new();
                    if let Some(old) = previous.as_ref() {
                        lines.extend(diff_events(old, &snapshot));
                    }
                    lines.push(format_state_json(&snapshot));
                    for line in &lines {
                        match emit_line(line, &mut log) {
                            Ok(()) => {}
                            Err(e) if e.kind() == io::ErrorKind::BrokenPipe => return Ok(()),
                            Err(e) => return Err(format!("write adapter output: {e}")),
                        }
                    }
                    previous = Some(snapshot);
                }
            }
            Err(error) => {
                if last_error.as_deref() != Some(error.as_str()) {
                    let line =
                        format!("{{\"type\":\"error\",\"message\":{}}}", json_escape(&error));
                    match emit_line(&line, &mut log) {
                        Ok(()) => {}
                        Err(e) if e.kind() == io::ErrorKind::BrokenPipe => return Ok(()),
                        Err(e) => return Err(format!("write adapter error output: {e}")),
                    }
                    last_error = Some(error);
                }
            }
        }
        std::thread::sleep(Duration::from_millis(interval_ms));
    }
}

const ADAPTER_USAGE: &str = "usage: pikes omarchy-adapter --runtime-dir DIR (--once | --watch [--interval-ms N] [--log PATH] | --workspace N | --focus next|prev)";

/// Run the native Omarchy adapter subcommand.
pub fn run_adapter(args: &[String]) -> Result<(), String> {
    let mut runtime_dir: Option<PathBuf> = None;
    let mut once = false;
    let mut watch = false;
    let mut interval_ms: Option<u64> = None;
    let mut log_path: Option<PathBuf> = None;
    let mut workspace: Option<u32> = None;
    let mut focus: Option<AdapterCommand> = None;
    let mut i = 0usize;
    while i < args.len() {
        let flag = args[i].as_str();
        let mut next_value = |name: &str| -> Result<String, String> {
            i += 1;
            args.get(i)
                .cloned()
                .ok_or_else(|| format!("missing value for {name}"))
        };
        match flag {
            "--runtime-dir" => runtime_dir = Some(PathBuf::from(next_value("--runtime-dir")?)),
            "--once" => once = true,
            "--watch" => watch = true,
            "--interval-ms" => {
                let value = next_value("--interval-ms")?;
                interval_ms = Some(
                    value
                        .parse::<u64>()
                        .map_err(|_| "invalid --interval-ms".to_string())?,
                );
            }
            "--log" => log_path = Some(PathBuf::from(next_value("--log")?)),
            "--workspace" => {
                let value = next_value("--workspace")?;
                workspace = Some(parse_workspace_arg(&value)?);
            }
            "--focus" => {
                let value = next_value("--focus")?;
                focus = Some(parse_focus_arg(&value)?);
            }
            other => return Err(format!("unknown omarchy-adapter argument: {other}")),
        }
        i += 1;
    }
    let runtime_dir = runtime_dir.ok_or_else(|| ADAPTER_USAGE.to_string())?;
    let actions = usize::from(once)
        + usize::from(watch)
        + usize::from(workspace.is_some())
        + usize::from(focus.is_some());
    if actions != 1 {
        return Err(ADAPTER_USAGE.to_string());
    }
    if interval_ms.is_some() && !watch {
        return Err("--interval-ms requires --watch".to_string());
    }
    if log_path.is_some() && !watch {
        return Err("--log requires --watch".to_string());
    }
    if let Some(workspace) = workspace {
        let response = send_command(&runtime_dir, AdapterCommand::Workspace(workspace))?;
        print!("{response}");
        return Ok(());
    }
    if let Some(command) = focus {
        let response = send_command(&runtime_dir, command)?;
        print!("{response}");
        return Ok(());
    }
    if once {
        let snapshot = fetch_snapshot(&runtime_dir)?;
        println!("{}", format_state_json(&snapshot));
        return Ok(());
    }
    run_watch(
        &runtime_dir,
        interval_ms.unwrap_or(DEFAULT_POLL_MS),
        log_path,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "ok
v=1
wm=1
workspace=1
workspace_count=10
workspace_entry=1,1,1
workspace_entry=2,0,0
workspace_entry=3,0,0
workspace_entry=4,0,0
workspace_entry=5,0,0
workspace_entry=6,0,0
workspace_entry=7,0,0
workspace_entry=8,0,0
workspace_entry=9,0,0
workspace_entry=10,0,0
focus_key=2:7
focus_app_hex=666f6f74
focus_title_hex=70696b65732d7431
locked=0
lock_phase=unlocked
theme_source=file
theme_background=1a1b26
theme_foreground=a9b1d6
theme_accent=7aa2f7
usable_area=0,24,320,216
layers_mapped=1
window=2:7,1,0,24,320,216,1,1,666f6f74,70696b65732d7431
windows_total=1
windows_emitted=1
truncated=0
end
";

    #[test]
    fn parses_valid_authority_state_and_renders_json() {
        let snap = parse_state_response(SAMPLE).expect("valid sample");
        assert!(snap.wm);
        assert_eq!(snap.workspace, 1);
        assert_eq!(snap.workspace_count, 10);
        assert_eq!(snap.focus.as_deref(), Some("2:7"));
        assert_eq!(snap.focus_app, "foot");
        assert_eq!(snap.focus_title, "pikes-t1");
        assert_eq!(snap.theme.background_css(), "#1a1b26");
        assert_eq!(snap.theme.foreground_css(), "#a9b1d6");
        assert_eq!(snap.theme.accent_css(), "#7aa2f7");
        assert_eq!(snap.windows.len(), 1);
        assert_eq!(snap.windows[0].app_id, "foot");
        let json = format_state_json(&snap);
        assert!(json.starts_with("{\"type\":\"state\""));
        assert!(json.contains("\"workspace\":1"));
        assert!(json.contains("\"appId\":\"foot\""));
        assert!(json.contains("\"title\":\"pikes-t1\""));
        assert!(json.contains("\"background\":\"#1a1b26\""));
        assert!(json.ends_with('}'));
    }

    #[test]
    fn rejects_malformed_or_inconsistent_authority_state() {
        assert!(parse_state_response("err no\n").is_err());
        assert!(parse_state_response(&SAMPLE.replace("v=1", "v=2")).is_err());
        assert!(parse_state_response(&SAMPLE.replace("wm=1", "wm=maybe")).is_err());
        assert!(parse_state_response(
            &SAMPLE.replace("focus_app_hex=666f6f74", "focus_app_hex=zz")
        )
        .is_err());
        assert!(parse_state_response(
            &SAMPLE.replace("workspace_entry=2,0,0", "workspace_entry=2,1,0")
        )
        .is_err());
        assert!(parse_state_response(&SAMPLE.replace(
            "window=2:7,1,0,24,320,216,1,1,666f6f74,70696b65732d7431",
            "window=2:7,1,0,24,320,216"
        ))
        .is_err());
        assert!(parse_state_response(&SAMPLE.replace("end\n", "")).is_err());
        assert!(parse_state_response(
            &SAMPLE.replace("theme_background=1a1b26", "theme_background=#1a1b26")
        )
        .is_err());
        let huge = format!("{}\n", "x".repeat(MAX_STATE_RESPONSE_BYTES + 1));
        assert!(parse_state_response(&huge).is_err());
    }

    #[test]
    fn json_escapes_labels_and_handles_default_theme() {
        let mut snap = parse_state_response(SAMPLE).expect("valid sample");
        snap.focus_title = "a\"b\\c\n\u{1}".to_string();
        snap.windows[0].title = snap.focus_title.clone();
        snap.theme = ThemeState {
            source: "default".to_string(),
            background: None,
            foreground: None,
            accent: None,
        };
        let json = format_state_json(&snap);
        assert!(json.contains("a\\\"b\\\\c\\n\\u0001"));
        assert!(json.contains("\"background\":\"#101315\""));
        assert!(json.contains("\"foreground\":\"#cacccc\""));
    }

    #[test]
    fn diff_events_are_deterministic_and_closed() {
        let old = parse_state_response(SAMPLE).expect("sample");
        let mut new = old.clone();
        new.workspace = 2;
        new.workspaces[0].active = false;
        new.workspaces[1].active = true;
        new.focus = None;
        new.focus_app.clear();
        new.focus_title.clear();
        new.windows[0].focused = false;
        new.windows[0].visible = false;
        new.locked = true;
        new.lock_phase = "locked".to_string();
        new.theme.foreground = Some("ffffff".to_string());
        new.layers_mapped = 2;
        let events = diff_events(&old, &new);
        let joined = events.join("\n");
        assert!(joined.contains("\"name\":\"workspace_changed\""));
        assert!(joined.contains("\"name\":\"focus_changed\""));
        assert!(joined.contains("\"name\":\"windows_changed\""));
        assert!(joined.contains("\"name\":\"lock_changed\""));
        assert!(joined.contains("\"name\":\"theme_changed\""));
        assert!(joined.contains("\"name\":\"panel_changed\""));
        assert!(diff_events(&old, &old).is_empty());
    }

    #[test]
    fn command_lines_are_closed_and_typed() {
        assert_eq!(
            AdapterCommand::Workspace(2).authority_line(),
            "omarchy-workspace 2"
        );
        assert_eq!(
            AdapterCommand::FocusNext.authority_line(),
            "omarchy-focus next"
        );
        assert_eq!(
            AdapterCommand::FocusPrev.authority_line(),
            "omarchy-focus prev"
        );
        assert!(parse_workspace_arg("0").is_err());
        assert!(parse_workspace_arg("33").is_err());
        assert!(parse_workspace_arg("2x").is_err());
        assert!(parse_workspace_arg("2").is_ok());
        assert!(parse_focus_arg("left").is_err());
        assert_eq!(
            parse_focus_arg("next").expect("next"),
            AdapterCommand::FocusNext
        );
    }
}
