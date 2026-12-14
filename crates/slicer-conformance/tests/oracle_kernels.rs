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
    assert_eq!(record.cases.len(), 19);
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
fn wall_and_fill_recordings_cover_all_slicer_patterns() {
    let recordings: Recording =
        serde_json::from_str(include_str!("../corpus/oracle/fill-kernels.json"))
            .expect("valid fill recordings");
    let mut patterns = BTreeSet::new();
    let mut walls = BTreeSet::new();
    let mut ordinary_concentric = false;
    let mut variable_concentric = false;
    for case in &recordings.cases {
        assert!(case.response.get("error").is_none(), "{}", case.name);
        match case.request["fn"].as_str() {
            Some("arachne_walls") => {
                walls.insert(case.name.as_str());
                let groups = case.response["walls"].as_array().unwrap();
                assert!(
                    groups
                        .iter()
                        .any(|group| !group.as_array().unwrap().is_empty())
                );
            }
            Some("fill_pattern") => {
                let pattern = case.request["pattern"].as_str().unwrap();
                patterns.insert(pattern);
                if pattern == "concentric" {
                    if case.request["use_arachne"] == true {
                        let paths = case.response["paths"].as_array().unwrap();
                        assert!(paths.iter().all(|path| path["widths"].is_array()));
                        if case.request["density"] == 1.0 {
                            variable_concentric = paths.iter().any(|path| {
                                let widths = path["widths"].as_array().unwrap();
                                widths.windows(2).any(|pair| pair[0] != pair[1])
                            });
                        }
                    } else {
                        ordinary_concentric = true;
                    }
                }
                assert!(
                    !case.response["paths"].as_array().unwrap().is_empty(),
                    "{}",
                    case.name
                );
            }
            other => panic!("unexpected kernel {other:?}"),
        }
    }
    assert_eq!(walls, BTreeSet::from(["walls-square", "walls-thin"]));
    let thin = recordings
        .cases
        .iter()
        .find(|case| case.name == "walls-thin")
        .unwrap();
    let square = recordings
        .cases
        .iter()
        .find(|case| case.name == "walls-square")
        .unwrap();
    assert_ne!(thin.request, square.request);
    assert_eq!(thin.response["inner_contour"], serde_json::json!([]));
    assert!(
        thin.response["walls"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|group| group.as_array().unwrap())
            .flat_map(|line| line["junctions"].as_array().unwrap())
            .any(|junction| junction["width"].as_i64().unwrap() < 450_000)
    );
    assert!(ordinary_concentric && variable_concentric);
    for pattern in [
        "rectilinear",
        "monotonic",
        "monotoniclines",
        "alignedrectilinear",
        "grid",
        "triangles",
        "stars",
        "cubic",
        "line",
        "concentric",
        "honeycomb",
        "3dhoneycomb",
        "gyroid",
        "hilbertcurve",
        "archimedeanchords",
        "octagramspiral",
        "adaptivecubic",
        "supportcubic",
        "lightning",
        "zigzag",
    ] {
        assert!(patterns.contains(pattern), "missing {pattern}");
    }
}

#[test]
fn union_record_includes_both_operands() {
    let recording = record();
    let case = recording
        .cases
        .iter()
        .find(|case| case.name == "boolean-union-overlap")
        .unwrap();
    let contour = case.response["expolygons"][0]["contour"]
        .as_array()
        .unwrap();
    assert!(contour.iter().any(|point| point[0] == 15_000_000));
    assert!(contour.iter().any(|point| point[1] == 15_000_000));
    for name in ["boolean-union-reversed-clip", "boolean-union-empty-clip"] {
        let case = recording
            .cases
            .iter()
            .find(|case| case.name == name)
            .unwrap();
        let polygons = case.response["expolygons"].as_array().unwrap();
        assert_eq!(polygons.len(), 1, "{name}");
        let points = polygons[0]["contour"].as_array().unwrap();
        assert!(
            points
                .iter()
                .any(|point| point == &serde_json::json!([10_000_000, 10_000_000])),
            "{name}"
        );
    }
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

#[test]
fn sort_oracle_cases_match_stl_compat() {
    let record = record();
    let mut tested = 0usize;
    for case in &record.cases {
        if case.request["fn"].as_str() != Some("sort") {
            continue;
        }
        tested += 1;
        let mut items: Vec<(f64, i64)> = case.request["items"]
            .as_array()
            .expect("items array")
            .iter()
            .map(|entry| {
                (
                    entry["key"].as_f64().expect("numeric key"),
                    entry["id"].as_i64().expect("integer id"),
                )
            })
            .collect();
        starstar_slicer_geom::stl_compat::sort_by(&mut items, |a, b| a.0 < b.0);
        let actual: Vec<i64> = items.into_iter().map(|(_, id)| id).collect();
        let expected: Vec<i64> = case.response["ids"]
            .as_array()
            .expect("ids array")
            .iter()
            .map(|v| v.as_i64().expect("integer id"))
            .collect();
        assert_eq!(actual, expected, "case {}", case.name);
    }
    assert!(tested >= 2, "expected at least 2 sort oracle cases");
}

fn json_to_polygons(val: &serde_json::Value) -> starstar_slicer_geom::Polygons {
    val.as_array()
        .expect("polygons array")
        .iter()
        .map(|poly| {
            let pts = poly
                .as_array()
                .expect("polygon points")
                .iter()
                .map(|pt| {
                    starstar_slicer_geom::Point::new_scale(
                        pt[0].as_f64().expect("x"),
                        pt[1].as_f64().expect("y"),
                    )
                })
                .collect();
            starstar_slicer_geom::Polygon::new(pts)
        })
        .collect()
}

fn polygons_to_json(polys: &[starstar_slicer_geom::Polygon]) -> serde_json::Value {
    serde_json::Value::Array(
        polys
            .iter()
            .map(|p| {
                serde_json::Value::Array(
                    p.points
                        .iter()
                        .map(|pt| serde_json::json!([pt.x, pt.y]))
                        .collect(),
                )
            })
            .collect(),
    )
}

fn expolygons_to_json(exps: &[starstar_slicer_geom::ExPolygon]) -> serde_json::Value {
    serde_json::Value::Array(
        exps.iter()
            .map(|e| {
                serde_json::json!({
                    "contour": polygons_to_json(std::slice::from_ref(&e.contour))[0],
                    "holes": polygons_to_json(&e.holes),
                })
            })
            .collect(),
    )
}

#[test]
fn clipper_offset_oracle_cases_match() {
    use starstar_slicer_geom::clipper::JoinType;
    use starstar_slicer_geom::clipper_utils::offset;

    let record = record();
    let mut tested = 0usize;
    for case in &record.cases {
        if case.request["fn"].as_str() != Some("clipper_offset") {
            continue;
        }
        tested += 1;
        let polygons = json_to_polygons(&case.request["polygons"]);
        #[allow(clippy::cast_possible_truncation)]
        let delta = case.request["delta"].as_f64().unwrap_or(0.0) as f32;
        let join = match case.request["join"].as_i64().unwrap_or(0) {
            0 => JoinType::Square,
            1 => JoinType::Round,
            2 => JoinType::Miter,
            other => panic!("unexpected join {other}"),
        };
        let miter = case.request["miter"].as_f64().unwrap_or(2.0);
        let actual = polygons_to_json(&offset(&polygons, delta, join, miter));
        assert_eq!(actual, case.response["polygons"], "case {}", case.name);
    }
    assert_eq!(tested, 5);
}

#[test]
fn clipper_boolean_oracle_cases_match() {
    use starstar_slicer_geom::clipper::PolyFillType;
    use starstar_slicer_geom::clipper_utils::{ApplySafetyOffset, diff, intersection, union_ex};

    let record = record();
    let mut tested = 0usize;
    for case in &record.cases {
        if case.request["fn"].as_str() != Some("clipper_boolean") {
            continue;
        }
        tested += 1;
        let subject = json_to_polygons(&case.request["subject"]);
        let clip = json_to_polygons(&case.request["clip"]);
        match case.request["op"].as_str().expect("op") {
            "union" => {
                let actual = expolygons_to_json(&union_ex(&subject, &clip, PolyFillType::NonZero));
                assert_eq!(actual, case.response["expolygons"], "case {}", case.name);
            }
            "intersection" => {
                let actual =
                    polygons_to_json(&intersection(&subject, &clip, ApplySafetyOffset::No));
                assert_eq!(actual, case.response["polygons"], "case {}", case.name);
            }
            "difference" => {
                let actual = polygons_to_json(&diff(&subject, &clip, ApplySafetyOffset::No));
                assert_eq!(actual, case.response["polygons"], "case {}", case.name);
            }
            other => panic!("unexpected op {other}"),
        }
    }
    assert_eq!(tested, 6);
}

#[test]
fn voronoi_oracle_cases_match() {
    use starstar_slicer_geom::Point;
    use starstar_slicer_geom::voronoi::VoronoiDiagram;

    let record = record();
    let mut tested = 0usize;
    for case in &record.cases {
        if case.request["fn"].as_str() != Some("voronoi") {
            continue;
        }
        tested += 1;
        #[allow(clippy::cast_possible_truncation)]
        let points: Vec<Point> = case.request["points"]
            .as_array()
            .expect("points array")
            .iter()
            .map(|pt| {
                Point::new(
                    pt[0].as_f64().expect("x") as i32,
                    pt[1].as_f64().expect("y") as i32,
                )
            })
            .collect();
        let vd = VoronoiDiagram::from_points(&points).expect("voronoi build");
        let actual: Vec<serde_json::Value> = vd
            .cell_records()
            .into_iter()
            .map(|cell| {
                serde_json::json!({
                    "source": cell.source,
                    "edges": cell.edges,
                })
            })
            .collect();
        assert_eq!(
            serde_json::Value::Array(actual),
            case.response["cells"],
            "case {}",
            case.name
        );
    }
    assert_eq!(tested, 2);
}
