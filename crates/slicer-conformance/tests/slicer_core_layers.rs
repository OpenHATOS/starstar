//! M4 pipeline skeleton check: verify `Print` / `PrintObject` layer Z heights
//! and non-empty slices against all 30 `vertical-slice` reference goldens.

use std::collections::BTreeMap;
use std::io::Read;
use std::path::PathBuf;

use starstar_slicer_config::flat::FlatConfig;
use starstar_slicer_config::preset::PresetBundle;
use starstar_slicer_core::Print;
use starstar_slicer_mesh::load_model;

fn corpus() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("corpus")
}

fn read_golden(case_id: &str) -> String {
    let filename = format!("{}.gcode.zst", case_id.replace('/', "__"));
    let path = corpus().join("golden").join(filename);
    let file = std::fs::File::open(&path)
        .unwrap_or_else(|e| panic!("open golden {}: {e}", path.display()));
    let mut decoder = zstd::Decoder::new(file).expect("zstd decoder");
    let mut text = String::new();
    decoder.read_to_string(&mut text).expect("decode golden");
    text
}

fn extract_layer_zs(gcode: &str) -> Vec<f64> {
    gcode
        .lines()
        .filter_map(|line| line.strip_prefix(";Z:"))
        .map(|raw| raw.trim().parse::<f64>().expect("valid ;Z: float"))
        .collect()
}

#[test]
fn vertical_slice_layer_heights_match_goldens() {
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

        let mesh = load_model(&corpus().join(model_rel)).expect("load model");
        let mut print = Print::new(config);
        print.add_object(model_rel, mesh, Some([100.0, 100.0]));
        print.process().expect("print.process()");

        let golden = read_golden(case_id);
        let expected_zs = extract_layer_zs(&golden);
        let actual_zs: Vec<f64> = print.objects[0]
            .layers
            .iter()
            .map(|layer| layer.print_z)
            .collect();

        assert_eq!(
            actual_zs.len(),
            expected_zs.len(),
            "{case_id}: layer count mismatch (actual {}, expected {})",
            actual_zs.len(),
            expected_zs.len()
        );
        for (idx, (actual, expected)) in actual_zs.iter().zip(expected_zs.iter()).enumerate() {
            assert!(
                (actual - expected).abs() < 1e-4,
                "{case_id} layer {idx}: actual Z {actual} != expected Z {expected}"
            );
        }
        for (idx, layer) in print.objects[0].layers.iter().enumerate() {
            assert!(
                !layer.lslices.is_empty(),
                "{case_id} layer {idx} (z={}) produced empty lslices",
                layer.print_z
            );
        }
    }
}
