//! Default-suite tests for bounded real `zwlr_output_manager_v1` (v4,
//! wlroots output-management unstable v1) authority support on Pikes's single
//! fixed headless output: truthful head/mode advertisement and `done(1)`,
//! current-configuration `test`/`apply` truthful no-ops without state change or
//! extra `done`, honest `failed` responses for unsupported configurations, all
//! protocol error codes, stale-serial `cancelled`, manager `stop` finished
//! ordering and rebinding, and bounded over-limit manager behavior.
//!
//! Honest scope notes: Pikes has one fixed output with no hotplug, mode switch,
//! disable or reconfiguration; there is no physical size or serial number claim
//! and no display mutation. These tests exercise protocol contract and
//! lifecycle only.

mod common;

use std::collections::BTreeMap;
use std::path::Path;
use std::time::{Duration, Instant};

use common::SessionProc;
use pikes::core::{OUTPUT_HEIGHT, OUTPUT_WIDTH};
use rustix::event::{poll, PollFd, PollFlags, Timespec};
use wayland_client::globals::{registry_queue_init, GlobalList, GlobalListContents};
use wayland_client::protocol::{wl_output, wl_registry};
use wayland_client::{
    delegate_noop, event_created_child, Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum,
};
use wayland_protocols_wlr::output_management::v1::client::zwlr_output_configuration_head_v1::{
    self, ZwlrOutputConfigurationHeadV1,
};
use wayland_protocols_wlr::output_management::v1::client::zwlr_output_configuration_v1::{
    self, ZwlrOutputConfigurationV1,
};
use wayland_protocols_wlr::output_management::v1::client::zwlr_output_head_v1::{
    self, AdaptiveSyncState, ZwlrOutputHeadV1,
};
use wayland_protocols_wlr::output_management::v1::client::zwlr_output_manager_v1::{
    self, ZwlrOutputManagerV1,
};
use wayland_protocols_wlr::output_management::v1::client::zwlr_output_mode_v1::{
    self, ZwlrOutputModeV1,
};

const T: Duration = Duration::from_secs(10);
const MANAGER: &str = "zwlr_output_manager_v1";
const CONFIG: &str = "zwlr_output_configuration_v1";
const CONFIG_HEAD: &str = "zwlr_output_configuration_head_v1";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Outcome {
    Succeeded,
    Failed,
    Cancelled,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OrderedEvent {
    ModeFinished,
    HeadFinished,
    ManagerFinished,
}

#[derive(Clone, Default)]
struct ManagerObs {
    head_ids: Vec<u32>,
    done_serials: Vec<u32>,
    finished: u32,
}

#[derive(Clone, Default)]
struct HeadObs {
    name: Option<String>,
    description: Option<String>,
    make: Option<String>,
    model: Option<String>,
    physical_size: Option<(i32, i32)>,
    serial_number: Option<String>,
    mode_ids: Vec<u32>,
    enabled: Option<i32>,
    current_mode: Option<u32>,
    position: Option<(i32, i32)>,
    transform: Option<WEnum<wl_output::Transform>>,
    scale: Option<f64>,
    adaptive_sync: Option<WEnum<AdaptiveSyncState>>,
    finished: u32,
}

#[derive(Clone, Default)]
struct ModeObs {
    size: Option<(i32, i32)>,
    refresh: Option<i32>,
    preferred: u32,
    finished: u32,
}

#[derive(Clone, Default)]
struct ConfigObs {
    outcomes: Vec<Outcome>,
}

#[derive(Default)]
struct ClientState {
    managers: BTreeMap<u32, ManagerObs>,
    heads: BTreeMap<u32, HeadObs>,
    modes: BTreeMap<u32, ModeObs>,
    configs: BTreeMap<u32, ConfigObs>,
    head_proxies: BTreeMap<u32, ZwlrOutputHeadV1>,
    mode_proxies: BTreeMap<u32, ZwlrOutputModeV1>,
    finished_order: Vec<OrderedEvent>,
}

impl ClientState {
    fn manager_head_id(&self, manager_id: u32) -> u32 {
        *self
            .managers
            .get(&manager_id)
            .and_then(|manager| manager.head_ids.first())
            .expect("manager head id")
    }

    fn head_mode_id(&self, head_id: u32) -> u32 {
        *self
            .heads
            .get(&head_id)
            .and_then(|head| head.mode_ids.first())
            .expect("head mode id")
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for ClientState {
    fn event(
        _state: &mut Self,
        _proxy: &wl_registry::WlRegistry,
        _event: wl_registry::Event,
        _data: &GlobalListContents,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ZwlrOutputManagerV1, ()> for ClientState {
    fn event(
        state: &mut Self,
        proxy: &ZwlrOutputManagerV1,
        event: zwlr_output_manager_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        let id = proxy.id().protocol_id();
        match event {
            zwlr_output_manager_v1::Event::Head { head } => {
                let head_id = head.id().protocol_id();
                state.head_proxies.insert(head_id, head);
                state.heads.entry(head_id).or_default();
                state.managers.entry(id).or_default().head_ids.push(head_id);
            }
            zwlr_output_manager_v1::Event::Done { serial } => {
                state
                    .managers
                    .entry(id)
                    .or_default()
                    .done_serials
                    .push(serial);
            }
            zwlr_output_manager_v1::Event::Finished => {
                state.managers.entry(id).or_default().finished += 1;
                state.finished_order.push(OrderedEvent::ManagerFinished);
            }
            _ => {}
        }
    }

    event_created_child!(ClientState, ZwlrOutputManagerV1, [
        zwlr_output_manager_v1::EVT_HEAD_OPCODE => (ZwlrOutputHeadV1, ()),
    ]);
}

impl Dispatch<ZwlrOutputHeadV1, ()> for ClientState {
    fn event(
        state: &mut Self,
        proxy: &ZwlrOutputHeadV1,
        event: zwlr_output_head_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        let id = proxy.id().protocol_id();
        match event {
            zwlr_output_head_v1::Event::Name { name } => {
                state.heads.entry(id).or_default().name = Some(name);
            }
            zwlr_output_head_v1::Event::Description { description } => {
                state.heads.entry(id).or_default().description = Some(description);
            }
            zwlr_output_head_v1::Event::PhysicalSize { width, height } => {
                state.heads.entry(id).or_default().physical_size = Some((width, height));
            }
            zwlr_output_head_v1::Event::Mode { mode } => {
                let mode_id = mode.id().protocol_id();
                state.mode_proxies.insert(mode_id, mode);
                state.modes.entry(mode_id).or_default();
                state.heads.entry(id).or_default().mode_ids.push(mode_id);
            }
            zwlr_output_head_v1::Event::Enabled { enabled } => {
                state.heads.entry(id).or_default().enabled = Some(enabled);
            }
            zwlr_output_head_v1::Event::CurrentMode { mode } => {
                state.heads.entry(id).or_default().current_mode = Some(mode.id().protocol_id());
            }
            zwlr_output_head_v1::Event::Position { x, y } => {
                state.heads.entry(id).or_default().position = Some((x, y));
            }
            zwlr_output_head_v1::Event::Transform { transform } => {
                state.heads.entry(id).or_default().transform = Some(transform);
            }
            zwlr_output_head_v1::Event::Scale { scale } => {
                state.heads.entry(id).or_default().scale = Some(scale);
            }
            zwlr_output_head_v1::Event::Finished => {
                state.heads.entry(id).or_default().finished += 1;
                state.finished_order.push(OrderedEvent::HeadFinished);
            }
            zwlr_output_head_v1::Event::Make { make } => {
                state.heads.entry(id).or_default().make = Some(make);
            }
            zwlr_output_head_v1::Event::Model { model } => {
                state.heads.entry(id).or_default().model = Some(model);
            }
            zwlr_output_head_v1::Event::SerialNumber { serial_number } => {
                state.heads.entry(id).or_default().serial_number = Some(serial_number);
            }
            zwlr_output_head_v1::Event::AdaptiveSync { state: sync } => {
                state.heads.entry(id).or_default().adaptive_sync = Some(sync);
            }
            _ => {}
        }
    }

    event_created_child!(ClientState, ZwlrOutputHeadV1, [
        zwlr_output_head_v1::EVT_MODE_OPCODE => (ZwlrOutputModeV1, ()),
    ]);
}

impl Dispatch<ZwlrOutputModeV1, ()> for ClientState {
    fn event(
        state: &mut Self,
        proxy: &ZwlrOutputModeV1,
        event: zwlr_output_mode_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        let id = proxy.id().protocol_id();
        match event {
            zwlr_output_mode_v1::Event::Size { width, height } => {
                state.modes.entry(id).or_default().size = Some((width, height));
            }
            zwlr_output_mode_v1::Event::Refresh { refresh } => {
                state.modes.entry(id).or_default().refresh = Some(refresh);
            }
            zwlr_output_mode_v1::Event::Preferred => {
                state.modes.entry(id).or_default().preferred += 1;
            }
            zwlr_output_mode_v1::Event::Finished => {
                state.modes.entry(id).or_default().finished += 1;
                state.finished_order.push(OrderedEvent::ModeFinished);
            }
            _ => {}
        }
    }
}

impl Dispatch<ZwlrOutputConfigurationV1, ()> for ClientState {
    fn event(
        state: &mut Self,
        proxy: &ZwlrOutputConfigurationV1,
        event: zwlr_output_configuration_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        let id = proxy.id().protocol_id();
        let outcome = match event {
            zwlr_output_configuration_v1::Event::Succeeded => Outcome::Succeeded,
            zwlr_output_configuration_v1::Event::Failed => Outcome::Failed,
            zwlr_output_configuration_v1::Event::Cancelled => Outcome::Cancelled,
            _ => return,
        };
        state.configs.entry(id).or_default().outcomes.push(outcome);
    }
}

impl Dispatch<ZwlrOutputConfigurationHeadV1, ()> for ClientState {
    fn event(
        _state: &mut Self,
        _proxy: &ZwlrOutputConfigurationHeadV1,
        _event: zwlr_output_configuration_head_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

delegate_noop!(ClientState: ignore wl_output::WlOutput);

struct OMClient {
    conn: Connection,
    queue: EventQueue<ClientState>,
    state: ClientState,
    qh: QueueHandle<ClientState>,
    globals: GlobalList,
    managers: Vec<ZwlrOutputManagerV1>,
}

impl OMClient {
    fn connect(socket_path: &Path) -> Result<Self, String> {
        let stream = std::os::unix::net::UnixStream::connect(socket_path)
            .map_err(|e| format!("connect: {e}"))?;
        let conn = Connection::from_socket(stream).map_err(|e| format!("from_socket: {e:?}"))?;
        let (globals, queue) =
            registry_queue_init::<ClientState>(&conn).map_err(|e| format!("globals: {e:?}"))?;
        let qh = queue.handle();
        conn.flush().map_err(|e| format!("flush: {e:?}"))?;
        Ok(Self {
            conn,
            queue,
            state: ClientState::default(),
            qh,
            globals,
            managers: Vec::new(),
        })
    }

    fn advertised_version(&self, interface: &str) -> Option<u32> {
        self.globals.contents().with_list(|list| {
            list.iter()
                .find(|global| global.interface == interface)
                .map(|global| global.version)
        })
    }

    fn bind_manager(&mut self, version: u32) -> Result<usize, String> {
        let manager: ZwlrOutputManagerV1 = self
            .globals
            .bind(&self.qh, version..=version, ())
            .map_err(|e| format!("bind output manager v{version}: {e:?}"))?;
        let id = manager.id().protocol_id();
        self.state.managers.entry(id).or_default();
        self.managers.push(manager);
        self.flush()?;
        Ok(self.managers.len() - 1)
    }

    fn manager_id(&self, index: usize) -> u32 {
        self.managers[index].id().protocol_id()
    }

    fn first_head(&self, manager_index: usize) -> (u32, ZwlrOutputHeadV1) {
        let manager_id = self.manager_id(manager_index);
        let head_id = self.state.manager_head_id(manager_id);
        let proxy = self
            .state
            .head_proxies
            .get(&head_id)
            .expect("head proxy")
            .clone();
        (head_id, proxy)
    }

    fn first_mode(&self, manager_index: usize) -> (u32, ZwlrOutputModeV1) {
        let (head_id, _) = self.first_head(manager_index);
        let mode_id = self.state.head_mode_id(head_id);
        let proxy = self
            .state
            .mode_proxies
            .get(&mode_id)
            .expect("mode proxy")
            .clone();
        (mode_id, proxy)
    }

    fn wait_manager_done(&mut self, manager_index: usize, what: &str) -> Result<u32, String> {
        let manager_id = self.manager_id(manager_index);
        self.pump_until(T, what, |state| {
            state
                .managers
                .get(&manager_id)
                .is_some_and(|manager| !manager.done_serials.is_empty())
        })?;
        let serial = *self
            .state
            .managers
            .get(&manager_id)
            .and_then(|manager| manager.done_serials.last())
            .expect("done serial");
        Ok(serial)
    }

    fn create_configuration(
        &mut self,
        manager_index: usize,
        serial: u32,
    ) -> Result<ZwlrOutputConfigurationV1, String> {
        let manager = self
            .managers
            .get(manager_index)
            .cloned()
            .ok_or_else(|| format!("manager {manager_index} missing"))?;
        let configuration = manager.create_configuration(serial, &self.qh, ());
        let id = configuration.id().protocol_id();
        self.state.configs.entry(id).or_default();
        self.flush()?;
        Ok(configuration)
    }

    fn enable_head(
        &mut self,
        configuration: &ZwlrOutputConfigurationV1,
        head: &ZwlrOutputHeadV1,
    ) -> Result<ZwlrOutputConfigurationHeadV1, String> {
        let head_config = configuration.enable_head(head, &self.qh, ());
        self.flush()?;
        Ok(head_config)
    }

    fn flush(&mut self) -> Result<(), String> {
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    fn pump_step(&mut self, timeout: Duration) -> Result<bool, String> {
        let _ = self.queue.dispatch_pending(&mut self.state);
        if self.conn.protocol_error().is_some() {
            return Ok(false);
        }
        let Some(guard) = self.queue.prepare_read() else {
            return Ok(false);
        };
        let fd = guard.connection_fd();
        let mut pfds = [PollFd::from_borrowed_fd(
            fd,
            PollFlags::IN | PollFlags::HUP | PollFlags::ERR,
        )];
        let ts = Timespec {
            tv_sec: timeout.as_secs() as i64,
            tv_nsec: timeout.subsec_nanos() as i64,
        };
        let ready = matches!(poll(&mut pfds, Some(&ts)), Ok(n) if n > 0);
        if ready {
            let _ = guard.read();
        } else {
            drop(guard);
        }
        let _ = self.queue.dispatch_pending(&mut self.state);
        Ok(ready)
    }

    fn pump(&mut self, timeout: Duration) -> Result<(), String> {
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            if self.conn.protocol_error().is_some() {
                break;
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            self.pump_step(remaining.min(Duration::from_millis(5)))?;
        }
        Ok(())
    }

    fn pump_until<F: FnMut(&ClientState) -> bool>(
        &mut self,
        timeout: Duration,
        what: &str,
        mut pred: F,
    ) -> Result<(), String> {
        let deadline = Instant::now() + timeout;
        loop {
            if pred(&self.state) {
                return Ok(());
            }
            if let Some(error) = self.protocol_error_full() {
                return Err(format!("{what}: protocol error {error:?}"));
            }
            if Instant::now() >= deadline {
                return Err(format!("timeout waiting for {what}"));
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            self.pump_step(remaining.min(Duration::from_millis(5)))?;
        }
    }

    fn protocol_error_full(&self) -> Option<(u32, String, String)> {
        self.conn
            .protocol_error()
            .map(|error| (error.code, error.object_interface, error.message))
    }

    fn wait_protocol_error(&mut self, timeout: Duration) -> Option<(u32, String, String)> {
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(error) = self.protocol_error_full() {
                return Some(error);
            }
            if Instant::now() >= deadline {
                return None;
            }
            let _ = self.pump_step(Duration::from_millis(5));
        }
    }

    fn wait_outcome(&mut self, config_id: u32, what: &str) -> Result<Outcome, String> {
        self.pump_until(T, what, |state| {
            state
                .configs
                .get(&config_id)
                .is_some_and(|config| !config.outcomes.is_empty())
        })?;
        Ok(*self
            .state
            .configs
            .get(&config_id)
            .and_then(|config| config.outcomes.last())
            .expect("config outcome"))
    }
}

fn start_session() -> SessionProc {
    let sess = SessionProc::launch(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    sess
}

fn active_connections(sess: &SessionProc) -> usize {
    sess.status()
        .get("active_connections")
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(0)
}

fn wait_active_at_most(sess: &SessionProc, limit: usize, what: &str) {
    sess.wait_status(
        |status| {
            status
                .get("active_connections")
                .and_then(|value| value.parse::<usize>().ok())
                .is_some_and(|count| count <= limit)
        },
        T,
        what,
    );
}

fn bind_ready_client(socket_path: &Path) -> (OMClient, usize, u32) {
    let mut client = OMClient::connect(socket_path).expect("connect");
    assert_eq!(client.advertised_version(MANAGER), Some(4));
    let manager = client.bind_manager(4).expect("bind manager");
    let serial = client
        .wait_manager_done(manager, "manager bind done")
        .expect("done");
    (client, manager, serial)
}

#[test]
fn output_manager_advertises_head_mode_properties_and_done() {
    let mut sess = start_session();
    let baseline = active_connections(&sess);
    let (client, manager, serial) = bind_ready_client(&sess.socket_path);
    assert_ne!(serial, 0, "done serial must be nonzero");
    assert_eq!(serial, 1, "fixed deterministic serial");
    let manager_id = client.manager_id(manager);
    let manager_obs = client
        .state
        .managers
        .get(&manager_id)
        .expect("manager observation")
        .clone();
    assert_eq!(manager_obs.done_serials, vec![serial]);
    assert_eq!(manager_obs.finished, 0);
    assert_eq!(manager_obs.head_ids.len(), 1, "exactly one fixed head");
    let head_id = manager_obs.head_ids[0];
    let head = client
        .state
        .heads
        .get(&head_id)
        .expect("head observation")
        .clone();
    assert_eq!(head.name.as_deref(), Some("HEADLESS-1"));
    assert_eq!(head.description.as_deref(), Some("Pikes Software Headless"));
    assert_eq!(head.make.as_deref(), Some("Pikes"));
    assert_eq!(head.model.as_deref(), Some("Software Headless"));
    assert_eq!(head.physical_size, None, "unknown physical size is omitted");
    assert_eq!(head.serial_number, None, "wl_output has no serial number");
    assert_eq!(head.enabled, Some(1));
    assert_eq!(head.position, Some((0, 0)));
    assert_eq!(
        head.transform,
        Some(WEnum::Value(wl_output::Transform::Normal))
    );
    assert_eq!(head.scale, Some(1.0));
    assert_eq!(
        head.adaptive_sync,
        Some(WEnum::Value(AdaptiveSyncState::Disabled))
    );
    assert_eq!(head.finished, 0);
    assert_eq!(head.mode_ids.len(), 1, "exactly one fixed mode");
    let mode_id = head.mode_ids[0];
    assert_eq!(head.current_mode, Some(mode_id));
    let mode = client
        .state
        .modes
        .get(&mode_id)
        .expect("mode observation")
        .clone();
    assert_eq!(mode.size, Some((OUTPUT_WIDTH as i32, OUTPUT_HEIGHT as i32)));
    assert_eq!(mode.refresh, Some(60_000));
    assert_eq!(mode.preferred, 1, "preferred sent exactly once");
    assert_eq!(mode.finished, 0);
    assert!(client.protocol_error_full().is_none(), "no protocol error");
    drop(client);
    wait_active_at_most(&sess, baseline, "advertise client cleanup");
    sess.quit();
}

#[test]
fn output_manager_current_configuration_test_and_apply_succeed_without_state_change() {
    let mut sess = start_session();
    let baseline = active_connections(&sess);
    let (mut client, manager, serial) = bind_ready_client(&sess.socket_path);
    let manager_id = client.manager_id(manager);
    let (head_id, head) = client.first_head(manager);
    let (mode_id, mode) = client.first_mode(manager);
    assert_eq!(
        client
            .state
            .heads
            .get(&head_id)
            .and_then(|h| h.current_mode),
        Some(mode_id)
    );

    let configuration = client
        .create_configuration(manager, serial)
        .expect("create test configuration");
    let config_id = configuration.id().protocol_id();
    let config_head = client
        .enable_head(&configuration, &head)
        .expect("enable head");
    config_head.set_mode(&mode);
    config_head.set_position(0, 0);
    config_head.set_transform(wl_output::Transform::Normal);
    config_head.set_scale(1.0);
    config_head.set_adaptive_sync(AdaptiveSyncState::Disabled);
    configuration.test();
    client.flush().expect("flush test configuration");
    assert_eq!(
        client
            .wait_outcome(config_id, "current configuration test")
            .expect("test outcome"),
        Outcome::Succeeded
    );
    configuration.destroy();
    client.flush().expect("destroy test configuration");

    let configuration = client
        .create_configuration(manager, serial)
        .expect("create apply configuration");
    let config_id = configuration.id().protocol_id();
    let config_head = client
        .enable_head(&configuration, &head)
        .expect("enable head for apply");
    config_head.set_custom_mode(OUTPUT_WIDTH as i32, OUTPUT_HEIGHT as i32, 60_000);
    configuration.apply();
    client.flush().expect("flush apply configuration");
    assert_eq!(
        client
            .wait_outcome(config_id, "current configuration apply")
            .expect("apply outcome"),
        Outcome::Succeeded
    );
    configuration.destroy();
    client.flush().expect("destroy apply configuration");
    client
        .pump(Duration::from_millis(50))
        .expect("pump after apply");

    let manager_obs = client
        .state
        .managers
        .get(&manager_id)
        .expect("manager observation")
        .clone();
    assert_eq!(
        manager_obs.done_serials,
        vec![serial],
        "no state change means no extra done"
    );
    assert_eq!(manager_obs.finished, 0);
    assert!(client.protocol_error_full().is_none(), "no protocol error");
    assert!(
        sess.status().contains_key("epoch"),
        "authority status healthy"
    );
    drop(client);
    wait_active_at_most(&sess, baseline, "current configuration client cleanup");
    sess.quit();
}

#[test]
fn output_manager_unsupported_configurations_fail_honestly() {
    let mut sess = start_session();
    let baseline = active_connections(&sess);
    let (mut client, manager, serial) = bind_ready_client(&sess.socket_path);
    let manager_id = client.manager_id(manager);
    let (_, head) = client.first_head(manager);

    let failed = |client: &mut OMClient, config: ZwlrOutputConfigurationV1, what: &str| {
        let id = config.id().protocol_id();
        client.flush().expect("flush configuration");
        assert_eq!(
            client.wait_outcome(id, what).expect("outcome"),
            Outcome::Failed,
            "{what}"
        );
        config.destroy();
        client.flush().expect("destroy configuration");
    };

    let config = client
        .create_configuration(manager, serial)
        .expect("disable config");
    config.disable_head(&head);
    config.apply();
    failed(&mut client, config, "disable head fails");

    let config = client
        .create_configuration(manager, serial)
        .expect("different custom mode config");
    let head_cfg = client.enable_head(&config, &head).expect("enable head");
    head_cfg.set_custom_mode(OUTPUT_WIDTH as i32 + 10, OUTPUT_HEIGHT as i32, 60_000);
    config.test();
    failed(&mut client, config, "different custom mode fails");

    let config = client
        .create_configuration(manager, serial)
        .expect("scale 2 config");
    let head_cfg = client.enable_head(&config, &head).expect("enable head");
    head_cfg.set_scale(2.0);
    config.apply();
    failed(&mut client, config, "scale 2 fails");

    let config = client
        .create_configuration(manager, serial)
        .expect("rotated transform config");
    let head_cfg = client.enable_head(&config, &head).expect("enable head");
    head_cfg.set_transform(wl_output::Transform::Flipped);
    config.apply();
    failed(&mut client, config, "non-normal transform fails");

    let config = client
        .create_configuration(manager, serial)
        .expect("adaptive sync config");
    let head_cfg = client.enable_head(&config, &head).expect("enable head");
    head_cfg.set_adaptive_sync(AdaptiveSyncState::Enabled);
    config.apply();
    failed(&mut client, config, "enabled adaptive sync fails");

    client
        .pump(Duration::from_millis(50))
        .expect("pump after failures");
    let manager_obs = client
        .state
        .managers
        .get(&manager_id)
        .expect("manager observation")
        .clone();
    assert_eq!(
        manager_obs.done_serials,
        vec![serial],
        "failures emit no done"
    );
    assert!(client.protocol_error_full().is_none(), "no protocol error");
    assert!(
        sess.status().contains_key("epoch"),
        "authority status healthy"
    );
    drop(client);
    wait_active_at_most(&sess, baseline, "unsupported configuration client cleanup");
    sess.quit();
}

fn assert_protocol_error(
    sess: &SessionProc,
    what: &str,
    code: u32,
    interface: &str,
    trigger: impl FnOnce(&mut OMClient),
) {
    let before = active_connections(sess);
    let mut client = OMClient::connect(&sess.socket_path).expect("connect error client");
    let manager = client.bind_manager(4).expect("bind error manager");
    let _ = client
        .wait_manager_done(manager, what)
        .expect("manager done");
    trigger(&mut client);
    let (actual_code, actual_interface, message) = client
        .wait_protocol_error(T)
        .unwrap_or_else(|| panic!("{what}: expected protocol error"));
    assert_eq!(actual_code, code, "{what}: error code ({message})");
    assert_eq!(actual_interface, interface, "{what}: error interface");
    assert!(
        !message.is_empty(),
        "{what}: error message must be nonempty"
    );
    drop(client);
    wait_active_at_most(sess, before, what);
}

#[test]
fn output_manager_protocol_errors_and_lifecycle() {
    let mut sess = start_session();
    let baseline = active_connections(&sess);

    assert_protocol_error(&sess, "already_configured_head", 1, CONFIG, |client| {
        let (_, head) = client.first_head(0);
        let config = client.create_configuration(0, 1).expect("config");
        let _first = client
            .enable_head(&config, &head)
            .expect("enable head once");
        let _second = client
            .enable_head(&config, &head)
            .expect("enable head twice");
        client.flush().expect("flush duplicate enable");
    });
    assert_protocol_error(&sess, "unconfigured_head", 2, CONFIG, |client| {
        let config = client.create_configuration(0, 1).expect("config");
        config.apply();
        client.flush().expect("flush unconfigured apply");
    });
    assert_protocol_error(&sess, "already_used", 3, CONFIG, |client| {
        let (_, head) = client.first_head(0);
        let config = client.create_configuration(0, 1).expect("config");
        let _head_cfg = client.enable_head(&config, &head).expect("enable head");
        let id = config.id().protocol_id();
        config.test();
        client.flush().expect("flush test");
        assert_eq!(
            client
                .wait_outcome(id, "already_used setup")
                .expect("test outcome"),
            Outcome::Succeeded
        );
        config.apply();
        client.flush().expect("flush used apply");
    });
    assert_protocol_error(&sess, "already_set", 1, CONFIG_HEAD, |client| {
        let (_, head) = client.first_head(0);
        let config = client.create_configuration(0, 1).expect("config");
        let head_cfg = client.enable_head(&config, &head).expect("enable head");
        head_cfg.set_position(0, 1);
        head_cfg.set_position(0, 0);
        client.flush().expect("flush duplicate position");
    });
    assert_protocol_error(&sess, "invalid_mode", 2, CONFIG_HEAD, |client| {
        let other = client.bind_manager(4).expect("second manager");
        let _ = client
            .wait_manager_done(other, "second manager done")
            .expect("second done");
        let (_, head) = client.first_head(0);
        let (_, other_mode) = client.first_mode(other);
        let config = client.create_configuration(0, 1).expect("config");
        let head_cfg = client.enable_head(&config, &head).expect("enable head");
        head_cfg.set_mode(&other_mode);
        client.flush().expect("flush foreign mode");
    });
    assert_protocol_error(&sess, "invalid_transform", 4, CONFIG_HEAD, |client| {
        let (_, head) = client.first_head(0);
        let config = client.create_configuration(0, 1).expect("config");
        let head_cfg = client.enable_head(&config, &head).expect("enable head");
        client
            .conn
            .send_request(
                &head_cfg,
                zwlr_output_configuration_head_v1::Request::SetTransform {
                    transform: WEnum::Unknown(9),
                },
                None,
            )
            .expect("send raw invalid transform");
        client.flush().expect("flush invalid transform");
    });
    assert_protocol_error(&sess, "invalid_scale", 5, CONFIG_HEAD, |client| {
        let (_, head) = client.first_head(0);
        let config = client.create_configuration(0, 1).expect("config");
        let head_cfg = client.enable_head(&config, &head).expect("enable head");
        head_cfg.set_scale(0.0);
        client.flush().expect("flush invalid scale");
    });
    assert_protocol_error(&sess, "invalid_custom_mode", 3, CONFIG_HEAD, |client| {
        let (_, head) = client.first_head(0);
        let config = client.create_configuration(0, 1).expect("config");
        let head_cfg = client.enable_head(&config, &head).expect("enable head");
        head_cfg.set_custom_mode(0, OUTPUT_HEIGHT as i32, 60_000);
        client.flush().expect("flush invalid custom mode");
    });
    assert_protocol_error(
        &sess,
        "invalid_adaptive_sync_state",
        6,
        CONFIG_HEAD,
        |client| {
            let (_, head) = client.first_head(0);
            let config = client.create_configuration(0, 1).expect("config");
            let head_cfg = client.enable_head(&config, &head).expect("enable head");
            client
                .conn
                .send_request(
                    &head_cfg,
                    zwlr_output_configuration_head_v1::Request::SetAdaptiveSync {
                        state: WEnum::Unknown(2),
                    },
                    None,
                )
                .expect("send raw invalid adaptive sync");
            client.flush().expect("flush invalid adaptive sync");
        },
    );

    // Stale serial: configuration is cancelled, not applied and no extra done.
    let (mut client, manager, serial) = bind_ready_client(&sess.socket_path);
    let manager_id = client.manager_id(manager);
    let (_, head) = client.first_head(manager);
    let stale = client
        .create_configuration(manager, serial + 1)
        .expect("stale config");
    let stale_id = stale.id().protocol_id();
    let _head_cfg = client.enable_head(&stale, &head).expect("enable head");
    stale.test();
    client.flush().expect("flush stale test");
    assert_eq!(
        client
            .wait_outcome(stale_id, "stale serial test")
            .expect("stale outcome"),
        Outcome::Cancelled
    );
    stale.destroy();
    client.flush().expect("destroy stale config");
    client.pump(Duration::from_millis(50)).expect("pump stale");
    assert_eq!(
        client
            .state
            .managers
            .get(&manager_id)
            .expect("manager")
            .done_serials,
        vec![serial]
    );
    assert!(client.protocol_error_full().is_none());
    drop(client);
    wait_active_at_most(&sess, baseline, "stale serial client cleanup");

    // Manager stop: mode, head, manager finished order, no later events, rebind.
    let (mut client, manager, _) = bind_ready_client(&sess.socket_path);
    let manager_id = client.manager_id(manager);
    let head_id = client.state.manager_head_id(manager_id);
    let mode_id = client.state.head_mode_id(head_id);
    client.managers[manager].stop();
    client.flush().expect("flush stop");
    client
        .pump_until(T, "manager finished", |state| {
            state
                .managers
                .get(&manager_id)
                .is_some_and(|manager| manager.finished == 1)
        })
        .expect("stop finished");
    assert_eq!(
        client.state.finished_order,
        vec![
            OrderedEvent::ModeFinished,
            OrderedEvent::HeadFinished,
            OrderedEvent::ManagerFinished
        ],
        "stop finished ordering"
    );
    assert_eq!(client.state.heads[&head_id].finished, 1);
    assert_eq!(client.state.modes[&mode_id].finished, 1);
    let manager_events = client.state.finished_order.len();
    client
        .pump(Duration::from_millis(50))
        .expect("pump stopped");
    assert_eq!(
        client.state.finished_order.len(),
        manager_events,
        "no events after manager finished"
    );
    let rebound = client.bind_manager(4).expect("rebind manager");
    let _ = client
        .wait_manager_done(rebound, "rebound manager done")
        .expect("rebound done");
    assert_eq!(client.managers.len(), 2);
    assert!(client.protocol_error_full().is_none());
    drop(client);
    wait_active_at_most(&sess, baseline, "stop/rebind client cleanup");

    // Over-limit manager binds stay inert and finish on their first request.
    let before = active_connections(&sess);
    let mut bounded = OMClient::connect(&sess.socket_path).expect("connect bounded");
    for index in 0..8 {
        let manager = bounded.bind_manager(4).expect("bind within limit");
        let _ = bounded
            .wait_manager_done(manager, "bounded manager done")
            .expect("bounded done");
        assert_eq!(index + 1, bounded.managers.len());
    }
    let over = bounded.bind_manager(4).expect("bind beyond limit");
    let over_id = bounded.manager_id(over);
    bounded
        .pump(Duration::from_millis(50))
        .expect("pump over-limit");
    assert!(bounded
        .state
        .managers
        .get(&over_id)
        .is_some_and(|manager| manager.done_serials.is_empty()));
    bounded.managers[over].stop();
    bounded.flush().expect("flush over-limit stop");
    bounded
        .pump_until(T, "over-limit finished", |state| {
            state
                .managers
                .get(&over_id)
                .is_some_and(|manager| manager.finished == 1)
        })
        .expect("over-limit finished");
    assert!(bounded.protocol_error_full().is_none());
    drop(bounded);
    wait_active_at_most(&sess, before, "bounded client cleanup");
    sess.quit();
}
