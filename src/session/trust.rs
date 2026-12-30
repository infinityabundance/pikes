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

/// Parse field 5 (process group) from a `/proc/<pid>/stat` record. The comm
/// field is parenthesized and may itself contain spaces or `)`, so parsing
/// starts after the last `)` and skips state/ppid. Malformed input fails
/// closed.
pub(super) fn proc_stat_pgrp(stat: &str) -> Option<u32> {
    let rest = &stat[stat.rfind(')')? + 1..];
    let mut fields = rest.split_whitespace();
    let _state = fields.next()?;
    let _ppid = fields.next()?;
    fields.next()?.parse::<u32>().ok()
}

/// Resolve a peer's process group from `/proc/<pid>/stat`; any error fails
/// closed as `None`.
pub(super) fn peer_process_group(pid_raw: i32) -> Option<u32> {
    if pid_raw <= 0 {
        return None;
    }
    let stat = fs::read_to_string(format!("/proc/{pid_raw}/stat")).ok()?;
    proc_stat_pgrp(&stat)
}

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
    fn proc_stat_pgrp_parses_comm_safely() {
        assert_eq!(proc_stat_pgrp("1234 (bash) S 1 1234 1234 0 -1"), Some(1234));
        assert_eq!(
            proc_stat_pgrp("77 (weird ) name (x)) R 1 42 77 0 -1"),
            Some(42)
        );
        for bad in [
            "",
            "1234",
            "1234 (bash) S",
            "1234 (bash) S 1 x",
            "(x) S 1 -2",
        ] {
            assert_eq!(proc_stat_pgrp(bad), None, "{bad:?}");
        }
        assert_eq!(peer_process_group(0), None);
        assert_eq!(peer_process_group(-1), None);
        assert_eq!(peer_process_group(i32::MAX), None);
        let self_stat =
            fs::read_to_string(format!("/proc/{}/stat", std::process::id())).expect("self stat");
        assert!(proc_stat_pgrp(&self_stat).is_some());
    }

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
