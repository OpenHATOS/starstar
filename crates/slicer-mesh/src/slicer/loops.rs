//! Loop chaining and open-polyline gap closing for `TriangleMeshSlicer`.
//!
//! Translated from `src/libslic3r/TriangleMeshSlicer.cpp`
//! (`chain_lines_by_triangle_connectivity`, `open_polylines_sorted`,
//! `chain_open_polylines_exact`, `chain_open_polylines_close_gaps`,
//! `make_loops`) and `src/libslic3r/Point.hpp`
//! (`ClosestPointInRadiusLookup`) of `PrusaSlicer` `version_2.9.7`.
//! Copyright (C) Prusa Research 2021 - 2023 (`AGPL-3.0-only`).

use std::collections::HashMap;

use starstar_slicer_geom::stl_compat::sort_by;
use starstar_slicer_geom::{Point, Polygon, Polygons, scale_};

use super::SlicingMode;
use super::intersect::{IntersectionLine, IntersectionReference};

struct OpenPolyline {
    start: IntersectionReference,
    end: IntersectionReference,
    points: Vec<Point>,
    length: f64,
    consumed: bool,
}

impl OpenPolyline {
    fn new(start: IntersectionReference, end: IntersectionReference, points: Vec<Point>) -> Self {
        let length = polyline_length(&points);
        Self {
            start,
            end,
            points,
            length,
            consumed: false,
        }
    }
}

fn polyline_length(pts: &[Point]) -> f64 {
    let mut len = 0.0_f64;
    for w in pts.windows(2) {
        let dx = f64::from(w[1].x - w[0].x);
        let dy = f64::from(w[1].y - w[0].y);
        len += (dx * dx + dy * dy).sqrt();
    }
    len
}

fn polygon_area_signed(pts: &[Point]) -> f64 {
    if pts.len() < 3 {
        return 0.0;
    }
    let mut a = 0.0_f64;
    let n = pts.len();
    for i in 0..n {
        let p1 = pts[i];
        let p2 = pts[(i + 1) % n];
        a += f64::from(p1.x) * f64::from(p2.y) - f64::from(p2.x) * f64::from(p1.y);
    }
    0.5 * a
}

/// `chain_lines_by_triangle_connectivity` (`TriangleMeshSlicer.cpp:1015-1136`).
fn chain_lines_by_triangle_connectivity(
    lines: &mut [IntersectionLine],
    loops: &mut Polygons,
    open_polylines: &mut Vec<OpenPolyline>,
) {
    let mut by_edge_a_id: Vec<usize> = Vec::with_capacity(lines.len());
    let mut by_a_id: Vec<usize> = Vec::with_capacity(lines.len());
    for (idx, line) in lines.iter().enumerate() {
        if !line.skip() {
            if line.edge_a_id != -1 {
                by_edge_a_id.push(idx);
            }
            if line.a_id != -1 {
                by_a_id.push(idx);
            }
        }
    }

    sort_by(&mut by_edge_a_id, |&i1, &i2| {
        lines[i1].edge_a_id < lines[i2].edge_a_id
    });
    sort_by(&mut by_a_id, |&i1, &i2| lines[i1].a_id < lines[i2].a_id);

    let mut seed_pos = 0usize;
    loop {
        let mut first_idx = None;
        while seed_pos < lines.len() {
            if lines[seed_pos].is_seed_candidate() {
                first_idx = Some(seed_pos);
                seed_pos += 1;
                break;
            }
            seed_pos += 1;
        }
        let Some(first_idx) = first_idx else {
            break;
        };

        lines[first_idx].set_skip();
        let first_line = lines[first_idx];
        let mut loop_pts = vec![first_line.a];
        let mut last_line = first_line;

        loop {
            let mut next_idx = None;
            if last_line.edge_b_id != -1 {
                let key_edge = last_line.edge_b_id;
                let begin = by_edge_a_id.partition_point(|&idx| lines[idx].edge_a_id < key_edge);
                let end = begin
                    + by_edge_a_id[begin..]
                        .partition_point(|&idx| lines[idx].edge_a_id <= key_edge);
                for &cand in &by_edge_a_id[begin..end] {
                    if !lines[cand].skip() {
                        next_idx = Some(cand);
                        break;
                    }
                }
            }
            if next_idx.is_none() && last_line.b_id != -1 {
                let key_v = last_line.b_id;
                let begin = by_a_id.partition_point(|&idx| lines[idx].a_id < key_v);
                let end = begin + by_a_id[begin..].partition_point(|&idx| lines[idx].a_id <= key_v);
                for &cand in &by_a_id[begin..end] {
                    if !lines[cand].skip() {
                        next_idx = Some(cand);
                        break;
                    }
                }
            }

            let Some(next_i) = next_idx else {
                if (first_line.edge_a_id != -1 && first_line.edge_a_id == last_line.edge_b_id)
                    || (first_line.a_id != -1 && first_line.a_id == last_line.b_id)
                {
                    loops.push(Polygon::new(loop_pts));
                } else {
                    loop_pts.push(last_line.b);
                    open_polylines.push(OpenPolyline::new(
                        IntersectionReference::new(first_line.a_id, first_line.edge_a_id),
                        IntersectionReference::new(last_line.b_id, last_line.edge_b_id),
                        loop_pts,
                    ));
                }
                break;
            };

            let next_line = lines[next_i];
            loop_pts.push(next_line.a);
            last_line = next_line;
            lines[next_i].set_skip();
        }
    }
}

fn open_polylines_sorted(open_polylines: &mut [OpenPolyline], update_lengths: bool) -> Vec<usize> {
    let mut out = Vec::with_capacity(open_polylines.len());
    for (idx, opl) in open_polylines.iter_mut().enumerate() {
        if !opl.consumed {
            if update_lengths {
                opl.length = polyline_length(&opl.points);
            }
            out.push(idx);
        }
    }
    sort_by(&mut out, |&i1, &i2| {
        open_polylines[i1].length > open_polylines[i2].length
    });
    out
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct OpenPolylineEnd {
    polyline: usize,
    start: bool,
}

impl OpenPolylineEnd {
    fn id(self, open_polylines: &[OpenPolyline]) -> i32 {
        let opl = &open_polylines[self.polyline];
        let r = if self.start { opl.start } else { opl.end };
        if r.point_id >= 0 {
            r.point_id
        } else {
            -r.edge_id
        }
    }
}

/// `chain_open_polylines_exact` (`TriangleMeshSlicer.cpp:1155-1266`).
fn chain_open_polylines_exact(
    open_polylines: &mut [OpenPolyline],
    loops: &mut Polygons,
    try_connect_reversed: bool,
) {
    let mut by_id: Vec<OpenPolylineEnd> = Vec::with_capacity(2 * open_polylines.len());
    for (idx, opl) in open_polylines.iter().enumerate() {
        if opl.start.point_id != -1 || opl.start.edge_id != -1 {
            by_id.push(OpenPolylineEnd {
                polyline: idx,
                start: true,
            });
        }
        if try_connect_reversed && (opl.end.point_id != -1 || opl.end.edge_id != -1) {
            by_id.push(OpenPolylineEnd {
                polyline: idx,
                start: false,
            });
        }
    }
    sort_by(&mut by_id, |&a, &b| {
        a.id(open_polylines) < b.id(open_polylines)
    });

    let find_polyline_end = |by_id: &[OpenPolylineEnd],
                             open_polylines: &[OpenPolyline],
                             target: OpenPolylineEnd|
     -> usize {
        let tid = target.id(open_polylines);
        let begin = by_id.partition_point(|&e| e.id(open_polylines) < tid);
        let mut it = begin;
        while it < by_id.len() && by_id[it].id(open_polylines) == tid {
            if by_id[it] == target {
                return it;
            }
            it += 1;
        }
        by_id.len()
    };

    let sorted_by_length = open_polylines_sorted(open_polylines, false);
    for opl_idx in sorted_by_length {
        if open_polylines[opl_idx].consumed {
            continue;
        }
        open_polylines[opl_idx].consumed = true;
        let end = OpenPolylineEnd {
            polyline: opl_idx,
            start: false,
        };

        loop {
            let end_id = end.id(open_polylines);
            let mut it = by_id.partition_point(|&e| e.id(open_polylines) < end_id);
            let mut found = None;
            while it < by_id.len() && by_id[it].id(open_polylines) == end_id {
                if !open_polylines[by_id[it].polyline].consumed {
                    found = Some(by_id[it]);
                    break;
                }
                it += 1;
            }
            let Some(next_start) = found else {
                open_polylines[opl_idx].consumed = false;
                break;
            };

            let next_pts = std::mem::take(&mut open_polylines[next_start.polyline].points);
            let next_len = open_polylines[next_start.polyline].length;
            if next_start.start {
                open_polylines[opl_idx]
                    .points
                    .extend_from_slice(&next_pts[1..]);
            } else {
                open_polylines[opl_idx]
                    .points
                    .extend(next_pts.iter().rev().skip(1).copied());
            }
            open_polylines[opl_idx].length += next_len;
            open_polylines[next_start.polyline].length = 0.0;
            open_polylines[next_start.polyline].consumed = true;

            if try_connect_reversed {
                let idx_end = find_polyline_end(&by_id, open_polylines, end);
                let next_end = OpenPolylineEnd {
                    polyline: next_start.polyline,
                    start: !next_start.start,
                };
                let idx_next_end = find_polyline_end(&by_id, open_polylines, next_end);
                let opl_end_val = open_polylines[opl_idx].end;
                let other_val = if by_id[idx_next_end].start {
                    open_polylines[by_id[idx_next_end].polyline].start
                } else {
                    open_polylines[by_id[idx_next_end].polyline].end
                };
                open_polylines[opl_idx].end = other_val;
                if by_id[idx_next_end].start {
                    open_polylines[by_id[idx_next_end].polyline].start = opl_end_val;
                } else {
                    open_polylines[by_id[idx_next_end].polyline].end = opl_end_val;
                }
                by_id.swap(idx_end, idx_next_end);
            }

            let opl = &mut open_polylines[opl_idx];
            if (opl.start.edge_id != -1 && opl.start.edge_id == opl.end.edge_id)
                || (opl.start.point_id != -1 && opl.start.point_id == opl.end.point_id)
            {
                opl.points.pop();
                if opl.points.len() >= 3 {
                    if try_connect_reversed && polygon_area_signed(&opl.points) < 0.0 {
                        opl.points.reverse();
                    }
                    loops.push(Polygon::new(std::mem::take(&mut opl.points)));
                } else {
                    opl.points.clear();
                }
                break;
            }
        }
    }
}

struct ClosestPointLookup {
    search_radius: i32,
    grid_resolution: i32,
    grid_log2: u32,
    map: HashMap<(i32, i32), Vec<OpenPolylineEnd>>,
}

impl ClosestPointLookup {
    fn new(search_radius: i32) -> Self {
        let gridres = 2 * search_radius + 4;
        let mut m = gridres;
        let mut grid_log2 = 0_u32;
        if m > 32767 {
            m >>= 16;
            grid_log2 += 16;
        }
        if m > 127 {
            m >>= 8;
            grid_log2 += 8;
        }
        if m > 7 {
            m >>= 4;
            grid_log2 += 4;
        }
        if m > 1 {
            m >>= 2;
            grid_log2 += 2;
        }
        if m > 0 {
            grid_log2 += 1;
        }
        let grid_resolution = 1_i32 << grid_log2;
        Self {
            search_radius,
            grid_resolution,
            grid_log2,
            map: HashMap::new(),
        }
    }

    fn endpoint_of(end: OpenPolylineEnd, open_polylines: &[OpenPolyline]) -> Option<Point> {
        let opl = &open_polylines[end.polyline];
        if opl.consumed {
            None
        } else if end.start {
            opl.points.first().copied()
        } else {
            opl.points.last().copied()
        }
    }

    fn insert(&mut self, value: OpenPolylineEnd, open_polylines: &[OpenPolyline]) {
        if let Some(pt) = Self::endpoint_of(value, open_polylines) {
            self.map
                .entry((pt.x >> self.grid_log2, pt.y >> self.grid_log2))
                .or_default()
                .push(value);
        }
    }

    fn erase(&mut self, value: OpenPolylineEnd, open_polylines: &[OpenPolyline]) -> bool {
        if let Some(pt) = Self::endpoint_of(value, open_polylines)
            && let Some(bucket) = self
                .map
                .get_mut(&(pt.x >> self.grid_log2, pt.y >> self.grid_log2))
            && let Some(pos) = bucket.iter().position(|&item| item == value)
        {
            bucket.remove(pos);
            return true;
        }
        false
    }

    fn find(&self, pt: Point, open_polylines: &[OpenPolyline]) -> (Option<OpenPolylineEnd>, f64) {
        let mut value_min = None;
        let mut dist_min = f64::MAX;
        let corner_x = (pt.x + (self.grid_resolution >> 1)) >> self.grid_log2;
        let corner_y = (pt.y + (self.grid_resolution >> 1)) >> self.grid_log2;
        for ny in -1..1_i32 {
            for nx in -1..1_i32 {
                if let Some(bucket) = self.map.get(&(corner_x + nx, corner_y + ny)) {
                    for &cand in bucket {
                        if let Some(pt2) = Self::endpoint_of(cand, open_polylines) {
                            let dx = f64::from(pt.x - pt2.x);
                            let dy = f64::from(pt.y - pt2.y);
                            let d2 = dx * dx + dy * dy;
                            if d2 < dist_min {
                                dist_min = d2;
                                value_min = Some(cand);
                            }
                        }
                    }
                }
            }
        }
        let r = f64::from(self.search_radius);
        if value_min.is_some() && dist_min < r * r {
            (value_min, dist_min)
        } else {
            (None, f64::MAX)
        }
    }
}

/// `chain_open_polylines_close_gaps` (`TriangleMeshSlicer.cpp:1299-1441`).
fn chain_open_polylines_close_gaps(
    open_polylines: &mut [OpenPolyline],
    loops: &mut Polygons,
    max_gap: f64,
    try_connect_reversed: bool,
) {
    let max_gap_scaled = scale_(max_gap) as i32;
    let sorted_by_length = open_polylines_sorted(open_polylines, true);
    let mut lookup = ClosestPointLookup::new(max_gap_scaled);
    for &opl_idx in &sorted_by_length {
        lookup.insert(
            OpenPolylineEnd {
                polyline: opl_idx,
                start: true,
            },
            open_polylines,
        );
        if try_connect_reversed {
            lookup.insert(
                OpenPolylineEnd {
                    polyline: opl_idx,
                    start: false,
                },
                open_polylines,
            );
        }
    }

    for opl_idx in sorted_by_length {
        if open_polylines[opl_idx].consumed {
            continue;
        }
        let end = OpenPolylineEnd {
            polyline: opl_idx,
            start: false,
        };
        if try_connect_reversed {
            lookup.erase(end, open_polylines);
        }
        open_polylines[opl_idx].consumed = true;
        let mut n_segments_joined = 1usize;

        loop {
            let end_pt = *open_polylines[opl_idx].points.last().expect("non-empty");
            let (next_start, next_dist) = lookup.find(end_pt, open_polylines);
            let front_pt = open_polylines[opl_idx].points[0];
            let dx = f64::from(end_pt.x - front_pt.x);
            let dy = f64::from(end_pt.y - front_pt.y);
            let close_dist2 = dx * dx + dy * dy;
            let max_gap_f = f64::from(max_gap_scaled);
            let mut loop_closed = close_dist2 < max_gap_f * max_gap_f;
            if next_start.is_some() && loop_closed && close_dist2 < next_dist {
                loop_closed =
                    close_dist2.sqrt() < 0.3 * polyline_length(&open_polylines[opl_idx].points);
            }
            if loop_closed {
                open_polylines[opl_idx].consumed = false;
                lookup.erase(
                    OpenPolylineEnd {
                        polyline: opl_idx,
                        start: true,
                    },
                    open_polylines,
                );
                if close_dist2 == 0.0 {
                    open_polylines[opl_idx].points.pop();
                }
                if open_polylines[opl_idx].points.len() >= 3 {
                    if try_connect_reversed
                        && n_segments_joined > 1
                        && polygon_area_signed(&open_polylines[opl_idx].points) < 0.0
                    {
                        open_polylines[opl_idx].points.reverse();
                    }
                    let pts = std::mem::take(&mut open_polylines[opl_idx].points);
                    loops.push(Polygon::new(pts));
                } else {
                    open_polylines[opl_idx].points.clear();
                }
                open_polylines[opl_idx].consumed = true;
                break;
            }
            let Some(next_start) = next_start else {
                open_polylines[opl_idx].consumed = false;
                if try_connect_reversed {
                    lookup.insert(end, open_polylines);
                }
                break;
            };

            let opl2_idx = next_start.polyline;
            let mut next_pts = std::mem::take(&mut open_polylines[opl2_idx].points);
            // Put points back temporarily so lookup.erase reads endpoints before clearing.
            open_polylines[opl2_idx].points.clone_from(&next_pts);
            lookup.erase(
                OpenPolylineEnd {
                    polyline: opl2_idx,
                    start: true,
                },
                open_polylines,
            );
            if try_connect_reversed {
                lookup.erase(
                    OpenPolylineEnd {
                        polyline: opl2_idx,
                        start: false,
                    },
                    open_polylines,
                );
            }
            if next_start.start {
                if next_pts.first() == Some(&end_pt) {
                    open_polylines[opl_idx]
                        .points
                        .extend_from_slice(&next_pts[1..]);
                } else {
                    open_polylines[opl_idx].points.append(&mut next_pts);
                }
            } else {
                next_pts.reverse();
                if next_pts.first() == Some(&end_pt) {
                    open_polylines[opl_idx]
                        .points
                        .extend_from_slice(&next_pts[1..]);
                } else {
                    open_polylines[opl_idx].points.append(&mut next_pts);
                }
            }
            n_segments_joined += 1;
            open_polylines[opl2_idx].points.clear();
            open_polylines[opl2_idx].consumed = true;
        }
    }
}

/// `make_loops` (`TriangleMeshSlicer.cpp:1444-1601`).
pub(crate) fn make_loops_layer(lines: &mut [IntersectionLine], mode: SlicingMode) -> Polygons {
    let mut loops = Polygons::new();
    let mut open_polylines = Vec::new();
    chain_lines_by_triangle_connectivity(lines, &mut loops, &mut open_polylines);
    chain_open_polylines_exact(&mut open_polylines, &mut loops, false);
    chain_open_polylines_exact(&mut open_polylines, &mut loops, true);
    chain_open_polylines_close_gaps(&mut open_polylines, &mut loops, 2.0, false);
    chain_open_polylines_close_gaps(&mut open_polylines, &mut loops, 2.0, true);

    if !loops.is_empty() {
        match mode {
            SlicingMode::Regular | SlicingMode::EvenOdd => {}
            SlicingMode::Positive => {
                for poly in &mut loops {
                    poly.make_counter_clockwise();
                }
            }
            SlicingMode::PositiveLargestContour => {
                let mut max_area = 0.0_f64;
                let mut max_idx = 0usize;
                for (idx, poly) in loops.iter().enumerate() {
                    let a = poly.area();
                    if a.abs() > max_area.abs() {
                        max_area = a;
                        max_idx = idx;
                    }
                }
                let mut best = loops.swap_remove(max_idx);
                if max_area < 0.0 {
                    best.points.reverse();
                }
                loops.clear();
                loops.push(best);
            }
        }
    }
    loops
}
