pub mod ascii;
pub mod bgcode;
pub mod model;
pub mod render;
mod step_repair;
pub mod thumbnail;

use thiserror::Error;

pub use model::{Format, Mesh, ModelError, Vertex, load, load_path};
pub use render::render;
pub use thumbnail::{
    EncodeError, ImageFormat, SpecError, Thumbnail, ThumbnailSpec, make_thumbnails, parse_color,
    parse_specs,
};

/// The kind of a print file, detected from its leading bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrintFileKind {
    /// Binary G-code.
    Bgcode,
    /// Text G-code.
    Gcode,
}

/// Detects the print file kind from its leading bytes.
#[must_use]
pub fn detect(file: &[u8]) -> Option<PrintFileKind> {
    if file.starts_with(b"GCDE") {
        Some(PrintFileKind::Bgcode)
    } else if file.first() == Some(&b';') {
        Some(PrintFileKind::Gcode)
    } else {
        None
    }
}

/// An error when inserting thumbnails into a print file.
#[derive(Debug, Error)]
pub enum InsertError {
    #[error("print file is not a valid binary G-code file")]
    Bgcode,
    #[error("print file is not valid UTF-8 text G-code")]
    Text,
    #[error("print file is malformed: {0}")]
    Malformed(String),
    #[error("thumbnail data is too large for a binary G-code block")]
    ThumbnailTooLarge,
}
