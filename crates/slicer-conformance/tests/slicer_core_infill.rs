use std::path::Path;

use serde::Deserialize;
use starstar_slicer_core::{FillBase, FillParams, FillRectilinear, Surface, SurfaceType};
use starstar_slicer_geom::{ExPolygon, Point, Polygon};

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
    let oracle_path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("corpus/oracle/fill-kernels.json");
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
