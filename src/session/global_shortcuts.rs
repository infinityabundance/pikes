//! Bounded authority support for Hyprland's `hyprland_global_shortcuts_v1` (v1).
//!
//! The unmodified Omarchy shell registers its `GlobalShortcut` entries through
//! Quickshell's `HyprlandGlobalShortcut` over this manager so shortcut actions
//! are advertised and triggered through the compositor. The manager global is
//! advertised at version 1 alongside the other authority globals.
//!
//! Bounds: at most 16 managers globally and 4 per connection; at most 256 live
//! shortcuts globally, 128 per connection and 64 per manager. Shortcut
//! metadata is bounded printable ASCII: `id`/`app_id` <= 128 bytes, optional
//! `description`/`trigger_description` <= 256 bytes; control, non-ASCII and
//! overlong strings fail closed with a protocol error. Duplicate `app_id` +
//! `id` raises the protocol-defined `already_taken` (error 0) on the manager
//! and leaves the existing shortcut registered. Capacity and invalid metadata
//! use bounded internal error codes 2 and 1 respectively.
//!
//! Semantics: `register_shortcut` stores the owning connection, manager and
//! exact `app_id`/`id` for each live shortcut object. Manager `destroy` removes
//! only the manager record: existing shortcut objects remain valid and
//! triggerable until their own destroy/disconnect (protocol). Shortcut
//! `destroy`, resource destruction and disconnect cleanup remove tracking and
//! stale resources never panic or receive events. Out-of-order or stale
//! requests are ignored.
//!
//! Trigger API: `trigger_global_shortcut("app_id:name", pressed)` splits at the
//! first colon (the name may itself contain colons, e.g.
//! `omarchy:panelAt.right:1`), validates bounded printable target syntax
//! (`A-Za-z0-9_.:-`), rejects invalid/empty targets, and emits `pressed` or
//! `released` with the current realtime split into `tv_sec_hi`, `tv_sec_lo`
//! and `tv_nsec` to every matching live shortcut resource. It returns whether
//! a live shortcut matched. Triggers are suppressed while the session is
//! locked and never block or spawn threads/timers. Registration survives focus
//! grabs, lock cycles and presentation-worker replacement because it lives in
//! authority state.
//!
//! Release pairing: when an adapter binding press triggers a global shortcut,
//! the authority remembers at most 32 `keycode -> target` pairs so the
//! corresponding key release emits `released` even though the WM release path
//! consumes the key. Entries clear on release, lock activation and disconnect
//! (or shortcut destruction); duplicate presses/releases are not emitted.

mod generated {
    #![allow(dead_code, non_camel_case_types, unused_unsafe, unused_variables)]
    #![allow(non_upper_case_globals, non_snake_case, unused_imports)]
    #![allow(missing_docs, clippy::all)]

    pub mod server {
        use wayland_server;
        use wayland_server::protocol::*;

        pub mod __interfaces {
            use wayland_server::backend as wayland_backend;
            use wayland_server::protocol::__interfaces::*;

            wayland_scanner::generate_interfaces!(
                "protocols/hyprland/hyprland-global-shortcuts-v1.xml"
            );
        }
        use self::__interfaces::*;

        wayland_scanner::generate_server_code!(
            "protocols/hyprland/hyprland-global-shortcuts-v1.xml"
        );
    }
}

use std::time::{SystemTime, UNIX_EPOCH};

use smithay::reexports::wayland_server::backend::{ClientId, ObjectId};
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource,
};

use self::generated::server::hyprland_global_shortcut_v1::{self, HyprlandGlobalShortcutV1};
use self::generated::server::hyprland_global_shortcuts_manager_v1::{
    self, HyprlandGlobalShortcutsManagerV1,
};
use super::window_identity::client_connection;
use super::{SessionLockPhase, SessionState};
use crate::core::bindings::global_target_parts;
use crate::core::ConnectionId;

pub(super) const HYPRLAND_GLOBAL_SHORTCUTS_MANAGER_VERSION: u32 = 1;
/// Bounded global/per-connection manager capacity.
pub(super) const MAX_HYPRLAND_GLOBAL_SHORTCUT_MANAGERS: usize = 16;
pub(super) const MAX_HYPRLAND_GLOBAL_SHORTCUT_MANAGERS_PER_CONNECTION: usize = 4;
/// Bounded shortcut object capacity and metadata string limits.
const MAX_HYPRLAND_GLOBAL_SHORTCUTS: usize = 256;
const MAX_HYPRLAND_GLOBAL_SHORTCUTS_PER_CONNECTION: usize = 128;
const MAX_HYPRLAND_GLOBAL_SHORTCUTS_PER_MANAGER: usize = 64;
const MAX_SHORTCUT_ID_BYTES: usize = 128;
const MAX_SHORTCUT_APP_ID_BYTES: usize = 128;
const MAX_SHORTCUT_DESCRIPTION_BYTES: usize = 256;
const MAX_SHORTCUT_TRIGGER_DESCRIPTION_BYTES: usize = 256;
/// Bounded pressed-key release pairing table.
const MAX_GLOBAL_SHORTCUT_RELEASES: usize = 32;
/// Protocol-defined `already_taken`; internal invalid/capacity codes are bounded.
const ERROR_ALREADY_TAKEN: u32 = 0;
const ERROR_INVALID_ARGUMENT: u32 = 1;
const ERROR_CAPACITY: u32 = 2;

#[derive(Default)]
pub(crate) struct GlobalShortcutState {
    managers: Vec<GlobalManagerRecord>,
    shortcuts: Vec<GlobalShortcutRecord>,
    releases: Vec<(u32, String, bool)>,
}

struct GlobalManagerRecord {
    id: ObjectId,
    connection: ConnectionId,
}

struct GlobalShortcutRecord {
    id: ObjectId,
    resource: HyprlandGlobalShortcutV1,
    connection: ConnectionId,
    manager_id: Option<ObjectId>,
    app_id: String,
    shortcut_id: String,
}

impl GlobalShortcutState {
    pub(super) fn manager_count(&self) -> usize {
        self.managers.len()
    }

    pub(super) fn shortcut_count(&self) -> usize {
        self.shortcuts.len()
    }
}

pub struct GlobalShortcutManagerData {
    connection: ConnectionId,
}

pub struct GlobalShortcutData {
    connection: ConnectionId,
}

fn valid_metadata(value: &str, max_bytes: usize, allow_empty: bool) -> bool {
    (allow_empty || !value.is_empty())
        && value.len() <= max_bytes
        && value
            .bytes()
            .all(|byte| byte == b' ' || byte.is_ascii_graphic())
}

fn realtime_timestamp() -> (u32, u32, u32) {
    let elapsed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let secs = elapsed.as_secs();
    ((secs >> 32) as u32, secs as u32, elapsed.subsec_nanos())
}

impl SessionState {
    fn global_shortcut_manager_allowed(&self, connection: ConnectionId) -> bool {
        self.global_shortcuts.managers.len() < MAX_HYPRLAND_GLOBAL_SHORTCUT_MANAGERS
            && self
                .global_shortcuts
                .managers
                .iter()
                .filter(|manager| manager.connection == connection)
                .count()
                < MAX_HYPRLAND_GLOBAL_SHORTCUT_MANAGERS_PER_CONNECTION
    }

    fn global_shortcut_capacity_allowed(
        &self,
        manager_id: &ObjectId,
        connection: ConnectionId,
    ) -> bool {
        self.global_shortcuts.shortcuts.len() < MAX_HYPRLAND_GLOBAL_SHORTCUTS
            && self
                .global_shortcuts
                .shortcuts
                .iter()
                .filter(|shortcut| shortcut.connection == connection)
                .count()
                < MAX_HYPRLAND_GLOBAL_SHORTCUTS_PER_CONNECTION
            && self
                .global_shortcuts
                .shortcuts
                .iter()
                .filter(|shortcut| {
                    shortcut.connection == connection
                        && shortcut.manager_id.as_ref() == Some(manager_id)
                })
                .count()
                < MAX_HYPRLAND_GLOBAL_SHORTCUTS_PER_MANAGER
    }

    fn global_shortcut_manager_removed(&mut self, manager_id: &ObjectId, connection: ConnectionId) {
        self.global_shortcuts
            .managers
            .retain(|manager| manager.id != *manager_id || manager.connection != connection);
        for shortcut in &mut self.global_shortcuts.shortcuts {
            if shortcut.connection == connection && shortcut.manager_id.as_ref() == Some(manager_id)
            {
                shortcut.manager_id = None;
            }
        }
    }

    fn global_shortcut_removed(&mut self, shortcut_object: &ObjectId, connection: ConnectionId) {
        let Some(index) =
            self.global_shortcuts.shortcuts.iter().position(|record| {
                record.id == *shortcut_object && record.connection == connection
            })
        else {
            return;
        };
        let removed = self.global_shortcuts.shortcuts.remove(index);
        self.global_shortcuts.releases.retain(|(_, target, _)| {
            !matches!(
                global_target_parts(target),
                Some((app_id, name))
                    if app_id == removed.app_id && name == removed.shortcut_id
            )
        });
    }

    pub(super) fn forget_global_shortcuts_connection(&mut self, connection: ConnectionId) {
        let mut removed: Vec<(String, String)> = Vec::new();
        for shortcut in &self.global_shortcuts.shortcuts {
            if shortcut.connection == connection {
                removed.push((shortcut.app_id.clone(), shortcut.shortcut_id.clone()));
            }
        }
        self.global_shortcuts
            .managers
            .retain(|manager| manager.connection != connection);
        self.global_shortcuts
            .shortcuts
            .retain(|shortcut| shortcut.connection != connection);
        if !removed.is_empty() {
            self.global_shortcuts.releases.retain(|(_, target, _)| {
                !matches!(
                    global_target_parts(target),
                    Some((app_id, name))
                        if removed
                            .iter()
                            .any(|(removed_app, removed_id)| removed_app == app_id && removed_id == name)
                )
            });
        }
    }

    /// Emit `pressed`/`released` to every live shortcut whose `app_id:name`
    /// matches `target`. Returns whether a live shortcut matched. Suppressed
    /// while locked; no threads or blocking work.
    pub(super) fn trigger_global_shortcut(&mut self, target: &str, pressed: bool) -> bool {
        if self.input.lock_active() || self.lock_phase != SessionLockPhase::Unlocked {
            return false;
        }
        self.emit_global_shortcut(target, pressed)
    }

    /// Explicit configured locked-binding path: emits while locked only for
    /// records that carried the validated `locked` option.
    pub(super) fn trigger_global_shortcut_locked(&mut self, target: &str, pressed: bool) -> bool {
        self.emit_global_shortcut(target, pressed)
    }

    fn emit_global_shortcut(&mut self, target: &str, pressed: bool) -> bool {
        let Some((app_id, name)) = global_target_parts(target) else {
            return false;
        };
        let (sec_hi, sec_lo, nsec) = realtime_timestamp();
        let mut matched = false;
        for shortcut in &self.global_shortcuts.shortcuts {
            if shortcut.app_id != app_id || shortcut.shortcut_id != name {
                continue;
            }
            if !shortcut.resource.is_alive() {
                continue;
            }
            if pressed {
                shortcut.resource.pressed(sec_hi, sec_lo, nsec);
            } else {
                shortcut.resource.released(sec_hi, sec_lo, nsec);
            }
            matched = true;
        }
        matched
    }

    /// Remember a bounded pressed-key -> global target pair for release pairing.
    pub(super) fn remember_global_shortcut_release(
        &mut self,
        keycode: u32,
        target: &str,
        locked: bool,
    ) {
        if global_target_parts(target).is_none() {
            return;
        }
        if let Some(entry) = self
            .global_shortcuts
            .releases
            .iter_mut()
            .find(|(key, _, _)| *key == keycode)
        {
            entry.1.clear();
            entry.1.push_str(target);
            entry.2 = locked;
            return;
        }
        if self.global_shortcuts.releases.len() >= MAX_GLOBAL_SHORTCUT_RELEASES {
            self.global_shortcuts.releases.remove(0);
        }
        self.global_shortcuts
            .releases
            .push((keycode, target.to_string(), locked));
    }

    /// Emit `released` for the remembered target of `keycode` (if any) and
    /// remove the pairing entry. Returns whether a target was remembered.
    pub(super) fn release_global_shortcut_for_key(&mut self, keycode: u32) -> bool {
        let Some(index) = self
            .global_shortcuts
            .releases
            .iter()
            .position(|(key, _, _)| *key == keycode)
        else {
            return false;
        };
        let (_, target, locked) = self.global_shortcuts.releases.remove(index);
        let _ = if locked {
            self.trigger_global_shortcut_locked(&target, false)
        } else {
            self.trigger_global_shortcut(&target, false)
        };
        true
    }

    pub(super) fn clear_global_shortcut_releases(&mut self) {
        self.global_shortcuts.releases.clear();
    }
}

pub(super) fn create_global(dh: &DisplayHandle) {
    let _ = dh.create_global::<SessionState, HyprlandGlobalShortcutsManagerV1, ()>(
        HYPRLAND_GLOBAL_SHORTCUTS_MANAGER_VERSION,
        (),
    );
}

impl GlobalDispatch<HyprlandGlobalShortcutsManagerV1, (), SessionState> for SessionState {
    fn bind(
        state: &mut SessionState,
        _dh: &DisplayHandle,
        client: &Client,
        resource: New<HyprlandGlobalShortcutsManagerV1>,
        _global_data: &(),
        data_init: &mut DataInit<'_, SessionState>,
    ) {
        let connection = client_connection(client);
        let manager = data_init.init(resource, GlobalShortcutManagerData { connection });
        if !manager.is_alive() {
            return;
        }
        if !state.global_shortcut_manager_allowed(connection) {
            manager.post_error(
                ERROR_CAPACITY,
                "hyprland global shortcuts manager capacity exceeded",
            );
            return;
        }
        state.global_shortcuts.managers.push(GlobalManagerRecord {
            id: manager.id(),
            connection,
        });
    }
}

impl Dispatch<HyprlandGlobalShortcutsManagerV1, GlobalShortcutManagerData, SessionState>
    for SessionState
{
    fn request(
        state: &mut SessionState,
        _client: &Client,
        manager: &HyprlandGlobalShortcutsManagerV1,
        request: hyprland_global_shortcuts_manager_v1::Request,
        data: &GlobalShortcutManagerData,
        _dh: &DisplayHandle,
        data_init: &mut DataInit<'_, SessionState>,
    ) {
        match request {
            hyprland_global_shortcuts_manager_v1::Request::RegisterShortcut {
                shortcut,
                id,
                app_id,
                description,
                trigger_description,
            } => {
                let resource = data_init.init(
                    shortcut,
                    GlobalShortcutData {
                        connection: data.connection,
                    },
                );
                if !resource.is_alive() {
                    return;
                }
                if !valid_metadata(&id, MAX_SHORTCUT_ID_BYTES, false)
                    || !valid_metadata(&app_id, MAX_SHORTCUT_APP_ID_BYTES, false)
                    || !valid_metadata(&description, MAX_SHORTCUT_DESCRIPTION_BYTES, true)
                    || !valid_metadata(
                        &trigger_description,
                        MAX_SHORTCUT_TRIGGER_DESCRIPTION_BYTES,
                        true,
                    )
                {
                    manager.post_error(ERROR_INVALID_ARGUMENT, "invalid global shortcut metadata");
                    return;
                }
                if !state.global_shortcut_capacity_allowed(&manager.id(), data.connection) {
                    manager
                        .post_error(ERROR_CAPACITY, "hyprland global shortcut capacity exceeded");
                    return;
                }
                let duplicate = state.global_shortcuts.shortcuts.iter().any(|record| {
                    record.resource.is_alive()
                        && record.app_id == app_id
                        && record.shortcut_id == id
                });
                if duplicate {
                    manager.post_error(ERROR_ALREADY_TAKEN, "global shortcut already taken");
                    return;
                }
                let shortcut_object = resource.id();
                state.global_shortcuts.shortcuts.push(GlobalShortcutRecord {
                    id: shortcut_object,
                    resource,
                    connection: data.connection,
                    manager_id: Some(manager.id()),
                    app_id,
                    shortcut_id: id,
                });
            }
            hyprland_global_shortcuts_manager_v1::Request::Destroy => {
                state.global_shortcut_manager_removed(&manager.id(), data.connection);
            }
        }
    }

    fn destroyed(
        state: &mut SessionState,
        _client_id: ClientId,
        resource: &HyprlandGlobalShortcutsManagerV1,
        data: &GlobalShortcutManagerData,
    ) {
        state.global_shortcut_manager_removed(&resource.id(), data.connection);
    }
}

impl Dispatch<HyprlandGlobalShortcutV1, GlobalShortcutData, SessionState> for SessionState {
    fn request(
        state: &mut SessionState,
        _client: &Client,
        shortcut: &HyprlandGlobalShortcutV1,
        request: hyprland_global_shortcut_v1::Request,
        data: &GlobalShortcutData,
        _dh: &DisplayHandle,
        _data_init: &mut DataInit<'_, SessionState>,
    ) {
        match request {
            hyprland_global_shortcut_v1::Request::Destroy => {
                state.global_shortcut_removed(&shortcut.id(), data.connection);
            }
        }
    }

    fn destroyed(
        state: &mut SessionState,
        _client_id: ClientId,
        resource: &HyprlandGlobalShortcutV1,
        data: &GlobalShortcutData,
    ) {
        state.global_shortcut_removed(&resource.id(), data.connection);
    }
}
