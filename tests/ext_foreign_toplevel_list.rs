//! Default-suite tests for bounded real `ext_foreign_toplevel_list_v1` (v1)
//! authority support: registry advertisement/bind, handle identifier/title/
//! app_id/done events for mapped ordinary WM toplevels across updates, closed
//! events on destroy/unmap, fresh handles on remap, identifier uniqueness and
//! exclusion of layer-shell surfaces.

mod common;

use std::collections::BTreeMap;
use std::path::Path;
use std::time::{Duration, Instant};

use common::{FixtureLayer, LayerFixtureClient, SessionProc, WmFixtureClient};
use rustix::event::{poll, PollFd, PollFlags, Timespec};
use wayland_client::backend::WaylandError;
use wayland_client::globals::{registry_queue_init, GlobalList, GlobalListContents};
use wayland_client::protocol::wl_registry;
use wayland_client::{event_created_child, Connection, Dispatch, EventQueue, Proxy, QueueHandle};
use wayland_protocols::ext::foreign_toplevel_list::v1::client::ext_foreign_toplevel_handle_v1::{
    self, ExtForeignToplevelHandleV1,
};
use wayland_protocols::ext::foreign_toplevel_list::v1::client::ext_foreign_toplevel_list_v1::{
    self, ExtForeignToplevelListV1,
};

const T: Duration = Duration::from_secs(10);
const COL_A: [u8; 4] = [0x10, 0x20, 0x30, 0xFF];
const COL_B: [u8; 4] = [0x40, 0x50, 0x60, 0xFF];
const COL_A2: [u8; 4] = [0x70, 0x80, 0x90, 0xFF];
const COL_LAYER: [u8; 4] = [0x22, 0x33, 0x44, 0xFF];

#[derive(Clone, Debug, PartialEq, Eq)]
enum HandleEvent {
    Identifier(String),
    Title(String),
    AppId(String),
    Done,
    Closed,
}

struct HandleObs {
    identifier: Option<String>,
    title: Option<String>,
    app_id: Option<String>,
    done_count: u32,
    closed_count: u32,
    events: Vec<HandleEvent>,
}

impl HandleObs {
    fn new() -> Self {
        Self {
            identifier: None,
            title: None,
            app_id: None,
            done_count: 0,
            closed_count: 0,
            events: Vec::new(),
        }
    }
}

#[derive(Default)]
struct ListState {
    handles: BTreeMap<u32, HandleObs>,
    order: Vec<u32>,
}

impl ListState {
    fn handle(&self, id: u32) -> &HandleObs {
        self.handles
            .get(&id)
            .unwrap_or_else(|| panic!("missing toplevel handle {id}"))
    }

    fn handle_id_for_app(&self, app_id: &str) -> Option<u32> {
        self.handles.iter().find_map(|(id, obs)| {
            (obs.closed_count == 0 && obs.app_id.as_deref() == Some(app_id)).then_some(*id)
        })
    }

    fn live_handle_id_for_title(&self, title: &str) -> Option<u32> {
        self.handles.iter().find_map(|(id, obs)| {
            (obs.closed_count == 0 && obs.title.as_deref() == Some(title)).then_some(*id)
        })
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for ListState {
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

impl Dispatch<ExtForeignToplevelListV1, ()> for ListState {
    fn event(
        state: &mut Self,
        _proxy: &ExtForeignToplevelListV1,
        event: ext_foreign_toplevel_list_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        if let ext_foreign_toplevel_list_v1::Event::Toplevel { toplevel } = event {
            let id = toplevel.id().protocol_id();
            state.order.push(id);
            state.handles.insert(id, HandleObs::new());
        }
    }

    event_created_child!(ListState, ExtForeignToplevelListV1, [
        ext_foreign_toplevel_list_v1::EVT_TOPLEVEL_OPCODE =>
            (ExtForeignToplevelHandleV1, ()),
    ]);
}

impl Dispatch<ExtForeignToplevelHandleV1, ()> for ListState {
    fn event(
        state: &mut Self,
        proxy: &ExtForeignToplevelHandleV1,
        event: ext_foreign_toplevel_handle_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        let id = proxy.id().protocol_id();
        let Some(obs) = state.handles.get_mut(&id) else {
            return;
        };
        match event {
            ext_foreign_toplevel_handle_v1::Event::Identifier { identifier } => {
                obs.identifier = Some(identifier.clone());
                obs.events.push(HandleEvent::Identifier(identifier));
            }
            ext_foreign_toplevel_handle_v1::Event::Title { title } => {
                obs.title = Some(title.clone());
                obs.events.push(HandleEvent::Title(title));
            }
            ext_foreign_toplevel_handle_v1::Event::AppId { app_id } => {
                obs.app_id = Some(app_id.clone());
                obs.events.push(HandleEvent::AppId(app_id));
            }
            ext_foreign_toplevel_handle_v1::Event::Done => {
                obs.done_count += 1;
                obs.events.push(HandleEvent::Done);
            }
            ext_foreign_toplevel_handle_v1::Event::Closed => {
                obs.closed_count += 1;
                obs.events.push(HandleEvent::Closed);
            }
            _ => {}
        }
    }
}

struct ListClient {
    conn: Connection,
    event_queue: EventQueue<ListState>,
    state: ListState,
    globals: GlobalList,
    list: ExtForeignToplevelListV1,
}

impl ListClient {
    fn connect(socket_path: &Path) -> Result<Self, String> {
        let stream = std::os::unix::net::UnixStream::connect(socket_path)
            .map_err(|e| format!("connect: {e}"))?;
        let conn = Connection::from_socket(stream).map_err(|e| format!("from_socket: {e:?}"))?;
        let (globals, event_queue) =
            registry_queue_init::<ListState>(&conn).map_err(|e| format!("globals: {e:?}"))?;
        let qh = event_queue.handle();
        let list: ExtForeignToplevelListV1 = globals
            .bind(&qh, 1..=1, ())
            .map_err(|e| format!("bind ext_foreign_toplevel_list_v1: {e:?}"))?;
        conn.flush().map_err(|e| format!("flush: {e:?}"))?;
        let mut client = Self {
            conn,
            event_queue,
            state: ListState::default(),
            globals,
            list,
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
        F: FnMut(&ListState) -> bool,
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

#[test]
fn ext_foreign_toplevel_list_global_is_advertised_at_version_one_and_binds() {
    let sess = SessionProc::launch(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let list = ListClient::connect(&sess.socket_path).expect("bind ext list v1");
    assert_eq!(
        list.advertised_version("ext_foreign_toplevel_list_v1"),
        Some(1),
        "ext_foreign_toplevel_list_v1 must be advertised at version 1"
    );
    assert!(
        list.state.order.is_empty(),
        "no WM windows exist without --wm: {:?}",
        list.state.order
    );
    assert!(list.list.version() == 1, "list bound at v1");
    drop(list);
}

#[test]
fn ext_foreign_toplevel_list_exports_updates_closes_and_excludes_layers() {
    let sess = start_wm();
    let mut list = ListClient::connect(&sess.socket_path).expect("connect ext list");
    assert_eq!(
        list.advertised_version("ext_foreign_toplevel_list_v1"),
        Some(1)
    );

    let mut win_a = map_window(&sess, "Alpha", "app.alpha", COL_A);
    let win_b = map_window(&sess, "Beta", "app.beta", COL_B);
    list.wait_until(
        T,
        |s| {
            s.handles.len() == 2
                && s.handles.values().all(|obs| {
                    obs.identifier.is_some()
                        && obs.title.is_some()
                        && obs.app_id.is_some()
                        && obs.done_count >= 1
                })
        },
        "two toplevel handles with initial properties",
    )
    .expect("initial handles");

    let alpha_id = list
        .state
        .handle_id_for_app("app.alpha")
        .expect("alpha handle");
    let beta_id = list
        .state
        .handle_id_for_app("app.beta")
        .expect("beta handle");
    let alpha_identifier = list
        .state
        .handle(alpha_id)
        .identifier
        .clone()
        .expect("alpha identifier");
    let beta_identifier = list
        .state
        .handle(beta_id)
        .identifier
        .clone()
        .expect("beta identifier");
    assert_ne!(alpha_identifier, beta_identifier, "identifiers unique");
    for identifier in [&alpha_identifier, &beta_identifier] {
        assert!(
            !identifier.is_empty()
                && identifier.len() <= 32
                && identifier.bytes().all(|b| b.is_ascii_graphic()),
            "unexpected identifier shape: {identifier:?}"
        );
    }
    assert_eq!(list.state.handle(alpha_id).title.as_deref(), Some("Alpha"));
    assert_eq!(
        list.state.handle(alpha_id).app_id.as_deref(),
        Some("app.alpha")
    );
    assert_eq!(list.state.handle(beta_id).title.as_deref(), Some("Beta"));
    let alpha_events = &list.state.handle(alpha_id).events;
    assert!(
        alpha_events.contains(&HandleEvent::Identifier(alpha_identifier.clone()))
            && alpha_events.contains(&HandleEvent::Title("Alpha".into()))
            && alpha_events.contains(&HandleEvent::AppId("app.alpha".into()))
            && alpha_events.contains(&HandleEvent::Done),
        "initial events={alpha_events:?}"
    );

    // A mapped layer-shell surface must never be announced as a toplevel.
    let mut layer = LayerFixtureClient::connect(
        &sess.socket_path,
        FixtureLayer::Background,
        "pikes-ext-layer",
        false,
    )
    .expect("connect layer");
    layer.set_size(32, 32);
    layer.handshake(T).expect("layer handshake");
    layer
        .commit_solid(COL_LAYER, 32, 32, T)
        .expect("layer frame");
    list.pump_for(Duration::from_millis(100))
        .expect("pump after layer map");
    assert_eq!(
        list.state.handles.len(),
        2,
        "layer-shell surface must not be announced: {:?}",
        list.state.order
    );
    assert_eq!(
        list.state.handle(alpha_id).identifier.as_deref(),
        Some(alpha_identifier.as_str()),
        "identifier stable while layer maps"
    );

    // Title/app_id changes update the existing handle and emit done.
    win_a.set_title("AlphaTwo");
    win_a.set_app_id("app.alpha2");
    list.wait_until(
        T,
        |s| {
            let obs = s.handle(alpha_id);
            obs.title.as_deref() == Some("AlphaTwo")
                && obs.app_id.as_deref() == Some("app.alpha2")
                && obs.done_count >= 2
        },
        "alpha title/app_id update",
    )
    .expect("label update");
    {
        let obs = list.state.handle(alpha_id);
        assert_eq!(
            obs.identifier.as_deref(),
            Some(alpha_identifier.as_str()),
            "identifier must stay stable across label updates"
        );
        let after = &obs.events[4..];
        assert!(
            after.contains(&HandleEvent::Title("AlphaTwo".into()))
                && after.contains(&HandleEvent::AppId("app.alpha2".into()))
                && after.contains(&HandleEvent::Done),
            "update events={after:?}"
        );
    }

    // Destroying a mapped window emits closed on its handle.
    let mut win_b = win_b;
    win_b.destroy_surface().expect("destroy beta surface");
    list.wait_until(
        T,
        |s| s.handle(beta_id).closed_count == 1,
        "beta closed after destroy",
    )
    .expect("beta closed");
    assert_eq!(
        list.state.handle(beta_id).events.last(),
        Some(&HandleEvent::Closed)
    );

    // Unmap/remap creates a fresh handle and never reuses the identifier.
    win_a.unmap().expect("unmap alpha");
    list.wait_until(
        T,
        |s| s.handle(alpha_id).closed_count == 1,
        "alpha closed after unmap",
    )
    .expect("alpha unmap close");
    win_a.remap_initial(T).expect("alpha remap configure");
    win_a
        .commit_solid(COL_A2, 160, 120, T)
        .expect("alpha remap map");
    list.wait_until(
        T,
        |s| {
            s.handles.iter().any(|(id, obs)| {
                *id != alpha_id && obs.closed_count == 0 && obs.title.as_deref() == Some("AlphaTwo")
            })
        },
        "fresh alpha handle after remap",
    )
    .expect("fresh handle");
    let fresh_id = list
        .state
        .live_handle_id_for_title("AlphaTwo")
        .expect("fresh handle id");
    let fresh_identifier = list
        .state
        .handle(fresh_id)
        .identifier
        .clone()
        .expect("fresh identifier");
    assert_ne!(fresh_id, alpha_id);
    assert_ne!(
        fresh_identifier, alpha_identifier,
        "identifier must not be reused across remap"
    );
    assert_eq!(list.state.handle(alpha_id).closed_count, 1);
    assert_eq!(
        list.state
            .handles
            .values()
            .filter(|obs| obs.closed_count == 0)
            .count(),
        1,
        "only the remapped alpha handle is live"
    );
    let _ = &list.list;
}
