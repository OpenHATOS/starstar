use starstar_slicer_core::{ArrangeItem, ArrangeSettings, arrange_objects};
use starstar_slicer_geom::{BoundingBox, Coord, Point, Polygon};

fn rect_poly(w: Coord, h: Coord) -> Polygon {
    Polygon::new(vec![
        Point::new(0, 0),
        Point::new(w, 0),
        Point::new(w, h),
        Point::new(0, h),
    ])
}

#[test]
fn single_object_centers_on_bed() {
    let settings = ArrangeSettings::default();
    let mut items = vec![ArrangeItem::from_footprint(rect_poly(
        20_000_000, 20_000_000,
    ))];
    arrange_objects(&mut items, &settings);

    let bed_center = Point::new(
        settings.bed_bounds.min.x + (settings.bed_bounds.max.x - settings.bed_bounds.min.x) / 2,
        settings.bed_bounds.min.y + (settings.bed_bounds.max.y - settings.bed_bounds.min.y) / 2,
    );
    let bbox = BoundingBox::from_points(&items[0].footprint.points);
    let item_center = Point::new(
        bbox.min.x + (bbox.max.x - bbox.min.x) / 2,
        bbox.min.y + (bbox.max.y - bbox.min.y) / 2,
    );
    let placed_center = Point::new(
        item_center.x + items[0].translation.x,
        item_center.y + items[0].translation.y,
    );
    assert_eq!(placed_center, bed_center);
}

#[test]
fn multiple_objects_do_not_overlap() {
    let settings = ArrangeSettings::default();
    let mut items = vec![
        ArrangeItem::from_footprint(rect_poly(20_000_000, 20_000_000)),
        ArrangeItem::from_footprint(rect_poly(20_000_000, 20_000_000)),
        ArrangeItem::from_footprint(rect_poly(20_000_000, 20_000_000)),
    ];
    arrange_objects(&mut items, &settings);

    let x0 = items[0].translation.x;
    let x1 = items[1].translation.x;
    let x2 = items[2].translation.x;
    assert!(x1 - x0 >= 20_000_000 + settings.min_obj_distance);
    assert!(x2 - x1 >= 20_000_000 + settings.min_obj_distance);
}
