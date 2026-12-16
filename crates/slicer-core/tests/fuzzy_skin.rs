use starstar_slicer_config::flat::FlatConfig;
use starstar_slicer_core::{FuzzySkinConfig, FuzzySkinType, apply_fuzzy_skin};
use starstar_slicer_geom::Point;

#[test]
fn fuzzy_skin_subdivides_and_displaces_deterministically() {
    let square = vec![
        Point::new(0, 0),
        Point::new(20_000_000, 0),
        Point::new(20_000_000, 20_000_000),
        Point::new(0, 20_000_000),
    ];

    let cfg = FlatConfig::from_ini(
        "fuzzy_skin = external\nfuzzy_skin_thickness = 0.3\nfuzzy_skin_point_dist = 0.8\n",
    )
    .expect("valid ini");
    let fsc = FuzzySkinConfig::from_config(&cfg);
    assert_eq!(fsc.fuzzy_skin, FuzzySkinType::External);

    // Internal perimeter is untouched for `external`.
    assert_eq!(apply_fuzzy_skin(&square, &fsc, false, 42), square);

    // External perimeter is subdivided and deterministic.
    let ext1 = apply_fuzzy_skin(&square, &fsc, true, 42);
    let ext2 = apply_fuzzy_skin(&square, &fsc, true, 42);
    assert_eq!(ext1, ext2);
    assert!(ext1.len() > square.len());
}
