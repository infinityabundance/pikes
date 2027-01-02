//! Benchmark-only in-process presenter composition (not a session mode).
//! Extracted from the session authority orchestration module (no behavior
//! change).

use super::*;
use crate::backend::software::{
    covered_by_opaque_layer, layer_meta_content_eq, layer_rect, sanitize_damage_hint,
    scene_changes, scene_damage_from, single_layer_damage, LayerView, Rect,
};
use crate::output::OutputDamage;

#[derive(Clone)]
pub(super) enum InProcessRenderOp {
    Hello(Vec<Layer>),
    Scene(Vec<Layer>),
    Present(Layer),
    Remove(SurfaceKey),
}

pub(super) fn in_process_meta_eq(a: &LayerMeta, b: &LayerMeta) -> bool {
    layer_meta_content_eq(a, b)
}

pub(super) fn in_process_reused_layers(old: &[LayerMeta], next: &[LayerMeta]) -> u32 {
    let mut remaining: Vec<LayerMeta> = old.to_vec();
    let mut reused = 0u32;
    for meta in next {
        if let Some(index) = remaining
            .iter()
            .position(|candidate| in_process_meta_eq(candidate, meta))
        {
            remaining.remove(index);
            reused = reused.saturating_add(1);
        }
    }
    reused
}

pub(super) fn in_process_rect_area(rect: Rect, width: u32, height: u32) -> u32 {
    let clipped = rect.clip_to(width, height);
    if clipped.is_empty() {
        return 0;
    }
    let area = clipped.width().saturating_mul(clipped.height());
    u32::try_from(area).unwrap_or(u32::MAX)
}

#[allow(clippy::too_many_arguments)]
fn in_process_commit_damage(
    composer: &mut FrameComposer,
    width: u32,
    height: u32,
    views: &[LayerView<'_>],
    damage: Rect,
    reused: u32,
    stats: &mut PresentedStats,
    publish_damage: &mut Option<OutputDamage>,
) -> bool {
    let ok = composer.damage(width, height, views, damage);
    *publish_damage =
        OutputDamage::from_xyxy(damage.x0, damage.y0, damage.x1, damage.y1, width, height);
    *stats = PresentedStats::damage(reused, in_process_rect_area(damage, width, height));
    ok
}

impl SessionState {
    pub(super) fn start_in_process_presenter(&mut self) {
        let epoch = self.core.epoch;
        self.dispatch_event(Event::WorkerReady { epoch }, 0);
    }

    /// Benchmark-only in-process composition from authority memory snapshots.
    /// Mirrors the worker's ordered layer model, unchanged-layer reuse, damage/
    /// occlusion decisions, output publication and `PresentedStats` counters,
    /// without memfd creation, descriptor transfer or worker IPC.
    pub(super) fn render_scene_in_process(
        &mut self,
        epoch: WorkerEpoch,
        op: InProcessRenderOp,
    ) -> bool {
        let width = self.config.output_width;
        let height = self.config.output_height;
        let mut composer = std::mem::take(&mut self.in_process_composer);
        let old_metas: Vec<LayerMeta> = self.in_process_layers.clone();
        let ordered: Vec<Layer> = match &op {
            InProcessRenderOp::Hello(layers) | InProcessRenderOp::Scene(layers) => layers.clone(),
            InProcessRenderOp::Present(_) | InProcessRenderOp::Remove(_) => {
                self.core.visible_layers_ordered()
            }
        };
        let new_metas: Vec<LayerMeta> = ordered
            .iter()
            .enumerate()
            .map(|(index, layer)| layer_meta_of(layer, index as u32))
            .collect();
        let mut stats = PresentedStats::skipped(0);
        let mut missing: Option<SnapshotId> = None;
        let mut ok = false;
        let mut publish = true;
        let mut publish_damage: Option<OutputDamage> = None;
        {
            let mut views: Vec<LayerView<'_>> = Vec::with_capacity(ordered.len());
            for (index, layer) in ordered.iter().enumerate() {
                let Some(entry) = self.snapshots.get(&layer.snapshot) else {
                    missing = Some(layer.snapshot);
                    break;
                };
                let Some(px) = entry.memory() else {
                    missing = Some(layer.snapshot);
                    break;
                };
                views.push(LayerView {
                    meta: layer_meta_of(layer, index as u32),
                    pixels: px,
                });
            }
            if missing.is_none() {
                ok = true;
                match &op {
                    InProcessRenderOp::Hello(_) => {
                        composer.invalidate();
                        ok = composer.full(width, height, &views);
                        let reused = in_process_reused_layers(&old_metas, &new_metas);
                        stats = PresentedStats::full_for(width, height);
                        stats.reused_layers = reused;
                    }
                    InProcessRenderOp::Scene(_) => {
                        let reused = in_process_reused_layers(&old_metas, &new_metas);
                        let changes = scene_changes(&old_metas, &new_metas);
                        if !composer.initialized || changes.order_changed {
                            ok = composer.full(width, height, &views);
                            stats = PresentedStats::full_for(width, height);
                            stats.reused_layers = reused;
                        } else {
                            let damage_rects = scene_damage_from(
                                &old_metas,
                                &new_metas,
                                |meta| self.snapshot_damage_for(meta),
                                width,
                                height,
                            );
                            let damage = sanitize_damage_hint(&damage_rects, width, height)
                                .unwrap_or(Rect::EMPTY);
                            if damage.is_empty() {
                                publish = false;
                                stats = PresentedStats::skipped(reused);
                            } else {
                                let visible = {
                                    let mut max_changed_new: Option<usize> = None;
                                    for (index, layer) in new_metas.iter().enumerate() {
                                        let same = old_metas
                                            .iter()
                                            .find(|old| old.surface == layer.surface)
                                            .is_some_and(|old| in_process_meta_eq(old, layer));
                                        if !same {
                                            max_changed_new = Some(
                                                max_changed_new.map_or(index, |m| m.max(index)),
                                            );
                                        }
                                    }
                                    let mut max_removed_old: Option<usize> = None;
                                    for (index, old) in old_metas.iter().enumerate() {
                                        if !new_metas
                                            .iter()
                                            .any(|layer| layer.surface == old.surface)
                                        {
                                            max_removed_old = Some(
                                                max_removed_old.map_or(index, |m| m.max(index)),
                                            );
                                        }
                                    }
                                    let higher_start = match (max_changed_new, max_removed_old) {
                                        (Some(changed), Some(removed)) => {
                                            (changed + 1).max(removed)
                                        }
                                        (Some(changed), None) => changed + 1,
                                        (None, Some(removed)) => removed,
                                        (None, None) => views.len(),
                                    }
                                    .min(views.len());
                                    !covered_by_opaque_layer(&views[higher_start..], damage)
                                };
                                if !visible {
                                    publish = false;
                                    stats = PresentedStats::skipped(reused);
                                } else {
                                    ok = in_process_commit_damage(
                                        &mut composer,
                                        width,
                                        height,
                                        &views,
                                        damage,
                                        reused,
                                        &mut stats,
                                        &mut publish_damage,
                                    );
                                    publish = ok;
                                }
                            }
                        }
                    }
                    InProcessRenderOp::Present(layer) => {
                        let old_index = old_metas
                            .iter()
                            .position(|meta| meta.surface == layer.surface);
                        let old_meta = old_index.map(|index| old_metas[index]);
                        let new_index = new_metas
                            .iter()
                            .position(|meta| meta.surface == layer.surface);
                        let new_meta = new_index.map(|index| new_metas[index]);
                        let same_content = old_meta
                            .zip(new_meta)
                            .is_some_and(|(old, new)| in_process_meta_eq(&old, &new));
                        let reused = in_process_reused_layers(&old_metas, &new_metas);
                        let order_changed = old_index
                            .zip(new_index)
                            .is_some_and(|(old, new)| old != new);
                        if !composer.initialized || order_changed {
                            ok = composer.full(width, height, &views);
                            stats = PresentedStats::full_for(width, height);
                            stats.reused_layers = reused;
                        } else if same_content {
                            publish = false;
                            stats = PresentedStats::skipped(reused);
                        } else {
                            let damage_rects = match new_meta {
                                Some(meta) => single_layer_damage(
                                    old_meta.as_ref(),
                                    &meta,
                                    &self.snapshot_damage_for(&meta),
                                    width,
                                    height,
                                ),
                                None => old_meta
                                    .map(|meta| layer_rect(&meta))
                                    .and_then(|rect| {
                                        crate::core::IpcRect::from_xyxy(
                                            rect.x0, rect.y0, rect.x1, rect.y1,
                                        )
                                    })
                                    .into_iter()
                                    .collect(),
                            };
                            let damage = sanitize_damage_hint(&damage_rects, width, height)
                                .unwrap_or(Rect::EMPTY);
                            if damage.is_empty() {
                                publish = false;
                                stats = PresentedStats::skipped(reused);
                            } else {
                                let visible = match new_index {
                                    Some(index) => {
                                        !covered_by_opaque_layer(&views[index + 1..], damage)
                                    }
                                    None => true,
                                };
                                if !visible {
                                    publish = false;
                                    stats = PresentedStats::skipped(reused);
                                } else {
                                    ok = in_process_commit_damage(
                                        &mut composer,
                                        width,
                                        height,
                                        &views,
                                        damage,
                                        reused,
                                        &mut stats,
                                        &mut publish_damage,
                                    );
                                    publish = ok;
                                }
                            }
                        }
                    }
                    InProcessRenderOp::Remove(surface) => {
                        let old_index = old_metas.iter().position(|meta| meta.surface == *surface);
                        if !composer.initialized {
                            ok = composer.full(width, height, &views);
                            stats = PresentedStats::full_for(width, height);
                        } else if let Some(old_meta) = old_index.map(|index| old_metas[index]) {
                            let damage = layer_rect(&old_meta).clip_to(width, height);
                            if damage.is_empty() {
                                publish = false;
                                stats = PresentedStats::skipped(0);
                            } else {
                                let higher_start = old_index.unwrap_or(0).min(views.len());
                                let visible =
                                    !covered_by_opaque_layer(&views[higher_start..], damage);
                                if visible {
                                    ok = in_process_commit_damage(
                                        &mut composer,
                                        width,
                                        height,
                                        &views,
                                        damage,
                                        0,
                                        &mut stats,
                                        &mut publish_damage,
                                    );
                                    publish = ok;
                                } else {
                                    publish = false;
                                    stats = PresentedStats::skipped(0);
                                }
                            }
                        } else {
                            publish = false;
                            stats = PresentedStats::skipped(0);
                        }
                    }
                }
            }
        }
        self.in_process_composer = composer;
        if missing.is_some() || !ok {
            self.in_process_composer.invalidate();
            self.set_last_error(format!(
                "in-process snapshot missing or not memory-backed: {missing:?}"
            ));
            return false;
        }
        if publish {
            let Some(frame_seq) = self.in_process_frame_seq.checked_add(1) else {
                self.set_last_error("in-process frame sequence exhausted");
                return false;
            };
            let header = OutputHeader {
                version: OUTPUT_VERSION,
                format: OUTPUT_FORMAT_XRGB8888,
                width,
                height,
                epoch: epoch.0,
                seq: frame_seq,
                pid: std::process::id(),
            };
            let publication = match self.output_writer.write_frame_damage(
                &self.output_file,
                &header,
                &self.in_process_composer.buffer,
                publish_damage,
            ) {
                Ok(publication) => publication,
                Err(e) => {
                    self.in_process_composer.invalidate();
                    self.set_last_error(format!("in-process write_frame: {e}"));
                    return false;
                }
            };
            self.in_process_frame_seq = frame_seq;
            stats.set_output(&publication);
        }
        self.in_process_layers = new_metas;
        self.record_worker_stats(stats);
        true
    }
}
