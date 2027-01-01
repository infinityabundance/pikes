//! Shared bounded adapter state snapshot parsing (pure std, no I/O).
//!
//! Extracted from the Hyprland IPC adapter module so both the Hyprland
//! compatibility adapter and the external Lua adapter parse the same
//! authority `omarchy-state` snapshot. Pure data + parsing only.
#![allow(dead_code)]

use std::collections::{BTreeMap, BTreeSet};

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
pub const MAX_LAYERS: usize = 32;
pub const MAX_NAMESPACE_BYTES: usize = 64;
pub const MAX_GLOBAL_TARGET_BYTES: usize = MAX_GLOBAL_TARGET_PART_BYTES * 2 + 1;
pub const MAX_GLOBAL_TARGET_PART_BYTES: usize = 128;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorkspaceEntry {
    pub id: u32,
    pub active: bool,
    pub windows: u32,
    /// Effective tiled layout label (`dwindle` or `scrolling`).
    pub layout: &'static str,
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
    /// Hyprland fullscreen mode: 0 none, 1 maximized, 2 fullscreen.
    pub fullscreen: u8,
    pub pinned: bool,
    /// Verified peer process id for the owning connection (0 unknown).
    pub pid: u32,
    pub tags: Vec<String>,
    /// Effective `(active, inactive)` opacity in thousandths (`0..=1000`).
    pub opacity_active_milli: u16,
    pub opacity_inactive_milli: u16,
    pub opaque: bool,
}

pub fn valid_window_tag(tag: &str) -> bool {
    !tag.is_empty()
        && tag.len() <= 32
        && tag
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b'*'))
}

/// Split and validate a bounded global-shortcut target (`app_id:name`). Splits
/// on the first colon so the name may itself contain colons; both parts must
/// be non-empty, bounded and printable ASCII over `A-Za-z0-9_.:-`. Mirrors the
/// authority's `core::bindings::global_target_parts` rule set.
pub fn global_target_parts(target: &str) -> Option<(&str, &str)> {
    if target.is_empty() || target.len() > MAX_GLOBAL_TARGET_BYTES {
        return None;
    }
    let (app_id, name) = target.split_once(':')?;
    if app_id.is_empty()
        || name.is_empty()
        || app_id.len() > MAX_GLOBAL_TARGET_PART_BYTES
        || name.len() > MAX_GLOBAL_TARGET_PART_BYTES
    {
        return None;
    }
    let valid =
        |byte: u8| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b':' | b'-');
    target.bytes().all(valid).then_some((app_id, name))
}

pub fn push_json_string(out: &mut String, value: &str) {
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

pub fn json_string(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    push_json_string(&mut out, value);
    out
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
pub struct LayerEntry {
    pub key: String,
    pub namespace: String,
    pub layer: u8,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub mapped: bool,
    pub onscreen: bool,
    pub order: u64,
    /// Verified peer process id for the owning connection (0 unknown).
    pub pid: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snapshot {
    /// Authority state generation stamped on the snapshot (0 when absent from
    /// an older/partial fixture response).
    pub generation: u64,
    pub session_id: String,
    pub pid: u32,
    pub wl_socket: String,
    pub session_time: u32,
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
    pub lock_phase: String,
    pub wm_layout: String,
    pub wm_gaps_in: u32,
    pub wm_gaps_out: u32,
    pub wm_border_size: u32,
    pub decoration_rounding: u32,
    pub animations_enabled: bool,
    pub decoration_blur: bool,
    pub decoration_shadow: bool,
    pub misc_disable_autoreload: bool,
    pub debug_suppress_errors: bool,
    pub keymap_layout: Option<String>,
    pub keymap_variant: Option<String>,
    pub usable_area: (i32, i32, u32, u32),
    pub layers: Vec<LayerEntry>,
    pub windows: Vec<WindowEntry>,
    pub windows_total: u32,
    pub truncated: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EventKind {
    ConfigReloaded,
    WindowOpen,
    WindowDestroy,
    WindowMoveToWorkspace,
    WindowUpdateRules,
    WindowActive,
    WindowFullscreen,
    WorkspaceCreated,
    WorkspaceSpecialActive,
    WorkspaceMoveToMonitor,
    LayerOpened,
    LayerClosed,
    MonitorAdded,
    MonitorRemoved,
    MonitorLayoutChanged,
    MonitorFocused,
    HyprlandStart,
}

impl EventKind {
    pub fn name(self) -> &'static str {
        match self {
            Self::ConfigReloaded => "config.reloaded",
            Self::WindowOpen => "window.open",
            Self::WindowDestroy => "window.destroy",
            Self::WindowMoveToWorkspace => "window.move_to_workspace",
            Self::WindowUpdateRules => "window.update_rules",
            Self::WindowActive => "window.active",
            Self::WindowFullscreen => "window.fullscreen",
            Self::WorkspaceCreated => "workspace.created",
            Self::WorkspaceSpecialActive => "workspace.special_active",
            Self::WorkspaceMoveToMonitor => "workspace.move_to_monitor",
            Self::LayerOpened => "layer.opened",
            Self::LayerClosed => "layer.closed",
            Self::MonitorAdded => "monitor.added",
            Self::MonitorRemoved => "monitor.removed",
            Self::MonitorLayoutChanged => "monitor.layout_changed",
            Self::MonitorFocused => "monitor.focused",
            Self::HyprlandStart => "hyprland.start",
        }
    }
}

fn hex_text(value: &str) -> String {
    let mut out = String::with_capacity(value.len() * 2);
    for byte in value.bytes() {
        use std::fmt::Write as _;
        let _ = write!(out, "{byte:02x}");
    }
    out
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StateEvent {
    pub kind: EventKind,
    pub window: Option<u64>,
    pub workspace: Option<i32>,
    pub monitor: bool,
    /// `(namespace, layer key)` for layer opened/closed events.
    pub layer: Option<(String, String)>,
    /// Output name for monitor added/removed events.
    pub monitor_name: Option<String>,
}

impl StateEvent {
    pub fn payload(&self) -> String {
        match self.kind {
            EventKind::ConfigReloaded => "-".to_string(),
            EventKind::WindowActive => format!(
                "win={}",
                self.window
                    .map(|id| id.to_string())
                    .unwrap_or_else(|| "-".to_string())
            ),
            EventKind::WindowMoveToWorkspace => format!(
                "win={} ws={}",
                self.window.unwrap_or(0),
                self.workspace.unwrap_or(0)
            ),
            EventKind::WorkspaceCreated => format!(
                "ws={}",
                self.workspace
                    .map(|id| id.to_string())
                    .unwrap_or_else(|| "-".to_string())
            ),
            EventKind::WorkspaceSpecialActive | EventKind::WorkspaceMoveToMonitor => format!(
                "ws={} mon={}",
                self.workspace
                    .map(|id| id.to_string())
                    .unwrap_or_else(|| "-".to_string()),
                u8::from(self.monitor)
            ),
            EventKind::LayerOpened | EventKind::LayerClosed => match &self.layer {
                Some((namespace, key)) => {
                    format!("ns={} key={}", hex_text(namespace), hex_text(key))
                }
                None => "ns=- key=-".to_string(),
            },
            EventKind::MonitorRemoved => format!(
                "name={}",
                self.monitor_name
                    .as_deref()
                    .map(hex_text)
                    .unwrap_or_else(|| "-".to_string())
            ),
            EventKind::MonitorAdded
            | EventKind::MonitorFocused
            | EventKind::MonitorLayoutChanged => {
                format!("mon={}", u8::from(self.monitor))
            }
            EventKind::HyprlandStart => "-".to_string(),
            _ => format!("win={}", self.window.unwrap_or(0)),
        }
    }
}

pub fn workspace_ids(snapshot: &Snapshot) -> BTreeSet<u32> {
    let mut ids = BTreeSet::new();
    ids.insert(snapshot.workspace);
    for entry in &snapshot.workspaces {
        if entry.windows > 0 {
            ids.insert(entry.id);
        }
    }
    ids
}

pub fn workspace_id(snapshot: &Snapshot, workspace: u32) -> i32 {
    snapshot
        .specials
        .iter()
        .find(|special| special.workspace == workspace)
        .map_or(workspace as i32, |special| special.id)
}

pub fn focus_window_id(snapshot: &Snapshot) -> Option<u64> {
    let key = snapshot.focus.as_deref()?;
    snapshot
        .windows
        .iter()
        .find(|window| window.key == key)
        .map(|window| window.id)
}

pub fn window_map(snapshot: &Snapshot) -> BTreeMap<u64, &WindowEntry> {
    snapshot
        .windows
        .iter()
        .map(|window| (window.id, window))
        .collect()
}

type LayerSignature = (String, String, u8, i32, i32, u32, u32, u64);

fn layer_signature(snapshot: &Snapshot) -> Vec<LayerSignature> {
    let mut out: Vec<_> = snapshot
        .layers
        .iter()
        .filter(|layer| layer.mapped)
        .map(|layer| {
            (
                layer.key.clone(),
                layer.namespace.clone(),
                layer.layer,
                layer.x,
                layer.y,
                layer.width,
                layer.height,
                layer.order,
            )
        })
        .collect();
    out.sort();
    out
}

pub fn diff_state_events(previous: &Snapshot, next: &Snapshot) -> Vec<StateEvent> {
    let event =
        |kind: EventKind, window: Option<u64>, workspace: Option<i32>, monitor: bool| StateEvent {
            kind,
            window,
            workspace,
            monitor,
            layer: None,
            monitor_name: None,
        };
    if previous.session_id != next.session_id {
        let mut ids: Vec<u64> = previous.windows.iter().map(|window| window.id).collect();
        ids.sort_unstable();
        ids.dedup();
        let mut events: Vec<StateEvent> = ids
            .into_iter()
            .map(|id| event(EventKind::WindowDestroy, Some(id), None, true))
            .collect();
        let mut layers: Vec<(String, String)> = previous
            .layers
            .iter()
            .filter(|layer| layer.mapped)
            .map(|layer| (layer.namespace.clone(), layer.key.clone()))
            .collect();
        layers.sort();
        for (namespace, key) in layers {
            let mut closed = event(EventKind::LayerClosed, None, None, true);
            closed.layer = Some((namespace, key));
            events.push(closed);
        }
        events.push(event(EventKind::ConfigReloaded, None, None, true));
        return events;
    }
    let mut events = Vec::new();
    let output_changed = previous.output_name != next.output_name;
    let layout_changed = previous.output_width != next.output_width
        || previous.output_height != next.output_height
        || previous.output_scale != next.output_scale
        || previous.usable_area != next.usable_area
        || layer_signature(previous) != layer_signature(next);
    if output_changed {
        let mut removed = event(EventKind::MonitorRemoved, None, None, true);
        removed.monitor_name = Some(previous.output_name.clone());
        events.push(removed);
        let mut added = event(EventKind::MonitorAdded, None, None, true);
        added.monitor_name = Some(next.output_name.clone());
        events.push(added);
    } else if layout_changed {
        events.push(event(EventKind::MonitorLayoutChanged, None, None, true));
    }
    if output_changed || layout_changed {
        events.push(event(EventKind::ConfigReloaded, None, None, true));
    }
    let previous_layers: BTreeMap<&str, &LayerEntry> = previous
        .layers
        .iter()
        .filter(|layer| layer.mapped)
        .map(|layer| (layer.key.as_str(), layer))
        .collect();
    let next_layers: BTreeMap<&str, &LayerEntry> = next
        .layers
        .iter()
        .filter(|layer| layer.mapped)
        .map(|layer| (layer.key.as_str(), layer))
        .collect();
    for (key, old) in &previous_layers {
        if next_layers
            .get(key)
            .is_none_or(|new| new.namespace != old.namespace)
        {
            let mut closed = event(EventKind::LayerClosed, None, None, true);
            closed.layer = Some((old.namespace.clone(), old.key.clone()));
            events.push(closed);
        }
    }
    for (key, new) in &next_layers {
        if previous_layers
            .get(key)
            .is_none_or(|old| old.namespace != new.namespace)
        {
            let mut opened = event(EventKind::LayerOpened, None, None, true);
            opened.layer = Some((new.namespace.clone(), new.key.clone()));
            events.push(opened);
        }
    }
    let previous_workspaces = workspace_ids(previous);
    let next_workspaces = workspace_ids(next);
    for id in next_workspaces.difference(&previous_workspaces) {
        events.push(event(
            EventKind::WorkspaceCreated,
            None,
            Some(*id as i32),
            true,
        ));
    }
    let previous_specials: BTreeSet<&str> = previous
        .specials
        .iter()
        .map(|special| special.name.as_str())
        .collect();
    for special in &next.specials {
        if !previous_specials.contains(special.name.as_str()) {
            events.push(event(
                EventKind::WorkspaceCreated,
                None,
                Some(special.id),
                true,
            ));
        }
    }
    let previous_windows = window_map(previous);
    let next_windows = window_map(next);
    for id in previous_windows.keys() {
        if !next_windows.contains_key(id) {
            events.push(event(EventKind::WindowDestroy, Some(*id), None, true));
        }
    }
    for (id, window) in &next_windows {
        if let Some(old) = previous_windows.get(id) {
            if old.workspace != window.workspace {
                events.push(event(
                    EventKind::WindowMoveToWorkspace,
                    Some(*id),
                    Some(workspace_id(next, window.workspace)),
                    true,
                ));
            }
        }
    }
    for (id, window) in &next_windows {
        if let Some(old) = previous_windows.get(id) {
            if old.floating != window.floating
                || old.pinned != window.pinned
                || old.tags != window.tags
                || old.opacity_active_milli != window.opacity_active_milli
                || old.opacity_inactive_milli != window.opacity_inactive_milli
                || old.opaque != window.opaque
            {
                events.push(event(EventKind::WindowUpdateRules, Some(*id), None, true));
            }
        }
    }
    for id in next_windows.keys() {
        if !previous_windows.contains_key(id) {
            events.push(event(EventKind::WindowOpen, Some(*id), None, true));
        }
    }
    let previous_focus = focus_window_id(previous);
    let next_focus = focus_window_id(next);
    if previous_focus != next_focus {
        events.push(event(EventKind::WindowActive, next_focus, None, true));
    }
    for (id, window) in &next_windows {
        if let Some(old) = previous_windows.get(id) {
            if old.fullscreen != window.fullscreen {
                events.push(event(EventKind::WindowFullscreen, Some(*id), None, true));
            }
        }
    }
    let previous_special = previous.specials.iter().find(|special| special.active);
    let next_special = next.specials.iter().find(|special| special.active);
    if previous_special.map(|special| special.name.as_str())
        != next_special.map(|special| special.name.as_str())
    {
        events.push(event(
            EventKind::WorkspaceSpecialActive,
            None,
            next_special.map(|special| special.id),
            true,
        ));
    }
    events
}

pub fn parse_u32_digits(value: &str, max: u32, what: &str) -> Result<u32, String> {
    if value.is_empty() || value.len() > 10 || !value.bytes().all(|b| b.is_ascii_digit()) {
        return Err(format!("invalid {what}"));
    }
    let parsed: u32 = value.parse().map_err(|_| format!("invalid {what}"))?;
    if parsed > max {
        return Err(format!("{what} out of range"));
    }
    Ok(parsed)
}

pub fn parse_i32_signed(value: &str, max: u32, what: &str) -> Result<i32, String> {
    let magnitude = parse_u32_digits(value.strip_prefix('-').unwrap_or(value), max, what)? as i32;
    let sign = if value.starts_with('-') { -1 } else { 1 };
    Ok(sign * magnitude)
}

pub fn parse_bool01(value: &str, what: &str) -> Result<bool, String> {
    match value {
        "0" => Ok(false),
        "1" => Ok(true),
        _ => Err(format!("invalid {what} flag")),
    }
}

pub fn validate_key(value: &str) -> Result<String, String> {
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

pub fn valid_special_name(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= MAX_SPECIAL_NAME_BYTES
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

pub fn validate_token(value: &str, max: usize, what: &str) -> Result<String, String> {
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

fn validate_layout_value(value: &str, allow_empty: bool, what: &str) -> Result<String, String> {
    if (!allow_empty && value.is_empty())
        || value.len() > 32
        || !value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
    {
        return Err(format!("invalid {what}"));
    }
    Ok(value.to_string())
}

pub fn hex_val(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

pub fn decode_hex_text(value: &str, max_bytes: usize) -> Result<String, String> {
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
    let mut generation: Option<u64> = None;
    let mut session_id: Option<String> = None;
    let mut pid: Option<u32> = None;
    let mut wl_socket: Option<String> = None;
    let mut session_time: Option<u32> = None;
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
    let mut lock_phase: Option<String> = None;
    let mut wm_layout: Option<String> = None;
    let mut wm_gaps_in: Option<u32> = None;
    let mut wm_gaps_out: Option<u32> = None;
    let mut wm_border_size: Option<u32> = None;
    let mut decoration_rounding: Option<u32> = None;
    let mut animations_enabled: Option<bool> = None;
    let mut decoration_blur: Option<bool> = None;
    let mut decoration_shadow: Option<bool> = None;
    let mut misc_disable_autoreload: Option<bool> = None;
    let mut debug_suppress_errors: Option<bool> = None;
    let mut keymap_layout: Option<Option<String>> = None;
    let mut keymap_variant: Option<Option<String>> = None;
    let mut usable_area: Option<(i32, i32, u32, u32)> = None;
    let mut layers: Vec<LayerEntry> = Vec::new();
    let mut windows: Vec<WindowEntry> = Vec::new();
    let mut pending_meta: Option<(String, usize)> = None;
    let mut post_meta: Option<usize> = None;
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
        if key != "window_tags" {
            post_meta = None;
        }
        match key {
            "v" => version = Some(parse_u32_digits(value, 16, "version")?),
            "state_generation" => {
                if value.is_empty()
                    || value.len() > 20
                    || !value.bytes().all(|b| b.is_ascii_digit())
                {
                    return Err("invalid state_generation".to_string());
                }
                generation = Some(
                    value
                        .parse::<u64>()
                        .map_err(|_| "invalid state_generation".to_string())?,
                );
            }
            "session_id" => {
                session_id = Some(validate_token(value, MAX_TOKEN_BYTES, "session_id")?)
            }
            "pid" => {
                let parsed = parse_u32_digits(value, u32::MAX, "pid")?;
                if parsed == 0 {
                    return Err("pid must be non-zero".to_string());
                }
                pid = Some(parsed);
            }
            "wl_socket" => wl_socket = Some(validate_token(value, MAX_TOKEN_BYTES, "wl_socket")?),
            "session_time" => {
                session_time = Some(parse_u32_digits(value, u32::MAX, "session_time")?)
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
                if fields.len() != 3 && fields.len() != 4 {
                    return Err("malformed workspace_entry".to_string());
                }
                let id = parse_u32_digits(fields[0], MAX_WORKSPACES, "workspace id")?;
                if id == 0 {
                    return Err("workspace id must be non-zero".to_string());
                }
                let active = parse_bool01(fields[1], "workspace active")?;
                let windows =
                    parse_u32_digits(fields[2], MAX_WORKSPACE_WINDOWS, "workspace windows")?;
                let layout = match fields.get(3).copied().unwrap_or("dwindle") {
                    "dwindle" => "dwindle",
                    "scrolling" => "scrolling",
                    _ => return Err("invalid workspace layout".to_string()),
                };
                workspaces.push(WorkspaceEntry {
                    id,
                    active,
                    windows,
                    layout,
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
            "lock_phase" => {
                if !matches!(value, "unlocked" | "engaging" | "locked" | "lost") {
                    return Err("invalid lock_phase".to_string());
                }
                lock_phase = Some(value.to_string());
            }
            "wm_layout" => {
                wm_layout = Some(validate_token(value, 32, "wm_layout")?);
            }
            "wm_gaps_in" => {
                wm_gaps_in = Some(parse_u32_digits(value, 100, "wm gaps_in")?);
            }
            "wm_gaps_out" => {
                wm_gaps_out = Some(parse_u32_digits(value, 100, "wm gaps_out")?);
            }
            "wm_border_size" => {
                wm_border_size = Some(parse_u32_digits(value, 20, "wm border_size")?);
            }
            "decoration_rounding" => {
                decoration_rounding = Some(parse_u32_digits(value, 100, "decoration rounding")?);
            }
            "animations_enabled" => {
                animations_enabled = Some(parse_bool01(value, "animations_enabled")?);
            }
            "decoration_blur" => {
                decoration_blur = Some(parse_bool01(value, "decoration_blur")?);
            }
            "decoration_shadow" => {
                decoration_shadow = Some(parse_bool01(value, "decoration_shadow")?);
            }
            "misc_disable_autoreload" => {
                misc_disable_autoreload = Some(parse_bool01(value, "misc_disable_autoreload")?);
            }
            "debug_suppress_errors" => {
                debug_suppress_errors = Some(parse_bool01(value, "debug_suppress_errors")?);
            }
            "keymap_layout" => {
                keymap_layout = Some(if value == "-" {
                    None
                } else {
                    Some(validate_layout_value(value, false, "keymap_layout")?)
                });
            }
            "keymap_variant" => {
                keymap_variant = Some(if value == "-" {
                    None
                } else {
                    Some(validate_layout_value(value, true, "keymap_variant")?)
                });
            }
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
            "layer" => {
                if layers.len() >= MAX_LAYERS {
                    return Err("too many layer entries".to_string());
                }
                let fields: Vec<&str> = value.split(',').collect();
                if fields.len() != 10 {
                    return Err("malformed layer entry".to_string());
                }
                let key = validate_key(fields[0])?;
                if layers.iter().any(|layer| layer.key == key) {
                    return Err("duplicate layer key".to_string());
                }
                let namespace = decode_hex_text(fields[1], MAX_NAMESPACE_BYTES)?;
                let kind = parse_u32_digits(fields[2], 3, "layer kind")? as u8;
                let x = parse_i32_signed(fields[3], MAX_DIM, "layer x")?;
                let y = parse_i32_signed(fields[4], MAX_DIM, "layer y")?;
                let width = parse_u32_digits(fields[5], MAX_DIM, "layer width")?;
                let height = parse_u32_digits(fields[6], MAX_DIM, "layer height")?;
                let mapped = parse_bool01(fields[7], "layer mapped")?;
                let onscreen = parse_bool01(fields[8], "layer onscreen")?;
                if onscreen && !mapped {
                    return Err("layer onscreen without mapped".to_string());
                }
                let order = parse_u32_digits(fields[9], u32::MAX, "layer order")? as u64;
                layers.push(LayerEntry {
                    key,
                    namespace,
                    layer: kind,
                    x,
                    y,
                    width,
                    height,
                    mapped,
                    onscreen,
                    order,
                    pid: 0,
                });
            }
            "layer_pid" => {
                let fields: Vec<&str> = value.split(',').collect();
                if fields.len() != 2 {
                    return Err("malformed layer_pid".to_string());
                }
                let key = validate_key(fields[0])?;
                let pid = parse_u32_digits(fields[1], u32::MAX, "layer pid")?;
                let layer = layers
                    .iter_mut()
                    .find(|layer| layer.key == key)
                    .ok_or_else(|| "layer_pid unknown layer".to_string())?;
                layer.pid = pid;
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
                // Scrolling columns may touch or extend beyond the output edge,
                // so tiled window coordinates are signed like Hyprland's.
                let x = parse_i32_signed(fields[2], MAX_DIM, "window x")?;
                let y = parse_i32_signed(fields[3], MAX_DIM, "window y")?;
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
                    fullscreen: 0,
                    pinned: false,
                    pid: 0,
                    tags: Vec::new(),
                    opacity_active_milli: 1000,
                    opacity_inactive_milli: 1000,
                    opaque: false,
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
                window.fullscreen = parse_u32_digits(fields[3], 2, "window fullscreen mode")? as u8;
                post_meta = Some(index);
            }
            "window_tags" => {
                let Some(index) = post_meta.take() else {
                    return Err("window_tags without window_meta".to_string());
                };
                let fields: Vec<&str> = value.split(',').collect();
                if fields.first().copied() != Some(windows[index].key.as_str()) {
                    return Err("window_tags key mismatch".to_string());
                }
                let mut tags = Vec::new();
                let mut total = 0usize;
                for tag in fields.iter().skip(1) {
                    if !valid_window_tag(tag) {
                        return Err("invalid window tag".to_string());
                    }
                    if tags.len() >= 8 || total.saturating_add(tag.len()) > 120 {
                        return Err("window tags out of range".to_string());
                    }
                    if !tags.iter().any(|existing| existing == tag) {
                        tags.push(tag.to_string());
                        total += tag.len();
                    }
                }
                windows[index].tags = tags;
            }
            "window_pin" => {
                let fields: Vec<&str> = value.split(',').collect();
                if fields.len() != 2 {
                    return Err("malformed window_pin".to_string());
                }
                let key = validate_key(fields[0])?;
                let pinned = parse_bool01(fields[1], "window pinned")?;
                let window = windows
                    .iter_mut()
                    .find(|window| window.key == key)
                    .ok_or_else(|| "window_pin unknown window".to_string())?;
                window.pinned = pinned;
            }
            "window_opacity" => {
                let fields: Vec<&str> = value.split(',').collect();
                if fields.len() != 4 {
                    return Err("malformed window_opacity".to_string());
                }
                let key = validate_key(fields[0])?;
                let active = parse_u32_digits(fields[1], 1000, "window opacity")? as u16;
                let inactive = parse_u32_digits(fields[2], 1000, "window opacity")? as u16;
                let opaque = parse_bool01(fields[3], "window opaque")?;
                let window = windows
                    .iter_mut()
                    .find(|window| window.key == key)
                    .ok_or_else(|| "window_opacity unknown window".to_string())?;
                window.opacity_active_milli = active;
                window.opacity_inactive_milli = inactive;
                window.opaque = opaque;
            }
            "window_pid" => {
                let fields: Vec<&str> = value.split(',').collect();
                if fields.len() != 2 {
                    return Err("malformed window_pid".to_string());
                }
                let key = validate_key(fields[0])?;
                let pid = parse_u32_digits(fields[1], u32::MAX, "window pid")?;
                let window = windows
                    .iter_mut()
                    .find(|window| window.key == key)
                    .ok_or_else(|| "window_pid unknown window".to_string())?;
                window.pid = pid;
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
    let locked = locked.ok_or_else(|| "missing locked".to_string())?;
    let lock_phase = lock_phase.ok_or_else(|| "missing lock_phase".to_string())?;
    if locked != (lock_phase != "unlocked") {
        return Err("locked flag disagrees with lock_phase".to_string());
    }
    let keymap_layout = keymap_layout.ok_or_else(|| "missing keymap_layout".to_string())?;
    let keymap_variant = keymap_variant.ok_or_else(|| "missing keymap_variant".to_string())?;
    if keymap_layout.is_none() != keymap_variant.is_none() {
        return Err("keymap layout/variant unknown mismatch".to_string());
    }
    Ok(Snapshot {
        generation: generation.unwrap_or(0),
        session_id: session_id.ok_or_else(|| "missing session_id".to_string())?,
        pid: pid.ok_or_else(|| "missing pid".to_string())?,
        wl_socket: wl_socket.ok_or_else(|| "missing wl_socket".to_string())?,
        session_time: session_time.ok_or_else(|| "missing session_time".to_string())?,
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
        locked,
        lock_phase,
        wm_layout: wm_layout.ok_or_else(|| "missing wm_layout".to_string())?,
        wm_gaps_in: wm_gaps_in.ok_or_else(|| "missing wm_gaps_in".to_string())?,
        wm_gaps_out: wm_gaps_out.ok_or_else(|| "missing wm_gaps_out".to_string())?,
        wm_border_size: wm_border_size.ok_or_else(|| "missing wm_border_size".to_string())?,
        decoration_rounding: decoration_rounding
            .ok_or_else(|| "missing decoration_rounding".to_string())?,
        animations_enabled: animations_enabled
            .ok_or_else(|| "missing animations_enabled".to_string())?,
        decoration_blur: decoration_blur.ok_or_else(|| "missing decoration_blur".to_string())?,
        decoration_shadow: decoration_shadow
            .ok_or_else(|| "missing decoration_shadow".to_string())?,
        misc_disable_autoreload: misc_disable_autoreload
            .ok_or_else(|| "missing misc_disable_autoreload".to_string())?,
        debug_suppress_errors: debug_suppress_errors
            .ok_or_else(|| "missing debug_suppress_errors".to_string())?,
        keymap_layout,
        keymap_variant,
        usable_area: usable_area.ok_or_else(|| "missing usable_area".to_string())?,
        layers,
        windows,
        windows_total,
        truncated,
    })
}
