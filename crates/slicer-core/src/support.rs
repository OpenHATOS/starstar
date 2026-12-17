// Ported from PrusaSlicer version_2.9.7 (`src/libslic3r/Support/SupportMaterial.cpp`, `SupportCommon.cpp`).
// Copyright (c) Prusa Research a.s.
// SPDX-License-Identifier: AGPL-3.0-only

//! Traditional support generation (grid and snug styles).

use starstar_slicer_geom::clipper::{JoinType, PolyFillType};
use starstar_slicer_geom::clipper_utils::{self, ApplySafetyOffset};
use starstar_slicer_geom::{ExPolygon, Polygon};

/// Traditional support style (`support_material_style`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SupportStyle {
    /// Grid support (expanded, merged into a regular grid).
    Grid,
    /// Snug support (tightly conforms to overhang projections).
    Snug,
}

/// Configuration for traditional support generation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SupportConfig {
    /// Support style (`Grid` or `Snug`).
    pub style: SupportStyle,
    /// Overhang threshold angle in degrees (`0.0` = auto).
    pub threshold_deg: f64,
    /// XY distance from object perimeters in scaled units.
    pub xy_separation: i64,
    /// Number of top interface layers.
    pub top_interface_layers: usize,
    /// Number of bottom interface layers.
    pub bottom_interface_layers: usize,
    /// Whether `support_material_auto` is enabled.
    pub auto: bool,
}

impl Default for SupportConfig {
    fn default() -> Self {
        Self {
            style: SupportStyle::Snug,
            threshold_deg: 50.0,
            xy_separation: 500_000,
            top_interface_layers: 2,
            bottom_interface_layers: 0,
            auto: true,
        }
    }
}

/// Per-layer support regions.
#[derive(Debug, Clone, PartialEq)]
pub struct SupportLayer {
    /// Layer Z in mm.
    pub print_z: f64,
    /// Base support polygons.
    pub base: Vec<ExPolygon>,
    /// Top/bottom interface polygons.
    pub interface: Vec<ExPolygon>,
}

/// Generates traditional support layers (grid or snug) from per-layer object slices.
#[must_use]
pub fn generate_traditional_supports(
    layer_zs: &[f64],
    object_slices: &[Vec<ExPolygon>],
    config: SupportConfig,
) -> Vec<SupportLayer> {
    if layer_zs.is_empty() || layer_zs.len() != object_slices.len() || !config.auto {
        return Vec::new();
    }

    let n = layer_zs.len();
    let mut contact_areas: Vec<Vec<ExPolygon>> = vec![Vec::new(); n];

    // Detect overhangs by subtracting the layer below from each layer above.
    for i in 1..n {
        if object_slices[i].is_empty() {
            continue;
        }
        let upper_polys: Vec<Polygon> =
            object_slices[i].iter().map(|e| e.contour.clone()).collect();
        let lower_polys: Vec<Polygon> = object_slices[i - 1]
            .iter()
            .map(|e| e.contour.clone())
            .collect();
        let overhang = clipper_utils::diff_ex(&upper_polys, &lower_polys, ApplySafetyOffset::No);
        if !overhang.is_empty() {
            // Project contact area downward to layer i - 1.
            contact_areas[i - 1] = overhang;
        }
    }

    // Propagate support columns downward and apply style (Snug vs Grid).
    let mut layers: Vec<SupportLayer> = Vec::with_capacity(n);
    let mut propagated: Vec<ExPolygon> = Vec::new();

    // Walk top-down to project support columns to the bed.
    let mut column_per_layer: Vec<Vec<ExPolygon>> = vec![Vec::new(); n];
    for i in (0..n).rev() {
        let mut combined: Vec<Polygon> = propagated.iter().map(|e| e.contour.clone()).collect();
        combined.extend(contact_areas[i].iter().map(|e| e.contour.clone()));
        if combined.is_empty() {
            continue;
        }
        let obj_contours: Vec<Polygon> =
            object_slices[i].iter().map(|e| e.contour.clone()).collect();
        let cleared = if obj_contours.is_empty() {
            clipper_utils::union_ex(&combined, &[], PolyFillType::NonZero)
        } else {
            #[allow(clippy::cast_precision_loss)]
            let expanded_obj = clipper_utils::offset(
                &obj_contours,
                config.xy_separation as f32,
                JoinType::Miter,
                2.0,
            );
            clipper_utils::diff_ex(&combined, &expanded_obj, ApplySafetyOffset::No)
        };
        if config.style == SupportStyle::Grid {
            let merged = clipper_utils::union_ex(
                &cleared
                    .iter()
                    .map(|e| e.contour.clone())
                    .collect::<Vec<_>>(),
                &[],
                PolyFillType::NonZero,
            );
            propagated.clone_from(&merged);
            column_per_layer[i] = merged;
        } else {
            propagated.clone_from(&cleared);
            column_per_layer[i] = cleared;
        }
    }

    for i in 0..n {
        let is_interface = config.top_interface_layers > 0 && !contact_areas[i].is_empty();
        let (base, interface) = if is_interface {
            (Vec::new(), std::mem::take(&mut column_per_layer[i]))
        } else {
            (std::mem::take(&mut column_per_layer[i]), Vec::new())
        };
        layers.push(SupportLayer {
            print_z: layer_zs[i],
            base,
            interface,
        });
    }

    layers
}
