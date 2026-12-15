//! Region surfaces and surface collections.
//!
//! Translated from `src/libslic3r/{Surface,SurfaceCollection}.{hpp,cpp}` of
//! `PrusaSlicer` `version_2.9.7`.
//! Copyright (C) Prusa Research 2016 - 2023 Vojtěch Bubník et al.
//! Copyright (C) Slic3r 2011 - 2015 Alessandro Ranellucci et al.
//! (`AGPL-3.0-only`).

use starstar_slicer_geom::ExPolygon;

/// Surface classification (`SurfaceType` in `Surface.hpp:29-51`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SurfaceType {
    /// Top horizontal surface, visible from the top.
    Top,
    /// Bottom horizontal surface, printed with normal flow.
    Bottom,
    /// Bottom horizontal surface, unsupported, printed with bridging flow.
    BottomBridge,
    /// Normal sparse infill.
    Internal,
    /// Full infill supporting top surfaces or wall thickness.
    InternalSolid,
    /// First layer of dense infill over sparse infill, printed with bridging flow.
    InternalBridge,
    /// Sparse infill void surface.
    InternalVoid,
    /// Inner/outer perimeters.
    Perimeter,
    /// `InternalSolid` directly above `BottomBridge`.
    SolidOverBridge,
}

/// Typed 2D region on a layer (`Surface` in `Surface.hpp:53-125`).
#[derive(Debug, Clone, PartialEq)]
pub struct Surface {
    pub surface_type: SurfaceType,
    pub expolygon: ExPolygon,
    /// Thickness in mm (`-1.0` if unset).
    pub thickness: f64,
    /// Thickness in layers.
    pub thickness_layers: u16,
    /// Bridge angle in radians CCW (`-1.0` means undefined).
    pub bridge_angle: f64,
    pub extra_perimeters: u16,
}

impl Surface {
    #[must_use]
    pub fn new(surface_type: SurfaceType, expolygon: ExPolygon) -> Self {
        Self {
            surface_type,
            expolygon,
            thickness: -1.0,
            thickness_layers: 1,
            bridge_angle: -1.0,
            extra_perimeters: 0,
        }
    }

    #[must_use]
    pub fn area(&self) -> f64 {
        self.expolygon.area()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.expolygon.contour.points.is_empty()
    }

    #[must_use]
    pub const fn is_top(&self) -> bool {
        matches!(self.surface_type, SurfaceType::Top)
    }

    #[must_use]
    pub const fn is_bottom(&self) -> bool {
        matches!(
            self.surface_type,
            SurfaceType::Bottom | SurfaceType::BottomBridge
        )
    }

    #[must_use]
    pub const fn is_bridge(&self) -> bool {
        matches!(
            self.surface_type,
            SurfaceType::BottomBridge | SurfaceType::InternalBridge
        )
    }

    #[must_use]
    pub const fn is_external(&self) -> bool {
        self.is_top() || self.is_bottom()
    }

    #[must_use]
    pub const fn is_internal(&self) -> bool {
        !self.is_external()
    }

    #[must_use]
    pub const fn is_solid(&self) -> bool {
        self.is_external()
            || matches!(
                self.surface_type,
                SurfaceType::InternalSolid
                    | SurfaceType::SolidOverBridge
                    | SurfaceType::InternalBridge
            )
    }
}

/// Collection of [`Surface`] items (`SurfaceCollection`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SurfaceCollection {
    pub surfaces: Vec<Surface>,
}

impl SurfaceCollection {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.surfaces.is_empty()
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.surfaces.len()
    }

    pub fn clear(&mut self) {
        self.surfaces.clear();
    }

    pub fn push(&mut self, surface: Surface) {
        self.surfaces.push(surface);
    }

    pub fn append(&mut self, surfaces: impl IntoIterator<Item = Surface>) {
        self.surfaces.extend(surfaces);
    }

    #[must_use]
    pub fn filter_by_type(&self, surface_type: SurfaceType) -> Vec<&Surface> {
        self.surfaces
            .iter()
            .filter(|s| s.surface_type == surface_type)
            .collect()
    }

    #[must_use]
    pub fn filter_by_types(&self, surface_types: &[SurfaceType]) -> Vec<&Surface> {
        self.surfaces
            .iter()
            .filter(|s| surface_types.contains(&s.surface_type))
            .collect()
    }

    pub fn keep_types(&mut self, surface_types: &[SurfaceType]) {
        self.surfaces
            .retain(|s| surface_types.contains(&s.surface_type));
    }

    pub fn remove_type(&mut self, surface_type: SurfaceType) {
        self.surfaces.retain(|s| s.surface_type != surface_type);
    }

    pub fn remove_types(&mut self, surface_types: &[SurfaceType]) {
        self.surfaces
            .retain(|s| !surface_types.contains(&s.surface_type));
    }

    pub fn set_type(&mut self, surface_type: SurfaceType) {
        for s in &mut self.surfaces {
            s.surface_type = surface_type;
        }
    }

    pub fn append_expolygons(
        &mut self,
        expolygons: impl IntoIterator<Item = ExPolygon>,
        surface_type: SurfaceType,
    ) {
        for ex in expolygons {
            self.surfaces.push(Surface::new(surface_type, ex));
        }
    }

    pub fn append_expolygons_with_template(
        &mut self,
        expolygons: impl IntoIterator<Item = ExPolygon>,
        template: &Surface,
    ) {
        for ex in expolygons {
            let mut s = template.clone();
            s.expolygon = ex;
            self.surfaces.push(s);
        }
    }
}
