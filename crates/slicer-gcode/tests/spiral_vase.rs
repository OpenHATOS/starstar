use starstar_slicer_gcode::SpiralVase;

#[test]
fn spiral_vase_interpolates_z_monotonically_and_noop_when_disabled() {
    let layer = "G1 X10 Y0 E1\nG1 X10 Y10 E2\nG1 X0 Y10 E3\nG1 X0 Y0 E4\n";

    let mut disabled = SpiralVase::new(false);
    assert_eq!(disabled.process_layer(layer, 0.4, 0.2), layer);

    let mut vase = SpiralVase::new(true);
    let out = vase.process_layer(layer, 0.4, 0.2);
    assert!(out.contains("Z0.250"));
    assert!(out.contains("Z0.300"));
    assert!(out.contains("Z0.350"));
    assert!(out.contains("Z0.400"));
}
