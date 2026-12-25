# Pikes lab budget computation. Pure awk: reads inputs from file paths supplied
# with -v so the launcher can use real host paths and reserve-selftest can use
# mocked small-host readings inside the bounded container.
#
# Inputs: meminfo, cgroot, cgrel, requested, cpus, pids
# Output: shell assignments (BUDGET_*).

function readnum(path,    line) {
    if ((getline line < path) <= 0) return -1
    close(path)
    if (line !~ /^[0-9]+$/) return -1
    return line + 0
}

BEGIN {
    mem_total = 0; mem_avail = 0
    while ((getline line < meminfo) > 0) {
        if (line ~ /^MemTotal:/)      { split(line, a, /[ \t]+/); mem_total = a[2] * 1024 }
        if (line ~ /^MemAvailable:/)  { split(line, a, /[ \t]+/); mem_avail = a[2] * 1024 }
    }
    close(meminfo)
    parent_max = -1; parent_avail = -1
    path = cgrel
    if (path == "/") path = ""
    while (1) {
        base = cgroot path
        m = readnum(base "/memory.max")
        if (m >= 0) {
            if (parent_max < 0 || m < parent_max) parent_max = m
            cur = readnum(base "/memory.current")
            if (cur < 0) cur = 0
            if (m - cur >= 0 && (parent_avail < 0 || m - cur < parent_avail)) parent_avail = m - cur
        }
        if (path == "" || path == "/") break
        sub(/\/[^\/]*$/, "", path)
    }
    usable = mem_avail
    if (mem_total > 0 && (usable <= 0 || usable > mem_total)) usable = mem_total
    if (parent_max >= 0 && parent_max < usable) usable = parent_max
    if (parent_avail >= 0 && parent_avail < usable) usable = parent_avail
    if (usable < 0) usable = 0
    headroom = usable * 0.30
    floor = 4 * 1024 * 1024 * 1024
    if (headroom < floor) headroom = floor
    max_ceiling = usable - headroom
    if (max_ceiling < 0) max_ceiling = 0
    req = requested
    if (req ~ /g$/) req = substr(req, 1, length(req) - 1) * 1024 * 1024 * 1024
    else if (req ~ /m$/) req = substr(req, 1, length(req) - 1) * 1024 * 1024
    ceiling = req
    if (ceiling > max_ceiling) ceiling = max_ceiling
    if (ceiling < 0) ceiling = 0
    printf "BUDGET_MEM_BYTES=%d\n", int(ceiling)
    printf "BUDGET_USABLE_BYTES=%d\n", int(usable)
    printf "BUDGET_HEADROOM_BYTES=%d\n", int(headroom)
    printf "BUDGET_REQUESTED_BYTES=%d\n", int(req)
    printf "BUDGET_HOST_TOTAL_BYTES=%d\n", int(mem_total)
    printf "BUDGET_HOST_AVAIL_BYTES=%d\n", int(mem_avail)
    printf "BUDGET_PARENT_MAX=%d\n", int(parent_max)
    printf "BUDGET_PARENT_AVAIL=%d\n", int(parent_avail)
    printf "BUDGET_CPUS=%s\n", cpus
    printf "BUDGET_PIDS=%s\n", pids
}
