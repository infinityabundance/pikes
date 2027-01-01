//! Authorized target-bound input (second explicit agent primitive).
//!
//! Binds one atomic pointer/key action to an explicit stable `window_id`,
//! exact authority session id, optional layout/geometry generation and the
//! explicit trusted-controller `input` capability. Dispatch is owned by the
//! session authority (never the replaceable worker): targets are resolved from
//! authoritative window identity/placement, pointer actions map window-local
//! content coordinates through current placement and reject occlusion/layers/
//! popup grabs of other windows before mutating state, keyboard taps require
//! the target hierarchy to own effective keyboard focus, and lock phases reject
//! at this dispatch root. Responses distinguish protocol events actually
//! enqueued to the target client's resources from content commit/capture/
//! presentation, which this module never waits for or claims. The bounded
//! journal records only action kind, outcome and `window_id` (never raw
//! keycodes, coordinates, buttons, modifiers or text).

use super::capture::{capture_content_generation, controller_matches, CONTROLLER_CAP_INPUT};
use super::*;
use crate::core::control::{
    render_error_json, ControlErrorCode, InputAction, InputAxis, SchemaBuilder, CONTROL_PROTOCOL,
    CONTROL_PROTOCOL_VERSION, INPUT_SCHEMA,
};
use crate::core::input::{AXIS_HORIZONTAL, AXIS_VERTICAL, MAX_KEYS_DOWN, MAX_POINTER_COORD};
use crate::core::journal::{AgentInputOutcome, JournalEvent};

const INPUT_STATUS_DISPATCHED: &str = "dispatched";
const INPUT_STATUS_ACCEPTED: &str = "accepted";
const INPUT_STATUS_CONSUMED: &str = "consumed";

impl SessionState {
    pub(super) fn peer_is_input_controller(&self, pid: i32, uid: u32) -> bool {
        controller_matches(
            &self.config.trusted_controllers,
            CONTROLLER_CAP_INPUT,
            pid,
            uid,
        )
    }

    fn input_journal(
        &mut self,
        outcome: AgentInputOutcome,
        action: crate::core::control::InputActionKind,
        window_id: u64,
    ) {
        self.record_journal(JournalEvent::AgentInput {
            outcome,
            action,
            window_id,
        });
    }

    fn input_reject(
        &mut self,
        code: ControlErrorCode,
        action: &InputAction,
        window_id: u64,
        expected_layout_generation: Option<u64>,
    ) -> String {
        self.input_reject_hierarchy(
            code,
            action,
            window_id,
            expected_layout_generation,
            None,
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn input_reject_hierarchy(
        &mut self,
        code: ControlErrorCode,
        action: &InputAction,
        window_id: u64,
        expected_layout_generation: Option<u64>,
        expected_hierarchy_generation: Option<u64>,
        current_hierarchy_generation: Option<u64>,
    ) -> String {
        self.input_journal(AgentInputOutcome::Rejected, action.kind(), window_id);
        render_error_json(
            "input",
            code,
            &self.authority_session_id,
            self.state_generation,
            self.layout_generation,
            self.core.presented_seq,
            expected_layout_generation,
            expected_hierarchy_generation,
            current_hierarchy_generation,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn input_success(
        &mut self,
        window_id: u64,
        action: &InputAction,
        status: &str,
        dispatched_events: u64,
        content_generation: u64,
        geometry_generation: u64,
        hierarchy_generation: u64,
    ) -> String {
        let outcome = match status {
            INPUT_STATUS_DISPATCHED => AgentInputOutcome::Dispatched,
            INPUT_STATUS_CONSUMED => AgentInputOutcome::Consumed,
            _ => AgentInputOutcome::Accepted,
        };
        self.input_journal(outcome, action.kind(), window_id);
        let input_seq = self.next_input_seq.max(1);
        self.next_input_seq = input_seq.saturating_add(1);
        let mut b = SchemaBuilder::new(&INPUT_SCHEMA);
        b.bool("ok", true);
        b.label("protocol", CONTROL_PROTOCOL);
        b.u64("protocol_version", u64::from(CONTROL_PROTOCOL_VERSION));
        b.label("op", "input");
        b.label("authority_session_id", &self.authority_session_id);
        b.u64("authority_state_generation", self.state_generation);
        b.u64("layout_generation", self.layout_generation);
        b.u64("presentation_seq", self.core.presented_seq);
        b.u64("window_id", window_id);
        b.label("input_action", action.label());
        b.label("status", status);
        b.bool("dispatched", dispatched_events > 0);
        b.u64("dispatched_events", dispatched_events);
        b.u64("input_seq", input_seq);
        b.u64("content_generation", content_generation);
        b.u64("geometry_generation", geometry_generation);
        b.u64("hierarchy_generation", hierarchy_generation);
        b.label(
            "delivery",
            if dispatched_events > 0 {
                "dispatched"
            } else {
                "none"
            },
        );
        b.label("acceptance", "unconfirmed");
        if let InputAction::Text(input) = action {
            b.u64("text_chars", input.char_count() as u64);
        }
        match b.finish() {
            Ok(json) => json,
            Err(_) => render_error_json(
                "input",
                ControlErrorCode::InternalError,
                &self.authority_session_id,
                self.state_generation,
                self.layout_generation,
                self.core.presented_seq,
                None,
                None,
                None,
            ),
        }
    }

    fn input_status(dispatched_events: u64, consumed: bool) -> &'static str {
        if consumed {
            INPUT_STATUS_CONSUMED
        } else if dispatched_events > 0 {
            INPUT_STATUS_DISPATCHED
        } else {
            INPUT_STATUS_ACCEPTED
        }
    }

    fn agent_pointer_target_ok(
        &self,
        root: SurfaceKey,
        dx: i32,
        dy: i32,
    ) -> Result<(), ControlErrorCode> {
        if !self.connection_has_pointer(root.connection) {
            return Err(ControlErrorCode::NoTarget);
        }
        let Some(hit) = self.input.hit_test_at(dx, dy) else {
            return Err(ControlErrorCode::NoTarget);
        };
        if hit.connection != root.connection || self.hierarchy.root_of(hit) != Some(root) {
            return Err(ControlErrorCode::NoTarget);
        }
        Ok(())
    }

    fn agent_restore_pointer(&mut self, position: (i32, i32), connection: ConnectionId) {
        if self.input.pointer_position() != position {
            let _ = self.agent_pointer_move(position.0, position.1, connection);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn input_reject_restore_pointer(
        &mut self,
        previous: (i32, i32),
        connection: ConnectionId,
        code: ControlErrorCode,
        action: &InputAction,
        window_id: u64,
        expected_layout_generation: Option<u64>,
    ) -> String {
        self.agent_restore_pointer(previous, connection);
        self.input_reject(code, action, window_id, expected_layout_generation)
    }

    #[allow(clippy::too_many_arguments)]
    fn input_success_for_target(
        &mut self,
        window_id: u64,
        action: &InputAction,
        status: &str,
        count: u64,
        generations: (u64, u64, u64),
    ) -> String {
        self.input_success(
            window_id,
            action,
            status,
            count,
            generations.0,
            generations.1,
            generations.2,
        )
    }

    /// Synchronous authority dispatch for one closed `input` request. Returns
    /// the canonical response JSON (no trailing newline).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn input_dispatch(
        &mut self,
        window_id: u64,
        expected_layout_generation: Option<u64>,
        expected_hierarchy_generation: Option<u64>,
        expected_session_id: &str,
        action: InputAction,
        peer: Option<ControlPeer>,
    ) -> String {
        let action = &action;
        if !peer.is_some_and(|peer| peer.input) {
            return self.input_reject(
                ControlErrorCode::Unauthorized,
                action,
                window_id,
                expected_layout_generation,
            );
        }
        if expected_session_id != self.authority_session_id {
            return self.input_reject(
                ControlErrorCode::StaleSession,
                action,
                window_id,
                expected_layout_generation,
            );
        }
        if self.core.lock_active() || self.lock_phase != SessionLockPhase::Unlocked {
            return self.input_reject(
                ControlErrorCode::Locked,
                action,
                window_id,
                expected_layout_generation,
            );
        }
        if let Some(expected) = expected_layout_generation {
            if expected != self.layout_generation {
                return self.input_reject(
                    ControlErrorCode::StaleLayoutGeneration,
                    action,
                    window_id,
                    Some(expected),
                );
            }
        }
        let Some(root) = self.resolve_window_id(window_id) else {
            return self.input_reject(
                ControlErrorCode::UnknownWindow,
                action,
                window_id,
                expected_layout_generation,
            );
        };
        if !self.hierarchy.is_toplevel(root) {
            return self.input_reject(
                ControlErrorCode::InvalidTarget,
                action,
                window_id,
                expected_layout_generation,
            );
        }
        if !self.core.scene.contains_key(&root) {
            return self.input_reject(
                ControlErrorCode::WindowGone,
                action,
                window_id,
                expected_layout_generation,
            );
        }
        let Some(hierarchy) = self.capture_hierarchy_layers(root) else {
            return self.input_reject(
                ControlErrorCode::WindowGone,
                action,
                window_id,
                expected_layout_generation,
            );
        };
        let content_generation = capture_content_generation(&hierarchy.layers);
        let geometry_generation = self.layout_generation;
        let hierarchy_generation = hierarchy.hierarchy_generation;
        let generations = (
            content_generation,
            geometry_generation,
            hierarchy_generation,
        );
        if let Some(expected) = expected_hierarchy_generation {
            if expected != hierarchy_generation {
                return self.input_reject_hierarchy(
                    ControlErrorCode::StaleHierarchyGeneration,
                    action,
                    window_id,
                    expected_layout_generation,
                    Some(expected),
                    Some(hierarchy_generation),
                );
            }
        }
        match action {
            InputAction::Text(input) => {
                if self.focused_window() != Some(root) {
                    return self.input_reject(
                        ControlErrorCode::NotFocused,
                        action,
                        window_id,
                        expected_layout_generation,
                    );
                }
                if !self.connection_has_keyboard(root.connection) {
                    return self.input_reject(
                        ControlErrorCode::NoTarget,
                        action,
                        window_id,
                        expected_layout_generation,
                    );
                }
                let plan = match super::keymap::text_keymap_plan(input.keys(), input.sequence()) {
                    Ok(plan) => plan,
                    Err(_) => {
                        return self.input_reject(
                            ControlErrorCode::StateRejected,
                            action,
                            window_id,
                            expected_layout_generation,
                        )
                    }
                };
                match self.agent_text_inject(root, &plan) {
                    Ok(count) => {
                        self.bump_state_generation();
                        let status = Self::input_status(count, false);
                        self.input_success_for_target(window_id, action, status, count, generations)
                    }
                    Err(_) => self.input_reject(
                        ControlErrorCode::StateRejected,
                        action,
                        window_id,
                        expected_layout_generation,
                    ),
                }
            }
            InputAction::Key { keycode, modifiers } => {
                let (keycode, modifiers) = (*keycode, *modifiers);
                let Some(focus) = self.input.keyboard_focus() else {
                    return self.input_reject(
                        ControlErrorCode::NotFocused,
                        action,
                        window_id,
                        expected_layout_generation,
                    );
                };
                if focus.connection != root.connection
                    || self.hierarchy.root_of(focus) != Some(root)
                {
                    return self.input_reject(
                        ControlErrorCode::NotFocused,
                        action,
                        window_id,
                        expected_layout_generation,
                    );
                }
                if !self.connection_has_keyboard(root.connection) {
                    return self.input_reject(
                        ControlErrorCode::NoTarget,
                        action,
                        window_id,
                        expected_layout_generation,
                    );
                }
                if self.input.keys_down().contains(&keycode)
                    || self.input.keys_down().len() >= MAX_KEYS_DOWN
                {
                    return self.input_reject(
                        ControlErrorCode::StateRejected,
                        action,
                        window_id,
                        expected_layout_generation,
                    );
                }
                match self.agent_key_tap(focus, keycode, modifiers) {
                    Ok(count) => {
                        let status = Self::input_status(count, false);
                        self.input_success_for_target(window_id, action, status, count, generations)
                    }
                    Err(_) => self.input_reject(
                        ControlErrorCode::StateRejected,
                        action,
                        window_id,
                        expected_layout_generation,
                    ),
                }
            }
            InputAction::PointerMove { x, y }
            | InputAction::PointerClick { x, y, .. }
            | InputAction::PointerAxis { x, y, .. } => {
                let (x, y) = (*x, *y);
                let Some((placed_x, placed_y, _, _)) = self.placed_toplevel_rect(root) else {
                    return self.input_reject(
                        ControlErrorCode::WindowGone,
                        action,
                        window_id,
                        expected_layout_generation,
                    );
                };
                if self.config.wm_enabled && !self.wm.is_visible(root) {
                    return self.input_reject(
                        ControlErrorCode::NoTarget,
                        action,
                        window_id,
                        expected_layout_generation,
                    );
                }
                let min_x = i64::from(hierarchy.origin_x);
                let min_y = i64::from(hierarchy.origin_y);
                let Some(max_x) = min_x.checked_add(i64::from(hierarchy.width)) else {
                    return self.input_reject(
                        ControlErrorCode::InvalidTarget,
                        action,
                        window_id,
                        expected_layout_generation,
                    );
                };
                let Some(max_y) = min_y.checked_add(i64::from(hierarchy.height)) else {
                    return self.input_reject(
                        ControlErrorCode::InvalidTarget,
                        action,
                        window_id,
                        expected_layout_generation,
                    );
                };
                let x64 = i64::from(x);
                let y64 = i64::from(y);
                if x64 < min_x || x64 >= max_x || y64 < min_y || y64 >= max_y {
                    return self.input_reject(
                        ControlErrorCode::InvalidTarget,
                        action,
                        window_id,
                        expected_layout_generation,
                    );
                }
                let (Some(dx), Some(dy)) = (
                    i64::from(placed_x).checked_add(x64),
                    i64::from(placed_y).checked_add(y64),
                ) else {
                    return self.input_reject(
                        ControlErrorCode::InvalidTarget,
                        action,
                        window_id,
                        expected_layout_generation,
                    );
                };
                let bound = i64::from(MAX_POINTER_COORD);
                let (Ok(dx), Ok(dy)) = (i32::try_from(dx), i32::try_from(dy)) else {
                    return self.input_reject(
                        ControlErrorCode::InvalidTarget,
                        action,
                        window_id,
                        expected_layout_generation,
                    );
                };
                if !(-bound..=bound).contains(&i64::from(dx))
                    || !(-bound..=bound).contains(&i64::from(dy))
                {
                    return self.input_reject(
                        ControlErrorCode::InvalidTarget,
                        action,
                        window_id,
                        expected_layout_generation,
                    );
                }
                if let Err(code) = self.agent_pointer_target_ok(root, dx, dy) {
                    return self.input_reject(code, action, window_id, expected_layout_generation);
                }
                let previous = self.input.pointer_position();
                let move_count = match self.agent_pointer_move(dx, dy, root.connection) {
                    Ok(count) => count,
                    Err(_) => {
                        return self.input_reject_restore_pointer(
                            previous,
                            root.connection,
                            ControlErrorCode::StateRejected,
                            action,
                            window_id,
                            expected_layout_generation,
                        )
                    }
                };
                let focus_ok = self.input.pointer_focus().is_some_and(|focus| {
                    focus.connection == root.connection
                        && self.hierarchy.root_of(focus) == Some(root)
                });
                if !focus_ok {
                    return self.input_reject_restore_pointer(
                        previous,
                        root.connection,
                        ControlErrorCode::NoTarget,
                        action,
                        window_id,
                        expected_layout_generation,
                    );
                }
                match action {
                    InputAction::PointerMove { .. } => {
                        let status = Self::input_status(move_count, false);
                        self.input_success_for_target(
                            window_id,
                            action,
                            status,
                            move_count,
                            generations,
                        )
                    }
                    InputAction::PointerClick { button, .. } => {
                        let button = *button;
                        let (result, press_count) =
                            match self.agent_pointer_button(button, true, root.connection) {
                                Ok(value) => value,
                                Err(_) => {
                                    return self.input_reject_restore_pointer(
                                        previous,
                                        root.connection,
                                        ControlErrorCode::StateRejected,
                                        action,
                                        window_id,
                                        expected_layout_generation,
                                    );
                                }
                            };
                        match result {
                            InputResult::Consumed => {
                                let total = move_count.saturating_add(press_count);
                                let status = Self::input_status(total, true);
                                self.input_success_for_target(
                                    window_id,
                                    action,
                                    status,
                                    total,
                                    generations,
                                )
                            }
                            InputResult::Applied | InputResult::NoFocus => {
                                let (release_result, release_count) = match self
                                    .agent_pointer_button(button, false, root.connection)
                                {
                                    Ok(value) => value,
                                    Err(_) => (InputResult::Ignored, 0),
                                };
                                if !matches!(
                                    release_result,
                                    InputResult::Applied | InputResult::NoFocus
                                ) {
                                    return self.input_reject(
                                        ControlErrorCode::StateRejected,
                                        action,
                                        window_id,
                                        expected_layout_generation,
                                    );
                                }
                                let total = move_count
                                    .saturating_add(press_count)
                                    .saturating_add(release_count);
                                let status = Self::input_status(total, false);
                                self.input_success_for_target(
                                    window_id,
                                    action,
                                    status,
                                    total,
                                    generations,
                                )
                            }
                            _ => self.input_reject_restore_pointer(
                                previous,
                                root.connection,
                                ControlErrorCode::StateRejected,
                                action,
                                window_id,
                                expected_layout_generation,
                            ),
                        }
                    }
                    InputAction::PointerAxis { axis, value, .. } => {
                        let axis = match *axis {
                            InputAxis::Vertical => AXIS_VERTICAL,
                            InputAxis::Horizontal => AXIS_HORIZONTAL,
                        };
                        let (result, axis_count) =
                            match self.agent_pointer_axis(axis, f64::from(*value), root.connection)
                            {
                                Ok(value) => value,
                                Err(_) => {
                                    return self.input_reject_restore_pointer(
                                        previous,
                                        root.connection,
                                        ControlErrorCode::StateRejected,
                                        action,
                                        window_id,
                                        expected_layout_generation,
                                    );
                                }
                            };
                        if !matches!(result, InputResult::Applied | InputResult::NoFocus) {
                            return self.input_reject_restore_pointer(
                                previous,
                                root.connection,
                                ControlErrorCode::StateRejected,
                                action,
                                window_id,
                                expected_layout_generation,
                            );
                        }
                        let total = move_count.saturating_add(axis_count);
                        let status = Self::input_status(total, false);
                        self.input_success_for_target(window_id, action, status, total, generations)
                    }
                    InputAction::Key { .. } | InputAction::Text(_) => unreachable!(),
                }
            }
        }
    }
}
