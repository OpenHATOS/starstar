# Oracle build for PrusaSlicer 2.9.7 geometry kernels

Status: working (2026-12-12). A Linux oracle binary can be built from the
pinned PrusaSlicer 2.9.7 sources without the Flatpak GUI. It links the
`libslic3r` static libraries and answers JSON requests on stdin.

## What is recorded already

`crates/slicer-conformance/corpus/oracle/kernels.json` contains request and
response pairs for:

- Clipper offsets (outward, inward, zero, miter limit, miter vs round join),
- Clipper boolean operations (union, intersection, difference, touching),
- mesh slicing at mid-height, exact top, exact bottom, and EvenOdd mode,
- Boost.Polygon Voronoi cells (square and collinear inputs),
- `std::sort` ordering with tied and negative keys.

`corpus/oracle/libm.json` contains the separate libm parity probe.

## Build outline

Container: `debian:trixie-slim`, source at `/src`, build at `/build`.

1. Install build tools plus the system libraries PrusaSlicer 2.9.7 uses.
   GUI is off, STEP is off, tests are off.
2. Build and install three dependencies that PrusaSlicer expects from its
   `deps/` download cache:
   - `libbgcode` at commit `167c8e19` (`LibBGCode.cmake`),
   - `nanosvg` at commit `abcd277e` (the FLTK fork),
   - CGAL 5.6.2, header package from upstream.
3. Provide `IlmBaseConfig.cmake` and `Z3Config.cmake` shims because Debian
   ships Imath 3 without the `IlmBase::Half` target and Z3 without a CMake
   config.
4. Configure PrusaSlicer with:

   ```sh
   cmake -S /src -B /build -G Ninja \
     -DCMAKE_BUILD_TYPE=Release \
     -DSLIC3R_GUI=OFF -DSLIC3R_BUILD_TESTS=OFF \
     -DSLIC3R_ENABLE_FORMAT_STEP=OFF \
     -DSLIC3R_ASAN=OFF \
     -DIlmBase_DIR=/tmp/ilmbase -DZ3_DIR=/tmp/z3
   cmake --build /build -j 8
   ```

5. Compile the oracle wrapper against the built archives and link the same
   libraries as `src/prusa-slicer`. The wrapper is `build/oracle.cpp`; it is
   deliberately not committed because it is only a recording tool.

The resulting `oracle` runs on the recorded requests:

```sh
printf '%s\n' '{"fn":"sort","items":[{"key":1,"id":2}]}' | /build/oracle
```

## Known gaps

Arachne wall generation and fill generation need a configured `PrintObject`
and are not exposed by the wrapper yet. Their oracle records will be added
with the milestone that first needs them.
