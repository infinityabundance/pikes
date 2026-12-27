//! Deterministic xdg-shell probe client for the bounded compatibility guest.
//!
//! Connects to `WAYLAND_DISPLAY`, maps one titled/app_id `xdg_toplevel` backed
//! by a 64x64 solid SHM buffer, prints every `xdg_toplevel.configure` width,
//! height and state list to stdout, and exits on `xdg_toplevel.close`. An
//! optional second argument (`observe`, `client`, `server`, `unset`) creates
//! an xdg-decoration object and observes negotiated modes (and optionally
//! requests one) for pinned-Hyprland reference comparison. Used by
//! `lab/compat_court.sh`. Native Rust only; never linked into Pikes.
#![deny(unsafe_code)]

use std::env;
use std::fs::File;
use std::io::Write;
use std::os::fd::AsFd;

use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::{
    wl_buffer, wl_compositor, wl_registry, wl_shm, wl_shm_pool, wl_surface,
};
use wayland_client::{delegate_noop, Connection, Dispatch, QueueHandle, WEnum};
use wayland_protocols::xdg::decoration::zv1::client::{
    zxdg_decoration_manager_v1, zxdg_toplevel_decoration_v1,
};
use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base};

const PROBE_SIZE: i32 = 64;

struct Probe {
    surface: Option<wl_surface::WlSurface>,
    buffer: Option<wl_buffer::WlBuffer>,
    decoration: Option<zxdg_toplevel_decoration_v1::ZxdgToplevelDecorationV1>,
    request_mode: Option<String>,
    request_sent: bool,
    saw_decoration: bool,
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Probe {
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

impl Dispatch<xdg_wm_base::XdgWmBase, ()> for Probe {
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

impl Dispatch<xdg_surface::XdgSurface, ()> for Probe {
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
            println!("xdg-configure {serial}");
            let _ = std::io::stdout().flush();
            if let (Some(surface), Some(buffer)) = (&state.surface, &state.buffer) {
                surface.attach(Some(buffer), 0, 0);
                surface.damage(0, 0, PROBE_SIZE, PROBE_SIZE);
                surface.commit();
            }
        }
    }
}

impl Dispatch<xdg_toplevel::XdgToplevel, ()> for Probe {
    fn event(
        _state: &mut Self,
        _toplevel: &xdg_toplevel::XdgToplevel,
        event: xdg_toplevel::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        match event {
            xdg_toplevel::Event::Configure {
                width,
                height,
                states,
            } => {
                let states: Vec<u32> = states
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|chunk| u32::from_ne_bytes(*chunk))
                    .collect();
                let states: Vec<String> = states.iter().map(u32::to_string).collect();
                println!("configure {width} {height} states {}", states.join(" "));
                let _ = std::io::stdout().flush();
            }
            xdg_toplevel::Event::Close => std::process::exit(0),
            _ => {}
        }
    }
}

impl Dispatch<zxdg_toplevel_decoration_v1::ZxdgToplevelDecorationV1, ()> for Probe {
    fn event(
        state: &mut Self,
        _decoration: &zxdg_toplevel_decoration_v1::ZxdgToplevelDecorationV1,
        event: zxdg_toplevel_decoration_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        if let zxdg_toplevel_decoration_v1::Event::Configure { mode } = event {
            let mode = match mode {
                WEnum::Value(zxdg_toplevel_decoration_v1::Mode::ClientSide) => 1,
                WEnum::Value(zxdg_toplevel_decoration_v1::Mode::ServerSide) => 2,
                WEnum::Value(_) => 0,
                WEnum::Unknown(value) => value,
            };
            state.saw_decoration = true;
            println!("decoration {mode}");
            let _ = std::io::stdout().flush();
        }
    }
}

delegate_noop!(Probe: ignore wl_compositor::WlCompositor);
delegate_noop!(Probe: ignore wl_surface::WlSurface);
delegate_noop!(Probe: ignore wl_shm::WlShm);
delegate_noop!(Probe: ignore wl_shm_pool::WlShmPool);
delegate_noop!(Probe: ignore wl_buffer::WlBuffer);
delegate_noop!(Probe: ignore zxdg_decoration_manager_v1::ZxdgDecorationManagerV1);

fn main() {
    let Some(name) = env::args().nth(1) else {
        eprintln!("usage: wmprobe TITLE_APP_ID [observe|client|server|unset]");
        std::process::exit(2);
    };
    let request_mode = env::args().nth(2);
    let conn = Connection::connect_to_env().expect("connect to Wayland display");
    let (globals, mut queue) = registry_queue_init::<Probe>(&conn).expect("registry globals");
    let qh = queue.handle();
    let compositor: wl_compositor::WlCompositor =
        globals.bind(&qh, 1..=4, ()).expect("bind wl_compositor");
    let shm: wl_shm::WlShm = globals.bind(&qh, 1..=1, ()).expect("bind wl_shm");
    let wm_base: xdg_wm_base::XdgWmBase = globals.bind(&qh, 1..=2, ()).expect("bind xdg_wm_base");
    let decoration_manager: Option<zxdg_decoration_manager_v1::ZxdgDecorationManagerV1> =
        globals.bind(&qh, 1..=1, ()).ok();
    if decoration_manager.is_none() {
        println!("decoration-manager absent");
        let _ = std::io::stdout().flush();
    }
    let size = (PROBE_SIZE * PROBE_SIZE * 4) as usize;
    let fd =
        rustix::fs::memfd_create("pikes-wmprobe", rustix::fs::MemfdFlags::CLOEXEC).expect("memfd");
    rustix::fs::ftruncate(&fd, size as u64).expect("ftruncate");
    let file = File::from(fd);
    let pixels = [0x30u8, 0x60, 0x90, 0xFF].repeat((PROBE_SIZE * PROBE_SIZE) as usize);
    (&file).write_all(&pixels).expect("fill shm");
    let pool = shm.create_pool(file.as_fd(), size as i32, &qh, ());
    let buffer = pool.create_buffer(
        0,
        PROBE_SIZE,
        PROBE_SIZE,
        PROBE_SIZE * 4,
        wl_shm::Format::Xrgb8888,
        &qh,
        (),
    );
    let surface = compositor.create_surface(&qh, ());
    let xdg_surface = wm_base.get_xdg_surface(&surface, &qh, ());
    let toplevel = xdg_surface.get_toplevel(&qh, ());
    toplevel.set_title(name.clone());
    toplevel.set_app_id(name);
    let decoration = decoration_manager
        .as_ref()
        .map(|manager| manager.get_toplevel_decoration(&toplevel, &qh, ()));
    surface.commit();
    let mut probe = Probe {
        surface: Some(surface),
        buffer: Some(buffer),
        decoration,
        request_mode,
        request_sent: false,
        saw_decoration: false,
    };
    conn.flush().expect("flush initial commit");
    loop {
        queue
            .blocking_dispatch(&mut probe)
            .expect("dispatch events");
        if probe.saw_decoration && !probe.request_sent {
            if let (Some(mode), Some(decoration)) = (&probe.request_mode, &probe.decoration) {
                match mode.as_str() {
                    "client" => {
                        decoration.set_mode(zxdg_toplevel_decoration_v1::Mode::ClientSide);
                        println!("decoration-request client");
                    }
                    "server" => {
                        decoration.set_mode(zxdg_toplevel_decoration_v1::Mode::ServerSide);
                        println!("decoration-request server");
                    }
                    "unset" => {
                        decoration.unset_mode();
                        println!("decoration-request unset");
                    }
                    _ => {
                        println!("decoration-request observe");
                    }
                }
                let _ = std::io::stdout().flush();
                probe.request_sent = true;
            }
        }
        conn.flush().expect("flush requests");
    }
}
