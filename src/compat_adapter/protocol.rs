// Shared, dependency-free validation/translation protocol for the external Lua
// compatibility adapter (`pikes-compat-lua`). This module is outside the
// trusted authority: it is compiled into the adapter binary and included by the
// default-suite protocol tests, never linked into `pikes` or the authority.
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::fmt::Write as _;

pub const ADAPTER_PROTOCOL_VERSION: u32 = 4;
pub const HELLO_LINE: &str = "hello 4\n";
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
pub const MAX_WINDOW_RULES: usize = 512;
pub const MAX_RULE_FIELD_BYTES: usize = 1024;
pub const MAX_TIMERS: usize = 32;
pub const MAX_TIMER_MS: u32 = 60_000;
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

/// Internal alias target marker for an adapter-side Lua callback id. The
/// leading control character cannot appear in a validated config command, so
/// callback aliases are unambiguous inside `AliasBook`.
pub fn encode_callback_target(id: u32) -> String {
    format!("\u{1}cb:{id}")
}

pub fn decode_callback_target(command: &str) -> Option<u32> {
    command.strip_prefix("\u{1}cb:")?.parse().ok()
}
/// Reserved pseudo-keycodes shared with the authority for pointer-wheel bind
/// chords (`mouse_down`/`mouse_up`). They sit above Linux input `KEY_MAX`
/// (0x2ff) inside the validated 10-bit keycode range and are matched by the
/// authority only on vertical pointer axis events.
pub const KEYCODE_MOUSE_DOWN: u32 = 0x3fd;
pub const KEYCODE_MOUSE_UP: u32 = 0x3fe;
pub const MAX_SPECIAL_NAME_BYTES: usize = 32;
/// Largest accepted relative keyboard resize delta per axis (pixels).
pub const MAX_RESIZE_PIXELS: i32 = 1024;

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
pub struct ShimReport {
    pub lua_version: String,
    pub config: String,
    pub config_values: BTreeMap<String, String>,
    pub raw_binds: Vec<RawBind>,
    pub window_rules: Vec<WindowRule>,
    pub timers: Vec<ShimTimer>,
    /// Closed `o.universal_paste` callback id when pinned config exposes it.
    pub universal_paste: Option<u32>,
    pub bind_calls: usize,
    pub records: usize,
    pub counts: BTreeMap<String, u64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowRule {
    pub match_class: String,
    pub match_title: String,
    pub match_initial_title: String,
    pub match_tag: String,
    pub tag: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShimTimer {
    pub callback_id: u32,
    pub timeout_ms: u32,
    pub repeat: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuntimeAction {
    KeyState {
        token: u32,
        mods: u32,
        keycode: u32,
        down: bool,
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
    let mut status: Option<String> = None;
    let mut error: Option<String> = None;
    let mut raw_binds = Vec::new();
    let mut window_rules = Vec::new();
    let mut timers = Vec::new();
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
                if fields.len() != 6 {
                    return Err("malformed shim rule record".to_string());
                }
                if window_rules.len() >= MAX_WINDOW_RULES {
                    return Err("too many shim rule records".to_string());
                }
                let field = |i: usize| unescape(fields[i], MAX_RULE_FIELD_BYTES);
                let rule = WindowRule {
                    match_class: field(1)?,
                    match_title: field(2)?,
                    match_initial_title: field(3)?,
                    match_tag: field(4)?,
                    tag: field(5)?,
                };
                for text in [
                    &rule.match_class,
                    &rule.match_title,
                    &rule.match_initial_title,
                    &rule.match_tag,
                    &rule.tag,
                ] {
                    if text.chars().any(char::is_control) {
                        return Err("rule field contains control characters".to_string());
                    }
                }
                window_rules.push(rule);
            }
            "timer" => {
                let timer = parse_timer_fields(fields.get(1..).unwrap_or(&[]))?;
                if timers.len() >= MAX_TIMERS {
                    return Err("too many shim timers".to_string());
                }
                timers.push(timer);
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
        raw_binds,
        window_rules,
        timers,
        universal_paste,
        bind_calls,
        records,
        counts,
    })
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

/// Parse one bounded runtime action line emitted by the Lua shim:
/// `action key_state <token> <mods-mask> <keycode> <down|up>`.
pub fn parse_runtime_action(line: &str) -> Result<RuntimeAction, String> {
    let fields: Vec<&str> = line.split_whitespace().collect();
    if fields.len() != 6 || fields[0] != "action" || fields[1] != "key_state" {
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
    Ok(RuntimeAction::KeyState {
        token,
        mods,
        keycode,
        down,
    })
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
        if matches!(keycode, KEYCODE_MOUSE_DOWN | KEYCODE_MOUSE_UP) {
            return None;
        }
        return supported_keycode(keycode).then_some(keycode);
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
            if options != 0 {
                skip("option_unsupported");
                skipped_total += 1;
                continue;
            }
            let Some(native) = NativeAction::from_shim_payload(&raw.payload) else {
                skip("action_unsupported");
                skipped_total += 1;
                continue;
            };
            CandidateAction::Native(native)
        } else if raw.class == "global" {
            if !validate_global_target(&raw.payload) {
                skip("action_unsupported");
                skipped_total += 1;
                continue;
            }
            CandidateAction::Global(raw.payload.clone())
        } else if raw.class == "callback" {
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
    let mut out = String::new();
    let _ = writeln!(out, "install {token} {}", translation.bindings.len());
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
    if let Some(action) = &translation.action {
        let _ = writeln!(out, "action universal_paste {}", action.alias);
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

pub fn parse_install_response(line: &str) -> Result<InstallResponse, String> {
    let trimmed = line.trim();
    if let Some(reason) = trimmed.strip_prefix("err ") {
        return Err(truncate(reason, 128));
    }
    let rest = trimmed
        .strip_prefix("ok install ")
        .ok_or_else(|| format!("unexpected install response: {}", truncate(trimmed, 128)))?;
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
            "gen" => generation = Some(parsed),
            "records" => records = Some(parsed as usize),
            "native" => native = Some(parsed as usize),
            "aliases" => aliases = Some(parsed as usize),
            "action" if parsed <= 1 => action = Some(parsed != 0),
            "defaults" if parsed <= 1 => defaults = Some(parsed != 0),
            _ => return Err("unknown install response field".to_string()),
        }
    }
    Ok(InstallResponse {
        token: token.ok_or_else(|| "missing install token".to_string())?,
        generation: generation.ok_or_else(|| "missing install generation".to_string())?,
        records: records.ok_or_else(|| "missing install records".to_string())?,
        native: native.ok_or_else(|| "missing install native".to_string())?,
        aliases: aliases.ok_or_else(|| "missing install aliases".to_string())?,
        action: action.unwrap_or(false),
        defaults_active: defaults.ok_or_else(|| "missing install defaults".to_string())?,
    })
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
