//! Fixture corpus and characterization harness for the native slicer.

pub mod diff;
pub mod manifest;
pub mod matrix;
pub mod models;
pub mod normalize;
pub mod sections;

pub use diff::{Divergence, Scope, SectionKind, first_divergence};
pub use manifest::{
    Case, EntryMode, Gate, Manifest, ManifestError, Reference, Tier, case_id, slug,
};
pub use matrix::{CatalogError, Compatible, Matrix, ProfileCatalog, Selector, Suite, expand};
pub use models::{primitives, write_binary_stl};
pub use normalize::{MASKED_LINE1, MaskLevel, NormalizeError, normalize};
pub use sections::{Section, SectionError, SectionId, split};
