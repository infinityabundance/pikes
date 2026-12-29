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
//! * `cursorpos [-j]` forwarding `cursorpos`/`j/cursorpos` (optional flag
//!   before or after, exactly one command word) and validating the exact
//!   bounded plain `"x, y"` or JSON object response before printing it.
//! * `dispatch <expr>` forwarded as `dispatch <expr>` to the existing closed
//!   dispatch mapping and authority lock/validation semantics.
//! * `-j getoption NAME` for the closed Pikes policy option set below.
//! * `-j --batch "getoption A ; getoption B ; ..."` for semicolon-separated
//!   `getoption NAME` commands only (blank-line separated JSON chunks).
//! * `--batch "dispatch EXPR ; dispatch EXPR ..."` for up to 16 bounded
//!   semicolon-separated closed dispatch requests (one `ok`/error line per
//!   command, matching the stock window-pop script's batch contract).
//! * `-j devices` synthetic single fixed static-US keyboard seat (stub-backed;
//!   Pikes has no physical devices or layout switching).
//! * `eval <template>` accepts only the exact normalized pinned
//!   `omarchy-hyprland-window-minimize` focus-without-warp Lua template with
//!   one digits-only workspace id, translated to the existing closed
//!   `hl.dsp.focus({ workspace = "N" })` dispatch (Pikes never warps the
//!   pointer, so `cursor.no_warps` semantics hold inherently). No Lua is
//!   evaluated in the shim, adapter or authority.
//! * `hyprctl hyprsunset ...`, `keyword`, `reload`, all other `eval` strings,
//!   `binds`, `instances`, `switchxkblayout`, plain `activeworkspace`/
//!   `activewindow`, `layers`, `monitors all`, arbitrary option names and
//!   malformed/oversized arguments are rejected explicitly (nonzero exit,
//!   bounded stderr, no stdout, no fabricated success).
//!
//! Arguments are bounded in count/length/total bytes and restricted to
//! printable ASCII without control characters. Output JSON bytes are stable.

use std::fmt::Write as _;

pub const MAX_ARGS: usize = 16;
pub const MAX_ARG_BYTES: usize = 2048;
pub const MAX_TOTAL_ARG_BYTES: usize = 4096;
pub const MAX_BATCH_OPTIONS: usize = 8;
pub const MAX_BATCH_DISPATCH: usize = 16;
pub const MAX_RESPONSE_BYTES: usize = 64 * 1024;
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

impl OptionName {
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "decoration:rounding" => Some(OptionName::DecorationRounding),
            "general:gaps_out" => Some(OptionName::GeneralGapsOut),
            "animations:enabled" => Some(OptionName::AnimationsEnabled),
            "input:kb_layout" => Some(OptionName::InputKbLayout),
            "input:kb_variant" => Some(OptionName::InputKbVariant),
            "general:layout" => Some(OptionName::GeneralLayout),
            "misc:disable_autoreload" | "misc.disable_autoreload" => {
                Some(OptionName::MiscDisableAutoreload)
            }
            "debug:suppress_errors" | "debug.suppress_errors" => {
                Some(OptionName::DebugSuppressErrors)
            }
            "decoration:blur:enabled" | "decoration.blur.enabled" => {
                Some(OptionName::DecorationBlurEnabled)
            }
            "decoration:shadow:enabled" | "decoration.shadow.enabled" => {
                Some(OptionName::DecorationShadowEnabled)
            }
            _ => None,
        }
    }

    pub fn json(self) -> &'static str {
        match self {
            OptionName::DecorationRounding => "{\"option\":\"decoration:rounding\",\"int\":0}",
            OptionName::GeneralGapsOut => {
                "{\"option\":\"general:gaps_out\",\"int\":0,\"css\":\"0 0 0 0\"}"
            }
            OptionName::AnimationsEnabled => {
                "{\"option\":\"animations:enabled\",\"int\":0,\"bool\":false}"
            }
            OptionName::InputKbLayout => {
                "{\"option\":\"input:kb_layout\",\"int\":0,\"str\":\"us\"}"
            }
            OptionName::InputKbVariant => {
                "{\"option\":\"input:kb_variant\",\"int\":0,\"str\":\"\"}"
            }
            OptionName::GeneralLayout => {
                "{\"option\":\"general:layout\",\"int\":0,\"str\":\"dwindle\"}"
            }
            OptionName::MiscDisableAutoreload => {
                "{\"option\":\"misc:disable_autoreload\",\"int\":0,\"bool\":false}"
            }
            OptionName::DebugSuppressErrors => {
                "{\"option\":\"debug:suppress_errors\",\"int\":0,\"bool\":false}"
            }
            OptionName::DecorationBlurEnabled => {
                "{\"option\":\"decoration:blur:enabled\",\"int\":0,\"bool\":false}"
            }
            OptionName::DecorationShadowEnabled => {
                "{\"option\":\"decoration:shadow:enabled\",\"int\":0,\"bool\":false}"
            }
        }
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PropName {
    Opacity,
    OpacityInactive,
}

impl PropName {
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

fn valid_window_ref_token(value: &str) -> bool {
    if value.len() > 80 {
        return false;
    }
    let Some(raw) = value.strip_prefix("address:") else {
        return false;
    };
    let hex = raw
        .strip_prefix("0x")
        .or_else(|| raw.strip_prefix("0X"))
        .unwrap_or(raw);
    !hex.is_empty() && hex.len() <= 16 && hex.bytes().all(|byte| byte.is_ascii_hexdigit())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    Query(Query),
    CursorPos { json: bool },
    Dispatch(String),
    GetOption(OptionName),
    Batch(Vec<OptionName>),
    BatchDispatch(Vec<String>),
    GetProp { window: String, prop: PropName },
    Devices,
    PluginList,
    Reload,
    ConfigErrors,
}

fn parse_batch(spec: &str) -> Result<Vec<OptionName>, ShmError> {
    let mut options = Vec::new();
    for raw in spec.split(';') {
        let chunk = raw.trim_matches(' ');
        if chunk.is_empty() {
            return Err(ShmError::InvalidBatch);
        }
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

fn parse_batch_dispatch(spec: &str) -> Result<Vec<String>, ShmError> {
    let mut expressions = Vec::new();
    for raw in spec.split(';') {
        let chunk = raw.trim_matches(' ');
        if chunk.is_empty() {
            return Err(ShmError::InvalidBatch);
        }
        let expression = chunk
            .strip_prefix("dispatch ")
            .ok_or(ShmError::InvalidBatch)?
            .trim_matches(' ');
        if expression.is_empty() {
            return Err(ShmError::InvalidBatch);
        }
        if expression.len() > MAX_ARG_BYTES {
            return Err(ShmError::ArgTooLong);
        }
        if expressions.len() >= MAX_BATCH_DISPATCH {
            return Err(ShmError::BatchTooLarge);
        }
        expressions.push(expression.to_string());
    }
    if expressions.is_empty() {
        return Err(ShmError::InvalidBatch);
    }
    Ok(expressions)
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
        let allow_lf = eval_template && index == 1;
        if !arg
            .bytes()
            .all(|byte| (0x20..=0x7e).contains(&byte) || (allow_lf && byte == b'\n'))
        {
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
        "monitors" | "clients" | "workspaces" | "status" | "activewindow" | "activeworkspace"
        | "layers" | "instances" => {
            if !json {
                return Err(ShmError::MissingJson);
            }
            if words.len() != 1 {
                return Err(ShmError::Usage);
            }
            let query = match command {
                "monitors" => Query::Monitors,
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
            if !json {
                return Err(ShmError::MissingJson);
            }
            if words.len() != 2 || words[1] != "list" {
                return Err(ShmError::Unsupported);
            }
            Ok(Command::PluginList)
        }
        "cursorpos" if words.len() == 1 => Ok(Command::CursorPos { json }),
        "cursorpos" => Err(ShmError::Usage),
        "getoption" => {
            if !json {
                return Err(ShmError::MissingJson);
            }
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
                Ok(Command::BatchDispatch(parse_batch_dispatch(words[1])?))
            }
        }
        "getprop" => {
            if json {
                return Err(ShmError::UnexpectedJson);
            }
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
        "devices" => {
            if !json {
                return Err(ShmError::MissingJson);
            }
            if words.len() != 1 {
                return Err(ShmError::Usage);
            }
            Ok(Command::Devices)
        }
        "reload" => {
            if json {
                return Err(ShmError::UnexpectedJson);
            }
            if words.len() != 1 {
                return Err(ShmError::Usage);
            }
            Ok(Command::Reload)
        }
        "configerrors" => {
            if json {
                return Err(ShmError::UnexpectedJson);
            }
            if words.len() != 1 {
                return Err(ShmError::Usage);
            }
            Ok(Command::ConfigErrors)
        }
        "dispatch" => {
            if json {
                return Err(ShmError::UnexpectedJson);
            }
            if words.len() != 2 {
                return Err(ShmError::Usage);
            }
            Ok(Command::Dispatch(words[1].to_string()))
        }
        "eval" => {
            if json {
                return Err(ShmError::UnexpectedJson);
            }
            if words.len() != 2 {
                return Err(ShmError::Usage);
            }
            let workspace = parse_eval_focus_workspace(words[1]).ok_or(ShmError::Unsupported)?;
            Ok(Command::Dispatch(format!(
                "hl.dsp.focus({{ workspace = \"{workspace}\" }})"
            )))
        }
        _ => Err(ShmError::Unsupported),
    }
}

fn valid_instance_name(name: &str) -> bool {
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
            if !valid_instance_name(name) {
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
pub fn batch_json(options: &[OptionName]) -> String {
    let mut out = String::new();
    for (index, option) in options.iter().enumerate() {
        if index > 0 {
            out.push_str("\n\n");
        }
        out.push_str(option.json());
    }
    out
}

pub fn json_string(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Deterministic synthetic `-j devices` JSON. Pikes has one fixed static US
/// keymap seat and no physical input devices or layout switching; the
/// `pikesSynthetic` marker and `pikes-seat0` name are explicit stub labels.
pub fn devices_json() -> String {
    format!(
        "{{\"pikesSynthetic\":true,\"mice\":[],\"keyboards\":[{{\"address\":\"0x0000000000000001\",\"name\":{},\"rules\":\"\",\"model\":\"\",\"layout\":{},\"variant\":{},\"options\":{},\"active_keymap\":{},\"active_layout_index\":0,\"active_layout_name\":{},\"caps_lock\":false,\"num_lock\":false,\"main\":true}}],\"tablets\":[],\"touch\":[],\"switches\":[]}}",
        json_string("pikes-seat0"),
        json_string("us"),
        json_string(""),
        json_string(""),
        json_string("English (US)"),
        json_string("us")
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
    let mut out = String::new();
    for ch in value.chars() {
        let mapped = if ch.is_control() { ' ' } else { ch };
        let mut buf = [0u8; 4];
        let encoded = mapped.encode_utf8(&mut buf);
        if out.len().saturating_add(encoded.len()) > max {
            break;
        }
        out.push(mapped);
    }
    out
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
            parse_args(&args(&["monitors", "-j"])),
            Ok(Command::Query(Query::Monitors))
        );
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
        let output = format!("{}\n", batch_json(&options));
        let chunks: Vec<&str> = output.trim().split("\n\n").collect();
        assert_eq!(chunks.len(), 3);
        assert_eq!(chunks[0], "{\"option\":\"decoration:rounding\",\"int\":0}");
        assert_eq!(
            chunks[1],
            "{\"option\":\"general:gaps_out\",\"int\":0,\"css\":\"0 0 0 0\"}"
        );
        assert_eq!(
            chunks[2],
            "{\"option\":\"animations:enabled\",\"int\":0,\"bool\":false}"
        );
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
                parse_args(&args(&["eval", bad.as_str()])).is_err(),
                "parse_args accepted invalid eval {bad:?}"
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

    #[test]
    fn rejects_unsupported_commands_and_flags() {
        for raw in [
            vec!["hyprsunset", "temperature"],
            vec!["hyprsunset", "temperature", "4000"],
            vec!["hyprsunset", "identity"],
            vec!["-j", "binds"],
            vec!["activeworkspace"],
            vec!["activewindow"],
            vec!["-j", "activewindow", "extra"],
            vec!["-j", "activeworkspace", "extra"],
            vec!["-j", "cursorpos", "extra"],
            vec!["cursorpos", "extra"],
            vec!["cursorpos", "-j", "-j"],
            vec!["-j", "monitors", "all"],
            vec!["-j", "getoption", "general:gaps_in"],
            vec!["-j", "getoption", "input:kb_options"],
            vec!["-j", "switchxkblayout", "all", "0"],
            vec!["keyword", "cursor:invisible", "false"],
            vec!["reload", "extra"],
            vec!["-j", "reload"],
            vec!["configerrors", "extra"],
            vec!["-j", "configerrors"],
            vec!["eval", "hl.config({})"],
            vec!["monitors"],
            vec!["getoption", "decoration:rounding"],
            vec!["devices"],
            vec!["--batch", "getoption decoration:rounding"],
            vec!["-j", "dispatch", "hl.dsp.focus({ workspace = \"2\" })"],
            vec!["dispatch", "hl.dsp.focus({ workspace = \"2\" })", "extra"],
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
        let many = (0..=MAX_BATCH_DISPATCH)
            .map(|_| "dispatch hl.dsp.focus({ workspace = \"1\" })")
            .collect::<Vec<_>>()
            .join(" ; ");
        assert_eq!(
            parse_args(&args(&["--batch", many.as_str()])),
            Err(ShmError::BatchTooLarge)
        );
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
        let devices = devices_json();
        assert_eq!(devices, devices_json());
        assert_eq!(
            devices,
            "{\"pikesSynthetic\":true,\"mice\":[],\"keyboards\":[{\"address\":\"0x0000000000000001\",\"name\":\"pikes-seat0\",\"rules\":\"\",\"model\":\"\",\"layout\":\"us\",\"variant\":\"\",\"options\":\"\",\"active_keymap\":\"English (US)\",\"active_layout_index\":0,\"active_layout_name\":\"us\",\"caps_lock\":false,\"num_lock\":false,\"main\":true}],\"tablets\":[],\"touch\":[],\"switches\":[]}"
        );
        assert!(devices.contains("\"mice\":[]"));
        assert!(devices.contains("\"tablets\":[]"));
        assert!(devices.contains("\"touch\":[]"));
        assert!(devices.contains("\"switches\":[]"));
        assert_eq!(
            OptionName::GeneralLayout.json(),
            "{\"option\":\"general:layout\",\"int\":0,\"str\":\"dwindle\"}"
        );
        assert_eq!(
            OptionName::InputKbLayout.json(),
            "{\"option\":\"input:kb_layout\",\"int\":0,\"str\":\"us\"}"
        );
        assert_eq!(
            OptionName::InputKbVariant.json(),
            "{\"option\":\"input:kb_variant\",\"int\":0,\"str\":\"\"}"
        );
        assert_eq!(
            OptionName::MiscDisableAutoreload.json(),
            "{\"option\":\"misc:disable_autoreload\",\"int\":0,\"bool\":false}"
        );
        assert_eq!(
            OptionName::DebugSuppressErrors.json(),
            "{\"option\":\"debug:suppress_errors\",\"int\":0,\"bool\":false}"
        );
        assert_eq!(
            OptionName::DecorationBlurEnabled.json(),
            "{\"option\":\"decoration:blur:enabled\",\"int\":0,\"bool\":false}"
        );
        assert_eq!(
            OptionName::DecorationShadowEnabled.json(),
            "{\"option\":\"decoration:shadow:enabled\",\"int\":0,\"bool\":false}"
        );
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
