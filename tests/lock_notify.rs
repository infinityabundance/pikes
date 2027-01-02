//! Default-suite tests for bounded real `hyprland_lock_notify_v1` (v1)
//! authority support: global advertisement, manager bind/destroy keeping
//! notification objects valid, creation while unlocked/engaging/locked/lost,
//! truthful `locked`/`unlocked` transitions from the real `ext_session_lock`
//! lock fixture, strict alternation with no duplicates across lock cycles,
//! destroy/disconnect cleanup, per-connection and session bounds, inert
//! over-limit objects and worker SIGKILL recovery while locked.

mod common;

mod generated {
    #![allow(dead_code, non_camel_case_types, unused_unsafe, unused_variables)]
    #![allow(non_upper_case_globals, non_snake_case, unused_imports)]
    #![allow(missing_docs, clippy::all)]

    pub mod client {
        use wayland_client;
        use wayland_client::protocol::*;

        pub mod __interfaces {
            use wayland_client::backend as wayland_backend;
            use wayland_client::protocol::__interfaces::*;

            wayland_scanner::generate_interfaces!("protocols/hyprland/hyprland-lock-notify-v1.xml");
        }
        use self::__interfaces::*;

        wayland_scanner::generate_client_code!("protocols/hyprland/hyprland-lock-notify-v1.xml");
    }
}

use std::collections::BTreeMap;
use std::path::Path;
use std::time::{Duration, Instant};

use common::{LockFixtureClient, SessionProc};
use generated::client::hyprland_lock_notification_v1::{self, HyprlandLockNotificationV1};
use generated::client::hyprland_lock_notifier_v1::{self, HyprlandLockNotifierV1};
use rustix::event::{poll, PollFd, PollFlags, Timespec};
use rustix::process::Signal;
use wayland_client::backend::WaylandError;
use wayland_client::globals::{registry_queue_init, GlobalList, GlobalListContents};
use wayland_client::protocol::wl_registry;
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle};

const T: Duration = Duration::from_secs(10);
const LOCK_COL: [u8; 4] = [0x12, 0x34, 0x56, 0xFF];
const LOCK_COL2: [u8; 4] = [0x65, 0x43, 0x21, 0xFF];
const MAX_PER_CONNECTION: usize = 8;
const MAX_SESSION: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Notice {
    Locked,
    Unlocked,
}

#[derive(Default)]
struct NotifyState {
    events: BTreeMap<u32, Vec<Notice>>,
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for NotifyState {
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

impl Dispatch<HyprlandLockNotifierV1, ()> for NotifyState {
    fn event(
        _state: &mut Self,
        _proxy: &HyprlandLockNotifierV1,
        _event: hyprland_lock_notifier_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<HyprlandLockNotificationV1, ()> for NotifyState {
    fn event(
        state: &mut Self,
        proxy: &HyprlandLockNotificationV1,
        event: hyprland_lock_notification_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        let events = state.events.entry(proxy.id().protocol_id()).or_default();
        match event {
            hyprland_lock_notification_v1::Event::Locked => events.push(Notice::Locked),
            hyprland_lock_notification_v1::Event::Unlocked => events.push(Notice::Unlocked),
        }
    }
}

struct NotifyClient {
    conn: Connection,
    event_queue: EventQueue<NotifyState>,
    state: NotifyState,
    globals: GlobalList,
    managers: Vec<HyprlandLockNotifierV1>,
    notifications: BTreeMap<u32, HyprlandLockNotificationV1>,
}

impl NotifyClient {
    fn connect(socket_path: &Path) -> Result<Self, String> {
        let stream = std::os::unix::net::UnixStream::connect(socket_path)
            .map_err(|e| format!("connect: {e}"))?;
        let conn = Connection::from_socket(stream).map_err(|e| format!("from_socket: {e:?}"))?;
        let (globals, event_queue) =
            registry_queue_init::<NotifyState>(&conn).map_err(|e| format!("globals: {e:?}"))?;
        let qh = event_queue.handle();
        let manager: HyprlandLockNotifierV1 = globals
            .bind(&qh, 1..=1, ())
            .map_err(|e| format!("bind lock notifier: {e:?}"))?;
        conn.flush().map_err(|e| format!("flush: {e:?}"))?;
        let mut client = Self {
            conn,
            event_queue,
            state: NotifyState::default(),
            globals,
            managers: vec![manager],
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

    fn bind_manager(&mut self) -> Result<usize, String> {
        let qh = self.event_queue.handle();
        let manager: HyprlandLockNotifierV1 = self
            .globals
            .bind(&qh, 1..=1, ())
            .map_err(|e| format!("bind lock notifier: {e:?}"))?;
        self.managers.push(manager);
        let index = self.managers.len() - 1;
        self.flush()?;
        Ok(index)
    }

    fn create_notification(&mut self, manager_index: usize) -> Result<u32, String> {
        let manager = self
            .managers
            .get(manager_index)
            .cloned()
            .ok_or_else(|| format!("manager {manager_index} missing"))?;
        let qh = self.event_queue.handle();
        let notification = manager.get_lock_notification(&qh, ());
        let id = notification.id().protocol_id();
        self.notifications.insert(id, notification);
        self.state.events.entry(id).or_default();
        self.flush()?;
        Ok(id)
    }

    fn destroy_manager(&mut self, index: usize) -> Result<(), String> {
        if let Some(manager) = self.managers.get(index).cloned() {
            manager.destroy();
        }
        self.flush()
    }

    fn destroy_notification(&mut self, id: u32) -> Result<(), String> {
        if let Some(notification) = self.notifications.remove(&id) {
            notification.destroy();
        }
        self.flush()
    }

    fn flush(&self) -> Result<(), String> {
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    fn roundtrip(&mut self) -> Result<(), String> {
        self.flush()?;
        self.event_queue
            .roundtrip(&mut self.state)
            .map(|_| ())
            .map_err(|e| format!("roundtrip: {e:?}"))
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
            let ms = remaining.as_millis().clamp(1, 5) as i64;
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

    fn events(&self, id: u32) -> Vec<Notice> {
        self.state.events.get(&id).cloned().unwrap_or_default()
    }

    fn wait_events(
        &mut self,
        id: u32,
        expected: &[Notice],
        timeout: Duration,
        what: &str,
    ) -> Result<(), String> {
        let deadline = Instant::now() + timeout;
        loop {
            self.event_queue
                .dispatch_pending(&mut self.state)
                .map_err(|e| format!("dispatch: {e:?}"))?;
            if self.events(id) == expected {
                return Ok(());
            }
            if Instant::now() >= deadline {
                return Err(format!(
                    "timeout waiting for {what}: got {:?}, want {expected:?}",
                    self.events(id)
                ));
            }
            self.pump_for(Duration::from_millis(2))?;
        }
    }
}

fn start_session() -> SessionProc {
    let sess = SessionProc::launch(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    sess
}

fn wait_phase(sess: &SessionProc, phase: &str, what: &str) {
    sess.wait_status(|s| s.get("lock_phase").is_some_and(|v| v == phase), T, what);
}

fn lock_fixture(sess: &SessionProc) -> LockFixtureClient {
    LockFixtureClient::connect(&sess.lock_socket_path, false).expect("connect lock client")
}

#[test]
fn lock_notify_unlocked_silent_locked_once_and_alternation() {
    let mut sess = start_session();
    let mut client = NotifyClient::connect(&sess.socket_path).expect("connect notify client");
    assert_eq!(
        client.advertised_version("hyprland_lock_notifier_v1"),
        Some(1)
    );
    assert_eq!(
        client.advertised_version("hyprland_lock_notification_v1"),
        None
    );

    let id = client
        .create_notification(0)
        .expect("create while unlocked");
    client.roundtrip().expect("roundtrip create");
    client
        .pump_for(Duration::from_millis(50))
        .expect("pump unlocked");
    assert!(
        client.events(id).is_empty(),
        "unlocked creation must be silent"
    );

    let mut lock = lock_fixture(&sess);
    lock.lock_and_commit(LOCK_COL, 320, 240, T).expect("lock");
    lock.wait_locked(T).expect("lock locked event");
    wait_phase(&sess, "locked", "session lock confirmed");
    client
        .wait_events(id, &[Notice::Locked], T, "locked after lock")
        .expect("locked event");

    // Lock surface updates while locked never emit a duplicate `locked`.
    lock.commit_lock_solid(LOCK_COL2, 320, 240, T)
        .expect("lock surface update");
    client
        .pump_for(Duration::from_millis(50))
        .expect("pump locked update");
    assert_eq!(client.events(id), vec![Notice::Locked]);

    lock.unlock_and_destroy().expect("unlock");
    wait_phase(&sess, "unlocked", "session unlocked");
    client
        .wait_events(id, &[Notice::Locked, Notice::Unlocked], T, "unlocked event")
        .expect("unlocked event");

    // Second lock cycle emits strictly alternating locked/unlocked once each.
    let mut lock2 = lock_fixture(&sess);
    lock2
        .lock_and_commit(LOCK_COL, 320, 240, T)
        .expect("second lock");
    lock2.wait_locked(T).expect("second locked event");
    wait_phase(&sess, "locked", "second lock confirmed");
    client
        .wait_events(
            id,
            &[Notice::Locked, Notice::Unlocked, Notice::Locked],
            T,
            "second locked event",
        )
        .expect("second locked event");
    lock2.unlock_and_destroy().expect("second unlock");
    wait_phase(&sess, "unlocked", "second unlock");
    client
        .wait_events(
            id,
            &[
                Notice::Locked,
                Notice::Unlocked,
                Notice::Locked,
                Notice::Unlocked,
            ],
            T,
            "second unlocked event",
        )
        .expect("second unlocked event");
    client
        .pump_for(Duration::from_millis(50))
        .expect("pump after cycles");
    assert_eq!(
        client.events(id),
        vec![
            Notice::Locked,
            Notice::Unlocked,
            Notice::Locked,
            Notice::Unlocked
        ]
    );
    sess.quit();
}

#[test]
fn lock_notify_engaging_silent_immediate_locked_and_lost_rules() {
    let mut sess = start_session();
    let mut client = NotifyClient::connect(&sess.socket_path).expect("connect notify client");
    let unlocked_id = client
        .create_notification(0)
        .expect("create while unlocked");

    let mut lock = lock_fixture(&sess);
    lock.request_lock().expect("request lock");
    wait_phase(&sess, "engaging", "lock engaging");
    let engaging_id = client
        .create_notification(0)
        .expect("create while engaging");
    client
        .pump_for(Duration::from_millis(50))
        .expect("pump engaging");
    assert!(
        client.events(engaging_id).is_empty(),
        "engaging creation must be silent"
    );
    assert!(client.events(unlocked_id).is_empty());

    lock.get_lock_surface().expect("lock surface");
    let configure = lock.wait_lock_configure(T).expect("configure");
    lock.ack_configure(configure.serial).expect("ack");
    lock.commit_lock_solid(LOCK_COL, 320, 240, T)
        .expect("commit lock");
    lock.wait_locked(T).expect("locked event");
    wait_phase(&sess, "locked", "lock confirmed");
    client
        .wait_events(unlocked_id, &[Notice::Locked], T, "unlocked-created locked")
        .expect("unlocked-created locked");
    client
        .wait_events(engaging_id, &[Notice::Locked], T, "engaging-created locked")
        .expect("engaging-created locked");

    // Invalid destroy while locked moves the session to retained Lost without
    // emitting a duplicate `locked`.
    lock.destroy_lock().expect("destroy while locked");
    let (code, message) = lock
        .wait_protocol_error(T)
        .expect("invalid_destroy protocol error");
    assert_eq!(code, 0, "invalid destroy error: {message}");
    wait_phase(&sess, "lost", "lost phase");
    client
        .pump_for(Duration::from_millis(50))
        .expect("pump lost");
    assert_eq!(client.events(unlocked_id), vec![Notice::Locked]);
    assert_eq!(client.events(engaging_id), vec![Notice::Locked]);

    // Creation while Lost counts as locked and sends `locked` immediately.
    let lost_id = client.create_notification(0).expect("create while lost");
    client
        .wait_events(lost_id, &[Notice::Locked], T, "lost creation locked")
        .expect("lost creation immediate locked");
    client
        .pump_for(Duration::from_millis(50))
        .expect("pump lost creation");
    assert_eq!(client.events(lost_id), vec![Notice::Locked]);
    sess.quit();
}

#[test]
fn lock_notify_lost_from_engaging_broadcasts_locked_once() {
    let mut sess = start_session();
    let mut client = NotifyClient::connect(&sess.socket_path).expect("connect notify client");
    let id = client
        .create_notification(0)
        .expect("create while unlocked");

    let mut lock = lock_fixture(&sess);
    lock.request_lock().expect("request lock");
    wait_phase(&sess, "engaging", "lock engaging");
    lock.destroy_lock().expect("destroy during engaging");
    wait_phase(&sess, "lost", "lost before locked");
    client
        .wait_events(id, &[Notice::Locked], T, "locked on retained loss")
        .expect("locked broadcast on retained loss");
    client
        .pump_for(Duration::from_millis(50))
        .expect("pump lost");
    assert_eq!(client.events(id), vec![Notice::Locked]);
    sess.quit();
}

#[test]
fn lock_notify_manager_destroy_object_destroy_and_disconnect() {
    let mut sess = start_session();
    let mut client = NotifyClient::connect(&sess.socket_path).expect("connect notify client");
    let kept_id = client.create_notification(0).expect("create kept");
    let destroyed_id = client.create_notification(0).expect("create destroyed");
    client
        .destroy_notification(destroyed_id)
        .expect("destroy notification");
    client.destroy_manager(0).expect("destroy manager");
    client.roundtrip().expect("roundtrip manager destroy");

    let mut lock = lock_fixture(&sess);
    lock.lock_and_commit(LOCK_COL, 320, 240, T).expect("lock");
    lock.wait_locked(T).expect("locked event");
    wait_phase(&sess, "locked", "lock confirmed");
    client
        .wait_events(kept_id, &[Notice::Locked], T, "kept object locked")
        .expect("manager destroy keeps object valid");
    client
        .pump_for(Duration::from_millis(50))
        .expect("pump destroyed object");
    assert!(client.events(destroyed_id).is_empty());
    lock.unlock_and_destroy().expect("unlock");
    wait_phase(&sess, "unlocked", "unlocked");
    client
        .wait_events(
            kept_id,
            &[Notice::Locked, Notice::Unlocked],
            T,
            "kept object unlocked",
        )
        .expect("kept object unlocked");

    // Rebinding after manager destroy creates fresh working objects.
    let new_manager = client.bind_manager().expect("rebind manager");
    let rebound_id = client
        .create_notification(new_manager)
        .expect("create after rebind");
    client
        .pump_for(Duration::from_millis(50))
        .expect("pump rebound");
    assert!(client.events(rebound_id).is_empty());

    // Disconnecting a second client removes only that connection's records.
    let connections_before: usize = sess.status()["active_connections"]
        .parse()
        .expect("connections before transient");
    let mut transient = NotifyClient::connect(&sess.socket_path).expect("connect transient");
    let transient_id = transient.create_notification(0).expect("create transient");
    drop(transient);
    sess.wait_status(
        |s| {
            s.get("active_connections")
                .and_then(|v| v.parse::<usize>().ok())
                .is_some_and(|count| count <= connections_before)
        },
        T,
        "transient disconnect processed",
    );
    let mut lock2 = lock_fixture(&sess);
    lock2
        .lock_and_commit(LOCK_COL, 320, 240, T)
        .expect("second lock");
    lock2.wait_locked(T).expect("second locked");
    wait_phase(&sess, "locked", "second lock confirmed");
    client
        .wait_events(rebound_id, &[Notice::Locked], T, "rebound object locked")
        .expect("rebound object receives locked");
    let _ = transient_id;
    lock2.unlock_and_destroy().expect("second unlock");
    wait_phase(&sess, "unlocked", "second unlock");
    client
        .wait_events(
            rebound_id,
            &[Notice::Locked, Notice::Unlocked],
            T,
            "rebound object unlocked",
        )
        .expect("rebound object receives unlocked");
    sess.quit();
}

#[test]
fn lock_notify_per_connection_and_session_bounds_inert_and_destroy() {
    let mut sess = start_session();
    let mut a = NotifyClient::connect(&sess.socket_path).expect("connect a");
    let mut a_ids = Vec::new();
    for _ in 0..MAX_PER_CONNECTION {
        a_ids.push(
            a.create_notification(0)
                .expect("create within per-connection"),
        );
    }
    let a_inert = a
        .create_notification(0)
        .expect("over per-connection creation accepted");
    a.roundtrip().expect("roundtrip a");

    // Four connections fill the 32-object session bound; a fifth is inert.
    let mut others: Vec<(NotifyClient, Vec<u32>)> = Vec::new();
    for _ in 0..(MAX_SESSION / MAX_PER_CONNECTION - 1) {
        let mut c = NotifyClient::connect(&sess.socket_path).expect("connect fill");
        let mut ids = Vec::new();
        for _ in 0..MAX_PER_CONNECTION {
            ids.push(c.create_notification(0).expect("create fill"));
        }
        c.roundtrip().expect("roundtrip fill");
        others.push((c, ids));
    }
    let mut extra = NotifyClient::connect(&sess.socket_path).expect("connect extra");
    let extra_inert = extra
        .create_notification(0)
        .expect("over session creation accepted");
    extra.roundtrip().expect("roundtrip extra");

    let mut lock = lock_fixture(&sess);
    lock.lock_and_commit(LOCK_COL, 320, 240, T).expect("lock");
    lock.wait_locked(T).expect("locked event");
    wait_phase(&sess, "locked", "lock confirmed");
    for id in &a_ids {
        a.wait_events(*id, &[Notice::Locked], T, "bound object locked")
            .expect("bound object locked");
    }
    for (other, ids) in &mut others {
        for id in ids {
            other
                .wait_events(*id, &[Notice::Locked], T, "session object locked")
                .expect("session object locked");
        }
    }
    a.pump_for(Duration::from_millis(50)).expect("pump a");
    assert!(
        a.events(a_inert).is_empty(),
        "per-connection over-limit inert"
    );
    extra
        .pump_for(Duration::from_millis(50))
        .expect("pump extra");
    assert!(
        extra.events(extra_inert).is_empty(),
        "session over-limit inert"
    );

    lock.unlock_and_destroy().expect("unlock");
    wait_phase(&sess, "unlocked", "unlocked");
    for id in &a_ids {
        a.wait_events(
            *id,
            &[Notice::Locked, Notice::Unlocked],
            T,
            "bound object unlocked",
        )
        .expect("bound object unlocked");
    }
    for (other, ids) in &mut others {
        for id in ids {
            other
                .wait_events(
                    *id,
                    &[Notice::Locked, Notice::Unlocked],
                    T,
                    "session object unlocked",
                )
                .expect("session object unlocked");
        }
    }

    // Destroying one object frees capacity and subsequent events skip the
    // stale object without blocking the remaining live ones.
    let freed_id = a_ids.pop().expect("one tracked id");
    a.destroy_notification(freed_id).expect("destroy tracked");
    a.roundtrip().expect("roundtrip destroy");
    let late_id = extra
        .create_notification(0)
        .expect("create after capacity freed");
    extra.roundtrip().expect("roundtrip late");

    let mut lock2 = lock_fixture(&sess);
    lock2
        .lock_and_commit(LOCK_COL, 320, 240, T)
        .expect("second lock");
    lock2.wait_locked(T).expect("second locked");
    wait_phase(&sess, "locked", "second lock confirmed");
    for id in &a_ids {
        a.wait_events(
            *id,
            &[Notice::Locked, Notice::Unlocked, Notice::Locked],
            T,
            "remaining object relocked",
        )
        .expect("remaining object relocked");
    }
    extra
        .wait_events(late_id, &[Notice::Locked], T, "late object locked")
        .expect("late object locked");
    a.pump_for(Duration::from_millis(50))
        .expect("pump destroyed");
    assert_eq!(
        a.events(freed_id),
        vec![Notice::Locked, Notice::Unlocked],
        "destroyed object must not receive later events"
    );
    extra
        .pump_for(Duration::from_millis(50))
        .expect("pump extras");
    assert!(extra.events(extra_inert).is_empty());

    for (other, ids) in &mut others {
        for id in ids {
            other
                .wait_events(
                    *id,
                    &[Notice::Locked, Notice::Unlocked, Notice::Locked],
                    T,
                    "session object relocked",
                )
                .expect("session object relocked");
        }
    }
    lock2.unlock_and_destroy().expect("second unlock");
    wait_phase(&sess, "unlocked", "second unlock");
    for (other, ids) in &mut others {
        for id in ids {
            other
                .wait_events(
                    *id,
                    &[
                        Notice::Locked,
                        Notice::Unlocked,
                        Notice::Locked,
                        Notice::Unlocked,
                    ],
                    T,
                    "session object final unlock",
                )
                .expect("session object final unlock");
        }
    }
    sess.quit();
}

#[test]
fn lock_notify_worker_sigkill_keeps_lock_without_duplicate_locked() {
    let mut sess = start_session();
    let mut client = NotifyClient::connect(&sess.socket_path).expect("connect notify client");
    let id = client.create_notification(0).expect("create notification");

    let mut lock = lock_fixture(&sess);
    lock.lock_and_commit(LOCK_COL, 320, 240, T).expect("lock");
    lock.wait_locked(T).expect("locked event");
    wait_phase(&sess, "locked", "lock confirmed");
    client
        .wait_events(id, &[Notice::Locked], T, "initial locked")
        .expect("initial locked");

    let epoch = sess.epoch();
    sess.kill_worker(Signal::KILL);
    sess.wait_epoch_running(epoch + 1, T);
    sess.wait_status(
        |s| {
            s.get("lock_phase").is_some_and(|v| v == "locked")
                && s.get("locked").is_some_and(|v| v == "1")
        },
        T,
        "lock survives worker replacement",
    );
    client
        .pump_for(Duration::from_millis(80))
        .expect("pump after worker recovery");
    assert_eq!(
        client.events(id),
        vec![Notice::Locked],
        "worker recovery must not emit duplicate locked"
    );

    let created_id = client
        .create_notification(0)
        .expect("create while locked after recovery");
    client
        .wait_events(created_id, &[Notice::Locked], T, "post-recovery creation")
        .expect("post-recovery creation receives locked immediately");

    lock.unlock_and_destroy().expect("unlock");
    wait_phase(&sess, "unlocked", "unlocked after recovery");
    client
        .wait_events(
            id,
            &[Notice::Locked, Notice::Unlocked],
            T,
            "unlocked after recovery",
        )
        .expect("unlocked after recovery");
    client
        .wait_events(
            created_id,
            &[Notice::Locked, Notice::Unlocked],
            T,
            "unlocked after recovery created",
        )
        .expect("unlocked after recovery created");
    sess.quit();
}
