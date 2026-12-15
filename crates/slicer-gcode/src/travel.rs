// Ported from PrusaSlicer 2.9.7 `src/libslic3r/GCode/Travels.hpp`,
// `src/libslic3r/GCode/Travels.cpp`, and `src/libslic3r/GCode.cpp`.
//
// Copyright (c) Prusa Research a.s. / Slic3r contributors — AGPLv3.

use starstar_slicer_config::flat::FlatConfig;
use starstar_slicer_config::value::Value;
use starstar_slicer_geom::Point;

use crate::wipe::Wipe;
use crate::writer::GCodeWriter;

/// `retract_lift_top` enum in `PrintConfig.hpp`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RetractLiftTop {
    #[default]
    AllSurfaces,
    OnlyOnTop,
    NotOnTop,
}

impl RetractLiftTop {
    /// Parses `retract_lift_top` config string.
    #[must_use]
    pub fn from_config_str(s: &str) -> Self {
        match s.to_ascii_lowercase().as_str() {
            "only_on_top" => Self::OnlyOnTop,
            "not_on_top" => Self::NotOnTop,
            _ => Self::AllSurfaces,
        }
    }
}

/// Retraction, z-hop, and travel configuration for extruder 0.
#[derive(Debug, Clone)]
pub struct RetractConfig {
    pub retract_length: f64,
    pub retract_before_travel: f64,
    pub retract_layer_change: bool,
    pub wipe: bool,
    pub retract_before_wipe: f64,
    pub retract_lift: f64,
    pub retract_lift_above: f64,
    pub retract_lift_below: f64,
    pub retract_lift_top: RetractLiftTop,
    pub travel_ramping_lift: bool,
    pub travel_max_lift: f64,
    pub travel_slope: f64,
    pub travel_speed: f64,
    pub travel_speed_z: f64,
    pub retract_speed: f64,
}

impl Default for RetractConfig {
    fn default() -> Self {
        Self {
            retract_length: 0.8,
            retract_before_travel: 1.5,
            retract_layer_change: true,
            wipe: false,
            retract_before_wipe: 0.0,
            retract_lift: 0.2,
            retract_lift_above: 0.0,
            retract_lift_below: 0.0,
            retract_lift_top: RetractLiftTop::AllSurfaces,
            travel_ramping_lift: false,
            travel_max_lift: 0.0,
            travel_slope: 0.0,
            travel_speed: 130.0,
            travel_speed_z: 0.0,
            retract_speed: 35.0,
        }
    }
}

fn cfg_float(config: &FlatConfig, key: &str, default: f64) -> f64 {
    match config.get(key) {
        Some(Value::Float(Some(v))) => *v,
        Some(Value::Floats(vs)) => vs.first().and_then(|v| *v).unwrap_or(default),
        _ => default,
    }
}

fn cfg_bool(config: &FlatConfig, key: &str, default: bool) -> bool {
    match config.get(key) {
        Some(Value::Bool(v)) => *v,
        Some(Value::Bools(vs)) => vs.first().and_then(|v| *v).unwrap_or(default),
        _ => default,
    }
}

fn cfg_str<'a>(config: &'a FlatConfig, key: &str) -> Option<&'a str> {
    match config.get(key) {
        Some(Value::String(s) | Value::Enum(s)) => Some(s.as_str()),
        _ => None,
    }
}

impl RetractConfig {
    /// Extracts retraction and travel settings from `FlatConfig` (extruder 0).
    #[must_use]
    pub fn from_config(config: &FlatConfig) -> Self {
        let def = Self::default();
        Self {
            retract_length: cfg_float(config, "retract_length", def.retract_length),
            retract_before_travel: cfg_float(
                config,
                "retract_before_travel",
                def.retract_before_travel,
            ),
            retract_layer_change: cfg_bool(
                config,
                "retract_layer_change",
                def.retract_layer_change,
            ),
            wipe: cfg_bool(config, "wipe", def.wipe),
            retract_before_wipe: cfg_float(config, "retract_before_wipe", def.retract_before_wipe),
            retract_lift: cfg_float(config, "retract_lift", def.retract_lift),
            retract_lift_above: cfg_float(config, "retract_lift_above", def.retract_lift_above),
            retract_lift_below: cfg_float(config, "retract_lift_below", def.retract_lift_below),
            retract_lift_top: cfg_str(config, "retract_lift_top")
                .map_or(def.retract_lift_top, RetractLiftTop::from_config_str),
            travel_ramping_lift: cfg_bool(config, "travel_ramping_lift", def.travel_ramping_lift),
            travel_max_lift: cfg_float(config, "travel_max_lift", def.travel_max_lift),
            travel_slope: cfg_float(config, "travel_slope", def.travel_slope),
            travel_speed: cfg_float(config, "travel_speed", def.travel_speed),
            travel_speed_z: cfg_float(config, "travel_speed_z", def.travel_speed_z),
            retract_speed: cfg_float(config, "retract_speed", def.retract_speed),
        }
    }
}

/// Travel, retraction, z-hop, and wipe planner.
#[derive(Debug, Clone)]
pub struct TravelPlanner {
    pub config: RetractConfig,
    pub wipe: Wipe,
    pub current_pos: [f64; 2],
    pub current_z: f64,
    pub is_lifted: bool,
    pub lift_z: f64,
}

impl TravelPlanner {
    /// Creates a `TravelPlanner` from `FlatConfig`.
    #[must_use]
    pub fn from_config(config: &FlatConfig) -> Self {
        let rc = RetractConfig::from_config(config);
        let mut wipe = Wipe::new();
        wipe.init(rc.wipe);
        Self {
            config: rc,
            wipe,
            current_pos: [0.0, 0.0],
            current_z: 0.0,
            is_lifted: false,
            lift_z: 0.0,
        }
    }

    /// Sets the wipe path for the next retraction.
    pub fn set_wipe_path(&mut self, path: Vec<Point>, reversed: bool) {
        self.wipe.set_path(path, reversed);
    }

    /// Clears the stored wipe path.
    pub fn reset_wipe_path(&mut self) {
        self.wipe.reset_path();
    }

    /// Returns `true` if a travel from `from` to `to` should trigger retraction.
    #[must_use]
    pub fn should_retract(&self, from: [f64; 2], to: [f64; 2], layer_change: bool) -> bool {
        if self.config.retract_length <= 0.0 {
            return false;
        }
        if layer_change && self.config.retract_layer_change {
            return true;
        }
        let dx = to[0] - from[0];
        let dy = to[1] - from[1];
        let dist = (dx * dx + dy * dy).sqrt();
        dist >= self.config.retract_before_travel
    }

    /// Returns `true` if z-hop lift should be applied at height `z`.
    #[must_use]
    pub fn should_lift(&self, z: f64, is_top_layer: bool) -> bool {
        if self.config.retract_lift <= 0.0 {
            return false;
        }
        if z < self.config.retract_lift_above {
            return false;
        }
        if self.config.retract_lift_below > 0.0 && z > self.config.retract_lift_below {
            return false;
        }
        match self.config.retract_lift_top {
            RetractLiftTop::AllSurfaces => true,
            RetractLiftTop::OnlyOnTop => is_top_layer,
            RetractLiftTop::NotOnTop => !is_top_layer,
        }
    }

    /// Plans and emits G-code for a travel move to `target` at layer height `z`.
    pub fn travel_to(
        &mut self,
        writer: &mut GCodeWriter,
        target: [f64; 2],
        z: f64,
        layer_change: bool,
        is_top_layer: bool,
        comment: &str,
    ) -> String {
        let mut gcode = String::new();
        let do_retract = self.should_retract(self.current_pos, target, layer_change);
        let do_lift = do_retract && self.should_lift(z, is_top_layer);

        if do_retract {
            if self.wipe.has_path() {
                gcode.push_str(&self.wipe.wipe(
                    writer,
                    false,
                    self.config.retract_speed,
                    self.config.retract_before_wipe,
                ));
            } else {
                gcode.push_str(&writer.retract(false));
            }
        }

        let travel_f = self.config.travel_speed * 60.0;
        let z_f = if self.config.travel_speed_z > 0.0 {
            self.config.travel_speed_z * 60.0
        } else {
            travel_f
        };

        if do_lift && !self.config.travel_ramping_lift {
            let lifted_z = z + self.config.retract_lift;
            gcode.push_str(&writer.set_speed(z_f, "", ""));
            gcode.push_str(&writer.travel_to_z(lifted_z, "lift Z"));
            self.is_lifted = true;
            self.lift_z = lifted_z;

            gcode.push_str(&writer.set_speed(travel_f, "", ""));
            gcode.push_str(&writer.travel_to_xy(target, comment));

            gcode.push_str(&writer.set_speed(z_f, "", ""));
            gcode.push_str(&writer.travel_to_z(z, "restore layer Z"));
            self.is_lifted = false;
        } else if do_lift && self.config.travel_ramping_lift {
            let dx = target[0] - self.current_pos[0];
            let dy = target[1] - self.current_pos[1];
            let dist = (dx * dx + dy * dy).sqrt();
            let slope_rad = self.config.travel_slope.to_radians();
            let max_lift = if self.config.travel_max_lift > 0.0 {
                self.config.travel_max_lift
            } else {
                self.config.retract_lift
            };
            let ramp_lift = (dist * slope_rad.tan()).min(max_lift);
            let mid = [
                self.current_pos[0] + dx * 0.5,
                self.current_pos[1] + dy * 0.5,
            ];

            gcode.push_str(&writer.set_speed(travel_f, "", ""));
            gcode.push_str(&writer.travel_to_xyz([mid[0], mid[1], z + ramp_lift], "ramping lift"));
            gcode.push_str(&writer.travel_to_xyz([target[0], target[1], z], comment));
            self.is_lifted = false;
        } else {
            gcode.push_str(&writer.set_speed(travel_f, "", ""));
            if (z - self.current_z).abs() > 1e-6 {
                gcode.push_str(&writer.travel_to_xyz([target[0], target[1], z], comment));
            } else {
                gcode.push_str(&writer.travel_to_xy(target, comment));
            }
        }

        if do_retract {
            gcode.push_str(&writer.unretract());
        }

        self.current_pos = target;
        self.current_z = z;
        gcode
    }
}
