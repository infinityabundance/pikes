//! Lean authority-owned clipboard and primary selection mediation.
//!
//! Pikes mediates selection ownership and forwards payload file descriptors
//! between source and receiving clients. Payload bytes are never read into or
//! stored by the authority, and selection state is authority-owned only (it
//! survives presentation-worker replacement and never persists across
//! authority sessions). There is no clipboard history, synchronisation, drag
//! and drop or content logging. See `docs/contracts.md` §40.

use std::collections::{HashMap, HashSet};
use std::os::fd::{AsFd, OwnedFd};

use smithay::reexports::wayland_server::backend::ObjectId;
use smithay::reexports::wayland_server::protocol::{
    wl_data_device, wl_data_device_manager, wl_data_offer, wl_data_source, wl_seat,
};
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource,
};
use wayland_protocols::wp::primary_selection::zv1::server::zwp_primary_selection_device_manager_v1::{
    self, ZwpPrimarySelectionDeviceManagerV1,
};
use wayland_protocols::wp::primary_selection::zv1::server::zwp_primary_selection_device_v1::{
    self, ZwpPrimarySelectionDeviceV1,
};
use wayland_protocols::wp::primary_selection::zv1::server::zwp_primary_selection_offer_v1::{
    self, ZwpPrimarySelectionOfferV1,
};
use wayland_protocols::wp::primary_selection::zv1::server::zwp_primary_selection_source_v1::{
    self, ZwpPrimarySelectionSourceV1,
};

use super::{ConnectionId, PikesClientData, SessionLockPhase, SessionState};

/// Advertised `wl_data_device_manager` version. Version 3 covers the data
/// source/device/offer subset implemented here (`set_actions` and v3 offer
/// requests are accepted without DnD); selection transfer is not a manager.
pub(crate) const DATA_DEVICE_MANAGER_VERSION: u32 = 3;
/// Advertised `zwp_primary_selection_device_manager_v1` version.
pub(crate) const PRIMARY_SELECTION_VERSION: u32 = 1;

/// Bounds on untrusted protocol state. Excess objects are still created as
/// protocol objects (so clients are not terminated) but are not tracked.
pub(crate) const MAX_SELECTION_SOURCES: usize = 64;
pub(crate) const MAX_SELECTION_SOURCES_PER_CONNECTION: usize = 16;
pub(crate) const MAX_SELECTION_DEVICES: usize = 64;
pub(crate) const MAX_SELECTION_DEVICES_PER_CONNECTION: usize = 8;
pub(crate) const MAX_SELECTION_MIME_TYPES: usize = 64;
pub(crate) const MAX_SELECTION_MIME_BYTES: usize = 256;
pub(crate) const MAX_SELECTION_MIME_TOTAL_BYTES: usize = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum SelectionKind {
    Clipboard,
    Primary,
}

pub(crate) enum SourceHandle {
    Data(wl_data_source::WlDataSource),
    Primary(ZwpPrimarySelectionSourceV1),
}

impl SourceHandle {
    fn is_alive(&self) -> bool {
        match self {
            Self::Data(source) => source.is_alive(),
            Self::Primary(source) => source.is_alive(),
        }
    }

    fn cancel(&self) {
        match self {
            Self::Data(source) => source.cancelled(),
            Self::Primary(source) => source.cancelled(),
        }
    }

    fn send(&self, mime_type: String, fd: OwnedFd) {
        match self {
            Self::Data(source) => source.send(mime_type, fd.as_fd()),
            Self::Primary(source) => source.send(mime_type, fd.as_fd()),
        }
    }
}

pub(crate) struct SelectionSource {
    kind: SelectionKind,
    handle: SourceHandle,
    connection: ConnectionId,
    mime_types: Vec<String>,
    mime_bytes: usize,
}

#[derive(Clone)]
struct Owner {
    source: ObjectId,
    generation: u64,
}

#[derive(Clone)]
struct Delivered {
    source: ObjectId,
    generation: u64,
}

struct DataDeviceRecord {
    id: ObjectId,
    connection: ConnectionId,
    seat_id: ObjectId,
    device: wl_data_device::WlDataDevice,
    delivered: Option<Delivered>,
}

struct PrimaryDeviceRecord {
    id: ObjectId,
    connection: ConnectionId,
    seat_id: ObjectId,
    device: ZwpPrimarySelectionDeviceV1,
    delivered: Option<Delivered>,
}

struct OfferRecord {
    kind: SelectionKind,
    source: ObjectId,
    device: ObjectId,
    connection: ConnectionId,
}

#[derive(Default)]
pub(crate) struct SelectionState {
    sources: HashMap<ObjectId, SelectionSource>,
    owners: HashMap<SelectionKind, Owner>,
    data_devices: Vec<DataDeviceRecord>,
    primary_devices: Vec<PrimaryDeviceRecord>,
    offers: HashMap<ObjectId, OfferRecord>,
    generation: u64,
}

pub struct DataDeviceManagerData {
    connection: ConnectionId,
}

pub struct DataDeviceData {
    connection: ConnectionId,
    seat: wl_seat::WlSeat,
}

pub struct DataSourceData;

pub struct PrimaryManagerData {
    connection: ConnectionId,
}

pub struct PrimaryDeviceData {
    connection: ConnectionId,
    seat: wl_seat::WlSeat,
}

pub struct PrimarySourceData;

pub struct OfferData;

impl std::fmt::Debug for DataDeviceManagerData {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("DataDeviceManagerData")
    }
}

impl std::fmt::Debug for DataDeviceData {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("DataDeviceData")
    }
}

impl std::fmt::Debug for DataSourceData {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("DataSourceData")
    }
}

impl std::fmt::Debug for PrimaryManagerData {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PrimaryManagerData")
    }
}

impl std::fmt::Debug for PrimaryDeviceData {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PrimaryDeviceData")
    }
}

impl std::fmt::Debug for PrimarySourceData {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PrimarySourceData")
    }
}

impl std::fmt::Debug for OfferData {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("OfferData")
    }
}

fn client_connection(client: &Client) -> ConnectionId {
    client
        .get_data::<PikesClientData>()
        .map(|data| data.connection)
        .unwrap_or(ConnectionId(0))
}

fn valid_mime_type(mime_type: &str) -> bool {
    !mime_type.is_empty()
        && mime_type.len() <= MAX_SELECTION_MIME_BYTES
        && mime_type.bytes().all(|byte| (0x20..=0x7e).contains(&byte))
}

fn valid_actions(mask: u32) -> bool {
    mask & !0b111 == 0
}

impl SelectionState {
    fn remove_offers_for_device(&mut self, device: &ObjectId) {
        self.offers.retain(|_, offer| &offer.device != device);
    }

    fn next_generation(&mut self) -> u64 {
        self.generation = self.generation.wrapping_add(1).max(1);
        self.generation
    }
}

impl SessionState {
    fn selection_unlocked(&self) -> bool {
        self.lock_phase == SessionLockPhase::Unlocked && !self.input.lock_active()
    }

    fn selection_seat_token(&self, connection: ConnectionId, seat_id: &ObjectId) -> Option<u32> {
        self.seat_bindings
            .iter()
            .find(|(id, owner, _)| id == seat_id && *owner == connection)
            .map(|(_, _, token)| *token)
    }

    fn selection_desired(
        &self,
        kind: SelectionKind,
        connection: ConnectionId,
        seat_token: Option<u32>,
    ) -> Option<(ObjectId, u64, Vec<String>)> {
        if !self.selection_unlocked() {
            return None;
        }
        let seat_token = seat_token?;
        if self.input.keyboard_focus()?.connection != connection {
            return None;
        }
        let _ = seat_token;
        let owner = self.selection.owners.get(&kind)?;
        let source = self.selection.sources.get(&owner.source)?;
        if source.kind != kind || !source.handle.is_alive() {
            return None;
        }
        Some((
            owner.source.clone(),
            owner.generation,
            source.mime_types.clone(),
        ))
    }

    /// Send selection/offer events to every tracked data device according to
    /// current keyboard focus, lock state and owner. Focus-less devices get a
    /// NULL selection; previously focused devices are cleared on focus loss.
    pub(super) fn refresh_selection_offers(&mut self) {
        let data_count = self.selection.data_devices.len();
        for index in 0..data_count {
            let (device_id, connection, seat_id, device, version) = {
                let record = &self.selection.data_devices[index];
                (
                    record.id.clone(),
                    record.connection,
                    record.seat_id.clone(),
                    record.device.clone(),
                    record.device.version(),
                )
            };
            if !device.is_alive() {
                continue;
            }
            let token = self.selection_seat_token(connection, &seat_id);
            let desired = self.selection_desired(SelectionKind::Clipboard, connection, token);
            let delivered = self.selection.data_devices[index]
                .delivered
                .as_ref()
                .map(|entry| (entry.source.clone(), entry.generation));
            match (desired, delivered) {
                (None, None) => {}
                (None, Some(_)) => {
                    device.selection(None);
                    self.selection.data_devices[index].delivered = None;
                    self.selection.remove_offers_for_device(&device_id);
                }
                (Some((source, generation, _)), Some((old_source, old_generation)))
                    if source == old_source && generation == old_generation => {}
                (Some((source, generation, mime_types)), _) => {
                    let Some(client) = device.client() else {
                        continue;
                    };
                    let Ok(offer) = client
                        .create_resource::<wl_data_offer::WlDataOffer, OfferData, SessionState>(
                            &self.display_handle,
                            version,
                            OfferData,
                        )
                    else {
                        continue;
                    };
                    device.data_offer(&offer);
                    for mime_type in &mime_types {
                        offer.offer(mime_type.clone());
                    }
                    device.selection(Some(&offer));
                    self.selection.remove_offers_for_device(&device_id);
                    self.selection.offers.insert(
                        offer.id(),
                        OfferRecord {
                            kind: SelectionKind::Clipboard,
                            source: source.clone(),
                            device: device_id.clone(),
                            connection,
                        },
                    );
                    self.selection.data_devices[index].delivered =
                        Some(Delivered { source, generation });
                }
            }
        }
        let primary_count = self.selection.primary_devices.len();
        for index in 0..primary_count {
            let (device_id, connection, seat_id, device) = {
                let record = &self.selection.primary_devices[index];
                (
                    record.id.clone(),
                    record.connection,
                    record.seat_id.clone(),
                    record.device.clone(),
                )
            };
            if !device.is_alive() {
                continue;
            }
            let token = self.selection_seat_token(connection, &seat_id);
            let desired = self.selection_desired(SelectionKind::Primary, connection, token);
            let delivered = self.selection.primary_devices[index]
                .delivered
                .as_ref()
                .map(|entry| (entry.source.clone(), entry.generation));
            match (desired, delivered) {
                (None, None) => {}
                (None, Some(_)) => {
                    device.selection(None);
                    self.selection.primary_devices[index].delivered = None;
                    self.selection.remove_offers_for_device(&device_id);
                }
                (Some((source, generation, _)), Some((old_source, old_generation)))
                    if source == old_source && generation == old_generation => {}
                (Some((source, generation, mime_types)), _) => {
                    let Some(client) = device.client() else {
                        continue;
                    };
                    let Ok(offer) = client
                        .create_resource::<ZwpPrimarySelectionOfferV1, OfferData, SessionState>(
                            &self.display_handle,
                            PRIMARY_SELECTION_VERSION,
                            OfferData,
                        )
                    else {
                        continue;
                    };
                    device.data_offer(&offer);
                    for mime_type in &mime_types {
                        offer.offer(mime_type.clone());
                    }
                    device.selection(Some(&offer));
                    self.selection.remove_offers_for_device(&device_id);
                    self.selection.offers.insert(
                        offer.id(),
                        OfferRecord {
                            kind: SelectionKind::Primary,
                            source: source.clone(),
                            device: device_id.clone(),
                            connection,
                        },
                    );
                    self.selection.primary_devices[index].delivered =
                        Some(Delivered { source, generation });
                }
            }
        }
    }

    fn selection_remove_source(&mut self, source_id: &ObjectId, cancel: bool, refresh: bool) {
        let Some(source) = self.selection.sources.remove(source_id) else {
            return;
        };
        if cancel && source.handle.is_alive() {
            source.handle.cancel();
        }
        self.selection
            .owners
            .retain(|_, owner| &owner.source != source_id);
        self.selection
            .offers
            .retain(|_, offer| &offer.source != source_id);
        self.selection.next_generation();
        if refresh {
            self.refresh_selection_offers();
        }
    }

    /// Cancel and forget every active selection owner (lock engage/loss). The
    /// owning sources receive `cancelled` and are removed from tracking, so no
    /// pre-lock payload can be exposed after unlock without a fresh user
    /// action and source.
    pub(super) fn selection_cancel_for_lock(&mut self) {
        if self.selection.owners.is_empty() && self.selection.offers.is_empty() {
            return;
        }
        let owners: Vec<ObjectId> = self
            .selection
            .owners
            .values()
            .map(|owner| owner.source.clone())
            .collect();
        self.selection.owners.clear();
        self.selection.offers.clear();
        let unique: HashSet<ObjectId> = owners.into_iter().collect();
        for source_id in unique {
            if let Some(source) = self.selection.sources.remove(&source_id) {
                if source.handle.is_alive() {
                    source.handle.cancel();
                }
            }
        }
        self.selection.next_generation();
        self.refresh_selection_offers();
    }

    pub(super) fn forget_client_selection(&mut self, connection: ConnectionId) {
        let sources: Vec<ObjectId> = self
            .selection
            .sources
            .iter()
            .filter(|(_, source)| source.connection == connection)
            .map(|(id, _)| id.clone())
            .collect();
        let mut changed = false;
        for source_id in sources {
            if let Some(source) = self.selection.sources.remove(&source_id) {
                self.selection
                    .owners
                    .retain(|_, owner| owner.source != source_id);
                self.selection
                    .offers
                    .retain(|_, offer| offer.source != source_id);
                changed = true;
                drop(source);
            }
        }
        let before = self.selection.data_devices.len() + self.selection.primary_devices.len();
        self.selection
            .data_devices
            .retain(|record| record.connection != connection);
        self.selection
            .primary_devices
            .retain(|record| record.connection != connection);
        self.selection
            .offers
            .retain(|_, offer| offer.connection != connection);
        let after = self.selection.data_devices.len() + self.selection.primary_devices.len();
        if changed || before != after {
            self.selection.next_generation();
            self.refresh_selection_offers();
        }
    }

    fn selection_create_source(
        &mut self,
        kind: SelectionKind,
        source_id: ObjectId,
        handle: SourceHandle,
        connection: ConnectionId,
    ) {
        let total = self.selection.sources.len();
        let per_connection = self
            .selection
            .sources
            .values()
            .filter(|source| source.connection == connection)
            .count();
        if total >= MAX_SELECTION_SOURCES || per_connection >= MAX_SELECTION_SOURCES_PER_CONNECTION
        {
            return;
        }
        self.selection.sources.insert(
            source_id,
            SelectionSource {
                kind,
                handle,
                connection,
                mime_types: Vec::new(),
                mime_bytes: 0,
            },
        );
    }

    fn selection_source_offer(&mut self, source_id: &ObjectId, mime_type: &str) {
        if !valid_mime_type(mime_type) {
            return;
        }
        let Some(source) = self.selection.sources.get_mut(source_id) else {
            return;
        };
        if source.mime_types.len() >= MAX_SELECTION_MIME_TYPES
            || source.mime_bytes.saturating_add(mime_type.len()) > MAX_SELECTION_MIME_TOTAL_BYTES
            || source
                .mime_types
                .iter()
                .any(|existing| existing == mime_type)
        {
            return;
        }
        source.mime_bytes = source.mime_bytes.saturating_add(mime_type.len());
        source.mime_types.push(mime_type.to_string());
    }

    fn selection_set_owner(
        &mut self,
        kind: SelectionKind,
        device_id: &ObjectId,
        connection: ConnectionId,
        seat_id: &ObjectId,
        source_id: Option<ObjectId>,
        serial: u32,
    ) {
        if !self.selection_unlocked() {
            return;
        }
        let tracked = match kind {
            SelectionKind::Clipboard => self.selection.data_devices.iter().any(|record| {
                &record.id == device_id
                    && record.connection == connection
                    && &record.seat_id == seat_id
            }),
            SelectionKind::Primary => self.selection.primary_devices.iter().any(|record| {
                &record.id == device_id
                    && record.connection == connection
                    && &record.seat_id == seat_id
            }),
        };
        if !tracked {
            return;
        }
        let Some(seat_token) = self.selection_seat_token(connection, seat_id) else {
            return;
        };
        if let Some(source_id) = &source_id {
            let valid_source = self.selection.sources.get(source_id).is_some_and(|source| {
                source.kind == kind && source.connection == connection && source.handle.is_alive()
            });
            if !valid_source {
                return;
            }
        }
        let focus_connection = self.input.keyboard_focus().map(|focus| focus.connection);
        let allowed = |surface: crate::core::SurfaceKey| {
            surface.connection == connection && focus_connection == Some(connection)
        };
        if self
            .input
            .authorize_serial(serial, connection, seat_token, allowed)
            .is_err()
        {
            return;
        }
        let key = kind;
        let old_owner = self.selection.owners.get(&key).cloned();
        let same_source = old_owner
            .as_ref()
            .is_some_and(|owner| source_id.as_ref() == Some(&owner.source));
        if let Some(owner) = old_owner {
            if !same_source {
                self.selection_remove_source(&owner.source, true, false);
            }
        }
        let generation = self.selection.next_generation();
        match source_id {
            Some(source_id) => {
                self.selection.owners.insert(
                    key,
                    Owner {
                        source: source_id,
                        generation,
                    },
                );
            }
            None => {
                self.selection.owners.remove(&key);
            }
        }
        self.refresh_selection_offers();
    }

    fn selection_device_offer_target(&mut self, offer_id: &ObjectId, mime_type: Option<&str>) {
        let Some(offer) = self.selection.offers.get(offer_id) else {
            return;
        };
        if offer.kind != SelectionKind::Clipboard {
            return;
        }
        let source_id = offer.source.clone();
        let Some(source) = self.selection.sources.get(&source_id) else {
            return;
        };
        let SourceHandle::Data(handle) = &source.handle else {
            return;
        };
        if !handle.is_alive() {
            return;
        }
        match mime_type {
            Some(mime_type) => {
                if !valid_mime_type(mime_type)
                    || !source
                        .mime_types
                        .iter()
                        .any(|existing| existing == mime_type)
                {
                    return;
                }
                handle.target(Some(mime_type.to_string()));
            }
            None => handle.target(None),
        }
    }

    fn selection_offer_receive(&mut self, offer_id: &ObjectId, mime_type: &str, fd: OwnedFd) {
        if !valid_mime_type(mime_type) {
            drop(fd);
            return;
        }
        let Some(offer) = self.selection.offers.get(offer_id) else {
            drop(fd);
            return;
        };
        let source_id = offer.source.clone();
        let kind = offer.kind;
        let Some(source) = self.selection.sources.get(&source_id) else {
            drop(fd);
            return;
        };
        if source.kind != kind
            || !source.handle.is_alive()
            || !source
                .mime_types
                .iter()
                .any(|existing| existing == mime_type)
        {
            drop(fd);
            return;
        }
        source.handle.send(mime_type.to_string(), fd);
    }

    fn selection_remove_offer(&mut self, offer_id: &ObjectId) {
        self.selection.offers.remove(offer_id);
    }

    fn selection_remove_data_device(&mut self, device_id: &ObjectId) {
        self.selection
            .data_devices
            .retain(|record| &record.id != device_id);
        self.selection.remove_offers_for_device(device_id);
    }

    fn selection_remove_primary_device(&mut self, device_id: &ObjectId) {
        self.selection
            .primary_devices
            .retain(|record| &record.id != device_id);
        self.selection.remove_offers_for_device(device_id);
    }
}

impl GlobalDispatch<wl_data_device_manager::WlDataDeviceManager, (), SessionState>
    for SessionState
{
    fn bind(
        _state: &mut SessionState,
        _dh: &DisplayHandle,
        client: &Client,
        resource: New<wl_data_device_manager::WlDataDeviceManager>,
        _global_data: &(),
        data_init: &mut DataInit<'_, SessionState>,
    ) {
        data_init.init(
            resource,
            DataDeviceManagerData {
                connection: client_connection(client),
            },
        );
    }
}

impl Dispatch<wl_data_device_manager::WlDataDeviceManager, DataDeviceManagerData, SessionState>
    for SessionState
{
    fn request(
        state: &mut SessionState,
        _client: &Client,
        _manager: &wl_data_device_manager::WlDataDeviceManager,
        request: wl_data_device_manager::Request,
        data: &DataDeviceManagerData,
        _dh: &DisplayHandle,
        data_init: &mut DataInit<'_, SessionState>,
    ) {
        match request {
            wl_data_device_manager::Request::CreateDataSource { id } => {
                let source = data_init.init(id, DataSourceData);
                state.selection_create_source(
                    SelectionKind::Clipboard,
                    source.id(),
                    SourceHandle::Data(source),
                    data.connection,
                );
            }
            wl_data_device_manager::Request::GetDataDevice { id, seat } => {
                let device = data_init.init(
                    id,
                    DataDeviceData {
                        connection: data.connection,
                        seat: seat.clone(),
                    },
                );
                let device_id = device.id();
                let total =
                    state.selection.data_devices.len() + state.selection.primary_devices.len();
                let per_connection = state
                    .selection
                    .data_devices
                    .iter()
                    .filter(|record| record.connection == data.connection)
                    .count();
                if state
                    .selection_seat_token(data.connection, &seat.id())
                    .is_some()
                    && total < MAX_SELECTION_DEVICES
                    && per_connection < MAX_SELECTION_DEVICES_PER_CONNECTION
                {
                    state.selection.data_devices.push(DataDeviceRecord {
                        id: device_id,
                        connection: data.connection,
                        seat_id: seat.id(),
                        device,
                        delivered: None,
                    });
                    state.refresh_selection_offers();
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<wl_data_device::WlDataDevice, DataDeviceData, SessionState> for SessionState {
    fn request(
        state: &mut SessionState,
        _client: &Client,
        device: &wl_data_device::WlDataDevice,
        request: wl_data_device::Request,
        data: &DataDeviceData,
        _dh: &DisplayHandle,
        _data_init: &mut DataInit<'_, SessionState>,
    ) {
        match request {
            wl_data_device::Request::SetSelection { source, serial } => {
                let source_id = source.as_ref().map(|source| source.id());
                state.selection_set_owner(
                    SelectionKind::Clipboard,
                    &device.id(),
                    data.connection,
                    &data.seat.id(),
                    source_id,
                    serial,
                );
            }
            wl_data_device::Request::StartDrag { .. } => {
                // Drag-and-drop is deliberately not implemented; reject the
                // request cleanly without terminating the client.
            }
            wl_data_device::Request::Release => {
                state.selection_remove_data_device(&device.id());
            }
            _ => {}
        }
    }

    fn destroyed(
        state: &mut SessionState,
        _client_id: smithay::reexports::wayland_server::backend::ClientId,
        resource: &wl_data_device::WlDataDevice,
        _data: &DataDeviceData,
    ) {
        state.selection_remove_data_device(&resource.id());
    }
}

impl Dispatch<wl_data_source::WlDataSource, DataSourceData, SessionState> for SessionState {
    fn request(
        state: &mut SessionState,
        _client: &Client,
        source: &wl_data_source::WlDataSource,
        request: wl_data_source::Request,
        _data: &DataSourceData,
        _dh: &DisplayHandle,
        _data_init: &mut DataInit<'_, SessionState>,
    ) {
        match request {
            wl_data_source::Request::Offer { mime_type } => {
                state.selection_source_offer(&source.id(), &mime_type);
            }
            wl_data_source::Request::Destroy => {
                state.selection_remove_source(&source.id(), false, true);
            }
            wl_data_source::Request::SetActions { dnd_actions }
                if !valid_actions(dnd_actions.into()) =>
            {
                source.post_error(
                    wl_data_source::Error::InvalidActionMask,
                    "invalid drag action mask",
                );
            }
            _ => {}
        }
    }

    fn destroyed(
        state: &mut SessionState,
        _client_id: smithay::reexports::wayland_server::backend::ClientId,
        resource: &wl_data_source::WlDataSource,
        _data: &DataSourceData,
    ) {
        state.selection_remove_source(&resource.id(), false, true);
    }
}

impl Dispatch<wl_data_offer::WlDataOffer, OfferData, SessionState> for SessionState {
    fn request(
        state: &mut SessionState,
        _client: &Client,
        offer: &wl_data_offer::WlDataOffer,
        request: wl_data_offer::Request,
        _data: &OfferData,
        _dh: &DisplayHandle,
        _data_init: &mut DataInit<'_, SessionState>,
    ) {
        match request {
            wl_data_offer::Request::Accept { mime_type, .. } => {
                state.selection_device_offer_target(&offer.id(), mime_type.as_deref());
            }
            wl_data_offer::Request::Receive { mime_type, fd } => {
                state.selection_offer_receive(&offer.id(), &mime_type, fd);
            }
            wl_data_offer::Request::Destroy => {
                state.selection_remove_offer(&offer.id());
            }
            _ => {}
        }
    }

    fn destroyed(
        state: &mut SessionState,
        _client_id: smithay::reexports::wayland_server::backend::ClientId,
        resource: &wl_data_offer::WlDataOffer,
        _data: &OfferData,
    ) {
        state.selection_remove_offer(&resource.id());
    }
}

impl GlobalDispatch<ZwpPrimarySelectionDeviceManagerV1, (), SessionState> for SessionState {
    fn bind(
        _state: &mut SessionState,
        _dh: &DisplayHandle,
        client: &Client,
        resource: New<ZwpPrimarySelectionDeviceManagerV1>,
        _global_data: &(),
        data_init: &mut DataInit<'_, SessionState>,
    ) {
        data_init.init(
            resource,
            PrimaryManagerData {
                connection: client_connection(client),
            },
        );
    }
}

impl Dispatch<ZwpPrimarySelectionDeviceManagerV1, PrimaryManagerData, SessionState>
    for SessionState
{
    fn request(
        state: &mut SessionState,
        _client: &Client,
        _manager: &ZwpPrimarySelectionDeviceManagerV1,
        request: zwp_primary_selection_device_manager_v1::Request,
        data: &PrimaryManagerData,
        _dh: &DisplayHandle,
        data_init: &mut DataInit<'_, SessionState>,
    ) {
        match request {
            zwp_primary_selection_device_manager_v1::Request::CreateSource { id } => {
                let source = data_init.init(id, PrimarySourceData);
                state.selection_create_source(
                    SelectionKind::Primary,
                    source.id(),
                    SourceHandle::Primary(source),
                    data.connection,
                );
            }
            zwp_primary_selection_device_manager_v1::Request::GetDevice { id, seat } => {
                let device = data_init.init(
                    id,
                    PrimaryDeviceData {
                        connection: data.connection,
                        seat: seat.clone(),
                    },
                );
                let device_id = device.id();
                let total =
                    state.selection.data_devices.len() + state.selection.primary_devices.len();
                let per_connection = state
                    .selection
                    .primary_devices
                    .iter()
                    .filter(|record| record.connection == data.connection)
                    .count();
                if state
                    .selection_seat_token(data.connection, &seat.id())
                    .is_some()
                    && total < MAX_SELECTION_DEVICES
                    && per_connection < MAX_SELECTION_DEVICES_PER_CONNECTION
                {
                    state.selection.primary_devices.push(PrimaryDeviceRecord {
                        id: device_id,
                        connection: data.connection,
                        seat_id: seat.id(),
                        device,
                        delivered: None,
                    });
                    state.refresh_selection_offers();
                }
            }
            zwp_primary_selection_device_manager_v1::Request::Destroy => {}
            _ => {}
        }
    }
}

impl Dispatch<ZwpPrimarySelectionDeviceV1, PrimaryDeviceData, SessionState> for SessionState {
    fn request(
        state: &mut SessionState,
        _client: &Client,
        device: &ZwpPrimarySelectionDeviceV1,
        request: zwp_primary_selection_device_v1::Request,
        data: &PrimaryDeviceData,
        _dh: &DisplayHandle,
        _data_init: &mut DataInit<'_, SessionState>,
    ) {
        match request {
            zwp_primary_selection_device_v1::Request::SetSelection { source, serial } => {
                let source_id = source.as_ref().map(|source| source.id());
                state.selection_set_owner(
                    SelectionKind::Primary,
                    &device.id(),
                    data.connection,
                    &data.seat.id(),
                    source_id,
                    serial,
                );
            }
            zwp_primary_selection_device_v1::Request::Destroy => {
                state.selection_remove_primary_device(&device.id());
            }
            _ => {}
        }
    }

    fn destroyed(
        state: &mut SessionState,
        _client_id: smithay::reexports::wayland_server::backend::ClientId,
        resource: &ZwpPrimarySelectionDeviceV1,
        _data: &PrimaryDeviceData,
    ) {
        state.selection_remove_primary_device(&resource.id());
    }
}

impl Dispatch<ZwpPrimarySelectionSourceV1, PrimarySourceData, SessionState> for SessionState {
    fn request(
        state: &mut SessionState,
        _client: &Client,
        source: &ZwpPrimarySelectionSourceV1,
        request: zwp_primary_selection_source_v1::Request,
        _data: &PrimarySourceData,
        _dh: &DisplayHandle,
        _data_init: &mut DataInit<'_, SessionState>,
    ) {
        match request {
            zwp_primary_selection_source_v1::Request::Offer { mime_type } => {
                state.selection_source_offer(&source.id(), &mime_type);
            }
            zwp_primary_selection_source_v1::Request::Destroy => {
                state.selection_remove_source(&source.id(), false, true);
            }
            _ => {}
        }
    }

    fn destroyed(
        state: &mut SessionState,
        _client_id: smithay::reexports::wayland_server::backend::ClientId,
        resource: &ZwpPrimarySelectionSourceV1,
        _data: &PrimarySourceData,
    ) {
        state.selection_remove_source(&resource.id(), false, true);
    }
}

impl Dispatch<ZwpPrimarySelectionOfferV1, OfferData, SessionState> for SessionState {
    fn request(
        state: &mut SessionState,
        _client: &Client,
        offer: &ZwpPrimarySelectionOfferV1,
        request: zwp_primary_selection_offer_v1::Request,
        _data: &OfferData,
        _dh: &DisplayHandle,
        _data_init: &mut DataInit<'_, SessionState>,
    ) {
        match request {
            zwp_primary_selection_offer_v1::Request::Receive { mime_type, fd } => {
                state.selection_offer_receive(&offer.id(), &mime_type, fd);
            }
            zwp_primary_selection_offer_v1::Request::Destroy => {
                state.selection_remove_offer(&offer.id());
            }
            _ => {}
        }
    }

    fn destroyed(
        state: &mut SessionState,
        _client_id: smithay::reexports::wayland_server::backend::ClientId,
        resource: &ZwpPrimarySelectionOfferV1,
        _data: &OfferData,
    ) {
        state.selection_remove_offer(&resource.id());
    }
}
