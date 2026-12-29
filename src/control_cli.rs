//! CLI front-end for the canonical control protocol.
//!
//! The CLI parses closed action/flag input into the same typed
//! `core::control::ControlCommand` used by the authority, sends the canonical
//! request JSON over the private `ctl.sock`, validates the canonical response
//! envelope, and prints either the exact canonical JSON (`--json`) or a concise
//! human summary. It never reshapes protocol fields for `--json`.

use std::fs::OpenOptions;
use std::io::{Read, Write};
use std::os::fd::OwnedFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use pikes::core::control::{
    parse_action_json, parse_surface_ref, validate_response_envelope, ControlAction,
    ControlCommand, ControlErrorCode, InputAction, InputAxis, InspectTarget, JsonValue, SurfaceRef,
    MAX_CONTROL_REQUEST_BYTES, MAX_INPUT_MODIFIERS,
};
use pikes::core::control_presentation::render_capabilities;
use pikes::core::input::{MAX_AXIS_VALUE, MAX_BUTTON_CODE, MAX_KEYCODE};
use pikes::core::wm::Direction;
use pikes::core::MAX_SURFACE_DIM;
use pikes::ctl;

pub struct CliOutput {
    pub text: String,
    pub exit_code: u8,
}

struct Flags {
    runtime_dir: Option<PathBuf>,
    json: bool,
    explain: bool,
    since: Option<u64>,
    if_layout_gen: Option<u64>,
    if_hierarchy_gen: Option<u64>,
    session: Option<String>,
    workspace: Option<u64>,
    direction: Option<Direction>,
    follow: Option<bool>,
    action_json: Option<String>,
    window: Option<u64>,
    output: Option<PathBuf>,
    button: Option<String>,
    modifiers: Option<u32>,
    positionals: Vec<String>,
}

fn parse_u64_arg(flag: &str, value: &str) -> Result<u64, String> {
    value
        .parse::<u64>()
        .map_err(|_| format!("invalid {flag}: expected unsigned integer"))
}

fn parse_session_arg(value: &str) -> Result<String, String> {
    if value.is_empty() || value.len() > 64 || !value.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return Err("invalid --session: expected 1..=64 alphanumeric bytes".to_string());
    }
    Ok(value.to_string())
}

fn take_value(args: &[String], i: &mut usize, name: &str) -> Result<String, String> {
    *i += 1;
    args.get(*i)
        .cloned()
        .ok_or_else(|| format!("missing value for {name}"))
}

#[allow(clippy::too_many_arguments)]
fn parse_flags(
    args: &[String],
    allow_explain: bool,
    allow_since: bool,
    allow_expected: bool,
    allow_to_workspace: bool,
    allow_action_json: bool,
    allow_capture: bool,
    allow_input: bool,
) -> Result<Flags, String> {
    let mut flags = Flags {
        runtime_dir: None,
        json: false,
        explain: false,
        since: None,
        if_layout_gen: None,
        if_hierarchy_gen: None,
        session: None,
        workspace: None,
        direction: None,
        follow: None,
        action_json: None,
        window: None,
        output: None,
        button: None,
        modifiers: None,
        positionals: Vec::new(),
    };
    let mut i = 0usize;
    while i < args.len() {
        let arg = args[i].as_str();
        match arg {
            "--runtime-dir" => {
                flags.runtime_dir = Some(PathBuf::from(take_value(args, &mut i, "--runtime-dir")?));
            }
            "--json" => flags.json = true,
            "--explain" if allow_explain => flags.explain = true,
            "--since" if allow_since => {
                let value = take_value(args, &mut i, "--since")?;
                flags.since = Some(parse_u64_arg("--since", &value)?);
            }
            "--if-layout-gen" | "--if-geometry-gen" | "--expected-layout-generation"
                if allow_expected =>
            {
                let value = take_value(args, &mut i, arg)?;
                flags.if_layout_gen = Some(parse_u64_arg(arg, &value)?);
            }
            "--if-hierarchy-gen" if allow_capture || allow_input => {
                let value = take_value(args, &mut i, "--if-hierarchy-gen")?;
                flags.if_hierarchy_gen = Some(parse_u64_arg("--if-hierarchy-gen", &value)?);
            }
            "--session" if allow_expected => {
                let value = take_value(args, &mut i, "--session")?;
                flags.session = Some(parse_session_arg(&value)?);
            }
            "--workspace" | "--to-workspace" | "--target-workspace" if allow_to_workspace => {
                let flag = arg;
                let value = take_value(args, &mut i, flag)?;
                flags.workspace = Some(parse_u64_arg(flag, &value)?);
            }
            "--direction" if allow_to_workspace => {
                let value = take_value(args, &mut i, "--direction")?;
                flags.direction = Some(Direction::from_label(&value).ok_or_else(|| {
                    "invalid --direction: expected left|right|up|down".to_string()
                })?);
            }
            "--follow" if allow_to_workspace => flags.follow = Some(true),
            "--no-follow" if allow_to_workspace => flags.follow = Some(false),
            "--action-json" if allow_action_json => {
                flags.action_json = Some(take_value(args, &mut i, "--action-json")?);
            }
            "--window" if allow_capture || allow_input => {
                let value = take_value(args, &mut i, "--window")?;
                flags.window = Some(parse_u64_arg("--window", &value)?);
            }
            "--output" if allow_capture => {
                flags.output = Some(PathBuf::from(take_value(args, &mut i, "--output")?));
            }
            "--button" if allow_input => {
                flags.button = Some(take_value(args, &mut i, "--button")?);
            }
            "--modifiers" if allow_input => {
                let value = take_value(args, &mut i, "--modifiers")?;
                let mask = value
                    .parse::<u32>()
                    .map_err(|_| "invalid --modifiers: expected unsigned integer".to_string())?;
                if mask > MAX_INPUT_MODIFIERS {
                    return Err("invalid --modifiers: exceeds bounded mask".to_string());
                }
                flags.modifiers = Some(mask);
            }
            other if other.starts_with("--") => {
                return Err(format!("unknown argument: {other}"));
            }
            _ => flags.positionals.push(arg.to_string()),
        }
        i += 1;
    }
    Ok(flags)
}

fn parse_action_spec(flags: &Flags) -> Result<ControlAction, String> {
    if let Some(json) = flags.action_json.as_deref() {
        if !flags.positionals.is_empty() {
            return Err("--action-json cannot be combined with action arguments".to_string());
        }
        return parse_action_json(json).map_err(|code| code.code().to_string());
    }
    let Some(first) = flags.positionals.first() else {
        return Err(
            "action required (move WINDOW_ID --workspace N, ACTION_JSON or --action-json JSON)"
                .to_string(),
        );
    };
    if first.starts_with('{') {
        if flags.positionals.len() != 1 {
            return Err("action JSON must be one argument".to_string());
        }
        return parse_action_json(first).map_err(|code| code.code().to_string());
    }
    let window_id = || -> Result<u64, String> {
        if flags.positionals.len() != 2 {
            return Err("action requires a stable WINDOW_ID positional".to_string());
        }
        parse_u64_arg("WINDOW_ID", &flags.positionals[1])
    };
    let direction = || -> Result<Direction, String> {
        flags
            .direction
            .ok_or_else(|| "--direction left|right|up|down required".to_string())
    };
    let action = match first.as_str() {
        "move" | "layout.move_window" => Ok(ControlAction::MoveWindow {
            window_id: window_id()?,
            target_workspace: flags
                .workspace
                .ok_or_else(|| "--workspace N required for move".to_string())?,
            follow: flags.follow.unwrap_or(false),
        }),
        "swap" | "layout.swap_window" => Ok(ControlAction::SwapWindow {
            window_id: window_id()?,
            direction: direction()?,
        }),
        "focus" | "focus.window" => Ok(ControlAction::FocusWindow {
            window_id: window_id()?,
        }),
        "focus-direction" | "focus.direction" => Ok(ControlAction::FocusDirection {
            window_id: window_id()?,
            direction: direction()?,
        }),
        "workspace" | "workspace.switch" => {
            let target = match flags.workspace {
                Some(target) => target,
                None => {
                    let value = flags
                        .positionals
                        .get(1)
                        .ok_or_else(|| "workspace N required".to_string())?;
                    parse_u64_arg("N", value)?
                }
            };
            Ok(ControlAction::SwitchWorkspace {
                target_workspace: target,
            })
        }
        "float" | "window.toggle_float" => Ok(ControlAction::ToggleFloat {
            window_id: window_id()?,
        }),
        "fullscreen" | "window.toggle_fullscreen" => Ok(ControlAction::ToggleFullscreen {
            window_id: window_id()?,
        }),
        "close" | "window.close" => Ok(ControlAction::CloseWindow {
            window_id: window_id()?,
        }),
        other => {
            let supported = pikes::core::control::ACTIONS
                .iter()
                .map(|action| action.name)
                .collect::<Vec<_>>()
                .join(",");
            Err(format!(
                "{}: {other} (supported: {supported})",
                ControlErrorCode::UnsupportedAction.code()
            ))
        }
    }?;
    if flags.follow.is_some() && !matches!(action, ControlAction::MoveWindow { .. }) {
        return Err("--follow/--no-follow only valid for move".to_string());
    }
    Ok(action)
}

fn compact_json(value: &JsonValue) -> String {
    let mut out = String::new();
    write_compact(value, &mut out);
    out
}

fn write_compact(value: &JsonValue, out: &mut String) {
    match value {
        JsonValue::Null => out.push_str("null"),
        JsonValue::Bool(v) => out.push_str(if *v { "true" } else { "false" }),
        JsonValue::U64(v) => out.push_str(&v.to_string()),
        JsonValue::I64(v) => out.push_str(&v.to_string()),
        JsonValue::Str(v) => pikes::core::control::push_json_string(out, v),
        JsonValue::Array(items) => {
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                write_compact(item, out);
            }
            out.push(']');
        }
        JsonValue::Object(entries) => {
            out.push('{');
            for (index, (key, item)) in entries.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                pikes::core::control::push_json_string(out, key);
                out.push(':');
                write_compact(item, out);
            }
            out.push('}');
        }
    }
}

fn scalar_text(value: &JsonValue) -> Option<String> {
    match value {
        JsonValue::Null => Some("null".to_string()),
        JsonValue::Bool(v) => Some(v.to_string()),
        JsonValue::U64(v) => Some(v.to_string()),
        JsonValue::I64(v) => Some(v.to_string()),
        JsonValue::Str(v) => Some(v.clone()),
        _ => None,
    }
}

fn object_fields(value: &JsonValue) -> &[(String, JsonValue)] {
    value.as_object().unwrap_or(&[])
}

fn field_str<'a>(value: &'a JsonValue, name: &str) -> Option<&'a str> {
    value.field(name).and_then(JsonValue::as_str)
}

fn print_error_human(value: &JsonValue) -> String {
    let mut line = String::from("ok=false error=");
    line.push_str(field_str(value, "error").unwrap_or("unknown"));
    if let Some(expected) = value
        .field("expected_layout_generation")
        .and_then(JsonValue::as_u64)
    {
        line.push_str(&format!(" expected_layout_generation={expected}"));
    }
    if let Some(current) = value
        .field("current_layout_generation")
        .and_then(JsonValue::as_u64)
    {
        line.push_str(&format!(" current_layout_generation={current}"));
    }
    if let Some(expected) = value
        .field("expected_hierarchy_generation")
        .and_then(JsonValue::as_u64)
    {
        line.push_str(&format!(" expected_hierarchy_generation={expected}"));
    }
    if let Some(current) = value
        .field("current_hierarchy_generation")
        .and_then(JsonValue::as_u64)
    {
        line.push_str(&format!(" current_hierarchy_generation={current}"));
    }
    if let Some(actions) = value
        .field("supported_actions")
        .and_then(JsonValue::as_array)
    {
        let names: Vec<String> = actions
            .iter()
            .filter_map(|item| item.as_str().map(str::to_string))
            .collect();
        line.push_str(&format!(" supported_actions={}", names.join(",")));
    }
    line
}

fn print_scalars(value: &JsonValue) -> String {
    let mut lines = Vec::new();
    for (key, val) in object_fields(value) {
        if let Some(text) = scalar_text(val) {
            lines.push(format!("{key}={text}"));
        }
    }
    lines.join("\n")
}

fn print_capabilities_human(value: &JsonValue) -> String {
    let mut lines = Vec::new();
    lines.push(format!(
        "protocol={} protocol_version={}",
        field_str(value, "protocol").unwrap_or("-"),
        value
            .field("protocol_version")
            .and_then(JsonValue::as_u64)
            .unwrap_or(0)
    ));
    if let Some(ops) = value.field("operations").and_then(JsonValue::as_array) {
        for op in ops {
            lines.push(format!(
                "operation name={} permission={} read_only={} requires_expected_layout_generation={} bound={}",
                field_str(op, "name").unwrap_or("-"),
                field_str(op, "permission").unwrap_or("-"),
                op.field("read_only").and_then(JsonValue::as_bool).unwrap_or(false),
                op.field("requires_expected_layout_generation")
                    .and_then(JsonValue::as_bool)
                    .unwrap_or(false),
                op.field("response_bound_bytes")
                    .and_then(JsonValue::as_u64)
                    .unwrap_or(0),
            ));
        }
    }
    if let Some(actions) = value.field("actions").and_then(JsonValue::as_array) {
        for action in actions {
            lines.push(format!(
                "action name={} reversible={} requires_window_id={} target_workspace={}..={} requires_wm={} requires_unlocked={}",
                field_str(action, "name").unwrap_or("-"),
                action.field("reversible").and_then(JsonValue::as_bool).unwrap_or(false),
                action.field("requires_window_id").and_then(JsonValue::as_bool).unwrap_or(false),
                action.field("target_workspace_min").and_then(JsonValue::as_u64).unwrap_or(0),
                action.field("target_workspace_max").and_then(JsonValue::as_u64).unwrap_or(0),
                action.field("requires_wm").and_then(JsonValue::as_bool).unwrap_or(false),
                action.field("requires_unlocked").and_then(JsonValue::as_bool).unwrap_or(false),
            ));
        }
    }
    if let Some(authorization) = value.field("authorization") {
        lines.push(format!(
            "authorization model={} delegated_agent_permissions={} scoped_agent_permissions={}",
            field_str(authorization, "model").unwrap_or("-"),
            field_str(authorization, "delegated_agent_permissions").unwrap_or("-"),
            field_str(authorization, "scoped_agent_permissions").unwrap_or("-"),
        ));
    }
    if let Some(levels) = value
        .field("confirmation_levels")
        .and_then(JsonValue::as_array)
    {
        for level in levels {
            lines.push(format!(
                "confirmation_level name={} available={} source={}",
                field_str(level, "name").unwrap_or("-"),
                level
                    .field("available")
                    .and_then(JsonValue::as_bool)
                    .unwrap_or(false),
                field_str(level, "source").unwrap_or("-"),
            ));
        }
    }
    if let Some(unsupported) = value
        .field("unsupported_actions")
        .and_then(JsonValue::as_array)
    {
        let names: Vec<String> = unsupported
            .iter()
            .filter_map(|item| item.as_str().map(str::to_string))
            .collect();
        lines.push(format!("unsupported_actions={}", names.join(",")));
    }
    if let Some(limits) = value.field("limits") {
        let mut pairs = Vec::new();
        for (key, val) in object_fields(limits) {
            if let Some(text) = scalar_text(val) {
                pairs.push(format!("{key}={text}"));
            }
        }
        lines.push(format!("limits {}", pairs.join(" ")));
    }
    lines.join("\n")
}

fn print_events_human(value: &JsonValue) -> String {
    let mut lines = Vec::new();
    lines.push(format!(
        "events since={} oldest_sequence={} newest_sequence={} returned={} missed={} dropped_total={} resync_required={} has_more={}",
        value.field("since").and_then(JsonValue::as_u64).unwrap_or(0),
        value.field("oldest_sequence").and_then(JsonValue::as_u64).unwrap_or(0),
        value.field("newest_sequence").and_then(JsonValue::as_u64).unwrap_or(0),
        value.field("returned").and_then(JsonValue::as_u64).unwrap_or(0),
        value.field("missed").and_then(JsonValue::as_u64).unwrap_or(0),
        value.field("dropped_total").and_then(JsonValue::as_u64).unwrap_or(0),
        value.field("resync_required").and_then(JsonValue::as_bool).unwrap_or(false),
        value.field("has_more").and_then(JsonValue::as_bool).unwrap_or(false),
    ));
    if let Some(events) = value.field("events").and_then(JsonValue::as_array) {
        for event in events {
            let mut line = format!(
                "seq={} gen={} layout_gen={} epoch={} kind={}",
                event.field("seq").and_then(JsonValue::as_u64).unwrap_or(0),
                event
                    .field("generation")
                    .and_then(JsonValue::as_u64)
                    .unwrap_or(0),
                event
                    .field("layout_generation")
                    .and_then(JsonValue::as_u64)
                    .unwrap_or(0),
                event
                    .field("epoch")
                    .and_then(JsonValue::as_u64)
                    .unwrap_or(0),
                field_str(event, "kind").unwrap_or("-"),
            );
            for key in [
                "action",
                "outcome",
                "txn",
                "new_txn",
                "target_txn",
                "scene_generation",
                "acked_scene_generation",
                "layout_generation",
                "presentation_seq",
                "event",
                "from",
                "to",
                "reason",
                "session_id",
                "confirmation_level",
                "window_id",
                "width",
                "height",
            ] {
                if let Some(val) = event.field(key) {
                    if let Some(text) = scalar_text(val) {
                        line.push_str(&format!(" {key}={text}"));
                    }
                }
            }
            lines.push(line);
        }
    }
    lines.join("\n")
}

fn print_inspect_human(value: &JsonValue) -> String {
    let mut lines = vec![print_scalars(value)];
    if let Some(windows) = value.field("windows").and_then(JsonValue::as_array) {
        for window in windows {
            let mut line = format!(
                "window key={} window_id={} workspace={} index={} x={} y={} width={} height={} focused={} visible={}",
                field_str(window, "key").unwrap_or("-"),
                window.field("window_id").and_then(JsonValue::as_u64).unwrap_or(0),
                window.field("workspace").and_then(JsonValue::as_u64).unwrap_or(0),
                window.field("index").and_then(JsonValue::as_u64).unwrap_or(0),
                window.field("x").and_then(JsonValue::as_i64).unwrap_or(0),
                window.field("y").and_then(JsonValue::as_i64).unwrap_or(0),
                window.field("width").and_then(JsonValue::as_u64).unwrap_or(0),
                window.field("height").and_then(JsonValue::as_u64).unwrap_or(0),
                window.field("focused").and_then(JsonValue::as_bool).unwrap_or(false),
                window.field("visible").and_then(JsonValue::as_bool).unwrap_or(false),
            );
            if let Some(app_id) = field_str(window, "app_id") {
                line.push_str(&format!(" app_id={app_id}"));
            }
            if let Some(title) = field_str(window, "title") {
                line.push_str(&format!(" title={title}"));
            }
            lines.push(line);
        }
    }
    if let Some(layers) = value.field("layers").and_then(JsonValue::as_array) {
        for layer in layers {
            lines.push(format!(
                "layer stack_index={} surface={} kind={} x={} y={} tile={}x{} src={}x{} generation={}",
                layer.field("stack_index").and_then(JsonValue::as_u64).unwrap_or(0),
                field_str(layer, "surface").unwrap_or("-"),
                field_str(layer, "kind").unwrap_or("-"),
                layer.field("x").and_then(JsonValue::as_i64).unwrap_or(0),
                layer.field("y").and_then(JsonValue::as_i64).unwrap_or(0),
                layer.field("tile_width").and_then(JsonValue::as_u64).unwrap_or(0),
                layer.field("tile_height").and_then(JsonValue::as_u64).unwrap_or(0),
                layer.field("src_width").and_then(JsonValue::as_u64).unwrap_or(0),
                layer.field("src_height").and_then(JsonValue::as_u64).unwrap_or(0),
                layer.field("generation").and_then(JsonValue::as_u64).unwrap_or(0),
            ));
        }
    }
    if let Some(explain) = value.field("explain") {
        let codes = explain
            .field("decision_codes")
            .and_then(JsonValue::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| item.as_str().map(str::to_string))
                    .collect::<Vec<_>>()
                    .join(",")
            })
            .unwrap_or_default();
        let unavailable = explain
            .field("unavailable")
            .and_then(JsonValue::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| item.as_str().map(str::to_string))
                    .collect::<Vec<_>>()
                    .join(",")
            })
            .unwrap_or_default();
        lines.push(format!(
            "explain hidden_reason={} present_verified={} confirmation_level={} physical_presentation_confirmed={} decision_codes={} unavailable={}",
            field_str(explain, "hidden_reason").unwrap_or("-"),
            explain
                .field("present_verified")
                .and_then(JsonValue::as_bool)
                .unwrap_or(false),
            field_str(explain, "confirmation_level").unwrap_or("unavailable"),
            explain
                .field("physical_presentation_confirmed")
                .and_then(JsonValue::as_bool)
                .unwrap_or(false),
            codes,
            unavailable,
        ));
    }
    lines.join("\n")
}

fn print_mutation_human(value: &JsonValue, op: &str) -> String {
    let mut lines = Vec::new();
    if op == "validate" {
        lines.push(format!(
            "valid={} would_apply={} presentation_independent={} current_layout_generation={} predicted_layout_generation={} predicted_authority_state_generation={}",
            value
                .field("valid")
                .and_then(JsonValue::as_bool)
                .unwrap_or(false),
            value
                .field("would_apply")
                .and_then(JsonValue::as_bool)
                .unwrap_or(false),
            value
                .field("presentation_independent")
                .and_then(JsonValue::as_bool)
                .unwrap_or(false),
            value
                .field("current_layout_generation")
                .and_then(JsonValue::as_u64)
                .unwrap_or(0),
            value
                .field("predicted_layout_generation")
                .and_then(JsonValue::as_u64)
                .map(|v| v.to_string())
                .unwrap_or_else(|| "-".to_string()),
            value
                .field("predicted_authority_state_generation")
                .and_then(JsonValue::as_u64)
                .map(|v| v.to_string())
                .unwrap_or_else(|| "-".to_string()),
        ));
        if let Some(action) = value.field("action") {
            lines.push(format!("action={}", compact_json(action)));
        }
        if let Some(errors) = value
            .field("validation_errors")
            .and_then(JsonValue::as_array)
        {
            let codes: Vec<String> = errors
                .iter()
                .filter_map(|item| item.as_str().map(str::to_string))
                .collect();
            lines.push(format!("validation_errors={}", codes.join(",")));
        }
        if let Some(delta) = value.field("delta") {
            lines.push(format!(
                "delta moved_window={} from_workspace={} to_workspace={} focus_before={} focus_after={}",
                field_str(delta, "moved_window").unwrap_or("-"),
                delta.field("from_workspace").and_then(JsonValue::as_u64).unwrap_or(0),
                delta.field("to_workspace").and_then(JsonValue::as_u64).unwrap_or(0),
                delta
                    .field("focus_before")
                    .and_then(JsonValue::as_str)
                    .unwrap_or("null"),
                delta
                    .field("focus_after")
                    .and_then(JsonValue::as_str)
                    .unwrap_or("null"),
            ));
        }
    } else {
        lines.push(format!(
            "ok=true op={op} txn={} status={} committed_authority_state_generation={} committed_layout_generation={} scene_generation={} confirmation_level={} physical_presentation_confirmed={} presented_verified={} reversible={}",
            value.field("txn").and_then(JsonValue::as_u64).unwrap_or(0),
            field_str(value, "status").unwrap_or("-"),
            value
                .field("committed_authority_state_generation")
                .and_then(JsonValue::as_u64)
                .unwrap_or(0),
            value
                .field("committed_layout_generation")
                .and_then(JsonValue::as_u64)
                .unwrap_or(0),
            value
                .field("scene_generation")
                .and_then(JsonValue::as_u64)
                .unwrap_or(0),
            field_str(value, "confirmation_level").unwrap_or("accepted"),
            value
                .field("physical_presentation_confirmed")
                .and_then(JsonValue::as_bool)
                .unwrap_or(false),
            value
                .field("presented_verified")
                .and_then(JsonValue::as_bool)
                .unwrap_or(false),
            value
                .field("reversible")
                .and_then(JsonValue::as_bool)
                .unwrap_or(false),
        ));
        if let Some(rolled) = value.field("rolled_back_txn").and_then(JsonValue::as_u64) {
            lines.push(format!("rolled_back_txn={rolled}"));
        }
    }
    lines.join("\n")
}

fn format_human(value: &JsonValue, op: &str) -> String {
    let ok = value
        .field("ok")
        .and_then(JsonValue::as_bool)
        .unwrap_or(false);
    if !ok {
        return print_error_human(value);
    }
    match op {
        "capabilities" => print_capabilities_human(value),
        "inspect" => print_inspect_human(value),
        "events" => print_events_human(value),
        "validate" | "apply" | "rollback" => print_mutation_human(value, op),
        "capture" => print_capture_human(value),
        "input" => print_input_human(value),
        _ => print_scalars(value),
    }
}

fn print_capture_human(value: &JsonValue) -> String {
    let field = |name: &str| -> String {
        match value.field(name) {
            Some(JsonValue::Str(text)) => text.clone(),
            Some(JsonValue::U64(number)) => number.to_string(),
            Some(JsonValue::I64(number)) => number.to_string(),
            Some(JsonValue::Bool(flag)) => flag.to_string(),
            Some(JsonValue::Null) | None => "-".to_string(),
            Some(other) => compact_json(other),
        }
    };
    format!(
        "ok=true op=capture window_id={} width={} height={} origin_x={} origin_y={} hierarchy_generation={} format={} freshness={} materializer={} layers={} image_bytes={} image_hash={} capture_seq={} content_generation={} geometry_generation={} worker_epoch={} fd_mode={}",
        field("window_id"),
        field("width"),
        field("height"),
        field("origin_x"),
        field("origin_y"),
        field("hierarchy_generation"),
        field("format"),
        field("freshness"),
        field("materializer"),
        field("layers"),
        field("image_bytes"),
        field("image_hash"),
        field("capture_seq"),
        field("content_generation"),
        field("geometry_generation"),
        field("worker_epoch"),
        field("fd_mode"),
    )
}

fn save_capture_image(fd: OwnedFd, path: &Path, value: &JsonValue) -> Result<(), String> {
    let expected_bytes = value
        .field("image_bytes")
        .and_then(JsonValue::as_u64)
        .ok_or_else(|| "capture response missing image_bytes".to_string())?;
    let expected_hash = value
        .field("image_hash")
        .and_then(JsonValue::as_str)
        .ok_or_else(|| "capture response missing image_hash".to_string())?;
    let mut input = std::fs::File::from(fd);
    let mut output = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)
        .map_err(|e| format!("open capture output {}: {e}", path.display()))?;
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    let mut total = 0u64;
    let mut buf = [0u8; 16 * 1024];
    loop {
        let read = input
            .read(&mut buf)
            .map_err(|e| format!("read capture image: {e}"))?;
        if read == 0 {
            break;
        }
        total = total.saturating_add(read as u64);
        if total > expected_bytes {
            return Err("capture image exceeds image_bytes bound".to_string());
        }
        for byte in &buf[..read] {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
        output
            .write_all(&buf[..read])
            .map_err(|e| format!("write capture output: {e}"))?;
    }
    if total != expected_bytes || format!("{hash:016x}") != expected_hash {
        return Err("capture image size/hash mismatch".to_string());
    }
    output
        .flush()
        .map_err(|e| format!("flush capture output: {e}"))
}

fn print_input_human(value: &JsonValue) -> String {
    let field = |name: &str| -> String {
        match value.field(name) {
            Some(JsonValue::Str(text)) => text.clone(),
            Some(JsonValue::U64(number)) => number.to_string(),
            Some(JsonValue::I64(number)) => number.to_string(),
            Some(JsonValue::Bool(flag)) => flag.to_string(),
            Some(JsonValue::Null) | None => "-".to_string(),
            Some(other) => compact_json(other),
        }
    };
    format!(
        "ok=true op=input window_id={} action={} status={} dispatched={} dispatched_events={} input_seq={} content_generation={} geometry_generation={} hierarchy_generation={}",
        field("window_id"),
        field("input_action"),
        field("status"),
        field("dispatched"),
        field("dispatched_events"),
        field("input_seq"),
        field("content_generation"),
        field("geometry_generation"),
        field("hierarchy_generation"),
    )
}

fn parse_button_code(value: &str) -> Result<u32, String> {
    match value {
        "left" => Ok(272),
        "right" => Ok(273),
        "middle" => Ok(274),
        "side" => Ok(275),
        "extra" => Ok(276),
        "forward" => Ok(277),
        "back" => Ok(278),
        "task" => Ok(279),
        other => {
            let code = other.parse::<u32>().map_err(|_| {
                "invalid --button: expected left|right|middle|side|extra|forward|back|task|CODE"
                    .to_string()
            })?;
            if code > MAX_BUTTON_CODE {
                return Err("invalid --button: code out of range".to_string());
            }
            Ok(code)
        }
    }
}

fn us_key_for_char(ch: char) -> Option<(u32, bool)> {
    let letter = match ch.to_ascii_lowercase() {
        'q' => Some(16),
        'w' => Some(17),
        'e' => Some(18),
        'r' => Some(19),
        't' => Some(20),
        'y' => Some(21),
        'u' => Some(22),
        'i' => Some(23),
        'o' => Some(24),
        'p' => Some(25),
        'a' => Some(30),
        's' => Some(31),
        'd' => Some(32),
        'f' => Some(33),
        'g' => Some(34),
        'h' => Some(35),
        'j' => Some(36),
        'k' => Some(37),
        'l' => Some(38),
        'z' => Some(44),
        'x' => Some(45),
        'c' => Some(46),
        'v' => Some(47),
        'b' => Some(48),
        'n' => Some(49),
        'm' => Some(50),
        _ => None,
    };
    if let Some(code) = letter {
        return Some((code, ch.is_ascii_uppercase()));
    }
    let (code, shift) = match ch {
        '1' => (2, false),
        '2' => (3, false),
        '3' => (4, false),
        '4' => (5, false),
        '5' => (6, false),
        '6' => (7, false),
        '7' => (8, false),
        '8' => (9, false),
        '9' => (10, false),
        '0' => (11, false),
        '!' => (2, true),
        '@' => (3, true),
        '#' => (4, true),
        '$' => (5, true),
        '%' => (6, true),
        '^' => (7, true),
        '&' => (8, true),
        '*' => (9, true),
        '(' => (10, true),
        ')' => (11, true),
        '-' => (12, false),
        '_' => (12, true),
        '=' => (13, false),
        '+' => (13, true),
        '[' => (26, false),
        '{' => (26, true),
        ']' => (27, false),
        '}' => (27, true),
        '\\' => (43, false),
        '|' => (43, true),
        ';' => (39, false),
        ':' => (39, true),
        '\'' => (40, false),
        '"' => (40, true),
        '`' => (41, false),
        '~' => (41, true),
        ',' => (51, false),
        '<' => (51, true),
        '.' => (52, false),
        '>' => (52, true),
        '/' => (53, false),
        '?' => (53, true),
        ' ' => (57, false),
        '\n' => (28, false),
        '\t' => (15, false),
        _ => return None,
    };
    Some((code, shift))
}

fn parse_input_actions(flags: &Flags) -> Result<Vec<InputAction>, String> {
    let Some(first) = flags.positionals.first() else {
        return Err("input action required (click X Y | move X Y | axis X Y AXIS VALUE | key KEYCODE [tap] | text STRING)".to_string());
    };
    if flags.button.is_some() && first != "click" {
        return Err("--button is only valid for click".to_string());
    }
    if flags.modifiers.is_some() && first != "key" && first != "text" {
        return Err("--modifiers is only valid for key/text".to_string());
    }
    let parse_coord = |value: &str, name: &str| -> Result<i32, String> {
        let parsed = value
            .parse::<i64>()
            .map_err(|_| format!("invalid {name}: expected signed integer"))?;
        if parsed.unsigned_abs() > u64::from(MAX_SURFACE_DIM) {
            return Err(format!("invalid {name}: out of range"));
        }
        i32::try_from(parsed).map_err(|_| format!("invalid {name}: out of range"))
    };
    let action = match first.as_str() {
        "move" => {
            if flags.positionals.len() != 3 {
                return Err("move requires X Y".to_string());
            }
            InputAction::PointerMove {
                x: parse_coord(&flags.positionals[1], "X")?,
                y: parse_coord(&flags.positionals[2], "Y")?,
            }
        }
        "click" => {
            if flags.positionals.len() != 3 {
                return Err("click requires X Y".to_string());
            }
            let button = match flags.button.as_deref() {
                Some(value) => parse_button_code(value)?,
                None => 272,
            };
            InputAction::PointerClick {
                x: parse_coord(&flags.positionals[1], "X")?,
                y: parse_coord(&flags.positionals[2], "Y")?,
                button,
            }
        }
        "axis" => {
            if flags.positionals.len() != 5 {
                return Err("axis requires X Y vertical|horizontal VALUE".to_string());
            }
            let axis = InputAxis::from_label(&flags.positionals[3])
                .ok_or_else(|| "invalid axis: expected vertical|horizontal".to_string())?;
            let value = flags.positionals[4]
                .parse::<i32>()
                .map_err(|_| "invalid axis VALUE: expected nonzero integer".to_string())?;
            if value == 0 || value.unsigned_abs() > MAX_AXIS_VALUE as u32 {
                return Err("invalid axis VALUE: out of range".to_string());
            }
            InputAction::PointerAxis {
                x: parse_coord(&flags.positionals[1], "X")?,
                y: parse_coord(&flags.positionals[2], "Y")?,
                axis,
                value,
            }
        }
        "key" => {
            if flags.positionals.len() > 3
                || (flags.positionals.len() == 3 && flags.positionals[2] != "tap")
            {
                return Err("key requires KEYCODE [tap]".to_string());
            }
            let keycode = flags.positionals[1]
                .parse::<u32>()
                .map_err(|_| "invalid KEYCODE: expected unsigned integer".to_string())?;
            if keycode == 0 || keycode > MAX_KEYCODE {
                return Err("invalid KEYCODE: out of range".to_string());
            }
            InputAction::Key {
                keycode,
                modifiers: flags.modifiers.unwrap_or(0),
            }
        }
        "text" => {
            if flags.positionals.len() != 2 {
                return Err("text requires one STRING argument".to_string());
            }
            let text = flags.positionals[1].as_str();
            if text.is_empty() || text.len() > 64 {
                return Err("invalid text: expected 1..=64 bytes".to_string());
            }
            let mut actions = Vec::with_capacity(text.len());
            for ch in text.chars() {
                let Some((keycode, shift)) = us_key_for_char(ch) else {
                    return Err("invalid text: printable ASCII plus newline/tab only".to_string());
                };
                let base = flags.modifiers.unwrap_or(0);
                let modifiers = if shift { base | 1 } else { base };
                actions.push(InputAction::Key { keycode, modifiers });
            }
            return Ok(actions);
        }
        other => return Err(format!("invalid_action: {other}")),
    };
    Ok(vec![action])
}

fn run_input_command(args: &[String]) -> Result<CliOutput, String> {
    let flags = parse_flags(args, false, false, true, false, false, false, true)?;
    let window_id = flags
        .window
        .ok_or_else(|| "--window WINDOW_ID required for input".to_string())?;
    if window_id == 0 {
        return Err("invalid --window: expected nonzero WINDOW_ID".to_string());
    }
    let session = flags
        .session
        .clone()
        .ok_or_else(|| "--session ID required for input".to_string())?;
    let actions = parse_input_actions(&flags)?;
    let runtime_dir = flags
        .runtime_dir
        .as_deref()
        .ok_or_else(|| "--runtime-dir DIR required".to_string())?;
    let mut text = String::new();
    let mut exit_code = 0u8;
    for action in actions {
        let command = ControlCommand::Input {
            window_id,
            expected_layout_generation: flags.if_layout_gen,
            expected_hierarchy_generation: flags.if_hierarchy_gen,
            expected_session_id: session.clone(),
            action,
        };
        let request = command.render_request_json();
        if request.len() > MAX_CONTROL_REQUEST_BYTES {
            return Err("control request exceeds canonical bound".to_string());
        }
        let response = ctl::control_request(runtime_dir, &request).map_err(|e| e.to_string())?;
        let value = validate_response_envelope(&response)
            .map_err(|e| format!("invalid control response: {e}"))?;
        let ok = value
            .field("ok")
            .and_then(JsonValue::as_bool)
            .unwrap_or(false);
        if flags.json {
            text.push_str(response.trim_end_matches('\n'));
            text.push('\n');
        } else {
            text.push_str(&format_human(&value, "input"));
            text.push('\n');
        }
        if !ok {
            exit_code = 1;
            break;
        }
    }
    Ok(CliOutput { text, exit_code })
}

pub fn run_command(name: &str, args: &[String]) -> Result<CliOutput, String> {
    if name == "events" && args.iter().any(|arg| arg == "--follow" || arg == "--jsonl") {
        let output = crate::cli::run_events_command(args)?;
        return Ok(CliOutput {
            text: output.text,
            exit_code: output.exit_code,
        });
    }
    if name == "input" {
        return run_input_command(args);
    }
    let (command, flags) = match name {
        "capabilities" => {
            let flags = parse_flags(args, false, false, false, false, false, false, false)?;
            if !flags.positionals.is_empty() {
                return Err("capabilities accepts no positional arguments".to_string());
            }
            (ControlCommand::Capabilities, flags)
        }
        "inspect" => {
            let flags = parse_flags(args, true, false, false, false, false, false, false)?;
            let Some(first) = flags.positionals.first() else {
                return Err("inspect target required (workspace|scene|renderer|resources|policies|recovery|metrics|surface KEY)".to_string());
            };
            let target = match first.as_str() {
                "workspace" | "workspaces" => {
                    if flags.positionals.len() != 1 || flags.explain {
                        return Err(
                            "workspace inspect accepts no extra positionals or --explain"
                                .to_string(),
                        );
                    }
                    InspectTarget::Workspace
                }
                "scene" | "renderer" | "resources" | "policies" | "recovery" | "metrics" => {
                    if flags.positionals.len() != 1 || flags.explain {
                        return Err(format!(
                            "{first} inspect accepts no extra positionals or --explain"
                        ));
                    }
                    match first.as_str() {
                        "scene" => InspectTarget::Scene,
                        "renderer" => InspectTarget::Renderer,
                        "resources" => InspectTarget::Resources,
                        "policies" => InspectTarget::Policies,
                        "recovery" => InspectTarget::Recovery,
                        _ => InspectTarget::Metrics,
                    }
                }
                "surface" => {
                    if flags.positionals.len() != 2 {
                        return Err(
                            "inspect surface requires a surface key CONNECTION:SURFACE".to_string()
                        );
                    }
                    let surface = parse_surface_ref(&flags.positionals[1])
                        .map_err(|_| "invalid_target: invalid surface key".to_string())?;
                    InspectTarget::Surface {
                        surface: SurfaceRef {
                            connection: surface.connection,
                            surface: surface.surface,
                        },
                        explain: flags.explain,
                    }
                }
                other => return Err(format!("invalid_target: {other}")),
            };
            (ControlCommand::Inspect { target }, flags)
        }
        "events" => {
            let flags = parse_flags(args, false, true, false, false, false, false, false)?;
            if !flags.positionals.is_empty() {
                return Err("events accepts no positional arguments".to_string());
            }
            (
                ControlCommand::Events {
                    since: flags.since.unwrap_or(0),
                },
                flags,
            )
        }
        "validate" => {
            let flags = parse_flags(args, false, false, true, true, true, false, false)?;
            let action = parse_action_spec(&flags)?;
            (
                ControlCommand::Validate {
                    action,
                    expected_layout_generation: flags.if_layout_gen,
                    expected_session_id: flags.session.clone(),
                },
                flags,
            )
        }
        "apply" => {
            let flags = parse_flags(args, false, false, true, true, true, false, false)?;
            let action = parse_action_spec(&flags)?;
            let expected_layout_generation = flags
                .if_layout_gen
                .ok_or_else(|| "--if-layout-gen G required for apply".to_string())?;
            let expected_session_id = flags
                .session
                .clone()
                .ok_or_else(|| "--session ID required for apply".to_string())?;
            (
                ControlCommand::Apply {
                    action,
                    expected_layout_generation,
                    expected_session_id,
                },
                flags,
            )
        }
        "rollback" => {
            let flags = parse_flags(args, false, false, true, false, false, false, false)?;
            if flags.positionals.len() != 1 {
                return Err("rollback requires a transaction id".to_string());
            }
            let txn = parse_u64_arg("txn", &flags.positionals[0])?;
            let expected_layout_generation = flags
                .if_layout_gen
                .ok_or_else(|| "--if-layout-gen G required for rollback".to_string())?;
            let expected_session_id = flags
                .session
                .clone()
                .ok_or_else(|| "--session ID required for rollback".to_string())?;
            (
                ControlCommand::Rollback {
                    txn,
                    expected_layout_generation,
                    expected_session_id,
                },
                flags,
            )
        }
        "capture" => {
            let flags = parse_flags(args, false, false, true, false, false, true, false)?;
            let window_id = match flags.window {
                Some(id) => {
                    if !flags.positionals.is_empty() {
                        return Err(
                            "--window cannot be combined with positional arguments".to_string()
                        );
                    }
                    id
                }
                None => {
                    let Some(positional) = flags.positionals.first() else {
                        return Err("--window WINDOW_ID required for capture".to_string());
                    };
                    if flags.positionals.len() != 1 {
                        return Err("capture accepts one WINDOW_ID".to_string());
                    }
                    parse_u64_arg("WINDOW_ID", positional)?
                }
            };
            if window_id == 0 {
                return Err("invalid --window: expected nonzero WINDOW_ID".to_string());
            }
            (
                ControlCommand::Capture {
                    window_id,
                    expected_layout_generation: flags.if_layout_gen,
                    expected_hierarchy_generation: flags.if_hierarchy_gen,
                    expected_session_id: flags.session.clone(),
                },
                flags,
            )
        }
        other => return Err(format!("unknown control command: {other}")),
    };
    let mut response_fd: Option<OwnedFd> = None;
    let response = if name == "capabilities" && flags.runtime_dir.is_none() {
        format!("{}\n", render_capabilities())
    } else {
        let runtime_dir = flags
            .runtime_dir
            .as_deref()
            .ok_or_else(|| "--runtime-dir DIR required".to_string())?;
        let request = command.render_request_json();
        if request.len() > MAX_CONTROL_REQUEST_BYTES {
            return Err("control request exceeds canonical bound".to_string());
        }
        if name == "capture" {
            let (text, fd) =
                ctl::control_request_with_fd(runtime_dir, &request).map_err(|e| e.to_string())?;
            response_fd = fd;
            text
        } else {
            ctl::control_request(runtime_dir, &request).map_err(|e| e.to_string())?
        }
    };
    let value = validate_response_envelope(&response)
        .map_err(|e| format!("invalid control response: {e}"))?;
    let ok = value
        .field("ok")
        .and_then(JsonValue::as_bool)
        .unwrap_or(false);
    if name == "capture" && ok {
        if let Some(output) = flags.output.as_deref() {
            let fd = response_fd
                .take()
                .ok_or_else(|| "capture response missing image descriptor".to_string())?;
            save_capture_image(fd, output, &value)?;
        }
    }
    let exit_code = if ok { 0 } else { 1 };
    if flags.json {
        let mut text = response;
        if !text.ends_with('\n') {
            text.push('\n');
        }
        Ok(CliOutput { text, exit_code })
    } else {
        Ok(CliOutput {
            text: format!("{}\n", format_human(&value, name)),
            exit_code,
        })
    }
}
