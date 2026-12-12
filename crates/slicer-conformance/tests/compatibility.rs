//! Compatibility lists must match `PrusaSlicer`'s profile query.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::process::Command;

use serde::Deserialize;
use starstar_slicer_config::condition::evaluate_config;
use starstar_slicer_config::preset::PresetBundle;
use starstar_slicer_config::schema;

#[derive(Deserialize)]
struct Query {
    print_profiles: Vec<PrintProfile>,
}

#[derive(Deserialize)]
struct PrintProfile {
    name: String,
    #[allow(dead_code)]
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

fn reference_prints(printer: &str) -> BTreeSet<String> {
    let output = Command::new("flatpak")
        .args([
            "run",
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
    query
        .print_profiles
        .into_iter()
        .map(|profile| profile.name)
        .collect()
}

fn compatible_prints(bundle: &PresetBundle, printer_name: &str) -> BTreeSet<String> {
    let printer = bundle.resolve("printer", printer_name).expect("printer");
    let mut values = BTreeMap::new();
    for def in schema().options() {
        values.insert(def.key.clone(), def.default.clone());
    }
    values.extend(printer.values.clone());

    let mut out = BTreeSet::new();
    for print_name in bundle.selectable_names("print") {
        let print = bundle.resolve("print", &print_name).expect("print");
        let explicit = print.get("compatible_printers").unwrap_or("");
        let listed: BTreeSet<&str> = explicit
            .split(';')
            .map(|item| item.trim().trim_matches('"'))
            .filter(|item| !item.is_empty())
            .collect();
        let compatible = if !listed.is_empty() {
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
        if compatible {
            out.insert(print_name);
        }
    }
    out
}

#[test]
#[ignore = "needs PrusaSlicer 2.9.7 flatpak"]
fn compatible_prints_match_reference_for_every_corpus_printer() {
    let bundle = bundle();
    let printers = corpus_printers();
    assert_ne!(printers.len(), 0);
    for printer in printers {
        let reference = reference_prints(&printer);
        let ours = compatible_prints(&bundle, &printer);
        let missing: Vec<_> = reference.difference(&ours).collect();
        let extra: Vec<_> = ours.difference(&reference).collect();
        assert!(
            missing.is_empty() && extra.is_empty(),
            "{printer}: missing {missing:?}, extra {extra:?}"
        );
    }
}
