//! Fixture corpus and characterization harness for the native slicer.

pub mod check;
pub mod diff;
pub mod golden;
pub mod invocation;
pub mod manifest;
pub mod matrix;
pub mod models;
pub mod normalize;
pub mod runner;
pub mod sections;

pub use check::{CaseResult, GenerateSummary, Report, check, check_case, generate};
pub use diff::{Divergence, Scope, SectionKind, first_divergence};
pub use golden::{GoldenError, GoldenStore, check_budget};
pub use invocation::{Invocation, build_invocation, flat_key};
pub use manifest::{
    Case, EntryMode, Gate, Manifest, ManifestError, Reference, Tier, case_id, slug,
};
pub use matrix::{CatalogError, Compatible, Matrix, ProfileCatalog, Selector, Suite, expand};
pub use models::{primitives, write_binary_stl};
pub use normalize::{MASKED_LINE1, MaskLevel, NormalizeError, normalize};
pub use runner::{Candidate, CommandCandidate, ReferenceSlicer, RunError};
pub use sections::{Section, SectionError, SectionId, split};
