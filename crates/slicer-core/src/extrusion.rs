//! Extrusion paths, loops, and collections.
//!
//! Translated from `src/libslic3r/{ExtrusionRole,ExtrusionEntity,ExtrusionEntityCollection}.{hpp,cpp}`
//! of `PrusaSlicer` `version_2.9.7`.
//! Copyright (C) Prusa Research 2016 - 2023 Vojtěch Bubník et al.
//! Copyright (C) Slic3r 2011 - 2015 Alessandro Ranellucci et al.
//! (`AGPL-3.0-only`).

use starstar_slicer_geom::{Point, Polygon, Polyline};

/// Role of an extrusion path (`ExtrusionRole` in `ExtrusionRole.hpp`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum ExtrusionRole {
    #[default]
    None,
    Perimeter,
    ExternalPerimeter,
    OverhangPerimeter,
    InternalInfill,
    SolidInfill,
    TopSolidInfill,
    Ironing,
    BridgeInfill,
    GapFill,
    Skirt,
    Brim,
    SupportMaterial,
    SupportMaterialInterface,
    WipeTower,
    Custom,
}

impl ExtrusionRole {
    #[must_use]
    pub const fn is_perimeter(self) -> bool {
        matches!(
            self,
            Self::Perimeter | Self::ExternalPerimeter | Self::OverhangPerimeter
        )
    }

    #[must_use]
    pub const fn is_infill(self) -> bool {
        matches!(
            self,
            Self::InternalInfill
                | Self::SolidInfill
                | Self::TopSolidInfill
                | Self::BridgeInfill
                | Self::Ironing
        )
    }
}

/// Flow/extrusion attributes shared by paths (`ExtrusionAttributes`).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ExtrusionAttributes {
    pub role: ExtrusionRole,
    /// Cross-section area of filament in mm³/mm (`mm3_per_mm`).
    pub mm3_per_mm: f64,
    /// Flow width in mm.
    pub width: f32,
    /// Flow height in mm.
    pub height: f32,
}

/// An open extrusion path (`ExtrusionPath`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ExtrusionPath {
    pub polyline: Polyline,
    pub attrs: ExtrusionAttributes,
}

impl ExtrusionPath {
    #[must_use]
    pub fn new(polyline: Polyline, attrs: ExtrusionAttributes) -> Self {
        Self { polyline, attrs }
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.polyline.points.is_empty()
    }

    #[must_use]
    pub fn first_point(&self) -> Option<Point> {
        self.polyline.points.first().copied()
    }

    #[must_use]
    pub fn last_point(&self) -> Option<Point> {
        self.polyline.points.last().copied()
    }

    pub fn reverse(&mut self) {
        self.polyline.points.reverse();
    }

    #[must_use]
    pub fn length(&self) -> f64 {
        self.polyline.length()
    }
}

/// A sequence of contiguous [`ExtrusionPath`] segments (`ExtrusionMultiPath`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ExtrusionMultiPath {
    pub paths: Vec<ExtrusionPath>,
}

impl ExtrusionMultiPath {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.paths.is_empty() || self.paths.iter().all(ExtrusionPath::is_empty)
    }

    #[must_use]
    pub fn first_point(&self) -> Option<Point> {
        self.paths.iter().find_map(ExtrusionPath::first_point)
    }

    #[must_use]
    pub fn last_point(&self) -> Option<Point> {
        self.paths.iter().rev().find_map(ExtrusionPath::last_point)
    }

    pub fn reverse(&mut self) {
        self.paths.reverse();
        for path in &mut self.paths {
            path.reverse();
        }
    }

    #[must_use]
    pub fn length(&self) -> f64 {
        self.paths.iter().map(ExtrusionPath::length).sum()
    }
}

/// Role of a closed [`ExtrusionLoop`] (`ExtrusionLoopRole`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum ExtrusionLoopRole {
    #[default]
    Default,
    ContourInternalPerimeter,
    Skirt,
}

/// A closed extrusion loop composed of one or more [`ExtrusionPath`]s (`ExtrusionLoop`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ExtrusionLoop {
    pub paths: Vec<ExtrusionPath>,
    pub loop_role: ExtrusionLoopRole,
}

impl ExtrusionLoop {
    #[must_use]
    pub fn new(loop_role: ExtrusionLoopRole) -> Self {
        Self {
            paths: Vec::new(),
            loop_role,
        }
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.paths.is_empty() || self.paths.iter().all(ExtrusionPath::is_empty)
    }

    #[must_use]
    pub fn first_point(&self) -> Option<Point> {
        self.paths.iter().find_map(ExtrusionPath::first_point)
    }

    #[must_use]
    pub fn last_point(&self) -> Option<Point> {
        self.first_point()
    }

    pub fn reverse(&mut self) {
        self.paths.reverse();
        for path in &mut self.paths {
            path.reverse();
        }
    }

    #[must_use]
    pub fn length(&self) -> f64 {
        self.paths.iter().map(ExtrusionPath::length).sum()
    }

    #[must_use]
    pub fn polygon(&self) -> Polygon {
        let mut points = Vec::new();
        for path in &self.paths {
            if path.polyline.points.is_empty() {
                continue;
            }
            if points.last() == path.polyline.points.first() {
                points.extend_from_slice(&path.polyline.points[1..]);
            } else {
                points.extend_from_slice(&path.polyline.points);
            }
        }
        if points.len() > 1 && points.first() == points.last() {
            points.pop();
        }
        Polygon { points }
    }
}

/// Polymorphic extrusion entity (`ExtrusionEntity`).
#[derive(Debug, Clone, PartialEq)]
pub enum ExtrusionEntity {
    Path(ExtrusionPath),
    MultiPath(ExtrusionMultiPath),
    Loop(ExtrusionLoop),
    Collection(ExtrusionEntityCollection),
}

impl ExtrusionEntity {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        match self {
            Self::Path(p) => p.is_empty(),
            Self::MultiPath(m) => m.is_empty(),
            Self::Loop(l) => l.is_empty(),
            Self::Collection(c) => c.is_empty(),
        }
    }

    #[must_use]
    pub fn first_point(&self) -> Option<Point> {
        match self {
            Self::Path(p) => p.first_point(),
            Self::MultiPath(m) => m.first_point(),
            Self::Loop(l) => l.first_point(),
            Self::Collection(c) => c.first_point(),
        }
    }

    #[must_use]
    pub fn last_point(&self) -> Option<Point> {
        match self {
            Self::Path(p) => p.last_point(),
            Self::MultiPath(m) => m.last_point(),
            Self::Loop(l) => l.last_point(),
            Self::Collection(c) => c.last_point(),
        }
    }

    pub fn reverse(&mut self) {
        match self {
            Self::Path(p) => p.reverse(),
            Self::MultiPath(m) => m.reverse(),
            Self::Loop(l) => l.reverse(),
            Self::Collection(c) => c.reverse(),
        }
    }

    #[must_use]
    pub fn length(&self) -> f64 {
        match self {
            Self::Path(p) => p.length(),
            Self::MultiPath(m) => m.length(),
            Self::Loop(l) => l.length(),
            Self::Collection(c) => c.length(),
        }
    }
}

/// Ordered collection of extrusion entities (`ExtrusionEntityCollection`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ExtrusionEntityCollection {
    pub entities: Vec<ExtrusionEntity>,
    pub no_sort: bool,
}

impl ExtrusionEntityCollection {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entities.is_empty() || self.entities.iter().all(ExtrusionEntity::is_empty)
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.entities.len()
    }

    pub fn clear(&mut self) {
        self.entities.clear();
    }

    pub fn push(&mut self, entity: ExtrusionEntity) {
        self.entities.push(entity);
    }

    pub fn append(&mut self, other: impl IntoIterator<Item = ExtrusionEntity>) {
        self.entities.extend(other);
    }

    #[must_use]
    pub fn first_point(&self) -> Option<Point> {
        self.entities.iter().find_map(ExtrusionEntity::first_point)
    }

    #[must_use]
    pub fn last_point(&self) -> Option<Point> {
        self.entities
            .iter()
            .rev()
            .find_map(ExtrusionEntity::last_point)
    }

    pub fn reverse(&mut self) {
        self.entities.reverse();
        for entity in &mut self.entities {
            if !matches!(entity, ExtrusionEntity::Loop(_)) {
                entity.reverse();
            }
        }
    }

    #[must_use]
    pub fn length(&self) -> f64 {
        self.entities.iter().map(ExtrusionEntity::length).sum()
    }
}
