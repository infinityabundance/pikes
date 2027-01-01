//! Private control-socket command dispatch (production commands only).
//!
//! Read-only status/journal/Omarchy commands, projection workspace/focus
//! commands and trusted-locker takeover handshake commands live here. Synthetic
//! input and fault-injection commands are dispatched from the feature-gated
//! `hooks` module and are not compiled into production builds.

use super::exec::{self, ExecStatus};
use super::*;
use crate::core::wm::{
    valid_window_tag, Direction, FullscreenMode, SpecialWorkspaceName, WorkspaceLayout,
    MAX_FLOAT_COORD, MAX_FLOAT_DIMENSION, MAX_FLOAT_REL_STEP, MAX_GROUP_MEMBERS, MAX_RESIZE_PIXELS,
    MAX_SPECIAL_WORKSPACES,
};
use adapter_ipc::AdapterAction;

pub(super) enum ControlDispatch {
    Reply(String),
    CapturePending(u64),
    ReloadPending(u64),
    WatchPending {
        known_generation: u64,
        timeout_ms: u64,
    },
}

impl SessionState {
    fn wm_control_ready(&self) -> Option<&'static str> {
        if !self.config.wm_enabled {
            return Some("err wm disabled\n");
        }
        if self.core.lock_active() || self.lock_phase != SessionLockPhase::Unlocked {
            return Some("err locked\n");
        }
        None
    }

    fn resolved_wm_window(&self, id: u64) -> Option<SurfaceKey> {
        self.resolve_window_id(id)
            .filter(|key| self.wm.contains(*key))
    }

    fn wm_special_capacity_ok(&self, special: SpecialWorkspaceName) -> bool {
        self.wm.special_workspace_slot(special.as_str()).is_some()
            || self.wm.special_names().len() < MAX_SPECIAL_WORKSPACES
    }

    fn dispatch_window_command(
        &mut self,
        mut parts: std::str::SplitWhitespace<'_>,
        usage: &'static str,
        command: impl FnOnce(SurfaceKey) -> WmCommand,
    ) -> Result<u64, &'static str> {
        let value = parts.next();
        let extra = parts.next();
        let (Some(value), None) = (value, extra) else {
            return Err(usage);
        };
        let Ok(id) = value.parse::<u64>() else {
            return Err("err invalid window id\n");
        };
        if let Some(err) = self.wm_control_ready() {
            return Err(err);
        }
        let Some(key) = self.resolved_wm_window(id) else {
            return Err("err unknown window\n");
        };
        self.wm_handle_command(command(key));
        Ok(id)
    }

    fn require_float_window(&self, key: SurfaceKey) -> Result<(), &'static str> {
        if !self.wm.is_floating(key) {
            return Err("err window not floating\n");
        }
        if self.wm.fullscreen_mode(key) != FullscreenMode::None {
            return Err("err window fullscreen\n");
        }
        Ok(())
    }

    pub(super) fn execute_control(
        &mut self,
        command: &str,
        peer: Option<ControlPeer>,
    ) -> ControlDispatch {
        #[cfg(feature = "lab-hooks")]
        if let Some(response) = self.execute_hook_control(command, peer) {
            return ControlDispatch::Reply(response);
        }
        if command == "control" {
            return self.execute_control_request("", peer);
        }
        if let Some(rest) = command.strip_prefix("control ") {
            return self.execute_control_request(rest.trim(), peer);
        }
        let mut parts = command.split_whitespace();
        let response = match parts.next() {
            Some("session-exec") => {
                let tokens: Vec<&str> = parts.collect();
                let response = match exec::parse_exec_args(&tokens) {
                    Ok((command, startup, locker_launcher)) => {
                        let locked = self.core.lock_active()
                            || self.lock_phase != SessionLockPhase::Unlocked;
                        // A Lost lock has no live owner; the session shell
                        // launcher may be (re)started in its bounded marked
                        // role so the session can regain a locker. The new
                        // lock request still requires authenticated takeover
                        // and is never accepted from an unmarked peer.
                        let locker_recovery =
                            locker_launcher && self.lock_phase == SessionLockPhase::Lost;
                        let authorized = self.config.wm_enabled
                            && (!locked
                                || locker_recovery
                                || self.session_exec.take_locked_grant());
                        if !authorized {
                            "err exec locked\n".to_string()
                        } else {
                            if !locked {
                                self.session_exec.clear_locked_grants();
                            }
                            match self.session_exec.exec(&command, startup, locker_launcher) {
                                ExecStatus::Spawned(pid) => format!("ok exec pid={pid}\n"),
                                ExecStatus::Skipped(index) => {
                                    format!(
                                        "ok exec skipped startup={index} accepted_once=1 service_initialized=unknown\n"
                                    )
                                }
                                ExecStatus::Full => "err exec full\n".to_string(),
                                ExecStatus::RoleBusy => "err exec role_busy\n".to_string(),
                                ExecStatus::SpawnFailed => "err exec spawn_failed\n".to_string(),
                            }
                        }
                    }
                    Err("usage") => "err exec usage\n".to_string(),
                    Err(_) => "err exec invalid\n".to_string(),
                };
                return ControlDispatch::Reply(response);
            }
            Some("session-env") => {
                let tokens: Vec<&str> = parts.collect();
                let response = match exec::parse_env_args(&tokens) {
                    Ok((name, value, runtime)) => {
                        match self.session_exec.set_env_var(&name, &value, runtime) {
                            Ok(()) => "ok env\n".to_string(),
                            Err("limit") => "err env limit\n".to_string(),
                            Err(_) => "err env invalid\n".to_string(),
                        }
                    }
                    Err(_) => "err env invalid\n".to_string(),
                };
                return ControlDispatch::Reply(response);
            }
            Some("session-identity") => {
                let tokens: Vec<&str> = parts.collect();
                let response = match exec::parse_identity_args(&tokens) {
                    Ok(signature) => match self.session_exec.set_identity_signature(signature) {
                        Ok(()) => "ok identity\n".to_string(),
                        Err("conflict") => "err identity conflict\n".to_string(),
                        Err(_) => "err identity invalid\n".to_string(),
                    },
                    Err("invalid") => "err identity invalid\n".to_string(),
                    Err(_) => "err identity usage\n".to_string(),
                };
                return ControlDispatch::Reply(response);
            }
            Some("status") => {
                #[cfg(feature = "lab-hooks")]
                if !self.note_test_status_request() {
                    return ControlDispatch::Reply(String::new());
                }
                let response = format!("ok\n{}end\n", self.status_text());
                #[cfg(feature = "lab-hooks")]
                self.note_test_status_served();
                response
            }
            Some("diagnose") => {
                if parts.next().is_some() {
                    "err usage: diagnose\n".to_string()
                } else {
                    format!("ok\n{}end\n", self.diagnose_text())
                }
            }
            Some("omarchy-state") => {
                if parts.next().is_some() {
                    "err usage: omarchy-state\n".to_string()
                } else {
                    format!("ok\n{}end\n", self.omarchy_state_text())
                }
            }
            Some("omarchy-watch") => {
                let known = parts.next();
                let timeout = parts.next();
                let extra = parts.next();
                let (Some(known), Some(timeout), None) = (known, timeout, extra) else {
                    return ControlDispatch::Reply(
                        "err usage: omarchy-watch GENERATION TIMEOUT_MS\n".to_string(),
                    );
                };
                let known_generation = if known.len() <= 20
                    && !known.is_empty()
                    && known.bytes().all(|b| b.is_ascii_digit())
                {
                    known.parse::<u64>().ok()
                } else {
                    None
                };
                let timeout_ms = if timeout.len() <= 5
                    && !timeout.is_empty()
                    && timeout.bytes().all(|b| b.is_ascii_digit())
                {
                    timeout.parse::<u64>().ok()
                } else {
                    None
                };
                match (known_generation, timeout_ms) {
                    (Some(known_generation), Some(timeout_ms))
                        if (50..=2000).contains(&timeout_ms) =>
                    {
                        return ControlDispatch::WatchPending {
                            known_generation,
                            timeout_ms,
                        };
                    }
                    (None, _) => {
                        return ControlDispatch::Reply("err invalid generation\n".to_string())
                    }
                    _ => return ControlDispatch::Reply("err invalid timeout\n".to_string()),
                }
            }
            Some("omarchy-reload") => {
                if parts.next().is_some() {
                    return ControlDispatch::Reply("err usage: omarchy-reload\n".to_string());
                }
                if self.core.lock_active() || self.lock_phase != SessionLockPhase::Unlocked {
                    self.adapter.note_reload_rejected("locked");
                    return ControlDispatch::Reply("err reload locked\n".to_string());
                }
                match self.adapter.begin_reload(std::time::Instant::now()) {
                    Ok(token) => return ControlDispatch::ReloadPending(token),
                    Err(reason) => {
                        return ControlDispatch::Reply(format!("err reload {reason}\n"));
                    }
                }
            }
            Some("omarchy-configerrors") => {
                if parts.next().is_some() {
                    "err usage: omarchy-configerrors\n".to_string()
                } else {
                    format!(
                        "ok\nconfig_error={}\nend\n",
                        self.adapter.config_error().unwrap_or("-")
                    )
                }
            }
            Some("omarchy-workspace") => {
                let value = parts.next();
                let extra = parts.next();
                let (Some(value), None) = (value, extra) else {
                    return ControlDispatch::Reply("err usage: omarchy-workspace N\n".to_string());
                };
                let Ok(workspace) = value.parse::<usize>() else {
                    return ControlDispatch::Reply("err invalid workspace\n".to_string());
                };
                if workspace == 0 || workspace > WORKSPACE_COUNT {
                    return ControlDispatch::Reply("err workspace out of range\n".to_string());
                }
                if let Some(err) = self.wm_control_ready() {
                    return ControlDispatch::Reply(err.to_string());
                }
                self.wm_handle_command(WmCommand::SwitchWorkspace(workspace - 1));
                format!("ok wm-workspace {workspace}\n")
            }
            Some("omarchy-focus") => {
                let direction = parts.next();
                let extra = parts.next();
                let (Some(direction), None) = (direction, extra) else {
                    return ControlDispatch::Reply(
                        "err usage: omarchy-focus next|prev\n".to_string(),
                    );
                };
                let command = match direction {
                    "next" => WmCommand::FocusNext,
                    "prev" => WmCommand::FocusPrev,
                    _ => {
                        return ControlDispatch::Reply("err invalid focus direction\n".to_string())
                    }
                };
                if let Some(err) = self.wm_control_ready() {
                    return ControlDispatch::Reply(err.to_string());
                }
                self.wm_handle_command(command);
                format!("ok wm-focus {direction}\n")
            }
            Some("omarchy-group") => {
                let (action, arg, extra) = (parts.next(), parts.next(), parts.next());
                let command = match (action, arg, extra) {
                    (Some("toggle"), None, None) => WmCommand::GroupToggle,
                    (Some("next"), None, None) => WmCommand::GroupNext,
                    (Some("prev"), None, None) => WmCommand::GroupPrev,
                    (Some("move-out"), None, None) => WmCommand::GroupMoveOut,
                    (Some("move-into"), Some(raw), None) => {
                        let Some(direction) = Direction::from_label(raw) else {
                            return ControlDispatch::Reply("err invalid group\n".to_string());
                        };
                        WmCommand::MoveIntoGroup(direction)
                    }
                    (Some("active"), Some(raw), None) => match raw.parse::<usize>() {
                        Ok(index @ 1..=MAX_GROUP_MEMBERS) => WmCommand::GroupActive(index - 1),
                        _ => return ControlDispatch::Reply("err invalid group\n".to_string()),
                    },
                    _ => return ControlDispatch::Reply("err invalid group\n".to_string()),
                };
                if let Some(err) = self.wm_control_ready() {
                    return ControlDispatch::Reply(err.to_string());
                }
                self.wm_handle_command(command);
                "ok wm-group\n".to_string()
            }
            Some("omarchy-focus-window") => match self.dispatch_window_command(
                parts,
                "err usage: omarchy-focus-window WINDOW_ID\n",
                WmCommand::FocusWindow,
            ) {
                Ok(id) => format!("ok wm-focus-window {id}\n"),
                Err(err) => return ControlDispatch::Reply(err.to_string()),
            },
            Some("omarchy-focus-direction") => {
                let direction = parts.next();
                let extra = parts.next();
                let (Some(label), None) = (direction, extra) else {
                    return ControlDispatch::Reply(
                        "err usage: omarchy-focus-direction left|right|up|down\n".to_string(),
                    );
                };
                let Some(direction) = Direction::from_label(label) else {
                    return ControlDispatch::Reply("err invalid focus direction\n".to_string());
                };
                if let Some(err) = self.wm_control_ready() {
                    return ControlDispatch::Reply(err.to_string());
                }
                self.wm_handle_command(WmCommand::FocusDirection(direction));
                format!("ok wm-focus-direction {}\n", direction.label())
            }
            Some("omarchy-workspace-layout") => {
                let workspace = parts.next();
                let layout = parts.next();
                let extra = parts.next();
                let (Some(workspace), Some(layout), None) = (workspace, layout, extra) else {
                    return ControlDispatch::Reply(
                        "err usage: omarchy-workspace-layout N dwindle|scrolling\n".to_string(),
                    );
                };
                let Ok(workspace) = workspace.parse::<usize>() else {
                    return ControlDispatch::Reply("err invalid workspace\n".to_string());
                };
                if workspace == 0 || workspace > WORKSPACE_COUNT {
                    return ControlDispatch::Reply("err workspace out of range\n".to_string());
                }
                let Some(layout) = WorkspaceLayout::from_label(layout) else {
                    return ControlDispatch::Reply("err invalid layout\n".to_string());
                };
                if let Some(err) = self.wm_control_ready() {
                    return ControlDispatch::Reply(err.to_string());
                }
                self.wm_handle_command(WmCommand::SetWorkspaceLayout {
                    workspace: workspace - 1,
                    layout,
                });
                format!("ok wm-workspace-layout {workspace} {}\n", layout.label())
            }
            Some("omarchy-default-layout") => {
                let layout = parts.next();
                let extra = parts.next();
                let (Some(layout), None) = (layout, extra) else {
                    return ControlDispatch::Reply(
                        "err usage: omarchy-default-layout dwindle|scrolling\n".to_string(),
                    );
                };
                let Some(layout) = WorkspaceLayout::from_label(layout) else {
                    return ControlDispatch::Reply("err invalid layout\n".to_string());
                };
                if let Some(err) = self.wm_control_ready() {
                    return ControlDispatch::Reply(err.to_string());
                }
                self.wm_handle_command(WmCommand::SetDefaultLayout(layout));
                format!("ok wm-default-layout {}\n", layout.label())
            }
            Some("omarchy-move-window") => {
                let id = parts.next();
                let workspace = parts.next();
                let mode = parts.next();
                let extra = parts.next();
                let (Some(id), Some(workspace), None) = (id, workspace, extra) else {
                    return ControlDispatch::Reply(
                        "err usage: omarchy-move-window WINDOW_ID WORKSPACE [follow|nofollow]\n"
                            .to_string(),
                    );
                };
                let Ok(id) = id.parse::<u64>() else {
                    return ControlDispatch::Reply("err invalid window id\n".to_string());
                };
                let special = workspace.strip_prefix("special:");
                let normal = if special.is_none() {
                    let Ok(parsed) = workspace.parse::<usize>() else {
                        return ControlDispatch::Reply("err invalid workspace\n".to_string());
                    };
                    if parsed == 0 || parsed > WORKSPACE_COUNT {
                        return ControlDispatch::Reply("err workspace out of range\n".to_string());
                    }
                    Some(parsed - 1)
                } else {
                    None
                };
                let special = match special {
                    Some(raw) => match SpecialWorkspaceName::parse(raw) {
                        Some(name) => Some(name),
                        None => {
                            return ControlDispatch::Reply("err invalid workspace\n".to_string())
                        }
                    },
                    None => None,
                };
                let follow = match mode {
                    None | Some("follow") => true,
                    Some("nofollow") => false,
                    Some(_) => {
                        return ControlDispatch::Reply("err invalid follow mode\n".to_string())
                    }
                };
                if let Some(err) = self.wm_control_ready() {
                    return ControlDispatch::Reply(err.to_string());
                }
                let Some(key) = self.resolved_wm_window(id) else {
                    return ControlDispatch::Reply("err unknown window\n".to_string());
                };
                if let Some(target) = special {
                    if !self.wm_special_capacity_ok(target) {
                        return ControlDispatch::Reply("err special workspace limit\n".to_string());
                    }
                }
                let command = match (normal, special) {
                    (Some(target), None) => WmCommand::MoveToWorkspace {
                        window: Some(key),
                        target,
                        follow,
                    },
                    (None, Some(target)) => WmCommand::MoveToSpecial {
                        window: Some(key),
                        target,
                        follow,
                    },
                    _ => unreachable!("workspace target validated above"),
                };
                self.wm_handle_command(command);
                format!(
                    "ok wm-move-window {id} {workspace} {}\n",
                    if follow { "follow" } else { "nofollow" }
                )
            }
            Some("omarchy-tag-window") => {
                let id = parts.next();
                let tag_arg = parts.next();
                let extra = parts.next();
                let (Some(id), Some(tag_arg), None) = (id, tag_arg, extra) else {
                    return ControlDispatch::Reply(
                        "err usage: omarchy-tag-window WINDOW_ID +|-NAME\n".to_string(),
                    );
                };
                let Ok(id) = id.parse::<u64>() else {
                    return ControlDispatch::Reply("err invalid window id\n".to_string());
                };
                let (add, name) = match tag_arg.as_bytes().first() {
                    Some(b'+') => (true, &tag_arg[1..]),
                    Some(b'-') => (false, &tag_arg[1..]),
                    _ => return ControlDispatch::Reply("err invalid window tag\n".to_string()),
                };
                if !valid_window_tag(name) {
                    return ControlDispatch::Reply("err invalid window tag\n".to_string());
                }
                if let Some(err) = self.wm_control_ready() {
                    return ControlDispatch::Reply(err.to_string());
                }
                let Some(key) = self.resolved_wm_window(id) else {
                    return ControlDispatch::Reply("err unknown window\n".to_string());
                };
                let check = match &self.pending_target {
                    Some(pending) => pending.wm.validate_window_tag(key, add, name),
                    None => self.wm.validate_window_tag(key, add, name),
                };
                if let Err(err) = check {
                    return ControlDispatch::Reply(format!("err {err}\n"));
                }
                self.wm_handle_command(WmCommand::TagWindow {
                    window: Some(key),
                    add,
                    tag: name.to_string(),
                });
                format!(
                    "ok wm-tag-window {id} {}{name}\n",
                    if add { '+' } else { '-' }
                )
            }
            Some("omarchy-set-window-opaque") => {
                let id = parts.next();
                let action = parts.next();
                let extra = parts.next();
                let (Some(id), Some(action), None) = (id, action, extra) else {
                    return ControlDispatch::Reply(
                        "err usage: omarchy-set-window-opaque WINDOW_ID true|false|toggle\n"
                            .to_string(),
                    );
                };
                let Ok(id) = id.parse::<u64>() else {
                    return ControlDispatch::Reply("err invalid window id\n".to_string());
                };
                let opaque = match action {
                    "true" => Some(true),
                    "false" => Some(false),
                    "toggle" => None,
                    _ => return ControlDispatch::Reply("err invalid opaque action\n".to_string()),
                };
                if let Some(err) = self.wm_control_ready() {
                    return ControlDispatch::Reply(err.to_string());
                }
                let Some(key) = self.resolved_wm_window(id) else {
                    return ControlDispatch::Reply("err unknown window\n".to_string());
                };
                let desired = opaque.unwrap_or(!self.wm.window_opaque(key));
                self.wm_handle_command(WmCommand::SetWindowOpaque {
                    window: Some(key),
                    opaque,
                });
                format!(
                    "ok wm-set-window-opaque {id} {}\n",
                    if desired { "true" } else { "false" }
                )
            }
            Some("omarchy-toggle-special") => {
                let name = parts.next();
                let extra = parts.next();
                let (Some(name), None) = (name, extra) else {
                    return ControlDispatch::Reply(
                        "err usage: omarchy-toggle-special NAME\n".to_string(),
                    );
                };
                let Some(special) = SpecialWorkspaceName::parse(name) else {
                    return ControlDispatch::Reply("err invalid special workspace\n".to_string());
                };
                if let Some(err) = self.wm_control_ready() {
                    return ControlDispatch::Reply(err.to_string());
                }
                if !self.wm_special_capacity_ok(special) {
                    return ControlDispatch::Reply("err special workspace limit\n".to_string());
                }
                self.wm_handle_command(WmCommand::ToggleSpecial(special));
                format!("ok wm-toggle-special {}\n", special.as_str())
            }
            Some("omarchy-close-window") => match self.dispatch_window_command(
                parts,
                "err usage: omarchy-close-window WINDOW_ID\n",
                |key| WmCommand::Close(Some(key)),
            ) {
                Ok(id) => format!("ok wm-close-window {id}\n"),
                Err(err) => return ControlDispatch::Reply(err.to_string()),
            },
            Some("omarchy-toggle-float") => match self.dispatch_window_command(
                parts,
                "err usage: omarchy-toggle-float WINDOW_ID\n",
                |key| WmCommand::ToggleFloat(Some(key)),
            ) {
                Ok(id) => format!("ok wm-toggle-float {id}\n"),
                Err(err) => return ControlDispatch::Reply(err.to_string()),
            },
            Some("omarchy-toggle-fullscreen") => match self.dispatch_window_command(
                parts,
                "err usage: omarchy-toggle-fullscreen WINDOW_ID\n",
                |key| WmCommand::ToggleFullscreen(Some(key)),
            ) {
                Ok(id) => format!("ok wm-toggle-fullscreen {id}\n"),
                Err(err) => return ControlDispatch::Reply(err.to_string()),
            },
            Some("omarchy-set-fullscreen") => {
                let id = parts.next();
                let mode = parts.next();
                let extra = parts.next();
                let (Some(id), Some(mode), None) = (id, mode, extra) else {
                    return ControlDispatch::Reply(
                        "err usage: omarchy-set-fullscreen WINDOW_ID none|maximized|fullscreen\n"
                            .to_string(),
                    );
                };
                let Ok(id) = id.parse::<u64>() else {
                    return ControlDispatch::Reply("err invalid window id\n".to_string());
                };
                let (mode, label) = match mode {
                    "none" => (FullscreenMode::None, "none"),
                    "maximized" => (FullscreenMode::Maximized, "maximized"),
                    "fullscreen" => (FullscreenMode::Fullscreen, "fullscreen"),
                    _ => {
                        return ControlDispatch::Reply("err invalid fullscreen mode\n".to_string())
                    }
                };
                if let Some(err) = self.wm_control_ready() {
                    return ControlDispatch::Reply(err.to_string());
                }
                let Some(key) = self.resolved_wm_window(id) else {
                    return ControlDispatch::Reply("err unknown window\n".to_string());
                };
                self.wm_handle_command(WmCommand::SetFullscreenMode {
                    window: Some(key),
                    mode,
                });
                format!("ok wm-set-fullscreen {id} {label}\n")
            }
            Some("omarchy-adapter-action") => {
                let action = parts.next();
                let extra = parts.next();
                let (Some(action), None) = (action, extra) else {
                    return ControlDispatch::Reply(
                        "err usage: omarchy-adapter-action universal_paste\n".to_string(),
                    );
                };
                let action = match action {
                    "universal_paste" => AdapterAction::UniversalPaste,
                    _ => return ControlDispatch::Reply("err invalid adapter action\n".to_string()),
                };
                if let Some(err) = self.wm_control_ready() {
                    return ControlDispatch::Reply(err.to_string());
                }
                match self.adapter.dispatch_action(action) {
                    Ok(()) => format!("ok adapter-action {}\n", action.label()),
                    Err("action_unavailable") => "err adapter action unavailable\n".to_string(),
                    Err("adapter_disconnected") => "err adapter disconnected\n".to_string(),
                    Err(_) => "err adapter busy\n".to_string(),
                }
            }
            Some("omarchy-pin-window") => {
                let id = parts.next();
                let action = parts.next();
                let extra = parts.next();
                let (Some(id), None) = (id, extra) else {
                    return ControlDispatch::Reply(
                        "err usage: omarchy-pin-window WINDOW_ID [toggle|on|off]\n".to_string(),
                    );
                };
                let Ok(id) = id.parse::<u64>() else {
                    return ControlDispatch::Reply("err invalid window id\n".to_string());
                };
                let action = match action {
                    None | Some("toggle") => "toggle",
                    Some("on") => "on",
                    Some("off") => "off",
                    Some(_) => {
                        return ControlDispatch::Reply("err invalid pin action\n".to_string())
                    }
                };
                if let Some(err) = self.wm_control_ready() {
                    return ControlDispatch::Reply(err.to_string());
                }
                let Some(key) = self.resolved_wm_window(id) else {
                    return ControlDispatch::Reply("err unknown window\n".to_string());
                };
                let current = self.wm.is_pinned(key);
                let desired = match action {
                    "on" => true,
                    "off" => false,
                    _ => !current,
                };
                if desired && !current {
                    if let Err(err) = self.require_float_window(key) {
                        return ControlDispatch::Reply(err.to_string());
                    }
                }
                let pinned = match action {
                    "toggle" => None,
                    "on" => Some(true),
                    _ => Some(false),
                };
                self.wm_handle_command(WmCommand::PinWindow {
                    window: Some(key),
                    pinned,
                });
                format!(
                    "ok wm-pin-window {id} {}\n",
                    if desired { "on" } else { "off" }
                )
            }
            Some("omarchy-float-resize") => {
                let id = parts.next();
                let width = parts.next();
                let height = parts.next();
                let extra = parts.next();
                let (Some(id), Some(width), Some(height), None) = (id, width, height, extra) else {
                    return ControlDispatch::Reply(
                        "err usage: omarchy-float-resize WINDOW_ID WIDTH HEIGHT\n".to_string(),
                    );
                };
                let Ok(id) = id.parse::<u64>() else {
                    return ControlDispatch::Reply("err invalid window id\n".to_string());
                };
                let (Ok(width), Ok(height)) = (width.parse::<u32>(), height.parse::<u32>()) else {
                    return ControlDispatch::Reply("err invalid resize size\n".to_string());
                };
                if width == 0
                    || height == 0
                    || width > MAX_FLOAT_DIMENSION
                    || height > MAX_FLOAT_DIMENSION
                {
                    return ControlDispatch::Reply("err invalid resize size\n".to_string());
                }
                if let Some(err) = self.wm_control_ready() {
                    return ControlDispatch::Reply(err.to_string());
                }
                let Some(key) = self.resolved_wm_window(id) else {
                    return ControlDispatch::Reply("err unknown window\n".to_string());
                };
                if let Err(err) = self.require_float_window(key) {
                    return ControlDispatch::Reply(err.to_string());
                }
                self.wm_handle_command(WmCommand::SetFloatSize {
                    window: Some(key),
                    width,
                    height,
                });
                format!("ok wm-float-resize {id} {width} {height}\n")
            }
            Some("omarchy-float-move") => {
                let id = parts.next();
                let x = parts.next();
                let y = parts.next();
                let extra = parts.next();
                let (Some(id), Some(x), Some(y), None) = (id, x, y, extra) else {
                    return ControlDispatch::Reply(
                        "err usage: omarchy-float-move WINDOW_ID X Y\n".to_string(),
                    );
                };
                let Ok(id) = id.parse::<u64>() else {
                    return ControlDispatch::Reply("err invalid window id\n".to_string());
                };
                let (Ok(x), Ok(y)) = (x.parse::<i32>(), y.parse::<i32>()) else {
                    return ControlDispatch::Reply("err invalid move position\n".to_string());
                };
                if x.unsigned_abs() > MAX_FLOAT_COORD as u32
                    || y.unsigned_abs() > MAX_FLOAT_COORD as u32
                {
                    return ControlDispatch::Reply("err invalid move position\n".to_string());
                }
                if let Some(err) = self.wm_control_ready() {
                    return ControlDispatch::Reply(err.to_string());
                }
                let Some(key) = self.resolved_wm_window(id) else {
                    return ControlDispatch::Reply("err unknown window\n".to_string());
                };
                if let Err(err) = self.require_float_window(key) {
                    return ControlDispatch::Reply(err.to_string());
                }
                self.wm_handle_command(WmCommand::SetFloatPosition {
                    window: Some(key),
                    x,
                    y,
                });
                format!("ok wm-float-move {id} {x} {y}\n")
            }
            Some("omarchy-float-move-rel") => {
                let id = parts.next();
                let dx = parts.next();
                let dy = parts.next();
                let extra = parts.next();
                let (Some(id), Some(dx), Some(dy), None) = (id, dx, dy, extra) else {
                    return ControlDispatch::Reply(
                        "err usage: omarchy-float-move-rel WINDOW_ID DX DY\n".to_string(),
                    );
                };
                let Ok(id) = id.parse::<u64>() else {
                    return ControlDispatch::Reply("err invalid window id\n".to_string());
                };
                let (Ok(dx), Ok(dy)) = (dx.parse::<i32>(), dy.parse::<i32>()) else {
                    return ControlDispatch::Reply("err invalid move delta\n".to_string());
                };
                if dx.unsigned_abs() > MAX_FLOAT_REL_STEP as u32
                    || dy.unsigned_abs() > MAX_FLOAT_REL_STEP as u32
                {
                    return ControlDispatch::Reply("err invalid move delta\n".to_string());
                }
                if let Some(err) = self.wm_control_ready() {
                    return ControlDispatch::Reply(err.to_string());
                }
                let Some(key) = self.resolved_wm_window(id) else {
                    return ControlDispatch::Reply("err unknown window\n".to_string());
                };
                if let Err(err) = self.require_float_window(key) {
                    return ControlDispatch::Reply(err.to_string());
                }
                if dx == 0 && dy == 0 {
                    return ControlDispatch::Reply(format!("ok wm-float-move-rel {id} 0 0\n"));
                }
                let output = self.wm_output_rect();
                let area = self.usable_area_for(&self.layer_stack);
                let Some(content) = self.wm.rect_for(key, output, area) else {
                    return ControlDispatch::Reply("err unknown window\n".to_string());
                };
                let x = i64::from(content.x) + i64::from(dx);
                let y = i64::from(content.y) + i64::from(dy);
                if x.abs() > i64::from(MAX_FLOAT_COORD) || y.abs() > i64::from(MAX_FLOAT_COORD) {
                    return ControlDispatch::Reply("err invalid move position\n".to_string());
                }
                let (x, y) = (x as i32, y as i32);
                self.wm_handle_command(WmCommand::SetFloatPosition {
                    window: Some(key),
                    x,
                    y,
                });
                format!("ok wm-float-move-rel {id} {dx} {dy}\n")
            }
            Some("omarchy-float-center") => {
                let value = parts.next();
                let extra = parts.next();
                let (Some(value), None) = (value, extra) else {
                    return ControlDispatch::Reply(
                        "err usage: omarchy-float-center WINDOW_ID\n".to_string(),
                    );
                };
                let Ok(id) = value.parse::<u64>() else {
                    return ControlDispatch::Reply("err invalid window id\n".to_string());
                };
                if let Some(err) = self.wm_control_ready() {
                    return ControlDispatch::Reply(err.to_string());
                }
                let Some(key) = self.resolved_wm_window(id) else {
                    return ControlDispatch::Reply("err unknown window\n".to_string());
                };
                if let Err(err) = self.require_float_window(key) {
                    return ControlDispatch::Reply(err.to_string());
                }
                self.wm_handle_command(WmCommand::CenterFloat(Some(key)));
                format!("ok wm-float-center {id}\n")
            }
            Some("omarchy-alter-zorder") => {
                let id = parts.next();
                let mode = parts.next();
                let extra = parts.next();
                let (Some(id), Some(mode), None) = (id, mode, extra) else {
                    return ControlDispatch::Reply(
                        "err usage: omarchy-alter-zorder WINDOW_ID top|bottom\n".to_string(),
                    );
                };
                let Ok(id) = id.parse::<u64>() else {
                    return ControlDispatch::Reply("err invalid window id\n".to_string());
                };
                let top = match mode {
                    "top" => true,
                    "bottom" => false,
                    _ => return ControlDispatch::Reply("err invalid z-order mode\n".to_string()),
                };
                if let Some(err) = self.wm_control_ready() {
                    return ControlDispatch::Reply(err.to_string());
                }
                let Some(key) = self.resolved_wm_window(id) else {
                    return ControlDispatch::Reply("err unknown window\n".to_string());
                };
                if let Err(err) = self.require_float_window(key) {
                    return ControlDispatch::Reply(err.to_string());
                }
                self.wm_handle_command(WmCommand::AlterZorder {
                    window: Some(key),
                    top,
                });
                format!("ok wm-alter-zorder {id} {mode}\n")
            }
            Some("omarchy-resize-window") => {
                let id = parts.next();
                let dx = parts.next();
                let dy = parts.next();
                let extra = parts.next();
                let (Some(id), Some(dx), Some(dy), None) = (id, dx, dy, extra) else {
                    return ControlDispatch::Reply(
                        "err usage: omarchy-resize-window WINDOW_ID DX DY\n".to_string(),
                    );
                };
                let Ok(id) = id.parse::<u64>() else {
                    return ControlDispatch::Reply("err invalid window id\n".to_string());
                };
                let (Ok(dx), Ok(dy)) = (dx.parse::<i32>(), dy.parse::<i32>()) else {
                    return ControlDispatch::Reply("err invalid resize delta\n".to_string());
                };
                if (dx == 0 && dy == 0)
                    || dx.unsigned_abs() > MAX_RESIZE_PIXELS as u32
                    || dy.unsigned_abs() > MAX_RESIZE_PIXELS as u32
                {
                    return ControlDispatch::Reply("err invalid resize delta\n".to_string());
                }
                if let Some(err) = self.wm_control_ready() {
                    return ControlDispatch::Reply(err.to_string());
                }
                let Some(key) = self.resolved_wm_window(id) else {
                    return ControlDispatch::Reply("err unknown window\n".to_string());
                };
                if self.wm.focused() != Some(key) {
                    return ControlDispatch::Reply("err window not focused\n".to_string());
                }
                self.wm_handle_command(WmCommand::ResizeWindow {
                    window: key,
                    x: dx,
                    y: dy,
                });
                format!("ok wm-resize-window {id} {dx} {dy}\n")
            }
            Some("journal") => {
                if parts.next().is_some() {
                    "err usage: journal\n".to_string()
                } else {
                    self.journal_text()
                }
            }
            Some("lock-takeover-challenge") => {
                if parts.next().is_some() {
                    "err usage: lock-takeover-challenge\n".to_string()
                } else {
                    self.issue_takeover_challenge(peer)
                }
            }
            Some("lock-takeover-authorize") => {
                let nonce = parts.next().and_then(|v| v.parse::<u64>().ok());
                let (Some(nonce), None) = (nonce, parts.next()) else {
                    return ControlDispatch::Reply(
                        "err usage: lock-takeover-authorize NONCE\n".to_string(),
                    );
                };
                self.authorize_takeover(peer, nonce)
            }
            Some("restart-presenter") => {
                if parts.next().is_some() {
                    "err usage: restart-presenter\n".to_string()
                } else if self.core.phase != WorkerPhase::Degraded
                    || self.core.last_failure != Some(FailureReason::PresenterClosed)
                {
                    "err presenter not closed\n".to_string()
                } else {
                    let epoch = self.core.epoch;
                    self.dispatch_event(Event::WorkerFence { epoch }, 0);
                    format!("ok restart-presenter epoch={}\n", self.core.epoch.0)
                }
            }
            Some("quit") => {
                self.quitting = true;
                "ok bye\n".to_string()
            }
            _ => "err unknown command\n".to_string(),
        };
        ControlDispatch::Reply(response)
    }
}
