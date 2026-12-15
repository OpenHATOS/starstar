//! `TriangleMeshSlicer`: slice triangle meshes at Z planes into 2D contours.
//!
//! Translated from `src/libslic3r/TriangleMeshSlicer.{hpp,cpp}` of
//! `PrusaSlicer` `version_2.9.7`.
//! Copyright (C) Prusa Research 2021 - 2023 Vojtěch Bubník et al.
//! (`AGPL-3.0-only`).

#![allow(
    clippy::float_cmp,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    clippy::many_single_char_names,
    clippy::too_many_lines
)]

mod intersect;
mod loops;

use starstar_slicer_geom::clipper::{JoinType, PolyFillType};
use starstar_slicer_geom::clipper_utils::{offset_ex, union_ex};
use starstar_slicer_geom::{ExPolygon, ExPolygons, Polygons, scale_};

use crate::IndexedTriangleSet;

/// Slicing contour orientation and fill-rule mode (`MeshSlicingParams::SlicingMode`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SlicingMode {
    /// Regular slicing, maintaining contour orientation (`NonZero` in `slice_mesh_ex`).
    #[default]
    Regular = 0,
    /// Even-odd fill rule in `slice_mesh_ex`.
    EvenOdd = 1,
    /// Reorient all contours CCW (`NonZero` in `slice_mesh_ex`, closing holes).
    Positive = 2,
    /// Reorient all contours CCW and keep only the largest-area contour.
    PositiveLargestContour = 3,
}

/// Parameters for [`slice_mesh`] and [`slice_mesh_single`].
#[derive(Debug, Clone, Default)]
pub struct MeshSlicingParams {
    pub mode: SlicingMode,
    pub slicing_mode_normal_below_layer: usize,
    pub mode_below: SlicingMode,
    /// Optional row-major 3×4 affine transform applied during slicing.
    pub trafo: Option<[[f64; 4]; 3]>,
}

/// Extended parameters for [`slice_mesh_ex`].
#[derive(Debug, Clone, Default)]
pub struct MeshSlicingParamsEx {
    pub base: MeshSlicingParams,
    pub closing_radius: f32,
    pub extra_offset: f32,
    pub resolution: f64,
}

/// Slices `mesh` at multiple ascending unscaled Z heights (`slice_mesh` in `TriangleMeshSlicer.cpp:1934-2017`).
///
/// Precondition: `zs` must be sorted in ascending order.
#[must_use]
pub fn slice_mesh(
    mesh: &IndexedTriangleSet,
    zs: &[f32],
    params: &MeshSlicingParams,
) -> Vec<Polygons> {
    let face_edge_ids = intersect::its_face_edge_ids(mesh, None);
    let mut lines =
        intersect::slice_make_lines_multi(mesh, params.trafo.as_ref(), &face_edge_ids, zs);

    lines
        .iter_mut()
        .enumerate()
        .map(|(idx, layer_lines)| {
            let mode = if idx < params.slicing_mode_normal_below_layer {
                params.mode_below
            } else {
                params.mode
            };
            loops::make_loops_layer(layer_lines, mode)
        })
        .collect()
}

/// Slices `mesh` at a single unscaled Z plane (`slice_mesh` in `TriangleMeshSlicer.cpp:2041-2110`).
#[must_use]
pub fn slice_mesh_single(
    mesh: &IndexedTriangleSet,
    plane_z: f32,
    params: &MeshSlicingParams,
) -> Polygons {
    let tf = params.trafo.as_ref().map(intersect::make_trafo_for_slicing);
    let vertex_side: Vec<i8> = mesh
        .vertices
        .iter()
        .map(|&v| {
            let z = if let Some(ref tf_m) = tf {
                intersect::apply_trafo_f32(tf_m, v)[2]
            } else {
                v[2]
            };
            if z < plane_z {
                -1
            } else {
                i8::from(z != plane_z)
            }
        })
        .collect();

    let face_mask: Vec<bool> = mesh
        .indices
        .iter()
        .map(|face| {
            let s0 = vertex_side[face[0] as usize];
            let s1 = vertex_side[face[1] as usize];
            let s2 = vertex_side[face[2] as usize];
            s0 * s1 <= 0 || s1 * s2 <= 0 || s0 * s2 <= 0
        })
        .collect();

    let face_edge_ids = intersect::its_face_edge_ids(mesh, Some(&face_mask));
    let mut lines = intersect::slice_make_lines_single(
        mesh,
        params.trafo.as_ref(),
        &face_edge_ids,
        plane_z,
        &face_mask,
    );
    let mode = if params.slicing_mode_normal_below_layer > 0 {
        params.mode_below
    } else {
        params.mode
    };
    loops::make_loops_layer(&mut lines, mode)
}

fn expolygons_to_polygons(expolygons: &[ExPolygon]) -> Polygons {
    let mut out = Vec::new();
    for ex in expolygons {
        out.push(ex.contour.clone());
        out.extend(ex.holes.iter().cloned());
    }
    out
}

fn make_expolygons(
    loops: &Polygons,
    closing_radius: f32,
    extra_offset: f32,
    fill_type: PolyFillType,
) -> ExPolygons {
    let (offset_out, offset_in) = if closing_radius >= extra_offset {
        (
            scale_(f64::from(closing_radius)),
            -scale_(f64::from(closing_radius - extra_offset)),
        )
    } else {
        (scale_(f64::from(extra_offset)), 0.0)
    };

    let unioned = union_ex(loops, &[], fill_type);
    if offset_out > 0.0 && offset_in < 0.0 {
        let polys_u = expolygons_to_polygons(&unioned);
        let expanded = offset_ex(&polys_u, offset_out as f32, JoinType::Miter, 2.0);
        let polys_e = expolygons_to_polygons(&expanded);
        offset_ex(&polys_e, offset_in as f32, JoinType::Miter, 2.0)
    } else if offset_out > 0.0 {
        let polys_u = expolygons_to_polygons(&unioned);
        offset_ex(&polys_u, offset_out as f32, JoinType::Miter, 2.0)
    } else if offset_in < 0.0 {
        let polys_u = expolygons_to_polygons(&unioned);
        offset_ex(&polys_u, offset_in as f32, JoinType::Miter, 2.0)
    } else {
        unioned
    }
}

/// Slices `mesh` into [`ExPolygons`] at multiple Z heights (`slice_mesh_ex`).
#[must_use]
pub fn slice_mesh_ex(
    mesh: &IndexedTriangleSet,
    zs: &[f32],
    params: &MeshSlicingParamsEx,
) -> Vec<ExPolygons> {
    let mut slicing_params = params.base.clone();
    if slicing_params.mode == SlicingMode::PositiveLargestContour {
        slicing_params.mode = SlicingMode::Positive;
    }
    if slicing_params.mode_below == SlicingMode::PositiveLargestContour {
        slicing_params.mode_below = SlicingMode::Positive;
    }
    let layers_p = slice_mesh(mesh, zs, &slicing_params);
    let _resolution = scale_(params.resolution) as f32;

    layers_p
        .iter()
        .enumerate()
        .map(|(layer_id, loops)| {
            let this_mode = if layer_id < params.base.slicing_mode_normal_below_layer {
                params.base.mode_below
            } else {
                params.base.mode
            };
            let fill_type = match this_mode {
                SlicingMode::EvenOdd => PolyFillType::EvenOdd,
                SlicingMode::PositiveLargestContour => PolyFillType::Positive,
                SlicingMode::Regular | SlicingMode::Positive => PolyFillType::NonZero,
            };
            let mut ex =
                make_expolygons(loops, params.closing_radius, params.extra_offset, fill_type);
            if this_mode == SlicingMode::PositiveLargestContour && ex.len() > 1 {
                let mut best_idx = 0usize;
                let mut best_area = -1.0_f64;
                for (i, poly) in ex.iter().enumerate() {
                    let a = poly.contour.area().abs();
                    if a > best_area {
                        best_area = a;
                        best_idx = i;
                    }
                }
                let best = ex.swap_remove(best_idx);
                ex = vec![best];
            }
            ex
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::load_obj_str;

    fn unit_cube_mesh() -> IndexedTriangleSet {
        let obj = "\
v 0 0 0
v 10 0 0
v 10 10 0
v 0 10 0
v 0 0 10
v 10 0 10
v 10 10 10
v 0 10 10
f 1 4 3 2
f 5 6 7 8
f 1 2 6 5
f 2 3 7 6
f 3 4 8 7
f 4 1 5 8
";
        load_obj_str(obj).expect("cube").its
    }

    #[test]
    fn cube_slice_at_mid_bottom_top_and_outside() {
        let its = unit_cube_mesh();
        let params = MeshSlicingParams::default();

        let mid = slice_mesh_single(&its, 5.0, &params);
        assert_eq!(mid.len(), 1);
        assert!((mid[0].area() - 100.0e12).abs() < 1.0);

        let bottom = slice_mesh_single(&its, 0.0, &params);
        assert!(bottom.is_empty(), "bottom Z=0 is excluded from slice_mesh");

        let top = slice_mesh_single(&its, 10.0, &params);
        assert_eq!(top.len(), 1, "top Z=10 is included in slice_mesh");

        let out = slice_mesh_single(&its, 15.0, &params);
        assert_eq!(out, Vec::new());
    }

    #[test]
    fn slicing_modes_positive_and_largest_contour() {
        let its = unit_cube_mesh();
        let pos = slice_mesh_single(
            &its,
            5.0,
            &MeshSlicingParams {
                mode: SlicingMode::Positive,
                ..MeshSlicingParams::default()
            },
        );
        assert_eq!(pos.len(), 1);
        assert!(pos[0].area() > 0.0);

        let largest = slice_mesh_single(
            &its,
            5.0,
            &MeshSlicingParams {
                mode: SlicingMode::PositiveLargestContour,
                ..MeshSlicingParams::default()
            },
        );
        assert_eq!(largest.len(), 1);
        assert!(largest[0].area() > 0.0);
    }

    #[test]
    fn slice_mesh_ex_produces_expolygon() {
        let its = unit_cube_mesh();
        let ex_layers = slice_mesh_ex(&its, &[5.0], &MeshSlicingParamsEx::default());
        assert_eq!(ex_layers.len(), 1);
        assert_eq!(ex_layers[0].len(), 1);
        assert_eq!(ex_layers[0][0].holes, Vec::new());
    }
}
