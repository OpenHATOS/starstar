// Ported from PrusaSlicer 2.9.7 `src/libslic3r/Geometry/ArcWelder.hpp` and
// `src/libslic3r/Geometry/ArcWelder.cpp` (`arc_fitting`).
//
// Copyright (c) Prusa Research a.s. — AGPLv3.

use starstar_slicer_geom::Point;

const COORD_SCALE: f64 = 1_000_000.0;

/// `ArcFittingType` in `PrintConfig.hpp` (`arc_fitting`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ArcFittingMode {
    #[default]
    Disabled,
    EmitCenter,
    EmitRadius,
}

impl ArcFittingMode {
    /// Parses `arc_fitting` config string (`"disabled"`, `"emit_center"`, `"emit_radius"`).
    #[must_use]
    pub fn from_config_str(s: &str) -> Self {
        match s.to_ascii_lowercase().as_str() {
            "emit_center" => Self::EmitCenter,
            "emit_radius" => Self::EmitRadius,
            _ => Self::Disabled,
        }
    }
}

/// Fitted G-code path segment (either a linear `G1` move or a circular `G2`/`G3` arc).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ArcSegment {
    Line(Point),
    Arc {
        end: Point,
        center: [f64; 2],
        radius: f64,
        ccw: bool,
    },
}

/// Fits circular arcs to a polyline within `tolerance_mm` when `mode != ArcFittingMode::Disabled`.
#[must_use]
pub fn fit_arcs(points: &[Point], tolerance_mm: f64, mode: ArcFittingMode) -> Vec<ArcSegment> {
    if points.len() < 2 {
        return Vec::new();
    }
    if mode == ArcFittingMode::Disabled || points.len() < 3 || tolerance_mm <= 0.0 {
        return points
            .iter()
            .skip(1)
            .copied()
            .map(ArcSegment::Line)
            .collect();
    }

    let mut out = Vec::new();
    let mut i = 0usize;
    while i + 2 < points.len() {
        let p0 = to_mm(points[i]);
        let p1 = to_mm(points[i + 1]);
        let p2 = to_mm(points[i + 2]);

        if let Some((center, radius, ccw)) = circle_from_3_points(p0, p1, p2)
            && radius > 0.1
            && radius < 10_000.0
        {
            let mut end_idx = i + 2;
            while end_idx + 1 < points.len() {
                let cand = to_mm(points[end_idx + 1]);
                let r_cand = (cand[0] - center[0]).hypot(cand[1] - center[1]);
                if (r_cand - radius).abs() <= tolerance_mm {
                    end_idx += 1;
                } else {
                    break;
                }
            }
            out.push(ArcSegment::Arc {
                end: points[end_idx],
                center,
                radius,
                ccw,
            });
            i = end_idx;
        } else {
            out.push(ArcSegment::Line(points[i + 1]));
            i += 1;
        }
    }

    while i + 1 < points.len() {
        out.push(ArcSegment::Line(points[i + 1]));
        i += 1;
    }

    out
}

fn to_mm(p: Point) -> [f64; 2] {
    [f64::from(p.x) / COORD_SCALE, f64::from(p.y) / COORD_SCALE]
}

#[allow(clippy::many_single_char_names)]
fn circle_from_3_points(a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> Option<([f64; 2], f64, bool)> {
    let d = 2.0 * (a[0] * (b[1] - c[1]) + b[0] * (c[1] - a[1]) + c[0] * (a[1] - b[1]));
    if d.abs() < 1e-9 {
        return None;
    }
    let a2 = a[0] * a[0] + a[1] * a[1];
    let b2 = b[0] * b[0] + b[1] * b[1];
    let c2 = c[0] * c[0] + c[1] * c[1];

    let ux = (a2 * (b[1] - c[1]) + b2 * (c[1] - a[1]) + c2 * (a[1] - b[1])) / d;
    let uy = (a2 * (c[0] - b[0]) + b2 * (a[0] - c[0]) + c2 * (b[0] - a[0])) / d;
    let r = (a[0] - ux).hypot(a[1] - uy);
    let ccw = d > 0.0;
    Some(([ux, uy], r, ccw))
}
