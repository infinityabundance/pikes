//! Pure surface-hierarchy geometry semantics: xdg window geometry clamping and
//! xdg_positioner placement with deterministic constraint adjustment.
//! No protocol objects, renderer handles or unsafe code live here.

#![deny(unsafe_code)]

pub const ANCHOR_NONE: u32 = 0;
pub const ANCHOR_TOP: u32 = 1;
pub const ANCHOR_BOTTOM: u32 = 2;
pub const ANCHOR_LEFT: u32 = 3;
pub const ANCHOR_RIGHT: u32 = 4;
pub const ANCHOR_TOP_LEFT: u32 = 5;
pub const ANCHOR_BOTTOM_LEFT: u32 = 6;
pub const ANCHOR_TOP_RIGHT: u32 = 7;
pub const ANCHOR_BOTTOM_RIGHT: u32 = 8;

pub const GRAVITY_NONE: u32 = 0;
pub const GRAVITY_TOP: u32 = 1;
pub const GRAVITY_BOTTOM: u32 = 2;
pub const GRAVITY_LEFT: u32 = 3;
pub const GRAVITY_RIGHT: u32 = 4;
pub const GRAVITY_TOP_LEFT: u32 = 5;
pub const GRAVITY_BOTTOM_LEFT: u32 = 6;
pub const GRAVITY_TOP_RIGHT: u32 = 7;
pub const GRAVITY_BOTTOM_RIGHT: u32 = 8;

pub const ADJUST_NONE: u32 = 0;
pub const ADJUST_SLIDE_X: u32 = 1;
pub const ADJUST_SLIDE_Y: u32 = 2;
pub const ADJUST_FLIP_X: u32 = 4;
pub const ADJUST_FLIP_Y: u32 = 8;
pub const ADJUST_RESIZE_X: u32 = 16;
pub const ADJUST_RESIZE_Y: u32 = 32;
const ADJUST_ALL: u32 = 0x3f;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowGeometry {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl WindowGeometry {
    pub fn rect(self) -> (i64, i64, i64, i64) {
        (
            i64::from(self.x),
            i64::from(self.y),
            i64::from(self.x) + i64::from(self.width),
            i64::from(self.y) + i64::from(self.height),
        )
    }
}

/// Half-open point-in-rectangle test shared by region and mapping geometry.
pub(crate) fn rect_contains(x: i32, y: i32, width: u32, height: u32, px: i32, py: i32) -> bool {
    let px = i64::from(px);
    let py = i64::from(py);
    let x0 = i64::from(x);
    let y0 = i64::from(y);
    let x1 = x0.saturating_add(i64::from(width));
    let y1 = y0.saturating_add(i64::from(height));
    px >= x0 && px < x1 && py >= y0 && py < y1
}

/// Allocation-free mapping from a visible output-space rectangle to
/// surface-local coordinates. `(x, y, width, height)` is the half-open output
/// rectangle used for hit testing; `(origin_x, origin_y)` is the surface-local
/// coordinate corresponding to its top-left pixel (committed xdg window
/// geometry origin or placed buffer `src_x`/`src_y`). Keeping the origin with
/// the visible rectangle ensures hit testing, delivered pointer coordinates and
/// capture content coordinates all describe the same point.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SurfaceMapping {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub origin_x: i32,
    pub origin_y: i32,
}

impl SurfaceMapping {
    /// Zero-origin mapping for legacy/sized-only placements.
    pub const fn new(x: i32, y: i32, width: u32, height: u32) -> Self {
        Self {
            x,
            y,
            width,
            height,
            origin_x: 0,
            origin_y: 0,
        }
    }

    pub const fn from_rect_and_origin(
        x: i32,
        y: i32,
        width: u32,
        height: u32,
        origin_x: i32,
        origin_y: i32,
    ) -> Self {
        Self {
            x,
            y,
            width,
            height,
            origin_x,
            origin_y,
        }
    }

    pub const fn with_origin(self, origin_x: i32, origin_y: i32) -> Self {
        Self {
            origin_x,
            origin_y,
            ..self
        }
    }

    pub const fn is_empty(self) -> bool {
        self.width == 0 || self.height == 0
    }

    pub fn contains(&self, x: i32, y: i32) -> bool {
        rect_contains(self.x, self.y, self.width, self.height, x, y)
    }

    /// Surface-local coordinate corresponding to an output-space point:
    /// `(output - visible_origin) + surface_origin`, saturated to `i32`.
    pub fn to_surface_local(&self, output_x: i32, output_y: i32) -> (i32, i32) {
        let local_x = i64::from(output_x) - i64::from(self.x) + i64::from(self.origin_x);
        let local_y = i64::from(output_y) - i64::from(self.y) + i64::from(self.origin_y);
        (
            local_x.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
            local_y.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
        )
    }

    /// Output-space coordinate corresponding to a surface-local point.
    pub fn to_output(&self, local_x: i32, local_y: i32) -> (i32, i32) {
        let output_x = i64::from(local_x) + i64::from(self.x) - i64::from(self.origin_x);
        let output_y = i64::from(local_y) + i64::from(self.y) - i64::from(self.origin_y);
        (
            output_x.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
            output_y.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
        )
    }

    /// Clip the visible output rectangle to `(cx, cy, cw, ch)` and shift the
    /// surface-local origin by the clipped top-left offset. Returns `None`
    /// when the intersection is empty.
    pub fn clip(&self, cx: i32, cy: i32, cw: u32, ch: u32) -> Option<Self> {
        let x0 = i64::from(self.x).max(i64::from(cx));
        let y0 = i64::from(self.y).max(i64::from(cy));
        let x1 = i64::from(self.x)
            .saturating_add(i64::from(self.width))
            .min(i64::from(cx).saturating_add(i64::from(cw)));
        let y1 = i64::from(self.y)
            .saturating_add(i64::from(self.height))
            .min(i64::from(cy).saturating_add(i64::from(ch)));
        if x1 <= x0 || y1 <= y0 {
            return None;
        }
        let width = u32::try_from(x1 - x0).ok()?;
        let height = u32::try_from(y1 - y0).ok()?;
        let x = i32::try_from(x0).ok()?;
        let y = i32::try_from(y0).ok()?;
        let origin_x = (i64::from(self.origin_x) + (x0 - i64::from(self.x)))
            .clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
        let origin_y = (i64::from(self.origin_y) + (y0 - i64::from(self.y)))
            .clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
        Some(Self {
            x,
            y,
            width,
            height,
            origin_x,
            origin_y,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PopupGeometry {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Positioner {
    pub width: i32,
    pub height: i32,
    pub anchor_x: i32,
    pub anchor_y: i32,
    pub anchor_width: i32,
    pub anchor_height: i32,
    pub anchor: u32,
    pub gravity: u32,
    pub adjustment: u32,
    pub offset_x: i32,
    pub offset_y: i32,
    pub reactive: bool,
    pub parent_size: Option<(i32, i32)>,
    pub parent_configure: Option<u32>,
}

impl Default for Positioner {
    fn default() -> Self {
        Self {
            width: 0,
            height: 0,
            anchor_x: 0,
            anchor_y: 0,
            anchor_width: 0,
            anchor_height: 0,
            anchor: ANCHOR_NONE,
            gravity: GRAVITY_NONE,
            adjustment: ADJUST_NONE,
            offset_x: 0,
            offset_y: 0,
            reactive: false,
            parent_size: None,
            parent_configure: None,
        }
    }
}

pub fn valid_anchor(value: u32) -> bool {
    value <= ANCHOR_BOTTOM_RIGHT
}

pub fn valid_gravity(value: u32) -> bool {
    value <= GRAVITY_BOTTOM_RIGHT
}

pub fn valid_adjustment(value: u32) -> bool {
    value & !ADJUST_ALL == 0
}

impl Positioner {
    pub fn complete(&self) -> bool {
        self.width > 0
            && self.height > 0
            && self.anchor_width > 0
            && self.anchor_height > 0
            && valid_anchor(self.anchor)
            && valid_gravity(self.gravity)
            && valid_adjustment(self.adjustment)
    }

    fn anchor_edge(anchor: u32, edge: u32) -> bool {
        match edge {
            ANCHOR_TOP => matches!(anchor, ANCHOR_TOP | ANCHOR_TOP_LEFT | ANCHOR_TOP_RIGHT),
            ANCHOR_BOTTOM => {
                matches!(
                    anchor,
                    ANCHOR_BOTTOM | ANCHOR_BOTTOM_LEFT | ANCHOR_BOTTOM_RIGHT
                )
            }
            ANCHOR_LEFT => matches!(anchor, ANCHOR_LEFT | ANCHOR_TOP_LEFT | ANCHOR_BOTTOM_LEFT),
            ANCHOR_RIGHT => {
                matches!(
                    anchor,
                    ANCHOR_RIGHT | ANCHOR_TOP_RIGHT | ANCHOR_BOTTOM_RIGHT
                )
            }
            _ => false,
        }
    }

    fn gravity_edge(gravity: u32, edge: u32) -> bool {
        match edge {
            GRAVITY_TOP => matches!(gravity, GRAVITY_TOP | GRAVITY_TOP_LEFT | GRAVITY_TOP_RIGHT),
            GRAVITY_BOTTOM => {
                matches!(
                    gravity,
                    GRAVITY_BOTTOM | GRAVITY_BOTTOM_LEFT | GRAVITY_BOTTOM_RIGHT
                )
            }
            GRAVITY_LEFT => matches!(
                gravity,
                GRAVITY_LEFT | GRAVITY_TOP_LEFT | GRAVITY_BOTTOM_LEFT
            ),
            GRAVITY_RIGHT => {
                matches!(
                    gravity,
                    GRAVITY_RIGHT | GRAVITY_TOP_RIGHT | GRAVITY_BOTTOM_RIGHT
                )
            }
            _ => false,
        }
    }

    fn anchor_point(&self, anchor: u32) -> (i32, i32) {
        let dy = if Self::anchor_edge(anchor, ANCHOR_TOP) {
            0
        } else if Self::anchor_edge(anchor, ANCHOR_BOTTOM) {
            self.anchor_height
        } else {
            self.anchor_height / 2
        };
        let dx = if Self::anchor_edge(anchor, ANCHOR_LEFT) {
            0
        } else if Self::anchor_edge(anchor, ANCHOR_RIGHT) {
            self.anchor_width
        } else {
            self.anchor_width / 2
        };
        (
            self.anchor_x.saturating_add(dx),
            self.anchor_y.saturating_add(dy),
        )
    }

    fn unconstrained(&self, anchor: u32, gravity: u32) -> PopupGeometry {
        let (px, py) = self.anchor_point(anchor);
        let x = if Self::gravity_edge(gravity, GRAVITY_LEFT) {
            px.saturating_sub(self.width)
        } else if Self::gravity_edge(gravity, GRAVITY_RIGHT) {
            px
        } else {
            px.saturating_sub(self.width / 2)
        };
        let y = if Self::gravity_edge(gravity, GRAVITY_TOP) {
            py.saturating_sub(self.height)
        } else if Self::gravity_edge(gravity, GRAVITY_BOTTOM) {
            py
        } else {
            py.saturating_sub(self.height / 2)
        };
        PopupGeometry {
            x: x.saturating_add(self.offset_x),
            y: y.saturating_add(self.offset_y),
            width: self.width.max(1) as u32,
            height: self.height.max(1) as u32,
        }
    }

    fn invert_anchor_x(anchor: u32) -> u32 {
        match anchor {
            ANCHOR_LEFT => ANCHOR_RIGHT,
            ANCHOR_RIGHT => ANCHOR_LEFT,
            ANCHOR_TOP_LEFT => ANCHOR_TOP_RIGHT,
            ANCHOR_TOP_RIGHT => ANCHOR_TOP_LEFT,
            ANCHOR_BOTTOM_LEFT => ANCHOR_BOTTOM_RIGHT,
            ANCHOR_BOTTOM_RIGHT => ANCHOR_BOTTOM_LEFT,
            other => other,
        }
    }

    fn invert_anchor_y(anchor: u32) -> u32 {
        match anchor {
            ANCHOR_TOP => ANCHOR_BOTTOM,
            ANCHOR_BOTTOM => ANCHOR_TOP,
            ANCHOR_TOP_LEFT => ANCHOR_BOTTOM_LEFT,
            ANCHOR_BOTTOM_LEFT => ANCHOR_TOP_LEFT,
            ANCHOR_TOP_RIGHT => ANCHOR_BOTTOM_RIGHT,
            ANCHOR_BOTTOM_RIGHT => ANCHOR_TOP_RIGHT,
            other => other,
        }
    }

    fn invert_gravity_x(gravity: u32) -> u32 {
        match gravity {
            GRAVITY_LEFT => GRAVITY_RIGHT,
            GRAVITY_RIGHT => GRAVITY_LEFT,
            GRAVITY_TOP_LEFT => GRAVITY_TOP_RIGHT,
            GRAVITY_TOP_RIGHT => GRAVITY_TOP_LEFT,
            GRAVITY_BOTTOM_LEFT => GRAVITY_BOTTOM_RIGHT,
            GRAVITY_BOTTOM_RIGHT => GRAVITY_BOTTOM_LEFT,
            other => other,
        }
    }

    fn invert_gravity_y(gravity: u32) -> u32 {
        match gravity {
            GRAVITY_TOP => GRAVITY_BOTTOM,
            GRAVITY_BOTTOM => GRAVITY_TOP,
            GRAVITY_TOP_LEFT => GRAVITY_BOTTOM_LEFT,
            GRAVITY_BOTTOM_LEFT => GRAVITY_TOP_LEFT,
            GRAVITY_TOP_RIGHT => GRAVITY_BOTTOM_RIGHT,
            GRAVITY_BOTTOM_RIGHT => GRAVITY_TOP_RIGHT,
            other => other,
        }
    }
}

fn popup_offsets(target: (i32, i32, i32, i32), geo: PopupGeometry) -> (i64, i64, i64, i64) {
    let tx = i64::from(target.0);
    let ty = i64::from(target.1);
    let tw = i64::from(target.2).max(0);
    let th = i64::from(target.3).max(0);
    let gx = i64::from(geo.x);
    let gy = i64::from(geo.y);
    let gw = i64::from(geo.width);
    let gh = i64::from(geo.height);
    (tx - gx, gx + gw - (tx + tw), ty - gy, gy + gh - (ty + th))
}

/// Position a popup according to `positioner` relative to the parent window
/// geometry, constrained (flip, slide, resize precedence) to `target`, which is
/// expressed in the same parent-relative coordinates: `(x, y, width, height)`.
pub fn popup_geometry(positioner: &Positioner, target: (i32, i32, i32, i32)) -> PopupGeometry {
    let mut anchor = positioner.anchor;
    let mut gravity = positioner.gravity;
    let mut geo = positioner.unconstrained(anchor, gravity);
    if target.2 <= 0 || target.3 <= 0 {
        return geo;
    }
    let (mut left, mut right, mut top, mut bottom) = popup_offsets(target, geo);
    if (left > 0 || right > 0) && positioner.adjustment & ADJUST_FLIP_X != 0 {
        let new_anchor = Positioner::invert_anchor_x(anchor);
        let new_gravity = Positioner::invert_gravity_x(gravity);
        let new_geo = positioner.unconstrained(new_anchor, new_gravity);
        let (nl, nr, _, _) = popup_offsets(target, new_geo);
        if nl <= 0 && nr <= 0 {
            anchor = new_anchor;
            gravity = new_gravity;
            geo = new_geo;
            left = 0;
            right = 0;
        }
    }
    if (top > 0 || bottom > 0) && positioner.adjustment & ADJUST_FLIP_Y != 0 {
        let new_anchor = Positioner::invert_anchor_y(anchor);
        let new_gravity = Positioner::invert_gravity_y(gravity);
        let new_geo = positioner.unconstrained(new_anchor, new_gravity);
        let (_, _, nt, nb) = popup_offsets(target, new_geo);
        if nt <= 0 && nb <= 0 {
            anchor = new_anchor;
            gravity = new_gravity;
            geo = new_geo;
            top = 0;
            bottom = 0;
        }
    }
    if (left > 0 || right > 0) && positioner.adjustment & ADJUST_SLIDE_X != 0 {
        let tx = i64::from(target.0);
        let tw = i64::from(target.2);
        let gw = i64::from(geo.width);
        let x = if gw <= tw {
            i64::from(geo.x).clamp(tx, tx + tw - gw)
        } else {
            tx
        };
        geo.x = x as i32;
        let (nl, nr, _, _) = popup_offsets(target, geo);
        left = nl;
        right = nr;
    }
    if (top > 0 || bottom > 0) && positioner.adjustment & ADJUST_SLIDE_Y != 0 {
        let ty = i64::from(target.1);
        let th = i64::from(target.3);
        let gh = i64::from(geo.height);
        let y = if gh <= th {
            i64::from(geo.y).clamp(ty, ty + th - gh)
        } else {
            ty
        };
        geo.y = y as i32;
        let (_, _, nt, nb) = popup_offsets(target, geo);
        top = nt;
        bottom = nb;
    }
    if positioner.adjustment & ADJUST_RESIZE_X != 0 && (left > 0 || right > 0) {
        let x0 = i64::from(geo.x).max(i64::from(target.0));
        let x1 = (i64::from(geo.x) + i64::from(geo.width))
            .min(i64::from(target.0) + i64::from(target.2));
        if x1 > x0 {
            geo.x = x0 as i32;
            geo.width = (x1 - x0) as u32;
        }
    }
    if positioner.adjustment & ADJUST_RESIZE_Y != 0 && (top > 0 || bottom > 0) {
        let y0 = i64::from(geo.y).max(i64::from(target.1));
        let y1 = (i64::from(geo.y) + i64::from(geo.height))
            .min(i64::from(target.1) + i64::from(target.3));
        if y1 > y0 {
            geo.y = y0 as i32;
            geo.height = (y1 - y0) as u32;
        }
    }
    let _ = (anchor, gravity);
    geo
}

/// Clamp a requested window geometry to a bounds rectangle `(x0, y0, x1, y1)`
/// in surface coordinates. Returns `None` when the effective width or height
/// would be zero (invalid window geometry).
pub fn clamp_window_geometry(
    geometry: WindowGeometry,
    bounds: (i64, i64, i64, i64),
) -> Option<WindowGeometry> {
    let gx0 = i64::from(geometry.x);
    let gy0 = i64::from(geometry.y);
    let gx1 = gx0.checked_add(i64::from(geometry.width))?;
    let gy1 = gy0.checked_add(i64::from(geometry.height))?;
    let x0 = gx0.max(bounds.0);
    let y0 = gy0.max(bounds.1);
    let x1 = gx1.min(bounds.2);
    let y1 = gy1.min(bounds.3);
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    let width = u32::try_from(x1 - x0).ok()?;
    let height = u32::try_from(y1 - y0).ok()?;
    Some(WindowGeometry {
        x: i32::try_from(x0).ok()?,
        y: i32::try_from(y0).ok()?,
        width,
        height,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pos(anchor: u32, gravity: u32, adjustment: u32) -> Positioner {
        Positioner {
            width: 80,
            height: 60,
            anchor_x: 10,
            anchor_y: 80,
            anchor_width: 20,
            anchor_height: 10,
            anchor,
            gravity,
            adjustment,
            ..Positioner::default()
        }
    }

    #[test]
    fn common_anchor_gravity_and_offset_placement() {
        let p = pos(ANCHOR_BOTTOM_LEFT, GRAVITY_BOTTOM_RIGHT, ADJUST_NONE);
        let g = popup_geometry(&p, (0, 0, 320, 240));
        assert_eq!((g.x, g.y, g.width, g.height), (10, 90, 80, 60));
        let mut p2 = p;
        p2.offset_x = 3;
        p2.offset_y = -4;
        let g2 = popup_geometry(&p2, (0, 0, 320, 240));
        assert_eq!((g2.x, g2.y), (13, 86));
        // gravity top/left extends toward top-left of the anchor point
        let p3 = pos(ANCHOR_TOP_RIGHT, GRAVITY_TOP_LEFT, ADJUST_NONE);
        let g3 = popup_geometry(&p3, (0, 0, 320, 240));
        assert_eq!((g3.x, g3.y), (-50, 20));
    }

    #[test]
    fn flip_slide_and_resize_precedence_is_deterministic() {
        // Popup anchored near bottom-right overflows; flip moves it above/left.
        let mut p = pos(
            ANCHOR_BOTTOM_RIGHT,
            GRAVITY_BOTTOM_RIGHT,
            ADJUST_FLIP_X | ADJUST_FLIP_Y,
        );
        p.anchor_x = 290;
        p.anchor_y = 220;
        let g = popup_geometry(&p, (0, 0, 320, 240));
        assert!(g.x + g.width as i32 <= 320);
        assert!(g.y + g.height as i32 <= 240);
        // Slide clamps fully inside the target.
        let mut p = pos(
            ANCHOR_BOTTOM_RIGHT,
            GRAVITY_BOTTOM_RIGHT,
            ADJUST_SLIDE_X | ADJUST_SLIDE_Y,
        );
        p.anchor_x = 290;
        p.anchor_y = 220;
        let g = popup_geometry(&p, (0, 0, 320, 240));
        assert_eq!((g.x, g.y), (240, 180));
        // Resize shrinks to the output edge when slide is absent.
        let p = pos(
            ANCHOR_BOTTOM_RIGHT,
            GRAVITY_BOTTOM_RIGHT,
            ADJUST_RESIZE_X | ADJUST_RESIZE_Y,
        );
        let mut p = p;
        p.anchor_x = 290;
        p.anchor_y = 220;
        let g = popup_geometry(&p, (0, 0, 320, 240));
        assert_eq!((g.x, g.y, g.width, g.height), (310, 230, 10, 10));
    }

    #[test]
    fn surface_mapping_round_trips_clips_and_saturates() {
        let mapping = SurfaceMapping::from_rect_and_origin(20, 30, 40, 20, 10, 8);
        assert_eq!(mapping.to_surface_local(20, 30), (10, 8));
        assert_eq!(mapping.to_surface_local(59, 49), (49, 27));
        let local = mapping.to_surface_local(25, 35);
        assert_eq!(local, (15, 13));
        assert_eq!(
            mapping.to_surface_local(20 + local.0 - 10, 30 + local.1 - 8),
            local
        );
        assert!(mapping.contains(20, 30));
        assert!(mapping.contains(59, 49));
        assert!(!mapping.contains(60, 49));
        assert!(!mapping.contains(20, 50));

        // Clipping from the left/top shifts the surface-local origin so the
        // same output pixel keeps the same surface-local coordinate.
        let clipped = mapping.clip(25, 32, 20, 20).expect("intersection");
        assert_eq!(
            (clipped.x, clipped.y, clipped.width, clipped.height),
            (25, 32, 20, 18)
        );
        assert_eq!((clipped.origin_x, clipped.origin_y), (15, 10));
        assert_eq!(
            clipped.to_surface_local(25, 32),
            mapping.to_surface_local(25, 32)
        );
        assert_eq!(
            clipped.to_surface_local(44, 49),
            mapping.to_surface_local(44, 49)
        );
        assert!(mapping.clip(60, 30, 5, 5).is_none());
        assert!(mapping.clip(20, 50, 5, 5).is_none());
        assert!(mapping.clip(0, 0, 20, 20).is_none());

        // Saturating conversion never overflows at i32 extremes.
        let extreme =
            SurfaceMapping::from_rect_and_origin(i32::MIN, i32::MAX, 1, 1, i32::MAX, i32::MIN);
        assert_eq!(
            extreme.to_surface_local(i32::MAX, i32::MIN),
            (i32::MAX, i32::MIN)
        );
        assert_eq!(SurfaceMapping::new(0, 0, 4, 4).origin_x, 0);
    }

    #[test]
    fn effective_window_geometry_clamps_and_rejects_empty() {
        let g = WindowGeometry {
            x: 8,
            y: 6,
            width: 100,
            height: 80,
        };
        assert_eq!(clamp_window_geometry(g, (0, 0, 160, 120)), Some(g));
        let edge = WindowGeometry {
            x: 140,
            y: 100,
            width: 40,
            height: 40,
        };
        assert_eq!(
            clamp_window_geometry(edge, (0, 0, 160, 120)),
            Some(WindowGeometry {
                x: 140,
                y: 100,
                width: 20,
                height: 20
            })
        );
        let outside = WindowGeometry {
            x: 200,
            y: 200,
            width: 20,
            height: 20,
        };
        assert_eq!(clamp_window_geometry(outside, (0, 0, 160, 120)), None);
        let negative = WindowGeometry {
            x: -10,
            y: -5,
            width: 12,
            height: 10,
        };
        assert_eq!(
            clamp_window_geometry(negative, (0, 0, 160, 120)),
            Some(WindowGeometry {
                x: 0,
                y: 0,
                width: 2,
                height: 5
            })
        );
        assert!(!Positioner::default().complete());
        assert!(pos(ANCHOR_BOTTOM_LEFT, GRAVITY_BOTTOM_RIGHT, ADJUST_SLIDE_X).complete());
        assert!(!valid_adjustment(0x40));
        assert!(!valid_anchor(9));
        assert!(!valid_gravity(9));
    }
}
