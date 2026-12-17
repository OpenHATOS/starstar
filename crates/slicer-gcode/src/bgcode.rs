// Ported from PrusaSlicer version_2.9.7 (`bundled_deps/libbgcode/`).
// Copyright (c) Prusa Research a.s.
// SPDX-License-Identifier: AGPL-3.0-only

//! Binary G-code (`.bgcode`) writer.

use crc32fast::Hasher;

/// `.bgcode` file magic (`"GCDE"`).
pub const BGCODE_MAGIC: [u8; 4] = *b"GCDE";
/// `.bgcode` format version (`1`).
pub const BGCODE_VERSION: u32 = 1;

/// Checksum algorithm in the `.bgcode` file header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u16)]
pub enum BgcodeChecksum {
    /// No checksum (`0`).
    None = 0,
    /// CRC32 (`1`).
    Crc32 = 1,
}

/// Block type in `.bgcode`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u16)]
pub enum BgcodeBlockType {
    /// File metadata (`0`).
    FileMetadata = 0,
    /// G-code (`1`).
    GCode = 1,
    /// Slicer metadata (`2`).
    SlicerMetadata = 2,
    /// Printer metadata (`3`).
    PrinterMetadata = 3,
    /// Print metadata (`4`).
    PrintMetadata = 4,
    /// Thumbnail (`5`).
    Thumbnail = 5,
}

/// Compression type in `.bgcode` block header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u16)]
pub enum BgcodeCompression {
    /// Uncompressed (`0`).
    None = 0,
    /// Deflate (`1`).
    Deflate = 1,
    /// Heatshrink 11/4 (`2`).
    Heatshrink11_4 = 2,
    /// Heatshrink 12/4 (`3`).
    Heatshrink12_4 = 3,
}

/// G-code encoding type (`MeatPack`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u16)]
pub enum BgcodeEncoding {
    /// Plain ASCII G-code (`0`).
    None = 0,
    /// `MeatPack` (`1`).
    MeatPack = 1,
    /// `MeatPack` with comments (`2`).
    MeatPackComments = 2,
}

/// Writes a `.bgcode` file from metadata and G-code text.
#[must_use]
pub fn write_bgcode(
    file_metadata: &str,
    printer_metadata: &str,
    print_metadata: &str,
    slicer_metadata: &str,
    gcode: &str,
    checksum: BgcodeChecksum,
) -> Vec<u8> {
    let mut out = Vec::with_capacity(gcode.len() + 256);
    out.extend_from_slice(&BGCODE_MAGIC);
    out.extend_from_slice(&BGCODE_VERSION.to_le_bytes());
    out.extend_from_slice(&(checksum as u16).to_le_bytes());

    if !file_metadata.is_empty() {
        write_block(
            &mut out,
            BgcodeBlockType::FileMetadata,
            BgcodeCompression::None,
            BgcodeEncoding::None,
            file_metadata.as_bytes(),
            checksum,
        );
    }
    if !printer_metadata.is_empty() {
        write_block(
            &mut out,
            BgcodeBlockType::PrinterMetadata,
            BgcodeCompression::None,
            BgcodeEncoding::None,
            printer_metadata.as_bytes(),
            checksum,
        );
    }
    if !print_metadata.is_empty() {
        write_block(
            &mut out,
            BgcodeBlockType::PrintMetadata,
            BgcodeCompression::None,
            BgcodeEncoding::None,
            print_metadata.as_bytes(),
            checksum,
        );
    }
    if !slicer_metadata.is_empty() {
        write_block(
            &mut out,
            BgcodeBlockType::SlicerMetadata,
            BgcodeCompression::None,
            BgcodeEncoding::None,
            slicer_metadata.as_bytes(),
            checksum,
        );
    }
    write_block(
        &mut out,
        BgcodeBlockType::GCode,
        BgcodeCompression::None,
        BgcodeEncoding::None,
        gcode.as_bytes(),
        checksum,
    );

    out
}

fn write_block(
    out: &mut Vec<u8>,
    block_type: BgcodeBlockType,
    compression: BgcodeCompression,
    encoding: BgcodeEncoding,
    payload: &[u8],
    checksum: BgcodeChecksum,
) {
    let header_start = out.len();
    out.extend_from_slice(&(block_type as u16).to_le_bytes());
    out.extend_from_slice(&(compression as u16).to_le_bytes());
    #[allow(clippy::cast_possible_truncation)]
    let size = payload.len() as u32;
    out.extend_from_slice(&size.to_le_bytes());
    // Uncompressed size == compressed size when Compression::None.
    if compression != BgcodeCompression::None {
        out.extend_from_slice(&size.to_le_bytes());
    }
    // 2-byte encoding parameter for metadata/gcode blocks.
    out.extend_from_slice(&(encoding as u16).to_le_bytes());
    out.extend_from_slice(payload);

    if checksum == BgcodeChecksum::Crc32 {
        let mut hasher = Hasher::new();
        hasher.update(&out[header_start..]);
        let crc = hasher.finalize();
        out.extend_from_slice(&crc.to_le_bytes());
    }
}
