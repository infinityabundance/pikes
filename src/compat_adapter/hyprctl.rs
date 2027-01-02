//! Pure external `hyprctl` compatibility shim parsing/formatting (std only).
//!
//! This module is compiled directly into the standalone `pikes-compat-hypr`
//! multi-call binary via `#[path = "../compat_adapter/hyprctl.rs"]`. It never
//! links the `pikes` crate, spawns processes, touches the filesystem, opens
//! sockets or evaluates Lua/shell; all I/O lives in the thin binary target.
//!
//! Closed compatibility subset
//! ---------------------------
//! Only observed pinned Omarchy shell startup/query uses are supported:
//! * `-j monitors|clients|workspaces|status|activewindow|activeworkspace`
//!   (flag before or after the command) forwarded unchanged over the existing
//!   `.socket.sock` requests.
//! * `status` (no `-j`) forwarded as the truthful plain `status` query
//!   (`configProvider: lua` and `backend: <wayland|error>` lines).
//! * `version` and `-j version` forwarded as the truthful bounded adapter
//!   `version`/`j/version` queries (Pikes identity, unknown commit/date).
//! * `cursorpos [-j]` forwarding `cursorpos`/`j/cursorpos` (optional flag
//!   before or after, exactly one command word) and validating the exact
//!   bounded plain `"x, y"` or JSON object response before printing it.
//! * `dispatch <expr>` forwarded as `dispatch <expr>` to the existing closed
//!   dispatch mapping and authority lock/validation semantics.
//! * `-j getoption NAME` for the closed Pikes policy option set below.
//! * `-j --batch "getoption A ; getoption B ; ..."` for semicolon-separated
//!   `getoption NAME` commands only (blank-line separated JSON chunks).
//! * `--batch "dispatch EXPR ; dispatch EXPR ..."` for up to 32 bounded
//!   semicolon-separated closed dispatch requests (one `ok`/error line per
//!   command, matching the stock window-pop script's batch contract and the
//!   stock close-all script's one-close-per-client batch across the full
//!   bounded 32-window snapshot), or a closed mixed query batch of up to 32
//!   `j/getoption NAME`, `devices`, `binds` and `dispatch EXPR` chunks joined
//!   with blank lines (pinned keybindings cache query).
//! * `binds` and `-j binds` forwarded as the bounded adapter `binds`/`j/binds`
//!   queries (installed configured records: `key`, `keycode`, `modmask`,
//!   `description`, opaque `dispatcher: __lua`, empty `arg`), with the plain
//!   response required to be empty or start with `bind` and the JSON response a
//!   `[...]` array.
//! * `-j devices` synthetic single fixed static-US keyboard seat (stub-backed;
//!   Pikes has no physical devices or layout switching).
//! * `eval <source>` keeps the exact normalized pinned templates: the
//!   `omarchy-hyprland-window-minimize` focus-without-warp Lua template with
//!   one digits-only workspace id, translated to the existing closed
//!   `hl.dsp.focus({ workspace = "N" })` dispatch (Pikes never warps the
//!   pointer, so `cursor.no_warps` semantics hold inherently); the pinned
//!   `omarchy-capture-region` `hl.dispatch(hl.dsp.cursor.move({ x = N,
//!   y = N }))` template (closed pointer-move dispatch); the pinned
//!   `o.workspace_mode({ workspace = "N", mode = "M" })` toggle template;
//!   and the pinned `hl.env("NAME", "VALUE", true)` locale template. Any
//!   other non-blank source is accepted only as bounded general Lua
//!   (printable ASCII plus LF/TAB, <=2048 bytes, `lua <hex>`) forwarded to
//!   the Lua adapter's bounded private eval socket. No Lua is evaluated in the
//!   shim, adapter or authority.
//! * `switchxkblayout [--] all|pikes-seat0 <index>` accepts the pinned
//!   `all <index>` and `-- <name> <index>` forms (optional `--`, bounded
//!   single-token device name <=64 bytes, decimal index 0..=99 without a
//!   leading zero) and reports truthful single-layout identity success `ok`
//!   only for index 0 of a configured single layout; other indices, unknown
//!   devices, missing/multi-layout keymaps and authority absence fail closed
//!   with a bounded error.
//! * `seterror disable` (plain only) and legacy `keyword <opt> <value>` forms
//!   are forwarded as the re-joined bounded words; the pinned 0.57.2 Lua-only
//!   config registers no `keyword` command, so the adapter returns the exact
//!   pinned `unknown request` (`seterror disable` returns `ok` with no overlay
//!   state). Other `seterror` forms and `keyword` with fewer than two arguments
//!   remain rejected.
//! * `hyprctl hyprsunset ...`, `reload`, malformed `eval` strings,
//!   `instances`, plain `activeworkspace`/`activewindow`, `layers`,
//!   `monitors all`, arbitrary option names and malformed/oversized arguments
//!   are rejected explicitly (nonzero exit, bounded stderr, no stdout, no
//!   fabricated success).
//!
//! Arguments are bounded in count/length/total bytes and restricted to
//! printable ASCII without control characters. Output JSON bytes are stable.

pub use crate::hypr::{
    json_string, valid_window_ref_token, GetPropKind as PropName, WorkspaceMode,
};

pub const MAX_ARGS: usize = 16;
// Per-argument cap equals the total-argument bound (the whole request is
// already capped at state::MAX_REQUEST_BYTES = 4096), so a full 32-chunk
// close-all batch with 16-hex-digit addresses (worst case 2365 bytes) fits.
pub const MAX_ARG_BYTES: usize = 4096;
pub const MAX_TOTAL_ARG_BYTES: usize = 4096;
pub const MAX_BATCH_OPTIONS: usize = 8;
// Bound tied to the bounded window set: the authority admits at most
// `core::MAX_LAYERS = 32` windows/layers and the adapter's `state::MAX_WINDOWS
// = 32` caps `j/clients`, so 32 close chunks cover every window the stock
// `omarchy-hyprland-window-close-all` batch can report. Also caps mixed
// closed-query batch chunks (each chunk response and the 512 KiB joined
// total stay bounded).
pub const MAX_BATCH_DISPATCH: usize = 32;
pub const MAX_BATCH_RESPONSE_BYTES: usize = 512 * 1024;
pub const MAX_RESPONSE_BYTES: usize = 256 * 1024;
pub const MAX_ERROR_BYTES: usize = 240;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShmError {
    Empty,
    TooManyArgs,
    ArgTooLong,
    TotalTooLong,
    InvalidChar,
    InvalidFlag,
    MissingJson,
    UnexpectedJson,
    Usage,
    InvalidBatch,
    BatchTooLarge,
    Unsupported,
}

impl ShmError {
    pub fn message(self) -> &'static str {
        match self {
            ShmError::Empty => "missing command or empty argument",
            ShmError::TooManyArgs => "too many arguments",
            ShmError::ArgTooLong => "argument too long",
            ShmError::TotalTooLong => "arguments too large",
            ShmError::InvalidChar => "invalid argument character",
            ShmError::InvalidFlag => "invalid flag",
            ShmError::MissingJson => "json flag required",
            ShmError::UnexpectedJson => "json flag not supported for command",
            ShmError::Usage => "invalid command arguments",
            ShmError::InvalidBatch => "invalid batch command",
            ShmError::BatchTooLarge => "too many batch options",
            ShmError::Unsupported => "unsupported command or option",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OptionName {
    DecorationRounding,
    GeneralGapsOut,
    AnimationsEnabled,
    InputKbLayout,
    InputKbVariant,
    GeneralLayout,
    MiscDisableAutoreload,
    DebugSuppressErrors,
    DecorationBlurEnabled,
    DecorationShadowEnabled,
}

const OPTION_NAMES: [(OptionName, &str); 10] = [
    (OptionName::DecorationRounding, "decoration:rounding"),
    (OptionName::GeneralGapsOut, "general:gaps_out"),
    (OptionName::AnimationsEnabled, "animations:enabled"),
    (OptionName::InputKbLayout, "input:kb_layout"),
    (OptionName::InputKbVariant, "input:kb_variant"),
    (OptionName::GeneralLayout, "general:layout"),
    (OptionName::MiscDisableAutoreload, "misc:disable_autoreload"),
    (OptionName::DebugSuppressErrors, "debug:suppress_errors"),
    (OptionName::DecorationBlurEnabled, "decoration:blur:enabled"),
    (
        OptionName::DecorationShadowEnabled,
        "decoration:shadow:enabled",
    ),
];

impl OptionName {
    pub fn parse(name: &str) -> Option<Self> {
        let canonical = match name {
            "misc.disable_autoreload" => "misc:disable_autoreload",
            "debug.suppress_errors" => "debug:suppress_errors",
            "decoration.blur.enabled" => "decoration:blur:enabled",
            "decoration.shadow.enabled" => "decoration:shadow:enabled",
            other => other,
        };
        OPTION_NAMES
            .iter()
            .find_map(|(option, text)| (*text == canonical).then_some(*option))
    }

    pub fn canonical(self) -> &'static str {
        OPTION_NAMES
            .iter()
            .find_map(|(option, text)| (*option == self).then_some(*text))
            .unwrap_or("")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Query {
    Status,
    Monitors,
    Workspaces,
    Clients,
    ActiveWindow,
    ActiveWorkspace,
    Layers,
    Instances,
}

impl Query {
    pub fn socket_request(self) -> &'static str {
        match self {
            Query::Status => "j/status",
            Query::Monitors => "j/monitors",
            Query::Workspaces => "j/workspaces",
            Query::Clients => "j/clients",
            Query::ActiveWindow => "j/activewindow",
            Query::ActiveWorkspace => "j/activeworkspace",
            Query::Layers => "j/layers",
            Query::Instances => "j/instances",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    Query(Query),
    QueryPlain(Query),
    MonitorsAll { json: bool },
    CursorPos { json: bool },
    Dispatch(String),
    WorkspaceMode { workspace: u8, mode: WorkspaceMode },
    EvalEnv { name: String, value: String },
    EvalCursorMove { x: i32, y: i32 },
    EvalLua { source: String },
    SwitchXkbLayout { device: Option<String>, index: u8 },
    GetOption(OptionName),
    Batch(Vec<OptionName>),
    BatchDispatch(Vec<String>),
    BatchMixed(Vec<Command>),
    GetProp { window: String, prop: PropName },
    Devices,
    DevicesPlain,
    PluginList,
    Binds { json: bool },
    Version { json: bool },
    Reload,
    ConfigErrors,
    ForwardRequest(String),
}

fn json_only(json: bool) -> Result<(), ShmError> {
    json.then_some(()).ok_or(ShmError::MissingJson)
}

fn plain_only(json: bool) -> Result<(), ShmError> {
    (!json).then_some(()).ok_or(ShmError::UnexpectedJson)
}

fn batch_chunk(raw: &str) -> Result<&str, ShmError> {
    let chunk = raw.trim_matches(' ');
    (!chunk.is_empty())
        .then_some(chunk)
        .ok_or(ShmError::InvalidBatch)
}

fn parse_batch(spec: &str) -> Result<Vec<OptionName>, ShmError> {
    let mut options = Vec::new();
    for raw in spec.split(';') {
        let chunk = batch_chunk(raw)?;
        let name = chunk
            .strip_prefix("getoption ")
            .ok_or(ShmError::InvalidBatch)?;
        let name = name.trim_matches(' ');
        if name.is_empty() || name.contains(' ') {
            return Err(ShmError::InvalidBatch);
        }
        let option = OptionName::parse(name).ok_or(ShmError::Unsupported)?;
        if options.len() >= MAX_BATCH_OPTIONS {
            return Err(ShmError::BatchTooLarge);
        }
        options.push(option);
    }
    if options.is_empty() {
        return Err(ShmError::InvalidBatch);
    }
    Ok(options)
}

fn parse_batch_mixed(spec: &str) -> Result<Command, ShmError> {
    let mut chunks = Vec::new();
    let mut all_dispatch = true;
    for raw in spec.split(';') {
        let chunk = batch_chunk(raw)?;
        let next = if let Some(expression) = chunk.strip_prefix("dispatch ") {
            let expression = expression.trim_matches(' ');
            if expression.is_empty() {
                return Err(ShmError::InvalidBatch);
            }
            if expression.len() > MAX_ARG_BYTES {
                return Err(ShmError::ArgTooLong);
            }
            Command::Dispatch(expression.to_string())
        } else if let Some(name) = chunk.strip_prefix("j/getoption ") {
            let name = name.trim_matches(' ');
            if name.is_empty() || name.contains(' ') {
                return Err(ShmError::InvalidBatch);
            }
            all_dispatch = false;
            Command::GetOption(OptionName::parse(name).ok_or(ShmError::Unsupported)?)
        } else if chunk == "devices" {
            all_dispatch = false;
            Command::DevicesPlain
        } else if chunk == "binds" {
            all_dispatch = false;
            Command::Binds { json: false }
        } else {
            return Err(ShmError::InvalidBatch);
        };
        if chunks.len() >= MAX_BATCH_DISPATCH {
            return Err(ShmError::BatchTooLarge);
        }
        chunks.push(next);
    }
    if chunks.is_empty() {
        return Err(ShmError::InvalidBatch);
    }
    if !all_dispatch {
        return Ok(Command::BatchMixed(chunks));
    }
    let expressions = chunks
        .into_iter()
        .map(|chunk| match chunk {
            Command::Dispatch(expression) => expression,
            _ => String::new(),
        })
        .collect();
    Ok(Command::BatchDispatch(expressions))
}

/// Closed pinned `omarchy-hyprland-window-minimize` focus-without-warp
/// template: exact normalized structure, one digits-only workspace id.
pub fn parse_eval_focus_workspace(text: &str) -> Option<&str> {
    let trimmed = text.trim();
    if trimmed.len() > 512 {
        return None;
    }
    let rest = trimmed.strip_prefix("local focus = hl.dsp.focus({ workspace = \"")?;
    let (workspace, tail) = rest.split_once(
        "\" })\n  if hl.get_config('cursor.no_warps') then\n    return hl.dispatch(focus)\n  end\n\n  hl.config({ cursor = { no_warps = true } })\n  local ok, result = pcall(hl.dispatch, focus)\n  hl.config({ cursor = { no_warps = false } })\n  if not ok then\n    error(result)\n  end\n  return result",
    )?;
    if !tail.is_empty()
        || workspace.is_empty()
        || workspace.len() > 4
        || workspace.starts_with('0')
        || !workspace.bytes().all(|byte| byte.is_ascii_digit())
    {
        return None;
    }
    Some(workspace)
}

/// Closed pinned `hl.env("NAME", "VALUE", true)` locale eval template.
/// Name/value are bounded printable ASCII without escapes/control characters.
pub fn parse_eval_env(text: &str) -> Option<(String, String)> {
    let trimmed = text.trim();
    let rest = trimmed.strip_prefix("hl.env(\"")?;
    let (name, rest) = rest.split_once("\", \"")?;
    let (value, rest) = rest.split_once("\", true)")?;
    if !rest.is_empty()
        || name.is_empty()
        || name.len() > 64
        || !name
            .as_bytes()
            .first()
            .is_some_and(|b| *b == b'_' || b.is_ascii_alphabetic())
        || !name.bytes().all(|b| b == b'_' || b.is_ascii_alphanumeric())
        || value.len() > 512
        || value
            .bytes()
            .any(|b| b.is_ascii_control() || b == 0x7f || b == b'\\' || b == b'"')
    {
        return None;
    }
    Some((name.to_string(), value.to_string()))
}

/// Closed pinned `omarchy-capture-region` cursor warp template:
/// `hl.dispatch(hl.dsp.cursor.move({ x = N, y = N }))` with bounded
/// non-negative in-output coordinates and no extra tokens/newlines.
pub fn parse_eval_cursor_move(text: &str) -> Option<(i32, i32)> {
    let trimmed = text.trim_matches(' ');
    if trimmed.len() > 128 {
        return None;
    }
    let rest = trimmed.strip_prefix("hl.dispatch(hl.dsp.cursor.move({ x = ")?;
    let (x, rest) = rest.split_once(", y = ")?;
    let (y, tail) = rest.split_once(" }))")?;
    if !tail.is_empty() {
        return None;
    }
    // Authority output geometry is bounded to 8192 px per axis.
    let x = bounded_decimal(x, 4, 8191)? as i32;
    let y = bounded_decimal(y, 4, 8191)? as i32;
    Some((x, y))
}

fn bounded_decimal(raw: &str, max_digits: usize, max: u32) -> Option<u32> {
    if raw.len() > max_digits || (raw.len() > 1 && raw.starts_with('0')) {
        return None;
    }
    crate::hypr::parse_u32_digits(raw, max, "value").ok()
}

/// Bounded hex-encoded env eval request for the private Lua adapter socket.
pub fn env_eval_request(name: &str, value: &str) -> String {
    let hex = |text: &str| {
        if text.is_empty() {
            "-".to_string()
        } else {
            crate::hypr::hex_bytes(text.as_bytes())
        }
    };
    format!("env {} {}", hex(name), hex(value))
}

/// Closed pinned `omarchy-hyprland-workspace-layout-toggle` saved-layout
/// template: exact single-line `o.workspace_mode({ workspace = "N", mode =
/// "M" })` with N 1..=10 (no leading zero) and a closed layout name.
pub fn parse_eval_workspace_mode(text: &str) -> Option<(u8, WorkspaceMode)> {
    if text.bytes().any(|byte| byte < 0x20 || byte == 0x7f) {
        return None;
    }
    let trimmed = text.trim_matches(' ');
    if trimmed.len() > 512 {
        return None;
    }
    let rest = trimmed.strip_prefix("o.workspace_mode({ workspace = \"")?;
    let (workspace, rest) = rest.split_once("\", mode = \"")?;
    let (mode, tail) = rest.split_once("\" })")?;
    if !tail.is_empty() {
        return None;
    }
    let workspace = bounded_decimal(workspace, 2, 10)?;
    if workspace == 0 {
        return None;
    }
    let workspace = workspace as u8;
    let mode = match mode {
        "dwindle" => WorkspaceMode::Dwindle,
        "floating" => WorkspaceMode::Floating,
        "scrolling" => WorkspaceMode::Scrolling,
        _ => return None,
    };
    Some((workspace, mode))
}

/// Parse one bounded `hyprctl` argv (without argv[0]).
pub fn parse_args(args: &[String]) -> Result<Command, ShmError> {
    if args.is_empty() {
        return Err(ShmError::Empty);
    }
    if args.len() > MAX_ARGS {
        return Err(ShmError::TooManyArgs);
    }
    let eval_template = args.len() == 2 && args[0] == "eval";
    let mut total = 0usize;
    for (index, arg) in args.iter().enumerate() {
        if arg.is_empty() {
            return Err(ShmError::Empty);
        }
        if arg.len() > MAX_ARG_BYTES {
            return Err(ShmError::ArgTooLong);
        }
        total = total.checked_add(arg.len()).ok_or(ShmError::TotalTooLong)?;
        if total > MAX_TOTAL_ARG_BYTES {
            return Err(ShmError::TotalTooLong);
        }
        let allow_ws = eval_template && index == 1;
        if !arg.bytes().all(|byte| {
            (0x20..=0x7e).contains(&byte) || (allow_ws && matches!(byte, b'\n' | b'\t'))
        }) {
            return Err(ShmError::InvalidChar);
        }
    }
    let mut json = false;
    let mut words: Vec<&str> = Vec::with_capacity(args.len());
    for arg in args {
        if arg == "-j" {
            if json {
                return Err(ShmError::InvalidFlag);
            }
            json = true;
        } else {
            words.push(arg.as_str());
        }
    }
    let Some(&command) = words.first() else {
        return Err(ShmError::Empty);
    };
    match command {
        "monitors" => match words.len() {
            2 if words[1] == "all" => Ok(Command::MonitorsAll { json }),
            1 if json => Ok(Command::Query(Query::Monitors)),
            1 => Ok(Command::QueryPlain(Query::Monitors)),
            _ => Err(ShmError::Usage),
        },
        "activewindow" if !json && words.len() == 1 => Ok(Command::QueryPlain(Query::ActiveWindow)),
        "status" => match (words.len(), json) {
            (1, true) => Ok(Command::Query(Query::Status)),
            (1, false) => Ok(Command::QueryPlain(Query::Status)),
            _ => Err(ShmError::Usage),
        },
        "clients" | "workspaces" | "activewindow" | "activeworkspace" | "layers" | "instances" => {
            json_only(json)?;
            if words.len() != 1 {
                return Err(ShmError::Usage);
            }
            let query = match command {
                "clients" => Query::Clients,
                "workspaces" => Query::Workspaces,
                "activewindow" => Query::ActiveWindow,
                "activeworkspace" => Query::ActiveWorkspace,
                "layers" => Query::Layers,
                "instances" => Query::Instances,
                _ => Query::Status,
            };
            Ok(Command::Query(query))
        }
        "plugin" => {
            json_only(json)?;
            if words.len() != 2 || words[1] != "list" {
                return Err(ShmError::Unsupported);
            }
            Ok(Command::PluginList)
        }
        "version" if words.len() == 1 => Ok(Command::Version { json }),
        "binds" if words.len() == 1 => Ok(Command::Binds { json }),
        "binds" => Err(ShmError::Usage),
        "cursorpos" if words.len() == 1 => Ok(Command::CursorPos { json }),
        "cursorpos" => Err(ShmError::Usage),
        "getoption" => {
            json_only(json)?;
            if words.len() != 2 {
                return Err(ShmError::Usage);
            }
            let option = OptionName::parse(words[1]).ok_or(ShmError::Unsupported)?;
            Ok(Command::GetOption(option))
        }
        "--batch" => {
            if words.len() != 2 {
                return Err(ShmError::Usage);
            }
            if json {
                Ok(Command::Batch(parse_batch(words[1])?))
            } else {
                parse_batch_mixed(words[1])
            }
        }
        "getprop" => {
            plain_only(json)?;
            if words.len() != 3 {
                return Err(ShmError::Usage);
            }
            if !valid_window_ref_token(words[1]) {
                return Err(ShmError::Unsupported);
            }
            let prop = PropName::parse(words[2]).ok_or(ShmError::Unsupported)?;
            Ok(Command::GetProp {
                window: words[1].to_string(),
                prop,
            })
        }
        "devices" if words.len() == 1 => Ok(if json {
            Command::Devices
        } else {
            Command::DevicesPlain
        }),
        "reload" | "configerrors" => {
            plain_only(json)?;
            if words.len() != 1 {
                return Err(ShmError::Usage);
            }
            Ok(if command == "reload" {
                Command::Reload
            } else {
                Command::ConfigErrors
            })
        }
        "dispatch" => {
            plain_only(json)?;
            if words.len() < 2 {
                return Err(ShmError::Usage);
            }
            Ok(Command::Dispatch(words[1..].join(" ")))
        }
        // Legacy `keyword`/`seterror` forms forward the exact re-joined validated
        // words to the adapter's pinned refusal/no-state reply.
        "keyword" if words.len() >= 3 => Ok(Command::ForwardRequest(words.join(" "))),
        "seterror" if !json && words.len() == 2 && words[1] == "disable" => {
            Ok(Command::ForwardRequest(words.join(" ")))
        }
        "switchxkblayout" => {
            plain_only(json)?;
            let tokens = words[1..].strip_prefix(&["--"][..]).unwrap_or(&words[1..]);
            let [device, index] = tokens else {
                return Err(ShmError::Usage);
            };
            let device = match *device {
                "all" => None,
                name if valid_name_token(name) => Some(name.to_string()),
                _ => return Err(ShmError::Unsupported),
            };
            let index = bounded_decimal(index, 2, 99).ok_or(ShmError::Usage)? as u8;
            Ok(Command::SwitchXkbLayout { device, index })
        }
        "eval" => {
            plain_only(json)?;
            if words.len() != 2 {
                return Err(ShmError::Usage);
            }
            if let Some((x, y)) = parse_eval_cursor_move(words[1]) {
                return Ok(Command::EvalCursorMove { x, y });
            }
            if let Some(workspace) = parse_eval_focus_workspace(words[1]) {
                return Ok(Command::Dispatch(format!(
                    "hl.dsp.focus({{ workspace = \"{workspace}\" }})"
                )));
            }
            if let Some((name, value)) = parse_eval_env(words[1]) {
                return Ok(Command::EvalEnv { name, value });
            }
            if let Some((workspace, mode)) = parse_eval_workspace_mode(words[1]) {
                return Ok(Command::WorkspaceMode { workspace, mode });
            }
            let source =
                crate::hypr::valid_lua_eval_source(words[1]).ok_or(ShmError::Unsupported)?;
            Ok(Command::EvalLua {
                source: source.to_string(),
            })
        }
        _ => Err(ShmError::Unsupported),
    }
}

/// Bounded single-token instance or synthetic keyboard device name.
pub fn valid_name_token(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name != "."
        && name != ".."
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
}

/// Parse one bounded `hyprctl` argv including the optional closed
/// `--instance <name>` flag. Runtime matching against the live instance is
/// enforced by the binary before any response is produced.
pub fn parse_invocation(args: &[String]) -> Result<(Option<String>, Command), ShmError> {
    if args.len() > MAX_ARGS {
        return Err(ShmError::TooManyArgs);
    }
    let mut instance = None;
    let mut rest = Vec::with_capacity(args.len());
    let mut i = 0usize;
    while i < args.len() {
        if args[i] == "--instance" {
            if instance.is_some() {
                return Err(ShmError::InvalidFlag);
            }
            let Some(name) = args.get(i + 1) else {
                return Err(ShmError::Usage);
            };
            if !valid_name_token(name) {
                return Err(ShmError::InvalidFlag);
            }
            instance = Some(name.clone());
            i += 2;
        } else {
            rest.push(args[i].clone());
            i += 1;
        }
    }
    let command = parse_args(&rest)?;
    Ok((instance, command))
}

/// Blank-line separated JSON chunks (`\n\n` between commands, no trailing
/// newline; the binary writes one CLI newline).
pub fn batch_json(chunks: &[String]) -> String {
    chunks.join("\n\n")
}

fn layout_description(layout: &str, variant: &str) -> String {
    let base = match layout {
        "us" => "English (US)",
        "de" => "German",
        "fr" => "French",
        "gb" => "English (UK)",
        other => other,
    };
    if variant.is_empty() {
        base.to_string()
    } else {
        format!("{base} ({variant})")
    }
}

/// Bounded `-j devices` JSON for Pikes' single seat. The `pikesSynthetic`
/// marker and `pikes-seat0` name remain explicit stub labels; `layout`,
/// `variant` and `active_keymap` come from the authority's installed keymap
/// metadata and stay empty/unresolved when the keymap is unrecognized.
fn keymap_parts<'a>(
    layout: Option<&'a str>,
    variant: Option<&'a str>,
) -> (&'a str, &'a str, String) {
    match layout {
        Some(layout) => {
            let variant = variant.unwrap_or("");
            (layout, variant, layout_description(layout, variant))
        }
        None => ("", "", String::new()),
    }
}

pub fn devices_json(layout: Option<&str>, variant: Option<&str>) -> String {
    let (layout, variant, active_keymap) = keymap_parts(layout, variant);
    format!(
        "{{\"pikesSynthetic\":true,\"mice\":[],\"keyboards\":[{{\"address\":\"0x0000000000000001\",\"name\":{},\"rules\":\"\",\"model\":\"\",\"layout\":{},\"variant\":{},\"options\":{},\"active_keymap\":{},\"active_layout_index\":0,\"active_layout_name\":{},\"caps_lock\":false,\"num_lock\":false,\"main\":true}}],\"tablets\":[],\"touch\":[],\"switches\":[]}}",
        json_string("pikes-seat0"),
        json_string(layout),
        json_string(variant),
        json_string(""),
        json_string(&active_keymap),
        json_string(layout)
    )
}

/// Bounded plain `devices` text response for the single synthetic seat.
pub fn devices_plain(layout: Option<&str>, variant: Option<&str>) -> String {
    let (layout, variant, active_keymap) = keymap_parts(layout, variant);
    format!(
        "mice:\n\n\nKeyboards:\n\tKeyboard at 0x0000000000000001:\n\t\tpikes-seat0\n\t\t\trules: r \"\", m \"\", l \"{layout}\", v \"{variant}\", o \"\"\n\t\t\tactive layout index: 0\n\t\t\tactive keymap: {active_keymap}\n\t\t\tcapsLock: no\n\t\t\tnumLock: no\n\t\t\tmain: yes\n\n\nTablets:\n\n\nTouch:\n\n\nSwitches:\n"
    )
}

/// Validate a bounded plain `getprop` opacity response (`1`, `0`, or a
/// trimmed `0.xxx` thousandths decimal without control characters).
pub fn opacity_prop_response_ok(response: &str) -> bool {
    if response == "1" || response == "0" {
        return true;
    }
    let Some(frac) = response.strip_prefix("0.") else {
        return false;
    };
    !frac.is_empty()
        && frac.len() <= 3
        && frac.bytes().all(|byte| byte.is_ascii_digit())
        && !frac.ends_with('0')
}

/// Validate a caller-bounded `cursorpos` socket response: JSON object for
/// `-j`, else exact signed `"{x}, {y}"` plain text; no control characters.
pub fn cursorpos_response_ok(response: &str, json: bool) -> bool {
    if response.is_empty() || response.chars().any(char::is_control) {
        return false;
    }
    if json {
        return response.starts_with('{') && response.ends_with('}');
    }
    let Some((x, y)) = response.split_once(", ") else {
        return false;
    };
    [x, y].iter().all(|part| {
        let d = part.strip_prefix('-').unwrap_or(part);
        !d.is_empty() && d.len() <= 5 && d.bytes().all(|b| b.is_ascii_digit())
    })
}

/// Replace control characters with spaces and truncate on a char boundary.
pub fn bounded_text(value: &str, max: usize) -> String {
    crate::hypr::bounded_clean_text(value, max, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_string()).collect()
    }

    #[test]
    fn parses_closed_queries_dispatch_and_flag_order() {
        assert_eq!(
            parse_args(&args(&["-j", "status"])),
            Ok(Command::Query(Query::Status))
        );
        assert_eq!(
            parse_args(&args(&["status", "-j"])),
            Ok(Command::Query(Query::Status))
        );
        assert_eq!(
            parse_args(&args(&["status"])),
            Ok(Command::QueryPlain(Query::Status))
        );
        assert_eq!(
            parse_args(&args(&["status", "extra"])),
            Err(ShmError::Usage)
        );
        assert_eq!(
            parse_args(&args(&["monitors", "-j"])),
            Ok(Command::Query(Query::Monitors))
        );
        assert_eq!(
            parse_args(&args(&["monitors"])),
            Ok(Command::QueryPlain(Query::Monitors))
        );
        assert_eq!(
            parse_args(&args(&["-j", "monitors", "all"])),
            Ok(Command::MonitorsAll { json: true })
        );
        assert_eq!(
            parse_args(&args(&["monitors", "all"])),
            Ok(Command::MonitorsAll { json: false })
        );
        assert_eq!(
            parse_args(&args(&["activewindow"])),
            Ok(Command::QueryPlain(Query::ActiveWindow))
        );
        assert_eq!(parse_args(&args(&["devices"])), Ok(Command::DevicesPlain));
        assert_eq!(
            parse_args(&args(&["-j", "clients"])),
            Ok(Command::Query(Query::Clients))
        );
        assert_eq!(
            parse_args(&args(&["workspaces", "-j"])),
            Ok(Command::Query(Query::Workspaces))
        );
        assert_eq!(
            parse_args(&args(&["dispatch", "hl.dsp.focus({ workspace = \"2\" })"])),
            Ok(Command::Dispatch(
                "hl.dsp.focus({ workspace = \"2\" })".to_string()
            ))
        );
        assert_eq!(
            parse_args(&args(&[
                "dispatch",
                "resizeactive",
                "exact",
                "1300",
                "900",
                "address:0x1a"
            ])),
            Ok(Command::Dispatch(
                "resizeactive exact 1300 900 address:0x1a".to_string()
            ))
        );
        assert_eq!(
            parse_args(&args(&[
                "dispatch",
                "hl.dsp.focus({ workspace = \"2\" })",
                "extra"
            ])),
            Ok(Command::Dispatch(
                "hl.dsp.focus({ workspace = \"2\" }) extra".to_string()
            ))
        );
        for expression in [
            "hl.dsp.window.fullscreen_state({ internal = 0, client = 2 })",
            "hl.dsp.window.resize({ window = \"address:0x1a\", x = -40, y = 0, relative = true })",
            "hl.dsp.window.float({ action = \"off\" })",
        ] {
            assert_eq!(
                parse_args(&args(&["dispatch", expression])),
                Ok(Command::Dispatch(expression.to_string()))
            );
        }
        assert_eq!(parse_args(&args(&["-j", "devices"])), Ok(Command::Devices));
        assert_eq!(
            parse_args(&args(&["-j", "activewindow"])),
            Ok(Command::Query(Query::ActiveWindow))
        );
        assert_eq!(
            parse_args(&args(&["activeworkspace", "-j"])),
            Ok(Command::Query(Query::ActiveWorkspace))
        );
        assert_eq!(
            parse_args(&args(&["-j", "layers"])),
            Ok(Command::Query(Query::Layers))
        );
        assert_eq!(
            parse_args(&args(&["instances", "-j"])),
            Ok(Command::Query(Query::Instances))
        );
        assert_eq!(
            parse_args(&args(&["plugin", "list", "-j"])),
            Ok(Command::PluginList)
        );
        assert_eq!(parse_args(&args(&["reload"])), Ok(Command::Reload));
        assert_eq!(
            parse_args(&args(&["configerrors"])),
            Ok(Command::ConfigErrors)
        );
        assert_eq!(
            parse_args(&args(&["version"])),
            Ok(Command::Version { json: false })
        );
        assert_eq!(
            parse_args(&args(&["-j", "version"])),
            Ok(Command::Version { json: true })
        );
        assert_eq!(
            parse_args(&args(&["version", "-j"])),
            Ok(Command::Version { json: true })
        );
        assert!(parse_args(&args(&["version", "extra"])).is_err());
        assert_eq!(
            parse_args(&args(&["binds"])),
            Ok(Command::Binds { json: false })
        );
        assert_eq!(
            parse_args(&args(&["-j", "binds"])),
            Ok(Command::Binds { json: true })
        );
        assert_eq!(
            parse_args(&args(&["binds", "-j"])),
            Ok(Command::Binds { json: true })
        );
        for bad in [
            vec!["binds", "extra"],
            vec!["-j", "binds", "extra"],
            vec!["binds", "-j", "-j"],
        ] {
            assert!(parse_args(&args(&bad)).is_err(), "accepted {bad:?}");
        }
        assert_eq!(
            parse_invocation(&args(&["--instance", "0", "reload"])),
            Ok((Some("0".to_string()), Command::Reload))
        );
        assert_eq!(
            parse_invocation(&args(&["--instance", "sig_1", "-j", "layers"])),
            Ok((Some("sig_1".to_string()), Command::Query(Query::Layers)))
        );
        assert_eq!(
            parse_invocation(&args(&[
                "-j",
                "getoption",
                "misc.disable_autoreload",
                "--instance",
                "0"
            ])),
            Ok((
                Some("0".to_string()),
                Command::GetOption(OptionName::MiscDisableAutoreload)
            ))
        );
        for bad in [
            vec!["--instance"],
            vec!["--instance", "", "-j", "layers"],
            vec!["--instance", "../bad", "-j", "layers"],
            vec!["--instance", "a", "--instance", "b", "-j", "layers"],
            vec!["--instance", "sig", "-j", "plugin"],
            vec!["-j", "plugin"],
            vec!["plugin", "list"],
            vec!["-j", "plugin", "load", "x"],
            vec!["version", "extra"],
        ] {
            assert!(
                parse_invocation(&args(&bad)).is_err(),
                "must reject {bad:?}"
            );
        }
        assert_eq!(
            parse_args(&args(&["cursorpos"])),
            Ok(Command::CursorPos { json: false })
        );
        assert_eq!(
            parse_args(&args(&["-j", "cursorpos"])),
            Ok(Command::CursorPos { json: true })
        );
        assert_eq!(
            parse_args(&args(&["cursorpos", "-j"])),
            Ok(Command::CursorPos { json: true })
        );
        assert_eq!(
            parse_args(&args(&["getprop", "address:0x1a", "opacity"])),
            Ok(Command::GetProp {
                window: "address:0x1a".to_string(),
                prop: PropName::Opacity
            })
        );
        assert_eq!(
            parse_args(&args(&["getprop", "address:1a", "opacity_inactive"])),
            Ok(Command::GetProp {
                window: "address:1a".to_string(),
                prop: PropName::OpacityInactive
            })
        );
        for bad in [
            vec!["-j", "getprop", "address:0x1a", "opacity"],
            vec!["getprop", "class:foot", "opacity"],
            vec!["getprop", "address:0x1a", "border"],
            vec!["getprop", "address:0x1a"],
            vec!["getprop", "address:0x1a", "opacity", "extra"],
        ] {
            assert!(parse_args(&args(&bad)).is_err(), "accepted {bad:?}");
        }
        assert_eq!(Query::ActiveWindow.socket_request(), "j/activewindow");
        assert_eq!(Query::ActiveWorkspace.socket_request(), "j/activeworkspace");
    }

    #[test]
    fn parses_closed_options_and_blank_line_batch() {
        for (name, expected) in [
            ("decoration:rounding", OptionName::DecorationRounding),
            ("general:gaps_out", OptionName::GeneralGapsOut),
            ("animations:enabled", OptionName::AnimationsEnabled),
            ("input:kb_layout", OptionName::InputKbLayout),
            ("input:kb_variant", OptionName::InputKbVariant),
            ("general:layout", OptionName::GeneralLayout),
            ("misc:disable_autoreload", OptionName::MiscDisableAutoreload),
            ("misc.disable_autoreload", OptionName::MiscDisableAutoreload),
            ("debug:suppress_errors", OptionName::DebugSuppressErrors),
            ("debug.suppress_errors", OptionName::DebugSuppressErrors),
            ("decoration:blur:enabled", OptionName::DecorationBlurEnabled),
            (
                "decoration:shadow:enabled",
                OptionName::DecorationShadowEnabled,
            ),
        ] {
            assert_eq!(
                parse_args(&args(&["-j", "getoption", name])),
                Ok(Command::GetOption(expected))
            );
            assert_eq!(
                parse_args(&args(&["getoption", name, "-j"])),
                Ok(Command::GetOption(expected))
            );
        }
        let spec = "getoption decoration:rounding ; getoption general:gaps_out ; getoption animations:enabled";
        let parsed = parse_args(&args(&["-j", "--batch", spec])).expect("batch parse");
        assert_eq!(
            parsed,
            Command::Batch(vec![
                OptionName::DecorationRounding,
                OptionName::GeneralGapsOut,
                OptionName::AnimationsEnabled,
            ])
        );
        assert_eq!(
            parse_args(&args(&["--batch", spec, "-j"])),
            Ok(parsed.clone())
        );
        let Command::Batch(options) = parsed else {
            panic!("expected batch");
        };
        let names: Vec<&str> = options.iter().map(|option| option.canonical()).collect();
        assert_eq!(
            names,
            [
                "decoration:rounding",
                "general:gaps_out",
                "animations:enabled"
            ]
        );
        let output = format!(
            "{}\n",
            batch_json(&["{\"a\":1}".to_string(), "{\"b\":2}".to_string()])
        );
        assert_eq!(output, "{\"a\":1}\n\n{\"b\":2}\n");
    }

    fn eval_template(workspace: &str) -> String {
        format!(
            "\n  local focus = hl.dsp.focus({{ workspace = \"{workspace}\" }})\n  if hl.get_config('cursor.no_warps') then\n    return hl.dispatch(focus)\n  end\n\n  hl.config({{ cursor = {{ no_warps = true }} }})\n  local ok, result = pcall(hl.dispatch, focus)\n  hl.config({{ cursor = {{ no_warps = false }} }})\n  if not ok then\n    error(result)\n  end\n  return result\n"
        )
    }

    #[test]
    fn parses_only_exact_pinned_eval_focus_template() {
        for workspace in ["1", "2", "10"] {
            let template = eval_template(workspace);
            assert_eq!(parse_eval_focus_workspace(&template), Some(workspace));
            assert_eq!(
                parse_args(&args(&["eval", template.as_str()])),
                Ok(Command::Dispatch(format!(
                    "hl.dsp.focus({{ workspace = \"{workspace}\" }})"
                )))
            );
        }
        let valid = eval_template("2");
        for bad in [
            "hl.config({})".to_string(),
            valid.replace("workspace = \"2\"", "workspace = \"m+1\""),
            valid.replace("workspace = \"2\"", "workspace = \"0\""),
            valid.replace("workspace = \"2\"", "workspace = \"02\""),
            valid.replace("no_warps = true", "no_warps = false"),
            valid.replace("return result", "return result end"),
            format!("{valid}\nhl.dsp.exec_cmd('true')"),
            valid.replace('\n', "\r\n"),
            "x".repeat(513),
        ] {
            assert!(
                parse_eval_focus_workspace(&bad).is_none(),
                "accepted {bad:?}"
            );
            assert!(
                !matches!(
                    parse_args(&args(&["eval", bad.as_str()])),
                    Ok(Command::Dispatch(_))
                ),
                "parse_args accepted invalid focus template {bad:?}"
            );
        }
        let template = eval_template("2");
        for raw in [
            vec!["eval"],
            vec!["eval", template.as_str(), "extra"],
            vec!["-j", "eval", template.as_str()],
            vec!["eval", template.as_str(), "-j"],
        ] {
            assert!(parse_args(&args(&raw)).is_err(), "accepted {raw:?}");
        }
    }

    fn workspace_mode_template(workspace: &str, mode: &str) -> String {
        format!("o.workspace_mode({{ workspace = \"{workspace}\", mode = \"{mode}\" }})")
    }

    #[test]
    fn parses_only_exact_pinned_eval_env_template() {
        for (text, name, value) in [
            (
                "hl.env(\"LANG\", \"en_US.UTF-8\", true)",
                "LANG",
                "en_US.UTF-8",
            ),
            ("hl.env(\"LC_ALL\", \"C\", true)", "LC_ALL", "C"),
            ("hl.env(\"XDG_LOCALE\", \"a b\", true)", "XDG_LOCALE", "a b"),
        ] {
            assert_eq!(
                parse_eval_env(text),
                Some((name.to_string(), value.to_string()))
            );
            assert_eq!(
                parse_args(&args(&["eval", text])),
                Ok(Command::EvalEnv {
                    name: name.to_string(),
                    value: value.to_string(),
                })
            );
        }
        for bad in [
            "hl.env(\"LANG\", \"en_US.UTF-8\", false)",
            "hl.env(\"1BAD\", \"x\", true)",
            "hl.env(\"LANG\", \"a\\\"b\", true)",
            "hl.env(\"LANG\", \"a\\nb\", true)",
            "hl.env(\"LANG\", \"x\", true) extra",
            "hl.env(\"LANG\", \"\", true) ,",
        ] {
            assert!(parse_eval_env(bad).is_none(), "accepted {bad:?}");
            assert!(!matches!(
                parse_args(&args(&["eval", bad])),
                Ok(Command::EvalEnv { .. })
            ));
        }
        assert_eq!(
            env_eval_request("LANG", "en_US.UTF-8"),
            "env 4c414e47 656e5f55532e5554462d38"
        );
        assert_eq!(env_eval_request("EMPTY", ""), "env 454d505459 -");
    }

    #[test]
    fn parses_only_exact_pinned_eval_workspace_mode_template() {
        for (workspace, mode, expected) in [
            ("1", "dwindle", WorkspaceMode::Dwindle),
            ("2", "floating", WorkspaceMode::Floating),
            ("10", "scrolling", WorkspaceMode::Scrolling),
        ] {
            let template = workspace_mode_template(workspace, mode);
            let expected_workspace: u8 = workspace.parse().expect("workspace");
            assert_eq!(
                parse_eval_workspace_mode(&template),
                Some((expected_workspace, expected))
            );
            assert_eq!(
                parse_args(&args(&["eval", template.as_str()])),
                Ok(Command::WorkspaceMode {
                    workspace: expected_workspace,
                    mode: expected,
                })
            );
            assert_eq!(
                parse_args(&args(&["eval", format!("  {template}  ").as_str()])),
                Ok(Command::WorkspaceMode {
                    workspace: expected_workspace,
                    mode: expected,
                })
            );
        }
        let valid = workspace_mode_template("1", "floating");
        for bad in [
            "o.workspace_mode({ workspace = \"0\", mode = \"floating\" })".to_string(),
            workspace_mode_template("11", "floating"),
            workspace_mode_template("01", "floating"),
            workspace_mode_template("1", "tile"),
            workspace_mode_template("1", "FLOATING"),
            workspace_mode_template("a", "floating"),
            valid.replace(" = ", "="),
            valid.replace(", mode", ",  mode"),
            format!("{valid} extra"),
            format!("{valid}\n"),
            format!("\n{valid}"),
            valid.replace("mode = \"floating\"", "mode = \"floating\", extra = true"),
            valid.replace(" })", " }))"),
            "o.workspace_mode({ default = \"floating\" })".to_string(),
            "x".repeat(513),
        ] {
            assert!(
                parse_eval_workspace_mode(&bad).is_none(),
                "accepted {bad:?}"
            );
            assert!(
                !matches!(
                    parse_args(&args(&["eval", bad.as_str()])),
                    Ok(Command::WorkspaceMode { .. })
                ),
                "parse_args accepted invalid workspace template {bad:?}"
            );
        }
        assert_eq!(parse_eval_workspace_mode(&eval_template("2")), None);
        assert_eq!(
            parse_args(&args(&["eval", eval_template("2").as_str()])),
            Ok(Command::Dispatch(
                "hl.dsp.focus({ workspace = \"2\" })".to_string()
            ))
        );
    }

    #[test]
    fn parses_only_exact_pinned_eval_cursor_move_template() {
        let template =
            |x: &str, y: &str| format!("hl.dispatch(hl.dsp.cursor.move({{ x = {x}, y = {y} }}))");
        for (x, y, expected) in [
            ("0", "0", (0, 0)),
            ("160", "120", (160, 120)),
            ("8191", "8191", (8191, 8191)),
        ] {
            let text = template(x, y);
            assert_eq!(parse_eval_cursor_move(&text), Some(expected));
            assert_eq!(
                parse_args(&args(&["eval", text.as_str()])),
                Ok(Command::EvalCursorMove {
                    x: expected.0,
                    y: expected.1,
                })
            );
        }
        let padded = format!("  {}  ", template("10", "20"));
        assert_eq!(
            parse_args(&args(&["eval", padded.as_str()])),
            Ok(Command::EvalCursorMove { x: 10, y: 20 })
        );
        let valid = template("10", "20");
        for bad in [
            template("-1", "20"),
            template("10", "-1"),
            template("8192", "20"),
            template("10", "8192"),
            template("01", "20"),
            template("10", "020"),
            template("1.5", "20"),
            template("\"10\"", "20"),
            template("true", "20"),
            template("999999999999", "20"),
            template("+1", "20"),
            valid.replace(" = ", "="),
            valid.replace(", y", ",  y"),
            format!("{valid} extra"),
            format!("{valid}\n"),
            format!("\n{valid}"),
            valid.replace(" }))", " })))"),
            valid.replace("hl.dispatch(", "hl.eval("),
            "hl.dsp.cursor.move({ x = 10, y = 20 })".to_string(),
            format!("{valid}\nhl.config({{}})"),
            "hl.dispatch(hl.dsp.cursor.move({x=1,y=2}))".to_string(),
            "x".repeat(129),
        ] {
            assert!(parse_eval_cursor_move(&bad).is_none(), "accepted {bad:?}");
            assert!(
                !matches!(
                    parse_args(&args(&["eval", bad.as_str()])),
                    Ok(Command::EvalCursorMove { .. })
                ),
                "parse_args accepted invalid cursor template {bad:?}"
            );
        }
    }

    #[test]
    fn parses_bounded_general_eval_source_and_rejects_invalid() {
        let about =
            "hl.window_rule({ match = { class = \"org.omarchy.about\" }, size = { 320, 240 } })";
        let launch = "if omarchy_about_size_rule then omarchy_about_size_rule:set_enabled(false) end; omarchy_about_size_rule = nil; omarchy_about_size_rule = hl.window_rule({ match = { class = \"org.omarchy.about\" }, size = { 320, 240 } })";
        let remote = "omarchy_closed_capture_owners = omarchy_closed_capture_owners or {}; omarchy_closed_capture_owners[\"owner\"] = true; if omarchy_closed_capture_owners[\"owner\"] then hl.window_rule({ name = \"omarchy-remote-screen-share\", match = { class = \".*\" }, no_screen_share = false, enabled = true }); end";
        for source in [
            about,
            launch,
            remote,
            "hl.config({})",
            "hl.window_rule(\n  { match = { class = \"x\" } }\t)",
        ] {
            let expected = crate::hypr::valid_lua_eval_source(source).expect("source");
            assert_eq!(
                parse_args(&args(&["eval", source])),
                Ok(Command::EvalLua {
                    source: expected.to_string()
                })
            );
        }
        assert_eq!(
            parse_args(&args(&["eval", "  hl.window_rule({}) \n\t"])),
            Ok(Command::EvalLua {
                source: "hl.window_rule({})".to_string()
            })
        );
        let oversized = "a".repeat(2049);
        for bad in [
            "   \t\n".to_string(),
            "hl.config({})\r".to_string(),
            "hl.config({})\u{1}".to_string(),
            "hl.config({})\u{7f}".to_string(),
            "hl.config(\u{e9})".to_string(),
            oversized,
        ] {
            assert!(
                parse_args(&args(&["eval", bad.as_str()])).is_err(),
                "accepted invalid eval {bad:?}"
            );
        }
        for raw in [
            vec!["eval"],
            vec!["eval", about, "extra"],
            vec!["-j", "eval", about],
            vec!["eval", ""],
        ] {
            assert!(parse_args(&args(&raw)).is_err(), "accepted {raw:?}");
        }
    }

    #[test]
    fn parses_legacy_keyword_and_seterror_pinned_refusal_requests() {
        assert_eq!(
            parse_args(&args(&["seterror", "disable"])),
            Ok(Command::ForwardRequest("seterror disable".to_string()))
        );
        for (raw, request) in [
            (
                vec!["keyword", "misc:disable_autoreload", "true"],
                "keyword misc:disable_autoreload true",
            ),
            (
                vec!["keyword", "debug:suppress_errors", "true"],
                "keyword debug:suppress_errors true",
            ),
            (
                vec!["keyword", "cursor:invisible", "false"],
                "keyword cursor:invisible false",
            ),
            (
                vec!["-j", "keyword", "cursor:invisible", "false"],
                "keyword cursor:invisible false",
            ),
        ] {
            assert_eq!(
                parse_args(&args(&raw)),
                Ok(Command::ForwardRequest(request.to_string())),
                "legacy keyword form {raw:?}"
            );
        }
        for raw in [
            vec!["keyword"],
            vec!["keyword", "misc:disable_autoreload"],
            vec!["seterror"],
            vec!["seterror", "extra"],
            vec!["seterror", "disable", "extra"],
            vec!["-j", "seterror", "disable"],
        ] {
            assert!(
                parse_args(&args(&raw)).is_err(),
                "must reject malformed legacy form {raw:?}"
            );
        }
    }

    #[test]
    fn parses_switchxkblayout_forms_and_rejects_malformed_forms() {
        assert_eq!(
            parse_args(&args(&["switchxkblayout", "all", "0"])),
            Ok(Command::SwitchXkbLayout {
                device: None,
                index: 0,
            })
        );
        assert_eq!(
            parse_args(&args(&["switchxkblayout", "--", "pikes-seat0", "0"])),
            Ok(Command::SwitchXkbLayout {
                device: Some("pikes-seat0".to_string()),
                index: 0,
            })
        );
        assert_eq!(
            parse_args(&args(&["switchxkblayout", "pikes-seat0", "1"])),
            Ok(Command::SwitchXkbLayout {
                device: Some("pikes-seat0".to_string()),
                index: 1,
            })
        );
        assert_eq!(
            parse_args(&args(&["switchxkblayout", "--", "all", "99"])),
            Ok(Command::SwitchXkbLayout {
                device: None,
                index: 99,
            })
        );
        let long = "a".repeat(65);
        for raw in [
            vec!["-j", "switchxkblayout", "all", "0"],
            vec!["switchxkblayout"],
            vec!["switchxkblayout", "all"],
            vec!["switchxkblayout", "all", "0", "extra"],
            vec!["switchxkblayout", "--", "--", "all", "0"],
            vec!["switchxkblayout", "--", "all"],
            vec!["switchxkblayout", "all", "100"],
            vec!["switchxkblayout", "all", "01"],
            vec!["switchxkblayout", "all", "-1"],
            vec!["switchxkblayout", "all", "1a"],
            vec!["switchxkblayout", "all", ""],
            vec!["switchxkblayout", "--", "bad/name", "0"],
            vec!["switchxkblayout", "--", "..", "0"],
            vec!["switchxkblayout", "--", long.as_str(), "0"],
            vec!["switchxkblayout", "all", "0", "--"],
        ] {
            assert!(
                parse_args(&args(&raw)).is_err(),
                "must reject malformed switchxkblayout {raw:?}"
            );
        }
    }

    #[test]
    fn rejects_unsupported_commands_and_flags() {
        for raw in [
            vec!["hyprsunset", "temperature"],
            vec!["hyprsunset", "temperature", "4000"],
            vec!["hyprsunset", "identity"],
            vec!["activeworkspace"],
            vec!["-j", "activewindow", "extra"],
            vec!["-j", "activeworkspace", "extra"],
            vec!["-j", "cursorpos", "extra"],
            vec!["cursorpos", "extra"],
            vec!["cursorpos", "-j", "-j"],
            vec!["-j", "getoption", "general:gaps_in"],
            vec!["-j", "getoption", "input:kb_options"],
            vec!["-j", "switchxkblayout", "all", "0"],
            vec!["reload", "extra"],
            vec!["-j", "reload"],
            vec!["configerrors", "extra"],
            vec!["-j", "configerrors"],
            vec!["getoption", "decoration:rounding"],
            vec!["--batch", "getoption decoration:rounding"],
            vec!["-j", "dispatch", "hl.dsp.focus({ workspace = \"2\" })"],
            vec!["-j", "-j", "monitors"],
            vec!["-i", "other", "-j", "monitors"],
            vec!["--instance", "0", "-j", "monitors"],
            vec!["--help"],
        ] {
            assert!(
                parse_args(&args(&raw)).is_err(),
                "must reject unsupported invocation {raw:?}"
            );
        }
        assert_eq!(
            parse_args(&args(&["-j", "-j", "monitors"])),
            Err(ShmError::InvalidFlag)
        );
    }

    #[test]
    fn rejects_malformed_batch_and_option_names() {
        for spec in [
            "",
            "getoption decoration:rounding ;",
            "; getoption decoration:rounding",
            "getoption decoration:rounding ;; getoption general:gaps_out",
            "getoption decoration:rounding ; binds",
            "j/getoption input:kb_layout ; devices",
            "getoption",
            "getoption decoration:rounding extra",
            "getoption general:gaps_in",
        ] {
            assert!(
                parse_args(&args(&["-j", "--batch", spec])).is_err(),
                "must reject malformed batch {spec:?}"
            );
        }
        let many = (0..=MAX_BATCH_OPTIONS)
            .map(|_| "getoption decoration:rounding")
            .collect::<Vec<_>>()
            .join(" ; ");
        assert_eq!(
            parse_args(&args(&["-j", "--batch", many.as_str()])),
            Err(ShmError::BatchTooLarge)
        );
        assert_eq!(
            parse_args(&args(&["-j", "getoption", "decoration:rounding", "extra"])),
            Err(ShmError::Usage)
        );
    }

    #[test]
    fn parses_bounded_dispatch_batch_without_json_and_rejects_all_else() {
        let spec = "dispatch hl.dsp.window.float({ window = \"address:0x1a\", action = \"toggle\" }) ; dispatch hl.dsp.window.resize({ window = \"address:0x1a\", x = 1300, y = 900 }) ; dispatch hl.dsp.window.center({ window = \"address:0x1a\" })";
        let parsed = parse_args(&args(&["--batch", spec])).expect("dispatch batch parse");
        assert_eq!(
            parsed,
            Command::BatchDispatch(vec![
                "hl.dsp.window.float({ window = \"address:0x1a\", action = \"toggle\" })"
                    .to_string(),
                "hl.dsp.window.resize({ window = \"address:0x1a\", x = 1300, y = 900 })"
                    .to_string(),
                "hl.dsp.window.center({ window = \"address:0x1a\" })".to_string(),
            ])
        );
        for raw in [
            vec!["--batch"],
            vec!["--batch", ""],
            vec!["--batch", "dispatch "],
            vec!["--batch", "dispatch hl.dsp.focus({ workspace = \"1\" }) ;"],
            vec!["--batch", "getoption decoration:rounding"],
            vec![
                "-j",
                "--batch",
                "dispatch hl.dsp.focus({ workspace = \"1\" })",
            ],
            vec![
                "--batch",
                "dispatch hl.dsp.focus({ workspace = \"1\" }) ; getoption decoration:rounding",
            ],
        ] {
            assert!(
                parse_args(&args(&raw)).is_err(),
                "must reject dispatch batch {raw:?}"
            );
        }
        let bounded = (0..MAX_BATCH_DISPATCH)
            .map(|_| "dispatch hl.dsp.focus({ workspace = \"1\" })")
            .collect::<Vec<_>>()
            .join(" ; ");
        assert!(matches!(
            parse_args(&args(&["--batch", bounded.as_str()])),
            Ok(Command::BatchDispatch(chunks)) if chunks.len() == MAX_BATCH_DISPATCH
        ));
        let over_bound = (0..=MAX_BATCH_DISPATCH)
            .map(|_| "dispatch hl.dsp.focus({ workspace = \"1\" })")
            .collect::<Vec<_>>()
            .join(" ; ");
        assert_eq!(
            parse_args(&args(&["--batch", over_bound.as_str()])),
            Err(ShmError::BatchTooLarge)
        );
    }

    #[test]
    fn parses_closed_mixed_query_batch_and_rejects_all_else() {
        let pinned = "j/getoption input:kb_layout ; j/getoption input:kb_variant ; devices ; binds";
        assert_eq!(
            parse_args(&args(&["--batch", pinned])),
            Ok(Command::BatchMixed(vec![
                Command::GetOption(OptionName::InputKbLayout),
                Command::GetOption(OptionName::InputKbVariant),
                Command::DevicesPlain,
                Command::Binds { json: false },
            ]))
        );
        assert_eq!(
            parse_args(&args(&[
                "--batch",
                "j/getoption misc.disable_autoreload ; dispatch hl.dsp.focus({ workspace = \"2\" })"
            ])),
            Ok(Command::BatchMixed(vec![
                Command::GetOption(OptionName::MiscDisableAutoreload),
                Command::Dispatch("hl.dsp.focus({ workspace = \"2\" })".to_string()),
            ]))
        );
        let bounded = (0..MAX_BATCH_DISPATCH)
            .map(|_| "devices")
            .collect::<Vec<_>>()
            .join(" ; ");
        assert!(matches!(
            parse_args(&args(&["--batch", bounded.as_str()])),
            Ok(Command::BatchMixed(chunks)) if chunks.len() == MAX_BATCH_DISPATCH
        ));
        let over_bound = (0..=MAX_BATCH_DISPATCH)
            .map(|_| "devices")
            .collect::<Vec<_>>()
            .join(" ; ");
        assert_eq!(
            parse_args(&args(&["--batch", over_bound.as_str()])),
            Err(ShmError::BatchTooLarge)
        );
        for spec in [
            "j/getoption",
            "j/getoption input:kb_options",
            "j/getoption input:kb_layout extra",
            "getoption decoration:rounding",
            "j/status",
            "j/devices",
            "devices extra",
            "binds extra",
            "devices ;",
            "; binds",
            "devices ;; binds",
            "dispatch hl.dsp.focus({ workspace = \"1\" }) ; j/getoption input:kb_options",
        ] {
            assert!(
                parse_args(&args(&["--batch", spec])).is_err(),
                "must reject mixed batch {spec:?}"
            );
        }
    }

    #[test]
    fn rejects_control_characters_and_oversized_arguments() {
        let control_cases: Vec<Vec<String>> = vec![
            args(&["-j", "monitors\n"]),
            args(&["-j", "monitors\r"]),
            args(&["-j", "monitors\0"]),
            args(&["-j", "getoption", "decoration:rounding\t"]),
            args(&["-j", "devices\u{7f}"]),
            vec!["dispatch\n".to_string(), "x".to_string()],
        ];
        for raw in control_cases {
            assert!(
                parse_args(&raw).is_err(),
                "must reject control character invocation {raw:?}"
            );
        }
        let long = "a".repeat(MAX_ARG_BYTES + 1);
        let long_args = vec![long];
        assert_eq!(parse_args(&long_args), Err(ShmError::ArgTooLong));
        let over_total: Vec<String> = vec!["a".repeat(MAX_ARG_BYTES); 3];
        assert_eq!(parse_args(&over_total), Err(ShmError::TotalTooLong));
        let many: Vec<String> = (0..=MAX_ARGS).map(|_| "x".to_string()).collect();
        assert_eq!(parse_args(&many), Err(ShmError::TooManyArgs));
        assert_eq!(parse_args(&args(&[])), Err(ShmError::Empty));
        assert_eq!(parse_args(&args(&[""])), Err(ShmError::Empty));
        assert_eq!(
            parse_args(&args(&["-j", "monit\u{00e9}rs"])),
            Err(ShmError::InvalidChar)
        );
    }

    #[test]
    fn json_values_and_devices_shape_are_exact_and_stable() {
        let devices = devices_json(Some("us"), Some(""));
        assert_eq!(devices, devices_json(Some("us"), Some("")));
        assert_eq!(
            devices,
            "{\"pikesSynthetic\":true,\"mice\":[],\"keyboards\":[{\"address\":\"0x0000000000000001\",\"name\":\"pikes-seat0\",\"rules\":\"\",\"model\":\"\",\"layout\":\"us\",\"variant\":\"\",\"options\":\"\",\"active_keymap\":\"English (US)\",\"active_layout_index\":0,\"active_layout_name\":\"us\",\"caps_lock\":false,\"num_lock\":false,\"main\":true}],\"tablets\":[],\"touch\":[],\"switches\":[]}"
        );
        let german = devices_json(Some("de"), Some("nodeadkeys"));
        assert!(german.contains("\"layout\":\"de\""));
        assert!(german.contains("\"variant\":\"nodeadkeys\""));
        assert!(german.contains("\"active_keymap\":\"German (nodeadkeys)\""));
        let unknown = devices_json(None, None);
        assert!(unknown.contains("\"layout\":\"\""));
        assert!(unknown.contains("\"active_keymap\":\"\""));
        assert!(!unknown.contains("English (US)"));
        assert!(devices.contains("\"mice\":[]"));
        assert!(devices.contains("\"tablets\":[]"));
        assert!(devices.contains("\"touch\":[]"));
        assert!(devices.contains("\"switches\":[]"));
        for (option, canonical) in [
            (OptionName::GeneralLayout, "general:layout"),
            (OptionName::InputKbLayout, "input:kb_layout"),
            (OptionName::InputKbVariant, "input:kb_variant"),
            (OptionName::MiscDisableAutoreload, "misc:disable_autoreload"),
            (OptionName::DebugSuppressErrors, "debug:suppress_errors"),
            (OptionName::DecorationBlurEnabled, "decoration:blur:enabled"),
            (
                OptionName::DecorationShadowEnabled,
                "decoration:shadow:enabled",
            ),
        ] {
            assert_eq!(option.canonical(), canonical);
        }
        assert_eq!(Query::Layers.socket_request(), "j/layers");
        assert_eq!(Query::Instances.socket_request(), "j/instances");
    }

    #[test]
    fn cursorpos_response_validation_is_strict() {
        assert!(cursorpos_response_ok("{\"x\":-12,\"y\":84}", true));
        assert!(!cursorpos_response_ok("[]", true));
        assert!(!cursorpos_response_ok("unknown request", true));
        assert!(cursorpos_response_ok("-12, 84", false));
        assert!(cursorpos_response_ok("0, 0", false));
        for bad in [
            "",
            "12,84",
            "12, 84x",
            "+1, 2",
            "1, -2, 3",
            "123456, 1",
            "1, 2\n",
            "1,  2",
            "{\"x\":1,\"y\":2}",
        ] {
            assert!(
                !cursorpos_response_ok(bad, false),
                "must reject plain cursorpos response {bad:?}"
            );
        }
    }

    #[test]
    fn opacity_prop_response_validation_is_strict() {
        for good in ["1", "0", "0.985", "0.96", "0.75", "0.5", "0.001"] {
            assert!(opacity_prop_response_ok(good), "rejected {good:?}");
        }
        for bad in [
            "",
            "1.0",
            "0.9850",
            "0.",
            "0.1234",
            ".5",
            "2",
            "-0.5",
            "unsupported request",
            "0.96\n",
        ] {
            assert!(!opacity_prop_response_ok(bad), "accepted {bad:?}");
        }
    }

    #[test]
    fn json_escaping_and_bounded_text_sanitize() {
        assert_eq!(json_string("plain"), "\"plain\"");
        assert_eq!(
            json_string("a\"b\\c\n\r\t\u{1}"),
            "\"a\\\"b\\\\c\\n\\r\\t\\u0001\""
        );
        assert_eq!(bounded_text("ok\nnext\u{1}", MAX_ERROR_BYTES), "ok next ");
        let long = "x".repeat(MAX_ERROR_BYTES + 20);
        assert_eq!(bounded_text(&long, MAX_ERROR_BYTES).len(), MAX_ERROR_BYTES);
        assert_eq!(bounded_text("abc", 2), "ab");
        assert_eq!(bounded_text("a\u{00e9}", 2), "a");
    }
}
