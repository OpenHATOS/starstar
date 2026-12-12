//! Compatibility lists must match `PrusaSlicer`'s profile query.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::process::Command;

use serde::Deserialize;
use starstar_slicer_config::install::InstalledProfiles;
use starstar_slicer_config::preset::{PresetBundle, is_compatible_with};
use starstar_slicer_config::schema;
use starstar_slicer_conformance::runner::ReferenceSlicer;

#[derive(Deserialize)]
struct Query {
    printer_profile: String,
    print_profiles: Vec<PrintProfile>,
}

#[derive(Deserialize)]
struct PrintProfile {
    name: String,
    filament_profiles: Vec<String>,
}

fn datadir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("corpus/datadir")
}

fn bundle() -> PresetBundle {
    PresetBundle::load(&datadir().join("vendor/PrusaResearch.ini")).expect("vendor bundle")
}

fn installed() -> InstalledProfiles {
    InstalledProfiles::load(&datadir().join("PrusaSlicer.ini"), "PrusaResearch")
        .expect("app config")
}

fn corpus_printers() -> Vec<String> {
    let text = std::fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("corpus/manifest.toml"),
    )
    .expect("manifest");
    let manifest: toml::Value = toml::from_str(&text).expect("valid manifest");
    let mut printers = BTreeSet::new();
    for case in manifest["cases"].as_array().expect("cases") {
        if let Some(printer) = case["printer"].as_str() {
            printers.insert(printer.to_owned());
        }
    }
    printers.into_iter().collect()
}

fn reference_prints(printer: &str) -> BTreeMap<String, BTreeSet<String>> {
    let output = Command::new("flatpak")
        .arg("run")
        .arg(format!("--filesystem={}", datadir().display()))
        .args([
            "--command=prusa-slicer",
            "com.prusa3d.PrusaSlicer",
            "--datadir",
        ])
        .arg(datadir())
        .args([
            "--query-print-filament-profiles",
            "--printer-profile",
            printer,
        ])
        .output()
        .expect("run PrusaSlicer query");
    assert!(
        !output.stdout.is_empty(),
        "query failed for {printer}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let query: Query = serde_json::from_slice(&output.stdout).expect("query JSON");
    assert_eq!(query.printer_profile, printer);
    query
        .print_profiles
        .into_iter()
        .map(|profile| {
            (
                profile.name,
                profile.filament_profiles.into_iter().collect(),
            )
        })
        .collect()
}

fn compatible_prints(
    bundle: &PresetBundle,
    installed: &InstalledProfiles,
    printer_name: &str,
) -> BTreeMap<String, BTreeSet<String>> {
    let printer = bundle.resolve("printer", printer_name).expect("printer");
    let mut values = BTreeMap::new();
    for def in schema().options() {
        values.insert(def.key.clone(), def.default.clone());
    }
    values.extend(printer.values.clone());
    values.insert("printer_preset".to_owned(), printer_name.to_owned());

    let compatible_filaments: Vec<_> = bundle
        .installed_filaments(installed)
        .expect("installed filaments")
        .into_iter()
        .map(|name| bundle.resolve("filament", &name).expect("filament"))
        .filter(|filament| {
            is_compatible_with(
                filament,
                "compatible_printers",
                "compatible_printers_condition",
                printer_name,
                &values,
            )
            .unwrap_or_else(|error| panic!("filament {:?}: {error}", filament.name))
        })
        .collect();
    let mut out = BTreeMap::new();
    for print_name in bundle.selectable_names("print") {
        let print = bundle.resolve("print", &print_name).expect("print");
        let print_compatible = is_compatible_with(
            &print,
            "compatible_printers",
            "compatible_printers_condition",
            printer_name,
            &values,
        )
        .unwrap_or_else(|error| panic!("print {print_name:?} against {printer_name:?}: {error}"));
        if print_compatible {
            let mut print_values = values.clone();
            print_values.extend(print.values.clone());
            let mut filaments = BTreeSet::new();
            for filament in &compatible_filaments {
                if is_compatible_with(
                    filament,
                    "compatible_prints",
                    "compatible_prints_condition",
                    &print_name,
                    &print_values,
                )
                .unwrap_or_else(|error| panic!("filament {:?}: {error}", filament.name))
                {
                    filaments.insert(filament.name.clone());
                }
            }
            out.insert(print_name, filaments);
        }
    }
    out
}

#[test]
#[ignore = "needs PrusaSlicer 2.9.7 flatpak"]
fn compatible_prints_match_reference_for_one_corpus_printer() {
    let _reference = ReferenceSlicer::discover().expect("PrusaSlicer 2.9.7 required");
    let printer = corpus_printers().into_iter().next().expect("printer");
    assert_eq!(
        compatible_prints(&bundle(), &installed(), &printer),
        reference_prints(&printer),
        "{printer}"
    );
}

#[test]
#[ignore = "needs PrusaSlicer 2.9.7 flatpak"]
fn compatible_prints_match_reference_for_every_corpus_printer() {
    let _reference = ReferenceSlicer::discover().expect("PrusaSlicer 2.9.7 required");
    let bundle = bundle();
    let installed = installed();
    let printers = corpus_printers();
    assert_ne!(printers.len(), 0);
    for printer in printers {
        let reference = reference_prints(&printer);
        let ours = compatible_prints(&bundle, &installed, &printer);
        assert_eq!(ours, reference, "print and filament profiles for {printer}");
    }
}
