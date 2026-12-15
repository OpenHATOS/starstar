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
    assert_eq!(record.cases.len(), 33);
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
        "nth_element",
        "unordered_map",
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
    assert_eq!(tested, 7, "expected all 7 sort oracle cases");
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

#[test]
fn mesh_and_slice_oracle_records_cover_every_corpus_model() {
    use std::io::Read as _;
    use std::path::PathBuf;

    let corpus = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("corpus");
    let models_dir = corpus.join("models");
    let mut model_names = BTreeSet::new();
    for entry in std::fs::read_dir(&models_dir).expect("read corpus/models") {
        let path = entry.expect("dir entry").path();
        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .map(str::to_ascii_lowercase);
        if matches!(ext.as_deref(), Some("stl" | "obj")) {
            let name = path
                .file_name()
                .and_then(|s| s.to_str())
                .expect("utf8 filename")
                .to_owned();
            model_names.insert(name);
        }
    }
    assert!(
        model_names.len() >= 22,
        "expected at least 22 corpus models, got {}",
        model_names.len()
    );
    assert!(
        model_names.contains("ascii-cube-10mm.stl"),
        "missing ASCII STL fixture ascii-cube-10mm.stl"
    );

    let compressed =
        std::fs::File::open(corpus.join("oracle/mesh-kernels.json.zst")).expect("open zst");
    let mut decoder = zstd::stream::read::Decoder::new(compressed).expect("zstd decoder");
    let mut json_text = String::new();
    decoder
        .read_to_string(&mut json_text)
        .expect("decompress mesh-kernels.json.zst");
    let recording: Recording = serde_json::from_str(&json_text).expect("parse mesh-kernels");
    assert_ne!(recording.note, "");

    let mut repaired_models = BTreeSet::new();
    let mut sliced_models = BTreeSet::new();
    for case in &recording.cases {
        verify_mesh_case(case, &mut repaired_models, &mut sliced_models);
    }
    assert_eq!(repaired_models, model_names);
    assert_eq!(sliced_models, model_names);
}

fn verify_mesh_case(
    case: &Case,
    repaired_models: &mut BTreeSet<String>,
    sliced_models: &mut BTreeSet<String>,
) {
    assert!(
        case.response.get("error").is_none(),
        "{} recorded an error: {:?}",
        case.name,
        case.response
    );
    let rel_path = case.request["path"].as_str().expect("path string");
    let file_name = rel_path
        .strip_prefix("models/")
        .expect("models/ prefix")
        .to_owned();
    match case.request["fn"].as_str() {
        Some("admesh_repair") => {
            repaired_models.insert(file_name.clone());
            let vertices = case.response["vertices"].as_array().expect("vertices");
            let indices = case.response["indices"].as_array().expect("indices");
            let stats = &case.response["stats"];
            assert_eq!(
                stats["number_of_facets"]
                    .as_u64()
                    .expect("number_of_facets"),
                indices.len() as u64,
                "{}",
                case.name
            );
            assert_eq!(
                stats["number_of_vertices"]
                    .as_u64()
                    .expect("number_of_vertices"),
                vertices.len() as u64,
                "{}",
                case.name
            );
            assert!(!indices.is_empty(), "{}", case.name);
            if file_name == "ascii-cube-10mm.stl" {
                assert_eq!(stats["number_of_facets"], 12);
                assert_eq!(stats["number_of_vertices"], 8);
                assert_eq!(stats["open_edges"], 0);
                let volume = stats["volume"].as_f64().expect("volume");
                assert!((volume - 1000.0).abs() < 1e-2, "volume={volume}");
            }
        }
        Some("slice_model") => {
            sliced_models.insert(file_name);
            let slices = case.response["slices"].as_array().expect("slices");
            assert!(
                slices.len() >= 5,
                "{} has {} slices",
                case.name,
                slices.len()
            );
            assert!(
                slices
                    .iter()
                    .any(|s| !s["polygons"].as_array().expect("polygons").is_empty()),
                "{} had no non-empty slices",
                case.name
            );
        }
        other => panic!("unexpected mesh kernel {other:?}"),
    }
}

#[test]
fn unordered_map_oracle_cases_match_stl_compat() {
    use starstar_slicer_geom::Point;
    use starstar_slicer_geom::stl_compat::{DefaultStdHash, PointHash};

    let record = record();
    let mut tested = 0usize;
    for case in &record.cases {
        if case.request["fn"].as_str() != Some("unordered_map") {
            continue;
        }
        tested += 1;
        match case.request["key_type"].as_str().expect("key_type") {
            "int" => replay_unordered_map(
                case,
                DefaultStdHash,
                |v| i32::try_from(v.as_i64().expect("key")).expect("i32"),
                |k| serde_json::json!(k),
            ),
            "string" => replay_unordered_map(
                case,
                DefaultStdHash,
                |v| v.as_str().expect("key").to_owned(),
                |k| serde_json::json!(k),
            ),
            "point" => replay_unordered_map(
                case,
                PointHash,
                |v| {
                    let arr = v.as_array().expect("point key");
                    Point::new(
                        i32::try_from(arr[0].as_i64().expect("x")).expect("i32"),
                        i32::try_from(arr[1].as_i64().expect("y")).expect("i32"),
                    )
                },
                |p| serde_json::json!([p.x, p.y]),
            ),
            other => panic!("unexpected key_type {other}"),
        }
    }
    assert_eq!(tested, 6);
}

fn replay_unordered_map<K, H, FKey, FJson>(
    case: &Case,
    hasher: H,
    mut parse_key: FKey,
    mut to_json: FJson,
) where
    K: Eq,
    H: starstar_slicer_geom::stl_compat::StdHasher<K>,
    FKey: FnMut(&serde_json::Value) -> K,
    FJson: FnMut(&K) -> serde_json::Value,
{
    use starstar_slicer_geom::stl_compat::UnorderedMap;

    let mut map: UnorderedMap<K, i32, H> = UnorderedMap::with_hasher(hasher);
    for op in case.request["ops"].as_array().expect("ops array") {
        match op["op"].as_str().expect("op") {
            "insert" => {
                let k = parse_key(&op["key"]);
                let v = i32::try_from(op["value"].as_i64().unwrap_or(0)).expect("i32");
                map.insert(k, v);
            }
            "erase" => {
                let k = parse_key(&op["key"]);
                map.remove(&k);
            }
            "reserve" => {
                let n = usize::try_from(op["n"].as_u64().expect("n")).expect("usize");
                map.reserve(n);
            }
            other => panic!("unexpected op {other}"),
        }
    }
    assert_eq!(
        map.bucket_count() as u64,
        case.response["bucket_count"]
            .as_u64()
            .expect("bucket_count"),
        "case {}",
        case.name
    );
    let keys: Vec<serde_json::Value> = map.keys().map(&mut to_json).collect();
    assert_eq!(
        serde_json::Value::Array(keys),
        case.response["keys"],
        "case {}",
        case.name
    );
}

#[test]
fn admesh_repair_oracle_cases_match_slicer_mesh() {
    use std::io::Read as _;
    use std::path::PathBuf;

    let corpus = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("corpus");
    let compressed =
        std::fs::File::open(corpus.join("oracle/mesh-kernels.json.zst")).expect("open zst");
    let mut decoder = zstd::stream::read::Decoder::new(compressed).expect("zstd decoder");
    let mut json_text = String::new();
    decoder
        .read_to_string(&mut json_text)
        .expect("decompress mesh-kernels.json.zst");
    let recording: Recording = serde_json::from_str(&json_text).expect("parse mesh-kernels");

    let mut tested = 0usize;
    for case in &recording.cases {
        if case.request["fn"].as_str() != Some("admesh_repair") {
            continue;
        }
        tested += 1;
        verify_admesh_repair_case(case, &corpus);
    }
    assert_eq!(tested, 22);
}

fn verify_admesh_repair_case(case: &Case, corpus: &std::path::Path) {
    let rel_path = case.request["path"].as_str().expect("path string");
    let mut mesh = starstar_slicer_mesh::load_model(&corpus.join(rel_path))
        .unwrap_or_else(|e| panic!("load {rel_path}: {e}"));
    mesh.center_around_origin();
    let st = &case.response["stats"];
    assert_eq!(
        u64::from(mesh.stats.number_of_facets),
        st["number_of_facets"].as_u64().expect("facets"),
        "{}",
        case.name
    );
    assert_eq!(
        mesh.its.vertices.len() as u64,
        st["number_of_vertices"].as_u64().expect("vertices"),
        "{}",
        case.name
    );
    assert_eq!(
        i64::from(mesh.stats.number_of_parts),
        st["number_of_parts"].as_i64().expect("parts"),
        "{}",
        case.name
    );
    assert_eq!(
        i64::from(mesh.stats.open_edges),
        st["open_edges"].as_i64().expect("open_edges"),
        "{}",
        case.name
    );
    let re = &st["repaired_errors"];
    assert_eq!(
        i64::from(mesh.stats.repaired_errors.edges_fixed),
        re["edges_fixed"].as_i64().expect("edges_fixed"),
        "{}",
        case.name
    );
    assert_eq!(
        i64::from(mesh.stats.repaired_errors.degenerate_facets),
        re["degenerate_facets"].as_i64().expect("degenerate_facets"),
        "{}",
        case.name
    );
    assert_eq!(
        i64::from(mesh.stats.repaired_errors.facets_removed),
        re["facets_removed"].as_i64().expect("facets_removed"),
        "{}",
        case.name
    );
    assert_eq!(
        i64::from(mesh.stats.repaired_errors.facets_reversed),
        re["facets_reversed"].as_i64().expect("facets_reversed"),
        "{}",
        case.name
    );
    assert_eq!(
        i64::from(mesh.stats.repaired_errors.backwards_edges),
        re["backwards_edges"].as_i64().expect("backwards_edges"),
        "{}",
        case.name
    );
    let exp_vol = st["volume"].as_f64().expect("volume");
    assert!(
        (f64::from(mesh.stats.volume) - exp_vol).abs() < 1e-2,
        "{}: volume actual={} expected={exp_vol}",
        case.name,
        mesh.stats.volume
    );

    #[allow(clippy::cast_possible_truncation)]
    let exp_verts: Vec<[f32; 3]> = case.response["vertices"]
        .as_array()
        .expect("vertices")
        .iter()
        .map(|v| {
            [
                v[0].as_f64().expect("x") as f32,
                v[1].as_f64().expect("y") as f32,
                v[2].as_f64().expect("z") as f32,
            ]
        })
        .collect();
    assert_eq!(mesh.its.vertices, exp_verts, "{} vertices", case.name);

    #[allow(clippy::cast_possible_truncation)]
    let exp_indices: Vec<[i32; 3]> = case.response["indices"]
        .as_array()
        .expect("indices")
        .iter()
        .map(|f| {
            [
                f[0].as_i64().expect("i0") as i32,
                f[1].as_i64().expect("i1") as i32,
                f[2].as_i64().expect("i2") as i32,
            ]
        })
        .collect();
    assert_eq!(mesh.its.indices, exp_indices, "{} indices", case.name);
}

#[test]
fn slice_oracle_cases_match_slicer_mesh() {
    use starstar_slicer_mesh::IndexedTriangleSet;
    use starstar_slicer_mesh::slicer::{MeshSlicingParams, SlicingMode, slice_mesh_single};

    let record = record();
    let mut tested = 0usize;
    for case in &record.cases {
        if case.request["fn"].as_str() != Some("slice") {
            continue;
        }
        tested += 1;
        #[allow(clippy::cast_possible_truncation)]
        let vertices: Vec<[f32; 3]> = case.request["vertices"]
            .as_array()
            .expect("vertices")
            .iter()
            .map(|v| {
                [
                    v[0].as_f64().expect("x") as f32,
                    v[1].as_f64().expect("y") as f32,
                    v[2].as_f64().expect("z") as f32,
                ]
            })
            .collect();
        #[allow(clippy::cast_possible_truncation)]
        let indices: Vec<[i32; 3]> = case.request["indices"]
            .as_array()
            .expect("indices")
            .iter()
            .map(|f| {
                [
                    f[0].as_i64().expect("i0") as i32,
                    f[1].as_i64().expect("i1") as i32,
                    f[2].as_i64().expect("i2") as i32,
                ]
            })
            .collect();
        let its = IndexedTriangleSet { indices, vertices };
        #[allow(clippy::cast_possible_truncation)]
        let z = case.request["z"].as_f64().expect("z") as f32;
        let mode = match case.request["mode"].as_i64().unwrap_or(0) {
            0 => SlicingMode::Regular,
            1 => SlicingMode::EvenOdd,
            2 => SlicingMode::Positive,
            3 => SlicingMode::PositiveLargestContour,
            other => panic!("unexpected mode {other}"),
        };
        let params = MeshSlicingParams {
            mode,
            ..MeshSlicingParams::default()
        };
        let actual = polygons_to_json(&slice_mesh_single(&its, z, &params));
        assert_eq!(actual, case.response["polygons"], "case {}", case.name);
    }
    assert_eq!(tested, 4);
}

#[test]
fn slice_model_oracle_cases_match_slicer_mesh() {
    use starstar_slicer_mesh::slicer::{MeshSlicingParams, SlicingMode, slice_mesh_single};
    use std::io::Read as _;
    use std::path::PathBuf;

    let corpus = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("corpus");
    let compressed =
        std::fs::File::open(corpus.join("oracle/mesh-kernels.json.zst")).expect("open zst");
    let mut decoder = zstd::stream::read::Decoder::new(compressed).expect("zstd decoder");
    let mut json_text = String::new();
    decoder
        .read_to_string(&mut json_text)
        .expect("decompress mesh-kernels.json.zst");
    let recording: Recording = serde_json::from_str(&json_text).expect("parse mesh-kernels");

    let mut tested = 0usize;
    for case in &recording.cases {
        if case.request["fn"].as_str() != Some("slice_model") {
            continue;
        }
        tested += 1;
        let rel_path = case.request["path"].as_str().expect("path string");
        let mut mesh = starstar_slicer_mesh::load_model(&corpus.join(rel_path))
            .unwrap_or_else(|e| panic!("load {rel_path}: {e}"));
        mesh.center_around_origin();
        let mode = match case.request["mode"].as_i64().unwrap_or(0) {
            0 => SlicingMode::Regular,
            1 => SlicingMode::EvenOdd,
            2 => SlicingMode::Positive,
            3 => SlicingMode::PositiveLargestContour,
            other => panic!("unexpected mode {other}"),
        };
        let params = MeshSlicingParams {
            mode,
            ..MeshSlicingParams::default()
        };
        for slice_entry in case.response["slices"].as_array().expect("slices") {
            #[allow(clippy::cast_possible_truncation)]
            let z = slice_entry["z"].as_f64().expect("z") as f32;
            let actual = polygons_to_json(&slice_mesh_single(&mesh.its, z, &params));
            assert_eq!(actual, slice_entry["polygons"], "case {} z={z}", case.name);
        }
    }
    assert_eq!(tested, 22);
}
