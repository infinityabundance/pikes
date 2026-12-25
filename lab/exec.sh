#!/bin/sh
# Runs the requested command inside the bounded lab container and records the
# container's effective cgroup v2 metrics after it exits. If the command is
# OOM-killed, the surviving shell records memory.events including oom_kill.
set +e
"$@"
st=$?
out="${PIKES_ARTIFACT_DIR:-/lab/out}"
{
    printf 'exit_status=%s\n' "$st"
    for f in memory.max memory.current memory.peak memory.swap.max memory.events \
             cpu.max cpu.stat pids.max pids.current pids.peak; do
        if [ -r "/sys/fs/cgroup/$f" ]; then
            printf '%s=%s\n' "$f" "$(tr '\n' ' ' < "/sys/fs/cgroup/$f")"
        fi
    done
} > "$out/container-metrics.txt" 2>/dev/null || true
exit "$st"
