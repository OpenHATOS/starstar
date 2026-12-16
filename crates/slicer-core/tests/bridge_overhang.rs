use starstar_slicer_config::flat::FlatConfig;
use starstar_slicer_core::{BridgeDetector, OverhangSpeedConfig, classify_overhang_segments};
use starstar_slicer_geom::{ExPolygon, Point, Polygon};

#[test]
fn bridge_detector_picks_shortest_span_and_honors_explicit_angle() {
    // 40mm x 10mm rectangle: shortest span is along Y (90 deg = PI/2).
    let bridge = ExPolygon {
        contour: Polygon::new(vec![
            Point::new(0, 0),
            Point::new(40_000_000, 0),
            Point::new(40_000_000, 10_000_000),
            Point::new(0, 10_000_000),
        ]),
        holes: Vec::new(),
    };
    let angle = BridgeDetector::detect_angle(&bridge, &[], None);
    assert!((angle - std::f64::consts::FRAC_PI_2).abs() < 1e-6);

    let explicit = BridgeDetector::detect_angle(&bridge, &[], Some(30.0));
    assert!((explicit - 30.0_f64.to_radians()).abs() < 1e-6);
}

#[test]
fn overhang_speed_interpolation_dynamic_vs_disabled() {
    let cfg_dyn = FlatConfig::from_ini(
        "enable_dynamic_overhang_speeds = 1\nexternal_perimeter_speed = 40\noverhang_speed_3 = 30\noverhang_speed_2 = 20\noverhang_speed_1 = 15\noverhang_speed_0 = 10\n",
    )
    .expect("valid ini");
    let osc = OverhangSpeedConfig::from_config(&cfg_dyn);
    assert!((osc.speed_for_overhang_ratio(0.0) - 40.0).abs() < 1e-6);
    assert!((osc.speed_for_overhang_ratio(0.25) - 30.0).abs() < 1e-6);
    assert!((osc.speed_for_overhang_ratio(0.50) - 20.0).abs() < 1e-6);
    assert!((osc.speed_for_overhang_ratio(0.75) - 15.0).abs() < 1e-6);
    assert!((osc.speed_for_overhang_ratio(1.0) - 10.0).abs() < 1e-6);

    let cfg_off = FlatConfig::from_ini(
        "enable_dynamic_overhang_speeds = 0\nexternal_perimeter_speed = 40\nbridge_speed = 25\n",
    )
    .expect("valid ini");
    let osc_off = OverhangSpeedConfig::from_config(&cfg_off);
    assert!((osc_off.speed_for_overhang_ratio(0.5) - 40.0).abs() < 1e-6);
    assert!((osc_off.speed_for_overhang_ratio(1.0) - 25.0).abs() < 1e-6);
}

#[test]
fn classify_overhang_segments_distinguishes_supported_and_unsupported() {
    let lower = vec![ExPolygon {
        contour: Polygon::new(vec![
            Point::new(0, 0),
            Point::new(10_000_000, 0),
            Point::new(10_000_000, 10_000_000),
            Point::new(0, 10_000_000),
        ]),
        holes: Vec::new(),
    }];
    let perim = vec![
        Point::new(2_000_000, 5_000_000),
        Point::new(8_000_000, 5_000_000), // supported (inside lower)
        Point::new(15_000_000, 5_000_000), // unsupported (outside lower)
    ];
    let classified = classify_overhang_segments(&perim, &lower, 0.45);
    assert_eq!(classified.len(), 2);
    assert!((classified[0].2 - 0.0).abs() < 1e-6);
    assert!((classified[1].2 - 1.0).abs() < 1e-6);
}
