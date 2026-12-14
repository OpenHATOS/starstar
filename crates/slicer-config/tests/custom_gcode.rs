//! Custom G-code section expansion.

use std::collections::BTreeMap;

use starstar_slicer_config::custom_gcode::{
    before_layer_gcode, color_change_gcode, end_filament_gcode, end_gcode, expand_section,
    layer_gcode, start_filament_gcode, start_gcode, toolchange_gcode,
};
use starstar_slicer_config::placeholder::Context;
use starstar_slicer_config::value::Value;

fn floats(values: &[f64]) -> Value {
    Value::Floats(values.iter().copied().map(Some).collect())
}

fn config_with_notes() -> BTreeMap<String, Value> {
    let mut config = BTreeMap::new();
    config.insert("printer_notes".to_owned(), Value::String("MK4".to_owned()));
    config.insert("max_print_height".to_owned(), Value::Float(Some(220.0)));
    config
}

#[test]
fn start_gcode_expands_mk4_m555() {
    // `Original Prusa MK4 Input Shaper 0.4 nozzle` start script, M555 only.
    // `print_bed_max` is config; the first-layer box is a section variable.
    let template = "M555 X{(min(print_bed_max[0], first_layer_print_min[0] + 32) - 32)} Y{(max(0, first_layer_print_min[1]) - 4)} W{((min(print_bed_max[0], max(first_layer_print_min[0] + 32, first_layer_print_max[0])))) - ((min(print_bed_max[0], first_layer_print_min[0] + 32) - 32))} H{((first_layer_print_max[1])) - ((max(0, first_layer_print_min[1]) - 4))}";
    let mut config = BTreeMap::new();
    config.insert("print_bed_max".to_owned(), floats(&[250.0, 210.0]));
    let mut variables = BTreeMap::new();
    variables.insert("first_layer_print_min".to_owned(), floats(&[10.0, 20.0]));
    variables.insert("first_layer_print_max".to_owned(), floats(&[80.0, 90.0]));
    let expanded = start_gcode(template, &variables, &config, &mut Context::new()).unwrap();
    assert_eq!(expanded, "M555 X10 Y16 W70 H74");
}

#[test]
fn end_gcode_prefers_section_layer_over_config() {
    let mut config = config_with_notes();
    config.insert("layer_z".to_owned(), Value::Float(Some(9.0)));
    let mut variables = BTreeMap::new();
    variables.insert("layer_z".to_owned(), Value::Float(Some(0.2)));
    variables.insert("max_layer_z".to_owned(), Value::Float(Some(1.0)));
    let expanded = end_gcode(
        "{layer_z} {max_print_height} {printer_notes}",
        &variables,
        &config,
        &mut Context::new(),
    )
    .unwrap();
    assert_eq!(expanded, "0.2 220 MK4");
}

#[test]
fn start_filament_gcode_sees_extruder_and_config() {
    let mut variables = BTreeMap::new();
    variables.insert("filament_extruder_id".to_owned(), Value::Int(Some(1)));
    variables.insert("layer_z".to_owned(), Value::Float(Some(0.4)));
    let expanded = start_filament_gcode(
        "T{filament_extruder_id} {printer_notes}",
        &variables,
        &config_with_notes(),
        &mut Context::new(),
    )
    .unwrap();
    assert_eq!(expanded, "T1 MK4");
}

#[test]
fn before_layer_gcode_sees_layer_num() {
    let mut variables = BTreeMap::new();
    variables.insert("layer_num".to_owned(), Value::Int(Some(3)));
    variables.insert("layer_z".to_owned(), Value::Float(Some(0.6)));
    let expanded = before_layer_gcode(
        ";{layer_num} {printer_notes}",
        &variables,
        &config_with_notes(),
        &mut Context::new(),
    )
    .unwrap();
    assert_eq!(expanded, ";3 MK4");
}

#[test]
fn layer_gcode_sees_layer_z() {
    let mut variables = BTreeMap::new();
    variables.insert("layer_z".to_owned(), Value::Float(Some(1.2)));
    let expanded = layer_gcode(
        ";Z{layer_z} {printer_notes}",
        &variables,
        &config_with_notes(),
        &mut Context::new(),
    )
    .unwrap();
    assert_eq!(expanded, ";Z1.2 MK4");
}

#[test]
fn end_filament_then_end_gcode_concatenate() {
    let mut variables = BTreeMap::new();
    variables.insert("filament_extruder_id".to_owned(), Value::Int(Some(0)));
    variables.insert("layer_z".to_owned(), Value::Float(Some(0.2)));
    variables.insert("max_layer_z".to_owned(), Value::Float(Some(1.0)));
    let config = config_with_notes();
    let mut ctx = Context::new();
    let filament = end_filament_gcode(
        "; filament {filament_extruder_id}\n",
        &variables,
        &config,
        &mut ctx,
    )
    .unwrap();
    let end = end_gcode(
        "; end {layer_z} {printer_notes}\n",
        &variables,
        &config,
        &mut ctx,
    )
    .unwrap();
    assert_eq!(format!("{filament}{end}"), "; filament 0\n; end 0.2 MK4\n");
}

#[test]
fn toolchange_and_color_change_extruders() {
    let mut tool = BTreeMap::new();
    tool.insert("previous_extruder".to_owned(), Value::Int(Some(0)));
    tool.insert("next_extruder".to_owned(), Value::Int(Some(1)));
    tool.insert("toolchange_z".to_owned(), Value::Float(Some(0.4)));
    let expanded = toolchange_gcode(
        "T{previous_extruder}->{next_extruder} Z{toolchange_z} {printer_notes}",
        &tool,
        &config_with_notes(),
        &mut Context::new(),
    )
    .unwrap();
    assert_eq!(expanded, "T0->1 Z0.4 MK4");

    let mut color = BTreeMap::new();
    color.insert("color_change_extruder".to_owned(), Value::Int(Some(1)));
    let expanded = color_change_gcode(
        "M600 T{color_change_extruder}",
        &color,
        &config_with_notes(),
        &mut Context::new(),
    )
    .unwrap();
    assert_eq!(expanded, "M600 T1");
}

#[test]
fn placeholder_matrix_expressions() {
    let cases = [
        ("{2 + 3 * 4}", "14", false),
        ("{1 < 2 ? \"yes\" : \"no\"}", "yes", false),
        ("{if true}on{else}off{endif}", "on", false),
        ("{if false}a{elsif true}b{else}c{endif}", "b", false),
        // `=~` is `boost::regex_match`: the pattern must cover the whole string.
        ("{(\"abc\" =~ /b/) ? \"match\" : \"no\"}", "no", false),
        ("{min(3, 5)} {max(3, 5)}", "3 5", false),
        ("{local x = 5}{global y = 6}{x + y}", "11", true),
    ];
    let config = BTreeMap::new();
    let variables = BTreeMap::new();
    for (template, expected, globals) in cases {
        let mut ctx = if globals {
            Context::with_globals()
        } else {
            Context::new()
        };
        let expanded = expand_section(template, &variables, &config, &mut ctx).unwrap();
        assert_eq!(expanded, expected, "{template}");
    }
}

#[test]
fn empty_template_stays_empty() {
    let config = BTreeMap::new();
    let variables = BTreeMap::new();
    let expanded = expand_section("", &variables, &config, &mut Context::new()).unwrap();
    assert_eq!(expanded, "");
}

#[test]
fn missing_variable_keeps_parse_error_shape() {
    let config = BTreeMap::new();
    let variables = BTreeMap::new();
    let error =
        expand_section("{missing_key}", &variables, &config, &mut Context::new()).unwrap_err();
    assert!(
        error.to_string().starts_with("Parsing error at line 1:"),
        "{error}"
    );
}
