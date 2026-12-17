//! Core slicing pipeline and data model for `starstar-slicer`.
//!
//! Translated from `PrusaSlicer` `version_2.9.7` (`src/libslic3r/`), `AGPL-3.0-only`.

#![forbid(unsafe_code)]

pub mod arachne;
pub mod arrange;
pub mod bridge_overhang;
pub mod extrusion;
pub mod fill;
pub mod fill_patterns;
pub mod flow;
pub mod fuzzy_skin;
pub mod infill;
pub mod ironing;
pub mod layer;
pub mod organic_support;
pub mod perimeter;
pub mod print;
pub mod skirt_brim;
pub mod slicing;
pub mod support;
pub mod surface;

pub use arachne::{
    ArachneParams, Beading, BeadingStrategy, ExtrusionJunction, ExtrusionLine, WallToolPaths,
};
pub use arrange::{ArrangeItem, ArrangeSettings, arrange_objects};
pub use bridge_overhang::{BridgeDetector, OverhangSpeedConfig, classify_overhang_segments};
pub use extrusion::{
    ExtrusionAttributes, ExtrusionEntity, ExtrusionEntityCollection, ExtrusionLoop,
    ExtrusionLoopRole, ExtrusionMultiPath, ExtrusionPath, ExtrusionRole,
};
pub use fill::rectilinear::FillRectilinear;
pub use fill::{FillBase, FillParams, InfillPattern};
pub use fill_patterns::{FillParams as PatternFillParams, FillPattern, generate_fill};
pub use flow::{Flow, FlowError, FlowRole};
pub use fuzzy_skin::{FuzzySkinConfig, FuzzySkinType, apply_fuzzy_skin};
pub use ironing::{IroningConfig, IroningType, generate_ironing_paths, ironing_mm3_per_mm};
pub use layer::{Layer, LayerRegion, LayerSlice, LayerSliceLink};
pub use organic_support::{
    OrganicSupportConfig, OrganicSupportLayer, TreeNode, generate_organic_supports,
};
pub use perimeter::{PerimeterParams, process_classic};
pub use print::{
    Print, PrintError, PrintInstance, PrintObject, PrintObjectStep, PrintRegion, PrintStep,
};
pub use skirt_brim::{BrimType, SkirtBrimConfig, generate_brim, generate_skirt};
pub use slicing::{SlicingParameters, generate_layer_height_profile, generate_object_layers};
pub use support::{SupportConfig, SupportLayer, SupportStyle, generate_traditional_supports};
pub use surface::{Surface, SurfaceCollection, SurfaceType};
