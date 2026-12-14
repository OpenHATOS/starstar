//! Core Vatti sweep-line clipping engine (`ClipperBase` + `Clipper`).
//!
//! Translated from `src/clipper/clipper.cpp` of `PrusaSlicer` `version_2.9.7`.

use std::collections::BinaryHeap;

use crate::Coord;
use crate::stl_compat::sort_by;

use super::types::{
    Direction, EdgeSide, HORIZONTAL, IntersectNode, Join, LocalMinimum, OutPt, OutRec, SKIP, TEdge,
    UNASSIGNED, get_dx, get_overlap, horz_segments_overlap, intersect_point, is_horizontal,
    pt2_is_between_pt1_and_pt3, slopes_equal_3, slopes_equal_4, slopes_equal_edges, top_x,
};
use super::{
    ClipType, IntPoint, IntRect, Path, Paths, PolyFillType, PolyNode, PolyTree, PolyType,
    ZFillCallback, init_options,
};

/// `ClipperLib::Clipper` (`clipper.hpp:417-535`).
pub struct Clipper {
    // ClipperBase fields
    minima_list: Vec<LocalMinimum>,
    edges: Vec<TEdge>,
    preserve_collinear: bool,
    has_open_paths: bool,

    // Clipper fields
    poly_outs: Vec<OutRec>,
    out_pts: Vec<OutPt>,
    out_pts_free: Option<usize>,
    joins: Vec<Join>,
    ghost_joins: Vec<Join>,
    intersect_list: Vec<IntersectNode>,
    clip_type: ClipType,
    scanbeam: BinaryHeap<Coord>,
    maxima: Vec<Coord>,
    active_edges: Option<usize>,
    sorted_edges: Option<usize>,
    clip_fill_type: PolyFillType,
    subj_fill_type: PolyFillType,
    reverse_output: bool,
    using_poly_tree: bool,
    strict_simple: bool,
    z_fill: Option<ZFillCallback>,
}

impl Default for Clipper {
    fn default() -> Self {
        Self::new(0)
    }
}

impl Clipper {
    /// Construct a `Clipper` with optional `init_options` bitflags.
    #[must_use]
    pub fn new(init_options: u32) -> Self {
        Self {
            minima_list: Vec::new(),
            edges: Vec::new(),
            preserve_collinear: (init_options & init_options::PRESERVE_COLLINEAR) != 0,
            has_open_paths: false,
            poly_outs: Vec::new(),
            out_pts: Vec::new(),
            out_pts_free: None,
            joins: Vec::new(),
            ghost_joins: Vec::new(),
            intersect_list: Vec::new(),
            clip_type: ClipType::Intersection,
            scanbeam: BinaryHeap::new(),
            maxima: Vec::new(),
            active_edges: None,
            sorted_edges: None,
            clip_fill_type: PolyFillType::EvenOdd,
            subj_fill_type: PolyFillType::EvenOdd,
            reverse_output: (init_options & init_options::REVERSE_SOLUTION) != 0,
            using_poly_tree: false,
            strict_simple: (init_options & init_options::STRICTLY_SIMPLE) != 0,
            z_fill: None,
        }
    }

    pub fn clear(&mut self) {
        self.minima_list.clear();
        self.edges.clear();
        self.has_open_paths = false;
        self.dispose_all_out_recs();
    }

    #[must_use]
    pub const fn preserve_collinear(&self) -> bool {
        self.preserve_collinear
    }

    pub fn set_preserve_collinear(&mut self, value: bool) {
        self.preserve_collinear = value;
    }

    #[must_use]
    pub const fn reverse_solution(&self) -> bool {
        self.reverse_output
    }

    pub fn set_reverse_solution(&mut self, value: bool) {
        self.reverse_output = value;
    }

    #[must_use]
    pub const fn strictly_simple(&self) -> bool {
        self.strict_simple
    }

    pub fn strictly_simple_mut(&mut self, value: bool) {
        self.strict_simple = value;
    }

    pub fn set_strictly_simple(&mut self, value: bool) {
        self.strict_simple = value;
    }

    pub fn z_fill_function(&mut self, z_fill_func: ZFillCallback) {
        self.z_fill = Some(z_fill_func);
    }

    pub fn add_path(&mut self, pg: &[IntPoint], poly_typ: PolyType, closed: bool) -> bool {
        let mut high_i = pg.len() as isize - 1;
        if closed {
            while high_i > 0 && pg[high_i as usize].eq_xy(pg[0]) {
                high_i -= 1;
            }
        }
        while high_i > 0 && pg[high_i as usize].eq_xy(pg[(high_i - 1) as usize]) {
            high_i -= 1;
        }
        if (closed && high_i < 2) || (!closed && high_i < 1) {
            return false;
        }
        self.add_path_internal(pg, high_i as usize, poly_typ, closed)
    }

    pub fn add_paths(&mut self, paths: &[Path], poly_typ: PolyType, closed: bool) -> bool {
        let mut result = false;
        for pg in paths {
            if self.add_path(pg, poly_typ, closed) {
                result = true;
            }
        }
        result
    }

    #[must_use]
    pub fn get_bounds(&self) -> IntRect {
        if self.minima_list.is_empty() {
            return IntRect::default();
        }
        let mut result = IntRect {
            left: Coord::MAX,
            top: Coord::MAX,
            right: Coord::MIN,
            bottom: Coord::MIN,
        };
        let mut any = false;
        for lm in &self.minima_list {
            if !any {
                result.left = Coord::MAX;
                result.top = Coord::MAX;
                result.right = Coord::MIN;
                result.bottom = Coord::MIN;
                any = true;
            }
            result.bottom = result.bottom.max(lm.y);
            if let Some(lb) = lm.left_bound {
                result.bottom = result.bottom.max(self.edges[lb].bot.y);
            }
            for start in [lm.left_bound, lm.right_bound].into_iter().flatten() {
                let mut e = start;
                while let Some(next) = self.edges[e].next_in_lml {
                    if !any {
                        result.left = self.edges[e].bot.x;
                        result.top = self.edges[e].bot.y;
                        result.right = self.edges[e].bot.x;
                        result.bottom = self.edges[e].bot.y;
                        any = true;
                    }
                    result.left = result.left.min(self.edges[e].bot.x);
                    result.right = result.right.max(self.edges[e].bot.x);
                    e = next;
                }
                if !any {
                    result.left = self.edges[e].bot.x;
                    result.top = self.edges[e].bot.y;
                    result.right = self.edges[e].bot.x;
                    result.bottom = self.edges[e].bot.y;
                    any = true;
                }
                result.left = result.left.min(self.edges[e].bot.x);
                result.right = result.right.max(self.edges[e].bot.x);
                result.left = result.left.min(self.edges[e].top.x);
                result.right = result.right.max(self.edges[e].top.x);
                result.top = result.top.min(self.edges[e].top.y);
            }
        }
        if any { result } else { IntRect::default() }
    }

    pub fn execute_paths(
        &mut self,
        clip_type: ClipType,
        solution: &mut Paths,
        subj_fill_type: PolyFillType,
        clip_fill_type: PolyFillType,
    ) -> bool {
        if self.has_open_paths {
            return false;
        }
        solution.clear();
        self.subj_fill_type = subj_fill_type;
        self.clip_fill_type = clip_fill_type;
        self.clip_type = clip_type;
        self.using_poly_tree = false;
        let succeeded = self.execute_internal();
        if succeeded {
            self.build_result(solution);
        }
        self.dispose_all_out_recs();
        succeeded
    }

    pub fn execute_tree(
        &mut self,
        clip_type: ClipType,
        polytree: &mut PolyTree,
        subj_fill_type: PolyFillType,
        clip_fill_type: PolyFillType,
    ) -> bool {
        self.subj_fill_type = subj_fill_type;
        self.clip_fill_type = clip_fill_type;
        self.clip_type = clip_type;
        self.using_poly_tree = true;
        let succeeded = self.execute_internal();
        if succeeded {
            self.build_result_2(polytree);
        }
        self.dispose_all_out_recs();
        succeeded
    }

    // -------------------------------------------------------------------------
    // ClipperBase internals
    // -------------------------------------------------------------------------

    fn add_path_internal(
        &mut self,
        pg: &[IntPoint],
        high_i: usize,
        poly_typ: PolyType,
        closed: bool,
    ) -> bool {
        if !closed && poly_typ == PolyType::Clip {
            return false;
        }
        let base = self.edges.len();
        let count = high_i + 1;
        self.edges.resize(base + count, TEdge::default());

        self.edges[base + 1].curr = pg[1];
        self.init_edge(base, base + 1, base + high_i, pg[0]);
        self.init_edge(base + high_i, base, base + high_i - 1, pg[high_i]);
        for i in (1..high_i).rev() {
            self.init_edge(base + i, base + i + 1, base + i - 1, pg[i]);
        }

        let mut e_start = base;
        let mut e = e_start;
        let mut e_loop_stop = e_start;
        loop {
            let e_next = self.edges[e].next;
            if self.edges[e].curr.eq_xy(self.edges[e_next].curr) && (closed || e_next != e_start) {
                if e == e_next {
                    break;
                }
                if e == e_start {
                    e_start = e_next;
                }
                e = self.remove_edge(e);
                e_loop_stop = e;
                continue;
            }
            if self.edges[e].prev == self.edges[e].next {
                break;
            }
            if closed {
                let p_prev = self.edges[self.edges[e].prev].curr;
                let p_curr = self.edges[e].curr;
                let p_next = self.edges[self.edges[e].next].curr;
                if slopes_equal_3(p_prev, p_curr, p_next)
                    && (!self.preserve_collinear
                        || !pt2_is_between_pt1_and_pt3(p_prev, p_curr, p_next))
                {
                    if e == e_start {
                        e_start = self.edges[e].next;
                    }
                    let removed_next = self.remove_edge(e);
                    e = self.edges[removed_next].prev;
                    e_loop_stop = e;
                    continue;
                }
            }
            e = self.edges[e].next;
            if e == e_loop_stop || (!closed && self.edges[e].next == e_start) {
                break;
            }
        }

        if (!closed && e == self.edges[e].next)
            || (closed && self.edges[e].prev == self.edges[e].next)
        {
            self.edges.truncate(base);
            return false;
        }

        if !closed {
            self.has_open_paths = true;
            let prev_start = self.edges[e_start].prev;
            self.edges[prev_start].out_idx = SKIP;
        }

        let mut is_flat = true;
        e = e_start;
        loop {
            self.init_edge2(e, poly_typ);
            e = self.edges[e].next;
            if is_flat && self.edges[e].curr.y != self.edges[e_start].curr.y {
                is_flat = false;
            }
            if e == e_start {
                break;
            }
        }

        if is_flat {
            if closed {
                self.edges.truncate(base);
                return false;
            }
            let prev_start = self.edges[e].prev;
            self.edges[prev_start].out_idx = SKIP;
            let mut loc_min = LocalMinimum {
                y: self.edges[e].bot.y,
                left_bound: None,
                right_bound: Some(e),
            };
            self.edges[e].side = EdgeSide::Right;
            self.edges[e].wind_delta = 0;
            loop {
                let prev_e = self.edges[e].prev;
                if self.edges[e].bot.x != self.edges[prev_e].top.x {
                    self.reverse_horizontal(e);
                }
                let next_e = self.edges[e].next;
                if self.edges[next_e].out_idx == SKIP {
                    break;
                }
                self.edges[e].next_in_lml = Some(next_e);
                e = next_e;
            }
            loc_min.right_bound = Some(e_start);
            self.minima_list.push(loc_min);
            return true;
        }

        let mut e_min: Option<usize> = None;
        let prev_e = self.edges[e].prev;
        if self.edges[prev_e].bot.eq_xy(self.edges[prev_e].top) {
            e = self.edges[e].next;
        }

        loop {
            e = self.find_next_loc_min(e);
            if Some(e) == e_min {
                break;
            }
            if e_min.is_none() {
                e_min = Some(e);
            }

            let e_prev = self.edges[e].prev;
            let (left_bound, right_bound, left_bound_is_forward) =
                if self.edges[e].dx < self.edges[e_prev].dx {
                    (e_prev, e, false)
                } else {
                    (e, e_prev, true)
                };

            let wind_delta = if !closed {
                0
            } else if self.edges[left_bound].next == right_bound {
                -1
            } else {
                1
            };
            self.edges[left_bound].wind_delta = wind_delta;
            self.edges[right_bound].wind_delta = -wind_delta;

            e = self.process_bound(left_bound, left_bound_is_forward);
            if self.edges[e].out_idx == SKIP {
                e = self.process_bound(e, left_bound_is_forward);
            }

            let mut e2 = self.process_bound(right_bound, !left_bound_is_forward);
            if self.edges[e2].out_idx == SKIP {
                e2 = self.process_bound(e2, !left_bound_is_forward);
            }

            let lb_opt = if self.edges[left_bound].out_idx == SKIP {
                None
            } else {
                Some(left_bound)
            };
            let rb_opt = if self.edges[right_bound].out_idx == SKIP {
                None
            } else {
                Some(right_bound)
            };
            self.minima_list.push(LocalMinimum {
                y: self.edges[e_prev]
                    .bot
                    .y
                    .min(self.edges[left_bound].bot.y)
                    .max(self.edges[left_bound].bot.y),
                left_bound: lb_opt,
                right_bound: rb_opt,
            });
            if !left_bound_is_forward {
                e = e2;
            }
        }
        true
    }

    fn init_edge(&mut self, e: usize, e_next: usize, e_prev: usize, pt: IntPoint) {
        self.edges[e] = TEdge {
            next: e_next,
            prev: e_prev,
            curr: pt,
            out_idx: UNASSIGNED,
            ..TEdge::default()
        };
    }

    fn init_edge2(&mut self, e: usize, poly_typ: PolyType) {
        let next = self.edges[e].next;
        let next_curr = self.edges[next].curr;
        if self.edges[e].curr.y >= next_curr.y {
            self.edges[e].bot = self.edges[e].curr;
            self.edges[e].top = next_curr;
        } else {
            self.edges[e].top = self.edges[e].curr;
            self.edges[e].bot = next_curr;
        }
        let dy = self.edges[e].top.y - self.edges[e].bot.y;
        self.edges[e].dx = if dy == 0 {
            HORIZONTAL
        } else {
            f64::from(self.edges[e].top.x - self.edges[e].bot.x) / f64::from(dy)
        };
        self.edges[e].poly_typ = poly_typ;
    }

    fn remove_edge(&mut self, e: usize) -> usize {
        let prev = self.edges[e].prev;
        let next = self.edges[e].next;
        self.edges[prev].next = next;
        self.edges[next].prev = prev;
        self.edges[e].removed = true;
        next
    }

    fn reverse_horizontal(&mut self, e: usize) {
        let tmp_x = self.edges[e].top.x;
        self.edges[e].top.x = self.edges[e].bot.x;
        self.edges[e].bot.x = tmp_x;
        let tmp_z = self.edges[e].top.z;
        self.edges[e].top.z = self.edges[e].bot.z;
        self.edges[e].bot.z = tmp_z;
    }

    fn find_next_loc_min(&self, mut e: usize) -> usize {
        loop {
            while !self.edges[e].bot.eq_xy(self.edges[self.edges[e].prev].bot)
                || self.edges[e].curr.eq_xy(self.edges[e].top)
            {
                e = self.edges[e].next;
            }
            if !is_horizontal(&self.edges[e]) && !is_horizontal(&self.edges[self.edges[e].prev]) {
                break;
            }
            while is_horizontal(&self.edges[self.edges[e].prev]) {
                e = self.edges[e].prev;
            }
            let e2 = e;
            while is_horizontal(&self.edges[e]) {
                e = self.edges[e].next;
            }
            if self.edges[e].top.y == self.edges[self.edges[e].prev].bot.y {
                continue;
            }
            if self.edges[self.edges[e2].prev].bot.x < self.edges[e].bot.x {
                e = e2;
            }
            break;
        }
        e
    }

    fn process_bound(&mut self, mut e: usize, next_is_forward: bool) -> usize {
        let mut result = e;

        if self.edges[e].out_idx == SKIP {
            if next_is_forward {
                while self.edges[e].top.y == self.edges[self.edges[e].next].bot.y {
                    e = self.edges[e].next;
                }
                while e != result && is_horizontal(&self.edges[e]) {
                    e = self.edges[e].prev;
                }
            } else {
                while self.edges[e].top.y == self.edges[self.edges[e].prev].bot.y {
                    e = self.edges[e].prev;
                }
                while e != result && is_horizontal(&self.edges[e]) {
                    e = self.edges[e].next;
                }
            }

            if e == result {
                result = if next_is_forward {
                    self.edges[e].next
                } else {
                    self.edges[e].prev
                };
            } else {
                e = if next_is_forward {
                    self.edges[result].next
                } else {
                    self.edges[result].prev
                };
                let loc_min = LocalMinimum {
                    y: self.edges[e].bot.y,
                    left_bound: None,
                    right_bound: Some(e),
                };
                self.edges[e].wind_delta = 0;
                result = self.process_bound(e, next_is_forward);
                self.minima_list.push(loc_min);
            }
            return result;
        }

        if is_horizontal(&self.edges[e]) {
            let e_start = if next_is_forward {
                self.edges[e].prev
            } else {
                self.edges[e].next
            };
            if is_horizontal(&self.edges[e_start]) {
                if self.edges[e_start].bot.x != self.edges[e].bot.x
                    && self.edges[e_start].top.x != self.edges[e].bot.x
                {
                    self.reverse_horizontal(e);
                }
            } else if self.edges[e_start].bot.x != self.edges[e].bot.x {
                self.reverse_horizontal(e);
            }
        }

        let e_start = e;
        if next_is_forward {
            while self.edges[result].top.y == self.edges[self.edges[result].next].bot.y
                && self.edges[self.edges[result].next].out_idx != SKIP
            {
                result = self.edges[result].next;
            }
            if is_horizontal(&self.edges[result])
                && self.edges[self.edges[result].next].out_idx != SKIP
            {
                let mut horz = result;
                while is_horizontal(&self.edges[self.edges[horz].prev]) {
                    horz = self.edges[horz].prev;
                }
                if self.edges[self.edges[horz].prev].top.x
                    > self.edges[self.edges[result].next].top.x
                {
                    result = self.edges[horz].prev;
                }
            }
            while e != result {
                let next_e = self.edges[e].next;
                self.edges[e].next_in_lml = Some(next_e);
                let prev_e = self.edges[e].prev;
                if is_horizontal(&self.edges[e])
                    && e != e_start
                    && self.edges[e].bot.x != self.edges[prev_e].top.x
                {
                    self.reverse_horizontal(e);
                }
                e = next_e;
            }
            let prev_e = self.edges[e].prev;
            if is_horizontal(&self.edges[e])
                && e != e_start
                && self.edges[e].bot.x != self.edges[prev_e].top.x
            {
                self.reverse_horizontal(e);
            }
            result = self.edges[result].next;
        } else {
            while self.edges[result].top.y == self.edges[self.edges[result].prev].bot.y
                && self.edges[self.edges[result].prev].out_idx != SKIP
            {
                result = self.edges[result].prev;
            }
            if is_horizontal(&self.edges[result])
                && self.edges[self.edges[result].prev].out_idx != SKIP
            {
                let mut horz = result;
                while is_horizontal(&self.edges[self.edges[horz].next]) {
                    horz = self.edges[horz].next;
                }
                if self.edges[self.edges[horz].next].top.x
                    >= self.edges[self.edges[result].prev].top.x
                {
                    result = self.edges[horz].next;
                }
            }
            while e != result {
                let prev_e = self.edges[e].prev;
                self.edges[e].next_in_lml = Some(prev_e);
                let next_e = self.edges[e].next;
                if is_horizontal(&self.edges[e])
                    && e != e_start
                    && self.edges[e].bot.x != self.edges[next_e].top.x
                {
                    self.reverse_horizontal(e);
                }
                e = prev_e;
            }
            let next_e = self.edges[e].next;
            if is_horizontal(&self.edges[e])
                && e != e_start
                && self.edges[e].bot.x != self.edges[next_e].top.x
            {
                self.reverse_horizontal(e);
            }
            result = self.edges[result].prev;
        }

        result
    }

    fn reset(&mut self) {
        if self.minima_list.is_empty() {
            return;
        }
        sort_by(&mut self.minima_list, |lm1, lm2| lm1.y < lm2.y);

        for lm in &self.minima_list {
            if let Some(e) = lm.left_bound {
                self.edges[e].curr = self.edges[e].bot;
                self.edges[e].side = EdgeSide::Left;
                self.edges[e].out_idx = UNASSIGNED;
            }
            if let Some(e) = lm.right_bound {
                self.edges[e].curr = self.edges[e].bot;
                self.edges[e].side = EdgeSide::Right;
                self.edges[e].out_idx = UNASSIGNED;
            }
        }

        self.scanbeam.clear();
        self.maxima.clear();
        self.active_edges = None;
        self.sorted_edges = None;
        for lm in self.minima_list.iter().rev() {
            self.scanbeam.push(lm.y);
        }
    }

    // -------------------------------------------------------------------------
    // Sweep-line execution
    // -------------------------------------------------------------------------

    fn execute_internal(&mut self) -> bool {
        self.reset();
        let mut succeeded = true;
        if !self.minima_list.is_empty() {
            if let Some(mut bot_y) = self.scanbeam.pop() {
                while self.scanbeam.peek().copied() == Some(bot_y) {
                    self.scanbeam.pop();
                }
                loop {
                    self.insert_local_minima_into_ael(bot_y);
                    self.process_horizontals();
                    self.ghost_joins.clear();
                    let Some(top_y) = self.scanbeam.pop() else {
                        break;
                    };
                    while self.scanbeam.peek().copied() == Some(top_y) {
                        self.scanbeam.pop();
                    }
                    if !self.process_intersections(top_y) {
                        succeeded = false;
                        break;
                    }
                    self.process_edges_at_top_of_scanbeam(top_y);
                    bot_y = top_y;
                    if self.scanbeam.is_empty() && self.minima_list.is_empty() {
                        break;
                    }
                }
            }
        }

        if succeeded {
            for idx in 0..self.poly_outs.len() {
                if let Some(pts) = self.poly_outs[idx].pts {
                    if !self.poly_outs[idx].is_open
                        && ((self.poly_outs[idx].is_hole ^ self.reverse_output)
                            == (self.area_out_pt(pts) > 0.0))
                    {
                        self.reverse_poly_pt_links(pts);
                    }
                }
            }

            self.join_common_edges();

            for idx in 0..self.poly_outs.len() {
                if self.poly_outs[idx].pts.is_some() {
                    if self.poly_outs[idx].is_open {
                        self.fixup_out_polyline(idx);
                    } else {
                        self.fixup_out_polygon(idx);
                    }
                }
            }

            if self.strict_simple {
                self.do_simple_polygons();
            }
        }

        self.joins.clear();
        self.ghost_joins.clear();
        succeeded
    }

    fn allocate_out_pt(&mut self) -> usize {
        if let Some(idx) = self.out_pts_free {
            self.out_pts_free = self.out_pts[idx].next_free;
            idx
        } else {
            let idx = self.out_pts.len();
            self.out_pts.push(OutPt::default());
            idx
        }
    }

    fn dispose_out_pt(&mut self, idx: usize) {
        self.out_pts[idx].next_free = self.out_pts_free;
        self.out_pts_free = Some(idx);
    }

    fn dispose_out_pts(&mut self, pp: usize) {
        let mut cur = pp;
        loop {
            let next = self.out_pts[cur].next;
            self.dispose_out_pt(cur);
            cur = next;
            if cur == pp {
                break;
            }
        }
    }

    fn dispose_all_out_recs(&mut self) {
        self.out_pts.clear();
        self.out_pts_free = None;
        self.poly_outs.clear();
    }

    fn area_out_pt(&self, start_op: usize) -> f64 {
        let mut op = start_op;
        let mut a = 0.0;
        loop {
            let prev = self.out_pts[op].prev;
            a += f64::from(self.out_pts[prev].pt.x + self.out_pts[op].pt.x)
                * f64::from(self.out_pts[prev].pt.y - self.out_pts[op].pt.y);
            op = self.out_pts[op].next;
            if op == start_op {
                break;
            }
        }
        a * 0.5
    }

    fn reverse_poly_pt_links(&mut self, pp: usize) {
        let mut pp1 = pp;
        loop {
            let pp2 = self.out_pts[pp1].next;
            self.out_pts[pp1].next = self.out_pts[pp1].prev;
            self.out_pts[pp1].prev = pp2;
            pp1 = pp2;
            if pp1 == pp {
                break;
            }
        }
    }

    fn is_even_odd_fill_type(&self, edge: usize) -> bool {
        if self.edges[edge].poly_typ == PolyType::Subject {
            self.subj_fill_type == PolyFillType::EvenOdd
        } else {
            self.clip_fill_type == PolyFillType::EvenOdd
        }
    }

    fn is_even_odd_alt_fill_type(&self, edge: usize) -> bool {
        if self.edges[edge].poly_typ == PolyType::Subject {
            self.clip_fill_type == PolyFillType::EvenOdd
        } else {
            self.subj_fill_type == PolyFillType::EvenOdd
        }
    }

    fn set_winding_count(&mut self, edge: usize) {
        let mut e_opt = self.edges[edge].prev_in_ael;
        while let Some(e) = e_opt {
            if self.edges[e].poly_typ == self.edges[edge].poly_typ && self.edges[e].wind_delta != 0
            {
                break;
            }
            e_opt = self.edges[e].prev_in_ael;
        }

        let mut scan_e = if let Some(e) = e_opt {
            if self.edges[edge].wind_delta == 0 && self.clip_type != ClipType::Union {
                self.edges[edge].wind_cnt = 1;
                self.edges[edge].wind_cnt2 = self.edges[e].wind_cnt2;
                self.edges[e].next_in_ael
            } else if self.is_even_odd_fill_type(edge) {
                if self.edges[edge].wind_delta == 0 {
                    let mut inside = true;
                    let mut e2_opt = self.edges[e].prev_in_ael;
                    while let Some(e2) = e2_opt {
                        if self.edges[e2].poly_typ == self.edges[e].poly_typ
                            && self.edges[e2].wind_delta != 0
                        {
                            inside = !inside;
                        }
                        e2_opt = self.edges[e2].prev_in_ael;
                    }
                    self.edges[edge].wind_cnt = i32::from(!inside);
                } else {
                    self.edges[edge].wind_cnt = self.edges[edge].wind_delta;
                }
                self.edges[edge].wind_cnt2 = self.edges[e].wind_cnt2;
                self.edges[e].next_in_ael
            } else {
                let e_wc = self.edges[e].wind_cnt;
                let e_wd = self.edges[e].wind_delta;
                let edge_wd = self.edges[edge].wind_delta;
                self.edges[edge].wind_cnt = if e_wc * e_wd < 0 {
                    if e_wc.abs() > 1 {
                        if e_wd * edge_wd < 0 {
                            e_wc
                        } else {
                            e_wc + edge_wd
                        }
                    } else if edge_wd == 0 {
                        1
                    } else {
                        edge_wd
                    }
                } else if edge_wd == 0 {
                    if e_wc < 0 { e_wc - 1 } else { e_wc + 1 }
                } else if e_wd * edge_wd < 0 {
                    e_wc
                } else {
                    e_wc + edge_wd
                };
                self.edges[edge].wind_cnt2 = self.edges[e].wind_cnt2;
                self.edges[e].next_in_ael
            }
        } else {
            if self.edges[edge].wind_delta == 0 {
                let pft = if self.edges[edge].poly_typ == PolyType::Subject {
                    self.subj_fill_type
                } else {
                    self.clip_fill_type
                };
                self.edges[edge].wind_cnt = if pft == PolyFillType::Negative { -1 } else { 1 };
            } else {
                self.edges[edge].wind_cnt = self.edges[edge].wind_delta;
            }
            self.edges[edge].wind_cnt2 = 0;
            self.active_edges
        };

        if self.is_even_odd_alt_fill_type(edge) {
            while let Some(cur) = scan_e {
                if cur == edge {
                    break;
                }
                if self.edges[cur].wind_delta != 0 {
                    self.edges[edge].wind_cnt2 = i32::from(self.edges[edge].wind_cnt2 == 0);
                }
                scan_e = self.edges[cur].next_in_ael;
            }
        } else {
            while let Some(cur) = scan_e {
                if cur == edge {
                    break;
                }
                self.edges[edge].wind_cnt2 += self.edges[cur].wind_delta;
                scan_e = self.edges[cur].next_in_ael;
            }
        }
    }

    fn is_contributing(&self, edge: usize) -> bool {
        let (pft, pft2) = if self.edges[edge].poly_typ == PolyType::Subject {
            (self.subj_fill_type, self.clip_fill_type)
        } else {
            (self.clip_fill_type, self.subj_fill_type)
        };

        let e = &self.edges[edge];
        match pft {
            PolyFillType::EvenOdd => {
                if e.wind_delta == 0 && e.wind_cnt != 1 {
                    return false;
                }
            }
            PolyFillType::NonZero => {
                if e.wind_cnt.abs() != 1 {
                    return false;
                }
            }
            PolyFillType::Positive => {
                if e.wind_cnt != 1 {
                    return false;
                }
            }
            PolyFillType::Negative => {
                if e.wind_cnt != -1 {
                    return false;
                }
            }
        }

        match self.clip_type {
            ClipType::Intersection => match pft2 {
                PolyFillType::EvenOdd | PolyFillType::NonZero => e.wind_cnt2 != 0,
                PolyFillType::Positive => e.wind_cnt2 > 0,
                PolyFillType::Negative => e.wind_cnt2 < 0,
            },
            ClipType::Union => match pft2 {
                PolyFillType::EvenOdd | PolyFillType::NonZero => e.wind_cnt2 == 0,
                PolyFillType::Positive => e.wind_cnt2 <= 0,
                PolyFillType::Negative => e.wind_cnt2 >= 0,
            },
            ClipType::Difference => {
                if e.poly_typ == PolyType::Subject {
                    match pft2 {
                        PolyFillType::EvenOdd | PolyFillType::NonZero => e.wind_cnt2 == 0,
                        PolyFillType::Positive => e.wind_cnt2 <= 0,
                        PolyFillType::Negative => e.wind_cnt2 >= 0,
                    }
                } else {
                    match pft2 {
                        PolyFillType::EvenOdd | PolyFillType::NonZero => e.wind_cnt2 != 0,
                        PolyFillType::Positive => e.wind_cnt2 > 0,
                        PolyFillType::Negative => e.wind_cnt2 < 0,
                    }
                }
            }
            ClipType::Xor => {
                if e.wind_delta == 0 {
                    match pft2 {
                        PolyFillType::EvenOdd | PolyFillType::NonZero => e.wind_cnt2 == 0,
                        PolyFillType::Positive => e.wind_cnt2 <= 0,
                        PolyFillType::Negative => e.wind_cnt2 >= 0,
                    }
                } else {
                    true
                }
            }
        }
    }

    fn add_local_min_poly(&mut self, e1: usize, e2: usize, pt: IntPoint) -> usize {
        let (result, e, prev_e_opt) =
            if is_horizontal(&self.edges[e2]) || self.edges[e1].dx > self.edges[e2].dx {
                let res = self.add_out_pt(e1, pt);
                self.edges[e2].out_idx = self.edges[e1].out_idx;
                self.edges[e1].side = EdgeSide::Left;
                self.edges[e2].side = EdgeSide::Right;
                let prev = if self.edges[e1].prev_in_ael == Some(e2) {
                    self.edges[e2].prev_in_ael
                } else {
                    self.edges[e1].prev_in_ael
                };
                (res, e1, prev)
            } else {
                let res = self.add_out_pt(e2, pt);
                self.edges[e1].out_idx = self.edges[e2].out_idx;
                self.edges[e1].side = EdgeSide::Right;
                self.edges[e2].side = EdgeSide::Left;
                let prev = if self.edges[e2].prev_in_ael == Some(e1) {
                    self.edges[e1].prev_in_ael
                } else {
                    self.edges[e2].prev_in_ael
                };
                (res, e2, prev)
            };

        if let Some(prev_e) = prev_e_opt {
            if self.edges[prev_e].out_idx >= 0
                && self.edges[prev_e].top.y < pt.y
                && self.edges[e].top.y < pt.y
            {
                let x_prev = top_x(&self.edges[prev_e], pt.y);
                let x_e = top_x(&self.edges[e], pt.y);
                if x_prev == x_e
                    && self.edges[e].wind_delta != 0
                    && self.edges[prev_e].wind_delta != 0
                    && slopes_equal_4(
                        IntPoint::new(x_prev, pt.y),
                        self.edges[prev_e].top,
                        IntPoint::new(x_e, pt.y),
                        self.edges[e].top,
                    )
                {
                    let out_pt = self.add_out_pt(prev_e, pt);
                    self.joins.push(Join {
                        out_pt1: result,
                        out_pt2: Some(out_pt),
                        off_pt: self.edges[e].top,
                    });
                }
            }
        }
        result
    }

    fn add_local_max_poly(&mut self, e1: usize, e2: usize, pt: IntPoint) {
        self.add_out_pt(e1, pt);
        if self.edges[e2].wind_delta == 0 {
            self.add_out_pt(e2, pt);
        }
        if self.edges[e1].out_idx == self.edges[e2].out_idx {
            self.edges[e1].out_idx = UNASSIGNED;
            self.edges[e2].out_idx = UNASSIGNED;
        } else if self.edges[e1].out_idx < self.edges[e2].out_idx {
            self.append_polygon(e1, e2);
        } else {
            self.append_polygon(e2, e1);
        }
    }

    fn add_edge_to_sel(&mut self, edge: usize) {
        if let Some(head) = self.sorted_edges {
            self.edges[edge].next_in_sel = Some(head);
            self.edges[edge].prev_in_sel = None;
            self.edges[head].prev_in_sel = Some(edge);
            self.sorted_edges = Some(edge);
        } else {
            self.sorted_edges = Some(edge);
            self.edges[edge].prev_in_sel = None;
            self.edges[edge].next_in_sel = None;
        }
    }

    fn copy_ael_to_sel(&mut self) {
        let mut e_opt = self.active_edges;
        self.sorted_edges = e_opt;
        while let Some(e) = e_opt {
            self.edges[e].prev_in_sel = self.edges[e].prev_in_ael;
            self.edges[e].next_in_sel = self.edges[e].next_in_ael;
            e_opt = self.edges[e].next_in_ael;
        }
    }

    fn insert_local_minima_into_ael(&mut self, bot_y: Coord) {
        while let Some(lm) = self.minima_list.last().copied() {
            if lm.y != bot_y {
                break;
            }
            self.minima_list.pop();
            let lb_opt = lm.left_bound;
            let rb_opt = lm.right_bound;

            let op1 = match (lb_opt, rb_opt) {
                (None, Some(rb)) => {
                    self.insert_edge_into_ael(rb, None);
                    self.set_winding_count(rb);
                    if self.is_contributing(rb) {
                        Some(self.add_out_pt(rb, self.edges[rb].bot))
                    } else {
                        None
                    }
                }
                (Some(lb), None) => {
                    self.insert_edge_into_ael(lb, None);
                    self.set_winding_count(lb);
                    let op = if self.is_contributing(lb) {
                        Some(self.add_out_pt(lb, self.edges[lb].bot))
                    } else {
                        None
                    };
                    self.scanbeam.push(self.edges[lb].top.y);
                    op
                }
                (Some(lb), Some(rb)) => {
                    self.insert_edge_into_ael(lb, None);
                    self.insert_edge_into_ael(rb, Some(lb));
                    self.set_winding_count(lb);
                    self.edges[rb].wind_cnt = self.edges[lb].wind_cnt;
                    self.edges[rb].wind_cnt2 = self.edges[lb].wind_cnt2;
                    let op = if self.is_contributing(lb) {
                        Some(self.add_local_min_poly(lb, rb, self.edges[lb].bot))
                    } else {
                        None
                    };
                    self.scanbeam.push(self.edges[lb].top.y);
                    op
                }
                (None, None) => None,
            };

            if let Some(rb) = rb_opt {
                if is_horizontal(&self.edges[rb]) {
                    self.add_edge_to_sel(rb);
                    if let Some(next_lml) = self.edges[rb].next_in_lml {
                        self.scanbeam.push(self.edges[next_lml].top.y);
                    }
                } else {
                    self.scanbeam.push(self.edges[rb].top.y);
                }
            }

            let (Some(lb), Some(rb)) = (lb_opt, rb_opt) else {
                continue;
            };

            if let Some(op1_idx) = op1 {
                if is_horizontal(&self.edges[rb])
                    && !self.ghost_joins.is_empty()
                    && self.edges[rb].wind_delta != 0
                {
                    let rb_bot_x = self.edges[rb].bot.x;
                    let rb_top_x = self.edges[rb].top.x;
                    for jr in &self.ghost_joins {
                        if horz_segments_overlap(
                            self.out_pts[jr.out_pt1].pt.x,
                            jr.off_pt.x,
                            rb_bot_x,
                            rb_top_x,
                        ) {
                            self.joins.push(Join {
                                out_pt1: jr.out_pt1,
                                out_pt2: Some(op1_idx),
                                off_pt: jr.off_pt,
                            });
                        }
                    }
                }
            }

            if self.edges[lb].out_idx >= 0 {
                if let Some(prev_ael) = self.edges[lb].prev_in_ael {
                    if self.edges[prev_ael].curr.x == self.edges[lb].bot.x
                        && self.edges[prev_ael].out_idx >= 0
                        && slopes_equal_4(
                            self.edges[prev_ael].bot,
                            self.edges[prev_ael].top,
                            self.edges[lb].curr,
                            self.edges[lb].top,
                        )
                        && self.edges[lb].wind_delta != 0
                        && self.edges[prev_ael].wind_delta != 0
                    {
                        let op2 = self.add_out_pt(prev_ael, self.edges[lb].bot);
                        if let Some(op1_idx) = op1 {
                            self.joins.push(Join {
                                out_pt1: op1_idx,
                                out_pt2: Some(op2),
                                off_pt: self.edges[lb].top,
                            });
                        }
                    }
                }
            }

            if self.edges[lb].next_in_ael != Some(rb) {
                if self.edges[rb].out_idx >= 0 {
                    if let Some(prev_ael) = self.edges[rb].prev_in_ael {
                        if self.edges[prev_ael].out_idx >= 0
                            && slopes_equal_4(
                                self.edges[prev_ael].curr,
                                self.edges[prev_ael].top,
                                self.edges[rb].curr,
                                self.edges[rb].top,
                            )
                            && self.edges[rb].wind_delta != 0
                            && self.edges[prev_ael].wind_delta != 0
                        {
                            let op2 = self.add_out_pt(prev_ael, self.edges[rb].bot);
                            if let Some(op1_idx) = op1 {
                                self.joins.push(Join {
                                    out_pt1: op1_idx,
                                    out_pt2: Some(op2),
                                    off_pt: self.edges[rb].top,
                                });
                            }
                        }
                    }
                }

                let mut e_opt = self.edges[lb].next_in_ael;
                while let Some(e) = e_opt {
                    if e == rb {
                        break;
                    }
                    let lb_curr = self.edges[lb].curr;
                    self.intersect_edges(rb, e, lb_curr);
                    e_opt = self.edges[e].next_in_ael;
                }
            }
        }
    }

    fn delete_from_ael(&mut self, e: usize) {
        let ael_prev = self.edges[e].prev_in_ael;
        let ael_next = self.edges[e].next_in_ael;
        if ael_prev.is_none() && ael_next.is_none() && self.active_edges != Some(e) {
            return;
        }
        if let Some(prev) = ael_prev {
            self.edges[prev].next_in_ael = ael_next;
        } else {
            self.active_edges = ael_next;
        }
        if let Some(next) = ael_next {
            self.edges[next].prev_in_ael = ael_prev;
        }
        self.edges[e].next_in_ael = None;
        self.edges[e].prev_in_ael = None;
    }

    fn delete_from_sel(&mut self, e: usize) {
        let sel_prev = self.edges[e].prev_in_sel;
        let sel_next = self.edges[e].next_in_sel;
        if sel_prev.is_none() && sel_next.is_none() && self.sorted_edges != Some(e) {
            return;
        }
        if let Some(prev) = sel_prev {
            self.edges[prev].next_in_sel = sel_next;
        } else {
            self.sorted_edges = sel_next;
        }
        if let Some(next) = sel_next {
            self.edges[next].prev_in_sel = sel_prev;
        }
        self.edges[e].next_in_sel = None;
        self.edges[e].prev_in_sel = None;
    }

    fn set_z(&mut self, pt: &mut IntPoint, e1: usize, e2: usize) {
        if pt.z != 0 {
            return;
        }
        let Some(z_fill) = self.z_fill.as_mut() else {
            return;
        };
        let e1_bot = self.edges[e1].bot;
        let e1_top = self.edges[e1].top;
        let e2_bot = self.edges[e2].bot;
        let e2_top = self.edges[e2].top;
        if pt.eq_xy(e1_bot) {
            pt.z = e1_bot.z;
        } else if pt.eq_xy(e1_top) {
            pt.z = e1_top.z;
        } else if pt.eq_xy(e2_bot) {
            pt.z = e2_bot.z;
        } else if pt.eq_xy(e2_top) {
            pt.z = e2_top.z;
        } else {
            z_fill(e1_bot, e1_top, e2_bot, e2_top, pt);
        }
    }

    fn intersect_edges(&mut self, e1: usize, e2: usize, mut pt: IntPoint) {
        let e1_contributing = self.edges[e1].out_idx >= 0;
        let e2_contributing = self.edges[e2].out_idx >= 0;

        self.set_z(&mut pt, e1, e2);

        if self.edges[e1].wind_delta == 0 || self.edges[e2].wind_delta == 0 {
            if self.edges[e1].wind_delta == 0 && self.edges[e2].wind_delta == 0 {
                return;
            }
            if self.edges[e1].poly_typ == self.edges[e2].poly_typ
                && self.edges[e1].wind_delta != self.edges[e2].wind_delta
                && self.clip_type == ClipType::Union
            {
                if self.edges[e1].wind_delta == 0 {
                    if e2_contributing {
                        self.add_out_pt(e1, pt);
                        if e1_contributing {
                            self.edges[e1].out_idx = UNASSIGNED;
                        }
                    }
                } else if e1_contributing {
                    self.add_out_pt(e2, pt);
                    if e2_contributing {
                        self.edges[e2].out_idx = UNASSIGNED;
                    }
                }
            } else if self.edges[e1].poly_typ != self.edges[e2].poly_typ {
                if self.edges[e1].wind_delta == 0
                    && self.edges[e2].wind_cnt.abs() == 1
                    && (self.clip_type != ClipType::Union || self.edges[e2].wind_cnt2 == 0)
                {
                    self.add_out_pt(e1, pt);
                    if e1_contributing {
                        self.edges[e1].out_idx = UNASSIGNED;
                    }
                } else if self.edges[e2].wind_delta == 0
                    && self.edges[e1].wind_cnt.abs() == 1
                    && (self.clip_type != ClipType::Union || self.edges[e1].wind_cnt2 == 0)
                {
                    self.add_out_pt(e2, pt);
                    if e2_contributing {
                        self.edges[e2].out_idx = UNASSIGNED;
                    }
                }
            }
            return;
        }

        if self.edges[e1].poly_typ == self.edges[e2].poly_typ {
            if self.is_even_odd_fill_type(e1) {
                let old = self.edges[e1].wind_cnt;
                self.edges[e1].wind_cnt = self.edges[e2].wind_cnt;
                self.edges[e2].wind_cnt = old;
            } else {
                let e1_wd = self.edges[e1].wind_delta;
                let e2_wd = self.edges[e2].wind_delta;
                if self.edges[e1].wind_cnt + e2_wd == 0 {
                    self.edges[e1].wind_cnt = -self.edges[e1].wind_cnt;
                } else {
                    self.edges[e1].wind_cnt += e2_wd;
                }
                if self.edges[e2].wind_cnt - e1_wd == 0 {
                    self.edges[e2].wind_cnt = -self.edges[e2].wind_cnt;
                } else {
                    self.edges[e2].wind_cnt -= e1_wd;
                }
            }
        } else {
            let e2_wd = self.edges[e2].wind_delta;
            if !self.is_even_odd_fill_type(e2) {
                self.edges[e1].wind_cnt2 += e2_wd;
            } else {
                self.edges[e1].wind_cnt2 = i32::from(self.edges[e1].wind_cnt2 == 0);
            }
            let e1_wd = self.edges[e1].wind_delta;
            if !self.is_even_odd_fill_type(e1) {
                self.edges[e2].wind_cnt2 -= e1_wd;
            } else {
                self.edges[e2].wind_cnt2 = i32::from(self.edges[e2].wind_cnt2 == 0);
            }
        }

        let (e1_fill_type, e1_fill_type2) = if self.edges[e1].poly_typ == PolyType::Subject {
            (self.subj_fill_type, self.clip_fill_type)
        } else {
            (self.clip_fill_type, self.subj_fill_type)
        };
        let (e2_fill_type, e2_fill_type2) = if self.edges[e2].poly_typ == PolyType::Subject {
            (self.subj_fill_type, self.clip_fill_type)
        } else {
            (self.clip_fill_type, self.subj_fill_type)
        };

        let e1_wc = match e1_fill_type {
            PolyFillType::Positive => self.edges[e1].wind_cnt,
            PolyFillType::Negative => -self.edges[e1].wind_cnt,
            _ => self.edges[e1].wind_cnt.abs(),
        };
        let e2_wc = match e2_fill_type {
            PolyFillType::Positive => self.edges[e2].wind_cnt,
            PolyFillType::Negative => -self.edges[e2].wind_cnt,
            _ => self.edges[e2].wind_cnt.abs(),
        };

        if e1_contributing && e2_contributing {
            if (e1_wc != 0 && e1_wc != 1)
                || (e2_wc != 0 && e2_wc != 1)
                || (self.edges[e1].poly_typ != self.edges[e2].poly_typ
                    && self.clip_type != ClipType::Xor)
            {
                self.add_local_max_poly(e1, e2, pt);
            } else {
                self.add_out_pt(e1, pt);
                self.add_out_pt(e2, pt);
                self.swap_sides(e1, e2);
                self.swap_out_idxs(e1, e2);
            }
        } else if e1_contributing {
            if e2_wc == 0 || e2_wc == 1 {
                self.add_out_pt(e1, pt);
                self.swap_sides(e1, e2);
                self.swap_out_idxs(e1, e2);
            }
        } else if e2_contributing {
            if e1_wc == 0 || e1_wc == 1 {
                self.add_out_pt(e2, pt);
                self.swap_sides(e1, e2);
                self.swap_out_idxs(e1, e2);
            }
        } else if (e1_wc == 0 || e1_wc == 1) && (e2_wc == 0 || e2_wc == 1) {
            let e1_wc2 = match e1_fill_type2 {
                PolyFillType::Positive => self.edges[e1].wind_cnt2,
                PolyFillType::Negative => -self.edges[e1].wind_cnt2,
                _ => self.edges[e1].wind_cnt2.abs(),
            };
            let e2_wc2 = match e2_fill_type2 {
                PolyFillType::Positive => self.edges[e2].wind_cnt2,
                PolyFillType::Negative => -self.edges[e2].wind_cnt2,
                _ => self.edges[e2].wind_cnt2.abs(),
            };

            if self.edges[e1].poly_typ != self.edges[e2].poly_typ {
                self.add_local_min_poly(e1, e2, pt);
            } else if e1_wc == 1 && e2_wc == 1 {
                match self.clip_type {
                    ClipType::Intersection => {
                        if e1_wc2 > 0 && e2_wc2 > 0 {
                            self.add_local_min_poly(e1, e2, pt);
                        }
                    }
                    ClipType::Union => {
                        if e1_wc2 <= 0 && e2_wc2 <= 0 {
                            self.add_local_min_poly(e1, e2, pt);
                        }
                    }
                    ClipType::Difference => {
                        if (self.edges[e1].poly_typ == PolyType::Clip && e1_wc2 > 0 && e2_wc2 > 0)
                            || (self.edges[e1].poly_typ == PolyType::Subject
                                && e1_wc2 <= 0
                                && e2_wc2 <= 0)
                        {
                            self.add_local_min_poly(e1, e2, pt);
                        }
                    }
                    ClipType::Xor => {
                        self.add_local_min_poly(e1, e2, pt);
                    }
                }
            } else {
                self.swap_sides(e1, e2);
            }
        }
    }

    #[inline]
    fn swap_sides(&mut self, e1: usize, e2: usize) {
        let s = self.edges[e1].side;
        self.edges[e1].side = self.edges[e2].side;
        self.edges[e2].side = s;
    }

    #[inline]
    fn swap_out_idxs(&mut self, e1: usize, e2: usize) {
        let idx = self.edges[e1].out_idx;
        self.edges[e1].out_idx = self.edges[e2].out_idx;
        self.edges[e2].out_idx = idx;
    }

    fn set_hole_state(&mut self, e: usize, outrec_idx: usize) {
        let mut e2_opt = self.edges[e].prev_in_ael;
        let mut e_tmp: Option<usize> = None;
        while let Some(e2) = e2_opt {
            if self.edges[e2].out_idx >= 0 && self.edges[e2].wind_delta != 0 {
                if let Some(tmp) = e_tmp {
                    if self.edges[tmp].out_idx == self.edges[e2].out_idx {
                        e_tmp = None;
                    }
                } else {
                    e_tmp = Some(e2);
                }
            }
            e2_opt = self.edges[e2].prev_in_ael;
        }
        if let Some(tmp) = e_tmp {
            let fl_idx = self.edges[tmp].out_idx as usize;
            self.poly_outs[outrec_idx].first_left = Some(fl_idx);
            self.poly_outs[outrec_idx].is_hole = !self.poly_outs[fl_idx].is_hole;
        } else {
            self.poly_outs[outrec_idx].first_left = None;
            self.poly_outs[outrec_idx].is_hole = false;
        }
    }

    fn first_is_bottom_pt(&self, btm_pt1: usize, btm_pt2: usize) -> bool {
        let mut p = self.out_pts[btm_pt1].prev;
        while self.out_pts[p].pt.eq_xy(self.out_pts[btm_pt1].pt) && p != btm_pt1 {
            p = self.out_pts[p].prev;
        }
        let dx1p = get_dx(self.out_pts[btm_pt1].pt, self.out_pts[p].pt).abs();
        p = self.out_pts[btm_pt1].next;
        while self.out_pts[p].pt.eq_xy(self.out_pts[btm_pt1].pt) && p != btm_pt1 {
            p = self.out_pts[p].next;
        }
        let dx1n = get_dx(self.out_pts[btm_pt1].pt, self.out_pts[p].pt).abs();

        p = self.out_pts[btm_pt2].prev;
        while self.out_pts[p].pt.eq_xy(self.out_pts[btm_pt2].pt) && p != btm_pt2 {
            p = self.out_pts[p].prev;
        }
        let dx2p = get_dx(self.out_pts[btm_pt2].pt, self.out_pts[p].pt).abs();
        p = self.out_pts[btm_pt2].next;
        while self.out_pts[p].pt.eq_xy(self.out_pts[btm_pt2].pt) && p != btm_pt2 {
            p = self.out_pts[p].next;
        }
        let dx2n = get_dx(self.out_pts[btm_pt2].pt, self.out_pts[p].pt).abs();

        #[allow(clippy::float_cmp)]
        if dx1p.max(dx1n) == dx2p.max(dx2n) && dx1p.min(dx1n) == dx2p.min(dx2n) {
            self.area_out_pt(btm_pt1) > 0.0
        } else {
            (dx1p >= dx2p && dx1p >= dx2n) || (dx1n >= dx2p && dx1n >= dx2n)
        }
    }

    fn get_bottom_pt(&self, mut pp: usize) -> usize {
        let mut dups: Option<usize> = None;
        let mut p = self.out_pts[pp].next;
        while p != pp {
            if self.out_pts[p].pt.y > self.out_pts[pp].pt.y {
                pp = p;
                dups = None;
            } else if self.out_pts[p].pt.y == self.out_pts[pp].pt.y
                && self.out_pts[p].pt.x <= self.out_pts[pp].pt.x
            {
                if self.out_pts[p].pt.x < self.out_pts[pp].pt.x {
                    dups = None;
                    pp = p;
                } else if self.out_pts[p].next != pp && self.out_pts[p].prev != pp {
                    dups = Some(p);
                }
            }
            p = self.out_pts[p].next;
        }
        if let Some(mut d) = dups {
            while d != p {
                if !self.first_is_bottom_pt(p, d) {
                    pp = d;
                }
                d = self.out_pts[d].next;
                while !self.out_pts[d].pt.eq_xy(self.out_pts[pp].pt) {
                    d = self.out_pts[d].next;
                }
            }
        }
        pp
    }

    fn get_lowermost_rec(&mut self, out_rec1: usize, out_rec2: usize) -> usize {
        if self.poly_outs[out_rec1].bottom_pt.is_none() {
            let pts = self.poly_outs[out_rec1].pts.expect("out_rec1 pts");
            self.poly_outs[out_rec1].bottom_pt = Some(self.get_bottom_pt(pts));
        }
        if self.poly_outs[out_rec2].bottom_pt.is_none() {
            let pts = self.poly_outs[out_rec2].pts.expect("out_rec2 pts");
            self.poly_outs[out_rec2].bottom_pt = Some(self.get_bottom_pt(pts));
        }
        let op1 = self.poly_outs[out_rec1].bottom_pt.expect("bottom_pt 1");
        let op2 = self.poly_outs[out_rec2].bottom_pt.expect("bottom_pt 2");
        let pt1 = self.out_pts[op1].pt;
        let pt2 = self.out_pts[op2].pt;
        if pt1.y > pt2.y {
            out_rec1
        } else if pt1.y < pt2.y {
            out_rec2
        } else if pt1.x < pt2.x {
            out_rec1
        } else if pt1.x > pt2.x {
            out_rec2
        } else if self.out_pts[op1].next == op1 {
            out_rec2
        } else if self.out_pts[op2].next == op2 {
            out_rec1
        } else if self.first_is_bottom_pt(op1, op2) {
            out_rec1
        } else {
            out_rec2
        }
    }

    fn out_rec1_right_of_out_rec2(&self, mut out_rec1: usize, out_rec2: usize) -> bool {
        while let Some(fl) = self.poly_outs[out_rec1].first_left {
            if fl == out_rec2 {
                return true;
            }
            out_rec1 = fl;
        }
        false
    }

    fn get_out_rec(&self, mut idx: usize) -> usize {
        while self.poly_outs[idx].idx != idx {
            idx = self.poly_outs[idx].idx;
        }
        idx
    }

    fn append_polygon(&mut self, e1: usize, e2: usize) {
        let out_rec1 = self.edges[e1].out_idx as usize;
        let out_rec2 = self.edges[e2].out_idx as usize;

        let hole_state_rec = if self.out_rec1_right_of_out_rec2(out_rec1, out_rec2) {
            out_rec2
        } else if self.out_rec1_right_of_out_rec2(out_rec2, out_rec1) {
            out_rec1
        } else {
            self.get_lowermost_rec(out_rec1, out_rec2)
        };

        let p1_lft = self.poly_outs[out_rec1].pts.expect("out_rec1 pts");
        let p1_rt = self.out_pts[p1_lft].prev;
        let p2_lft = self.poly_outs[out_rec2].pts.expect("out_rec2 pts");
        let p2_rt = self.out_pts[p2_lft].prev;

        if self.edges[e1].side == EdgeSide::Left {
            if self.edges[e2].side == EdgeSide::Left {
                self.reverse_poly_pt_links(p2_lft);
                self.out_pts[p2_lft].next = p1_lft;
                self.out_pts[p1_lft].prev = p2_lft;
                self.out_pts[p1_rt].next = p2_rt;
                self.out_pts[p2_rt].prev = p1_rt;
                self.poly_outs[out_rec1].pts = Some(p2_rt);
            } else {
                self.out_pts[p2_rt].next = p1_lft;
                self.out_pts[p1_lft].prev = p2_rt;
                self.out_pts[p2_lft].prev = p1_rt;
                self.out_pts[p1_rt].next = p2_lft;
                self.poly_outs[out_rec1].pts = Some(p2_lft);
            }
        } else if self.edges[e2].side == EdgeSide::Right {
            self.reverse_poly_pt_links(p2_lft);
            self.out_pts[p1_rt].next = p2_rt;
            self.out_pts[p2_rt].prev = p1_rt;
            self.out_pts[p2_lft].next = p1_lft;
            self.out_pts[p1_lft].prev = p2_lft;
        } else {
            self.out_pts[p1_rt].next = p2_lft;
            self.out_pts[p2_lft].prev = p1_rt;
            self.out_pts[p1_lft].prev = p2_rt;
            self.out_pts[p2_rt].next = p1_lft;
        }

        self.poly_outs[out_rec1].bottom_pt = None;
        if hole_state_rec == out_rec2 {
            if self.poly_outs[out_rec2].first_left != Some(out_rec1) {
                self.poly_outs[out_rec1].first_left = self.poly_outs[out_rec2].first_left;
            }
            self.poly_outs[out_rec1].is_hole = self.poly_outs[out_rec2].is_hole;
        }
        self.poly_outs[out_rec2].pts = None;
        self.poly_outs[out_rec2].bottom_pt = None;
        self.poly_outs[out_rec2].first_left = Some(out_rec1);

        let ok_idx = self.edges[e1].out_idx;
        let obsolete_idx = self.edges[e2].out_idx;

        self.edges[e1].out_idx = UNASSIGNED;
        self.edges[e2].out_idx = UNASSIGNED;

        let mut e_opt = self.active_edges;
        while let Some(e) = e_opt {
            if self.edges[e].out_idx == obsolete_idx {
                self.edges[e].out_idx = ok_idx;
                self.edges[e].side = self.edges[e1].side;
                break;
            }
            e_opt = self.edges[e].next_in_ael;
        }

        self.poly_outs[out_rec2].idx = self.poly_outs[out_rec1].idx;
    }

    fn create_out_rec(&mut self) -> usize {
        let idx = self.poly_outs.len();
        self.poly_outs.push(OutRec {
            idx,
            is_hole: false,
            is_open: false,
            first_left: None,
            pts: None,
            bottom_pt: None,
        });
        idx
    }

    fn add_out_pt(&mut self, e: usize, pt: IntPoint) -> usize {
        if self.edges[e].out_idx < 0 {
            let out_rec_idx = self.create_out_rec();
            self.poly_outs[out_rec_idx].is_open = self.edges[e].wind_delta == 0;
            let new_op = self.allocate_out_pt();
            self.poly_outs[out_rec_idx].pts = Some(new_op);
            self.out_pts[new_op].idx = out_rec_idx;
            self.out_pts[new_op].pt = pt;
            self.out_pts[new_op].next = new_op;
            self.out_pts[new_op].prev = new_op;
            if !self.poly_outs[out_rec_idx].is_open {
                self.set_hole_state(e, out_rec_idx);
            }
            self.edges[e].out_idx = out_rec_idx as isize;
            new_op
        } else {
            let out_rec_idx = self.edges[e].out_idx as usize;
            let op = self.poly_outs[out_rec_idx].pts.expect("out_rec pts");
            let to_front = self.edges[e].side == EdgeSide::Left;
            if to_front && pt.eq_xy(self.out_pts[op].pt) {
                return op;
            }
            let op_prev = self.out_pts[op].prev;
            if !to_front && pt.eq_xy(self.out_pts[op_prev].pt) {
                return op_prev;
            }

            let new_op = self.allocate_out_pt();
            self.out_pts[new_op].idx = out_rec_idx;
            self.out_pts[new_op].pt = pt;
            self.out_pts[new_op].next = op;
            self.out_pts[new_op].prev = op_prev;
            self.out_pts[op_prev].next = new_op;
            self.out_pts[op].prev = new_op;
            if to_front {
                self.poly_outs[out_rec_idx].pts = Some(new_op);
            }
            new_op
        }
    }

    fn get_last_out_pt(&self, e: usize) -> usize {
        let out_rec_idx = self.edges[e].out_idx as usize;
        let pts = self.poly_outs[out_rec_idx].pts.expect("out_rec pts");
        if self.edges[e].side == EdgeSide::Left {
            pts
        } else {
            self.out_pts[pts].prev
        }
    }

    fn process_horizontals(&mut self) {
        while let Some(horz_edge) = self.sorted_edges {
            self.delete_from_sel(horz_edge);
            self.process_horizontal(horz_edge);
        }
    }

    #[inline]
    fn is_maxima(&self, e: usize, y: Coord) -> bool {
        self.edges[e].top.y == y && self.edges[e].next_in_lml.is_none()
    }

    #[inline]
    fn is_intermediate(&self, e: usize, y: Coord) -> bool {
        self.edges[e].top.y == y && self.edges[e].next_in_lml.is_some()
    }

    fn get_maxima_pair(&self, e: usize) -> Option<usize> {
        let next = self.edges[e].next;
        if self.edges[next].top.eq_xy(self.edges[e].top) && self.edges[next].next_in_lml.is_none() {
            return Some(next);
        }
        let prev = self.edges[e].prev;
        if self.edges[prev].top.eq_xy(self.edges[e].top) && self.edges[prev].next_in_lml.is_none() {
            return Some(prev);
        }
        None
    }

    fn get_maxima_pair_ex(&self, e: usize) -> Option<usize> {
        let result = self.get_maxima_pair(e)?;
        if self.edges[result].out_idx == SKIP
            || (self.edges[result].next_in_ael == self.edges[result].prev_in_ael
                && !is_horizontal(&self.edges[result]))
        {
            None
        } else {
            Some(result)
        }
    }

    fn swap_positions_in_ael(&mut self, edge1: usize, edge2: usize) {
        if (self.edges[edge1].next_in_ael == self.edges[edge1].prev_in_ael
            && self.active_edges != Some(edge1))
            || (self.edges[edge2].next_in_ael == self.edges[edge2].prev_in_ael
                && self.active_edges != Some(edge2))
        {
            return;
        }

        if self.edges[edge1].next_in_ael == Some(edge2) {
            let next = self.edges[edge2].next_in_ael;
            if let Some(n) = next {
                self.edges[n].prev_in_ael = Some(edge1);
            }
            let prev = self.edges[edge1].prev_in_ael;
            if let Some(p) = prev {
                self.edges[p].next_in_ael = Some(edge2);
            }
            self.edges[edge2].prev_in_ael = prev;
            self.edges[edge2].next_in_ael = Some(edge1);
            self.edges[edge1].prev_in_ael = Some(edge2);
            self.edges[edge1].next_in_ael = next;
        } else if self.edges[edge2].next_in_ael == Some(edge1) {
            let next = self.edges[edge1].next_in_ael;
            if let Some(n) = next {
                self.edges[n].prev_in_ael = Some(edge2);
            }
            let prev = self.edges[edge2].prev_in_ael;
            if let Some(p) = prev {
                self.edges[p].next_in_ael = Some(edge1);
            }
            self.edges[edge1].prev_in_ael = prev;
            self.edges[edge1].next_in_ael = Some(edge2);
            self.edges[edge2].prev_in_ael = Some(edge1);
            self.edges[edge2].next_in_ael = next;
        } else {
            let next = self.edges[edge1].next_in_ael;
            let prev = self.edges[edge1].prev_in_ael;
            self.edges[edge1].next_in_ael = self.edges[edge2].next_in_ael;
            if let Some(n1) = self.edges[edge1].next_in_ael {
                self.edges[n1].prev_in_ael = Some(edge1);
            }
            self.edges[edge1].prev_in_ael = self.edges[edge2].prev_in_ael;
            if let Some(p1) = self.edges[edge1].prev_in_ael {
                self.edges[p1].next_in_ael = Some(edge1);
            }
            self.edges[edge2].next_in_ael = next;
            if let Some(n2) = next {
                self.edges[n2].prev_in_ael = Some(edge2);
            }
            self.edges[edge2].prev_in_ael = prev;
            if let Some(p2) = prev {
                self.edges[p2].next_in_ael = Some(edge2);
            }
        }

        if self.edges[edge1].prev_in_ael.is_none() {
            self.active_edges = Some(edge1);
        } else if self.edges[edge2].prev_in_ael.is_none() {
            self.active_edges = Some(edge2);
        }
    }

    fn swap_positions_in_sel(&mut self, edge1: usize, edge2: usize) {
        if self.edges[edge1].next_in_sel.is_none() && self.edges[edge1].prev_in_sel.is_none() {
            return;
        }
        if self.edges[edge2].next_in_sel.is_none() && self.edges[edge2].prev_in_sel.is_none() {
            return;
        }

        if self.edges[edge1].next_in_sel == Some(edge2) {
            let next = self.edges[edge2].next_in_sel;
            if let Some(n) = next {
                self.edges[n].prev_in_sel = Some(edge1);
            }
            let prev = self.edges[edge1].prev_in_sel;
            if let Some(p) = prev {
                self.edges[p].next_in_sel = Some(edge2);
            }
            self.edges[edge2].prev_in_sel = prev;
            self.edges[edge2].next_in_sel = Some(edge1);
            self.edges[edge1].prev_in_sel = Some(edge2);
            self.edges[edge1].next_in_sel = next;
        } else if self.edges[edge2].next_in_sel == Some(edge1) {
            let next = self.edges[edge1].next_in_sel;
            if let Some(n) = next {
                self.edges[n].prev_in_sel = Some(edge2);
            }
            let prev = self.edges[edge2].prev_in_sel;
            if let Some(p) = prev {
                self.edges[p].next_in_sel = Some(edge1);
            }
            self.edges[edge1].prev_in_sel = prev;
            self.edges[edge1].next_in_sel = Some(edge2);
            self.edges[edge2].prev_in_sel = Some(edge1);
            self.edges[edge2].next_in_sel = next;
        } else {
            let next = self.edges[edge1].next_in_sel;
            let prev = self.edges[edge1].prev_in_sel;
            self.edges[edge1].next_in_sel = self.edges[edge2].next_in_sel;
            if let Some(n1) = self.edges[edge1].next_in_sel {
                self.edges[n1].prev_in_sel = Some(edge1);
            }
            self.edges[edge1].prev_in_sel = self.edges[edge2].prev_in_sel;
            if let Some(p1) = self.edges[edge1].prev_in_sel {
                self.edges[p1].next_in_sel = Some(edge1);
            }
            self.edges[edge2].next_in_sel = next;
            if let Some(n2) = next {
                self.edges[n2].prev_in_sel = Some(edge2);
            }
            self.edges[edge2].prev_in_sel = prev;
            if let Some(p2) = prev {
                self.edges[p2].next_in_sel = Some(edge2);
            }
        }

        if self.edges[edge1].prev_in_sel.is_none() {
            self.sorted_edges = Some(edge1);
        } else if self.edges[edge2].prev_in_sel.is_none() {
            self.sorted_edges = Some(edge2);
        }
    }

    #[inline]
    fn get_horz_direction(&self, horz_edge: usize) -> (Direction, Coord, Coord) {
        let bot_x = self.edges[horz_edge].bot.x;
        let top_x = self.edges[horz_edge].top.x;
        if bot_x < top_x {
            (Direction::LeftToRight, bot_x, top_x)
        } else {
            (Direction::RightToLeft, top_x, bot_x)
        }
    }

    fn process_horizontal(&mut self, mut horz_edge: usize) {
        let (mut dir, mut horz_left, mut horz_right) = self.get_horz_direction(horz_edge);
        let is_open = self.edges[horz_edge].wind_delta == 0;

        let mut e_last_horz = horz_edge;
        while let Some(next_lml) = self.edges[e_last_horz].next_in_lml {
            if !is_horizontal(&self.edges[next_lml]) {
                break;
            }
            e_last_horz = next_lml;
        }
        let e_max_pair = if self.edges[e_last_horz].next_in_lml.is_none() {
            self.get_maxima_pair(e_last_horz)
        } else {
            None
        };

        let mut max_idx = 0usize;
        let mut max_end = 0usize;
        if !self.maxima.is_empty() {
            if dir == Direction::LeftToRight {
                while max_idx < self.maxima.len()
                    && self.maxima[max_idx] <= self.edges[horz_edge].bot.x
                {
                    max_idx += 1;
                }
                max_end = if max_idx < self.maxima.len()
                    && self.maxima[max_idx] < self.edges[e_last_horz].top.x
                {
                    self.maxima.len()
                } else {
                    max_idx
                };
            } else {
                max_idx = self.maxima.len();
                while max_idx > 0 && self.maxima[max_idx - 1] > self.edges[horz_edge].bot.x {
                    max_idx -= 1;
                }
                if max_idx > 0 && self.maxima[max_idx - 1] <= self.edges[e_last_horz].top.x {
                    max_idx = 0;
                }
            }
        }

        let mut op1: Option<usize> = None;

        loop {
            let is_last_horz = horz_edge == e_last_horz;
            let mut e_opt = if dir == Direction::LeftToRight {
                self.edges[horz_edge].next_in_ael
            } else {
                self.edges[horz_edge].prev_in_ael
            };

            while let Some(e) = e_opt {
                if !self.maxima.is_empty() {
                    if dir == Direction::LeftToRight {
                        while max_idx < max_end && self.maxima[max_idx] < self.edges[e].curr.x {
                            if self.edges[horz_edge].out_idx >= 0 && !is_open {
                                let y = self.edges[horz_edge].bot.y;
                                self.add_out_pt(horz_edge, IntPoint::new(self.maxima[max_idx], y));
                            }
                            max_idx += 1;
                        }
                    } else {
                        while max_idx > 0 && self.maxima[max_idx - 1] > self.edges[e].curr.x {
                            max_idx -= 1;
                            if self.edges[horz_edge].out_idx >= 0 && !is_open {
                                let y = self.edges[horz_edge].bot.y;
                                self.add_out_pt(horz_edge, IntPoint::new(self.maxima[max_idx], y));
                            }
                        }
                    }
                }

                if (dir == Direction::LeftToRight && self.edges[e].curr.x > horz_right)
                    || (dir == Direction::RightToLeft && self.edges[e].curr.x < horz_left)
                {
                    break;
                }

                if self.edges[e].curr.x == self.edges[horz_edge].top.x {
                    if let Some(next_lml) = self.edges[horz_edge].next_in_lml {
                        if self.edges[e].dx < self.edges[next_lml].dx {
                            break;
                        }
                    }
                }

                if self.edges[horz_edge].out_idx >= 0 && !is_open {
                    let mut e_curr = self.edges[e].curr;
                    if dir == Direction::LeftToRight {
                        self.set_z(&mut e_curr, horz_edge, e);
                    } else {
                        self.set_z(&mut e_curr, e, horz_edge);
                    }
                    self.edges[e].curr = e_curr;

                    let op = self.add_out_pt(horz_edge, e_curr);
                    op1 = Some(op);
                    let mut e_next_horz = self.sorted_edges;
                    while let Some(enh) = e_next_horz {
                        if self.edges[enh].out_idx >= 0
                            && horz_segments_overlap(
                                self.edges[horz_edge].bot.x,
                                self.edges[horz_edge].top.x,
                                self.edges[enh].bot.x,
                                self.edges[enh].top.x,
                            )
                        {
                            let op2 = self.get_last_out_pt(enh);
                            self.joins.push(Join {
                                out_pt1: op2,
                                out_pt2: Some(op),
                                off_pt: self.edges[enh].top,
                            });
                        }
                        e_next_horz = self.edges[enh].next_in_sel;
                    }
                    self.ghost_joins.push(Join {
                        out_pt1: op,
                        out_pt2: None,
                        off_pt: self.edges[horz_edge].bot,
                    });
                }

                if Some(e) == e_max_pair && is_last_horz {
                    if self.edges[horz_edge].out_idx >= 0 {
                        let top = self.edges[horz_edge].top;
                        self.add_local_max_poly(horz_edge, e, top);
                    }
                    self.delete_from_ael(horz_edge);
                    self.delete_from_ael(e);
                    return;
                }

                let pt = IntPoint::new(self.edges[e].curr.x, self.edges[horz_edge].curr.y);
                if dir == Direction::LeftToRight {
                    self.intersect_edges(horz_edge, e, pt);
                } else {
                    self.intersect_edges(e, horz_edge, pt);
                }
                let e_next = if dir == Direction::LeftToRight {
                    self.edges[e].next_in_ael
                } else {
                    self.edges[e].prev_in_ael
                };
                self.swap_positions_in_ael(horz_edge, e);
                e_opt = e_next;
            }

            let Some(next_lml) = self.edges[horz_edge].next_in_lml else {
                break;
            };
            if !is_horizontal(&self.edges[next_lml]) {
                break;
            }

            horz_edge = self.update_edge_into_ael(horz_edge);
            if self.edges[horz_edge].out_idx >= 0 {
                let bot = self.edges[horz_edge].bot;
                self.add_out_pt(horz_edge, bot);
            }
            (dir, horz_left, horz_right) = self.get_horz_direction(horz_edge);
        }

        if self.edges[horz_edge].out_idx >= 0 && op1.is_none() {
            let op = self.get_last_out_pt(horz_edge);
            let mut e_next_horz = self.sorted_edges;
            while let Some(enh) = e_next_horz {
                if self.edges[enh].out_idx >= 0
                    && horz_segments_overlap(
                        self.edges[horz_edge].bot.x,
                        self.edges[horz_edge].top.x,
                        self.edges[enh].bot.x,
                        self.edges[enh].top.x,
                    )
                {
                    let op2 = self.get_last_out_pt(enh);
                    self.joins.push(Join {
                        out_pt1: op2,
                        out_pt2: Some(op),
                        off_pt: self.edges[enh].top,
                    });
                }
                e_next_horz = self.edges[enh].next_in_sel;
            }
            self.ghost_joins.push(Join {
                out_pt1: op,
                out_pt2: None,
                off_pt: self.edges[horz_edge].top,
            });
        }

        if self.edges[horz_edge].next_in_lml.is_some() {
            if self.edges[horz_edge].out_idx >= 0 {
                let top = self.edges[horz_edge].top;
                let op1_idx = self.add_out_pt(horz_edge, top);
                horz_edge = self.update_edge_into_ael(horz_edge);
                if self.edges[horz_edge].wind_delta == 0 {
                    return;
                }
                let e_prev = self.edges[horz_edge].prev_in_ael;
                let e_next = self.edges[horz_edge].next_in_ael;
                if let Some(ep) = e_prev {
                    if self.edges[ep].curr.x == self.edges[horz_edge].bot.x
                        && self.edges[ep].curr.y == self.edges[horz_edge].bot.y
                        && self.edges[ep].wind_delta != 0
                        && self.edges[ep].out_idx >= 0
                        && self.edges[ep].curr.y > self.edges[ep].top.y
                        && slopes_equal_edges(&self.edges[horz_edge], &self.edges[ep])
                    {
                        let bot = self.edges[horz_edge].bot;
                        let op2 = self.add_out_pt(ep, bot);
                        self.joins.push(Join {
                            out_pt1: op1_idx,
                            out_pt2: Some(op2),
                            off_pt: self.edges[horz_edge].top,
                        });
                        return;
                    }
                }
                if let Some(en) = e_next {
                    if self.edges[en].curr.x == self.edges[horz_edge].bot.x
                        && self.edges[en].curr.y == self.edges[horz_edge].bot.y
                        && self.edges[en].wind_delta != 0
                        && self.edges[en].out_idx >= 0
                        && self.edges[en].curr.y > self.edges[en].top.y
                        && slopes_equal_edges(&self.edges[horz_edge], &self.edges[en])
                    {
                        let bot = self.edges[horz_edge].bot;
                        let op2 = self.add_out_pt(en, bot);
                        self.joins.push(Join {
                            out_pt1: op1_idx,
                            out_pt2: Some(op2),
                            off_pt: self.edges[horz_edge].top,
                        });
                    }
                }
            } else {
                self.update_edge_into_ael(horz_edge);
            }
        } else {
            if self.edges[horz_edge].out_idx >= 0 {
                let top = self.edges[horz_edge].top;
                self.add_out_pt(horz_edge, top);
            }
            self.delete_from_ael(horz_edge);
        }
    }

    fn update_edge_into_ael(&mut self, e: usize) -> usize {
        let next_lml = self.edges[e].next_in_lml.expect("next_in_lml must exist");
        self.edges[next_lml].out_idx = self.edges[e].out_idx;
        let ael_prev = self.edges[e].prev_in_ael;
        let ael_next = self.edges[e].next_in_ael;
        if let Some(p) = ael_prev {
            self.edges[p].next_in_ael = Some(next_lml);
        } else {
            self.active_edges = Some(next_lml);
        }
        if let Some(n) = ael_next {
            self.edges[n].prev_in_ael = Some(next_lml);
        }
        self.edges[next_lml].side = self.edges[e].side;
        self.edges[next_lml].wind_delta = self.edges[e].wind_delta;
        self.edges[next_lml].wind_cnt = self.edges[e].wind_cnt;
        self.edges[next_lml].wind_cnt2 = self.edges[e].wind_cnt2;
        self.edges[next_lml].curr = self.edges[next_lml].bot;
        self.edges[next_lml].prev_in_ael = ael_prev;
        self.edges[next_lml].next_in_ael = ael_next;
        if !is_horizontal(&self.edges[next_lml]) {
            self.scanbeam.push(self.edges[next_lml].top.y);
        }
        next_lml
    }

    fn process_intersections(&mut self, top_y: Coord) -> bool {
        if self.active_edges.is_none() {
            return true;
        }
        self.build_intersect_list(top_y);
        let il_size = self.intersect_list.len();
        if il_size == 0 {
            self.sorted_edges = None;
            return true;
        }
        if il_size == 1 || self.fixup_intersection_order() {
            let nodes = std::mem::take(&mut self.intersect_list);
            for inode in nodes {
                self.intersect_edges(inode.edge1, inode.edge2, inode.pt);
                self.swap_positions_in_ael(inode.edge1, inode.edge2);
            }
            self.sorted_edges = None;
            true
        } else {
            self.intersect_list.clear();
            self.sorted_edges = None;
            false
        }
    }

    fn build_intersect_list(&mut self, top_y: Coord) {
        if self.active_edges.is_none() {
            return;
        }
        let mut e_opt = self.active_edges;
        self.sorted_edges = e_opt;
        while let Some(e) = e_opt {
            self.edges[e].prev_in_sel = self.edges[e].prev_in_ael;
            self.edges[e].next_in_sel = self.edges[e].next_in_ael;
            self.edges[e].curr.x = top_x(&self.edges[e], top_y);
            e_opt = self.edges[e].next_in_ael;
        }

        loop {
            let mut is_modified = false;
            let mut e = self.sorted_edges.expect("sorted_edges");
            while let Some(e_next) = self.edges[e].next_in_sel {
                if self.edges[e].curr.x > self.edges[e_next].curr.x {
                    let mut pt = intersect_point(&self.edges[e], &self.edges[e_next]);
                    if pt.y < top_y {
                        pt = IntPoint::new(top_x(&self.edges[e], top_y), top_y);
                    }
                    self.intersect_list.push(IntersectNode {
                        edge1: e,
                        edge2: e_next,
                        pt,
                    });
                    self.swap_positions_in_sel(e, e_next);
                    is_modified = true;
                } else {
                    e = e_next;
                }
            }
            if let Some(prev) = self.edges[e].prev_in_sel {
                self.edges[prev].next_in_sel = None;
            } else {
                break;
            }
            if !is_modified {
                break;
            }
        }
        self.sorted_edges = None;
    }

    #[inline]
    fn edges_adjacent(&self, inode: &IntersectNode) -> bool {
        self.edges[inode.edge1].next_in_sel == Some(inode.edge2)
            || self.edges[inode.edge1].prev_in_sel == Some(inode.edge2)
    }

    fn fixup_intersection_order(&mut self) -> bool {
        self.copy_ael_to_sel();
        sort_by(&mut self.intersect_list, |node1, node2| {
            node2.pt.y < node1.pt.y
        });

        let cnt = self.intersect_list.len();
        for i in 0..cnt {
            if !self.edges_adjacent(&self.intersect_list[i]) {
                let mut j = i + 1;
                while j < cnt && !self.edges_adjacent(&self.intersect_list[j]) {
                    j += 1;
                }
                if j == cnt {
                    return false;
                }
                self.intersect_list.swap(i, j);
            }
            let e1 = self.intersect_list[i].edge1;
            let e2 = self.intersect_list[i].edge2;
            self.swap_positions_in_sel(e1, e2);
        }
        true
    }

    fn do_maxima(&mut self, e: usize) {
        let Some(e_max_pair) = self.get_maxima_pair_ex(e) else {
            if self.edges[e].out_idx >= 0 {
                let top = self.edges[e].top;
                self.add_out_pt(e, top);
            }
            self.delete_from_ael(e);
            return;
        };

        let mut e_next_opt = self.edges[e].next_in_ael;
        while let Some(e_next) = e_next_opt {
            if e_next == e_max_pair {
                break;
            }
            let top = self.edges[e].top;
            self.intersect_edges(e, e_next, top);
            self.swap_positions_in_ael(e, e_next);
            e_next_opt = self.edges[e].next_in_ael;
        }

        if self.edges[e].out_idx == UNASSIGNED && self.edges[e_max_pair].out_idx == UNASSIGNED {
            self.delete_from_ael(e);
            self.delete_from_ael(e_max_pair);
        } else if self.edges[e].out_idx >= 0 && self.edges[e_max_pair].out_idx >= 0 {
            let top = self.edges[e].top;
            self.add_local_max_poly(e, e_max_pair, top);
            self.delete_from_ael(e);
            self.delete_from_ael(e_max_pair);
        } else if self.edges[e].wind_delta == 0 {
            if self.edges[e].out_idx >= 0 {
                let top = self.edges[e].top;
                self.add_out_pt(e, top);
                self.edges[e].out_idx = UNASSIGNED;
            }
            self.delete_from_ael(e);
            if self.edges[e_max_pair].out_idx >= 0 {
                let top = self.edges[e].top;
                self.add_out_pt(e_max_pair, top);
                self.edges[e_max_pair].out_idx = UNASSIGNED;
            }
            self.delete_from_ael(e_max_pair);
        }
    }

    fn process_edges_at_top_of_scanbeam(&mut self, top_y: Coord) {
        let mut e_opt = self.active_edges;
        while let Some(mut e) = e_opt {
            let mut is_maxima_edge = self.is_maxima(e, top_y);
            if is_maxima_edge {
                if let Some(e_max_pair) = self.get_maxima_pair_ex(e) {
                    is_maxima_edge = !is_horizontal(&self.edges[e_max_pair]);
                }
            }

            if is_maxima_edge {
                if self.strict_simple {
                    self.maxima.push(self.edges[e].top.x);
                }
                let e_prev = self.edges[e].prev_in_ael;
                self.do_maxima(e);
                e_opt = if let Some(prev) = e_prev {
                    self.edges[prev].next_in_ael
                } else {
                    self.active_edges
                };
            } else {
                let is_inter_horz = self.is_intermediate(e, top_y)
                    && self.edges[e]
                        .next_in_lml
                        .is_some_and(|n| is_horizontal(&self.edges[n]));
                if is_inter_horz {
                    e = self.update_edge_into_ael(e);
                    if self.edges[e].out_idx >= 0 {
                        let bot = self.edges[e].bot;
                        self.add_out_pt(e, bot);
                    }
                    self.add_edge_to_sel(e);
                } else {
                    self.edges[e].curr.x = top_x(&self.edges[e], top_y);
                    self.edges[e].curr.y = top_y;
                    self.edges[e].curr.z = if top_y == self.edges[e].top.y {
                        self.edges[e].top.z
                    } else if top_y == self.edges[e].bot.y {
                        self.edges[e].bot.z
                    } else {
                        0
                    };
                }

                if self.strict_simple {
                    if let Some(e_prev) = self.edges[e].prev_in_ael {
                        if self.edges[e].out_idx >= 0
                            && self.edges[e].wind_delta != 0
                            && self.edges[e_prev].out_idx >= 0
                            && self.edges[e_prev].curr.x == self.edges[e].curr.x
                            && self.edges[e_prev].wind_delta != 0
                        {
                            let mut pt = self.edges[e].curr;
                            self.set_z(&mut pt, e_prev, e);
                            let op = self.add_out_pt(e_prev, pt);
                            let op2 = self.add_out_pt(e, pt);
                            self.joins.push(Join {
                                out_pt1: op,
                                out_pt2: Some(op2),
                                off_pt: pt,
                            });
                        }
                    }
                }

                e_opt = self.edges[e].next_in_ael;
            }
        }

        sort_by(&mut self.maxima, |a, b| a < b);
        self.process_horizontals();
        self.maxima.clear();

        e_opt = self.active_edges;
        while let Some(mut e) = e_opt {
            if self.is_intermediate(e, top_y) {
                let op = if self.edges[e].out_idx >= 0 {
                    let top = self.edges[e].top;
                    Some(self.add_out_pt(e, top))
                } else {
                    None
                };
                e = self.update_edge_into_ael(e);

                let e_prev = self.edges[e].prev_in_ael;
                let e_next = self.edges[e].next_in_ael;
                if let (Some(ep), Some(op_idx)) = (e_prev, op) {
                    if self.edges[ep].curr.x == self.edges[e].bot.x
                        && self.edges[ep].curr.y == self.edges[e].bot.y
                        && self.edges[ep].out_idx >= 0
                        && self.edges[ep].curr.y > self.edges[ep].top.y
                        && slopes_equal_4(
                            self.edges[e].curr,
                            self.edges[e].top,
                            self.edges[ep].curr,
                            self.edges[ep].top,
                        )
                        && self.edges[e].wind_delta != 0
                        && self.edges[ep].wind_delta != 0
                    {
                        let bot = self.edges[e].bot;
                        let op2 = self.add_out_pt(ep, bot);
                        self.joins.push(Join {
                            out_pt1: op_idx,
                            out_pt2: Some(op2),
                            off_pt: self.edges[e].top,
                        });
                    } else if let Some(en) = e_next {
                        if self.edges[en].curr.x == self.edges[e].bot.x
                            && self.edges[en].curr.y == self.edges[e].bot.y
                            && self.edges[en].out_idx >= 0
                            && self.edges[en].curr.y > self.edges[en].top.y
                            && slopes_equal_4(
                                self.edges[e].curr,
                                self.edges[e].top,
                                self.edges[en].curr,
                                self.edges[en].top,
                            )
                            && self.edges[e].wind_delta != 0
                            && self.edges[en].wind_delta != 0
                        {
                            let bot = self.edges[e].bot;
                            let op2 = self.add_out_pt(en, bot);
                            self.joins.push(Join {
                                out_pt1: op_idx,
                                out_pt2: Some(op2),
                                off_pt: self.edges[e].top,
                            });
                        }
                    }
                } else if let (Some(en), Some(op_idx)) = (e_next, op) {
                    if self.edges[en].curr.x == self.edges[e].bot.x
                        && self.edges[en].curr.y == self.edges[e].bot.y
                        && self.edges[en].out_idx >= 0
                        && self.edges[en].curr.y > self.edges[en].top.y
                        && slopes_equal_4(
                            self.edges[e].curr,
                            self.edges[e].top,
                            self.edges[en].curr,
                            self.edges[en].top,
                        )
                        && self.edges[e].wind_delta != 0
                        && self.edges[en].wind_delta != 0
                    {
                        let bot = self.edges[e].bot;
                        let op2 = self.add_out_pt(en, bot);
                        self.joins.push(Join {
                            out_pt1: op_idx,
                            out_pt2: Some(op2),
                            off_pt: self.edges[e].top,
                        });
                    }
                }
            }
            e_opt = self.edges[e].next_in_ael;
        }
    }

    fn e2_inserts_before_e1(&self, e1: usize, e2: usize) -> bool {
        if self.edges[e2].curr.x == self.edges[e1].curr.x {
            if self.edges[e2].top.y > self.edges[e1].top.y {
                self.edges[e2].top.x < top_x(&self.edges[e1], self.edges[e2].top.y)
            } else {
                self.edges[e1].top.x > top_x(&self.edges[e2], self.edges[e1].top.y)
            }
        } else {
            self.edges[e2].curr.x < self.edges[e1].curr.x
        }
    }

    fn insert_edge_into_ael(&mut self, edge: usize, start_edge: Option<usize>) {
        let Some(active) = self.active_edges else {
            self.edges[edge].prev_in_ael = None;
            self.edges[edge].next_in_ael = None;
            self.active_edges = Some(edge);
            return;
        };
        if start_edge.is_none() && self.e2_inserts_before_e1(active, edge) {
            self.edges[edge].prev_in_ael = None;
            self.edges[edge].next_in_ael = Some(active);
            self.edges[active].prev_in_ael = Some(edge);
            self.active_edges = Some(edge);
        } else {
            let mut se = start_edge.unwrap_or(active);
            while let Some(next) = self.edges[se].next_in_ael {
                if self.e2_inserts_before_e1(next, edge) {
                    break;
                }
                se = next;
            }
            let next = self.edges[se].next_in_ael;
            self.edges[edge].next_in_ael = next;
            if let Some(n) = next {
                self.edges[n].prev_in_ael = Some(edge);
            }
            self.edges[edge].prev_in_ael = Some(se);
            self.edges[se].next_in_ael = Some(edge);
        }
    }

    fn dup_out_pt(&mut self, out_pt: usize, insert_after: bool) -> usize {
        let result = self.allocate_out_pt();
        self.out_pts[result].pt = self.out_pts[out_pt].pt;
        self.out_pts[result].idx = self.out_pts[out_pt].idx;
        if insert_after {
            let next = self.out_pts[out_pt].next;
            self.out_pts[result].next = next;
            self.out_pts[result].prev = out_pt;
            self.out_pts[next].prev = result;
            self.out_pts[out_pt].next = result;
        } else {
            let prev = self.out_pts[out_pt].prev;
            self.out_pts[result].prev = prev;
            self.out_pts[result].next = out_pt;
            self.out_pts[prev].next = result;
            self.out_pts[out_pt].prev = result;
        }
        result
    }

    fn update_out_pt_idxs(&mut self, outrec_idx: usize) {
        let Some(start) = self.poly_outs[outrec_idx].pts else {
            return;
        };
        let target_idx = self.poly_outs[outrec_idx].idx;
        let mut op = start;
        loop {
            self.out_pts[op].idx = target_idx;
            op = self.out_pts[op].prev;
            if op == start {
                break;
            }
        }
    }

    fn point_in_out_pt(&self, pt: IntPoint, start_op: usize) -> i32 {
        let mut result = 0;
        let mut op = start_op;
        loop {
            let next = self.out_pts[op].next;
            let p_cur = self.out_pts[op].pt;
            let p_next = self.out_pts[next].pt;
            if p_next.y == pt.y
                && (p_next.x == pt.x
                    || (p_cur.y == pt.y && ((p_next.x > pt.x) == (p_cur.x < pt.x))))
            {
                return -1;
            }
            if (p_cur.y < pt.y) != (p_next.y < pt.y) {
                if p_cur.x >= pt.x {
                    if p_next.x > pt.x {
                        result = 1 - result;
                    } else {
                        let d = i128::from(i64::from(p_cur.x) - i64::from(pt.x))
                            * i128::from(i64::from(p_next.y) - i64::from(pt.y))
                            - i128::from(i64::from(p_next.x) - i64::from(pt.x))
                                * i128::from(i64::from(p_cur.y) - i64::from(pt.y));
                        if d == 0 {
                            return -1;
                        }
                        if (d > 0) == (p_next.y > p_cur.y) {
                            result = 1 - result;
                        }
                    }
                } else if p_next.x > pt.x {
                    let d = i128::from(i64::from(p_cur.x) - i64::from(pt.x))
                        * i128::from(i64::from(p_next.y) - i64::from(pt.y))
                        - i128::from(i64::from(p_next.x) - i64::from(pt.x))
                            * i128::from(i64::from(p_cur.y) - i64::from(pt.y));
                    if d == 0 {
                        return -1;
                    }
                    if (d > 0) == (p_next.y > p_cur.y) {
                        result = 1 - result;
                    }
                }
            }
            op = next;
            if op == start_op {
                break;
            }
        }
        result
    }

    fn poly2_contains_poly1(&self, out_pt1: usize, out_pt2: usize) -> bool {
        let mut op = out_pt1;
        loop {
            let res = self.point_in_out_pt(self.out_pts[op].pt, out_pt2);
            if res >= 0 {
                return res > 0;
            }
            op = self.out_pts[op].next;
            if op == out_pt1 {
                break;
            }
        }
        true
    }

    fn join_horz(
        &mut self,
        mut op1: usize,
        op1b_in: usize,
        mut op2: usize,
        op2b_in: usize,
        pt: IntPoint,
        discard_left: bool,
    ) -> bool {
        let dir1 = if self.out_pts[op1].pt.x > self.out_pts[op1b_in].pt.x {
            Direction::RightToLeft
        } else {
            Direction::LeftToRight
        };
        let dir2 = if self.out_pts[op2].pt.x > self.out_pts[op2b_in].pt.x {
            Direction::RightToLeft
        } else {
            Direction::LeftToRight
        };
        if dir1 == dir2 {
            return false;
        }

        let op1b = if dir1 == Direction::LeftToRight {
            while self.out_pts[self.out_pts[op1].next].pt.x <= pt.x
                && self.out_pts[self.out_pts[op1].next].pt.x >= self.out_pts[op1].pt.x
                && self.out_pts[self.out_pts[op1].next].pt.y == pt.y
            {
                op1 = self.out_pts[op1].next;
            }
            if discard_left && self.out_pts[op1].pt.x != pt.x {
                op1 = self.out_pts[op1].next;
            }
            let mut b = self.dup_out_pt(op1, !discard_left);
            if !self.out_pts[b].pt.eq_xy(pt) {
                op1 = b;
                self.out_pts[op1].pt = pt;
                b = self.dup_out_pt(op1, !discard_left);
            }
            b
        } else {
            while self.out_pts[self.out_pts[op1].next].pt.x >= pt.x
                && self.out_pts[self.out_pts[op1].next].pt.x <= self.out_pts[op1].pt.x
                && self.out_pts[self.out_pts[op1].next].pt.y == pt.y
            {
                op1 = self.out_pts[op1].next;
            }
            if !discard_left && self.out_pts[op1].pt.x != pt.x {
                op1 = self.out_pts[op1].next;
            }
            let mut b = self.dup_out_pt(op1, discard_left);
            if !self.out_pts[b].pt.eq_xy(pt) {
                op1 = b;
                self.out_pts[op1].pt = pt;
                b = self.dup_out_pt(op1, discard_left);
            }
            b
        };

        let op2b = if dir2 == Direction::LeftToRight {
            while self.out_pts[self.out_pts[op2].next].pt.x <= pt.x
                && self.out_pts[self.out_pts[op2].next].pt.x >= self.out_pts[op2].pt.x
                && self.out_pts[self.out_pts[op2].next].pt.y == pt.y
            {
                op2 = self.out_pts[op2].next;
            }
            if discard_left && self.out_pts[op2].pt.x != pt.x {
                op2 = self.out_pts[op2].next;
            }
            let mut b = self.dup_out_pt(op2, !discard_left);
            if !self.out_pts[b].pt.eq_xy(pt) {
                op2 = b;
                self.out_pts[op2].pt = pt;
                b = self.dup_out_pt(op2, !discard_left);
            }
            b
        } else {
            while self.out_pts[self.out_pts[op2].next].pt.x >= pt.x
                && self.out_pts[self.out_pts[op2].next].pt.x <= self.out_pts[op2].pt.x
                && self.out_pts[self.out_pts[op2].next].pt.y == pt.y
            {
                op2 = self.out_pts[op2].next;
            }
            if !discard_left && self.out_pts[op2].pt.x != pt.x {
                op2 = self.out_pts[op2].next;
            }
            let mut b = self.dup_out_pt(op2, discard_left);
            if !self.out_pts[b].pt.eq_xy(pt) {
                op2 = b;
                self.out_pts[op2].pt = pt;
                b = self.dup_out_pt(op2, discard_left);
            }
            b
        };

        if (dir1 == Direction::LeftToRight) == discard_left {
            self.out_pts[op1].prev = op2;
            self.out_pts[op2].next = op1;
            self.out_pts[op1b].next = op2b;
            self.out_pts[op2b].prev = op1b;
        } else {
            self.out_pts[op1].next = op2;
            self.out_pts[op2].prev = op1;
            self.out_pts[op1b].prev = op2b;
            self.out_pts[op2b].next = op1b;
        }
        true
    }

    fn join_points(&mut self, j: &mut Join, out_rec1: usize, out_rec2: usize) -> bool {
        let mut op1 = j.out_pt1;
        let mut op2 = j.out_pt2.expect("join out_pt2");
        let is_horizontal = self.out_pts[op1].pt.y == j.off_pt.y;

        if is_horizontal
            && j.off_pt.eq_xy(self.out_pts[op1].pt)
            && j.off_pt.eq_xy(self.out_pts[op2].pt)
        {
            if out_rec1 != out_rec2 {
                return false;
            }
            let mut op1b = self.out_pts[op1].next;
            while op1b != op1 && self.out_pts[op1b].pt.eq_xy(j.off_pt) {
                op1b = self.out_pts[op1b].next;
            }
            let reverse1 = self.out_pts[op1b].pt.y > j.off_pt.y;
            let mut op2b = self.out_pts[op2].next;
            while op2b != op2 && self.out_pts[op2b].pt.eq_xy(j.off_pt) {
                op2b = self.out_pts[op2b].next;
            }
            let reverse2 = self.out_pts[op2b].pt.y > j.off_pt.y;
            if reverse1 == reverse2 {
                return false;
            }
            if reverse1 {
                let op1b_new = self.dup_out_pt(op1, false);
                let op2b_new = self.dup_out_pt(op2, true);
                self.out_pts[op1].prev = op2;
                self.out_pts[op2].next = op1;
                self.out_pts[op1b_new].next = op2b_new;
                self.out_pts[op2b_new].prev = op1b_new;
                j.out_pt1 = op1;
                j.out_pt2 = Some(op1b_new);
            } else {
                let op1b_new = self.dup_out_pt(op1, true);
                let op2b_new = self.dup_out_pt(op2, false);
                self.out_pts[op1].next = op2;
                self.out_pts[op2].prev = op1;
                self.out_pts[op1b_new].prev = op2b_new;
                self.out_pts[op2b_new].next = op1b_new;
                j.out_pt1 = op1;
                j.out_pt2 = Some(op1b_new);
            }
            true
        } else if is_horizontal {
            let mut op1b = op1;
            while self.out_pts[self.out_pts[op1].prev].pt.y == self.out_pts[op1].pt.y
                && self.out_pts[op1].prev != op1b
                && self.out_pts[op1].prev != op2
            {
                op1 = self.out_pts[op1].prev;
            }
            while self.out_pts[self.out_pts[op1b].next].pt.y == self.out_pts[op1b].pt.y
                && self.out_pts[op1b].next != op1
                && self.out_pts[op1b].next != op2
            {
                op1b = self.out_pts[op1b].next;
            }
            if self.out_pts[op1b].next == op1 || self.out_pts[op1b].next == op2 {
                return false;
            }

            let mut op2b = op2;
            while self.out_pts[self.out_pts[op2].prev].pt.y == self.out_pts[op2].pt.y
                && self.out_pts[op2].prev != op2b
                && self.out_pts[op2].prev != op1b
            {
                op2 = self.out_pts[op2].prev;
            }
            while self.out_pts[self.out_pts[op2b].next].pt.y == self.out_pts[op2b].pt.y
                && self.out_pts[op2b].next != op2
                && self.out_pts[op2b].next != op1
            {
                op2b = self.out_pts[op2b].next;
            }
            if self.out_pts[op2b].next == op2 || self.out_pts[op2b].next == op1 {
                return false;
            }

            let Some((left, right)) = get_overlap(
                self.out_pts[op1].pt.x,
                self.out_pts[op1b].pt.x,
                self.out_pts[op2].pt.x,
                self.out_pts[op2b].pt.x,
            ) else {
                return false;
            };

            let (pt, discard_left) =
                if self.out_pts[op1].pt.x >= left && self.out_pts[op1].pt.x <= right {
                    (
                        self.out_pts[op1].pt,
                        self.out_pts[op1].pt.x > self.out_pts[op1b].pt.x,
                    )
                } else if self.out_pts[op2].pt.x >= left && self.out_pts[op2].pt.x <= right {
                    (
                        self.out_pts[op2].pt,
                        self.out_pts[op2].pt.x > self.out_pts[op2b].pt.x,
                    )
                } else if self.out_pts[op1b].pt.x >= left && self.out_pts[op1b].pt.x <= right {
                    (
                        self.out_pts[op1b].pt,
                        self.out_pts[op1b].pt.x > self.out_pts[op1].pt.x,
                    )
                } else {
                    (
                        self.out_pts[op2b].pt,
                        self.out_pts[op2b].pt.x > self.out_pts[op2].pt.x,
                    )
                };

            j.out_pt1 = op1;
            j.out_pt2 = Some(op2);
            self.join_horz(op1, op1b, op2, op2b, pt, discard_left)
        } else {
            let mut op1b = self.out_pts[op1].next;
            while self.out_pts[op1b].pt.eq_xy(self.out_pts[op1].pt) && op1b != op1 {
                op1b = self.out_pts[op1b].next;
            }
            let reverse1 = self.out_pts[op1b].pt.y > self.out_pts[op1].pt.y
                || !slopes_equal_3(self.out_pts[op1].pt, self.out_pts[op1b].pt, j.off_pt);
            if reverse1 {
                op1b = self.out_pts[op1].prev;
                while self.out_pts[op1b].pt.eq_xy(self.out_pts[op1].pt) && op1b != op1 {
                    op1b = self.out_pts[op1b].prev;
                }
                if self.out_pts[op1b].pt.y > self.out_pts[op1].pt.y
                    || !slopes_equal_3(self.out_pts[op1].pt, self.out_pts[op1b].pt, j.off_pt)
                {
                    return false;
                }
            }

            let mut op2b = self.out_pts[op2].next;
            while self.out_pts[op2b].pt.eq_xy(self.out_pts[op2].pt) && op2b != op2 {
                op2b = self.out_pts[op2b].next;
            }
            let reverse2 = self.out_pts[op2b].pt.y > self.out_pts[op2].pt.y
                || !slopes_equal_3(self.out_pts[op2].pt, self.out_pts[op2b].pt, j.off_pt);
            if reverse2 {
                op2b = self.out_pts[op2].prev;
                while self.out_pts[op2b].pt.eq_xy(self.out_pts[op2].pt) && op2b != op2 {
                    op2b = self.out_pts[op2b].prev;
                }
                if self.out_pts[op2b].pt.y > self.out_pts[op2].pt.y
                    || !slopes_equal_3(self.out_pts[op2].pt, self.out_pts[op2b].pt, j.off_pt)
                {
                    return false;
                }
            }

            if op1b == op1
                || op2b == op2
                || op1b == op2b
                || (out_rec1 == out_rec2 && reverse1 == reverse2)
            {
                return false;
            }

            if reverse1 {
                let op1b_new = self.dup_out_pt(op1, false);
                let op2b_new = self.dup_out_pt(op2, true);
                self.out_pts[op1].prev = op2;
                self.out_pts[op2].next = op1;
                self.out_pts[op1b_new].next = op2b_new;
                self.out_pts[op2b_new].prev = op1b_new;
                j.out_pt1 = op1;
                j.out_pt2 = Some(op1b_new);
            } else {
                let op1b_new = self.dup_out_pt(op1, true);
                let op2b_new = self.dup_out_pt(op2, false);
                self.out_pts[op1].next = op2;
                self.out_pts[op2].prev = op1;
                self.out_pts[op1b_new].prev = op2b_new;
                self.out_pts[op2b_new].next = op1b_new;
                j.out_pt1 = op1;
                j.out_pt2 = Some(op1b_new);
            }
            true
        }
    }

    fn parse_first_left(&self, mut first_left: Option<usize>) -> Option<usize> {
        while let Some(fl) = first_left {
            if self.poly_outs[fl].pts.is_some() {
                break;
            }
            first_left = self.poly_outs[fl].first_left;
        }
        first_left
    }

    fn fixup_first_lefts1(&mut self, old_out_rec: usize, new_out_rec: usize) {
        let new_pts = self.poly_outs[new_out_rec].pts.expect("new_out_rec pts");
        for i in 0..self.poly_outs.len() {
            let first_left = self.parse_first_left(self.poly_outs[i].first_left);
            if let Some(pts) = self.poly_outs[i].pts {
                if first_left == Some(old_out_rec) && self.poly2_contains_poly1(pts, new_pts) {
                    self.poly_outs[i].first_left = Some(new_out_rec);
                }
            }
        }
    }

    fn fixup_first_lefts2(&mut self, inner_out_rec: usize, outer_out_rec: usize) {
        let orfl = self.poly_outs[outer_out_rec].first_left;
        let inner_pts = self.poly_outs[inner_out_rec].pts.expect("inner pts");
        let outer_pts = self.poly_outs[outer_out_rec].pts.expect("outer pts");
        for i in 0..self.poly_outs.len() {
            if i == outer_out_rec || i == inner_out_rec {
                continue;
            }
            let Some(pts) = self.poly_outs[i].pts else {
                continue;
            };
            let first_left = self.parse_first_left(self.poly_outs[i].first_left);
            if first_left != orfl
                && first_left != Some(inner_out_rec)
                && first_left != Some(outer_out_rec)
            {
                continue;
            }
            if self.poly2_contains_poly1(pts, inner_pts) {
                self.poly_outs[i].first_left = Some(inner_out_rec);
            } else if self.poly2_contains_poly1(pts, outer_pts) {
                self.poly_outs[i].first_left = Some(outer_out_rec);
            } else if self.poly_outs[i].first_left == Some(inner_out_rec)
                || self.poly_outs[i].first_left == Some(outer_out_rec)
            {
                self.poly_outs[i].first_left = orfl;
            }
        }
    }

    fn fixup_first_lefts3(&mut self, old_out_rec: usize, new_out_rec: usize) {
        for i in 0..self.poly_outs.len() {
            let first_left = self.parse_first_left(self.poly_outs[i].first_left);
            if self.poly_outs[i].pts.is_some() && first_left == Some(old_out_rec) {
                self.poly_outs[i].first_left = Some(new_out_rec);
            }
        }
    }

    fn join_common_edges(&mut self) {
        let joins_len = self.joins.len();
        for idx in 0..joins_len {
            let mut join = self.joins[idx];
            let out_rec1 = self.get_out_rec(self.out_pts[join.out_pt1].idx);
            let out_pt2 = join.out_pt2.expect("join out_pt2");
            let out_rec2 = self.get_out_rec(self.out_pts[out_pt2].idx);

            if self.poly_outs[out_rec1].pts.is_none() || self.poly_outs[out_rec2].pts.is_none() {
                continue;
            }
            if self.poly_outs[out_rec1].is_open || self.poly_outs[out_rec2].is_open {
                continue;
            }

            let hole_state_rec = if out_rec1 == out_rec2 {
                out_rec1
            } else if self.out_rec1_right_of_out_rec2(out_rec1, out_rec2) {
                out_rec2
            } else if self.out_rec1_right_of_out_rec2(out_rec2, out_rec1) {
                out_rec1
            } else {
                self.get_lowermost_rec(out_rec1, out_rec2)
            };

            if !self.join_points(&mut join, out_rec1, out_rec2) {
                continue;
            }
            self.joins[idx] = join;

            if out_rec1 == out_rec2 {
                self.poly_outs[out_rec1].pts = Some(join.out_pt1);
                self.poly_outs[out_rec1].bottom_pt = None;
                let out_rec2_new = self.create_out_rec();
                self.poly_outs[out_rec2_new].pts = join.out_pt2;
                self.update_out_pt_idxs(out_rec2_new);

                let pts2 = self.poly_outs[out_rec2_new].pts.expect("pts2");
                let pts1 = self.poly_outs[out_rec1].pts.expect("pts1");
                if self.poly2_contains_poly1(pts2, pts1) {
                    self.poly_outs[out_rec2_new].is_hole = !self.poly_outs[out_rec1].is_hole;
                    self.poly_outs[out_rec2_new].first_left = Some(out_rec1);
                    if self.using_poly_tree {
                        self.fixup_first_lefts2(out_rec2_new, out_rec1);
                    }
                    if (self.poly_outs[out_rec2_new].is_hole ^ self.reverse_output)
                        == (self.area_out_pt(pts2) > 0.0)
                    {
                        self.reverse_poly_pt_links(pts2);
                    }
                } else if self.poly2_contains_poly1(pts1, pts2) {
                    self.poly_outs[out_rec2_new].is_hole = self.poly_outs[out_rec1].is_hole;
                    self.poly_outs[out_rec1].is_hole = !self.poly_outs[out_rec2_new].is_hole;
                    self.poly_outs[out_rec2_new].first_left = self.poly_outs[out_rec1].first_left;
                    self.poly_outs[out_rec1].first_left = Some(out_rec2_new);
                    if self.using_poly_tree {
                        self.fixup_first_lefts2(out_rec1, out_rec2_new);
                    }
                    if (self.poly_outs[out_rec1].is_hole ^ self.reverse_output)
                        == (self.area_out_pt(pts1) > 0.0)
                    {
                        self.reverse_poly_pt_links(pts1);
                    }
                } else {
                    self.poly_outs[out_rec2_new].is_hole = self.poly_outs[out_rec1].is_hole;
                    self.poly_outs[out_rec2_new].first_left = self.poly_outs[out_rec1].first_left;
                    if self.using_poly_tree {
                        self.fixup_first_lefts1(out_rec1, out_rec2_new);
                    }
                }
            } else {
                self.poly_outs[out_rec2].pts = None;
                self.poly_outs[out_rec2].bottom_pt = None;
                self.poly_outs[out_rec2].idx = self.poly_outs[out_rec1].idx;

                self.poly_outs[out_rec1].is_hole = self.poly_outs[hole_state_rec].is_hole;
                if hole_state_rec == out_rec2 {
                    self.poly_outs[out_rec1].first_left = self.poly_outs[out_rec2].first_left;
                }
                self.poly_outs[out_rec2].first_left = Some(out_rec1);
                if self.using_poly_tree {
                    self.fixup_first_lefts3(out_rec2, out_rec1);
                }
            }
        }
    }

    fn fixup_out_polyline(&mut self, outrec_idx: usize) {
        let mut pp = self.poly_outs[outrec_idx].pts.expect("pts");
        let mut last_pp = self.out_pts[pp].prev;
        while pp != last_pp {
            pp = self.out_pts[pp].next;
            let prev = self.out_pts[pp].prev;
            if self.out_pts[pp].pt.eq_xy(self.out_pts[prev].pt) {
                if pp == last_pp {
                    last_pp = prev;
                }
                let next = self.out_pts[pp].next;
                self.out_pts[prev].next = next;
                self.out_pts[next].prev = prev;
                self.dispose_out_pt(pp);
                pp = prev;
            }
        }
        if pp == self.out_pts[pp].prev {
            self.dispose_out_pts(pp);
            self.poly_outs[outrec_idx].pts = None;
        }
    }

    fn fixup_out_polygon(&mut self, outrec_idx: usize) {
        let mut last_ok: Option<usize> = None;
        self.poly_outs[outrec_idx].bottom_pt = None;
        let mut pp = self.poly_outs[outrec_idx].pts.expect("pts");
        let preserve_col = self.preserve_collinear || self.strict_simple;

        loop {
            let prev = self.out_pts[pp].prev;
            let next = self.out_pts[pp].next;
            if prev == pp || prev == next {
                self.dispose_out_pts(pp);
                self.poly_outs[outrec_idx].pts = None;
                return;
            }

            let pt_prev = self.out_pts[prev].pt;
            let pt_cur = self.out_pts[pp].pt;
            let pt_next = self.out_pts[next].pt;
            if pt_cur.eq_xy(pt_next)
                || pt_cur.eq_xy(pt_prev)
                || (slopes_equal_3(pt_prev, pt_cur, pt_next)
                    && (!preserve_col || !pt2_is_between_pt1_and_pt3(pt_prev, pt_cur, pt_next)))
            {
                last_ok = None;
                let tmp = pp;
                self.out_pts[prev].next = next;
                self.out_pts[next].prev = prev;
                pp = prev;
                self.dispose_out_pt(tmp);
            } else if Some(pp) == last_ok {
                break;
            } else {
                if last_ok.is_none() {
                    last_ok = Some(pp);
                }
                pp = next;
            }
        }
        self.poly_outs[outrec_idx].pts = Some(pp);
    }

    fn do_simple_polygons(&mut self) {
        let mut i = 0;
        while i < self.poly_outs.len() {
            let outrec_idx = i;
            i += 1;
            let Some(start_op) = self.poly_outs[outrec_idx].pts else {
                continue;
            };
            if self.poly_outs[outrec_idx].is_open {
                continue;
            }
            let mut op = start_op;
            loop {
                let mut op2 = self.out_pts[op].next;
                while op2 != self.poly_outs[outrec_idx].pts.expect("pts") {
                    if self.out_pts[op].pt.eq_xy(self.out_pts[op2].pt)
                        && self.out_pts[op2].next != op
                        && self.out_pts[op2].prev != op
                    {
                        let op3 = self.out_pts[op].prev;
                        let op4 = self.out_pts[op2].prev;
                        self.out_pts[op].prev = op4;
                        self.out_pts[op4].next = op;
                        self.out_pts[op2].prev = op3;
                        self.out_pts[op3].next = op2;

                        self.poly_outs[outrec_idx].pts = Some(op);
                        let outrec2_idx = self.create_out_rec();
                        self.poly_outs[outrec2_idx].pts = Some(op2);
                        self.update_out_pt_idxs(outrec2_idx);

                        if self.poly2_contains_poly1(op2, op) {
                            self.poly_outs[outrec2_idx].is_hole =
                                !self.poly_outs[outrec_idx].is_hole;
                            self.poly_outs[outrec2_idx].first_left = Some(outrec_idx);
                            if self.using_poly_tree {
                                self.fixup_first_lefts2(outrec2_idx, outrec_idx);
                            }
                        } else if self.poly2_contains_poly1(op, op2) {
                            self.poly_outs[outrec2_idx].is_hole =
                                self.poly_outs[outrec_idx].is_hole;
                            self.poly_outs[outrec_idx].is_hole =
                                !self.poly_outs[outrec2_idx].is_hole;
                            self.poly_outs[outrec2_idx].first_left =
                                self.poly_outs[outrec_idx].first_left;
                            self.poly_outs[outrec_idx].first_left = Some(outrec2_idx);
                            if self.using_poly_tree {
                                self.fixup_first_lefts2(outrec_idx, outrec2_idx);
                            }
                        } else {
                            self.poly_outs[outrec2_idx].is_hole =
                                self.poly_outs[outrec_idx].is_hole;
                            self.poly_outs[outrec2_idx].first_left =
                                self.poly_outs[outrec_idx].first_left;
                            if self.using_poly_tree {
                                self.fixup_first_lefts1(outrec_idx, outrec2_idx);
                            }
                        }
                        op2 = op;
                    }
                    op2 = self.out_pts[op2].next;
                }
                op = self.out_pts[op].next;
                if op == self.poly_outs[outrec_idx].pts.expect("pts") {
                    break;
                }
            }
        }
    }

    fn point_count(&self, pts: Option<usize>) -> usize {
        let Some(start) = pts else {
            return 0;
        };
        let mut result = 0;
        let mut p = start;
        loop {
            result += 1;
            p = self.out_pts[p].next;
            if p == start {
                break;
            }
        }
        result
    }

    fn build_result(&self, polys: &mut Paths) {
        polys.reserve(self.poly_outs.len());
        for out_rec in &self.poly_outs {
            let Some(pts) = out_rec.pts else {
                continue;
            };
            let cnt = self.point_count(Some(pts));
            if cnt < 2 {
                continue;
            }
            let mut pg = Vec::with_capacity(cnt);
            let mut p = self.out_pts[pts].prev;
            for _ in 0..cnt {
                pg.push(self.out_pts[p].pt);
                p = self.out_pts[p].prev;
            }
            polys.push(pg);
        }
    }

    fn build_result_2(&mut self, polytree: &mut PolyTree) {
        polytree.clear();
        let mut nodes: Vec<Option<PolyNode>> = Vec::with_capacity(self.poly_outs.len());
        let mut parent_out_rec: Vec<Option<usize>> = vec![None; self.poly_outs.len()];

        for idx in 0..self.poly_outs.len() {
            let cnt = self.point_count(self.poly_outs[idx].pts);
            let is_open = self.poly_outs[idx].is_open;
            if (is_open && cnt < 2) || (!is_open && cnt < 3) {
                nodes.push(None);
                continue;
            }

            if let Some(fl) = self.poly_outs[idx].first_left {
                if self.poly_outs[idx].is_hole == self.poly_outs[fl].is_hole
                    || self.poly_outs[fl].pts.is_none()
                {
                    let mut orfl = Some(fl);
                    while let Some(cur) = orfl {
                        if self.poly_outs[cur].is_hole != self.poly_outs[idx].is_hole
                            && self.poly_outs[cur].pts.is_some()
                        {
                            break;
                        }
                        orfl = self.poly_outs[cur].first_left;
                    }
                    self.poly_outs[idx].first_left = orfl;
                }
            }

            let pts = self.poly_outs[idx].pts.expect("pts");
            let mut contour = Vec::with_capacity(cnt);
            let mut op = self.out_pts[pts].prev;
            for _ in 0..cnt {
                contour.push(self.out_pts[op].pt);
                op = self.out_pts[op].prev;
            }
            let mut node = PolyNode {
                contour,
                is_open,
                ..PolyNode::default()
            };
            if is_open {
                node.is_hole = false;
            }
            parent_out_rec[idx] = if is_open {
                None
            } else {
                self.poly_outs[idx].first_left
            };
            nodes.push(Some(node));
        }

        // Attach children bottom-up in reverse or via iterative assembly:
        // Because `first_left` can point to a higher index (e.g. after JoinCommonEdges),
        // assemble children onto a flat parent map, then build the tree from roots.
        let mut child_indices: Vec<Vec<usize>> = vec![Vec::new(); nodes.len()];
        let mut roots: Vec<usize> = Vec::new();
        for idx in 0..nodes.len() {
            if nodes[idx].is_none() {
                continue;
            }
            if let Some(p) = parent_out_rec[idx] {
                if nodes[p].is_some() {
                    child_indices[p].push(idx);
                    continue;
                }
            }
            roots.push(idx);
        }

        fn build_subtree(
            idx: usize,
            nodes: &mut [Option<PolyNode>],
            child_indices: &[Vec<usize>],
            is_hole: bool,
        ) -> PolyNode {
            let mut node = nodes[idx].take().expect("node exists");
            node.is_hole = is_hole && !node.is_open;
            for &child_idx in &child_indices[idx] {
                let child = build_subtree(child_idx, nodes, child_indices, !node.is_hole);
                node.childs.push(child);
            }
            node
        }

        for root_idx in roots {
            let root = build_subtree(root_idx, &mut nodes, &child_indices, false);
            polytree.childs.push(root);
        }
    }
}
