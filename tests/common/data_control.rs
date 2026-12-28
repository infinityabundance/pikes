//! Real Wayland data-control client fixture (`wlr-data-control` and
//! `ext-data-control`) for authorization, same-ownership and offer semantics.

#![allow(dead_code)]

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::{AsFd, OwnedFd};
use std::path::Path;
use std::time::{Duration, Instant};

use rustix::event::{poll, PollFd, PollFlags, Timespec};
use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::{wl_data_device_manager, wl_registry, wl_seat};
use wayland_client::{
    delegate_noop, event_created_child, Connection, Dispatch, EventQueue, Proxy, QueueHandle,
};
use wayland_protocols::ext::data_control::v1::client::{
    ext_data_control_device_v1, ext_data_control_manager_v1, ext_data_control_offer_v1,
    ext_data_control_source_v1,
};
use wayland_protocols_wlr::data_control::v1::client::{
    zwlr_data_control_device_v1, zwlr_data_control_manager_v1, zwlr_data_control_offer_v1,
    zwlr_data_control_source_v1,
};

#[derive(Clone)]
pub(crate) enum OfferProxy {
    Wlr(zwlr_data_control_offer_v1::ZwlrDataControlOfferV1),
    Ext(ext_data_control_offer_v1::ExtDataControlOfferV1),
}

#[derive(Default)]
pub struct ControlState {
    pub selections: Vec<Option<u32>>,
    pub primary_selections: Vec<Option<u32>>,
    pub offers: BTreeMap<u32, Vec<String>>,
    pub offer_proxies: BTreeMap<u32, OfferProxy>,
    pub source_sends: BTreeMap<(u8, usize), Vec<String>>,
    pub source_cancelled: BTreeMap<(u8, usize), u32>,
    pub payloads: BTreeMap<(u8, usize, String), Vec<u8>>,
    pub finished: u32,
}

fn deliver_payload(state: &mut ControlState, kind: u8, label: usize, mime: &str, fd: OwnedFd) {
    let payload = state
        .payloads
        .get(&(kind, label, mime.to_string()))
        .cloned()
        .unwrap_or_default();
    let mut file = File::from(fd);
    let _ = file.write_all(&payload);
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for ControlState {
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

impl Dispatch<wl_seat::WlSeat, ()> for ControlState {
    fn event(
        _state: &mut Self,
        _proxy: &wl_seat::WlSeat,
        _event: wl_seat::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<zwlr_data_control_device_v1::ZwlrDataControlDeviceV1, ()> for ControlState {
    fn event(
        state: &mut Self,
        _proxy: &zwlr_data_control_device_v1::ZwlrDataControlDeviceV1,
        event: zwlr_data_control_device_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        match event {
            zwlr_data_control_device_v1::Event::DataOffer { id } => {
                state.offers.entry(id.id().protocol_id()).or_default();
                state
                    .offer_proxies
                    .insert(id.id().protocol_id(), OfferProxy::Wlr(id));
            }
            zwlr_data_control_device_v1::Event::Selection { id } => {
                state
                    .selections
                    .push(id.map(|offer| offer.id().protocol_id()));
            }
            zwlr_data_control_device_v1::Event::PrimarySelection { id } => {
                state
                    .primary_selections
                    .push(id.map(|offer| offer.id().protocol_id()));
            }
            zwlr_data_control_device_v1::Event::Finished => state.finished += 1,
            _ => {}
        }
    }

    event_created_child!(ControlState, zwlr_data_control_device_v1::ZwlrDataControlDeviceV1, [
        zwlr_data_control_device_v1::EVT_DATA_OFFER_OPCODE => (
            zwlr_data_control_offer_v1::ZwlrDataControlOfferV1,
            ()
        ),
    ]);
}

impl Dispatch<ext_data_control_device_v1::ExtDataControlDeviceV1, ()> for ControlState {
    fn event(
        state: &mut Self,
        _proxy: &ext_data_control_device_v1::ExtDataControlDeviceV1,
        event: ext_data_control_device_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        match event {
            ext_data_control_device_v1::Event::DataOffer { id } => {
                state.offers.entry(id.id().protocol_id()).or_default();
                state
                    .offer_proxies
                    .insert(id.id().protocol_id(), OfferProxy::Ext(id));
            }
            ext_data_control_device_v1::Event::Selection { id } => {
                state
                    .selections
                    .push(id.map(|offer| offer.id().protocol_id()));
            }
            ext_data_control_device_v1::Event::PrimarySelection { id } => {
                state
                    .primary_selections
                    .push(id.map(|offer| offer.id().protocol_id()));
            }
            ext_data_control_device_v1::Event::Finished => state.finished += 1,
            _ => {}
        }
    }

    event_created_child!(ControlState, ext_data_control_device_v1::ExtDataControlDeviceV1, [
        ext_data_control_device_v1::EVT_DATA_OFFER_OPCODE => (
            ext_data_control_offer_v1::ExtDataControlOfferV1,
            ()
        ),
    ]);
}

impl Dispatch<zwlr_data_control_offer_v1::ZwlrDataControlOfferV1, ()> for ControlState {
    fn event(
        state: &mut Self,
        proxy: &zwlr_data_control_offer_v1::ZwlrDataControlOfferV1,
        event: zwlr_data_control_offer_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        if let zwlr_data_control_offer_v1::Event::Offer { mime_type } = event {
            state
                .offers
                .entry(proxy.id().protocol_id())
                .or_default()
                .push(mime_type);
        }
    }
}

impl Dispatch<ext_data_control_offer_v1::ExtDataControlOfferV1, ()> for ControlState {
    fn event(
        state: &mut Self,
        proxy: &ext_data_control_offer_v1::ExtDataControlOfferV1,
        event: ext_data_control_offer_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        if let ext_data_control_offer_v1::Event::Offer { mime_type } = event {
            state
                .offers
                .entry(proxy.id().protocol_id())
                .or_default()
                .push(mime_type);
        }
    }
}

impl Dispatch<zwlr_data_control_source_v1::ZwlrDataControlSourceV1, (u8, usize)> for ControlState {
    fn event(
        state: &mut Self,
        _proxy: &zwlr_data_control_source_v1::ZwlrDataControlSourceV1,
        event: zwlr_data_control_source_v1::Event,
        data: &(u8, usize),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        match event {
            zwlr_data_control_source_v1::Event::Send { mime_type, fd } => {
                state
                    .source_sends
                    .entry(*data)
                    .or_default()
                    .push(mime_type.clone());
                deliver_payload(state, data.0, data.1, &mime_type, fd);
            }
            zwlr_data_control_source_v1::Event::Cancelled => {
                *state.source_cancelled.entry(*data).or_default() += 1;
            }
            _ => {}
        }
    }
}

impl Dispatch<ext_data_control_source_v1::ExtDataControlSourceV1, (u8, usize)> for ControlState {
    fn event(
        state: &mut Self,
        _proxy: &ext_data_control_source_v1::ExtDataControlSourceV1,
        event: ext_data_control_source_v1::Event,
        data: &(u8, usize),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        match event {
            ext_data_control_source_v1::Event::Send { mime_type, fd } => {
                state
                    .source_sends
                    .entry(*data)
                    .or_default()
                    .push(mime_type.clone());
                deliver_payload(state, data.0, data.1, &mime_type, fd);
            }
            ext_data_control_source_v1::Event::Cancelled => {
                *state.source_cancelled.entry(*data).or_default() += 1;
            }
            _ => {}
        }
    }
}

delegate_noop!(ControlState: ignore zwlr_data_control_manager_v1::ZwlrDataControlManagerV1);
delegate_noop!(ControlState: ignore ext_data_control_manager_v1::ExtDataControlManagerV1);
delegate_noop!(ControlState: ignore wl_data_device_manager::WlDataDeviceManager);

pub struct ControlClient {
    conn: Connection,
    event_queue: EventQueue<ControlState>,
    state: ControlState,
    qh: QueueHandle<ControlState>,
    registry: wl_registry::WlRegistry,
    wlr_manager: Option<zwlr_data_control_manager_v1::ZwlrDataControlManagerV1>,
    ext_manager: Option<ext_data_control_manager_v1::ExtDataControlManagerV1>,
    wlr_device: Option<zwlr_data_control_device_v1::ZwlrDataControlDeviceV1>,
    ext_device: Option<ext_data_control_device_v1::ExtDataControlDeviceV1>,
    wlr_sources: BTreeMap<usize, zwlr_data_control_source_v1::ZwlrDataControlSourceV1>,
    ext_sources: BTreeMap<usize, ext_data_control_source_v1::ExtDataControlSourceV1>,
    globals: Vec<String>,
    global_names: BTreeMap<String, u32>,
}

impl ControlClient {
    pub fn connect(socket_path: &Path) -> Result<Self, String> {
        let stream = std::os::unix::net::UnixStream::connect(socket_path)
            .map_err(|e| format!("connect: {e}"))?;
        let conn = Connection::from_socket(stream).map_err(|e| format!("from_socket: {e:?}"))?;
        let (globals, event_queue) =
            registry_queue_init::<ControlState>(&conn).map_err(|e| format!("globals: {e:?}"))?;
        let global_entries = globals.contents().clone_list();
        let global_list: Vec<String> = global_entries
            .iter()
            .map(|global| global.interface.clone())
            .collect();
        let global_names: BTreeMap<String, u32> = global_entries
            .into_iter()
            .map(|global| (global.interface, global.name))
            .collect();
        let registry = globals.registry().clone();
        let qh = event_queue.handle();
        let seat: wl_seat::WlSeat = globals
            .bind(&qh, 5..=5, ())
            .map_err(|e| format!("bind seat: {e:?}"))?;
        let wlr_manager = globals
            .bind::<zwlr_data_control_manager_v1::ZwlrDataControlManagerV1, _, _>(&qh, 1..=2, ())
            .ok();
        let ext_manager = globals
            .bind::<ext_data_control_manager_v1::ExtDataControlManagerV1, _, _>(&qh, 1..=1, ())
            .ok();
        let wlr_device = wlr_manager
            .as_ref()
            .map(|manager| manager.get_data_device(&seat, &qh, ()));
        let ext_device = ext_manager
            .as_ref()
            .map(|manager| manager.get_data_device(&seat, &qh, ()));
        conn.flush().map_err(|e| format!("flush init: {e:?}"))?;
        Ok(Self {
            conn,
            event_queue,
            state: ControlState::default(),
            qh,
            registry,
            wlr_manager,
            ext_manager,
            wlr_device,
            ext_device,
            wlr_sources: BTreeMap::new(),
            ext_sources: BTreeMap::new(),
            globals: global_list,
            global_names,
        })
    }

    pub fn has_wlr(&self) -> bool {
        self.wlr_manager.is_some()
    }

    pub fn has_ext(&self) -> bool {
        self.ext_manager.is_some()
    }

    pub fn global_list(&self) -> &[String] {
        &self.globals
    }

    pub fn global_name(&self, interface: &str) -> Option<u32> {
        self.global_names.get(interface).copied()
    }

    /// Send a raw `wl_registry.bind` for a specific global name (bypassing the
    /// client-side advertised-globals lookup) to probe server visibility.
    pub fn direct_bind_wlr(&self, name: u32) {
        let _manager = self
            .registry
            .bind::<zwlr_data_control_manager_v1::ZwlrDataControlManagerV1, (), ControlState>(
                name,
                2,
                &self.qh,
                (),
            );
    }

    pub fn offer_ids(&self) -> Vec<u32> {
        self.state.offer_proxies.keys().copied().collect()
    }

    pub fn destroy_all_offers(&mut self) {
        for id in self.offer_ids() {
            self.destroy_offer(id);
        }
    }

    pub fn protocol_error(&self) -> Option<(u32, String)> {
        self.conn.protocol_error().map(|e| (e.code, e.message))
    }

    pub fn flush(&self) -> Result<(), String> {
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    pub fn pump(&mut self, timeout: Duration) -> Result<(), String> {
        let deadline = Instant::now() + timeout;
        loop {
            self.event_queue
                .dispatch_pending(&mut self.state)
                .map_err(|e| format!("dispatch: {e:?}"))?;
            self.conn.flush().map_err(|e| format!("flush: {e:?}"))?;
            if self.conn.protocol_error().is_some() || Instant::now() >= deadline {
                return Ok(());
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            let ts = Timespec {
                tv_sec: 0,
                tv_nsec: remaining.as_nanos().min(5_000_000) as i64,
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

    pub fn wait_until<F: FnMut(&ControlState) -> bool>(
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
            if pred(&self.state) {
                return Ok(());
            }
            if Instant::now() >= deadline {
                return Err(format!("timeout waiting for {what}"));
            }
            self.pump(Duration::from_millis(5))?;
        }
    }

    fn make_wlr_source(&mut self, label: usize) -> Result<(), String> {
        let manager = self
            .wlr_manager
            .clone()
            .ok_or_else(|| "wlr data-control manager missing".to_string())?;
        let source = manager.create_data_source(&self.qh, (0u8, label));
        self.wlr_sources.insert(label, source);
        Ok(())
    }

    fn make_ext_source(&mut self, label: usize) -> Result<(), String> {
        let manager = self
            .ext_manager
            .clone()
            .ok_or_else(|| "ext data-control manager missing".to_string())?;
        let source = manager.create_data_source(&self.qh, (1u8, label));
        self.ext_sources.insert(label, source);
        Ok(())
    }

    pub fn create_source(&mut self, ext: bool, label: usize) -> Result<(), String> {
        if ext {
            self.make_ext_source(label)
        } else {
            self.make_wlr_source(label)
        }
    }

    pub fn source_offer(&mut self, ext: bool, label: usize, mime: &str) -> Result<(), String> {
        if ext {
            let source = self
                .ext_sources
                .get(&label)
                .ok_or_else(|| format!("ext source {label} missing"))?;
            source.offer(mime.to_string());
        } else {
            let source = self
                .wlr_sources
                .get(&label)
                .ok_or_else(|| format!("wlr source {label} missing"))?;
            source.offer(mime.to_string());
        }
        self.flush()
    }

    pub fn set_payload(&mut self, ext: bool, label: usize, mime: &str, bytes: &[u8]) {
        let kind = if ext { 1 } else { 0 };
        self.state
            .payloads
            .insert((kind, label, mime.to_string()), bytes.to_vec());
    }

    pub fn set_selection(&mut self, ext: bool, label: Option<usize>) -> Result<(), String> {
        if ext {
            let device = self
                .ext_device
                .clone()
                .ok_or_else(|| "ext data device missing".to_string())?;
            let source = label.and_then(|label| self.ext_sources.get(&label).cloned());
            device.set_selection(source.as_ref());
        } else {
            let device = self
                .wlr_device
                .clone()
                .ok_or_else(|| "wlr data device missing".to_string())?;
            let source = label.and_then(|label| self.wlr_sources.get(&label).cloned());
            device.set_selection(source.as_ref());
        }
        self.flush()
    }

    pub fn set_primary_selection(&mut self, ext: bool, label: Option<usize>) -> Result<(), String> {
        if ext {
            let device = self
                .ext_device
                .clone()
                .ok_or_else(|| "ext data device missing".to_string())?;
            let source = label.and_then(|label| self.ext_sources.get(&label).cloned());
            device.set_primary_selection(source.as_ref());
        } else {
            let device = self
                .wlr_device
                .clone()
                .ok_or_else(|| "wlr data device missing".to_string())?;
            let source = label.and_then(|label| self.wlr_sources.get(&label).cloned());
            device.set_primary_selection(source.as_ref());
        }
        self.flush()
    }

    pub fn destroy_source(&mut self, ext: bool, label: usize) {
        if ext {
            if let Some(source) = self.ext_sources.remove(&label) {
                source.destroy();
            }
        } else if let Some(source) = self.wlr_sources.remove(&label) {
            source.destroy();
        }
    }

    pub fn destroy_offer(&mut self, offer_id: u32) {
        if let Some(proxy) = self.state.offer_proxies.get(&offer_id).cloned() {
            match proxy {
                OfferProxy::Wlr(offer) => offer.destroy(),
                OfferProxy::Ext(offer) => offer.destroy(),
            }
        }
    }

    pub fn selection_events(&self) -> &[Option<u32>] {
        &self.state.selections
    }

    pub fn primary_selection_events(&self) -> &[Option<u32>] {
        &self.state.primary_selections
    }

    pub fn offer_mimes(&self, offer_id: u32) -> Vec<String> {
        self.state
            .offers
            .get(&offer_id)
            .cloned()
            .unwrap_or_default()
    }

    pub fn source_sends(&self, ext: bool, label: usize) -> &[String] {
        let kind = if ext { 1 } else { 0 };
        self.state
            .source_sends
            .get(&(kind, label))
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    pub fn source_cancelled_count(&self, ext: bool, label: usize) -> u32 {
        let kind = if ext { 1 } else { 0 };
        self.state
            .source_cancelled
            .get(&(kind, label))
            .copied()
            .unwrap_or(0)
    }

    pub fn begin_receive_offer(&mut self, offer_id: u32, mime: &str) -> Result<OwnedFd, String> {
        let proxy = self
            .state
            .offer_proxies
            .get(&offer_id)
            .cloned()
            .ok_or_else(|| format!("offer {offer_id} missing"))?;
        let (read_fd, write_fd) = rustix::pipe::pipe().map_err(|e| format!("pipe: {e}"))?;
        match proxy {
            OfferProxy::Wlr(offer) => offer.receive(mime.to_string(), write_fd.as_fd()),
            OfferProxy::Ext(offer) => offer.receive(mime.to_string(), write_fd.as_fd()),
        }
        self.flush()?;
        drop(write_fd);
        Ok(read_fd)
    }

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
                return Err("timeout waiting for data-control selection data".to_string());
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
            let Some(guard) = self.event_queue.prepare_read() else {
                continue;
            };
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

    pub fn receive_offer(
        &mut self,
        offer_id: u32,
        mime: &str,
        timeout: Duration,
    ) -> Result<Vec<u8>, String> {
        let read_fd = self.begin_receive_offer(offer_id, mime)?;
        self.read_received(read_fd, timeout)
    }
}
