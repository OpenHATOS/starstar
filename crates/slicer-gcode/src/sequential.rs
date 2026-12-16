// Ported from PrusaSlicer version_2.9.7 (`src/libslic3r/GCode.cpp`, `src/libslic3r/Print.cpp`).
// Copyright (c) Prusa Research a.s.
// SPDX-License-Identifier: AGPL-3.0-only

//! Multi-object instances and `complete_objects` sequential printing.

/// Configuration for `complete_objects` sequential printing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SequentialConfig {
    /// Whether `complete_objects` is enabled.
    pub complete_objects: bool,
    /// Extruder clearance radius in mm (`extruder_clearance_radius`).
    pub clearance_radius_mm: f64,
    /// Extruder clearance height in mm (`extruder_clearance_height`).
    pub clearance_height_mm: f64,
}

impl Default for SequentialConfig {
    fn default() -> Self {
        Self {
            complete_objects: false,
            clearance_radius_mm: 20.0,
            clearance_height_mm: 20.0,
        }
    }
}

/// An object instance on the print bed for sequential ordering.
#[derive(Debug, Clone, PartialEq)]
pub struct SequentialInstance {
    /// Object index.
    pub object_idx: usize,
    /// Instance index within the object.
    pub instance_idx: usize,
    /// Center X in mm.
    pub center_x_mm: f64,
    /// Center Y in mm.
    pub center_y_mm: f64,
    /// Bounding box min `[x, y]` in mm.
    pub min_xy_mm: [f64; 2],
    /// Bounding box max `[x, y]` in mm.
    pub max_xy_mm: [f64; 2],
    /// Maximum Z height in mm.
    pub max_z_mm: f64,
}

/// Orders instances for printing:
/// - When `complete_objects` is `false`, returns instances in original order.
/// - When `complete_objects` is `true`, sorts by `max_z_mm` ascending (shortest first)
///   and breaks ties by nearest-neighbor XY distance from `(0, 0)` (front-left).
#[must_use]
pub fn order_sequential_instances(
    instances: &[SequentialInstance],
    config: SequentialConfig,
) -> Vec<usize> {
    if instances.is_empty() {
        return Vec::new();
    }
    if !config.complete_objects {
        return (0..instances.len()).collect();
    }

    let mut remaining: Vec<usize> = (0..instances.len()).collect();
    // Sort by height ascending first.
    remaining.sort_by(|&a, &b| {
        instances[a]
            .max_z_mm
            .total_cmp(&instances[b].max_z_mm)
            .then_with(|| a.cmp(&b))
    });

    let mut ordered = Vec::with_capacity(instances.len());
    let mut cur_x = 0.0_f64;
    let mut cur_y = 0.0_f64;
    while !remaining.is_empty() {
        let min_z = instances[remaining[0]].max_z_mm;
        // Pick the nearest instance among those at the current minimum height (within 0.01 mm).
        let mut best_pos = 0;
        let mut best_d2 = f64::INFINITY;
        for (pos, &idx) in remaining.iter().enumerate() {
            if (instances[idx].max_z_mm - min_z).abs() > 0.01 {
                break;
            }
            let dx = instances[idx].center_x_mm - cur_x;
            let dy = instances[idx].center_y_mm - cur_y;
            let d2 = dx * dx + dy * dy;
            if d2 < best_d2 {
                best_d2 = d2;
                best_pos = pos;
            }
        }
        let chosen = remaining.remove(best_pos);
        cur_x = instances[chosen].center_x_mm;
        cur_y = instances[chosen].center_y_mm;
        ordered.push(chosen);
    }
    ordered
}

/// Validates that sequential instances satisfy `extruder_clearance_radius` and
/// `extruder_clearance_height` (matching `PrusaSlicer` `Print::validate`).
///
/// # Errors
/// Returns an error message if two instances collide within the extruder clearance cylinder.
pub fn validate_sequential_clearance(
    instances: &[SequentialInstance],
    config: SequentialConfig,
) -> Result<(), String> {
    if !config.complete_objects || instances.len() <= 1 {
        return Ok(());
    }
    for i in 0..instances.len() {
        for j in (i + 1)..instances.len() {
            let a = &instances[i];
            let b = &instances[j];
            let dx = (a.min_xy_mm[0] - b.max_xy_mm[0])
                .max(b.min_xy_mm[0] - a.max_xy_mm[0])
                .max(0.0);
            let dy = (a.min_xy_mm[1] - b.max_xy_mm[1])
                .max(b.min_xy_mm[1] - a.max_xy_mm[1])
                .max(0.0);
            let dist = (dx * dx + dy * dy).sqrt();
            if dist < config.clearance_radius_mm
                && a.max_z_mm.min(b.max_z_mm) > config.clearance_height_mm
            {
                return Err(format!(
                    "objects ({}, {}) and ({}, {}) are too close for sequential printing (dist={dist:.2}mm < {:.2}mm)",
                    a.object_idx,
                    a.instance_idx,
                    b.object_idx,
                    b.instance_idx,
                    config.clearance_radius_mm
                ));
            }
        }
    }
    Ok(())
}
