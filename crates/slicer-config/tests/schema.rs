//! The committed schema must describe the pinned `PrusaSlicer` 2.9.7 options.

use starstar_slicer_config::{OptionType, schema};

#[test]
fn schema_has_every_dumped_option() {
    let schema = schema();
    assert_eq!(schema.len(), 547);
    let keys: Vec<&str> = schema.options().map(|def| def.key.as_str()).collect();
    let mut sorted = keys.clone();
    sorted.sort_unstable();
    assert_eq!(keys, sorted, "options are key sorted");
}

#[test]
fn schema_spot_checks_defaults_and_types() {
    let schema = schema();
    let layer_height = schema.get("layer_height").expect("layer height");
    assert_eq!(layer_height.option_type, OptionType::Float);
    assert_eq!(layer_height.default, "0.3");
    let perimeters = schema.get("perimeters").expect("perimeters");
    assert_eq!(perimeters.option_type, OptionType::Int);
    assert_eq!(perimeters.default, "3");
    let thumbnails = schema.get("thumbnails").expect("thumbnails");
    assert_eq!(thumbnails.option_type, OptionType::String);
}

#[test]
fn schema_enums_have_values_and_labels() {
    let schema = schema();
    let mut enums = 0;
    for def in schema.options() {
        if def.is_enum() {
            enums += 1;
            assert!(
                !def.enum_values.is_empty(),
                "{} has no enum values",
                def.key
            );
            assert_eq!(
                def.enum_values.len(),
                def.enum_labels.len(),
                "{} labels",
                def.key
            );
            for value in def.default.split(',').filter(|value| !value.is_empty()) {
                assert!(
                    def.enum_values.iter().any(|enum_value| enum_value == value),
                    "{} default {} is not an enum value",
                    def.key,
                    def.default
                );
            }
        }
    }
    assert_eq!(enums, 43);
    let fill = schema.get("fill_pattern").expect("fill pattern");
    assert_eq!(fill.default, "stars");
    assert!(fill.enum_values.contains(&"gyroid".to_owned()));
}
