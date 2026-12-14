//! Bundled Clipper 6.4.2 (with `CLIPPERLIB_INT32`, `use_lines`, and Z-callback).
//!
//! Translated from `src/clipper/clipper.{hpp,cpp}` of `PrusaSlicer` `version_2.9.7`.

#![allow(
    clippy::collapsible_if,
    clippy::comparison_chain,
    clippy::if_not_else,
    clippy::if_same_then_else,
    clippy::items_after_statements,
    clippy::many_single_char_names,
    clippy::similar_names,
    clippy::struct_excessive_bools,
    clippy::too_many_lines
)]

mod engine;
mod offset;
mod types;

pub use engine::Clipper;
pub use offset::ClipperOffset;

use crate::{Coord, Point};

/// `ClipType` of `clipper.hpp`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClipType {
    Intersection,
    Union,
    Difference,
    Xor,
}

/// `PolyType` of `clipper.hpp`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PolyType {
    Subject,
    Clip,
}

/// `PolyFillType` of `clipper.hpp`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PolyFillType {
    EvenOdd,
    NonZero,
    Positive,
    Negative,
}

/// `JoinType` of `clipper.hpp`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JoinType {
    Square,
    Round,
    Miter,
}

/// `EndType` of `clipper.hpp`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EndType {
    ClosedPolygon,
    ClosedLine,
    OpenButt,
    OpenSquare,
    OpenRound,
}

/// `InitOptions` bitflags of `clipper.hpp`.
pub mod init_options {
    pub const REVERSE_SOLUTION: u32 = 1;
    pub const STRICTLY_SIMPLE: u32 = 2;
    pub const PRESERVE_COLLINEAR: u32 = 4;
}

/// `IntPoint` of `clipper.hpp` (32-bit `x`, `y`, plus `z` for `CLIPPERLIB_USE_XYZ`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct IntPoint {
    pub x: Coord,
    pub y: Coord,
    pub z: Coord,
}

impl IntPoint {
    /// Construct a 2D point with `z = 0`.
    #[inline]
    #[must_use]
    pub const fn new(x: Coord, y: Coord) -> Self {
        Self { x, y, z: 0 }
    }

    /// Construct a 3D point with explicit `z`.
    #[inline]
    #[must_use]
    pub const fn new_xyz(x: Coord, y: Coord, z: Coord) -> Self {
        Self { x, y, z }
    }

    /// Compare only `x` and `y`, matching `clipper.cpp:109-110`.
    #[inline]
    #[must_use]
    pub const fn eq_xy(self, other: Self) -> bool {
        self.x == other.x && self.y == other.y
    }
}

impl From<Point> for IntPoint {
    #[inline]
    fn from(p: Point) -> Self {
        Self::new(p.x, p.y)
    }
}

impl From<IntPoint> for Point {
    #[inline]
    fn from(p: IntPoint) -> Self {
        Self::new(p.x, p.y)
    }
}

/// `Path` of `clipper.hpp`.
pub type Path = Vec<IntPoint>;
/// `Paths` of `clipper.hpp`.
pub type Paths = Vec<Path>;

/// `ZFillCallback` of `clipper.hpp`.
pub type ZFillCallback = Box<dyn FnMut(IntPoint, IntPoint, IntPoint, IntPoint, &mut IntPoint)>;

/// `IntRect` of `clipper.hpp`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct IntRect {
    pub left: Coord,
    pub top: Coord,
    pub right: Coord,
    pub bottom: Coord,
}

/// `PolyNode` of `clipper.hpp`.
#[derive(Debug, Clone)]
pub struct PolyNode {
    pub contour: Path,
    pub childs: Vec<PolyNode>,
    is_open: bool,
    is_hole: bool,
    pub(crate) join_type: JoinType,
    pub(crate) end_type: EndType,
}

impl Default for PolyNode {
    fn default() -> Self {
        Self {
            contour: Vec::new(),
            childs: Vec::new(),
            is_open: false,
            is_hole: false,
            join_type: JoinType::Square,
            end_type: EndType::ClosedPolygon,
        }
    }
}

impl PolyNode {
    /// `PolyNode::IsHole()`.
    #[inline]
    #[must_use]
    pub const fn is_hole(&self) -> bool {
        self.is_hole
    }

    /// `PolyNode::IsOpen()`.
    #[inline]
    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.is_open
    }

    /// `PolyNode::ChildCount()`.
    #[inline]
    #[must_use]
    pub fn child_count(&self) -> usize {
        self.childs.len()
    }

    fn set_hole_depths(&mut self, is_hole: bool) {
        self.is_hole = is_hole;
        for child in &mut self.childs {
            child.set_hole_depths(!is_hole);
        }
    }

    fn count_nodes(&self) -> usize {
        1 + self.childs.iter().map(Self::count_nodes).sum::<usize>()
    }
}

/// `PolyTree` of `clipper.hpp`.
#[derive(Debug, Clone, Default)]
pub struct PolyTree {
    pub childs: Vec<PolyNode>,
}

impl PolyTree {
    /// `PolyTree::Clear()`.
    pub fn clear(&mut self) {
        self.childs.clear();
    }

    /// `PolyTree::Total()`.
    #[must_use]
    pub fn total(&self) -> usize {
        self.childs.iter().map(PolyNode::count_nodes).sum()
    }

    /// `PolyTree::RemoveOutermostPolygon()`.
    pub fn remove_outermost_polygon(&mut self) {
        if self.childs.len() == 1 && !self.childs[0].childs.is_empty() {
            let mut outer = self.childs.remove(0);
            self.childs.append(&mut outer.childs);
            for child in &mut self.childs {
                child.set_hole_depths(false);
            }
        } else {
            self.clear();
        }
    }
}

/// `ClipperLib::Area`.
#[must_use]
pub fn area(poly: &[IntPoint]) -> f64 {
    let size = poly.len();
    if size < 3 {
        return 0.0;
    }
    let mut a = 0.0;
    let mut j = size - 1;
    for (i, pt) in poly.iter().enumerate() {
        a += (f64::from(poly[j].x) + f64::from(pt.x)) * (f64::from(poly[j].y) - f64::from(pt.y));
        j = i;
    }
    -a * 0.5
}

/// `ClipperLib::Orientation`.
#[inline]
#[must_use]
pub fn orientation(poly: &[IntPoint]) -> bool {
    area(poly) >= 0.0
}

/// `ClipperLib::ReversePath`.
#[inline]
pub fn reverse_path(p: &mut Path) {
    p.reverse();
}

/// `ClipperLib::ReversePaths`.
#[inline]
pub fn reverse_paths(p: &mut Paths) {
    for path in p {
        path.reverse();
    }
}

/// `ClipperLib::PointInPolygon`: returns `0` if outside, `1` if inside, `-1` if on boundary.
#[must_use]
pub fn point_in_polygon(pt: IntPoint, path: &[IntPoint]) -> i32 {
    let mut result = 0;
    let cnt = path.len();
    if cnt < 3 {
        return 0;
    }
    let mut ip = path[0];
    for i in 1..=cnt {
        let ip_next = if i == cnt { path[0] } else { path[i] };
        if ip_next.y == pt.y
            && (ip_next.x == pt.x || (ip.y == pt.y && ((ip_next.x > pt.x) == (ip.x < pt.x))))
        {
            return -1;
        }
        if (ip.y < pt.y) != (ip_next.y < pt.y) {
            if ip.x >= pt.x {
                if ip_next.x > pt.x {
                    result = 1 - result;
                } else {
                    let d = i64::from(ip.x - pt.x) * i64::from(ip_next.y - pt.y)
                        - i64::from(ip_next.x - pt.x) * i64::from(ip.y - pt.y);
                    if d == 0 {
                        return -1;
                    }
                    if (d > 0) == (ip_next.y > ip.y) {
                        result = 1 - result;
                    }
                }
            } else if ip_next.x > pt.x {
                let d = i64::from(ip.x - pt.x) * i64::from(ip_next.y - pt.y)
                    - i64::from(ip_next.x - pt.x) * i64::from(ip.y - pt.y);
                if d == 0 {
                    return -1;
                }
                if (d > 0) == (ip_next.y > ip.y) {
                    result = 1 - result;
                }
            }
        }
        ip = ip_next;
    }
    result
}

/// `ClipperLib::SimplifyPolygon`.
#[must_use]
pub fn simplify_polygon(
    in_poly: &[IntPoint],
    fill_type: PolyFillType,
    strictly_simple: bool,
) -> Paths {
    let mut c = Clipper::new(0);
    c.set_strictly_simple(strictly_simple);
    c.add_path(in_poly, PolyType::Subject, true);
    let mut out = Paths::new();
    c.execute_paths(ClipType::Union, &mut out, fill_type, fill_type);
    out
}

/// `ClipperLib::SimplifyPolygons`.
#[must_use]
pub fn simplify_polygons(
    in_polys: &[Path],
    fill_type: PolyFillType,
    strictly_simple: bool,
) -> Paths {
    let mut c = Clipper::new(0);
    c.set_strictly_simple(strictly_simple);
    c.add_paths(in_polys, PolyType::Subject, true);
    let mut out = Paths::new();
    c.execute_paths(ClipType::Union, &mut out, fill_type, fill_type);
    out
}

fn distance_from_line_sqrd(pt: IntPoint, ln1: IntPoint, ln2: IntPoint) -> f64 {
    let a = f64::from(ln1.y - ln2.y);
    let b = f64::from(ln2.x - ln1.x);
    let c = a * f64::from(ln1.x) + b * f64::from(ln1.y);
    let c = a * f64::from(pt.x) + b * f64::from(pt.y) - c;
    (c * c) / (a * a + b * b)
}

fn slopes_near_collinear(pt1: IntPoint, pt2: IntPoint, pt3: IntPoint, dist_sqrd: f64) -> bool {
    if (pt1.x - pt2.x).abs() > (pt1.y - pt2.y).abs() {
        if (pt1.x > pt2.x) == (pt1.x < pt3.x) {
            distance_from_line_sqrd(pt1, pt2, pt3) < dist_sqrd
        } else if (pt2.x > pt1.x) == (pt2.x < pt3.x) {
            distance_from_line_sqrd(pt2, pt1, pt3) < dist_sqrd
        } else {
            distance_from_line_sqrd(pt3, pt1, pt2) < dist_sqrd
        }
    } else if (pt1.y > pt2.y) == (pt1.y < pt3.y) {
        distance_from_line_sqrd(pt1, pt2, pt3) < dist_sqrd
    } else if (pt2.y > pt1.y) == (pt2.y < pt3.y) {
        distance_from_line_sqrd(pt2, pt1, pt3) < dist_sqrd
    } else {
        distance_from_line_sqrd(pt3, pt1, pt2) < dist_sqrd
    }
}

fn points_are_close(pt1: IntPoint, pt2: IntPoint, dist_sqrd: f64) -> bool {
    let dx = f64::from(pt1.x - pt2.x);
    let dy = f64::from(pt1.y - pt2.y);
    (dx * dx) + (dy * dy) <= dist_sqrd
}

/// `ClipperLib::CleanPolygon`.
#[must_use]
pub fn clean_polygon(in_poly: &[IntPoint], distance: f64) -> Path {
    #[derive(Clone, Copy)]
    struct Node {
        pt: IntPoint,
        next: usize,
        prev: usize,
        done: bool,
    }

    let mut size = in_poly.len();
    if size == 0 {
        return Vec::new();
    }

    let mut nodes: Vec<Node> = in_poly
        .iter()
        .enumerate()
        .map(|(i, &pt)| Node {
            pt,
            next: (i + 1) % size,
            prev: if i == 0 { size - 1 } else { i - 1 },
            done: false,
        })
        .collect();

    let exclude = |nodes: &mut [Node], idx: usize| -> usize {
        let prev = nodes[idx].prev;
        let next = nodes[idx].next;
        nodes[prev].next = next;
        nodes[next].prev = prev;
        nodes[prev].done = false;
        prev
    };

    let dist_sqrd = distance * distance;
    let mut op = 0usize;
    while !nodes[op].done && nodes[op].next != nodes[op].prev {
        let prev_pt = nodes[nodes[op].prev].pt;
        let cur_pt = nodes[op].pt;
        let next_pt = nodes[nodes[op].next].pt;
        if points_are_close(cur_pt, prev_pt, dist_sqrd) {
            op = exclude(&mut nodes, op);
            size -= 1;
        } else if points_are_close(prev_pt, next_pt, dist_sqrd) {
            let next_idx = nodes[op].next;
            exclude(&mut nodes, next_idx);
            op = exclude(&mut nodes, op);
            size -= 2;
        } else if slopes_near_collinear(prev_pt, cur_pt, next_pt, dist_sqrd) {
            op = exclude(&mut nodes, op);
            size -= 1;
        } else {
            nodes[op].done = true;
            op = nodes[op].next;
        }
    }

    if size < 3 {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(size);
    for _ in 0..size {
        out.push(nodes[op].pt);
        op = nodes[op].next;
    }
    out
}

/// `ClipperLib::CleanPolygons`.
#[must_use]
pub fn clean_polygons(in_polys: &[Path], distance: f64) -> Paths {
    in_polys
        .iter()
        .map(|poly| clean_polygon(poly, distance))
        .collect()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum NodeType {
    Any,
    Closed,
}

fn add_poly_node_to_paths(node: &PolyNode, node_type: NodeType, paths: &mut Paths) {
    let matches = match node_type {
        NodeType::Any => true,
        NodeType::Closed => !node.is_open(),
    };
    if !node.contour.is_empty() && matches {
        paths.push(node.contour.clone());
    }
    for child in &node.childs {
        add_poly_node_to_paths(child, node_type, paths);
    }
}

/// `ClipperLib::PolyTreeToPaths`.
#[must_use]
pub fn poly_tree_to_paths(polytree: &PolyTree) -> Paths {
    let mut paths = Vec::with_capacity(polytree.total());
    for child in &polytree.childs {
        add_poly_node_to_paths(child, NodeType::Any, &mut paths);
    }
    paths
}

/// `ClipperLib::ClosedPathsFromPolyTree`.
#[must_use]
pub fn closed_paths_from_poly_tree(polytree: &PolyTree) -> Paths {
    let mut paths = Vec::with_capacity(polytree.total());
    for child in &polytree.childs {
        add_poly_node_to_paths(child, NodeType::Closed, &mut paths);
    }
    paths
}

/// `ClipperLib::OpenPathsFromPolyTree`.
#[must_use]
pub fn open_paths_from_poly_tree(polytree: &PolyTree) -> Paths {
    let mut paths = Vec::with_capacity(polytree.childs.len());
    for child in &polytree.childs {
        if child.is_open() {
            paths.push(child.contour.clone());
        }
    }
    paths
}

fn minkowski(pattern: &[IntPoint], path: &[IntPoint], is_sum: bool, is_closed: bool) -> Paths {
    let delta = usize::from(is_closed);
    let poly_cnt = pattern.len();
    let path_cnt = path.len();
    if poly_cnt == 0 || path_cnt == 0 {
        return Vec::new();
    }
    let mut pp = Vec::with_capacity(path_cnt);
    for &pt in path {
        let mut p = Vec::with_capacity(poly_cnt);
        for &pat in pattern {
            let x = if is_sum { pt.x + pat.x } else { pt.x - pat.x };
            let y = if is_sum { pt.y + pat.y } else { pt.y - pat.y };
            p.push(IntPoint::new(x, y));
        }
        pp.push(p);
    }

    let mut solution = Vec::with_capacity((path_cnt + delta) * (poly_cnt + 1));
    for i in 0..(path_cnt - 1 + delta) {
        for j in 0..poly_cnt {
            let mut quad = vec![
                pp[i % path_cnt][j % poly_cnt],
                pp[(i + 1) % path_cnt][j % poly_cnt],
                pp[(i + 1) % path_cnt][(j + 1) % poly_cnt],
                pp[i % path_cnt][(j + 1) % poly_cnt],
            ];
            if !orientation(&quad) {
                reverse_path(&mut quad);
            }
            solution.push(quad);
        }
    }
    solution
}

/// `ClipperLib::MinkowskiSum` for a single path.
#[must_use]
pub fn minkowski_sum(pattern: &[IntPoint], path: &[IntPoint], path_is_closed: bool) -> Paths {
    let tmp = minkowski(pattern, path, true, path_is_closed);
    let mut c = Clipper::new(0);
    c.add_paths(&tmp, PolyType::Subject, true);
    let mut solution = Paths::new();
    c.execute_paths(
        ClipType::Union,
        &mut solution,
        PolyFillType::NonZero,
        PolyFillType::NonZero,
    );
    solution
}

/// `ClipperLib::MinkowskiDiff`.
#[must_use]
pub fn minkowski_diff(poly1: &[IntPoint], poly2: &[IntPoint]) -> Paths {
    let tmp = minkowski(poly1, poly2, false, true);
    let mut c = Clipper::new(0);
    c.add_paths(&tmp, PolyType::Subject, true);
    let mut solution = Paths::new();
    c.execute_paths(
        ClipType::Union,
        &mut solution,
        PolyFillType::NonZero,
        PolyFillType::NonZero,
    );
    solution
}
