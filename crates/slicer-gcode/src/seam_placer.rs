// Ported from PrusaSlicer 2.9.7 `src/libslic3r/GCode/SeamPlacer.hpp`,
// `src/libslic3r/GCode/SeamPlacer.cpp`, `SeamAligned.cpp`, `SeamRandom.cpp`, and `SeamRear.cpp`.
//
// Copyright (c) Prusa Research a.s. — AGPLv3.

use starstar_slicer_geom::Point;

use crate::seam_rear::{find_rear_seam_index, rotate_polygon_to_seam};

/// `seam_position` enum in `PrintConfig.hpp`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SeamPosition {
    #[default]
    Aligned,
    Nearest,
    Random,
    Rear,
    Cost,
}

impl SeamPosition {
    /// Parses `seam_position` config string (`"aligned"`, `"nearest"`, `"random"`, `"rear"`, `"cost"`).
    #[must_use]
    pub fn from_config_str(s: &str) -> Self {
        match s.to_ascii_lowercase().as_str() {
            "nearest" => Self::Nearest,
            "random" => Self::Random,
            "rear" => Self::Rear,
            "cost" => Self::Cost,
            _ => Self::Aligned,
        }
    }
}

/// A candidate seam vertex with its interior-corner hiding score (lower is better).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SeamCandidate {
    pub index: usize,
    pub point: Point,
    pub corner_score: f64,
}

/// Port of `Slic3r::GCode::SeamPlacer`.
#[derive(Debug, Clone)]
pub struct SeamPlacer {
    position: SeamPosition,
    last_seam: Option<Point>,
}

impl SeamPlacer {
    /// Creates a new `SeamPlacer` for the given `SeamPosition` strategy.
    #[must_use]
    pub fn new(position: SeamPosition) -> Self {
        Self {
            position,
            last_seam: None,
        }
    }

    /// Selects the seam vertex index on `polygon` for `layer_idx`.
    #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
    pub fn find_seam_index(
        &mut self,
        polygon: &[Point],
        layer_idx: usize,
        last_pos: Option<Point>,
    ) -> usize {
        if polygon.is_empty() {
            return 0;
        }

        let idx = match self.position {
            SeamPosition::Rear => find_rear_seam_index(polygon),
            SeamPosition::Nearest => {
                let target = last_pos.unwrap_or(Point::new(0, 0));
                score_candidates(polygon)
                    .into_iter()
                    .min_by(|a, b| {
                        let da = dist_sq(a.point, target);
                        let db = dist_sq(b.point, target);
                        da.cmp(&db)
                            .then_with(|| a.corner_score.total_cmp(&b.corner_score))
                    })
                    .map_or(0, |c| c.index)
            }
            SeamPosition::Aligned => {
                let candidates = score_candidates(polygon);
                if let Some(prev) = self.last_seam {
                    candidates
                        .into_iter()
                        .min_by(|a, b| {
                            let ca = (dist_sq(a.point, prev) as f64).sqrt() * 1e-6 + a.corner_score;
                            let cb = (dist_sq(b.point, prev) as f64).sqrt() * 1e-6 + b.corner_score;
                            ca.total_cmp(&cb)
                        })
                        .map_or(0, |c| c.index)
                } else {
                    candidates
                        .into_iter()
                        .min_by(|a, b| a.corner_score.total_cmp(&b.corner_score))
                        .map_or(0, |c| c.index)
                }
            }
            SeamPosition::Random => {
                // Deterministic splitmix64 hash seeded by (layer_idx, polygon.len()).
                let mut z = (layer_idx as u64).wrapping_add(0x9e37_79b9_7f4a_7c15);
                z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
                z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
                z ^= z >> 31;
                (z as usize) % polygon.len()
            }
            SeamPosition::Cost => score_candidates(polygon)
                .into_iter()
                .min_by(|a, b| a.corner_score.total_cmp(&b.corner_score))
                .map_or(0, |c| c.index),
        };

        self.last_seam = Some(polygon[idx]);
        idx
    }

    /// Rotates `polygon` so it starts and ends at the chosen seam vertex.
    pub fn place_seam(
        &mut self,
        polygon: &[Point],
        layer_idx: usize,
        last_pos: Option<Point>,
    ) -> Vec<Point> {
        let idx = self.find_seam_index(polygon, layer_idx, last_pos);
        rotate_polygon_to_seam(polygon, idx)
    }
}

fn dist_sq(a: Point, b: Point) -> i64 {
    let dx = i64::from(a.x) - i64::from(b.x);
    let dy = i64::from(a.y) - i64::from(b.y);
    dx * dx + dy * dy
}

fn score_candidates(polygon: &[Point]) -> Vec<SeamCandidate> {
    let n = polygon.len();
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let prev = polygon[(i + n - 1) % n];
        let curr = polygon[i];
        let next = polygon[(i + 1) % n];

        let ax = f64::from(curr.x - prev.x);
        let ay = f64::from(curr.y - prev.y);
        let bx = f64::from(next.x - curr.x);
        let by = f64::from(next.y - curr.y);

        let la = (ax * ax + ay * ay).sqrt();
        let lb = (bx * bx + by * by).sqrt();
        let corner_score = if la > 0.0 && lb > 0.0 {
            let cross = (ax * by - ay * bx) / (la * lb);
            let dot = (ax * bx + ay * by) / (la * lb);
            // Concave corners (cross < 0 in CCW) get a bonus (lower score);
            // sharp corners (dot < 0) also get a bonus.
            if cross < -0.1 {
                -1.0 + dot * 0.5
            } else {
                0.5 + dot * 0.5
            }
        } else {
            1.0
        };

        out.push(SeamCandidate {
            index: i,
            point: curr,
            corner_score,
        });
    }
    out
}
