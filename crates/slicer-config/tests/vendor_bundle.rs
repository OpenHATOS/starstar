//! The shipped Prusa Research vendor bundle must resolve through inheritance.

use std::path::PathBuf;

use starstar_slicer_config::preset::PresetBundle;

fn bundle() -> PresetBundle {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../slicer-conformance/corpus/datadir/vendor/PrusaResearch.ini");
    PresetBundle::load(&path).expect("vendor bundle")
}

#[test]
fn resolves_mk4_printer_and_speed_print() {
    let bundle = bundle();
    let printer = bundle
        .resolve("printer", "Original Prusa MK4 Input Shaper 0.4 nozzle")
        .expect("MK4 printer");
    assert_eq!(printer.get("printer_model"), Some("MK4IS"));
    assert_eq!(printer.get("nozzle_diameter"), Some("0.4"));

    let print = bundle
        .resolve("print", "0.20mm SPEED @MK4IS 0.4")
        .expect("MK4 speed print");
    assert_eq!(print.get("top_solid_infill_acceleration"), Some("1500"));
    let layer_height = print.get("layer_height").expect("inherited layer height");
    assert_eq!(layer_height, "0.2");
}

#[test]
fn every_selectable_preset_resolves() {
    let bundle = bundle();
    let mut count = 0;
    for kind in ["print", "filament", "printer"] {
        for name in bundle.selectable_names(kind) {
            bundle
                .resolve(kind, &name)
                .unwrap_or_else(|error| panic!("{kind} {name:?}: {error}"));
            count += 1;
        }
    }
    assert!(count > 300, "resolved {count} presets");
}
