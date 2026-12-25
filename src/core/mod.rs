//! Pure session state and deterministic transitions.
//!
//! This module contains no protocol objects, file descriptors, renderer
//! handles, clocks or unsafe code. Every transition from a validated event
//! produces a bounded set of effects; the session authority executes them.
#![deny(unsafe_code)]

pub mod input;
pub mod journal;
pub mod wm;

use std::collections::{BTreeMap, BTreeSet};

/// Fixed headless lab output geometry.
pub const OUTPUT_WIDTH: u32 = 320;
pub const OUTPUT_HEIGHT: u32 = 240;

/// Hard limits. All arithmetic touching client input is checked against these.
pub const MAX_LAYERS: usize = 16;
pub const MAX_SURFACE_DIM: u32 = 4096;
pub const MAX_SNAPSHOT_BYTES: usize = 8 * 1024 * 1024;
/// Aggregate budget over all live authority snapshots, checked before copying
/// or allocating a new snapshot. The default is sized for the headless lab
/// workload; sessions may override it (for example in admission tests).
pub const MAX_AGGREGATE_SNAPSHOT_BYTES: u64 = 64 * 1024 * 1024;
/// Upper bound for the authority-owned snapshot arena byte range (defaults to
/// the aggregate snapshot budget).
pub const MAX_ARENA_BYTES: usize = MAX_AGGREGATE_SNAPSHOT_BYTES as usize;
pub const MAX_MESSAGE_BYTES: usize = 64 * 1024;
pub const MAX_IN_FLIGHT: usize = 64;
pub const MAX_PENDING_CALLBACKS: usize = 128;
pub const MAX_FDS_PER_MESSAGE: usize = 17;

/// Number of replacement worker attempts allowed after the initial worker
/// fails before the authority enters `Degraded`.
pub const MAX_RESTART_ATTEMPTS: u32 = 4;

/// Session epoch identifying one presentation worker generation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WorkerEpoch(pub u64);

/// Per-connection identity assigned by the authority at accept time.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ConnectionId(pub u64);

/// Stable identity of a committed surface: owning connection plus a
/// monotonically increasing per-session surface number.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SurfaceKey {
    pub connection: ConnectionId,
    pub surface: u64,
}

/// Authority-owned snapshot resource identity.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SnapshotId(pub u64);

/// Pixel layouts accepted in the M0 software path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PixelFormat {
    Argb8888,
    Xrgb8888,
}

impl PixelFormat {
    pub fn from_wl(value: u32) -> Option<Self> {
        match value {
            0 => Some(Self::Argb8888),
            1 => Some(Self::Xrgb8888),
            _ => None,
        }
    }

    pub fn to_wl(self) -> u32 {
        match self {
            Self::Argb8888 => 0,
            Self::Xrgb8888 => 1,
        }
    }

    pub fn bytes_per_pixel(self) -> u32 {
        4
    }
}

/// One composited layer described entirely by metadata and resource ids.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layer {
    pub surface: SurfaceKey,
    pub snapshot: SnapshotId,
    pub generation: u64,
    pub width: u32,
    pub height: u32,
    pub x: i32,
    pub y: i32,
    /// Destination tile clip size at `(x, y)` for the minimal WM. For the
    /// unmanaged mode this equals `(width, height)`. The drawn region is the
    /// intersection of the source `(width, height)` and `(tile_width,
    /// tile_height)` at the layer origin, clipped to the output.
    pub tile_width: u32,
    pub tile_height: u32,
    pub format: PixelFormat,
}

impl Layer {
    pub fn validate(&self) -> Result<(), StateError> {
        if self.width == 0 || self.height == 0 {
            return Err(StateError::InvalidGeometry);
        }
        if self.width > MAX_SURFACE_DIM || self.height > MAX_SURFACE_DIM {
            return Err(StateError::InvalidGeometry);
        }
        if self.tile_width == 0
            || self.tile_height == 0
            || self.tile_width > MAX_SURFACE_DIM
            || self.tile_height > MAX_SURFACE_DIM
        {
            return Err(StateError::InvalidGeometry);
        }
        let bytes = (self.width as u64)
            .checked_mul(self.height as u64)
            .and_then(|p| p.checked_mul(self.format.bytes_per_pixel() as u64))
            .ok_or(StateError::InvalidGeometry)?;
        if bytes > MAX_SNAPSHOT_BYTES as u64 {
            return Err(StateError::InvalidGeometry);
        }
        Ok(())
    }
}

/// Explicit lifecycle of the replaceable presentation worker.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkerPhase {
    Starting,
    Running,
    Recovering,
    Degraded,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FailureReason {
    Exit,
    Stall,
    Protocol,
    SpawnFailed,
    WorkerError,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StateError {
    LayerLimit,
    InFlightFull,
    PendingCallbacksFull,
    InvalidGeometry,
    SequenceExhausted,
    EpochExhausted,
}

/// Validated inputs to the deterministic reducer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    AcceptConnection {
        connection: ConnectionId,
    },
    DisconnectConnection {
        connection: ConnectionId,
    },
    Commit {
        layer: Layer,
    },
    RemoveSurface {
        surface: SurfaceKey,
    },
    /// WM-mode commit: update the retained scene layer and the full desired
    /// visible layer set (ordered) in one deterministic transition. When
    /// `callback_pending` is true the committed surface is visible and its
    /// frame callback completes with the presentation of this commit.
    WmCommit {
        layer: Layer,
        visible: Vec<Layer>,
        callback_pending: bool,
    },
    /// WM-mode layout/visibility/workspace transition without a client commit.
    WmSync {
        visible: Vec<Layer>,
    },
    WorkerReady {
        epoch: WorkerEpoch,
    },
    WorkerPresented {
        epoch: WorkerEpoch,
        seq: u64,
    },
    WorkerFailed {
        epoch: WorkerEpoch,
        reason: FailureReason,
    },
}

/// Effects the authority must execute. Effects never carry pixel payloads or
/// protocol handles; the authority resolves snapshot ids and callback objects.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    Committed {
        seq: u64,
    },
    SendPresent {
        seq: u64,
        layer: Layer,
    },
    SendRemove {
        seq: u64,
        surface: SurfaceKey,
    },
    CompleteCallbacks {
        seq: u64,
    },
    ReleaseSnapshot(SnapshotId),
    SendHello {
        epoch: WorkerEpoch,
        seq: u64,
        layers: Vec<Layer>,
    },
    SpawnWorker {
        epoch: WorkerEpoch,
        attempt: u32,
        backoff_ms: u64,
    },
    InvalidateOutput {
        epoch: WorkerEpoch,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InFlight {
    pub snapshot: SnapshotId,
    pub surface: SurfaceKey,
    pub generation: u64,
}

/// In-progress restoration of a restarted worker. `watermark` is the highest
/// sequence allocated before the restoration `Hello` snapshot was captured;
/// only those pending callbacks are satisfied by the restored frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Restoration {
    pub seq: u64,
    pub watermark: u64,
}

/// A commit accepted while restoration was in flight, after the `Hello`
/// snapshot was sent. It is presented once the restored frame completes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PendingPresent {
    pub seq: u64,
    pub layer: Layer,
}

/// Deterministic, single-writer session core.
#[derive(Debug)]
pub struct SessionCore {
    pub epoch: WorkerEpoch,
    pub phase: WorkerPhase,
    pub scene: BTreeMap<SurfaceKey, Layer>,
    /// Subset of `scene` currently presented to the worker (all scene entries
    /// in unmanaged mode; only the current workspace's windows in WM mode).
    pub visible: BTreeSet<SurfaceKey>,
    /// Geometry-only visible layer updates deferred until restoration completes.
    restore_synth: BTreeMap<SurfaceKey, Layer>,
    in_flight: BTreeMap<u64, InFlight>,
    uncompleted: BTreeSet<u64>,
    pending_removes: BTreeSet<u64>,
    restore: Option<Restoration>,
    restore_commits: Vec<PendingPresent>,
    restore_removes: Vec<SurfaceKey>,
    next_seq: u64,
    pub accepted_total: u64,
    pub active: BTreeSet<ConnectionId>,
    pub commits: u64,
    pub presented_seq: u64,
    pub stale_rejected: u64,
    pub duplicates_ignored: u64,
    pub restart_attempts: u32,
    pub consecutive_failures: u32,
    pub last_failure: Option<FailureReason>,
}

impl SessionCore {
    pub fn new(initial_epoch: WorkerEpoch) -> Self {
        Self {
            epoch: initial_epoch,
            phase: WorkerPhase::Starting,
            scene: BTreeMap::new(),
            visible: BTreeSet::new(),
            restore_synth: BTreeMap::new(),
            in_flight: BTreeMap::new(),
            uncompleted: BTreeSet::new(),
            pending_removes: BTreeSet::new(),
            restore: None,
            restore_commits: Vec::new(),
            restore_removes: Vec::new(),
            next_seq: 1,
            accepted_total: 0,
            active: BTreeSet::new(),
            commits: 0,
            presented_seq: 0,
            stale_rejected: 0,
            duplicates_ignored: 0,
            restart_attempts: 0,
            consecutive_failures: 0,
            last_failure: None,
        }
    }

    fn alloc_seq(&mut self) -> Result<u64, StateError> {
        let seq = self.next_seq;
        self.next_seq = seq.checked_add(1).ok_or(StateError::SequenceExhausted)?;
        Ok(seq)
    }

    pub fn in_flight_len(&self) -> usize {
        self.in_flight.len()
    }

    pub fn pending_callbacks(&self) -> usize {
        self.uncompleted.len()
    }

    pub fn restore_in_progress(&self) -> bool {
        self.restore.is_some()
    }

    /// True if `seq` is a currently pending completion for the current epoch:
    /// the active restoration `Hello`, an in-flight presentation, or a removal
    /// acknowledgement. Unknown, duplicate or stale sequences are not pending.
    pub fn awaits_completion(&self, seq: u64) -> bool {
        (self.phase == WorkerPhase::Recovering && self.restore.map(|r| r.seq) == Some(seq))
            || self.in_flight.contains_key(&seq)
            || self.pending_removes.contains(&seq)
    }

    /// Highest sequence covered by the in-progress restoration `Hello`, if any.
    pub fn restore_watermark(&self) -> Option<u64> {
        self.restore.map(|r| r.watermark)
    }

    pub fn pending_removes(&self) -> usize {
        self.pending_removes.len()
    }

    pub fn pending_restore_commits(&self) -> usize {
        self.restore_commits.len()
    }

    /// Snapshots still referenced by the scene, an in-flight use or an
    /// intervening commit waiting to be presented after restoration.
    pub fn live_snapshots(&self) -> BTreeSet<SnapshotId> {
        let mut live: BTreeSet<SnapshotId> = self.scene.values().map(|l| l.snapshot).collect();
        live.extend(self.in_flight.values().map(|u| u.snapshot));
        live.extend(self.restore_commits.iter().map(|p| p.layer.snapshot));
        live.extend(self.restore_synth.values().map(|l| l.snapshot));
        live
    }

    fn snapshot_referenced(&self, snapshot: SnapshotId) -> bool {
        self.scene.values().any(|l| l.snapshot == snapshot)
            || self.in_flight.values().any(|u| u.snapshot == snapshot)
            || self
                .restore_commits
                .iter()
                .any(|p| p.layer.snapshot == snapshot)
            || self.restore_synth.values().any(|l| l.snapshot == snapshot)
    }

    /// Deterministic, bounded backoff for replacement workers.
    pub fn backoff_ms(attempt: u32) -> u64 {
        match attempt {
            0 | 1 => 0,
            2 => 25,
            3 => 50,
            4 => 100,
            _ => 200,
        }
    }

    pub fn reduce(&mut self, event: Event) -> Result<Vec<Effect>, StateError> {
        let mut effects = Vec::new();
        match event {
            Event::AcceptConnection { connection } => {
                self.accepted_total = self
                    .accepted_total
                    .checked_add(1)
                    .ok_or(StateError::SequenceExhausted)?;
                self.active.insert(connection);
            }
            Event::DisconnectConnection { connection } => {
                self.active.remove(&connection);
            }
            Event::Commit { layer } => {
                layer.validate()?;
                if !self.scene.contains_key(&layer.surface) && self.scene.len() >= MAX_LAYERS {
                    return Err(StateError::LayerLimit);
                }
                let restoring = self.restore.is_some();
                if (self.phase == WorkerPhase::Running || restoring)
                    && self.in_flight.len() + self.restore_commits.len() >= MAX_IN_FLIGHT
                {
                    return Err(StateError::InFlightFull);
                }
                if self.uncompleted.len() >= MAX_PENDING_CALLBACKS {
                    return Err(StateError::PendingCallbacksFull);
                }
                let seq = self.alloc_seq()?;
                let old = self.scene.insert(layer.surface, layer);
                self.visible.insert(layer.surface);
                self.commits += 1;
                self.uncompleted.insert(seq);
                effects.push(Effect::Committed { seq });
                if self.phase == WorkerPhase::Running {
                    self.in_flight.insert(
                        seq,
                        InFlight {
                            snapshot: layer.snapshot,
                            surface: layer.surface,
                            generation: layer.generation,
                        },
                    );
                    effects.push(Effect::SendPresent { seq, layer });
                } else if restoring {
                    // The restoration Hello already captured an earlier scene
                    // and watermark. This commit is not in that frame; keep it
                    // queued and present it only after restoration completes.
                    self.restore_commits.push(PendingPresent { seq, layer });
                    self.restore_removes.retain(|s| *s != layer.surface);
                }
                if let Some(old) = old {
                    if old.snapshot != layer.snapshot && !self.snapshot_referenced(old.snapshot) {
                        effects.push(Effect::ReleaseSnapshot(old.snapshot));
                    }
                }
            }
            Event::RemoveSurface { surface } => {
                let was_visible = self.visible.remove(&surface);
                self.restore_synth.remove(&surface);
                if let Some(old) = self.scene.remove(&surface) {
                    if was_visible {
                        if self.phase == WorkerPhase::Running {
                            let seq = self.alloc_seq()?;
                            self.pending_removes.insert(seq);
                            effects.push(Effect::SendRemove { seq, surface });
                        } else if self.restore.is_some() && !self.restore_removes.contains(&surface)
                        {
                            self.restore_removes.push(surface);
                        }
                    }
                    if !self.snapshot_referenced(old.snapshot) {
                        effects.push(Effect::ReleaseSnapshot(old.snapshot));
                    }
                }
            }
            Event::WmCommit {
                layer,
                visible,
                callback_pending,
            } => {
                layer.validate()?;
                if !self.scene.contains_key(&layer.surface) && self.scene.len() >= MAX_LAYERS {
                    return Err(StateError::LayerLimit);
                }
                let effects = self.apply_wm_visible(visible, Some((layer, callback_pending)))?;
                return Ok(effects);
            }
            Event::WmSync { visible } => {
                let effects = self.apply_wm_visible(visible, None)?;
                return Ok(effects);
            }
            Event::WorkerReady { epoch } => {
                if epoch != self.epoch {
                    self.stale_rejected += 1;
                    return Ok(effects);
                }
                if matches!(self.phase, WorkerPhase::Starting | WorkerPhase::Recovering) {
                    // A fresh Hello supersedes any earlier restoration capture;
                    // queued intervening commits are now part of the scene.
                    let superseded: BTreeSet<SnapshotId> = self
                        .restore_commits
                        .iter()
                        .map(|p| p.layer.snapshot)
                        .collect();
                    self.restore_commits.clear();
                    self.restore_removes.clear();
                    self.restore_synth.clear();
                    self.pending_removes.clear();
                    let watermark = self.next_seq.saturating_sub(1);
                    let seq = self.alloc_seq()?;
                    self.restore = Some(Restoration { seq, watermark });
                    self.phase = WorkerPhase::Recovering;
                    let layers: Vec<Layer> = self
                        .scene
                        .iter()
                        .filter(|(surface, _)| self.visible.contains(surface))
                        .map(|(_, layer)| *layer)
                        .collect();
                    effects.push(Effect::SendHello { epoch, seq, layers });
                    for snapshot in superseded {
                        if !self.snapshot_referenced(snapshot) {
                            effects.push(Effect::ReleaseSnapshot(snapshot));
                        }
                    }
                }
            }
            Event::WorkerPresented { epoch, seq } => {
                if epoch != self.epoch {
                    self.stale_rejected += 1;
                    return Ok(effects);
                }
                let active_restore = self
                    .restore
                    .filter(|r| r.seq == seq && self.phase == WorkerPhase::Recovering);
                if let Some(restoration) = active_restore {
                    self.restore = None;
                    self.phase = WorkerPhase::Running;
                    self.consecutive_failures = 0;
                    self.presented_seq = self.presented_seq.max(seq);
                    // Only commits covered by the restoration Hello's watermark
                    // are satisfied by the restored frame.
                    let covered: Vec<u64> = self
                        .uncompleted
                        .range(..=restoration.watermark)
                        .copied()
                        .collect();
                    for pending_seq in covered {
                        self.uncompleted.remove(&pending_seq);
                        effects.push(Effect::CompleteCallbacks { seq: pending_seq });
                    }
                    // Intervening commits are presented after the restored
                    // frame, keeping their callbacks pending until then.
                    let pending = std::mem::take(&mut self.restore_commits);
                    for PendingPresent { seq: pseq, layer } in pending {
                        self.in_flight.insert(
                            pseq,
                            InFlight {
                                snapshot: layer.snapshot,
                                surface: layer.surface,
                                generation: layer.generation,
                            },
                        );
                        effects.push(Effect::SendPresent { seq: pseq, layer });
                    }
                    // WM geometry-only updates deferred during restoration are
                    // sent after queued commit presents and before removals.
                    let synth = std::mem::take(&mut self.restore_synth);
                    for (surface, layer) in synth {
                        if self.visible.contains(&surface)
                            && self.scene.get(&surface) == Some(&layer)
                        {
                            let sseq = self.alloc_seq()?;
                            self.in_flight.insert(
                                sseq,
                                InFlight {
                                    snapshot: layer.snapshot,
                                    surface: layer.surface,
                                    generation: layer.generation,
                                },
                            );
                            effects.push(Effect::SendPresent { seq: sseq, layer });
                        }
                    }
                    // Removals observed during restoration are reconciled
                    // against the current visible set after pending presents.
                    let removes = std::mem::take(&mut self.restore_removes);
                    for surface in removes {
                        if !self.visible.contains(&surface) {
                            let rseq = self.alloc_seq()?;
                            self.pending_removes.insert(rseq);
                            effects.push(Effect::SendRemove { seq: rseq, surface });
                        }
                    }
                } else if let Some(use_) = self.in_flight.remove(&seq) {
                    self.uncompleted.remove(&seq);
                    self.presented_seq = self.presented_seq.max(seq);
                    effects.push(Effect::CompleteCallbacks { seq });
                    if !self.snapshot_referenced(use_.snapshot) {
                        effects.push(Effect::ReleaseSnapshot(use_.snapshot));
                    }
                } else if self.pending_removes.remove(&seq) {
                    // Removal acknowledgement; no callback is associated with it.
                    // It still advances the worker acknowledgement watermark.
                    self.presented_seq = self.presented_seq.max(seq);
                } else {
                    // Duplicate, unknown or out-of-order completion: idempotent.
                    self.duplicates_ignored += 1;
                }
            }
            Event::WorkerFailed { epoch, reason } => {
                if epoch != self.epoch {
                    self.stale_rejected += 1;
                    return Ok(effects);
                }
                self.last_failure = Some(reason);
                self.restore = None;
                let old_in_flight: Vec<InFlight> = self.in_flight.values().copied().collect();
                let old_pending: Vec<PendingPresent> = std::mem::take(&mut self.restore_commits);
                let old_synth: Vec<Layer> = std::mem::take(&mut self.restore_synth)
                    .into_values()
                    .collect();
                self.restore_removes.clear();
                self.pending_removes.clear();
                self.in_flight.clear();
                // Scene snapshots stay alive for restoration; retired uses are
                // released once nothing else references them.
                let mut releasable = BTreeSet::new();
                for snapshot in old_in_flight
                    .iter()
                    .map(|u| u.snapshot)
                    .chain(old_pending.iter().map(|p| p.layer.snapshot))
                    .chain(old_synth.iter().map(|l| l.snapshot))
                {
                    if !self.snapshot_referenced(snapshot) {
                        releasable.insert(snapshot);
                    }
                }
                let new_epoch = match self.epoch.0.checked_add(1) {
                    Some(next) => WorkerEpoch(next),
                    None => {
                        self.phase = WorkerPhase::Degraded;
                        effects.push(Effect::InvalidateOutput { epoch: self.epoch });
                        return Ok(effects);
                    }
                };
                self.epoch = new_epoch;
                self.consecutive_failures = self.consecutive_failures.saturating_add(1);
                effects.push(Effect::InvalidateOutput { epoch: new_epoch });
                if self.consecutive_failures > MAX_RESTART_ATTEMPTS {
                    self.phase = WorkerPhase::Degraded;
                } else {
                    self.phase = WorkerPhase::Recovering;
                    self.restart_attempts = self.restart_attempts.saturating_add(1);
                    effects.push(Effect::SpawnWorker {
                        epoch: new_epoch,
                        attempt: self.consecutive_failures,
                        backoff_ms: Self::backoff_ms(self.consecutive_failures),
                    });
                }
                for snapshot in releasable {
                    effects.push(Effect::ReleaseSnapshot(snapshot));
                }
            }
        }
        Ok(effects)
    }

    /// Shared WM visibility/geometry transition. `desired` is the complete
    /// ordered visible layer set for the current workspace; `commit` is an
    /// optional client commit to insert into the retained scene (with whether
    /// its frame callback is pending). Scene entries not in `desired` remain
    /// retained (hidden workspace) until an explicit `RemoveSurface`.
    fn apply_wm_visible(
        &mut self,
        desired: Vec<Layer>,
        commit: Option<(Layer, bool)>,
    ) -> Result<Vec<Effect>, StateError> {
        let mut effects = Vec::new();
        if desired.len() > MAX_LAYERS {
            return Err(StateError::LayerLimit);
        }
        let commit_layer = commit.as_ref().map(|(layer, _)| *layer);
        let callback_pending = commit.as_ref().is_some_and(|(_, pending)| *pending);
        if let Some(layer) = commit_layer {
            layer.validate()?;
            if !self.scene.contains_key(&layer.surface) && self.scene.len() >= MAX_LAYERS {
                return Err(StateError::LayerLimit);
            }
            if callback_pending && !desired.iter().any(|l| l.surface == layer.surface) {
                return Err(StateError::InvalidGeometry);
            }
        }
        let mut desired_keys = BTreeSet::new();
        for layer in &desired {
            layer.validate()?;
            if !desired_keys.insert(layer.surface) {
                return Err(StateError::InvalidGeometry);
            }
            let reference = match commit_layer {
                Some(commit_layer) if commit_layer.surface == layer.surface => commit_layer,
                _ => self
                    .scene
                    .get(&layer.surface)
                    .copied()
                    .ok_or(StateError::InvalidGeometry)?,
            };
            if reference.snapshot != layer.snapshot
                || reference.width != layer.width
                || reference.height != layer.height
                || reference.generation != layer.generation
                || reference.format != layer.format
            {
                return Err(StateError::InvalidGeometry);
            }
        }
        let old_layers: BTreeMap<SurfaceKey, Layer> = self
            .visible
            .iter()
            .filter_map(|key| self.scene.get(key).map(|layer| (*key, *layer)))
            .collect();
        let removed: Vec<SurfaceKey> = old_layers
            .keys()
            .filter(|key| !desired_keys.contains(key))
            .copied()
            .collect();
        let commit_surface = commit_layer.map(|layer| layer.surface);
        let need_present: Vec<Layer> = desired
            .iter()
            .filter(|layer| {
                if Some(layer.surface) == commit_surface {
                    return true;
                }
                old_layers.get(&layer.surface) != Some(*layer)
            })
            .copied()
            .collect();
        let commit_visible =
            commit_layer.is_some_and(|layer| desired_keys.contains(&layer.surface));
        if callback_pending && self.uncompleted.len() >= MAX_PENDING_CALLBACKS {
            return Err(StateError::PendingCallbacksFull);
        }
        match self.phase {
            WorkerPhase::Running => {
                if self.in_flight.len() + need_present.len() > MAX_IN_FLIGHT {
                    return Err(StateError::InFlightFull);
                }
            }
            WorkerPhase::Recovering => {
                if self.restore.is_some()
                    && commit_visible
                    && self.in_flight.len() + self.restore_commits.len() >= MAX_IN_FLIGHT
                {
                    return Err(StateError::InFlightFull);
                }
            }
            WorkerPhase::Starting | WorkerPhase::Degraded => {}
        }
        let mut release_snapshot = None;
        if let Some(layer) = commit_layer {
            let old = self.scene.insert(layer.surface, layer);
            self.commits = self.commits.saturating_add(1);
            self.restore_synth.remove(&layer.surface);
            if let Some(old) = old {
                if old.snapshot != layer.snapshot && !self.snapshot_referenced(old.snapshot) {
                    release_snapshot = Some(old.snapshot);
                }
            }
        }
        for layer in &desired {
            self.scene.insert(layer.surface, *layer);
        }
        self.visible = desired_keys;
        let restoring = self.restore.is_some();
        match self.phase {
            WorkerPhase::Running => {
                for layer in &need_present {
                    let seq = self.alloc_seq()?;
                    if callback_pending && Some(layer.surface) == commit_surface {
                        self.uncompleted.insert(seq);
                        effects.push(Effect::Committed { seq });
                    }
                    self.in_flight.insert(
                        seq,
                        InFlight {
                            snapshot: layer.snapshot,
                            surface: layer.surface,
                            generation: layer.generation,
                        },
                    );
                    effects.push(Effect::SendPresent { seq, layer: *layer });
                }
                for surface in &removed {
                    let seq = self.alloc_seq()?;
                    self.pending_removes.insert(seq);
                    effects.push(Effect::SendRemove {
                        seq,
                        surface: *surface,
                    });
                }
            }
            WorkerPhase::Starting | WorkerPhase::Degraded => {
                if callback_pending && commit_visible {
                    let seq = self.alloc_seq()?;
                    self.uncompleted.insert(seq);
                    effects.push(Effect::Committed { seq });
                }
            }
            WorkerPhase::Recovering => {
                if restoring {
                    if let Some(layer) = commit_layer.filter(|_| commit_visible) {
                        let seq = self.alloc_seq()?;
                        if callback_pending {
                            self.uncompleted.insert(seq);
                            effects.push(Effect::Committed { seq });
                        }
                        self.restore_commits.push(PendingPresent { seq, layer });
                        self.restore_synth.remove(&layer.surface);
                        self.restore_removes.retain(|s| *s != layer.surface);
                    }
                    for layer in &need_present {
                        if commit_visible && Some(layer.surface) == commit_surface {
                            continue;
                        }
                        self.restore_synth.insert(layer.surface, *layer);
                        self.restore_removes.retain(|s| *s != layer.surface);
                    }
                    for surface in &removed {
                        self.restore_synth.remove(surface);
                        if !self.restore_removes.contains(surface) {
                            self.restore_removes.push(*surface);
                        }
                    }
                } else if callback_pending && commit_visible {
                    let seq = self.alloc_seq()?;
                    self.uncompleted.insert(seq);
                    effects.push(Effect::Committed { seq });
                }
            }
        }
        if let Some(snapshot) = release_snapshot {
            effects.push(Effect::ReleaseSnapshot(snapshot));
        }
        Ok(effects)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn conn(id: u64) -> ConnectionId {
        ConnectionId(id)
    }

    fn layer(surface: u64, snapshot: u64, generation: u64) -> Layer {
        Layer {
            surface: SurfaceKey {
                connection: conn(1),
                surface,
            },
            snapshot: SnapshotId(snapshot),
            generation,
            width: 16,
            height: 16,
            x: 0,
            y: 0,
            tile_width: 16,
            tile_height: 16,
            format: PixelFormat::Xrgb8888,
        }
    }

    fn ready_and_restore(core: &mut SessionCore) -> Vec<Effect> {
        let epoch = core.epoch;
        let mut effects = core.reduce(Event::WorkerReady { epoch }).unwrap();
        let seq = effects
            .iter()
            .find_map(|e| match e {
                Effect::SendHello { seq, .. } => Some(*seq),
                _ => None,
            })
            .expect("hello");
        effects.extend(core.reduce(Event::WorkerPresented { epoch, seq }).unwrap());
        effects
    }

    #[test]
    fn commit_presents_and_completes_once() {
        let mut core = SessionCore::new(WorkerEpoch(1));
        ready_and_restore(&mut core);
        assert_eq!(core.phase, WorkerPhase::Running);

        let effects = core
            .reduce(Event::Commit {
                layer: layer(1, 10, 1),
            })
            .unwrap();
        let seq = effects
            .iter()
            .find_map(|e| match e {
                Effect::Committed { seq } => Some(*seq),
                _ => None,
            })
            .unwrap();
        assert!(effects.contains(&Effect::SendPresent {
            seq,
            layer: layer(1, 10, 1)
        }));

        let effects = core
            .reduce(Event::WorkerPresented {
                epoch: WorkerEpoch(1),
                seq,
            })
            .unwrap();
        assert_eq!(effects, vec![Effect::CompleteCallbacks { seq }]);
        // Duplicate completion is ignored.
        let effects = core
            .reduce(Event::WorkerPresented {
                epoch: WorkerEpoch(1),
                seq,
            })
            .unwrap();
        assert!(effects.is_empty());
        assert_eq!(core.duplicates_ignored, 1);
    }

    #[test]
    fn snapshot_survives_worker_failure_and_new_commit_releases_it() {
        let mut core = SessionCore::new(WorkerEpoch(1));
        ready_and_restore(&mut core);
        core.reduce(Event::Commit {
            layer: layer(1, 10, 1),
        })
        .unwrap();
        // Worker dies while idle: scene snapshot 10 must be released by nobody.
        let effects = core
            .reduce(Event::WorkerFailed {
                epoch: WorkerEpoch(1),
                reason: FailureReason::Exit,
            })
            .unwrap();
        assert!(!effects
            .iter()
            .any(|e| matches!(e, Effect::ReleaseSnapshot(SnapshotId(10)))));
        assert_eq!(core.epoch, WorkerEpoch(2));
        let effects = ready_and_restore(&mut core);
        let hello_layers = effects
            .iter()
            .find_map(|e| match e {
                Effect::SendHello { layers, .. } => Some(layers.clone()),
                _ => None,
            })
            .unwrap();
        assert_eq!(hello_layers, vec![layer(1, 10, 1)]);

        // New commit replaces layer; snapshot 10 has no remaining scene or
        // in-flight reference after the failed epoch's uses were discarded, so
        // the new commit releases it while snapshot 11 becomes current.
        let effects = core
            .reduce(Event::Commit {
                layer: layer(1, 11, 2),
            })
            .unwrap();
        let seq = effects
            .iter()
            .find_map(|e| match e {
                Effect::Committed { seq } => Some(*seq),
                _ => None,
            })
            .unwrap();
        assert!(effects.contains(&Effect::ReleaseSnapshot(SnapshotId(10))));
        let effects = core
            .reduce(Event::WorkerPresented {
                epoch: WorkerEpoch(2),
                seq,
            })
            .unwrap();
        assert!(effects.contains(&Effect::CompleteCallbacks { seq }));
        assert!(!effects.contains(&Effect::ReleaseSnapshot(SnapshotId(11))));
    }

    #[test]
    fn stale_epoch_completion_is_rejected_without_effects() {
        let mut core = SessionCore::new(WorkerEpoch(2));
        ready_and_restore(&mut core);
        let effects = core
            .reduce(Event::WorkerPresented {
                epoch: WorkerEpoch(1),
                seq: 1,
            })
            .unwrap();
        assert!(effects.is_empty());
        assert_eq!(core.stale_rejected, 1);
    }

    #[test]
    fn callbacks_deferred_across_failure_complete_after_restore() {
        let mut core = SessionCore::new(WorkerEpoch(1));
        ready_and_restore(&mut core);
        let effects = core
            .reduce(Event::Commit {
                layer: layer(1, 10, 1),
            })
            .unwrap();
        let seq = effects
            .iter()
            .find_map(|e| match e {
                Effect::Committed { seq } => Some(*seq),
                _ => None,
            })
            .unwrap();
        let effects = core
            .reduce(Event::WorkerFailed {
                epoch: WorkerEpoch(1),
                reason: FailureReason::Exit,
            })
            .unwrap();
        assert!(effects.contains(&Effect::SpawnWorker {
            epoch: WorkerEpoch(2),
            attempt: 1,
            backoff_ms: 0
        }));
        let effects = ready_and_restore(&mut core);
        assert!(effects.contains(&Effect::CompleteCallbacks { seq }));
        assert_eq!(core.phase, WorkerPhase::Running);
    }

    #[test]
    fn commit_during_restore_is_presented_only_after_watermark_callbacks() {
        let mut core = SessionCore::new(WorkerEpoch(1));
        let epoch = core.epoch;
        // Frame A commits while the first worker is starting; the Hello captures
        // A and its callback at watermark = seq(A).
        let effects = core
            .reduce(Event::Commit {
                layer: layer(1, 10, 1),
            })
            .unwrap();
        let seq_a = effects
            .iter()
            .find_map(|e| match e {
                Effect::Committed { seq } => Some(*seq),
                _ => None,
            })
            .unwrap();
        let effects = core.reduce(Event::WorkerReady { epoch }).unwrap();
        let hello_seq = effects
            .iter()
            .find_map(|e| match e {
                Effect::SendHello { seq, layers, .. } => {
                    assert_eq!(layers, &vec![layer(1, 10, 1)]);
                    Some(*seq)
                }
                _ => None,
            })
            .expect("hello");
        assert_eq!(core.restore_watermark(), Some(seq_a));

        // Frame B arrives after the Hello was sent, while restoration is in flight.
        let effects = core
            .reduce(Event::Commit {
                layer: layer(1, 11, 2),
            })
            .unwrap();
        let seq_b = effects
            .iter()
            .find_map(|e| match e {
                Effect::Committed { seq } => Some(*seq),
                _ => None,
            })
            .unwrap();
        assert!(
            !effects
                .iter()
                .any(|e| matches!(e, Effect::SendPresent { .. })),
            "intervening commit must wait for restoration"
        );
        assert!(!effects
            .iter()
            .any(|e| matches!(e, Effect::CompleteCallbacks { .. })));
        assert_eq!(core.pending_restore_commits(), 1);

        // The restored frame (A) satisfies only the watermark callback. B is
        // queued for presentation and its callback stays pending.
        let effects = core
            .reduce(Event::WorkerPresented {
                epoch,
                seq: hello_seq,
            })
            .unwrap();
        assert!(effects.contains(&Effect::CompleteCallbacks { seq: seq_a }));
        assert!(!effects.contains(&Effect::CompleteCallbacks { seq: seq_b }));
        assert!(effects.contains(&Effect::SendPresent {
            seq: seq_b,
            layer: layer(1, 11, 2),
        }));
        assert_eq!(core.phase, WorkerPhase::Running);
        assert_eq!(core.in_flight_len(), 1);
        assert_eq!(core.pending_callbacks(), 1);

        // B completes once its own presentation is reported, not before.
        let effects = core
            .reduce(Event::WorkerPresented { epoch, seq: seq_b })
            .unwrap();
        assert_eq!(effects, vec![Effect::CompleteCallbacks { seq: seq_b }]);
        assert_eq!(core.in_flight_len(), 0);
        assert_eq!(core.pending_callbacks(), 0);
    }

    #[test]
    fn remove_during_restore_is_reconciled_after_restore() {
        let mut core = SessionCore::new(WorkerEpoch(1));
        let epoch = core.epoch;
        let surface = SurfaceKey {
            connection: conn(1),
            surface: 1,
        };
        core.reduce(Event::Commit {
            layer: layer(1, 10, 1),
        })
        .unwrap();
        let effects = core.reduce(Event::WorkerReady { epoch }).unwrap();
        let hello_seq = effects
            .iter()
            .find_map(|e| match e {
                Effect::SendHello { seq, .. } => Some(*seq),
                _ => None,
            })
            .expect("hello");

        // Surface disappears while the Hello restore is in flight.
        let effects = core.reduce(Event::RemoveSurface { surface }).unwrap();
        assert!(
            !effects
                .iter()
                .any(|e| matches!(e, Effect::SendRemove { .. })),
            "remove waits for restoration"
        );

        // Restore completion reconciles the removal against the current scene.
        let effects = core
            .reduce(Event::WorkerPresented {
                epoch,
                seq: hello_seq,
            })
            .unwrap();
        assert!(effects
            .iter()
            .any(|e| matches!(e, Effect::CompleteCallbacks { .. })));
        let remove_seq = effects
            .iter()
            .find_map(|e| match e {
                Effect::SendRemove { seq, surface: s } => {
                    assert_eq!(*s, surface);
                    Some(*seq)
                }
                _ => None,
            })
            .expect("send remove");
        assert_eq!(core.pending_removes(), 1);

        let effects = core
            .reduce(Event::WorkerPresented {
                epoch,
                seq: remove_seq,
            })
            .unwrap();
        assert!(effects.is_empty());
        assert_eq!(
            core.duplicates_ignored, 0,
            "removal acknowledgement is not a duplicate"
        );
        assert_eq!(core.pending_removes(), 0);
    }

    #[test]
    fn fresh_hello_supersedes_queued_restore_commits() {
        let mut core = SessionCore::new(WorkerEpoch(1));
        let epoch = core.epoch;
        core.reduce(Event::Commit {
            layer: layer(1, 10, 1),
        })
        .unwrap();
        core.reduce(Event::WorkerReady { epoch }).unwrap();
        let effects = core
            .reduce(Event::Commit {
                layer: layer(1, 11, 2),
            })
            .unwrap();
        assert!(effects
            .iter()
            .any(|e| matches!(e, Effect::ReleaseSnapshot(SnapshotId(10)))));
        // A second Ready supersedes the earlier capture with the current scene.
        let effects = core.reduce(Event::WorkerReady { epoch }).unwrap();
        let hello_layers = effects
            .iter()
            .find_map(|e| match e {
                Effect::SendHello { layers, .. } => Some(layers.clone()),
                _ => None,
            })
            .expect("hello");
        assert_eq!(hello_layers, vec![layer(1, 11, 2)]);
        assert_eq!(core.pending_restore_commits(), 0);
        assert!(!effects
            .iter()
            .any(|e| matches!(e, Effect::ReleaseSnapshot(SnapshotId(11)))));
    }

    #[test]
    fn crash_loop_caps_restarts_and_degrades() {
        let mut core = SessionCore::new(WorkerEpoch(1));
        let mut restarts = 0;
        for _ in 0..10 {
            let epoch = core.epoch;
            let effects = core
                .reduce(Event::WorkerFailed {
                    epoch,
                    reason: FailureReason::SpawnFailed,
                })
                .unwrap();
            if effects
                .iter()
                .any(|e| matches!(e, Effect::SpawnWorker { .. }))
            {
                restarts += 1;
            }
            if core.phase == WorkerPhase::Degraded {
                break;
            }
        }
        assert_eq!(core.phase, WorkerPhase::Degraded);
        assert_eq!(restarts, MAX_RESTART_ATTEMPTS);
        assert_eq!(core.consecutive_failures, MAX_RESTART_ATTEMPTS + 1);
    }

    #[test]
    fn remove_surface_releases_its_snapshot_when_unused() {
        let mut core = SessionCore::new(WorkerEpoch(1));
        ready_and_restore(&mut core);
        core.reduce(Event::Commit {
            layer: layer(1, 10, 1),
        })
        .unwrap();
        let effects = core
            .reduce(Event::RemoveSurface {
                surface: SurfaceKey {
                    connection: conn(1),
                    surface: 1,
                },
            })
            .unwrap();
        assert!(effects
            .iter()
            .any(|e| matches!(e, Effect::SendRemove { .. })));
        // Snapshot is still referenced by the in-flight present.
        assert!(!effects
            .iter()
            .any(|e| matches!(e, Effect::ReleaseSnapshot(SnapshotId(10)))));
    }

    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = self.0;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            z ^ (z >> 31)
        }

        fn below(&mut self, n: u64) -> u64 {
            self.next() % n
        }
    }

    #[test]
    fn wm_visibility_retains_hidden_layers_and_sends_only_visible_on_restore() {
        let mut core = SessionCore::new(WorkerEpoch(1));
        ready_and_restore(&mut core);
        let a = layer(1, 10, 1);
        let b = layer(2, 20, 1);

        // Commit a visible, then b hidden on another workspace: only a is sent.
        let effects = core
            .reduce(Event::WmCommit {
                layer: a,
                visible: vec![a],
                callback_pending: false,
            })
            .unwrap();
        assert!(effects
            .iter()
            .any(|e| matches!(e, Effect::SendPresent { layer, .. } if layer.surface == a.surface)));
        let effects = core
            .reduce(Event::WmCommit {
                layer: b,
                visible: vec![a],
                callback_pending: false,
            })
            .unwrap();
        assert!(!effects
            .iter()
            .any(|e| matches!(e, Effect::SendPresent { .. } | Effect::SendRemove { .. })));
        assert_eq!(core.scene.len(), 2);
        assert!(!core.visible.contains(&b.surface));

        // Workspace switch: a removed from the worker scene while retained in
        // the authority scene; b presented from its retained snapshot.
        let effects = core.reduce(Event::WmSync { visible: vec![b] }).unwrap();
        assert!(effects
            .iter()
            .any(|e| matches!(e, Effect::SendRemove { surface, .. } if *surface == a.surface)));
        assert!(effects
            .iter()
            .any(|e| matches!(e, Effect::SendPresent { layer, .. } if layer.surface == b.surface)));
        assert!(core.scene.contains_key(&a.surface));

        // Recovery Hello sends only the currently visible workspace layer.
        let effects = core
            .reduce(Event::WorkerFailed {
                epoch: WorkerEpoch(1),
                reason: FailureReason::Exit,
            })
            .unwrap();
        assert!(effects
            .iter()
            .any(|e| matches!(e, Effect::SpawnWorker { epoch, .. } if *epoch == WorkerEpoch(2))));
        let effects = core
            .reduce(Event::WorkerReady {
                epoch: WorkerEpoch(2),
            })
            .unwrap();
        let hello = effects
            .iter()
            .find_map(|e| match e {
                Effect::SendHello { layers, .. } => Some(layers.clone()),
                _ => None,
            })
            .expect("hello");
        assert_eq!(hello, vec![b]);
        // Hidden a's snapshot remains retained in the authority scene.
        assert!(core.scene.contains_key(&a.surface));
        assert_eq!(core.scene.get(&a.surface).copied(), Some(a));
    }

    #[test]
    fn seeded_event_streams_preserve_reducer_invariants() {
        for seed in 1u64..=32 {
            let mut rng = Rng(seed.wrapping_mul(0xD1B5_4A32_D192_ED03));
            let mut core = SessionCore::new(WorkerEpoch(1));
            let mut next_snapshot = 1u64;
            let mut max_snapshot_ever = 0u64;
            let mut committed_seqs: Vec<u64> = Vec::new();
            let mut restore_seq: Option<u64> = None;
            let mut model_in_flight: BTreeSet<u64> = BTreeSet::new();
            let mut model_uncompleted: BTreeSet<u64> = BTreeSet::new();
            let mut completed: BTreeSet<u64> = BTreeSet::new();
            let mut released: BTreeSet<SnapshotId> = BTreeSet::new();

            for step in 0..400u64 {
                let epoch_before = core.epoch;
                let phase_before = core.phase;
                let stale_before = core.stale_rejected;
                let kind = rng.below(10);
                let event = match kind {
                    0 | 1 => Event::AcceptConnection {
                        connection: conn(rng.below(5) + 1),
                    },
                    2 => Event::DisconnectConnection {
                        connection: conn(rng.below(5) + 1),
                    },
                    3..=5 => {
                        let snapshot_id = next_snapshot;
                        next_snapshot += 1;
                        max_snapshot_ever = snapshot_id;
                        let width = match rng.below(12) {
                            0 => 0,
                            1 => 5000,
                            2 => 4096,
                            _ => (rng.below(64) + 1) as u32,
                        };
                        let height = if width == 4096 {
                            4096
                        } else {
                            (rng.below(64) + 1) as u32
                        };
                        Event::Commit {
                            layer: Layer {
                                surface: SurfaceKey {
                                    connection: conn(rng.below(5) + 1),
                                    surface: rng.below(4) + 1,
                                },
                                snapshot: SnapshotId(snapshot_id),
                                generation: rng.below(5) + 1,
                                width,
                                height,
                                x: (rng.below(21) as i32) - 10,
                                y: (rng.below(21) as i32) - 10,
                                tile_width: width,
                                tile_height: height,
                                format: if rng.below(2) == 0 {
                                    PixelFormat::Xrgb8888
                                } else {
                                    PixelFormat::Argb8888
                                },
                            },
                        }
                    }
                    6 => {
                        let epoch = if rng.below(6) == 0 {
                            WorkerEpoch(epoch_before.0.wrapping_add(rng.below(3) + 1))
                        } else {
                            epoch_before
                        };
                        Event::WorkerReady { epoch }
                    }
                    7 | 8 if core.phase != WorkerPhase::Degraded => {
                        let stale = rng.below(7) == 0;
                        let epoch = if stale {
                            WorkerEpoch(epoch_before.0.wrapping_add(1))
                        } else {
                            epoch_before
                        };
                        let seq = if stale {
                            if committed_seqs.is_empty() {
                                1
                            } else {
                                committed_seqs[rng.below(committed_seqs.len() as u64) as usize]
                            }
                        } else if let Some(seq) = restore_seq.take() {
                            seq
                        } else if rng.below(3) == 0 || committed_seqs.is_empty() {
                            rng.below(200) + 1
                        } else {
                            committed_seqs[rng.below(committed_seqs.len() as u64) as usize]
                        };
                        Event::WorkerPresented { epoch, seq }
                    }
                    _ => {
                        if core.phase == WorkerPhase::Degraded {
                            Event::AcceptConnection {
                                connection: conn(rng.below(5) + 1),
                            }
                        } else {
                            let epoch = if rng.below(8) == 0 {
                                WorkerEpoch(epoch_before.0.wrapping_add(1))
                            } else {
                                epoch_before
                            };
                            let reason = match rng.below(5) {
                                0 => FailureReason::Exit,
                                1 => FailureReason::Stall,
                                2 => FailureReason::Protocol,
                                3 => FailureReason::SpawnFailed,
                                _ => FailureReason::WorkerError,
                            };
                            Event::WorkerFailed { epoch, reason }
                        }
                    }
                };

                match core.reduce(event.clone()) {
                    Ok(effects) => {
                        if let Event::WorkerReady { epoch }
                        | Event::WorkerPresented { epoch, .. }
                        | Event::WorkerFailed { epoch, .. } = &event
                        {
                            if *epoch != epoch_before {
                                assert!(
                                    effects.is_empty(),
                                    "stale event produced effects: seed={seed} step={step}"
                                );
                                assert_eq!(core.epoch, epoch_before);
                                assert_eq!(core.phase, phase_before);
                                assert_eq!(core.stale_rejected, stale_before + 1);
                            }
                        }
                        for effect in &effects {
                            match effect {
                                Effect::Committed { seq } => {
                                    committed_seqs.push(*seq);
                                    assert!(
                                        model_uncompleted.insert(*seq),
                                        "duplicate commit seq {seq}"
                                    );
                                }
                                Effect::SendPresent { seq, layer } => {
                                    assert!(
                                        model_in_flight.insert(*seq),
                                        "SendPresent for already in-flight seq {seq}"
                                    );
                                    assert!(
                                        core.snapshot_referenced(layer.snapshot),
                                        "presented snapshot not referenced"
                                    );
                                }
                                Effect::CompleteCallbacks { seq } => {
                                    assert!(
                                        model_uncompleted.remove(seq),
                                        "callback completed for non-pending seq {seq}: seed={seed} step={step}"
                                    );
                                    assert!(
                                        completed.insert(*seq),
                                        "seq {seq} completed twice: seed={seed} step={step}"
                                    );
                                    model_in_flight.remove(seq);
                                }
                                Effect::ReleaseSnapshot(id) => {
                                    assert!(released.insert(*id), "snapshot {id:?} released twice");
                                    assert!(
                                        !core.snapshot_referenced(*id),
                                        "released referenced snapshot {id:?}: seed={seed} step={step}"
                                    );
                                }
                                Effect::SendHello { seq, layers, .. } => {
                                    restore_seq = Some(*seq);
                                    for layer in layers {
                                        assert!(core.snapshot_referenced(layer.snapshot));
                                    }
                                }
                                Effect::SpawnWorker { .. }
                                | Effect::InvalidateOutput { .. }
                                | Effect::SendRemove { .. } => {}
                            }
                        }
                        if let Event::WorkerFailed { epoch, .. } = &event {
                            if *epoch == epoch_before {
                                assert!(effects
                                    .iter()
                                    .any(|e| matches!(e, Effect::InvalidateOutput { .. })));
                                model_in_flight.clear();
                                restore_seq = None;
                            }
                        }
                    }
                    Err(_) => {
                        assert!(
                            matches!(event, Event::Commit { .. }),
                            "unexpected reducer error for non-commit: seed={seed} step={step}"
                        );
                        assert_eq!(core.epoch, epoch_before);
                        assert_eq!(core.phase, phase_before);
                        assert_eq!(core.stale_rejected, stale_before);
                        assert_eq!(core.in_flight_len(), model_in_flight.len());
                        assert_eq!(core.pending_callbacks(), model_uncompleted.len());
                    }
                }

                // restart_attempts is a lifetime counter; the crash-loop bound
                // applies to consecutive failures.
                assert!(core.consecutive_failures <= MAX_RESTART_ATTEMPTS + 1);
                assert!(core.in_flight_len() <= MAX_IN_FLIGHT);
                assert!(core.pending_callbacks() <= MAX_PENDING_CALLBACKS);
                assert!(core.scene.len() <= MAX_LAYERS);
                assert_eq!(
                    core.in_flight_len(),
                    model_in_flight.len(),
                    "in-flight model mismatch: seed={seed} step={step}"
                );
                assert_eq!(
                    core.pending_callbacks(),
                    model_uncompleted.len(),
                    "callback model mismatch: seed={seed} step={step}"
                );
                if core.phase == WorkerPhase::Running {
                    assert!(!core.restore_in_progress());
                }
                if core.phase == WorkerPhase::Degraded {
                    assert_eq!(core.consecutive_failures, MAX_RESTART_ATTEMPTS + 1);
                }
                for layer in core.scene.values() {
                    assert!(layer.snapshot.0 <= max_snapshot_ever);
                }
                for use_ in core.in_flight.values() {
                    assert!(use_.snapshot.0 <= max_snapshot_ever);
                }
            }
        }
    }
}
