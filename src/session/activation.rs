//! Bounded authority support for `xdg_activation_v1` (v1).
//!
//! Tokens are unguessable capability strings created by clients and consumed
//! once by `activate`. The authority bounds the pending pool to
//! `MAX_ACTIVATION_TOKENS`, expires tokens after 10 s, validates bounded
//! printable `app_id` metadata, refuses activation while locked or grabbed and
//! focuses only a live mapped toplevel owned by this session through the
//! existing `WmCommand::FocusWindow` path. When a serial/seat is attached only
//! single-use input grants can validate it, so activation does not consume
//! user-input grants and relies on token secrecy plus freshness. Activation
//! never spawns processes or runs commands.

use std::time::Duration;

use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::Resource;
use smithay::wayland::xdg_activation::{
    XdgActivationHandler, XdgActivationState, XdgActivationToken, XdgActivationTokenData,
};

use super::{SessionLockPhase, SessionState};
use crate::core::wm::WmCommand;

/// Maximum pending activation tokens accepted per session.
const MAX_ACTIVATION_TOKENS: usize = 32;
/// Maximum age of a pending activation token.
const ACTIVATION_TOKEN_MAX_AGE: Duration = Duration::from_secs(10);
/// Maximum printable `app_id` metadata bytes.
const MAX_ACTIVATION_APP_ID_BYTES: usize = 128;

fn valid_activation_app_id(app_id: Option<&str>) -> bool {
    app_id.is_none_or(|app_id| {
        app_id.len() <= MAX_ACTIVATION_APP_ID_BYTES
            && app_id.bytes().all(|b| b.is_ascii_graphic() || b == b' ')
    })
}

impl SessionState {
    fn activation_locked(&self) -> bool {
        self.input.lock_active()
            || self.core.lock_active()
            || self.lock_phase != SessionLockPhase::Unlocked
    }

    fn prune_activation_tokens(&mut self) {
        self.activation
            .retain_tokens(|_, data| data.timestamp.elapsed() < ACTIVATION_TOKEN_MAX_AGE);
    }
}

impl XdgActivationHandler for SessionState {
    fn activation_state(&mut self) -> &mut XdgActivationState {
        &mut self.activation
    }

    fn token_created(&mut self, _token: XdgActivationToken, data: XdgActivationTokenData) -> bool {
        if self.activation_locked() || !valid_activation_app_id(data.app_id.as_deref()) {
            return false;
        }
        self.prune_activation_tokens();
        self.activation.tokens().count() < MAX_ACTIVATION_TOKENS
    }

    fn request_activation(
        &mut self,
        token: XdgActivationToken,
        token_data: XdgActivationTokenData,
        surface: WlSurface,
    ) {
        self.activation.remove_token(&token);
        self.prune_activation_tokens();
        if token_data.timestamp.elapsed() >= ACTIVATION_TOKEN_MAX_AGE
            || !valid_activation_app_id(token_data.app_id.as_deref())
            || self.activation_locked()
            || !self.config.wm_enabled
            || self.input.focus_grab_active()
            || self.focus_grab.is_active()
            || self.hierarchy.topmost_grabbing_popup().is_some()
            || !surface.is_alive()
        {
            return;
        }
        let Some(key) = self.surface_keys.get(&surface.id()).copied() else {
            return;
        };
        let Some(root) = self.hierarchy.root_of(key) else {
            return;
        };
        if !self.wm.contains(root) {
            return;
        }
        self.wm_handle_command(WmCommand::FocusWindow(root));
    }
}

smithay::delegate_xdg_activation!(SessionState);
