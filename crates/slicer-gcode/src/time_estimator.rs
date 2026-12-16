// Ported from PrusaSlicer 2.9.7 `src/libslic3r/GCode/GCodeProcessor.hpp` and
// `src/libslic3r/GCode/GCodeProcessor.cpp` (`TimeMachine`, `TimeBlock`, `TimeProcessor`).
//
// Copyright (c) Prusa Research a.s. — AGPLv3.

use std::fmt::Write as _;

use starstar_slicer_config::flat::FlatConfig;
use starstar_slicer_config::value::Value;

const DEFAULT_MAX_FEEDRATE: [f32; 4] = [500.0, 500.0, 12.0, 120.0];
const DEFAULT_MAX_ACCEL: [f32; 4] = [9000.0, 9000.0, 500.0, 10000.0];
const DEFAULT_MAX_JERK: [f32; 4] = [10.0, 10.0, 0.2, 2.5];

/// Print time estimation mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrintEstimatedTimeMode {
    Normal,
    Stealth,
}

/// Machine kinematic limits for time estimation.
#[derive(Debug, Clone)]
pub struct MachineLimits {
    pub max_feedrate: [f32; 4],
    pub max_acceleration: [f32; 4],
    pub max_print_acceleration: f32,
    pub max_retract_acceleration: f32,
    pub max_travel_acceleration: f32,
    pub max_jerk: [f32; 4],
    pub min_feedrate: f32,
    pub min_travel_feedrate: f32,
}

impl Default for MachineLimits {
    fn default() -> Self {
        Self {
            max_feedrate: DEFAULT_MAX_FEEDRATE,
            max_acceleration: DEFAULT_MAX_ACCEL,
            max_print_acceleration: 1500.0,
            max_retract_acceleration: 1500.0,
            max_travel_acceleration: 1500.0,
            max_jerk: DEFAULT_MAX_JERK,
            min_feedrate: 0.0,
            min_travel_feedrate: 0.0,
        }
    }
}

#[allow(clippy::cast_possible_truncation)]
fn cfg_f32s(config: &FlatConfig, key: &str, default: &[f32]) -> Vec<f32> {
    match config.get(key) {
        Some(Value::Floats(vs)) if !vs.is_empty() => vs
            .iter()
            .enumerate()
            .map(|(i, v)| v.map_or_else(|| default.get(i).copied().unwrap_or(0.0), |x| x as f32))
            .collect(),
        Some(Value::Float(Some(v))) => vec![*v as f32],
        _ => default.to_vec(),
    }
}

fn fill_4(vals: &[f32], default: [f32; 4]) -> [f32; 4] {
    [
        vals.first().copied().unwrap_or(default[0]),
        vals.get(1).copied().unwrap_or(default[1]),
        vals.get(2).copied().unwrap_or(default[2]),
        vals.get(3).copied().unwrap_or(default[3]),
    ]
}

impl MachineLimits {
    /// Extracts machine limits from `FlatConfig` for the given mode (`Normal` or `Stealth`).
    #[must_use]
    #[allow(clippy::too_many_lines)]
    pub fn from_config(config: &FlatConfig, mode: PrintEstimatedTimeMode) -> Self {
        let suffix = match mode {
            PrintEstimatedTimeMode::Normal => "",
            PrintEstimatedTimeMode::Stealth => "_stealth",
        };

        let feed = cfg_f32s(
            config,
            &format!("machine_max_feedrate_x{suffix}"),
            &[DEFAULT_MAX_FEEDRATE[0]],
        );
        let feed_y = cfg_f32s(
            config,
            &format!("machine_max_feedrate_y{suffix}"),
            &[DEFAULT_MAX_FEEDRATE[1]],
        );
        let feed_z = cfg_f32s(
            config,
            &format!("machine_max_feedrate_z{suffix}"),
            &[DEFAULT_MAX_FEEDRATE[2]],
        );
        let feed_e = cfg_f32s(
            config,
            &format!("machine_max_feedrate_e{suffix}"),
            &[DEFAULT_MAX_FEEDRATE[3]],
        );

        let accel_x = cfg_f32s(
            config,
            &format!("machine_max_acceleration_x{suffix}"),
            &[DEFAULT_MAX_ACCEL[0]],
        );
        let accel_y = cfg_f32s(
            config,
            &format!("machine_max_acceleration_y{suffix}"),
            &[DEFAULT_MAX_ACCEL[1]],
        );
        let accel_z = cfg_f32s(
            config,
            &format!("machine_max_acceleration_z{suffix}"),
            &[DEFAULT_MAX_ACCEL[2]],
        );
        let accel_e = cfg_f32s(
            config,
            &format!("machine_max_acceleration_e{suffix}"),
            &[DEFAULT_MAX_ACCEL[3]],
        );

        let jerk_x = cfg_f32s(
            config,
            &format!("machine_max_jerk_x{suffix}"),
            &[DEFAULT_MAX_JERK[0]],
        );
        let jerk_y = cfg_f32s(
            config,
            &format!("machine_max_jerk_y{suffix}"),
            &[DEFAULT_MAX_JERK[1]],
        );
        let jerk_z = cfg_f32s(
            config,
            &format!("machine_max_jerk_z{suffix}"),
            &[DEFAULT_MAX_JERK[2]],
        );
        let jerk_e = cfg_f32s(
            config,
            &format!("machine_max_jerk_e{suffix}"),
            &[DEFAULT_MAX_JERK[3]],
        );

        let extruding = cfg_f32s(
            config,
            &format!("machine_max_acceleration_extruding{suffix}"),
            &[1500.0],
        );
        let retracting = cfg_f32s(
            config,
            &format!("machine_max_acceleration_retracting{suffix}"),
            &[1500.0],
        );
        let travel = cfg_f32s(
            config,
            &format!("machine_max_acceleration_travel{suffix}"),
            &[1500.0],
        );
        let min_feed = cfg_f32s(
            config,
            &format!("machine_min_extruding_rate{suffix}"),
            &[0.0],
        );
        let min_travel = cfg_f32s(config, &format!("machine_min_travel_rate{suffix}"), &[0.0]);

        Self {
            max_feedrate: fill_4(
                &[feed[0], feed_y[0], feed_z[0], feed_e[0]],
                DEFAULT_MAX_FEEDRATE,
            ),
            max_acceleration: fill_4(
                &[accel_x[0], accel_y[0], accel_z[0], accel_e[0]],
                DEFAULT_MAX_ACCEL,
            ),
            max_print_acceleration: extruding[0],
            max_retract_acceleration: retracting[0],
            max_travel_acceleration: travel[0],
            max_jerk: fill_4(
                &[jerk_x[0], jerk_y[0], jerk_z[0], jerk_e[0]],
                DEFAULT_MAX_JERK,
            ),
            min_feedrate: min_feed[0],
            min_travel_feedrate: min_travel[0],
        }
    }
}

/// Trapezoid velocity profile block (`GCodeProcessor::TimeBlock`).
#[derive(Debug, Clone)]
pub struct TimeBlock {
    pub distance: f32,
    pub acceleration: f32,
    pub entry_feedrate: f32,
    pub cruise_feedrate: f32,
    pub exit_feedrate: f32,
    pub safe_feedrate: f32,
    pub direction: [f32; 4],
    pub accelerate_until: f32,
    pub decelerate_after: f32,
}

impl TimeBlock {
    /// Computes the trapezoid acceleration/cruise/deceleration distances.
    pub fn calculate_trapezoid(&mut self) {
        if self.distance <= 0.0 || self.acceleration <= 0.0 {
            self.accelerate_until = 0.0;
            self.decelerate_after = self.distance;
            return;
        }
        let inv_2a = 0.5 / self.acceleration;
        let mut accel_dist = (self.cruise_feedrate * self.cruise_feedrate
            - self.entry_feedrate * self.entry_feedrate)
            * inv_2a;
        let mut decel_dist = (self.cruise_feedrate * self.cruise_feedrate
            - self.exit_feedrate * self.exit_feedrate)
            * inv_2a;
        accel_dist = accel_dist.max(0.0);
        decel_dist = decel_dist.max(0.0);

        let plateau = self.distance - accel_dist - decel_dist;
        if plateau < 0.0 {
            let half_excess = plateau * 0.5;
            accel_dist = (accel_dist + half_excess).max(0.0);
            decel_dist = (self.distance - accel_dist).max(0.0);
            let v_peak_sq =
                self.entry_feedrate * self.entry_feedrate + 2.0 * self.acceleration * accel_dist;
            self.cruise_feedrate = v_peak_sq.max(0.0).sqrt();
        }
        self.accelerate_until = accel_dist;
        self.decelerate_after = (self.distance - decel_dist).max(accel_dist);
    }

    /// Returns the estimated duration of this block in seconds.
    #[must_use]
    pub fn time(&self) -> f32 {
        if self.distance <= 0.0 {
            return 0.0;
        }
        if self.acceleration <= 0.0 || self.cruise_feedrate <= 0.0 {
            return if self.cruise_feedrate > 0.0 {
                self.distance / self.cruise_feedrate
            } else {
                0.0
            };
        }

        let accel_dist = self.accelerate_until;
        let decel_dist = (self.distance - self.decelerate_after).max(0.0);
        let cruise_dist = (self.decelerate_after - accel_dist).max(0.0);

        let t_accel = if self.cruise_feedrate + self.entry_feedrate > 0.0 {
            2.0 * accel_dist / (self.cruise_feedrate + self.entry_feedrate)
        } else {
            0.0
        };
        let t_cruise = if self.cruise_feedrate > 0.0 {
            cruise_dist / self.cruise_feedrate
        } else {
            0.0
        };
        let t_decel = if self.cruise_feedrate + self.exit_feedrate > 0.0 {
            2.0 * decel_dist / (self.cruise_feedrate + self.exit_feedrate)
        } else {
            0.0
        };

        t_accel + t_cruise + t_decel
    }
}

/// Time-estimation state machine for a single kinematic mode.
#[derive(Debug, Clone)]
pub struct TimeMachine {
    pub limits: MachineLimits,
    pub pos: [f32; 4],
    pub feedrate: f32,
    pub relative_e: bool,
    pub time: f32,
    pub layer_times: Vec<f32>,
    pub line_times: Vec<(usize, f32)>,
    pub total_filament_mm: f64,
    prev_dir: [f32; 4],
    prev_cruise: f32,
    last_layer_time: f32,
}

impl TimeMachine {
    /// Creates a new `TimeMachine` with the given `MachineLimits`.
    #[must_use]
    pub fn new(limits: MachineLimits, relative_e: bool) -> Self {
        Self {
            limits,
            pos: [0.0; 4],
            feedrate: 0.0,
            relative_e,
            time: 0.0,
            layer_times: Vec::new(),
            line_times: Vec::new(),
            total_filament_mm: 0.0,
            prev_dir: [0.0; 4],
            prev_cruise: 0.0,
            last_layer_time: 0.0,
        }
    }

    /// Processes a full G-code string, accumulating time, per-layer times, and line timestamps.
    pub fn process_gcode(&mut self, gcode: &str) {
        let mut offset = 0usize;
        for raw_line in gcode.split_inclusive('\n') {
            let line_start = offset;
            offset += raw_line.len();
            let line = raw_line.trim();
            if line.is_empty() {
                continue;
            }

            if line.starts_with(";LAYER_CHANGE") {
                let dt = self.time - self.last_layer_time;
                if !self.layer_times.is_empty() || dt > 0.0 {
                    self.layer_times.push(dt);
                }
                self.last_layer_time = self.time;
                continue;
            }

            if line.starts_with("G0 ") || line.starts_with("G1 ") {
                self.process_move(line);
                self.line_times.push((line_start, self.time));
            } else if line.starts_with("G4 ") {
                self.process_dwell(line);
                self.line_times.push((line_start, self.time));
            } else if line.starts_with("G92 ") {
                for tok in line.split_whitespace().skip(1) {
                    if let Some(v) = tok.strip_prefix('E').and_then(|s| s.parse::<f32>().ok()) {
                        self.pos[3] = v;
                    }
                }
            } else if line.starts_with("M204 ") {
                for tok in line.split_whitespace().skip(1) {
                    if let Some(v) = tok.strip_prefix('P').and_then(|s| s.parse::<f32>().ok()) {
                        self.limits.max_print_acceleration = v;
                    } else if let Some(v) =
                        tok.strip_prefix('R').and_then(|s| s.parse::<f32>().ok())
                    {
                        self.limits.max_retract_acceleration = v;
                    } else if let Some(v) =
                        tok.strip_prefix('T').and_then(|s| s.parse::<f32>().ok())
                    {
                        self.limits.max_travel_acceleration = v;
                    } else if let Some(v) =
                        tok.strip_prefix('S').and_then(|s| s.parse::<f32>().ok())
                    {
                        self.limits.max_print_acceleration = v;
                        self.limits.max_travel_acceleration = v;
                    }
                }
            }
        }

        let final_dt = self.time - self.last_layer_time;
        if final_dt > 0.0 {
            self.layer_times.push(final_dt);
        }
    }

    fn process_dwell(&mut self, line: &str) {
        for tok in line.split_whitespace().skip(1) {
            if let Some(v) = tok.strip_prefix('P').and_then(|s| s.parse::<f32>().ok()) {
                self.time += v * 0.001;
            } else if let Some(v) = tok.strip_prefix('S').and_then(|s| s.parse::<f32>().ok()) {
                self.time += v;
            }
        }
    }

    fn process_move(&mut self, line: &str) {
        let mut next = self.pos;
        let mut e_delta = 0.0_f32;

        for tok in line.split_whitespace().skip(1) {
            if tok.starts_with(';') {
                break;
            }
            if let Some(v) = tok.strip_prefix('X').and_then(|s| s.parse::<f32>().ok()) {
                next[0] = v;
            } else if let Some(v) = tok.strip_prefix('Y').and_then(|s| s.parse::<f32>().ok()) {
                next[1] = v;
            } else if let Some(v) = tok.strip_prefix('Z').and_then(|s| s.parse::<f32>().ok()) {
                next[2] = v;
            } else if let Some(v) = tok.strip_prefix('E').and_then(|s| s.parse::<f32>().ok()) {
                if self.relative_e {
                    e_delta = v;
                    next[3] = 0.0;
                } else {
                    e_delta = v - self.pos[3];
                    next[3] = v;
                }
            } else if let Some(v) = tok.strip_prefix('F').and_then(|s| s.parse::<f32>().ok()) {
                self.feedrate = v / 60.0;
            }
        }

        if e_delta > 0.0 {
            self.total_filament_mm += f64::from(e_delta);
        }

        let d = [
            next[0] - self.pos[0],
            next[1] - self.pos[1],
            next[2] - self.pos[2],
            e_delta,
        ];
        self.pos = next;

        let xyz_dist = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        let dist = if xyz_dist > 0.0 {
            xyz_dist
        } else {
            e_delta.abs()
        };
        if dist <= 0.0 || self.feedrate <= 0.0 {
            return;
        }

        let dir = [d[0] / dist, d[1] / dist, d[2] / dist, d[3] / dist];

        let mut cruise = self.feedrate;
        let mut accel = if xyz_dist > 0.0 {
            if e_delta > 0.0 {
                self.limits.max_print_acceleration
            } else {
                self.limits.max_travel_acceleration
            }
        } else {
            self.limits.max_retract_acceleration
        };

        for axis in 0..4 {
            let component = dir[axis].abs();
            if component > 1e-6 {
                cruise = cruise.min(self.limits.max_feedrate[axis] / component);
                accel = accel.min(self.limits.max_acceleration[axis] / component);
            }
        }

        let mut entry = cruise;
        for axis in 0..4 {
            let dv = (cruise * dir[axis] - self.prev_cruise * self.prev_dir[axis]).abs();
            let jerk = self.limits.max_jerk[axis];
            if dv > jerk && dv > 0.0 {
                entry = entry.min(cruise * (jerk / dv));
            }
        }

        let mut block = TimeBlock {
            distance: dist,
            acceleration: accel,
            entry_feedrate: entry,
            cruise_feedrate: cruise,
            exit_feedrate: entry,
            safe_feedrate: entry,
            direction: dir,
            accelerate_until: 0.0,
            decelerate_after: dist,
        };
        block.calculate_trapezoid();
        self.time += block.time();

        self.prev_dir = dir;
        self.prev_cruise = cruise;
    }
}

/// Combined time-estimation result for normal and optional stealth modes.
#[derive(Debug, Clone)]
pub struct TimeEstimateResult {
    pub normal_time_s: f32,
    pub stealth_time_s: Option<f32>,
    pub normal_layer_times_s: Vec<f32>,
    pub stealth_layer_times_s: Vec<f32>,
    pub total_filament_mm: f64,
    pub normal_line_times: Vec<(usize, f32)>,
    pub stealth_line_times: Vec<(usize, f32)>,
}

/// High-level G-code time estimator (`GCodeProcessor::TimeProcessor`).
#[derive(Debug, Clone)]
pub struct GCodeTimeEstimator {
    normal_limits: MachineLimits,
    stealth_limits: Option<MachineLimits>,
    relative_e: bool,
}

impl GCodeTimeEstimator {
    /// Creates a `GCodeTimeEstimator` from `FlatConfig`.
    #[must_use]
    pub fn new(config: &FlatConfig) -> Self {
        let normal_limits = MachineLimits::from_config(config, PrintEstimatedTimeMode::Normal);
        let has_stealth = matches!(config.get("silent_mode"), Some(Value::Bool(true)));
        let stealth_limits = has_stealth
            .then(|| MachineLimits::from_config(config, PrintEstimatedTimeMode::Stealth));
        let relative_e = matches!(
            config.get("use_relative_e_distances"),
            Some(Value::Bool(true))
        );
        Self {
            normal_limits,
            stealth_limits,
            relative_e,
        }
    }

    /// Estimates print time, per-layer times, and filament usage for the given G-code.
    #[must_use]
    pub fn process_gcode(&self, gcode: &str) -> TimeEstimateResult {
        let mut normal = TimeMachine::new(self.normal_limits.clone(), self.relative_e);
        normal.process_gcode(gcode);

        let (stealth_time_s, stealth_layer_times_s, stealth_line_times) =
            if let Some(limits) = &self.stealth_limits {
                let mut stealth = TimeMachine::new(limits.clone(), self.relative_e);
                stealth.process_gcode(gcode);
                (Some(stealth.time), stealth.layer_times, stealth.line_times)
            } else {
                (None, Vec::new(), Vec::new())
            };

        TimeEstimateResult {
            normal_time_s: normal.time,
            stealth_time_s,
            normal_layer_times_s: normal.layer_times,
            stealth_layer_times_s,
            total_filament_mm: normal.total_filament_mm,
            normal_line_times: normal.line_times,
            stealth_line_times,
        }
    }

    /// Formats seconds as `"Xd Xh Xm Xs"` matching `PrusaSlicer`'s `get_time_dhms`.
    #[must_use]
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    pub fn format_time_short(seconds: f32) -> String {
        let total = seconds.round().max(0.0) as u64;
        let days = total / 86_400;
        let hours = (total % 86_400) / 3_600;
        let minutes = (total % 3_600) / 60;
        let secs = total % 60;

        let mut out = String::new();
        if days > 0 {
            let _ = write!(out, "{days}d ");
        }
        if hours > 0 || days > 0 {
            let _ = write!(out, "{hours}h ");
        }
        if minutes > 0 || hours > 0 || days > 0 {
            let _ = write!(out, "{minutes}m ");
        }
        let _ = write!(out, "{secs}s");
        out
    }
}
