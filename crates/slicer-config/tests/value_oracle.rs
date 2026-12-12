//! Parse and serialize cases recorded from `PrusaSlicer` 2.9.7 `ConfigOption` objects.

use serde::Deserialize;
use starstar_slicer_config::schema;
use starstar_slicer_config::value::{parse, serialize};

#[derive(Deserialize)]
struct Record {
    key: String,
    input: String,
    ok: bool,
    #[serde(default)]
    output: String,
    #[serde(default)]
    error: String,
}

fn records() -> Vec<Record> {
    serde_json::from_str(include_str!("data/config_values.json")).expect("valid recording")
}

#[test]
fn recorded_values_match_prusaslicer() {
    let schema = schema();
    let mut checked = 0;
    for record in records() {
        let Some(def) = schema.get(&record.key) else {
            continue;
        };
        checked += 1;
        let parsed = parse(def, &record.input);
        if record.ok {
            let value = parsed.unwrap_or_else(|error| {
                panic!(
                    "{} {:?} should parse: {error}; expected {:?}",
                    record.key, record.input, record.output
                )
            });
            let written = serialize(&value).expect("serializable");
            assert_eq!(
                written, record.output,
                "{} {:?} serialization mismatch",
                record.key, record.input
            );
        } else {
            assert!(
                parsed.is_err(),
                "{} {:?} should fail ({})",
                record.key,
                record.input,
                record.error
            );
        }
    }
    assert!(checked >= 70, "checked {checked} cases");
}
