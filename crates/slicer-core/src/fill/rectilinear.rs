//! Rectilinear and aligned-rectilinear infill generators.
//!
//! Translated from `src/libslic3r/Fill/FillRectilinear.{hpp,cpp}` and
//! `src/libslic3r/{Polygon,MultiPoint}.{hpp,cpp}` of `PrusaSlicer` `version_2.9.7`.
//! Copyright (C) Prusa Research 2016 - 2023 Vojtěch Bubník et al.
//! Copyright (C) 2017 Eyal Soha
//! Copyright (C) Slic3r 2011 - 2016 Alessandro Ranellucci et al.
//! (`AGPL-3.0-only`).

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss
)]

use std::cmp::Ordering;

use starstar_slicer_geom::clipper::JoinType;
use starstar_slicer_geom::clipper_utils::offset;
use starstar_slicer_geom::stl_compat::sort_by;
use starstar_slicer_geom::{
    BoundingBox, Coord, Coordf, ExPolygon, Point, Points, Polygon, Polygons, Polyline, Polylines,
    scale_, unscale,
};

use super::{FillBase, FillParams, SCALED_EPSILON, align_to_grid_point};
use crate::surface::Surface;

const EPSILON: Coordf = 1.0e-4;
const DEFAULT_MITER_LIMIT: f64 = 3.0;
const INFILL_OVERLAP_OVER_SPACING: f32 = 0.45;

#[inline]
fn prev_idx_modulo(idx: usize, count: usize) -> usize {
    if idx == 0 { count - 1 } else { idx - 1 }
}

#[inline]
fn next_idx_modulo(idx: usize, count: usize) -> usize {
    if idx + 1 == count { 0 } else { idx + 1 }
}

fn rotate_points_multipoint(points: &mut [Point], angle: Coordf) {
    let cos_a = angle.cos();
    let sin_a = angle.sin();
    for pt in points {
        let cur_x = Coordf::from(pt.x);
        let cur_y = Coordf::from(pt.y);
        pt.x = (cos_a * cur_x - sin_a * cur_y).round() as Coord;
        pt.y = (cos_a * cur_y + sin_a * cur_x).round() as Coord;
    }
}

fn rotate_expolygon_multipoint(ex: &mut ExPolygon, angle: Coordf) {
    rotate_points_multipoint(&mut ex.contour.points, angle);
    for hole in &mut ex.holes {
        rotate_points_multipoint(&mut hole.points, angle);
    }
}

fn remove_duplicate_points(points: &mut Points) -> bool {
    if points.len() <= 1 {
        return false;
    }
    let mut j = 0_usize;
    for i in 1..points.len() {
        if points[j] != points[i] {
            j += 1;
            if j < i {
                points[j] = points[i];
            }
        }
    }
    j += 1;
    if j < points.len() {
        points.truncate(j);
        true
    } else {
        false
    }
}

fn is_stick(p1: Point, p2: Point, p3: Point) -> bool {
    let v1 = p2 - p1;
    let v2 = p3 - p2;
    let dir = i64::from(v1.x) * i64::from(v2.x) + i64::from(v1.y) * i64::from(v2.y);
    if dir > 0 {
        return false;
    }
    let l2_1 = Coordf::from(v1.x) * Coordf::from(v1.x) + Coordf::from(v1.y) * Coordf::from(v1.y);
    let l2_2 = Coordf::from(v2.x) * Coordf::from(v2.x) + Coordf::from(v2.y) * Coordf::from(v2.y);
    if dir == 0 {
        return l2_1 == 0.0 || l2_2 == 0.0;
    }
    let cross = Coordf::from(v1.x) * Coordf::from(v2.y) - Coordf::from(v2.x) * Coordf::from(v1.y);
    let dist2 = cross * cross / l2_1.max(l2_2);
    dist2 < EPSILON * EPSILON
}

fn remove_sticks_poly(poly: &mut Polygon) -> bool {
    let mut modified = false;
    if poly.points.len() >= 3 {
        let mut j = 1_usize;
        for i in 1..(poly.points.len() - 1) {
            if !is_stick(poly.points[j - 1], poly.points[i], poly.points[i + 1]) {
                if j < i {
                    poly.points[j] = poly.points[i];
                }
                j += 1;
            }
        }
        j += 1;
        if j < poly.points.len() {
            poly.points[j - 1] = *poly.points.last().unwrap();
            poly.points.truncate(j);
            modified = true;
        }
    }
    while poly.points.len() >= 3
        && is_stick(
            poly.points[poly.points.len() - 2],
            poly.points[poly.points.len() - 1],
            poly.points[0],
        )
    {
        poly.points.pop();
        modified = true;
    }
    while poly.points.len() >= 3
        && is_stick(
            *poly.points.last().unwrap(),
            poly.points[0],
            poly.points[1],
        )
    {
        poly.points.remove(0);
    }
    modified
}

fn remove_sticks_polys(polys: &mut Polygons) -> bool {
    let mut modified = false;
    let mut j = 0_usize;
    for i in 0..polys.len() {
        modified |= remove_sticks_poly(&mut polys[i]);
        if polys[i].points.len() >= 3 {
            if j < i {
                polys.swap(i, j);
            }
            j += 1;
        }
    }
    if j < polys.len() {
        polys.truncate(j);
    }
    modified
}

fn remove_sticks_expoly(ex: &mut ExPolygon) -> bool {
    let m1 = remove_sticks_poly(&mut ex.contour);
    let m2 = remove_sticks_polys(&mut ex.holes);
    m1 || m2
}

fn remove_small(polys: &mut Polygons, min_area: f64) -> bool {
    let mut modified = false;
    let mut j = 0_usize;
    for i in 0..polys.len() {
        if polys[i].area().abs() >= min_area {
            if j < i {
                polys.swap(i, j);
            }
            j += 1;
        } else {
            modified = true;
        }
    }
    if j < polys.len() {
        polys.truncate(j);
    }
    modified
}

fn expolygon_to_polygons(ex: &ExPolygon) -> Polygons {
    let mut out = Vec::with_capacity(1 + ex.holes.len());
    out.push(ex.contour.clone());
    out.extend(ex.holes.iter().cloned());
    out
}

fn segment_length(poly: &Polygon, seg1: usize, p1: Point, seg2: usize, p2: Point) -> Coordf {
    let mut p_prev = p1;
    let mut len = 0.0_f64;
    if seg1 <= seg2 {
        for i in seg1..seg2 {
            let p_this = poly.points[i];
            len += (p_prev - p_this).norm();
            p_prev = p_this;
        }
    } else {
        for i in seg1..poly.points.len() {
            let p_this = poly.points[i];
            len += (p_prev - p_this).norm();
            p_prev = p_this;
        }
        for i in 0..seg2 {
            let p_this = poly.points[i];
            len += (p_prev - p_this).norm();
            p_prev = p_this;
        }
    }
    len + (p_prev - p2).norm()
}

fn polygon_segment_append(out: &mut Points, polygon: &Polygon, seg1: usize, seg2: usize) {
    match seg1.cmp(&seg2) {
        Ordering::Equal => {}
        Ordering::Less => {
            out.extend_from_slice(&polygon.points[seg1..seg2]);
        }
        Ordering::Greater => {
            out.reserve(seg2 + polygon.points.len() - seg1);
            out.extend_from_slice(&polygon.points[seg1..]);
            out.extend_from_slice(&polygon.points[..seg2]);
        }
    }
}

fn polygon_segment_append_reversed(out: &mut Points, polygon: &Polygon, seg1: usize, seg2: usize) {
    if seg1 >= seg2 {
        out.reserve(seg1 - seg2);
        for i in (seg2 + 1..=seg1).rev() {
            out.push(polygon.points[i - 1]);
        }
    } else {
        out.reserve(seg2 + polygon.points.len() - seg1);
        for i in (1..=seg1).rev() {
            out.push(polygon.points[i - 1]);
        }
        for i in (seg2 + 1..=polygon.points.len()).rev() {
            out.push(polygon.points[i - 1]);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum IntersectionType {
    Unknown,
    OuterLow,
    OuterHigh,
    InnerLow,
    InnerHigh,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LinkType {
    Horizontal,
    Up,
    Down,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LinkQuality {
    Invalid,
    Valid,
    TooLong,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Side {
    Left,
    Right,
}

#[derive(Debug, Clone)]
struct SegmentIntersection {
    contour_idx: usize,
    segment_idx: usize,
    pos_p: i64,
    pos_q: u32,
    prev_on_contour: i32,
    next_on_contour: i32,
    ty: IntersectionType,
    prev_on_contour_type: LinkType,
    next_on_contour_type: LinkType,
    prev_on_contour_quality: LinkQuality,
    next_on_contour_quality: LinkQuality,
    consumed_vertical_up: bool,
    consumed_perimeter_right: bool,
}

impl Default for SegmentIntersection {
    fn default() -> Self {
        Self {
            contour_idx: 0,
            segment_idx: 0,
            pos_p: 0,
            pos_q: 1,
            prev_on_contour: 0,
            next_on_contour: 0,
            ty: IntersectionType::Unknown,
            prev_on_contour_type: LinkType::Horizontal,
            next_on_contour_type: LinkType::Horizontal,
            prev_on_contour_quality: LinkQuality::Valid,
            next_on_contour_quality: LinkQuality::Valid,
            consumed_vertical_up: false,
            consumed_perimeter_right: false,
        }
    }
}

impl SegmentIntersection {
    fn pos(&self) -> Coord {
        let mut p = self.pos_p;
        let half_q = i64::from(self.pos_q >> 1);
        if p < 0 {
            p -= half_q;
        } else {
            p += half_q;
        }
        (p / i64::from(self.pos_q)) as Coord
    }

    const fn is_inner(&self) -> bool {
        matches!(self.ty, IntersectionType::InnerLow | IntersectionType::InnerHigh)
    }

    const fn is_outer(&self) -> bool {
        matches!(self.ty, IntersectionType::OuterLow | IntersectionType::OuterHigh)
    }

    const fn is_low(&self) -> bool {
        matches!(self.ty, IntersectionType::InnerLow | IntersectionType::OuterLow)
    }

    const fn has_left_horizontal(&self) -> bool {
        matches!(self.prev_on_contour_type, LinkType::Horizontal)
    }

    const fn has_right_horizontal(&self) -> bool {
        matches!(self.next_on_contour_type, LinkType::Horizontal)
    }

    const fn has_left_vertical_up(&self) -> bool {
        matches!(self.prev_on_contour_type, LinkType::Up)
    }

    const fn has_left_vertical_down(&self) -> bool {
        matches!(self.prev_on_contour_type, LinkType::Down)
    }

    const fn has_left_vertical(&self) -> bool {
        self.has_left_vertical_up() || self.has_left_vertical_down()
    }

    const fn has_right_vertical_up(&self) -> bool {
        matches!(self.next_on_contour_type, LinkType::Up)
    }

    const fn has_right_vertical_down(&self) -> bool {
        matches!(self.next_on_contour_type, LinkType::Down)
    }

    const fn has_right_vertical(&self) -> bool {
        self.has_right_vertical_up() || self.has_right_vertical_down()
    }

    const fn has_vertical(&self, side: Side) -> bool {
        match side {
            Side::Left => self.has_left_vertical(),
            Side::Right => self.has_right_vertical(),
        }
    }

    const fn left_horizontal(&self) -> i32 {
        if self.has_left_horizontal() {
            self.prev_on_contour
        } else {
            -1
        }
    }

    const fn right_horizontal(&self) -> i32 {
        if self.has_right_horizontal() {
            self.next_on_contour
        } else {
            -1
        }
    }

    const fn horizontal(&self, side: Side) -> i32 {
        match side {
            Side::Left => self.left_horizontal(),
            Side::Right => self.right_horizontal(),
        }
    }

    const fn horizontal_quality(&self, side: Side) -> LinkQuality {
        match side {
            Side::Left => self.prev_on_contour_quality,
            Side::Right => self.next_on_contour_quality,
        }
    }

    const fn left_vertical_up(&self) -> i32 {
        if self.has_left_vertical_up() {
            self.prev_on_contour
        } else {
            -1
        }
    }

    const fn left_vertical_down(&self) -> i32 {
        if self.has_left_vertical_down() {
            self.prev_on_contour
        } else {
            -1
        }
    }

    const fn left_vertical(&self) -> i32 {
        if self.has_left_vertical() {
            self.prev_on_contour
        } else {
            -1
        }
    }

    const fn right_vertical_up(&self) -> i32 {
        if self.has_right_vertical_up() {
            self.next_on_contour
        } else {
            -1
        }
    }

    const fn right_vertical_down(&self) -> i32 {
        if self.has_right_vertical_down() {
            self.next_on_contour
        } else {
            -1
        }
    }

    const fn right_vertical(&self) -> i32 {
        if self.has_right_vertical() {
            self.next_on_contour
        } else {
            -1
        }
    }

    const fn vertical_up(&self) -> i32 {
        if self.has_left_vertical_up() {
            self.left_vertical_up()
        } else {
            self.right_vertical_up()
        }
    }

    const fn vertical_up_quality(&self) -> LinkQuality {
        if self.has_left_vertical_up() {
            self.prev_on_contour_quality
        } else {
            self.next_on_contour_quality
        }
    }

    const fn vertical_down(&self) -> i32 {
        if self.has_left_vertical_down() {
            self.left_vertical_down()
        } else {
            self.right_vertical_down()
        }
    }

    const fn vertical_down_quality(&self) -> LinkQuality {
        if self.has_left_vertical_down() {
            self.prev_on_contour_quality
        } else {
            self.next_on_contour_quality
        }
    }

    const fn vertical_outside(&self) -> i32 {
        if self.is_low() {
            self.vertical_down()
        } else {
            self.vertical_up()
        }
    }

    const fn vertical_outside_quality(&self) -> LinkQuality {
        if self.is_low() {
            self.vertical_down_quality()
        } else {
            self.vertical_up_quality()
        }
    }

    fn cmp_rational(&self, other: &Self) -> Ordering {
        if self.pos_p == 0 || other.pos_p == 0 {
            return self.pos_p.cmp(&other.pos_p);
        }
        let sign1 = if self.pos_p > 0 { 1_i8 } else { -1_i8 };
        let sign2 = if other.pos_p > 0 { 1_i8 } else { -1_i8 };
        if sign1 != sign2 {
            return if sign1 < 0 {
                Ordering::Less
            } else {
                Ordering::Greater
            };
        }
        let p1 = self.pos_p.unsigned_abs();
        let p2 = other.pos_p.unsigned_abs();
        let q1 = u64::from(self.pos_q);
        let q2 = u64::from(other.pos_q);
        let lhs = u128::from(p1) * u128::from(q2);
        let rhs = u128::from(p2) * u128::from(q1);
        if sign1 < 0 {
            rhs.cmp(&lhs)
        } else {
            lhs.cmp(&rhs)
        }
    }
}

#[derive(Debug, Clone, Default)]
struct SegmentedIntersectionLine {
    pos: Coord,
    intersections: Vec<SegmentIntersection>,
}

struct ExPolygonWithOffset {
    polygons_src: ExPolygon,
    polygons_outer: Polygons,
    polygons_inner: Polygons,
    n_contours_outer: usize,
    n_contours_inner: usize,
    n_contours: usize,
}

impl ExPolygonWithOffset {
    fn new(expolygon: &ExPolygon, angle: f32, aoffset1: Coord, aoffset2: Coord) -> Self {
        let mut polygons_src = expolygon.clone();
        if angle != 0.0_f32 {
            rotate_expolygon_multipoint(&mut polygons_src, Coordf::from(angle));
        }

        remove_sticks_expoly(&mut polygons_src);
        let src_polys = expolygon_to_polygons(&polygons_src);
        let mut polygons_outer = if aoffset1 == 0 {
            src_polys
        } else {
            offset(&src_polys, aoffset1 as f32, JoinType::Miter, DEFAULT_MITER_LIMIT)
        };
        let mut polygons_inner = if aoffset2 < 0 {
            offset(
                &polygons_outer,
                (aoffset2 - aoffset1) as f32,
                JoinType::Miter,
                DEFAULT_MITER_LIMIT,
            )
        } else {
            Vec::new()
        };

        let min_area_threshold = 0.01 * Coordf::from(aoffset2) * Coordf::from(aoffset2);
        remove_small(&mut polygons_outer, min_area_threshold);
        remove_small(&mut polygons_inner, min_area_threshold);
        remove_sticks_polys(&mut polygons_outer);
        remove_sticks_polys(&mut polygons_inner);

        let n_contours_outer = polygons_outer.len();
        let n_contours_inner = polygons_inner.len();
        let n_contours = n_contours_outer + n_contours_inner;

        let mut out = Self {
            polygons_src,
            polygons_outer,
            polygons_inner,
            n_contours_outer,
            n_contours_inner,
            n_contours,
        };
        for i in 0..n_contours {
            remove_duplicate_points(&mut out.contour_mut(i).points);
        }
        out
    }

    const fn is_contour_outer(&self, idx: usize) -> bool {
        idx < self.n_contours_outer
    }

    fn contour(&self, idx: usize) -> &Polygon {
        if self.is_contour_outer(idx) {
            &self.polygons_outer[idx]
        } else {
            &self.polygons_inner[idx - self.n_contours_outer]
        }
    }

    fn contour_mut(&mut self, idx: usize) -> &mut Polygon {
        if self.is_contour_outer(idx) {
            &mut self.polygons_outer[idx]
        } else {
            &mut self.polygons_inner[idx - self.n_contours_outer]
        }
    }

    fn bounding_box_src(&self) -> BoundingBox {
        self.polygons_src.bounding_box()
    }
}

#[inline]
fn distance_of_segments(poly: &Polygon, seg1: usize, seg2: usize, forward: bool) -> i32 {
    let mut d = seg2 as i32 - seg1 as i32;
    if !forward {
        d = -d;
    }
    if d < 0 {
        d += poly.points.len() as i32;
    }
    d
}

fn intersection_on_prev_next_vertical_line_valid(
    segs: &[SegmentedIntersectionLine],
    i_vertical_line: usize,
    i_intersection: usize,
    side: Side,
) -> bool {
    let vline_this = &segs[i_vertical_line];
    let it_this = &vline_this.intersections[i_intersection];
    if it_this.has_vertical(side) {
        return false;
    }
    let i_intersection_other = it_this.horizontal(side);
    if i_intersection_other == -1 {
        return false;
    }
    let other_line_idx = match side {
        Side::Right => i_vertical_line + 1,
        Side::Left => i_vertical_line - 1,
    };
    let vline_other = &segs[other_line_idx];
    let other_idx = i_intersection_other as usize;
    let it_other = &vline_other.intersections[other_idx];
    let other2_idx = if it_other.is_low() {
        other_idx - 1
    } else {
        other_idx + 1
    };
    if vline_other.intersections[other2_idx].is_inner() {
        return false;
    }
    if it_this.horizontal_quality(side) != LinkQuality::Valid {
        return false;
    }
    let consumed_horiz = match side {
        Side::Right => it_this.consumed_perimeter_right,
        Side::Left => it_other.consumed_perimeter_right,
    };
    if consumed_horiz {
        return false;
    }
    let consumed_vert = if it_other.is_low() {
        it_other.consumed_vertical_up
    } else {
        vline_other.intersections[other_idx - 1].consumed_vertical_up
    };
    !consumed_vert
}

fn intersection_on_prev_vertical_line_valid(
    segs: &[SegmentedIntersectionLine],
    i_vertical_line: usize,
    i_intersection: usize,
) -> bool {
    intersection_on_prev_next_vertical_line_valid(segs, i_vertical_line, i_intersection, Side::Left)
}

fn intersection_on_next_vertical_line_valid(
    segs: &[SegmentedIntersectionLine],
    i_vertical_line: usize,
    i_intersection: usize,
) -> bool {
    intersection_on_prev_next_vertical_line_valid(
        segs,
        i_vertical_line,
        i_intersection,
        Side::Right,
    )
}

fn measure_perimeter_horizontal_segment_length(
    poly_with_offset: &ExPolygonWithOffset,
    segs: &[SegmentedIntersectionLine],
    i_vertical_line: usize,
    i_intersection: usize,
    i_intersection2: usize,
) -> Coordf {
    let vline = &segs[i_vertical_line];
    let it = &vline.intersections[i_intersection];
    let vline2 = &segs[i_vertical_line + 1];
    let it2 = &vline2.intersections[i_intersection2];
    let poly = poly_with_offset.contour(it.contour_idx);
    let p1 = Point::new(vline.pos, it.pos());
    let p2 = Point::new(vline2.pos, it2.pos());
    if it.is_low() {
        segment_length(poly, it.segment_idx, p1, it2.segment_idx, p2)
    } else {
        segment_length(poly, it2.segment_idx, p2, it.segment_idx, p1)
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_perimeter_prev_next_segment(
    poly_with_offset: &ExPolygonWithOffset,
    segs: &[SegmentedIntersectionLine],
    i_vertical_line: usize,
    i_inner_contour: usize,
    i_intersection: usize,
    i_intersection2: usize,
    out: &mut Polyline,
    dir_is_next: bool,
) {
    let i_vertical_line_other = if dir_is_next {
        i_vertical_line + 1
    } else {
        i_vertical_line - 1
    };
    let il = &segs[i_vertical_line];
    let itsct = &il.intersections[i_intersection];
    let il2 = &segs[i_vertical_line_other];
    let itsct2 = &il2.intersections[i_intersection2];
    let poly = poly_with_offset.contour(i_inner_contour);
    let forward = itsct.is_low() == dir_is_next;
    if forward {
        polygon_segment_append(&mut out.points, poly, itsct.segment_idx, itsct2.segment_idx);
    } else {
        polygon_segment_append_reversed(
            &mut out.points,
            poly,
            itsct.segment_idx,
            itsct2.segment_idx,
        );
    }
    out.points.push(Point::new(il2.pos, itsct2.pos()));
}

fn measure_perimeter_segment_on_vertical_line_length(
    poly_with_offset: &ExPolygonWithOffset,
    segs: &[SegmentedIntersectionLine],
    i_vertical_line: usize,
    i_intersection: usize,
    i_intersection2: usize,
    forward: bool,
) -> Coordf {
    let il = &segs[i_vertical_line];
    let itsct = &il.intersections[i_intersection];
    let itsct2 = &il.intersections[i_intersection2];
    let poly = poly_with_offset.contour(itsct.contour_idx);
    let p1 = Point::new(il.pos, itsct.pos());
    let p2 = Point::new(il.pos, itsct2.pos());
    if forward {
        segment_length(poly, itsct.segment_idx, p1, itsct2.segment_idx, p2)
    } else {
        segment_length(poly, itsct2.segment_idx, p2, itsct.segment_idx, p1)
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_perimeter_segment_on_vertical_line(
    poly_with_offset: &ExPolygonWithOffset,
    segs: &[SegmentedIntersectionLine],
    i_vertical_line: usize,
    i_inner_contour: usize,
    i_intersection: usize,
    i_intersection2: usize,
    out: &mut Polyline,
    forward: bool,
) {
    let il = &segs[i_vertical_line];
    let itsct = &il.intersections[i_intersection];
    let itsct2 = &il.intersections[i_intersection2];
    let poly = poly_with_offset.contour(i_inner_contour);
    if forward {
        polygon_segment_append(&mut out.points, poly, itsct.segment_idx, itsct2.segment_idx);
    } else {
        polygon_segment_append_reversed(
            &mut out.points,
            poly,
            itsct.segment_idx,
            itsct2.segment_idx,
        );
    }
    out.points.push(Point::new(il.pos, itsct2.pos()));
}

fn intersect_contour_with_vlines(
    poly_with_offset: &ExPolygonWithOffset,
    contour_idx: usize,
    x0: Coord,
    line_spacing: Coord,
    segs: &mut [SegmentedIntersectionLine],
) {
    let contour = &poly_with_offset.contour(contour_idx).points;
    if contour.len() < 2 {
        return;
    }
    for segment_idx in 0..contour.len() {
        let i_prev = prev_idx_modulo(segment_idx, contour.len());
        let p1 = contour[i_prev];
        let p2 = contour[segment_idx];
        let (l, r) = if p1.x <= p2.x {
            (p1.x, p2.x)
        } else {
            (p2.x, p1.x)
        };

        let mut il = (l - x0) / line_spacing;
        while il * line_spacing + x0 < l {
            il += 1;
        }
        il = il.max(0);

        let mut ir = (r - x0 + line_spacing) / line_spacing;
        while ir * line_spacing + x0 > r {
            ir -= 1;
        }
        ir = ir.min(segs.len() as Coord - 1);

        if il > ir {
            continue;
        }

        for i in il..=ir {
            let line = &mut segs[i as usize];
            let this_x = line.pos;
            let mut is = SegmentIntersection {
                contour_idx,
                segment_idx,
                ..SegmentIntersection::default()
            };
            if p1.x == this_x {
                if p2.x == this_x {
                    continue;
                }
                let p0 = contour[prev_idx_modulo(i_prev, contour.len())];
                if i64::from(p0.x - p1.x) * i64::from(p2.x - p1.x) > 0 {
                    continue;
                }
                is.pos_p = i64::from(p1.y);
                is.pos_q = 1;
            } else if p2.x == this_x {
                let p3 = contour[next_idx_modulo(segment_idx, contour.len())];
                if i64::from(p3.x - p2.x) * i64::from(p1.x - p2.x) > 0 {
                    continue;
                }
                is.pos_p = i64::from(p2.y);
                is.pos_q = 1;
            } else {
                if p2.x > p1.x {
                    is.pos_p = i64::from(this_x - p1.x);
                    is.pos_q = (p2.x - p1.x) as u32;
                } else {
                    is.pos_p = i64::from(p1.x - this_x);
                    is.pos_q = (p1.x - p2.x) as u32;
                }
                is.pos_p *= i64::from(p2.y - p1.y);
                is.pos_p += i64::from(p1.y) * i64::from(is.pos_q);
            }
            line.intersections.push(is);
        }
    }
}

fn slice_region_by_vertical_lines(
    poly_with_offset: &ExPolygonWithOffset,
    n_vlines: usize,
    x0: Coord,
    line_spacing: Coord,
) -> Option<Vec<SegmentedIntersectionLine>> {
    let mut segs: Vec<SegmentedIntersectionLine> = (0..n_vlines)
        .map(|i| SegmentedIntersectionLine {
            pos: x0 + (i as Coord) * line_spacing,
            intersections: Vec::new(),
        })
        .collect();

    for contour_idx in 0..poly_with_offset.n_contours {
        intersect_contour_with_vlines(poly_with_offset, contour_idx, x0, line_spacing, &mut segs);
    }

    for sil in &mut segs {
        sort_by(&mut sil.intersections, |a, b| {
            a.cmp_rational(b) == Ordering::Less
        });
        let mut j = 0_usize;
        for i in 0..sil.intersections.len() {
            let contour_idx = sil.intersections[i].contour_idx;
            let segment_idx = sil.intersections[i].segment_idx;
            let contour = &poly_with_offset.contour(contour_idx).points;
            let i_prev = prev_idx_modulo(segment_idx, contour.len());
            let dir = contour[segment_idx].x - contour[i_prev].x;
            let low = dir > 0;
            let ty = if poly_with_offset.is_contour_outer(contour_idx) {
                if low {
                    IntersectionType::OuterLow
                } else {
                    IntersectionType::OuterHigh
                }
            } else if low {
                IntersectionType::InnerLow
            } else {
                IntersectionType::InnerHigh
            };
            sil.intersections[i].ty = ty;

            let mut take_next = true;
            if j > 0 {
                let is2 = &sil.intersections[j - 1];
                let is = &sil.intersections[i];
                if contour_idx == is2.contour_idx && is.pos_q == 1 && is2.pos_q == 1 {
                    if is.pos_p == is2.pos_p {
                        take_next = false;
                    } else if is.ty == is2.ty {
                        if !low {
                            sil.intersections[j - 1] = sil.intersections[i].clone();
                        }
                        take_next = false;
                    }
                }
            }
            if take_next {
                if j < i {
                    sil.intersections[j] = sil.intersections[i].clone();
                }
                j += 1;
            }
        }
        if j < sil.intersections.len() {
            sil.intersections.truncate(j);
        }
    }

    // Validate segments just like PrusaSlicer's ASSERT_THROW -> InfillFailedException.
    for sil in &segs {
        if (sil.intersections.len() & 1) != 0 {
            return None;
        }
        let mut i = 0;
        while i < sil.intersections.len() {
            if sil.intersections[i].ty != IntersectionType::OuterLow {
                return None;
            }
            let mut j = i + 1;
            if j >= sil.intersections.len()
                || (sil.intersections[j].ty != IntersectionType::InnerLow
                    && sil.intersections[j].ty != IntersectionType::OuterHigh)
            {
                return None;
            }
            while j < sil.intersections.len() && sil.intersections[j].is_inner() {
                j += 1;
            }
            if j >= sil.intersections.len()
                || (j & 1) != 1
                || sil.intersections[j].ty != IntersectionType::OuterHigh
            {
                return None;
            }
            if i + 1 != j && sil.intersections[j - 1].ty != IntersectionType::InnerHigh {
                return None;
            }
            i = j + 1;
        }
    }

    Some(segs)
}

fn connect_segment_intersections_by_contours(
    poly_with_offset: &ExPolygonWithOffset,
    segs: &mut [SegmentedIntersectionLine],
    params: &FillParams,
    link_max_length: Coord,
) {
    let n_vlines = segs.len();
    for i_vline in 0..n_vlines {
        let n_itsct = segs[i_vline].intersections.len();
        for i_intersection in 0..n_itsct {
            let itsct = segs[i_vline].intersections[i_intersection].clone();
            let poly = poly_with_offset.contour(itsct.contour_idx);
            let forward = itsct.is_low();

            let mut iprev = -1_i32;
            let mut d_prev = i32::MAX;
            if i_vline > 0 {
                for (i, itsct2) in segs[i_vline - 1].intersections.iter().enumerate() {
                    if itsct.contour_idx == itsct2.contour_idx && itsct.ty == itsct2.ty {
                        let d =
                            distance_of_segments(poly, itsct2.segment_idx, itsct.segment_idx, forward);
                        if d < d_prev {
                            iprev = i as i32;
                            d_prev = d;
                        }
                    }
                }
            }

            let mut inext = -1_i32;
            let mut d_next = i32::MAX;
            if i_vline + 1 < n_vlines {
                for (i, itsct2) in segs[i_vline + 1].intersections.iter().enumerate() {
                    if itsct.contour_idx == itsct2.contour_idx && itsct.ty == itsct2.ty {
                        let d =
                            distance_of_segments(poly, itsct.segment_idx, itsct2.segment_idx, forward);
                        if d < d_next {
                            inext = i as i32;
                            d_next = d;
                        }
                    }
                }
            }

            let mut same_prev = false;
            let mut same_next = false;
            for (i, it2) in segs[i_vline].intersections.iter().enumerate() {
                if i != i_intersection && it2.contour_idx == itsct.contour_idx && it2.ty != itsct.ty
                {
                    let d1 = distance_of_segments(poly, it2.segment_idx, itsct.segment_idx, forward);
                    if d1 < d_prev {
                        iprev = i as i32;
                        d_prev = d1;
                        same_prev = true;
                    }
                    let d2 = distance_of_segments(poly, itsct.segment_idx, it2.segment_idx, forward);
                    if d2 < d_next {
                        inext = i as i32;
                        d_next = d2;
                        same_next = true;
                    }
                }
            }

            let mut prev_quality = LinkQuality::Valid;
            let mut next_quality = LinkQuality::Valid;

            if same_prev {
                let (lo, hi) = if i_intersection < iprev as usize {
                    (i_intersection + 1, iprev as usize)
                } else {
                    (iprev as usize + 1, i_intersection)
                };
                if segs[i_vline].intersections[lo..hi]
                    .iter()
                    .any(SegmentIntersection::is_inner)
                {
                    prev_quality = LinkQuality::Invalid;
                }
            }

            if same_next {
                let (lo, hi) = if i_intersection < inext as usize {
                    (i_intersection + 1, inext as usize)
                } else {
                    (inext as usize + 1, i_intersection)
                };
                if segs[i_vline].intersections[lo..hi]
                    .iter()
                    .any(SegmentIntersection::is_inner)
                {
                    next_quality = LinkQuality::Invalid;
                }
            }

            if same_prev
                && same_next
                && ((iprev as usize > i_intersection) == (inext as usize > i_intersection))
            {
                prev_quality = LinkQuality::Invalid;
                next_quality = LinkQuality::Invalid;
            }

            if params.dont_connect() {
                if prev_quality == LinkQuality::Valid {
                    prev_quality = LinkQuality::TooLong;
                }
                if next_quality == LinkQuality::Valid {
                    next_quality = LinkQuality::TooLong;
                }
            } else if link_max_length > 0 {
                let max_len = Coordf::from(link_max_length);
                if prev_quality == LinkQuality::Valid {
                    let len = if same_prev {
                        measure_perimeter_segment_on_vertical_line_length(
                            poly_with_offset,
                            segs,
                            i_vline,
                            iprev as usize,
                            i_intersection,
                            forward,
                        )
                    } else {
                        measure_perimeter_horizontal_segment_length(
                            poly_with_offset,
                            segs,
                            i_vline - 1,
                            iprev as usize,
                            i_intersection,
                        )
                    };
                    if len > max_len {
                        prev_quality = LinkQuality::TooLong;
                    }
                }
                if next_quality == LinkQuality::Valid {
                    let len = if same_next {
                        measure_perimeter_segment_on_vertical_line_length(
                            poly_with_offset,
                            segs,
                            i_vline,
                            i_intersection,
                            inext as usize,
                            forward,
                        )
                    } else {
                        measure_perimeter_horizontal_segment_length(
                            poly_with_offset,
                            segs,
                            i_vline,
                            i_intersection,
                            inext as usize,
                        )
                    };
                    if len > max_len {
                        next_quality = LinkQuality::TooLong;
                    }
                }
            }

            let target = &mut segs[i_vline].intersections[i_intersection];
            target.prev_on_contour = iprev;
            target.prev_on_contour_type = if same_prev {
                if (iprev as usize) < i_intersection {
                    LinkType::Down
                } else {
                    LinkType::Up
                }
            } else {
                LinkType::Horizontal
            };
            target.next_on_contour = inext;
            target.next_on_contour_type = if same_next {
                if (inext as usize) < i_intersection {
                    LinkType::Down
                } else {
                    LinkType::Up
                }
            } else {
                LinkType::Horizontal
            };
            target.prev_on_contour_quality = prev_quality;
            target.next_on_contour_quality = next_quality;
        }

        // Symmetrize LinkQuality::Invalid on vertical connections.
        for i_intersection in 0..n_itsct {
            let left_vert = segs[i_vline].intersections[i_intersection].left_vertical();
            let prev_invalid = segs[i_vline].intersections[i_intersection].prev_on_contour_quality
                == LinkQuality::Invalid;
            if left_vert >= 0 && prev_invalid {
                segs[i_vline].intersections[left_vert as usize].prev_on_contour_quality =
                    LinkQuality::Invalid;
            }
            let right_vert = segs[i_vline].intersections[i_intersection].right_vertical();
            let next_invalid = segs[i_vline].intersections[i_intersection].next_on_contour_quality
                == LinkQuality::Invalid;
            if right_vert >= 0 && next_invalid {
                segs[i_vline].intersections[right_vert as usize].next_on_contour_quality =
                    LinkQuality::Invalid;
            }
        }
    }
}

fn find_next_unconsumed_start(
    segs: &[SegmentedIntersectionLine],
    consistent_pattern: bool,
) -> Option<(usize, usize)> {
    for (i_vline2, vline) in segs.iter().enumerate() {
        if vline.intersections.is_empty() {
            continue;
        }
        let forward_pass = !consistent_pattern || (i_vline2 % 2 == 0);
        for i in 0..vline.intersections.len() {
            let intrsctn_idx = if forward_pass {
                i
            } else {
                vline.intersections.len() - i - 1
            };
            let intrsctn = &vline.intersections[intrsctn_idx];
            if intrsctn.is_outer() {
                let consumed = if intrsctn.is_low() {
                    intrsctn.consumed_vertical_up
                } else {
                    vline.intersections[intrsctn_idx - 1].consumed_vertical_up
                };
                if !consumed {
                    return Some((i_vline2, intrsctn_idx));
                }
            }
        }
    }
    None
}

fn finish_polyline(
    vline: &SegmentedIntersectionLine,
    i_intersection: usize,
    polylines_out: &mut Polylines,
) {
    let point_last = Point::new(vline.pos, vline.intersections[i_intersection].pos());
    let polyline_current = polylines_out.last_mut().unwrap();
    polyline_current.points.push(point_last);
    remove_duplicate_points(&mut polyline_current.points);
    if polyline_current.points.len() <= 1
        || (polyline_current.points.len() == 2
            && (polyline_current.points[0].x - polyline_current.points[1].x).abs()
                < SCALED_EPSILON
            && (polyline_current.points[0].y - polyline_current.points[1].y).abs()
                < SCALED_EPSILON)
    {
        polylines_out.pop();
    }
}

fn traverse_graph_generate_polylines(
    poly_with_offset: &ExPolygonWithOffset,
    segs: &mut [SegmentedIntersectionLine],
    consistent_pattern: bool,
    polylines_out: &mut Polylines,
) {
    for vline in segs.iter_mut() {
        for i_intersection in 0..vline.intersections.len().saturating_sub(1) {
            if vline.intersections[i_intersection].ty == IntersectionType::OuterLow
                && vline.intersections[i_intersection + 1].ty == IntersectionType::OuterHigh
            {
                vline.intersections[i_intersection].consumed_vertical_up = true;
            }
        }
    }

    let mut i_vline = 0_usize;
    let mut i_intersection: Option<usize> = None;

    loop {
        let mut cur_idx = if let Some(idx) = i_intersection {
            idx
        } else {
            let Some((next_v, next_i)) = find_next_unconsumed_start(segs, consistent_pattern) else {
                break;
            };
            i_vline = next_v;
            let pt = Point::new(
                segs[i_vline].pos,
                segs[i_vline].intersections[next_i].pos(),
            );
            polylines_out.push(Polyline::new(vec![pt]));
            next_i
        };

        let going_up = segs[i_vline].intersections[cur_idx].is_low();
        let mut try_connect = false;

        if going_up {
            if segs[i_vline].intersections[cur_idx].is_inner() {
                cur_idx -= 1;
            }
            loop {
                segs[i_vline].intersections[cur_idx].consumed_vertical_up = true;
                cur_idx += 1;
                if segs[i_vline].intersections[cur_idx].ty == IntersectionType::OuterHigh {
                    break;
                }
            }
            if segs[i_vline].intersections[cur_idx - 1].is_inner() {
                cur_idx -= 1;
                try_connect = true;
            }
        } else {
            if segs[i_vline].intersections[cur_idx].is_inner() {
                segs[i_vline].intersections[cur_idx].consumed_vertical_up = true;
            }
            loop {
                cur_idx -= 1;
                segs[i_vline].intersections[cur_idx].consumed_vertical_up = true;
                if segs[i_vline].intersections[cur_idx].ty == IntersectionType::OuterLow {
                    break;
                }
            }
            if segs[i_vline].intersections[cur_idx + 1].is_inner() {
                cur_idx += 1;
                try_connect = true;
            }
        }

        if try_connect {
            let i_prev = segs[i_vline].intersections[cur_idx].left_horizontal();
            let i_next = segs[i_vline].intersections[cur_idx].right_horizontal();

            let prev_valid = intersection_on_prev_vertical_line_valid(segs, i_vline, cur_idx)
                && !consistent_pattern;
            let next_valid = intersection_on_next_vertical_line_valid(segs, i_vline, cur_idx);
            let horiz_valid = prev_valid || next_valid;

            if i_prev != -1 {
                segs[i_vline - 1].intersections[i_prev as usize].consumed_perimeter_right = true;
            }
            if i_next != -1 {
                segs[i_vline].intersections[cur_idx].consumed_perimeter_right = true;
            }

            if horiz_valid {
                let take_next = if prev_valid && next_valid {
                    let dist_prev = measure_perimeter_horizontal_segment_length(
                        poly_with_offset,
                        segs,
                        i_vline - 1,
                        i_prev as usize,
                        cur_idx,
                    );
                    let dist_next = measure_perimeter_horizontal_segment_length(
                        poly_with_offset,
                        segs,
                        i_vline,
                        cur_idx,
                        i_next as usize,
                    );
                    dist_next < dist_prev
                } else {
                    next_valid
                };
                let target_idx = if take_next {
                    i_next as usize
                } else {
                    i_prev as usize
                };
                let contour_idx = segs[i_vline].intersections[cur_idx].contour_idx;
                let pos_x = segs[i_vline].pos;
                let pos_y = segs[i_vline].intersections[cur_idx].pos();
                let polyline_current = polylines_out.last_mut().unwrap();
                polyline_current.points.push(Point::new(pos_x, pos_y));
                emit_perimeter_prev_next_segment(
                    poly_with_offset,
                    segs,
                    i_vline,
                    contour_idx,
                    cur_idx,
                    target_idx,
                    polyline_current,
                    take_next,
                );
                if take_next {
                    i_vline += 1;
                } else {
                    i_vline -= 1;
                }
                i_intersection = Some(target_idx);
                continue;
            }

            let i_vertical = segs[i_vline].intersections[cur_idx].vertical_outside();
            let vertical_link_quality = if i_vertical == -1 {
                LinkQuality::Invalid
            } else {
                let check_idx = if going_up {
                    i_vertical as usize
                } else {
                    i_vertical as usize - 1
                };
                if segs[i_vline].intersections[check_idx].consumed_vertical_up {
                    LinkQuality::Invalid
                } else {
                    segs[i_vline].intersections[cur_idx].vertical_outside_quality()
                }
            };

            if vertical_link_quality != LinkQuality::Invalid {
                let vert_idx = i_vertical as usize;
                let contour_idx = segs[i_vline].intersections[cur_idx].contour_idx;
                let pos_x = segs[i_vline].pos;
                let pos_y = segs[i_vline].intersections[cur_idx].pos();
                let forward = if going_up {
                    segs[i_vline].intersections[cur_idx].has_left_vertical_up()
                } else {
                    segs[i_vline].intersections[cur_idx].has_right_vertical_down()
                };
                if vertical_link_quality == LinkQuality::Valid {
                    let polyline_current = polylines_out.last_mut().unwrap();
                    polyline_current.points.push(Point::new(pos_x, pos_y));
                    emit_perimeter_segment_on_vertical_line(
                        poly_with_offset,
                        segs,
                        i_vline,
                        contour_idx,
                        cur_idx,
                        vert_idx,
                        polyline_current,
                        forward,
                    );
                } else {
                    polylines_out.last_mut().unwrap().points.push(Point::new(pos_x, pos_y));
                    let next_pt = Point::new(pos_x, segs[i_vline].intersections[vert_idx].pos());
                    polylines_out.push(Polyline::new(vec![next_pt]));
                }
                if going_up {
                    for i in cur_idx..vert_idx {
                        segs[i_vline].intersections[i].consumed_vertical_up = true;
                    }
                    segs[i_vline].intersections[cur_idx].consumed_perimeter_right = true;
                    segs[i_vline].intersections[cur_idx + 1].consumed_perimeter_right = true;
                } else {
                    for i in vert_idx..cur_idx {
                        segs[i_vline].intersections[i].consumed_vertical_up = true;
                    }
                    segs[i_vline].intersections[cur_idx].consumed_perimeter_right = true;
                    segs[i_vline].intersections[cur_idx - 1].consumed_perimeter_right = true;
                }
                i_intersection = Some(vert_idx);
                continue;
            }

            if going_up {
                cur_idx += 1;
            } else {
                cur_idx -= 1;
            }
        }

        finish_polyline(&segs[i_vline], cur_idx, polylines_out);
        i_intersection = None;
    }
}

/// Rectilinear infill generator (`FillRectilinear` / `FillAlignedRectilinear`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FillRectilinear {
    pub base: FillBase,
    /// `true` for `FillAlignedRectilinear` (constant angle across layers).
    pub aligned: bool,
    /// `true` for `FillZigZag` (`has_consistent_pattern`).
    pub consistent_pattern: bool,
}

impl Default for FillRectilinear {
    fn default() -> Self {
        Self::new(FillBase::default())
    }
}

impl FillRectilinear {
    /// Creates a standard alternating `FillRectilinear`.
    #[must_use]
    pub const fn new(base: FillBase) -> Self {
        Self {
            base,
            aligned: false,
            consistent_pattern: false,
        }
    }

    /// Creates a `FillAlignedRectilinear` (constant layer angle `0`).
    #[must_use]
    pub const fn aligned(base: FillBase) -> Self {
        Self {
            base,
            aligned: true,
            consistent_pattern: false,
        }
    }

    fn extended_object_bounding_box(&self) -> BoundingBox {
        let mut out = self.base.bounding_box;
        out.extend(Point::new(out.min.y, out.min.x));
        out.extend(Point::new(out.max.y, out.max.x));
        let factor = std::f64::consts::SQRT_2;
        let center = super::bbox_center(&out);
        let half = Point::new(
            (Coordf::from(out.size().x) * 0.5 * factor) as Coord,
            (Coordf::from(out.size().y) * 0.5 * factor) as Coord,
        );
        let mut scaled = BoundingBox::new();
        scaled.extend(center - half);
        scaled.extend(center + half);
        scaled
    }

    /// Generates rectilinear fill polylines (`FillRectilinear::fill_surface`).
    #[must_use]
    pub fn fill_surface(&mut self, surface: &Surface, params: &FillParams) -> Polylines {
        let mut polylines_out = Polylines::new();
        self.fill_surface_by_lines(surface, params, 0.0, 0.0, &mut polylines_out);
        polylines_out
    }

    /// `FillRectilinear::fill_surface_by_lines` (`FillRectilinear.cpp:2763-2915`).
    pub fn fill_surface_by_lines(
        &mut self,
        surface: &Surface,
        params: &FillParams,
        angle_base: f32,
        pattern_shift: f32,
        polylines_out: &mut Polylines,
    ) -> bool {
        let n_polylines_out_initial = polylines_out.len();

        let layer_angle_fn: fn(usize) -> f32 = if self.aligned {
            |_| 0.0_f32
        } else {
            FillBase::default_layer_angle
        };
        let mut rotate_vector = self.base.infill_direction(surface, layer_angle_fn);
        rotate_vector.0 += angle_base;

        let mut line_spacing =
            (scale_(self.base.spacing) / Coordf::from(params.density)) as Coord;

        let aoffset1 =
            (scale_(self.base.overlap - (0.5 - Coordf::from(INFILL_OVERLAP_OVER_SPACING)) * self.base.spacing)
                as f32) as Coord;
        let aoffset2 =
            (scale_(self.base.overlap - Coordf::from(0.5_f32) * self.base.spacing) as f32) as Coord;

        let poly_with_offset = ExPolygonWithOffset::new(
            &surface.expolygon,
            -rotate_vector.0,
            aoffset1,
            aoffset2,
        );
        if poly_with_offset.n_contours_inner == 0 {
            return true;
        }

        let bounding_box_src = poly_with_offset.bounding_box_src();
        let mut bounding_box = if self.consistent_pattern {
            self.extended_object_bounding_box()
        } else {
            bounding_box_src
        };

        if params.full_infill() && !params.dont_adjust {
            line_spacing =
                FillBase::adjust_solid_spacing(bounding_box_src.size().x, line_spacing);
            self.base.spacing = unscale(line_spacing);
        } else {
            let mut refpt = rotate_vector.1;
            refpt.rotate(-Coordf::from(rotate_vector.0), Point::ORIGIN);
            let pattern_shift_scaled =
                (scale_(Coordf::from(pattern_shift)) as Coord) % line_spacing;
            refpt.x -= if pattern_shift_scaled >= 0 {
                pattern_shift_scaled
            } else {
                line_spacing + pattern_shift_scaled
            };
            let aligned = align_to_grid_point(
                bounding_box.min,
                Point::new(line_spacing, line_spacing),
                refpt,
            );
            bounding_box.extend(aligned);
        }

        let n_vlines = ((bounding_box.max.x - bounding_box.min.x + line_spacing - 1)
            / line_spacing) as usize;
        let mut x0 = bounding_box.min.x;
        if params.full_infill() {
            x0 += (line_spacing + SCALED_EPSILON) / 2;
        }

        let Some(mut segs) =
            slice_region_by_vertical_lines(&poly_with_offset, n_vlines, x0, line_spacing)
        else {
            return false;
        };
        connect_segment_intersections_by_contours(
            &poly_with_offset,
            &mut segs,
            params,
            self.base.link_max_length,
        );

        traverse_graph_generate_polylines(
            &poly_with_offset,
            &mut segs,
            self.consistent_pattern,
            polylines_out,
        );

        for polyline in &mut polylines_out[n_polylines_out_initial..] {
            rotate_points_multipoint(&mut polyline.points, Coordf::from(rotate_vector.0));
            remove_duplicate_points(&mut polyline.points);
        }

        true
    }
}
