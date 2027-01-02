//! Bounded authority support for `zwlr_output_power_manager_v1` (v1, unstable
//! wlr output-power-management protocol).
//!
//! The manager global is advertised at version 1 alongside the other authority
//! globals. The manager holds no authority state and binds without requiring a
//! live output: `get_output_power` is the creation request that names the
//! `wl_output`. Creation validates that the output is a live `wl_output` bound
//! by the requesting connection (the same `output_valid` check used by
//! screencopy). The protocol defines no protocol error for a dead, foreign or
//! unbound output, so such a creation leaves the new object inert. Bounds: at
//! most 32 live power-control objects session-wide and 8 per connection; an
//! over-limit creation also leaves the new object inert without accumulating
//! state.
//!
//! Every created object receives the current `mode` event immediately on
//! creation (`On` when authority DPMS is enabled, `Off` when blanked). The
//! event uses the protocol enum values
//! exactly (`Off` = 0, `On` = 1).
//!
//! `set_mode` maps `On` to the single authority `SessionState::set_dpms(true)`
//! and `Off` to `set_dpms(false)`. There is no parallel DPMS model: blanking,
//! lock-scene precedence, retained commits while blanked, worker recovery
//! blanking, `omarchy-dpms` control, adapter `hl.dsp.dpms` and `dpms_status`
//! all observe the same `SessionCore::dpms_off` state. Any successful state
//! change broadcasts `mode` to every live power-control object (including the
//! requester), including changes made through the control command. A no-op
//! `set_mode` (already in that state) still sends the truthful current `mode`
//! to the requester without bumping state generation again. Display power
//! requests apply while the session is locked just like `omarchy-dpms`; the
//! lock scene precedence already keeps locked content secure. An unknown wire
//! enum value is ignored without a protocol error (this protocol has no
//! request error code). Inert objects (invalid output or over capacity) ignore
//! `set_mode` but still accept `destroy` silently.
//!
//! `destroy` removes only that power-control object. Manager `destroy` is a
//! valid no-op: existing objects remain valid and continue receiving mode
//! broadcasts, and rebinding works. Client disconnect drops that connection's
//! records. Pikes has one fixed output, so output destruction is not
//! client-triggerable; an invalid output keeps its object inert. Power state
//! is authority-owned, has no worker involvement and survives
//! presentation-worker replacement.

use smithay::reexports::wayland_protocols_wlr::output_power_management::v1::server::zwlr_output_power_manager_v1::{
    self, ZwlrOutputPowerManagerV1,
};
use smithay::reexports::wayland_protocols_wlr::output_power_management::v1::server::zwlr_output_power_v1::{
    self, Mode, ZwlrOutputPowerV1,
};

use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, GlobalDispatch, New, Resource, WEnum,
};

use super::*;

const MAX_OUTPUT_POWER: usize = 32;
const MAX_OUTPUT_POWER_PER_CONNECTION: usize = 8;

#[derive(Default)]
pub(crate) struct OutputPowerState {
    pub(super) records: Vec<OutputPowerRecord>,
}

pub(super) struct OutputPowerRecord {
    resource: ZwlrOutputPowerV1,
    connection: ConnectionId,
}

connection_owned!(OutputPowerRecord);

fn power_mode(off: bool) -> Mode {
    if off {
        Mode::Off
    } else {
        Mode::On
    }
}

fn requested_enable(mode: WEnum<Mode>) -> Option<bool> {
    mode.into_result().ok().map(|mode| mode == Mode::On)
}

impl OutputPowerState {
    pub(super) fn broadcast(&self, off: bool) {
        let mode = power_mode(off);
        for record in &self.records {
            if record.resource.is_alive() {
                record.resource.mode(mode);
            }
        }
    }
}

authority_global!(ZwlrOutputPowerManagerV1, 1);
connection_global_dispatch!(ZwlrOutputPowerManagerV1);

dispatch_request!(
    ZwlrOutputPowerManagerV1,
    zwlr_output_power_manager_v1::Request,
    super::ConnectionData,
    |state, client, _manager, request, data, _dh, data_init| {
        let zwlr_output_power_manager_v1::Request::GetOutputPower { id, output } = request else {
            return;
        };
        let object = init_connection_data!(data_init, id, data.connection);
        if !object.is_alive()
            || !state.output_valid(&output, client)
            || !connection_capacity_allowed(
                state.output_power.records.iter(),
                data.connection,
                MAX_OUTPUT_POWER,
                MAX_OUTPUT_POWER_PER_CONNECTION,
            )
        {
            return;
        }
        object.mode(power_mode(state.core.dpms_off));
        state.output_power.records.push(OutputPowerRecord {
            resource: object,
            connection: data.connection,
        });
    }
);

dispatch_request_destroyed!(
    ZwlrOutputPowerV1,
    zwlr_output_power_v1::Request,
    super::ConnectionData,
    |state, _client, power, request, data, _dh, _data_init| {
        match request {
            zwlr_output_power_v1::Request::SetMode { mode } => {
                state.output_power_set_mode(power, mode, data.connection);
            }
            zwlr_output_power_v1::Request::Destroy => {
                state.output_power_removed(&power.id(), data.connection);
            }
            _ => {}
        }
    },
    |state, _client_id, resource, data| {
        state.output_power_removed(&resource.id(), data.connection);
    }
);

impl SessionState {
    fn output_power_removed(&mut self, id: &ObjectId, connection: ConnectionId) {
        self.output_power.records.retain_compact(|record| {
            !(record.connection == connection && record.resource.id() == *id)
        });
    }

    fn output_power_set_mode(
        &mut self,
        power: &ZwlrOutputPowerV1,
        mode: WEnum<Mode>,
        connection: ConnectionId,
    ) {
        let id = power.id();
        if !self
            .output_power
            .records
            .iter()
            .any(|record| record.connection == connection && record.resource.id() == id)
        {
            return;
        }
        let Some(enable) = requested_enable(mode) else {
            return;
        };
        let before = self.core.dpms_off;
        let _ = self.set_dpms(enable);
        if self.core.dpms_off == before && power.is_alive() {
            power.mode(power_mode(self.core.dpms_off));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mode_mapping_and_request_validation_are_exact() {
        assert_eq!(power_mode(true), Mode::Off);
        assert_eq!(power_mode(false), Mode::On);
        assert_eq!(u32::from(Mode::Off), 0);
        assert_eq!(u32::from(Mode::On), 1);
        assert_eq!(requested_enable(WEnum::Value(Mode::On)), Some(true));
        assert_eq!(requested_enable(WEnum::Value(Mode::Off)), Some(false));
        assert_eq!(requested_enable(WEnum::Unknown(2)), None);
        assert_eq!(requested_enable(WEnum::Unknown(u32::MAX)), None);
    }
}
