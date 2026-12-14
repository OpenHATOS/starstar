//! `PrusaSlicer` `ClipperUtils` wrappers over bundled Clipper 6.4.2.
//!
//! Translated from `src/libslic3r/ClipperUtils.{hpp,cpp}` of `PrusaSlicer`
//! `version_2.9.7`.
//!
//! Upstream `ClipperUtils` notices:
//! Copyright (c) Prusa Research 2016 - 2023 Tomáš Mészáros, Vojtěch Bubník,
//!   Pavel Mikuš, Lukáš Matěna, Lukáš Hejl, Filip Sykala
//! Copyright (c) Slic3r 2013 - 2015 Alessandro Ranellucci
//! Copyright (c) 2015 Maksim Derbasov
//! Released under the terms of the `AGPLv3` or higher.

use crate::clipper::{
    ClipType, Clipper, ClipperOffset, EndType, IntPoint, JoinType, Path, Paths, PolyFillType,
    PolyNode, PolyTree, PolyType, orientation, poly_tree_to_paths,
};
use crate::{ExPolygon, ExPolygons, Point, Polygon, Polygons, Polyline, Polylines};

pub const CLIPPER_SAFETY_OFFSET: f32 = 10.0;
pub const DEFAULT_JOIN_TYPE: JoinType = JoinType::Miter;
pub const DEFAULT_END_TYPE: EndType = EndType::OpenButt;
pub const DEFAULT_MITER_LIMIT: f64 = 3.0;
pub const DEFAULT_LINE_JOIN_TYPE: JoinType = JoinType::Square;
pub const DEFAULT_LINE_MITER_LIMIT: f64 = 0.0;
pub const CLIPPER_OFFSET_SHORTEST_EDGE_FACTOR: f64 = 0.005;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ApplySafetyOffset {
    #[default]
    No,
    Yes,
}

#[must_use]
pub fn to_clipper_path(points: &[Point]) -> Path {
    points.iter().copied().map(IntPoint::from).collect()
}

#[must_use]
pub fn to_clipper_paths(polygons: &[Polygon]) -> Paths {
    polygons
        .iter()
        .map(|p| to_clipper_path(&p.points))
        .collect()
}

#[must_use]
pub fn expolygons_to_clipper_paths(expolygons: &[ExPolygon]) -> Paths {
    let mut out = Vec::new();
    for ex in expolygons {
        out.push(to_clipper_path(&ex.contour.points));
        for hole in &ex.holes {
            out.push(to_clipper_path(&hole.points));
        }
    }
    out
}

#[must_use]
pub fn to_polygon(path: Path) -> Polygon {
    Polygon::new(path.into_iter().map(Point::from).collect())
}

#[must_use]
pub fn to_polygons(paths: Paths) -> Polygons {
    paths.into_iter().map(to_polygon).collect()
}

fn poly_tree_to_expolygons_recursive(node: PolyNode, expolygons: &mut ExPolygons) {
    let mut holes = Vec::with_capacity(node.childs.len());
    let mut nested = Vec::new();
    for child in node.childs {
        holes.push(to_polygon(child.contour));
        for grandchild in child.childs {
            nested.push(grandchild);
        }
    }
    expolygons.push(ExPolygon {
        contour: to_polygon(node.contour),
        holes,
    });
    for grandchild in nested {
        poly_tree_to_expolygons_recursive(grandchild, expolygons);
    }
}

/// `PolyTreeToExPolygons` of `ClipperUtils.cpp:211-247`.
#[must_use]
pub fn poly_tree_to_expolygons(polytree: PolyTree) -> ExPolygons {
    let mut retval = Vec::new();
    for child in polytree.childs {
        poly_tree_to_expolygons_recursive(child, &mut retval);
    }
    retval
}

/// `PolyTreeToPolygons`.
#[must_use]
pub fn poly_tree_to_polygons(polytree: &PolyTree) -> Polygons {
    to_polygons(poly_tree_to_paths(polytree))
}

fn add_poly_node_to_polylines(node: PolyNode, out: &mut Polylines) {
    if !node.contour.is_empty() {
        out.push(Polyline::new(
            node.contour.into_iter().map(Point::from).collect(),
        ));
    }
    for child in node.childs {
        add_poly_node_to_polylines(child, out);
    }
}

/// `PolyTreeToPolylines` of `ClipperUtils.cpp:249-265`.
#[must_use]
pub fn poly_tree_to_polylines(polytree: PolyTree) -> Polylines {
    let mut out = Vec::with_capacity(polytree.total());
    for child in polytree.childs {
        add_poly_node_to_polylines(child, &mut out);
    }
    out
}

/// `raw_offset` of `ClipperUtils.cpp:309-338`.
#[must_use]
pub fn raw_offset(
    paths: &[Path],
    offset: f32,
    join_type: JoinType,
    miter_limit: f64,
    end_type: EndType,
) -> Paths {
    let mut co = ClipperOffset::default();
    if join_type == JoinType::Round {
        co.arc_tolerance = miter_limit;
    } else {
        co.miter_limit = miter_limit;
    }
    co.shortest_edge_length = (f64::from(offset) * CLIPPER_OFFSET_SHORTEST_EDGE_FACTOR).abs();

    let mut out = Vec::with_capacity(paths.len());
    let mut out_this = Paths::new();
    for path in paths {
        co.clear();
        co.add_path(path, join_type, end_type);
        let ccw = if end_type == EndType::ClosedPolygon {
            orientation(path)
        } else {
            true
        };
        let delta = if ccw {
            f64::from(offset)
        } else {
            -f64::from(offset)
        };
        co.execute(&mut out_this, delta);
        if !ccw {
            for p in &mut out_this {
                p.reverse();
            }
        }
        out.append(&mut out_this);
    }
    out
}

/// `safety_offset` of `ClipperUtils.cpp:342-345`.
#[must_use]
pub fn safety_offset(paths: &[Path]) -> Paths {
    raw_offset(
        paths,
        CLIPPER_SAFETY_OFFSET,
        DEFAULT_JOIN_TYPE,
        DEFAULT_MITER_LIMIT,
        EndType::ClosedPolygon,
    )
}

fn clipper_do_paths(
    clip_type: ClipType,
    subject: &[Path],
    clip: &[Path],
    fill_type: PolyFillType,
    do_safety_offset: ApplySafetyOffset,
) -> Paths {
    let mut clipper = Clipper::new(0);
    clipper.add_paths(subject, PolyType::Subject, true);
    if do_safety_offset == ApplySafetyOffset::Yes {
        let safe = safety_offset(clip);
        clipper.add_paths(&safe, PolyType::Clip, true);
    } else {
        clipper.add_paths(clip, PolyType::Clip, true);
    }
    let mut retval = Paths::new();
    clipper.execute_paths(clip_type, &mut retval, fill_type, fill_type);
    retval
}

fn clipper_do_tree(
    clip_type: ClipType,
    subject: &[Path],
    clip: &[Path],
    fill_type: PolyFillType,
    do_safety_offset: ApplySafetyOffset,
) -> PolyTree {
    let output = clipper_do_paths(clip_type, subject, clip, fill_type, do_safety_offset);
    if output.is_empty() {
        PolyTree::default()
    } else {
        clipper_union_tree(&output, fill_type)
    }
}

fn clipper_union_paths(subject: &[Path], fill_type: PolyFillType) -> Paths {
    let mut clipper = Clipper::new(0);
    clipper.add_paths(subject, PolyType::Subject, true);
    let mut retval = Paths::new();
    clipper.execute_paths(ClipType::Union, &mut retval, fill_type, fill_type);
    retval
}

fn clipper_union_tree(subject: &[Path], fill_type: PolyFillType) -> PolyTree {
    let mut clipper = Clipper::new(0);
    clipper.add_paths(subject, PolyType::Subject, true);
    let mut retval = PolyTree::default();
    clipper.execute_tree(ClipType::Union, &mut retval, fill_type, fill_type);
    retval
}

fn expand_paths_paths(paths: &[Path], offset: f32, join_type: JoinType, miter_limit: f64) -> Paths {
    clipper_union_paths(
        &raw_offset(
            paths,
            offset,
            join_type,
            miter_limit,
            EndType::ClosedPolygon,
        ),
        PolyFillType::NonZero,
    )
}

fn expand_paths_tree(
    paths: &[Path],
    offset: f32,
    join_type: JoinType,
    miter_limit: f64,
) -> PolyTree {
    clipper_union_tree(
        &raw_offset(
            paths,
            offset,
            join_type,
            miter_limit,
            EndType::ClosedPolygon,
        ),
        PolyFillType::NonZero,
    )
}

fn shrink_paths_paths(paths: &[Path], offset: f32, join_type: JoinType, miter_limit: f64) -> Paths {
    let raw = raw_offset(
        paths,
        -offset,
        join_type,
        miter_limit,
        EndType::ClosedPolygon,
    );
    if raw.is_empty() {
        return Paths::new();
    }
    let mut clipper = Clipper::new(0);
    clipper.add_paths(&raw, PolyType::Subject, true);
    let r = clipper.get_bounds();
    let outer = vec![
        IntPoint::new(r.left - 10, r.bottom + 10),
        IntPoint::new(r.right + 10, r.bottom + 10),
        IntPoint::new(r.right + 10, r.top - 10),
        IntPoint::new(r.left - 10, r.top - 10),
    ];
    clipper.add_path(&outer, PolyType::Subject, true);
    clipper.set_reverse_solution(true);
    let mut out = Paths::new();
    clipper.execute_paths(
        ClipType::Union,
        &mut out,
        PolyFillType::Negative,
        PolyFillType::Negative,
    );
    if !out.is_empty() {
        out.remove(0);
    }
    out
}

fn shrink_paths_tree(
    paths: &[Path],
    offset: f32,
    join_type: JoinType,
    miter_limit: f64,
) -> PolyTree {
    let raw = raw_offset(
        paths,
        -offset,
        join_type,
        miter_limit,
        EndType::ClosedPolygon,
    );
    if raw.is_empty() {
        return PolyTree::default();
    }
    let mut clipper = Clipper::new(0);
    clipper.add_paths(&raw, PolyType::Subject, true);
    let r = clipper.get_bounds();
    let outer = vec![
        IntPoint::new(r.left - 10, r.bottom + 10),
        IntPoint::new(r.right + 10, r.bottom + 10),
        IntPoint::new(r.right + 10, r.top - 10),
        IntPoint::new(r.left - 10, r.top - 10),
    ];
    clipper.add_path(&outer, PolyType::Subject, true);
    clipper.set_reverse_solution(true);
    let mut out = PolyTree::default();
    clipper.execute_tree(
        ClipType::Union,
        &mut out,
        PolyFillType::Negative,
        PolyFillType::Negative,
    );
    out.remove_outermost_polygon();
    out
}

/// `offset(const Slic3r::Polygon&, float, JoinType, double)`.
#[must_use]
pub fn offset_polygon(
    polygon: &Polygon,
    delta: f32,
    join_type: JoinType,
    miter_limit: f64,
) -> Polygons {
    let paths = [to_clipper_path(&polygon.points)];
    to_polygons(raw_offset(
        &paths,
        delta,
        join_type,
        miter_limit,
        EndType::ClosedPolygon,
    ))
}

/// `offset(const Slic3r::Polygons&, float, JoinType, double)`.
#[must_use]
pub fn offset(polygons: &[Polygon], delta: f32, join_type: JoinType, miter_limit: f64) -> Polygons {
    let paths = to_clipper_paths(polygons);
    let out = if delta > 0.0 {
        expand_paths_paths(&paths, delta, join_type, miter_limit)
    } else {
        shrink_paths_paths(&paths, -delta, join_type, miter_limit)
    };
    to_polygons(out)
}

/// `offset_ex(const Slic3r::Polygons&, float, JoinType, double)`.
#[must_use]
pub fn offset_ex(
    polygons: &[Polygon],
    delta: f32,
    join_type: JoinType,
    miter_limit: f64,
) -> ExPolygons {
    let paths = to_clipper_paths(polygons);
    let tree = if delta > 0.0 {
        expand_paths_tree(&paths, delta, join_type, miter_limit)
    } else {
        shrink_paths_tree(&paths, -delta, join_type, miter_limit)
    };
    poly_tree_to_expolygons(tree)
}

/// `offset(const Slic3r::Polyline&, float, JoinType, double, EndType)`.
#[must_use]
pub fn offset_polyline(
    polyline: &Polyline,
    delta: f32,
    join_type: JoinType,
    miter_limit: f64,
    end_type: EndType,
) -> Polygons {
    let paths = [to_clipper_path(&polyline.points)];
    let raw = raw_offset(&paths, delta, join_type, miter_limit, end_type);
    to_polygons(clipper_union_paths(&raw, PolyFillType::NonZero))
}

/// `union_ex(const Slic3r::Polygons&, const Slic3r::Polygons&, PolyFillType)`.
#[must_use]
pub fn union_ex(subject: &[Polygon], clip: &[Polygon], fill_type: PolyFillType) -> ExPolygons {
    let subj_paths = to_clipper_paths(subject);
    let clip_paths = to_clipper_paths(clip);
    poly_tree_to_expolygons(clipper_do_tree(
        ClipType::Union,
        &subj_paths,
        &clip_paths,
        fill_type,
        ApplySafetyOffset::No,
    ))
}

/// `union(const Slic3r::Polygons&, const Slic3r::Polygons&, PolyFillType)`.
#[must_use]
pub fn union(subject: &[Polygon], clip: &[Polygon], fill_type: PolyFillType) -> Polygons {
    let subj_paths = to_clipper_paths(subject);
    let clip_paths = to_clipper_paths(clip);
    to_polygons(clipper_do_paths(
        ClipType::Union,
        &subj_paths,
        &clip_paths,
        fill_type,
        ApplySafetyOffset::No,
    ))
}

/// `intersection(const Slic3r::Polygons&, const Slic3r::Polygons&, ApplySafetyOffset)`.
#[must_use]
pub fn intersection(
    subject: &[Polygon],
    clip: &[Polygon],
    do_safety_offset: ApplySafetyOffset,
) -> Polygons {
    let subj_paths = to_clipper_paths(subject);
    let clip_paths = to_clipper_paths(clip);
    to_polygons(clipper_do_paths(
        ClipType::Intersection,
        &subj_paths,
        &clip_paths,
        PolyFillType::NonZero,
        do_safety_offset,
    ))
}

/// `intersection_ex(const Slic3r::Polygons&, const Slic3r::Polygons&, ApplySafetyOffset)`.
#[must_use]
pub fn intersection_ex(
    subject: &[Polygon],
    clip: &[Polygon],
    do_safety_offset: ApplySafetyOffset,
) -> ExPolygons {
    let subj_paths = to_clipper_paths(subject);
    let clip_paths = to_clipper_paths(clip);
    poly_tree_to_expolygons(clipper_do_tree(
        ClipType::Intersection,
        &subj_paths,
        &clip_paths,
        PolyFillType::NonZero,
        do_safety_offset,
    ))
}

/// `diff(const Slic3r::Polygons&, const Slic3r::Polygons&, ApplySafetyOffset)`.
#[must_use]
pub fn diff(
    subject: &[Polygon],
    clip: &[Polygon],
    do_safety_offset: ApplySafetyOffset,
) -> Polygons {
    let subj_paths = to_clipper_paths(subject);
    let clip_paths = to_clipper_paths(clip);
    to_polygons(clipper_do_paths(
        ClipType::Difference,
        &subj_paths,
        &clip_paths,
        PolyFillType::NonZero,
        do_safety_offset,
    ))
}

/// `diff_ex(const Slic3r::Polygons&, const Slic3r::Polygons&, ApplySafetyOffset)`.
#[must_use]
pub fn diff_ex(
    subject: &[Polygon],
    clip: &[Polygon],
    do_safety_offset: ApplySafetyOffset,
) -> ExPolygons {
    let subj_paths = to_clipper_paths(subject);
    let clip_paths = to_clipper_paths(clip);
    poly_tree_to_expolygons(clipper_do_tree(
        ClipType::Difference,
        &subj_paths,
        &clip_paths,
        PolyFillType::NonZero,
        do_safety_offset,
    ))
}

/// `xor(const Slic3r::Polygons&, const Slic3r::Polygons&, ApplySafetyOffset)`.
#[must_use]
pub fn xor(subject: &[Polygon], clip: &[Polygon], do_safety_offset: ApplySafetyOffset) -> Polygons {
    let subj_paths = to_clipper_paths(subject);
    let clip_paths = to_clipper_paths(clip);
    to_polygons(clipper_do_paths(
        ClipType::Xor,
        &subj_paths,
        &clip_paths,
        PolyFillType::NonZero,
        do_safety_offset,
    ))
}

/// `xor_ex(const Slic3r::Polygons&, const Slic3r::Polygons&, ApplySafetyOffset)`.
#[must_use]
pub fn xor_ex(
    subject: &[Polygon],
    clip: &[Polygon],
    do_safety_offset: ApplySafetyOffset,
) -> ExPolygons {
    let subj_paths = to_clipper_paths(subject);
    let clip_paths = to_clipper_paths(clip);
    poly_tree_to_expolygons(clipper_do_tree(
        ClipType::Xor,
        &subj_paths,
        &clip_paths,
        PolyFillType::NonZero,
        do_safety_offset,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clipper::{
        ClipType, Clipper, EndType, IntPoint, JoinType, PolyFillType, PolyTree, PolyType,
        clean_polygon, poly_tree_to_paths, simplify_polygons,
    };

    fn square(x0: f64, y0: f64, x1: f64, y1: f64) -> Polygon {
        Polygon::new(vec![
            Point::new_scale(x0, y0),
            Point::new_scale(x1, y0),
            Point::new_scale(x1, y1),
            Point::new_scale(x0, y1),
        ])
    }

    #[test]
    fn boolean_union_creates_hole_in_expolygon() {
        // Frame made of two overlapping L-shapes or subtract inner square from outer.
        let outer = vec![square(0.0, 0.0, 10.0, 10.0)];
        let inner = vec![square(2.0, 2.0, 8.0, 8.0)];
        let ex = diff_ex(&outer, &inner, ApplySafetyOffset::No);
        assert_eq!(ex.len(), 1);
        assert_eq!(ex[0].holes.len(), 1);
        assert!(ex[0].is_valid());
        assert!((ex[0].area() - 64.0e12).abs() < 1e-3);
    }

    #[test]
    fn open_polyline_clipping_works() {
        let mut c = Clipper::new(0);
        let line = vec![
            IntPoint::new(0, 5_000_000),
            IntPoint::new(10_000_000, 5_000_000),
        ];
        let clip_rect = vec![
            IntPoint::new(2_000_000, 0),
            IntPoint::new(8_000_000, 0),
            IntPoint::new(8_000_000, 10_000_000),
            IntPoint::new(2_000_000, 10_000_000),
        ];
        assert!(c.add_path(&line, PolyType::Subject, false));
        assert!(c.add_path(&clip_rect, PolyType::Clip, true));
        let mut tree = PolyTree::default();
        assert!(c.execute_tree(
            ClipType::Intersection,
            &mut tree,
            PolyFillType::NonZero,
            PolyFillType::NonZero
        ));
        let paths = poly_tree_to_paths(&tree);
        assert_eq!(paths.len(), 1);
        assert_eq!(paths[0].len(), 2);
        let mut xs = [paths[0][0].x, paths[0][1].x];
        xs.sort_unstable();
        assert_eq!(xs, [2_000_000, 8_000_000]);
    }

    #[test]
    fn z_fill_callback_sets_intersection_z() {
        let mut c = Clipper::new(0);
        c.z_fill_function(Box::new(|e1_bot, _e1_top, _e2_bot, _e2_top, pt| {
            pt.z = e1_bot.z + 77;
        }));
        let subj = vec![
            IntPoint::new_xyz(0, 0, 100),
            IntPoint::new_xyz(10, 0, 100),
            IntPoint::new_xyz(10, 10, 100),
            IntPoint::new_xyz(0, 10, 100),
        ];
        let clip = vec![
            IntPoint::new_xyz(5, 5, 200),
            IntPoint::new_xyz(15, 5, 200),
            IntPoint::new_xyz(15, 15, 200),
            IntPoint::new_xyz(5, 15, 200),
        ];
        c.add_path(&subj, PolyType::Subject, true);
        c.add_path(&clip, PolyType::Clip, true);
        let mut out = Vec::new();
        assert!(c.execute_paths(
            ClipType::Intersection,
            &mut out,
            PolyFillType::NonZero,
            PolyFillType::NonZero
        ));
        assert_eq!(out.len(), 1);
        // Intersection vertices (5,10) and (10,5) were created by ZFillCallback.
        assert!(out[0].iter().any(|p| p.z == 177));
    }

    #[test]
    fn simplify_and_clean_polygon_work() {
        let bowtie = vec![
            IntPoint::new(0, 0),
            IntPoint::new(10, 10),
            IntPoint::new(10, 0),
            IntPoint::new(0, 10),
        ];
        let simplified = simplify_polygons(&[bowtie], PolyFillType::NonZero, true);
        assert_eq!(simplified.len(), 2);

        let noisy = vec![
            IntPoint::new(0, 0),
            IntPoint::new(100, 0),
            IntPoint::new(100, 1),
            IntPoint::new(100, 100),
            IntPoint::new(0, 100),
        ];
        let cleaned = clean_polygon(&noisy, 1.415);
        assert_eq!(cleaned.len(), 4);
    }

    #[test]
    fn offset_polyline_creates_closed_capsule() {
        let line = Polyline::new(vec![Point::new(0, 0), Point::new(10_000_000, 0)]);
        let polys = offset_polyline(&line, 1_000_000.0, JoinType::Square, 2.0, EndType::OpenButt);
        assert_eq!(polys.len(), 1);
        assert!((polys[0].area() - 20.0e12).abs() < 1e-3);
    }
}
