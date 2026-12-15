// Ported from PrusaSlicer 2.9.7 `src/libslic3r/GCode/SeamRear.hpp` and `src/libslic3r/GCode/SeamRear.cpp`.
//
// Copyright (c) Prusa Research a.s. / Slic3r contributors — AGPLv3.

use starstar_slicer_geom::Point;

/// Finds the rear seam vertex index (maximum `y`, breaking ties toward bounding-box center `x`).
#[must_use]
pub fn find_rear_seam_index(polygon: &[Point]) -> usize {
    if polygon.is_empty() {
        return 0;
    }

    let mut min_x = i32::MAX;
    let mut max_x = i32::MIN;
    for &p in polygon {
        min_x = min_x.min(p.x);
        max_x = max_x.max(p.x);
    }
    let center_x = i64::from(min_x) + (i64::from(max_x) - i64::from(min_x)) / 2;

    let mut best_idx = 0;
    let mut best_y = polygon[0].y;
    let mut best_x_dist = (i64::from(polygon[0].x) - center_x).abs();

    for (i, &p) in polygon.iter().enumerate().skip(1) {
        let x_dist = (i64::from(p.x) - center_x).abs();
        if p.y > best_y || (p.y == best_y && x_dist < best_x_dist) {
            best_idx = i;
            best_y = p.y;
            best_x_dist = x_dist;
        }
    }

    best_idx
}

/// Rotates a closed polygon so it starts and ends at `seam_idx`.
#[must_use]
pub fn rotate_polygon_to_seam(polygon: &[Point], seam_idx: usize) -> Vec<Point> {
    if polygon.is_empty() {
        return Vec::new();
    }
    let idx = seam_idx % polygon.len();
    let mut out = Vec::with_capacity(polygon.len() + 1);
    out.extend_from_slice(&polygon[idx..]);
    out.extend_from_slice(&polygon[..idx]);
    out.push(polygon[idx]);
    out
}
