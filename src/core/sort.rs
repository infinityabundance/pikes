//! Compact stable insertion sorts for bounded authority lists.
//!
//! The standard slice sorts generate a large stable-sort implementation per
//! element/key closure type. Authority-owned lists are bounded (surfaces,
//! layers, popups, bindings, notifications, lock surfaces) so one small
//! stable insertion sort preserves exact ordering with a fraction of the code.

use super::SurfaceKey;

/// Stable ascending sort using a strict "before" predicate. Adjacent swaps
/// stop on equal elements, so equal keys retain their input order exactly.
pub(crate) fn sort_by<T, F: FnMut(&T, &T) -> bool>(items: &mut [T], mut before: F) {
    for index in 1..items.len() {
        let mut cursor = index;
        while cursor > 0 && before(&items[cursor], &items[cursor - 1]) {
            items.swap(cursor, cursor - 1);
            cursor -= 1;
        }
    }
}

pub(crate) fn sort<T: Ord>(items: &mut [T]) {
    sort_by(items, |left, right| left < right);
}

pub(crate) fn sort_by_key<T, K: Ord, F: FnMut(&T) -> K>(items: &mut [T], mut key: F) {
    sort_by(items, |left, right| key(left) < key(right));
}

/// Sort `(SurfaceKey, creation_order)` pairs newest-first, stably.
pub(crate) fn sort_surface_order_desc(items: &mut [(SurfaceKey, u64)]) {
    sort_by(items, |left, right| left.1 > right.1);
}

/// Sort `(SurfaceKey, creation_order)` pairs oldest-first, stably.
pub(crate) fn sort_surface_order_asc(items: &mut [(SurfaceKey, u64)]) {
    sort_by(items, |left, right| left.1 < right.1);
}
