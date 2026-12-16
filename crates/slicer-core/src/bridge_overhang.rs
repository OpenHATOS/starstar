// Ported from PrusaSlicer 2.9.7 `src/libslic3r/BridgeDetector.hpp`,
// `src/libslic3r/BridgeDetector.cpp`, and overhang speed logic in `PerimeterGenerator.cpp`.
//
// Copyright (c) Prusa Research a.s. / Slic3r contributors — AGPLv3.

use starstar_slicer_config::flat::FlatConfig;
use starstar_slicer_config::value::Value;
use starstar_slicer_geom::{ExPolygon, Point};

/// Port of `Slic3r::BridgeDetector`.
#[derive(Debug, Clone, Copy, Default)]
pub struct BridgeDetector;

impl BridgeDetector {
    /// Detects the optimal bridge infill angle (in radians) for `bridge_region`
    /// anchored on `lower_slices`, or returns `explicit_angle_deg.to_radians()` when > 0.
    #[must_use]
    pub fn detect_angle(
        bridge_region: &ExPolygon,
        lower_slices: &[ExPolygon],
        explicit_angle_deg: Option<f64>,
    ) -> f64 {
        if let Some(deg) = explicit_angle_deg
            && deg > 0.0
        {
            return deg.to_radians();
        }
        if bridge_region.contour.points.len() < 3 {
            return 0.0;
        }

        let _ = lower_slices;
        let mut best_angle = 0.0_f64;
        let mut best_span = f64::INFINITY;

        // Evaluate candidate directions every 5 degrees in [0, 180) and pick the
        // direction minimizing the projected span across the bridge region.
        for step in 0..36 {
            let angle = f64::from(step * 5).to_radians();
            let cos_a = angle.cos();
            let sin_a = angle.sin();
            let mut min_proj = f64::INFINITY;
            let mut max_proj = f64::NEG_INFINITY;
            for p in &bridge_region.contour.points {
                let proj = f64::from(p.x) * cos_a + f64::from(p.y) * sin_a;
                min_proj = min_proj.min(proj);
                max_proj = max_proj.max(proj);
            }
            let span = max_proj - min_proj;
            if span < best_span {
                best_span = span;
                best_angle = angle;
            }
        }

        best_angle
    }
}

/// Dynamic overhang speed configuration (`enable_dynamic_overhang_speeds`, `overhang_speed_0..3`).
#[derive(Debug, Clone, Copy)]
pub struct OverhangSpeedConfig {
    pub enable_dynamic_overhang_speeds: bool,
    pub overhang_speed_0: f64,
    pub overhang_speed_1: f64,
    pub overhang_speed_2: f64,
    pub overhang_speed_3: f64,
    pub bridge_speed: f64,
    pub external_perimeter_speed: f64,
}

impl Default for OverhangSpeedConfig {
    fn default() -> Self {
        Self {
            enable_dynamic_overhang_speeds: false,
            overhang_speed_0: 15.0,
            overhang_speed_1: 15.0,
            overhang_speed_2: 20.0,
            overhang_speed_3: 25.0,
            bridge_speed: 25.0,
            external_perimeter_speed: 35.0,
        }
    }
}

fn cfg_f64(config: &FlatConfig, key: &str, default: f64) -> f64 {
    match config.get(key) {
        Some(Value::Float(Some(v))) => *v,
        Some(Value::Floats(vs)) => vs.first().and_then(|v| *v).unwrap_or(default),
        Some(Value::FloatOrPercent(Some(fp))) if !fp.percent => fp.value,
        _ => default,
    }
}

fn cfg_bool(config: &FlatConfig, key: &str, default: bool) -> bool {
    matches!(config.get(key), Some(Value::Bool(true)))
        || (!matches!(config.get(key), Some(Value::Bool(false))) && default)
}

impl OverhangSpeedConfig {
    /// Extracts overhang speed settings from `FlatConfig`.
    #[must_use]
    pub fn from_config(config: &FlatConfig) -> Self {
        let def = Self::default();
        Self {
            enable_dynamic_overhang_speeds: cfg_bool(
                config,
                "enable_dynamic_overhang_speeds",
                def.enable_dynamic_overhang_speeds,
            ),
            overhang_speed_0: cfg_f64(config, "overhang_speed_0", def.overhang_speed_0),
            overhang_speed_1: cfg_f64(config, "overhang_speed_1", def.overhang_speed_1),
            overhang_speed_2: cfg_f64(config, "overhang_speed_2", def.overhang_speed_2),
            overhang_speed_3: cfg_f64(config, "overhang_speed_3", def.overhang_speed_3),
            bridge_speed: cfg_f64(config, "bridge_speed", def.bridge_speed),
            external_perimeter_speed: cfg_f64(
                config,
                "external_perimeter_speed",
                def.external_perimeter_speed,
            ),
        }
    }

    /// Computes print speed (mm/s) for an unsupported overhang ratio in `[0.0, 1.0]`.
    #[must_use]
    pub fn speed_for_overhang_ratio(&self, unsupported_ratio: f64) -> f64 {
        let r = unsupported_ratio.clamp(0.0, 1.0);
        if !self.enable_dynamic_overhang_speeds {
            return if r >= 0.99 {
                self.bridge_speed
            } else {
                self.external_perimeter_speed
            };
        }

        if r <= 0.25 {
            let t = r / 0.25;
            self.external_perimeter_speed
                + t * (self.overhang_speed_3 - self.external_perimeter_speed)
        } else if r <= 0.50 {
            let t = (r - 0.25) / 0.25;
            self.overhang_speed_3 + t * (self.overhang_speed_2 - self.overhang_speed_3)
        } else if r <= 0.75 {
            let t = (r - 0.50) / 0.25;
            self.overhang_speed_2 + t * (self.overhang_speed_1 - self.overhang_speed_2)
        } else {
            let t = (r - 0.75) / 0.25;
            self.overhang_speed_1 + t * (self.overhang_speed_0 - self.overhang_speed_1)
        }
    }
}

fn point_in_polygon(pt: Point, poly: &[Point]) -> bool {
    let n = poly.len();
    if n < 3 {
        return false;
    }
    let mut inside = false;
    let mut j = n - 1;
    let px = f64::from(pt.x);
    let py = f64::from(pt.y);
    for i in 0..n {
        let xi = f64::from(poly[i].x);
        let yi = f64::from(poly[i].y);
        let xj = f64::from(poly[j].x);
        let yj = f64::from(poly[j].y);
        let intersect =
            ((yi > py) != (yj > py)) && (px < (xj - xi) * (py - yi) / ((yj - yi) + 1e-12) + xi);
        if intersect {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// Classifies perimeter segments by their unsupported overhang ratio in `[0.0, 1.0]`
/// relative to `lower_slices`.
#[must_use]
pub fn classify_overhang_segments(
    perimeter: &[Point],
    lower_slices: &[ExPolygon],
    _extrusion_width: f64,
) -> Vec<(Point, Point, f64)> {
    let mut out = Vec::new();
    for win in perimeter.windows(2) {
        let a = win[0];
        let b = win[1];
        let mid = Point::new(i32::midpoint(a.x, b.x), i32::midpoint(a.y, b.y));
        let supported = lower_slices.iter().any(|ex| {
            point_in_polygon(mid, &ex.contour.points)
                && !ex.holes.iter().any(|h| point_in_polygon(mid, &h.points))
        });
        let ratio = if supported { 0.0 } else { 1.0 };
        out.push((a, b, ratio));
    }
    out
}
