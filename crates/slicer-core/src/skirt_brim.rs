// Ported from PrusaSlicer 2.9.7 `src/libslic3r/Print.cpp` (`_make_skirt`) and
// `src/libslic3r/Brim.cpp` (`make_brim`).
//
// Copyright (c) Prusa Research a.s. / Slic3r contributors — AGPLv3.

use starstar_slicer_config::flat::FlatConfig;
use starstar_slicer_config::value::Value;
use starstar_slicer_geom::clipper::JoinType;
use starstar_slicer_geom::clipper_utils::offset_ex;
use starstar_slicer_geom::{ExPolygon, Polygon};

const COORD_SCALE: f64 = 1_000_000.0;

/// `BrimType` in `PrintConfig.hpp`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BrimType {
    NoBrim,
    #[default]
    OuterOnly,
    InnerOnly,
    OuterAndInner,
}

impl BrimType {
    /// Parses `brim_type` config string (`"no_brim"`, `"outer_only"`, `"inner_only"`, `"outer_and_inner"`).
    #[must_use]
    pub fn from_config_str(s: &str) -> Self {
        match s.to_ascii_lowercase().as_str() {
            "no_brim" => Self::NoBrim,
            "inner_only" => Self::InnerOnly,
            "outer_and_inner" => Self::OuterAndInner,
            _ => Self::OuterOnly,
        }
    }
}

/// Extracted skirt and brim configuration from `FlatConfig`.
#[derive(Debug, Clone, Copy)]
pub struct SkirtBrimConfig {
    pub skirts: usize,
    pub skirt_distance: f64,
    pub skirt_height: usize,
    pub min_skirt_length: f64,
    pub brim_width: f64,
    pub brim_separation: f64,
    pub brim_type: BrimType,
    pub spacing: f64,
}

impl Default for SkirtBrimConfig {
    fn default() -> Self {
        Self {
            skirts: 1,
            skirt_distance: 2.0,
            skirt_height: 1,
            min_skirt_length: 4.0,
            brim_width: 0.0,
            brim_separation: 0.1,
            brim_type: BrimType::OuterOnly,
            spacing: 0.45,
        }
    }
}

fn cfg_f64(config: &FlatConfig, key: &str, default: f64) -> f64 {
    match config.get(key) {
        Some(Value::Float(Some(v))) => *v,
        Some(Value::Floats(vs)) => vs.first().and_then(|v| *v).unwrap_or(default),
        _ => default,
    }
}

fn cfg_usize(config: &FlatConfig, key: &str, default: usize) -> usize {
    match config.get(key) {
        Some(Value::Int(Some(v))) => usize::try_from(*v).unwrap_or(default),
        Some(Value::Ints(vs)) => vs
            .first()
            .and_then(|v| *v)
            .and_then(|v| usize::try_from(v).ok())
            .unwrap_or(default),
        _ => default,
    }
}

impl SkirtBrimConfig {
    /// Extracts skirt and brim settings from `FlatConfig`.
    #[must_use]
    pub fn from_config(config: &FlatConfig) -> Self {
        let def = Self::default();
        let brim_type = match config.get("brim_type") {
            Some(Value::String(s) | Value::Enum(s)) => BrimType::from_config_str(s),
            _ => def.brim_type,
        };
        let nozzle = cfg_f64(config, "nozzle_diameter", 0.4);
        let first_w = cfg_f64(config, "first_layer_extrusion_width", 0.0);
        let spacing = if first_w > 0.0 {
            first_w
        } else {
            nozzle * 1.125
        };

        Self {
            skirts: cfg_usize(config, "skirts", def.skirts),
            skirt_distance: cfg_f64(config, "skirt_distance", def.skirt_distance),
            skirt_height: cfg_usize(config, "skirt_height", def.skirt_height),
            min_skirt_length: cfg_f64(config, "min_skirt_length", def.min_skirt_length),
            brim_width: cfg_f64(config, "brim_width", def.brim_width),
            brim_separation: cfg_f64(config, "brim_separation", def.brim_separation),
            brim_type,
            spacing,
        }
    }
}

/// Generates brim loops around `first_layer` contours (and/or inside holes).
#[must_use]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]
pub fn generate_brim(first_layer: &[ExPolygon], config: &SkirtBrimConfig) -> Vec<Polygon> {
    if first_layer.is_empty()
        || config.brim_width <= 0.0
        || config.spacing <= 0.0
        || config.brim_type == BrimType::NoBrim
    {
        return Vec::new();
    }

    let num_loops = (config.brim_width / config.spacing).round().max(1.0) as usize;
    let mut out = Vec::new();

    if matches!(
        config.brim_type,
        BrimType::OuterOnly | BrimType::OuterAndInner
    ) {
        let contours: Vec<Polygon> = first_layer.iter().map(|ex| ex.contour.clone()).collect();
        for i in 0..num_loops {
            let dist_mm = config.brim_separation + (i as f64 + 0.5) * config.spacing;
            let delta = (dist_mm * COORD_SCALE) as f32;
            for ex in offset_ex(&contours, delta, JoinType::Round, 2.0) {
                out.push(ex.contour);
            }
        }
    }

    if matches!(
        config.brim_type,
        BrimType::InnerOnly | BrimType::OuterAndInner
    ) {
        let holes: Vec<Polygon> = first_layer
            .iter()
            .flat_map(|ex| ex.holes.iter().cloned())
            .collect();
        if !holes.is_empty() {
            for i in 0..num_loops {
                let dist_mm = config.brim_separation + (i as f64 + 0.5) * config.spacing;
                let delta = -((dist_mm * COORD_SCALE) as f32);
                for ex in offset_ex(&holes, delta, JoinType::Round, 2.0) {
                    out.push(ex.contour);
                }
            }
        }
    }

    out
}

/// Generates skirt loops around `first_layer` outside any brim.
#[must_use]
#[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
pub fn generate_skirt(first_layer: &[ExPolygon], config: &SkirtBrimConfig) -> Vec<Polygon> {
    if first_layer.is_empty() || config.skirts == 0 || config.spacing <= 0.0 {
        return Vec::new();
    }

    let contours: Vec<Polygon> = first_layer.iter().map(|ex| ex.contour.clone()).collect();
    let mut out = Vec::new();
    let mut total_len_mm = 0.0_f64;
    let mut loop_idx = 0usize;

    while loop_idx < config.skirts || (total_len_mm < config.min_skirt_length && loop_idx < 64) {
        let dist_mm =
            config.brim_width + config.skirt_distance + (loop_idx as f64 + 0.5) * config.spacing;
        let delta = (dist_mm * COORD_SCALE) as f32;
        let offset_polys = offset_ex(&contours, delta, JoinType::Round, 2.0);
        if offset_polys.is_empty() {
            break;
        }
        for ex in offset_polys {
            total_len_mm += polygon_length_mm(&ex.contour);
            out.push(ex.contour);
        }
        loop_idx += 1;
    }

    out
}

fn polygon_length_mm(poly: &Polygon) -> f64 {
    let n = poly.points.len();
    if n < 2 {
        return 0.0;
    }
    let mut len = 0.0_f64;
    for i in 0..n {
        let a = poly.points[i];
        let b = poly.points[(i + 1) % n];
        let dx = f64::from(b.x - a.x) / COORD_SCALE;
        let dy = f64::from(b.y - a.y) / COORD_SCALE;
        len += dx.hypot(dy);
    }
    len
}
