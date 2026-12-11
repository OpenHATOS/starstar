//! Fixtures must match the OpenAPI contract and parse into the server's types.

use std::path::PathBuf;

use jsonschema::Validator;
use serde_json::Value;
use starstar_api::connect::frame::PrinterMessage;
use starstar_api::connect::wire::{Command, Event, RegisterRequest, SegmentRequest, Telemetry};

fn openapi() -> Value {
    let path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/printer-connect/openapi.yaml");
    let text =
        std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
    serde_yaml::from_str(&text).expect("openapi.yaml is valid YAML")
}

fn fixtures() -> Vec<(String, Value)> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/connect/fixtures");
    let mut files = Vec::new();
    for entry in std::fs::read_dir(&dir).expect("fixtures directory") {
        let path = entry.expect("fixture entry").path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let text = std::fs::read_to_string(&path).expect("fixture is readable");
        files.push((
            name,
            serde_json::from_str(&text).expect("fixture is valid JSON"),
        ));
    }
    files.sort_by(|a, b| a.0.cmp(&b.0));
    assert!(files.len() >= 20, "fixtures are present");
    files
}

/// A validator for one `components/schemas` entry, with all sibling schemas
/// available so internal `$ref`s resolve.
fn validator(document: &Value, name: &str) -> Validator {
    let schemas = document["components"]["schemas"].clone();
    let root = serde_json::json!({
        "$ref": format!("#/components/schemas/{name}"),
        "components": { "schemas": schemas },
    });
    jsonschema::validator_for(&root).unwrap_or_else(|e| panic!("compile {name}: {e}"))
}

fn validate(validator: &Validator, fixture: &str, value: &Value) {
    if let Err(error) = validator.validate(value) {
        panic!("{fixture} does not match the contract: {error}");
    }
}

#[test]
fn every_fixture_matches_the_openapi_schema() {
    let document = openapi();
    let mut checked = 0;
    for (name, value) in fixtures() {
        match name.as_str() {
            "commands.json" => {
                let command = validator(&document, "Command");
                let items = value.as_array().expect("commands is an array");
                for item in items {
                    validate(&command, &name, item);
                }
            }
            "register_request.json" => {
                validate(&validator(&document, "RegisterRequest"), &name, &value);
            }
            _ if name.starts_with("telemetry_") => {
                validate(&validator(&document, "Telemetry"), &name, &value);
            }
            _ if name.starts_with("event_") => {
                validate(&validator(&document, "Event"), &name, &value);
            }
            _ if name.starts_with("segment_") => {
                validate(&validator(&document, "SegmentRequest"), &name, &value);
            }
            other => panic!("fixture {other} has no schema mapping"),
        }
        checked += 1;
    }
    assert_eq!(checked, fixtures().len());
}

#[test]
fn fixtures_parse_into_the_server_types() {
    for (name, value) in fixtures() {
        match name.as_str() {
            "commands.json" => {
                let commands: Vec<Command> = serde_json::from_value(value).expect("commands parse");
                assert!(!commands.is_empty());
            }
            "register_request.json" => {
                serde_json::from_value::<RegisterRequest>(value).expect("register request parses");
            }
            _ if name.starts_with("telemetry_") => {
                serde_json::from_value::<Telemetry>(value).expect("telemetry parses");
            }
            _ if name.starts_with("event_") => {
                serde_json::from_value::<Event>(value).expect("event parses");
            }
            _ if name.starts_with("segment_") => {
                serde_json::from_value::<SegmentRequest>(value).expect("segment parses");
            }
            other => panic!("fixture {other} has no type mapping"),
        }
    }
}

#[test]
fn every_printer_fixture_decodes_as_a_printer_message() {
    // Telemetry, events and segment requests all share the WebSocket text
    // channel, where the keys tell them apart.
    for (name, value) in fixtures() {
        if name == "commands.json" || name == "register_request.json" {
            continue;
        }
        let text = serde_json::to_string(&value).unwrap();
        PrinterMessage::decode(&text).unwrap_or_else(|e| panic!("{name} does not decode: {e}"));
    }
}

#[test]
fn device_state_vocabulary_is_covered() {
    // The enum in the docs and the Rust type must stay in step; a new spelling
    // in a fixture would otherwise slip through as an unknown state.
    let document = openapi();
    let states = document["components"]["schemas"]["DeviceState"]["enum"]
        .as_array()
        .expect("DeviceState enum");
    for state in states {
        let value = state.as_str().unwrap();
        let parsed: starstar_api::connect::wire::DeviceState =
            serde_json::from_value(Value::String(value.to_owned()))
                .unwrap_or_else(|e| panic!("DeviceState {value} does not parse: {e}"));
        let rendered = serde_json::to_value(parsed).unwrap();
        assert_eq!(rendered, *state, "DeviceState round-trips");
    }
}
