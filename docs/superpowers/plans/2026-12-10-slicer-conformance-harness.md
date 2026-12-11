# Slicer Conformance Harness (Milestone 0) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Build the characterization harness and fixture corpus that define "same G-code as PrusaSlicer 2.9.7", before any slicer code is written.

**Architecture:** A new dev-only crate `starstar-slicer-conformance` (`crates/slicer-conformance`). It holds a pinned hermetic PrusaSlicer datadir, procedural and upstream test models, a suite matrix that expands into a manifest of cases, a runner for the reference (Flatpak) and for any candidate binary with the same PrusaSlicer-style arguments, a normalizer, a section splitter, and a first-divergence diff. A `starstar-conformance` binary drives `expand`, `generate`, `verify-reference` and `check` (which writes the report).

**Tech Stack:** Rust 2024 (workspace), `clap`, `serde`, `toml` (new), `zstd` (new), `regex` (new), `sha2`, `hex`, `thiserror`, `tempfile`; PrusaSlicer 2.9.7 Flatpak as the reference.

**Spec:** `docs/superpowers/specs/2026-12-10-starstar-slicer-design.md` (read it with this plan; the spec's wording wins). Evidence: `docs/research/2026-12-10-native-slicer-characterization.md`.

## Global Constraints

- Work on `main`, commit after each task, do not push (AGENTS.md). Commits end with `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.
- Reference: Flatpak `com.prusa3d.PrusaSlicer`, version line must start with `PrusaSlicer-2.9.7`; run as `flatpak run --filesystem=<dir>... --command=prusa-slicer com.prusa3d.PrusaSlicer <args>`.
- Vendor bundle: `PrusaResearch.ini` `config_version = 2.5.16`, sha256 `9ec670360fbd7610370f903b7bc1bac567ae8224ba343e7e51f5585bb41d30e6`, copied from `~/.var/app/com.prusa3d.PrusaSlicer/config/PrusaSlicer/vendor/PrusaResearch.ini`.
- Work directories must be **outside `/tmp`** (the Flatpak has a private `/tmp`): use `target/conformance/`.
- Every generated case is ASCII: always pass `--binary-gcode=0` (the `binary` suite is milestone 9).
- Normalization masks line 1 only (Strict). `NoEstimates` additionally masks `M73` lines and the four `; estimated ... time` lines. Nothing else is ever masked.
- Byte preservation: normalization and splitting keep line endings and the trailing newline exactly.
- Committed goldens (`core` tier, zstd level 19) must total ≤ 25 MB.
- The crate is `publish = false` and is not a dependency of `api`, `cli` or `gui`.
- Verification before each commit: `cargo fmt --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`. Tests that need the Flatpak are `#[ignore = "needs PrusaSlicer 2.9.7 flatpak"]` and run with `cargo test -p starstar-slicer-conformance -- --ignored`.

## Review Focus

1. **Output written into the Flatpak's private `/tmp`:** PrusaSlicer prints "Slicing result exported" and exits 0, but no file appears. The runner must check that the output exists and is non-empty, and name the likely cause in the error. Test in Task 6.
2. **Unknown or incompatible preset:** the reference exits 1. The runner must return an error that includes the reference's stderr, and `generate` must go on with the other cases and list the failures. Tests in Tasks 6 and 7.
3. **Preset names with `&`, `+`, `@`, spaces** (`Original Prusa MINI & MINI+`): case ids and golden file names must be valid, stable and unique. Test in Task 4.
4. **Candidate with fewer or more layers than the golden:** the diff reports the first missing or extra layer, with no panic and no out-of-range index. Test in Task 3.
5. **CRLF or no trailing newline in candidate output:** counts as a divergence at the right line; the normalizer must not hide it. Tests in Tasks 1 and 3.

---

## File structure

```
crates/slicer-conformance/
  Cargo.toml
  README.md                       how to generate, check, re-baseline
  src/lib.rs                      module exports
  src/normalize.rs                MaskLevel, normalize()
  src/sections.rs                 SectionId, Sections, split()
  src/diff.rs                     Divergence, Scope, first_divergence()
  src/manifest.rs                 Manifest, Reference, Case, EntryMode, Gate, Tier
  src/matrix.rs                   Matrix, Suite, ProfileCatalog, expand()
  src/models.rs                   procedural binary STL primitives
  src/invocation.rs               Case -> Invocation (args, files)
  src/runner.rs                   Candidate trait, ReferenceSlicer, CommandCandidate
  src/golden.rs                   GoldenStore (zst for core, cache for others)
  src/check.rs                    check_case(), CaseResult, Report
  src/bin/starstar-conformance.rs CLI
  corpus/datadir/PrusaSlicer.ini
  corpus/datadir/vendor/PrusaResearch.ini
  corpus/models/*.stl, *.obj      generated primitives + upstream tests/data + cube-12mm
  corpus/placeholder/*.txt        start_gcode expressions
  corpus/flat/*.ini               --save output, line 1 masked
  corpus/matrix.toml              suites
  corpus/manifest.toml            expanded cases with sha256
  corpus/golden/*.gcode.zst       core-tier goldens
  tests/fixtures/*.gcode          small hand-made G-code for unit tests
  tests/reference.rs              #[ignore] tests against the Flatpak
```

Modify: `Cargo.toml` (workspace member, new workspace deps), `.gitignore` (`target/` is already ignored; nothing to add if so), `docs/README.md` (index links).

---

### Task 1: Crate scaffold and normalizer

**Files:**
- Create: `crates/slicer-conformance/Cargo.toml`, `src/lib.rs`, `src/normalize.rs`
- Modify: `Cargo.toml` (add member `crates/slicer-conformance`; workspace deps `toml = "0.9"`, `zstd = "0.13"`, `regex = "1"`, `hex = "0.4"`)

**Interfaces:**
- Produces: `pub enum MaskLevel { Strict, NoEstimates }`; `pub fn normalize(gcode: &[u8], level: MaskLevel) -> Result<Vec<u8>, NormalizeError>`; `pub enum NormalizeError { MissingGeneratorLine }`; `pub const MASKED_LINE1: &str = "; generated by <masked>";`

- [ ] **Step 1: Write the failing tests** in `src/normalize.rs`:

```rust
#[test] fn strict_masks_only_line_one() {
    let a = b"; generated by PrusaSlicer 2.9.7 on 2026-12-10 at 20:43:00 UTC\nG1 X1\nM73 P0 R8\n";
    let b = b"; generated by starstar-slicer 0.1.0 (PrusaSlicer 2.9.7 compatible) on 2026-12-11 at 01:02:03 UTC\nG1 X1\nM73 P0 R8\n";
    assert_eq!(normalize(a, MaskLevel::Strict).unwrap(), normalize(b, MaskLevel::Strict).unwrap());
    assert_eq!(normalize(a, MaskLevel::Strict).unwrap(), b"; generated by <masked>\nG1 X1\nM73 P0 R8\n");
}
#[test] fn no_estimates_masks_m73_and_time_lines() {
    let a = b"; generated by X on 2026-12-10 at 20:43:00 UTC\nM73 P0 R8\nM73 Q0 S9\n; estimated printing time (normal mode) = 8m 57s\n; filament used [g] = 1.11\n";
    assert_eq!(normalize(a, MaskLevel::NoEstimates).unwrap(),
        b"; generated by <masked>\nM73 <masked>\nM73 <masked>\n; estimated printing time (normal mode) = <masked>\n; filament used [g] = 1.11\n");
}
#[test] fn keeps_crlf_and_missing_trailing_newline() {
    let a = b"; generated by X on 2026-12-10 at 20:43:00 UTC\r\nG1 X1";
    assert_eq!(normalize(a, MaskLevel::Strict).unwrap(), b"; generated by <masked>\r\nG1 X1");
}
#[test] fn rejects_missing_generator_line() {
    assert!(matches!(normalize(b"G1 X1\n", MaskLevel::Strict), Err(NormalizeError::MissingGeneratorLine)));
}
```

- [ ] **Step 2: Run** `cargo test -p starstar-slicer-conformance normalize` — expected: FAIL (not defined).
- [ ] **Step 3: Implement** `normalize` in `src/normalize.rs`. Line 1 must match `^; generated by .+ on \d{4}-\d{2}-\d{2} at \d{2}:\d{2}:\d{2} UTC$` (before its `\r?\n`). `NoEstimates` replaces any line starting `M73 ` with `M73 <masked>` and the value after ` = ` on the four lines starting `; estimated printing time (` / `; estimated first layer printing time (`. Split on `\n` and keep each line's `\r`.
- [ ] **Step 4: Run** the tests — expected: PASS.
- [ ] **Step 5: Commit** `feat(slicer-conformance): add crate and G-code normalizer`.

### Task 2: Section splitter

**Files:** Create `src/sections.rs`, `tests/fixtures/mini.gcode` (hand-written, about 40 lines: header, `;TYPE:Custom` start block, 3 `;LAYER_CHANGE` layers with `;TYPE:` features, end `;TYPE:Custom` block with `; objects_info = {}`, stats block, 3-key config block).

**Interfaces:**
- Consumes: normalized bytes from Task 1.
- Produces: `pub enum SectionId { Header, StartGcode, Layer(usize), EndGcode, Stats, Config }`; `pub struct Section<'a> { pub id: SectionId, pub first_line: usize /*1-based*/, pub text: &'a [u8] }`; `pub fn split(gcode: &[u8]) -> Result<Vec<Section<'_>>, SectionError>`; `pub enum SectionError { NoStartGcode, NoLayers, NoStats, NoConfig }`.

Boundaries (from the research doc): Header = line 1 up to the first `;TYPE:Custom`; StartGcode = to the first `;LAYER_CHANGE`; Layer(n) = from each `;LAYER_CHANGE` up to the next one, except that the last layer ends at the **last** `;TYPE:Custom` line after the last `;LAYER_CHANGE`; EndGcode = to the line before `; filament used [mm] =`; Stats = to the line before `; prusaslicer_config = begin`; Config = to the end of the file.

- [ ] **Step 1: Write failing tests:** `splits_fixture_into_expected_sections` (ids in order `Header, StartGcode, Layer(0), Layer(1), Layer(2), EndGcode, Stats, Config` and the `first_line` of each, which you count by hand in the fixture); `concatenated_sections_equal_input` (joining all `text` gives the input bytes exactly); `missing_config_is_error` (fixture with the config block cut → `Err(SectionError::NoConfig)`); `layer_feature_types_inside_last_layer_stay_in_layer` (a `;TYPE:Custom` used *inside* a layer for a color change does not end the layer section if a later `;LAYER_CHANGE` follows).
- [ ] **Step 2: Run** `cargo test -p starstar-slicer-conformance sections` — FAIL.
- [ ] **Step 3: Implement** `split` as one pass over line starts.
- [ ] **Step 4: Run** — PASS.
- [ ] **Step 5: Commit** `feat(slicer-conformance): split G-code into sections`.

### Task 3: First-divergence diff

**Files:** Create `src/diff.rs`.

**Interfaces:**
- Consumes: `split`, `SectionId` (Task 2).
- Produces: `pub enum SectionKind { Header, StartGcode, Layers, EndGcode, Stats, Config }`; `pub struct Scope(pub Vec<SectionKind>)` with `Scope::all()`; `pub struct Divergence { pub section: SectionId, pub line: usize, pub expected: Option<String>, pub actual: Option<String>, pub feature: Option<String>, pub z: Option<String>, pub context: Vec<String> }` (`None` = line missing on that side; `context` = up to 5 preceding expected lines); `pub fn first_divergence(expected: &[u8], actual: &[u8], scope: &Scope) -> Result<Option<Divergence>, SectionError>`; `impl Display for Divergence` (one header line `section Layer(12) line 4031 z=2.6 feature=External perimeter`, then `- expected` / `+ actual`).

- [ ] **Step 1: Write failing tests** (build inputs by editing `tests/fixtures/mini.gcode` in the test):
  - `identical_is_none`;
  - `reports_layer_feature_and_z` — change one `G1` in layer 2 → `section == Layer(1)`, `feature == Some("Perimeter")`, `z == Some("0.4")`, correct 1-based `line`;
  - `scope_skips_other_sections` — change a config line; `Scope(vec![Layers])` → `None`, `Scope::all()` → `Some(section == Config)`;
  - `fewer_layers_reports_first_missing_layer` — drop the last layer → `section == Layer(2)`, `actual == None`;
  - `extra_layer_reports_extra` — duplicate a layer → `expected == None`;
  - `crlf_differs` — the actual text uses `\r\n` line endings → `Some` with `section == Header`, `line == 1` (`first_divergence` compares raw bytes; callers normalize first).
- [ ] **Step 2: Run** `cargo test -p starstar-slicer-conformance diff` — FAIL.
- [ ] **Step 3: Implement.** Pair sections by `SectionId`; a section present on one side only is a divergence at its first line. `feature` = the last `;TYPE:` line at or before the divergent line in the expected layer; `z` = the value of the layer's `;Z:` line.
- [ ] **Step 4: Run** — PASS.
- [ ] **Step 5: Commit** `feat(slicer-conformance): report the first divergence by section`.

### Task 4: Manifest and suite matrix

**Files:** Create `src/manifest.rs`, `src/matrix.rs`.

**Interfaces:**
- Produces:
  - `pub struct Manifest { pub reference: Reference, pub cases: Vec<Case> }`; `Manifest::load(&Path) -> Result<Self, ManifestError>`; `Manifest::save(&self, &Path) -> Result<(), ManifestError>` (cases sorted by `id`, so the file is stable).
  - `pub struct Reference { pub prusaslicer: String /*"2.9.7"*/, pub flatpak_runtime: String /*"org.gnome.Platform/x86_64/50"*/, pub bundle_version: String /*"2.5.16"*/, pub bundle_sha256: String }`.
  - `pub struct Case { pub id: String, pub suite: String, pub models: Vec<String> /*relative to corpus/, in CLI order*/, pub entry: EntryMode, pub printer: String, pub print: String, pub filament: String, pub overrides: BTreeMap<String,String>, pub args: Vec<String> /*e.g. ["--dont-arrange"]*/, pub tier: Tier, pub gate: Gate, pub sha256: Option<String> }`.
  - `pub enum EntryMode { Presets, Flat }`, `pub enum Tier { Core, Extended }`, `pub struct Gate { pub sections: Vec<SectionKind>, pub mask: MaskLevel }` (default all sections, Strict; serde as lowercase strings).
  - `pub fn case_id(suite: &str, models: &[String], entry: EntryMode, printer: &str, print: &str, filament: &str, overrides: &BTreeMap<String,String>, args: &[String]) -> String` → `"{suite}/{stems of models joined by +}/{slug(printer)}/{slug(print)}/{slug(filament)}/{entry}-{8 hex of sha256 over all inputs}"`; `slug` = lowercase ASCII alphanumerics, other runs → `-`, trimmed.
  - `pub trait ProfileCatalog { fn printers(&self) -> Vec<String>; fn compatible(&self, printer: &str) -> Result<Compatible, CatalogError>; }`, `pub struct Compatible { pub prints: Vec<String>, pub filaments: Vec<String>, pub default_print: String, pub default_filament: String }` (defaults are the printer preset's `default_print_profile` and `default_filament_profile`).
  - `pub struct Matrix { pub suites: Vec<Suite> }`, `pub struct Suite { pub name: String, pub tier: Tier, pub models: Vec<Vec<String>> /*each inner list is one case's models*/, pub entries: Vec<EntryMode>, pub printers: Vec<String>, pub prints: Selector, pub filaments: Selector, pub overrides: Vec<BTreeMap<String,String>>, pub args: Vec<Vec<String>>, pub gate: Gate }`, `pub enum Selector { Default, AllCompatible, Prefixes(Vec<String>) }` (`Default` = `Compatible::default_print` / `default_filament`; `Prefixes` keeps for each prefix the first compatible name that starts with it, and skips a prefix with no match).
  - `pub fn expand(m: &Matrix, catalog: &dyn ProfileCatalog) -> Result<Vec<Case>, CatalogError>` — cartesian product in declaration order; dedupe by `id`.

- [ ] **Step 1: Write failing tests:** `manifest_round_trips_and_sorts`; `case_id_is_stable_and_file_safe` — for printer `Original Prusa MINI & MINI+` the id contains `original-prusa-mini-mini` and only `[a-z0-9/-]`, and a different override gives a different id; `expand_uses_prefix_selector` with a fake catalog (`MK4IS` → prints `["0.20mm SPEED @MK4IS 0.4","0.15mm SPEED @MK4IS 0.4"]`, filaments `["Prusament PLA @PGIS","Prusament PETG @PGIS"]`): `Prefixes(["Prusament PETG"])` gives one case with filament `Prusament PETG @PGIS`; `expand_all_compatible_counts` (2 prints × 2 filaments × 2 entries = 8 cases); `prefix_without_match_is_skipped`.
- [ ] **Step 2: Run** `cargo test -p starstar-slicer-conformance manifest matrix` — FAIL.
- [ ] **Step 3: Implement** with `serde` + `toml`.
- [ ] **Step 4: Run** — PASS.
- [ ] **Step 5: Commit** `feat(slicer-conformance): add case manifest and suite matrix`.

### Task 5: Corpus models and hermetic datadir

**Files:** Create `src/models.rs`, `corpus/models/*`, `corpus/datadir/PrusaSlicer.ini`, `corpus/datadir/vendor/PrusaResearch.ini`, `corpus/README.md` (provenance: upstream files from PrusaSlicer `version_2.9.7` `tests/data/`, AGPL-3.0; bundle 2.5.16 source and sha256).

**Interfaces:**
- Produces: `pub fn write_binary_stl(tris: &[[[f32;3];3]], w: &mut impl Write) -> io::Result<()>` (80-byte zero header, normals `0,0,0`, attribute 0); `pub fn primitives() -> Vec<(&'static str, Vec<[[f32;3];3]>)>` returning exactly: `box-20` (20×20×10 at origin), `cylinder-r8-h15` (64 segments), `tee` (stem 10×10×20 + bar 30×10×5 at z 20, as in the research probe), `thin-wall` (40×0.8×10), `bridge` (two 5×10×8 pillars 20 apart plus a 30×10×2 deck), `ramp-30`, `ramp-45`, `ramp-60` (20 mm long wedge rising at that angle from the bed), `sphere-r10` (24 rings × 48 segments), `hollow-box` (30×30×15 with a 20×20 through hole). All placed with min corner at (0,0,0).
- `corpus/datadir/PrusaSlicer.ini` exactly:

```ini
no_defaults = 1
version = 2.9.7

[vendor:PrusaResearch]
model:MK4IS = 0.25;0.4;0.6
model:MK4S = 0.4
model:MINIIS = 0.4
```

- [ ] **Step 1: Write failing tests:** `binary_stl_layout` (1 triangle → 134 bytes, count field = 1); `primitives_are_deterministic` (two calls give equal bytes); `committed_models_match_generator` (each `corpus/models/<name>.stl` equals freshly generated bytes); `bundle_is_pinned` (sha256 of `corpus/datadir/vendor/PrusaResearch.ini` equals the constant above and line `config_version = 2.5.16` is present).
- [ ] **Step 2: Run** — FAIL.
- [ ] **Step 3: Implement** `models.rs`; add a hidden CLI-free helper test `#[ignore] fn regenerate_models()` that writes the files; run it once; copy `20mm_cube.obj`, `bridge.obj`, `overhang.obj`, `U_overhang.obj`, `sloping_hole.obj`, `pyramid.obj`, `two_hollow_squares.obj`, `frog_legs.obj`, `ipadstand.obj`, `extruder_idler.obj` from `/mnt/storage/projects/starstar-slicer-research/ps-2.9.7/tests/data/` (clone tag `version_2.9.7` if absent) and `prints/cube-12mm/cube-12mm.stl`; copy the bundle.
- [ ] **Step 4: Run** — PASS.
- [ ] **Step 5: Commit** `feat(slicer-conformance): add corpus models and pinned profile bundle`.

### Task 6: Invocation and runners

**Files:** Create `src/invocation.rs`, `src/runner.rs`, `tests/reference.rs`.

**Interfaces:**
- Consumes: `Case`, `EntryMode` (Task 4).
- Produces:
  - `pub struct Invocation { pub args: Vec<OsString>, pub output: PathBuf, pub work_dir: PathBuf }`; `pub fn build_invocation(case: &Case, corpus: &Path, work_dir: &Path) -> io::Result<Invocation>`. It copies `corpus/datadir` to `work_dir/datadir` (Presets) or uses `corpus/flat/<flat_key>.ini` (Flat); writes `work_dir/overrides.ini` when `overrides` is non-empty (values with newlines written with `\n` escapes, as PrusaSlicer does); copies every model into `work_dir`. Arg order: Presets → `--datadir <dd> --printer-profile <p> --print-profile <q> --material-profile <f>`; Flat → `--load <flat.ini>`; then `--load <overrides.ini>` if present; then `case.args`; then `--binary-gcode=0 --export-gcode -o <work_dir>/out.gcode` followed by each `<work_dir>/<model>`.
  - `pub fn flat_key(printer: &str, print: &str, filament: &str) -> String` (16 hex of sha256 of the three names joined by `\n`).
  - `pub trait Candidate { fn name(&self) -> &str; fn run(&self, inv: &Invocation) -> Result<Vec<u8>, RunError>; }` returning the bytes of `inv.output`.
  - `pub enum RunError { Spawn(io::Error), Failed { code: Option<i32>, stderr: String }, NoOutput { path: PathBuf, hint: &'static str }, WrongVersion { found: String } }`.
  - `pub struct ReferenceSlicer;` `ReferenceSlicer::discover() -> Result<Self, RunError>` (runs `--help`, first line must start with `PrusaSlicer-2.9.7`); `impl Candidate` (prefix `flatpak run --filesystem=<work_dir> --filesystem=<corpus> --command=prusa-slicer com.prusa3d.PrusaSlicer`); `fn save_flat(&self, printer, print, filament, dest: &Path) -> Result<(), RunError>` (runs `--save`, then rewrites line 1 to `# generated by <masked>`); `impl ProfileCatalog` via `--query-print-filament-profiles --printer-profile <p> --datadir <dd> --output <work>/q.json` (parse the JSON; record its shape in a test fixture the first time you run it). Fill `default_print`/`default_filament` by running `save_flat` with the first compatible print and filament and reading `default_print_profile` / `default_filament_profile` from the result.
  - `pub struct CommandCandidate { pub program: PathBuf }` — runs `program <args>` directly.
- Error `NoOutput.hint` text: `"output missing: if the path is under /tmp, the Flatpak wrote it to its private /tmp; use target/conformance"`.

- [ ] **Step 1: Write failing unit tests** (no Flatpak): `presets_invocation_arg_order` (exact `args` for a smoke case, paths relative to a `tempdir` work dir); `flat_invocation_uses_flat_file`; `overrides_ini_escapes_newlines` (`start_gcode = "a\nb"` → file line `start_gcode = a\nb` with a literal backslash-n); `command_candidate_reports_missing_output` (`program = /bin/true` → `RunError::NoOutput`); `command_candidate_reports_failure_stderr` (a shell script fixture that prints `boom` to stderr and exits 1 → `Failed { code: Some(1), stderr }` containing `boom`).
- [ ] **Step 2: Write failing `#[ignore = "needs PrusaSlicer 2.9.7 flatpak"]` tests in `tests/reference.rs`:** `discovers_2_9_7`; `smoke_slice_is_deterministic` (two runs of the `cube-12mm` MK4IS PLA presets case → equal after `normalize(Strict)`); `unknown_preset_fails_with_stderr` (printer `Nope` → `Failed { code: Some(1), .. }`); `flat_entry_matches_presets_toolpaths` (Flat vs Presets for the same profiles: `first_divergence` with `Scope(vec![Header, StartGcode, Layers, EndGcode, Stats])` is `None`, and with `Scope::all()` it is `Some` in `Config`, as the research found); `catalog_lists_mk4is_prints` (contains `0.20mm SPEED @MK4IS 0.4`).
- [ ] **Step 3: Run** `cargo test -p starstar-slicer-conformance` and `cargo test -p starstar-slicer-conformance -- --ignored` — FAIL.
- [ ] **Step 4: Implement.**
- [ ] **Step 5: Run both** — PASS.
- [ ] **Step 6: Commit** `feat(slicer-conformance): run the reference and candidates with one invocation`.

### Task 7: Golden store, check, and the CLI

**Files:** Create `src/golden.rs`, `src/check.rs`, `src/bin/starstar-conformance.rs`, `README.md`.

**Interfaces:**
- Consumes: everything above.
- Produces:
  - `pub struct GoldenStore { pub corpus: PathBuf, pub cache: PathBuf /*target/conformance/golden*/ }`; `fn path_for(&self, case: &Case) -> PathBuf` (Core → `corpus/golden/<id with / as __>.gcode.zst`; Extended → `cache/<same>.gcode`); `fn put(&self, case: &Case, normalized: &[u8]) -> io::Result<String /*sha256 hex*/>`; `fn get(&self, case: &Case) -> io::Result<Option<Vec<u8>>>` (returns `None` when missing **or** when the stored bytes' sha256 does not match `case.sha256`).
  - `pub struct GenerateSummary { pub generated: Vec<String>, pub failed: Vec<(String, RunError)> }`; `pub fn generate(cases: &mut [Case], store: &GoldenStore, reference: &dyn Candidate, corpus: &Path, work: &Path, force: bool) -> GenerateSummary` (sets `case.sha256`; one failing case never stops the others).
  - `pub enum CaseResult { Pass, Diverged(Divergence), CandidateError(RunError), NoGolden }`; `pub fn check_case(case: &Case, store: &GoldenStore, candidate: &dyn Candidate, corpus: &Path, work: &Path, gate_override: Option<&Gate>) -> CaseResult` (normalize candidate output with the gate's mask, normalize the golden the same way, `first_divergence` with the gate's sections).
  - `pub struct Report { pub results: Vec<(String /*id*/, String /*suite*/, CaseResult)> }` with `to_markdown()` (per-suite pass/total table, then the first 20 divergences, each with `Display`) and `to_json()`.
  - CLI subcommands (clap derive), all with `--corpus <dir>` (default `crates/slicer-conformance/corpus`) and `--filter <regex>` on case id:
    - `expand` — `matrix.toml` + reference catalog → writes `manifest.toml`, keeping existing `sha256` for unchanged ids; for each Flat case missing its `corpus/flat/<flat_key>.ini`, calls `save_flat`.
    - `generate [--force]` — reference-slices cases with no golden (or all, with `--force`), stores goldens, writes hashes; keeps going on errors and prints failed ids; exit 1 if any failed.
    - `verify-reference [--sample N]` — re-slices N cases (default all core), exit 1 if any hash differs.
    - `check --candidate <reference|PATH> [--sections a,b] [--mask strict|no-estimates] [--format md|json]` — exit 0 only if all selected cases pass.
- Budget: a test sums `corpus/golden/*.zst` sizes and fails above 25 MB.

- [ ] **Step 1: Write failing tests:** `golden_put_get_round_trip_core_and_extended` (tempdirs); `golden_get_rejects_hash_mismatch`; `check_case_passes_for_identical_candidate` (a fake `Candidate` returning the golden with a different line 1 → `Pass`); `check_case_reports_divergence` (fake candidate with one changed move → `Diverged` with the right `line`); `check_case_honors_gate_mask` (candidate differs only in `M73` → `Pass` with `NoEstimates`, `Diverged` with `Strict`); `report_markdown_counts` (2 suites, 3 results → table rows `smoke | 1/2`, `infill | 1/1`); `generate_continues_after_failure` (fake candidate failing for the 2nd of 3 cases → `generated.len() == 2`, `failed[0].0` is the 2nd id, its `sha256` stays `None`); `core_goldens_within_budget`.
- [ ] **Step 2: Run** — FAIL.
- [ ] **Step 3: Implement**; write `README.md` (commands, the re-baseline procedure from the spec, the `/tmp` warning).
- [ ] **Step 4: Run** — PASS.
- [ ] **Step 5: Commit** `feat(slicer-conformance): add golden store, checker and CLI`.

### Task 8: Fill the corpus

**Files:** Create `corpus/matrix.toml`, `corpus/placeholder/*.txt`, generated `corpus/manifest.toml`, `corpus/flat/*.ini`, `corpus/golden/*.gcode.zst`. Modify `docs/README.md` (link the research, spec, this plan and the crate README).

Suites exactly as in the spec's Corpus table, except `binary` (milestone 9). Concrete values:
- Printers: `Original Prusa MK4 Input Shaper 0.4 nozzle`, `Original Prusa MK4 Input Shaper 0.25 nozzle`, `Original Prusa MK4 Input Shaper 0.6 nozzle`, `Original Prusa MK4S HF0.4 nozzle`, `Original Prusa MINI & MINI+ Input Shaper` — check each name against the catalog in Step 1 and use the catalog's exact spelling.
- Filament prefixes: `Prusament PLA`, `Prusament PETG`, `Prusament ASA`, `Prusament PC Blend`, `Generic FLEX`.
- `perimeters` overrides: base `{fill_density = "0%", top_solid_layers = "0", bottom_solid_layers = "0"}` × `perimeter_generator` ∈ {classic, arachne} × `perimeters` ∈ {1,2,3,4}; plus `seam_position` ∈ {aligned, nearest, random, rear} with defaults.
- `infill` overrides: `fill_pattern` ∈ every value of the 2.9.7 `fill_pattern` enum (read the list from `--help-fff`) × `fill_density` ∈ {15%, 40%, 100%}; `top_fill_pattern` and `bottom_fill_pattern` each over their enums at default density.
- `features`: one override set per item in the spec's `features` row, each on `box-20`, `bridge`, `ramp-45`, `tee`, `thin-wall`.
- `supports`: `support_material = 1` × `support_material_style` ∈ {snug, grid, organic} on `tee`, `ramp-30`, `overhang.obj`, `U_overhang.obj`.
- `placement`: `args` ∈ {`[]`, `["--dont-arrange"]`, `["--center","100,100"]`}; multi-object cases list 2–4 models in one inner list of `Suite.models`.
- `placeholder`: one file per expression group (arithmetic, comparison, ternary, `if/elsif/else`, regex `=~`, vector indexing, `min`/`max`, string functions, `round`/`digits`/`zdigits`, `local`/`global` variables, `repeat`, `is_nil`), each set as `start_gcode`.
- Gates: all Strict, all sections.

- [ ] **Step 1:** Write `matrix.toml`; run `cargo run -p starstar-slicer-conformance -- expand`; inspect the counts per suite (record them in the crate README).
- [ ] **Step 2:** Run `cargo run --release -p starstar-slicer-conformance -- generate`. Expected: exit 0. Any failed id is a matrix error (incompatible combination): fix the matrix, not the harness, and rerun.
- [ ] **Step 3:** Run `... -- check --candidate reference`. Expected: every suite `n/n`, exit 0.
- [ ] **Step 4:** Run `... -- verify-reference`. Expected: exit 0.
- [ ] **Step 5:** Negative control: copy the Flatpak's output for one case, change one `G1` line with `sed`, and run `check --candidate <a script that returns that file>`. Expected: exit 1 and a report naming the right layer, feature and line.
- [ ] **Step 6:** Run `cargo test --workspace` (includes the 25 MB budget test). Expected: PASS.
- [ ] **Step 7: Commit** `test(slicer-conformance): add the milestone 0 corpus and goldens`.

---

## Milestone 0 exit criteria (from the spec)

- `check --candidate reference` passes 100%.
- `verify-reference` reproduces every hash.
- The negative control reports the correct first divergence.
- Next: write the milestone 0b plan (C++ kernel oracle and libm probe) and the milestone 1 plan (config). Milestone 1's gate is the `config` section and the `--save` files already in this corpus.
