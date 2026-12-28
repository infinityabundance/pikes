//! Private control-socket command dispatch (production commands only).
//!
//! Read-only status/journal/Omarchy commands, projection workspace/focus
//! commands and trusted-locker takeover handshake commands live here. Synthetic
//! input and fault-injection commands are dispatched from the feature-gated
//! `hooks` module and are not compiled into production builds.

use super::*;

pub(super) enum ControlDispatch {
    Reply(String),
    CapturePending(u64),
}

impl SessionState {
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
                if !self.config.wm_enabled {
                    return ControlDispatch::Reply("err wm disabled\n".to_string());
                }
                if self.core.lock_active() || self.lock_phase != SessionLockPhase::Unlocked {
                    return ControlDispatch::Reply("err locked\n".to_string());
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
                if !self.config.wm_enabled {
                    return ControlDispatch::Reply("err wm disabled\n".to_string());
                }
                if self.core.lock_active() || self.lock_phase != SessionLockPhase::Unlocked {
                    return ControlDispatch::Reply("err locked\n".to_string());
                }
                self.wm_handle_command(command);
                format!("ok wm-focus {direction}\n")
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
