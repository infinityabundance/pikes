//! Wayland protocol handler wiring for the session authority.
//!
//! Smithay provides wl_compositor/wl_surface, wl_shm and wl_output semantics.
//! The minimal xdg-shell subset (xdg_wm_base v1, xdg_surface, xdg_toplevel)
//! is implemented directly with wayland-protocols so the M0 slice does not
//! pull in Smithay's full seat/input stack.

use smithay::output::Output;
use smithay::reexports::wayland_server::protocol::{wl_buffer, wl_output, wl_surface};
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource,
};
use smithay::wayland::buffer::BufferHandler;
use smithay::wayland::compositor::{
    give_role, CompositorClientState, CompositorHandler, CompositorState,
};
use smithay::wayland::output::OutputHandler;
use smithay::wayland::shm::{ShmHandler, ShmState};
use wayland_protocols::xdg::shell::server::xdg_positioner::{self, XdgPositioner};
use wayland_protocols::xdg::shell::server::xdg_surface::{self, XdgSurface};
use wayland_protocols::xdg::shell::server::xdg_toplevel::XdgToplevel;
use wayland_protocols::xdg::shell::server::xdg_wm_base::{self, XdgWmBase};

use super::{PikesClientData, SessionState, XdgSurfaceRecord};
use crate::core::SurfaceKey;

impl CompositorHandler for SessionState {
    fn compositor_state(&mut self) -> &mut CompositorState {
        &mut self.compositor_state
    }

    fn client_compositor_state<'a>(&self, client: &'a Client) -> &'a CompositorClientState {
        match client.get_data::<PikesClientData>() {
            Some(data) => &data.compositor_state,
            None => unreachable!("every accepted client carries PikesClientData"),
        }
    }

    fn new_surface(&mut self, surface: &wl_surface::WlSurface) {
        let Some(client) = surface.client() else {
            return;
        };
        let Some(data) = client.get_data::<PikesClientData>() else {
            return;
        };
        let connection = data.connection;
        let surface_number = self.next_surface_id;
        self.next_surface_id = self.next_surface_id.saturating_add(1);
        let key = SurfaceKey {
            connection,
            surface: surface_number,
        };
        self.surface_keys.insert(surface.id(), key);
        self.surfaces.insert(key, surface.clone());
    }

    fn commit(&mut self, surface: &wl_surface::WlSurface) {
        self.on_commit(surface);
    }

    fn destroyed(&mut self, surface: &wl_surface::WlSurface) {
        if let Some(key) = self.surface_keys.get(&surface.id()).copied() {
            self.remove_surface_key(key);
        }
    }
}

impl ShmHandler for SessionState {
    fn shm_state(&self) -> &ShmState {
        &self.shm_state
    }
}

impl BufferHandler for SessionState {
    fn buffer_destroyed(&mut self, _buffer: &wl_buffer::WlBuffer) {}
}

impl OutputHandler for SessionState {
    fn output_bound(&mut self, _output: Output, _wl_output: wl_output::WlOutput) {}
}

/*
 * Minimal xdg-shell v1 subset.
 */

pub struct XdgWmBaseData;

pub struct XdgSurfaceData {
    pub wl_surface: wl_surface::WlSurface,
    pub wm_base: XdgWmBase,
}

pub struct XdgToplevelData {
    pub wl_surface: wl_surface::WlSurface,
}

impl GlobalDispatch<XdgWmBase, (), SessionState> for SessionState {
    fn bind(
        _state: &mut SessionState,
        _dh: &DisplayHandle,
        _client: &Client,
        resource: New<XdgWmBase>,
        _global_data: &(),
        data_init: &mut DataInit<'_, SessionState>,
    ) {
        data_init.init(resource, XdgWmBaseData);
    }
}

impl Dispatch<XdgWmBase, XdgWmBaseData, SessionState> for SessionState {
    fn request(
        _state: &mut SessionState,
        _client: &Client,
        wm_base: &XdgWmBase,
        request: xdg_wm_base::Request,
        _data: &XdgWmBaseData,
        _dh: &DisplayHandle,
        data_init: &mut DataInit<'_, SessionState>,
    ) {
        match request {
            xdg_wm_base::Request::Destroy => {}
            xdg_wm_base::Request::CreatePositioner { id } => {
                data_init.init(id, ());
            }
            xdg_wm_base::Request::GetXdgSurface { id, surface } => {
                data_init.init(
                    id,
                    XdgSurfaceData {
                        wl_surface: surface,
                        wm_base: wm_base.clone(),
                    },
                );
            }
            xdg_wm_base::Request::Pong { serial: _ } => {}
            _ => {}
        }
    }
}

impl Dispatch<XdgPositioner, (), SessionState> for SessionState {
    fn request(
        _state: &mut SessionState,
        _client: &Client,
        _positioner: &XdgPositioner,
        _request: xdg_positioner::Request,
        _data: &(),
        _dh: &DisplayHandle,
        _data_init: &mut DataInit<'_, SessionState>,
    ) {
    }
}

impl Dispatch<XdgSurface, XdgSurfaceData, SessionState> for SessionState {
    fn request(
        state: &mut SessionState,
        _client: &Client,
        xdg_surface: &XdgSurface,
        request: xdg_surface::Request,
        data: &XdgSurfaceData,
        _dh: &DisplayHandle,
        data_init: &mut DataInit<'_, SessionState>,
    ) {
        match request {
            xdg_surface::Request::Destroy => {
                if state.xdg_records.remove(&data.wl_surface.id()).is_some() {
                    xdg_surface.post_error(
                        xdg_surface::Error::DefunctRoleObject,
                        "xdg_surface destroyed before its toplevel role",
                    );
                }
            }
            xdg_surface::Request::GetToplevel { id } => {
                if give_role(&data.wl_surface, "xdg_toplevel").is_err() {
                    data.wm_base
                        .post_error(xdg_wm_base::Error::Role, "surface already has a role");
                    return;
                }
                let toplevel = data_init.init(
                    id,
                    XdgToplevelData {
                        wl_surface: data.wl_surface.clone(),
                    },
                );
                state.xdg_records.insert(
                    data.wl_surface.id(),
                    XdgSurfaceRecord {
                        xdg_surface: xdg_surface.clone(),
                        toplevel,
                        initial_configure_sent: false,
                        serial: 0,
                        acked_serial: None,
                    },
                );
            }
            xdg_surface::Request::GetPopup { .. } => {
                // Popups are outside the M0 slice; reject explicitly rather
                // than pretending to configure an unsupported surface.
                data.wm_base.post_error(
                    xdg_wm_base::Error::InvalidSurfaceState,
                    "popups unsupported in M0",
                );
            }
            xdg_surface::Request::SetWindowGeometry { .. } => {}
            xdg_surface::Request::AckConfigure { serial } => {
                if let Some(record) = state.xdg_records.get_mut(&data.wl_surface.id()) {
                    if serial == record.serial {
                        record.acked_serial = Some(serial);
                    }
                }
            }
            _ => {}
        }
    }

    fn destroyed(
        state: &mut SessionState,
        _client_id: smithay::reexports::wayland_server::backend::ClientId,
        _resource: &XdgSurface,
        data: &XdgSurfaceData,
    ) {
        state.xdg_records.remove(&data.wl_surface.id());
    }
}

impl Dispatch<XdgToplevel, XdgToplevelData, SessionState> for SessionState {
    fn request(
        state: &mut SessionState,
        _client: &Client,
        _toplevel: &XdgToplevel,
        request: wayland_protocols::xdg::shell::server::xdg_toplevel::Request,
        data: &XdgToplevelData,
        _dh: &DisplayHandle,
        _data_init: &mut DataInit<'_, SessionState>,
    ) {
        // Title, app_id, window menu, move/resize and state requests are
        // accepted but not acted on in M0. Destruction removes the record.
        if matches!(
            request,
            wayland_protocols::xdg::shell::server::xdg_toplevel::Request::Destroy
        ) {
            state.xdg_records.remove(&data.wl_surface.id());
        }
    }
}

impl std::fmt::Debug for XdgWmBaseData {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("XdgWmBaseData")
    }
}

impl std::fmt::Debug for XdgSurfaceData {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("XdgSurfaceData")
    }
}

impl std::fmt::Debug for XdgToplevelData {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("XdgToplevelData")
    }
}

// The `Serial` import is kept for the popup/input extensions that follow in
// later milestones; silence the unused import until then.

smithay::delegate_compositor!(SessionState);
smithay::delegate_shm!(SessionState);
smithay::delegate_output!(SessionState);
