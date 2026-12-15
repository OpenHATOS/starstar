# Handoff: starstar slicer backlog

Date: 2026-12-11 (decisions updated the same day). For a development agent working through the slicer backlog
in `OpenHATOS/starstar`. Read this file first, then the design and the
current milestone's plan.

## The project in one paragraph

We are building a pure-Rust FFF slicer for starstar: a library
(`starstar-slicer`) and a CLI that replace the PrusaSlicer CLI for our Prusa
MK4, MK4S and MINI printers. **It is done when**, for every case in the
acceptance corpus, it makes **the same G-code** as PrusaSlicer 2.9.7 from the
same model and the same profiles. Research showed that PrusaSlicer's output
is deterministic: repeated runs and runs with 1, 4 or 16 threads are
byte-identical apart from the timestamp on line 1. So "same G-code" is an
automatic test. The work is a test-first translation of about 100,000 lines
of C++ (the FFF part of `libslic3r` and its bundled libraries), in 11
milestones. Each milestone has a gate: a set of G-code sections that must
match. Before the port starts, an **interim milestone (I0)** gives starstar
working slicing now: a `starstar slice` command that wraps the local
PrusaSlicer CLI, and thumbnails rendered into print files in the CLI and
the API.

## Links

| What | Where |
|---|---|
| Repository | https://github.com/OpenHATOS/starstar |
| Epic (tracking issue) | [#1](https://github.com/OpenHATOS/starstar/issues/1) |
| All slicer issues | https://github.com/OpenHATOS/starstar/issues?q=label%3Aslicer |
| All milestones | https://github.com/OpenHATOS/starstar/milestones |
| Wiki hub | https://github.com/OpenHATOS/starstar/wiki/Slicer |
| Design (definition of done, scope, crates, porting rules, corpus, risks) | [wiki](https://github.com/OpenHATOS/starstar/wiki/Slicer-Design) · `docs/superpowers/specs/2026-12-10-starstar-slicer-design.md` |
| Research (determinism evidence, source map, bit-exactness hazards) | [wiki](https://github.com/OpenHATOS/starstar/wiki/Slicer-Research-Native-Characterization) · `docs/research/2026-12-10-native-slicer-characterization.md` |
| **Interim plan I0 (do first; wiki only)** | [wiki](https://github.com/OpenHATOS/starstar/wiki/Slicer-Plan-Interim-Slice-And-Thumbnails) |
| Milestone 0 plan | [wiki](https://github.com/OpenHATOS/starstar/wiki/Slicer-Plan-M0-Conformance-Harness) · `docs/superpowers/plans/2026-12-10-slicer-conformance-harness.md` |
| Milestone 1 plan | [wiki](https://github.com/OpenHATOS/starstar/wiki/Slicer-Plan-M1-Config-And-Profiles) |
| Milestone 2 plan | [wiki](https://github.com/OpenHATOS/starstar/wiki/Slicer-Plan-M2-Placeholder-Language) |
| Earlier research (profiles, bgcode, thumbnails) | [wiki](https://github.com/OpenHATOS/starstar/wiki/Research-PrusaSlicer-Rust-Crate-2026-11-27) · `docs/research/2026-11-27-prusaslicer-rust-crate.md` |

The files in `docs/` are the source of truth; the wiki pages are copies.

## Milestones and backlog

Work the milestones **in order, starting with I0**. Each meta-issue is a sub-issue of the epic
and holds its work issues as sub-issues.

| # | Milestone | Meta-issue | Work issues | Gate |
|---|---|---|---|---|
| I0 | [Interim slicing and thumbnails](https://github.com/OpenHATOS/starstar/milestone/12) | [#70](https://github.com/OpenHATOS/starstar/issues/70) | #71–#77 | `starstar slice` works for mk4/mk4s/mini with thumbnails; the API adds and backfills thumbnails |
| M0 | [Conformance harness](https://github.com/OpenHATOS/starstar/milestone/1) | [#2](https://github.com/OpenHATOS/starstar/issues/2) | #3–#10 | `check --candidate reference` passes 100%; `verify-reference` reproduces every hash; the negative control is caught at the right line |
| M0b | [Kernel oracle and numerics](https://github.com/OpenHATOS/starstar/milestone/2) | [#11](https://github.com/OpenHATOS/starstar/issues/11) | #12–#14 | Oracle records for Clipper, slicing, Voronoi and libm; glibc decision recorded in the design |
| M1 | [Config and profiles](https://github.com/OpenHATOS/starstar/milestone/3) | [#15](https://github.com/OpenHATOS/starstar/issues/15) | #16–#20 | `--save` output identical for all `config-sweep` cases; `config` section identical in both entry modes |
| M2 | [Placeholder language and custom G-code](https://github.com/OpenHATOS/starstar/milestone/4) | [#21](https://github.com/OpenHATOS/starstar/issues/21) | #22–#23, #102 | Full `start_gcode` and `end_gcode` templates of every `smoke` and `placeholder` case equal the golden sections with `M73` removed (`cargo test`, #102); section check moves to M7 |
| M3 | [Geometry kernel and mesh](https://github.com/OpenHATOS/starstar/milestone/5) | [#24](https://github.com/OpenHATOS/starstar/issues/24) | #25–#31, #101, #104–#105, #114 | Every M3 oracle record matches (`kernels.json`, `mesh-kernels.json.zst`); Clipper2 not in 2.9.7; `fill-kernels.json` belongs to M6 |
| M4 | [First vertical slice](https://github.com/OpenHATOS/starstar/milestone/6) | [#32](https://github.com/OpenHATOS/starstar/issues/32) | #33–#39, #103, #106–#107 | `vertical-slice` layers identical with `M73` masked (`--mask no-estimates`) |
| M5 | [Time estimates and progress](https://github.com/OpenHATOS/starstar/milestone/7) | [#40](https://github.com/OpenHATOS/starstar/issues/40) | #41–#42 | `vertical-slice` strict (full file, line 1 masked) |
| M6 | [Full FFF feature set](https://github.com/OpenHATOS/starstar/milestone/8) | [#43](https://github.com/OpenHATOS/starstar/issues/43) | #44–#53, #108 | `perimeters`, `infill`, `features` strict, and oracle fill/Arachne records (`fill-kernels.json`) match |
| M7 | [Placement, multiple objects and 3MF](https://github.com/OpenHATOS/starstar/milestone/9) | [#54](https://github.com/OpenHATOS/starstar/issues/54) | #55–#57, #109 | `placement`, `smoke` and `placeholder` strict (includes `start_gcode`/`end_gcode` section check) |
| M8 | [Supports](https://github.com/OpenHATOS/starstar/milestone/10) | [#58](https://github.com/OpenHATOS/starstar/issues/58) | #59–#60, #110 | `supports` strict (organic cases excluded while using fallback #60) |
| M9 | [Binary G-code and integration](https://github.com/OpenHATOS/starstar/milestone/11) | [#61](https://github.com/OpenHATOS/starstar/issues/61) | #62–#65, #78, #111–#112 | `binary` passes; `config-sweep`, `flat-sweep`, `fleet` strict: **done** |

"Strict" means the full file is byte-identical after masking line 1 only.

## How to work the backlog

1. **Start with I0, then M0.** Both plans are complete. Issues #71–#77 are
   Tasks 1–7 of the interim plan (wiki only); issues #3–#10 are Tasks 1–8
   of the M0 plan. Each issue links to its task. Execute every plan with
   `superpowers:subagent-driven-development` (decided by the user: a fresh
   implementer and reviewer per task). Do not change a plan's interfaces
   without updating the plan.
2. **Every later milestone starts with a plan.** Plans exist for M0, M1, and
   M2. When a milestone is finished, write the next one's plan with
   `superpowers:writing-plans`. Use the design, the meta-issue's work
   issues, and what the harness reported. Save it as
   `docs/superpowers/plans/<date>-slicer-<milestone>.md`, link it from the
   meta-issue, and add it to the wiki (see below). Match the M0 plan's
   structure: Global Constraints, Review Focus, tasks with exact interfaces,
   failing tests first.
3. **Per issue:** comment on the issue when you start. Write the failing
   test first, then translate. Refer to the issue in commits (`Refs #N`),
   and close it when its tests pass and the verification suite is green.
4. **Per milestone:** run the gate with `starstar-conformance check`
   (available after M0), paste the report into the meta-issue, then close
   the meta-issue and the GitHub milestone.
5. **New work found along the way:** create a Task issue with the `slicer`
   label in the right milestone, and link it as a sub-issue of that
   milestone's meta-issue:

   ```bash
   id=$(gh api repos/OpenHATOS/starstar/issues -X POST -f title="..." -f body="Part of #<meta>. ..." \
        -f type=Task -f 'labels[]=slicer' -F milestone=<milestone number> --jq .id)
   echo "{\"sub_issue_id\": $id}" | gh api repos/OpenHATOS/starstar/issues/<meta>/sub_issues -X POST --input -
   ```

6. **Every divergence becomes a test.** When the harness reports a first
   divergence, add a unit test at the smallest translated function that
   reproduces it, then fix the function.

## Rules

- `AGENTS.md`: work on `main` and commit directly; **do not push unless the
  user asks**. Keep `skills/starstar/` up to date when CLI commands, MCP
  tools or API behavior change (this applies to M9).
- Other work may be in progress in the same working tree (for example
  `crates/api/src/connect/`). Stage only your own files (`git add <paths>`,
  never `git add -A`).
- Verification before each commit:
  `cargo fmt --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`.
  Tests that need the PrusaSlicer Flatpak are `#[ignore]`d; run them with
  `cargo test -p starstar-slicer-conformance -- --ignored`.
- **Porting rules** (from the design):
  1. Translate, do not reinvent. Keep PrusaSlicer's function boundaries,
     names and evaluation order. Start each translated file with a comment
     naming its source file and tag `version_2.9.7`. Both projects are
     AGPL-3.0.
  2. Same arithmetic: same operand order, `f32` stays `f32`, no `mul_add`,
     no `target-cpu=native`, no fast-math. Use the libstdc++-compatible
     `sort` (M3) wherever keys can tie; 2.9.7 has no `nth_element` call site.
  3. Sequential first; add `rayon` only after a milestone passes, and only
     where results are combined in index order.
- Out of scope unless the user says otherwise: SLA, multi-material and wipe
  tower, MMU painting, STEP input, CGAL mesh booleans, GUI-only features.

## Reference environment and gotchas

- **Reference:** PrusaSlicer **2.9.7**, Flatpak `com.prusa3d.PrusaSlicer`
  (runtime `org.gnome.Platform/x86_64/50`, glibc 2.42). Run it as
  `flatpak run --filesystem=<dir> --command=prusa-slicer com.prusa3d.PrusaSlicer ...`.
  Updates are **masked** (`flatpak mask --user com.prusa3d.PrusaSlicer`).
  If `--help` ever reports another version, roll back:
  `flatpak mask --user --remove com.prusa3d.PrusaSlicer && flatpak update --user -y --commit=22caa5995fef8170cbed1d404f993996e5552e47159391666a7b096a85d8f641 com.prusa3d.PrusaSlicer && flatpak mask --user com.prusa3d.PrusaSlicer`.
  Never unmask for good without the user's decision.
- **Profile bundle is pinned separately:** `PrusaResearch.ini`
  `config_version = 2.5.16`, sha256
  `9ec670360fbd7610370f903b7bc1bac567ae8224ba343e7e51f5585bb41d30e6`. The
  bundle in the 2.9.7 source tree (2.4.14) is the wrong one. Changing the
  app or the bundle version means re-baselining all goldens in one commit.
- **The Flatpak has a private `/tmp`.** It reports "Slicing result exported"
  but no file appears on the host. Keep all work files under
  `target/conformance/` and pass each directory with `--filesystem`.
- **zsh does not word-split `$VAR`.** A command stored in a variable fails
  silently; use arrays or `bash -c`.
- **The entry mode changes the config block.** Preset names (`--datadir` +
  `--printer-profile/--print-profile/--material-profile`) and `--load
  flat.ini` give identical toolpaths, but the trailing `; prusaslicer_config`
  block differs (28 lines). A minimal hermetic datadir is `PrusaSlicer.ini`
  (`no_defaults = 1`, `version = 2.9.7`, a `[vendor:PrusaResearch]` section
  listing the models) plus `vendor/PrusaResearch.ini`. Printer names
  include "Input Shaper", e.g. `Original Prusa MK4 Input Shaper 0.4 nozzle`.
- **Overrides:** a second `--load overrides.ini` after the preset flags
  works, including multi-line `start_gcode` written with `\n` escapes. An
  unknown preset makes the CLI exit 1.
- **`M73` lines depend on the time estimator** (M5). Before M5, compare with
  `--mask no-estimates`.
- **The CLI arranges STL/OBJ input** unless `--dont-arrange` is given; 3MF
  keeps its placement. Default arrange is M7.
- **libm parity** (host glibc 2.44 against the reference's 2.42) was
  resolved in M0b (#13, 2026-12-11): the parity probe (`libm.json`) showed
  identical bit patterns on that probed pair, so conformance runs on the
  probed host. Hosts on other glibc releases must run the parity probe or
  use a pinned container, and a pinned container stays in reserve if new
  inputs differ.
- **Research files on this workstation:**
  `/mnt/storage/projects/starstar-slicer-research/` has the `version_2.9.7` source clone
  (`ps-2.9.7/`; re-clone with
  `git clone --depth 1 --branch version_2.9.7 https://github.com/prusa3d/PrusaSlicer.git`
  if it is missing), probe models and outputs, and the wiki checkout
  (`wiki/`).

## Keeping the wiki in step

The wiki is a git repo:
`git clone https://github.com/OpenHATOS/starstar.wiki.git`. When you add or
change a slicer doc in `docs/`, copy it to the wiki page of the same subject.
Rewrite links between docs to wiki page names, start the page with the line
"Source of truth: `<path>` in the repository", and add new pages to
`Slicer.md` and `_Sidebar.md`. Push wiki changes when the user asks you
to push, as for `main`.

## Decisions already made (2026-12-11)

- Reference stays 2.9.7, updates masked.
- Subagent-driven execution for every milestone.
- The native slicer writes its own generator name, with a flag for
  PrusaSlicer's string; #78 checks it on real printers.
- Organic supports may fall back to the PrusaSlicer CLI until they match.
- I0 first: slicing only in the CLI (local PrusaSlicer); thumbnails in the
  CLI and the API (upload hook and backfill).

## First steps

1. Read the design, then the interim plan, then the M0 plan.
2. Check the reference: `flatpak run --command=prusa-slicer com.prusa3d.PrusaSlicer --help | head -1`
   must print `PrusaSlicer-2.9.7...`.
3. Comment on #71 and start interim Task 1.
