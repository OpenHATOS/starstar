//! `ClipperOffset` implementation.
//!
//! Translated from `src/clipper/clipper.cpp:3345-3777` of `PrusaSlicer` `version_2.9.7`.

use super::types::{near_zero, round_coord, DoublePoint, DEF_ARC_TOLERANCE, PI, TWO_PI};
use super::{
    orientation, reverse_path, ClipType, Clipper, EndType, IntPoint, JoinType, Path, Paths,
    PolyFillType, PolyNode, PolyTree, PolyType,
};

fn get_unit_normal(pt1: IntPoint, pt2: IntPoint) -> DoublePoint {
    if pt2.x == pt1.x && pt2.y == pt1.y {
        return DoublePoint::new(0.0, 0.0);
    }
    let mut dx = f64::from(pt2.x - pt1.x);
    let mut dy = f64::from(pt2.y - pt1.y);
    let f = 1.0 / (dx * dx + dy * dy).sqrt();
    dx *= f;
    dy *= f;
    DoublePoint::new(dy, -dx)
}

/// `ClipperLib::ClipperOffset` (`clipper.hpp:538-575`).
pub struct ClipperOffset {
    pub miter_limit: f64,
    pub arc_tolerance: f64,
    pub shortest_edge_length: f64,

    dest_polys: Paths,
    src_poly: Path,
    dest_poly: Path,
    normals: Vec<DoublePoint>,
    delta: f64,
    sin_a: f64,
    sin: f64,
    cos: f64,
    miter_lim: f64,
    steps_per_rad: f64,
    lowest: Option<(usize, usize)>,
    poly_nodes: Vec<PolyNode>,
}

impl Default for ClipperOffset {
    fn default() -> Self {
        Self::new(2.0, 0.25, 0.0)
    }
}

impl ClipperOffset {
    #[must_use]
    pub fn new(miter_limit: f64, arc_tolerance: f64, shortest_edge_length: f64) -> Self {
        Self {
            miter_limit,
            arc_tolerance,
            shortest_edge_length,
            dest_polys: Vec::new(),
            src_poly: Vec::new(),
            dest_poly: Vec::new(),
            normals: Vec::new(),
            delta: 0.0,
            sin_a: 0.0,
            sin: 0.0,
            cos: 0.0,
            miter_lim: 0.0,
            steps_per_rad: 0.0,
            lowest: None,
            poly_nodes: Vec::new(),
        }
    }

    pub fn clear(&mut self) {
        self.poly_nodes.clear();
        self.lowest = None;
    }

    pub fn add_path(&mut self, path: &[IntPoint], join_type: JoinType, end_type: EndType) {
        let mut high_i = path.len() as isize - 1;
        if high_i < 0 {
            return;
        }
        let mut new_node = PolyNode {
            join_type,
            end_type,
            ..PolyNode::default()
        };

        let has_shortest = self.shortest_edge_length > 0.0;
        let shortest2 = if has_shortest {
            self.shortest_edge_length * self.shortest_edge_length
        } else {
            0.0
        };

        if end_type == EndType::ClosedLine || end_type == EndType::ClosedPolygon {
            while high_i > 0 {
                let hi = high_i as usize;
                let same = if has_shortest {
                    let dx = f64::from(path[hi].x - path[0].x);
                    let dy = f64::from(path[hi].y - path[0].y);
                    dx * dx + dy * dy < shortest2
                } else {
                    path[0].eq_xy(path[hi])
                };
                if !same {
                    break;
                }
                high_i -= 1;
            }
        }

        let high_u = high_i as usize;
        new_node.contour.reserve(high_u + 1);
        new_node.contour.push(path[0]);
        let mut j = 0usize;
        let mut k = 0usize;
        for &pt in &path[1..=high_u] {
            let same = if has_shortest {
                let dx = f64::from(pt.x - new_node.contour[j].x);
                let dy = f64::from(pt.y - new_node.contour[j].y);
                dx * dx + dy * dy < shortest2
            } else {
                new_node.contour[j].eq_xy(pt)
            };
            if same {
                continue;
            }
            j += 1;
            new_node.contour.push(pt);
            if pt.y > new_node.contour[k].y
                || (pt.y == new_node.contour[k].y && pt.x < new_node.contour[k].x)
            {
                k = j;
            }
        }

        if end_type == EndType::ClosedPolygon && j < 2 {
            return;
        }
        let node_idx = self.poly_nodes.len();
        self.poly_nodes.push(new_node);

        if end_type != EndType::ClosedPolygon {
            return;
        }
        if let Some((lx, ly)) = self.lowest {
            let ip = self.poly_nodes[lx].contour[ly];
            let cand = self.poly_nodes[node_idx].contour[k];
            if cand.y > ip.y || (cand.y == ip.y && cand.x < ip.x) {
                self.lowest = Some((node_idx, k));
            }
        } else {
            self.lowest = Some((node_idx, k));
        }
    }

    pub fn add_paths(&mut self, paths: &[Path], join_type: JoinType, end_type: EndType) {
        for path in paths {
            self.add_path(path, join_type, end_type);
        }
    }

    pub fn execute(&mut self, solution: &mut Paths, delta: f64) {
        solution.clear();
        self.fix_orientations();
        self.do_offset(delta);

        let mut clpr = Clipper::new(0);
        clpr.add_paths(&self.dest_polys, PolyType::Subject, true);
        if delta > 0.0 {
            clpr.execute_paths(
                ClipType::Union,
                solution,
                PolyFillType::Positive,
                PolyFillType::Positive,
            );
        } else {
            let r = clpr.get_bounds();
            let outer = vec![
                IntPoint::new(r.left - 10, r.bottom + 10),
                IntPoint::new(r.right + 10, r.bottom + 10),
                IntPoint::new(r.right + 10, r.top - 10),
                IntPoint::new(r.left - 10, r.top - 10),
            ];
            clpr.add_path(&outer, PolyType::Subject, true);
            clpr.set_reverse_solution(true);
            clpr.execute_paths(
                ClipType::Union,
                solution,
                PolyFillType::Negative,
                PolyFillType::Negative,
            );
            if !solution.is_empty() {
                solution.remove(0);
            }
        }
    }

    pub fn execute_tree(&mut self, solution: &mut PolyTree, delta: f64) {
        solution.clear();
        self.fix_orientations();
        self.do_offset(delta);

        let mut clpr = Clipper::new(0);
        clpr.add_paths(&self.dest_polys, PolyType::Subject, true);
        if delta > 0.0 {
            clpr.execute_tree(
                ClipType::Union,
                solution,
                PolyFillType::Positive,
                PolyFillType::Positive,
            );
        } else {
            let r = clpr.get_bounds();
            let outer = vec![
                IntPoint::new(r.left - 10, r.bottom + 10),
                IntPoint::new(r.right + 10, r.bottom + 10),
                IntPoint::new(r.right + 10, r.top - 10),
                IntPoint::new(r.left - 10, r.top - 10),
            ];
            clpr.add_path(&outer, PolyType::Subject, true);
            clpr.set_reverse_solution(true);
            clpr.execute_tree(
                ClipType::Union,
                solution,
                PolyFillType::Negative,
                PolyFillType::Negative,
            );
            solution.remove_outermost_polygon();
        }
    }

    fn fix_orientations(&mut self) {
        let reverse_closed = self
            .lowest
            .is_some_and(|(lx, _)| !orientation(&self.poly_nodes[lx].contour));

        if reverse_closed {
            for node in &mut self.poly_nodes {
                if node.end_type == EndType::ClosedPolygon
                    || (node.end_type == EndType::ClosedLine && orientation(&node.contour))
                {
                    reverse_path(&mut node.contour);
                }
            }
        } else {
            for node in &mut self.poly_nodes {
                if node.end_type == EndType::ClosedLine && !orientation(&node.contour) {
                    reverse_path(&mut node.contour);
                }
            }
        }
    }

    fn do_offset(&mut self, delta: f64) {
        self.dest_polys.clear();
        self.delta = delta;

        if near_zero(delta) {
            self.dest_polys.reserve(self.poly_nodes.len());
            for node in &self.poly_nodes {
                if node.end_type == EndType::ClosedPolygon {
                    self.dest_polys.push(node.contour.clone());
                }
            }
            return;
        }

        self.miter_lim = if self.miter_limit > 2.0 {
            2.0 / (self.miter_limit * self.miter_limit)
        } else {
            0.5
        };

        let y = if self.arc_tolerance <= 0.0 {
            DEF_ARC_TOLERANCE
        } else if self.arc_tolerance > delta.abs() * DEF_ARC_TOLERANCE {
            delta.abs() * DEF_ARC_TOLERANCE
        } else {
            self.arc_tolerance
        };

        let mut steps = PI / (1.0 - y / delta.abs()).acos();
        if steps > delta.abs() * PI {
            steps = delta.abs() * PI;
        }
        self.sin = (TWO_PI / steps).sin();
        self.cos = (TWO_PI / steps).cos();
        self.steps_per_rad = steps / TWO_PI;
        if delta < 0.0 {
            self.sin = -self.sin;
        }

        self.dest_polys.reserve(self.poly_nodes.len() * 2);
        for i in 0..self.poly_nodes.len() {
            let end_type = self.poly_nodes[i].end_type;
            let join_type = self.poly_nodes[i].join_type;
            self.src_poly.clone_from(&self.poly_nodes[i].contour);

            let len = self.src_poly.len();
            if len == 0 || (delta <= 0.0 && (len < 3 || end_type != EndType::ClosedPolygon)) {
                continue;
            }

            self.dest_poly.clear();
            if len == 1 {
                if join_type == JoinType::Round {
                    let mut x = 1.0_f64;
                    let mut y = 0.0_f64;
                    let max_j = steps as i64;
                    for _ in 1..=max_j {
                        self.dest_poly.push(IntPoint::new(
                            round_coord(f64::from(self.src_poly[0].x) + x * delta),
                            round_coord(f64::from(self.src_poly[0].y) + y * delta),
                        ));
                        let x2 = x;
                        x = x * self.cos - self.sin * y;
                        y = x2 * self.sin + y * self.cos;
                    }
                } else {
                    let mut x = -1.0_f64;
                    let mut y = -1.0_f64;
                    for _ in 0..4 {
                        self.dest_poly.push(IntPoint::new(
                            round_coord(f64::from(self.src_poly[0].x) + x * delta),
                            round_coord(f64::from(self.src_poly[0].y) + y * delta),
                        ));
                        if x < 0.0 {
                            x = 1.0;
                        } else if y < 0.0 {
                            y = 1.0;
                        } else {
                            x = -1.0;
                        }
                    }
                }
                self.dest_polys.push(self.dest_poly.clone());
                continue;
            }

            self.normals.clear();
            self.normals.reserve(len);
            for j in 0..(len - 1) {
                self.normals
                    .push(get_unit_normal(self.src_poly[j], self.src_poly[j + 1]));
            }
            if end_type == EndType::ClosedLine || end_type == EndType::ClosedPolygon {
                self.normals
                    .push(get_unit_normal(self.src_poly[len - 1], self.src_poly[0]));
            } else {
                self.normals.push(self.normals[len - 2]);
            }

            match end_type {
                EndType::ClosedPolygon => {
                    let mut k = len - 1;
                    for j in 0..len {
                        self.offset_point(j, &mut k, join_type);
                    }
                    self.dest_polys.push(self.dest_poly.clone());
                }
                EndType::ClosedLine => {
                    let mut k = len - 1;
                    for j in 0..len {
                        self.offset_point(j, &mut k, join_type);
                    }
                    self.dest_polys.push(self.dest_poly.clone());
                    self.dest_poly.clear();

                    let n = self.normals[len - 1];
                    for j in (1..len).rev() {
                        self.normals[j] =
                            DoublePoint::new(-self.normals[j - 1].x, -self.normals[j - 1].y);
                    }
                    self.normals[0] = DoublePoint::new(-n.x, -n.y);
                    k = 0;
                    for j in (0..len).rev() {
                        self.offset_point(j, &mut k, join_type);
                    }
                    self.dest_polys.push(self.dest_poly.clone());
                }
                _ => {
                    let mut k = 0;
                    for j in 1..(len - 1) {
                        self.offset_point(j, &mut k, join_type);
                    }

                    if end_type == EndType::OpenButt {
                        let j = len - 1;
                        self.dest_poly.push(IntPoint::new(
                            round_coord(f64::from(self.src_poly[j].x) + self.normals[j].x * delta),
                            round_coord(f64::from(self.src_poly[j].y) + self.normals[j].y * delta),
                        ));
                        self.dest_poly.push(IntPoint::new(
                            round_coord(f64::from(self.src_poly[j].x) - self.normals[j].x * delta),
                            round_coord(f64::from(self.src_poly[j].y) - self.normals[j].y * delta),
                        ));
                    } else {
                        let j = len - 1;
                        let k_cap = len - 2;
                        self.sin_a = 0.0;
                        self.normals[j] = DoublePoint::new(-self.normals[j].x, -self.normals[j].y);
                        if end_type == EndType::OpenSquare {
                            self.do_square(j, k_cap);
                        } else {
                            self.do_round(j, k_cap);
                        }
                    }

                    for j in (1..len).rev() {
                        self.normals[j] =
                            DoublePoint::new(-self.normals[j - 1].x, -self.normals[j - 1].y);
                    }
                    self.normals[0] = DoublePoint::new(-self.normals[1].x, -self.normals[1].y);

                    k = len - 1;
                    for j in (1..k).rev() {
                        self.offset_point(j, &mut k, join_type);
                    }

                    if end_type == EndType::OpenButt {
                        self.dest_poly.push(IntPoint::new(
                            round_coord(f64::from(self.src_poly[0].x) - self.normals[0].x * delta),
                            round_coord(f64::from(self.src_poly[0].y) - self.normals[0].y * delta),
                        ));
                        self.dest_poly.push(IntPoint::new(
                            round_coord(f64::from(self.src_poly[0].x) + self.normals[0].x * delta),
                            round_coord(f64::from(self.src_poly[0].y) + self.normals[0].y * delta),
                        ));
                    } else {
                        self.sin_a = 0.0;
                        if end_type == EndType::OpenSquare {
                            self.do_square(0, 1);
                        } else {
                            self.do_round(0, 1);
                        }
                    }
                    self.dest_polys.push(self.dest_poly.clone());
                }
            }
        }
    }

    fn offset_point(&mut self, j: usize, k: &mut usize, join_type: JoinType) {
        let k_idx = *k;
        self.sin_a =
            self.normals[k_idx].x * self.normals[j].y - self.normals[j].x * self.normals[k_idx].y;
        if (self.sin_a * self.delta).abs() < 1.0 {
            let cos_a =
                self.normals[k_idx].x * self.normals[j].x + self.normals[j].y * self.normals[k_idx].y;
            if cos_a > 0.0 {
                self.dest_poly.push(IntPoint::new(
                    round_coord(f64::from(self.src_poly[j].x) + self.normals[k_idx].x * self.delta),
                    round_coord(f64::from(self.src_poly[j].y) + self.normals[k_idx].y * self.delta),
                ));
                return;
            }
        } else if self.sin_a > 1.0 {
            self.sin_a = 1.0;
        } else if self.sin_a < -1.0 {
            self.sin_a = -1.0;
        }

        if self.sin_a * self.delta < 0.0 {
            self.dest_poly.push(IntPoint::new(
                round_coord(f64::from(self.src_poly[j].x) + self.normals[k_idx].x * self.delta),
                round_coord(f64::from(self.src_poly[j].y) + self.normals[k_idx].y * self.delta),
            ));
            self.dest_poly.push(self.src_poly[j]);
            self.dest_poly.push(IntPoint::new(
                round_coord(f64::from(self.src_poly[j].x) + self.normals[j].x * self.delta),
                round_coord(f64::from(self.src_poly[j].y) + self.normals[j].y * self.delta),
            ));
        } else {
            match join_type {
                JoinType::Miter => {
                    let r = 1.0
                        + (self.normals[j].x * self.normals[k_idx].x
                            + self.normals[j].y * self.normals[k_idx].y);
                    if r >= self.miter_lim {
                        self.do_miter(j, k_idx, r);
                    } else {
                        self.do_square(j, k_idx);
                    }
                }
                JoinType::Square => self.do_square(j, k_idx),
                JoinType::Round => self.do_round(j, k_idx),
            }
        }
        *k = j;
    }

    fn do_square(&mut self, j: usize, k: usize) {
        let dx = (self
            .sin_a
            .atan2(self.normals[k].x * self.normals[j].x + self.normals[k].y * self.normals[j].y)
            / 4.0)
            .tan();
        self.dest_poly.push(IntPoint::new(
            round_coord(
                f64::from(self.src_poly[j].x)
                    + self.delta * (self.normals[k].x - self.normals[k].y * dx),
            ),
            round_coord(
                f64::from(self.src_poly[j].y)
                    + self.delta * (self.normals[k].y + self.normals[k].x * dx),
            ),
        ));
        self.dest_poly.push(IntPoint::new(
            round_coord(
                f64::from(self.src_poly[j].x)
                    + self.delta * (self.normals[j].x + self.normals[j].y * dx),
            ),
            round_coord(
                f64::from(self.src_poly[j].y)
                    + self.delta * (self.normals[j].y - self.normals[j].x * dx),
            ),
        ));
    }

    fn do_miter(&mut self, j: usize, k: usize, r: f64) {
        let q = self.delta / r;
        self.dest_poly.push(IntPoint::new(
            round_coord(
                f64::from(self.src_poly[j].x) + (self.normals[k].x + self.normals[j].x) * q,
            ),
            round_coord(
                f64::from(self.src_poly[j].y) + (self.normals[k].y + self.normals[j].y) * q,
            ),
        ));
    }

    fn do_round(&mut self, j: usize, k: usize) {
        let a = self
            .sin_a
            .atan2(self.normals[k].x * self.normals[j].x + self.normals[k].y * self.normals[j].y);
        let steps = round_coord(self.steps_per_rad * a.abs()).max(1);

        let mut x = self.normals[k].x;
        let mut y = self.normals[k].y;
        for _ in 0..steps {
            self.dest_poly.push(IntPoint::new(
                round_coord(f64::from(self.src_poly[j].x) + x * self.delta),
                round_coord(f64::from(self.src_poly[j].y) + y * self.delta),
            ));
            let x2 = x;
            x = x * self.cos - self.sin * y;
            y = x2 * self.sin + y * self.cos;
        }
        self.dest_poly.push(IntPoint::new(
            round_coord(f64::from(self.src_poly[j].x) + self.normals[j].x * self.delta),
            round_coord(f64::from(self.src_poly[j].y) + self.normals[j].y * self.delta),
        ));
    }
}
