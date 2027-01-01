//! Bounded authority support for `wp_presentation` (v1, stable
//! presentation-time protocol).
//!
//! The global is advertised at version 1. Binding sends `clock_id` with the
//! platform `CLOCK_MONOTONIC` clock identifier (`1` on Linux), matching the
//! timebase used by the authority's presentation and screencopy timestamps.
//! `wp_presentation.feedback(surface, callback)` associates feedback objects
//! with the owning connection's next `wl_surface.commit` on that surface (the
//! same commit-tracking model as frame callbacks). Feedback is delivered only
//! from real presentation-ack evidence: the authority attaches feedback to a
//! commit's `Effect::Committed { seq }` and delivers `sync_output` +
//! `presented` when `Effect::CompleteCallbacks { seq }` fires after the
//! replaceable worker acknowledges that presentation (including a restored
//! frame whose restoration watermark covers the commit). Commit acceptance,
//! frame-callback scheduling, rejection, hidden/unpresented commits, retained
//! locked content and superseded/destroyed content never produce `presented`;
//! pending feedback on those paths is `discarded` before the commit handler
//! returns, or silently dropped on disconnect.
//!
//! Semantics and honest limitations:
//! - `destroy` on `wp_presentation` is a valid no-op: existing feedback objects
//!   stay valid and rebinding works.
//! - `feedback` validates that `surface` is a live `wl_surface` owned by the
//!   requesting connection. The protocol defines no mismatch error code, so an
//!   invalid/dead/foreign surface yields an initialized feedback object that
//!   immediately receives `discarded`.
//! - Outputs bound by the requesting connection are snapshotted at request time
//!   (bounded to `MAX_FEEDBACK_OUTPUTS` instances, covering multiple binds of
//!   the single Pikes output). At completion `sync_output` is sent once for
//!   each snapshotted output that is still alive, before `presented`; a client
//!   with no bound output still receives `presented` without `sync_output`.
//! - `presented` carries one `CLOCK_MONOTONIC` sample taken once per completed
//!   commit sequence shared by every feedback object on that commit. Pikes has
//!   no vertical-blank/refresh model, so `refresh = 0`, `seq_hi = seq_lo = 0`
//!   and `flags = 0` (no vsync/hardware-clock/hardware-completion/zero-copy
//!   claim). `presented` and `discarded` are destructor events; records are
//!   removed before sending and never touched again.
//! - Bounds: at most `MAX_FEEDBACK` (64) live feedback objects session-wide and
//!   `MAX_FEEDBACK_PER_CONNECTION` (16) per connection across pending and
//!   in-flight records. Over-limit requests initialize the feedback object and
//!   immediately send `discarded`; no unbounded queue or state accumulates.
//! - Destroying a `wl_surface` discards its pending and in-flight feedback
//!   (content can no longer be displayed). Client disconnect removes all of
//!   that connection's pending/in-flight feedback silently; other connections
//!   are unaffected. Locked ordinary commits are retained without presentation
//!   by existing code and therefore discard their feedback; lock-surface
//!   commits follow the normal accepted path and are reported only when the
//!   secure lock frame is acknowledged.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use smithay::reexports::wayland_server::backend::ObjectId;
use smithay::reexports::wayland_server::protocol::{wl_callback, wl_output, wl_surface};
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource,
};
use wayland_protocols::wp::presentation_time::server::wp_presentation::{self, WpPresentation};
use wayland_protocols::wp::presentation_time::server::wp_presentation_feedback::{
    self, WpPresentationFeedback,
};

use super::window_identity::client_connection;
use super::{connection_capacity_allowed, SessionState};
use crate::core::{ConnectionId, Effect, SnapshotId, StateError};

pub(super) const PRESENTATION_VERSION: u32 = 1;
/// `CLOCK_MONOTONIC` platform clock identifier (Linux `clockid_t` value 1).
pub(super) const PRESENTATION_CLOCK_ID: u32 = 1;
const MAX_FEEDBACK: usize = 64;
const MAX_FEEDBACK_PER_CONNECTION: usize = 16;
const MAX_FEEDBACK_OUTPUTS: usize = 8;

#[derive(Default)]
pub(crate) struct PresentationState {
    records: Vec<FeedbackRecord>,
    /// Feedback objects initialized during request dispatch that must receive
    /// an immediate `discarded`. Sending a destructor event while the creating
    /// request is still being dispatched is rejected by the Wayland backend,
    /// so the queue is drained once dispatch returns (same event-loop tick).
    immediate_discards: Vec<WpPresentationFeedback>,
}

/// One live `wp_presentation_feedback` object. `seq` is `None` while pending
/// on its surface's next commit and `Some(seq)` once attached to an accepted
/// commit awaiting worker presentation acknowledgement. `delivered` is shared
/// across record clones (pending targets are clonable) so a feedback object
/// receives exactly one `presented`/`discarded` destructor event.
#[derive(Clone)]
pub(crate) struct FeedbackRecord {
    resource: WpPresentationFeedback,
    connection: ConnectionId,
    surface: ObjectId,
    outputs: Vec<wl_output::WlOutput>,
    seq: Option<u64>,
    delivered: Arc<AtomicBool>,
}

connection_owned!(FeedbackRecord);

impl FeedbackRecord {
    fn claim_delivery(&self) -> bool {
        !self.delivered.swap(true, Ordering::AcqRel) && self.resource.is_alive()
    }

    fn discard(&self) {
        if self.claim_delivery() {
            self.resource.discarded();
        }
    }

    fn present(&self, timestamp: (u32, u32, u32)) {
        if !self.claim_delivery() {
            return;
        }
        for output in &self.outputs {
            if output.is_alive() {
                self.resource.sync_output(output);
            }
        }
        let (tv_sec_hi, tv_sec_lo, tv_nsec) = timestamp;
        self.resource.presented(
            tv_sec_hi,
            tv_sec_lo,
            tv_nsec,
            0,
            0,
            0,
            wp_presentation_feedback::Kind::empty(),
        );
    }
}

/// Monotonic timestamp in the shared `CLOCK_MONOTONIC` timebase (split into
/// `wp_presentation`/screencopy `tv_sec_hi`, `tv_sec_lo`, `tv_nsec` fields).
pub(super) fn monotonic_timestamp() -> (u32, u32, u32) {
    let ts = rustix::time::clock_gettime(rustix::time::ClockId::Monotonic);
    let secs = u64::try_from(ts.tv_sec).unwrap_or(0);
    let nsec = u32::try_from(ts.tv_nsec)
        .ok()
        .filter(|n| *n < 1_000_000_000)
        .unwrap_or(0);
    ((secs >> 32) as u32, secs as u32, nsec)
}

pub struct PresentationData {
    connection: ConnectionId,
}

debug_data!(PresentationData => "PresentationData");

authority_global!(WpPresentation, PRESENTATION_VERSION);

impl GlobalDispatch<WpPresentation, (), SessionState> for SessionState {
    fn bind(
        _state: &mut SessionState,
        _dh: &DisplayHandle,
        client: &Client,
        resource: New<WpPresentation>,
        _global_data: &(),
        data_init: &mut DataInit<'_, SessionState>,
    ) {
        let presentation = data_init.init(
            resource,
            PresentationData {
                connection: client_connection(client),
            },
        );
        presentation.clock_id(PRESENTATION_CLOCK_ID);
    }
}

impl Dispatch<WpPresentation, PresentationData, SessionState> for SessionState {
    fn request(
        state: &mut SessionState,
        client: &Client,
        _presentation: &WpPresentation,
        request: wp_presentation::Request,
        data: &PresentationData,
        _dh: &DisplayHandle,
        data_init: &mut DataInit<'_, SessionState>,
    ) {
        match request {
            wp_presentation::Request::Destroy => {}
            wp_presentation::Request::Feedback { surface, callback } => {
                let feedback = data_init.init(callback, ());
                state.presentation_feedback(client, data.connection, &surface, feedback);
            }
            _ => {}
        }
    }
}

impl Dispatch<WpPresentationFeedback, (), SessionState> for SessionState {
    fn request(
        _state: &mut SessionState,
        _client: &Client,
        _feedback: &WpPresentationFeedback,
        _request: <WpPresentationFeedback as Resource>::Request,
        _data: &(),
        _dh: &DisplayHandle,
        _data_init: &mut DataInit<'_, SessionState>,
    ) {
        // wp_presentation_feedback v1 has no client requests and no client
        // destructor: records are owned by authority commit/disconnect paths.
    }
}

impl SessionState {
    fn presentation_feedback(
        &mut self,
        client: &Client,
        connection: ConnectionId,
        surface: &wl_surface::WlSurface,
        feedback: WpPresentationFeedback,
    ) {
        let valid = self
            .client_surface_key(surface, client, connection)
            .is_some()
            && connection_capacity_allowed(
                self.presentation.records.iter(),
                connection,
                MAX_FEEDBACK,
                MAX_FEEDBACK_PER_CONNECTION,
            );
        if !valid {
            self.presentation.immediate_discards.push(feedback);
            return;
        }
        let outputs = self
            .output
            .client_outputs(client)
            .take(MAX_FEEDBACK_OUTPUTS)
            .collect();
        let surface_id = surface.id();
        self.presentation.records.push(FeedbackRecord {
            resource: feedback,
            connection,
            surface: surface_id,
            outputs,
            seq: None,
            delivered: Arc::new(AtomicBool::new(false)),
        });
    }

    pub(super) fn presentation_take_pending(
        &mut self,
        connection: ConnectionId,
        surface: &ObjectId,
    ) -> Vec<FeedbackRecord> {
        let mut taken = Vec::new();
        let mut keep = Vec::new();
        for record in std::mem::take(&mut self.presentation.records) {
            if record.seq.is_none() && record.connection == connection && record.surface == *surface
            {
                taken.push(record);
            } else {
                keep.push(record);
            }
        }
        self.presentation.records = keep;
        taken
    }

    pub(super) fn presentation_discard_all(&mut self, records: Vec<FeedbackRecord>) {
        for record in records {
            record.discard();
        }
    }

    /// Drain feedback objects that could not be discarded synchronously during
    /// their creating request (see `PresentationState::immediate_discards`).
    pub(super) fn presentation_flush_immediate(&mut self) {
        let discards = std::mem::take(&mut self.presentation.immediate_discards);
        for feedback in discards {
            if feedback.is_alive() {
                feedback.discarded();
            }
        }
    }

    /// Attach the surface's pending feedback to a committed sequence. Dead
    /// feedback objects are skipped; the pending vector is always drained.
    pub(super) fn presentation_attach(
        &mut self,
        seq: u64,
        connection: ConnectionId,
        pending: &mut Vec<FeedbackRecord>,
    ) {
        for mut record in std::mem::take(pending) {
            if record.connection == connection
                && !record.delivered.load(Ordering::Acquire)
                && record.resource.is_alive()
            {
                record.seq = Some(seq);
                self.presentation.records.push(record);
            }
        }
    }

    /// Deliver presentation feedback for a sequence whose presentation was
    /// acknowledged by the worker. Every feedback object attached to the same
    /// commit receives the same single clock sample.
    pub(super) fn presentation_complete_seq(&mut self, seq: u64) {
        let mut completed = Vec::new();
        let mut keep = Vec::new();
        for record in std::mem::take(&mut self.presentation.records) {
            if record.seq == Some(seq) {
                completed.push(record);
            } else {
                keep.push(record);
            }
        }
        self.presentation.records = keep;
        if completed.is_empty() {
            return;
        }
        let timestamp = monotonic_timestamp();
        for record in completed {
            record.present(timestamp);
        }
    }

    /// Discard pending and in-flight feedback for a destroyed `wl_surface`
    /// (the content update can no longer be displayed).
    pub(super) fn presentation_surface_gone(
        &mut self,
        connection: ConnectionId,
        surface: &ObjectId,
    ) {
        let mut discarded = Vec::new();
        let mut keep = Vec::new();
        for record in std::mem::take(&mut self.presentation.records) {
            if record.connection == connection && record.surface == *surface {
                discarded.push(record);
            } else {
                keep.push(record);
            }
        }
        self.presentation.records = keep;
        self.presentation_discard_all(discarded);
    }

    /// Drop all presentation feedback for a disconnected connection without
    /// sending events (its protocol objects are gone).
    pub(super) fn forget_presentation_connection(&mut self, connection: ConnectionId) {
        self.presentation
            .records
            .retain(|record| record.connection != connection);
    }

    /// Track a client's frame callbacks and presentation feedback against a
    /// commit effect batch: when the batch allocated a commit sequence, attach
    /// them to that sequence, otherwise complete callbacks and discard
    /// feedback immediately. Empty callback lists are a no-op (never stored).
    pub(super) fn track_commit(
        &mut self,
        effects: &[Effect],
        connection: ConnectionId,
        callbacks: Vec<wl_callback::WlCallback>,
        pending: &mut Vec<FeedbackRecord>,
    ) {
        let Some(seq) = effects.iter().find_map(|effect| match effect {
            Effect::Committed { seq } => Some(*seq),
            _ => None,
        }) else {
            self.complete_callbacks_now(callbacks);
            self.presentation_discard_all(std::mem::take(pending));
            return;
        };
        if !callbacks.is_empty() {
            self.callbacks.insert(seq, (connection, callbacks));
        }
        self.presentation_attach(seq, connection, pending);
    }

    pub(super) fn reject_commit(
        &mut self,
        err: &StateError,
        callbacks: Vec<wl_callback::WlCallback>,
        snapshot: SnapshotId,
        pending: &mut Vec<FeedbackRecord>,
    ) {
        self.note_commit_rejected(err);
        self.set_last_error(format!("commit rejected: {err:?}"));
        self.complete_callbacks_now(callbacks);
        self.presentation_discard_all(std::mem::take(pending));
        self.release_snapshot(snapshot);
    }
}
