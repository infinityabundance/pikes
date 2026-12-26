//! Bounded status, Omarchy state, journal and layout text formatting.
//! Extracted from the session authority orchestration module (no behavior
//! change; read-only formatting over authority-owned state).

use super::*;

/// Journal kinds that represent worker/recovery lifecycle decisions. Used by
/// the bounded `diagnose` record to report the latest recovery action/outcome.
fn is_recovery_journal_kind(kind: crate::core::journal::JournalKind) -> bool {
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

impl SessionState {
    pub(super) fn wm_layout_status(&self) -> String {
        let current = self.wm.current_workspace();
        let mut entries = Vec::new();
        for workspace in 0..WORKSPACE_COUNT {
            let order = self.wm.workspace_windows(workspace);
            let area = self.usable_area_for(&self.layer_stack);
            let layout = self.wm.layout_in_area(workspace, area);
            for (index, key) in order.iter().enumerate() {
                let tile = layout.get(index).map(|(_, tile)| *tile).unwrap_or_default();
                let scene = self.core.scene.get(key);
                let src_w = scene.map(|layer| layer.width).unwrap_or(0);
                let src_h = scene.map(|layer| layer.height).unwrap_or(0);
                let record = self
                    .surfaces
                    .get(key)
                    .and_then(|surface| self.xdg_records.get(&surface.id()));
                let (cfg_w, cfg_h, cfg_active) = match record {
                    Some(record) => {
                        let (w, h) = record.configured_size.unwrap_or((0, 0));
                        (w, h, record.configured_active)
                    }
                    None => (0, 0, false),
                };
                let focused = self.wm.focused_in(workspace) == Some(*key);
                let visible = workspace == current && !tile.is_empty();
                entries.push(format!(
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
                ));
            }
        }
        let mut text = entries.join(";");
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

    /// Bounded authority state snapshot for the native Omarchy adapter.
    ///
    /// Every value is authority-owned and either numeric, a validated label or
    /// hex-encoded text; untrusted client strings never appear raw. Lines are
    /// key=value and the whole response is capped at `MAX_OMARCHY_STATE_BYTES`.
    pub(super) fn omarchy_state_text(&self) -> String {
        use std::fmt::Write as _;
        let mut out = String::new();
        let _ = writeln!(out, "v=1");
        let _ = writeln!(out, "wm={}", u8::from(self.config.wm_enabled));
        let current = self.wm.current_workspace();
        let _ = writeln!(out, "workspace={}", current + 1);
        let _ = writeln!(out, "workspace_count={WORKSPACE_COUNT}");
        for workspace in 0..WORKSPACE_COUNT {
            let _ = writeln!(
                out,
                "workspace_entry={},{},{}",
                workspace + 1,
                u8::from(workspace == current),
                self.wm.workspace_windows(workspace).len()
            );
        }
        let focus = self.wm.focused();
        let focus_key = focus
            .map(|key| format!("{}:{}", key.connection.0, key.surface))
            .unwrap_or_else(|| "-".to_string());
        let (focus_app, focus_title) = focus.map(|key| self.window_labels(key)).unwrap_or_default();
        let _ = writeln!(out, "focus_key={focus_key}");
        let _ = writeln!(out, "focus_app_hex={}", hex_encode(&focus_app));
        let _ = writeln!(out, "focus_title_hex={}", hex_encode(&focus_title));
        let _ = writeln!(
            out,
            "locked={}",
            u8::from(self.lock_phase != SessionLockPhase::Unlocked)
        );
        let _ = writeln!(out, "lock_phase={}", self.lock_phase.label());
        let _ = writeln!(
            out,
            "theme_source={}",
            if self.theme_background.is_some() {
                "file"
            } else {
                "default"
            }
        );
        let _ = writeln!(
            out,
            "theme_background={}",
            self.theme_background.as_deref().unwrap_or("-")
        );
        let _ = writeln!(
            out,
            "theme_foreground={}",
            self.theme_foreground.as_deref().unwrap_or("-")
        );
        let _ = writeln!(
            out,
            "theme_accent={}",
            self.theme_accent.as_deref().unwrap_or("-")
        );
        let area = self.usable_area_for(&self.layer_stack);
        let _ = writeln!(
            out,
            "usable_area={},{},{},{}",
            area.x, area.y, area.width, area.height
        );
        let _ = writeln!(out, "layers_mapped={}", self.layer_stack.mapped_count());
        let mut total = 0usize;
        let mut emitted = 0usize;
        let mut truncated = false;
        for workspace in 0..WORKSPACE_COUNT {
            let order = self.wm.workspace_windows(workspace);
            let layout = self.wm.layout_in_area(workspace, area);
            for (index, key) in order.iter().enumerate() {
                total += 1;
                if emitted >= MAX_LAYERS {
                    truncated = true;
                    continue;
                }
                let tile = layout.get(index).map(|(_, tile)| *tile).unwrap_or_default();
                let (app_id, title) = self.window_labels(*key);
                let focused = self.wm.focused_in(workspace) == Some(*key);
                let visible = workspace == current && !tile.is_empty();
                let line = format!(
                    "window={}:{},{},{},{},{},{},{},{},{},{}\n",
                    key.connection.0,
                    key.surface,
                    workspace + 1,
                    tile.x,
                    tile.y,
                    tile.width,
                    tile.height,
                    u8::from(focused),
                    u8::from(visible),
                    hex_encode(&app_id),
                    hex_encode(&title)
                );
                if out.len() + line.len() > MAX_OMARCHY_STATE_BYTES {
                    truncated = true;
                    continue;
                }
                out.push_str(&line);
                emitted += 1;
            }
        }
        let _ = writeln!(out, "windows_total={total}");
        let _ = writeln!(out, "windows_emitted={emitted}");
        let _ = writeln!(out, "truncated={}", u8::from(truncated));
        out
    }

    pub(super) fn window_labels(&self, key: SurfaceKey) -> (String, String) {
        let Some(surface) = self.surfaces.get(&key) else {
            return (String::new(), String::new());
        };
        let Some(record) = self.xdg_records.get(&surface.id()) else {
            return (String::new(), String::new());
        };
        (record.app_id.clone(), record.title.clone())
    }

    pub(super) fn journal_text(&self) -> String {
        use std::fmt::Write as _;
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
        use std::fmt::Write as _;
        let mut out = String::new();
        let presentation_mode = if self.config.in_process_presenter {
            "in-process"
        } else {
            "worker"
        };
        let phase = match self.core.phase {
            WorkerPhase::Starting => "starting",
            WorkerPhase::Running => "running",
            WorkerPhase::Recovering => "recovering",
            WorkerPhase::Degraded => "degraded",
        };
        let fault_class = match self.core.last_failure {
            None => "none",
            Some(FailureReason::Exit) => "exit",
            Some(FailureReason::Stall) => "stall",
            Some(FailureReason::Protocol) => "protocol",
            Some(FailureReason::SpawnFailed) => "spawn_failed",
            Some(FailureReason::WorkerError) => "worker_error",
        };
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
        let snapshot_transport = match self.config.snapshot_transport {
            SnapshotTransport::Copy => "copy",
            SnapshotTransport::Mapped => "mapped",
            SnapshotTransport::Arena => "arena",
        };
        let theme_source = if self.theme_background.is_some() {
            "file"
        } else {
            "default"
        };
        let reader_epoch_entries: usize = self
            .snapshots
            .values()
            .map(|entry| entry.sent_epochs.len())
            .sum::<usize>()
            + self
                .arena_retire
                .iter()
                .map(|record| record.reader_epochs.len())
                .sum::<usize>();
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
        let lock_outputs_secure = self
            .lock_outputs
            .values()
            .filter(|output| output.committed)
            .count();
        let _ = writeln!(out, "diagnose_version=1");
        let _ = writeln!(out, "scope=session-authority");
        let _ = writeln!(out, "redaction=closed-numeric-labels");
        let _ = writeln!(out, "component_authority=pikes-session");
        let _ = writeln!(out, "presentation_mode={presentation_mode}");
        let _ = writeln!(out, "worker_presenter={}", self.presenter.current().label());
        let _ = writeln!(out, "worker_phase={phase}");
        let _ = writeln!(out, "worker_epoch={}", self.core.epoch.0);
        let _ = writeln!(out, "worker_output_epoch={}", self.output_epoch);
        let _ = writeln!(out, "worker_retired={}", self.worker.retired.len());
        let _ = writeln!(out, "worker_retired_cap={MAX_RETIRED_WORKERS}");
        let _ = writeln!(out, "worker_restarts={}", self.core.restart_attempts);
        let _ = writeln!(
            out,
            "worker_consecutive_failures={}",
            self.core.consecutive_failures
        );
        let _ = writeln!(out, "worker_spawns={}", self.workers_spawned);
        let _ = writeln!(out, "worker_spawn_refusals={}", self.spawn_refusals);
        let _ = writeln!(out, "fault_last_class={fault_class}");
        let _ = writeln!(
            out,
            "recovery_in_progress={}",
            u8::from(self.core.restore_in_progress())
        );
        let _ = writeln!(out, "recovery_last_event={event_label}");
        let _ = writeln!(out, "recovery_last_event_seq={event_seq}");
        let _ = writeln!(out, "recovery_last_event_gen={event_gen}");
        let _ = writeln!(out, "recovery_last_event_epoch={event_epoch}");
        let _ = writeln!(out, "recovery_last_detect_us={}", self.last_detect_us);
        let _ = writeln!(out, "recovery_last_recover_us={}", self.last_recover_us);
        let _ = writeln!(
            out,
            "recovery_restore_watermark={}",
            self.core.restore_watermark().unwrap_or(0)
        );
        let _ = writeln!(
            out,
            "recovery_presenter_transitions={}",
            self.presenter.transitions()
        );
        let _ = writeln!(
            out,
            "recovery_presenter_failures={}",
            self.presenter.preferred_failures()
        );
        let _ = writeln!(
            out,
            "recovery_fallback_used={}",
            u8::from(self.presenter.fallback_used())
        );
        let _ = writeln!(out, "recovery_fallback_reason={fallback_reason}");
        let _ = writeln!(
            out,
            "recovery_fallback_epoch={}",
            self.presenter.fallback_epoch().unwrap_or(0)
        );
        let _ = writeln!(out, "presented_seq={}", self.core.presented_seq);
        let _ = writeln!(out, "scene_generation={}", self.core.scene_generation);
        let _ = writeln!(
            out,
            "scene_acked_generation={}",
            self.core.scene_acked_generation
        );
        let _ = writeln!(out, "scene_pending={}", u8::from(self.core.scene_pending()));
        let _ = writeln!(
            out,
            "restoring={}",
            u8::from(self.core.restore_in_progress())
        );
        let _ = writeln!(out, "outstanding_in_flight={}", self.core.in_flight_len());
        let _ = writeln!(
            out,
            "outstanding_pending_callbacks={}",
            self.core.pending_callbacks()
        );
        let _ = writeln!(
            out,
            "outstanding_pending_removes={}",
            self.core.pending_removes()
        );
        let _ = writeln!(
            out,
            "outstanding_pending_scene_callbacks={}",
            self.core.pending_scene_callbacks()
        );
        let _ = writeln!(out, "outstanding_snapshots={}", self.snapshots.len());
        let _ = writeln!(out, "live_snapshot_bytes={}", self.live_snapshot_bytes());
        let _ = writeln!(out, "retiring_arena_slots={}", self.arena_retire.len());
        let _ = writeln!(out, "arena_bytes={arena_bytes}");
        let _ = writeln!(out, "arena_free_bytes={arena_free_bytes}");
        let _ = writeln!(out, "arena_allocations={arena_allocations}");
        let _ = writeln!(out, "arena_reuses={arena_reuses}");
        let _ = writeln!(out, "reader_epoch_entries={reader_epoch_entries}");
        let _ = writeln!(out, "accepted_connections={}", self.core.accepted_total);
        let _ = writeln!(out, "active_connections={}", self.core.active.len());
        let _ = writeln!(out, "commits={}", self.core.commits);
        let _ = writeln!(out, "rejected_commits={}", self.rejected_commits);
        let _ = writeln!(out, "stale_rejected={}", self.core.stale_rejected);
        let _ = writeln!(out, "duplicates_ignored={}", self.core.duplicates_ignored);
        let _ = writeln!(out, "lock_phase={}", self.lock_phase.label());
        let _ = writeln!(
            out,
            "locked={}",
            u8::from(self.lock_phase != SessionLockPhase::Unlocked)
        );
        let _ = writeln!(
            out,
            "lock_owner_present={}",
            u8::from(self.lock_owner_connection.is_some())
        );
        let _ = writeln!(out, "lock_surfaces={}", self.lock_surface_records.len());
        let _ = writeln!(out, "lock_outputs={}", self.lock_outputs.len());
        let _ = writeln!(out, "lock_outputs_secure={lock_outputs_secure}");
        let _ = writeln!(
            out,
            "lock_rejected_requests={}",
            self.lock_rejected_requests
        );
        let _ = writeln!(out, "config_wm={}", u8::from(self.config.wm_enabled));
        let _ = writeln!(out, "config_snapshot_transport={snapshot_transport}");
        let _ = writeln!(
            out,
            "config_snapshot_budget_bytes={}",
            self.config.snapshot_budget_bytes
        );
        let _ = writeln!(
            out,
            "config_input_source_enabled={}",
            u8::from(self.config.input_source_enabled)
        );
        let _ = writeln!(
            out,
            "config_input_source_policy={}",
            self.input_source_policy_label()
        );
        let _ = writeln!(
            out,
            "config_input_source_trusted_sources={}",
            self.config.trusted_input_sources.len()
        );
        let _ = writeln!(
            out,
            "config_trusted_locker_policy={}",
            if self.config.trusted_lockers.is_empty() {
                "none"
            } else {
                "configured"
            }
        );
        let _ = writeln!(
            out,
            "config_trusted_lockers={}",
            self.config.trusted_lockers.len()
        );
        let _ = writeln!(out, "config_theme_source={theme_source}");
        let _ = writeln!(out, "journal_capacity={}", self.journal.capacity());
        let _ = writeln!(out, "journal_total={}", self.journal.total_recorded());
        let _ = writeln!(out, "journal_stored={}", self.journal.len());
        let _ = writeln!(out, "journal_dropped={}", self.journal.dropped());
        let _ = writeln!(
            out,
            "journal_last_seq={}",
            self.journal.newest_stored_seq().unwrap_or(0)
        );
        debug_assert!(out.len() <= MAX_DIAGNOSE_BYTES);
        out
    }

    fn layer_layout_status(&self) -> String {
        let mut surfaces: Vec<&crate::core::layer::LayerSurface> =
            self.layer_stack.iter_surfaces().collect();
        surfaces.sort_by_key(|surface| (surface.order, surface.key));
        let mut entries = Vec::new();
        for surface in surfaces {
            let record = self
                .surfaces
                .get(&surface.key)
                .and_then(|wl_surface| self.layer_records.get(&wl_surface.id()));
            let (serial, acked, configured, initial) = match record {
                Some(record) => (
                    record.serial,
                    record
                        .acked_serial
                        .map(|s| s.to_string())
                        .unwrap_or_else(|| "-".to_string()),
                    record.configured,
                    record.initial_configure_sent,
                ),
                None => (0, "-".to_string(), false, false),
            };
            let geometry = compute_geometry(&surface.state, OUTPUT_WIDTH, OUTPUT_HEIGHT);
            let (x, y, w, h) = match geometry {
                Ok(rect) => (rect.x, rect.y, rect.width, rect.height),
                Err(_) => (0, 0, 0, 0),
            };
            let state = surface.state;
            entries.push(format!(
                "{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}",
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
                acked,
                surface.namespace.len()
            ));
        }
        let mut text = entries.join(";");
        if text.len() > MAX_WM_STATUS_BYTES {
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

    pub(super) fn status_text(&self) -> String {
        let mut out = String::new();
        let now_ms = self.monotonic_ms();
        let phase = match self.core.phase {
            WorkerPhase::Starting => "starting",
            WorkerPhase::Running => "running",
            WorkerPhase::Recovering => "recovering",
            WorkerPhase::Degraded => "degraded",
        };
        out.push_str(&format!("phase={phase}\n"));
        out.push_str(&format!(
            "presenter={}\n",
            if self.config.in_process_presenter {
                "in-process"
            } else {
                "worker"
            }
        ));
        out.push_str(&format!(
            "worker_presenter={}\n",
            self.presenter.current().label()
        ));
        out.push_str(&format!(
            "presenter_preferred={}\n",
            self.presenter.preferred().label()
        ));
        out.push_str(&format!(
            "presenter_transitions={}\n",
            self.presenter.transitions()
        ));
        out.push_str(&format!(
            "presenter_failures={}\n",
            self.presenter.preferred_failures()
        ));
        out.push_str(&format!(
            "fallback_threshold={FALLBACK_MAX_CONSECUTIVE_FAILURES}\n"
        ));
        out.push_str(&format!(
            "presenter_failures_in_window={}\n",
            self.presenter.failures_in_window(now_ms)
        ));
        out.push_str(&format!(
            "presenter_failure_window_ms={}\n",
            self.presenter.failure_window_ms()
        ));
        out.push_str(&format!(
            "presenter_failure_budget={}\n",
            self.presenter.max_failures_in_window()
        ));
        out.push_str(&format!(
            "fallback_used={}\n",
            u8::from(self.presenter.fallback_used())
        ));
        out.push_str(&format!(
            "fallback_reason={}\n",
            self.presenter
                .fallback_reason()
                .map(FallbackReason::label)
                .unwrap_or("-")
        ));
        out.push_str(&format!(
            "fallback_epoch={}\n",
            self.presenter.fallback_epoch().unwrap_or(0)
        ));
        out.push_str(&format!("fallback_spawns={}\n", self.fallback_spawns));
        #[cfg(feature = "lab-hooks")]
        out.push_str(&format!(
            "test_presenter_fail={}\n",
            self.worker
                .test_presenter_fail
                .map(|fail| fail.label())
                .unwrap_or_else(|| "-".to_string())
        ));
        out.push_str(&format!("epoch={}\n", self.core.epoch.0));
        out.push_str(&format!(
            "worker_pid={}\n",
            self.worker.worker_pid.unwrap_or(0)
        ));
        out.push_str(&format!("restarts={}\n", self.core.restart_attempts));
        out.push_str(&format!(
            "consecutive_failures={}\n",
            self.core.consecutive_failures
        ));
        out.push_str(&format!(
            "accepted_connections={}\n",
            self.core.accepted_total
        ));
        out.push_str(&format!("active_connections={}\n", self.core.active.len()));
        let ids: Vec<String> = self.core.active.iter().map(|c| c.0.to_string()).collect();
        out.push_str(&format!("active_connection_ids={}\n", ids.join(",")));
        out.push_str(&format!("commits={}\n", self.core.commits));
        out.push_str(&format!("rejected_commits={}\n", self.rejected_commits));
        out.push_str(&format!("presented_seq={}\n", self.core.presented_seq));
        out.push_str(&format!("stale_rejected={}\n", self.core.stale_rejected));
        out.push_str(&format!(
            "duplicates_ignored={}\n",
            self.core.duplicates_ignored
        ));
        out.push_str(&format!("in_flight={}\n", self.core.in_flight_len()));
        out.push_str(&format!(
            "pending_callbacks={}\n",
            self.core.pending_callbacks()
        ));
        out.push_str(&format!("snapshots={}\n", self.snapshots.len()));
        out.push_str(&format!(
            "snapshot_budget_bytes={}\n",
            self.config.snapshot_budget_bytes
        ));
        out.push_str(&format!(
            "live_snapshot_bytes={}\n",
            self.live_snapshot_bytes()
        ));
        if let Some(arena) = self.arena.as_ref() {
            out.push_str(&format!("arena_bytes={}\n", arena.len()));
            out.push_str(&format!("arena_free_bytes={}\n", arena.free_bytes()));
            out.push_str(&format!("arena_allocations={}\n", arena.allocations()));
            out.push_str(&format!("arena_reuses={}\n", arena.reuses()));
        } else {
            out.push_str(
                "arena_bytes=0\narena_free_bytes=0\narena_allocations=0\narena_reuses=0\n",
            );
        }
        out.push_str(&format!(
            "arena_retiring_slots={}\n",
            self.arena_retire.len()
        ));
        out.push_str(&format!(
            "arena_quarantine_reclaims={}\n",
            self.arena_quarantine_reclaims
        ));
        out.push_str(&format!(
            "arena_direct_reclaims={}\n",
            self.arena_direct_reclaims
        ));
        // Total historical reader-epoch entries retained across live snapshots
        // and retiring arena slots. Pruning keeps this bounded by the current
        // epoch plus live retired/queued epochs across repeated recovery.
        let reader_epoch_entries: usize = self
            .snapshots
            .values()
            .map(|entry| entry.sent_epochs.len())
            .sum::<usize>()
            + self
                .arena_retire
                .iter()
                .map(|record| record.reader_epochs.len())
                .sum::<usize>();
        out.push_str(&format!("reader_epoch_entries={reader_epoch_entries}\n"));
        out.push_str(&format!("output_path={}\n", self.output_path.display()));
        out.push_str(&format!("output_epoch={}\n", self.output_epoch));
        out.push_str(&format!("output_failures={}\n", self.output_failures));
        out.push_str(&format!("workers_spawned={}\n", self.workers_spawned));
        out.push_str(&format!("spawn_refusals={}\n", self.spawn_refusals));
        out.push_str(&format!(
            "worker_full_recomposes={}\n",
            self.worker_full_recomposes
        ));
        out.push_str(&format!(
            "worker_damage_recomposes={}\n",
            self.worker_damage_recomposes
        ));
        out.push_str(&format!(
            "worker_skipped_composes={}\n",
            self.worker_skipped_composes
        ));
        out.push_str(&format!(
            "worker_reused_layers={}\n",
            self.worker_reused_layers
        ));
        out.push_str(&format!(
            "worker_composed_pixels={}\n",
            self.worker_composed_pixels
        ));
        out.push_str(&format!(
            "worker_last_reused_layers={}\n",
            self.worker_last_reused_layers
        ));
        out.push_str(&format!(
            "worker_last_composed_pixels={}\n",
            self.worker_last_composed_pixels
        ));
        out.push_str(&format!(
            "restoring={}\n",
            u8::from(self.core.restore_in_progress())
        ));
        out.push_str(&format!(
            "restore_watermark={}\n",
            self.core.restore_watermark().unwrap_or(0)
        ));
        out.push_str(&format!(
            "pending_restore_commits={}\n",
            self.core.pending_restore_commits()
        ));
        out.push_str(&format!(
            "pending_removes={}\n",
            self.core.pending_removes()
        ));
        #[cfg(feature = "lab-hooks")]
        {
            out.push_str(&format!(
                "fault_armed={}\n",
                self.worker.pending_fault.as_deref().unwrap_or("-")
            ));
            out.push_str(&format!(
                "fault_marker={}\n",
                self.worker
                    .current_fault_marker
                    .as_ref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_else(|| "-".to_string())
            ));
        }
        out.push_str(&format!("last_detect_us={}\n", self.last_detect_us));
        out.push_str(&format!("last_recover_us={}\n", self.last_recover_us));
        out.push_str(&format!(
            "last_worker_error={}\n",
            if self.last_worker_error.is_empty() {
                "-"
            } else {
                self.last_worker_error.as_str()
            }
        ));
        out.push_str(&format!("retired_workers={}\n", self.worker.retired.len()));
        out.push_str(&format!("retired_quarantine_cap={MAX_RETIRED_WORKERS}\n"));
        out.push_str(&format!(
            "quarantine_full_refusals={}\n",
            self.quarantine_refusals
        ));
        out.push_str(&format!(
            "quarantine_hold={}\n",
            u8::from(self.quarantine_hold_active())
        ));
        out.push_str(&format!(
            "quarantine_spawn_waiting={}\n",
            self.worker.quarantine_spawn_waiting.unwrap_or(0)
        ));
        out.push_str(&format!("outbound_queued={}\n", self.worker_outbound.len()));
        out.push_str(&format!("outbound_peak={}\n", self.outbound_peak));
        out.push_str(&format!("ipc_messages={}\n", self.ipc_messages));
        out.push_str(&format!("ipc_fds_passed={}\n", self.ipc_fds_passed));
        out.push_str(&format!(
            "snapshot_bytes_copied={}\n",
            self.snapshot_bytes_copied
        ));
        out.push_str(&format!("snapshots_created={}\n", self.snapshots_created));
        let focus_label = |focus: Option<SurfaceKey>| match focus {
            Some(key) => format!("{}:{}", key.connection.0, key.surface),
            None => "-".to_string(),
        };
        out.push_str(&format!(
            "keyboard_focus={}\n",
            focus_label(self.input.keyboard_focus())
        ));
        out.push_str(&format!(
            "pointer_focus={}\n",
            focus_label(self.input.pointer_focus())
        ));
        let (pointer_x, pointer_y) = self.input.pointer_position();
        out.push_str(&format!("pointer_x={pointer_x}\npointer_y={pointer_y}\n"));
        let modifiers = self.input.modifiers();
        out.push_str(&format!(
            "modifiers={}:{}:{}:{}\n",
            modifiers.depressed, modifiers.latched, modifiers.locked, modifiers.group
        ));
        out.push_str(&format!("keys_down={}\n", self.input.keys_down().len()));
        out.push_str(&format!(
            "pointer_buttons={}\n",
            self.input.buttons_down().len()
        ));
        out.push_str(&format!(
            "input_serial_next={}\n",
            self.input.next_serial_preview()
        ));
        out.push_str(&format!("seat_objects={}\n", self.seat_objects));
        out.push_str(&format!("seat_keyboard_objects={}\n", self.keyboards.len()));
        out.push_str(&format!("seat_pointer_objects={}\n", self.pointers.len()));
        out.push_str(&format!(
            "wm_enabled={}\n",
            u8::from(self.config.wm_enabled)
        ));
        out.push_str(&format!("workspace={}\n", self.wm.current_workspace() + 1));
        out.push_str(&format!("workspace_count={WORKSPACE_COUNT}\n"));
        out.push_str(&format!("wm_windows={}\n", self.wm.window_count()));
        out.push_str(&format!("wm_visible={}\n", self.wm.visible_windows().len()));
        out.push_str(&format!("wm_focus={}\n", focus_label(self.wm.focused())));
        out.push_str(&format!("wm_commands={}\n", self.wm_commands));
        out.push_str(&format!("wm_tx_accepted={}\n", self.wm_tx_accepted));
        out.push_str(&format!("wm_tx_deferred={}\n", self.wm_tx_deferred));
        out.push_str(&format!("wm_tx_coalesced={}\n", self.wm_tx_coalesced));
        out.push_str(&format!(
            "wm_tx_pending={}\n",
            u8::from(self.pending_target.is_some())
        ));
        out.push_str(&format!("hidden_commits={}\n", self.hidden_commits));
        out.push_str(&format!(
            "scene_generation={}\n",
            self.core.scene_generation
        ));
        out.push_str(&format!(
            "scene_acked_generation={}\n",
            self.core.scene_acked_generation
        ));
        out.push_str(&format!(
            "scene_pending={}\n",
            u8::from(self.core.scene_pending())
        ));
        out.push_str(&format!("scene_coalesced={}\n", self.core.scene_coalesced));
        out.push_str(&format!(
            "pending_scene_callbacks={}\n",
            self.core.pending_scene_callbacks()
        ));
        out.push_str(&format!("wm_layout={}\n", self.wm_layout_status()));
        out.push_str(&format!("layer_count={}\n", self.layer_records.len()));
        out.push_str(&format!(
            "layer_mapped={}\n",
            self.layer_stack.mapped_count()
        ));
        out.push_str(&format!(
            "layer_configured={}\n",
            self.layer_records
                .values()
                .filter(|record| record.configured)
                .count()
        ));
        let area = self.usable_area_for(&self.layer_stack);
        out.push_str(&format!(
            "usable_area={},{},{},{}\n",
            area.x, area.y, area.width, area.height
        ));
        out.push_str(&format!("layer_layout={}\n", self.layer_layout_status()));
        out.push_str(&format!("lock_phase={}\n", self.lock_phase.label()));
        out.push_str(&format!(
            "locked={}\n",
            u8::from(self.lock_phase != SessionLockPhase::Unlocked)
        ));
        out.push_str(&format!(
            "lock_owner={}\n",
            self.lock_owner_connection
                .map(|connection| connection.0.to_string())
                .unwrap_or_else(|| "-".to_string())
        ));
        out.push_str(&format!(
            "lock_surfaces={}\n",
            self.lock_surface_records.len()
        ));
        let mut lock_surface_keys: Vec<String> = self
            .lock_surface_records
            .values()
            .map(|record| format!("{}:{}", record.connection.0, record.surface_key.surface))
            .collect();
        lock_surface_keys.sort();
        out.push_str(&format!(
            "lock_surface_keys={}\n",
            if lock_surface_keys.is_empty() {
                "-".to_string()
            } else {
                lock_surface_keys.join(",")
            }
        ));
        out.push_str(&format!("lock_outputs={}\n", self.lock_outputs.len()));
        out.push_str(&format!(
            "lock_outputs_secure={}\n",
            self.lock_outputs
                .values()
                .filter(|output| output.committed)
                .count()
        ));
        out.push_str(&format!(
            "lock_content_layers={}\n",
            self.lock_content_order.len()
        ));
        out.push_str(&format!(
            "lock_required_generation={}\n",
            self.lock_required_generation
        ));
        out.push_str(&format!(
            "lock_retain_on_loss={}\n",
            u8::from(self.lock_retain_on_loss)
        ));
        out.push_str(&format!(
            "lock_rejected_requests={}\n",
            self.lock_rejected_requests
        ));
        out.push_str(&format!(
            "lock_rejected_unauthorized={}\n",
            self.lock_rejected_unauthorized
        ));
        out.push_str(&format!(
            "lock_rejected_quarantine={}\n",
            self.lock_rejected_quarantine
        ));
        out.push_str(&format!(
            "trusted_locker_policy={}\n",
            if self.config.trusted_lockers.is_empty() {
                "none"
            } else {
                "configured"
            }
        ));
        out.push_str(&format!(
            "trusted_lockers={}\n",
            self.config.trusted_lockers.len()
        ));
        out.push_str(&format!(
            "lock_takeover_challenges={}\n",
            self.lock_takeover_challenge_count
        ));
        out.push_str(&format!(
            "lock_takeover_authorized={}\n",
            self.lock_takeover_authorized_count
        ));
        out.push_str(&format!(
            "lock_takeover_rejected_auth={}\n",
            self.lock_takeover_rejected_auth
        ));
        out.push_str(&format!("lock_takeovers={}\n", self.lock_takeovers));
        out.push_str(&format!("lock_unlocks={}\n", self.lock_unlocks));
        out.push_str(&format!(
            "lock_surface_commits={}\n",
            self.lock_surface_commits
        ));
        out.push_str(&format!(
            "theme_background={}\n",
            self.theme_background.as_deref().unwrap_or("default")
        ));
        out.push_str(&format!(
            "theme_foreground={}\n",
            self.theme_foreground.as_deref().unwrap_or("-")
        ));
        out.push_str(&format!(
            "theme_accent={}\n",
            self.theme_accent.as_deref().unwrap_or("-")
        ));
        out.push_str(&format!(
            "theme_source={}\n",
            if self.theme_background.is_some() {
                "file"
            } else {
                "default"
            }
        ));
        out.push_str(&format!(
            "synthetic_input_events={}\n",
            self.synthetic_input_events
        ));
        out.push_str(&format!(
            "synthetic_input_ignored={}\n",
            self.synthetic_input_ignored
        ));
        out.push_str(&format!(
            "synthetic_input_rejected={}\n",
            self.synthetic_input_rejected
        ));
        out.push_str(&format!(
            "control_pending={}\n",
            self.control_pending.len() + self.control_in_service
        ));
        out.push_str(&format!("control_accepted={}\n", self.control_accepted));
        out.push_str(&format!("control_reaped={}\n", self.control_reaped));
        out.push_str(&format!(
            "input_source_enabled={}\n",
            u8::from(self.config.input_source_enabled)
        ));
        out.push_str(&format!(
            "input_source_connected={}\n",
            u8::from(
                self.input_source
                    .as_ref()
                    .is_some_and(|source| source.hello_done)
            )
        ));
        out.push_str(&format!(
            "input_source_name={}\n",
            self.input_source_status_name()
        ));
        out.push_str(&format!(
            "input_source_caps={}\n",
            self.input_source_status_caps()
        ));
        out.push_str(&format!(
            "input_source_accepted={}\n",
            self.input_source_accepted
        ));
        out.push_str(&format!(
            "input_source_events={}\n",
            self.input_source_events
        ));
        out.push_str(&format!(
            "input_source_rejected={}\n",
            self.input_source_rejected
        ));
        out.push_str(&format!(
            "input_source_disconnects={}\n",
            self.input_source_disconnects
        ));
        out.push_str(&format!(
            "input_source_policy={}\n",
            self.input_source_policy_label()
        ));
        out.push_str(&format!(
            "input_source_trusted_sources={}\n",
            self.config.trusted_input_sources.len()
        ));
        out.push_str(&format!(
            "input_source_pending={}\n",
            self.input_source_pending.len()
        ));
        out.push_str(&format!("journal_capacity={}\n", self.journal.capacity()));
        out.push_str(&format!(
            "journal_total={}\n",
            self.journal.total_recorded()
        ));
        out.push_str(&format!("journal_stored={}\n", self.journal.len()));
        out.push_str(&format!("journal_dropped={}\n", self.journal.dropped()));
        out
    }
}
