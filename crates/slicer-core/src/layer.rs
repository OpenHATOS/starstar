//! Layers, layer regions, and inter-layer Z overlap graph.
//!
//! Translated from `src/libslic3r/{Layer,LayerRegion}.{hpp,cpp}` of
//! `PrusaSlicer` `version_2.9.7`.
//! Copyright (C) Prusa Research 2016 - 2023 Vojtěch Bubník et al.
//! Copyright (C) Slic3r 2011 - 2015 Alessandro Ranellucci et al.
//! (`AGPL-3.0-only`).

use starstar_slicer_geom::clipper_utils::{ApplySafetyOffset, intersection_ex};
use starstar_slicer_geom::{BoundingBox, ExPolygon, Polygons};

use crate::extrusion::ExtrusionEntityCollection;
use crate::surface::SurfaceCollection;

/// A region slice on one [`Layer`] (`LayerRegion`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LayerRegion {
    pub region_id: usize,
    pub slices: SurfaceCollection,
    pub fill_surfaces: SurfaceCollection,
    pub fill_expolygons: Vec<ExPolygon>,
    pub perimeters: ExtrusionEntityCollection,
    pub fills: ExtrusionEntityCollection,
    pub thin_fills: ExtrusionEntityCollection,
    pub raw_slices: Vec<ExPolygon>,
}

impl LayerRegion {
    #[must_use]
    pub fn new(region_id: usize) -> Self {
        Self {
            region_id,
            ..Self::default()
        }
    }
}

/// Weighted edge in the layer up/down overlap graph (`LayerSlice::Links`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LayerSliceLink {
    pub slice_idx: usize,
    pub area: f64,
}

/// Per-island metadata and vertical overlap links (`LayerSlice`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LayerSlice {
    pub bbox: BoundingBox,
    pub overlaps_above: Vec<LayerSliceLink>,
    pub overlaps_below: Vec<LayerSliceLink>,
}

/// One horizontal slice layer of a [`crate::PrintObject`] (`Layer`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Layer {
    pub id: usize,
    pub height: f64,
    pub print_z: f64,
    pub slice_z: f64,
    pub bottom_z: f64,
    pub lslices: Vec<ExPolygon>,
    pub lslices_ex: Vec<LayerSlice>,
    pub regions: Vec<LayerRegion>,
}

fn bboxes_overlap(a: &BoundingBox, b: &BoundingBox) -> bool {
    a.defined()
        && b.defined()
        && a.max.x >= b.min.x
        && b.max.x >= a.min.x
        && a.max.y >= b.min.y
        && b.max.y >= a.min.y
}

fn expolygon_polygons(ex: &ExPolygon) -> Polygons {
    let mut out = Vec::with_capacity(1 + ex.holes.len());
    out.push(ex.contour.clone());
    out.extend(ex.holes.iter().cloned());
    out
}

impl Layer {
    /// Creates an empty [`Layer`].
    #[must_use]
    pub fn new(id: usize, height: f64, print_z: f64, slice_z: f64) -> Self {
        Self {
            id,
            height,
            print_z,
            slice_z,
            bottom_z: print_z - height,
            lslices: Vec::new(),
            lslices_ex: Vec::new(),
            regions: Vec::new(),
        }
    }

    /// Populates `lslices_ex` bounding boxes from `lslices`.
    pub fn rebuild_slice_bboxes(&mut self) {
        self.lslices_ex.clear();
        self.lslices_ex.reserve(self.lslices.len());
        for ex in &self.lslices {
            self.lslices_ex.push(LayerSlice {
                bbox: BoundingBox::from_points(&ex.contour.points),
                overlaps_above: Vec::new(),
                overlaps_below: Vec::new(),
            });
        }
    }

    /// Links overlapping islands between `lower` and `upper` (`Layer::build_up_down_graph`).
    pub fn build_up_down_graph(lower: &mut Self, upper: &mut Self) {
        for (i_lower, lower_ex) in lower.lslices.iter().enumerate() {
            let lower_bbox = lower.lslices_ex[i_lower].bbox;
            let lower_polys = expolygon_polygons(lower_ex);
            for (i_upper, upper_ex) in upper.lslices.iter().enumerate() {
                let upper_bbox = upper.lslices_ex[i_upper].bbox;
                if !bboxes_overlap(&lower_bbox, &upper_bbox) {
                    continue;
                }
                let upper_polys = expolygon_polygons(upper_ex);
                let inter = intersection_ex(&lower_polys, &upper_polys, ApplySafetyOffset::No);
                let area: f64 = inter.iter().map(ExPolygon::area).sum();
                if area > 0.0 {
                    lower.lslices_ex[i_lower]
                        .overlaps_above
                        .push(LayerSliceLink {
                            slice_idx: i_upper,
                            area,
                        });
                    upper.lslices_ex[i_upper]
                        .overlaps_below
                        .push(LayerSliceLink {
                            slice_idx: i_lower,
                            area,
                        });
                }
            }
        }
    }
}
