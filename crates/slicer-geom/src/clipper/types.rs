//! Internal types and exact arithmetic helpers for Clipper 6.4.2.
//!
//! Translated from `src/clipper/clipper.{hpp,cpp}` of `PrusaSlicer` `version_2.9.7`.

use super::{Coord, IntPoint};

pub(crate) const PI: f64 = 3.141_592_653_589_793_238;
pub(crate) const TWO_PI: f64 = PI * 2.0;
pub(crate) const DEF_ARC_TOLERANCE: f64 = 0.25;

pub(crate) const UNASSIGNED: isize = -1;
pub(crate) const SKIP: isize = -2;

pub(crate) const HORIZONTAL: f64 = -1.0e40;
pub(crate) const TOLERANCE: f64 = 1.0e-20;

#[inline]
pub(crate) fn near_zero(val: f64) -> bool {
    val > -TOLERANCE && val < TOLERANCE
}

/// `FRound` of `clipper.cpp:88-93`.
#[inline]
#[allow(clippy::float_cmp)]
pub(crate) fn fround(a: f64) -> f64 {
    if a == 0.499_999_999_999_999_94 {
        0.0
    } else {
        (a + 0.5).floor()
    }
}

/// `Round<cInt>` of `clipper.cpp:96-106`.
#[inline]
pub(crate) fn round_coord(val: f64) -> Coord {
    fround(val) as Coord
}

/// `Round<int64_t>` of `clipper.cpp:96-106`.
#[inline]
pub(crate) fn round_i64(val: f64) -> i64 {
    fround(val) as i64
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Direction {
    RightToLeft,
    LeftToRight,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EdgeSide {
    Left,
    Right,
}

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct DoublePoint {
    pub x: f64,
    pub y: f64,
}

impl DoublePoint {
    #[inline]
    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct TEdge {
    pub bot: IntPoint,
    pub curr: IntPoint,
    pub top: IntPoint,
    pub dx: f64,
    pub poly_typ: super::PolyType,
    pub side: EdgeSide,
    pub wind_delta: i32,
    pub wind_cnt: i32,
    pub wind_cnt2: i32,
    pub out_idx: isize,
    pub next: usize,
    pub prev: usize,
    pub removed: bool,
    pub next_in_lml: Option<usize>,
    pub next_in_ael: Option<usize>,
    pub prev_in_ael: Option<usize>,
    pub next_in_sel: Option<usize>,
    pub prev_in_sel: Option<usize>,
}

impl Default for TEdge {
    fn default() -> Self {
        Self {
            bot: IntPoint::default(),
            curr: IntPoint::default(),
            top: IntPoint::default(),
            dx: 0.0,
            poly_typ: super::PolyType::Subject,
            side: EdgeSide::Left,
            wind_delta: 0,
            wind_cnt: 0,
            wind_cnt2: 0,
            out_idx: UNASSIGNED,
            next: 0,
            prev: 0,
            removed: false,
            next_in_lml: None,
            next_in_ael: None,
            prev_in_ael: None,
            next_in_sel: None,
            prev_in_sel: None,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct IntersectNode {
    pub edge1: usize,
    pub edge2: usize,
    pub pt: IntPoint,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct LocalMinimum {
    pub y: Coord,
    pub left_bound: Option<usize>,
    pub right_bound: Option<usize>,
}

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct OutPt {
    pub idx: usize,
    pub pt: IntPoint,
    pub next: usize,
    pub prev: usize,
    pub next_free: Option<usize>,
}

#[derive(Debug, Clone)]
pub(crate) struct OutRec {
    pub idx: usize,
    pub is_hole: bool,
    pub is_open: bool,
    pub first_left: Option<usize>,
    pub poly_nd: Option<usize>,
    pub pts: Option<usize>,
    pub bottom_pt: Option<usize>,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Join {
    pub out_pt1: usize,
    pub out_pt2: Option<usize>,
    pub off_pt: IntPoint,
}

/// `SlopesEqual` for `CLIPPERLIB_INT32` (`clipper.cpp:312-314`).
#[inline]
pub(crate) fn slopes_equal_deltas(dx1: Coord, dy1: Coord, dx2: Coord, dy2: Coord) -> bool {
    i64::from(dy1) * i64::from(dx2) == i64::from(dx1) * i64::from(dy2)
}

#[inline]
pub(crate) fn slopes_equal_edges(e1: &TEdge, e2: &TEdge) -> bool {
    slopes_equal_deltas(
        e1.top.x - e1.bot.x,
        e1.top.y - e1.bot.y,
        e2.top.x - e2.bot.x,
        e2.top.y - e2.bot.y,
    )
}

#[inline]
pub(crate) fn slopes_equal_3(pt1: IntPoint, pt2: IntPoint, pt3: IntPoint) -> bool {
    slopes_equal_deltas(pt1.x - pt2.x, pt1.y - pt2.y, pt2.x - pt3.x, pt2.y - pt3.y)
}

#[inline]
pub(crate) fn slopes_equal_4(pt1: IntPoint, pt2: IntPoint, pt3: IntPoint, pt4: IntPoint) -> bool {
    slopes_equal_deltas(pt1.x - pt2.x, pt1.y - pt2.y, pt3.x - pt4.x, pt3.y - pt4.y)
}

#[inline]
#[allow(clippy::float_cmp)]
pub(crate) fn is_horizontal(e: &TEdge) -> bool {
    e.dx == HORIZONTAL
}

#[inline]
pub(crate) fn get_dx(pt1: IntPoint, pt2: IntPoint) -> f64 {
    if pt1.y == pt2.y {
        HORIZONTAL
    } else {
        f64::from(pt2.x - pt1.x) / f64::from(pt2.y - pt1.y)
    }
}

#[inline]
pub(crate) fn top_x(edge: &TEdge, current_y: Coord) -> Coord {
    if current_y == edge.top.y {
        edge.top.x
    } else {
        edge.bot.x + round_coord(edge.dx * f64::from(current_y - edge.bot.y))
    }
}

#[allow(clippy::float_cmp)]
pub(crate) fn intersect_point(edge1: &TEdge, edge2: &TEdge) -> IntPoint {
    let mut ip = IntPoint::default();

    if edge1.dx == edge2.dx {
        ip.y = edge1.curr.y;
        ip.x = top_x(edge1, ip.y);
        return ip;
    }

    let mut y: i64;
    if edge1.dx == 0.0 {
        ip.x = edge1.bot.x;
        y = if is_horizontal(edge2) {
            i64::from(edge2.bot.y)
        } else {
            round_i64(
                f64::from(ip.x) / edge2.dx + f64::from(edge2.bot.y)
                    - (f64::from(edge2.bot.x) / edge2.dx),
            )
        };
    } else if edge2.dx == 0.0 {
        ip.x = edge2.bot.x;
        y = if is_horizontal(edge1) {
            i64::from(edge1.bot.y)
        } else {
            round_i64(
                f64::from(ip.x) / edge1.dx + f64::from(edge1.bot.y)
                    - (f64::from(edge1.bot.x) / edge1.dx),
            )
        };
    } else {
        let b1 = f64::from(edge1.bot.x) - f64::from(edge1.bot.y) * edge1.dx;
        let b2 = f64::from(edge2.bot.x) - f64::from(edge2.bot.y) * edge2.dx;
        let q = (b2 - b1) / (edge1.dx - edge2.dx);
        y = round_i64(q);
        ip.x = if edge1.dx.abs() < edge2.dx.abs() {
            round_coord(edge1.dx * q + b1)
        } else {
            round_coord(edge2.dx * q + b2)
        };
    }

    ip.y = y as Coord;
    if y < i64::from(edge1.top.y) || y < i64::from(edge2.top.y) {
        ip.y = if edge1.top.y > edge2.top.y {
            edge1.top.y
        } else {
            edge2.top.y
        };
        y = i64::from(ip.y);
        let chosen = if edge1.dx.abs() < edge2.dx.abs() {
            edge1
        } else {
            edge2
        };
        ip.x = top_x(chosen, ip.y);
    }
    if y > i64::from(edge1.curr.y) {
        ip.y = edge1.curr.y;
        let chosen = if edge1.dx.abs() > edge2.dx.abs() {
            edge2
        } else {
            edge1
        };
        ip.x = top_x(chosen, ip.y);
    }
    ip
}

#[inline]
pub(crate) fn pt2_is_between_pt1_and_pt3(pt1: IntPoint, pt2: IntPoint, pt3: IntPoint) -> bool {
    if pt1.eq_xy(pt3) || pt1.eq_xy(pt2) || pt3.eq_xy(pt2) {
        false
    } else if pt1.x != pt3.x {
        (pt2.x > pt1.x) == (pt2.x < pt3.x)
    } else {
        (pt2.y > pt1.y) == (pt2.y < pt3.y)
    }
}

#[inline]
pub(crate) fn horz_segments_overlap(
    mut seg1a: Coord,
    mut seg1b: Coord,
    mut seg2a: Coord,
    mut seg2b: Coord,
) -> bool {
    if seg1a > seg1b {
        std::mem::swap(&mut seg1a, &mut seg1b);
    }
    if seg2a > seg2b {
        std::mem::swap(&mut seg2a, &mut seg2b);
    }
    (seg1a < seg2b) && (seg2a < seg1b)
}

#[inline]
pub(crate) fn get_overlap(a1: Coord, a2: Coord, b1: Coord, b2: Coord) -> Option<(Coord, Coord)> {
    let (left, right) = if a1 < a2 {
        if b1 < b2 {
            (a1.max(b1), a2.min(b2))
        } else {
            (a1.max(b2), a2.min(b1))
        }
    } else if b1 < b2 {
        (a2.max(b1), a1.min(b2))
    } else {
        (a2.max(b2), a1.min(b1))
    };
    if left < right {
        Some((left, right))
    } else {
        None
    }
}
