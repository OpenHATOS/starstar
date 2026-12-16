// Ported from PrusaSlicer 2.9.7 `src/libslic3r/GCode/CoolingBuffer.hpp` and
// `src/libslic3r/GCode/CoolingBuffer.cpp`.
//
// Copyright (c) Prusa Research a.s. / Slic3r contributors — AGPLv3.

use starstar_slicer_config::flat::FlatConfig;
use starstar_slicer_config::value::Value;

use crate::writer::{GCodeFlavor, GCodeWriter};

const DEFAULT_MIN_FAN_SPEED: u32 = 35;
const DEFAULT_MAX_FAN_SPEED: u32 = 100;
const DEFAULT_BRIDGE_FAN_SPEED: u32 = 100;
const DEFAULT_DISABLE_FAN_FIRST_LAYERS: u32 = 1;
const DEFAULT_FULL_FAN_SPEED_LAYER: u32 = 0;
const DEFAULT_SLOWDOWN_BELOW_LAYER_TIME: f64 = 15.0;
const DEFAULT_FAN_BELOW_LAYER_TIME: f64 = 100.0;
const DEFAULT_MIN_PRINT_SPEED: f64 = 10.0;

/// Extracted cooling and fan configuration per extruder.
#[derive(Debug, Clone)]
pub struct CoolingConfig {
    pub cooling: Vec<bool>,
    pub fan_always_on: Vec<bool>,
    pub disable_fan_first_layers: Vec<u32>,
    pub full_fan_speed_layer: Vec<u32>,
    pub min_fan_speed: Vec<u32>,
    pub max_fan_speed: Vec<u32>,
    pub bridge_fan_speed: Vec<u32>,
    pub slowdown_below_layer_time: Vec<f64>,
    pub fan_below_layer_time: Vec<f64>,
    pub min_print_speed: Vec<f64>,
    pub gcode_flavor: GCodeFlavor,
    pub gcode_comments: bool,
    pub use_relative_e_distances: bool,
}

fn cfg_bools(config: &FlatConfig, key: &str, default: bool) -> Vec<bool> {
    match config.get(key) {
        Some(Value::Bools(vs)) if !vs.is_empty() => {
            vs.iter().map(|v| v.unwrap_or(default)).collect()
        }
        Some(Value::Bool(v)) => vec![*v],
        _ => vec![default],
    }
}

fn cfg_u32s(config: &FlatConfig, key: &str, default: u32) -> Vec<u32> {
    match config.get(key) {
        Some(Value::Ints(vs)) if !vs.is_empty() => vs
            .iter()
            .map(|v| v.and_then(|x| u32::try_from(x).ok()).unwrap_or(default))
            .collect(),
        Some(Value::Int(Some(v))) => vec![u32::try_from(*v).unwrap_or(default)],
        _ => vec![default],
    }
}

fn cfg_f64s(config: &FlatConfig, key: &str, default: f64) -> Vec<f64> {
    match config.get(key) {
        Some(Value::Floats(vs)) if !vs.is_empty() => {
            vs.iter().map(|v| v.unwrap_or(default)).collect()
        }
        Some(Value::Float(Some(v))) => vec![*v],
        _ => vec![default],
    }
}

fn get_at<T: Copy>(slice: &[T], idx: usize, default: T) -> T {
    slice
        .get(idx)
        .copied()
        .or_else(|| slice.first().copied())
        .unwrap_or(default)
}

impl CoolingConfig {
    /// Extracts cooling settings from `FlatConfig`.
    #[must_use]
    pub fn from_config(config: &FlatConfig) -> Self {
        let gcode_flavor = match config.get("gcode_flavor") {
            Some(Value::String(s) | Value::Enum(s)) => GCodeFlavor::from_config_str(s),
            _ => GCodeFlavor::default(),
        };
        let gcode_comments = matches!(config.get("gcode_comments"), Some(Value::Bool(true)));
        let use_relative_e_distances = matches!(
            config.get("use_relative_e_distances"),
            Some(Value::Bool(true))
        );
        Self {
            cooling: cfg_bools(config, "cooling", true),
            fan_always_on: cfg_bools(config, "fan_always_on", false),
            disable_fan_first_layers: cfg_u32s(
                config,
                "disable_fan_first_layers",
                DEFAULT_DISABLE_FAN_FIRST_LAYERS,
            ),
            full_fan_speed_layer: cfg_u32s(
                config,
                "full_fan_speed_layer",
                DEFAULT_FULL_FAN_SPEED_LAYER,
            ),
            min_fan_speed: cfg_u32s(config, "min_fan_speed", DEFAULT_MIN_FAN_SPEED),
            max_fan_speed: cfg_u32s(config, "max_fan_speed", DEFAULT_MAX_FAN_SPEED),
            bridge_fan_speed: cfg_u32s(config, "bridge_fan_speed", DEFAULT_BRIDGE_FAN_SPEED),
            slowdown_below_layer_time: cfg_f64s(
                config,
                "slowdown_below_layer_time",
                DEFAULT_SLOWDOWN_BELOW_LAYER_TIME,
            ),
            fan_below_layer_time: cfg_f64s(
                config,
                "fan_below_layer_time",
                DEFAULT_FAN_BELOW_LAYER_TIME,
            ),
            min_print_speed: cfg_f64s(config, "min_print_speed", DEFAULT_MIN_PRINT_SPEED),
            gcode_flavor,
            gcode_comments,
            use_relative_e_distances,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LineType {
    Unadjustable,
    Adjustable,
    BridgeFanStart,
    BridgeFanEnd,
}

#[derive(Debug, Clone)]
struct CoolingLine {
    start: usize,
    end: usize,
    line_type: LineType,
    slowdown: bool,
    feedrate: f32,
    time: f32,
    time_max: f32,
}

#[derive(Debug, Clone)]
struct PerExtruderAdjustments {
    extruder_id: u32,
    lines: Vec<CoolingLine>,
    elapsed_time_total: f32,
    elapsed_time_adjustable: f32,
    elapsed_time_max: f32,
    min_print_speed_mm_min: f32,
    slowdown_below_layer_time: f32,
}

impl PerExtruderAdjustments {
    fn new(extruder_id: u32, min_print_speed_mm_s: f64, slowdown_below_layer_time: f64) -> Self {
        #[allow(clippy::cast_possible_truncation)]
        Self {
            extruder_id,
            lines: Vec::new(),
            elapsed_time_total: 0.0,
            elapsed_time_adjustable: 0.0,
            elapsed_time_max: 0.0,
            min_print_speed_mm_min: (min_print_speed_mm_s * 60.0) as f32,
            slowdown_below_layer_time: slowdown_below_layer_time as f32,
        }
    }

    fn slowdown_to(&mut self, target_time: f32) -> f32 {
        if self.elapsed_time_adjustable <= 0.0 || target_time <= self.elapsed_time_total {
            return self.elapsed_time_total;
        }
        let needed = target_time - (self.elapsed_time_total - self.elapsed_time_adjustable);
        if needed <= self.elapsed_time_adjustable {
            return self.elapsed_time_total;
        }
        let factor = (needed / self.elapsed_time_adjustable).max(1.0);
        let mut new_total = self.elapsed_time_total - self.elapsed_time_adjustable;
        for line in &mut self.lines {
            if line.line_type == LineType::Adjustable && line.slowdown && line.feedrate > 0.0 {
                let target_f = (line.feedrate / factor).max(self.min_print_speed_mm_min);
                let actual_time = if line.time_max > 0.0 {
                    (line.time * (line.feedrate / target_f)).min(line.time_max)
                } else {
                    line.time * (line.feedrate / target_f)
                };
                line.feedrate = target_f;
                line.time = actual_time;
                new_total += actual_time;
            }
        }
        self.elapsed_time_total = new_total;
        new_total
    }
}

/// Port of `Slic3r::CoolingBuffer`.
#[derive(Debug, Clone)]
pub struct CoolingBuffer {
    gcode: String,
    current_pos: [f32; 5],
    fan_speed: i32,
    extruder_ids: Vec<u32>,
    toolchange_prefix: String,
    config: CoolingConfig,
    current_extruder: u32,
}

impl CoolingBuffer {
    /// Creates a new `CoolingBuffer` for the given config, extruder IDs, and toolchange prefix.
    #[must_use]
    pub fn new(config: &FlatConfig, extruder_ids: Vec<u32>, toolchange_prefix: String) -> Self {
        let cooling_cfg = CoolingConfig::from_config(config);
        let current_extruder = extruder_ids.first().copied().unwrap_or(0);
        Self {
            gcode: String::new(),
            current_pos: [0.0; 5],
            fan_speed: -1,
            extruder_ids,
            toolchange_prefix,
            config: cooling_cfg,
            current_extruder,
        }
    }

    /// Resets the tracked XYZEF position and clears buffered G-code.
    #[allow(clippy::cast_possible_truncation)]
    pub fn reset(&mut self, position: [f64; 3]) {
        self.current_pos = [
            position[0] as f32,
            position[1] as f32,
            position[2] as f32,
            0.0,
            0.0,
        ];
        self.gcode.clear();
        self.fan_speed = -1;
    }

    /// Sets the active extruder ID.
    pub fn set_current_extruder(&mut self, extruder_id: u32) {
        self.current_extruder = extruder_id;
    }

    /// Processes a layer's G-code. When `flush` is `false`, buffers the G-code for the next
    /// flushed layer (e.g. support layers preceding an object layer).
    pub fn process_layer(&mut self, gcode: &str, layer_id: usize, flush: bool) -> String {
        self.gcode.push_str(gcode);
        if !flush {
            return String::new();
        }
        let buffered = std::mem::take(&mut self.gcode);
        let mut adjustments = self.parse_layer_gcode(&buffered);
        let layer_time = self.calculate_layer_slowdown(&mut adjustments);
        self.apply_layer_cooldown(&buffered, layer_id, layer_time, &adjustments)
    }

    #[allow(clippy::too_many_lines)]
    fn parse_layer_gcode(&mut self, gcode: &str) -> Vec<PerExtruderAdjustments> {
        let mut per_extruder: Vec<PerExtruderAdjustments> = self
            .extruder_ids
            .iter()
            .map(|&id| {
                let idx = id as usize;
                PerExtruderAdjustments::new(
                    id,
                    get_at(&self.config.min_print_speed, idx, DEFAULT_MIN_PRINT_SPEED),
                    get_at(
                        &self.config.slowdown_below_layer_time,
                        idx,
                        DEFAULT_SLOWDOWN_BELOW_LAYER_TIME,
                    ),
                )
            })
            .collect();

        if per_extruder.is_empty() {
            per_extruder.push(PerExtruderAdjustments::new(
                0,
                DEFAULT_MIN_PRINT_SPEED,
                DEFAULT_SLOWDOWN_BELOW_LAYER_TIME,
            ));
        }

        let mut active_idx = per_extruder
            .iter()
            .position(|p| p.extruder_id == self.current_extruder)
            .unwrap_or(0);
        let mut slowdown_enabled = true;
        let mut offset = 0usize;

        for raw_line in gcode.split_inclusive('\n') {
            let start = offset;
            let end = offset + raw_line.len();
            offset = end;
            let line = raw_line.trim();

            if line.is_empty() {
                continue;
            }

            if !self.toolchange_prefix.is_empty()
                && let Some(rest) = line.strip_prefix(&self.toolchange_prefix)
                && let Ok(id) = rest.trim().parse::<u32>()
            {
                self.current_extruder = id;
                if let Some(pos) = per_extruder.iter().position(|p| p.extruder_id == id) {
                    active_idx = pos;
                }
                continue;
            }

            if line.starts_with(";TYPE:") {
                slowdown_enabled = !line.contains("Bridge") && !line.contains("Overhang");
                continue;
            }

            if line.starts_with(";_BRIDGE_FAN_START") {
                per_extruder[active_idx].lines.push(CoolingLine {
                    start,
                    end,
                    line_type: LineType::BridgeFanStart,
                    slowdown: false,
                    feedrate: 0.0,
                    time: 0.0,
                    time_max: 0.0,
                });
                continue;
            }

            if line.starts_with(";_BRIDGE_FAN_END") {
                per_extruder[active_idx].lines.push(CoolingLine {
                    start,
                    end,
                    line_type: LineType::BridgeFanEnd,
                    slowdown: false,
                    feedrate: 0.0,
                    time: 0.0,
                    time_max: 0.0,
                });
                continue;
            }

            if line.starts_with("G92 ") {
                for tok in line.split_whitespace().skip(1) {
                    if let Some(val) = tok.strip_prefix('E').and_then(|s| s.parse::<f32>().ok()) {
                        self.current_pos[3] = val;
                    }
                }
                continue;
            }

            if line.starts_with("G0 ") || line.starts_with("G1 ") {
                let mut next_pos = self.current_pos;
                let mut has_xyze = false;
                let mut has_extrusion = false;

                for tok in line.split_whitespace().skip(1) {
                    if tok.starts_with(';') {
                        break;
                    }
                    if let Some(v) = tok.strip_prefix('X').and_then(|s| s.parse::<f32>().ok()) {
                        next_pos[0] = v;
                        has_xyze = true;
                    } else if let Some(v) =
                        tok.strip_prefix('Y').and_then(|s| s.parse::<f32>().ok())
                    {
                        next_pos[1] = v;
                        has_xyze = true;
                    } else if let Some(v) =
                        tok.strip_prefix('Z').and_then(|s| s.parse::<f32>().ok())
                    {
                        next_pos[2] = v;
                        has_xyze = true;
                    } else if let Some(v) =
                        tok.strip_prefix('E').and_then(|s| s.parse::<f32>().ok())
                    {
                        if self.config.use_relative_e_distances {
                            has_extrusion = v > 0.0;
                            next_pos[3] = 0.0;
                        } else {
                            has_extrusion = v > self.current_pos[3];
                            next_pos[3] = v;
                        }
                        has_xyze = true;
                    } else if let Some(v) =
                        tok.strip_prefix('F').and_then(|s| s.parse::<f32>().ok())
                    {
                        next_pos[4] = v;
                    }
                }

                if has_xyze && next_pos[4] > 0.0 {
                    let dx = next_pos[0] - self.current_pos[0];
                    let dy = next_pos[1] - self.current_pos[1];
                    let dz = next_pos[2] - self.current_pos[2];
                    let dist = (dx * dx + dy * dy + dz * dz).sqrt();
                    let time = if dist > 0.0 {
                        dist / (next_pos[4] / 60.0)
                    } else {
                        0.0
                    };

                    let adj = &mut per_extruder[active_idx];
                    let is_adjustable = has_extrusion && dist > 0.0 && slowdown_enabled;
                    let time_max = if is_adjustable && adj.min_print_speed_mm_min > 0.0 {
                        dist / (adj.min_print_speed_mm_min / 60.0)
                    } else {
                        time
                    };

                    adj.elapsed_time_total += time;
                    if is_adjustable {
                        adj.elapsed_time_adjustable += time;
                        adj.elapsed_time_max += time_max;
                    }

                    adj.lines.push(CoolingLine {
                        start,
                        end,
                        line_type: if is_adjustable {
                            LineType::Adjustable
                        } else {
                            LineType::Unadjustable
                        },
                        slowdown: is_adjustable,
                        feedrate: next_pos[4],
                        time,
                        time_max,
                    });
                }
                self.current_pos = next_pos;
            }
        }

        per_extruder
    }

    fn calculate_layer_slowdown(&self, adjustments: &mut [PerExtruderAdjustments]) -> f32 {
        let mut total_time: f32 = adjustments.iter().map(|a| a.elapsed_time_total).sum();
        let max_slowdown_time = adjustments
            .iter()
            .filter(|a| {
                get_at(&self.config.cooling, a.extruder_id as usize, true)
                    && a.elapsed_time_adjustable > 0.0
            })
            .map(|a| a.slowdown_below_layer_time)
            .fold(0.0_f32, f32::max);

        if total_time < max_slowdown_time {
            for adj in adjustments.iter_mut() {
                if get_at(&self.config.cooling, adj.extruder_id as usize, true) {
                    adj.slowdown_to(max_slowdown_time);
                }
            }
            total_time = adjustments.iter().map(|a| a.elapsed_time_total).sum();
        }
        total_time
    }

    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss
    )]
    fn target_fan_speed(&self, extruder_id: u32, layer_id: usize, layer_time: f32) -> i32 {
        let idx = extruder_id as usize;
        if !get_at(&self.config.cooling, idx, true) {
            return 0;
        }
        let disable_layers = get_at(
            &self.config.disable_fan_first_layers,
            idx,
            DEFAULT_DISABLE_FAN_FIRST_LAYERS,
        ) as usize;
        if layer_id < disable_layers {
            return 0;
        }

        let min_fan = get_at(&self.config.min_fan_speed, idx, DEFAULT_MIN_FAN_SPEED) as f32;
        let max_fan = get_at(&self.config.max_fan_speed, idx, DEFAULT_MAX_FAN_SPEED) as f32;
        let fan_below = get_at(
            &self.config.fan_below_layer_time,
            idx,
            DEFAULT_FAN_BELOW_LAYER_TIME,
        ) as f32;
        let slowdown_below = get_at(
            &self.config.slowdown_below_layer_time,
            idx,
            DEFAULT_SLOWDOWN_BELOW_LAYER_TIME,
        ) as f32;
        let fan_always_on = get_at(&self.config.fan_always_on, idx, false);

        let mut speed = if fan_always_on { min_fan } else { 0.0 };
        if layer_time < fan_below && fan_below > slowdown_below {
            let t = ((fan_below - layer_time) / (fan_below - slowdown_below)).clamp(0.0, 1.0);
            speed = min_fan + t * (max_fan - min_fan);
        } else if layer_time <= slowdown_below {
            speed = max_fan;
        }

        let full_layer = get_at(
            &self.config.full_fan_speed_layer,
            idx,
            DEFAULT_FULL_FAN_SPEED_LAYER,
        ) as usize;
        if full_layer > disable_layers && layer_id < full_layer {
            let ramp =
                (layer_id - disable_layers + 1) as f32 / (full_layer - disable_layers + 1) as f32;
            speed *= ramp;
        }

        speed.round() as i32
    }

    fn apply_layer_cooldown(
        &mut self,
        gcode: &str,
        layer_id: usize,
        layer_time: f32,
        adjustments: &[PerExtruderAdjustments],
    ) -> String {
        let mut out = String::with_capacity(gcode.len() + 64);

        let initial_ext = adjustments.first().map_or(0, |a| a.extruder_id);
        let base_fan = self.target_fan_speed(initial_ext, layer_id, layer_time);
        if base_fan != self.fan_speed {
            self.fan_speed = base_fan;
            #[allow(clippy::cast_sign_loss)]
            out.push_str(&GCodeWriter::set_fan_static(
                self.config.gcode_flavor,
                self.config.gcode_comments,
                base_fan.max(0) as u32,
            ));
        }

        let mut line_map: Vec<&CoolingLine> =
            adjustments.iter().flat_map(|a| a.lines.iter()).collect();
        line_map.sort_by_key(|l| l.start);

        let mut cursor = 0usize;
        for cl in line_map {
            if cl.start > cursor {
                out.push_str(&gcode[cursor..cl.start]);
            }
            let raw = &gcode[cl.start..cl.end];
            match cl.line_type {
                LineType::BridgeFanStart => {
                    let bridge_fan = get_at(
                        &self.config.bridge_fan_speed,
                        initial_ext as usize,
                        DEFAULT_BRIDGE_FAN_SPEED,
                    );
                    #[allow(clippy::cast_possible_wrap)]
                    let bf_i32 = bridge_fan as i32;
                    if bf_i32 != self.fan_speed {
                        self.fan_speed = bf_i32;
                        out.push_str(&GCodeWriter::set_fan_static(
                            self.config.gcode_flavor,
                            self.config.gcode_comments,
                            bridge_fan,
                        ));
                    }
                }
                LineType::BridgeFanEnd => {
                    if base_fan != self.fan_speed {
                        self.fan_speed = base_fan;
                        #[allow(clippy::cast_sign_loss)]
                        out.push_str(&GCodeWriter::set_fan_static(
                            self.config.gcode_flavor,
                            self.config.gcode_comments,
                            base_fan.max(0) as u32,
                        ));
                    }
                }
                LineType::Adjustable if cl.slowdown => {
                    out.push_str(&rewrite_feedrate(raw, cl.feedrate));
                }
                _ => out.push_str(raw),
            }
            cursor = cl.end;
        }
        if cursor < gcode.len() {
            out.push_str(&gcode[cursor..]);
        }

        out
    }
}

fn rewrite_feedrate(line: &str, new_f: f32) -> String {
    let has_newline = line.ends_with('\n');
    let trimmed = line.trim_end_matches(['\r', '\n']);
    let mut out = String::with_capacity(line.len() + 12);
    let mut replaced = false;

    for (i, tok) in trimmed.split_whitespace().enumerate() {
        if i > 0 {
            out.push(' ');
        }
        if tok.starts_with('F') && tok[1..].parse::<f32>().is_ok() {
            use std::fmt::Write as _;
            let _ = write!(out, "F{new_f:.3}");
            replaced = true;
        } else {
            out.push_str(tok);
        }
    }
    if !replaced {
        use std::fmt::Write as _;
        let _ = write!(out, " F{new_f:.3}");
    }
    if has_newline {
        out.push('\n');
    }
    out
}
