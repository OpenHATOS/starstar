// Ported from PrusaSlicer 2.9.7 `src/libslic3r/GCode/GCodeProcessor.cpp`
// (`M73` progress insertion) and `src/libslic3r/GCode.cpp` (filament & time stats footer).
//
// Copyright (c) Prusa Research a.s. — AGPLv3.

use std::fmt::Write as _;

use starstar_slicer_config::flat::FlatConfig;
use starstar_slicer_config::value::Value;

use crate::time_estimator::{GCodeTimeEstimator, TimeEstimateResult};

/// Filament usage and cost statistics.
#[derive(Debug, Clone, Copy)]
pub struct FilamentStats {
    pub used_mm: f64,
    pub used_cm3: f64,
    pub used_g: f64,
    pub cost: f64,
}

fn cfg_f64(config: &FlatConfig, key: &str, default: f64) -> f64 {
    match config.get(key) {
        Some(Value::Float(Some(v))) => *v,
        Some(Value::Floats(vs)) => vs.first().and_then(|v| *v).unwrap_or(default),
        _ => default,
    }
}

impl FilamentStats {
    /// Computes filament volume, weight, and cost from `total_filament_mm` and `FlatConfig`.
    #[must_use]
    pub fn from_config(config: &FlatConfig, total_filament_mm: f64) -> Self {
        let diameter = cfg_f64(config, "filament_diameter", 1.75);
        let density = cfg_f64(config, "filament_density", 1.24);
        let cost_per_kg = cfg_f64(config, "filament_cost", 0.0);

        let radius = diameter * 0.5;
        let area_mm2 = std::f64::consts::PI * radius * radius;
        let used_cm3 = (total_filament_mm * area_mm2) * 0.001;
        let used_g = used_cm3 * density;
        let cost = used_g * 0.001 * cost_per_kg;

        Self {
            used_mm: total_filament_mm,
            used_cm3,
            used_g,
            cost,
        }
    }
}

/// Inserts `M73 P<pct> R<rem_min>` (and `M73 Q<pct> S<rem_min>` for stealth mode)
/// into `gcode` based on `TimeEstimateResult`.
#[must_use]
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub fn insert_m73_progress(
    gcode: &str,
    estimate: &TimeEstimateResult,
    remaining_times: bool,
) -> String {
    if !remaining_times || estimate.normal_time_s <= 0.0 || estimate.normal_line_times.is_empty() {
        return gcode.to_owned();
    }

    let total_n = estimate.normal_time_s;
    let total_s = estimate.stealth_time_s.unwrap_or(0.0);
    let has_stealth = estimate.stealth_time_s.is_some() && total_s > 0.0;

    let mut out = String::with_capacity(gcode.len() + 256);
    let mut cursor = 0usize;
    let mut last_normal: Option<(u32, u32)> = None;
    let mut last_stealth: Option<(u32, u32)> = None;

    for (idx, &(offset, t_n)) in estimate.normal_line_times.iter().enumerate() {
        if offset > cursor && offset <= gcode.len() {
            out.push_str(&gcode[cursor..offset]);
            cursor = offset;
        }

        let pct_n = ((t_n / total_n) * 100.0).round().clamp(0.0, 100.0) as u32;
        let rem_n = ((total_n - t_n).max(0.0) / 60.0).ceil() as u32;
        if last_normal != Some((pct_n, rem_n)) {
            let _ = writeln!(out, "M73 P{pct_n} R{rem_n}");
            last_normal = Some((pct_n, rem_n));
        }

        if has_stealth && let Some(&(_, t_s)) = estimate.stealth_line_times.get(idx) {
            let pct_s = ((t_s / total_s) * 100.0).round().clamp(0.0, 100.0) as u32;
            let rem_s = ((total_s - t_s).max(0.0) / 60.0).ceil() as u32;
            if last_stealth != Some((pct_s, rem_s)) {
                let _ = writeln!(out, "M73 Q{pct_s} S{rem_s}");
                last_stealth = Some((pct_s, rem_s));
            }
        }
    }

    if cursor < gcode.len() {
        out.push_str(&gcode[cursor..]);
    }
    if !out.ends_with('\n') {
        out.push('\n');
    }
    out.push_str("M73 P100 R0\n");
    if has_stealth {
        out.push_str("M73 Q100 S0\n");
    }

    out
}

/// Formats the PrusaSlicer-compatible filament, cost, and estimated printing time footer block.
#[must_use]
pub fn format_stats_block(config: &FlatConfig, estimate: &TimeEstimateResult) -> String {
    let stats = FilamentStats::from_config(config, estimate.total_filament_mm);
    let mut out = String::new();

    let _ = writeln!(out, "; filament used [mm] = {:.2}", stats.used_mm);
    let _ = writeln!(out, "; filament used [cm3] = {:.2}", stats.used_cm3);
    if stats.used_g > 0.0 {
        let _ = writeln!(out, "; filament used [g] = {:.2}", stats.used_g);
    }
    if stats.cost > 0.0 {
        let _ = writeln!(out, "; filament cost = {:.2}", stats.cost);
    }
    if stats.used_g > 0.0 {
        let _ = writeln!(out, "; total filament used [g] = {:.2}", stats.used_g);
    }
    if stats.cost > 0.0 {
        let _ = writeln!(out, "; total filament cost = {:.2}", stats.cost);
    }

    let normal_str = GCodeTimeEstimator::format_time_short(estimate.normal_time_s);
    let _ = writeln!(
        out,
        "; estimated printing time (normal mode) = {normal_str}"
    );
    if let Some(stealth_s) = estimate.stealth_time_s {
        let stealth_str = GCodeTimeEstimator::format_time_short(stealth_s);
        let _ = writeln!(
            out,
            "; estimated printing time (silent mode) = {stealth_str}"
        );
    }

    out
}
