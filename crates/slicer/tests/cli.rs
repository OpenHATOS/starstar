use starstar_slicer::cli::parse_args;

#[test]
fn parses_prusaslicer_flags_and_equals_syntax() {
    let args = parse_args([
        "--load",
        "flat.ini",
        "--load",
        "overrides.ini",
        "--dont-arrange",
        "--binary-gcode=0",
        "--generator=prusaslicer",
        "--center",
        "100,100",
        "--threads",
        "4",
        "--layer-height=0.2",
        "--export-gcode",
        "-o",
        "out.gcode",
        "box-20.stl",
    ])
    .expect("valid args");

    assert_eq!(args.load_inis.len(), 2);
    assert!(args.dont_arrange);
    assert_eq!(args.binary_gcode, Some(false));
    assert_eq!(args.generator, "prusaslicer");
    assert_eq!(args.center, Some([100.0, 100.0]));
    assert_eq!(args.threads, Some(4));
    assert_eq!(
        args.overrides,
        vec![("layer_height".to_owned(), "0.2".to_owned())]
    );
    assert!(args.export_gcode);
    assert_eq!(
        args.output.as_deref(),
        Some(std::path::Path::new("out.gcode"))
    );
    assert_eq!(args.models.len(), 1);
}
