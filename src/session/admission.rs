//! Deterministic startup admission gate and client-listener binding.
//!
//! The session supervisor creates a private 0700 directory under the fresh
//! authority runtime dir and passes its path via `PIKES_ADMISSION_GATE_DIR`.
//! A gated authority performs only private pre-admission setup (control
//! listener, output state, display globals), atomically publishes
//! `pre_admission`, and enters its event loop without creating any
//! client-facing listener (Wayland, trusted-locker, trusted input-source).
//! It binds those listeners only after the supervisor atomically publishes
//! `admit`; it then spawns its worker, writes `ready` and publishes
//! `admitted`. Marker files are small regular files (mode 0600) with exact
//! expected contents; a malformed/unreadable marker fails closed (the
//! authority exits without binding client listeners; the supervisor treats
//! admission state as ambiguous).
//!
//! Standalone/direct launches without `PIKES_ADMISSION_GATE_DIR` are admitted
//! immediately (identical to the previous startup order), so existing tools
//! and tests keep working. Production supervisor launches always supply the
//! gate.

use super::*;

/// Bounded event-loop poll interval while the authority is pre-admission.
pub(super) const ADMISSION_POLL_INTERVAL: Duration = Duration::from_millis(10);
const MARKER_PRE_ADMISSION: &str = "pre_admission";
const MARKER_ADMIT: &str = "admit";
const MARKER_ADMITTED: &str = "admitted";
const MAX_MARKER_BYTES: u64 = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum AdmissionPhase {
    PreAdmission,
    Admitted,
}

impl AdmissionPhase {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::PreAdmission => "pre_admission",
            Self::Admitted => "admitted",
        }
    }
}

pub(super) struct ClientListeners {
    pub(super) wayland: ListeningSocket,
    pub(super) trusted: ListeningSocket,
    pub(super) input_source: Option<UnixListener>,
}

/// Validate the supervisor-created private gate directory before use.
pub(super) fn validate_gate_dir(path: &Path) -> Result<(), String> {
    if !path.is_absolute() {
        return Err("admission gate dir must be an absolute path".to_string());
    }
    let meta = fs::symlink_metadata(path)
        .map_err(|e| format!("admission gate dir {}: {e}", path.display()))?;
    if !meta.file_type().is_dir() {
        return Err(format!(
            "admission gate path is not a directory: {}",
            path.display()
        ));
    }
    if meta.permissions().mode() & 0o077 != 0 {
        return Err(format!(
            "admission gate dir must be private (mode 0700): {}",
            path.display()
        ));
    }
    Ok(())
}

fn write_marker(dir: &Path, name: &str, content: &str) -> Result<(), String> {
    let tmp = dir.join(format!(".{name}.tmp-{}", std::process::id()));
    fs::write(&tmp, content).map_err(|e| format!("write admission marker {name}: {e}"))?;
    fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600))
        .map_err(|e| format!("admission marker permissions {name}: {e}"))?;
    fs::rename(&tmp, dir.join(name)).map_err(|e| format!("publish admission marker {name}: {e}"))
}

fn marker_present(dir: &Path, name: &str, expected: &str) -> Result<bool, String> {
    let path = dir.join(name);
    match fs::symlink_metadata(&path) {
        Ok(meta) => {
            if !meta.file_type().is_file() {
                return Err(format!("admission marker {name} is not a regular file"));
            }
            if meta.len() > MAX_MARKER_BYTES {
                return Err(format!("admission marker {name} exceeds bound"));
            }
            let content = match fs::read_to_string(&path) {
                Ok(content) => content,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
                Err(e) => return Err(format!("read admission marker {name}: {e}")),
            };
            if content.trim() != expected {
                return Err(format!("malformed admission marker {name}"));
            }
            Ok(true)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(format!("stat admission marker {name}: {e}")),
    }
}

/// Bind the client-facing listeners. Called only on standalone startup or
/// after deterministic admission release; never before.
pub(super) fn bind_client_listeners(
    runtime_dir: &Path,
    socket_name: &str,
    input_source_enabled: bool,
) -> Result<ClientListeners, String> {
    let wayland_path = runtime_dir.join(socket_name);
    let _ = fs::remove_file(&wayland_path);
    let wayland = ListeningSocket::bind_absolute(wayland_path)
        .map_err(|e| format!("bind wayland socket: {e}"))?;

    // Private trusted-locker channel: separate socket with restrictive
    // permissions (runtime dir is 0700). Connections here are only eligible for
    // session-lock authorization when their peer executable also matches the
    // configured trusted-locker allowlist and same-uid policy (fail-closed).
    let lock_socket_path = runtime_dir.join(format!("{socket_name}-lock"));
    let _ = fs::remove_file(&lock_socket_path);
    let trusted = ListeningSocket::bind_absolute(lock_socket_path.clone())
        .map_err(|e| format!("bind trusted-locker socket: {e}"))?;
    let _ = fs::set_permissions(&lock_socket_path, fs::Permissions::from_mode(0o600));

    // Optional private input-source IPC: same runtime directory (0700) and a
    // 0600 socket. Peer credentials and the configured `--trusted-input-source`
    // executable allowlist are verified before a pending handshake can replace
    // the active source (fail-closed when no allowlist is configured). No
    // device node is ever opened by the authority.
    let input_source = if input_source_enabled {
        let input_path = runtime_dir.join("input.sock");
        let _ = fs::remove_file(&input_path);
        let listener =
            UnixListener::bind(&input_path).map_err(|e| format!("bind input source: {e}"))?;
        listener
            .set_nonblocking(true)
            .map_err(|e| format!("input source nonblocking: {e}"))?;
        let _ = fs::set_permissions(&input_path, fs::Permissions::from_mode(0o600));
        Some(listener)
    } else {
        None
    };
    Ok(ClientListeners {
        wayland,
        trusted,
        input_source,
    })
}

impl SessionState {
    /// Publish the pre-admission marker (when gated) before any client-facing
    /// listener or worker exists. Standalone launches become admitted at once.
    pub(super) fn init_admission(&mut self) -> Result<(), String> {
        match self.admission_gate_dir.clone() {
            Some(dir) => {
                validate_gate_dir(&dir)?;
                write_marker(&dir, MARKER_PRE_ADMISSION, "pre_admission\n")?;
                self.admission_phase = AdmissionPhase::PreAdmission;
            }
            None => {
                self.admission_phase = AdmissionPhase::Admitted;
            }
        }
        Ok(())
    }

    /// Deterministic admission decision polled from the event loop while
    /// pre-admission (bounded timer). A malformed/unreadable gate fails closed.
    pub(super) fn admission_admit_requested(&self) -> Result<bool, String> {
        match self.admission_gate_dir.as_deref() {
            Some(dir) => marker_present(dir, MARKER_ADMIT, "admit"),
            None => Ok(true),
        }
    }

    /// Bind client-facing listeners, start the worker, write `ready` and
    /// publish `admitted`. Only called once: standalone startup or after the
    /// supervisor publishes `admit`.
    pub(super) fn activate_session(&mut self) -> Result<(), String> {
        let listeners = bind_client_listeners(
            &self.runtime_dir,
            &self.config.socket_name,
            self.config.input_source_enabled,
        )?;
        self.wayland_listener = Some(listeners.wayland);
        self.trusted_listener = Some(listeners.trusted);
        self.input_source_listener = listeners.input_source;

        // Initial worker attempt or benchmark-only in-process presenter.
        let initial_epoch = self.core.epoch;
        if self.config.in_process_presenter {
            self.dispatch_event(
                Event::WorkerReady {
                    epoch: initial_epoch,
                },
                0,
            );
        } else if let Err(msg) = self.spawn_worker(initial_epoch) {
            self.set_last_error(msg);
            self.record_journal_at(
                initial_epoch.0,
                JournalEvent::WorkerSpawnFailed {
                    reason: failure_code(FailureReason::SpawnFailed),
                },
            );
            self.handle_worker_failure(initial_epoch, FailureReason::SpawnFailed, 0);
        }

        fs::write(
            self.runtime_dir.join("ready"),
            format!("pid={}\n", std::process::id()),
        )
        .map_err(|e| format!("write ready marker: {e}"))?;
        if let Some(dir) = self.admission_gate_dir.clone() {
            write_marker(&dir, MARKER_ADMITTED, "admitted\n")?;
        }
        self.admission_phase = AdmissionPhase::Admitted;
        Ok(())
    }
}
