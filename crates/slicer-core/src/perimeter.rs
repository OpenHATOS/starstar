//! Classic perimeter generator (`PerimeterGenerator::process_classic`).
//!
//! Translated from `src/libslic3r/PerimeterGenerator.{hpp,cpp}` of
//! `PrusaSlicer` `version_2.9.7`.
//! Copyright (C) Prusa Research 2016 - 2023 Vojtěch Bubník et al.
//! Copyright (C) Slic3r 2015 - 2016 Alessandro Ranellucci et al.
//! (`AGPL-3.0-only`).

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::float_cmp
)]

use starstar_slicer_config::flat::FlatConfig;
use starstar_slicer_config::value::{FloatOrPercent, Value};
use starstar_slicer_geom::clipper::{JoinType, PolyFillType};
use starstar_slicer_geom::clipper_utils::{offset_ex, union_ex};
use starstar_slicer_geom::{Coord, ExPolygon, Point, Polygon, Polygons, Polyline, scale_};

use crate::extrusion::{
    ExtrusionAttributes, ExtrusionEntity, ExtrusionEntityCollection, ExtrusionLoop,
    ExtrusionLoopRole, ExtrusionPath, ExtrusionRole,
};
use crate::flow::{Flow, FlowError, FlowRole};
use crate::print::PrintRegion;
use crate::surface::Surface;

/// Overlap tolerance for perimeter collapsing (`INSET_OVERLAP_TOLERANCE` in `libslic3r.h:84`).
pub const INSET_OVERLAP_TOLERANCE: f64 = 0.4;
/// Default Clipper miter limit used by `PrusaSlicer` `offset_ex` / `offset2_ex`.
const DEFAULT_MITER_LIMIT: f64 = 3.0;

fn get_int(config: &FlatConfig, key: &str, default: i32) -> i32 {
    match config.get(key) {
        Some(Value::Int(Some(v))) => *v,
        _ => default,
    }
}

fn get_float(config: &FlatConfig, key: &str, default: f64) -> f64 {
    match config.get(key) {
        Some(Value::Float(Some(v))) => *v,
        _ => default,
    }
}

fn get_bool(config: &FlatConfig, key: &str) -> bool {
    matches!(config.get(key), Some(Value::Bool(true)))
}

fn get_percent(config: &FlatConfig, key: &str, default: f64) -> f64 {
    match config.get(key) {
        Some(Value::Percent(Some(v))) => *v,
        _ => default,
    }
}

fn get_enum(config: &FlatConfig, key: &str, default: &str) -> String {
    match config.get(key) {
        Some(Value::Enum(s)) => s.clone(),
        _ => default.to_owned(),
    }
}

fn get_float_or_percent(config: &FlatConfig, key: &str) -> FloatOrPercent {
    match config.get(key) {
        Some(Value::FloatOrPercent(Some(v))) => *v,
        _ => FloatOrPercent {
            value: 0.0,
            percent: false,
        },
    }
}

/// Parameters for classic perimeter generation (`PerimeterGenerator::Parameters`).
#[derive(Debug, Clone)]
#[allow(clippy::struct_excessive_bools)]
pub struct PerimeterParams {
    pub layer_height: f64,
    pub layer_id: usize,
    pub perimeter_flow: Flow,
    pub ext_perimeter_flow: Flow,
    pub overhang_flow: Flow,
    pub solid_infill_flow: Flow,
    pub perimeters: usize,
    pub thin_walls: bool,
    pub gap_fill_enabled: bool,
    pub gap_fill_speed: f64,
    pub overhangs: bool,
    pub external_perimeters_first: bool,
    pub brim_width: f64,
    pub only_one_perimeter_first_layer: bool,
    pub top_one_perimeter_type: String,
    pub infill_overlap: FloatOrPercent,
    pub fill_density: f64,
    pub scaled_resolution: f64,
    pub spiral_vase: bool,
}

impl PerimeterParams {
    /// Builds [`PerimeterParams`] from a resolved [`FlatConfig`] and [`PrintRegion`].
    ///
    /// # Errors
    ///
    /// Returns [`FlowError`] if any perimeter/infill flow produces invalid spacing.
    pub fn from_config(
        config: &FlatConfig,
        region: &PrintRegion,
        layer_id: usize,
        layer_height: f64,
    ) -> Result<Self, FlowError> {
        let first_layer = layer_id == 0;
        let perimeter_flow = region.flow(FlowRole::Perimeter, layer_height, first_layer)?;
        let ext_perimeter_flow =
            region.flow(FlowRole::ExternalPerimeter, layer_height, first_layer)?;
        let solid_infill_flow = region.flow(FlowRole::SolidInfill, layer_height, first_layer)?;
        let nozzle_dmr = perimeter_flow.nozzle_diameter();
        let overhang_flow = Flow::bridging_flow(nozzle_dmr, nozzle_dmr);
        let resolution = get_float(config, "gcode_resolution", 0.0125);

        Ok(Self {
            layer_height,
            layer_id,
            perimeter_flow,
            ext_perimeter_flow,
            overhang_flow,
            solid_infill_flow,
            perimeters: usize::try_from(get_int(config, "perimeters", 2).max(0)).unwrap_or(0),
            thin_walls: get_bool(config, "thin_walls"),
            gap_fill_enabled: get_bool(config, "gap_fill_enabled"),
            gap_fill_speed: get_float(config, "gap_fill_speed", 20.0),
            overhangs: get_bool(config, "overhangs"),
            external_perimeters_first: get_bool(config, "external_perimeters_first"),
            brim_width: get_float(config, "brim_width", 0.0),
            only_one_perimeter_first_layer: get_bool(config, "only_one_perimeter_first_layer"),
            top_one_perimeter_type: get_enum(config, "top_one_perimeter_type", "none"),
            infill_overlap: get_float_or_percent(config, "infill_overlap"),
            fill_density: get_percent(config, "fill_density", 15.0),
            scaled_resolution: scale_(resolution),
            spiral_vase: get_bool(config, "spiral_vase"),
        })
    }
}

/// Tree node representing one perimeter loop (`PerimeterGeneratorLoop`).
#[derive(Debug, Clone)]
struct PerimeterGeneratorLoop {
    polygon: Polygon,
    depth: usize,
    is_contour: bool,
    children: Vec<Self>,
}

impl PerimeterGeneratorLoop {
    const fn new(polygon: Polygon, depth: usize, is_contour: bool) -> Self {
        Self {
            polygon,
            depth,
            is_contour,
            children: Vec::new(),
        }
    }

    const fn is_external(&self) -> bool {
        self.depth == 0
    }

    const fn is_internal_contour(&self) -> bool {
        self.is_contour && self.children.is_empty()
    }
}

fn expolygons_to_polygons(expolys: &[ExPolygon]) -> Polygons {
    let mut out = Vec::new();
    for ex in expolys {
        out.push(ex.contour.clone());
        out.extend(ex.holes.iter().cloned());
    }
    out
}

fn offset_ex_list(expolys: &[ExPolygon], delta: f32) -> Vec<ExPolygon> {
    let polys = expolygons_to_polygons(expolys);
    offset_ex(&polys, delta, JoinType::Miter, DEFAULT_MITER_LIMIT)
}

fn offset2_ex_list(expolys: &[ExPolygon], delta1: f32, delta2: f32) -> Vec<ExPolygon> {
    let first = offset_ex_list(expolys, delta1);
    offset_ex_list(&first, delta2)
}

/// Even-odd / ray-casting point-in-polygon check matching `Polygon::contains`.
fn polygon_contains_point(poly: &Polygon, pt: Point) -> bool {
    let pts = &poly.points;
    let n = pts.len();
    if n < 3 {
        return false;
    }
    let px = i64::from(pt.x);
    let py = i64::from(pt.y);
    let mut inside = false;
    let mut j = n - 1;
    for i in 0..n {
        let xi = i64::from(pts[i].x);
        let yi = i64::from(pts[i].y);
        let xj = i64::from(pts[j].x);
        let yj = i64::from(pts[j].y);
        let intersects = (yi > py) != (yj > py);
        if intersects {
            let lhs = (px - xi) * (yj - yi);
            let rhs = (xj - xi) * (py - yi);
            if (yj > yi && lhs < rhs) || (yj < yi && lhs > rhs) {
                inside = !inside;
            }
        }
        j = i;
    }
    inside
}

fn split_polygon_to_closed_polyline(poly: &Polygon) -> Polyline {
    let mut points = Vec::with_capacity(poly.points.len() + 1);
    points.extend_from_slice(&poly.points);
    if let Some(&first) = poly.points.first() {
        points.push(first);
    }
    Polyline { points }
}

fn traverse_loops_classic(
    params: &PerimeterParams,
    loops: &[PerimeterGeneratorLoop],
) -> ExtrusionEntityCollection {
    let mut coll = ExtrusionEntityCollection::new();
    for loop_item in loops {
        let is_external = loop_item.is_external();
        let role = if is_external {
            ExtrusionRole::ExternalPerimeter
        } else {
            ExtrusionRole::Perimeter
        };
        let loop_role = if loop_item.is_internal_contour() {
            ExtrusionLoopRole::ContourInternalPerimeter
        } else {
            ExtrusionLoopRole::Default
        };
        let (mm3_per_mm, width) = if is_external {
            (
                params.ext_perimeter_flow.mm3_per_mm().unwrap_or(0.0),
                params.ext_perimeter_flow.width(),
            )
        } else {
            (
                params.perimeter_flow.mm3_per_mm().unwrap_or(0.0),
                params.perimeter_flow.width(),
            )
        };
        let path = ExtrusionPath::new(
            split_polygon_to_closed_polyline(&loop_item.polygon),
            ExtrusionAttributes {
                role,
                mm3_per_mm,
                width,
                height: params.layer_height as f32,
            },
        );
        let mut eloop = ExtrusionLoop::new(loop_role);
        eloop.paths.push(path);

        if loop_item.children.is_empty() {
            coll.push(ExtrusionEntity::Loop(eloop));
        } else {
            let children = traverse_loops_classic(params, &loop_item.children);
            if loop_item.is_contour {
                coll.append(children.entities);
                coll.push(ExtrusionEntity::Loop(eloop));
            } else {
                coll.push(ExtrusionEntity::Loop(eloop));
                coll.append(children.entities);
            }
        }
    }
    coll
}

fn nest_loops(
    contours: &mut [Vec<PerimeterGeneratorLoop>],
    holes: &mut [Vec<PerimeterGeneratorLoop>],
) {
    let depth_count = contours.len();
    for d in 0..depth_count {
        let hole_list = std::mem::take(&mut holes[d]);
        let mut remaining = Vec::with_capacity(hole_list.len());
        for hole_loop in hole_list {
            let Some(pt) = hole_loop.polygon.points.first().copied() else {
                continue;
            };
            let mut placed = false;
            for hole_level in holes.iter_mut().take(depth_count).skip(d + 1) {
                if let Some(parent) = hole_level
                    .iter_mut()
                    .find(|cand| polygon_contains_point(&cand.polygon, pt))
                {
                    parent.children.push(hole_loop.clone());
                    placed = true;
                    break;
                }
            }
            if !placed {
                for t in (0..depth_count).rev() {
                    if let Some(parent) = contours[t]
                        .iter_mut()
                        .find(|cand| polygon_contains_point(&cand.polygon, pt))
                    {
                        parent.children.push(hole_loop.clone());
                        placed = true;
                        break;
                    }
                }
            }
            if !placed {
                remaining.push(hole_loop);
            }
        }
        holes[d] = remaining;
    }

    for d in (1..depth_count).rev() {
        let contour_list = std::mem::take(&mut contours[d]);
        let mut remaining = Vec::new();
        for contour_loop in contour_list {
            let Some(pt) = contour_loop.polygon.points.first().copied() else {
                continue;
            };
            let mut placed = false;
            for t in (0..d).rev() {
                if let Some(parent) = contours[t]
                    .iter_mut()
                    .find(|cand| polygon_contains_point(&cand.polygon, pt))
                {
                    parent.children.push(contour_loop.clone());
                    placed = true;
                    break;
                }
            }
            if !placed {
                remaining.push(contour_loop);
            }
        }
        contours[d] = remaining;
    }
}

fn compute_infill_areas(
    params: &PerimeterParams,
    last: &[ExPolygon],
    loop_number: isize,
    ext_perimeter_spacing: Coord,
    perimeter_spacing: Coord,
    solid_infill_spacing: Coord,
) -> Vec<ExPolygon> {
    let mut inset = match loop_number.cmp(&0) {
        std::cmp::Ordering::Less => 0,
        std::cmp::Ordering::Equal => ext_perimeter_spacing / 2,
        std::cmp::Ordering::Greater => perimeter_spacing / 2,
    };

    if inset > 0 {
        let default_overlap = f64::from(inset) + f64::from(solid_infill_spacing) / 2.0;
        let overlap = if params.infill_overlap.percent {
            default_overlap * (params.infill_overlap.value * 0.01)
        } else {
            params.infill_overlap.value
        } as Coord;
        inset -= overlap;
    }

    let min_perimeter_infill_spacing =
        (f64::from(solid_infill_spacing) * (1.0 - INSET_OVERLAP_TOLERANCE)) as Coord;
    offset2_ex_list(
        last,
        -(inset as f32) - min_perimeter_infill_spacing as f32 / 2.0,
        min_perimeter_infill_spacing as f32 / 2.0,
    )
}

/// Classic perimeter generator (`PerimeterGenerator::process_classic` in
/// `PerimeterGenerator.cpp:1180-1546`).
pub fn process_classic(
    params: &PerimeterParams,
    surface: &Surface,
    _lower_slices: Option<&[ExPolygon]>,
    upper_slices: Option<&[ExPolygon]>,
    out_loops: &mut ExtrusionEntityCollection,
    _out_gap_fill: &mut ExtrusionEntityCollection,
    out_fill_expolygons: &mut Vec<ExPolygon>,
) {
    let perimeter_spacing = params.perimeter_flow.scaled_spacing();
    let ext_perimeter_width = params.ext_perimeter_flow.scaled_width();
    let ext_perimeter_spacing = params.ext_perimeter_flow.scaled_spacing();
    let ext_perimeter_spacing2 = scale_(
        0.5_f64 * f64::from(params.ext_perimeter_flow.spacing() + params.perimeter_flow.spacing()),
    ) as Coord;
    let solid_infill_spacing = params.solid_infill_flow.scaled_spacing();

    let min_spacing = (f64::from(perimeter_spacing) * (1.0 - INSET_OVERLAP_TOLERANCE)) as Coord;
    let ext_min_spacing =
        (f64::from(ext_perimeter_spacing) * (1.0 - INSET_OVERLAP_TOLERANCE)) as Coord;

    let total_perimeters = (params.perimeters + usize::from(surface.extra_perimeters)).min(10_000);
    let mut loop_number: isize = isize::try_from(total_perimeters).unwrap_or(10_000) - 1;
    if loop_number > 0
        && ((params.top_one_perimeter_type != "none" && upper_slices.is_none())
            || (params.only_one_perimeter_first_layer && params.layer_id == 0))
    {
        loop_number = 0;
    }

    let mut last = union_ex(
        &expolygons_to_polygons(std::slice::from_ref(&surface.expolygon)),
        &[],
        PolyFillType::NonZero,
    );

    if loop_number >= 0 {
        let depth_count = usize::try_from(loop_number + 1).unwrap_or(0);
        let mut contours: Vec<Vec<PerimeterGeneratorLoop>> = Vec::new();
        let mut holes: Vec<Vec<PerimeterGeneratorLoop>> = Vec::new();

        for i in 0..depth_count {
            let offsets = if i == 0 {
                if params.thin_walls {
                    offset2_ex_list(
                        &last,
                        -(ext_perimeter_width as f32 / 2.0 + ext_min_spacing as f32 / 2.0 - 1.0),
                        ext_min_spacing as f32 / 2.0 - 1.0,
                    )
                } else {
                    offset_ex_list(&last, -(ext_perimeter_width as f32 / 2.0))
                }
            } else {
                let distance = if i == 1 {
                    ext_perimeter_spacing2
                } else {
                    perimeter_spacing
                };
                if params.thin_walls {
                    offset2_ex_list(
                        &last,
                        -(distance as f32 + min_spacing as f32 / 2.0 - 1.0),
                        min_spacing as f32 / 2.0 - 1.0,
                    )
                } else {
                    offset_ex_list(&last, -(distance as f32))
                }
            };

            if offsets.is_empty() {
                loop_number = isize::try_from(i).unwrap_or(0) - 1;
                last.clear();
                break;
            }

            let mut depth_contours = Vec::with_capacity(offsets.len());
            let mut depth_holes = Vec::new();
            for ex in &offsets {
                depth_contours.push(PerimeterGeneratorLoop::new(ex.contour.clone(), i, true));
                for hole in &ex.holes {
                    depth_holes.push(PerimeterGeneratorLoop::new(hole.clone(), i, false));
                }
            }
            contours.push(depth_contours);
            holes.push(depth_holes);
            last = offsets;
        }

        if loop_number >= 0 && !contours.is_empty() {
            nest_loops(&mut contours, &mut holes);
            let mut entities = traverse_loops_classic(params, &contours[0]);
            if params.external_perimeters_first || (params.layer_id == 0 && params.brim_width > 0.0)
            {
                entities.reverse();
            }
            if !entities.is_empty() {
                out_loops.append(entities.entities);
            }
        }
    }

    let infill_areas = compute_infill_areas(
        params,
        &last,
        loop_number,
        ext_perimeter_spacing,
        perimeter_spacing,
        solid_infill_spacing,
    );
    out_fill_expolygons.extend(infill_areas);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::surface::SurfaceType;
    use starstar_slicer_geom::BoundingBox;

    fn square_poly(size_mm: f64) -> Polygon {
        Polygon {
            points: vec![
                Point::new_scale(0.0, 0.0),
                Point::new_scale(size_mm, 0.0),
                Point::new_scale(size_mm, size_mm),
                Point::new_scale(0.0, size_mm),
            ],
        }
    }

    fn hole_poly(min_mm: f64, max_mm: f64) -> Polygon {
        Polygon {
            points: vec![
                Point::new_scale(min_mm, min_mm),
                Point::new_scale(min_mm, max_mm),
                Point::new_scale(max_mm, max_mm),
                Point::new_scale(max_mm, min_mm),
            ],
        }
    }

    fn test_params(perimeters: usize, external_first: bool) -> PerimeterParams {
        let config = FlatConfig::from_ini(&format!(
            "layer_height = 0.2\nperimeters = {perimeters}\nexternal_perimeters_first = {}\n",
            if external_first { "1" } else { "0" }
        ))
        .unwrap();
        let region = PrintRegion::new(0, config.clone());
        PerimeterParams::from_config(&config, &region, 1, 0.2).unwrap()
    }

    fn collect_loop_roles(coll: &ExtrusionEntityCollection) -> Vec<ExtrusionRole> {
        coll.entities
            .iter()
            .filter_map(|e| match e {
                ExtrusionEntity::Loop(l) => l.paths.first().map(|p| p.attrs.role),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn classic_perimeters_1_to_4_and_ordering() {
        let surface = Surface::new(
            SurfaceType::Internal,
            ExPolygon {
                contour: square_poly(20.0),
                holes: vec![],
            },
        );
        for count in 1..=4 {
            let params = test_params(count, false);
            let mut loops = ExtrusionEntityCollection::new();
            let mut gap_fill = ExtrusionEntityCollection::new();
            let mut fill = Vec::new();
            process_classic(
                &params,
                &surface,
                Some(std::slice::from_ref(&surface.expolygon)),
                Some(std::slice::from_ref(&surface.expolygon)),
                &mut loops,
                &mut gap_fill,
                &mut fill,
            );
            let roles = collect_loop_roles(&loops);
            assert_eq!(roles.len(), count);
            assert_eq!(roles[count - 1], ExtrusionRole::ExternalPerimeter);
            for r in &roles[..count - 1] {
                assert_eq!(*r, ExtrusionRole::Perimeter);
            }
            assert_eq!(fill.len(), 1);

            // Check outer loop inset = ext_width / 2
            if let ExtrusionEntity::Loop(ext_loop) = &loops.entities[count - 1] {
                let bbox = BoundingBox::from_points(&ext_loop.paths[0].polyline.points);
                let expected_min = params.ext_perimeter_flow.scaled_width() / 2;
                assert!((bbox.min.x - expected_min).abs() <= 5);
            }
        }

        // external_perimeters_first reverses the order
        let params_ext = test_params(3, true);
        let mut loops = ExtrusionEntityCollection::new();
        let mut gap_fill = ExtrusionEntityCollection::new();
        let mut fill = Vec::new();
        process_classic(
            &params_ext,
            &surface,
            Some(std::slice::from_ref(&surface.expolygon)),
            Some(std::slice::from_ref(&surface.expolygon)),
            &mut loops,
            &mut gap_fill,
            &mut fill,
        );
        let roles = collect_loop_roles(&loops);
        assert_eq!(
            roles,
            vec![
                ExtrusionRole::ExternalPerimeter,
                ExtrusionRole::Perimeter,
                ExtrusionRole::Perimeter,
            ]
        );
        // Winding of each loop must be preserved when external_perimeters_first reverses loop order.
        if let ExtrusionEntity::Loop(ext_loop) = &loops.entities[0] {
            assert!(!ext_loop.polygon().is_clockwise());
        } else {
            panic!("expected loop");
        }

        // Large perimeter counts are bounded cleanly without huge pre-allocations.
        let huge = test_params(1_000_000, false);
        let mut huge_loops = ExtrusionEntityCollection::new();
        let mut huge_gap = ExtrusionEntityCollection::new();
        let mut huge_fill = Vec::new();
        process_classic(
            &huge,
            &surface,
            Some(std::slice::from_ref(&surface.expolygon)),
            Some(std::slice::from_ref(&surface.expolygon)),
            &mut huge_loops,
            &mut huge_gap,
            &mut huge_fill,
        );
        assert!(!huge_loops.is_empty());
        assert_eq!(huge_fill.len(), 0);
    }

    #[test]
    fn classic_perimeters_with_hole_and_thin_strip() {
        let with_hole = ExPolygon {
            contour: square_poly(20.0),
            holes: vec![hole_poly(6.0, 14.0)],
        };
        let surface = Surface::new(SurfaceType::Internal, with_hole.clone());
        let params = test_params(2, false);
        let mut loops = ExtrusionEntityCollection::new();
        let mut gap_fill = ExtrusionEntityCollection::new();
        let mut fill = Vec::new();
        process_classic(
            &params,
            &surface,
            Some(std::slice::from_ref(&with_hole)),
            Some(std::slice::from_ref(&with_hole)),
            &mut loops,
            &mut gap_fill,
            &mut fill,
        );
        // 2 contour loops + 2 hole loops = 4 loops
        assert_eq!(collect_loop_roles(&loops).len(), 4);
        assert_eq!(fill.len(), 1);

        // Thin strip narrower than external_perimeter_width (0.45mm): 0.2mm wide
        let thin = Polygon {
            points: vec![
                Point::new_scale(0.0, 0.0),
                Point::new_scale(10.0, 0.0),
                Point::new_scale(10.0, 0.2),
                Point::new_scale(0.0, 0.2),
            ],
        };
        let thin_surface = Surface::new(
            SurfaceType::Internal,
            ExPolygon {
                contour: thin,
                holes: vec![],
            },
        );
        let mut thin_loops = ExtrusionEntityCollection::new();
        let mut thin_gap = ExtrusionEntityCollection::new();
        let mut thin_fill = Vec::new();
        process_classic(
            &params,
            &thin_surface,
            None,
            None,
            &mut thin_loops,
            &mut thin_gap,
            &mut thin_fill,
        );
        assert!(thin_loops.is_empty());
        assert_eq!(thin_fill.len(), 0);
    }
}
