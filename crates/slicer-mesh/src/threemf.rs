// Ported from PrusaSlicer version_2.9.7 (`src/libslic3r/Format/3mf.cpp`).
// Copyright (c) Prusa Research a.s.
// SPDX-License-Identifier: AGPL-3.0-only

//! 3MF input reader (geometry, transforms, per-object settings, and embedded thumbnails).

use std::collections::HashMap;
use std::io::Read;

use quick_xml::Reader;
use quick_xml::events::Event;
use zip::ZipArchive;

use crate::{IndexedTriangleSet, MeshError, TriangleMesh};

/// Embedded thumbnail extracted from a 3MF archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreeMfThumbnail {
    /// Archive path (e.g. `Metadata/thumbnail.png`).
    pub path: String,
    /// Raw PNG bytes.
    pub data: Vec<u8>,
}

/// An object instance parsed from a 3MF archive.
#[derive(Debug, Clone, PartialEq)]
pub struct ThreeMfObject {
    /// 3MF object ID.
    pub id: String,
    /// Triangle mesh in world coordinates (with build item transform applied).
    pub mesh: TriangleMesh,
    /// Per-object metadata/settings from `Metadata/Slic3r_PE_model.config`.
    pub config: HashMap<String, String>,
}

/// Parsed 3MF document.
#[derive(Debug, Clone, PartialEq)]
pub struct ThreeMfModel {
    /// Objects with transforms applied.
    pub objects: Vec<ThreeMfObject>,
    /// Embedded thumbnails.
    pub thumbnails: Vec<ThreeMfThumbnail>,
}

/// Loads a 3MF archive from raw bytes.
///
/// # Errors
/// Returns [`MeshError::InvalidFormat`] if the archive or XML is malformed.
pub fn load_3mf_bytes(bytes: &[u8]) -> Result<ThreeMfModel, MeshError> {
    let cursor = std::io::Cursor::new(bytes);
    let mut archive = ZipArchive::new(cursor)
        .map_err(|e| MeshError::InvalidFormat(format!("invalid 3MF zip: {e}")))?;

    let mut model_xml = String::new();
    let mut config_xml = String::new();
    let mut thumbnails = Vec::new();

    for i in 0..archive.len() {
        let mut file = archive
            .by_index(i)
            .map_err(|e| MeshError::InvalidFormat(format!("zip entry error: {e}")))?;
        let name = file.name().to_string();
        if name.eq_ignore_ascii_case("3D/3dmodel.model") {
            file.read_to_string(&mut model_xml)
                .map_err(|e| MeshError::InvalidFormat(format!("read 3dmodel.model: {e}")))?;
        } else if name.eq_ignore_ascii_case("Metadata/Slic3r_PE_model.config") {
            file.read_to_string(&mut config_xml).map_err(|e| {
                MeshError::InvalidFormat(format!("read Slic3r_PE_model.config: {e}"))
            })?;
        } else if name.starts_with("Metadata/") && name.to_ascii_lowercase().ends_with(".png") {
            let mut data = Vec::new();
            file.read_to_end(&mut data)
                .map_err(|e| MeshError::InvalidFormat(format!("read thumbnail {name}: {e}")))?;
            thumbnails.push(ThreeMfThumbnail { path: name, data });
        }
    }

    if model_xml.is_empty() {
        return Err(MeshError::InvalidFormat(
            "3MF archive missing 3D/3dmodel.model".to_string(),
        ));
    }

    let per_object_config = if config_xml.is_empty() {
        HashMap::new()
    } else {
        parse_slic3r_config(&config_xml)?
    };

    let (raw_objects, build_items) = parse_3dmodel(&model_xml)?;
    let mut objects = Vec::new();
    if build_items.is_empty() {
        for (id, mesh) in raw_objects {
            let config = per_object_config.get(&id).cloned().unwrap_or_default();
            objects.push(ThreeMfObject { id, mesh, config });
        }
    } else {
        for (obj_id, transform) in build_items {
            if let Some(base_mesh) = raw_objects.get(&obj_id) {
                let mut mesh = base_mesh.clone();
                if let Some(mat) = transform {
                    apply_3mf_transform(&mut mesh, &mat);
                }
                let config = per_object_config.get(&obj_id).cloned().unwrap_or_default();
                objects.push(ThreeMfObject {
                    id: obj_id,
                    mesh,
                    config,
                });
            }
        }
    }

    Ok(ThreeMfModel {
        objects,
        thumbnails,
    })
}

type Parsed3dModel = (
    HashMap<String, TriangleMesh>,
    Vec<(String, Option<[f64; 12]>)>,
);

fn parse_3dmodel(xml: &str) -> Result<Parsed3dModel, MeshError> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);

    let mut objects: HashMap<String, TriangleMesh> = HashMap::new();
    let mut build_items: Vec<(String, Option<[f64; 12]>)> = Vec::new();

    let mut cur_obj_id: Option<String> = None;
    let mut cur_verts: Vec<[f32; 3]> = Vec::new();
    let mut cur_tris: Vec<[i32; 3]> = Vec::new();
    let mut buf = Vec::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(ref e) | Event::Empty(ref e)) => {
                let local = e.local_name();
                let name = std::str::from_utf8(local.as_ref()).unwrap_or("");
                match name {
                    "object" => {
                        for attr in e.attributes().flatten() {
                            if attr.key.as_ref() == b"id" {
                                cur_obj_id =
                                    Some(String::from_utf8_lossy(&attr.value).into_owned());
                                cur_verts.clear();
                                cur_tris.clear();
                            }
                        }
                    }
                    "vertex" if cur_obj_id.is_some() => {
                        let (mut x, mut y, mut z) = (0.0_f32, 0.0_f32, 0.0_f32);
                        for attr in e.attributes().flatten() {
                            let val = std::str::from_utf8(&attr.value).unwrap_or("0");
                            match attr.key.as_ref() {
                                b"x" => x = val.parse().unwrap_or(0.0),
                                b"y" => y = val.parse().unwrap_or(0.0),
                                b"z" => z = val.parse().unwrap_or(0.0),
                                _ => {}
                            }
                        }
                        cur_verts.push([x, y, z]);
                    }
                    "triangle" if cur_obj_id.is_some() => {
                        let (mut v1, mut v2, mut v3) = (0_i32, 0_i32, 0_i32);
                        for attr in e.attributes().flatten() {
                            let val = std::str::from_utf8(&attr.value).unwrap_or("0");
                            match attr.key.as_ref() {
                                b"v1" => v1 = val.parse().unwrap_or(0),
                                b"v2" => v2 = val.parse().unwrap_or(0),
                                b"v3" => v3 = val.parse().unwrap_or(0),
                                _ => {}
                            }
                        }
                        cur_tris.push([v1, v2, v3]);
                    }
                    "item" => {
                        let mut obj_id = None;
                        let mut transform = None;
                        for attr in e.attributes().flatten() {
                            let val = std::str::from_utf8(&attr.value).unwrap_or("");
                            match attr.key.as_ref() {
                                b"objectid" => obj_id = Some(val.to_string()),
                                b"transform" => transform = parse_transform_matrix(val),
                                _ => {}
                            }
                        }
                        if let Some(id) = obj_id {
                            build_items.push((id, transform));
                        }
                    }
                    _ => {}
                }
            }
            Ok(Event::End(ref e)) => {
                if e.local_name().as_ref() == b"object"
                    && let Some(id) = cur_obj_id.take()
                {
                    let mesh = TriangleMesh::from_its(IndexedTriangleSet {
                        vertices: std::mem::take(&mut cur_verts),
                        indices: std::mem::take(&mut cur_tris),
                    });
                    objects.insert(id, mesh);
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => {
                return Err(MeshError::InvalidFormat(format!("3MF XML error: {e}")));
            }
            _ => {}
        }
        buf.clear();
    }

    Ok((objects, build_items))
}

fn parse_slic3r_config(xml: &str) -> Result<HashMap<String, HashMap<String, String>>, MeshError> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);

    let mut out: HashMap<String, HashMap<String, String>> = HashMap::new();
    let mut cur_id: Option<String> = None;
    let mut buf = Vec::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(ref e) | Event::Empty(ref e)) => {
                let local = e.local_name();
                let name = std::str::from_utf8(local.as_ref()).unwrap_or("");
                match name {
                    "object" => {
                        for attr in e.attributes().flatten() {
                            if attr.key.as_ref() == b"id" {
                                let id = String::from_utf8_lossy(&attr.value).into_owned();
                                out.entry(id.clone()).or_default();
                                cur_id = Some(id);
                            }
                        }
                    }
                    "metadata" => {
                        if let Some(id) = &cur_id {
                            let mut key = None;
                            let mut value = None;
                            for attr in e.attributes().flatten() {
                                let val = String::from_utf8_lossy(&attr.value).into_owned();
                                match attr.key.as_ref() {
                                    b"key" => key = Some(val),
                                    b"value" => value = Some(val),
                                    _ => {}
                                }
                            }
                            if let (Some(k), Some(v)) = (key, value)
                                && let Some(map) = out.get_mut(id)
                            {
                                map.insert(k, v);
                            }
                        }
                    }
                    _ => {}
                }
            }
            Ok(Event::End(ref e)) => {
                if e.local_name().as_ref() == b"object" {
                    cur_id = None;
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => {
                return Err(MeshError::InvalidFormat(format!(
                    "3MF config XML error: {e}"
                )));
            }
            _ => {}
        }
        buf.clear();
    }

    Ok(out)
}

fn parse_transform_matrix(s: &str) -> Option<[f64; 12]> {
    let vals: Vec<f64> = s
        .split_whitespace()
        .filter_map(|t| t.parse::<f64>().ok())
        .collect();
    vals.try_into().ok()
}

#[allow(clippy::cast_possible_truncation)]
fn apply_3mf_transform(mesh: &mut TriangleMesh, m: &[f64; 12]) {
    // 3MF row-vector 4x3 affine matrix:
    // [x' y' z'] = [x y z 1] * [[m0 m1 m2], [m3 m4 m5], [m6 m7 m8], [m9 m10 m11]]
    let mut transformed = Vec::with_capacity(mesh.its.vertices.len());
    for v in &mesh.its.vertices {
        let x = f64::from(v[0]);
        let y = f64::from(v[1]);
        let z = f64::from(v[2]);
        let nx = (x * m[0] + y * m[3] + z * m[6] + m[9]) as f32;
        let ny = (x * m[1] + y * m[4] + z * m[7] + m[10]) as f32;
        let nz = (x * m[2] + y * m[5] + z * m[8] + m[11]) as f32;
        transformed.push([nx, ny, nz]);
    }
    *mesh = TriangleMesh::from_its(IndexedTriangleSet {
        vertices: transformed,
        indices: mesh.its.indices.clone(),
    });
}
