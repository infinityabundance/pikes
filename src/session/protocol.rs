use crate::core::ConnectionId;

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
    ($interface:ty, $data:ident) => {
        impl GlobalDispatch<$interface, (), SessionState> for SessionState {
            fn bind(
                _state: &mut SessionState,
                _dh: &DisplayHandle,
                client: &Client,
                resource: New<$interface>,
                _global_data: &(),
                data_init: &mut DataInit<'_, SessionState>,
            ) {
                data_init.init(
                    resource,
                    $data {
                        connection: $crate::session::window_identity::client_connection(client),
                    },
                );
            }
        }
    };
}

macro_rules! debug_data {
    ($($ty:ty => $name:expr),* $(,)?) => {
        $(impl std::fmt::Debug for $ty {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str($name)
            }
        })*
    };
}

/// Dispatch a resource whose only request is `destroy` and whose removal is
/// keyed by `(object id, connection)`.
macro_rules! destroy_dispatch {
    ($interface:ty, $module:ident, $data:ty, $removed:ident) => {
        impl Dispatch<$interface, $data, SessionState> for SessionState {
            fn request(
                state: &mut SessionState,
                _client: &Client,
                resource: &$interface,
                request: $module::Request,
                data: &$data,
                _dh: &DisplayHandle,
                _data_init: &mut DataInit<'_, SessionState>,
            ) {
                #[allow(unreachable_patterns)]
                match request {
                    $module::Request::Destroy => {
                        state.$removed(&resource.id(), data.connection);
                    }
                    _ => {}
                }
            }

            fn destroyed(
                state: &mut SessionState,
                _client_id: smithay::reexports::wayland_server::backend::ClientId,
                resource: &$interface,
                data: &$data,
            ) {
                state.$removed(&resource.id(), data.connection);
            }
        }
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

/// Register one versioned authority global.
macro_rules! authority_global {
    ($interface:ty, $version:expr) => {
        pub(super) fn create_global(dh: &DisplayHandle) {
            let _ = dh.create_global::<SessionState, $interface, ()>($version, ());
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
    records.retain(|record| record.connection() != connection);
}
