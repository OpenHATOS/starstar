use starstar_slicer_config::flat::FlatConfig;
use starstar_slicer_core::{
    IroningConfig, IroningType, generate_ironing_paths, ironing_mm3_per_mm,
};
use starstar_slicer_geom::{ExPolygon, Point, Polygon};

fn box_20_ex() -> ExPolygon {
    ExPolygon {
        contour: Polygon::new(vec![
            Point::new(90_000_000, 90_000_000),
            Point::new(110_000_000, 90_000_000),
            Point::new(110_000_000, 110_000_000),
            Point::new(90_000_000, 110_000_000),
        ]),
        holes: Vec::new(),
    }
}

#[test]
fn ironing_disabled_and_eligibility_filtering() {
    let surface = box_20_ex();
    let disabled = IroningConfig::default();
    assert_eq!(
        generate_ironing_paths(&surface, &disabled, 45.0, 0, true, true, true).len(),
        0
    );

    let cfg = FlatConfig::from_ini(
        "ironing = 1\nironing_type = topmost\nironing_spacing = 0.1\nironing_flowrate = 15%\n",
    )
    .expect("valid ini");
    let ic = IroningConfig::from_config(&cfg);
    assert_eq!(ic.ironing_type, IroningType::TopmostOnly);
    assert_eq!(
        generate_ironing_paths(&surface, &ic, 45.0, 0, false, true, true).len(),
        0
    );
    let paths = generate_ironing_paths(&surface, &ic, 45.0, 0, true, true, true);
    assert_ne!(paths.len(), 0);
    assert!(ironing_mm3_per_mm(ic.spacing, 0.2, ic.flowrate) > 0.0);
}
