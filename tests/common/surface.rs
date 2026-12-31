//! Real Wayland SHM client fixture for the surface hierarchy (xdg popups,
//! wl_subsurfaces, xdg window geometry and xdg-decoration negotiation). It
//! never auto-acknowledges configures so tests control the configure/ack/buffer
//! ordering explicitly, and it tracks pointer/keyboard events for input tests.
#![allow(dead_code)]

use super::{make_memfd, FixtureRegionOp, FixtureRegionRect, KeymapRecord};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::fs::FileExt;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::{Duration, Instant};

use pikes::core::{OUTPUT_HEIGHT, OUTPUT_WIDTH};
use rustix::event::{poll, PollFd, PollFlags, Timespec};
use wayland_client::globals::{registry_queue_init, GlobalList, GlobalListContents};
use wayland_client::protocol::{
    wl_buffer, wl_callback, wl_compositor, wl_data_device, wl_data_device_manager, wl_data_offer,
    wl_data_source, wl_keyboard, wl_pointer, wl_region, wl_registry, wl_seat, wl_shm, wl_shm_pool,
    wl_subcompositor, wl_subsurface, wl_surface,
};
use wayland_client::{
    delegate_noop, event_created_child, Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum,
};
use wayland_protocols::wp::primary_selection::zv1::client::{
    zwp_primary_selection_device_manager_v1, zwp_primary_selection_device_v1,
    zwp_primary_selection_offer_v1, zwp_primary_selection_source_v1,
};
use wayland_protocols::xdg::decoration::zv1::client::{
    zxdg_decoration_manager_v1, zxdg_toplevel_decoration_v1,
};
use wayland_protocols::xdg::shell::client::{
    xdg_popup, xdg_positioner, xdg_surface, xdg_toplevel, xdg_wm_base,
};
use wayland_protocols_wlr::layer_shell::v1::client::{zwlr_layer_shell_v1, zwlr_layer_surface_v1};

mod focus_grab_generated {
    #![allow(dead_code, non_camel_case_types, unused_unsafe, unused_variables)]
    #![allow(non_upper_case_globals, non_snake_case, unused_imports)]
    #![allow(missing_docs, clippy::all)]

    pub mod client {
        use wayland_client;
        use wayland_client::protocol::*;

        pub mod __interfaces {
            use wayland_client::backend as wayland_backend;
            use wayland_client::protocol::__interfaces::*;

            wayland_scanner::generate_interfaces!("protocols/hyprland/hyprland-focus-grab-v1.xml");
        }
        use self::__interfaces::*;

        wayland_scanner::generate_client_code!("protocols/hyprland/hyprland-focus-grab-v1.xml");
    }
}

use self::focus_grab_generated::client::hyprland_focus_grab_manager_v1::{
    self, HyprlandFocusGrabManagerV1,
};
use self::focus_grab_generated::client::hyprland_focus_grab_v1::{self, HyprlandFocusGrabV1};

pub fn pattern_pixels(tag: u8, width: u32, height: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity((width as usize) * (height as usize) * 4);
    for y in 0..height {
        for x in 0..width {
            let b = tag.wrapping_add((x & 0x3f) as u8);
            let g = tag.wrapping_add((y & 0x3f) as u8);
            let r = tag.wrapping_add((((x / 16) + (y / 16)) & 0x3f) as u8);
            out.extend_from_slice(&[b, g, r, 0xFF]);
        }
    }
    out
}

/// One solid or patterned layer for the independent clipped/scrolled scene
/// oracle. `(x, y, tile_w, tile_h)` is the destination window rectangle,
/// `(src_x, src_y)` the buffer pixel mapped to its origin.
pub struct OracleLayer {
    pub x: i32,
    pub y: i32,
    pub tile_w: u32,
    pub tile_h: u32,
    pub src_x: i32,
    pub src_y: i32,
    pub src_w: u32,
    pub src_h: u32,
    pub clip: Option<(i32, i32, u32, u32)>,
    pub pixels: Vec<u8>,
}

impl OracleLayer {
    pub fn solid(x: i32, y: i32, width: u32, height: u32, color: [u8; 4]) -> Self {
        Self {
            x,
            y,
            tile_w: width,
            tile_h: height,
            src_x: 0,
            src_y: 0,
            src_w: width,
            src_h: height,
            clip: None,
            pixels: super::solid_pixels(color, width, height),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn window(
        x: i32,
        y: i32,
        tile_w: u32,
        tile_h: u32,
        src_x: i32,
        src_y: i32,
        src_w: u32,
        src_h: u32,
        pixels: Vec<u8>,
    ) -> Self {
        Self {
            x,
            y,
            tile_w,
            tile_h,
            src_x,
            src_y,
            src_w,
            src_h,
            clip: None,
            pixels,
        }
    }

    pub fn clipped(mut self, x: i32, y: i32, width: u32, height: u32) -> Self {
        self.clip = Some((x, y, width, height));
        self
    }
}

/// Independent prediction of the output for an ordered bottom-to-top layer list
/// with window geometry source offsets and parent clipping.
pub fn expected_scene(layers: &[OracleLayer]) -> Vec<u8> {
    expected_scene_sized(layers, OUTPUT_WIDTH, OUTPUT_HEIGHT)
}

pub fn expected_scene_sized(layers: &[OracleLayer], out_w: u32, out_h: u32) -> Vec<u8> {
    let mut out = crate::common::expected_empty_output_sized(out_w, out_h);
    for layer in layers {
        let start_x = i64::from(layer.x) - i64::from(layer.src_x);
        let start_y = i64::from(layer.y) - i64::from(layer.src_y);
        let mut x0 = i64::from(layer.x).max(start_x).max(0);
        let mut y0 = i64::from(layer.y).max(start_y).max(0);
        let mut x1 =
            (i64::from(layer.x) + i64::from(layer.tile_w)).min(start_x + i64::from(layer.src_w));
        let mut y1 =
            (i64::from(layer.y) + i64::from(layer.tile_h)).min(start_y + i64::from(layer.src_h));
        x1 = x1.min(i64::from(out_w));
        y1 = y1.min(i64::from(out_h));
        if let Some((cx, cy, cw, ch)) = layer.clip {
            x0 = x0.max(i64::from(cx));
            y0 = y0.max(i64::from(cy));
            x1 = x1.min(i64::from(cx) + i64::from(cw));
            y1 = y1.min(i64::from(cy) + i64::from(ch));
        }
        if x0 >= x1 || y0 >= y1 {
            continue;
        }
        for oy in y0..y1 {
            for ox in x0..x1 {
                let sx = (ox - start_x) as usize;
                let sy = (oy - start_y) as usize;
                let si = (sy * layer.src_w as usize + sx) * 4;
                let di = ((oy as usize) * out_w as usize + ox as usize) * 4;
                if si + 4 <= layer.pixels.len() {
                    out[di..di + 4].copy_from_slice(&layer.pixels[si..si + 4]);
                }
            }
        }
    }
    out
}

#[derive(Clone, Debug)]
pub struct PositionerSpec {
    pub width: i32,
    pub height: i32,
    pub anchor_x: i32,
    pub anchor_y: i32,
    pub anchor_w: i32,
    pub anchor_h: i32,
    pub anchor: u32,
    pub gravity: u32,
    pub adjustment: u32,
    pub offset_x: i32,
    pub offset_y: i32,
    pub reactive: bool,
}

impl Default for PositionerSpec {
    fn default() -> Self {
        Self {
            width: 40,
            height: 30,
            anchor_x: 0,
            anchor_y: 0,
            anchor_w: 10,
            anchor_h: 10,
            anchor: 8,  // bottom_right
            gravity: 8, // bottom_right
            adjustment: 0,
            offset_x: 0,
            offset_y: 0,
            reactive: false,
        }
    }
}

fn client_anchor(value: u32) -> xdg_positioner::Anchor {
    match value {
        1 => xdg_positioner::Anchor::Top,
        2 => xdg_positioner::Anchor::Bottom,
        3 => xdg_positioner::Anchor::Left,
        4 => xdg_positioner::Anchor::Right,
        5 => xdg_positioner::Anchor::TopLeft,
        6 => xdg_positioner::Anchor::BottomLeft,
        7 => xdg_positioner::Anchor::TopRight,
        8 => xdg_positioner::Anchor::BottomRight,
        _ => xdg_positioner::Anchor::None,
    }
}

fn client_gravity(value: u32) -> xdg_positioner::Gravity {
    match value {
        1 => xdg_positioner::Gravity::Top,
        2 => xdg_positioner::Gravity::Bottom,
        3 => xdg_positioner::Gravity::Left,
        4 => xdg_positioner::Gravity::Right,
        5 => xdg_positioner::Gravity::TopLeft,
        6 => xdg_positioner::Gravity::BottomLeft,
        7 => xdg_positioner::Gravity::TopRight,
        8 => xdg_positioner::Gravity::BottomRight,
        _ => xdg_positioner::Gravity::None,
    }
}

fn client_adjustment(bits: u32) -> xdg_positioner::ConstraintAdjustment {
    let mut out = xdg_positioner::ConstraintAdjustment::empty();
    if bits & 1 != 0 {
        out |= xdg_positioner::ConstraintAdjustment::SlideX;
    }
    if bits & 2 != 0 {
        out |= xdg_positioner::ConstraintAdjustment::SlideY;
    }
    if bits & 4 != 0 {
        out |= xdg_positioner::ConstraintAdjustment::FlipX;
    }
    if bits & 8 != 0 {
        out |= xdg_positioner::ConstraintAdjustment::FlipY;
    }
    if bits & 16 != 0 {
        out |= xdg_positioner::ConstraintAdjustment::ResizeX;
    }
    if bits & 32 != 0 {
        out |= xdg_positioner::ConstraintAdjustment::ResizeY;
    }
    out
}

#[derive(Clone, Debug)]
pub enum KeyboardStreamEvent {
    Keymap(Vec<u8>),
    Key { key: u32, pressed: bool },
    Modifiers { depressed: u32 },
}

#[derive(Default)]
pub struct SurfaceState {
    pub configure_serials: BTreeMap<usize, Vec<u32>>,
    pub layer_configures: BTreeMap<usize, Vec<(u32, u32, u32)>>,
    pub layer_closed: BTreeMap<usize, u32>,
    pub toplevel_configures: BTreeMap<usize, Vec<(i32, i32, Vec<u32>)>>,
    pub popup_configures: BTreeMap<usize, Vec<(i32, i32, i32, i32)>>,
    pub popup_done: BTreeMap<usize, u32>,
    pub repositioned: BTreeMap<usize, Vec<u32>>,
    pub decoration_configures: BTreeMap<usize, Vec<u32>>,
    pub pointer_enters: Vec<(u32, f64, f64)>,
    pub pointer_enter_serials: Vec<u32>,
    pub pointer_leaves: Vec<u32>,
    pub pointer_motions: Vec<(f64, f64)>,
    pub pointer_buttons: Vec<(u32, u32, bool)>,
    pub keyboard_enters: Vec<u32>,
    pub keyboard_enter_serials: Vec<u32>,
    pub keyboard_leaves: Vec<u32>,
    pub keyboard_enter_keys: Vec<(u32, Vec<u8>)>,
    pub keymaps: Vec<KeymapRecord>,
    pub keyboard_keys: Vec<(u32, u32, bool)>,
    pub keyboard_modifiers: Vec<(u32, u32)>,
    pub keyboard_stream: Vec<KeyboardStreamEvent>,
    pub keyboard_repeat: Option<(i32, i32)>,
    pub released: u64,
    pub callbacks_done: Vec<u64>,
    pub data_selections: Vec<Option<u32>>,
    pub primary_selections: Vec<Option<u32>>,
    pub data_offers: BTreeMap<u32, Vec<String>>,
    pub primary_offers: BTreeMap<u32, Vec<String>>,
    pub data_offer_proxies: BTreeMap<u32, wl_data_offer::WlDataOffer>,
    pub primary_offer_proxies:
        BTreeMap<u32, zwp_primary_selection_offer_v1::ZwpPrimarySelectionOfferV1>,
    pub source_targets: BTreeMap<usize, Vec<Option<String>>>,
    pub source_sends: BTreeMap<usize, Vec<String>>,
    pub source_cancelled: BTreeMap<usize, u32>,
    pub primary_source_sends: BTreeMap<usize, Vec<String>>,
    pub primary_source_cancelled: BTreeMap<usize, u32>,
    pub source_payloads: BTreeMap<(u8, usize, String), Vec<u8>>,
    pub focus_grab_clears: BTreeMap<u32, usize>,
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for SurfaceState {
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

impl Dispatch<wl_buffer::WlBuffer, usize> for SurfaceState {
    fn event(
        state: &mut Self,
        _proxy: &wl_buffer::WlBuffer,
        event: wl_buffer::Event,
        _data: &usize,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        if matches!(event, wl_buffer::Event::Release) {
            state.released += 1;
        }
    }
}

impl Dispatch<wl_callback::WlCallback, u64> for SurfaceState {
    fn event(
        state: &mut Self,
        _proxy: &wl_callback::WlCallback,
        _event: wl_callback::Event,
        data: &u64,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        state.callbacks_done.push(*data);
    }
}

impl Dispatch<xdg_wm_base::XdgWmBase, ()> for SurfaceState {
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

impl Dispatch<xdg_surface::XdgSurface, usize> for SurfaceState {
    fn event(
        state: &mut Self,
        _proxy: &xdg_surface::XdgSurface,
        event: xdg_surface::Event,
        data: &usize,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        if let xdg_surface::Event::Configure { serial } = event {
            state
                .configure_serials
                .entry(*data)
                .or_default()
                .push(serial);
        }
    }
}

impl Dispatch<xdg_toplevel::XdgToplevel, usize> for SurfaceState {
    fn event(
        state: &mut Self,
        _proxy: &xdg_toplevel::XdgToplevel,
        event: xdg_toplevel::Event,
        data: &usize,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        if let xdg_toplevel::Event::Configure {
            width,
            height,
            states,
        } = event
        {
            let states = states
                .as_chunks::<4>()
                .0
                .iter()
                .map(|chunk| u32::from_ne_bytes(*chunk))
                .collect::<Vec<_>>();
            state
                .toplevel_configures
                .entry(*data)
                .or_default()
                .push((width, height, states));
        }
    }
}

impl Dispatch<xdg_popup::XdgPopup, usize> for SurfaceState {
    fn event(
        state: &mut Self,
        _proxy: &xdg_popup::XdgPopup,
        event: xdg_popup::Event,
        data: &usize,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        match event {
            xdg_popup::Event::Configure {
                x,
                y,
                width,
                height,
            } => state
                .popup_configures
                .entry(*data)
                .or_default()
                .push((x, y, width, height)),
            xdg_popup::Event::PopupDone => {
                *state.popup_done.entry(*data).or_default() += 1;
            }
            xdg_popup::Event::Repositioned { token } => {
                state.repositioned.entry(*data).or_default().push(token);
            }
            _ => {}
        }
    }
}

impl Dispatch<zwlr_layer_surface_v1::ZwlrLayerSurfaceV1, usize> for SurfaceState {
    fn event(
        state: &mut Self,
        _proxy: &zwlr_layer_surface_v1::ZwlrLayerSurfaceV1,
        event: zwlr_layer_surface_v1::Event,
        data: &usize,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        match event {
            zwlr_layer_surface_v1::Event::Configure {
                serial,
                width,
                height,
            } => state
                .layer_configures
                .entry(*data)
                .or_default()
                .push((serial, width, height)),
            zwlr_layer_surface_v1::Event::Closed => {
                *state.layer_closed.entry(*data).or_default() += 1;
            }
            _ => {}
        }
    }
}

impl Dispatch<zxdg_toplevel_decoration_v1::ZxdgToplevelDecorationV1, usize> for SurfaceState {
    fn event(
        state: &mut Self,
        _proxy: &zxdg_toplevel_decoration_v1::ZxdgToplevelDecorationV1,
        event: zxdg_toplevel_decoration_v1::Event,
        data: &usize,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        if let zxdg_toplevel_decoration_v1::Event::Configure { mode } = event {
            let value = match mode {
                WEnum::Value(zxdg_toplevel_decoration_v1::Mode::ClientSide) => 1,
                WEnum::Value(zxdg_toplevel_decoration_v1::Mode::ServerSide) => 2,
                _ => 0,
            };
            state
                .decoration_configures
                .entry(*data)
                .or_default()
                .push(value);
        }
    }
}

impl Dispatch<HyprlandFocusGrabManagerV1, ()> for SurfaceState {
    fn event(
        _state: &mut Self,
        _proxy: &HyprlandFocusGrabManagerV1,
        _event: hyprland_focus_grab_manager_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<HyprlandFocusGrabV1, ()> for SurfaceState {
    fn event(
        state: &mut Self,
        proxy: &HyprlandFocusGrabV1,
        event: hyprland_focus_grab_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        let hyprland_focus_grab_v1::Event::Cleared = event;
        *state
            .focus_grab_clears
            .entry(proxy.id().protocol_id())
            .or_default() += 1;
    }
}

impl Dispatch<wl_pointer::WlPointer, ()> for SurfaceState {
    fn event(
        state: &mut Self,
        _proxy: &wl_pointer::WlPointer,
        event: wl_pointer::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        match event {
            wl_pointer::Event::Enter {
                serial,
                surface,
                surface_x,
                surface_y,
                ..
            } => {
                state
                    .pointer_enters
                    .push((surface.id().protocol_id(), surface_x, surface_y));
                state.pointer_enter_serials.push(serial);
            }
            wl_pointer::Event::Leave { surface, .. } => {
                state.pointer_leaves.push(surface.id().protocol_id());
            }
            wl_pointer::Event::Motion {
                surface_x,
                surface_y,
                ..
            } => state.pointer_motions.push((surface_x, surface_y)),
            wl_pointer::Event::Button {
                serial,
                button,
                state: button_state,
                ..
            } => state.pointer_buttons.push((
                serial,
                button,
                matches!(button_state, WEnum::Value(wl_pointer::ButtonState::Pressed)),
            )),
            _ => {}
        }
    }
}

impl Dispatch<wl_keyboard::WlKeyboard, ()> for SurfaceState {
    fn event(
        state: &mut Self,
        _proxy: &wl_keyboard::WlKeyboard,
        event: wl_keyboard::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        match event {
            wl_keyboard::Event::Keymap { format, fd, size } => {
                let format = match format {
                    WEnum::Value(value) => value as u32,
                    WEnum::Unknown(value) => value,
                };
                let mut bytes = Vec::new();
                let mut file = File::from(fd);
                let _ = (&mut file).take(65_536).read_to_end(&mut bytes);
                state
                    .keyboard_stream
                    .push(KeyboardStreamEvent::Keymap(bytes.clone()));
                state.keymaps.push(KeymapRecord {
                    format,
                    size,
                    bytes,
                });
            }
            wl_keyboard::Event::Enter {
                serial,
                surface,
                keys,
                ..
            } => {
                let id = surface.id().protocol_id();
                state.keyboard_enters.push(id);
                state.keyboard_enter_serials.push(serial);
                state.keyboard_enter_keys.push((id, keys));
            }
            wl_keyboard::Event::Leave { surface, .. } => {
                state.keyboard_leaves.push(surface.id().protocol_id());
            }
            wl_keyboard::Event::Key {
                serial,
                key,
                state: key_state,
                ..
            } => {
                let pressed = matches!(key_state, WEnum::Value(wl_keyboard::KeyState::Pressed));
                state
                    .keyboard_stream
                    .push(KeyboardStreamEvent::Key { key, pressed });
                state.keyboard_keys.push((serial, key, pressed));
            }
            wl_keyboard::Event::Modifiers {
                serial,
                mods_depressed,
                ..
            } => {
                state.keyboard_stream.push(KeyboardStreamEvent::Modifiers {
                    depressed: mods_depressed,
                });
                state.keyboard_modifiers.push((serial, mods_depressed));
            }
            wl_keyboard::Event::RepeatInfo { rate, delay } => {
                state.keyboard_repeat = Some((rate, delay));
            }
            _ => {}
        }
    }
}

fn deliver_source_payload(
    state: &mut SurfaceState,
    kind: u8,
    label: usize,
    mime_type: &str,
    fd: OwnedFd,
) {
    let payload = state
        .source_payloads
        .get(&(kind, label, mime_type.to_string()))
        .cloned()
        .unwrap_or_default();
    let mut file = File::from(fd);
    let _ = file.write_all(&payload);
}

impl Dispatch<wl_data_device::WlDataDevice, ()> for SurfaceState {
    fn event(
        state: &mut Self,
        _proxy: &wl_data_device::WlDataDevice,
        event: wl_data_device::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        match event {
            wl_data_device::Event::DataOffer { id } => {
                let pid = id.id().protocol_id();
                state.data_offers.entry(pid).or_default();
                state.data_offer_proxies.insert(pid, id);
            }
            wl_data_device::Event::Selection { id } => {
                state
                    .data_selections
                    .push(id.map(|offer| offer.id().protocol_id()));
            }
            _ => {}
        }
    }

    event_created_child!(SurfaceState, wl_data_device::WlDataDevice, [
        wl_data_device::EVT_DATA_OFFER_OPCODE => (wl_data_offer::WlDataOffer, ()),
    ]);
}

impl Dispatch<wl_data_offer::WlDataOffer, ()> for SurfaceState {
    fn event(
        state: &mut Self,
        proxy: &wl_data_offer::WlDataOffer,
        event: wl_data_offer::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        if let wl_data_offer::Event::Offer { mime_type } = event {
            state
                .data_offers
                .entry(proxy.id().protocol_id())
                .or_default()
                .push(mime_type);
        }
    }
}

impl Dispatch<wl_data_source::WlDataSource, usize> for SurfaceState {
    fn event(
        state: &mut Self,
        _proxy: &wl_data_source::WlDataSource,
        event: wl_data_source::Event,
        data: &usize,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        match event {
            wl_data_source::Event::Target { mime_type } => {
                state
                    .source_targets
                    .entry(*data)
                    .or_default()
                    .push(mime_type);
            }
            wl_data_source::Event::Send { mime_type, fd } => {
                state
                    .source_sends
                    .entry(*data)
                    .or_default()
                    .push(mime_type.clone());
                deliver_source_payload(state, 0, *data, &mime_type, fd);
            }
            wl_data_source::Event::Cancelled => {
                *state.source_cancelled.entry(*data).or_default() += 1;
            }
            _ => {}
        }
    }
}

impl Dispatch<zwp_primary_selection_device_v1::ZwpPrimarySelectionDeviceV1, ()> for SurfaceState {
    fn event(
        state: &mut Self,
        _proxy: &zwp_primary_selection_device_v1::ZwpPrimarySelectionDeviceV1,
        event: zwp_primary_selection_device_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        match event {
            zwp_primary_selection_device_v1::Event::DataOffer { offer } => {
                let pid = offer.id().protocol_id();
                state.primary_offers.entry(pid).or_default();
                state.primary_offer_proxies.insert(pid, offer);
            }
            zwp_primary_selection_device_v1::Event::Selection { id } => {
                state
                    .primary_selections
                    .push(id.map(|offer| offer.id().protocol_id()));
            }
            _ => {}
        }
    }

    event_created_child!(SurfaceState, zwp_primary_selection_device_v1::ZwpPrimarySelectionDeviceV1, [
        zwp_primary_selection_device_v1::EVT_DATA_OFFER_OPCODE => (
            zwp_primary_selection_offer_v1::ZwpPrimarySelectionOfferV1,
            ()
        ),
    ]);
}

impl Dispatch<zwp_primary_selection_offer_v1::ZwpPrimarySelectionOfferV1, ()> for SurfaceState {
    fn event(
        state: &mut Self,
        proxy: &zwp_primary_selection_offer_v1::ZwpPrimarySelectionOfferV1,
        event: zwp_primary_selection_offer_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        if let zwp_primary_selection_offer_v1::Event::Offer { mime_type } = event {
            state
                .primary_offers
                .entry(proxy.id().protocol_id())
                .or_default()
                .push(mime_type);
        }
    }
}

impl Dispatch<zwp_primary_selection_source_v1::ZwpPrimarySelectionSourceV1, usize>
    for SurfaceState
{
    fn event(
        state: &mut Self,
        _proxy: &zwp_primary_selection_source_v1::ZwpPrimarySelectionSourceV1,
        event: zwp_primary_selection_source_v1::Event,
        data: &usize,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        match event {
            zwp_primary_selection_source_v1::Event::Send { mime_type, fd } => {
                state
                    .primary_source_sends
                    .entry(*data)
                    .or_default()
                    .push(mime_type.clone());
                deliver_source_payload(state, 1, *data, &mime_type, fd);
            }
            zwp_primary_selection_source_v1::Event::Cancelled => {
                *state.primary_source_cancelled.entry(*data).or_default() += 1;
            }
            _ => {}
        }
    }
}

delegate_noop!(SurfaceState: ignore wl_compositor::WlCompositor);
delegate_noop!(SurfaceState: ignore wl_surface::WlSurface);
delegate_noop!(SurfaceState: ignore wl_data_device_manager::WlDataDeviceManager);
delegate_noop!(SurfaceState: ignore zwp_primary_selection_device_manager_v1::ZwpPrimarySelectionDeviceManagerV1);
delegate_noop!(SurfaceState: ignore wl_region::WlRegion);
delegate_noop!(SurfaceState: ignore wl_shm::WlShm);
delegate_noop!(SurfaceState: ignore wl_shm_pool::WlShmPool);
delegate_noop!(SurfaceState: ignore wl_subcompositor::WlSubcompositor);
delegate_noop!(SurfaceState: ignore wl_subsurface::WlSubsurface);
delegate_noop!(SurfaceState: ignore wl_seat::WlSeat);
delegate_noop!(SurfaceState: ignore xdg_positioner::XdgPositioner);
delegate_noop!(SurfaceState: ignore zxdg_decoration_manager_v1::ZxdgDecorationManagerV1);
delegate_noop!(SurfaceState: ignore zwlr_layer_shell_v1::ZwlrLayerShellV1);

struct ClientSurface {
    surface: wl_surface::WlSurface,
    xdg_surface: Option<xdg_surface::XdgSurface>,
    toplevel: Option<xdg_toplevel::XdgToplevel>,
    popup: Option<xdg_popup::XdgPopup>,
    subsurface: Option<wl_subsurface::WlSubsurface>,
    decoration: Option<zxdg_toplevel_decoration_v1::ZxdgToplevelDecorationV1>,
    layer_surface: Option<zwlr_layer_surface_v1::ZwlrLayerSurfaceV1>,
}

pub struct SurfaceClient {
    conn: Connection,
    raw_socket: UnixStream,
    event_queue: EventQueue<SurfaceState>,
    state: SurfaceState,
    qh: QueueHandle<SurfaceState>,
    globals: GlobalList,
    compositor: wl_compositor::WlCompositor,
    subcompositor: wl_subcompositor::WlSubcompositor,
    wm_base: xdg_wm_base::XdgWmBase,
    layer_shell: zwlr_layer_shell_v1::ZwlrLayerShellV1,
    decoration_manager: zxdg_decoration_manager_v1::ZxdgDecorationManagerV1,
    data_manager: wl_data_device_manager::WlDataDeviceManager,
    primary_manager: zwp_primary_selection_device_manager_v1::ZwpPrimarySelectionDeviceManagerV1,
    data_device: Option<wl_data_device::WlDataDevice>,
    extra_data_device: Option<wl_data_device::WlDataDevice>,
    primary_device: Option<zwp_primary_selection_device_v1::ZwpPrimarySelectionDeviceV1>,
    sources: BTreeMap<usize, wl_data_source::WlDataSource>,
    primary_sources: BTreeMap<usize, zwp_primary_selection_source_v1::ZwpPrimarySelectionSourceV1>,
    shm: wl_shm::WlShm,
    file: File,
    pool: wl_shm_pool::WlShmPool,
    pool_size: usize,
    next_offset: usize,
    next_buffer_label: usize,
    buffers: Vec<wl_buffer::WlBuffer>,
    surfaces: BTreeMap<usize, ClientSurface>,
    seat: Option<wl_seat::WlSeat>,
    extra_seat: Option<wl_seat::WlSeat>,
    _pointer: Option<wl_pointer::WlPointer>,
    _keyboard: Option<wl_keyboard::WlKeyboard>,
    focus_grab_managers: Vec<HyprlandFocusGrabManagerV1>,
    focus_grabs: BTreeMap<usize, HyprlandFocusGrabV1>,
    focus_grab_ids: BTreeMap<usize, u32>,
}

impl SurfaceClient {
    pub fn connect(socket_path: &Path, with_seat: bool) -> Result<Self, String> {
        let stream = std::os::unix::net::UnixStream::connect(socket_path)
            .map_err(|e| format!("connect: {e}"))?;
        let raw_socket = stream
            .try_clone()
            .map_err(|e| format!("clone socket: {e}"))?;
        let conn = Connection::from_socket(stream).map_err(|e| format!("from_socket: {e:?}"))?;
        let (globals, event_queue) =
            registry_queue_init::<SurfaceState>(&conn).map_err(|e| format!("globals: {e:?}"))?;
        let qh = event_queue.handle();
        let compositor: wl_compositor::WlCompositor = globals
            .bind(&qh, 4..=4, ())
            .map_err(|e| format!("bind compositor: {e:?}"))?;
        let subcompositor: wl_subcompositor::WlSubcompositor = globals
            .bind(&qh, 1..=1, ())
            .map_err(|e| format!("bind subcompositor: {e:?}"))?;
        let decoration_manager: zxdg_decoration_manager_v1::ZxdgDecorationManagerV1 = globals
            .bind(&qh, 1..=1, ())
            .map_err(|e| format!("bind decoration manager: {e:?}"))?;
        let wm_base: xdg_wm_base::XdgWmBase = globals
            .bind(&qh, 1..=3, ())
            .map_err(|e| format!("bind xdg_wm_base: {e:?}"))?;
        let layer_shell: zwlr_layer_shell_v1::ZwlrLayerShellV1 = globals
            .bind(&qh, 1..=4, ())
            .map_err(|e| format!("bind zwlr_layer_shell_v1: {e:?}"))?;
        let data_manager: wl_data_device_manager::WlDataDeviceManager = globals
            .bind(&qh, 1..=3, ())
            .map_err(|e| format!("bind data device manager: {e:?}"))?;
        let primary_manager: zwp_primary_selection_device_manager_v1::ZwpPrimarySelectionDeviceManagerV1 = globals
            .bind(&qh, 1..=1, ())
            .map_err(|e| format!("bind primary selection manager: {e:?}"))?;
        let shm: wl_shm::WlShm = globals
            .bind(&qh, 1..=1, ())
            .map_err(|e| format!("bind shm: {e:?}"))?;
        let (seat, extra_seat, pointer, keyboard, data_device, primary_device) = if with_seat {
            let seat: wl_seat::WlSeat = globals
                .bind(&qh, 5..=5, ())
                .map_err(|e| format!("bind wl_seat: {e:?}"))?;
            let extra_seat: wl_seat::WlSeat = globals
                .bind(&qh, 5..=5, ())
                .map_err(|e| format!("bind extra wl_seat: {e:?}"))?;
            let keyboard = seat.get_keyboard(&qh, ());
            let pointer = seat.get_pointer(&qh, ());
            let data_device = data_manager.get_data_device(&seat, &qh, ());
            let primary_device = primary_manager.get_device(&seat, &qh, ());
            (
                Some(seat),
                Some(extra_seat),
                Some(pointer),
                Some(keyboard),
                Some(data_device),
                Some(primary_device),
            )
        } else {
            (None, None, None, None, None, None)
        };
        let pool_size = 1024 * 1024;
        let file = make_memfd("pikes-surface-client-shm", pool_size as u64);
        let pool = shm.create_pool(file.as_fd(), pool_size as i32, &qh, ());
        Ok(Self {
            conn,
            raw_socket,
            event_queue,
            state: SurfaceState::default(),
            qh,
            globals,
            compositor,
            subcompositor,
            wm_base,
            layer_shell,
            decoration_manager,
            data_manager,
            primary_manager,
            data_device,
            extra_data_device: None,
            primary_device,
            sources: BTreeMap::new(),
            primary_sources: BTreeMap::new(),
            shm,
            file,
            pool,
            pool_size,
            next_offset: 0,
            next_buffer_label: 1,
            buffers: Vec::new(),
            surfaces: BTreeMap::new(),
            seat,
            extra_seat,
            _pointer: pointer,
            _keyboard: keyboard,
            focus_grab_managers: Vec::new(),
            focus_grabs: BTreeMap::new(),
            focus_grab_ids: BTreeMap::new(),
        })
    }

    pub fn advertised_global_version(&self, interface: &str) -> Option<u32> {
        self.globals.contents().with_list(|list| {
            list.iter()
                .find(|global| global.interface == interface)
                .map(|global| global.version)
        })
    }

    pub fn bind_focus_grab_manager(&mut self) -> Result<usize, String> {
        let manager: HyprlandFocusGrabManagerV1 = self
            .globals
            .bind(&self.qh, 1..=1, ())
            .map_err(|e| format!("bind hyprland focus grab manager: {e:?}"))?;
        self.focus_grab_managers.push(manager);
        self.flush()?;
        Ok(self.focus_grab_managers.len() - 1)
    }

    pub fn create_focus_grab(&mut self, manager: usize, label: usize) -> Result<(), String> {
        let manager = self
            .focus_grab_managers
            .get(manager)
            .cloned()
            .ok_or_else(|| format!("focus grab manager {manager} missing"))?;
        let grab = manager.create_grab(&self.qh, ());
        let id = grab.id().protocol_id();
        self.focus_grabs.insert(label, grab);
        self.focus_grab_ids.insert(label, id);
        // Protocol ids are reused after destroy; a fresh grab object starts
        // with a zero cleared count.
        self.state.focus_grab_clears.remove(&id);
        self.flush()
    }

    fn focus_grab_surface(&self, label: usize) -> Result<wl_surface::WlSurface, String> {
        self.surfaces
            .get(&label)
            .map(|entry| entry.surface.clone())
            .ok_or_else(|| format!("surface {label} missing"))
    }

    pub fn focus_grab_add_surface(&mut self, grab: usize, surface: usize) -> Result<(), String> {
        let grab = self
            .focus_grabs
            .get(&grab)
            .cloned()
            .ok_or_else(|| format!("focus grab {grab} missing"))?;
        let surface = self.focus_grab_surface(surface)?;
        grab.add_surface(&surface);
        self.flush()
    }

    pub fn send_foreign_add_surface_raw(
        &self,
        grab: usize,
        foreign_surface_id: u32,
    ) -> Result<(), String> {
        let grab_id = *self
            .focus_grab_ids
            .get(&grab)
            .ok_or_else(|| format!("focus grab {grab} id missing"))?;
        let mut message = Vec::with_capacity(16);
        message.extend_from_slice(&grab_id.to_ne_bytes());
        message.extend_from_slice(&16u32.to_ne_bytes());
        message.extend_from_slice(&0u32.to_ne_bytes());
        message.extend_from_slice(&foreign_surface_id.to_ne_bytes());
        (&self.raw_socket)
            .write_all(&message)
            .map_err(|e| format!("write raw add_surface: {e}"))
    }

    pub fn focus_grab_remove_surface(&mut self, grab: usize, surface: usize) -> Result<(), String> {
        let grab = self
            .focus_grabs
            .get(&grab)
            .cloned()
            .ok_or_else(|| format!("focus grab {grab} missing"))?;
        let surface = self.focus_grab_surface(surface)?;
        grab.remove_surface(&surface);
        self.flush()
    }

    pub fn focus_grab_commit(&mut self, grab: usize) -> Result<(), String> {
        let grab = self
            .focus_grabs
            .get(&grab)
            .cloned()
            .ok_or_else(|| format!("focus grab {grab} missing"))?;
        grab.commit();
        self.flush()
    }

    pub fn destroy_focus_grab(&mut self, grab: usize) -> Result<(), String> {
        let grab = self
            .focus_grabs
            .remove(&grab)
            .ok_or_else(|| format!("focus grab {grab} missing"))?;
        grab.destroy();
        self.flush()
    }

    pub fn destroy_focus_grab_manager(&mut self, manager: usize) -> Result<(), String> {
        let manager = self
            .focus_grab_managers
            .get(manager)
            .cloned()
            .ok_or_else(|| format!("focus grab manager {manager} missing"))?;
        manager.destroy();
        self.flush()
    }

    pub fn focus_grab_cleared(&self, grab: usize) -> usize {
        self.focus_grab_ids
            .get(&grab)
            .and_then(|id| self.state.focus_grab_clears.get(id))
            .copied()
            .unwrap_or(0)
    }

    pub fn wait_focus_grab_cleared(
        &mut self,
        grab: usize,
        count: usize,
        timeout: Duration,
    ) -> Result<(), String> {
        let id = *self
            .focus_grab_ids
            .get(&grab)
            .ok_or_else(|| format!("focus grab {grab} id missing"))?;
        self.wait_until(
            |state| state.focus_grab_clears.get(&id).copied().unwrap_or(0) >= count,
            timeout,
            &format!("focus grab {grab} cleared count {count}"),
        )
    }

    pub fn roundtrip(&mut self) -> Result<(), String> {
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))?;
        self.event_queue
            .roundtrip(&mut self.state)
            .map(|_| ())
            .map_err(|e| format!("roundtrip: {e:?}"))
    }

    pub fn flush(&self) -> Result<(), String> {
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    pub fn protocol_error(&self) -> Option<(u32, String)> {
        self.conn.protocol_error().map(|e| (e.code, e.message))
    }

    pub fn pump(&mut self, timeout: Duration) -> Result<(), String> {
        let deadline = Instant::now() + timeout;
        loop {
            self.event_queue
                .dispatch_pending(&mut self.state)
                .map_err(|e| format!("dispatch: {e:?}"))?;
            if self.conn.protocol_error().is_some() {
                return Ok(());
            }
            let now = Instant::now();
            if now >= deadline {
                return Ok(());
            }
            let ms = deadline
                .saturating_duration_since(now)
                .as_millis()
                .clamp(1, 5) as i64;
            let ts = Timespec {
                tv_sec: 0,
                tv_nsec: ms * 1_000_000,
            };
            let Some(guard) = self.event_queue.prepare_read() else {
                continue;
            };
            let fd = guard.connection_fd();
            let mut pfds = [PollFd::from_borrowed_fd(fd, PollFlags::IN)];
            if matches!(poll(&mut pfds, Some(&ts)), Ok(n) if n > 0) {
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

    pub fn wait_until<F: FnMut(&SurfaceState) -> bool>(
        &mut self,
        mut pred: F,
        timeout: Duration,
        what: &str,
    ) -> Result<(), String> {
        let deadline = Instant::now() + timeout;
        loop {
            self.event_queue
                .dispatch_pending(&mut self.state)
                .map_err(|e| format!("dispatch: {e:?}"))?;
            if let Some((code, message)) = self.protocol_error() {
                return Err(format!(
                    "timeout waiting for {what}: protocol error {code} {message}"
                ));
            }
            if pred(&self.state) {
                return Ok(());
            }
            let now = Instant::now();
            if now >= deadline {
                return Err(format!("timeout waiting for {what}"));
            }
            let ms = deadline
                .saturating_duration_since(now)
                .as_millis()
                .clamp(1, 5) as i64;
            let ts = Timespec {
                tv_sec: 0,
                tv_nsec: ms * 1_000_000,
            };
            let Some(guard) = self.event_queue.prepare_read() else {
                continue;
            };
            let fd = guard.connection_fd();
            let mut pfds = [PollFd::from_borrowed_fd(fd, PollFlags::IN)];
            if matches!(poll(&mut pfds, Some(&ts)), Ok(n) if n > 0) {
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

    fn grow_pool(&mut self, end: usize) -> Result<(), String> {
        if end <= self.pool_size {
            return Ok(());
        }
        let new_size = end.div_ceil(1024 * 1024) * 1024 * 1024;
        rustix::fs::ftruncate(&self.file, new_size as u64)
            .map_err(|e| format!("grow pool: {e}"))?;
        self.pool.resize(new_size as i32);
        self.pool_size = new_size;
        Ok(())
    }

    pub fn create_buffer(
        &mut self,
        pixels: &[u8],
        width: u32,
        height: u32,
    ) -> Result<wl_buffer::WlBuffer, String> {
        let len = (width as usize)
            .checked_mul(height as usize)
            .and_then(|v| v.checked_mul(4))
            .ok_or_else(|| "buffer overflow".to_string())?;
        if len == 0
            || pixels.len() != len
            || width > pikes::core::MAX_SURFACE_DIM
            || height > pikes::core::MAX_SURFACE_DIM
            || len > pikes::core::MAX_SNAPSHOT_BYTES
        {
            return Err(format!("invalid buffer {}x{}", width, height));
        }
        let offset = self.next_offset.div_ceil(64) * 64;
        self.grow_pool(offset + len)?;
        self.file
            .write_all_at(pixels, offset as u64)
            .map_err(|e| format!("write buffer: {e}"))?;
        self.next_offset = offset + len;
        let label = self.next_buffer_label;
        self.next_buffer_label += 1;
        let buffer = self.pool.create_buffer(
            offset as i32,
            width as i32,
            height as i32,
            (width * 4) as i32,
            wl_shm::Format::Xrgb8888,
            &self.qh,
            label,
        );
        self.buffers.push(buffer.clone());
        Ok(buffer)
    }

    pub fn solid_buffer(
        &mut self,
        color: [u8; 4],
        width: u32,
        height: u32,
    ) -> Result<wl_buffer::WlBuffer, String> {
        let pixels = super::solid_pixels(color, width, height);
        self.create_buffer(&pixels, width, height)
    }

    pub fn pattern_buffer(
        &mut self,
        tag: u8,
        width: u32,
        height: u32,
    ) -> Result<wl_buffer::WlBuffer, String> {
        let pixels = pattern_pixels(tag, width, height);
        self.create_buffer(&pixels, width, height)
    }

    fn surface_mut(&mut self, label: usize) -> Result<&mut ClientSurface, String> {
        self.surfaces
            .get_mut(&label)
            .ok_or_else(|| format!("unknown surface label {label}"))
    }

    pub fn create_toplevel(&mut self, label: usize, app_id: &str) -> Result<(), String> {
        let surface = self.compositor.create_surface(&self.qh, ());
        let xdg_surface = self.wm_base.get_xdg_surface(&surface, &self.qh, label);
        let toplevel = xdg_surface.get_toplevel(&self.qh, label);
        toplevel.set_title(format!("pikes-surface-{label}"));
        toplevel.set_app_id(app_id.to_string());
        self.surfaces.insert(
            label,
            ClientSurface {
                surface,
                xdg_surface: Some(xdg_surface),
                toplevel: Some(toplevel),
                popup: None,
                subsurface: None,
                decoration: None,
                layer_surface: None,
            },
        );
        self.flush()
    }

    pub fn create_plain_surface(&mut self, label: usize) -> Result<(), String> {
        let surface = self.compositor.create_surface(&self.qh, ());
        self.surfaces.insert(
            label,
            ClientSurface {
                surface,
                xdg_surface: None,
                toplevel: None,
                popup: None,
                subsurface: None,
                decoration: None,
                layer_surface: None,
            },
        );
        self.flush()
    }

    pub fn assign_subsurface(&mut self, label: usize, parent: usize) -> Result<(), String> {
        let parent_surface = self
            .surfaces
            .get(&parent)
            .ok_or_else(|| format!("unknown parent surface {parent}"))?
            .surface
            .clone();
        let surface = self
            .surfaces
            .get(&label)
            .ok_or_else(|| format!("unknown surface {label}"))?
            .surface
            .clone();
        let sub = self
            .subcompositor
            .get_subsurface(&surface, &parent_surface, &self.qh, ());
        self.surface_mut(label)?.subsurface = Some(sub);
        self.flush()
    }

    pub fn request_xdg_surface(&mut self, label: usize) -> Result<(), String> {
        let surface = self
            .surfaces
            .get(&label)
            .ok_or_else(|| format!("unknown surface {label}"))?
            .surface
            .clone();
        let xdg = self.wm_base.get_xdg_surface(&surface, &self.qh, label);
        self.surface_mut(label)?.xdg_surface = Some(xdg);
        self.flush()
    }

    pub fn request_toplevel(&mut self, label: usize, app_id: &str) -> Result<(), String> {
        let xdg = self
            .surfaces
            .get(&label)
            .and_then(|entry| entry.xdg_surface.clone())
            .ok_or_else(|| format!("xdg_surface {label} missing"))?;
        let toplevel = xdg.get_toplevel(&self.qh, label);
        toplevel.set_title(format!("pikes-surface-{label}"));
        toplevel.set_app_id(app_id.to_string());
        self.surface_mut(label)?.toplevel = Some(toplevel);
        self.flush()
    }

    pub fn wait_protocol_error(&mut self, timeout: Duration) -> Option<(u32, String)> {
        let deadline = Instant::now() + timeout;
        loop {
            let _ = self.pump(Duration::from_millis(5));
            if let Some(err) = self.protocol_error() {
                return Some(err);
            }
            if Instant::now() >= deadline {
                return None;
            }
        }
    }

    pub fn create_subsurface(&mut self, label: usize, parent: usize) -> Result<(), String> {
        let parent_surface = self
            .surfaces
            .get(&parent)
            .ok_or_else(|| format!("unknown parent surface {parent}"))?
            .surface
            .clone();
        let surface = self.compositor.create_surface(&self.qh, ());
        let sub = self
            .subcompositor
            .get_subsurface(&surface, &parent_surface, &self.qh, ());
        self.surfaces.insert(
            label,
            ClientSurface {
                surface,
                xdg_surface: None,
                toplevel: None,
                popup: None,
                subsurface: Some(sub),
                decoration: None,
                layer_surface: None,
            },
        );
        self.flush()
    }

    pub fn create_decoration(&mut self, label: usize) -> Result<(), String> {
        let toplevel = self
            .surfaces
            .get(&label)
            .and_then(|entry| entry.toplevel.clone())
            .ok_or_else(|| format!("toplevel {label} missing"))?;
        let decoration = self
            .decoration_manager
            .get_toplevel_decoration(&toplevel, &self.qh, label);
        self.surface_mut(label)?.decoration = Some(decoration);
        self.flush()
    }

    pub fn create_duplicate_decoration(&mut self, label: usize) -> Result<(), String> {
        let toplevel = self
            .surfaces
            .get(&label)
            .and_then(|entry| entry.toplevel.clone())
            .ok_or_else(|| format!("toplevel {label} missing"))?;
        let _duplicate = self
            .decoration_manager
            .get_toplevel_decoration(&toplevel, &self.qh, label);
        self.flush()
    }

    pub fn set_decoration_mode(&mut self, label: usize, client_side: bool) -> Result<(), String> {
        let decoration = self
            .surfaces
            .get(&label)
            .and_then(|entry| entry.decoration.clone())
            .ok_or_else(|| format!("decoration {label} missing"))?;
        decoration.set_mode(if client_side {
            zxdg_toplevel_decoration_v1::Mode::ClientSide
        } else {
            zxdg_toplevel_decoration_v1::Mode::ServerSide
        });
        self.flush()
    }

    pub fn unset_decoration_mode(&mut self, label: usize) -> Result<(), String> {
        let decoration = self
            .surfaces
            .get(&label)
            .and_then(|entry| entry.decoration.clone())
            .ok_or_else(|| format!("decoration {label} missing"))?;
        decoration.unset_mode();
        self.flush()
    }

    pub fn create_positioner(&self, spec: &PositionerSpec) -> xdg_positioner::XdgPositioner {
        let positioner = self.wm_base.create_positioner(&self.qh, ());
        positioner.set_size(spec.width, spec.height);
        positioner.set_anchor_rect(spec.anchor_x, spec.anchor_y, spec.anchor_w, spec.anchor_h);
        positioner.set_anchor(client_anchor(spec.anchor));
        positioner.set_gravity(client_gravity(spec.gravity));
        if spec.adjustment != 0 {
            positioner.set_constraint_adjustment(client_adjustment(spec.adjustment));
        }
        if spec.offset_x != 0 || spec.offset_y != 0 {
            positioner.set_offset(spec.offset_x, spec.offset_y);
        }
        if spec.reactive {
            positioner.set_reactive();
        }
        let _ = self.flush();
        positioner
    }

    pub fn create_popup(
        &mut self,
        label: usize,
        parent: usize,
        positioner: &xdg_positioner::XdgPositioner,
    ) -> Result<(), String> {
        let parent_xdg = self
            .surfaces
            .get(&parent)
            .and_then(|entry| entry.xdg_surface.clone())
            .ok_or_else(|| format!("parent xdg_surface {parent} missing"))?;
        let surface = self.compositor.create_surface(&self.qh, ());
        let xdg_surface = self.wm_base.get_xdg_surface(&surface, &self.qh, label);
        let popup = xdg_surface.get_popup(Some(&parent_xdg), positioner, &self.qh, label);
        self.surfaces.insert(
            label,
            ClientSurface {
                surface,
                xdg_surface: Some(xdg_surface),
                toplevel: None,
                popup: Some(popup),
                subsurface: None,
                decoration: None,
                layer_surface: None,
            },
        );
        self.flush()
    }

    pub fn create_unparented_popup(
        &mut self,
        label: usize,
        positioner: &xdg_positioner::XdgPositioner,
    ) -> Result<(), String> {
        let surface = self.compositor.create_surface(&self.qh, ());
        let xdg_surface = self.wm_base.get_xdg_surface(&surface, &self.qh, label);
        let popup = xdg_surface.get_popup(None, positioner, &self.qh, label);
        self.surfaces.insert(
            label,
            ClientSurface {
                surface,
                xdg_surface: Some(xdg_surface),
                toplevel: None,
                popup: Some(popup),
                subsurface: None,
                decoration: None,
                layer_surface: None,
            },
        );
        self.flush()
    }

    pub fn create_layer_surface(
        &mut self,
        label: usize,
        layer: super::FixtureLayer,
        namespace: &str,
    ) -> Result<(), String> {
        let surface = self.compositor.create_surface(&self.qh, ());
        let client_layer = match layer {
            super::FixtureLayer::Background => zwlr_layer_shell_v1::Layer::Background,
            super::FixtureLayer::Bottom => zwlr_layer_shell_v1::Layer::Bottom,
            super::FixtureLayer::Top => zwlr_layer_shell_v1::Layer::Top,
            super::FixtureLayer::Overlay => zwlr_layer_shell_v1::Layer::Overlay,
        };
        let layer_surface = self.layer_shell.get_layer_surface(
            &surface,
            None,
            client_layer,
            namespace.to_string(),
            &self.qh,
            label,
        );
        self.surfaces.insert(
            label,
            ClientSurface {
                surface,
                xdg_surface: None,
                toplevel: None,
                popup: None,
                subsurface: None,
                decoration: None,
                layer_surface: Some(layer_surface),
            },
        );
        self.flush()
    }

    fn layer_surface(
        &self,
        label: usize,
    ) -> Result<zwlr_layer_surface_v1::ZwlrLayerSurfaceV1, String> {
        self.surfaces
            .get(&label)
            .and_then(|entry| entry.layer_surface.clone())
            .ok_or_else(|| format!("layer surface {label} missing"))
    }

    pub fn layer_set_anchor(&mut self, label: usize, bits: u32) -> Result<(), String> {
        let mut anchor = zwlr_layer_surface_v1::Anchor::empty();
        if bits & 1 != 0 {
            anchor |= zwlr_layer_surface_v1::Anchor::Top;
        }
        if bits & 2 != 0 {
            anchor |= zwlr_layer_surface_v1::Anchor::Bottom;
        }
        if bits & 4 != 0 {
            anchor |= zwlr_layer_surface_v1::Anchor::Left;
        }
        if bits & 8 != 0 {
            anchor |= zwlr_layer_surface_v1::Anchor::Right;
        }
        self.layer_surface(label)?.set_anchor(anchor);
        self.flush()
    }

    pub fn layer_set_size(&mut self, label: usize, width: u32, height: u32) -> Result<(), String> {
        self.layer_surface(label)?.set_size(width, height);
        self.flush()
    }

    pub fn layer_set_exclusive_zone(&mut self, label: usize, zone: i32) -> Result<(), String> {
        self.layer_surface(label)?.set_exclusive_zone(zone);
        self.flush()
    }

    pub fn layer_set_margin(
        &mut self,
        label: usize,
        top: i32,
        right: i32,
        bottom: i32,
        left: i32,
    ) -> Result<(), String> {
        self.layer_surface(label)?
            .set_margin(top, right, bottom, left);
        self.flush()
    }

    pub fn layer_set_keyboard_interactivity(
        &mut self,
        label: usize,
        value: u32,
    ) -> Result<(), String> {
        let value = match value {
            0 => zwlr_layer_surface_v1::KeyboardInteractivity::None,
            1 => zwlr_layer_surface_v1::KeyboardInteractivity::Exclusive,
            _ => zwlr_layer_surface_v1::KeyboardInteractivity::OnDemand,
        };
        self.layer_surface(label)?.set_keyboard_interactivity(value);
        self.flush()
    }

    pub fn layer_set_layer(
        &mut self,
        label: usize,
        layer: super::FixtureLayer,
    ) -> Result<(), String> {
        let client_layer = match layer {
            super::FixtureLayer::Background => zwlr_layer_shell_v1::Layer::Background,
            super::FixtureLayer::Bottom => zwlr_layer_shell_v1::Layer::Bottom,
            super::FixtureLayer::Top => zwlr_layer_shell_v1::Layer::Top,
            super::FixtureLayer::Overlay => zwlr_layer_shell_v1::Layer::Overlay,
        };
        self.layer_surface(label)?.set_layer(client_layer);
        self.flush()
    }

    pub fn layer_configures(&self, label: usize) -> Vec<(u32, u32, u32)> {
        self.state
            .layer_configures
            .get(&label)
            .cloned()
            .unwrap_or_default()
    }

    pub fn wait_layer_configure(
        &mut self,
        label: usize,
        count: usize,
        timeout: Duration,
    ) -> Result<(), String> {
        self.wait_until(
            |state| {
                state
                    .layer_configures
                    .get(&label)
                    .is_some_and(|list| list.len() >= count)
            },
            timeout,
            &format!("layer surface {label} configure {count}"),
        )
    }

    pub fn ack_layer_configure(&mut self, label: usize, serial: u32) -> Result<(), String> {
        self.layer_surface(label)?.ack_configure(serial);
        self.flush()
    }

    pub fn create_layer_popup(
        &mut self,
        layer_label: usize,
        popup_label: usize,
        positioner: &xdg_positioner::XdgPositioner,
    ) -> Result<(), String> {
        let layer_surface = self.layer_surface(layer_label)?;
        let surface = self.compositor.create_surface(&self.qh, ());
        let xdg_surface = self
            .wm_base
            .get_xdg_surface(&surface, &self.qh, popup_label);
        let popup = xdg_surface.get_popup(None, positioner, &self.qh, popup_label);
        layer_surface.get_popup(&popup);
        self.surfaces.insert(
            popup_label,
            ClientSurface {
                surface,
                xdg_surface: Some(xdg_surface),
                toplevel: None,
                popup: Some(popup),
                subsurface: None,
                decoration: None,
                layer_surface: None,
            },
        );
        self.flush()
    }

    pub fn attach_popup_to_layer(
        &mut self,
        layer_label: usize,
        popup_label: usize,
    ) -> Result<(), String> {
        let layer_surface = self.layer_surface(layer_label)?;
        let popup = self
            .surfaces
            .get(&popup_label)
            .and_then(|entry| entry.popup.clone())
            .ok_or_else(|| format!("popup {popup_label} missing"))?;
        layer_surface.get_popup(&popup);
        self.flush()
    }

    pub fn popup_reposition(
        &mut self,
        label: usize,
        positioner: &xdg_positioner::XdgPositioner,
        token: u32,
    ) -> Result<(), String> {
        let popup = self
            .surfaces
            .get(&label)
            .and_then(|entry| entry.popup.clone())
            .ok_or_else(|| format!("popup {label} missing"))?;
        popup.reposition(positioner, token);
        self.flush()
    }

    pub fn popup_grab(&mut self, label: usize, serial: u32) -> Result<(), String> {
        self.popup_grab_on_seat(label, serial, false)
    }

    pub fn popup_grab_on_extra_seat(&mut self, label: usize, serial: u32) -> Result<(), String> {
        self.popup_grab_on_seat(label, serial, true)
    }

    fn popup_grab_on_seat(&mut self, label: usize, serial: u32, extra: bool) -> Result<(), String> {
        let popup = self
            .surfaces
            .get(&label)
            .and_then(|entry| entry.popup.clone())
            .ok_or_else(|| format!("popup {label} missing"))?;
        let seat = if extra {
            self.extra_seat.clone()
        } else {
            self.seat.clone()
        }
        .ok_or_else(|| "client has no seat".to_string())?;
        popup.grab(&seat, serial);
        self.flush()
    }

    pub fn destroy_popup(&mut self, label: usize) -> Result<(), String> {
        if let Some(entry) = self.surfaces.remove(&label) {
            if let Some(popup) = entry.popup {
                popup.destroy();
            }
            if let Some(xdg) = entry.xdg_surface {
                xdg.destroy();
            }
            entry.surface.destroy();
        }
        self.flush()
    }

    pub fn destroy_subsurface(&mut self, label: usize) -> Result<(), String> {
        if let Some(entry) = self.surfaces.remove(&label) {
            if let Some(sub) = entry.subsurface {
                sub.destroy();
            }
            entry.surface.destroy();
        }
        self.flush()
    }

    pub fn destroy_toplevel_object(&mut self, label: usize) -> Result<(), String> {
        if let Some(entry) = self.surfaces.get_mut(&label) {
            if let Some(toplevel) = entry.toplevel.take() {
                toplevel.destroy();
            }
        }
        self.flush()
    }

    pub fn destroy_layer_surface_object(&mut self, label: usize) -> Result<(), String> {
        if let Some(entry) = self.surfaces.get_mut(&label) {
            if let Some(layer_surface) = entry.layer_surface.take() {
                layer_surface.destroy();
            }
        }
        self.flush()
    }

    pub fn destroy_wl_surface(&mut self, label: usize) -> Result<(), String> {
        if let Some(entry) = self.surfaces.remove(&label) {
            entry.surface.destroy();
        }
        self.flush()
    }

    pub fn destroy_surface_group(&mut self, label: usize) -> Result<(), String> {
        if let Some(entry) = self.surfaces.remove(&label) {
            if let Some(decoration) = entry.decoration {
                decoration.destroy();
            }
            if let Some(popup) = entry.popup {
                popup.destroy();
            }
            if let Some(toplevel) = entry.toplevel {
                toplevel.destroy();
            }
            if let Some(sub) = entry.subsurface {
                sub.destroy();
            }
            if let Some(layer_surface) = entry.layer_surface {
                layer_surface.destroy();
            }
            if let Some(xdg) = entry.xdg_surface {
                xdg.destroy();
            }
            entry.surface.destroy();
        }
        self.flush()
    }

    pub fn set_window_geometry(
        &mut self,
        label: usize,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
    ) -> Result<(), String> {
        let xdg = self
            .surfaces
            .get(&label)
            .and_then(|entry| entry.xdg_surface.clone())
            .ok_or_else(|| format!("xdg_surface {label} missing"))?;
        xdg.set_window_geometry(x, y, width, height);
        self.flush()
    }

    pub fn toplevel_set_fullscreen(&mut self, label: usize) -> Result<(), String> {
        let toplevel = self
            .surfaces
            .get(&label)
            .and_then(|entry| entry.toplevel.clone())
            .ok_or_else(|| format!("toplevel {label} missing"))?;
        toplevel.set_fullscreen(None);
        self.flush()
    }

    pub fn subsurface_set_position(&mut self, label: usize, x: i32, y: i32) -> Result<(), String> {
        let sub = self
            .surfaces
            .get(&label)
            .and_then(|entry| entry.subsurface.clone())
            .ok_or_else(|| format!("subsurface {label} missing"))?;
        sub.set_position(x, y);
        self.flush()
    }

    pub fn subsurface_place_above(&mut self, label: usize, sibling: usize) -> Result<(), String> {
        let sibling_surface = self
            .surfaces
            .get(&sibling)
            .ok_or_else(|| format!("sibling {sibling} missing"))?
            .surface
            .clone();
        let sub = self
            .surfaces
            .get(&label)
            .and_then(|entry| entry.subsurface.clone())
            .ok_or_else(|| format!("subsurface {label} missing"))?;
        sub.place_above(&sibling_surface);
        self.flush()
    }

    pub fn subsurface_place_below(&mut self, label: usize, sibling: usize) -> Result<(), String> {
        let sibling_surface = self
            .surfaces
            .get(&sibling)
            .ok_or_else(|| format!("sibling {sibling} missing"))?
            .surface
            .clone();
        let sub = self
            .surfaces
            .get(&label)
            .and_then(|entry| entry.subsurface.clone())
            .ok_or_else(|| format!("subsurface {label} missing"))?;
        sub.place_below(&sibling_surface);
        self.flush()
    }

    pub fn subsurface_set_sync(&mut self, label: usize, sync: bool) -> Result<(), String> {
        let sub = self
            .surfaces
            .get(&label)
            .and_then(|entry| entry.subsurface.clone())
            .ok_or_else(|| format!("subsurface {label} missing"))?;
        if sync {
            sub.set_sync();
        } else {
            sub.set_desync();
        }
        self.flush()
    }

    pub fn surface_id(&self, label: usize) -> Result<u32, String> {
        Ok(self
            .surfaces
            .get(&label)
            .ok_or_else(|| format!("surface {label} missing"))?
            .surface
            .id()
            .protocol_id())
    }

    /// Set a wl_surface input region for the next commit. An empty slice sets
    /// an empty region (fully click-through).
    pub fn set_input_region(
        &mut self,
        label: usize,
        rects: &[FixtureRegionRect],
    ) -> Result<(), String> {
        let surface = self
            .surfaces
            .get(&label)
            .ok_or_else(|| format!("surface {label} missing"))?
            .surface
            .clone();
        let region = self.compositor.create_region(&self.qh, ());
        for rect in rects {
            match rect.op {
                FixtureRegionOp::Add => region.add(rect.x, rect.y, rect.width, rect.height),
                FixtureRegionOp::Subtract => {
                    region.subtract(rect.x, rect.y, rect.width, rect.height)
                }
            }
        }
        surface.set_input_region(Some(&region));
        region.destroy();
        self.flush()
    }

    /// Reset the wl_surface input region to the protocol default whole surface.
    pub fn clear_input_region(&mut self, label: usize) -> Result<(), String> {
        let surface = self
            .surfaces
            .get(&label)
            .ok_or_else(|| format!("surface {label} missing"))?
            .surface
            .clone();
        surface.set_input_region(None);
        self.flush()
    }

    fn commit_surface(
        &mut self,
        label: usize,
        attach: Option<Option<&wl_buffer::WlBuffer>>,
        damage: Option<(u32, u32)>,
        callback: Option<u64>,
    ) -> Result<(), String> {
        let surface = self
            .surfaces
            .get(&label)
            .ok_or_else(|| format!("surface {label} missing"))?
            .surface
            .clone();
        match attach {
            Some(Some(buffer)) => surface.attach(Some(buffer), 0, 0),
            Some(None) => surface.attach(None, 0, 0),
            None => {}
        }
        if let Some((width, height)) = damage {
            surface.damage(0, 0, width as i32, height as i32);
        }
        if let Some(seq) = callback {
            let _ = surface.frame(&self.qh, seq);
        }
        surface.commit();
        self.flush()
    }

    /// Commit without attaching a buffer (initial configure / state-only).
    pub fn commit_empty(&mut self, label: usize) -> Result<(), String> {
        self.commit_surface(label, None, None, None)
    }

    /// Attach a null buffer (unmap).
    pub fn commit_null(&mut self, label: usize) -> Result<(), String> {
        self.commit_surface(label, Some(None), None, None)
    }

    pub fn commit_solid(
        &mut self,
        label: usize,
        color: [u8; 4],
        width: u32,
        height: u32,
    ) -> Result<(), String> {
        let buffer = self.solid_buffer(color, width, height)?;
        self.commit_surface(label, Some(Some(&buffer)), Some((width, height)), None)
    }

    pub fn commit_pattern(
        &mut self,
        label: usize,
        tag: u8,
        width: u32,
        height: u32,
    ) -> Result<(), String> {
        let buffer = self.pattern_buffer(tag, width, height)?;
        self.commit_surface(label, Some(Some(&buffer)), Some((width, height)), None)
    }

    pub fn commit_solid_callback(
        &mut self,
        label: usize,
        color: [u8; 4],
        width: u32,
        height: u32,
        seq: u64,
    ) -> Result<(), String> {
        let buffer = self.solid_buffer(color, width, height)?;
        self.commit_surface(label, Some(Some(&buffer)), Some((width, height)), Some(seq))
    }

    pub fn wait_configure(
        &mut self,
        label: usize,
        count: usize,
        timeout: Duration,
    ) -> Result<(), String> {
        self.wait_until(
            |state| {
                state
                    .configure_serials
                    .get(&label)
                    .is_some_and(|list| list.len() >= count)
            },
            timeout,
            &format!("xdg_surface {label} configure {count}"),
        )
    }

    pub fn configure_serials(&self, label: usize) -> Vec<u32> {
        self.state
            .configure_serials
            .get(&label)
            .cloned()
            .unwrap_or_default()
    }

    pub fn last_configure_serial(&self, label: usize) -> Option<u32> {
        self.state
            .configure_serials
            .get(&label)
            .and_then(|list| list.last().copied())
    }

    pub fn ack_configure(&mut self, label: usize, serial: u32) -> Result<(), String> {
        let xdg = self
            .surfaces
            .get(&label)
            .and_then(|entry| entry.xdg_surface.clone())
            .ok_or_else(|| format!("xdg_surface {label} missing"))?;
        xdg.ack_configure(serial);
        self.flush()
    }

    pub fn ack_latest_configure(&mut self, label: usize) -> Result<u32, String> {
        let serial = self
            .last_configure_serial(label)
            .ok_or_else(|| format!("no configure for {label}"))?;
        self.ack_configure(label, serial)?;
        Ok(serial)
    }

    pub fn toplevel_configures(&self, label: usize) -> Vec<(i32, i32, Vec<u32>)> {
        self.state
            .toplevel_configures
            .get(&label)
            .cloned()
            .unwrap_or_default()
    }

    pub fn wait_toplevel_configures(
        &mut self,
        label: usize,
        count: usize,
        timeout: Duration,
    ) -> Result<(), String> {
        self.wait_until(
            |state| {
                state
                    .toplevel_configures
                    .get(&label)
                    .is_some_and(|list| list.len() >= count)
            },
            timeout,
            &format!("toplevel {label} configure {count}"),
        )
    }

    pub fn popup_configures(&self, label: usize) -> Vec<(i32, i32, i32, i32)> {
        self.state
            .popup_configures
            .get(&label)
            .cloned()
            .unwrap_or_default()
    }

    pub fn wait_popup_configure(
        &mut self,
        label: usize,
        count: usize,
        timeout: Duration,
    ) -> Result<(), String> {
        self.wait_until(
            |state| {
                state
                    .popup_configures
                    .get(&label)
                    .is_some_and(|list| list.len() >= count)
            },
            timeout,
            &format!("popup {label} configure {count}"),
        )
    }

    pub fn popup_done_count(&self, label: usize) -> u32 {
        self.state.popup_done.get(&label).copied().unwrap_or(0)
    }

    pub fn wait_popup_done(
        &mut self,
        label: usize,
        count: u32,
        timeout: Duration,
    ) -> Result<(), String> {
        self.wait_until(
            |state| state.popup_done.get(&label).copied().unwrap_or(0) >= count,
            timeout,
            &format!("popup {label} popup_done {count}"),
        )
    }

    pub fn wait_repositioned(
        &mut self,
        label: usize,
        token: u32,
        timeout: Duration,
    ) -> Result<(), String> {
        self.wait_until(
            |state| {
                state
                    .repositioned
                    .get(&label)
                    .is_some_and(|tokens| tokens.contains(&token))
            },
            timeout,
            &format!("popup {label} repositioned {token}"),
        )
    }

    pub fn decoration_configures(&self, label: usize) -> Vec<u32> {
        self.state
            .decoration_configures
            .get(&label)
            .cloned()
            .unwrap_or_default()
    }

    pub fn wait_decoration_configure(
        &mut self,
        label: usize,
        count: usize,
        timeout: Duration,
    ) -> Result<(), String> {
        self.wait_until(
            |state| {
                state
                    .decoration_configures
                    .get(&label)
                    .is_some_and(|list| list.len() >= count)
            },
            timeout,
            &format!("decoration {label} configure {count}"),
        )
    }

    pub fn pointer_enters(&self) -> &[(u32, f64, f64)] {
        &self.state.pointer_enters
    }

    pub fn pointer_enter_serials(&self) -> &[u32] {
        &self.state.pointer_enter_serials
    }

    pub fn pointer_leaves(&self) -> &[u32] {
        &self.state.pointer_leaves
    }

    pub fn pointer_motions(&self) -> &[(f64, f64)] {
        &self.state.pointer_motions
    }

    pub fn pointer_buttons(&self) -> &[(u32, u32, bool)] {
        &self.state.pointer_buttons
    }

    pub fn keyboard_enters(&self) -> &[u32] {
        &self.state.keyboard_enters
    }

    pub fn keyboard_enter_serials(&self) -> &[u32] {
        &self.state.keyboard_enter_serials
    }

    pub fn keyboard_leaves(&self) -> &[u32] {
        &self.state.keyboard_leaves
    }

    pub fn keyboard_enter_keys(&self) -> &[(u32, Vec<u8>)] {
        &self.state.keyboard_enter_keys
    }

    pub fn keymaps(&self) -> &[KeymapRecord] {
        &self.state.keymaps
    }

    pub fn keyboard_keys(&self) -> &[(u32, u32, bool)] {
        &self.state.keyboard_keys
    }

    pub fn keyboard_modifiers(&self) -> &[(u32, u32)] {
        &self.state.keyboard_modifiers
    }

    pub fn keyboard_stream(&self) -> &[KeyboardStreamEvent] {
        &self.state.keyboard_stream
    }

    pub fn keyboard_repeat(&self) -> Option<(i32, i32)> {
        self.state.keyboard_repeat
    }

    pub fn released(&self) -> u64 {
        self.state.released
    }

    pub fn callbacks_done(&self) -> &[u64] {
        &self.state.callbacks_done
    }

    pub fn wait_released(&mut self, count: u64, timeout: Duration) -> Result<(), String> {
        self.wait_until(
            |state| state.released >= count,
            timeout,
            &format!("buffer release {count}"),
        )
    }

    pub fn wait_callback(&mut self, seq: u64, timeout: Duration) -> Result<(), String> {
        self.wait_until(
            |state| state.callbacks_done.contains(&seq),
            timeout,
            &format!("frame callback {seq}"),
        )
    }

    pub fn create_source_label(&mut self, label: usize) -> Result<(), String> {
        if self.sources.contains_key(&label) {
            return Err(format!("source label {label} already exists"));
        }
        let source = self.data_manager.create_data_source(&self.qh, label);
        self.sources.insert(label, source);
        self.flush()
    }

    pub fn source_offer_mime(&mut self, label: usize, mime_type: &str) -> Result<(), String> {
        let source = self
            .sources
            .get(&label)
            .cloned()
            .ok_or_else(|| format!("source {label} missing"))?;
        source.offer(mime_type.to_string());
        self.flush()
    }

    pub fn set_source_payload(&mut self, label: usize, mime_type: &str, bytes: &[u8]) {
        self.state
            .source_payloads
            .insert((0, label, mime_type.to_string()), bytes.to_vec());
    }

    pub fn destroy_source_label(&mut self, label: usize) -> Result<(), String> {
        let source = self
            .sources
            .remove(&label)
            .ok_or_else(|| format!("source {label} missing"))?;
        source.destroy();
        self.flush()
    }

    pub fn create_primary_source_label(&mut self, label: usize) -> Result<(), String> {
        if self.primary_sources.contains_key(&label) {
            return Err(format!("primary source label {label} already exists"));
        }
        let source = self.primary_manager.create_source(&self.qh, label);
        self.primary_sources.insert(label, source);
        self.flush()
    }

    pub fn primary_source_offer_mime(
        &mut self,
        label: usize,
        mime_type: &str,
    ) -> Result<(), String> {
        let source = self
            .primary_sources
            .get(&label)
            .cloned()
            .ok_or_else(|| format!("primary source {label} missing"))?;
        source.offer(mime_type.to_string());
        self.flush()
    }

    pub fn set_primary_source_payload(&mut self, label: usize, mime_type: &str, bytes: &[u8]) {
        self.state
            .source_payloads
            .insert((1, label, mime_type.to_string()), bytes.to_vec());
    }

    pub fn destroy_primary_source_label(&mut self, label: usize) -> Result<(), String> {
        let source = self
            .primary_sources
            .remove(&label)
            .ok_or_else(|| format!("primary source {label} missing"))?;
        source.destroy();
        self.flush()
    }

    pub fn set_selection_source(
        &mut self,
        source_label: Option<usize>,
        serial: u32,
    ) -> Result<(), String> {
        let device = self
            .data_device
            .clone()
            .ok_or_else(|| "data device missing".to_string())?;
        let source = match source_label {
            Some(label) => Some(
                self.sources
                    .get(&label)
                    .cloned()
                    .ok_or_else(|| format!("source {label} missing"))?,
            ),
            None => None,
        };
        device.set_selection(source.as_ref(), serial);
        self.flush()
    }

    pub fn set_primary_selection_source(
        &mut self,
        source_label: Option<usize>,
        serial: u32,
    ) -> Result<(), String> {
        let device = self
            .primary_device
            .clone()
            .ok_or_else(|| "primary device missing".to_string())?;
        let source = match source_label {
            Some(label) => Some(
                self.primary_sources
                    .get(&label)
                    .cloned()
                    .ok_or_else(|| format!("primary source {label} missing"))?,
            ),
            None => None,
        };
        device.set_selection(source.as_ref(), serial);
        self.flush()
    }

    pub fn create_extra_seat_data_device(&mut self) -> Result<(), String> {
        let seat = self
            .extra_seat
            .clone()
            .ok_or_else(|| "extra seat missing".to_string())?;
        let device = self.data_manager.get_data_device(&seat, &self.qh, ());
        self.extra_data_device = Some(device);
        self.flush()
    }

    pub fn set_selection_source_extra_seat(
        &mut self,
        source_label: Option<usize>,
        serial: u32,
    ) -> Result<(), String> {
        let device = self
            .extra_data_device
            .clone()
            .ok_or_else(|| "extra data device missing".to_string())?;
        let source = match source_label {
            Some(label) => Some(
                self.sources
                    .get(&label)
                    .cloned()
                    .ok_or_else(|| format!("source {label} missing"))?,
            ),
            None => None,
        };
        device.set_selection(source.as_ref(), serial);
        self.flush()
    }

    pub fn start_drag_from(
        &mut self,
        source_label: usize,
        origin_label: usize,
        serial: u32,
    ) -> Result<(), String> {
        let device = self
            .data_device
            .clone()
            .ok_or_else(|| "data device missing".to_string())?;
        let source = self
            .sources
            .get(&source_label)
            .cloned()
            .ok_or_else(|| format!("source {source_label} missing"))?;
        let origin = self
            .surfaces
            .get(&origin_label)
            .ok_or_else(|| format!("origin surface {origin_label} missing"))?
            .surface
            .clone();
        device.start_drag(Some(&source), &origin, None, serial);
        self.flush()
    }

    pub fn data_selection_events(&self) -> &[Option<u32>] {
        &self.state.data_selections
    }

    pub fn primary_selection_events(&self) -> &[Option<u32>] {
        &self.state.primary_selections
    }

    pub fn wait_selection_event(
        &mut self,
        count: usize,
        timeout: Duration,
        what: &str,
    ) -> Result<Option<u32>, String> {
        self.wait_until(|state| state.data_selections.len() >= count, timeout, what)?;
        Ok(self.state.data_selections.last().copied().flatten())
    }

    pub fn wait_primary_selection_event(
        &mut self,
        count: usize,
        timeout: Duration,
        what: &str,
    ) -> Result<Option<u32>, String> {
        self.wait_until(
            |state| state.primary_selections.len() >= count,
            timeout,
            what,
        )?;
        Ok(self.state.primary_selections.last().copied().flatten())
    }

    pub fn wait_data_offer(
        &mut self,
        min_events: usize,
        timeout: Duration,
        what: &str,
    ) -> Result<u32, String> {
        self.wait_until(
            |state| {
                state.data_selections.len() >= min_events
                    && state
                        .data_selections
                        .last()
                        .is_some_and(|event| event.is_some())
            },
            timeout,
            what,
        )?;
        Ok(self
            .state
            .data_selections
            .last()
            .copied()
            .flatten()
            .expect("non-null offer"))
    }

    pub fn wait_primary_offer(
        &mut self,
        min_events: usize,
        timeout: Duration,
        what: &str,
    ) -> Result<u32, String> {
        self.wait_until(
            |state| {
                state.primary_selections.len() >= min_events
                    && state
                        .primary_selections
                        .last()
                        .is_some_and(|event| event.is_some())
            },
            timeout,
            what,
        )?;
        Ok(self
            .state
            .primary_selections
            .last()
            .copied()
            .flatten()
            .expect("non-null primary offer"))
    }

    pub fn offer_mimes(&self, offer_id: u32) -> Vec<String> {
        self.state
            .data_offers
            .get(&offer_id)
            .cloned()
            .unwrap_or_default()
    }

    pub fn destroy_offer(&mut self, offer_id: u32) {
        if let Some(offer) = self.state.data_offer_proxies.get(&offer_id).cloned() {
            offer.destroy();
            let _ = self.flush();
        }
    }

    pub fn destroy_primary_offer(&mut self, offer_id: u32) {
        if let Some(offer) = self.state.primary_offer_proxies.get(&offer_id).cloned() {
            offer.destroy();
            let _ = self.flush();
        }
    }

    pub fn primary_offer_mimes(&self, offer_id: u32) -> Vec<String> {
        self.state
            .primary_offers
            .get(&offer_id)
            .cloned()
            .unwrap_or_default()
    }

    pub fn begin_receive_offer(
        &mut self,
        offer_id: u32,
        mime_type: &str,
    ) -> Result<OwnedFd, String> {
        let offer = self
            .state
            .data_offer_proxies
            .get(&offer_id)
            .cloned()
            .ok_or_else(|| format!("offer {offer_id} proxy missing"))?;
        let (read_fd, write_fd) =
            rustix::pipe::pipe().map_err(|e| format!("selection pipe: {e}"))?;
        offer.receive(mime_type.to_string(), write_fd.as_fd());
        self.flush()?;
        drop(write_fd);
        Ok(read_fd)
    }

    pub fn begin_receive_primary_offer(
        &mut self,
        offer_id: u32,
        mime_type: &str,
    ) -> Result<OwnedFd, String> {
        let offer = self
            .state
            .primary_offer_proxies
            .get(&offer_id)
            .cloned()
            .ok_or_else(|| format!("primary offer {offer_id} proxy missing"))?;
        let (read_fd, write_fd) =
            rustix::pipe::pipe().map_err(|e| format!("primary selection pipe: {e}"))?;
        offer.receive(mime_type.to_string(), write_fd.as_fd());
        self.flush()?;
        drop(write_fd);
        Ok(read_fd)
    }

    /// Pump this client's events while waiting for selection data on `read_fd`.
    /// This also drives a same-client source's `send` handler.
    pub fn read_received(
        &mut self,
        read_fd: OwnedFd,
        timeout: Duration,
    ) -> Result<Vec<u8>, String> {
        let deadline = Instant::now() + timeout;
        loop {
            self.event_queue
                .dispatch_pending(&mut self.state)
                .map_err(|e| format!("dispatch: {e:?}"))?;
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err("timeout waiting for selection data".to_string());
            }
            let ts = Timespec {
                tv_sec: 0,
                tv_nsec: remaining.as_nanos().min(5_000_000) as i64,
            };
            let mut pfds = [PollFd::from_borrowed_fd(
                read_fd.as_fd(),
                PollFlags::IN | PollFlags::HUP,
            )];
            let ready = poll(&mut pfds, Some(&ts)).map_err(|e| format!("poll pipe: {e}"))?;
            if ready > 0 {
                let mut file = File::from(read_fd);
                let mut out = Vec::new();
                file.read_to_end(&mut out)
                    .map_err(|e| format!("read selection data: {e}"))?;
                return Ok(out);
            }
            let now = Instant::now();
            if now >= deadline {
                return Err("timeout waiting for selection data".to_string());
            }
            let ms = deadline
                .saturating_duration_since(now)
                .as_millis()
                .clamp(1, 5) as i64;
            let ts = Timespec {
                tv_sec: 0,
                tv_nsec: ms * 1_000_000,
            };
            if let Some(guard) = self.event_queue.prepare_read() {
                let fd = guard.connection_fd();
                let mut wfds = [PollFd::from_borrowed_fd(fd, PollFlags::IN)];
                if matches!(poll(&mut wfds, Some(&ts)), Ok(n) if n > 0) {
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
    }

    pub fn receive_offer(
        &mut self,
        offer_id: u32,
        mime_type: &str,
        timeout: Duration,
    ) -> Result<Vec<u8>, String> {
        let read_fd = self.begin_receive_offer(offer_id, mime_type)?;
        self.read_received(read_fd, timeout)
    }

    pub fn receive_primary_offer(
        &mut self,
        offer_id: u32,
        mime_type: &str,
        timeout: Duration,
    ) -> Result<Vec<u8>, String> {
        let read_fd = self.begin_receive_primary_offer(offer_id, mime_type)?;
        self.read_received(read_fd, timeout)
    }

    pub fn source_targets(&self, label: usize) -> &[Option<String>] {
        self.state
            .source_targets
            .get(&label)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    pub fn source_sends(&self, label: usize) -> &[String] {
        self.state
            .source_sends
            .get(&label)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    pub fn source_cancelled_count(&self, label: usize) -> u32 {
        self.state
            .source_cancelled
            .get(&label)
            .copied()
            .unwrap_or(0)
    }

    pub fn primary_source_sends(&self, label: usize) -> &[String] {
        self.state
            .primary_source_sends
            .get(&label)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    pub fn primary_source_cancelled_count(&self, label: usize) -> u32 {
        self.state
            .primary_source_cancelled
            .get(&label)
            .copied()
            .unwrap_or(0)
    }

    pub fn wait_source_cancelled(
        &mut self,
        label: usize,
        count: u32,
        timeout: Duration,
        what: &str,
    ) -> Result<(), String> {
        self.wait_until(
            |state| state.source_cancelled.get(&label).copied().unwrap_or(0) >= count,
            timeout,
            what,
        )
    }

    pub fn wait_primary_source_cancelled(
        &mut self,
        label: usize,
        count: u32,
        timeout: Duration,
        what: &str,
    ) -> Result<(), String> {
        self.wait_until(
            |state| {
                state
                    .primary_source_cancelled
                    .get(&label)
                    .copied()
                    .unwrap_or(0)
                    >= count
            },
            timeout,
            what,
        )
    }

    pub fn wait_source_send(
        &mut self,
        label: usize,
        count: usize,
        timeout: Duration,
        what: &str,
    ) -> Result<(), String> {
        self.wait_until(
            |state| {
                state
                    .source_sends
                    .get(&label)
                    .is_some_and(|sends| sends.len() >= count)
            },
            timeout,
            what,
        )
    }

    pub fn wait_source_target(
        &mut self,
        label: usize,
        count: usize,
        timeout: Duration,
        what: &str,
    ) -> Result<(), String> {
        self.wait_until(
            |state| {
                state
                    .source_targets
                    .get(&label)
                    .is_some_and(|targets| targets.len() >= count)
            },
            timeout,
            what,
        )
    }

    pub fn wait_primary_source_send(
        &mut self,
        label: usize,
        count: usize,
        timeout: Duration,
        what: &str,
    ) -> Result<(), String> {
        self.wait_until(
            |state| {
                state
                    .primary_source_sends
                    .get(&label)
                    .is_some_and(|sends| sends.len() >= count)
            },
            timeout,
            what,
        )
    }
}
