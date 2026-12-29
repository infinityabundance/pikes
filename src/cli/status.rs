//! Client-derived `pikes status` presentation.
//!
//! The authority `status` control response remains the canonical source. This
//! module selects a closed subset, derives a fail-closed health label and
//! renders plain key=value, compact JSON (`pikes-status/1`, a client-side
//! convenience schema, not the canonical authority control schema) or a
//! bounded interactive layout. Missing numeric fields render as `-` (plain)
//! or `null` (JSON); no value is fabricated.

use std::collections::BTreeMap;

use pikes::core::control::{push_json_string, push_json_u64};

use super::style::{display_text, Style};

pub const STATUS_SCHEMA: &str = "pikes-status/1";
const LABEL_MAX_BYTES: usize = 96;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Health {
    Operational,
    Starting,
    Recovering,
    Degraded,
    Locked,
    Unknown,
}

impl Health {
    pub fn label(self) -> &'static str {
        match self {
            Self::Operational => "operational",
            Self::Starting => "starting",
            Self::Recovering => "recovering",
            Self::Degraded => "degraded",
            Self::Locked => "locked",
            Self::Unknown => "unknown",
        }
    }

    pub fn summary(self) -> &'static str {
        match self {
            Self::Operational => "Session healthy",
            Self::Starting => "Session starting",
            Self::Recovering => "Session recovering",
            Self::Degraded => "Session degraded",
            Self::Locked => "Session locked",
            Self::Unknown => "Session unknown",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatusReport {
    pub health: Health,
    pub phase: Option<String>,
    pub presenter: Option<String>,
    pub worker_presenter: Option<String>,
    pub presenter_preferred: Option<String>,
    pub worker_epoch: Option<u64>,
    pub workspace: Option<u64>,
    pub workspace_count: Option<u64>,
    pub wm_enabled: Option<u64>,
    pub wm_windows: Option<u64>,
    pub lock_phase: Option<String>,
    pub locked: Option<u64>,
    pub presentation_confirmation_level: Option<String>,
    pub presentation_worker_confirmed: Option<u64>,
    pub presentation_parent_acknowledged: Option<u64>,
    pub presentation_physical_presentation_confirmed: Option<u64>,
    pub restarts: Option<u64>,
    pub active_connections: Option<u64>,
    pub accepted_connections: Option<u64>,
    pub restoring: Option<u64>,
    pub last_detect_us: Option<u64>,
    pub last_recover_us: Option<u64>,
    pub authority_session_id: Option<String>,
    pub layout_generation: Option<u64>,
    pub scene_generation: Option<u64>,
    pub scene_acked_generation: Option<u64>,
}

impl StatusReport {
    pub fn from_status(status: &BTreeMap<String, String>) -> Self {
        Self {
            health: classify_health(status),
            phase: text_field(status, "phase"),
            presenter: text_field(status, "presenter"),
            worker_presenter: text_field(status, "worker_presenter"),
            presenter_preferred: text_field(status, "presenter_preferred"),
            worker_epoch: u64_field(status, "epoch"),
            workspace: u64_field(status, "workspace"),
            workspace_count: u64_field(status, "workspace_count"),
            wm_enabled: u64_field(status, "wm_enabled"),
            wm_windows: u64_field(status, "wm_windows"),
            lock_phase: text_field(status, "lock_phase"),
            locked: u64_field(status, "locked"),
            presentation_confirmation_level: text_field(status, "presentation_confirmation_level"),
            presentation_worker_confirmed: u64_field(status, "presentation_worker_confirmed"),
            presentation_parent_acknowledged: u64_field(status, "presentation_parent_acknowledged"),
            presentation_physical_presentation_confirmed: u64_field(
                status,
                "presentation_physical_presentation_confirmed",
            ),
            restarts: u64_field(status, "restarts"),
            active_connections: u64_field(status, "active_connections"),
            accepted_connections: u64_field(status, "accepted_connections"),
            restoring: u64_field(status, "restoring"),
            last_detect_us: u64_field(status, "last_detect_us"),
            last_recover_us: u64_field(status, "last_recover_us"),
            authority_session_id: text_field(status, "authority_session_id"),
            layout_generation: u64_field(status, "layout_generation"),
            scene_generation: u64_field(status, "scene_generation"),
            scene_acked_generation: u64_field(status, "scene_acked_generation"),
        }
    }
}

/// Classify health fail-closed: a missing/unknown lock state is treated as
/// locked so an incomplete response never claims the session is healthy.
pub fn classify_health(status: &BTreeMap<String, String>) -> Health {
    let locked_flag = status.get("locked").is_some_and(|value| value == "1");
    let lock_phase_not_unlocked = status.get("lock_phase").map(String::as_str) != Some("unlocked");
    if locked_flag || lock_phase_not_unlocked {
        return Health::Locked;
    }
    let phase = status.get("phase").map(String::as_str);
    if phase == Some("degraded")
        || status
            .get("presenter_closed")
            .is_some_and(|value| value == "1")
    {
        return Health::Degraded;
    }
    if phase == Some("starting") {
        return Health::Starting;
    }
    if phase == Some("recovering") || status.get("restoring").is_some_and(|value| value == "1") {
        return Health::Recovering;
    }
    if phase == Some("running") {
        return Health::Operational;
    }
    Health::Unknown
}

fn text_field(status: &BTreeMap<String, String>, key: &str) -> Option<String> {
    status
        .get(key)
        .map(|value| display_text(value, LABEL_MAX_BYTES))
}

fn u64_field(status: &BTreeMap<String, String>, key: &str) -> Option<u64> {
    status.get(key).and_then(|value| value.parse::<u64>().ok())
}

pub fn render_plain(report: &StatusReport) -> String {
    render_plain_named(report, "status")
}

pub fn render_plain_named(report: &StatusReport, name: &str) -> String {
    let mut out = format!("{name} ok=true");
    push_text(&mut out, "health", Some(report.health.label()));
    push_text(&mut out, "phase", report.phase.as_deref());
    push_text(&mut out, "presenter", report.presenter.as_deref());
    push_text(
        &mut out,
        "worker_presenter",
        report.worker_presenter.as_deref(),
    );
    push_text(
        &mut out,
        "presenter_preferred",
        report.presenter_preferred.as_deref(),
    );
    push_num(&mut out, "worker_epoch", report.worker_epoch);
    push_num(&mut out, "workspace", report.workspace);
    push_num(&mut out, "workspace_count", report.workspace_count);
    push_num(&mut out, "wm_enabled", report.wm_enabled);
    push_num(&mut out, "wm_windows", report.wm_windows);
    push_text(&mut out, "lock_phase", report.lock_phase.as_deref());
    push_num(&mut out, "locked", report.locked);
    push_text(
        &mut out,
        "presentation_confirmation_level",
        report.presentation_confirmation_level.as_deref(),
    );
    push_num(
        &mut out,
        "presentation_worker_confirmed",
        report.presentation_worker_confirmed,
    );
    push_num(
        &mut out,
        "presentation_parent_acknowledged",
        report.presentation_parent_acknowledged,
    );
    push_num(
        &mut out,
        "presentation_physical_presentation_confirmed",
        report.presentation_physical_presentation_confirmed,
    );
    push_num(&mut out, "restarts", report.restarts);
    push_num(&mut out, "active_connections", report.active_connections);
    push_num(
        &mut out,
        "accepted_connections",
        report.accepted_connections,
    );
    push_num(&mut out, "restoring", report.restoring);
    push_num(&mut out, "last_detect_us", report.last_detect_us);
    push_num(&mut out, "last_recover_us", report.last_recover_us);
    push_text(
        &mut out,
        "authority_session_id",
        report.authority_session_id.as_deref(),
    );
    push_num(&mut out, "layout_generation", report.layout_generation);
    push_num(&mut out, "scene_generation", report.scene_generation);
    push_num(
        &mut out,
        "scene_acked_generation",
        report.scene_acked_generation,
    );
    out.push('\n');
    out
}

fn push_text(out: &mut String, key: &str, value: Option<&str>) {
    out.push(' ');
    out.push_str(key);
    out.push('=');
    out.push_str(value.unwrap_or("-"));
}

fn push_num(out: &mut String, key: &str, value: Option<u64>) {
    out.push(' ');
    out.push_str(key);
    out.push('=');
    match value {
        Some(number) => out.push_str(&number.to_string()),
        None => out.push('-'),
    }
}

pub fn render_json(report: &StatusReport) -> String {
    render_json_named(report, "status", STATUS_SCHEMA)
}

pub fn render_json_named(report: &StatusReport, op: &str, schema: &str) -> String {
    let mut out = String::from("{\"ok\":true,\"op\":");
    push_json_string(&mut out, op);
    out.push_str(",\"schema\":");
    push_json_string(&mut out, schema);
    push_json_text(&mut out, "health", Some(report.health.label()));
    push_json_text(&mut out, "phase", report.phase.as_deref());
    push_json_text(&mut out, "presenter", report.presenter.as_deref());
    push_json_text(
        &mut out,
        "worker_presenter",
        report.worker_presenter.as_deref(),
    );
    push_json_text(
        &mut out,
        "presenter_preferred",
        report.presenter_preferred.as_deref(),
    );
    push_json_num(&mut out, "worker_epoch", report.worker_epoch);
    push_json_num(&mut out, "workspace", report.workspace);
    push_json_num(&mut out, "workspace_count", report.workspace_count);
    push_json_num(&mut out, "wm_enabled", report.wm_enabled);
    push_json_num(&mut out, "wm_windows", report.wm_windows);
    push_json_text(&mut out, "lock_phase", report.lock_phase.as_deref());
    push_json_num(&mut out, "locked", report.locked);
    push_json_text(
        &mut out,
        "presentation_confirmation_level",
        report.presentation_confirmation_level.as_deref(),
    );
    push_json_num(
        &mut out,
        "presentation_worker_confirmed",
        report.presentation_worker_confirmed,
    );
    push_json_num(
        &mut out,
        "presentation_parent_acknowledged",
        report.presentation_parent_acknowledged,
    );
    push_json_num(
        &mut out,
        "presentation_physical_presentation_confirmed",
        report.presentation_physical_presentation_confirmed,
    );
    push_json_num(&mut out, "restarts", report.restarts);
    push_json_num(&mut out, "active_connections", report.active_connections);
    push_json_num(
        &mut out,
        "accepted_connections",
        report.accepted_connections,
    );
    push_json_num(&mut out, "restoring", report.restoring);
    push_json_num(&mut out, "last_detect_us", report.last_detect_us);
    push_json_num(&mut out, "last_recover_us", report.last_recover_us);
    push_json_text(
        &mut out,
        "authority_session_id",
        report.authority_session_id.as_deref(),
    );
    push_json_num(&mut out, "layout_generation", report.layout_generation);
    push_json_num(&mut out, "scene_generation", report.scene_generation);
    push_json_num(
        &mut out,
        "scene_acked_generation",
        report.scene_acked_generation,
    );
    out.push_str("}\n");
    out
}

fn push_json_key(out: &mut String, key: &str) {
    out.push(',');
    push_json_string(out, key);
    out.push(':');
}

fn push_json_text(out: &mut String, key: &str, value: Option<&str>) {
    push_json_key(out, key);
    match value {
        Some(text) => push_json_string(out, text),
        None => out.push_str("null"),
    }
}

fn push_json_num(out: &mut String, key: &str, value: Option<u64>) {
    push_json_key(out, key);
    match value {
        Some(number) => push_json_u64(out, key, number),
        None => out.push_str("null"),
    }
}

pub fn render_pretty(report: &StatusReport, style: &Style) -> String {
    let symbol = match report.health {
        Health::Operational => style.green(style.symbol_ok()),
        Health::Locked => style.cyan(style.symbol_ok()),
        Health::Degraded => style.red(style.symbol_idle()),
        Health::Starting | Health::Recovering => style.yellow(style.symbol_idle()),
        Health::Unknown => style.dim(style.symbol_idle()),
    };
    let mut out = String::new();
    out.push_str(&symbol);
    out.push(' ');
    out.push_str(&style.bold("PIKES"));
    out.push_str("  ");
    out.push_str(&style.bold(report.health.summary()));
    out.push('\n');
    push_row(
        &mut out,
        style,
        "Presenter",
        &format!(
            "{} / {} (preferred {})",
            shown_text(&report.presenter),
            shown_text(&report.worker_presenter),
            shown_text(&report.presenter_preferred),
        ),
    );
    push_row(
        &mut out,
        style,
        "Session",
        &format!(
            "authority_session_id={} phase={} layout_generation={} scene_generation={} scene_acked_generation={}",
            shown_text(&report.authority_session_id),
            shown_text(&report.phase),
            shown_num(report.layout_generation),
            shown_num(report.scene_generation),
            shown_num(report.scene_acked_generation),
        ),
    );
    push_row(
        &mut out,
        style,
        "Workspace",
        &format!(
            "workspace={} workspace_count={} wm_enabled={} wm_windows={}",
            shown_num(report.workspace),
            shown_num(report.workspace_count),
            shown_num(report.wm_enabled),
            shown_num(report.wm_windows),
        ),
    );
    push_row(
        &mut out,
        style,
        "Worker epoch",
        &format!("worker_epoch={}", shown_num(report.worker_epoch)),
    );
    push_row(
        &mut out,
        style,
        "Presentation",
        &format!(
            "presentation_confirmation_level={} (worker={} parent={} physical={})",
            shown_text(&report.presentation_confirmation_level),
            shown_num(report.presentation_worker_confirmed),
            shown_num(report.presentation_parent_acknowledged),
            shown_num(report.presentation_physical_presentation_confirmed),
        ),
    );
    push_row(
        &mut out,
        style,
        "Recovery",
        &format!(
            "restarts={} last_detect_us={} last_recover_us={} restoring={}",
            shown_num(report.restarts),
            shown_num(report.last_detect_us),
            shown_num(report.last_recover_us),
            shown_num(report.restoring),
        ),
    );
    push_row(&mut out, style, "Restarts", &shown_num(report.restarts));
    push_row(
        &mut out,
        style,
        "Connections",
        &format!(
            "active_connections={} accepted_connections={}",
            shown_num(report.active_connections),
            shown_num(report.accepted_connections),
        ),
    );
    push_row(
        &mut out,
        style,
        "Lock",
        &format!(
            "lock_phase={} locked={}",
            shown_text(&report.lock_phase),
            shown_num(report.locked),
        ),
    );
    out
}

fn push_row(out: &mut String, style: &Style, label: &str, value: &str) {
    out.push_str("  ");
    out.push_str(&style.dim(&format!("{label:<14}")));
    out.push(' ');
    out.push_str(value);
    out.push('\n');
}

fn shown_text(value: &Option<String>) -> &str {
    value.as_deref().unwrap_or("-")
}

fn shown_num(value: Option<u64>) -> String {
    match value {
        Some(number) => number.to_string(),
        None => "-".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::style::ColorChoice;
    use pikes::core::control::{parse_json, JsonValue};

    fn status_map(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(key, value)| ((*key).to_string(), (*value).to_string()))
            .collect()
    }

    fn full_status() -> BTreeMap<String, String> {
        status_map(&[
            ("phase", "running"),
            ("presenter_closed", "0"),
            ("restoring", "0"),
            ("presenter", "worker"),
            ("worker_presenter", "software"),
            ("presenter_preferred", "software"),
            ("epoch", "1"),
            ("workspace", "1"),
            ("workspace_count", "10"),
            ("wm_enabled", "1"),
            ("wm_windows", "2"),
            ("lock_phase", "unlocked"),
            ("locked", "0"),
            ("presentation_confirmation_level", "worker_confirmed"),
            ("presentation_worker_confirmed", "1"),
            ("presentation_parent_acknowledged", "0"),
            ("presentation_physical_presentation_confirmed", "0"),
            ("restarts", "3"),
            ("active_connections", "2"),
            ("accepted_connections", "7"),
            ("last_detect_us", "42"),
            ("last_recover_us", "99"),
            ("authority_session_id", "session-abc"),
            ("layout_generation", "5"),
            ("scene_generation", "9"),
            ("scene_acked_generation", "8"),
        ])
    }

    #[test]
    fn json_output_keeps_large_generations_and_ids_lossless() {
        let mut map = full_status();
        map.insert("epoch".to_string(), u64::MAX.to_string());
        map.insert(
            "layout_generation".to_string(),
            (9_007_199_254_740_991u64 + 1).to_string(),
        );
        let report = StatusReport::from_status(&map);
        let line = render_json(&report);
        let value = parse_json(line.trim_end(), 64 * 1024).expect("valid status JSON");
        let epoch = value.field("worker_epoch").expect("worker_epoch");
        assert_eq!(epoch.as_str(), Some("18446744073709551615"));
        assert_eq!(epoch.as_u64(), Some(u64::MAX));
        let layout = value.field("layout_generation").expect("layout_generation");
        assert_eq!(layout.as_str(), Some("9007199254740992"));
        assert_eq!(layout.as_u64(), Some(9_007_199_254_740_992));
        assert!(matches!(value.field("workspace"), Some(JsonValue::U64(1))));
    }

    #[test]
    fn health_classification_is_closed_and_fail_closed() {
        assert_eq!(classify_health(&full_status()), Health::Operational);
        assert_eq!(
            classify_health(&status_map(&[
                ("phase", "running"),
                ("lock_phase", "unlocked"),
                ("locked", "1"),
            ])),
            Health::Locked
        );
        assert_eq!(
            classify_health(&status_map(&[
                ("phase", "running"),
                ("lock_phase", "engaging"),
                ("locked", "0"),
            ])),
            Health::Locked
        );
        assert_eq!(
            classify_health(&status_map(&[("phase", "running")])),
            Health::Locked,
            "missing lock state must fail closed"
        );
        assert_eq!(
            classify_health(&status_map(&[
                ("phase", "degraded"),
                ("lock_phase", "unlocked"),
                ("locked", "0"),
            ])),
            Health::Degraded
        );
        assert_eq!(
            classify_health(&status_map(&[
                ("phase", "running"),
                ("presenter_closed", "1"),
                ("lock_phase", "unlocked"),
                ("locked", "0"),
            ])),
            Health::Degraded
        );
        assert_eq!(
            classify_health(&status_map(&[
                ("phase", "starting"),
                ("lock_phase", "unlocked"),
                ("locked", "0"),
            ])),
            Health::Starting
        );
        assert_eq!(
            classify_health(&status_map(&[
                ("phase", "recovering"),
                ("lock_phase", "unlocked"),
                ("locked", "0"),
            ])),
            Health::Recovering
        );
        assert_eq!(
            classify_health(&status_map(&[
                ("phase", "running"),
                ("restoring", "1"),
                ("lock_phase", "unlocked"),
                ("locked", "0"),
            ])),
            Health::Recovering
        );
        assert_eq!(
            classify_health(&status_map(&[
                ("phase", "mystery"),
                ("lock_phase", "unlocked"),
                ("locked", "0"),
            ])),
            Health::Unknown
        );
        assert_eq!(
            classify_health(&status_map(&[
                ("phase", "starting"),
                ("presenter_closed", "1"),
                ("lock_phase", "unlocked"),
                ("locked", "0"),
            ])),
            Health::Degraded
        );
        assert_eq!(
            classify_health(&status_map(&[
                ("phase", "degraded"),
                ("lock_phase", "locked"),
                ("locked", "1"),
            ])),
            Health::Locked
        );
    }

    #[test]
    fn report_selects_fields_sanitizes_text_and_marks_missing() {
        let mut map = full_status();
        map.insert(
            "authority_session_id".to_string(),
            "a\x1b[31m\nb".to_string(),
        );
        map.insert("workspace".to_string(), "not-a-number".to_string());
        map.remove("restarts");
        let report = StatusReport::from_status(&map);
        assert_eq!(report.health, Health::Operational);
        assert_eq!(report.worker_epoch, Some(1));
        assert_eq!(report.workspace, None);
        assert_eq!(report.restarts, None);
        assert_eq!(report.authority_session_id.as_deref(), Some("a [31m b"));
        assert_eq!(report.presenter.as_deref(), Some("worker"));
        let plain = render_plain(&report);
        assert!(plain.contains("authority_session_id=a [31m b"));
        assert!(plain.contains(" workspace=-"));
        assert!(plain.contains(" restarts=-"));
        assert!(!plain.contains('\x1b'));
        let json = render_json(&report);
        let value = parse_json(json.trim_end(), 64 * 1024).expect("valid status JSON");
        assert_eq!(
            value
                .field("authority_session_id")
                .and_then(JsonValue::as_str),
            Some("a [31m b")
        );
        assert!(matches!(value.field("workspace"), Some(JsonValue::Null)));
        assert!(matches!(value.field("restarts"), Some(JsonValue::Null)));
    }

    #[test]
    fn plain_output_uses_fixed_field_order_and_no_ansi() {
        let report = StatusReport::from_status(&full_status());
        let line = render_plain(&report);
        assert!(line.starts_with("status ok=true health=operational phase=running "));
        assert!(line.ends_with('\n'));
        assert_eq!(line.matches('\n').count(), 1);
        assert!(!line.contains('\x1b'));
        let keys: Vec<&str> = line
            .split_whitespace()
            .filter_map(|token| token.split_once('=').map(|(key, _)| key))
            .collect();
        assert_eq!(
            keys,
            vec![
                "ok",
                "health",
                "phase",
                "presenter",
                "worker_presenter",
                "presenter_preferred",
                "worker_epoch",
                "workspace",
                "workspace_count",
                "wm_enabled",
                "wm_windows",
                "lock_phase",
                "locked",
                "presentation_confirmation_level",
                "presentation_worker_confirmed",
                "presentation_parent_acknowledged",
                "presentation_physical_presentation_confirmed",
                "restarts",
                "active_connections",
                "accepted_connections",
                "restoring",
                "last_detect_us",
                "last_recover_us",
                "authority_session_id",
                "layout_generation",
                "scene_generation",
                "scene_acked_generation",
            ]
        );
        let fields: BTreeMap<&str, &str> = line
            .split_whitespace()
            .filter_map(|token| token.split_once('='))
            .collect();
        assert_eq!(fields.get("health"), Some(&"operational"));
        assert_eq!(fields.get("workspace"), Some(&"1"));
        assert_eq!(fields.get("worker_epoch"), Some(&"1"));
        assert_eq!(fields.get("presenter"), Some(&"worker"));
        assert_eq!(fields.get("worker_presenter"), Some(&"software"));
        assert_eq!(fields.get("locked"), Some(&"0"));
        assert_eq!(fields.get("restarts"), Some(&"3"));
    }

    #[test]
    fn json_output_is_single_compact_line_with_fixed_fields() {
        let mut map = full_status();
        map.insert(
            "authority_session_id".to_string(),
            "quote\"slash\\value".to_string(),
        );
        let report = StatusReport::from_status(&map);
        let line = render_json(&report);
        assert!(line.ends_with('\n'));
        assert_eq!(line.matches('\n').count(), 1);
        assert!(!line.contains('\x1b'));
        assert!(!line.contains("\n  "));
        let value = parse_json(line.trim_end(), 64 * 1024).expect("valid status JSON");
        assert_eq!(value.field("ok").and_then(JsonValue::as_bool), Some(true));
        assert_eq!(
            value.field("op").and_then(JsonValue::as_str),
            Some("status")
        );
        assert_eq!(
            value.field("schema").and_then(JsonValue::as_str),
            Some("pikes-status/1")
        );
        assert_eq!(
            value.field("health").and_then(JsonValue::as_str),
            Some("operational")
        );
        assert_eq!(
            value.field("phase").and_then(JsonValue::as_str),
            Some("running")
        );
        assert_eq!(
            value.field("workspace").and_then(JsonValue::as_u64),
            Some(1)
        );
        assert_eq!(
            value.field("worker_epoch").and_then(JsonValue::as_u64),
            Some(1)
        );
        assert_eq!(
            value.field("lock_phase").and_then(JsonValue::as_str),
            Some("unlocked")
        );
        assert_eq!(
            value
                .field("authority_session_id")
                .and_then(JsonValue::as_str),
            Some("quote\"slash\\value")
        );
        let object = value.as_object().expect("object");
        let keys: Vec<&str> = object.iter().map(|(key, _)| key.as_str()).collect();
        assert_eq!(&keys[..4], &["ok", "op", "schema", "health"]);
        assert_eq!(keys.len(), 29);
        assert_eq!(keys.last(), Some(&"scene_acked_generation"));
    }

    #[test]
    fn pretty_output_is_bounded_and_respects_style() {
        let report = StatusReport::from_status(&full_status());
        let colour = Style::resolve(
            ColorChoice::Always,
            false,
            Some("xterm-256color"),
            None,
            false,
        );
        let rendered = render_pretty(&report, &colour);
        assert!(rendered.contains("\x1b["));
        assert!(rendered.contains("PIKES"));
        assert!(rendered.contains("Session healthy"));
        assert!(rendered.contains("Presenter"));
        assert!(rendered.contains("worker / software"));
        assert!(rendered.contains("Workspace"));
        assert!(rendered.contains("worker_epoch=1"));
        assert!(rendered.contains("Presentation"));
        assert!(rendered.contains("Recovery"));
        assert!(rendered.contains("Restarts"));
        assert!(rendered.contains("Connections"));
        assert!(rendered.contains("Lock"));
        assert!(rendered.contains("lock_phase=unlocked locked=0"));
        assert!(!rendered.contains("\x1b[?25"));
        assert!(!rendered.contains("\x1b[?1049"));

        let no_colour = Style::resolve(
            ColorChoice::Never,
            true,
            Some("xterm-256color"),
            None,
            false,
        );
        let plain = render_pretty(&report, &no_colour);
        assert!(!plain.contains('\x1b'));
        assert!(plain.contains("● PIKES"));
        assert!(plain.contains("Session healthy"));

        let dumb = Style::resolve(ColorChoice::Auto, true, Some("dumb"), None, false);
        let ascii = render_pretty(&report, &dumb);
        assert!(!ascii.contains('\x1b'));
        assert!(ascii.contains("* PIKES"));
        assert!(!ascii.contains('●'));
        assert!(!ascii.contains('○'));

        let unknown = StatusReport::from_status(&status_map(&[
            ("phase", "mystery"),
            ("lock_phase", "unlocked"),
            ("locked", "0"),
        ]));
        let unknown_plain = render_pretty(&unknown, &no_colour);
        assert!(unknown_plain.contains("Session unknown"));
        assert!(!unknown_plain.contains("healthy"));
        assert!(unknown_plain.contains("worker_epoch=-"));
        assert!(unknown_plain.contains("workspace=-"));
    }
}
