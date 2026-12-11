//! Split normalized G-code into the sections the conformance gate compares.

use serde::{Deserialize, Serialize};
use thiserror::Error;

const LINE_1: &str = ";TYPE:Custom";
const LAYER_CHANGE: &str = ";LAYER_CHANGE";
const FILAMENT_USED_MM: &str = "; filament used [mm] =";
const CONFIG_BEGIN: &str = "; prusaslicer_config = begin";

/// One comparison unit. Layer numbers count from zero.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SectionId {
    Header,
    StartGcode,
    Layer(usize),
    EndGcode,
    Stats,
    Config,
}

/// A byte range of the input and where it starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Section<'a> {
    pub id: SectionId,
    /// 1-based line number of the section's first byte.
    pub first_line: usize,
    pub text: &'a [u8],
}

/// The input does not look like a `PrusaSlicer` slice.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum SectionError {
    #[error("no custom start G-code block")]
    NoStartGcode,
    #[error("no layers")]
    NoLayers,
    #[error("no filament statistics")]
    NoStats,
    #[error("no prusaslicer_config block")]
    NoConfig,
}

struct Line<'a> {
    /// Byte offset of the line start.
    start: usize,
    text: &'a str,
}

impl Line<'_> {
    fn is(&self, prefix: &str) -> bool {
        self.text.starts_with(prefix)
    }
}

/// Splits G-code into header, start G-code, layers, end G-code, stats and
/// config. Concatenating the sections in order reproduces the input exactly.
///
/// # Errors
///
/// Returns a [`SectionError`] when a required marker is missing.
pub fn split(gcode: &[u8]) -> Result<Vec<Section<'_>>, SectionError> {
    let lines = lines(gcode);
    let first_custom = lines
        .iter()
        .position(|line| line.is(LINE_1))
        .ok_or(SectionError::NoStartGcode)?;
    let first_layer = lines
        .iter()
        .position(|line| line.is(LAYER_CHANGE))
        .ok_or(SectionError::NoLayers)?;
    let last_layer = lines
        .iter()
        .rposition(|line| line.is(LAYER_CHANGE))
        .ok_or(SectionError::NoLayers)?;
    let last_custom = lines
        .iter()
        .rposition(|line| line.is(LINE_1) && line.start > lines[last_layer].start)
        .ok_or(SectionError::NoStartGcode)?;
    let filament_used = lines
        .iter()
        .position(|line| line.is(FILAMENT_USED_MM) && line.start > lines[last_custom].start)
        .ok_or(SectionError::NoStats)?;
    let config = lines
        .iter()
        .position(|line| line.is(CONFIG_BEGIN) && line.start > lines[filament_used].start)
        .ok_or(SectionError::NoConfig)?;
    if first_custom >= first_layer {
        return Err(SectionError::NoStartGcode);
    }

    let line_start = |index: usize| lines[index].start;
    let mut sections = Vec::new();
    sections.push(Section {
        id: SectionId::Header,
        first_line: 1,
        text: &gcode[..line_start(first_custom)],
    });
    sections.push(Section {
        id: SectionId::StartGcode,
        first_line: first_custom + 1,
        text: &gcode[line_start(first_custom)..line_start(first_layer)],
    });
    let layer_lines: Vec<usize> = (first_layer..=last_layer)
        .filter(|&index| lines[index].is(LAYER_CHANGE))
        .collect();
    for (number, &index) in layer_lines.iter().enumerate() {
        let end = layer_lines
            .get(number + 1)
            .map_or(line_start(last_custom), |&next| line_start(next));
        sections.push(Section {
            id: SectionId::Layer(number),
            first_line: index + 1,
            text: &gcode[line_start(index)..end],
        });
    }
    sections.push(Section {
        id: SectionId::EndGcode,
        first_line: last_custom + 1,
        text: &gcode[line_start(last_custom)..line_start(filament_used)],
    });
    sections.push(Section {
        id: SectionId::Stats,
        first_line: filament_used + 1,
        text: &gcode[line_start(filament_used)..line_start(config)],
    });
    sections.push(Section {
        id: SectionId::Config,
        first_line: config + 1,
        text: &gcode[line_start(config)..],
    });
    Ok(sections)
}

/// Line starts and their UTF-8 text. Markers are ASCII, so a line that is not
/// UTF-8 can never match one; it is kept verbatim in the section bytes.
fn lines(gcode: &[u8]) -> Vec<Line<'_>> {
    let mut starts = Vec::new();
    let mut start = 0;
    while start < gcode.len() {
        let end = gcode[start..]
            .iter()
            .position(|&b| b == b'\n')
            .map_or(gcode.len(), |offset| start + offset + 1);
        starts.push((start, end));
        start = end;
    }
    starts
        .into_iter()
        .map(|(start, end)| Line {
            start,
            text: std::str::from_utf8(&gcode[start..end]).unwrap_or(""),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE: &[u8] = include_bytes!("../tests/fixtures/mini.gcode");

    fn ids(sections: &[Section<'_>]) -> Vec<SectionId> {
        sections.iter().map(|section| section.id).collect()
    }

    #[test]
    fn splits_fixture_into_expected_sections() {
        let sections = split(FIXTURE).unwrap();
        assert_eq!(
            ids(&sections),
            vec![
                SectionId::Header,
                SectionId::StartGcode,
                SectionId::Layer(0),
                SectionId::Layer(1),
                SectionId::Layer(2),
                SectionId::EndGcode,
                SectionId::Stats,
                SectionId::Config,
            ]
        );
        let first_lines: Vec<usize> = sections.iter().map(|section| section.first_line).collect();
        assert_eq!(first_lines, vec![1, 5, 7, 13, 17, 21, 25, 29]);
    }

    #[test]
    fn concatenated_sections_equal_input() {
        let sections = split(FIXTURE).unwrap();
        let joined: Vec<u8> = sections
            .iter()
            .flat_map(|section| section.text.iter().copied())
            .collect();
        assert_eq!(joined, FIXTURE);
    }

    #[test]
    fn missing_config_is_error() {
        let text = std::str::from_utf8(FIXTURE).unwrap();
        let cut = text.split("; prusaslicer_config = begin").next().unwrap();
        assert_eq!(split(cut.as_bytes()), Err(SectionError::NoConfig));
    }

    #[test]
    fn layer_feature_types_inside_last_layer_stay_in_layer() {
        let text = std::str::from_utf8(FIXTURE).unwrap();
        let modified = text.replace(
            "G1 X0 Y0 Z0.6\n",
            "G1 X0 Y0 Z0.6\n;TYPE:Custom\nG1 X1 Y1 E2\n",
        );
        let sections = split(modified.as_bytes()).unwrap();
        assert!(matches!(
            sections.last(),
            Some(Section {
                id: SectionId::Config,
                ..
            })
        ));
        let layer = sections
            .iter()
            .find(|section| section.id == SectionId::Layer(2))
            .unwrap();
        assert!(
            std::str::from_utf8(layer.text)
                .unwrap()
                .contains("G1 X1 Y1 E2")
        );
        assert!(
            std::str::from_utf8(layer.text)
                .unwrap()
                .contains(";TYPE:Custom")
        );
    }

    #[test]
    fn missing_markers_are_errors() {
        assert_eq!(split(b"; generated\nG1\n"), Err(SectionError::NoStartGcode));
        assert_eq!(
            split(b";TYPE:Custom\nG1\n; filament used [mm] = 0\n; prusaslicer_config = begin\n"),
            Err(SectionError::NoLayers)
        );
        assert_eq!(
            split(b";TYPE:Custom\n;LAYER_CHANGE\n;TYPE:Custom\n; prusaslicer_config = begin\n"),
            Err(SectionError::NoStats)
        );
        assert_eq!(
            split(b";TYPE:Custom\n;LAYER_CHANGE\n;TYPE:Custom\n; filament used [mm] = 0\n"),
            Err(SectionError::NoConfig)
        );
    }
}
