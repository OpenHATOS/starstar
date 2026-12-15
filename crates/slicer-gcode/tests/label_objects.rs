use starstar_slicer_gcode::writer::GCodeFlavor;
use starstar_slicer_gcode::{GCodeWriter, InstanceLabelInput, LabelObjects, LabelObjectsStyle};
use starstar_slicer_geom::Point;

fn box_20_instance() -> InstanceLabelInput {
    // 20x20 mm box centered at (100, 100) mm in scaled Coord (1e-6 mm).
    InstanceLabelInput {
        instance_id: 0,
        object_index: 0,
        copy_index: 0,
        has_more_instances: false,
        name: "box-20.stl".to_owned(),
        outline: vec![
            Point::new(110_000_000, 110_000_000),
            Point::new(90_000_000, 110_000_000),
            Point::new(90_000_000, 90_000_000),
            Point::new(110_000_000, 90_000_000),
        ],
    }
}

#[test]
fn disabled_emits_empty_strings() {
    let mut writer = GCodeWriter::new();
    let mut lo = LabelObjects::new(
        &[box_20_instance()],
        LabelObjectsStyle::Disabled,
        GCodeFlavor::MarlinFirmware,
    );
    assert_eq!(lo.all_objects_header(), "");
    assert_eq!(lo.all_objects_header_singleline_json(), "{\"objects\":[]}");
    assert!(lo.update(Some(0)));
    assert_eq!(lo.maybe_start_instance(&mut writer), "G92 E0\n");
    assert!(lo.has_active_instance());
    assert_eq!(lo.maybe_stop_instance(), "");
}

#[test]
fn firmware_marlin_matches_vertical_slice_golden() {
    let mut writer = GCodeWriter::new();
    let mut lo = LabelObjects::new(
        &[box_20_instance()],
        LabelObjectsStyle::Firmware,
        GCodeFlavor::MarlinFirmware,
    );

    assert_eq!(
        lo.all_objects_header(),
        "\nM486 S0\nM486 Abox-20.stl\nM486 S-1\n\n"
    );
    assert_eq!(
        lo.objects_info_comment(),
        "; objects_info = {\"objects\":[{\"name\":\"box-20.stl\",\"polygon\":[[110.000,110.000],[90.000,110.000],[90.000,90.000],[110.000,90.000]]}]}\n"
    );

    assert!(lo.update(Some(0)));
    assert!(!lo.update(Some(0)));
    assert_eq!(lo.maybe_start_instance(&mut writer), "M486 S0\nG92 E0\n");
    assert!(lo.has_active_instance());
    assert_eq!(lo.maybe_stop_instance(), "M486 S-1\n");
    assert!(!lo.has_active_instance());
}

#[test]
fn firmware_reprap_and_klipper() {
    let rrf = LabelObjects::new(
        &[box_20_instance()],
        LabelObjectsStyle::Firmware,
        GCodeFlavor::RepRapFirmware,
    );
    assert_eq!(
        rrf.all_objects_header(),
        "\nM486 S0 A\"box-20.stl\"\nM486 S-1\n\n"
    );

    let mut inst = box_20_instance();
    inst.name = "my part:v1.stl".to_owned();
    inst.has_more_instances = true;
    inst.copy_index = 1;
    let klipper = LabelObjects::new(&[inst], LabelObjectsStyle::Firmware, GCodeFlavor::Klipper);
    assert_eq!(
        klipper.all_objects_header(),
        "\nEXCLUDE_OBJECT_DEFINE NAME='my_part_v1_stl_(Instance_2)' CENTER=100.000,100.000 POLYGON=[[110.000,110.000],[90.000,110.000],[90.000,90.000],[110.000,90.000]]\n\n"
    );
    assert_eq!(
        klipper.start_object(0, false),
        "EXCLUDE_OBJECT_START NAME='my_part_v1_stl_(Instance_2)'\n"
    );
    assert_eq!(
        klipper.stop_object(0),
        "EXCLUDE_OBJECT_END NAME='my_part_v1_stl_(Instance_2)'\n"
    );
}

#[test]
fn octoprint_style_and_instance_switching() {
    let mut writer = GCodeWriter::new();
    let mut inst0 = box_20_instance();
    inst0.instance_id = 10;
    let mut inst1 = box_20_instance();
    inst1.instance_id = 20;
    inst1.copy_index = 1;

    let mut lo = LabelObjects::new(
        &[inst0, inst1],
        LabelObjectsStyle::Octoprint,
        GCodeFlavor::MarlinLegacy,
    );
    assert_eq!(
        lo.all_objects_header(),
        "\n; printing object box-20.stl id:0 copy 0\n; stop printing object box-20.stl id:0 copy 0\n; printing object box-20.stl id:0 copy 1\n; stop printing object box-20.stl id:0 copy 1\n\n"
    );

    assert!(lo.update(Some(10)));
    assert_eq!(
        lo.maybe_change_instance(&mut writer),
        "; printing object box-20.stl id:0 copy 0\nG92 E0\n"
    );
    assert!(lo.update(Some(20)));
    assert_eq!(
        lo.maybe_change_instance(&mut writer),
        "; stop printing object box-20.stl id:0 copy 0\n; printing object box-20.stl id:0 copy 1\nG92 E0\n"
    );
}

#[test]
fn utf8_safe_truncation_at_60_bytes() {
    let mut inst = box_20_instance();
    // 59 ASCII bytes + 2-byte UTF-8 char ('é') + extra -> must not split 'é'.
    inst.name = format!("{}éextra", "a".repeat(59));
    let lo = LabelObjects::new(
        &[inst],
        LabelObjectsStyle::Firmware,
        GCodeFlavor::MarlinFirmware,
    );
    let expected_name = format!("{}...", "a".repeat(59));
    assert_eq!(
        lo.all_objects_header(),
        format!("\nM486 S0\nM486 A{expected_name}\nM486 S-1\n\n")
    );
}
