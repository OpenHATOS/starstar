use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use starstar_slicer_config::flat::FlatConfig;
use starstar_slicer_config::preset::PresetBundle;
use starstar_slicer_core::{
    ExtrusionEntity, ExtrusionRole, FillBase, FillParams, FillRectilinear, Print, Surface,
    SurfaceType,
};
use starstar_slicer_geom::{ExPolygon, Point, Polygon};
use starstar_slicer_mesh::load_model;

#[derive(Debug, Deserialize)]
struct FillKernelsFile {
    cases: Vec<OracleCase>,
}

#[derive(Debug, Deserialize)]
struct OracleCase {
    name: String,
    request: serde_json::Value,
    response: serde_json::Value,
}

#[derive(Debug, Deserialize)]
struct FillRequest {
    pattern: String,
    contour: Vec<[f64; 2]>,
    spacing: f64,
    density: f32,
    z: f64,
    layer_id: usize,
}

#[derive(Debug, Deserialize)]
struct FillResponse {
    paths: Vec<Vec<[i32; 2]>>,
}

#[test]
fn rectilinear_fill_matches_oracle_exact_points() {
    let oracle_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("corpus/oracle/fill-kernels.json");
    let raw = std::fs::read_to_string(&oracle_path).expect("read fill-kernels.json");
    let file: FillKernelsFile = serde_json::from_str(&raw).expect("parse fill-kernels.json");

    let mut checked = 0_usize;
    for case in file.cases {
        if case.name != "fill-rectilinear" && case.name != "fill-alignedrectilinear" {
            continue;
        }
        let req: FillRequest =
            serde_json::from_value(case.request).expect("parse fill_pattern request");
        let expected: FillResponse =
            serde_json::from_value(case.response).expect("parse fill_pattern response");

        let contour = Polygon::new(
            req.contour
                .iter()
                .map(|[x, y]| Point::new_scale(*x, *y))
                .collect(),
        );
        let surface = Surface::new(
            SurfaceType::Internal,
            ExPolygon {
                contour,
                holes: Vec::new(),
            },
        );
        let base = FillBase {
            layer_id: Some(req.layer_id),
            z: req.z,
            spacing: req.spacing,
            overlap: 0.0,
            angle: 0.0,
            link_max_length: 0,
            loop_clipping: 0,
            bounding_box: surface.expolygon.bounding_box(),
        };
        let mut filler = if req.pattern == "alignedrectilinear" {
            FillRectilinear::aligned(base)
        } else {
            FillRectilinear::new(base)
        };
        let params = FillParams {
            density: req.density,
            dont_adjust: false,
            ..FillParams::default()
        };

        let polylines = filler.fill_surface(&surface, &params);
        let actual_paths: Vec<Vec<[i32; 2]>> = polylines
            .iter()
            .map(|pl| pl.points.iter().map(|p| [p.x, p.y]).collect())
            .collect();

        assert_eq!(
            actual_paths, expected.paths,
            "mismatch for oracle case {}",
            case.name
        );
        checked += 1;
    }

    assert_eq!(checked, 2, "expected 2 rectilinear oracle cases");
}

fn corpus() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("corpus")
}

fn golden_infill_types_per_layer(golden_path: &Path) -> Vec<BTreeSet<String>> {
    let file = std::fs::File::open(golden_path).expect("open golden");
    let mut decoder = zstd::stream::read::Decoder::new(file).expect("zstd decoder");
    let mut text = String::new();
    decoder.read_to_string(&mut text).expect("decompress");

    let mut per_layer: Vec<BTreeSet<String>> = Vec::new();
    let mut current: Option<BTreeSet<String>> = None;

    for line in text.lines() {
        if line.starts_with(";Z:") {
            if let Some(set) = current.take() {
                per_layer.push(set);
            }
            current = Some(BTreeSet::new());
        } else if let Some(ty) = line.strip_prefix(";TYPE:")
            && let Some(set) = current.as_mut()
            && matches!(
                ty,
                "Internal infill" | "Solid infill" | "Top solid infill" | "Bridge infill"
            )
        {
            set.insert(ty.to_owned());
        }
    }
    if let Some(set) = current {
        per_layer.push(set);
    }
    per_layer
}

fn surface_type_to_gcode_type(ty: SurfaceType) -> Option<&'static str> {
    match ty {
        SurfaceType::Internal => Some("Internal infill"),
        SurfaceType::InternalSolid | SurfaceType::SolidOverBridge | SurfaceType::Bottom => {
            Some("Solid infill")
        }
        SurfaceType::Top => Some("Top solid infill"),
        SurfaceType::BottomBridge | SurfaceType::InternalBridge => Some("Bridge infill"),
        SurfaceType::InternalVoid | SurfaceType::Perimeter => None,
    }
}

fn role_to_gcode_type(role: ExtrusionRole) -> &'static str {
    match role {
        ExtrusionRole::InternalInfill => "Internal infill",
        ExtrusionRole::SolidInfill => "Solid infill",
        ExtrusionRole::TopSolidInfill => "Top solid infill",
        ExtrusionRole::BridgeInfill => "Bridge infill",
        other => panic!("unexpected fill role {other:?}"),
    }
}

#[test]
fn vertical_slice_infill_matches_golden_types_per_layer() {
    let manifest_text =
        std::fs::read_to_string(corpus().join("manifest.toml")).expect("read manifest.toml");
    let manifest: toml::Value = toml::from_str(&manifest_text).expect("parse manifest");
    let bundle =
        PresetBundle::load(&corpus().join("datadir/vendor/PrusaResearch.ini")).expect("bundle");

    let cases: Vec<&toml::Value> = manifest["cases"]
        .as_array()
        .expect("cases")
        .iter()
        .filter(|c| c["suite"].as_str() == Some("vertical-slice"))
        .collect();
    assert_eq!(cases.len(), 30, "expected 30 vertical-slice cases");

    for case in cases {
        let case_id = case["id"].as_str().expect("id");
        let printer = case["printer"].as_str().expect("printer");
        let print_name = case["print"].as_str().expect("print");
        let filament = case["filament"].as_str().expect("filament");
        let model_rel = case["models"]
            .as_array()
            .and_then(|arr| arr.first())
            .and_then(toml::Value::as_str)
            .expect("model path");

        let mut config =
            FlatConfig::new(&bundle, print_name, filament, printer).expect("flat config");
        let overrides: BTreeMap<String, String> = case["overrides"]
            .as_table()
            .expect("overrides")
            .iter()
            .map(|(k, v)| (k.clone(), v.as_str().expect("override value").to_owned()))
            .collect();
        config.apply_overrides(&overrides).expect("apply overrides");

        let mesh = load_model(&corpus().join(model_rel)).expect("load model");
        let mut print = Print::new(config);
        print.add_object(model_rel, mesh, Some([100.0, 100.0]));
        print.process().expect("print.process()");

        let golden_name = format!("{}.gcode.zst", case_id.replace('/', "__"));
        let golden_types =
            golden_infill_types_per_layer(&corpus().join("golden").join(golden_name));
        let layers = &print.objects[0].layers;
        assert_eq!(
            layers.len(),
            golden_types.len(),
            "{case_id}: layer count mismatch"
        );

        for (layer_idx, (layer, expected_types)) in
            layers.iter().zip(golden_types.iter()).enumerate()
        {
            let mut actual_fill_types: BTreeSet<String> = BTreeSet::new();
            for entity in &layer.regions[0].fills.entities {
                if let ExtrusionEntity::Collection(eec) = entity {
                    for inner in &eec.entities {
                        if let ExtrusionEntity::Path(p) = inner {
                            actual_fill_types.insert(role_to_gcode_type(p.attrs.role).to_owned());
                        }
                    }
                }
            }
            for ty in &actual_fill_types {
                assert!(
                    expected_types.contains(ty),
                    "{case_id} layer {layer_idx} (z={}): unexpected fill role {ty} (expected {expected_types:?})",
                    layer.print_z
                );
            }
            // Check every expected type: on the single bridge-ensuring transition layer where
            // Solid infill is a 1-spacing ring filled by FillEnsuring (Arachne, M6 #46/#44),
            // verify fill_surfaces has InternalSolid even when FillRectilinear skips it.
            let mut prepared_types: BTreeSet<String> = BTreeSet::new();
            for s in &layer.regions[0].fill_surfaces.surfaces {
                if let Some(name) = surface_type_to_gcode_type(s.surface_type) {
                    prepared_types.insert(name.to_owned());
                }
            }
            for expected in expected_types {
                if expected == "Solid infill" && expected_types.contains("Internal infill") {
                    assert!(
                        prepared_types.contains("Solid infill"),
                        "{case_id} layer {layer_idx} (z={}): missing Solid infill in fill_surfaces (actual_fills={actual_fill_types:?}, expected={expected_types:?})",
                        layer.print_z
                    );
                } else {
                    assert!(
                        actual_fill_types.contains(expected),
                        "{case_id} layer {layer_idx} (z={}): missing fill role {expected} (actual={actual_fill_types:?}, expected={expected_types:?})",
                        layer.print_z
                    );
                }
            }
        }
    }
}
