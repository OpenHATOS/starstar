// Ported from PrusaSlicer 2.9.7 `src/libslic3r/GCode/ExtrusionOrder.hpp` and
// `src/libslic3r/GCode/ExtrusionOrder.cpp`.
//
// Copyright (c) Prusa Research a.s. / Slic3r contributors — AGPLv3.

use starstar_slicer_geom::Point;

use crate::seam_rear::{find_rear_seam_index, rotate_polygon_to_seam};
use crate::shortest_path::{chain_polygons, chain_polylines};

/// Role of an ordered extrusion path within a layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExtrusionKind {
    InternalPerimeter,
    ExternalPerimeter,
    Infill,
}

/// An ordered extrusion path ready for G-code emission.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrderedPath {
    pub kind: ExtrusionKind,
    pub points: Vec<Point>,
}

/// Orders a single-object layer's perimeters and infill polylines.
///
/// - Perimeters are ordered inner-to-outer when `external_perimeters_first` is `false`,
///   or outer-to-inner when `true`, with each loop rotated to its rear seam.
/// - Infill polylines are chained via `shortest_path::chain_polylines` starting from the
///   last perimeter endpoint (or `start_near`).
#[must_use]
pub fn order_layer_extrusions(
    perimeters: &[Vec<Point>],
    infill: &[Vec<Point>],
    external_perimeters_first: bool,
    start_near: Option<Point>,
) -> Vec<OrderedPath> {
    let mut out = Vec::with_capacity(perimeters.len() + infill.len());
    let mut cursor = start_near;

    if !perimeters.is_empty() {
        let mut indices = chain_polygons(perimeters, cursor);
        if external_perimeters_first {
            // In single-object layers, index 0 is outermost; ensure it comes first if requested.
            if let Some(pos) = indices.iter().position(|&idx| idx == 0) {
                indices.remove(pos);
                indices.insert(0, 0);
            }
        } else if let Some(pos) = indices.iter().position(|&idx| idx == 0)
            && indices.len() > 1
        {
            indices.remove(pos);
            indices.push(0);
        }

        for idx in indices {
            let poly = &perimeters[idx];
            if poly.is_empty() {
                continue;
            }
            let seam = find_rear_seam_index(poly);
            let rotated = rotate_polygon_to_seam(poly, seam);
            cursor = rotated.last().copied();
            let kind = if idx == 0 {
                ExtrusionKind::ExternalPerimeter
            } else {
                ExtrusionKind::InternalPerimeter
            };
            out.push(OrderedPath {
                kind,
                points: rotated,
            });
        }
    }

    if !infill.is_empty() {
        let chained = chain_polylines(infill, cursor);
        for (idx, rev) in chained {
            let mut pts = infill[idx].clone();
            if rev {
                pts.reverse();
            }
            out.push(OrderedPath {
                kind: ExtrusionKind::Infill,
                points: pts,
            });
        }
    }

    out
}
