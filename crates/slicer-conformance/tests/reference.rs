//! Tests that need the `PrusaSlicer` 2.9.7 Flatpak.
#![allow(clippy::cast_possible_truncation)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use starstar_slicer_conformance::diff::{Scope, SectionKind, first_divergence};
use starstar_slicer_conformance::invocation::build_invocation;
use starstar_slicer_conformance::manifest::{Case, EntryMode, Gate, Tier};
use starstar_slicer_conformance::normalize::{MaskLevel, normalize};
use starstar_slicer_conformance::runner::{Candidate, ReferenceSlicer, RunError};

const PRINTER: &str = "Original Prusa MK4 Input Shaper 0.4 nozzle";
const PRINT: &str = "0.20mm SPEED @MK4IS 0.4";
const FILAMENT: &str = "Prusament PLA @PGIS";

fn corpus() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("corpus")
}

fn case(entry: EntryMode, printer: &str) -> Case {
    Case {
        id: "test".into(),
        suite: "smoke".into(),
        models: vec!["models/cube-12mm.stl".into()],
        entry,
        printer: printer.into(),
        print: PRINT.into(),
        filament: FILAMENT.into(),
        overrides: BTreeMap::new(),
        args: Vec::new(),
        tier: Tier::Core,
        gate: Gate::default(),
        sha256: None,
    }
}

fn work_root() -> PathBuf {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/conformance");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::canonicalize(root).unwrap()
}

fn copy_dir(source: &Path, destination: &Path) {
    std::fs::create_dir_all(destination).unwrap();
    for entry in std::fs::read_dir(source).unwrap() {
        let entry = entry.unwrap();
        let target = destination.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

#[test]
#[ignore = "needs PrusaSlicer 2.9.7 flatpak"]
fn discovers_2_9_7() {
    let slicer = ReferenceSlicer::discover().expect("reference");
    assert!(slicer.version.starts_with("PrusaSlicer-2.9.7"));
}

#[test]
#[ignore = "needs PrusaSlicer 2.9.7 flatpak"]
fn smoke_slice_is_deterministic() {
    let slicer = ReferenceSlicer::discover().expect("reference");
    let corpus = corpus();
    let root = work_root();
    let case = case(EntryMode::Presets, PRINTER);
    let first = build_invocation(&case, &corpus, &root.join("det-a")).unwrap();
    let second = build_invocation(&case, &corpus, &root.join("det-b")).unwrap();
    let a = slicer.run(&first).expect("first slice");
    let b = slicer.run(&second).expect("second slice");
    assert_eq!(
        normalize(&a, MaskLevel::Strict).unwrap(),
        normalize(&b, MaskLevel::Strict).unwrap()
    );
}

#[test]
#[ignore = "needs PrusaSlicer 2.9.7 flatpak"]
fn unknown_preset_fails_with_stderr() {
    let slicer = ReferenceSlicer::discover().expect("reference");
    let case = case(EntryMode::Presets, "No Such Printer");
    let inv = build_invocation(&case, &corpus(), &work_root().join("unknown")).unwrap();
    match slicer.run(&inv) {
        Err(RunError::Failed { code, stderr }) => {
            assert_eq!(code, Some(1));
            assert_ne!(stderr, "");
        }
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
#[ignore = "needs PrusaSlicer 2.9.7 flatpak"]
fn flat_entry_matches_presets_toolpaths() {
    let root = work_root().join("flat-vs-presets");
    let _ = std::fs::remove_dir_all(&root);
    let temp = root.join("corpus");
    copy_dir(&corpus().join("datadir"), &temp.join("datadir"));
    copy_dir(&corpus().join("models"), &temp.join("models"));
    std::fs::create_dir_all(temp.join("flat")).unwrap();
    let slicer = ReferenceSlicer::discover_with(temp.join("datadir")).expect("reference");
    let flat = ReferenceSlicer::flat_path(&temp, PRINTER, PRINT, FILAMENT);
    slicer
        .save_flat(PRINTER, PRINT, FILAMENT, &flat)
        .expect("save flat config");

    let presets = case(EntryMode::Presets, PRINTER);
    let flat_case = case(EntryMode::Flat, PRINTER);
    let presets_inv = build_invocation(&presets, &temp, &root.join("presets")).unwrap();
    let flat_inv = build_invocation(&flat_case, &temp, &root.join("flat")).unwrap();
    let a = normalize(&slicer.run(&presets_inv).unwrap(), MaskLevel::Strict).unwrap();
    let b = normalize(&slicer.run(&flat_inv).unwrap(), MaskLevel::Strict).unwrap();
    let toolpaths = Scope(vec![
        SectionKind::Header,
        SectionKind::StartGcode,
        SectionKind::Layers,
        SectionKind::EndGcode,
        SectionKind::Stats,
    ]);
    assert_eq!(first_divergence(&a, &b, &toolpaths).unwrap(), None);
    // Toolpaths must match; if the config block differs, the first divergence
    // must be there, never in a toolpath section.
    if let Some(divergence) = first_divergence(&a, &b, &Scope::all()).unwrap() {
        assert_eq!(
            divergence.section,
            starstar_slicer_conformance::sections::SectionId::Config
        );
    }
}

#[test]
#[ignore = "needs PrusaSlicer 2.9.7 flatpak"]
fn catalog_lists_mk4is_prints() {
    use starstar_slicer_conformance::matrix::ProfileCatalog;
    let slicer = ReferenceSlicer::discover().expect("reference");
    let compatible = slicer.compatible(PRINTER).expect("profiles");
    assert!(
        compatible
            .prints
            .iter()
            .any(|print| print == "0.20mm SPEED @MK4IS 0.4")
    );
    assert_eq!(compatible.default_print, "0.20mm SPEED @MK4IS 0.4");
    assert_eq!(compatible.default_filament, "Prusament PLA @PGIS");
}
