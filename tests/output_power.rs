//! Default-suite tests for bounded real `zwlr_output_power_manager_v1` (v1)
//! authority support: global advertisement/bind, manager bind without a live
//! output, creation over a live same-connection `wl_output`, immediate `mode`
//! event, `set_mode` blanking/restoration through the single authority DPMS
//! implementation, `mode` broadcast to every live power control, duplicate
//! no-op and invalid-enum handling, destroy/manager-destroy/disconnect
//! semantics, per-connection/session bounds, lock-scene precedence, worker
//! SIGKILL recovery and shared state with the `omarchy-dpms` control command.
//!
//! Honest scope notes:
//! - Pikes has one fixed output, so output destruction is not client
//!   triggerable and there is no multi-output or output-manager integration.
//! - A foreign/unbound `wl_output` object id cannot be expressed by a
//!   well-formed typed request on this connection; the transport rejects an
//!   invalid object id before the handler, as documented for screencopy and
//!   virtual-pointer. The handler's inert branch for an invalid output is
//!   covered by the contract and by the inert over-capacity object tests.

mod common;

use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;
use std::time::{Duration, Instant};

use common::{expected_solid_scene, LockFixtureClient, SessionProc, SolidLayer, WmFixtureClient};
use rustix::event::{poll, PollFd, PollFlags, Timespec};
use rustix::process::Signal;
use wayland_client::globals::{registry_queue_init, GlobalList, GlobalListContents};
use wayland_client::protocol::{wl_output, wl_registry};
use wayland_client::{delegate_noop, Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum};
use wayland_protocols_wlr::output_power_management::v1::client::zwlr_output_power_manager_v1::ZwlrOutputPowerManagerV1;
use wayland_protocols_wlr::output_power_management::v1::client::zwlr_output_power_v1::{
    self, Mode, ZwlrOutputPowerV1,
};

const T: Duration = Duration::from_secs(10);
const MANAGER: &str = "zwlr_output_power_manager_v1";
const COL_A: [u8; 4] = [0x10, 0x20, 0x30, 0xFF];
const COL_B: [u8; 4] = [0x40, 0x50, 0x60, 0xFF];
const COL_C: [u8; 4] = [0x70, 0x80, 0x90, 0xFF];
const LOCK_COL: [u8; 4] = [0x12, 0x34, 0x56, 0xFF];
const SECURE_BLANK: [u8; 4] = [0x00, 0x00, 0x00, 0xFF];

fn solid_full(color: [u8; 4]) -> Vec<u8> {
    expected_solid_scene(&[SolidLayer {
        x: 0,
        y: 0,
        tile_w: 320,
        tile_h: 240,
        src_w: 320,
        src_h: 240,
        color,
    }])
}

fn ctl_ok(sess: &SessionProc, command: &str) -> String {
    let response = sess.ctl(command);
    assert!(
        response.starts_with("ok"),
        "ctl {command:?} failed: {response}"
    );
    response
}

fn state_field(sess: &SessionProc, key: &str) -> String {
    let response = sess.ctl("omarchy-state");
    assert!(
        response.starts_with("ok\n"),
        "omarchy-state failed: {response}"
    );
    response
        .lines()
        .find_map(|line| {
            let (name, value) = line.split_once('=')?;
            (name == key).then(|| value.to_string())
        })
        .unwrap_or_else(|| panic!("missing {key} in omarchy-state: {response}"))
}

fn u64_field(status: &BTreeMap<String, String>, key: &str) -> u64 {
    status
        .get(key)
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or_else(|| panic!("missing/non-numeric status {key}: {status:?}"))
}

fn wait_quiet(sess: &SessionProc, what: &str) -> BTreeMap<String, String> {
    sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("restoring").is_some_and(|v| v == "0")
                && s.get("in_flight").is_some_and(|v| v == "0")
                && s.get("pending_callbacks").is_some_and(|v| v == "0")
        },
        T,
        what,
    )
}

fn wait_exact(sess: &SessionProc, expected: &[u8], min_epoch: u64, what: &str) {
    wait_quiet(sess, what);
    sess.wait_output_raw(min_epoch, expected, T, what);
}

fn start_wm_with_a() -> (SessionProc, WmFixtureClient) {
    let sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut a = WmFixtureClient::connect(&sess.socket_path, false).expect("connect a");
    a.commit_solid(COL_A, 320, 240, T).expect("commit A");
    wait_exact(&sess, &solid_full(COL_A), 1, "initial A frame");
    (sess, a)
}

fn start_session() -> SessionProc {
    let sess = SessionProc::launch(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    sess
}

#[derive(Default)]
struct PowerState {
    modes: BTreeMap<usize, Vec<WEnum<Mode>>>,
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for PowerState {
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

impl Dispatch<ZwlrOutputPowerV1, usize> for PowerState {
    fn event(
        state: &mut Self,
        _proxy: &ZwlrOutputPowerV1,
        event: zwlr_output_power_v1::Event,
        label: &usize,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        if let zwlr_output_power_v1::Event::Mode { mode } = event {
            state.modes.entry(*label).or_default().push(mode);
        }
    }
}

delegate_noop!(PowerState: ignore wl_output::WlOutput);
delegate_noop!(PowerState: ignore ZwlrOutputPowerManagerV1);

struct PowerClient {
    conn: Connection,
    queue: EventQueue<PowerState>,
    state: PowerState,
    qh: QueueHandle<PowerState>,
    globals: GlobalList,
    output: Option<wl_output::WlOutput>,
    managers: Vec<ZwlrOutputPowerManagerV1>,
    powers: BTreeMap<usize, ZwlrOutputPowerV1>,
    raw_socket: std::os::unix::net::UnixStream,
}

impl PowerClient {
    fn connect(socket_path: &Path, bind_output: bool) -> Result<Self, String> {
        let stream = std::os::unix::net::UnixStream::connect(socket_path)
            .map_err(|e| format!("connect: {e}"))?;
        let raw_socket = stream.try_clone().map_err(|e| format!("clone: {e}"))?;
        let conn = Connection::from_socket(stream).map_err(|e| format!("from_socket: {e:?}"))?;
        let (globals, queue) =
            registry_queue_init::<PowerState>(&conn).map_err(|e| format!("globals: {e:?}"))?;
        let qh = queue.handle();
        let output = if bind_output {
            let output: wl_output::WlOutput = globals
                .bind(&qh, 1..=4, ())
                .map_err(|e| format!("bind wl_output: {e:?}"))?;
            Some(output)
        } else {
            None
        };
        conn.flush().map_err(|e| format!("flush: {e:?}"))?;
        Ok(Self {
            conn,
            queue,
            state: PowerState::default(),
            qh,
            globals,
            output,
            managers: Vec::new(),
            powers: BTreeMap::new(),
            raw_socket,
        })
    }

    fn advertised_global_version(&self, interface: &str) -> Option<u32> {
        self.globals.contents().with_list(|list| {
            list.iter()
                .find(|global| global.interface == interface)
                .map(|global| global.version)
        })
    }

    fn bind_manager(&mut self, version: u32) -> Result<usize, String> {
        let manager: ZwlrOutputPowerManagerV1 = self
            .globals
            .bind(&self.qh, 1..=version, ())
            .map_err(|e| format!("bind output power manager v{version}: {e:?}"))?;
        self.managers.push(manager);
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))?;
        Ok(self.managers.len() - 1)
    }

    fn destroy_manager(&mut self, index: usize) -> Result<(), String> {
        let manager = self
            .managers
            .get(index)
            .cloned()
            .ok_or_else(|| format!("manager {index} missing"))?;
        manager.destroy();
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    fn manager_id(&self, index: usize) -> Result<u32, String> {
        self.managers
            .get(index)
            .map(|manager| manager.id().protocol_id())
            .ok_or_else(|| format!("manager {index} missing"))
    }

    fn create_power(&mut self, manager: usize, label: usize) -> Result<(), String> {
        let manager = self
            .managers
            .get(manager)
            .cloned()
            .ok_or_else(|| format!("manager {manager} missing"))?;
        let output = self
            .output
            .as_ref()
            .ok_or_else(|| "client has no bound output".to_string())?;
        let power = manager.get_output_power(output, &self.qh, label);
        self.powers.insert(label, power);
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    fn set_mode(&mut self, label: usize, mode: Mode) -> Result<(), String> {
        let power = self
            .powers
            .get(&label)
            .cloned()
            .ok_or_else(|| format!("power {label} missing"))?;
        power.set_mode(mode);
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    fn destroy_power(&mut self, label: usize) -> Result<(), String> {
        let power = self
            .powers
            .remove(&label)
            .ok_or_else(|| format!("power {label} missing"))?;
        power.destroy();
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    fn mode_values(&self, label: usize) -> Vec<WEnum<Mode>> {
        self.state.modes.get(&label).cloned().unwrap_or_default()
    }

    fn dispatch_wait<F>(
        &mut self,
        timeout: Duration,
        what: &str,
        mut condition: F,
    ) -> Result<(), String>
    where
        F: FnMut(&PowerState) -> bool,
    {
        let deadline = Instant::now() + timeout;
        loop {
            self.queue
                .dispatch_pending(&mut self.state)
                .map_err(|e| format!("dispatch: {e:?}"))?;
            if condition(&self.state) {
                return Ok(());
            }
            if Instant::now() >= deadline {
                return Err(format!(
                    "timeout waiting for {what}; modes={:?}",
                    self.state.modes
                ));
            }
            let ms = deadline
                .saturating_duration_since(Instant::now())
                .as_millis()
                .min(10) as i64;
            let ts = Timespec {
                tv_sec: 0,
                tv_nsec: ms.max(1) * 1_000_000,
            };
            let Some(guard) = self.queue.prepare_read() else {
                continue;
            };
            let fd = guard.connection_fd();
            let mut pfds = [PollFd::from_borrowed_fd(fd, PollFlags::IN)];
            let ready = matches!(poll(&mut pfds, Some(&ts)), Ok(n) if n > 0);
            if ready {
                match guard.read() {
                    Ok(_) => {}
                    Err(wayland_client::backend::WaylandError::Io(e))
                        if e.kind() == std::io::ErrorKind::WouldBlock => {}
                    Err(e) => return Err(format!("read: {e:?}")),
                }
            } else {
                drop(guard);
            }
        }
    }

    fn wait_mode(
        &mut self,
        label: usize,
        expected: Mode,
        count: usize,
        what: &str,
    ) -> Result<(), String> {
        self.dispatch_wait(T, what, |s| {
            s.modes.get(&label).is_some_and(|modes| {
                modes.len() >= count
                    && matches!(modes.last(), Some(WEnum::Value(value)) if *value == expected)
            })
        })
    }

    fn sync(&mut self) -> Result<(), String> {
        self.queue
            .roundtrip(&mut self.state)
            .map(|_| ())
            .map_err(|e| format!("roundtrip: {e:?}"))
    }

    fn protocol_error_detail(&self) -> Option<(u32, String)> {
        self.conn.protocol_error().map(|e| (e.code, e.message))
    }

    fn wait_protocol_error(&mut self, timeout: Duration) -> Option<(u32, String)> {
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(err) = self.protocol_error_detail() {
                return Some(err);
            }
            let _ = self.queue.dispatch_pending(&mut self.state);
            if let Some(err) = self.protocol_error_detail() {
                return Some(err);
            }
            if Instant::now() >= deadline {
                return None;
            }
            let Some(guard) = self.queue.prepare_read() else {
                continue;
            };
            let fd = guard.connection_fd();
            let mut pfds = [PollFd::from_borrowed_fd(
                fd,
                PollFlags::IN | PollFlags::HUP | PollFlags::ERR,
            )];
            let ts = Timespec {
                tv_sec: 0,
                tv_nsec: 5_000_000,
            };
            let ready = matches!(poll(&mut pfds, Some(&ts)), Ok(n) if n > 0);
            if ready {
                let _ = guard.read();
            } else {
                drop(guard);
            }
        }
    }

    fn send_raw_set_mode(&mut self, label: usize, mode: u32) -> Result<(), String> {
        let power_id = self
            .powers
            .get(&label)
            .map(|power| power.id().protocol_id())
            .ok_or_else(|| format!("power {label} missing"))?;
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))?;
        let mut message = Vec::with_capacity(12);
        message.extend_from_slice(&power_id.to_ne_bytes());
        message.extend_from_slice(&(12u32 << 16).to_ne_bytes());
        message.extend_from_slice(&mode.to_ne_bytes());
        (&self.raw_socket)
            .write_all(&message)
            .map_err(|e| format!("write raw set_mode: {e}"))
    }

    fn send_raw_get_output_power(
        &mut self,
        manager: usize,
        output_id: u32,
        new_id: u32,
    ) -> Result<(), String> {
        let manager_id = self.manager_id(manager)?;
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))?;
        let mut message = Vec::with_capacity(16);
        message.extend_from_slice(&manager_id.to_ne_bytes());
        message.extend_from_slice(&(16u32 << 16).to_ne_bytes());
        message.extend_from_slice(&new_id.to_ne_bytes());
        message.extend_from_slice(&output_id.to_ne_bytes());
        (&self.raw_socket)
            .write_all(&message)
            .map_err(|e| format!("write raw get_output_power: {e}"))
    }
}

#[test]
fn output_power_global_version_bind_and_initial_mode() {
    let mut sess = start_session();

    // Manager binds without any live output bound by the connection and
    // destroys as a valid no-op.
    let mut manager_only = PowerClient::connect(&sess.socket_path, false).expect("manager-only");
    assert_eq!(
        manager_only.advertised_global_version(MANAGER),
        Some(1),
        "zwlr_output_power_manager_v1 must be advertised at version 1"
    );
    let m0 = manager_only.bind_manager(1).expect("bind manager");
    manager_only.destroy_manager(m0).expect("destroy manager");
    manager_only.sync().expect("sync manager-only");
    assert!(
        manager_only.protocol_error_detail().is_none(),
        "manager bind/destroy without a live output must not error"
    );

    let mut client = PowerClient::connect(&sess.socket_path, true).expect("power client");
    assert_eq!(client.advertised_global_version(MANAGER), Some(1));
    let manager = client.bind_manager(1).expect("bind manager");
    client.create_power(manager, 0).expect("create power 0");
    client.create_power(manager, 1).expect("create power 1");
    client.wait_mode(0, Mode::On, 1, "initial mode On").unwrap();
    client
        .wait_mode(1, Mode::On, 1, "second initial mode On")
        .unwrap();
    client.sync().expect("sync");
    assert_eq!(client.mode_values(0), vec![WEnum::Value(Mode::On)]);
    assert_eq!(client.mode_values(1), vec![WEnum::Value(Mode::On)]);
    assert!(
        client.protocol_error_detail().is_none(),
        "no protocol error"
    );
    assert_eq!(state_field(&sess, "dpms_status"), "1");
    sess.quit();
}

#[test]
fn output_power_set_mode_blanks_restores_broadcasts_noop_and_invalid_enum() {
    let (mut sess, _a) = start_wm_with_a();
    let black = solid_full(SECURE_BLANK);
    let mut client = PowerClient::connect(&sess.socket_path, true).expect("power client");
    let manager = client.bind_manager(1).expect("bind manager");
    client.create_power(manager, 0).expect("create power 0");
    client.create_power(manager, 1).expect("create power 1");
    client.wait_mode(0, Mode::On, 1, "initial On 0").unwrap();
    client.wait_mode(1, Mode::On, 1, "initial On 1").unwrap();

    // Off blanks to exact black and broadcasts Off to both live objects.
    client.set_mode(0, Mode::Off).expect("set off");
    client.wait_mode(0, Mode::Off, 2, "requester Off").unwrap();
    client
        .wait_mode(1, Mode::Off, 2, "second object Off")
        .unwrap();
    sess.wait_status(
        |s| s.get("dpms_status").is_some_and(|v| v == "0"),
        T,
        "dpms_status 0",
    );
    assert_eq!(state_field(&sess, "dpms_status"), "0");
    wait_exact(&sess, &black, 1, "exact black blank via set_mode");
    assert_eq!(
        client.mode_values(0),
        vec![WEnum::Value(Mode::On), WEnum::Value(Mode::Off)]
    );
    assert_eq!(
        client.mode_values(1),
        vec![WEnum::Value(Mode::On), WEnum::Value(Mode::Off)]
    );

    // Duplicate no-op Off sends truthful Off only to the requester without a
    // second state generation bump; the second object gets no extra event.
    client.set_mode(0, Mode::Off).expect("duplicate off");
    client
        .wait_mode(0, Mode::Off, 3, "requester truthful duplicate Off")
        .unwrap();
    client.sync().expect("sync after duplicate");
    assert_eq!(
        client.mode_values(0),
        vec![
            WEnum::Value(Mode::On),
            WEnum::Value(Mode::Off),
            WEnum::Value(Mode::Off)
        ]
    );
    assert_eq!(client.mode_values(1).len(), 2, "no duplicate broadcast");
    let (_, pixels) = sess.read_output().expect("blank output readable");
    assert_eq!(pixels, black);

    // Unknown wire enum value is ignored without a protocol error.
    client.send_raw_set_mode(0, 2).expect("raw invalid enum");
    client.sync().expect("sync after raw invalid enum");
    assert_eq!(state_field(&sess, "dpms_status"), "0");
    let (_, pixels) = sess.read_output().expect("blank output still readable");
    assert_eq!(pixels, black);
    assert_eq!(client.mode_values(0).len(), 3, "invalid enum ignored");
    assert_eq!(client.mode_values(1).len(), 2, "invalid enum ignored");
    assert!(
        client.protocol_error_detail().is_none(),
        "invalid enum must not raise a protocol error"
    );

    // On restores the exact prior scene and broadcasts On to both objects.
    client.set_mode(0, Mode::On).expect("set on");
    client.wait_mode(0, Mode::On, 4, "requester On").unwrap();
    client
        .wait_mode(1, Mode::On, 3, "second object On")
        .unwrap();
    sess.wait_status(
        |s| s.get("dpms_status").is_some_and(|v| v == "1"),
        T,
        "dpms_status 1",
    );
    wait_exact(&sess, &solid_full(COL_A), 1, "restored scene A");
    assert_eq!(
        client.mode_values(1),
        vec![
            WEnum::Value(Mode::On),
            WEnum::Value(Mode::Off),
            WEnum::Value(Mode::On)
        ]
    );
    assert!(client.protocol_error_detail().is_none());
    sess.quit();
}

#[test]
fn output_power_destroy_manager_semantics_and_initial_mode_while_blanked() {
    let (mut sess, _a) = start_wm_with_a();
    let black = solid_full(SECURE_BLANK);
    let mut client = PowerClient::connect(&sess.socket_path, true).expect("power client");
    let m0 = client.bind_manager(1).expect("bind manager 0");
    client.create_power(m0, 0).expect("create power 0");
    client.create_power(m0, 1).expect("create power 1");
    client.wait_mode(0, Mode::On, 1, "initial On 0").unwrap();
    client.wait_mode(1, Mode::On, 1, "initial On 1").unwrap();

    // Destroying one power object removes only that object.
    client.destroy_power(1).expect("destroy power 1");
    client.sync().expect("sync after destroy object");

    // Manager destroy leaves existing objects valid; rebind works.
    let m1 = client.bind_manager(1).expect("bind manager 1");
    client.create_power(m1, 2).expect("create power 2");
    client.wait_mode(2, Mode::On, 1, "initial On 2").unwrap();
    client.destroy_manager(m1).expect("destroy manager 1");
    client.sync().expect("sync after manager destroy");
    assert!(client.protocol_error_detail().is_none());

    // A state change reaches the surviving object created by the destroyed
    // manager and the requester; the destroyed object gets nothing.
    client.set_mode(0, Mode::Off).expect("set off");
    client.wait_mode(0, Mode::Off, 2, "requester Off").unwrap();
    client
        .wait_mode(2, Mode::Off, 2, "object after manager destroy Off")
        .unwrap();
    client.sync().expect("sync after off");
    assert_eq!(client.mode_values(1).len(), 1, "destroyed object inert");
    assert_eq!(client.mode_values(2).len(), 2);
    wait_exact(&sess, &black, 1, "blank via set_mode");

    // Rebinding works and a new object created while blanked immediately
    // receives the truthful current mode Off.
    let m2 = client.bind_manager(1).expect("rebind manager");
    client.create_power(m2, 3).expect("create power 3");
    client
        .wait_mode(3, Mode::Off, 1, "initial Off while blanked")
        .unwrap();
    assert_eq!(client.mode_values(3), vec![WEnum::Value(Mode::Off)]);

    client.set_mode(0, Mode::On).expect("set on");
    client
        .wait_mode(0, Mode::On, 3, "requester restored On")
        .unwrap();
    client
        .wait_mode(2, Mode::On, 3, "surviving object On")
        .unwrap();
    client.wait_mode(3, Mode::On, 2, "new object On").unwrap();
    wait_exact(&sess, &solid_full(COL_A), 1, "scene restored");
    assert!(client.protocol_error_detail().is_none());
    sess.quit();
}

#[test]
fn output_power_bounds_disconnect_cleanup_and_foreign_output_rejection() {
    let mut sess = start_session();
    let mut clients: Vec<PowerClient> = Vec::new();

    // Connection 1: eight objects succeed, the ninth is inert.
    let mut c1 = PowerClient::connect(&sess.socket_path, true).expect("client 1");
    let m1 = c1.bind_manager(1).expect("manager 1");
    for label in 0..8 {
        c1.create_power(m1, label).expect("create live power");
    }
    c1.sync().expect("sync 8 objects");
    for label in 0..8 {
        assert_eq!(c1.mode_values(label), vec![WEnum::Value(Mode::On)]);
    }
    c1.create_power(m1, 8).expect("create over-limit power");
    c1.sync().expect("sync over-limit");
    assert!(c1.mode_values(8).is_empty(), "over-limit object inert");
    c1.set_mode(8, Mode::Off).expect("inert set_mode");
    c1.sync().expect("sync inert set_mode");
    assert_eq!(
        state_field(&sess, "dpms_status"),
        "1",
        "inert object no state change"
    );
    assert!(c1.protocol_error_detail().is_none());

    // Destroying one object frees a per-connection slot for a new object.
    c1.destroy_power(7).expect("destroy power 7");
    c1.sync().expect("sync destroy");
    c1.create_power(m1, 9).expect("create after destroy");
    c1.wait_mode(9, Mode::On, 1, "replacement object On")
        .unwrap();
    assert_eq!(c1.mode_values(9), vec![WEnum::Value(Mode::On)]);

    clients.push(c1);
    for _ in 2..=4u32 {
        let mut client = PowerClient::connect(&sess.socket_path, true).expect("client 2..4");
        let manager = client.bind_manager(1).expect("manager 2..4");
        for label in 0..8 {
            client
                .create_power(manager, label)
                .expect("create bound power");
        }
        client.sync().expect("sync client 2..4");
        clients.push(client);
    }

    // Session-wide bound (32) is full: a fifth connection gets an inert
    // object whose set_mode changes nothing.
    let mut c5 = PowerClient::connect(&sess.socket_path, true).expect("client 5");
    let m5 = c5.bind_manager(1).expect("manager 5");
    c5.create_power(m5, 0).expect("create over session bound");
    c5.sync().expect("sync c5");
    assert!(c5.mode_values(0).is_empty(), "session-bound object inert");
    c5.set_mode(0, Mode::Off)
        .expect("session-bound inert set_mode");
    c5.sync().expect("sync c5 inert");
    assert_eq!(state_field(&sess, "dpms_status"), "1");
    assert!(c5.protocol_error_detail().is_none());

    // Disconnecting a client drops its records and frees capacity.
    let before_disconnect = u64_field(&sess.status(), "active_connections");
    clients.remove(1); // drops connection 2
    sess.wait_status(
        |s| {
            s.get("active_connections")
                .and_then(|v| v.parse::<u64>().ok())
                .is_some_and(|count| count < before_disconnect)
        },
        T,
        "disconnect cleanup",
    );
    let mut label = 1usize;
    let deadline = Instant::now() + T;
    loop {
        c5.create_power(m5, label).expect("create after disconnect");
        c5.sync().expect("sync after disconnect");
        if c5.mode_values(label) == vec![WEnum::Value(Mode::On)] {
            break;
        }
        c5.destroy_power(label).expect("destroy inert retry");
        c5.sync().expect("sync destroy retry");
        assert!(
            Instant::now() < deadline,
            "disconnect did not free output-power capacity"
        );
        label += 1;
        std::thread::sleep(Duration::from_millis(5));
    }

    // A foreign/unbound wl_output object id is rejected by the transport
    // before the manager handler; the valid session stays healthy.
    let mut bad = PowerClient::connect(&sess.socket_path, true).expect("bad client");
    let bm = bad.bind_manager(1).expect("bad manager");
    let new_id = bad.manager_id(bm).expect("bad manager id") + 1;
    bad.send_raw_get_output_power(bm, 0x00ff_0000, new_id)
        .expect("raw foreign output create");
    assert!(
        bad.wait_protocol_error(T).is_some(),
        "unknown output object id must be rejected by the transport"
    );
    drop(bad);

    assert_eq!(sess.status()["phase"], "running");
    c5.set_mode(label, Mode::Off)
        .expect("healthy set_mode after bad client");
    c5.wait_mode(label, Mode::Off, 2, "healthy Off after bad client")
        .unwrap();
    sess.wait_status(
        |s| s.get("dpms_status").is_some_and(|v| v == "0"),
        T,
        "healthy dpms off",
    );
    assert!(c5.protocol_error_detail().is_none());
    sess.quit();
}

#[test]
fn output_power_lock_precedence_and_unlock_blank_or_scene() {
    let (mut sess, _a) = start_wm_with_a();
    let black = solid_full(SECURE_BLANK);
    let lock_scene = solid_full(LOCK_COL);
    let mut client = PowerClient::connect(&sess.socket_path, true).expect("power client");
    let manager = client.bind_manager(1).expect("bind manager");
    client.create_power(manager, 0).expect("create power 0");
    client.wait_mode(0, Mode::On, 1, "initial On").unwrap();

    // Blank before lock.
    client.set_mode(0, Mode::Off).expect("set off");
    client
        .wait_mode(0, Mode::Off, 2, "Off before lock")
        .unwrap();
    wait_exact(&sess, &black, 1, "blank before lock");

    // Lock while off: secure lock scene takes precedence.
    let mut lock =
        LockFixtureClient::connect(&sess.lock_socket_path, true).expect("lock fixture client");
    lock.lock_and_commit(LOCK_COL, 320, 240, T)
        .expect("lock and commit");
    lock.wait_locked(T).expect("locked event");
    sess.wait_status(
        |s| s.get("lock_phase").is_some_and(|v| v == "locked"),
        T,
        "session locked",
    );
    wait_exact(&sess, &lock_scene, 1, "lock scene over blank");
    assert_eq!(state_field(&sess, "dpms_status"), "0");

    // set_mode is allowed while locked, updates authority state and sends
    // mode events, but the secure lock scene stays presented.
    client.set_mode(0, Mode::On).expect("On while locked");
    client
        .wait_mode(0, Mode::On, 3, "On event while locked")
        .unwrap();
    sess.wait_status(
        |s| s.get("dpms_status").is_some_and(|v| v == "1"),
        T,
        "dpms on while locked",
    );
    wait_quiet(&sess, "locked on quiet");
    let (_, pixels) = sess.read_output().expect("lock output after on");
    assert_eq!(pixels, lock_scene, "On while locked keeps lock scene");

    client.set_mode(0, Mode::Off).expect("Off while locked");
    client
        .wait_mode(0, Mode::Off, 4, "Off event while locked")
        .unwrap();
    sess.wait_status(
        |s| s.get("dpms_status").is_some_and(|v| v == "0"),
        T,
        "dpms off while locked",
    );
    wait_quiet(&sess, "locked off quiet");
    let (_, pixels) = sess.read_output().expect("lock output after off");
    assert_eq!(pixels, lock_scene, "Off while locked keeps lock scene");

    // Unlock while off shows the blank, never locked or ordinary content.
    lock.unlock_and_destroy().expect("unlock");
    sess.wait_status(
        |s| s.get("lock_phase").is_some_and(|v| v == "unlocked"),
        T,
        "unlocked",
    );
    wait_exact(&sess, &black, 1, "unlock while off stays blank");

    // Enabling after unlock restores the ordinary scene.
    client.set_mode(0, Mode::On).expect("On after unlock");
    client
        .wait_mode(0, Mode::On, 5, "On event after unlock")
        .unwrap();
    wait_exact(&sess, &solid_full(COL_A), 1, "ordinary scene restored");

    // Lock/unlock while DPMS is enabled restores the ordinary scene on unlock.
    let mut lock2 =
        LockFixtureClient::connect(&sess.lock_socket_path, true).expect("second lock client");
    lock2
        .lock_and_commit(LOCK_COL, 320, 240, T)
        .expect("second lock");
    lock2.wait_locked(T).expect("second locked");
    sess.wait_status(
        |s| s.get("lock_phase").is_some_and(|v| v == "locked"),
        T,
        "session locked again",
    );
    wait_exact(&sess, &lock_scene, 1, "second lock scene");
    lock2.unlock_and_destroy().expect("second unlock");
    sess.wait_status(
        |s| s.get("lock_phase").is_some_and(|v| v == "unlocked"),
        T,
        "unlocked again",
    );
    wait_exact(&sess, &solid_full(COL_A), 1, "unlock while on shows scene");
    assert!(client.protocol_error_detail().is_none());
    sess.quit();
}

#[test]
fn output_power_worker_sigkill_while_off_recovers_blank_and_restores_scene() {
    let (mut sess, mut a) = start_wm_with_a();
    let black = solid_full(SECURE_BLANK);
    let mut client = PowerClient::connect(&sess.socket_path, true).expect("power client");
    let manager = client.bind_manager(1).expect("bind manager");
    client.create_power(manager, 0).expect("create power 0");
    client.wait_mode(0, Mode::On, 1, "initial On").unwrap();

    client.set_mode(0, Mode::Off).expect("set off");
    client
        .wait_mode(0, Mode::Off, 2, "Off before kill")
        .unwrap();
    wait_exact(&sess, &black, 1, "blank before commit");
    a.commit_solid(COL_B, 320, 240, T)
        .expect("commit B while blanked");
    wait_quiet(&sess, "hidden commit before kill");

    let epoch = sess.epoch();
    let accepted_before = u64_field(&sess.status(), "accepted_connections");
    sess.kill_worker(Signal::KILL);
    sess.wait_epoch_running(epoch + 1, T);
    wait_exact(&sess, &black, epoch + 1, "worker recovery blank");
    assert_eq!(
        u64_field(&sess.status(), "accepted_connections"),
        accepted_before,
        "worker replacement must not reconnect the power client"
    );
    assert_eq!(state_field(&sess, "dpms_status"), "0");

    client.set_mode(0, Mode::On).expect("set on after recovery");
    client
        .wait_mode(0, Mode::On, 3, "On after recovery")
        .unwrap();
    wait_exact(
        &sess,
        &solid_full(COL_B),
        epoch + 1,
        "enable after recovery restores retained B",
    );
    a.commit_solid(COL_C, 320, 240, T)
        .expect("commit C after recovery");
    wait_exact(
        &sess,
        &solid_full(COL_C),
        epoch + 1,
        "original connection presents C after recovery",
    );
    assert!(client.protocol_error_detail().is_none());
    sess.quit();
}

#[test]
fn output_power_control_command_and_set_mode_share_state() {
    let (mut sess, _a) = start_wm_with_a();
    let black = solid_full(SECURE_BLANK);
    let mut client = PowerClient::connect(&sess.socket_path, true).expect("power client");
    let manager = client.bind_manager(1).expect("bind manager");
    client.create_power(manager, 0).expect("create power 0");
    client.wait_mode(0, Mode::On, 1, "initial On").unwrap();

    // Control command state change is broadcast to bound power-control clients.
    assert_eq!(ctl_ok(&sess, "omarchy-dpms disable").trim(), "ok dpms off");
    client
        .wait_mode(0, Mode::Off, 2, "Off from control disable")
        .unwrap();
    assert_eq!(state_field(&sess, "dpms_status"), "0");
    wait_exact(&sess, &black, 1, "blank from control disable");
    assert_eq!(ctl_ok(&sess, "omarchy-dpms enable").trim(), "ok dpms on");
    client
        .wait_mode(0, Mode::On, 3, "On from control enable")
        .unwrap();
    assert_eq!(state_field(&sess, "dpms_status"), "1");
    wait_exact(&sess, &solid_full(COL_A), 1, "restored from control enable");

    // set_mode state change is visible in dpms_status and omarchy-state.
    client.set_mode(0, Mode::Off).expect("set off");
    client
        .wait_mode(0, Mode::Off, 4, "Off from set_mode")
        .unwrap();
    sess.wait_status(
        |s| s.get("dpms_status").is_some_and(|v| v == "0"),
        T,
        "dpms_status 0 after set_mode",
    );
    assert_eq!(sess.status()["dpms_status"], "0");
    assert_eq!(state_field(&sess, "dpms_status"), "0");
    wait_exact(&sess, &black, 1, "blank from set_mode");
    client.set_mode(0, Mode::On).expect("set on");
    client
        .wait_mode(0, Mode::On, 5, "On from set_mode")
        .unwrap();
    assert_eq!(sess.status()["dpms_status"], "1");
    wait_exact(&sess, &solid_full(COL_A), 1, "restored from set_mode");
    assert!(client.protocol_error_detail().is_none());
    sess.quit();
}
