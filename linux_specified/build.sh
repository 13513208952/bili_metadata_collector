#!/usr/bin/env bash
set -euo pipefail
cd -- "$(dirname -- "$0")/.."
root=$PWD
export CARGO_HOME="$root/tmp/cargo-home" CARGO_TARGET_DIR="$root/tmp/build" TMPDIR="$root/tmp/scratch"
export TMP="$TMPDIR" TEMP="$TMPDIR"
mkdir -p -- "$CARGO_HOME" "$CARGO_TARGET_DIR" "$TMPDIR" release/linux
if [[ -z "${COLLECTOR_ZIG:-}" && -x "$root/tmp/toolchain/linux/zig-x86_64-linux-0.14.1/zig" ]]; then
    export COLLECTOR_ZIG="$root/tmp/toolchain/linux/zig-x86_64-linux-0.14.1/zig"
fi
if [[ -n "${COLLECTOR_ZIG:-}" ]] || command -v zig >/dev/null; then
    export CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER="$root/linux_specified/zig-cc.sh"
    export CC_x86_64_unknown_linux_gnu="$CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER"
    export ZIG_GLOBAL_CACHE_DIR="$root/tmp/zig-cache/global" ZIG_LOCAL_CACHE_DIR="$root/tmp/zig-cache/local"
fi
cargo build --locked --release --target x86_64-unknown-linux-gnu --bin collector
cargo build --locked --release --target x86_64-unknown-linux-gnu --features gui --bin collector-gui
build="$CARGO_TARGET_DIR/x86_64-unknown-linux-gnu/release"
for bin in collector collector-gui; do
    glibc=$(readelf --version-info "$build/$bin" | grep -oE 'GLIBC_[0-9.]+' | sort -Vu | tail -1)
    if [[ $(printf '%s\n' "$glibc" GLIBC_2.39 | sort -Vu | tail -1) != GLIBC_2.39 ]]; then
        printf '%s requires %s; install Zig to build for Ubuntu 24.04\n' "$bin" "$glibc" >&2
        exit 1
    fi
done
install -m755 "$build/collector" "$build/collector-gui" release/linux/
