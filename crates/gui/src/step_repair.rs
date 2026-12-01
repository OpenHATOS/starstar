use std::collections::{HashMap, HashSet};

use glam::DVec3;
use oxideav_ifc::{StepFile, Value};
use oxideav_step::{schema::Entity, units::context_units};

const DEFAULT_UNCERTAINTY_METRES: f64 = 1e-10; // 10⁻⁷ mm

pub(crate) fn skipped_face(warning: &str) -> Option<u64> {
    let (id, _) = warning.strip_prefix("face #")?.split_once(" skipped: ")?;
    id.parse().ok()
}

/// Repair only straight sliver edges on faces that failed to tessellate.
/// Curves with close or coincident endpoints can still describe a full circle.
pub(crate) fn collapse_slivers(step: &mut StepFile, faces: &[u64]) -> bool {
    let mut parents: HashMap<u64, Vec<u64>> = HashMap::new();
    for &id in step.instances.keys() {
        if let Some(entity) = Entity::get(step, id)
            && [
                "CONNECTED_FACE_SET",
                "SOLID_MODEL",
                "SHELL_BASED_SURFACE_MODEL",
                "SHAPE_REPRESENTATION",
            ]
            .iter()
            .any(|kind| entity.is_a(kind))
        {
            for child in step.references_of(id) {
                parents.entry(child).or_default().push(id);
            }
        }
    }

    let mut aliases = HashMap::new();
    let mut collapsed_edges = HashSet::new();
    for &face in faces {
        let tolerance = face_tolerance(step, face, &parents);
        for edge in face_edges(step, face) {
            let Some([start, end]) = line_vertices(step, edge) else {
                continue;
            };
            let start = representative(start, &aliases);
            let end = representative(end, &aliases);
            if let (Some(a), Some(b)) = (vertex_position(step, start), vertex_position(step, end))
                && a.distance(b) <= tolerance
            {
                if start != end {
                    aliases.insert(start.max(end), start.min(end));
                }
                collapsed_edges.insert(edge);
            }
        }
    }
    if collapsed_edges.is_empty() {
        return false;
    }

    let mut removed = collapsed_edges.clone();
    for oriented in step.instances_of("ORIENTED_EDGE") {
        if let Some(edge) = oriented.args.get(3).and_then(Value::as_reference)
            && collapsed_edges.contains(&edge)
        {
            removed.insert(oriented.id);
        }
    }
    for instance in step.instances.values_mut() {
        match instance.keyword.as_str() {
            "EDGE_CURVE" => {
                for endpoint in instance.args.iter_mut().skip(1).take(2) {
                    if let Value::Reference(id) = endpoint {
                        *id = representative(*id, &aliases);
                    }
                }
            }
            "EDGE_LOOP" => {
                if let Some(Value::List(edges)) = instance.args.get_mut(1) {
                    edges
                        .retain(|edge| edge.as_reference().is_none_or(|id| !removed.contains(&id)));
                }
            }
            _ => {}
        }
    }
    true
}

fn representative(mut vertex: u64, aliases: &HashMap<u64, u64>) -> u64 {
    while let Some(&canonical) = aliases.get(&vertex) {
        vertex = canonical;
    }
    vertex
}

fn face_tolerance(step: &StepFile, face: u64, parents: &HashMap<u64, Vec<u64>>) -> f64 {
    let mut stack = vec![face];
    let mut visited = HashSet::new();
    let mut tolerance = f64::INFINITY;
    while let Some(id) = stack.pop() {
        if !visited.insert(id) {
            continue;
        }
        if let Some(context) =
            Entity::get(step, id).and_then(|entity| entity.reference("context_of_items"))
        {
            let units = context_units(step, context);
            let uncertainty = units
                .uncertainty
                .unwrap_or(DEFAULT_UNCERTAINTY_METRES / units.length_metres);
            if uncertainty.is_finite() && uncertainty > 0.0 {
                tolerance = tolerance.min(uncertainty);
            }
        } else if let Some(next) = parents.get(&id) {
            stack.extend(next);
        }
    }
    if tolerance.is_finite() {
        tolerance
    } else {
        DEFAULT_UNCERTAINTY_METRES / 0.001
    }
}

fn face_edges(step: &StepFile, face: u64) -> impl Iterator<Item = u64> + '_ {
    Entity::get(step, face)
        .and_then(|face| face.list("bounds"))
        .into_iter()
        .flatten()
        .filter_map(|bound| Entity::get(step, bound.as_reference()?)?.reference("bound"))
        .filter_map(|wire| Entity::get(step, wire)?.list("edge_list"))
        .flatten()
        .filter_map(move |edge| {
            let id = edge.as_reference()?;
            Some(
                Entity::get(step, id)?
                    .reference("edge_element")
                    .unwrap_or(id),
            )
        })
}

fn line_vertices(step: &StepFile, edge: u64) -> Option<[u64; 2]> {
    let edge = Entity::get(step, edge)?;
    let curve = Entity::get(step, edge.reference("edge_geometry")?)?;
    if !curve.is_a("LINE") {
        return None;
    }
    Some([edge.reference("edge_start")?, edge.reference("edge_end")?])
}

fn vertex_position(step: &StepFile, vertex: u64) -> Option<DVec3> {
    let point = Entity::get(step, vertex)?.reference("vertex_geometry")?;
    let [x, y, z] = Entity::get(step, point)?.list("coordinates")? else {
        return None;
    };
    Some(DVec3::new(x.as_number()?, y.as_number()?, z.as_number()?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxideav_ifc::parse_step;

    #[test]
    fn applies_declared_uncertainty_to_shared_straight_edges() -> Result<(), oxideav_ifc::Error> {
        let source = "ISO-10303-21;
HEADER;
FILE_DESCRIPTION(('Shared sliver fixture'),'2;1');
FILE_NAME('sliver.step','',(''),(''),'','','');
FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));
ENDSEC;
DATA;
#1=CARTESIAN_POINT('',(0.,0.,0.));
#2=CARTESIAN_POINT('',(0.,5.E-7,0.));
#3=VERTEX_POINT('',#1);
#4=VERTEX_POINT('',#2);
#5=DIRECTION('',(0.,1.,0.));
#6=VECTOR('',#5,1.);
#7=LINE('',#1,#6);
#8=EDGE_CURVE('',#3,#4,#7,.T.);
#9=ORIENTED_EDGE('',*,*,#8,.T.);
#10=ORIENTED_EDGE('',*,*,#8,.F.);
#11=AXIS2_PLACEMENT_3D('',#1,$,$);
#12=CIRCLE('',#11,1.);
#13=EDGE_CURVE('',#4,#3,#12,.T.);
#14=ORIENTED_EDGE('',*,*,#13,.T.);
#15=EDGE_LOOP('',(#9,#14));
#16=EDGE_LOOP('',(#10,#14));
#17=FACE_BOUND('',#15,.T.);
#18=FACE_BOUND('',#16,.F.);
#19=PLANE('',#11);
#20=ADVANCED_FACE('',(#17,#18),#19,.T.);
#21=CLOSED_SHELL('',(#20));
#22=MANIFOLD_SOLID_BREP('',#21);
#23=ADVANCED_BREP_SHAPE_REPRESENTATION('',(#22),#24);
#24=(GEOMETRIC_REPRESENTATION_CONTEXT(3) GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT((#26))
GLOBAL_UNIT_ASSIGNED_CONTEXT((#25)) REPRESENTATION_CONTEXT('',''));
#25=(LENGTH_UNIT() NAMED_UNIT(*) SI_UNIT(.MILLI.,.METRE.));
#26=UNCERTAINTY_MEASURE_WITH_UNIT(LENGTH_MEASURE(1.E-6),#25,'','');
ENDSEC;
END-ISO-10303-21;";
        let without_uncertainty = source.replace("GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT((#26))", "");
        let mut step = parse_step(without_uncertainty.as_bytes())?;
        assert!(!collapse_slivers(&mut step, &[20]));

        let mut step = parse_step(source.as_bytes())?;
        assert!(collapse_slivers(&mut step, &[20]));
        for wire in [15, 16] {
            let edges = Entity::get(&step, wire).and_then(|wire| wire.list("edge_list"));
            assert_eq!(edges, Some([Value::Reference(14)].as_slice()));
        }
        let circle = Entity::get(&step, 13);
        for endpoint in ["edge_start", "edge_end"] {
            assert_eq!(
                circle.as_ref().and_then(|edge| edge.reference(endpoint)),
                Some(3)
            );
        }
        Ok(())
    }
}
