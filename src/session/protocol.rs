use crate::RetainCompact;
use smithay::reexports::wayland_protocols_wlr::layer_shell::v1::server::zwlr_layer_surface_v1::{
    self, ZwlrLayerSurfaceV1,
};
use smithay::reexports::wayland_server::backend::ObjectId;
use smithay::reexports::wayland_server::{Client, Resource};
use wayland_protocols::xdg::shell::server::xdg_surface::{self, XdgSurface};
use wayland_protocols::xdg::shell::server::xdg_wm_base::{self, XdgWmBase};

use crate::core::{ConnectionId, SurfaceKey};

/// Bound a client-supplied label for authority storage: drop control
/// characters (no terminal/log injection) and truncate on a UTF-8 boundary to
/// at most `max_bytes`.
#[inline(never)]
pub(crate) fn bounded_label(input: &str, max_bytes: usize) -> String {
    let mut out = String::new();
    for ch in input.chars() {
        if out.len() + ch.len_utf8() > max_bytes {
            break;
        }
        if ch.is_control() {
            continue;
        }
        out.push(ch);
    }
    out
}

/// Post the protocol-defined `InvalidSurfaceState` error on a layer surface.
pub(crate) fn layer_invalid_state(layer_surface: &ZwlrLayerSurfaceV1, message: &str) {
    layer_surface.post_error(zwlr_layer_surface_v1::Error::InvalidSurfaceState, message);
}

pub(crate) fn layer_invalid_size(layer_surface: &ZwlrLayerSurfaceV1, message: &str) {
    layer_surface.post_error(zwlr_layer_surface_v1::Error::InvalidSize, message);
}

pub(crate) fn xdg_unconfigured(surface: &XdgSurface, message: &str) {
    surface.post_error(xdg_surface::Error::UnconfiguredBuffer, message);
}

pub(crate) fn xdg_not_constructed(surface: &XdgSurface, message: &str) {
    surface.post_error(xdg_surface::Error::NotConstructed, message);
}

pub(crate) fn xdg_invalid_size(surface: &XdgSurface, message: &str) {
    surface.post_error(xdg_surface::Error::InvalidSize, message);
}

pub(crate) fn xdg_invalid_popup_parent(wm_base: &XdgWmBase, message: &str) {
    wm_base.post_error(xdg_wm_base::Error::InvalidPopupParent, message);
}

macro_rules! write_field {
    ($out:expr, $name:literal, $value:expr) => {
        write_field_value(&mut $out, $name, &$value);
    };
}

/// True when a protocol resource is alive and owned by the requesting client.
#[inline(never)]
pub(crate) fn resource_alive_for_client<R: Resource>(resource: &R, client: &Client) -> bool {
    resource.is_alive()
        && resource
            .client()
            .is_some_and(|owner| owner.id() == client.id())
}

/// Protocol object user data that only records the owning connection.
pub(crate) struct ConnectionData {
    pub(crate) connection: ConnectionId,
}

/// Initialize a per-connection protocol data object.
macro_rules! init_connection_data {
    ($data_init:ident, $id:expr, $connection:expr) => {
        $data_init.init(
            $id,
            $crate::session::ConnectionData {
                connection: $connection,
            },
        )
    };
}

/// Register a manager global that records the binding connection and runs its
/// liveness-guarded bind body.
macro_rules! manager_global {
    (
        $interface:ty,
        |$state:ident, $client:ident, $resource:ident, $manager:ident, $connection:ident|
        $body:block $(,)?
    ) => {
        impl GlobalDispatch<$interface, (), SessionState> for SessionState {
            fn bind(
                $state: &mut SessionState,
                _dh: &DisplayHandle,
                $client: &Client,
                $resource: New<$interface>,
                _global_data: &(),
                data_init: &mut DataInit<'_, SessionState>,
            ) {
                let $connection = $crate::session::window_identity::client_connection($client);
                let $manager = init_connection_data!(data_init, $resource, $connection);
                if !$manager.is_alive() {
                    return;
                }
                $body
            }
        }
    };
}

/// Register a manager global whose bind enforces session-wide and
/// per-connection capacity, posts the capacity error, and records the manager.
macro_rules! bounded_manager_global {
    (
        $interface:ty,
        $field:ident, $records:ident, $record:ident,
        $max:expr, $max_per:expr, $error:expr, $message:expr $(, $extra:ident: $value:expr)* $(,)?
    ) => {
        manager_global!(
            $interface,
            |state, _client, resource, manager, connection| {
                if !connection_capacity_allowed(
                    state.$field.$records.iter(),
                    connection,
                    $max,
                    $max_per,
                ) {
                    manager.post_error($error, $message);
                    return;
                }
                state.$field.$records.push($record {
                    id: manager.id(),
                    connection,
                    $($extra: $value,)*
                });
            }
        );
    };
}

/// Generate the server-side protocol module for a repository XML file.
macro_rules! scanned_protocol_module {
    (
        $xml:literal,
        [$($server_extra:item)*],
        [$($iface_extra:item)*]
    ) => {
        mod generated {
            #![allow(dead_code, non_camel_case_types, unused_unsafe, unused_variables)]
            #![allow(non_upper_case_globals, non_snake_case, unused_imports)]
            #![allow(missing_docs, clippy::all)]

            pub mod server {
                $($server_extra)*
                use wayland_server;
                use wayland_server::protocol::*;

                pub mod __interfaces {
                    $($iface_extra)*
                    use wayland_server::backend as wayland_backend;
                    use wayland_server::protocol::__interfaces::*;

                    wayland_scanner::generate_interfaces!($xml);
                }
                use self::__interfaces::*;

                wayland_scanner::generate_server_code!($xml);
            }
        }
    };
}

/// Register a global whose manager object carries only a unit data marker.
macro_rules! unit_global_dispatch {
    ($interface:ty, $data:expr) => {
        impl GlobalDispatch<$interface, (), SessionState> for SessionState {
            fn bind(
                _state: &mut SessionState,
                _dh: &DisplayHandle,
                _client: &Client,
                resource: New<$interface>,
                _global_data: &(),
                data_init: &mut DataInit<'_, SessionState>,
            ) {
                data_init.init(resource, $data);
            }
        }
    };
}

/// Register a global whose manager object records the binding connection.
macro_rules! connection_global_dispatch {
    ($interface:ty) => {
        impl GlobalDispatch<$interface, (), SessionState> for SessionState {
            fn bind(
                _state: &mut SessionState,
                _dh: &DisplayHandle,
                client: &Client,
                resource: New<$interface>,
                _global_data: &(),
                data_init: &mut DataInit<'_, SessionState>,
            ) {
                init_connection_data!(
                    data_init,
                    resource,
                    $crate::session::window_identity::client_connection(client)
                );
            }
        }
    };
}

/// Dispatch a per-surface manager `get_*` request over `SurfaceObjectTable`:
/// validate the live same-connection surface, attach the new object, report a
/// duplicate on the manager and run an optional attach hook. Invalid surfaces
/// leave the object inert; over-limit creations are inert.
macro_rules! surface_object_manager_dispatch {
    (
        $manager:ty, $module:ident, $get:ident, $field:ident,
        $error:expr, $message:expr,
        |$object:ident| $on_attached:block $(,)?
    ) => {
        dispatch_request!(
            $manager,
            $module::Request,
            super::ConnectionData,
            |state, client, manager, request, data, _dh, data_init| {
                let $module::Request::$get { id, surface } = request else {
                    return;
                };
                let object = init_connection_data!(data_init, id, data.connection);
                if !object.is_alive() {
                    return;
                }
                let Some(key) = state.client_surface_key(&surface, client, data.connection) else {
                    return;
                };
                match state
                    .$field
                    .records
                    .attach(data.connection, key, object.id())
                {
                    SurfaceAttach::Duplicate => {
                        if manager.is_alive() {
                            manager.post_error($error, $message);
                        }
                    }
                    SurfaceAttach::Attached => {
                        let $object = &object;
                        $on_attached
                    }
                    SurfaceAttach::Inert => {}
                }
            }
        );
    };
}

/// Dispatch a resource whose only request is `destroy` and whose removal is
/// keyed by `(object id, connection)`.
macro_rules! destroy_dispatch {
    ($interface:ty, $module:ident, $data:ty, $removed:ident) => {
        dispatch_request_destroyed!(
            $interface,
            $module::Request,
            $data,
            |state, _client, resource, request, data, _dh, _data_init| {
                #[allow(unreachable_patterns)]
                match request {
                    $module::Request::Destroy => {
                        state.$removed(&resource.id(), data.connection);
                    }
                    _ => {}
                }
            },
            |state, _client_id, resource, data| {
                state.$removed(&resource.id(), data.connection);
            }
        );
    };
}

/// Generate a resource `Dispatch` impl with the authority handler signature.
macro_rules! dispatch_request {
    (
        $interface:ty, $request:ty, $data:ty,
        |$state:ident, $client:ident, $resource:ident, $request_binding:ident, $data_binding:ident, $dh:ident, $data_init:ident|
        $body:block $(,)?
    ) => {
        impl Dispatch<$interface, $data, SessionState> for SessionState {
            fn request(
                $state: &mut SessionState,
                $client: &Client,
                $resource: &$interface,
                $request_binding: $request,
                $data_binding: &$data,
                $dh: &DisplayHandle,
                $data_init: &mut DataInit<'_, SessionState>,
            ) $body
        }
    };
}

/// Same as [`dispatch_request!`] plus a standard `destroyed` handler.
macro_rules! dispatch_request_destroyed {
    (
        $interface:ty, $request:ty, $data:ty,
        |$state:ident, $client:ident, $resource:ident, $request_binding:ident, $data_binding:ident, $dh:ident, $data_init:ident|
        $body:block,
        |$dstate:ident, $dclient:ident, $dresource:ident, $ddata:ident| $destroyed:block $(,)?
    ) => {
        impl Dispatch<$interface, $data, SessionState> for SessionState {
            fn request(
                $state: &mut SessionState,
                $client: &Client,
                $resource: &$interface,
                $request_binding: $request,
                $data_binding: &$data,
                $dh: &DisplayHandle,
                $data_init: &mut DataInit<'_, SessionState>,
            ) $body

            fn destroyed(
                $dstate: &mut SessionState,
                $dclient: smithay::reexports::wayland_server::backend::ClientId,
                $dresource: &$interface,
                $ddata: &$data,
            ) $destroyed
        }
    };
}

/// Register one versioned authority global on a display handle.
macro_rules! authority_global_expr {
    ($dh:expr, $interface:ty, $version:expr) => {
        let _ = $dh.create_global::<SessionState, $interface, ()>($version, ());
    };
}

/// Register one versioned authority global.
macro_rules! authority_global {
    ($interface:ty, $version:expr) => {
        pub(super) fn create_global(dh: &DisplayHandle) {
            authority_global_expr!(dh, $interface, $version);
        }
    };
}

/// Protocol record owned by one accepted client connection.
pub(crate) trait ConnectionOwned {
    fn connection(&self) -> ConnectionId;
}

macro_rules! connection_owned {
    ($($ty:ty),* $(,)?) => {
        $(impl $crate::session::ConnectionOwned for $ty {
            fn connection(&self) -> $crate::core::ConnectionId {
                self.connection
            }
        })*
    };
}

/// Saturating increment of a bounded authority counter.
pub(crate) fn bump(counter: &mut u64, by: u64) {
    *counter = counter.saturating_add(by);
}

/// True when `records` is below both the session-wide and per-connection
/// protocol object bounds.
pub(crate) fn connection_capacity_allowed<'a, T: ConnectionOwned + 'a>(
    records: impl Iterator<Item = &'a T>,
    connection: ConnectionId,
    max_total: usize,
    max_per_connection: usize,
) -> bool {
    let mut total = 0usize;
    let mut per_connection = 0usize;
    for record in records {
        total += 1;
        if record.connection() == connection {
            per_connection += 1;
        }
    }
    total < max_total && per_connection < max_per_connection
}

/// Drop every record owned by `connection` (no-op when none match).
pub(crate) fn retain_other_connections<T: ConnectionOwned>(
    records: &mut Vec<T>,
    connection: ConnectionId,
) {
    records.retain_compact(|record| record.connection() != connection);
}

/// Outcome of attaching a per-surface protocol object.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SurfaceAttach {
    Attached,
    Duplicate,
    Inert,
}

/// Outcome of locating a per-surface protocol object by id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SurfaceLookup {
    Live(usize),
    DeadSurface,
    Missing,
}

/// One live per-surface protocol object with double-buffered state `T`.
pub(crate) struct SurfaceObject<T: Copy + PartialEq> {
    pub(crate) connection: ConnectionId,
    pub(crate) surface: SurfaceKey,
    pub(crate) object: Option<ObjectId>,
    pub(crate) surface_live: bool,
    pub(crate) pending: T,
    pub(crate) committed: T,
}

impl<T: Copy + PartialEq> ConnectionOwned for SurfaceObject<T> {
    fn connection(&self) -> ConnectionId {
        self.connection
    }
}

/// Session-wide and per-connection bound for one per-surface protocol table.
pub(crate) const MAX_SURFACE_OBJECT_RECORDS: usize = 32;
pub(crate) const MAX_SURFACE_OBJECT_RECORDS_PER_CONNECTION: usize = 8;

/// Bounded table of at most one live object per live surface (plus
/// destroyed-surface tombstones until the owning object is destroyed).
pub(crate) struct SurfaceObjectTable<T: Copy + PartialEq> {
    pub(crate) entries: Vec<SurfaceObject<T>>,
    default: T,
}

impl<T: Copy + PartialEq + Default> Default for SurfaceObjectTable<T> {
    fn default() -> Self {
        Self::new(T::default())
    }
}

impl<T: Copy + PartialEq> SurfaceObjectTable<T> {
    pub(crate) fn new(default: T) -> Self {
        Self {
            entries: Vec::new(),
            default,
        }
    }

    pub(crate) fn live_index(&self, surface: SurfaceKey) -> Option<usize> {
        self.entries
            .iter()
            .position(|entry| entry.surface_live && entry.surface == surface)
    }

    pub(crate) fn attach(
        &mut self,
        connection: ConnectionId,
        surface: SurfaceKey,
        object: ObjectId,
    ) -> SurfaceAttach {
        let live = self.live_index(surface);
        if live.is_some_and(|index| self.entries[index].object.is_some()) {
            return SurfaceAttach::Duplicate;
        }
        if !connection_capacity_allowed(
            self.entries.iter(),
            connection,
            MAX_SURFACE_OBJECT_RECORDS,
            MAX_SURFACE_OBJECT_RECORDS_PER_CONNECTION,
        ) {
            return SurfaceAttach::Inert;
        }
        match live {
            Some(index) => self.entries[index].object = Some(object),
            None => self.entries.push(SurfaceObject {
                connection,
                surface,
                object: Some(object),
                surface_live: true,
                pending: self.default,
                committed: self.default,
            }),
        }
        SurfaceAttach::Attached
    }

    pub(crate) fn locate(&mut self, connection: ConnectionId, object: &ObjectId) -> SurfaceLookup {
        let Some(index) = self.entries.iter().position(|entry| {
            entry.connection == connection && entry.object.as_ref() == Some(object)
        }) else {
            return SurfaceLookup::Missing;
        };
        if !self.entries[index].surface_live {
            return SurfaceLookup::DeadSurface;
        }
        SurfaceLookup::Live(index)
    }

    /// Remove the object association from index, restoring the default pending
    /// value (applied on the next commit), and drop an empty default record.
    pub(crate) fn detach(&mut self, index: usize) {
        let default = self.default;
        let entry = &mut self.entries[index];
        entry.object = None;
        entry.pending = default;
        self.trim(index);
    }

    /// Drop an object-less record whose committed state is the default.
    pub(crate) fn trim(&mut self, index: usize) {
        let entry = &self.entries[index];
        if entry.object.is_none() && entry.committed == self.default {
            self.entries.remove(index);
        }
    }

    pub(crate) fn committed(&self, surface: SurfaceKey) -> T {
        self.live_index(surface)
            .map_or(self.default, |index| self.entries[index].committed)
    }

    pub(crate) fn forget_surface(&mut self, surface: SurfaceKey) {
        let default = self.default;
        for entry in &mut self.entries {
            if entry.surface_live && entry.surface == surface {
                entry.surface_live = false;
                entry.pending = default;
                entry.committed = default;
            }
        }
        self.entries
            .retain_compact(|entry| entry.surface_live || entry.object.is_some());
    }

    pub(crate) fn forget_object(&mut self, connection: ConnectionId, object: &ObjectId) {
        self.entries.retain_compact(|entry| {
            !(entry.connection == connection && entry.object.as_ref() == Some(object))
        });
    }

    pub(crate) fn forget_connection(&mut self, connection: ConnectionId) {
        retain_other_connections(&mut self.entries, connection);
    }

    /// Destroy semantics shared by per-surface protocols: detach a live
    /// object, forget a dead-surface tombstone, or ignore a stale object.
    pub(crate) fn destroy_located(&mut self, connection: ConnectionId, object: &ObjectId) {
        match self.locate(connection, object) {
            SurfaceLookup::Live(index) => self.detach(index),
            SurfaceLookup::DeadSurface => self.forget_object(connection, object),
            SurfaceLookup::Missing => {}
        }
    }
}
