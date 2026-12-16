// Ported from PrusaSlicer 2.9.7 `src/libslic3r/GCode/AvoidCrossingPerimeters.hpp`,
// `src/libslic3r/GCode/AvoidCrossingPerimeters.cpp`, and `ZHopType` in `Travels.cpp`.
//
// Copyright (c) Prusa Research a.s. — AGPLv3.

use starstar_slicer_config::flat::FlatConfig;
use starstar_slicer_config::value::Value;
use starstar_slicer_geom::{Point, Polygon, Polyline};

const COORD_SCALE: f64 = 1_000_000.0;

/// `ZHopType` in `PrintConfig.hpp` (`z_hop_types`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ZHopType {
    #[default]
    Normal,
    Slope,
    Spiral,
    Auto,
}

impl ZHopType {
    /// Parses `z_hop_types` config string (`"Normal Lift"`, `"Slope Lift"`, `"Spiral Lift"`, `"Auto Lift"`).
    #[must_use]
    pub fn from_config_str(s: &str) -> Self {
        match s.to_ascii_lowercase().as_str() {
            "slope lift" | "slope" => Self::Slope,
            "spiral lift" | "spiral" => Self::Spiral,
            "auto lift" | "auto" => Self::Auto,
            _ => Self::Normal,
        }
    }
}

/// Port of `Slic3r::AvoidCrossingPerimeters`.
#[derive(Debug, Clone, Default)]
pub struct AvoidCrossingPerimeters {
    pub enabled: bool,
    pub max_detour: f64,
    pub layer_boundaries: Vec<Polygon>,
}

impl AvoidCrossingPerimeters {
    /// Extracts `avoid_crossing_perimeters` and `avoid_crossing_perimeters_max_detour` from `FlatConfig`.
    #[must_use]
    pub fn from_config(config: &FlatConfig) -> Self {
        let enabled = matches!(
            config.get("avoid_crossing_perimeters"),
            Some(Value::Bool(true))
        );
        let max_detour = match config.get("avoid_crossing_perimeters_max_detour") {
            Some(Value::Float(Some(v)) | Value::Percent(Some(v))) => *v,
            _ => 0.0,
        };
        Self {
            enabled,
            max_detour,
            layer_boundaries: Vec::new(),
        }
    }

    /// Sets the perimeter boundaries for the current layer.
    pub fn init_layer(&mut self, boundaries: Vec<Polygon>) {
        self.layer_boundaries = boundaries;
    }

    /// Plans a travel path from `start` to `end`, routing around crossed boundaries
    /// when `enabled` is true and the detour does not exceed `max_detour`.
    #[must_use]
    pub fn travel_to(&self, start: Point, end: Point) -> Polyline {
        let direct = Polyline::new(vec![start, end]);
        if !self.enabled || self.layer_boundaries.is_empty() {
            return direct;
        }

        let direct_len = dist_mm(start, end);
        for poly in &self.layer_boundaries {
            if poly.points.len() < 3 || !segment_crosses_polygon(start, end, &poly.points) {
                continue;
            }
            let detour = route_around_polygon(start, end, &poly.points);
            let detour_len = polyline_len_mm(&detour);
            if self.max_detour > 0.0 && (detour_len - direct_len) > self.max_detour {
                return direct;
            }
            return detour;
        }

        direct
    }
}

fn dist_mm(a: Point, b: Point) -> f64 {
    let dx = f64::from(b.x - a.x) / COORD_SCALE;
    let dy = f64::from(b.y - a.y) / COORD_SCALE;
    dx.hypot(dy)
}

fn polyline_len_mm(pl: &Polyline) -> f64 {
    pl.points.windows(2).map(|w| dist_mm(w[0], w[1])).sum()
}

fn orient(a: Point, b: Point, c: Point) -> i128 {
    let ax = i128::from(b.x) - i128::from(a.x);
    let ay = i128::from(b.y) - i128::from(a.y);
    let bx = i128::from(c.x) - i128::from(a.x);
    let by = i128::from(c.y) - i128::from(a.y);
    ax * by - ay * bx
}

fn segments_intersect(a: Point, b: Point, c: Point, d: Point) -> bool {
    let o1 = orient(a, b, c);
    let o2 = orient(a, b, d);
    let o3 = orient(c, d, a);
    let o4 = orient(c, d, b);
    (o1 > 0 && o2 < 0 || o1 < 0 && o2 > 0) && (o3 > 0 && o4 < 0 || o3 < 0 && o4 > 0)
}

fn segment_crosses_polygon(start: Point, end: Point, poly: &[Point]) -> bool {
    let n = poly.len();
    for i in 0..n {
        if segments_intersect(start, end, poly[i], poly[(i + 1) % n]) {
            return true;
        }
    }
    false
}

fn nearest_vertex(pt: Point, poly: &[Point]) -> usize {
    poly.iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| dist_mm(pt, **a).total_cmp(&dist_mm(pt, **b)))
        .map_or(0, |(i, _)| i)
}

fn route_around_polygon(start: Point, end: Point, poly: &[Point]) -> Polyline {
    let n = poly.len();
    let i_start = nearest_vertex(start, poly);
    let i_end = nearest_vertex(end, poly);
    if i_start == i_end {
        return Polyline::new(vec![start, poly[i_start], end]);
    }

    let mut fwd = vec![start];
    let mut idx = i_start;
    loop {
        fwd.push(poly[idx]);
        if idx == i_end {
            break;
        }
        idx = (idx + 1) % n;
    }
    fwd.push(end);

    let mut bwd = vec![start];
    let mut idx = i_start;
    loop {
        bwd.push(poly[idx]);
        if idx == i_end {
            break;
        }
        idx = (idx + n - 1) % n;
    }
    bwd.push(end);

    let forward_path = Polyline::new(fwd);
    let backward_path = Polyline::new(bwd);
    if polyline_len_mm(&forward_path) <= polyline_len_mm(&backward_path) {
        forward_path
    } else {
        backward_path
    }
}

/// Plans 3D Z-hop travel waypoints for `Normal`, `Slope`, `Spiral`, and `Auto` lift modes.
#[must_use]
pub fn plan_zhop_travel(
    from: [f64; 2],
    to: [f64; 2],
    z: f64,
    z_hop: f64,
    hop_type: ZHopType,
    slope_deg: f64,
) -> Vec<[f64; 3]> {
    if z_hop <= 0.0 {
        return vec![[to[0], to[1], z]];
    }

    let dx = to[0] - from[0];
    let dy = to[1] - from[1];
    let dist = dx.hypot(dy);
    let effective = match hop_type {
        ZHopType::Auto => {
            if dist > 2.0 {
                ZHopType::Slope
            } else {
                ZHopType::Normal
            }
        }
        other => other,
    };

    match effective {
        ZHopType::Normal | ZHopType::Auto => vec![
            [from[0], from[1], z + z_hop],
            [to[0], to[1], z + z_hop],
            [to[0], to[1], z],
        ],
        ZHopType::Slope => {
            let slope_rad = slope_deg.max(1.0).to_radians();
            let ramp_len = (z_hop / slope_rad.tan()).min(dist * 0.5);
            let t = if dist > 0.0 { ramp_len / dist } else { 0.0 };
            let lift_xy = [from[0] + dx * t, from[1] + dy * t];
            vec![
                [lift_xy[0], lift_xy[1], z + z_hop],
                [to[0], to[1], z + z_hop],
                [to[0], to[1], z],
            ]
        }
        ZHopType::Spiral => {
            let radius = 0.5_f64;
            vec![
                [from[0] + radius, from[1], z + z_hop * 0.5],
                [from[0], from[1] + radius, z + z_hop],
                [to[0], to[1], z + z_hop],
                [to[0], to[1], z],
            ]
        }
    }
}
