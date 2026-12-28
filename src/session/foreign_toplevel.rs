//! Bounded authority support for `zwlr_foreign_toplevel_manager_v1` (v3).
//!
//! The manager global is advertised at version 3 and exposes one handle per
//! authoritative WM window (`--wm`; without WM no handles are created).
//! `sync_foreign_toplevels()` runs once per event-loop iteration immediately
//! before `flush_clients()`, returns immediately when no manager is bound, and
//! emits nothing when nothing changed. No authority thread, timer or queue is
//! added.
//!
//! Bounds: at most 16 managers globally and 4 per connection; a bind over the
//! limit still creates the resource and immediately emits `finished`. Each
//! manager is bounded to `MAX_LAYERS` (32) live handles, one per WM window.
//! Handles are per-manager resources tracked by manager id and window key and
//! are removed on handle destroy, window unmap/destroy, manager stop/destroy
//! and client disconnect. A `closed` handle is never resurrected; a later
//! remap creates a fresh handle. Titles/app_ids come from the bounded xdg
//! records, outputs from the first live client `wl_output` owned by the
//! authority output, and activated/fullscreen from the authority WM/lock state.

use std::sync::atomic::{AtomicBool, Ordering};

use smithay::reexports::wayland_protocols_wlr::foreign_toplevel::v1::server::zwlr_foreign_toplevel_handle_v1::{
    self, ZwlrForeignToplevelHandleV1,
};
use smithay::reexports::wayland_protocols_wlr::foreign_toplevel::v1::server::zwlr_foreign_toplevel_manager_v1::{
    self, ZwlrForeignToplevelManagerV1,
};
use smithay::reexports::wayland_server::backend::{ClientId, ObjectId};
use smithay::reexports::wayland_server::protocol::wl_output;
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource,
};

use super::{PikesClientData, SessionLockPhase, SessionState};
use crate::core::wm::{WmCommand, WORKSPACE_COUNT};
use crate::core::{ConnectionId, SurfaceKey, MAX_LAYERS, MAX_SURFACE_DIM};

pub(super) const FOREIGN_TOPLEVEL_MANAGER_VERSION: u32 = 3;
/// Bounded total/per-connection manager capacity.
pub(super) const MAX_FOREIGN_TOPLEVEL_MANAGERS: usize = 16;
pub(super) const MAX_FOREIGN_TOPLEVEL_MANAGERS_PER_CONNECTION: usize = 4;
const MAX_FOREIGN_TOPLEVEL_HANDLES_PER_MANAGER: usize = MAX_LAYERS;
const FOREIGN_TOPLEVEL_STATE_ACTIVATED: u32 = 2;
const FOREIGN_TOPLEVEL_STATE_FULLSCREEN: u32 = 3;
const FULLSCREEN_STATE_SINCE: u32 = 2;

#[derive(Default)]
pub(crate) struct ForeignToplevelState {
    managers: Vec<ManagerRecord>,
    /// Over-limit managers created at bind that receive `finished` on the next
    /// event-loop sync (the resource must not be destructor-sent before bind
    /// returns to the backend). Bounded by the manager capacity.
    pending_finished: Vec<ZwlrForeignToplevelManagerV1>,
}

struct ManagerRecord {
    id: ObjectId,
    connection: ConnectionId,
    version: u32,
    manager: ZwlrForeignToplevelManagerV1,
    handles: Vec<HandleRecord>,
    /// Windows whose handle this manager explicitly destroyed while the
    /// window is still mapped; no replacement handle is created until the
    /// window disappears (bounded by live WM windows <= MAX_LAYERS).
    dismissed: Vec<SurfaceKey>,
}

struct HandleRecord {
    id: ObjectId,
    key: SurfaceKey,
    handle: ZwlrForeignToplevelHandleV1,
    title: String,
    app_id: String,
    activated: bool,
    fullscreen: bool,
    output: Option<wl_output::WlOutput>,
}

pub struct ForeignToplevelManagerData {
    connection: ConnectionId,
    stopped: AtomicBool,
}

pub struct ForeignToplevelHandleData {
    connection: ConnectionId,
    manager_id: ObjectId,
    key: SurfaceKey,
    closed: AtomicBool,
}

pub(super) fn create_global(dh: &DisplayHandle) {
    let _ = dh.create_global::<SessionState, ZwlrForeignToplevelManagerV1, ()>(
        FOREIGN_TOPLEVEL_MANAGER_VERSION,
        (),
    );
}

fn client_connection(client: &Client) -> ConnectionId {
    client
        .get_data::<PikesClientData>()
        .map(|data| data.connection)
        .unwrap_or(ConnectionId(0))
}

fn push_state(states: &mut Vec<u8>, state: u32) {
    states.extend_from_slice(&state.to_ne_bytes());
}

fn send_closed(handle: &ZwlrForeignToplevelHandleV1) {
    if !handle.is_alive() {
        return;
    }
    if let Some(data) = handle.data::<ForeignToplevelHandleData>() {
        if data.closed.swap(true, Ordering::AcqRel) {
            return;
        }
    }
    handle.closed();
}

impl SessionState {
    fn foreign_toplevel_locked(&self) -> bool {
        self.core.lock_active() || self.lock_phase != SessionLockPhase::Unlocked
    }

    fn foreign_toplevel_window_labels(&self, key: SurfaceKey) -> (&str, &str) {
        let Some(surface) = self.surfaces.get(&key) else {
            return ("", "");
        };
        let Some(record) = self.xdg_records.get(&surface.id()) else {
            return ("", "");
        };
        (record.title.as_str(), record.app_id.as_str())
    }

    fn foreign_toplevel_handle_active(
        &self,
        handle_id: &ObjectId,
        data: &ForeignToplevelHandleData,
    ) -> bool {
        if data.closed.load(Ordering::Acquire) {
            return false;
        }
        let Some(manager) =
            self.foreign_toplevel.managers.iter().find(|manager| {
                manager.id == data.manager_id && manager.connection == data.connection
            })
        else {
            return false;
        };
        if !manager.manager.is_alive() {
            return false;
        }
        manager.handles.iter().any(|record| {
            record.id == *handle_id && record.key == data.key && record.handle.is_alive()
        })
    }

    pub(super) fn foreign_toplevel_handle_key(
        &self,
        handle: &ZwlrForeignToplevelHandleV1,
        connection: ConnectionId,
    ) -> Option<SurfaceKey> {
        if !handle.is_alive() {
            return None;
        }
        let data = handle.data::<ForeignToplevelHandleData>()?;
        if data.connection != connection {
            return None;
        }
        if !self.foreign_toplevel_handle_active(&handle.id(), data) {
            return None;
        }
        Some(data.key)
    }

    pub(super) fn forget_foreign_toplevel_connection(&mut self, connection: ConnectionId) {
        if self.foreign_toplevel.managers.is_empty() {
            return;
        }
        for manager in &self.foreign_toplevel.managers {
            if manager.connection != connection {
                continue;
            }
            for record in &manager.handles {
                if let Some(data) = record.handle.data::<ForeignToplevelHandleData>() {
                    data.closed.store(true, Ordering::Release);
                }
            }
        }
        self.foreign_toplevel
            .managers
            .retain(|manager| manager.connection != connection);
    }

    fn foreign_toplevel_remove_manager(
        &mut self,
        manager_id: &ObjectId,
        connection: ConnectionId,
    ) -> Option<ManagerRecord> {
        let pos =
            self.foreign_toplevel.managers.iter().position(|manager| {
                manager.id == *manager_id && manager.connection == connection
            })?;
        let manager = self.foreign_toplevel.managers.remove(pos);
        for record in &manager.handles {
            if let Some(data) = record.handle.data::<ForeignToplevelHandleData>() {
                data.closed.store(true, Ordering::Release);
            }
        }
        Some(manager)
    }

    fn foreign_toplevel_remove_handle(
        &mut self,
        handle_id: &ObjectId,
        data: &ForeignToplevelHandleData,
    ) {
        let remember_dismissed = self.config.wm_enabled && self.wm.contains(data.key);
        let Some(manager) =
            self.foreign_toplevel.managers.iter_mut().find(|manager| {
                manager.id == data.manager_id && manager.connection == data.connection
            })
        else {
            return;
        };
        if let Some(pos) = manager
            .handles
            .iter()
            .position(|record| record.id == *handle_id)
        {
            manager.handles.remove(pos);
        }
        if remember_dismissed && !manager.dismissed.contains(&data.key) {
            manager.dismissed.push(data.key);
        }
    }

    pub(super) fn sync_foreign_toplevels(&mut self) {
        if self.foreign_toplevel.managers.is_empty()
            && self.foreign_toplevel.pending_finished.is_empty()
        {
            return;
        }
        for manager in std::mem::take(&mut self.foreign_toplevel.pending_finished) {
            if manager.is_alive() {
                manager.finished();
            }
        }
        if self.foreign_toplevel.managers.is_empty() {
            return;
        }
        let mut managers = std::mem::take(&mut self.foreign_toplevel.managers);
        for manager in &mut managers {
            if !manager.manager.is_alive() {
                continue;
            }
            let wm_enabled = self.config.wm_enabled;
            manager
                .dismissed
                .retain(|key| wm_enabled && self.wm.contains(*key));
            // Close handles whose authoritative WM window disappeared and
            // drop dead handle resources without emitting to dead objects.
            let mut index = 0;
            while index < manager.handles.len() {
                let record = &manager.handles[index];
                if !record.handle.is_alive() {
                    manager.handles.remove(index);
                    continue;
                }
                let window_alive = self.config.wm_enabled && self.wm.contains(record.key);
                if !window_alive {
                    send_closed(&record.handle);
                    manager.handles.remove(index);
                    continue;
                }
                index += 1;
            }
            if !self.config.wm_enabled || self.wm.window_count() == 0 {
                continue;
            }
            let Some(client) = manager.manager.client() else {
                for record in &manager.handles {
                    send_closed(&record.handle);
                }
                manager.handles.clear();
                continue;
            };
            // `client_outputs` returns only live instances managed by this
            // authority output; do not call `Output::owns` here because the
            // iterator holds the output lock (and `owns` would re-lock).
            let current_output = self
                .output
                .client_outputs(&client)
                .find(|output| output.is_alive());
            let locked = self.foreign_toplevel_locked();
            for workspace in 0..WORKSPACE_COUNT {
                let order = self.wm.workspace_windows(workspace);
                for &key in order {
                    let (title, app_id) = self.foreign_toplevel_window_labels(key);
                    let activated = !locked && self.wm.focused() == Some(key);
                    let include_fullscreen = manager.version >= FULLSCREEN_STATE_SINCE;
                    let fullscreen = include_fullscreen && self.wm.is_fullscreen(key);
                    let Some(pos) = manager.handles.iter().position(|record| record.key == key)
                    else {
                        if manager.dismissed.contains(&key)
                            || manager.handles.len() >= MAX_FOREIGN_TOPLEVEL_HANDLES_PER_MANAGER
                        {
                            continue;
                        }
                        let handle = match client.create_resource::<
                            ZwlrForeignToplevelHandleV1,
                            ForeignToplevelHandleData,
                            SessionState,
                        >(
                            &self.display_handle,
                            manager.version,
                            ForeignToplevelHandleData {
                                connection: manager.connection,
                                manager_id: manager.id.clone(),
                                key,
                                closed: AtomicBool::new(false),
                            },
                        ) {
                            Ok(handle) => handle,
                            Err(_) => continue,
                        };
                        manager.manager.toplevel(&handle);
                        let title_owned = title.to_string();
                        let app_id_owned = app_id.to_string();
                        handle.title(title_owned.clone());
                        handle.app_id(app_id_owned.clone());
                        let mut states = Vec::new();
                        if activated {
                            push_state(&mut states, FOREIGN_TOPLEVEL_STATE_ACTIVATED);
                        }
                        if fullscreen {
                            push_state(&mut states, FOREIGN_TOPLEVEL_STATE_FULLSCREEN);
                        }
                        handle.state(states);
                        let mut stored_output = None;
                        if let Some(output) = current_output.as_ref() {
                            handle.output_enter(output);
                            stored_output = Some(output.clone());
                        }
                        handle.done();
                        manager.handles.push(HandleRecord {
                            id: handle.id(),
                            key,
                            handle,
                            title: title_owned,
                            app_id: app_id_owned,
                            activated,
                            fullscreen,
                            output: stored_output,
                        });
                        continue;
                    };
                    let record = &mut manager.handles[pos];
                    let mut dirty = false;
                    if record.title != title {
                        record.title.clear();
                        record.title.push_str(title);
                        record.handle.title(record.title.clone());
                        dirty = true;
                    }
                    if record.app_id != app_id {
                        record.app_id.clear();
                        record.app_id.push_str(app_id);
                        record.handle.app_id(record.app_id.clone());
                        dirty = true;
                    }
                    if record.activated != activated || record.fullscreen != fullscreen {
                        record.activated = activated;
                        record.fullscreen = fullscreen;
                        let mut states = Vec::new();
                        if activated {
                            push_state(&mut states, FOREIGN_TOPLEVEL_STATE_ACTIVATED);
                        }
                        if fullscreen {
                            push_state(&mut states, FOREIGN_TOPLEVEL_STATE_FULLSCREEN);
                        }
                        record.handle.state(states);
                        dirty = true;
                    }
                    let output_changed = match (&record.output, current_output.as_ref()) {
                        (Some(old), Some(new)) => old.id() != new.id(),
                        (None, None) => false,
                        _ => true,
                    };
                    if output_changed {
                        if let Some(old) = record.output.take() {
                            if old.is_alive() {
                                record.handle.output_leave(&old);
                            }
                        }
                        if let Some(output) = current_output.as_ref() {
                            let output = output.clone();
                            record.handle.output_enter(&output);
                            record.output = Some(output);
                        }
                        dirty = true;
                    }
                    if dirty {
                        record.handle.done();
                    }
                }
            }
        }
        self.foreign_toplevel.managers = managers;
    }
}

impl GlobalDispatch<ZwlrForeignToplevelManagerV1, (), SessionState> for SessionState {
    fn bind(
        state: &mut SessionState,
        _dh: &DisplayHandle,
        client: &Client,
        resource: New<ZwlrForeignToplevelManagerV1>,
        _global_data: &(),
        data_init: &mut DataInit<'_, SessionState>,
    ) {
        let connection = client_connection(client);
        let manager = data_init.init(
            resource,
            ForeignToplevelManagerData {
                connection,
                stopped: AtomicBool::new(false),
            },
        );
        let total = state.foreign_toplevel.managers.len();
        let per_connection = state
            .foreign_toplevel
            .managers
            .iter()
            .filter(|record| record.connection == connection)
            .count();
        if !manager.is_alive()
            || total >= MAX_FOREIGN_TOPLEVEL_MANAGERS
            || per_connection >= MAX_FOREIGN_TOPLEVEL_MANAGERS_PER_CONNECTION
        {
            if let Some(data) = manager.data::<ForeignToplevelManagerData>() {
                data.stopped.store(true, Ordering::Release);
            }
            if state.foreign_toplevel.pending_finished.len() < MAX_FOREIGN_TOPLEVEL_MANAGERS {
                state.foreign_toplevel.pending_finished.push(manager);
            } else {
                // Hostile bind floods beyond the bounded finish queue fail
                // closed with a protocol error rather than accumulating state.
                manager.post_error(0u32, "foreign toplevel manager capacity exceeded");
            }
            return;
        }
        state.foreign_toplevel.managers.push(ManagerRecord {
            id: manager.id(),
            connection,
            version: manager.version(),
            manager,
            handles: Vec::new(),
            dismissed: Vec::new(),
        });
    }
}

impl Dispatch<ZwlrForeignToplevelManagerV1, ForeignToplevelManagerData, SessionState>
    for SessionState
{
    fn request(
        state: &mut SessionState,
        _client: &Client,
        manager: &ZwlrForeignToplevelManagerV1,
        request: zwlr_foreign_toplevel_manager_v1::Request,
        data: &ForeignToplevelManagerData,
        _dh: &DisplayHandle,
        _data_init: &mut DataInit<'_, SessionState>,
    ) {
        if let zwlr_foreign_toplevel_manager_v1::Request::Stop = request {
            if data.stopped.swap(true, Ordering::AcqRel) {
                return;
            }
            state.foreign_toplevel_remove_manager(&manager.id(), data.connection);
            manager.finished();
        }
    }

    fn destroyed(
        state: &mut SessionState,
        _client_id: ClientId,
        resource: &ZwlrForeignToplevelManagerV1,
        data: &ForeignToplevelManagerData,
    ) {
        state.foreign_toplevel_remove_manager(&resource.id(), data.connection);
    }
}

impl Dispatch<ZwlrForeignToplevelHandleV1, ForeignToplevelHandleData, SessionState>
    for SessionState
{
    fn request(
        state: &mut SessionState,
        client: &Client,
        handle: &ZwlrForeignToplevelHandleV1,
        request: zwlr_foreign_toplevel_handle_v1::Request,
        data: &ForeignToplevelHandleData,
        _dh: &DisplayHandle,
        _data_init: &mut DataInit<'_, SessionState>,
    ) {
        let active = handle.is_alive()
            && !data.closed.load(Ordering::Acquire)
            && state.foreign_toplevel_handle_active(&handle.id(), data);
        match request {
            zwlr_foreign_toplevel_handle_v1::Request::Destroy => {
                if let Some(data) = handle.data::<ForeignToplevelHandleData>() {
                    data.closed.store(true, Ordering::Release);
                }
                state.foreign_toplevel_remove_handle(&handle.id(), data);
            }
            zwlr_foreign_toplevel_handle_v1::Request::SetMaximized
            | zwlr_foreign_toplevel_handle_v1::Request::UnsetMaximized
            | zwlr_foreign_toplevel_handle_v1::Request::SetMinimized
            | zwlr_foreign_toplevel_handle_v1::Request::UnsetMinimized => {
                // Pikes has no maximize/minimize state; accepted as no-ops.
            }
            zwlr_foreign_toplevel_handle_v1::Request::Activate { seat } => {
                if !active
                    || state.foreign_toplevel_locked()
                    || !state.config.wm_enabled
                    || !state.wm.contains(data.key)
                {
                    return;
                }
                if !seat.is_alive() {
                    return;
                }
                let valid_seat = state
                    .seat_bindings
                    .iter()
                    .any(|(id, connection, _)| *id == seat.id() && *connection == data.connection);
                if !valid_seat {
                    return;
                }
                state.wm_handle_command(WmCommand::FocusWindow(data.key));
            }
            zwlr_foreign_toplevel_handle_v1::Request::Close => {
                if !active
                    || state.foreign_toplevel_locked()
                    || !state.config.wm_enabled
                    || !state.wm.contains(data.key)
                {
                    return;
                }
                state.wm_handle_command(WmCommand::Close(Some(data.key)));
            }
            zwlr_foreign_toplevel_handle_v1::Request::SetRectangle {
                surface,
                x,
                y,
                width,
                height,
            } => {
                if !active {
                    return;
                }
                let Some(key) = state.surface_keys.get(&surface.id()).copied() else {
                    handle.post_error(
                        zwlr_foreign_toplevel_handle_v1::Error::InvalidRectangle,
                        "unknown wl_surface",
                    );
                    return;
                };
                if key.connection != data.connection
                    || !surface.is_alive()
                    || !state.surfaces.contains_key(&key)
                {
                    handle.post_error(
                        zwlr_foreign_toplevel_handle_v1::Error::InvalidRectangle,
                        "foreign or dead wl_surface",
                    );
                    return;
                }
                let max = MAX_SURFACE_DIM.min(i32::MAX as u32) as i32;
                let valid = width >= 0
                    && height >= 0
                    && width <= max
                    && height <= max
                    && ((width == 0) == (height == 0));
                if !valid {
                    handle.post_error(
                        zwlr_foreign_toplevel_handle_v1::Error::InvalidRectangle,
                        "invalid rectangle dimensions",
                    );
                    return;
                }
                // Valid rectangle (including the 0x0 remove form): the
                // authority retains no minimize/thumbnail hint, so this is a
                // bounded no-op without protocol error.
                let _ = (x, y);
            }
            zwlr_foreign_toplevel_handle_v1::Request::SetFullscreen { output } => {
                if !active
                    || handle.version() < FULLSCREEN_STATE_SINCE
                    || state.foreign_toplevel_locked()
                    || !state.config.wm_enabled
                    || !state.wm.contains(data.key)
                {
                    return;
                }
                if let Some(output) = output.as_ref() {
                    let valid_output = output.is_alive()
                        && state.output.owns(output)
                        && output.client().is_some_and(|c| c.id() == client.id());
                    if !valid_output {
                        return;
                    }
                }
                state.wm_client_set_fullscreen(data.key, true);
            }
            zwlr_foreign_toplevel_handle_v1::Request::UnsetFullscreen => {
                if !active
                    || handle.version() < FULLSCREEN_STATE_SINCE
                    || state.foreign_toplevel_locked()
                    || !state.config.wm_enabled
                    || !state.wm.contains(data.key)
                {
                    return;
                }
                state.wm_client_set_fullscreen(data.key, false);
            }
            _ => {}
        }
    }

    fn destroyed(
        state: &mut SessionState,
        _client_id: ClientId,
        resource: &ZwlrForeignToplevelHandleV1,
        data: &ForeignToplevelHandleData,
    ) {
        if let Some(data) = resource.data::<ForeignToplevelHandleData>() {
            data.closed.store(true, Ordering::Release);
        }
        state.foreign_toplevel_remove_handle(&resource.id(), data);
    }
}
