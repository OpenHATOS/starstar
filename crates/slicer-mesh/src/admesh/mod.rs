//! `ADMesh` STL reader, mesh repair, and shared-vertex extraction.
//!
//! Translated from `bundled_deps/admesh/admesh/{stl.h,stlinit.cpp,shared.cpp}`
//! and `src/libslic3r/TriangleMesh.cpp` (`trianglemesh_repair_on_import`,
//! `TriangleMesh::ReadSTLFile`) of `PrusaSlicer` `version_2.9.7`.
//! Copyright (C) 1995, 1996 Anthony D. Martin; 2013, 2014 `ADMesh` contributors
//! (`GPL-2.0-or-later`).

#![allow(
    clippy::float_cmp,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss
)]

mod connect;
mod normals;
mod util;

use crate::{
    IndexedTriangleSet, MeshError, RepairedMeshErrors, TriangleMesh, TriangleMeshStats, Vec3f,
    Vec3i,
};

const HEADER_SIZE: usize = 84;
const SIZEOF_STL_FACET: usize = 50;
const STL_MIN_FILE_SIZE: usize = 284;

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct StlFacet {
    pub normal: Vec3f,
    pub vertex: [Vec3f; 3],
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct StlNeighbors {
    pub neighbor: [i32; 3],
    pub which_vertex_not: [i8; 3],
}

impl Default for StlNeighbors {
    fn default() -> Self {
        Self {
            neighbor: [-1; 3],
            which_vertex_not: [-1; 3],
        }
    }
}

impl StlNeighbors {
    #[inline]
    pub fn num_neighbors(&self) -> usize {
        usize::from(self.neighbor[0] != -1)
            + usize::from(self.neighbor[1] != -1)
            + usize::from(self.neighbor[2] != -1)
    }
}

#[derive(Debug, Clone, Default)]
pub(crate) struct StlStats {
    pub number_of_facets: u32,
    pub max: Vec3f,
    pub min: Vec3f,
    pub size: Vec3f,
    pub bounding_diameter: f32,
    pub shortest_edge: f32,
    pub volume: f32,
    pub connected_edges: i32,
    pub connected_facets_1_edge: i32,
    pub connected_facets_2_edge: i32,
    pub connected_facets_3_edge: i32,
    pub facets_w_1_bad_edge: i32,
    pub facets_w_2_bad_edge: i32,
    pub facets_w_3_bad_edge: i32,
    pub edges_fixed: i32,
    pub degenerate_facets: i32,
    pub facets_removed: i32,
    pub facets_reversed: i32,
    pub backwards_edges: i32,
    pub normals_fixed: i32,
    pub number_of_parts: i32,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct StlFile {
    pub facet_start: Vec<StlFacet>,
    pub neighbors_start: Vec<StlNeighbors>,
    pub stats: StlStats,
}

fn update_facet_stats(stl: &mut StlFile, facet: &StlFacet, first: &mut bool) {
    if *first {
        stl.stats.min = facet.vertex[0];
        stl.stats.max = facet.vertex[0];
        let dx = (facet.vertex[1][0] - facet.vertex[0][0]).abs();
        let dy = (facet.vertex[1][1] - facet.vertex[0][1]).abs();
        let dz = (facet.vertex[1][2] - facet.vertex[0][2]).abs();
        stl.stats.shortest_edge = dx.max(dy).max(dz);
        *first = false;
    }
    for v in &facet.vertex {
        for c in 0..3 {
            stl.stats.min[c] = stl.stats.min[c].min(v[c]);
            stl.stats.max[c] = stl.stats.max[c].max(v[c]);
        }
    }
}

fn read_f32_le(bytes: &[u8]) -> f32 {
    f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
}

fn read_vec3f_le(bytes: &[u8]) -> Vec3f {
    [
        read_f32_le(&bytes[0..4]),
        read_f32_le(&bytes[4..8]),
        read_f32_le(&bytes[8..12]),
    ]
}

fn parse_binary_stl(bytes: &[u8]) -> Result<StlFile, MeshError> {
    if bytes.len() < STL_MIN_FILE_SIZE
        || !(bytes.len() - HEADER_SIZE).is_multiple_of(SIZEOF_STL_FACET)
    {
        return Err(MeshError::InvalidStl(
            "binary STL has unexpected byte length".to_owned(),
        ));
    }
    let num_facets = (bytes.len() - HEADER_SIZE) / SIZEOF_STL_FACET;
    let mut stl = StlFile {
        facet_start: Vec::with_capacity(num_facets),
        neighbors_start: vec![StlNeighbors::default(); num_facets],
        stats: StlStats {
            number_of_facets: u32::try_from(num_facets)
                .map_err(|_| MeshError::InvalidStl("too many STL facets".to_owned()))?,
            volume: -1.0,
            ..StlStats::default()
        },
    };
    let mut first = true;
    for i in 0..num_facets {
        let base = HEADER_SIZE + i * SIZEOF_STL_FACET;
        let chunk = &bytes[base..base + SIZEOF_STL_FACET];
        let facet = StlFacet {
            normal: read_vec3f_le(&chunk[0..12]),
            vertex: [
                read_vec3f_le(&chunk[12..24]),
                read_vec3f_le(&chunk[24..36]),
                read_vec3f_le(&chunk[36..48]),
            ],
        };
        for v in &facet.vertex {
            if !v.iter().all(|c| c.is_finite()) {
                return Err(MeshError::InvalidStl(format!(
                    "facet {i} contains non-finite coordinate"
                )));
            }
        }
        update_facet_stats(&mut stl, &facet, &mut first);
        stl.facet_start.push(facet);
    }
    stl.stats.size = util::vec3f_sub(stl.stats.max, stl.stats.min);
    stl.stats.bounding_diameter = util::vec3f_norm(stl.stats.size);
    Ok(stl)
}

fn parse_ascii_stl(text: &str) -> Result<StlFile, MeshError> {
    let mut facets = Vec::new();
    let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    while let Some(line) = lines.next() {
        if line.starts_with("solid") || line.starts_with("endsolid") {
            continue;
        }
        let rest = line
            .strip_prefix("facet")
            .map(str::trim_start)
            .and_then(|s| s.strip_prefix("normal"))
            .ok_or_else(|| {
                MeshError::InvalidStl(format!("expected 'facet normal', got {line:?}"))
            })?;
        let mut n_parts = rest.split_whitespace();
        let nx = n_parts.next().and_then(|s| s.parse::<f32>().ok());
        let ny = n_parts.next().and_then(|s| s.parse::<f32>().ok());
        let nz = n_parts.next().and_then(|s| s.parse::<f32>().ok());
        let normal = match (nx, ny, nz) {
            (Some(x), Some(y), Some(z)) if x.is_finite() && y.is_finite() && z.is_finite() => {
                [x, y, z]
            }
            _ => [0.0; 3],
        };

        let outer = lines.next().ok_or_else(|| {
            MeshError::InvalidStl("unexpected EOF before 'outer loop'".to_owned())
        })?;
        let mut outer_parts = outer.split_whitespace();
        if outer_parts.next() != Some("outer") || outer_parts.next() != Some("loop") {
            return Err(MeshError::InvalidStl(format!(
                "expected 'outer loop', got {outer:?}"
            )));
        }

        let mut vertex = [[0.0_f32; 3]; 3];
        for slot in &mut vertex {
            let vline = lines.next().ok_or_else(|| {
                MeshError::InvalidStl("unexpected EOF before 'vertex'".to_owned())
            })?;
            let vrest = vline.strip_prefix("vertex").ok_or_else(|| {
                MeshError::InvalidStl(format!("expected 'vertex', got {vline:?}"))
            })?;
            let mut coords = vrest.split_whitespace();
            let x = coords
                .next()
                .and_then(|s| s.parse::<f32>().ok())
                .filter(|v| v.is_finite())
                .ok_or_else(|| MeshError::InvalidStl(format!("bad vertex x in {vline:?}")))?;
            let y = coords
                .next()
                .and_then(|s| s.parse::<f32>().ok())
                .filter(|v| v.is_finite())
                .ok_or_else(|| MeshError::InvalidStl(format!("bad vertex y in {vline:?}")))?;
            let z = coords
                .next()
                .and_then(|s| s.parse::<f32>().ok())
                .filter(|v| v.is_finite())
                .ok_or_else(|| MeshError::InvalidStl(format!("bad vertex z in {vline:?}")))?;
            *slot = [x, y, z];
        }

        let endloop = lines
            .next()
            .ok_or_else(|| MeshError::InvalidStl("unexpected EOF before 'endloop'".to_owned()))?;
        if !endloop.starts_with("endloop") {
            return Err(MeshError::InvalidStl(format!(
                "expected 'endloop', got {endloop:?}"
            )));
        }
        let endfacet = lines
            .next()
            .ok_or_else(|| MeshError::InvalidStl("unexpected EOF before 'endfacet'".to_owned()))?;
        if !endfacet.starts_with("endfacet") {
            return Err(MeshError::InvalidStl(format!(
                "expected 'endfacet', got {endfacet:?}"
            )));
        }

        facets.push(StlFacet { normal, vertex });
    }

    let num_facets = facets.len();
    let mut stl = StlFile {
        facet_start: facets,
        neighbors_start: vec![StlNeighbors::default(); num_facets],
        stats: StlStats {
            number_of_facets: u32::try_from(num_facets)
                .map_err(|_| MeshError::InvalidStl("too many STL facets".to_owned()))?,
            volume: -1.0,
            ..StlStats::default()
        },
    };
    let mut first = true;
    for i in 0..num_facets {
        let facet = stl.facet_start[i];
        update_facet_stats(&mut stl, &facet, &mut first);
    }
    stl.stats.size = util::vec3f_sub(stl.stats.max, stl.stats.min);
    stl.stats.bounding_diameter = util::vec3f_norm(stl.stats.size);
    Ok(stl)
}

/// `trianglemesh_repair_on_import` (`TriangleMesh.cpp:98-198`).
#[allow(clippy::cast_possible_wrap)]
fn trianglemesh_repair_on_import(stl: &mut StlFile) {
    if stl.stats.number_of_facets == 0 {
        return;
    }

    connect::stl_check_facets_exact(stl);
    stl.stats.facets_w_1_bad_edge =
        stl.stats.connected_facets_2_edge - stl.stats.connected_facets_3_edge;
    stl.stats.facets_w_2_bad_edge =
        stl.stats.connected_facets_1_edge - stl.stats.connected_facets_2_edge;
    stl.stats.facets_w_3_bad_edge =
        stl.stats.number_of_facets as i32 - stl.stats.connected_facets_1_edge;

    let mut tolerance = stl.stats.shortest_edge;
    let increment = stl.stats.bounding_diameter / 10_000.0_f32;
    for _ in 0..2 {
        if stl.stats.connected_facets_3_edge < stl.stats.number_of_facets as i32 {
            connect::stl_check_facets_nearby(stl, tolerance);
            tolerance += increment;
        } else {
            break;
        }
    }

    if stl.stats.connected_facets_3_edge < stl.stats.number_of_facets as i32 {
        connect::stl_remove_unconnected_facets(stl);
    }

    normals::stl_fix_normal_directions(stl);
    normals::stl_fix_normal_values(stl);
    util::stl_calculate_volume(stl);
    util::stl_verify_neighbors(stl);

    if stl.stats.number_of_facets > 0 && stl.stats.degenerate_facets > 0 {
        connect::stl_check_facets_exact(stl);
    }
}

/// `stl_generate_shared_vertices` (`shared.cpp:35-128`).
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss
)]
fn stl_generate_shared_vertices(stl: &StlFile) -> IndexedTriangleSet {
    let n_facets = stl.stats.number_of_facets as usize;
    let mut indices = vec![[-1_i32; 3]; n_facets];
    let mut vertices = Vec::with_capacity(n_facets / 2);

    let mut fan_traversal_stamp = 0_u32;
    let mut fan_traversal_facet_visited = vec![0_u32; n_facets];

    for facet_idx in 0..n_facets {
        for j in 0..3 {
            if indices[facet_idx][j] != -1 {
                continue;
            }
            vertices.push(stl.facet_start[facet_idx].vertex[j]);
            let shared_idx = (vertices.len() - 1) as i32;

            let mut facet_in_fan_idx = facet_idx;
            let mut edge_direction = false;
            let mut traversal_reversed = false;
            let mut vnot = (j + 2) % 3;
            fan_traversal_stamp += 1;

            loop {
                let (pivot_vertex, next_edge) = if vnot > 2 {
                    let (pv, ne) = if edge_direction {
                        ((vnot + 1) % 3, vnot % 3)
                    } else {
                        let pv = (vnot + 2) % 3;
                        (pv, pv)
                    };
                    edge_direction = !edge_direction;
                    (pv, ne)
                } else if edge_direction {
                    let pv = (vnot + 2) % 3;
                    (pv, pv)
                } else {
                    ((vnot + 1) % 3, vnot)
                };

                indices[facet_in_fan_idx][pivot_vertex] = shared_idx;
                fan_traversal_facet_visited[facet_in_fan_idx] = fan_traversal_stamp;

                let next_facet = stl.neighbors_start[facet_in_fan_idx].neighbor[next_edge];
                if next_facet == -1 {
                    if traversal_reversed {
                        break;
                    }
                    edge_direction = true;
                    vnot = (j + 1) % 3;
                    traversal_reversed = true;
                    facet_in_fan_idx = facet_idx;
                } else if next_facet < 0
                    || next_facet as usize >= n_facets
                    || next_facet as usize == facet_idx
                {
                    break;
                } else {
                    let nf = next_facet as usize;
                    if fan_traversal_facet_visited[nf] == fan_traversal_stamp {
                        break;
                    }
                    vnot =
                        stl.neighbors_start[facet_in_fan_idx].which_vertex_not[next_edge] as usize;
                    facet_in_fan_idx = nf;
                }
            }
        }
    }

    IndexedTriangleSet { indices, vertices }
}

/// Loads and repairs a binary or ASCII STL from raw bytes.
///
/// # Errors
///
/// Returns [`MeshError`] when the input is empty, truncated, non-finite, or
/// syntactically invalid.
#[allow(clippy::cast_possible_wrap)]
pub(crate) fn load_stl_bytes(bytes: &[u8], repair: bool) -> Result<TriangleMesh, MeshError> {
    if bytes.is_empty() {
        return Err(MeshError::InvalidStl("empty STL input".to_owned()));
    }
    let is_binary = if bytes.len() >= HEADER_SIZE + 128 {
        bytes[HEADER_SIZE..HEADER_SIZE + 128]
            .iter()
            .any(|&b| b > 127)
    } else {
        let starts_solid = bytes
            .iter()
            .position(|b| !b.is_ascii_whitespace())
            .is_some_and(|pos| bytes[pos..].starts_with(b"solid"));
        !starts_solid
    };

    let mut stl = if is_binary {
        parse_binary_stl(bytes)?
    } else {
        let text = std::str::from_utf8(bytes)
            .map_err(|e| MeshError::InvalidStl(format!("ASCII STL is not UTF-8: {e}")))?;
        parse_ascii_stl(text)?
    };

    if stl.stats.number_of_facets == 0 {
        return Err(MeshError::EmptyMesh);
    }

    if repair {
        trianglemesh_repair_on_import(&mut stl);
    }

    let facets_w_1_bad_edge = stl.stats.connected_facets_2_edge - stl.stats.connected_facets_3_edge;
    let facets_w_2_bad_edge = stl.stats.connected_facets_1_edge - stl.stats.connected_facets_2_edge;
    let facets_w_3_bad_edge = stl.stats.number_of_facets as i32 - stl.stats.connected_facets_1_edge;
    let open_edges = stl.stats.backwards_edges
        + facets_w_1_bad_edge
        + facets_w_2_bad_edge * 2
        + facets_w_3_bad_edge * 3;

    let stats = TriangleMeshStats {
        number_of_facets: stl.stats.number_of_facets,
        min: stl.stats.min,
        max: stl.stats.max,
        size: stl.stats.size,
        volume: stl.stats.volume,
        number_of_parts: stl.stats.number_of_parts,
        open_edges,
        repaired_errors: RepairedMeshErrors {
            edges_fixed: stl.stats.edges_fixed,
            degenerate_facets: stl.stats.degenerate_facets,
            facets_removed: stl.stats.facets_removed,
            facets_reversed: stl.stats.facets_reversed,
            backwards_edges: stl.stats.backwards_edges,
        },
    };
    let its = stl_generate_shared_vertices(&stl);
    Ok(TriangleMesh { its, stats })
}

pub(crate) fn its_volume(its: &IndexedTriangleSet) -> f32 {
    if its.is_empty() {
        return 0.0;
    }
    let p0 = its.vertices[0];
    let mut volume = 0.0_f32;
    for face in &its.indices {
        let v0 = its.vertices[face[0] as usize];
        let v1 = its.vertices[face[1] as usize];
        let v2 = its.vertices[face[2] as usize];
        let edge1 = util::vec3f_sub(v1, v0);
        let edge2 = util::vec3f_sub(v2, v0);
        let cross = util::vec3f_cross(edge1, edge2);
        let mut normal = cross;
        util::stl_normalize_vector(&mut normal);
        let area = 0.5_f32 * util::vec3f_norm(cross);
        let height = util::vec3f_dot(normal, util::vec3f_sub(v0, p0));
        volume += (area * height) / 3.0_f32;
    }
    volume
}

pub(crate) fn its_bounding_box(its: &IndexedTriangleSet) -> (Vec3f, Vec3f) {
    if its.vertices.is_empty() {
        return ([0.0; 3], [0.0; 3]);
    }
    let mut min = its.vertices[0];
    let mut max = its.vertices[0];
    for v in &its.vertices[1..] {
        for c in 0..3 {
            min[c] = min[c].min(v[c]);
            max[c] = max[c].max(v[c]);
        }
    }
    (min, max)
}

#[allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]
pub(crate) fn its_face_neighbors(its: &IndexedTriangleSet) -> Vec<Vec3i> {
    let n = its.indices.len();
    let mut neighbors = vec![[-1_i32; 3]; n];
    // Map undirected vertex-index edge `(min, max)` -> `(face_idx, edge_idx)`
    let mut map: std::collections::HashMap<(i32, i32), (usize, usize)> =
        std::collections::HashMap::with_capacity(n * 3 / 2);
    for (fi, face) in its.indices.iter().enumerate() {
        for ej in 0..3 {
            let v0 = face[ej];
            let v1 = face[(ej + 1) % 3];
            let key = if v0 < v1 { (v0, v1) } else { (v1, v0) };
            if let Some((other_f, other_e)) = map.remove(&key) {
                neighbors[fi][ej] = other_f as i32;
                neighbors[other_f][other_e] = fi as i32;
            } else {
                map.insert(key, (fi, ej));
            }
        }
    }
    neighbors
}

#[allow(clippy::cast_possible_wrap, clippy::cast_sign_loss)]
pub(crate) fn its_number_of_patches(neighbors: &[Vec3i]) -> i32 {
    let n = neighbors.len();
    let mut visited = vec![false; n];
    let mut stack = Vec::new();
    let mut parts = 0_i32;
    for start in 0..n {
        if visited[start] {
            continue;
        }
        parts += 1;
        visited[start] = true;
        stack.push(start);
        while let Some(f) = stack.pop() {
            for &nb in &neighbors[f] {
                if nb >= 0 {
                    let nb_idx = nb as usize;
                    if !visited[nb_idx] {
                        visited[nb_idx] = true;
                        stack.push(nb_idx);
                    }
                }
            }
        }
    }
    parts
}

#[allow(clippy::cast_possible_wrap)]
pub(crate) fn its_num_open_edges(neighbors: &[Vec3i]) -> i32 {
    neighbors
        .iter()
        .flat_map(|n| n.iter())
        .filter(|&&v| v < 0)
        .count() as i32
}

pub(crate) fn rotate_point_2d(x: &mut f32, y: &mut f32, c: f64, s: f64) {
    let xold = f64::from(*x);
    let yold = f64::from(*y);
    #[allow(clippy::cast_possible_truncation)]
    {
        *x = (c * xold - s * yold) as f32;
        *y = (s * xold + c * yold) as f32;
    }
}
