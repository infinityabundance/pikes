//! Bounded status, Omarchy state, journal and layout text formatting.
//! Extracted from the session authority orchestration module (no behavior
//! change; read-only formatting over authority-owned state).

use super::control_plane::{
    fault_last_class_label, presentation_mode_label, snapshot_transport_label, worker_phase_label,
};
use super::*;
use std::fmt::Write as _;

#[inline(never)]
fn write_field_value(out: &mut String, name: &str, value: &dyn std::fmt::Display) {
    out.push_str(name);
    out.push('=');
    let _ = write!(out, "{value}");
    out.push('\n');
}

macro_rules! write_field {
    ($out:expr, $name:literal, $value:expr) => {
        write_field_value(&mut $out, $name, &$value);
    };
}

/// Worker-reported output-publication counters from `Presented` completions.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct WorkerOutputStats {
    pub(super) pixel_bytes: u64,
    pub(super) write_bytes: u64,
    pub(super) partial_writes: u64,
    pub(super) full_writes: u64,
    pub(super) last_pixel_bytes: u32,
    pub(super) last_write_bytes: u32,
    pub(super) last_slots_valid: u32,
}

impl WorkerOutputStats {
    pub(super) fn record(&mut self, stats: &PresentedStats) {
        self.last_pixel_bytes = stats.output_pixel_bytes;
        self.last_write_bytes = stats.output_write_bytes;
        self.last_slots_valid = stats.output_slots_valid;
        self.pixel_bytes = self
            .pixel_bytes
            .saturating_add(u64::from(stats.output_pixel_bytes));
        self.write_bytes = self
            .write_bytes
            .saturating_add(u64::from(stats.output_write_bytes));
        if stats.output_partial_write {
            self.partial_writes = self.partial_writes.saturating_add(1);
        }
        if stats.output_full_write {
            self.full_writes = self.full_writes.saturating_add(1);
        }
    }
}

fn bounded_status_text(mut text: String) -> String {
    if text.len() > MAX_WM_STATUS_BYTES {
        // All fields are ASCII digits/separators; find a safe ASCII cut.
        let mut cut = MAX_WM_STATUS_BYTES;
        while cut > 0 && !text.is_char_boundary(cut) {
            cut -= 1;
        }
        text.truncate(cut);
    }
    if text.is_empty() {
        "-".to_string()
    } else {
        text
    }
}

fn push_hex(out: &mut String, input: &str) {
    for byte in input.as_bytes() {
        let _ = write!(out, "{byte:02x}");
    }
}

fn write_focus_field(out: &mut String, name: &str, focus: Option<SurfaceKey>) {
    out.push_str(name);
    out.push('=');
    match focus {
        Some(key) => {
            let _ = write!(out, "{}:{}", key.connection.0, key.surface);
        }
        None => out.push('-'),
    }
    out.push('\n');
}

/// Journal kinds that represent worker/recovery lifecycle decisions. Used by
/// the bounded `diagnose` record to report the latest recovery action/outcome.
pub(super) fn is_recovery_journal_kind(kind: crate::core::journal::JournalKind) -> bool {
    use crate::core::journal::JournalKind as K;
    matches!(
        kind,
        K::WorkerSpawnScheduled
            | K::WorkerSpawned
            | K::WorkerSpawnFailed
            | K::WorkerSpawnRefused
            | K::WorkerReady
            | K::WorkerFailed
            | K::WorkerRetired
            | K::EpochAdvanced
            | K::RestorationStarted
            | K::RestorationCompleted
            | K::OutputEstablishFailed
            | K::OutputInvalidated
            | K::PresenterFallback
    )
}

fn push_bounded_ids<I: Iterator<Item = u64>>(out: &mut String, name: &str, ids: I) {
    out.push_str(name);
    out.push('=');
    let mut any = false;
    for id in ids.take(8) {
        if any {
            out.push(',');
        }
        any = true;
        let _ = std::fmt::Write::write_fmt(out, format_args!("{id}"));
    }
    if !any {
        out.push('-');
    }
    out.push('\n');
}

impl SessionState {
    pub(super) fn wm_layout_status(&self) -> String {
        let actual_focus = self.focused_window();
        let mut text = String::new();
        for workspace in 0..self.wm.workspace_slots() {
            let order = self.wm.workspace_windows(workspace);
            let area = self.usable_area_for(&self.layer_stack);
            let layout = self
                .wm
                .layout_in_output(workspace, self.wm_output_rect(), area);
            for (index, key) in order.iter().enumerate() {
                let tile = layout.get(index).map(|(_, tile)| *tile).unwrap_or_default();
                let scene = self.core.scene.get(key);
                let src_w = scene.map(|layer| layer.width).unwrap_or(0);
                let src_h = scene.map(|layer| layer.height).unwrap_or(0);
                let (cfg_w, cfg_h, cfg_active) = self.control_window_configure(*key);
                let focused = actual_focus == Some(*key);
                let visible = self.core.visible.contains(key);
                if !text.is_empty() {
                    text.push(';');
                }
                let _ = write!(
                    text,
                    "{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}",
                    key.connection.0,
                    key.surface,
                    workspace + 1,
                    tile.x,
                    tile.y,
                    tile.width,
                    tile.height,
                    src_w,
                    src_h,
                    cfg_w,
                    cfg_h,
                    u8::from(cfg_active),
                    u8::from(focused),
                    u8::from(visible),
                );
            }
        }
        bounded_status_text(text)
    }

    /// Bounded authority state snapshot for the native Omarchy adapter.
    ///
    /// Every value is authority-owned and either numeric, a validated label or
    /// hex-encoded text; untrusted client strings never appear raw. Lines are
    /// key=value and the whole response is capped at `MAX_OMARCHY_STATE_BYTES`.
    pub(super) fn omarchy_state_text(&self) -> String {
        let mut out = String::new();
        let _ = writeln!(out, "v=1");
        write_field!(out, "session_id", self.authority_session_id);
        write_field!(out, "pid", std::process::id());
        write_field!(out, "wl_socket", self.config.socket_name);
        write_field!(out, "session_time", self.session_started_epoch_s);
        // Fixed single output advertised by the authority (`HEADLESS-1`,
        // `wl_output` scale Integer(1)).
        let _ = writeln!(out, "output_name=HEADLESS-1");
        write_field!(out, "output_width", self.output_width());
        write_field!(out, "output_height", self.output_height());
        let _ = writeln!(out, "output_scale=1");
        write_field!(out, "wm", u8::from(self.config.wm_enabled));
        // Effective closed Pikes policy facts reported to the external
        // compatibility adapter (no rounding, animations, blur, shadows or
        // automatic config-file reload; config errors are reported).
        let wm_cfg = self.wm.config();
        write_field!(out, "wm_layout", self.wm.layout_label());
        write_field!(out, "wm_gaps_in", wm_cfg.gaps_in);
        write_field!(out, "wm_gaps_out", wm_cfg.gaps_out);
        write_field!(out, "wm_border_size", wm_cfg.border_size);
        write_field!(out, "decoration_rounding", 0);
        write_field!(out, "animations_enabled", 0);
        write_field!(out, "decoration_blur", 0);
        write_field!(out, "decoration_shadow", 0);
        write_field!(out, "misc_disable_autoreload", 1);
        write_field!(out, "debug_suppress_errors", 0);
        let (keymap_layout, keymap_variant) = self.keymap.layout_variant().unwrap_or(("-", "-"));
        write_field!(out, "keymap_layout", keymap_layout);
        write_field!(out, "keymap_variant", keymap_variant);
        let current = self.wm.current_workspace();
        write_field!(out, "workspace", current + 1);
        let _ = writeln!(out, "workspace_count={WORKSPACE_COUNT}");
        for workspace in 0..WORKSPACE_COUNT {
            let _ = writeln!(
                out,
                "workspace_entry={},{},{},{}",
                workspace + 1,
                u8::from(workspace == current),
                self.wm.workspace_windows(workspace).len(),
                self.wm.workspace_layout_label(workspace)
            );
        }
        for (slot, name) in self.wm.special_names().iter().enumerate() {
            let workspace = WORKSPACE_COUNT + slot;
            let _ = writeln!(
                out,
                "special_entry={},{},{},{}",
                workspace + 1,
                name.as_str(),
                u8::from(self.wm.active_special_workspace() == Some(workspace)),
                self.wm.workspace_windows(workspace).len()
            );
        }
        let focus = self.focused_window();
        match focus {
            Some(key) => {
                let _ = writeln!(out, "focus_key={}:{}", key.connection.0, key.surface);
            }
            None => out.push_str("focus_key=-\n"),
        }
        let (focus_app, focus_title) = focus.map(|key| self.window_labels(key)).unwrap_or_default();
        out.push_str("focus_app_hex=");
        push_hex(&mut out, focus_app);
        out.push('\n');
        out.push_str("focus_title_hex=");
        push_hex(&mut out, focus_title);
        out.push('\n');
        let (pointer_x, pointer_y) = self.input.pointer_position();
        write_field!(out, "pointer_x", pointer_x);
        write_field!(out, "pointer_y", pointer_y);
        write_field!(
            out,
            "locked",
            u8::from(self.lock_phase != SessionLockPhase::Unlocked)
        );
        write_field!(out, "lock_phase", self.lock_phase.label());
        write_field!(out, "theme_source", self.theme_source_label());
        write_field!(
            out,
            "theme_background",
            self.theme_background.as_deref().unwrap_or("-")
        );
        write_field!(
            out,
            "theme_foreground",
            self.theme_foreground.as_deref().unwrap_or("-")
        );
        write_field!(
            out,
            "theme_accent",
            self.theme_accent.as_deref().unwrap_or("-")
        );
        let area = self.usable_area_for(&self.layer_stack);
        let _ = writeln!(
            out,
            "usable_area={},{},{},{}",
            area.x, area.y, area.width, area.height
        );
        write_field!(out, "layers_mapped", self.layer_stack.mapped_count());
        let mut layer_surfaces: Vec<&crate::core::layer::LayerSurface> =
            self.layer_stack.iter_surfaces().collect();
        layer_surfaces.sort_by_key(|surface| (surface.order, surface.key));
        for surface in layer_surfaces {
            let geometry =
                compute_geometry(&surface.state, self.output_width(), self.output_height());
            let (x, y, w, h) = match geometry {
                Ok(rect) => (rect.x, rect.y, rect.width, rect.height),
                Err(_) => (0, 0, 0, 0),
            };
            let onscreen = surface.mapped && self.core.visible.contains(&surface.key);
            let mut line = String::new();
            let _ = write!(
                line,
                "layer={}:{},",
                surface.key.connection.0, surface.key.surface
            );
            push_hex(&mut line, &surface.namespace);
            let _ = writeln!(
                line,
                ",{},{},{},{},{},{},{},{}",
                surface.state.layer.as_u32(),
                x,
                y,
                w,
                h,
                u8::from(surface.mapped),
                u8::from(onscreen),
                surface.order
            );
            let _ = writeln!(
                line,
                "layer_pid={}:{},{}",
                surface.key.connection.0,
                surface.key.surface,
                self.clients.pid_for(surface.key.connection)
            );
            if out.len() + line.len() <= MAX_OMARCHY_STATE_BYTES {
                out.push_str(&line);
            }
        }
        let mut total = 0usize;
        let mut emitted = 0usize;
        let mut truncated = false;
        let mut scratch = String::new();
        for workspace in 0..self.wm.workspace_slots() {
            let order = self.wm.workspace_windows(workspace);
            let layout = self
                .wm
                .layout_in_output(workspace, self.wm_output_rect(), area);
            for (index, key) in order.iter().enumerate() {
                total += 1;
                if emitted >= MAX_LAYERS {
                    truncated = true;
                    continue;
                }
                let tile = layout.get(index).map(|(_, tile)| *tile).unwrap_or_default();
                let (app_id, title) = self.window_labels(*key);
                let focused = focus == Some(*key);
                let visible = self.core.visible.contains(key);
                scratch.clear();
                let _ = write!(scratch, "window={}:{}", key.connection.0, key.surface);
                let _ = write!(scratch, ",{}", workspace + 1);
                let _ = write!(scratch, ",{},{}", tile.x, tile.y);
                let _ = write!(scratch, ",{},{}", tile.width, tile.height);
                let _ = write!(scratch, ",{},{}", u8::from(focused), u8::from(visible));
                scratch.push(',');
                push_hex(&mut scratch, app_id);
                scratch.push(',');
                push_hex(&mut scratch, title);
                scratch.push('\n');
                let _ = writeln!(
                    scratch,
                    "window_meta={}:{},{},{},{}",
                    key.connection.0,
                    key.surface,
                    self.window_id_for(*key).unwrap_or(0),
                    u8::from(self.wm.is_floating(*key)),
                    self.wm.fullscreen_mode(*key) as u8
                );
                let tags = self.wm.window_tags(*key);
                if !tags.is_empty() {
                    let _ = write!(scratch, "window_tags={}:{}", key.connection.0, key.surface);
                    for tag in tags {
                        let _ = write!(scratch, ",{tag}");
                    }
                    scratch.push('\n');
                }
                let _ = writeln!(
                    scratch,
                    "window_pin={}:{},{}",
                    key.connection.0,
                    key.surface,
                    u8::from(self.wm.is_pinned(*key))
                );
                let (opacity_active, opacity_inactive) = self.wm.window_effective_opacity(*key);
                let _ = writeln!(
                    scratch,
                    "window_opacity={}:{},{},{},{}",
                    key.connection.0,
                    key.surface,
                    opacity_active,
                    opacity_inactive,
                    u8::from(self.wm.window_opaque(*key))
                );
                let _ = writeln!(
                    scratch,
                    "window_pid={}:{},{}",
                    key.connection.0,
                    key.surface,
                    self.clients.pid_for(key.connection)
                );
                if out.len() + scratch.len() > MAX_OMARCHY_STATE_BYTES {
                    truncated = true;
                    continue;
                }
                out.push_str(&scratch);
                emitted += 1;
            }
        }
        write_field!(out, "windows_total", total);
        write_field!(out, "windows_emitted", emitted);
        write_field!(out, "truncated", u8::from(truncated));
        out
    }

    pub(super) fn window_labels(&self, key: SurfaceKey) -> (&str, &str) {
        let Some(surface) = self.surfaces.get(&key) else {
            return ("", "");
        };
        let Some(record) = self.xdg_records.get(&surface.id()) else {
            return ("", "");
        };
        (record.app_id.as_str(), record.title.as_str())
    }

    pub(super) fn journal_text(&self) -> String {
        let snapshot = self.journal.snapshot(MAX_SNAPSHOT_RECORDS);
        let mut out = String::new();
        let _ = writeln!(out, "ok");
        let _ = writeln!(out, "journal_capacity={}", snapshot.capacity);
        let _ = writeln!(out, "journal_total={}", snapshot.total);
        let _ = writeln!(out, "journal_dropped={}", snapshot.dropped);
        let _ = writeln!(out, "journal_stored={}", snapshot.stored);
        let _ = writeln!(out, "journal_omitted={}", snapshot.omitted);
        let _ = writeln!(out, "journal_truncated={}", u8::from(snapshot.truncated));
        let _ = writeln!(
            out,
            "journal_oldest_seq={}",
            snapshot.oldest_stored_seq.unwrap_or(0)
        );
        let _ = writeln!(
            out,
            "journal_newest_seq={}",
            snapshot.newest_stored_seq.unwrap_or(0)
        );
        let _ = writeln!(out, "journal_returned={}", snapshot.records.len());
        for record in &snapshot.records {
            let _ = writeln!(
                out,
                "record seq={} gen={} epoch={} kind={} a={} b={} c={} d={}",
                record.seq,
                record.state_generation,
                record.epoch,
                record.kind.label(),
                record.a,
                record.b,
                record.c,
                record.d
            );
        }
        let _ = writeln!(out, "end");
        out
    }

    /// Bounded, redacted, read-only structured diagnostic record.
    ///
    /// Fixed closed field set, ASCII `key=value` lines, single-line values.
    /// Values are authority-owned numeric counters or closed enum labels only:
    /// no raw client strings (titles/app_id), input events/keycodes, pixels,
    /// clipboard, paths, credentials, environment or PIDs are ever emitted.
    /// Total payload is bounded by `MAX_DIAGNOSE_BYTES`.
    pub(super) fn diagnose_text(&self) -> String {
        let recovery_event = self.journal.last_matching(is_recovery_journal_kind);
        let (event_label, event_seq, event_gen, event_epoch) = match recovery_event {
            Some(record) => (
                record.kind.label(),
                record.seq,
                record.state_generation,
                record.epoch,
            ),
            None => ("none", 0, 0, 0),
        };
        let fallback_reason = self
            .presenter
            .fallback_reason()
            .map(FallbackReason::label)
            .unwrap_or("none");
        let (arena_bytes, arena_free_bytes, arena_allocations, arena_reuses) =
            match self.arena.as_ref() {
                Some(arena) => (
                    arena.len(),
                    arena.free_bytes(),
                    arena.allocations(),
                    arena.reuses(),
                ),
                None => (0, 0, 0, 0),
            };
        use crate::core::diagnose::{DiagnoseBuilder, DIAGNOSE_VERSION};
        let lock_outputs_committed = self.lock_outputs_committed();
        let lock_outputs_secure_verified = self.lock_outputs_secure_verified();
        let mut b = DiagnoseBuilder::new();
        b.numeric("diagnose_version", u64::from(DIAGNOSE_VERSION));
        b.label("scope", "session-authority");
        b.label("redaction", "closed-numeric-labels");
        b.label("component_authority", "pikes-session");
        b.label("authority_session_id", &self.authority_session_id);
        b.numeric("authority_state_generation", self.state_generation);
        b.label(
            "presentation_mode",
            presentation_mode_label(self.config.in_process_presenter),
        );
        b.label("worker_presenter", self.presenter.current().label());
        b.label("worker_phase", worker_phase_label(self.core.phase));
        b.numeric("worker_epoch", self.core.epoch.0);
        b.numeric("worker_output_epoch", self.output_epoch);
        b.numeric("worker_retired", self.worker.retired.len() as u64);
        b.numeric("worker_retired_cap", MAX_RETIRED_WORKERS as u64);
        b.numeric("worker_restarts", u64::from(self.core.restart_attempts));
        b.numeric(
            "worker_consecutive_failures",
            u64::from(self.core.consecutive_failures),
        );
        b.numeric("worker_spawns", self.workers_spawned);
        b.numeric("worker_spawn_refusals", self.spawn_refusals);
        b.label(
            "fault_last_class",
            fault_last_class_label(self.core.last_failure),
        );
        b.numeric(
            "recovery_in_progress",
            u64::from(self.core.restore_in_progress()),
        );
        b.label("recovery_last_event", event_label);
        b.numeric("recovery_last_event_seq", event_seq);
        b.numeric("recovery_last_event_gen", event_gen);
        b.numeric("recovery_last_event_epoch", event_epoch);
        b.numeric("recovery_last_detect_us", self.last_detect_us);
        b.numeric("recovery_last_recover_us", self.last_recover_us);
        b.numeric(
            "recovery_restore_watermark",
            self.core.restore_watermark().unwrap_or(0),
        );
        b.numeric(
            "recovery_presenter_transitions",
            u64::from(self.presenter.transitions()),
        );
        b.numeric(
            "recovery_presenter_failures",
            self.presenter.preferred_failures(),
        );
        b.numeric(
            "recovery_fallback_used",
            u64::from(self.presenter.fallback_used()),
        );
        b.label("recovery_fallback_reason", fallback_reason);
        b.numeric(
            "recovery_fallback_epoch",
            self.presenter.fallback_epoch().unwrap_or(0),
        );
        b.numeric("presented_seq", self.core.presented_seq);
        b.numeric("scene_generation", self.core.scene_generation);
        b.numeric("scene_acked_generation", self.core.scene_acked_generation);
        b.numeric("scene_pending", u64::from(self.core.scene_pending()));
        b.numeric("restoring", u64::from(self.core.restore_in_progress()));
        b.numeric("outstanding_in_flight", self.core.in_flight_len() as u64);
        b.numeric(
            "outstanding_pending_callbacks",
            self.core.pending_callbacks() as u64,
        );
        b.numeric(
            "outstanding_pending_removes",
            self.core.pending_removes() as u64,
        );
        b.numeric(
            "outstanding_pending_scene_callbacks",
            self.core.pending_scene_callbacks() as u64,
        );
        b.numeric("outstanding_snapshots", self.snapshots.len() as u64);
        b.numeric("live_snapshot_bytes", self.live_snapshot_bytes());
        b.numeric("retiring_arena_slots", self.arena_retire.len() as u64);
        b.numeric("arena_bytes", arena_bytes as u64);
        b.numeric("arena_free_bytes", arena_free_bytes as u64);
        b.numeric("arena_allocations", arena_allocations);
        b.numeric("arena_reuses", arena_reuses);
        b.numeric("reader_epoch_entries", self.reader_epoch_entries() as u64);
        b.numeric("accepted_connections", self.core.accepted_total);
        b.numeric("active_connections", self.core.active.len() as u64);
        b.numeric("commits", self.core.commits);
        b.numeric("rejected_commits", self.rejected_commits);
        b.numeric("stale_rejected", self.core.stale_rejected);
        b.numeric("duplicates_ignored", self.core.duplicates_ignored);
        b.label("lock_phase", self.lock_phase.label());
        b.numeric(
            "locked",
            u64::from(self.lock_phase != SessionLockPhase::Unlocked),
        );
        b.numeric(
            "lock_owner_present",
            u64::from(self.lock_owner_connection.is_some()),
        );
        b.numeric("lock_surfaces", self.lock_surface_records.len() as u64);
        b.numeric("lock_outputs", self.lock_outputs.len() as u64);
        b.numeric("lock_outputs_committed", lock_outputs_committed as u64);
        b.numeric(
            "lock_outputs_secure_verified",
            lock_outputs_secure_verified as u64,
        );
        b.numeric("lock_rejected_requests", self.lock_rejected_requests);
        b.numeric("config_wm", u64::from(self.config.wm_enabled));
        b.label(
            "config_snapshot_transport",
            snapshot_transport_label(self.config.snapshot_transport),
        );
        b.numeric(
            "config_snapshot_budget_bytes",
            self.config.snapshot_budget_bytes,
        );
        b.numeric(
            "config_input_source_enabled",
            u64::from(self.config.input_source_enabled),
        );
        b.label(
            "config_input_source_policy",
            self.input_source_policy_label(),
        );
        b.numeric(
            "config_input_source_trusted_sources",
            self.config.trusted_input_sources.len() as u64,
        );
        b.label(
            "config_trusted_locker_policy",
            self.trusted_locker_policy_label(),
        );
        b.numeric(
            "config_trusted_lockers",
            self.config.trusted_lockers.len() as u64,
        );
        b.label("config_theme_source", self.theme_source_label());
        b.numeric("journal_capacity", self.journal.capacity() as u64);
        b.numeric("journal_total", self.journal.total_recorded());
        b.numeric("journal_stored", self.journal.len() as u64);
        b.numeric("journal_dropped", self.journal.dropped());
        b.numeric(
            "journal_last_seq",
            self.journal.newest_stored_seq().unwrap_or(0),
        );
        let out = b.finish();
        debug_assert!(out.len() <= MAX_DIAGNOSE_BYTES);
        out
    }

    fn layer_layout_status(&self) -> String {
        let mut surfaces: Vec<&crate::core::layer::LayerSurface> =
            self.layer_stack.iter_surfaces().collect();
        surfaces.sort_by_key(|surface| (surface.order, surface.key));
        let mut text = String::new();
        for surface in surfaces {
            let record = self
                .surfaces
                .get(&surface.key)
                .and_then(|wl_surface| self.layer_records.get(&wl_surface.id()));
            let (serial, acked_serial, configured, initial) = match record {
                Some(record) => (
                    record.serial,
                    record.acked_serial,
                    record.configured,
                    record.initial_configure_sent,
                ),
                None => (0, None, false, false),
            };
            let geometry =
                compute_geometry(&surface.state, self.output_width(), self.output_height());
            let (x, y, w, h) = match geometry {
                Ok(rect) => (rect.x, rect.y, rect.width, rect.height),
                Err(_) => (0, 0, 0, 0),
            };
            let state = surface.state;
            if !text.is_empty() {
                text.push(';');
            }
            let _ = write!(
                text,
                "{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:",
                surface.key.connection.0,
                surface.key.surface,
                surface.order,
                state.layer.as_u32(),
                state.anchor.bits(),
                state.width,
                state.height,
                state.exclusive_zone,
                state.margin.top,
                state.margin.right,
                state.margin.bottom,
                state.margin.left,
                state.keyboard_interactivity.as_u32(),
                x,
                y,
                w,
                h,
                u8::from(surface.mapped),
                u8::from(initial),
                u8::from(configured),
                serial,
            );
            match acked_serial {
                Some(serial) => {
                    let _ = write!(text, "{serial}");
                }
                None => text.push('-'),
            }
            let _ = write!(text, ":{}", surface.namespace.len());
        }
        bounded_status_text(text)
    }

    pub(super) fn theme_source_label(&self) -> &'static str {
        if self.theme_background.is_some() {
            "file"
        } else {
            "default"
        }
    }

    pub(super) fn trusted_locker_policy_label(&self) -> &'static str {
        if self.config.trusted_lockers.is_empty() {
            "none"
        } else {
            "configured"
        }
    }

    pub(super) fn reader_epoch_entries(&self) -> usize {
        self.snapshots
            .values()
            .map(|entry| entry.sent_epochs.len())
            .sum::<usize>()
            + self
                .arena_retire
                .iter()
                .map(|record| record.reader_epochs.len())
                .sum::<usize>()
    }

    pub(super) fn status_text(&self) -> String {
        let mut out = String::new();
        let now_ms = self.monotonic_ms();
        write_field!(out, "phase", worker_phase_label(self.core.phase));
        write_field!(
            out,
            "presenter_closed",
            u8::from(
                self.core.phase == WorkerPhase::Degraded
                    && self.core.last_failure == Some(FailureReason::PresenterClosed)
            )
        );
        write_field!(out, "admission", self.admission_label());
        write_field!(out, "authority_session_id", self.authority_session_id);
        write_field!(out, "authority_state_generation", self.state_generation);
        write_field!(out, "layout_generation", self.layout_generation);
        write_field!(
            out,
            "presenter",
            presentation_mode_label(self.config.in_process_presenter)
        );
        write_field!(out, "worker_presenter", self.presenter.current().label());
        write_field!(
            out,
            "presenter_preferred",
            self.presenter.preferred().label()
        );
        write_field!(out, "presenter_transitions", self.presenter.transitions());
        write_field!(
            out,
            "presenter_failures",
            self.presenter.preferred_failures()
        );
        let _ = writeln!(
            out,
            "fallback_threshold={FALLBACK_MAX_CONSECUTIVE_FAILURES}"
        );
        write_field!(
            out,
            "presenter_failures_in_window",
            self.presenter.failures_in_window(now_ms)
        );
        write_field!(
            out,
            "presenter_failure_window_ms",
            self.presenter.failure_window_ms()
        );
        write_field!(
            out,
            "presenter_failure_budget",
            self.presenter.max_failures_in_window()
        );
        write_field!(
            out,
            "fallback_used",
            u8::from(self.presenter.fallback_used())
        );
        write_field!(
            out,
            "fallback_reason",
            self.presenter
                .fallback_reason()
                .map(FallbackReason::label)
                .unwrap_or("-")
        );
        write_field!(
            out,
            "fallback_epoch",
            self.presenter.fallback_epoch().unwrap_or(0)
        );
        write_field!(out, "fallback_spawns", self.fallback_spawns);
        #[cfg(feature = "lab-hooks")]
        {
            write_field!(
                out,
                "test_presenter_fail",
                self.worker
                    .test_presenter_fail
                    .map(|fail| fail.label())
                    .unwrap_or_else(|| "-".to_string())
            );
        }
        write_field!(out, "epoch", self.core.epoch.0);
        write_field!(out, "worker_pid", self.worker.worker_pid.unwrap_or(0));
        write_field!(out, "restarts", self.core.restart_attempts);
        write_field!(out, "consecutive_failures", self.core.consecutive_failures);
        write_field!(out, "accepted_connections", self.core.accepted_total);
        write_field!(out, "active_connections", self.core.active.len());
        write_field!(
            out,
            "focus_grab_active",
            u8::from(self.focus_grab.is_active())
        );
        write_field!(out, "focus_grab_grabs", self.focus_grab.grab_count());
        write_field!(
            out,
            "shortcuts_inhibitors",
            self.shortcuts_inhibit.inhibitor_count()
        );
        write_field!(
            out,
            "shortcuts_inhibitors_active",
            self.shortcuts_inhibit.active_count()
        );
        write_field!(out, "relative_pointers", self.relative_pointer.count());
        write_field!(
            out,
            "global_shortcut_managers",
            self.global_shortcuts.manager_count()
        );
        write_field!(
            out,
            "global_shortcuts",
            self.global_shortcuts.shortcut_count()
        );
        write_field!(out, "idle_notifications", self.idle_notification_count());
        write_field!(out, "idle_inhibitors", self.idle_inhibitor_count());
        write_field!(
            out,
            "idle_window_inhibitors",
            self.idle_window_inhibitor_count()
        );
        write_field!(out, "idle_inhibited", u8::from(self.idle_inhibited()));
        out.push_str("active_connection_ids=");
        for (index, connection) in self.core.active.iter().enumerate() {
            if index > 0 {
                out.push(',');
            }
            let _ = write!(out, "{}", connection.0);
        }
        out.push('\n');
        write_field!(out, "commits", self.core.commits);
        write_field!(out, "rejected_commits", self.rejected_commits);
        write_field!(out, "presented_seq", self.core.presented_seq);
        let accepted = self.core.scene_generation > 0 || self.core.commits > 0;
        let worker_confirmed = self.core.presented_seq > 0;
        let parent_acknowledged = worker_confirmed && self.worker_parent_acknowledged;
        write_field!(out, "presentation_accepted", u8::from(accepted));
        write_field!(
            out,
            "presentation_worker_confirmed",
            u8::from(worker_confirmed)
        );
        write_field!(
            out,
            "presentation_parent_acknowledged",
            u8::from(parent_acknowledged)
        );
        out.push_str("presentation_parent_presentation_confirmed=0\n");
        out.push_str("presentation_physical_presentation_confirmed=0\n");
        write_field!(
            out,
            "presentation_confirmation_level",
            if parent_acknowledged {
                "parent_acknowledged"
            } else if worker_confirmed {
                "worker_confirmed"
            } else if accepted {
                "accepted"
            } else {
                "unavailable"
            }
        );
        write_field!(out, "stale_rejected", self.core.stale_rejected);
        write_field!(out, "duplicates_ignored", self.core.duplicates_ignored);
        write_field!(out, "in_flight", self.core.in_flight_len());
        write_field!(out, "pending_callbacks", self.core.pending_callbacks());
        write_field!(out, "snapshots", self.snapshots.len());
        write_field!(
            out,
            "snapshot_budget_bytes",
            self.config.snapshot_budget_bytes
        );
        write_field!(out, "live_snapshot_bytes", self.live_snapshot_bytes());
        write_field!(
            out,
            "client_live_snapshot_bytes",
            self.live_snapshot_bytes_for(crate::core::SnapshotClass::Client)
        );
        write_field!(
            out,
            "output_live_snapshot_bytes",
            self.live_snapshot_bytes_for(crate::core::SnapshotClass::Output)
        );
        write_field!(
            out,
            "output_snapshot_budget_bytes",
            crate::core::MAX_AGGREGATE_OUTPUT_SNAPSHOT_BYTES
        );
        if let Some(arena) = self.arena.as_ref() {
            write_field!(out, "arena_bytes", arena.len());
            write_field!(out, "arena_free_bytes", arena.free_bytes());
            write_field!(out, "arena_allocations", arena.allocations());
            write_field!(out, "arena_reuses", arena.reuses());
        } else {
            out.push_str(
                "arena_bytes=0\narena_free_bytes=0\narena_allocations=0\narena_reuses=0\n",
            );
        }
        write_field!(out, "arena_retiring_slots", self.arena_retire.len());
        write_field!(
            out,
            "arena_quarantine_reclaims",
            self.arena_quarantine_reclaims
        );
        write_field!(out, "arena_direct_reclaims", self.arena_direct_reclaims);
        write_field!(out, "reader_epoch_entries", self.reader_epoch_entries());
        write_field!(out, "output_path", self.output_path.display());
        write_field!(out, "output_epoch", self.output_epoch);
        write_field!(out, "output_failures", self.output_failures);
        write_field!(out, "workers_spawned", self.workers_spawned);
        write_field!(out, "spawn_refusals", self.spawn_refusals);
        write_field!(out, "worker_full_recomposes", self.worker_full_recomposes);
        write_field!(
            out,
            "worker_damage_recomposes",
            self.worker_damage_recomposes
        );
        write_field!(out, "worker_skipped_composes", self.worker_skipped_composes);
        write_field!(out, "worker_reused_layers", self.worker_reused_layers);
        write_field!(out, "worker_composed_pixels", self.worker_composed_pixels);
        write_field!(
            out,
            "worker_output_pixel_bytes",
            self.worker_output.pixel_bytes
        );
        write_field!(
            out,
            "worker_output_write_bytes",
            self.worker_output.write_bytes
        );
        write_field!(
            out,
            "worker_output_partial_writes",
            self.worker_output.partial_writes
        );
        write_field!(
            out,
            "worker_output_full_writes",
            self.worker_output.full_writes
        );
        write_field!(
            out,
            "worker_last_reused_layers",
            self.worker_last_reused_layers
        );
        write_field!(
            out,
            "worker_last_composed_pixels",
            self.worker_last_composed_pixels
        );
        write_field!(
            out,
            "worker_last_output_pixel_bytes",
            self.worker_output.last_pixel_bytes
        );
        write_field!(
            out,
            "worker_last_output_write_bytes",
            self.worker_output.last_write_bytes
        );
        write_field!(
            out,
            "worker_last_output_slots_valid",
            self.worker_output.last_slots_valid
        );
        write_field!(out, "restoring", u8::from(self.core.restore_in_progress()));
        write_field!(
            out,
            "restore_watermark",
            self.core.restore_watermark().unwrap_or(0)
        );
        write_field!(
            out,
            "pending_restore_commits",
            self.core.pending_restore_commits()
        );
        write_field!(out, "pending_removes", self.core.pending_removes());
        #[cfg(feature = "lab-hooks")]
        {
            write_field!(
                out,
                "fault_armed",
                self.worker.pending_fault.as_deref().unwrap_or("-")
            );
            out.push_str("fault_marker=");
            match self.worker.current_fault_marker.as_ref() {
                Some(path) => {
                    let _ = write!(out, "{}", path.display());
                }
                None => out.push('-'),
            }
            out.push('\n');
        }
        write_field!(out, "last_detect_us", self.last_detect_us);
        write_field!(out, "last_recover_us", self.last_recover_us);
        write_field!(
            out,
            "last_worker_error",
            if self.last_worker_error.is_empty() {
                "-"
            } else {
                self.last_worker_error.as_str()
            }
        );
        write_field!(out, "retired_workers", self.worker.retired.len());
        let _ = writeln!(out, "retired_quarantine_cap={MAX_RETIRED_WORKERS}");
        write_field!(out, "quarantine_full_refusals", self.quarantine_refusals);
        write_field!(
            out,
            "quarantine_hold",
            u8::from(self.quarantine_hold_active())
        );
        write_field!(
            out,
            "quarantine_spawn_waiting",
            self.worker.quarantine_spawn_waiting.unwrap_or(0)
        );
        write_field!(out, "outbound_queued", self.worker_outbound.len());
        write_field!(out, "outbound_peak", self.outbound_peak);
        write_field!(out, "ipc_messages", self.ipc_messages);
        write_field!(out, "ipc_fds_passed", self.ipc_fds_passed);
        write_field!(out, "snapshot_bytes_copied", self.snapshot_bytes_copied);
        write_field!(out, "snapshots_created", self.snapshots_created);
        write_field!(
            out,
            "snapshot_incremental_updates",
            self.snapshot_incremental_updates
        );
        write_field!(out, "snapshot_full_copies", self.snapshot_full_copies);
        write_focus_field(&mut out, "keyboard_focus", self.input.keyboard_focus());
        write_focus_field(&mut out, "pointer_focus", self.input.pointer_focus());
        let (pointer_x, pointer_y) = self.input.pointer_position();
        let pointer_inside = pointer_x >= 0
            && pointer_y >= 0
            && pointer_x < self.output_width() as i32
            && pointer_y < self.output_height() as i32;
        write_field!(out, "pointer_inside", u8::from(pointer_inside));
        let modifiers = self.input.modifiers();
        let modifiers_active =
            modifiers.depressed != 0 || modifiers.latched != 0 || modifiers.group != 0;
        write_field!(out, "modifiers_active", u8::from(modifiers_active));
        write_field!(out, "keys_down", self.input.keys_down().len());
        write_field!(out, "pointer_buttons", self.input.buttons_down().len());
        write_field!(out, "input_serial_next", self.input.next_serial_preview());
        write_field!(out, "seat_objects", self.seat_objects);
        write_field!(out, "seat_keyboard_objects", self.keyboards.len());
        write_field!(out, "seat_pointer_objects", self.pointers.len());
        write_field!(out, "wm_enabled", u8::from(self.config.wm_enabled));
        let wm_cfg = self.wm.config();
        write_field!(out, "wm_layout_policy", self.wm.current_layout_label());
        write_field!(out, "wm_default_layout", self.wm.layout_label());
        write_field!(
            out,
            "wm_scrolling_column_width",
            wm_cfg.scrolling_column_width
        );
        write_field!(out, "wm_gaps_in", wm_cfg.gaps_in);
        write_field!(out, "wm_gaps_out", wm_cfg.gaps_out);
        write_field!(out, "wm_border_size", wm_cfg.border_size);
        let _ = writeln!(out, "wm_col_active_border={:06x}", wm_cfg.active_border);
        let _ = writeln!(out, "wm_col_inactive_border={:06x}", wm_cfg.inactive_border);
        write_field!(out, "workspace", self.wm.current_workspace() + 1);
        let _ = writeln!(out, "workspace_count={WORKSPACE_COUNT}");
        write_field!(
            out,
            "wm_special_active",
            self.wm.active_special().unwrap_or("-")
        );
        write_field!(out, "wm_special_count", self.wm.special_names().len());
        write_field!(out, "wm_windows", self.wm.window_count());
        write_field!(out, "wm_visible", self.wm.visible_windows().len());
        let (mut no_follow, mut no_dim, mut idle_inhibit, mut keep_aspect, mut no_share) =
            (0usize, 0usize, 0usize, 0usize, 0usize);
        let mut no_follow_keys = String::new();
        for key in self.wm.window_keys() {
            let flag = self.wm.window_no_follow_mouse(key);
            no_follow += usize::from(flag);
            if flag {
                if !no_follow_keys.is_empty() {
                    no_follow_keys.push(',');
                }
                let _ = write!(no_follow_keys, "{}:{}", key.connection.0, key.surface);
            }
            no_dim += usize::from(self.wm.window_no_dim(key));
            idle_inhibit += usize::from(
                self.wm.window_idle_inhibit(key) != crate::core::wm::IdleInhibitMode::None,
            );
            keep_aspect += usize::from(self.wm.window_keep_aspect_ratio(key));
            no_share += usize::from(self.wm.window_no_screen_share(key));
        }
        write_field!(out, "wm_no_follow_mouse", no_follow);
        write_field!(
            out,
            "wm_no_follow_mouse_keys",
            if no_follow_keys.is_empty() {
                "-".to_string()
            } else {
                no_follow_keys
            }
        );
        write_field!(out, "wm_no_dim", no_dim);
        write_field!(out, "wm_idle_inhibit", idle_inhibit);
        write_field!(out, "wm_keep_aspect_ratio", keep_aspect);
        write_field!(out, "wm_no_screen_share", no_share);
        write_focus_field(&mut out, "wm_focus", self.wm.focused());
        write_field!(out, "wm_commands", self.wm_commands);
        write_field!(out, "wm_tx_accepted", self.wm_tx_accepted);
        write_field!(out, "wm_tx_deferred", self.wm_tx_deferred);
        write_field!(out, "wm_tx_coalesced", self.wm_tx_coalesced);
        write_field!(
            out,
            "wm_tx_pending",
            u8::from(self.pending_target.is_some())
        );
        let _ = writeln!(
            out,
            "output_size={}x{}",
            self.output_width(),
            self.output_height()
        );
        write_field!(out, "wm_layout_recomputes", self.wm.layout_recomputes());
        write_field!(out, "wm_layout_cache_reuses", self.wm.layout_cache_reuses());
        out.push_str(&self.adapter.status_text());
        write_field!(out, "session_exec_live", self.session_exec.live_count());
        write_field!(
            out,
            "session_exec_spawned",
            self.session_exec.spawned_total()
        );
        write_field!(
            out,
            "session_exec_rejected",
            self.session_exec.rejected_total()
        );
        write_field!(out, "session_exec_failed", self.session_exec.failed_total());
        write_field!(out, "session_exec_reaped", self.session_exec.reaped_total());
        write_field!(
            out,
            "session_exec_startup",
            self.session_exec.startup_count()
        );
        write_field!(
            out,
            "session_exec_startup_skipped",
            self.session_exec.startup_skipped()
        );
        write_field!(out, "session_env_entries", self.session_exec.env_count());
        write_field!(
            out,
            "session_identity_signature",
            self.session_exec.identity_signature().unwrap_or("-")
        );
        write_field!(
            out,
            "session_bus_configured",
            u8::from(self.session_exec.bus_configured())
        );
        write_field!(out, "session_exec_startup_service_initialized", "unknown");
        out.push_str("session_locker_group=");
        match self.session_exec.locker_launcher_group() {
            Some(pgid) => {
                let _ = writeln!(out, "{pgid}");
            }
            None => out.push_str("-\n"),
        }
        write_field!(out, "adapter_policy_pending", self.pending_maps.len());
        write_field!(out, "adapter_policy_eval_pending", self.pending_evals.len());
        write_field!(out, "adapter_key_pending", self.adapter_key_held.len());
        write_field!(out, "hidden_commits", self.hidden_commits);
        write_field!(out, "scene_generation", self.core.scene_generation);
        write_field!(
            out,
            "scene_acked_generation",
            self.core.scene_acked_generation
        );
        write_field!(out, "scene_pending", u8::from(self.core.scene_pending()));
        write_field!(out, "scene_coalesced", self.core.scene_coalesced);
        write_field!(
            out,
            "pending_scene_callbacks",
            self.core.pending_scene_callbacks()
        );
        write_field!(out, "wm_layout", self.wm_layout_status());
        write_field!(out, "layer_count", self.layer_records.len());
        write_field!(out, "layer_mapped", self.layer_stack.mapped_count());
        write_field!(
            out,
            "layer_configured",
            self.layer_records
                .values()
                .filter(|record| record.configured)
                .count()
        );
        let area = self.usable_area_for(&self.layer_stack);
        let _ = writeln!(
            out,
            "usable_area={},{},{},{}",
            area.x, area.y, area.width, area.height
        );
        write_field!(out, "layer_layout", self.layer_layout_status());
        write_field!(out, "lock_phase", self.lock_phase.label());
        write_field!(
            out,
            "locked",
            u8::from(self.lock_phase != SessionLockPhase::Unlocked)
        );
        out.push_str("lock_owner=");
        match self.lock_owner_connection {
            Some(connection) => {
                let _ = write!(out, "{}", connection.0);
            }
            None => out.push('-'),
        }
        out.push('\n');
        write_field!(out, "lock_surfaces", self.lock_surface_records.len());
        let mut lock_surface_keys: Vec<String> = self
            .lock_surface_records
            .values()
            .map(|record| format!("{}:{}", record.connection.0, record.surface_key.surface))
            .collect();
        lock_surface_keys.sort();
        out.push_str("lock_surface_keys=");
        if lock_surface_keys.is_empty() {
            out.push('-');
        } else {
            for (index, key) in lock_surface_keys.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                out.push_str(key);
            }
        }
        out.push('\n');
        write_field!(out, "lock_outputs", self.lock_outputs.len());
        write_field!(out, "lock_outputs_committed", self.lock_outputs_committed());
        write_field!(
            out,
            "lock_outputs_secure_verified",
            self.lock_outputs_secure_verified()
        );
        write_field!(out, "lock_content_layers", self.lock_content_order.len());
        write_field!(
            out,
            "lock_required_generation",
            self.lock_required_generation
        );
        write_field!(
            out,
            "lock_retain_on_loss",
            u8::from(self.lock_retain_on_loss)
        );
        write_field!(out, "lock_rejected_requests", self.lock_rejected_requests);
        write_field!(
            out,
            "lock_rejected_unauthorized",
            self.lock_rejected_unauthorized
        );
        write_field!(
            out,
            "lock_rejected_quarantine",
            self.lock_rejected_quarantine
        );
        write_field!(
            out,
            "trusted_locker_policy",
            self.trusted_locker_policy_label()
        );
        write_field!(out, "trusted_lockers", self.config.trusted_lockers.len());
        write_field!(
            out,
            "lock_takeover_challenges",
            self.lock_takeover_challenge_count
        );
        write_field!(
            out,
            "lock_takeover_authorized",
            self.lock_takeover_authorized_count
        );
        write_field!(
            out,
            "lock_takeover_rejected_auth",
            self.lock_takeover_rejected_auth
        );
        write_field!(out, "lock_takeovers", self.lock_takeovers);
        write_field!(out, "lock_unlocks", self.lock_unlocks);
        write_field!(out, "lock_surface_commits", self.lock_surface_commits);
        write_field!(
            out,
            "theme_background",
            self.theme_background.as_deref().unwrap_or("default")
        );
        write_field!(
            out,
            "theme_foreground",
            self.theme_foreground.as_deref().unwrap_or("-")
        );
        write_field!(
            out,
            "theme_accent",
            self.theme_accent.as_deref().unwrap_or("-")
        );
        write_field!(out, "theme_source", self.theme_source_label());
        write_field!(out, "synthetic_input_events", self.synthetic_input_events);
        write_field!(out, "synthetic_input_ignored", self.synthetic_input_ignored);
        write_field!(
            out,
            "synthetic_input_rejected",
            self.synthetic_input_rejected
        );
        write_field!(
            out,
            "control_pending",
            self.control_pending.len() + self.control_in_service
        );
        let _ = writeln!(
            out,
            "capture_pending={}\ncapture_done={}\ncapture_next_seq={}",
            self.capture_pending.len(),
            self.capture_done.len(),
            self.next_capture_seq
        );
        push_bounded_ids(
            &mut out,
            "capture_pending_ids",
            self.capture_pending.keys().copied(),
        );
        push_bounded_ids(
            &mut out,
            "capture_done_ids",
            self.capture_done.keys().copied(),
        );
        write_field!(out, "control_accepted", self.control_accepted);
        write_field!(out, "control_reaped", self.control_reaped);
        write_field!(
            out,
            "input_source_enabled",
            u8::from(self.config.input_source_enabled)
        );
        write_field!(
            out,
            "input_source_connected",
            u8::from(
                self.input_source
                    .as_ref()
                    .is_some_and(|source| source.hello_done)
            )
        );
        write_field!(out, "input_source_name", self.input_source_status_name());
        write_field!(out, "input_source_caps", self.input_source_status_caps());
        write_field!(out, "input_source_accepted", self.input_source_accepted);
        write_field!(out, "input_source_events", self.input_source_events);
        write_field!(out, "input_source_rejected", self.input_source_rejected);
        write_field!(
            out,
            "input_source_disconnects",
            self.input_source_disconnects
        );
        write_field!(out, "input_source_policy", self.input_source_policy_label());
        write_field!(
            out,
            "input_source_trusted_sources",
            self.config.trusted_input_sources.len()
        );
        write_field!(out, "input_source_pending", self.input_source_pending.len());
        write_field!(
            out,
            "input_source_token_epoch",
            self.input_source_token_epoch()
        );
        write_field!(out, "input_source_epoch", self.input_source_epoch());
        write_field!(
            out,
            "input_source_epoch_fenced",
            self.input_source_epoch_fenced
        );
        write_field!(
            out,
            "input_source_token_rejected",
            self.input_source_token_rejected
        );
        write_field!(out, "keymap_generation", self.keymap.generation());
        write_field!(out, "keymap_installs", self.keymap.installed_count());
        write_field!(out, "keymap_rejected", self.keymap.rejected_count());
        write_field!(out, "keymap_last_error", self.keymap.last_error());
        write_field!(out, "journal_capacity", self.journal.capacity());
        write_field!(out, "journal_total", self.journal.total_recorded());
        write_field!(out, "journal_stored", self.journal.len());
        write_field!(out, "journal_dropped", self.journal.dropped());
        out
    }
}
