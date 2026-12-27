#!/bin/sh
# Contract-test fixture for the bounded session-supervisor court (D60).
#
# This is a POSIX sh lab fixture only (no Python, no host effect, no network,
# no sockets/devices). It is NEVER a real Hyprland implementation and is used
# solely to exercise the supervisor's startup-fallback, durable environment,
# non-destructive health and process-retirement contracts inside the bounded
# Docker lab.
set -eu

mode="${1:-}"
[ "$#" -gt 0 ] && shift

proof_dir=""
lifetime_ms=500
child_seconds=5
marker=""
runtime_dir=""
pikes_bin=""
exit_code=1

while [ "$#" -gt 0 ]; do
    case "$1" in
        --proof-dir)
            proof_dir="$2"
            shift 2
            ;;
        --lifetime-ms)
            lifetime_ms="$2"
            shift 2
            ;;
        --child-seconds)
            child_seconds="$2"
            shift 2
            ;;
        --runtime-dir)
            runtime_dir="$2"
            shift 2
            ;;
        --marker)
            marker="$2"
            shift 2
            ;;
        --pikes)
            pikes_bin="$2"
            shift 2
            ;;
        --exit-code)
            exit_code="$2"
            shift 2
            ;;
        *)
            printf 'fixture: unknown argument: %s\n' "$1" >&2
            exit 64
            ;;
    esac
done

write_proof() {
    target="$1"
    if [ -z "$proof_dir" ]; then
        return 0
    fi
    mkdir -p "$proof_dir"
    {
        printf 'mode=%s\n' "$mode"
        printf 'pid=%s\n' "$$"
        printf 'ppid=%s\n' "$PPID"
        printf 'pgrp=%s\n' "$(awk '{print $5}' "/proc/$$/stat" 2>/dev/null || printf '?')"
        printf 'runtime_dir=%s\n' "${runtime_dir:-}"
        printf 'home=%s\n' "${HOME:-}"
        printf 'cwd=%s\n' "$(pwd)"
        env | LC_ALL=C sort | sed 's/^/env:/'
        for fd in /proc/$$/fd/*; do
            [ -e "$fd" ] || continue
            link="$(readlink "$fd" 2>/dev/null || printf '?')"
            printf 'fd=%s->%s\n' "${fd##*/}" "$link"
        done
    } > "$target.tmp"
    mv "$target.tmp" "$target"
}

mark_pre_admission() {
    if [ -z "${PIKES_ADMISSION_GATE_DIR:-}" ] || [ ! -d "$PIKES_ADMISSION_GATE_DIR" ]; then
        printf 'fixture: admission gate dir missing\n' >&2
        exit 65
    fi
    tmp="$PIKES_ADMISSION_GATE_DIR/.pre_admission.tmp.$$"
    printf 'pre_admission\n' > "$tmp"
    chmod 600 "$tmp" 2>/dev/null || true
    mv "$tmp" "$PIKES_ADMISSION_GATE_DIR/pre_admission"
}

case "$mode" in
    authority-pre-admission-exit)
        # Deterministic pre-admission authority fixture: confirms the private
        # supervisor gate (no client-facing listener ever exists) and exits
        # without admitting a session. Real authority listeners are never
        # opened by this POSIX sh fixture. Proof capture happens before the
        # marker/exit so the supervisor observes a clean pre-admission death.
        if [ -n "$proof_dir" ]; then
            write_proof "$proof_dir/authority-ran.txt"
        fi
        mark_pre_admission
        exit "$exit_code"
        ;;
    authority-pre-admission-exit-delayed)
        # Deterministic timing regression: stays alive after publishing
        # pre_admission but exposes no private control endpoint, so the
        # supervisor must never release admission while it is alive.
        mark_pre_admission
        sleep 0.3
        exit "$exit_code"
        ;;
    authority-pre-admission-exit-malformed-gate)
        # Contradictory/unreadable gate marker fixture: fails closed.
        if [ -z "${PIKES_ADMISSION_GATE_DIR:-}" ] || [ ! -d "$PIKES_ADMISSION_GATE_DIR" ]; then
            printf 'fixture: admission gate dir missing\n' >&2
            exit 65
        fi
        tmp="$PIKES_ADMISSION_GATE_DIR/.pre_admission.tmp.$$"
        printf 'malformed-pre-admission\n' > "$tmp"
        chmod 600 "$tmp" 2>/dev/null || true
        mv "$tmp" "$PIKES_ADMISSION_GATE_DIR/pre_admission"
        exit "$exit_code"
        ;;
    authority-pre-admission-exit-listener)
        # Contradictory early-exit fixture: publishes pre_admission but also
        # leaves a client-facing listener artifact, so fallback must fail closed.
        mark_pre_admission
        if [ -z "$runtime_dir" ] || [ ! -d "$runtime_dir" ]; then
            printf 'fixture: runtime dir missing\n' >&2
            exit 65
        fi
        : > "$runtime_dir/wayland-0"
        exit "$exit_code"
        ;;
    authority-pre-admission-exit-admit-marker)
        mark_pre_admission
        tmp="$PIKES_ADMISSION_GATE_DIR/.admit.tmp.$$"
        printf 'admit\n' > "$tmp"
        chmod 600 "$tmp" 2>/dev/null || true
        mv "$tmp" "$PIKES_ADMISSION_GATE_DIR/admit"
        exit "$exit_code"
        ;;
    authority-pre-admission-exit-admitted-marker)
        mark_pre_admission
        tmp="$PIKES_ADMISSION_GATE_DIR/.admitted.tmp.$$"
        printf 'admitted\n' > "$tmp"
        chmod 600 "$tmp" 2>/dev/null || true
        mv "$tmp" "$PIKES_ADMISSION_GATE_DIR/admitted"
        exit "$exit_code"
        ;;
    fallback-healthy)
        if [ -z "$runtime_dir" ] || [ ! -d "$runtime_dir" ]; then
            printf 'fixture: fresh private runtime dir missing\n' >&2
            exit 65
        fi
        # Record the user session artifacts visible through preserved HOME/config.
        if [ -n "${HOME:-}" ] && [ -f "$HOME/theme-marker" ]; then
            printf 'theme_marker=present\n' > "$runtime_dir/theme-seen"
        fi
        if [ -n "$proof_dir" ]; then
            write_proof "$proof_dir/fallback-ran.txt"
        fi
        : > "$runtime_dir/ready"
        : > "$runtime_dir/fixture-session"
        steps=$(( lifetime_ms / 50 ))
        i=0
        while [ "$i" -lt "$steps" ]; do
            sleep 0.05
            i=$(( i + 1 ))
        done
        exit 0
        ;;
    fallback-fail-exit)
        if [ -n "$proof_dir" ]; then
            write_proof "$proof_dir/fallback-attempted.txt"
        fi
        exit 1
        ;;
    fallback-fail-timeout)
        if [ -n "$proof_dir" ]; then
            write_proof "$proof_dir/fallback-attempted.txt"
        fi
        # Never create the configured ready marker; supervisor bounds us.
        i=0
        while [ "$i" -lt 400 ]; do
            sleep 0.05
            i=$(( i + 1 ))
        done
        exit 0
        ;;
    authority-leave-survivor)
        # Authority fixture: confirm pre-admission (no client-facing listener
        # existed), spawn a stubborn grandchild in the same process group and
        # exit. The supervisor must detect the surviving process group before
        # launching any startup fallback (fail closed pending retirement).
        mark_pre_admission
        /bin/sh -c "trap '' TERM; sleep $child_seconds; sleep $child_seconds" &
        child_pid=$!
        if [ -n "$proof_dir" ]; then
            mkdir -p "$proof_dir"
            printf 'pid=%s\n' "$child_pid" > "$proof_dir/survivor-pid.txt.tmp"
            mv "$proof_dir/survivor-pid.txt.tmp" "$proof_dir/survivor-pid.txt"
        fi
        exit 1
        ;;
    *)
        printf 'fixture: unknown mode: %s\n' "$mode" >&2
        exit 64
        ;;
esac
