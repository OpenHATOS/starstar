use base64::{Engine as _, engine::general_purpose::STANDARD};
use std::fmt::Write as _;

pub use crate::InsertError;
use crate::{ImageFormat, Thumbnail};

const MAX_ROW_LENGTH: usize = 78;

/// Is this line the start of a base64 thumbnail block?
fn is_begin(line: &str) -> bool {
    let line = line.trim();
    line.starts_with("; thumbnail") && line.contains(" begin ")
}

/// Is this line the end of a base64 thumbnail block?
fn is_end(line: &str) -> bool {
    let line = line.trim();
    line.starts_with("; thumbnail") && line.contains(" end")
}

/// Parses one `; key = value` configuration line.
fn config_line(line: &str, key: &str) -> Option<String> {
    let rest = line.trim().strip_prefix(';')?;
    let (name, value) = rest.split_once('=')?;
    (name.trim() == key).then(|| value.trim().to_owned())
}

/// Reads a configuration value from the `; key = value` comment lines.
#[must_use]
pub fn config_value(file: &[u8], key: &str) -> Option<String> {
    std::str::from_utf8(file)
        .ok()?
        .lines()
        .find_map(|line| config_line(line, key))
}

/// Reports whether the file contains at least one base64 thumbnail block.
#[must_use]
pub fn has_thumbnails(file: &[u8]) -> bool {
    std::str::from_utf8(file).is_ok_and(|text| text.lines().any(is_begin))
}

/// Removes every existing thumbnail block and its `;` marker lines.
fn strip_blocks(text: &str) -> Result<String, InsertError> {
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let mut drop = vec![false; lines.len()];
    let mut index = 0;
    while index < lines.len() {
        if !is_begin(lines[index]) {
            index += 1;
            continue;
        }
        let Some(end) = (index..lines.len()).find(|&line| is_end(lines[line])) else {
            return Err(InsertError::Malformed(
                "unterminated thumbnail block".into(),
            ));
        };
        drop[index..=end].fill(true);
        if index > 0 && lines[index - 1].trim() == ";" {
            drop[index - 1] = true;
        }
        if end + 1 < lines.len() && lines[end + 1].trim() == ";" {
            drop[end + 1] = true;
        }
        index = end + 1;
    }
    Ok(lines
        .iter()
        .zip(drop)
        .filter(|(_, remove)| !remove)
        .map(|(line, _)| *line)
        .collect())
}

/// Returns the byte offset just after the header line and its blank line.
fn insert_offset(text: &str) -> usize {
    let Some(first) = text.find('\n') else {
        return text.len();
    };
    let after = first + 1;
    let rest = &text[after..];
    if rest.starts_with("\r\n") {
        after + 2
    } else if rest.starts_with('\n') {
        after + 1
    } else {
        after
    }
}

/// The `PrusaSlicer` tag of a thumbnail image format.
fn tag(format: ImageFormat) -> &'static str {
    match format {
        ImageFormat::Png => "thumbnail",
        ImageFormat::Jpg => "thumbnail_JPG",
        ImageFormat::Qoi => "thumbnail_QOI",
    }
}

/// Formats one thumbnail exactly as `PrusaSlicer` writes it into ASCII G-code.
fn block(thumb: &Thumbnail) -> String {
    let tag = tag(thumb.spec.format);
    let encoded = STANDARD.encode(&thumb.data);
    let mut out = String::with_capacity(encoded.len() + encoded.len() / MAX_ROW_LENGTH + 64);
    out.push_str("\n;\n");
    writeln!(
        out,
        "; {tag} begin {}x{} {}",
        thumb.spec.width,
        thumb.spec.height,
        encoded.len()
    )
    .expect("writing to a String cannot fail");
    for chunk in encoded.as_bytes().chunks(MAX_ROW_LENGTH) {
        out.push_str("; ");
        for &byte in chunk {
            out.push(char::from(byte));
        }
        out.push('\n');
    }
    write!(out, "; {tag} end\n;\n").expect("writing to a String cannot fail");
    out
}

/// Replaces the thumbnail blocks of an ASCII G-code file.
///
/// The new thumbnails are inserted just after the header line and its blank
/// line. Every existing thumbnail block is removed.
///
/// # Errors
///
/// Returns [`InsertError::Text`] when `file` is not valid UTF-8.
pub fn insert_thumbnails(file: &[u8], thumbs: &[Thumbnail]) -> Result<Vec<u8>, InsertError> {
    let text = std::str::from_utf8(file).map_err(|_| InsertError::Text)?;
    let stripped = strip_blocks(text)?;
    let offset = insert_offset(&stripped);
    let mut out = String::with_capacity(stripped.len() + thumbs.len() * 128);
    out.push_str(&stripped[..offset]);
    for thumb in thumbs {
        out.push_str(&block(thumb));
    }
    out.push_str(&stripped[offset..]);
    Ok(out.into_bytes())
}
