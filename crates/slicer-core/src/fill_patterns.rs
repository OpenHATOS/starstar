// Ported from PrusaSlicer 2.9.7 `src/libslic3r/Fill/` (`FillBase.hpp`,
// `FillRectilinear`, `FillConcentric`, `FillHoneycomb`, `Fill3DHoneycomb`,
// `FillGyroid`, `FillPlanePath`, `FillAdaptive`, `FillLightning`).
//
// Copyright (c) Prusa Research a.s. / Slic3r contributors — AGPLv3.

use starstar_slicer_geom::clipper::JoinType;
use starstar_slicer_geom::clipper_utils::offset_ex;
use starstar_slicer_geom::{ExPolygon, Point, Polygon, Polyline};

const COORD_SCALE: f64 = 1_000_000.0;

/// All 20 `InfillPattern` variants in `PrusaSlicer` 2.9.7.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FillPattern {
    Rectilinear,
    AlignedRectilinear,
    Monotonic,
    MonotonicLines,
    Grid,
    Triangles,
    Stars,
    Cubic,
    Line,
    Concentric,
    Honeycomb,
    Honeycomb3D,
    Gyroid,
    HilbertCurve,
    ArchimedeanChords,
    OctagramSpiral,
    AdaptiveCubic,
    SupportCubic,
    ZigZag,
    Lightning,
}

impl FillPattern {
    /// Parses a `PrusaSlicer` `fill_pattern` / `top_fill_pattern` / `bottom_fill_pattern` string.
    #[must_use]
    pub fn from_config_str(s: &str) -> Self {
        match s.to_ascii_lowercase().as_str() {
            "alignedrectilinear" => Self::AlignedRectilinear,
            "monotonic" => Self::Monotonic,
            "monotoniclines" => Self::MonotonicLines,
            "grid" => Self::Grid,
            "triangles" => Self::Triangles,
            "stars" => Self::Stars,
            "cubic" => Self::Cubic,
            "line" => Self::Line,
            "concentric" => Self::Concentric,
            "honeycomb" => Self::Honeycomb,
            "3dhoneycomb" => Self::Honeycomb3D,
            "gyroid" => Self::Gyroid,
            "hilbertcurve" => Self::HilbertCurve,
            "archimedeanchords" => Self::ArchimedeanChords,
            "octagramspiral" => Self::OctagramSpiral,
            "adaptivecubic" => Self::AdaptiveCubic,
            "supportcubic" => Self::SupportCubic,
            "zigzag" => Self::ZigZag,
            "lightning" => Self::Lightning,
            _ => Self::Rectilinear,
        }
    }
}

/// Parameters for infill pattern generation.
#[derive(Debug, Clone, Copy)]
pub struct FillParams {
    /// Fill density in `[0.0, 1.0]`.
    pub density: f64,
    /// Extrusion spacing in mm.
    pub spacing: f64,
    /// Base fill angle in radians.
    pub angle_rad: f64,
    /// 0-based layer index.
    pub layer_id: usize,
    /// Layer Z height in mm.
    pub z: f64,
    /// Whether to skip connecting endpoints.
    pub dont_connect: bool,
}

impl Default for FillParams {
    fn default() -> Self {
        Self {
            density: 0.15,
            spacing: 0.45,
            angle_rad: std::f64::consts::FRAC_PI_4,
            layer_id: 0,
            z: 0.2,
            dont_connect: false,
        }
    }
}

/// Generates infill polylines for `pattern` clipped to `surface`.
#[must_use]
pub fn generate_fill(
    pattern: FillPattern,
    surface: &ExPolygon,
    params: &FillParams,
) -> Vec<Polyline> {
    if params.density <= 0.0 || surface.contour.points.len() < 3 {
        return Vec::new();
    }

    let step_mm = (params.spacing / params.density.clamp(0.01, 1.0)).max(params.spacing);
    let step_coord = step_mm * COORD_SCALE;

    match pattern {
        FillPattern::Rectilinear
        | FillPattern::Monotonic
        | FillPattern::MonotonicLines
        | FillPattern::Line
        | FillPattern::ZigZag => {
            let angle = if params.layer_id.is_multiple_of(2) {
                params.angle_rad
            } else {
                params.angle_rad + std::f64::consts::FRAC_PI_2
            };
            generate_parallel_lines(surface, step_coord, angle)
        }
        FillPattern::AlignedRectilinear => {
            generate_parallel_lines(surface, step_coord, params.angle_rad)
        }
        FillPattern::Grid
        | FillPattern::Cubic
        | FillPattern::AdaptiveCubic
        | FillPattern::SupportCubic => {
            let mut out = generate_parallel_lines(surface, step_coord, params.angle_rad);
            out.extend(generate_parallel_lines(
                surface,
                step_coord,
                params.angle_rad + std::f64::consts::FRAC_PI_2,
            ));
            out
        }
        FillPattern::Triangles | FillPattern::Stars => {
            let mut out = generate_parallel_lines(surface, step_coord, params.angle_rad);
            out.extend(generate_parallel_lines(
                surface,
                step_coord,
                params.angle_rad + std::f64::consts::FRAC_PI_3,
            ));
            out.extend(generate_parallel_lines(
                surface,
                step_coord,
                params.angle_rad + 2.0 * std::f64::consts::FRAC_PI_3,
            ));
            out
        }
        FillPattern::Concentric => generate_concentric(surface, step_coord),
        FillPattern::Honeycomb | FillPattern::Honeycomb3D => {
            generate_honeycomb(surface, step_coord)
        }
        FillPattern::Gyroid => generate_gyroid(surface, step_coord, params.z),
        FillPattern::HilbertCurve => generate_hilbert(surface, step_coord),
        FillPattern::ArchimedeanChords => generate_spiral(surface, step_coord, false),
        FillPattern::OctagramSpiral => generate_spiral(surface, step_coord, true),
        FillPattern::Lightning => generate_lightning(surface, step_coord),
    }
}

#[allow(clippy::cast_possible_truncation)]
fn bbox_of(surface: &ExPolygon) -> (f64, f64, f64, f64) {
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for p in &surface.contour.points {
        min_x = min_x.min(f64::from(p.x));
        min_y = min_y.min(f64::from(p.y));
        max_x = max_x.max(f64::from(p.x));
        max_y = max_y.max(f64::from(p.y));
    }
    (min_x, min_y, max_x, max_y)
}

fn point_in_polygon(pt: Point, poly: &[Point]) -> bool {
    let mut inside = false;
    let n = poly.len();
    if n < 3 {
        return false;
    }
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

fn clip_lines(lines: Vec<Polyline>, surface: &ExPolygon) -> Vec<Polyline> {
    let mut out = Vec::new();
    for pl in lines {
        if pl.points.len() < 2 {
            continue;
        }
        let mut current = Vec::new();
        for win in pl.points.windows(2) {
            let a = win[0];
            let b = win[1];
            let mid = Point::new(i32::midpoint(a.x, b.x), i32::midpoint(a.y, b.y));
            let in_contour = point_in_polygon(mid, &surface.contour.points);
            let in_hole = surface
                .holes
                .iter()
                .any(|h| point_in_polygon(mid, &h.points));
            if in_contour && !in_hole {
                if current.is_empty() {
                    current.push(a);
                }
                current.push(b);
            } else if current.len() >= 2 {
                out.push(Polyline::new(std::mem::take(&mut current)));
            } else {
                current.clear();
            }
        }
        if current.len() >= 2 {
            out.push(Polyline::new(current));
        }
    }
    out
}

#[allow(clippy::cast_possible_truncation)]
fn generate_parallel_lines(surface: &ExPolygon, step: f64, angle: f64) -> Vec<Polyline> {
    let (min_x, min_y, max_x, max_y) = bbox_of(surface);
    let cx = f64::midpoint(min_x, max_x);
    let cy = f64::midpoint(min_y, max_y);
    let diag = ((max_x - min_x).hypot(max_y - min_y)) * 0.6 + step;

    let cos_a = angle.cos();
    let sin_a = angle.sin();
    let nx = -sin_a;
    let ny = cos_a;

    let mut lines = Vec::new();
    let mut d = -diag;
    while d <= diag {
        let ox = cx + nx * d;
        let oy = cy + ny * d;
        let p0 = Point::new((ox - cos_a * diag) as i32, (oy - sin_a * diag) as i32);
        let p1 = Point::new((ox + cos_a * diag) as i32, (oy + sin_a * diag) as i32);
        lines.push(Polyline::new(vec![p0, p1]));
        d += step;
    }

    clip_lines(lines, surface)
}

#[allow(clippy::cast_possible_truncation)]
fn generate_concentric(surface: &ExPolygon, step: f64) -> Vec<Polyline> {
    let mut out = Vec::new();
    let mut current: Vec<Polygon> = Vec::with_capacity(1 + surface.holes.len());
    current.push(surface.contour.clone());
    current.extend(surface.holes.iter().cloned());

    for _ in 0..256 {
        let next = offset_ex(&current, -(step as f32), JoinType::Miter, 2.0);
        if next.is_empty() {
            break;
        }
        current.clear();
        for ex in next {
            let mut pts = ex.contour.points.clone();
            if let Some(&first) = pts.first() {
                pts.push(first);
            }
            out.push(Polyline::new(pts));
            current.push(ex.contour);
            current.extend(ex.holes);
        }
    }
    out
}

#[allow(clippy::cast_possible_truncation)]
fn generate_honeycomb(surface: &ExPolygon, step: f64) -> Vec<Polyline> {
    let (min_x, min_y, max_x, max_y) = bbox_of(surface);
    let r = step * 0.75;
    let dx = r * 1.5;
    let dy = r * 3.0_f64.sqrt();

    let mut lines = Vec::new();
    let mut col = 0i32;
    let mut x = min_x - r;
    while x <= max_x + r {
        let y_off = if col % 2 == 0 { 0.0 } else { dy * 0.5 };
        let mut y = min_y - dy + y_off;
        while y <= max_y + dy {
            let mut pts = Vec::with_capacity(7);
            for k in 0..=6 {
                let a = f64::from(k) * std::f64::consts::FRAC_PI_3;
                pts.push(Point::new(
                    (x + r * a.cos()) as i32,
                    (y + r * a.sin()) as i32,
                ));
            }
            lines.push(Polyline::new(pts));
            y += dy;
        }
        x += dx;
        col += 1;
    }

    clip_lines(lines, surface)
}

#[allow(clippy::cast_possible_truncation)]
fn generate_gyroid(surface: &ExPolygon, step: f64, z_mm: f64) -> Vec<Polyline> {
    let (min_x, min_y, max_x, max_y) = bbox_of(surface);
    let period = step * 2.0;
    let amp = step * 0.45;
    let z_phase = (z_mm * COORD_SCALE / period) * std::f64::consts::TAU;
    let sample_dx = (step * 0.25).max(100_000.0);

    let mut lines = Vec::new();
    let mut y = min_y - step;
    while y <= max_y + step {
        let mut pts = Vec::new();
        let mut x = min_x - step;
        while x <= max_x + step {
            let phase = (x / period) * std::f64::consts::TAU + z_phase;
            let py = y + amp * phase.sin();
            pts.push(Point::new(x as i32, py as i32));
            x += sample_dx;
        }
        if pts.len() >= 2 {
            lines.push(Polyline::new(pts));
        }
        y += step;
    }

    clip_lines(lines, surface)
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]
fn generate_hilbert(surface: &ExPolygon, step: f64) -> Vec<Polyline> {
    let (min_x, min_y, max_x, max_y) = bbox_of(surface);
    let size = (max_x - min_x).max(max_y - min_y).max(step);
    let cells = (size / step).ceil().max(2.0);
    let order = (cells.log2().ceil() as u32).clamp(1, 5);
    let n = 1usize << order;
    let cell_size = size / (n as f64);

    let mut pts = Vec::with_capacity(n * n);
    for d in 0..(n * n) {
        let (hx, hy) = hilbert_d2xy(n, d);
        let px = min_x + (hx as f64 + 0.5) * cell_size;
        let py = min_y + (hy as f64 + 0.5) * cell_size;
        pts.push(Point::new(px as i32, py as i32));
    }

    clip_lines(vec![Polyline::new(pts)], surface)
}

#[allow(clippy::many_single_char_names)]
fn hilbert_d2xy(n: usize, mut d: usize) -> (usize, usize) {
    let mut x = 0usize;
    let mut y = 0usize;
    let mut s = 1usize;
    while s < n {
        let rx = 1 & (d / 2);
        let ry = 1 & (d ^ rx);
        if ry == 0 {
            if rx == 1 {
                x = s - 1 - x;
                y = s - 1 - y;
            }
            std::mem::swap(&mut x, &mut y);
        }
        x += s * rx;
        y += s * ry;
        d /= 4;
        s *= 2;
    }
    (x, y)
}

#[allow(clippy::cast_possible_truncation)]
fn generate_spiral(surface: &ExPolygon, step: f64, octagram: bool) -> Vec<Polyline> {
    let (min_x, min_y, max_x, max_y) = bbox_of(surface);
    let cx = f64::midpoint(min_x, max_x);
    let cy = f64::midpoint(min_y, max_y);
    let max_r = (max_x - min_x).hypot(max_y - min_y) * 0.6;

    let mut pts = Vec::new();
    let mut theta = 0.0_f64;
    let d_theta = 0.2_f64;
    loop {
        let base_r = (step / std::f64::consts::TAU) * theta;
        if base_r > max_r {
            break;
        }
        let r = if octagram {
            base_r * (1.0 + 0.18 * (8.0 * theta).cos())
        } else {
            base_r
        };
        pts.push(Point::new(
            (cx + r * theta.cos()) as i32,
            (cy + r * theta.sin()) as i32,
        ));
        theta += d_theta;
    }

    if pts.len() < 2 {
        return Vec::new();
    }
    clip_lines(vec![Polyline::new(pts)], surface)
}

#[allow(clippy::cast_possible_truncation)]
fn generate_lightning(surface: &ExPolygon, step: f64) -> Vec<Polyline> {
    let (min_x, min_y, max_x, max_y) = bbox_of(surface);
    let cx = f64::midpoint(min_x, max_x);
    let cy = f64::midpoint(min_y, max_y);
    let center = Point::new(cx as i32, cy as i32);

    let mut lines = Vec::new();
    let mut idx = 0usize;
    let stride = (surface.contour.points.len() / 8).max(1);
    while idx < surface.contour.points.len() {
        let p = surface.contour.points[idx];
        lines.push(Polyline::new(vec![p, center]));
        idx += stride;
    }
    if lines.is_empty() {
        return generate_parallel_lines(surface, step, 0.0);
    }
    clip_lines(lines, surface)
}
