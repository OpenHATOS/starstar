use std::{
    fs::File,
    io::{BufReader, Read},
    path::Path,
};

use glam::DVec3;
use oxideav_ifc::parse_step_with_limits;
use oxideav_step::{GeometryLimits, Occurrence, Part, ReadOptions, Transform, model_from_file};

use crate::step_repair::{collapse_slivers, skipped_face};
use thiserror::Error;

const DEFAULT_COLOR: [f32; 3] = [0.38, 0.74, 0.85];
const MAX_STEP_TRIANGLES: usize = 2_000_000;
const MAX_STEP_OCCURRENCES: usize = 100_000;
const MAX_ASSEMBLY_DEPTH: usize = 256;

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
    pub(crate) style: [f32; 2],
    pub(crate) normal: [f32; 3],
    pub(crate) color: [f32; 3],
}

struct Triangle {
    object: usize,
    positions: [DVec3; 3],
    color: [f32; 3],
}

pub(crate) struct Mesh {
    pub(crate) vertices: Vec<Vertex>,
    pub(crate) objects: Vec<(String, std::ops::Range<usize>)>,
    pub(crate) skipped_faces: Vec<String>,
}

pub(crate) fn load(file: File, format: Format) -> Result<Mesh, ModelError> {
    let mut reader = BufReader::new(file);
    let mut skipped_faces = Vec::new();
    let mut names = Vec::new();
    let triangles = match format {
        Format::Stl => {
            names.push("STL mesh".into());
            stl_io::create_stl_reader(&mut reader)?
                .map(|triangle| {
                    triangle.map(|t| Triangle {
                        object: 0,
                        positions: t.vertices.map(|p| DVec3::from(p.0.map(f64::from))),
                        color: DEFAULT_COLOR,
                    })
                })
                .collect::<Result<_, _>>()?
        }
        Format::Step => {
            let mut source = Vec::new();
            reader.read_to_end(&mut source)?;
            step_triangles(&source, &mut skipped_faces, &mut names)?
        }
    };
    let mut counts = vec![0; names.len()];
    let vertices = normalize(triangles, &mut counts)?;
    let mut start = 0;
    let objects = names
        .into_iter()
        .zip(counts)
        .filter(|(_, count)| *count > 0)
        .map(|(name, count)| {
            let range = start..start + count;
            start += count;
            (name, range)
        })
        .collect();
    Ok(Mesh {
        vertices,
        objects,
        skipped_faces,
    })
}

fn step_triangles(
    source: &[u8],
    warnings: &mut Vec<String>,
    names: &mut Vec<String>,
) -> Result<Vec<Triangle>, ModelError> {
    let options = ReadOptions {
        geometry_limits: GeometryLimits {
            max_triangles: MAX_STEP_TRIANGLES,
            ..GeometryLimits::default()
        },
        ..ReadOptions::default()
    };
    let mut step = parse_step_with_limits(source, &options.parse_limits)
        .map_err(|err| ModelError::Step(err.to_string()))?;
    let mut model =
        model_from_file(&step, &options).map_err(|err| ModelError::Step(err.to_string()))?;
    let faces: Vec<_> = model
        .warnings
        .iter()
        .filter_map(|warning| skipped_face(warning))
        .collect();
    if !faces.is_empty()
        && collapse_slivers(&mut step, &faces)
        && let Ok(repaired) = model_from_file(&step, &options)
        && repaired.warnings.len() < faces.len()
        && repaired
            .warnings
            .iter()
            .all(|warning| skipped_face(warning).is_some_and(|face| faces.contains(&face)))
    {
        model = repaired;
    }
    for warning in model.warnings {
        if skipped_face(&warning).is_none() {
            return Err(ModelError::Step(warning));
        }
        warnings.push(warning);
    }
    let mut assembly = AssemblyMesh {
        names,
        parts: &model.parts,
        triangles: Vec::new(),
        path: Vec::new(),
        occurrences: 0,
    };
    for root in &model.roots {
        assembly.place(root, Transform::IDENTITY)?;
    }
    Ok(assembly.triangles)
}

struct AssemblyMesh<'a> {
    names: &'a mut Vec<String>,
    parts: &'a [Part],
    triangles: Vec<Triangle>,
    path: Vec<usize>,
    occurrences: usize,
}

impl AssemblyMesh<'_> {
    fn place(&mut self, occurrence: &Occurrence, parent: Transform) -> Result<(), ModelError> {
        if self.path.contains(&occurrence.part) {
            return Err(ModelError::Geometry("The STEP assembly contains a cycle."));
        }
        if self.path.len() >= MAX_ASSEMBLY_DEPTH || self.occurrences >= MAX_STEP_OCCURRENCES {
            return Err(ModelError::Geometry(
                "The STEP assembly has too many nested or repeated parts.",
            ));
        }
        self.occurrences += 1;
        self.path.push(occurrence.part);
        let part = self.parts.get(occurrence.part).ok_or(ModelError::Geometry(
            "The STEP assembly references a missing part.",
        ))?;
        let placement = parent.compose(&occurrence.transform);
        for shape in &part.shapes {
            let object = self.names.len();
            let name = shape
                .name
                .as_ref()
                .or(part.name.as_ref())
                .or(occurrence.name.as_ref())
                .map_or("Shape", String::as_str);
            self.names
                .push(format!("{name} · #{} ({})", shape.item, self.occurrences));
            if shape.mesh.triangles.len() > MAX_STEP_TRIANGLES - self.triangles.len() {
                return Err(ModelError::Geometry(
                    "The STEP assembly has too many triangles to preview.",
                ));
            }
            for (i, &[a, b, c]) in shape.mesh.triangles.iter().enumerate() {
                let positions = [a, b, c].map(|index| shape.mesh.positions.get(index as usize));
                let [Some(a), Some(b), Some(c)] = positions else {
                    return Err(ModelError::Geometry(
                        "The STEP mesh references a missing vertex.",
                    ));
                };
                let color = shape
                    .triangle_colours
                    .get(i)
                    .copied()
                    .flatten()
                    .or(shape.colour)
                    .map_or(DEFAULT_COLOR, |[r, g, b, _]| [r, g, b]);
                self.triangles.push(Triangle {
                    object,
                    positions: [a, b, c].map(|&point| DVec3::from(placement.apply(point))),
                    color,
                });
            }
        }
        for child in &part.children {
            self.place(child, placement)?;
        }
        self.path.pop();
        Ok(())
    }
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

fn normalize(triangles: Vec<Triangle>, counts: &mut [usize]) -> Result<Vec<Vertex>, ModelError> {
    let (min, max) = bounds(triangles.iter().flat_map(|triangle| triangle.positions))?;
    let center = min.midpoint(max);
    let half_extent = max - center;
    let scale = half_extent.max_element();
    if scale <= 0.0 || !scale.is_finite() {
        return Err(ModelError::Geometry("The model has invalid bounds."));
    }
    let radius = (half_extent / scale).length();
    let mut vertices = Vec::with_capacity(triangles.len() * 3);
    for triangle in triangles {
        let positions = triangle
            .positions
            .map(|p| (((p - center) / scale) / radius).as_vec3());
        let [a, b, c] = positions;
        let Some(normal) = (b - a).cross(c - a).try_normalize() else {
            continue;
        };
        counts[triangle.object] += 3;
        vertices.extend(positions.map(|position| Vertex {
            style: [1., 0.],
            position: position.to_array(),
            normal: normal.to_array(),
            color: triangle.color,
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
    fn places_repeated_parts_inside_rotated_subassemblies() -> Result<(), ModelError> {
        // The root places the same subassembly twice. The second instance rotates its
        // child's two-unit offset by 90 degrees and translates it by ten units.
        let step = br"ISO-10303-21;
HEADER;
FILE_DESCRIPTION(('Nested assembly fixture'),'2;1');
FILE_NAME('assembly.step','',(''),(''),'','','');
FILE_SCHEMA(('AP242_MANAGED_MODEL_BASED_3D_ENGINEERING_MIM_LF'));
ENDSEC;
DATA;
#1=APPLICATION_CONTEXT('mechanical design');
#2=PRODUCT('root','root','',(#3));
#3=PRODUCT_CONTEXT('',#1,'mechanical');
#4=PRODUCT_DEFINITION_FORMATION('','',#2);
#5=PRODUCT_DEFINITION('design','',#4,#6);
#6=PRODUCT_DEFINITION_CONTEXT('',#1,'design');
#7=PRODUCT_DEFINITION_SHAPE('','',#5);
#8=SHAPE_DEFINITION_REPRESENTATION(#7,#10);
#10=SHAPE_REPRESENTATION('',(#20,#21),#31);
#11=CARTESIAN_POINT('',(0.,0.,0.));
#12=AXIS2_PLACEMENT_3D('',#11,$,$);
#13=CARTESIAN_POINT('',(10.,0.,0.));
#14=DIRECTION('',(0.,1.,0.));
#15=AXIS2_PLACEMENT_3D('',#13,$,#14);
#16=CARTESIAN_POINT('',(2.,0.,0.));
#17=AXIS2_PLACEMENT_3D('',#16,$,$);
#20=MAPPED_ITEM('first',#40,#12);
#21=MAPPED_ITEM('second',#40,#15);
#22=MAPPED_ITEM('child offset',#41,#17);
#31=(GEOMETRIC_REPRESENTATION_CONTEXT(3) REPRESENTATION_CONTEXT('',''));
#40=REPRESENTATION_MAP(#12,#42);
#41=REPRESENTATION_MAP(#12,#43);
#42=SHAPE_REPRESENTATION('',(#22),#31);
#43=TESSELLATED_SHAPE_REPRESENTATION('',(#45),#31);
#44=COORDINATES_LIST('',3,((0.,0.,0.),(2.,0.,0.),(0.,1.,0.)));
#45=TRIANGULATED_SURFACE_SET('',#44,3,(),(),((1,2,3)));
ENDSEC;
END-ISO-10303-21;";
        let triangles = step_triangles(step, &mut Vec::new(), &mut Vec::new())?;
        assert_eq!(triangles.len(), 2);
        assert_ne!(triangles[0].object, triangles[1].object);
        let points = triangles.iter().flat_map(|triangle| triangle.positions);
        for expected in [
            [2.0, 0.0, 0.0],
            [4.0, 0.0, 0.0],
            [2.0, 1.0, 0.0],
            [10.0, 2.0, 0.0],
            [10.0, 4.0, 0.0],
            [9.0, 2.0, 0.0],
        ] {
            assert!(
                points
                    .clone()
                    .any(|p| p.abs_diff_eq(DVec3::from(expected), 1e-9)),
                "missing placed point {expected:?}"
            );
        }
        Ok(())
    }

    #[test]
    fn a_skipped_face_does_not_hide_good_geometry() -> Result<(), ModelError> {
        let step = br"ISO-10303-21;
HEADER;
FILE_DESCRIPTION(('Partial STEP fixture'),'2;1');
FILE_NAME('partial.step','',(''),(''),'','','');
FILE_SCHEMA(('AP242_MANAGED_MODEL_BASED_3D_ENGINEERING_MIM_LF'));
ENDSEC;
DATA;
#1=SHAPE_REPRESENTATION('',(#2,#4),#10);
#2=TRIANGULATED_SURFACE_SET('',#3,3,(),(),((1,2,3)));
#3=COORDINATES_LIST('',3,((0.,0.,0.),(2.,0.,0.),(0.,1.,0.)));
#4=SHELL_BASED_SURFACE_MODEL('',(#5));
#5=OPEN_SHELL('',(#6));
#6=ADVANCED_FACE('',(#7),#99,.T.);
#7=FACE_OUTER_BOUND('',#8,.T.);
#8=POLY_LOOP('',(#11,#12,#13));
#10=(GEOMETRIC_REPRESENTATION_CONTEXT(3) REPRESENTATION_CONTEXT('',''));
#11=CARTESIAN_POINT('',(0.,0.,0.));
#12=CARTESIAN_POINT('',(1.,0.,0.));
#13=CARTESIAN_POINT('',(0.,1.,0.));
ENDSEC;
END-ISO-10303-21;";
        let mut warnings = Vec::new();
        let triangles = step_triangles(step, &mut warnings, &mut Vec::new())?;
        assert_eq!(triangles.len(), 1);
        assert_eq!(warnings.len(), 1);
        assert_eq!(skipped_face(&warnings[0]), Some(6));
        Ok(())
    }

    #[test]
    fn repository_cube_loads_in_both_formats() -> Result<(), ModelError> {
        for extension in ["stl", "step"] {
            let path = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join(format!("../../prints/cube-12mm/cube-12mm.{extension}"));
            let mesh = load(File::open(&path)?, Format::from_path(&path)?)?;
            assert_eq!(mesh.skipped_faces, Vec::<String>::new());
            let vertices = mesh.vertices;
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
