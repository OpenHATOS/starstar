//! Flat configuration output must match `PrusaSlicer`'s `--save`.

use std::path::PathBuf;

use starstar_slicer_config::flat::FlatConfig;
use starstar_slicer_config::preset::PresetBundle;
use starstar_slicer_conformance::flat_key;

fn corpus() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("corpus")
}

fn bundle() -> PresetBundle {
    PresetBundle::load(&corpus().join("datadir/vendor/PrusaResearch.ini")).expect("vendor bundle")
}

fn flat_cases() -> Vec<(String, String, String)> {
    let text = std::fs::read_to_string(corpus().join("manifest.toml")).expect("manifest");
    let manifest: toml::Value = toml::from_str(&text).expect("manifest");
    let mut cases = Vec::new();
    for case in manifest["cases"].as_array().expect("cases") {
        if case["suite"].as_str() == Some("flat-sweep") {
            cases.push((
                case["printer"].as_str().expect("printer").to_owned(),
                case["print"].as_str().expect("print").to_owned(),
                case["filament"].as_str().expect("filament").to_owned(),
            ));
        }
    }
    cases
}

#[test]
fn multi_extruder_preset_and_overrides_are_normalized() {
    let bundle = bundle();
    let (_, print, _) = flat_cases().into_iter().next().unwrap();
    let mut config = FlatConfig::new(
        &bundle,
        &print,
        "Prusament PLA @XL",
        "Original Prusa XL - 2T 0.4 nozzle",
    )
    .unwrap();
    let ini = config.to_ini().unwrap();
    let temperatures = ini
        .lines()
        .find(|line| line.starts_with("temperature = "))
        .unwrap();
    assert_eq!(
        temperatures
            .trim_start_matches("temperature = ")
            .split(',')
            .count(),
        2
    );
    let overrides = [
        ("spiral_vase".to_owned(), "1".to_owned()),
        ("min_bead_width".to_owned(), "0%".to_owned()),
    ]
    .into_iter()
    .collect();
    config.apply_overrides(&overrides).unwrap();
    let ini = config.to_ini().unwrap();
    assert!(ini.contains("perimeters = 1\n"));
    assert!(ini.contains("top_solid_layers = 0\n"));
    assert!(ini.contains("fill_density = 0%\n"));
    assert!(ini.contains("min_bead_width = 0.001%\n"));
}

#[test]
fn preset_and_flat_entry_modes_emit_the_same_config_block() {
    let bundle = bundle();
    let (printer, print, filament) = flat_cases().into_iter().next().expect("flat case");
    let path = corpus()
        .join("flat")
        .join(format!("{}.ini", flat_key(&printer, &print, &filament)));
    let flat = FlatConfig::from_ini(&std::fs::read_to_string(path).expect("flat file"))
        .expect("parse flat");
    let presets = FlatConfig::new(&bundle, &print, &filament, &printer).expect("presets config");
    assert_eq!(
        presets.config_block().unwrap(),
        flat.config_block().unwrap(),
        "{printer} / {print} / {filament}"
    );
}

#[test]
fn flat_config_matches_saved_files() {
    let bundle = bundle();
    let cases = flat_cases();
    assert_ne!(cases.len(), 0);
    for (printer, print, filament) in cases {
        let path = corpus()
            .join("flat")
            .join(format!("{}.ini", flat_key(&printer, &print, &filament)));
        let expected = std::fs::read_to_string(&path).expect("flat file");
        let expected = expected.split_once('\n').map_or("", |(_, rest)| rest);
        let ours = FlatConfig::new(&bundle, &print, &filament, &printer)
            .unwrap_or_else(|error| panic!("{printer} / {print} / {filament}: {error}"))
            .to_ini()
            .expect("serialize");
        if ours != expected {
            let ours_keys: std::collections::BTreeSet<_> = ours
                .lines()
                .filter_map(|line| line.split_once(" = ").map(|(k, _)| k))
                .collect();
            let expected_keys: std::collections::BTreeSet<_> = expected
                .lines()
                .filter_map(|line| line.split_once(" = ").map(|(k, _)| k))
                .collect();
            let missing: Vec<_> = expected_keys.difference(&ours_keys).collect();
            let extra: Vec<_> = ours_keys.difference(&expected_keys).collect();
            let differing: Vec<_> = ours
                .lines()
                .zip(expected.lines())
                .filter(|(ours, expected)| ours != expected)
                .take(3)
                .collect();
            panic!(
                "flat config mismatch for {printer} / {print} / {filament}: missing {missing:?}, extra {extra:?}; diff {differing:#?}"
            );
        }
    }
}
