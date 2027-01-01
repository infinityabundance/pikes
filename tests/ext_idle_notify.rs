//! Default-suite tests for bounded real `ext-idle-notify-v1` (v2) authority
//! support: global discovery/bind, timeout 0, activity reset and resume,
//! multiple timeouts, manager/notification destroy, per-connection and global
//! bounds, disconnect cleanup, foreign seat fail-closed, lock behavior, worker
//! SIGKILL recovery and the distinction between genuine seat input and the
//! agent target-bound input primitive.

mod common;
#[path = "../src/compat_adapter/protocol.rs"]
mod protocol;
#[path = "../src/compat_adapter/rule_expr.rs"]
mod rule_expr;
#[path = "../src/compat_adapter/state.rs"]
mod state;

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{BufRead, BufReader, Write};
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::{Duration, Instant};

use common::capture::{array_field, bool_field, str_field, u64_field};
use common::surface::SurfaceClient;
use common::{LockFixtureClient, SessionProc, WmFixtureClient};
use pikes::core::control::{
    validate_response_envelope, ControlCommand, InputAction, InspectTarget, JsonValue,
};
use protocol::{encode_policy_result, parse_policy_request, PolicyResult, RuleIdleInhibit};
use rustix::event::{poll, PollFd, PollFlags, Timespec};
use rustix::process::Signal;
use wayland_client::backend::WaylandError;
use wayland_client::globals::{registry_queue_init, GlobalList, GlobalListContents};
use wayland_client::protocol::{
    wl_buffer, wl_compositor, wl_registry, wl_seat, wl_shm, wl_shm_pool, wl_surface,
};
use wayland_client::{delegate_noop, Connection, Dispatch, EventQueue, Proxy, QueueHandle};
use wayland_protocols::ext::idle_notify::v1::client::ext_idle_notification_v1::{
    self, ExtIdleNotificationV1,
};
use wayland_protocols::ext::idle_notify::v1::client::ext_idle_notifier_v1::{
    self, ExtIdleNotifierV1,
};
use wayland_protocols::wp::idle_inhibit::zv1::client::zwp_idle_inhibit_manager_v1::ZwpIdleInhibitManagerV1;
use wayland_protocols::wp::idle_inhibit::zv1::client::zwp_idle_inhibitor_v1::ZwpIdleInhibitorV1;
use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base};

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
    configure_count: u32,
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

impl Dispatch<xdg_wm_base::XdgWmBase, ()> for IdleState {
    fn event(
        _state: &mut Self,
        wm_base: &xdg_wm_base::XdgWmBase,
        event: xdg_wm_base::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        if let xdg_wm_base::Event::Ping { serial } = event {
            wm_base.pong(serial);
        }
    }
}

impl Dispatch<xdg_surface::XdgSurface, ()> for IdleState {
    fn event(
        state: &mut Self,
        xdg_surface: &xdg_surface::XdgSurface,
        event: xdg_surface::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        if let xdg_surface::Event::Configure { serial } = event {
            xdg_surface.ack_configure(serial);
            state.configure_count = state.configure_count.saturating_add(1);
        }
    }
}

delegate_noop!(IdleState: ignore wl_seat::WlSeat);
delegate_noop!(IdleState: ignore wl_compositor::WlCompositor);
delegate_noop!(IdleState: ignore wl_surface::WlSurface);
delegate_noop!(IdleState: ignore wl_shm::WlShm);
delegate_noop!(IdleState: ignore wl_shm_pool::WlShmPool);
delegate_noop!(IdleState: ignore wl_buffer::WlBuffer);
delegate_noop!(IdleState: ignore xdg_toplevel::XdgToplevel);
delegate_noop!(IdleState: ignore ZwpIdleInhibitManagerV1);
delegate_noop!(IdleState: ignore ZwpIdleInhibitorV1);

struct IdleSurface {
    proxy: wl_surface::WlSurface,
    xdg_surface: xdg_surface::XdgSurface,
    toplevel: xdg_toplevel::XdgToplevel,
    pool: wl_shm_pool::WlShmPool,
    buffer: wl_buffer::WlBuffer,
    _file: File,
}

struct IdleClient {
    conn: Connection,
    event_queue: EventQueue<IdleState>,
    state: IdleState,
    globals: GlobalList,
    seat: wl_seat::WlSeat,
    compositor: wl_compositor::WlCompositor,
    shm: wl_shm::WlShm,
    wm_base: xdg_wm_base::XdgWmBase,
    raw_socket: UnixStream,
    managers: Vec<ExtIdleNotifierV1>,
    notifications: BTreeMap<usize, (u32, ExtIdleNotificationV1)>,
    surfaces: Vec<IdleSurface>,
    inhibit_managers: Vec<ZwpIdleInhibitManagerV1>,
    inhibitors: BTreeMap<usize, (u32, ZwpIdleInhibitorV1)>,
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
        let compositor: wl_compositor::WlCompositor = globals
            .bind(&qh, 4..=4, ())
            .map_err(|e| format!("bind compositor: {e:?}"))?;
        let shm: wl_shm::WlShm = globals
            .bind(&qh, 1..=1, ())
            .map_err(|e| format!("bind shm: {e:?}"))?;
        let wm_base: xdg_wm_base::XdgWmBase = globals
            .bind(&qh, 1..=1, ())
            .map_err(|e| format!("bind xdg_wm_base: {e:?}"))?;
        let mut client = Self {
            conn,
            event_queue,
            state: IdleState::default(),
            globals,
            seat,
            compositor,
            shm,
            wm_base,
            raw_socket,
            managers: Vec::new(),
            notifications: BTreeMap::new(),
            surfaces: Vec::new(),
            inhibit_managers: Vec::new(),
            inhibitors: BTreeMap::new(),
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

    fn create_mapped_surface(&mut self, width: i32, height: i32) -> Result<usize, String> {
        let qh = self.event_queue.handle();
        let before = self.state.configure_count;
        let proxy = self.compositor.create_surface(&qh, ());
        let xdg = self.wm_base.get_xdg_surface(&proxy, &qh, ());
        let toplevel = xdg.get_toplevel(&qh, ());
        toplevel.set_title("pikes.idle.surface".to_string());
        toplevel.set_app_id("pikes.idle.surface".to_string());
        proxy.commit();
        self.flush()?;
        self.wait_until(
            T,
            |state| state.configure_count > before,
            "inhibitor surface configure",
        )?;
        let size = (width * height * 4) as usize;
        let fd = rustix::fs::memfd_create(
            "pikes-idle-surface",
            rustix::fs::MemfdFlags::CLOEXEC | rustix::fs::MemfdFlags::ALLOW_SEALING,
        )
        .map_err(|e| format!("memfd: {e}"))?;
        rustix::fs::ftruncate(&fd, size as u64).map_err(|e| format!("ftruncate: {e}"))?;
        let file = File::from(fd);
        let pool = self.shm.create_pool(file.as_fd(), size as i32, &qh, ());
        let buffer = pool.create_buffer(
            0,
            width,
            height,
            width * 4,
            wl_shm::Format::Xrgb8888,
            &qh,
            (),
        );
        proxy.attach(Some(&buffer), 0, 0);
        proxy.damage(0, 0, width, height);
        proxy.commit();
        self.flush()?;
        self.surfaces.push(IdleSurface {
            proxy,
            xdg_surface: xdg,
            toplevel,
            pool,
            buffer,
            _file: file,
        });
        self.roundtrip()?;
        Ok(self.surfaces.len() - 1)
    }

    fn surface_id(&self, index: usize) -> Result<u32, String> {
        self.surfaces
            .get(index)
            .map(|surface| surface.proxy.id().protocol_id())
            .ok_or_else(|| format!("surface {index} missing"))
    }

    fn unmap_surface(&mut self, index: usize) -> Result<(), String> {
        let surface = self
            .surfaces
            .get(index)
            .ok_or_else(|| format!("surface {index} missing"))?;
        let proxy = surface.proxy.clone();
        proxy.attach(None, 0, 0);
        proxy.commit();
        self.flush()?;
        self.roundtrip()
    }

    fn remap_surface(&mut self, index: usize, width: i32, height: i32) -> Result<(), String> {
        let surface = self
            .surfaces
            .get(index)
            .ok_or_else(|| format!("surface {index} missing"))?;
        let proxy = surface.proxy.clone();
        let buffer = surface.buffer.clone();
        let before = self.state.configure_count;
        // Normative xdg-shell remap: bufferless initial commit, wait for the
        // new configure (auto-acked above), then attach the buffer.
        proxy.commit();
        self.flush()?;
        self.wait_until(
            T,
            |state| state.configure_count > before,
            "remap surface configure",
        )?;
        proxy.attach(Some(&buffer), 0, 0);
        proxy.damage(0, 0, width, height);
        proxy.commit();
        self.flush()?;
        self.roundtrip()
    }

    fn destroy_surface(&mut self, index: usize) -> Result<u32, String> {
        if index >= self.surfaces.len() {
            return Err(format!("surface {index} missing"));
        }
        let surface = self.surfaces.remove(index);
        let id = surface.proxy.id().protocol_id();
        surface.toplevel.destroy();
        surface.xdg_surface.destroy();
        surface.proxy.destroy();
        surface.buffer.destroy();
        surface.pool.destroy();
        self.flush()?;
        self.roundtrip()?;
        Ok(id)
    }

    fn bind_inhibit_manager(&mut self) -> Result<usize, String> {
        let qh = self.event_queue.handle();
        let manager: ZwpIdleInhibitManagerV1 = self
            .globals
            .bind(&qh, 1..=1, ())
            .map_err(|e| format!("bind zwp_idle_inhibit_manager_v1: {e:?}"))?;
        self.inhibit_managers.push(manager);
        self.flush()?;
        self.roundtrip()?;
        Ok(self.inhibit_managers.len() - 1)
    }

    fn create_inhibitor(
        &mut self,
        label: usize,
        manager_index: usize,
        surface_index: usize,
    ) -> Result<(), String> {
        let manager = self
            .inhibit_managers
            .get(manager_index)
            .cloned()
            .ok_or_else(|| format!("inhibit manager {manager_index} missing"))?;
        let surface = self
            .surfaces
            .get(surface_index)
            .map(|surface| surface.proxy.clone())
            .ok_or_else(|| format!("surface {surface_index} missing"))?;
        let qh = self.event_queue.handle();
        let inhibitor = manager.create_inhibitor(&surface, &qh, ());
        let id = inhibitor.id().protocol_id();
        self.inhibitors.insert(label, (id, inhibitor));
        self.flush()
    }

    fn destroy_inhibitor(&mut self, label: usize) -> Result<(), String> {
        let (_, inhibitor) = self
            .inhibitors
            .remove(&label)
            .ok_or_else(|| format!("inhibitor {label} missing"))?;
        inhibitor.destroy();
        self.flush()
    }

    fn destroy_inhibit_manager(&mut self, index: usize) -> Result<(), String> {
        if index >= self.inhibit_managers.len() {
            return Err(format!("inhibit manager {index} missing"));
        }
        let manager = self.inhibit_managers.remove(index);
        manager.destroy();
        self.flush()
    }

    /// Send a correct raw `create_inhibitor` request naming `surface_id`.
    fn send_create_inhibitor_raw(
        &self,
        manager_index: usize,
        surface_id: u32,
    ) -> Result<(), String> {
        let manager = self
            .inhibit_managers
            .get(manager_index)
            .ok_or_else(|| format!("inhibit manager {manager_index} missing"))?;
        let object = manager.id().protocol_id();
        let new_id = object + 1;
        let mut message = Vec::with_capacity(16);
        message.extend_from_slice(&object.to_ne_bytes());
        message.extend_from_slice(&((16u32 << 16) | 1u32).to_ne_bytes());
        message.extend_from_slice(&new_id.to_ne_bytes());
        message.extend_from_slice(&surface_id.to_ne_bytes());
        (&self.raw_socket)
            .write_all(&message)
            .map_err(|e| format!("write raw create_inhibitor: {e}"))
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
fn idle_inhibit_window_rule_suppresses_idle_notify_and_survives_recovery() {
    let mut sess = start_wm();
    let mut idle = IdleClient::connect(&sess.socket_path).expect("connect idle client");
    let manager = idle.bind_notifier().expect("bind notifier");
    idle.create_notification(1, manager, 150, false)
        .expect("inhibit-aware notification");
    idle.create_notification(2, manager, 150, true)
        .expect("input-only notification");

    let mut adapter_write =
        UnixStream::connect(sess.runtime_dir.join("adapter.sock")).expect("connect adapter socket");
    adapter_write
        .set_read_timeout(Some(Duration::from_secs(3)))
        .expect("adapter timeout");
    adapter_write
        .set_write_timeout(Some(Duration::from_secs(3)))
        .expect("adapter timeout");
    let adapter_read = adapter_write.try_clone().expect("clone adapter");
    let mut adapter_reader = BufReader::new(adapter_read);
    let mut recv = |want: &str| -> String {
        let mut line = String::new();
        adapter_reader
            .read_line(&mut line)
            .unwrap_or_else(|e| panic!("read adapter line for {want}: {e}"));
        line
    };
    adapter_write.write_all(b"hello 5\n").expect("hello");
    assert_eq!(recv("hello").trim(), "ok hello");
    adapter_write
        .write_all(b"install 1 0\ncfg window.rules 1\nend 1\n")
        .expect("install rules capability");
    let install = recv("install");
    assert!(
        install.starts_with("ok install token=1 gen=1 records=0"),
        "install reply: {install}"
    );

    let mut window = WmFixtureClient::connect(&sess.socket_path, false).expect("connect window");
    window.set_app_id("d234.idle");
    window.set_title("d234-idle-rule");
    let (seq, released) = window
        .begin_solid([0x20, 0x60, 0xA0, 0xFF], 100, 80)
        .expect("map idle-rule window");
    let request_line = recv("policy request");
    let request = parse_policy_request(request_line.trim()).expect("policy request");
    let result = PolicyResult {
        idle_inhibit: Some(RuleIdleInhibit::Always),
        ..PolicyResult::default()
    };
    let reply = encode_policy_result(request.token, request.generation, &result)
        .expect("encode idle policy result");
    adapter_write
        .write_all(format!("{reply}\n").as_bytes())
        .expect("send policy result");
    window.wait_callback(seq, T).expect("window frame callback");
    window
        .wait_released(released + 1, T)
        .expect("window release");

    sess.wait_status(
        |s| {
            s.get("idle_window_inhibitors").map(String::as_str) == Some("1")
                && s.get("idle_inhibitors").map(String::as_str) == Some("1")
                && s.get("idle_inhibited").map(String::as_str) == Some("1")
        },
        T,
        "window-rule idle_inhibit honored",
    );
    idle.wait_idled(2, 1, T)
        .expect("input notification ignores window rule");
    idle.pump_for(Duration::from_millis(260))
        .expect("pump inhibited");
    assert_eq!(
        idle.idled_count(1),
        0,
        "get_idle_notification must not idle while visible idle_inhibit window exists"
    );
    seat_activity(&sess);
    idle.wait_resumed(2, 1, T)
        .expect("input notification resumed");
    idle.wait_idled(2, 2, T)
        .expect("input notification re-idles");
    idle.pump_for(Duration::from_millis(120))
        .expect("pump after activity");
    assert_eq!(
        idle.idled_count(1),
        0,
        "normal notification stays suspended"
    );

    let before = sess.status();
    let epoch = before["epoch"].parse::<u64>().expect("epoch");
    let pid = before["worker_pid"].clone();
    sess.kill_worker(Signal::KILL);
    let recovered = sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("epoch")
                    .and_then(|v| v.parse::<u64>().ok())
                    .is_some_and(|v| v > epoch)
                && s.get("idle_window_inhibitors").map(String::as_str) == Some("1")
                && s.get("idle_inhibited").map(String::as_str) == Some("1")
        },
        T,
        "worker recovery preserves window idle inhibitor",
    );
    assert_ne!(recovered["worker_pid"], pid);
    idle.pump_for(Duration::from_millis(120))
        .expect("pump after worker kill");
    assert_eq!(
        idle.idled_count(1),
        0,
        "worker kill must not release inhibition"
    );

    drop(window);
    sess.wait_status(
        |s| {
            s.get("idle_window_inhibitors").map(String::as_str) == Some("0")
                && s.get("idle_inhibited").map(String::as_str) == Some("0")
        },
        T,
        "window close releases window idle inhibitor",
    );
    idle.wait_idled(1, 1, T)
        .expect("fresh timeout arms after window close");
    drop(idle);
    sess.quit();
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

fn wait_idle_state(sess: &SessionProc, inhibitors: usize, inhibited: usize, what: &str) {
    let want_inhibitors = inhibitors.to_string();
    let want_inhibited = inhibited.to_string();
    sess.wait_status(
        |status| {
            status.get("idle_inhibitors") == Some(&want_inhibitors)
                && status.get("idle_inhibited") == Some(&want_inhibited)
        },
        T,
        what,
    );
}

#[test]
fn idle_inhibit_discovers_suppresses_and_rearms_after_release() {
    let mut sess = start_wm();
    let mut client = IdleClient::connect(&sess.socket_path).expect("connect inhibit client");
    assert_eq!(
        client.advertised_version("zwp_idle_inhibit_manager_v1"),
        Some(1),
        "zwp_idle_inhibit_manager_v1 must advertise version 1"
    );
    let surface = client
        .create_mapped_surface(64, 48)
        .expect("create mapped surface");
    let manager = client
        .bind_inhibit_manager()
        .expect("bind idle inhibit manager");
    let notifier = client.bind_notifier().expect("bind notifier");
    client
        .create_notification(1, notifier, 250, false)
        .expect("create inhibit-aware notification");
    client
        .create_notification(2, notifier, 250, true)
        .expect("create input-only notification");
    client.roundtrip().expect("roundtrip baseline");
    assert_eq!(sess.status()["idle_inhibitors"], "0");
    assert_eq!(sess.status()["idle_inhibited"], "0");

    client
        .create_inhibitor(1, manager, surface)
        .expect("create inhibitor");
    client.roundtrip().expect("roundtrip inhibitor create");
    wait_idle_state(&sess, 1, 1, "inhibitor active");
    client
        .pump_for(Duration::from_millis(450))
        .expect("pump while inhibited");
    assert_eq!(
        client.idled_count(1),
        0,
        "an active inhibitor must suppress get_idle_notification idled"
    );
    assert_eq!(
        client.idled_count(2),
        1,
        "get_input_idle_notification ignores idle inhibitors"
    );
    assert_eq!(sess.status()["idle_notifications"], "2");

    // Manager destroy leaves existing inhibitor objects valid.
    client
        .destroy_inhibit_manager(manager)
        .expect("destroy inhibit manager");
    client.roundtrip().expect("roundtrip manager destroy");
    wait_idle_state(&sess, 1, 1, "inhibitor survives manager destroy");
    client
        .pump_for(Duration::from_millis(100))
        .expect("pump after manager destroy");
    assert_eq!(client.idled_count(1), 0);

    client.destroy_inhibitor(1).expect("destroy inhibitor");
    client.roundtrip().expect("roundtrip inhibitor destroy");
    wait_idle_state(&sess, 0, 0, "inhibitor released");
    assert_eq!(
        client.idled_count(1),
        0,
        "releasing the last inhibitor must not idle immediately"
    );
    client
        .pump_for(Duration::from_millis(100))
        .expect("pump before fresh timeout");
    assert_eq!(
        client.idled_count(1),
        0,
        "release restarts a fresh full timeout"
    );
    client
        .wait_idled(1, 1, T)
        .expect("idle after fresh timeout");
    assert_eq!(client.resumed_count(1), 0);
    assert_eq!(client.resumed_count(2), 0);
    drop(client);
    sess.quit();
}

#[test]
fn idle_inhibit_resumes_already_idle_notification_and_rearms_on_release() {
    let mut sess = start_wm();
    let mut client = IdleClient::connect(&sess.socket_path).expect("connect inhibit client");
    let surface = client
        .create_mapped_surface(32, 24)
        .expect("create mapped surface");
    let manager = client
        .bind_inhibit_manager()
        .expect("bind idle inhibit manager");
    let notifier = client.bind_notifier().expect("bind notifier");
    client
        .create_notification(1, notifier, 300, false)
        .expect("create notification");
    client
        .wait_idled(1, 1, T)
        .expect("notification idles before inhibitor");
    client
        .create_inhibitor(1, manager, surface)
        .expect("create inhibitor");
    client
        .wait_resumed(1, 1, T)
        .expect("active inhibitor resumes an already-idle notification");
    wait_idle_state(&sess, 1, 1, "inhibitor resumes idle");
    client
        .pump_for(Duration::from_millis(450))
        .expect("pump while inhibited");
    assert_eq!(client.idled_count(1), 1);
    assert_eq!(client.resumed_count(1), 1);

    client.destroy_inhibitor(1).expect("destroy inhibitor");
    client
        .pump_for(Duration::from_millis(120))
        .expect("pump before fresh timeout");
    assert_eq!(
        client.idled_count(1),
        1,
        "release must restart a fresh timeout"
    );
    client
        .wait_idled(1, 2, T)
        .expect("notification idles after full fresh timeout");
    assert_eq!(client.resumed_count(1), 1);
    drop(client);
    sess.quit();
}

#[test]
fn idle_inhibit_follows_surface_visibility_and_destroy_cleanup() {
    let mut sess = start_wm();
    let mut client = IdleClient::connect(&sess.socket_path).expect("connect inhibit client");
    let surface = client
        .create_mapped_surface(64, 48)
        .expect("create mapped surface");
    let manager = client
        .bind_inhibit_manager()
        .expect("bind idle inhibit manager");
    let notifier = client.bind_notifier().expect("bind notifier");
    client
        .create_notification(1, notifier, 250, false)
        .expect("create notification");
    client
        .create_inhibitor(1, manager, surface)
        .expect("create inhibitor");
    wait_idle_state(&sess, 1, 1, "inhibitor active");
    client
        .pump_for(Duration::from_millis(400))
        .expect("pump while inhibited");
    assert_eq!(client.idled_count(1), 0);

    // Unmapping hides the surface: the inhibitor record remains but is not
    // honored, so the notification can go idle.
    client.unmap_surface(surface).expect("unmap surface");
    wait_idle_state(&sess, 1, 0, "unmapped surface not honored");
    client
        .wait_idled(1, 1, T)
        .expect("notification idles while surface hidden");

    // Remapping restores visibility: the inhibitor takes effect again.
    client
        .remap_surface(surface, 64, 48)
        .expect("remap surface");
    wait_idle_state(&sess, 1, 1, "remapped surface honored");
    client
        .wait_resumed(1, 1, T)
        .expect("re-honored inhibitor resumes idle notification");
    client
        .pump_for(Duration::from_millis(400))
        .expect("pump while re-inhibited");
    assert_eq!(client.idled_count(1), 1);

    // Destroying the surface clears its inhibitor record and releases idle.
    let live_surface_id = client.surface_id(surface).expect("live surface id");
    assert_eq!(
        client.destroy_surface(surface).expect("destroy wl_surface"),
        live_surface_id
    );
    wait_idle_state(&sess, 0, 0, "surface destroy clears inhibitor");
    client
        .pump_for(Duration::from_millis(100))
        .expect("pump before fresh timeout after surface destroy");
    assert_eq!(client.idled_count(1), 1);
    client
        .wait_idled(1, 2, T)
        .expect("notification idles after surface destroy release");
    drop(client);
    sess.quit();
}

#[test]
fn idle_inhibit_multiple_inhibitors_surfaces_and_disconnect_cleanup() {
    let mut sess = start_wm();
    let mut owner = IdleClient::connect(&sess.socket_path).expect("connect inhibitor owner");
    let first_surface = owner
        .create_mapped_surface(32, 24)
        .expect("create first surface");
    let second_surface = owner
        .create_mapped_surface(32, 24)
        .expect("create second surface");
    let manager = owner
        .bind_inhibit_manager()
        .expect("bind idle inhibit manager");
    let mut observer = IdleClient::connect(&sess.socket_path).expect("connect observer");
    let notifier = observer.bind_notifier().expect("bind observer notifier");
    observer
        .create_notification(1, notifier, 250, false)
        .expect("create observer notification");
    owner
        .create_inhibitor(1, manager, first_surface)
        .expect("create first inhibitor");
    owner
        .create_inhibitor(2, manager, second_surface)
        .expect("create second inhibitor");
    wait_idle_state(&sess, 2, 1, "two inhibitors active");
    observer
        .pump_for(Duration::from_millis(400))
        .expect("pump with two inhibitors");
    assert_eq!(observer.idled_count(1), 0);

    // Releasing one inhibitor on an active surface leaves the other active.
    owner.destroy_inhibitor(1).expect("destroy first inhibitor");
    wait_idle_state(&sess, 1, 1, "one inhibitor remains active");
    observer
        .pump_for(Duration::from_millis(350))
        .expect("pump with one inhibitor");
    assert_eq!(observer.idled_count(1), 0);

    // Destroying the remaining inhibitor's surface clears it.
    owner
        .destroy_surface(second_surface)
        .expect("destroy second surface");
    wait_idle_state(&sess, 0, 0, "surface destroy clears last inhibitor");
    observer
        .wait_idled(1, 1, T)
        .expect("observer idles after last inhibitor surface destroy");

    // Recreate an inhibitor, then drop the owner connection: disconnect
    // cleanup releases the observer's notification.
    let remaining_surface = owner
        .create_mapped_surface(32, 24)
        .expect("create remaining surface");
    owner
        .create_inhibitor(3, manager, remaining_surface)
        .expect("create inhibitor before disconnect");
    wait_idle_state(&sess, 1, 1, "inhibitor active before disconnect");
    observer
        .wait_resumed(1, 1, T)
        .expect("new inhibitor resumes observer idle notification");
    observer
        .pump_for(Duration::from_millis(350))
        .expect("pump before disconnect");
    assert_eq!(observer.idled_count(1), 1);
    drop(owner);
    wait_idle_state(&sess, 0, 0, "disconnect clears inhibitor");
    observer
        .wait_idled(1, 2, T)
        .expect("observer idles after owner disconnect");
    drop(observer);
    sess.quit();
}

#[test]
fn idle_inhibit_bounds_invalid_surface_and_other_client_isolation() {
    let mut sess = start_wm();
    let baseline = active_connections(&sess);

    // Per-connection manager bound is 4; the 5th bind fails closed.
    let mut managers = IdleClient::connect(&sess.socket_path).expect("connect manager bound");
    for _ in 0..4 {
        managers
            .bind_inhibit_manager()
            .expect("manager within bound");
    }
    let fifth = managers.bind_inhibit_manager();
    assert!(
        fifth.is_err() || managers.wait_protocol_error(Duration::from_millis(500)),
        "5th per-connection idle inhibit manager must fail closed"
    );
    drop(managers);
    wait_connections_at_most(&sess, baseline, "manager overflow cleanup");

    // Per-connection inhibitor bound is 16; the 17th fails closed.
    let mut over = IdleClient::connect(&sess.socket_path).expect("connect inhibitor bound");
    let surface = over
        .create_mapped_surface(32, 24)
        .expect("create mapped surface");
    let manager = over
        .bind_inhibit_manager()
        .expect("bind manager for inhibitor bound");
    for label in 0..16usize {
        over.create_inhibitor(label, manager, surface)
            .expect("inhibitor within per-connection bound");
    }
    over.roundtrip().expect("16 inhibitors roundtrip");
    wait_idle_state(&sess, 16, 1, "16 inhibitors active");
    let _ = over.create_inhibitor(16, manager, surface);
    assert!(
        over.wait_protocol_error(T),
        "17th per-connection inhibitor must fail closed"
    );
    drop(over);
    wait_idle_state(&sess, 0, 0, "over-limit connection cleanup");
    wait_connections_at_most(&sess, baseline, "inhibitor overflow cleanup");

    // Invalid/dead surface fails closed without affecting another client.
    let mut observer = IdleClient::connect(&sess.socket_path).expect("connect observer");
    let observer_manager = observer.bind_notifier().expect("bind observer notifier");
    observer
        .create_notification(1, observer_manager, 0, false)
        .expect("create observer notification");
    observer
        .wait_idled(1, 1, T)
        .expect("observer initial zero-timeout idle");
    let mut bad = IdleClient::connect(&sess.socket_path).expect("connect bad inhibitor client");
    let doomed = bad
        .create_mapped_surface(32, 24)
        .expect("create doomed surface");
    let dead_surface_id = bad.destroy_surface(doomed).expect("destroy doomed surface");
    let bad_manager = bad.bind_inhibit_manager().expect("bind bad client manager");
    bad.send_create_inhibitor_raw(bad_manager, dead_surface_id)
        .expect("send raw create_inhibitor for destroyed surface");
    let rejected = bad.wait_protocol_error(Duration::from_millis(500)) || bad.roundtrip().is_err();
    assert!(rejected, "destroyed surface must fail closed");
    drop(bad);
    wait_idle_state(&sess, 0, 0, "invalid inhibitor adds no state");
    seat_activity(&sess);
    observer
        .wait_resumed(1, 1, T)
        .expect("observer unaffected by invalid surface");
    observer
        .wait_idled(1, 2, T)
        .expect("observer re-arms after invalid surface");
    drop(observer);
    wait_connections_at_most(&sess, baseline, "invalid surface cleanup");

    // Global inhibitor bound is 64 (4 connections x 16); a 5th connection's
    // first inhibitor fails closed.
    let mut holders = Vec::new();
    for _ in 0..4 {
        let mut holder = IdleClient::connect(&sess.socket_path).expect("connect global holder");
        let holder_surface = holder
            .create_mapped_surface(32, 24)
            .expect("create holder surface");
        let holder_manager = holder.bind_inhibit_manager().expect("bind holder manager");
        for label in 0..16usize {
            holder
                .create_inhibitor(label, holder_manager, holder_surface)
                .expect("create inhibitor within global bound");
        }
        holder.roundtrip().expect("global holder roundtrip");
        holders.push(holder);
    }
    wait_idle_state(&sess, 64, 1, "64 inhibitors active");
    let mut global_over = IdleClient::connect(&sess.socket_path).expect("connect global over");
    let over_surface = global_over
        .create_mapped_surface(32, 24)
        .expect("create over surface");
    let over_manager = global_over
        .bind_inhibit_manager()
        .expect("bind over manager");
    let _ = global_over.create_inhibitor(0, over_manager, over_surface);
    assert!(
        global_over.wait_protocol_error(T),
        "65th global inhibitor must fail closed"
    );
    drop(global_over);
    drop(holders);
    wait_idle_state(&sess, 0, 0, "global inhibitor overflow cleanup");
    wait_connections_at_most(&sess, baseline, "global inhibitor cleanup");
    sess.quit();
}

#[test]
fn idle_inhibit_worker_recovery_preserves_inhibitor_and_idle_semantics() {
    let mut sess = start_wm();
    let mut client = IdleClient::connect(&sess.socket_path).expect("connect inhibit client");
    let surface = client
        .create_mapped_surface(64, 48)
        .expect("create mapped surface");
    let manager = client
        .bind_inhibit_manager()
        .expect("bind idle inhibit manager");
    let notifier = client.bind_notifier().expect("bind notifier");
    client
        .create_notification(1, notifier, 300, false)
        .expect("create notification");
    client
        .create_inhibitor(1, manager, surface)
        .expect("create inhibitor");
    wait_idle_state(&sess, 1, 1, "inhibitor active before recovery");
    client
        .pump_for(Duration::from_millis(400))
        .expect("pump before recovery");
    assert_eq!(client.idled_count(1), 0);
    wait_quiet(&sess, "pre-recovery quiet");
    let before = sess.status();
    let accepted = before["accepted_connections"].clone();
    let active_ids = before["active_connection_ids"].clone();
    let epoch = sess.epoch();

    sess.kill_worker(Signal::KILL);
    sess.wait_epoch_running(epoch + 1, T);
    wait_idle_state(&sess, 1, 1, "inhibitor preserved across recovery");
    client
        .pump_for(Duration::from_millis(400))
        .expect("pump after recovery");
    assert_eq!(
        client.idled_count(1),
        0,
        "inhibitor remains effective after worker replacement"
    );
    let after = sess.status();
    assert_eq!(after["accepted_connections"], accepted);
    assert_eq!(after["active_connection_ids"], active_ids);

    client
        .destroy_inhibitor(1)
        .expect("destroy inhibitor after recovery");
    wait_idle_state(&sess, 0, 0, "inhibitor released after recovery");
    client
        .wait_idled(1, 1, T)
        .expect("idle re-arms on original connection after recovery");
    drop(client);
    sess.quit();
}

#[test]
fn idle_inhibit_lock_preserves_record_and_rehonors_on_unlock() {
    let mut sess = start_wm();
    let mut client = IdleClient::connect(&sess.socket_path).expect("connect inhibit client");
    let surface = client
        .create_mapped_surface(64, 48)
        .expect("create mapped surface");
    let manager = client
        .bind_inhibit_manager()
        .expect("bind idle inhibit manager");
    let notifier = client.bind_notifier().expect("bind notifier");
    client
        .create_notification(1, notifier, 350, false)
        .expect("create notification");
    client
        .create_inhibitor(1, manager, surface)
        .expect("create inhibitor");
    wait_idle_state(&sess, 1, 1, "inhibitor active before lock");
    client
        .pump_for(Duration::from_millis(150))
        .expect("pump before lock");
    assert_eq!(client.idled_count(1), 0);

    let mut lock = LockFixtureClient::connect(&sess.lock_socket_path, false).expect("connect lock");
    lock.lock_and_commit(LOCK_COL, 320, 240, T)
        .expect("lock and commit");
    lock.wait_locked(T).expect("locked");
    wait_idle_state(&sess, 1, 0, "locked surface not visible");
    client
        .wait_idled(1, 1, T)
        .expect("notification can idle while surface is obscured by lock");
    assert_eq!(sess.status()["lock_phase"], "locked");

    lock.unlock_and_destroy().expect("unlock and destroy");
    sess.wait_status(
        |status| {
            status
                .get("lock_phase")
                .is_some_and(|value| value == "unlocked")
        },
        T,
        "unlock",
    );
    wait_idle_state(&sess, 1, 1, "unlock re-honors inhibitor");
    client
        .wait_resumed(1, 1, T)
        .expect("re-honored inhibitor resumes idle notification");
    client
        .pump_for(Duration::from_millis(450))
        .expect("pump while inhibited after unlock");
    assert_eq!(client.idled_count(1), 1);

    client
        .destroy_inhibitor(1)
        .expect("destroy inhibitor after unlock");
    wait_idle_state(&sess, 0, 0, "inhibitor released after unlock");
    client
        .wait_idled(1, 2, T)
        .expect("notification idles after post-unlock release");
    drop(client);
    drop(lock);
    sess.quit();
}

#[test]
fn idle_inhibit_active_notification_does_not_add_idle_wakeups() {
    let mut sess = start_wm();
    let mut client = IdleClient::connect(&sess.socket_path).expect("connect inhibit client");
    let surface = client
        .create_mapped_surface(32, 24)
        .expect("create mapped surface");
    let manager = client
        .bind_inhibit_manager()
        .expect("bind idle inhibit manager");
    let notifier = client.bind_notifier().expect("bind notifier");
    client
        .create_notification(1, notifier, 60_000, false)
        .expect("create long notification");
    client
        .create_inhibitor(1, manager, surface)
        .expect("create inhibitor");
    wait_idle_state(&sess, 1, 1, "inhibitor active for idle measurement");
    wait_quiet(&sess, "quiet before idle measurement");
    let before = sess.cpu_ticks();
    std::thread::sleep(Duration::from_millis(400));
    let after = sess.cpu_ticks();
    assert!(
        after.saturating_sub(before) <= 1,
        "authority must not busy-poll with an inhibited notification (ticks {} -> {})",
        before,
        after
    );
    drop(client);
    sess.quit();
}
