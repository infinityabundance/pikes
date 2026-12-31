#!/bin/sh
# Builds the pinned Pikes release binaries for the independent comparison
# candidate image inside the bounded Docker lab, never on the host. Output is
# written to deploy/comparison/context/bin and context/context.lock; these
# generated files are gitignored. The candidate image assembly verifies the
# recorded SHA-256 values. The reference image does not use this context.
set -eu

HERE="$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)"
DEPLOY_DIR="$(CDPATH= cd -- "$HERE/.." && pwd)"
ROOT="$(CDPATH= cd -- "$DEPLOY_DIR/../.." && pwd)"
cd "$ROOT"

log="$(mktemp)"
trap 'rm -f "$log"' EXIT
if ! ./lab/run shell -- sh -c '
    set -eu
    cargo build --locked --offline --release --features nested-presenter \
        -j "${CARGO_BUILD_JOBS:-2}" \
        --bin pikes --bin pikes-compat-lua --bin pikes-compat-hypr
    mkdir -p /lab/out/bin
    for b in pikes pikes-compat-lua pikes-compat-hypr; do
        cp "/lab/target/release/$b" "/lab/out/bin/$b"
        chmod 755 "/lab/out/bin/$b"
    done
    {
        printf "features=nested-presenter\n"
        for b in pikes pikes-compat-lua pikes-compat-hypr; do
            printf "%s_sha256=%s\n" "$b" "$(sha256sum "/lab/out/bin/$b" | cut -c1-64)"
        done
        printf "cargo_lock_sha256=%s\n" "$(sha256sum /pikes/Cargo.lock | cut -c1-64)"
        printf "rust_version=%s\n" "$(rustc --version | cut -d" " -f2)"
    } > /lab/out/context.lock
' >"$log" 2>&1; then
    cat "$log" >&2
    exit 1
fi

art="$(grep '^lab: artifacts=' "$log" | tail -n1 | sed 's/^lab: artifacts=//')"
[ -n "$art" ] || { cat "$log" >&2; echo "build-context: artifact directory not reported" >&2; exit 1; }
[ -s "$art/context.lock" ] || { cat "$log" >&2; echo "build-context: context.lock missing" >&2; exit 1; }
mkdir -p "$DEPLOY_DIR/context/bin"
for b in pikes pikes-compat-lua pikes-compat-hypr; do
    [ -x "$art/bin/$b" ] || { echo "build-context: missing binary $b" >&2; exit 1; }
    cp "$art/bin/$b" "$DEPLOY_DIR/context/bin/$b"
    chmod 755 "$DEPLOY_DIR/context/bin/$b"
done
cp "$art/context.lock" "$DEPLOY_DIR/context/context.lock"
echo "build-context: staged $(awk -F= '$1 ~ /_sha256$/ { n++ } END { print n " hashes" }' "$DEPLOY_DIR/context/context.lock") in $DEPLOY_DIR/context"
