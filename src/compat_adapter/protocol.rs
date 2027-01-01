// Shared, dependency-free validation/translation protocol for the external Lua
// compatibility adapter (`pikes-compat-lua`). This module is outside the
// trusted authority: it is compiled into the adapter binary and included by the
// default-suite protocol tests, never linked into `pikes` or the authority.
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::fmt::Write as _;

pub const ADAPTER_PROTOCOL_VERSION: u32 = 5;
pub const HELLO_LINE: &str = "hello 5\n";
pub const MAX_BINDINGS: usize = 1024;
pub const MAX_ALIAS_BYTES: usize = 64;
pub const MAX_GLOBAL_TARGET_BYTES: usize = MAX_GLOBAL_TARGET_PART_BYTES * 2 + 1;
pub const MAX_GLOBAL_TARGET_PART_BYTES: usize = 128;
pub const MAX_COMMAND_BYTES: usize = 1024;
pub const MAX_DESCRIPTION_BYTES: usize = 256;
pub const MAX_KEYS_BYTES: usize = 256;
pub const MAX_OPTIONS_BYTES: usize = 128;
pub const MAX_SHIM_OUTPUT_BYTES: usize = 512 * 1024;
pub const MAX_CONFIG_BYTES: usize = 512 * 1024;
pub const MAX_RAW_BINDS: usize = 1024;
pub const MAX_CALLBACKS: usize = 128;
pub const MAX_EVENT_REGISTRATIONS: usize = 128;
pub const MAX_RUNTIME_ACTION_BYTES: usize = 256;
pub const MAX_WORKSPACE_SLOTS: u32 = 10;
pub const MAX_ACTION_DIM: u32 = 16384;
pub const MAX_WINDOW_RULES: usize = 512;
pub const MAX_RULE_FIELD_BYTES: usize = 1024;
pub const MAX_RULE_EXPR_BYTES: usize = 64;
pub const MAX_RULE_EXPR_PAIR_BYTES: usize = 128;
pub const MAX_RULE_NAME_BYTES: usize = 64;
pub const MAX_RULE_WORKSPACE_BYTES: usize = 32;
pub const MAX_POLICY_MONITOR_DIM: u32 = 16384;
pub const MAX_RULE_TAGS: usize = 8;
pub const MAX_RULE_TAG_BYTES: usize = 32;
pub const MAX_RULE_TAG_TOTAL_BYTES: usize = 120;
pub const MAX_RULE_SIZE: u32 = 4096;
pub const MAX_RULE_COORD: i32 = 16384;
pub const MAX_RULE_BORDER: u32 = 20;
pub const MAX_RULE_UNSUPPORTED: u32 = 4096;
pub const MAX_OPACITY_MILLI: u16 = 1000;
pub const MAX_POLICY_CLASS_BYTES: usize = 64;
pub const MAX_POLICY_TITLE_BYTES: usize = 128;
pub const MAX_POLICY_WORKSPACE: u32 = 32;
pub const MAX_TIMERS: usize = 32;
pub const MAX_TIMER_MS: u32 = 60_000;
pub const MAX_ENV_ENTRIES: usize = 192;
pub const MAX_ENV_NAME_BYTES: usize = 64;
pub const MAX_ENV_VALUE_BYTES: usize = 512;
pub const MAX_ENV_TOTAL_BYTES: usize = 16384;
pub const MAX_ACTION_TOKEN: u32 = 0x7fff_ffff;

pub const MOD_SHIFT: u32 = 1 << 0;
pub const MOD_CONTROL: u32 = 1 << 2;
pub const MOD_ALT: u32 = 1 << 3;
pub const MOD_SUPER: u32 = 1 << 6;
pub const MOD_ALLOWED_MASK: u32 = MOD_SHIFT | MOD_CONTROL | MOD_ALT | MOD_SUPER;
/// Binding option bits shared with the authority wire `rec` option field.
pub const OPTION_LOCKED: u8 = 1;
pub const OPTION_REPEATING: u8 = 2;
pub const OPTION_NON_CONSUMING: u8 = 4;
pub const OPTION_MOUSE: u8 = 8;

/// Internal alias target marker for an adapter-side Lua callback id. The
/// leading control character cannot appear in a validated config command, so
/// callback aliases are unambiguous inside `AliasBook`.
pub fn encode_callback_target(id: u32) -> String {
    format!("\u{1}cb:{id}")
}

pub fn decode_callback_target(command: &str) -> Option<u32> {
    command.strip_prefix("\u{1}cb:")?.parse().ok()
}
/// Reserved pseudo-keycodes shared with the authority for pointer bind chords:
/// left/right buttons (`mouse:272`/`mouse:273`) and vertical wheel
/// (`mouse_down`/`mouse_up`). They sit above Linux input `KEY_MAX` (0x2ff) inside
/// the validated 10-bit keycode range and never match physical keyboard input.
pub const KEYCODE_MOUSE_LEFT: u32 = 0x3fb;
pub const KEYCODE_MOUSE_RIGHT: u32 = 0x3fc;
pub const KEYCODE_MOUSE_DOWN: u32 = 0x3fd;
pub const KEYCODE_MOUSE_UP: u32 = 0x3fe;

pub fn is_pointer_button_keycode(keycode: u32) -> bool {
    matches!(keycode, KEYCODE_MOUSE_LEFT | KEYCODE_MOUSE_RIGHT)
}

pub fn is_pointer_pseudo_keycode(keycode: u32) -> bool {
    is_pointer_button_keycode(keycode) || matches!(keycode, KEYCODE_MOUSE_DOWN | KEYCODE_MOUSE_UP)
}
pub const MAX_SPECIAL_NAME_BYTES: usize = 32;
/// Largest accepted relative keyboard resize delta per axis (pixels).
pub const MAX_RESIZE_PIXELS: i32 = 1024;
pub const MAX_MOVE_REL_STEP: i32 = 1024;
pub const MAX_EVAL_REQUEST_BYTES: usize = 2 * MAX_ENV_NAME_BYTES + 2 * MAX_ENV_VALUE_BYTES + 8;
pub const MAX_GROUP_MEMBERS: usize = 8;

/// Validated bounded inline named special-workspace token (Copy).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpecialName {
    bytes: [u8; MAX_SPECIAL_NAME_BYTES],
    len: u8,
}

impl SpecialName {
    pub fn parse(name: &str) -> Option<Self> {
        if name.is_empty()
            || name.len() > MAX_SPECIAL_NAME_BYTES
            || !name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
        {
            return None;
        }
        let mut bytes = [0u8; MAX_SPECIAL_NAME_BYTES];
        bytes[..name.len()].copy_from_slice(name.as_bytes());
        Some(Self {
            bytes,
            len: name.len() as u8,
        })
    }

    pub fn as_str(&self) -> &str {
        std::str::from_utf8(&self.bytes[..usize::from(self.len)]).unwrap_or("")
    }
}

/// Closed native WM action vocabulary accepted from the adapter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NativeAction {
    FocusPrev,
    FocusNext,
    FocusLeft,
    FocusRight,
    FocusUp,
    FocusDown,
    SwapPrev,
    SwapNext,
    SwapLeft,
    SwapRight,
    SwapUp,
    SwapDown,
    Close,
    ToggleFloat,
    ToggleFullscreen,
    ToggleMaximized,
    ToggleSplit,
    SwitchWorkspace(usize),
    SwitchWorkspaceRelative(i32),
    SwitchWorkspacePrevious,
    MoveFocusedToWorkspace(usize),
    MoveFocusedToWorkspaceFollow(usize),
    ToggleSpecial(SpecialName),
    MoveFocusedToSpecial(SpecialName),
    MoveFocusedToSpecialFollow(SpecialName),
    Resize { x: i32, y: i32 },
    GroupToggle,
    GroupNext,
    GroupPrev,
    GroupActive(usize),
    GroupMoveOut,
    MoveIntoGroup(&'static str),
    WindowDrag,
    WindowResize,
}

const NATIVE_TOKENS: &[(&str, NativeAction)] = &[
    ("focus_prev", NativeAction::FocusPrev),
    ("focus_next", NativeAction::FocusNext),
    ("focus_left", NativeAction::FocusLeft),
    ("focus_right", NativeAction::FocusRight),
    ("focus_up", NativeAction::FocusUp),
    ("focus_down", NativeAction::FocusDown),
    ("swap_prev", NativeAction::SwapPrev),
    ("swap_next", NativeAction::SwapNext),
    ("swap_left", NativeAction::SwapLeft),
    ("swap_right", NativeAction::SwapRight),
    ("swap_up", NativeAction::SwapUp),
    ("swap_down", NativeAction::SwapDown),
    ("close", NativeAction::Close),
    ("float", NativeAction::ToggleFloat),
    ("fullscreen", NativeAction::ToggleFullscreen),
    ("maximized", NativeAction::ToggleMaximized),
    ("toggle_split", NativeAction::ToggleSplit),
    ("previous_workspace", NativeAction::SwitchWorkspacePrevious),
    ("group_toggle", NativeAction::GroupToggle),
    ("group_next", NativeAction::GroupNext),
    ("group_prev", NativeAction::GroupPrev),
    ("group_move_out", NativeAction::GroupMoveOut),
    ("window_drag", NativeAction::WindowDrag),
    ("window_resize", NativeAction::WindowResize),
];

impl NativeAction {
    /// Parse the shim's canonical native payload.
    pub fn from_shim_payload(payload: &str) -> Option<Self> {
        if let Some((_, action)) = NATIVE_TOKENS.iter().find(|(token, _)| *token == payload) {
            return Some(*action);
        }
        let (kind, raw) = payload.split_once(':')?;
        if kind == "workspace_rel" {
            return parse_relative(raw).map(Self::SwitchWorkspaceRelative);
        }
        if kind == "toggle_special" {
            return SpecialName::parse(raw).map(Self::ToggleSpecial);
        }
        if kind == "move_focused_to_special_follow" {
            return SpecialName::parse(raw).map(Self::MoveFocusedToSpecialFollow);
        }
        if kind == "move_focused_to_special" {
            return SpecialName::parse(raw).map(Self::MoveFocusedToSpecial);
        }
        if kind == "resize" {
            let (x_raw, y_raw) = raw.split_once(':')?;
            let x = parse_resize_delta(x_raw)?;
            let y = parse_resize_delta(y_raw)?;
            if x == 0 && y == 0 {
                return None;
            }
            return Some(Self::Resize { x, y });
        }
        if kind == "group_active" {
            let n = parse_slot(raw)?;
            return (raw.len() == 1 && (1..=MAX_GROUP_MEMBERS).contains(&n))
                .then(|| Self::GroupActive(n - 1));
        }
        if kind == "move_into_group" {
            let direction = match raw {
                "left" => "left",
                "right" => "right",
                "up" => "up",
                "down" => "down",
                _ => return None,
            };
            return Some(Self::MoveIntoGroup(direction));
        }
        let n = parse_slot(raw)?;
        match kind {
            "switch_workspace" => Some(Self::SwitchWorkspace(n)),
            "move_focused_to_workspace_follow" => Some(Self::MoveFocusedToWorkspaceFollow(n)),
            "move_focused_to_workspace" => Some(Self::MoveFocusedToWorkspace(n)),
            _ => None,
        }
    }

    /// Authority wire action token (closed set in `core::bindings`).
    pub fn wire_token(self) -> String {
        if let Some((token, _)) = NATIVE_TOKENS.iter().find(|(_, action)| *action == self) {
            return (*token).to_string();
        }
        match self {
            Self::SwitchWorkspace(n) => format!("workspace:{n}"),
            Self::SwitchWorkspaceRelative(delta) => format!("workspace_rel:{delta}"),
            Self::SwitchWorkspacePrevious => "previous_workspace".to_string(),
            Self::MoveFocusedToWorkspace(n) => format!("move_workspace:{n}"),
            Self::MoveFocusedToWorkspaceFollow(n) => format!("move_workspace_follow:{n}"),
            Self::ToggleSpecial(name) => format!("toggle_special:{}", name.as_str()),
            Self::MoveFocusedToSpecial(name) => format!("move_special:{}", name.as_str()),
            Self::MoveFocusedToSpecialFollow(name) => {
                format!("move_special_follow:{}", name.as_str())
            }
            Self::Resize { x, y } => format!("resize:{x}:{y}"),
            Self::GroupActive(index) => format!("group_active:{}", index + 1),
            Self::MoveIntoGroup(direction) => format!("move_into_group:{direction}"),
            _ => String::new(),
        }
    }
}

fn parse_resize_delta(raw: &str) -> Option<i32> {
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
        return None;
    }
    let value: i32 = digits.parse().ok()?;
    if value > MAX_RESIZE_PIXELS {
        return None;
    }
    Some(if negative { -value } else { value })
}

fn parse_slot(raw: &str) -> Option<usize> {
    if raw.is_empty() || !raw.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let value: usize = raw.parse().ok()?;
    (value < 10).then_some(value)
}

fn parse_relative(raw: &str) -> Option<i32> {
    let (negative, digits) = match raw.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, raw),
    };
    if digits.len() != 1 || !digits.bytes().all(|b| b.is_ascii_digit()) || digits == "0" {
        return None;
    }
    let value: i32 = digits.parse().ok()?;
    (1..10)
        .contains(&value)
        .then_some(if negative { -value } else { value })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WireAction {
    Native(NativeAction),
    Alias(String),
    Global(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WireBinding {
    pub modifiers: u32,
    pub keycode: u32,
    pub action: WireAction,
    pub options: u8,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RawBind {
    pub keys: String,
    pub description: String,
    pub class: String,
    pub payload: String,
    pub options: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShimEvent {
    pub event: String,
    pub callback_id: u32,
}

const EVENT_NAMES: &[&str] = &[
    "window.open",
    "window.destroy",
    "window.move_to_workspace",
    "window.update_rules",
    "window.active",
    "window.fullscreen",
    "workspace.special_active",
    "workspace.created",
    "workspace.move_to_monitor",
    "config.reloaded",
    "hyprland.start",
    "layer.opened",
    "layer.closed",
    "monitor.added",
    "monitor.removed",
    "monitor.layout_changed",
    "monitor.focused",
];

pub fn event_allowed(event: &str) -> bool {
    EVENT_NAMES.contains(&event)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShimReport {
    pub lua_version: String,
    pub config: String,
    pub config_values: BTreeMap<String, String>,
    /// Load-time per-workspace layout rules from saved workspace-layout files.
    pub workspace_layouts: BTreeMap<u32, String>,
    pub raw_binds: Vec<RawBind>,
    pub window_rules: Vec<WindowRule>,
    pub timers: Vec<ShimTimer>,
    pub events: Vec<ShimEvent>,
    /// Installed `hl.env(name, value)` pairs (validated, last value wins).
    pub envs: BTreeMap<String, String>,
    /// Closed `o.universal_paste` callback id when pinned config exposes it.
    pub universal_paste: Option<u32>,
    pub bind_calls: usize,
    pub records: usize,
    pub counts: BTreeMap<String, u64>,
}

/// Closed literal rule properties supported by the pre-map policy slice.
/// Expressions/unsupported properties are counted in `unsupported` at load
/// time and on each matching rule rather than being approximated.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RuleOpacity {
    pub active_milli: u16,
    pub inactive_milli: u16,
    pub active_override: bool,
    pub inactive_override: bool,
}

/// Closed idle-inhibit rule modes accepted by the pinned Lua surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuleIdleInhibit {
    None,
    Always,
    Focus,
    Fullscreen,
}

impl RuleIdleInhibit {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "none" => Some(Self::None),
            "always" => Some(Self::Always),
            "focus" => Some(Self::Focus),
            "fullscreen" => Some(Self::Fullscreen),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Always => "always",
            Self::Focus => "focus",
            Self::Fullscreen => "fullscreen",
        }
    }

    pub fn as_u8(self) -> u8 {
        match self {
            Self::None => 0,
            Self::Always => 1,
            Self::Focus => 2,
            Self::Fullscreen => 3,
        }
    }

    pub fn from_u8(value: u8) -> Option<Self> {
        match value {
            0 => Some(Self::None),
            1 => Some(Self::Always),
            2 => Some(Self::Focus),
            3 => Some(Self::Fullscreen),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RuleProps {
    pub float: Option<bool>,
    pub center: Option<bool>,
    pub size: Option<(u32, u32)>,
    pub move_to: Option<(i32, i32)>,
    pub fullscreen: Option<bool>,
    pub maximize: Option<bool>,
    pub border_size: Option<u32>,
    pub no_initial_focus: Option<bool>,
    pub tile: bool,
    pub opacity: Option<RuleOpacity>,
    pub size_expr: Option<(String, String)>,
    pub move_expr: Option<(String, String)>,
    pub pin: Option<bool>,
    pub no_follow_mouse: Option<bool>,
    pub no_dim: Option<bool>,
    pub idle_inhibit: Option<RuleIdleInhibit>,
    pub keep_aspect_ratio: Option<bool>,
    pub no_screen_share: Option<bool>,
    pub unsupported: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowRule {
    pub name: String,
    pub enabled: bool,
    pub match_class: String,
    pub match_title: String,
    pub match_initial_title: String,
    pub match_tag: String,
    pub match_workspace: String,
    pub match_modal: Option<bool>,
    pub tag: String,
    pub props: RuleProps,
}

/// Closed named-rule token: 1..=64 ASCII letters/digits/`_`/`-`/`.`.
pub fn valid_rule_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_RULE_NAME_BYTES
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
}

/// Closed workspace match: exact slot `1..=10`, or `r<a-b>` with bounded
/// `1..=10` endpoints. Special/named workspaces are unsupported by Pikes
/// workspace slots and rejected/counted rather than approximated.
pub fn valid_rule_workspace(text: &str) -> bool {
    if text.is_empty() {
        return true;
    }
    let parse = |part: &str| -> Option<u32> {
        if part.is_empty()
            || part.len() > 2
            || part.starts_with('0')
            || !part.bytes().all(|b| b.is_ascii_digit())
        {
            return None;
        }
        let value: u32 = part.parse().ok()?;
        (1..=MAX_WORKSPACE_SLOTS).contains(&value).then_some(value)
    };
    if let Some(rest) = text.strip_prefix("r[") {
        let Some(inner) = rest.strip_suffix(']') else {
            return false;
        };
        let Some((from, to)) = inner.split_once('-') else {
            return false;
        };
        return matches!((parse(from), parse(to)), (Some(a), Some(b)) if a <= b);
    }
    parse(text).is_some()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShimTimer {
    pub callback_id: u32,
    pub timeout_ms: u32,
    pub repeat: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RuntimeAction {
    KeyState {
        token: u32,
        mods: u32,
        keycode: u32,
        down: bool,
    },
    WindowTag {
        window: Option<String>,
        add: bool,
        tag: String,
    },
    WindowMoveWorkspace {
        window: Option<String>,
        workspace: String,
        follow: bool,
    },
    WindowMoveFloat {
        window: Option<String>,
        x: i32,
        y: i32,
    },
    WindowMoveRelative {
        window: Option<String>,
        x: i32,
        y: i32,
    },
    WindowCenter {
        window: Option<String>,
    },
    WindowResizeRelative {
        window: Option<String>,
        x: i32,
        y: i32,
    },
    WindowResizeFloat {
        window: Option<String>,
        width: u32,
        height: u32,
    },
    WindowFloat {
        window: Option<String>,
        action: &'static str,
    },
    WindowFullscreen {
        window: Option<String>,
        mode: &'static str,
        action: &'static str,
    },
    FocusWindow {
        window: String,
    },
    FocusWorkspace {
        workspace: u32,
    },
    ExecCmd {
        command: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActionAlias {
    pub alias: String,
    pub command: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Translation {
    pub bindings: Vec<WireBinding>,
    pub aliases: Vec<(String, String)>,
    /// Closed `universal_paste` action alias -> callback target, when exposed.
    pub action: Option<ActionAlias>,
    pub config_values: BTreeMap<String, String>,
    pub workspace_layouts: BTreeMap<u32, String>,
    pub native_count: usize,
    pub alias_count: usize,
    pub global_count: usize,
    pub skipped_total: usize,
    pub skipped_reasons: Vec<(String, usize)>,
    pub duplicate_shadows: usize,
    pub raw_binds: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InstallResponse {
    pub token: u64,
    pub generation: u64,
    pub records: usize,
    pub native: usize,
    pub aliases: usize,
    pub action: bool,
    pub defaults_active: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DispatchLookup {
    Ready(String),
    Dropped(&'static str),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AckOutcome {
    Committed { generation: u64 },
    Rejected,
    RejectedUncertain,
    Duplicate,
    Stale,
    Inconsistent,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct PendingAliases {
    token: u64,
    records: usize,
    native: usize,
    aliases: BTreeMap<String, String>,
    action: Option<ActionAlias>,
}

/// Adapter-side alias mapping and installation transaction state. Alias tokens
/// are bound to a process nonce and a never-reused monotonic transaction token
/// so a stale alias can never resolve to a command from another generation.
/// External dispatch is fail-closed while any installation status is uncertain.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AliasBook {
    nonce: u64,
    next_token: u64,
    generation: u64,
    aliases: BTreeMap<String, String>,
    action: Option<ActionAlias>,
    pending: Option<PendingAliases>,
    uncertain: bool,
    prior_ambiguous: bool,
    last_committed_token: u64,
    dropped_uncertain: u64,
    dropped_unknown: u64,
    duplicate_acks: u64,
    stale_acks: u64,
}

impl AliasBook {
    pub fn new(nonce: u64) -> Self {
        Self {
            nonce,
            next_token: 1,
            generation: 0,
            aliases: BTreeMap::new(),
            action: None,
            pending: None,
            uncertain: false,
            prior_ambiguous: false,
            last_committed_token: 0,
            dropped_uncertain: 0,
            dropped_unknown: 0,
            duplicate_acks: 0,
            stale_acks: 0,
        }
    }

    /// Reserve a never-reused transaction token for one install attempt.
    pub fn begin_attempt(&mut self) -> u64 {
        let token = self.next_token;
        self.next_token = self.next_token.saturating_add(1).max(1);
        token
    }

    pub fn alias_prefix(&self, token: u64) -> String {
        format!("c{:x}-{:x}", self.nonce, token)
    }

    /// Mark a transaction as sent; any previously confirmed mapping remains
    /// stored for diagnostics but dispatch is uncertain until the matching ack.
    pub fn mark_sent(
        &mut self,
        token: u64,
        records: usize,
        native: usize,
        aliases: &[(String, String)],
    ) {
        self.mark_sent_with_action(token, records, native, aliases, None);
    }

    pub fn mark_sent_with_action(
        &mut self,
        token: u64,
        records: usize,
        native: usize,
        aliases: &[(String, String)],
        action: Option<ActionAlias>,
    ) {
        if self.pending.is_some() {
            self.prior_ambiguous = true;
        }
        self.pending = Some(PendingAliases {
            token,
            records,
            native,
            aliases: aliases.iter().cloned().collect(),
            action,
        });
        self.uncertain = true;
    }

    pub fn lookup(&mut self, alias: &str) -> DispatchLookup {
        if self.uncertain || self.pending.is_some() {
            self.dropped_uncertain = self.dropped_uncertain.saturating_add(1);
            return DispatchLookup::Dropped("uncertain_generation");
        }
        if let Some(action) = &self.action {
            if action.alias == alias {
                return DispatchLookup::Ready(action.command.clone());
            }
        }
        match self.aliases.get(alias) {
            Some(command) => DispatchLookup::Ready(command.clone()),
            None => {
                self.dropped_unknown = self.dropped_unknown.saturating_add(1);
                DispatchLookup::Dropped("unknown_alias")
            }
        }
    }

    pub fn timeout(&mut self, token: u64) {
        if self.pending.as_ref().is_some_and(|p| p.token == token) {
            self.uncertain = true;
        }
    }

    pub fn resolve_ok(
        &mut self,
        token: u64,
        generation: u64,
        records: usize,
        native: usize,
        aliases: usize,
    ) -> AckOutcome {
        self.resolve_ok_with_action(token, generation, records, native, aliases, false)
    }

    pub fn resolve_ok_with_action(
        &mut self,
        token: u64,
        generation: u64,
        records: usize,
        native: usize,
        aliases: usize,
        action: bool,
    ) -> AckOutcome {
        let Some(pending) = self.pending.as_ref() else {
            return self.note_stale_or_duplicate(token);
        };
        if pending.token != token {
            return self.note_stale_or_duplicate(token);
        }
        if pending.records != records
            || pending.native != native
            || pending.aliases.len() != aliases
            || pending.action.is_some() != action
            || generation <= self.generation
        {
            return AckOutcome::Inconsistent;
        }
        let pending = self.pending.take().expect("pending checked");
        self.aliases = pending.aliases;
        self.action = pending.action;
        self.generation = generation;
        self.last_committed_token = token;
        self.uncertain = false;
        self.prior_ambiguous = false;
        AckOutcome::Committed { generation }
    }

    pub fn resolve_err(&mut self, token: u64) -> AckOutcome {
        let Some(pending) = self.pending.as_ref() else {
            return self.note_stale_or_duplicate(token);
        };
        if pending.token != token {
            return self.note_stale_or_duplicate(token);
        }
        self.pending = None;
        if self.prior_ambiguous {
            AckOutcome::RejectedUncertain
        } else {
            self.uncertain = false;
            AckOutcome::Rejected
        }
    }

    fn note_stale_or_duplicate(&mut self, token: u64) -> AckOutcome {
        if token != 0 && token == self.last_committed_token {
            self.duplicate_acks = self.duplicate_acks.saturating_add(1);
            AckOutcome::Duplicate
        } else {
            self.stale_acks = self.stale_acks.saturating_add(1);
            AckOutcome::Stale
        }
    }

    pub fn is_uncertain(&self) -> bool {
        self.uncertain || self.pending.is_some()
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn alias_count(&self) -> usize {
        self.aliases.len()
    }

    pub fn action_present(&self) -> bool {
        self.action.is_some()
    }

    pub fn next_token(&self) -> u64 {
        self.next_token
    }

    pub fn dropped_uncertain(&self) -> u64 {
        self.dropped_uncertain
    }

    pub fn dropped_unknown(&self) -> u64 {
        self.dropped_unknown
    }

    pub fn duplicate_acks(&self) -> u64 {
        self.duplicate_acks
    }

    pub fn stale_acks(&self) -> u64 {
        self.stale_acks
    }
}

fn unescape(value: &str, max_bytes: usize) -> Result<String, String> {
    if value.len() > max_bytes.saturating_mul(2) {
        return Err("shim field too long".to_string());
    }
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                Some('\\') => out.push('\\'),
                Some('t') => out.push('\t'),
                Some('r') => out.push('\r'),
                Some('n') => out.push('\n'),
                _ => return Err("invalid shim escape".to_string()),
            }
        } else {
            out.push(ch);
        }
        if out.len() > max_bytes {
            return Err("shim field too long".to_string());
        }
    }
    Ok(out)
}

fn parse_count(raw: &str) -> Result<usize, String> {
    raw.parse::<usize>()
        .map_err(|_| "invalid shim numeric field".to_string())
}

/// Parse the bounded line protocol emitted by `hl_shim.lua`. Refuses an
/// errored/overflowed/unsupported-Lua run rather than accepting partial data.
pub fn parse_shim_output(text: &str) -> Result<ShimReport, String> {
    if text.len() > MAX_SHIM_OUTPUT_BYTES {
        return Err("shim output too large".to_string());
    }
    let mut lua_version = String::new();
    let mut config = String::new();
    let mut config_values = BTreeMap::new();
    let mut workspace_layouts: BTreeMap<u32, String> = BTreeMap::new();
    let mut status: Option<String> = None;
    let mut error: Option<String> = None;
    let mut raw_binds = Vec::new();
    let mut window_rules = Vec::new();
    let mut timers = Vec::new();
    let mut events = Vec::new();
    let mut envs: BTreeMap<String, String> = BTreeMap::new();
    let mut universal_paste = None;
    let mut bind_calls = 0usize;
    let mut records = 0usize;
    let mut counts = BTreeMap::new();
    let mut overflow = false;
    for line in text.lines() {
        if line.is_empty() {
            continue;
        }
        let fields: Vec<&str> = line.split('\t').collect();
        match fields[0] {
            "shim_version" => {
                let version = *fields.get(1).unwrap_or(&"");
                if version != "1" {
                    return Err("unsupported shim version".to_string());
                }
            }
            "lua_version" => lua_version = unescape(fields.get(1).unwrap_or(&""), 128)?,
            "config" => {
                if fields.len() == 2 {
                    config = unescape(fields[1], 1024)?;
                }
            }
            "rule" => {
                if window_rules.len() >= MAX_WINDOW_RULES {
                    return Err("too many shim rule records".to_string());
                }
                window_rules.push(parse_rule_fields(&fields)?);
            }
            "timer" => {
                let timer = parse_timer_fields(fields.get(1..).unwrap_or(&[]))?;
                if timers.len() >= MAX_TIMERS {
                    return Err("too many shim timers".to_string());
                }
                timers.push(timer);
            }
            "on" => {
                if fields.len() != 3 {
                    return Err("malformed shim on record".to_string());
                }
                let event = unescape(fields[1], 64)?;
                if !event_allowed(&event) {
                    return Err("unsupported shim event".to_string());
                }
                let callback_id: u32 = fields[2]
                    .parse()
                    .map_err(|_| "invalid event callback id".to_string())?;
                if callback_id == 0 || callback_id as usize > MAX_CALLBACKS {
                    return Err("event callback id out of range".to_string());
                }
                if events.len() >= MAX_EVENT_REGISTRATIONS {
                    return Err("too many shim event registrations".to_string());
                }
                if events.iter().any(|entry: &ShimEvent| {
                    entry.event == event && entry.callback_id == callback_id
                }) {
                    return Err("duplicate shim event registration".to_string());
                }
                events.push(ShimEvent { event, callback_id });
            }
            "env" => {
                if fields.len() != 3 {
                    return Err("malformed shim env record".to_string());
                }
                let name = unescape(fields[1], MAX_ENV_NAME_BYTES)?;
                if !valid_env_name(&name) {
                    return Err("invalid shim env name".to_string());
                }
                let value = if fields[2].is_empty() {
                    String::new()
                } else {
                    decode_hex_field(fields[2], MAX_ENV_VALUE_BYTES, true)?
                };
                if !valid_env_value(&value) {
                    return Err("invalid shim env value".to_string());
                }
                if !envs.contains_key(&name) && envs.len() >= MAX_ENV_ENTRIES {
                    return Err("too many shim env entries".to_string());
                }
                let total: usize = envs
                    .iter()
                    .map(|(key, value)| key.len() + value.len())
                    .sum();
                let previous = envs.get(&name).map_or(0, String::len);
                if total - previous + name.len() + value.len() > MAX_ENV_TOTAL_BYTES {
                    return Err("shim env budget exceeded".to_string());
                }
                envs.insert(name, value);
            }
            "symbol" => {
                if fields.len() != 3 {
                    return Err("malformed shim symbol record".to_string());
                }
                if fields[1] != "universal_paste" {
                    return Err("unsupported shim symbol".to_string());
                }
                if universal_paste.is_some() {
                    return Err("duplicate shim symbol".to_string());
                }
                let id: u32 = fields[2]
                    .parse()
                    .map_err(|_| "invalid symbol callback id".to_string())?;
                if id == 0 || id as usize > MAX_CALLBACKS {
                    return Err("symbol callback id out of range".to_string());
                }
                universal_paste = Some(id);
            }
            "cfgval" => {
                if fields.len() != 3 {
                    return Err("malformed shim config value".to_string());
                }
                let value = unescape(fields[2], 256)?;
                if value.bytes().any(|b| !b.is_ascii_graphic()) {
                    return Err("invalid_config".to_string());
                }
                config_values.insert(unescape(fields[1], 128)?, value);
            }
            "workspace_layout" => {
                if fields.len() != 3 {
                    return Err("malformed shim workspace layout".to_string());
                }
                let workspace = parse_strict_slot(fields[1])
                    .ok_or_else(|| "invalid shim workspace layout".to_string())?;
                if !matches!(fields[2], "dwindle" | "scrolling") {
                    return Err("invalid shim workspace layout".to_string());
                }
                workspace_layouts.insert(workspace, fields[2].to_string());
            }
            "status" => status = Some(fields.get(1).unwrap_or(&"").to_string()),
            "error" => error = Some(unescape(fields.get(1).unwrap_or(&""), 512)?),
            "records" => records = parse_count(fields.get(1).unwrap_or(&""))?,
            "bind_calls" => bind_calls = parse_count(fields.get(1).unwrap_or(&""))?,
            "overflow" => overflow = true,
            "count" => {
                let key = unescape(fields.get(1).unwrap_or(&""), 128)?;
                let value = parse_count(fields.get(2).unwrap_or(&""))?;
                counts.insert(key, value as u64);
            }
            "bind" => {
                if fields.len() != 6 {
                    return Err("malformed shim bind record".to_string());
                }
                if raw_binds.len() >= MAX_RAW_BINDS {
                    return Err("too many shim bind records".to_string());
                }
                let keys = unescape(fields[1], MAX_KEYS_BYTES)?;
                let description = unescape(fields[2], MAX_DESCRIPTION_BYTES)?;
                let class = fields[3].to_string();
                if !matches!(
                    class.as_str(),
                    "native" | "exec" | "global" | "callback" | "unsupported"
                ) {
                    return Err("unsupported shim bind class".to_string());
                }
                let payload = unescape(fields[4], MAX_COMMAND_BYTES)?;
                let options = unescape(fields[5], MAX_OPTIONS_BYTES)?;
                raw_binds.push(RawBind {
                    keys,
                    description,
                    class,
                    payload,
                    options,
                });
            }
            "event" | "access" | "global" => {}
            other => return Err(format!("unknown shim line tag: {}", truncate(other, 32))),
        }
    }
    if !lua_version.starts_with("Lua 5.5") {
        return Err(format!(
            "unsupported Lua runtime: {}",
            truncate(&lua_version, 64)
        ));
    }
    if status.as_deref() != Some("ok") {
        let detail = error.unwrap_or_else(|| "missing shim status".to_string());
        return Err(format!("lua error: {}", truncate(&detail, 256)));
    }
    if overflow {
        return Err("shim record overflow".to_string());
    }
    Ok(ShimReport {
        lua_version,
        config,
        config_values,
        workspace_layouts,
        raw_binds,
        window_rules,
        timers,
        events,
        envs,
        universal_paste,
        bind_calls,
        records,
        counts,
    })
}

fn parse_rule_bool(value: &str) -> Result<Option<bool>, String> {
    match value {
        "" => Ok(None),
        "0" => Ok(Some(false)),
        "1" => Ok(Some(true)),
        _ => Err("invalid rule bool".to_string()),
    }
}

fn parse_rule_idle(value: &str) -> Result<Option<RuleIdleInhibit>, String> {
    if value.is_empty() {
        return Ok(None);
    }
    RuleIdleInhibit::parse(value)
        .map(Some)
        .ok_or_else(|| "invalid rule idle_inhibit".to_string())
}

fn parse_rule_size(value: &str) -> Result<Option<(u32, u32)>, String> {
    if value.is_empty() {
        return Ok(None);
    }
    let (w, h) = value
        .split_once('x')
        .ok_or_else(|| "invalid rule size".to_string())?;
    let parse = |part: &str| -> Result<u32, String> {
        if part.is_empty() || part.len() > 5 || !part.bytes().all(|b| b.is_ascii_digit()) {
            return Err("invalid rule size".to_string());
        }
        let n: u32 = part.parse().map_err(|_| "invalid rule size".to_string())?;
        if n == 0 || n > MAX_RULE_SIZE {
            return Err("rule size out of range".to_string());
        }
        Ok(n)
    };
    Ok(Some((parse(w)?, parse(h)?)))
}

fn parse_rule_move(value: &str) -> Result<Option<(i32, i32)>, String> {
    if value.is_empty() {
        return Ok(None);
    }
    let (x, y) = value
        .split_once('x')
        .ok_or_else(|| "invalid rule move".to_string())?;
    let parse = |part: &str| -> Result<i32, String> {
        let digits = part.strip_prefix('-').unwrap_or(part);
        if digits.is_empty()
            || digits.len() > 5
            || !digits.bytes().all(|b| b.is_ascii_digit())
            || (digits.len() > 1 && digits.starts_with('0'))
        {
            return Err("invalid rule move".to_string());
        }
        let n: i32 = part.parse().map_err(|_| "invalid rule move".to_string())?;
        if n.unsigned_abs() > MAX_RULE_COORD as u32 {
            return Err("rule move out of range".to_string());
        }
        Ok(n)
    };
    Ok(Some((parse(x)?, parse(y)?)))
}

fn parse_opacity_milli(token: &str) -> Result<u16, String> {
    if token.is_empty() || token.len() > 8 || token.starts_with('.') {
        return Err("invalid opacity token".to_string());
    }
    let (whole, frac) = match token.split_once('.') {
        Some((whole, frac)) => (whole, Some(frac)),
        None => (token, None),
    };
    if whole.is_empty() || !whole.bytes().all(|b| b.is_ascii_digit()) || whole.len() > 2 {
        return Err("invalid opacity token".to_string());
    }
    let whole_value: u32 = whole
        .parse()
        .map_err(|_| "invalid opacity token".to_string())?;
    let frac_value = match frac {
        None => 0u32,
        Some(frac) => {
            if frac.is_empty() || frac.len() > 3 || !frac.bytes().all(|b| b.is_ascii_digit()) {
                return Err("invalid opacity token".to_string());
            }
            let padded = format!("{frac:0<3}");
            padded
                .parse::<u32>()
                .map_err(|_| "invalid opacity token".to_string())?
        }
    };
    let milli = whole_value
        .checked_mul(1000)
        .and_then(|v| v.checked_add(frac_value))
        .ok_or_else(|| "opacity out of range".to_string())?;
    if milli > u32::from(MAX_OPACITY_MILLI) {
        return Err("opacity out of range".to_string());
    }
    Ok(milli as u16)
}

/// Parse the closed pinned opacity rule forms: `<active> <inactive>` or with
/// optional `override` markers after each value (`0.985 0.96`,
/// `1 1`, `1.0 override 1.0 override`). Values are exact thousandths.
pub fn parse_rule_opacity(text: &str) -> Result<Option<RuleOpacity>, String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.len() > 64 {
        return Err("opacity text too long".to_string());
    }
    let tokens: Vec<&str> = trimmed.split_whitespace().collect();
    if !(2..=4).contains(&tokens.len()) {
        return Err("invalid opacity text".to_string());
    }
    let active_milli = parse_opacity_milli(tokens[0])?;
    let mut index = 1usize;
    let active_override = tokens.get(index) == Some(&"override");
    if active_override {
        index += 1;
    }
    let inactive_token = tokens
        .get(index)
        .ok_or_else(|| "invalid opacity text".to_string())?;
    let inactive_milli = parse_opacity_milli(inactive_token)?;
    index += 1;
    let inactive_override = tokens.get(index) == Some(&"override");
    if inactive_override {
        index += 1;
    }
    if index != tokens.len() {
        return Err("invalid opacity text".to_string());
    }
    Ok(Some(RuleOpacity {
        active_milli,
        inactive_milli,
        active_override,
        inactive_override,
    }))
}

/// Closed character/length envelope for one rule size/move expression
/// component. Grammar validation and evaluation stay in the adapter.
pub fn valid_rule_expr_text(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= MAX_RULE_EXPR_BYTES
        && text.bytes().all(|b| {
            b.is_ascii_alphanumeric()
                || matches!(
                    b,
                    b'_' | b' ' | b'.' | b'+' | b'-' | b'*' | b'/' | b'(' | b')' | b','
                )
        })
}

fn parse_rule_expr_pair(value: &str) -> Result<Option<(String, String)>, String> {
    if value.is_empty() {
        return Ok(None);
    }
    let mut parts = value.split('|');
    let (Some(first), Some(second), None) = (parts.next(), parts.next(), parts.next()) else {
        return Err("invalid rule expression pair".to_string());
    };
    if !valid_rule_expr_text(first) || !valid_rule_expr_text(second) {
        return Err("invalid rule expression".to_string());
    }
    Ok(Some((first.to_string(), second.to_string())))
}

fn parse_rule_fields(fields: &[&str]) -> Result<WindowRule, String> {
    if !matches!(fields.len(), 6 | 16 | 17 | 19 | 20 | 26 | 31) {
        return Err("malformed shim rule record".to_string());
    }
    let field = |i: usize| unescape(fields[i], MAX_RULE_FIELD_BYTES);
    let extended = fields.len() >= 26;
    let has_extended_props = fields.len() == 31;
    let name = if extended {
        let name = unescape(fields[20], MAX_RULE_NAME_BYTES)?;
        if !name.is_empty() && !valid_rule_name(&name) {
            return Err("invalid rule name".to_string());
        }
        name
    } else {
        String::new()
    };
    let enabled = if extended {
        match fields[21] {
            "" | "1" => true,
            "0" => false,
            _ => return Err("invalid rule enabled".to_string()),
        }
    } else {
        true
    };
    if !enabled && name.is_empty() {
        return Err("disabled rule requires name".to_string());
    }
    let match_workspace = if extended {
        unescape(fields[22], MAX_RULE_WORKSPACE_BYTES)?
    } else {
        String::new()
    };
    if !valid_rule_workspace(&match_workspace) {
        return Err("invalid rule workspace match".to_string());
    }
    let match_modal = if extended {
        parse_rule_bool(fields[23])?
    } else {
        None
    };
    let rule = WindowRule {
        name,
        enabled,
        match_class: field(1)?,
        match_title: field(2)?,
        match_initial_title: field(3)?,
        match_tag: field(4)?,
        match_workspace,
        match_modal,
        tag: field(5)?,
        props: RuleProps::default(),
    };
    for text in [
        &rule.match_class,
        &rule.match_title,
        &rule.match_initial_title,
        &rule.match_tag,
        &rule.match_workspace,
        &rule.tag,
    ] {
        if text.chars().any(char::is_control) {
            return Err("rule field contains control characters".to_string());
        }
    }
    if fields.len() == 6 {
        return Ok(rule);
    }
    let text = |i: usize| unescape(fields[i], 64);
    let expr_field = |i: usize| unescape(fields[i], MAX_RULE_EXPR_BYTES * 2 + 1);
    let has_exprs = fields.len() >= 19;
    let has_pin = extended || fields.len() == 20;
    let size_expr = if has_exprs {
        parse_rule_expr_pair(&expr_field(17)?)?
    } else {
        None
    };
    let move_expr = if has_exprs {
        parse_rule_expr_pair(&expr_field(18)?)?
    } else {
        None
    };
    let raw_expr =
        |i: usize, old: Option<(String, String)>| -> Result<Option<(String, String)>, String> {
            if !extended {
                return Ok(old);
            }
            let raw = unescape(fields[i], MAX_RULE_EXPR_PAIR_BYTES * 2 + 1)?;
            if raw.is_empty() {
                return Ok(old);
            }
            if old.is_some() {
                return Err("invalid rule expression".to_string());
            }
            crate::rule_expr::parse_expression_pair(&raw)
                .map(Some)
                .map_err(|_| "invalid rule expression".to_string())
        };
    let size_expr = raw_expr(24, size_expr)?;
    let move_expr = raw_expr(25, move_expr)?;
    let unsupported = {
        let raw = text(15)?;
        if raw.is_empty() || raw.len() > 5 || !raw.bytes().all(|b| b.is_ascii_digit()) {
            return Err("invalid rule unsupported count".to_string());
        }
        let n: u32 = raw
            .parse()
            .map_err(|_| "invalid rule unsupported count".to_string())?;
        if n > MAX_RULE_UNSUPPORTED {
            return Err("rule unsupported count out of range".to_string());
        }
        n
    };
    let props = RuleProps {
        float: parse_rule_bool(&text(6)?)?,
        center: parse_rule_bool(&text(7)?)?,
        size: parse_rule_size(&text(8)?)?,
        move_to: parse_rule_move(&text(9)?)?,
        fullscreen: parse_rule_bool(&text(10)?)?,
        maximize: parse_rule_bool(&text(11)?)?,
        border_size: match text(12)?.as_str() {
            "" => None,
            raw => {
                if raw.len() > 3 || !raw.bytes().all(|b| b.is_ascii_digit()) {
                    return Err("invalid rule border".to_string());
                }
                let n: u32 = raw.parse().map_err(|_| "invalid rule border".to_string())?;
                (n <= MAX_RULE_BORDER)
                    .then_some(Some(n))
                    .ok_or_else(|| "rule border out of range".to_string())?
            }
        },
        no_initial_focus: parse_rule_bool(&text(13)?)?,
        tile: match text(14)?.as_str() {
            "" | "0" => false,
            "1" => true,
            _ => return Err("invalid rule tile".to_string()),
        },
        opacity: if fields.len() >= 17 {
            parse_rule_opacity(&text(16)?)?
        } else {
            None
        },
        size_expr,
        move_expr,
        pin: if has_pin {
            parse_rule_bool(&text(19)?)?
        } else {
            None
        },
        no_follow_mouse: if has_extended_props {
            parse_rule_bool(&text(26)?)?
        } else {
            None
        },
        no_dim: if has_extended_props {
            parse_rule_bool(&text(27)?)?
        } else {
            None
        },
        idle_inhibit: if has_extended_props {
            parse_rule_idle(&text(28)?)?
        } else {
            None
        },
        keep_aspect_ratio: if has_extended_props {
            parse_rule_bool(&text(29)?)?
        } else {
            None
        },
        no_screen_share: if has_extended_props {
            parse_rule_bool(&text(30)?)?
        } else {
            None
        },
        unsupported,
    };
    Ok(WindowRule { props, ..rule })
}

/// Closed placement mode returned by a rule policy evaluation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PolicyMode {
    #[default]
    None,
    Maximized,
    Fullscreen,
}

impl PolicyMode {
    pub fn as_u8(self) -> u8 {
        match self {
            Self::None => 0,
            Self::Maximized => 1,
            Self::Fullscreen => 2,
        }
    }

    pub fn from_u8(value: &str) -> Option<Self> {
        match value {
            "0" => Some(Self::None),
            "1" => Some(Self::Maximized),
            "2" => Some(Self::Fullscreen),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PolicyResult {
    pub tags: Vec<String>,
    pub floating: bool,
    pub center: bool,
    pub size: Option<(u32, u32)>,
    pub move_to: Option<(i32, i32)>,
    pub mode: PolicyMode,
    pub border_size: Option<u32>,
    pub no_initial_focus: bool,
    pub opacity: Option<(u16, u16)>,
    pub pinned: bool,
    pub unsupported: u32,
    /// Evaluation needed real window dimensions that were not yet known; the
    /// authority may perform one bounded deferred post-map re-evaluation with
    /// actual dimensions instead of guessing a coordinate or size.
    pub deferred: bool,
    /// D234 closed rule properties; `None` means no matching rule specified
    /// the property (legacy wire remains unchanged in that case).
    pub no_follow_mouse: Option<bool>,
    pub no_dim: Option<bool>,
    pub idle_inhibit: Option<RuleIdleInhibit>,
    pub keep_aspect_ratio: Option<bool>,
    pub no_screen_share: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PolicyRequest {
    pub token: u64,
    pub generation: u64,
    pub workspace: u32,
    pub class: String,
    pub title: String,
    pub tags: Vec<String>,
    pub monitor: Option<(u32, u32)>,
    /// Actual logical window dimensions when known; `None` is explicit unknown
    /// (legacy requests without the field are also unknown, never invented).
    pub window: Option<(u32, u32)>,
}

/// Closed env variable name/value envelope reported by `hl.env`.
pub fn valid_env_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_ENV_NAME_BYTES
        && name
            .as_bytes()
            .first()
            .is_some_and(|b| *b == b'_' || b.is_ascii_alphabetic())
        && name.bytes().all(|b| b == b'_' || b.is_ascii_alphanumeric())
}

pub fn valid_env_value(value: &str) -> bool {
    value.len() <= MAX_ENV_VALUE_BYTES
        && value
            .bytes()
            .all(|b| (!b.is_ascii_control() && b != 0x7f) && b != b'\n' && b != b'\r')
}

pub fn valid_rule_tag(tag: &str) -> bool {
    !tag.is_empty()
        && tag.len() <= MAX_RULE_TAG_BYTES
        && tag
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b'*'))
}

pub fn encode_hex_field(value: &str, max_bytes: usize) -> Result<String, String> {
    if value.len() > max_bytes || value.chars().any(char::is_control) {
        return Err("invalid policy text".to_string());
    }
    if value.is_empty() {
        return Ok("-".to_string());
    }
    let mut out = String::with_capacity(value.len() * 2);
    for byte in value.as_bytes() {
        let _ = write!(out, "{byte:02x}");
    }
    Ok(out)
}

fn hex_digit(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

pub fn decode_hex_field(
    value: &str,
    max_bytes: usize,
    allow_empty_dash: bool,
) -> Result<String, String> {
    if allow_empty_dash && value == "-" {
        return Ok(String::new());
    }
    if value.is_empty() || !value.len().is_multiple_of(2) || value.len() > max_bytes * 2 {
        return Err("invalid policy hex".to_string());
    }
    let raw = value.as_bytes();
    let mut bytes = Vec::with_capacity(raw.len() / 2);
    let mut i = 0;
    while i < raw.len() {
        let hi = hex_digit(raw[i]).ok_or_else(|| "invalid policy hex".to_string())?;
        let lo = hex_digit(raw[i + 1]).ok_or_else(|| "invalid policy hex".to_string())?;
        bytes.push((hi << 4) | lo);
        i += 2;
    }
    let text = String::from_utf8(bytes).map_err(|_| "policy hex is not utf-8".to_string())?;
    if text.chars().any(char::is_control) {
        return Err("policy hex contains control characters".to_string());
    }
    Ok(text)
}

fn parse_positive_u64(raw: &str, what: &str) -> Result<u64, String> {
    if raw.is_empty() || raw.len() > 20 || !raw.bytes().all(|b| b.is_ascii_digit()) {
        return Err(format!("invalid policy {what}"));
    }
    let value: u64 = raw.parse().map_err(|_| format!("invalid policy {what}"))?;
    if value == 0 {
        return Err(format!("policy {what} must be non-zero"));
    }
    Ok(value)
}

fn parse_policy_tags(text: &str) -> Result<Vec<String>, String> {
    let mut tags = Vec::new();
    if text.is_empty() {
        return Ok(tags);
    }
    let mut total = 0usize;
    for tag in text.split(',') {
        if !valid_rule_tag(tag) {
            return Err("invalid policy tag".to_string());
        }
        total = total.saturating_add(tag.len());
        if tags.len() >= MAX_RULE_TAGS || total > MAX_RULE_TAG_TOTAL_BYTES {
            return Err("policy tags too large".to_string());
        }
        if !tags.iter().any(|existing| existing == tag) {
            tags.push(tag.to_string());
        }
    }
    Ok(tags)
}

fn parse_policy_monitor_dim(raw: &str) -> Result<u32, String> {
    if raw.is_empty()
        || raw.len() > 5
        || !raw.bytes().all(|b| b.is_ascii_digit())
        || (raw.len() > 1 && raw.starts_with('0'))
    {
        return Err("invalid policy dimension".to_string());
    }
    let value: u32 = raw
        .parse()
        .map_err(|_| "invalid policy dimension".to_string())?;
    if value == 0 || value > MAX_POLICY_MONITOR_DIM {
        return Err("policy dimension out of range".to_string());
    }
    Ok(value)
}

fn parse_policy_window_dims(w: &str, h: &str) -> Result<Option<(u32, u32)>, String> {
    match (w, h) {
        ("-", "-") => Ok(None),
        ("-", _) | (_, "-") => Err("invalid policy window dimensions".to_string()),
        _ => Ok(Some((
            parse_policy_monitor_dim(w)?,
            parse_policy_monitor_dim(h)?,
        ))),
    }
}

fn validate_policy_monitor(monitor_w: u32, monitor_h: u32) -> Result<(), String> {
    if monitor_w == 0
        || monitor_h == 0
        || monitor_w > MAX_POLICY_MONITOR_DIM
        || monitor_h > MAX_POLICY_MONITOR_DIM
    {
        return Err("invalid policy monitor dimensions".to_string());
    }
    Ok(())
}

/// Encode one bounded authority -> adapter pre-map policy query:
/// `policy? <token> <generation> <workspace> <class-hex> <title-hex> <monitor_w> <monitor_h>`.
/// Shared encoder. `window` is `None` for legacy requests without the
/// dimensions field (interpreted as unknown) and `Some(option)` to emit the
/// explicit strict `- -`/`w h` window dimension pair.
#[allow(clippy::too_many_arguments)]
fn encode_policy_request_inner(
    token: u64,
    generation: u64,
    workspace: u32,
    class: &str,
    title: &str,
    tags: Option<&[String]>,
    monitor_w: u32,
    monitor_h: u32,
    window: Option<Option<(u32, u32)>>,
) -> Result<String, String> {
    if token == 0 || generation == 0 {
        return Err("invalid policy token".to_string());
    }
    if workspace == 0 || workspace > MAX_POLICY_WORKSPACE {
        return Err("invalid policy workspace".to_string());
    }
    validate_policy_monitor(monitor_w, monitor_h)?;
    let class_hex = encode_hex_field(class, MAX_POLICY_CLASS_BYTES)?;
    let title_hex = encode_hex_field(title, MAX_POLICY_TITLE_BYTES)?;
    let mut fields = format!("policy? {token} {generation} {workspace} {class_hex} {title_hex}");
    if let Some(tags) = tags {
        let mut total = 0usize;
        for tag in tags {
            if !valid_rule_tag(tag) {
                return Err("invalid policy tag".to_string());
            }
            total = total.saturating_add(tag.len());
        }
        if tags.len() > MAX_RULE_TAGS || total > MAX_RULE_TAG_TOTAL_BYTES {
            return Err("policy tags too large".to_string());
        }
        let tags_hex = encode_hex_field(&tags.join(","), MAX_RULE_TAG_TOTAL_BYTES)?;
        let _ = write!(fields, " {tags_hex}");
    }
    let _ = write!(fields, " {monitor_w} {monitor_h}");
    if let Some(window) = window {
        match window {
            Some((w, h)) => {
                validate_policy_monitor(w, h)?;
                let _ = write!(fields, " {w} {h}");
            }
            None => fields.push_str(" - -"),
        }
    }
    Ok(fields)
}

#[allow(clippy::too_many_arguments)]
pub fn encode_policy_request(
    token: u64,
    generation: u64,
    workspace: u32,
    class: &str,
    title: &str,
    monitor_w: u32,
    monitor_h: u32,
) -> Result<String, String> {
    encode_policy_request_inner(
        token, generation, workspace, class, title, None, monitor_w, monitor_h, None,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn encode_policy_request_with_window(
    token: u64,
    generation: u64,
    workspace: u32,
    class: &str,
    title: &str,
    monitor_w: u32,
    monitor_h: u32,
    window: Option<(u32, u32)>,
) -> Result<String, String> {
    encode_policy_request_inner(
        token,
        generation,
        workspace,
        class,
        title,
        None,
        monitor_w,
        monitor_h,
        Some(window),
    )
}

#[allow(clippy::too_many_arguments)]
pub fn encode_policy_request_with_tags(
    token: u64,
    generation: u64,
    workspace: u32,
    class: &str,
    title: &str,
    tags: &[String],
    monitor_w: u32,
    monitor_h: u32,
) -> Result<String, String> {
    encode_policy_request_inner(
        token,
        generation,
        workspace,
        class,
        title,
        Some(tags),
        monitor_w,
        monitor_h,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn encode_policy_request_with_tags_window(
    token: u64,
    generation: u64,
    workspace: u32,
    class: &str,
    title: &str,
    tags: &[String],
    monitor_w: u32,
    monitor_h: u32,
    window: Option<(u32, u32)>,
) -> Result<String, String> {
    encode_policy_request_inner(
        token,
        generation,
        workspace,
        class,
        title,
        Some(tags),
        monitor_w,
        monitor_h,
        Some(window),
    )
}

pub fn parse_policy_request(line: &str) -> Result<PolicyRequest, String> {
    let fields: Vec<&str> = line.split_whitespace().collect();
    if !(6..=11).contains(&fields.len()) || fields[0] != "policy?" {
        return Err("malformed policy request".to_string());
    }
    let token = parse_positive_u64(fields[1], "token")?;
    let generation = parse_positive_u64(fields[2], "generation")?;
    if fields[3].is_empty() || fields[3].len() > 2 || !fields[3].bytes().all(|b| b.is_ascii_digit())
    {
        return Err("invalid policy workspace".to_string());
    }
    let workspace: u32 = fields[3]
        .parse()
        .map_err(|_| "invalid policy workspace".to_string())?;
    if workspace == 0 || workspace > MAX_POLICY_WORKSPACE {
        return Err("policy workspace out of range".to_string());
    }
    let tags = if matches!(fields.len(), 7 | 9 | 11) {
        parse_policy_tags(&decode_hex_field(
            fields[6],
            MAX_RULE_TAG_TOTAL_BYTES,
            true,
        )?)?
    } else {
        Vec::new()
    };
    let monitor = match fields.len() {
        6 | 7 => None,
        8 | 10 => Some((
            parse_policy_monitor_dim(fields[6])?,
            parse_policy_monitor_dim(fields[7])?,
        )),
        _ => Some((
            parse_policy_monitor_dim(fields[7])?,
            parse_policy_monitor_dim(fields[8])?,
        )),
    };
    let window = match fields.len() {
        10 => parse_policy_window_dims(fields[8], fields[9])?,
        11 => parse_policy_window_dims(fields[9], fields[10])?,
        _ => None,
    };
    Ok(PolicyRequest {
        token,
        generation,
        workspace,
        class: decode_hex_field(fields[4], MAX_POLICY_CLASS_BYTES, true)?,
        title: decode_hex_field(fields[5], MAX_POLICY_TITLE_BYTES, true)?,
        tags,
        monitor,
        window,
    })
}

pub fn validate_policy_result(result: &PolicyResult) -> Result<(), String> {
    if result.tags.len() > MAX_RULE_TAGS {
        return Err("too many policy tags".to_string());
    }
    let mut total = 0usize;
    for tag in &result.tags {
        if !valid_rule_tag(tag) {
            return Err("invalid policy tag".to_string());
        }
        total += tag.len();
    }
    if total > MAX_RULE_TAG_TOTAL_BYTES {
        return Err("policy tags too large".to_string());
    }
    if let Some((w, h)) = result.size {
        if w == 0 || h == 0 || w > MAX_RULE_SIZE || h > MAX_RULE_SIZE {
            return Err("policy size out of range".to_string());
        }
    }
    if let Some((x, y)) = result.move_to {
        if x.unsigned_abs() > MAX_RULE_COORD as u32 || y.unsigned_abs() > MAX_RULE_COORD as u32 {
            return Err("policy move out of range".to_string());
        }
    }
    if result.border_size.is_some_and(|n| n > MAX_RULE_BORDER) {
        return Err("policy border out of range".to_string());
    }
    if let Some((active, inactive)) = result.opacity {
        if active > MAX_OPACITY_MILLI || inactive > MAX_OPACITY_MILLI {
            return Err("policy opacity out of range".to_string());
        }
    }
    if result.unsupported > MAX_RULE_UNSUPPORTED {
        return Err("policy unsupported count out of range".to_string());
    }
    Ok(())
}

/// Encode one closed adapter -> authority policy result:
/// `policy <token> <generation> <tags-hex> <float> <center> <size> <move> <mode> <border> <focus> <unsupported> <opacity-active> <opacity-inactive> <pinned>`.
pub fn encode_policy_result(
    token: u64,
    generation: u64,
    result: &PolicyResult,
) -> Result<String, String> {
    if token == 0 || generation == 0 {
        return Err("invalid policy token".to_string());
    }
    validate_policy_result(result)?;
    let tags = encode_hex_field(&result.tags.join(","), MAX_RULE_TAG_TOTAL_BYTES)?;
    let size = match result.size {
        Some((w, h)) => format!("{w}x{h}"),
        None => "-".to_string(),
    };
    let move_to = match result.move_to {
        Some((x, y)) => format!("{x}x{y}"),
        None => "-".to_string(),
    };
    let border = match result.border_size {
        Some(n) => n.to_string(),
        None => "-".to_string(),
    };
    let (opacity_active, opacity_inactive) = match result.opacity {
        Some((active, inactive)) => (active.to_string(), inactive.to_string()),
        None => ("-".to_string(), "-".to_string()),
    };
    let base = format!(
        "policy {token} {generation} {tags} {} {} {size} {move_to} {} {border} {} {} {opacity_active} {opacity_inactive} {}",
        u8::from(result.floating),
        u8::from(result.center),
        result.mode.as_u8(),
        u8::from(result.no_initial_focus),
        result.unsupported,
        u8::from(result.pinned),
    );
    let has_ext = result.no_follow_mouse.is_some()
        || result.no_dim.is_some()
        || result.idle_inhibit.is_some()
        || result.keep_aspect_ratio.is_some()
        || result.no_screen_share.is_some();
    if has_ext {
        let opt_bool = |value: Option<bool>| match value {
            Some(true) => "1",
            Some(false) => "0",
            None => "-",
        };
        let idle = result.idle_inhibit.map_or("-", RuleIdleInhibit::as_str);
        return Ok(format!(
            "{base} {} {} {} {idle} {} {}",
            u8::from(result.deferred),
            opt_bool(result.no_follow_mouse),
            opt_bool(result.no_dim),
            opt_bool(result.keep_aspect_ratio),
            opt_bool(result.no_screen_share),
        ));
    }
    if result.deferred {
        Ok(format!("{base} 1"))
    } else {
        Ok(base)
    }
}

pub fn parse_policy_result(line: &str) -> Result<(u64, u64, PolicyResult), String> {
    let fields: Vec<&str> = line.split_whitespace().collect();
    if !matches!(fields.len(), 12 | 14 | 15 | 16 | 21) || fields[0] != "policy" {
        return Err("malformed policy result".to_string());
    }
    let extended = fields.len() == 21;
    let token = parse_positive_u64(fields[1], "token")?;
    let generation = parse_positive_u64(fields[2], "generation")?;
    let tags = parse_policy_tags(&decode_hex_field(
        fields[3],
        MAX_RULE_TAG_TOTAL_BYTES,
        true,
    )?)?;
    let bool01 = |raw: &str, what: &str| -> Result<bool, String> {
        match raw {
            "0" => Ok(false),
            "1" => Ok(true),
            _ => Err(format!("invalid policy {what}")),
        }
    };
    let size = match fields[6] {
        "-" => None,
        raw => parse_rule_size(raw)?,
    };
    let move_to = match fields[7] {
        "-" => None,
        raw => parse_rule_move(raw)?,
    };
    let mode = PolicyMode::from_u8(fields[8]).ok_or_else(|| "invalid policy mode".to_string())?;
    let border_size = match fields[9] {
        "-" => None,
        raw => {
            if raw.len() > 3 || !raw.bytes().all(|b| b.is_ascii_digit()) {
                return Err("invalid policy border".to_string());
            }
            let n: u32 = raw
                .parse()
                .map_err(|_| "invalid policy border".to_string())?;
            if n > MAX_RULE_BORDER {
                return Err("policy border out of range".to_string());
            }
            Some(n)
        }
    };
    let unsupported: u32 = if fields[11].is_empty()
        || fields[11].len() > 5
        || !fields[11].bytes().all(|b| b.is_ascii_digit())
    {
        return Err("invalid policy unsupported count".to_string());
    } else {
        let n: u32 = fields[11]
            .parse()
            .map_err(|_| "invalid policy unsupported count".to_string())?;
        if n > MAX_RULE_UNSUPPORTED {
            return Err("policy unsupported count out of range".to_string());
        }
        n
    };
    let opacity = if fields.len() >= 14 {
        match (fields[12], fields[13]) {
            ("-", "-") => None,
            (active_raw, inactive_raw) => {
                if active_raw.is_empty()
                    || active_raw.len() > 4
                    || !active_raw.bytes().all(|b| b.is_ascii_digit())
                    || inactive_raw.is_empty()
                    || inactive_raw.len() > 4
                    || !inactive_raw.bytes().all(|b| b.is_ascii_digit())
                {
                    return Err("invalid policy opacity".to_string());
                }
                let active: u16 = active_raw
                    .parse()
                    .map_err(|_| "invalid policy opacity".to_string())?;
                let inactive: u16 = inactive_raw
                    .parse()
                    .map_err(|_| "invalid policy opacity".to_string())?;
                if active > MAX_OPACITY_MILLI || inactive > MAX_OPACITY_MILLI {
                    return Err("policy opacity out of range".to_string());
                }
                Some((active, inactive))
            }
        }
    } else {
        None
    };
    let pinned = if fields.len() >= 15 {
        bool01(fields[14], "pinned")?
    } else {
        false
    };
    let deferred = if fields.len() == 16 || extended {
        bool01(fields[15], "deferred")?
    } else {
        false
    };
    let opt_bool = |raw: &str, what: &str| -> Result<Option<bool>, String> {
        match raw {
            "-" => Ok(None),
            "0" => Ok(Some(false)),
            "1" => Ok(Some(true)),
            _ => Err(format!("invalid policy {what}")),
        }
    };
    let (no_follow_mouse, no_dim, idle_inhibit, keep_aspect_ratio, no_screen_share) = if extended {
        (
            opt_bool(fields[16], "no_follow_mouse")?,
            opt_bool(fields[17], "no_dim")?,
            match fields[18] {
                "-" => None,
                raw => Some(
                    RuleIdleInhibit::parse(raw)
                        .ok_or_else(|| "invalid policy idle_inhibit".to_string())?,
                ),
            },
            opt_bool(fields[19], "keep_aspect_ratio")?,
            opt_bool(fields[20], "no_screen_share")?,
        )
    } else {
        (None, None, None, None, None)
    };
    let result = PolicyResult {
        tags,
        floating: bool01(fields[4], "floating")?,
        center: bool01(fields[5], "center")?,
        size,
        move_to,
        mode,
        border_size,
        no_initial_focus: bool01(fields[10], "focus")?,
        opacity,
        pinned,
        unsupported,
        deferred,
        no_follow_mouse,
        no_dim,
        idle_inhibit,
        keep_aspect_ratio,
        no_screen_share,
    };
    validate_policy_result(&result)?;
    Ok((token, generation, result))
}

fn parse_timer_fields(fields: &[&str]) -> Result<ShimTimer, String> {
    if fields.len() != 3 {
        return Err("malformed shim timer record".to_string());
    }
    let callback_id: u32 = fields[0]
        .parse()
        .map_err(|_| "invalid timer callback id".to_string())?;
    if callback_id == 0 || callback_id as usize > MAX_CALLBACKS {
        return Err("timer callback id out of range".to_string());
    }
    let timeout_ms: u32 = fields[1]
        .parse()
        .map_err(|_| "invalid timer timeout".to_string())?;
    if timeout_ms == 0 || timeout_ms > MAX_TIMER_MS {
        return Err("timer timeout out of range".to_string());
    }
    let repeat = match fields[2] {
        "oneshot" => false,
        "repeat" | "repeating" => true,
        _ => return Err("unsupported timer type".to_string()),
    };
    Ok(ShimTimer {
        callback_id,
        timeout_ms,
        repeat,
    })
}

fn parse_action_window(raw: &str) -> Result<Option<String>, String> {
    if raw == "-" {
        return Ok(None);
    }
    let hex = raw
        .strip_prefix("address:0x")
        .ok_or_else(|| "invalid action window".to_string())?;
    if hex.is_empty()
        || hex.len() > 16
        || !hex.bytes().all(|byte| byte.is_ascii_hexdigit())
        || u64::from_str_radix(hex, 16).map_err(|_| "invalid action window".to_string())? == 0
    {
        return Err("invalid action window".to_string());
    }
    Ok(Some(format!("address:0x{}", hex.to_ascii_lowercase())))
}

fn parse_action_int(raw: &str, max_abs: i32) -> Result<i32, String> {
    let digits = raw.strip_prefix('-').unwrap_or(raw);
    if digits.is_empty()
        || digits.len() > 10
        || !digits.bytes().all(|byte| byte.is_ascii_digit())
        || (digits.len() > 1 && digits.starts_with('0'))
        || (raw.starts_with('-') && digits == "0")
    {
        return Err("invalid action integer".to_string());
    }
    let value: i64 = raw
        .parse()
        .map_err(|_| "invalid action integer".to_string())?;
    if value < -i64::from(max_abs) || value > i64::from(max_abs) {
        return Err("action integer out of range".to_string());
    }
    Ok(value as i32)
}

fn parse_action_u32(raw: &str, min: u32, max: u32) -> Result<u32, String> {
    if raw.is_empty()
        || raw.len() > 10
        || !raw.bytes().all(|byte| byte.is_ascii_digit())
        || (raw.len() > 1 && raw.starts_with('0'))
    {
        return Err("invalid action dimension".to_string());
    }
    let value: u32 = raw
        .parse()
        .map_err(|_| "invalid action dimension".to_string())?;
    if value < min || value > max {
        return Err("action dimension out of range".to_string());
    }
    Ok(value)
}

fn parse_action_workspace(raw: &str) -> Result<String, String> {
    if let Some(name) = raw.strip_prefix("special:") {
        let special =
            SpecialName::parse(name).ok_or_else(|| "invalid action workspace".to_string())?;
        return Ok(format!("special:{}", special.as_str()));
    }
    let value = parse_action_u32(raw, 1, MAX_WORKSPACE_SLOTS)?;
    Ok(value.to_string())
}

/// Parse one bounded runtime action line emitted by the Lua shim:
/// `action key_state <token> <mods-mask> <keycode> <down|up>` or a closed
/// `action window <op> ...` / `action focus_*` window operation.
pub fn parse_runtime_action(line: &str) -> Result<RuntimeAction, String> {
    if let Some(hex) = line.strip_prefix("action exec_cmd ") {
        if line.len() > 16 + MAX_COMMAND_BYTES * 2 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("malformed runtime action".to_string());
        }
        let command = decode_hex_field(hex, MAX_COMMAND_BYTES, false)
            .map_err(|_| "invalid action command".to_string())?;
        let command = validate_command(&command)?;
        return Ok(RuntimeAction::ExecCmd { command });
    }
    if line.len() > MAX_RUNTIME_ACTION_BYTES || line.chars().any(char::is_control) {
        return Err("malformed runtime action".to_string());
    }
    let fields: Vec<&str> = line.split_whitespace().collect();
    if fields.len() < 2 || fields[0] != "action" {
        return Err("malformed runtime action".to_string());
    }
    if fields[1] == "key_state" {
        if fields.len() != 6 {
            return Err("malformed runtime action".to_string());
        }
        let token: u32 = fields[2]
            .parse()
            .map_err(|_| "invalid action token".to_string())?;
        if token == 0 || token > MAX_ACTION_TOKEN {
            return Err("action token out of range".to_string());
        }
        let mods: u32 = fields[3]
            .parse()
            .map_err(|_| "invalid action modifiers".to_string())?;
        let keycode: u32 = fields[4]
            .parse()
            .map_err(|_| "invalid action keycode".to_string())?;
        if mods == 0 || mods & !MOD_ALLOWED_MASK != 0 {
            return Err("unsupported action modifiers".to_string());
        }
        let allowed = ["A", "C", "V", "X"];
        if !allowed
            .iter()
            .any(|key| parse_key_token(key) == Some(keycode))
        {
            return Err("unsupported action key".to_string());
        }
        let down = match fields[5] {
            "down" => true,
            "up" => false,
            _ => return Err("invalid action state".to_string()),
        };
        return Ok(RuntimeAction::KeyState {
            token,
            mods,
            keycode,
            down,
        });
    }
    if fields[1] == "focus_window" {
        if fields.len() != 3 {
            return Err("malformed runtime action".to_string());
        }
        let window =
            parse_action_window(fields[2])?.ok_or_else(|| "missing action window".to_string())?;
        return Ok(RuntimeAction::FocusWindow { window });
    }
    if fields[1] == "focus_workspace" {
        if fields.len() != 3 {
            return Err("malformed runtime action".to_string());
        }
        let workspace = parse_action_u32(fields[2], 1, MAX_WORKSPACE_SLOTS)?;
        return Ok(RuntimeAction::FocusWorkspace { workspace });
    }
    if fields[1] != "window" || fields.len() < 4 {
        return Err("malformed runtime action".to_string());
    }
    let op = fields[2];
    let window = parse_action_window(fields[3])?;
    match op {
        "tag" => {
            if fields.len() != 5 {
                return Err("malformed runtime action".to_string());
            }
            let raw = fields[4];
            let (add, name) = match raw.as_bytes().first() {
                Some(b'+') => (true, &raw[1..]),
                Some(b'-') => (false, &raw[1..]),
                _ => return Err("invalid action tag".to_string()),
            };
            if !valid_rule_tag(name) {
                return Err("invalid action tag".to_string());
            }
            Ok(RuntimeAction::WindowTag {
                window,
                add,
                tag: name.to_string(),
            })
        }
        "center" => {
            if fields.len() != 4 {
                return Err("malformed runtime action".to_string());
            }
            Ok(RuntimeAction::WindowCenter { window })
        }
        "move_workspace" => {
            if fields.len() != 6 {
                return Err("malformed runtime action".to_string());
            }
            let workspace = parse_action_workspace(fields[4])?;
            let follow = match fields[5] {
                "follow" => true,
                "nofollow" => false,
                _ => return Err("invalid action follow".to_string()),
            };
            Ok(RuntimeAction::WindowMoveWorkspace {
                window,
                workspace,
                follow,
            })
        }
        "move_xy" => {
            if fields.len() != 6 {
                return Err("malformed runtime action".to_string());
            }
            let x = parse_action_int(fields[4], MAX_ACTION_DIM as i32)?;
            let y = parse_action_int(fields[5], MAX_ACTION_DIM as i32)?;
            Ok(RuntimeAction::WindowMoveFloat { window, x, y })
        }
        "move_rel" => {
            if fields.len() != 6 {
                return Err("malformed runtime action".to_string());
            }
            let x = parse_action_int(fields[4], MAX_MOVE_REL_STEP)?;
            let y = parse_action_int(fields[5], MAX_MOVE_REL_STEP)?;
            Ok(RuntimeAction::WindowMoveRelative { window, x, y })
        }
        "resize_rel" => {
            if fields.len() != 6 {
                return Err("malformed runtime action".to_string());
            }
            let x = parse_action_int(fields[4], MAX_RESIZE_PIXELS)?;
            let y = parse_action_int(fields[5], MAX_RESIZE_PIXELS)?;
            if x == 0 && y == 0 {
                return Err("invalid action resize".to_string());
            }
            Ok(RuntimeAction::WindowResizeRelative { window, x, y })
        }
        "resize_abs" => {
            if fields.len() != 6 {
                return Err("malformed runtime action".to_string());
            }
            let width = parse_action_u32(fields[4], 1, MAX_ACTION_DIM)?;
            let height = parse_action_u32(fields[5], 1, MAX_ACTION_DIM)?;
            Ok(RuntimeAction::WindowResizeFloat {
                window,
                width,
                height,
            })
        }
        "float" => {
            if fields.len() != 5 {
                return Err("malformed runtime action".to_string());
            }
            let action = match fields[4] {
                "toggle" => "toggle",
                "on" => "on",
                "off" => "off",
                _ => return Err("invalid action float".to_string()),
            };
            Ok(RuntimeAction::WindowFloat { window, action })
        }
        "fullscreen" => {
            if fields.len() != 6 {
                return Err("malformed runtime action".to_string());
            }
            let mode = match fields[4] {
                "fullscreen" => "fullscreen",
                "maximized" => "maximized",
                _ => return Err("invalid action fullscreen".to_string()),
            };
            let action = match fields[5] {
                "toggle" => "toggle",
                "set" => "set",
                "unset" => "unset",
                _ => return Err("invalid action fullscreen".to_string()),
            };
            if mode == "maximized" && action == "toggle" {
                return Err("invalid action fullscreen".to_string());
            }
            Ok(RuntimeAction::WindowFullscreen {
                window,
                mode,
                action,
            })
        }
        _ => Err("unsupported runtime action".to_string()),
    }
}

/// Parse one bounded runtime env update line: `env\t<name>\t<hex-value>`.
pub fn parse_runtime_env(line: &str) -> Result<(String, String), String> {
    if line.len() > 2 + MAX_ENV_NAME_BYTES + 1 + MAX_ENV_VALUE_BYTES * 2
        || line.chars().any(|ch| ch.is_control() && ch != '\t')
    {
        return Err("malformed runtime env".to_string());
    }
    let fields: Vec<&str> = line.split('\t').collect();
    if fields.len() != 3 || fields[0] != "env" || !valid_env_name(fields[1]) {
        return Err("malformed runtime env".to_string());
    }
    let value = if fields[2].is_empty() {
        String::new()
    } else {
        decode_hex_field(fields[2], MAX_ENV_VALUE_BYTES, true)?
    };
    if !valid_env_value(&value) {
        return Err("invalid runtime env value".to_string());
    }
    Ok((fields[1].to_string(), value))
}

/// Parse one bounded runtime timer registration line:
/// `timer <callback-id> <timeout-ms> <oneshot|repeat>`.
pub fn parse_runtime_timer(line: &str) -> Result<ShimTimer, String> {
    let fields: Vec<&str> = line.split_whitespace().collect();
    if fields.len() != 4 || fields[0] != "timer" {
        return Err("malformed runtime timer".to_string());
    }
    parse_timer_fields(&fields[1..])
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InvokedStatus {
    Ok,
    Error,
    Unavailable,
}

/// Parse one bounded runtime invoke completion line:
/// `invoked <seq> ok|error|unavailable`.
pub fn parse_runtime_invoked(line: &str) -> Result<(u32, InvokedStatus), String> {
    if line.len() > 64 || line.chars().any(char::is_control) {
        return Err("malformed runtime invoked".to_string());
    }
    let fields: Vec<&str> = line.split_whitespace().collect();
    if fields.len() != 3 || fields[0] != "invoked" {
        return Err("malformed runtime invoked".to_string());
    }
    let seq = parse_action_u32(fields[1], 1, MAX_ACTION_TOKEN)?;
    let status = match fields[2] {
        "ok" => InvokedStatus::Ok,
        "error" => InvokedStatus::Error,
        "unavailable" => InvokedStatus::Unavailable,
        _ => return Err("invalid invoked status".to_string()),
    };
    Ok((seq, status))
}

/// Parse one bounded runtime event registration line:
/// `on <allowed-event> <callback-id>`.
pub fn parse_runtime_on(line: &str) -> Result<(String, u32), String> {
    if line.len() > 128 || line.chars().any(char::is_control) {
        return Err("malformed runtime on".to_string());
    }
    let fields: Vec<&str> = line.split_whitespace().collect();
    if fields.len() != 3 || fields[0] != "on" || !event_allowed(fields[1]) {
        return Err("malformed runtime on".to_string());
    }
    let id = parse_action_u32(fields[2], 1, MAX_CALLBACKS as u32)?;
    Ok((fields[1].to_string(), id))
}

/// Parse one bounded runtime named-window-rule line emitted by the Lua shim
/// using the same closed tab-separated rule encoding as the load report. Only
/// named rules are accepted at runtime.
pub fn parse_runtime_rule(line: &str) -> Result<WindowRule, String> {
    if line.len() > 4096 || line.bytes().any(|b| b < 0x20 && b != b'\t') {
        return Err("malformed runtime rule".to_string());
    }
    let fields: Vec<&str> = line.split('\t').collect();
    if fields.first() != Some(&"rule") || !matches!(fields.len(), 26 | 31) {
        return Err("malformed runtime rule".to_string());
    }
    let rule = parse_rule_fields(&fields)?;
    if rule.name.is_empty() {
        return Err("runtime rule requires name".to_string());
    }
    Ok(rule)
}

/// Parse the accepted runtime dwindle workspace-rule line:
/// `workspace_rule_dwindle <1..10>`.
pub fn parse_runtime_workspace_rule_dwindle(line: &str) -> Result<u32, String> {
    if line.len() > 64 || line.chars().any(char::is_control) {
        return Err("malformed runtime workspace rule".to_string());
    }
    let fields: Vec<&str> = line.split_whitespace().collect();
    if fields.len() != 2 || fields[0] != "workspace_rule_dwindle" {
        return Err("malformed runtime workspace rule".to_string());
    }
    parse_action_u32(fields[1], 1, MAX_WORKSPACE_SLOTS)
}

/// Parse the closed runtime tiled-layout workspace-rule lines emitted by the
/// shim: `workspace_rule_dwindle <1..10>` / `workspace_rule_scrolling <1..10>`.
pub fn parse_runtime_workspace_rule_layout(line: &str) -> Result<(u32, &'static str), String> {
    if line.len() > 64 || line.chars().any(char::is_control) {
        return Err("malformed runtime workspace rule".to_string());
    }
    let fields: Vec<&str> = line.split_whitespace().collect();
    if fields.len() != 2 {
        return Err("malformed runtime workspace rule".to_string());
    }
    let layout = match fields[0] {
        "workspace_rule_dwindle" => "dwindle",
        "workspace_rule_scrolling" => "scrolling",
        _ => return Err("malformed runtime workspace rule".to_string()),
    };
    Ok((parse_action_u32(fields[1], 1, MAX_WORKSPACE_SLOTS)?, layout))
}

/// Parse one closed runtime default-layout config line emitted for the exact
/// `hl.config({ general = { layout = ... } })` shape.
pub fn parse_runtime_config_layout(line: &str) -> Result<&'static str, String> {
    if line.len() > 64 || line.chars().any(char::is_control) {
        return Err("malformed runtime config layout".to_string());
    }
    match line {
        "config_layout dwindle" => Ok("dwindle"),
        "config_layout scrolling" => Ok("scrolling"),
        _ => Err("malformed runtime config layout".to_string()),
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EvalRequest {
    WorkspaceMode { workspace: u32, mode: WorkspaceMode },
    Env { name: String, value: String },
}

fn parse_strict_slot(raw: &str) -> Option<u32> {
    if raw.is_empty()
        || raw.len() > 2
        || raw.starts_with('0')
        || !raw.bytes().all(|byte| byte.is_ascii_digit())
    {
        return None;
    }
    let value: u32 = raw.parse().ok()?;
    (1..=MAX_WORKSPACE_SLOTS).contains(&value).then_some(value)
}

/// Parse one bounded private eval-socket request line:
/// `workspace_mode <1..10> <dwindle|floating|scrolling>`.
pub fn parse_eval_request(line: &str) -> Result<EvalRequest, &'static str> {
    if line.is_empty()
        || line.len() > MAX_EVAL_REQUEST_BYTES
        || line.bytes().any(|byte| !(0x20..=0x7e).contains(&byte))
    {
        return Err("malformed");
    }
    let fields: Vec<&str> = line.split(' ').collect();
    if fields.iter().any(|field| field.is_empty()) {
        return Err("malformed");
    }
    if fields.first() == Some(&"env") {
        if fields.len() != 3 {
            return Err("malformed");
        }
        let name =
            decode_hex_field(fields[1], MAX_ENV_NAME_BYTES, false).map_err(|_| "malformed")?;
        let value =
            decode_hex_field(fields[2], MAX_ENV_VALUE_BYTES, true).map_err(|_| "malformed")?;
        if !valid_env_name(&name) || !valid_env_value(&value) {
            return Err("malformed");
        }
        return Ok(EvalRequest::Env { name, value });
    }
    if fields.len() != 3 {
        return Err("malformed");
    }
    if fields[0] != "workspace_mode" {
        return Err("malformed");
    }
    let Some(workspace) = parse_strict_slot(fields[1]) else {
        return Err("malformed");
    };
    let mode = match fields[2] {
        "dwindle" => WorkspaceMode::Dwindle,
        "floating" => WorkspaceMode::Floating,
        "scrolling" => WorkspaceMode::Scrolling,
        _ => return Err("malformed"),
    };
    Ok(EvalRequest::WorkspaceMode { workspace, mode })
}

fn truncate(value: &str, max: usize) -> String {
    if value.len() <= max {
        return value.to_string();
    }
    let mut end = max;
    while end > 0 && !value.is_char_boundary(end) {
        end -= 1;
    }
    value[..end].to_string()
}

const MAX_EVDEV_KEYCODE: u32 = 0x3ff;

fn supported_keycode(keycode: u32) -> bool {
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
        let keycode = match ch {
            b'A' => 30,
            b'B' => 48,
            b'C' => 46,
            b'D' => 32,
            b'E' => 18,
            b'F' => 33,
            b'G' => 34,
            b'H' => 35,
            b'I' => 23,
            b'J' => 36,
            b'K' => 37,
            b'L' => 38,
            b'M' => 50,
            b'N' => 49,
            b'O' => 24,
            b'P' => 25,
            b'Q' => 16,
            b'R' => 19,
            b'S' => 31,
            b'T' => 20,
            b'U' => 22,
            b'V' => 47,
            b'W' => 17,
            b'X' => 45,
            b'Y' => 21,
            b'Z' => 44,
            b'1' => 2,
            b'2' => 3,
            b'3' => 4,
            b'4' => 5,
            b'5' => 6,
            b'6' => 7,
            b'7' => 8,
            b'8' => 9,
            b'9' => 10,
            b'0' => 11,
            _ => return None,
        };
        return Some(keycode);
    }
    let keycode = match upper.as_str() {
        "RETURN" | "ENTER" => 28,
        "ESCAPE" | "ESC" => 1,
        "TAB" => 15,
        "BACKSPACE" => 14,
        "SPACE" => 57,
        "LEFT" => 105,
        "RIGHT" => 106,
        "UP" => 103,
        "DOWN" => 108,
        "COMMA" => 51,
        "PERIOD" | "DOT" => 52,
        "SLASH" => 53,
        "MINUS" => 12,
        "EQUAL" => 13,
        "GRAVE" => 41,
        "BACKSLASH" => 43,
        "SEMICOLON" => 39,
        "APOSTROPHE" => 40,
        "DELETE" | "DEL" => 111,
        "INSERT" | "INS" => 110,
        "HOME" => 102,
        "END" => 107,
        "PAGEUP" | "PAGE_UP" | "PRIOR" => 104,
        "PAGEDOWN" | "PAGE_DOWN" | "NEXT" => 109,
        "PRINT" | "PRINTSCREEN" | "SYSRQ" => 99,
        "PAUSE" => 119,
        "MENU" | "COMPOSE" => 127,
        "NUMLOCK" | "NUM_LOCK" => 69,
        "SCROLLLOCK" | "SCROLL_LOCK" => 70,
        "F1" => 59,
        "F2" => 60,
        "F3" => 61,
        "F4" => 62,
        "F5" => 63,
        "F6" => 64,
        "F7" => 65,
        "F8" => 66,
        "F9" => 67,
        "F10" => 68,
        "F11" => 87,
        "F12" => 88,
        "XF86AUDIORAISEVOLUME" => 115,
        "XF86AUDIOLOWERVOLUME" => 114,
        "XF86AUDIOMUTE" => 113,
        "XF86AUDIOMICMUTE" => 248,
        "XF86AUDIOPLAY" => 164,
        "XF86AUDIOPAUSE" => 201,
        "XF86AUDIONEXT" => 163,
        "XF86AUDIOPREV" => 165,
        "XF86AUDIOSTOP" => 166,
        "XF86MONBRIGHTNESSUP" => 225,
        "XF86MONBRIGHTNESSDOWN" => 224,
        "XF86KBDBRIGHTNESSUP" => 230,
        "XF86KBDBRIGHTNESSDOWN" => 229,
        "XF86KBDLIGHTONOFF" => 228,
        "XF86TOUCHPADTOGGLE" => 530,
        "XF86TOUCHPADON" => 531,
        "XF86TOUCHPADOFF" => 532,
        "XF86CALCULATOR" => 140,
        "XF86DISPLAY" => 227,
        "XF86EJECT" => 161,
        "XF86POWEROFF" => 116,
        _ => return None,
    };
    supported_keycode(keycode).then_some(keycode)
}

/// Parse a chord such as `SUPER + RETURN`, `SUPER + SHIFT + code:10` or
/// `SUPER + LEFT` into `(modifiers, keycode)`. Modified chords require at
/// least one known modifier; a bare token (no modifier) is accepted only for
/// dedicated non-typing keys (`XF86*`, PRINT, PAUSE, MENU/COMPOSE,
/// `mouse_down`/`mouse_up`).
pub fn parse_chord(keys: &str) -> Result<(u32, u32), String> {
    if keys.is_empty() || keys.len() > MAX_KEYS_BYTES {
        return Err("invalid chord length".to_string());
    }
    let parts: Vec<&str> = keys.split('+').map(str::trim).collect();
    if parts.len() == 1 {
        let upper = parts[0].to_ascii_uppercase();
        let bare = upper.starts_with("XF86")
            || matches!(
                upper.as_str(),
                "PRINT"
                    | "PRINTSCREEN"
                    | "SYSRQ"
                    | "PAUSE"
                    | "MENU"
                    | "COMPOSE"
                    | "MOUSE_DOWN"
                    | "MOUSE_UP"
                    | "MOUSE:272"
                    | "MOUSE:273"
            );
        if bare {
            if let Some(keycode) = parse_key_token(parts[0]) {
                return Ok((0, keycode));
            }
        }
        return Err("chord needs a modifier and a key".to_string());
    }
    if parts.iter().any(|p| p.is_empty()) {
        return Err("chord needs a modifier and a key".to_string());
    }
    let mut modifiers = 0u32;
    for token in &parts[..parts.len() - 1] {
        let modifier = parse_modifier(token).ok_or_else(|| "unsupported modifier".to_string())?;
        modifiers |= modifier;
    }
    if modifiers == 0 || modifiers & !MOD_ALLOWED_MASK != 0 {
        return Err("invalid modifiers".to_string());
    }
    let keycode =
        parse_key_token(parts[parts.len() - 1]).ok_or_else(|| "unsupported key".to_string())?;
    Ok((modifiers, keycode))
}

fn validate_command(payload: &str) -> Result<String, String> {
    let trimmed = payload.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_COMMAND_BYTES {
        return Err("invalid command length".to_string());
    }
    if trimmed.chars().any(|c| c.is_control() || c == '\u{7f}') {
        return Err("command contains control characters".to_string());
    }
    Ok(trimmed.to_string())
}

fn validate_alias(alias: &str) -> bool {
    !alias.is_empty()
        && alias.len() <= MAX_ALIAS_BYTES
        && alias
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
}

/// Validate and split a bounded global target (`app_id:name`, first colon;
/// `A-Za-z0-9_.:-` only).
fn validate_global_target(target: &str) -> bool {
    if target.is_empty() || target.len() > MAX_GLOBAL_TARGET_BYTES {
        return false;
    }
    let Some((app_id, name)) = target.split_once(':') else {
        return false;
    };
    if app_id.is_empty()
        || name.is_empty()
        || app_id.len() > MAX_GLOBAL_TARGET_PART_BYTES
        || name.len() > MAX_GLOBAL_TARGET_PART_BYTES
    {
        return false;
    }
    target
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b':' | b'-'))
}

struct Candidate {
    keycode: u32,
    modifiers: u32,
    action: CandidateAction,
    options: u8,
}

fn parse_options(raw: &str) -> Result<u8, ()> {
    let mut options = 0u8;
    for opt in raw.split(',') {
        match opt {
            "" | "description" => {}
            "locked" | "locked=1" => options |= OPTION_LOCKED,
            "repeating" | "repeating=1" => options |= OPTION_REPEATING,
            "non_consuming" | "non_consuming=1" => options |= OPTION_NON_CONSUMING,
            "mouse" | "mouse=1" => options |= OPTION_MOUSE,
            "locked=0" | "repeating=0" | "non_consuming=0" => {}
            _ => return Err(()),
        }
    }
    Ok(options)
}

fn encode_options(options: u8) -> String {
    let mut parts = Vec::new();
    if options & OPTION_LOCKED != 0 {
        parts.push("locked");
    }
    if options & OPTION_REPEATING != 0 {
        parts.push("repeating");
    }
    if options & OPTION_NON_CONSUMING != 0 {
        parts.push("non_consuming");
    }
    if options & OPTION_MOUSE != 0 {
        parts.push("mouse");
    }
    if parts.is_empty() {
        String::new()
    } else {
        format!(" {}", parts.join(","))
    }
}

enum CandidateAction {
    Native(NativeAction),
    Exec(String),
    Callback(u32),
    Global(String),
}

/// Translate recorded declarative bindings into validated native/alias wire
/// records. Unsupported constructs are counted and skipped explicitly;
/// structural/validation failures reject the entire configuration so the
/// adapter retains its last-known-good installation.
pub fn translate(report: &ShimReport, alias_prefix: &str) -> Result<Translation, String> {
    if alias_prefix.is_empty() || alias_prefix.len() > MAX_ALIAS_BYTES - 5 {
        return Err("invalid_alias".to_string());
    }
    let mut candidates: Vec<Candidate> = Vec::new();
    let mut index: BTreeMap<(u32, u32), usize> = BTreeMap::new();
    let mut skipped: BTreeMap<String, usize> = BTreeMap::new();
    let mut skipped_total = 0usize;
    let mut duplicate_shadows = 0usize;
    let mut skip = |reason: &str| {
        *skipped.entry(reason.to_string()).or_insert(0) += 1;
    };
    for raw in &report.raw_binds {
        if raw.class == "unsupported" {
            let reason = raw.payload.split(':').next().unwrap_or("unsupported");
            let reason = if reason.is_empty() {
                "unsupported"
            } else {
                reason
            };
            skip(reason);
            skipped_total += 1;
            continue;
        }
        let Ok(options) = parse_options(&raw.options) else {
            skip("option_unsupported");
            skipped_total += 1;
            continue;
        };
        let Ok((modifiers, keycode)) = parse_chord(&raw.keys) else {
            skip("keys_unsupported");
            skipped_total += 1;
            continue;
        };
        let action = if raw.class == "native" {
            let Some(native) = NativeAction::from_shim_payload(&raw.payload) else {
                skip("action_unsupported");
                skipped_total += 1;
                continue;
            };
            let interactive = matches!(
                native,
                NativeAction::WindowDrag | NativeAction::WindowResize
            );
            if interactive {
                if options != OPTION_MOUSE || !is_pointer_button_keycode(keycode) {
                    skip("option_unsupported");
                    skipped_total += 1;
                    continue;
                }
            } else if options != 0 || is_pointer_button_keycode(keycode) {
                skip("option_unsupported");
                skipped_total += 1;
                continue;
            }
            CandidateAction::Native(native)
        } else if raw.class == "global" {
            if options & OPTION_MOUSE != 0 {
                skip("option_unsupported");
                skipped_total += 1;
                continue;
            }
            if !validate_global_target(&raw.payload) {
                skip("action_unsupported");
                skipped_total += 1;
                continue;
            }
            CandidateAction::Global(raw.payload.clone())
        } else if raw.class == "callback" {
            if options & OPTION_MOUSE != 0 {
                skip("option_unsupported");
                skipped_total += 1;
                continue;
            }
            let Ok(id) = raw.payload.parse::<u32>() else {
                skip("action_unsupported");
                skipped_total += 1;
                continue;
            };
            if id == 0 || id as usize > MAX_CALLBACKS {
                skip("action_unsupported");
                skipped_total += 1;
                continue;
            }
            CandidateAction::Callback(id)
        } else {
            if options & OPTION_MOUSE != 0 {
                skip("option_unsupported");
                skipped_total += 1;
                continue;
            }
            let Ok(command) = validate_command(&raw.payload) else {
                skip("command_invalid");
                skipped_total += 1;
                continue;
            };
            CandidateAction::Exec(command)
        };
        let chord = (modifiers, keycode);
        if let Some(&existing) = index.get(&chord) {
            candidates[existing] = Candidate {
                keycode,
                modifiers,
                action,
                options,
            };
            duplicate_shadows += 1;
        } else {
            index.insert(chord, candidates.len());
            candidates.push(Candidate {
                keycode,
                modifiers,
                action,
                options,
            });
        }
    }
    if candidates.len() > MAX_BINDINGS {
        return Err("too_many_bindings".to_string());
    }
    let mut bindings = Vec::with_capacity(candidates.len());
    let mut aliases = Vec::new();
    let mut native_count = 0usize;
    let mut global_count = 0usize;
    for candidate in candidates {
        let action = match candidate.action {
            CandidateAction::Native(native) => {
                native_count += 1;
                WireAction::Native(native)
            }
            CandidateAction::Exec(command) => {
                let alias = format!("{alias_prefix}-{}", bindings.len());
                if !validate_alias(&alias) {
                    return Err("invalid_alias".to_string());
                }
                aliases.push((alias.clone(), command));
                WireAction::Alias(alias)
            }
            CandidateAction::Callback(id) => {
                let alias = format!("{alias_prefix}-{}", bindings.len());
                if !validate_alias(&alias) {
                    return Err("invalid_alias".to_string());
                }
                aliases.push((alias.clone(), encode_callback_target(id)));
                WireAction::Alias(alias)
            }
            CandidateAction::Global(target) => {
                global_count += 1;
                WireAction::Global(target)
            }
        };
        bindings.push(WireBinding {
            modifiers: candidate.modifiers,
            keycode: candidate.keycode,
            action,
            options: candidate.options,
        });
    }
    let action = match report.universal_paste {
        None => None,
        Some(id) if id == 0 || id as usize > MAX_CALLBACKS => {
            return Err("invalid_symbol".to_string())
        }
        Some(id) => {
            let alias = format!("{alias_prefix}-u");
            if !validate_alias(&alias) {
                return Err("invalid_alias".to_string());
            }
            Some(ActionAlias {
                alias,
                command: encode_callback_target(id),
            })
        }
    };
    let alias_count = aliases.len();
    Ok(Translation {
        bindings,
        aliases,
        action,
        config_values: report.config_values.clone(),
        workspace_layouts: report.workspace_layouts.clone(),
        native_count,
        alias_count,
        global_count,
        skipped_total,
        skipped_reasons: skipped.into_iter().collect(),
        duplicate_shadows,
        raw_binds: report.raw_binds.len(),
    })
}

/// Encode an atomic install request for the authority's private adapter socket.
pub fn encode_install(token: u64, translation: &Translation) -> String {
    encode_install_with_rules(token, translation, 0)
}

pub fn encode_install_with_rules(token: u64, translation: &Translation, rules: usize) -> String {
    encode_install_with_rules_reload(token, translation, rules, None)
}

/// Encode a candidate install. Reload candidates carry the closed `reload <token>`
/// marker (`0` for an adapter-local reload) so the authority stages them without
/// activating until the explicit activation handshake completes.
pub fn encode_install_with_rules_reload(
    token: u64,
    translation: &Translation,
    rules: usize,
    reload: Option<u64>,
) -> String {
    encode_install_with_env_reload(token, translation, rules, reload, &BTreeMap::new())
}

/// Encode a candidate install including the bounded applied `hl.env` map;
/// the authority commits it only with accepted activation (never stage).
pub fn encode_install_with_env_reload(
    token: u64,
    translation: &Translation,
    rules: usize,
    reload: Option<u64>,
    env: &BTreeMap<String, String>,
) -> String {
    let mut out = String::new();
    match reload {
        Some(reload_token) => {
            let _ = writeln!(
                out,
                "install {token} {} reload {reload_token}",
                translation.bindings.len()
            );
        }
        None => {
            let _ = writeln!(out, "install {token} {}", translation.bindings.len());
        }
    }
    for binding in &translation.bindings {
        let _ = write!(out, "rec {} {} ", binding.modifiers, binding.keycode);
        match &binding.action {
            WireAction::Native(native) => {
                let _ = write!(out, "native {}", native.wire_token());
            }
            WireAction::Alias(alias) => {
                let _ = write!(out, "alias {alias}");
            }
            WireAction::Global(target) => {
                let _ = write!(out, "global {target}");
            }
        }
        let _ = writeln!(out, "{}", encode_options(binding.options));
    }
    for (key, value) in &translation.config_values {
        let _ = writeln!(out, "cfg {key} {value}");
    }
    for (workspace, layout) in &translation.workspace_layouts {
        let _ = writeln!(out, "wl {workspace} {layout}");
    }
    if rules > 0 {
        let _ = writeln!(out, "cfg window.rules {}", rules.min(MAX_WINDOW_RULES));
    }
    if let Some(action) = &translation.action {
        let _ = writeln!(out, "action universal_paste {}", action.alias);
    }
    for (name, value) in env {
        let encoded =
            encode_hex_field(value, MAX_ENV_VALUE_BYTES).unwrap_or_else(|_| "-".to_string());
        let _ = writeln!(out, "env {name} {encoded}");
    }
    let _ = writeln!(out, "end {token}");
    out
}

pub fn parse_hello_response(line: &str) -> Result<(), String> {
    let trimmed = line.trim();
    (trimmed == "ok hello")
        .then_some(())
        .ok_or_else(|| format!("unexpected hello response: {}", truncate(trimmed, 128)))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StageResponse {
    pub token: u64,
    pub records: usize,
    pub native: usize,
    pub aliases: usize,
    pub action: bool,
    pub defaults_active: bool,
}

type ParsedInstallFields = (u64, Option<u64>, usize, usize, usize, bool, bool);

fn parse_install_fields(rest: &str, with_generation: bool) -> Result<ParsedInstallFields, String> {
    let mut token = None;
    let mut generation = None;
    let mut records = None;
    let mut native = None;
    let mut aliases = None;
    let mut action = None;
    let mut defaults = None;
    for field in rest.split_whitespace() {
        let Some((key, value)) = field.split_once('=') else {
            return Err("malformed install response field".to_string());
        };
        let parsed: u64 = value
            .parse()
            .map_err(|_| "malformed install response number".to_string())?;
        match key {
            "token" => token = Some(parsed),
            "gen" if with_generation => generation = Some(parsed),
            "records" => records = Some(parsed as usize),
            "native" => native = Some(parsed as usize),
            "aliases" => aliases = Some(parsed as usize),
            "action" if parsed <= 1 => action = Some(parsed != 0),
            "defaults" if parsed <= 1 => defaults = Some(parsed != 0),
            _ => return Err("unknown install response field".to_string()),
        }
    }
    Ok((
        token.ok_or_else(|| "missing install token".to_string())?,
        generation,
        records.ok_or_else(|| "missing install records".to_string())?,
        native.ok_or_else(|| "missing install native".to_string())?,
        aliases.ok_or_else(|| "missing install aliases".to_string())?,
        action.unwrap_or(false),
        defaults.ok_or_else(|| "missing install defaults".to_string())?,
    ))
}

pub fn parse_install_response(line: &str) -> Result<InstallResponse, String> {
    let trimmed = line.trim();
    if let Some(reason) = trimmed.strip_prefix("err ") {
        return Err(truncate(reason, 128));
    }
    let rest = trimmed
        .strip_prefix("ok install ")
        .ok_or_else(|| format!("unexpected install response: {}", truncate(trimmed, 128)))?;
    let (token, generation, records, native, aliases, action, defaults_active) =
        parse_install_fields(rest, true)?;
    Ok(InstallResponse {
        token,
        generation: generation.ok_or_else(|| "missing install generation".to_string())?,
        records,
        native,
        aliases,
        action,
        defaults_active,
    })
}

/// Parse the authority's explicit staged acknowledgement `ok stage token=...`.
/// No generation is assigned until the authority commits after activation is
/// requested; staged candidates leave active bindings/config untouched.
pub fn parse_stage_response(line: &str) -> Result<StageResponse, String> {
    let trimmed = line.trim();
    let rest = trimmed
        .strip_prefix("ok stage ")
        .ok_or_else(|| format!("unexpected stage response: {}", truncate(trimmed, 128)))?;
    let (token, _, records, native, aliases, action, defaults_active) =
        parse_install_fields(rest, false)?;
    Ok(StageResponse {
        token,
        records,
        native,
        aliases,
        action,
        defaults_active,
    })
}

/// Parse one bounded authority reload request `reload <token>` (token > 0,
/// exact two fields, no trailing payload).
pub fn parse_reload_request(line: &str) -> Option<u64> {
    if line.len() > 64 {
        return None;
    }
    let mut parts = line.split_whitespace();
    (parts.next()? == "reload").then_some(())?;
    let token: u64 = parts.next()?.parse().ok()?;
    (token > 0 && parts.next().is_none()).then_some(token)
}

/// Parse a matched transaction error response `err install token=T reason=R`.
pub fn parse_install_error(line: &str) -> Result<(u64, String), String> {
    let trimmed = line.trim();
    let rest = trimmed
        .strip_prefix("err install ")
        .ok_or_else(|| "not an install error response".to_string())?;
    let mut token = None;
    let mut reason = None;
    for field in rest.split_whitespace() {
        let Some((key, value)) = field.split_once('=') else {
            return Err("malformed install error field".to_string());
        };
        match key {
            "token" => {
                token = Some(
                    value
                        .parse::<u64>()
                        .map_err(|_| "malformed install error token".to_string())?,
                )
            }
            "reason" => {
                if value.is_empty()
                    || value.len() > 64
                    || !value
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'_')
                {
                    return Err("malformed install error reason".to_string());
                }
                reason = Some(value.to_string());
            }
            _ => return Err("unknown install error field".to_string()),
        }
    }
    Ok((
        token.ok_or_else(|| "missing install error token".to_string())?,
        reason.ok_or_else(|| "missing install error reason".to_string())?,
    ))
}
