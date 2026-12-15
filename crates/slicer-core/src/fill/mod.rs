//! Infill pattern types, base parameters, and direction/spacing helpers.
//!
//! Translated from `src/libslic3r/Fill/FillBase.{hpp,cpp}` and
//! `src/libslic3r/Point.hpp` of `PrusaSlicer` `version_2.9.7`.
//! Copyright (C) Prusa Research 2016 - 2023 Vojtěch Bubník et al.
//! Copyright (C) `SuperSlicer` 2018 - 2019 Remi Durand
//! Copyright (C) Slic3r 2011 - 2015 Alessandro Ranellucci et al.
//! (`AGPL-3.0-only`).

pub mod rectilinear;

use starstar_slicer_geom::{BoundingBox, Coord, Coordf, Point, scale_};

use crate::surface::Surface;

/// Scaled epsilon matching `PrusaSlicer` `SCALED_EPSILON = scale_(EPSILON)`.
pub const SCALED_EPSILON: Coord = 100;

/// Supported infill patterns (`InfillPattern` in `PrintConfig.hpp`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum InfillPattern {
    Rectilinear,
    AlignedRectilinear,
}

impl InfillPattern {
    /// Parses a config string into an [`InfillPattern`] (case-insensitive).
    #[must_use]
    pub fn from_config_str(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "rectilinear" => Some(Self::Rectilinear),
            "alignedrectilinear" | "aligned_rectilinear" => Some(Self::AlignedRectilinear),
            _ => None,
        }
    }

    /// Whether this pattern uses bridging flow (`Fill::use_bridge_flow`).
    #[must_use]
    pub const fn use_bridge_flow(self) -> bool {
        match self {
            Self::Rectilinear | Self::AlignedRectilinear => false,
        }
    }

    /// Whether this pattern is self-crossing (`Fill::is_self_crossing`).
    #[must_use]
    pub const fn is_self_crossing(self) -> bool {
        match self {
            Self::Rectilinear | Self::AlignedRectilinear => false,
        }
    }

    /// Whether generated paths should not be reordered (`Fill::no_sort`).
    #[must_use]
    pub const fn no_sort(self) -> bool {
        match self {
            Self::Rectilinear | Self::AlignedRectilinear => false,
        }
    }
}

/// Parameters passed to `Fill::fill_surface` (`FillParams` in `FillBase.hpp:56-91`).
#[derive(Debug, Clone, Copy, PartialEq)]
#[allow(clippy::struct_excessive_bools)]
pub struct FillParams {
    /// Fill density, fraction in `0.0..=1.0`.
    pub density: f32,
    /// Length of an infill anchor along the perimeter (mm).
    pub anchor_length: f32,
    /// Maximum length of an infill anchor along the perimeter (mm).
    pub anchor_length_max: f32,
    /// G-code resolution (mm).
    pub resolution: f64,
    /// Don't adjust spacing to fill the space evenly.
    pub dont_adjust: bool,
    /// Monotonic infill (strictly left to right).
    pub monotonic: bool,
    /// For Honeycomb: complete each loop.
    pub complete: bool,
    /// Use Arachne for Concentric infill.
    pub use_arachne: bool,
    /// Layer height (mm).
    pub layer_height: f64,
    /// Prefer clockwise movements for closed loops.
    pub prefer_clockwise_movements: bool,
}

impl Default for FillParams {
    fn default() -> Self {
        Self {
            density: 0.0,
            anchor_length: 1000.0,
            anchor_length_max: 1000.0,
            resolution: 0.0125,
            dont_adjust: true,
            monotonic: false,
            complete: false,
            use_arachne: false,
            layer_height: 0.0,
            prefer_clockwise_movements: false,
        }
    }
}

impl FillParams {
    /// `FillParams::full_infill()`.
    #[must_use]
    pub fn full_infill(&self) -> bool {
        self.density > 0.9999_f32
    }

    /// `FillParams::dont_connect()`.
    #[must_use]
    pub fn dont_connect(&self) -> bool {
        self.anchor_length_max < 0.05_f32
    }
}

/// Base state for infill pattern generators (`Fill` in `FillBase.hpp:94-191`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FillBase {
    /// Index of the layer (`None` means `size_t(-1)` / undefined).
    pub layer_id: Option<usize>,
    /// Z coordinate of the top print surface, in unscaled coordinates (mm).
    pub z: Coordf,
    /// Extrusion spacing, in unscaled coordinates (mm).
    pub spacing: Coordf,
    /// Infill / perimeter overlap, in unscaled coordinates (mm).
    pub overlap: Coordf,
    /// Base infill angle in radians CCW (`f32::MAX` if undefined).
    pub angle: f32,
    /// Maximum length of a perimeter segment connecting two infill lines (scaled).
    pub link_max_length: Coord,
    /// Loop clipping threshold for concentric infill (scaled).
    pub loop_clipping: Coord,
    /// Bounding box of the 2D projection of the object (scaled).
    pub bounding_box: BoundingBox,
}

impl Default for FillBase {
    fn default() -> Self {
        Self {
            layer_id: None,
            z: 0.0,
            spacing: 0.0,
            overlap: 0.0,
            angle: f32::MAX,
            link_max_length: 0,
            loop_clipping: 0,
            bounding_box: BoundingBox::new(),
        }
    }
}

impl FillBase {
    /// Default layer angle alternation (`Fill::_layer_angle`):
    /// odd layers rotate by `PI / 2`, even layers by `0`.
    #[must_use]
    pub fn default_layer_angle(idx: usize) -> f32 {
        if (idx & 1) != 0 {
            std::f32::consts::FRAC_PI_2
        } else {
            0.0
        }
    }

    /// Computes infill orientation and reference point (`Fill::_infill_direction`
    /// in `FillBase.cpp:147-189`).
    #[must_use]
    #[allow(clippy::float_cmp)]
    pub fn infill_direction(
        &self,
        surface: &Surface,
        layer_angle_fn: fn(usize) -> f32,
    ) -> (f32, Point) {
        let mut out_angle = if self.angle == f32::MAX {
            0.0_f32
        } else {
            self.angle
        };

        let out_shift = if self.bounding_box.defined() {
            bbox_center(&self.bounding_box)
        } else {
            bbox_center(&surface.expolygon.contour.bounding_box())
        };

        if surface.bridge_angle >= 0.0 {
            #[allow(clippy::cast_possible_truncation)]
            {
                out_angle = surface.bridge_angle as f32;
            }
        } else if let Some(layer_id) = self.layer_id {
            let thickness = usize::from(surface.thickness_layers.max(1));
            out_angle += layer_angle_fn(layer_id / thickness);
        }

        out_angle += std::f32::consts::FRAC_PI_2;
        (out_angle, out_shift)
    }

    /// Adjusts solid infill spacing to fit an integer number of lines
    /// (`Fill::_adjust_solid_spacing` in `FillBase.cpp:127-143`).
    #[must_use]
    #[allow(clippy::cast_possible_truncation)]
    pub fn adjust_solid_spacing(width: Coord, distance: Coord) -> Coord {
        let eps = 1.0e-4_f64;
        let width_f = Coordf::from(width);
        let distance_f = Coordf::from(distance);
        let number_of_intervals = ((width_f - eps) / distance_f) as Coord;
        let mut distance_new = if number_of_intervals == 0 {
            distance
        } else {
            ((width_f - eps) / Coordf::from(number_of_intervals)) as Coord
        };
        let factor = Coordf::from(distance_new) / distance_f;
        let factor_max = 1.2_f64;
        if factor > factor_max {
            distance_new = (distance_f * factor_max + 0.5).floor() as Coord;
        }
        distance_new
    }
}

/// Center of a [`BoundingBox`] (`BoundingBoxBase::center`).
#[must_use]
pub fn bbox_center(bbox: &BoundingBox) -> Point {
    let size = bbox.size();
    Point::new(bbox.min.x + size.x / 2, bbox.min.y + size.y / 2)
}

/// `align_to_grid(coord, spacing)` (`Point.hpp:578-587`).
#[must_use]
pub const fn align_to_grid(coord: Coord, spacing: Coord) -> Coord {
    if coord < 0 {
        ((coord - spacing + 1) / spacing) * spacing
    } else {
        (coord / spacing) * spacing
    }
}

/// `align_to_grid(coord, spacing, base)` for [`Point`] (`Point.hpp:590-593`).
#[must_use]
pub const fn align_to_grid_point(coord: Point, spacing: Point, base: Point) -> Point {
    Point::new(
        base.x + align_to_grid(coord.x - base.x, spacing.x),
        base.y + align_to_grid(coord.y - base.y, spacing.y),
    )
}

/// Rounds `scale_(v)` to `Coord` via `f32` truncation matching `coord_t(float(scale_(v)))`.
#[inline]
#[must_use]
#[allow(clippy::cast_possible_truncation)]
pub fn scale_f32_to_coord(v: Coordf) -> Coord {
    (scale_(v) as f32) as Coord
}
