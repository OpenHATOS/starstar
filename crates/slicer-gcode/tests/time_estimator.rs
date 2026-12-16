use starstar_slicer_config::flat::FlatConfig;
use starstar_slicer_gcode::{GCodeTimeEstimator, TimeBlock};

#[test]
fn trapezoid_block_matches_analytical_time() {
    // 100mm move at 100 mm/s, accel 1000 mm/s^2, entry/exit 0:
    // accel_dist = 100^2 / (2 * 1000) = 5mm, decel_dist = 5mm, cruise_dist = 90mm
    // t = 0.1 + 0.9 + 0.1 = 1.1s
    let mut b = TimeBlock {
        distance: 100.0,
        acceleration: 1000.0,
        entry_feedrate: 0.0,
        cruise_feedrate: 100.0,
        exit_feedrate: 0.0,
        safe_feedrate: 0.0,
        direction: [1.0, 0.0, 0.0, 0.0],
        accelerate_until: 0.0,
        decelerate_after: 100.0,
    };
    b.calculate_trapezoid();
    assert!((b.time() - 1.1).abs() < 1e-4);
}

#[test]
fn normal_vs_stealth_and_layer_times() {
    let cfg = FlatConfig::from_ini(
        "silent_mode = 1\nmachine_max_feedrate_x = 500\nmachine_max_feedrate_x_stealth = 100\nmachine_max_feedrate_y = 500\nmachine_max_feedrate_y_stealth = 100\nmachine_max_acceleration_extruding = 2000\nmachine_max_acceleration_extruding_stealth = 500\n",
    )
    .expect("valid ini");
    let est = GCodeTimeEstimator::new(&cfg);
    let gcode =
        ";LAYER_CHANGE\nG1 X100 Y0 E5 F12000\n;LAYER_CHANGE\nG1 X100 Y100 E10 F12000\nG4 P500\n";
    let res = est.process_gcode(gcode);

    assert!(res.normal_time_s > 0.5);
    let stealth = res.stealth_time_s.expect("stealth enabled");
    assert!(stealth > res.normal_time_s);
    assert_eq!(res.normal_layer_times_s.len(), 2);
    assert!((res.total_filament_mm - 10.0).abs() < 1e-4);
}

#[test]
fn format_time_short_matches_dhms() {
    assert_eq!(GCodeTimeEstimator::format_time_short(45.0), "45s");
    assert_eq!(GCodeTimeEstimator::format_time_short(872.0), "14m 32s");
    assert_eq!(GCodeTimeEstimator::format_time_short(3725.0), "1h 2m 5s");
    assert_eq!(
        GCodeTimeEstimator::format_time_short(93784.0),
        "1d 2h 3m 4s"
    );
}
