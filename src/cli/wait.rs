//! Client-only `pikes wait` condition polling.
//!
//! Conditions are observed exclusively through existing read-only authority
//! endpoints (`events`, `inspect renderer`/`workspace` and `ctl status`). No
//! authority protocol or policy changes are made, and a timeout is reported as
//! an explicit structured outcome rather than a client failure. Plain output is
//! a single stable key=value line; `--json` emits a bounded client-derived
//! schema line with no decoration.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use pikes::core::control::{
    push_json_string, push_json_u64, ControlCommand, InspectTarget, JsonValue,
};

use super::style::{display_text, parse_duration, ColorChoice, Spinner, Style};
use super::{
    control_value, resolve_runtime_dir, resolve_style, take_value, CliOutput, CommonFlags,
};

const WAIT_USAGE: &str = "usage: pikes wait [--runtime-dir DIR] --for CONDITION [CONDITION FLAGS] [--timeout DURATION] [--json] [--color auto|always|never] [--no-animation]\n\n--runtime-dir DIR selects a session explicitly; otherwise PIKES_RUNTIME_DIR or exactly one\nunambiguous live session under $XDG_RUNTIME_DIR/pikes is used.\nConditions:\n  --for worker-confirmed --transaction TXN\n  --for renderer-running [--epoch N]\n  --for locked | --for unlocked\n  --for content-changed --window ID --after GEN\n--timeout DURATION (default 5s, max 300s; strict ms|s|m)\nExit codes: 0 satisfied, 1 error/rejected/unsupported/resync_required, 2 superseded, 124 timeout.\nOutput is structured on stdout for success, superseded, resync_required and timeout.\n";

const WAIT_SCHEMA: &str = "pikes-wait/1";
const DEFAULT_TIMEOUT_MS: u64 = 5_000;
const MAX_TIMEOUT_MS: u64 = 300_000;
const POLL_INTERVAL: Duration = Duration::from_millis(50);
const MAX_PAGES: usize = 16;
const MAX_EVENTS: usize = 2048;

#[derive(Clone, Debug, PartialEq, Eq)]
enum FieldValue {
    Text(Option<String>),
    Num(Option<u64>),
}

impl FieldValue {
    fn text(value: &str) -> Self {
        Self::Text(Some(display_text(value, 96)))
    }

    fn maybe_text(value: Option<&str>) -> Self {
        Self::Text(value.map(|text| display_text(text, 96)))
    }

    fn num(value: u64) -> Self {
        Self::Num(Some(value))
    }

    fn maybe_num(value: Option<u64>) -> Self {
        Self::Num(value)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct WaitReport {
    pub ok: bool,
    pub outcome: &'static str,
    pub fields: Vec<(&'static str, FieldValue)>,
    pub elapsed_ms: u64,
    pub exit_code: u8,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum WaitCondition {
    WorkerConfirmed { txn: u64 },
    RendererRunning { epoch: Option<u64> },
    Locked,
    Unlocked,
    ContentChanged { window_id: u64, after: u64 },
}

#[derive(Debug)]
struct RawWaitOptions {
    runtime_dir: Option<PathBuf>,
    for_condition: Option<String>,
    transaction: Option<u64>,
    epoch: Option<u64>,
    window: Option<u64>,
    after: Option<u64>,
    timeout: Duration,
    json: bool,
    color: ColorChoice,
    no_animation: bool,
    help: bool,
}

fn parse_u64_value(flag: &str, value: &str) -> Result<u64, String> {
    value
        .parse::<u64>()
        .map_err(|_| format!("invalid {flag}: expected unsigned integer"))
}

fn parse_wait_options(args: &[String]) -> Result<RawWaitOptions, String> {
    let mut common = CommonFlags::new();
    let mut for_condition: Option<String> = None;
    let mut transaction: Option<u64> = None;
    let mut epoch: Option<u64> = None;
    let mut window: Option<u64> = None;
    let mut after: Option<u64> = None;
    let mut timeout = Duration::from_millis(DEFAULT_TIMEOUT_MS);
    let mut timeout_set = false;
    let mut index = 0usize;
    while index < args.len() {
        if common.try_consume(args, &mut index)? {
            index += 1;
            continue;
        }
        let arg = args[index].as_str();
        match arg {
            "--for" => {
                if for_condition.is_some() {
                    return Err("duplicate flag: --for".to_string());
                }
                for_condition = Some(take_value(args, &mut index, "--for")?);
            }
            "--transaction" => {
                if transaction.is_some() {
                    return Err("duplicate flag: --transaction".to_string());
                }
                let value = take_value(args, &mut index, "--transaction")?;
                transaction = Some(parse_u64_value("--transaction", &value)?);
            }
            "--epoch" => {
                if epoch.is_some() {
                    return Err("duplicate flag: --epoch".to_string());
                }
                let value = take_value(args, &mut index, "--epoch")?;
                epoch = Some(parse_u64_value("--epoch", &value)?);
            }
            "--window" => {
                if window.is_some() {
                    return Err("duplicate flag: --window".to_string());
                }
                let value = take_value(args, &mut index, "--window")?;
                window = Some(parse_u64_value("--window", &value)?);
            }
            "--after" => {
                if after.is_some() {
                    return Err("duplicate flag: --after".to_string());
                }
                let value = take_value(args, &mut index, "--after")?;
                after = Some(parse_u64_value("--after", &value)?);
            }
            "--timeout" => {
                if timeout_set {
                    return Err("duplicate flag: --timeout".to_string());
                }
                timeout_set = true;
                let value = take_value(args, &mut index, "--timeout")?;
                let parsed = parse_duration(&value)
                    .map_err(|error| format!("invalid --timeout: {error}"))?;
                if parsed > Duration::from_millis(MAX_TIMEOUT_MS) {
                    return Err(format!(
                        "invalid --timeout: exceeds maximum {MAX_TIMEOUT_MS}ms"
                    ));
                }
                timeout = parsed;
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
    Ok(RawWaitOptions {
        runtime_dir: common.runtime_dir().map(Path::to_path_buf),
        for_condition,
        transaction,
        epoch,
        window,
        after,
        timeout,
        json: common.json(),
        color: common.color(),
        no_animation: common.no_animation(),
        help: common.help(),
    })
}

fn build_condition(raw: &RawWaitOptions) -> Result<WaitCondition, String> {
    let for_value = raw
        .for_condition
        .as_deref()
        .ok_or_else(|| "--for CONDITION required".to_string())?;
    match for_value {
        "worker-confirmed" => {
            if raw.epoch.is_some() || raw.window.is_some() || raw.after.is_some() {
                return Err("--for worker-confirmed accepts only --transaction".to_string());
            }
            let txn = raw.transaction.ok_or_else(|| {
                "--transaction TXN required for --for worker-confirmed".to_string()
            })?;
            if txn == 0 {
                return Err("invalid --transaction: expected nonzero transaction id".to_string());
            }
            Ok(WaitCondition::WorkerConfirmed { txn })
        }
        "renderer-running" => {
            if raw.transaction.is_some() || raw.window.is_some() || raw.after.is_some() {
                return Err("--for renderer-running accepts only --epoch".to_string());
            }
            if raw.epoch == Some(0) {
                return Err("invalid --epoch: expected nonzero epoch".to_string());
            }
            Ok(WaitCondition::RendererRunning { epoch: raw.epoch })
        }
        "locked" | "unlocked" => {
            if raw.transaction.is_some()
                || raw.epoch.is_some()
                || raw.window.is_some()
                || raw.after.is_some()
            {
                return Err(format!("--for {for_value} accepts no condition flags"));
            }
            Ok(if for_value == "locked" {
                WaitCondition::Locked
            } else {
                WaitCondition::Unlocked
            })
        }
        "content-changed" => {
            if raw.transaction.is_some() || raw.epoch.is_some() {
                return Err("--for content-changed accepts only --window and --after".to_string());
            }
            let window_id = raw
                .window
                .ok_or_else(|| "--window ID required for --for content-changed".to_string())?;
            if window_id == 0 {
                return Err("invalid --window: expected nonzero window id".to_string());
            }
            let after = raw
                .after
                .ok_or_else(|| "--after GEN required for --for content-changed".to_string())?;
            Ok(WaitCondition::ContentChanged { window_id, after })
        }
        other => Err(format!(
            "invalid --for: expected worker-confirmed|renderer-running|locked|unlocked|content-changed (got {})",
            display_text(other, 32)
        )),
    }
}

fn field_u64(value: &JsonValue, key: &str) -> Option<u64> {
    value.field(key).and_then(JsonValue::as_u64)
}

fn field_bool(value: &JsonValue, key: &str) -> bool {
    value
        .field(key)
        .and_then(JsonValue::as_bool)
        .unwrap_or(false)
}

fn field_str<'a>(value: &'a JsonValue, key: &str) -> Option<&'a str> {
    value.field(key).and_then(JsonValue::as_str)
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum TxnObservation {
    Presented {
        seq: u64,
        txn: u64,
        scene_generation: Option<u64>,
        acked_scene_generation: Option<u64>,
        confirmation_level: Option<String>,
    },
    Superseded {
        seq: u64,
        txn: u64,
        scene_generation: Option<u64>,
        committed_layout_generation: Option<u64>,
        current_layout_generation: Option<u64>,
    },
    Rejected {
        seq: u64,
        txn: u64,
    },
}

fn match_transaction_event(event: &JsonValue, txn: u64) -> Option<TxnObservation> {
    let kind = field_str(event, "kind")?;
    let seq = field_u64(event, "seq").unwrap_or(0);
    match kind {
        "control_transaction_presented" => {
            if field_u64(event, "txn") == Some(txn)
                && field_str(event, "outcome") == Some("presented")
                && field_str(event, "confirmation_level") == Some("worker_confirmed")
            {
                Some(TxnObservation::Presented {
                    seq,
                    txn,
                    scene_generation: field_u64(event, "scene_generation"),
                    acked_scene_generation: field_u64(event, "acked_scene_generation"),
                    confirmation_level: Some("worker_confirmed".to_string()),
                })
            } else {
                None
            }
        }
        "control_transaction_presentation_superseded" => {
            if field_u64(event, "txn") == Some(txn) {
                Some(TxnObservation::Superseded {
                    seq,
                    txn,
                    scene_generation: field_u64(event, "scene_generation"),
                    committed_layout_generation: field_u64(event, "committed_layout_generation"),
                    current_layout_generation: field_u64(event, "current_layout_generation"),
                })
            } else {
                None
            }
        }
        "control_transaction" => {
            if field_u64(event, "txn") == Some(txn)
                && field_str(event, "outcome") == Some("rejected")
            {
                Some(TxnObservation::Rejected { seq, txn })
            } else {
                None
            }
        }
        _ => None,
    }
}

fn report_from_observation(observation: TxnObservation, elapsed_ms: u64) -> WaitReport {
    match observation {
        TxnObservation::Presented {
            seq,
            txn,
            scene_generation,
            acked_scene_generation,
            confirmation_level,
        } => WaitReport {
            ok: true,
            outcome: "worker-confirmed",
            fields: vec![
                ("seq", FieldValue::num(seq)),
                ("txn", FieldValue::num(txn)),
                ("scene_generation", FieldValue::maybe_num(scene_generation)),
                (
                    "acked_scene_generation",
                    FieldValue::maybe_num(acked_scene_generation),
                ),
                (
                    "confirmation_level",
                    FieldValue::maybe_text(confirmation_level.as_deref()),
                ),
            ],
            elapsed_ms,
            exit_code: 0,
        },
        TxnObservation::Superseded {
            seq,
            txn,
            scene_generation,
            committed_layout_generation,
            current_layout_generation,
        } => WaitReport {
            ok: false,
            outcome: "superseded",
            fields: vec![
                ("txn", FieldValue::num(txn)),
                ("scene_generation", FieldValue::maybe_num(scene_generation)),
                (
                    "committed_layout_generation",
                    FieldValue::maybe_num(committed_layout_generation),
                ),
                (
                    "current_layout_generation",
                    FieldValue::maybe_num(current_layout_generation),
                ),
                ("seq", FieldValue::num(seq)),
            ],
            elapsed_ms,
            exit_code: 2,
        },
        TxnObservation::Rejected { seq, txn } => WaitReport {
            ok: false,
            outcome: "rejected",
            fields: vec![("txn", FieldValue::num(txn)), ("seq", FieldValue::num(seq))],
            elapsed_ms,
            exit_code: 1,
        },
    }
}

fn resync_report(txn: u64, page: &JsonValue, elapsed_ms: u64) -> WaitReport {
    let mut fields = vec![("txn", FieldValue::num(txn))];
    for key in [
        "oldest_sequence",
        "newest_sequence",
        "missed",
        "dropped_total",
    ] {
        fields.push((key, FieldValue::maybe_num(field_u64(page, key))));
    }
    WaitReport {
        ok: false,
        outcome: "resync_required",
        fields,
        elapsed_ms,
        exit_code: 1,
    }
}

fn render_plain(report: &WaitReport, style: Option<&Style>) -> String {
    let color = style.filter(|style| style.color);
    let mut out = String::from("wait ");
    match color {
        Some(style) if report.ok => out.push_str(&style.green("ok=true")),
        Some(style) => out.push_str(&style.red("ok=false")),
        None if report.ok => out.push_str("ok=true"),
        None => out.push_str("ok=false"),
    }
    out.push_str(" outcome=");
    out.push_str(report.outcome);
    for (key, value) in &report.fields {
        out.push(' ');
        out.push_str(key);
        out.push('=');
        match value {
            FieldValue::Text(Some(text)) => out.push_str(text),
            FieldValue::Text(None) | FieldValue::Num(None) => out.push('-'),
            FieldValue::Num(Some(number)) => out.push_str(&number.to_string()),
        }
    }
    out.push_str(" elapsed_ms=");
    out.push_str(&report.elapsed_ms.to_string());
    out.push('\n');
    out
}

fn render_json(report: &WaitReport) -> String {
    let mut out = String::from("{\"ok\":");
    out.push_str(if report.ok { "true" } else { "false" });
    out.push_str(",\"op\":\"wait\",\"schema\":\"");
    out.push_str(WAIT_SCHEMA);
    out.push_str("\",\"outcome\":");
    push_json_string(&mut out, report.outcome);
    for (key, value) in &report.fields {
        out.push(',');
        push_json_string(&mut out, key);
        out.push(':');
        match value {
            FieldValue::Text(Some(text)) => push_json_string(&mut out, text),
            FieldValue::Text(None) | FieldValue::Num(None) => out.push_str("null"),
            FieldValue::Num(Some(number)) => push_json_u64(&mut out, key, *number),
        }
    }
    out.push_str(",\"elapsed_ms\":");
    push_json_u64(&mut out, "elapsed_ms", report.elapsed_ms);
    out.push_str("}\n");
    out
}

fn elapsed_ms(start: Instant) -> u64 {
    u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX)
}

pub(super) fn next_poll_delay(now: Instant, deadline: Instant) -> Option<Duration> {
    if now >= deadline {
        None
    } else {
        Some(deadline.saturating_duration_since(now).min(POLL_INTERVAL))
    }
}

enum PollState<O> {
    Pending,
    Done(O),
}

enum LoopResult<O> {
    Done(O),
    TimedOut,
}

fn clear_spinner(shown_len: usize) {
    if shown_len == 0 {
        return;
    }
    let mut stdout = std::io::stdout();
    let _ = write!(stdout, "\r{}\r", " ".repeat(shown_len));
    let _ = stdout.flush();
}

fn run_wait_loop<O, F>(
    start: Instant,
    timeout: Duration,
    spinner_enabled: bool,
    mut step: F,
) -> Result<LoopResult<O>, String>
where
    F: FnMut() -> Result<PollState<O>, String>,
{
    let deadline = start + timeout;
    let mut spinner = Spinner::new(spinner_enabled);
    spinner.start();
    let mut last_frame: Option<&'static str> = None;
    let mut shown_len = 0usize;
    loop {
        let state = match step() {
            Ok(state) => state,
            Err(error) => {
                spinner.stop();
                clear_spinner(shown_len);
                return Err(error);
            }
        };
        if let PollState::Done(outcome) = state {
            spinner.stop();
            clear_spinner(shown_len);
            return Ok(LoopResult::Done(outcome));
        }
        let now = Instant::now();
        if now >= deadline {
            spinner.stop();
            clear_spinner(shown_len);
            return Ok(LoopResult::TimedOut);
        }
        if spinner_enabled {
            let elapsed = now.duration_since(start);
            if let Some(frame) = spinner.frame(elapsed) {
                if last_frame != Some(frame) {
                    let mut stdout = std::io::stdout();
                    let _ = write!(stdout, "\r{frame}");
                    let _ = stdout.flush();
                    last_frame = Some(frame);
                    shown_len = frame.len();
                }
            }
        }
        if let Some(delay) = next_poll_delay(now, deadline) {
            if !delay.is_zero() {
                std::thread::sleep(delay);
            }
        }
    }
}

fn request_events_page(runtime_dir: &Path, since: u64) -> Result<JsonValue, String> {
    control_value(runtime_dir, &ControlCommand::Events { since })
}

enum TxnPoll {
    Txn(TxnObservation),
    Resync(JsonValue),
}

fn wait_worker_confirmed(
    runtime_dir: &Path,
    txn: u64,
    timeout: Duration,
    spinner_enabled: bool,
) -> Result<WaitReport, String> {
    let start = Instant::now();
    let first = request_events_page(runtime_dir, 0)?;
    let oldest = field_u64(&first, "oldest_sequence").unwrap_or(0);
    let scan_start = oldest.saturating_sub(1);
    let mut newest_seen = field_u64(&first, "newest_sequence").unwrap_or(0);
    let mut scan_cursor = scan_start;
    let mut pages = 0usize;
    let mut events_seen = 0usize;
    let mut found: Option<TxnObservation> = None;
    loop {
        if pages >= MAX_PAGES {
            return Err("control events scan exceeded page bound".to_string());
        }
        let request_since = scan_cursor;
        let page = if pages == 0 && scan_start == 0 {
            first.clone()
        } else {
            request_events_page(runtime_dir, request_since)?
        };
        pages += 1;
        newest_seen = newest_seen.max(field_u64(&page, "newest_sequence").unwrap_or(0));
        let mut page_last = request_since;
        if let Some(events) = page.field("events").and_then(JsonValue::as_array) {
            for event in events {
                events_seen += 1;
                if events_seen > MAX_EVENTS {
                    return Err("control events scan exceeded event bound".to_string());
                }
                let seq = field_u64(event, "seq").unwrap_or(0);
                if seq <= page_last {
                    continue;
                }
                page_last = seq;
                if let Some(observation) = match_transaction_event(event, txn) {
                    found = Some(observation);
                    break;
                }
            }
        }
        scan_cursor = page_last;
        if found.is_some() {
            break;
        }
        if !field_bool(&page, "has_more") {
            break;
        }
        if page_last <= request_since {
            return Err("control events scan did not advance".to_string());
        }
    }
    if let Some(observation) = found {
        return Ok(report_from_observation(observation, elapsed_ms(start)));
    }
    let mut poll_cursor = scan_cursor.max(newest_seen);
    let loop_result = run_wait_loop(start, timeout, spinner_enabled, || {
        let mut pages = 0usize;
        let mut events_seen = 0usize;
        loop {
            if pages >= MAX_PAGES {
                return Err("control events poll exceeded page bound".to_string());
            }
            let page = request_events_page(runtime_dir, poll_cursor)?;
            pages += 1;
            let mut page_last = poll_cursor;
            if let Some(events) = page.field("events").and_then(JsonValue::as_array) {
                for event in events {
                    events_seen += 1;
                    if events_seen > MAX_EVENTS {
                        return Err("control events poll exceeded event bound".to_string());
                    }
                    let seq = field_u64(event, "seq").unwrap_or(0);
                    if seq <= page_last {
                        continue;
                    }
                    page_last = seq;
                    if let Some(observation) = match_transaction_event(event, txn) {
                        poll_cursor = page_last;
                        return Ok(PollState::Done(TxnPoll::Txn(observation)));
                    }
                }
            }
            poll_cursor = page_last.max(poll_cursor);
            let resync = field_bool(&page, "resync_required");
            let missed = field_u64(&page, "missed").unwrap_or(0);
            let has_more = field_bool(&page, "has_more");
            if resync || (missed > 0 && !has_more) {
                return Ok(PollState::Done(TxnPoll::Resync(page)));
            }
            if !has_more {
                return Ok(PollState::Pending);
            }
        }
    })?;
    let elapsed = elapsed_ms(start);
    match loop_result {
        LoopResult::Done(TxnPoll::Txn(observation)) => {
            Ok(report_from_observation(observation, elapsed))
        }
        LoopResult::Done(TxnPoll::Resync(page)) => Ok(resync_report(txn, &page, elapsed)),
        LoopResult::TimedOut => Ok(WaitReport {
            ok: false,
            outcome: "timeout",
            fields: vec![
                ("txn", FieldValue::num(txn)),
                ("reason", FieldValue::text("deadline")),
            ],
            elapsed_ms: elapsed,
            exit_code: 124,
        }),
    }
}

fn wait_renderer_running(
    runtime_dir: &Path,
    want_epoch: Option<u64>,
    timeout: Duration,
    spinner_enabled: bool,
) -> Result<WaitReport, String> {
    let start = Instant::now();
    let mut last_phase: Option<String> = None;
    let mut last_epoch: Option<u64> = None;
    let mut last_presenter: Option<String> = None;
    let loop_result = run_wait_loop(start, timeout, spinner_enabled, || {
        let value = control_value(
            runtime_dir,
            &ControlCommand::Inspect {
                target: InspectTarget::Renderer,
            },
        )?;
        let phase = field_str(&value, "worker_phase").map(|text| display_text(text, 96));
        let epoch = field_u64(&value, "worker_epoch");
        let presenter = field_str(&value, "worker_presenter").map(|text| display_text(text, 96));
        let epoch_ok = match want_epoch {
            Some(want) => epoch.unwrap_or(0) >= want,
            None => true,
        };
        if phase.as_deref() == Some("running") && epoch_ok {
            Ok(PollState::Done((phase, epoch, presenter)))
        } else {
            last_phase = phase;
            last_epoch = epoch;
            last_presenter = presenter;
            Ok(PollState::Pending)
        }
    })?;
    let elapsed = elapsed_ms(start);
    match loop_result {
        LoopResult::Done((phase, epoch, presenter)) => Ok(WaitReport {
            ok: true,
            outcome: "renderer-running",
            fields: vec![
                ("worker_phase", FieldValue::maybe_text(phase.as_deref())),
                ("worker_epoch", FieldValue::maybe_num(epoch)),
                (
                    "worker_presenter",
                    FieldValue::maybe_text(presenter.as_deref()),
                ),
            ],
            elapsed_ms: elapsed,
            exit_code: 0,
        }),
        LoopResult::TimedOut => Ok(WaitReport {
            ok: false,
            outcome: "timeout",
            fields: vec![
                (
                    "worker_phase",
                    FieldValue::maybe_text(last_phase.as_deref()),
                ),
                ("worker_epoch", FieldValue::maybe_num(last_epoch)),
                (
                    "worker_presenter",
                    FieldValue::maybe_text(last_presenter.as_deref()),
                ),
                ("reason", FieldValue::text("deadline")),
            ],
            elapsed_ms: elapsed,
            exit_code: 124,
        }),
    }
}

fn wait_lock_state(
    runtime_dir: &Path,
    want_locked: bool,
    timeout: Duration,
    spinner_enabled: bool,
) -> Result<WaitReport, String> {
    let start = Instant::now();
    let mut last_phase: Option<String> = None;
    let mut last_locked: Option<u64> = None;
    let loop_result = run_wait_loop(start, timeout, spinner_enabled, || {
        let status = pikes::ctl::status(runtime_dir)
            .map_err(|error| format!("ctl status failed: {error}"))?;
        let lock_phase = status
            .get("lock_phase")
            .map(|value| display_text(value, 96));
        let locked_raw = status.get("locked").map(String::as_str);
        let locked_num = locked_raw.and_then(|value| value.parse::<u64>().ok());
        let phase_unlocked = lock_phase.as_deref() == Some("unlocked");
        let is_locked = locked_raw == Some("1") || !phase_unlocked;
        let satisfied = if want_locked {
            is_locked
        } else {
            phase_unlocked && locked_raw == Some("0")
        };
        if satisfied {
            Ok(PollState::Done((lock_phase, locked_num)))
        } else {
            last_phase = lock_phase;
            last_locked = locked_num;
            Ok(PollState::Pending)
        }
    })?;
    let elapsed = elapsed_ms(start);
    let outcome = if want_locked { "locked" } else { "unlocked" };
    match loop_result {
        LoopResult::Done((phase, locked)) => Ok(WaitReport {
            ok: true,
            outcome,
            fields: vec![
                ("lock_phase", FieldValue::maybe_text(phase.as_deref())),
                ("locked", FieldValue::maybe_num(locked)),
            ],
            elapsed_ms: elapsed,
            exit_code: 0,
        }),
        LoopResult::TimedOut => Ok(WaitReport {
            ok: false,
            outcome: "timeout",
            fields: vec![
                ("lock_phase", FieldValue::maybe_text(last_phase.as_deref())),
                ("locked", FieldValue::maybe_num(last_locked)),
                ("reason", FieldValue::text("deadline")),
            ],
            elapsed_ms: elapsed,
            exit_code: 124,
        }),
    }
}

fn wait_content_changed(
    runtime_dir: &Path,
    window_id: u64,
    after: u64,
    timeout: Duration,
    spinner_enabled: bool,
) -> Result<WaitReport, String> {
    let start = Instant::now();
    let mut last_scene_generation: Option<u64> = None;
    let loop_result = run_wait_loop(start, timeout, spinner_enabled, || {
        let value = control_value(
            runtime_dir,
            &ControlCommand::Inspect {
                target: InspectTarget::Workspace,
            },
        )?;
        let mut seen: Option<u64> = None;
        if let Some(windows) = value.field("windows").and_then(JsonValue::as_array) {
            for window in windows {
                if field_u64(window, "window_id") == Some(window_id) {
                    seen = Some(field_u64(window, "scene_generation").unwrap_or(0));
                    break;
                }
            }
        }
        if let Some(generation) = seen {
            last_scene_generation = Some(generation);
            if generation > after {
                return Ok(PollState::Done((window_id, generation, after)));
            }
        }
        Ok(PollState::Pending)
    })?;
    let elapsed = elapsed_ms(start);
    match loop_result {
        LoopResult::Done((window_id, scene_generation, after)) => Ok(WaitReport {
            ok: true,
            outcome: "content-changed",
            fields: vec![
                ("window_id", FieldValue::num(window_id)),
                ("scene_generation", FieldValue::num(scene_generation)),
                ("after", FieldValue::num(after)),
            ],
            elapsed_ms: elapsed,
            exit_code: 0,
        }),
        LoopResult::TimedOut => Ok(WaitReport {
            ok: false,
            outcome: "timeout",
            fields: vec![
                ("window_id", FieldValue::num(window_id)),
                ("after", FieldValue::num(after)),
                (
                    "last_scene_generation",
                    FieldValue::maybe_num(last_scene_generation),
                ),
                ("reason", FieldValue::text("deadline")),
            ],
            elapsed_ms: elapsed,
            exit_code: 124,
        }),
    }
}

pub(super) fn run_wait(args: &[String]) -> Result<CliOutput, String> {
    let raw = parse_wait_options(args)?;
    if raw.help {
        return Ok(CliOutput {
            text: WAIT_USAGE.to_string(),
            exit_code: 0,
        });
    }
    let runtime_dir = resolve_runtime_dir(raw.runtime_dir.as_deref())?;
    let condition = build_condition(&raw)?;
    let (style, stdout_is_tty) = resolve_style(raw.color, raw.no_animation);
    let spinner_enabled = !raw.json && stdout_is_tty && style.animation;
    let report = match condition {
        WaitCondition::WorkerConfirmed { txn } => {
            wait_worker_confirmed(&runtime_dir, txn, raw.timeout, spinner_enabled)?
        }
        WaitCondition::RendererRunning { epoch } => {
            wait_renderer_running(&runtime_dir, epoch, raw.timeout, spinner_enabled)?
        }
        WaitCondition::Locked => wait_lock_state(&runtime_dir, true, raw.timeout, spinner_enabled)?,
        WaitCondition::Unlocked => {
            wait_lock_state(&runtime_dir, false, raw.timeout, spinner_enabled)?
        }
        WaitCondition::ContentChanged { window_id, after } => {
            wait_content_changed(&runtime_dir, window_id, after, raw.timeout, spinner_enabled)?
        }
    };
    let text = if raw.json {
        render_json(&report)
    } else {
        render_plain(&report, Some(&style))
    };
    Ok(CliOutput {
        text,
        exit_code: report.exit_code,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use pikes::core::control::parse_json;

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_string()).collect()
    }

    fn event(json: &str) -> JsonValue {
        parse_json(json, 16 * 1024).expect("synthetic event JSON")
    }

    #[test]
    fn options_validate_conditions_and_reject_unrelated_flags() {
        let raw = parse_wait_options(&args(&[
            "--runtime-dir",
            "/tmp/run",
            "--for",
            "worker-confirmed",
            "--transaction",
            "7",
        ]))
        .expect("valid worker-confirmed");
        assert_eq!(raw.timeout, Duration::from_millis(5_000));
        assert_eq!(
            build_condition(&raw).expect("condition"),
            WaitCondition::WorkerConfirmed { txn: 7 }
        );

        let raw = parse_wait_options(&args(&[
            "--runtime-dir",
            "/tmp/run",
            "--for",
            "renderer-running",
            "--epoch",
            "2",
            "--timeout",
            "3s",
        ]))
        .expect("valid renderer");
        assert_eq!(raw.timeout, Duration::from_secs(3));
        assert_eq!(
            build_condition(&raw).expect("condition"),
            WaitCondition::RendererRunning { epoch: Some(2) }
        );
        let raw = parse_wait_options(&args(&[
            "--runtime-dir",
            "/tmp/run",
            "--for",
            "renderer-running",
        ]))
        .expect("renderer default epoch");
        assert_eq!(
            build_condition(&raw).expect("condition"),
            WaitCondition::RendererRunning { epoch: None }
        );

        for (name, expected) in [
            ("locked", WaitCondition::Locked),
            ("unlocked", WaitCondition::Unlocked),
        ] {
            let raw = parse_wait_options(&args(&["--runtime-dir", "/tmp/run", "--for", name]))
                .expect("lock condition");
            assert_eq!(build_condition(&raw).expect("condition"), expected);
        }

        let raw = parse_wait_options(&args(&[
            "--runtime-dir",
            "/tmp/run",
            "--for",
            "content-changed",
            "--window",
            "5",
            "--after",
            "0",
        ]))
        .expect("content condition");
        assert_eq!(
            build_condition(&raw).expect("condition"),
            WaitCondition::ContentChanged {
                window_id: 5,
                after: 0
            }
        );

        for (input, needle) in [
            (&["--for"][..], "missing value for --for"),
            (
                &["--for", "worker-confirmed"][..],
                "--transaction TXN required",
            ),
            (
                &["--for", "worker-confirmed", "--transaction", "0"][..],
                "invalid --transaction",
            ),
            (
                &[
                    "--for",
                    "worker-confirmed",
                    "--transaction",
                    "1",
                    "--epoch",
                    "2",
                ][..],
                "accepts only --transaction",
            ),
            (
                &["--for", "renderer-running", "--epoch", "0"][..],
                "invalid --epoch",
            ),
            (
                &["--for", "renderer-running", "--transaction", "1"][..],
                "accepts only --epoch",
            ),
            (
                &["--for", "locked", "--epoch", "2"][..],
                "accepts no condition flags",
            ),
            (&["--for", "content-changed"][..], "--window ID required"),
            (
                &["--for", "content-changed", "--window", "0", "--after", "1"][..],
                "invalid --window",
            ),
            (
                &["--for", "content-changed", "--window", "4"][..],
                "--after GEN required",
            ),
            (&["--for", "bogus"][..], "invalid --for"),
            (
                &["--for", "locked", "--for", "locked"][..],
                "duplicate flag: --for",
            ),
            (
                &[
                    "--for",
                    "locked",
                    "--transaction",
                    "1",
                    "--transaction",
                    "2",
                ][..],
                "duplicate flag: --transaction",
            ),
            (&["--bogus"][..], "unknown argument: --bogus"),
            (&["extra"][..], "unexpected positional argument: extra"),
        ] {
            let mut full = vec!["--runtime-dir".to_string(), "/tmp/run".to_string()];
            full.extend(args(input));
            let error = match parse_wait_options(&full) {
                Ok(raw) => build_condition(&raw).expect_err("condition must fail"),
                Err(error) => error,
            };
            assert!(
                error.contains(needle),
                "input {input:?}: error {error:?} missing {needle:?}"
            );
        }
    }

    #[test]
    fn timeout_duration_is_strict_and_bounded() {
        for (value, expected) in [
            ("1ms", Duration::from_millis(1)),
            ("250ms", Duration::from_millis(250)),
            ("2s", Duration::from_secs(2)),
            ("5m", Duration::from_secs(300)),
        ] {
            let raw = parse_wait_options(&args(&[
                "--runtime-dir",
                "/tmp/run",
                "--for",
                "locked",
                "--timeout",
                value,
            ]))
            .unwrap_or_else(|error| panic!("timeout {value}: {error}"));
            assert_eq!(raw.timeout, expected);
        }
        for (value, needle) in [
            ("0ms", "invalid --timeout"),
            ("0s", "must be at least 1ms"),
            ("-1s", "invalid --timeout"),
            ("1h", "invalid --timeout"),
            ("301s", "exceeds maximum 300000ms"),
            ("300001ms", "exceeds maximum 300000ms"),
            ("6m", "exceeds maximum 300000ms"),
            ("1.5s", "invalid --timeout"),
        ] {
            let error = parse_wait_options(&args(&[
                "--runtime-dir",
                "/tmp/run",
                "--for",
                "locked",
                "--timeout",
                value,
            ]))
            .expect_err("invalid timeout")
            .to_string();
            assert!(
                error.contains(needle),
                "timeout {value}: error {error:?} missing {needle:?}"
            );
        }
        let duplicate = parse_wait_options(&args(&[
            "--runtime-dir",
            "/tmp/run",
            "--for",
            "locked",
            "--timeout",
            "1s",
            "--timeout",
            "2s",
        ]))
        .expect_err("duplicate timeout")
        .to_string();
        assert!(duplicate.contains("duplicate flag: --timeout"));
    }

    #[test]
    fn event_matching_distinguishes_presented_superseded_rejected_and_waiting() {
        let presented = event(
            r#"{"seq":11,"kind":"control_transaction_presented","txn":7,"outcome":"presented","scene_generation":3,"acked_scene_generation":4,"confirmation_level":"worker_confirmed"}"#,
        );
        assert_eq!(
            match_transaction_event(&presented, 7),
            Some(TxnObservation::Presented {
                seq: 11,
                txn: 7,
                scene_generation: Some(3),
                acked_scene_generation: Some(4),
                confirmation_level: Some("worker_confirmed".to_string()),
            })
        );
        assert!(match_transaction_event(&presented, 8).is_none());

        let accepted_only = event(
            r#"{"seq":12,"kind":"control_transaction_presented","txn":7,"outcome":"presented","scene_generation":3,"confirmation_level":"accepted"}"#,
        );
        assert!(match_transaction_event(&accepted_only, 7).is_none());

        let applied = event(
            r#"{"seq":13,"kind":"control_transaction","txn":7,"outcome":"applied","confirmation_level":"accepted"}"#,
        );
        assert!(match_transaction_event(&applied, 7).is_none());

        let rejected =
            event(r#"{"seq":14,"kind":"control_transaction","txn":7,"outcome":"rejected"}"#);
        assert_eq!(
            match_transaction_event(&rejected, 7),
            Some(TxnObservation::Rejected { seq: 14, txn: 7 })
        );

        let superseded = event(
            r#"{"seq":15,"kind":"control_transaction_presentation_superseded","txn":7,"outcome":"presentation_superseded","scene_generation":3,"committed_layout_generation":4,"current_layout_generation":5}"#,
        );
        assert_eq!(
            match_transaction_event(&superseded, 7),
            Some(TxnObservation::Superseded {
                seq: 15,
                txn: 7,
                scene_generation: Some(3),
                committed_layout_generation: Some(4),
                current_layout_generation: Some(5),
            })
        );
        assert!(match_transaction_event(&superseded, 9).is_none());

        let unrelated = event(r#"{"seq":16,"kind":"session_lock","event":"locked"}"#);
        assert!(match_transaction_event(&unrelated, 7).is_none());
    }

    #[test]
    fn output_shape_is_fixed_ordered_and_timeout_is_not_a_failure() {
        let report = WaitReport {
            ok: true,
            outcome: "worker-confirmed",
            fields: vec![
                ("seq", FieldValue::num(11)),
                ("txn", FieldValue::num(7)),
                ("scene_generation", FieldValue::maybe_num(Some(3))),
                ("acked_scene_generation", FieldValue::maybe_num(Some(4))),
                (
                    "confirmation_level",
                    FieldValue::maybe_text(Some("worker_confirmed")),
                ),
            ],
            elapsed_ms: 12,
            exit_code: 0,
        };
        let plain = render_plain(&report, None);
        assert_eq!(
            plain,
            "wait ok=true outcome=worker-confirmed seq=11 txn=7 scene_generation=3 acked_scene_generation=4 confirmation_level=worker_confirmed elapsed_ms=12\n"
        );
        assert!(!plain.contains('\x1b'));
        let json = render_json(&report);
        assert!(json.ends_with('\n'));
        assert!(!json.contains('\x1b'));
        let parsed = parse_json(json.trim_end(), 4096).expect("wait JSON");
        assert_eq!(parsed.field("ok").and_then(JsonValue::as_bool), Some(true));
        assert_eq!(parsed.field("op").and_then(JsonValue::as_str), Some("wait"));
        assert_eq!(
            parsed.field("schema").and_then(JsonValue::as_str),
            Some("pikes-wait/1")
        );
        assert_eq!(
            parsed.field("outcome").and_then(JsonValue::as_str),
            Some("worker-confirmed")
        );
        assert_eq!(parsed.field("txn").and_then(JsonValue::as_u64), Some(7));
        assert_eq!(
            parsed
                .field("confirmation_level")
                .and_then(JsonValue::as_str),
            Some("worker_confirmed")
        );
        assert_eq!(
            parsed.field("elapsed_ms").and_then(JsonValue::as_u64),
            Some(12)
        );

        let colored = Style::resolve(ColorChoice::Always, false, Some("xterm"), None, false);
        assert!(render_plain(&report, Some(&colored)).contains("\x1b["));

        let timeout = WaitReport {
            ok: false,
            outcome: "timeout",
            fields: vec![
                ("txn", FieldValue::num(7)),
                ("reason", FieldValue::text("deadline")),
            ],
            elapsed_ms: 50,
            exit_code: 124,
        };
        assert_eq!(
            render_plain(&timeout, None),
            "wait ok=false outcome=timeout txn=7 reason=deadline elapsed_ms=50\n"
        );
        assert_eq!(timeout.exit_code, 124);

        let superseded = report_from_observation(
            TxnObservation::Superseded {
                seq: 15,
                txn: 7,
                scene_generation: Some(3),
                committed_layout_generation: Some(4),
                current_layout_generation: Some(5),
            },
            20,
        );
        assert!(!superseded.ok);
        assert_eq!(superseded.outcome, "superseded");
        assert_eq!(superseded.exit_code, 2);

        let rejected = report_from_observation(TxnObservation::Rejected { seq: 14, txn: 7 }, 20);
        assert_eq!(rejected.exit_code, 1);

        let page =
            event(r#"{"oldest_sequence":4,"newest_sequence":9,"missed":2,"dropped_total":3}"#);
        let resync = resync_report(7, &page, 30);
        assert_eq!(resync.outcome, "resync_required");
        assert_eq!(resync.exit_code, 1);
        assert!(!resync.ok);
    }

    #[test]
    fn poll_scheduling_is_capped_and_expires_at_deadline() {
        let now = Instant::now();
        let deadline = now + Duration::from_millis(200);
        assert_eq!(
            next_poll_delay(now, deadline),
            Some(Duration::from_millis(50))
        );
        let near = deadline - Duration::from_millis(20);
        assert_eq!(
            next_poll_delay(near, deadline),
            Some(Duration::from_millis(20))
        );
        assert_eq!(next_poll_delay(deadline, deadline), None);
        assert_eq!(
            next_poll_delay(deadline + Duration::from_millis(1), deadline),
            None
        );
    }
}
