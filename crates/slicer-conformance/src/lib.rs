//! Fixture corpus and characterization harness for the native slicer.

pub mod normalize;
pub mod sections;

pub use normalize::{MASKED_LINE1, MaskLevel, NormalizeError, normalize};
pub use sections::{Section, SectionError, SectionId, split};
