//! Authority-side client damage retention and output-space damage derivation.
//!
//! Captures bounded `wl_surface` damage on commit, normalizes it against the
//! committed snapshot dimensions, and derives damage hints for `Present`/`Scene`
//! messages from the authority's own shadow of what the current worker epoch
//! has been sent.

use super::*;
use crate::backend::software::scene_damage_from;
use smithay::reexports::wayland_server::protocol::{wl_callback, wl_output, wl_surface};
use smithay::wayland::compositor::{
    with_states, BufferAssignment, Damage as SurfaceDamageRect, SurfaceAttributes,
};

/// Raw client damage plus coordinate-space interpretation captured on commit.
/// `force_full` records that the compositor cannot safely map the surface
/// coordinate space (non-unity buffer scale or non-normal transform, or an
/// oversized damage set).
#[derive(Clone, Debug, Default)]
pub(crate) struct CommittedDamage {
    pub rects: Vec<IpcRect>,
    pub force_full: bool,
}

impl CommittedDamage {
    pub(crate) fn normalize(&self, width: u32, height: u32) -> Vec<IpcRect> {
        crate::core::damage::normalize_surface_damage(&self.rects, self.force_full, width, height)
    }
}

/// Atomically take a surface commit's buffer assignment, frame callbacks and
/// bounded client damage. Must be called once per `wl_surface.commit`.
pub(super) fn take_surface_commit_state(
    surface: &wl_surface::WlSurface,
) -> (
    Option<BufferAssignment>,
    Vec<wl_callback::WlCallback>,
    CommittedDamage,
) {
    with_states(surface, |states| {
        let mut attrs = states.cached_state.get::<SurfaceAttributes>();
        let current = attrs.current();
        let buffer = current.buffer.take();
        let callbacks = std::mem::take(&mut current.frame_callbacks);
        let raw = std::mem::take(&mut current.damage);
        let mut damage = CommittedDamage {
            force_full: current.buffer_scale != 1
                || current.buffer_transform != wl_output::Transform::Normal,
            rects: Vec::new(),
        };
        // Bound hostile damage sets: a set exceeding the cap conservatively
        // damages the full surface rather than allocating without bound.
        if raw.len() > crate::core::MAX_DAMAGE_RECTS {
            damage.force_full = true;
        } else {
            for entry in raw {
                let (x, y, w, h) = match entry {
                    SurfaceDamageRect::Surface(rect) => {
                        (rect.loc.x, rect.loc.y, rect.size.w, rect.size.h)
                    }
                    SurfaceDamageRect::Buffer(rect) => {
                        (rect.loc.x, rect.loc.y, rect.size.w, rect.size.h)
                    }
                };
                if w <= 0 || h <= 0 {
                    continue;
                }
                if let (Ok(width), Ok(height)) = (u32::try_from(w), u32::try_from(h)) {
                    damage.rects.push(IpcRect {
                        x,
                        y,
                        width,
                        height,
                    });
                }
            }
        }
        (buffer, callbacks, damage)
    })
}

impl SessionState {
    pub(super) fn sent_layers_ordered(&self) -> Vec<LayerMeta> {
        let mut layers = self.worker_sent_layers.clone();
        crate::core::sort::sort_by_key(&mut layers, |meta| (meta.stack, meta.surface));
        layers
    }

    pub(super) fn snapshot_damage_for(&self, meta: &LayerMeta) -> Vec<IpcRect> {
        self.snapshots
            .get(&meta.snapshot)
            .map(|entry| entry.damage.clone())
            .unwrap_or_default()
    }

    fn upsert_sent_layer(&mut self, meta: LayerMeta) {
        self.worker_sent_layers
            .retain(|old| old.surface != meta.surface);
        self.worker_sent_layers.push(meta);
    }

    pub(super) fn note_sent_present(&mut self, meta: LayerMeta) {
        self.upsert_sent_layer(meta);
    }

    pub(super) fn note_sent_scene(&mut self, metas: &[LayerMeta]) {
        self.worker_sent_layers.clear();
        for meta in metas {
            self.upsert_sent_layer(*meta);
        }
    }

    pub(super) fn note_sent_remove(&mut self, surface: SurfaceKey) {
        self.worker_sent_layers
            .retain(|meta| meta.surface != surface);
    }

    pub(super) fn scene_metas_and_damage(
        &self,
        layers: &[Layer],
    ) -> (Vec<LayerMeta>, Vec<IpcRect>) {
        let metas: Vec<LayerMeta> = layers
            .iter()
            .enumerate()
            .map(|(index, layer)| layer_meta_of(layer, index as u32))
            .collect();
        let old = self.sent_layers_ordered();
        let damage = scene_damage_from(
            &old,
            &metas,
            |meta| self.snapshot_damage_for(meta),
            self.output_width(),
            self.output_height(),
        );
        (metas, damage)
    }
}
