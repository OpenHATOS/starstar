//! Adding preview thumbnails to imported slices.

use crate::library::parts::PartsStore;
use sqlx::Row;
use starstar_printfile::{
    Format, PrintFileKind, ascii, bgcode, detect, load, make_thumbnails, parse_color, parse_specs,
};
use std::fmt;

/// Largest slice that is buffered again for thumbnail rendering. Larger files
/// are stored unchanged, as the preview parser does.
pub const MAX_THUMBNAIL_BYTES: usize = 64 * 1024 * 1024;

/// Why a slice did not get thumbnails from its source model.
#[derive(Debug, Clone)]
pub enum ThumbnailSkip {
    AlreadyHas,
    NoModelRevision,
    NoSourceModel,
    NoSpec,
    Unsupported(String),
    Failed(String),
}

impl fmt::Display for ThumbnailSkip {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::AlreadyHas => f.write_str("already has thumbnails"),
            Self::NoModelRevision => f.write_str("no model revision"),
            Self::NoSourceModel => f.write_str("no source model"),
            Self::NoSpec => f.write_str("no thumbnail specs"),
            Self::Unsupported(why) => write!(f, "unsupported: {why}"),
            Self::Failed(why) => write!(f, "failed: {why}"),
        }
    }
}

fn has_thumbnails(kind: PrintFileKind, file: &[u8]) -> bool {
    match kind {
        PrintFileKind::Bgcode => bgcode::has_thumbnails(file),
        PrintFileKind::Gcode => ascii::has_thumbnails(file),
    }
}

fn config_value(kind: PrintFileKind, file: &[u8], key: &str) -> Option<String> {
    match kind {
        PrintFileKind::Bgcode => bgcode::config_value(file, key),
        PrintFileKind::Gcode => ascii::config_value(file, key),
    }
}

/// Renders thumbnails from the model revision's source file and inserts them
/// into `slice_bytes`.
///
/// The source is the current `.stl` of the revision when there is one, else
/// its first current source file. The thumbnail specs and filament colour come
/// from the slice itself.
///
/// # Errors
///
/// Returns a [`ThumbnailSkip`] when the slice cannot get thumbnails.
pub async fn thumbnails_for_slice(
    store: &PartsStore,
    slice_bytes: &[u8],
    model_revision_id: Option<i64>,
    replace_existing: bool,
) -> Result<Option<Vec<u8>>, ThumbnailSkip> {
    let kind =
        detect(slice_bytes).ok_or_else(|| ThumbnailSkip::Unsupported("not a print file".into()))?;
    if !replace_existing && has_thumbnails(kind, slice_bytes) {
        return Err(ThumbnailSkip::AlreadyHas);
    }
    let revision = model_revision_id.ok_or(ThumbnailSkip::NoModelRevision)?;
    let row = sqlx::query(
        "SELECT name, sha256 FROM part_files \
         WHERE model_revision_id=$1 AND role='source' AND superseded_by IS NULL \
         ORDER BY lower(name) LIKE '%.stl' DESC, id LIMIT 1",
    )
    .bind(revision)
    .fetch_optional(&store.pool)
    .await
    .map_err(|e| ThumbnailSkip::Failed(e.to_string()))?
    .ok_or(ThumbnailSkip::NoSourceModel)?;
    let row = |column| row.try_get::<String, _>(column);
    let name = row("name").map_err(|e| ThumbnailSkip::Failed(e.to_string()))?;
    let sha = row("sha256").map_err(|e| ThumbnailSkip::Failed(e.to_string()))?;
    let format = Format::from_path(std::path::Path::new(&name))
        .map_err(|_| ThumbnailSkip::Unsupported("source model format".into()))?;
    let source = store.blobs.path(&sha);
    let spec_text = config_value(kind, slice_bytes, "thumbnails").ok_or(ThumbnailSkip::NoSpec)?;
    let specs = parse_specs(&spec_text).map_err(|_| ThumbnailSkip::NoSpec)?;
    if specs.is_empty() {
        return Err(ThumbnailSkip::NoSpec);
    }
    let color = config_value(kind, slice_bytes, "filament_colour")
        .as_deref()
        .and_then(parse_color)
        .unwrap_or([237, 107, 33]);
    let bytes = slice_bytes.to_vec();
    tokio::task::spawn_blocking(move || {
        let file =
            std::fs::File::open(&source).map_err(|e| ThumbnailSkip::Failed(e.to_string()))?;
        let mesh = load(file, format).map_err(|e| ThumbnailSkip::Failed(e.to_string()))?;
        let thumbs = make_thumbnails(&mesh, &specs, color)
            .map_err(|e| ThumbnailSkip::Failed(e.to_string()))?;
        match kind {
            PrintFileKind::Bgcode => bgcode::insert_thumbnails(&bytes, &thumbs),
            PrintFileKind::Gcode => ascii::insert_thumbnails(&bytes, &thumbs),
        }
        .map_err(|e| ThumbnailSkip::Failed(e.to_string()))
    })
    .await
    .map_err(|e| ThumbnailSkip::Failed(e.to_string()))?
    .map(Some)
}
