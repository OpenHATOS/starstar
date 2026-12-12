//! The trailing config block must match the reference G-code.

use std::io::Read;
use std::path::PathBuf;

use starstar_slicer_config::flat::FlatConfig;
use starstar_slicer_config::preset::PresetBundle;

fn corpus() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("corpus")
}

#[test]
fn config_block_matches_reference_for_one_case() {
    let manifest: toml::Value =
        toml::from_str(&std::fs::read_to_string(corpus().join("manifest.toml")).unwrap()).unwrap();
    let case = manifest["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|case| case["id"].as_str().unwrap().ends_with("presets-038fae1f"))
        .expect("known case");
    let printer = case["printer"].as_str().unwrap();
    let print = case["print"].as_str().unwrap();
    let filament = case["filament"].as_str().unwrap();

    let bundle =
        PresetBundle::load(&corpus().join("datadir/vendor/PrusaResearch.ini")).expect("bundle");
    let mut config = FlatConfig::new(&bundle, print, filament, printer).expect("flat config");
    let overrides = case["overrides"]
        .as_table()
        .unwrap()
        .iter()
        .map(|(key, value)| (key.clone(), value.as_str().unwrap().to_owned()))
        .collect();
    config.apply_overrides(&overrides).expect("overrides");

    let mut decoder = zstd::stream::read::Decoder::new(
        std::fs::File::open(
            corpus().join("golden/features__box-20__original-prusa-mk4-input-shaper-0-4-nozzle__0-10mm-fast-detail-mk4is-0-4__3d-fuel-pro-pctg-pg__presets-038fae1f.gcode.zst"),
        )
        .expect("golden"),
    )
    .expect("zstd");
    let mut text = String::new();
    decoder.read_to_string(&mut text).expect("decode");
    let start = text
        .find("; prusaslicer_config = begin\n")
        .expect("block start");
    let end = text[start..]
        .find("; prusaslicer_config = end\n")
        .map(|offset| start + offset + "; prusaslicer_config = end\n".len())
        .expect("block end");
    let expected = &text[start..end];

    let ours = config.config_block().expect("block");
    if ours != expected {
        let differing: Vec<_> = ours
            .lines()
            .zip(expected.lines())
            .filter(|(ours, expected)| ours != expected)
            .take(5)
            .collect();
        panic!("config block differs: {differing:#?}");
    }
}
