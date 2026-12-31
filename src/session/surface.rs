//! Authority-owned minimal surface hierarchy for xdg toplevels, xdg popups and
//! wl_subsurfaces plus flattened scene layers and pointer hit regions.
//!
//! Protocol objects remain in `wayland.rs`; this module owns the single
//! parent-child tree, relative positions, window geometry, clipping, popup
//! grab state and deterministic scene flattening. Rendering workers receive
//! only the resulting ordered `Layer` list.

use super::*;
use crate::core::input::{
    HierarchyInputSurface, InputRegionOp, InputRegionRect, LayerPopupInputSurface,
    SurfaceInputRegion,
};
use crate::core::surface::{
    clamp_window_geometry, popup_geometry, PopupGeometry, Positioner, WindowGeometry,
};
use smithay::wayland::compositor::{
    with_states, RectangleKind, SubsurfaceCachedState, SurfaceAttributes,
};
use wayland_protocols::xdg::shell::server::{xdg_popup, xdg_surface, xdg_wm_base};

pub(crate) const MAX_HIERARCHY_NODES: usize = 64;
pub(crate) const MAX_HIERARCHY_DEPTH: usize = 4;
pub(crate) const MAX_HIERARCHY_CHILDREN: usize = 8;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PopupState {
    pub positioner: Positioner,
    pub configured: Option<PopupGeometry>,
    pub applied: Option<PopupGeometry>,
    pub configures: Vec<(u32, PopupGeometry)>,
    pub grabbing: bool,
    pub grab_serial: Option<u32>,
    pub dismissed: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum NodeRole {
    Toplevel,
    Layer,
    Popup(PopupState),
    Subsurface,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SurfaceNode {
    pub role: NodeRole,
    pub parent: Option<SurfaceKey>,
    pub sub_children: Vec<SurfaceKey>,
    /// Index into `sub_children` where this node's own surface is stacked:
    /// children before it compose below the parent, children from it above.
    pub sub_parent_pos: usize,
    pub geometry: Option<WindowGeometry>,
    pub mapped: bool,
    pub buffer_size: Option<(u32, u32)>,
    pub order: u64,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct SurfaceHierarchy {
    pub nodes: BTreeMap<SurfaceKey, SurfaceNode>,
    /// Subsurface edges whose parent wl_surface has not acquired a hierarchy
    /// role yet (wl_subcompositor.get_subsurface permits any wl_surface).
    pending_subs: Vec<(SurfaceKey, SurfaceKey, u64)>,
}

impl SurfaceHierarchy {
    pub fn is_complex(&self) -> bool {
        self.nodes.values().any(|node| {
            node.parent.is_some() || !node.sub_children.is_empty() || node.geometry.is_some()
        })
    }

    pub fn is_toplevel(&self, key: SurfaceKey) -> bool {
        self.nodes
            .get(&key)
            .is_some_and(|node| matches!(node.role, NodeRole::Toplevel))
    }

    pub fn is_layer(&self, key: SurfaceKey) -> bool {
        self.nodes
            .get(&key)
            .is_some_and(|node| matches!(node.role, NodeRole::Layer))
    }

    pub fn is_subsurface(&self, key: SurfaceKey) -> bool {
        self.nodes
            .get(&key)
            .is_some_and(|node| matches!(node.role, NodeRole::Subsurface))
    }

    pub fn is_child(&self, key: SurfaceKey) -> bool {
        self.nodes
            .get(&key)
            .is_some_and(|node| matches!(node.role, NodeRole::Popup(_) | NodeRole::Subsurface))
    }

    pub fn depth(&self, key: SurfaceKey) -> usize {
        let mut depth = 0usize;
        let mut current = key;
        while let Some(node) = self.nodes.get(&current) {
            let Some(parent) = node.parent else { break };
            depth = depth.saturating_add(1);
            if depth > MAX_HIERARCHY_DEPTH {
                break;
            }
            current = parent;
        }
        depth
    }

    /// Height of the tracked descendant subtree rooted at `key` (leaf = 0).
    /// Bounded by the hierarchy node limit.
    pub fn subtree_height(&self, key: SurfaceKey) -> usize {
        let base = self.depth(key);
        self.descendants(key)
            .into_iter()
            .filter_map(|descendant| {
                self.nodes
                    .get(&descendant)
                    .map(|_| self.depth(descendant).saturating_sub(base))
            })
            .max()
            .unwrap_or(0)
    }

    /// Every node in `key`'s tracked subtree, including `key` itself.
    pub fn subtree_keys(&self, key: SurfaceKey) -> Vec<SurfaceKey> {
        let mut all = vec![key];
        for descendant in self.descendants(key) {
            if !all.contains(&descendant) {
                all.push(descendant);
            }
        }
        all
    }

    pub fn root_of(&self, key: SurfaceKey) -> Option<SurfaceKey> {
        let mut current = key;
        for _ in 0..=MAX_HIERARCHY_DEPTH {
            let node = self.nodes.get(&current)?;
            match node.parent {
                Some(parent) => current = parent,
                None => {
                    return matches!(node.role, NodeRole::Toplevel | NodeRole::Layer)
                        .then_some(current)
                }
            }
        }
        None
    }

    pub fn pending_len(&self) -> usize {
        self.pending_subs.len()
    }

    pub fn ensure_toplevel(&mut self, key: SurfaceKey, order: u64) {
        self.nodes.entry(key).or_insert(SurfaceNode {
            role: NodeRole::Toplevel,
            parent: None,
            sub_children: Vec::new(),
            sub_parent_pos: 0,
            geometry: None,
            mapped: false,
            buffer_size: None,
            order,
        });
        self.adopt_pending(key);
    }

    pub fn ensure_layer(&mut self, key: SurfaceKey, order: u64, mapped: bool) {
        self.nodes.entry(key).or_insert(SurfaceNode {
            role: NodeRole::Layer,
            parent: None,
            sub_children: Vec::new(),
            sub_parent_pos: 0,
            geometry: None,
            mapped,
            buffer_size: None,
            order,
        });
        self.adopt_pending(key);
    }

    fn adopt_pending(&mut self, parent: SurfaceKey) {
        loop {
            let Some(index) = self
                .pending_subs
                .iter()
                .position(|(_, pending_parent, _)| *pending_parent == parent)
            else {
                return;
            };
            let (child, _, order) = self.pending_subs.remove(index);
            if self.nodes.contains_key(&child) {
                continue;
            }
            if self.depth(parent) >= MAX_HIERARCHY_DEPTH {
                // A deferred chain exceeding the depth bound is dropped at
                // the offending edge; the valid prefix stays adopted.
                self.drop_pending_subtree(child);
                continue;
            }
            let Some(parent_node) = self.nodes.get_mut(&parent) else {
                continue;
            };
            if parent_node.sub_children.len() >= MAX_HIERARCHY_CHILDREN {
                continue;
            }
            parent_node.sub_children.push(child);
            self.nodes.insert(
                child,
                SurfaceNode {
                    role: NodeRole::Subsurface,
                    parent: Some(parent),
                    sub_children: Vec::new(),
                    sub_parent_pos: 0,
                    geometry: None,
                    mapped: false,
                    buffer_size: None,
                    order,
                },
            );
            self.adopt_pending(child);
        }
    }

    fn drop_pending_subtree(&mut self, root: SurfaceKey) {
        let mut stack = vec![root];
        while let Some(parent) = stack.pop() {
            let mut index = 0usize;
            while index < self.pending_subs.len() {
                if self.pending_subs[index].1 == parent {
                    let (child, _, _) = self.pending_subs.remove(index);
                    stack.push(child);
                } else {
                    index += 1;
                }
            }
        }
    }

    pub fn ensure_subsurface(
        &mut self,
        child: SurfaceKey,
        parent: SurfaceKey,
        order: u64,
    ) -> Result<bool, &'static str> {
        if !self.nodes.contains_key(&parent) {
            if self.nodes.len().saturating_add(self.pending_subs.len()) >= MAX_HIERARCHY_NODES {
                return Err("surface hierarchy limit reached");
            }
            if !self
                .pending_subs
                .iter()
                .any(|(pending_child, _, _)| *pending_child == child)
            {
                self.pending_subs.push((child, parent, order));
            }
            return Ok(false);
        }
        let Some(parent_node) = self.nodes.get(&parent) else {
            return Ok(false);
        };
        if parent_node.sub_children.len() >= MAX_HIERARCHY_CHILDREN {
            return Err("subsurface child limit reached");
        }
        if self.nodes.len() >= MAX_HIERARCHY_NODES {
            return Err("surface hierarchy limit reached");
        }
        if child == parent
            || self
                .nodes
                .get(&parent)
                .is_some_and(|n| n.parent == Some(child))
        {
            return Err("invalid subsurface parent");
        }
        if !self.nodes.contains_key(&child) {
            if self.depth(parent) >= MAX_HIERARCHY_DEPTH {
                return Err("surface hierarchy depth limit reached");
            }
            self.nodes.insert(
                child,
                SurfaceNode {
                    role: NodeRole::Subsurface,
                    parent: Some(parent),
                    sub_children: Vec::new(),
                    sub_parent_pos: 0,
                    geometry: None,
                    mapped: false,
                    buffer_size: None,
                    order,
                },
            );
            if let Some(parent_node) = self.nodes.get_mut(&parent) {
                parent_node.sub_children.push(child);
            }
            self.adopt_pending(child);
        }
        Ok(true)
    }

    fn popup_node(positioner: Positioner, parent: Option<SurfaceKey>, order: u64) -> SurfaceNode {
        SurfaceNode {
            role: NodeRole::Popup(PopupState {
                positioner,
                configured: None,
                applied: None,
                configures: Vec::new(),
                grabbing: false,
                grab_serial: None,
                dismissed: false,
            }),
            parent,
            sub_children: Vec::new(),
            sub_parent_pos: 0,
            geometry: None,
            mapped: false,
            buffer_size: None,
            order,
        }
    }

    pub fn ensure_popup(
        &mut self,
        key: SurfaceKey,
        parent: SurfaceKey,
        positioner: Positioner,
        order: u64,
    ) -> Result<(), &'static str> {
        let Some(parent_node) = self.nodes.get(&parent) else {
            return Err("popup parent is not a live xdg surface");
        };
        if !matches!(
            parent_node.role,
            NodeRole::Toplevel | NodeRole::Layer | NodeRole::Popup(_)
        ) {
            return Err("popup parent must be a toplevel, layer surface or popup");
        }
        if self.nodes.len() >= MAX_HIERARCHY_NODES {
            return Err("surface hierarchy limit reached");
        }
        if self
            .depth(parent)
            .saturating_add(1)
            .saturating_add(self.subtree_height(key))
            > MAX_HIERARCHY_DEPTH
        {
            return Err("popup hierarchy depth limit reached");
        }
        self.nodes
            .insert(key, Self::popup_node(positioner, Some(parent), order));
        self.adopt_pending(key);
        Ok(())
    }

    pub fn ensure_unparented_popup(
        &mut self,
        key: SurfaceKey,
        positioner: Positioner,
        order: u64,
    ) -> Result<(), &'static str> {
        if self.nodes.contains_key(&key) {
            return Err("surface already has a hierarchy role");
        }
        if self.nodes.len() >= MAX_HIERARCHY_NODES {
            return Err("surface hierarchy limit reached");
        }
        self.nodes
            .insert(key, Self::popup_node(positioner, None, order));
        self.adopt_pending(key);
        Ok(())
    }

    pub fn attach_popup_parent(
        &mut self,
        key: SurfaceKey,
        parent: SurfaceKey,
    ) -> Result<(), &'static str> {
        if key == parent {
            return Err("popup cannot be its own parent");
        }
        let Some(parent_node) = self.nodes.get(&parent) else {
            return Err("popup parent is not a live layer surface");
        };
        if !matches!(
            parent_node.role,
            NodeRole::Toplevel | NodeRole::Layer | NodeRole::Popup(_)
        ) {
            return Err("popup parent must be a toplevel, layer surface or popup");
        }
        let Some(node) = self.nodes.get(&key) else {
            return Err("popup is not live");
        };
        if !matches!(node.role, NodeRole::Popup(_)) {
            return Err("not a popup");
        }
        if node.parent.is_some() {
            return Err("popup already has a parent");
        }
        if self
            .depth(parent)
            .saturating_add(1)
            .saturating_add(self.subtree_height(key))
            > MAX_HIERARCHY_DEPTH
        {
            return Err("popup hierarchy depth limit reached");
        }
        if let Some(node) = self.nodes.get_mut(&key) {
            node.parent = Some(parent);
        }
        self.adopt_pending(key);
        Ok(())
    }

    pub fn descendants(&self, key: SurfaceKey) -> Vec<SurfaceKey> {
        let mut out = Vec::new();
        let mut stack = vec![key];
        while let Some(current) = stack.pop() {
            if let Some(node) = self.nodes.get(&current) {
                for child in &node.sub_children {
                    if !out.contains(child) {
                        out.push(*child);
                        stack.push(*child);
                    }
                }
            }
            for (other, node) in &self.nodes {
                if node.parent == Some(current)
                    && matches!(node.role, NodeRole::Popup(_) | NodeRole::Subsurface)
                    && !out.contains(other)
                {
                    out.push(*other);
                    stack.push(*other);
                }
            }
        }
        out
    }

    pub fn forget_pending(&mut self, key: SurfaceKey) {
        self.pending_subs
            .retain(|(child, parent, _)| *child != key && *parent != key);
    }

    pub fn remove_node(&mut self, key: SurfaceKey) -> Option<SurfaceNode> {
        self.pending_subs.retain(|(child, _, _)| *child != key);
        let node = self.nodes.remove(&key)?;
        if let Some(parent) = node.parent {
            if let Some(parent_node) = self.nodes.get_mut(&parent) {
                if let Some(pos) = parent_node.sub_children.iter().position(|c| *c == key) {
                    parent_node.sub_children.remove(pos);
                    if pos < parent_node.sub_parent_pos {
                        parent_node.sub_parent_pos -= 1;
                    }
                }
            }
        }
        for other in self.nodes.values_mut() {
            other.sub_children.retain(|child| *child != key);
        }
        Some(node)
    }

    pub fn reorder_subsurface(
        &mut self,
        child: SurfaceKey,
        reference: SurfaceKey,
        parent: SurfaceKey,
        above: bool,
    ) -> Result<(), &'static str> {
        let Some(node) = self.nodes.get(&child) else {
            return Err("not a tracked subsurface");
        };
        if node.parent != Some(parent) || !matches!(node.role, NodeRole::Subsurface) {
            return Err("surface is not a sibling or parent");
        }
        if reference != parent {
            let Some(ref_node) = self.nodes.get(&reference) else {
                return Err("surface is not a sibling or parent");
            };
            if ref_node.parent != Some(parent) || !matches!(ref_node.role, NodeRole::Subsurface) {
                return Err("surface is not a sibling or parent");
            }
            if reference == child {
                return Err("surface is not a sibling or parent");
            }
        }
        let Some(parent_node) = self.nodes.get_mut(&parent) else {
            return Err("surface is not a sibling or parent");
        };
        let Some(pos) = parent_node.sub_children.iter().position(|c| *c == child) else {
            return Err("surface is not a sibling or parent");
        };
        parent_node.sub_children.remove(pos);
        if pos < parent_node.sub_parent_pos {
            parent_node.sub_parent_pos -= 1;
        }
        let insert_at = if reference == parent {
            // Place immediately below or above the parent surface itself.
            parent_node.sub_parent_pos
        } else {
            let Some(sibling_pos) = parent_node
                .sub_children
                .iter()
                .position(|c| *c == reference)
            else {
                return Err("surface is not a sibling or parent");
            };
            if sibling_pos < parent_node.sub_parent_pos {
                // Both surfaces are below the parent; keep the child below it.
                parent_node.sub_parent_pos += 1;
            }
            if above {
                sibling_pos + 1
            } else {
                sibling_pos
            }
        };
        parent_node.sub_children.insert(insert_at, child);
        if reference == parent && !above {
            parent_node.sub_parent_pos += 1;
        }
        Ok(())
    }

    pub fn topmost_grabbing_popup(&self) -> Option<SurfaceKey> {
        self.nodes
            .iter()
            .filter_map(|(key, node)| match &node.role {
                NodeRole::Popup(popup) if popup.grabbing && !popup.dismissed => {
                    Some((*key, node.order))
                }
                _ => None,
            })
            .max_by_key(|(_, order)| *order)
            .map(|(key, _)| key)
    }

    pub fn topmost_mapped_grabbing_popup(&self) -> Option<SurfaceKey> {
        self.nodes
            .iter()
            .filter_map(|(key, node)| match &node.role {
                NodeRole::Popup(popup) if popup.grabbing && !popup.dismissed && node.mapped => {
                    Some((*key, node.order))
                }
                _ => None,
            })
            .max_by_key(|(_, order)| *order)
            .map(|(key, _)| key)
    }

    pub fn grabbing_popups(&self) -> Vec<SurfaceKey> {
        let mut list: Vec<(SurfaceKey, u64)> = self
            .nodes
            .iter()
            .filter_map(|(key, node)| match &node.role {
                NodeRole::Popup(popup) if popup.grabbing && !popup.dismissed => {
                    Some((*key, node.order))
                }
                _ => None,
            })
            .collect();
        list.sort_by_key(|(_, order)| std::cmp::Reverse(*order));
        list.into_iter().map(|(key, _)| key).collect()
    }

    fn popup_descendants(&self, root: SurfaceKey) -> Vec<SurfaceKey> {
        let mut list: Vec<(SurfaceKey, u64)> = self
            .nodes
            .iter()
            .filter_map(|(key, node)| {
                if matches!(node.role, NodeRole::Popup(_)) && self.root_of(*key) == Some(root) {
                    Some((*key, node.order))
                } else {
                    None
                }
            })
            .collect();
        list.sort_by_key(|(_, order)| *order);
        list.into_iter().map(|(key, _)| key).collect()
    }
}

type PointerRegions = (Vec<HierarchyInputSurface>, Option<HierarchyInputSurface>);

/// One authorized target hierarchy with signed window-relative capture bounds.
/// `origin_x/origin_y` locate the union image origin relative to the root
/// toplevel's visible placed content origin (negative when mapped popups extend
/// left/up of the root). Layer coordinates are image-local (`raw - min`).
#[derive(Clone, Debug)]
pub(super) struct CaptureHierarchy {
    pub layers: Vec<Layer>,
    pub origin_x: i32,
    pub origin_y: i32,
    pub width: u32,
    pub height: u32,
    pub hierarchy_generation: u64,
}

fn capture_shift(value: i64) -> i32 {
    i32::try_from(value).unwrap_or(if value < 0 { i32::MIN } else { i32::MAX })
}

fn capture_hash_u64(hash: &mut u64, value: u64) {
    for byte in value.to_le_bytes() {
        *hash ^= u64::from(byte);
        *hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
}

fn capture_hash_i64(hash: &mut u64, value: i64) {
    capture_hash_u64(hash, value as u64);
}

fn capture_hash_input_region(hash: &mut u64, region: Option<&SurfaceInputRegion>) {
    let Some(region) = region else {
        capture_hash_u64(hash, 0);
        return;
    };
    capture_hash_u64(hash, 1);
    capture_hash_u64(hash, u64::from(region.is_overflow()));
    capture_hash_u64(hash, region.rects().len() as u64);
    for rect in region.rects() {
        capture_hash_u64(
            hash,
            match rect.op {
                InputRegionOp::Add => 0,
                InputRegionOp::Subtract => 1,
            },
        );
        capture_hash_i64(hash, i64::from(rect.x));
        capture_hash_i64(hash, i64::from(rect.y));
        capture_hash_i64(hash, i64::from(rect.width));
        capture_hash_i64(hash, i64::from(rect.height));
    }
}

/// Deterministic nonzero fingerprint over the mapped hierarchy's window-relative
/// geometry and input routing: signed bounds origin/size plus ordered layer
/// identities, image-local positions/sizes, source origins and clips, followed
/// by each layer surface's committed input-region presence/overflow/ordered
/// rectangles (absent means whole surface). Excludes content/snapshot/generation
/// state and whole-window desktop placement.
fn capture_hierarchy_generation(
    origin_x: i32,
    origin_y: i32,
    width: u32,
    height: u32,
    layers: &[Layer],
    regions: &[Option<SurfaceInputRegion>],
) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    capture_hash_i64(&mut hash, i64::from(origin_x));
    capture_hash_i64(&mut hash, i64::from(origin_y));
    capture_hash_u64(&mut hash, u64::from(width));
    capture_hash_u64(&mut hash, u64::from(height));
    capture_hash_u64(&mut hash, layers.len() as u64);
    for (index, layer) in layers.iter().enumerate() {
        capture_hash_u64(&mut hash, layer.surface.connection.0);
        capture_hash_u64(&mut hash, layer.surface.surface);
        capture_hash_i64(&mut hash, i64::from(layer.x));
        capture_hash_i64(&mut hash, i64::from(layer.y));
        capture_hash_u64(&mut hash, u64::from(layer.tile_width));
        capture_hash_u64(&mut hash, u64::from(layer.tile_height));
        capture_hash_i64(&mut hash, i64::from(layer.src_x));
        capture_hash_i64(&mut hash, i64::from(layer.src_y));
        capture_hash_u64(&mut hash, u64::from(layer.width));
        capture_hash_u64(&mut hash, u64::from(layer.height));
        if layer.clip.is_none() {
            capture_hash_u64(&mut hash, 0);
        } else {
            capture_hash_u64(&mut hash, 1);
            capture_hash_i64(&mut hash, i64::from(layer.clip.x));
            capture_hash_i64(&mut hash, i64::from(layer.clip.y));
            capture_hash_u64(&mut hash, u64::from(layer.clip.width));
            capture_hash_u64(&mut hash, u64::from(layer.clip.height));
        }
        capture_hash_input_region(&mut hash, regions.get(index).and_then(Option::as_ref));
    }
    hash.max(1)
}

#[derive(Clone, Copy, Debug)]
struct PlacedNode {
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    src_x: i32,
    src_y: i32,
    border: BorderStyle,
    clip: ClipRect,
}

impl PlacedNode {
    fn input_mapping(&self) -> InputRect {
        InputRect::from_rect_and_origin(
            self.x,
            self.y,
            self.width,
            self.height,
            self.src_x,
            self.src_y,
        )
    }
}

/// Input mapping derived from one placed scene layer: the visible output tile
/// is hit-tested while surface-local coordinates retain the layer source
/// origin (window geometry / placed `src_x`/`src_y`).
pub(super) fn layer_input_mapping(layer: &Layer) -> InputRect {
    InputRect::from_rect_and_origin(
        layer.x,
        layer.y,
        layer.tile_width,
        layer.tile_height,
        layer.src_x,
        layer.src_y,
    )
}

impl SessionState {
    fn subsurface_position(&self, key: SurfaceKey) -> (i32, i32) {
        let Some(surface) = self.surfaces.get(&key) else {
            return (0, 0);
        };
        with_states(surface, |states| {
            let loc = states
                .cached_state
                .get::<SubsurfaceCachedState>()
                .current()
                .location;
            (loc.x, loc.y)
        })
    }

    fn subsurface_bounds(
        &self,
        hierarchy: &SurfaceHierarchy,
        key: SurfaceKey,
        override_size: Option<(u32, u32)>,
    ) -> Option<(i64, i64, i64, i64)> {
        let node = hierarchy.nodes.get(&key)?;
        let mut bounds: Option<(i64, i64, i64, i64)> = None;
        if let Some((w, h)) = override_size.or(node.buffer_size) {
            if w > 0 && h > 0 {
                bounds = Some((0, 0, i64::from(w), i64::from(h)));
            }
        }
        for child in &node.sub_children {
            let Some(child_node) = hierarchy.nodes.get(child) else {
                continue;
            };
            if !matches!(child_node.role, NodeRole::Subsurface) {
                continue;
            }
            let Some(cb) = self.subsurface_bounds(hierarchy, *child, None) else {
                continue;
            };
            let (dx, dy) = self.subsurface_position(*child);
            let shifted = (
                i64::from(dx) + cb.0,
                i64::from(dy) + cb.1,
                i64::from(dx) + cb.2,
                i64::from(dy) + cb.3,
            );
            bounds = Some(match bounds {
                Some(b) => (
                    b.0.min(shifted.0),
                    b.1.min(shifted.1),
                    b.2.max(shifted.2),
                    b.3.max(shifted.3),
                ),
                None => shifted,
            });
        }
        bounds
    }

    fn effective_window_geometry(
        &self,
        hierarchy: &SurfaceHierarchy,
        key: SurfaceKey,
        surface_size: (u32, u32),
    ) -> Option<WindowGeometry> {
        let node = hierarchy.nodes.get(&key)?;
        if let Some(geometry) = node.geometry {
            return Some(geometry);
        }
        if surface_size.0 > 0 && surface_size.1 > 0 {
            return Some(WindowGeometry {
                x: 0,
                y: 0,
                width: surface_size.0,
                height: surface_size.1,
            });
        }
        node.buffer_size.map(|(width, height)| WindowGeometry {
            x: 0,
            y: 0,
            width,
            height,
        })
    }

    /// Clamp a committed xdg window geometry to the bounding rectangle of the
    /// surface plus its subsurface tree. Returns None for an empty effective
    /// geometry (protocol invalid_size).
    pub(super) fn clamp_effective_geometry(
        &self,
        hierarchy: &SurfaceHierarchy,
        key: SurfaceKey,
        geometry: WindowGeometry,
        override_size: Option<(u32, u32)>,
    ) -> Option<WindowGeometry> {
        let bounds = self.subsurface_bounds(hierarchy, key, override_size);
        let bounds = match bounds {
            Some(b) if b.2 > b.0 && b.3 > b.1 => b,
            _ => return None,
        };
        clamp_window_geometry(geometry, bounds)
    }

    pub(super) fn hierarchy_next_order(&mut self) -> u64 {
        let order = self.next_hierarchy_order;
        self.next_hierarchy_order = self.next_hierarchy_order.saturating_add(1);
        order
    }

    pub(super) fn hierarchy_register_toplevel(&mut self, key: SurfaceKey) {
        let order = self.hierarchy_next_order();
        self.hierarchy.ensure_toplevel(key, order);
    }

    pub(super) fn hierarchy_register_popup(
        &mut self,
        key: SurfaceKey,
        parent: SurfaceKey,
        positioner: Positioner,
    ) -> Result<(), &'static str> {
        let order = self.hierarchy_next_order();
        self.hierarchy.ensure_popup(key, parent, positioner, order)
    }

    pub(super) fn hierarchy_register_unparented_popup(
        &mut self,
        key: SurfaceKey,
        positioner: Positioner,
    ) -> Result<(), &'static str> {
        let order = self.hierarchy_next_order();
        self.hierarchy
            .ensure_unparented_popup(key, positioner, order)
    }

    pub(super) fn ensure_layer_hierarchy_root(
        &mut self,
        key: SurfaceKey,
    ) -> Result<(), &'static str> {
        if let Some(node) = self.hierarchy.nodes.get(&key) {
            return if matches!(node.role, NodeRole::Layer) {
                Ok(())
            } else {
                Err("surface already has a non-layer hierarchy role")
            };
        }
        if self.hierarchy.nodes.len() >= MAX_HIERARCHY_NODES {
            return Err("surface hierarchy limit reached");
        }
        let order = self.hierarchy_next_order();
        let mapped = self.layer_stack.is_mapped(key);
        self.hierarchy.ensure_layer(key, order, mapped);
        Ok(())
    }

    pub(super) fn sync_layer_hierarchy_mapped(&mut self) {
        let layer_stack = &self.layer_stack;
        for (key, node) in self.hierarchy.nodes.iter_mut() {
            if matches!(node.role, NodeRole::Layer) {
                node.mapped = layer_stack.is_mapped(*key);
            }
        }
    }

    pub(super) fn hierarchy_register_subsurface(
        &mut self,
        child: SurfaceKey,
        parent: SurfaceKey,
    ) -> Result<bool, &'static str> {
        let order = self.hierarchy_next_order();
        self.hierarchy.ensure_subsurface(child, parent, order)
    }

    fn wm_area(&self, layers: &LayerRegistry) -> TileRect {
        self.usable_area_for(layers)
    }

    /// Input mapping matching `placed_node`'s WM toplevel placement. With an
    /// explicit committed window geometry the visible output rect is clamped
    /// to the tile and surface-local coordinates start at the geometry origin;
    /// legacy/unset geometry keeps the full tile with zero origin.
    pub(super) fn wm_toplevel_input_mapping(&self, key: SurfaceKey, tile: TileRect) -> InputRect {
        let geometry = self
            .hierarchy
            .nodes
            .get(&key)
            .filter(|node| matches!(node.role, NodeRole::Toplevel))
            .and_then(|node| node.geometry);
        match geometry {
            Some(geometry) => InputRect::from_rect_and_origin(
                tile.x,
                tile.y,
                geometry.width.min(tile.width),
                geometry.height.min(tile.height),
                geometry.x,
                geometry.y,
            ),
            None => InputRect::new(tile.x, tile.y, tile.width, tile.height),
        }
    }

    fn placed_node(
        &self,
        hierarchy: &SurfaceHierarchy,
        key: SurfaceKey,
        wm: &Wm,
        layers: &LayerRegistry,
        commits: &[Layer],
    ) -> Option<PlacedNode> {
        let node = hierarchy.nodes.get(&key)?;
        if matches!(node.role, NodeRole::Layer) {
            let surface = layers.get(key)?;
            if !surface.mapped {
                return None;
            }
            let rect =
                compute_geometry(&surface.state, self.output_width(), self.output_height()).ok()?;
            if rect.is_empty() {
                return None;
            }
            return Some(PlacedNode {
                x: rect.x,
                y: rect.y,
                width: rect.width,
                height: rect.height,
                src_x: 0,
                src_y: 0,
                border: BorderStyle::default(),
                clip: ClipRect::NONE,
            });
        }
        if !node.mapped && !matches!(node.role, NodeRole::Toplevel) {
            return None;
        }
        let base = commits
            .iter()
            .rev()
            .find(|layer| layer.surface == key)
            .copied()
            .or_else(|| self.core.scene.get(&key).copied())?;
        match &node.role {
            NodeRole::Layer => None,
            NodeRole::Toplevel => {
                let committing = commits.iter().any(|layer| layer.surface == key);
                if !node.mapped
                    && !committing
                    && (self.config.wm_enabled && !wm.contains(key) || !self.config.wm_enabled)
                {
                    return None;
                }
                let geometry =
                    self.effective_window_geometry(hierarchy, key, (base.width, base.height))?;
                if self.config.wm_enabled {
                    let area = self.wm_area(layers);
                    let tile = wm.rect_for(key, self.wm_output_rect(), area)?;
                    if tile.is_empty() {
                        return None;
                    }
                    let cfg = wm.config();
                    let border_size = wm.window_border_size(key);
                    let border = if wm.is_fullscreen(key) || border_size == 0 {
                        BorderStyle::default()
                    } else {
                        BorderStyle {
                            width: border_size,
                            rgb: if wm.focused() == Some(key) {
                                cfg.active_border
                            } else {
                                cfg.inactive_border
                            },
                        }
                    };
                    // Explicit window geometry bounds the visible window inside
                    // the allocated tile (shadows/overhang are cropped); unset
                    // geometry keeps the historical full-tile behavior.
                    let (visible_w, visible_h) = if node.geometry.is_some() {
                        (
                            geometry.width.min(tile.width),
                            geometry.height.min(tile.height),
                        )
                    } else {
                        (tile.width, tile.height)
                    };
                    Some(PlacedNode {
                        x: tile.x,
                        y: tile.y,
                        width: visible_w,
                        height: visible_h,
                        src_x: geometry.x,
                        src_y: geometry.y,
                        border,
                        clip: ClipRect::NONE,
                    })
                } else {
                    Some(PlacedNode {
                        x: 0,
                        y: 0,
                        width: geometry.width,
                        height: geometry.height,
                        src_x: geometry.x,
                        src_y: geometry.y,
                        border: BorderStyle::default(),
                        clip: ClipRect::NONE,
                    })
                }
            }
            NodeRole::Popup(popup) => {
                if popup.dismissed {
                    return None;
                }
                let parent = node.parent?;
                let parent_placed = self.placed_node(hierarchy, parent, wm, layers, commits)?;
                let applied = popup.applied?;
                let geometry =
                    self.effective_window_geometry(hierarchy, key, (base.width, base.height))?;
                let width = if node.geometry.is_some() {
                    applied.width.min(geometry.width)
                } else {
                    applied.width
                };
                let height = if node.geometry.is_some() {
                    applied.height.min(geometry.height)
                } else {
                    applied.height
                };
                Some(PlacedNode {
                    x: parent_placed.x.saturating_add(applied.x),
                    y: parent_placed.y.saturating_add(applied.y),
                    width,
                    height,
                    src_x: geometry.x,
                    src_y: geometry.y,
                    border: BorderStyle::default(),
                    clip: parent_placed.clip,
                })
            }
            NodeRole::Subsurface => {
                let parent = node.parent?;
                let parent_placed = self.placed_node(hierarchy, parent, wm, layers, commits)?;
                let (dx, dy) = self.subsurface_position(key);
                let parent_buffer_x = parent_placed.x.saturating_sub(parent_placed.src_x);
                let parent_buffer_y = parent_placed.y.saturating_sub(parent_placed.src_y);
                let clip = intersect_clip_rect(
                    ClipRect {
                        x: parent_placed.x,
                        y: parent_placed.y,
                        width: parent_placed.width,
                        height: parent_placed.height,
                    },
                    parent_placed.clip,
                )?;
                let (w, h) = node.buffer_size.unwrap_or((base.width, base.height));
                if w == 0 || h == 0 {
                    return None;
                }
                Some(PlacedNode {
                    x: parent_buffer_x.saturating_add(dx),
                    y: parent_buffer_y.saturating_add(dy),
                    width: w,
                    height: h,
                    src_x: 0,
                    src_y: 0,
                    border: BorderStyle::default(),
                    clip,
                })
            }
        }
    }

    fn placed_layer(
        &self,
        hierarchy: &SurfaceHierarchy,
        key: SurfaceKey,
        wm: &Wm,
        layers: &LayerRegistry,
        commits: &[Layer],
    ) -> Option<Layer> {
        let base = commits
            .iter()
            .rev()
            .find(|layer| layer.surface == key)
            .copied()
            .or_else(|| self.core.scene.get(&key).copied())?;
        let placed = self.placed_node(hierarchy, key, wm, layers, commits)?;
        let mut layer = base;
        layer.x = placed.x;
        layer.y = placed.y;
        layer.tile_width = placed.width;
        layer.tile_height = placed.height;
        layer.src_x = placed.src_x;
        layer.src_y = placed.src_y;
        layer.border = placed.border;
        layer.clip = placed.clip;
        let root = hierarchy.root_of(key).unwrap_or(key);
        layer.dim = wm.window_dim(root);
        layer.opacity = self.wm_layer_opacity(wm, root);
        Some(layer)
    }

    fn push_subsurface_node(
        &self,
        hierarchy: &SurfaceHierarchy,
        key: SurfaceKey,
        wm: &Wm,
        layers: &LayerRegistry,
        commits: &[Layer],
        out: &mut Vec<Layer>,
    ) {
        let Some(node) = hierarchy.nodes.get(&key) else {
            return;
        };
        if !matches!(node.role, NodeRole::Subsurface) || !node.mapped {
            return;
        }
        let Some(layer) = self.placed_layer(hierarchy, key, wm, layers, commits) else {
            return;
        };
        let children = node.sub_children.clone();
        let split = node.sub_parent_pos.min(children.len());
        for child in &children[..split] {
            self.push_subsurface_node(hierarchy, *child, wm, layers, commits, out);
        }
        out.push(layer);
        for child in &children[split..] {
            self.push_subsurface_node(hierarchy, *child, wm, layers, commits, out);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn push_subsurface_side(
        &self,
        hierarchy: &SurfaceHierarchy,
        parent: SurfaceKey,
        below: bool,
        wm: &Wm,
        layers: &LayerRegistry,
        commits: &[Layer],
        out: &mut Vec<Layer>,
    ) {
        let Some(node) = hierarchy.nodes.get(&parent) else {
            return;
        };
        let children = node.sub_children.clone();
        let split = node.sub_parent_pos.min(children.len());
        let range = if below {
            &children[..split]
        } else {
            &children[split..]
        };
        for child in range {
            self.push_subsurface_node(hierarchy, *child, wm, layers, commits, out);
        }
    }

    fn push_popup_tree(
        &self,
        hierarchy: &SurfaceHierarchy,
        root: SurfaceKey,
        wm: &Wm,
        layers: &LayerRegistry,
        commits: &[Layer],
        out: &mut Vec<Layer>,
    ) {
        for popup in hierarchy.popup_descendants(root) {
            let Some(node) = hierarchy.nodes.get(&popup) else {
                continue;
            };
            let mapped = node.mapped;
            if !mapped {
                continue;
            }
            if let Some(layer) = self.placed_layer(hierarchy, popup, wm, layers, commits) {
                self.push_subsurface_side(hierarchy, popup, true, wm, layers, commits, out);
                out.push(layer);
                self.push_subsurface_side(hierarchy, popup, false, wm, layers, commits, out);
            }
        }
    }

    /// Authoritative desktop placement (visible output origin + content size)
    /// of one mapped toplevel in the current layout, including hidden
    /// workspaces. This is the same placement used by capture and hit testing:
    /// authorized window-local input adds the capture content coordinate to
    /// this visible output origin (never to the geometry origin, which the
    /// input mapping applies once when converting back to surface-local).
    pub(super) fn placed_toplevel_rect(&self, root: SurfaceKey) -> Option<(i32, i32, u32, u32)> {
        if !self.hierarchy.is_toplevel(root) {
            return None;
        }
        let placed = self.placed_node(&self.hierarchy, root, &self.wm, &self.layer_stack, &[])?;
        if placed.width == 0 || placed.height == 0 {
            return None;
        }
        Some((placed.x, placed.y, placed.width, placed.height))
    }

    /// Build the target toplevel's own mapped hierarchy layers (toplevel,
    /// attached mapped popups and mapped subsurfaces) with bounds covering the
    /// union of their visible rects. Popups are not clipped to the parent
    /// window (menus may extend left/up/right/down), while subsurfaces remain
    /// clipped to their parent. Unrelated windows, layer-shell panels and lock
    /// surfaces are never included and compositor borders/gaps are excluded.
    /// Layer coordinates are shifted to the union image origin; `origin_x/y`
    /// are signed window-relative offsets from the root's placed content origin.
    pub(super) fn capture_hierarchy_layers(&self, root: SurfaceKey) -> Option<CaptureHierarchy> {
        if !self.hierarchy.is_toplevel(root) {
            return None;
        }
        let placed = self.placed_node(&self.hierarchy, root, &self.wm, &self.layer_stack, &[])?;
        if placed.width == 0 || placed.height == 0 {
            return None;
        }
        let root_layer =
            self.placed_layer(&self.hierarchy, root, &self.wm, &self.layer_stack, &[])?;
        let mut raw = Vec::new();
        self.push_subsurface_side(
            &self.hierarchy,
            root,
            true,
            &self.wm,
            &self.layer_stack,
            &[],
            &mut raw,
        );
        raw.push(root_layer);
        self.push_subsurface_side(
            &self.hierarchy,
            root,
            false,
            &self.wm,
            &self.layer_stack,
            &[],
            &mut raw,
        );
        self.push_popup_tree(
            &self.hierarchy,
            root,
            &self.wm,
            &self.layer_stack,
            &[],
            &mut raw,
        );
        // Visible output-space rect per layer: placed tile intersected with its
        // existing clip (subsurfaces are parent-clipped; popups inherit parent
        // clip but not parent window geometry). Skip empty intersections.
        let mut visible: Vec<(Layer, i64, i64, i64, i64)> = Vec::with_capacity(raw.len());
        let mut min_x = i64::MAX;
        let mut min_y = i64::MAX;
        let mut max_x = i64::MIN;
        let mut max_y = i64::MIN;
        for layer in raw {
            let x0 = i64::from(layer.x);
            let y0 = i64::from(layer.y);
            let x1 = x0.checked_add(i64::from(layer.tile_width))?;
            let y1 = y0.checked_add(i64::from(layer.tile_height))?;
            let (mut vx0, mut vy0, mut vx1, mut vy1) = (x0, y0, x1, y1);
            if !layer.clip.is_none() {
                let cx0 = i64::from(layer.clip.x);
                let cy0 = i64::from(layer.clip.y);
                let cx1 = cx0.checked_add(i64::from(layer.clip.width))?;
                let cy1 = cy0.checked_add(i64::from(layer.clip.height))?;
                vx0 = vx0.max(cx0);
                vy0 = vy0.max(cy0);
                vx1 = vx1.min(cx1);
                vy1 = vy1.min(cy1);
            }
            if vx1 <= vx0 || vy1 <= vy0 {
                continue;
            }
            min_x = min_x.min(vx0);
            min_y = min_y.min(vy0);
            max_x = max_x.max(vx1);
            max_y = max_y.max(vy1);
            visible.push((layer, vx0, vy0, vx1, vy1));
        }
        if visible.is_empty() {
            return None;
        }
        let origin_x_i64 = min_x.checked_sub(i64::from(placed.x))?;
        let origin_y_i64 = min_y.checked_sub(i64::from(placed.y))?;
        let width_i64 = max_x.checked_sub(min_x)?;
        let height_i64 = max_y.checked_sub(min_y)?;
        if width_i64 <= 0 || height_i64 <= 0 {
            return None;
        }
        let origin_x = capture_shift(origin_x_i64);
        let origin_y = capture_shift(origin_y_i64);
        let width = u32::try_from(width_i64).unwrap_or(u32::MAX);
        let height = u32::try_from(height_i64).unwrap_or(u32::MAX);
        let mut out = Vec::with_capacity(visible.len());
        for (layer, ..) in visible {
            let mut local = layer;
            local.x = capture_shift(i64::from(layer.x).saturating_sub(min_x));
            local.y = capture_shift(i64::from(layer.y).saturating_sub(min_y));
            if !layer.clip.is_none() {
                local.clip.x = capture_shift(i64::from(layer.clip.x).saturating_sub(min_x));
                local.clip.y = capture_shift(i64::from(layer.clip.y).saturating_sub(min_y));
            }
            local.border = BorderStyle::default();
            out.push(local);
        }
        let regions: Vec<Option<SurfaceInputRegion>> = out
            .iter()
            .map(|layer| self.committed_input_region(layer.surface))
            .collect();
        let hierarchy_generation =
            capture_hierarchy_generation(origin_x, origin_y, width, height, &out, &regions);
        Some(CaptureHierarchy {
            layers: out,
            origin_x,
            origin_y,
            width,
            height,
            hierarchy_generation,
        })
    }

    /// Build the complete ordered visible layer set for the given tentative
    /// WM/layer state, hierarchy and pending commits.
    pub(super) fn build_visible_layers_with(
        &self,
        wm: &Wm,
        layers: &LayerRegistry,
        hierarchy: &SurfaceHierarchy,
        commits: &[Layer],
        removals: &BTreeSet<SurfaceKey>,
    ) -> Vec<Layer> {
        let mut out = Vec::new();
        let special_dim = wm.special_dim();
        let push_layer_surface = |key: SurfaceKey, dim: u8, out: &mut Vec<Layer>| {
            let base = match commits.iter().rev().find(|layer| layer.surface == key) {
                Some(layer) => *layer,
                None => match self.core.scene.get(&key) {
                    Some(layer) => *layer,
                    None => return,
                },
            };
            if let Some(mut layer) = self.layer_layer_for_in(layers, key, base) {
                layer.dim = dim;
                layer.opacity = MAX_WINDOW_OPACITY_MILLI;
                out.push(layer);
                self.push_popup_tree(hierarchy, key, wm, layers, commits, out);
            }
        };
        for kind in [LayerKind::Background, LayerKind::Bottom] {
            for key in layers.mapped_in_layer(kind) {
                push_layer_surface(key, special_dim, &mut out);
            }
        }
        let push_root = |key: SurfaceKey, out: &mut Vec<Layer>| {
            if removals.contains(&key) {
                return;
            }
            if hierarchy.is_toplevel(key) {
                if let Some(layer) = self.placed_layer(hierarchy, key, wm, layers, commits) {
                    self.push_subsurface_side(hierarchy, key, true, wm, layers, commits, out);
                    out.push(layer);
                    self.push_subsurface_side(hierarchy, key, false, wm, layers, commits, out);
                    self.push_popup_tree(hierarchy, key, wm, layers, commits, out);
                }
                return;
            }
            // Legacy/unknown regular key (no hierarchy node): previous
            // WM/unmanaged placement behavior.
            let base = match commits.iter().rev().find(|layer| layer.surface == key) {
                Some(layer) => *layer,
                None => match self.core.scene.get(&key) {
                    Some(layer) => *layer,
                    None => return,
                },
            };
            if self.config.wm_enabled {
                if let Some(mut layer) = self.wm_layer_for_in(wm, layers, key, base) {
                    layer.dim = wm.window_dim(key);
                    layer.opacity = self.wm_layer_opacity(wm, key);
                    out.push(layer);
                }
            } else {
                let mut layer = base;
                layer.dim = 0;
                layer.opacity = MAX_WINDOW_OPACITY_MILLI;
                out.push(layer);
            }
        };
        if self.config.wm_enabled {
            for key in wm.visible_windows() {
                push_root(key, &mut out);
            }
        } else {
            let lock_active = self.core.lock_active();
            let mut keys: Vec<SurfaceKey> = self
                .core
                .scene
                .keys()
                .filter(|key| {
                    (if lock_active {
                        !self.core.is_lock_scene_key(**key)
                    } else {
                        self.core.visible.contains(*key)
                    }) && !layers.contains(**key)
                        && !removals.contains(*key)
                        && !hierarchy.is_child(**key)
                })
                .copied()
                .collect();
            for layer in commits {
                if !layers.contains(layer.surface)
                    && !removals.contains(&layer.surface)
                    && !hierarchy.is_child(layer.surface)
                    && !self.core.is_lock_scene_key(layer.surface)
                    && !keys.contains(&layer.surface)
                {
                    keys.push(layer.surface);
                }
            }
            keys.sort();
            for key in keys {
                push_root(key, &mut out);
            }
        }
        for kind in [LayerKind::Top, LayerKind::Overlay] {
            for key in layers.mapped_in_layer(kind) {
                push_layer_surface(key, 0, &mut out);
            }
        }
        out
    }

    /// Pointer hit regions (bottom-to-top) matching the visible hierarchy
    /// scene, plus the active popup-grab target when mapped.
    pub(super) fn hierarchy_pointer_regions(&self) -> PointerRegions {
        if !self.hierarchy.is_complex() {
            return (Vec::new(), None);
        }
        let mut regions = Vec::new();
        for layer in self.core.visible_layers_ordered() {
            let key = layer.surface;
            let Some(node) = self.hierarchy.nodes.get(&key) else {
                continue;
            };
            if matches!(node.role, NodeRole::Layer) {
                continue;
            }
            if self.hierarchy.root_of(key).is_some_and(|root| {
                self.hierarchy
                    .nodes
                    .get(&root)
                    .is_some_and(|root_node| matches!(root_node.role, NodeRole::Layer))
            }) {
                // Layer-rooted popups and their subsurface descendants are
                // hit-tested in the layer band via `layer_popup_input_surfaces_for`.
                continue;
            }
            let mut rect = layer_input_mapping(&layer);
            if !layer.clip.is_none() {
                let Some(clipped) = rect.clip(
                    layer.clip.x,
                    layer.clip.y,
                    layer.clip.width,
                    layer.clip.height,
                ) else {
                    continue;
                };
                rect = clipped;
            }
            regions.push(self.pointer_input_surface(key, rect));
        }
        let grab = self
            .hierarchy
            .topmost_mapped_grabbing_popup()
            .and_then(|key| {
                let node = self.hierarchy.nodes.get(&key)?;
                match &node.role {
                    NodeRole::Popup(popup) if !popup.dismissed => {
                        let layer = self.core.scene.get(&key)?;
                        Some(self.pointer_input_surface(key, layer_input_mapping(layer)))
                    }
                    _ => None,
                }
            });
        (regions, grab)
    }

    pub(super) fn sync_hierarchy_pointer_input(&mut self) {
        let (regions, grab) = self.hierarchy_pointer_regions();
        let keyboard_grab = self.hierarchy.topmost_mapped_grabbing_popup();
        let delta = self
            .input
            .sync_hierarchy_surfaces(regions, grab, keyboard_grab);
        self.apply_input_delta(delta);
    }
}

fn intersect_clip_rect(a: ClipRect, b: ClipRect) -> Option<ClipRect> {
    if a.is_none() {
        return if b.is_none() { None } else { Some(b) };
    }
    if b.is_none() {
        return Some(a);
    }
    let ax1 = a.x.saturating_add(a.width.min(i32::MAX as u32) as i32);
    let ay1 = a.y.saturating_add(a.height.min(i32::MAX as u32) as i32);
    let bx1 = b.x.saturating_add(b.width.min(i32::MAX as u32) as i32);
    let by1 = b.y.saturating_add(b.height.min(i32::MAX as u32) as i32);
    let x0 = a.x.max(b.x);
    let y0 = a.y.max(b.y);
    let x1 = ax1.min(bx1);
    let y1 = ay1.min(by1);
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    Some(ClipRect {
        x: x0,
        y: y0,
        width: (x1 - x0) as u32,
        height: (y1 - y0) as u32,
    })
}

impl SessionState {
    /// Compute the popup configure geometry relative to its parent window
    /// geometry using the current accepted hierarchy placement.
    pub(super) fn popup_configure_geometry(
        &self,
        key: SurfaceKey,
        hierarchy: &SurfaceHierarchy,
    ) -> Option<PopupGeometry> {
        let node = hierarchy.nodes.get(&key)?;
        let NodeRole::Popup(popup) = &node.role else {
            return None;
        };
        let parent = node.parent?;
        let parent_placed =
            self.placed_node(hierarchy, parent, &self.wm, &self.layer_stack, &[])?;
        let layer_rooted = hierarchy
            .root_of(parent)
            .and_then(|root| hierarchy.nodes.get(&root))
            .is_some_and(|root_node| matches!(root_node.role, NodeRole::Layer));
        let target = if layer_rooted {
            (
                parent_placed.x.saturating_neg(),
                parent_placed.y.saturating_neg(),
                self.output_width().min(i32::MAX as u32) as i32,
                self.output_height().min(i32::MAX as u32) as i32,
            )
        } else {
            let area = self.usable_area_for(&self.layer_stack);
            (
                area.x.saturating_sub(parent_placed.x),
                area.y.saturating_sub(parent_placed.y),
                area.width as i32,
                area.height as i32,
            )
        };
        let mut positioner = popup.positioner.clone();
        // The anchor rectangle is relative to the parent window geometry and
        // is clamped inside it so the derived anchor point stays on the
        // parent window.
        let pw = parent_placed.width.min(i32::MAX as u32) as i32;
        let ph = parent_placed.height.min(i32::MAX as u32) as i32;
        if pw > 0 {
            positioner.anchor_x = positioner.anchor_x.clamp(0, pw - 1);
            positioner.anchor_width = positioner.anchor_width.clamp(1, pw - positioner.anchor_x);
        }
        if ph > 0 {
            positioner.anchor_y = positioner.anchor_y.clamp(0, ph - 1);
            positioner.anchor_height = positioner.anchor_height.clamp(1, ph - positioner.anchor_y);
        }
        Some(popup_geometry(&positioner, target))
    }

    pub(super) fn popup_state_mut(&mut self, key: SurfaceKey) -> Option<&mut PopupState> {
        match &mut self.hierarchy.nodes.get_mut(&key)?.role {
            NodeRole::Popup(popup) => Some(popup),
            _ => None,
        }
    }

    pub(super) fn popup_surface_id(&self, key: SurfaceKey) -> Option<ObjectId> {
        self.surfaces.get(&key).map(|surface| surface.id())
    }

    pub(super) fn send_popup_done(&mut self, key: SurfaceKey) {
        let Some(surface_id) = self.popup_surface_id(key) else {
            return;
        };
        if let Some(record) = self.xdg_records.get(&surface_id) {
            if let Some(popup) = &record.popup {
                popup.popup_done();
            }
        }
    }

    /// Dismiss every active grabbing popup in reverse creation order, sending
    /// popup_done and unmapping each one. Returns the removed scene keys.
    pub(super) fn dismiss_grabbing_popups(&mut self) -> Vec<SurfaceKey> {
        let grabbing = self.hierarchy.grabbing_popups();
        if grabbing.is_empty() {
            return Vec::new();
        }
        let mut removed = Vec::new();
        for key in grabbing {
            if let Some(popup) = self.popup_state_mut(key) {
                popup.grabbing = false;
                popup.grab_serial = None;
            }
            self.send_popup_done(key);
            removed.push(key);
        }
        self.remove_popup_nodes(&removed);
        self.bump_state_generation();
        removed
    }

    /// Dismiss a single popup (topmost grab or explicit destroy) and retire its
    /// subtree in reverse creation order. Parent grab state (if any) becomes
    /// the active grab again implicitly.
    pub(super) fn dismiss_popup(&mut self, key: SurfaceKey) -> Vec<SurfaceKey> {
        let mut keys = self
            .hierarchy
            .popup_descendants(key)
            .into_iter()
            .filter(|desc| *desc != key)
            .collect::<Vec<_>>();
        keys.sort_by_key(|desc| {
            std::cmp::Reverse(self.hierarchy.nodes.get(desc).map(|n| n.order).unwrap_or(0))
        });
        keys.push(key);
        for current in &keys {
            if let Some(popup) = self.popup_state_mut(*current) {
                popup.grabbing = false;
                popup.grab_serial = None;
                popup.dismissed = true;
            }
            self.send_popup_done(*current);
        }
        self.remove_popup_nodes(&keys);
        keys
    }

    /// Dismiss every live popup (used when the session locks). Sends
    /// popup_done in reverse creation order and removes their scene layers.
    pub(super) fn dismiss_all_popups(&mut self) -> Vec<SurfaceKey> {
        let mut popups: Vec<(SurfaceKey, u64)> = self
            .hierarchy
            .nodes
            .iter()
            .filter_map(|(key, node)| match node.role {
                NodeRole::Popup(_) => Some((*key, node.order)),
                _ => None,
            })
            .collect();
        if popups.is_empty() {
            return Vec::new();
        }
        popups.sort_by_key(|(_, order)| std::cmp::Reverse(*order));
        let keys: Vec<SurfaceKey> = popups.into_iter().map(|(key, _)| key).collect();
        for key in &keys {
            if let Some(popup) = self.popup_state_mut(*key) {
                popup.grabbing = false;
                popup.grab_serial = None;
                popup.dismissed = true;
            }
            self.send_popup_done(*key);
        }
        self.remove_popup_nodes(&keys);
        keys
    }

    pub(super) fn remove_popup_nodes(&mut self, keys: &[SurfaceKey]) {
        let mut removed = Vec::new();
        for key in keys {
            if let Some(node) = self.hierarchy.nodes.get_mut(key) {
                node.mapped = false;
                if let NodeRole::Popup(popup) = &mut node.role {
                    popup.dismissed = true;
                    popup.grabbing = false;
                }
            }
            for candidate in self.hierarchy.subtree_keys(*key) {
                if !removed.contains(&candidate) {
                    removed.push(candidate);
                }
            }
        }
        for key in &removed {
            self.hierarchy.remove_node(*key);
        }
        if !removed.is_empty() {
            self.refresh_scene_after_hierarchy_change(&removed);
        }
    }

    /// Dismiss and detach every popup attached to a layer surface root,
    /// sending popup_done to Popup nodes in reverse creation order and retiring
    /// the complete mixed popup/subsurface subtree. The layer root itself is
    /// retained so the surface can remap with the same protocol identity.
    pub(super) fn dismiss_layer_popups(&mut self, root: SurfaceKey) -> Vec<SurfaceKey> {
        let mut popups = self.hierarchy.popup_descendants(root);
        popups.sort_by_key(|key| {
            std::cmp::Reverse(self.hierarchy.nodes.get(key).map(|n| n.order).unwrap_or(0))
        });
        let mut removed = Vec::new();
        for popup in &popups {
            for candidate in self.hierarchy.subtree_keys(*popup) {
                if !removed.contains(&candidate) {
                    removed.push(candidate);
                }
            }
        }
        for key in &popups {
            if let Some(popup) = self.popup_state_mut(*key) {
                popup.grabbing = false;
                popup.grab_serial = None;
                popup.dismissed = true;
            }
            self.send_popup_done(*key);
        }
        for key in &removed {
            self.hierarchy.remove_node(*key);
        }
        removed
    }

    pub(super) fn remove_core_scenes(&mut self, keys: &[SurfaceKey]) {
        for key in keys {
            if self.core.scene.contains_key(key) || self.core.visible.contains(key) {
                if let Ok(effects) = self.core.reduce(Event::RemoveSurface { surface: *key }) {
                    self.bump_state_generation();
                    self.apply_effects(effects, 0);
                }
            }
        }
    }

    pub(super) fn scene_removal_present(
        &self,
        keys: &[SurfaceKey],
        removals: &BTreeSet<SurfaceKey>,
    ) -> bool {
        keys.iter().any(|key| {
            self.core.scene.contains_key(key)
                || self.core.visible.contains(key)
                || removals.contains(key)
        })
    }

    pub(super) fn add_scene_removals(
        &self,
        removals: &mut BTreeSet<SurfaceKey>,
        keys: &[SurfaceKey],
    ) {
        for key in keys {
            if (removals.contains(key)
                || self.core.scene.contains_key(key)
                || self.core.visible.contains(key))
                && removals.len() < MAX_LAYERS
            {
                removals.insert(*key);
            }
        }
    }

    /// Build one hierarchy/toplevel pointer hit record with the surface's
    /// committed input region.
    pub(super) fn pointer_input_surface(
        &self,
        surface: SurfaceKey,
        rect: InputRect,
    ) -> HierarchyInputSurface {
        HierarchyInputSurface {
            surface,
            rect,
            input_region: self.committed_input_region(surface),
        }
    }

    /// Read the committed `wl_surface.set_input_region` for a mapped surface
    /// and convert its ordered add/subtract rectangles into the bounded pure
    /// [`SurfaceInputRegion`]. `None` means no region was set (whole surface).
    /// Non-positive rectangles are skipped; more than
    /// `MAX_INPUT_REGION_RECTS` positive rectangles fail closed
    /// (click-through) rather than being truncated.
    pub(super) fn committed_input_region(&self, key: SurfaceKey) -> Option<SurfaceInputRegion> {
        let surface = self.surfaces.get(&key)?;
        let committed = with_states(surface, |states| {
            states
                .cached_state
                .get::<SurfaceAttributes>()
                .current()
                .input_region
                .clone()
        });
        committed.map(|region| {
            SurfaceInputRegion::from_rects(region.rects.into_iter().filter_map(|(kind, rect)| {
                let op = match kind {
                    RectangleKind::Add => InputRegionOp::Add,
                    RectangleKind::Subtract => InputRegionOp::Subtract,
                };
                InputRegionRect::new(op, rect.loc.x, rect.loc.y, rect.size.w, rect.size.h)
            }))
        })
    }

    pub(super) fn layer_popup_input_surfaces_for(
        &self,
        layers: &LayerRegistry,
    ) -> Vec<LayerPopupInputSurface> {
        let mut out = Vec::new();
        for (key, node) in &self.hierarchy.nodes {
            if !node.mapped {
                continue;
            }
            match &node.role {
                NodeRole::Popup(popup) if !popup.dismissed => {}
                NodeRole::Subsurface => {}
                _ => continue,
            }
            let Some(root) = self.hierarchy.root_of(*key) else {
                continue;
            };
            let Some(root_node) = self.hierarchy.nodes.get(&root) else {
                continue;
            };
            if !matches!(root_node.role, NodeRole::Layer) {
                continue;
            }
            let Some(layer_surface) = layers.get(root) else {
                continue;
            };
            let Some(placed) = self.placed_node(&self.hierarchy, *key, &self.wm, layers, &[])
            else {
                continue;
            };
            if placed.width == 0 || placed.height == 0 {
                continue;
            }
            let mut rect = placed.input_mapping();
            if !placed.clip.is_none() {
                let Some(clipped) = rect.clip(
                    placed.clip.x,
                    placed.clip.y,
                    placed.clip.width,
                    placed.clip.height,
                ) else {
                    continue;
                };
                rect = clipped;
            }
            let order = self
                .core
                .visible_stack_index(*key)
                .map(u64::from)
                .unwrap_or(node.order);
            out.push(LayerPopupInputSurface {
                surface: *key,
                parent: root,
                rect,
                input_region: self.committed_input_region(*key),
                layer: layer_surface.state.layer,
                parent_order: layer_surface.order,
                order,
            });
        }
        out
    }
}

impl SessionState {
    /// Apply a hierarchy-only change (geometry/reposition/removal) by
    /// recomputing the complete visible scene without new content snapshots.
    pub(super) fn refresh_scene_after_hierarchy_change(&mut self, removals: &[SurfaceKey]) {
        if self.core.lock_active() && self.lock_phase != SessionLockPhase::Unlocked {
            for key in removals {
                if self.core.scene.contains_key(key) {
                    if let Ok(effects) = self.core.reduce(Event::RemoveSurface { surface: *key }) {
                        self.bump_state_generation();
                        self.apply_effects(effects, 0);
                    }
                }
            }
            self.sync_layer_input();
            return;
        }
        if self.pending_target.is_some() {
            let _ = self.wm_retry_pending();
        }
        if self.pending_target.is_some() {
            self.set_last_error("hierarchy refresh deferred: pending scene transaction");
            return;
        }
        let remove_set: BTreeSet<SurfaceKey> = removals.iter().copied().collect();
        let visible = self.build_visible_layers_with(
            &self.wm,
            &self.layer_stack,
            &self.hierarchy,
            &[],
            &remove_set,
        );
        let before_generation = self.core.scene_generation;
        let before_coalesced = self.core.scene_coalesced;
        match self.core.reduce(Event::WmTransaction {
            commits: Vec::new(),
            remove: removals.to_vec(),
            visible,
            callback_pending: false,
        }) {
            Ok(effects) => {
                if self.core.scene_generation != before_generation
                    || self.core.scene_coalesced > before_coalesced
                {
                    self.bump_state_generation();
                }
                self.apply_effects(effects, 0);
                if self.config.wm_enabled {
                    self.wm_sync_input();
                }
                self.sync_layer_input();
                self.sync_hierarchy_pointer_input();
            }
            Err(err) => {
                self.set_last_error(format!("hierarchy refresh rejected: {err:?}"));
            }
        }
    }

    pub(super) fn ensure_initial_configure_surface(
        &mut self,
        surface: &wl_surface::WlSurface,
    ) -> bool {
        let sid = surface.id();
        let Some((role, initial, xdg_surface, _wm_base, toplevel, popup, serial)) =
            self.xdg_records.get(&sid).map(|record| {
                (
                    record.role_kind,
                    record.initial_configure_sent,
                    record.xdg_surface.clone(),
                    record.wm_base.clone(),
                    record.toplevel.clone(),
                    record.popup.clone(),
                    record.serial,
                )
            })
        else {
            return false;
        };
        if initial {
            return true;
        }
        let key = self.surface_keys.get(&sid).copied();
        match role {
            XdgRoleKind::Toplevel => {
                let Some(toplevel) = toplevel else {
                    return false;
                };
                toplevel.configure(0, 0, Vec::new());
                let serial = next_config_serial(serial);
                xdg_surface.configure(serial);
                if let Some(record) = self.xdg_records.get_mut(&sid) {
                    record.serial = serial;
                    record.initial_configure_sent = true;
                }
                true
            }
            XdgRoleKind::Popup => {
                let Some(key) = key else {
                    return false;
                };
                let Some(node) = self.hierarchy.nodes.get(&key).cloned() else {
                    return false;
                };
                let Some(parent) = node.parent else {
                    return false;
                };
                let parent_mapped = self
                    .hierarchy
                    .nodes
                    .get(&parent)
                    .is_some_and(|node| node.mapped);
                if !parent_mapped {
                    // Deferred until the parent maps; never terminate a valid
                    // client that creates a popup before its parent is mapped.
                    return false;
                }
                let Some(geometry) = self.popup_configure_geometry(key, &self.hierarchy) else {
                    return false;
                };
                let Some(popup) = popup else {
                    return false;
                };
                let serial = next_config_serial(serial);
                popup.configure(
                    geometry.x,
                    geometry.y,
                    geometry.width.min(i32::MAX as u32) as i32,
                    geometry.height.min(i32::MAX as u32) as i32,
                );
                xdg_surface.configure(serial);
                if let Some(record) = self.xdg_records.get_mut(&sid) {
                    record.serial = serial;
                    record.initial_configure_sent = true;
                    record.configured = false;
                }
                if let Some(popup_state) = self.popup_state_mut(key) {
                    popup_state.configured = Some(geometry);
                    popup_state.configures.push((serial, geometry));
                    if popup_state.configures.len() > 8 {
                        popup_state.configures.remove(0);
                    }
                }
                self.bump_state_generation();
                true
            }
        }
    }

    pub(super) fn handle_popup_ack_configure(&mut self, surface_id: &ObjectId, serial: u32) {
        let Some(key) = self.surface_keys.get(surface_id).copied() else {
            return;
        };
        let Some(popup) = self.popup_state_mut(key) else {
            return;
        };
        let mut applied = None;
        popup.configures.retain(|(configure_serial, geometry)| {
            if *configure_serial <= serial {
                applied = Some(*geometry);
                false
            } else {
                true
            }
        });
        let Some(geometry) = applied else {
            return;
        };
        popup.applied = Some(geometry);
        let mapped = self
            .hierarchy
            .nodes
            .get(&key)
            .is_some_and(|node| node.mapped);
        if mapped {
            self.refresh_scene_after_hierarchy_change(&[]);
        }
    }

    pub(super) fn send_popup_configure(
        &mut self,
        key: SurfaceKey,
        geometry: PopupGeometry,
    ) -> Option<u32> {
        let sid = self.popup_surface_id(key)?;
        let (popup_res, xdg_surface, serial) = {
            let record = self.xdg_records.get(&sid)?;
            let serial = next_config_serial(record.serial);
            (record.popup.clone()?, record.xdg_surface.clone(), serial)
        };
        popup_res.configure(
            geometry.x,
            geometry.y,
            geometry.width.min(i32::MAX as u32) as i32,
            geometry.height.min(i32::MAX as u32) as i32,
        );
        xdg_surface.configure(serial);
        if let Some(record) = self.xdg_records.get_mut(&sid) {
            record.serial = serial;
        }
        if let Some(popup) = self.popup_state_mut(key) {
            popup.configured = Some(geometry);
            popup.configures.push((serial, geometry));
            if popup.configures.len() > 8 {
                popup.configures.remove(0);
            }
        }
        self.bump_state_generation();
        Some(serial)
    }

    pub(super) fn handle_popup_reposition(
        &mut self,
        key: SurfaceKey,
        positioner: Positioner,
        token: u32,
    ) -> Result<(), (xdg_wm_base::Error, &'static str)> {
        let Some(node) = self.hierarchy.nodes.get(&key) else {
            return Err((xdg_wm_base::Error::InvalidSurfaceState, "popup is not live"));
        };
        if !matches!(node.role, NodeRole::Popup(_)) {
            return Err((xdg_wm_base::Error::InvalidSurfaceState, "not a popup"));
        }
        if let Some(popup) = self.popup_state_mut(key) {
            popup.positioner = positioner;
        }
        let Some(geometry) = self.popup_configure_geometry(key, &self.hierarchy) else {
            return Err((
                xdg_wm_base::Error::InvalidSurfaceState,
                "popup parent placement is unavailable",
            ));
        };
        let sid = self.popup_surface_id(key).ok_or((
            xdg_wm_base::Error::InvalidSurfaceState,
            "popup surface is unavailable",
        ))?;
        let popup_res = self
            .xdg_records
            .get(&sid)
            .and_then(|record| record.popup.clone())
            .ok_or((
                xdg_wm_base::Error::InvalidSurfaceState,
                "popup resource gone",
            ))?;
        popup_res.repositioned(token);
        self.send_popup_configure(key, geometry);
        Ok(())
    }

    /// Gracefully deny a popup grab: immediately dismiss the popup subtree
    /// with popup_done, retire hierarchy/scene/input state and bump the state
    /// generation without posting a protocol error or disconnecting.
    pub(super) fn deny_popup_grab(&mut self, key: SurfaceKey) {
        let all = self.hierarchy.subtree_keys(key);
        let mut popups: Vec<(SurfaceKey, u64)> = all
            .iter()
            .filter_map(|candidate| {
                let node = self.hierarchy.nodes.get(candidate)?;
                matches!(node.role, NodeRole::Popup(_)).then_some((*candidate, node.order))
            })
            .collect();
        popups.sort_by_key(|(_, order)| std::cmp::Reverse(*order));
        for (popup, _) in &popups {
            if let Some(state) = self.popup_state_mut(*popup) {
                state.grabbing = false;
                state.grab_serial = None;
                state.dismissed = true;
            }
            self.send_popup_done(*popup);
        }
        for current in &all {
            self.hierarchy.remove_node(*current);
        }
        self.refresh_scene_after_hierarchy_change(&all);
        self.bump_state_generation();
        self.sync_layer_input();
        self.sync_hierarchy_pointer_input();
    }

    pub(super) fn handle_popup_grab(
        &mut self,
        key: SurfaceKey,
        seat_id: ObjectId,
        serial: u32,
    ) -> Result<(), (xdg_popup::Error, &'static str)> {
        let Some(node) = self.hierarchy.nodes.get(&key).cloned() else {
            return Err((xdg_popup::Error::InvalidGrab, "popup is not live"));
        };
        let NodeRole::Popup(popup) = node.role else {
            return Err((xdg_popup::Error::InvalidGrab, "not a popup"));
        };
        if node.mapped || popup.dismissed {
            return Err((
                xdg_popup::Error::InvalidGrab,
                "grab requested after mapping",
            ));
        }
        let Some(parent) = node.parent else {
            return Err((xdg_popup::Error::InvalidGrab, "popup has no parent"));
        };
        let parent_node = self.hierarchy.nodes.get(&parent).cloned();
        let Some(parent_node) = parent_node else {
            return Err((xdg_popup::Error::InvalidGrab, "parent is not live"));
        };
        if !parent_node.mapped {
            return Err((xdg_popup::Error::InvalidGrab, "parent is not mapped"));
        }
        if let NodeRole::Popup(parent_popup) = &parent_node.role {
            if !parent_popup.grabbing || parent_popup.dismissed {
                return Err((
                    xdg_popup::Error::InvalidGrab,
                    "parent popup has no active grab",
                ));
            }
        }
        if self.core.lock_active() || self.lock_phase != SessionLockPhase::Unlocked {
            self.deny_popup_grab(key);
            return Ok(());
        }
        if serial == 0 {
            self.deny_popup_grab(key);
            return Ok(());
        }
        let seat = self
            .seat_bindings
            .iter()
            .find(|(id, _, _)| *id == seat_id)
            .map(|(_, owner, token)| (*owner, *token));
        let Some((seat_owner, seat_token)) = seat else {
            self.deny_popup_grab(key);
            return Ok(());
        };
        if seat_owner != key.connection {
            self.deny_popup_grab(key);
            return Ok(());
        }
        let root = self.hierarchy.root_of(key);
        let authorized = {
            let hierarchy = &self.hierarchy;
            self.input
                .authorize_serial(serial, key.connection, seat_token, |surface| {
                    root.is_some() && hierarchy.root_of(surface) == root
                })
                .is_ok()
        };
        if !authorized {
            self.deny_popup_grab(key);
            return Ok(());
        }
        if let Some(state) = self.popup_state_mut(key) {
            state.grabbing = true;
            state.grab_serial = Some(serial);
        }
        self.bump_state_generation();
        self.sync_hierarchy_pointer_input();
        Ok(())
    }

    /// Send initial configure to popups whose parent became mapped after the
    /// popup's own initial bufferless commit (deferred without error).
    pub(super) fn send_deferred_popup_configures(&mut self) {
        if self.core.lock_active() && self.lock_phase != SessionLockPhase::Unlocked {
            return;
        }
        let keys: Vec<SurfaceKey> = self
            .hierarchy
            .nodes
            .iter()
            .filter_map(|(key, node)| {
                let NodeRole::Popup(popup) = &node.role else {
                    return None;
                };
                if popup.dismissed {
                    return None;
                }
                let parent_mapped = node
                    .parent
                    .and_then(|parent| self.hierarchy.nodes.get(&parent))
                    .is_some_and(|parent| parent.mapped);
                if !parent_mapped {
                    return None;
                }
                let sid = self.surfaces.get(key)?.id();
                let needs = self
                    .xdg_records
                    .get(&sid)
                    .is_some_and(|record| !record.initial_configure_sent);
                needs.then_some(*key)
            })
            .collect();
        for key in keys {
            if let Some(surface) = self.surfaces.get(&key).cloned() {
                let _ = self.ensure_initial_configure_surface(&surface);
            }
        }
    }

    /// Reconstrain mapped reactive popups after parent/layout geometry changed.
    /// The new geometry is sent as a configure event; placement only changes
    /// when the client acknowledges the new serial.
    pub(super) fn reconstrain_reactive_popups(&mut self) {
        if self.core.lock_active() && self.lock_phase != SessionLockPhase::Unlocked {
            return;
        }
        let keys: Vec<SurfaceKey> = self
            .hierarchy
            .nodes
            .iter()
            .filter_map(|(key, node)| match &node.role {
                NodeRole::Popup(popup)
                    if node.mapped && !popup.dismissed && popup.positioner.reactive =>
                {
                    Some(*key)
                }
                _ => None,
            })
            .collect();
        for key in keys {
            let current = match self.hierarchy.nodes.get(&key).map(|node| &node.role) {
                Some(NodeRole::Popup(popup)) => popup.configured,
                _ => continue,
            };
            let Some(geometry) = self.popup_configure_geometry(key, &self.hierarchy) else {
                continue;
            };
            if current != Some(geometry) {
                self.send_popup_configure(key, geometry);
            }
        }
    }

    pub(super) fn popup_is_topmost(&self, key: SurfaceKey) -> bool {
        let Some(node) = self.hierarchy.nodes.get(&key) else {
            return true;
        };
        let Some(root) = self.hierarchy.root_of(key) else {
            return true;
        };
        !self.hierarchy.nodes.iter().any(|(other, other_node)| {
            if *other == key || other_node.order <= node.order {
                return false;
            }
            if !matches!(other_node.role, NodeRole::Popup(_)) {
                return false;
            }
            let dismissed = matches!(&other_node.role, NodeRole::Popup(p) if p.dismissed);
            !dismissed && self.hierarchy.root_of(*other) == Some(root)
        })
    }

    pub(super) fn destroy_popup_cleanup(&mut self, key: SurfaceKey) -> Vec<SurfaceKey> {
        let removed = self.hierarchy.subtree_keys(key);
        for current in &removed {
            self.hierarchy.remove_node(*current);
        }
        self.refresh_scene_after_hierarchy_change(&removed);
        removed
    }

    pub(super) fn retire_hierarchy_nodes(
        &mut self,
        key: SurfaceKey,
        dismiss_popups: bool,
    ) -> Vec<SurfaceKey> {
        let all = self.hierarchy.subtree_keys(key);
        let mut popups: Vec<(SurfaceKey, u64)> = all
            .iter()
            .filter_map(|candidate| {
                let node = self.hierarchy.nodes.get(candidate)?;
                match node.role {
                    NodeRole::Popup(_) => Some((*candidate, node.order)),
                    _ => None,
                }
            })
            .collect();
        popups.sort_by_key(|(_, order)| std::cmp::Reverse(*order));
        if dismiss_popups {
            for (popup, _) in &popups {
                self.send_popup_done(*popup);
            }
        }
        for (popup, _) in &popups {
            if let Some(state) = self.popup_state_mut(*popup) {
                state.grabbing = false;
                state.grab_serial = None;
                state.dismissed = true;
            }
        }
        for current in &all {
            self.hierarchy.remove_node(*current);
        }
        all
    }

    pub(super) fn on_surface_forgotten(&mut self, key: SurfaceKey) {
        self.hierarchy.forget_pending(key);
    }

    pub(super) fn on_xdg_surface_gone(&mut self, surface_id: &ObjectId) {
        let Some(key) = self.surface_keys.get(surface_id).copied() else {
            return;
        };
        if self.hierarchy.nodes.contains_key(&key) {
            let removed = self.retire_hierarchy_nodes(key, true);
            let child_keys: Vec<SurfaceKey> = removed
                .into_iter()
                .filter(|removed_key| *removed_key != key)
                .collect();
            if !child_keys.is_empty() {
                self.refresh_scene_after_hierarchy_change(&child_keys);
            }
        }
    }

    pub(super) fn on_subsurface_gone(&mut self, key: SurfaceKey) {
        self.hierarchy.forget_pending(key);
        if self.hierarchy.is_subsurface(key) {
            let removed = self.retire_hierarchy_nodes(key, true);
            self.refresh_scene_after_hierarchy_change(&removed);
        }
    }

    fn snapshot_commit_layer(
        &mut self,
        key: SurfaceKey,
        buffer: wl_buffer::WlBuffer,
        damage: &CommittedDamage,
    ) -> Option<Layer> {
        let class = crate::core::SnapshotClass::Client;
        let (live_bytes, budget) = self.snapshot_accounting(class);
        let snapshot_result = self.create_snapshot(&buffer, class, live_bytes, budget);
        buffer.release();
        match snapshot_result {
            Ok(mut entry) => {
                let snapshot_id = SnapshotId(self.next_snapshot_id);
                self.next_snapshot_id = self.next_snapshot_id.saturating_add(1);
                let generation = self
                    .generations
                    .entry(key)
                    .and_modify(|g| *g = g.saturating_add(1))
                    .or_insert(1);
                let generation = *generation;
                let (width, height, format) = (entry.width, entry.height, entry.format);
                entry.damage = damage.normalize(width, height);
                self.snapshots.insert(snapshot_id, entry);
                Some(Layer {
                    surface: key,
                    snapshot: snapshot_id,
                    generation,
                    width,
                    height,
                    x: 0,
                    y: 0,
                    tile_width: width,
                    tile_height: height,
                    format,
                    border: BorderStyle::default(),
                    src_x: 0,
                    src_y: 0,
                    clip: ClipRect::NONE,
                    dim: 0,
                    opacity: MAX_WINDOW_OPACITY_MILLI,
                })
            }
            Err(reason) => {
                if reason == "aggregate snapshot budget exceeded" {
                    self.record_journal(JournalEvent::SnapshotBudgetRefused {
                        live_bytes,
                        budget_bytes: budget,
                    });
                } else {
                    self.record_journal(JournalEvent::SnapshotRejected {
                        reason: super::snapshot::snapshot_reject_reason(&reason),
                    });
                }
                self.set_last_error(format!("snapshot rejected: {reason}"));
                None
            }
        }
    }

    fn release_commit_layers(&mut self, layers: &[Layer]) {
        for layer in layers {
            self.release_snapshot(layer.snapshot);
        }
    }

    fn complete_commit_items(
        &mut self,
        items: &mut [StagedCommit],
        root_callbacks: Vec<wl_callback::WlCallback>,
    ) {
        for item in items.iter_mut() {
            if let Some(BufferAssignment::NewBuffer(buffer)) = item.buffer.take() {
                buffer.release();
            }
        }
        self.complete_callbacks_now(root_callbacks);
        let taken: Vec<_> = items
            .iter_mut()
            .map(|item| std::mem::take(&mut item.callbacks))
            .collect();
        for callbacks in taken {
            self.complete_callbacks_now(callbacks);
        }
    }

    /// Full authority commit handling used whenever the surface hierarchy or
    /// window geometry is active. Applies a root surface commit and any
    /// synchronized subsurface commits from the same Wayland transaction as
    /// one atomic scene update.
    pub(super) fn apply_hierarchy_commit(
        &mut self,
        root_surface: &wl_surface::WlSurface,
        root_key: SurfaceKey,
        root_buffer: Option<BufferAssignment>,
        root_callbacks: Vec<wl_callback::WlCallback>,
        root_damage: CommittedDamage,
        mut staged: Vec<StagedCommit>,
    ) {
        let root_sid = root_surface.id();
        let Some(root_node) = self.hierarchy.nodes.get(&root_key).cloned() else {
            if let Some(BufferAssignment::NewBuffer(buffer)) = root_buffer {
                buffer.release();
            }
            self.complete_callbacks_now(root_callbacks);
            self.complete_commit_items(&mut staged, Vec::new());
            return;
        };
        if matches!(&root_node.role, NodeRole::Popup(popup) if popup.dismissed) {
            Self::release_buffer_assignment(root_buffer);
            self.complete_callbacks_now(root_callbacks);
            self.complete_commit_items(&mut staged, Vec::new());
            return;
        }
        if matches!(root_node.role, NodeRole::Popup(_)) && root_node.parent.is_none() {
            if let Some(record) = self.xdg_records.get(&root_sid) {
                record.xdg_surface.post_error(
                    xdg_surface::Error::NotConstructed,
                    "xdg_popup has no parent",
                );
            }
            self.fail_hierarchy_items(root_buffer, root_callbacks, staged);
            self.hierarchy.remove_node(root_key);
            return;
        }
        if self.core.lock_active()
            && self.lock_phase != SessionLockPhase::Unlocked
            && matches!(root_node.role, NodeRole::Popup(_))
        {
            Self::release_buffer_assignment(root_buffer);
            self.fail_hierarchy_items(None, root_callbacks, staged);
            self.dismiss_popup(root_key);
            return;
        }
        let xdg_info = self.xdg_records.get(&root_sid).map(|record| {
            (
                record.role_kind,
                record.initial_configure_sent,
                record.configured,
                record.xdg_surface.clone(),
                record.wm_base.clone(),
            )
        });
        let root_has_buffer = matches!(&root_buffer, Some(BufferAssignment::NewBuffer(_)));
        if let Some((role_kind, initial, configured, xdg_surface, wm_base)) = &xdg_info {
            if root_has_buffer && !initial {
                xdg_surface.post_error(
                    xdg_surface::Error::UnconfiguredBuffer,
                    "buffer committed before initial configure",
                );
                self.fail_hierarchy_items(root_buffer, root_callbacks, staged);
                return;
            }
            if root_has_buffer && !configured {
                xdg_surface.post_error(
                    xdg_surface::Error::UnconfiguredBuffer,
                    "buffer committed before configure ack",
                );
                self.fail_hierarchy_items(root_buffer, root_callbacks, staged);
                return;
            }
            if !initial && !self.ensure_initial_configure_surface(root_surface) {
                self.fail_hierarchy_items(root_buffer, root_callbacks, staged);
                return;
            }
            if *role_kind == XdgRoleKind::Popup && root_has_buffer {
                let parent_mapped = root_node
                    .parent
                    .and_then(|parent| self.hierarchy.nodes.get(&parent))
                    .is_some_and(|node| node.mapped);
                let applied = matches!(&root_node.role, NodeRole::Popup(popup) if popup.applied.is_some() && !popup.dismissed);
                if !parent_mapped {
                    wm_base.post_error(
                        xdg_wm_base::Error::InvalidPopupParent,
                        "popup parent is not mapped",
                    );
                    self.fail_hierarchy_items(root_buffer, root_callbacks, staged);
                    return;
                }
                if !applied {
                    xdg_surface.post_error(
                        xdg_surface::Error::UnconfiguredBuffer,
                        "popup buffer committed before configure ack",
                    );
                    self.fail_hierarchy_items(root_buffer, root_callbacks, staged);
                    return;
                }
            }
        }
        let pending_geometry = self
            .xdg_records
            .get(&root_sid)
            .and_then(|record| record.pending_geometry);
        let stored_committed_geometry = self
            .xdg_records
            .get(&root_sid)
            .and_then(|record| record.committed_geometry);
        let mut committed_geometry = pending_geometry.or(stored_committed_geometry);
        let staged_present = !staged.is_empty();
        // Clone-free content-only path for an already-mapped toplevel without
        // hierarchy/geometry/removal changes (common while popups/subsurfaces
        // exist elsewhere in the session): reuse the authoritative hierarchy
        // and WM state directly and update only the mapped node size.
        let fast_content = !self.core.lock_active()
            && pending_geometry.is_none()
            && stored_committed_geometry.is_none()
            && staged.is_empty()
            && matches!(root_node.role, NodeRole::Toplevel)
            && root_node.mapped
            && root_has_buffer
            && self.pending_target.is_none()
            && (!self.config.wm_enabled || self.wm.contains(root_key));
        if fast_content {
            if let Some(BufferAssignment::NewBuffer(buffer)) = &root_buffer {
                let Some(layer) =
                    self.snapshot_commit_layer(root_key, buffer.clone(), &root_damage)
                else {
                    self.rejected_commits = self.rejected_commits.saturating_add(1);
                    self.record_journal(JournalEvent::CommitRejected {
                        reason: state_error_code(&StateError::InvalidGeometry),
                    });
                    self.complete_callbacks_now(root_callbacks);
                    return;
                };
                let (width, height) = (layer.width, layer.height);
                let visible = self.build_visible_layers_with(
                    &self.wm,
                    &self.layer_stack,
                    &self.hierarchy,
                    &[layer],
                    &BTreeSet::new(),
                );
                let callback_pending = visible.iter().any(|l| l.surface == root_key);
                let root_placed = visible.iter().find(|l| l.surface == root_key).copied();
                let before_generation = self.core.scene_generation;
                let before_coalesced = self.core.scene_coalesced;
                match self.core.reduce(Event::WmTransaction {
                    commits: vec![layer],
                    remove: Vec::new(),
                    visible,
                    callback_pending,
                }) {
                    Ok(effects) => {
                        self.mark_hierarchy_node_mapped(root_key, width, height);
                        if self.config.wm_enabled {
                            self.wm_tx_accepted = self.wm_tx_accepted.saturating_add(1);
                        }
                        if !callback_pending {
                            self.hidden_commits = self.hidden_commits.saturating_add(1);
                        }
                        if callback_pending && !root_callbacks.is_empty() {
                            if let Some(seq) = effects.iter().find_map(|effect| match effect {
                                Effect::Committed { seq } => Some(*seq),
                                _ => None,
                            }) {
                                self.callbacks
                                    .insert(seq, (root_key.connection, root_callbacks));
                            } else {
                                self.complete_callbacks_now(root_callbacks);
                            }
                        } else {
                            self.complete_callbacks_now(root_callbacks);
                        }
                        if self.core.scene_generation != before_generation
                            || self.core.scene_coalesced > before_coalesced
                        {
                            self.bump_state_generation();
                            self.wm_note_scene_journal(
                                WmSceneOutcome::Accepted,
                                before_generation,
                                before_coalesced,
                            );
                        }
                        self.apply_effects(effects, 0);
                        if self.config.wm_enabled {
                            self.wm_sync_input();
                        } else if let Some(layer) = root_placed {
                            let rect = layer_input_mapping(&layer);
                            let region = self.committed_input_region(root_key);
                            match self.input.map_toplevel(root_key, rect, region) {
                                Ok(delta) => self.apply_input_delta(delta),
                                Err(err) => {
                                    self.set_last_error(format!("input map rejected: {err}"))
                                }
                            }
                        }
                        self.sync_layer_input();
                        self.sync_hierarchy_pointer_input();
                        self.send_deferred_popup_configures();
                        self.reconstrain_reactive_popups();
                    }
                    Err(err) => {
                        self.release_snapshot(layer.snapshot);
                        self.rejected_commits = self.rejected_commits.saturating_add(1);
                        self.record_journal(JournalEvent::CommitRejected {
                            reason: state_error_code(&err),
                        });
                        self.set_last_error(format!("commit rejected: {err:?}"));
                        self.complete_callbacks_now(root_callbacks);
                    }
                }
                return;
            }
        }
        let mut candidate = self.hierarchy.clone();
        let mut items: Vec<StagedCommit> = Vec::with_capacity(staged.len() + 1);
        items.push(StagedCommit {
            key: root_key,
            buffer: root_buffer,
            callbacks: root_callbacks,
            damage: root_damage,
        });
        items.append(&mut staged);
        let connection = root_key.connection;
        let mut commits: Vec<Layer> = Vec::new();
        let mut callbacks: Vec<wl_callback::WlCallback> = Vec::new();
        let mut complete_now: Vec<wl_callback::WlCallback> = Vec::new();
        let mut remove_keys: Vec<SurfaceKey> = Vec::new();
        let mut popup_done_keys: Vec<SurfaceKey> = Vec::new();
        let mut geometry_changed = false;
        let mut root_unmapped = false;
        let mut item_failed = false;
        for (index, item) in items.iter_mut().enumerate() {
            let key = item.key;
            let is_root = index == 0;
            if !candidate.nodes.contains_key(&key) {
                if let Some(BufferAssignment::NewBuffer(buffer)) = item.buffer.take() {
                    buffer.release();
                }
                complete_now.append(&mut item.callbacks);
                continue;
            }
            match item.buffer.take() {
                Some(BufferAssignment::NewBuffer(buffer)) => {
                    if item_failed {
                        buffer.release();
                        complete_now.append(&mut item.callbacks);
                        continue;
                    }
                    let dismissed_popup = candidate.nodes.get(&key).is_some_and(
                        |node| matches!(&node.role, NodeRole::Popup(popup) if popup.dismissed),
                    );
                    if dismissed_popup {
                        buffer.release();
                        complete_now.append(&mut item.callbacks);
                        continue;
                    }
                    let Some(layer) = self.snapshot_commit_layer(key, buffer, &item.damage) else {
                        item_failed = true;
                        complete_now.append(&mut item.callbacks);
                        continue;
                    };
                    let (width, height) = (layer.width, layer.height);
                    if let Some(node) = candidate.nodes.get_mut(&key) {
                        node.mapped = true;
                        node.buffer_size = Some((width, height));
                    }
                    if is_root && committed_geometry.is_some() {
                        let geometry = committed_geometry.unwrap();
                        if let Some(effective) = self.clamp_effective_geometry(
                            &candidate,
                            key,
                            geometry,
                            Some((width, height)),
                        ) {
                            if let Some(node) = candidate.nodes.get_mut(&key) {
                                node.geometry = Some(effective);
                            }
                            committed_geometry = None;
                        } else {
                            if let Some((_, _, _, xdg_surface, _)) = &xdg_info {
                                xdg_surface.post_error(
                                    xdg_surface::Error::InvalidSize,
                                    "effective window geometry is empty",
                                );
                            }
                            self.release_snapshot(layer.snapshot);
                            complete_now.append(&mut item.callbacks);
                            item_failed = true;
                            continue;
                        }
                    }
                    commits.push(layer);
                    callbacks.append(&mut item.callbacks);
                }
                Some(BufferAssignment::Removed) => {
                    let popup_flags = candidate.nodes.get(&key).and_then(|node| match &node.role {
                        NodeRole::Popup(popup) => Some((node.mapped, popup.dismissed)),
                        _ => None,
                    });
                    if let Some((mapped, dismissed)) = popup_flags {
                        if dismissed {
                            complete_now.append(&mut item.callbacks);
                            continue;
                        }
                        if !mapped {
                            // Bufferless initial commit or attach(NULL) before
                            // the popup's first buffer: preserve the node,
                            // configured/applied state and lifecycle; the
                            // initial configure (if due) already ran above.
                            complete_now.append(&mut item.callbacks);
                            continue;
                        }
                        if let Some(node) = candidate.nodes.get_mut(&key) {
                            node.mapped = false;
                            node.buffer_size = None;
                            if let NodeRole::Popup(popup) = &mut node.role {
                                popup.grabbing = false;
                                popup.grab_serial = None;
                                popup.dismissed = true;
                            }
                        }
                        if is_root {
                            root_unmapped = true;
                            popup_done_keys.push(key);
                            candidate.remove_node(key);
                            remove_keys.push(key);
                        } else {
                            remove_keys.push(key);
                        }
                        complete_now.append(&mut item.callbacks);
                        continue;
                    }
                    if let Some(node) = candidate.nodes.get_mut(&key) {
                        node.mapped = false;
                        node.buffer_size = None;
                        if let NodeRole::Popup(popup) = &mut node.role {
                            popup.grabbing = false;
                            popup.grab_serial = None;
                            popup.dismissed = true;
                        }
                    }
                    if is_root {
                        root_unmapped = true;
                        if matches!(&root_node.role, NodeRole::Popup(_)) {
                            popup_done_keys.push(key);
                            candidate.remove_node(key);
                        }
                        remove_keys.push(key);
                    } else {
                        remove_keys.push(key);
                    }
                    complete_now.append(&mut item.callbacks);
                }
                None => {
                    complete_now.append(&mut item.callbacks);
                }
            }
        }
        if item_failed {
            self.release_commit_layers(&commits);
            self.complete_callbacks_now(callbacks);
            self.complete_callbacks_now(complete_now);
            self.rejected_commits = self.rejected_commits.saturating_add(1);
            self.record_journal(JournalEvent::CommitRejected {
                reason: state_error_code(&StateError::InvalidGeometry),
            });
            return;
        }
        if commits.is_empty() && !root_unmapped {
            if let Some(geometry) = committed_geometry {
                let node_size = candidate
                    .nodes
                    .get(&root_key)
                    .and_then(|node| node.buffer_size);
                if let Some(size) = node_size {
                    if let Some(effective) =
                        self.clamp_effective_geometry(&candidate, root_key, geometry, Some(size))
                    {
                        if let Some(node) = candidate.nodes.get_mut(&root_key) {
                            node.geometry = Some(effective);
                        }
                        committed_geometry = None;
                        geometry_changed = true;
                    } else {
                        if let Some((_, _, _, xdg_surface, _)) = &xdg_info {
                            xdg_surface.post_error(
                                xdg_surface::Error::InvalidSize,
                                "effective window geometry is empty",
                            );
                        }
                        self.complete_callbacks_now(complete_now);
                        return;
                    }
                }
            }
        }
        if root_unmapped && matches!(root_node.role, NodeRole::Toplevel) {
            let mut popup_desc = candidate
                .nodes
                .iter()
                .filter_map(|(key, node)| {
                    (matches!(node.role, NodeRole::Popup(_))
                        && candidate.root_of(*key) == Some(root_key))
                    .then_some((*key, node.order))
                })
                .collect::<Vec<_>>();
            popup_desc.sort_by_key(|(_, order)| std::cmp::Reverse(*order));
            for (popup_key, _) in popup_desc {
                popup_done_keys.push(popup_key);
                remove_keys.push(popup_key);
                candidate.remove_node(popup_key);
            }
        }
        remove_keys.sort_unstable();
        remove_keys.dedup();
        if root_unmapped {
            let was_toplevel = matches!(root_node.role, NodeRole::Toplevel);
            if self.core.lock_active() && self.lock_phase != SessionLockPhase::Unlocked {
                let mut candidate_wm = self.wm.clone();
                let mut layout_changed = false;
                if was_toplevel {
                    if let Some(record) = self.xdg_records.get_mut(&root_sid) {
                        record.reset_configure();
                    }
                    self.record_window_unmap(root_key, self.config.wm_enabled);
                    if self.config.wm_enabled {
                        let output = self.wm_output_rect();
                        let area = self.usable_area_for(&self.layer_stack);
                        let changed = candidate_wm.remove_window_in(root_key, output, area);
                        let enforced = candidate_wm.enforce_focus_visibility(output, area);
                        layout_changed = changed || enforced;
                        self.wm = candidate_wm;
                    }
                }
                let mut all_removed = remove_keys.clone();
                for popup_key in &popup_done_keys {
                    all_removed.push(*popup_key);
                }
                self.hierarchy = candidate;
                self.commit_hierarchy_geometry(&root_sid, committed_geometry);
                for key in &all_removed {
                    if self.core.scene.contains_key(key) {
                        if let Ok(effects) =
                            self.core.reduce(Event::RemoveSurface { surface: *key })
                        {
                            self.apply_effects(effects, 0);
                        }
                    }
                }
                for popup_key in &popup_done_keys {
                    self.send_popup_done(*popup_key);
                }
                self.hidden_commits = self.hidden_commits.saturating_add(1);
                self.bump_state_generation();
                if layout_changed {
                    self.bump_layout_generation();
                }
                self.complete_callbacks_now(complete_now);
                self.complete_callbacks_now(callbacks);
                return;
            }
            if was_toplevel {
                if let Some(record) = self.xdg_records.get_mut(&root_sid) {
                    record.reset_configure();
                }
                self.record_window_unmap(root_key, self.config.wm_enabled);
            }
            let mut candidate_wm = self.wm.clone();
            let layout_changed = if self.config.wm_enabled && was_toplevel {
                let output = self.wm_output_rect();
                let area = self.usable_area_for(&self.layer_stack);
                let changed = candidate_wm.remove_window_in(root_key, output, area);
                let enforced = candidate_wm.enforce_focus_visibility(output, area);
                changed || enforced
            } else {
                false
            };
            let remove_set: BTreeSet<SurfaceKey> = remove_keys.iter().copied().collect();
            let visible = self.build_visible_layers_with(
                &candidate_wm,
                &self.layer_stack,
                &candidate,
                &[],
                &remove_set,
            );
            let before_generation = self.core.scene_generation;
            let before_coalesced = self.core.scene_coalesced;
            match self.core.reduce(Event::WmTransaction {
                commits: Vec::new(),
                remove: remove_keys.clone(),
                visible,
                callback_pending: false,
            }) {
                Ok(effects) => {
                    if self.config.wm_enabled && was_toplevel {
                        self.wm = candidate_wm;
                    }
                    self.hierarchy = candidate;
                    self.commit_hierarchy_geometry(&root_sid, committed_geometry);
                    for popup_key in &popup_done_keys {
                        self.send_popup_done(*popup_key);
                    }
                    self.bump_state_generation();
                    if layout_changed {
                        self.bump_layout_generation();
                    }
                    if self.core.scene_generation != before_generation
                        || self.core.scene_coalesced > before_coalesced
                    {
                        self.wm_note_scene_journal(
                            WmSceneOutcome::Accepted,
                            before_generation,
                            before_coalesced,
                        );
                    }
                    self.apply_effects(effects, 0);
                    if self.config.wm_enabled {
                        self.wm_sync_input();
                        if was_toplevel {
                            self.wm_sync_configures();
                        }
                    } else if was_toplevel {
                        self.input_remove_toplevel(root_key);
                    }
                    self.sync_layer_input();
                    self.sync_hierarchy_pointer_input();
                    self.complete_callbacks_now(complete_now);
                    self.complete_callbacks_now(callbacks);
                }
                Err(err) => {
                    self.release_commit_layers(&commits);
                    self.rejected_commits = self.rejected_commits.saturating_add(1);
                    self.record_journal(JournalEvent::CommitRejected {
                        reason: state_error_code(&err),
                    });
                    self.set_last_error(format!("hierarchy unmap rejected: {err:?}"));
                    self.complete_callbacks_now(complete_now);
                    self.complete_callbacks_now(callbacks);
                }
            }
            return;
        }
        if self.core.lock_active() && self.lock_phase != SessionLockPhase::Unlocked {
            let mut candidate_wm = self.wm.clone();
            let mut new_toplevel = false;
            if self.config.wm_enabled
                && matches!(root_node.role, NodeRole::Toplevel)
                && candidate
                    .nodes
                    .get(&root_key)
                    .is_some_and(|node| node.mapped)
                && !self.wm.contains(root_key)
            {
                let output = self.wm_output_rect();
                let area = self.usable_area_for(&self.layer_stack);
                if !candidate_wm.map_window_in(root_key, output, area) {
                    self.release_commit_layers(&commits);
                    self.rejected_commits = self.rejected_commits.saturating_add(1);
                    self.record_journal(JournalEvent::CommitRejected {
                        reason: state_error_code(&StateError::LayerLimit),
                    });
                    self.set_last_error("commit rejected: LayerLimit");
                    self.complete_callbacks_now(callbacks);
                    self.complete_callbacks_now(complete_now);
                    return;
                }
                self.wm_apply_pending_mode(root_key, &mut candidate_wm, output, area);
                new_toplevel = true;
            }
            match self.core.reduce(Event::RetainCommits {
                layers: commits.clone(),
                remove: remove_keys.clone(),
            }) {
                Ok(effects) => {
                    if new_toplevel {
                        self.wm = candidate_wm;
                        self.record_window_map(root_key);
                    }
                    self.hierarchy = candidate;
                    self.commit_hierarchy_geometry(&root_sid, committed_geometry);
                    self.hidden_commits = self
                        .hidden_commits
                        .saturating_add((commits.len() + remove_keys.len()) as u64);
                    if !commits.is_empty() || !remove_keys.is_empty() || geometry_changed {
                        self.bump_state_generation();
                    }
                    self.apply_effects(effects, 0);
                    self.complete_callbacks_now(callbacks);
                    self.complete_callbacks_now(complete_now);
                }
                Err(err) => {
                    self.release_commit_layers(&commits);
                    self.rejected_commits = self.rejected_commits.saturating_add(1);
                    self.record_journal(JournalEvent::CommitRejected {
                        reason: state_error_code(&err),
                    });
                    self.set_last_error(format!("hierarchy commit rejected: {err:?}"));
                    self.complete_callbacks_now(callbacks);
                    self.complete_callbacks_now(complete_now);
                }
            }
            return;
        }
        let needs_refresh = geometry_changed
            || staged_present
            || !remove_keys.is_empty()
            || matches!(root_node.role, NodeRole::Subsurface)
            || (matches!(root_node.role, NodeRole::Toplevel)
                && root_node.mapped
                && self.hierarchy.is_complex());
        if commits.is_empty() && !needs_refresh {
            self.commit_hierarchy_geometry(&root_sid, committed_geometry);
            self.complete_callbacks_now(complete_now);
            // State-only commits can still change a committed wl_surface
            // input region (for example a mapped layer popup or hierarchy
            // surface); refresh layer and hierarchy input hit-testing even
            // when the scene itself is unchanged.
            self.sync_layer_input();
            self.sync_hierarchy_pointer_input();
            return;
        }
        let mut candidate_wm: Option<Wm> = None;
        let mut new_toplevel = false;
        if self.config.wm_enabled {
            if self.pending_target.is_some() {
                let _ = self.wm_retry_pending();
            }
            if self.pending_target.is_some() {
                self.release_commit_layers(&commits);
                self.rejected_commits = self.rejected_commits.saturating_add(1);
                self.record_journal(JournalEvent::CommitRejected {
                    reason: state_error_code(&StateError::InFlightFull),
                });
                self.set_last_error("commit rejected: wm transaction pending under backpressure");
                self.complete_callbacks_now(callbacks);
                self.complete_callbacks_now(complete_now);
                return;
            }
            if matches!(root_node.role, NodeRole::Toplevel)
                && !self.wm.contains(root_key)
                && commits.len() == 1
                && commits[0].surface == root_key
                && remove_keys.is_empty()
                && !root_unmapped
            {
                match self.wm_try_stage_hierarchy_policy(
                    root_key,
                    connection,
                    commits[0],
                    callbacks,
                    geometry_changed,
                ) {
                    Ok(()) => {
                        self.hierarchy = candidate;
                        self.commit_hierarchy_geometry(&root_sid, committed_geometry);
                        self.complete_callbacks_now(complete_now);
                        return;
                    }
                    Err(returned) => callbacks = returned,
                }
            }
            if matches!(root_node.role, NodeRole::Toplevel) && !self.wm.contains(root_key) {
                let output = self.wm_output_rect();
                let area = self.usable_area_for(&self.layer_stack);
                let mut wm_candidate = self.wm.clone();
                if !wm_candidate.map_window_in(root_key, output, area) {
                    self.release_commit_layers(&commits);
                    self.rejected_commits = self.rejected_commits.saturating_add(1);
                    self.record_journal(JournalEvent::CommitRejected {
                        reason: state_error_code(&StateError::LayerLimit),
                    });
                    self.set_last_error("commit rejected: LayerLimit");
                    self.complete_callbacks_now(callbacks);
                    self.complete_callbacks_now(complete_now);
                    return;
                }
                self.wm_apply_pending_mode(root_key, &mut wm_candidate, output, area);
                candidate_wm = Some(wm_candidate);
                new_toplevel = true;
            }
        }
        let remove_set: BTreeSet<SurfaceKey> = remove_keys.iter().copied().collect();
        let visible = self.build_visible_layers_with(
            candidate_wm.as_ref().unwrap_or(&self.wm),
            &self.layer_stack,
            &candidate,
            &commits,
            &remove_set,
        );
        let visible_set: BTreeSet<SurfaceKey> = visible.iter().map(|layer| layer.surface).collect();
        let mut callback_pending = false;
        if !commits.is_empty() {
            if let Some(index) = commits
                .iter()
                .position(|layer| visible_set.contains(&layer.surface))
            {
                commits[..=index].rotate_right(1);
                callback_pending = true;
            }
        }
        let root_placed = visible
            .iter()
            .find(|layer| layer.surface == root_key)
            .copied();
        let before_generation = self.core.scene_generation;
        let before_coalesced = self.core.scene_coalesced;
        match self.core.reduce(Event::WmTransaction {
            commits: commits.clone(),
            remove: remove_keys.clone(),
            visible,
            callback_pending,
        }) {
            Ok(effects) => {
                if let Some(candidate_wm) = candidate_wm {
                    self.wm = candidate_wm;
                    self.record_window_map(root_key);
                }
                if self.config.wm_enabled {
                    self.wm_tx_accepted = self.wm_tx_accepted.saturating_add(1);
                }
                if !commits.is_empty() && !callback_pending {
                    self.hidden_commits = self.hidden_commits.saturating_add(1);
                }
                self.pending_target = None;
                self.hierarchy = candidate;
                self.commit_hierarchy_geometry(&root_sid, committed_geometry);
                if callback_pending {
                    if !callbacks.is_empty() {
                        if let Some(seq) = effects.iter().find_map(|effect| match effect {
                            Effect::Committed { seq } => Some(*seq),
                            _ => None,
                        }) {
                            self.callbacks.insert(seq, (connection, callbacks));
                        } else {
                            self.complete_callbacks_now(callbacks);
                        }
                    }
                } else {
                    self.complete_callbacks_now(callbacks);
                }
                self.complete_callbacks_now(complete_now);
                if self.core.scene_generation != before_generation
                    || self.core.scene_coalesced > before_coalesced
                    || geometry_changed
                {
                    self.bump_state_generation();
                    self.wm_note_scene_journal(
                        WmSceneOutcome::Accepted,
                        before_generation,
                        before_coalesced,
                    );
                }
                self.apply_effects(effects, 0);
                if self.config.wm_enabled {
                    if new_toplevel {
                        self.wm_sync_input();
                        self.wm_sync_configures();
                    } else {
                        self.wm_sync_input();
                    }
                } else if matches!(root_node.role, NodeRole::Toplevel) {
                    if let Some(layer) = root_placed {
                        let rect = layer_input_mapping(&layer);
                        let region = self.committed_input_region(root_key);
                        match self.input.map_toplevel(root_key, rect, region) {
                            Ok(delta) => self.apply_input_delta(delta),
                            Err(err) => self.set_last_error(format!("input map rejected: {err}")),
                        }
                    }
                }
                self.sync_layer_input();
                self.sync_hierarchy_pointer_input();
                self.send_deferred_popup_configures();
                self.reconstrain_reactive_popups();
            }
            Err(err) => {
                self.release_commit_layers(&commits);
                self.rejected_commits = self.rejected_commits.saturating_add(1);
                self.record_journal(JournalEvent::CommitRejected {
                    reason: state_error_code(&err),
                });
                self.set_last_error(format!("commit rejected: {err:?}"));
                self.complete_callbacks_now(callbacks);
                self.complete_callbacks_now(complete_now);
            }
        }
    }

    pub(super) fn mark_hierarchy_node_mapped(&mut self, key: SurfaceKey, width: u32, height: u32) {
        if let Some(node) = self.hierarchy.nodes.get_mut(&key) {
            node.mapped = true;
            node.buffer_size = Some((width, height));
        }
    }

    fn commit_hierarchy_geometry(
        &mut self,
        root_sid: &ObjectId,
        remaining: Option<WindowGeometry>,
    ) {
        if let Some(record) = self.xdg_records.get_mut(root_sid) {
            record.pending_geometry = None;
            record.committed_geometry = remaining;
        }
    }

    fn fail_hierarchy_items(
        &mut self,
        root_buffer: Option<BufferAssignment>,
        root_callbacks: Vec<wl_callback::WlCallback>,
        mut staged: Vec<StagedCommit>,
    ) {
        self.complete_callbacks_now(root_callbacks);
        if let Some(BufferAssignment::NewBuffer(buffer)) = root_buffer {
            buffer.release();
        }
        self.complete_commit_items(&mut staged, Vec::new());
    }
}

impl XdgSurfaceRecord {
    /// Reset the xdg-shell configured state and pre-map request on unmap or
    /// remap, preserving serial monotonicity and the consumed-ack watermark.
    pub(crate) fn reset_configure(&mut self) {
        self.initial_configure_sent = false;
        self.configured = false;
        self.configured_size = None;
        self.configured_active = false;
        self.configured_fullscreen = 0;
        self.configured_tiled = false;
        self.pending_mode = 0;
    }
}

pub(super) fn next_config_serial(current: u32) -> u32 {
    let next = current.wrapping_add(1);
    if next == 0 {
        1
    } else {
        next
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(surface: u64) -> SurfaceKey {
        SurfaceKey {
            connection: ConnectionId(1),
            surface,
        }
    }

    fn popup_chain(height: usize, base: u64) -> SurfaceHierarchy {
        let mut hierarchy = SurfaceHierarchy::default();
        let root = key(base);
        hierarchy
            .ensure_unparented_popup(root, Positioner::default(), base)
            .expect("unparented root");
        let mut parent = root;
        for step in 1..=height {
            let child = key(base + step as u64);
            hierarchy
                .ensure_popup(child, parent, Positioner::default(), child.surface)
                .expect("popup chain step");
            parent = child;
        }
        hierarchy
    }

    #[test]
    fn subtree_height_and_popup_attach_depth_are_bounded() {
        let layer = key(1);
        let valid_root = key(10);
        let mut valid = popup_chain(3, 10);
        valid.ensure_layer(layer, 1, true);
        assert_eq!(valid.subtree_height(valid_root), 3);
        assert_eq!(valid.subtree_keys(valid_root).len(), 4);
        assert_eq!(valid.attach_popup_parent(valid_root, layer), Ok(()));
        assert_eq!(valid.depth(key(13)), MAX_HIERARCHY_DEPTH);

        let deep_layer = key(2);
        let deep_root = key(20);
        let mut deep = popup_chain(4, 20);
        deep.ensure_layer(deep_layer, 1, true);
        assert_eq!(deep.subtree_height(deep_root), 4);
        assert_eq!(
            deep.attach_popup_parent(deep_root, deep_layer),
            Err("popup hierarchy depth limit reached")
        );
        assert!(deep
            .nodes
            .get(&deep_root)
            .is_some_and(|node| node.parent.is_none()));
        assert!(deep
            .nodes
            .keys()
            .all(|node| deep.depth(*node) <= MAX_HIERARCHY_DEPTH));
    }
}
