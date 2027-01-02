//! Default-suite tests for bounded real `hyprland_toplevel_mapping_v1` (v1)
//! authority support: wlr foreign-toplevel handle -> stable authority window
//! address mapping, closed/stale failures, lock metadata neutrality, worker
//! epoch stability, client isolation, manager/handle bounds and disconnect
//! cleanup.

mod common;

mod generated {
    #![allow(dead_code, non_camel_case_types, unused_unsafe, unused_variables)]
    #![allow(non_upper_case_globals, non_snake_case, unused_imports)]
    #![allow(missing_docs, clippy::all)]

    pub mod client {
        use wayland_client;
        use wayland_client::protocol::*;
        use wayland_protocols::ext::foreign_toplevel_list::v1::client::*;
        use wayland_protocols_wlr::foreign_toplevel::v1::client::*;

        pub mod __interfaces {
            use wayland_client::backend as wayland_backend;
            use wayland_client::protocol::__interfaces::*;
            use wayland_protocols::ext::foreign_toplevel_list::v1::client::__interfaces::*;
            use wayland_protocols_wlr::foreign_toplevel::v1::client::__interfaces::*;

            wayland_scanner::generate_interfaces!(
                "protocols/hyprland/hyprland-toplevel-mapping-v1.xml"
            );
        }
        use self::__interfaces::*;

        wayland_scanner::generate_client_code!(
            "protocols/hyprland/hyprland-toplevel-mapping-v1.xml"
        );
    }
}

use std::collections::BTreeMap;
use std::path::Path;
use std::time::{Duration, Instant};

use common::{LockFixtureClient, SessionProc, WmFixtureClient};
use generated::client::hyprland_toplevel_mapping_manager_v1::{
    self, HyprlandToplevelMappingManagerV1,
};
use generated::client::hyprland_toplevel_window_mapping_handle_v1::{
    self, HyprlandToplevelWindowMappingHandleV1,
};
use rustix::event::{poll, PollFd, PollFlags, Timespec};
use rustix::process::Signal;
use wayland_client::backend::WaylandError;
use wayland_client::globals::{registry_queue_init, GlobalList, GlobalListContents};
use wayland_client::protocol::{wl_registry, wl_seat};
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
const LOCK_COL: [u8; 4] = [0x12, 0x34, 0x56, 0xFF];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MappingOutcome {
    Address { hi: u32, lo: u32 },
    Failed,
}

#[derive(Default)]
struct MappingHandleObs {
    outcome: Option<MappingOutcome>,
    window_address_events: usize,
    failed_events: usize,
}

struct WlrHandleObs {
    proxy: ZwlrForeignToplevelHandleV1,
    app_id: Option<String>,
    closed: usize,
}

#[derive(Default)]
struct MappingState {
    wlr_handles: BTreeMap<u32, WlrHandleObs>,
    wlr_finished: Vec<u32>,
    mapping_handles: BTreeMap<u32, MappingHandleObs>,
}

impl MappingState {
    fn wlr_handle_id_for_app(&self, app_id: &str) -> Option<u32> {
        self.wlr_handles.iter().find_map(|(id, obs)| {
            (obs.closed == 0 && obs.app_id.as_deref() == Some(app_id)).then_some(*id)
        })
    }

    fn wlr_proxy(&self, handle_id: u32) -> Result<ZwlrForeignToplevelHandleV1, String> {
        self.wlr_handles
            .get(&handle_id)
            .map(|obs| obs.proxy.clone())
            .ok_or_else(|| format!("missing wlr handle {handle_id}"))
    }

    fn mapping_outcome(&self, handle_id: u32) -> Option<MappingOutcome> {
        self.mapping_handles
            .get(&handle_id)
            .and_then(|obs| obs.outcome)
    }

    fn mapping_event_count(&self, handle_id: u32) -> usize {
        self.mapping_handles
            .get(&handle_id)
            .map(|obs| obs.window_address_events + obs.failed_events)
            .unwrap_or(0)
    }

    fn mapping_outcome_count(&self) -> usize {
        self.mapping_handles
            .values()
            .filter(|obs| obs.outcome.is_some())
            .count()
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for MappingState {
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

impl Dispatch<ZwlrForeignToplevelManagerV1, ()> for MappingState {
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
                state.wlr_handles.insert(
                    id,
                    WlrHandleObs {
                        proxy: toplevel,
                        app_id: None,
                        closed: 0,
                    },
                );
            }
            zwlr_foreign_toplevel_manager_v1::Event::Finished => {
                state.wlr_finished.push(proxy.id().protocol_id());
            }
            _ => {}
        }
    }

    event_created_child!(MappingState, ZwlrForeignToplevelManagerV1, [
        zwlr_foreign_toplevel_manager_v1::EVT_TOPLEVEL_OPCODE =>
            (ZwlrForeignToplevelHandleV1, ()),
    ]);
}

impl Dispatch<ZwlrForeignToplevelHandleV1, ()> for MappingState {
    fn event(
        state: &mut Self,
        proxy: &ZwlrForeignToplevelHandleV1,
        event: zwlr_foreign_toplevel_handle_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        let id = proxy.id().protocol_id();
        let Some(obs) = state.wlr_handles.get_mut(&id) else {
            return;
        };
        match event {
            zwlr_foreign_toplevel_handle_v1::Event::AppId { app_id } => {
                obs.app_id = Some(app_id);
            }
            zwlr_foreign_toplevel_handle_v1::Event::Closed => {
                obs.closed += 1;
            }
            _ => {}
        }
    }
}

impl Dispatch<HyprlandToplevelMappingManagerV1, ()> for MappingState {
    fn event(
        _state: &mut Self,
        _proxy: &HyprlandToplevelMappingManagerV1,
        _event: hyprland_toplevel_mapping_manager_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<HyprlandToplevelWindowMappingHandleV1, ()> for MappingState {
    fn event(
        state: &mut Self,
        proxy: &HyprlandToplevelWindowMappingHandleV1,
        event: hyprland_toplevel_window_mapping_handle_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        let id = proxy.id().protocol_id();
        let obs = state.mapping_handles.entry(id).or_default();
        match event {
            hyprland_toplevel_window_mapping_handle_v1::Event::WindowAddress {
                address_hi,
                address,
            } => {
                obs.window_address_events += 1;
                obs.outcome = Some(MappingOutcome::Address {
                    hi: address_hi,
                    lo: address,
                });
            }
            hyprland_toplevel_window_mapping_handle_v1::Event::Failed => {
                obs.failed_events += 1;
                obs.outcome = Some(MappingOutcome::Failed);
            }
        }
    }
}

delegate_noop!(MappingState: ignore wl_seat::WlSeat);

struct MappingClient {
    conn: Connection,
    event_queue: EventQueue<MappingState>,
    state: MappingState,
    globals: GlobalList,
    wlr_manager: ZwlrForeignToplevelManagerV1,
    mapping_managers: Vec<HyprlandToplevelMappingManagerV1>,
}

impl MappingClient {
    fn connect(socket_path: &Path) -> Result<Self, String> {
        Self::connect_with_managers(socket_path, 1)
    }

    fn connect_with_managers(socket_path: &Path, manager_count: usize) -> Result<Self, String> {
        let stream = std::os::unix::net::UnixStream::connect(socket_path)
            .map_err(|e| format!("connect: {e}"))?;
        let conn = Connection::from_socket(stream).map_err(|e| format!("from_socket: {e:?}"))?;
        let (globals, event_queue) =
            registry_queue_init::<MappingState>(&conn).map_err(|e| format!("globals: {e:?}"))?;
        let qh = event_queue.handle();
        let wlr_manager: ZwlrForeignToplevelManagerV1 = globals
            .bind(&qh, 3..=3, ())
            .map_err(|e| format!("bind wlr foreign toplevel manager: {e:?}"))?;
        let mut mapping_managers = Vec::with_capacity(manager_count);
        for _ in 0..manager_count {
            let manager: HyprlandToplevelMappingManagerV1 = globals
                .bind(&qh, 1..=1, ())
                .map_err(|e| format!("bind hyprland mapping manager: {e:?}"))?;
            mapping_managers.push(manager);
        }
        conn.flush().map_err(|e| format!("flush: {e:?}"))?;
        let mut client = Self {
            conn,
            event_queue,
            state: MappingState::default(),
            globals,
            wlr_manager,
            mapping_managers,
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

    fn wlr_handle_id_for_app(&self, app_id: &str) -> Option<u32> {
        self.state.wlr_handle_id_for_app(app_id)
    }

    fn mapping_manager(&self) -> &HyprlandToplevelMappingManagerV1 {
        self.mapping_managers
            .first()
            .expect("client has a mapping manager")
    }

    fn bind_mapping_manager(&mut self) -> Result<HyprlandToplevelMappingManagerV1, String> {
        let qh = self.event_queue.handle();
        let manager: HyprlandToplevelMappingManagerV1 = self
            .globals
            .bind(&qh, 1..=1, ())
            .map_err(|e| format!("bind hyprland mapping manager: {e:?}"))?;
        self.flush()?;
        Ok(manager)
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
        F: FnMut(&MappingState) -> bool,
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

    fn map_wlr(
        &mut self,
        wlr_handle_id: u32,
    ) -> Result<HyprlandToplevelWindowMappingHandleV1, String> {
        let proxy = self.state.wlr_proxy(wlr_handle_id)?;
        let qh = self.event_queue.handle();
        let handle = self
            .mapping_manager()
            .get_window_for_toplevel_wlr(&proxy, &qh, ());
        let id = handle.id().protocol_id();
        // Protocol ids are reused after destroy; reset the observation slot.
        self.state
            .mapping_handles
            .insert(id, MappingHandleObs::default());
        self.flush()?;
        Ok(handle)
    }

    fn stop_wlr_manager(&self) -> Result<(), String> {
        self.wlr_manager.stop();
        self.flush()
    }

    fn destroy_mapping_manager(&self) -> Result<(), String> {
        self.mapping_manager().destroy();
        self.flush()
    }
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
        assert_eq!(meta_fields.len(), 5);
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

fn expect_address(id: u64) -> MappingOutcome {
    MappingOutcome::Address {
        hi: (id >> 32) as u32,
        lo: id as u32,
    }
}

fn wait_address(
    client: &mut MappingClient,
    wlr_handle_id: u32,
    window_id: u64,
    what: &str,
) -> Result<HyprlandToplevelWindowMappingHandleV1, String> {
    let handle = client.map_wlr(wlr_handle_id)?;
    let handle_id = handle.id().protocol_id();
    client.wait_until(T, |s| s.mapping_outcome(handle_id).is_some(), what)?;
    let expected = expect_address(window_id);
    assert_eq!(
        client.state.mapping_outcome(handle_id),
        Some(expected),
        "{what}: expected exact hi/lo for window id {window_id}"
    );
    let MappingOutcome::Address { hi, lo } = expected else {
        unreachable!("expect_address always returns Address");
    };
    let reconstructed = (u64::from(hi) << 32) | u64::from(lo);
    assert_eq!(
        format!("0x{reconstructed:x}"),
        format!("0x{window_id:x}"),
        "synthetic 0x<window_id> address space matches the compat adapter"
    );
    Ok(handle)
}

fn expect_failed(
    client: &mut MappingClient,
    wlr_handle_id: u32,
    what: &str,
) -> Result<HyprlandToplevelWindowMappingHandleV1, String> {
    let handle = client.map_wlr(wlr_handle_id)?;
    let handle_id = handle.id().protocol_id();
    client.wait_until(T, |s| s.mapping_outcome(handle_id).is_some(), what)?;
    assert_eq!(
        client.state.mapping_outcome(handle_id),
        Some(MappingOutcome::Failed),
        "{what}: expected failed event"
    );
    Ok(handle)
}

#[test]
fn hyprland_mapping_maps_wlr_toplevel_and_survives_lock_and_worker_replacement() {
    let sess = start_wm();
    let mut client = MappingClient::connect(&sess.socket_path).expect("connect mapping client");
    assert_eq!(
        client.advertised_version("hyprland_toplevel_mapping_manager_v1"),
        Some(1)
    );
    assert_eq!(
        client.advertised_version("zwlr_foreign_toplevel_manager_v1"),
        Some(3)
    );
    let _win_a = map_window(&sess, "MapAlpha", "app.map.alpha", COL_A);
    client
        .wait_until(
            T,
            |s| s.wlr_handle_id_for_app("app.map.alpha").is_some(),
            "mapped window wlr handle",
        )
        .expect("wlr handle for alpha");
    let wlr_id = client.wlr_handle_id_for_app("app.map.alpha").unwrap();
    let (window_id, _) = window_meta_by_title(&sess, "MapAlpha");
    assert!(window_id > 0);
    if window_id <= u64::from(u32::MAX) {
        assert_eq!((window_id >> 32) as u32, 0, "small ids use hi=0");
    }

    // Exact address, one-shot behavior and repeated request stability.
    let first =
        wait_address(&mut client, wlr_id, window_id, "initial mapping").expect("initial address");
    let first_id = first.id().protocol_id();
    let event_count = client.state.mapping_event_count(first_id);
    client
        .pump_for(Duration::from_millis(50))
        .expect("pump one-shot handle");
    assert_eq!(
        client.state.mapping_event_count(first_id),
        event_count,
        "mapping handle is one-shot"
    );
    first.destroy();
    client.flush().expect("destroy first mapping handle");
    let second =
        wait_address(&mut client, wlr_id, window_id, "repeated mapping").expect("repeated address");
    assert_eq!(
        client.state.mapping_outcome(first_id),
        Some(expect_address(window_id)),
        "first handle result remains stable"
    );
    second.destroy();
    client.roundtrip().expect("roundtrip after handle destroys");

    // Lock state is metadata-only: mapping remains valid while locked and
    // after unlock, with the same authority address.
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
    let locked_map =
        wait_address(&mut client, wlr_id, window_id, "locked mapping").expect("locked address");
    locked_map.destroy();
    lock.unlock_and_destroy().expect("unlock and destroy");
    sess.wait_status(
        |s| s.get("lock_phase").is_some_and(|v| v == "unlocked"),
        T,
        "lock phase unlocked",
    );
    let unlocked_map =
        wait_address(&mut client, wlr_id, window_id, "unlocked mapping").expect("unlocked address");
    unlocked_map.destroy();
    client.roundtrip().expect("roundtrip after lock cycle");

    // Worker replacement preserves the authority window id and mapping result.
    let epoch_before = sess.epoch();
    sess.kill_worker(Signal::KILL);
    sess.wait_epoch_running(epoch_before + 1, T);
    let (recovered_id, _) = window_meta_by_title(&sess, "MapAlpha");
    assert_eq!(recovered_id, window_id, "authority window id stable");
    let recovered_map = wait_address(&mut client, wlr_id, window_id, "post-recovery mapping")
        .expect("post-recovery address");
    recovered_map.destroy();
    client
        .roundtrip()
        .expect("roundtrip after worker recovery mapping");
}

#[test]
fn hyprland_mapping_fails_closed_for_closed_and_stopped_handles_and_isolates_clients() {
    let sess = start_wm();
    let mut client_a = MappingClient::connect(&sess.socket_path).expect("connect client A");
    let mut client_b = MappingClient::connect(&sess.socket_path).expect("connect client B");
    let mut win_a = map_window(&sess, "MapOne", "app.map.one", COL_A);
    let _win_b = map_window(&sess, "MapTwo", "app.map.two", COL_B);
    client_a
        .wait_until(
            T,
            |s| s.wlr_handle_id_for_app("app.map.one").is_some(),
            "A handle one",
        )
        .expect("A sees one");
    client_b
        .wait_until(
            T,
            |s| s.wlr_handle_id_for_app("app.map.two").is_some(),
            "B handle two",
        )
        .expect("B sees two");
    let a_two = client_a.wlr_handle_id_for_app("app.map.two").unwrap();
    let b_two = client_b.wlr_handle_id_for_app("app.map.two").unwrap();
    let (one_id, _) = window_meta_by_title(&sess, "MapOne");
    let (two_id, _) = window_meta_by_title(&sess, "MapTwo");

    // Each client maps its own wlr handle objects independently; a mapping
    // handle created by A cannot refer to B's object identity (Wayland object
    // ids are per-connection and the authority also checks connection equality).
    let a_two_handle =
        wait_address(&mut client_a, a_two, two_id, "A maps two").expect("A two address");
    let b_two_handle =
        wait_address(&mut client_b, b_two, two_id, "B maps two").expect("B two address");
    assert_eq!(
        client_a
            .state
            .mapping_outcome(a_two_handle.id().protocol_id()),
        Some(expect_address(two_id))
    );
    assert_eq!(
        client_b
            .state
            .mapping_outcome(b_two_handle.id().protocol_id()),
        Some(expect_address(two_id))
    );
    let b_one = {
        client_b
            .wait_until(
                T,
                |s| s.wlr_handle_id_for_app("app.map.one").is_some(),
                "B handle one",
            )
            .expect("B sees one");
        client_b.wlr_handle_id_for_app("app.map.one").unwrap()
    };
    let b_one_handle =
        wait_address(&mut client_b, b_one, one_id, "B maps one").expect("B one address");
    assert_eq!(
        client_b
            .state
            .mapping_outcome(b_one_handle.id().protocol_id()),
        Some(expect_address(one_id))
    );

    // Destroying A's manager keeps A's created handle valid until destroy and
    // does not disturb B or channel state.
    client_a
        .destroy_mapping_manager()
        .expect("destroy A mapping manager");
    client_a.roundtrip().expect("roundtrip A manager destroy");
    a_two_handle.destroy();
    client_a
        .flush()
        .expect("destroy A mapping handle after manager destroy");
    client_b.roundtrip().expect("roundtrip B after A teardown");
    let b_two_after_a = wait_address(&mut client_b, b_two, two_id, "B maps two after A teardown")
        .expect("B remains healthy");
    b_two_after_a.destroy();
    b_one_handle.destroy();
    client_b.roundtrip().expect("roundtrip B handle destroys");

    // Closed window -> the authority marks wlr handles closed; mapping fails.
    win_a.unmap().expect("unmap window one");
    client_b
        .wait_until(
            T,
            |s| s.wlr_handles.get(&b_one).is_some_and(|obs| obs.closed >= 1),
            "B sees closed one",
        )
        .expect("closed event");
    let closed_failed =
        expect_failed(&mut client_b, b_one, "closed wlr handle").expect("closed target fails");
    closed_failed.destroy();

    // Stopping the foreign-toplevel manager retires its handles; mapping an
    // old handle object fails instead of panicking or resurrecting state.
    let wlr_manager_id = client_b.wlr_manager.id().protocol_id();
    client_b.stop_wlr_manager().expect("stop B wlr manager");
    client_b
        .wait_until(
            T,
            |s| s.wlr_finished.contains(&wlr_manager_id),
            "B wlr manager finished",
        )
        .expect("finished event");
    let stopped_failed = expect_failed(&mut client_b, b_two, "stopped manager handle")
        .expect("stopped-manager handle fails");
    stopped_failed.destroy();
    client_b
        .roundtrip()
        .expect("roundtrip after failed stale mappings");
    assert_eq!(sess.status()["phase"], "running");
    drop(client_a);
    drop(client_b);
}

#[test]
fn hyprland_mapping_manager_and_handle_bounds_and_disconnect_cleanup() {
    let sess = start_wm();
    let _win = map_window(&sess, "MapBounds", "app.map.bounds", COL_A);
    let baseline: usize = sess.status()["active_connections"]
        .parse()
        .expect("baseline active connections");

    // Per-connection manager bound is 4; manager destroy frees a slot.
    let mut four = MappingClient::connect_with_managers(&sess.socket_path, 4)
        .expect("connect four mapping managers");
    assert_eq!(four.mapping_managers.len(), 4);
    four.mapping_managers[0].destroy();
    four.flush().expect("destroy first manager");
    four.roundtrip().expect("roundtrip manager destroy");
    let replacement = four
        .bind_mapping_manager()
        .expect("bind replacement manager after destroy");
    four.roundtrip().expect("roundtrip replacement manager");
    assert!(replacement.is_alive(), "replacement manager is bound");
    drop(four);
    sess.wait_status(
        |s| {
            s.get("active_connections")
                .and_then(|v| v.parse::<usize>().ok())
                .is_some_and(|count| count <= baseline)
        },
        T,
        "four-manager client disconnect cleanup",
    );

    // Fifth manager on one connection is a bounded protocol error.
    let fifth = MappingClient::connect_with_managers(&sess.socket_path, 5);
    match fifth {
        Err(_) => {}
        Ok(mut client) => {
            let result = client.roundtrip();
            assert!(
                result.is_err(),
                "fifth mapping manager must fail closed with a protocol error"
            );
        }
    }
    sess.wait_status(
        |s| {
            s.get("active_connections")
                .and_then(|v| v.parse::<usize>().ok())
                .is_some_and(|count| count <= baseline)
        },
        T,
        "overflow manager disconnect cleanup",
    );

    // Global manager bound: 16 managers across 4 connections, 17th fails.
    let mut global_clients = Vec::new();
    for _ in 0..4 {
        global_clients.push(
            MappingClient::connect_with_managers(&sess.socket_path, 4)
                .expect("connect global manager budget"),
        );
    }
    let over_global = MappingClient::connect(&sess.socket_path);
    match over_global {
        Err(_) => {}
        Ok(mut client) => {
            let result = client.roundtrip();
            assert!(
                result.is_err(),
                "17th global mapping manager must fail closed"
            );
        }
    }
    drop(global_clients);
    sess.wait_status(
        |s| {
            s.get("active_connections")
                .and_then(|v| v.parse::<usize>().ok())
                .is_some_and(|count| count <= baseline)
        },
        T,
        "global manager clients disconnect cleanup",
    );

    // Per-manager handle bound is 64; 65th handle request is a protocol error.
    let mut client = MappingClient::connect(&sess.socket_path).expect("connect bound client");
    client
        .wait_until(
            T,
            |s| s.wlr_handle_id_for_app("app.map.bounds").is_some(),
            "bounds wlr handle",
        )
        .expect("bounds window visible");
    let wlr_id = client.wlr_handle_id_for_app("app.map.bounds").unwrap();
    let (window_id, _) = window_meta_by_title(&sess, "MapBounds");
    let mut handles = Vec::new();
    for _ in 0..64 {
        handles.push(
            client
                .map_wlr(wlr_id)
                .expect("create mapping handle within bound"),
        );
    }
    client
        .wait_until(
            T,
            |s| s.mapping_outcome_count() == 64,
            "64 mapping outcomes",
        )
        .expect("all 64 bounded handles answered");
    for handle in &handles {
        assert_eq!(
            client.state.mapping_outcome(handle.id().protocol_id()),
            Some(expect_address(window_id))
        );
    }
    let over_handle = client.map_wlr(wlr_id);
    if let Ok(mapping) = over_handle {
        let mapping_id = mapping.id().protocol_id();
        let closed =
            client.roundtrip().is_err() || client.pump_for(Duration::from_millis(200)).is_err();
        assert!(
            closed,
            "65th mapping handle must fail closed with a protocol error"
        );
        assert_eq!(
            client.state.mapping_event_count(mapping_id),
            0,
            "over-limit mapping handle must not receive an address"
        );
    }
    drop(handles);
    drop(client);
    sess.wait_status(
        |s| {
            s.get("active_connections")
                .and_then(|v| v.parse::<usize>().ok())
                .is_some_and(|count| count <= baseline)
        },
        T,
        "handle bound client disconnect cleanup",
    );

    // Session remains healthy and a fresh client maps the same authority id.
    let mut healthy = MappingClient::connect(&sess.socket_path).expect("connect healthy client");
    healthy
        .wait_until(
            T,
            |s| s.wlr_handle_id_for_app("app.map.bounds").is_some(),
            "healthy bounds handle",
        )
        .expect("healthy client sees window");
    let healthy_id = healthy.wlr_handle_id_for_app("app.map.bounds").unwrap();
    let mapped = wait_address(&mut healthy, healthy_id, window_id, "healthy remap")
        .expect("healthy mapping after bounds");
    mapped.destroy();
    healthy.roundtrip().expect("healthy roundtrip");
    assert_eq!(sess.status()["phase"], "running");
}
