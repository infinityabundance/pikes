//! Default-suite tests for bounded real `ext-idle-notify-v1` (v2) authority
//! support: global discovery/bind, timeout 0, activity reset and resume,
//! multiple timeouts, manager/notification destroy, per-connection and global
//! bounds, disconnect cleanup, foreign seat fail-closed, lock behavior, worker
//! SIGKILL recovery and the distinction between genuine seat input and the
//! agent target-bound input primitive.

mod common;

use std::collections::BTreeMap;
use std::io::Write;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::{Duration, Instant};

use common::capture::{array_field, bool_field, str_field, u64_field};
use common::surface::SurfaceClient;
use common::{LockFixtureClient, SessionProc};
use pikes::core::control::{
    validate_response_envelope, ControlCommand, InputAction, InspectTarget, JsonValue,
};
use rustix::event::{poll, PollFd, PollFlags, Timespec};
use rustix::process::Signal;
use wayland_client::backend::WaylandError;
use wayland_client::globals::{registry_queue_init, GlobalList, GlobalListContents};
use wayland_client::protocol::{wl_registry, wl_seat};
use wayland_client::{delegate_noop, Connection, Dispatch, EventQueue, Proxy, QueueHandle};
use wayland_protocols::ext::idle_notify::v1::client::ext_idle_notification_v1::{
    self, ExtIdleNotificationV1,
};
use wayland_protocols::ext::idle_notify::v1::client::ext_idle_notifier_v1::{
    self, ExtIdleNotifierV1,
};

const T: Duration = Duration::from_secs(10);
const KEY_A: u32 = 30;
const LOCK_COL: [u8; 4] = [0x12, 0x34, 0x56, 0xFF];
const TARGET_COL: [u8; 4] = [0x70, 0x80, 0x90, 0xFF];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ObservedIdle {
    Idled,
    Resumed,
}

#[derive(Default)]
struct NotificationObs {
    idled: usize,
    resumed: usize,
    events: Vec<ObservedIdle>,
}

#[derive(Default)]
struct IdleState {
    notifications: BTreeMap<u32, NotificationObs>,
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for IdleState {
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

impl Dispatch<ExtIdleNotifierV1, ()> for IdleState {
    fn event(
        _state: &mut Self,
        _proxy: &ExtIdleNotifierV1,
        _event: ext_idle_notifier_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ExtIdleNotificationV1, ()> for IdleState {
    fn event(
        state: &mut Self,
        proxy: &ExtIdleNotificationV1,
        event: ext_idle_notification_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        let id = proxy.id().protocol_id();
        let obs = state.notifications.entry(id).or_default();
        match event {
            ext_idle_notification_v1::Event::Idled => {
                obs.idled += 1;
                obs.events.push(ObservedIdle::Idled);
            }
            ext_idle_notification_v1::Event::Resumed => {
                obs.resumed += 1;
                obs.events.push(ObservedIdle::Resumed);
            }
            _ => {}
        }
    }
}

delegate_noop!(IdleState: ignore wl_seat::WlSeat);

struct IdleClient {
    conn: Connection,
    event_queue: EventQueue<IdleState>,
    state: IdleState,
    globals: GlobalList,
    seat: wl_seat::WlSeat,
    raw_socket: UnixStream,
    managers: Vec<ExtIdleNotifierV1>,
    notifications: BTreeMap<usize, (u32, ExtIdleNotificationV1)>,
}

impl IdleClient {
    fn connect(socket_path: &Path) -> Result<Self, String> {
        let stream = UnixStream::connect(socket_path).map_err(|e| format!("connect: {e}"))?;
        let raw_socket = stream
            .try_clone()
            .map_err(|e| format!("clone raw socket: {e}"))?;
        let conn = Connection::from_socket(stream).map_err(|e| format!("from_socket: {e:?}"))?;
        let (globals, event_queue) =
            registry_queue_init::<IdleState>(&conn).map_err(|e| format!("globals: {e:?}"))?;
        let qh = event_queue.handle();
        let seat: wl_seat::WlSeat = globals
            .bind(&qh, 5..=5, ())
            .map_err(|e| format!("bind wl_seat: {e:?}"))?;
        let mut client = Self {
            conn,
            event_queue,
            state: IdleState::default(),
            globals,
            seat,
            raw_socket,
            managers: Vec::new(),
            notifications: BTreeMap::new(),
        };
        client.roundtrip()?;
        Ok(client)
    }

    fn advertised_version(&self, interface: &str) -> Option<u32> {
        self.globals.contents().with_list(|list| {
            list.iter()
                .find(|global| global.interface == interface)
                .map(|global| global.version)
        })
    }

    fn seat_id(&self) -> u32 {
        self.seat.id().protocol_id()
    }

    /// Bind extra seats so this returns a protocol id well above the object
    /// ids of a fresh connection (used as a foreign seat argument).
    fn bind_extra_seat_far(&mut self) -> Result<u32, String> {
        let qh = self.event_queue.handle();
        let mut last = 0;
        for _ in 0..16 {
            let seat: wl_seat::WlSeat = self
                .globals
                .bind(&qh, 5..=5, ())
                .map_err(|e| format!("bind extra seat: {e:?}"))?;
            last = seat.id().protocol_id();
        }
        self.flush()?;
        Ok(last)
    }

    fn roundtrip(&mut self) -> Result<(), String> {
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))?;
        self.event_queue
            .roundtrip(&mut self.state)
            .map_err(|e| format!("roundtrip: {e:?}"))?;
        Ok(())
    }

    fn flush(&self) -> Result<(), String> {
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    fn bind_notifier(&mut self) -> Result<usize, String> {
        let qh = self.event_queue.handle();
        let manager: ExtIdleNotifierV1 = self
            .globals
            .bind(&qh, 2..=2, ())
            .map_err(|e| format!("bind ext_idle_notifier_v1: {e:?}"))?;
        self.managers.push(manager);
        self.flush()?;
        Ok(self.managers.len() - 1)
    }

    fn create_notification(
        &mut self,
        label: usize,
        manager_index: usize,
        timeout: u32,
        input_variant: bool,
    ) -> Result<(), String> {
        let manager = self
            .managers
            .get(manager_index)
            .cloned()
            .ok_or_else(|| format!("manager {manager_index} missing"))?;
        let qh = self.event_queue.handle();
        let notification = if input_variant {
            manager.get_input_idle_notification(timeout, &self.seat, &qh, ())
        } else {
            manager.get_idle_notification(timeout, &self.seat, &qh, ())
        };
        let id = notification.id().protocol_id();
        self.state
            .notifications
            .insert(id, NotificationObs::default());
        self.notifications.insert(label, (id, notification));
        self.flush()
    }

    fn destroy_notification(&mut self, label: usize) -> Result<(), String> {
        let (id, notification) = self
            .notifications
            .remove(&label)
            .ok_or_else(|| format!("notification {label} missing"))?;
        self.state.notifications.remove(&id);
        notification.destroy();
        self.flush()
    }

    fn destroy_notifier(&mut self, index: usize) -> Result<(), String> {
        if index >= self.managers.len() {
            return Err(format!("manager {index} missing"));
        }
        let manager = self.managers.remove(index);
        manager.destroy();
        self.flush()
    }

    fn notification_id(&self, label: usize) -> Result<u32, String> {
        self.notifications
            .get(&label)
            .map(|(id, _)| *id)
            .ok_or_else(|| format!("notification {label} missing"))
    }

    fn obs(&self, label: usize) -> NotificationObs {
        let Ok(id) = self.notification_id(label) else {
            return NotificationObs::default();
        };
        let Some(obs) = self.state.notifications.get(&id) else {
            return NotificationObs::default();
        };
        NotificationObs {
            idled: obs.idled,
            resumed: obs.resumed,
            events: obs.events.clone(),
        }
    }

    fn idled_count(&self, label: usize) -> usize {
        self.obs(label).idled
    }

    fn resumed_count(&self, label: usize) -> usize {
        self.obs(label).resumed
    }

    fn events(&self, label: usize) -> Vec<ObservedIdle> {
        self.obs(label).events
    }

    fn wait_idled(&mut self, label: usize, count: usize, timeout: Duration) -> Result<(), String> {
        let id = self.notification_id(label)?;
        self.wait_until(
            timeout,
            |state| {
                state
                    .notifications
                    .get(&id)
                    .is_some_and(|obs| obs.idled >= count)
            },
            &format!("notification {label} idled count {count}"),
        )
    }

    fn wait_resumed(
        &mut self,
        label: usize,
        count: usize,
        timeout: Duration,
    ) -> Result<(), String> {
        let id = self.notification_id(label)?;
        self.wait_until(
            timeout,
            |state| {
                state
                    .notifications
                    .get(&id)
                    .is_some_and(|obs| obs.resumed >= count)
            },
            &format!("notification {label} resumed count {count}"),
        )
    }

    fn pump_for(&mut self, duration: Duration) -> Result<(), String> {
        let deadline = Instant::now() + duration;
        loop {
            self.event_queue
                .dispatch_pending(&mut self.state)
                .map_err(|e| format!("dispatch: {e:?}"))?;
            let now = Instant::now();
            if now >= deadline {
                return Ok(());
            }
            let remaining = deadline.saturating_duration_since(now);
            let ms = remaining.as_millis().clamp(1, 10) as i64;
            let ts = Timespec {
                tv_sec: 0,
                tv_nsec: ms * 1_000_000,
            };
            let Some(guard) = self.event_queue.prepare_read() else {
                continue;
            };
            let fd = guard.connection_fd();
            let mut pfds = [PollFd::from_borrowed_fd(fd, PollFlags::IN)];
            let ready = matches!(poll(&mut pfds, Some(&ts)), Ok(n) if n > 0);
            if ready {
                match guard.read() {
                    Ok(_) => {}
                    Err(WaylandError::Io(e)) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                    Err(e) => return Err(format!("read: {e:?}")),
                }
            } else {
                drop(guard);
            }
        }
    }

    fn wait_until<F>(&mut self, timeout: Duration, mut pred: F, what: &str) -> Result<(), String>
    where
        F: FnMut(&IdleState) -> bool,
    {
        let deadline = Instant::now() + timeout;
        loop {
            self.event_queue
                .dispatch_pending(&mut self.state)
                .map_err(|e| format!("dispatch: {e:?}"))?;
            if pred(&self.state) {
                return Ok(());
            }
            if Instant::now() >= deadline {
                return Err(format!("timeout waiting for {what}"));
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            let ms = remaining.as_millis().clamp(1, 10) as i64;
            let ts = Timespec {
                tv_sec: 0,
                tv_nsec: ms * 1_000_000,
            };
            let Some(guard) = self.event_queue.prepare_read() else {
                continue;
            };
            let fd = guard.connection_fd();
            let mut pfds = [PollFd::from_borrowed_fd(fd, PollFlags::IN)];
            let ready = matches!(poll(&mut pfds, Some(&ts)), Ok(n) if n > 0);
            if ready {
                match guard.read() {
                    Ok(_) => {}
                    Err(WaylandError::Io(e)) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                    Err(e) => return Err(format!("read: {e:?}")),
                }
            } else {
                drop(guard);
            }
        }
    }

    fn wait_protocol_error(&mut self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        loop {
            if self.conn.protocol_error().is_some() {
                return true;
            }
            let _ = self.event_queue.dispatch_pending(&mut self.state);
            if self.conn.protocol_error().is_some() {
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            let Some(guard) = self.event_queue.prepare_read() else {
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

    /// Send a correct raw `get_idle_notification` request naming `seat_id`.
    /// Used to inject a foreign seat protocol id that the typed client API
    /// cannot express on this connection.
    fn send_get_idle_notification_raw(
        &self,
        manager_index: usize,
        timeout: u32,
        seat_id: u32,
    ) -> Result<(), String> {
        let manager = self
            .managers
            .get(manager_index)
            .ok_or_else(|| format!("manager {manager_index} missing"))?;
        let object = manager.id().protocol_id();
        // The manager was the most recently created object; the next client
        // id is a valid new_id slot for the server object map.
        let new_id = object + 1;
        let mut message = Vec::with_capacity(20);
        message.extend_from_slice(&object.to_ne_bytes());
        message.extend_from_slice(&((20u32 << 16) | 1u32).to_ne_bytes());
        message.extend_from_slice(&new_id.to_ne_bytes());
        message.extend_from_slice(&timeout.to_ne_bytes());
        message.extend_from_slice(&seat_id.to_ne_bytes());
        (&self.raw_socket)
            .write_all(&message)
            .map_err(|e| format!("write raw get_idle_notification: {e}"))
    }
}

fn start_wm() -> SessionProc {
    let sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    sess
}

fn ctl_ok(sess: &SessionProc, command: &str) -> String {
    let response = sess.ctl(command);
    assert!(
        response.starts_with("ok"),
        "ctl {command:?} failed: {response}"
    );
    response
}

/// Genuine synthetic seat input: one pointer-move event (no held state).
fn seat_activity(sess: &SessionProc) {
    ctl_ok(sess, "synthetic-pointer-move 12 16");
}

fn wait_quiet(sess: &SessionProc, what: &str) {
    sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("restoring").is_some_and(|v| v == "0")
                && s.get("in_flight").is_some_and(|v| v == "0")
                && s.get("pending_callbacks").is_some_and(|v| v == "0")
        },
        T,
        what,
    );
}

fn active_connections(sess: &SessionProc) -> usize {
    sess.status()["active_connections"]
        .parse()
        .expect("active_connections")
}

fn wait_connections_at_most(sess: &SessionProc, baseline: usize, what: &str) {
    sess.wait_status(
        |s| {
            s.get("active_connections")
                .and_then(|v| v.parse::<usize>().ok())
                .is_some_and(|count| count <= baseline)
        },
        T,
        what,
    );
}

fn inspect_workspace(sess: &SessionProc) -> JsonValue {
    sess.control_cmd(&ControlCommand::Inspect {
        target: InspectTarget::Workspace,
    })
}

fn window_id_for_app(sess: &SessionProc, app_id: &str) -> u64 {
    let workspace = inspect_workspace(sess);
    array_field(&workspace, "windows")
        .iter()
        .find(|window| window.field("app_id").and_then(JsonValue::as_str) == Some(app_id))
        .and_then(|window| window.field("window_id").and_then(JsonValue::as_u64))
        .unwrap_or_else(|| panic!("window {app_id} missing from inspect workspace"))
}

fn session_and_layout(sess: &SessionProc) -> (String, u64) {
    let workspace = inspect_workspace(sess);
    (
        str_field(&workspace, "authority_session_id").to_string(),
        u64_field(&workspace, "layout_generation"),
    )
}

#[test]
fn idle_notify_discovers_v2_zero_timeout_and_resumes() {
    let mut sess = start_wm();
    let mut client = IdleClient::connect(&sess.socket_path).expect("connect idle client");
    assert_eq!(
        client.advertised_version("ext_idle_notifier_v1"),
        Some(2),
        "ext_idle_notifier_v1 must advertise implemented version 2"
    );
    let manager = client.bind_notifier().expect("bind notifier");
    client
        .create_notification(1, manager, 0, false)
        .expect("create zero-timeout notification");
    client
        .create_notification(2, manager, 0, true)
        .expect("create zero-timeout input notification (v2)");
    client
        .wait_idled(1, 1, T)
        .expect("zero timeout idles promptly");
    client
        .wait_idled(2, 1, T)
        .expect("input zero timeout idles promptly");
    assert_eq!(client.resumed_count(1), 0);
    assert_eq!(client.resumed_count(2), 0);

    seat_activity(&sess);
    client
        .wait_resumed(1, 1, T)
        .expect("resumed after activity");
    client
        .wait_resumed(2, 1, T)
        .expect("input notification resumed after activity");
    client.wait_idled(1, 2, T).expect("zero timeout re-arms");
    client
        .wait_idled(2, 2, T)
        .expect("input zero timeout re-arms");
    client.pump_for(Duration::from_millis(50)).expect("pump");
    assert_eq!(
        client.events(1),
        vec![
            ObservedIdle::Idled,
            ObservedIdle::Resumed,
            ObservedIdle::Idled
        ]
    );
    assert_eq!(
        client.events(2),
        vec![
            ObservedIdle::Idled,
            ObservedIdle::Resumed,
            ObservedIdle::Idled
        ]
    );
    assert_eq!(client.idled_count(1), 2);
    assert_eq!(client.resumed_count(1), 1);
    drop(client);
    sess.quit();
}

#[test]
fn idle_notify_activity_before_deadline_resets_and_after_idle_rearms() {
    let mut sess = start_wm();
    let mut client = IdleClient::connect(&sess.socket_path).expect("connect idle client");
    let manager = client.bind_notifier().expect("bind notifier");
    client
        .create_notification(1, manager, 800, false)
        .expect("create notification");
    client
        .pump_for(Duration::from_millis(450))
        .expect("pump before deadline");
    assert_eq!(client.idled_count(1), 0);

    // Activity at ~450 ms; the original 800 ms deadline would fire at ~800 ms,
    // so pumping another 450 ms proves the timeout restarted.
    seat_activity(&sess);
    client
        .pump_for(Duration::from_millis(450))
        .expect("pump past original deadline");
    assert_eq!(
        client.idled_count(1),
        0,
        "activity before deadline must restart the timeout"
    );
    assert_eq!(client.resumed_count(1), 0);
    client
        .wait_idled(1, 1, T)
        .expect("idles after restarted timeout");

    seat_activity(&sess);
    client
        .wait_resumed(1, 1, T)
        .expect("activity after idle resumes");
    client
        .pump_for(Duration::from_millis(450))
        .expect("pump before re-armed deadline");
    assert_eq!(client.idled_count(1), 1);
    client
        .wait_idled(1, 2, T)
        .expect("re-armed timeout idles again");
    assert_eq!(client.idled_count(1), 2);
    assert_eq!(client.resumed_count(1), 1);
    drop(client);
    sess.quit();
}

#[test]
fn idle_notify_multiple_timeouts_idle_in_deadline_order() {
    let mut sess = start_wm();
    let mut client = IdleClient::connect(&sess.socket_path).expect("connect idle client");
    let manager = client.bind_notifier().expect("bind notifier");
    client
        .create_notification(1, manager, 600, false)
        .expect("create long notification");
    client
        .create_notification(2, manager, 250, true)
        .expect("create short input notification");
    client
        .wait_idled(2, 1, T)
        .expect("shorter timeout idles first");
    assert_eq!(client.idled_count(1), 0);
    client
        .wait_idled(1, 1, T)
        .expect("longer timeout idles later");
    client.pump_for(Duration::from_millis(50)).expect("pump");
    assert_eq!(client.idled_count(2), 1);
    assert_eq!(client.idled_count(1), 1);
    drop(client);
    sess.quit();
}

#[test]
fn idle_notify_manager_destroy_keeps_notifications_and_destroy_frees_slots() {
    let mut sess = start_wm();
    let mut client = IdleClient::connect(&sess.socket_path).expect("connect idle client");
    let manager = client.bind_notifier().expect("bind notifier");
    client
        .create_notification(1, manager, 0, false)
        .expect("create notification");
    client.wait_idled(1, 1, T).expect("initial idle");

    // Manager destroy keeps notification objects valid.
    client.destroy_notifier(manager).expect("destroy manager");
    client.roundtrip().expect("roundtrip manager destroy");
    seat_activity(&sess);
    client
        .wait_resumed(1, 1, T)
        .expect("notification still valid after manager destroy");
    client
        .wait_idled(1, 2, T)
        .expect("notification still emits after manager destroy");

    // Notification destroy removes the record; the freed manager slot allows
    // rebinding and the new notification works.
    client
        .destroy_notification(1)
        .expect("destroy notification");
    client.roundtrip().expect("roundtrip notification destroy");
    let manager = client.bind_notifier().expect("rebind manager");
    client
        .create_notification(2, manager, 0, true)
        .expect("create notification after destroy");
    client.wait_idled(2, 1, T).expect("new notification idles");
    drop(client);
    sess.quit();
}

#[test]
fn idle_notify_per_connection_and_global_bounds_and_cleanup() {
    let mut sess = start_wm();
    let baseline = active_connections(&sess);

    // Per-connection bound is 16; destroying one notification frees a slot and
    // the 17th live creation fails closed with a protocol error.
    let mut per_conn = IdleClient::connect(&sess.socket_path).expect("connect per-connection");
    let manager = per_conn
        .bind_notifier()
        .expect("bind per-connection notifier");
    for label in 0..16usize {
        per_conn
            .create_notification(label, manager, 60_000, false)
            .expect("create within per-connection bound");
    }
    per_conn.roundtrip().expect("16 notifications roundtrip");
    per_conn
        .destroy_notification(0)
        .expect("destroy one notification");
    per_conn
        .create_notification(16, manager, 60_000, false)
        .expect("reuse freed per-connection slot");
    per_conn.roundtrip().expect("slot reuse roundtrip");
    let _ = per_conn.create_notification(17, manager, 60_000, false);
    assert!(
        per_conn.wait_protocol_error(T),
        "17th per-connection notification must fail closed"
    );
    drop(per_conn);
    wait_connections_at_most(&sess, baseline, "per-connection overflow cleanup");

    // Global bound is 64 (4 connections x 16); the next creation fails closed.
    let mut clients = Vec::new();
    for _ in 0..4 {
        let mut client = IdleClient::connect(&sess.socket_path).expect("connect global client");
        let manager = client.bind_notifier().expect("bind global notifier");
        for label in 0..16usize {
            client
                .create_notification(label, manager, 60_000, false)
                .expect("create within global bound");
        }
        client.roundtrip().expect("global batch roundtrip");
        clients.push(client);
    }
    let mut over = IdleClient::connect(&sess.socket_path).expect("connect over global bound");
    let over_manager = over.bind_notifier().expect("bind over notifier");
    let _ = over.create_notification(0, over_manager, 60_000, false);
    assert!(
        over.wait_protocol_error(T),
        "65th global notification must fail closed"
    );
    drop(over);
    drop(clients);
    wait_connections_at_most(&sess, baseline, "global overflow cleanup");

    // Disconnect cleanup freed every record: a fresh connection can create
    // the same per-connection set and receive real events.
    let mut fresh = IdleClient::connect(&sess.socket_path).expect("connect fresh");
    let manager = fresh.bind_notifier().expect("bind fresh notifier");
    for label in 0..16usize {
        let timeout = if label == 0 { 0 } else { 60_000 };
        fresh
            .create_notification(label, manager, timeout, false)
            .expect("fresh notifications after disconnect cleanup");
    }
    fresh.roundtrip().expect("fresh batch roundtrip");
    fresh
        .wait_idled(0, 1, T)
        .expect("fresh notification emits after cleanup");
    drop(fresh);
    wait_connections_at_most(&sess, baseline, "fresh client cleanup");

    // Per-connection manager bound is 4; the 5th bind fails closed.
    let mut managers = IdleClient::connect(&sess.socket_path).expect("connect manager bound");
    for _ in 0..4 {
        managers.bind_notifier().expect("manager within bound");
    }
    let _ = managers.bind_notifier();
    assert!(
        managers.wait_protocol_error(T),
        "5th per-connection manager must fail closed"
    );
    drop(managers);
    wait_connections_at_most(&sess, baseline, "manager overflow cleanup");
    sess.quit();
}

#[test]
fn idle_notify_foreign_seat_fails_closed_without_affecting_other_clients() {
    let mut sess = start_wm();
    let mut other = IdleClient::connect(&sess.socket_path).expect("connect other");
    let foreign_seat = other
        .bind_extra_seat_far()
        .expect("bind far foreign seat id");
    assert_ne!(foreign_seat, other.seat_id());

    let mut bad = IdleClient::connect(&sess.socket_path).expect("connect bad seat client");
    let manager = bad.bind_notifier().expect("bind bad notifier");
    bad.roundtrip().expect("bad roundtrip");
    bad.send_get_idle_notification_raw(manager, 60_000, foreign_seat)
        .expect("send raw foreign seat request");
    let rejected = bad.wait_protocol_error(Duration::from_millis(500)) || bad.roundtrip().is_err();
    assert!(rejected, "foreign wl_seat must fail closed");
    drop(bad);

    // The other connection is unaffected and its own idle notifications work.
    let other_manager = other.bind_notifier().expect("bind other notifier");
    other
        .create_notification(1, other_manager, 0, false)
        .expect("create other notification");
    other
        .wait_idled(1, 1, T)
        .expect("other client idles after foreign-seat rejection");
    drop(other);
    sess.quit();
}

#[test]
fn idle_notify_lock_keeps_timers_and_accepts_lock_screen_activity() {
    let mut sess = start_wm();
    let mut client = IdleClient::connect(&sess.socket_path).expect("connect idle client");
    let manager = client.bind_notifier().expect("bind notifier");
    client
        .create_notification(1, manager, 1200, false)
        .expect("create notification");
    client
        .pump_for(Duration::from_millis(700))
        .expect("pump before lock");
    assert_eq!(client.idled_count(1), 0);

    // Lock engagement is not user activity: the original deadline must not be
    // reset, so idle fires within ~500 ms of locking (a reset would take
    // ~1200 ms).
    let mut lock = LockFixtureClient::connect(&sess.lock_socket_path, false).expect("connect lock");
    lock.lock_and_commit(LOCK_COL, 320, 240, T)
        .expect("lock and commit");
    lock.wait_locked(T).expect("locked");
    assert_eq!(sess.status()["lock_phase"], "locked");
    client
        .wait_idled(1, 1, Duration::from_millis(700))
        .expect("lock transition must not reset idle timer");

    // Lock-screen seat input is genuine user activity and resumes the
    // notification; the timeout re-arms and idles again while locked.
    ctl_ok(&sess, &format!("synthetic-key {KEY_A} pressed"));
    ctl_ok(&sess, &format!("synthetic-key {KEY_A} released"));
    client
        .wait_resumed(1, 1, T)
        .expect("lock-screen input resumes idle");
    client
        .wait_idled(1, 2, T)
        .expect("idle re-arms while locked");
    assert_eq!(sess.status()["lock_phase"], "locked");
    lock.unlock_and_destroy().expect("unlock and destroy");
    sess.wait_status(
        |s| s.get("lock_phase").is_some_and(|v| v == "unlocked"),
        T,
        "unlock",
    );
    drop(client);
    sess.quit();
}

#[test]
fn idle_notify_worker_recovery_preserves_notification_state() {
    let mut sess = start_wm();
    let mut client = IdleClient::connect(&sess.socket_path).expect("connect idle client");
    let manager = client.bind_notifier().expect("bind notifier");
    client
        .create_notification(1, manager, 0, false)
        .expect("create notification");
    client.wait_idled(1, 1, T).expect("initial idle");
    wait_quiet(&sess, "pre-kill quiet");
    let before = sess.status();
    let accepted = before["accepted_connections"].clone();
    let active_ids = before["active_connection_ids"].clone();
    let epoch = sess.epoch();

    sess.kill_worker(Signal::KILL);
    sess.wait_epoch_running(epoch + 1, T);
    client
        .pump_for(Duration::from_millis(100))
        .expect("pump after worker recovery");
    assert_eq!(
        client.idled_count(1),
        1,
        "no duplicate idled across recovery"
    );
    assert_eq!(client.resumed_count(1), 0);
    let after = sess.status();
    assert_eq!(after["accepted_connections"], accepted);
    assert_eq!(after["active_connection_ids"], active_ids);

    seat_activity(&sess);
    client
        .wait_resumed(1, 1, T)
        .expect("activity after recovery resumes on original connection");
    client
        .wait_idled(1, 2, T)
        .expect("timeout re-arms after recovery");
    assert_eq!(client.idled_count(1), 2);
    drop(client);
    sess.quit();
}

#[test]
fn idle_notify_agent_target_bound_input_does_not_reset_seat_idle_timer() {
    let exe = std::fs::canonicalize(std::env::current_exe().expect("current test exe"))
        .expect("canonical test exe");
    let spec = format!("{},input", exe.display());
    let mut sess = SessionProc::launch_wm_with_controller_spec(1000, 3000, &spec);
    sess.wait_epoch_running(1, T);

    let mut target = SurfaceClient::connect(&sess.socket_path, true).expect("connect target");
    target
        .create_toplevel(1, "pikes.idle.target")
        .expect("create toplevel");
    target.commit_empty(1).expect("initial commit");
    target.wait_configure(1, 1, T).expect("initial configure");
    target.ack_latest_configure(1).expect("ack configure");
    target
        .commit_solid(1, TARGET_COL, 160, 120)
        .expect("map target");
    target.roundtrip().expect("target roundtrip");
    wait_quiet(&sess, "target mapped");
    target
        .wait_until(
            |s| !s.keyboard_enters.is_empty(),
            T,
            "target keyboard focus",
        )
        .expect("target focused");

    let mut client = IdleClient::connect(&sess.socket_path).expect("connect idle client");
    let manager = client.bind_notifier().expect("bind notifier");
    client
        .create_notification(1, manager, 800, false)
        .expect("create notification");
    client
        .pump_for(Duration::from_millis(450))
        .expect("pump before agent input");
    assert_eq!(client.idled_count(1), 0);

    let window_id = window_id_for_app(&sess, "pikes.idle.target");
    let (session_id, layout_generation) = session_and_layout(&sess);
    let command = ControlCommand::Input {
        window_id,
        expected_layout_generation: Some(layout_generation),
        expected_hierarchy_generation: None,
        expected_session_id: session_id,
        action: InputAction::Key {
            keycode: KEY_A,
            modifiers: 0,
        },
    };
    let raw = sess.control(&command.render_request_json());
    let reply = validate_response_envelope(raw.trim())
        .unwrap_or_else(|e| panic!("non-canonical input response {raw:?}: {e}"));
    assert!(
        bool_field(&reply, "ok"),
        "agent target-bound key input must succeed: {reply:?}"
    );

    // If agent input had noted activity, the 800 ms deadline would restart and
    // idle could not arrive within 600 ms; without a reset ~350 ms remains.
    client
        .wait_idled(1, 1, Duration::from_millis(600))
        .expect("agent target-bound input must not reset seat idle timer");
    assert_eq!(client.resumed_count(1), 0);

    // Genuine seat input still resumes and re-arms.
    seat_activity(&sess);
    client
        .wait_resumed(1, 1, T)
        .expect("seat input after idle resumes");
    client.wait_idled(1, 2, T).expect("seat input re-arms idle");
    drop(client);
    drop(target);
    sess.quit();
}
