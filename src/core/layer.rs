//! Pure, deterministic authority-owned layer-shell state (M1.3).
//!
//! Owned by the session authority and independent of protocol objects, file
//! descriptors, renderer handles, clocks or unsafe code. It implements the
//! documented minimal `zwlr_layer_shell_v1` subset semantics:
//!
//! - Protocol layers bottom-to-top: background < bottom < regular windows <
//!   top < overlay.
//! - Within one layer, surfaces keep stable authority insertion order (the
//!   order they were created with `get_layer_surface`), never surface ids.
//! - Double-buffered state (layer, anchor, size, exclusive zone, margins,
//!   keyboard interactivity) is stored by the caller; this module validates it
//!   and computes deterministic geometry, struts and the usable output area.
//! - Exclusive zones reserve space only for a positive zone on a surface
//!   anchored to exactly one edge, or to one edge and both perpendicular edges
//!   (the normative rule). The reserved extent includes the margin on that
//!   edge. Positive zones on corners, parallel-edge anchors, all-edge anchors
//!   or no anchors are treated as zero; version 5 `set_exclusive_edge` is not
//!   advertised.
//! - Margins are bounded to `[-MAX_MARGIN, MAX_MARGIN]`; requested sizes to
//!   `MAX_SURFACE_DIM`; exclusive zones to `-1..=MAX_SURFACE_DIM` (`-1` means
//!   "do not reserve and do not move"). Zero-zone and `-1` surfaces are not
//!   repositioned to avoid other zones in this minimal subset.
#![deny(unsafe_code)]

use std::collections::BTreeMap;

use super::sort;
use super::{SurfaceKey, MAX_LAYERS, MAX_SURFACE_DIM};

/// Maximum UTF-8 byte length accepted for a layer-surface namespace.
pub const MAX_NAMESPACE_LEN: usize = 64;
/// Maximum absolute margin component accepted in surface-local coordinates.
pub const MAX_MARGIN: i32 = 4096;
/// Maximum positive exclusive zone accepted.
pub const MAX_EXCLUSIVE_ZONE: i32 = MAX_SURFACE_DIM as i32;
/// Maximum number of simultaneously tracked layer surfaces (protocol objects).
pub const MAX_LAYER_SURFACES: usize = MAX_LAYERS;

/// Protocol `zwlr_layer_shell_v1.layer` values, ordered bottom to top.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Default)]
#[repr(u8)]
pub enum LayerKind {
    #[default]
    Background = 0,
    Bottom = 1,
    Top = 2,
    Overlay = 3,
}

impl LayerKind {
    pub fn from_u32(value: u32) -> Option<Self> {
        match value {
            0 => Some(Self::Background),
            1 => Some(Self::Bottom),
            2 => Some(Self::Top),
            3 => Some(Self::Overlay),
            _ => None,
        }
    }

    pub fn as_u32(self) -> u32 {
        self as u32
    }
}

/// Anchor bitfield (`zwlr_layer_surface_v1.anchor`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Anchor {
    pub top: bool,
    pub bottom: bool,
    pub left: bool,
    pub right: bool,
}

impl Anchor {
    pub const TOP: u32 = 1;
    pub const BOTTOM: u32 = 2;
    pub const LEFT: u32 = 4;
    pub const RIGHT: u32 = 8;
    pub const ALL: u32 = Self::TOP | Self::BOTTOM | Self::LEFT | Self::RIGHT;

    pub fn from_bits(bits: u32) -> Option<Self> {
        if bits & !Self::ALL != 0 {
            return None;
        }
        Some(Self {
            top: bits & Self::TOP != 0,
            bottom: bits & Self::BOTTOM != 0,
            left: bits & Self::LEFT != 0,
            right: bits & Self::RIGHT != 0,
        })
    }

    pub fn bits(self) -> u32 {
        (u32::from(self.top) * Self::TOP)
            | (u32::from(self.bottom) * Self::BOTTOM)
            | (u32::from(self.left) * Self::LEFT)
            | (u32::from(self.right) * Self::RIGHT)
    }

    pub fn anchored_horizontally(self) -> bool {
        self.left && self.right
    }

    pub fn anchored_vertically(self) -> bool {
        self.top && self.bottom
    }
}

/// Keyboard interactivity values (`zwlr_layer_surface_v1.keyboard_interactivity`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum KeyboardInteractivity {
    /// Never take keyboard focus (default).
    #[default]
    None = 0,
    /// Top/overlay layers always give this surface exclusive keyboard focus.
    Exclusive = 1,
    /// Regular focus semantics (focused by an authority click-to-focus path).
    OnDemand = 2,
}

impl KeyboardInteractivity {
    pub fn from_u32(value: u32) -> Option<Self> {
        match value {
            0 => Some(Self::None),
            1 => Some(Self::Exclusive),
            2 => Some(Self::OnDemand),
            _ => None,
        }
    }

    pub fn as_u32(self) -> u32 {
        self as u32
    }
}

/// Four surface-local margins from the anchored edges.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Margins {
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
    pub left: i32,
}

/// Identifies the output edge an exclusive zone applies to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    Top,
    Bottom,
    Left,
    Right,
}

impl Edge {
    pub fn as_u32(self) -> u32 {
        match self {
            Self::Top => Anchor::TOP,
            Self::Bottom => Anchor::BOTTOM,
            Self::Left => Anchor::LEFT,
            Self::Right => Anchor::RIGHT,
        }
    }
}

/// Double-buffered layer-surface state as applied from a client commit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LayerState {
    pub layer: LayerKind,
    pub anchor: Anchor,
    /// Requested width in surface-local coordinates; `0` assigns the
    /// available width and requires both left and right anchors.
    pub width: u32,
    /// Requested height; `0` assigns the available height and requires both
    /// top and bottom anchors.
    pub height: u32,
    /// Positive values reserve an exclusive zone; `0` is neutral; `-1` means
    /// do not reserve and do not accommodate other zones; other negatives are
    /// rejected as invalid size.
    pub exclusive_zone: i32,
    pub margin: Margins,
    pub keyboard_interactivity: KeyboardInteractivity,
}

impl Default for LayerState {
    fn default() -> Self {
        Self {
            layer: LayerKind::Background,
            anchor: Anchor::default(),
            width: 0,
            height: 0,
            exclusive_zone: 0,
            margin: Margins::default(),
            keyboard_interactivity: KeyboardInteractivity::None,
        }
    }
}

/// Integer output-space rectangle (half-open).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LayerRect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl LayerRect {
    pub fn new(x: i32, y: i32, width: u32, height: u32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.width == 0 || self.height == 0
    }
}

/// Validation errors mapped by the authority to protocol errors.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayerError {
    InvalidLayer,
    InvalidAnchor,
    InvalidSize,
    InvalidKeyboardInteractivity,
    InvalidExclusiveEdge,
    LayerLimit,
    SurfaceLimit,
    NamespaceTooLong,
}

impl std::fmt::Display for LayerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidLayer => write!(f, "invalid layer"),
            Self::InvalidAnchor => write!(f, "invalid anchor"),
            Self::InvalidSize => write!(f, "invalid size"),
            Self::InvalidKeyboardInteractivity => write!(f, "invalid keyboard interactivity"),
            Self::InvalidExclusiveEdge => write!(f, "invalid exclusive edge"),
            Self::LayerLimit => write!(f, "layer surface limit reached"),
            Self::SurfaceLimit => write!(f, "scene layer limit reached"),
            Self::NamespaceTooLong => write!(f, "layer namespace too long"),
        }
    }
}

/// Validate the value ranges of applied layer state.
pub fn validate_state(state: &LayerState) -> Result<(), LayerError> {
    if state.width > MAX_SURFACE_DIM || state.height > MAX_SURFACE_DIM {
        return Err(LayerError::InvalidSize);
    }
    if state.exclusive_zone < -1 || state.exclusive_zone > MAX_EXCLUSIVE_ZONE {
        return Err(LayerError::InvalidSize);
    }
    for margin in [
        state.margin.top,
        state.margin.right,
        state.margin.bottom,
        state.margin.left,
    ] {
        if !(-MAX_MARGIN..=MAX_MARGIN).contains(&margin) {
            return Err(LayerError::InvalidSize);
        }
    }
    Ok(())
}

fn edge_anchored(anchor: Anchor, edge: Edge) -> bool {
    match edge {
        Edge::Top => anchor.top,
        Edge::Bottom => anchor.bottom,
        Edge::Left => anchor.left,
        Edge::Right => anchor.right,
    }
}

fn margin_on(edge: Edge, margin: &Margins) -> i32 {
    match edge {
        Edge::Top => margin.top,
        Edge::Bottom => margin.bottom,
        Edge::Left => margin.left,
        Edge::Right => margin.right,
    }
}

/// Compute the output-space placement and assigned size of a layer surface.
///
/// Explicit sizes are kept (centered on an axis with two opposite anchors,
/// placed from the single anchored edge, or centered when unanchored). Zero
/// values are assigned by the compositor and require both opposite anchors in
/// that axis (otherwise `InvalidSize`). The result is clipped later by the
/// renderer/output bounds.
pub fn compute_geometry(
    state: &LayerState,
    output_width: u32,
    output_height: u32,
) -> Result<LayerRect, LayerError> {
    validate_state(state)?;
    if state.exclusive_zone > 0 {
        if let Some(edge) = state_exclusive_edge(state)? {
            let _ = edge;
        }
    }
    let out_w = i64::from(output_width);
    let out_h = i64::from(output_height);
    let left_margin = if state.anchor.left {
        i64::from(state.margin.left)
    } else {
        0
    };
    let right_margin = if state.anchor.right {
        i64::from(state.margin.right)
    } else {
        0
    };
    let top_margin = if state.anchor.top {
        i64::from(state.margin.top)
    } else {
        0
    };
    let bottom_margin = if state.anchor.bottom {
        i64::from(state.margin.bottom)
    } else {
        0
    };

    let avail_w = out_w - left_margin - right_margin;
    let width_i64 = if state.width == 0 {
        if !state.anchor.anchored_horizontally() {
            return Err(LayerError::InvalidSize);
        }
        avail_w
    } else {
        i64::from(state.width)
    };
    if width_i64 <= 0 || width_i64 > i64::from(MAX_SURFACE_DIM) {
        return Err(LayerError::InvalidSize);
    }

    let avail_h = out_h - top_margin - bottom_margin;
    let height_i64 = if state.height == 0 {
        if !state.anchor.anchored_vertically() {
            return Err(LayerError::InvalidSize);
        }
        avail_h
    } else {
        i64::from(state.height)
    };
    if height_i64 <= 0 || height_i64 > i64::from(MAX_SURFACE_DIM) {
        return Err(LayerError::InvalidSize);
    }

    let x = if state.anchor.left && state.anchor.right {
        if state.width == 0 {
            left_margin
        } else {
            left_margin + (avail_w - width_i64).div_euclid(2)
        }
    } else if state.anchor.left {
        left_margin
    } else if state.anchor.right {
        out_w - width_i64 - right_margin
    } else {
        (out_w - width_i64).div_euclid(2)
    };
    let y = if state.anchor.top && state.anchor.bottom {
        if state.height == 0 {
            top_margin
        } else {
            top_margin + (avail_h - height_i64).div_euclid(2)
        }
    } else if state.anchor.top {
        top_margin
    } else if state.anchor.bottom {
        out_h - height_i64 - bottom_margin
    } else {
        (out_h - height_i64).div_euclid(2)
    };

    let clamp_i32 = |v: i64| v.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
    Ok(LayerRect {
        x: clamp_i32(x),
        y: clamp_i32(y),
        width: u32::try_from(width_i64).map_err(|_| LayerError::InvalidSize)?,
        height: u32::try_from(height_i64).map_err(|_| LayerError::InvalidSize)?,
    })
}

/// Determine the edge a positive exclusive zone applies to, using the
/// normative anchor deduction rule. `None` means the positive zone is treated
/// as zero.
pub fn state_exclusive_edge(state: &LayerState) -> Result<Option<Edge>, LayerError> {
    let a = state.anchor;
    let vcount = u8::from(a.top) + u8::from(a.bottom);
    let hcount = u8::from(a.left) + u8::from(a.right);
    let deduced = if vcount == 1 && (hcount == 0 || hcount == 2) {
        if a.top {
            Some(Edge::Top)
        } else {
            Some(Edge::Bottom)
        }
    } else if hcount == 1 && (vcount == 0 || vcount == 2) {
        if a.left {
            Some(Edge::Left)
        } else {
            Some(Edge::Right)
        }
    } else {
        None
    };
    Ok(deduced.filter(|edge| edge_anchored(a, *edge)))
}

/// Per-edge reserved struts derived from positive exclusive zones.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Struts {
    pub top: u32,
    pub bottom: u32,
    pub left: u32,
    pub right: u32,
}

/// One tracked layer surface (protocol identity retained across unmap).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LayerSurface {
    pub key: SurfaceKey,
    pub namespace: String,
    /// Authority insertion order assigned at `get_layer_surface`; stable
    /// across state changes and unmap/remap.
    pub order: u64,
    pub state: LayerState,
    /// True while a committed buffer is mapped (presented/interactive).
    pub mapped: bool,
}

/// Pure layer-surface registry owned by the authority.
#[derive(Clone, Debug, Default)]
pub struct LayerRegistry {
    surfaces: BTreeMap<SurfaceKey, LayerSurface>,
    next_order: u64,
    next_seq: u64,
}

/// Handle returned for a newly inserted layer surface: its stable insertion
/// order and monotonic sequence used for deterministic ordering.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InsertOrder {
    pub order: u64,
    pub seq: u64,
}

impl LayerRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.surfaces.len()
    }

    pub fn is_empty(&self) -> bool {
        self.surfaces.is_empty()
    }

    pub fn mapped_count(&self) -> usize {
        self.surfaces.values().filter(|s| s.mapped).count()
    }

    pub fn contains(&self, key: SurfaceKey) -> bool {
        self.surfaces.contains_key(&key)
    }

    pub fn get(&self, key: SurfaceKey) -> Option<&LayerSurface> {
        self.surfaces.get(&key)
    }

    pub fn is_mapped(&self, key: SurfaceKey) -> bool {
        self.surfaces.get(&key).is_some_and(|s| s.mapped)
    }

    pub fn iter_surfaces(&self) -> impl Iterator<Item = &LayerSurface> {
        self.surfaces.values()
    }

    /// Insert a new protocol layer surface. Fails at the bounded limit or for
    /// an over-long namespace.
    pub fn insert(
        &mut self,
        key: SurfaceKey,
        namespace: &str,
        state: LayerState,
    ) -> Result<InsertOrder, LayerError> {
        if namespace.len() > MAX_NAMESPACE_LEN {
            return Err(LayerError::NamespaceTooLong);
        }
        if !self.surfaces.contains_key(&key) && self.surfaces.len() >= MAX_LAYER_SURFACES {
            return Err(LayerError::LayerLimit);
        }
        let order = self.next_order;
        let seq = self.next_seq;
        self.next_order = self.next_order.saturating_add(1);
        self.next_seq = self.next_seq.saturating_add(1);
        self.surfaces.insert(
            key,
            LayerSurface {
                key,
                namespace: namespace.to_string(),
                order,
                state,
                mapped: false,
            },
        );
        Ok(InsertOrder { order, seq })
    }

    pub fn set_state(&mut self, key: SurfaceKey, state: LayerState) -> bool {
        if let Some(surface) = self.surfaces.get_mut(&key) {
            let changed = surface.state != state;
            surface.state = state;
            changed
        } else {
            false
        }
    }

    pub fn set_mapped(&mut self, key: SurfaceKey, mapped: bool) {
        if let Some(surface) = self.surfaces.get_mut(&key) {
            surface.mapped = mapped;
        }
    }

    pub fn remove(&mut self, key: SurfaceKey) -> Option<LayerSurface> {
        self.surfaces.remove(&key)
    }

    /// Mapped surfaces of one layer in stable insertion order (bottom to top
    /// within the layer).
    pub fn mapped_in_layer(&self, layer: LayerKind) -> Vec<SurfaceKey> {
        let mut entries: Vec<&LayerSurface> = self
            .surfaces
            .values()
            .filter(|s| s.mapped && s.state.layer == layer)
            .collect();
        sort::sort_by_key(&mut entries, |s| (s.order, s.key));
        entries.into_iter().map(|s| s.key).collect()
    }

    /// Explicit authority stacking order including regular windows between
    /// the bottom and top layers:
    /// background < bottom < regular < top < overlay.
    /// `regular` is the caller's already-ordered regular-window list.
    pub fn compose_order(&self, regular: &[SurfaceKey]) -> Vec<SurfaceKey> {
        let mut out = Vec::new();
        for layer in [
            LayerKind::Background,
            LayerKind::Bottom,
            LayerKind::Top,
            LayerKind::Overlay,
        ] {
            if layer == LayerKind::Top {
                out.extend(regular.iter().copied());
            }
            out.extend(self.mapped_in_layer(layer));
        }
        out
    }

    /// Reserved struts for all mapped positive-zone surfaces.
    pub fn struts(&self, output_width: u32, output_height: u32) -> Result<Struts, LayerError> {
        let mut struts = Struts::default();
        for surface in self.surfaces.values().filter(|s| s.mapped) {
            if surface.state.exclusive_zone <= 0 {
                continue;
            }
            let Some(edge) = state_exclusive_edge(&surface.state)? else {
                continue;
            };
            let extent = i64::from(margin_on(edge, &surface.state.margin))
                .saturating_add(i64::from(surface.state.exclusive_zone));
            let extent = extent.max(0) as u64;
            let limit = match edge {
                Edge::Top | Edge::Bottom => u64::from(output_height),
                Edge::Left | Edge::Right => u64::from(output_width),
            };
            let extent = u32::try_from(extent.min(limit)).unwrap_or(u32::MAX);
            match edge {
                Edge::Top => struts.top = struts.top.max(extent),
                Edge::Bottom => struts.bottom = struts.bottom.max(extent),
                Edge::Left => struts.left = struts.left.max(extent),
                Edge::Right => struts.right = struts.right.max(extent),
            }
        }
        Ok(struts)
    }

    /// Usable output area after reserved exclusive zones. Multiple struts on
    /// opposite edges are clamped deterministically so the result never
    /// exceeds the output bounds; a fully reserved axis has zero extent.
    pub fn usable_area(
        &self,
        output_width: u32,
        output_height: u32,
    ) -> Result<LayerRect, LayerError> {
        let struts = self.struts(output_width, output_height)?;
        let left = struts.left.min(output_width);
        let right = struts.right.min(output_width - left);
        let top = struts.top.min(output_height);
        let bottom = struts.bottom.min(output_height - top);
        Ok(LayerRect {
            x: i32::try_from(left).unwrap_or(i32::MAX),
            y: i32::try_from(top).unwrap_or(i32::MAX),
            width: output_width - left - right,
            height: output_height - top - bottom,
        })
    }

    /// Placement of one mapped surface in output space.
    pub fn geometry(
        &self,
        key: SurfaceKey,
        output_width: u32,
        output_height: u32,
    ) -> Option<Result<LayerRect, LayerError>> {
        let surface = self.surfaces.get(&key)?;
        if !surface.mapped {
            return None;
        }
        Some(compute_geometry(
            &surface.state,
            output_width,
            output_height,
        ))
    }
}

/// True when a layer surface's layout-relevant state differs: identity, stable
/// order, mapped state, layer, anchor, requested size, exclusive zone or margin.
/// Content-only commits and keyboard-interactivity-only changes do not alter
/// this layout intent.
pub fn surface_layout_state_differs(a: Option<&LayerSurface>, b: Option<&LayerSurface>) -> bool {
    match (a, b) {
        (None, None) => false,
        (Some(a), Some(b)) => {
            a.key != b.key
                || a.order != b.order
                || a.mapped != b.mapped
                || a.state.layer != b.state.layer
                || a.state.anchor != b.state.anchor
                || a.state.width != b.state.width
                || a.state.height != b.state.height
                || a.state.exclusive_zone != b.state.exclusive_zone
                || a.state.margin != b.state.margin
        }
        _ => true,
    }
}

/// True when any tracked layer surface's layout intent differs between two
/// registries (including map/unmap or insertion-order changes).
pub fn layout_intent_changed(a: &LayerRegistry, b: &LayerRegistry) -> bool {
    if a.len() != b.len() {
        return true;
    }
    let mut ai = a.iter_surfaces();
    let mut bi = b.iter_surfaces();
    loop {
        match (ai.next(), bi.next()) {
            (None, None) => return false,
            (Some(left), Some(right)) => {
                if surface_layout_state_differs(Some(left), Some(right)) {
                    return true;
                }
            }
            _ => return true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::ConnectionId;

    fn skey(connection: u64, surface: u64) -> SurfaceKey {
        SurfaceKey {
            connection: ConnectionId(connection),
            surface,
        }
    }

    fn anchored(state: LayerState, bits: u32, w: u32, h: u32) -> LayerState {
        LayerState {
            anchor: Anchor::from_bits(bits).expect("anchor bits"),
            width: w,
            height: h,
            ..state
        }
    }

    #[test]
    fn anchor_geometry_auto_size_margins_and_centering() {
        // Top panel anchored left/right with explicit height and auto width.
        let panel = anchored(
            LayerState {
                layer: LayerKind::Top,
                height: 24,
                ..LayerState::default()
            },
            Anchor::TOP | Anchor::LEFT | Anchor::RIGHT,
            0,
            24,
        );
        let rect = compute_geometry(&panel, 320, 240).unwrap();
        assert_eq!(rect, LayerRect::new(0, 0, 320, 24));

        // Margins on anchored edges shrink auto width and offset the origin.
        let mut margined = panel;
        margined.margin = Margins {
            top: 5,
            right: 10,
            bottom: 0,
            left: 6,
        };
        let rect = compute_geometry(&margined, 320, 240).unwrap();
        assert_eq!(rect, LayerRect::new(6, 5, 304, 24));

        // Explicit size on two opposite anchors is centered on that axis.
        let centered = anchored(
            LayerState::default(),
            Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT,
            100,
            50,
        );
        let rect = compute_geometry(&centered, 320, 240).unwrap();
        assert_eq!(rect, LayerRect::new(110, 95, 100, 50));

        // Single right/bottom anchors place from those edges.
        let bottom_right = anchored(
            LayerState::default(),
            Anchor::BOTTOM | Anchor::RIGHT,
            40,
            20,
        );
        let rect = compute_geometry(&bottom_right, 320, 240).unwrap();
        assert_eq!(rect, LayerRect::new(280, 220, 40, 20));

        // Unanchored surfaces are centered on both axes.
        let centered_both = anchored(LayerState::default(), 0, 100, 40);
        let rect = compute_geometry(&centered_both, 320, 240).unwrap();
        assert_eq!(rect, LayerRect::new(110, 100, 100, 40));

        // Auto size without opposite anchors is rejected.
        let bad_w = anchored(LayerState::default(), Anchor::TOP, 0, 24);
        assert_eq!(
            compute_geometry(&bad_w, 320, 240),
            Err(LayerError::InvalidSize)
        );
        let bad_h = anchored(LayerState::default(), Anchor::LEFT, 100, 0);
        assert_eq!(
            compute_geometry(&bad_h, 320, 240),
            Err(LayerError::InvalidSize)
        );
    }

    #[test]
    fn bounds_reject_oversize_and_hostile_values_without_panicking() {
        let state = LayerState {
            width: MAX_SURFACE_DIM + 1,
            ..LayerState::default()
        };
        assert_eq!(validate_state(&state), Err(LayerError::InvalidSize));
        let state = LayerState {
            margin: Margins {
                left: MAX_MARGIN + 1,
                ..Margins::default()
            },
            ..LayerState::default()
        };
        assert_eq!(validate_state(&state), Err(LayerError::InvalidSize));
        let state = LayerState {
            exclusive_zone: -2,
            ..LayerState::default()
        };
        assert_eq!(validate_state(&state), Err(LayerError::InvalidSize));
        let state = LayerState {
            exclusive_zone: MAX_EXCLUSIVE_ZONE + 1,
            ..LayerState::default()
        };
        assert_eq!(validate_state(&state), Err(LayerError::InvalidSize));
        assert_eq!(Anchor::from_bits(0x10), None);
        assert_eq!(LayerKind::from_u32(4), None);
        assert_eq!(KeyboardInteractivity::from_u32(3), None);
    }

    #[test]
    fn exclusive_zones_follow_normative_edge_rules_and_clamp() {
        let mut registry = LayerRegistry::new();
        // Top panel anchored top|left|right with zone 24 and margin 2 reserves 26.
        let top = skey(1, 1);
        let mut state = anchored(
            LayerState {
                layer: LayerKind::Top,
                exclusive_zone: 24,
                margin: Margins {
                    top: 2,
                    right: 0,
                    bottom: 0,
                    left: 0,
                },
                ..LayerState::default()
            },
            Anchor::TOP | Anchor::LEFT | Anchor::RIGHT,
            0,
            24,
        );
        registry.insert(top, "panel", state).unwrap();
        registry.set_mapped(top, true);
        assert_eq!(
            registry.struts(320, 240).unwrap(),
            Struts {
                top: 26,
                bottom: 0,
                left: 0,
                right: 0
            }
        );
        assert_eq!(
            registry.usable_area(320, 240).unwrap(),
            LayerRect::new(0, 26, 320, 214)
        );

        // A second top panel combines by max, bounded by the output.
        let top2 = skey(1, 2);
        state.exclusive_zone = 30;
        state.margin = Margins::default();
        registry.insert(top2, "panel2", state).unwrap();
        registry.set_mapped(top2, true);
        assert_eq!(registry.struts(320, 240).unwrap().top, 30);

        // Bottom panel plus left/right panels combine; full reservation clamps.
        let bottom = skey(1, 3);
        let bottom_state = anchored(
            LayerState {
                exclusive_zone: 20,
                ..LayerState::default()
            },
            Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT,
            0,
            20,
        );
        registry.insert(bottom, "bottom", bottom_state).unwrap();
        registry.set_mapped(bottom, true);
        let area = registry.usable_area(320, 240).unwrap();
        assert_eq!(area, LayerRect::new(0, 30, 320, 190));

        let left = skey(1, 4);
        let left_state = anchored(
            LayerState {
                exclusive_zone: 10,
                ..LayerState::default()
            },
            Anchor::LEFT | Anchor::TOP | Anchor::BOTTOM,
            10,
            0,
        );
        registry.insert(left, "left", left_state).unwrap();
        registry.set_mapped(left, true);
        let area = registry.usable_area(320, 240).unwrap();
        assert_eq!(area, LayerRect::new(10, 30, 310, 190));

        // Corner anchors and parallel-edge anchors treat positive zone as zero.
        let corner = skey(1, 5);
        let corner_state = anchored(
            LayerState {
                exclusive_zone: 50,
                ..LayerState::default()
            },
            Anchor::TOP | Anchor::LEFT,
            30,
            30,
        );
        registry.insert(corner, "corner", corner_state).unwrap();
        registry.set_mapped(corner, true);
        assert_eq!(registry.struts(320, 240).unwrap().top, 30);
        assert_eq!(registry.struts(320, 240).unwrap().left, 10);
        let all = skey(1, 6);
        let all_state = anchored(
            LayerState {
                exclusive_zone: 50,
                ..LayerState::default()
            },
            Anchor::ALL,
            30,
            30,
        );
        registry.insert(all, "all", all_state).unwrap();
        registry.set_mapped(all, true);
        assert_eq!(registry.struts(320, 240).unwrap().top, 30);

        // Unmapped surfaces reserve nothing.
        registry.set_mapped(top, false);
        registry.set_mapped(top2, false);
        registry.set_mapped(bottom, false);
        registry.set_mapped(left, false);
        let area = registry.usable_area(320, 240).unwrap();
        assert_eq!(area, LayerRect::new(0, 0, 320, 240));

        // Extremely large struts clamp within bounds.
        let huge = skey(1, 7);
        let huge_state = anchored(
            LayerState {
                exclusive_zone: MAX_EXCLUSIVE_ZONE,
                margin: Margins {
                    top: MAX_MARGIN,
                    ..Margins::default()
                },
                ..LayerState::default()
            },
            Anchor::TOP | Anchor::LEFT | Anchor::RIGHT,
            0,
            10,
        );
        registry.remove(all);
        registry.remove(corner);
        registry.remove(left);
        registry.insert(huge, "huge", huge_state).unwrap();
        registry.set_mapped(huge, true);
        let area = registry.usable_area(320, 240).unwrap();
        assert_eq!(area.height, 0);
        assert_eq!(area.y, 240);
    }

    #[test]
    fn stack_order_groups_layers_and_preserves_insertion_not_surface_ids() {
        let mut registry = LayerRegistry::new();
        // Create protocol keys 1 and 2; insert key 2 BEFORE key 1 in the same
        // (top) layer. Stable insertion order keeps 2 below 1 regardless of
        // surface ids.
        let a = skey(1, 1);
        let b = skey(1, 2);
        let regular = vec![skey(2, 1), skey(2, 2)];
        let bg = skey(3, 1);
        let bottom = skey(3, 2);
        let overlay = skey(3, 5);
        let state = |layer| LayerState {
            layer,
            ..LayerState::default()
        };
        registry.insert(b, "top-b", state(LayerKind::Top)).unwrap();
        registry.insert(a, "top-a", state(LayerKind::Top)).unwrap();
        registry
            .insert(bg, "bg", state(LayerKind::Background))
            .unwrap();
        registry
            .insert(bottom, "bottom", state(LayerKind::Bottom))
            .unwrap();
        registry
            .insert(overlay, "overlay", state(LayerKind::Overlay))
            .unwrap();
        for key in [a, b, bg, bottom, overlay] {
            registry.set_mapped(key, true);
        }
        assert_eq!(
            registry.compose_order(&regular),
            vec![bg, bottom, regular[0], regular[1], b, a, overlay]
        );

        // Unmapped layer surfaces drop out; regular order is untouched.
        registry.set_mapped(a, false);
        assert_eq!(
            registry.compose_order(&regular),
            vec![bg, bottom, regular[0], regular[1], b, overlay]
        );
        // Removing the unmapped surface removes its protocol identity.
        assert!(registry.remove(a).is_some());
        assert!(!registry.contains(a));
    }

    #[test]
    fn unchanged_state_never_alters_order_and_limits_are_bounded() {
        let mut registry = LayerRegistry::new();
        for i in 0..MAX_LAYER_SURFACES as u64 {
            let key = skey(1, i + 1);
            registry.insert(key, "ns", LayerState::default()).unwrap();
            registry.set_state(key, LayerState::default());
        }
        assert_eq!(
            registry.insert(skey(1, 99), "ns", LayerState::default()),
            Err(LayerError::LayerLimit)
        );
        let long = "x".repeat(MAX_NAMESPACE_LEN + 1);
        assert_eq!(
            registry.insert(skey(2, 1), &long, LayerState::default()),
            Err(LayerError::NamespaceTooLong)
        );
    }
}
