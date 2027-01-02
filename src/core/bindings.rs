//! Pure typed native keybinding records for the opt-in authority WM.
//!
//! The persistent authority owns the active binding table. Configuration is
//! translated outside the authority by the external compatibility adapter and
//! installed atomically as validated records:
//!
//! - chord: XKB modifier mask (Shift/Control/Alt/Super) plus a Linux input
//!   keycode supported by the authority's static keymap;
//! - action: a closed enum of native WM commands, a bounded opaque alias
//!   token that the authority forwards asynchronously to the adapter, or a
//!   bounded global-shortcut target (`app_id:name`) triggered in the authority.
//!
//! No Lua, command string, shell text or arbitrary dispatch is represented
//! here. When no configured table is installed the hardcoded `Alt` defaults
//! are active. Installing a validated configured table atomically REPLACES the
//! default table entirely (defaults are disabled); unbound chords pass through
//! to the focused client. A failed/rejected installation or adapter loss keeps
//! the last-known-good configured table (or defaults if none was ever
//! installed). Duplicate chords inside one installation are rejected.
#![deny(unsafe_code)]

use std::collections::BTreeMap;

use super::input::MAX_KEYCODE;
use super::wm::{
    Direction, SpecialWorkspaceName, WmCommand, MAX_GROUP_MEMBERS, MAX_RESIZE_PIXELS, MOD_ALT,
    MOD_CONTROL, MOD_SHIFT, WORKSPACE_COUNT,
};
use super::{reject_if, sort};

/// XKB `Mod4` (Super/Logo) modifier bit as delivered in depressed modifiers.
pub const MOD_SUPER: u32 = 1 << 6;
/// Modifier bits accepted in validated binding chords.
pub const MOD_ALLOWED_MASK: u32 = MOD_SHIFT | MOD_CONTROL | MOD_ALT | MOD_SUPER;

/// Reserved pseudo-keycodes for pointer binding chords (left/right buttons and
/// vertical wheel). They sit above the Linux input `KEY_MAX` (0x2ff) inside the
/// validated 10-bit keycode range. Physical key events never match these
/// codes; pointer button events match only the button codes and vertical
/// pointer axis events match only the wheel codes.
pub const KEYCODE_MOUSE_LEFT: u32 = 0x3fb;
pub const KEYCODE_MOUSE_RIGHT: u32 = 0x3fc;
pub const KEYCODE_MOUSE_DOWN: u32 = 0x3fd;
pub const KEYCODE_MOUSE_UP: u32 = 0x3fe;

/// Bounded number of installed configured binding records.
pub const MAX_BINDINGS: usize = 1024;
/// Bounded declaration-order native command sequence for shared stock chords.
pub const MAX_NATIVE_SEQUENCE: usize = 4;
/// Bounded opaque adapter dispatch alias length (ASCII token).
pub const MAX_ALIAS_BYTES: usize = 64;
/// Bounded global-shortcut target (`app_id:name`) length and part limits.
pub const MAX_GLOBAL_TARGET_BYTES: usize = MAX_GLOBAL_TARGET_PART_BYTES * 2 + 1;
pub const MAX_GLOBAL_TARGET_PART_BYTES: usize = 128;
impl BindingAction {
    /// Whether this is an authority-native action (WM command, ordered chord
    /// sequence, or interactive pointer drag/resize), not an adapter alias.
    pub fn is_native(&self) -> bool {
        matches!(
            self,
            Self::Native(_) | Self::NativeSequence(_) | Self::WindowDrag | Self::WindowResize
        )
    }
}

/// Bounded per-binding display metadata (never command/expression text).
pub const MAX_BIND_LABEL_BYTES: usize = 64;
pub const MAX_BIND_DESCRIPTION_BYTES: usize = 256;
/// Bounded binding option bits. Only alias/global actions may carry them.
pub const BINDING_OPTION_LOCKED: u8 = 1;
pub const BINDING_OPTION_REPEATING: u8 = 2;
pub const BINDING_OPTION_NON_CONSUMING: u8 = 4;
/// Exact stock `{ mouse = true }` option on pointer-button native actions.
pub const BINDING_OPTION_MOUSE: u8 = 8;
pub const BINDING_OPTIONS_MASK: u8 = BINDING_OPTION_LOCKED
    | BINDING_OPTION_REPEATING
    | BINDING_OPTION_NON_CONSUMING
    | BINDING_OPTION_MOUSE;

/// Closed native action plus adapter alias and global-shortcut actions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BindingAction {
    Native(WmCommand),
    /// Bounded declaration-order native sequence for chords shared by two
    /// pinned stock bindings (order preserved exactly as declared).
    NativeSequence(Vec<WmCommand>),
    /// Native interactive pointer drag of a floating window (Hyprland
    /// `hl.dsp.window.drag()` with `{ mouse = true }`).
    WindowDrag,
    /// Native interactive pointer resize of a floating window (Hyprland
    /// `hl.dsp.window.resize()` with `{ mouse = true }`).
    WindowResize,
    DispatchAlias(String),
    GlobalShortcut(String),
}

/// One validated configured keybinding record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BindingRecord {
    pub keycode: u32,
    pub modifiers: u32,
    pub action: BindingAction,
    pub options: u8,
}

/// Bounded opaque display metadata installed beside a binding record.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BindingLabel {
    pub key_label: String,
    pub description: String,
}

/// Validation/installation failure reasons (bounded labels for IPC/status).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BindError {
    TooManyBindings,
    DuplicateChord,
    InvalidModifiers,
    InvalidKeycode,
    InvalidAction,
    InvalidAlias,
    InvalidGlobal,
    InvalidWorkspace,
    InvalidOptions,
}

impl BindError {
    pub fn label(self) -> &'static str {
        match self {
            Self::TooManyBindings => "too_many_bindings",
            Self::DuplicateChord => "duplicate_chord",
            Self::InvalidModifiers => "invalid_modifiers",
            Self::InvalidKeycode => "invalid_keycode",
            Self::InvalidAction => "invalid_action",
            Self::InvalidAlias => "invalid_alias",
            Self::InvalidGlobal => "invalid_global",
            Self::InvalidWorkspace => "invalid_workspace",
            Self::InvalidOptions => "invalid_options",
        }
    }
}

/// Successful installation summary (authority generations are monotonic).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InstallSummary {
    pub generation: u64,
    pub records: usize,
    pub native: usize,
    pub aliases: usize,
    pub globals: usize,
}

/// Whether a Linux input keycode is accepted by configured binding validation.
/// The range matches the seat input path's Linux input keycode bound (10 bits)
/// so keys such as media, touchpad and high `code:N` bindings are representable.
pub fn supported_keycode(keycode: u32) -> bool {
    (1..=MAX_KEYCODE).contains(&keycode)
}

/// Whether a keycode is one of the reserved pointer-wheel pseudo-keycodes.
pub fn is_axis_keycode(keycode: u32) -> bool {
    matches!(keycode, KEYCODE_MOUSE_DOWN | KEYCODE_MOUSE_UP)
}

/// Whether a keycode is one of the reserved pointer-button pseudo-keycodes.
pub fn is_pointer_button_keycode(keycode: u32) -> bool {
    matches!(keycode, KEYCODE_MOUSE_LEFT | KEYCODE_MOUSE_RIGHT)
}

/// Whether a keycode is any reserved pointer pseudo-keycode.
pub fn is_pointer_pseudo_keycode(keycode: u32) -> bool {
    is_pointer_button_keycode(keycode) || is_axis_keycode(keycode)
}

/// Dedicated non-typing keys (XF86 media/brightness/touchpad/calculator/
/// display/eject/power, Print, Pause, Menu and the reserved pointer-wheel
/// pseudo-keycodes) may be bound without a modifier. Typing keys still require
/// at least one modifier.
pub fn supported_bare_keycode(keycode: u32) -> bool {
    matches!(
        keycode,
        KEYCODE_MOUSE_LEFT
            | KEYCODE_MOUSE_RIGHT
            | KEYCODE_MOUSE_DOWN
            | KEYCODE_MOUSE_UP
            | 99
            | 113
            | 114
            | 115
            | 116
            | 119
            | 127
            | 140
            | 161
            | 163
            | 164
            | 165
            | 166
            | 201
            | 224
            | 225
            | 227
            | 228
            | 229
            | 230
            | 248
            | 530
            | 531
            | 532
    )
}

/// Precomputed lookup key for a validated chord (modifier mask and keycode).
/// Keycodes occupy the low 10 bits so modifiers never collide with higher
/// keycodes (up to `MAX_KEYCODE = 0x3ff`).
fn packed_key(keycode: u32, modifiers: u32) -> u32 {
    ((modifiers & MOD_ALLOWED_MASK) << 10) | keycode
}

/// Validate a modifier mask and a keycode for a binding chord.
pub fn validate_chord(keycode: u32, modifiers: u32) -> Result<(), BindError> {
    if modifiers & !MOD_ALLOWED_MASK != 0 {
        return Err(BindError::InvalidModifiers);
    }
    reject_if(!supported_keycode(keycode), BindError::InvalidKeycode)?;
    if modifiers == 0 && !supported_bare_keycode(keycode) {
        return Err(BindError::InvalidModifiers);
    }
    Ok(())
}

/// Validate an opaque adapter dispatch alias token.
pub fn validate_alias(alias: &str) -> Result<(), BindError> {
    if alias.is_empty()
        || alias.len() > MAX_ALIAS_BYTES
        || !alias
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
    {
        return Err(BindError::InvalidAlias);
    }
    Ok(())
}

/// Split and validate a bounded global-shortcut target (`app_id:name`). Splits
/// on the first colon so the name may itself contain colons; both parts must
/// be non-empty, bounded and printable ASCII over `A-Za-z0-9_.:-`.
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
    if !target.bytes().all(valid) {
        return None;
    }
    Some((app_id, name))
}

/// Validate a bounded global-shortcut target.
pub fn validate_global_target(target: &str) -> Result<(), BindError> {
    global_target_parts(target)
        .map(|_| ())
        .ok_or(BindError::InvalidGlobal)
}

/// Parse an authority-side action token into the closed shared command enum.
/// Native tokens: `focus_prev`, `focus_next`, `focus_left|right|up|down`,
/// `swap_prev`, `swap_next`, `swap_left|right|up|down`, `close`, `float`,
/// `fullscreen`, `maximized`, `toggle_split`, `previous_workspace`, `workspace_rel:-9..-1|1..9`,
/// `workspace:<0-based N>`, `move_workspace:<0-based N>` (no-follow),
/// `move_workspace_follow:<0-based N>` (follow), `toggle_special:<name>`,
/// `move_special:<name>` (no-follow), `move_special_follow:<name>` (follow),
/// `resize:<x>:<y>` (bounded relative pixels, not both zero),
/// `focus_monitor_next`, `focus_monitor_prev`, `alter_zorder_top`,
/// `alter_zorder_bottom`, `move_to_monitor:left|right|up|down`,
/// `move_window_to_monitor:left|right|up|down` and 2..=4 single native
/// command tokens joined by `+` for a bounded declaration-order sequence.
pub fn parse_action_token(token: &str) -> Result<BindingAction, BindError> {
    if token.contains('+') {
        return parse_native_sequence(token);
    }
    if token == "window_drag" {
        return Ok(BindingAction::WindowDrag);
    }
    if token == "window_resize" {
        return Ok(BindingAction::WindowResize);
    }
    let command = parse_command_token(token)?;
    validate_native_command(&command)?;
    Ok(BindingAction::Native(command))
}

fn parse_native_sequence(token: &str) -> Result<BindingAction, BindError> {
    let mut commands = Vec::new();
    for part in token.split('+') {
        if part.is_empty() || commands.len() >= MAX_NATIVE_SEQUENCE {
            return Err(BindError::InvalidAction);
        }
        let command = parse_command_token(part)?;
        validate_native_command(&command)?;
        commands.push(command);
    }
    if commands.len() < 2 {
        return Err(BindError::InvalidAction);
    }
    Ok(BindingAction::NativeSequence(commands))
}

fn parse_command_token(token: &str) -> Result<WmCommand, BindError> {
    let command = match token {
        "focus_prev" => WmCommand::FocusPrev,
        "focus_next" => WmCommand::FocusNext,
        "focus_left" => WmCommand::FocusDirection(Direction::Left),
        "focus_right" => WmCommand::FocusDirection(Direction::Right),
        "focus_up" => WmCommand::FocusDirection(Direction::Up),
        "focus_down" => WmCommand::FocusDirection(Direction::Down),
        "swap_left" => WmCommand::SwapDirection {
            window: None,
            direction: Direction::Left,
        },
        "swap_right" => WmCommand::SwapDirection {
            window: None,
            direction: Direction::Right,
        },
        "swap_up" => WmCommand::SwapDirection {
            window: None,
            direction: Direction::Up,
        },
        "swap_down" => WmCommand::SwapDirection {
            window: None,
            direction: Direction::Down,
        },
        "swap_prev" => WmCommand::SwapPrev,
        "swap_next" => WmCommand::SwapNext,
        "close" => WmCommand::Close(None),
        "float" => WmCommand::ToggleFloat(None),
        "fullscreen" => WmCommand::ToggleFullscreen(None),
        "maximized" => WmCommand::ToggleMaximized(None),
        "toggle_split" => WmCommand::ToggleSplit,
        "previous_workspace" => WmCommand::SwitchWorkspacePrevious,
        "focus_monitor_next" => WmCommand::FocusMonitorRelative(1),
        "focus_monitor_prev" => WmCommand::FocusMonitorRelative(-1),
        "alter_zorder_top" => WmCommand::AlterZorder {
            window: None,
            top: true,
        },
        "alter_zorder_bottom" => WmCommand::AlterZorder {
            window: None,
            top: false,
        },
        "group_toggle" => WmCommand::GroupToggle,
        "group_next" => WmCommand::GroupNext,
        "group_prev" => WmCommand::GroupPrev,
        "group_move_out" => WmCommand::GroupMoveOut,
        other => {
            if let Some(raw) = other.strip_prefix("workspace_rel:") {
                WmCommand::SwitchWorkspaceRelative(parse_relative(raw)?)
            } else if let Some(raw) = other.strip_prefix("workspace:") {
                let n = parse_workspace(raw)?;
                WmCommand::SwitchWorkspace(n)
            } else if let Some(raw) = other.strip_prefix("move_workspace_follow:") {
                let n = parse_workspace(raw)?;
                WmCommand::MoveToWorkspace {
                    window: None,
                    target: n,
                    follow: true,
                }
            } else if let Some(raw) = other.strip_prefix("move_workspace:") {
                let n = parse_workspace(raw)?;
                WmCommand::MoveToWorkspace {
                    window: None,
                    target: n,
                    follow: false,
                }
            } else if let Some(raw) = other.strip_prefix("resize:") {
                let (x, y) = parse_resize(raw)?;
                WmCommand::Resize { x, y }
            } else if let Some(raw) = other.strip_prefix("toggle_special:") {
                WmCommand::ToggleSpecial(parse_special(raw)?)
            } else if let Some(raw) = other.strip_prefix("move_special_follow:") {
                WmCommand::MoveToSpecial {
                    window: None,
                    target: parse_special(raw)?,
                    follow: true,
                }
            } else if let Some(raw) = other.strip_prefix("move_special:") {
                WmCommand::MoveToSpecial {
                    window: None,
                    target: parse_special(raw)?,
                    follow: false,
                }
            } else if let Some(raw) = other.strip_prefix("group_active:") {
                WmCommand::GroupActive(parse_group_index(raw)?)
            } else if let Some(raw) = other.strip_prefix("move_into_group:") {
                let direction = Direction::from_label(raw).ok_or(BindError::InvalidAction)?;
                WmCommand::MoveIntoGroup(direction)
            } else if let Some(raw) = other.strip_prefix("move_to_monitor:") {
                let direction = Direction::from_label(raw).ok_or(BindError::InvalidAction)?;
                WmCommand::MoveWorkspaceToMonitor(direction)
            } else if let Some(raw) = other.strip_prefix("move_window_to_monitor:") {
                let direction = Direction::from_label(raw).ok_or(BindError::InvalidAction)?;
                WmCommand::MoveWindowToMonitor {
                    window: None,
                    direction,
                }
            } else {
                return Err(BindError::InvalidAction);
            }
        }
    };
    Ok(command)
}

fn parse_resize_delta(raw: &str) -> Result<i32, BindError> {
    let (negative, digits) = match raw.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, raw),
    };
    if digits.is_empty()
        || digits.len() > 4
        || !digits.bytes().all(|b| b.is_ascii_digit())
        || (digits.len() > 1 && digits.starts_with('0'))
        || (negative && digits == "0")
    {
        return Err(BindError::InvalidAction);
    }
    let value: i32 = digits.parse().map_err(|_| BindError::InvalidAction)?;
    reject_if(value > MAX_RESIZE_PIXELS, BindError::InvalidAction)?;
    Ok(if negative { -value } else { value })
}

fn parse_resize(raw: &str) -> Result<(i32, i32), BindError> {
    let (x_raw, y_raw) = raw.split_once(':').ok_or(BindError::InvalidAction)?;
    let x = parse_resize_delta(x_raw)?;
    let y = parse_resize_delta(y_raw)?;
    reject_if(x == 0 && y == 0, BindError::InvalidAction)?;
    Ok((x, y))
}

fn parse_relative(raw: &str) -> Result<i32, BindError> {
    let (negative, digits) = match raw.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, raw),
    };
    if digits.is_empty()
        || digits.len() > 1
        || !digits.bytes().all(|b| b.is_ascii_digit())
        || digits == "0"
    {
        return Err(BindError::InvalidWorkspace);
    }
    let value: i32 = digits.parse().map_err(|_| BindError::InvalidWorkspace)?;
    if value == 0 || value >= WORKSPACE_COUNT as i32 {
        return Err(BindError::InvalidWorkspace);
    }
    Ok(if negative { -value } else { value })
}

fn parse_special(raw: &str) -> Result<SpecialWorkspaceName, BindError> {
    SpecialWorkspaceName::parse(raw).ok_or(BindError::InvalidAction)
}

fn parse_group_index(raw: &str) -> Result<usize, BindError> {
    if raw.is_empty() || raw.len() > 1 || !raw.bytes().all(|b| b.is_ascii_digit()) {
        return Err(BindError::InvalidAction);
    }
    let value: usize = raw.parse().map_err(|_| BindError::InvalidAction)?;
    if value == 0 || value > MAX_GROUP_MEMBERS {
        return Err(BindError::InvalidAction);
    }
    Ok(value - 1)
}

fn parse_workspace(raw: &str) -> Result<usize, BindError> {
    if raw.is_empty() || !raw.bytes().all(|b| b.is_ascii_digit()) {
        return Err(BindError::InvalidWorkspace);
    }
    let value: usize = raw.parse().map_err(|_| BindError::InvalidWorkspace)?;
    reject_if(value >= WORKSPACE_COUNT, BindError::InvalidWorkspace)?;
    Ok(value)
}

fn validate_native_command(command: &WmCommand) -> Result<(), BindError> {
    match command {
        WmCommand::SwitchWorkspace(n) | WmCommand::MoveToWorkspace { target: n, .. }
            if *n >= WORKSPACE_COUNT =>
        {
            return Err(BindError::InvalidWorkspace);
        }
        WmCommand::Resize { x, y }
            if x.abs() > MAX_RESIZE_PIXELS
                || y.abs() > MAX_RESIZE_PIXELS
                || (*x == 0 && *y == 0) =>
        {
            return Err(BindError::InvalidAction);
        }
        WmCommand::GroupActive(index) if *index >= MAX_GROUP_MEMBERS => {
            return Err(BindError::InvalidAction);
        }
        WmCommand::FocusMonitorRelative(step) if !matches!(step, -1 | 1) => {
            return Err(BindError::InvalidAction);
        }
        _ => {}
    }
    Ok(())
}

/// Authority-owned active configured binding table. Empty until one
/// installation succeeds; the hardcoded default shortcuts remain a separate
/// fallback checked by the session after configured records.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BindingTable {
    pub records: Vec<BindingRecord>,
    labels: BTreeMap<(u32, u32), BindingLabel>,
    pub installed: bool,
    pub generation: u64,
    pub rejected: u64,
    pub native: usize,
    pub aliases: usize,
    pub globals: usize,
    pub last_error: Option<&'static str>,
}

impl Default for BindingTable {
    fn default() -> Self {
        Self::new()
    }
}

impl BindingTable {
    pub fn new() -> Self {
        Self {
            records: Vec::new(),
            labels: BTreeMap::new(),
            installed: false,
            generation: 0,
            rejected: 0,
            native: 0,
            aliases: 0,
            globals: 0,
            last_error: None,
        }
    }

    /// Validate records without mutating an installed table; failures count
    /// toward the rejection diagnostics and retain the previous last error.
    pub fn check(&mut self, records: &[BindingRecord]) -> Result<(), BindError> {
        Self::validate_all(records).inspect_err(|err| {
            self.rejected = self.rejected.saturating_add(1);
            self.last_error = Some(err.label());
        })
    }

    /// Validate and atomically install a complete configured record set.
    /// On any validation failure the previous records and counters remain.
    pub fn install(&mut self, records: Vec<BindingRecord>) -> Result<InstallSummary, BindError> {
        self.install_with_labels(records, BTreeMap::new())
    }

    /// Install records and their display metadata atomically; a rejected
    /// install preserves the previous records and labels unchanged.
    pub fn install_with_labels(
        &mut self,
        records: Vec<BindingRecord>,
        labels: BTreeMap<(u32, u32), BindingLabel>,
    ) -> Result<InstallSummary, BindError> {
        self.check(&records)?;
        let mut records = records;
        sort::sort_by_key(&mut records, |r| packed_key(r.keycode, r.modifiers));
        let native = records.iter().filter(|r| r.action.is_native()).count();
        let aliases = records
            .iter()
            .filter(|r| matches!(r.action, BindingAction::DispatchAlias(_)))
            .count();
        let globals = records
            .iter()
            .filter(|r| matches!(r.action, BindingAction::GlobalShortcut(_)))
            .count();
        self.records = records;
        self.labels = labels;
        self.installed = true;
        self.generation = self.generation.saturating_add(1);
        self.native = native;
        self.aliases = aliases;
        self.globals = globals;
        self.last_error = None;
        Ok(InstallSummary {
            generation: self.generation,
            records: self.records.len(),
            native,
            aliases,
            globals,
        })
    }

    fn validate_all(records: &[BindingRecord]) -> Result<(), BindError> {
        reject_if(records.len() > MAX_BINDINGS, BindError::TooManyBindings)?;
        let mut keys = Vec::with_capacity(records.len());
        for record in records {
            validate_chord(record.keycode, record.modifiers)?;
            let options_ok = match &record.action {
                BindingAction::WindowDrag | BindingAction::WindowResize => {
                    is_pointer_button_keycode(record.keycode)
                        && record.options == BINDING_OPTION_MOUSE
                }
                BindingAction::Native(_) | BindingAction::NativeSequence(_) => {
                    record.options == 0 && !is_pointer_button_keycode(record.keycode)
                }
                BindingAction::DispatchAlias(_) | BindingAction::GlobalShortcut(_) => {
                    record.options & !BINDING_OPTIONS_MASK == 0
                        && record.options & BINDING_OPTION_MOUSE == 0
                        && !(is_axis_keycode(record.keycode) && record.options != 0)
                        && !is_pointer_button_keycode(record.keycode)
                }
            };
            reject_if(!options_ok, BindError::InvalidOptions)?;
            keys.push(packed_key(record.keycode, record.modifiers));
            match &record.action {
                BindingAction::Native(command) => validate_native_command(command)?,
                BindingAction::NativeSequence(commands) => {
                    if commands.len() < 2 || commands.len() > MAX_NATIVE_SEQUENCE {
                        return Err(BindError::InvalidAction);
                    }
                    for command in commands {
                        validate_native_command(command)?;
                    }
                }
                BindingAction::WindowDrag | BindingAction::WindowResize => {}
                BindingAction::DispatchAlias(alias) => validate_alias(alias)?,
                BindingAction::GlobalShortcut(target) => validate_global_target(target)?,
            }
        }
        sort::sort(&mut keys);
        if keys.windows(2).any(|pair| pair[0] == pair[1]) {
            return Err(BindError::DuplicateChord);
        }
        Ok(())
    }

    fn lookup_record(&self, keycode: u32, depressed: u32) -> Option<&BindingRecord> {
        if !self.installed || !supported_keycode(keycode) {
            return None;
        }
        let key = packed_key(keycode, depressed);
        self.records
            .binary_search_by_key(&key, |record| packed_key(record.keycode, record.modifiers))
            .ok()
            .map(|index| &self.records[index])
    }

    /// Match an exact configured chord; extra modifier bits outside the
    /// supported mask (e.g. CapsLock/NumLock) are ignored. Reserved
    /// pointer-wheel pseudo-keycodes are excluded from physical key matching.
    pub fn match_record(&self, keycode: u32, depressed: u32) -> Option<&BindingRecord> {
        if is_pointer_pseudo_keycode(keycode) {
            return None;
        }
        self.lookup_record(keycode, depressed)
    }

    /// Match an exact configured pointer-button chord (`mouse:272`/`mouse:273`).
    pub fn match_pointer_record(&self, keycode: u32, depressed: u32) -> Option<&BindingRecord> {
        if !is_pointer_button_keycode(keycode) {
            return None;
        }
        self.lookup_record(keycode, depressed)
    }

    /// Match an exact configured vertical pointer-wheel chord. Only the
    /// reserved pseudo-keycodes are accepted here.
    pub fn match_axis_record(&self, keycode: u32, depressed: u32) -> Option<&BindingRecord> {
        if !is_axis_keycode(keycode) {
            return None;
        }
        self.lookup_record(keycode, depressed)
    }

    pub fn match_action(&self, keycode: u32, depressed: u32) -> Option<BindingAction> {
        self.match_record(keycode, depressed)
            .map(|record| record.action.clone())
    }

    pub fn label_for(&self, keycode: u32, modifiers: u32) -> Option<&BindingLabel> {
        self.labels.get(&(modifiers, keycode))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn native(keycode: u32, modifiers: u32, command: WmCommand) -> BindingRecord {
        BindingRecord {
            keycode,
            modifiers,
            action: BindingAction::Native(command),
            options: 0,
        }
    }

    #[test]
    fn installs_native_and_alias_records_atomically() {
        let mut table = BindingTable::new();
        assert!(!table.installed);
        assert_eq!(table.match_action(28, MOD_SUPER), None);
        let summary = table
            .install(vec![
                native(28, MOD_SUPER, WmCommand::FocusNext),
                native(105, MOD_SUPER, WmCommand::FocusPrev),
                native(2, MOD_SUPER | MOD_SHIFT, WmCommand::SwitchWorkspace(0)),
                BindingRecord {
                    keycode: 57,
                    modifiers: MOD_SUPER,
                    action: BindingAction::DispatchAlias("c0".to_string()),
                    options: 0,
                },
            ])
            .expect("valid install");
        assert_eq!(summary.generation, 1);
        assert_eq!(summary.records, 4);
        assert_eq!(summary.native, 3);
        assert_eq!(summary.aliases, 1);
        assert!(table.installed);
        assert_eq!(
            table.match_action(28, MOD_SUPER),
            Some(BindingAction::Native(WmCommand::FocusNext))
        );
        // Extra unsupported bits are masked out; missing/extra supported bits differ.
        assert_eq!(
            table.match_action(28, MOD_SUPER | (1 << 7)),
            Some(BindingAction::Native(WmCommand::FocusNext))
        );
        assert_eq!(table.match_action(28, MOD_SUPER | MOD_SHIFT), None);
        assert_eq!(
            table.match_action(57, MOD_SUPER),
            Some(BindingAction::DispatchAlias("c0".to_string()))
        );
        // Second valid install replaces the first and advances the generation.
        let summary = table
            .install(vec![native(106, MOD_SUPER, WmCommand::SwapNext)])
            .expect("replacement install");
        assert_eq!(summary.generation, 2);
        assert_eq!(table.match_action(28, MOD_SUPER), None);
        assert_eq!(
            table.match_action(106, MOD_SUPER),
            Some(BindingAction::Native(WmCommand::SwapNext))
        );
    }

    #[test]
    fn invalid_install_keeps_last_known_good() {
        let mut table = BindingTable::new();
        table
            .install(vec![native(28, MOD_SUPER, WmCommand::FocusNext)])
            .expect("initial install");
        let before = table.clone();
        // Duplicate chord.
        assert_eq!(
            table.install(vec![
                native(28, MOD_SUPER, WmCommand::FocusNext),
                native(28, MOD_SUPER, WmCommand::FocusPrev),
            ]),
            Err(BindError::DuplicateChord)
        );
        assert_eq!(table.records, before.records);
        assert_eq!(table.generation, 1);
        assert_eq!(table.rejected, 1);
        assert_eq!(table.last_error, Some("duplicate_chord"));
        assert_eq!(
            table.match_action(28, MOD_SUPER),
            Some(BindingAction::Native(WmCommand::FocusNext))
        );
        // Over bounds.
        let too_many: Vec<BindingRecord> = (0..=MAX_BINDINGS as u32)
            .map(|i| {
                let keycode = [30, 31, 32][(i % 3) as usize];
                native(keycode, MOD_SUPER | (1 << 10), WmCommand::FocusNext)
            })
            .collect();
        assert_eq!(table.install(too_many), Err(BindError::TooManyBindings));
        // Bad keycode/modifier/action/alias/workspace all reject atomically.
        assert_eq!(
            table.install(vec![native(9999, MOD_SUPER, WmCommand::FocusNext)]),
            Err(BindError::InvalidKeycode)
        );
        assert_eq!(
            table.install(vec![native(
                28,
                MOD_SUPER | (1 << 20),
                WmCommand::FocusNext
            )]),
            Err(BindError::InvalidModifiers)
        );
        assert_eq!(
            table.install(vec![native(28, 0, WmCommand::FocusNext)]),
            Err(BindError::InvalidModifiers)
        );
        assert_eq!(
            table.install(vec![native(
                28,
                MOD_SUPER,
                WmCommand::SwitchWorkspace(WORKSPACE_COUNT)
            )]),
            Err(BindError::InvalidWorkspace)
        );
        for alias in [
            "",
            "has space",
            "slash/alias",
            &"a".repeat(MAX_ALIAS_BYTES + 1),
        ] {
            assert_eq!(
                table.install(vec![BindingRecord {
                    keycode: 28,
                    modifiers: MOD_SUPER,
                    action: BindingAction::DispatchAlias(alias.to_string()),
                    options: 0,
                }]),
                Err(BindError::InvalidAlias)
            );
        }
        assert_eq!(table.generation, 1);
        assert_eq!(
            table.match_action(28, MOD_SUPER),
            Some(before.records[0].action.clone())
        );
    }

    #[test]
    fn bare_non_typing_chords_install_and_typing_keys_stay_rejected() {
        let mut table = BindingTable::new();
        let summary = table
            .install(vec![
                native(99, 0, WmCommand::FocusNext),
                native(115, 0, WmCommand::FocusPrev),
                BindingRecord {
                    keycode: 116,
                    modifiers: 0,
                    action: BindingAction::DispatchAlias("c0".to_string()),
                    options: 0,
                },
            ])
            .expect("bare non-typing install");
        assert_eq!(summary.records, 3);
        assert_eq!(
            table.match_action(99, 0),
            Some(BindingAction::Native(WmCommand::FocusNext))
        );
        assert_eq!(
            table.match_action(115, 1 << 7),
            Some(BindingAction::Native(WmCommand::FocusPrev))
        );
        assert_eq!(
            table.match_action(116, 0),
            Some(BindingAction::DispatchAlias("c0".to_string()))
        );
        assert_eq!(table.match_action(99, MOD_SHIFT), None);
        for keycode in [1, 15, 28, 30, 57, 63, 105, 111, 125, 1023] {
            assert_eq!(
                table.install(vec![native(keycode, 0, WmCommand::FocusNext)]),
                Err(BindError::InvalidModifiers),
                "bare keycode {keycode}"
            );
        }
        for keycode in [
            99, 113, 114, 115, 116, 119, 127, 140, 161, 201, 225, 248, 530,
        ] {
            assert!(supported_bare_keycode(keycode), "bare {keycode}");
        }
        for keycode in [0, 1, 28, 30, 57, 63, 105, 111, 125, 1024] {
            assert!(!supported_bare_keycode(keycode), "not bare {keycode}");
        }
    }

    #[test]
    fn action_tokens_are_closed_and_bounded() {
        assert_eq!(
            parse_action_token("focus_prev"),
            Ok(BindingAction::Native(WmCommand::FocusPrev))
        );
        assert_eq!(
            parse_action_token("focus_next"),
            Ok(BindingAction::Native(WmCommand::FocusNext))
        );
        assert_eq!(
            parse_action_token("swap_prev"),
            Ok(BindingAction::Native(WmCommand::SwapPrev))
        );
        assert_eq!(
            parse_action_token("swap_next"),
            Ok(BindingAction::Native(WmCommand::SwapNext))
        );
        assert_eq!(
            parse_action_token("workspace:0"),
            Ok(BindingAction::Native(WmCommand::SwitchWorkspace(0)))
        );
        assert_eq!(
            parse_action_token("move_workspace:2"),
            Ok(BindingAction::Native(WmCommand::MoveToWorkspace {
                window: None,
                target: 2,
                follow: false
            }))
        );
        assert_eq!(
            parse_action_token("move_workspace_follow:2"),
            Ok(BindingAction::Native(WmCommand::MoveToWorkspace {
                window: None,
                target: 2,
                follow: true
            }))
        );
        assert_eq!(
            parse_action_token("focus_left"),
            Ok(BindingAction::Native(WmCommand::FocusDirection(
                Direction::Left
            )))
        );
        assert_eq!(
            parse_action_token("swap_down"),
            Ok(BindingAction::Native(WmCommand::SwapDirection {
                window: None,
                direction: Direction::Down
            }))
        );
        assert_eq!(
            parse_action_token("close"),
            Ok(BindingAction::Native(WmCommand::Close(None)))
        );
        assert_eq!(
            parse_action_token("float"),
            Ok(BindingAction::Native(WmCommand::ToggleFloat(None)))
        );
        assert_eq!(
            parse_action_token("fullscreen"),
            Ok(BindingAction::Native(WmCommand::ToggleFullscreen(None)))
        );
        assert_eq!(
            parse_action_token("maximized"),
            Ok(BindingAction::Native(WmCommand::ToggleMaximized(None)))
        );
        assert_eq!(
            parse_action_token("toggle_split"),
            Ok(BindingAction::Native(WmCommand::ToggleSplit))
        );
        assert_eq!(
            parse_action_token("previous_workspace"),
            Ok(BindingAction::Native(WmCommand::SwitchWorkspacePrevious))
        );
        assert_eq!(
            parse_action_token("resize:-100:0"),
            Ok(BindingAction::Native(WmCommand::Resize { x: -100, y: 0 }))
        );
        assert_eq!(
            parse_action_token("resize:0:300"),
            Ok(BindingAction::Native(WmCommand::Resize { x: 0, y: 300 }))
        );
        for bad in [
            "resize:",
            "resize:1",
            "resize:1:",
            "resize::0",
            "resize:0:0",
            "resize:-0:1",
            "resize:01:0",
            "resize:1025:0",
            "resize:0:-1025",
            "resize:+1:0",
            "resize:1:2:3",
        ] {
            assert_eq!(
                parse_action_token(bad),
                Err(BindError::InvalidAction),
                "{bad}"
            );
        }
        assert_eq!(
            parse_action_token("workspace_rel:1"),
            Ok(BindingAction::Native(WmCommand::SwitchWorkspaceRelative(1)))
        );
        assert_eq!(
            parse_action_token("workspace_rel:-1"),
            Ok(BindingAction::Native(WmCommand::SwitchWorkspaceRelative(
                -1
            )))
        );
        for bad in [
            "workspace_rel:0",
            "workspace_rel:10",
            "workspace_rel:-0",
            "workspace_rel:+1",
            "workspace_rel:01",
            "workspace_rel:x",
            "workspace_rel:",
        ] {
            assert_eq!(
                parse_action_token(bad),
                Err(BindError::InvalidWorkspace),
                "{bad}"
            );
        }
        assert_eq!(
            parse_action_token("workspace:9"),
            Ok(BindingAction::Native(WmCommand::SwitchWorkspace(9)))
        );
        assert_eq!(
            parse_action_token("workspace:10"),
            Err(BindError::InvalidWorkspace)
        );
        assert_eq!(
            parse_action_token("workspace:-1"),
            Err(BindError::InvalidWorkspace)
        );
        assert_eq!(
            parse_action_token("move_workspace:x"),
            Err(BindError::InvalidWorkspace)
        );
        assert_eq!(parse_action_token("exec:rm"), Err(BindError::InvalidAction));
        assert_eq!(parse_action_token(""), Err(BindError::InvalidAction));
        assert_eq!(
            parse_action_token("workspace:999999999999999999999999"),
            Err(BindError::InvalidWorkspace)
        );
        for (token, command) in [
            ("group_toggle", WmCommand::GroupToggle),
            ("group_next", WmCommand::GroupNext),
            ("group_prev", WmCommand::GroupPrev),
            ("group_move_out", WmCommand::GroupMoveOut),
            ("group_active:1", WmCommand::GroupActive(0)),
            ("group_active:8", WmCommand::GroupActive(7)),
            (
                "move_into_group:left",
                WmCommand::MoveIntoGroup(Direction::Left),
            ),
            (
                "move_into_group:down",
                WmCommand::MoveIntoGroup(Direction::Down),
            ),
        ] {
            assert_eq!(
                parse_action_token(token),
                Ok(BindingAction::Native(command))
            );
        }
        for bad in [
            "group_active:0",
            "group_active:9",
            "group_active:01",
            "group_active:x",
            "move_into_group:diagonal",
            "move_into_group:",
        ] {
            assert_eq!(parse_action_token(bad), Err(BindError::InvalidAction));
        }
    }

    #[test]
    fn global_shortcut_targets_and_table_counts_are_bounded() {
        assert_eq!(
            global_target_parts("omarchy:panelAt.right:1"),
            Some(("omarchy", "panelAt.right:1"))
        );
        let long = format!("{}:x", "a".repeat(MAX_GLOBAL_TARGET_PART_BYTES + 1));
        for bad in [
            "",
            "no_colon",
            ":name",
            "app:",
            "app:bad name",
            "app:bad/name",
            "appé:x",
            long.as_str(),
        ] {
            assert_eq!(
                validate_global_target(bad),
                Err(BindError::InvalidGlobal),
                "target {bad:?}"
            );
        }
        let mut table = BindingTable::new();
        let summary = table
            .install(vec![
                BindingRecord {
                    keycode: 50,
                    modifiers: MOD_SUPER,
                    action: BindingAction::GlobalShortcut("omarchy:menu.root".to_string()),
                    options: 0,
                },
                BindingRecord {
                    keycode: 51,
                    modifiers: MOD_SUPER,
                    action: BindingAction::DispatchAlias("c0".to_string()),
                    options: 0,
                },
                native(52, MOD_SUPER, WmCommand::FocusNext),
            ])
            .expect("mixed native/alias/global install");
        assert_eq!(summary.records, 3);
        assert_eq!(summary.native, 1);
        assert_eq!(summary.aliases, 1);
        assert_eq!(summary.globals, 1);
        assert_eq!(table.globals, 1);
        assert_eq!(
            table.match_action(50, MOD_SUPER),
            Some(BindingAction::GlobalShortcut(
                "omarchy:menu.root".to_string()
            ))
        );
    }

    #[test]
    fn keycode_support_matches_seat_input_bound() {
        for key in [
            1, 2, 28, 30, 42, 54, 56, 57, 58, 103, 105, 106, 108, 111, 127, 128, 193, 248, 530,
            1023,
        ] {
            assert!(supported_keycode(key), "keycode {key} should be supported");
        }
        for key in [0, 1024, 4095] {
            assert!(!supported_keycode(key), "keycode {key} should be rejected");
        }
    }

    #[test]
    fn high_keycodes_and_modifiers_never_collide_in_packed_chords() {
        let mut keys = Vec::new();
        for modifiers in [MOD_SHIFT, MOD_CONTROL, MOD_ALT, MOD_SUPER, MOD_ALLOWED_MASK] {
            for keycode in [1, 127, 128, 255, 256, 530, 1023] {
                let packed = packed_key(keycode, modifiers);
                assert!(
                    !keys.contains(&packed),
                    "packed collision for keycode {keycode} modifiers {modifiers}"
                );
                keys.push(packed);
            }
        }
    }

    #[test]
    fn full_1024_binding_table_lookup_is_sorted_and_exact() {
        let masks = [
            MOD_SHIFT,
            MOD_CONTROL,
            MOD_ALT,
            MOD_SUPER,
            MOD_SHIFT | MOD_CONTROL,
            MOD_SHIFT | MOD_ALT,
            MOD_SHIFT | MOD_SUPER,
            MOD_CONTROL | MOD_ALT,
            MOD_CONTROL | MOD_SUPER,
            MOD_ALT | MOD_SUPER,
            MOD_SHIFT | MOD_CONTROL | MOD_ALT,
            MOD_SHIFT | MOD_CONTROL | MOD_SUPER,
            MOD_SHIFT | MOD_ALT | MOD_SUPER,
            MOD_CONTROL | MOD_ALT | MOD_SUPER,
            MOD_ALLOWED_MASK,
        ];
        let mut records = Vec::with_capacity(MAX_BINDINGS);
        'outer: for modifiers in masks {
            for keycode in 1..=127u32 {
                if records.len() == MAX_BINDINGS {
                    break 'outer;
                }
                let action = if records.len() % 7 == 0 {
                    BindingAction::DispatchAlias(format!("alias-{}", records.len()))
                } else {
                    BindingAction::Native(WmCommand::FocusNext)
                };
                records.push(BindingRecord {
                    keycode,
                    modifiers,
                    action,
                    options: 0,
                });
            }
        }
        assert_eq!(records.len(), MAX_BINDINGS);
        let mut table = BindingTable::new();
        let summary = table
            .install(records.clone())
            .expect("1024 binding install");
        assert_eq!(summary.records, MAX_BINDINGS);
        for record in &records {
            assert_eq!(
                table.match_action(record.keycode, record.modifiers | (1 << 7)),
                Some(record.action.clone())
            );
        }
        let mut high = BindingTable::new();
        let high_records = vec![
            BindingRecord {
                keycode: 193,
                modifiers: MOD_SUPER,
                action: BindingAction::Native(WmCommand::FocusPrev),
                options: 0,
            },
            BindingRecord {
                keycode: 1023,
                modifiers: MOD_ALLOWED_MASK,
                action: BindingAction::Native(WmCommand::FocusNext),
                options: 0,
            },
        ];
        high.install(high_records).expect("high keycode install");
        assert_eq!(
            high.match_action(193, MOD_SUPER),
            Some(BindingAction::Native(WmCommand::FocusPrev))
        );
        assert_eq!(
            high.match_action(1023, MOD_ALLOWED_MASK),
            Some(BindingAction::Native(WmCommand::FocusNext))
        );
        assert_eq!(high.match_action(1024, MOD_SUPER), None);
        assert_eq!(table.match_action(128, MOD_SUPER), None);
        let over: Vec<BindingRecord> = (0..=MAX_BINDINGS)
            .map(|i| BindingRecord {
                keycode: (i % 127) as u32 + 1,
                modifiers: (i / 127) as u32 + MOD_SHIFT,
                action: BindingAction::Native(WmCommand::FocusNext),
                options: 0,
            })
            .collect();
        assert_eq!(table.install(over), Err(BindError::TooManyBindings));
    }

    #[test]
    fn mouse_wheel_pseudo_keycodes_match_only_on_axis_and_reject_options() {
        let mut table = BindingTable::new();
        let summary = table
            .install(vec![
                BindingRecord {
                    keycode: KEYCODE_MOUSE_DOWN,
                    modifiers: MOD_SUPER,
                    action: BindingAction::Native(WmCommand::SwitchWorkspaceRelative(1)),
                    options: 0,
                },
                BindingRecord {
                    keycode: KEYCODE_MOUSE_UP,
                    modifiers: 0,
                    action: BindingAction::Native(WmCommand::SwitchWorkspaceRelative(-1)),
                    options: 0,
                },
            ])
            .expect("wheel pseudo-key install");
        assert_eq!(summary.records, 2);
        assert_eq!(
            table
                .match_axis_record(KEYCODE_MOUSE_DOWN, MOD_SUPER)
                .map(|record| record.action.clone()),
            Some(BindingAction::Native(WmCommand::SwitchWorkspaceRelative(1)))
        );
        assert_eq!(
            table
                .match_axis_record(KEYCODE_MOUSE_UP, 0)
                .map(|record| record.action.clone()),
            Some(BindingAction::Native(WmCommand::SwitchWorkspaceRelative(
                -1
            )))
        );
        assert_eq!(table.match_axis_record(30, MOD_SUPER), None);
        assert_eq!(table.match_record(KEYCODE_MOUSE_DOWN, MOD_SUPER), None);
        assert_eq!(table.match_action(KEYCODE_MOUSE_UP, 0), None);
        let bad = BindingRecord {
            keycode: KEYCODE_MOUSE_DOWN,
            modifiers: MOD_SUPER,
            action: BindingAction::DispatchAlias("c-wheel".to_string()),
            options: BINDING_OPTION_LOCKED,
        };
        assert_eq!(table.install(vec![bad]), Err(BindError::InvalidOptions));
    }

    #[test]
    fn locked_and_repeating_options_are_bounded_to_alias_and_global() {
        let mut table = BindingTable::new();
        let summary = table
            .install(vec![
                BindingRecord {
                    keycode: 115,
                    modifiers: 0,
                    action: BindingAction::DispatchAlias("c-rep".to_string()),
                    options: BINDING_OPTION_LOCKED | BINDING_OPTION_REPEATING,
                },
                BindingRecord {
                    keycode: 50,
                    modifiers: MOD_SUPER,
                    action: BindingAction::GlobalShortcut("omarchy:menu.root".to_string()),
                    options: BINDING_OPTION_LOCKED,
                },
            ])
            .expect("optioned alias/global install");
        assert_eq!(summary.records, 2);
        assert_eq!(summary.aliases, 1);
        assert_eq!(summary.globals, 1);
        let record = table.match_record(115, 0).expect("optioned match");
        assert_eq!(
            record.options,
            BINDING_OPTION_LOCKED | BINDING_OPTION_REPEATING
        );
        assert_eq!(
            table
                .match_record(50, MOD_SUPER)
                .map(|record| record.options),
            Some(BINDING_OPTION_LOCKED)
        );
        assert_eq!(
            table
                .match_action(115, 0)
                .map(|action| matches!(action, BindingAction::DispatchAlias(_))),
            Some(true)
        );
        for bad in [
            native_with_options(115, 0, WmCommand::FocusNext, BINDING_OPTION_LOCKED),
            native_with_options(115, 0, WmCommand::FocusNext, BINDING_OPTION_REPEATING),
            BindingRecord {
                keycode: 115,
                modifiers: 0,
                action: BindingAction::DispatchAlias("c-bad".to_string()),
                options: 1 << 7,
            },
        ] {
            assert_eq!(table.install(vec![bad]), Err(BindError::InvalidOptions));
        }
        assert_eq!(table.records.len(), 2);
    }

    #[test]
    fn pointer_button_chords_match_only_pointer_and_interactive_actions_require_mouse_option() {
        assert_eq!(KEYCODE_MOUSE_LEFT, 0x3fb);
        assert_eq!(KEYCODE_MOUSE_RIGHT, 0x3fc);
        assert_eq!(
            parse_action_token("window_drag"),
            Ok(BindingAction::WindowDrag)
        );
        assert_eq!(
            parse_action_token("window_resize"),
            Ok(BindingAction::WindowResize)
        );
        let mut table = BindingTable::new();
        let summary = table
            .install(vec![
                BindingRecord {
                    keycode: KEYCODE_MOUSE_LEFT,
                    modifiers: MOD_SUPER,
                    action: BindingAction::WindowDrag,
                    options: BINDING_OPTION_MOUSE,
                },
                BindingRecord {
                    keycode: KEYCODE_MOUSE_RIGHT,
                    modifiers: MOD_SUPER,
                    action: BindingAction::WindowResize,
                    options: BINDING_OPTION_MOUSE,
                },
            ])
            .expect("interactive pointer install");
        assert_eq!(summary.records, 2);
        assert_eq!(summary.native, 2);
        assert_eq!(
            table
                .match_pointer_record(KEYCODE_MOUSE_LEFT, MOD_SUPER)
                .map(|record| record.action.clone()),
            Some(BindingAction::WindowDrag)
        );
        assert_eq!(
            table
                .match_pointer_record(KEYCODE_MOUSE_RIGHT, MOD_SUPER | (1 << 7))
                .map(|record| record.action.clone()),
            Some(BindingAction::WindowResize)
        );
        assert_eq!(table.match_record(KEYCODE_MOUSE_LEFT, MOD_SUPER), None);
        assert_eq!(table.match_action(KEYCODE_MOUSE_RIGHT, MOD_SUPER), None);
        assert_eq!(table.match_axis_record(KEYCODE_MOUSE_LEFT, MOD_SUPER), None);
        assert_eq!(table.match_pointer_record(30, MOD_SUPER), None);
        assert_eq!(
            table.match_pointer_record(KEYCODE_MOUSE_DOWN, MOD_SUPER),
            None
        );
        assert_eq!(table.match_pointer_record(KEYCODE_MOUSE_LEFT, 0), None);
        for bad in [
            BindingRecord {
                keycode: KEYCODE_MOUSE_LEFT,
                modifiers: MOD_SUPER,
                action: BindingAction::WindowDrag,
                options: 0,
            },
            BindingRecord {
                keycode: KEYCODE_MOUSE_RIGHT,
                modifiers: MOD_SUPER,
                action: BindingAction::WindowResize,
                options: BINDING_OPTION_MOUSE | BINDING_OPTION_LOCKED,
            },
            BindingRecord {
                keycode: KEYCODE_MOUSE_LEFT,
                modifiers: MOD_SUPER,
                action: BindingAction::Native(WmCommand::FocusNext),
                options: BINDING_OPTION_MOUSE,
            },
            BindingRecord {
                keycode: KEYCODE_MOUSE_LEFT,
                modifiers: MOD_SUPER,
                action: BindingAction::Native(WmCommand::FocusNext),
                options: 0,
            },
            BindingRecord {
                keycode: 30,
                modifiers: MOD_SUPER,
                action: BindingAction::WindowDrag,
                options: BINDING_OPTION_MOUSE,
            },
            BindingRecord {
                keycode: KEYCODE_MOUSE_DOWN,
                modifiers: MOD_SUPER,
                action: BindingAction::WindowDrag,
                options: BINDING_OPTION_MOUSE,
            },
            BindingRecord {
                keycode: KEYCODE_MOUSE_LEFT,
                modifiers: MOD_SUPER,
                action: BindingAction::DispatchAlias("c0".to_string()),
                options: BINDING_OPTION_MOUSE,
            },
        ] {
            assert_eq!(table.install(vec![bad]), Err(BindError::InvalidOptions));
        }
        assert_eq!(table.records.len(), 2);
    }

    #[test]
    fn labels_install_atomically_and_preserve_previous_on_rejection() {
        let mut table = BindingTable::new();
        assert!(table.label_for(28, MOD_SUPER).is_none());
        let mut labels = std::collections::BTreeMap::new();
        labels.insert(
            (MOD_SUPER, 28),
            BindingLabel {
                key_label: "RETURN".to_string(),
                description: "Terminal".to_string(),
            },
        );
        table
            .install_with_labels(vec![native(28, MOD_SUPER, WmCommand::FocusNext)], labels)
            .expect("labeled install");
        assert_eq!(table.records.len(), 1);
        assert_eq!(
            table
                .label_for(28, MOD_SUPER)
                .map(|label| label.key_label.as_str()),
            Some("RETURN")
        );
        assert_eq!(
            table
                .label_for(28, MOD_SUPER)
                .map(|label| label.description.as_str()),
            Some("Terminal")
        );
        assert_eq!(
            table.install_with_labels(
                vec![native(28, 0, WmCommand::FocusNext)],
                std::collections::BTreeMap::new()
            ),
            Err(BindError::InvalidModifiers)
        );
        assert_eq!(table.records.len(), 1);
        assert_eq!(
            table
                .label_for(28, MOD_SUPER)
                .map(|label| label.description.as_str()),
            Some("Terminal")
        );
        table
            .install(vec![native(105, MOD_SUPER, WmCommand::FocusPrev)])
            .expect("plain install");
        assert!(table.label_for(28, MOD_SUPER).is_none());
        assert!(table.label_for(105, MOD_SUPER).is_none());
        assert_eq!(table.records.len(), 1);
    }

    fn native_with_options(
        keycode: u32,
        modifiers: u32,
        command: WmCommand,
        options: u8,
    ) -> BindingRecord {
        BindingRecord {
            keycode,
            modifiers,
            action: BindingAction::Native(command),
            options,
        }
    }

    #[test]
    fn monitor_zorder_tokens_and_native_sequences_parse_and_validate() {
        for (token, command) in [
            ("focus_monitor_next", WmCommand::FocusMonitorRelative(1)),
            ("focus_monitor_prev", WmCommand::FocusMonitorRelative(-1)),
            (
                "move_to_monitor:left",
                WmCommand::MoveWorkspaceToMonitor(Direction::Left),
            ),
            (
                "move_to_monitor:right",
                WmCommand::MoveWorkspaceToMonitor(Direction::Right),
            ),
            (
                "move_to_monitor:up",
                WmCommand::MoveWorkspaceToMonitor(Direction::Up),
            ),
            (
                "move_to_monitor:down",
                WmCommand::MoveWorkspaceToMonitor(Direction::Down),
            ),
            (
                "move_window_to_monitor:left",
                WmCommand::MoveWindowToMonitor {
                    window: None,
                    direction: Direction::Left,
                },
            ),
            (
                "move_window_to_monitor:down",
                WmCommand::MoveWindowToMonitor {
                    window: None,
                    direction: Direction::Down,
                },
            ),
            (
                "alter_zorder_top",
                WmCommand::AlterZorder {
                    window: None,
                    top: true,
                },
            ),
            (
                "alter_zorder_bottom",
                WmCommand::AlterZorder {
                    window: None,
                    top: false,
                },
            ),
        ] {
            assert_eq!(
                parse_action_token(token),
                Ok(BindingAction::Native(command)),
                "{token}"
            );
        }
        for bad in [
            "move_to_monitor:",
            "move_to_monitor:l",
            "move_to_monitor:left ",
            "move_to_monitor:LEFT",
            "move_to_monitor:diagonal",
            "move_window_to_monitor:",
            "move_window_to_monitor:x",
            "focus_monitor:1",
            "alter_zorder_top:true",
        ] {
            assert_eq!(
                parse_action_token(bad),
                Err(BindError::InvalidAction),
                "{bad}"
            );
        }
        assert_eq!(
            parse_action_token("focus_next+alter_zorder_top"),
            Ok(BindingAction::NativeSequence(vec![
                WmCommand::FocusNext,
                WmCommand::AlterZorder {
                    window: None,
                    top: true,
                }
            ]))
        );
        assert_eq!(
            parse_action_token("alter_zorder_bottom+focus_prev"),
            Ok(BindingAction::NativeSequence(vec![
                WmCommand::AlterZorder {
                    window: None,
                    top: false,
                },
                WmCommand::FocusPrev
            ]))
        );
        assert_eq!(
            parse_action_token("focus_next+alter_zorder_top+focus_prev+alter_zorder_bottom"),
            Ok(BindingAction::NativeSequence(vec![
                WmCommand::FocusNext,
                WmCommand::AlterZorder {
                    window: None,
                    top: true,
                },
                WmCommand::FocusPrev,
                WmCommand::AlterZorder {
                    window: None,
                    top: false,
                }
            ]))
        );
        for bad in [
            "focus_next+",
            "+focus_next",
            "focus_next++focus_prev",
            "focus_next+focus_next+focus_next+focus_next+focus_next",
            "window_drag+focus_next",
            "focus_next+window_resize",
            "focus_next+unknown",
            "focus_next+move_to_monitor:diagonal",
        ] {
            assert_eq!(
                parse_action_token(bad),
                Err(BindError::InvalidAction),
                "{bad}"
            );
        }
        assert_eq!(
            parse_action_token("focus_next+workspace:999999999999999999999999"),
            Err(BindError::InvalidWorkspace)
        );

        let mut table = BindingTable::new();
        let summary = table
            .install(vec![
                BindingRecord {
                    keycode: 15,
                    modifiers: MOD_ALT,
                    action: parse_action_token("focus_next+alter_zorder_top").unwrap(),
                    options: 0,
                },
                native(105, MOD_SUPER, WmCommand::FocusMonitorRelative(1)),
            ])
            .expect("native sequence install");
        assert_eq!(summary.records, 2);
        assert_eq!(summary.native, 2);
        assert_eq!(
            table.match_action(15, MOD_ALT),
            Some(BindingAction::NativeSequence(vec![
                WmCommand::FocusNext,
                WmCommand::AlterZorder {
                    window: None,
                    top: true,
                }
            ]))
        );
        // Sequence bounds, inner-command validation and options are closed.
        for bad in [
            vec![WmCommand::FocusNext],
            vec![WmCommand::FocusNext; MAX_NATIVE_SEQUENCE + 1],
            vec![WmCommand::FocusNext, WmCommand::FocusMonitorRelative(2)],
        ] {
            assert_eq!(
                table.install(vec![BindingRecord {
                    keycode: 15,
                    modifiers: MOD_ALT,
                    action: BindingAction::NativeSequence(bad),
                    options: 0,
                }]),
                Err(BindError::InvalidAction)
            );
        }
        assert_eq!(
            table.install(vec![BindingRecord {
                keycode: 15,
                modifiers: MOD_ALT,
                action: BindingAction::NativeSequence(vec![
                    WmCommand::FocusNext,
                    WmCommand::SwitchWorkspace(WORKSPACE_COUNT),
                ]),
                options: 0,
            }]),
            Err(BindError::InvalidWorkspace)
        );
        assert_eq!(
            table.install(vec![BindingRecord {
                keycode: 15,
                modifiers: MOD_ALT,
                action: BindingAction::Native(WmCommand::FocusMonitorRelative(0)),
                options: 0,
            }]),
            Err(BindError::InvalidAction)
        );
        for options in [BINDING_OPTION_LOCKED, BINDING_OPTION_REPEATING] {
            assert_eq!(
                table.install(vec![BindingRecord {
                    keycode: 15,
                    modifiers: MOD_ALT,
                    action: BindingAction::NativeSequence(vec![
                        WmCommand::FocusNext,
                        WmCommand::FocusPrev,
                    ]),
                    options,
                }]),
                Err(BindError::InvalidOptions)
            );
        }
        assert_eq!(
            table.install(vec![BindingRecord {
                keycode: KEYCODE_MOUSE_LEFT,
                modifiers: MOD_SUPER,
                action: BindingAction::NativeSequence(vec![
                    WmCommand::FocusNext,
                    WmCommand::FocusPrev,
                ]),
                options: 0,
            }]),
            Err(BindError::InvalidOptions)
        );
    }
}
