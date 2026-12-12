#!/bin/sh
# Rebuild and compare libm bit patterns on the host and in the reference runtime.
set -eu
here=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
out=${1:-"$here/../../target/conformance"}
mkdir -p "$out"
cc -O2 -fno-builtin -ffp-contract=off -o "$out/libm_probe" "$here/libm_probe.c" -lm
"$out/libm_probe" > "$out/libm-host.txt"
flatpak run --filesystem="$out" --command="$out/libm_probe" com.prusa3d.PrusaSlicer > "$out/libm-ref.txt"
diff -u "$out/libm-ref.txt" "$out/libm-host.txt"
