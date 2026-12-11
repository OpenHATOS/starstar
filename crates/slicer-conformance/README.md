# starstar-slicer-conformance

Dev-only harness that defines "same G-code as PrusaSlicer 2.9.7" for the
native slicer. It is not a dependency of the API, CLI or GUI.

## Commands

All commands accept `--corpus <dir>` (default `crates/slicer-conformance/corpus`)
and `--filter <regex>` on the case id.

```sh
# Expand matrix.toml into manifest.toml; save missing flat INIs.
cargo run -p starstar-slicer-conformance -- expand

# Slice missing goldens with the pinned Flatpak (--force re-slices all).
cargo run --release -p starstar-slicer-conformance -- generate

# Re-slice core cases and compare hashes with the manifest.
cargo run --release -p starstar-slicer-conformance -- verify-reference [--sample N]

# Check the reference itself, or any candidate binary.
cargo run --release -p starstar-slicer-conformance -- check --candidate reference
cargo run --release -p starstar-slicer-conformance -- check --candidate /path/to/slicer
```

`check` accepts `--sections header,start_gcode,layers,end_gcode,stats,config`,
`--mask strict|no-estimates`, and `--format md|json`. It exits 0 only when every
selected case passes.

## Reference

PrusaSlicer 2.9.7 Flatpak `com.prusa3d.PrusaSlicer`, vendor bundle 2.5.16
(sha256 pinned in `corpus/datadir/vendor/PrusaResearch.ini`), in the hermetic
`corpus/datadir`. Flatpak updates are masked on the reference workstation.

Never point the Flatpak at `/tmp`: it has a private `/tmp`, so the output
silently appears nowhere. Use `target/conformance/` (the harness does).

## Re-baselining

A new PrusaSlicer or bundle version means regenerate every golden in one
commit:

```sh
cargo run --release -p starstar-slicer-conformance -- generate --force
cargo run --release -p starstar-slicer-conformance -- verify-reference
```

Core goldens are zstd level 19 under `corpus/golden/` and must stay within
25 MB; extended goldens live in `target/conformance/golden/`.
