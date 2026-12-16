// Ported from PrusaSlicer version_2.9.7 (`src/slic3r-arrange/`).
// Copyright (c) Prusa Research a.s.
// SPDX-License-Identifier: AGPL-3.0-only

//! Default 2D plate arrangement for `starstar-slicer`.

use starstar_slicer_geom::{BoundingBox, Coord, Point, Polygon};

/// Arrangement settings matching `PrusaSlicer` `ArrangeSettings`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArrangeSettings {
    /// Minimum distance between objects in scaled units (default 6 mm = `6_000_000`).
    pub min_obj_distance: Coord,
    /// Whether to allow 90-degree rotation steps during packing.
    pub allow_rotations: bool,
    /// Bed bounding box in scaled units.
    pub bed_bounds: BoundingBox,
}

impl Default for ArrangeSettings {
    fn default() -> Self {
        Self {
            min_obj_distance: 6_000_000,
            allow_rotations: false,
            bed_bounds: BoundingBox::from_points(&[
                Point::new(0, 0),
                Point::new(250_000_000, 210_000_000),
            ]),
        }
    }
}

/// An arrangeable item on the print bed.
#[derive(Debug, Clone, PartialEq)]
pub struct ArrangeItem {
    /// Convex hull / footprint polygon in local coordinates.
    pub footprint: Polygon,
    /// Resulting XY translation in scaled units.
    pub translation: Point,
    /// Resulting Z rotation in radians.
    pub rotation: f64,
    /// Assigned bed index (`0` = primary bed).
    pub bed_idx: usize,
}

impl ArrangeItem {
    /// Creates an arrange item from a 2D footprint polygon.
    #[must_use]
    pub fn from_footprint(footprint: Polygon) -> Self {
        Self {
            footprint,
            translation: Point::new(0, 0),
            rotation: 0.0,
            bed_idx: 0,
        }
    }
}

fn bbox_center(bbox: &BoundingBox) -> Point {
    Point::new(
        bbox.min.x + (bbox.max.x - bbox.min.x) / 2,
        bbox.min.y + (bbox.max.y - bbox.min.y) / 2,
    )
}

/// Arranges items on the print bed using `PrusaSlicer`'s default shelf/center packing
/// and centers the resulting group at the bed center.
pub fn arrange_objects(items: &mut [ArrangeItem], settings: &ArrangeSettings) {
    if items.is_empty() {
        return;
    }

    let bed_center = bbox_center(&settings.bed_bounds);
    if items.len() == 1 {
        let bbox = BoundingBox::from_points(&items[0].footprint.points);
        let item_center = bbox_center(&bbox);
        items[0].translation =
            Point::new(bed_center.x - item_center.x, bed_center.y - item_center.y);
        items[0].bed_idx = 0;
        return;
    }

    let gap = settings.min_obj_distance.max(0);
    let bed_width = (settings.bed_bounds.max.x - settings.bed_bounds.min.x).max(1);

    let mut cursor_x = 0_i32;
    let mut cursor_y = 0_i32;
    let mut row_height = 0_i32;

    for item in items.iter_mut() {
        let bbox = BoundingBox::from_points(&item.footprint.points);
        let w = (bbox.max.x - bbox.min.x).max(1);
        let h = (bbox.max.y - bbox.min.y).max(1);

        if cursor_x > 0 && cursor_x + w > bed_width {
            cursor_x = 0;
            cursor_y += row_height + gap;
            row_height = 0;
        }

        item.translation = Point::new(cursor_x - bbox.min.x, cursor_y - bbox.min.y);
        item.bed_idx = 0;
        cursor_x += w + gap;
        if h > row_height {
            row_height = h;
        }
    }

    // Center the packed group on the bed.
    let mut group_min = Point::new(Coord::MAX, Coord::MAX);
    let mut group_max = Point::new(Coord::MIN, Coord::MIN);
    for item in items.iter() {
        let bbox = BoundingBox::from_points(&item.footprint.points);
        let min_x = bbox.min.x + item.translation.x;
        let min_y = bbox.min.y + item.translation.y;
        let max_x = bbox.max.x + item.translation.x;
        let max_y = bbox.max.y + item.translation.y;
        group_min.x = group_min.x.min(min_x);
        group_min.y = group_min.y.min(min_y);
        group_max.x = group_max.x.max(max_x);
        group_max.y = group_max.y.max(max_y);
    }

    let group_center = Point::new(
        group_min.x + (group_max.x - group_min.x) / 2,
        group_min.y + (group_max.y - group_min.y) / 2,
    );
    let shift_x = bed_center.x - group_center.x;
    let shift_y = bed_center.y - group_center.y;
    for item in items.iter_mut() {
        item.translation.x += shift_x;
        item.translation.y += shift_y;
    }
}
