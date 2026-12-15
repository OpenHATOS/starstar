use std::collections::BTreeMap;

use starstar_slicer_config::flat::FlatConfig;
use starstar_slicer_config::placeholder::Context;
use starstar_slicer_config::value::Value;
use starstar_slicer_gcode::{GCodeWriter, RuntimeVars};

#[test]
fn init_and_update_tracks_writer_state() {
    let cfg = FlatConfig::from_ini(
        "use_relative_e_distances = 0\n\
         filament_diameter = 1.75\n\
         filament_density = 1.24\n",
    )
    .expect("valid ini");
    let mut writer = GCodeWriter::new();
    writer.apply_print_config(&cfg);
    writer.set_extruders(vec![0]);
    let _ = writer.set_extruder(0);

    let mut rv = RuntimeVars::new();
    rv.init(&writer);
    assert_eq!(rv.vars().get("zhop"), Some(&Value::Float(Some(0.0))));
    assert!(rv.vars().contains_key("e_position"));

    let _ = writer.travel_to_xyz([10.0, 20.0, 0.2], "");
    let _ = writer.extrude_to_xy([20.0, 20.0], 1.5, "");
    rv.update_from_gcodewriter(&writer, &[], 1.0);

    assert_eq!(
        rv.vars().get("position"),
        Some(&Value::Floats(vec![Some(20.0), Some(20.0), Some(0.2)]))
    );
    match rv.vars().get("e_position") {
        Some(Value::Floats(v)) => {
            assert_eq!(v.len(), 1);
            assert!((v[0].expect("e0") - 1.5).abs() < 1e-12);
        }
        other => panic!("unexpected e_position: {other:?}"),
    }

    let crossection = writer.extruder().expect("extruder").filament_crossection();
    let expected_vol = 1.5 * crossection;
    let expected_weight = expected_vol * 1.24 * 0.001;
    match rv.vars().get("extruded_volume_total") {
        Some(Value::Float(Some(v))) => assert!((v - expected_vol).abs() < 1e-12),
        other => panic!("unexpected extruded_volume_total: {other:?}"),
    }
    match rv.vars().get("extruded_weight_total") {
        Some(Value::Float(Some(w))) => assert!((w - expected_weight).abs() < 1e-12),
        other => panic!("unexpected extruded_weight_total: {other:?}"),
    }
}

#[test]
fn relative_e_omits_e_position() {
    let cfg = FlatConfig::from_ini("use_relative_e_distances = 1\n").expect("valid ini");
    let mut writer = GCodeWriter::new();
    writer.apply_print_config(&cfg);
    writer.set_extruders(vec![0]);

    let mut rv = RuntimeVars::new();
    rv.init(&writer);
    assert!(!rv.vars().contains_key("e_position"));
    rv.update_from_gcodewriter(&writer, &[], 1.0);
    assert!(!rv.vars().contains_key("e_position"));
}

#[test]
fn mk4_vertical_slice_golden_formatting() {
    // Matches MK4 vertical-slice cube-12mm golden:
    //   M555 X94.4 Y90.4 W32 H15.2
    //   M201 X3999.98 Y3999.98
    //   M74 W0.0153589
    //   M74 W0.109708
    let cfg = FlatConfig::from_ini(
        "use_relative_e_distances = 1\n\
         filament_diameter = 1.75\n\
         filament_density = 1.24\n",
    )
    .expect("valid ini");
    let mut writer = GCodeWriter::new();
    writer.apply_print_config(&cfg);
    writer.set_extruders(vec![0]);
    let _ = writer.set_extruder(0);

    let mut rv = RuntimeVars::new();
    rv.init(&writer);
    rv.set_first_layer_print_extents(&[[94.4, 90.4], [126.4, 105.6]]);

    let mut ctx = Context::new();
    let start_line = rv
        .expand_section(
            "M555 X{first_layer_print_min[0]} Y{first_layer_print_min[1]} W{first_layer_print_size[0]} H{first_layer_print_size[1]}",
            &cfg,
            &BTreeMap::new(),
            &mut ctx,
        )
        .expect("start_gcode");
    assert_eq!(start_line, "M555 X94.4 Y90.4 W32 H15.2");

    // Extrude enough filament to reach ~0.0153589 g:
    // weight = e * crossection * 1.24 * 0.001 => e = 0.0153589 / (crossection * 0.00124)
    let crossection = writer.extruder().expect("extruder").filament_crossection();
    let e_len = 0.015_358_9 / (crossection * 0.00124);
    let _ = writer.extrude_to_xy([10.0, 0.0], e_len, "");
    rv.update_from_gcodewriter(&writer, &[], 1.0);

    let layer_vars = RuntimeVars::layer_vars(1, 0.2, 0.2);
    let before_layer = rv
        .expand_section(
            "M201 X{interpolate_table(extruded_weight_total, (0,4000), (1400,2500), (10000,2500))} Y{interpolate_table(extruded_weight_total, (0,4000), (1400,2500), (10000,2500))}",
            &cfg,
            &layer_vars,
            &mut ctx,
        )
        .expect("before_layer_gcode");
    assert_eq!(before_layer, "M201 X3999.98 Y3999.98");

    let layer = rv
        .expand_section("M74 W[extruded_weight_total]", &cfg, &layer_vars, &mut ctx)
        .expect("layer_gcode");
    assert_eq!(layer, "M74 W0.0153589");
}
