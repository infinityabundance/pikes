//! Lean authority-owned clipboard and primary selection mediation.
//!
//! Pikes mediates selection ownership and forwards payload file descriptors
//! between source and receiving clients. Payload bytes are never read into or
//! stored by the authority, and selection state is authority-owned only (it
//! survives presentation-worker replacement and never persists across
//! authority sessions). There is no clipboard history, synchronisation, drag
//! and drop or content logging. Privileged `wlr-data-control` and
//! `ext-data-control` clients share the same ownership state and are admitted
//! only through a fail-closed executable allowlist. See `docs/contracts.md` §40.

use std::collections::{HashMap, HashSet};
use std::os::fd::{AsFd, OwnedFd};

use smithay::reexports::wayland_protocols_wlr::data_control::v1::server::{
    zwlr_data_control_device_v1::{self, ZwlrDataControlDeviceV1},
    zwlr_data_control_manager_v1::{self, ZwlrDataControlManagerV1},
    zwlr_data_control_offer_v1::{self, ZwlrDataControlOfferV1},
    zwlr_data_control_source_v1::{self, ZwlrDataControlSourceV1},
};
use smithay::reexports::wayland_server::backend::ObjectId;
use smithay::reexports::wayland_server::protocol::{
    wl_data_device, wl_data_device_manager, wl_data_offer, wl_data_source, wl_seat,
};
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource,
};
use wayland_protocols::ext::data_control::v1::server::ext_data_control_device_v1::{
    self, ExtDataControlDeviceV1,
};
use wayland_protocols::ext::data_control::v1::server::ext_data_control_manager_v1::{
    self, ExtDataControlManagerV1,
};
use wayland_protocols::ext::data_control::v1::server::ext_data_control_offer_v1::{
    self, ExtDataControlOfferV1,
};
use wayland_protocols::ext::data_control::v1::server::ext_data_control_source_v1::{
    self, ExtDataControlSourceV1,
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

use super::trust::peer_matches_trusted_executable;
use super::{ConnectionId, PikesClientData, SessionLockPhase, SessionState};

/// Executable-based data-control trust check shared by accept-time per-client
/// visibility and bind-time defense in depth. Empty allowlists fail closed.
pub(super) fn data_control_peer_trusted(
    allowlist: &[std::path::PathBuf],
    pid: i32,
    uid: u32,
) -> bool {
    peer_matches_trusted_executable(allowlist, pid, uid)
}

/// Advertised `wl_data_device_manager` version. Version 3 covers the data
/// source/device/offer subset implemented here (`set_actions` and v3 offer
/// requests are accepted without DnD); selection transfer is not a manager.
pub(crate) const DATA_DEVICE_MANAGER_VERSION: u32 = 3;
/// Advertised `zwp_primary_selection_device_manager_v1` version.
pub(crate) const PRIMARY_SELECTION_VERSION: u32 = 1;
/// Advertised `zwlr_data_control_manager_v1` version (v2 adds primary).
pub(crate) const WLR_DATA_CONTROL_VERSION: u32 = 2;
/// Advertised `ext_data_control_manager_v1` version.
pub(crate) const EXT_DATA_CONTROL_VERSION: u32 = 1;
/// Maximum configured `--trusted-data-control` allowlist entries.
pub(super) const MAX_TRUSTED_DATA_CONTROL: usize = 8;

/// Bounds on untrusted protocol state. Excess objects are still created as
/// protocol objects (so clients are not terminated) but are not tracked.
pub(crate) const MAX_SELECTION_SOURCES: usize = 64;
pub(crate) const MAX_SELECTION_SOURCES_PER_CONNECTION: usize = 16;
pub(crate) const MAX_SELECTION_DEVICES: usize = 64;
pub(crate) const MAX_SELECTION_DEVICES_PER_CONNECTION: usize = 8;
pub(crate) const MAX_SELECTION_MIME_TYPES: usize = 64;
pub(crate) const MAX_SELECTION_MIME_BYTES: usize = 256;
pub(crate) const MAX_SELECTION_MIME_TOTAL_BYTES: usize = 4096;
/// Bound on live server-created offer resources (active + obsolete waiting for
/// client destroy) per connection and globally. Further offers wait until the
/// client destroys old offers, keeping hostile offer hoarding bounded.
pub(crate) const MAX_SELECTION_OFFERS_PER_CONNECTION: usize = 128;
pub(crate) const MAX_SELECTION_OFFERS: usize = 512;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum SelectionKind {
    Clipboard,
    Primary,
}

impl SelectionKind {
    fn index(self) -> usize {
        match self {
            Self::Clipboard => 0,
            Self::Primary => 1,
        }
    }
}

pub(crate) enum SourceHandle {
    Data(wl_data_source::WlDataSource),
    Primary(ZwpPrimarySelectionSourceV1),
    WlrControl(ZwlrDataControlSourceV1),
    ExtControl(ExtDataControlSourceV1),
}

impl SourceHandle {
    fn is_alive(&self) -> bool {
        match self {
            Self::Data(source) => source.is_alive(),
            Self::Primary(source) => source.is_alive(),
            Self::WlrControl(source) => source.is_alive(),
            Self::ExtControl(source) => source.is_alive(),
        }
    }

    fn is_control(&self) -> bool {
        matches!(self, Self::WlrControl(_) | Self::ExtControl(_))
    }

    fn cancel(&self) {
        match self {
            Self::Data(source) => source.cancelled(),
            Self::Primary(source) => source.cancelled(),
            Self::WlrControl(source) => source.cancelled(),
            Self::ExtControl(source) => source.cancelled(),
        }
    }

    fn send(&self, mime_type: String, fd: OwnedFd) {
        match self {
            Self::Data(source) => source.send(mime_type, fd.as_fd()),
            Self::Primary(source) => source.send(mime_type, fd.as_fd()),
            Self::WlrControl(source) => source.send(mime_type, fd.as_fd()),
            Self::ExtControl(source) => source.send(mime_type, fd.as_fd()),
        }
    }
}

pub(crate) struct SelectionSource {
    kind: SelectionKind,
    handle: SourceHandle,
    connection: ConnectionId,
    mime_types: Vec<String>,
    mime_bytes: usize,
    used: bool,
}

#[derive(Clone)]
struct Owner {
    source: ObjectId,
    generation: u64,
}

/// Explicit per-device/per-selection notification state. `Pending` means no
/// notification is outstanding and the next focus enter (or device creation
/// for data-control) must send one, `Empty` means `selection(NULL)` was
/// delivered, `Active` means the current offer was delivered, and `Deferred`
/// means the offer could not be created within the bounded offer budget (or
/// resource failure): the device was explicitly notified with `selection(NULL)`
/// (no stale selection and no indefinite wait) and the authority retries when
/// capacity is released by a client offer destroy/disconnect.
#[derive(Clone, PartialEq, Eq)]
enum Delivery {
    Pending,
    Empty,
    Active { source: ObjectId, generation: u64 },
    Deferred { source: ObjectId, generation: u64 },
}

#[derive(Clone)]
enum DeviceRef {
    Data(wl_data_device::WlDataDevice),
    Primary(ZwpPrimarySelectionDeviceV1),
    WlrControl(ZwlrDataControlDeviceV1),
    ExtControl(ExtDataControlDeviceV1),
}

impl DeviceRef {
    fn is_alive(&self) -> bool {
        match self {
            Self::Data(device) => device.is_alive(),
            Self::Primary(device) => device.is_alive(),
            Self::WlrControl(device) => device.is_alive(),
            Self::ExtControl(device) => device.is_alive(),
        }
    }

    fn client(&self) -> Option<Client> {
        match self {
            Self::Data(device) => device.client(),
            Self::Primary(device) => device.client(),
            Self::WlrControl(device) => device.client(),
            Self::ExtControl(device) => device.client(),
        }
    }

    fn id(&self) -> ObjectId {
        match self {
            Self::Data(device) => device.id(),
            Self::Primary(device) => device.id(),
            Self::WlrControl(device) => device.id(),
            Self::ExtControl(device) => device.id(),
        }
    }

    fn is_control(&self) -> bool {
        matches!(self, Self::WlrControl(_) | Self::ExtControl(_))
    }

    fn supports(&self, kind: SelectionKind) -> bool {
        match (self, kind) {
            (Self::Data(_), SelectionKind::Clipboard) => true,
            (Self::Primary(_), SelectionKind::Primary) => true,
            (Self::WlrControl(device), SelectionKind::Primary) => device.version() >= 2,
            (Self::WlrControl(_), SelectionKind::Clipboard) => true,
            (Self::ExtControl(_), _) => true,
            _ => false,
        }
    }

    fn emits_version(&self) -> u32 {
        match self {
            Self::Data(device) => device.version(),
            Self::Primary(device) => device.version(),
            Self::WlrControl(device) => device.version(),
            Self::ExtControl(device) => device.version(),
        }
    }

    fn is_focus_kind(&self, kind: SelectionKind) -> bool {
        matches!(
            (self, kind),
            (Self::Data(_), SelectionKind::Clipboard) | (Self::Primary(_), SelectionKind::Primary)
        )
    }

    fn is_control_kind(&self, kind: SelectionKind) -> bool {
        self.is_control() && self.supports(kind)
    }
}

struct DeviceRecord {
    id: ObjectId,
    connection: ConnectionId,
    seat_id: ObjectId,
    device: DeviceRef,
    focused: bool,
    delivery: [Delivery; 2],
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
    devices: Vec<DeviceRecord>,
    offers: HashMap<ObjectId, OfferRecord>,
    offer_counts: HashMap<ConnectionId, usize>,
    open_offers: usize,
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

pub struct OfferData {
    connection: ConnectionId,
}

pub struct ControlManagerData {
    connection: ConnectionId,
    authorized: bool,
}

pub struct ControlDeviceData {
    connection: ConnectionId,
    authorized: bool,
}

pub struct ControlSourceData {
    authorized: bool,
}

macro_rules! debug_data {
    ($($ty:ty => $name:expr),* $(,)?) => {
        $(impl std::fmt::Debug for $ty {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str($name)
            }
        })*
    };
}

debug_data!(
    DataDeviceManagerData => "DataDeviceManagerData",
    DataDeviceData => "DataDeviceData",
    DataSourceData => "DataSourceData",
    PrimaryManagerData => "PrimaryManagerData",
    PrimaryDeviceData => "PrimaryDeviceData",
    PrimarySourceData => "PrimarySourceData",
    OfferData => "OfferData",
    ControlManagerData => "ControlManagerData",
    ControlDeviceData => "ControlDeviceData",
    ControlSourceData => "ControlSourceData",
);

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

fn new_delivery() -> [Delivery; 2] {
    [Delivery::Pending, Delivery::Pending]
}

impl SelectionState {
    fn remove_offers_for_device_kind(&mut self, device: &ObjectId, kind: SelectionKind) {
        self.offers
            .retain(|_, offer| &offer.device != device || offer.kind != kind);
    }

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

    fn selection_desired_any(&self, kind: SelectionKind) -> Option<(ObjectId, u64, Vec<String>)> {
        if !self.selection_unlocked() {
            return None;
        }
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

    fn selection_desired(
        &self,
        kind: SelectionKind,
        connection: ConnectionId,
        seat_token: Option<u32>,
    ) -> Option<(ObjectId, u64, Vec<String>)> {
        seat_token?;
        if self.input.keyboard_focus()?.connection != connection {
            return None;
        }
        self.selection_desired_any(kind)
    }

    fn selection_can_open_offer(&self, connection: ConnectionId) -> bool {
        self.selection.open_offers < MAX_SELECTION_OFFERS
            && self
                .selection
                .offer_counts
                .get(&connection)
                .copied()
                .unwrap_or(0)
                < MAX_SELECTION_OFFERS_PER_CONNECTION
    }

    fn selection_note_offer_opened(&mut self, connection: ConnectionId) {
        self.selection.open_offers = self.selection.open_offers.saturating_add(1);
        let count = self.selection.offer_counts.entry(connection).or_insert(0);
        *count = count.saturating_add(1);
    }

    fn selection_offer_destroyed(&mut self, offer_id: &ObjectId, connection: ConnectionId) {
        self.selection.offers.remove(offer_id);
        if let Some(count) = self.selection.offer_counts.get_mut(&connection) {
            *count = count.saturating_sub(1);
            self.selection.open_offers = self.selection.open_offers.saturating_sub(1);
            if *count == 0 {
                self.selection.offer_counts.remove(&connection);
            }
        }
    }

    /// Deliver an offer, or deterministically defer it while notifying the
    /// client with `selection(NULL)` when `notify_none` is set (suppression
    /// transition or focus enter). A deferred device is retried on every
    /// refresh (client offer destroy/disconnect, focus selection changes)
    /// without duplicating NULL events.
    #[allow(clippy::too_many_arguments)]
    fn selection_deliver_offer(
        &mut self,
        device_id: &ObjectId,
        connection: ConnectionId,
        device: &DeviceRef,
        kind: SelectionKind,
        source: ObjectId,
        generation: u64,
        mime_types: &[String],
        notify_none: bool,
    ) -> Delivery {
        if self.selection_emit_offer(
            device_id,
            connection,
            device,
            kind,
            source.clone(),
            generation,
            mime_types,
        ) {
            Delivery::Active { source, generation }
        } else {
            if notify_none {
                self.selection_emit_none(kind, device);
            }
            Delivery::Deferred { source, generation }
        }
    }

    fn selection_emit_none(&self, kind: SelectionKind, device: &DeviceRef) {
        match (device, kind) {
            (DeviceRef::Data(device), SelectionKind::Clipboard) => device.selection(None),
            (DeviceRef::Primary(device), SelectionKind::Primary) => device.selection(None),
            (DeviceRef::WlrControl(device), SelectionKind::Clipboard) => device.selection(None),
            (DeviceRef::WlrControl(device), SelectionKind::Primary) if device.version() >= 2 => {
                device.primary_selection(None);
            }
            (DeviceRef::ExtControl(device), SelectionKind::Clipboard) => device.selection(None),
            (DeviceRef::ExtControl(device), SelectionKind::Primary) => {
                device.primary_selection(None);
            }
            _ => {}
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn selection_emit_offer(
        &mut self,
        device_id: &ObjectId,
        connection: ConnectionId,
        device: &DeviceRef,
        kind: SelectionKind,
        source_id: ObjectId,
        _generation: u64,
        mime_types: &[String],
    ) -> bool {
        if !device.supports(kind) || !self.selection_can_open_offer(connection) {
            return false;
        }
        let Some(client) = device.client() else {
            return false;
        };
        let version = device.emits_version();
        let offer_id = match (device, kind) {
            (DeviceRef::Data(target), SelectionKind::Clipboard) => {
                let Ok(offer) = client
                    .create_resource::<wl_data_offer::WlDataOffer, OfferData, SessionState>(
                        &self.display_handle,
                        version,
                        OfferData { connection },
                    )
                else {
                    return false;
                };
                let id = offer.id();
                target.data_offer(&offer);
                for mime_type in mime_types {
                    offer.offer(mime_type.clone());
                }
                target.selection(Some(&offer));
                id
            }
            (DeviceRef::Primary(target), SelectionKind::Primary) => {
                let Ok(offer) = client
                    .create_resource::<ZwpPrimarySelectionOfferV1, OfferData, SessionState>(
                        &self.display_handle,
                        version,
                        OfferData { connection },
                    )
                else {
                    return false;
                };
                let id = offer.id();
                target.data_offer(&offer);
                for mime_type in mime_types {
                    offer.offer(mime_type.clone());
                }
                target.selection(Some(&offer));
                id
            }
            (DeviceRef::WlrControl(target), SelectionKind::Clipboard) => {
                let Ok(offer) = client
                    .create_resource::<ZwlrDataControlOfferV1, OfferData, SessionState>(
                        &self.display_handle,
                        version,
                        OfferData { connection },
                    )
                else {
                    return false;
                };
                let id = offer.id();
                target.data_offer(&offer);
                for mime_type in mime_types {
                    offer.offer(mime_type.clone());
                }
                target.selection(Some(&offer));
                id
            }
            (DeviceRef::WlrControl(target), SelectionKind::Primary) => {
                if version < 2 {
                    return false;
                }
                let Ok(offer) = client
                    .create_resource::<ZwlrDataControlOfferV1, OfferData, SessionState>(
                        &self.display_handle,
                        version,
                        OfferData { connection },
                    )
                else {
                    return false;
                };
                let id = offer.id();
                target.data_offer(&offer);
                for mime_type in mime_types {
                    offer.offer(mime_type.clone());
                }
                target.primary_selection(Some(&offer));
                id
            }
            (DeviceRef::ExtControl(target), SelectionKind::Clipboard) => {
                let Ok(offer) = client
                    .create_resource::<ExtDataControlOfferV1, OfferData, SessionState>(
                        &self.display_handle,
                        version,
                        OfferData { connection },
                    )
                else {
                    return false;
                };
                let id = offer.id();
                target.data_offer(&offer);
                for mime_type in mime_types {
                    offer.offer(mime_type.clone());
                }
                target.selection(Some(&offer));
                id
            }
            (DeviceRef::ExtControl(target), SelectionKind::Primary) => {
                let Ok(offer) = client
                    .create_resource::<ExtDataControlOfferV1, OfferData, SessionState>(
                        &self.display_handle,
                        version,
                        OfferData { connection },
                    )
                else {
                    return false;
                };
                let id = offer.id();
                target.data_offer(&offer);
                for mime_type in mime_types {
                    offer.offer(mime_type.clone());
                }
                target.primary_selection(Some(&offer));
                id
            }
            _ => return false,
        };
        self.selection_note_offer_opened(connection);
        self.selection.offers.insert(
            offer_id,
            OfferRecord {
                kind,
                source: source_id,
                device: device_id.clone(),
                connection,
            },
        );
        true
    }

    /// Refresh every tracked device's selection notification state according
    /// to focus/lock/owner changes. Focus-based devices get a notification on
    /// every focus enter (offer or explicit NULL) and are reset on focus loss;
    /// data-control devices are focus-independent and receive the current
    /// selection or NULL whenever it changes (and on creation).
    pub(super) fn refresh_selection_offers(&mut self) {
        let device_count = self.selection.devices.len();
        for index in 0..device_count {
            let (device_id, connection, seat_id, device, prev_focused) = {
                let record = &self.selection.devices[index];
                (
                    record.id.clone(),
                    record.connection,
                    record.seat_id.clone(),
                    record.device.clone(),
                    record.focused,
                )
            };
            if !device.is_alive() {
                continue;
            }
            let token = self.selection_seat_token(connection, &seat_id);
            let focus_eligible = if device.is_control() {
                true
            } else {
                token.is_some()
                    && self.input.keyboard_focus().map(|focus| focus.connection) == Some(connection)
            };
            let new_focused = if device.is_control() {
                true
            } else {
                focus_eligible
            };
            let enter = new_focused && !prev_focused;
            let leave = prev_focused && !new_focused;
            for kind in [SelectionKind::Clipboard, SelectionKind::Primary] {
                if !device.supports(kind) {
                    continue;
                }
                let desired = if device.is_control() {
                    if token.is_some() {
                        self.selection_desired_any(kind)
                    } else {
                        None
                    }
                } else if focus_eligible {
                    self.selection_desired(kind, connection, token)
                } else {
                    None
                };
                let current = self.selection.devices[index].delivery[kind.index()].clone();
                let next = if leave || !new_focused {
                    if matches!(current, Delivery::Active { .. }) {
                        self.selection
                            .remove_offers_for_device_kind(&device_id, kind);
                        self.selection_emit_none(kind, &device);
                    }
                    Delivery::Pending
                } else if enter {
                    self.selection
                        .remove_offers_for_device_kind(&device_id, kind);
                    match desired {
                        Some((source, generation, mime_types)) => self.selection_deliver_offer(
                            &device_id,
                            connection,
                            &device,
                            kind,
                            source,
                            generation,
                            &mime_types,
                            true,
                        ),
                        None => {
                            self.selection_emit_none(kind, &device);
                            Delivery::Empty
                        }
                    }
                } else {
                    match (&current, desired) {
                        (
                            Delivery::Active {
                                source: old_source,
                                generation: old_generation,
                            },
                            Some((source, generation, mime_types)),
                        ) if *old_source == source && *old_generation == generation => {
                            let _ = mime_types;
                            current.clone()
                        }
                        (
                            Delivery::Deferred {
                                source: old_source,
                                generation: old_generation,
                            },
                            Some((source, generation, mime_types)),
                        ) if *old_source == source && *old_generation == generation => {
                            // Retry a previously deferred offer; the device
                            // already received selection(NULL), so do not
                            // duplicate it while capacity is still exhausted.
                            if self.selection_emit_offer(
                                &device_id,
                                connection,
                                &device,
                                kind,
                                source.clone(),
                                generation,
                                &mime_types,
                            ) {
                                Delivery::Active { source, generation }
                            } else {
                                current.clone()
                            }
                        }
                        (_, Some((source, generation, mime_types))) => {
                            self.selection
                                .remove_offers_for_device_kind(&device_id, kind);
                            let notify_none =
                                matches!(current, Delivery::Active { .. } | Delivery::Pending);
                            self.selection_deliver_offer(
                                &device_id,
                                connection,
                                &device,
                                kind,
                                source,
                                generation,
                                &mime_types,
                                notify_none,
                            )
                        }
                        (Delivery::Active { .. }, None) => {
                            self.selection
                                .remove_offers_for_device_kind(&device_id, kind);
                            self.selection_emit_none(kind, &device);
                            Delivery::Empty
                        }
                        (Delivery::Empty | Delivery::Deferred { .. }, None) => Delivery::Empty,
                        (Delivery::Pending, None) => {
                            self.selection_emit_none(kind, &device);
                            Delivery::Empty
                        }
                    }
                };
                self.selection.devices[index].delivery[kind.index()] = next;
            }
            self.selection.devices[index].focused = new_focused;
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
        let owners: Vec<ObjectId> = self
            .selection
            .owners
            .values()
            .map(|owner| owner.source.clone())
            .collect();
        if owners.is_empty() && self.selection.offers.is_empty() {
            return;
        }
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
        let before = self.selection.devices.len();
        self.selection
            .devices
            .retain(|record| record.connection != connection);
        self.selection
            .offers
            .retain(|_, offer| offer.connection != connection);
        if let Some(count) = self.selection.offer_counts.remove(&connection) {
            self.selection.open_offers = self.selection.open_offers.saturating_sub(count);
        }
        if changed || before != self.selection.devices.len() {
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
                used: false,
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
        if source.used
            || source.mime_types.len() >= MAX_SELECTION_MIME_TYPES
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

    fn selection_commit_owner(&mut self, kind: SelectionKind, source_id: Option<ObjectId>) {
        let old_owner = self.selection.owners.get(&kind).cloned();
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
                    kind,
                    Owner {
                        source: source_id,
                        generation,
                    },
                );
            }
            None => {
                self.selection.owners.remove(&kind);
            }
        }
        self.refresh_selection_offers();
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
        let tracked = self.selection.devices.iter().any(|record| {
            &record.id == device_id
                && record.connection == connection
                && &record.seat_id == seat_id
                && record.device.is_focus_kind(kind)
        });
        if !tracked {
            return;
        }
        let Some(seat_token) = self.selection_seat_token(connection, seat_id) else {
            return;
        };
        if let Some(source_id) = &source_id {
            let valid_source = self.selection.sources.get(source_id).is_some_and(|source| {
                source.kind == kind
                    && source.connection == connection
                    && !source.handle.is_control()
                    && source.handle.is_alive()
            });
            if !valid_source {
                return;
            }
        }
        let Some(focused) = self
            .input
            .keyboard_focus()
            .filter(|focus| focus.connection == connection)
        else {
            return;
        };
        if self
            .input
            .authorize_clipboard_serial(serial, connection, seat_token, focused, |surface| {
                surface.connection == connection
            })
            .is_err()
        {
            return;
        }
        self.selection_commit_owner(kind, source_id);
    }

    fn selection_set_owner_control(
        &mut self,
        kind: SelectionKind,
        device_id: &ObjectId,
        connection: ConnectionId,
        source_id: Option<ObjectId>,
    ) {
        if !self.selection_unlocked() {
            return;
        }
        let Some(seat_id) = self
            .selection
            .devices
            .iter()
            .find(|record| {
                &record.id == device_id
                    && record.connection == connection
                    && record.device.is_control_kind(kind)
            })
            .map(|record| record.seat_id.clone())
        else {
            return;
        };
        if self.selection_seat_token(connection, &seat_id).is_none() {
            return;
        }
        if let Some(source_id) = &source_id {
            let Some(source) = self.selection.sources.get(source_id) else {
                return;
            };
            if source.connection != connection
                || !source.handle.is_control()
                || !source.handle.is_alive()
                || source.used
            {
                return;
            }
            if let Some(source) = self.selection.sources.get_mut(source_id) {
                source.used = true;
                source.kind = kind;
            }
        }
        self.selection_commit_owner(kind, source_id);
    }

    fn selection_track_control_device(
        &mut self,
        device: DeviceRef,
        connection: ConnectionId,
        seat_id: &ObjectId,
    ) {
        let total = self.selection.devices.len();
        let per_connection = self
            .selection
            .devices
            .iter()
            .filter(|record| record.connection == connection)
            .count();
        if self.selection_seat_token(connection, seat_id).is_none()
            || total >= MAX_SELECTION_DEVICES
            || per_connection >= MAX_SELECTION_DEVICES_PER_CONNECTION
        {
            return;
        }
        self.selection.devices.push(DeviceRecord {
            id: device.id(),
            connection,
            seat_id: seat_id.clone(),
            device,
            focused: true,
            delivery: new_delivery(),
        });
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

    fn selection_remove_device(&mut self, device_id: &ObjectId) {
        self.selection
            .devices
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
                let total = state.selection.devices.len();
                let per_connection = state
                    .selection
                    .devices
                    .iter()
                    .filter(|record| record.connection == data.connection)
                    .count();
                if state
                    .selection_seat_token(data.connection, &seat.id())
                    .is_some()
                    && total < MAX_SELECTION_DEVICES
                    && per_connection < MAX_SELECTION_DEVICES_PER_CONNECTION
                {
                    state.selection.devices.push(DeviceRecord {
                        id: device_id,
                        connection: data.connection,
                        seat_id: seat.id(),
                        device: DeviceRef::Data(device),
                        focused: false,
                        delivery: new_delivery(),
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
                state.selection_remove_device(&device.id());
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
        state.selection_remove_device(&resource.id());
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
        data: &OfferData,
    ) {
        state.selection_offer_destroyed(&resource.id(), data.connection);
        state.refresh_selection_offers();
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
                let total = state.selection.devices.len();
                let per_connection = state
                    .selection
                    .devices
                    .iter()
                    .filter(|record| record.connection == data.connection)
                    .count();
                if state
                    .selection_seat_token(data.connection, &seat.id())
                    .is_some()
                    && total < MAX_SELECTION_DEVICES
                    && per_connection < MAX_SELECTION_DEVICES_PER_CONNECTION
                {
                    state.selection.devices.push(DeviceRecord {
                        id: device_id,
                        connection: data.connection,
                        seat_id: seat.id(),
                        device: DeviceRef::Primary(device),
                        focused: false,
                        delivery: new_delivery(),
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
                state.selection_remove_device(&device.id());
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
        state.selection_remove_device(&resource.id());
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
        data: &OfferData,
    ) {
        state.selection_offer_destroyed(&resource.id(), data.connection);
        state.refresh_selection_offers();
    }
}

fn data_control_authorized(state: &SessionState, client: &Client, dh: &DisplayHandle) -> bool {
    !state.config.trusted_data_control.is_empty()
        && client.get_credentials(dh).is_ok_and(|credentials| {
            peer_matches_trusted_executable(
                &state.config.trusted_data_control,
                credentials.pid,
                credentials.uid,
            )
        })
}

/// Per-client protocol visibility (wayland-server `can_view`): privileged
/// data-control globals are advertised only to clients whose accept-time peer
/// credentials match the configured executable allowlist. Bind-time
/// authorization above remains as defense in depth.
impl GlobalDispatch<ZwlrDataControlManagerV1, (), SessionState> for SessionState {
    fn can_view(client: Client, _global_data: &()) -> bool {
        client
            .get_data::<PikesClientData>()
            .is_some_and(|data| data.data_control_trusted)
    }

    fn bind(
        state: &mut SessionState,
        dh: &DisplayHandle,
        client: &Client,
        resource: New<ZwlrDataControlManagerV1>,
        _global_data: &(),
        data_init: &mut DataInit<'_, SessionState>,
    ) {
        data_init.init(
            resource,
            ControlManagerData {
                connection: client_connection(client),
                authorized: data_control_authorized(state, client, dh),
            },
        );
    }
}

impl Dispatch<ZwlrDataControlManagerV1, ControlManagerData, SessionState> for SessionState {
    fn request(
        state: &mut SessionState,
        _client: &Client,
        _manager: &ZwlrDataControlManagerV1,
        request: zwlr_data_control_manager_v1::Request,
        data: &ControlManagerData,
        _dh: &DisplayHandle,
        data_init: &mut DataInit<'_, SessionState>,
    ) {
        match request {
            zwlr_data_control_manager_v1::Request::CreateDataSource { id } => {
                let source = data_init.init(
                    id,
                    ControlSourceData {
                        authorized: data.authorized,
                    },
                );
                if data.authorized {
                    state.selection_create_source(
                        SelectionKind::Clipboard,
                        source.id(),
                        SourceHandle::WlrControl(source),
                        data.connection,
                    );
                }
            }
            zwlr_data_control_manager_v1::Request::GetDataDevice { id, seat } => {
                let device = data_init.init(
                    id,
                    ControlDeviceData {
                        connection: data.connection,
                        authorized: data.authorized,
                    },
                );
                if data.authorized {
                    state.selection_track_control_device(
                        DeviceRef::WlrControl(device),
                        data.connection,
                        &seat.id(),
                    );
                }
            }
            zwlr_data_control_manager_v1::Request::Destroy => {}
            _ => {}
        }
    }
}

impl Dispatch<ZwlrDataControlDeviceV1, ControlDeviceData, SessionState> for SessionState {
    fn request(
        state: &mut SessionState,
        _client: &Client,
        device: &ZwlrDataControlDeviceV1,
        request: zwlr_data_control_device_v1::Request,
        data: &ControlDeviceData,
        _dh: &DisplayHandle,
        _data_init: &mut DataInit<'_, SessionState>,
    ) {
        match request {
            zwlr_data_control_device_v1::Request::SetSelection { source, .. } => {
                if data.authorized {
                    state.selection_set_owner_control(
                        SelectionKind::Clipboard,
                        &device.id(),
                        data.connection,
                        source.as_ref().map(|source| source.id()),
                    );
                }
            }
            zwlr_data_control_device_v1::Request::SetPrimarySelection { source, .. } => {
                if data.authorized && device.version() >= 2 {
                    state.selection_set_owner_control(
                        SelectionKind::Primary,
                        &device.id(),
                        data.connection,
                        source.as_ref().map(|source| source.id()),
                    );
                }
            }
            zwlr_data_control_device_v1::Request::Destroy => {
                state.selection_remove_device(&device.id());
            }
            _ => {}
        }
    }

    fn destroyed(
        state: &mut SessionState,
        _client_id: smithay::reexports::wayland_server::backend::ClientId,
        resource: &ZwlrDataControlDeviceV1,
        _data: &ControlDeviceData,
    ) {
        state.selection_remove_device(&resource.id());
    }
}

impl Dispatch<ZwlrDataControlSourceV1, ControlSourceData, SessionState> for SessionState {
    fn request(
        state: &mut SessionState,
        _client: &Client,
        source: &ZwlrDataControlSourceV1,
        request: zwlr_data_control_source_v1::Request,
        data: &ControlSourceData,
        _dh: &DisplayHandle,
        _data_init: &mut DataInit<'_, SessionState>,
    ) {
        match request {
            zwlr_data_control_source_v1::Request::Offer { mime_type } => {
                if data.authorized {
                    state.selection_source_offer(&source.id(), &mime_type);
                }
            }
            zwlr_data_control_source_v1::Request::Destroy => {
                state.selection_remove_source(&source.id(), false, true);
            }
            _ => {}
        }
    }

    fn destroyed(
        state: &mut SessionState,
        _client_id: smithay::reexports::wayland_server::backend::ClientId,
        resource: &ZwlrDataControlSourceV1,
        _data: &ControlSourceData,
    ) {
        state.selection_remove_source(&resource.id(), false, true);
    }
}

impl Dispatch<ZwlrDataControlOfferV1, OfferData, SessionState> for SessionState {
    fn request(
        state: &mut SessionState,
        _client: &Client,
        offer: &ZwlrDataControlOfferV1,
        request: zwlr_data_control_offer_v1::Request,
        _data: &OfferData,
        _dh: &DisplayHandle,
        _data_init: &mut DataInit<'_, SessionState>,
    ) {
        match request {
            zwlr_data_control_offer_v1::Request::Receive { mime_type, fd } => {
                state.selection_offer_receive(&offer.id(), &mime_type, fd);
            }
            zwlr_data_control_offer_v1::Request::Destroy => {
                state.selection_remove_offer(&offer.id());
            }
            _ => {}
        }
    }

    fn destroyed(
        state: &mut SessionState,
        _client_id: smithay::reexports::wayland_server::backend::ClientId,
        resource: &ZwlrDataControlOfferV1,
        data: &OfferData,
    ) {
        state.selection_offer_destroyed(&resource.id(), data.connection);
        state.refresh_selection_offers();
    }
}

impl GlobalDispatch<ExtDataControlManagerV1, (), SessionState> for SessionState {
    fn can_view(client: Client, _global_data: &()) -> bool {
        client
            .get_data::<PikesClientData>()
            .is_some_and(|data| data.data_control_trusted)
    }

    fn bind(
        state: &mut SessionState,
        dh: &DisplayHandle,
        client: &Client,
        resource: New<ExtDataControlManagerV1>,
        _global_data: &(),
        data_init: &mut DataInit<'_, SessionState>,
    ) {
        data_init.init(
            resource,
            ControlManagerData {
                connection: client_connection(client),
                authorized: data_control_authorized(state, client, dh),
            },
        );
    }
}

impl Dispatch<ExtDataControlManagerV1, ControlManagerData, SessionState> for SessionState {
    fn request(
        state: &mut SessionState,
        _client: &Client,
        _manager: &ExtDataControlManagerV1,
        request: ext_data_control_manager_v1::Request,
        data: &ControlManagerData,
        _dh: &DisplayHandle,
        data_init: &mut DataInit<'_, SessionState>,
    ) {
        match request {
            ext_data_control_manager_v1::Request::CreateDataSource { id } => {
                let source = data_init.init(
                    id,
                    ControlSourceData {
                        authorized: data.authorized,
                    },
                );
                if data.authorized {
                    state.selection_create_source(
                        SelectionKind::Clipboard,
                        source.id(),
                        SourceHandle::ExtControl(source),
                        data.connection,
                    );
                }
            }
            ext_data_control_manager_v1::Request::GetDataDevice { id, seat } => {
                let device = data_init.init(
                    id,
                    ControlDeviceData {
                        connection: data.connection,
                        authorized: data.authorized,
                    },
                );
                if data.authorized {
                    state.selection_track_control_device(
                        DeviceRef::ExtControl(device),
                        data.connection,
                        &seat.id(),
                    );
                }
            }
            ext_data_control_manager_v1::Request::Destroy => {}
            _ => {}
        }
    }
}

impl Dispatch<ExtDataControlDeviceV1, ControlDeviceData, SessionState> for SessionState {
    fn request(
        state: &mut SessionState,
        _client: &Client,
        device: &ExtDataControlDeviceV1,
        request: ext_data_control_device_v1::Request,
        data: &ControlDeviceData,
        _dh: &DisplayHandle,
        _data_init: &mut DataInit<'_, SessionState>,
    ) {
        match request {
            ext_data_control_device_v1::Request::SetSelection { source } => {
                if data.authorized {
                    state.selection_set_owner_control(
                        SelectionKind::Clipboard,
                        &device.id(),
                        data.connection,
                        source.as_ref().map(|source| source.id()),
                    );
                }
            }
            ext_data_control_device_v1::Request::SetPrimarySelection { source } => {
                if data.authorized {
                    state.selection_set_owner_control(
                        SelectionKind::Primary,
                        &device.id(),
                        data.connection,
                        source.as_ref().map(|source| source.id()),
                    );
                }
            }
            ext_data_control_device_v1::Request::Destroy => {
                state.selection_remove_device(&device.id());
            }
            _ => {}
        }
    }

    fn destroyed(
        state: &mut SessionState,
        _client_id: smithay::reexports::wayland_server::backend::ClientId,
        resource: &ExtDataControlDeviceV1,
        _data: &ControlDeviceData,
    ) {
        state.selection_remove_device(&resource.id());
    }
}

impl Dispatch<ExtDataControlSourceV1, ControlSourceData, SessionState> for SessionState {
    fn request(
        state: &mut SessionState,
        _client: &Client,
        source: &ExtDataControlSourceV1,
        request: ext_data_control_source_v1::Request,
        data: &ControlSourceData,
        _dh: &DisplayHandle,
        _data_init: &mut DataInit<'_, SessionState>,
    ) {
        match request {
            ext_data_control_source_v1::Request::Offer { mime_type } => {
                if data.authorized {
                    state.selection_source_offer(&source.id(), &mime_type);
                }
            }
            ext_data_control_source_v1::Request::Destroy => {
                state.selection_remove_source(&source.id(), false, true);
            }
            _ => {}
        }
    }

    fn destroyed(
        state: &mut SessionState,
        _client_id: smithay::reexports::wayland_server::backend::ClientId,
        resource: &ExtDataControlSourceV1,
        _data: &ControlSourceData,
    ) {
        state.selection_remove_source(&resource.id(), false, true);
    }
}

impl Dispatch<ExtDataControlOfferV1, OfferData, SessionState> for SessionState {
    fn request(
        state: &mut SessionState,
        _client: &Client,
        offer: &ExtDataControlOfferV1,
        request: ext_data_control_offer_v1::Request,
        _data: &OfferData,
        _dh: &DisplayHandle,
        _data_init: &mut DataInit<'_, SessionState>,
    ) {
        match request {
            ext_data_control_offer_v1::Request::Receive { mime_type, fd } => {
                state.selection_offer_receive(&offer.id(), &mime_type, fd);
            }
            ext_data_control_offer_v1::Request::Destroy => {
                state.selection_remove_offer(&offer.id());
            }
            _ => {}
        }
    }

    fn destroyed(
        state: &mut SessionState,
        _client_id: smithay::reexports::wayland_server::backend::ClientId,
        resource: &ExtDataControlOfferV1,
        data: &OfferData,
    ) {
        state.selection_offer_destroyed(&resource.id(), data.connection);
        state.refresh_selection_offers();
    }
}
