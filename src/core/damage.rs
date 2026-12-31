//! Bounded client damage retention and output-space rectangle helpers.
//!
//! Damage rectangles crossing the authority/worker IPC are half-open integer
//! rectangles in destination (output) coordinates. Client surface damage is
//! validated and clipped to the committed buffer dimensions before it is
//! retained. All operations are pure, checked and bounded.

#![deny(unsafe_code)]

/// Maximum damage rectangles retained per snapshot or carried by one
/// authority-to-worker present/scene message. Larger client damage sets merge
/// into one conservative bounding rectangle.
pub const MAX_DAMAGE_RECTS: usize = 8;

/// Half-open destination-space damage rectangle (`x, y, width, height`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IpcRect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl IpcRect {
    /// Build a validated positive-area rectangle from half-open coordinates.
    pub fn from_xyxy(x0: i64, y0: i64, x1: i64, y1: i64) -> Option<Self> {
        if x1 <= x0 || y1 <= y0 {
            return None;
        }
        let x = i32::try_from(x0).ok()?;
        let y = i32::try_from(y0).ok()?;
        let width = u32::try_from(x1 - x0).ok()?;
        let height = u32::try_from(y1 - y0).ok()?;
        Some(Self {
            x,
            y,
            width,
            height,
        })
    }

    pub fn is_empty(&self) -> bool {
        self.width == 0 || self.height == 0
    }

    /// Validate field bounds against a destination dimension limit. Empty
    /// rectangles and values that cannot fit the destination coordinate range
    /// are rejected rather than silently trusted.
    pub fn validate(&self, max_dim: u32) -> bool {
        if self.width == 0 || self.height == 0 || self.width > max_dim || self.height > max_dim {
            return false;
        }
        let limit = max_dim.saturating_mul(4);
        self.x.unsigned_abs() <= limit && self.y.unsigned_abs() <= limit
    }

    /// Clip to `[0, width) x [0, height)`. Returns `None` when empty.
    pub fn clipped_to(&self, width: u32, height: u32) -> Option<Self> {
        let x0 = i64::from(self.x).max(0);
        let y0 = i64::from(self.y).max(0);
        let x1 = i64::from(self.x)
            .saturating_add(i64::from(self.width))
            .min(i64::from(width));
        let y1 = i64::from(self.y)
            .saturating_add(i64::from(self.height))
            .min(i64::from(height));
        Self::from_xyxy(x0, y0, x1, y1)
    }

    pub fn union(&self, other: &Self) -> Option<Self> {
        if self.is_empty() {
            return (!other.is_empty()).then_some(*other);
        }
        if other.is_empty() {
            return Some(*self);
        }
        let x0 = i64::from(self.x).min(i64::from(other.x));
        let y0 = i64::from(self.y).min(i64::from(other.y));
        let x1 = i64::from(self.x)
            .saturating_add(i64::from(self.width))
            .max(i64::from(other.x).saturating_add(i64::from(other.width)));
        let y1 = i64::from(self.y)
            .saturating_add(i64::from(self.height))
            .max(i64::from(other.y).saturating_add(i64::from(other.height)));
        Self::from_xyxy(x0, y0, x1, y1)
    }
}

/// True when a validated surface-local damage set is non-empty and covers
/// strictly less than the full surface. Invalid or full-surface sets require
/// conservative full snapshot handling.
pub fn partial_surface_damage(rects: &[IpcRect], width: u32, height: u32) -> bool {
    if width == 0 || height == 0 || rects.is_empty() || rects.len() > MAX_DAMAGE_RECTS {
        return false;
    }
    let mut area = 0u64;
    for rect in rects {
        if rect.clipped_to(width, height).as_ref() != Some(rect) {
            return false;
        }
        area = area.saturating_add(u64::from(rect.width) * u64::from(rect.height));
    }
    area < u64::from(width) * u64::from(height)
}

/// The full surface as one damage rectangle.
pub fn full_surface_damage(width: u32, height: u32) -> Vec<IpcRect> {
    if width == 0 || height == 0 {
        return Vec::new();
    }
    vec![IpcRect {
        x: 0,
        y: 0,
        width,
        height,
    }]
}

/// Bound a rectangle set to `MAX_DAMAGE_RECTS`, dropping empty rectangles.
/// When the set cannot fit, every rectangle is merged into one conservative
/// bounding rectangle so no changed pixel is lost.
pub fn bound_damage_rects(rects: Vec<IpcRect>) -> Vec<IpcRect> {
    let mut kept: Vec<IpcRect> = Vec::with_capacity(rects.len().min(MAX_DAMAGE_RECTS));
    for rect in &rects {
        if !rect.is_empty() && kept.len() < MAX_DAMAGE_RECTS && !kept.contains(rect) {
            kept.push(*rect);
        }
    }
    if kept.len() < MAX_DAMAGE_RECTS {
        return kept;
    }
    // Re-scan for any rectangle the bounded prefix dropped. Only merge when
    // necessary; a set already within the bound is returned unchanged.
    let all_fit = rects
        .iter()
        .filter(|rect| !rect.is_empty())
        .all(|rect| kept.contains(rect));
    if all_fit {
        return kept;
    }
    let mut bounds: Option<IpcRect> = None;
    for rect in rects.iter().filter(|rect| !rect.is_empty()) {
        bounds = Some(match bounds {
            Some(current) => current.union(rect).unwrap_or(current),
            None => *rect,
        });
    }
    bounds.into_iter().collect()
}

/// Merge two rectangle sets conservatively into a bounded set.
pub fn merge_damage_rects(mut left: Vec<IpcRect>, right: &[IpcRect]) -> Vec<IpcRect> {
    left.extend_from_slice(right);
    bound_damage_rects(left)
}

/// Validate and clip client-supplied surface damage to the committed surface.
///
/// `force_full` is used when the compositor cannot interpret the surface
/// coordinate space (non-unity buffer scale or non-normal transform): the whole
/// surface is damaged so no changed pixel is missed. A new buffer with no
/// damage also damages the full surface. Supplied damage entirely outside the
/// surface yields an empty set, which the worker treats conservatively as
/// unknown content damage.
pub fn normalize_surface_damage(
    raw: &[IpcRect],
    force_full: bool,
    surface_width: u32,
    surface_height: u32,
) -> Vec<IpcRect> {
    if surface_width == 0 || surface_height == 0 {
        return Vec::new();
    }
    if force_full || raw.is_empty() {
        return full_surface_damage(surface_width, surface_height);
    }
    let mut clipped = Vec::with_capacity(raw.len().min(MAX_DAMAGE_RECTS));
    let mut overflow = false;
    for rect in raw {
        if rect.is_empty() {
            continue;
        }
        if let Some(rect) = rect.clipped_to(surface_width, surface_height) {
            clipped.push(rect);
        }
        if clipped.len() >= MAX_DAMAGE_RECTS {
            overflow = raw.len() > MAX_DAMAGE_RECTS;
            break;
        }
    }
    if overflow || raw.len() > MAX_DAMAGE_RECTS {
        // Bound the number of processed rectangles even for hostile clients:
        // merge every clipped rectangle into one surface-clipped bounds rect.
        let mut bounds: Option<IpcRect> = None;
        for rect in raw {
            let Some(clipped) = rect.clipped_to(surface_width, surface_height) else {
                continue;
            };
            bounds = Some(match bounds {
                Some(current) => current.union(&clipped).unwrap_or(current),
                None => clipped,
            });
        }
        return bounds.into_iter().collect();
    }
    bound_damage_rects(clipped)
}

fn div_floor(a: i64, b: i64) -> i64 {
    let q = a / b;
    if a % b != 0 && (a < 0) != (b < 0) {
        q - 1
    } else {
        q
    }
}

fn div_ceil(a: i64, b: i64) -> i64 {
    -div_floor(-a, b)
}

/// Map a source rectangle to destination coordinates by a rational scale,
/// rounding the lower edges down and upper edges up so the resulting
/// destination damage is a conservative superset.
pub fn scale_rect_outward(
    rect: (i64, i64, i64, i64),
    source: (u32, u32),
    destination: (u32, u32),
) -> Option<(i64, i64, i64, i64)> {
    let (x0, y0, x1, y1) = rect;
    let (src_w, src_h) = source;
    let (dst_w, dst_h) = destination;
    if x1 <= x0 || y1 <= y0 || src_w == 0 || src_h == 0 || dst_w == 0 || dst_h == 0 {
        return None;
    }
    let sw = i64::from(src_w);
    let sh = i64::from(src_h);
    let dw = i64::from(dst_w);
    let dh = i64::from(dst_h);
    let dx0 = div_floor(x0.saturating_mul(dw), sw);
    let dy0 = div_floor(y0.saturating_mul(dh), sh);
    let dx1 = div_ceil(x1.saturating_mul(dw), sw);
    let dy1 = div_ceil(y1.saturating_mul(dh), sh);
    (dx1 > dx0 && dy1 > dy0).then_some((dx0, dy0, dx1, dy1))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: i32, y: i32, width: u32, height: u32) -> IpcRect {
        IpcRect {
            x,
            y,
            width,
            height,
        }
    }

    #[test]
    fn validate_rejects_empty_oversized_and_out_of_range_rects() {
        assert!(rect(0, 0, 1, 1).validate(8192));
        assert!(rect(-10, -10, 20, 20).validate(8192));
        assert!(!rect(0, 0, 0, 1).validate(8192));
        assert!(!rect(0, 0, 1, 0).validate(8192));
        assert!(!rect(0, 0, 8193, 1).validate(8192));
        assert!(!rect(i32::MIN, 0, 1, 1).validate(8192));
        assert!(!rect(0, 0, u32::MAX, 1).validate(8192));
    }

    #[test]
    fn clipping_handles_negative_origin_and_saturating_overflow() {
        assert_eq!(
            rect(-4, -4, 10, 10).clipped_to(8, 8),
            Some(rect(0, 0, 6, 6))
        );
        assert_eq!(rect(8, 0, 4, 4).clipped_to(8, 8), None);
        assert_eq!(
            rect(10, 10, u32::MAX, u32::MAX).clipped_to(20, 20),
            Some(rect(10, 10, 10, 10))
        );
        assert_eq!(rect(0, 0, 0, 0).clipped_to(8, 8), None);
    }

    #[test]
    fn normalize_damages_full_surface_on_missing_damage_or_forced_full() {
        assert_eq!(
            normalize_surface_damage(&[], false, 40, 30),
            vec![rect(0, 0, 40, 30)]
        );
        assert_eq!(
            normalize_surface_damage(&[rect(1, 1, 4, 4)], true, 40, 30),
            vec![rect(0, 0, 40, 30)]
        );
        // Supplied damage fully outside the surface clips to nothing.
        assert!(normalize_surface_damage(&[rect(50, 50, 4, 4)], false, 40, 30).is_empty());
        // Supplied damage is clipped to surface bounds.
        assert_eq!(
            normalize_surface_damage(&[rect(-5, -5, 20, 20)], false, 40, 30),
            vec![rect(0, 0, 15, 15)]
        );
    }

    #[test]
    fn normalize_and_bound_merge_oversized_client_damage_sets() {
        let many: Vec<IpcRect> = (0..(MAX_DAMAGE_RECTS * 4))
            .map(|i| rect((i % 8) as i32 * 5, (i / 8) as i32 * 5, 2, 2))
            .collect();
        let bounded = normalize_surface_damage(&many, false, 40, 30);
        assert_eq!(bounded.len(), 1);
        assert_eq!(bounded[0], rect(0, 0, 37, 17));

        let mut fits = Vec::new();
        for i in 0..MAX_DAMAGE_RECTS {
            fits.push(rect(i as i32 * 2, 0, 1, 1));
        }
        assert_eq!(normalize_surface_damage(&fits, false, 40, 30), fits);
        let mut too_many = fits.clone();
        too_many.push(rect(30, 20, 2, 2));
        let bounded = normalize_surface_damage(&too_many, false, 40, 30);
        assert_eq!(bounded, vec![rect(0, 0, 32, 22)]);
    }

    #[test]
    fn scale_rect_outward_is_conservative_for_fractional_and_negative_coords() {
        assert_eq!(
            scale_rect_outward((1, 1, 3, 3), (4, 4), (8, 8)),
            Some((2, 2, 6, 6))
        );
        // Non-integral ratio rounds lower edge down and upper edge up.
        assert_eq!(
            scale_rect_outward((1, 1, 2, 2), (3, 3), (10, 10)),
            Some((3, 3, 7, 7))
        );
        // Negative source coordinates (crop) stay outward.
        assert_eq!(
            scale_rect_outward((-3, 0, 1, 3), (4, 4), (8, 8)),
            Some((-6, 0, 2, 6))
        );
        assert_eq!(scale_rect_outward((0, 0, 0, 5), (4, 4), (8, 8)), None);
        assert_eq!(scale_rect_outward((0, 0, 5, 5), (0, 4), (8, 8)), None);
    }
}
