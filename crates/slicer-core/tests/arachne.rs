use starstar_slicer_config::flat::FlatConfig;
use starstar_slicer_core::{ArachneParams, BeadingStrategy, WallToolPaths};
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
fn beading_strategy_handles_standard_and_thin_walls() {
    let cfg = FlatConfig::from_ini("perimeters = 2\nnozzle_diameter = 0.4\n").expect("valid ini");
    let params = ArachneParams::from_config(&cfg, 0.2);
    let strategy = BeadingStrategy::from_params(&params);

    let single = strategy.compute(500_000, 1);
    assert_eq!(single.bead_widths, vec![500_000]);

    let two = strategy.compute(900_000, 2);
    assert_eq!(two.bead_widths.len(), 2);
    assert_eq!(two.toolpath_locations.len(), 2);

    let too_thin = strategy.compute(10_000, 1);
    assert_eq!(too_thin.bead_widths, [] as [i32; 0]);
}

#[test]
fn wall_toolpaths_generates_perimeters_and_inner_contour() {
    let cfg = FlatConfig::from_ini("perimeters = 2\nnozzle_diameter = 0.4\n").expect("valid ini");
    let params = ArachneParams::from_config(&cfg, 0.2);
    let mut wtp = WallToolPaths::new(vec![box_20_ex()], params);

    let lines = wtp.generate();
    assert_eq!(lines.len(), 2);
    assert_ne!(lines[0].len(), 0);
    assert_ne!(lines[1].len(), 0);

    let inner = wtp.inner_contour();
    assert_ne!(inner.len(), 0);
}

#[test]
fn wall_toolpaths_thin_wall_emits_single_bead_and_empty_inner_contour() {
    let cfg = FlatConfig::from_ini("perimeters = 2\nnozzle_diameter = 0.4\n").expect("valid ini");
    let params = ArachneParams::from_config(&cfg, 0.2);
    // 0.3mm wide thin wall
    let thin = ExPolygon {
        contour: Polygon::new(vec![
            Point::new(0, 0),
            Point::new(10_000_000, 0),
            Point::new(10_000_000, 300_000),
            Point::new(0, 300_000),
        ]),
        holes: Vec::new(),
    };
    let mut wtp = WallToolPaths::new(vec![thin], params);
    let lines = wtp.generate();
    assert_eq!(lines.len(), 1);
    assert_eq!(wtp.inner_contour().len(), 0);
}
