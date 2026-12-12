# Config value serialization oracle

`crates/slicer-config/tests/data/config_values.json` records 83 parse and
serialize cases from PrusaSlicer 2.9.7 `ConfigOption` objects, covering every
option type: floats, ints, strings, percents, float-or-percent, points,
booleans and enums, including `nil` handling.

The recording program is
`crates/slicer-config/tools/config_value_probe.cpp`. It reads
`key<TAB>input` lines, calls `deserialize` on a fresh option created from
`print_config_def`, then serializes the result. It is built against the
container build described in
[the oracle build note](2026-12-10-oracle-build.md).

`crates/slicer-config/src/float.rs` reproduces C++ `ostream` default float
formatting (precision 6, `%g`-style) and libstdc++ numeric-prefix parsing.
