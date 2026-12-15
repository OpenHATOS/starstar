# Oracle build for PrusaSlicer 2.9.7 geometry kernels

Status: working (2026-12-12). A Linux oracle binary can be built from the
pinned PrusaSlicer 2.9.7 sources without the Flatpak GUI. It links the
`libslic3r` static libraries and answers JSON requests on stdin.

## What is recorded already

`crates/slicer-conformance/corpus/oracle/kernels.json`, `mesh-kernels.json.zst`,
and `fill-kernels.json` contain request and response pairs for:

- Clipper offsets (outward, inward, zero, miter limit, miter vs round join),
- Clipper boolean operations (union, intersection, difference, touching),
- mesh slicing at mid-height, exact top, exact bottom, and EvenOdd mode (`kernels.json`),
- `admesh_repair` and `slice_model` across all 22 corpus models (`mesh-kernels.json.zst`),
- Boost.Polygon Voronoi cells (square and collinear inputs),
- `std::sort` ordering (including tied and negative keys), `std::nth_element` records, and `std::unordered_map` (`libstdc++` `_Hashtable`) bucket counts and iteration order,
- Arachne walls (square and thin region), including junction widths and inner contours,
- all 20 fill patterns, plus variable-width concentric fill.

`corpus/oracle/libm.json` contains the separate libm parity probe.

## Toolchain note (Debian trixie GCC vs Flatpak runtime)

The kernel oracle is built with Debian trixie's GCC (`gcc`/`g++` 14) rather
than the Flathub Flatpak toolchain. This is acceptable for bit-exact oracle
comparison because:

- the Flathub PrusaSlicer 2.9.7 build uses neither FMA (`-mfma` /
  `-ffp-contract=fast`) nor `-ffast-math` (checked in #14),
- the oracle build uses matching IEEE-754 arithmetic without `-ffast-math`
  or `target-cpu=native`, and
- the `libm` parity probe (`libm.json`, which verified host glibc 2.44 against
  the Flatpak glibc 2.42 reference; the `debian:trixie-slim` container's
  `libm` itself has not been probed separately) and `libstdc++`
  container/algorithm records (`kernels.json`) match the reference runtime.

## Build outline

Container: `debian:trixie-slim` on `linux/amd64`, source at `/src`, build at
`/build`.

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

5. Compile the committed wrapper against the built archives:

   ```sh
   bash crates/slicer-conformance/oracle/build-oracle.sh \
     crates/slicer-conformance/oracle/oracle.cpp /build/oracle
   ```

   Paths in the script refer to the Debian container layout above. Install the
   pinned NanoSVG headers under `/usr/local/include/nanosvg`, or set
   `NANOSVG_INCLUDE` to their parent directory.

The resulting `oracle` runs on the recorded requests:

```sh
printf '%s\n' '{"fn":"sort","items":[{"key":1,"id":2}]}' | /build/oracle
```

## Wall and fill requests

`arachne_walls` accepts `polygons` in millimetres, plus optional `width`,
`inner_width`, `walls`, `inset`, and `layer_height`. Its response has scaled
junction positions and widths, wall metadata, and the scaled inner contour.

`fill_pattern` accepts a pattern name, a contour and optional holes in
millimetres, spacing, density as a fraction, angle in radians, Z and layer ID.
It returns paths in scaled coordinates. Adaptive and support cubic also need a
`mesh` with `vertices` and triangle `indices`; support cubic may provide
`overhangs` as vertices grouped in triangles. Lightning uses the supplied mesh
and layer ID to prepare a complete print object; its paths are in that object's
centered coordinates. `use_arachne` selects thick concentric paths; use
`density: 1.0` and `dont_adjust: false` to exercise Arachne generation.

Install `jq` in the environment where replay runs. Replay both recordings
against a built oracle with:

```sh
bash crates/slicer-conformance/oracle/check-kernels.sh /build/oracle
```
