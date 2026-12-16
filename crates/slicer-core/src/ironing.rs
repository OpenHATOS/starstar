// Ported from PrusaSlicer 2.9.7 `src/libslic3r/Layer.cpp` (`make_ironing`).
//
// Copyright (c) Prusa Research a.s. — AGPLv3.

use starstar_slicer_config::flat::FlatConfig;
use starstar_slicer_config::value::Value;
use starstar_slicer_geom::{ExPolygon, Polyline};

use crate::fill_patterns::{FillParams, FillPattern, generate_fill};

/// `IroningType` in `PrintConfig.hpp`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum IroningType {
    #[default]
    TopSurfaces,
    TopmostOnly,
    AllSolid,
}

impl IroningType {
    /// Parses `ironing_type` config value (`"top"`, `"topmost"`, `"solid"`).
    #[must_use]
    pub fn from_config_str(s: &str) -> Self {
        match s.to_ascii_lowercase().as_str() {
            "topmost" => Self::TopmostOnly,
            "solid" => Self::AllSolid,
            _ => Self::TopSurfaces,
        }
    }
}

/// Extracted ironing configuration from `FlatConfig`.
#[derive(Debug, Clone, Copy)]
pub struct IroningConfig {
    pub enabled: bool,
    pub ironing_type: IroningType,
    pub flowrate: f64,
    pub spacing: f64,
    pub speed: f64,
    pub angle_deg: f64,
}

impl Default for IroningConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            ironing_type: IroningType::TopSurfaces,
            flowrate: 15.0,
            spacing: 0.1,
            speed: 15.0,
            angle_deg: -1.0,
        }
    }
}

fn cfg_f64(config: &FlatConfig, key: &str, default: f64) -> f64 {
    match config.get(key) {
        Some(Value::Float(Some(v)) | Value::Percent(Some(v))) => *v,
        Some(Value::Floats(vs)) => vs.first().and_then(|v| *v).unwrap_or(default),
        _ => default,
    }
}

impl IroningConfig {
    /// Extracts ironing settings from `FlatConfig`.
    #[must_use]
    pub fn from_config(config: &FlatConfig) -> Self {
        let def = Self::default();
        let enabled = matches!(config.get("ironing"), Some(Value::Bool(true)));
        let ironing_type = match config.get("ironing_type") {
            Some(Value::String(s) | Value::Enum(s)) => IroningType::from_config_str(s),
            _ => def.ironing_type,
        };
        Self {
            enabled,
            ironing_type,
            flowrate: cfg_f64(config, "ironing_flowrate", def.flowrate),
            spacing: cfg_f64(config, "ironing_spacing", def.spacing),
            speed: cfg_f64(config, "ironing_speed", def.speed),
            angle_deg: cfg_f64(config, "ironing_angle", def.angle_deg),
        }
    }
}

/// Generates ironing passes for `surface` if `config` enables ironing for the surface kind.
#[must_use]
pub fn generate_ironing_paths(
    surface: &ExPolygon,
    config: &IroningConfig,
    fill_angle_deg: f64,
    layer_id: usize,
    is_topmost: bool,
    is_top: bool,
    is_solid: bool,
) -> Vec<Polyline> {
    if !config.enabled || config.spacing <= 0.0 || config.flowrate <= 0.0 {
        return Vec::new();
    }
    let eligible = match config.ironing_type {
        IroningType::TopSurfaces => is_top,
        IroningType::TopmostOnly => is_topmost,
        IroningType::AllSolid => is_solid || is_top,
    };
    if !eligible {
        return Vec::new();
    }

    let angle_deg = if config.angle_deg >= 0.0 {
        config.angle_deg
    } else {
        fill_angle_deg + 90.0
    };
    let params = FillParams {
        density: 1.0,
        spacing: config.spacing,
        angle_rad: angle_deg.to_radians(),
        layer_id,
        z: 0.0,
        dont_connect: false,
    };
    generate_fill(FillPattern::Rectilinear, surface, &params)
}

/// Computes `mm^3/mm` extrusion rate for an ironing pass.
#[must_use]
pub fn ironing_mm3_per_mm(spacing: f64, layer_height: f64, flowrate_pct: f64) -> f64 {
    spacing * layer_height * (flowrate_pct * 0.01)
}
