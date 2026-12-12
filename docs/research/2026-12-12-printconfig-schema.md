# Print configuration schema dump

`crates/slicer-config/data/schema.json` is the definition table of
`print_config_def` from the pinned PrusaSlicer 2.9.7 sources. It has 547
options, including defaults, enum values, CLI keys and GUI types.

The dump program is `crates/slicer-config/tools/schema_dump.cpp`. It is built
against the container build described in
[the oracle build note](2026-12-10-oracle-build.md):

```sh
g++ -std=gnu++17 -O2 $INC -o /build/schema_dump /build/schema_dump.cpp \
  -Wl,--start-group /build/src/libslic3r/liblibslic3r.a \
  /build/src/libslic3r/liblibslic3r_cgal.a ... -Wl,--end-group ...
/build/schema_dump /build/schema.json
```

The output is committed unchanged. The Rust schema loader parses it on first
use and validates that keys are unique.
