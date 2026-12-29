//! Client-only `pikes events --follow/--jsonl` presentation.
//!
//! The authority `events` control response remains the canonical source. This
//! module never changes authority behavior: it polls the existing bounded
//! journal endpoint, emits canonical event records as JSONL or stable human
//! lines, and reports incomplete history explicitly instead of silently
//! skipping records. JSONL output never contains ANSI or spinner output.

use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use pikes::core::control::{push_json_string, ControlCommand, JsonValue};

use super::style::{display_text, ColorChoice, Style};
use super::{
    control_value, resolve_runtime_dir, resolve_style, take_value, CliOutput, CommonFlags,
};

const EVENTS_USAGE: &str = "usage: pikes events [--runtime-dir DIR] [--since N] [--follow] [--jsonl] [--json] [--interval-ms N] [--color auto|always|never] [--no-animation]\n\n--runtime-dir DIR selects a session explicitly; otherwise PIKES_RUNTIME_DIR or exactly one\nunambiguous live session under $XDG_RUNTIME_DIR/pikes is used.\n--jsonl emits one compact canonical event record per line (no wrapper, no ANSI); event records have no \"type\" field.\nAn explicit resync control line {\"type\":\"resync\",\"required\":true,...} is emitted when history is incomplete.\n--follow tails the bounded authority event journal from --since N or from the current newest sequence.\n--follow --json and --jsonl --json are rejected.\n--interval-ms N (20..=1000, default 100) is the poll interval when caught up.\n";

const DEFAULT_INTERVAL_MS: u64 = 100;
const MIN_INTERVAL_MS: u64 = 20;
const MAX_INTERVAL_MS: u64 = 1_000;
const MAX_PAGES_PER_CYCLE: usize = 16;

const EVENT_HUMAN_FIELDS: [&str; 18] = [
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
];

#[derive(Clone, Debug, PartialEq, Eq)]
struct EventsOptions {
    runtime_dir: Option<PathBuf>,
    since: Option<u64>,
    follow: bool,
    jsonl: bool,
    interval_ms: u64,
    color: ColorChoice,
    no_animation: bool,
    help: bool,
}

fn parse_u64_value(flag: &str, value: &str) -> Result<u64, String> {
    value
        .parse::<u64>()
        .map_err(|_| format!("invalid {flag}: expected unsigned integer"))
}

fn parse_events_options(args: &[String]) -> Result<EventsOptions, String> {
    let mut common = CommonFlags::new();
    let mut since: Option<u64> = None;
    let mut follow = false;
    let mut jsonl = false;
    let mut interval: Option<u64> = None;
    let mut index = 0usize;
    while index < args.len() {
        if common.try_consume(args, &mut index)? {
            index += 1;
            continue;
        }
        let arg = args[index].as_str();
        match arg {
            "--since" => {
                if since.is_some() {
                    return Err("duplicate flag: --since".to_string());
                }
                let value = take_value(args, &mut index, "--since")?;
                since = Some(parse_u64_value("--since", &value)?);
            }
            "--follow" => {
                if follow {
                    return Err("duplicate flag: --follow".to_string());
                }
                follow = true;
            }
            "--jsonl" => {
                if jsonl {
                    return Err("duplicate flag: --jsonl".to_string());
                }
                jsonl = true;
            }
            "--interval-ms" => {
                if interval.is_some() {
                    return Err("duplicate flag: --interval-ms".to_string());
                }
                let value = take_value(args, &mut index, "--interval-ms")?;
                let parsed = parse_u64_value("--interval-ms", &value)?;
                if !(MIN_INTERVAL_MS..=MAX_INTERVAL_MS).contains(&parsed) {
                    return Err(format!(
                        "invalid --interval-ms: expected {MIN_INTERVAL_MS}..={MAX_INTERVAL_MS}"
                    ));
                }
                interval = Some(parsed);
            }
            other if other.starts_with('-') => {
                return Err(format!("unknown argument: {other}"));
            }
            other => {
                return Err(format!("unexpected positional argument: {other}"));
            }
        }
        index += 1;
    }
    let json = common.json();
    if follow && json {
        return Err("cannot combine --follow and --json; use --jsonl".to_string());
    }
    if jsonl && json {
        return Err("cannot combine --jsonl and --json".to_string());
    }
    Ok(EventsOptions {
        runtime_dir: common.runtime_dir().map(Path::to_path_buf),
        since,
        follow,
        jsonl,
        interval_ms: interval.unwrap_or(DEFAULT_INTERVAL_MS),
        color: common.color(),
        no_animation: common.no_animation(),
        help: common.help(),
    })
}

fn u64_field(value: &JsonValue, key: &str) -> Option<u64> {
    value.field(key).and_then(JsonValue::as_u64)
}

fn u64_or_zero(value: &JsonValue, key: &str) -> u64 {
    u64_field(value, key).unwrap_or(0)
}

fn bool_field(value: &JsonValue, key: &str) -> bool {
    value
        .field(key)
        .and_then(JsonValue::as_bool)
        .unwrap_or(false)
}

pub(super) fn compact_json(value: &JsonValue) -> String {
    let mut out = String::new();
    write_compact(value, &mut out);
    out
}

fn write_compact(value: &JsonValue, out: &mut String) {
    match value {
        JsonValue::Null => out.push_str("null"),
        JsonValue::Bool(flag) => out.push_str(if *flag { "true" } else { "false" }),
        JsonValue::U64(number) => out.push_str(&number.to_string()),
        JsonValue::I64(number) => out.push_str(&number.to_string()),
        JsonValue::Str(text) => push_json_string(out, text),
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
                push_json_string(out, key);
                out.push(':');
                write_compact(item, out);
            }
            out.push('}');
        }
    }
}

fn scalar_display(value: &JsonValue) -> Option<String> {
    match value {
        JsonValue::Null => Some("null".to_string()),
        JsonValue::Bool(flag) => Some(flag.to_string()),
        JsonValue::U64(number) => Some(number.to_string()),
        JsonValue::I64(number) => Some(number.to_string()),
        JsonValue::Str(text) => Some(display_text(text, 128)),
        _ => None,
    }
}

pub(super) fn format_event_human(event: &JsonValue, style: Option<&Style>) -> String {
    let seq = u64_or_zero(event, "seq");
    let epoch = u64_or_zero(event, "epoch");
    let generation = u64_or_zero(event, "generation");
    let layout_generation = u64_or_zero(event, "layout_generation");
    let kind = display_text(
        event
            .field("kind")
            .and_then(JsonValue::as_str)
            .unwrap_or("-"),
        64,
    );
    let seq_token = format!("seq={seq}");
    let kind_token = format!("kind={kind}");
    let color = style.filter(|style| style.color);
    let seq_rendered = match color {
        Some(style) => style.dim(&seq_token),
        None => seq_token,
    };
    let kind_rendered = match color {
        Some(style) => style.cyan(&kind_token),
        None => kind_token,
    };
    let mut line = format!(
        "{seq_rendered} epoch={epoch} gen={generation} layout_gen={layout_generation} {kind_rendered}"
    );
    for key in EVENT_HUMAN_FIELDS {
        if let Some(value) = event.field(key) {
            if let Some(text) = scalar_display(value) {
                line.push(' ');
                line.push_str(key);
                line.push('=');
                line.push_str(&text);
            }
        }
    }
    line
}

pub(super) fn resync_control_json(page: &JsonValue, reason: &str) -> String {
    let mut out = String::from("{\"type\":\"resync\",\"required\":true,\"reason\":");
    push_json_string(&mut out, reason);
    for (key, value) in [
        ("oldest_sequence", u64_or_zero(page, "oldest_sequence")),
        ("newest_sequence", u64_or_zero(page, "newest_sequence")),
        ("missed", u64_or_zero(page, "missed")),
        ("dropped_total", u64_or_zero(page, "dropped_total")),
    ] {
        out.push(',');
        push_json_string(&mut out, key);
        out.push(':');
        out.push_str(&value.to_string());
    }
    out.push('}');
    out
}

fn page_gap(page: &JsonValue, follow: bool) -> bool {
    if bool_field(page, "resync_required") {
        return true;
    }
    if u64_or_zero(page, "missed") == 0 {
        return false;
    }
    if follow {
        !bool_field(page, "has_more")
    } else {
        true
    }
}

fn take_page_events(page: &JsonValue, cursor: &mut u64) -> Vec<JsonValue> {
    let mut out = Vec::new();
    if let Some(events) = page.field("events").and_then(JsonValue::as_array) {
        for event in events {
            let seq = u64_or_zero(event, "seq");
            if seq <= *cursor {
                continue;
            }
            *cursor = seq;
            out.push(event.clone());
        }
    }
    out
}

fn write_line(out: &mut impl Write, line: &str) -> Result<(), String> {
    writeln!(out, "{line}").map_err(|error| format!("write events stdout failed: {error}"))?;
    out.flush()
        .map_err(|error| format!("flush events stdout failed: {error}"))
}

fn write_resync_human(page: &JsonValue) -> Result<(), String> {
    let line = format!(
        "resync_required reason=history_gap oldest_sequence={} newest_sequence={} missed={} dropped_total={}",
        u64_or_zero(page, "oldest_sequence"),
        u64_or_zero(page, "newest_sequence"),
        u64_or_zero(page, "missed"),
        u64_or_zero(page, "dropped_total"),
    );
    let stderr = io::stderr();
    let mut err = stderr.lock();
    writeln!(err, "{line}").map_err(|error| format!("write events stderr failed: {error}"))?;
    let _ = err.flush();
    Ok(())
}

fn run_jsonl_once(runtime_dir: &Path, since: u64) -> Result<CliOutput, String> {
    let page = control_value(runtime_dir, &ControlCommand::Events { since })?;
    let stdout = io::stdout();
    let mut out = stdout.lock();
    if page_gap(&page, false) {
        let line = resync_control_json(&page, "history_gap");
        write_line(&mut out, &line)?;
    }
    if let Some(events) = page.field("events").and_then(JsonValue::as_array) {
        for event in events {
            write_line(&mut out, &compact_json(event))?;
        }
    }
    Ok(CliOutput {
        text: String::new(),
        exit_code: 0,
    })
}

fn run_follow(runtime_dir: &Path, options: &EventsOptions) -> Result<CliOutput, String> {
    let style = if options.jsonl {
        None
    } else {
        Some(resolve_style(options.color, options.no_animation).0)
    };
    let stdout = io::stdout();
    let mut out = stdout.lock();
    let mut cursor = match options.since {
        Some(since) => since,
        None => {
            let page = control_value(runtime_dir, &ControlCommand::Events { since: 0 })?;
            u64_or_zero(&page, "newest_sequence")
        }
    };
    let interval = Duration::from_millis(options.interval_ms);
    loop {
        let mut caught_up = false;
        let mut resynced = false;
        let mut pages = 0usize;
        loop {
            if pages >= MAX_PAGES_PER_CYCLE {
                break;
            }
            let page = control_value(runtime_dir, &ControlCommand::Events { since: cursor })?;
            pages += 1;
            if page_gap(&page, true) {
                let oldest = u64_or_zero(&page, "oldest_sequence");
                let next = if oldest > 0 { oldest - 1 } else { 0 };
                if next == cursor {
                    return Err("events resync did not advance cursor".to_string());
                }
                if options.jsonl {
                    let line = resync_control_json(&page, "history_gap");
                    write_line(&mut out, &line)?;
                } else {
                    write_resync_human(&page)?;
                }
                cursor = next;
                resynced = true;
                break;
            }
            let cursor_before = cursor;
            let events = take_page_events(&page, &mut cursor);
            for event in &events {
                let line = if options.jsonl {
                    compact_json(event)
                } else {
                    format_event_human(event, style.as_ref())
                };
                write_line(&mut out, &line)?;
            }
            let has_more = bool_field(&page, "has_more");
            if !has_more {
                caught_up = true;
                break;
            }
            if cursor == cursor_before {
                return Err("events pagination did not advance cursor".to_string());
            }
        }
        if resynced || !caught_up {
            continue;
        }
        std::thread::sleep(interval);
    }
}

pub(super) fn run_events_command(args: &[String]) -> Result<CliOutput, String> {
    let options = parse_events_options(args)?;
    if options.help {
        return Ok(CliOutput {
            text: EVENTS_USAGE.to_string(),
            exit_code: 0,
        });
    }
    let runtime_dir = resolve_runtime_dir(options.runtime_dir.as_deref())?;
    if options.follow {
        return run_follow(&runtime_dir, &options);
    }
    run_jsonl_once(&runtime_dir, options.since.unwrap_or(0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use pikes::core::control::parse_json;

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_string()).collect()
    }

    fn value(json: &str) -> JsonValue {
        parse_json(json, 16 * 1024).expect("synthetic JSON")
    }

    #[test]
    fn options_parse_follow_jsonl_and_reject_invalid_combinations() {
        let parsed = parse_events_options(&args(&[
            "--runtime-dir",
            "/tmp/run",
            "--since",
            "4",
            "--follow",
            "--jsonl",
            "--interval-ms",
            "50",
            "--color",
            "never",
            "--no-animation",
        ]))
        .expect("valid options");
        assert_eq!(parsed.runtime_dir, Some(PathBuf::from("/tmp/run")));
        assert_eq!(parsed.since, Some(4));
        assert!(parsed.follow);
        assert!(parsed.jsonl);
        assert_eq!(parsed.interval_ms, 50);
        assert_eq!(parsed.color, ColorChoice::Never);
        assert!(parsed.no_animation);

        let defaults =
            parse_events_options(&args(&["--runtime-dir", "/tmp/run"])).expect("defaults");
        assert_eq!(defaults.since, None);
        assert!(!defaults.follow);
        assert!(!defaults.jsonl);
        assert_eq!(defaults.interval_ms, 100);

        for (input, needle) in [
            (
                &["--runtime-dir", "/tmp/run", "--follow", "--json"][..],
                "cannot combine --follow and --json",
            ),
            (
                &["--runtime-dir", "/tmp/run", "--jsonl", "--json"][..],
                "cannot combine --jsonl and --json",
            ),
            (
                &["--runtime-dir", "/tmp/run", "--follow", "--follow"][..],
                "duplicate flag: --follow",
            ),
            (
                &["--runtime-dir", "/tmp/run", "--jsonl", "--jsonl"][..],
                "duplicate flag: --jsonl",
            ),
            (
                &[
                    "--runtime-dir",
                    "/tmp/run",
                    "--follow",
                    "--since",
                    "1",
                    "--since",
                    "2",
                ][..],
                "duplicate flag: --since",
            ),
            (
                &[
                    "--runtime-dir",
                    "/tmp/run",
                    "--follow",
                    "--interval-ms",
                    "19",
                ][..],
                "invalid --interval-ms",
            ),
            (
                &[
                    "--runtime-dir",
                    "/tmp/run",
                    "--follow",
                    "--interval-ms",
                    "1001",
                ][..],
                "invalid --interval-ms",
            ),
            (
                &[
                    "--runtime-dir",
                    "/tmp/run",
                    "--follow",
                    "--interval-ms",
                    "x",
                ][..],
                "invalid --interval-ms",
            ),
            (
                &["--runtime-dir", "/tmp/run", "--follow", "--bogus"][..],
                "unknown argument: --bogus",
            ),
            (
                &["--runtime-dir", "/tmp/run", "--follow", "extra"][..],
                "unexpected positional argument: extra",
            ),
            (
                &["--runtime-dir", "/tmp/run", "--follow", "--since"][..],
                "missing value for --since",
            ),
        ] {
            let error = parse_events_options(&args(input))
                .expect_err(input.join(" ").as_str())
                .to_string();
            assert!(
                error.contains(needle),
                "input {input:?}: error {error:?} missing {needle:?}"
            );
        }
    }

    #[test]
    fn compact_json_serializes_canonical_event_line_without_decoration() {
        let event = value(
            r#"{"seq":3,"epoch":1,"generation":2,"layout_generation":4,"presentation_seq":5,"session_id":"abc","kind":"control_transaction","a":0,"b":1,"c":7,"d":0,"action":"layout.move_window","outcome":"applied","txn":7,"confirmation_level":"accepted"}"#,
        );
        let line = compact_json(&event);
        assert_eq!(
            line,
            r#"{"seq":3,"epoch":1,"generation":2,"layout_generation":4,"presentation_seq":5,"session_id":"abc","kind":"control_transaction","a":0,"b":1,"c":7,"d":0,"action":"layout.move_window","outcome":"applied","txn":7,"confirmation_level":"accepted"}"#
        );
        assert!(!line.contains('\x1b'));
        assert_eq!(parse_json(&line, 16 * 1024).expect("round trip"), event);
    }

    #[test]
    fn human_event_line_uses_fixed_order_and_sanitizes_text() {
        let event = value(
            r#"{"seq":3,"epoch":1,"generation":2,"layout_generation":4,"presentation_seq":5,"session_id":"abc","kind":"control_transaction","action":"layout.move_window","outcome":"applied","txn":7,"confirmation_level":"accepted","window_id":9}"#,
        );
        let line = format_event_human(&event, None);
        assert_eq!(
            line,
            "seq=3 epoch=1 gen=2 layout_gen=4 kind=control_transaction action=layout.move_window outcome=applied txn=7 layout_generation=4 presentation_seq=5 session_id=abc confirmation_level=accepted window_id=9"
        );
        assert!(!line.contains('\x1b'));
        let colored = Style::resolve(ColorChoice::Always, false, Some("dumb"), Some("1"), false);
        let colored_line = format_event_human(&event, Some(&colored));
        assert!(colored_line.contains("\x1b["));
        assert!(colored_line.contains("kind=control_transaction"));
    }

    #[test]
    fn resync_control_line_is_explicit_and_bounded() {
        let page = value(
            r#"{"since":0,"oldest_sequence":9,"newest_sequence":20,"missed":8,"dropped_total":12,"resync_required":true,"has_more":false,"returned":0,"events":[]}"#,
        );
        assert_eq!(
            resync_control_json(&page, "history_gap"),
            r#"{"type":"resync","required":true,"reason":"history_gap","oldest_sequence":9,"newest_sequence":20,"missed":8,"dropped_total":12}"#
        );
    }

    #[test]
    fn page_cursor_and_gap_helpers_handle_duplicates_more_and_resync() {
        let page = value(
            r#"{"oldest_sequence":1,"newest_sequence":3,"missed":0,"dropped_total":0,"resync_required":false,"has_more":false,"returned":3,"events":[{"seq":1,"kind":"a"},{"seq":2,"kind":"b"},{"seq":3,"kind":"c"}]}"#,
        );
        assert!(!page_gap(&page, false));
        assert!(!page_gap(&page, true));
        let mut cursor = 0u64;
        let first = take_page_events(&page, &mut cursor);
        assert_eq!(first.len(), 3);
        assert_eq!(cursor, 3);
        let duplicate = take_page_events(&page, &mut cursor);
        assert!(duplicate.is_empty());
        assert_eq!(cursor, 3);

        let next = value(
            r#"{"events":[{"seq":4,"kind":"d"},{"seq":5,"kind":"e"},{"seq":5,"kind":"e2"}]}"#,
        );
        let mut cursor = 3u64;
        let taken = take_page_events(&next, &mut cursor);
        let seqs: Vec<u64> = taken
            .iter()
            .map(|event| u64_or_zero(event, "seq"))
            .collect();
        assert_eq!(seqs, vec![4, 5]);
        assert_eq!(cursor, 5);

        let resync = value(r#"{"resync_required":true,"missed":0,"has_more":false}"#);
        assert!(page_gap(&resync, true));
        let gap_follow_more = value(r#"{"resync_required":false,"missed":5,"has_more":true}"#);
        assert!(!page_gap(&gap_follow_more, true));
        assert!(page_gap(&gap_follow_more, false));
        let gap_follow_end = value(r#"{"resync_required":false,"missed":5,"has_more":false}"#);
        assert!(page_gap(&gap_follow_end, true));
    }
}
