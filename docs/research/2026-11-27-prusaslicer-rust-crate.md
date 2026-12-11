# Research: a Rust slicing crate based on PrusaSlicer

Date: 2026-11-27. Status: research only; nothing is built yet.

> **Update 2026-12-11:** the advice not to port the slicing engine is
> superseded by [the native slicer research](2026-12-10-native-slicer-characterization.md)
> and [design](../superpowers/specs/2026-12-10-starstar-slicer-design.md).
> The subprocess `slice` command and the thumbnail work described here
> are now the interim milestone I0 (CLI-only slicing; thumbnails in the
> CLI and API).

## Question

Can we copy parts of PrusaSlicer into a separate Rust crate that both the CLI
and the API use? The crate needs:

- basic slicing (model to G-code / `.bgcode`);
- printer and material (filament) profiles;
- rendered previews and thumbnails.

## Summary

- **Do not port the slicing engine.** It is about 132,000 lines of C++, and the
  printers' start G-code depends on PrusaSlicer's macro language and firmware
  checks. A "basic" Rust slicer would take months and make worse prints than
  PrusaSlicer.
- **Build a Rust crate for everything around the slicer:** profile
  resolution, binary G-code read/write, mesh loading and thumbnail rendering.
  It runs the PrusaSlicer CLI as a subprocess for the slicing step.
- **Thumbnails are the most urgent gap.** The PrusaSlicer CLI does not render
  G-code thumbnails, so printers show a blank preview for files sliced from an
  STL. A Rust renderer plus bgcode thumbnail insertion fixes this.
- **Licensing is not a blocker.** starstar and PrusaSlicer are both
  AGPL-3.0, so copying or translating code is allowed.

## What was examined

| Source | Version | Notes |
|---|---|---|
| [prusa3d/PrusaSlicer](https://github.com/prusa3d/PrusaSlicer) `master` | 3.0.0-alpha15, commit `a765244` (2026-11-24) | Shallow clone. The tree is reorganized into many `slic3r-*` modules. |
| [prusa3d/libbgcode](https://github.com/prusa3d/libbgcode) `master` | | Binary G-code library. |
| Installed PrusaSlicer | 2.9.7 (Flatpak `com.prusa3d.PrusaSlicer`) | Current stable. Its bundled profiles are in `share/PrusaSlicer/profiles/PrusaResearch.ini`. |
| `prints/cube-12mm/` | | Our MK4, MK4S and MINI test slices, made with 2.9.7. |
| `crates/api/src/library/parse.rs` | | Our current G-code and bgcode parser. |

### Size of the PrusaSlicer source (3.0 alpha)

Lines of C/C++ per top-level module under `src/`:

| Module | Lines | What it holds |
|---|---:|---|
| `libslic3r` | 132,079 | The slicing pipeline (see below) |
| `slic3r-shared` | 312,971 | App and business logic, including the config schema and presets (also bundled code) |
| `libseqarrange` | 32,016 | Sequential print arrangement |
| `slic3r-biz-algorithms` | 30,753 | Algorithms used by the app |
| `slic3r-domain` | 24,740 | Domain types, including presets |
| `slic3r-render` | 7,930 | OpenGL rendering |
| `libvgcode` | 7,530 | G-code preview viewer |
| `libpgcode` | 6,431 | G-code processing |
| `slic3r-app-cli` | 4,116 | The command-line app |

Largest files in `libslic3r`:

| File | Lines |
|---|---:|
| `GCode.cpp` | 4,267 |
| `Support/TreeSupport.cpp` | 3,670 |
| `PrintObject.cpp` | 3,445 |
| `Fill/FillRectilinear.cpp` | 3,128 |
| `TriangleMeshSlicer.cpp` | 2,674 |
| `Support/SupportMaterial.cpp` | 2,671 |
| `Fill/FillBase.cpp` | 2,531 |
| `Print.cpp` | 2,245 |
| `ShortestPath.cpp` | 2,137 |
| `Arachne/SkeletalTrapezoidation.cpp` | 2,103 |
| `PerimeterGenerator.cpp` | 1,646 |
| `GCode/CoolingBuffer.cpp` | 1,444 |

The config schema is in
`src/slic3r-shared/src/Slic3r/Biz/Config/Legacy/PrintConfig.cpp`: 6,516 lines
that define 573 options.

## Why we should not port the slicer

A minimum slicer that the MK4 and MINI accept must:

1. slice the mesh into layer polygons (`TriangleMeshSlicer`);
2. offset polygons for perimeters (Clipper, or Arachne for variable width);
3. find top and bottom surfaces and fill them, plus sparse infill;
4. plan travel moves, retraction and z-hop, and order the paths;
5. control fans and slow down short layers (`CoolingBuffer`);
6. expand the start and end G-code templates;
7. estimate print time for `M73` progress lines and the metadata the printer
   and PrusaLink show;
8. write binary G-code with the correct metadata blocks.

Item 6 is harder than it looks. The MK4 start G-code in 2.9.7 uses
PrusaSlicer's placeholder language, with expressions, ternaries, regex
matches and `{if}` blocks. This excerpt is from `[printer:*commonMK4*]`:

```text
M862.3 P "[printer_model]" ; printer model check
M862.1 P[nozzle_diameter] A{(filament_abrasive[0] ? 1 : 0)} F{(nozzle_high_flow[0] ? 1 : 0)} ; nozzle check
M555 X{(min(print_bed_max[0], first_layer_print_min[0] + 32) - 32)} Y{(max(0, first_layer_print_min[1]) - 4)} ...
M104 T0 S{((filament_notes[0]=~/.*MBL160.*/) ? 160 : ... (filament_type[0]=~/.*PET.*/) ? 175 : 170)}
{if filament_type[initial_extruder]=="FLEX"} ...
```

The firmware checks the `M862.x` lines (printer model and nozzle), so a Rust
implementation must match PrusaSlicer's output closely or the printer refuses
or warns about the file.

The Rust slicers we found are not mature enough to use:

- [Gladius Slicer](https://github.com/digitalfrost/gladiusslicer): an
  unfinished FDM slicer app (LGPL); its own README says the code should move
  into a library crate.
- [thdmaker](https://docs.rs/crate/thdmaker/latest) 0.0.4: claims 3MF/STL
  I/O, slicing and G-code output, but it is pre-1.0 and built on Bevy.
- [gen_gcode](https://docs.rs/crate/gen_gcode/0.1.0): only writes G-code.

**Conclusion:** keep PrusaSlicer as the slicing engine. If we want a native
slicer later, treat it as a separate project.

## Thumbnails: the CLI does not render them

In 3.0, `src/slic3r-app-cli/src/Slic3r/App/CLI/ProcessActions.cpp` defines
`CLIThumbnailImageGenerator`. It only copies thumbnail images that are already
in an input 3MF (`get_thumbnail_images_from_3mf`). For STL or STEP input it
returns no images. The GUI renders thumbnails with OpenGL
(`Slic3r/App/Plater/ThumbnailRenderer.cpp`), and the CLI has no such code.

We have already hit this. From `prints/cube-12mm/README.md`:

> The PrusaSlicer CLI does not render G-code thumbnails, so the MK4 screen
> showed a blank preview. The MK4 file has four thumbnail blocks added after
> slicing [...] inserted after the printer metadata block, with CRC32
> checksums. [...] The MK4S and MINI files still have no thumbnails.

The printer profile says which thumbnails to make. For the MK4 (2.9.7):

```ini
thumbnails = 16x16/QOI, 313x173/QOI, 480x240/QOI, 380x285/PNG
binary_gcode = 1
```

Encoding is in `src/libslic3r/src/libslic3r/GCode/Thumbnails.cpp`. It
compresses RGBA pixels to PNG (miniz), JPG (libjpeg) or QOI. The tags are
`thumbnail`, `thumbnail_JPG` and `thumbnail_QOI` (used in ASCII G-code).

## Binary G-code (`.bgcode`) format

libbgcode is about 4,100 lines (`core`, `binarize`, `convert`, plus a
`meatpack` encoder). The format is simple. This is the layout our parser in
`crates/api/src/library/parse.rs` already reads:

- **File header:** magic `GCDE`, `u32` version (1), `u16` checksum type
  (1 = CRC32).
- **Each block:** `u16` type, `u16` compression, `u32` uncompressed size, and a
  `u32` compressed size if compression is not 0. Then the block parameters,
  the data, and a CRC32.
  - Parameters for thumbnail blocks are 6 bytes: `u16` format, `u16` width,
    `u16` height. Other blocks have 2 bytes: `u16` encoding.
- **Block types:** 0 file metadata, 1 G-code, 2 slicer metadata, 3 printer
  metadata, 4 print metadata, 5 thumbnail.
- **Compression:** 0 none, 1 deflate, 2 Heatshrink 11/4, 3 Heatshrink 12/4.
- **G-code encoding:** 0 none, 1 MeatPack, 2 MeatPack with comments.
- **Thumbnail format:** 0 PNG, 1 JPG, 2 QOI.

Blocks in `prints/cube-12mm/cube-12mm.MK4.bgcode`:

| Block | Compression | Size (bytes, uncompressed) | Parameters |
|---|---|---:|---|
| file metadata | none | 66 | |
| printer metadata | none | 606 | |
| thumbnail | none | 799 | QOI 16x16 |
| thumbnail | none | 13,714 | QOI 313x173 |
| thumbnail | none | 21,930 | QOI 480x240 |
| thumbnail | none | 24,140 | PNG 380x285 |
| print metadata | deflate | 389 | |
| slicer metadata | deflate | 14,295 | |
| G-code (3 blocks) | Heatshrink 12/4 | | MeatPack with comments |

To insert thumbnails we only need to write new thumbnail blocks with CRC32s
after the printer metadata block. The G-code blocks stay unchanged, so we do
not need Heatshrink or MeatPack for this. To read or rewrite G-code we need
them: the [`heatshrink`](https://crates.io/crates/heatshrink) crate decodes
Heatshrink, and MeatPack is small enough to write ourselves.

## Profiles

### 2.9.x (stable): one INI bundle

`PrusaResearch.ini` in 2.9.7 is 1.5 MB with about 6,976 sections, 6,940 of
which are `[printer:...]`, `[print:...]` or `[filament:...]`. Examples:
`[printer:Original Prusa MK4 0.4 nozzle]` and
`[print:0.20mm SPEED @MK4IS 0.4]`.

How it works:

- `inherits = *common*; *other*` chains; sections named `*...*` are abstract
  bases that are not shown to users.
- `compatible_printers_condition` and `compatible_prints_condition` choose
  which print and filament presets go with a printer. They use the same
  expression language, for example
  `printer_notes=~/.*PRINTER_MODEL_MK4.*/ and nozzle_diameter[0]==0.4`.
- Values are strings, and G-code templates are stored with `\n` escapes.
- The result of resolving printer + print + filament is a flat config like
  `prints/cube-12mm/*.ini`. `prusa-slicer --load` can read that file.

The user's own presets are in the PrusaSlicer config directory
(`~/.var/app/com.prusa3d.PrusaSlicer/config/PrusaSlicer/` for the Flatpak),
under `printer/`, `print/`, `filament/` and `physical_printer/`, in the same
INI format.

### 3.0 (alpha): YAML, one file per preset

`resources/presets/prusa-research-fff/PrusaResearch/` has 326
`preset-*.yaml` files plus `vendor.yaml` (1,220 lines). There are files for
printers (`preset-printer-mk4.yaml`, `preset-printer-mini.yaml`), print
settings (`preset-print-mk4.yaml`, 2,083 lines), filaments
(`preset-filament-PLA-Prusament-PLA.yaml`) and a new tool kind
(`preset-tool-mk4.yaml`).

Presets have `inherits` lists and nested `variants` with conditions:

```yaml
kind: print
id: '*common MK4*'
variants:
- condition: printer.base_model == "MK4"
  values:
    travel_max_lift: 1.5
  variants:
  - condition: tool.nozzle_diameter == 0.4
    values:
      max_layer_height: 0.30
      retract_length: 0.7
```

```yaml
kind: filament
name: Prusament PLA
condition: printer.base_model=~/(COREONE|MK4|MK3.5|MK2|XL|MK3|MK2.5|MINI|COREONE_INDX)/
inherits:
- '*PLA*'
- '*sheets_Prusament_PLA*'
values:
  first_layer_temperature: 215
  filament_max_volumetric_speed: 15
```

The evaluator is in `src/slic3r-shared/src/Slic3r/Biz/Preset/`
(`PresetEvaluator.cpp`, 780 lines; `PresetCollectionEvaluator.cpp`, 616
lines).

**Recommendation:** support the 2.9 INI bundle first, because that is what
users and our prints use today. Define a `ResolvedConfig` type (a flat
key-to-string map) that a future YAML loader can also produce.

## Proposed crate: `crates/slicer` (`starstar-slicer`)

A library that both `starstar-cli` and `starstar-api` depend on. It is pure
Rust; only `slice` starts an external program.

| Module | Does | Crates |
|---|---|---|
| `profiles` | Load the INI bundle and user presets, resolve `inherits`, evaluate compatibility conditions, list presets that work with a printer, and output a flat config | `serde`, a small hand-written expression parser |
| `slice` | Write the flat config to a temp file, run `prusa-slicer --load <flat.ini> --export-gcode --binary-gcode -o <out> <model>`, collect errors and estimates | `tokio::process`, `tempfile` |
| `bgcode` | Read and write blocks, validate CRC32, read metadata, insert or replace thumbnails. Moves the parser from `crates/api/src/library/parse.rs` | `crc32fast`, `flate2`, `heatshrink` (to read G-code) |
| `mesh` | Load STL and 3MF into one triangle mesh type; bounding box, centering | `stl_io`, `threemf` or `lib3mf` |
| `render` | CPU rasterizer: z-buffer, fixed isometric camera, simple shading, framed to the bounding box. Outputs RGBA at each requested size | none (or `glam` for math) |
| `thumbnail` | Read the `thumbnails` key, render each size, encode PNG/QOI/JPG | `image` (already used by the API, with `png`, `qoi`, `jpeg`) |

Why a CPU renderer: the runtime image is `debian:trixie-slim` with no GPU
and no display, and thumbnails are at most 480x240. A plain z-buffer
rasterizer is a few hundred lines and is fast enough at these sizes. It needs
no headless OpenGL/EGL or `wgpu` software adapter in the container.

Sketch of the public API (illustrative):

```rust
let bundle = profiles::Bundle::load(bundle_path, user_dir)?;
let printer = bundle.printer("Original Prusa MK4 0.4 nozzle")?;
let config = bundle.resolve(&printer, "0.20mm SPEED @MK4IS 0.4", "Prusament PLA @PGIS")?;

let mesh = mesh::load("part.stl")?;
let out = slice::run(&prusaslicer, &config, "part.stl", "part.bgcode").await?;

let thumbs = thumbnail::render_all(&mesh, &config.thumbnail_specs()?)?;
bgcode::insert_thumbnails("part.bgcode", &thumbs)?;
```

### Product uses

- `starstar part slice <part> --printer mk4 --print ... --filament ...`
  (CLI), with matching API and MCP endpoints.
- Fill in missing thumbnails on files already in the library (for example
  the MK4S and MINI cube files).
- Use the same renderer for part preview images, so the library has a
  picture even when no one uploads one.
- List profiles in the web UI and to MCP clients.

Following `AGENTS.md`, update `skills/starstar/` when these commands and
tools are added.

## Risks and open questions

1. **How to ship PrusaSlicer to the API.** The container needs a PrusaSlicer
   CLI. The options are to install it in the runtime image (large: the
   binary needs the GUI libraries), to run a sidecar container with a small
   job interface, or to use the AppImage. Not checked yet: which PrusaSlicer
   version Debian trixie packages, and if it can run headless.
2. **Pin the PrusaSlicer version.** The flat-config keys and CLI flags change
   between versions (2.9 compared with 3.0). Pin one version, test against
   it, and record the version in the slice metadata.
3. **Where the profile bundle comes from.** Copy it from the installed
   PrusaSlicer, download it from Prusa's preset repository, or ship it with
   the image. The 2.9 bundle and the 3.0 YAML do not have the same structure.
4. **The condition language.** We need enough of it to choose compatible
   presets (`and`, `or`, `not`, `==`, `!=`, `<`, `>`, `=~` regex, indexed
   options such as `nozzle_diameter[0]`). We do not need the full template
   language, because PrusaSlicer expands the G-code templates.
5. **STEP input.** PrusaSlicer can slice STEP directly, but our renderer needs
   a mesh. See [the web viewer research](2026-11-27-web-model-viewer.md) for
   STEP tessellation options.
6. **Resource limits.** Slicing uses a lot of CPU. The API needs a job queue,
   a timeout and a limit on how many slices run at once.

## Suggested order of work

1. `bgcode`: move the parser from the API and add thumbnail insertion.
2. `mesh` + `render` + `thumbnail`: STL to thumbnails. Test on the MK4S and
   MINI cube files, and compare with the manual MK4 thumbnails.
3. `profiles`: resolve the 2.9 bundle; check our result against
   `prints/cube-12mm/*.ini`.
4. `slice`: run the PrusaSlicer CLI; add the CLI command, API endpoint and
   MCP tool; update the skill.
5. Web viewer (separate document).

## Sources

- [prusa3d/PrusaSlicer](https://github.com/prusa3d/PrusaSlicer) and
  [prusa3d/libbgcode](https://github.com/prusa3d/libbgcode) source code.
- [Gladius Slicer](https://github.com/digitalfrost/gladiusslicer),
  [thdmaker](https://docs.rs/crate/thdmaker/latest),
  [gen_gcode](https://docs.rs/crate/gen_gcode/0.1.0).
- [threemf](https://docs.rs/threemf), [lib3mf](https://docs.rs/crate/lib3mf/latest).
