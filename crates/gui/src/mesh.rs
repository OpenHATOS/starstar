use std::{
    fs::File,
    io::{BufReader, Read},
    path::Path,
};

use glam::DVec3;
use thiserror::Error;
use truck_meshalgo::tessellation::{MeshedShape, RobustMeshableShape};
use truck_stepio::r#in::{
    Table,
    ruststep::{ast::EntityInstance, parser},
};

#[derive(Clone, Copy)]
pub(crate) enum Format {
    Stl,
    Step,
}

impl Format {
    pub(crate) fn from_path(path: &Path) -> Result<Self, ModelError> {
        let extension = path.extension().and_then(|ext| ext.to_str());
        match extension.map(str::to_ascii_lowercase).as_deref() {
            Some("stl") => Ok(Self::Stl),
            Some("step" | "stp") => Ok(Self::Step),
            _ => Err(ModelError::Geometry("Choose an .stl, .step, or .stp file.")),
        }
    }
}

#[derive(Debug, Error)]
pub(crate) enum ModelError {
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Geometry(&'static str),
    #[error("Invalid STEP data: {0}")]
    Step(String),
}

#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
pub(crate) struct Vertex {
    pub(crate) position: [f32; 3],
    pub(crate) normal: [f32; 3],
}

type Triangle = [DVec3; 3];

pub(crate) fn load(file: File, format: Format) -> Result<Vec<Vertex>, ModelError> {
    let mut reader = BufReader::new(file);
    let triangles = match format {
        Format::Stl => stl_io::create_stl_reader(&mut reader)?
            .map(|triangle| triangle.map(|t| t.vertices.map(|p| DVec3::from(p.0.map(f64::from)))))
            .collect::<Result<_, _>>()?,
        Format::Step => {
            let mut source = String::new();
            reader.read_to_string(&mut source)?;
            step_triangles(&source)?
        }
    };
    normalize(triangles)
}

fn step_triangles(source: &str) -> Result<Vec<Triangle>, ModelError> {
    let exchange = parser::parse(source).map_err(|err| ModelError::Step(err.to_string()))?;
    let mut table = Table::default();
    for entity in exchange.data.iter().flat_map(|section| &section.entities) {
        if let EntityInstance::Simple { record, .. } = entity
            && matches!(
                record.name.as_str(),
                "NEXT_ASSEMBLY_USAGE_OCCURRENCE" | "MAPPED_ITEM"
            )
        {
            return Err(ModelError::Geometry(
                "STEP assemblies and mapped geometry are unsupported. Export a single part as STEP or STL.",
            ));
        }
        table
            .push_instance(entity)
            .map_err(|err| ModelError::Step(err.to_string()))?;
    }

    let mut triangles = Vec::new();
    for shell in table.shell.values() {
        let shape = table
            .to_compressed_shell(shell)
            .map_err(|err| ModelError::Step(err.to_string()))?;
        if shape.faces.len() != shell.cfs_faces.len() {
            return Err(ModelError::Geometry(
                "Some STEP surfaces could not be read.",
            ));
        }
        let (min, max) = bounds(shape.vertices.iter().map(|p| DVec3::new(p.x, p.y, p.z)))?;
        // Scale the chord tolerance to the shell, above Truck's minimum tolerance.
        let tolerance = ((max - min).length() * 0.0005).max(1e-5);
        if !tolerance.is_finite() {
            return Err(ModelError::Geometry("STEP model bounds are too large."));
        }
        let meshed = shape.robust_triangulation(tolerance);
        if meshed.faces.iter().any(|face| face.surface.is_none()) {
            return Err(ModelError::Geometry(
                "Some STEP surfaces could not be tessellated.",
            ));
        }
        let mesh = meshed.to_polygon();
        triangles.extend(mesh.faces().triangle_iter().map(|triangle| {
            triangle.map(|index| {
                let p = mesh.positions()[index.pos];
                DVec3::new(p.x, p.y, p.z)
            })
        }));
    }
    Ok(triangles)
}

fn bounds(points: impl IntoIterator<Item = DVec3>) -> Result<(DVec3, DVec3), ModelError> {
    let mut min = DVec3::splat(f64::INFINITY);
    let mut max = DVec3::splat(f64::NEG_INFINITY);
    for point in points {
        if !point.is_finite() {
            return Err(ModelError::Geometry(
                "The model contains non-finite coordinates.",
            ));
        }
        min = min.min(point);
        max = max.max(point);
    }
    if !min.is_finite() {
        return Err(ModelError::Geometry(
            "The model has no supported surface geometry.",
        ));
    }
    Ok((min, max))
}

fn normalize(triangles: Vec<Triangle>) -> Result<Vec<Vertex>, ModelError> {
    let (min, max) = bounds(triangles.iter().flatten().copied())?;
    let center = min.midpoint(max);
    let half_extent = max - center;
    let scale = half_extent.max_element();
    if scale <= 0.0 || !scale.is_finite() {
        return Err(ModelError::Geometry("The model has invalid bounds."));
    }
    let radius = (half_extent / scale).length();
    let mut vertices = Vec::with_capacity(triangles.len() * 3);
    for triangle in triangles {
        let positions = triangle.map(|p| (((p - center) / scale) / radius).as_vec3());
        let [a, b, c] = positions;
        let Some(normal) = (b - a).cross(c - a).try_normalize() else {
            continue;
        };
        vertices.extend(positions.map(|position| Vertex {
            position: position.to_array(),
            normal: normal.to_array(),
        }));
    }
    if vertices.is_empty() {
        return Err(ModelError::Geometry(
            "The model has no triangles with a surface area.",
        ));
    }
    Ok(vertices)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repository_cube_loads_in_both_formats() -> Result<(), ModelError> {
        for extension in ["stl", "step"] {
            let path = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join(format!("../../prints/cube-12mm/cube-12mm.{extension}"));
            let vertices = load(File::open(&path)?, Format::from_path(&path)?)?;
            assert!(vertices.len() >= 36);
            let (min, max) = bounds(
                vertices
                    .iter()
                    .map(|v| DVec3::from(v.position.map(f64::from))),
            )?;
            assert!(min.abs_diff_eq(-DVec3::splat(1.0 / 3.0_f64.sqrt()), 1e-5));
            assert!(max.abs_diff_eq(DVec3::splat(1.0 / 3.0_f64.sqrt()), 1e-5));
        }
        Ok(())
    }
}
