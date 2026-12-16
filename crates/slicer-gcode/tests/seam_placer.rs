use starstar_slicer_gcode::{SeamPlacer, SeamPosition};
use starstar_slicer_geom::Point;

fn l_shape_ccw() -> Vec<Point> {
    vec![
        Point::new(0, 0),
        Point::new(20_000_000, 0),
        Point::new(20_000_000, 10_000_000),
        Point::new(10_000_000, 10_000_000), // concave interior corner (idx 3)
        Point::new(10_000_000, 20_000_000),
        Point::new(0, 20_000_000),
    ]
}

#[test]
fn cost_prefers_concave_corner_and_aligned_tracks_across_layers() {
    let poly = l_shape_ccw();
    let mut cost_placer = SeamPlacer::new(SeamPosition::Cost);
    assert_eq!(cost_placer.find_seam_index(&poly, 0, None), 3);

    let mut aligned = SeamPlacer::new(SeamPosition::Aligned);
    let idx0 = aligned.find_seam_index(&poly, 0, None);
    let idx1 = aligned.find_seam_index(&poly, 1, None);
    assert_eq!(idx0, idx1);
}

#[test]
fn nearest_rear_and_random_are_deterministic() {
    let poly = l_shape_ccw();
    let mut nearest = SeamPlacer::new(SeamPosition::Nearest);
    assert_eq!(
        nearest.find_seam_index(&poly, 0, Some(Point::new(20_000_000, 0))),
        1
    );

    let mut rear = SeamPlacer::new(SeamPosition::Rear);
    let r_idx = rear.find_seam_index(&poly, 0, None);
    assert!(r_idx == 4 || r_idx == 5);

    let mut r1 = SeamPlacer::new(SeamPosition::Random);
    let mut r2 = SeamPlacer::new(SeamPosition::Random);
    assert_eq!(
        r1.find_seam_index(&poly, 3, None),
        r2.find_seam_index(&poly, 3, None)
    );
}
