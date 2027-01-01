//! Bounded authority support for `zwp_relative_pointer_manager_v1` (v1,
//! unstable relative-pointer protocol).
//!
//! The manager global is advertised at version 1 alongside the other authority
//! globals for the session's single synthetic `wl_seat`. `get_relative_pointer`
//! accepts a live `wl_pointer` object bound by the requesting connection (the
//! authority's own pointer records are the source of truth): a stale, foreign
//! or untracked pointer leaves the newly created relative-pointer object inert.
//! The protocol defines no error for an invalid pointer association, so no
//! misleading protocol error is posted. `relative_motion` is emitted only
//! while the pointer has focus.
//!
//! Semantics: relative motion is reported in the same dimension as
//! `wl_pointer.motion`, as the exact integer output-space delta
//! `(x' - x, y' - y)` of the authority pointer position before and after a
//! genuine pointer move. `dx_unaccel`/`dy_unaccel` equal `dx`/`dy` because
//! Pikes applies no pointer acceleration or normalization. The authority's
//! input state does not clamp pointer coordinates to the output bounds, so the
//! delta is the unclipped pointer movement. `utime_hi`/`utime_lo` carry the
//! session's monotonic clock in microseconds since session start (`started`),
//! never a fabricated wall-clock epoch.
//!
//! Events are delivered to engaged relative pointers whose connection owns the
//! post-move pointer focus and whose associated `wl_pointer` is still alive.
//! With no pointer focus (empty output or locked/unfocused seat) no event is
//! emitted. When a move transfers pointer focus between clients, the delta is
//! delivered only to the post-move focused client; on re-entry the client
//! receives the full delta from the previous pointer position. Target-bound
//! agent pointer moves only emit when the target connection equals the
//! post-move pointer-focus connection, so targeted motion never leaks to
//! another client.
//!
//! Compositor-initiated pointer warps (`omarchy-pointer-warp` /
//! `hl.dsp.cursor.move`) are not physical pointer motion and emit no relative
//! motion; their absolute `wl_pointer` events continue to flow unchanged.
//! Genuine authority pointer moves (hook `synthetic-pointer-move`, neutral
//! input-source `pointer-move` and authorized agent pointer moves) emit
//! relative motion. Pointer constraints, warps on constraint unlock, pointer
//! acceleration and raw-device deltas are not implemented or claimed.
//!
//! Bounds: at most `MAX_RELATIVE_POINTERS` (32) live relative pointers per
//! session and 8 per connection. A request beyond capacity leaves the newly
//! created object inert (its `destroy` still works) instead of accumulating
//! state. Relative `destroy`, resource destruction and client disconnect remove
//! tracking; stale or dead resources never panic or receive events. Manager
//! destroy is a valid no-op: manager objects hold no authority state and
//! existing relative pointers remain valid. Relative-pointer state is
//! authority-owned and survives presentation-worker replacement.

use smithay::reexports::wayland_server::backend::{ClientId, ObjectId};
use smithay::reexports::wayland_server::protocol::wl_pointer::WlPointer;
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource,
};
use wayland_protocols::wp::relative_pointer::zv1::server::zwp_relative_pointer_manager_v1::{
    self, ZwpRelativePointerManagerV1,
};
use wayland_protocols::wp::relative_pointer::zv1::server::zwp_relative_pointer_v1::{
    self, ZwpRelativePointerV1,
};

use super::SessionState;
use crate::core::ConnectionId;

pub(super) const RELATIVE_POINTER_MANAGER_VERSION: u32 = 1;
const MAX_RELATIVE_POINTERS: usize = 32;
const MAX_RELATIVE_POINTERS_PER_CONNECTION: usize = 8;

#[derive(Default)]
pub(crate) struct RelativePointerState {
    records: Vec<RelativePointerRecord>,
}

struct RelativePointerRecord {
    resource: ZwpRelativePointerV1,
    connection: ConnectionId,
    pointer_id: ObjectId,
}

impl RelativePointerState {
    pub(super) fn count(&self) -> usize {
        self.records.len()
    }
}

pub struct RelativePointerManagerData {
    connection: ConnectionId,
}

pub struct RelativePointerData {
    connection: ConnectionId,
}

impl std::fmt::Debug for RelativePointerManagerData {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("RelativePointerManagerData")
    }
}

impl std::fmt::Debug for RelativePointerData {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("RelativePointerData")
    }
}

pub(super) fn create_global(dh: &DisplayHandle) {
    let _ = dh.create_global::<SessionState, ZwpRelativePointerManagerV1, ()>(
        RELATIVE_POINTER_MANAGER_VERSION,
        (),
    );
}

connection_global_dispatch!(ZwpRelativePointerManagerV1, RelativePointerManagerData);

impl Dispatch<ZwpRelativePointerManagerV1, RelativePointerManagerData, SessionState>
    for SessionState
{
    fn request(
        state: &mut SessionState,
        client: &Client,
        _manager: &ZwpRelativePointerManagerV1,
        request: zwp_relative_pointer_manager_v1::Request,
        data: &RelativePointerManagerData,
        _dh: &DisplayHandle,
        data_init: &mut DataInit<'_, SessionState>,
    ) {
        match request {
            zwp_relative_pointer_manager_v1::Request::Destroy => {}
            zwp_relative_pointer_manager_v1::Request::GetRelativePointer { id, pointer } => {
                let relative = data_init.init(
                    id,
                    RelativePointerData {
                        connection: data.connection,
                    },
                );
                state.relative_pointer_request(relative, &pointer, client, data.connection);
            }
            _ => {}
        }
    }
}

impl Dispatch<ZwpRelativePointerV1, RelativePointerData, SessionState> for SessionState {
    fn request(
        state: &mut SessionState,
        _client: &Client,
        relative: &ZwpRelativePointerV1,
        request: zwp_relative_pointer_v1::Request,
        data: &RelativePointerData,
        _dh: &DisplayHandle,
        _data_init: &mut DataInit<'_, SessionState>,
    ) {
        if let zwp_relative_pointer_v1::Request::Destroy = request {
            state.relative_pointer_removed(&relative.id(), data.connection);
        }
    }

    fn destroyed(
        state: &mut SessionState,
        _client_id: ClientId,
        resource: &ZwpRelativePointerV1,
        data: &RelativePointerData,
    ) {
        state.relative_pointer_removed(&resource.id(), data.connection);
    }
}

impl SessionState {
    fn relative_pointer_removed(&mut self, relative_id: &ObjectId, connection: ConnectionId) {
        self.relative_pointer.records.retain(|record| {
            !(record.connection == connection && record.resource.id() == *relative_id)
        });
    }

    pub(super) fn forget_relative_pointer_connection(&mut self, connection: ConnectionId) {
        if self.relative_pointer.records.is_empty() {
            return;
        }
        self.relative_pointer
            .records
            .retain(|record| record.connection != connection);
    }

    fn relative_pointer_request(
        &mut self,
        relative: ZwpRelativePointerV1,
        pointer: &WlPointer,
        client: &Client,
        connection: ConnectionId,
    ) {
        if !relative.is_alive() || !pointer.is_alive() {
            return;
        }
        if !pointer
            .client()
            .is_some_and(|owner| owner.id() == client.id())
        {
            return;
        }
        if !self
            .pointers
            .iter()
            .any(|record| record.id == pointer.id() && record.connection == connection)
        {
            return;
        }
        let total = self.relative_pointer.records.len();
        let per_connection = self
            .relative_pointer
            .records
            .iter()
            .filter(|record| record.connection == connection)
            .count();
        if total >= MAX_RELATIVE_POINTERS || per_connection >= MAX_RELATIVE_POINTERS_PER_CONNECTION
        {
            return;
        }
        self.relative_pointer.records.push(RelativePointerRecord {
            resource: relative,
            connection,
            pointer_id: pointer.id(),
        });
    }

    pub(super) fn emit_relative_motion(&mut self, dx: i32, dy: i32, target: Option<ConnectionId>) {
        if (dx == 0 && dy == 0) || self.relative_pointer.records.is_empty() {
            return;
        }
        let Some(focus) = self.input.pointer_focus() else {
            return;
        };
        if target.is_some_and(|target| target != focus.connection) {
            return;
        }
        let us = self.started.elapsed().as_micros() as u64;
        let utime_hi = (us >> 32) as u32;
        let utime_lo = us as u32;
        let dx = f64::from(dx);
        let dy = f64::from(dy);
        let pointers = &self.pointers;
        let resources: Vec<ZwpRelativePointerV1> = self
            .relative_pointer
            .records
            .iter()
            .filter(|record| {
                record.connection == focus.connection
                    && record.resource.is_alive()
                    && pointers.iter().any(|pointer| {
                        pointer.id == record.pointer_id
                            && pointer.connection == record.connection
                            && pointer.pointer.is_alive()
                    })
            })
            .map(|record| record.resource.clone())
            .collect();
        for resource in resources {
            resource.relative_motion(utime_hi, utime_lo, dx, dy, dx, dy);
        }
    }
}
