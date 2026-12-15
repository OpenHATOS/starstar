//! Layer Z slicing parameters and height generation.
//!
//! Translated from `src/libslic3r/{Slicing,SlicingAdaptive}.{hpp,cpp}` of
//! `PrusaSlicer` `version_2.9.7`.
//! Copyright (C) Prusa Research 2016 - 2023 Vojtěch Bubník et al.
//! (`AGPL-3.0-only`).

#![allow(clippy::float_cmp)]

use starstar_slicer_config::flat::FlatConfig;
use starstar_slicer_config::value::{FloatOrPercent, Value};

/// Minimum allowed layer height in mm (`MIN_LAYER_HEIGHT` in `Slicing.cpp`).
pub const MIN_LAYER_HEIGHT: f64 = 0.01;
/// Geometric epsilon in mm (`EPSILON` in `libslic3r.h`).
pub const EPSILON: f64 = 1e-4;

fn get_float(config: &FlatConfig, key: &str, default: f64) -> f64 {
    match config.get(key) {
        Some(Value::Float(Some(v))) => *v,
        _ => default,
    }
}

fn get_float_or_percent(config: &FlatConfig, key: &str) -> FloatOrPercent {
    match config.get(key) {
        Some(Value::FloatOrPercent(Some(v))) => *v,
        _ => FloatOrPercent {
            value: 0.0,
            percent: false,
        },
    }
}

fn get_int(config: &FlatConfig, key: &str, default: i32) -> i32 {
    match config.get(key) {
        Some(Value::Int(Some(v))) => *v,
        _ => default,
    }
}

fn get_bool(config: &FlatConfig, key: &str) -> bool {
    matches!(config.get(key), Some(Value::Bool(true)))
}

fn get_floats_at(config: &FlatConfig, key: &str, idx: usize, default: f64) -> f64 {
    match config.get(key) {
        Some(Value::Floats(vals)) if !vals.is_empty() => vals
            .get(idx)
            .or_else(|| vals.last())
            .and_then(|v| *v)
            .unwrap_or(default),
        _ => default,
    }
}

fn min_layer_height_from_nozzle(config: &FlatConfig, extruder_1based: i32) -> f64 {
    let idx = if extruder_1based <= 0 {
        0
    } else {
        usize::try_from(extruder_1based - 1).unwrap_or(0)
    };
    let min_lh = get_floats_at(config, "min_layer_height", idx, 0.0);
    if min_lh == 0.0 {
        MIN_LAYER_HEIGHT
    } else {
        min_lh.max(MIN_LAYER_HEIGHT)
    }
}

fn max_layer_height_from_nozzle(config: &FlatConfig, extruder_1based: i32) -> f64 {
    let idx = if extruder_1based <= 0 {
        0
    } else {
        usize::try_from(extruder_1based - 1).unwrap_or(0)
    };
    let max_lh = get_floats_at(config, "max_layer_height", idx, 0.0);
    if max_lh == 0.0 {
        0.75 * get_floats_at(config, "nozzle_diameter", idx, 0.4)
    } else {
        max_lh
    }
}

fn compute_layer_height_bounds(
    config: &FlatConfig,
    layer_height: f64,
    raft_layers: i32,
    support_ext: i32,
    support_iface_ext: i32,
) -> (f64, f64) {
    let mut min_lh = MIN_LAYER_HEIGHT;
    let mut max_lh = f64::MAX;
    let has_supports = get_bool(config, "support_material")
        || raft_layers > 0
        || get_int(config, "support_material_enforce_layers", 0) > 0;
    if has_supports {
        min_lh = min_layer_height_from_nozzle(config, support_ext)
            .max(min_layer_height_from_nozzle(config, support_iface_ext));
        max_lh = max_layer_height_from_nozzle(config, support_ext)
            .min(max_layer_height_from_nozzle(config, support_iface_ext));
    }
    min_lh = min_lh
        .max(min_layer_height_from_nozzle(config, 1))
        .min(layer_height);
    max_lh = max_lh
        .min(max_layer_height_from_nozzle(config, 1))
        .max(layer_height);
    (min_lh, max_lh)
}

/// Parameters controlling Z-layer generation (`SlicingParameters` in `Slicing.hpp`).
#[derive(Debug, Clone, PartialEq)]
pub struct SlicingParameters {
    pub layer_height: f64,
    pub first_print_layer_height: f64,
    pub first_object_layer_height: f64,
    pub object_print_z_min: f64,
    pub object_print_z_max: f64,
    pub object_print_z_uncompensated_max: f64,
    pub object_shrinkage_compensation_z: f64,
    pub min_layer_height: f64,
    pub max_layer_height: f64,
    pub base_raft_layers: i32,
    pub interface_raft_layers: i32,
    pub soluble_interface: bool,
    pub gap_raft_object: f64,
    pub gap_object_support: f64,
    pub gap_support_object: f64,
    pub raft_base_top_z: f64,
    pub raft_interface_top_z: f64,
    pub raft_contact_top_z: f64,
    pub base_raft_layer_height: f64,
    pub interface_raft_layer_height: f64,
    pub contact_raft_layer_height: f64,
    pub first_object_layer_bridging: bool,
}

impl SlicingParameters {
    /// Creates `SlicingParameters` from a resolved [`FlatConfig`] and object height
    /// (`SlicingParameters::create_from_config` in `Slicing.cpp:68-165`).
    #[must_use]
    pub fn create_from_config(config: &FlatConfig, object_height: f64) -> Self {
        let layer_height = get_float(config, "layer_height", 0.2);
        let first_lh_opt = get_float_or_percent(config, "first_layer_height");
        let first_lh_abs = if first_lh_opt.percent {
            layer_height * (first_lh_opt.value * 0.01)
        } else {
            first_lh_opt.value
        };
        let first_layer_height = if first_lh_abs <= 0.0 {
            layer_height
        } else {
            first_lh_abs
        };

        let support_ext = get_int(config, "support_material_extruder", 1);
        let support_iface_ext = get_int(config, "support_material_interface_extruder", 1);
        let support_dmr = get_floats_at(
            config,
            "nozzle_diameter",
            usize::try_from((support_ext - 1).max(0)).unwrap_or(0),
            0.4,
        );
        let support_iface_dmr = get_floats_at(
            config,
            "nozzle_diameter",
            usize::try_from((support_iface_ext - 1).max(0)).unwrap_or(0),
            0.4,
        );

        let support_contact = get_float(config, "support_material_contact_distance", 0.2);
        let soluble_interface = support_contact == 0.0;
        let raft_layers = get_int(config, "raft_layers", 0);

        let (min_lh, max_lh) = compute_layer_height_bounds(
            config,
            layer_height,
            raft_layers,
            support_ext,
            support_iface_ext,
        );

        let (gap_raft_object, gap_object_support, gap_support_object) = if soluble_interface {
            (0.0, 0.0, 0.0)
        } else {
            let bottom_contact = get_float(config, "support_material_bottom_contact_distance", 0.0);
            let obj_sup = if bottom_contact <= 0.0 {
                support_contact
            } else {
                bottom_contact
            };
            (
                get_float(config, "raft_contact_distance", 0.1),
                obj_sup,
                support_contact,
            )
        };

        let mut params = Self {
            layer_height,
            first_print_layer_height: first_layer_height,
            first_object_layer_height: first_layer_height,
            object_print_z_min: 0.0,
            object_print_z_max: object_height,
            object_print_z_uncompensated_max: object_height,
            object_shrinkage_compensation_z: 1.0,
            min_layer_height: min_lh,
            max_layer_height: max_lh,
            base_raft_layers: raft_layers,
            interface_raft_layers: 0,
            soluble_interface,
            gap_raft_object,
            gap_object_support,
            gap_support_object,
            raft_base_top_z: 0.0,
            raft_interface_top_z: 0.0,
            raft_contact_top_z: 0.0,
            base_raft_layer_height: 0.0,
            interface_raft_layer_height: 0.0,
            contact_raft_layer_height: 0.0,
            first_object_layer_bridging: false,
        };
        params.configure_raft(
            raft_layers,
            first_layer_height,
            support_dmr,
            support_iface_dmr,
        );
        params.object_print_z_max = params.object_print_z_min + object_height;
        params
    }

    fn configure_raft(
        &mut self,
        raft_layers: i32,
        first_layer_height: f64,
        support_dmr: f64,
        support_iface_dmr: f64,
    ) {
        if raft_layers <= 0 {
            return;
        }
        self.interface_raft_layers = (raft_layers + 1) / 2;
        self.base_raft_layers = raft_layers - self.interface_raft_layers;
        self.base_raft_layer_height = self.layer_height.max(0.75 * support_dmr);
        self.interface_raft_layer_height = self.layer_height.max(0.75 * support_iface_dmr);
        self.contact_raft_layer_height = self.layer_height.max(0.75 * support_iface_dmr);
        self.first_object_layer_height = self.layer_height;
        self.first_object_layer_bridging = false;

        if raft_layers == 1 {
            self.contact_raft_layer_height = first_layer_height;
            self.raft_contact_top_z = first_layer_height;
        } else {
            self.raft_base_top_z = first_layer_height
                + f64::from(self.base_raft_layers - 1) * self.base_raft_layer_height;
            self.raft_interface_top_z = self.raft_base_top_z
                + f64::from(self.interface_raft_layers - 1) * self.interface_raft_layer_height;
            self.raft_contact_top_z = self.raft_interface_top_z + self.contact_raft_layer_height;
        }
        self.object_print_z_min = self.raft_contact_top_z + self.gap_raft_object;
    }

    #[must_use]
    pub const fn has_raft(&self) -> bool {
        self.base_raft_layers + self.interface_raft_layers > 0
    }

    #[must_use]
    pub fn first_object_layer_height_fixed(&self) -> bool {
        !self.has_raft() || self.first_object_layer_height > 0.0
    }

    #[must_use]
    pub fn object_print_z_height(&self) -> f64 {
        self.object_print_z_max - self.object_print_z_min
    }
}

/// Default uniform layer height profile `[z0, h0, z_max, h_max]`.
#[must_use]
pub fn generate_layer_height_profile(slicing_params: &SlicingParameters) -> Vec<f64> {
    vec![
        0.0,
        slicing_params.layer_height,
        slicing_params.object_print_z_height(),
        slicing_params.layer_height,
    ]
}

fn lerp(a: f64, b: f64, t: f64) -> f64 {
    (1.0 - t) * a + t * b
}

/// Generates alternating `[bottom_z, top_z, ...]` pairs for object layers
/// (`generate_object_layers` in `Slicing.cpp:606-661`).
#[must_use]
pub fn generate_object_layers(
    slicing_params: &SlicingParameters,
    layer_height_profile: &[f64],
) -> Vec<f64> {
    if layer_height_profile.is_empty()
        || slicing_params.layer_height <= 0.0
        || slicing_params.min_layer_height <= 0.0
    {
        return Vec::new();
    }

    let mut print_z = 0.0;
    let mut out = Vec::new();

    if slicing_params.first_object_layer_height_fixed() {
        out.push(0.0);
        print_z = slicing_params.first_object_layer_height;
        out.push(print_z);
    }

    let shrinkage_z = slicing_params.object_shrinkage_compensation_z;
    let mut idx_profile = 0usize;
    let mut slice_z = print_z + 0.5 * slicing_params.min_layer_height;
    let total_height = slicing_params.object_print_z_height();

    while slice_z < total_height {
        let mut height = slicing_params.min_layer_height;
        if idx_profile < layer_height_profile.len() {
            let mut next = idx_profile + 2;
            while next < layer_height_profile.len()
                && slice_z >= layer_height_profile[next] * shrinkage_z
            {
                idx_profile = next;
                next += 2;
            }
            let z1 = layer_height_profile[idx_profile] * shrinkage_z;
            let h1 = layer_height_profile[idx_profile + 1];
            height = h1;
            if next < layer_height_profile.len() {
                let z2 = layer_height_profile[next] * shrinkage_z;
                let h2 = layer_height_profile[next + 1];
                height = lerp(h1, h2, (slice_z - z1) / (z2 - z1));
            }
        }
        slice_z = print_z + 0.5 * height;
        if slice_z >= total_height {
            break;
        }
        out.push(print_z);
        print_z += height;
        slice_z = print_z + 0.5 * slicing_params.min_layer_height;
        out.push(print_z);
    }

    out
}
