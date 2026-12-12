//! Compatibility expressions must parse and evaluate like `PrusaSlicer`.

use std::collections::BTreeMap;
use std::path::PathBuf;

use starstar_slicer_config::condition::{evaluate, evaluate_config};
use starstar_slicer_config::preset::PresetBundle;
use starstar_slicer_config::schema;
use starstar_slicer_config::value::Value;

fn bundle() -> PresetBundle {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../slicer-conformance/corpus/datadir/vendor/PrusaResearch.ini");
    PresetBundle::load(&path).expect("vendor bundle")
}

#[test]
fn evaluates_operators_and_indexing() {
    let mut values = BTreeMap::new();
    values.insert(
        "printer_notes".to_owned(),
        "PRINTER_VENDOR_PRUSA3D PRINTER_MODEL_MK4IS".to_owned(),
    );
    values.insert("nozzle_diameter".to_owned(), "0.4".to_owned());
    values.insert("single_extruder_multi_material".to_owned(), "1".to_owned());
    values.insert("printer_model".to_owned(), "MK4IS".to_owned());
    values.insert("nozzle_high_flow".to_owned(), "0".to_owned());

    assert!(evaluate_config(
        r"printer_notes=~/.*PRINTER_VENDOR_PRUSA3D.*/ and printer_notes=~/.*PRINTER_MODEL_MK4.*/ and nozzle_diameter[0]==0.4 and single_extruder_multi_material",
        &values
    )
    .unwrap());
    assert!(evaluate_config(
        r#"nozzle_diameter[0]!=0.6 and printer_model!="MK2SMM" and ! (printer_notes=~/.*MINI.*/)"#,
        &values
    )
    .unwrap());
    assert!(!evaluate_config(r"printer_notes=~/.*MINI.*/", &values).unwrap());
    assert!(evaluate_config(r"printer_notes!~/.*MINI.*/", &values).unwrap());

    let multiline = BTreeMap::from([(
        "printer_notes".to_owned(),
        "first\nPRINTER_MODEL_MINIIS\nlast".to_owned(),
    )]);
    assert!(evaluate_config(r"printer_notes=~/.*MINIIS.*/", &multiline).unwrap());
    let model = BTreeMap::from([("printer_model".to_owned(), "MK4S".to_owned())]);
    assert!(!evaluate_config(r"printer_model=~/(MK4|MK4IS)/", &model).unwrap());
    let single = BTreeMap::from([("nozzle_diameter".to_owned(), "0.4".to_owned())]);
    assert!(evaluate_config("nozzle_diameter[5]==0.4", &single).unwrap());
    let core = BTreeMap::from([("printer_model".to_owned(), "COREONE".to_owned())]);
    assert!(evaluate_config(r"printer_model =~ /(?x)COREONE # trailing comment/", &core).unwrap());
    assert!(
        !evaluate_config(r"printer_model =~ /(?x)COREONE # trailing comment/", &model).unwrap()
    );
}

#[test]
fn matches_full_regex_and_signed_values() {
    let values = BTreeMap::from([
        ("printer_model".to_owned(), "COREONEL".to_owned()),
        ("printer_notes".to_owned(), "a/b".to_owned()),
        ("z_offset".to_owned(), "-0.1".to_owned()),
        ("nozzle_diameter".to_owned(), "0.4".to_owned()),
    ]);
    assert!(!evaluate_config("printer_model =~ /COREONE/", &values).unwrap());
    assert!(evaluate_config("printer_model !~ /COREONE/", &values).unwrap());
    assert!(evaluate_config(r"printer_notes =~ /a\/b/", &values).unwrap());
    let multiline = BTreeMap::from([(
        "printer_notes".to_owned(),
        "first\\nMINIIS\\nlast".to_owned(),
    )]);
    assert!(evaluate_config(r"printer_notes =~ /.*MINIIS.*/", &multiline).unwrap());
    assert!(evaluate_config("z_offset == -0.1 and num_extruders == +1", &values).unwrap());
    assert!(evaluate_config("0.001 == 1e-3", &values).unwrap());
}

#[test]
fn evaluates_lookup_closure() {
    let result = evaluate("number > 2 and flag", &|key| match key {
        "number" => Some(Value::Float(Some(3.5))),
        "flag" => Some(Value::Bool(true)),
        _ => None,
    })
    .unwrap();
    assert!(result);
}

#[test]
fn every_vendor_condition_parses_and_evaluates() {
    let bundle = bundle();
    let printer = bundle
        .resolve("printer", "Original Prusa MK4 Input Shaper 0.4 nozzle")
        .expect("MK4 printer");
    let print = bundle
        .resolve("print", "0.20mm SPEED @MK4IS 0.4")
        .expect("MK4 speed print");
    let mut values = BTreeMap::new();
    for def in schema().options() {
        values.insert(def.key.clone(), def.default.clone());
    }
    values.extend(printer.values.clone());
    values.extend(print.values.clone());
    values.insert("notes".to_owned(), String::new());

    let mut checked = 0;
    for kind in ["print", "filament", "printer"] {
        for name in bundle.selectable_names(kind) {
            let preset = bundle.resolve(kind, &name).expect("resolved preset");
            for key in [
                "compatible_printers_condition",
                "compatible_prints_condition",
            ] {
                if let Some(condition) = preset.get(key) {
                    if condition.trim().is_empty() {
                        continue;
                    }
                    evaluate_config(condition, &values).unwrap_or_else(|error| {
                        panic!("{kind} {name:?} {key}: {error}\n{condition}")
                    });
                    checked += 1;
                }
            }
        }
    }
    assert!(checked > 400, "checked {checked} conditions");
}
