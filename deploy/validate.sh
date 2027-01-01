#!/bin/sh
# Static deployment contract validator (POSIX sh + awk only, no Python).
# Run inside the bounded lab:
#   ./lab/run shell -- sh /pikes/deploy/validate.sh
# It validates the three independent Compose deployments statically: pinned
# base image/tags/Omarchy/Hyprland/Quickshell/package locks, no unpinned
# :latest, no privileged containers, no host display/input/GPU/system-bus/
# home/docker-socket or bind mounts, resource limits, localhost-default
# viewer bindings, cross-deployment independence and that the Pikes deployment
# (and comparison candidate) contains no reference-compositor runtime
# dependency or hidden instance. It cannot execute Docker/Compose (the bounded
# lab container intentionally has no Docker socket); runtime image builds and
# Compose execution remain NOT RUN in this bounded environment.
set -eu

HERE="$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)"
ROOT="$(CDPATH= cd -- "$HERE/.." && pwd)"
DEPLOY="$ROOT/deploy"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

PASS=0
FAIL=0
pass() { PASS=$((PASS + 1)); printf 'deploy-validate: PASS %s\n' "$*"; }
fail() { FAIL=$((FAIL + 1)); printf 'deploy-validate: FAIL %s\n' "$*" >&2; }
die() { printf 'deploy-validate: FAIL %s\n' "$*" >&2; exit 1; }

BASE_IMAGE='archlinux@sha256:ff915a70e9b20e35d4bd0b596df4d5955ad252c3df03b9fcc8f71890ea5ae334'
ARCH_SNAPSHOT='2026/12/20'
OMARCHY_TAG='v4.6.3'
OMARCHY_COMMIT='470ba00c2fc246eaa5903863d9a81c48225687e1'
QUICKSHELL_VERSION='0.3.2-1'
HYPRLAND_VERSION='0.57.2-5'
QEMU_VERSION='11.1.4-1'
CAGE_VERSION='0.3.1-1'
LINUX_VERSION='7.3.9.arch1-1'
BUSYBOX_VERSION='1.36.1-4'
RUST_VERSION='1.100.1'

lock_get() { awk -F= -v k="$2" '$1 == k { sub(/^[^=]*=/, ""); print; exit }' "$1"; }
file_sha() { sha256sum "$1" | cut -d' ' -f1; }

for d in oracle comparison pikes; do
    [ -f "$DEPLOY/$d/compose.yaml" ] || die "missing deploy/$d/compose.yaml"
    [ -f "$DEPLOY/$d/deployment.lock" ] || die "missing deploy/$d/deployment.lock"
    [ -f "$DEPLOY/$d/README.md" ] || die "missing deploy/$d/README.md"
    [ -f "$DEPLOY/$d/SECURITY.md" ] || die "missing deploy/$d/SECURITY.md"
done
pass "three deployment directories with compose.yaml/deployment.lock/README/SECURITY"

# --- syntax check all deployment scripts (sh) --------------------------------
for f in $(find "$DEPLOY" -type f -name '*.sh' | LC_ALL=C sort); do
    if sh -n "$f" 2>"$TMP/shn.err"; then
        pass "sh -n ${f#$ROOT/}"
    else
        cat "$TMP/shn.err" >&2
        fail "sh -n ${f#$ROOT/}"
    fi
done

# --- pinned locks and package manifests --------------------------------------
check_lock_common() {
    lf="$DEPLOY/$1/deployment.lock"
    [ "$(lock_get "$lf" base_image)" = "$BASE_IMAGE" ] || fail "$1 base_image pin mismatch"
    [ "$(lock_get "$lf" arch_snapshot)" = "$ARCH_SNAPSHOT" ] || fail "$1 arch_snapshot pin mismatch"
    [ "$(lock_get "$lf" omarchy_tag)" = "$OMARCHY_TAG" ] || fail "$1 omarchy_tag pin mismatch"
    [ "$(lock_get "$lf" omarchy_commit)" = "$OMARCHY_COMMIT" ] || fail "$1 omarchy_commit pin mismatch"
    [ "$(lock_get "$lf" quickshell_version)" = "$QUICKSHELL_VERSION" ] || fail "$1 quickshell pin mismatch"
    [ "$(lock_get "$lf" qemu_version)" = "$QEMU_VERSION" ] || fail "$1 qemu pin mismatch"
    [ "$(lock_get "$lf" linux_version)" = "$LINUX_VERSION" ] || fail "$1 linux guest pin mismatch"
    [ "$(lock_get "$lf" busybox_version)" = "$BUSYBOX_VERSION" ] || fail "$1 busybox guest pin mismatch"
    [ "$(lock_get "$lf" rust_version)" = "$RUST_VERSION" ] || fail "$1 rust pin mismatch"
}
check_lock_common oracle
check_lock_common comparison
check_lock_common pikes
[ "$(lock_get "$DEPLOY/oracle/deployment.lock" hyprland_version)" = "$HYPRLAND_VERSION" ] || fail "oracle hyprland pin"
[ "$(lock_get "$DEPLOY/comparison/deployment.lock" hyprland_version)" = "$HYPRLAND_VERSION" ] || fail "comparison reference hyprland pin"
[ "$(lock_get "$DEPLOY/pikes/deployment.lock" cage_version)" = "$CAGE_VERSION" ] || fail "pikes cage pin"
[ "$(lock_get "$DEPLOY/comparison/deployment.lock" cage_version)" = "$CAGE_VERSION" ] || fail "comparison candidate cage pin"
pass "deployment.lock pins match canonical Arch/Omarchy/quickshell/QEMU/guest versions"

check_packages() {
    deploy="$1"; rel="$2"; field="$3"; kind="$4"
    lf="$DEPLOY/$deploy/deployment.lock"
    pl="$DEPLOY/$deploy/$rel"
    [ -f "$pl" ] || { fail "$deploy package lock missing $rel"; return; }
    want="$(lock_get "$lf" "$field")"
    got="$(file_sha "$pl")"
    [ -n "$want" ] && [ "$want" = "$got" ] \
        && pass "$deploy package lock hash matches deployment.lock ($rel)" \
        || fail "$deploy package lock hash mismatch ($rel expected=$want got=$got)"
    if [ "$kind" != "reference" ]; then
        grep -Eq '^hyprland |^aquamarine |^hyprutils |^hyprlang |^hyprwire |^hyprcursor |^hyprgraphics |^hyprland-guiutils ' "$pl" \
            && fail "$deploy package lock unexpectedly contains reference-compositor packages ($rel)" \
            || true
    fi
    grep -Eq '^python |^python3 ' "$pl" && fail "$deploy package lock contains Python ($rel)" || true
    if [ "$kind" != "harness" ]; then
        grep -Eq "^quickshell $QUICKSHELL_VERSION$" "$pl" || fail "$deploy package lock missing quickshell $QUICKSHELL_VERSION ($rel)"
        grep -Eq "^qemu-system-x86 $QEMU_VERSION$" "$pl" || fail "$deploy package lock missing qemu-system-x86 $QEMU_VERSION ($rel)"
        grep -Eq "^linux $LINUX_VERSION$" "$pl" || fail "$deploy package lock missing linux $LINUX_VERSION ($rel)"
        grep -Eq "^busybox $BUSYBOX_VERSION$" "$pl" || fail "$deploy package lock missing busybox $BUSYBOX_VERSION ($rel)"
        grep -Eq '^mesa 1:26\.3\.2-1$' "$pl" || fail "$deploy package lock missing pinned mesa ($rel)"
    fi
}
check_packages oracle packages.lock packages_lock_sha256 reference
check_packages comparison reference-packages.lock reference_packages_lock_sha256 reference
check_packages comparison candidate-packages.lock candidate_packages_lock_sha256 runtime
check_packages comparison harness-packages.lock harness_packages_lock_sha256 harness
check_packages pikes packages.lock packages_lock_sha256 runtime
grep -Eq "^hyprland $HYPRLAND_VERSION$" "$DEPLOY/oracle/packages.lock" || fail "oracle lock missing hyprland $HYPRLAND_VERSION"
grep -Eq "^hyprland $HYPRLAND_VERSION$" "$DEPLOY/comparison/reference-packages.lock" || fail "comparison reference lock missing hyprland $HYPRLAND_VERSION"
grep -Eq "^cage $CAGE_VERSION$" "$DEPLOY/pikes/packages.lock" || fail "pikes lock missing cage $CAGE_VERSION"
grep -Eq "^cage $CAGE_VERSION$" "$DEPLOY/comparison/candidate-packages.lock" || fail "comparison candidate lock missing cage $CAGE_VERSION"
grep -Eq '^hyprland ' "$DEPLOY/pikes/packages.lock" && fail "pikes package lock contains hyprland" || true
grep -Eq '^hyprland ' "$DEPLOY/comparison/candidate-packages.lock" && fail "comparison candidate lock contains hyprland" || true
pass "package locks pinned; Pikes/candidate have no reference-compositor packages or Python"

# --- package artifact digest locks -------------------------------------------
check_artifact_lock() {
    deploy="$1"; pl_rel="$2"; al_rel="$3"; field="$4"; df_rel="$5"; path="$6";
    lf="$DEPLOY/$deploy/deployment.lock"
    pl="$DEPLOY/$deploy/$pl_rel"
    al="$DEPLOY/$deploy/$al_rel"
    df="$DEPLOY/$deploy/$df_rel"
    if [ ! -f "$al" ]; then
        fail "$deploy package artifact lock missing $al_rel"
        return
    fi
    [ "$(lock_get "$lf" "$field")" = "$al_rel" ] \
        && pass "$deploy deployment.lock records $field=$al_rel" \
        || fail "$deploy deployment.lock $field mismatch (expected $al_rel)"
    actual_sha="$(file_sha "$al")"
    want_sha="$(lock_get "$lf" "${field}_sha256")"
    [ -n "$want_sha" ] && [ "$want_sha" = "$actual_sha" ] \
        && pass "$deploy artifact lock hash matches deployment.lock ($al_rel)" \
        || fail "$deploy artifact lock hash mismatch ($al_rel expected=$want_sha got=$actual_sha)"
    if [ -f "$df" ]; then
        grep -Eq "^ARG PACKAGE_ARTIFACTS_LOCK_SHA256=$actual_sha$" "$df" \
            && pass "$deploy Dockerfile ARG matches $al_rel SHA-256" \
            || fail "$deploy Dockerfile ARG PACKAGE_ARTIFACTS_LOCK_SHA256 mismatch ($df_rel)"
        grep -Fxq "COPY $al_rel $path" "$df" \
            && pass "$deploy Dockerfile copies $al_rel to $path" \
            || fail "$deploy Dockerfile missing COPY $al_rel $path"
        if grep -F "sha256sum $path" "$df" | grep -Fq 'PACKAGE_ARTIFACTS_LOCK_SHA256'; then
            pass "$deploy Dockerfile verifies copied artifact lock SHA-256"
        else
            fail "$deploy Dockerfile does not verify copied artifact lock SHA-256 ($df_rel)"
        fi
        install_line="$(grep -nF 'pacman -S --noconfirm --needed' "$df" | head -n1 | cut -d: -f1)"
        cache_line="$(grep -nF 'for f in /var/cache/pacman/pkg/*.pkg.tar.zst; do' "$df" | head -n1 | cut -d: -f1)"
        omarchy_line="$(grep -nF 'missing pinned omarchy artifact' "$df" | head -n1 | cut -d: -f1)"
        scc_line="$(grep -nF 'pacman -Scc --noconfirm' "$df" | head -n1 | cut -d: -f1)"
        if [ -n "$install_line" ] && [ -n "$cache_line" ] && [ -n "$omarchy_line" ] && [ -n "$scc_line" ] \
                && [ "$cache_line" -gt "$install_line" ] && [ "$omarchy_line" -gt "$cache_line" ] \
                && [ "$omarchy_line" -lt "$scc_line" ] \
                && grep -Fq "'\$3 == b { print \$4; exit }' $path" "$df" \
                && grep -Fq "'\$5 == \"omarchy\" { print \$3 }' $path" "$df" \
                && grep -Fq 'unpinned cached package artifact' "$df" \
                && grep -Fq 'cached package artifact digest mismatch' "$df"; then
            pass "$deploy Dockerfile verifies cached package artifacts and requires pinned omarchy artifacts before cache cleanup"
        else
            fail "$deploy Dockerfile missing post-install artifact cache verification or omarchy requirement before pacman -Scc ($df_rel)"
        fi
    fi
    if awk -v transient="python llvm-lit" '
        function is_transient(name) {
            return index(" " transient " ", " " name " ") > 0
        }
        FNR == NR {
            if ($0 ~ /^#/ || $0 == "") next
            n = split($0, f, "\t")
            if (n != 5 || f[1] == "" || f[2] == "" || f[3] == "" || f[5] == "") {
                printf "artifact lock malformed row (%d fields): %s\n", n, $0 > "/dev/stderr"; bad = 1; next
            }
            if (length(f[4]) != 64 || f[4] !~ /^[0-9a-f]+$/) {
                printf "artifact lock invalid sha256: %s\n", $0 > "/dev/stderr"; bad = 1; next
            }
            art[f[1] SUBSEP f[2]] = f[3] "\t" f[4]
            order[++count] = f[1] SUBSEP f[2]
            next
        }
        {
            if ($0 == "" || $0 ~ /^#/) next
            k = $1 SUBSEP $2
            seen[k] = 1
            if (!(k in art)) {
                printf "package lock row missing artifact pin: %s %s\n", $1, $2 > "/dev/stderr"; bad = 1
            }
        }
        END {
            for (i = 1; i <= count; i++) {
                k = order[i]
                if (!(k in seen)) {
                    split(k, kp, SUBSEP)
                    # Reference images install a transient Python closure and
                    # remove it after artifact verification; those artifacts
                    # stay pinned here even though the final package lock must
                    # never contain Python.
                    if (is_transient(kp[1])) continue
                    printf "artifact lock row not in package lock: %s %s\n", kp[1], kp[2] > "/dev/stderr"; bad = 1
                }
            }
            exit bad
        }
    ' "$al" "$pl" 2>"$TMP/artifacts-$deploy-$al_rel.err"; then
        pass "$deploy every package lock row has an artifact pin with filename and 64-hex sha256 ($al_rel)"
    else
        cat "$TMP/artifacts-$deploy-$al_rel.err" >&2
        fail "$deploy package lock/artifact lock mismatch ($al_rel)"
    fi
}
check_artifact_lock pikes packages.lock package-artifacts.lock package_artifacts_lock Dockerfile /opt/pikes/package-artifacts.lock
check_artifact_lock oracle packages.lock package-artifacts.lock package_artifacts_lock Dockerfile /opt/pikes-oracle/package-artifacts.lock
check_artifact_lock comparison reference-packages.lock reference-artifacts.lock reference_package_artifacts_lock Dockerfile.reference /opt/pikes-comparison/reference-artifacts.lock
check_artifact_lock comparison candidate-packages.lock candidate-artifacts.lock candidate_package_artifacts_lock Dockerfile.candidate /opt/pikes-comparison/candidate-artifacts.lock
check_artifact_lock comparison harness-packages.lock harness-artifacts.lock harness_package_artifacts_lock Dockerfile.harness /opt/pikes-comparison/harness-artifacts.lock
if [ "$(file_sha "$DEPLOY/pikes/package-artifacts.lock")" = "$(file_sha "$DEPLOY/comparison/candidate-artifacts.lock")" ]; then
    pass "pikes and comparison candidate artifact locks are identical"
else
    fail "pikes and comparison candidate artifact locks differ"
fi

# --- pacman snapshot pin ------------------------------------------------------
for d in oracle comparison pikes; do
    [ "$(grep -c "archive.archlinux.org/repos/$ARCH_SNAPSHOT/" "$DEPLOY/$d/pacman.conf")" -ge 2 ] \
        || fail "$d pacman.conf not pinned to snapshot $ARCH_SNAPSHOT"
done
pass "all deployments use pinned Arch snapshot package repositories"

# --- Dockerfile pins ----------------------------------------------------------
for f in "$DEPLOY/oracle/Dockerfile" "$DEPLOY/comparison/Dockerfile.reference" "$DEPLOY/comparison/Dockerfile.candidate" "$DEPLOY/comparison/Dockerfile.harness" "$DEPLOY/pikes/Dockerfile"; do
    rel="${f#$ROOT/}"
    grep -Eq '^FROM \$\{BASE_IMAGE\}$' "$f" || fail "$rel does not FROM pinned BASE_IMAGE"
    grep -Eq "^ARG BASE_IMAGE=$BASE_IMAGE$" "$f" || fail "$rel BASE_IMAGE pin mismatch"
    grep -Eq 'FROM .*:latest' "$f" && fail "$rel uses :latest" || true
    if grep -E '^FROM ' "$f" | grep -qvE '^FROM \$\{BASE_IMAGE\}$'; then fail "$rel has unpinned FROM (digest required)"; fi
    grep -Eq '^ARG (ARCH_SNAPSHOT|OMARCHY_COMMIT|PACKAGES_LOCK_SHA256)=' "$f" || fail "$rel missing pinned build args"
done
pass "Dockerfiles use digest-pinned base and pinned build arguments"

# --- compose static contract --------------------------------------------------
check_compose() {
    d="$1"; cf="$DEPLOY/$1/compose.yaml"
    project="$(lock_get "$DEPLOY/$1/deployment.lock" project_name)"
    awk -v project="$project" -v deploy="$d" -f - "$cf" <<'AWK' || return 1
function bad(msg) { printf "deploy-validate-awk: FAIL %s\n", msg > "/dev/stderr"; bad_count++ }
function trim(s) { gsub(/^[ \t]+|[ \t]+$/, "", s); return s }
BEGIN { bad_count = 0 }
{
    lines[++n] = $0
}
END {
    top = ""
    for (i = 1; i <= n; i++) {
        line = lines[i]
        if (line ~ /^[ \t]*#/ || line ~ /^[ \t]*$/) continue
        if (line ~ /^[A-Za-z_][A-Za-z0-9_-]*:/) {
            top = line; sub(/:.*$/, "", top)
        }
        if (top == "name" && line ~ /^name:[ \t]*/) {
            v = line; sub(/^name:[ \t]*/, "", v); gsub(/["']/, "", v)
            if (v != project) bad(deploy " project name mismatch: " v " != " project)
        }
        if (top == "volumes" && line ~ /^  [A-Za-z0-9_.-]+:[ \t]*$/) {
            vn = line; sub(/^  /, "", vn); sub(/:.*$/, "", vn); declared_vol[vn] = 1
        }
    }
    if (declared_vol_count == 0) { }
    top = ""; svc = ""; listkey = ""
    for (i = 1; i <= n; i++) {
        line = lines[i]
        if (line ~ /^[ \t]*#/ || line ~ /^[ \t]*$/) continue
        if (line ~ /^[ \t]*profiles[ \t]*:/) bad(deploy " uses profiles")
        if (line ~ /^[ \t]*extends[ \t]*:/) bad(deploy " uses extends")
        if (line ~ /^[A-Za-z_][A-Za-z0-9_-]*:/) {
            top = line; sub(/:.*$/, "", top); svc = ""; listkey = ""; continue
        }
        if (top == "services") {
            if (line ~ /^  [A-Za-z0-9_-]+:[ \t]*$/) {
                svc = line; sub(/^  /, "", svc); sub(/:.*$/, "", svc)
                order[++ns] = svc; listkey = ""; continue
            }
            if (svc == "") continue
            if (line ~ /^    [A-Za-z0-9_-]+:/) {
                key = line; sub(/^    /, "", key); sub(/:.*$/, "", key)
                val = line; sub(/^    [A-Za-z0-9_-]+:[ \t]*/, "", val); gsub(/["']/, "", val)
                if (key == "image") image[svc] = val
                else if (key == "build") build[svc] = 1
                else if (key == "pull_policy") pull[svc] = val
                else if (key == "init") initv[svc] = val
                else if (key == "read_only") ro[svc] = val
                else if (key == "user") userv[svc] = val
                else if (key == "privileged") priv[svc] = val
                else if (key == "mem_limit") mem[svc] = val
                else if (key == "memswap_limit") swap[svc] = val
                else if (key == "pids_limit") pids[svc] = val
                else if (key == "cpus") cpus[svc] = val
                else if (key == "network_mode") netmode[svc] = val
                else if (key == "security_opt") listkey = "security_opt"
                else if (key == "cap_drop") listkey = "cap_drop"
                else if (key == "cap_add") bad(deploy " " svc " has cap_add")
                else if (key == "devices") bad(deploy " " svc " declares devices")
                else if (key == "group_add") listkey = "group_add"
                else if (key == "device_cgroup_rules") bad(deploy " " svc " has device_cgroup_rules")
                else if (key == "cgroup_parent") bad(deploy " " svc " has cgroup_parent")
                else if (key == "pid" || key == "ipc" || key == "uts") { if (val == "host") bad(deploy " " svc " uses " key " host") }
                else if (key == "userns_mode") { if (val == "host") bad(deploy " " svc " uses userns_mode host") }
                else if (key == "ports") listkey = "ports"
                else if (key == "volumes") listkey = "volumes"
                else if (key == "tmpfs") listkey = "tmpfs"
                else if (key == "environment" || key == "depends_on") listkey = "other"
                else if (val == "") listkey = key
                else listkey = ""
                if (key ~ /^(profiles|extends)$/) bad(deploy " " svc " uses " key)
                continue
            }
            if (line ~ /^      - /) {
                item = line; sub(/^      - /, "", item); item = trim(item)
                if (listkey == "security_opt") {
                    if (item == "no-new-privileges:true") seopt[svc] = 1
                } else if (listkey == "cap_drop") {
                    if (item == "ALL") capall[svc] = 1
                } else if (listkey == "group_add") {
                    gsub(/["']/, "", item)
                    if (item != "1234") bad(deploy " " svc " group_add must be only gid 1234")
                    grp[svc] = item
                } else if (listkey == "volumes") {
                    if (item ~ /^types?[ \t]*:/ || item ~ /^(source|target|type)[ \t]*:/) bad(deploy " " svc " uses long volume syntax")
                    src = item; sub(/:.*$/, "", src)
                    if (src ~ /^\/|^\.|^~|^\$/ || src ~ /\/|\\/) bad(deploy " " svc " has host/bind or invalid volume source: " item)
                    if (!(src in declared_vol)) bad(deploy " " svc " uses undeclared volume: " src)
                    if (item ~ /docker\.sock|dbus|wayland|X11|XDG_RUNTIME_DIR|HOME|\.\./) bad(deploy " " svc " forbidden volume: " item)
                    voluse[svc, src] = 1
                } else if (listkey == "ports") {
                    pval[svc, ++portn[svc]] = item
                    if (item ~ /0\.0\.0\.0/) bad(deploy " " svc " port binds 0.0.0.0: " item)
                    if (item !~ /\$\{[A-Z0-9_]+:-127\.0\.0\.1\}:/) bad(deploy " " svc " port is not localhost-default: " item)
                    if (item ~ /^[0-9]+:/) bad(deploy " " svc " port missing explicit host bind: " item)
                }
                continue
            }
            if (line ~ /^      - /) continue
            if (line ~ /^    / && listkey != "") listkey = ""
        }
    }
    if (ns == 0) bad(deploy " has no services")
    for (i = 1; i <= ns; i++) {
        s = order[i]
        if (!(s in image)) bad(deploy " " s " missing image")
        else if (image[s] ~ /:latest$/) bad(deploy " " s " uses :latest")
        if (!(s in build)) bad(deploy " " s " missing build")
        if (!(s in pull)) bad(deploy " " s " missing pull_policy")
        else if (pull[s] != "never") bad(deploy " " s " pull_policy must be never")
        if (!(s in initv) || initv[s] != "true") bad(deploy " " s " init must be true")
        if (!(s in ro) || ro[s] != "true") bad(deploy " " s " read_only must be true")
        if (!(s in userv) || userv[s] != "1000:1000") bad(deploy " " s " user must be 1000:1000")
        if (!(s in priv) || priv[s] != "false") bad(deploy " " s " privileged must be false")
        if (!(s in seopt)) bad(deploy " " s " missing no-new-privileges security_opt")
        if (!(s in capall)) bad(deploy " " s " missing cap_drop ALL")
        if (deploy == "comparison" && s == "harness") {
            if (s in grp) bad(deploy " harness must not have group_add")
        } else if (!(s in grp) || grp[s] != "1234") {
            bad(deploy " " s " must grant only supplementary gid 1234 for guest PAM shadow seed")
        }
        if (!(s in mem) || !(s in swap)) bad(deploy " " s " missing memory limits")
        else if (mem[s] != swap[s]) bad(deploy " " s " memswap_limit must equal mem_limit (zero extra swap)")
        if (!(s in pids)) bad(deploy " " s " missing pids_limit")
        else if (pids[s] + 0 > 256 || pids[s] + 0 < 1) bad(deploy " " s " pids_limit out of bounds: " pids[s])
        if (!(s in cpus)) bad(deploy " " s " missing cpus")
        else if (cpus[s] + 0 <= 0 || cpus[s] + 0 > 2.0) bad(deploy " " s " cpus out of bounds: " cpus[s])
        if (s in netmode && netmode[s] != "none") bad(deploy " " s " network_mode must be none when set")
        if ((deploy == "comparison" || deploy == "oracle" || deploy == "pikes") && (s in netmode) && netmode[s] == "host") bad(deploy " " s " network_mode host")
        if (s in portn) {
            if (deploy == "comparison") bad(deploy " " s " must not publish ports")
            if (portn[s] > 1) bad(deploy " " s " publishes more than one port")
        } else if (deploy != "comparison") {
            bad(deploy " " s " is missing the single localhost-default viewer port")
        }
        if (!(s in mem)) continue
        if (deploy == "oracle" && mem[s] != 17179869184) bad("oracle " s " mem_limit must be 17179869184")
        if (deploy == "pikes" && mem[s] != 17179869184) bad("pikes " s " mem_limit must be 17179869184")
        if (deploy == "comparison" && (s == "reference" || s == "candidate")) {
            if (mem[s] != 8589934592) bad("comparison " s " mem_limit must be 8589934592")
            if (s == "reference") agg += mem[s]
            if (s == "candidate") agg += mem[s]
        }
        if (deploy == "comparison" && s == "harness" && mem[s] != 536870912) bad("comparison harness mem_limit must be 536870912")
    }
    if (deploy == "comparison" && agg > 17179869184) bad("comparison aggregate reference+candidate memory exceeds 16 GiB")
    if (deploy == "oracle") { if (order[1] != "oracle") bad("oracle service name mismatch") }
    if (deploy == "pikes") { if (order[1] != "desktop") bad("pikes service name mismatch") }
    if (deploy == "comparison") {
        if (ns != 3) bad("comparison must have reference, candidate and harness services")
    }
    exit (bad_count ? 1 : 0)
}
AWK
}

for d in oracle comparison pikes; do
    if check_compose "$d" 2>"$TMP/compose-$d.err"; then
        pass "$d compose static security/isolation/resources contract"
    else
        cat "$TMP/compose-$d.err" >&2
        fail "$d compose static contract"
    fi
done

# --- compose images match independent deployment.lock tags -------------------
check_images() {
    d="$1"; shift
    cf="$DEPLOY/$d/compose.yaml"
    grep -E '^    image: ' "$cf" | sed 's/^    image: //' | LC_ALL=C sort > "$TMP/img-$d.actual"
    : > "$TMP/img-$d.expected"
    for tag in "$@"; do printf '%s\n' "$tag" >> "$TMP/img-$d.expected"; done
    LC_ALL=C sort -o "$TMP/img-$d.expected" "$TMP/img-$d.expected"
    if [ "$(cat "$TMP/img-$d.actual")" = "$(cat "$TMP/img-$d.expected")" ]; then
        pass "$d compose image tags match independent deployment.lock"
    else
        fail "$d compose image tags mismatch (expected: $(tr '\n' ' ' < "$TMP/img-$d.expected") actual: $(tr '\n' ' ' < "$TMP/img-$d.actual"))"
    fi
}
check_images oracle "$(lock_get "$DEPLOY/oracle/deployment.lock" image_tag)"
check_images pikes "$(lock_get "$DEPLOY/pikes/deployment.lock" image_tag)"
check_images comparison \
    "$(lock_get "$DEPLOY/comparison/deployment.lock" reference_image_tag)" \
    "$(lock_get "$DEPLOY/comparison/deployment.lock" candidate_image_tag)" \
    "$(lock_get "$DEPLOY/comparison/deployment.lock" harness_image_tag)"

# all image tags uniquely owned by one deployment
grep -hE '^(image_tag|reference_image_tag|candidate_image_tag|harness_image_tag)=' \
    "$DEPLOY"/*/deployment.lock | sed 's/^[^=]*=//' > "$TMP/all-tags"
if [ "$(sort "$TMP/all-tags" | uniq | wc -l)" -eq "$(wc -l < "$TMP/all-tags")" ]; then
    pass "all deployment image tags are distinct"
else
    fail "duplicate image tags across deployments"
fi
if grep -Eq ':latest$' "$TMP/all-tags"; then fail "unpinned :latest image tag"; else pass "no :latest image tags"; fi

# --- Pikes / candidate have no reference-compositor runtime dependency --------
check_no_reference_files() {
    label="$1"; shift
    hit=0
    for f in "$@"; do
        [ -f "$f" ] || continue
        # strip comments and exact allowed stock compatibility identifiers.
        sed -e 's/#.*$//' \
            -e 's/HYPRLAND_INSTANCE_SIGNATURE//g' \
            -e 's/XDG_CURRENT_DESKTOP=Hyprland//g' \
            -e 's/XDG_SESSION_DESKTOP=Hyprland//g' \
            -e 's/hyprland-xdg-terminals\.list//g' \
            -e 's/hyprland\.lua//g' \
            "$f" > "$TMP/scan"
        if grep -Eiq '(^|[^a-z0-9_-])hyprland([^a-z0-9_-]|$)|Hyprland|aquamarine|hyprutils|hyprlang|hyprwire|hyprcursor|hyprgraphics|hyprland-guiutils' "$TMP/scan"; then
            fail "$label has reference-compositor runtime token in ${f#$ROOT/}: $(grep -Ein 'hyprland|aquamarine|hyprutils|hyprlang|hyprwire|hyprcursor|hyprgraphics' "$TMP/scan" | head -n2 | tr '\n' ' ')"
            hit=1
        fi
    done
    if [ "$hit" = "0" ]; then
        pass "$label has no reference-compositor runtime dependency/binary/hidden instance"
    fi
}
check_no_reference_files "Pikes deployment" \
    "$DEPLOY/pikes/compose.yaml" "$DEPLOY/pikes/Dockerfile" "$DEPLOY/pikes/deployment.lock" \
    "$DEPLOY/pikes/packages.lock" "$DEPLOY/pikes/scripts"/*.sh
check_no_reference_files "comparison candidate" \
    "$DEPLOY/comparison/Dockerfile.candidate" "$DEPLOY/comparison/candidate-packages.lock" \
    "$DEPLOY/comparison/scripts/entrypoint-candidate.sh" \
    "$DEPLOY/comparison/scripts/guest-boot-candidate.sh" \
    "$DEPLOY/comparison/scripts/candidate-session.sh" \
    "$DEPLOY/comparison/scripts/workload.sh"
# reference deployments must actually pin and install Hyprland
for pair in "oracle:Dockerfile" "comparison:Dockerfile.reference"; do
    d="${pair%%:*}"; df="${pair#*:}"
    if sed 's/#.*$//' "$DEPLOY/$d/$df" | grep -Eq '(^|[[:space:]])hyprland([[:space:]\\]|$)' && \
            sed 's/#.*$//' "$DEPLOY/$d/$df" | grep -Eq 'pacman -Q hyprland'; then
        pass "$d reference image installs pinned Hyprland package"
    else
        fail "$d reference image does not install pinned Hyprland"
    fi
done

# --- Pikes specific non-dependency checks ------------------------------------
if grep -Eq 'HYPRLAND_VERSION|hyprland_version' "$DEPLOY/pikes/Dockerfile" "$DEPLOY/pikes/deployment.lock"; then
    fail "pikes deployment pins a reference compositor version"
else
    pass "pikes deployment has no reference compositor version pin"
fi
if grep -Eq 'deploy/(oracle|comparison)|pikes-oracle|pikes-comparison|pikes-lab-|/pikes/lab' \
        "$DEPLOY/pikes/compose.yaml" "$DEPLOY/pikes/Dockerfile" \
        "$DEPLOY/pikes/scripts/build-initramfs.sh" "$DEPLOY/pikes/scripts/entrypoint.sh" \
        "$DEPLOY/pikes/scripts/guest-boot.sh" "$DEPLOY/pikes/scripts/viewer-session.sh"; then
    fail "pikes deployment references oracle/comparison/lab paths"
else
    pass "pikes deployment runtime is standalone (build-context uses bounded lab build only)"
fi
if grep -Eq 'pikes-viewer|PIKES_VIEWER_BIND:-127\.0\.0\.1' "$DEPLOY/pikes/compose.yaml" && \
        grep -Eq 'PIKES_VIEWER_PORT:-5900' "$DEPLOY/pikes/compose.yaml"; then
    pass "pikes viewer publishes on localhost by default with explicit env override"
else
    fail "pikes viewer localhost-default binding contract missing"
fi

# --- cross-deployment independence -------------------------------------------
for d in oracle comparison pikes; do
    for other in oracle comparison pikes; do
        [ "$d" = "$other" ] && continue
        {
            awk -F= '/^(project_name|image_tag|reference_image_tag|candidate_image_tag|harness_image_tag)=/ {print $2}' "$DEPLOY/$other/deployment.lock"
            grep -E '^[[:space:]]+name: ' "$DEPLOY/$other/compose.yaml" | sed 's/.*name: //'
        } > "$TMP/tokens"
        while IFS= read -r token; do
            [ -n "$token" ] || continue
            if grep -RIl --exclude='*.md' --exclude-dir=context -- "$token" "$DEPLOY/$d" >/dev/null 2>&1; then
                fail "$d runtime files reference $other token '$token'"
            fi
        done < "$TMP/tokens"
    done
done
pass "cross-deployment independence token check complete"

# --- no Python in runtime files/locks ----------------------------------------
for d in oracle comparison pikes; do
    for pl in "$DEPLOY/$d"/*packages.lock; do
        [ -f "$pl" ] || continue
        grep -Eq '^python |^python3 ' "$pl" && fail "$d package lock contains Python ($pl)" || true
    done
    for f in "$DEPLOY/$d"/scripts/*.sh; do
        [ -f "$f" ] || continue
        sed 's/#.*$//' "$f" | grep -Eiq '\bpython3?\b' && fail "$d script uses Python: ${f#$ROOT/}" || true
    done
done
pass "no Python in deployment scripts or package locks"

# --- no forbidden host bind / host path tokens in compose --------------------
for d in oracle comparison pikes; do
    if grep -Eq 'docker\.sock|/run/user|/tmp/\.X11-unix|/dev/dri|/dev/input|/var/run/dbus|/run/dbus|WAYLAND_DISPLAY|\$HOME|~/' "$DEPLOY/$d/compose.yaml"; then
        fail "$d compose contains forbidden host path/socket/device token"
    else
        pass "$d compose contains no forbidden host mount/socket/device tokens"
    fi
done

# --- D257 desktop image correctness static contract ---------------------------
VP="$DEPLOY/pikes/scripts/viewer-session.sh"
VG="$DEPLOY/pikes/scripts/guest-boot.sh"
if [ -f "$DEPLOY/pikes/pam/omarchy-lock-password" ] \
        && grep -q 'pam_faillock.so preauth silent deny=10 unlock_time=120' "$DEPLOY/pikes/pam/omarchy-lock-password" \
        && grep -Eq '^-auth[[:space:]]+\[success=2 default=ignore\][[:space:]]+pam_systemd_home\.so' "$DEPLOY/pikes/pam/omarchy-lock-password" \
        && grep -q 'pam_unix.so try_first_pass nullok' "$DEPLOY/pikes/pam/omarchy-lock-password" \
        && grep -Eq '^account[[:space:]]+include[[:space:]]+system-local-login' "$DEPLOY/pikes/pam/omarchy-lock-password"; then
    pass "Pikes PAM lock-password config matches pinned omarchy-apply-lock directives"
else
    fail "Pikes PAM lock-password config missing or mismatched"
fi
if grep -q '^COPY pam/omarchy-lock-password /etc/pam.d/omarchy-lock-password$' "$DEPLOY/pikes/Dockerfile" \
        && grep -q '^ARG PIKES_DESKTOP_PASSWORD=' "$DEPLOY/pikes/Dockerfile" \
        && grep -q 'chpasswd' "$DEPLOY/pikes/Dockerfile"; then
    pass "Pikes image installs PAM lock config and sets the documented desktop password"
else
    fail "Pikes image missing lock PAM install or desktop password setup"
fi
if grep -Fq -- '--trusted-locker /usr/bin/quickshell' "$VP"; then
    pass "Pikes viewer admits allowlisted Quickshell as trusted locker"
else
    fail "Pikes viewer missing Quickshell trusted-locker allowlist"
fi
if grep -Eq '^[[:space:]]*/usr/bin/quickshell[[:space:]]|quickshell -n -p' "$VP"; then
    fail "Pikes viewer directly launches Quickshell bypassing stock launcher"
else
    pass "Pikes viewer does not directly launch Quickshell"
fi
if grep -Fq 'event startup_complete' "$VP" \
        && ! grep -Eq 'startup_callbacks.*-ge 3' "$VP"; then
    pass "Pikes viewer waits for the positive Lua startup_complete marker"
else
    fail "Pikes viewer startup barrier is not the positive startup_complete marker"
fi
if grep -Fq 'PIKES_DIAGNOSTIC_SAMPLER' "$VP" \
        && grep -Fq 'activity_sampler=disabled' "$VP" \
        && grep -Fq 'cpu_source=proc_stat_delta' "$VP" \
        && ! grep -Fq 'ps -eo' "$VP"; then
    pass "Pikes activity sampler is bounded, opt-in and instantaneous /proc based"
else
    fail "Pikes activity sampler contract missing or still uses ps lifetime sampling"
fi
if grep -Fq 'systemd-cat' "$VG" \
        && grep -Fq 'journald_absent' "$VG" \
        && grep -Fq 'fontconfig/fonts.conf' "$VG" \
        && grep -Fq 'result=FAIL reason=session_ready_timeout' "$VG" \
        && ! grep -Fq 'launcher_path=direct_quickshell_launch' "$VG"; then
    pass "Pikes guest boot has honest systemd-cat shim, font persistence and ready-gated result"
else
    fail "Pikes guest boot missing systemd-cat shim, font persistence or ready gating"
fi
if grep -Fq 'theme_colors="$theme_state/theme/colors.toml"' "$VP" \
        && grep -Fq 'theme_source=persisted' "$VP" \
        && grep -Fq -- '--theme "$theme_colors"' "$VP" \
        && grep -Fq 'font_seed=skipped font_persisted=yes' "$VG"; then
    pass "Pikes persisted theme/font preference paths are used without resetting"
else
    fail "Pikes persisted theme/font preference contract missing"
fi
if grep -Fq 'die "hypr_adapter_not_ready"' "$VP" \
        && grep -Fq 'die "lua_adapter_not_configured"' "$VP" \
        && grep -Fq 'die "lua_startup_timeout"' "$VP" \
        && grep -Fq 'die "shell_layers_not_ready"' "$VP" \
        && grep -Fq 'die "shell_not_running"' "$VP" \
        && grep -Fq 'die "terminal_not_mapped"' "$VP" \
        && grep -Fq 'status=ready' "$VP" \
        && grep -Fq 'session-ready' "$VP"; then
    pass "Pikes viewer fails closed before writing session-ready/result=RAN"
else
    fail "Pikes viewer fail-closed readiness contract missing"
fi

# --- D257 equivalence: comparison/oracle startup, session, assets, PAM -------
if [ "$(file_sha "$DEPLOY/pikes/packages.lock")" = "$(file_sha "$DEPLOY/comparison/candidate-packages.lock")" ]; then
    pass "Pikes and comparison candidate package locks are identical"
else
    fail "Pikes and comparison candidate package locks differ"
fi
if [ "$(file_sha "$DEPLOY/comparison/reference-packages.lock")" = "$(file_sha "$DEPLOY/oracle/packages.lock")" ]; then
    pass "comparison reference and oracle package locks are identical"
else
    fail "comparison reference and oracle package locks differ"
fi
for pk in socat qt6-imageformats inotify-tools omarchy-themes-backgrounds \
        fastfetch xdg-terminal-exec yyjson ttf-jetbrains-mono-nerd noto-fonts-emoji \
        pipewire pipewire-pulse wireplumber xdg-desktop-portal xdg-desktop-portal-gtk diffutils; do
    want="$(awk -v p="$pk" '$1 == p { print $0; exit }' "$DEPLOY/pikes/packages.lock")"
    if [ -z "$want" ]; then
        fail "pikes package lock missing required dependency $pk"
        continue
    fi
    for pl in "$DEPLOY/comparison/candidate-packages.lock" \
            "$DEPLOY/comparison/reference-packages.lock" "$DEPLOY/oracle/packages.lock"; do
        got="$(awk -v p="$pk" '$1 == p { print $0; exit }' "$pl")"
        if [ "$got" != "$want" ]; then
            fail "${pl#$ROOT/} required dependency $pk mismatch (expected '$want' got '$got')"
        fi
    done
done
pass "all package locks include the pinned session/font/theme/asset dependencies"
for pl in "$DEPLOY/comparison/reference-packages.lock" "$DEPLOY/oracle/packages.lock"; do
    grep -Eq '^cage ' "$pl" && fail "${pl#$ROOT/} unexpectedly contains cage viewer package" || true
done
pass "reference and oracle locks contain no Pikes/candidate cage viewer package"
for d in oracle comparison pikes; do
    grep -q '^\[omarchy\]' "$DEPLOY/$d/pacman.conf" \
        || fail "$d pacman.conf missing pinned stock Omarchy package repository"
done
pass "all deployments configure the pinned stock Omarchy package repository"

for d in oracle comparison; do
    pf="$DEPLOY/$d/pam/omarchy-lock-password"
    if [ -f "$pf" ] \
            && [ "$(file_sha "$DEPLOY/pikes/pam/omarchy-lock-password")" = "$(file_sha "$pf")" ] \
            && grep -q 'pam_faillock.so preauth silent deny=10 unlock_time=120' "$pf" \
            && grep -Eq '^-auth[[:space:]]+\[success=2 default=ignore\][[:space:]]+pam_systemd_home\.so' "$pf" \
            && grep -q 'pam_unix.so try_first_pass nullok' "$pf" \
            && grep -Eq '^account[[:space:]]+include[[:space:]]+system-local-login' "$pf"; then
        pass "$d PAM lock-password config matches pinned omarchy-apply-lock directives"
    else
        fail "$d PAM lock-password config missing or mismatched"
    fi
done
for pair in "comparison/Dockerfile.candidate" "comparison/Dockerfile.reference" "oracle/Dockerfile"; do
    df="$DEPLOY/$pair"
    if grep -q '^COPY pam/omarchy-lock-password /etc/pam.d/omarchy-lock-password$' "$df" \
            && grep -q '^ARG PIKES_DESKTOP_PASSWORD=' "$df" \
            && grep -q 'chpasswd' "$df" \
            && grep -q '/etc/pam.d/system-local-login' "$df"; then
        pass "$pair installs PAM lock config and sets the documented desktop password"
    else
        fail "$pair missing lock PAM install or desktop password setup"
    fi
done
for pair in "comparison/Dockerfile.reference" "oracle/Dockerfile"; do
    df="$DEPLOY/$pair"
    missing=""
    for pk in pipewire pipewire-pulse wireplumber xdg-desktop-portal xdg-desktop-portal-gtk \
            inotify-tools omarchy-themes-backgrounds qt6-imageformats fastfetch \
            xdg-terminal-exec yyjson socat ttf-jetbrains-mono-nerd noto-fonts-emoji; do
        grep -Eq "(^|[[:space:]\\\\])$pk([[:space:]\\\\]|$)" "$df" || missing="$missing $pk"
    done
    if [ -z "$missing" ]; then
        pass "$pair installs equivalent pinned session/font/theme/asset packages"
    else
        fail "$pair install list missing:$missing"
    fi
done

# Rendering condition symmetry: comparison candidate and reference apply the
# identical software-renderer QML patch; the oracle stays unmodified upstream.
if [ "$(file_sha "$DEPLOY/pikes/patches/software-renderer-effects.patch")" = \
        "$(file_sha "$DEPLOY/comparison/patches/software-renderer-effects.patch")" ]; then
    pass "comparison software-renderer patch is identical to the Pikes patch"
else
    fail "comparison software-renderer patch differs from Pikes"
fi
for df in Dockerfile.candidate Dockerfile.reference; do
    if grep -Fq 'COPY patches/software-renderer-effects.patch ' "$DEPLOY/comparison/$df" \
            && grep -Fq 'git -C /usr/share/omarchy apply /opt/pikes-comparison/patches/software-renderer-effects.patch' "$DEPLOY/comparison/$df"; then
        pass "comparison $df copies and applies the software-renderer QML patch"
    else
        fail "comparison $df missing software-renderer patch copy/apply"
    fi
done
if grep -Fqs 'software-renderer-effects.patch' "$DEPLOY/oracle/Dockerfile" "$DEPLOY/oracle/scripts"/*.sh \
        || [ -e "$DEPLOY/oracle/patches/software-renderer-effects.patch" ]; then
    fail "oracle must remain unmodified upstream without the software-renderer QML patch"
else
    pass "oracle remains unmodified upstream (no software-renderer QML patch applied)"
fi

# No /tmp session runtime directories anywhere in deployment scripts/Dockerfiles.
for f in $(find "$DEPLOY" -type f \( -name '*.sh' -o -name 'Dockerfile*' \) | LC_ALL=C sort); do
    [ "$f" = "$DEPLOY/validate.sh" ] && continue
    if sed 's/#.*$//' "$f" | grep -Eq '/tmp/(viewer-run|pikes-run|run)($|[^A-Za-z0-9_-])'; then
        fail "${f#$ROOT/} still uses a /tmp session runtime directory"
    fi
done
pass "no deployment script or Dockerfile uses /tmp/viewer-run, /tmp/pikes-run or /tmp/run"

for pair in \
    "pikes/scripts/guest-boot.sh:pikes guest boot" \
    "pikes/scripts/viewer-session.sh:Pikes viewer session" \
    "comparison/scripts/guest-boot-candidate.sh:comparison candidate guest boot" \
    "comparison/scripts/candidate-session.sh:comparison candidate session" \
    "comparison/scripts/guest-boot-reference.sh:comparison reference guest boot" \
    "oracle/scripts/guest-boot.sh:oracle guest boot"; do
    rel="${pair%%:*}"; label="${pair#*:}"; f="$DEPLOY/$rel"
    if grep -Fq '/run/user' "$f" && grep -Fq '700' "$f"; then
        pass "$label uses the per-user /run/user runtime 0700 layout"
    else
        fail "$label missing standard /run/user runtime 0700 layout"
    fi
done
for pair in \
    "pikes/scripts/guest-boot.sh:pikes guest boot" \
    "comparison/scripts/guest-boot-candidate.sh:comparison candidate guest boot" \
    "comparison/scripts/guest-boot-reference.sh:comparison reference guest boot" \
    "oracle/scripts/guest-boot.sh:oracle guest boot"; do
    rel="${pair%%:*}"; label="${pair#*:}"; f="$DEPLOY/$rel"
    if grep -Fq 'DESKTOP_UID=1000' "$f" && grep -Fq 'setpriv --reuid' "$f"; then
        pass "$label runs desktop processes as uid 1000 via setpriv"
    else
        fail "$label does not run desktop processes as uid 1000"
    fi
done

for pair in \
    "pikes/scripts/guest-boot.sh:pikes guest boot" \
    "comparison/scripts/guest-boot-candidate.sh:comparison candidate guest boot" \
    "comparison/scripts/guest-boot-reference.sh:comparison reference guest boot" \
    "oracle/scripts/guest-boot.sh:oracle guest boot"; do
    rel="${pair%%:*}"; label="${pair#*:}"; f="$DEPLOY/$rel"
    if grep -Fq 'mkdir -p /run/faillock' "$f" && grep -Fq 'chmod 700 /run/faillock' "$f" \
            && grep -Fq 'lock_faillock_dir=' "$f"; then
        pass "$label provides the root 0700 /run/faillock directory required by pinned pam_faillock"
    else
        fail "$label missing /run/faillock setup for pinned pam_faillock"
    fi
done

for pair in \
    "pikes/scripts/guest-boot.sh:pikes guest boot" \
    "comparison/scripts/guest-boot-candidate.sh:comparison candidate guest boot" \
    "comparison/scripts/guest-boot-reference.sh:comparison reference guest boot" \
    "oracle/scripts/guest-boot.sh:oracle guest boot"; do
    rel="${pair%%:*}"; label="${pair#*:}"; f="$DEPLOY/$rel"
    if grep -Fq '/opt/pikes-auth/shadow.seed' "$f" \
            && grep -Fq '/usr/bin/mount --bind /run/pikes-auth/shadow /etc/shadow' "$f" \
            && grep -Fq 'chmod 600 /run/pikes-auth/shadow' "$f" \
            && grep -Fq 'lock_shadow_bindmount=' "$f"; then
        pass "$label bind-mounts the root 0600 shadow seed so guest PAM can read the real shadow database"
    else
        fail "$label missing root-only shadow seed bind mount for PAM"
    fi
done
for pair in \
    "pikes/Dockerfile|pikes/compose.yaml:desktop" \
    "comparison/Dockerfile.reference|comparison/compose.yaml:reference" \
    "comparison/Dockerfile.candidate|comparison/compose.yaml:candidate" \
    "oracle/Dockerfile|oracle/compose.yaml:oracle"; do
    df_rel="${pair%%|*}"; rest="${pair#*|}"; service="${rest#*:}"; cf_rel="${rest%%:*}"
    df="$DEPLOY/$df_rel"; cf="$DEPLOY/$cf_rel"
    if grep -Fq '/opt/pikes-auth/shadow.seed' "$df" \
            && grep -Fq 'chown 0:1234 /opt/pikes-auth/shadow.seed' "$df" \
            && grep -Fq 'chmod 640 /opt/pikes-auth/shadow.seed' "$df" \
            && awk -v svc="$service" '
                $0 ~ /^  [a-z][a-z0-9_-]*:$/ { name=$1; sub(":$", "", name) }
                name == svc && /group_add:/ { ga=1; next }
                name == svc && ga && /- "1234"/ { found=1 }
                END { exit !found }
            ' "$cf" >/dev/null; then
        pass "$df_rel stages the shadow seed and $cf_rel grants container gid 1234 to $service"
    else
        fail "$df_rel/$cf_rel missing shadow seed or supplementary gid 1234 for $service"
    fi
done

check_session_services() {
    rel="$1"; label="$2"; f="$DEPLOY/$rel"
    missing=""
    for token in dbus-daemon DBUS_SESSION_BUS_ADDRESS pipewire wireplumber \
            pipewire-pulse dbus-update-activation-environment xdg-desktop-portal-gtk xdg-desktop-portal; do
        grep -Fq -- "$token" "$f" || missing="$missing $token"
    done
    if [ -z "$missing" ]; then
        pass "$label starts equivalent session services (D-Bus, PipeWire/WirePlumber/Pulse, portals, activation env)"
    else
        fail "$label missing session service tokens:$missing"
    fi
}
check_session_services "pikes/scripts/viewer-session.sh" "Pikes viewer session"
check_session_services "comparison/scripts/candidate-session.sh" "comparison candidate session"
check_session_services "comparison/scripts/guest-boot-reference.sh" "comparison reference guest"
check_session_services "oracle/scripts/guest-boot.sh" "oracle guest"

check_stock_assets() {
    rel="$1"; label="$2"; f="$DEPLOY/$rel"
    missing=""
    for token in 'omarchy-font-set' 'fontconfig/fonts.conf' 'font_seed=skipped font_persisted=yes' \
            'omarchy-theme-set-templates' 'theme_background=' 'omarchy.ttf' 'cp -an' \
            'systemd-cat' 'journald_absent' 'exec "$@"'; do
        grep -Fq -- "$token" "$f" || missing="$missing [$token]"
    done
    if [ -z "$missing" ]; then
        pass "$label seeds stock theme/background/font assets and installs the honest systemd-cat shim"
    else
        fail "$label missing stock asset/shim tokens:$missing"
    fi
}
check_stock_assets "pikes/scripts/guest-boot.sh" "pikes guest boot"
check_stock_assets "comparison/scripts/guest-boot-candidate.sh" "comparison candidate guest boot"
check_stock_assets "comparison/scripts/guest-boot-reference.sh" "comparison reference guest boot"
check_stock_assets "oracle/scripts/guest-boot.sh" "oracle guest boot"

# Stock shell launch path; no direct Quickshell invocation anywhere.
VC="$DEPLOY/comparison/scripts/candidate-session.sh"
VR="$DEPLOY/comparison/scripts/guest-boot-reference.sh"
VO="$DEPLOY/oracle/scripts/guest-boot.sh"
if grep -Fq 'omarchy-launch-shell' "$VC" \
        && grep -Fq 'role locker-launcher' "$VC" \
        && grep -Fq -- '--trusted-locker /usr/bin/quickshell' "$VC" \
        && grep -Fq 'event startup_complete' "$VC" \
        && grep -Fq -- '--session-bus-address' "$VC"; then
    pass "comparison candidate launches the stock omarchy-launch-shell path with marked role, positive startup barrier and Quickshell trusted-locker allowlist"
else
    fail "comparison candidate stock shell launch/startup/trusted-locker contract missing"
fi
if grep -Eq '^[[:space:]]*/usr/bin/quickshell[[:space:]]|quickshell -n -p' "$VC"; then
    fail "comparison candidate directly launches Quickshell"
else
    pass "comparison candidate has no direct Quickshell launch"
fi
for pair in "comparison/scripts/candidate-session.sh:comparison candidate session" \
        "comparison/scripts/guest-boot-reference.sh:comparison reference guest" \
        "oracle/scripts/guest-boot.sh:oracle guest"; do
    rel="${pair%%:*}"; label="${pair#*:}"; f="$DEPLOY/$rel"
    if grep -Fq 'die "hypr_adapter_not_ready"' "$f" || grep -Fq 'fail_guest "hyprland_not_ready"' "$f" || grep -Fq 'fail_guest "omarchy_launch_shell_failed"' "$f"; then
        pass "$label fails closed on critical readiness failures"
    else
        fail "$label fail-closed readiness contract missing"
    fi
done
for pair in "comparison/scripts/candidate-session.sh:comparison candidate session" \
        "comparison/scripts/guest-boot-reference.sh:comparison reference guest" \
        "oracle/scripts/guest-boot.sh:oracle guest"; do
    rel="${pair%%:*}"; label="${pair#*:}"; f="$DEPLOY/$rel"
    if grep -Fq 'omarchy-launch-shell' "$f" && \
            ! grep -Eq '^[[:space:]]*/usr/bin/quickshell[[:space:]]|quickshell -n -p' "$f"; then
        pass "$label uses the stock omarchy-launch-shell path without direct Quickshell launch"
    else
        fail "$label missing stock omarchy-launch-shell path or directly launches Quickshell"
    fi
done
if grep -Fq 'die "lua_adapter_not_configured"' "$VC" \
        && grep -Fq 'die "lua_startup_timeout"' "$VC" \
        && grep -Fq 'die "shell_layers_not_ready"' "$VC" \
        && grep -Fq 'die "shell_not_running"' "$VC" \
        && grep -Fq 'status=ready' "$VC" \
        && grep -Fq 'session-ready' "$VC"; then
    pass "comparison candidate fails closed before writing session-ready"
else
    fail "comparison candidate fail-closed readiness contract missing"
fi
if grep -Fq 'omarchy-launch-shell' "$VR" \
        && grep -Fq 'shell_not_running' "$VR" \
        && grep -Fq 'shell_layers_not_ready' "$VR" \
        && grep -Fq 'result=FAIL reason=' "$VR"; then
    pass "comparison reference fails closed on shell readiness and records honest launcher fallback"
else
    fail "comparison reference shell readiness/launcher contract missing"
fi
if grep -Fq 'omarchy-launch-shell' "$VO" \
        && grep -Fq 'shell_not_running' "$VO" \
        && grep -Fq 'shell_layers_not_ready' "$VO" \
        && grep -Fq 'reference_shell_patch=unmodified_upstream_oracle' "$VO"; then
    pass "oracle uses the stock launcher path, fails closed and labels the unmodified upstream shell"
else
    fail "oracle shell launch/readiness/unmodified contract missing"
fi

# --- summary ------------------------------------------------------------------
printf 'deploy-validate: PASS=%d FAIL=%d\n' "$PASS" "$FAIL"
if [ "$FAIL" -ne 0 ]; then
    printf 'deploy-validate: result=FAIL\n' >&2
    exit 1
fi
printf 'deploy-validate: result=PASS scope=static-only compose_runtime=NOT_RUN reason=bounded_lab_has_no_docker_socket\n'
