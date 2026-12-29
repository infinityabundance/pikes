//! Production control-plane protocol handler (`control <json>` on ctl.sock).
//!
//! Implements the canonical operations from `core::control`: capabilities,
//! inspect, events, validate, apply, rollback and the explicit authorized
//! agent primitive capture. All reads are single-dispatch snapshots stamped
//! with the authority state generation; mutations require the same-uid private
//! socket, an unlocked session, `--wm` and an exact expected generation. Every
//! response is rendered through the canonical validating schema builder and
//! bounded before return.

use super::control::ControlDispatch;
use super::*;
use crate::core::control::{
    parse_request_json, render_error_json, simulate_action, wm_layout_equal, ActionSimulation,
    ConfirmationLevel, ControlAction, ControlActionCode, ControlErrorCode,
    ControlPresentationOutcome, ControlRollbackOutcome, ControlTransactionOutcome, InspectTarget,
    SchemaBuilder, APPLY_SCHEMA, CONTROL_PROTOCOL, CONTROL_PROTOCOL_VERSION, DELTA_SCHEMA,
    DELTA_WINDOW_SCHEMA, DELTA_WORKSPACE_SCHEMA, EVENTS_SCHEMA, EVENT_RECORD_SCHEMA,
    INSPECT_METRICS_SCHEMA, INSPECT_POLICIES_SCHEMA, INSPECT_RECOVERY_SCHEMA,
    INSPECT_RENDERER_SCHEMA, INSPECT_RESOURCES_SCHEMA, INSPECT_SCENE_SCHEMA,
    INSPECT_SURFACE_SCHEMA, INSPECT_WORKSPACE_SCHEMA, MAX_CAPABILITIES_BYTES,
    MAX_CONTROL_RESPONSE_BYTES, MAX_EVENTS_BYTES, MAX_EVENT_RECORDS, MAX_INSPECT_BYTES,
    MAX_MUTATION_RESPONSE_BYTES, MAX_SCENE_LAYERS_REPORTED, MAX_TRANSACTION_HISTORY,
    MAX_WINDOWS_REPORTED, PARENT_PRESENTATION_EVIDENCE_AVAILABLE,
    PHYSICAL_PRESENTATION_EVIDENCE_AVAILABLE, RECT_SCHEMA, ROLLBACK_SCHEMA, SCENE_LAYER_SCHEMA,
    SURFACE_EXPLAIN_SCHEMA, VALIDATE_SCHEMA, WINDOW_ENTRY_SCHEMA, WORKSPACE_ENTRY_SCHEMA,
};
use crate::core::control_presentation::render_capabilities;
use crate::core::journal::{
    failure_code_label, fallback_reason_label, lock_event_label, presenter_mode_label,
    wm_scene_outcome_label, JournalEvent, JournalKind, JournalRecord,
};
use crate::core::MAX_IN_FLIGHT;

fn presentation_mode_label(in_process: bool) -> &'static str {
    if in_process {
        "in-process"
    } else {
        "worker"
    }
}

fn worker_phase_label(phase: WorkerPhase) -> &'static str {
    match phase {
        WorkerPhase::Starting => "starting",
        WorkerPhase::Running => "running",
        WorkerPhase::Recovering => "recovering",
        WorkerPhase::Degraded => "degraded",
    }
}

fn fault_last_class_label(reason: Option<FailureReason>) -> &'static str {
    match reason {
        None => "none",
        Some(FailureReason::Exit) => "exit",
        Some(FailureReason::Stall) => "stall",
        Some(FailureReason::Protocol) => "protocol",
        Some(FailureReason::SpawnFailed) => "spawn_failed",
        Some(FailureReason::WorkerError) => "worker_error",
        Some(FailureReason::PresenterClosed) => "presenter_closed",
    }
}

fn snapshot_transport_label(transport: SnapshotTransport) -> &'static str {
    match transport {
        SnapshotTransport::Copy => "copy",
        SnapshotTransport::Mapped => "mapped",
        SnapshotTransport::Arena => "arena",
    }
}

fn surface_key_label(key: SurfaceKey) -> String {
    format!("{}:{}", key.connection.0, key.surface)
}

fn layer_kind_label(kind: LayerKind) -> &'static str {
    match kind {
        LayerKind::Background => "background",
        LayerKind::Bottom => "bottom",
        LayerKind::Top => "top",
        LayerKind::Overlay => "overlay",
    }
}

impl SessionState {
    fn control_locked(&self) -> bool {
        self.core.lock_active() || self.lock_phase != SessionLockPhase::Unlocked
    }

    fn control_reader_epoch_entries(&self) -> usize {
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

    fn control_theme_source(&self) -> &'static str {
        if self.theme_background.is_some() {
            "file"
        } else {
            "default"
        }
    }

    fn control_peer_is_same_uid(peer: Option<ControlPeer>) -> bool {
        let Some(peer) = peer else {
            return false;
        };
        peer.uid == rustix::process::geteuid().as_raw()
    }

    fn control_common(&self, builder: &mut SchemaBuilder, op: &str) {
        builder.bool("ok", true);
        builder.label("protocol", CONTROL_PROTOCOL);
        builder.u64("protocol_version", u64::from(CONTROL_PROTOCOL_VERSION));
        builder.label("op", op);
        builder.label("authority_session_id", &self.authority_session_id);
        builder.u64("authority_state_generation", self.state_generation);
        builder.u64("layout_generation", self.layout_generation);
        builder.u64("presentation_seq", self.core.presented_seq);
    }

    fn control_error(
        &self,
        op: &str,
        code: ControlErrorCode,
        expected_layout_generation: Option<u64>,
    ) -> String {
        render_error_json(
            op,
            code,
            &self.authority_session_id,
            self.state_generation,
            self.layout_generation,
            self.core.presented_seq,
            expected_layout_generation,
            None,
            None,
        )
    }

    fn control_bound_response(&self, response: String, bound: usize, op: &str) -> String {
        if response.len().saturating_add(1) > bound
            || response.len().saturating_add(1) > MAX_CONTROL_RESPONSE_BYTES
        {
            let err = self.control_error(op, ControlErrorCode::ResponseTooLarge, None);
            return format!("{err}\n");
        }
        format!("{response}\n")
    }

    pub(super) fn execute_control_request(
        &mut self,
        request_json: &str,
        peer: Option<ControlPeer>,
    ) -> ControlDispatch {
        let command = match parse_request_json(request_json) {
            Ok(command) => command,
            Err(error) => {
                let err = render_error_json(
                    error.op,
                    error.code,
                    &self.authority_session_id,
                    self.state_generation,
                    self.layout_generation,
                    self.core.presented_seq,
                    None,
                    None,
                    None,
                );
                return ControlDispatch::Reply(format!("{err}\n"));
            }
        };
        if !Self::control_peer_is_same_uid(peer) {
            return ControlDispatch::Reply(format!(
                "{}\n",
                self.control_error(command.op_label(), ControlErrorCode::Unauthorized, None)
            ));
        }
        let op_label = command.op_label();
        if let crate::core::control::ControlCommand::Capture {
            window_id,
            expected_layout_generation,
            expected_hierarchy_generation,
            expected_session_id,
        } = &command
        {
            return match self.capture_start(
                *window_id,
                *expected_layout_generation,
                *expected_hierarchy_generation,
                expected_session_id.as_deref(),
                peer,
            ) {
                Ok(capture_id) => ControlDispatch::CapturePending(capture_id),
                Err(error) => {
                    let freshness = (error.code == ControlErrorCode::CaptureUnavailable)
                        .then_some("unavailable");
                    ControlDispatch::Reply(format!(
                        "{}\n",
                        self.capture_error_for(
                            error.code,
                            freshness,
                            error.expected_hierarchy_generation,
                            error.current_hierarchy_generation,
                        )
                    ))
                }
            };
        }
        if let crate::core::control::ControlCommand::Input {
            window_id,
            expected_layout_generation,
            expected_hierarchy_generation,
            expected_session_id,
            action,
        } = &command
        {
            let response = self.input_dispatch(
                *window_id,
                *expected_layout_generation,
                *expected_hierarchy_generation,
                expected_session_id,
                *action,
                peer,
            );
            return ControlDispatch::Reply(format!("{}\n", response));
        }
        let (response, bound) = match command {
            crate::core::control::ControlCommand::Capabilities => {
                (render_capabilities(), MAX_CAPABILITIES_BYTES)
            }
            crate::core::control::ControlCommand::Inspect { target } => {
                (self.control_render_inspect(target), MAX_INSPECT_BYTES)
            }
            crate::core::control::ControlCommand::Events { since } => {
                (self.control_render_events(since), MAX_EVENTS_BYTES)
            }
            crate::core::control::ControlCommand::Validate {
                action,
                expected_layout_generation,
                expected_session_id,
            } => (
                self.control_render_validate(
                    action,
                    expected_layout_generation,
                    expected_session_id.as_deref(),
                ),
                MAX_MUTATION_RESPONSE_BYTES,
            ),
            crate::core::control::ControlCommand::Apply {
                action,
                expected_layout_generation,
                expected_session_id,
            } => (
                self.control_render_apply(action, expected_layout_generation, &expected_session_id),
                MAX_MUTATION_RESPONSE_BYTES,
            ),
            crate::core::control::ControlCommand::Rollback {
                txn,
                expected_layout_generation,
                expected_session_id,
            } => (
                self.control_render_rollback(txn, expected_layout_generation, &expected_session_id),
                MAX_MUTATION_RESPONSE_BYTES,
            ),
            crate::core::control::ControlCommand::Capture { .. }
            | crate::core::control::ControlCommand::Input { .. } => unreachable!(),
        };
        ControlDispatch::Reply(self.control_bound_response(response, bound, op_label))
    }

    // -----------------------------------------------------------------------
    // Inspect
    // -----------------------------------------------------------------------

    fn control_render_inspect(&self, target: InspectTarget) -> String {
        let json = match target {
            InspectTarget::Workspace => self.control_render_inspect_workspace(),
            InspectTarget::Scene => self.control_render_inspect_scene(),
            InspectTarget::Renderer => self.control_render_inspect_renderer(),
            InspectTarget::Resources => self.control_render_inspect_resources(),
            InspectTarget::Policies => self.control_render_inspect_policies(),
            InspectTarget::Recovery => self.control_render_inspect_recovery(),
            InspectTarget::Metrics => self.control_render_inspect_metrics(),
            InspectTarget::Surface { surface, explain } => {
                self.control_render_inspect_surface(surface.key(), explain)
            }
        };
        match json {
            Ok(json) => json,
            Err(_) => self.control_error("inspect", ControlErrorCode::InternalError, None),
        }
    }

    fn control_window_configure(&self, key: SurfaceKey) -> (u32, u32, bool) {
        let record = self
            .surfaces
            .get(&key)
            .and_then(|surface| self.xdg_records.get(&surface.id()));
        match record {
            Some(record) => {
                let (w, h) = record.configured_size.unwrap_or((0, 0));
                (w, h, record.configured_active)
            }
            None => (0, 0, false),
        }
    }

    fn control_render_inspect_workspace(&self) -> Result<String, String> {
        let current = self.wm.current_workspace();
        let area = self.usable_area_for(&self.layer_stack);
        let mut workspace_items = Vec::new();
        let mut window_items = Vec::new();
        let mut total = 0usize;
        let mut truncated = false;
        for workspace in 0..WORKSPACE_COUNT {
            let order = self.wm.workspace_windows(workspace);
            let layout = self
                .wm
                .layout_in_output(workspace, self.wm_output_rect(), area);
            let visible_count = if workspace == current {
                layout.iter().filter(|(_, tile)| !tile.is_empty()).count()
            } else {
                0
            };
            let mut order_labels = Vec::new();
            for key in order {
                order_labels.push(surface_key_label(*key));
            }
            let order_refs: Vec<&str> = order_labels.iter().map(String::as_str).collect();
            let focus = self.wm.focused_in(workspace).map(surface_key_label);
            let mut entry = SchemaBuilder::new(&WORKSPACE_ENTRY_SCHEMA);
            entry.u64("id", workspace as u64 + 1);
            entry.bool("active", workspace == current);
            entry.null_label("focus", focus.as_deref());
            entry.u64("window_count", order.len() as u64);
            entry.u64("visible_count", visible_count as u64);
            entry.array_labels("order", &order_refs);
            workspace_items.push(entry.finish()?);
            for (index, key) in order.iter().enumerate() {
                total += 1;
                if window_items.len() >= MAX_WINDOWS_REPORTED {
                    truncated = true;
                    continue;
                }
                let tile = layout.get(index).map(|(_, tile)| *tile).unwrap_or_default();
                let scene = self.core.scene.get(key);
                let (src_w, src_h, scene_generation) = match scene {
                    Some(layer) => (layer.width, layer.height, layer.generation),
                    None => (0, 0, 0),
                };
                let (cfg_w, cfg_h, cfg_active) = self.control_window_configure(*key);
                let (app_id, title) = self.window_labels(*key);
                let focused = self.wm.focused_in(workspace) == Some(*key);
                let visible = workspace == current && !tile.is_empty();
                let mut w = SchemaBuilder::new(&WINDOW_ENTRY_SCHEMA);
                w.label("key", &surface_key_label(*key));
                w.u64("window_id", self.window_id_for(*key).unwrap_or(0));
                w.u64("workspace", workspace as u64 + 1);
                w.u64("index", index as u64);
                w.i64("x", i64::from(tile.x));
                w.i64("y", i64::from(tile.y));
                w.u64("width", u64::from(tile.width));
                w.u64("height", u64::from(tile.height));
                w.u64("src_width", u64::from(src_w));
                w.u64("src_height", u64::from(src_h));
                w.u64("configured_width", u64::from(cfg_w));
                w.u64("configured_height", u64::from(cfg_h));
                w.bool("configured_active", cfg_active);
                w.bool("focused", focused);
                w.bool("floating", self.wm.is_floating(*key));
                w.bool("fullscreen", self.wm.is_fullscreen(*key));
                w.bool("visible", visible);
                w.bool("scene_present", scene.is_some());
                w.u64("scene_generation", scene_generation);
                w.text("app_id", &app_id);
                w.text("title", &title);
                window_items.push(w.finish()?);
            }
        }
        let mut rect = SchemaBuilder::new(&RECT_SCHEMA);
        rect.i64("x", i64::from(area.x));
        rect.i64("y", i64::from(area.y));
        rect.u64("width", u64::from(area.width));
        rect.u64("height", u64::from(area.height));
        let rect_json = rect.finish()?;
        let focus = self.wm.focused().map(surface_key_label);
        let mut b = SchemaBuilder::new(&INSPECT_WORKSPACE_SCHEMA);
        self.control_common(&mut b, "inspect");
        b.label("target", "workspace");
        b.u64("workspace", current as u64 + 1);
        b.u64("workspace_count", WORKSPACE_COUNT as u64);
        b.null_label("focus", focus.as_deref());
        b.raw("usable_area", "object", &rect_json);
        b.label("metadata_policy", "untrusted_desktop_metadata");
        b.u64("windows_total", total as u64);
        b.u64("windows_emitted", window_items.len() as u64);
        b.bool("truncated", truncated);
        b.array_objects("workspaces", &workspace_items);
        b.array_objects("windows", &window_items);
        b.finish()
    }

    fn control_render_inspect_scene(&self) -> Result<String, String> {
        let empty = BTreeSet::new();
        let layers = self.visible_layers_for(&self.wm, &self.layer_stack, &[], &empty);
        let retained_count = self.core.scene.len();
        let hidden_retained = self
            .core
            .scene
            .keys()
            .filter(|key| !self.core.visible.contains(*key))
            .count();
        let mut layer_items = Vec::new();
        let mut truncated = false;
        for (index, layer) in layers.iter().enumerate() {
            if index >= MAX_SCENE_LAYERS_REPORTED {
                truncated = true;
                break;
            }
            let kind = self
                .layer_stack
                .get(layer.surface)
                .map(|surface| layer_kind_label(surface.state.layer))
                .unwrap_or("toplevel");
            let mut b = SchemaBuilder::new(&SCENE_LAYER_SCHEMA);
            b.u64("stack_index", index as u64);
            b.label("surface", &surface_key_label(layer.surface));
            if let Some(window_id) = self.window_id_for(layer.surface) {
                b.u64("window_id", window_id);
            }
            b.label("kind", kind);
            b.i64("x", i64::from(layer.x));
            b.i64("y", i64::from(layer.y));
            b.u64("tile_width", u64::from(layer.tile_width));
            b.u64("tile_height", u64::from(layer.tile_height));
            b.u64("src_width", u64::from(layer.width));
            b.u64("src_height", u64::from(layer.height));
            b.u64("generation", layer.generation);
            b.u64("snapshot_id", layer.snapshot.0);
            b.bool("visible", true);
            layer_items.push(b.finish()?);
        }
        let mut b = SchemaBuilder::new(&INSPECT_SCENE_SCHEMA);
        self.control_common(&mut b, "inspect");
        b.label("target", "scene");
        b.u64("scene_generation", self.core.scene_generation);
        b.u64("scene_acked_generation", self.core.scene_acked_generation);
        let accepted = self.core.scene_generation > 0;
        let worker_confirmed = self.core.phase == WorkerPhase::Running
            && accepted
            && self.core.scene_acked_generation >= self.core.scene_generation;
        let parent_acknowledged = worker_confirmed && self.worker_parent_acknowledged;
        b.label(
            "confirmation_level",
            if parent_acknowledged {
                ConfirmationLevel::ParentAcknowledged.label()
            } else if worker_confirmed {
                ConfirmationLevel::WorkerConfirmed.label()
            } else if accepted {
                ConfirmationLevel::Accepted.label()
            } else {
                "unavailable"
            },
        );
        b.bool("parent_acknowledged", parent_acknowledged);
        b.bool(
            "parent_presentation_confirmed",
            PARENT_PRESENTATION_EVIDENCE_AVAILABLE,
        );
        b.bool(
            "physical_presentation_confirmed",
            PHYSICAL_PRESENTATION_EVIDENCE_AVAILABLE,
        );
        b.bool("locked", self.control_locked());
        b.u64("visible_count", layers.len() as u64);
        b.u64("retained_count", retained_count as u64);
        b.u64("hidden_retained", hidden_retained as u64);
        b.bool("truncated", truncated);
        b.array_objects("layers", &layer_items);
        b.finish()
    }

    fn control_render_inspect_renderer(&self) -> Result<String, String> {
        let now_ms = u64::from(self.now_ms());
        let mut b = SchemaBuilder::new(&INSPECT_RENDERER_SCHEMA);
        self.control_common(&mut b, "inspect");
        b.label("target", "renderer");
        b.label(
            "presentation_mode",
            presentation_mode_label(self.config.in_process_presenter),
        );
        b.label("worker_presenter", self.presenter.current().label());
        b.label("presenter_preferred", self.presenter.preferred().label());
        b.label("worker_phase", worker_phase_label(self.core.phase));
        b.u64("worker_epoch", self.core.epoch.0);
        b.u64("output_epoch", self.output_epoch);
        b.u64("worker_spawns", self.workers_spawned);
        b.u64("worker_spawn_refusals", self.spawn_refusals);
        b.u64("worker_restarts", u64::from(self.core.restart_attempts));
        b.u64(
            "worker_consecutive_failures",
            u64::from(self.core.consecutive_failures),
        );
        b.u64("worker_retired", self.worker.retired.len() as u64);
        b.u64("worker_retired_cap", MAX_RETIRED_WORKERS as u64);
        b.u64(
            "presenter_transitions",
            u64::from(self.presenter.transitions()),
        );
        b.u64("presenter_failures", self.presenter.preferred_failures());
        b.bool("fallback_used", self.presenter.fallback_used());
        b.label(
            "fallback_reason",
            self.presenter
                .fallback_reason()
                .map(FallbackReason::label)
                .unwrap_or("none"),
        );
        b.u64(
            "fallback_epoch",
            self.presenter.fallback_epoch().unwrap_or(0),
        );
        b.u64(
            "fallback_threshold",
            u64::from(FALLBACK_MAX_CONSECUTIVE_FAILURES),
        );
        b.u64(
            "fallback_failures_in_window",
            u64::from(self.presenter.failures_in_window(now_ms)),
        );
        b.u64("fallback_window_ms", self.presenter.failure_window_ms());
        b.u64(
            "fallback_budget",
            u64::from(self.presenter.max_failures_in_window()),
        );
        b.bool("wm_enabled", self.config.wm_enabled);
        b.u64("scene_generation", self.core.scene_generation);
        b.u64("scene_acked_generation", self.core.scene_acked_generation);
        let worker_confirmed = self.core.presented_seq > 0;
        let parent_acknowledged = worker_confirmed && self.worker_parent_acknowledged;
        b.bool(
            "presenter_closed",
            self.core.phase == WorkerPhase::Degraded
                && self.core.last_failure == Some(FailureReason::PresenterClosed),
        );
        b.bool("worker_confirmed", worker_confirmed);
        b.bool("parent_acknowledged", parent_acknowledged);
        b.bool(
            "parent_presentation_confirmed",
            PARENT_PRESENTATION_EVIDENCE_AVAILABLE,
        );
        b.bool(
            "physical_presentation_confirmed",
            PHYSICAL_PRESENTATION_EVIDENCE_AVAILABLE,
        );
        b.finish()
    }

    fn control_render_inspect_resources(&self) -> Result<String, String> {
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
        let mut b = SchemaBuilder::new(&INSPECT_RESOURCES_SCHEMA);
        let reader_epoch_entries = self.control_reader_epoch_entries();
        self.control_common(&mut b, "inspect");
        b.label("target", "resources");
        b.u64("snapshots", self.snapshots.len() as u64);
        b.u64("live_snapshot_bytes", self.live_snapshot_bytes());
        b.u64("snapshot_budget_bytes", self.config.snapshot_budget_bytes);
        b.label(
            "snapshot_transport",
            snapshot_transport_label(self.config.snapshot_transport),
        );
        b.u64("in_flight", self.core.in_flight_len() as u64);
        b.u64("pending_callbacks", self.core.pending_callbacks() as u64);
        b.u64("pending_removes", self.core.pending_removes() as u64);
        b.u64(
            "pending_scene_callbacks",
            self.core.pending_scene_callbacks() as u64,
        );
        b.bool("scene_pending", self.core.scene_pending());
        b.bool("restoring", self.core.restore_in_progress());
        b.u64("arena_bytes", arena_bytes as u64);
        b.u64("arena_free_bytes", arena_free_bytes as u64);
        b.u64("arena_allocations", arena_allocations);
        b.u64("arena_reuses", arena_reuses);
        b.u64("arena_retiring_slots", self.arena_retire.len() as u64);
        b.u64("arena_quarantine_reclaims", self.arena_quarantine_reclaims);
        b.u64("arena_direct_reclaims", self.arena_direct_reclaims);
        b.u64("reader_epoch_entries", reader_epoch_entries as u64);
        b.u64("accepted_connections", self.core.accepted_total);
        b.u64("active_connections", self.core.active.len() as u64);
        b.u64("retired_workers", self.worker.retired.len() as u64);
        b.u64("quarantine_refusals", self.quarantine_refusals);
        b.bool("quarantine_hold", self.quarantine_hold_active());
        b.finish()
    }

    fn control_render_inspect_policies(&self) -> Result<String, String> {
        let mut b = SchemaBuilder::new(&INSPECT_POLICIES_SCHEMA);
        self.control_common(&mut b, "inspect");
        b.label("target", "policies");
        b.bool("wm_enabled", self.config.wm_enabled);
        let cfg = self.wm.config();
        b.label("wm_layout_policy", self.wm.layout_label());
        b.u64("wm_gaps_in", u64::from(cfg.gaps_in));
        b.u64("wm_gaps_out", u64::from(cfg.gaps_out));
        b.u64("wm_border_size", u64::from(cfg.border_size));
        b.label(
            "wm_col_active_border",
            &format!("{:06x}", cfg.active_border),
        );
        b.label(
            "wm_col_inactive_border",
            &format!("{:06x}", cfg.inactive_border),
        );
        b.u64("workspace_count", WORKSPACE_COUNT as u64);
        b.label(
            "snapshot_transport",
            snapshot_transport_label(self.config.snapshot_transport),
        );
        b.u64("snapshot_budget_bytes", self.config.snapshot_budget_bytes);
        b.u64(
            "fallback_threshold",
            u64::from(FALLBACK_MAX_CONSECUTIVE_FAILURES),
        );
        b.u64("fallback_window_ms", self.presenter.failure_window_ms());
        b.u64(
            "fallback_budget",
            u64::from(self.presenter.max_failures_in_window()),
        );
        b.label("lock_phase", self.lock_phase.label());
        b.bool("locked", self.control_locked());
        b.u64("lock_outputs", self.lock_outputs.len() as u64);
        b.u64(
            "lock_outputs_committed",
            self.lock_outputs_committed() as u64,
        );
        b.u64(
            "lock_outputs_secure_verified",
            self.lock_outputs_secure_verified() as u64,
        );
        b.u64("lock_required_generation", self.lock_required_generation);
        b.label(
            "trusted_locker_policy",
            if self.config.trusted_lockers.is_empty() {
                "none"
            } else {
                "configured"
            },
        );
        b.u64("trusted_lockers", self.config.trusted_lockers.len() as u64);
        b.label("input_source_policy", self.input_source_policy_label());
        b.bool("input_source_enabled", self.config.input_source_enabled);
        b.u64(
            "input_source_trusted_sources",
            self.config.trusted_input_sources.len() as u64,
        );
        b.label("theme_source", self.control_theme_source());
        b.label(
            "bindings_mode",
            if self.adapter.bindings_active() {
                "configured"
            } else {
                "default"
            },
        );
        b.u64("bindings_generation", self.adapter.bindings_generation());
        b.u64("bindings_records", self.adapter.bindings_records() as u64);
        b.bool(
            "bindings_defaults_active",
            self.adapter.bindings_defaults_active(),
        );
        b.finish()
    }

    fn control_render_inspect_recovery(&self) -> Result<String, String> {
        let recovery_event = self
            .journal
            .last_matching(super::status::is_recovery_journal_kind);
        let (event_label, event_seq, event_gen, event_epoch) = match recovery_event {
            Some(record) => (
                record.kind.label(),
                record.seq,
                record.state_generation,
                record.epoch,
            ),
            None => ("none", 0, 0, 0),
        };
        let mut b = SchemaBuilder::new(&INSPECT_RECOVERY_SCHEMA);
        self.control_common(&mut b, "inspect");
        b.label("target", "recovery");
        b.u64("worker_epoch", self.core.epoch.0);
        b.u64("output_epoch", self.output_epoch);
        b.label(
            "fault_last_class",
            fault_last_class_label(self.core.last_failure),
        );
        b.bool("recovery_in_progress", self.core.restore_in_progress());
        b.label("recovery_last_event", event_label);
        b.u64("recovery_last_event_seq", event_seq);
        b.u64("recovery_last_event_gen", event_gen);
        b.u64("recovery_last_event_epoch", event_epoch);
        b.u64("last_detect_us", self.last_detect_us);
        b.u64("last_recover_us", self.last_recover_us);
        b.u64(
            "restore_watermark",
            self.core.restore_watermark().unwrap_or(0),
        );
        b.u64(
            "presenter_transitions",
            u64::from(self.presenter.transitions()),
        );
        b.u64("presenter_failures", self.presenter.preferred_failures());
        b.bool("fallback_used", self.presenter.fallback_used());
        b.label(
            "fallback_reason",
            self.presenter
                .fallback_reason()
                .map(FallbackReason::label)
                .unwrap_or("none"),
        );
        b.u64("journal_capacity", self.journal.capacity() as u64);
        b.u64("journal_total", self.journal.total_recorded());
        b.u64("journal_stored", self.journal.len() as u64);
        b.u64("journal_dropped", self.journal.dropped());
        b.u64(
            "journal_last_seq",
            self.journal.newest_stored_seq().unwrap_or(0),
        );
        b.finish()
    }

    fn control_render_inspect_metrics(&self) -> Result<String, String> {
        let mut b = SchemaBuilder::new(&INSPECT_METRICS_SCHEMA);
        self.control_common(&mut b, "inspect");
        b.label("target", "metrics");
        b.u64("uptime_ms", self.monotonic_ms());
        b.u64("commits", self.core.commits);
        b.u64("rejected_commits", self.rejected_commits);
        b.u64("stale_rejected", self.core.stale_rejected);
        b.u64("duplicates_ignored", self.core.duplicates_ignored);
        b.u64("accepted_connections", self.core.accepted_total);
        b.u64("active_connections", self.core.active.len() as u64);
        b.u64("worker_spawns", self.workers_spawned);
        b.u64("worker_restarts", u64::from(self.core.restart_attempts));
        b.u64("worker_full_recomposes", self.worker_full_recomposes);
        b.u64("worker_damage_recomposes", self.worker_damage_recomposes);
        b.u64("worker_skipped_composes", self.worker_skipped_composes);
        b.u64("worker_reused_layers", self.worker_reused_layers);
        b.u64("worker_composed_pixels", self.worker_composed_pixels);
        b.u64("wm_commands", self.wm_commands);
        b.u64("wm_tx_accepted", self.wm_tx_accepted);
        b.u64("wm_tx_deferred", self.wm_tx_deferred);
        b.u64("wm_tx_coalesced", self.wm_tx_coalesced);
        b.bool("wm_tx_pending", self.pending_target.is_some());
        b.u64("hidden_commits", self.hidden_commits);
        b.u64("ipc_messages", self.ipc_messages);
        b.u64("ipc_fds_passed", self.ipc_fds_passed);
        b.u64("snapshots_created", self.snapshots_created);
        b.u64("snapshot_bytes_copied", self.snapshot_bytes_copied);
        b.u64("control_accepted", self.control_accepted);
        b.u64("control_reaped", self.control_reaped);
        b.u64(
            "control_pending",
            (self.control_pending.len() + self.control_in_service) as u64,
        );
        b.u64("control_applied", self.control_applied);
        b.u64("control_rejected", self.control_rejected);
        b.u64("control_rolled_back", self.control_rolled_back);
        b.u64("control_rollback_rejected", self.control_rollback_rejected);
        b.u64("control_presented", self.control_presented);
        b.u64(
            "control_presentation_superseded",
            self.control_presentation_superseded,
        );
        b.u64(
            "control_pending_presentations",
            self.control_pending_present.len() as u64,
        );
        b.u64(
            "control_history_stored",
            self.control_transactions.len() as u64,
        );
        b.u64("control_history_dropped", self.control_history_dropped);
        b.finish()
    }

    fn control_render_inspect_surface(
        &self,
        key: SurfaceKey,
        explain: bool,
    ) -> Result<String, String> {
        let tracked = self.surfaces.contains_key(&key)
            || self.wm.contains(key)
            || self.core.scene.contains_key(&key);
        let area = self.usable_area_for(&self.layer_stack);
        let workspace = self.wm.workspace_of(key);
        let order = workspace.map(|ws| self.wm.workspace_windows(ws).to_vec());
        let index = order
            .as_ref()
            .and_then(|order| order.iter().position(|entry| *entry == key));
        let tile = if workspace.is_some() {
            self.wm.rect_for(key, self.wm_output_rect(), area)
        } else {
            None
        };
        let scene = self.core.scene.get(&key);
        let (src_w, src_h, layer_generation, snapshot_id) = match scene {
            Some(layer) => (
                layer.width,
                layer.height,
                layer.generation,
                layer.snapshot.0,
            ),
            None => (0, 0, 0, 0),
        };
        let (cfg_w, cfg_h, cfg_active) = self.control_window_configure(key);
        let (app_id, title) = self.window_labels(key);
        let focused = self.wm.focused() == Some(key);
        let visible = self.core.visible.contains(&key);
        let stack_index = self.core.visible_stack_index(key);
        let mut b = SchemaBuilder::new(&INSPECT_SURFACE_SCHEMA);
        self.control_common(&mut b, "inspect");
        b.label("target", "surface");
        b.label("surface", &surface_key_label(key));
        if let Some(window_id) = self.window_id_for(key) {
            b.u64("window_id", window_id);
        }
        b.bool("tracked", tracked);
        b.bool("wm_enabled", self.config.wm_enabled);
        b.bool("locked", self.control_locked());
        b.label("metadata_policy", "untrusted_desktop_metadata");
        if let Some(ws) = workspace {
            b.u64("workspace", ws as u64 + 1);
        }
        if let Some(index) = index {
            b.u64("index", index as u64);
        }
        if let Some(tile) = tile {
            b.i64("x", i64::from(tile.x));
            b.i64("y", i64::from(tile.y));
            b.u64("width", u64::from(tile.width));
            b.u64("height", u64::from(tile.height));
        }
        if tracked {
            b.u64("src_width", u64::from(src_w));
            b.u64("src_height", u64::from(src_h));
            b.bool("focused", focused);
            b.bool("floating", self.wm.is_floating(key));
            b.bool("fullscreen", self.wm.is_fullscreen(key));
            b.bool("visible", visible);
            b.bool("scene_present", scene.is_some());
            b.u64("scene_generation", layer_generation);
            b.u64("configured_width", u64::from(cfg_w));
            b.u64("configured_height", u64::from(cfg_h));
            b.bool("configured_active", cfg_active);
            if let Some(stack) = stack_index {
                b.u64("stack_index", u64::from(stack));
            }
            b.text("app_id", &app_id);
            b.text("title", &title);
        }
        if explain {
            let explain_json = self.control_surface_explain(
                key,
                tracked,
                workspace,
                tile,
                scene,
                layer_generation,
                snapshot_id,
                cfg_w,
                cfg_h,
                cfg_active,
                focused,
                visible,
                stack_index,
            )?;
            b.raw("explain", "object", &explain_json);
        }
        b.finish()
    }

    #[allow(clippy::too_many_arguments)]
    fn control_surface_explain(
        &self,
        key: SurfaceKey,
        tracked: bool,
        workspace: Option<usize>,
        tile: Option<TileRect>,
        scene: Option<&Layer>,
        layer_generation: u64,
        snapshot_id: u64,
        cfg_w: u32,
        cfg_h: u32,
        cfg_active: bool,
        focused: bool,
        visible: bool,
        stack_index: Option<u32>,
    ) -> Result<String, String> {
        let current = self.wm.current_workspace();
        let wm_tracked = self.wm.contains(key);
        let hidden_reason = if self.control_locked() {
            "locked_override"
        } else if !tracked {
            "not_mapped"
        } else if wm_tracked {
            match workspace {
                Some(ws) if ws != current => "hidden_workspace",
                Some(_) if tile.is_none_or(|t| t.is_empty()) => "tile_rect_empty",
                Some(_) if visible => "visible",
                _ => "not_mapped",
            }
        } else if visible {
            "visible"
        } else {
            "not_mapped"
        };
        let tile_verified = wm_tracked && tile.is_some();
        let tile = tile.unwrap_or_default();
        let configure_verified = tracked
            && self
                .surfaces
                .get(&key)
                .is_some_and(|surface| self.xdg_records.contains_key(&surface.id()));
        let configure_matches_tile = configure_verified
            && tile_verified
            && !tile.is_empty()
            && cfg_w == tile.width
            && cfg_h == tile.height
            && cfg_active == (focused && visible);
        let buffer_verified = scene.is_some();
        let stacking_verified = stack_index.is_some();
        let present_verified = visible
            && self.core.phase == WorkerPhase::Running
            && self.core.scene_generation > 0
            && self.core.scene_acked_generation >= self.core.scene_generation
            && self.core.visible.contains(&key);
        let focus_reason = if focused && wm_tracked {
            "wm_focus"
        } else if wm_tracked {
            match workspace {
                Some(ws) if ws != current => "workspace_hidden",
                _ => "not_focused",
            }
        } else {
            "not_tracked"
        };
        let mut codes: Vec<&str> = Vec::new();
        match hidden_reason {
            "hidden_workspace" => codes.push("hidden_workspace"),
            "locked_override" => codes.push("locked_override"),
            "not_mapped" => codes.push("not_mapped"),
            "tile_rect_empty" => codes.push("tile_rect_empty"),
            "visible" => codes.push("visible"),
            _ => {}
        }
        if tile_verified {
            codes.push("tile_rect");
        }
        if stacking_verified {
            codes.push("stacking_order");
        }
        if configure_verified {
            codes.push("configure_state");
        }
        if buffer_verified {
            codes.push("buffer_transport");
        }
        if present_verified {
            codes.push("present_verified");
            codes.push("worker_confirmed");
        }
        let parent_acknowledged = present_verified && self.worker_parent_acknowledged;
        if parent_acknowledged {
            codes.push("parent_acknowledged");
        }
        codes.push("focus_reason");
        let unavailable = [
            "client_pixel_content",
            "layer_opacity_occlusion",
            "worker_internal_frame_state",
            "parent_presentation_confirmed",
            "physical_presentation_confirmed",
        ];
        let mut rect_json = None;
        if tile_verified {
            let mut r = SchemaBuilder::new(&RECT_SCHEMA);
            r.i64("x", i64::from(tile.x));
            r.i64("y", i64::from(tile.y));
            r.u64("width", u64::from(tile.width));
            r.u64("height", u64::from(tile.height));
            rect_json = Some(r.finish()?);
        }
        let mut b = SchemaBuilder::new(&SURFACE_EXPLAIN_SCHEMA);
        b.array_labels("decision_codes", &codes);
        b.label("hidden_reason", hidden_reason);
        b.bool("tile_rect_verified", tile_verified);
        if let Some(rect_json) = rect_json.as_deref() {
            b.raw("tile_rect", "object", rect_json);
        }
        b.bool("focus_verified", wm_tracked);
        b.label("focus_reason", focus_reason);
        b.bool("configure_verified", configure_verified);
        b.u64("configured_width", u64::from(cfg_w));
        b.u64("configured_height", u64::from(cfg_h));
        b.bool("configured_active", cfg_active);
        b.bool("configure_matches_tile", configure_matches_tile);
        b.bool("buffer_verified", buffer_verified);
        b.label(
            "buffer_transport",
            snapshot_transport_label(self.config.snapshot_transport),
        );
        b.u64("snapshot_id", snapshot_id);
        b.u64("layer_generation", layer_generation);
        b.bool("stacking_verified", stacking_verified);
        b.u64("stack_index", u64::from(stack_index.unwrap_or(0)));
        b.bool("present_verified", present_verified);
        b.bool("worker_confirmed", present_verified);
        b.bool("parent_acknowledged", parent_acknowledged);
        b.bool(
            "parent_presentation_confirmed",
            PARENT_PRESENTATION_EVIDENCE_AVAILABLE,
        );
        b.bool(
            "physical_presentation_confirmed",
            PHYSICAL_PRESENTATION_EVIDENCE_AVAILABLE,
        );
        b.label(
            "confirmation_level",
            if parent_acknowledged {
                ConfirmationLevel::ParentAcknowledged.label()
            } else if present_verified {
                ConfirmationLevel::WorkerConfirmed.label()
            } else {
                "unavailable"
            },
        );
        b.u64("scene_generation", self.core.scene_generation);
        b.u64("scene_acked_generation", self.core.scene_acked_generation);
        b.array_labels("unavailable", &unavailable);
        b.finish()
    }

    // -----------------------------------------------------------------------
    // Events
    // -----------------------------------------------------------------------

    fn control_event_json(&self, record: JournalRecord) -> Result<String, String> {
        let mut b = SchemaBuilder::new(&EVENT_RECORD_SCHEMA);
        b.u64("seq", record.seq);
        b.u64("epoch", record.epoch);
        b.u64("generation", record.state_generation);
        b.u64("layout_generation", record.layout_generation);
        b.u64("presentation_seq", record.presentation_seq);
        b.label("session_id", &self.authority_session_id);
        b.label("kind", record.kind.label());
        b.u64("a", record.a);
        b.u64("b", record.b);
        b.u64("c", record.c);
        b.u64("d", record.d);
        let mut confirmation = None;
        match record.kind {
            JournalKind::ControlTransaction => {
                let action = ControlActionCode::from_code(record.a)
                    .map(ControlActionCode::label)
                    .unwrap_or("unknown");
                let outcome = ControlTransactionOutcome::from_code(record.b)
                    .map(ControlTransactionOutcome::label)
                    .unwrap_or("unknown");
                b.label("action", action);
                b.label("outcome", outcome);
                b.u64("txn", record.c);
                if outcome == "applied" {
                    confirmation = Some(ConfirmationLevel::Accepted.label());
                }
            }
            JournalKind::ControlRollback => {
                let outcome = ControlRollbackOutcome::from_code(record.a)
                    .map(ControlRollbackOutcome::label)
                    .unwrap_or("unknown");
                b.label("outcome", outcome);
                b.u64("target_txn", record.b);
                b.u64("new_txn", record.c);
                if outcome == "rolled_back" {
                    confirmation = Some(ConfirmationLevel::Accepted.label());
                }
            }
            JournalKind::ControlTransactionPresented => {
                let action = ControlActionCode::from_code(record.c)
                    .map(ControlActionCode::label)
                    .unwrap_or("unknown");
                b.label("action", action);
                b.label("outcome", ControlPresentationOutcome::Presented.label());
                b.u64("txn", record.a);
                b.u64("scene_generation", record.b);
                if record.d > 0 {
                    b.u64("acked_scene_generation", record.d);
                }
                confirmation = Some(ConfirmationLevel::WorkerConfirmed.label());
            }
            JournalKind::ControlTransactionPresentationSuperseded => {
                let action = ControlActionCode::from_code(record.c)
                    .map(ControlActionCode::label)
                    .unwrap_or("unknown");
                b.label("action", action);
                b.label(
                    "outcome",
                    ControlPresentationOutcome::PresentationSuperseded.label(),
                );
                b.u64("txn", record.a);
                b.u64("scene_generation", record.b);
                b.u64("committed_layout_generation", record.d);
                b.u64("current_layout_generation", record.layout_generation);
            }
            JournalKind::SessionLock => {
                b.label("event", lock_event_label(record.a));
            }
            JournalKind::WmSceneTransaction => {
                b.label("outcome", wm_scene_outcome_label(record.a));
            }
            JournalKind::PresenterFallback => {
                b.label("from", presenter_mode_label(record.a));
                b.label("to", presenter_mode_label(record.b));
                b.label("reason", fallback_reason_label(record.c));
            }
            JournalKind::WorkerFailed
            | JournalKind::WorkerSpawnFailed
            | JournalKind::WorkerRetired => {
                b.label("reason", failure_code_label(record.a));
            }
            JournalKind::Capture => {
                let outcome = crate::core::journal::CaptureOutcome::from_code(record.a)
                    .map(crate::core::journal::CaptureOutcome::label)
                    .unwrap_or("unknown");
                b.label("outcome", outcome);
                b.u64("window_id", record.b);
                b.u64("width", record.c);
                b.u64("height", record.d);
            }
            JournalKind::AgentInput => {
                let outcome = crate::core::journal::AgentInputOutcome::from_code(record.a)
                    .map(crate::core::journal::AgentInputOutcome::label)
                    .unwrap_or("unknown");
                let action = crate::core::control::InputActionKind::from_code(record.b)
                    .map(crate::core::control::InputActionKind::label)
                    .unwrap_or("unknown");
                b.label("outcome", outcome);
                b.u64("window_id", record.c);
                b.label("input_action", action);
            }
            _ => {}
        }
        if let Some(level) = confirmation {
            b.label("confirmation_level", level);
        }
        b.finish()
    }

    fn control_render_events(&self, since: u64) -> String {
        let capacity = self.journal.capacity() as u64;
        let oldest = self.journal.oldest_stored_seq();
        let newest = self.journal.newest_stored_seq();
        let mut selected: Vec<JournalRecord> = Vec::new();
        let mut available = 0u64;
        for record in self.journal.iter() {
            if record.seq > since {
                available = available.saturating_add(1);
                if selected.len() < MAX_EVENT_RECORDS {
                    selected.push(record);
                }
            }
        }
        let returned = selected.len() as u64;
        let gap = match oldest {
            Some(oldest) => {
                if since == 0 {
                    oldest.saturating_sub(1)
                } else if oldest > since.saturating_add(1) {
                    oldest.saturating_sub(since.saturating_add(1))
                } else {
                    0
                }
            }
            None => 0,
        };
        let omitted = available.saturating_sub(returned);
        let missed = gap.saturating_add(omitted);
        let resync_required = gap > 0;
        let has_more = available > returned;
        let mut events = Vec::new();
        for record in selected {
            if let Ok(json) = self.control_event_json(record) {
                events.push(json);
            }
        }
        let mut b = SchemaBuilder::new(&EVENTS_SCHEMA);
        self.control_common(&mut b, "events");
        b.u64("since", since);
        b.u64("capacity", capacity);
        b.u64("oldest_sequence", oldest.unwrap_or(0));
        b.u64("newest_sequence", newest.unwrap_or(0));
        b.u64("dropped_total", self.journal.dropped());
        b.u64("missed", missed);
        b.bool("resync_required", resync_required);
        b.bool("has_more", has_more);
        b.u64("returned", events.len() as u64);
        b.array_objects("events", &events);
        match b.finish() {
            Ok(json) => json,
            Err(_) => self.control_error("events", ControlErrorCode::InternalError, None),
        }
    }

    // -----------------------------------------------------------------------
    // Validate
    // -----------------------------------------------------------------------

    fn control_delta_json(&self, simulation: &ActionSimulation) -> Result<String, String> {
        let area = self.usable_area_for(&self.layer_stack);
        let output = self.wm_output_rect();
        let focus_before = simulation.before.focused();
        let focus_after = simulation.after.focused();
        let before_focus = focus_before.map(surface_key_label);
        let after_focus = focus_after.map(surface_key_label);
        let mut workspace_items = Vec::new();
        for workspace in 0..WORKSPACE_COUNT {
            let order_before: Vec<String> = simulation
                .before
                .workspace_windows(workspace)
                .iter()
                .map(|key| surface_key_label(*key))
                .collect();
            let order_after_keys: Vec<SurfaceKey> =
                simulation.after.workspace_windows(workspace).to_vec();
            let order_after: Vec<String> = order_after_keys
                .iter()
                .map(|key| surface_key_label(*key))
                .collect();
            let before_refs: Vec<&str> = order_before.iter().map(String::as_str).collect();
            let after_refs: Vec<&str> = order_after.iter().map(String::as_str).collect();
            let layout_after = simulation.after.layout_in_output(workspace, output, area);
            let ws_visible = workspace == simulation.after.current_workspace();
            let mut layout_items = Vec::new();
            for (index, key) in order_after_keys.iter().enumerate() {
                let tile = layout_after
                    .get(index)
                    .map(|(_, tile)| *tile)
                    .unwrap_or_default();
                let visible = ws_visible && !tile.is_empty();
                let focused = simulation.after.focused_in(workspace) == Some(*key);
                let (cur_w, cur_h, cur_active) = self.control_window_configure(*key);
                let (cfg_w, cfg_h, cfg_active) = if visible {
                    (tile.width, tile.height, focused)
                } else {
                    (cur_w, cur_h, cur_active)
                };
                let mut w = SchemaBuilder::new(&DELTA_WINDOW_SCHEMA);
                w.label("key", &surface_key_label(*key));
                w.u64("window_id", self.window_id_for(*key).unwrap_or(0));
                w.u64("index", index as u64);
                w.i64("x", i64::from(tile.x));
                w.i64("y", i64::from(tile.y));
                w.u64("width", u64::from(tile.width));
                w.u64("height", u64::from(tile.height));
                w.bool("focused", focused);
                w.bool("floating", simulation.after.is_floating(*key));
                w.bool("fullscreen", simulation.after.is_fullscreen(*key));
                w.bool("visible", visible);
                w.u64("configured_width", u64::from(cfg_w));
                w.u64("configured_height", u64::from(cfg_h));
                w.bool("configured_active", cfg_active);
                layout_items.push(w.finish()?);
            }
            let ws_focus_before = simulation
                .before
                .focused_in(workspace)
                .map(surface_key_label);
            let ws_focus_after = simulation
                .after
                .focused_in(workspace)
                .map(surface_key_label);
            let mut ws = SchemaBuilder::new(&DELTA_WORKSPACE_SCHEMA);
            ws.u64("id", workspace as u64 + 1);
            ws.array_labels("order_before", &before_refs);
            ws.array_labels("order_after", &after_refs);
            ws.null_label("focus_before", ws_focus_before.as_deref());
            ws.null_label("focus_after", ws_focus_after.as_deref());
            ws.array_objects("layout_after", &layout_items);
            workspace_items.push(ws.finish()?);
        }
        let visible_after: Vec<String> = simulation
            .after
            .visible_windows()
            .iter()
            .map(|key| surface_key_label(*key))
            .collect();
        let visible_refs: Vec<&str> = visible_after.iter().map(String::as_str).collect();
        let mut b = SchemaBuilder::new(&DELTA_SCHEMA);
        b.u64(
            "current_workspace_before",
            simulation.before.current_workspace() as u64 + 1,
        );
        b.u64(
            "current_workspace_after",
            simulation.after.current_workspace() as u64 + 1,
        );
        b.null_label("focus_before", before_focus.as_deref());
        b.null_label("focus_after", after_focus.as_deref());
        if let Some(moved) = simulation.moved_window {
            b.label("moved_window", &surface_key_label(moved));
            b.u64("moved_window_id", simulation.window_id);
            b.u64("from_workspace", simulation.from_workspace as u64 + 1);
            b.u64("to_workspace", simulation.to_workspace as u64 + 1);
            b.u64("from_index", simulation.from_index as u64);
            b.u64("to_index", simulation.to_index as u64);
        }
        b.array_labels("visible_windows_after", &visible_refs);
        b.array_objects("workspaces", &workspace_items);
        b.finish()
    }

    fn control_render_validate(
        &self,
        action: ControlAction,
        expected_layout_generation: Option<u64>,
        expected_session_id: Option<&str>,
    ) -> String {
        let mut errors: Vec<&'static str> = Vec::new();
        if !self.config.wm_enabled {
            errors.push(ControlErrorCode::WmDisabled.code());
        }
        if self.control_locked() {
            errors.push(ControlErrorCode::Locked.code());
        }
        if self.pending_target.is_some() {
            errors.push(ControlErrorCode::Busy.code());
        }
        if let Some(expected) = expected_session_id {
            if expected != self.authority_session_id {
                errors.push(ControlErrorCode::StaleSession.code());
            }
        }
        if let Some(expected) = expected_layout_generation {
            if expected != self.layout_generation {
                errors.push(ControlErrorCode::StaleLayoutGeneration.code());
            }
        }
        let output = self.wm_output_rect();
        let area = self.usable_area_for(&self.layer_stack);
        let simulation = simulate_action(
            action,
            &self.wm,
            &|id| self.resolve_window_id(id),
            output,
            area,
        );
        if let Err(code) = &simulation {
            errors.push(code.code());
        }
        let mut scene_changed = false;
        let mut input_bump = 0u64;
        let mut layout_bump = false;
        if let Ok(simulation) = &simulation {
            let empty = BTreeSet::new();
            let before_layers =
                self.visible_layers_for(&simulation.before, &self.layer_stack, &[], &empty);
            let after_layers =
                self.visible_layers_for(&simulation.after, &self.layer_stack, &[], &empty);
            scene_changed = before_layers != after_layers;
            layout_bump = !simulation.before.layout_equal(&simulation.after);
            let mut visible_input = Vec::new();
            for key in simulation.after.visible_windows() {
                if let Some(tile) = simulation.after.rect_for(key, output, area) {
                    let mapping = self.wm_toplevel_input_mapping(key, tile);
                    if !mapping.is_empty() {
                        visible_input.push(self.pointer_input_surface(key, mapping));
                    }
                }
            }
            if self
                .input
                .wm_sync_would_change(&visible_input, simulation.after.focused())
            {
                input_bump = 1;
            }
            if errors.is_empty()
                && scene_changed
                && self.core.phase == WorkerPhase::Running
                && self.core.in_flight_len() >= MAX_IN_FLIGHT
            {
                errors.push(ControlErrorCode::Deferred.code());
            }
        }
        let valid = errors.is_empty() && simulation.is_ok();
        let predicted_generation = valid.then(|| {
            self.state_generation
                .saturating_add(1)
                .saturating_add(input_bump)
        });
        let predicted_layout_generation = valid.then(|| {
            self.layout_generation
                .saturating_add(u64::from(layout_bump))
        });
        let predicted_scene_generation = valid.then(|| {
            self.core
                .scene_generation
                .saturating_add(u64::from(scene_changed))
        });
        let delta_json = if valid {
            match &simulation {
                Ok(simulation) => self.control_delta_json(simulation).ok(),
                Err(_) => None,
            }
        } else {
            None
        };
        let mut b = SchemaBuilder::new(&VALIDATE_SCHEMA);
        self.control_common(&mut b, "validate");
        b.bool("valid", valid);
        b.bool("would_apply", valid);
        b.bool("presentation_independent", true);
        b.u64("current_layout_generation", self.layout_generation);
        if let Some(expected) = expected_layout_generation {
            b.u64("expected_layout_generation", expected);
        }
        if let Some(expected) = expected_session_id {
            b.label("expected_session_id", expected);
        }
        if let Some(predicted) = predicted_layout_generation {
            b.u64("predicted_layout_generation", predicted);
        }
        if let Some(predicted) = predicted_generation {
            b.u64("predicted_authority_state_generation", predicted);
        }
        if let Some(predicted) = predicted_scene_generation {
            b.u64("predicted_scene_generation", predicted);
        }
        b.raw("action", "object", &action.render_json());
        b.array_labels("validation_errors", &errors);
        if let Some(delta) = delta_json.as_deref() {
            b.raw("delta", "object", delta);
        }
        match b.finish() {
            Ok(json) => json,
            Err(_) => self.control_error(
                "validate",
                ControlErrorCode::InternalError,
                expected_layout_generation,
            ),
        }
    }

    // -----------------------------------------------------------------------
    // Apply / rollback transaction helpers
    // -----------------------------------------------------------------------

    fn control_push_transaction(&mut self, record: ControlTransactionRecord) {
        self.control_transactions.push_back(record);
        while self.control_transactions.len() > MAX_TRANSACTION_HISTORY {
            if let Some(old) = self.control_transactions.pop_front() {
                self.control_history_dropped = self.control_history_dropped.saturating_add(1);
                self.control_pending_present
                    .retain(|pending| pending.txn != old.id);
            }
        }
    }

    fn control_scene_changed(&self, candidate: &Wm) -> bool {
        let empty = BTreeSet::new();
        let before = self.visible_layers_for(&self.wm, &self.layer_stack, &[], &empty);
        let after = self.visible_layers_for(candidate, &self.layer_stack, &[], &empty);
        before != after
    }

    /// True only when the transaction is still current, committed in this
    /// authority session, its committed layout generation is still exact, and
    /// the live WM/layer layout intent still equals the committed after-state.
    fn control_presentation_eligible(&self, txn: u64) -> bool {
        self.control_transactions
            .iter()
            .find(|record| record.id == txn)
            .is_some_and(|record| {
                record.status == ControlTransactionStatus::Committed
                    && record.session_id == self.authority_session_id
                    && record.layout_generation == self.layout_generation
                    && !record.presentation_superseded
                    && !record.presented_verified
                    && wm_layout_equal(&self.wm, &record.after_wm)
                    && !crate::core::layer::layout_intent_changed(
                        &self.layer_stack,
                        &record.after_layers,
                    )
            })
    }

    fn control_emit_presentation_superseded(
        &mut self,
        txn: u64,
        action: ControlActionCode,
        scene_generation: u64,
        committed_layout_generation: u64,
    ) {
        let should_emit = match self
            .control_transactions
            .iter_mut()
            .find(|record| record.id == txn)
        {
            Some(record) if !record.presentation_superseded && !record.presented_verified => {
                record.presentation_superseded = true;
                true
            }
            _ => false,
        };
        if !should_emit {
            return;
        }
        self.control_presentation_superseded =
            self.control_presentation_superseded.saturating_add(1);
        self.record_journal(JournalEvent::ControlTransactionPresentationSuperseded {
            txn,
            scene_generation,
            action,
            committed_layout_generation,
        });
    }

    /// Bounded sweep on layout/security transitions: pending presentation
    /// confirmation is bound to the exact committed layout generation and
    /// session; any mismatch expires the pending item with an explicit
    /// `presentation_superseded` event so it can never confirm later.
    pub(super) fn control_supersede_stale_presentations(&mut self) {
        if self.control_pending_present.is_empty() {
            return;
        }
        let pending = std::mem::take(&mut self.control_pending_present);
        let mut keep = Vec::new();
        for item in pending {
            if item.layout_generation != self.layout_generation
                || item.session_id != self.authority_session_id
            {
                self.control_emit_presentation_superseded(
                    item.txn,
                    item.action,
                    item.scene_generation,
                    item.layout_generation,
                );
            } else {
                keep.push(item);
            }
        }
        self.control_pending_present = keep;
    }

    fn control_mark_or_queue_presentation(
        &mut self,
        txn: u64,
        action: ControlActionCode,
        scene_generation: u64,
        committed_layout_generation: u64,
        scene_changed: bool,
    ) -> bool {
        if !scene_changed || scene_generation == 0 {
            return false;
        }
        if !self.control_presentation_eligible(txn) {
            self.control_emit_presentation_superseded(
                txn,
                action,
                scene_generation,
                committed_layout_generation,
            );
            return false;
        }
        if self.core.phase == WorkerPhase::Running
            && self.core.scene_acked_generation >= scene_generation
        {
            if let Some(record) = self
                .control_transactions
                .iter_mut()
                .find(|record| record.id == txn)
            {
                record.presented_verified = true;
            }
            self.control_presented = self.control_presented.saturating_add(1);
            let acked_scene_generation = self.core.scene_acked_generation;
            self.record_journal(JournalEvent::ControlTransactionPresented {
                txn,
                scene_generation,
                action,
                acked_scene_generation,
            });
            true
        } else {
            let session_id = self.authority_session_id.clone();
            self.control_pending_present
                .push(PendingControlPresentation {
                    txn,
                    action,
                    scene_generation,
                    layout_generation: committed_layout_generation,
                    session_id,
                });
            false
        }
    }

    pub(super) fn control_note_scene_acks(&mut self, old_acked: u64) {
        if self.control_pending_present.is_empty() {
            return;
        }
        self.control_supersede_stale_presentations();
        if self.control_pending_present.is_empty() {
            return;
        }
        let new_acked = self.core.scene_acked_generation;
        if new_acked <= old_acked {
            return;
        }
        let pending = std::mem::take(&mut self.control_pending_present);
        let mut keep = Vec::new();
        for item in pending {
            if item.scene_generation > new_acked {
                keep.push(item);
                continue;
            }
            if self.control_presentation_eligible(item.txn) {
                if let Some(record) = self
                    .control_transactions
                    .iter_mut()
                    .find(|record| record.id == item.txn)
                {
                    record.presented_verified = true;
                }
                self.control_presented = self.control_presented.saturating_add(1);
                self.record_journal(JournalEvent::ControlTransactionPresented {
                    txn: item.txn,
                    scene_generation: item.scene_generation,
                    action: item.action,
                    acked_scene_generation: new_acked,
                });
            } else {
                self.control_emit_presentation_superseded(
                    item.txn,
                    item.action,
                    item.scene_generation,
                    item.layout_generation,
                );
            }
        }
        self.control_pending_present = keep;
    }

    fn control_reject_apply(
        &mut self,
        action: ControlAction,
        code: ControlErrorCode,
        expected_layout_generation: u64,
    ) -> String {
        self.control_rejected = self.control_rejected.saturating_add(1);
        self.record_journal(JournalEvent::ControlTransaction {
            action: action.code(),
            outcome: ControlTransactionOutcome::Rejected,
            txn: 0,
            generation: self.state_generation,
        });
        self.control_error("apply", code, Some(expected_layout_generation))
    }

    fn control_render_apply(
        &mut self,
        action: ControlAction,
        expected_layout_generation: u64,
        expected_session_id: &str,
    ) -> String {
        if !self.config.wm_enabled {
            return self.control_reject_apply(
                action,
                ControlErrorCode::WmDisabled,
                expected_layout_generation,
            );
        }
        if self.control_locked() {
            return self.control_reject_apply(
                action,
                ControlErrorCode::Locked,
                expected_layout_generation,
            );
        }
        if self.pending_target.is_some() {
            return self.control_reject_apply(
                action,
                ControlErrorCode::Busy,
                expected_layout_generation,
            );
        }
        if expected_session_id != self.authority_session_id {
            return self.control_reject_apply(
                action,
                ControlErrorCode::StaleSession,
                expected_layout_generation,
            );
        }
        if expected_layout_generation != self.layout_generation {
            return self.control_reject_apply(
                action,
                ControlErrorCode::StaleLayoutGeneration,
                expected_layout_generation,
            );
        }
        let output = self.wm_output_rect();
        let area = self.usable_area_for(&self.layer_stack);
        let simulation = match simulate_action(
            action,
            &self.wm,
            &|id| self.resolve_window_id(id),
            output,
            area,
        ) {
            Ok(simulation) => simulation,
            Err(code) => {
                return self.control_reject_apply(action, code, expected_layout_generation)
            }
        };
        let is_close = simulation.close_target.is_some();
        if !is_close
            && self.control_scene_changed(&simulation.after)
            && self.core.phase == WorkerPhase::Running
            && self.core.in_flight_len() >= MAX_IN_FLIGHT
        {
            return self.control_reject_apply(
                action,
                ControlErrorCode::Deferred,
                expected_layout_generation,
            );
        }
        let before_wm = simulation.before.clone();
        let before_scene_generation = self.core.scene_generation;
        if let Some(target_window) = simulation.close_target {
            if !self.wm_send_close(target_window) {
                return self.control_reject_apply(
                    action,
                    ControlErrorCode::StateRejected,
                    expected_layout_generation,
                );
            }
            self.bump_state_generation();
        } else {
            let mut candidate = simulation.after.clone();
            candidate.copy_consumed_from(&self.wm);
            let target = PendingTarget {
                wm: candidate,
                layers: self.layer_stack.clone(),
                removals: BTreeSet::new(),
                commit: None,
            };
            match self.apply_scene_target(target, false, "control apply", true) {
                Ok(()) => {}
                Err(err) if Self::wm_error_deferrable(&err) => {
                    // We rejected a pre-existing pending target above, so this
                    // pending target was created by this attempt only.
                    self.pending_target = None;
                    return self.control_reject_apply(
                        action,
                        ControlErrorCode::Deferred,
                        expected_layout_generation,
                    );
                }
                Err(_) => {
                    self.pending_target = None;
                    return self.control_reject_apply(
                        action,
                        ControlErrorCode::StateRejected,
                        expected_layout_generation,
                    );
                }
            }
        }
        let committed_generation = self.state_generation;
        let committed_layout_generation = self.layout_generation;
        let scene_generation = self.core.scene_generation;
        let scene_changed = scene_generation != before_scene_generation;
        let txn = self.control_next_txn_id.max(1);
        self.control_next_txn_id = txn.saturating_add(1);
        let record = ControlTransactionRecord {
            id: txn,
            action: action.code(),
            status: ControlTransactionStatus::Committed,
            reversible: simulation.reversible,
            before_wm,
            after_wm: self.wm.clone(),
            after_layers: self.layer_stack.clone(),
            window_id: simulation.window_id,
            target_window: simulation.close_target.or(simulation.target_window),
            layout_generation: committed_layout_generation,
            session_id: self.authority_session_id.clone(),
            presented_verified: false,
            presentation_superseded: false,
            rolled_back_by: None,
        };
        self.control_push_transaction(record);
        self.control_applied = self.control_applied.saturating_add(1);
        self.record_journal(JournalEvent::ControlTransaction {
            action: action.code(),
            outcome: ControlTransactionOutcome::Applied,
            txn,
            generation: committed_generation,
        });
        let presented_verified = !is_close
            && self.control_mark_or_queue_presentation(
                txn,
                action.code(),
                scene_generation,
                committed_layout_generation,
                scene_changed,
            );
        let mut b = SchemaBuilder::new(&APPLY_SCHEMA);
        self.control_common(&mut b, "apply");
        b.u64("txn", txn);
        b.label(
            "status",
            if is_close {
                "close_requested"
            } else {
                "committed"
            },
        );
        b.raw("action", "object", &action.render_json());
        b.u64("committed_authority_state_generation", committed_generation);
        b.u64("committed_layout_generation", committed_layout_generation);
        b.u64("scene_generation", scene_generation);
        b.label(
            "confirmation_level",
            if presented_verified {
                ConfirmationLevel::WorkerConfirmed.label()
            } else {
                ConfirmationLevel::Accepted.label()
            },
        );
        b.bool("parent_acknowledged", false);
        b.bool(
            "parent_presentation_confirmed",
            PARENT_PRESENTATION_EVIDENCE_AVAILABLE,
        );
        b.bool(
            "physical_presentation_confirmed",
            PHYSICAL_PRESENTATION_EVIDENCE_AVAILABLE,
        );
        b.bool("presented_verified", presented_verified);
        b.bool("reversible", simulation.reversible);
        b.u64("history_capacity", MAX_TRANSACTION_HISTORY as u64);
        b.u64("history_stored", self.control_transactions.len() as u64);
        b.u64("history_dropped", self.control_history_dropped);
        match b.finish() {
            Ok(json) => json,
            Err(_) => self.control_error(
                "apply",
                ControlErrorCode::InternalError,
                Some(expected_layout_generation),
            ),
        }
    }

    fn control_reject_rollback(
        &mut self,
        target_txn: u64,
        code: ControlErrorCode,
        expected_layout_generation: u64,
    ) -> String {
        self.control_rollback_rejected = self.control_rollback_rejected.saturating_add(1);
        self.record_journal(JournalEvent::ControlRollback {
            outcome: ControlRollbackOutcome::Rejected,
            target_txn,
            new_txn: 0,
            generation: self.state_generation,
        });
        self.control_error("rollback", code, Some(expected_layout_generation))
    }

    fn control_render_rollback(
        &mut self,
        target_txn: u64,
        expected_layout_generation: u64,
        expected_session_id: &str,
    ) -> String {
        if !self.config.wm_enabled {
            return self.control_reject_rollback(
                target_txn,
                ControlErrorCode::WmDisabled,
                expected_layout_generation,
            );
        }
        if self.control_locked() {
            return self.control_reject_rollback(
                target_txn,
                ControlErrorCode::Locked,
                expected_layout_generation,
            );
        }
        if self.pending_target.is_some() {
            return self.control_reject_rollback(
                target_txn,
                ControlErrorCode::Busy,
                expected_layout_generation,
            );
        }
        if expected_session_id != self.authority_session_id {
            return self.control_reject_rollback(
                target_txn,
                ControlErrorCode::StaleSession,
                expected_layout_generation,
            );
        }
        if expected_layout_generation != self.layout_generation {
            return self.control_reject_rollback(
                target_txn,
                ControlErrorCode::StaleLayoutGeneration,
                expected_layout_generation,
            );
        }
        let Some(record) = self
            .control_transactions
            .iter()
            .find(|record| record.id == target_txn)
            .cloned()
        else {
            return self.control_reject_rollback(
                target_txn,
                ControlErrorCode::TransactionNotFound,
                expected_layout_generation,
            );
        };
        if record.status == ControlTransactionStatus::RolledBack || record.rolled_back_by.is_some()
        {
            return self.control_reject_rollback(
                target_txn,
                ControlErrorCode::AlreadyRolledBack,
                expected_layout_generation,
            );
        }
        if !record.reversible || record.action == ControlActionCode::Rollback {
            return self.control_reject_rollback(
                target_txn,
                ControlErrorCode::IrreversibleTransaction,
                expected_layout_generation,
            );
        }
        if record.window_id != 0 {
            let Some(window) = record.target_window else {
                return self.control_reject_rollback(
                    target_txn,
                    ControlErrorCode::IrreversibleTransaction,
                    expected_layout_generation,
                );
            };
            if self.resolve_window_id(record.window_id) != Some(window) || !self.wm.contains(window)
            {
                return self.control_reject_rollback(
                    target_txn,
                    ControlErrorCode::WindowGone,
                    expected_layout_generation,
                );
            }
        }
        if !wm_layout_equal(&self.wm, &record.after_wm)
            || crate::core::layer::layout_intent_changed(&self.layer_stack, &record.after_layers)
        {
            return self.control_reject_rollback(
                target_txn,
                ControlErrorCode::TransactionSuperseded,
                expected_layout_generation,
            );
        }
        let mut candidate = record.before_wm.clone();
        candidate.copy_consumed_from(&self.wm);
        if self.control_scene_changed(&candidate)
            && self.core.phase == WorkerPhase::Running
            && self.core.in_flight_len() >= MAX_IN_FLIGHT
        {
            return self.control_reject_rollback(
                target_txn,
                ControlErrorCode::Deferred,
                expected_layout_generation,
            );
        }
        let before_wm = self.wm.clone();
        let before_scene_generation = self.core.scene_generation;
        let target = PendingTarget {
            wm: candidate,
            layers: self.layer_stack.clone(),
            removals: BTreeSet::new(),
            commit: None,
        };
        match self.apply_scene_target(target, false, "control rollback", true) {
            Ok(()) => {}
            Err(err) if Self::wm_error_deferrable(&err) => {
                self.pending_target = None;
                return self.control_reject_rollback(
                    target_txn,
                    ControlErrorCode::Deferred,
                    expected_layout_generation,
                );
            }
            Err(_) => {
                self.pending_target = None;
                return self.control_reject_rollback(
                    target_txn,
                    ControlErrorCode::StateRejected,
                    expected_layout_generation,
                );
            }
        }
        let committed_generation = self.state_generation;
        let committed_layout_generation = self.layout_generation;
        let scene_generation = self.core.scene_generation;
        let scene_changed = scene_generation != before_scene_generation;
        let new_txn = self.control_next_txn_id.max(1);
        self.control_next_txn_id = new_txn.saturating_add(1);
        if let Some(original) = self
            .control_transactions
            .iter_mut()
            .find(|record| record.id == target_txn)
        {
            original.status = ControlTransactionStatus::RolledBack;
            original.rolled_back_by = Some(new_txn);
        }
        let rollback_record = ControlTransactionRecord {
            id: new_txn,
            action: ControlActionCode::Rollback,
            status: ControlTransactionStatus::Committed,
            reversible: false,
            before_wm,
            after_wm: self.wm.clone(),
            after_layers: self.layer_stack.clone(),
            window_id: record.window_id,
            target_window: record.target_window,
            layout_generation: committed_layout_generation,
            session_id: self.authority_session_id.clone(),
            presented_verified: false,
            presentation_superseded: false,
            rolled_back_by: None,
        };
        self.control_push_transaction(rollback_record);
        self.control_rolled_back = self.control_rolled_back.saturating_add(1);
        self.record_journal(JournalEvent::ControlRollback {
            outcome: ControlRollbackOutcome::RolledBack,
            target_txn,
            new_txn,
            generation: committed_generation,
        });
        let presented_verified = self.control_mark_or_queue_presentation(
            new_txn,
            ControlActionCode::Rollback,
            scene_generation,
            committed_layout_generation,
            scene_changed,
        );
        let mut b = SchemaBuilder::new(&ROLLBACK_SCHEMA);
        self.control_common(&mut b, "rollback");
        b.u64("txn", new_txn);
        b.u64("rolled_back_txn", target_txn);
        b.label("status", "rolled_back");
        b.u64("committed_authority_state_generation", committed_generation);
        b.u64("committed_layout_generation", committed_layout_generation);
        b.u64("scene_generation", scene_generation);
        b.label(
            "confirmation_level",
            if presented_verified {
                ConfirmationLevel::WorkerConfirmed.label()
            } else {
                ConfirmationLevel::Accepted.label()
            },
        );
        b.bool("parent_acknowledged", false);
        b.bool(
            "parent_presentation_confirmed",
            PARENT_PRESENTATION_EVIDENCE_AVAILABLE,
        );
        b.bool(
            "physical_presentation_confirmed",
            PHYSICAL_PRESENTATION_EVIDENCE_AVAILABLE,
        );
        b.bool("presented_verified", presented_verified);
        b.bool("reversible", false);
        b.u64("history_capacity", MAX_TRANSACTION_HISTORY as u64);
        b.u64("history_stored", self.control_transactions.len() as u64);
        b.u64("history_dropped", self.control_history_dropped);
        match b.finish() {
            Ok(json) => json,
            Err(_) => self.control_error(
                "rollback",
                ControlErrorCode::InternalError,
                Some(expected_layout_generation),
            ),
        }
    }
}
