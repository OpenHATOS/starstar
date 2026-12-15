//! Wavefront OBJ loader.
//!
//! Translated from `src/libslic3r/Format/{OBJ.cpp,objparser.cpp}` of
//! `PrusaSlicer` `version_2.9.7`.
//! Copyright (C) Prusa Research 2017 - 2021 (`AGPL-3.0-only`).

use crate::{IndexedTriangleSet, MeshError, TriangleMesh, Vec3f, Vec3i};

fn parse_vertex_index(token: &str, num_vertices: usize) -> Result<i32, MeshError> {
    let coord_str = token.split('/').next().unwrap_or("");
    let raw: i64 = coord_str
        .parse()
        .map_err(|_| MeshError::InvalidObj(format!("invalid face vertex index {token:?}")))?;
    let idx = match raw.cmp(&0) {
        std::cmp::Ordering::Greater => raw - 1,
        std::cmp::Ordering::Less => {
            i64::try_from(num_vertices)
                .map_err(|_| MeshError::InvalidObj("vertex count overflow".to_owned()))?
                + raw
        }
        std::cmp::Ordering::Equal => {
            return Err(MeshError::InvalidObj(
                "0-based vertex index in OBJ".to_owned(),
            ));
        }
    };
    if idx < 0 || idx >= i64::try_from(num_vertices).unwrap_or(i64::MAX) {
        return Err(MeshError::InvalidObj(format!(
            "vertex index {raw} out of bounds (vertices={num_vertices})"
        )));
    }
    i32::try_from(idx).map_err(|_| MeshError::InvalidObj("vertex index overflow".to_owned()))
}

/// Loads a Wavefront OBJ from UTF-8 text.
///
/// Supports `v` (3 or 4 coords), `f` (triangles and quads triangulated as
/// `(0,1,2)` and `(0,2,3)`), negative relative indices, `v/vt/vn` syntax, and
/// `#` comments, matching `OBJ.cpp` + `objparser.cpp`.
///
/// # Errors
///
/// Returns [`MeshError`] if the OBJ is empty, contains faces with `< 3` or
/// `> 4` vertices, or has invalid coordinates/indices.
pub(crate) fn load_obj_str(text: &str) -> Result<TriangleMesh, MeshError> {
    let mut vertices: Vec<Vec3f> = Vec::new();
    let mut indices: Vec<Vec3i> = Vec::new();

    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut tokens = line.split_whitespace();
        let Some(tag) = tokens.next() else {
            continue;
        };
        match tag {
            "v" => {
                let x: f32 = tokens
                    .next()
                    .and_then(|s| s.parse().ok())
                    .filter(|v: &f32| v.is_finite())
                    .ok_or_else(|| MeshError::InvalidObj(format!("bad vertex x in {line:?}")))?;
                let y: f32 = tokens
                    .next()
                    .and_then(|s| s.parse().ok())
                    .filter(|v: &f32| v.is_finite())
                    .ok_or_else(|| MeshError::InvalidObj(format!("bad vertex y in {line:?}")))?;
                let z: f32 = tokens
                    .next()
                    .and_then(|s| s.parse().ok())
                    .filter(|v: &f32| v.is_finite())
                    .ok_or_else(|| MeshError::InvalidObj(format!("bad vertex z in {line:?}")))?;
                vertices.push([x, y, z]);
            }
            "f" => {
                let mut face_verts = [0_i32; 4];
                let mut count = 0usize;
                for tok in tokens {
                    if count == 4 {
                        return Err(MeshError::InvalidObj(
                            "OBJ faces with more than 4 vertices are not supported".to_owned(),
                        ));
                    }
                    face_verts[count] = parse_vertex_index(tok, vertices.len())?;
                    count += 1;
                }
                if count < 3 {
                    return Err(MeshError::InvalidObj(
                        "OBJ faces with fewer than 3 vertices are not supported".to_owned(),
                    ));
                }
                indices.push([face_verts[0], face_verts[1], face_verts[2]]);
                if count == 4 {
                    indices.push([face_verts[0], face_verts[2], face_verts[3]]);
                }
            }
            _ => {}
        }
    }

    let its = IndexedTriangleSet { indices, vertices };
    if its.is_empty() {
        return Err(MeshError::EmptyMesh);
    }
    let mut mesh = TriangleMesh::from_its(its);
    if mesh.stats.volume < 0.0 {
        mesh.flip_triangles();
    }
    Ok(mesh)
}
