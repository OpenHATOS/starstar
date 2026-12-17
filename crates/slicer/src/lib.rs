#![forbid(unsafe_code)]

pub mod cli;
pub mod fallback;
pub mod pipeline;

pub use fallback::{SlicerEngine, select_slicer_engine};
