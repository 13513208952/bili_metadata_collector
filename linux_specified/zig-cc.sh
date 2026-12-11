#!/usr/bin/env bash
set -euo pipefail
args=()
for arg; do
    [[ "$arg" == "--target=x86_64-unknown-linux-gnu" ]] || args+=("$arg")
done
exec "${COLLECTOR_ZIG:-zig}" cc -target x86_64-linux-gnu.2.39 "${args[@]}"
