//! Private control-socket command dispatch (production commands only).
//!
//! Read-only status/journal/Omarchy commands, projection workspace/focus
//! commands and trusted-locker takeover handshake commands live here. Synthetic
//! input and fault-injection commands are dispatched from the feature-gated
//! `hooks` module and are not compiled into production builds.

use super::*;

impl SessionState {
    pub(super) fn execute_control(&mut self, command: &str, peer: Option<ControlPeer>) -> String {
        #[cfg(feature = "lab-hooks")]
        if let Some(response) = self.execute_hook_control(command, peer) {
            return response;
        }
        if command == "control" {
            return self.execute_control_request("", peer);
        }
        if let Some(rest) = command.strip_prefix("control ") {
            return self.execute_control_request(rest.trim(), peer);
        }
        let mut parts = command.split_whitespace();
        match parts.next() {
            Some("status") => {
                #[cfg(feature = "lab-hooks")]
                if !self.note_test_status_request() {
                    return String::new();
                }
                let response = format!("ok\n{}end\n", self.status_text());
                #[cfg(feature = "lab-hooks")]
                self.note_test_status_served();
                response
            }
            Some("diagnose") => {
                if parts.next().is_some() {
                    return "err usage: diagnose\n".to_string();
                }
                format!("ok\n{}end\n", self.diagnose_text())
            }
            Some("omarchy-state") => {
                if parts.next().is_some() {
                    return "err usage: omarchy-state\n".to_string();
                }
                format!("ok\n{}end\n", self.omarchy_state_text())
            }
            Some("omarchy-workspace") => {
                let value = parts.next();
                let extra = parts.next();
                let (Some(value), None) = (value, extra) else {
                    return "err usage: omarchy-workspace N\n".to_string();
                };
                let Ok(workspace) = value.parse::<usize>() else {
                    return "err invalid workspace\n".to_string();
                };
                if workspace == 0 || workspace > WORKSPACE_COUNT {
                    return "err workspace out of range\n".to_string();
                }
                if !self.config.wm_enabled {
                    return "err wm disabled\n".to_string();
                }
                if self.core.lock_active() || self.lock_phase != SessionLockPhase::Unlocked {
                    return "err locked\n".to_string();
                }
                self.wm_handle_command(WmCommand::SwitchWorkspace(workspace - 1));
                format!("ok wm-workspace {workspace}\n")
            }
            Some("omarchy-focus") => {
                let direction = parts.next();
                let extra = parts.next();
                let (Some(direction), None) = (direction, extra) else {
                    return "err usage: omarchy-focus next|prev\n".to_string();
                };
                let command = match direction {
                    "next" => WmCommand::FocusNext,
                    "prev" => WmCommand::FocusPrev,
                    _ => return "err invalid focus direction\n".to_string(),
                };
                if !self.config.wm_enabled {
                    return "err wm disabled\n".to_string();
                }
                if self.core.lock_active() || self.lock_phase != SessionLockPhase::Unlocked {
                    return "err locked\n".to_string();
                }
                self.wm_handle_command(command);
                format!("ok wm-focus {direction}\n")
            }
            Some("journal") => {
                if parts.next().is_some() {
                    return "err usage: journal\n".to_string();
                }
                self.journal_text()
            }
            Some("lock-takeover-challenge") => {
                if parts.next().is_some() {
                    return "err usage: lock-takeover-challenge\n".to_string();
                }
                self.issue_takeover_challenge(peer)
            }
            Some("lock-takeover-authorize") => {
                let nonce = parts.next().and_then(|v| v.parse::<u64>().ok());
                let (Some(nonce), None) = (nonce, parts.next()) else {
                    return "err usage: lock-takeover-authorize NONCE\n".to_string();
                };
                self.authorize_takeover(peer, nonce)
            }
            Some("restart-presenter") => {
                if parts.next().is_some() {
                    return "err usage: restart-presenter\n".to_string();
                }
                if self.core.phase != WorkerPhase::Degraded
                    || self.core.last_failure != Some(FailureReason::PresenterClosed)
                {
                    return "err presenter not closed\n".to_string();
                }
                let epoch = self.core.epoch;
                self.dispatch_event(Event::WorkerFence { epoch }, 0);
                format!("ok restart-presenter epoch={}\n", self.core.epoch.0)
            }
            Some("quit") => {
                self.quitting = true;
                "ok bye\n".to_string()
            }
            _ => "err unknown command\n".to_string(),
        }
    }
}
