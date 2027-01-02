//! Bounded authority support for `zwlr_output_manager_v1` (v4, wlroots
//! output-management unstable v1; pinned Hyprland 0.57.2 advertises v4).
//!
//! Pikes has one fixed headless output (`HEADLESS-1`), one mode
//! `(output_width, output_height) @ 60_000 mHz` (preferred), transform
//! `Normal`, scale `1.0` (fixed `256`), position `(0, 0)`, adaptive sync
//! disabled and no output state changes (no hotplug, mode switch, disable or
//! reconfigure). Binding the manager creates one head and one mode resource,
//! sends the complete deterministic property sequence and ends with
//! `done(1)`. The serial is fixed at `1`; any configuration created with a
//! different serial is stale and answered with `cancelled`. `physical_size` is
//! omitted because the output physical size is unknown `(0, 0)`;
//! `serial_number` is omitted because `wl_output` has no serial number. Head
//! `make`/`model` are sent for manager version >= 2 and `adaptive_sync` for
//! version >= 4.
//!
//! Configurations never mutate output state. `apply` and `test` validate the
//! requested configuration against the fixed current state and answer
//! `succeeded` only for a truthful no-op equal to the current configuration
//! (head enabled, current or equivalent custom mode, position `(0, 0)`,
//! `Normal` transform, scale `1.0`, adaptive sync disabled); every other valid
//! request answers `failed`, and disabling the only output always fails. No
//! head, mode, done or scene event follows a configuration response because
//! nothing changed.
//!
//! Protocol errors are posted on the offending resource: configuration
//! `already_configured_head`, `unconfigured_head`, `already_used`; head
//! configuration `already_set`, `invalid_mode` (mode must be this head's live
//! mode), `invalid_custom_mode` (non-positive size or negative refresh),
//! `invalid_transform` (unknown `wl_output.transform`), `invalid_scale`
//! (non-positive fixed value) and `invalid_adaptive_sync_state` (unknown
//! enum). Setting mode and custom mode both counts as setting the same
//! property twice. A configuration-head request after `apply`/`test` posts
//! `already_used` on the configuration. An unknown or foreign head in
//! `enable_head`/`disable_head` leaves the new object inert and the head
//! unconfigured (the protocol defines no error for it).
//!
//! Manager `stop` removes the manager and its configurations, sends `finished`
//! to the live, unreleased mode then head resources, then `finished` to the
//! manager; later requests are impossible because the manager object is
//! destroyed, and rebinding works. Bounds: at most 32 managers / 8 per
//! connection and 32 configurations / 8 per connection; each live manager has
//! one head and one mode, each live configuration at most one configuration
//! head. An over-limit manager bind stays inert without head/mode events and
//! sends `finished` on its first request (`stop` or `create_configuration`,
//! after initializing the requested configuration so the new object stays
//! valid). Over-limit configurations stay inert and answer `failed` on
//! `apply`/`test`. Configuration destroy and client disconnect drop records
//! silently; a configuration destroy also drops its configuration-head record
//! (the child server object is left inert until release/disconnect because the
//! safe server API has no individual resource destroy).

use smithay::reexports::wayland_protocols_wlr::output_management::v1::server::*;
use smithay::reexports::wayland_server::protocol::wl_output;
use smithay::reexports::wayland_server::{DataInit, Dispatch, GlobalDispatch, New};

use super::*;

type Head = zwlr_output_head_v1::ZwlrOutputHeadV1;
type Manager = zwlr_output_manager_v1::ZwlrOutputManagerV1;
type Mode = zwlr_output_mode_v1::ZwlrOutputModeV1;
type Herr = zwlr_output_configuration_head_v1::Error;
type Cerr = zwlr_output_configuration_v1::Error;
type Req = zwlr_output_configuration_head_v1::Request;
type Bounds = (usize, usize);
type PropertyResult<T> = Result<T, (Herr, &'static str)>;

pub(super) const OUTPUT_MANAGER_VERSION: u32 = 4;

#[derive(Default)]
pub(crate) struct OutputManagerState {
    managers: Vec<ManagerRecord>,
    configs: Vec<ConfigRecord>,
}

// Fields: connection, manager, head and mode.
struct ManagerRecord(ConnectionId, Manager, Head, Mode);

impl ConnectionOwned for ManagerRecord {
    fn connection(&self) -> ConnectionId {
        self.0
    }
}

struct ConfigRecord {
    connection: ConnectionId,
    manager: ObjectId,
    /// Manager head and mode object ids.
    target: (ObjectId, ObjectId),
    res: zwlr_output_configuration_v1::ZwlrOutputConfigurationV1,
    /// `None` once applied or tested.
    serial: Option<u32>,
    /// `None` unconfigured, `Some(None)` disabled, `Some(Some(id))` enabled.
    head_cfg: Option<Option<ObjectId>>,
    /// Property-set bits 1, 2, 4, 8, 16 and bit 64 for an unsupported property.
    mask: u8,
}

connection_owned!(ConfigRecord);

authority_global!(Manager, OUTPUT_MANAGER_VERSION);

macro_rules! no_requests {
    ($interface:ty, $request:ty) => {
        dispatch_request!(
            $interface,
            $request,
            super::ConnectionData,
            |_s, _c, _r, _q, _d, _h, _di| {}
        );
    };
}

fn capacity<T: ConnectionOwned>(records: &[T], connection: ConnectionId, bounds: Bounds) -> bool {
    connection_capacity_allowed(records.iter(), connection, bounds.0, bounds.1)
}

impl GlobalDispatch<Manager, (), SessionState> for SessionState {
    fn bind(
        state: &mut SessionState,
        d: &DisplayHandle,
        cl: &Client,
        resource: New<Manager>,
        _global_data: &(),
        di: &mut DataInit<'_, SessionState>,
    ) {
        type D = ConnectionData;
        type S = SessionState;
        let c = super::window_identity::client_connection(cl);
        let manager = di.init(resource, D { connection: c });
        if !manager.is_alive() || !capacity(&state.output_manager.managers, c, (32, 8)) {
            return;
        }
        let v = manager.version().min(OUTPUT_MANAGER_VERSION);
        let Ok(h) = cl.create_resource::<Head, D, S>(d, v, D { connection: c }) else {
            return;
        };
        let Ok(m) = cl.create_resource::<Mode, D, S>(d, v.min(3), D { connection: c }) else {
            return;
        };
        let width = state.config.output_width as i32;
        let height = state.config.output_height as i32;
        manager.head(&h);
        h.name("HEADLESS-1".to_string());
        h.description("Pikes Software Headless".to_string());
        h.mode(&m);
        h.enabled(1);
        h.current_mode(&m);
        h.position(0, 0);
        h.transform(wl_output::Transform::Normal);
        h.scale(1.0);
        if v >= 2 {
            h.make("Pikes".to_string());
            h.model("Software Headless".to_string());
        }
        if v >= 4 {
            h.adaptive_sync(zwlr_output_head_v1::AdaptiveSyncState::Disabled);
        }
        m.size(width, height);
        m.refresh(60_000);
        m.preferred();
        manager.done(1);
        let managers = &mut state.output_manager.managers;
        managers.push(ManagerRecord(c, manager, h, m));
    }
}

dispatch_request!(
    Manager,
    zwlr_output_manager_v1::Request,
    super::ConnectionData,
    |state, _client, manager, request, data, _dh, data_init| {
        let connection = data.connection;
        let managers = &mut state.output_manager.managers;
        let index = managers
            .iter()
            .position(|r| r.0 == connection && r.1.id() == manager.id());
        let configs = &mut state.output_manager.configs;
        match (request, index) {
            (zwlr_output_manager_v1::Request::Stop, Some(index)) => {
                let ManagerRecord(_, mgr, head, mode) = managers.remove(index);
                configs.retain_compact(|c| c.connection != connection || c.manager != mgr.id());
                mode.finished();
                head.finished();
                mgr.finished();
            }
            (zwlr_output_manager_v1::Request::Stop, None) => manager.finished(),
            (zwlr_output_manager_v1::Request::CreateConfiguration { id, serial }, index) => {
                let configuration = init_connection_data!(data_init, id, connection);
                let Some(index) = index else {
                    manager.finished();
                    return;
                };
                if capacity(configs, connection, (32, 8)) {
                    configs.push(ConfigRecord {
                        connection,
                        manager: manager.id(),
                        target: (managers[index].2.id(), managers[index].3.id()),
                        res: configuration,
                        serial: Some(serial),
                        head_cfg: None,
                        mask: 0,
                    });
                }
            }
            _ => {}
        }
    }
);

no_requests!(Head, zwlr_output_head_v1::Request);
no_requests!(Mode, zwlr_output_mode_v1::Request);

dispatch_request!(
    zwlr_output_configuration_v1::ZwlrOutputConfigurationV1,
    zwlr_output_configuration_v1::Request,
    super::ConnectionData,
    |state, _client, configuration, request, data, _dh, data_init| {
        let connection = data.connection;
        let id = configuration.id();
        let list = &state.output_manager.configs;
        let index = list
            .iter()
            .position(|r| r.connection == connection && r.res.id() == id);
        let configs = &mut state.output_manager.configs;
        match request {
            zwlr_output_configuration_v1::Request::EnableHead { id, head } => {
                let head_config = init_connection_data!(data_init, id, connection);
                if let Some(r) = index.and_then(|i| configs.get_mut(i)) {
                    configure_head(r, &head, Some(head_config.id()));
                }
            }
            zwlr_output_configuration_v1::Request::DisableHead { head } => {
                if let Some(r) = index.and_then(|i| configs.get_mut(i)) {
                    configure_head(r, &head, None);
                }
            }
            zwlr_output_configuration_v1::Request::Apply
            | zwlr_output_configuration_v1::Request::Test => {
                let Some(r) = index.and_then(|i| configs.get_mut(i)) else {
                    configuration.failed();
                    return;
                };
                let Some(serial) = r.serial.take() else {
                    return r.res.post_error(Cerr::AlreadyUsed, "already used");
                };
                if r.head_cfg.is_none() {
                    return r.res.post_error(Cerr::UnconfiguredHead, "unconfigured");
                }
                let supported = matches!(r.head_cfg, Some(Some(_))) && r.mask & 64 == 0;
                match (serial == 1, supported) {
                    (false, _) => configuration.cancelled(),
                    (true, true) => configuration.succeeded(),
                    (true, false) => configuration.failed(),
                }
            }
            zwlr_output_configuration_v1::Request::Destroy => {
                configs.retain_compact(|r| r.connection != connection || r.res.id() != id);
            }
            _ => {}
        }
    }
);

dispatch_request!(
    zwlr_output_configuration_head_v1::ZwlrOutputConfigurationHeadV1,
    zwlr_output_configuration_head_v1::Request,
    super::ConnectionData,
    |state, _client, resource, request, data, _dh, _data_init| {
        let id = resource.id();
        let index = state.output_manager.configs.iter().position(|r| {
            r.connection == data.connection
                && r.head_cfg.as_ref().and_then(|h| h.as_ref()) == Some(&id)
        });
        let Some(index) = index else {
            return;
        };
        let r = &mut state.output_manager.configs[index];
        if r.serial.is_none() {
            return r.res.post_error(Cerr::AlreadyUsed, "already used");
        }
        let width = state.config.output_width as i32;
        let height = state.config.output_height as i32;
        if let Err((error, message)) = head_property(r, request, (width, height)) {
            resource.post_error(error, message);
        }
    }
);

pub(super) fn forget_connection(state: &mut OutputManagerState, connection: ConnectionId) {
    retain_other_connections(&mut state.managers, connection);
    retain_other_connections(&mut state.configs, connection);
}

fn configure_head(r: &mut ConfigRecord, head: &Head, head_config: Option<ObjectId>) {
    match () {
        _ if r.serial.is_none() => r.res.post_error(Cerr::AlreadyUsed, "already used"),
        _ if head.id() != r.target.0 => {}
        _ if r.head_cfg.is_some() => r.res.post_error(Cerr::AlreadyConfiguredHead, "conf"),
        _ => r.head_cfg = Some(head_config),
    }
}

fn prop(r: &mut ConfigRecord, bit: u8, ok: bool, err: Herr) -> PropertyResult<()> {
    let duplicate = r.mask & bit != 0;
    r.mask |= bit;
    match (ok, duplicate) {
        (false, _) => Err((err, "invalid head property")),
        (true, true) => Err((Herr::AlreadySet, "already set")),
        (true, false) => Ok(()),
    }
}

fn head_property(r: &mut ConfigRecord, req: Req, size: (i32, i32)) -> PropertyResult<()> {
    let supported = match req {
        Req::SetMode { mode } => {
            prop(r, 1, mode.id() == r.target.1, Herr::InvalidMode)?;
            true
        }
        Req::SetCustomMode {
            width: w,
            height: h,
            refresh,
        } => {
            let valid = w > 0 && h > 0 && refresh >= 0;
            prop(r, 1, valid, Herr::InvalidCustomMode)?;
            w == size.0 && h == size.1 && (refresh == 0 || refresh == 60_000)
        }
        Req::SetPosition { x, y } => {
            prop(r, 2, true, Herr::AlreadySet).map(|_| (x, y) == (0, 0))?
        }
        Req::SetTransform { transform } => {
            let t = transform.into_result().ok();
            prop(r, 4, t.is_some(), Herr::InvalidTransform)?;
            t == Some(wl_output::Transform::Normal)
        }
        Req::SetScale { scale } => {
            prop(r, 8, scale > 0.0, Herr::InvalidScale)?;
            scale == 1.0
        }
        Req::SetAdaptiveSync { state } => {
            let s = state.into_result().ok();
            prop(r, 16, s.is_some(), Herr::InvalidAdaptiveSyncState)?;
            s == Some(zwlr_output_head_v1::AdaptiveSyncState::Disabled)
        }
        _ => return Ok(()),
    };
    r.mask |= u8::from(!supported) << 6;
    Ok(())
}
