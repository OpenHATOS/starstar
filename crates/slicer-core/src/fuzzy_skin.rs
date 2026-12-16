// Ported from PrusaSlicer 2.9.7 `src/libslic3r/PerimeterGenerator.cpp` (fuzzy skin).
//
// Copyright (c) Prusa Research a.s. — AGPLv3.

use starstar_slicer_config::flat::FlatConfig;
use starstar_slicer_config::value::Value;
use starstar_slicer_geom::Point;

const COORD_SCALE: f64 = 1_000_000.0;

/// `FuzzySkinType` in `PrintConfig.hpp` (`fuzzy_skin`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FuzzySkinType {
    #[default]
    None,
    External,
    All,
}

impl FuzzySkinType {
    /// Parses `fuzzy_skin` config string (`"none"`, `"external"`, `"all"`).
    #[must_use]
    pub fn from_config_str(s: &str) -> Self {
        match s.to_ascii_lowercase().as_str() {
            "external" => Self::External,
            "all" => Self::All,
            _ => Self::None,
        }
    }
}

/// Extracted fuzzy skin configuration from `FlatConfig`.
#[derive(Debug, Clone, Copy)]
pub struct FuzzySkinConfig {
    pub fuzzy_skin: FuzzySkinType,
    pub thickness: f64,
    pub point_dist: f64,
}

impl Default for FuzzySkinConfig {
    fn default() -> Self {
        Self {
            fuzzy_skin: FuzzySkinType::None,
            thickness: 0.3,
            point_dist: 0.8,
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

impl FuzzySkinConfig {
    /// Extracts fuzzy skin settings from `FlatConfig`.
    #[must_use]
    pub fn from_config(config: &FlatConfig) -> Self {
        let def = Self::default();
        let fuzzy_skin = match config.get("fuzzy_skin") {
            Some(Value::String(s) | Value::Enum(s)) => FuzzySkinType::from_config_str(s),
            _ => def.fuzzy_skin,
        };
        Self {
            fuzzy_skin,
            thickness: cfg_f64(config, "fuzzy_skin_thickness", def.thickness),
            point_dist: cfg_f64(config, "fuzzy_skin_point_dist", def.point_dist),
        }
    }
}

/// Applies deterministic fuzzy-skin normal displacement to `polygon` when enabled.
#[must_use]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]
pub fn apply_fuzzy_skin(
    polygon: &[Point],
    config: &FuzzySkinConfig,
    is_external: bool,
    seed: u64,
) -> Vec<Point> {
    let active = match config.fuzzy_skin {
        FuzzySkinType::None => false,
        FuzzySkinType::External => is_external,
        FuzzySkinType::All => true,
    };
    if !active || polygon.len() < 3 || config.thickness <= 0.0 || config.point_dist <= 0.0 {
        return polygon.to_vec();
    }

    let mut out = Vec::new();
    let mut state = seed ^ 0x9e37_79b9_7f4a_7c15;
    let n = polygon.len();

    for i in 0..n {
        let a = polygon[i];
        let b = polygon[(i + 1) % n];
        out.push(a);

        let dx = f64::from(b.x - a.x) / COORD_SCALE;
        let dy = f64::from(b.y - a.y) / COORD_SCALE;
        let len = dx.hypot(dy);
        if len <= config.point_dist {
            continue;
        }

        let nx = -dy / len;
        let ny = dx / len;
        let steps = (len / config.point_dist).floor() as usize;
        for s in 1..steps {
            let t = (s as f64) / (steps as f64);
            let bx = f64::from(a.x) + f64::from(b.x - a.x) * t;
            let by = f64::from(a.y) + f64::from(b.y - a.y) * t;

            state = splitmix64(state);
            let unit = ((state >> 11) as f64) / ((1u64 << 53) as f64);
            let offset_mm = (unit * 2.0 - 1.0) * config.thickness;
            let ox = offset_mm * COORD_SCALE * nx;
            let oy = offset_mm * COORD_SCALE * ny;
            out.push(Point::new((bx + ox) as i32, (by + oy) as i32));
        }
    }

    out
}

fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}
