//! Triangle-plane intersection and edge-ID generation for `TriangleMeshSlicer`.
//!
//! Translated from `src/libslic3r/TriangleMesh.cpp` (`its_face_edge_ids_impl`)
//! and `src/libslic3r/TriangleMeshSlicer.cpp` (`slice_facet`,
//! `slice_facet_at_zs`, `slice_make_lines`,
//! `transform_mesh_vertices_for_slicing`) of `PrusaSlicer` `version_2.9.7`.
//! Copyright (C) Prusa Research 2021 - 2023 (`AGPL-3.0-only`).

use starstar_slicer_geom::{Point, SCALING_FACTOR, stl_compat::sort_by};

use crate::{IndexedTriangleSet, Vec3f, Vec3i};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct IntersectionReference {
    pub point_id: i32,
    pub edge_id: i32,
}

impl IntersectionReference {
    pub const fn new(point_id: i32, edge_id: i32) -> Self {
        Self { point_id, edge_id }
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct IntersectionPoint {
    pt: Point,
    point_id: i32,
    edge_id: i32,
}

impl IntersectionPoint {
    const fn empty() -> Self {
        Self {
            pt: Point::new(0, 0),
            point_id: -1,
            edge_id: -1,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FacetEdgeType {
    General,
    Top,
    Bottom,
    Horizontal,
}

pub(crate) const NO_SEED: u16 = 0x100;
pub(crate) const SKIP: u16 = 0x200;

#[derive(Debug, Clone, Copy)]
pub(crate) struct IntersectionLine {
    pub a: Point,
    pub b: Point,
    pub a_id: i32,
    pub b_id: i32,
    pub edge_a_id: i32,
    pub edge_b_id: i32,
    pub edge_type: FacetEdgeType,
    pub flags: u16,
}

impl IntersectionLine {
    pub const fn new() -> Self {
        Self {
            a: Point::new(0, 0),
            b: Point::new(0, 0),
            a_id: -1,
            b_id: -1,
            edge_a_id: -1,
            edge_b_id: -1,
            edge_type: FacetEdgeType::General,
            flags: 0,
        }
    }

    #[inline]
    pub const fn skip(&self) -> bool {
        (self.flags & SKIP) != 0
    }

    #[inline]
    pub fn set_skip(&mut self) {
        self.flags |= SKIP;
    }

    #[inline]
    pub const fn is_seed_candidate(&self) -> bool {
        (self.flags & NO_SEED) == 0 && !self.skip()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FacetSliceType {
    NoSlice,
    Slicing,
    Cutting,
}

#[derive(Clone, Copy)]
struct EdgeToFace {
    vertex_low: i32,
    vertex_high: i32,
    face: i32,
    face_edge: i32,
}

impl EdgeToFace {
    #[inline]
    const fn same_edge(&self, other: &Self) -> bool {
        self.vertex_low == other.vertex_low && self.vertex_high == other.vertex_high
    }

    #[inline]
    const fn lower(&self, other: &Self) -> bool {
        self.vertex_low < other.vertex_low
            || (self.vertex_low == other.vertex_low && self.vertex_high < other.vertex_high)
    }
}

/// `its_face_edge_ids_impl` (`TriangleMesh.cpp:572-654`).
pub(crate) fn its_face_edge_ids(
    its: &IndexedTriangleSet,
    face_mask: Option<&[bool]>,
) -> Vec<Vec3i> {
    let mut out = vec![[-1_i32; 3]; its.indices.len()];
    let mut edges_map = Vec::with_capacity(its.indices.len() * 3);

    for (facet_idx, face) in its.indices.iter().enumerate() {
        if face_mask.is_some_and(|m| !m[facet_idx]) {
            continue;
        }
        for i in 0..3 {
            let mut v_low = face[i];
            let mut v_high = face[(i + 1) % 3];
            let mut face_edge = (i + 1) as i32;
            if v_low > v_high {
                std::mem::swap(&mut v_low, &mut v_high);
                face_edge = -face_edge;
            }
            edges_map.push(EdgeToFace {
                vertex_low: v_low,
                vertex_high: v_high,
                face: facet_idx as i32,
                face_edge,
            });
        }
    }

    sort_by(&mut edges_map, EdgeToFace::lower);

    let mut num_edges = 0_i32;
    let len = edges_map.len();
    for i in 0..len {
        if edges_map[i].face == -1 {
            continue;
        }
        let edge_i = edges_map[i];
        let mut found = None;
        let mut j = i + 1;
        while j < len && edge_i.same_edge(&edges_map[j]) {
            if edge_i.face_edge * edges_map[j].face_edge < 0 && edges_map[j].face != -1 {
                found = Some(j);
                break;
            }
            j += 1;
        }
        if found.is_none() {
            let mut j = i + 1;
            while j < len && edge_i.same_edge(&edges_map[j]) {
                if edges_map[j].face != -1 {
                    found = Some(j);
                    break;
                }
                j += 1;
            }
        }
        out[edge_i.face as usize][edge_i.face_edge.unsigned_abs() as usize - 1] = num_edges;
        if let Some(j_idx) = found {
            let edge_j = edges_map[j_idx];
            out[edge_j.face as usize][edge_j.face_edge.unsigned_abs() as usize - 1] = num_edges;
            edges_map[j_idx].face = -1;
        }
        num_edges += 1;
    }

    out
}

#[inline]
fn v3f_scaled_to_contour_point(x: f64, y: f64) -> Point {
    Point::new((x + 0.5_f64).floor() as i32, (y + 0.5_f64).floor() as i32)
}

#[inline]
fn v3f_scaled_f32_to_contour_point(v: Vec3f) -> Point {
    Point::new(
        (v[0] + 0.5_f32).floor() as i32,
        (v[1] + 0.5_f32).floor() as i32,
    )
}

/// `slice_facet` (`TriangleMeshSlicer.cpp:223-405`).
pub(crate) fn slice_facet(
    slice_z: f32,
    vertices: &[Vec3f; 3],
    indices: Vec3i,
    edge_ids: Vec3i,
    idx_vertex_lowest: usize,
    horizontal: bool,
) -> (FacetSliceType, IntersectionLine) {
    let mut line_out = IntersectionLine::new();
    let mut points = [IntersectionPoint::empty(); 3];
    let mut num_points = 0usize;
    let mut point_on_layer = usize::MAX;

    for j in 0..3 {
        let k = (idx_vertex_lowest + j) % 3;
        let l = (k + 1) % 3;
        let edge_id = edge_ids[k];
        let mut a_id = indices[k];
        let mut a = vertices[k];
        let mut b_id = indices[l];
        let mut b = vertices[l];

        if a[2] == slice_z && b[2] == slice_z {
            let result;
            if horizontal {
                line_out.edge_type = FacetEdgeType::Horizontal;
                result = FacetSliceType::Cutting;
                let v0 = vertices[0];
                let v1 = vertices[1];
                let v2 = vertices[2];
                let normal = (f64::from(v1[0]) - f64::from(v0[0]))
                    * (f64::from(v2[1]) - f64::from(v1[1]))
                    - (f64::from(v1[1]) - f64::from(v0[1])) * (f64::from(v2[0]) - f64::from(v1[0]));
                if normal < 0.0 {
                    std::mem::swap(&mut a, &mut b);
                    std::mem::swap(&mut a_id, &mut b_id);
                }
            } else {
                let third_below = vertices[0][2] < slice_z
                    || vertices[1][2] < slice_z
                    || vertices[2][2] < slice_z;
                result = if third_below {
                    FacetSliceType::Slicing
                } else {
                    FacetSliceType::Cutting
                };
                if third_below {
                    line_out.edge_type = FacetEdgeType::Top;
                    std::mem::swap(&mut a, &mut b);
                    std::mem::swap(&mut a_id, &mut b_id);
                } else {
                    line_out.edge_type = FacetEdgeType::Bottom;
                }
            }
            line_out.a = v3f_scaled_f32_to_contour_point(a);
            line_out.b = v3f_scaled_f32_to_contour_point(b);
            line_out.a_id = a_id;
            line_out.b_id = b_id;
            return (result, line_out);
        }

        if a[2] == slice_z {
            if point_on_layer == usize::MAX || points[point_on_layer].point_id != a_id {
                point_on_layer = num_points;
                points[num_points] = IntersectionPoint {
                    pt: v3f_scaled_f32_to_contour_point(a),
                    point_id: a_id,
                    edge_id: -1,
                };
                num_points += 1;
            }
        } else if b[2] == slice_z {
            if point_on_layer == usize::MAX || points[point_on_layer].point_id != b_id {
                point_on_layer = num_points;
                points[num_points] = IntersectionPoint {
                    pt: v3f_scaled_f32_to_contour_point(b),
                    point_id: b_id,
                    edge_id: -1,
                };
                num_points += 1;
            }
        } else if (a[2] < slice_z && b[2] > slice_z) || (b[2] < slice_z && a[2] > slice_z) {
            if a_id > b_id {
                std::mem::swap(&mut a_id, &mut b_id);
                std::mem::swap(&mut a, &mut b);
            }
            let t = (f64::from(slice_z) - f64::from(a[2])) / (f64::from(b[2]) - f64::from(a[2]));
            let pt = if t <= 0.0 {
                v3f_scaled_f32_to_contour_point(a)
            } else if t >= 1.0 {
                v3f_scaled_f32_to_contour_point(b)
            } else {
                let x = f64::from(a[0]) * (1.0 - t) + f64::from(b[0]) * t + 0.5;
                let y = f64::from(a[1]) * (1.0 - t) + f64::from(b[1]) * t + 0.5;
                v3f_scaled_to_contour_point(x, y)
            };
            points[num_points] = IntersectionPoint {
                pt,
                point_id: -1,
                edge_id,
            };
            num_points += 1;
        }
    }

    if num_points == 2 {
        line_out.edge_type = FacetEdgeType::General;
        line_out.a = points[1].pt;
        line_out.b = points[0].pt;
        line_out.a_id = points[1].point_id;
        line_out.b_id = points[0].point_id;
        line_out.edge_a_id = points[1].edge_id;
        line_out.edge_b_id = points[0].edge_id;
        (FacetSliceType::Slicing, line_out)
    } else {
        (FacetSliceType::NoSlice, line_out)
    }
}

#[inline]
pub(crate) fn scale_xy_identity(v: Vec3f) -> Vec3f {
    const SCALE_F32: f32 = SCALING_FACTOR as f32;
    [v[0] / SCALE_F32, v[1] / SCALE_F32, v[2]]
}

#[inline]
pub(crate) fn make_trafo_for_slicing(trafo: &[[f64; 4]; 3]) -> [[f32; 4]; 3] {
    const S: f64 = 1.0 / SCALING_FACTOR;
    [
        [
            (trafo[0][0] * S) as f32,
            (trafo[0][1] * S) as f32,
            (trafo[0][2] * S) as f32,
            (trafo[0][3] * S) as f32,
        ],
        [
            (trafo[1][0] * S) as f32,
            (trafo[1][1] * S) as f32,
            (trafo[1][2] * S) as f32,
            (trafo[1][3] * S) as f32,
        ],
        [
            trafo[2][0] as f32,
            trafo[2][1] as f32,
            trafo[2][2] as f32,
            trafo[2][3] as f32,
        ],
    ]
}

#[inline]
pub(crate) fn apply_trafo_f32(tf: &[[f32; 4]; 3], v: Vec3f) -> Vec3f {
    [
        tf[0][0] * v[0] + tf[0][1] * v[1] + tf[0][2] * v[2] + tf[0][3],
        tf[1][0] * v[0] + tf[1][1] * v[1] + tf[1][2] * v[2] + tf[1][3],
        tf[2][0] * v[0] + tf[2][1] * v[1] + tf[2][2] * v[2] + tf[2][3],
    ]
}

/// `slice_make_lines` for multiple Z heights (`TriangleMeshSlicer.cpp:459-482`).
pub(crate) fn slice_make_lines_multi(
    its: &IndexedTriangleSet,
    trafo: Option<&[[f64; 4]; 3]>,
    face_edge_ids: &[Vec3i],
    zs: &[f32],
) -> Vec<Vec<IntersectionLine>> {
    let mut lines = vec![Vec::new(); zs.len()];
    let transformed: Vec<Vec3f> = if zs.len() > 1 {
        if let Some(m) = trafo {
            let tf = make_trafo_for_slicing(m);
            its.vertices
                .iter()
                .map(|&v| apply_trafo_f32(&tf, v))
                .collect()
        } else {
            its.vertices.iter().map(|&v| scale_xy_identity(v)).collect()
        }
    } else {
        Vec::new()
    };

    let tf_single = trafo.map(make_trafo_for_slicing);
    for (face_idx, &indices) in its.indices.iter().enumerate() {
        let vertices: [Vec3f; 3] = if zs.len() > 1 {
            [
                transformed[indices[0] as usize],
                transformed[indices[1] as usize],
                transformed[indices[2] as usize],
            ]
        } else if let Some(ref tf) = tf_single {
            [
                apply_trafo_f32(tf, its.vertices[indices[0] as usize]),
                apply_trafo_f32(tf, its.vertices[indices[1] as usize]),
                apply_trafo_f32(tf, its.vertices[indices[2] as usize]),
            ]
        } else {
            [
                scale_xy_identity(its.vertices[indices[0] as usize]),
                scale_xy_identity(its.vertices[indices[1] as usize]),
                scale_xy_identity(its.vertices[indices[2] as usize]),
            ]
        };

        let min_z = vertices[0][2].min(vertices[1][2]).min(vertices[2][2]);
        let max_z = vertices[0][2].max(vertices[1][2]).max(vertices[2][2]);
        if min_z == max_z {
            continue;
        }
        let min_layer = zs.partition_point(|&z| z < min_z);
        let max_layer = min_layer + zs[min_layer..].partition_point(|&z| z <= max_z);
        let idx_vertex_lowest = if vertices[1][2] == min_z {
            1
        } else if vertices[2][2] == min_z {
            2
        } else {
            0
        };
        for (slice_id, &slice_z) in zs[min_layer..max_layer].iter().enumerate() {
            let (stype, il) = slice_facet(
                slice_z,
                &vertices,
                indices,
                face_edge_ids[face_idx],
                idx_vertex_lowest,
                false,
            );
            if stype == FacetSliceType::Slicing {
                lines[min_layer + slice_id].push(il);
            }
        }
    }
    lines
}

/// `slice_make_lines` for a single Z plane (`TriangleMeshSlicer.cpp:485-514`).
pub(crate) fn slice_make_lines_single(
    its: &IndexedTriangleSet,
    trafo: Option<&[[f64; 4]; 3]>,
    face_edge_ids: &[Vec3i],
    plane_z: f32,
    face_mask: &[bool],
) -> Vec<IntersectionLine> {
    let mut lines = Vec::new();
    let tf = trafo.map(make_trafo_for_slicing);
    for (face_idx, &indices) in its.indices.iter().enumerate() {
        if !face_mask[face_idx] {
            continue;
        }
        let vertices = if let Some(ref tf_m) = tf {
            [
                apply_trafo_f32(tf_m, its.vertices[indices[0] as usize]),
                apply_trafo_f32(tf_m, its.vertices[indices[1] as usize]),
                apply_trafo_f32(tf_m, its.vertices[indices[2] as usize]),
            ]
        } else {
            [
                scale_xy_identity(its.vertices[indices[0] as usize]),
                scale_xy_identity(its.vertices[indices[1] as usize]),
                scale_xy_identity(its.vertices[indices[2] as usize]),
            ]
        };
        let min_z = vertices[0][2].min(vertices[1][2]).min(vertices[2][2]);
        let max_z = vertices[0][2].max(vertices[1][2]).max(vertices[2][2]);
        if min_z == max_z {
            continue;
        }
        let idx_vertex_lowest = if vertices[1][2] == min_z {
            1
        } else if vertices[2][2] == min_z {
            2
        } else {
            0
        };
        let (stype, il) = slice_facet(
            plane_z,
            &vertices,
            indices,
            face_edge_ids[face_idx],
            idx_vertex_lowest,
            false,
        );
        if stype == FacetSliceType::Slicing {
            lines.push(il);
        }
    }
    lines
}
