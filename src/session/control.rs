//! Private control-socket command dispatch (production commands only).
//!
//! Read-only status/journal/Omarchy commands, projection workspace/focus
//! commands and trusted-locker takeover handshake commands live here. Synthetic
//! input and fault-injection commands are dispatched from the feature-gated
//! `hooks` module and are not compiled into production builds.
//!
//! `omarchy-binds` is a read-only bounded export of the installed configured
//! binding records and their non-command metadata (never Lua expressions or
//! commands): `ok\nbind <mods> <keycode> <options> <keyhex|-> <deschex|->\n`
//! lines followed by `end <included> <total>\n`. When the table cannot fit in
//! `MAX_CONTROL_RESPONSE_BYTES`, `included < total` requires the caller to fail
//! closed instead of presenting a truncated table. It never bumps state
//! generation and returns an empty table when no configured table is installed.

use super::exec::{self, ExecStatus};
use super::*;
use crate::core::bindings::{
    is_pointer_pseudo_keycode, supported_keycode, validate_global_target, MOD_ALLOWED_MASK,
};
use crate::core::wm::{
    valid_window_tag, Direction, FullscreenMode, FullscreenStateAction, SpecialWorkspaceName,
    WorkspaceLayout, MAX_FLOAT_COORD, MAX_FLOAT_DIMENSION, MAX_FLOAT_REL_STEP, MAX_GROUP_MEMBERS,
    MAX_RESIZE_PIXELS, MAX_SPECIAL_WORKSPACES,
};
use adapter_ipc::{AdapterAction, AdapterKeyRequest};
use std::fmt::Write as _;

pub(super) enum ControlDispatch {
    Reply(String),
    CapturePending(u64),
    ReloadPending(u64),
    WatchPending {
        known_generation: u64,
        timeout_ms: u64,
    },
}

impl From<&'static str> for ControlDispatch {
    fn from(reply: &'static str) -> Self {
        Self::Reply(reply.to_string())
    }
}

impl From<String> for ControlDispatch {
    fn from(reply: String) -> Self {
        Self::Reply(reply)
    }
}

/// Exact positional arguments for a control command: `N` required tokens with
/// no trailing tokens. Missing or extra arguments return `None` so callers
/// keep their existing usage-error ordering.
fn exact_args<'a, const N: usize>(
    parts: &mut std::str::SplitWhitespace<'a>,
) -> Option<[&'a str; N]> {
    let mut args = [""; N];
    for arg in &mut args {
        *arg = parts.next()?;
    }
    if parts.next().is_some() {
        return None;
    }
    Some(args)
}

fn required_args<'a, const N: usize>(
    parts: &mut std::str::SplitWhitespace<'a>,
    usage: &'static str,
) -> Result<[&'a str; N], ControlDispatch> {
    exact_args::<N>(parts).ok_or_else(|| usage.into())
}

fn parse_window_id(value: &str) -> Result<u64, ControlDispatch> {
    value
        .parse::<u64>()
        .map_err(|_| "err invalid window id\n".into())
}

fn parse_workspace(value: &str) -> Result<usize, ControlDispatch> {
    let Ok(workspace) = value.parse::<usize>() else {
        return Err("err invalid workspace\n".into());
    };
    if workspace == 0 || workspace > WORKSPACE_COUNT {
        return Err("err workspace out of range\n".into());
    }
    Ok(workspace)
}

fn parse_workspace_relative(value: &str) -> Result<i32, ControlDispatch> {
    let (negative, digits) = match value.as_bytes().first() {
        Some(b'-') => (true, &value[1..]),
        Some(b'+') => (false, &value[1..]),
        _ => (false, value),
    };
    let magnitude = match digits.as_bytes() {
        [digit @ b'1'..=b'9'] => i32::from(digit - b'0'),
        _ => return Err("err invalid workspace delta\n".into()),
    };
    if magnitude >= WORKSPACE_COUNT as i32 {
        return Err("err workspace delta out of range\n".into());
    }
    Ok(if negative { -magnitude } else { magnitude })
}

fn hex_field(value: &str) -> String {
    crate::hex::encode(value)
}

fn parse_key_fields(mods: &str, keycode: &str) -> Result<(u32, u32), ControlDispatch> {
    let Ok(mods) = mods.parse::<u32>() else {
        return Err("err invalid modifier mask\n".into());
    };
    if mods == 0 || mods & !MOD_ALLOWED_MASK != 0 {
        return Err("err invalid modifier mask\n".into());
    }
    let Ok(keycode) = keycode.parse::<u32>() else {
        return Err("err invalid keycode\n".into());
    };
    if !supported_keycode(keycode) || is_pointer_pseudo_keycode(keycode) {
        return Err("err invalid keycode\n".into());
    }
    Ok((mods, keycode))
}

fn key_control_error(err: &'static str) -> ControlDispatch {
    match err {
        "no target" => "err no keyboard target\n".into(),
        "key busy" => "err key state busy\n".into(),
        _ => "err key state not held\n".into(),
    }
}

impl SessionState {
    fn wm_control_ready(&self) -> Result<(), ControlDispatch> {
        reject_if(!self.config.wm_enabled, "err wm disabled\n")?;
        reject_if(self.session_locked(), "err locked\n")?;
        Ok(())
    }

    fn wm_control(&mut self, command: WmCommand) -> Result<(), ControlDispatch> {
        self.wm_control_ready()?;
        self.wm_handle_command(command);
        Ok(())
    }

    fn ready_wm_window(&self, id: u64) -> Result<SurfaceKey, ControlDispatch> {
        self.wm_control_ready()?;
        let Some(key) = self
            .resolve_window_id(id)
            .filter(|key| self.wm.contains(*key))
        else {
            return Err("err unknown window\n".into());
        };
        Ok(key)
    }

    fn float_wm_window(&self, id: u64) -> Result<SurfaceKey, ControlDispatch> {
        let key = self.ready_wm_window(id)?;
        self.require_float_window(key)?;
        Ok(key)
    }

    fn wm_special_capacity_ok(&self, special: SpecialWorkspaceName) -> bool {
        self.wm.special_workspace_slot(special.as_str()).is_some()
            || self.wm.specials.len() < MAX_SPECIAL_WORKSPACES
    }

    fn dispatch_window_command(
        &mut self,
        mut parts: std::str::SplitWhitespace<'_>,
        usage: &'static str,
        command: impl FnOnce(SurfaceKey) -> WmCommand,
    ) -> Result<u64, ControlDispatch> {
        let [value] = required_args::<1>(&mut parts, usage)?;
        let id = parse_window_id(value)?;
        let key = self.ready_wm_window(id)?;
        self.wm_handle_command(command(key));
        Ok(id)
    }

    fn require_float_window(&self, key: SurfaceKey) -> Result<(), &'static str> {
        reject_if(!self.wm.is_floating(key), "err window not floating\n")?;
        if self.wm.fullscreen_mode(key) != FullscreenMode::None {
            return Err("err window fullscreen\n");
        }
        Ok(())
    }

    fn omarchy_binds_text(&self) -> String {
        let table = &self.adapter.bindings;
        let total = table.records.len();
        let mut out = String::from("ok\n");
        let mut included = 0usize;
        for record in &table.records {
            let (key, description) = table
                .label_for(record.keycode, record.modifiers)
                .map(|label| (label.key_label.as_str(), label.description.as_str()))
                .unwrap_or(("", ""));
            let line = format!(
                "bind {} {} {} {} {}\n",
                record.modifiers,
                record.keycode,
                record.options,
                hex_field(key),
                hex_field(description)
            );
            if out.len() + line.len() + 24 > super::MAX_CONTROL_RESPONSE_BYTES {
                break;
            }
            out.push_str(&line);
            included += 1;
        }
        let _ = writeln!(out, "end {included} {total}");
        out
    }

    pub(super) fn execute_control(
        &mut self,
        command: &str,
        peer: Option<ControlPeer>,
    ) -> ControlDispatch {
        match self.dispatch_control(command, peer) {
            Ok(dispatch) => dispatch,
            Err(dispatch) => dispatch,
        }
    }

    fn dispatch_control(
        &mut self,
        command: &str,
        peer: Option<ControlPeer>,
    ) -> Result<ControlDispatch, ControlDispatch> {
        #[cfg(feature = "lab-hooks")]
        if let Some(response) = self.execute_hook_control(command, peer) {
            return Ok(ControlDispatch::Reply(response));
        }
        if command == "control" {
            return Ok(self.execute_control_request("", peer));
        }
        if let Some(rest) = command.strip_prefix("control ") {
            return Ok(self.execute_control_request(rest.trim(), peer));
        }
        let mut parts = command.split_whitespace();
        let response = match parts.next() {
            Some("session-exec") => {
                let tokens: Vec<&str> = parts.collect();
                let response = match exec::parse_exec_args(&tokens) {
                    Ok(args) => {
                        let command = args.command;
                        let startup = args.startup;
                        let locker_launcher = args.locker_launcher;
                        let placement = args.placement;
                        let locked =
                            self.core.lock_active || self.lock_phase != SessionLockPhase::Unlocked;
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
                                self.session_exec.locked_grants = 0;
                            }
                            match self.session_exec.exec(
                                &command,
                                startup,
                                locker_launcher,
                                placement.as_ref(),
                            ) {
                                ExecStatus::Spawned(pid) => format!("ok exec pid={pid}\n"),
                                ExecStatus::Skipped(index) => {
                                    format!(
                                        "ok exec skipped startup={index} accepted_once=1 service_initialized=unknown\n"
                                    )
                                }
                                ExecStatus::Full => "err exec full\n".to_string(),
                                ExecStatus::PlacementFull => {
                                    "err exec placement_full\n".to_string()
                                }
                                ExecStatus::RoleBusy => "err exec role_busy\n".to_string(),
                                ExecStatus::SpawnFailed => "err exec spawn_failed\n".to_string(),
                            }
                        }
                    }
                    Err("usage") => "err exec usage\n".to_string(),
                    Err(_) => "err exec invalid\n".to_string(),
                };
                return Ok(response.into());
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
                return Ok(response.into());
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
                return Ok(response.into());
            }
            Some("status") => {
                #[cfg(feature = "lab-hooks")]
                if !self.note_test_status_request() {
                    return Ok(ControlDispatch::Reply(String::new()));
                }
                let response = format!("ok\n{}end\n", self.status_text());
                #[cfg(feature = "lab-hooks")]
                self.note_test_status_served();
                response
            }
            Some("diagnose") => {
                reject_if(parts.next().is_some(), "err usage: diagnose\n")?;
                format!("ok\n{}end\n", self.diagnose_text())
            }
            Some("omarchy-state") => {
                reject_if(parts.next().is_some(), "err usage: omarchy-state\n")?;
                format!("ok\n{}end\n", self.omarchy_state_text())
            }
            Some("omarchy-watch") => {
                let [known, timeout] = required_args::<2>(
                    &mut parts,
                    "err usage: omarchy-watch GENERATION TIMEOUT_MS\n",
                )?;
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
                        return Ok(ControlDispatch::WatchPending {
                            known_generation,
                            timeout_ms,
                        });
                    }
                    (None, _) => return Err("err invalid generation\n".into()),
                    _ => return Err("err invalid timeout\n".into()),
                }
            }
            Some("omarchy-reload") => {
                reject_if(parts.next().is_some(), "err usage: omarchy-reload\n")?;
                if self.session_locked() {
                    self.adapter.note_reload_rejected("locked");
                    return Err("err reload locked\n".into());
                }
                match self.adapter.begin_reload(std::time::Instant::now()) {
                    Ok(token) => return Ok(ControlDispatch::ReloadPending(token)),
                    Err(reason) => return Err(format!("err reload {reason}\n").into()),
                }
            }
            Some("omarchy-configerrors") => {
                reject_if(parts.next().is_some(), "err usage: omarchy-configerrors\n")?;
                format!(
                    "ok\nconfig_error={}\nend\n",
                    self.adapter.config_error.as_deref().unwrap_or("-")
                )
            }
            Some("omarchy-binds") => {
                reject_if(parts.next().is_some(), "err usage: omarchy-binds\n")?;
                self.omarchy_binds_text()
            }
            Some("omarchy-dpms") => {
                let [action] = required_args::<1>(
                    &mut parts,
                    "err usage: omarchy-dpms enable|disable|toggle\n",
                )?;
                let enable = match action {
                    "enable" => true,
                    "disable" => false,
                    "toggle" => self.core.dpms_off,
                    _ => return Err("err invalid dpms action\n".into()),
                };
                self.set_dpms(enable)
                    .map_err(|message| ControlDispatch::from(format!("err {message}\n")))?;
                format!(
                    "ok dpms {}\n",
                    if self.core.dpms_off { "off" } else { "on" }
                )
            }
            Some("omarchy-workspace") => {
                let [value] = required_args::<1>(&mut parts, "err usage: omarchy-workspace N\n")?;
                let workspace = parse_workspace(value)?;
                self.wm_control(WmCommand::SwitchWorkspace(workspace - 1))?;
                format!("ok wm-workspace {workspace}\n")
            }
            Some("omarchy-workspace-relative") => {
                let [value] =
                    required_args::<1>(&mut parts, "err usage: omarchy-workspace-relative +|-N\n")?;
                let delta = parse_workspace_relative(value)?;
                self.wm_control(WmCommand::SwitchWorkspaceRelative(delta))?;
                format!("ok wm-workspace-relative {delta:+}\n")
            }
            Some("omarchy-workspace-previous") => {
                reject_if(
                    parts.next().is_some(),
                    "err usage: omarchy-workspace-previous\n",
                )?;
                self.wm_control(WmCommand::SwitchWorkspacePrevious)?;
                "ok wm-workspace-previous\n".to_string()
            }
            Some("omarchy-focus") => {
                let [direction] =
                    required_args::<1>(&mut parts, "err usage: omarchy-focus next|prev\n")?;
                let command = match direction {
                    "next" => WmCommand::FocusNext,
                    "prev" => WmCommand::FocusPrev,
                    _ => return Err("err invalid focus direction\n".into()),
                };
                self.wm_control(command)?;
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
                            return Err("err invalid group\n".into());
                        };
                        WmCommand::MoveIntoGroup(direction)
                    }
                    (Some("active"), Some(raw), None) => match raw.parse::<usize>() {
                        Ok(index @ 1..=MAX_GROUP_MEMBERS) => WmCommand::GroupActive(index - 1),
                        _ => return Err("err invalid group\n".into()),
                    },
                    _ => return Err("err invalid group\n".into()),
                };
                self.wm_control(command)?;
                "ok wm-group\n".to_string()
            }
            Some("omarchy-focus-window") => {
                let id = self.dispatch_window_command(
                    parts,
                    "err usage: omarchy-focus-window WINDOW_ID\n",
                    WmCommand::FocusWindow,
                )?;
                format!("ok wm-focus-window {id}\n")
            }
            Some("omarchy-focus-direction") => {
                let [label] = required_args::<1>(
                    &mut parts,
                    "err usage: omarchy-focus-direction left|right|up|down\n",
                )?;
                let Some(direction) = Direction::from_label(label) else {
                    return Err("err invalid focus direction\n".into());
                };
                self.wm_control(WmCommand::FocusDirection(direction))?;
                format!("ok wm-focus-direction {}\n", direction.label())
            }
            Some("omarchy-toggle-split") => {
                reject_if(parts.next().is_some(), "err usage: omarchy-toggle-split\n")?;
                self.wm_control(WmCommand::ToggleSplit)?;
                "ok wm-toggle-split\n".to_string()
            }
            Some("omarchy-swap-direction") => {
                let [label] = required_args::<1>(
                    &mut parts,
                    "err usage: omarchy-swap-direction left|right|up|down\n",
                )?;
                let Some(direction) = Direction::from_label(label) else {
                    return Err("err invalid swap direction\n".into());
                };
                self.wm_control(WmCommand::SwapDirection {
                    window: None,
                    direction,
                })?;
                format!("ok wm-swap-direction {}\n", direction.label())
            }
            Some("omarchy-workspace-layout") => {
                let [workspace, layout] = required_args::<2>(
                    &mut parts,
                    "err usage: omarchy-workspace-layout N dwindle|scrolling\n",
                )?;
                let workspace = parse_workspace(workspace)?;
                let Some(layout) = WorkspaceLayout::from_label(layout) else {
                    return Err("err invalid layout\n".into());
                };
                self.wm_control(WmCommand::SetWorkspaceLayout {
                    workspace: workspace - 1,
                    layout,
                })?;
                format!("ok wm-workspace-layout {workspace} {}\n", layout.label())
            }
            Some("omarchy-default-layout") => {
                let [layout] = required_args::<1>(
                    &mut parts,
                    "err usage: omarchy-default-layout dwindle|scrolling\n",
                )?;
                let Some(layout) = WorkspaceLayout::from_label(layout) else {
                    return Err("err invalid layout\n".into());
                };
                self.wm_control(WmCommand::SetDefaultLayout(layout))?;
                format!("ok wm-default-layout {}\n", layout.label())
            }
            Some("omarchy-move-window") => {
                let id = parts.next();
                let workspace = parts.next();
                let mode = parts.next();
                let extra = parts.next();
                let (Some(id), Some(workspace), None) = (id, workspace, extra) else {
                    return Err(
                        "err usage: omarchy-move-window WINDOW_ID WORKSPACE [follow|nofollow]\n"
                            .into(),
                    );
                };
                let id = parse_window_id(id)?;
                let special = workspace.strip_prefix("special:");
                let normal = if special.is_none() {
                    Some(parse_workspace(workspace)? - 1)
                } else {
                    None
                };
                let special = match special {
                    Some(raw) => {
                        Some(SpecialWorkspaceName::parse(raw).ok_or("err invalid workspace\n")?)
                    }
                    None => None,
                };
                let follow = match mode {
                    None | Some("follow") => true,
                    Some("nofollow") => false,
                    Some(_) => return Err("err invalid follow mode\n".into()),
                };
                let key = self.ready_wm_window(id)?;
                if let Some(target) = special {
                    if !self.wm_special_capacity_ok(target) {
                        return Err("err special workspace limit\n".into());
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
                let [id, tag_arg] = required_args::<2>(
                    &mut parts,
                    "err usage: omarchy-tag-window WINDOW_ID +|-NAME\n",
                )?;
                let id = parse_window_id(id)?;
                let (add, name) = match tag_arg.as_bytes().first() {
                    Some(b'+') => (true, &tag_arg[1..]),
                    Some(b'-') => (false, &tag_arg[1..]),
                    _ => return Err("err invalid window tag\n".into()),
                };
                reject_if(!valid_window_tag(name), "err invalid window tag\n")?;
                let key = self.ready_wm_window(id)?;
                let check = match &self.pending_target {
                    Some(pending) => pending.wm.validate_window_tag(key, add, name),
                    None => self.wm.validate_window_tag(key, add, name),
                };
                if let Err(err) = check {
                    return Err(format!("err {err}\n").into());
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
                let [id, action] = required_args::<2>(
                    &mut parts,
                    "err usage: omarchy-set-window-opaque WINDOW_ID true|false|toggle\n",
                )?;
                let id = parse_window_id(id)?;
                let opaque = match action {
                    "true" => Some(true),
                    "false" => Some(false),
                    "toggle" => None,
                    _ => return Err("err invalid opaque action\n".into()),
                };
                let key = self.ready_wm_window(id)?;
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
                let [name] =
                    required_args::<1>(&mut parts, "err usage: omarchy-toggle-special NAME\n")?;
                let Some(special) = SpecialWorkspaceName::parse(name) else {
                    return Err("err invalid special workspace\n".into());
                };
                self.wm_control_ready()?;
                if !self.wm_special_capacity_ok(special) {
                    return Err("err special workspace limit\n".into());
                }
                self.wm_handle_command(WmCommand::ToggleSpecial(special));
                format!("ok wm-toggle-special {}\n", special.as_str())
            }
            Some("omarchy-global-shortcut") => {
                let [target] =
                    required_args::<1>(&mut parts, "err usage: omarchy-global-shortcut TARGET\n")?;
                if validate_global_target(target).is_err() {
                    return Err("err invalid global shortcut target\n".into());
                }
                self.wm_control_ready()?;
                // Hyprland's global dispatcher activates the shortcut; emit the
                // complete press/release pair to live matching resources. An
                // accepted dispatch with no live match still replies ok and
                // never claims that a shortcut action ran.
                self.trigger_global_shortcut(target, true);
                self.trigger_global_shortcut(target, false);
                "ok global-shortcut\n".to_string()
            }
            Some("omarchy-pointer-warp") => {
                let [x, y] =
                    required_args::<2>(&mut parts, "err usage: omarchy-pointer-warp X Y\n")?;
                let (Ok(x), Ok(y)) = (x.parse::<i32>(), y.parse::<i32>()) else {
                    return Err("err invalid pointer coordinate\n".into());
                };
                // The pinned capture-region warp is an in-output position;
                // reject negatives, overflow and positions outside the
                // authority output geometry before touching pointer focus.
                if x < 0
                    || y < 0
                    || x >= self.config.output_width as i32
                    || y >= self.config.output_height as i32
                {
                    return Err("err pointer out of range\n".into());
                }
                // Like the other omarchy-* window/focus commands, the warp
                // mutates authority focus state, so it follows the shared
                // wm-disabled/locked guard rather than bypassing input routing.
                self.wm_control_ready()?;
                if self.pointer_move_internal(x, y, None, false).is_err() {
                    return Err("err pointer out of range\n".into());
                }
                format!("ok wm-pointer-warp {x} {y}\n")
            }
            Some("omarchy-end-interaction") => {
                reject_if(
                    parts.next().is_some(),
                    "err usage: omarchy-end-interaction\n",
                )?;
                self.wm_control_ready()?;
                self.input.pointer_interaction.take();
                "ok wm-end-interaction\n".to_string()
            }
            Some("omarchy-key-state") => {
                let [mods, keycode, state] = required_args::<3>(
                    &mut parts,
                    "err usage: omarchy-key-state MODS KEYCODE down|up\n",
                )?;
                let (mods, keycode) = parse_key_fields(mods, keycode)?;
                let down = match state {
                    "down" => true,
                    "up" => false,
                    _ => return Err("err invalid key state\n".into()),
                };
                self.wm_control_ready()?;
                let request = AdapterKeyRequest {
                    token: (1u64 << 63) | u64::from(keycode),
                    mods,
                    keycode,
                    down,
                };
                self.apply_adapter_key_request(request, std::time::Instant::now())
                    .map_err(key_control_error)?;
                format!(
                    "ok wm-key-state {mods} {keycode} {}\n",
                    if down { "down" } else { "up" }
                )
            }
            Some("omarchy-key-shortcut") => {
                let [mods, keycode] = required_args::<2>(
                    &mut parts,
                    "err usage: omarchy-key-shortcut MODS KEYCODE\n",
                )?;
                let (mods, keycode) = parse_key_fields(mods, keycode)?;
                self.wm_control_ready()?;
                let now = std::time::Instant::now();
                let token = (1u64 << 63) | u64::from(keycode);
                let down = AdapterKeyRequest {
                    token,
                    mods,
                    keycode,
                    down: true,
                };
                self.apply_adapter_key_request(down, now)
                    .map_err(key_control_error)?;
                let up = AdapterKeyRequest {
                    token,
                    mods,
                    keycode,
                    down: false,
                };
                if let Err(err) = self.apply_adapter_key_request(up, now) {
                    if let Some(index) = self
                        .adapter_key_held
                        .iter()
                        .position(|entry| entry.token == token)
                    {
                        let entry = self.adapter_key_held.remove(index);
                        self.release_adapter_key_entry(entry);
                    }
                    return Err(key_control_error(err));
                }
                format!("ok wm-key-shortcut {mods} {keycode}\n")
            }
            Some("omarchy-close-window") => {
                let id = self.dispatch_window_command(
                    parts,
                    "err usage: omarchy-close-window WINDOW_ID\n",
                    |key| WmCommand::Close(Some(key)),
                )?;
                format!("ok wm-close-window {id}\n")
            }
            Some("omarchy-toggle-float") => {
                let id = self.dispatch_window_command(
                    parts,
                    "err usage: omarchy-toggle-float WINDOW_ID\n",
                    |key| WmCommand::ToggleFloat(Some(key)),
                )?;
                format!("ok wm-toggle-float {id}\n")
            }
            Some("omarchy-toggle-fullscreen") => {
                let id = self.dispatch_window_command(
                    parts,
                    "err usage: omarchy-toggle-fullscreen WINDOW_ID\n",
                    |key| WmCommand::ToggleFullscreen(Some(key)),
                )?;
                format!("ok wm-toggle-fullscreen {id}\n")
            }
            Some("omarchy-set-fullscreen") => {
                let [id, mode] = required_args::<2>(
                    &mut parts,
                    "err usage: omarchy-set-fullscreen WINDOW_ID none|maximized|fullscreen\n",
                )?;
                let id = parse_window_id(id)?;
                let (mode, label) = match mode {
                    "none" => (FullscreenMode::None, "none"),
                    "maximized" => (FullscreenMode::Maximized, "maximized"),
                    "fullscreen" => (FullscreenMode::Fullscreen, "fullscreen"),
                    _ => return Err("err invalid fullscreen mode\n".into()),
                };
                let key = self.ready_wm_window(id)?;
                self.wm_handle_command(WmCommand::SetFullscreenMode {
                    window: Some(key),
                    mode,
                });
                format!("ok wm-set-fullscreen {id} {label}\n")
            }
            Some("omarchy-set-fullscreen-state") => {
                let [id, internal, client, action] = required_args::<4>(
                    &mut parts,
                    "err usage: omarchy-set-fullscreen-state WINDOW_ID INTERNAL CLIENT toggle|set|unset\n",
                )?;
                let id = parse_window_id(id)?;
                let (Ok(internal), Ok(client)) = (internal.parse::<i32>(), client.parse::<i32>())
                else {
                    return Err("err invalid fullscreen state\n".into());
                };
                let label = action;
                let action = match action {
                    "toggle" => FullscreenStateAction::Toggle,
                    "set" => FullscreenStateAction::Set,
                    "unset" => FullscreenStateAction::Unset,
                    _ => return Err("err invalid fullscreen action\n".into()),
                };
                let key = self.ready_wm_window(id)?;
                self.wm_handle_command(WmCommand::SetFullscreenState {
                    window: Some(key),
                    internal,
                    client,
                    action,
                });
                format!("ok wm-set-fullscreen-state {id} {internal} {client} {label}\n")
            }
            Some("omarchy-adapter-action") => {
                let [action] = required_args::<1>(
                    &mut parts,
                    "err usage: omarchy-adapter-action universal_paste\n",
                )?;
                let action = match action {
                    "universal_paste" => AdapterAction::UniversalPaste,
                    _ => return Err("err invalid adapter action\n".into()),
                };
                self.wm_control_ready()?;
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
                    return Err("err usage: omarchy-pin-window WINDOW_ID [toggle|on|off]\n".into());
                };
                let id = parse_window_id(id)?;
                let action = match action {
                    None | Some("toggle") => "toggle",
                    Some("on") => "on",
                    Some("off") => "off",
                    Some(_) => return Err("err invalid pin action\n".into()),
                };
                let key = self.ready_wm_window(id)?;
                let current = self.wm.is_pinned(key);
                let desired = match action {
                    "on" => true,
                    "off" => false,
                    _ => !current,
                };
                if desired && !current {
                    self.require_float_window(key)?;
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
                let [id, width, height] = required_args::<3>(
                    &mut parts,
                    "err usage: omarchy-float-resize WINDOW_ID WIDTH HEIGHT\n",
                )?;
                let id = parse_window_id(id)?;
                let (Ok(width), Ok(height)) = (width.parse::<u32>(), height.parse::<u32>()) else {
                    return Err("err invalid resize size\n".into());
                };
                if width == 0
                    || height == 0
                    || width > MAX_FLOAT_DIMENSION
                    || height > MAX_FLOAT_DIMENSION
                {
                    return Err("err invalid resize size\n".into());
                }
                let key = self.float_wm_window(id)?;
                self.wm_handle_command(WmCommand::SetFloatSize {
                    window: Some(key),
                    width,
                    height,
                });
                format!("ok wm-float-resize {id} {width} {height}\n")
            }
            Some("omarchy-float-move") => {
                let [id, x, y] = required_args::<3>(
                    &mut parts,
                    "err usage: omarchy-float-move WINDOW_ID X Y\n",
                )?;
                let id = parse_window_id(id)?;
                let (Ok(x), Ok(y)) = (x.parse::<i32>(), y.parse::<i32>()) else {
                    return Err("err invalid move position\n".into());
                };
                if x.unsigned_abs() > MAX_FLOAT_COORD as u32
                    || y.unsigned_abs() > MAX_FLOAT_COORD as u32
                {
                    return Err("err invalid move position\n".into());
                }
                let key = self.float_wm_window(id)?;
                self.wm_handle_command(WmCommand::SetFloatPosition {
                    window: Some(key),
                    x,
                    y,
                });
                format!("ok wm-float-move {id} {x} {y}\n")
            }
            Some("omarchy-float-move-rel") => {
                let [id, dx, dy] = required_args::<3>(
                    &mut parts,
                    "err usage: omarchy-float-move-rel WINDOW_ID DX DY\n",
                )?;
                let id = parse_window_id(id)?;
                let (Ok(dx), Ok(dy)) = (dx.parse::<i32>(), dy.parse::<i32>()) else {
                    return Err("err invalid move delta\n".into());
                };
                if dx.unsigned_abs() > MAX_FLOAT_REL_STEP as u32
                    || dy.unsigned_abs() > MAX_FLOAT_REL_STEP as u32
                {
                    return Err("err invalid move delta\n".into());
                }
                let key = self.float_wm_window(id)?;
                if dx == 0 && dy == 0 {
                    return Ok(format!("ok wm-float-move-rel {id} 0 0\n").into());
                }
                let output = self.wm_output_rect();
                let area = self.usable_area_for(&self.layer_stack);
                let Some(content) = self.wm.rect_for(key, output, area) else {
                    return Err("err unknown window\n".into());
                };
                let x = i64::from(content.x) + i64::from(dx);
                let y = i64::from(content.y) + i64::from(dy);
                if x.abs() > i64::from(MAX_FLOAT_COORD) || y.abs() > i64::from(MAX_FLOAT_COORD) {
                    return Err("err invalid move position\n".into());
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
                let [value] =
                    required_args::<1>(&mut parts, "err usage: omarchy-float-center WINDOW_ID\n")?;
                let id = parse_window_id(value)?;
                let key = self.float_wm_window(id)?;
                self.wm_handle_command(WmCommand::CenterFloat(Some(key)));
                format!("ok wm-float-center {id}\n")
            }
            Some("omarchy-alter-zorder") => {
                let [id, mode] = required_args::<2>(
                    &mut parts,
                    "err usage: omarchy-alter-zorder WINDOW_ID top|bottom\n",
                )?;
                let id = parse_window_id(id)?;
                let top = match mode {
                    "top" => true,
                    "bottom" => false,
                    _ => return Err("err invalid z-order mode\n".into()),
                };
                let key = self.float_wm_window(id)?;
                self.wm_handle_command(WmCommand::AlterZorder {
                    window: Some(key),
                    top,
                });
                format!("ok wm-alter-zorder {id} {mode}\n")
            }
            Some("omarchy-resize-window") => {
                let [id, dx, dy] = required_args::<3>(
                    &mut parts,
                    "err usage: omarchy-resize-window WINDOW_ID DX DY\n",
                )?;
                let id = parse_window_id(id)?;
                let (Ok(dx), Ok(dy)) = (dx.parse::<i32>(), dy.parse::<i32>()) else {
                    return Err("err invalid resize delta\n".into());
                };
                if (dx == 0 && dy == 0)
                    || dx.unsigned_abs() > MAX_RESIZE_PIXELS as u32
                    || dy.unsigned_abs() > MAX_RESIZE_PIXELS as u32
                {
                    return Err("err invalid resize delta\n".into());
                }
                let key = self.ready_wm_window(id)?;
                reject_if(self.wm.focused() != Some(key), "err window not focused\n")?;
                self.wm_handle_command(WmCommand::ResizeWindow {
                    window: key,
                    x: dx,
                    y: dy,
                });
                format!("ok wm-resize-window {id} {dx} {dy}\n")
            }
            Some("journal") => {
                reject_if(parts.next().is_some(), "err usage: journal\n")?;
                self.journal_text()
            }
            Some("lock-takeover-challenge") => {
                reject_if(
                    parts.next().is_some(),
                    "err usage: lock-takeover-challenge\n",
                )?;
                self.issue_takeover_challenge(peer)
            }
            Some("lock-takeover-authorize") => {
                let nonce = parts.next().and_then(|v| v.parse::<u64>().ok());
                let (Some(nonce), None) = (nonce, parts.next()) else {
                    return Err("err usage: lock-takeover-authorize NONCE\n".into());
                };
                self.authorize_takeover(peer, nonce)
            }
            Some("restart-presenter") => {
                reject_if(parts.next().is_some(), "err usage: restart-presenter\n")?;
                if self.core.phase != WorkerPhase::Degraded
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
        Ok(ControlDispatch::Reply(response))
    }
}
