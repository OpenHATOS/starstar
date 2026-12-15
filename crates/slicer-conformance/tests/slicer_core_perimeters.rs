//! M4 classic perimeter generator check across all 30 `vertical-slice` cases.

use std::collections::BTreeMap;
use std::path::PathBuf;

use starstar_slicer_config::flat::FlatConfig;
use starstar_slicer_config::preset::PresetBundle;
use starstar_slicer_config::value::Value;
use starstar_slicer_core::{ExtrusionEntity, ExtrusionRole, Print};
use starstar_slicer_mesh::load_model;

fn corpus() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("corpus")
}

#[test]
fn vertical_slice_classic_perimeters_match_requested_counts() {
    let manifest_text =
        std::fs::read_to_string(corpus().join("manifest.toml")).expect("read manifest.toml");
    let manifest: toml::Value = toml::from_str(&manifest_text).expect("parse manifest");
    let bundle =
        PresetBundle::load(&corpus().join("datadir/vendor/PrusaResearch.ini")).expect("bundle");

    let cases: Vec<&toml::Value> = manifest["cases"]
        .as_array()
        .expect("cases")
        .iter()
        .filter(|c| c["suite"].as_str() == Some("vertical-slice"))
        .collect();
    assert_eq!(cases.len(), 30, "expected 30 vertical-slice cases");

    for case in cases {
        let case_id = case["id"].as_str().expect("id");
        let printer = case["printer"].as_str().expect("printer");
        let print_name = case["print"].as_str().expect("print");
        let filament = case["filament"].as_str().expect("filament");
        let model_rel = case["models"]
            .as_array()
            .and_then(|arr| arr.first())
            .and_then(toml::Value::as_str)
            .expect("model path");

        let mut config =
            FlatConfig::new(&bundle, print_name, filament, printer).expect("flat config");
        let overrides: BTreeMap<String, String> = case["overrides"]
            .as_table()
            .expect("overrides")
            .iter()
            .map(|(k, v)| (k.clone(), v.as_str().expect("override value").to_owned()))
            .collect();
        config.apply_overrides(&overrides).expect("apply overrides");

        let requested_perimeters = match config.get("perimeters") {
            Some(Value::Int(Some(n))) => usize::try_from(*n).expect("positive perimeters"),
            other => panic!("{case_id}: unexpected perimeters {other:?}"),
        };

        let mesh = load_model(&corpus().join(model_rel)).expect("load model");
        let mut print = Print::new(config);
        print.add_object(model_rel, mesh, Some([100.0, 100.0]));
        print.process().expect("print.process()");

        let layers = &print.objects[0].layers;
        assert!(!layers.is_empty(), "{case_id}: expected layers");

        for (layer_idx, layer) in layers.iter().enumerate() {
            let region = &layer.regions[0];
            assert!(
                !region.perimeters.is_empty(),
                "{case_id} layer {layer_idx}: expected perimeters"
            );
            assert!(
                !region.fill_expolygons.is_empty(),
                "{case_id} layer {layer_idx}: expected fill_expolygons"
            );

            let roles: Vec<ExtrusionRole> = region
                .perimeters
                .entities
                .iter()
                .filter_map(|e| match e {
                    ExtrusionEntity::Loop(l) => l.paths.first().map(|p| p.attrs.role),
                    _ => None,
                })
                .collect();

            if layer_idx > 0 && layer_idx + 1 < layers.len() {
                let ext_count = roles
                    .iter()
                    .filter(|r| **r == ExtrusionRole::ExternalPerimeter)
                    .count();
                let int_count = roles
                    .iter()
                    .filter(|r| **r == ExtrusionRole::Perimeter)
                    .count();
                if model_rel.ends_with("box-20.stl") {
                    assert_eq!(
                        ext_count, 1,
                        "{case_id} layer {layer_idx}: 1 external perimeter"
                    );
                    assert_eq!(
                        int_count,
                        requested_perimeters - 1,
                        "{case_id} layer {layer_idx}: internal perimeters"
                    );
                } else {
                    assert!(
                        ext_count >= layer.lslices.len(),
                        "{case_id} layer {layer_idx}: expected >= {} external perimeters, got {ext_count}",
                        layer.lslices.len()
                    );
                    if requested_perimeters > 1 {
                        assert!(
                            int_count >= requested_perimeters - 1,
                            "{case_id} layer {layer_idx}: expected >= {} internal perimeters, got {int_count}",
                            requested_perimeters - 1
                        );
                    }
                }
            }
        }
    }
}
