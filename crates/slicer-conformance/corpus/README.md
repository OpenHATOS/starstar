# Conformance corpus

Source of truth for the M0 fixture corpus.

## Models

- `models/*.stl` (except `cube-12mm.stl`) are generated deterministically by
  `src/models.rs` (`cargo test -p starstar-slicer-conformance regenerate_models
  -- --ignored` writes them). `committed_models_match_generator` keeps them in
  step.
- `models/*.obj` are copied verbatim from PrusaSlicer `version_2.9.7`
  `tests/data/` (AGPL-3.0).
- `models/cube-12mm.stl` is the repository test cube from `prints/cube-12mm/`.

## Profiles

`datadir/PrusaSlicer.ini` is the minimal hermetic datadir. The vendor bundle
`datadir/vendor/PrusaResearch.ini` is copied from PrusaSlicer 2.9.7:

- `config_version = 2.5.16`
- sha256 `9ec670360fbd7610370f903b7bc1bac567ae8224ba343e7e51f5585bb41d30e6`

A different bundle or app version is a re-baseline: regenerate every golden
in one commit.

## M0 suites

10 suites, 574 cases (141 config-sweep, 141 flat-sweep, 45 features,
112 infill, 96 perimeters, 7 placeholder, 12 placement, 2 smoke,
12 supports, 6 fleet). `map` gates are strict (all sections, line 1 masked).

Fuzzy skin, lightning infill and spiral vase are not in M0: their output is
not reproducible across runs, so they cannot gate a byte-comparison corpus.
They return when the port can prove a seeded baseline.
