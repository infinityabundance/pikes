#!/bin/sh
# Contract-test fixture for the bounded session-supervisor court.
#
# This is a POSIX sh lab fixture only (no Python, no host effect, no network,
# no sockets/devices). It is NEVER a real Hyprland implementation and is used
# solely to exercise the supervisor's fresh-session fallback/rollback and
# fail-closed authentication contracts inside the bounded Docker lab.
set -eu

mode="${1:-}"
[ "$#" -gt 0 ] && shift

proof_dir=""
lifetime_ms=500
pikes_bin=""
runtime_dir=""
marker=""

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
        --pikes)
            pikes_bin="$2"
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
        printf 'runtime_dir=%s\n' "${XDG_RUNTIME_DIR:-}"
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

case "$mode" in
    fallback-healthy)
        if [ -z "${XDG_RUNTIME_DIR:-}" ] || [ ! -d "$XDG_RUNTIME_DIR" ]; then
            printf 'fixture: fresh XDG_RUNTIME_DIR missing\n' >&2
            exit 65
        fi
        if [ -n "$proof_dir" ]; then
            write_proof "$proof_dir/fallback-ran.txt"
        fi
        : > "$XDG_RUNTIME_DIR/ready"
        : > "$XDG_RUNTIME_DIR/fixture-session"
        # Stay alive for the bounded lifetime, then exit cleanly.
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
        # Never create the configured ready marker; supervisor bounds/kills us.
        i=0
        while [ "$i" -lt 400 ]; do
            sleep 0.05
            i=$(( i + 1 ))
        done
        exit 0
        ;;
    authority-unknown-once)
        if [ -z "$pikes_bin" ] || [ -z "$runtime_dir" ] || [ -z "$marker" ]; then
            printf 'fixture: authority-unknown-once requires --pikes --runtime-dir --marker\n' >&2
            exit 64
        fi
        if [ -f "$marker" ]; then
            # Second invocation: die before creating any socket/ready marker.
            exit 1
        fi
        : > "$marker"
        exec "$pikes_bin" session --runtime-dir "$runtime_dir" --test-session-exit-after-status 1
        ;;
    *)
        printf 'fixture: unknown mode: %s\n' "$mode" >&2
        exit 64
        ;;
esac
