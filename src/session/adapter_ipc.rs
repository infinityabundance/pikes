//! Private authority IPC for the external real-Lua compatibility adapter.
//!
//! The authority binds `<runtime>/adapter.sock` (0700 runtime dir, peer UID
//! checked) and accepts at most one active adapter connection with bounded
//! nonblocking reads/writes. The adapter installs validated binding records
//! atomically; responses and asynchronous `dispatch <alias>` events share the
//! same line protocol. Input dispatch never waits on the adapter: if no
//! adapter is connected or its bounded write buffer is full, an alias dispatch
//! is dropped and counted while native bindings and the last-known-good
//! binding table remain active.

use std::collections::{BTreeMap, VecDeque};
use std::fmt::Write as _;
use std::io::{Read, Write};
use std::net::Shutdown;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use rustix::net::sockopt::socket_peercred;

use super::exec::{
    valid_env_name, valid_env_value, MAX_ENV_ENTRIES, MAX_ENV_NAME_BYTES, MAX_ENV_TOTAL_BYTES,
    MAX_ENV_VALUE_BYTES,
};
use super::wayland::{SEAT_REPEAT_DELAY, SEAT_REPEAT_RATE};
use super::{SessionLockPhase, SessionState, StateError};
use crate::core::bindings::{
    is_pointer_pseudo_keycode, parse_action_token, supported_keycode, validate_alias,
    validate_global_target, BindingAction, BindingLabel, BindingRecord, BindingTable,
    BINDING_OPTION_LOCKED, BINDING_OPTION_MOUSE, BINDING_OPTION_NON_CONSUMING,
    BINDING_OPTION_REPEATING, MAX_ALIAS_BYTES, MAX_BINDINGS, MAX_BIND_DESCRIPTION_BYTES,
    MAX_BIND_LABEL_BYTES, MOD_ALLOWED_MASK,
};
use crate::core::input::MAX_KEYS_DOWN;
use crate::core::journal::{BindingTableOutcome, JournalEvent};
use crate::core::wm::{
    valid_window_tag, FullscreenMode, IdleInhibitMode, WindowPolicy, WmConfig, WorkspaceLayout,
    MAX_SCROLLING_COLUMN_WIDTH, MAX_TOTAL_TAG_BYTES, MAX_WINDOW_BORDER, MAX_WINDOW_TAGS,
    MIN_SCROLLING_CONFIG_WIDTH, SCROLLING_WIDTH_SCALE,
};
use crate::core::{SurfaceKey, MAX_SURFACE_DIM};

const SOCKET_NAME: &str = "adapter.sock";
const MAX_ADAPTER_LINE_BYTES: usize = 1200;
const MAX_ADAPTER_WRITE_BUF: usize = 8192;
const MAX_ADAPTER_LINES_PER_SERVICE: usize = 16;
const BINDING_REPEAT_DELAY_MS: u64 = SEAT_REPEAT_DELAY as u64;
const BINDING_REPEAT_INTERVAL_MS: u64 = (1000 / SEAT_REPEAT_RATE) as u64;
pub(super) const MAX_ADAPTER_KEYS_HELD: usize = 8;
pub(super) const ADAPTER_KEY_DEADLINE_MS: u64 = 1000;
pub(super) const POLICY_DEADLINE_MS: u64 = 200;
/// Bounded authority deadline for one config reload transaction. It exceeds
/// the adapter's default 3000 ms Lua evaluation bound so normal timeouts report
/// a precise `lua_timeout`, while a stalled/hung adapter is still bounded.
pub(super) const RELOAD_DEADLINE_MS: u64 = 4000;
const MAX_RELOAD_OUTCOMES: usize = 4;
const MAX_ADAPTER_KEY_QUEUE: usize = 16;
const MAX_RULE_CAPABILITY: usize = 512;
const MAX_POLICY_REPLIES: usize = 8;
const MAX_POLICY_COORD: i32 = 16384;
const MAX_POLICY_WORKSPACE: u32 = 32;
const MAX_POLICY_MONITOR_DIM: u32 = 16384;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct PolicyReply {
    pub token: u64,
    pub generation: u64,
    pub policy: WindowPolicy,
    pub unsupported: u32,
    pub deferred: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PolicyFallback {
    Timeout,
    Disconnected,
    Malformed,
    Stale,
    Reload,
    Full,
    Locked,
    Client,
    QueueFull,
}

impl PolicyFallback {
    pub(super) const ALL: [Self; 9] = [
        Self::Timeout,
        Self::Disconnected,
        Self::Malformed,
        Self::Stale,
        Self::Reload,
        Self::Full,
        Self::Locked,
        Self::Client,
        Self::QueueFull,
    ];

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Timeout => "timeout",
            Self::Disconnected => "disconnected",
            Self::Malformed => "malformed",
            Self::Stale => "stale",
            Self::Reload => "reload",
            Self::Full => "full",
            Self::Locked => "locked",
            Self::Client => "client",
            Self::QueueFull => "queue_full",
        }
    }

    fn index(self) -> usize {
        Self::ALL.iter().position(|item| *item == self).unwrap_or(0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct AdapterKeyRequest {
    pub token: u64,
    pub mods: u32,
    pub keycode: u32,
    pub down: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct HeldAdapterKey {
    pub token: u64,
    pub mods: u32,
    pub keycode: u32,
    pub target: SurfaceKey,
    pub deadline: Instant,
}

/// Closed adapter-exposed script actions dispatchable from typed control.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum AdapterAction {
    UniversalPaste,
}

impl AdapterAction {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::UniversalPaste => "universal_paste",
        }
    }

    fn from_symbol(name: &str) -> Option<Self> {
        match name {
            "universal_paste" => Some(Self::UniversalPaste),
            _ => None,
        }
    }
}

fn parse_rec_options(raw: Option<&str>) -> Result<u8, &'static str> {
    let Some(raw) = raw else {
        return Ok(0);
    };
    let mut options = 0u8;
    for opt in raw.split(',') {
        match opt {
            "locked" => options |= BINDING_OPTION_LOCKED,
            "repeating" => options |= BINDING_OPTION_REPEATING,
            "non_consuming" => options |= BINDING_OPTION_NON_CONSUMING,
            "mouse" => options |= BINDING_OPTION_MOUSE,
            _ => return Err("invalid_options"),
        }
    }
    Ok(options)
}

fn parse_key_request(parts: &[&str]) -> Result<AdapterKeyRequest, &'static str> {
    if parts.len() != 5 || parts[0] != "key" {
        return Err("invalid_key_request");
    }
    if parts[1].is_empty() || parts[1].len() > 20 || !parts[1].bytes().all(|b| b.is_ascii_digit()) {
        return Err("invalid_key_token");
    }
    let token: u64 = parts[1].parse().map_err(|_| "invalid_key_token")?;
    if token == 0 {
        return Err("invalid_key_token");
    }
    let mods: u32 = parts[2].parse().map_err(|_| "invalid_key_mods")?;
    if mods == 0 || mods & !MOD_ALLOWED_MASK != 0 {
        return Err("invalid_key_mods");
    }
    let keycode: u32 = parts[3].parse().map_err(|_| "invalid_key_keycode")?;
    if !supported_keycode(keycode) || is_pointer_pseudo_keycode(keycode) {
        return Err("invalid_key_keycode");
    }
    let down = match parts[4] {
        "down" => true,
        "up" => false,
        _ => return Err("invalid_key_state"),
    };
    Ok(AdapterKeyRequest {
        token,
        mods,
        keycode,
        down,
    })
}

struct PendingInstall {
    token: u64,
    expected: usize,
    records: Vec<BindingRecord>,
    labels: BTreeMap<(u32, u32), BindingLabel>,
    config: Vec<(String, String)>,
    workspace_layouts: BTreeMap<usize, WorkspaceLayout>,
    env: BTreeMap<String, String>,
    action: Option<String>,
    rule_count: Option<usize>,
    reload: Option<u64>,
    error: Option<&'static str>,
}

struct ReadyInstall {
    token: u64,
    records: Vec<BindingRecord>,
    labels: BTreeMap<(u32, u32), BindingLabel>,
    config: WmConfig,
    default_layout: WorkspaceLayout,
    workspace_layouts: BTreeMap<usize, WorkspaceLayout>,
    env: BTreeMap<String, String>,
    action: Option<String>,
    rule_count: Option<usize>,
    /// `Some(0)` marks an adapter-local reload candidate; `Some(token)` binds
    /// the candidate to the authority-initiated reload transaction; `None` is
    /// the legacy immediate initial install path.
    reload: Option<u64>,
}

#[derive(Clone, Copy, Debug)]
struct CommittedReload {
    install: u64,
    reload: u64,
    generation: u64,
}

struct PendingReload {
    token: u64,
    deadline: Instant,
}

pub(super) struct ReloadOutcome {
    pub token: u64,
    pub ok: bool,
    pub reason: Option<String>,
    pub generation: u64,
}

/// Strict closed `reload_error <token> <reason>` parser. Token `0` aborts a
/// local reload candidate; authority-initiated tokens are positive.
fn parse_reload_error(line: &str) -> Option<(u64, String)> {
    let parts: Vec<&str> = line.split_whitespace().collect();
    match parts.as_slice() {
        ["reload_error", raw, reason] => {
            let token: u64 = raw.parse().ok()?;
            (!reason.is_empty()
                && reason.len() <= 32
                && reason
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_'))
            .then(|| (token, (*reason).to_string()))
        }
        _ => None,
    }
}

fn parse_active(line: &str) -> Option<(u64, u64)> {
    let parts: Vec<&str> = line.split_whitespace().collect();
    match parts.as_slice() {
        ["active", install, reload] => {
            let install: u64 = install.parse().ok()?;
            let reload: u64 = reload.parse().ok()?;
            (install > 0).then_some((install, reload))
        }
        _ => None,
    }
}

fn parse_activation_request(line: &str) -> Option<u64> {
    let parts: Vec<&str> = line.split_whitespace().collect();
    match parts.as_slice() {
        ["activate", raw] => {
            let token: u64 = raw.parse().ok()?;
            (token > 0).then_some(token)
        }
        _ => None,
    }
}

fn parse_color(value: &str) -> Result<u32, &'static str> {
    // Hyprland ParserUtils.cpp: `#RRGGBB`, `#RRGGBBAA` (alpha last) and
    // `#RGB` (each nibble expanded to `RRGGBB` with opaque alpha).
    let hex = match value.strip_prefix('#') {
        Some(hex) => hex,
        None => [("rgba(", 8), ("rgb(", 6)]
            .into_iter()
            .find_map(|(prefix, len)| {
                value
                    .strip_prefix(prefix)
                    .and_then(|v| v.strip_suffix(')'))
                    .filter(|v| v.len() == len && v.bytes().all(|b| b.is_ascii_hexdigit()))
            })
            .ok_or("invalid_config")?,
    };
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("invalid_config");
    }
    let rgb = match hex.len() {
        6 | 8 => &hex[..6],
        3 => {
            let mut expanded = String::with_capacity(6);
            for b in hex.bytes() {
                expanded.extend([b as char, b as char]);
            }
            return u32::from_str_radix(&expanded, 16).map_err(|_| "invalid_config");
        }
        _ => return Err("invalid_config"),
    };
    u32::from_str_radix(rgb, 16).map_err(|_| "invalid_config")
}

fn parse_bound(value: &str, limit: u32) -> Result<u32, &'static str> {
    let n: u32 = value.parse().map_err(|_| "invalid_config")?;
    (n <= limit).then_some(n).ok_or("invalid_config")
}

fn parse_config_bool(value: &str) -> Result<bool, &'static str> {
    match value {
        "true" => Ok(true),
        "false" => Ok(false),
        _ => Err("invalid_config"),
    }
}

fn parse_scroll_width(value: &str) -> Result<u32, &'static str> {
    let (whole, frac) = value.split_once('.').unwrap_or((value, ""));
    if whole.is_empty()
        || whole.len() > 1
        || frac.len() > 4
        || !whole.bytes().all(|b| b.is_ascii_digit())
        || !frac.bytes().all(|b| b.is_ascii_digit())
    {
        return Err("invalid_config");
    }
    let whole: u32 = whole.parse().map_err(|_| "invalid_config")?;
    let mut scaled = whole
        .checked_mul(SCROLLING_WIDTH_SCALE)
        .ok_or("invalid_config")?;
    if !frac.is_empty() {
        let digits: u32 = frac.parse().map_err(|_| "invalid_config")?;
        let factor = 10u32.pow(4 - frac.len() as u32);
        scaled = scaled
            .checked_add(digits * factor)
            .ok_or("invalid_config")?;
    }
    if !(MIN_SCROLLING_CONFIG_WIDTH..=MAX_SCROLLING_COLUMN_WIDTH).contains(&scaled) {
        return Err("invalid_config");
    }
    Ok(scaled)
}

struct ParsedAdapterConfig {
    config: WmConfig,
    default_layout: WorkspaceLayout,
}

fn parse_adapter_config(entries: &[(String, String)]) -> Result<ParsedAdapterConfig, &'static str> {
    let mut cfg = WmConfig::default();
    let mut default_layout = WorkspaceLayout::Dwindle;
    for (key, value) in entries {
        match key.as_str() {
            "general.layout" => {
                default_layout = WorkspaceLayout::from_label(value).ok_or("unsupported_layout")?;
            }
            "scrolling.column_width" => cfg.scrolling_column_width = parse_scroll_width(value)?,
            "general.gaps_in" => cfg.gaps_in = parse_bound(value, 100)?,
            "general.gaps_out" => cfg.gaps_out = parse_bound(value, 100)?,
            "general.border_size" => cfg.border_size = parse_bound(value, 20)?,
            "general.col.active_border" | "general.col.active_border.colors.1" => {
                cfg.active_border = parse_color(value)?
            }
            "general.col.inactive_border" => cfg.inactive_border = parse_color(value)?,
            "general.resize_on_border" => cfg.resize_on_border = parse_config_bool(value)?,
            "general.extend_border_grab_area" => {
                cfg.extend_border_grab_area = parse_bound(value, 100)?
            }
            "binds.drag_threshold" => cfg.drag_threshold = parse_bound(value, 1024)?,
            _ => return Err("invalid_config"),
        }
    }
    Ok(ParsedAdapterConfig {
        config: cfg,
        default_layout,
    })
}

fn hex_text(value: &str, max_bytes: usize) -> Option<String> {
    if value.len() > max_bytes || value.chars().any(char::is_control) {
        return None;
    }
    if value.is_empty() {
        return Some("-".to_string());
    }
    let mut out = String::with_capacity(value.len() * 2);
    for byte in value.as_bytes() {
        let _ = write!(out, "{byte:02x}");
    }
    Some(out)
}

fn hex_val(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn decode_hex_text(value: &str, max_bytes: usize, dash_empty: bool) -> Option<String> {
    if dash_empty && value == "-" {
        return Some(String::new());
    }
    if value.is_empty() || !value.len().is_multiple_of(2) || value.len() > max_bytes * 2 {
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
    let text = String::from_utf8(bytes).ok()?;
    (!text.chars().any(char::is_control)).then_some(text)
}

fn parse_positive(raw: &str) -> Option<u64> {
    if raw.is_empty() || raw.len() > 20 || !raw.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let value: u64 = raw.parse().ok()?;
    (value != 0).then_some(value)
}

fn parse_policy_size(raw: &str) -> Option<(u32, u32)> {
    let (w, h) = raw.split_once('x')?;
    let parse = |part: &str| -> Option<u32> {
        if part.is_empty() || part.len() > 5 || !part.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let n: u32 = part.parse().ok()?;
        (n > 0 && n <= MAX_SURFACE_DIM).then_some(n)
    };
    Some((parse(w)?, parse(h)?))
}

fn parse_policy_move(raw: &str) -> Option<(i32, i32)> {
    let (x, y) = raw.split_once('x')?;
    let parse = |part: &str| -> Option<i32> {
        let digits = part.strip_prefix('-').unwrap_or(part);
        if digits.is_empty()
            || digits.len() > 5
            || !digits.bytes().all(|b| b.is_ascii_digit())
            || (digits.len() > 1 && digits.starts_with('0'))
        {
            return None;
        }
        let n: i32 = part.parse().ok()?;
        (n.unsigned_abs() <= MAX_POLICY_COORD as u32).then_some(n)
    };
    Some((parse(x)?, parse(y)?))
}

fn parse_policy_reply_line(line: &str) -> Option<PolicyReply> {
    let fields: Vec<&str> = line.split_whitespace().collect();
    if !matches!(fields.len(), 12 | 14 | 15 | 16 | 21) || fields[0] != "policy" {
        return None;
    }
    let extended = fields.len() == 21;
    let token = parse_positive(fields[1])?;
    let generation = parse_positive(fields[2])?;
    let tag_text = decode_hex_text(fields[3], MAX_TOTAL_TAG_BYTES, true)?;
    let mut tags = Vec::new();
    if !tag_text.is_empty() {
        let mut total = 0usize;
        for tag in tag_text.split(',') {
            if !valid_window_tag(tag)
                || tags.len() >= MAX_WINDOW_TAGS
                || total.saturating_add(tag.len()) > MAX_TOTAL_TAG_BYTES
            {
                return None;
            }
            if !tags.iter().any(|existing| existing == tag) {
                tags.push(tag.to_string());
                total += tag.len();
            }
        }
    }
    let flag = |raw: &str| -> Option<bool> {
        match raw {
            "0" => Some(false),
            "1" => Some(true),
            _ => None,
        }
    };
    let floating = flag(fields[4])?;
    let center = flag(fields[5])?;
    let size = match fields[6] {
        "-" => None,
        raw => Some(parse_policy_size(raw)?),
    };
    let move_to = match fields[7] {
        "-" => None,
        raw => Some(parse_policy_move(raw)?),
    };
    let fullscreen = match fields[8] {
        "0" => FullscreenMode::None,
        "1" => FullscreenMode::Maximized,
        "2" => FullscreenMode::Fullscreen,
        _ => return None,
    };
    let border_size = match fields[9] {
        "-" => None,
        raw => {
            if raw.len() > 3 || !raw.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            let n: u32 = raw.parse().ok()?;
            if n > MAX_WINDOW_BORDER {
                return None;
            }
            Some(n)
        }
    };
    let no_initial_focus = flag(fields[10])?;
    if fields[11].is_empty()
        || fields[11].len() > 5
        || !fields[11].bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let unsupported: u32 = fields[11].parse().ok()?;
    if unsupported > 4096 {
        return None;
    }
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
                    return None;
                }
                let active: u16 = active_raw.parse().ok()?;
                let inactive: u16 = inactive_raw.parse().ok()?;
                if active > crate::core::wm::MAX_WINDOW_OPACITY_MILLI
                    || inactive > crate::core::wm::MAX_WINDOW_OPACITY_MILLI
                {
                    return None;
                }
                Some((active, inactive))
            }
        }
    } else {
        None
    };
    let pinned = if fields.len() >= 15 {
        flag(fields[14])?
    } else {
        false
    };
    let deferred = if fields.len() == 16 || extended {
        flag(fields[15])?
    } else {
        false
    };
    let opt_flag = |raw: &str| -> Option<Option<bool>> {
        match raw {
            "-" => Some(None),
            "0" => Some(Some(false)),
            "1" => Some(Some(true)),
            _ => None,
        }
    };
    let (no_follow_mouse, no_dim, idle_inhibit, keep_aspect_ratio, no_screen_share) = if extended {
        (
            opt_flag(fields[16])?.unwrap_or(false),
            opt_flag(fields[17])?.unwrap_or(false),
            match fields[18] {
                "-" => IdleInhibitMode::None,
                "none" => IdleInhibitMode::None,
                "always" => IdleInhibitMode::Always,
                "focus" => IdleInhibitMode::Focus,
                "fullscreen" => IdleInhibitMode::Fullscreen,
                _ => return None,
            },
            opt_flag(fields[19])?.unwrap_or(false),
            opt_flag(fields[20])?.unwrap_or(false),
        )
    } else {
        (false, false, IdleInhibitMode::None, false, false)
    };
    Some(PolicyReply {
        token,
        generation,
        policy: WindowPolicy {
            tags,
            floating,
            center,
            size,
            move_to,
            fullscreen,
            border_size,
            no_initial_focus,
            opacity,
            pinned,
            no_follow_mouse,
            no_dim,
            idle_inhibit,
            keep_aspect_ratio,
            no_screen_share,
        },
        unsupported,
        deferred,
    })
}

struct AdapterConnection {
    stream: UnixStream,
    read_buf: [u8; MAX_ADAPTER_LINE_BYTES],
    read_len: usize,
    write_buf: Vec<u8>,
    write_offset: usize,
    pending: Option<PendingInstall>,
}

impl AdapterConnection {
    fn new(stream: UnixStream) -> Self {
        Self {
            stream,
            read_buf: [0; MAX_ADAPTER_LINE_BYTES],
            read_len: 0,
            write_buf: Vec::new(),
            write_offset: 0,
            pending: None,
        }
    }

    fn queue(&mut self, bytes: &[u8]) -> bool {
        if self.write_buf.len().saturating_add(bytes.len()) > MAX_ADAPTER_WRITE_BUF {
            return false;
        }
        self.write_buf.extend_from_slice(bytes);
        true
    }
}

/// Authority-owned adapter socket, connection state and active binding table.
pub(super) struct AdapterBridge {
    socket_path: PathBuf,
    listener: Option<UnixListener>,
    connection: Option<AdapterConnection>,
    bindings: BindingTable,
    config: WmConfig,
    env: BTreeMap<String, String>,
    action: Option<String>,
    ready: Option<ReadyInstall>,
    staged: Option<ReadyInstall>,
    committed: Option<CommittedReload>,
    activation_request: Option<u64>,
    local_deadline: Option<Instant>,
    accepted: u64,
    disconnects: u64,
    installs_ok: u64,
    installs_rejected: u64,
    dispatch_queued: u64,
    dispatch_dropped: u64,
    repeat: Vec<(u32, u32, Instant)>,
    key_queue: VecDeque<AdapterKeyRequest>,
    key_queued: u64,
    key_dropped: u64,
    key_rejected: u64,
    rule_count: usize,
    policy_requests: u64,
    policy_ok: u64,
    policy_eval_requests: u64,
    policy_eval_ok: u64,
    policy_coalesced: u64,
    policy_malformed: u64,
    policy_stale: u64,
    policy_unsupported: u64,
    policy_replies_dropped: u64,
    policy_fallbacks: [u64; 9],
    rules_changed: u64,
    rules_props_changed: u64,
    policy_replies: VecDeque<PolicyReply>,
    malformed_policy_tokens: Vec<u64>,
    reload_pending: Option<PendingReload>,
    reload_cancelled: Option<u64>,
    reload_next_token: u64,
    reloads_requested: u64,
    reloads_ok: u64,
    reloads_rejected: u64,
    reloads_staged: u64,
    reloads_committed: u64,
    reloads_activated: u64,
    reloads_partial: u64,
    reloads_rolled_back: u64,
    reload_stale: u64,
    reload_malformed: u64,
    reload_partial_cause: Option<String>,
    config_error: Option<String>,
    reload_outcomes: VecDeque<ReloadOutcome>,
}

impl AdapterBridge {
    pub(super) fn new(runtime_dir: &Path) -> Self {
        let socket_path = runtime_dir.join(SOCKET_NAME);
        let _ = std::fs::remove_file(&socket_path);
        let listener = UnixListener::bind(&socket_path).ok().and_then(|listener| {
            let _ = std::fs::set_permissions(&socket_path, std::fs::Permissions::from_mode(0o600));
            listener.set_nonblocking(true).ok().map(|_| listener)
        });
        Self {
            socket_path,
            listener,
            connection: None,
            bindings: BindingTable::new(),
            config: WmConfig::default(),
            env: BTreeMap::new(),
            action: None,
            ready: None,
            staged: None,
            committed: None,
            activation_request: None,
            local_deadline: None,
            accepted: 0,
            disconnects: 0,
            installs_ok: 0,
            installs_rejected: 0,
            dispatch_queued: 0,
            dispatch_dropped: 0,
            repeat: Vec::new(),
            key_queue: VecDeque::new(),
            key_queued: 0,
            key_dropped: 0,
            key_rejected: 0,
            rule_count: 0,
            policy_requests: 0,
            policy_ok: 0,
            policy_eval_requests: 0,
            policy_eval_ok: 0,
            policy_coalesced: 0,
            policy_malformed: 0,
            policy_stale: 0,
            policy_unsupported: 0,
            policy_replies_dropped: 0,
            policy_fallbacks: [0; 9],
            rules_changed: 0,
            rules_props_changed: 0,
            policy_replies: VecDeque::new(),
            malformed_policy_tokens: Vec::new(),
            reload_pending: None,
            reload_cancelled: None,
            reload_next_token: 1,
            reloads_requested: 0,
            reloads_ok: 0,
            reloads_rejected: 0,
            reloads_staged: 0,
            reloads_committed: 0,
            reloads_activated: 0,
            reloads_partial: 0,
            reloads_rolled_back: 0,
            reload_stale: 0,
            reload_malformed: 0,
            reload_partial_cause: None,
            config_error: None,
            reload_outcomes: VecDeque::new(),
        }
    }

    pub(super) fn rules_active(&self) -> bool {
        self.connection.is_some() && self.rule_count > 0
    }

    pub(super) fn note_policy_request(&mut self) {
        self.policy_requests = self.policy_requests.saturating_add(1);
    }

    pub(super) fn note_policy_ok(&mut self) {
        self.policy_ok = self.policy_ok.saturating_add(1);
    }

    pub(super) fn note_policy_eval_request(&mut self) {
        self.policy_eval_requests = self.policy_eval_requests.saturating_add(1);
    }

    pub(super) fn note_policy_eval_ok(&mut self) {
        self.policy_eval_ok = self.policy_eval_ok.saturating_add(1);
    }

    pub(super) fn note_policy_coalesced(&mut self) {
        self.policy_coalesced = self.policy_coalesced.saturating_add(1);
    }

    pub(super) fn note_policy_unsupported(&mut self, count: u32) {
        self.policy_unsupported = self.policy_unsupported.saturating_add(u64::from(count));
    }

    pub(super) fn note_policy_stale(&mut self) {
        self.policy_stale = self.policy_stale.saturating_add(1);
    }

    pub(super) fn note_policy_fallback(&mut self, kind: PolicyFallback) {
        let index = kind.index();
        if let Some(slot) = self.policy_fallbacks.get_mut(index) {
            *slot = slot.saturating_add(1);
        }
    }

    pub(super) fn take_policy_replies(&mut self) -> Vec<PolicyReply> {
        self.policy_replies.drain(..).collect()
    }

    pub(super) fn take_malformed_policy_tokens(&mut self) -> Vec<u64> {
        std::mem::take(&mut self.malformed_policy_tokens)
    }

    pub(super) fn take_rules_changed(&mut self) -> u64 {
        std::mem::take(&mut self.rules_changed)
    }

    pub(super) fn take_rules_props_changed(&mut self) -> u64 {
        std::mem::take(&mut self.rules_props_changed)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn queue_policy_request(
        &mut self,
        token: u64,
        generation: u64,
        workspace: u32,
        class: &str,
        title: &str,
        monitor_w: u32,
        monitor_h: u32,
    ) -> bool {
        self.queue_policy_line(
            token, generation, workspace, class, title, None, monitor_w, monitor_h, None,
        )
    }

    /// Queue a tag-seeded post-map rule re-evaluation request carrying the
    /// window's actual logical dimensions when the authority knows them.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn queue_policy_eval_request(
        &mut self,
        token: u64,
        generation: u64,
        workspace: u32,
        class: &str,
        title: &str,
        tags: &[String],
        monitor_w: u32,
        monitor_h: u32,
        window: Option<(u32, u32)>,
    ) -> bool {
        self.queue_policy_line(
            token,
            generation,
            workspace,
            class,
            title,
            Some(tags),
            monitor_w,
            monitor_h,
            window,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn queue_policy_line(
        &mut self,
        token: u64,
        generation: u64,
        workspace: u32,
        class: &str,
        title: &str,
        tags: Option<&[String]>,
        monitor_w: u32,
        monitor_h: u32,
        window: Option<(u32, u32)>,
    ) -> bool {
        if generation == 0 || workspace == 0 || workspace > MAX_POLICY_WORKSPACE {
            return false;
        }
        if monitor_w == 0
            || monitor_h == 0
            || monitor_w > MAX_POLICY_MONITOR_DIM
            || monitor_h > MAX_POLICY_MONITOR_DIM
        {
            return false;
        }
        let (ww, wh) = match window {
            Some((w, h))
                if w > 0 && h > 0 && w <= MAX_POLICY_MONITOR_DIM && h <= MAX_POLICY_MONITOR_DIM =>
            {
                (w.to_string(), h.to_string())
            }
            Some(_) => return false,
            None => ("-".to_string(), "-".to_string()),
        };
        let (Some(class_hex), Some(title_hex)) = (hex_text(class, 64), hex_text(title, 128)) else {
            return false;
        };
        let line = match tags {
            Some(tags) => {
                let mut total = 0usize;
                for tag in tags {
                    if !valid_window_tag(tag) {
                        return false;
                    }
                    total = total.saturating_add(tag.len());
                }
                if tags.len() > MAX_WINDOW_TAGS || total > MAX_TOTAL_TAG_BYTES {
                    return false;
                }
                let Some(tags_hex) = hex_text(&tags.join(","), MAX_TOTAL_TAG_BYTES) else {
                    return false;
                };
                format!(
                    "policy? {token} {generation} {workspace} {class_hex} {title_hex} {tags_hex} {monitor_w} {monitor_h} {ww} {wh}\n"
                )
            }
            None => {
                format!(
                    "policy? {token} {generation} {workspace} {class_hex} {title_hex} {monitor_w} {monitor_h} {ww} {wh}\n"
                )
            }
        };
        if line.len() > MAX_ADAPTER_LINE_BYTES {
            return false;
        }
        self.connection
            .as_mut()
            .is_some_and(|conn| conn.queue(line.as_bytes()))
    }

    fn clear_connection_policy_state(&mut self) {
        self.rule_count = 0;
        self.rules_changed = 0;
        self.rules_props_changed = 0;
        self.policy_replies.clear();
        self.malformed_policy_tokens.clear();
    }

    fn handle_policy_reply(&mut self, line: &str) {
        match parse_policy_reply_line(line) {
            Some(reply) => {
                if self.policy_replies.len() >= MAX_POLICY_REPLIES {
                    self.policy_replies_dropped = self.policy_replies_dropped.saturating_add(1);
                } else {
                    self.policy_replies.push_back(reply);
                }
            }
            None => {
                self.policy_malformed = self.policy_malformed.saturating_add(1);
                if let Some(token) = line.split_whitespace().nth(1).and_then(parse_positive) {
                    if self.malformed_policy_tokens.len() < MAX_POLICY_REPLIES {
                        self.malformed_policy_tokens.push(token);
                    }
                }
            }
        }
    }

    pub(super) fn connection_active(&self) -> bool {
        self.connection.is_some()
    }

    pub(super) fn disconnect_count(&self) -> u64 {
        self.disconnects
    }

    fn clear_key_queue(&mut self) {
        let dropped = self.key_queue.len() as u64;
        self.key_queue.clear();
        self.key_dropped = self.key_dropped.saturating_add(dropped);
    }

    pub(super) fn take_key_requests(&mut self) -> Vec<AdapterKeyRequest> {
        self.key_queue.drain(..).collect()
    }

    pub(super) fn note_key_rejected(&mut self) {
        self.key_rejected = self.key_rejected.saturating_add(1);
    }

    fn handle_key_line(&mut self, parts: &[&str]) {
        match parse_key_request(parts) {
            Ok(request) => {
                if self.key_queue.len() >= MAX_ADAPTER_KEY_QUEUE {
                    self.key_dropped = self.key_dropped.saturating_add(1);
                    return;
                }
                self.key_queue.push_back(request);
                self.key_queued = self.key_queued.saturating_add(1);
            }
            Err(_) => self.note_key_rejected(),
        }
    }

    pub(super) fn listener_ref(&self) -> Option<&UnixListener> {
        self.listener.as_ref()
    }

    pub(super) fn connection_ref(&self) -> Option<&UnixStream> {
        self.connection.as_ref().map(|conn| &conn.stream)
    }

    pub(super) fn wants_write(&self) -> bool {
        self.connection
            .as_ref()
            .is_some_and(|conn| conn.write_offset < conn.write_buf.len())
    }

    /// Whether a complete line remains buffered after the per-iteration batch.
    pub(super) fn has_pending_lines(&self) -> bool {
        self.connection
            .as_ref()
            .is_some_and(|conn| conn.read_buf[..conn.read_len].contains(&b'\n'))
    }

    fn match_binding(&self, keycode: u32, depressed: u32) -> Option<(BindingAction, u8)> {
        self.bindings
            .match_record(keycode, depressed)
            .map(|record| (record.action.clone(), record.options))
    }

    fn match_axis_binding(&self, keycode: u32, depressed: u32) -> Option<(BindingAction, u8)> {
        self.bindings
            .match_axis_record(keycode, depressed)
            .map(|record| (record.action.clone(), record.options))
    }

    pub(super) fn match_pointer_binding(
        &self,
        keycode: u32,
        depressed: u32,
    ) -> Option<(BindingAction, u8)> {
        self.bindings
            .match_pointer_record(keycode, depressed)
            .map(|record| (record.action.clone(), record.options))
    }

    pub(super) fn stop_repeat(&mut self, keycode: u32) {
        self.repeat.retain(|entry| entry.0 != keycode);
    }

    pub(super) fn clear_repeat(&mut self) {
        self.repeat.clear();
    }

    fn repeat_deadline(&self) -> Option<Instant> {
        self.repeat.iter().map(|entry| entry.2).min()
    }

    fn start_repeat(&mut self, keycode: u32, depressed: u32, now: Instant) {
        if self
            .repeat
            .iter()
            .any(|entry| entry.0 == keycode && entry.1 == depressed)
        {
            return;
        }
        if self.repeat.len() >= MAX_KEYS_DOWN {
            self.repeat.remove(0);
        }
        self.repeat.push((
            keycode,
            depressed,
            now + Duration::from_millis(BINDING_REPEAT_DELAY_MS),
        ));
    }

    pub(super) fn bindings_active(&self) -> bool {
        self.bindings.is_installed()
    }

    pub(super) fn bindings_mode_label(&self) -> &'static str {
        if self.bindings.is_installed() {
            "configured"
        } else {
            "default"
        }
    }

    pub(super) fn bindings_generation(&self) -> u64 {
        self.bindings.generation()
    }

    pub(super) fn bindings_records(&self) -> usize {
        self.bindings.record_count()
    }

    pub(super) fn bindings_table(&self) -> &BindingTable {
        &self.bindings
    }

    pub(super) fn active_env(&self) -> &BTreeMap<String, String> {
        &self.env
    }

    pub(super) fn bindings_defaults_active(&self) -> bool {
        !self.bindings.is_installed()
    }

    fn take_ready(&mut self) -> Option<ReadyInstall> {
        self.ready.take()
    }

    fn reject_ready(&mut self, token: u64, reason: &str) {
        self.finish_rejected(token, reason);
    }

    fn commit_ready(&mut self, ready: ReadyInstall) {
        let token = ready.token;
        let action = ready.action.clone();
        match self
            .bindings
            .install_with_labels(ready.records, ready.labels)
        {
            Ok(summary) => {
                self.config = ready.config;
                self.env = ready.env;
                self.action = action;
                self.rule_count = ready.rule_count.unwrap_or(0);
                self.installs_ok = self.installs_ok.saturating_add(1);
                self.config_error = None;
                self.reload_partial_cause = None;
                let response =
                    format!(
                    "ok install token={} gen={} records={} native={} aliases={} defaults={}{}\n",
                    token,
                    summary.generation,
                    summary.records,
                    summary.native,
                    summary.aliases,
                    u8::from(self.bindings_defaults_active()),
                    if self.action.is_some() { " action=1" } else { "" }
                );
                self.respond(&response);
            }
            Err(err) => self.finish_rejected(token, err.label()),
        }
    }

    /// Record a validated reload candidate without touching the active binding
    /// table, WM config, action or rule count. The explicit `ok stage` response
    /// tells the adapter to request activation; the old runtime stays active.
    fn stage_ready(&mut self, ready: ReadyInstall) {
        let token = ready.token;
        let reload = ready.reload.unwrap_or(0);
        let records = ready.records.len();
        let native = ready
            .records
            .iter()
            .filter(|r| {
                matches!(
                    r.action,
                    BindingAction::Native(_)
                        | BindingAction::WindowDrag
                        | BindingAction::WindowResize
                )
            })
            .count();
        let aliases = ready
            .records
            .iter()
            .filter(|r| matches!(r.action, BindingAction::DispatchAlias(_)))
            .count();
        let action = ready.action.is_some();
        let response = format!(
            "ok stage token={token} records={records} native={native} aliases={aliases} defaults=0{}\n",
            if action { " action=1" } else { "" }
        );
        self.reloads_staged = self.reloads_staged.saturating_add(1);
        if reload == 0 {
            self.local_deadline = Some(Instant::now() + Duration::from_millis(RELOAD_DEADLINE_MS));
        }
        self.staged = Some(ready);
        self.respond(&response);
    }

    fn take_staged(&mut self, token: u64) -> Option<ReadyInstall> {
        if self
            .staged
            .as_ref()
            .is_some_and(|ready| ready.token == token)
        {
            self.staged.take()
        } else {
            None
        }
    }

    /// Commit a staged reload candidate after the adapter requested activation.
    /// On success the authority owns the new binding table/config, records the
    /// committed generation and awaits the adapter's `active` acknowledgement.
    fn commit_staged(&mut self, ready: ReadyInstall) -> Result<(), &'static str> {
        let token = ready.token;
        let reload = ready.reload.unwrap_or(0);
        let action = ready.action.clone();
        match self
            .bindings
            .install_with_labels(ready.records, ready.labels)
        {
            Ok(summary) => {
                self.config = ready.config;
                self.env = ready.env;
                self.action = action;
                self.rule_count = ready.rule_count.unwrap_or(0);
                self.installs_ok = self.installs_ok.saturating_add(1);
                self.reloads_committed = self.reloads_committed.saturating_add(1);
                self.config_error = None;
                self.reload_partial_cause = None;
                self.committed = Some(CommittedReload {
                    install: token,
                    reload,
                    generation: summary.generation,
                });
                let response =
                    format!(
                    "ok install token={} gen={} records={} native={} aliases={} defaults={}{}\n",
                    token,
                    summary.generation,
                    summary.records,
                    summary.native,
                    summary.aliases,
                    u8::from(self.bindings_defaults_active()),
                    if self.action.is_some() { " action=1" } else { "" }
                );
                self.respond(&response);
                Ok(())
            }
            Err(err) => {
                self.finish_rejected(token, err.label());
                Err(err.label())
            }
        }
    }

    fn reject_staged(&mut self, token: u64, reason: &str) {
        if self
            .staged
            .as_ref()
            .is_some_and(|ready| ready.token == token)
        {
            let staged = self.staged.take();
            if staged.as_ref().and_then(|r| r.reload) == Some(0) {
                self.local_deadline = None;
            }
            self.reloads_rolled_back = self.reloads_rolled_back.saturating_add(1);
        }
        self.finish_rejected(token, reason);
    }

    fn take_activation_request(&mut self) -> Option<u64> {
        self.activation_request.take()
    }

    fn reload_cancelled(&self) -> bool {
        self.reload_cancelled.is_some()
    }

    fn installs_ok(&self) -> u64 {
        self.installs_ok
    }

    fn installs_rejected(&self) -> u64 {
        self.installs_rejected
    }

    pub(super) fn dispatch_alias(&mut self, alias: &str) -> bool {
        if validate_alias(alias).is_err() {
            self.dispatch_dropped = self.dispatch_dropped.saturating_add(1);
            return false;
        }
        let line = format!("dispatch {alias}\n");
        let queued = self
            .connection
            .as_mut()
            .is_some_and(|conn| conn.queue(line.as_bytes()));
        if queued {
            self.dispatch_queued = self.dispatch_queued.saturating_add(1);
        } else {
            self.dispatch_dropped = self.dispatch_dropped.saturating_add(1);
        }
        queued
    }

    pub(super) fn dispatch_action(&mut self, action: AdapterAction) -> Result<(), &'static str> {
        if self.connection.is_none() {
            self.dispatch_dropped = self.dispatch_dropped.saturating_add(1);
            return Err("adapter_disconnected");
        }
        let alias = match action {
            AdapterAction::UniversalPaste => {
                self.action.as_ref().ok_or("action_unavailable")?.clone()
            }
        };
        if self.dispatch_alias(&alias) {
            Ok(())
        } else {
            Err("adapter_busy")
        }
    }

    pub(super) fn reload_pending(&self) -> bool {
        self.reload_pending.is_some()
            || self.reload_cancelled.is_some()
            || self.staged.is_some()
            || self.committed.is_some()
    }

    pub(super) fn reload_next_deadline(&self) -> Option<Instant> {
        let pending = self.reload_pending.as_ref().map(|pending| pending.deadline);
        match (pending, self.local_deadline) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    pub(super) fn config_error(&self) -> Option<&str> {
        self.config_error.as_deref()
    }

    pub(super) fn take_reload_outcomes(&mut self) -> Vec<ReloadOutcome> {
        self.reload_outcomes.drain(..).collect()
    }

    fn push_reload_outcome(&mut self, outcome: ReloadOutcome) {
        if self.reload_outcomes.len() >= MAX_RELOAD_OUTCOMES {
            let _ = self.reload_outcomes.pop_front();
        }
        self.reload_outcomes.push_back(outcome);
    }

    pub(super) fn note_reload_rejected(&mut self, reason: &'static str) {
        self.reloads_requested = self.reloads_requested.saturating_add(1);
        self.reloads_rejected = self.reloads_rejected.saturating_add(1);
        self.reload_partial_cause = None;
        self.config_error = Some(reason.to_string());
    }

    /// Queue one bounded `reload <token>` request to the installed adapter. At
    /// most one reload transaction is in flight; duplicate attempts are busy.
    pub(super) fn begin_reload(&mut self, now: Instant) -> Result<u64, &'static str> {
        if self.reload_pending.is_some()
            || self.reload_cancelled.is_some()
            || self.staged.is_some()
            || self.committed.is_some()
        {
            return Err("busy");
        }
        if self.connection.is_none() {
            self.note_reload_rejected("adapter_disconnected");
            return Err("adapter_disconnected");
        }
        if !self.bindings.is_installed() {
            self.note_reload_rejected("adapter_unavailable");
            return Err("adapter_unavailable");
        }
        if self.ready.is_some()
            || self
                .connection
                .as_ref()
                .is_some_and(|conn| conn.pending.is_some())
        {
            return Err("busy");
        }
        let token = self.reload_next_token.max(1);
        let line = format!("reload {token}\n");
        if !self
            .connection
            .as_mut()
            .is_some_and(|conn| conn.queue(line.as_bytes()))
        {
            return Err("adapter_busy");
        }
        self.reload_next_token = token.saturating_add(1).max(1);
        self.reloads_requested = self.reloads_requested.saturating_add(1);
        self.reload_partial_cause = None;
        self.reload_pending = Some(PendingReload {
            token,
            deadline: now + Duration::from_millis(RELOAD_DEADLINE_MS),
        });
        Ok(token)
    }

    fn note_committed_partial(&mut self, cause: &str, committed: CommittedReload) {
        self.committed = None;
        if committed.reload == 0 {
            self.local_deadline = None;
        }
        self.reloads_rejected = self.reloads_rejected.saturating_add(1);
        self.reloads_partial = self.reloads_partial.saturating_add(1);
        self.reload_partial_cause = Some(cause.to_string());
        self.config_error = Some("committed_activation_failed".to_string());
        if committed.reload > 0 {
            self.push_reload_outcome(ReloadOutcome {
                token: committed.reload,
                ok: false,
                reason: Some("committed_activation_failed".to_string()),
                generation: committed.generation,
            });
        }
    }

    pub(super) fn expire_reload(&mut self, now: Instant) {
        if self
            .reload_pending
            .as_ref()
            .is_some_and(|pending| now >= pending.deadline)
        {
            let pending = self.reload_pending.take();
            if let Some(pending) = pending {
                if let Some(committed) = self
                    .committed
                    .take_if(|committed| committed.reload == pending.token)
                {
                    self.note_committed_partial("reload_timeout", committed);
                } else {
                    if let Some(staged) = self
                        .staged
                        .take_if(|staged| staged.reload == Some(pending.token))
                    {
                        let _ = staged;
                        self.reloads_rolled_back = self.reloads_rolled_back.saturating_add(1);
                    }
                    self.reload_cancelled = Some(pending.token);
                    self.reloads_rejected = self.reloads_rejected.saturating_add(1);
                    self.config_error = Some("reload_timeout".to_string());
                    self.push_reload_outcome(ReloadOutcome {
                        token: pending.token,
                        ok: false,
                        reason: Some("reload_timeout".to_string()),
                        generation: self.bindings.generation(),
                    });
                }
            }
        }
        if self.local_deadline.is_some_and(|deadline| now >= deadline) {
            self.local_deadline = None;
            if let Some(committed) = self.committed.take_if(|committed| committed.reload == 0) {
                self.note_committed_partial("reload_timeout", committed);
            } else if self
                .staged
                .take_if(|staged| staged.reload == Some(0))
                .is_some()
            {
                self.reloads_rejected = self.reloads_rejected.saturating_add(1);
                self.reloads_rolled_back = self.reloads_rolled_back.saturating_add(1);
                self.config_error = Some("reload_timeout".to_string());
            }
        }
    }

    /// Cancel one pending pre-commit transaction (worker recovery), keeping
    /// last-known-good state and remembering the token so a late completion
    /// cannot commit afterward. A transaction the authority already committed
    /// is deliberately not cancelled here; it completes or reports an explicit
    /// committed-but-activation-failed boundary at its deadline.
    pub(super) fn cancel_reload(&mut self, reason: &'static str) {
        if self
            .committed
            .as_ref()
            .is_some_and(|committed| committed.reload > 0)
        {
            return;
        }
        if let Some(pending) = self.reload_pending.take() {
            if let Some(staged) = self
                .staged
                .take_if(|staged| staged.reload == Some(pending.token))
            {
                let _ = staged;
                self.reloads_rolled_back = self.reloads_rolled_back.saturating_add(1);
            }
            self.reload_cancelled = Some(pending.token);
            self.reloads_rejected = self.reloads_rejected.saturating_add(1);
            self.config_error = Some(reason.to_string());
            self.push_reload_outcome(ReloadOutcome {
                token: pending.token,
                ok: false,
                reason: Some(reason.to_string()),
                generation: self.bindings.generation(),
            });
            return;
        }
        if self
            .staged
            .take_if(|staged| staged.reload == Some(0))
            .is_some()
        {
            self.local_deadline = None;
            self.reloads_rejected = self.reloads_rejected.saturating_add(1);
            self.reloads_rolled_back = self.reloads_rolled_back.saturating_add(1);
            self.config_error = Some(reason.to_string());
        }
    }

    fn fail_pending_reload(&mut self, reason: &'static str) {
        if let Some(committed) = self.committed.take() {
            if committed.reload > 0 {
                self.reload_pending
                    .take_if(|pending| pending.token == committed.reload);
            }
            self.note_committed_partial(reason, committed);
        }
        if let Some(pending) = self.reload_pending.take() {
            if let Some(staged) = self
                .staged
                .take_if(|staged| staged.reload == Some(pending.token))
            {
                let _ = staged;
                self.reloads_rolled_back = self.reloads_rolled_back.saturating_add(1);
            }
            self.reloads_rejected = self.reloads_rejected.saturating_add(1);
            self.config_error = Some(reason.to_string());
            self.push_reload_outcome(ReloadOutcome {
                token: pending.token,
                ok: false,
                reason: Some(reason.to_string()),
                generation: self.bindings.generation(),
            });
        }
        if self
            .staged
            .take_if(|staged| staged.reload == Some(0))
            .is_some()
        {
            self.local_deadline = None;
            self.config_error = Some(reason.to_string());
            self.reloads_rolled_back = self.reloads_rolled_back.saturating_add(1);
        }
        if self
            .ready
            .as_ref()
            .is_some_and(|ready| ready.reload.is_some())
        {
            self.ready = None;
        }
        if self.activation_request.is_some() {
            self.activation_request = None;
        }
        self.reload_cancelled = None;
    }

    fn finish_reload_active(&mut self, install: u64, reload: u64) {
        let Some(committed) = self.committed else {
            self.reload_stale = self.reload_stale.saturating_add(1);
            return;
        };
        if committed.install != install || committed.reload != reload {
            self.reload_stale = self.reload_stale.saturating_add(1);
            return;
        }
        self.committed = None;
        self.reloads_activated = self.reloads_activated.saturating_add(1);
        self.reload_partial_cause = None;
        self.config_error = None;
        if reload == 0 {
            self.local_deadline = None;
            return;
        }
        if self
            .reload_pending
            .take_if(|pending| pending.token == reload)
            .is_some()
        {
            self.reloads_ok = self.reloads_ok.saturating_add(1);
            self.push_reload_outcome(ReloadOutcome {
                token: reload,
                ok: true,
                reason: None,
                generation: committed.generation,
            });
        } else {
            self.reload_stale = self.reload_stale.saturating_add(1);
        }
    }

    fn finish_local_reload_error(&mut self, reason: String) {
        if let Some(committed) = self.committed.take_if(|committed| committed.reload == 0) {
            self.note_committed_partial(&reason, committed);
            return;
        }
        if let Some(staged) = self.staged.take_if(|staged| staged.reload == Some(0)) {
            let _ = staged;
            self.local_deadline = None;
            self.reloads_rolled_back = self.reloads_rolled_back.saturating_add(1);
            self.reloads_rejected = self.reloads_rejected.saturating_add(1);
            self.config_error = Some(reason);
        }
    }

    fn finish_reload_error(&mut self, token: u64, reason: Option<String>) {
        if token == 0 {
            self.finish_local_reload_error(reason.unwrap_or_else(|| "reload_failed".to_string()));
            return;
        }
        let reason = reason.unwrap_or_else(|| "reload_failed".to_string());
        if self
            .reload_pending
            .as_ref()
            .is_some_and(|p| p.token == token)
        {
            if let Some(committed) = self
                .committed
                .take_if(|committed| committed.reload == token)
            {
                self.reload_pending = None;
                self.note_committed_partial(&reason, committed);
                return;
            }
            self.reload_pending = None;
            if let Some(staged) = self.staged.take_if(|staged| staged.reload == Some(token)) {
                let _ = staged;
                self.reloads_rolled_back = self.reloads_rolled_back.saturating_add(1);
            }
            if reason != "reload_cancelled" {
                self.config_error = Some(reason.clone());
            }
            self.reloads_rejected = self.reloads_rejected.saturating_add(1);
            self.push_reload_outcome(ReloadOutcome {
                token,
                ok: false,
                reason: Some(reason),
                generation: self.bindings.generation(),
            });
        } else if self.reload_cancelled == Some(token) {
            self.reload_cancelled = None;
            if reason != "reload_cancelled" {
                self.config_error = Some(reason);
            }
        } else {
            self.reload_stale = self.reload_stale.saturating_add(1);
        }
    }

    pub(super) fn accept(&mut self) {
        let Some(listener) = self.listener.as_ref() else {
            return;
        };
        let stream = match listener.accept() {
            Ok((stream, _)) => stream,
            Err(_) => return,
        };
        let same_uid = socket_peercred(&stream)
            .ok()
            .is_some_and(|cred| cred.uid.as_raw() == rustix::process::getuid().as_raw());
        if !same_uid || stream.set_nonblocking(true).is_err() {
            return;
        }
        if self.connection.take().is_some() {
            self.disconnects = self.disconnects.saturating_add(1);
            self.clear_key_queue();
            self.action = None;
            self.clear_connection_policy_state();
        }
        self.fail_pending_reload("adapter_disconnected");
        self.accepted = self.accepted.saturating_add(1);
        self.connection = Some(AdapterConnection::new(stream));
    }

    pub(super) fn service(&mut self) {
        if self.connection.is_none() {
            return;
        }
        if !self.flush_writes() {
            self.drop_connection();
            return;
        }
        let mut lines: Vec<String> = Vec::new();
        let mut close = false;
        if let Some(conn) = self.connection.as_mut() {
            if conn.read_len < conn.read_buf.len() {
                match conn.stream.read(&mut conn.read_buf[conn.read_len..]) {
                    Ok(0) => close = true,
                    Ok(n) => conn.read_len += n,
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                    Err(_) => close = true,
                }
            }
            while let Some(pos) = conn.read_buf[..conn.read_len]
                .iter()
                .position(|&b| b == b'\n')
            {
                let Ok(text) = std::str::from_utf8(&conn.read_buf[..pos]) else {
                    close = true;
                    break;
                };
                lines.push(text.trim().to_string());
                conn.read_buf.copy_within(pos + 1..conn.read_len, 0);
                conn.read_len -= pos + 1;
                if lines.len() >= MAX_ADAPTER_LINES_PER_SERVICE {
                    break;
                }
            }
            if conn.read_len == conn.read_buf.len() {
                close = true;
            }
        }
        if close {
            self.drop_connection();
        }
        for line in lines {
            if self.connection.is_none() {
                break;
            }
            self.handle_line(&line);
        }
        if !self.flush_writes() {
            self.drop_connection();
        }
    }

    fn flush_writes(&mut self) -> bool {
        let Some(conn) = self.connection.as_mut() else {
            return true;
        };
        while conn.write_offset < conn.write_buf.len() {
            match conn.stream.write(&conn.write_buf[conn.write_offset..]) {
                Ok(0) => return false,
                Ok(n) => conn.write_offset += n,
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => return true,
                Err(_) => return false,
            }
        }
        conn.write_buf.clear();
        conn.write_offset = 0;
        true
    }

    fn drop_connection(&mut self) {
        if let Some(conn) = self.connection.take() {
            let _ = conn.stream.shutdown(Shutdown::Both);
            self.disconnects = self.disconnects.saturating_add(1);
            self.clear_key_queue();
            self.action = None;
            self.clear_connection_policy_state();
        }
        self.fail_pending_reload("adapter_disconnected");
    }

    fn respond(&mut self, line: &str) {
        if let Some(conn) = self.connection.as_mut() {
            if !conn.queue(line.as_bytes()) {
                self.drop_connection();
            }
        }
    }

    fn finish_rejected(&mut self, token: u64, reason: &str) {
        self.installs_rejected = self.installs_rejected.saturating_add(1);
        if reason != "reload_cancelled" {
            self.config_error = Some(reason.to_string());
        }
        let response = format!("err install token={token} reason={reason}\n");
        self.respond(&response);
    }

    fn pending_install(&mut self) -> Option<&mut PendingInstall> {
        if self
            .connection
            .as_ref()
            .is_none_or(|conn| conn.pending.is_none())
        {
            self.finish_rejected(0, "no_install");
            return None;
        }
        self.connection
            .as_mut()
            .and_then(|conn| conn.pending.as_mut())
            .filter(|pending| pending.error.is_none())
    }

    fn handle_line(&mut self, line: &str) {
        if line.is_empty() {
            return;
        }
        let parts: Vec<&str> = line.split_whitespace().collect();
        let pending_open = self
            .connection
            .as_ref()
            .is_some_and(|conn| conn.pending.is_some());
        let command = parts.first().copied();
        if pending_open && command == Some("key") {
            self.note_key_rejected();
            return;
        }
        if pending_open
            && !matches!(
                command,
                Some(
                    "rec"
                        | "cfg"
                        | "wl"
                        | "env"
                        | "action"
                        | "end"
                        | "install"
                        | "policy"
                        | "rules_changed"
                        | "reload_ok"
                        | "reload_error"
                )
            )
        {
            if let Some(pending) = self
                .connection
                .as_mut()
                .and_then(|conn| conn.pending.as_mut())
            {
                pending.error = Some("unexpected_line");
            }
            return;
        }
        match command {
            Some("hello") => {
                if parts.len() == 2 && parts[1] == "5" {
                    self.respond("ok hello\n");
                } else {
                    self.respond("err unsupported_protocol\n");
                }
            }
            Some("install") => {
                let token = parts.get(1).and_then(|t| t.parse::<u64>().ok());
                let count = parts.get(2).and_then(|c| c.parse::<usize>().ok());
                let (token, expected, reload, error) = match (parts.len(), token, count) {
                    (3 | 5, Some(token), Some(_)) if token == 0 => {
                        (token, 0, None, Some("invalid_install_header"))
                    }
                    (3, Some(token), Some(count)) if count <= MAX_BINDINGS => {
                        (token, count, None, None)
                    }
                    (3, Some(token), Some(_)) => (token, 0, None, Some("too_many_bindings")),
                    (5, Some(token), Some(count))
                        if parts[3] == "reload" && count <= MAX_BINDINGS =>
                    {
                        let reload_token = parts[4].parse::<u64>().ok();
                        match reload_token {
                            Some(reload_token) => (token, count, Some(reload_token), None),
                            None => (token, 0, None, Some("invalid_install_header")),
                        }
                    }
                    (5, Some(token), Some(_)) if parts[3] == "reload" => {
                        (token, 0, None, Some("too_many_bindings"))
                    }
                    (_, Some(token), _) => (token, 0, None, Some("invalid_install_header")),
                    _ => (0, 0, None, Some("invalid_install_header")),
                };
                let nested = self
                    .connection
                    .as_mut()
                    .and_then(|conn| conn.pending.take())
                    .is_some();
                let busy = self.ready.is_some()
                    || self.staged.is_some()
                    || self.committed.is_some()
                    || self.local_deadline.is_some();
                let cancelled = self.reload_cancelled.is_some();
                let reload_error = match reload {
                    Some(0) if self.reload_pending.is_some() => Some("reload_token_mismatch"),
                    Some(0) => None,
                    Some(reload_token) => match self.reload_pending.as_ref() {
                        Some(pending) if pending.token == reload_token => None,
                        Some(_) => Some("reload_token_mismatch"),
                        None => Some("reload_unknown"),
                    },
                    None if self.reload_pending.is_some() => Some("expected_reload_install"),
                    None => None,
                };
                if let Some(conn) = self.connection.as_mut() {
                    conn.pending = Some(PendingInstall {
                        token,
                        expected,
                        records: Vec::with_capacity(expected.min(MAX_BINDINGS)),
                        labels: BTreeMap::new(),
                        config: Vec::new(),
                        workspace_layouts: BTreeMap::new(),
                        env: BTreeMap::new(),
                        action: None,
                        rule_count: None,
                        reload,
                        error: if nested {
                            Some("nested_install")
                        } else if cancelled {
                            Some("reload_cancelled")
                        } else if let Some(error) = error {
                            Some(error)
                        } else if let Some(error) = reload_error {
                            Some(error)
                        } else if busy {
                            Some("busy")
                        } else {
                            None
                        },
                    });
                }
            }
            Some("rec") => {
                let Some(pending) = self.pending_install() else {
                    return;
                };
                let parsed = match parts.len() {
                    5 | 6 | 8 => {
                        let options = if parts.len() == 8 && parts[5] == "-" {
                            Ok(0)
                        } else {
                            parse_rec_options(parts.get(5).copied())
                        };
                        let label = if parts.len() == 8 {
                            decode_hex_text(parts[6], MAX_BIND_LABEL_BYTES, true)
                                .filter(|key| key.bytes().all(|b| (0x21..=0x7e).contains(&b)))
                                .zip(decode_hex_text(parts[7], MAX_BIND_DESCRIPTION_BYTES, true))
                                .map(|(key_label, description)| BindingLabel {
                                    key_label,
                                    description,
                                })
                        } else {
                            Some(BindingLabel::default())
                        };
                        match (
                            parts[1].parse::<u32>(),
                            parts[2].parse::<u32>(),
                            options,
                            label,
                        ) {
                            (Ok(modifiers), Ok(keycode), Ok(options), Some(label)) => {
                                let action = match parts[3] {
                                    "native" => match parse_action_token(parts[4]) {
                                        Ok(action) => Ok(action),
                                        Err(err) => Err(err.label()),
                                    },
                                    "alias" => {
                                        if parts[4].len() > MAX_ALIAS_BYTES
                                            || validate_alias(parts[4]).is_err()
                                        {
                                            Err("invalid_alias")
                                        } else {
                                            Ok(BindingAction::DispatchAlias(parts[4].to_string()))
                                        }
                                    }
                                    "global" => match validate_global_target(parts[4]) {
                                        Ok(()) => {
                                            Ok(BindingAction::GlobalShortcut(parts[4].to_string()))
                                        }
                                        Err(err) => Err(err.label()),
                                    },
                                    _ => Err("invalid_action"),
                                };
                                action.map(|action| {
                                    (
                                        BindingRecord {
                                            keycode,
                                            modifiers,
                                            action,
                                            options,
                                        },
                                        label,
                                    )
                                })
                            }
                            (_, _, Err(reason), _) => Err(reason),
                            _ => Err("invalid_record"),
                        }
                    }
                    _ => Err("invalid_record"),
                };
                match parsed {
                    Ok((record, label)) if pending.records.len() < pending.expected => {
                        pending
                            .labels
                            .insert((record.modifiers, record.keycode), label);
                        pending.records.push(record);
                    }
                    Ok(_) => pending.error = Some("record_count_mismatch"),
                    Err(reason) => pending.error = Some(reason),
                }
            }
            Some("cfg") => {
                let Some(pending) = self.pending_install() else {
                    return;
                };
                if parts.len() != 3
                    || pending.config.len() >= 16
                    || parts[1].len() > 128
                    || parts[2].len() > 256
                {
                    pending.error = Some("invalid_config");
                    return;
                }
                if parts[1] == "window.rules" {
                    let raw = parts[2];
                    if pending.rule_count.is_some()
                        || raw.is_empty()
                        || raw.len() > 4
                        || !raw.bytes().all(|b| b.is_ascii_digit())
                    {
                        pending.error = Some("invalid_config");
                        return;
                    }
                    let count: usize = match raw.parse() {
                        Ok(count) if count <= MAX_RULE_CAPABILITY => count,
                        _ => {
                            pending.error = Some("invalid_config");
                            return;
                        }
                    };
                    pending.rule_count = Some(count);
                    return;
                }
                pending
                    .config
                    .push((parts[1].to_string(), parts[2].to_string()));
            }
            Some("wl") => {
                let Some(pending) = self.pending_install() else {
                    return;
                };
                if parts.len() != 3
                    || pending.workspace_layouts.len() >= 10
                    || parts[1].is_empty()
                    || parts[1].len() > 2
                    || parts[1].starts_with('0')
                    || !parts[1].bytes().all(|b| b.is_ascii_digit())
                {
                    pending.error = Some("invalid_config");
                    return;
                }
                let Ok(workspace) = parts[1].parse::<usize>() else {
                    pending.error = Some("invalid_config");
                    return;
                };
                let Some(layout) = WorkspaceLayout::from_label(parts[2]) else {
                    pending.error = Some("unsupported_layout");
                    return;
                };
                if workspace == 0
                    || workspace > 10
                    || pending.workspace_layouts.contains_key(&(workspace - 1))
                {
                    pending.error = Some("invalid_config");
                    return;
                }
                pending.workspace_layouts.insert(workspace - 1, layout);
            }
            Some("env") => {
                let Some(pending) = self.pending_install() else {
                    return;
                };
                let name = parts.get(1).copied().unwrap_or("");
                if parts.len() != 3 || !valid_env_name(name) || name.len() > MAX_ENV_NAME_BYTES {
                    pending.error = Some("invalid_env");
                    return;
                }
                let Some(value) = decode_hex_text(parts[2], MAX_ENV_VALUE_BYTES, true) else {
                    pending.error = Some("invalid_env");
                    return;
                };
                if !valid_env_value(&value) {
                    pending.error = Some("invalid_env");
                    return;
                }
                let previous = pending
                    .env
                    .get(name)
                    .map_or(0, |existing| name.len() + existing.len());
                let total: usize = pending
                    .env
                    .iter()
                    .map(|(key, value)| key.len() + value.len())
                    .sum();
                if (!pending.env.contains_key(name) && pending.env.len() >= MAX_ENV_ENTRIES)
                    || total - previous + name.len() + value.len() > MAX_ENV_TOTAL_BYTES
                {
                    pending.error = Some("invalid_env");
                    return;
                }
                pending.env.insert(name.to_string(), value);
            }
            Some("action") => {
                let Some(pending) = self.pending_install() else {
                    return;
                };
                if pending.action.is_some() {
                    pending.error = Some("duplicate_action");
                    return;
                }
                if parts.len() != 3 || AdapterAction::from_symbol(parts[1]).is_none() {
                    pending.error = Some("invalid_action");
                    return;
                }
                if parts[2].len() > MAX_ALIAS_BYTES || validate_alias(parts[2]).is_err() {
                    pending.error = Some("invalid_alias");
                    return;
                }
                pending.action = Some(parts[2].to_string());
            }
            Some("key") => self.handle_key_line(&parts),
            Some("policy") => self.handle_policy_reply(line),
            Some("rules_changed") => {
                if parts.len() == 1 {
                    self.rules_changed = self.rules_changed.saturating_add(1);
                } else if parts.len() == 2 && parts[1] == "reload" {
                    self.rules_props_changed = self.rules_props_changed.saturating_add(1);
                }
            }
            Some("reload_error") => {
                if let Some((token, reason)) = parse_reload_error(line) {
                    self.finish_reload_error(token, Some(reason));
                } else {
                    self.reload_malformed = self.reload_malformed.saturating_add(1);
                }
            }
            Some("end") => {
                let token = match parts.len() {
                    2 => parts[1].parse::<u64>().ok(),
                    _ => None,
                };
                let pending = self
                    .connection
                    .as_mut()
                    .and_then(|conn| conn.pending.take());
                let Some(pending) = pending else {
                    self.finish_rejected(token.unwrap_or(0), "no_install");
                    return;
                };
                if let Some(reason) = pending.error {
                    self.finish_rejected(pending.token, reason);
                    return;
                }
                let Some(end_token) = token else {
                    self.finish_rejected(pending.token, "invalid_install_end");
                    return;
                };
                if pending.token != end_token {
                    self.finish_rejected(pending.token, "install_token_mismatch");
                    return;
                }
                if pending.records.len() != pending.expected {
                    self.finish_rejected(pending.token, "record_count_mismatch");
                    return;
                }
                if self.ready.is_some() {
                    self.finish_rejected(pending.token, "busy");
                    return;
                }
                let parsed = match parse_adapter_config(&pending.config) {
                    Ok(parsed) => parsed,
                    Err(reason) => {
                        self.finish_rejected(pending.token, reason);
                        return;
                    }
                };
                if let Err(err) = self.bindings.check(&pending.records) {
                    self.finish_rejected(pending.token, err.label());
                    return;
                }
                if pending.reload.is_some()
                    && (self.staged.is_some() || self.committed.is_some() || self.ready.is_some())
                {
                    self.finish_rejected(pending.token, "busy");
                    return;
                }
                self.ready = Some(ReadyInstall {
                    token: pending.token,
                    records: pending.records,
                    labels: pending.labels,
                    config: parsed.config,
                    default_layout: parsed.default_layout,
                    workspace_layouts: pending.workspace_layouts,
                    env: pending.env,
                    action: pending.action,
                    rule_count: pending.rule_count,
                    reload: pending.reload,
                });
            }
            Some("activate") => match parse_activation_request(line) {
                Some(token) => {
                    if self.activation_request.is_some() || self.committed.is_some() {
                        self.reload_malformed = self.reload_malformed.saturating_add(1);
                        self.respond(&format!("err install token={token} reason=busy\n"));
                    } else {
                        self.activation_request = Some(token);
                    }
                }
                None => {
                    self.reload_malformed = self.reload_malformed.saturating_add(1);
                }
            },
            Some("active") => match parse_active(line) {
                Some((install, reload)) => self.finish_reload_active(install, reload),
                None => self.reload_malformed = self.reload_malformed.saturating_add(1),
            },
            Some("reload_ok") => {
                self.reload_malformed = self.reload_malformed.saturating_add(1);
            }
            _ => self.respond("err unknown_command\n"),
        }
    }

    pub(super) fn status_text(&self) -> String {
        let mut out = String::new();
        let socket = if self.listener.is_some() {
            "present"
        } else {
            "missing"
        };
        let _ = writeln!(out, "adapter_socket={socket}");
        let _ = writeln!(
            out,
            "adapter_connected={}",
            u8::from(self.connection.is_some())
        );
        let _ = writeln!(out, "adapter_accepted={}", self.accepted);
        let _ = writeln!(out, "adapter_disconnects={}", self.disconnects);
        let _ = writeln!(out, "adapter_installs_ok={}", self.installs_ok);
        let _ = writeln!(out, "adapter_installs_rejected={}", self.installs_rejected);
        let _ = writeln!(
            out,
            "adapter_action_installed={}",
            u8::from(self.action.is_some())
        );
        let _ = writeln!(out, "adapter_env_entries={}", self.env.len());
        let _ = writeln!(out, "adapter_dispatch_queued={}", self.dispatch_queued);
        let _ = writeln!(out, "adapter_dispatch_dropped={}", self.dispatch_dropped);
        let _ = writeln!(out, "adapter_key_queued={}", self.key_queued);
        let _ = writeln!(out, "adapter_key_dropped={}", self.key_dropped);
        let _ = writeln!(out, "adapter_key_rejected={}", self.key_rejected);
        let _ = writeln!(out, "adapter_rules={}", self.rule_count);
        let _ = writeln!(out, "adapter_policy_requests={}", self.policy_requests);
        let _ = writeln!(out, "adapter_policy_ok={}", self.policy_ok);
        let _ = writeln!(
            out,
            "adapter_policy_eval_requests={}",
            self.policy_eval_requests
        );
        let _ = writeln!(out, "adapter_policy_eval_ok={}", self.policy_eval_ok);
        let _ = writeln!(out, "adapter_policy_coalesced={}", self.policy_coalesced);
        let _ = writeln!(out, "adapter_policy_malformed={}", self.policy_malformed);
        let _ = writeln!(out, "adapter_policy_stale={}", self.policy_stale);
        let _ = writeln!(
            out,
            "adapter_policy_unsupported={}",
            self.policy_unsupported
        );
        let _ = writeln!(
            out,
            "adapter_policy_replies_dropped={}",
            self.policy_replies_dropped
        );
        for kind in PolicyFallback::ALL {
            let _ = writeln!(
                out,
                "adapter_policy_fallback_{}={}",
                kind.label(),
                self.policy_fallbacks[kind.index()]
            );
        }
        let _ = writeln!(
            out,
            "adapter_reload_pending={}",
            u8::from(self.reload_pending.is_some())
        );
        let _ = writeln!(
            out,
            "adapter_reload_cancelled={}",
            u8::from(self.reload_cancelled.is_some())
        );
        let phase = if self.committed.is_some() {
            "committed"
        } else if self.staged.is_some() {
            "staged"
        } else if self
            .ready
            .as_ref()
            .is_some_and(|ready| ready.reload.is_some())
        {
            "validated"
        } else if self.reload_pending.is_some() {
            "requested"
        } else {
            "idle"
        };
        let _ = writeln!(out, "adapter_reload_phase={phase}");
        let _ = writeln!(
            out,
            "adapter_reload_partial={}",
            u8::from(self.reload_partial_cause.is_some())
        );
        let _ = writeln!(
            out,
            "adapter_reload_partial_cause={}",
            self.reload_partial_cause.as_deref().unwrap_or("-")
        );
        let _ = writeln!(out, "adapter_reloads_requested={}", self.reloads_requested);
        let _ = writeln!(out, "adapter_reloads_ok={}", self.reloads_ok);
        let _ = writeln!(out, "adapter_reloads_rejected={}", self.reloads_rejected);
        let _ = writeln!(out, "adapter_reloads_staged={}", self.reloads_staged);
        let _ = writeln!(out, "adapter_reloads_committed={}", self.reloads_committed);
        let _ = writeln!(out, "adapter_reloads_activated={}", self.reloads_activated);
        let _ = writeln!(out, "adapter_reloads_partial={}", self.reloads_partial);
        let _ = writeln!(
            out,
            "adapter_reloads_rolled_back={}",
            self.reloads_rolled_back
        );
        let _ = writeln!(out, "adapter_reload_stale={}", self.reload_stale);
        let _ = writeln!(out, "adapter_reload_malformed={}", self.reload_malformed);
        let _ = writeln!(
            out,
            "adapter_config_error={}",
            self.config_error.as_deref().unwrap_or("-")
        );
        let _ = writeln!(
            out,
            "bindings_installed={}",
            u8::from(self.bindings.is_installed())
        );
        let _ = writeln!(out, "bindings_mode={}", self.bindings_mode_label());
        let _ = writeln!(
            out,
            "bindings_defaults_active={}",
            u8::from(self.bindings_defaults_active())
        );
        let _ = writeln!(out, "bindings_records={}", self.bindings.record_count());
        let _ = writeln!(out, "bindings_native={}", self.bindings.native_count());
        let _ = writeln!(out, "bindings_aliases={}", self.bindings.alias_count());
        let _ = writeln!(out, "bindings_globals={}", self.bindings.global_count());
        let _ = writeln!(out, "bindings_generation={}", self.bindings.generation());
        let _ = writeln!(out, "bindings_rejected={}", self.bindings.rejected_count());
        let _ = writeln!(
            out,
            "bindings_last_error={}",
            self.bindings.last_error().unwrap_or("-")
        );
        out
    }

    pub(super) fn cleanup(&mut self) {
        self.drop_connection();
        self.listener = None;
        let _ = std::fs::remove_file(&self.socket_path);
    }
}

impl SessionState {
    fn dispatch_adapter_action(&mut self, keycode: u32, action: BindingAction, allow_locked: bool) {
        match action {
            BindingAction::Native(command) => self.wm_handle_command(command),
            BindingAction::WindowDrag | BindingAction::WindowResize => {}
            BindingAction::DispatchAlias(alias) => {
                if self.adapter.dispatch_alias(&alias) && allow_locked {
                    self.session_exec.grant_locked_dispatch();
                }
            }
            BindingAction::GlobalShortcut(target) => {
                let fired = if allow_locked {
                    self.trigger_global_shortcut_locked(&target, true)
                } else {
                    self.trigger_global_shortcut(&target, true)
                };
                if fired {
                    self.remember_global_shortcut_release(keycode, &target, allow_locked);
                }
            }
        }
    }

    pub(super) fn adapter_match_and_dispatch(&mut self, keycode: u32, depressed: u32) -> bool {
        if !self.config.wm_enabled || self.core.lock_active() {
            return false;
        }
        let Some((action, options)) = self.adapter.match_binding(keycode, depressed) else {
            return false;
        };
        let consume = options & BINDING_OPTION_NON_CONSUMING == 0;
        if consume {
            self.wm.consume_key(keycode);
        }
        if options & BINDING_OPTION_REPEATING != 0 {
            self.adapter
                .start_repeat(keycode, depressed, Instant::now());
        }
        self.dispatch_adapter_action(keycode, action, false);
        consume
    }

    /// Match a vertical pointer-wheel pseudo-key chord against the configured
    /// table using canonical depressed modifiers and dispatch it once. Axis
    /// impulses have no release, and locked sessions never match.
    pub(super) fn adapter_match_axis_and_dispatch(&mut self, keycode: u32) -> bool {
        if !self.config.wm_enabled
            || self.core.lock_active()
            || self.input.lock_active()
            || !self.adapter.bindings_active()
        {
            return false;
        }
        let depressed = self
            .keymap
            .canonical_modifiers(self.input.modifiers().depressed);
        let Some((action, _options)) = self.adapter.match_axis_binding(keycode, depressed) else {
            return false;
        };
        self.dispatch_adapter_action(keycode, action, false);
        true
    }

    pub(super) fn adapter_match_and_dispatch_locked(
        &mut self,
        keycode: u32,
        depressed: u32,
    ) -> bool {
        if !self.config.wm_enabled || !self.input.lock_active() {
            return false;
        }
        let Some((action, options)) = self.adapter.match_binding(keycode, depressed) else {
            return false;
        };
        if options & BINDING_OPTION_LOCKED == 0
            || matches!(
                action,
                BindingAction::Native(_) | BindingAction::WindowDrag | BindingAction::WindowResize
            )
        {
            return false;
        }
        let consume = options & BINDING_OPTION_NON_CONSUMING == 0;
        if consume {
            self.wm.consume_key(keycode);
        }
        if options & BINDING_OPTION_REPEATING != 0 {
            self.adapter
                .start_repeat(keycode, depressed, Instant::now());
        }
        self.dispatch_adapter_action(keycode, action, true);
        consume
    }

    pub(super) fn binding_repeat_next_deadline(&self) -> Option<Instant> {
        self.adapter.repeat_deadline()
    }

    pub(super) fn process_binding_repeat(&mut self, now: Instant) {
        if !self.config.wm_enabled || self.adapter.repeat.is_empty() {
            return;
        }
        let interval = Duration::from_millis(BINDING_REPEAT_INTERVAL_MS);
        let locked = self.input.lock_active();
        let mut due: Vec<(u32, u32)> = Vec::new();
        for entry in &mut self.adapter.repeat {
            if now >= entry.2 {
                due.push((entry.0, entry.1));
                entry.2 = now + interval;
            }
        }
        for (keycode, depressed) in due {
            if !self.input.keys_down().contains(&keycode) {
                self.adapter.stop_repeat(keycode);
                continue;
            }
            let Some((action, options)) = self.adapter.match_binding(keycode, depressed) else {
                self.adapter.stop_repeat(keycode);
                continue;
            };
            if options & BINDING_OPTION_REPEATING == 0
                || (locked && options & BINDING_OPTION_LOCKED == 0)
                || matches!(
                    action,
                    BindingAction::Native(_)
                        | BindingAction::WindowDrag
                        | BindingAction::WindowResize
                )
            {
                self.adapter.stop_repeat(keycode);
                continue;
            }
            self.dispatch_adapter_action(keycode, action, locked);
        }
    }

    pub(super) fn clear_binding_input_state(&mut self) {
        self.adapter.clear_repeat();
        self.wm.clear_consumed();
        self.input.end_pointer_interaction();
        self.clear_global_shortcut_releases();
    }

    pub(super) fn adapter_accept(&mut self) {
        self.adapter.accept();
    }

    fn reload_precheck(
        &self,
        config: WmConfig,
        default_layout: WorkspaceLayout,
        layouts: &BTreeMap<usize, WorkspaceLayout>,
    ) -> Option<&'static str> {
        if self.core.lock_active() || self.lock_phase != SessionLockPhase::Unlocked {
            return Some("locked");
        }
        if self.wm.config() != config
            || self.wm.default_layout() != default_layout
            || &self.wm.workspace_layout_overrides() != layouts
        {
            if self.core.override_scene_pending() {
                return Some("locked");
            }
            if self.pending_target.is_some() {
                return Some("deferred");
            }
        }
        None
    }

    /// Validate a reload candidate without activating it. The authority keeps
    /// its last-known-good binding table/config until the adapter requests
    /// activation and the authority commits in one atomic step.
    fn stage_adapter_reload(&mut self, ready: ReadyInstall) {
        if self.adapter.reload_cancelled() {
            self.adapter.reject_ready(ready.token, "reload_cancelled");
            return;
        }
        let config = ready.config;
        let default_layout = ready.default_layout;
        let layouts = ready.workspace_layouts.clone();
        if let Some(reason) = self.reload_precheck(config, default_layout, &layouts) {
            self.adapter.reject_ready(ready.token, reason);
            return;
        }
        self.adapter.stage_ready(ready);
    }

    fn activate_adapter_reload(&mut self, token: u64) {
        let Some(ready) = self.adapter.take_staged(token) else {
            let reason = if self.adapter.reload_cancelled() {
                "reload_cancelled"
            } else {
                "no_staged"
            };
            self.adapter.reject_staged(token, reason);
            return;
        };
        if !self.session_exec.can_apply_config_env(&ready.env) {
            self.adapter.reject_staged(token, "env_limit");
            return;
        }
        let config = ready.config;
        let default_layout = ready.default_layout;
        let layouts = ready.workspace_layouts.clone();
        if let Some(reason) = self.reload_precheck(config, default_layout, &layouts) {
            self.adapter.reject_staged(token, reason);
            return;
        }
        let old_config = self.wm.config();
        let old_default = self.wm.default_layout();
        let old_layouts = self.wm.workspace_layout_overrides();
        let changed =
            old_config != config || old_default != default_layout || old_layouts != layouts;
        if changed {
            let mut candidate = self.wm.clone();
            let output = self.wm_output_rect();
            let area = self.usable_area_for(&self.layer_stack);
            candidate.set_config_and_layouts_in(config, default_layout, &layouts, output, area);
            match self.wm_try_apply(candidate, false) {
                Ok(()) => {}
                Err(StateError::Locked) => {
                    self.adapter.reject_staged(token, "locked");
                    return;
                }
                Err(err) if Self::wm_error_deferrable(&err) => {
                    self.pending_target = None;
                    self.adapter.reject_staged(token, "deferred");
                    return;
                }
                Err(_) => {
                    self.adapter.reject_staged(token, "state_rejected");
                    return;
                }
            }
        }
        let committed = self.adapter.commit_staged(ready).is_ok();
        if committed {
            self.session_exec
                .apply_config_env(self.adapter.active_env());
        }
        if !committed && changed {
            // The validated binding table install is unreachable after the
            // stage check; restore the previous WM config and layouts so both
            // sides stay last-known-good if it ever fails.
            let output = self.wm_output_rect();
            let area = self.usable_area_for(&self.layer_stack);
            let mut rollback = self.wm.clone();
            rollback.set_config_and_layouts_in(old_config, old_default, &old_layouts, output, area);
            let _ = self.wm_try_apply(rollback, false);
        }
    }

    /// Admit one parsed adapter install atomically: a changed WM config is
    /// accepted through the same WM/scene transaction admission before the
    /// binding table commits and is acknowledged. Locked/backpressured config
    /// changes are rejected together with their bindings (last-known-good
    /// table and style remain); bindings-only installs touch no scene.
    fn admit_adapter_install(&mut self, ready: ReadyInstall) {
        if !self.session_exec.can_apply_config_env(&ready.env) {
            self.adapter.reject_ready(ready.token, "env_limit");
            return;
        }
        let config = ready.config;
        let default_layout = ready.default_layout;
        let layouts = ready.workspace_layouts.clone();
        if self.adapter.reload_pending()
            && (self.core.lock_active() || self.lock_phase != SessionLockPhase::Unlocked)
        {
            self.adapter.reject_ready(ready.token, "locked");
            return;
        }
        if self.wm.config() != config
            || self.wm.default_layout() != default_layout
            || self.wm.workspace_layout_overrides() != layouts
        {
            if self.core.lock_active()
                || self.lock_phase != SessionLockPhase::Unlocked
                || self.core.override_scene_pending()
            {
                self.adapter.reject_ready(ready.token, "locked");
                return;
            }
            if self.pending_target.is_some() {
                self.adapter.reject_ready(ready.token, "deferred");
                return;
            }
            let mut candidate = self.wm.clone();
            let output = self.wm_output_rect();
            let area = self.usable_area_for(&self.layer_stack);
            candidate.set_config_and_layouts_in(config, default_layout, &layouts, output, area);
            match self.wm_try_apply(candidate, false) {
                Ok(()) => {}
                Err(StateError::Locked) => {
                    self.adapter.reject_ready(ready.token, "locked");
                    return;
                }
                Err(err) if Self::wm_error_deferrable(&err) => {
                    // wm_try_apply created this pending target from a fresh WM
                    // clone (no commit/removal resources): drop it so no
                    // config-only target survives without its bindings.
                    self.pending_target = None;
                    self.adapter.reject_ready(ready.token, "deferred");
                    return;
                }
                Err(_) => {
                    self.adapter.reject_ready(ready.token, "state_rejected");
                    return;
                }
            }
        }
        self.adapter.commit_ready(ready);
        self.session_exec
            .apply_config_env(self.adapter.active_env());
    }

    /// Deliver finished reload outcomes to waiting private control clients.
    /// Missing/timed-out clients are ignored without disturbing the transaction.
    pub(super) fn deliver_reload_outcomes(&mut self) {
        let outcomes = self.adapter.take_reload_outcomes();
        for outcome in outcomes {
            let Some(conn) = self
                .control_pending
                .iter_mut()
                .find(|conn| conn.reload == Some(outcome.token))
            else {
                continue;
            };
            conn.reload = None;
            conn.response = if outcome.ok {
                format!("ok reload activated gen={}\n", outcome.generation).into_bytes()
            } else {
                format!(
                    "err reload {}\n",
                    outcome.reason.as_deref().unwrap_or("reload_failed")
                )
                .into_bytes()
            };
            conn.responded = true;
        }
    }

    pub(super) fn adapter_service(&mut self) {
        let before_ok = self.adapter.installs_ok();
        let before_rejected = self.adapter.installs_rejected();
        let before_generation = self.adapter.bindings_generation();
        let before_disconnects = self.adapter.disconnect_count();
        let was_connected = self.adapter.connection_active();
        self.adapter.service();
        if self.adapter.disconnect_count() > before_disconnects && was_connected {
            self.session_exec.clear_locked_grants();
            self.release_all_adapter_keys();
            self.fallback_all_pending_maps(PolicyFallback::Disconnected);
        }
        let now = Instant::now();
        self.adapter.expire_reload(now);
        let requests = self.adapter.take_key_requests();
        for request in requests {
            self.handle_adapter_key_request(request, now);
        }
        self.process_adapter_keys(now);
        if let Some(ready) = self.adapter.take_ready() {
            if ready.reload.is_some() {
                self.stage_adapter_reload(ready);
            } else {
                self.admit_adapter_install(ready);
            }
        }
        if let Some(token) = self.adapter.take_activation_request() {
            self.activate_adapter_reload(token);
        }
        let ok_delta = self.adapter.installs_ok().saturating_sub(before_ok);
        if ok_delta > 0 {
            self.session_exec
                .apply_config_env(self.adapter.active_env());
            self.clear_binding_input_state();
            self.fallback_all_pending_maps(PolicyFallback::Reload);
        }
        if self.adapter.take_rules_changed() > 0 {
            self.request_window_policy_eval_all(false);
        }
        if self.adapter.take_rules_props_changed() > 0 {
            self.request_window_policy_eval_all(true);
        }
        for token in self.adapter.take_malformed_policy_tokens() {
            self.fallback_pending_policy_token(token, PolicyFallback::Malformed);
        }
        for reply in self.adapter.take_policy_replies() {
            self.apply_policy_reply(reply);
        }
        let rejected_delta = self
            .adapter
            .installs_rejected()
            .saturating_sub(before_rejected);
        if ok_delta > 0 {
            self.record_journal(JournalEvent::BindingTable {
                outcome: if before_generation == 0 {
                    BindingTableOutcome::Installed
                } else {
                    BindingTableOutcome::Replaced
                },
                generation: self.adapter.bindings_generation(),
                records: self.adapter.bindings_records() as u64,
                defaults_active: self.adapter.bindings_defaults_active(),
            });
        }
        if rejected_delta > 0 {
            self.record_journal(JournalEvent::BindingTable {
                outcome: BindingTableOutcome::Rejected,
                generation: self.adapter.bindings_generation(),
                records: self.adapter.bindings_records() as u64,
                defaults_active: self.adapter.bindings_defaults_active(),
            });
        }
        self.deliver_reload_outcomes();
    }
}

#[cfg(test)]
mod tests {
    use super::{parse_adapter_config, parse_color};

    #[test]
    fn color_parser_matches_hyprland_hash_semantics() {
        assert_eq!(parse_color("#33ccff"), Ok(0x33cc_ff));
        assert_eq!(parse_color("#7AA2F7"), Ok(0x7aa2_f7));
        assert_eq!(parse_color("#33ccff80"), Ok(0x33cc_ff));
        assert_eq!(parse_color("#ff33ccff"), Ok(0xff33_cc));
        assert_eq!(parse_color("#7af"), Ok(0x77aa_ff));
        assert_eq!(parse_color("#000"), Ok(0));
        assert_eq!(parse_color("#FFF"), Ok(0xffffff));
        assert_eq!(parse_color("rgba(33ccffee)"), Ok(0x33cc_ff));
        assert_eq!(parse_color("rgb(595959)"), Ok(0x595959));
        assert_eq!(parse_color("#7aa2f7"), parse_color("#7aa2f700"));
        for bad in [
            "",
            "#",
            "#1",
            "#12",
            "#1234",
            "#12345",
            "#1234567",
            "#123456789",
            "#ggg",
            "#12345g",
            "#1234567g",
            "#123456gz",
            "#+12345",
            "33ccff",
            "rgba(33ccffee00)",
            "rgb(33ccff80)",
            "rgba(33ccf)",
            "rgb(zzzzzz)",
        ] {
            assert_eq!(parse_color(bad), Err("invalid_config"), "{bad}");
        }
    }

    #[test]
    fn adapter_config_uses_hyprland_hash_color_semantics() {
        let entries = |active: &str, inactive: &str| {
            vec![
                ("general.col.active_border".to_string(), active.to_string()),
                (
                    "general.col.active_border.colors.1".to_string(),
                    active.to_string(),
                ),
                (
                    "general.col.inactive_border".to_string(),
                    inactive.to_string(),
                ),
            ]
        };
        let parsed = parse_adapter_config(&entries("#7af", "#59595980")).expect("config");
        assert_eq!(parsed.config.active_border, 0x77aa_ff);
        assert_eq!(parsed.config.inactive_border, 0x595959);
        let parsed = parse_adapter_config(&entries("#12345678", "#abcdef")).expect("config");
        assert_eq!(parsed.config.active_border, 0x123456);
        assert_eq!(parsed.config.inactive_border, 0xabcdef);
        assert_eq!(
            parse_adapter_config(&entries("#1234", "#abcdef")).err(),
            Some("invalid_config")
        );
    }
}
