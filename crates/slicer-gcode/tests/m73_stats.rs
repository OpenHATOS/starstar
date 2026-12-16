use starstar_slicer_config::flat::FlatConfig;
use starstar_slicer_gcode::{GCodeTimeEstimator, format_stats_block, insert_m73_progress};

#[test]
fn m73_progress_normal_and_stealth() {
    let cfg = FlatConfig::from_ini(
        "silent_mode = 1\nmachine_max_feedrate_x = 500\nmachine_max_feedrate_x_stealth = 100\n",
    )
    .expect("valid ini");
    let gcode = "G1 X50 Y0 E2 F6000\nG1 X100 Y0 E4 F6000\nG1 X150 Y0 E6 F6000\n";
    let est = GCodeTimeEstimator::new(&cfg).process_gcode(gcode);

    let with_m73 = insert_m73_progress(gcode, &est, true);
    assert!(with_m73.contains("M73 P"));
    assert!(with_m73.contains("M73 Q"));
    assert!(with_m73.contains("M73 P100 R0\n"));
    assert!(with_m73.contains("M73 Q100 S0\n"));
}

#[test]
fn stats_block_formats_filament_cost_and_times() {
    let cfg = FlatConfig::from_ini(
        "filament_diameter = 1.75\nfilament_density = 1.24\nfilament_cost = 25.0\n",
    )
    .expect("valid ini");
    let gcode = "G1 X100 Y0 E1000 F6000\n";
    let est = GCodeTimeEstimator::new(&cfg).process_gcode(gcode);

    let stats = format_stats_block(&cfg, &est);
    assert!(stats.contains("; filament used [mm] = 1000.00"));
    assert!(stats.contains("; filament used [cm3] = "));
    assert!(stats.contains("; filament used [g] = "));
    assert!(stats.contains("; filament cost = "));
    assert!(stats.contains("; estimated printing time (normal mode) = "));
}
