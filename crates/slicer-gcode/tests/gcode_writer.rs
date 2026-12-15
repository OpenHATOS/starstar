use starstar_slicer_config::flat::FlatConfig;
use starstar_slicer_gcode::extruder::Extruder;
use starstar_slicer_gcode::formatter::{
    E_EXPORT_DIGITS, GCodeFormatter, GCodeG1Formatter, GCodeG2G3Formatter, XYZF_EXPORT_DIGITS,
    format_number, quantize_e, quantize_xyzf,
};
use starstar_slicer_gcode::header::print_machine_envelope;
use starstar_slicer_gcode::writer::{GCodeFlavor, GCodeWriter, get_extrusion_axis};

#[test]
fn formatter_number_edge_cases() {
    assert_eq!(format_number(0.0, XYZF_EXPORT_DIGITS), "0");
    assert_eq!(format_number(-0.0, XYZF_EXPORT_DIGITS), "0");
    assert_eq!(format_number(-0.0001, XYZF_EXPORT_DIGITS), "0");
    assert_eq!(format_number(0.5, XYZF_EXPORT_DIGITS), ".5");
    assert_eq!(format_number(-0.5, XYZF_EXPORT_DIGITS), "-.5");
    assert_eq!(format_number(1.0, XYZF_EXPORT_DIGITS), "1");
    assert_eq!(format_number(1.2, XYZF_EXPORT_DIGITS), "1.2");
    assert_eq!(format_number(1.2345, XYZF_EXPORT_DIGITS), "1.235");
    assert_eq!(format_number(0.001, XYZF_EXPORT_DIGITS), ".001");
    assert_eq!(format_number(-0.001, XYZF_EXPORT_DIGITS), "-.001");
    assert_eq!(format_number(0.00001, E_EXPORT_DIGITS), ".00001");
    assert_eq!(format_number(12.345_678, E_EXPORT_DIGITS), "12.34568");
}

#[test]
fn formatter_g1_g2_g3_and_emit_e_clamping() {
    let mut g1 = GCodeG1Formatter::new();
    g1.emit_xy([10.5, 20.0]);
    g1.emit_e("E", 0.0);
    g1.emit_comment(true, "move");
    assert_eq!(g1.finish(), "G1 X10.5 Y20 E.00001 ; move\n");

    let mut g1_neg = GCodeG1Formatter::new();
    g1_neg.emit_e("E", -1e-7);
    assert_eq!(g1_neg.finish(), "G1 E-.00001\n");

    let mut g2 = GCodeG2G3Formatter::new(false);
    g2.emit_xy([1.0, 2.0]);
    g2.emit_ij([0.0, -5.5]);
    assert_eq!(g2.finish(), "G2 X1 Y2 J-5.5\n");

    let mut g3 = GCodeG2G3Formatter::new(true);
    g3.emit_xy([1.0, 2.0]);
    g3.emit_ij([3.0, 0.0]);
    assert_eq!(g3.finish(), "G3 X1 Y2 I3\n");

    let mut fmt = GCodeFormatter::new();
    fmt.emit_e("", 1.5);
    assert_eq!(fmt.finish(), "\n");

    assert!((quantize_xyzf(1.2346) - 1.235).abs() < 1e-12);
    assert!((quantize_e(0.123_456) - 0.12346).abs() < 1e-12);
}

#[test]
fn extruder_relative_and_absolute_modes() {
    let rel_cfg = FlatConfig::from_ini("use_relative_e_distances = 1\nfilament_diameter = 1.75\n")
        .expect("valid ini");
    let mut ext = Extruder::new(0, &rel_cfg);
    let (de1, emit1) = ext.extrude(1.0);
    let (de2, emit2) = ext.extrude(2.0);
    assert!((de1 - 1.0).abs() < 1e-9);
    assert!((emit1 - 1.0).abs() < 1e-9);
    assert!((de2 - 2.0).abs() < 1e-9);
    assert!((emit2 - 2.0).abs() < 1e-9);
    assert!((ext.used_filament() - 3.0).abs() < 1e-9);

    let abs_cfg = FlatConfig::from_ini("use_relative_e_distances = 0\nretract_length = 0.8\n")
        .expect("valid ini");
    let mut ext_abs = Extruder::new(0, &abs_cfg);
    assert_eq!(ext_abs.extrude(1.0), (1.0, 1.0));
    assert_eq!(ext_abs.extrude(2.0), (2.0, 3.0));
    let (ret, emit_ret) = ext_abs.retract(0.8, 0.1);
    assert!((ret - 0.8).abs() < 1e-9);
    assert!((emit_ret - 2.2).abs() < 1e-9);
    let (unret, emit_unret) = ext_abs.unretract();
    assert!((unret - 0.9).abs() < 1e-9);
    assert!((emit_unret - 3.1).abs() < 1e-9);
}

#[test]
fn writer_preamble_fan_and_travel() {
    let cfg = FlatConfig::from_ini(
        "gcode_flavor = marlin2\nuse_relative_e_distances = 1\ntravel_speed = 150\ntravel_speed_z = 12\n",
    )
    .expect("valid ini");
    assert_eq!(get_extrusion_axis(&cfg), "E");

    let mut w = GCodeWriter::new();
    w.apply_print_config(&cfg);
    w.set_extruders(vec![0]);
    w.toolchange(0);

    let pre = w.preamble();
    assert!(pre.contains("G21 ; set units to millimeters\n"));
    assert!(pre.contains("G90 ; use absolute coordinates\n"));
    assert!(pre.contains("M83 ; use relative distances for extrusion\n"));

    assert_eq!(w.set_fan(0), "M107\n");
    assert_eq!(w.set_fan(100), "M106 S255\n");
    assert_eq!(
        GCodeWriter::set_fan_static(GCodeFlavor::Teacup, true, 0),
        "M106 S0 ; disable fan\n"
    );

    // Epsilon filter: move smaller than 0.001mm produces empty string.
    assert_eq!(w.travel_to_xy([0.0005, 0.0], ""), "");
    let mv = w.travel_to_xy([10.0, 20.0], "");
    assert_eq!(mv, "G1 X10 Y20 F9000\n");
}

#[test]
fn machine_envelope_marlin2() {
    let cfg = FlatConfig::from_ini(
        "gcode_flavor = marlin2\n\
         machine_limits_usage = emit_to_gcode\n\
         machine_max_acceleration_x = 4000\n\
         machine_max_acceleration_y = 4000\n\
         machine_max_acceleration_z = 200\n\
         machine_max_acceleration_e = 2500\n\
         machine_max_feedrate_x = 300\n\
         machine_max_feedrate_y = 300\n\
         machine_max_feedrate_z = 40\n\
         machine_max_feedrate_e = 100\n\
         machine_max_acceleration_extruding = 2500\n\
         machine_max_acceleration_retracting = 1200\n\
         machine_max_acceleration_travel = 4000\n\
         machine_max_jerk_x = 8\n\
         machine_max_jerk_y = 8\n\
         machine_max_jerk_z = 2\n\
         machine_max_jerk_e = 10\n\
         machine_min_extruding_rate = 0\n\
         machine_min_travel_rate = 0\n",
    )
    .expect("valid ini");
    let mut w = GCodeWriter::new();
    w.apply_print_config(&cfg);
    let env = print_machine_envelope(&cfg, &w);
    assert!(env.contains("M201 X4000 Y4000 Z200 E2500 ; sets maximum accelerations, mm/sec^2\n"));
    assert!(env.contains("M203 X300 Y300 Z40 E100 ; sets maximum feedrates, mm / sec\n"));
    assert!(env.contains(
        "M204 P2500 R1200 T4000 ; sets acceleration (P, T) and retract acceleration (R), mm/sec^2\n"
    ));
    assert!(env.contains("M205 X8.00 Y8.00 Z2.00 E10.00 ; sets the jerk limits, mm/sec\n"));
    assert!(env.contains("M205 S0 T0 ; sets the minimum extruding and travel feed rate, mm/sec\n"));
}
