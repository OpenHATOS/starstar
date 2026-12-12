//! Compatibility lists must match `PrusaSlicer`'s profile query.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::process::Command;

use serde::Deserialize;
use starstar_slicer_config::condition::evaluate_config;
use starstar_slicer_config::preset::{PresetBundle, ResolvedPreset};
use starstar_slicer_config::schema;
use starstar_slicer_config::value::unescape_strings;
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

fn compatible(
    preset: &ResolvedPreset,
    list_key: &str,
    condition_key: &str,
    target: &str,
    context: &BTreeMap<String, String>,
) -> bool {
    let listed = unescape_strings(preset.get(list_key).unwrap_or("")).expect("valid list");
    if listed.is_empty() {
        let condition = preset.get(condition_key).unwrap_or("");
        condition.trim().is_empty()
            || evaluate_config(condition, context)
                .unwrap_or_else(|error| panic!("preset {:?}: {error}", preset.name))
    } else {
        listed.iter().any(|name| name == target)
    }
}

fn compatible_prints(
    bundle: &PresetBundle,
    printer_name: &str,
) -> BTreeMap<String, BTreeSet<String>> {
    let printer = bundle.resolve("printer", printer_name).expect("printer");
    let mut values = BTreeMap::new();
    for def in schema().options() {
        values.insert(def.key.clone(), def.default.clone());
    }
    values.extend(printer.values.clone());

    let compatible_filaments: Vec<_> = bundle
        .selectable_names("filament")
        .into_iter()
        .map(|name| bundle.resolve("filament", &name).expect("filament"))
        .filter(|filament| {
            compatible(
                filament,
                "compatible_printers",
                "compatible_printers_condition",
                printer_name,
                &values,
            )
        })
        .collect();
    let mut out = BTreeMap::new();
    for print_name in bundle.selectable_names("print") {
        let print = bundle.resolve("print", &print_name).expect("print");
        let explicit = print.get("compatible_printers").unwrap_or("");
        let listed: BTreeSet<&str> = explicit
            .split(';')
            .map(|item| item.trim().trim_matches('"'))
            .filter(|item| !item.is_empty())
            .collect();
        let print_compatible = if !listed.is_empty() {
            listed.contains(printer_name)
        } else if let Some(condition) = print.get("compatible_printers_condition") {
            if condition.trim().is_empty() {
                true
            } else {
                evaluate_config(condition, &values).unwrap_or_else(|error| {
                    panic!("print {print_name:?} against {printer_name:?}: {error}")
                })
            }
        } else {
            true
        };
        if print_compatible {
            let mut print_values = values.clone();
            print_values.extend(print.values.clone());
            let mut filaments = BTreeSet::new();
            for filament in &compatible_filaments {
                if compatible(
                    filament,
                    "compatible_prints",
                    "compatible_prints_condition",
                    &print_name,
                    &print_values,
                ) {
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
        compatible_prints(&bundle(), &printer),
        reference_prints(&printer),
        "{printer}"
    );
}

#[test]
#[ignore = "needs PrusaSlicer 2.9.7 flatpak"]
fn compatible_prints_match_reference_for_every_corpus_printer() {
    let _reference = ReferenceSlicer::discover().expect("PrusaSlicer 2.9.7 required");
    let bundle = bundle();
    let printers = corpus_printers();
    assert_ne!(printers.len(), 0);
    for printer in printers {
        let reference = reference_prints(&printer);
        let ours = compatible_prints(&bundle, &printer);
        assert_eq!(ours, reference, "print and filament profiles for {printer}");
    }
}
