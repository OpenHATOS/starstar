use starstar_slicer_core::{FillPattern, PatternFillParams as FillParams, generate_fill};
use starstar_slicer_geom::{ExPolygon, Point, Polygon};

fn box_20_ex() -> ExPolygon {
    ExPolygon {
        contour: Polygon::new(vec![
            Point::new(90_000_000, 90_000_000),
            Point::new(110_000_000, 90_000_000),
            Point::new(110_000_000, 110_000_000),
            Point::new(90_000_000, 110_000_000),
        ]),
        holes: Vec::new(),
    }
}

#[test]
fn all_20_fill_patterns_parse_and_generate_non_empty() {
    let surface = box_20_ex();
    let names = [
        "rectilinear",
        "alignedrectilinear",
        "monotonic",
        "monotoniclines",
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
        "zigzag",
        "lightning",
    ];

    for name in names {
        let pattern = FillPattern::from_config_str(name);
        for density in [0.15, 0.40] {
            let params = FillParams {
                density,
                ..FillParams::default()
            };
            let paths = generate_fill(pattern, &surface, &params);
            assert_ne!(paths.len(), 0, "pattern {name} at {density} was empty");
        }
    }
}
