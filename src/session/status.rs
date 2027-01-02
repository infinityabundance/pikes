//! Bounded status, Omarchy state, journal and layout text formatting.
//! Extracted from the session authority orchestration module (no behavior
//! change; read-only formatting over authority-owned state).

use super::control_plane::{
    fault_last_class_label, presentation_mode_label, snapshot_transport_label, worker_phase_label,
};
use super::*;
use std::fmt::Write as _;

#[inline(never)]
pub(super) fn write_field_value(out: &mut String, name: &str, value: &dyn std::fmt::Display) {
    out.push_str(name);
    out.push('=');
    let _ = write!(out, "{value}");
    out.push('\n');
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

#[inline(never)]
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

#[inline(never)]
fn push_hex(out: &mut String, input: &str) {
    crate::hex::encode_into(out, input);
}

#[inline(never)]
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
#[inline(never)]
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

#[inline(never)]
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
    pub(super) fn arena_stats(&self) -> (usize, usize, u64, u64) {
        match self.arena.as_ref() {
            Some(arena) => (
                arena.len(),
                arena.free_bytes(),
                arena.allocations(),
                arena.reuses(),
            ),
            None => (0, 0, 0, 0),
        }
    }

    pub(super) fn recovery_event_summary(&self) -> (&'static str, u64, u64, u64) {
        match self.journal.last_matching(is_recovery_journal_kind) {
            Some(record) => (
                record.kind.label(),
                record.seq,
                record.state_generation,
                record.epoch,
            ),
            None => ("none", 0, 0, 0),
        }
    }

    fn layer_geometry(&self, surface: &crate::core::layer::LayerSurface) -> (i32, i32, u32, u32) {
        match compute_geometry(
            &surface.state,
            self.config.output_width,
            self.config.output_height,
        ) {
            Ok(rect) => (rect.x, rect.y, rect.width, rect.height),
            Err(_) => (0, 0, 0, 0),
        }
    }

    #[inline(never)]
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
    #[inline(never)]
    pub(super) fn omarchy_state_text(&self) -> String {
        let mut out = String::new();
        write_field!(out, "v", 1);
        write_field!(out, "session_id", self.authority_session_id);
        write_field!(out, "pid", std::process::id());
        write_field!(out, "wl_socket", self.config.socket_name);
        write_field!(out, "session_time", self.session_started_epoch_s);
        // Fixed single output advertised by the authority (`HEADLESS-1`,
        // `wl_output` scale Integer(1)).
        write_field!(out, "output_name", "HEADLESS-1");
        write_field!(out, "output_width", self.config.output_width);
        write_field!(out, "output_height", self.config.output_height);
        write_field!(out, "output_scale", 1);
        write_field!(out, "wm", u8::from(self.config.wm_enabled));
        // Effective closed Pikes policy facts reported to the external
        // compatibility adapter (no rounding, animations, blur, shadows or
        // automatic config-file reload; config errors are reported).
        let wm_cfg = self.wm.config;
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
        let current = self.wm.current;
        write_field!(out, "workspace", current + 1);
        write_field!(out, "workspace_count", WORKSPACE_COUNT);
        for workspace in 0..WORKSPACE_COUNT {
            let (ws, active) = (workspace + 1, u8::from(workspace == current));
            let count = self.wm.workspace_windows(workspace).len();
            let layout = self.wm.workspace_layout_label(workspace);
            let _ = writeln!(out, "workspace_entry={ws},{active},{count},{layout}");
        }
        for (slot, name) in self.wm.specials.iter().enumerate() {
            let workspace = WORKSPACE_COUNT + slot;
            let ws = workspace + 1;
            let name = name.as_str();
            let active = u8::from(self.wm.active_special_workspace() == Some(workspace));
            let count = self.wm.workspace_windows(workspace).len();
            let _ = writeln!(out, "special_entry={ws},{name},{active},{count}");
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
        let v = u8::from(self.lock_phase != SessionLockPhase::Unlocked);
        write_field!(out, "locked", v);
        write_field!(out, "lock_phase", self.lock_phase.label());
        write_field!(out, "dpms_status", u8::from(!self.core.dpms_off));
        // Truthful Hyprland status backend: only the parent-Wayland (nested)
        // presenter is a `wayland` backend; no DRM presenter exists yet
        // (a future DRM presenter would report `drm`).
        let backend = if self.presenter.current == PresenterMode::Nested {
            "wayland"
        } else {
            "error"
        };
        write_field!(out, "backend", backend);
        write_field!(out, "theme_source", self.theme_source_label());
        let v = self.theme_background.as_deref().unwrap_or("-");
        write_field!(out, "theme_background", v);
        let v = self.theme_foreground.as_deref().unwrap_or("-");
        write_field!(out, "theme_foreground", v);
        let v = self.theme_accent.as_deref().unwrap_or("-");
        write_field!(out, "theme_accent", v);
        let area = self.usable_area_for(&self.layer_stack);
        let (ax, ay, aw, ah) = (area.x, area.y, area.width, area.height);
        let _ = writeln!(out, "usable_area={ax},{ay},{aw},{ah}");
        write_field!(out, "layers_mapped", self.layer_stack.mapped_count());
        let mut layer_surfaces: Vec<&crate::core::layer::LayerSurface> =
            self.layer_stack.iter_surfaces().collect();
        crate::core::sort::sort_by_key(&mut layer_surfaces, |surface| (surface.order, surface.key));
        for surface in layer_surfaces {
            let (x, y, w, h) = self.layer_geometry(surface);
            let onscreen = surface.mapped && self.core.visible.contains(&surface.key);
            let mut line = String::new();
            let _ = write!(
                line,
                "layer={}:{},",
                surface.key.connection.0, surface.key.surface
            );
            push_hex(&mut line, &surface.namespace);
            let layer = surface.state.layer.as_u32();
            let (m, on, ord) = (u8::from(surface.mapped), u8::from(onscreen), surface.order);
            let _ = writeln!(line, ",{layer},{x},{y},{w},{h},{m},{on},{ord}");
            let (c, s) = (surface.key.connection.0, surface.key.surface);
            let pid = self.clients.pid_for(surface.key.connection);
            let _ = writeln!(line, "layer_pid={c}:{s},{pid}");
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
                let (c, s) = (key.connection.0, key.surface);
                let id = self.window_id_for(*key).unwrap_or(0);
                let floating = u8::from(self.wm.is_floating(*key));
                let fs = self.wm.fullscreen_mode(*key) as u8;
                let fs_client = self.wm.client_fullscreen_mode(*key) as u8;
                let _ = writeln!(
                    scratch,
                    "window_meta={c}:{s},{id},{floating},{fs},{fs_client}"
                );
                let tags = self.wm.window_tags(*key);
                if !tags.is_empty() {
                    let _ = write!(scratch, "window_tags={}:{}", key.connection.0, key.surface);
                    for tag in tags {
                        let _ = write!(scratch, ",{tag}");
                    }
                    scratch.push('\n');
                }
                let pinned = u8::from(self.wm.is_pinned(*key));
                let _ = writeln!(scratch, "window_pin={c}:{s},{pinned}");
                let (oa, oi) = self.wm.window_effective_opacity(*key);
                let op = u8::from(self.wm.window_opaque(*key));
                let _ = writeln!(scratch, "window_opacity={c}:{s},{oa},{oi},{op}");
                let pid = self.clients.pid_for(key.connection);
                let _ = writeln!(scratch, "window_pid={c}:{s},{pid}");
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

    #[inline(never)]
    pub(super) fn window_labels(&self, key: SurfaceKey) -> (&str, &str) {
        let Some(surface) = self.surfaces.get(&key) else {
            return ("", "");
        };
        let Some(record) = self.xdg_records.get(&surface.id()) else {
            return ("", "");
        };
        (record.app_id.as_str(), record.title.as_str())
    }

    #[inline(never)]
    pub(super) fn journal_text(&self) -> String {
        let snapshot = self.journal.snapshot(MAX_SNAPSHOT_RECORDS);
        let mut out = String::new();
        out.push_str("ok\n");
        write_field!(out, "journal_capacity", snapshot.capacity);
        write_field!(out, "journal_total", snapshot.total);
        write_field!(out, "journal_dropped", snapshot.dropped);
        write_field!(out, "journal_stored", snapshot.stored);
        write_field!(out, "journal_omitted", snapshot.omitted);
        write_field!(out, "journal_truncated", u8::from(snapshot.truncated));
        let v = snapshot.oldest_stored_seq.unwrap_or(0);
        write_field!(out, "journal_oldest_seq", v);
        let v = snapshot.newest_stored_seq.unwrap_or(0);
        write_field!(out, "journal_newest_seq", v);
        write_field!(out, "journal_returned", snapshot.records.len());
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
        out.push_str("end\n");
        out
    }

    /// Bounded, redacted, read-only structured diagnostic record.
    ///
    /// Fixed closed field set, ASCII `key=value` lines, single-line values.
    /// Values are authority-owned numeric counters or closed enum labels only:
    /// no raw client strings (titles/app_id), input events/keycodes, pixels,
    /// clipboard, paths, credentials, environment or PIDs are ever emitted.
    /// Total payload is bounded by `MAX_DIAGNOSE_BYTES`.
    #[inline(never)]
    pub(super) fn diagnose_text(&self) -> String {
        let (event_label, event_seq, event_gen, event_epoch) = self.recovery_event_summary();
        let fallback_reason = self
            .presenter
            .fallback_reason
            .map(FallbackReason::label)
            .unwrap_or("none");
        let (arena_bytes, arena_free_bytes, arena_allocations, arena_reuses) = self.arena_stats();
        use crate::core::diagnose::{DiagnoseBuilder, DIAGNOSE_VERSION};
        let (lock_outputs_committed, lock_outputs_secure_verified) = self.lock_output_counts();
        let mut b = DiagnoseBuilder::new();
        b.numeric("diagnose_version", u64::from(DIAGNOSE_VERSION));
        b.label("scope", "session-authority");
        b.label("redaction", "closed-numeric-labels");
        b.label("component_authority", "pikes-session");
        b.label("authority_session_id", &self.authority_session_id);
        b.numeric("authority_state_generation", self.state_generation);
        let v = presentation_mode_label(self.config.in_process_presenter);
        b.label("presentation_mode", v);
        b.label("worker_presenter", self.presenter.current.label());
        b.label("worker_phase", worker_phase_label(self.core.phase));
        b.numeric("worker_epoch", self.core.epoch.0);
        b.numeric("worker_output_epoch", self.output_epoch);
        b.numeric("worker_retired", self.worker.retired.len() as u64);
        b.numeric("worker_retired_cap", MAX_RETIRED_WORKERS as u64);
        b.numeric("worker_restarts", u64::from(self.core.restart_attempts));
        let v = u64::from(self.core.consecutive_failures);
        b.numeric("worker_consecutive_failures", v);
        b.numeric("worker_spawns", self.workers_spawned);
        b.numeric("worker_spawn_refusals", self.spawn_refusals);
        let v = fault_last_class_label(self.core.last_failure);
        b.label("fault_last_class", v);
        let v = u64::from(self.core.restore_in_progress());
        b.numeric("recovery_in_progress", v);
        b.label("recovery_last_event", event_label);
        b.numeric("recovery_last_event_seq", event_seq);
        b.numeric("recovery_last_event_gen", event_gen);
        b.numeric("recovery_last_event_epoch", event_epoch);
        b.numeric("recovery_last_detect_us", self.last_detect_us);
        b.numeric("recovery_last_recover_us", self.last_recover_us);
        let v = self.core.restore_watermark().unwrap_or(0);
        b.numeric("recovery_restore_watermark", v);
        let v = u64::from(self.presenter.transitions);
        b.numeric("recovery_presenter_transitions", v);
        let v = self.presenter.preferred_failures;
        b.numeric("recovery_presenter_failures", v);
        let v = u64::from(self.presenter.fallback_used);
        b.numeric("recovery_fallback_used", v);
        b.label("recovery_fallback_reason", fallback_reason);
        let v = self.presenter.fallback_epoch.unwrap_or(0);
        b.numeric("recovery_fallback_epoch", v);
        b.numeric("presented_seq", self.core.presented_seq);
        b.numeric("scene_generation", self.core.scene_generation);
        b.numeric("scene_acked_generation", self.core.scene_acked_generation);
        b.numeric("scene_pending", u64::from(self.core.scene_pending()));
        b.numeric("restoring", u64::from(self.core.restore_in_progress()));
        b.numeric("outstanding_in_flight", self.core.in_flight_len() as u64);
        let v = self.core.uncompleted.len() as u64;
        b.numeric("outstanding_pending_callbacks", v);
        let v = self.core.pending_removes.len() as u64;
        b.numeric("outstanding_pending_removes", v);
        let v = self.core.pending_scene_callbacks() as u64;
        b.numeric("outstanding_pending_scene_callbacks", v);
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
        let v = u64::from(self.lock_phase != SessionLockPhase::Unlocked);
        b.numeric("locked", v);
        let v = u64::from(self.lock_owner_connection.is_some());
        b.numeric("lock_owner_present", v);
        b.numeric("lock_surfaces", self.lock_surface_records.len() as u64);
        b.numeric("lock_outputs", self.lock_outputs.len() as u64);
        b.numeric("lock_outputs_committed", lock_outputs_committed as u64);
        let v = lock_outputs_secure_verified as u64;
        b.numeric("lock_outputs_secure_verified", v);
        b.numeric("lock_rejected_requests", self.lock_rejected_requests);
        b.numeric("config_wm", u64::from(self.config.wm_enabled));
        let v = snapshot_transport_label(self.config.snapshot_transport);
        b.label("config_snapshot_transport", v);
        let v = self.config.snapshot_budget_bytes;
        b.numeric("config_snapshot_budget_bytes", v);
        let v = u64::from(self.config.input_source_enabled);
        b.numeric("config_input_source_enabled", v);
        b.label(
            "config_input_source_policy",
            self.input_source_policy_label(),
        );
        let v = self.config.trusted_input_sources.len() as u64;
        b.numeric("config_input_source_trusted_sources", v);
        let v = self.trusted_locker_policy_label();
        b.label("config_trusted_locker_policy", v);
        let v = self.config.trusted_lockers.len() as u64;
        b.numeric("config_trusted_lockers", v);
        b.label("config_theme_source", self.theme_source_label());
        b.numeric("journal_capacity", self.journal.capacity() as u64);
        b.numeric("journal_total", self.journal.total);
        b.numeric("journal_stored", self.journal.len() as u64);
        b.numeric("journal_dropped", self.journal.dropped);
        let v = self.journal.newest_stored_seq().unwrap_or(0);
        b.numeric("journal_last_seq", v);
        let out = b.finish();
        debug_assert!(out.len() <= MAX_DIAGNOSE_BYTES);
        out
    }

    #[inline(never)]
    fn layer_layout_status(&self) -> String {
        let mut surfaces: Vec<&crate::core::layer::LayerSurface> =
            self.layer_stack.iter_surfaces().collect();
        crate::core::sort::sort_by_key(&mut surfaces, |surface| (surface.order, surface.key));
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
            let (x, y, w, h) = self.layer_geometry(surface);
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

    #[inline(never)]
    pub(super) fn theme_source_label(&self) -> &'static str {
        if self.theme_background.is_some() {
            "file"
        } else {
            "default"
        }
    }

    #[inline(never)]
    pub(super) fn trusted_locker_policy_label(&self) -> &'static str {
        if self.config.trusted_lockers.is_empty() {
            "none"
        } else {
            "configured"
        }
    }

    #[inline(never)]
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

    #[inline(never)]
    pub(super) fn status_text(&self) -> String {
        let mut out = String::new();
        let now_ms = self.monotonic_ms();
        let core = &self.core;
        let presenter = &self.presenter;
        let worker = &self.worker;
        write_field!(out, "phase", worker_phase_label(core.phase));
        let presenter_closed = u8::from(
            core.phase == WorkerPhase::Degraded
                && core.last_failure == Some(FailureReason::PresenterClosed),
        );
        write_field!(out, "presenter_closed", presenter_closed);
        write_field!(out, "admission", self.admission_phase.label());
        write_field!(out, "authority_session_id", self.authority_session_id);
        write_field!(out, "authority_state_generation", self.state_generation);
        write_field!(out, "layout_generation", self.layout_generation);
        let v = presentation_mode_label(self.config.in_process_presenter);
        write_field!(out, "presenter", v);
        write_field!(out, "worker_presenter", self.presenter.current.label());
        write_field!(out, "presenter_preferred", presenter.preferred.label());
        write_field!(out, "presenter_transitions", self.presenter.transitions);
        write_field!(out, "presenter_failures", presenter.preferred_failures);
        write_field!(out, "fallback_threshold", FALLBACK_MAX_CONSECUTIVE_FAILURES);
        let v = presenter.failures_in_window(now_ms);
        write_field!(out, "presenter_failures_in_window", v);
        let v = presenter.failure_window_ms;
        write_field!(out, "presenter_failure_window_ms", v);
        let v = presenter.max_failures_in_window;
        write_field!(out, "presenter_failure_budget", v);
        write_field!(out, "fallback_used", u8::from(presenter.fallback_used));
        let fallback_reason = presenter
            .fallback_reason
            .map(FallbackReason::label)
            .unwrap_or("-");
        write_field!(out, "fallback_reason", fallback_reason);
        write_field!(out, "fallback_epoch", presenter.fallback_epoch.unwrap_or(0));
        write_field!(out, "fallback_spawns", self.fallback_spawns);
        #[cfg(feature = "lab-hooks")]
        {
            let test_presenter_fail = worker.test_presenter_fail.map(|fail| fail.label());
            let v = test_presenter_fail.unwrap_or_else(|| "-".to_string());
            write_field!(out, "test_presenter_fail", v);
        }
        write_field!(out, "epoch", self.core.epoch.0);
        write_field!(out, "worker_pid", self.worker.worker_pid.unwrap_or(0));
        write_field!(out, "restarts", self.core.restart_attempts);
        write_field!(out, "consecutive_failures", self.core.consecutive_failures);
        write_field!(out, "accepted_connections", self.core.accepted_total);
        write_field!(out, "active_connections", self.core.active.len());
        let v = u8::from(self.focus_grab.is_active());
        write_field!(out, "focus_grab_active", v);
        write_field!(out, "focus_grab_grabs", self.focus_grab.grabs.len());
        let v = self.shortcuts_inhibit.inhibitors.len();
        write_field!(out, "shortcuts_inhibitors", v);
        let v = self.shortcuts_inhibit.active_count();
        write_field!(out, "shortcuts_inhibitors_active", v);
        write_field!(out, "relative_pointers", self.relative_pointer.count());
        write_field!(out, "pointer_constraints", self.pointer_constraints.count());
        let constraints_active = u8::from(self.pointer_constraints.active_count() > 0);
        write_field!(out, "pointer_constraints_active", constraints_active);
        let v = self.global_shortcuts.managers.len();
        write_field!(out, "global_shortcut_managers", v);
        let v = self.global_shortcuts.shortcuts.len();
        write_field!(out, "global_shortcuts", v);
        write_field!(
            out,
            "idle_notifications",
            self.idle.state.notifications.len()
        );
        write_field!(out, "idle_inhibitors", self.idle.state.inhibitor_count());
        let v = self.idle.state.window_inhibitors.len();
        write_field!(out, "idle_window_inhibitors", v);
        write_field!(out, "idle_inhibited", u8::from(self.idle.state.inhibited));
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
        let v = u8::from(worker_confirmed);
        write_field!(out, "presentation_worker_confirmed", v);
        let v = u8::from(parent_acknowledged);
        write_field!(out, "presentation_parent_acknowledged", v);
        out.push_str("presentation_parent_presentation_confirmed=0\n");
        out.push_str("presentation_physical_presentation_confirmed=0\n");
        let confirmation = if parent_acknowledged {
            "parent_acknowledged"
        } else if worker_confirmed {
            "worker_confirmed"
        } else if accepted {
            "accepted"
        } else {
            "unavailable"
        };
        write_field!(out, "presentation_confirmation_level", confirmation);
        write_field!(out, "stale_rejected", self.core.stale_rejected);
        write_field!(out, "duplicates_ignored", self.core.duplicates_ignored);
        write_field!(out, "in_flight", self.core.in_flight_len());
        write_field!(out, "pending_callbacks", self.core.uncompleted.len());
        write_field!(out, "snapshots", self.snapshots.len());
        let v = self.config.snapshot_budget_bytes;
        write_field!(out, "snapshot_budget_bytes", v);
        write_field!(out, "live_snapshot_bytes", self.live_snapshot_bytes());
        let client_bytes = self.live_snapshot_bytes_for(crate::core::SnapshotClass::Client);
        let output_bytes = self.live_snapshot_bytes_for(crate::core::SnapshotClass::Output);
        write_field!(out, "client_live_snapshot_bytes", client_bytes);
        write_field!(out, "output_live_snapshot_bytes", output_bytes);
        let output_budget = crate::core::MAX_AGGREGATE_OUTPUT_SNAPSHOT_BYTES;
        write_field!(out, "output_snapshot_budget_bytes", output_budget);
        let (arena_bytes, arena_free_bytes, arena_allocations, arena_reuses) = self.arena_stats();
        write_field!(out, "arena_bytes", arena_bytes);
        write_field!(out, "arena_free_bytes", arena_free_bytes);
        write_field!(out, "arena_allocations", arena_allocations);
        write_field!(out, "arena_reuses", arena_reuses);
        write_field!(out, "arena_retiring_slots", self.arena_retire.len());
        let v = self.arena_quarantine_reclaims;
        write_field!(out, "arena_quarantine_reclaims", v);
        write_field!(out, "arena_direct_reclaims", self.arena_direct_reclaims);
        write_field!(out, "reader_epoch_entries", self.reader_epoch_entries());
        write_field!(out, "output_path", self.output_path.display());
        write_field!(out, "output_epoch", self.output_epoch);
        write_field!(out, "output_failures", self.output_failures);
        write_field!(out, "workers_spawned", self.workers_spawned);
        write_field!(out, "spawn_refusals", self.spawn_refusals);
        write_field!(out, "worker_full_recomposes", self.worker_full_recomposes);
        let v = self.worker_damage_recomposes;
        write_field!(out, "worker_damage_recomposes", v);
        write_field!(out, "worker_skipped_composes", self.worker_skipped_composes);
        write_field!(out, "worker_reused_layers", self.worker_reused_layers);
        write_field!(out, "worker_composed_pixels", self.worker_composed_pixels);
        let wo = &self.worker_output;
        write_field!(out, "worker_output_pixel_bytes", wo.pixel_bytes);
        write_field!(out, "worker_output_write_bytes", wo.write_bytes);
        write_field!(out, "worker_output_partial_writes", wo.partial_writes);
        write_field!(out, "worker_output_full_writes", wo.full_writes);
        let v = self.worker_last_reused_layers;
        write_field!(out, "worker_last_reused_layers", v);
        let v = self.worker_last_composed_pixels;
        write_field!(out, "worker_last_composed_pixels", v);
        write_field!(out, "worker_last_output_pixel_bytes", wo.last_pixel_bytes);
        write_field!(out, "worker_last_output_write_bytes", wo.last_write_bytes);
        let last_slots_valid = self.worker_output.last_slots_valid;
        write_field!(out, "worker_last_output_slots_valid", last_slots_valid);
        write_field!(out, "restoring", u8::from(self.core.restore_in_progress()));
        let v = core.restore_watermark().unwrap_or(0);
        write_field!(out, "restore_watermark", v);
        write_field!(out, "pending_restore_commits", core.restore_commits.len());
        write_field!(out, "pending_removes", self.core.pending_removes.len());
        #[cfg(feature = "lab-hooks")]
        {
            let v = worker.pending_fault.as_deref().unwrap_or("-");
            write_field!(out, "fault_armed", v);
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
        let last_error = if self.last_worker_error.is_empty() {
            "-"
        } else {
            self.last_worker_error.as_str()
        };
        write_field!(out, "last_worker_error", last_error);
        write_field!(out, "retired_workers", self.worker.retired.len());
        write_field!(out, "retired_quarantine_cap", MAX_RETIRED_WORKERS);
        write_field!(out, "quarantine_full_refusals", self.quarantine_refusals);
        let v = u8::from(self.quarantine_hold_active());
        write_field!(out, "quarantine_hold", v);
        let spawn_waiting = worker.quarantine_spawn_waiting.unwrap_or(0);
        write_field!(out, "quarantine_spawn_waiting", spawn_waiting);
        write_field!(out, "outbound_queued", self.worker_outbound.len());
        write_field!(out, "outbound_peak", self.outbound_peak);
        write_field!(out, "ipc_messages", self.ipc_messages);
        write_field!(out, "ipc_fds_passed", self.ipc_fds_passed);
        write_field!(out, "snapshot_bytes_copied", self.snapshot_bytes_copied);
        write_field!(out, "snapshots_created", self.snapshots_created);
        let v = self.snapshot_incremental_updates;
        write_field!(out, "snapshot_incremental_updates", v);
        write_field!(out, "snapshot_full_copies", self.snapshot_full_copies);
        write_focus_field(&mut out, "keyboard_focus", self.input.keyboard_focus);
        write_focus_field(&mut out, "pointer_focus", self.input.pointer_focus);
        let (pointer_x, pointer_y) = self.input.pointer_position();
        let pointer_inside = pointer_x >= 0
            && pointer_y >= 0
            && pointer_x < self.config.output_width as i32
            && pointer_y < self.config.output_height as i32;
        write_field!(out, "pointer_inside", u8::from(pointer_inside));
        let modifiers = self.input.modifiers;
        let modifiers_active =
            modifiers.depressed != 0 || modifiers.latched != 0 || modifiers.group != 0;
        write_field!(out, "modifiers_active", u8::from(modifiers_active));
        write_field!(out, "keys_down", self.input.keys_down().len());
        write_field!(out, "pointer_buttons", self.input.buttons_down().len());
        write_field!(out, "input_serial_next", self.input.next_serial);
        write_field!(out, "seat_objects", self.seat_objects);
        write_field!(out, "seat_keyboard_objects", self.keyboards.len());
        write_field!(out, "seat_pointer_objects", self.pointers.len());
        write_field!(out, "wm_enabled", u8::from(self.config.wm_enabled));
        let wm_cfg = self.wm.config;
        write_field!(out, "wm_layout_policy", self.wm.current_layout_label());
        write_field!(out, "wm_default_layout", self.wm.layout_label());
        let v = wm_cfg.scrolling_column_width;
        write_field!(out, "wm_scrolling_column_width", v);
        write_field!(out, "wm_gaps_in", wm_cfg.gaps_in);
        write_field!(out, "wm_gaps_out", wm_cfg.gaps_out);
        write_field!(out, "wm_border_size", wm_cfg.border_size);
        let _ = writeln!(out, "wm_col_active_border={:06x}", wm_cfg.active_border);
        let _ = writeln!(out, "wm_col_inactive_border={:06x}", wm_cfg.inactive_border);
        write_field!(out, "workspace", self.wm.current + 1);
        write_field!(out, "workspace_count", WORKSPACE_COUNT);
        let v = self.wm.active_special().unwrap_or("-");
        write_field!(out, "wm_special_active", v);
        write_field!(out, "wm_special_count", self.wm.specials.len());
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
        let no_follow_mouse_keys = if no_follow_keys.is_empty() {
            "-".to_string()
        } else {
            no_follow_keys
        };
        write_field!(out, "wm_no_follow_mouse_keys", no_follow_mouse_keys);
        write_field!(out, "wm_no_dim", no_dim);
        write_field!(out, "wm_idle_inhibit", idle_inhibit);
        write_field!(out, "wm_keep_aspect_ratio", keep_aspect);
        write_field!(out, "wm_no_screen_share", no_share);
        write_focus_field(&mut out, "wm_focus", self.wm.focused());
        write_field!(out, "wm_commands", self.wm_commands);
        write_field!(out, "wm_tx_accepted", self.wm_tx_accepted);
        write_field!(out, "wm_tx_deferred", self.wm_tx_deferred);
        write_field!(out, "wm_tx_coalesced", self.wm_tx_coalesced);
        let v = u8::from(self.pending_target.is_some());
        write_field!(out, "wm_tx_pending", v);
        let size = format!("{}x{}", self.config.output_width, self.config.output_height);
        let _ = writeln!(out, "output_size={size}");
        write_field!(out, "wm_layout_recomputes", self.wm.layout_recomputes.get());
        write_field!(
            out,
            "wm_layout_cache_reuses",
            self.wm.layout_cache_reuses.get()
        );
        out.push_str(&self.adapter.status_text());
        write_field!(out, "session_exec_live", self.session_exec.children.len());
        let se = &self.session_exec;
        write_field!(out, "session_exec_spawned", se.spawned_total);
        write_field!(out, "session_exec_rejected", se.rejected_total);
        write_field!(out, "session_exec_failed", se.failed_total);
        write_field!(out, "session_exec_reaped", se.reaped_total);
        write_field!(out, "session_exec_startup", se.startup_done.len());
        write_field!(out, "session_exec_startup_skipped", se.startup_skipped);
        write_field!(out, "session_env_entries", self.session_exec.env_count());
        let identity = self.session_exec.identity_signature().unwrap_or("-");
        write_field!(out, "session_identity_signature", identity);
        let v = u8::from(self.session_exec.session_bus_address.is_some());
        write_field!(out, "session_bus_configured", v);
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
        write_field!(out, "scene_acked_generation", core.scene_acked_generation);
        write_field!(out, "scene_pending", u8::from(self.core.scene_pending()));
        write_field!(out, "scene_coalesced", self.core.scene_coalesced);
        let v = core.pending_scene_callbacks();
        write_field!(out, "pending_scene_callbacks", v);
        write_field!(out, "wm_layout", self.wm_layout_status());
        write_field!(out, "layer_count", self.layer_records.len());
        write_field!(out, "layer_mapped", self.layer_stack.mapped_count());
        let layer_configured = self.layer_records.values().filter(|r| r.configured).count();
        write_field!(out, "layer_configured", layer_configured);
        let area = self.usable_area_for(&self.layer_stack);
        let (ax, ay, aw, ah) = (area.x, area.y, area.width, area.height);
        let _ = writeln!(out, "usable_area={ax},{ay},{aw},{ah}");
        write_field!(out, "layer_layout", self.layer_layout_status());
        write_field!(out, "lock_phase", self.lock_phase.label());
        let v = u8::from(self.lock_phase != SessionLockPhase::Unlocked);
        write_field!(out, "locked", v);
        write_field!(out, "dpms_status", u8::from(!self.core.dpms_off));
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
        crate::core::sort::sort(&mut lock_surface_keys);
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
        let (committed, verified) = self.lock_output_counts();
        write_field!(out, "lock_outputs_committed", committed);
        write_field!(out, "lock_outputs_secure_verified", verified);
        write_field!(out, "lock_content_layers", self.lock_content_order.len());
        let v = self.lock_required_generation;
        write_field!(out, "lock_required_generation", v);
        let v = u8::from(self.lock_retain_on_loss);
        write_field!(out, "lock_retain_on_loss", v);
        write_field!(out, "lock_rejected_requests", self.lock_rejected_requests);
        let v = self.lock_rejected_unauthorized;
        write_field!(out, "lock_rejected_unauthorized", v);
        let v = self.lock_rejected_quarantine;
        write_field!(out, "lock_rejected_quarantine", v);
        let v = self.trusted_locker_policy_label();
        write_field!(out, "trusted_locker_policy", v);
        write_field!(out, "trusted_lockers", self.config.trusted_lockers.len());
        let v = self.lock_takeover_challenge_count;
        write_field!(out, "lock_takeover_challenges", v);
        let v = self.lock_takeover_authorized_count;
        write_field!(out, "lock_takeover_authorized", v);
        let v = self.lock_takeover_rejected_auth;
        write_field!(out, "lock_takeover_rejected_auth", v);
        write_field!(out, "lock_takeovers", self.lock_takeovers);
        write_field!(out, "lock_unlocks", self.lock_unlocks);
        write_field!(out, "lock_surface_commits", self.lock_surface_commits);
        let v = self.theme_background.as_deref().unwrap_or("default");
        write_field!(out, "theme_background", v);
        let v = self.theme_foreground.as_deref().unwrap_or("-");
        write_field!(out, "theme_foreground", v);
        let v = self.theme_accent.as_deref().unwrap_or("-");
        write_field!(out, "theme_accent", v);
        write_field!(out, "theme_source", self.theme_source_label());
        write_field!(out, "synthetic_input_events", self.synthetic_input_events);
        write_field!(out, "synthetic_input_ignored", self.synthetic_input_ignored);
        let v = self.synthetic_input_rejected;
        write_field!(out, "synthetic_input_rejected", v);
        let v = self.control_pending.len() + self.control_in_service;
        write_field!(out, "control_pending", v);
        write_field!(out, "capture_pending", self.capture_pending.len());
        write_field!(out, "capture_done", self.capture_done.len());
        write_field!(out, "capture_next_seq", self.next_capture_seq);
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
        let v = u8::from(self.config.input_source_enabled);
        write_field!(out, "input_source_enabled", v);
        let v = u8::from(
            self.input_source
                .as_ref()
                .is_some_and(|source| source.hello_done),
        );
        write_field!(out, "input_source_connected", v);
        let (input_name, input_caps) = match self.input_source.as_ref() {
            Some(source) if source.hello_done => (source.name.as_str(), source.caps_label()),
            _ => ("-", "-"),
        };
        write_field!(out, "input_source_name", input_name);
        write_field!(out, "input_source_caps", input_caps);
        write_field!(out, "input_source_accepted", self.input_source_accepted);
        write_field!(out, "input_source_events", self.input_source_events);
        write_field!(out, "input_source_rejected", self.input_source_rejected);
        let v = self.input_source_disconnects;
        write_field!(out, "input_source_disconnects", v);
        write_field!(out, "input_source_policy", self.input_source_policy_label());
        let v = self.config.trusted_input_sources.len();
        write_field!(out, "input_source_trusted_sources", v);
        write_field!(out, "input_source_pending", self.input_source_pending.len());
        let v = self.input_source_token_epoch();
        write_field!(out, "input_source_token_epoch", v);
        write_field!(out, "input_source_epoch", self.input_source_epoch());
        let v = self.input_source_epoch_fenced;
        write_field!(out, "input_source_epoch_fenced", v);
        let v = self.input_source_token_rejected;
        write_field!(out, "input_source_token_rejected", v);
        write_field!(out, "keymap_generation", self.keymap.generation);
        write_field!(out, "keymap_installs", self.keymap.installed);
        write_field!(out, "keymap_rejected", self.keymap.rejected);
        write_field!(out, "keymap_last_error", self.keymap.last_error());
        write_field!(out, "journal_capacity", self.journal.capacity());
        write_field!(out, "journal_total", self.journal.total);
        write_field!(out, "journal_stored", self.journal.len());
        write_field!(out, "journal_dropped", self.journal.dropped);
        out
    }
}
