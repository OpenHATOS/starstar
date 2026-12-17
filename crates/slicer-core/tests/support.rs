use starstar_slicer_core::{SupportConfig, SupportStyle, generate_traditional_supports};
use starstar_slicer_geom::{ExPolygon, Point, Polygon};

fn rect_ex(x0: i32, y0: i32, x1: i32, y1: i32) -> ExPolygon {
    ExPolygon {
        contour: Polygon::new(vec![
            Point::new(x0, y0),
            Point::new(x1, y0),
            Point::new(x1, y1),
            Point::new(x0, y1),
        ]),
        holes: Vec::new(),
    }
}

#[test]
fn traditional_supports_detect_overhang_and_respect_auto_flag() {
    let zs = [0.2, 0.4, 0.6];
    let slices = vec![
        vec![rect_ex(0, 0, 10_000_000, 10_000_000)],
        vec![rect_ex(0, 0, 10_000_000, 10_000_000)],
        vec![rect_ex(0, 0, 20_000_000, 10_000_000)],
    ];

    let off = generate_traditional_supports(
        &zs,
        &slices,
        SupportConfig {
            auto: false,
            ..Default::default()
        },
    );
    assert_eq!(off.len(), 0);

    let snug = generate_traditional_supports(
        &zs,
        &slices,
        SupportConfig {
            style: SupportStyle::Snug,
            ..Default::default()
        },
    );
    assert_eq!(snug.len(), 3);
    assert_ne!(snug[1].interface.len() + snug[1].base.len(), 0);
}
