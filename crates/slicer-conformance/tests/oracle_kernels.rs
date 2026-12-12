//! Geometry-kernel oracle recordings must stay complete and usable.

use std::collections::BTreeSet;

#[derive(serde::Deserialize)]
struct Recording {
    note: String,
    cases: Vec<Case>,
}

#[derive(serde::Deserialize)]
struct Case {
    name: String,
    request: serde_json::Value,
    response: serde_json::Value,
}

fn record() -> Recording {
    serde_json::from_str(include_str!("../corpus/oracle/kernels.json")).expect("valid record")
}

#[test]
fn kernel_record_covers_the_required_oracle_functions() {
    let record = record();
    assert_ne!(record.note, "");
    assert_eq!(record.cases.len(), 17);
    let mut functions = BTreeSet::new();
    for case in &record.cases {
        functions.insert(case.request["fn"].as_str().expect("fn string"));
        assert!(
            case.response.get("error").is_none(),
            "{} recorded an error: {:?}",
            case.name,
            case.response
        );
    }
    for required in [
        "clipper_offset",
        "clipper_boolean",
        "slice",
        "voronoi",
        "sort",
    ] {
        assert!(functions.contains(required), "missing {required}");
    }
}

#[test]
fn offset_and_slice_records_hold_expected_geometry() {
    let record = record();
    let outward = record
        .cases
        .iter()
        .find(|c| c.name == "offset-square-out-miter")
        .expect("outward offset case");
    assert_eq!(
        outward.response["polygons"][0][0],
        serde_json::json!([10_000_001, 0])
    );

    let mid = record
        .cases
        .iter()
        .find(|c| c.name == "slice-cube-mid")
        .expect("mid slice case");
    let polygon = mid.response["polygons"][0].as_array().expect("polygon");
    assert_eq!(polygon.len(), 8, "cube slice is an 8-vertex square");
    assert_eq!(
        mid.response["polygons"].as_array().expect("polygons").len(),
        1
    );
}

#[test]
fn sort_record_is_ordered() {
    let record = record();
    let case = record
        .cases
        .iter()
        .find(|c| c.name == "sort-stable-ties")
        .expect("sort case");
    assert_eq!(case.response["ids"], serde_json::json!([4, 2, 3, 1, 5]));
}
