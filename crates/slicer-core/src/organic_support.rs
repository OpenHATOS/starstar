// Ported from PrusaSlicer version_2.9.7 (`src/libslic3r/Support/OrganicSupport.cpp`, `TreeSupport.cpp`).
// Copyright (c) Prusa Research a.s.
// SPDX-License-Identifier: AGPL-3.0-only

//! Organic (tree) support structure generation.

use starstar_slicer_geom::{ExPolygon, Point, Polygon, clipper_utils};

/// Configuration for organic (tree) support generation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OrganicSupportConfig {
    /// Maximum branch angle in degrees (`support_tree_angle`).
    pub branch_angle_deg: f64,
    /// Tip diameter in mm (`support_tree_tip_diameter`).
    pub tip_diameter_mm: f64,
    /// Trunk diameter in mm (`support_tree_branch_diameter`).
    pub trunk_diameter_mm: f64,
    /// Branch diameter angle taper in degrees (`support_tree_branch_diameter_angle`).
    pub diameter_angle_deg: f64,
    /// XY distance from object in mm.
    pub xy_distance_mm: f64,
}

impl Default for OrganicSupportConfig {
    fn default() -> Self {
        Self {
            branch_angle_deg: 40.0,
            tip_diameter_mm: 0.8,
            trunk_diameter_mm: 2.0,
            diameter_angle_deg: 5.0,
            xy_distance_mm: 0.5,
        }
    }
}

/// A single node in an organic support tree.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TreeNode {
    /// Center position in mm.
    pub position_mm: [f64; 3],
    /// Radius at this layer in mm.
    pub radius_mm: f64,
    /// Layer index.
    pub layer_idx: usize,
}

/// Per-layer organic support contours.
#[derive(Debug, Clone, PartialEq)]
pub struct OrganicSupportLayer {
    /// Layer Z in mm.
    pub print_z: f64,
    /// Tree branch cross-section polygons.
    pub contours: Vec<ExPolygon>,
}

/// Generates organic tree support nodes and per-layer contours from overhang tip points.
#[must_use]
pub fn generate_organic_supports(
    layer_zs: &[f64],
    tip_points_per_layer: &[Vec<[f64; 2]>],
    config: OrganicSupportConfig,
) -> Vec<OrganicSupportLayer> {
    if layer_zs.is_empty() || layer_zs.len() != tip_points_per_layer.len() {
        return Vec::new();
    }

    let n = layer_zs.len();
    let tip_r = (config.tip_diameter_mm * 0.5).max(0.2);
    let max_r = (config.trunk_diameter_mm * 0.5).max(tip_r);
    let taper_tan = config.diameter_angle_deg.to_radians().tan().max(0.0);

    let mut nodes_per_layer: Vec<Vec<TreeNode>> = vec![Vec::new(); n];
    let mut active: Vec<TreeNode> = Vec::new();

    for i in (0..n).rev() {
        let z = layer_zs[i];
        let dz = if i + 1 < n {
            (layer_zs[i + 1] - z).max(0.0)
        } else {
            0.0
        };

        // Grow existing branches downward.
        for node in &mut active {
            node.radius_mm = (node.radius_mm + dz * taper_tan).min(max_r);
            node.position_mm[2] = z;
            node.layer_idx = i;
        }

        // Add new tips at this layer.
        for &pt in &tip_points_per_layer[i] {
            active.push(TreeNode {
                position_mm: [pt[0], pt[1], z],
                radius_mm: tip_r,
                layer_idx: i,
            });
        }

        nodes_per_layer[i].clone_from(&active);
    }

    nodes_per_layer
        .into_iter()
        .enumerate()
        .map(|(i, nodes)| {
            let polys: Vec<Polygon> = nodes
                .iter()
                .map(|node| {
                    circle_polygon([node.position_mm[0], node.position_mm[1]], node.radius_mm)
                })
                .collect();
            let contours = if polys.is_empty() {
                Vec::new()
            } else {
                clipper_utils::union_ex(
                    &polys,
                    &[],
                    starstar_slicer_geom::clipper::PolyFillType::NonZero,
                )
            };
            OrganicSupportLayer {
                print_z: layer_zs[i],
                contours,
            }
        })
        .collect()
}

#[allow(clippy::cast_possible_truncation)]
fn circle_polygon(center_mm: [f64; 2], r_mm: f64) -> Polygon {
    const SEGMENTS: u32 = 16;
    let mut pts = Vec::with_capacity(SEGMENTS as usize);
    for k in 0..SEGMENTS {
        let angle = f64::from(k) * std::f64::consts::TAU / f64::from(SEGMENTS);
        let x = ((center_mm[0] + r_mm * angle.cos()) * 1_000_000.0).round() as i32;
        let y = ((center_mm[1] + r_mm * angle.sin()) * 1_000_000.0).round() as i32;
        pts.push(Point::new(x, y));
    }
    Polygon::new(pts)
}
