//! M2 gate: expand the full `start_gcode` / `end_gcode` (and filament
//! start/end scripts) of every `smoke` and `placeholder` corpus case and
//! compare against the reference goldens with `M73` lines removed.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::Read;
use std::path::PathBuf;

use starstar_slicer_config::custom_gcode::{
    end_filament_gcode, end_gcode, start_filament_gcode, start_gcode,
};
use starstar_slicer_config::flat::FlatConfig;
use starstar_slicer_config::placeholder::Context;
use starstar_slicer_config::preset::PresetBundle;
use starstar_slicer_config::value::Value;
use starstar_slicer_conformance::flat_key;
use starstar_slicer_conformance::sections::{Section, SectionId, split};

fn corpus() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("corpus")
}

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
}

fn floats(x: f64, y: f64) -> Value {
    Value::Floats(vec![Some(x), Some(y)])
}

fn strip_m73(text: &str) -> String {
    let mut out = String::new();
    for line in text.split_inclusive('\n') {
        if !line.starts_with("M73 ") {
            out.push_str(line);
        }
    }
    out
}

fn strip_objects_info(text: &str) -> String {
    let mut out = String::new();
    for line in text.split_inclusive('\n') {
        if !line.starts_with("; objects_info = ") {
            out.push_str(line);
        }
    }
    out
}

fn string_option<'a>(config: &'a FlatConfig, key: &str) -> &'a str {
    match config.get(key) {
        Some(Value::String(s)) => s.as_str(),
        other => panic!("expected string option for {key}, got {other:?}"),
    }
}

fn strings_option_first<'a>(config: &'a FlatConfig, key: &str) -> &'a str {
    match config.get(key) {
        Some(Value::Strings(values)) => values.first().map_or("", String::as_str),
        other => panic!("expected strings option for {key}, got {other:?}"),
    }
}

fn first_layer_temp(config: &FlatConfig) -> i32 {
    match config.get("first_layer_temperature") {
        Some(Value::Ints(values)) => values
            .first()
            .and_then(|v| *v)
            .expect("first_layer_temperature[0]"),
        Some(Value::Int(Some(v))) => *v,
        other => panic!("expected int(s) for first_layer_temperature, got {other:?}"),
    }
}

fn bed_bounds(config: &FlatConfig) -> ([f64; 2], [f64; 2], [f64; 2]) {
    let points = match config.get("bed_shape") {
        Some(Value::Points(pts)) if !pts.is_empty() => pts,
        other => panic!("expected non-empty bed_shape points, got {other:?}"),
    };
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for &[x, y] in points {
        min_x = min_x.min(x);
        min_y = min_y.min(y);
        max_x = max_x.max(x);
        max_y = max_y.max(y);
    }
    (
        [min_x, min_y],
        [max_x, max_y],
        [max_x - min_x, max_y - min_y],
    )
}

fn layer_z_stats(sections: &[Section<'_>]) -> (usize, f64, f64) {
    let mut count = 0usize;
    let mut last_z = None;
    let mut max_z = f64::NEG_INFINITY;
    for section in sections {
        if matches!(section.id, SectionId::Layer(_)) {
            count += 1;
            let text = std::str::from_utf8(section.text).expect("layer utf8");
            for line in text.lines() {
                if let Some(raw_z) = line.strip_prefix(";Z:") {
                    let z: f64 = raw_z.trim().parse().expect("valid ;Z: float");
                    last_z = Some(z);
                    max_z = max_z.max(z);
                }
            }
        }
    }
    assert!(count > 0, "expected at least one layer");
    (count, last_z.expect("last layer ;Z:"), max_z)
}

fn load_runtime_vars(table: &toml::Table, case_id: &str, variables: &mut BTreeMap<String, Value>) {
    let prefix = case_id.rsplit_once('/').map_or(case_id, |(head, _)| head);
    let entry = table
        .get(case_id)
        .or_else(|| table.get(prefix))
        .and_then(toml::Value::as_table);
    let Some(entry) = entry else {
        return;
    };
    for (key, value) in entry {
        let arr = value
            .as_array()
            .unwrap_or_else(|| panic!("fixture {case_id}.{key} must be array"));
        assert_eq!(arr.len(), 2, "fixture {case_id}.{key} must have 2 floats");
        let x = arr[0].as_float().expect("float");
        let y = arr[1].as_float().expect("float");
        variables.insert(key.clone(), floats(x, y));
    }
}

fn load_flat_config(bundle: &PresetBundle, case: &toml::Value) -> FlatConfig {
    let entry = case["entry"].as_str().expect("entry");
    let printer = case["printer"].as_str().expect("printer");
    let print = case["print"].as_str().expect("print");
    let filament = case["filament"].as_str().expect("filament");

    let mut config = match entry {
        "presets" => FlatConfig::new(bundle, print, filament, printer).expect("presets config"),
        "flat" => {
            let path = corpus()
                .join("flat")
                .join(format!("{}.ini", flat_key(printer, print, filament)));
            FlatConfig::from_ini(&std::fs::read_to_string(path).expect("flat ini"))
                .expect("parse flat ini")
        }
        other => panic!("unexpected entry mode {other}"),
    };

    if let Some(table) = case.get("overrides").and_then(toml::Value::as_table)
        && !table.is_empty()
    {
        let overrides: BTreeMap<String, String> = table
            .iter()
            .map(|(k, v)| (k.clone(), v.as_str().expect("override str").to_owned()))
            .collect();
        config.apply_overrides(&overrides).expect("apply overrides");
    }
    config
}

fn read_golden(case_id: &str) -> String {
    let filename = format!("{}.gcode.zst", case_id.replace('/', "__"));
    let path = corpus().join("golden").join(filename);
    let file = std::fs::File::open(&path)
        .unwrap_or_else(|e| panic!("open golden {}: {e}", path.display()));
    let mut decoder = zstd::stream::read::Decoder::new(file).expect("zstd decoder");
    let mut text = String::new();
    decoder
        .read_to_string(&mut text)
        .expect("decompress golden");
    text
}

fn assert_section_eq(case_id: &str, label: &str, actual: &str, expected: &str) {
    if actual != expected {
        let mut diff_info = String::new();
        for (idx, (a, e)) in actual.lines().zip(expected.lines()).enumerate() {
            if a != e {
                diff_info = format!(
                    "first diff at line {}: actual={a:?}, expected={e:?}",
                    idx + 1
                );
                break;
            }
        }
        panic!(
            "{case_id} {label} mismatch ({diff_info}):\n--- ACTUAL ---\n{actual}\n--- EXPECTED ---\n{expected}"
        );
    }
}

#[test]
fn smoke_and_placeholder_start_and_end_gcode_match_goldens() {
    let manifest_text =
        std::fs::read_to_string(corpus().join("manifest.toml")).expect("manifest.toml");
    let manifest: toml::Value = toml::from_str(&manifest_text).expect("parse manifest");
    let bundle =
        PresetBundle::load(&corpus().join("datadir/vendor/PrusaResearch.ini")).expect("bundle");

    let fixture_text =
        std::fs::read_to_string(fixtures().join("m2_runtime_vars.toml")).expect("runtime fixture");
    let fixture_table: toml::Table = toml::from_str(&fixture_text).expect("parse runtime fixture");

    let cases: Vec<&toml::Value> = manifest["cases"]
        .as_array()
        .expect("cases")
        .iter()
        .filter(|c| matches!(c["suite"].as_str(), Some("smoke" | "placeholder")))
        .collect();
    assert_eq!(cases.len(), 9, "expected 2 smoke + 7 placeholder cases");

    for case in cases {
        verify_case(case, &bundle, &fixture_table);
    }
}

fn verify_case(case: &toml::Value, bundle: &PresetBundle, fixture_table: &toml::Table) {
    let case_id = case["id"].as_str().expect("case id");
    let config = load_flat_config(bundle, case);
    let golden = read_golden(case_id);
    let sections = split(golden.as_bytes()).expect("split golden");

    let golden_start = sections
        .iter()
        .find(|s| s.id == SectionId::StartGcode)
        .expect("StartGcode section");
    let golden_end = sections
        .iter()
        .find(|s| s.id == SectionId::EndGcode)
        .expect("EndGcode section");
    let expected_start = strip_m73(std::str::from_utf8(golden_start.text).expect("start utf8"));
    let expected_end = strip_objects_info(&strip_m73(
        std::str::from_utf8(golden_end.text).expect("end utf8"),
    ));

    let (bed_min, bed_max, bed_size) = bed_bounds(&config);
    let (layer_count, layer_z, max_layer_z) = layer_z_stats(&sections);

    let mut start_vars = BTreeMap::new();
    start_vars.insert("print_bed_min".to_owned(), floats(bed_min[0], bed_min[1]));
    start_vars.insert("print_bed_max".to_owned(), floats(bed_max[0], bed_max[1]));
    start_vars.insert(
        "print_bed_size".to_owned(),
        floats(bed_size[0], bed_size[1]),
    );
    start_vars.insert("initial_tool".to_owned(), Value::Int(Some(0)));
    start_vars.insert("initial_extruder".to_owned(), Value::Int(Some(0)));
    start_vars.insert("current_extruder".to_owned(), Value::Int(Some(0)));
    start_vars.insert("filament_extruder_id".to_owned(), Value::Int(Some(0)));
    load_runtime_vars(fixture_table, case_id, &mut start_vars);

    let mut ctx = Context::with_globals();
    ctx.set_extruder_id(0);

    let expanded_start = start_gcode(
        string_option(&config, "start_gcode"),
        &start_vars,
        &config,
        &mut ctx,
    )
    .unwrap_or_else(|e| panic!("{case_id} start_gcode: {e}"));
    let expanded_start_filament = start_filament_gcode(
        strings_option_first(&config, "start_filament_gcode"),
        &start_vars,
        &config,
        &mut ctx,
    )
    .unwrap_or_else(|e| panic!("{case_id} start_filament_gcode: {e}"));

    let mut actual_start = String::from(";TYPE:Custom\n");
    actual_start.push_str(&expanded_start);
    actual_start.push('\n');
    if !expanded_start.contains("M109") {
        let temp = first_layer_temp(&config);
        writeln!(
            actual_start,
            "M109 S{temp} ; set temperature and wait for it to be reached"
        )
        .expect("write M109");
    }
    actual_start.push_str(
        "G21 ; set units to millimeters\n\
         G90 ; use absolute coordinates\n\
         M83 ; use relative distances for extrusion\n",
    );
    actual_start.push_str(&expanded_start_filament);
    actual_start.push('\n');
    actual_start.push_str("M107\n");

    assert_section_eq(case_id, "start_gcode", &actual_start, &expected_start);

    let mut end_vars = BTreeMap::new();
    let layer_num = i32::try_from(layer_count - 1).expect("layer_num");
    end_vars.insert("layer_num".to_owned(), Value::Int(Some(layer_num)));
    end_vars.insert("layer_z".to_owned(), Value::Float(Some(layer_z)));
    end_vars.insert("max_layer_z".to_owned(), Value::Float(Some(max_layer_z)));
    end_vars.insert("filament_extruder_id".to_owned(), Value::Int(Some(0)));

    let expanded_end_filament = end_filament_gcode(
        strings_option_first(&config, "end_filament_gcode"),
        &end_vars,
        &config,
        &mut ctx,
    )
    .unwrap_or_else(|e| panic!("{case_id} end_filament_gcode: {e}"));
    let expanded_end = end_gcode(
        string_option(&config, "end_gcode"),
        &end_vars,
        &config,
        &mut ctx,
    )
    .unwrap_or_else(|e| panic!("{case_id} end_gcode: {e}"));

    let mut actual_end = String::from(";TYPE:Custom\n");
    actual_end.push_str(&expanded_end_filament);
    actual_end.push('\n');
    actual_end.push_str(&expanded_end);
    actual_end.push('\n');

    assert_section_eq(case_id, "end_gcode", &actual_end, &expected_end);
}
