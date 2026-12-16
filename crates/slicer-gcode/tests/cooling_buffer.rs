use starstar_slicer_config::flat::FlatConfig;
use starstar_slicer_gcode::CoolingBuffer;

fn make_buffer(ini: &str) -> CoolingBuffer {
    let cfg = FlatConfig::from_ini(ini).expect("valid ini");
    CoolingBuffer::new(&cfg, vec![0], "T".to_owned())
}

#[test]
fn first_layer_fan_disabled_then_enabled_on_layer_1() {
    let mut cb = make_buffer(
        "cooling = 1\ndisable_fan_first_layers = 1\nmin_fan_speed = 35\nmax_fan_speed = 100\nslowdown_below_layer_time = 15\nfan_below_layer_time = 100\n",
    );
    let layer0 = cb.process_layer("G1 X10 Y0 E1 F3000\n", 0, true);
    assert!(layer0.contains("M107"));

    let layer1 = cb.process_layer("G1 X20 Y0 E2 F3000\n", 1, true);
    assert!(layer1.contains("M106 S255"));
}

#[test]
fn gradual_fan_ramp_between_disable_and_full_layer() {
    let mut cb = make_buffer(
        "cooling = 1\ndisable_fan_first_layers = 1\nfull_fan_speed_layer = 4\nmin_fan_speed = 100\nmax_fan_speed = 100\nslowdown_below_layer_time = 15\nfan_below_layer_time = 100\n",
    );
    let l0 = cb.process_layer("G1 X10 Y0 E1 F3000\n", 0, true);
    assert!(l0.contains("M107"));

    let l1 = cb.process_layer("G1 X20 Y0 E2 F3000\n", 1, true);
    // Layer 1 of 1..4 ramp: 1/4 * 100% = 25% -> 63
    assert!(l1.contains("M106 S63"));

    let l4 = cb.process_layer("G1 X30 Y0 E3 F3000\n", 4, true);
    assert!(l4.contains("M106 S255"));
}

#[test]
fn layer_slowdown_scales_feedrate_and_clamps_to_min_print_speed() {
    let mut cb = make_buffer(
        "cooling = 1\ndisable_fan_first_layers = 0\nslowdown_below_layer_time = 10\nmin_print_speed = 10\n",
    );
    // 10mm at 6000 mm/min (100 mm/s) = 0.1s < 10s -> slowed down, clamped to min_print_speed (10 mm/s = 600 mm/min)
    let out = cb.process_layer("G1 X10 Y0 E1 F6000\n", 1, true);
    assert!(out.contains("F600.000"));
}

#[test]
fn buffering_when_flush_false_then_true() {
    let mut cb = make_buffer("cooling = 1\ndisable_fan_first_layers = 1\n");
    let buffered = cb.process_layer("G1 X10 Y0 E1 F3000\n", 0, false);
    assert_eq!(buffered, "");

    let flushed = cb.process_layer("G1 X20 Y0 E2 F3000\n", 1, true);
    assert!(flushed.contains("G1 X10 Y0 E1"));
    assert!(flushed.contains("G1 X20 Y0 E2"));
}
