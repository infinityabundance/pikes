//! Session authority WM glue: scene ordering, configure/input sync, atomic
//! WM/layer transaction application and the single shared native command
//! dispatch path (physical bindings, control plane, Omarchy adapter).

use super::*;
use crate::core::bindings::{
    BindingAction, BINDING_OPTION_MOUSE, KEYCODE_MOUSE_LEFT, KEYCODE_MOUSE_RIGHT,
};
use crate::core::input::{
    InputResult, LayerPopupInputSurface, PointerInteraction, POINTER_EDGE_BOTTOM,
    POINTER_EDGE_LEFT, POINTER_EDGE_RIGHT, POINTER_EDGE_TOP,
};
use crate::core::wm::{
    fit_aspect_ratio, CommandOutcome, LaunchPlacement, WindowPolicy, WorkspacePlacement,
    MAX_FLOAT_COORD, MAX_FLOAT_DIMENSION, MAX_RESIZE_PIXELS,
};
use crate::RetainCompact;

const MAX_PENDING_EVALS: usize = 4;

/// Layer, callbacks and presentation feedback returned unchanged when a
/// pending-map stage is refused before admission.
type StagedMapParts = (
    Layer,
    Vec<wl_callback::WlCallback>,
    Vec<presentation::FeedbackRecord>,
);

fn expand_tile_rect(rect: TileRect, by: i32) -> TileRect {
    if rect.is_empty() || by <= 0 {
        return rect;
    }
    let by = i64::from(by);
    let x0 = (i64::from(rect.x) - by).clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
    let y0 = (i64::from(rect.y) - by).clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
    let width = (i64::from(rect.width) + by * 2).clamp(0, i64::from(u32::MAX)) as u32;
    TileRect::new(
        x0,
        y0,
        width,
        (i64::from(rect.height) + by * 2).clamp(0, i64::from(u32::MAX)) as u32,
    )
}

impl SessionState {
    pub(super) fn usable_area_for(&self, layers: &LayerRegistry) -> TileRect {
        match layers.usable_area(self.config.output_width, self.config.output_height) {
            Ok(rect) => TileRect::new(rect.x, rect.y, rect.width, rect.height),
            Err(_) => TileRect::new(0, 0, self.config.output_width, self.config.output_height),
        }
    }

    pub(super) fn wm_output_rect(&self) -> TileRect {
        TileRect::new(0, 0, self.config.output_width, self.config.output_height)
    }

    fn wm_geometry(&self) -> (TileRect, TileRect) {
        (
            self.wm_output_rect(),
            self.usable_area_for(&self.layer_stack),
        )
    }

    /// Consume the one-shot launch placement of the client on `connection`,
    /// keyed by the authority-observed client pid (token env match inside the
    /// authority, pid fallback in `SessionExec`).
    fn wm_take_launch_placement(&mut self, connection: ConnectionId) -> Option<LaunchPlacement> {
        let pid = self.clients.pid_for(connection);
        self.session_exec.take_launch_placement(pid)
    }

    /// Consume the launch placement for `connection` as a ready pre-map policy.
    /// While locked, workspace targets are forced silent so lock state and the
    /// visible workspace never change; float/size/no_initial_focus still apply.
    pub(super) fn wm_launch_policy(
        &mut self,
        connection: ConnectionId,
        locked: bool,
    ) -> WindowPolicy {
        let Some(mut placement) = self.wm_take_launch_placement(connection) else {
            return WindowPolicy::default();
        };
        if locked {
            placement.workspace = placement.workspace.map(WorkspacePlacement::silent);
        }
        placement.overlay(WindowPolicy::default())
    }

    fn wm_unlocked(&self) -> bool {
        self.config.wm_enabled && !self.session_locked()
    }

    fn wm_input_ready(&self) -> bool {
        self.wm_unlocked() && !self.input.lock_active
    }

    /// Predicted actual ordinary focus for a tentative WM state: the
    /// tentative focused window of a visible workspace when effective seat
    /// ownership (unlocked; no layer/panel/popup/focus-grab override) resolves
    /// to it. Used to choose active vs inactive per-window opacity at scene
    /// build time (D188/D201).
    pub(super) fn wm_opacity_active(&self, wm: &Wm, key: SurfaceKey) -> bool {
        let preview = self.lock_unlock_preview;
        if !preview && self.session_locked() {
            return false;
        }
        if !preview && (self.input.lock_active || self.lock_phase != SessionLockPhase::Unlocked) {
            return false;
        }
        let root = self.hierarchy.root_of(key).unwrap_or(key);
        let Some(focus) = wm.focused() else {
            return false;
        };
        let focus_ok = if preview {
            self.input
                .effective_keyboard_focus_with_lock(Some(focus), false)
                == Some(focus)
        } else {
            self.input.focused_window_for(Some(focus)) == Some(focus)
        };
        focus == root
            && wm.workspace_is_visible(wm.workspace_of(focus).unwrap_or(usize::MAX))
            && focus_ok
    }

    /// Effective per-layer opacity in thousandths for one window root.
    pub(super) fn wm_layer_opacity(&self, wm: &Wm, key: SurfaceKey) -> u16 {
        let root = self.hierarchy.root_of(key).unwrap_or(key);
        wm.window_opacity_for_focus(root, self.wm_opacity_active(wm, root))
    }

    /// Actual ordinary keyboard-focus recipient: the WM-focused window of the
    /// displayed effective workspace only when it also owns effective seat
    /// keyboard focus (unlocked; no layer, panel, popup or focus-grab override).
    pub(super) fn focused_window(&self) -> Option<SurfaceKey> {
        if self.session_locked() || self.input.lock_active {
            return None;
        }
        let key = self.wm.focused()?;
        (self.input.keyboard_focus == Some(key)
            && self.wm.workspace_is_visible(self.wm.workspace_of(key)?))
        .then_some(key)
    }

    /// Re-check WM focus against the current output/usable-area geometry after
    /// a lock-path layer change that bypasses scene target enforcement.
    pub(super) fn wm_enforce_focus_geometry(&mut self) {
        let (output, area) = self.wm_geometry();
        if self.wm.enforce_focus_visibility(output, area) {
            self.bump_layout_generation();
        }
    }

    pub(super) fn wm_layer_for_in(
        &self,
        wm: &Wm,
        layers: &LayerRegistry,
        key: SurfaceKey,
        base: Layer,
    ) -> Option<Layer> {
        let tile = wm.rect_for(key, self.wm_output_rect(), self.usable_area_for(layers))?;
        if tile.is_empty() {
            return None;
        }
        let mut layer = base;
        layer.x = tile.x;
        layer.y = tile.y;
        layer.tile_width = tile.width;
        layer.tile_height = tile.height;
        layer.border = self.wm_border_style(wm, key);
        self.apply_viewport_layer(&mut layer);
        Some(layer)
    }

    /// Canonical border ring style for one WM window (none for fullscreen or
    /// zero-width borders; active/inactive focus color otherwise).
    pub(super) fn wm_border_style(&self, wm: &Wm, key: SurfaceKey) -> BorderStyle {
        let cfg = wm.config;
        let border_size = wm.window_border_size(key);
        if wm.is_fullscreen(key) || border_size == 0 {
            return BorderStyle::default();
        }
        BorderStyle {
            width: border_size,
            rgb: if wm.focused() == Some(key) {
                cfg.active_border
            } else {
                cfg.inactive_border
            },
        }
    }

    pub(super) fn layer_layer_for_in(
        &self,
        layers: &LayerRegistry,
        key: SurfaceKey,
        base: Layer,
    ) -> Option<Layer> {
        let surface = layers.get(key)?;
        if !surface.mapped {
            return None;
        }
        let rect = compute_geometry(
            &surface.state,
            self.config.output_width,
            self.config.output_height,
        )
        .ok()?;
        if rect.is_empty() {
            return None;
        }
        let mut layer = base;
        layer.x = rect.x;
        layer.y = rect.y;
        layer.tile_width = rect.width;
        layer.tile_height = rect.height;
        layer.border = BorderStyle::default();
        self.apply_viewport_layer(&mut layer);
        Some(layer)
    }

    /// Complete ordered visible scene (bottom to top) for a tentative WM and
    /// layer registry: background < bottom < regular windows < top < overlay.
    /// Within a layer surfaces keep stable authority insertion order; WM
    /// windows keep deterministic regular-layer stacking order; unmanaged
    /// regular windows keep ascending `SurfaceKey` order. `commit` optionally
    /// supplies a layer that is not yet in `core.scene` (a just-snapshotted
    /// commit).
    pub(super) fn visible_layers_for(
        &self,
        wm: &Wm,
        layers: &LayerRegistry,
        commits: &[Layer],
        removals: &BTreeSet<SurfaceKey>,
    ) -> Vec<Layer> {
        self.build_visible_layers_with(wm, layers, &self.hierarchy, commits, removals)
    }

    pub(super) fn wm_note_scene_accepted(
        &mut self,
        before_generation: u64,
        before_coalesced: u64,
        bump: bool,
    ) {
        if self.core.scene_generation != before_generation
            || self.core.scene_coalesced > before_coalesced
            || (bump && self.core.dpms_off)
        {
            if bump {
                self.bump_state_generation();
            }
            self.wm_note_scene_journal(
                WmSceneOutcome::Accepted,
                before_generation,
                before_coalesced,
            );
        }
    }

    pub(super) fn wm_note_scene_journal(
        &mut self,
        outcome: WmSceneOutcome,
        before_generation: u64,
        before_coalesced: u64,
    ) {
        let generation = self.core.scene_generation;
        if generation != before_generation {
            self.record_journal(JournalEvent::WmSceneTransaction {
                outcome,
                generation,
            });
        }
        if self.core.scene_coalesced > before_coalesced {
            self.record_journal(JournalEvent::WmSceneTransaction {
                outcome: WmSceneOutcome::Coalesced,
                generation,
            });
        }
    }

    pub(super) fn wm_error_deferrable(err: &StateError) -> bool {
        matches!(
            err,
            StateError::InFlightFull | StateError::PendingCallbacksFull
        )
    }

    fn layer_input_surfaces_for(&self, layers: &LayerRegistry) -> Vec<LayerInputSurface> {
        let mut out = Vec::new();
        for kind in [
            LayerKind::Background,
            LayerKind::Bottom,
            LayerKind::Top,
            LayerKind::Overlay,
        ] {
            for key in layers.mapped_in_layer(kind) {
                let Some(surface) = layers.get(key) else {
                    continue;
                };
                let Ok(rect) = compute_geometry(
                    &surface.state,
                    self.config.output_width,
                    self.config.output_height,
                ) else {
                    continue;
                };
                if rect.is_empty() {
                    continue;
                }
                out.push(LayerInputSurface {
                    surface: key,
                    rect: InputRect::new(rect.x, rect.y, rect.width, rect.height),
                    input_region: self.committed_input_region(key),
                    layer: kind,
                    keyboard: surface.state.keyboard_interactivity,
                    order: surface.order,
                });
            }
        }
        out
    }

    pub(super) fn sync_layer_input(&mut self) {
        self.sync_layer_hierarchy_mapped();
        let inputs = self.layer_input_surfaces_for(&self.layer_stack);
        let popups: Vec<LayerPopupInputSurface> =
            self.layer_popup_input_surfaces_for(&self.layer_stack);
        let delta = self.input.sync_layer_surfaces(inputs, popups);
        self.apply_input_delta(delta);
    }

    /// Clone the single coalesced pending target, or a fresh target based on
    /// the accepted WM/layer state, together with whether one was pending.
    pub(super) fn pending_scene_target(&self) -> (bool, PendingTarget) {
        let pending = self.pending_target.is_some();
        let target = self
            .pending_target
            .clone()
            .unwrap_or_else(|| PendingTarget {
                wm: self.wm.clone(),
                layers: self.layer_stack.clone(),
                removals: BTreeSet::new(),
                commit: None,
            });
        (pending, target)
    }

    fn pending_scene_target_with_wm(&self, wm: Wm) -> PendingTarget {
        match self.pending_target.clone() {
            Some(mut pending) => {
                pending.wm = wm;
                pending
            }
            None => PendingTarget {
                wm,
                layers: self.layer_stack.clone(),
                removals: BTreeSet::new(),
                commit: None,
            },
        }
    }

    pub(super) fn apply_scene_target_reported(
        &mut self,
        target: PendingTarget,
        superseded: bool,
        what: &'static str,
    ) {
        if let Err(err) = self.apply_scene_target(target, superseded, what, true) {
            if !Self::wm_error_deferrable(&err) {
                self.set_last_error(format!("{what} rejected: {err:?}"));
            }
        }
    }

    /// Apply one complete scene/WM target transaction. Admission covers the
    /// whole target; an accepted target replaces accepted WM/layer state and
    /// advances input/configures together, a deferrable failure keeps the one
    /// bounded pending target, and a non-deferrable rejection releases any
    /// pending layer commit resources and changes nothing.
    pub(super) fn apply_scene_target(
        &mut self,
        mut target: PendingTarget,
        superseded: bool,
        what: &'static str,
        count_tx: bool,
    ) -> Result<(), StateError> {
        let output = self.wm_output_rect();
        let area = self.usable_area_for(&target.layers);
        target.wm.enforce_focus_visibility(output, area);
        let commits: Vec<Layer> = target
            .commit
            .as_ref()
            .map(|commit| vec![commit.layer])
            .unwrap_or_default();
        let layout_intent_changed = !crate::core::control::wm_layout_equal(&self.wm, &target.wm)
            || crate::core::layer::layout_intent_changed(&self.layer_stack, &target.layers);
        let visible =
            self.visible_layers_for(&target.wm, &target.layers, &commits, &target.removals);
        let removals: Vec<SurfaceKey> = target.removals.iter().copied().collect();
        let callback_pending = !commits.is_empty();
        let before_generation = self.core.scene_generation;
        let before_coalesced = self.core.scene_coalesced;
        let result = self.core.reduce(Event::WmTransaction {
            commits: commits.clone(),
            remove: removals,
            visible,
            callback_pending,
        });
        match result {
            Ok(effects) => {
                self.wm = target.wm;
                self.layer_stack = target.layers;
                self.sync_layer_hierarchy_mapped();
                self.pending_target = None;
                if count_tx {
                    self.wm_tx_accepted = self.wm_tx_accepted.saturating_add(1);
                }
                if let Some(mut commit) = target.commit {
                    self.track_commit(
                        &effects,
                        commit.connection,
                        commit.callbacks,
                        &mut commit.feedback,
                    );
                }
                // Every accepted WM/layer/scene target is an authoritative
                // state transition, even when only WM focus/workspace or layer
                // metadata changed without a derived scene-generation change.
                // Only intent-relevant changes advance layout_generation;
                // content-only scene/layer commits do not.
                self.bump_state_generation();
                if layout_intent_changed {
                    self.bump_layout_generation();
                }
                self.wm_note_scene_accepted(before_generation, before_coalesced, false);
                self.apply_effects(effects, 0);
                self.wm_sync_input();
                self.wm_sync_configures();
                self.enforce_popup_grab_focus();
                self.sync_hierarchy_pointer_input();
                self.send_deferred_popup_configures();
                self.reconstrain_reactive_popups();
                Ok(())
            }
            Err(err) if Self::wm_error_deferrable(&err) => {
                self.pending_target = Some(target);
                if count_tx {
                    self.wm_tx_deferred = self.wm_tx_deferred.saturating_add(1);
                    if superseded {
                        self.wm_tx_coalesced = self.wm_tx_coalesced.saturating_add(1);
                    }
                }
                let outcome = if superseded {
                    WmSceneOutcome::Coalesced
                } else {
                    WmSceneOutcome::Deferred
                };
                self.record_journal(JournalEvent::WmSceneTransaction {
                    outcome,
                    generation: self.core.scene_generation,
                });
                Err(err)
            }
            Err(err) => {
                if let Some(commit) = target.commit {
                    self.discard_pending_layer_commit(commit);
                }
                self.set_last_error(format!("{what} rejected: {err:?}"));
                Err(err)
            }
        }
    }

    /// Attempt one complete WM scene transaction for `candidate`. On success
    /// the candidate becomes the accepted WM state and input routing/configures
    /// advance only after the core accepted the resulting scene generation. On
    /// admission rejection the candidate is retained as the single bounded
    /// coalesced pending target; accepted WM state, input routing and configures
    /// are untouched until a later retry succeeds.
    pub(super) fn wm_try_apply(
        &mut self,
        mut candidate: Wm,
        superseded_pending: bool,
    ) -> Result<(), StateError> {
        candidate.consumed_keys = self.wm.consumed_keys.clone();
        let target = self.pending_scene_target_with_wm(candidate);
        self.apply_scene_target(target, superseded_pending, "wm transaction", true)
    }

    /// Retry the single coalesced pending scene target after budget frees.
    pub(super) fn wm_retry_pending(&mut self) -> bool {
        if self.wm_retry_active {
            return false;
        }
        let Some(target) = self.pending_target.clone() else {
            return false;
        };
        self.wm_retry_active = true;
        let result = self.apply_scene_target(target, false, "pending scene", true);
        self.wm_retry_active = false;
        match result {
            Ok(()) => true,
            Err(err) => {
                self.set_last_error(format!("pending scene deferred: {err:?}"));
                false
            }
        }
    }

    pub(super) fn wm_sync_input(&mut self) {
        if self.config.wm_enabled {
            let (output, area) = self.wm_geometry();
            let mut visible = Vec::new();
            for key in self.wm.displayed_windows() {
                if let Some(rect) = self.wm.rect_for(key, output, area) {
                    let mapping = self.wm_toplevel_input_mapping(key, rect);
                    if !mapping.is_empty() {
                        visible.push(self.pointer_input_surface(key, mapping));
                    }
                }
            }
            let delta = self.input.sync_wm_toplevels(&visible, self.wm.focused());
            self.apply_input_delta(delta);
        }
        self.sync_layer_input();
    }

    fn wm_configure_target(
        &self,
        wm: &Wm,
        key: SurfaceKey,
        output: TileRect,
        area: TileRect,
    ) -> Option<(u32, u32, bool)> {
        let rect = wm
            .rect_for(key, output, area)
            .filter(|rect| !rect.is_empty())?;
        let tiled = wm.fullscreen_mode(key) == FullscreenMode::None && !wm.is_floating(key);
        Some((rect.width, rect.height, tiled))
    }

    pub(super) fn wm_sync_configures(&mut self) {
        if !self.config.wm_enabled {
            return;
        }
        let focus = self.wm.focused();
        let (output, area) = self.wm_geometry();
        let mut desired = Vec::new();
        for key in self.wm.visible_windows() {
            if let Some((width, height, tiled)) =
                self.wm_configure_target(&self.wm, key, output, area)
            {
                let fullscreen = self.wm.client_fullscreen_mode(key);
                desired.push((key, width, height, focus == Some(key), fullscreen, tiled));
            }
        }
        for (key, width, height, active, fullscreen, tiled) in desired {
            let up_to_date = self
                .surfaces
                .get(&key)
                .and_then(|surface| self.xdg_records.get(&surface.id()))
                .is_some_and(|record| {
                    record.toplevel.is_some()
                        && record.configured_size == Some((width, height))
                        && record.configured_active == active
                        && record.configured_fullscreen == fullscreen as u8
                        && record.configured_tiled == tiled
                });
            if !up_to_date {
                self.wm_send_configure(key, width, height, active, fullscreen, tiled);
            }
        }
    }

    /// Send one xdg_toplevel configure sequence for `key` and record the
    /// configured state. Shared by layout-driven sync and protocol-mandated
    /// acknowledgements for repeated, policy-rejected or pre-map requests.
    fn wm_send_configure(
        &mut self,
        key: SurfaceKey,
        width: u32,
        height: u32,
        active: bool,
        fullscreen: FullscreenMode,
        tiled: bool,
    ) -> bool {
        let Some(id) = self.surfaces.get(&key).map(|surface| surface.id()) else {
            return false;
        };
        let Some(record) = self.xdg_records.get_mut(&id) else {
            return false;
        };
        let Some(toplevel) = record.toplevel.clone() else {
            return false;
        };
        // xdg-shell configure states are an array of native-endian u32 values;
        // wayland-rs exposes the raw array bytes.
        let mut states = Vec::with_capacity(24);
        let mut push_state = |state: u8| {
            states.extend_from_slice(&u32::from(state).to_ne_bytes());
        };
        if tiled && record.wm_base_version >= 2 {
            for state in [
                XDG_TOPLEVEL_STATE_TILED_LEFT,
                XDG_TOPLEVEL_STATE_TILED_RIGHT,
                XDG_TOPLEVEL_STATE_TILED_TOP,
                XDG_TOPLEVEL_STATE_TILED_BOTTOM,
            ] {
                push_state(state);
            }
        }
        if fullscreen == FullscreenMode::Fullscreen {
            push_state(XDG_TOPLEVEL_STATE_FULLSCREEN);
        } else if fullscreen == FullscreenMode::Maximized {
            push_state(XDG_TOPLEVEL_STATE_MAXIMIZED);
        }
        if active {
            push_state(XDG_TOPLEVEL_STATE_ACTIVATED);
        }
        toplevel.configure(width as i32, height as i32, states);
        record.serial = super::surface::next_config_serial(record.serial);
        record.xdg_surface.configure(record.serial);
        record.configured_size = Some((width, height));
        record.configured_active = active;
        record.configured_fullscreen = fullscreen as u8;
        record.configured_tiled = tiled;
        true
    }

    /// Remove a tracked WM window atomically: the retained scene retirement and
    /// the remaining workspace's final visible set are one transaction. Input
    /// routing and configures advance only when the core accepts it; otherwise
    /// the whole removal stays in the single coalesced pending target.
    pub(super) fn wm_drop_window(&mut self, key: SurfaceKey) {
        if !self.config.wm_enabled {
            return;
        }
        self.input.cancel_pointer_interaction_for(key);
        if self.core.lock_active && self.lock_phase != SessionLockPhase::Unlocked {
            let (output, area) = self.wm_geometry();
            let mut candidate = self.wm.clone();
            let changed = candidate.remove_window_in(key, output, area);
            let enforced = candidate.enforce_focus_visibility(output, area);
            self.wm = candidate;
            if changed || enforced {
                self.bump_layout_generation();
            }
            if self.core.scene.contains_key(&key) {
                if let Ok(effects) = self.core.reduce(Event::RemoveSurface { surface: key }) {
                    self.bump_state_generation();
                    self.apply_effects(effects, 0);
                }
            }
            self.wm_sync_input();
            return;
        }
        let had_pending = self.pending_target.is_some();
        let (output, area) = self.wm_geometry();
        let mut candidate = self
            .pending_target
            .as_ref()
            .map(|pending| pending.wm.clone())
            .unwrap_or_else(|| self.wm.clone());
        candidate.consumed_keys = self.wm.consumed_keys.clone();
        candidate.remove_window_in(key, output, area);
        let mut target = self.pending_scene_target_with_wm(candidate);
        if target.removals.len() < MAX_LAYERS {
            target.removals.insert(key);
        }
        if let Err(err) = self.apply_scene_target(target, had_pending, "wm removal", true) {
            if Self::wm_error_deferrable(&err) {
                self.set_last_error(format!("wm removal deferred: {err:?}"));
            } else {
                self.set_last_error(format!("wm removal rejected: {err:?}"));
            }
        }
    }

    /// Dispatch `xdg_toplevel.close` to a mapped window. The client remains
    /// authoritative over destruction/unmap; the window stays tracked until
    /// that event arrives.
    pub(super) fn wm_send_close(&mut self, key: SurfaceKey) -> bool {
        let Some(surface) = self.surfaces.get(&key) else {
            return false;
        };
        let id = surface.id();
        let Some(record) = self.xdg_records.get(&id) else {
            return false;
        };
        let Some(toplevel) = record.toplevel.clone() else {
            return false;
        };
        toplevel.close();
        true
    }

    /// Shared native command dispatch for physical shortcuts and configured
    /// Lua adapter native actions. Implicit targets resolve at dispatch time.
    pub(super) fn wm_handle_command(&mut self, command: WmCommand) {
        if !self.config.wm_enabled {
            return;
        }
        if self.core.lock_active {
            return;
        }
        self.wm_commands = self.wm_commands.saturating_add(1);
        let had_pending = self.pending_target.is_some();
        let mut candidate = self
            .pending_target
            .as_ref()
            .map(|pending| pending.wm.clone())
            .unwrap_or_else(|| self.wm.clone());
        let (output, area) = self.wm_geometry();
        let tag_target = match &command {
            WmCommand::TagWindow { window, .. } => Some(*window),
            _ => None,
        };
        match candidate.apply_command_in(command, output, area) {
            CommandOutcome::Close(key) => {
                if self.wm_send_close(key) {
                    self.bump_state_generation();
                }
            }
            CommandOutcome::Unchanged => {
                if had_pending {
                    if let Err(err) = self.wm_try_apply(candidate, had_pending) {
                        self.set_last_error(format!("wm transaction deferred: {err:?}"));
                    }
                }
            }
            CommandOutcome::Changed => match self.wm_try_apply(candidate, had_pending) {
                Ok(()) => {
                    if let Some(target) = tag_target {
                        if self.pending_target.is_none() {
                            let key = match target {
                                Some(key) => Some(key),
                                None => self.wm.focused(),
                            };
                            if let Some(key) = key {
                                self.request_window_policy_eval_with(key, false, false, false);
                            }
                        }
                    }
                }
                Err(err) => {
                    self.set_last_error(format!("wm transaction deferred: {err:?}"));
                }
            },
        }
        self.enforce_popup_grab_focus();
    }

    fn pointer_binding_action(&self, button: u32) -> Option<BindingAction> {
        if !self.wm_input_ready()
            || !self.adapter.bindings.installed
            || self.input.focus_grab_active()
            || self.hierarchy.topmost_grabbing_popup().is_some()
        {
            return None;
        }
        let keycode = match button {
            272 => KEYCODE_MOUSE_LEFT,
            273 => KEYCODE_MOUSE_RIGHT,
            _ => return None,
        };
        let depressed = self
            .keymap
            .canonical_modifiers(self.input.modifiers.depressed);
        let (action, options) = self.adapter.match_pointer_binding(keycode, depressed)?;
        if options & BINDING_OPTION_MOUSE == 0 {
            return None;
        }
        matches!(
            action,
            BindingAction::WindowDrag | BindingAction::WindowResize
        )
        .then_some(action)
    }

    fn pointer_hit_window(
        &self,
        px: i32,
        py: i32,
        border_path: bool,
    ) -> Option<(SurfaceKey, TileRect, bool)> {
        if let Some(target) = self.input.pointer_focus {
            let root = self.hierarchy.root_of(target).unwrap_or(target);
            if !self.wm.contains(root) || !self.wm.is_visible(root) {
                return None;
            }
            if border_path
                && self.hierarchy.is_child(target)
                && !self.hierarchy.is_subsurface(target)
            {
                return None;
            }
        }
        let config = self.wm.config;
        let grab = if config.resize_on_border {
            config
                .border_size
                .saturating_add(config.extend_border_grab_area)
        } else {
            0
        };
        let (output, area) = self.wm_geometry();
        for key in self.wm.displayed_windows().into_iter().rev() {
            if !self.wm.contains(key) || !self.wm.is_visible(key) {
                continue;
            }
            let floating = self.wm.is_floating(key) && !self.wm.is_fullscreen(key);
            let Some(outer) = self.wm.outer_rect_for(key, output, area) else {
                continue;
            };
            let hit = if (border_path || floating) && grab > 0 {
                expand_tile_rect(outer, grab as i32)
            } else {
                outer
            };
            if hit.contains(px, py) {
                return Some((key, outer, floating));
            }
        }
        None
    }

    fn focus_pointer_interaction_window(&mut self, key: SurfaceKey) {
        if self.wm.focused() != Some(key) {
            self.wm_handle_command(WmCommand::FocusWindow(key));
        }
        if self.wm.is_floating(key) && !self.wm.is_fullscreen(key) {
            self.wm_handle_command(WmCommand::AlterZorder {
                window: Some(key),
                top: true,
            });
        }
    }

    fn pointer_resize_edges(outer: TileRect, px: i32, py: i32, outside_only: bool) -> u8 {
        let (px, py) = (i64::from(px), i64::from(py));
        let (x0, y0) = (i64::from(outer.x), i64::from(outer.y));
        let (x1, y1) = (x0 + i64::from(outer.width), y0 + i64::from(outer.height));
        let (left, right, top, bottom) = if outside_only {
            (px < x0, px >= x1, py < y0, py >= y1)
        } else {
            let left = 2 * (px - x0) < i64::from(outer.width);
            let top = 2 * (py - y0) < i64::from(outer.height);
            (left, !left, top, !top)
        };
        let mut edges = 0u8;
        if left {
            edges |= POINTER_EDGE_LEFT;
        }
        if right {
            edges |= POINTER_EDGE_RIGHT;
        }
        if top {
            edges |= POINTER_EDGE_TOP;
        }
        if bottom {
            edges |= POINTER_EDGE_BOTTOM;
        }
        edges
    }

    /// Latch tiled resize to one dominant axis (horizontal on ties) before
    /// applying split deltas; border grabs only offer actually grabbed edges.
    fn latch_tiled_resize_axis(edges: &mut u8, dx: i64, dy: i64) {
        let horizontal = *edges & (POINTER_EDGE_LEFT | POINTER_EDGE_RIGHT) != 0;
        let vertical = *edges & (POINTER_EDGE_TOP | POINTER_EDGE_BOTTOM) != 0;
        if horizontal && vertical {
            if dx.unsigned_abs() >= dy.unsigned_abs() {
                *edges &= POINTER_EDGE_LEFT | POINTER_EDGE_RIGHT;
            } else {
                *edges &= POINTER_EDGE_TOP | POINTER_EDGE_BOTTOM;
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn start_pointer_interaction(
        &mut self,
        key: SurfaceKey,
        outer: TileRect,
        geometry: TileRect,
        resize: bool,
        button: u32,
        px: i32,
        py: i32,
        tiled: bool,
    ) -> bool {
        match self.input.press_button(button) {
            Ok(InputResult::Applied | InputResult::NoFocus) => {}
            _ => return false,
        }
        self.input.pointer_interaction = Some(PointerInteraction {
            surface: key,
            tiled,
            resize,
            edges: if resize {
                Self::pointer_resize_edges(outer, px, py, tiled && !outer.contains(px, py))
            } else {
                0
            },
            button,
            start_pointer_x: px,
            start_pointer_y: py,
            start_x: geometry.x,
            start_y: geometry.y,
            start_width: geometry.width,
            start_height: geometry.height,
            threshold_reached: self.wm.config.drag_threshold == 0,
        });
        self.input.mark_consumed_pointer_button(button);
        self.bump_state_generation();
        true
    }

    /// Physical pointer-button press interception for configured pointer-button
    /// bindings (`window.drag`/`window.resize { mouse = true }`) and pinned
    /// `general:resize_on_border` border grabs. Returns true when the press
    /// (and its paired release) is consumed instead of delivered to a client.
    pub(super) fn pointer_wm_button_press(&mut self, button: u32) -> bool {
        if !self.wm_input_ready()
            || self.input.focus_grab_active()
            || self.hierarchy.topmost_grabbing_popup().is_some()
        {
            return false;
        }
        let (px, py) = self.input.pointer_position();
        if let Some(action) = self.pointer_binding_action(button) {
            let Some((key, _, floating)) = self.pointer_hit_window(px, py, false) else {
                return false;
            };
            self.focus_pointer_interaction_window(key);
            let resize = matches!(action, BindingAction::WindowResize);
            let (output, area) = self.wm_geometry();
            if floating {
                let Some(outer) = self.wm.floating_outer_rect_for(key, output, area) else {
                    return false;
                };
                let Some(content) = self.wm.rect_for(key, output, area) else {
                    return false;
                };
                return self
                    .start_pointer_interaction(key, outer, content, resize, button, px, py, false);
            }
            if !self.wm.is_fullscreen(key) {
                let Some(outer) = self.wm.outer_rect_for(key, output, area) else {
                    return false;
                };
                return self
                    .start_pointer_interaction(key, outer, outer, resize, button, px, py, true);
            }
            // Fullscreen/maximized targets keep the bounded refusal: focus is
            // applied, geometry is unchanged and the chord pair is consumed.
            match self.input.press_button(button) {
                Ok(InputResult::Applied | InputResult::NoFocus) => {
                    self.input.mark_consumed_pointer_button(button);
                    self.bump_state_generation();
                    true
                }
                _ => false,
            }
        } else {
            let config = self.wm.config;
            if !config.resize_on_border || self.input.keyboard_focus_is_layer() {
                return false;
            }
            let grab = config
                .border_size
                .saturating_add(config.extend_border_grab_area);
            if grab == 0 {
                return false;
            }
            let Some((key, outer, floating)) = self.pointer_hit_window(px, py, true) else {
                return false;
            };
            if outer.contains(px, py) || self.wm.is_fullscreen(key) {
                return false;
            }
            self.focus_pointer_interaction_window(key);
            let geometry = if floating {
                let (output, area) = self.wm_geometry();
                let Some(content) = self.wm.rect_for(key, output, area) else {
                    return false;
                };
                content
            } else {
                outer
            };
            self.start_pointer_interaction(key, outer, geometry, true, button, px, py, !floating)
        }
    }

    pub(super) fn pointer_interaction_end_button(&mut self, button: u32) -> bool {
        let Some(state) = self.input.pointer_interaction else {
            return false;
        };
        if state.button != button {
            return false;
        }
        self.input.pointer_interaction.take();
        if state.tiled && !state.resize && state.threshold_reached && self.wm_input_ready() {
            let (px, py) = self.input.pointer_position();
            if let Some((target, _, _)) = self.pointer_hit_window(px, py, false) {
                self.wm_handle_command(WmCommand::DropWindow {
                    window: state.surface,
                    target,
                    x: px,
                    y: py,
                });
            }
        }
        true
    }

    /// Apply bounded physical pointer motion to the active interactive move or
    /// resize with transactional WM geometry updates.
    pub(super) fn pointer_interaction_motion(&mut self, px: i32, py: i32) {
        let Some(mut state) = self.input.pointer_interaction else {
            return;
        };
        let mode_ok = if state.tiled {
            !self.wm.is_floating(state.surface) && !self.wm.is_fullscreen(state.surface)
        } else {
            self.wm.is_floating(state.surface) && !self.wm.is_fullscreen(state.surface)
        };
        if !self.wm_input_ready()
            || !self.wm.contains(state.surface)
            || !self.wm.is_visible(state.surface)
            || !mode_ok
        {
            self.input.pointer_interaction.take();
            return;
        }
        if !state.threshold_reached {
            let dx = i64::from(px) - i64::from(state.start_pointer_x);
            let dy = i64::from(py) - i64::from(state.start_pointer_y);
            let threshold = i64::from(self.wm.config.drag_threshold);
            if dx.saturating_mul(dx).saturating_add(dy.saturating_mul(dy))
                <= threshold.saturating_mul(threshold)
            {
                return;
            }
            state.threshold_reached = true;
            state.start_pointer_x = px;
            state.start_pointer_y = py;
            if state.tiled && state.resize {
                Self::latch_tiled_resize_axis(&mut state.edges, dx, dy);
            }
            if let Some(current) = self.input.pointer_interaction.as_mut() {
                *current = state;
            }
        }
        if state.tiled {
            if state.resize {
                let max = i64::from(MAX_RESIZE_PIXELS);
                let dx = i64::from(px) - i64::from(state.start_pointer_x);
                let dy = i64::from(py) - i64::from(state.start_pointer_y);
                Self::latch_tiled_resize_axis(&mut state.edges, dx, dy);
                let x = if state.edges & (POINTER_EDGE_LEFT | POINTER_EDGE_RIGHT) != 0 {
                    dx.clamp(-max, max) as i32
                } else {
                    0
                };
                let y = if state.edges & (POINTER_EDGE_TOP | POINTER_EDGE_BOTTOM) != 0 {
                    dy.clamp(-max, max) as i32
                } else {
                    0
                };
                if x != 0 || y != 0 {
                    self.wm_handle_command(WmCommand::ResizeWindow {
                        window: state.surface,
                        x,
                        y,
                    });
                }
                if dx != 0 || dy != 0 {
                    state.start_pointer_x = px;
                    state.start_pointer_y = py;
                    if let Some(current) = self.input.pointer_interaction.as_mut() {
                        *current = state;
                    }
                }
            }
            return;
        }
        let area = self.usable_area_for(&self.layer_stack);
        if area.width == 0 || area.height == 0 {
            return;
        }
        let dx = i64::from(px) - i64::from(state.start_pointer_x);
        let dy = i64::from(py) - i64::from(state.start_pointer_y);
        if state.resize {
            let area_l = i64::from(area.x);
            let area_t = i64::from(area.y);
            let area_r = area_l + i64::from(area.width.min(MAX_FLOAT_DIMENSION));
            let area_b = area_t + i64::from(area.height.min(MAX_FLOAT_DIMENSION));
            let mut left = i64::from(state.start_x);
            let mut right = left.saturating_add(i64::from(state.start_width));
            let mut top = i64::from(state.start_y);
            let mut bottom = top.saturating_add(i64::from(state.start_height));
            if state.edges & POINTER_EDGE_RIGHT != 0 {
                right = right
                    .saturating_add(dx)
                    .clamp(left.saturating_add(1).min(area_r), area_r);
            } else if state.edges & POINTER_EDGE_LEFT != 0 {
                left = left
                    .saturating_add(dx)
                    .clamp(area_l, right.saturating_sub(1).max(area_l));
            }
            if state.edges & POINTER_EDGE_BOTTOM != 0 {
                bottom = bottom
                    .saturating_add(dy)
                    .clamp(top.saturating_add(1).min(area_b), area_b);
            } else if state.edges & POINTER_EDGE_TOP != 0 {
                top = top
                    .saturating_add(dy)
                    .clamp(area_t, bottom.saturating_sub(1).max(area_t));
            }
            let mut width =
                (right - left).clamp(1, i64::from(area.width.min(MAX_FLOAT_DIMENSION))) as u32;
            let mut height =
                (bottom - top).clamp(1, i64::from(area.height.min(MAX_FLOAT_DIMENSION))) as u32;
            if self.wm.window_keep_aspect_ratio(state.surface) {
                let start_content = (state.start_width.max(1), state.start_height.max(1));
                let base = self
                    .wm
                    .window_aspect_base(state.surface)
                    .unwrap_or(start_content);
                let desired = (width.max(1), height.max(1));
                let max_w = if state.edges & POINTER_EDGE_LEFT != 0 {
                    (right - area_l).max(1)
                } else {
                    (area_r - left).max(1)
                };
                let max_h = if state.edges & POINTER_EDGE_TOP != 0 {
                    (bottom - area_t).max(1)
                } else {
                    (area_b - top).max(1)
                };
                let max_content = (
                    u32::try_from(max_w)
                        .unwrap_or(MAX_FLOAT_DIMENSION)
                        .clamp(1, MAX_FLOAT_DIMENSION),
                    u32::try_from(max_h)
                        .unwrap_or(MAX_FLOAT_DIMENSION)
                        .clamp(1, MAX_FLOAT_DIMENSION),
                );
                let fit = fit_aspect_ratio(base, desired, max_content);
                width = fit.0.min(MAX_FLOAT_DIMENSION);
                height = fit.1.min(MAX_FLOAT_DIMENSION);
                if state.edges & POINTER_EDGE_LEFT != 0 {
                    left = right - i64::from(width);
                } else {
                    right = left + i64::from(width);
                }
                if state.edges & POINTER_EDGE_TOP != 0 {
                    top = bottom - i64::from(height);
                } else {
                    bottom = top + i64::from(height);
                }
                let _ = (right, bottom);
            }
            if left.abs() > i64::from(MAX_FLOAT_COORD) || top.abs() > i64::from(MAX_FLOAT_COORD) {
                return;
            }
            self.wm_handle_command(WmCommand::SetFloatGeometry {
                window: Some(state.surface),
                x: left as i32,
                y: top as i32,
                width,
                height,
            });
        } else {
            let mut x = i64::from(state.start_x).saturating_add(dx);
            let mut y = i64::from(state.start_y).saturating_add(dy);
            let max_x = i64::from(area.x) + i64::from(area.width) - i64::from(state.start_width);
            let max_y = i64::from(area.y) + i64::from(area.height) - i64::from(state.start_height);
            x = if max_x >= i64::from(area.x) {
                x.clamp(i64::from(area.x), max_x)
            } else {
                i64::from(area.x)
            };
            y = if max_y >= i64::from(area.y) {
                y.clamp(i64::from(area.y), max_y)
            } else {
                i64::from(area.y)
            };
            if x.abs() > i64::from(MAX_FLOAT_COORD) || y.abs() > i64::from(MAX_FLOAT_COORD) {
                return;
            }
            self.wm_handle_command(WmCommand::SetFloatPosition {
                window: Some(state.surface),
                x: x as i32,
                y: y as i32,
            });
        }
    }

    /// Bounded rule-change re-evaluation: refresh existing windows through the
    /// same one-window policy request/fallback path (at most the existing
    /// `MAX_PENDING_EVALS` in flight). Runtime named-rule updates use full
    /// evaluation; hot reload re-evaluates only the D234 closed properties to
    /// preserve the existing D201/§129 reload contract.
    pub(super) fn request_window_policy_eval_all(&mut self, props_only: bool) {
        if !self.wm_unlocked() || !self.adapter.connection.is_some() {
            return;
        }
        for key in self.wm.window_keys() {
            if self.pending_evals.iter().any(|pending| pending.key == key) {
                continue;
            }
            if self.pending_evals.len() >= MAX_PENDING_EVALS {
                self.adapter
                    .note_policy_fallback(adapter_ipc::PolicyFallback::Full);
                break;
            }
            self.request_window_policy_eval_with(key, false, props_only, true);
        }
    }

    /// Actual logical window dimensions from the authoritative layout rect
    /// (inner content dimensions, excluding the compositor border ring; the
    /// committed/configured client size). Returns None when the window or its
    /// rect is not known yet, never an invented value.
    fn window_policy_dims(&self, key: SurfaceKey) -> Option<(u32, u32)> {
        if !self.wm.contains(key) {
            return None;
        }
        let (output, area) = self.wm_geometry();
        let rect = self.wm.rect_for(key, output, area)?;
        (rect.width > 0 && rect.height > 0).then_some((rect.width, rect.height))
    }

    fn request_window_policy_eval_with(
        &mut self,
        key: SurfaceKey,
        placement: bool,
        props_only: bool,
        allow_empty_rules: bool,
    ) {
        let rules_ready =
            self.adapter.rules_active() || (allow_empty_rules && self.adapter.connection.is_some());
        if !self.wm_unlocked() || !rules_ready || !self.wm.contains(key) {
            if placement {
                bump(&mut self.adapter.policy_unsupported, 1);
            }
            return;
        }
        if self.pending_evals.len() >= MAX_PENDING_EVALS {
            self.adapter
                .note_policy_fallback(adapter_ipc::PolicyFallback::Full);
            if placement {
                bump(&mut self.adapter.policy_unsupported, 1);
            }
            return;
        }
        let window = self.window_policy_dims(key);
        if placement && window.is_none() {
            // The deferred rule needed real dimensions and they never arrived:
            // stay explicit instead of silently dropping or guessing.
            bump(&mut self.adapter.policy_unsupported, 1);
            return;
        }
        let token = self.next_policy_token.max(1);
        self.next_policy_token = token.saturating_add(1).max(1);
        let generation = self.adapter.bindings.generation;
        let workspace_index = self.wm.workspace_of(key);
        let workspace = (workspace_index.unwrap_or(0) + 1) as u32;
        let (class, title) = {
            let (class, title) = self.window_labels(key);
            (class.to_string(), title.to_string())
        };
        let tags: Vec<String> = self
            .wm
            .window_tags(key)
            .iter()
            .filter(|tag| !tag.ends_with('*'))
            .cloned()
            .collect();
        let (monitor_w, monitor_h) = (self.config.output_width, self.config.output_height);
        if self.adapter.queue_policy_eval_request(
            token, generation, workspace, &class, &title, &tags, monitor_w, monitor_h, window,
        ) {
            self.pending_evals
                .retain_compact(|pending| pending.key != key);
            self.pending_evals.push(PendingEval {
                key,
                token,
                generation,
                deadline: Instant::now() + Duration::from_millis(adapter_ipc::POLICY_DEADLINE_MS),
                workspace: workspace_index,
                placement,
                props_only,
            });
            bump(&mut self.adapter.policy_eval_requests, 1);
        } else {
            self.adapter
                .note_policy_fallback(adapter_ipc::PolicyFallback::QueueFull);
            if placement {
                bump(&mut self.adapter.policy_unsupported, 1);
            }
        }
    }

    /// Dismiss an active popup grab when its root toplevel is no longer visible
    /// or focused in the WM (workspace switch, focus change, hidden parent).
    pub(super) fn enforce_popup_grab_focus(&mut self) {
        if !self.config.wm_enabled {
            return;
        }
        if let Some(popup) = self.hierarchy.topmost_grabbing_popup() {
            let root = self.hierarchy.root_of(popup);
            let dismiss = match root {
                Some(root) if self.hierarchy.is_toplevel(root) => {
                    !(self.wm.is_visible(root) && self.wm.focused() == Some(root))
                }
                Some(_) => false,
                None => true,
            };
            if dismiss {
                self.dismiss_grabbing_popups();
                self.bump_state_generation();
            }
        }
    }

    fn apply_layer_tile(layer: &mut Layer, tile: Option<TileRect>) -> bool {
        let Some(tile) = tile.filter(|tile| !tile.is_empty()) else {
            layer.tile_width = layer.width.max(1);
            layer.tile_height = layer.height.max(1);
            return false;
        };
        layer.x = tile.x;
        layer.y = tile.y;
        layer.tile_width = tile.width;
        layer.tile_height = tile.height;
        true
    }

    /// Retain one ordinary client commit while the session is locked in WM
    /// mode. Existing-window content updates avoid cloning WM state or running
    /// input/configures; a new hidden window maps atomically and syncs input.
    pub(super) fn wm_commit_locked_toplevel(
        &mut self,
        key: SurfaceKey,
        mut layer: Layer,
        callbacks: Vec<wl_callback::WlCallback>,
        pending: &mut Vec<presentation::FeedbackRecord>,
    ) {
        let was_new = !self.wm.contains(key);
        let (output, area) = self.wm_geometry();
        let mut candidate = was_new.then(|| self.wm.clone());
        let policy = if was_new {
            self.wm_launch_policy(key.connection, true)
        } else {
            WindowPolicy::default()
        };
        if let Some(candidate) = candidate.as_mut() {
            if !candidate.map_window_with_policy_in(key, output, area, &policy) {
                self.note_commit_rejected(&StateError::LayerLimit);
                self.set_last_error("commit rejected: LayerLimit");
                self.complete_callbacks_now(callbacks);
                self.release_snapshot(layer.snapshot);
                return;
            }
            self.wm_apply_pending_mode(key, candidate, output, area);
        }
        let wm_ref = candidate.as_ref().unwrap_or(&self.wm);
        Self::apply_layer_tile(&mut layer, wm_ref.rect_for(key, output, area));
        self.apply_viewport_layer(&mut layer);
        let (layer_w, layer_h) = (layer.width, layer.height);
        match self.core.reduce(Event::RetainCommit { layer }) {
            Ok(effects) => {
                self.mark_hierarchy_node_mapped(key, layer_w, layer_h);
                if let Some(candidate) = candidate {
                    self.wm = candidate;
                    self.record_window_map(key);
                }
                self.hidden_commits = self.hidden_commits.saturating_add(1);
                self.bump_state_generation();
                self.apply_effects(effects, 0);
                self.complete_callbacks_now(callbacks);
                if was_new {
                    self.wm_sync_input();
                }
            }
            Err(err) => {
                self.reject_commit(&err, callbacks, layer.snapshot, pending);
            }
        }
    }

    /// Apply one mapped xdg_toplevel buffer commit in WM mode. Existing-window
    /// content-only commits take the clone-free path: no WM clone, layout
    /// recomputation (the cached layout is already authoritative), input sync
    /// or configure sync runs because membership/order/geometry/focus did not
    /// change. New windows still run one atomic map/layout transaction and sync
    /// input/configures after admission.
    pub(super) fn wm_commit_toplevel(
        &mut self,
        key: SurfaceKey,
        connection: ConnectionId,
        layer: Layer,
        callbacks: Vec<wl_callback::WlCallback>,
        pending: &mut Vec<presentation::FeedbackRecord>,
    ) {
        if self.pending_target.is_some() {
            let _ = self.wm_retry_pending();
        }
        if self.pending_target.is_some() {
            self.note_commit_rejected(&StateError::InFlightFull);
            self.set_last_error("commit rejected: wm transaction pending under backpressure");
            self.complete_callbacks_now(callbacks);
            self.release_snapshot(layer.snapshot);
            return;
        }
        let was_new = !self.wm.contains(key);
        if self.pending_maps.iter().any(|entry| entry.key == key) {
            self.wm_coalesce_pending_map(
                key,
                connection,
                layer,
                callbacks,
                std::mem::take(pending),
                false,
            );
            return;
        }
        if was_new && self.wm_unlocked() && self.adapter.rules_active() {
            match self.wm_stage_pending_map(
                key,
                connection,
                layer,
                callbacks,
                std::mem::take(pending),
                false,
            ) {
                Ok(()) => return,
                Err(parts) => {
                    let (layer, callbacks, feedback) = *parts;
                    *pending = feedback;
                    self.wm_apply_direct_map(key, connection, layer, callbacks, pending);
                    return;
                }
            }
        }
        self.wm_apply_direct_map(key, connection, layer, callbacks, pending);
    }

    /// Stage one first-commit map pending the adapter policy reply; on failure
    /// the layer/callbacks/feedback are returned unchanged and no placement is
    /// consumed. The launch placement is taken only after capacity and queue
    /// admission succeed.
    fn wm_stage_pending_map(
        &mut self,
        key: SurfaceKey,
        connection: ConnectionId,
        layer: Layer,
        callbacks: Vec<wl_callback::WlCallback>,
        feedback: Vec<presentation::FeedbackRecord>,
        hierarchy: bool,
    ) -> Result<(), Box<StagedMapParts>> {
        if self.pending_maps.len() >= MAX_PENDING_MAPS {
            self.adapter
                .note_policy_fallback(adapter_ipc::PolicyFallback::Full);
            return Err(Box::new((layer, callbacks, feedback)));
        }
        let Some((token, generation)) = self.wm_queue_policy_request(key) else {
            return Err(Box::new((layer, callbacks, feedback)));
        };
        let launch = self.wm_take_launch_placement(connection);
        self.pending_maps.push(PendingMap {
            key,
            connection,
            layer,
            callbacks,
            feedback,
            token,
            generation,
            deadline: Instant::now() + Duration::from_millis(adapter_ipc::POLICY_DEADLINE_MS),
            hierarchy,
            launch,
        });
        bump(&mut self.adapter.policy_requests, 1);
        self.bump_state_generation();
        Ok(())
    }

    /// Apply one non-staged toplevel commit, consuming a pending launch
    /// placement exactly once for a new toplevel window.
    fn wm_apply_direct_map(
        &mut self,
        key: SurfaceKey,
        connection: ConnectionId,
        layer: Layer,
        callbacks: Vec<wl_callback::WlCallback>,
        pending: &mut Vec<presentation::FeedbackRecord>,
    ) {
        let policy = if self.wm.contains(key) {
            WindowPolicy::default()
        } else {
            self.wm_launch_policy(connection, false)
        };
        self.wm_apply_commit_with_policy(key, connection, layer, callbacks, Some(&policy), pending);
    }

    /// Stage one single-toplevel hierarchy first-commit map under the same
    /// bounded policy query. Returns callbacks on the non-staged path so the
    /// caller can continue the normal hierarchy transaction unchanged.
    pub(super) fn wm_try_stage_hierarchy_policy(
        &mut self,
        key: SurfaceKey,
        connection: ConnectionId,
        layer: Layer,
        callbacks: Vec<wl_callback::WlCallback>,
        geometry_changed: bool,
        pending: &mut Vec<presentation::FeedbackRecord>,
    ) -> Result<(), Vec<wl_callback::WlCallback>> {
        if self.pending_maps.iter().any(|entry| entry.key == key) {
            self.wm_coalesce_pending_map(
                key,
                connection,
                layer,
                callbacks,
                std::mem::take(pending),
                true,
            );
            if geometry_changed {
                self.bump_layout_generation();
            }
            return Ok(());
        }
        if !(self.wm_unlocked() && self.adapter.rules_active()) {
            return Err(callbacks);
        }
        match self.wm_stage_pending_map(
            key,
            connection,
            layer,
            callbacks,
            std::mem::take(pending),
            true,
        ) {
            Ok(()) => {}
            Err(parts) => {
                let (_layer, callbacks, feedback) = *parts;
                *pending = feedback;
                return Err(callbacks);
            }
        }
        if geometry_changed {
            self.bump_layout_generation();
        }
        Ok(())
    }

    fn wm_queue_policy_request(&mut self, key: SurfaceKey) -> Option<(u64, u64)> {
        let token = self.next_policy_token.max(1);
        self.next_policy_token = token.saturating_add(1).max(1);
        let generation = self.adapter.bindings.generation;
        let workspace = (self.wm.effective_workspace() + 1) as u32;
        let (class, title) = {
            let (class, title) = self.window_labels(key);
            (class.to_string(), title.to_string())
        };
        let (monitor_w, monitor_h) = (self.config.output_width, self.config.output_height);
        if self.adapter.queue_policy_request(
            token, generation, workspace, &class, &title, monitor_w, monitor_h,
        ) {
            return Some((token, generation));
        }
        self.adapter
            .note_policy_fallback(adapter_ipc::PolicyFallback::QueueFull);
        None
    }

    fn wm_coalesce_pending_map(
        &mut self,
        key: SurfaceKey,
        connection: ConnectionId,
        layer: Layer,
        callbacks: Vec<wl_callback::WlCallback>,
        feedback: Vec<presentation::FeedbackRecord>,
        hierarchy: bool,
    ) {
        let Some(index) = self
            .pending_maps
            .iter()
            .position(|pending| pending.key == key)
        else {
            return;
        };
        let (token, generation, deadline, launch) = {
            let pending = &self.pending_maps[index];
            (
                pending.token,
                pending.generation,
                pending.deadline,
                pending.launch.clone(),
            )
        };
        let old = std::mem::replace(
            &mut self.pending_maps[index],
            PendingMap {
                key,
                connection,
                layer,
                callbacks,
                feedback,
                token,
                generation,
                deadline,
                hierarchy,
                launch,
            },
        );
        self.complete_callbacks_now(old.callbacks);
        self.presentation_discard_all(old.feedback);
        self.release_snapshot(old.layer.snapshot);
        bump(&mut self.adapter.policy_coalesced, 1);
        self.bump_state_generation();
    }

    fn wm_finish_pending_map(&mut self, pending: PendingMap, policy: Option<&WindowPolicy>) {
        let hierarchy = pending.hierarchy;
        let mut feedback = pending.feedback;
        let base = policy.cloned().unwrap_or_default();
        let effective = match pending.launch {
            Some(launch) => launch.overlay(base),
            None => base,
        };
        self.wm_apply_commit_with_policy(
            pending.key,
            pending.connection,
            pending.layer,
            pending.callbacks,
            Some(&effective),
            &mut feedback,
        );
        self.presentation_discard_all(std::mem::take(&mut feedback));
        if hierarchy {
            self.sync_layer_input();
            self.sync_hierarchy_pointer_input();
            self.send_deferred_popup_configures();
            self.reconstrain_reactive_popups();
        }
    }

    /// Commit one already-authorized new/updated toplevel layer using the
    /// optional validated pre-map placement policy.
    fn wm_apply_commit_with_policy(
        &mut self,
        key: SurfaceKey,
        connection: ConnectionId,
        mut layer: Layer,
        callbacks: Vec<wl_callback::WlCallback>,
        policy: Option<&WindowPolicy>,
        pending: &mut Vec<presentation::FeedbackRecord>,
    ) {
        let was_new = !self.wm.contains(key);
        let (output, area) = self.wm_geometry();
        let mut candidate = was_new.then(|| self.wm.clone());
        let default_policy = WindowPolicy::default();
        let policy = policy.unwrap_or(&default_policy);
        if let Some(candidate) = candidate.as_mut() {
            if !candidate.map_window_with_policy_in(key, output, area, policy) {
                self.note_commit_rejected(&StateError::LayerLimit);
                self.set_last_error("commit rejected: LayerLimit");
                self.complete_callbacks_now(callbacks);
                self.release_snapshot(layer.snapshot);
                return;
            }
            self.wm_apply_pending_mode(key, candidate, output, area);
            if policy.fullscreen != FullscreenMode::None {
                let _ = candidate.apply_command_in(
                    WmCommand::SetFullscreenMode {
                        window: Some(key),
                        mode: policy.fullscreen,
                    },
                    output,
                    area,
                );
            }
        }
        let wm_ref = candidate.as_ref().unwrap_or(&self.wm);
        let placed = Self::apply_layer_tile(&mut layer, wm_ref.rect_for(key, output, area));
        let visible = wm_ref.is_visible(key) && placed;
        let desired =
            self.visible_layers_for(wm_ref, &self.layer_stack, &[layer], &BTreeSet::new());
        let (layer_w, layer_h) = (layer.width, layer.height);
        let before_generation = self.core.scene_generation;
        let before_coalesced = self.core.scene_coalesced;
        let result = self.core.reduce(Event::WmTransaction {
            commits: vec![layer],
            remove: Vec::new(),
            visible: desired,
            callback_pending: visible,
        });
        match result {
            Ok(effects) => {
                self.mark_hierarchy_node_mapped(key, layer_w, layer_h);
                if let Some(candidate) = candidate {
                    self.wm = candidate;
                    self.record_window_map(key);
                }
                self.pending_target = None;
                self.wm_tx_accepted = self.wm_tx_accepted.saturating_add(1);
                if !visible {
                    self.hidden_commits = self.hidden_commits.saturating_add(1);
                }
                // Hidden-workspace commits retain their snapshot but are not
                // presented; permit client progress without blocking.
                self.track_commit(&effects, connection, callbacks, pending);
                self.wm_note_scene_accepted(before_generation, before_coalesced, true);
                self.apply_effects(effects, 0);
                if was_new {
                    self.wm_sync_input();
                    self.wm_sync_configures();
                } else {
                    self.refresh_toplevel_input_region(key);
                }
            }
            Err(err) => {
                self.reject_commit(&err, callbacks, layer.snapshot, pending);
            }
        }
    }

    pub(super) fn apply_policy_reply(&mut self, reply: adapter_ipc::PolicyReply) {
        if let Some(index) = self
            .pending_maps
            .iter()
            .position(|pending| pending.token == reply.token)
        {
            let generation_matches = reply.generation == self.pending_maps[index].generation
                && reply.generation == self.adapter.bindings.generation;
            let unlocked = !self.session_locked();
            if !generation_matches || !unlocked || !self.adapter.connection.is_some() {
                bump(&mut self.adapter.policy_stale, 1);
                let pending = self.pending_maps.remove(index);
                self.adapter
                    .note_policy_fallback(adapter_ipc::PolicyFallback::Stale);
                self.wm_finish_pending_map(pending, None);
                return;
            }
            let pending = self.pending_maps.remove(index);
            let key = pending.key;
            let deferred = reply.deferred;
            bump(&mut self.adapter.policy_ok, 1);
            bump(
                &mut self.adapter.policy_unsupported,
                u64::from(reply.unsupported),
            );
            self.bump_state_generation();
            self.wm_finish_pending_map(pending, Some(&reply.policy));
            if deferred {
                if self.wm.contains(key) {
                    // One bounded deferred post-map re-evaluation with the real
                    // window dimensions; never a guessed placement.
                    self.request_window_policy_eval_with(key, true, false, false);
                } else {
                    bump(&mut self.adapter.policy_unsupported, 1);
                }
            }
            return;
        }
        let Some(index) = self
            .pending_evals
            .iter()
            .position(|pending| pending.token == reply.token)
        else {
            bump(&mut self.adapter.policy_stale, 1);
            return;
        };
        let generation_matches = reply.generation == self.pending_evals[index].generation
            && reply.generation == self.adapter.bindings.generation;
        let unlocked = !self.session_locked();
        let pending = self.pending_evals.remove(index);
        if !generation_matches
            || !unlocked
            || !self.adapter.connection.is_some()
            || !self.wm.contains(pending.key)
        {
            if pending.placement {
                bump(&mut self.adapter.policy_unsupported, 1);
            }
            bump(&mut self.adapter.policy_stale, 1);
            self.adapter
                .note_policy_fallback(adapter_ipc::PolicyFallback::Stale);
            return;
        }
        bump(&mut self.adapter.policy_eval_ok, 1);
        bump(
            &mut self.adapter.policy_unsupported,
            u64::from(reply.unsupported),
        );
        let placement_ok = pending.placement
            && !reply.deferred
            && pending.workspace == self.wm.workspace_of(pending.key);
        if pending.placement && !placement_ok {
            // The deferred rule could not resolve or the window moved away:
            // keep the outcome explicit rather than applying elsewhere.
            bump(&mut self.adapter.policy_unsupported, 1);
        }
        let had_pending = self.pending_target.is_some();
        let current_dims = self.window_policy_dims(pending.key);
        let mut candidate = self
            .pending_target
            .as_ref()
            .map(|pending_target| pending_target.wm.clone())
            .unwrap_or_else(|| self.wm.clone());
        candidate.consumed_keys = self.wm.consumed_keys.clone();
        let mut changed = if pending.props_only {
            candidate.apply_window_rule_props_eval(pending.key, &reply.policy, current_dims)
        } else {
            candidate.apply_window_rule_policy_eval(pending.key, &reply.policy, current_dims)
        };
        if placement_ok {
            changed |= candidate.apply_window_rule_placement(pending.key, &reply.policy);
        }
        if changed {
            if let Err(err) = self.wm_try_apply(candidate, had_pending) {
                self.set_last_error(format!("wm rule eval deferred: {err:?}"));
            }
        }
    }

    fn drop_pending_evals(&mut self, fallback: adapter_ipc::PolicyFallback) {
        for pending in std::mem::take(&mut self.pending_evals) {
            self.adapter.note_policy_fallback(fallback);
            if pending.placement {
                bump(&mut self.adapter.policy_unsupported, 1);
            }
        }
    }

    pub(super) fn fallback_pending_policy_token(
        &mut self,
        token: u64,
        fallback: adapter_ipc::PolicyFallback,
    ) {
        if let Some(index) = self
            .pending_maps
            .iter()
            .position(|pending| pending.token == token)
        {
            let pending = self.pending_maps.remove(index);
            self.adapter.note_policy_fallback(fallback);
            self.wm_finish_pending_map(pending, None);
            return;
        }
        if let Some(index) = self
            .pending_evals
            .iter()
            .position(|pending| pending.token == token)
        {
            let pending = self.pending_evals.remove(index);
            self.adapter.note_policy_fallback(fallback);
            if pending.placement {
                bump(&mut self.adapter.policy_unsupported, 1);
            }
        }
    }

    pub(super) fn fallback_all_pending_maps(&mut self, fallback: adapter_ipc::PolicyFallback) {
        self.drop_pending_evals(fallback);
        if self.pending_maps.is_empty() {
            return;
        }
        let pending = std::mem::take(&mut self.pending_maps);
        for pending in pending {
            self.adapter.note_policy_fallback(fallback);
            self.wm_finish_pending_map(pending, None);
        }
    }

    pub(super) fn expire_pending_maps(&mut self, now: Instant) {
        while let Some(index) = self
            .pending_maps
            .iter()
            .position(|pending| now >= pending.deadline)
        {
            let pending = self.pending_maps.remove(index);
            self.adapter
                .note_policy_fallback(adapter_ipc::PolicyFallback::Timeout);
            self.wm_finish_pending_map(pending, None);
        }
        while let Some(index) = self
            .pending_evals
            .iter()
            .position(|pending| now >= pending.deadline)
        {
            let pending = self.pending_evals.remove(index);
            self.adapter
                .note_policy_fallback(adapter_ipc::PolicyFallback::Timeout);
            if pending.placement {
                bump(&mut self.adapter.policy_unsupported, 1);
            }
        }
    }

    pub(super) fn cancel_pending_maps_for_lock(&mut self) {
        self.drop_pending_evals(adapter_ipc::PolicyFallback::Locked);
        if self.pending_maps.is_empty() {
            return;
        }
        let pending = std::mem::take(&mut self.pending_maps);
        for pending in pending {
            self.adapter
                .note_policy_fallback(adapter_ipc::PolicyFallback::Locked);
            self.discard_pending_map(pending);
        }
    }

    pub(super) fn cancel_pending_map_for_key(&mut self, key: SurfaceKey) {
        if let Some(index) = self
            .pending_evals
            .iter()
            .position(|pending| pending.key == key)
        {
            let pending = self.pending_evals.remove(index);
            self.adapter
                .note_policy_fallback(adapter_ipc::PolicyFallback::Client);
            if pending.placement {
                bump(&mut self.adapter.policy_unsupported, 1);
            }
        }
        let Some(index) = self
            .pending_maps
            .iter()
            .position(|pending| pending.key == key)
        else {
            return;
        };
        let pending = self.pending_maps.remove(index);
        self.adapter
            .note_policy_fallback(adapter_ipc::PolicyFallback::Client);
        self.discard_pending_map(pending);
    }

    fn pending_fullscreen_mode(raw: u8) -> FullscreenMode {
        match raw {
            1 => FullscreenMode::Maximized,
            2 => FullscreenMode::Fullscreen,
            _ => FullscreenMode::None,
        }
    }

    fn wm_pending_mode(&self, key: SurfaceKey) -> FullscreenMode {
        self.surfaces
            .get(&key)
            .and_then(|surface| self.xdg_records.get(&surface.id()))
            .map_or(FullscreenMode::None, |record| {
                Self::pending_fullscreen_mode(record.pending_mode)
            })
    }

    fn wm_take_pending_mode(&mut self, key: SurfaceKey) -> FullscreenMode {
        let Some(id) = self.surfaces.get(&key).map(|surface| surface.id()) else {
            return FullscreenMode::None;
        };
        let Some(record) = self.xdg_records.get_mut(&id) else {
            return FullscreenMode::None;
        };
        let mode = Self::pending_fullscreen_mode(record.pending_mode);
        record.pending_mode = 0;
        mode
    }

    pub(super) fn wm_apply_pending_mode(
        &mut self,
        key: SurfaceKey,
        wm: &mut Wm,
        output: TileRect,
        area: TileRect,
    ) {
        let mode = self.wm_take_pending_mode(key);
        if mode != FullscreenMode::None {
            let _ = wm.apply_command_in(
                WmCommand::SetFullscreenMode {
                    window: Some(key),
                    mode,
                },
                output,
                area,
            );
        }
    }

    /// Effective pending-or-committed fullscreen mode for client requests,
    /// falling back to the bounded pre-map request for unmapped toplevels.
    fn wm_client_mode(&self, key: SurfaceKey) -> FullscreenMode {
        if let Some(pending) = self.pending_target.as_ref() {
            if pending.wm.contains(key) {
                return pending.wm.client_fullscreen_mode(key);
            }
        }
        if self.wm.contains(key) {
            return self.wm.client_fullscreen_mode(key);
        }
        self.wm_pending_mode(key)
    }

    fn wm_configure_serial(&self, key: SurfaceKey) -> Option<u32> {
        let id = self.surfaces.get(&key)?.id();
        Some(self.xdg_records.get(&id)?.serial)
    }

    /// Emit a configure reflecting authoritative state for one toplevel, or
    /// the bounded pre-map requested state before its first map.
    fn wm_configure_for_key(&mut self, key: SurfaceKey) -> bool {
        if self.wm.contains(key) {
            let (output, area) = self.wm_geometry();
            let (width, height, tiled) = self
                .wm_configure_target(&self.wm, key, output, area)
                .unwrap_or((0, 0, false));
            let fullscreen = self.wm.client_fullscreen_mode(key);
            return self.wm_send_configure(
                key,
                width,
                height,
                self.wm.focused() == Some(key),
                fullscreen,
                tiled,
            );
        }
        self.wm_send_configure(key, 0, 0, false, self.wm_pending_mode(key), false)
    }

    /// Apply a client-requested mode through the shared reducer when the
    /// pinned request changes the pair, then guarantee the xdg-shell configure
    /// response for repeated, policy-rejected, no-op, pre-map and locked
    /// requests without bypassing lock isolation.
    fn wm_client_set_mode(&mut self, key: SurfaceKey, mode: Option<FullscreenMode>) {
        let tracked = self.wm.contains(key)
            || self
                .pending_target
                .as_ref()
                .is_some_and(|pending| pending.wm.contains(key));
        let locked = self.core.lock_active;
        if !tracked {
            if let (Some(mode), true) = (mode, self.config.wm_enabled && !locked) {
                let id = self.surfaces.get(&key).map(|surface| surface.id());
                if let Some(record) = id.and_then(|id| self.xdg_records.get_mut(&id)) {
                    record.pending_mode = mode as u8;
                }
            }
            self.wm_configure_for_key(key);
            return;
        }
        let before = self.wm_configure_serial(key);
        if let (Some(mode), true) = (mode, self.config.wm_enabled && !locked) {
            self.wm_handle_command(WmCommand::SetFullscreenMode {
                window: Some(key),
                mode,
            });
        }
        if self.wm_configure_serial(key) == before {
            self.wm_configure_for_key(key);
        }
    }

    /// Client-requested `xdg_toplevel.set_fullscreen`/`unset_fullscreen` mapped
    /// onto the pinned synced pair: `set` always requests fullscreen on both
    /// axes, `unset` acts only when the client axis is fullscreen, and every
    /// request still receives an xdg-shell configure response.
    pub(super) fn wm_client_set_fullscreen(&mut self, key: SurfaceKey, fullscreen: bool) {
        let current = self.wm_client_mode(key);
        let mode = match (fullscreen, current) {
            (true, _) => Some(FullscreenMode::Fullscreen),
            (false, FullscreenMode::Fullscreen) => Some(FullscreenMode::None),
            _ => None,
        };
        self.wm_client_set_mode(key, mode);
    }

    /// Client-requested `xdg_toplevel.set_maximized`/`unset_maximized` mapped
    /// onto the shared reducer: maximize is ignored while fullscreen and
    /// unmaximize clears only an active maximized mode (pinned Hyprland
    /// `CWindow::requestClientFullscreen`); every request still receives a
    /// configure response.
    pub(super) fn wm_client_set_maximized(&mut self, key: SurfaceKey, maximized: bool) {
        let current = self.wm_client_mode(key);
        let mode = match (maximized, current) {
            (true, FullscreenMode::Fullscreen) => None,
            (true, _) => Some(FullscreenMode::Maximized),
            (false, FullscreenMode::Maximized) => Some(FullscreenMode::None),
            _ => None,
        };
        self.wm_client_set_mode(key, mode);
    }
}
