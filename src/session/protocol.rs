use crate::RetainCompact;
use smithay::reexports::wayland_server::{Client, Resource};

use crate::core::ConnectionId;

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
