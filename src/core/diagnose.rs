//! Canonical typed schema for the bounded read-only `diagnose` record.
//!
//! This module is the single source of truth for diagnose field names, order,
//! kinds, version and byte bounds. The authority formatter renders through
//! [`DiagnoseBuilder`], which validates every field against this table; the
//! read-only `pikes diagnose --schema` command emits the same table for
//! external adapters (the lab journal exporter derives its allowlist, numeric
//! set, required set and JSON projection from that output). No second list of
//! field names exists in production code or the lab exporter.
//!
//! Pure deterministic metadata: no IO, clocks, protocol handles, unsafe code or
//! dependencies.
#![deny(unsafe_code)]

use std::fmt::Write as _;

/// Schema command contract version.
pub const DIAGNOSE_SCHEMA_VERSION: u32 = 1;
/// Diagnose record contract version (`diagnose_version=1`).
pub const DIAGNOSE_VERSION: u32 = 1;
/// Hard bound on the complete `ok\n...end\n` diagnose response, including the
/// 8 bytes of framing.
pub const MAX_DIAGNOSE_BYTES: usize = 4096;
/// Framing bytes added by the control response (`ok\n` + `end\n`).
pub const DIAGNOSE_FRAMING_BYTES: usize = 8;
/// The field whose value must equal [`DIAGNOSE_VERSION`].
pub const DIAGNOSE_VERSION_FIELD: &str = "diagnose_version";

/// Value kind of a closed diagnose field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiagnoseFieldKind {
    /// Unsigned decimal counters/identifiers.
    Numeric,
    /// Closed static label or opaque bounded alphanumeric token.
    Label,
}

impl DiagnoseFieldKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Numeric => "numeric",
            Self::Label => "label",
        }
    }
}

/// One canonical field descriptor. `required` means every diagnose record (and
/// every exported record) must contain it; `exported` means the lab journal
/// exporter projects it into its bounded JSON line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DiagnoseField {
    pub name: &'static str,
    pub kind: DiagnoseFieldKind,
    pub required: bool,
    pub exported: bool,
}

const fn field(
    name: &'static str,
    kind: DiagnoseFieldKind,
    required: bool,
    exported: bool,
) -> DiagnoseField {
    DiagnoseField {
        name,
        kind,
        required,
        exported,
    }
}

use DiagnoseFieldKind::{Label, Numeric};

/// Canonical ordered field table (version 1).
pub const DIAGNOSE_FIELDS: &[DiagnoseField] = &[
    field("diagnose_version", Numeric, true, true),
    field("scope", Label, true, true),
    field("redaction", Label, true, true),
    field("component_authority", Label, false, false),
    field("authority_session_id", Label, true, true),
    field("authority_state_generation", Numeric, true, true),
    field("presentation_mode", Label, true, true),
    field("worker_presenter", Label, true, true),
    field("worker_phase", Label, true, true),
    field("worker_epoch", Numeric, true, true),
    field("worker_output_epoch", Numeric, false, true),
    field("worker_retired", Numeric, false, true),
    field("worker_retired_cap", Numeric, false, false),
    field("worker_restarts", Numeric, false, false),
    field("worker_consecutive_failures", Numeric, false, false),
    field("worker_spawns", Numeric, false, false),
    field("worker_spawn_refusals", Numeric, false, false),
    field("fault_last_class", Label, false, true),
    field("recovery_in_progress", Numeric, false, true),
    field("recovery_last_event", Label, false, true),
    field("recovery_last_event_seq", Numeric, false, true),
    field("recovery_last_event_gen", Numeric, false, false),
    field("recovery_last_event_epoch", Numeric, false, false),
    field("recovery_last_detect_us", Numeric, false, true),
    field("recovery_last_recover_us", Numeric, false, true),
    field("recovery_restore_watermark", Numeric, false, false),
    field("recovery_presenter_transitions", Numeric, false, false),
    field("recovery_presenter_failures", Numeric, false, false),
    field("recovery_fallback_used", Numeric, false, true),
    field("recovery_fallback_reason", Label, false, true),
    field("recovery_fallback_epoch", Numeric, false, false),
    field("presented_seq", Numeric, true, true),
    field("scene_generation", Numeric, true, true),
    field("scene_acked_generation", Numeric, true, true),
    field("scene_pending", Numeric, false, false),
    field("restoring", Numeric, false, false),
    field("outstanding_in_flight", Numeric, false, true),
    field("outstanding_pending_callbacks", Numeric, false, true),
    field("outstanding_pending_removes", Numeric, false, false),
    field("outstanding_pending_scene_callbacks", Numeric, false, false),
    field("outstanding_snapshots", Numeric, false, true),
    field("live_snapshot_bytes", Numeric, false, true),
    field("retiring_arena_slots", Numeric, false, true),
    field("arena_bytes", Numeric, false, false),
    field("arena_free_bytes", Numeric, false, false),
    field("arena_allocations", Numeric, false, false),
    field("arena_reuses", Numeric, false, false),
    field("reader_epoch_entries", Numeric, false, true),
    field("accepted_connections", Numeric, false, false),
    field("active_connections", Numeric, false, false),
    field("commits", Numeric, false, false),
    field("rejected_commits", Numeric, false, false),
    field("stale_rejected", Numeric, false, false),
    field("duplicates_ignored", Numeric, false, false),
    field("lock_phase", Label, true, true),
    field("locked", Numeric, true, true),
    field("lock_owner_present", Numeric, false, false),
    field("lock_surfaces", Numeric, false, false),
    field("lock_outputs", Numeric, false, true),
    field("lock_outputs_committed", Numeric, false, true),
    field("lock_outputs_secure_verified", Numeric, false, true),
    field("lock_rejected_requests", Numeric, false, false),
    field("config_wm", Numeric, true, true),
    field("config_snapshot_transport", Label, false, true),
    field("config_snapshot_budget_bytes", Numeric, false, false),
    field("config_input_source_enabled", Numeric, false, false),
    field("config_input_source_policy", Label, false, true),
    field("config_input_source_trusted_sources", Numeric, false, false),
    field("config_trusted_locker_policy", Label, false, true),
    field("config_trusted_lockers", Numeric, false, false),
    field("config_theme_source", Label, true, true),
    field("journal_capacity", Numeric, false, true),
    field("journal_total", Numeric, true, true),
    field("journal_stored", Numeric, true, true),
    field("journal_dropped", Numeric, true, true),
    field("journal_last_seq", Numeric, false, true),
];

/// Render the bounded machine-readable schema (`ok\n...end\n`). External
/// adapters parse this instead of maintaining a duplicated list.
pub fn render_schema() -> String {
    let mut out = String::new();
    out.push_str("ok\n");
    let _ = writeln!(out, "schema_version={DIAGNOSE_SCHEMA_VERSION}");
    let _ = writeln!(out, "diagnose_version={DIAGNOSE_VERSION}");
    let _ = writeln!(out, "max_diagnose_bytes={MAX_DIAGNOSE_BYTES}");
    let _ = writeln!(out, "version_field={DIAGNOSE_VERSION_FIELD}");
    let _ = writeln!(out, "field_count={}", DIAGNOSE_FIELDS.len());
    for field in DIAGNOSE_FIELDS {
        let _ = writeln!(
            out,
            "field={}:{}:{}:{}",
            field.name,
            field.kind.label(),
            u8::from(field.required),
            u8::from(field.exported)
        );
    }
    out.push_str("end\n");
    out
}

/// Bounded formatter that emits fields strictly in canonical schema order and
/// validates name/kind/value charset. Any internal mismatch produces the
/// fixed bounded fallback record instead of panicking the authority.
pub struct DiagnoseBuilder {
    out: String,
    cursor: usize,
    failed: bool,
}

impl Default for DiagnoseBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl DiagnoseBuilder {
    pub fn new() -> Self {
        Self {
            out: String::new(),
            cursor: 0,
            failed: false,
        }
    }

    fn prepare(&mut self, name: &str, kind: DiagnoseFieldKind) -> bool {
        if self.failed {
            return false;
        }
        let Some(field) = DIAGNOSE_FIELDS.get(self.cursor) else {
            self.failed = true;
            return false;
        };
        if field.name != name || field.kind != kind {
            self.failed = true;
            return false;
        }
        true
    }

    #[inline(never)]
    pub fn numeric(&mut self, name: &str, value: u64) {
        if !self.prepare(name, Numeric) {
            return;
        }
        let _ = writeln!(self.out, "{name}={value}");
        self.cursor += 1;
    }

    pub fn label(&mut self, name: &str, value: &str) {
        if !self.prepare(name, Label) {
            return;
        }
        let valid = !value.is_empty()
            && value
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b == b'.');
        if !valid {
            self.failed = true;
            return;
        }
        let _ = writeln!(self.out, "{name}={value}");
        self.cursor += 1;
    }

    /// Finish the record. Checks complete schema coverage and the framed byte
    /// bound; returns the bounded body (without `ok\n`/`end\n`).
    pub fn finish(mut self) -> String {
        if self.failed
            || self.cursor != DIAGNOSE_FIELDS.len()
            || self.out.len() + DIAGNOSE_FRAMING_BYTES > MAX_DIAGNOSE_BYTES
        {
            return fallback_record();
        }
        std::mem::take(&mut self.out)
    }
}

fn fallback_record() -> String {
    let mut out = String::new();
    let _ = writeln!(out, "diagnose_version={DIAGNOSE_VERSION}");
    let _ = writeln!(out, "scope=session-authority");
    let _ = writeln!(out, "redaction=closed-numeric-labels");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn canonical_schema_is_unique_versioned_and_bounded() {
        let mut names = BTreeSet::new();
        for field in DIAGNOSE_FIELDS {
            assert!(names.insert(field.name), "duplicate field {}", field.name);
            assert!(!field.name.is_empty());
            assert!(
                field
                    .name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_'),
                "invalid field name {}",
                field.name
            );
            if field.required {
                assert!(
                    field.exported,
                    "required field must be exported: {}",
                    field.name
                );
            }
        }
        assert_eq!(DIAGNOSE_FIELDS[0].name, DIAGNOSE_VERSION_FIELD);
        assert!(DIAGNOSE_FIELDS.len() >= 76);
        let schema = render_schema();
        assert!(schema.starts_with("ok\n"));
        assert!(schema.ends_with("end\n"));
        assert!(schema.len() <= MAX_DIAGNOSE_BYTES);
        assert!(schema.contains(&format!("field_count={}\n", DIAGNOSE_FIELDS.len())));
    }

    #[test]
    fn builder_enforces_order_kind_and_complete_coverage() {
        let mut builder = DiagnoseBuilder::new();
        builder.numeric("diagnose_version", u64::from(DIAGNOSE_VERSION));
        builder.label("scope", "session-authority");
        builder.label("redaction", "closed-numeric-labels");
        builder.label("component_authority", "pikes-session");
        // Deliberately wrong kind at the next field: builder must fail closed.
        builder.numeric("authority_session_id", 1);
        let body = builder.finish();
        assert_eq!(
            body,
            "diagnose_version=1\nscope=session-authority\nredaction=closed-numeric-labels\n"
        );

        let mut ok = DiagnoseBuilder::new();
        ok.numeric("diagnose_version", 1);
        ok.label("scope", "session-authority");
        ok.label("redaction", "closed-numeric-labels");
        ok.label("component_authority", "pikes-session");
        ok.label("authority_session_id", "0123456789abcdef");
        ok.numeric("authority_state_generation", 0);
        // Incomplete record must fail closed rather than emit a partial record.
        assert_eq!(
            ok.finish(),
            "diagnose_version=1\nscope=session-authority\nredaction=closed-numeric-labels\n"
        );
    }
}
