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
/// Largest accepted Lua dispatch function source (the pinned Dock function is
/// 185 bytes).
pub const MAX_DISPATCH_FUNCTION_BYTES: usize = 512;
pub const MAX_EVAL_LUA_BYTES: usize = 2048;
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
    /// Hyprland internal layout fullscreen mode: 0 none, 1 maximized, 2 fullscreen.
    pub fullscreen: u8,
    /// Hyprland client xdg fullscreen mode: 0 none, 1 maximized, 2 fullscreen.
    pub fullscreen_client: u8,
    pub pinned: bool,
    /// Verified peer process id for the owning connection (0 unknown).
    pub pid: u32,
    pub tags: Vec<String>,
    /// Effective `(active, inactive)` opacity in thousandths (`0..=1000`).
    pub opacity_active_milli: u16,
    pub opacity_inactive_milli: u16,
    pub opaque: bool,
}

fn window_mut<'a>(
    windows: &'a mut [WindowEntry],
    key: &str,
    what: &'static str,
) -> Result<&'a mut WindowEntry, StateError> {
    windows
        .iter_mut()
        .find(|window| window.key == key)
        .ok_or(StateError::fixed(what))
}

fn split_fields<'a>(
    value: &'a str,
    len: usize,
    what: &'static str,
) -> Result<Vec<&'a str>, StateError> {
    let fields: Vec<&str> = value.split(',').collect();
    if fields.len() != len {
        return Err(StateError::new("malformed ", what, ""));
    }
    Ok(fields)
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

/// Replace control characters (and optionally commas) with spaces and bound
/// the result to `max` UTF-8 bytes without splitting a character.
pub fn bounded_clean_text(value: &str, max: usize, comma_to_space: bool) -> String {
    let mut out = String::new();
    for ch in value.chars() {
        let mapped = if ch.is_control() || (comma_to_space && ch == ',') {
            ' '
        } else {
            ch
        };
        let mut buf = [0u8; 4];
        let encoded = mapped.encode_utf8(&mut buf);
        if out.len().saturating_add(encoded.len()) > max {
            break;
        }
        out.push(mapped);
    }
    out
}

pub fn json_string(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    push_json_string(&mut out, value);
    out
}

pub fn bounded_utf8(value: &str, max_bytes: usize) -> &str {
    if value.len() <= max_bytes {
        return value;
    }
    let mut end = max_bytes;
    while end > 0 && !value.is_char_boundary(end) {
        end -= 1;
    }
    &value[..end]
}

/// Reserved pseudo-keycodes shared with the authority for pointer bind chords:
/// left/right buttons (`mouse:272`/`mouse:273`) and vertical wheel
/// (`mouse_down`/`mouse_up`). They sit above Linux input `KEY_MAX` (0x2ff) inside
/// the validated 10-bit keycode range and never match physical keyboard input.
pub const KEYCODE_MOUSE_LEFT: u32 = 0x3fb;
pub const KEYCODE_MOUSE_RIGHT: u32 = 0x3fc;
pub const KEYCODE_MOUSE_DOWN: u32 = 0x3fd;
pub const KEYCODE_MOUSE_UP: u32 = 0x3fe;
pub const MOD_SHIFT: u32 = 1 << 0;
pub const MOD_CONTROL: u32 = 1 << 2;
pub const MOD_ALT: u32 = 1 << 3;
pub const MOD_SUPER: u32 = 1 << 6;
pub const MOD_ALLOWED_MASK: u32 = MOD_SHIFT | MOD_CONTROL | MOD_ALT | MOD_SUPER;

pub fn is_pointer_button_keycode(keycode: u32) -> bool {
    matches!(keycode, KEYCODE_MOUSE_LEFT | KEYCODE_MOUSE_RIGHT)
}

pub fn is_pointer_pseudo_keycode(keycode: u32) -> bool {
    is_pointer_button_keycode(keycode) || matches!(keycode, KEYCODE_MOUSE_DOWN | KEYCODE_MOUSE_UP)
}

const MAX_EVDEV_KEYCODE: u32 = 0x3ff;

pub fn supported_keycode(keycode: u32) -> bool {
    (1..=MAX_EVDEV_KEYCODE).contains(&keycode)
}

pub fn parse_modifier(token: &str) -> Option<u32> {
    match token.to_ascii_uppercase().as_str() {
        "SUPER" | "LOGO" | "WIN" | "MOD4" | "SUPER_L" | "SUPER_R" => Some(MOD_SUPER),
        "SHIFT" => Some(MOD_SHIFT),
        "CTRL" | "CONTROL" | "CTRL_L" | "CTRL_R" => Some(MOD_CONTROL),
        "ALT" | "MOD1" | "ALT_L" | "ALT_R" => Some(MOD_ALT),
        _ => None,
    }
}

pub fn parse_key_token(token: &str) -> Option<u32> {
    let lower = token.to_ascii_lowercase();
    if let Some(raw) = lower.strip_prefix("code:") {
        if raw.is_empty() || !raw.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let xkb: u32 = raw.parse().ok()?;
        if xkb < 8 {
            return None;
        }
        let keycode = xkb - 8;
        if is_pointer_pseudo_keycode(keycode) {
            return None;
        }
        return supported_keycode(keycode).then_some(keycode);
    }
    if let Some(raw) = lower.strip_prefix("mouse:") {
        return match raw {
            "272" => Some(KEYCODE_MOUSE_LEFT),
            "273" => Some(KEYCODE_MOUSE_RIGHT),
            _ => None,
        };
    }
    let upper = token.to_ascii_uppercase();
    if upper == "MOUSE_DOWN" {
        return Some(KEYCODE_MOUSE_DOWN);
    }
    if upper == "MOUSE_UP" {
        return Some(KEYCODE_MOUSE_UP);
    }
    if upper.len() == 1 {
        let ch = upper.as_bytes()[0];
        for (row, base) in [
            (&b"1234567890"[..], 2),
            (&b"QWERTYUIOP"[..], 16),
            (&b"ASDFGHJKL"[..], 30),
            (&b"ZXCVBNM"[..], 44),
        ] {
            if let Some(index) = row.iter().position(|&key| key == ch) {
                return Some(base + index as u32);
            }
        }
        return None;
    }
    let keycode = NAMED_KEYS.split(' ').find_map(|pair| {
        let (name, code) = pair.split_once('=')?;
        (name == upper).then(|| code.parse::<u32>().ok())?
    })?;
    supported_keycode(keycode).then_some(keycode)
}

const NAMED_KEYS: &str = concat!(
    "RETURN=28 ENTER=28 ESCAPE=1 ESC=1 TAB=15 BACKSPACE=14 SPACE=57 LEFT=105 RIGHT=106 ",
    "UP=103 DOWN=108 COMMA=51 PERIOD=52 DOT=52 SLASH=53 MINUS=12 EQUAL=13 GRAVE=41 ",
    "BACKSLASH=43 SEMICOLON=39 APOSTROPHE=40 DELETE=111 DEL=111 INSERT=110 INS=110 ",
    "HOME=102 END=107 PAGEUP=104 PAGE_UP=104 PRIOR=104 PAGEDOWN=109 PAGE_DOWN=109 NEXT=109 ",
    "PRINT=99 PRINTSCREEN=99 SYSRQ=99 PAUSE=119 MENU=127 COMPOSE=127 NUMLOCK=69 ",
    "NUM_LOCK=69 SCROLLLOCK=70 SCROLL_LOCK=70 F1=59 F2=60 F3=61 F4=62 F5=63 F6=64 ",
    "F7=65 F8=66 F9=67 F10=68 F11=87 F12=88 XF86AUDIORAISEVOLUME=115 ",
    "XF86AUDIOLOWERVOLUME=114 XF86AUDIOMUTE=113 XF86AUDIOMICMUTE=248 XF86AUDIOPLAY=164 ",
    "XF86AUDIOPAUSE=201 XF86AUDIONEXT=163 XF86AUDIOPREV=165 XF86AUDIOSTOP=166 ",
    "XF86MONBRIGHTNESSUP=225 XF86MONBRIGHTNESSDOWN=224 XF86KBDBRIGHTNESSUP=230 ",
    "XF86KBDBRIGHTNESSDOWN=229 XF86KBDLIGHTONOFF=228 XF86TOUCHPADTOGGLE=530 ",
    "XF86TOUCHPADON=531 XF86TOUCHPADOFF=532 XF86CALCULATOR=140 XF86DISPLAY=227 ",
    "XF86EJECT=161 XF86POWEROFF=116"
);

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
    pub dpms_status: bool,
    /// Truthful Hyprland status backend token: `wayland`, `error` or `drm`.
    pub backend: String,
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
    hex_bytes(value.as_bytes())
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkspaceMode {
    Dwindle,
    Floating,
    Scrolling,
}

impl WorkspaceMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Dwindle => "dwindle",
            Self::Floating => "floating",
            Self::Scrolling => "scrolling",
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

fn mapped_layers(snapshot: &Snapshot) -> BTreeMap<&str, &LayerEntry> {
    snapshot
        .layers
        .iter()
        .filter(|layer| layer.mapped)
        .map(|layer| (layer.key.as_str(), layer))
        .collect()
}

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
    let layer_event = |kind: EventKind, namespace: &str, key: &str| {
        let mut event = event(kind, None, None, true);
        event.layer = Some((namespace.to_string(), key.to_string()));
        event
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
            events.push(layer_event(EventKind::LayerClosed, &namespace, &key));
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
    let previous_layers = mapped_layers(previous);
    let next_layers = mapped_layers(next);
    for (key, old) in &previous_layers {
        if next_layers
            .get(key)
            .is_none_or(|new| new.namespace != old.namespace)
        {
            events.push(layer_event(
                EventKind::LayerClosed,
                &old.namespace,
                &old.key,
            ));
        }
    }
    for (key, new) in &next_layers {
        if previous_layers
            .get(key)
            .is_none_or(|old| old.namespace != new.namespace)
        {
            events.push(layer_event(
                EventKind::LayerOpened,
                &new.namespace,
                &new.key,
            ));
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

#[derive(Clone, Copy)]
pub struct StateError {
    prefix: &'static str,
    label: &'static str,
    suffix: &'static str,
}

impl StateError {
    const fn new(prefix: &'static str, label: &'static str, suffix: &'static str) -> Self {
        Self {
            prefix,
            label,
            suffix,
        }
    }

    const fn fixed(text: &'static str) -> Self {
        Self::new("", text, "")
    }

    const fn invalid(what: &'static str) -> Self {
        Self::new("invalid ", what, "")
    }

    const fn out_of_range(what: &'static str) -> Self {
        Self::new("", what, " out of range")
    }

    const fn non_zero(what: &'static str) -> Self {
        Self::new("", what, " must be non-zero")
    }

    fn text(self) -> String {
        format!("{}{}{}", self.prefix, self.label, self.suffix)
    }
}

fn parse_u64_digits(value: &str, max_len: usize, what: &'static str) -> Result<u64, StateError> {
    if value.is_empty() || value.len() > max_len || !value.bytes().all(|b| b.is_ascii_digit()) {
        return Err(StateError::invalid(what));
    }
    value.parse::<u64>().map_err(|_| StateError::invalid(what))
}

pub fn parse_u32_digits(value: &str, max: u32, what: &'static str) -> Result<u32, StateError> {
    if value.is_empty() || value.len() > 10 || !value.bytes().all(|b| b.is_ascii_digit()) {
        return Err(StateError::invalid(what));
    }
    let parsed: u32 = value.parse().map_err(|_| StateError::invalid(what))?;
    if parsed > max {
        return Err(StateError::out_of_range(what));
    }
    Ok(parsed)
}

fn nonzero_u32(value: &str, max: u32, what: &'static str) -> Result<u32, StateError> {
    match parse_u32_digits(value, max, what)? {
        0 => Err(StateError::non_zero(what)),
        parsed => Ok(parsed),
    }
}

fn nonzero_u64(value: &str, max_len: usize, what: &'static str) -> Result<u64, StateError> {
    match parse_u64_digits(value, max_len, what)? {
        0 => Err(StateError::non_zero(what)),
        parsed => Ok(parsed),
    }
}

pub fn parse_i32_signed(value: &str, max: u32, what: &'static str) -> Result<i32, StateError> {
    let magnitude = parse_u32_digits(value.strip_prefix('-').unwrap_or(value), max, what)? as i32;
    let sign = if value.starts_with('-') { -1 } else { 1 };
    Ok(sign * magnitude)
}

pub fn parse_bool01(value: &str, what: &'static str) -> Result<bool, StateError> {
    match value {
        "0" => Ok(false),
        "1" => Ok(true),
        _ => Err(StateError::new("invalid ", what, " flag")),
    }
}

pub fn validate_key(value: &str) -> Result<String, StateError> {
    if value.is_empty() || value.len() > MAX_KEY_BYTES {
        return Err(StateError::fixed("invalid surface key length"));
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
        return Err(StateError::fixed("invalid surface key"));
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

pub fn validate_token(value: &str, max: usize, what: &'static str) -> Result<String, StateError> {
    if value.is_empty()
        || value.len() > max
        || !value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b':'))
    {
        return Err(StateError::invalid(what));
    }
    Ok(value.to_string())
}

fn validate_layout_value(
    value: &str,
    allow_empty: bool,
    what: &'static str,
) -> Result<String, StateError> {
    if (!allow_empty && value.is_empty())
        || value.len() > 32
        || !value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
    {
        return Err(StateError::invalid(what));
    }
    Ok(value.to_string())
}

/// Closed multiline Lua dispatch function source byte set: printable ASCII
/// plus embedded newlines/tabs only.
pub fn dispatch_function_byte(byte: u8) -> bool {
    (0x20..=0x7e).contains(&byte) || byte == b'\n' || byte == b'\t'
}

/// Closed multiline Lua dispatch function source (pinned Omarchy Dock shape):
/// trimmed `function(` .. `end` within the byte bound. Shared by the hypr
/// request classifier and the private eval request so both boundaries accept
/// exactly the same source text.
pub fn valid_dispatch_function(source: &str) -> Option<&str> {
    let trimmed = source.trim_matches([' ', '\n', '\t']);
    let ok = trimmed.len() <= MAX_DISPATCH_FUNCTION_BYTES
        && trimmed.starts_with("function(")
        && trimmed.ends_with("end")
        && trimmed.bytes().all(dispatch_function_byte);
    let before_end = trimmed.as_bytes().get(trimmed.len().wrapping_sub(4));
    (ok && before_end.is_some_and(|byte| !byte.is_ascii_alphanumeric() && *byte != b'_'))
        .then_some(trimmed)
}

/// Bounded general Lua eval source: printable ASCII plus LF/TAB, non-blank
/// trimmed, at most `MAX_EVAL_LUA_BYTES`. Shared by the hyprctl shim and the
/// private eval request so both boundaries accept exactly the same source.
pub fn valid_lua_eval_source(source: &str) -> Option<&str> {
    let trimmed = source.trim_matches([' ', '\n', '\t']);
    (!trimmed.is_empty()
        && trimmed.len() <= MAX_EVAL_LUA_BYTES
        && trimmed.bytes().all(dispatch_function_byte))
    .then_some(trimmed)
}

pub fn hex_bytes(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        use std::fmt::Write as _;
        let _ = write!(out, "{byte:02x}");
    }
    out
}

pub fn hex_val(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

pub fn hex_pairs(value: &str) -> Option<Vec<u8>> {
    if !value.len().is_multiple_of(2) {
        return None;
    }
    let raw = value.as_bytes();
    let mut bytes = Vec::with_capacity(raw.len() / 2);
    let mut i = 0;
    while i < raw.len() {
        let hi = hex_val(raw[i])?;
        let lo = hex_val(raw[i + 1])?;
        bytes.push((hi << 4) | lo);
        i += 2;
    }
    Some(bytes)
}

pub fn decode_hex_text(value: &str, max_bytes: usize) -> Result<String, StateError> {
    if !value.len().is_multiple_of(2) || value.len() > max_bytes.saturating_mul(2) {
        return Err(StateError::fixed("invalid hex text length"));
    }
    let bytes = hex_pairs(value).ok_or(StateError::fixed("invalid hex text"))?;
    let text = String::from_utf8(bytes).map_err(|_| StateError::fixed("hex text is not utf-8"))?;
    if text.chars().any(char::is_control) {
        return Err(StateError::fixed("hex text contains control characters"));
    }
    Ok(text)
}

/// Parse the bounded `omarchy-state` response including output/session/window
/// metadata. Rejects oversized or malformed input; unknown bounded keys are
/// ignored for forward compatibility.
pub fn parse_state_response(response: &str) -> Result<Snapshot, String> {
    parse_state_response_inner(response).map_err(StateError::text)
}

fn parse_state_response_inner(response: &str) -> Result<Snapshot, StateError> {
    if response.len() > MAX_STATE_RESPONSE_BYTES {
        return Err(StateError::fixed("state response too large"));
    }
    if !response.starts_with("ok\n") {
        return Err(StateError::fixed("missing ok header"));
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
    let mut dpms_status: Option<bool> = None;
    let mut backend: Option<String> = None;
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
    let u32v = |v: &str, max: u32, what: &'static str| parse_u32_digits(v, max, what);
    let u64v = |v: &str, max: usize, what: &'static str| parse_u64_digits(v, max, what);
    let b01 = |v: &str, what: &'static str| parse_bool01(v, what);
    let nz32 = |v: &str, max: u32, what: &'static str| nonzero_u32(v, max, what);
    let tok = |v: &str, max: usize, what: &'static str| validate_token(v, max, what);
    let layout_opt = |v: &str, allow_empty: bool, what: &'static str| {
        Ok(if v == "-" {
            None
        } else {
            Some(validate_layout_value(v, allow_empty, what)?)
        })
    };

    for line in response.lines().skip(1) {
        lines += 1;
        if lines > MAX_STATE_LINES {
            return Err(StateError::fixed("state response has too many lines"));
        }
        if line.is_empty() {
            continue;
        }
        if saw_end {
            return Err(StateError::fixed("state response has data after end"));
        }
        if line == "end" {
            if pending_meta.is_some() {
                return Err(StateError::fixed("window missing window_meta"));
            }
            saw_end = true;
            continue;
        }
        if line.len() > MAX_LINE_BYTES {
            return Err(StateError::fixed("state line too long"));
        }
        let Some((key, value)) = line.split_once('=') else {
            return Err(StateError::fixed("malformed state line"));
        };
        if key.is_empty() || key.len() > 48 || value.len() > MAX_LINE_BYTES {
            return Err(StateError::fixed("malformed state key/value"));
        }
        if key != "window_meta" && pending_meta.is_some() {
            return Err(StateError::fixed("window missing window_meta"));
        }
        if key != "window_tags" {
            post_meta = None;
        }
        match key {
            "v" => version = Some(parse_u32_digits(value, 16, "version")?),
            "state_generation" => generation = Some(u64v(value, 20, "state_generation")?),
            "session_id" => session_id = Some(tok(value, MAX_TOKEN_BYTES, "session_id")?),
            "pid" => pid = Some(nz32(value, u32::MAX, "pid")?),
            "wl_socket" => wl_socket = Some(tok(value, MAX_TOKEN_BYTES, "wl_socket")?),
            "session_time" => session_time = Some(u32v(value, u32::MAX, "session_time")?),
            "output_name" => output_name = Some(tok(value, MAX_TOKEN_BYTES, "output_name")?),
            "output_width" => output_width = Some(nz32(value, MAX_DIM, "output width")?),
            "output_height" => output_height = Some(nz32(value, MAX_DIM, "output height")?),
            "output_scale" => output_scale = Some(nz32(value, 16, "output scale")?),
            "wm" => wm = Some(b01(value, "wm")?),
            "workspace" => workspace = Some(nz32(value, MAX_WORKSPACES, "workspace")?),
            "workspace_count" => {
                workspace_count = Some(nz32(value, MAX_WORKSPACES, "workspace_count")?)
            }
            "workspace_entry" => {
                if workspaces.len() >= MAX_WORKSPACES as usize {
                    return Err(StateError::fixed("too many workspace entries"));
                }
                let fields: Vec<&str> = value.split(',').collect();
                if fields.len() != 3 && fields.len() != 4 {
                    return Err(StateError::fixed("malformed workspace_entry"));
                }
                let id = nonzero_u32(fields[0], MAX_WORKSPACES, "workspace id")?;
                let active = parse_bool01(fields[1], "workspace active")?;
                let windows =
                    parse_u32_digits(fields[2], MAX_WORKSPACE_WINDOWS, "workspace windows")?;
                let layout = match fields.get(3).copied().unwrap_or("dwindle") {
                    "dwindle" => "dwindle",
                    "scrolling" => "scrolling",
                    _ => return Err(StateError::fixed("invalid workspace layout")),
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
                    return Err(StateError::fixed("too many special workspaces"));
                }
                let fields = split_fields(value, 4, "special_entry")?;
                let workspace = parse_u32_digits(fields[0], MAX_WORKSPACES, "special workspace")?;
                if !valid_special_name(fields[1]) {
                    return Err(StateError::fixed("invalid special workspace name"));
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
                })
            }
            "focus_app_hex" | "focus_title_hex" => {
                let _ = decode_hex_text(value, MAX_LABEL_BYTES)?;
            }
            "pointer_x" => pointer_x = Some(parse_i32_signed(value, MAX_POINTER, "pointer x")?),
            "pointer_y" => pointer_y = Some(parse_i32_signed(value, MAX_POINTER, "pointer y")?),
            "locked" => locked = Some(b01(value, "locked")?),
            "lock_phase" => {
                if !matches!(value, "unlocked" | "engaging" | "locked" | "lost") {
                    return Err(StateError::fixed("invalid lock_phase"));
                }
                lock_phase = Some(value.to_string());
            }
            "dpms_status" => dpms_status = Some(parse_bool01(value, "dpms_status")?),
            "backend" => {
                if !matches!(value, "wayland" | "error" | "drm") {
                    return Err(StateError::fixed("invalid backend"));
                }
                backend = Some(value.to_string());
            }
            "wm_layout" => wm_layout = Some(tok(value, 32, "wm_layout")?),
            "wm_gaps_in" => wm_gaps_in = Some(u32v(value, 100, "wm gaps_in")?),
            "wm_gaps_out" => wm_gaps_out = Some(u32v(value, 100, "wm gaps_out")?),
            "wm_border_size" => wm_border_size = Some(u32v(value, 20, "wm border_size")?),
            "decoration_rounding" => {
                decoration_rounding = Some(u32v(value, 100, "decoration rounding")?)
            }
            "animations_enabled" => animations_enabled = Some(b01(value, "animations_enabled")?),
            "decoration_blur" => decoration_blur = Some(b01(value, "decoration_blur")?),
            "decoration_shadow" => decoration_shadow = Some(b01(value, "decoration_shadow")?),
            "misc_disable_autoreload" => {
                misc_disable_autoreload = Some(b01(value, "misc_disable_autoreload")?)
            }
            "debug_suppress_errors" => {
                debug_suppress_errors = Some(b01(value, "debug_suppress_errors")?)
            }
            "keymap_layout" => keymap_layout = Some(layout_opt(value, false, "keymap_layout")?),
            "keymap_variant" => keymap_variant = Some(layout_opt(value, true, "keymap_variant")?),
            "usable_area" => {
                let fields = split_fields(value, 4, "usable_area")?;
                let x = parse_u32_digits(fields[0], MAX_DIM, "usable x")? as i32;
                let y = parse_u32_digits(fields[1], MAX_DIM, "usable y")? as i32;
                let width = parse_u32_digits(fields[2], MAX_DIM, "usable width")?;
                let height = parse_u32_digits(fields[3], MAX_DIM, "usable height")?;
                usable_area = Some((x, y, width, height));
            }
            "layer" => {
                if layers.len() >= MAX_LAYERS {
                    return Err(StateError::fixed("too many layer entries"));
                }
                let fields = split_fields(value, 10, "layer entry")?;
                let key = validate_key(fields[0])?;
                if layers.iter().any(|layer| layer.key == key) {
                    return Err(StateError::fixed("duplicate layer key"));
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
                    return Err(StateError::fixed("layer onscreen without mapped"));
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
                let fields = split_fields(value, 2, "layer_pid")?;
                let key = validate_key(fields[0])?;
                let pid = parse_u32_digits(fields[1], u32::MAX, "layer pid")?;
                let layer = layers
                    .iter_mut()
                    .find(|layer| layer.key == key)
                    .ok_or(StateError::fixed("layer_pid unknown layer"))?;
                layer.pid = pid;
            }
            "window" => {
                if windows.len() >= MAX_WINDOWS {
                    return Err(StateError::fixed("too many window entries"));
                }
                let fields = split_fields(value, 10, "window entry")?;
                let key = validate_key(fields[0])?;
                let ws = nonzero_u32(fields[1], MAX_WORKSPACES, "window workspace")?;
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
                    fullscreen_client: 0,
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
                    return Err(StateError::fixed("window_meta without window"));
                };
                let fields = split_fields(value, 5, "window_meta")?;
                if fields[0] != pending_key {
                    return Err(StateError::fixed("window_meta key mismatch"));
                }
                let id: u64 = nonzero_u64(fields[1], 20, "window_meta id")?;
                if windows.iter().any(|window| window.id == id) {
                    return Err(StateError::fixed("duplicate window_meta id"));
                }
                let window = &mut windows[index];
                window.id = id;
                window.floating = parse_bool01(fields[2], "window floating")?;
                window.fullscreen = parse_u32_digits(fields[3], 2, "window fullscreen mode")? as u8;
                window.fullscreen_client =
                    parse_u32_digits(fields[4], 2, "window fullscreen client mode")? as u8;
                post_meta = Some(index);
            }
            "window_tags" => {
                let Some(index) = post_meta.take() else {
                    return Err(StateError::fixed("window_tags without window_meta"));
                };
                let fields: Vec<&str> = value.split(',').collect();
                if fields.first().copied() != Some(windows[index].key.as_str()) {
                    return Err(StateError::fixed("window_tags key mismatch"));
                }
                let mut tags = Vec::new();
                let mut total = 0usize;
                for tag in fields.iter().skip(1) {
                    if !valid_window_tag(tag) {
                        return Err(StateError::fixed("invalid window tag"));
                    }
                    if tags.len() >= 8 || total.saturating_add(tag.len()) > 120 {
                        return Err(StateError::fixed("window tags out of range"));
                    }
                    if !tags.iter().any(|existing| existing == tag) {
                        tags.push(tag.to_string());
                        total += tag.len();
                    }
                }
                windows[index].tags = tags;
            }
            "window_pin" => {
                let fields = split_fields(value, 2, "window_pin")?;
                let pinned = b01(fields[1], "window pinned")?;
                let window = window_mut(
                    &mut windows,
                    &validate_key(fields[0])?,
                    "window_pin unknown window",
                )?;
                window.pinned = pinned;
            }
            "window_opacity" => {
                let fields = split_fields(value, 4, "window_opacity")?;
                let active = u32v(fields[1], 1000, "window opacity")? as u16;
                let inactive = u32v(fields[2], 1000, "window opacity")? as u16;
                let opaque = b01(fields[3], "window opaque")?;
                let window = window_mut(
                    &mut windows,
                    &validate_key(fields[0])?,
                    "window_opacity unknown window",
                )?;
                window.opacity_active_milli = active;
                window.opacity_inactive_milli = inactive;
                window.opaque = opaque;
            }
            "window_pid" => {
                let fields = split_fields(value, 2, "window_pid")?;
                let pid = u32v(fields[1], u32::MAX, "window pid")?;
                let window = window_mut(
                    &mut windows,
                    &validate_key(fields[0])?,
                    "window_pid unknown window",
                )?;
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
        return Err(StateError::fixed("window missing window_meta"));
    }
    if !saw_end {
        return Err(StateError::fixed("missing end marker"));
    }
    let version = version.ok_or(StateError::fixed("missing version"))?;
    if version != 1 {
        return Err(StateError::fixed("unsupported version"));
    }
    let workspace_count = workspace_count.ok_or(StateError::fixed("missing workspace_count"))?;
    let workspace = workspace.ok_or(StateError::fixed("missing workspace"))?;
    if workspace > workspace_count {
        return Err(StateError::fixed("workspace out of range"));
    }
    if workspaces.len() != workspace_count as usize {
        return Err(StateError::fixed("workspace_entry count mismatch"));
    }
    let mut active_entries = 0usize;
    for (index, entry) in workspaces.iter().enumerate() {
        if entry.id != index as u32 + 1 {
            return Err(StateError::fixed("workspace ids must be contiguous from 1"));
        }
        if entry.active {
            active_entries += 1;
        }
        if entry.active != (entry.id == workspace) {
            return Err(StateError::fixed("workspace active mismatch"));
        }
    }
    if active_entries != 1 {
        return Err(StateError::fixed("exactly one active workspace required"));
    }
    let mut active_special = 0usize;
    for (index, special) in specials.iter().enumerate() {
        if special.workspace != workspace_count + index as u32 + 1 {
            return Err(StateError::fixed(
                "special workspace ids must follow normal workspaces",
            ));
        }
        if special.active {
            active_special += 1;
        }
    }
    if active_special > 1 {
        return Err(StateError::fixed(
            "at most one active special workspace required",
        ));
    }
    for window in &windows {
        if window.workspace > workspace_count
            && !specials
                .iter()
                .any(|special| special.workspace == window.workspace)
        {
            return Err(StateError::fixed(
                "window references unknown special workspace",
            ));
        }
    }
    let emitted = windows_emitted.ok_or(StateError::fixed("missing windows_emitted"))?;
    if emitted as usize != windows.len() {
        return Err(StateError::fixed("windows_emitted mismatch"));
    }
    let windows_total = windows_total.ok_or(StateError::fixed("missing windows_total"))?;
    let truncated = truncated.ok_or(StateError::fixed("missing truncated"))?;
    let locked = locked.ok_or(StateError::fixed("missing locked"))?;
    let lock_phase = lock_phase.ok_or(StateError::fixed("missing lock_phase"))?;
    if locked != (lock_phase != "unlocked") {
        return Err(StateError::fixed("locked flag disagrees with lock_phase"));
    }
    let dpms_status = dpms_status.ok_or(StateError::fixed("missing dpms_status"))?;
    let backend = backend.ok_or(StateError::fixed("missing backend"))?;
    let keymap_layout = keymap_layout.ok_or(StateError::fixed("missing keymap_layout"))?;
    let keymap_variant = keymap_variant.ok_or(StateError::fixed("missing keymap_variant"))?;
    if keymap_layout.is_none() != keymap_variant.is_none() {
        return Err(StateError::fixed("keymap layout/variant unknown mismatch"));
    }
    Ok(Snapshot {
        generation: generation.unwrap_or(0),
        session_id: session_id.ok_or(StateError::fixed("missing session_id"))?,
        pid: pid.ok_or(StateError::fixed("missing pid"))?,
        wl_socket: wl_socket.ok_or(StateError::fixed("missing wl_socket"))?,
        session_time: session_time.ok_or(StateError::fixed("missing session_time"))?,
        output_name: output_name.ok_or(StateError::fixed("missing output_name"))?,
        output_width: output_width.ok_or(StateError::fixed("missing output_width"))?,
        output_height: output_height.ok_or(StateError::fixed("missing output_height"))?,
        output_scale: output_scale.ok_or(StateError::fixed("missing output_scale"))?,
        wm: wm.ok_or(StateError::fixed("missing wm"))?,
        workspace,
        workspace_count,
        workspaces,
        specials,
        focus: focus.ok_or(StateError::fixed("missing focus_key"))?,
        pointer_x: pointer_x.ok_or(StateError::fixed("missing pointer_x"))?,
        pointer_y: pointer_y.ok_or(StateError::fixed("missing pointer_y"))?,
        locked,
        lock_phase,
        dpms_status,
        backend,
        wm_layout: wm_layout.ok_or(StateError::fixed("missing wm_layout"))?,
        wm_gaps_in: wm_gaps_in.ok_or(StateError::fixed("missing wm_gaps_in"))?,
        wm_gaps_out: wm_gaps_out.ok_or(StateError::fixed("missing wm_gaps_out"))?,
        wm_border_size: wm_border_size.ok_or(StateError::fixed("missing wm_border_size"))?,
        decoration_rounding: decoration_rounding
            .ok_or(StateError::fixed("missing decoration_rounding"))?,
        animations_enabled: animations_enabled
            .ok_or(StateError::fixed("missing animations_enabled"))?,
        decoration_blur: decoration_blur.ok_or(StateError::fixed("missing decoration_blur"))?,
        decoration_shadow: decoration_shadow
            .ok_or(StateError::fixed("missing decoration_shadow"))?,
        misc_disable_autoreload: misc_disable_autoreload
            .ok_or(StateError::fixed("missing misc_disable_autoreload"))?,
        debug_suppress_errors: debug_suppress_errors
            .ok_or(StateError::fixed("missing debug_suppress_errors"))?,
        keymap_layout,
        keymap_variant,
        usable_area: usable_area.ok_or(StateError::fixed("missing usable_area"))?,
        layers,
        windows,
        windows_total,
        truncated,
    })
}
