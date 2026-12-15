// Ported from PrusaSlicer 2.9.7 `src/libslic3r/ShortestPath.hpp` and `src/libslic3r/ShortestPath.cpp`.
//
// Copyright (c) Prusa Research a.s. / Slic3r contributors — AGPLv3.

use starstar_slicer_geom::Point;

fn dist_sq(a: Point, b: Point) -> i64 {
    let dx = i64::from(a.x) - i64::from(b.x);
    let dy = i64::from(a.y) - i64::from(b.y);
    dx * dx + dy * dy
}

/// Greedy nearest-neighbor ordering of points.
#[must_use]
pub fn chain_points(points: &[Point], start_near: Option<Point>) -> Vec<usize> {
    let n = points.len();
    if n == 0 {
        return Vec::new();
    }

    let mut used = vec![false; n];
    let mut order = Vec::with_capacity(n);

    let first = match start_near {
        Some(pos) => points
            .iter()
            .enumerate()
            .min_by_key(|&(_, &p)| dist_sq(pos, p))
            .map_or(0, |(i, _)| i),
        None => 0,
    };

    used[first] = true;
    order.push(first);
    let mut current = points[first];

    for _ in 1..n {
        let mut best_idx = None;
        let mut best_d = i64::MAX;
        for (i, &p) in points.iter().enumerate() {
            if used[i] {
                continue;
            }
            let d = dist_sq(current, p);
            if d < best_d {
                best_d = d;
                best_idx = Some(i);
            }
        }
        if let Some(idx) = best_idx {
            used[idx] = true;
            order.push(idx);
            current = points[idx];
        }
    }

    order
}

/// Greedy nearest-neighbor ordering of polylines, returning `(index, reversed)` pairs.
#[must_use]
pub fn chain_polylines(polylines: &[Vec<Point>], start_near: Option<Point>) -> Vec<(usize, bool)> {
    let n = polylines.len();
    if n == 0 {
        return Vec::new();
    }

    let mut used = vec![false; n];
    let mut order = Vec::with_capacity(n);
    let mut current = start_near.unwrap_or(Point::new(0, 0));

    for _ in 0..n {
        let mut best: Option<(usize, bool, i64)> = None;
        for (i, poly) in polylines.iter().enumerate() {
            if used[i] || poly.is_empty() {
                continue;
            }
            let d_front = dist_sq(current, poly[0]);
            let d_back = dist_sq(current, poly[poly.len() - 1]);
            let (rev, d) = if d_back < d_front {
                (true, d_back)
            } else {
                (false, d_front)
            };
            if best.is_none_or(|(_, _, bd)| d < bd) {
                best = Some((i, rev, d));
            }
        }
        let Some((idx, rev, _)) = best else {
            break;
        };
        used[idx] = true;
        order.push((idx, rev));
        let poly = &polylines[idx];
        current = if rev { poly[0] } else { poly[poly.len() - 1] };
    }

    order
}

/// Greedy nearest-neighbor ordering of closed polygons by closest vertex.
#[must_use]
pub fn chain_polygons(polygons: &[Vec<Point>], start_near: Option<Point>) -> Vec<usize> {
    let n = polygons.len();
    if n == 0 {
        return Vec::new();
    }

    let mut used = vec![false; n];
    let mut order = Vec::with_capacity(n);
    let mut current = start_near.unwrap_or(Point::new(0, 0));

    for _ in 0..n {
        let mut best: Option<(usize, i64, Point)> = None;
        for (i, poly) in polygons.iter().enumerate() {
            if used[i] || poly.is_empty() {
                continue;
            }
            for &pt in poly {
                let d = dist_sq(current, pt);
                if best.is_none_or(|(_, bd, _)| d < bd) {
                    best = Some((i, d, pt));
                }
            }
        }
        let Some((idx, _, next_pt)) = best else {
            break;
        };
        used[idx] = true;
        order.push(idx);
        current = next_pt;
    }

    order
}
