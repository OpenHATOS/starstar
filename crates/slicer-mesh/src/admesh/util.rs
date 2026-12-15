//! `ADMesh` normal, volume, and neighbor verification utilities.
//!
//! Translated from `bundled_deps/admesh/admesh/{stl.h,util.cpp}` of
//! `PrusaSlicer` `version_2.9.7`.
//! Copyright (C) 1995, 1996 Anthony D. Martin; 2013, 2014 `ADMesh` contributors
//! (`GPL-2.0-or-later`).

use super::normals::stl_reverse_all_facets;
use super::{StlFacet, StlFile, Vec3f};

#[inline]
pub(crate) fn vec3f_sub(a: Vec3f, b: Vec3f) -> Vec3f {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

#[inline]
pub(crate) fn vec3f_dot(a: Vec3f, b: Vec3f) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

#[inline]
pub(crate) fn vec3f_cross(a: Vec3f, b: Vec3f) -> Vec3f {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

#[inline]
pub(crate) fn vec3f_norm(v: Vec3f) -> f32 {
    (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
}

/// `stl_calculate_normal` (`stl.h:319-321`).
#[inline]
pub(crate) fn stl_calculate_normal(facet: &StlFacet) -> Vec3f {
    vec3f_cross(
        vec3f_sub(facet.vertex[1], facet.vertex[0]),
        vec3f_sub(facet.vertex[2], facet.vertex[0]),
    )
}

/// `stl_normalize_vector` (`stl.h:322-328`).
#[inline]
#[allow(clippy::cast_possible_truncation)]
pub(crate) fn stl_normalize_vector(normal: &mut Vec3f) {
    let nx = f64::from(normal[0]);
    let ny = f64::from(normal[1]);
    let nz = f64::from(normal[2]);
    let length = (nx * nx + ny * ny + nz * nz).sqrt();
    if length < 0.000_000_000_001 {
        *normal = [0.0; 3];
    } else {
        let inv = (1.0 / length) as f32;
        normal[0] *= inv;
        normal[1] *= inv;
        normal[2] *= inv;
    }
}

/// `get_area` (`util.cpp:248-274`).
#[allow(clippy::cast_possible_truncation)]
pub(crate) fn get_area(facet: &StlFacet) -> f32 {
    let mut cross = [[0.0_f64; 3]; 3];
    for i in 0..3 {
        let j = (i + 1) % 3;
        let a = facet.vertex[i];
        let b = facet.vertex[j];
        cross[i][0] = f64::from(a[1]) * f64::from(b[2]) - f64::from(a[2]) * f64::from(b[1]);
        cross[i][1] = f64::from(a[2]) * f64::from(b[0]) - f64::from(a[0]) * f64::from(b[2]);
        cross[i][2] = f64::from(a[0]) * f64::from(b[1]) - f64::from(a[1]) * f64::from(b[0]);
    }
    let sum = [
        (cross[0][0] + cross[1][0] + cross[2][0]) as f32,
        (cross[0][1] + cross[1][1] + cross[2][1]) as f32,
        (cross[0][2] + cross[1][2] + cross[2][2]) as f32,
    ];
    let mut n = stl_calculate_normal(facet);
    stl_normalize_vector(&mut n);
    0.5_f32 * vec3f_dot(n, sum)
}

/// `get_volume` (`util.cpp:276-288`).
pub(crate) fn get_volume(stl: &StlFile) -> f32 {
    if stl.facet_start.is_empty() {
        return 0.0;
    }
    let p0 = stl.facet_start[0].vertex[0];
    let mut volume = 0.0_f32;
    for facet in &stl.facet_start {
        let height = vec3f_dot(facet.normal, vec3f_sub(facet.vertex[0], p0));
        let area = get_area(facet);
        volume += (area * height) / 3.0_f32;
    }
    volume
}

/// `stl_calculate_volume` (`util.cpp:290-297`).
pub(crate) fn stl_calculate_volume(stl: &mut StlFile) {
    stl.stats.volume = get_volume(stl);
    if stl.stats.volume < 0.0 {
        stl_reverse_all_facets(stl);
        stl.stats.volume = -stl.stats.volume;
    }
}

/// `stl_verify_neighbors` (`util.cpp:32-67`).
#[allow(clippy::cast_sign_loss)]
pub(crate) fn stl_verify_neighbors(stl: &mut StlFile) {
    stl.stats.backwards_edges = 0;
    for i in 0..stl.facet_start.len() {
        for j in 0..3 {
            let neighbor = stl.neighbors_start[i].neighbor[j];
            if neighbor == -1 {
                continue;
            }
            let vnot = stl.neighbors_start[i].which_vertex_not[j];
            if vnot >= 3 {
                stl.stats.backwards_edges += 1;
            }
        }
    }
}
