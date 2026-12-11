use std::{ops::Range, path::Path};

use starstar_printfile::bgcode::{config_value, has_thumbnails, insert_thumbnails};
use starstar_printfile::{Thumbnail, load_path, make_thumbnails, parse_color, parse_specs};

const MK4: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../prints/cube-12mm/cube-12mm.MK4.bgcode"
));
const MK4S: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../prints/cube-12mm/cube-12mm.MK4S.bgcode"
));

struct Block {
    kind: u16,
    params: Vec<u16>,
    /// Bytes from the block type through its CRC, or through its data when the
    /// file has no checksums.
    raw: Range<usize>,
    data: Range<usize>,
    /// Whether the block payload is followed by a CRC32 field.
    checksum_at: Option<usize>,
}

fn u16_at(file: &[u8], at: usize) -> u16 {
    u16::from_le_bytes(file[at..at + 2].try_into().expect("two bytes"))
}

fn u32_at(file: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(file[at..at + 4].try_into().expect("four bytes"))
}

fn size(value: u32) -> usize {
    usize::try_from(value).expect("size fits in usize")
}

/// Parses every block of a well-formed binary G-code file.
fn parse(file: &[u8]) -> Vec<Block> {
    assert_eq!(&file[..4], b"GCDE");
    let checksum = u16_at(file, 8) == 1;
    let mut blocks = Vec::new();
    let mut pos = 10;
    while pos < file.len() {
        let start = pos;
        let kind = u16_at(file, pos);
        let compression = u16_at(file, pos + 2);
        let uncompressed = u32_at(file, pos + 4);
        pos += 8;
        let length = if compression == 0 {
            size(uncompressed)
        } else {
            let length = size(u32_at(file, pos));
            pos += 4;
            length
        };
        let param_count = if kind == 5 { 3 } else { 1 };
        let params = (0..param_count)
            .map(|i| u16_at(file, pos + 2 * i))
            .collect();
        pos += 2 * param_count;
        let data = pos..pos + length;
        pos = data.end;
        let checksum_at = checksum.then_some(pos);
        if checksum {
            pos += 4;
        }
        blocks.push(Block {
            kind,
            params,
            raw: start..pos,
            data,
            checksum_at,
        });
    }
    blocks
}

/// Renders the thumbnails requested by the file's own configuration.
fn render_thumbnails(file: &[u8]) -> Vec<Thumbnail> {
    let specs = parse_specs(&config_value(file, "thumbnails").expect("thumbnails key"))
        .expect("valid specs");
    let color = parse_color(&config_value(file, "filament_colour").expect("colour key"))
        .expect("valid colour");
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../prints/cube-12mm/cube-12mm.stl");
    let mesh = load_path(&path).expect("the repository cube loads");
    make_thumbnails(&mesh, &specs, color).expect("thumbnails render")
}

fn payloads(file: &[u8], kind: u16) -> Vec<&[u8]> {
    parse(file)
        .into_iter()
        .filter(|block| block.kind == kind)
        .map(|block| &file[block.data])
        .collect()
}

#[test]
fn reads_thumbnails_key_from_bgcode() {
    assert_eq!(
        config_value(MK4S, "thumbnails").as_deref(),
        Some("16x16/QOI, 313x173/QOI, 480x240/QOI, 380x285/PNG")
    );
}

#[test]
fn mk4s_has_no_thumbnails_then_has_them() {
    // The repository fixture now has thumbnails; strip them to exercise a
    // file that arrives without any.
    let stripped = insert_thumbnails(MK4S, &[]).expect("thumbnail removal");
    assert!(!has_thumbnails(&stripped));
    let thumbnails = render_thumbnails(&stripped);
    assert_eq!(thumbnails.len(), 4);
    let output = insert_thumbnails(&stripped, &thumbnails).expect("insertion succeeds");
    assert!(has_thumbnails(&output));

    let png = parse(&output)
        .into_iter()
        .find(|block| block.kind == 5 && block.params == [0, 380, 285])
        .expect("380x285 PNG block");
    let image = image::load_from_memory(&output[png.data.clone()]).expect("PNG decodes");
    assert_eq!((image.width(), image.height()), (380, 285));
}

#[test]
fn thumbnails_land_after_printer_metadata() {
    let thumbnails = render_thumbnails(MK4S);
    let output = insert_thumbnails(MK4S, &thumbnails).expect("insertion succeeds");
    let blocks = parse(&output);
    let printer = blocks
        .iter()
        .position(|block| block.kind == 3)
        .expect("printer metadata block");
    assert_eq!(
        blocks[printer + 1..printer + 1 + thumbnails.len()]
            .iter()
            .map(|block| block.kind)
            .collect::<Vec<_>>(),
        vec![5; thumbnails.len()]
    );
    let first_gcode = blocks
        .iter()
        .position(|block| block.kind == 1)
        .expect("g-code block");
    assert!(printer + 1 + thumbnails.len() <= first_gcode);
}

#[test]
fn insert_keeps_gcode_blocks_identical() {
    let thumbnails = render_thumbnails(MK4S);
    let output = insert_thumbnails(MK4S, &thumbnails).expect("insertion succeeds");
    let before: Vec<Range<usize>> = parse(MK4S)
        .into_iter()
        .filter(|block| block.kind == 1)
        .map(|block| block.raw)
        .collect();
    let after: Vec<Range<usize>> = parse(&output)
        .into_iter()
        .filter(|block| block.kind == 1)
        .map(|block| block.raw)
        .collect();
    assert_eq!(before.len(), after.len());
    assert!(before.len() > 1, "the file has several g-code blocks");
    for (old, new) in before.into_iter().zip(after) {
        assert_eq!(&MK4S[old], &output[new]);
    }
}

#[test]
fn insert_replaces_existing_thumbnails() {
    let before = payloads(MK4, 5);
    assert_eq!(before.len(), 4);
    let thumbnails = render_thumbnails(MK4);
    let output = insert_thumbnails(MK4, &thumbnails).expect("insertion succeeds");
    let after = payloads(&output, 5);
    assert_eq!(after.len(), 4);
    assert!(
        before.iter().zip(&after).any(|(old, new)| old != new),
        "at least one payload is replaced"
    );
}

#[test]
fn crc_valid_after_insert() {
    let thumbnails = render_thumbnails(MK4S);
    let output = insert_thumbnails(MK4S, &thumbnails).expect("insertion succeeds");
    assert_eq!(&output[..10], &MK4S[..10], "header is unchanged");
    let blocks = parse(&output);
    assert!(!blocks.is_empty());
    for block in blocks {
        let Some(checksum_at) = block.checksum_at else {
            continue;
        };
        let mut crc = flate2::Crc::new();
        crc.update(&output[block.raw.start..checksum_at]);
        assert_eq!(crc.sum(), u32_at(&output, checksum_at));
    }
}

#[test]
fn truncated_bgcode_is_error() {
    assert!(insert_thumbnails(&MK4S[..1000], &[]).is_err());
}
