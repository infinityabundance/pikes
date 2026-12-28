//! Bounded authority support for Hyprland's `hyprland_toplevel_mapping_v1`
//! (v1).
//!
//! Quickshell's `HyprlandToplevelMappingManager` maps wlr foreign-toplevel
//! handles to Hyprland's synthetic window addresses (`0x<window_id>`, the same
//! address space as the external `pikes-compat-hypr` adapter). The manager
//! global is advertised at version 1 alongside the other authority globals.
//! Pikes does not advertise `ext_foreign_toplevel_list_v1`: a
//! `get_window_for_toplevel` request still initializes the new handle object
//! and immediately emits `failed` (bounded valid response).
//!
//! Bounds: at most 16 managers globally and 4 per connection. Each manager is
//! bounded to 64 live mapping-handle records (`MAX_LAYERS * 2`); a manager
//! destroy drops its tracking (created handles stay valid until their own
//! destroy but never receive further events), and disconnect removes all
//! tracked managers/handles for that connection. Over-capacity manager binds
//! and handle creations fail closed with a protocol error on the manager
//! object (`post_error(0, ...)`) without accumulating state.
//!
//! Semantics: `get_window_for_toplevel_wlr` validates that the target is a
//! live, non-closed `zwlr_foreign_toplevel_handle_v1` owned by the same
//! connection and tracked by `ForeignToplevelState`, then maps its authoritative
//! WM window key through `SessionState::window_id_for` and emits
//! `window_address((id >> 32) as u32, id as u32)`. Unknown, closed, stale,
//! wrong-connection or unmapped targets emit `failed`. The address is authority
//! state, so it stays stable across presentation-worker replacement/recovery.
//! Lock state is metadata-only for this protocol and does not alter mapping;
//! a closed target still fails. Handles are one-shot: the immediate result is
//! sent once and later destroy requests only clean up tracking.

mod generated {
    #![allow(dead_code, non_camel_case_types, unused_unsafe, unused_variables)]
    #![allow(non_upper_case_globals, non_snake_case, unused_imports)]
    #![allow(missing_docs, clippy::all)]

    pub mod server {
        use smithay::reexports::wayland_protocols_wlr::foreign_toplevel::v1::server::*;
        use wayland_protocols::ext::foreign_toplevel_list::v1::server::*;
        use wayland_server;
        use wayland_server::protocol::*;

        pub mod __interfaces {
            use smithay::reexports::wayland_protocols_wlr::foreign_toplevel::v1::server::__interfaces::*;
            use wayland_protocols::ext::foreign_toplevel_list::v1::server::__interfaces::*;
            use wayland_server::backend as wayland_backend;
            use wayland_server::protocol::__interfaces::*;

            wayland_scanner::generate_interfaces!(
                "protocols/hyprland/hyprland-toplevel-mapping-v1.xml"
            );
        }
        use self::__interfaces::*;

        wayland_scanner::generate_server_code!(
            "protocols/hyprland/hyprland-toplevel-mapping-v1.xml"
        );
    }
}

use smithay::reexports::wayland_protocols_wlr::foreign_toplevel::v1::server::zwlr_foreign_toplevel_handle_v1::ZwlrForeignToplevelHandleV1;
use smithay::reexports::wayland_server::backend::{ClientId, ObjectId};

use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource,
};

use self::generated::server::hyprland_toplevel_mapping_manager_v1::{
    self, HyprlandToplevelMappingManagerV1,
};
use self::generated::server::hyprland_toplevel_window_mapping_handle_v1::{
    self, HyprlandToplevelWindowMappingHandleV1,
};
use super::{PikesClientData, SessionState};
use crate::core::{ConnectionId, MAX_LAYERS};

pub(super) const HYPRLAND_TOPLEVEL_MAPPING_MANAGER_VERSION: u32 = 1;
/// Bounded total/per-connection manager capacity.
pub(super) const MAX_HYPRLAND_MAPPING_MANAGERS: usize = 16;
pub(super) const MAX_HYPRLAND_MAPPING_MANAGERS_PER_CONNECTION: usize = 4;
/// Bounded mapping-handle records per manager.
const MAX_HYPRLAND_MAPPING_HANDLES_PER_MANAGER: usize = MAX_LAYERS * 2;

#[derive(Default)]
pub(crate) struct HyprlandMappingState {
    managers: Vec<MappingManagerRecord>,
}

struct MappingManagerRecord {
    id: ObjectId,
    connection: ConnectionId,
    handles: Vec<MappingHandleRecord>,
}

struct MappingHandleRecord {
    id: ObjectId,
}

pub struct MappingManagerData {
    connection: ConnectionId,
}

pub struct MappingHandleData {
    connection: ConnectionId,
    manager_id: ObjectId,
}

pub(super) fn create_global(dh: &DisplayHandle) {
    let _ = dh.create_global::<SessionState, HyprlandToplevelMappingManagerV1, ()>(
        HYPRLAND_TOPLEVEL_MAPPING_MANAGER_VERSION,
        (),
    );
}

fn client_connection(client: &Client) -> ConnectionId {
    client
        .get_data::<PikesClientData>()
        .map(|data| data.connection)
        .unwrap_or(ConnectionId(0))
}

impl SessionState {
    fn hyprland_mapping_manager_allowed(&self, connection: ConnectionId) -> bool {
        let total = self.hyprland_mapping.managers.len();
        let per_connection = self
            .hyprland_mapping
            .managers
            .iter()
            .filter(|manager| manager.connection == connection)
            .count();
        total < MAX_HYPRLAND_MAPPING_MANAGERS
            && per_connection < MAX_HYPRLAND_MAPPING_MANAGERS_PER_CONNECTION
    }

    fn hyprland_mapping_manager_handles_full(
        &self,
        manager_id: &ObjectId,
        connection: ConnectionId,
    ) -> bool {
        self.hyprland_mapping
            .managers
            .iter()
            .find(|manager| manager.id == *manager_id && manager.connection == connection)
            .map(|manager| manager.handles.len() >= MAX_HYPRLAND_MAPPING_HANDLES_PER_MANAGER)
            .unwrap_or(true)
    }

    fn hyprland_mapping_record_handle(
        &mut self,
        manager_id: &ObjectId,
        connection: ConnectionId,
        handle_id: ObjectId,
    ) {
        if let Some(manager) = self
            .hyprland_mapping
            .managers
            .iter_mut()
            .find(|manager| manager.id == *manager_id && manager.connection == connection)
        {
            if manager.handles.len() < MAX_HYPRLAND_MAPPING_HANDLES_PER_MANAGER {
                manager.handles.push(MappingHandleRecord { id: handle_id });
            }
        }
    }

    fn hyprland_mapping_remove_manager(&mut self, manager_id: &ObjectId, connection: ConnectionId) {
        self.hyprland_mapping
            .managers
            .retain(|manager| manager.id != *manager_id || manager.connection != connection);
    }

    fn hyprland_mapping_remove_handle(
        &mut self,
        manager_id: &ObjectId,
        connection: ConnectionId,
        handle_id: &ObjectId,
    ) {
        if let Some(manager) = self
            .hyprland_mapping
            .managers
            .iter_mut()
            .find(|manager| manager.id == *manager_id && manager.connection == connection)
        {
            manager.handles.retain(|record| record.id != *handle_id);
        }
    }

    pub(super) fn forget_hyprland_mapping_connection(&mut self, connection: ConnectionId) {
        self.hyprland_mapping
            .managers
            .retain(|manager| manager.connection != connection);
    }

    fn hyprland_mapping_window_id(
        &self,
        toplevel: &ZwlrForeignToplevelHandleV1,
        connection: ConnectionId,
    ) -> Option<u64> {
        let key = self.foreign_toplevel_handle_key(toplevel, connection)?;
        if !self.config.wm_enabled || !self.wm.contains(key) {
            return None;
        }
        let id = self.window_id_for(key)?;
        (id != 0).then_some(id)
    }
}

impl GlobalDispatch<HyprlandToplevelMappingManagerV1, (), SessionState> for SessionState {
    fn bind(
        state: &mut SessionState,
        _dh: &DisplayHandle,
        client: &Client,
        resource: New<HyprlandToplevelMappingManagerV1>,
        _global_data: &(),
        data_init: &mut DataInit<'_, SessionState>,
    ) {
        let connection = client_connection(client);
        let manager = data_init.init(resource, MappingManagerData { connection });
        if !manager.is_alive() {
            return;
        }
        if !state.hyprland_mapping_manager_allowed(connection) {
            manager.post_error(0u32, "hyprland toplevel mapping manager capacity exceeded");
            return;
        }
        state.hyprland_mapping.managers.push(MappingManagerRecord {
            id: manager.id(),
            connection,
            handles: Vec::new(),
        });
    }
}

impl Dispatch<HyprlandToplevelMappingManagerV1, MappingManagerData, SessionState> for SessionState {
    fn request(
        state: &mut SessionState,
        client: &Client,
        manager: &HyprlandToplevelMappingManagerV1,
        request: hyprland_toplevel_mapping_manager_v1::Request,
        data: &MappingManagerData,
        _dh: &DisplayHandle,
        data_init: &mut DataInit<'_, SessionState>,
    ) {
        match request {
            hyprland_toplevel_mapping_manager_v1::Request::GetWindowForToplevel {
                handle, ..
            } => {
                if state.hyprland_mapping_manager_handles_full(&manager.id(), data.connection) {
                    let _ = data_init.init(
                        handle,
                        MappingHandleData {
                            connection: data.connection,
                            manager_id: manager.id(),
                        },
                    );
                    manager.post_error(0u32, "hyprland toplevel mapping handle capacity exceeded");
                    return;
                }
                let mapping_handle = data_init.init(
                    handle,
                    MappingHandleData {
                        connection: data.connection,
                        manager_id: manager.id(),
                    },
                );
                state.hyprland_mapping_record_handle(
                    &manager.id(),
                    data.connection,
                    mapping_handle.id(),
                );
                // Pikes does not advertise ext-foreign-toplevel-list-v1, so
                // no ext toplevel can be resolved: emit the bounded failure.
                if mapping_handle.is_alive() {
                    mapping_handle.failed();
                }
            }
            hyprland_toplevel_mapping_manager_v1::Request::GetWindowForToplevelWlr {
                handle,
                toplevel,
            } => {
                if state.hyprland_mapping_manager_handles_full(&manager.id(), data.connection) {
                    let _ = data_init.init(
                        handle,
                        MappingHandleData {
                            connection: data.connection,
                            manager_id: manager.id(),
                        },
                    );
                    manager.post_error(0u32, "hyprland toplevel mapping handle capacity exceeded");
                    return;
                }
                let mapping_handle = data_init.init(
                    handle,
                    MappingHandleData {
                        connection: data.connection,
                        manager_id: manager.id(),
                    },
                );
                state.hyprland_mapping_record_handle(
                    &manager.id(),
                    data.connection,
                    mapping_handle.id(),
                );
                if !mapping_handle.is_alive() {
                    return;
                }
                let same_client = toplevel
                    .client()
                    .is_some_and(|owner| owner.id() == client.id());
                let window_id = if same_client && toplevel.is_alive() {
                    state.hyprland_mapping_window_id(&toplevel, data.connection)
                } else {
                    None
                };
                match window_id {
                    Some(id) => {
                        mapping_handle.window_address((id >> 32) as u32, id as u32);
                    }
                    None => mapping_handle.failed(),
                }
            }
            hyprland_toplevel_mapping_manager_v1::Request::Destroy => {
                state.hyprland_mapping_remove_manager(&manager.id(), data.connection);
            }
        }
    }

    fn destroyed(
        state: &mut SessionState,
        _client_id: ClientId,
        resource: &HyprlandToplevelMappingManagerV1,
        data: &MappingManagerData,
    ) {
        state.hyprland_mapping_remove_manager(&resource.id(), data.connection);
    }
}

impl Dispatch<HyprlandToplevelWindowMappingHandleV1, MappingHandleData, SessionState>
    for SessionState
{
    fn request(
        state: &mut SessionState,
        _client: &Client,
        handle: &HyprlandToplevelWindowMappingHandleV1,
        request: hyprland_toplevel_window_mapping_handle_v1::Request,
        data: &MappingHandleData,
        _dh: &DisplayHandle,
        _data_init: &mut DataInit<'_, SessionState>,
    ) {
        match request {
            hyprland_toplevel_window_mapping_handle_v1::Request::Destroy => {
                state.hyprland_mapping_remove_handle(
                    &data.manager_id,
                    data.connection,
                    &handle.id(),
                );
            }
        }
    }

    fn destroyed(
        state: &mut SessionState,
        _client_id: ClientId,
        resource: &HyprlandToplevelWindowMappingHandleV1,
        data: &MappingHandleData,
    ) {
        state.hyprland_mapping_remove_handle(&data.manager_id, data.connection, &resource.id());
    }
}
