use starstar_slicer_config::flat::FlatConfig;
use starstar_slicer_gcode::{AvoidCrossingPerimeters, ZHopType, plan_zhop_travel};
use starstar_slicer_geom::{Point, Polygon};

#[test]
fn avoid_crossing_routes_around_box_and_respects_max_detour() {
    let box_poly = Polygon::new(vec![
        Point::new(5_000_000, 5_000_000),
        Point::new(15_000_000, 5_000_000),
        Point::new(15_000_000, 15_000_000),
        Point::new(5_000_000, 15_000_000),
    ]);

    let cfg = FlatConfig::from_ini("avoid_crossing_perimeters = 1\n").expect("valid ini");
    let mut acp = AvoidCrossingPerimeters::from_config(&cfg);
    acp.init_layer(vec![box_poly.clone()]);

    let detour = acp.travel_to(
        Point::new(0, 10_000_000),
        Point::new(20_000_000, 10_000_000),
    );
    assert!(detour.points.len() > 2);

    // Tight max_detour falls back to direct 2-point travel.
    acp.max_detour = 0.5;
    let direct = acp.travel_to(
        Point::new(0, 10_000_000),
        Point::new(20_000_000, 10_000_000),
    );
    assert_eq!(direct.points.len(), 2);
}

#[test]
fn zhop_travel_plans_all_four_types() {
    let normal = plan_zhop_travel([0.0, 0.0], [10.0, 0.0], 0.2, 0.4, ZHopType::Normal, 3.0);
    assert_eq!(normal.len(), 3);

    let slope = plan_zhop_travel([0.0, 0.0], [10.0, 0.0], 0.2, 0.4, ZHopType::Slope, 10.0);
    assert_eq!(slope.len(), 3);
    assert!(slope[0][0] > 0.0);

    let spiral = plan_zhop_travel([0.0, 0.0], [10.0, 0.0], 0.2, 0.4, ZHopType::Spiral, 3.0);
    assert_eq!(spiral.len(), 4);

    let auto_short = plan_zhop_travel([0.0, 0.0], [1.0, 0.0], 0.2, 0.4, ZHopType::Auto, 10.0);
    assert_eq!(auto_short[0][0], 0.0);
}
