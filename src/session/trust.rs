//! Trusted local peer identity checks shared by the private trusted-locker
//! channel and the private input-source channel.
//!
//! Policy (D49/D53, default fail-closed): an empty allowlist never matches; the
//! peer must have the authority's effective uid and `/proc/<pid>/exe` must
//! canonicalize to one of the configured, canonicalized executable paths.
//! `/proc/<pid>/exe` is resolved when a connection is accepted and re-checked
//! when a pending input-source handshake completes, right before any swap.
//! This is a minimal executable/channel policy, not a sandbox against a
//! compromised same-uid allowed executable; `/proc` must be mounted and
//! readable (failure resolves to false).

use std::fs;
use std::path::PathBuf;

use rustix::process::geteuid;

/// Canonicalize configured trusted executable paths once at startup. An
/// unresolved path stays as-is (and therefore never matches `/proc/<pid>/exe`).
pub(super) fn canonicalize_allowlist(paths: &[PathBuf]) -> Vec<PathBuf> {
    paths
        .iter()
        .map(|path| fs::canonicalize(path).unwrap_or_else(|_| path.clone()))
        .collect()
}

/// True iff `pid_raw`/`uid` identify a trusted executable process under
/// `allowlist`. Empty allowlist is fail-closed.
pub(super) fn peer_matches_trusted_executable(
    allowlist: &[PathBuf],
    pid_raw: i32,
    uid: u32,
) -> bool {
    if allowlist.is_empty() {
        return false;
    }
    if pid_raw <= 0 || uid != geteuid().as_raw() {
        return false;
    }
    let Ok(exe) = fs::read_link(format!("/proc/{pid_raw}/exe")) else {
        return false;
    };
    let exe = fs::canonicalize(&exe).unwrap_or(exe);
    allowlist.iter().any(|allowed| allowed == &exe)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_or_invalid_identity_fails_closed() {
        let empty: Vec<PathBuf> = Vec::new();
        assert!(!peer_matches_trusted_executable(
            &empty,
            std::process::id() as i32,
            geteuid().as_raw()
        ));
        let self_exe = fs::canonicalize(std::env::current_exe().expect("current exe"))
            .expect("canonical current exe");
        let allow = vec![self_exe];
        assert!(!peer_matches_trusted_executable(
            &allow,
            0,
            geteuid().as_raw()
        ));
        assert!(!peer_matches_trusted_executable(
            &allow,
            -1,
            geteuid().as_raw()
        ));
        assert!(!peer_matches_trusted_executable(
            &allow,
            std::process::id() as i32,
            geteuid().as_raw().wrapping_add(1)
        ));
        assert!(peer_matches_trusted_executable(
            &allow,
            std::process::id() as i32,
            geteuid().as_raw()
        ));
        let nonexistent = vec![PathBuf::from("/nonexistent/trusted-bin")];
        assert!(!peer_matches_trusted_executable(
            &nonexistent,
            std::process::id() as i32,
            geteuid().as_raw()
        ));
    }
}
