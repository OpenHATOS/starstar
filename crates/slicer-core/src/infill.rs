//! Infill surface preparation (`posPrepareInfill`) and fill generation (`posInfill`).
//!
//! Translated from `src/libslic3r/{PrintObject,LayerRegion,InfillAboveBridges}.{hpp,cpp}`
//! and `src/libslic3r/Fill/Fill.cpp` of `PrusaSlicer` `version_2.9.7`.
//! Copyright (C) Prusa Research 2016 - 2023 Vojtěch Bubník et al.
//! Copyright (C) Slic3r 2011 - 2016 Alessandro Ranellucci et al.
//! (`AGPL-3.0-only`).

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    clippy::float_cmp,
    clippy::too_many_lines
)]

use std::cmp::Ordering;
use std::collections::BTreeMap;

use starstar_slicer_config::flat::FlatConfig;
use starstar_slicer_config::value::Value;
use starstar_slicer_geom::clipper::{JoinType, PolyFillType};
use starstar_slicer_geom::clipper_utils::{
    diff, diff_ex, intersection, intersection_ex, offset, offset_ex, union, union_ex,
};
use starstar_slicer_geom::{
    BoundingBox, Coord, ExPolygon, ExPolygons, Line, Point, Polygon, Polygons, Polylines, scale_,
};

use crate::extrusion::{
    ExtrusionAttributes, ExtrusionEntity, ExtrusionEntityCollection, ExtrusionPath, ExtrusionRole,
};
use crate::fill::rectilinear::FillRectilinear;
use crate::fill::{FillBase, FillParams, InfillPattern, SCALED_EPSILON};
use crate::flow::{Flow, FlowRole};
use crate::layer::Layer;
use crate::print::{PrintError, PrintObject, PrintRegion};
use crate::surface::{Surface, SurfaceType};

const EPSILON: f64 = 1.0e-4;
const CLIPPER_SAFETY_OFFSET: f32 = 10.0;
const DEFAULT_MITER_LIMIT: f64 = 3.0;
const TOP_BOTTOM_EXPANSION_COEFF: f32 = 0.05;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EnsureVerticalShellThickness {
    Enabled,
    Partial,
    Disabled,
}

fn get_bool(config: &FlatConfig, key: &str, default: bool) -> bool {
    match config.get(key) {
        Some(Value::Bool(v)) => *v,
        _ => default,
    }
}

fn get_int(config: &FlatConfig, key: &str, default: i64) -> i64 {
    match config.get(key) {
        Some(Value::Int(Some(v))) => i64::from(*v),
        _ => default,
    }
}

fn get_float(config: &FlatConfig, key: &str, default: f64) -> f64 {
    match config.get(key) {
        Some(Value::Float(Some(v)) | Value::Percent(Some(v))) => *v,
        _ => default,
    }
}

fn get_float_or_percent_abs(config: &FlatConfig, key: &str, reference: f64, default: f64) -> f64 {
    match config.get(key) {
        Some(Value::FloatOrPercent(Some(v))) => {
            if v.percent {
                reference * v.value * 0.01
            } else {
                v.value
            }
        }
        Some(Value::Float(Some(v))) => *v,
        Some(Value::Percent(Some(v))) => reference * *v * 0.01,
        _ => default,
    }
}

fn get_enum_str<'a>(config: &'a FlatConfig, key: &str) -> Option<&'a str> {
    match config.get(key) {
        Some(Value::Enum(s) | Value::String(s)) => Some(s.as_str()),
        _ => None,
    }
}

fn get_ensure_vertical_shell_thickness(config: &FlatConfig) -> EnsureVerticalShellThickness {
    match config.get("ensure_vertical_shell_thickness") {
        Some(Value::Enum(s) | Value::String(s)) => match s.trim().to_ascii_lowercase().as_str() {
            "disabled" | "false" | "0" => EnsureVerticalShellThickness::Disabled,
            "partial" => EnsureVerticalShellThickness::Partial,
            _ => EnsureVerticalShellThickness::Enabled,
        },
        Some(Value::Bool(false)) => EnsureVerticalShellThickness::Disabled,
        _ => EnsureVerticalShellThickness::Enabled,
    }
}

fn expolygons_to_polygons(expolygons: &[ExPolygon]) -> Polygons {
    let mut out = Vec::new();
    for ex in expolygons {
        out.push(ex.contour.clone());
        out.extend(ex.holes.iter().cloned());
    }
    out
}

fn surfaces_to_polygons(surfaces: &[&Surface]) -> Polygons {
    let mut out = Vec::new();
    for s in surfaces {
        out.push(s.expolygon.contour.clone());
        out.extend(s.expolygon.holes.iter().cloned());
    }
    out
}

fn expand_polys(polys: &[Polygon], delta: f32, join_type: JoinType, miter_limit: f64) -> Polygons {
    offset(polys, delta, join_type, miter_limit)
}

fn shrink_polys(polys: &[Polygon], delta: f32, join_type: JoinType, miter_limit: f64) -> Polygons {
    offset(polys, -delta, join_type, miter_limit)
}

fn shrink_ex(ex: &[ExPolygon], delta: f32, join_type: JoinType, miter_limit: f64) -> ExPolygons {
    offset_ex(&expolygons_to_polygons(ex), -delta, join_type, miter_limit)
}

fn opening_polys(
    polys: &[Polygon],
    delta1: f32,
    delta2: f32,
    join_type: JoinType,
    miter_limit: f64,
) -> Polygons {
    let shrunk = offset(polys, -delta1, join_type, miter_limit);
    offset(&shrunk, delta2, join_type, miter_limit)
}

fn opening_ex(ex: &[ExPolygon], delta: f32, join_type: JoinType, miter_limit: f64) -> ExPolygons {
    let polys = expolygons_to_polygons(ex);
    let shrunk = offset(&polys, -delta, join_type, miter_limit);
    offset_ex(&shrunk, delta, join_type, miter_limit)
}

fn closing_polys(polys: &[Polygon], delta: f32, join_type: JoinType, miter_limit: f64) -> Polygons {
    let expanded = offset(polys, delta, join_type, miter_limit);
    offset(&expanded, -delta, join_type, miter_limit)
}

fn offset2_ex(
    ex: &[ExPolygon],
    delta1: f32,
    delta2: f32,
    join_type: JoinType,
    miter_limit: f64,
) -> ExPolygons {
    let first = offset(&expolygons_to_polygons(ex), delta1, join_type, miter_limit);
    offset_ex(&first, delta2, join_type, miter_limit)
}

fn union_safety_offset_ex(polys: &[Polygon]) -> ExPolygons {
    use starstar_slicer_geom::clipper_utils::ApplySafetyOffset;
    diff_ex(polys, &[], ApplySafetyOffset::Yes)
}

fn union_polys(polys: &[Polygon]) -> Polygons {
    union(polys, &[], PolyFillType::NonZero)
}

fn union_ex_polys(polys: &[Polygon]) -> ExPolygons {
    union_ex(polys, &[], PolyFillType::NonZero)
}

fn has_soluble_support(config: &FlatConfig) -> bool {
    get_bool(config, "support_material", false)
        && get_float(config, "support_material_contact_distance", 0.2) == 0.0
}

/// `PrintObject::detect_surfaces_type` + `LayerRegion::slices_to_fill_surfaces_clipped`
/// (`PrintObject.cpp:1024-1223`, `LayerRegion.cpp:73-86`).
fn detect_surfaces_type(po: &mut PrintObject, region: &PrintRegion) -> Result<(), PrintError> {
    use starstar_slicer_geom::clipper_utils::ApplySafetyOffset;

    let spiral_vase = get_bool(&po.config, "spiral_vase", false);
    let interface_shells = !spiral_vase && get_bool(&po.config, "interface_shells", false);
    let bottom_solid_layers =
        usize::try_from(get_int(&po.config, "bottom_solid_layers", 3).max(0)).unwrap_or(0);
    let num_layers = if spiral_vase {
        bottom_solid_layers.min(po.layers.len())
    } else {
        po.layers.len()
    };
    let surface_type_bottom_other = if has_soluble_support(&po.config) {
        SurfaceType::Bottom
    } else {
        SurfaceType::BottomBridge
    };

    let all_lslices: Vec<Vec<ExPolygon>> = po.layers.iter().map(|l| l.lslices.clone()).collect();
    let active_layers = if spiral_vase && num_layers > 1 {
        num_layers - 1
    } else {
        num_layers
    };

    let mut new_slices_per_layer: Vec<Vec<Surface>> = Vec::with_capacity(active_layers);
    for idx_layer in 0..active_layers {
        let layer = &po.layers[idx_layer];
        let ext_flow = region.flow(FlowRole::ExternalPerimeter, layer.height, idx_layer == 0)?;
        let opening_offset = ext_flow.scaled_width() as f32 / 10.0;
        let layerm_slices = &layer.regions[0].slices.surfaces;
        let layerm_polys = surfaces_to_polygons(&layerm_slices.iter().collect::<Vec<_>>());

        let mut top: Vec<Surface> = if idx_layer + 1 < po.layers.len() {
            let upper_polys = if interface_shells {
                surfaces_to_polygons(
                    &po.layers[idx_layer + 1].regions[0]
                        .slices
                        .surfaces
                        .iter()
                        .collect::<Vec<_>>(),
                )
            } else {
                expolygons_to_polygons(&all_lslices[idx_layer + 1])
            };
            let diffed = diff_ex(&layerm_polys, &upper_polys, ApplySafetyOffset::Yes);
            opening_ex(
                &diffed,
                opening_offset,
                JoinType::Miter,
                DEFAULT_MITER_LIMIT,
            )
            .into_iter()
            .map(|ex| Surface::new(SurfaceType::Top, ex))
            .collect()
        } else {
            layerm_slices
                .iter()
                .map(|s| {
                    let mut cloned = s.clone();
                    cloned.surface_type = SurfaceType::Top;
                    cloned
                })
                .collect()
        };

        let bottom: Vec<Surface> = if idx_layer > 0 {
            let lower_polys = expolygons_to_polygons(&all_lslices[idx_layer - 1]);
            let diffed = diff_ex(&layerm_polys, &lower_polys, ApplySafetyOffset::Yes);
            let mut out: Vec<Surface> = opening_ex(
                &diffed,
                opening_offset,
                JoinType::Miter,
                DEFAULT_MITER_LIMIT,
            )
            .into_iter()
            .map(|ex| Surface::new(surface_type_bottom_other, ex))
            .collect();
            if interface_shells {
                let lower_region_polys = surfaces_to_polygons(
                    &po.layers[idx_layer - 1].regions[0]
                        .slices
                        .surfaces
                        .iter()
                        .collect::<Vec<_>>(),
                );
                let supported = intersection(&layerm_polys, &lower_polys, ApplySafetyOffset::No);
                let region_diff = diff_ex(&supported, &lower_region_polys, ApplySafetyOffset::Yes);
                for ex in opening_ex(
                    &region_diff,
                    opening_offset,
                    JoinType::Miter,
                    DEFAULT_MITER_LIMIT,
                ) {
                    out.push(Surface::new(SurfaceType::Bottom, ex));
                }
            }
            out
        } else {
            layerm_slices
                .iter()
                .map(|s| {
                    let mut cloned = s.clone();
                    cloned.surface_type = SurfaceType::Bottom;
                    cloned
                })
                .collect()
        };

        if !top.is_empty() && !bottom.is_empty() {
            let top_polys = surfaces_to_polygons(&top.iter().collect::<Vec<_>>());
            let bottom_polys = surfaces_to_polygons(&bottom.iter().collect::<Vec<_>>());
            top = diff_ex(&top_polys, &bottom_polys, ApplySafetyOffset::No)
                .into_iter()
                .map(|ex| Surface::new(SurfaceType::Top, ex))
                .collect();
        }

        let mut topbottom = surfaces_to_polygons(&top.iter().collect::<Vec<_>>());
        topbottom.extend(surfaces_to_polygons(&bottom.iter().collect::<Vec<_>>()));

        let mut surfaces_out: Vec<Surface> =
            diff_ex(&layerm_polys, &topbottom, ApplySafetyOffset::No)
                .into_iter()
                .map(|ex| Surface::new(SurfaceType::Internal, ex))
                .collect();
        surfaces_out.extend(top);
        surfaces_out.extend(bottom);
        new_slices_per_layer.push(surfaces_out);
    }

    for (idx_layer, surfaces_out) in new_slices_per_layer.into_iter().enumerate() {
        po.layers[idx_layer].regions[0].slices.surfaces = surfaces_out;
    }

    if spiral_vase {
        if num_layers > 1 && num_layers - 1 < po.layers.len() {
            po.layers[num_layers - 1].regions[0]
                .slices
                .set_type(SurfaceType::Top);
        }
        for layer in po.layers.iter_mut().skip(num_layers) {
            layer.regions[0].slices.set_type(SurfaceType::Internal);
        }
    }

    // LayerRegion::slices_to_fill_surfaces_clipped
    for layer in &mut po.layers {
        let layerm = &mut layer.regions[0];
        let fill_polys = expolygons_to_polygons(&layerm.fill_expolygons);
        let types = [
            SurfaceType::Top,
            SurfaceType::Bottom,
            SurfaceType::BottomBridge,
            SurfaceType::Internal,
            SurfaceType::InternalSolid,
            SurfaceType::InternalBridge,
            SurfaceType::InternalVoid,
            SurfaceType::Perimeter,
            SurfaceType::SolidOverBridge,
        ];
        let mut new_fill_surfaces = Vec::new();
        for ty in types {
            let group = layerm.slices.filter_by_type(ty);
            if !group.is_empty() {
                let group_polys = surfaces_to_polygons(&group);
                for ex in intersection_ex(&group_polys, &fill_polys, ApplySafetyOffset::No) {
                    new_fill_surfaces.push(Surface::new(ty, ex));
                }
            }
        }
        layerm.fill_surfaces.surfaces = new_fill_surfaces;
    }

    Ok(())
}

/// `LayerRegion::prepare_fill_surfaces` (`LayerRegion.cpp:864-904`).
fn prepare_fill_surfaces(po: &mut PrintObject) {
    let spiral_vase = get_bool(&po.config, "spiral_vase", false);
    let top_solid_layers = get_int(&po.config, "top_solid_layers", 3);
    let bottom_solid_layers = get_int(&po.config, "bottom_solid_layers", 3);
    let fill_density = get_float(&po.config, "fill_density", 15.0);
    let solid_infill_below_area = get_float(&po.config, "solid_infill_below_area", 70.0);
    let min_area = scale_(scale_(solid_infill_below_area));

    for layer in &mut po.layers {
        let layerm = &mut layer.regions[0];
        if !spiral_vase && top_solid_layers == 0 {
            for surface in &mut layerm.fill_surfaces.surfaces {
                if surface.is_top() {
                    surface.surface_type = SurfaceType::Internal;
                }
            }
        }
        if bottom_solid_layers == 0 {
            for surface in &mut layerm.fill_surfaces.surfaces {
                if surface.is_bottom() {
                    surface.surface_type = SurfaceType::Internal;
                }
            }
        }
        if !spiral_vase && fill_density > 0.0 {
            for surface in &mut layerm.fill_surfaces.surfaces {
                if surface.surface_type == SurfaceType::Internal && surface.area() <= min_area {
                    surface.surface_type = SurfaceType::InternalSolid;
                }
            }
        }
    }
}

struct VerticalShellCache {
    top_surfaces: Polygons,
    bottom_surfaces: Polygons,
    holes: Polygons,
}

/// `PrintObject::discover_vertical_shells` (`PrintObject.cpp:1318-1767`).
fn discover_vertical_shells(po: &mut PrintObject, region: &PrintRegion) -> Result<(), PrintError> {
    use starstar_slicer_geom::clipper_utils::ApplySafetyOffset;

    let ensure_mode = get_ensure_vertical_shell_thickness(&po.config);
    if ensure_mode == EnsureVerticalShellThickness::Disabled {
        return Ok(());
    }

    let spiral_vase = get_bool(&po.config, "spiral_vase", false);
    let bottom_solid_layers =
        usize::try_from(get_int(&po.config, "bottom_solid_layers", 3).max(0)).unwrap_or(0);
    let num_layers = if spiral_vase {
        bottom_solid_layers.min(po.layers.len())
    } else {
        po.layers.len()
    };

    let n_top_layers = get_int(&po.config, "top_solid_layers", 3);
    let n_bottom_layers = get_int(&po.config, "bottom_solid_layers", 3);
    let top_min_thick = get_float(&po.config, "top_solid_min_thickness", 0.0);
    let bottom_min_thick = get_float(&po.config, "bottom_solid_min_thickness", 0.0);

    let mut cache: Vec<VerticalShellCache> = (0..num_layers)
        .map(|_| VerticalShellCache {
            top_surfaces: Vec::new(),
            bottom_surfaces: Vec::new(),
            holes: Vec::new(),
        })
        .collect();
    for (idx_layer, cache_entry) in cache.iter_mut().enumerate() {
        let layer = &po.layers[idx_layer];
        let layerm = &layer.regions[0];
        let solid_flow = region.flow(FlowRole::SolidInfill, layer.height, idx_layer == 0)?;
        let expansion = solid_flow.scaled_spacing() as f32 * TOP_BOTTOM_EXPANSION_COEFF;
        let top_polys = surfaces_to_polygons(&layerm.slices.filter_by_type(SurfaceType::Top));
        let bottom_polys = surfaces_to_polygons(
            &layerm
                .slices
                .filter_by_types(&[SurfaceType::Bottom, SurfaceType::BottomBridge]),
        );
        cache_entry.top_surfaces =
            offset(&top_polys, expansion, JoinType::Miter, DEFAULT_MITER_LIMIT);
        cache_entry.bottom_surfaces = offset(
            &bottom_polys,
            expansion,
            JoinType::Miter,
            DEFAULT_MITER_LIMIT,
        );
        cache_entry.holes = expolygons_to_polygons(&layerm.fill_expolygons);
    }

    let layer_print_zs: Vec<f64> = po.layers.iter().map(|l| l.print_z).collect();
    let layer_bottom_zs: Vec<f64> = po.layers.iter().map(|l| l.bottom_z).collect();
    let all_lslices: Vec<Polygons> = po
        .layers
        .iter()
        .map(|l| expolygons_to_polygons(&l.lslices))
        .collect();

    for idx_layer in 0..num_layers {
        let solid_infill_flow = region.flow(
            FlowRole::SolidInfill,
            po.layers[idx_layer].height,
            idx_layer == 0,
        )?;
        let infill_line_spacing = solid_infill_flow.scaled_spacing();
        let min_perimeter_infill_spacing = (infill_line_spacing as f32) * 1.05;
        let ext_spacing = region
            .flow(
                FlowRole::ExternalPerimeter,
                po.layers[idx_layer].height,
                idx_layer == 0,
            )?
            .scaled_spacing() as f32;

        let mut shell: Polygons = Vec::new();
        let mut holes: Polygons = cache[idx_layer].holes.clone();

        let combine_holes = |holes: &mut Polygons, holes2: &Polygons| {
            if holes.is_empty() || holes2.is_empty() {
                holes.clear();
            } else {
                *holes = intersection(holes, holes2, ApplySafetyOffset::No);
            }
        };
        let combine_shells = |shell: &mut Polygons, shells2: &Polygons| {
            if shell.is_empty() {
                shell.clone_from(shells2);
            } else if !shells2.is_empty() {
                shell.extend(shells2.iter().cloned());
                *shell = union_polys(shell);
            }
        };

        if n_top_layers > 0 {
            let print_z = layer_print_zs[idx_layer];
            let mut i = idx_layer + 1;
            let itop = idx_layer + usize::try_from(n_top_layers).unwrap_or(0);
            let mut at_least_one = false;
            while i < cache.len()
                && (i < itop || layer_print_zs[i] - print_z < top_min_thick - EPSILON)
            {
                at_least_one = true;
                if ensure_mode != EnsureVerticalShellThickness::Partial {
                    combine_holes(&mut holes, &cache[i].holes);
                }
                combine_shells(&mut shell, &cache[i].top_surfaces);
                i += 1;
            }
            if !at_least_one && i < cache.len() {
                let anchor_area = intersection(
                    &expand_polys(
                        &cache[idx_layer].top_surfaces,
                        ext_spacing,
                        JoinType::Miter,
                        DEFAULT_MITER_LIMIT,
                    ),
                    &all_lslices[i],
                    ApplySafetyOffset::No,
                );
                combine_shells(&mut shell, &anchor_area);
            }
        }

        if n_bottom_layers > 0 {
            let bottom_z = layer_bottom_zs[idx_layer];
            let mut i = idx_layer as isize - 1;
            let ibottom = idx_layer as isize - n_bottom_layers as isize;
            let mut at_least_one = false;
            while i >= 0
                && (i > ibottom
                    || bottom_z - layer_bottom_zs[i as usize] < bottom_min_thick - EPSILON)
            {
                at_least_one = true;
                let iu = i as usize;
                if ensure_mode != EnsureVerticalShellThickness::Partial {
                    combine_holes(&mut holes, &cache[iu].holes);
                }
                combine_shells(&mut shell, &cache[iu].bottom_surfaces);
                i -= 1;
            }
            if !at_least_one && i >= 0 {
                let anchor_area = intersection(
                    &expand_polys(
                        &cache[idx_layer].bottom_surfaces,
                        ext_spacing,
                        JoinType::Miter,
                        DEFAULT_MITER_LIMIT,
                    ),
                    &all_lslices[i as usize],
                    ApplySafetyOffset::No,
                );
                combine_shells(&mut shell, &anchor_area);
            }
        }

        let layerm = &mut po.layers[idx_layer].regions[0];
        let polygons_internal = surfaces_to_polygons(&layerm.fill_surfaces.filter_by_types(&[
            SurfaceType::Internal,
            SurfaceType::InternalVoid,
            SurfaceType::InternalSolid,
        ]));
        shell = intersection(&shell, &polygons_internal, ApplySafetyOffset::Yes);
        if !shell.is_empty() || !polygons_internal.is_empty() {
            let diffed = diff(&polygons_internal, &holes, ApplySafetyOffset::No);
            shell.extend(diffed);
        }
        if shell.is_empty() {
            continue;
        }
        shell.extend(surfaces_to_polygons(
            &layerm
                .fill_surfaces
                .filter_by_type(SurfaceType::InternalSolid),
        ));

        let r1 = 0.5_f32 * 0.65_f32 * min_perimeter_infill_spacing;
        let r2 = 0.5_f32 * 1.2_f32 * min_perimeter_infill_spacing;
        let r3 = 0.2_f32 * min_perimeter_infill_spacing;
        let unioned = union_ex_polys(&shell);
        let mut regularized = shrink_ex(
            &offset2_ex(
                &unioned,
                -r1,
                r1 + r2,
                JoinType::Square,
                DEFAULT_MITER_LIMIT,
            ),
            r2 - r3,
            JoinType::Square,
            DEFAULT_MITER_LIMIT,
        );

        let object_volume = if idx_layer > 0 && idx_layer + 1 < all_lslices.len() {
            intersection(
                &all_lslices[idx_layer - 1],
                &all_lslices[idx_layer + 1],
                ApplySafetyOffset::No,
            )
        } else {
            Vec::new()
        };
        let internal_volume = closing_polys(
            &polygons_internal,
            SCALED_EPSILON as f32,
            JoinType::Miter,
            DEFAULT_MITER_LIMIT,
        );
        let spacing_f64 = f64::from(min_perimeter_infill_spacing);
        regularized.retain(|p| {
            let area = p.area();
            let small = area < spacing_f64 * scale_(1.5)
                || (area < spacing_f64 * scale_(8.0)
                    && diff(
                        &expolygons_to_polygons(std::slice::from_ref(p)),
                        &object_volume,
                        ApplySafetyOffset::No,
                    )
                    .is_empty());
            if !small {
                return true;
            }
            let expanded = expand_polys(
                &expolygons_to_polygons(std::slice::from_ref(p)),
                min_perimeter_infill_spacing,
                JoinType::Miter,
                DEFAULT_MITER_LIMIT,
            );
            diff(&internal_volume, &expanded, ApplySafetyOffset::No).len() < internal_volume.len()
        });
        if regularized.is_empty() {
            continue;
        }

        let reg_polys = expolygons_to_polygons(&regularized);
        let new_internal_solid =
            intersection_ex(&polygons_internal, &reg_polys, ApplySafetyOffset::No);
        let new_internal = diff_ex(
            &surfaces_to_polygons(&layerm.fill_surfaces.filter_by_type(SurfaceType::Internal)),
            &reg_polys,
            ApplySafetyOffset::No,
        );
        let new_internal_void = diff_ex(
            &surfaces_to_polygons(
                &layerm
                    .fill_surfaces
                    .filter_by_type(SurfaceType::InternalVoid),
            ),
            &reg_polys,
            ApplySafetyOffset::No,
        );

        layerm.fill_surfaces.keep_types(&[
            SurfaceType::Top,
            SurfaceType::Bottom,
            SurfaceType::BottomBridge,
        ]);
        layerm
            .fill_surfaces
            .append_expolygons(new_internal, SurfaceType::Internal);
        layerm
            .fill_surfaces
            .append_expolygons(new_internal_void, SurfaceType::InternalVoid);
        layerm
            .fill_surfaces
            .append_expolygons(new_internal_solid, SurfaceType::InternalSolid);
    }

    Ok(())
}

/// `PrintObject::process_external_surfaces` (`PrintObject.cpp:1225-1316`, `LayerRegion.cpp:462-564`).
fn process_external_surfaces(po: &mut PrintObject, region: &PrintRegion) -> Result<(), PrintError> {
    use starstar_slicer_geom::clipper_utils::ApplySafetyOffset;

    let num_perimeters = get_int(&po.config, "perimeters", 2);
    let custom_bridge_angle = get_float(&po.config, "bridge_angle", 0.0);

    for layer_idx in 0..po.layers.len() {
        let layer = &mut po.layers[layer_idx];
        let ext_flow = region.flow(FlowRole::ExternalPerimeter, layer.height, layer_idx == 0)?;
        let perim_flow = region.flow(FlowRole::Perimeter, layer.height, layer_idx == 0)?;
        let shell_width = if num_perimeters > 0 {
            0.5_f32 * ext_flow.scaled_width() as f32
                + ext_flow.scaled_spacing() as f32
                + perim_flow.scaled_spacing() as f32 * ((num_perimeters - 1) as f32)
        } else {
            SCALED_EPSILON as f32
        };
        let expansion = shell_width * std::f32::consts::SQRT_2;

        let layerm = &mut layer.regions[0];
        let has_external = layerm
            .fill_surfaces
            .surfaces
            .iter()
            .any(Surface::is_external);
        let has_internal_or_solid = layerm.fill_surfaces.surfaces.iter().any(|s| {
            matches!(
                s.surface_type,
                SurfaceType::Internal | SurfaceType::InternalSolid
            )
        });

        if !has_external || !has_internal_or_solid {
            // Fast path: flat layers with only external or only internal surfaces don't need cross-zone expansion.
            if custom_bridge_angle > 0.0 {
                let rad = custom_bridge_angle.to_radians();
                for s in &mut layerm.fill_surfaces.surfaces {
                    if s.surface_type == SurfaceType::BottomBridge {
                        s.bridge_angle = rad;
                    }
                }
            }
            continue;
        }

        // Mixed external + internal/solid on the same layer: expand external surfaces into adjacent solid/sparse zones.
        let mut shells_polys = surfaces_to_polygons(
            &layerm
                .fill_surfaces
                .filter_by_type(SurfaceType::InternalSolid),
        );
        let mut sparse_polys =
            surfaces_to_polygons(&layerm.fill_surfaces.filter_by_type(SurfaceType::Internal));
        let top_polys =
            surfaces_to_polygons(&layerm.fill_surfaces.filter_by_type(SurfaceType::Top));
        let bottom_polys =
            surfaces_to_polygons(&layerm.fill_surfaces.filter_by_type(SurfaceType::Bottom));
        let bridge_polys = surfaces_to_polygons(
            &layerm
                .fill_surfaces
                .filter_by_type(SurfaceType::BottomBridge),
        );

        let available: Polygons = shells_polys
            .iter()
            .chain(sparse_polys.iter())
            .cloned()
            .collect();

        let expanded_bridges = if bridge_polys.is_empty() {
            Vec::new()
        } else {
            let grown = expand_polys(
                &bridge_polys,
                expansion,
                JoinType::Miter,
                DEFAULT_MITER_LIMIT,
            );
            let mut merged = bridge_polys.clone();
            merged.extend(intersection(&grown, &available, ApplySafetyOffset::No));
            union_ex_polys(&merged)
        };
        let bridge_mask = expolygons_to_polygons(&expanded_bridges);
        if !bridge_mask.is_empty() {
            shells_polys = diff(&shells_polys, &bridge_mask, ApplySafetyOffset::Yes);
            sparse_polys = diff(&sparse_polys, &bridge_mask, ApplySafetyOffset::Yes);
        }

        let avail_after_bridge: Polygons = shells_polys
            .iter()
            .chain(sparse_polys.iter())
            .cloned()
            .collect();
        let expanded_bottoms = if bottom_polys.is_empty() {
            Vec::new()
        } else {
            let grown = expand_polys(
                &bottom_polys,
                expansion,
                JoinType::Miter,
                DEFAULT_MITER_LIMIT,
            );
            let mut merged = bottom_polys;
            merged.extend(intersection(
                &grown,
                &avail_after_bridge,
                ApplySafetyOffset::No,
            ));
            union_ex_polys(&merged)
        };
        let bottom_mask = expolygons_to_polygons(&expanded_bottoms);
        if !bottom_mask.is_empty() {
            shells_polys = diff(&shells_polys, &bottom_mask, ApplySafetyOffset::Yes);
            sparse_polys = diff(&sparse_polys, &bottom_mask, ApplySafetyOffset::Yes);
        }

        let avail_after_bottom: Polygons = shells_polys
            .iter()
            .chain(sparse_polys.iter())
            .cloned()
            .collect();
        let expanded_tops = if top_polys.is_empty() {
            Vec::new()
        } else {
            let grown = expand_polys(&top_polys, expansion, JoinType::Miter, DEFAULT_MITER_LIMIT);
            let mut merged = top_polys;
            merged.extend(intersection(
                &grown,
                &avail_after_bottom,
                ApplySafetyOffset::No,
            ));
            union_ex_polys(&merged)
        };
        let top_mask = expolygons_to_polygons(&expanded_tops);
        if !top_mask.is_empty() {
            shells_polys = diff(&shells_polys, &top_mask, ApplySafetyOffset::Yes);
            sparse_polys = diff(&sparse_polys, &top_mask, ApplySafetyOffset::Yes);
        }

        layerm.fill_surfaces.clear();
        layerm
            .fill_surfaces
            .append_expolygons(union_ex_polys(&shells_polys), SurfaceType::InternalSolid);
        layerm
            .fill_surfaces
            .append_expolygons(union_ex_polys(&sparse_polys), SurfaceType::Internal);
        for ex in expanded_bridges {
            let mut s = Surface::new(SurfaceType::BottomBridge, ex);
            if custom_bridge_angle > 0.0 {
                s.bridge_angle = custom_bridge_angle.to_radians();
            }
            layerm.fill_surfaces.push(s);
        }
        layerm
            .fill_surfaces
            .append_expolygons(expanded_bottoms, SurfaceType::Bottom);
        layerm
            .fill_surfaces
            .append_expolygons(expanded_tops, SurfaceType::Top);
    }

    Ok(())
}

/// `PrintObject::discover_horizontal_shells` (`PrintObject.cpp:2908-3108`).
fn discover_horizontal_shells(
    po: &mut PrintObject,
    region: &PrintRegion,
) -> Result<(), PrintError> {
    use starstar_slicer_geom::clipper_utils::ApplySafetyOffset;

    let solid_infill_every = get_int(&po.config, "solid_infill_every_layers", 0);
    let fill_density = get_float(&po.config, "fill_density", 15.0);
    let ensure_mode = get_ensure_vertical_shell_thickness(&po.config);
    let top_solid_layers = get_int(&po.config, "top_solid_layers", 3);
    let bottom_solid_layers = get_int(&po.config, "bottom_solid_layers", 3);
    let top_min_thick = get_float(&po.config, "top_solid_min_thickness", 0.0);
    let bottom_min_thick = get_float(&po.config, "bottom_solid_min_thickness", 0.0);

    let layer_count = po.layers.len();
    for i in 0..layer_count {
        if solid_infill_every > 0 && fill_density > 0.0 && (i as i64 % solid_infill_every) == 0 {
            let ty = if fill_density == 100.0 || solid_infill_every == 1 {
                SurfaceType::InternalSolid
            } else {
                SurfaceType::InternalBridge
            };
            for s in &mut po.layers[i].regions[0].fill_surfaces.surfaces {
                if s.surface_type == SurfaceType::Internal {
                    s.surface_type = ty;
                }
            }
        }

        if ensure_mode != EnsureVerticalShellThickness::Disabled {
            continue;
        }

        let print_z = po.layers[i].print_z;
        let bottom_z = po.layers[i].bottom_z;
        let solid_flow = region.flow(FlowRole::SolidInfill, po.layers[i].height, i == 0)?;
        let solid_width = solid_flow.scaled_width() as f32;

        for ty in [
            SurfaceType::Top,
            SurfaceType::Bottom,
            SurfaceType::BottomBridge,
        ] {
            let num_solid_layers = if ty == SurfaceType::Top {
                top_solid_layers
            } else {
                bottom_solid_layers
            };
            if num_solid_layers <= 0 {
                continue;
            }
            let mut solid =
                surfaces_to_polygons(&po.layers[i].regions[0].slices.filter_by_type(ty));
            solid.extend(surfaces_to_polygons(
                &po.layers[i].regions[0].fill_surfaces.filter_by_type(ty),
            ));
            if solid.is_empty() {
                continue;
            }

            let is_top = ty == SurfaceType::Top;
            let mut n = if is_top {
                i as isize - 1
            } else {
                i as isize + 1
            };
            while if is_top {
                n >= 0
                    && ((i as isize - n) < num_solid_layers as isize
                        || print_z - po.layers[n as usize].print_z < top_min_thick - EPSILON)
            } else {
                n < layer_count as isize
                    && ((n - i as isize) < num_solid_layers as isize
                        || po.layers[n as usize].bottom_z - bottom_z < bottom_min_thick - EPSILON)
            } {
                let nu = n as usize;
                let nu_height = po.layers[nu].height;
                let neighbor = &mut po.layers[nu].regions[0];
                let internal = surfaces_to_polygons(
                    &neighbor
                        .fill_surfaces
                        .filter_by_types(&[SurfaceType::Internal, SurfaceType::InternalSolid]),
                );
                let mut new_internal_solid = intersection(&solid, &internal, ApplySafetyOffset::No);
                if new_internal_solid.is_empty() {
                    if fill_density == 0.0 {
                        break;
                    }
                    n += if is_top { -1 } else { 1 };
                    continue;
                }

                let factor = if fill_density == 0.0 {
                    1.0_f32
                } else {
                    0.5_f32
                };
                let ext_flow = region.flow(FlowRole::ExternalPerimeter, nu_height, nu == 0)?;
                let margin_factor = (ext_flow.scaled_width() as f32) * factor;
                let too_narrow_1 = diff(
                    &new_internal_solid,
                    &opening_polys(
                        &new_internal_solid,
                        margin_factor,
                        margin_factor + CLIPPER_SAFETY_OFFSET,
                        JoinType::Miter,
                        5.0,
                    ),
                    ApplySafetyOffset::No,
                );
                if !too_narrow_1.is_empty() {
                    new_internal_solid =
                        diff(&new_internal_solid, &too_narrow_1, ApplySafetyOffset::No);
                    solid.clone_from(&new_internal_solid);
                }

                let too_narrow_2 = diff(
                    &new_internal_solid,
                    &opening_polys(
                        &new_internal_solid,
                        solid_width,
                        solid_width + CLIPPER_SAFETY_OFFSET,
                        JoinType::Miter,
                        5.0,
                    ),
                    ApplySafetyOffset::No,
                );
                if !too_narrow_2.is_empty() {
                    let internal_non_bridge = surfaces_to_polygons(
                        &neighbor
                            .fill_surfaces
                            .surfaces
                            .iter()
                            .filter(|s| s.is_internal() && !s.is_bridge())
                            .collect::<Vec<_>>(),
                    );
                    let grown = expand_polys(
                        &too_narrow_2,
                        solid_width,
                        JoinType::Miter,
                        DEFAULT_MITER_LIMIT,
                    );
                    new_internal_solid.extend(intersection(
                        &grown,
                        &internal_non_bridge,
                        ApplySafetyOffset::No,
                    ));
                }

                let existing_solids = surfaces_to_polygons(
                    &neighbor
                        .fill_surfaces
                        .filter_by_type(SurfaceType::InternalSolid),
                );
                new_internal_solid.extend(existing_solids);
                let internal_solid_ex = union_ex_polys(&new_internal_solid);
                let polygons_internal = expolygons_to_polygons(&internal_solid_ex);

                let internal_ex = diff_ex(
                    &surfaces_to_polygons(
                        &neighbor.fill_surfaces.filter_by_type(SurfaceType::Internal),
                    ),
                    &polygons_internal,
                    ApplySafetyOffset::Yes,
                );
                let mut total_mask = polygons_internal.clone();
                total_mask.extend(expolygons_to_polygons(&internal_ex));

                let mut preserved = Vec::new();
                for s in &neighbor.fill_surfaces.surfaces {
                    if matches!(
                        s.surface_type,
                        SurfaceType::Top | SurfaceType::Bottom | SurfaceType::BottomBridge
                    ) {
                        let clipped = diff_ex(
                            &expolygons_to_polygons(std::slice::from_ref(&s.expolygon)),
                            &total_mask,
                            ApplySafetyOffset::No,
                        );
                        for ex in clipped {
                            let mut cloned = s.clone();
                            cloned.expolygon = ex;
                            preserved.push(cloned);
                        }
                    }
                }

                neighbor.fill_surfaces.clear();
                neighbor
                    .fill_surfaces
                    .append_expolygons(internal_solid_ex, SurfaceType::InternalSolid);
                neighbor
                    .fill_surfaces
                    .append_expolygons(internal_ex, SurfaceType::Internal);
                neighbor.fill_surfaces.append(preserved);

                n += if is_top { -1 } else { 1 };
            }
        }
    }

    Ok(())
}

fn generate_sparse_infill_lines(
    po: &PrintObject,
    region: &PrintRegion,
    layer_idx: usize,
) -> Result<Vec<Line>, PrintError> {
    let fill_density = get_float(&po.config, "fill_density", 15.0);
    if fill_density <= 0.0 {
        return Ok(Vec::new());
    }
    let layer = &po.layers[layer_idx];
    let layerm = &layer.regions[0];
    let internal = layerm.fill_surfaces.filter_by_type(SurfaceType::Internal);
    if internal.is_empty() {
        return Ok(Vec::new());
    }
    let pattern = get_enum_str(&po.config, "fill_pattern")
        .and_then(InfillPattern::from_config_str)
        .unwrap_or(InfillPattern::Rectilinear);
    let default_lh = get_float(&po.config, "layer_height", 0.2);
    let spacing = f64::from(region.flow(FlowRole::Infill, default_lh, false)?.spacing());
    let angle = get_float(&po.config, "fill_angle", 45.0).to_radians() as f32;
    let base = FillBase {
        layer_id: Some(layer_idx),
        z: layer.print_z,
        spacing,
        overlap: 0.0,
        angle,
        link_max_length: 0,
        loop_clipping: 0,
        bounding_box: po.bounding_box(),
    };
    let mut filler = match pattern {
        InfillPattern::AlignedRectilinear => FillRectilinear::aligned(base),
        InfillPattern::Rectilinear => FillRectilinear::new(base),
    };
    let anchor_length = get_float_or_percent_abs(&po.config, "infill_anchor", spacing, 2.5) as f32;
    let anchor_length_max =
        get_float_or_percent_abs(&po.config, "infill_anchor_max", spacing, 12.0) as f32;
    let params = FillParams {
        density: (fill_density * 0.01) as f32,
        dont_adjust: false,
        anchor_length: anchor_length.min(anchor_length_max),
        anchor_length_max,
        ..FillParams::default()
    };

    let mut lines = Vec::new();
    for s in internal {
        filler.base.spacing = spacing;
        let polylines = filler.fill_surface(s, &params);
        for pl in polylines {
            for pair in pl.points.windows(2) {
                lines.push([pair[0], pair[1]]);
            }
        }
    }
    Ok(lines)
}

fn point_to_segment_dist2(p: Point, a: Point, b: Point) -> f64 {
    let px = f64::from(p.x);
    let py = f64::from(p.y);
    let ax = f64::from(a.x);
    let ay = f64::from(a.y);
    let bx = f64::from(b.x);
    let by = f64::from(b.y);
    let dx = bx - ax;
    let dy = by - ay;
    let len2 = dx * dx + dy * dy;
    if len2 <= 0.0 {
        let ex = px - ax;
        let ey = py - ay;
        return ex * ex + ey * ey;
    }
    let t = (((px - ax) * dx + (py - ay) * dy) / len2).clamp(0.0, 1.0);
    let proj_x = ax + t * dx;
    let proj_y = ay + t * dy;
    let ex = px - proj_x;
    let ey = py - proj_y;
    ex * ex + ey * ey
}

fn determine_bridging_angle(bridged_area: &Polygons, anchors: &[Line]) -> f64 {
    if anchors.is_empty() {
        return 0.001;
    }
    let mut counted: BTreeMap<i64, (f64, i32)> = BTreeMap::new();
    let step_thresh = scale_(2.0);
    for poly in bridged_area {
        let mut acc_dist = 0.0_f64;
        for pair in poly.points.windows(2) {
            let ax = f64::from(pair[0].x);
            let ay = f64::from(pair[0].y);
            let bx = f64::from(pair[1].x);
            let by = f64::from(pair[1].y);
            let vx = bx - ax;
            let vy = by - ay;
            let dist = (vx * vx + vy * vy).sqrt();
            acc_dist += dist;
            if acc_dist > step_thresh && dist > 0.0 {
                acc_dist = 0.0;
                let lines_count = (dist / step_thresh).ceil() as i32;
                let step_size = dist / f64::from(lines_count);
                let ux = vx / dist;
                let uy = vy / dist;
                for i in 0..lines_count {
                    let pt = Point::new(
                        (ax + ux * (f64::from(i) * step_size)) as Coord,
                        (ay + uy * (f64::from(i) * step_size)) as Coord,
                    );
                    let mut best_idx = 0_usize;
                    let mut best_d2 = f64::MAX;
                    for (idx, line) in anchors.iter().enumerate() {
                        let d2 = point_to_segment_dist2(pt, line[0], line[1]);
                        if d2 < best_d2 {
                            best_d2 = d2;
                            best_idx = idx;
                        }
                    }
                    let seg = anchors[best_idx];
                    let mut angle =
                        f64::from(seg[1].y - seg[0].y).atan2(f64::from(seg[1].x - seg[0].x));
                    if angle < 0.0 {
                        angle += std::f64::consts::PI;
                    }
                    if angle > std::f64::consts::PI {
                        angle -= std::f64::consts::PI;
                    }
                    angle += std::f64::consts::FRAC_PI_2;
                    let bucket = (angle * 10_000.0).round() as i64;
                    let entry = counted.entry(bucket).or_insert((angle, 0));
                    entry.1 += 1;
                }
            }
        }
    }
    let mut best_dir = (0.001_f64, 0_i32);
    let window = std::f64::consts::PI * 0.1;
    for &(angle_center, _) in counted.values() {
        let mut score_acc = 0_i32;
        let mut dir_acc = 0.0_f64;
        for &(ang, cnt) in counted.values() {
            if (ang - angle_center).abs() <= window {
                dir_acc += ang * f64::from(cnt);
                score_acc += cnt;
            }
        }
        if score_acc > best_dir.1 {
            best_dir = (dir_acc / f64::from(score_acc), score_acc);
        }
    }
    if best_dir.0 == 0.0 { 0.001 } else { best_dir.0 }
}

fn polygons_to_lines(polys: &[Polygon]) -> Vec<Line> {
    let mut lines = Vec::new();
    for poly in polys {
        let n = poly.points.len();
        if n < 2 {
            continue;
        }
        for i in 0..n {
            let next = if i + 1 == n { 0 } else { i + 1 };
            lines.push([poly.points[i], poly.points[next]]);
        }
    }
    lines
}

fn rotate_polys_round(polys: &mut [Polygon], angle: f64) {
    let cos_a = angle.cos();
    let sin_a = angle.sin();
    for poly in polys {
        for pt in &mut poly.points {
            let x = f64::from(pt.x);
            let y = f64::from(pt.y);
            pt.x = (cos_a * x - sin_a * y).round() as Coord;
            pt.y = (cos_a * y + sin_a * x).round() as Coord;
        }
    }
}

fn rotate_lines_round(lines: &mut [Line], angle: f64) {
    let cos_a = angle.cos();
    let sin_a = angle.sin();
    for line in lines {
        for pt in line {
            let x = f64::from(pt.x);
            let y = f64::from(pt.y);
            pt.x = (cos_a * x - sin_a * y).round() as Coord;
            pt.y = (cos_a * y + sin_a * x).round() as Coord;
        }
    }
}

fn vertical_line_polygon_intersections(polys: &[Polygon], x: Coord) -> Vec<Coord> {
    let mut ys = Vec::new();
    for poly in polys {
        let n = poly.points.len();
        if n < 2 {
            continue;
        }
        for i in 0..n {
            let p1 = poly.points[i];
            let p2 = poly.points[if i + 1 == n { 0 } else { i + 1 }];
            if (p1.x <= x && p2.x > x) || (p2.x <= x && p1.x > x) {
                let t = f64::from(x - p1.x) / f64::from(p2.x - p1.x);
                let y = (f64::from(p1.y) + t * f64::from(p2.y - p1.y)).round() as Coord;
                ys.push(y);
            }
        }
    }
    ys.sort_unstable();
    ys
}

fn vertical_line_segment_intersections(lines: &[Line], x: Coord) -> Vec<Coord> {
    let mut ys = Vec::new();
    for &[a, b] in lines {
        if a.x == b.x {
            if a.x == x {
                ys.push(a.y);
                ys.push(b.y);
            }
            continue;
        }
        let (min_x, max_x) = if a.x <= b.x { (a.x, b.x) } else { (b.x, a.x) };
        if x >= min_x && x <= max_x {
            let t = f64::from(x - a.x) / f64::from(b.x - a.x);
            let y = (f64::from(a.y) + t * f64::from(b.y - a.y)).round() as Coord;
            ys.push(y);
        }
    }
    ys.sort_unstable();
    ys
}

/// `construct_anchored_polygon` (`PrintObject.cpp:2186-2350`).
fn construct_anchored_polygon(
    mut bridged_area: Polygons,
    mut anchors: Vec<Line>,
    bridging_flow: &Flow,
    bridging_angle: f64,
) -> Polygons {
    if bridged_area.is_empty() {
        return bridged_area;
    }
    let aligning_angle = -bridging_angle + std::f64::consts::PI * 0.5;
    rotate_polys_round(&mut bridged_area, aligning_angle);
    rotate_lines_round(&mut anchors, aligning_angle);

    let mut bb_x = BoundingBox::new();
    for poly in &bridged_area {
        for &pt in &poly.points {
            bb_x.extend(pt);
        }
    }
    let spacing = bridging_flow.scaled_spacing().max(1);
    let width = bridging_flow.scaled_width();
    let n_vlines = ((bb_x.max.x - bb_x.min.x + spacing - 1) / spacing).max(1) as usize;
    let half_sp = (spacing / 2 + 1).max(1);

    let mut rects = Vec::new();
    for i in 0..n_vlines {
        let x = bb_x.min.x + (i as Coord) * spacing;
        let area_ys = vertical_line_polygon_intersections(&bridged_area, x);
        if area_ys.len() < 2 {
            continue;
        }
        let anchor_ys = vertical_line_segment_intersections(&anchors, x);
        for pair in area_ys.as_chunks::<2>().0 {
            let mut ya = pair[0];
            let mut yb = pair[1];
            if ya >= yb {
                continue;
            }
            if let Some(&below) = anchor_ys.iter().rfind(|&&ay| ay <= ya) {
                ya = below - width;
            }
            if let Some(&above) = anchor_ys.iter().find(|&&ay| ay >= yb) {
                yb = above + width;
            }
            rects.push(Polygon::new(vec![
                Point::new(x - half_sp, ya),
                Point::new(x + half_sp, ya),
                Point::new(x + half_sp, yb),
                Point::new(x - half_sp, yb),
            ]));
        }
    }

    if rects.is_empty() {
        rotate_polys_round(&mut bridged_area, -aligning_angle);
        return bridged_area;
    }

    let mut expanded = union_polys(&rects);
    rotate_polys_round(&mut expanded, -aligning_angle);
    expanded
}

struct CandidateBridge {
    original_idx: usize,
    new_polys: Polygons,
    bridge_angle: f64,
}

/// `PrintObject::bridge_over_infill` (`PrintObject.cpp:1789-2617`).
fn bridge_over_infill(po: &mut PrintObject, region: &PrintRegion) -> Result<(), PrintError> {
    use starstar_slicer_geom::clipper_utils::ApplySafetyOffset;

    let fill_density = get_float(&po.config, "fill_density", 15.0);
    if fill_density == 100.0 {
        return Ok(());
    }
    let layer_count = po.layers.len();
    if layer_count <= 1 {
        return Ok(());
    }

    let mut candidates_by_layer: Vec<Vec<CandidateBridge>> =
        (0..layer_count).map(|_| Vec::new()).collect();

    for lidx in 1..layer_count {
        let solid_flow = region.flow(FlowRole::SolidInfill, po.layers[lidx].height, false)?;
        let spacing = f64::from(solid_flow.scaled_spacing());

        let lower_region = &po.layers[lidx - 1].regions[0];
        let mut unsupported_area = expolygons_to_polygons(&lower_region.fill_expolygons);
        let mut lower_layer_solids = Vec::new();
        for s in &lower_region.fill_surfaces.surfaces {
            if s.surface_type != SurfaceType::Internal {
                lower_layer_solids.push(s.expolygon.contour.clone());
                lower_layer_solids.extend(s.expolygon.holes.iter().cloned());
            }
        }
        unsupported_area = closing_polys(
            &unsupported_area,
            SCALED_EPSILON as f32,
            JoinType::Miter,
            DEFAULT_MITER_LIMIT,
        );
        lower_layer_solids = shrink_polys(
            &lower_layer_solids,
            spacing as f32,
            JoinType::Miter,
            DEFAULT_MITER_LIMIT,
        );
        lower_layer_solids = expand_polys(
            &lower_layer_solids,
            (4.0 * spacing) as f32,
            JoinType::Miter,
            DEFAULT_MITER_LIMIT,
        );
        unsupported_area = shrink_polys(
            &unsupported_area,
            (3.0 * spacing) as f32,
            JoinType::Miter,
            DEFAULT_MITER_LIMIT,
        );
        unsupported_area = diff(
            &unsupported_area,
            &lower_layer_solids,
            ApplySafetyOffset::No,
        );
        if unsupported_area.is_empty() {
            continue;
        }

        let total_fill_area = expolygons_to_polygons(&po.layers[lidx].regions[0].fill_expolygons);
        let total_top_area = surfaces_to_polygons(
            &po.layers[lidx].regions[0]
                .fill_surfaces
                .filter_by_type(SurfaceType::Top),
        );
        let bridging_flow = region.bridging_flow(
            FlowRole::SolidInfill,
            po.layers[lidx].height,
            false,
            false,
            true,
        )?;
        let target_flow_height = f64::from(bridging_flow.height()) * 0.9;
        let bridge_bottom_z = po.layers[lidx].print_z - target_flow_height - EPSILON;
        let mut filled_on_lower_layers = Polygons::new();
        for lower_idx in (0..lidx).rev() {
            if po.layers[lower_idx].print_z < bridge_bottom_z {
                break;
            }
            for c in &candidates_by_layer[lower_idx] {
                filled_on_lower_layers.extend(c.new_polys.iter().cloned());
            }
        }
        let deep_infill_area = if filled_on_lower_layers.is_empty() {
            unsupported_area.clone()
        } else {
            diff(
                &unsupported_area,
                &filled_on_lower_layers,
                ApplySafetyOffset::No,
            )
        };
        let deep_expanded = expand_polys(
            &deep_infill_area,
            (1.5 * f64::from(bridging_flow.scaled_spacing())) as f32,
            JoinType::Miter,
            DEFAULT_MITER_LIMIT,
        );
        let internal_unsupported_area = shrink_polys(
            &deep_expanded,
            (4.5 * f64::from(bridging_flow.scaled_spacing())) as f32,
            JoinType::Miter,
            DEFAULT_MITER_LIMIT,
        );
        let boundary_anchors = polygons_to_lines(&total_fill_area);
        let mut anchors: Option<Vec<Line>> = None;
        for (s_idx, s) in po.layers[lidx].regions[0]
            .fill_surfaces
            .surfaces
            .iter()
            .enumerate()
        {
            if s.surface_type != SurfaceType::InternalSolid {
                continue;
            }
            let s_polys = expolygons_to_polygons(std::slice::from_ref(&s.expolygon));
            let unsupported = intersection(&s_polys, &unsupported_area, ApplySafetyOffset::No);
            let unsupported_total_area: f64 = unsupported.iter().map(|p| p.area().abs()).sum();
            let s_total_area: f64 = s_polys.iter().map(|p| p.area().abs()).sum();
            let partially_supported = unsupported_total_area < s_total_area - EPSILON;
            if !unsupported.is_empty()
                && (!partially_supported || unsupported_total_area > 9.0 * spacing * spacing)
            {
                let mut worth_bridging = intersection(
                    &s_polys,
                    &expand_polys(
                        &unsupported,
                        (4.0 * spacing) as f32,
                        JoinType::Miter,
                        DEFAULT_MITER_LIMIT,
                    ),
                    ApplySafetyOffset::No,
                );
                let leftovers = diff(
                    &s_polys,
                    &expand_polys(
                        &worth_bridging,
                        spacing as f32,
                        JoinType::Miter,
                        DEFAULT_MITER_LIMIT,
                    ),
                    ApplySafetyOffset::No,
                );
                for p in leftovers {
                    let a = p.area().abs();
                    if a < spacing * scale_(12.0) && a > spacing * spacing {
                        worth_bridging.push(p);
                    }
                }
                worth_bridging = intersection(
                    &closing_polys(
                        &worth_bridging,
                        SCALED_EPSILON as f32,
                        JoinType::Miter,
                        DEFAULT_MITER_LIMIT,
                    ),
                    &s_polys,
                    ApplySafetyOffset::No,
                );
                if !filled_on_lower_layers.is_empty() {
                    worth_bridging =
                        intersection(&worth_bridging, &deep_expanded, ApplySafetyOffset::No);
                    worth_bridging.retain(|p| {
                        !intersection(
                            std::slice::from_ref(p),
                            &internal_unsupported_area,
                            ApplySafetyOffset::No,
                        )
                        .is_empty()
                    });
                }
                if worth_bridging.is_empty() {
                    continue;
                }

                let anchor_lines = if let Some(lines) = &anchors {
                    lines
                } else {
                    let mut generated = generate_sparse_infill_lines(po, region, lidx - 1)?;
                    generated.extend(boundary_anchors.iter().copied());
                    anchors = Some(generated);
                    anchors.as_ref().unwrap()
                };
                let bridge_angle = determine_bridging_angle(&worth_bridging, anchor_lines);
                let mut bridging_area = construct_anchored_polygon(
                    worth_bridging,
                    anchor_lines.clone(),
                    &bridging_flow,
                    bridge_angle,
                );
                bridging_area = opening_polys(
                    &bridging_area,
                    spacing as f32,
                    spacing as f32,
                    JoinType::Miter,
                    DEFAULT_MITER_LIMIT,
                );
                bridging_area = closing_polys(
                    &bridging_area,
                    spacing as f32,
                    JoinType::Miter,
                    DEFAULT_MITER_LIMIT,
                );
                bridging_area =
                    intersection(&bridging_area, &total_fill_area, ApplySafetyOffset::No);
                bridging_area = diff(&bridging_area, &total_top_area, ApplySafetyOffset::No);
                if bridging_area.is_empty() {
                    continue;
                }
                candidates_by_layer[lidx].push(CandidateBridge {
                    original_idx: s_idx,
                    new_polys: bridging_area,
                    bridge_angle,
                });
            }
        }
    }

    for lidx in 0..layer_count {
        let has_here = !candidates_by_layer[lidx].is_empty();
        let has_above = lidx + 1 < layer_count && !candidates_by_layer[lidx + 1].is_empty();
        if !has_here && !has_above {
            continue;
        }

        let cut_from_infill: Polygons = candidates_by_layer[lidx]
            .iter()
            .flat_map(|c| c.new_polys.iter().cloned())
            .collect();

        let mut additional_ensuring_areas = Polygons::new();
        if has_above {
            let above_spacing = region
                .flow(FlowRole::SolidInfill, po.layers[lidx + 1].height, false)?
                .scaled_spacing() as f32;
            for c in &candidates_by_layer[lidx + 1] {
                let shrunk = shrink_polys(
                    &c.new_polys,
                    above_spacing,
                    JoinType::Miter,
                    DEFAULT_MITER_LIMIT,
                );
                additional_ensuring_areas.extend(diff(
                    &c.new_polys,
                    &shrunk,
                    ApplySafetyOffset::No,
                ));
            }
        }

        let solid_spacing_here = region
            .flow(FlowRole::SolidInfill, po.layers[lidx].height, lidx == 0)?
            .scaled_spacing() as f32;

        let layerm = &mut po.layers[lidx].regions[0];
        let all_fill_polys = expolygons_to_polygons(
            &layerm
                .fill_surfaces
                .surfaces
                .iter()
                .map(|s| s.expolygon.clone())
                .collect::<Vec<_>>(),
        );
        let near_perimeters_base = expolygons_to_polygons(&union_safety_offset_ex(&all_fill_polys));
        let near_perimeters = diff(
            &near_perimeters_base,
            &shrink_polys(
                &near_perimeters_base,
                solid_spacing_here,
                JoinType::Miter,
                DEFAULT_MITER_LIMIT,
            ),
            ApplySafetyOffset::No,
        );
        let additional_ensuring = intersection(
            &additional_ensuring_areas,
            &near_perimeters,
            ApplySafetyOffset::No,
        );

        let mut new_surfaces = Vec::new();
        let internal_polys =
            surfaces_to_polygons(&layerm.fill_surfaces.filter_by_type(SurfaceType::Internal));
        let mut new_internal = diff_ex(&internal_polys, &cut_from_infill, ApplySafetyOffset::No);
        if !additional_ensuring.is_empty() {
            new_internal = diff_ex(
                &expolygons_to_polygons(&new_internal),
                &additional_ensuring,
                ApplySafetyOffset::No,
            );
        }
        for ex in new_internal {
            new_surfaces.push(Surface::new(SurfaceType::Internal, ex));
        }

        for c in &candidates_by_layer[lidx] {
            if let Some(orig) = layerm.fill_surfaces.surfaces.get(c.original_idx) {
                for ex in union_ex_polys(&c.new_polys) {
                    let mut tmp = orig.clone();
                    tmp.surface_type = SurfaceType::InternalBridge;
                    tmp.bridge_angle = c.bridge_angle;
                    tmp.expolygon = ex;
                    new_surfaces.push(tmp);
                }
            }
        }

        let mut new_internal_solids_polys = surfaces_to_polygons(
            &layerm
                .fill_surfaces
                .filter_by_type(SurfaceType::InternalSolid),
        );
        new_internal_solids_polys.extend(additional_ensuring);
        let clipped_solids = diff_ex(
            &new_internal_solids_polys,
            &cut_from_infill,
            ApplySafetyOffset::Yes,
        );
        for ex in union_safety_offset_ex(&expolygons_to_polygons(&clipped_solids)) {
            if ex.area() > 1.0 {
                new_surfaces.push(Surface::new(SurfaceType::InternalSolid, ex));
            }
        }

        layerm
            .fill_surfaces
            .remove_types(&[SurfaceType::InternalSolid, SurfaceType::Internal]);
        layerm.fill_surfaces.append(new_surfaces);
    }

    Ok(())
}

/// `PrepareInfill::separate_infill_above_bridges` (`InfillAboveBridges.cpp:1-39`).
fn separate_infill_above_bridges(po: &mut PrintObject) {
    use starstar_slicer_geom::clipper_utils::ApplySafetyOffset;

    let over_bridge_speed = get_float_or_percent_abs(&po.config, "over_bridge_speed", 100.0, 0.0);
    if over_bridge_speed <= 0.0 || po.layers.len() <= 1 {
        return;
    }

    let expand_offset = 1.0_f64;
    for lidx in 1..po.layers.len() {
        let prev_bridges = surfaces_to_polygons(
            &po.layers[lidx - 1].regions[0]
                .fill_surfaces
                .filter_by_type(SurfaceType::BottomBridge),
        );
        if prev_bridges.is_empty() {
            continue;
        }
        let marker = expand_polys(
            &prev_bridges,
            scale_(expand_offset) as f32,
            JoinType::Miter,
            DEFAULT_MITER_LIMIT,
        );
        let layerm = &mut po.layers[lidx].regions[0];
        let solids = surfaces_to_polygons(
            &layerm
                .fill_surfaces
                .filter_by_type(SurfaceType::InternalSolid),
        );
        if solids.is_empty() {
            continue;
        }
        let inter = intersection_ex(&solids, &marker, ApplySafetyOffset::No);
        if inter.is_empty() {
            continue;
        }
        let clipped = diff_ex(&solids, &marker, ApplySafetyOffset::Yes);
        layerm.fill_surfaces.remove_type(SurfaceType::InternalSolid);
        layerm
            .fill_surfaces
            .append_expolygons(clipped, SurfaceType::InternalSolid);
        layerm
            .fill_surfaces
            .append_expolygons(inter, SurfaceType::SolidOverBridge);
    }
}

/// Full `posPrepareInfill` pipeline (`PrintObject::prepare_infill`).
///
/// # Errors
///
/// Returns [`PrintError`] if flow computation fails.
pub fn prepare_infill(po: &mut PrintObject) -> Result<(), PrintError> {
    for layer in &mut po.layers {
        let layerm = &mut layer.regions[0];
        if !layerm.raw_slices.is_empty() {
            layerm.slices.surfaces = layerm
                .raw_slices
                .iter()
                .cloned()
                .map(|ex| Surface::new(SurfaceType::Internal, ex))
                .collect();
        }
    }
    let region = PrintRegion::new(0, po.config.clone());
    detect_surfaces_type(po, &region)?;
    prepare_fill_surfaces(po);
    discover_vertical_shells(po, &region)?;
    process_external_surfaces(po, &region)?;
    discover_horizontal_shells(po, &region)?;
    bridge_over_infill(po, &region)?;
    separate_infill_above_bridges(po);
    Ok(())
}

#[derive(Debug, Clone)]
struct SurfaceFillParams {
    extruder: usize,
    pattern: InfillPattern,
    spacing: f64,
    angle: f32,
    bridge: bool,
    bridge_angle: f32,
    density: f32,
    anchor_length: f32,
    anchor_length_max: f32,
    flow: Flow,
    extrusion_role: ExtrusionRole,
}

impl PartialEq for SurfaceFillParams {
    fn eq(&self, other: &Self) -> bool {
        self.extruder == other.extruder
            && self.pattern == other.pattern
            && self.spacing == other.spacing
            && self.angle == other.angle
            && self.bridge == other.bridge
            && self.density == other.density
            && self.anchor_length == other.anchor_length
            && self.anchor_length_max == other.anchor_length_max
            && self.flow == other.flow
            && self.extrusion_role == other.extrusion_role
    }
}

impl Eq for SurfaceFillParams {}

impl PartialOrd for SurfaceFillParams {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for SurfaceFillParams {
    fn cmp(&self, other: &Self) -> Ordering {
        // Decreasing bridge_angle first so bridges are processed with priority.
        other
            .bridge_angle
            .total_cmp(&self.bridge_angle)
            .then_with(|| self.extruder.cmp(&other.extruder))
            .then_with(|| (self.pattern as u8).cmp(&(other.pattern as u8)))
            .then_with(|| self.spacing.total_cmp(&other.spacing))
            .then_with(|| self.angle.total_cmp(&other.angle))
            .then_with(|| self.density.total_cmp(&other.density))
            .then_with(|| self.anchor_length.total_cmp(&other.anchor_length))
            .then_with(|| self.anchor_length_max.total_cmp(&other.anchor_length_max))
            .then_with(|| self.flow.width().total_cmp(&other.flow.width()))
            .then_with(|| self.flow.height().total_cmp(&other.flow.height()))
            .then_with(|| {
                self.flow
                    .nozzle_diameter()
                    .total_cmp(&other.flow.nozzle_diameter())
            })
            .then_with(|| self.bridge.cmp(&other.bridge))
            .then_with(|| (self.extrusion_role as u8).cmp(&(other.extrusion_role as u8)))
    }
}

struct SurfaceFill {
    surface: Surface,
    expolygons: ExPolygons,
    params: SurfaceFillParams,
}

fn build_surface_fill_params(
    config: &FlatConfig,
    region: &PrintRegion,
    layer: &Layer,
    surface: &Surface,
) -> Result<Option<SurfaceFillParams>, PrintError> {
    let flow_role = if surface.is_top() {
        FlowRole::TopSolidInfill
    } else if surface.is_solid() {
        FlowRole::SolidInfill
    } else {
        FlowRole::Infill
    };
    let is_bridge = layer.id > 0 && surface.is_bridge();
    let extruder = region.extruder(flow_role);
    let mut pattern = get_enum_str(config, "fill_pattern")
        .and_then(InfillPattern::from_config_str)
        .unwrap_or(InfillPattern::Rectilinear);
    let mut density = get_float(config, "fill_density", 15.0) as f32;

    if surface.is_solid() {
        density = 100.0;
        pattern = if surface.is_external() && !is_bridge {
            let key = if surface.is_top() {
                "top_fill_pattern"
            } else {
                "bottom_fill_pattern"
            };
            get_enum_str(config, key)
                .and_then(InfillPattern::from_config_str)
                .unwrap_or(InfillPattern::Rectilinear)
        } else {
            InfillPattern::Rectilinear
        };
    } else if density <= 0.0 {
        return Ok(None);
    }

    let extrusion_role = if is_bridge {
        ExtrusionRole::BridgeInfill
    } else if surface.is_solid() {
        if surface.is_top() {
            ExtrusionRole::TopSolidInfill
        } else {
            ExtrusionRole::SolidInfill
        }
    } else {
        ExtrusionRole::InternalInfill
    };

    let thick_bridges = get_bool(config, "thick_bridges", false);
    let bridge = is_bridge || pattern.use_bridge_flow();
    let thickness = if surface.thickness == -1.0 {
        layer.height
    } else {
        surface.thickness
    };
    let flow = if bridge {
        region.bridging_flow(
            flow_role,
            layer.height,
            layer.id == 0,
            thick_bridges,
            surface.is_bridge() && !surface.is_external(),
        )?
    } else {
        region.flow(flow_role, thickness, layer.id == 0)?
    };

    let default_lh = get_float(config, "layer_height", 0.2);
    let (spacing, anchor_length, anchor_length_max) = if surface.is_solid() || is_bridge {
        (f64::from(flow.spacing()), 1000.0_f32, 1000.0_f32)
    } else {
        let sp = f64::from(region.flow(FlowRole::Infill, default_lh, false)?.spacing());
        let al = get_float_or_percent_abs(config, "infill_anchor", sp, 2.5) as f32;
        let al_max = get_float_or_percent_abs(config, "infill_anchor_max", sp, 12.0) as f32;
        (sp, al.min(al_max), al_max)
    };

    let angle = get_float(config, "fill_angle", 45.0).to_radians() as f32;

    Ok(Some(SurfaceFillParams {
        extruder,
        pattern,
        spacing,
        angle,
        bridge,
        bridge_angle: surface.bridge_angle as f32,
        density,
        anchor_length,
        anchor_length_max,
        flow,
        extrusion_role,
    }))
}

fn group_fills(
    config: &FlatConfig,
    region: &PrintRegion,
    layer: &Layer,
) -> Result<Vec<SurfaceFill>, PrintError> {
    use starstar_slicer_geom::clipper_utils::ApplySafetyOffset;

    let layerm = &layer.regions[0];
    let mut grouped: BTreeMap<SurfaceFillParams, SurfaceFill> = BTreeMap::new();
    for surface in &layerm.fill_surfaces.surfaces {
        if surface.surface_type == SurfaceType::InternalVoid {
            continue;
        }
        let Some(params) = build_surface_fill_params(config, region, layer, surface)? else {
            continue;
        };
        grouped
            .entry(params.clone())
            .and_modify(|fill| fill.expolygons.push(surface.expolygon.clone()))
            .or_insert_with(|| SurfaceFill {
                surface: surface.clone(),
                expolygons: vec![surface.expolygon.clone()],
                params,
            });
    }

    let mut surface_fills: Vec<SurfaceFill> = grouped.into_values().collect();
    let n_fills = surface_fills.len();
    let mut all_polygons: Polygons = Vec::new();
    for (idx, fill) in surface_fills.iter_mut().enumerate() {
        if fill.expolygons.is_empty() {
            continue;
        }
        if fill.expolygons.len() > 1 || !all_polygons.is_empty() {
            let polys = expolygons_to_polygons(&fill.expolygons);
            fill.expolygons = if all_polygons.is_empty() {
                union_safety_offset_ex(&polys)
            } else {
                diff_ex(&polys, &all_polygons, ApplySafetyOffset::Yes)
            };
            all_polygons.extend(polys);
        } else if idx + 1 < n_fills {
            all_polygons.extend(expolygons_to_polygons(&fill.expolygons));
        }
    }

    Ok(surface_fills)
}

fn polylines_to_extrusion_entities(
    polylines: Polylines,
    attrs: ExtrusionAttributes,
    can_reverse: bool,
) -> Vec<ExtrusionEntity> {
    let _ = can_reverse;
    polylines
        .into_iter()
        .filter(|pl| pl.points.len() >= 2)
        .map(|pl| ExtrusionEntity::Path(ExtrusionPath::new(pl, attrs)))
        .collect()
}

/// Full `posInfill` pipeline (`PrintObject::infill` + `Layer::make_fills`).
///
/// # Errors
///
/// Returns [`PrintError`] if flow calculation fails.
pub fn make_fills(po: &mut PrintObject) -> Result<(), PrintError> {
    let region = PrintRegion::new(0, po.config.clone());
    let bbox = po.bounding_box();
    let resolution = get_float(&po.config, "gcode_resolution", 0.0125);
    let prefer_clockwise = get_bool(&po.config, "prefer_clockwise_movements", false);

    for layer_idx in 0..po.layers.len() {
        let layer = &mut po.layers[layer_idx];
        layer.regions[0].fills.clear();

        let surface_fills = group_fills(&po.config, &region, layer)?;
        for mut surface_fill in surface_fills {
            let base = FillBase {
                layer_id: Some(layer_idx),
                z: layer.print_z,
                spacing: surface_fill.params.spacing,
                overlap: 0.0,
                angle: surface_fill.params.angle,
                link_max_length: if !surface_fill.params.bridge
                    && surface_fill.params.density > 80.0
                {
                    scale_(3.0 * surface_fill.params.spacing) as Coord
                } else {
                    0
                },
                loop_clipping: 0,
                bounding_box: bbox,
            };
            let mut filler = match surface_fill.params.pattern {
                InfillPattern::AlignedRectilinear => FillRectilinear::aligned(base),
                InfillPattern::Rectilinear => FillRectilinear::new(base),
            };
            let using_internal_flow =
                !surface_fill.surface.is_solid() && !surface_fill.params.bridge;
            let params = FillParams {
                density: 0.01 * surface_fill.params.density,
                dont_adjust: false,
                anchor_length: surface_fill.params.anchor_length,
                anchor_length_max: surface_fill.params.anchor_length_max,
                resolution,
                layer_height: layer.height,
                prefer_clockwise_movements: prefer_clockwise,
                ..FillParams::default()
            };

            let expolygons = std::mem::take(&mut surface_fill.expolygons);
            for expoly in expolygons {
                filler.base.spacing = surface_fill.params.spacing;
                surface_fill.surface.expolygon = expoly;
                let polylines = filler.fill_surface(&surface_fill.surface, &params);
                if polylines.is_empty() {
                    continue;
                }
                let (flow_mm3_per_mm, flow_width) = if using_internal_flow {
                    (
                        surface_fill.params.flow.mm3_per_mm()?,
                        surface_fill.params.flow.width(),
                    )
                } else {
                    let new_flow = surface_fill
                        .params
                        .flow
                        .with_spacing(filler.base.spacing as f32)?;
                    (new_flow.mm3_per_mm()?, new_flow.width())
                };

                let mut eec = ExtrusionEntityCollection::new();
                eec.no_sort = surface_fill.params.pattern.no_sort();
                let attrs = ExtrusionAttributes {
                    role: surface_fill.params.extrusion_role,
                    mm3_per_mm: flow_mm3_per_mm,
                    width: flow_width,
                    height: surface_fill.params.flow.height(),
                };
                eec.entities = polylines_to_extrusion_entities(polylines, attrs, !prefer_clockwise);
                if !eec.is_empty() {
                    layer.regions[0]
                        .fills
                        .push(ExtrusionEntity::Collection(eec));
                }
            }
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use starstar_slicer_config::flat::FlatConfig;
    use starstar_slicer_geom::{Polygon, Polyline};
    use starstar_slicer_mesh::{IndexedTriangleSet, TriangleMesh};

    fn make_box_mesh(sx: f32, sy: f32, sz: f32) -> TriangleMesh {
        let vertices = vec![
            [0.0, 0.0, 0.0],
            [sx, 0.0, 0.0],
            [sx, sy, 0.0],
            [0.0, sy, 0.0],
            [0.0, 0.0, sz],
            [sx, 0.0, sz],
            [sx, sy, sz],
            [0.0, sy, sz],
        ];
        let indices = vec![
            [0, 2, 1],
            [0, 3, 2],
            [4, 5, 6],
            [4, 6, 7],
            [0, 1, 5],
            [0, 5, 4],
            [1, 2, 6],
            [1, 6, 5],
            [2, 3, 7],
            [2, 7, 6],
            [3, 0, 4],
            [3, 4, 7],
        ];
        TriangleMesh::from_its(IndexedTriangleSet { vertices, indices })
    }

    fn base_config() -> FlatConfig {
        FlatConfig::from_ini(
            "\
layer_height = 0.2
first_layer_height = 0.2
nozzle_diameter = 0.4
perimeters = 2
top_solid_layers = 3
bottom_solid_layers = 3
fill_density = 15%
fill_pattern = rectilinear
top_fill_pattern = rectilinear
bottom_fill_pattern = rectilinear
fill_angle = 45
ensure_vertical_shell_thickness = enabled
",
        )
        .expect("valid base config")
    }

    #[test]
    fn box_infill_classifies_bottom_internal_bridge_solid_and_top() {
        let mesh = make_box_mesh(20.0, 20.0, 4.0);
        let mut po = PrintObject::new(0, "box", mesh, base_config(), None);
        po.infill().expect("infill succeeds");
        assert_eq!(po.layers.len(), 20);

        let roles_at = |idx: usize| -> Vec<ExtrusionRole> {
            po.layers[idx].regions[0]
                .fills
                .entities
                .iter()
                .filter_map(|e| match e {
                    ExtrusionEntity::Collection(c) => {
                        c.entities.first().and_then(|inner| match inner {
                            ExtrusionEntity::Path(p) => Some(p.attrs.role),
                            _ => None,
                        })
                    }
                    _ => None,
                })
                .collect()
        };

        assert_eq!(roles_at(0), vec![ExtrusionRole::SolidInfill]);
        assert_eq!(roles_at(2), vec![ExtrusionRole::SolidInfill]);
        assert_eq!(roles_at(5), vec![ExtrusionRole::InternalInfill]);
        assert_eq!(roles_at(17), vec![ExtrusionRole::BridgeInfill]);
        assert_eq!(roles_at(18), vec![ExtrusionRole::SolidInfill]);
        assert_eq!(roles_at(19), vec![ExtrusionRole::TopSolidInfill]);
    }

    #[test]
    fn zero_fill_and_zero_shells_produce_no_fills() {
        let mut cfg = base_config();
        let overrides = BTreeMap::from([
            ("fill_density".to_string(), "0%".to_string()),
            ("top_solid_layers".to_string(), "0".to_string()),
            ("bottom_solid_layers".to_string(), "0".to_string()),
        ]);
        cfg.apply_overrides(&overrides).expect("apply overrides");
        let mesh = make_box_mesh(20.0, 20.0, 4.0);
        let mut po = PrintObject::new(0, "box", mesh, cfg, None);
        po.infill().expect("infill succeeds");
        for layer in &po.layers {
            assert!(layer.regions[0].fills.is_empty());
        }
    }

    #[test]
    fn rectilinear_with_hole_and_dont_connect_produces_paths() {
        let contour = Polygon::new(vec![
            Point::new_scale(0.0, 0.0),
            Point::new_scale(20.0, 0.0),
            Point::new_scale(20.0, 20.0),
            Point::new_scale(0.0, 20.0),
        ]);
        let hole = Polygon::new(vec![
            Point::new_scale(6.0, 6.0),
            Point::new_scale(6.0, 14.0),
            Point::new_scale(14.0, 14.0),
            Point::new_scale(14.0, 6.0),
        ]);
        let surface = Surface::new(
            SurfaceType::Internal,
            ExPolygon {
                contour,
                holes: vec![hole],
            },
        );
        let base = FillBase {
            layer_id: Some(1),
            z: 0.4,
            spacing: 0.45,
            overlap: 0.0,
            angle: 0.0,
            link_max_length: 0,
            loop_clipping: 0,
            bounding_box: surface.expolygon.bounding_box(),
        };
        let mut filler = FillRectilinear::new(base);
        let params = FillParams {
            density: 0.25,
            anchor_length_max: 0.0,
            dont_adjust: false,
            ..FillParams::default()
        };
        let paths: Vec<Polyline> = filler.fill_surface(&surface, &params);
        assert!(paths.len() > 2);
    }
}
