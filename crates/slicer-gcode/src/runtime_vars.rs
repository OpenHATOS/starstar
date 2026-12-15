// Copyright (c) 2013-2025 Prusa Research a.s. (https://www.prusa3d.com)
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// Ported from PrusaSlicer version_2.9.7 (`src/libslic3r/GCode.cpp`
// `GCodeGenerator::PlaceholderParserIntegration` and export-time variables).

use std::collections::BTreeMap;

use starstar_slicer_config::custom_gcode::expand_section as expand_custom_section;
use starstar_slicer_config::flat::FlatConfig;
use starstar_slicer_config::placeholder::{Context, PlaceholderError};
use starstar_slicer_config::value::Value;

use crate::writer::GCodeWriter;

/// Runtime placeholder variables tracked during G-code export.
///
/// Mirrors `GCodeGenerator::PlaceholderParserIntegration` and the export-time
/// variables populated in `GCodeGenerator::_do_export` (`GCode.cpp`).
#[derive(Debug, Clone, Default)]
pub struct RuntimeVars {
    vars: BTreeMap<String, Value>,
    num_extruders: usize,
}

impl RuntimeVars {
    /// Creates an empty `RuntimeVars` store.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns a read-only view of all tracked variables.
    #[must_use]
    pub fn vars(&self) -> &BTreeMap<String, Value> {
        &self.vars
    }

    /// Initializes writer-derived variables (`position`, `zhop`, `extruded_volume`,
    /// `extruded_weight`, `extruded_volume_total`, `extruded_weight_total`,
    /// `e_retracted`, `e_restart_extra`, and `e_position` when using absolute E).
    pub fn init(&mut self, writer: &GCodeWriter) {
        self.vars.clear();
        let extruders = writer.extruders();
        self.num_extruders = extruders
            .last()
            .map_or(0, |e| usize::try_from(e.id()).unwrap_or(0) + 1);

        if self.num_extruders > 0 {
            let zeros = vec![Some(0.0); self.num_extruders];
            self.vars
                .insert("e_retracted".to_owned(), Value::Floats(zeros.clone()));
            self.vars
                .insert("e_restart_extra".to_owned(), Value::Floats(zeros.clone()));
            if !writer.use_relative_e_distances() {
                self.vars
                    .insert("e_position".to_owned(), Value::Floats(zeros));
            }
        }

        let zeros = vec![Some(0.0); self.num_extruders];
        self.vars
            .insert("extruded_volume".to_owned(), Value::Floats(zeros.clone()));
        self.vars
            .insert("extruded_weight".to_owned(), Value::Floats(zeros));
        self.vars
            .insert("extruded_volume_total".to_owned(), Value::Float(Some(0.0)));
        self.vars
            .insert("extruded_weight_total".to_owned(), Value::Float(Some(0.0)));

        self.vars.insert(
            "position".to_owned(),
            Value::Floats(vec![Some(0.0), Some(0.0), Some(0.0)]),
        );
        self.vars
            .insert("zhop".to_owned(), Value::Float(Some(writer.get_zhop())));
    }

    /// Updates writer-derived variables from the current state of `writer`.
    ///
    /// Matches `GCodeGenerator::PlaceholderParserIntegration::update_from_gcodewriter`.
    pub fn update_from_gcodewriter(
        &mut self,
        writer: &GCodeWriter,
        wipe_tower_used_filament: &[(f32, Vec<f32>)],
        used_filament_compensation: f64,
    ) {
        let pos = writer.get_position();
        self.vars.insert(
            "position".to_owned(),
            Value::Floats(vec![Some(pos[0]), Some(pos[1]), Some(pos[2])]),
        );
        self.vars
            .insert("zhop".to_owned(), Value::Float(Some(writer.get_zhop())));

        if self.num_extruders > 0 {
            let extruders = writer.extruders();
            let mut e_retracted = vec![Some(0.0); self.num_extruders];
            let mut e_restart_extra = vec![Some(0.0); self.num_extruders];
            let mut extruded_volume = vec![Some(0.0); self.num_extruders];
            let mut extruded_weight = vec![Some(0.0); self.num_extruders];
            let mut total_volume = 0.0_f64;
            let mut total_weight = 0.0_f64;

            for e in extruders {
                let id = usize::try_from(e.id()).unwrap_or(0);
                if id >= self.num_extruders {
                    continue;
                }
                e_retracted[id] = Some(e.retracted());
                e_restart_extra[id] = Some(e.restart_extra());

                let mut wt_vol = 0.0_f64;
                if !wipe_tower_used_filament.is_empty() {
                    #[allow(clippy::cast_possible_truncation)]
                    let z = pos[2] as f32;
                    let idx = wipe_tower_used_filament.partition_point(|(layer_z, _)| *layer_z < z);
                    let entry = if idx < wipe_tower_used_filament.len() {
                        &wipe_tower_used_filament[idx]
                    } else {
                        &wipe_tower_used_filament[wipe_tower_used_filament.len() - 1]
                    };
                    if let Some(&used) = entry.1.get(id) {
                        wt_vol = f64::from(used) * e.filament_crossection();
                    }
                }

                let v = (e.extruded_volume() + wt_vol) * used_filament_compensation;
                let w = v * e.filament_density() * 0.001;
                extruded_volume[id] = Some(v);
                extruded_weight[id] = Some(w);
                total_volume += v;
                total_weight += w;
            }

            self.vars
                .insert("extruded_volume".to_owned(), Value::Floats(extruded_volume));
            self.vars
                .insert("extruded_weight".to_owned(), Value::Floats(extruded_weight));
            self.vars.insert(
                "extruded_volume_total".to_owned(),
                Value::Float(Some(total_volume)),
            );
            self.vars.insert(
                "extruded_weight_total".to_owned(),
                Value::Float(Some(total_weight)),
            );
            self.vars
                .insert("e_retracted".to_owned(), Value::Floats(e_retracted));
            self.vars
                .insert("e_restart_extra".to_owned(), Value::Floats(e_restart_extra));

            if !writer.use_relative_e_distances() {
                let mut e_position = vec![Some(0.0); self.num_extruders];
                for e in extruders {
                    let id = usize::try_from(e.id()).unwrap_or(0);
                    if id < self.num_extruders {
                        e_position[id] = Some(e.position());
                    }
                }
                self.vars
                    .insert("e_position".to_owned(), Value::Floats(e_position));
            }
        }
    }

    /// Sets the initial and current extruder/tool indices.
    pub fn set_initial_extruder(&mut self, extruder_id: i32) {
        self.vars
            .insert("initial_tool".to_owned(), Value::Int(Some(extruder_id)));
        self.vars
            .insert("initial_extruder".to_owned(), Value::Int(Some(extruder_id)));
        self.vars
            .insert("current_extruder".to_owned(), Value::Int(Some(extruder_id)));
    }

    /// Sets `total_layer_count`.
    pub fn set_total_layer_count(&mut self, count: i32) {
        self.vars
            .insert("total_layer_count".to_owned(), Value::Int(Some(count)));
    }

    /// Sets `current_object_idx`.
    pub fn set_current_object_idx(&mut self, idx: i32) {
        self.vars
            .insert("current_object_idx".to_owned(), Value::Int(Some(idx)));
    }

    /// Sets wipe tower flags and `total_toolchanges`.
    pub fn set_wipe_tower_and_toolchanges(
        &mut self,
        has_wipe_tower: bool,
        has_single_extruder_mm_priming: bool,
        total_toolchanges: i32,
    ) {
        self.vars
            .insert("has_wipe_tower".to_owned(), Value::Bool(has_wipe_tower));
        self.vars.insert(
            "has_single_extruder_multi_material_priming".to_owned(),
            Value::Bool(has_single_extruder_mm_priming),
        );
        self.vars.insert(
            "total_toolchanges".to_owned(),
            Value::Int(Some(total_toolchanges)),
        );
    }

    /// Sets `print_bed_min`, `print_bed_max`, and `print_bed_size`.
    pub fn set_print_bed_extents(&mut self, min: [f64; 2], max: [f64; 2]) {
        self.vars.insert(
            "print_bed_min".to_owned(),
            Value::Floats(vec![Some(min[0]), Some(min[1])]),
        );
        self.vars.insert(
            "print_bed_max".to_owned(),
            Value::Floats(vec![Some(max[0]), Some(max[1])]),
        );
        self.vars.insert(
            "print_bed_size".to_owned(),
            Value::Floats(vec![Some(max[0] - min[0]), Some(max[1] - min[1])]),
        );
    }

    /// Sets `first_layer_print_min`, `first_layer_print_max`,
    /// `first_layer_print_size`, and `first_layer_print_convex_hull`.
    pub fn set_first_layer_print_extents(&mut self, convex_hull: &[[f64; 2]]) {
        let (min, max) = if convex_hull.is_empty() {
            ([0.0, 0.0], [0.0, 0.0])
        } else {
            let mut min = [f64::INFINITY, f64::INFINITY];
            let mut max = [f64::NEG_INFINITY, f64::NEG_INFINITY];
            for &[x, y] in convex_hull {
                min[0] = min[0].min(x);
                min[1] = min[1].min(y);
                max[0] = max[0].max(x);
                max[1] = max[1].max(y);
            }
            (min, max)
        };
        self.vars.insert(
            "first_layer_print_convex_hull".to_owned(),
            Value::Points(convex_hull.to_vec()),
        );
        self.vars.insert(
            "first_layer_print_min".to_owned(),
            Value::Floats(vec![Some(min[0]), Some(min[1])]),
        );
        self.vars.insert(
            "first_layer_print_max".to_owned(),
            Value::Floats(vec![Some(max[0]), Some(max[1])]),
        );
        self.vars.insert(
            "first_layer_print_size".to_owned(),
            Value::Floats(vec![Some(max[0] - min[0]), Some(max[1] - min[1])]),
        );
    }

    /// Sets `num_extruders` and `is_extruder_used` (padded to at least 255 entries,
    /// matching `GCode.cpp:1255`).
    pub fn set_extruder_usage(&mut self, num_extruders: i32, used_extruders: &[u32]) {
        self.vars
            .insert("num_extruders".to_owned(), Value::Int(Some(num_extruders)));
        let len = 255_usize.max(usize::try_from(num_extruders).unwrap_or(0));
        let mut is_used = vec![Some(false); len];
        for &id in used_extruders {
            if let Some(slot) = is_used.get_mut(id as usize) {
                *slot = Some(true);
            }
        }
        self.vars
            .insert("is_extruder_used".to_owned(), Value::Bools(is_used));
    }

    /// Builds the per-layer variable map (`layer_num`, `layer_z`, `max_layer_z`).
    #[must_use]
    pub fn layer_vars(layer_num: i32, layer_z: f64, max_layer_z: f64) -> BTreeMap<String, Value> {
        let mut map = BTreeMap::new();
        map.insert("layer_num".to_owned(), Value::Int(Some(layer_num)));
        map.insert("layer_z".to_owned(), Value::Float(Some(layer_z)));
        map.insert("max_layer_z".to_owned(), Value::Float(Some(max_layer_z)));
        map
    }

    /// Expands a custom G-code template with `extra_vars` over `self.vars` over `config`.
    ///
    /// # Errors
    ///
    /// Returns [`PlaceholderError`] if template parsing or evaluation fails.
    pub fn expand_section(
        &self,
        template: &str,
        config: &FlatConfig,
        extra_vars: &BTreeMap<String, Value>,
        ctx: &mut Context,
    ) -> Result<String, PlaceholderError> {
        if extra_vars.is_empty() {
            expand_custom_section(template, &self.vars, config, ctx)
        } else {
            let mut merged = self.vars.clone();
            for (k, v) in extra_vars {
                merged.insert(k.clone(), v.clone());
            }
            expand_custom_section(template, &merged, config, ctx)
        }
    }
}
