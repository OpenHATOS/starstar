use starstar_slicer_config::flat::FlatConfig;
use starstar_slicer_gcode::{
    ExtrusionKind, GCodeWriter, RetractConfig, RetractLiftTop, TravelPlanner, Wipe, chain_points,
    chain_polygons, chain_polylines, find_rear_seam_index, order_layer_extrusions,
    rotate_polygon_to_seam,
};
use starstar_slicer_geom::Point;

fn test_writer() -> GCodeWriter {
    let cfg = FlatConfig::from_ini(
        "retract_length = 0.8\nretract_speed = 35\nderetract_speed = 35\nretract_lift = 0.2\n",
    )
    .expect("valid ini");
    let mut w = GCodeWriter::new();
    w.set_extruders(vec![0]);
    w.set_extruder(0);
    w.apply_print_config(&cfg);
    w
}

#[test]
fn wipe_partial_retract_and_reversed_path() {
    let mut writer = test_writer();
    let mut wipe = Wipe::new();
    wipe.init(true);
    wipe.set_path(
        vec![
            Point::new(10_000_000, 10_000_000),
            Point::new(12_000_000, 10_000_000),
        ],
        true,
    );
    assert!(wipe.has_path());

    let gcode = wipe.wipe(&mut writer, false, 35.0, 50.0);
    assert!(gcode.contains("G1 X12 Y10"));
    assert!(gcode.contains("G1 X10 Y10"));
    assert!(!wipe.has_path());
}

#[test]
fn shortest_path_chaining_points_polylines_polygons() {
    let pts = vec![
        Point::new(100, 0),
        Point::new(10, 0),
        Point::new(12, 0),
        Point::new(50, 0),
    ];
    let order = chain_points(&pts, Some(Point::new(9, 0)));
    assert_eq!(order, vec![1, 2, 3, 0]);

    let polylines = vec![
        vec![Point::new(10, 0), Point::new(20, 0)],
        vec![Point::new(40, 0), Point::new(21, 0)],
    ];
    let chained = chain_polylines(&polylines, Some(Point::new(0, 0)));
    assert_eq!(chained, vec![(0, false), (1, true)]);

    let polys = vec![
        vec![Point::new(100, 100), Point::new(110, 100)],
        vec![Point::new(5, 5), Point::new(15, 5)],
    ];
    assert_eq!(chain_polygons(&polys, Some(Point::new(0, 0))), vec![1, 0]);
}

#[test]
fn seam_rear_selects_max_y_and_rotates() {
    let square = vec![
        Point::new(90, 90),
        Point::new(110, 90),
        Point::new(110, 110),
        Point::new(90, 110),
    ];
    let idx = find_rear_seam_index(&square);
    assert!(idx == 2 || idx == 3);
    let rotated = rotate_polygon_to_seam(&square, idx);
    assert_eq!(rotated.len(), 5);
    assert_eq!(rotated.first(), rotated.last());
    assert_eq!(rotated[0], square[idx]);
}

#[test]
fn travel_planner_short_long_ramping_and_layer_change() {
    let mut writer = test_writer();
    let mut planner = TravelPlanner {
        config: RetractConfig {
            retract_length: 0.8,
            retract_before_travel: 1.5,
            retract_layer_change: true,
            wipe: false,
            retract_before_wipe: 0.0,
            retract_lift: 0.2,
            retract_lift_above: 0.0,
            retract_lift_below: 0.0,
            retract_lift_top: RetractLiftTop::AllSurfaces,
            travel_ramping_lift: false,
            travel_max_lift: 0.0,
            travel_slope: 0.0,
            travel_speed: 130.0,
            travel_speed_z: 12.0,
            retract_speed: 35.0,
        },
        wipe: Wipe::new(),
        current_pos: [0.0, 0.0],
        current_z: 0.2,
        is_lifted: false,
        lift_z: 0.0,
    };

    // Short travel (< 1.5mm): no retract, no lift.
    let short = planner.travel_to(&mut writer, [1.0, 0.0], 0.2, false, false, "short");
    assert!(!short.contains("Z0.4"));
    assert!(short.contains("G1 X1 Y0"));

    // Long travel (>= 1.5mm): retract + z-hop + travel + unlift + unretract.
    let long = planner.travel_to(&mut writer, [20.0, 0.0], 0.2, false, false, "long");
    assert!(long.contains('Z'));
    assert!(long.contains("G1 X20 Y0"));

    // Ramping lift.
    planner.config.travel_ramping_lift = true;
    planner.config.travel_slope = 10.0;
    planner.config.travel_max_lift = 0.4;
    let ramp = planner.travel_to(&mut writer, [40.0, 0.0], 0.2, false, false, "ramp");
    assert!(ramp.contains('Z'));
    assert!(ramp.contains("G1 X40 Y0"));

    // Layer change triggers retract even for short XY.
    planner.config.travel_ramping_lift = false;
    let layer = planner.travel_to(&mut writer, [40.5, 0.0], 0.4, true, false, "layer");
    assert!(layer.contains('Z'));
}

#[test]
fn extrusion_order_respects_external_perimeters_first() {
    let outer = vec![
        Point::new(90, 90),
        Point::new(110, 90),
        Point::new(110, 110),
        Point::new(90, 110),
    ];
    let inner = vec![
        Point::new(92, 92),
        Point::new(108, 92),
        Point::new(108, 108),
        Point::new(92, 108),
    ];
    let infill = vec![vec![Point::new(95, 95), Point::new(105, 95)]];

    let inner_first = order_layer_extrusions(&[outer.clone(), inner.clone()], &infill, false, None);
    assert_eq!(inner_first[0].kind, ExtrusionKind::InternalPerimeter);
    assert_eq!(inner_first[1].kind, ExtrusionKind::ExternalPerimeter);
    assert_eq!(inner_first[2].kind, ExtrusionKind::Infill);

    let outer_first = order_layer_extrusions(&[outer, inner], &infill, true, None);
    assert_eq!(outer_first[0].kind, ExtrusionKind::ExternalPerimeter);
    assert_eq!(outer_first[1].kind, ExtrusionKind::InternalPerimeter);
    assert_eq!(outer_first[2].kind, ExtrusionKind::Infill);
}
