use starstar_slicer_config::flat::FlatConfig;
use starstar_slicer_core::{SkirtBrimConfig, generate_brim, generate_skirt};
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
fn brim_and_skirt_generate_expected_loops() {
    let layer = vec![box_20_ex()];

    let cfg_brim = FlatConfig::from_ini("brim_width = 5\nskirts = 0\n").expect("valid ini");
    let sbc_brim = SkirtBrimConfig::from_config(&cfg_brim);
    let brim = generate_brim(&layer, &sbc_brim);
    assert!(brim.len() >= 10);
    assert_eq!(generate_skirt(&layer, &sbc_brim).len(), 0);

    let cfg_skirt = FlatConfig::from_ini("skirts = 2\nskirt_distance = 5\nbrim_width = 0\n")
        .expect("valid ini");
    let sbc_skirt = SkirtBrimConfig::from_config(&cfg_skirt);
    let skirt = generate_skirt(&layer, &sbc_skirt);
    assert_eq!(skirt.len(), 2);
    assert_eq!(generate_brim(&layer, &sbc_skirt).len(), 0);
}
