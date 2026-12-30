//! Default-suite tests for bounded real `zwlr_foreign_toplevel_manager_v1`
//! (v3) authority support: list/state/lifecycle events, activate/close/
//! fullscreen control through the shared WM paths, rectangle validation,
//! manager stop/limit/disconnect bounds, lock refusal/restoration and worker
//! epoch handle preservation.

mod common;

use std::collections::BTreeMap;
use std::path::Path;
use std::time::{Duration, Instant};

use common::{LockFixtureClient, SessionProc, WmFixtureClient};
use rustix::event::{poll, PollFd, PollFlags, Timespec};
use rustix::process::Signal;
use wayland_client::backend::WaylandError;
use wayland_client::globals::{registry_queue_init, GlobalList, GlobalListContents};
use wayland_client::protocol::{wl_compositor, wl_output, wl_registry, wl_seat, wl_surface};
use wayland_client::{
    delegate_noop, event_created_child, Connection, Dispatch, EventQueue, Proxy, QueueHandle,
};
use wayland_protocols_wlr::foreign_toplevel::v1::client::zwlr_foreign_toplevel_handle_v1::{
    self, ZwlrForeignToplevelHandleV1,
};
use wayland_protocols_wlr::foreign_toplevel::v1::client::zwlr_foreign_toplevel_manager_v1::{
    self, ZwlrForeignToplevelManagerV1,
};

const T: Duration = Duration::from_secs(10);
const COL_A: [u8; 4] = [0x10, 0x20, 0x30, 0xFF];
const COL_B: [u8; 4] = [0x40, 0x50, 0x60, 0xFF];
const COL_A2: [u8; 4] = [0x70, 0x80, 0x90, 0xFF];
const LOCK_COL: [u8; 4] = [0x12, 0x34, 0x56, 0xFF];

const STATE_ACTIVATED: u32 = 2;
const STATE_FULLSCREEN: u32 = 3;
type HandleSnapshot = (u32, u32, u32, String, String, Vec<u32>, usize);

#[derive(Clone, Debug, PartialEq, Eq)]
enum ObsEvent {
    Title(String),
    AppId(String),
    State(Vec<u32>),
    OutputEnter(u32),
    OutputLeave(u32),
    Done,
    Closed,
    Parent,
}

struct HandleObs {
    proxy: ZwlrForeignToplevelHandleV1,
    title: Option<String>,
    app_id: Option<String>,
    states: Vec<u32>,
    state_event_count: u32,
    outputs: Vec<u32>,
    done_count: u32,
    closed_count: u32,
    parent_seen: bool,
    events: Vec<ObsEvent>,
}

impl HandleObs {
    fn new(proxy: ZwlrForeignToplevelHandleV1) -> Self {
        Self {
            proxy,
            title: None,
            app_id: None,
            states: Vec::new(),
            state_event_count: 0,
            outputs: Vec::new(),
            done_count: 0,
            closed_count: 0,
            parent_seen: false,
            events: Vec::new(),
        }
    }
}

#[derive(Default)]
struct ManagerState {
    handles: BTreeMap<u32, HandleObs>,
    order: Vec<u32>,
    finished_managers: Vec<u32>,
}

impl ManagerState {
    fn handle_id_for_app(&self, app_id: &str) -> Option<u32> {
        self.handles.iter().find_map(|(id, obs)| {
            (obs.closed_count == 0 && obs.app_id.as_deref() == Some(app_id)).then_some(*id)
        })
    }

    fn handle(&self, id: u32) -> &HandleObs {
        self.handles
            .get(&id)
            .unwrap_or_else(|| panic!("missing handle {id}"))
    }

    fn live_handles_for_title(&self, title: &str) -> Vec<u32> {
        self.handles
            .iter()
            .filter_map(|(id, obs)| {
                (obs.closed_count == 0 && obs.title.as_deref() == Some(title)).then_some(*id)
            })
            .collect()
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for ManagerState {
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

impl Dispatch<ZwlrForeignToplevelManagerV1, ()> for ManagerState {
    fn event(
        state: &mut Self,
        proxy: &ZwlrForeignToplevelManagerV1,
        event: zwlr_foreign_toplevel_manager_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        match event {
            zwlr_foreign_toplevel_manager_v1::Event::Toplevel { toplevel } => {
                let id = toplevel.id().protocol_id();
                state.order.push(id);
                state.handles.insert(id, HandleObs::new(toplevel));
            }
            zwlr_foreign_toplevel_manager_v1::Event::Finished => {
                state.finished_managers.push(proxy.id().protocol_id());
            }
            _ => {}
        }
    }

    event_created_child!(ManagerState, ZwlrForeignToplevelManagerV1, [
        zwlr_foreign_toplevel_manager_v1::EVT_TOPLEVEL_OPCODE =>
            (ZwlrForeignToplevelHandleV1, ()),
    ]);
}

impl Dispatch<ZwlrForeignToplevelHandleV1, ()> for ManagerState {
    fn event(
        state: &mut Self,
        proxy: &ZwlrForeignToplevelHandleV1,
        event: zwlr_foreign_toplevel_handle_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        let id = proxy.id().protocol_id();
        let Some(obs) = state.handles.get_mut(&id) else {
            return;
        };
        match event {
            zwlr_foreign_toplevel_handle_v1::Event::Title { title } => {
                obs.title = Some(title.clone());
                obs.events.push(ObsEvent::Title(title));
            }
            zwlr_foreign_toplevel_handle_v1::Event::AppId { app_id } => {
                obs.app_id = Some(app_id.clone());
                obs.events.push(ObsEvent::AppId(app_id));
            }
            zwlr_foreign_toplevel_handle_v1::Event::State { state } => {
                let states: Vec<u32> = state
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|chunk| u32::from_ne_bytes(*chunk))
                    .collect();
                obs.states = states.clone();
                obs.state_event_count += 1;
                obs.events.push(ObsEvent::State(states));
            }
            zwlr_foreign_toplevel_handle_v1::Event::OutputEnter { output } => {
                let output_id = output.id().protocol_id();
                if !obs.outputs.contains(&output_id) {
                    obs.outputs.push(output_id);
                }
                obs.events.push(ObsEvent::OutputEnter(output_id));
            }
            zwlr_foreign_toplevel_handle_v1::Event::OutputLeave { output } => {
                let output_id = output.id().protocol_id();
                obs.outputs.retain(|id| *id != output_id);
                obs.events.push(ObsEvent::OutputLeave(output_id));
            }
            zwlr_foreign_toplevel_handle_v1::Event::Done => {
                obs.done_count += 1;
                obs.events.push(ObsEvent::Done);
            }
            zwlr_foreign_toplevel_handle_v1::Event::Closed => {
                obs.closed_count += 1;
                obs.events.push(ObsEvent::Closed);
            }
            zwlr_foreign_toplevel_handle_v1::Event::Parent { .. } => {
                obs.parent_seen = true;
                obs.events.push(ObsEvent::Parent);
            }
            _ => {}
        }
    }
}

delegate_noop!(ManagerState: ignore wl_output::WlOutput);
delegate_noop!(ManagerState: ignore wl_seat::WlSeat);
delegate_noop!(ManagerState: ignore wl_compositor::WlCompositor);
delegate_noop!(ManagerState: ignore wl_surface::WlSurface);

struct ManagerClient {
    conn: Connection,
    event_queue: EventQueue<ManagerState>,
    state: ManagerState,
    globals: GlobalList,
    managers: Vec<ZwlrForeignToplevelManagerV1>,
    output: Option<wl_output::WlOutput>,
    seat: Option<wl_seat::WlSeat>,
    surface: wl_surface::WlSurface,
}

impl ManagerClient {
    fn connect(
        socket_path: &Path,
        manager_version: u32,
        with_output: bool,
        with_seat: bool,
    ) -> Result<Self, String> {
        Self::connect_managers(socket_path, manager_version, 1, with_output, with_seat)
    }

    fn connect_managers(
        socket_path: &Path,
        manager_version: u32,
        manager_count: usize,
        with_output: bool,
        with_seat: bool,
    ) -> Result<Self, String> {
        let stream = std::os::unix::net::UnixStream::connect(socket_path)
            .map_err(|e| format!("connect: {e}"))?;
        let conn = Connection::from_socket(stream).map_err(|e| format!("from_socket: {e:?}"))?;
        let (globals, event_queue) =
            registry_queue_init::<ManagerState>(&conn).map_err(|e| format!("globals: {e:?}"))?;
        let qh = event_queue.handle();
        let state = ManagerState::default();
        let output: Option<wl_output::WlOutput> = if with_output {
            Some(
                globals
                    .bind(&qh, 4..=4, ())
                    .map_err(|e| format!("bind wl_output: {e:?}"))?,
            )
        } else {
            None
        };
        let seat: Option<wl_seat::WlSeat> = if with_seat {
            Some(
                globals
                    .bind(&qh, 5..=5, ())
                    .map_err(|e| format!("bind wl_seat: {e:?}"))?,
            )
        } else {
            None
        };
        let compositor: wl_compositor::WlCompositor = globals
            .bind(&qh, 4..=4, ())
            .map_err(|e| format!("bind compositor: {e:?}"))?;
        let mut managers = Vec::with_capacity(manager_count);
        for _ in 0..manager_count {
            let manager: ZwlrForeignToplevelManagerV1 = globals
                .bind(&qh, manager_version..=manager_version, ())
                .map_err(|e| format!("bind foreign toplevel manager: {e:?}"))?;
            managers.push(manager);
        }
        let surface = compositor.create_surface(&qh, ());
        conn.flush().map_err(|e| format!("flush: {e:?}"))?;
        let mut client = Self {
            conn,
            event_queue,
            state,
            globals,
            managers,
            output,
            seat,
            surface,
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
        F: FnMut(&ManagerState) -> bool,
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

    fn proxy(&self, handle_id: u32) -> ZwlrForeignToplevelHandleV1 {
        self.state.handle(handle_id).proxy.clone()
    }

    fn activate(&self, handle_id: u32) -> Result<(), String> {
        let seat = self.seat.as_ref().ok_or("manager has no wl_seat")?;
        self.proxy(handle_id).activate(seat);
        self.flush()
    }

    fn close_window(&self, handle_id: u32) -> Result<(), String> {
        self.proxy(handle_id).close();
        self.flush()
    }

    fn set_fullscreen(
        &self,
        handle_id: u32,
        output: Option<&wl_output::WlOutput>,
    ) -> Result<(), String> {
        self.proxy(handle_id).set_fullscreen(output);
        self.flush()
    }

    fn unset_fullscreen(&self, handle_id: u32) -> Result<(), String> {
        self.proxy(handle_id).unset_fullscreen();
        self.flush()
    }

    fn set_rectangle(
        &self,
        handle_id: u32,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
    ) -> Result<(), String> {
        self.proxy(handle_id)
            .set_rectangle(&self.surface, x, y, width, height);
        self.flush()
    }

    fn max_min_noops(&self, handle_id: u32) -> Result<(), String> {
        let proxy = self.proxy(handle_id);
        proxy.set_maximized();
        proxy.unset_maximized();
        proxy.set_minimized();
        proxy.unset_minimized();
        self.flush()
    }

    fn destroy_handle(&self, handle_id: u32) -> Result<(), String> {
        self.proxy(handle_id).destroy();
        self.flush()
    }

    fn stop_manager(&self, index: usize) -> Result<(), String> {
        let manager = self
            .managers
            .get(index)
            .ok_or_else(|| format!("manager index {index} missing"))?;
        manager.stop();
        self.flush()
    }
}

fn ctl_ok(sess: &SessionProc, command: &str) -> String {
    let response = sess.ctl(command);
    assert!(
        response.starts_with("ok"),
        "ctl {command:?} failed: {response}"
    );
    response
}

fn hex_bytes(input: &str) -> String {
    let mut out = String::with_capacity(input.len() * 2);
    for byte in input.as_bytes() {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

/// Return `(window_id, fullscreen)` for the unique window with `title` from
/// the trusted `omarchy-state` projection.
fn window_meta_by_title(sess: &SessionProc, title: &str) -> (u64, bool) {
    let response = sess.ctl("omarchy-state");
    let lines: Vec<&str> = response.lines().collect();
    let want = hex_bytes(title);
    for index in 0..lines.len() {
        let Some(value) = lines[index].strip_prefix("window=") else {
            continue;
        };
        let fields: Vec<&str> = value.split(',').collect();
        if fields.len() != 10 || fields[9] != want {
            continue;
        }
        let meta = lines
            .get(index + 1)
            .and_then(|line| line.strip_prefix("window_meta="))
            .expect("window_meta follows window line");
        let meta_fields: Vec<&str> = meta.split(',').collect();
        assert_eq!(meta_fields.len(), 4);
        let id = meta_fields[1]
            .parse::<u64>()
            .unwrap_or_else(|_| panic!("bad window id in {meta:?}"));
        return (id, meta_fields[3] != "0");
    }
    panic!("window title {title:?} not found in omarchy-state:\n{response}");
}

fn start_wm() -> SessionProc {
    let sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    sess
}

fn map_window(sess: &SessionProc, title: &str, app_id: &str, color: [u8; 4]) -> WmFixtureClient {
    let mut client = WmFixtureClient::connect(&sess.socket_path, false).expect("connect window");
    client.set_title(title);
    client.set_app_id(app_id);
    client.commit_solid(color, 160, 120, T).expect("map window");
    client
}

fn state_contains(id: u32, state: u32) -> impl Fn(&ManagerState) -> bool {
    move |s| {
        s.handles
            .get(&id)
            .is_some_and(|obs| obs.states.contains(&state))
    }
}

fn state_lacks(id: u32, state: u32) -> impl Fn(&ManagerState) -> bool {
    move |s| {
        s.handles
            .get(&id)
            .is_some_and(|obs| obs.done_count > 0 && !obs.states.contains(&state))
    }
}

#[test]
fn foreign_toplevel_lists_updates_and_controls_wm_windows() {
    let sess = start_wm();
    let mut manager = ManagerClient::connect(&sess.socket_path, 3, true, true)
        .expect("connect foreign toplevel manager");
    assert_eq!(
        manager.advertised_version("zwlr_foreign_toplevel_manager_v1"),
        Some(3)
    );
    let output_id = manager
        .output
        .as_ref()
        .expect("manager output bound")
        .id()
        .protocol_id();

    // Window A maps and receives its complete initial batch ending in done.
    let mut win_a = map_window(&sess, "Alpha", "app.alpha", COL_A);
    manager
        .wait_until(
            T,
            |s| s.handle_id_for_app("app.alpha").is_some(),
            "initial alpha handle",
        )
        .expect("manager sees alpha");
    let alpha_id = manager.state.handle_id_for_app("app.alpha").unwrap();
    manager
        .wait_until(T, |s| s.handle(alpha_id).done_count >= 1, "alpha done")
        .expect("alpha initial done");
    {
        let obs = manager.state.handle(alpha_id);
        assert_eq!(obs.title.as_deref(), Some("Alpha"));
        assert_eq!(obs.app_id.as_deref(), Some("app.alpha"));
        assert!(obs.states.contains(&STATE_ACTIVATED));
        assert!(!obs.states.contains(&STATE_FULLSCREEN));
        assert_eq!(obs.outputs, vec![output_id]);
        assert!(!obs.parent_seen);
        assert_eq!(obs.events.len(), 5, "events={:?}", obs.events);
        assert_eq!(obs.events[0], ObsEvent::Title("Alpha".into()));
        assert_eq!(obs.events[1], ObsEvent::AppId("app.alpha".into()));
        assert!(matches!(
            &obs.events[2],
            ObsEvent::State(states) if states.contains(&STATE_ACTIVATED)
        ));
        assert_eq!(obs.events[3], ObsEvent::OutputEnter(output_id));
        assert_eq!(obs.events[4], ObsEvent::Done);
    }

    // Title and app_id changes emit changed properties then done.
    win_a.set_title("AlphaTwo");
    win_a.set_app_id("app.alpha2");
    manager
        .wait_until(
            T,
            |s| {
                let obs = s.handle(alpha_id);
                obs.title.as_deref() == Some("AlphaTwo")
                    && obs.app_id.as_deref() == Some("app.alpha2")
                    && obs.done_count >= 2
            },
            "alpha title/app_id update",
        )
        .expect("alpha metadata update");
    {
        let obs = manager.state.handle(alpha_id);
        let after = &obs.events[5..];
        assert!(
            after.contains(&ObsEvent::Title("AlphaTwo".into()))
                && after.contains(&ObsEvent::AppId("app.alpha2".into()))
                && after.contains(&ObsEvent::Done),
            "update events={after:?}"
        );
    }

    // Window B maps and becomes focused; A deactivates and B activates.
    let mut win_b = map_window(&sess, "Beta", "app.beta", COL_B);
    manager
        .wait_until(
            T,
            |s| s.order.len() == 2 && s.handle_id_for_app("app.beta").is_some(),
            "beta handle",
        )
        .expect("manager sees beta");
    let beta_id = manager.state.handle_id_for_app("app.beta").unwrap();
    manager
        .wait_until(
            T,
            |s| {
                let a = s.handle(alpha_id);
                let b = s.handle(beta_id);
                b.done_count >= 1
                    && !a.states.contains(&STATE_ACTIVATED)
                    && b.states.contains(&STATE_ACTIVATED)
            },
            "beta focused and alpha deactivated",
        )
        .expect("focus transfer to beta");
    {
        let beta = manager.state.handle(beta_id);
        assert_eq!(beta.title.as_deref(), Some("Beta"));
        assert_eq!(beta.app_id.as_deref(), Some("app.beta"));
        assert_eq!(beta.outputs, vec![output_id]);
    }

    // Focus/window move/workspace switching update activated state.
    let (alpha_window_id, _) = window_meta_by_title(&sess, "AlphaTwo");
    let _ = window_meta_by_title(&sess, "Beta");
    ctl_ok(&sess, &format!("omarchy-focus-window {alpha_window_id}"));
    manager
        .wait_until(
            T,
            |s| {
                s.handle(alpha_id).states.contains(&STATE_ACTIVATED)
                    && !s.handle(beta_id).states.contains(&STATE_ACTIVATED)
            },
            "control focus alpha",
        )
        .expect("focus alpha via control");
    ctl_ok(
        &sess,
        &format!("omarchy-move-window {alpha_window_id} 2 nofollow"),
    );
    manager
        .wait_until(
            T,
            |s| {
                s.handle(beta_id).states.contains(&STATE_ACTIVATED)
                    && !s.handle(alpha_id).states.contains(&STATE_ACTIVATED)
            },
            "move alpha away keeps beta activated",
        )
        .expect("hidden workspace anchor deactivated");
    ctl_ok(&sess, "omarchy-workspace 2");
    manager
        .wait_until(
            T,
            state_contains(alpha_id, STATE_ACTIVATED),
            "alpha ws2 activated",
        )
        .expect("workspace 2 activates alpha");
    ctl_ok(&sess, "omarchy-workspace 1");
    manager
        .wait_until(
            T,
            state_contains(beta_id, STATE_ACTIVATED),
            "beta ws1 activated",
        )
        .expect("workspace 1 activates beta");
    assert_eq!(manager.state.order.len(), 2, "hidden network keeps handles");

    // Activate second window from its handle with the manager's live seat:
    // switches to its workspace and focuses it through the shared WM command.
    ctl_ok(&sess, "omarchy-workspace 2");
    manager
        .wait_until(T, state_contains(alpha_id, STATE_ACTIVATED), "alpha on ws2")
        .expect("alpha activated on ws2");
    manager.activate(beta_id).expect("send activate for beta");
    sess.wait_status(
        |s| s.get("workspace").is_some_and(|v| v == "1"),
        T,
        "activate beta switches workspace 1",
    );
    manager
        .wait_until(
            T,
            |s| {
                s.handle(beta_id).states.contains(&STATE_ACTIVATED)
                    && !s.handle(alpha_id).states.contains(&STATE_ACTIVATED)
            },
            "beta activated by handle",
        )
        .expect("beta focused via activate");

    // Fullscreen requests update state (output hint and null), and unsupported
    // maximize/minimize requests are no-ops without protocol error.
    let output = manager.output.as_ref().expect("output").clone();
    manager
        .set_fullscreen(beta_id, Some(&output))
        .expect("set_fullscreen");
    manager
        .wait_until(
            T,
            state_contains(beta_id, STATE_FULLSCREEN),
            "fullscreen state",
        )
        .expect("fullscreen state emitted");
    let (_, beta_fullscreen) = window_meta_by_title(&sess, "Beta");
    assert!(beta_fullscreen, "WM metadata reports fullscreen");
    manager.unset_fullscreen(beta_id).expect("unset_fullscreen");
    manager
        .wait_until(
            T,
            state_lacks(beta_id, STATE_FULLSCREEN),
            "unfullscreen state",
        )
        .expect("fullscreen state cleared");
    let (_, beta_fullscreen) = window_meta_by_title(&sess, "Beta");
    assert!(!beta_fullscreen, "WM metadata reports unfullscreen");

    let done_before_noops = manager.state.handle(beta_id).done_count;
    manager.max_min_noops(beta_id).expect("max/min noops");
    manager.roundtrip().expect("roundtrip after max/min noops");
    assert_eq!(
        manager.state.handle(beta_id).done_count,
        done_before_noops,
        "maximize/minimize must not emit state/done"
    );
    assert_eq!(manager.state.handle(beta_id).closed_count, 0);

    // Valid normal and zero-remove rectangles are bounded no-ops, no error.
    manager
        .set_rectangle(beta_id, 0, 0, 100, 50)
        .expect("valid rectangle");
    manager
        .set_fullscreen(beta_id, None)
        .expect("set_fullscreen null output");
    manager
        .unset_fullscreen(beta_id)
        .expect("unset_fullscreen after null");
    manager
        .set_rectangle(beta_id, 0, 0, 0, 0)
        .expect("zero rectangle remove");
    manager.roundtrip().expect("roundtrip after rectangles");
    assert_eq!(manager.state.handle(beta_id).closed_count, 0);

    // Worker epoch replacement preserves handles and emits no churn.
    let epoch_before = sess.epoch();
    let order_before = manager.state.order.clone();
    let snapshot: Vec<HandleSnapshot> = manager
        .state
        .handles
        .iter()
        .map(|(id, obs)| {
            (
                *id,
                obs.done_count,
                obs.closed_count,
                obs.title.clone().unwrap_or_default(),
                obs.app_id.clone().unwrap_or_default(),
                obs.states.clone(),
                obs.events.len(),
            )
        })
        .collect();
    sess.kill_worker(Signal::KILL);
    sess.wait_epoch_running(epoch_before + 1, T);
    manager
        .pump_for(Duration::from_millis(100))
        .expect("pump after worker kill");
    let snapshot_after: Vec<HandleSnapshot> = manager
        .state
        .handles
        .iter()
        .map(|(id, obs)| {
            (
                *id,
                obs.done_count,
                obs.closed_count,
                obs.title.clone().unwrap_or_default(),
                obs.app_id.clone().unwrap_or_default(),
                obs.states.clone(),
                obs.events.len(),
            )
        })
        .collect();
    assert_eq!(manager.state.order, order_before);
    assert_eq!(
        snapshot_after, snapshot,
        "no handle churn across worker epoch"
    );

    // close request sends xdg_toplevel.close to the window.
    manager.close_window(beta_id).expect("close beta");
    win_b.wait_close(T).expect("beta receives xdg close");
    assert!(win_b.close_count() >= 1);

    // Unmap emits closed; stale requests on the closed handle are ignored.
    win_a.unmap().expect("unmap alpha");
    manager
        .wait_until(
            T,
            |s| s.handle(alpha_id).closed_count == 1,
            "alpha closed after unmap",
        )
        .expect("unmap closes alpha handle");
    {
        let obs = manager.state.handle(alpha_id);
        assert_eq!(obs.events.last(), Some(&ObsEvent::Closed));
    }
    let a_close_before = win_a.close_count();
    manager
        .close_window(alpha_id)
        .expect("closed handle close request");
    manager
        .activate(alpha_id)
        .expect("closed handle activate request");
    manager
        .set_fullscreen(alpha_id, None)
        .expect("closed handle set_fullscreen request");
    manager
        .unset_fullscreen(alpha_id)
        .expect("closed handle unset_fullscreen request");
    manager
        .roundtrip()
        .expect("roundtrip stale closed requests");
    assert_eq!(win_a.close_count(), a_close_before);
    assert_eq!(manager.state.handle(alpha_id).closed_count, 1);

    // Remapping creates a fresh handle; the old closed handle is not revived.
    win_a.remap_initial(T).expect("alpha remap configure");
    win_a
        .commit_solid(COL_A2, 160, 120, T)
        .expect("alpha remap map");
    manager
        .wait_until(
            T,
            |s| {
                s.handles.iter().any(|(id, obs)| {
                    *id != alpha_id
                        && obs.closed_count == 0
                        && obs.title.as_deref() == Some("AlphaTwo")
                })
            },
            "fresh alpha handle after remap",
        )
        .expect("remap creates new handle");
    let remapped_id = manager
        .state
        .live_handles_for_title("AlphaTwo")
        .into_iter()
        .find(|id| *id != alpha_id)
        .expect("fresh handle id");
    assert_ne!(remapped_id, alpha_id);
    assert_eq!(manager.state.handle(alpha_id).closed_count, 1);
    assert_eq!(manager.state.order.len(), 3);

    // Destroy emits closed on the remaining mapped window's handle.
    win_b.destroy_surface().expect("destroy beta surface");
    manager
        .wait_until(
            T,
            |s| s.handle(beta_id).closed_count == 1,
            "beta closed after destroy",
        )
        .expect("destroy closes beta handle");
    let remapped_proxy = manager.proxy(remapped_id);
    remapped_proxy.destroy();
    manager.flush().expect("flush remapped destroy");
    manager
        .destroy_handle(beta_id)
        .expect("destroy closed handle object");
}

#[test]
fn foreign_toplevel_manager_stop_limit_and_hostile_disconnects_are_bounded() {
    let sess = start_wm();
    let _win = map_window(&sess, "Bounds", "app.bounds", COL_A);
    let mut manager =
        ManagerClient::connect(&sess.socket_path, 3, true, false).expect("connect manager");
    manager
        .wait_until(
            T,
            |s| s.handle_id_for_app("app.bounds").is_some(),
            "bounds handle",
        )
        .expect("initial handle");

    // Per-connection bind limit: 4 active managers, 5th receives finished.
    let mut over = ManagerClient::connect_managers(&sess.socket_path, 3, 5, false, false)
        .expect("connect 5 managers");
    let fifth_id = over.managers[4].id().protocol_id();
    over.wait_until(
        T,
        |s| s.finished_managers.contains(&fifth_id),
        "fifth manager finished",
    )
    .expect("fifth manager must receive finished");
    assert_eq!(over.state.finished_managers.len(), 1);
    // The 5th manager is not tracked: it may send requests but gets no
    // toplevel events; binding another manager after stop succeeds.
    let over_first_id = over.managers[0].id().protocol_id();
    over.stop_manager(0).expect("stop first manager");
    over.wait_until(
        T,
        |s| s.finished_managers.contains(&over_first_id),
        "stopped manager finished",
    )
    .expect("stop emits finished");
    // Free one slot on `manager`'s connection and verify capacity is usable.
    let main_manager_id = manager.managers[0].id().protocol_id();
    manager.stop_manager(0).expect("stop main manager");
    manager
        .wait_until(
            T,
            |s| s.finished_managers.contains(&main_manager_id),
            "main manager finished",
        )
        .expect("main manager finished");
    let mut replacement = ManagerClient::connect(&sess.socket_path, 3, true, false)
        .expect("replacement manager after stop");
    replacement
        .wait_until(
            T,
            |s| s.handle_id_for_app("app.bounds").is_some(),
            "replacement handle",
        )
        .expect("replacement manager lists existing window");
    let replacement_handle = replacement.state.handle_id_for_app("app.bounds").unwrap();
    assert_eq!(replacement.state.handle(replacement_handle).closed_count, 0);

    // Hostile rapid bind/disconnect cycles do not leak manager/handle state.
    let baseline: usize = sess.status()["active_connections"]
        .parse()
        .expect("active connections");
    for _ in 0..8 {
        let mut hostile = ManagerClient::connect_managers(&sess.socket_path, 3, 5, true, false)
            .expect("hostile managers");
        let _ = hostile.pump_for(Duration::from_millis(5));
        drop(hostile);
        sess.wait_status(
            |s| {
                s.get("active_connections")
                    .and_then(|v| v.parse::<usize>().ok())
                    .is_some_and(|count| count <= baseline)
            },
            T,
            "hostile disconnect cleanup",
        );
    }
    // Healthy session remains responsive and a new manager can bind and list.
    let mut healthy = ManagerClient::connect(&sess.socket_path, 3, true, false)
        .expect("healthy manager after hostile cycles");
    healthy
        .wait_until(
            T,
            |s| s.handle_id_for_app("app.bounds").is_some(),
            "healthy handle",
        )
        .expect("healthy manager lists window");
    assert_eq!(sess.status()["phase"], "running");
    assert_eq!(healthy.state.finished_managers.len(), 0);
}

#[test]
fn foreign_toplevel_refuses_controls_while_locked_and_restores_after_unlock() {
    let sess = start_wm();
    let mut manager =
        ManagerClient::connect(&sess.socket_path, 3, true, true).expect("connect manager");
    let win = map_window(&sess, "Locked", "app.locked", COL_A);
    manager
        .wait_until(
            T,
            |s| s.handle_id_for_app("app.locked").is_some(),
            "locked handle",
        )
        .expect("handle before lock");
    let handle_id = manager.state.handle_id_for_app("app.locked").unwrap();
    manager
        .wait_until(
            T,
            state_contains(handle_id, STATE_ACTIVATED),
            "activated before lock",
        )
        .expect("window activated before lock");

    let mut lock =
        LockFixtureClient::connect(&sess.lock_socket_path, false).expect("connect lock client");
    let _ = lock
        .lock_and_commit(LOCK_COL, 320, 240, T)
        .expect("lock and commit");
    lock.wait_locked(T).expect("locked event");
    sess.wait_status(
        |s| s.get("lock_phase").is_some_and(|v| v == "locked"),
        T,
        "lock phase locked",
    );
    manager
        .wait_until(
            T,
            state_lacks(handle_id, STATE_ACTIVATED),
            "activated cleared while locked",
        )
        .expect("activated cleared on lock");

    let close_before = win.close_count();
    manager
        .activate(handle_id)
        .expect("locked activate request");
    manager
        .close_window(handle_id)
        .expect("locked close request");
    manager
        .set_fullscreen(handle_id, None)
        .expect("locked fullscreen request");
    manager
        .unset_fullscreen(handle_id)
        .expect("locked unfullscreen request");
    manager
        .roundtrip()
        .expect("roundtrip locked ignored requests");
    manager
        .pump_for(Duration::from_millis(50))
        .expect("pump locked");
    assert_eq!(
        win.close_count(),
        close_before,
        "close refused while locked"
    );
    let obs = manager.state.handle(handle_id);
    assert!(
        !obs.states.contains(&STATE_ACTIVATED),
        "activate refused while locked"
    );
    assert!(
        !obs.states.contains(&STATE_FULLSCREEN),
        "fullscreen refused while locked"
    );
    assert_eq!(obs.closed_count, 0, "lock preserves handle");
    let (_, fullscreen_locked) = window_meta_by_title(&sess, "Locked");
    assert!(!fullscreen_locked, "WM remains unfullscreen while locked");

    lock.unlock_and_destroy().expect("unlock and destroy");
    sess.wait_status(
        |s| s.get("lock_phase").is_some_and(|v| v == "unlocked"),
        T,
        "lock phase unlocked",
    );
    manager
        .wait_until(
            T,
            state_contains(handle_id, STATE_ACTIVATED),
            "activated restored after unlock",
        )
        .expect("activated restored after unlock");
    // Controls work again after unlock.
    manager
        .set_fullscreen(handle_id, None)
        .expect("post-unlock set_fullscreen");
    manager
        .wait_until(
            T,
            state_contains(handle_id, STATE_FULLSCREEN),
            "fullscreen after unlock",
        )
        .expect("fullscreen accepted after unlock");
    manager
        .unset_fullscreen(handle_id)
        .expect("post-unlock unset_fullscreen");
    manager
        .wait_until(
            T,
            state_lacks(handle_id, STATE_FULLSCREEN),
            "unfullscreen after unlock",
        )
        .expect("unfullscreen accepted after unlock");
}

#[test]
fn foreign_toplevel_v1_omits_fullscreen_state() {
    let sess = start_wm();
    let mut legacy =
        ManagerClient::connect(&sess.socket_path, 1, true, false).expect("connect v1 manager");
    let _win = map_window(&sess, "Legacy", "app.legacy", COL_A);
    legacy
        .wait_until(
            T,
            |s| s.handle_id_for_app("app.legacy").is_some(),
            "legacy handle",
        )
        .expect("legacy handle");
    let handle_id = legacy.state.handle_id_for_app("app.legacy").unwrap();
    legacy
        .wait_until(T, |s| s.handle(handle_id).done_count >= 1, "legacy done")
        .expect("legacy initial batch");
    let states_before = legacy.state.handle(handle_id).states.clone();
    let done_before = legacy.state.handle(handle_id).done_count;
    assert_eq!(legacy.state.handle(handle_id).state_event_count, 1);

    let (window_id, _) = window_meta_by_title(&sess, "Legacy");
    ctl_ok(&sess, &format!("omarchy-toggle-fullscreen {window_id}"));
    let (_, fullscreen) = window_meta_by_title(&sess, "Legacy");
    assert!(fullscreen, "WM fullscreen toggled for v1 test");
    legacy
        .pump_for(Duration::from_millis(100))
        .expect("pump v1 manager");
    let obs = legacy.state.handle(handle_id);
    assert_eq!(obs.states, states_before);
    assert!(!obs.states.contains(&STATE_FULLSCREEN));
    assert_eq!(
        obs.state_event_count, 1,
        "v1 must not emit fullscreen state"
    );
    assert_eq!(obs.done_count, done_before);
}

#[test]
fn foreign_toplevel_invalid_rectangle_is_protocol_error() {
    let sess = start_wm();
    let mut manager =
        ManagerClient::connect(&sess.socket_path, 3, true, false).expect("connect manager");
    let _win = map_window(&sess, "Rect", "app.rect", COL_A);
    manager
        .wait_until(
            T,
            |s| s.handle_id_for_app("app.rect").is_some(),
            "rect handle",
        )
        .expect("handle");
    let handle_id = manager.state.handle_id_for_app("app.rect").unwrap();
    manager
        .set_rectangle(handle_id, 0, 0, -1, 10)
        .expect("flush invalid rectangle");
    let result = manager.roundtrip();
    assert!(
        result.is_err(),
        "invalid rectangle must trigger a protocol error"
    );
}
