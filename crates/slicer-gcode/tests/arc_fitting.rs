use starstar_slicer_gcode::{ArcFittingMode, ArcSegment, fit_arcs};
use starstar_slicer_geom::Point;

#[test]
fn arc_fitting_collapses_circular_points_and_respects_disabled() {
    let mut pts = Vec::new();
    let r_mm = 10.0_f64;
    for k in 0..=8 {
        let theta = (f64::from(k) / 8.0) * std::f64::consts::FRAC_PI_2;
        #[allow(clippy::cast_possible_truncation)]
        pts.push(Point::new(
            (r_mm * theta.cos() * 1_000_000.0) as i32,
            (r_mm * theta.sin() * 1_000_000.0) as i32,
        ));
    }

    let disabled = fit_arcs(&pts, 0.05, ArcFittingMode::Disabled);
    assert_eq!(disabled.len(), 8);
    assert!(disabled.iter().all(|s| matches!(s, ArcSegment::Line(_))));

    let fitted = fit_arcs(&pts, 0.05, ArcFittingMode::EmitCenter);
    assert_eq!(fitted.len(), 1);
    match fitted[0] {
        ArcSegment::Arc { radius, ccw, .. } => {
            assert!((radius - 10.0).abs() < 0.01);
            assert!(ccw);
        }
        ArcSegment::Line(_) => panic!("expected arc"),
    }
}
