//! Pure, deterministic authority-owned seat/input state for the headless M1
//! milestone. It contains no protocol objects, descriptors, clocks or unsafe
//! code. The session authority translates these transitions into Wayland
//! events and owns all serial allocation.
//!
//! Policies (documented in `docs/contracts.md`):
//! - Keyboard focus follows the most recently *mapped* xdg_toplevel (the most
//!   recent surface to commit a buffer while it holds the xdg_toplevel role).
//!   Repeated commits to an already-mapped toplevel do not change focus. When
//!   the focused toplevel is removed, focus falls back to the next most recent
//!   still-mapped toplevel, or `None`.
//! - Pointer focus is output-space hit-testing over mapped xdg_toplevel
//!   geometry in the same stacking order as the software compositor (higher
//!   `SurfaceKey` is on top). The pointer starts at `(-1, -1)` outside the
//!   output so no surface has pointer focus until a synthetic motion event.
//! - Held input state (keys, buttons, modifiers) is physical, seat-wide state:
//!   press/release/update handlers always mutate it regardless of focus. Focus
//!   only gates protocol delivery. Releases while unfocused clear the physical
//!   set, and `wl_keyboard.enter` reports the current physically held keys, so
//!   later focused clients never inherit phantom held state.
//! - Keys, buttons, pointers, modifiers, focus and serial counters are bounded
//!   and survive presentation-worker replacement because they live here in the
//!   session authority.
#![deny(unsafe_code)]

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use super::layer::{KeyboardInteractivity, LayerKind};
use super::{ConnectionId, SurfaceKey, MAX_LAYERS, OUTPUT_HEIGHT, OUTPUT_WIDTH};

/// Half-open output-space rectangle with its surface-local origin, shared with
/// placement and capture via [`crate::core::surface::SurfaceMapping`].
pub use crate::core::surface::SurfaceMapping as InputRect;

/// Maximum simultaneously pressed synthetic keys tracked for one seat.
pub const MAX_KEYS_DOWN: usize = 32;
/// Maximum pending authority input-serial grants (bounded single-use ring).
pub const MAX_SERIAL_GRANTS: usize = 32;
/// Maximum pending pressed-key action records used to pair press/release serials.
pub const MAX_KEY_ACTIONS: usize = 32;
/// Maximum selection updates (clipboard/primary) one genuine user-action
/// serial may authorize for the same focused connection/seat. Real Chromium
/// updates primary and clipboard selections with one Ctrl+C serial; popup
/// grabs still consume a grant strictly once and never share it with selection.
pub const MAX_SELECTION_SERIAL_USES: u8 = 4;
/// Maximum simultaneously pressed synthetic pointer buttons tracked for one seat.
pub const MAX_POINTER_BUTTONS: usize = 16;
/// Synthetic input coordinates are accepted only in
/// `[-MAX_POINTER_COORD, MAX_POINTER_COORD]` on each axis.
pub const MAX_POINTER_COORD: i32 = 4096;
/// Linux input keycode bound accepted by the seat input path.
pub const MAX_KEYCODE: u32 = 0x3ff;
/// Linux input button code bound accepted by the seat pointer path.
pub const MAX_BUTTON_CODE: u32 = 0xffff;
/// Maximum absolute synthetic axis value.
pub const MAX_AXIS_VALUE: f64 = 4096.0;

/// Axis index values matching `wl_pointer.axis`.
pub const AXIS_VERTICAL: u32 = 0;
pub const AXIS_HORIZONTAL: u32 = 1;
/// Maximum ordered add/subtract rectangles accepted per committed surface
/// input region. A region with more positive rectangles fails closed
/// (click-through) instead of being truncated or approximated.
pub const MAX_INPUT_REGION_RECTS: usize = 64;

type LayerHitRank = (u32, u64, u8, u64, u64, u64);

/// Pointer/keyboard-relevant geometry of one lock surface while the session
/// is locked. Lock surfaces capture all keyboard focus and pointer hit-testing
/// while lock mode is active; ordinary toplevels/layers are never targets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LockInputSurface {
    pub surface: SurfaceKey,
    pub rect: InputRect,
    pub output: u32,
    pub order: u64,
}

/// Order of one rectangle within a committed `wl_surface.set_input_region`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputRegionOp {
    Add,
    Subtract,
}

/// One ordered add/subtract rectangle in surface-local coordinates. Only
/// positive width and height rectangles are valid; non-positive rectangles
/// are skipped during region construction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InputRegionRect {
    pub op: InputRegionOp,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl InputRegionRect {
    pub fn new(op: InputRegionOp, x: i32, y: i32, width: i32, height: i32) -> Option<Self> {
        (width > 0 && height > 0).then_some(Self {
            op,
            x,
            y,
            width,
            height,
        })
    }

    pub fn add(x: i32, y: i32, width: i32, height: i32) -> Option<Self> {
        Self::new(InputRegionOp::Add, x, y, width, height)
    }

    pub fn subtract(x: i32, y: i32, width: i32, height: i32) -> Option<Self> {
        Self::new(InputRegionOp::Subtract, x, y, width, height)
    }

    fn contains(&self, x: i32, y: i32) -> bool {
        if self.width <= 0 || self.height <= 0 {
            return false;
        }
        let x = i64::from(x);
        let y = i64::from(y);
        let x0 = i64::from(self.x);
        let y0 = i64::from(self.y);
        let x1 = x0.saturating_add(i64::from(self.width));
        let y1 = y0.saturating_add(i64::from(self.height));
        x >= x0 && x < x1 && y >= y0 && y < y1
    }
}

/// Bounded pure representation of a committed `wl_surface` input region in
/// surface-local coordinates. Rectangles are evaluated in order: `Add`
/// includes, `Subtract` excludes. An empty region excludes every point
/// (fully click-through). `None` at the owning surface means the default
/// whole-surface region. A region built from more than
/// `MAX_INPUT_REGION_RECTS` positive rectangles is marked overflowed,
/// retains no rectangles and excludes every point (fail-closed click-through)
/// so dropping an operation can never widen the clickable region.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SurfaceInputRegion {
    rects: Vec<InputRegionRect>,
    overflow: bool,
}

impl SurfaceInputRegion {
    pub fn empty() -> Self {
        Self::default()
    }

    /// Explicit fail-closed region that rejects every point.
    pub fn overflow() -> Self {
        Self {
            rects: Vec::new(),
            overflow: true,
        }
    }

    /// Build a region from ordered rectangles, skipping non-positive
    /// dimensions. If more than `MAX_INPUT_REGION_RECTS` positive rectangles
    /// are encountered, the result is overflowed with no retained rectangles
    /// and rejects every point.
    pub fn from_rects<I: IntoIterator<Item = InputRegionRect>>(rects: I) -> Self {
        let mut out = Vec::new();
        for rect in rects {
            if rect.width <= 0 || rect.height <= 0 {
                continue;
            }
            if out.len() >= MAX_INPUT_REGION_RECTS {
                return Self::overflow();
            }
            out.push(rect);
        }
        Self {
            rects: out,
            overflow: false,
        }
    }

    pub fn rects(&self) -> &[InputRegionRect] {
        &self.rects
    }

    pub fn is_overflow(&self) -> bool {
        self.overflow
    }

    pub fn is_empty(&self) -> bool {
        self.rects.is_empty()
    }

    pub fn contains_local(&self, x: i32, y: i32) -> bool {
        if self.overflow {
            return false;
        }
        let mut inside = false;
        for rect in &self.rects {
            if rect.contains(x, y) {
                inside = matches!(rect.op, InputRegionOp::Add);
            }
        }
        inside
    }
}

/// Pointer/keyboard-relevant geometry and interactivity of one mapped layer
/// surface. Layers are stored in bottom-to-top stacking order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LayerInputSurface {
    pub surface: SurfaceKey,
    pub rect: InputRect,
    pub input_region: Option<SurfaceInputRegion>,
    pub layer: LayerKind,
    pub keyboard: KeyboardInteractivity,
    pub order: u64,
}

/// Pointer-relevant geometry of one mapped popup attached to a layer surface.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LayerPopupInputSurface {
    pub surface: SurfaceKey,
    pub parent: SurfaceKey,
    pub rect: InputRect,
    pub input_region: Option<SurfaceInputRegion>,
    pub layer: LayerKind,
    pub parent_order: u64,
    pub order: u64,
}

/// Pointer-relevant geometry and committed input region of one mapped
/// hierarchy or toplevel surface.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HierarchyInputSurface {
    pub surface: SurfaceKey,
    pub rect: InputRect,
    pub input_region: Option<SurfaceInputRegion>,
}

/// Provenance of one authority-delivered input serial. Only genuine user
/// actions may authorize target-bound protocol operations; focus-enter,
/// leave and configures are notifications and never authorize a popup grab.
/// `KeyboardKeyRelease` is the completion half of an already-pressed user key.
/// A release paired with a tracked genuine `KeyboardKeyPress` action on the
/// same surface/seat/keycode is eligible for popup-grab authorization under
/// strict single-use across the action pair: consuming either member consumes
/// and invalidates the other. An unpaired release is accepted only by
/// clipboard/primary selection (real toolkits use the most recent keyboard
/// serial, which for a key tap is the release), never by popup grabs.
/// `FocusEnterClipboard` is the narrowly scoped keyboard focus-enter kind: it
/// is accepted only by clipboard/primary selection for the currently
/// keyboard-focused surface/seat, never by popup grabs or other operations.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SerialProvenance {
    PointerButtonPress,
    KeyboardKeyPress,
    KeyboardKeyRelease,
    FocusEnter,
    FocusEnterClipboard,
    Notification,
}

impl SerialProvenance {
    pub fn is_user_action(self) -> bool {
        matches!(self, Self::PointerButtonPress | Self::KeyboardKeyPress)
    }

    pub fn is_clipboard_action(self) -> bool {
        matches!(
            self,
            Self::PointerButtonPress | Self::KeyboardKeyPress | Self::KeyboardKeyRelease
        )
    }
}

/// One bounded authorization grant bound to the delivering connection/surface
/// and seat token. Popup grabs consume it strictly once (consuming either
/// member of a paired key press/release action invalidates both); selection
/// updates consume it once per selection request up to
/// `MAX_SELECTION_SERIAL_USES`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SerialGrant {
    pub serial: u32,
    pub surface: SurfaceKey,
    pub seat: u32,
    pub provenance: SerialProvenance,
    selection_uses: u8,
    /// Serial of the opposite member of a paired keyboard action (press or
    /// release), if this grant completed a tracked key action pair.
    pair_serial: Option<u32>,
}

/// Pending pressed-key action awaiting its matching release serial on the same
/// surface/seat/keycode. Bounded by `MAX_KEY_ACTIONS`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct KeyActionRecord {
    surface: SurfaceKey,
    seat: u32,
    keycode: u32,
    press_serial: u32,
}

/// Validation failure for a target-bound serial authorization request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SerialAuthError {
    Unknown,
    NotUserAction,
    WrongConnection,
    WrongSeat,
    TargetNotAuthorized,
}

/// Wayland `wl_keyboard.modifiers` values, owned by the authority.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Modifiers {
    pub depressed: u32,
    pub latched: u32,
    pub locked: u32,
    pub group: u32,
}

/// Result of applying a synthetic key/button transition.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputResult {
    /// Physical state changed and a protocol event should be sent to the
    /// focused client.
    Applied,
    /// Physical state changed, but there is no keyboard/pointer focus, so no
    /// protocol event may be sent.
    NoFocus,
    /// The requested key/button transition is already in that state.
    Duplicate,
    /// A bounded key/button/object/state limit was reached; no change is made.
    Limit,
    /// A release for a key/button that was not logically down; no change is made.
    Ignored,
    /// The key belongs to a bound authority WM shortcut: physical state
    /// changed, the action was evaluated by the WM, and no protocol key event
    /// is delivered to a client.
    Consumed,
}

/// Validation error for synthetic input values or capacity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputError {
    KeycodeOutOfRange,
    ButtonOutOfRange,
    PointerOutOfRange,
    AxisOutOfRange,
    ToplevelLimit,
}

impl std::fmt::Display for InputError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::KeycodeOutOfRange => write!(f, "keycode out of range"),
            Self::ButtonOutOfRange => write!(f, "button out of range"),
            Self::PointerOutOfRange => write!(f, "pointer coordinate out of range"),
            Self::AxisOutOfRange => write!(f, "axis value out of range"),
            Self::ToplevelLimit => write!(f, "mapped toplevel input limit reached"),
        }
    }
}

/// Focus changes produced by one input-state transition. The session layer
/// turns these into protocol leave/enter/motion events using authority serials.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InputDelta {
    pub keyboard_leave: Option<SurfaceKey>,
    pub keyboard_enter: Option<SurfaceKey>,
    pub pointer_leave: Option<SurfaceKey>,
    pub pointer_enter: Option<SurfaceKey>,
    pub pointer_motion: bool,
}

impl InputDelta {
    pub fn keyboard_changed(&self) -> bool {
        self.keyboard_leave.is_some() || self.keyboard_enter.is_some()
    }

    pub fn pointer_changed(&self) -> bool {
        self.pointer_leave.is_some() || self.pointer_enter.is_some() || self.pointer_motion
    }
}

/// Pointer resize edge bits used by the authority interactive drag state.
pub const POINTER_EDGE_LEFT: u8 = 1;
pub const POINTER_EDGE_RIGHT: u8 = 2;
pub const POINTER_EDGE_TOP: u8 = 4;
pub const POINTER_EDGE_BOTTOM: u8 = 8;

/// Bounded authority-owned interactive pointer move/resize state for one WM
/// window (floating geometry or tiled reorder/split ratio). Geometry/layout
/// changes are applied transactionally through `WmCommand`; this state only
/// records the grab origin and the button that must release it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PointerInteraction {
    pub surface: SurfaceKey,
    pub tiled: bool,
    pub resize: bool,
    pub edges: u8,
    pub button: u32,
    pub start_pointer_x: i32,
    pub start_pointer_y: i32,
    pub start_x: i32,
    pub start_y: i32,
    pub start_width: u32,
    pub start_height: u32,
    pub threshold_reached: bool,
}

/// Single-writer authority-owned seat input state.
#[derive(Debug)]
pub struct InputState {
    output_width: u32,
    output_height: u32,
    next_serial: u32,
    next_seat_token: u32,
    serial_grants: VecDeque<SerialGrant>,
    /// Pressed keyboard actions whose release serial has not been delivered
    /// yet. Used to pair press/release serials for single user actions.
    key_actions: VecDeque<KeyActionRecord>,
    keyboard_focus: Option<SurfaceKey>,
    pointer_focus: Option<SurfaceKey>,
    pointer_grab: Option<SurfaceKey>,
    pointer_x: i32,
    pointer_y: i32,
    /// Physically held keys, independent of keyboard focus.
    keys_down: BTreeSet<u32>,
    /// Physically held modifiers, independent of keyboard focus.
    modifiers: Modifiers,
    /// Physically held pointer buttons, independent of pointer focus.
    buttons_down: BTreeSet<u32>,
    /// Pointer buttons whose press was consumed by a WM binding or border
    /// resize grab; their release is swallowed to keep client button state
    /// paired and clean.
    consumed_pointer_buttons: BTreeSet<u32>,
    /// Active interactive pointer move/resize, if any.
    pointer_interaction: Option<PointerInteraction>,
    /// Mapped xdg_toplevel geometry. The `BTreeMap` key order matches the
    /// unmanaged software compositor's bottom-to-top layer order.
    toplevels: BTreeMap<SurfaceKey, HierarchyInputSurface>,
    /// Explicit bottom-to-top toplevel stacking order for pointer hit-testing:
    /// ascending `SurfaceKey` in unmanaged mode, WM stacking order in `--wm`.
    toplevel_order: Vec<SurfaceKey>,
    /// Mapping order, least recent first; the last live entry is focused.
    focus_order: Vec<SurfaceKey>,
    /// Regular (toplevel) keyboard focus before layer-shell override rules.
    toplevel_keyboard_focus: Option<SurfaceKey>,
    /// Mapped layer surfaces in ascending stacking order
    /// (background, bottom, top, overlay; stable insertion order within).
    layer_surfaces: Vec<LayerInputSurface>,
    /// Mapped popups of layer surfaces in ascending layer-band order.
    layer_popups: Vec<LayerPopupInputSurface>,
    /// Last layer surface focused by an authority click-to-focus action
    /// (only `on_demand` surfaces can hold this).
    layer_focus: Option<SurfaceKey>,
    /// True while authority session-lock mode is active (engaging, locked or
    /// lost). Input is routed only to lock surfaces; ordinary clients receive
    /// no key/button/motion/axis events and hold no keyboard/pointer focus.
    lock_active: bool,
    /// Lock surfaces in stable authority order (first receives keyboard focus,
    /// last is topmost for pointer hit-testing within the output).
    lock_surfaces: Vec<LockInputSurface>,
    /// Explicit bottom-to-top pointer hit regions for a non-trivial surface
    /// hierarchy (toplevel window geometry, popups and subsurfaces). Empty
    /// preserves the legacy toplevel/layer hit-test path.
    hierarchy_surfaces: Vec<HierarchyInputSurface>,
    /// Active popup-grab pointer target: all pointer input is captured by this
    /// surface regardless of the hit position until the grab ends.
    grab_focus: Option<HierarchyInputSurface>,
    /// Active popup-grab keyboard focus: topmost mapped grabbing popup. Takes
    /// precedence over toplevel/layer keyboard focus until the grab ends.
    keyboard_grab: Option<SurfaceKey>,
    /// Active Hyprland focus-grab committed whitelist. When present, keyboard
    /// focus is restricted to a mapped whitelisted surface and pointer clicks
    /// outside it clear the grab in the session layer. `None` is no grab.
    focus_grab_whitelist: Option<Vec<SurfaceKey>>,
    /// Regular toplevel focus saved at lock activation and restored on unlock
    /// when that toplevel still exists.
    pre_lock_toplevel_focus: Option<SurfaceKey>,
}

impl Default for InputState {
    fn default() -> Self {
        Self::new()
    }
}

impl InputState {
    pub fn new() -> Self {
        Self {
            output_width: OUTPUT_WIDTH,
            output_height: OUTPUT_HEIGHT,
            next_serial: 1,
            next_seat_token: 1,
            serial_grants: VecDeque::new(),
            key_actions: VecDeque::new(),
            keyboard_focus: None,
            pointer_focus: None,
            pointer_grab: None,
            // Outside the headless output: no pointer focus until a synthetic
            // motion event moves the pointer inside a mapped toplevel.
            pointer_x: -1,
            pointer_y: -1,
            keys_down: BTreeSet::new(),
            modifiers: Modifiers::default(),
            buttons_down: BTreeSet::new(),
            consumed_pointer_buttons: BTreeSet::new(),
            pointer_interaction: None,
            toplevels: BTreeMap::new(),
            toplevel_order: Vec::new(),
            focus_order: Vec::new(),
            toplevel_keyboard_focus: None,
            layer_surfaces: Vec::new(),
            layer_popups: Vec::new(),
            layer_focus: None,
            lock_active: false,
            lock_surfaces: Vec::new(),
            hierarchy_surfaces: Vec::new(),
            grab_focus: None,
            keyboard_grab: None,
            focus_grab_whitelist: None,
            pre_lock_toplevel_focus: None,
        }
    }

    pub fn with_output_size(mut self, width: u32, height: u32) -> Self {
        self.output_width = width;
        self.output_height = height;
        self
    }

    pub fn lock_active(&self) -> bool {
        self.lock_active
    }

    pub fn lock_surface_count(&self) -> usize {
        self.lock_surfaces.len()
    }

    /// Replace the lock-surface input set (per-output lock surfaces). Only
    /// affects effective focus when lock mode is active.
    pub fn sync_lock_surfaces(&mut self, mut surfaces: Vec<LockInputSurface>) -> InputDelta {
        surfaces.retain(|surface| surface.rect.width != 0 && surface.rect.height != 0);
        surfaces.sort_by_key(|surface| {
            (
                surface.output,
                surface.order,
                surface.surface.connection,
                surface.surface.surface,
            )
        });
        self.lock_surfaces = surfaces;
        let old_keyboard = self.keyboard_focus;
        let old_pointer = self.pointer_focus;
        let old_pointer_rect = old_pointer.and_then(|surface| self.surface_rect(surface));
        let new_pointer = self.pointer_hit();
        self.pointer_focus = new_pointer;
        let mut delta = InputDelta::default();
        self.update_keyboard_focus(&mut delta);
        let _ = old_keyboard;
        if old_pointer != new_pointer {
            delta.pointer_leave = old_pointer;
            delta.pointer_enter = new_pointer;
        } else if let Some(focus) = new_pointer {
            if old_pointer_rect != self.surface_rect(focus) {
                delta.pointer_motion = true;
            }
        }
        delta
    }

    /// Activate/deactivate fail-closed lock input routing. Activation clears
    /// ordinary keyboard/pointer focus immediately (leave events) and suppresses
    /// layer/toplevel routing; deactivation deterministically restores the
    /// previously focused toplevel if it is still mapped.
    pub fn set_lock_active(&mut self, active: bool) -> InputDelta {
        if self.lock_active == active {
            return InputDelta::default();
        }
        if active {
            self.pre_lock_toplevel_focus = self.toplevel_keyboard_focus;
            self.lock_active = true;
            self.grab_focus = None;
            self.keyboard_grab = None;
            self.focus_grab_whitelist = None;
            self.pointer_interaction = None;
            self.pointer_grab = None;
        } else {
            self.lock_active = false;
            self.lock_surfaces.clear();
            if let Some(saved) = self
                .pre_lock_toplevel_focus
                .filter(|surface| self.toplevels.contains_key(surface))
            {
                self.toplevel_keyboard_focus = Some(saved);
            } else if self
                .toplevel_keyboard_focus
                .is_some_and(|surface| !self.toplevels.contains_key(&surface))
                || self.toplevel_keyboard_focus.is_none()
            {
                self.toplevel_keyboard_focus = self.focus_order.last().copied();
            }
            self.pre_lock_toplevel_focus = None;
        }
        let old_pointer = self.pointer_focus;
        let new_pointer = self.pointer_hit();
        self.pointer_focus = new_pointer;
        let mut delta = InputDelta::default();
        self.update_keyboard_focus(&mut delta);
        if old_pointer != new_pointer {
            delta.pointer_leave = old_pointer;
            delta.pointer_enter = new_pointer;
        }
        delta
    }

    fn layer_rect(&self, surface: SurfaceKey) -> Option<InputRect> {
        self.layer_surfaces
            .iter()
            .find(|layer| layer.surface == surface)
            .map(|layer| layer.rect)
            .or_else(|| {
                self.layer_popups
                    .iter()
                    .find(|popup| popup.surface == surface)
                    .map(|popup| popup.rect)
            })
    }

    fn surface_rect(&self, surface: SurfaceKey) -> Option<InputRect> {
        if let Some(grab) = self.grab_focus.as_ref() {
            if grab.surface == surface {
                return Some(grab.rect);
            }
        }
        self.hierarchy_surfaces
            .iter()
            .find(|entry| entry.surface == surface)
            .map(|entry| entry.rect)
            .or_else(|| self.toplevels.get(&surface).map(|entry| entry.rect))
            .or_else(|| self.layer_rect(surface))
            .or_else(|| {
                self.lock_surfaces
                    .iter()
                    .find(|lock| lock.surface == surface)
                    .map(|lock| lock.rect)
            })
    }

    /// Allocate the next nonzero, monotonically increasing authority serial.
    pub fn next_serial(&mut self) -> u32 {
        let serial = self.next_serial;
        self.next_serial = self.next_serial.wrapping_add(1);
        if self.next_serial == 0 {
            self.next_serial = 1;
        }
        serial
    }

    /// Next serial that will be allocated (for read-only status reporting).
    pub fn next_serial_preview(&self) -> u32 {
        self.next_serial
    }

    /// Allocate a non-reused opaque token for one live `wl_seat` object; the
    /// serial registry binds grants to this token (protocol handles stay out
    /// of this pure module).
    pub fn allocate_seat_token(&mut self) -> u32 {
        let token = self.next_seat_token;
        self.next_seat_token = self.next_seat_token.wrapping_add(1).max(1);
        token
    }

    /// Record a delivered serial with provenance (bounded single-use ring).
    /// This direct path never pairs key press/release serials; callers that
    /// deliver keyboard key events use `grant_key_serial` so a paired release
    /// can share its action's single-use popup-grab authorization.
    pub fn grant_serial(
        &mut self,
        serial: u32,
        surface: SurfaceKey,
        seat: u32,
        provenance: SerialProvenance,
    ) {
        self.push_serial_grant(serial, surface, seat, provenance, None);
    }

    /// Record a delivered keyboard key serial and pair a matching release with
    /// its genuine press action on the same surface/seat/keycode. The pair
    /// shares one popup-grab authorization; unpaired releases remain
    /// clipboard-only.
    pub fn grant_key_serial(
        &mut self,
        serial: u32,
        surface: SurfaceKey,
        seat: u32,
        keycode: u32,
        pressed: bool,
    ) {
        let provenance = if pressed {
            SerialProvenance::KeyboardKeyPress
        } else {
            SerialProvenance::KeyboardKeyRelease
        };
        if !self.push_serial_grant(serial, surface, seat, provenance, None) {
            return;
        }
        if pressed {
            self.key_actions.retain(|action| {
                !(action.surface == surface && action.seat == seat && action.keycode == keycode)
            });
            self.key_actions.push_back(KeyActionRecord {
                surface,
                seat,
                keycode,
                press_serial: serial,
            });
            while self.key_actions.len() > MAX_KEY_ACTIONS {
                self.key_actions.pop_front();
            }
            return;
        }
        let Some(index) = self
            .key_actions
            .iter()
            .position(|action| action.seat == seat && action.keycode == keycode)
        else {
            return;
        };
        let Some(action) = self.key_actions.remove(index) else {
            return;
        };
        if action.surface != surface {
            return;
        }
        let press_ready = self.serial_grants.iter().any(|grant| {
            grant.serial == action.press_serial
                && grant.provenance == SerialProvenance::KeyboardKeyPress
                && grant.selection_uses == 0
        });
        if !press_ready {
            return;
        }
        if let Some(press) = self
            .serial_grants
            .iter_mut()
            .find(|grant| grant.serial == action.press_serial)
        {
            press.pair_serial = Some(serial);
        }
        if let Some(release) = self
            .serial_grants
            .iter_mut()
            .find(|grant| grant.serial == serial)
        {
            release.pair_serial = Some(action.press_serial);
        }
    }

    fn push_serial_grant(
        &mut self,
        serial: u32,
        surface: SurfaceKey,
        seat: u32,
        provenance: SerialProvenance,
        pair_serial: Option<u32>,
    ) -> bool {
        if serial == 0 || self.serial_grants.iter().any(|g| g.serial == serial) {
            return false;
        }
        self.serial_grants.push_back(SerialGrant {
            serial,
            surface,
            seat,
            provenance,
            selection_uses: 0,
            pair_serial,
        });
        while self.serial_grants.len() > MAX_SERIAL_GRANTS {
            if let Some(old) = self.serial_grants.pop_front() {
                self.forget_serial_references(old.serial);
            }
        }
        true
    }

    /// Drop pending key-action records for an expired/consumed serial and
    /// unlink any opposite member of an action pair that referenced it.
    fn forget_serial_references(&mut self, serial: u32) {
        self.key_actions
            .retain(|action| action.press_serial != serial);
        for grant in self.serial_grants.iter_mut() {
            if grant.pair_serial == Some(serial) {
                grant.pair_serial = None;
            }
        }
    }

    fn reconcile_serial_references(&mut self) {
        {
            let grants = &self.serial_grants;
            self.key_actions.retain(|action| {
                grants
                    .iter()
                    .any(|grant| grant.serial == action.press_serial)
            });
        }
        for index in 0..self.serial_grants.len() {
            if let Some(pair) = self.serial_grants[index].pair_serial {
                if !self.serial_grants.iter().any(|grant| grant.serial == pair) {
                    self.serial_grants[index].pair_serial = None;
                }
            }
        }
    }

    /// Invalidate every outstanding grant and pending key action (lock
    /// transitions/fence).
    pub fn clear_serial_grants(&mut self) {
        self.serial_grants.clear();
        self.key_actions.clear();
    }

    pub fn clear_serial_grants_for_connection(&mut self, connection: ConnectionId) {
        self.serial_grants
            .retain(|grant| grant.surface.connection != connection);
        self.key_actions
            .retain(|action| action.surface.connection != connection);
        self.reconcile_serial_references();
    }

    pub fn clear_serial_grants_for_seat(&mut self, seat: u32) {
        self.serial_grants.retain(|grant| grant.seat != seat);
        self.key_actions.retain(|action| action.seat != seat);
        self.reconcile_serial_references();
    }

    /// Invalidate keyboard focus-enter clipboard grants on every keyboard
    /// focus change/loss. User-action grants are unaffected.
    pub fn clear_focus_enter_clipboard_grants(&mut self) {
        self.serial_grants
            .retain(|grant| grant.provenance != SerialProvenance::FocusEnterClipboard);
        self.reconcile_serial_references();
    }

    /// Validate and consume one single-use target-bound grant. `allowed`
    /// checks surface relation (for example same root tree as a popup parent).
    /// A paired release of a genuine key action is eligible; consuming either
    /// member invalidates the pair. Rejected requests never consume another
    /// connection's grant.
    pub fn authorize_serial<F: FnOnce(SurfaceKey) -> bool>(
        &mut self,
        serial: u32,
        connection: ConnectionId,
        seat: u32,
        allowed: F,
    ) -> Result<SerialGrant, SerialAuthError> {
        let Some(index) = self
            .serial_grants
            .iter()
            .position(|grant| grant.serial == serial)
        else {
            return Err(SerialAuthError::Unknown);
        };
        let grant = self.serial_grants[index];
        let paired = grant.pair_serial.and_then(|pair| {
            self.serial_grants
                .iter()
                .find(|other| other.serial == pair)
                .copied()
        });
        let paired_release = grant.provenance == SerialProvenance::KeyboardKeyRelease
            && paired.is_some_and(|other| other.selection_uses == 0);
        if !grant.provenance.is_user_action() && !paired_release {
            return Err(SerialAuthError::NotUserAction);
        }
        if grant.selection_uses != 0
            || (grant.provenance.is_user_action()
                && paired.is_some_and(|other| other.selection_uses != 0))
        {
            return Err(SerialAuthError::Unknown);
        }
        if grant.surface.connection != connection {
            return Err(SerialAuthError::WrongConnection);
        }
        if grant.seat != seat {
            return Err(SerialAuthError::WrongSeat);
        }
        if !allowed(grant.surface) {
            return Err(SerialAuthError::TargetNotAuthorized);
        }
        self.serial_grants.remove(index);
        if let Some(pair) = grant.pair_serial {
            if let Some(pos) = self.serial_grants.iter().position(|g| g.serial == pair) {
                self.serial_grants.remove(pos);
            }
        }
        self.forget_serial_references(grant.serial);
        if let Some(pair) = grant.pair_serial {
            self.forget_serial_references(pair);
        }
        Ok(grant)
    }

    /// Clipboard/primary selection authorization: accepts a genuine
    /// user-action serial or a `FocusEnterClipboard` serial, the latter only
    /// for the currently keyboard-focused surface, requesting connection and
    /// bound seat token. Popup grabs never use this path.
    pub fn authorize_clipboard_serial<F: FnOnce(SurfaceKey) -> bool>(
        &mut self,
        serial: u32,
        connection: ConnectionId,
        seat: u32,
        focused: SurfaceKey,
        allowed: F,
    ) -> Result<SerialGrant, SerialAuthError> {
        let Some(index) = self
            .serial_grants
            .iter()
            .position(|grant| grant.serial == serial)
        else {
            return Err(SerialAuthError::Unknown);
        };
        let grant = self.serial_grants[index];
        if grant.surface.connection != connection {
            return Err(SerialAuthError::WrongConnection);
        }
        if grant.seat != seat {
            return Err(SerialAuthError::WrongSeat);
        }
        if !grant.provenance.is_clipboard_action()
            && (grant.provenance != SerialProvenance::FocusEnterClipboard
                || self.keyboard_focus != Some(focused)
                || grant.surface != focused)
        {
            return Err(SerialAuthError::NotUserAction);
        }
        if !allowed(grant.surface) {
            return Err(SerialAuthError::TargetNotAuthorized);
        }
        if grant.provenance == SerialProvenance::FocusEnterClipboard {
            self.serial_grants.remove(index);
            self.forget_serial_references(grant.serial);
            return Ok(grant);
        }
        let mut grant = grant;
        grant.selection_uses = grant.selection_uses.saturating_add(1);
        if grant.selection_uses >= MAX_SELECTION_SERIAL_USES {
            self.serial_grants.remove(index);
            self.forget_serial_references(grant.serial);
        } else {
            self.serial_grants[index] = grant;
        }
        Ok(grant)
    }

    pub fn keyboard_focus(&self) -> Option<SurfaceKey> {
        self.keyboard_focus
    }

    pub fn pointer_focus(&self) -> Option<SurfaceKey> {
        self.pointer_focus
    }

    pub fn pointer_position(&self) -> (i32, i32) {
        (self.pointer_x, self.pointer_y)
    }

    pub fn modifiers(&self) -> Modifiers {
        self.modifiers
    }

    pub fn keys_down(&self) -> &BTreeSet<u32> {
        &self.keys_down
    }

    pub fn buttons_down(&self) -> &BTreeSet<u32> {
        &self.buttons_down
    }

    pub fn pointer_interaction(&self) -> Option<PointerInteraction> {
        self.pointer_interaction
    }

    pub fn pointer_interaction_mut(&mut self) -> Option<&mut PointerInteraction> {
        self.pointer_interaction.as_mut()
    }

    pub fn set_pointer_interaction(&mut self, interaction: PointerInteraction) {
        self.pointer_interaction = Some(interaction);
    }

    pub fn end_pointer_interaction(&mut self) -> Option<PointerInteraction> {
        self.pointer_interaction.take()
    }

    pub fn cancel_pointer_interaction_for(&mut self, surface: SurfaceKey) -> bool {
        if self
            .pointer_interaction
            .is_some_and(|interaction| interaction.surface == surface)
        {
            self.pointer_interaction = None;
            true
        } else {
            false
        }
    }

    pub fn mark_consumed_pointer_button(&mut self, button: u32) -> bool {
        if self.consumed_pointer_buttons.contains(&button)
            || self.consumed_pointer_buttons.len() >= MAX_POINTER_BUTTONS
        {
            return false;
        }
        self.consumed_pointer_buttons.insert(button);
        true
    }

    pub fn take_consumed_pointer_button(&mut self, button: u32) -> bool {
        self.consumed_pointer_buttons.remove(&button)
    }

    pub fn toplevel_surfaces(&self) -> Vec<SurfaceKey> {
        self.toplevels.keys().copied().collect()
    }

    pub fn toplevel_rect(&self, surface: SurfaceKey) -> Option<InputRect> {
        self.toplevels.get(&surface).map(|entry| entry.rect)
    }

    /// Surface-local pointer coordinates for a focused surface.
    pub fn pointer_local(&self, surface: SurfaceKey) -> Option<(i32, i32)> {
        let rect = self
            .grab_focus
            .as_ref()
            .filter(|entry| entry.surface == surface)
            .map(|entry| entry.rect)
            .or_else(|| {
                self.hierarchy_surfaces
                    .iter()
                    .find(|entry| entry.surface == surface)
                    .map(|entry| entry.rect)
            })
            .or_else(|| self.toplevels.get(&surface).map(|entry| entry.rect))
            .or_else(|| self.layer_rect(surface))
            .or_else(|| {
                self.lock_surfaces
                    .iter()
                    .find(|lock| lock.surface == surface)
                    .map(|lock| lock.rect)
            })?;
        Some(rect.to_surface_local(self.pointer_x, self.pointer_y))
    }

    /// True when a mapped whitelisted surface exists in the current input
    /// state (layer surface, layer popup, hierarchy surface or toplevel).
    fn focus_surface_mapped(&self, surface: SurfaceKey) -> bool {
        self.layer_surfaces
            .iter()
            .any(|layer| layer.surface == surface)
            || self
                .layer_popups
                .iter()
                .any(|popup| popup.surface == surface)
            || self
                .hierarchy_surfaces
                .iter()
                .any(|entry| entry.surface == surface)
            || self.toplevels.contains_key(&surface)
    }

    /// Deterministic stacking rank used when a newly active focus grab has no
    /// whitelisted keyboard focus yet. Higher layer bands win; popups rank just
    /// above their parent layer surface; hierarchy/toplevels sit between the
    /// bottom and top layer bands. Ties keep committed whitelist order (the
    /// caller iterates in order and only replaces on a strictly greater rank).
    fn focus_grab_surface_rank(&self, surface: SurfaceKey) -> (u8, u64, u8, u64) {
        if let Some(popup) = self
            .layer_popups
            .iter()
            .find(|popup| popup.surface == surface)
        {
            return (
                11 + popup.layer.as_u32() as u8 * 2,
                popup.parent_order,
                1,
                popup.order,
            );
        }
        if let Some(layer) = self
            .layer_surfaces
            .iter()
            .find(|layer| layer.surface == surface)
        {
            return (10 + layer.layer.as_u32() as u8 * 2, layer.order, 0, 0);
        }
        if let Some(index) = self
            .hierarchy_surfaces
            .iter()
            .position(|entry| entry.surface == surface)
        {
            return (13, index as u64, 0, 0);
        }
        if let Some(index) = self.toplevel_order.iter().position(|key| *key == surface) {
            return (13, index as u64, 0, 0);
        }
        (0, 0, 0, 0)
    }

    /// Focus-grab keyboard target: existing keyboard focus if still whitelisted
    /// and mapped, else the highest-stacking mapped whitelisted surface (ties by
    /// committed whitelist order, so a Quickshell popup added first/above its
    /// anchor bar wins). Returns `None` while all whitelisted surfaces are
    /// unmapped, so keys never leak outside the whitelist.
    fn focus_grab_keyboard_target(&self) -> Option<SurfaceKey> {
        let whitelist = self.focus_grab_whitelist.as_ref()?;
        if let Some(current) = self.keyboard_focus {
            if whitelist.contains(&current) && self.focus_surface_mapped(current) {
                return Some(current);
            }
        }
        let mut best: Option<((u8, u64, u8, u64), SurfaceKey)> = None;
        for surface in whitelist {
            if !self.focus_surface_mapped(*surface) {
                continue;
            }
            let rank = self.focus_grab_surface_rank(*surface);
            if best.is_none_or(|(best_rank, _)| rank > best_rank) {
                best = Some((rank, *surface));
            }
        }
        best.map(|(_, surface)| surface)
    }

    /// Effective keyboard focus: lock surfaces win; an active Hyprland focus
    /// grab restricts focus to its mapped whitelist; otherwise top/overlay
    /// exclusive layer surfaces win (topmost first), then an authority-focused
    /// `on_demand` layer surface, then the regular toplevel focus.
    fn effective_keyboard_focus(&self) -> Option<SurfaceKey> {
        self.effective_keyboard_focus_with(self.toplevel_keyboard_focus)
    }

    fn effective_keyboard_focus_with(
        &self,
        toplevel_focus: Option<SurfaceKey>,
    ) -> Option<SurfaceKey> {
        self.effective_keyboard_focus_with_lock(toplevel_focus, self.lock_active)
    }

    fn effective_keyboard_focus_with_lock(
        &self,
        toplevel_focus: Option<SurfaceKey>,
        lock_active: bool,
    ) -> Option<SurfaceKey> {
        if lock_active {
            return self.lock_surfaces.first().map(|lock| lock.surface);
        }
        if self.focus_grab_whitelist.is_some() {
            return self.focus_grab_keyboard_target();
        }
        if let Some(grab) = self.keyboard_grab {
            return Some(grab);
        }
        for layer in self.layer_surfaces.iter().rev() {
            if matches!(layer.layer, LayerKind::Top | LayerKind::Overlay)
                && layer.keyboard == KeyboardInteractivity::Exclusive
            {
                return Some(layer.surface);
            }
        }
        if let Some(focus) = self.layer_focus {
            if self.layer_surfaces.iter().any(|layer| {
                layer.surface == focus && layer.keyboard == KeyboardInteractivity::OnDemand
            }) {
                return Some(focus);
            }
        }
        toplevel_focus
    }

    /// Ordinary window that owns effective keyboard input for a given WM
    /// focused window under the current input ownership (lock, focus grab,
    /// grabbing popup and layer precedence yield `None` unless they resolve to
    /// that same window).
    pub fn focused_window_for(&self, window: Option<SurfaceKey>) -> Option<SurfaceKey> {
        self.effective_keyboard_focus_with(window)
            .filter(|focus| Some(*focus) == window)
    }

    /// Post-unlock ordinary focus preview used while building the restored
    /// UnlockScene: layer/popup/grab precedence applies but lock routing is
    /// ignored (the lock input state is released in the same transition).
    pub fn focused_window_unlocked_for(&self, window: Option<SurfaceKey>) -> Option<SurfaceKey> {
        self.effective_keyboard_focus_with_lock(window, false)
            .filter(|focus| Some(*focus) == window)
    }

    /// True when the effective keyboard focus is a layer-shell surface, a
    /// grabbing layer-surface popup or an active focus-grab whitelist target
    /// (so authority WM shortcuts must not consume the surface's keys).
    pub fn keyboard_focus_is_layer(&self) -> bool {
        if self.focus_grab_whitelist.is_some() {
            return true;
        }
        self.keyboard_focus.is_some_and(|focus| {
            self.layer_surfaces.iter().any(|l| l.surface == focus)
                || self.layer_popups.iter().any(|p| p.surface == focus)
        })
    }

    /// Replace the active Hyprland focus-grab committed whitelist. `Some` (even
    /// empty) marks a focus grab active; the session clears active grabs while
    /// locked so lock routing always wins. Recomputes keyboard focus and returns
    /// the leave/enter delta.
    pub fn sync_focus_grab_whitelist(&mut self, whitelist: Option<Vec<SurfaceKey>>) -> InputDelta {
        let mut next = if self.lock_active { None } else { whitelist };
        if let Some(list) = next.as_mut() {
            let mut deduped = Vec::with_capacity(list.len().min(MAX_LAYERS));
            for surface in list.iter().copied() {
                if deduped.len() >= MAX_LAYERS {
                    break;
                }
                if !deduped.contains(&surface) {
                    deduped.push(surface);
                }
            }
            *list = deduped;
        }
        self.focus_grab_whitelist = next;
        let mut delta = InputDelta::default();
        self.update_keyboard_focus(&mut delta);
        delta
    }

    /// True while an active focus-grab whitelist is installed.
    pub fn focus_grab_active(&self) -> bool {
        self.focus_grab_whitelist.is_some()
    }

    /// True when `surface` is in the active focus-grab committed whitelist.
    pub fn focus_grab_whitelist_contains(&self, surface: SurfaceKey) -> bool {
        self.focus_grab_whitelist
            .as_ref()
            .is_some_and(|whitelist| whitelist.contains(&surface))
    }

    fn update_keyboard_focus(&mut self, delta: &mut InputDelta) {
        let old = self.keyboard_focus;
        let new = self.effective_keyboard_focus();
        self.keyboard_focus = new;
        if old != new {
            delta.keyboard_leave = old;
            delta.keyboard_enter = new;
        }
    }

    /// True when output-space `(x, y)` is inside `rect` and, if committed,
    /// inside its surface-local input region. `None` is the default
    /// whole-surface region; `Some(empty)` and overflowed regions exclude
    /// every point.
    fn region_hit(rect: InputRect, region: &Option<SurfaceInputRegion>, x: i32, y: i32) -> bool {
        if !rect.contains(x, y) {
            return false;
        }
        match region {
            None => true,
            Some(region) => {
                if region.is_empty() {
                    return false;
                }
                let (local_x, local_y) = rect.to_surface_local(x, y);
                region.contains_local(local_x, local_y)
            }
        }
    }

    /// Topmost mapped layer surface or layer popup containing output-space
    /// `(x, y)` within the given layer categories and whose effective input
    /// region includes the point. A popup ranks immediately above its parent
    /// layer surface and below later surfaces in that layer.
    fn hit_test_layers(&self, x: i32, y: i32, top: bool) -> Option<SurfaceKey> {
        let mut best: Option<(LayerHitRank, SurfaceKey)> = None;
        for layer in &self.layer_surfaces {
            let eligible = if top {
                matches!(layer.layer, LayerKind::Top | LayerKind::Overlay)
            } else {
                matches!(layer.layer, LayerKind::Background | LayerKind::Bottom)
            };
            if eligible && Self::region_hit(layer.rect, &layer.input_region, x, y) {
                let rank = (
                    layer.layer.as_u32(),
                    layer.order,
                    0,
                    0,
                    layer.surface.connection.0,
                    layer.surface.surface,
                );
                if best.is_none_or(|(best_rank, _)| rank > best_rank) {
                    best = Some((rank, layer.surface));
                }
            }
        }
        for popup in &self.layer_popups {
            let eligible = if top {
                matches!(popup.layer, LayerKind::Top | LayerKind::Overlay)
            } else {
                matches!(popup.layer, LayerKind::Background | LayerKind::Bottom)
            };
            if eligible && Self::region_hit(popup.rect, &popup.input_region, x, y) {
                let rank = (
                    popup.layer.as_u32(),
                    popup.parent_order,
                    1,
                    popup.order,
                    popup.surface.connection.0,
                    popup.surface.surface,
                );
                if best.is_none_or(|(best_rank, _)| rank > best_rank) {
                    best = Some((rank, popup.surface));
                }
            }
        }
        best.map(|(_, surface)| surface)
    }

    /// Pointer focus target including bounded implicit grab.
    fn pointer_hit(&self) -> Option<SurfaceKey> {
        if !self.lock_active {
            if let Some(grab) = self.pointer_grab {
                if self.focus_surface_mapped(grab)
                    || self.lock_surfaces.iter().any(|lock| lock.surface == grab)
                {
                    return Some(grab);
                }
            }
        }
        self.hit_test(self.pointer_x, self.pointer_y)
    }

    /// Topmost mapped interactive surface containing output-space `(x, y)`.
    /// Stacking order: overlay > top > regular toplevels > bottom > background;
    /// within a layer, authority insertion order (last is on top).
    fn hit_test(&self, x: i32, y: i32) -> Option<SurfaceKey> {
        if x < 0 || y < 0 || x >= self.output_width as i32 || y >= self.output_height as i32 {
            return None;
        }
        if self.lock_active {
            return self
                .lock_surfaces
                .iter()
                .rev()
                .find_map(|lock| lock.rect.contains(x, y).then_some(lock.surface));
        }
        if let Some(grab) = self.grab_focus.as_ref() {
            return Some(grab.surface);
        }
        if let Some(surface) = self.hit_test_layers(x, y, true) {
            return Some(surface);
        }
        if !self.hierarchy_surfaces.is_empty() {
            return self
                .hierarchy_surfaces
                .iter()
                .rev()
                .find_map(|entry| {
                    Self::region_hit(entry.rect, &entry.input_region, x, y).then_some(entry.surface)
                })
                .or_else(|| self.hit_test_layers(x, y, false));
        }
        if let Some(surface) = self.toplevel_order.iter().rev().find_map(|surface| {
            self.toplevels
                .get(surface)
                .is_some_and(|entry| Self::region_hit(entry.rect, &entry.input_region, x, y))
                .then_some(*surface)
        }) {
            return Some(surface);
        }
        self.hit_test_layers(x, y, false)
    }

    /// Read-only hit test at an output-space point using the current
    /// lock/grab/layer/hierarchy/toplevel state. Used by authorized target-bound
    /// input to reject occluded or redirecting targets before any state change.
    pub fn hit_test_at(&self, x: i32, y: i32) -> Option<SurfaceKey> {
        self.hit_test(x, y)
    }

    fn pointer_delta(
        &self,
        old_focus: Option<SurfaceKey>,
        new_focus: Option<SurfaceKey>,
        pointer_moved: bool,
    ) -> InputDelta {
        let mut delta = InputDelta::default();
        if old_focus != new_focus {
            delta.pointer_leave = old_focus;
            delta.pointer_enter = new_focus;
        } else if pointer_moved && old_focus.is_some() {
            delta.pointer_motion = true;
        }
        delta
    }

    /// Replace the explicit hierarchy pointer hit regions, active popup-grab
    /// pointer target and topmost grabbing popup for keyboard focus. Recomputes
    /// pointer and keyboard focus and emits leave/enter/motion deltas.
    pub fn sync_hierarchy_surfaces(
        &mut self,
        regions: Vec<HierarchyInputSurface>,
        grab: Option<HierarchyInputSurface>,
        keyboard_grab: Option<SurfaceKey>,
    ) -> InputDelta {
        let old_keyboard = self.keyboard_focus;
        let old_pointer = self.pointer_focus;
        let old_rect = old_pointer.and_then(|surface| self.surface_rect(surface));
        self.hierarchy_surfaces = regions
            .into_iter()
            .filter(|entry| entry.rect.width != 0 && entry.rect.height != 0)
            .collect();
        self.grab_focus = grab;
        self.keyboard_grab = if self.lock_active {
            None
        } else {
            keyboard_grab
        };
        let new_pointer = self.pointer_hit();
        self.pointer_focus = new_pointer;
        let mut delta = InputDelta::default();
        self.update_keyboard_focus(&mut delta);
        let _ = old_keyboard;
        if old_pointer != new_pointer {
            delta.pointer_leave = old_pointer;
            delta.pointer_enter = new_pointer;
        } else if let Some(focus) = new_pointer {
            if old_rect != self.surface_rect(focus) {
                delta.pointer_motion = true;
            }
        }
        delta
    }

    /// Record or update a mapped xdg_toplevel. A newly mapped toplevel becomes
    /// keyboard focus; an existing toplevel's geometry update does not steal
    /// focus. Pointer focus is recomputed from the current pointer position.
    pub fn map_toplevel(
        &mut self,
        surface: SurfaceKey,
        rect: InputRect,
        input_region: Option<SurfaceInputRegion>,
    ) -> Result<InputDelta, InputError> {
        if rect.width == 0 || rect.height == 0 {
            return Ok(InputDelta::default());
        }
        let old_pointer = self.pointer_focus;
        let existing = self.toplevels.contains_key(&surface);
        if !existing && self.toplevels.len() >= MAX_LAYERS {
            return Err(InputError::ToplevelLimit);
        }
        self.toplevels.insert(
            surface,
            HierarchyInputSurface {
                surface,
                rect,
                input_region,
            },
        );
        if !existing {
            self.toplevel_order = self.toplevels.keys().copied().collect();
            self.focus_order.push(surface);
        }
        let mut delta = InputDelta::default();
        if !existing {
            if !self.lock_active {
                self.toplevel_keyboard_focus = Some(surface);
            }
            self.update_keyboard_focus(&mut delta);
        }
        let new_pointer = self.pointer_hit();
        self.pointer_focus = new_pointer;
        let pointer = self.pointer_delta(old_pointer, new_pointer, false);
        delta.pointer_leave = pointer.pointer_leave;
        delta.pointer_enter = pointer.pointer_enter;
        Ok(delta)
    }

    /// Remove one or more mapped toplevels (surface destroyed/unmapped, role
    /// destroyed or client disconnected). Focus falls back to the most recent
    /// remaining mapped toplevel.
    pub fn remove_toplevels(
        &mut self,
        surfaces: impl IntoIterator<Item = SurfaceKey>,
    ) -> InputDelta {
        let old_keyboard = self.keyboard_focus;
        let old_pointer = self.pointer_focus;
        let mut changed = false;
        for surface in surfaces {
            if self.toplevels.remove(&surface).is_some() {
                changed = true;
            }
            self.toplevel_order.retain(|s| *s != surface);
            self.focus_order.retain(|s| *s != surface);
        }
        if !changed {
            return InputDelta::default();
        }
        if self
            .toplevel_keyboard_focus
            .is_some_and(|focused| !self.focus_order.contains(&focused))
        {
            if self.lock_active {
                self.toplevel_keyboard_focus = None;
            } else {
                self.toplevel_keyboard_focus = self.focus_order.last().copied();
            }
        }
        let new_pointer = self.pointer_hit();
        self.pointer_focus = new_pointer;
        let mut delta = InputDelta::default();
        self.update_keyboard_focus(&mut delta);
        let _ = old_keyboard;
        let pointer = self.pointer_delta(old_pointer, new_pointer, false);
        delta.pointer_leave = pointer.pointer_leave;
        delta.pointer_enter = pointer.pointer_enter;
        delta
    }

    pub fn remove_toplevel(&mut self, surface: SurfaceKey) -> InputDelta {
        self.remove_toplevels([surface])
    }

    /// Replace the interactive toplevel set and keyboard focus from the
    /// authority's WM state in one deterministic transition. Only windows in
    /// `visible` (the current workspace) participate in pointer hit-testing and
    /// can be keyboard focus; hidden workspace windows are removed from the
    /// interactive set and receive leave events. `keyboard_focus` is used only
    /// when it is present in `visible`, otherwise focus is `None`.
    /// Side-effect-free prediction of whether `sync_wm_toplevels` would report
    /// any keyboard/pointer change for `visible`/`keyboard_focus`. Used by the
    /// control-plane validate dry-run to predict the exact state-generation
    /// bump from input-routing updates without mutating input state.
    pub fn wm_sync_would_change(
        &self,
        visible: &[HierarchyInputSurface],
        keyboard_focus: Option<SurfaceKey>,
    ) -> bool {
        if self.lock_active {
            return false;
        }
        let mut new_toplevels: BTreeMap<SurfaceKey, &HierarchyInputSurface> = BTreeMap::new();
        for entry in visible {
            if entry.rect.width == 0 || entry.rect.height == 0 {
                continue;
            }
            new_toplevels.insert(entry.surface, entry);
        }
        let new_toplevel_focus =
            keyboard_focus.filter(|surface| new_toplevels.contains_key(surface));
        let layer_exclusive = self.layer_surfaces.iter().rev().find_map(|layer| {
            (matches!(layer.layer, LayerKind::Top | LayerKind::Overlay)
                && layer.keyboard == KeyboardInteractivity::Exclusive)
                .then_some(layer.surface)
        });
        let new_keyboard = if let Some(surface) = layer_exclusive {
            Some(surface)
        } else if let Some(focus) = self.layer_focus {
            if self.layer_surfaces.iter().any(|layer| {
                layer.surface == focus && layer.keyboard == KeyboardInteractivity::OnDemand
            }) {
                Some(focus)
            } else {
                new_toplevel_focus
            }
        } else {
            new_toplevel_focus
        };
        if new_keyboard != self.keyboard_focus {
            return true;
        }
        let (x, y) = (self.pointer_x, self.pointer_y);
        let new_pointer =
            if x < 0 || y < 0 || x >= self.output_width as i32 || y >= self.output_height as i32 {
                None
            } else if let Some(surface) = self.hit_test_layers(x, y, true) {
                Some(surface)
            } else if let Some(surface) = visible.iter().rev().find_map(|entry| {
                (entry.rect.width != 0
                    && entry.rect.height != 0
                    && new_toplevels
                        .get(&entry.surface)
                        .is_some_and(|e| Self::region_hit(e.rect, &e.input_region, x, y)))
                .then_some(entry.surface)
            }) {
                Some(surface)
            } else {
                self.hit_test_layers(x, y, false)
            };
        if new_pointer != self.pointer_focus {
            return true;
        }
        if let Some(focus) = new_pointer {
            let new_rect = new_toplevels
                .get(&focus)
                .map(|entry| entry.rect)
                .or_else(|| self.layer_rect(focus));
            let old_rect = self
                .toplevels
                .get(&focus)
                .map(|entry| entry.rect)
                .or_else(|| self.layer_rect(focus));
            if old_rect != new_rect {
                return true;
            }
        }
        false
    }

    pub fn sync_wm_toplevels(
        &mut self,
        visible: &[HierarchyInputSurface],
        keyboard_focus: Option<SurfaceKey>,
    ) -> InputDelta {
        let old_keyboard = self.keyboard_focus;
        let old_pointer = self.pointer_focus;
        let old_pointer_rect = old_pointer.and_then(|surface| {
            self.toplevels
                .get(&surface)
                .map(|entry| entry.rect)
                .or_else(|| self.layer_rect(surface))
        });
        self.toplevels.clear();
        self.toplevel_order.clear();
        self.focus_order.clear();
        for entry in visible {
            if entry.rect.width == 0 || entry.rect.height == 0 {
                continue;
            }
            self.toplevels.insert(entry.surface, entry.clone());
            self.toplevel_order.push(entry.surface);
            self.focus_order.push(entry.surface);
        }
        let new_focus = keyboard_focus.filter(|surface| self.toplevels.contains_key(surface));
        if self.lock_active {
            if self
                .toplevel_keyboard_focus
                .is_some_and(|surface| !self.toplevels.contains_key(&surface))
            {
                self.toplevel_keyboard_focus = self.focus_order.last().copied();
            }
        } else {
            self.toplevel_keyboard_focus = new_focus;
        }
        let new_pointer = self.pointer_hit();
        self.pointer_focus = new_pointer;
        let mut delta = InputDelta::default();
        self.update_keyboard_focus(&mut delta);
        let _ = old_keyboard;
        if old_pointer != new_pointer {
            delta.pointer_leave = old_pointer;
            delta.pointer_enter = new_pointer;
        } else if let Some(focus) = new_pointer {
            let new_rect = self
                .toplevels
                .get(&focus)
                .map(|entry| entry.rect)
                .or_else(|| self.layer_rect(focus));
            if old_pointer_rect != new_rect {
                delta.pointer_motion = true;
            }
        }
        delta
    }

    /// Replace a mapped toplevel's committed input region and recompute pointer
    /// focus. `None` means the whole surface; an unmapped surface or unchanged
    /// region is a no-op.
    pub fn set_toplevel_input_region(
        &mut self,
        surface: SurfaceKey,
        input_region: Option<SurfaceInputRegion>,
    ) -> InputDelta {
        let Some(entry) = self.toplevels.get_mut(&surface) else {
            return InputDelta::default();
        };
        if entry.input_region == input_region {
            return InputDelta::default();
        }
        entry.input_region = input_region;
        let old_pointer = self.pointer_focus;
        let new_pointer = self.pointer_hit();
        self.pointer_focus = new_pointer;
        self.pointer_delta(old_pointer, new_pointer, false)
    }

    /// Replace the mapped layer-surface and layer-popup input sets (geometry,
    /// layer and keyboard interactivity) in one deterministic transition.
    /// Surfaces/popups outside the current mapping are removed; pointer
    /// hit-testing and keyboard focus are recomputed with the layer override
    /// rules.
    pub fn sync_layer_surfaces(
        &mut self,
        mut layers: Vec<LayerInputSurface>,
        mut popups: Vec<LayerPopupInputSurface>,
    ) -> InputDelta {
        layers.retain(|layer| layer.rect.width != 0 && layer.rect.height != 0);
        layers.sort_by_key(|layer| {
            (
                layer.layer.as_u32(),
                layer.order,
                layer.surface.connection,
                layer.surface.surface,
            )
        });
        popups.retain(|popup| popup.rect.width != 0 && popup.rect.height != 0);
        popups.sort_by_key(|popup| {
            (
                popup.layer.as_u32(),
                popup.parent_order,
                popup.order,
                popup.surface.connection,
                popup.surface.surface,
            )
        });
        let old_keyboard = self.keyboard_focus;
        let old_pointer = self.pointer_focus;
        let old_pointer_rect = old_pointer.and_then(|surface| {
            self.toplevels
                .get(&surface)
                .map(|entry| entry.rect)
                .or_else(|| self.layer_rect(surface))
        });
        self.layer_surfaces = layers;
        self.layer_popups = popups;
        if let Some(focus) = self.layer_focus {
            if !self.layer_surfaces.iter().any(|layer| {
                layer.surface == focus && layer.keyboard == KeyboardInteractivity::OnDemand
            }) {
                self.layer_focus = None;
            }
        }
        let new_pointer = self.pointer_hit();
        self.pointer_focus = new_pointer;
        let mut delta = InputDelta::default();
        self.update_keyboard_focus(&mut delta);
        let _ = old_keyboard;
        if old_pointer != new_pointer {
            delta.pointer_leave = old_pointer;
            delta.pointer_enter = new_pointer;
        } else if let Some(focus) = new_pointer {
            let new_rect = self
                .toplevels
                .get(&focus)
                .map(|entry| entry.rect)
                .or_else(|| self.layer_rect(focus));
            if old_pointer_rect != new_rect {
                delta.pointer_motion = true;
            }
        }
        delta
    }

    /// Apply authority click-to-focus semantics for the current pointer
    /// target: an `on_demand` layer surface takes keyboard focus; clicking a
    /// regular toplevel (or outside any surface) clears any on-demand layer
    /// focus so regular focus restoration applies.
    pub fn click_focus(&mut self) -> InputDelta {
        if self.lock_active {
            return InputDelta::default();
        }
        let Some(target) = self.pointer_focus else {
            self.layer_focus = None;
            let mut delta = InputDelta::default();
            self.update_keyboard_focus(&mut delta);
            return delta;
        };
        let layer = self
            .layer_surfaces
            .iter()
            .find(|layer| layer.surface == target);
        if let Some(layer) = layer {
            if layer.keyboard == KeyboardInteractivity::OnDemand {
                self.layer_focus = Some(target);
            }
        } else if let Some(popup) = self
            .layer_popups
            .iter()
            .find(|popup| popup.surface == target)
        {
            if self.layer_surfaces.iter().any(|layer| {
                layer.surface == popup.parent && layer.keyboard == KeyboardInteractivity::OnDemand
            }) {
                self.layer_focus = Some(popup.parent);
            }
        } else if self.toplevels.contains_key(&target) {
            self.layer_focus = None;
        }
        let mut delta = InputDelta::default();
        self.update_keyboard_focus(&mut delta);
        delta
    }

    /// Move the synthetic pointer in output space and recompute pointer focus.
    pub fn move_pointer(&mut self, x: i32, y: i32) -> Result<InputDelta, InputError> {
        if !(-MAX_POINTER_COORD..=MAX_POINTER_COORD).contains(&x)
            || !(-MAX_POINTER_COORD..=MAX_POINTER_COORD).contains(&y)
        {
            return Err(InputError::PointerOutOfRange);
        }
        let old_pointer = self.pointer_focus;
        let moved = (self.pointer_x, self.pointer_y) != (x, y);
        self.pointer_x = x;
        self.pointer_y = y;
        let new_pointer = self.pointer_hit();
        self.pointer_focus = new_pointer;
        Ok(self.pointer_delta(old_pointer, new_pointer, moved))
    }

    pub fn set_modifiers(&mut self, modifiers: Modifiers) {
        self.modifiers = modifiers;
    }

    /// Record a physically pressed key. The physical set is updated even when
    /// no client has keyboard focus; `NoFocus` reports that no protocol event
    /// may be delivered for the change.
    pub fn press_key(&mut self, keycode: u32) -> Result<InputResult, InputError> {
        if keycode > MAX_KEYCODE {
            return Err(InputError::KeycodeOutOfRange);
        }
        if self.keys_down.contains(&keycode) {
            return Ok(InputResult::Duplicate);
        }
        if self.keys_down.len() >= MAX_KEYS_DOWN {
            return Ok(InputResult::Limit);
        }
        self.keys_down.insert(keycode);
        Ok(self.focused_keyboard_result())
    }

    /// Release a physically held key even when no client has keyboard focus,
    /// so a later focused client cannot inherit phantom held state.
    pub fn release_key(&mut self, keycode: u32) -> Result<InputResult, InputError> {
        if keycode > MAX_KEYCODE {
            return Err(InputError::KeycodeOutOfRange);
        }
        if !self.keys_down.remove(&keycode) {
            return Ok(InputResult::Ignored);
        }
        Ok(self.focused_keyboard_result())
    }

    /// Record a physically pressed pointer button independent of pointer focus.
    pub fn press_button(&mut self, button: u32) -> Result<InputResult, InputError> {
        if button > MAX_BUTTON_CODE {
            return Err(InputError::ButtonOutOfRange);
        }
        if self.buttons_down.contains(&button) {
            return Ok(InputResult::Duplicate);
        }
        if self.buttons_down.len() >= MAX_POINTER_BUTTONS {
            return Ok(InputResult::Limit);
        }
        if self.buttons_down.is_empty() {
            self.pointer_grab = self.pointer_focus;
        }
        self.buttons_down.insert(button);
        Ok(self.focused_pointer_result())
    }

    /// Release a physically held pointer button even when no client has
    /// pointer focus, so a later focused client starts with clear button state.
    pub fn release_button(&mut self, button: u32) -> Result<InputResult, InputError> {
        if button > MAX_BUTTON_CODE {
            return Err(InputError::ButtonOutOfRange);
        }
        if !self.buttons_down.remove(&button) {
            return Ok(InputResult::Ignored);
        }
        if self.buttons_down.is_empty() {
            self.pointer_grab = None;
        }
        Ok(self.focused_pointer_result())
    }

    fn focused_keyboard_result(&self) -> InputResult {
        if self.keyboard_focus.is_some() {
            InputResult::Applied
        } else {
            InputResult::NoFocus
        }
    }

    fn focused_pointer_result(&self) -> InputResult {
        if self.pointer_focus.is_some() {
            InputResult::Applied
        } else {
            InputResult::NoFocus
        }
    }

    /// Validate a synthetic axis value; the caller sends the `wl_pointer.axis`
    /// event only when there is pointer focus.
    pub fn validate_axis(axis: u32, value: f64) -> Result<(), InputError> {
        if axis != AXIS_VERTICAL && axis != AXIS_HORIZONTAL {
            return Err(InputError::AxisOutOfRange);
        }
        if !value.is_finite() || value.abs() > MAX_AXIS_VALUE {
            return Err(InputError::AxisOutOfRange);
        }
        Ok(())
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

    fn rect(w: u32, h: u32) -> InputRect {
        InputRect::new(0, 0, w, h)
    }

    fn hsurf(surface: SurfaceKey, rect: InputRect) -> HierarchyInputSurface {
        HierarchyInputSurface {
            surface,
            rect,
            input_region: None,
        }
    }

    #[test]
    fn focused_window_for_derives_actual_ordinary_recipient() {
        let mut input = InputState::new();
        let window = skey(1, 1);
        let layer = skey(2, 1);
        let lock = skey(3, 1);
        input.map_toplevel(window, rect(320, 240), None).unwrap();
        assert_eq!(input.focused_window_for(Some(window)), Some(window));
        assert_eq!(input.focused_window_for(None), None);

        // Exclusive top layer owns keyboard focus: zero ordinary windows.
        let layer_surface = LayerInputSurface {
            surface: layer,
            rect: rect(320, 240),
            input_region: None,
            layer: LayerKind::Top,
            keyboard: KeyboardInteractivity::Exclusive,
            order: 0,
        };
        input.sync_layer_surfaces(vec![layer_surface], Vec::new());
        assert_eq!(input.keyboard_focus(), Some(layer));
        assert_eq!(input.focused_window_for(Some(window)), None);
        input.sync_layer_surfaces(Vec::new(), Vec::new());
        assert_eq!(input.focused_window_for(Some(window)), Some(window));

        // Lock surface routing: lock owns focus; unlock restores the window.
        input.sync_lock_surfaces(vec![LockInputSurface {
            surface: lock,
            rect: rect(320, 240),
            output: 0,
            order: 0,
        }]);
        input.set_lock_active(true);
        assert_eq!(input.keyboard_focus(), Some(lock));
        assert_eq!(input.focused_window_for(Some(window)), None);
        input.set_lock_active(false);
        assert_eq!(input.focused_window_for(Some(window)), Some(window));

        // A grabbing popup owns keyboard input: parent window is not the
        // ordinary recipient.
        let popup = skey(4, 1);
        input.sync_hierarchy_surfaces(
            vec![hsurf(window, rect(320, 240)), hsurf(popup, rect(20, 20))],
            None,
            Some(popup),
        );
        assert_eq!(input.keyboard_focus(), Some(popup));
        assert_eq!(input.focused_window_for(Some(window)), None);
    }

    #[test]
    fn keyboard_focus_follows_mapping_order_and_falls_back() {
        let mut input = InputState::new();
        let a = skey(1, 1);
        let b = skey(2, 1);
        assert_eq!(input.keyboard_focus(), None);
        let delta = input.map_toplevel(a, rect(160, 120), None).unwrap();
        assert_eq!(delta.keyboard_leave, None);
        assert_eq!(delta.keyboard_enter, Some(a));
        assert_eq!(input.keyboard_focus(), Some(a));

        // Re-committing the already-mapped surface does not steal focus.
        let delta = input.map_toplevel(a, rect(200, 140), None).unwrap();
        assert!(!delta.keyboard_changed());
        assert_eq!(input.keyboard_focus(), Some(a));

        // A newly mapped toplevel takes focus (leave old before enter new).
        let delta = input.map_toplevel(b, rect(160, 120), None).unwrap();
        assert_eq!(delta.keyboard_leave, Some(a));
        assert_eq!(delta.keyboard_enter, Some(b));
        assert_eq!(input.keyboard_focus(), Some(b));

        // Removing the focused toplevel falls back to the most recent live one.
        let delta = input.remove_toplevel(b);
        assert_eq!(delta.keyboard_leave, Some(b));
        assert_eq!(delta.keyboard_enter, Some(a));
        assert_eq!(input.keyboard_focus(), Some(a));

        let delta = input.remove_toplevel(a);
        assert_eq!(delta.keyboard_leave, Some(a));
        assert_eq!(delta.keyboard_enter, None);
        assert_eq!(input.keyboard_focus(), None);

        // Removing unknown/duplicate surfaces is a no-op.
        assert_eq!(input.remove_toplevel(a), InputDelta::default());
    }

    #[test]
    fn pointer_hit_test_is_topmost_bounded_and_geometry_aware() {
        let mut input = InputState::new();
        assert_eq!(input.pointer_focus(), None);
        assert_eq!(input.pointer_position(), (-1, -1));
        let a = skey(1, 1);
        let b = skey(2, 1);
        input
            .map_toplevel(a, InputRect::new(0, 0, 160, 120), None)
            .unwrap();
        // Pointer starts outside the output, so mapping alone does not focus.
        assert_eq!(input.pointer_focus(), None);
        let delta = input.move_pointer(10, 20).unwrap();
        assert_eq!(delta.pointer_leave, None);
        assert_eq!(delta.pointer_enter, Some(a));
        assert!(!delta.pointer_motion);
        assert_eq!(input.pointer_local(a), Some((10, 20)));

        // Motion inside the same surface is reported without enter/leave.
        let delta = input.move_pointer(30, 40).unwrap();
        assert_eq!(delta.pointer_leave, None);
        assert_eq!(delta.pointer_enter, None);
        assert!(delta.pointer_motion);
        assert_eq!(input.pointer_local(a), Some((30, 40)));

        // A higher SurfaceKey (composited on top) wins overlapping hit-testing.
        let delta = input
            .map_toplevel(b, InputRect::new(0, 0, 160, 120), None)
            .unwrap();
        assert_eq!(delta.pointer_leave, Some(a));
        assert_eq!(delta.pointer_enter, Some(b));

        // Removing the topmost reveals the lower mapped toplevel.
        let delta = input.remove_toplevel(b);
        assert_eq!(delta.pointer_leave, Some(b));
        assert_eq!(delta.pointer_enter, Some(a));

        // Outside output bounds clears pointer focus; geometry updates resize it.
        let delta = input.move_pointer(OUTPUT_WIDTH as i32, 10).unwrap();
        assert_eq!(delta.pointer_leave, Some(a));
        assert_eq!(delta.pointer_enter, None);
        input.move_pointer(10, 10).unwrap();
        let delta = input
            .map_toplevel(a, InputRect::new(0, 0, 4, 4), None)
            .unwrap();
        assert_eq!(delta.pointer_leave, Some(a));
        assert_eq!(delta.pointer_enter, None);
    }

    #[test]
    fn keys_buttons_modifiers_are_bounded_and_separate_physical_from_focus() {
        let mut input = InputState::new();
        // No focus: physical transitions still update held state and report
        // NoFocus because no protocol event may be delivered.
        assert_eq!(input.press_key(30), Ok(InputResult::NoFocus));
        assert!(input.keys_down().contains(&30));
        assert_eq!(input.press_key(30), Ok(InputResult::Duplicate));
        assert_eq!(input.release_key(30), Ok(InputResult::NoFocus));
        assert!(input.keys_down().is_empty());
        assert_eq!(input.release_key(30), Ok(InputResult::Ignored));
        assert_eq!(input.press_button(272), Ok(InputResult::NoFocus));
        assert!(input.buttons_down().contains(&272));
        assert_eq!(input.release_button(272), Ok(InputResult::NoFocus));
        assert!(input.buttons_down().is_empty());
        assert_eq!(input.release_button(272), Ok(InputResult::Ignored));

        let a = skey(1, 1);
        input.map_toplevel(a, rect(160, 120), None).unwrap();
        // Keyboard focus exists, pointer focus still requires motion.
        assert_eq!(input.press_button(272), Ok(InputResult::NoFocus));
        assert!(input.buttons_down().contains(&272));
        assert_eq!(input.release_button(272), Ok(InputResult::NoFocus));
        assert_eq!(input.press_key(30), Ok(InputResult::Applied));
        assert_eq!(input.press_key(30), Ok(InputResult::Duplicate));
        assert_eq!(input.release_key(30), Ok(InputResult::Applied));
        assert_eq!(input.release_key(30), Ok(InputResult::Ignored));
        assert_eq!(
            input.press_key(MAX_KEYCODE + 1),
            Err(InputError::KeycodeOutOfRange)
        );

        for key in 0..MAX_KEYS_DOWN as u32 {
            let _ = input.release_key(key);
            assert_eq!(input.press_key(key), Ok(InputResult::Applied));
        }
        assert_eq!(input.keys_down().len(), MAX_KEYS_DOWN);
        assert_eq!(
            input.press_key(MAX_KEYS_DOWN as u32 + 1),
            Ok(InputResult::Limit)
        );
        for key in 0..MAX_KEYS_DOWN as u32 {
            assert_eq!(input.release_key(key), Ok(InputResult::Applied));
        }

        input.move_pointer(10, 10).unwrap();
        assert_eq!(input.press_button(272), Ok(InputResult::Applied));
        assert_eq!(input.press_button(272), Ok(InputResult::Duplicate));
        assert_eq!(input.release_button(272), Ok(InputResult::Applied));
        assert_eq!(input.release_button(272), Ok(InputResult::Ignored));
        for button in 0..MAX_POINTER_BUTTONS as u32 {
            let _ = input.release_button(button);
            assert_eq!(input.press_button(button), Ok(InputResult::Applied));
        }
        assert_eq!(input.buttons_down().len(), MAX_POINTER_BUTTONS);
        assert_eq!(
            input.press_button(MAX_POINTER_BUTTONS as u32 + 1),
            Ok(InputResult::Limit)
        );
        for button in 0..MAX_POINTER_BUTTONS as u32 {
            assert_eq!(input.release_button(button), Ok(InputResult::Applied));
        }
        assert_eq!(
            input.press_button(MAX_BUTTON_CODE + 1),
            Err(InputError::ButtonOutOfRange)
        );

        input.set_modifiers(Modifiers {
            depressed: 1,
            latched: 0,
            locked: 0,
            group: 0,
        });
        assert_eq!(input.modifiers().depressed, 1);
        assert_eq!(
            input.move_pointer(MAX_POINTER_COORD + 1, 0),
            Err(InputError::PointerOutOfRange)
        );
        assert_eq!(
            InputState::validate_axis(2, 1.0),
            Err(InputError::AxisOutOfRange)
        );
        assert_eq!(
            InputState::validate_axis(0, f64::NAN),
            Err(InputError::AxisOutOfRange)
        );
        assert_eq!(InputState::validate_axis(1, -2.5), Ok(()));
    }

    #[test]
    fn held_state_is_physical_across_focus_loss_and_clears_on_release() {
        let mut input = InputState::new();
        let a = skey(1, 1);
        let b = skey(2, 1);
        input.map_toplevel(a, rect(160, 120), None).unwrap();
        input.move_pointer(10, 10).unwrap();
        assert_eq!(input.press_key(30), Ok(InputResult::Applied));
        assert_eq!(input.press_button(272), Ok(InputResult::Applied));

        // Focus moves to B while the key is still physically held: the held
        // set stays seat-wide physical state, not per-client phantom state.
        let delta = input.map_toplevel(b, rect(160, 120), None).unwrap();
        assert_eq!(delta.keyboard_leave, Some(a));
        assert_eq!(delta.keyboard_enter, Some(b));
        assert_eq!(input.keys_down().iter().copied().collect::<Vec<_>>(), [30]);
        assert_eq!(
            input.buttons_down().iter().copied().collect::<Vec<_>>(),
            [272]
        );

        // Remove both toplevels: no focus remains, but releases still clear
        // physical state instead of being dropped behind the focus check.
        let delta = input.remove_toplevel(b);
        assert_eq!(delta.keyboard_leave, Some(b));
        assert_eq!(delta.keyboard_enter, Some(a));
        let delta = input.remove_toplevel(a);
        assert_eq!(delta.keyboard_leave, Some(a));
        assert_eq!(delta.keyboard_enter, None);
        assert_eq!(input.keyboard_focus(), None);
        assert_eq!(delta.pointer_leave, Some(a));
        assert_eq!(input.pointer_focus(), None);
        assert_eq!(input.release_key(30), Ok(InputResult::NoFocus));
        assert_eq!(input.release_button(272), Ok(InputResult::NoFocus));
        assert!(input.keys_down().is_empty());
        assert!(input.buttons_down().is_empty());

        // A later focused client starts with empty physical held state.
        let c = skey(3, 1);
        let delta = input.map_toplevel(c, rect(160, 120), None).unwrap();
        assert_eq!(delta.keyboard_enter, Some(c));
        assert_eq!(delta.pointer_enter, Some(c));
        assert!(input.keys_down().is_empty());
        assert!(input.buttons_down().is_empty());
    }

    #[test]
    fn pointer_local_includes_surface_origin_and_clip_shift() {
        let mut input = InputState::new();
        let a = skey(1, 1);
        let mapped = InputRect::from_rect_and_origin(0, 0, 80, 60, 10, 8);
        input.map_toplevel(a, mapped, None).unwrap();
        input.move_pointer(5, 5).unwrap();
        assert_eq!(input.pointer_local(a), Some((15, 13)));
        let clipped = mapped.clip(4, 2, 40, 30).unwrap();
        input.map_toplevel(a, clipped, None).unwrap();
        assert_eq!(input.pointer_local(a), Some((15, 13)));
    }

    #[test]
    fn surface_input_region_orders_add_subtract_bounds_and_skips_invalid() {
        let empty = SurfaceInputRegion::empty();
        assert!(empty.is_empty());
        assert!(!empty.contains_local(0, 0));

        let region = SurfaceInputRegion::from_rects([
            InputRegionRect::add(0, 0, 100, 50).unwrap(),
            InputRegionRect::subtract(10, 10, 20, 20).unwrap(),
        ]);
        assert_eq!(region.rects().len(), 2);
        assert!(region.contains_local(0, 0));
        assert!(region.contains_local(99, 49));
        assert!(!region.contains_local(100, 49));
        assert!(!region.contains_local(99, 50));
        assert!(region.contains_local(5, 15));
        assert!(!region.contains_local(15, 15));
        assert!(!region.contains_local(29, 29));
        assert!(region.contains_local(30, 15));

        // Order is significant: a later Add re-includes a subtracted area.
        let readded = SurfaceInputRegion::from_rects([
            InputRegionRect::add(0, 0, 40, 40).unwrap(),
            InputRegionRect::subtract(10, 10, 20, 20).unwrap(),
            InputRegionRect::add(12, 12, 4, 4).unwrap(),
        ]);
        assert!(!readded.contains_local(11, 11));
        assert!(readded.contains_local(13, 13));
        assert!(!readded.contains_local(16, 16));

        // Non-positive dimensions are skipped both at construction and when
        // building from externally constructed rectangles.
        assert!(InputRegionRect::add(0, 0, 0, 10).is_none());
        assert!(InputRegionRect::subtract(0, 0, 10, -1).is_none());
        let skipped = SurfaceInputRegion::from_rects([
            InputRegionRect {
                op: InputRegionOp::Add,
                x: 0,
                y: 0,
                width: 0,
                height: 10,
            },
            InputRegionRect::add(1, 1, 2, 2).unwrap(),
        ]);
        assert_eq!(skipped.rects().len(), 1);
        assert!(skipped.contains_local(1, 1));

        // Exactly the documented bound stays exact.
        let exact_rects: Vec<InputRegionRect> = (0..MAX_INPUT_REGION_RECTS)
            .map(|i| InputRegionRect::add(i as i32, 0, 1, 1).unwrap())
            .collect();
        let exact = SurfaceInputRegion::from_rects(exact_rects.clone());
        assert!(!exact.is_overflow());
        assert_eq!(exact.rects().len(), MAX_INPUT_REGION_RECTS);
        assert!(exact.contains_local((MAX_INPUT_REGION_RECTS - 1) as i32, 0));
        assert!(!exact.contains_local(MAX_INPUT_REGION_RECTS as i32, 0));

        // One more positive rectangle fails closed rather than truncating.
        let overflow = SurfaceInputRegion::from_rects(
            exact_rects
                .into_iter()
                .chain(std::iter::once(InputRegionRect::add(0, 0, 1, 1).unwrap())),
        );
        assert!(overflow.is_overflow());
        assert!(overflow.is_empty());
        assert!(overflow.rects().is_empty());
        assert!(!overflow.contains_local(0, 0));
        assert!(!overflow.contains_local((MAX_INPUT_REGION_RECTS - 1) as i32, 0));
    }

    #[test]
    fn surface_input_region_overflow_is_fail_closed_for_subtract_and_nonpositive_ops() {
        // A subtract as the 65th positive op must not be dropped into a
        // truncated over-inclusive region.
        let mut rects = vec![InputRegionRect::add(0, 0, 100, 100).unwrap()];
        for i in 0..(MAX_INPUT_REGION_RECTS - 1) {
            rects.push(InputRegionRect::add(1000 + i as i32, 0, 1, 1).unwrap());
        }
        let truncated = SurfaceInputRegion::from_rects(rects.clone());
        assert!(!truncated.is_overflow());
        assert!(truncated.contains_local(5, 5));
        rects.push(InputRegionRect::subtract(0, 0, 100, 100).unwrap());
        let overflow = SurfaceInputRegion::from_rects(rects);
        assert!(overflow.is_overflow());
        assert!(overflow.is_empty());
        assert!(overflow.rects().is_empty());
        assert!(!overflow.contains_local(5, 5));
        assert!(!overflow.contains_local(50, 50));

        // Subtracts within the bound remain exact and ordered.
        let exact = SurfaceInputRegion::from_rects([
            InputRegionRect::add(0, 0, 100, 100).unwrap(),
            InputRegionRect::subtract(10, 10, 20, 20).unwrap(),
            InputRegionRect::subtract(40, 40, 20, 20).unwrap(),
        ]);
        assert!(!exact.is_overflow());
        assert!(!exact.contains_local(15, 15));
        assert!(!exact.contains_local(45, 45));
        assert!(exact.contains_local(5, 5));
        assert!(exact.contains_local(30, 30));

        // Non-positive operations beyond the cap are skipped, never overflow.
        let mut capped: Vec<InputRegionRect> = (0..MAX_INPUT_REGION_RECTS)
            .map(|i| InputRegionRect::add(i as i32, 0, 1, 1).unwrap())
            .collect();
        for i in 0..200 {
            capped.push(InputRegionRect {
                op: if i % 2 == 0 {
                    InputRegionOp::Add
                } else {
                    InputRegionOp::Subtract
                },
                x: 0,
                y: 0,
                width: 0,
                height: if i % 3 == 0 { -1 } else { 10 },
            });
        }
        let bounded = SurfaceInputRegion::from_rects(capped);
        assert!(!bounded.is_overflow());
        assert_eq!(bounded.rects().len(), MAX_INPUT_REGION_RECTS);
        assert!(bounded.contains_local(0, 0));
        assert!(bounded.contains_local((MAX_INPUT_REGION_RECTS - 1) as i32, 0));
        assert!(!bounded.contains_local(MAX_INPUT_REGION_RECTS as i32, 0));

        // Overflow regions reject every point, including the explicit form.
        let explicit = SurfaceInputRegion::overflow();
        assert!(explicit.is_overflow());
        assert!(explicit.is_empty());
        assert!(explicit.rects().is_empty());
        for (x, y) in [(0, 0), (5, 5), (-100, -100), (1000, 1000)] {
            assert!(!explicit.contains_local(x, y));
        }
    }

    #[test]
    fn layer_and_popup_input_regions_filter_hit_testing_and_update_focus() {
        let mut input = InputState::new();
        let toplevel = skey(1, 1);
        let overlay = skey(1, 2);
        let popup = skey(1, 3);
        input
            .map_toplevel(toplevel, InputRect::new(0, 0, 320, 240), None)
            .unwrap();
        let layer = |surface, rect, input_region| LayerInputSurface {
            surface,
            rect,
            input_region,
            layer: LayerKind::Overlay,
            keyboard: KeyboardInteractivity::None,
            order: 1,
        };

        // Some(empty) is fully click-through: the lower toplevel wins.
        let delta = input.sync_layer_surfaces(
            vec![layer(
                overlay,
                InputRect::new(0, 0, 320, 240),
                Some(SurfaceInputRegion::empty()),
            )],
            Vec::new(),
        );
        assert_eq!(delta.pointer_enter, None);
        let delta = input.move_pointer(15, 15).unwrap();
        assert_eq!(delta.pointer_enter, Some(toplevel));
        assert_eq!(input.pointer_focus(), Some(toplevel));

        // A committed add region limits the overlay hit area: points inside
        // hit the overlay, points outside fall through to the toplevel.
        input.move_pointer(5, 5).unwrap();
        let region = SurfaceInputRegion::from_rects([
            InputRegionRect::add(0, 0, 50, 50).unwrap(),
            InputRegionRect::subtract(10, 10, 10, 10).unwrap(),
        ]);
        let delta = input.sync_layer_surfaces(
            vec![layer(overlay, InputRect::new(0, 0, 320, 240), Some(region))],
            Vec::new(),
        );
        assert_eq!(delta.pointer_leave, Some(toplevel));
        assert_eq!(delta.pointer_enter, Some(overlay));
        assert_eq!(input.pointer_focus(), Some(overlay));
        let delta = input.move_pointer(15, 15).unwrap();
        assert_eq!(delta.pointer_leave, Some(overlay));
        assert_eq!(delta.pointer_enter, Some(toplevel));
        let delta = input.move_pointer(5, 5).unwrap();
        assert_eq!(delta.pointer_enter, Some(overlay));
        let delta = input.move_pointer(100, 100).unwrap();
        assert_eq!(delta.pointer_leave, Some(overlay));
        assert_eq!(delta.pointer_enter, Some(toplevel));

        // Region coordinates are surface-local relative to the mapping origin.
        let mapped = InputRect::from_rect_and_origin(20, 30, 40, 20, 10, 8);
        let local_region =
            SurfaceInputRegion::from_rects([InputRegionRect::add(12, 10, 4, 4).unwrap()]);
        input.sync_layer_surfaces(vec![layer(overlay, mapped, Some(local_region))], Vec::new());
        input.move_pointer(25, 35).unwrap(); // local (15, 13)
        assert_eq!(input.pointer_focus(), Some(overlay));
        input.move_pointer(20, 30).unwrap(); // local (10, 8), outside
        assert_eq!(input.pointer_focus(), Some(toplevel));

        // Layer popup input regions are enforced independently of the parent.
        let full_parent =
            SurfaceInputRegion::from_rects([InputRegionRect::add(0, 0, 320, 240).unwrap()]);
        let popup_region =
            SurfaceInputRegion::from_rects([InputRegionRect::add(10, 10, 20, 20).unwrap()]);
        input.sync_layer_surfaces(
            vec![layer(
                overlay,
                InputRect::new(0, 0, 320, 240),
                Some(full_parent),
            )],
            vec![LayerPopupInputSurface {
                surface: popup,
                parent: overlay,
                rect: InputRect::new(100, 100, 50, 50),
                input_region: Some(popup_region),
                layer: LayerKind::Overlay,
                parent_order: 1,
                order: 2,
            }],
        );
        input.move_pointer(110, 110).unwrap(); // popup local (10, 10)
        assert_eq!(input.pointer_focus(), Some(popup));
        input.move_pointer(150, 150).unwrap(); // parent wins outside popup region
        assert_eq!(input.pointer_focus(), Some(overlay));
    }

    #[test]
    fn toplevel_and_hierarchy_input_regions_track_origins_and_commit_updates() {
        let mut input = InputState::new();
        let lower = skey(1, 1);
        let upper = skey(2, 1);
        let origin = InputRect::from_rect_and_origin(10, 20, 80, 60, 5, 4);
        input.map_toplevel(lower, rect(320, 240), None).unwrap();
        input
            .map_toplevel(upper, origin, Some(SurfaceInputRegion::empty()))
            .unwrap();
        // Empty region is click-through to the lower toplevel.
        let delta = input.move_pointer(12, 22).unwrap();
        assert_eq!(delta.pointer_enter, Some(lower));
        // Origin-adjusted add/subtract region: local (7,6) maps to output (12,22).
        let region = SurfaceInputRegion::from_rects([
            InputRegionRect::add(5, 4, 30, 20).unwrap(),
            InputRegionRect::subtract(9, 8, 4, 4).unwrap(),
        ]);
        let delta = input.set_toplevel_input_region(upper, Some(region.clone()));
        assert_eq!(delta.pointer_leave, Some(lower));
        assert_eq!(delta.pointer_enter, Some(upper));
        let delta = input.move_pointer(15, 24).unwrap(); // local (10,8) in hole
        assert_eq!(delta.pointer_leave, Some(upper));
        assert_eq!(delta.pointer_enter, Some(lower));
        let delta = input.move_pointer(12, 22).unwrap();
        assert_eq!(delta.pointer_leave, Some(lower));
        assert_eq!(delta.pointer_enter, Some(upper));
        // Unchanged and cleared regions preserve focus; outside origin falls through.
        assert_eq!(
            input.set_toplevel_input_region(upper, Some(region)),
            InputDelta::default()
        );
        assert_eq!(
            input.set_toplevel_input_region(upper, None),
            InputDelta::default()
        );
        input.move_pointer(95, 85).unwrap();
        assert_eq!(input.pointer_focus(), Some(lower));

        // Hierarchy records honor clip-adjusted local coordinates per surface.
        let clipped = InputRect::from_rect_and_origin(40, 20, 20, 20, 5, 4);
        let child_region =
            SurfaceInputRegion::from_rects([InputRegionRect::add(6, 5, 4, 4).unwrap()]);
        input.sync_hierarchy_surfaces(
            vec![
                HierarchyInputSurface {
                    surface: lower,
                    rect: rect(320, 240),
                    input_region: None,
                },
                HierarchyInputSurface {
                    surface: upper,
                    rect: clipped,
                    input_region: Some(child_region),
                },
            ],
            None,
            None,
        );
        input.move_pointer(41, 21).unwrap(); // clipped local (6,5)
        assert_eq!(input.pointer_focus(), Some(upper));
        input.move_pointer(45, 25).unwrap(); // clipped local (10,9), outside
        assert_eq!(input.pointer_focus(), Some(lower));
        assert_eq!(input.pointer_local(upper), Some((10, 9)));
    }

    #[test]
    fn wm_sync_tracks_only_visible_tiles_and_moves_focus_atomically() {
        let mut input = InputState::new();
        let a = skey(1, 1);
        let b = skey(1, 2);
        let c = skey(1, 3);
        let left = InputRect::new(0, 0, 160, 240);
        let right = InputRect::new(160, 0, 160, 240);
        let full = rect(320, 240);

        let delta = input.sync_wm_toplevels(&[hsurf(a, left), hsurf(b, right)], Some(b));
        assert_eq!(delta.keyboard_enter, Some(b));
        assert_eq!(input.keyboard_focus(), Some(b));
        assert_eq!(input.toplevel_surfaces(), vec![a, b]);
        assert_eq!(input.toplevel_rect(b), Some(right));

        // Pointer hit-testing uses tile rects, with surface-local coordinates.
        let delta = input.move_pointer(200, 10).unwrap();
        assert_eq!(delta.pointer_enter, Some(b));
        assert_eq!(input.pointer_focus(), Some(b));
        assert_eq!(input.pointer_local(b), Some((40, 10)));
        let delta = input.move_pointer(20, 10).unwrap();
        assert_eq!(delta.pointer_leave, Some(b));
        assert_eq!(delta.pointer_enter, Some(a));
        assert_eq!(input.pointer_local(a), Some((20, 10)));

        // Focus cycle to a and hide b (workspace switch): keyboard and pointer
        // leave b; hidden b is no longer hit-testable or focusable.
        let delta = input.sync_wm_toplevels(&[hsurf(a, full)], Some(a));
        assert_eq!(delta.keyboard_leave, Some(b));
        assert_eq!(delta.keyboard_enter, Some(a));
        assert_eq!(delta.pointer_leave, None);
        assert_eq!(delta.pointer_enter, None);
        assert!(
            delta.pointer_motion,
            "tile geometry change moves pointer local"
        );
        assert_eq!(input.keyboard_focus(), Some(a));
        assert_eq!(input.toplevel_surfaces(), vec![a]);
        let delta = input.sync_wm_toplevels(&[hsurf(a, full)], None);
        assert_eq!(delta.keyboard_leave, Some(a));
        assert_eq!(delta.keyboard_enter, None);
        assert_eq!(input.keyboard_focus(), None);
        assert_eq!(input.pointer_focus(), Some(a));

        // Geometry change for the focused pointer surface emits motion; focus
        // passed for a hidden/unknown surface is rejected to None.
        let delta = input.sync_wm_toplevels(&[hsurf(c, full)], Some(a));
        assert_eq!(delta.keyboard_enter, None);
        assert_eq!(delta.keyboard_leave, None);
        assert_eq!(delta.pointer_leave, Some(a));
        assert_eq!(delta.pointer_enter, Some(c));
        assert_eq!(input.keyboard_focus(), None);
        assert_eq!(input.pointer_focus(), Some(c));
        let moved = InputRect::new(0, 0, 200, 240);
        assert!(input.sync_wm_toplevels(&[], None).pointer_leave == Some(c));
        let delta = input.sync_wm_toplevels(&[hsurf(c, moved)], Some(c));
        assert_eq!(delta.keyboard_enter, Some(c));
        assert_eq!(delta.pointer_enter, Some(c));
        assert!(!delta.pointer_motion);
        let delta = input.sync_wm_toplevels(&[hsurf(c, full)], Some(c));
        assert!(delta.pointer_motion);

        // Physical held-input rules are unchanged by WM sync.
        input.set_modifiers(Modifiers {
            depressed: 8,
            latched: 0,
            locked: 0,
            group: 0,
        });
        assert_eq!(input.press_key(38), Ok(InputResult::Applied));
        assert_eq!(input.release_key(38), Ok(InputResult::Applied));
    }

    #[test]
    fn serial_grants_are_provenance_owner_seat_target_bound_and_single_use() {
        let mut input = InputState::new();
        let a = SurfaceKey {
            connection: ConnectionId(1),
            surface: 10,
        };
        let other = SurfaceKey {
            connection: ConnectionId(1),
            surface: 11,
        };
        let b = SurfaceKey {
            connection: ConnectionId(2),
            surface: 20,
        };
        let seat_a = input.allocate_seat_token();
        let seat_b = input.allocate_seat_token();
        assert_ne!(seat_a, seat_b);
        input.grant_serial(1, a, seat_a, SerialProvenance::PointerButtonPress);
        input.grant_serial(2, a, seat_a, SerialProvenance::KeyboardKeyPress);
        input.grant_serial(3, a, seat_a, SerialProvenance::FocusEnter);
        input.grant_serial(4, a, seat_a, SerialProvenance::Notification);
        input.grant_serial(7, a, seat_a, SerialProvenance::FocusEnterClipboard);
        input.grant_serial(8, a, seat_a, SerialProvenance::KeyboardKeyRelease);
        assert_eq!(
            input.authorize_serial(3, ConnectionId(1), seat_a, |_| true),
            Err(SerialAuthError::NotUserAction)
        );
        // Real toolkits may complete clipboard copy with the key-release serial;
        // a directly granted (unpaired) release remains rejected for popup grabs.
        assert_eq!(
            input.authorize_serial(8, ConnectionId(1), seat_a, |_| true),
            Err(SerialAuthError::NotUserAction)
        );
        assert_eq!(
            input.authorize_clipboard_serial(4, ConnectionId(1), seat_a, a, |_| true),
            Err(SerialAuthError::NotUserAction)
        );
        assert!(input
            .authorize_clipboard_serial(8, ConnectionId(1), seat_a, a, |_| true)
            .is_ok());
        // Clipboard-only provenance stays rejected for popup grabs even after
        // it has authorized a selection.
        assert_eq!(
            input.authorize_serial(8, ConnectionId(1), seat_a, |_| true),
            Err(SerialAuthError::NotUserAction)
        );
        for _ in 1..MAX_SELECTION_SERIAL_USES {
            assert!(input
                .authorize_clipboard_serial(8, ConnectionId(1), seat_a, a, |_| true)
                .is_ok());
        }
        assert_eq!(
            input.authorize_clipboard_serial(8, ConnectionId(1), seat_a, a, |_| true),
            Err(SerialAuthError::Unknown)
        );
        // A genuine user-action serial may authorize a bounded selection burst
        // (Chromium sets primary+clipboard with one serial), but a popup grab
        // can never follow a selection use of that serial.
        input.grant_serial(9, a, seat_a, SerialProvenance::PointerButtonPress);
        assert!(input
            .authorize_clipboard_serial(9, ConnectionId(1), seat_a, a, |_| true)
            .is_ok());
        assert_eq!(
            input.authorize_serial(9, ConnectionId(1), seat_a, |_| true),
            Err(SerialAuthError::Unknown)
        );
        assert_eq!(
            input.authorize_serial(7, ConnectionId(1), seat_a, |_| true),
            Err(SerialAuthError::NotUserAction)
        );
        // Clipboard policy rejects focus-enter when the surface is not the
        // current keyboard focus, then accepts the same serial once focused.
        assert_eq!(
            input.authorize_clipboard_serial(7, ConnectionId(1), seat_a, a, |_| true),
            Err(SerialAuthError::NotUserAction)
        );
        assert_eq!(
            input.authorize_clipboard_serial(7, ConnectionId(1), seat_b, a, |_| true),
            Err(SerialAuthError::WrongSeat)
        );
        input.clear_focus_enter_clipboard_grants();
        assert_eq!(
            input.authorize_serial(3, ConnectionId(1), seat_a, |_| true),
            Err(SerialAuthError::NotUserAction)
        );
        assert_eq!(
            input.authorize_serial(4, ConnectionId(1), seat_a, |_| true),
            Err(SerialAuthError::NotUserAction)
        );
        assert_eq!(
            input.authorize_serial(1, ConnectionId(2), seat_a, |_| true),
            Err(SerialAuthError::WrongConnection)
        );
        assert_eq!(
            input.authorize_serial(1, ConnectionId(1), seat_b, |_| true),
            Err(SerialAuthError::WrongSeat)
        );
        assert_eq!(
            input.authorize_serial(1, ConnectionId(1), seat_a, |s| s == other),
            Err(SerialAuthError::TargetNotAuthorized)
        );
        assert_eq!(
            input.authorize_serial(1, ConnectionId(1), seat_a, |s| s == a),
            Ok(SerialGrant {
                serial: 1,
                surface: a,
                seat: seat_a,
                provenance: SerialProvenance::PointerButtonPress,
                selection_uses: 0,
                pair_serial: None,
            })
        );
        assert_eq!(
            input.authorize_serial(1, ConnectionId(1), seat_a, |_| true),
            Err(SerialAuthError::Unknown)
        );
        assert!(input
            .authorize_serial(2, ConnectionId(1), seat_a, |_| true)
            .is_ok());
        input.grant_serial(5, b, seat_b, SerialProvenance::KeyboardKeyPress);
        input.clear_serial_grants_for_connection(ConnectionId(2));
        assert_eq!(
            input.authorize_serial(5, ConnectionId(2), seat_b, |_| true),
            Err(SerialAuthError::Unknown)
        );
        input.grant_serial(6, a, seat_a, SerialProvenance::PointerButtonPress);
        input.clear_serial_grants();
        assert_eq!(
            input.authorize_serial(6, ConnectionId(1), seat_a, |_| true),
            Err(SerialAuthError::Unknown)
        );
    }

    #[test]
    fn paired_key_actions_share_strict_single_use_popup_authorization() {
        let mut input = InputState::new();
        let a = SurfaceKey {
            connection: ConnectionId(1),
            surface: 10,
        };
        let other = SurfaceKey {
            connection: ConnectionId(1),
            surface: 11,
        };
        let seat = input.allocate_seat_token();
        let key = 30;

        // Press authorization consumes the paired release too.
        input.grant_key_serial(100, a, seat, key, true);
        input.grant_key_serial(101, a, seat, key, false);
        assert!(input
            .authorize_serial(100, ConnectionId(1), seat, |_| true)
            .is_ok());
        assert_eq!(
            input.authorize_serial(101, ConnectionId(1), seat, |_| true),
            Err(SerialAuthError::Unknown)
        );

        // Release authorization consumes the paired press too.
        input.grant_key_serial(102, a, seat, key, true);
        input.grant_key_serial(103, a, seat, key, false);
        assert!(input
            .authorize_serial(103, ConnectionId(1), seat, |_| true)
            .is_ok());
        assert_eq!(
            input.authorize_serial(102, ConnectionId(1), seat, |_| true),
            Err(SerialAuthError::Unknown)
        );

        // Unpaired release remains clipboard-only.
        input.grant_key_serial(104, a, seat, key, false);
        assert_eq!(
            input.authorize_serial(104, ConnectionId(1), seat, |_| true),
            Err(SerialAuthError::NotUserAction)
        );
        assert!(input
            .authorize_clipboard_serial(104, ConnectionId(1), seat, a, |_| true)
            .is_ok());

        // Using the press for a popup grab expires its pending action so the
        // later release is unpaired.
        input.grant_key_serial(105, a, seat, key, true);
        assert!(input
            .authorize_serial(105, ConnectionId(1), seat, |_| true)
            .is_ok());
        input.grant_key_serial(106, a, seat, key, false);
        assert_eq!(
            input.authorize_serial(106, ConnectionId(1), seat, |_| true),
            Err(SerialAuthError::NotUserAction)
        );

        // A release delivered to another surface does not pair with the press.
        input.grant_key_serial(107, a, seat, key, true);
        input.grant_key_serial(108, other, seat, key, false);
        assert_eq!(
            input.authorize_serial(108, ConnectionId(1), seat, |_| true),
            Err(SerialAuthError::NotUserAction)
        );

        // Selection use of a paired member prevents sharing the action with a
        // popup grab.
        input.grant_key_serial(109, a, seat, key, true);
        input.grant_key_serial(110, a, seat, key, false);
        assert!(input
            .authorize_clipboard_serial(110, ConnectionId(1), seat, a, |_| true)
            .is_ok());
        assert_eq!(
            input.authorize_serial(109, ConnectionId(1), seat, |_| true),
            Err(SerialAuthError::Unknown)
        );

        // Clearing connection/seat/all grants clears pending key actions too.
        input.grant_key_serial(111, a, seat, key, true);
        input.clear_serial_grants_for_connection(ConnectionId(1));
        input.grant_key_serial(112, a, seat, key, false);
        assert_eq!(
            input.authorize_serial(112, ConnectionId(1), seat, |_| true),
            Err(SerialAuthError::NotUserAction)
        );
        input.grant_key_serial(113, a, seat, key, true);
        input.clear_serial_grants_for_seat(seat);
        input.grant_key_serial(114, a, seat, key, false);
        assert_eq!(
            input.authorize_serial(114, ConnectionId(1), seat, |_| true),
            Err(SerialAuthError::NotUserAction)
        );
        input.grant_key_serial(115, a, seat, key, true);
        input.clear_serial_grants();
        input.grant_key_serial(116, a, seat, key, false);
        assert_eq!(
            input.authorize_serial(116, ConnectionId(1), seat, |_| true),
            Err(SerialAuthError::NotUserAction)
        );
    }

    #[test]
    fn serials_are_nonzero_and_increasing() {
        let mut input = InputState::new();
        let first = input.next_serial();
        let second = input.next_serial();
        assert_ne!(first, 0);
        assert!(second > first);
        assert_eq!(input.next_serial_preview(), third_serial(second));
    }

    fn third_serial(second: u32) -> u32 {
        second.wrapping_add(1).max(1)
    }
}
