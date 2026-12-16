//! Triangle mesh types, STL/OBJ loading, `ADMesh` repair, and transforms.
//!
//! Translated from `PrusaSlicer` `version_2.9.7`:
//! - `bundled_deps/admesh/admesh/*` (`GPL-2.0-or-later`)
//! - `src/libslic3r/TriangleMesh.{hpp,cpp}` (`AGPL-3.0-only`)
//! - `src/libslic3r/Format/{STL.cpp,OBJ.cpp,objparser.cpp}` (`AGPL-3.0-only`)

mod admesh;
mod obj;
pub mod slicer;
pub mod threemf;

pub use threemf::{ThreeMfModel, ThreeMfObject, ThreeMfThumbnail, load_3mf_bytes};

use std::path::Path;

use thiserror::Error;

/// 3D single-precision vertex/vector (`stl_vertex` / `Vec3f`).
pub type Vec3f = [f32; 3];
/// Triangle vertex indices (`stl_triangle_vertex_indices` / `Vec3i`).
pub type Vec3i = [i32; 3];

/// Failure loading or repairing a mesh.
#[derive(Debug, Error)]
pub enum MeshError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("invalid STL: {0}")]
    InvalidStl(String),
    #[error("invalid OBJ: {0}")]
    InvalidObj(String),
    #[error("invalid 3MF: {0}")]
    InvalidFormat(String),
    #[error("mesh is empty")]
    EmptyMesh,
    #[error("unsupported mesh format: {0}")]
    UnsupportedFormat(String),
}

/// Indexed triangle mesh (`indexed_triangle_set` of `stl.h`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct IndexedTriangleSet {
    pub indices: Vec<Vec3i>,
    pub vertices: Vec<Vec3f>,
}

impl IndexedTriangleSet {
    /// Returns `true` when either `indices` or `vertices` is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.indices.is_empty() || self.vertices.is_empty()
    }

    /// Translates all vertices by `offset`.
    pub fn translate(&mut self, offset: Vec3f) {
        for v in &mut self.vertices {
            v[0] += offset[0];
            v[1] += offset[1];
            v[2] += offset[2];
        }
    }

    /// Scales all vertices component-wise by `factor`.
    pub fn scale(&mut self, factor: Vec3f) {
        for v in &mut self.vertices {
            v[0] *= factor[0];
            v[1] *= factor[1];
            v[2] *= factor[2];
        }
        if factor[0] * factor[1] * factor[2] < 0.0 {
            self.flip_triangles();
        }
    }

    /// Rotates around the X axis by `angle_deg` degrees (`its_rotate_x`).
    pub fn rotate_x(&mut self, angle_deg: f32) {
        let rad = (f64::from(angle_deg) / 180.0) * std::f64::consts::PI;
        let (s, c) = rad.sin_cos();
        for v in &mut self.vertices {
            let mut y = v[1];
            let mut z = v[2];
            admesh::rotate_point_2d(&mut y, &mut z, c, s);
            v[1] = y;
            v[2] = z;
        }
    }

    /// Rotates around the Y axis by `angle_deg` degrees (`its_rotate_y`).
    pub fn rotate_y(&mut self, angle_deg: f32) {
        let rad = (f64::from(angle_deg) / 180.0) * std::f64::consts::PI;
        let (s, c) = rad.sin_cos();
        for v in &mut self.vertices {
            let mut z = v[2];
            let mut x = v[0];
            admesh::rotate_point_2d(&mut z, &mut x, c, s);
            v[2] = z;
            v[0] = x;
        }
    }

    /// Rotates around the Z axis by `angle_deg` degrees (`its_rotate_z`).
    pub fn rotate_z(&mut self, angle_deg: f32) {
        let rad = (f64::from(angle_deg) / 180.0) * std::f64::consts::PI;
        let (s, c) = rad.sin_cos();
        for v in &mut self.vertices {
            let mut x = v[0];
            let mut y = v[1];
            admesh::rotate_point_2d(&mut x, &mut y, c, s);
            v[0] = x;
            v[1] = y;
        }
    }

    /// Applies a row-major 3×4 affine transform (`its_transform`).
    ///
    /// If `fix_left_handed` is true and the upper-3×3 determinant is negative,
    /// swaps the first two vertex indices of every triangle.
    #[allow(clippy::cast_possible_truncation)]
    pub fn transform_affine(&mut self, m: &[[f64; 4]; 3], fix_left_handed: bool) {
        for v in &mut self.vertices {
            let x = f64::from(v[0]);
            let y = f64::from(v[1]);
            let z = f64::from(v[2]);
            v[0] = (m[0][0] * x + m[0][1] * y + m[0][2] * z + m[0][3]) as f32;
            v[1] = (m[1][0] * x + m[1][1] * y + m[1][2] * z + m[1][3]) as f32;
            v[2] = (m[2][0] * x + m[2][1] * y + m[2][2] * z + m[2][3]) as f32;
        }
        if fix_left_handed {
            let det = m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1])
                - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
                + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0]);
            if det < 0.0 {
                self.flip_triangles();
            }
        }
    }

    /// Swaps `i[0]` and `i[1]` in every triangle, inverting orientation.
    pub fn flip_triangles(&mut self) {
        for idx in &mut self.indices {
            idx.swap(0, 1);
        }
    }
}

/// Counts of mesh defects repaired by `ADMesh` (`RepairedMeshErrors`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RepairedMeshErrors {
    pub edges_fixed: i32,
    pub degenerate_facets: i32,
    pub facets_removed: i32,
    pub facets_reversed: i32,
    pub backwards_edges: i32,
}

/// Summary metrics and repair counts (`TriangleMeshStats`).
#[derive(Debug, Clone, PartialEq)]
pub struct TriangleMeshStats {
    pub number_of_facets: u32,
    pub max: Vec3f,
    pub min: Vec3f,
    pub size: Vec3f,
    pub volume: f32,
    pub number_of_parts: i32,
    pub open_edges: i32,
    pub repaired_errors: RepairedMeshErrors,
}

impl Default for TriangleMeshStats {
    fn default() -> Self {
        Self {
            number_of_facets: 0,
            max: [0.0; 3],
            min: [0.0; 3],
            size: [0.0; 3],
            volume: -1.0,
            number_of_parts: 0,
            open_edges: 0,
            repaired_errors: RepairedMeshErrors::default(),
        }
    }
}

/// Repaired triangle mesh and its statistics (`TriangleMesh`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TriangleMesh {
    pub its: IndexedTriangleSet,
    pub stats: TriangleMeshStats,
}

impl TriangleMesh {
    /// Builds a [`TriangleMesh`] from an [`IndexedTriangleSet`], computing
    /// `TriangleMeshStats` the same way `fill_initial_stats` does.
    #[must_use]
    pub fn from_its(its: IndexedTriangleSet) -> Self {
        let mut mesh = Self {
            its,
            stats: TriangleMeshStats::default(),
        };
        mesh.recompute_stats();
        mesh
    }

    /// Returns `true` when the mesh has no triangles or vertices.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.its.is_empty()
    }

    /// Recomputes `TriangleMeshStats` from `self.its` while preserving
    /// `repaired_errors`.
    pub fn recompute_stats(&mut self) {
        let number_of_facets = u32::try_from(self.its.indices.len()).unwrap_or(u32::MAX);
        let volume = admesh::its_volume(&self.its);
        let (min, max) = admesh::its_bounding_box(&self.its);
        let size = [max[0] - min[0], max[1] - min[1], max[2] - min[2]];
        let neighbors = admesh::its_face_neighbors(&self.its);
        let number_of_parts = admesh::its_number_of_patches(&neighbors);
        let open_edges = admesh::its_num_open_edges(&neighbors);

        self.stats.number_of_facets = number_of_facets;
        self.stats.min = min;
        self.stats.max = max;
        self.stats.size = size;
        self.stats.volume = volume;
        self.stats.number_of_parts = number_of_parts;
        self.stats.open_edges = open_edges;
    }

    /// Translates the mesh by `offset` and updates bounding box stats.
    pub fn translate(&mut self, offset: Vec3f) {
        self.its.translate(offset);
        for c in 0..3 {
            self.stats.min[c] += offset[c];
            self.stats.max[c] += offset[c];
        }
    }

    /// Centers the mesh bounding box around `(0, 0, 0)`, matching `ModelObject::center_around_origin`.
    #[allow(clippy::cast_possible_truncation)]
    pub fn center_around_origin(&mut self) {
        let shift = [
            (-0.5 * (f64::from(self.stats.min[0]) + f64::from(self.stats.max[0]))) as f32,
            (-0.5 * (f64::from(self.stats.min[1]) + f64::from(self.stats.max[1]))) as f32,
            (-0.5 * (f64::from(self.stats.min[2]) + f64::from(self.stats.max[2]))) as f32,
        ];
        self.translate(shift);
    }

    /// Scales the mesh by `factor` and updates stats.
    pub fn scale(&mut self, factor: Vec3f) {
        self.its.scale(factor);
        self.recompute_stats();
    }

    /// Rotates around X by `angle_deg` degrees and updates stats.
    pub fn rotate_x(&mut self, angle_deg: f32) {
        self.its.rotate_x(angle_deg);
        self.recompute_stats();
    }

    /// Rotates around Y by `angle_deg` degrees and updates stats.
    pub fn rotate_y(&mut self, angle_deg: f32) {
        self.its.rotate_y(angle_deg);
        self.recompute_stats();
    }

    /// Rotates around Z by `angle_deg` degrees and updates stats.
    pub fn rotate_z(&mut self, angle_deg: f32) {
        self.its.rotate_z(angle_deg);
        self.recompute_stats();
    }

    /// Applies an affine transform and updates stats.
    pub fn transform_affine(&mut self, m: &[[f64; 4]; 3], fix_left_handed: bool) {
        self.its.transform_affine(m, fix_left_handed);
        self.recompute_stats();
    }

    /// Flips triangle winding and negates volume.
    pub fn flip_triangles(&mut self) {
        self.its.flip_triangles();
        self.stats.volume = -self.stats.volume;
    }
}

/// Loads and repairs a binary or ASCII STL file from `path`.
///
/// # Errors
///
/// Returns [`MeshError`] on I/O failure or invalid/empty STL data.
pub fn load_stl(path: &Path) -> Result<TriangleMesh, MeshError> {
    let bytes = std::fs::read(path)?;
    load_stl_bytes(&bytes)
}

/// Loads and repairs a binary or ASCII STL from raw `bytes`.
///
/// # Errors
///
/// Returns [`MeshError`] on invalid or empty STL data.
pub fn load_stl_bytes(bytes: &[u8]) -> Result<TriangleMesh, MeshError> {
    admesh::load_stl_bytes(bytes, true)
}

/// Loads a Wavefront OBJ file from `path`.
///
/// # Errors
///
/// Returns [`MeshError`] on I/O failure or invalid/empty OBJ data.
pub fn load_obj(path: &Path) -> Result<TriangleMesh, MeshError> {
    let text = std::fs::read_to_string(path)?;
    load_obj_str(&text)
}

/// Loads a Wavefront OBJ from UTF-8 text.
///
/// # Errors
///
/// Returns [`MeshError`] on invalid or empty OBJ data.
pub fn load_obj_str(text: &str) -> Result<TriangleMesh, MeshError> {
    obj::load_obj_str(text)
}

/// Loads an STL or OBJ model based on file extension (case-insensitive).
///
/// # Errors
///
/// Returns [`MeshError`] for unsupported extensions, I/O errors, or invalid
/// mesh data.
pub fn load_model(path: &Path) -> Result<TriangleMesh, MeshError> {
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .map(str::to_ascii_lowercase);
    match ext.as_deref() {
        Some("stl") => load_stl(path),
        Some("obj") => load_obj(path),
        _ => Err(MeshError::UnsupportedFormat(path.display().to_string())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ASCII_CUBE: &str = "\
solid cube
  facet normal 0 0 -1
    outer loop
      vertex 0 0 0
      vertex 10 10 0
      vertex 10 0 0
    endloop
  endfacet
  facet normal 0 0 -1
    outer loop
      vertex 0 0 0
      vertex 0 10 0
      vertex 10 10 0
    endloop
  endfacet
  facet normal 0 0 1
    outer loop
      vertex 0 0 10
      vertex 10 0 10
      vertex 10 10 10
    endloop
  endfacet
  facet normal 0 0 1
    outer loop
      vertex 0 0 10
      vertex 10 10 10
      vertex 0 10 10
    endloop
  endfacet
  facet normal 0 -1 0
    outer loop
      vertex 0 0 0
      vertex 10 0 0
      vertex 10 0 10
    endloop
  endfacet
  facet normal 0 -1 0
    outer loop
      vertex 0 0 0
      vertex 10 0 10
      vertex 0 0 10
    endloop
  endfacet
  facet normal 0 1 0
    outer loop
      vertex 0 10 0
      vertex 10 10 10
      vertex 10 10 0
    endloop
  endfacet
  facet normal 0 1 0
    outer loop
      vertex 0 10 0
      vertex 0 10 10
      vertex 10 10 10
    endloop
  endfacet
  facet normal -1 0 0
    outer loop
      vertex 0 0 0
      vertex 0 0 10
      vertex 0 10 10
    endloop
  endfacet
  facet normal -1 0 0
    outer loop
      vertex 0 0 0
      vertex 0 10 10
      vertex 0 10 0
    endloop
  endfacet
  facet normal 1 0 0
    outer loop
      vertex 10 0 0
      vertex 10 10 0
      vertex 10 10 10
    endloop
  endfacet
  facet normal 1 0 0
    outer loop
      vertex 10 0 0
      vertex 10 10 10
      vertex 10 0 10
    endloop
  endfacet
endsolid cube
";

    #[test]
    fn ascii_stl_loads_and_repairs() {
        let mesh = load_stl_bytes(ASCII_CUBE.as_bytes()).expect("load ascii cube");
        assert_eq!(mesh.stats.number_of_facets, 12);
        assert_eq!(mesh.its.vertices.len(), 8);
        assert_eq!(mesh.stats.open_edges, 0);
        assert_eq!(mesh.stats.number_of_parts, 1);
        assert!((mesh.stats.volume - 1000.0).abs() < 1e-3);
    }

    #[test]
    fn obj_quads_and_negative_indices_work() {
        let obj = "\
# unit cube with quads
v 0 0 0
v 1 0 0
v 1 1 0
v 0 1 0
v 0 0 1
v 1 0 1
v 1 1 1
v 0 1 1
f 1/1/1 4/4/4 3/3/3 2/2/2
f 5 6 7 8
f -8 -7 -3 -4
f 2 3 7 6
f 3 4 8 7
f 4 1 5 8
";
        let mesh = load_obj_str(obj).expect("load obj");
        assert_eq!(mesh.stats.number_of_facets, 12);
        assert_eq!(mesh.its.vertices.len(), 8);
        assert_eq!(mesh.stats.open_edges, 0);
        assert!((mesh.stats.volume - 1.0).abs() < 1e-4);
    }

    #[test]
    fn transforms_update_bounds_and_fix_negative_scale() {
        let mut mesh = load_stl_bytes(ASCII_CUBE.as_bytes()).expect("load cube");
        mesh.translate([5.0, -2.0, 0.0]);
        assert_eq!(mesh.stats.min, [5.0, -2.0, 0.0]);
        assert_eq!(mesh.stats.max, [15.0, 8.0, 10.0]);
        mesh.scale([-1.0, 1.0, 1.0]);
        assert!((mesh.stats.volume - 1000.0).abs() < 1e-3);
        mesh.rotate_z(90.0);
        assert!((mesh.stats.size[0] - 10.0).abs() < 1e-4);
        assert!((mesh.stats.size[1] - 10.0).abs() < 1e-4);
    }

    #[test]
    fn empty_inputs_return_error() {
        assert!(load_stl_bytes(b"").is_err());
        assert!(load_obj_str("# empty\n").is_err());
    }
}
