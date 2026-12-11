use std::io::Read;

use flate2::{Crc, read::ZlibDecoder};

pub use crate::InsertError;
use crate::{ImageFormat, Thumbnail};

const HEADER_LEN: usize = 10;
const MAGIC: &[u8; 4] = b"GCDE";
const VERSION: u32 = 1;
const KIND_THUMBNAIL: u16 = 5;

/// The declared checksum mode of a binary G-code file.
enum Checksums {
    None,
    Crc32,
}

struct Block<'a> {
    kind: u16,
    compression: u16,
    uncompressed: u32,
    data: &'a [u8],
    raw: &'a [u8],
}

/// Reads a little-endian `u16` at `at`.
fn u16_at(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(data.get(at..at + 2)?.try_into().ok()?))
}

/// Reads a little-endian `u32` at `at`.
fn u32_at(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?))
}

/// Validates the file header and returns its checksum mode.
fn header(file: &[u8]) -> Option<Checksums> {
    if file.get(..4)? != MAGIC || u32_at(file, 4)? != VERSION {
        return None;
    }
    match u16_at(file, 8)? {
        0 => Some(Checksums::None),
        1 => Some(Checksums::Crc32),
        _ => None,
    }
}

/// Splits a binary G-code file into blocks, validating sizes and checksums.
fn parse_blocks(file: &[u8]) -> Option<(Checksums, Vec<Block<'_>>)> {
    let checksums = header(file)?;
    let mut blocks = Vec::new();
    let mut pos = HEADER_LEN;
    while pos < file.len() {
        let start = pos;
        let kind = u16_at(file, pos)?;
        let compression = u16_at(file, pos + 2)?;
        let uncompressed = u32_at(file, pos + 4)?;
        pos = pos.checked_add(8)?;
        let size = if compression == 0 {
            usize::try_from(uncompressed).ok()?
        } else {
            let size = usize::try_from(u32_at(file, pos)?).ok()?;
            pos = pos.checked_add(4)?;
            size
        };
        let params_len = if kind == KIND_THUMBNAIL { 6 } else { 2 };
        pos = pos.checked_add(params_len)?;
        let data_start = pos;
        let data_end = data_start.checked_add(size)?;
        let data = file.get(data_start..data_end)?;
        pos = data_end;
        if matches!(checksums, Checksums::Crc32) {
            let expected = u32_at(file, pos)?;
            let mut crc = Crc::new();
            crc.update(file.get(start..pos)?);
            if crc.sum() != expected {
                return None;
            }
            pos = pos.checked_add(4)?;
        }
        blocks.push(Block {
            kind,
            compression,
            uncompressed,
            data,
            raw: file.get(start..pos)?,
        });
    }
    Some((checksums, blocks))
}

/// Decompresses and decodes the content of one metadata block.
fn metadata_text(block: &Block<'_>) -> Option<String> {
    let decoded = match block.compression {
        0 => block.data.to_vec(),
        1 => {
            let mut output = Vec::new();
            ZlibDecoder::new(block.data)
                .take(u64::from(block.uncompressed) + 1)
                .read_to_end(&mut output)
                .ok()?;
            if output.len() != usize::try_from(block.uncompressed).ok()? {
                return None;
            }
            output
        }
        _ => return None,
    };
    Some(String::from_utf8_lossy(&decoded).into_owned())
}

/// Parses one `key=value` or `key = value` configuration line.
fn config_line(line: &str, key: &str) -> Option<String> {
    let (name, value) = line.split_once('=')?;
    (name.trim() == key).then(|| value.trim().to_owned())
}

/// Reads a configuration value from the printer or slicer metadata blocks.
#[must_use]
pub fn config_value(file: &[u8], key: &str) -> Option<String> {
    let (_, blocks) = parse_blocks(file)?;
    for block in blocks {
        if !matches!(block.kind, 2 | 3) {
            continue;
        }
        let Some(text) = metadata_text(&block) else {
            continue;
        };
        if let Some(value) = text.lines().find_map(|line| config_line(line, key)) {
            return Some(value);
        }
    }
    None
}

/// Reports whether the file contains at least one thumbnail block.
#[must_use]
pub fn has_thumbnails(file: &[u8]) -> bool {
    parse_blocks(file)
        .is_some_and(|(_, blocks)| blocks.iter().any(|block| block.kind == KIND_THUMBNAIL))
}

/// Encodes one thumbnail as an uncompressed binary G-code block.
fn thumbnail_block(thumb: &Thumbnail, checksums: &Checksums) -> Result<Vec<u8>, InsertError> {
    let format = match thumb.spec.format {
        ImageFormat::Png => 0_u16,
        ImageFormat::Jpg => 1_u16,
        ImageFormat::Qoi => 2_u16,
    };
    let len = u32::try_from(thumb.data.len()).map_err(|_| InsertError::ThumbnailTooLarge)?;
    let mut raw = Vec::with_capacity(16 + thumb.data.len() + 4);
    raw.extend_from_slice(&KIND_THUMBNAIL.to_le_bytes());
    raw.extend_from_slice(&0_u16.to_le_bytes());
    raw.extend_from_slice(&len.to_le_bytes());
    raw.extend_from_slice(&format.to_le_bytes());
    raw.extend_from_slice(&thumb.spec.width.to_le_bytes());
    raw.extend_from_slice(&thumb.spec.height.to_le_bytes());
    raw.extend_from_slice(&thumb.data);
    if matches!(checksums, Checksums::Crc32) {
        let mut crc = Crc::new();
        crc.update(&raw);
        raw.extend_from_slice(&crc.sum().to_le_bytes());
    }
    Ok(raw)
}

/// Replaces the thumbnail blocks of a binary G-code file.
///
/// The new thumbnails are inserted directly after the printer metadata block,
/// or before the first G-code block when the file has no printer metadata.
/// Every other block is copied unchanged.
///
/// # Errors
///
/// Returns [`InsertError::Bgcode`] when `file` is not a valid binary G-code
/// file, and [`InsertError::ThumbnailTooLarge`] when a thumbnail does not fit
/// into a block.
pub fn insert_thumbnails(file: &[u8], thumbs: &[Thumbnail]) -> Result<Vec<u8>, InsertError> {
    let (checksums, blocks) = parse_blocks(file).ok_or(InsertError::Bgcode)?;
    let mut replacement = Vec::new();
    for thumb in thumbs {
        replacement.extend_from_slice(&thumbnail_block(thumb, &checksums)?);
    }

    let after_printer = blocks.iter().rposition(|block| block.kind == 3);
    let before_gcode = blocks.iter().position(|block| block.kind == 1);
    let mut out = Vec::with_capacity(file.len() + replacement.len());
    out.extend_from_slice(&file[..HEADER_LEN]);
    let mut inserted = false;
    for (index, block) in blocks.iter().enumerate() {
        if block.kind == KIND_THUMBNAIL {
            continue;
        }
        if after_printer.is_none() && before_gcode == Some(index) {
            out.extend_from_slice(&replacement);
            inserted = true;
        }
        out.extend_from_slice(block.raw);
        if after_printer == Some(index) {
            out.extend_from_slice(&replacement);
            inserted = true;
        }
    }
    if !inserted {
        out.extend_from_slice(&replacement);
    }
    Ok(out)
}
