// Extruder state and filament math.
//
// Ported from PrusaSlicer `version_2.9.7` (`src/libslic3r/Extruder.hpp`
// and `src/libslic3r/Extruder.cpp`).
//
// Copyright (c) Prusa Research 2017 - 2023 Vojtěch Bubník @bubnikv, Lukáš Matěna @lukasmatena
// Copyright (c) 2017 Joseph Lenox @lordofhyphens
// Copyright (c) Slic3r 2011 - 2015 Alessandro Ranellucci @alranel
// PrusaSlicer is released under the terms of the AGPLv3 or higher.

use std::f64::consts::PI;

use starstar_slicer_config::flat::FlatConfig;
use starstar_slicer_config::value::Value;

use crate::formatter::quantize_e;

const EPSILON: f64 = 1e-4;

fn get_bool(config: &FlatConfig, key: &str) -> bool {
    matches!(config.get(key), Some(Value::Bool(true)))
}

fn get_float_at(config: &FlatConfig, key: &str, idx: usize, default: f64) -> f64 {
    match config.get(key) {
        Some(Value::Floats(v)) => v
            .get(idx)
            .copied()
            .flatten()
            .or_else(|| v.last().copied().flatten())
            .unwrap_or(default),
        Some(Value::Float(v)) => v.unwrap_or(default),
        Some(Value::Ints(v)) => v
            .get(idx)
            .copied()
            .flatten()
            .or_else(|| v.last().copied().flatten())
            .map_or(default, f64::from),
        Some(Value::Int(v)) => v.map_or(default, f64::from),
        _ => default,
    }
}

#[allow(clippy::cast_possible_truncation)]
fn get_int_at(config: &FlatConfig, key: &str, idx: usize, default: i32) -> i32 {
    match config.get(key) {
        Some(Value::Ints(v)) => v
            .get(idx)
            .copied()
            .flatten()
            .or_else(|| v.last().copied().flatten())
            .unwrap_or(default),
        Some(Value::Int(v)) => v.unwrap_or(default),
        Some(Value::Floats(v)) => v
            .get(idx)
            .copied()
            .flatten()
            .or_else(|| v.last().copied().flatten())
            .map_or(default, |x| x.round() as i32),
        Some(Value::Float(v)) => v.map_or(default, |x| x.round() as i32),
        _ => default,
    }
}

/// Per-extruder state and filament/retraction parameters.
#[derive(Debug, Clone)]
pub struct Extruder {
    id: u32,
    e: f64,
    absolute_e: f64,
    retracted: f64,
    restart_extra: f64,
    e_per_mm3: f64,

    use_relative_e_distances: bool,
    use_volumetric_e: bool,
    filament_diameter: f64,
    filament_density: f64,
    filament_cost: f64,
    extrusion_multiplier: f64,
    retract_before_wipe: f64,
    retract_length: f64,
    retract_lift: f64,
    retract_speed: i32,
    deretract_speed: i32,
    retract_restart_extra: f64,
    retract_length_toolchange: f64,
    retract_restart_extra_toolchange: f64,
}

impl Extruder {
    #[must_use]
    pub fn new(id: u32, config: &FlatConfig) -> Self {
        let idx = id as usize;
        let use_relative_e_distances = get_bool(config, "use_relative_e_distances");
        let use_volumetric_e = get_bool(config, "use_volumetric_e");
        let filament_diameter = get_float_at(config, "filament_diameter", idx, 1.75);
        let filament_density = get_float_at(config, "filament_density", idx, 0.0);
        let filament_cost = get_float_at(config, "filament_cost", idx, 0.0);
        let extrusion_multiplier = get_float_at(config, "extrusion_multiplier", idx, 1.0);
        let retract_before_wipe = get_float_at(config, "retract_before_wipe", idx, 0.0);
        let retract_length = get_float_at(config, "retract_length", idx, 0.0);
        let retract_lift = get_float_at(config, "retract_lift", idx, 0.0);
        let retract_speed = get_int_at(config, "retract_speed", idx, 40);
        let deretract_speed = get_int_at(config, "deretract_speed", idx, 0);
        let retract_restart_extra = get_float_at(config, "retract_restart_extra", idx, 0.0);
        let retract_length_toolchange =
            get_float_at(config, "retract_length_toolchange", idx, 10.0);
        let retract_restart_extra_toolchange =
            get_float_at(config, "retract_restart_extra_toolchange", idx, 0.0);

        let crossection = filament_diameter * filament_diameter * 0.25 * PI;
        let e_per_mm3 = if use_volumetric_e {
            extrusion_multiplier
        } else {
            extrusion_multiplier / crossection
        };

        Self {
            id,
            e: 0.0,
            absolute_e: 0.0,
            retracted: 0.0,
            restart_extra: 0.0,
            e_per_mm3,
            use_relative_e_distances,
            use_volumetric_e,
            filament_diameter,
            filament_density,
            filament_cost,
            extrusion_multiplier,
            retract_before_wipe,
            retract_length,
            retract_lift,
            retract_speed,
            deretract_speed,
            retract_restart_extra,
            retract_length_toolchange,
            retract_restart_extra_toolchange,
        }
    }

    #[must_use]
    pub const fn id(&self) -> u32 {
        self.id
    }

    /// Returns `(dE, emitE)`.
    pub fn extrude(&mut self, d_e: f64) -> (f64, f64) {
        debug_assert!(!d_e.is_nan());
        if self.use_relative_e_distances {
            self.e = 0.0;
        }
        let d_e = quantize_e(d_e);
        self.e += d_e;
        self.absolute_e += d_e;
        if d_e < 0.0 {
            self.retracted -= d_e;
        }
        (d_e, self.e)
    }

    /// Returns `(to_retract, emitE)`.
    pub fn retract(&mut self, retract_length: f64, restart_extra: f64) -> (f64, f64) {
        debug_assert!(!retract_length.is_nan());
        debug_assert!(!restart_extra.is_nan() && restart_extra >= 0.0);
        if self.use_relative_e_distances {
            self.e = 0.0;
        }
        let to_retract = self.retract_to_go(retract_length);
        if to_retract > 0.0 {
            self.e -= to_retract;
            self.absolute_e -= to_retract;
            self.retracted += to_retract;
            self.restart_extra = restart_extra;
        }
        (to_retract, self.e)
    }

    #[must_use]
    pub fn retract_to_go(&self, retract_length: f64) -> f64 {
        quantize_e(retract_length - self.retracted).max(0.0)
    }

    /// Returns `(dE, emitE)`.
    pub fn unretract(&mut self) -> (f64, f64) {
        let res = self.extrude(self.retracted + self.restart_extra);
        self.retracted = 0.0;
        self.restart_extra = 0.0;
        res
    }

    pub fn reset_e(&mut self) -> bool {
        let modified = self.e != 0.0;
        self.e = 0.0;
        modified
    }

    #[must_use]
    pub fn e_per_mm(&self, mm3_per_mm: f64) -> f64 {
        mm3_per_mm * self.e_per_mm3
    }

    #[must_use]
    pub const fn e_per_mm3(&self) -> f64 {
        self.e_per_mm3
    }

    #[must_use]
    pub fn extruded_volume(&self) -> f64 {
        if self.use_volumetric_e {
            self.absolute_e + self.retracted
        } else {
            self.used_filament() * self.filament_crossection()
        }
    }

    #[must_use]
    pub fn used_filament(&self) -> f64 {
        if self.use_volumetric_e {
            self.extruded_volume() / self.filament_crossection()
        } else {
            self.absolute_e + self.retracted
        }
    }

    #[must_use]
    pub const fn position(&self) -> f64 {
        self.e
    }

    #[must_use]
    pub const fn retracted(&self) -> f64 {
        self.retracted
    }

    #[must_use]
    pub const fn restart_extra(&self) -> f64 {
        self.restart_extra
    }

    pub fn set_position(&mut self, e: f64) {
        self.e = e;
    }

    /// Sets current retraction state from custom G-code.
    ///
    /// # Errors
    /// Returns an error if `retracted` or `restart_extra` is negative beyond `EPSILON`.
    pub fn set_retracted(&mut self, retracted: f64, restart_extra: f64) -> Result<(), String> {
        if retracted < -EPSILON {
            return Err("Custom G-code reports negative z_retracted.".to_owned());
        }
        if restart_extra < -EPSILON {
            return Err("Custom G-code reports negative z_restart_extra.".to_owned());
        }
        if retracted > EPSILON {
            self.retracted = retracted;
            self.restart_extra = if restart_extra < EPSILON {
                0.0
            } else {
                restart_extra
            };
        } else {
            self.retracted = 0.0;
            self.restart_extra = 0.0;
        }
        Ok(())
    }

    #[must_use]
    pub const fn filament_diameter(&self) -> f64 {
        self.filament_diameter
    }

    #[must_use]
    pub fn filament_crossection(&self) -> f64 {
        self.filament_diameter * self.filament_diameter * 0.25 * PI
    }

    #[must_use]
    pub const fn filament_density(&self) -> f64 {
        self.filament_density
    }

    #[must_use]
    pub const fn filament_cost(&self) -> f64 {
        self.filament_cost
    }

    #[must_use]
    pub const fn extrusion_multiplier(&self) -> f64 {
        self.extrusion_multiplier
    }

    #[must_use]
    pub fn retract_before_wipe(&self) -> f64 {
        (self.retract_before_wipe * 0.01).clamp(0.0, 1.0)
    }

    #[must_use]
    pub const fn retract_length(&self) -> f64 {
        self.retract_length
    }

    #[must_use]
    pub const fn retract_lift(&self) -> f64 {
        self.retract_lift
    }

    #[must_use]
    pub const fn retract_speed(&self) -> i32 {
        self.retract_speed
    }

    #[must_use]
    pub const fn deretract_speed(&self) -> i32 {
        if self.deretract_speed > 0 {
            self.deretract_speed
        } else {
            self.retract_speed
        }
    }

    #[must_use]
    pub const fn retract_restart_extra(&self) -> f64 {
        self.retract_restart_extra
    }

    #[must_use]
    pub const fn retract_length_toolchange(&self) -> f64 {
        self.retract_length_toolchange
    }

    #[must_use]
    pub const fn retract_restart_extra_toolchange(&self) -> f64 {
        self.retract_restart_extra_toolchange
    }
}
