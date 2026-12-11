//! Report the first place a candidate G-code differs from the golden.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::sections::{Section, SectionError, SectionId, split};

/// Coarse section groups a gate can select.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SectionKind {
    Header,
    StartGcode,
    Layers,
    EndGcode,
    Stats,
    Config,
}

/// Which sections to compare. `Scope::all()` is the strict gate.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scope(pub Vec<SectionKind>);

impl Scope {
    #[must_use]
    pub fn all() -> Self {
        Self(vec![
            SectionKind::Header,
            SectionKind::StartGcode,
            SectionKind::Layers,
            SectionKind::EndGcode,
            SectionKind::Stats,
            SectionKind::Config,
        ])
    }
}

/// The first differing line, with enough context to find it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Divergence {
    pub section: SectionId,
    /// 1-based line number (of the expected side when both exist).
    pub line: usize,
    /// The expected line, or `None` when the actual side has no such line.
    pub expected: Option<String>,
    /// The actual line, or `None` when the expected side has no such line.
    pub actual: Option<String>,
    /// The last `;TYPE:` in effect at the divergent line.
    pub feature: Option<String>,
    /// The layer's `;Z:` value.
    pub z: Option<String>,
    /// Up to five preceding expected lines.
    pub context: Vec<String>,
}

impl fmt::Display for Divergence {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "section {:?} line {}", self.section, self.line)?;
        if let Some(z) = &self.z {
            write!(f, " z={z}")?;
        }
        if let Some(feature) = &self.feature {
            write!(f, " feature={feature}")?;
        }
        for line in &self.context {
            write!(f, "\n  {line}")?;
        }
        writeln!(f)?;
        match &self.expected {
            Some(line) => write!(f, "- {line}")?,
            None => write!(f, "- <missing>")?,
        }
        match &self.actual {
            Some(line) => write!(f, "\n+ {line}"),
            None => write!(f, "\n+ <missing>"),
        }
    }
}

/// Finds the first divergence within the selected sections.
///
/// # Errors
///
/// Returns a [`SectionError`] when either input cannot be split.
pub fn first_divergence(
    expected: &[u8],
    actual: &[u8],
    scope: &Scope,
) -> Result<Option<Divergence>, SectionError> {
    let expected = split(expected)?;
    let actual = split(actual)?;
    for kind in &scope.0 {
        if let Some(divergence) = compare_kind(*kind, &expected, &actual) {
            return Ok(Some(divergence));
        }
    }
    Ok(None)
}

fn compare_kind(
    kind: SectionKind,
    expected: &[Section<'_>],
    actual: &[Section<'_>],
) -> Option<Divergence> {
    if kind == SectionKind::Layers {
        let expected: Vec<&Section<'_>> = layers(expected);
        let actual: Vec<&Section<'_>> = layers(actual);
        let count = expected.len().max(actual.len());
        for index in 0..count {
            let pair = (expected.get(index).copied(), actual.get(index).copied());
            if let Some(divergence) = compare_pair(pair, SectionId::Layer(index)) {
                return Some(divergence);
            }
        }
        return None;
    }
    let id = match kind {
        SectionKind::Header => SectionId::Header,
        SectionKind::StartGcode => SectionId::StartGcode,
        SectionKind::Layers => unreachable!(),
        SectionKind::EndGcode => SectionId::EndGcode,
        SectionKind::Stats => SectionId::Stats,
        SectionKind::Config => SectionId::Config,
    };
    compare_pair((find(expected, id), find(actual, id)), id)
}

fn find<'a>(sections: &'a [Section<'a>], id: SectionId) -> Option<&'a Section<'a>> {
    sections.iter().find(|section| section.id == id)
}

fn layers<'a>(sections: &'a [Section<'a>]) -> Vec<&'a Section<'a>> {
    sections
        .iter()
        .filter(|section| matches!(section.id, SectionId::Layer(_)))
        .collect()
}

fn compare_pair(
    pair: (Option<&Section<'_>>, Option<&Section<'_>>),
    id: SectionId,
) -> Option<Divergence> {
    match pair {
        (Some(expected), Some(actual)) => {
            if expected.text == actual.text {
                return None;
            }
            let expected_lines: Vec<&[u8]> = expected.text.split(|&b| b == b'\n').collect();
            let actual_lines: Vec<&[u8]> = actual.text.split(|&b| b == b'\n').collect();
            let count = expected_lines.len().max(actual_lines.len());
            let index = (0..count)
                .find(|&index| expected_lines.get(index) != actual_lines.get(index))
                .unwrap_or(0);
            let line = expected.first_line + index;
            Some(Divergence {
                section: id,
                line,
                expected: expected_lines.get(index).map(|line| text(line)),
                actual: actual_lines.get(index).map(|line| text(line)),
                feature: feature(&expected_lines, index),
                z: z(&expected_lines),
                context: context(&expected_lines, index),
            })
        }
        (Some(expected), None) => Some(Divergence {
            section: id,
            line: expected.first_line,
            expected: expected.text.split(|&b| b == b'\n').next().map(text),
            actual: None,
            feature: None,
            z: None,
            context: Vec::new(),
        }),
        (None, Some(actual)) => Some(Divergence {
            section: id,
            line: actual.first_line,
            expected: None,
            actual: actual.text.split(|&b| b == b'\n').next().map(text),
            feature: None,
            z: None,
            context: Vec::new(),
        }),
        (None, None) => None,
    }
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn feature(lines: &[&[u8]], index: usize) -> Option<String> {
    lines[..=index.min(lines.len().saturating_sub(1))]
        .iter()
        .rev()
        .find_map(|line| {
            text(line)
                .strip_prefix(";TYPE:")
                .map(|kind| kind.trim().to_owned())
        })
}

fn z(lines: &[&[u8]]) -> Option<String> {
    lines.iter().find_map(|line| {
        text(line)
            .strip_prefix(";Z:")
            .map(|value| value.trim().to_owned())
    })
}

fn context(lines: &[&[u8]], index: usize) -> Vec<String> {
    let start = index.saturating_sub(5);
    lines[start..index].iter().map(|line| text(line)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE: &str = include_str!("../tests/fixtures/mini.gcode");

    fn actual(source: &str, from: &str, to: &str) -> Vec<u8> {
        source.replacen(from, to, 1).into_bytes()
    }

    #[test]
    fn identical_is_none() {
        let bytes = FIXTURE.as_bytes();
        assert_eq!(first_divergence(bytes, bytes, &Scope::all()).unwrap(), None);
    }

    #[test]
    fn reports_layer_feature_and_z() {
        let modified = actual(FIXTURE, "G1 X0 Y0 Z0.4", "G1 X0 Y0 Z0.45");
        let divergence = first_divergence(FIXTURE.as_bytes(), &modified, &Scope::all())
            .unwrap()
            .unwrap();
        assert_eq!(divergence.section, SectionId::Layer(1));
        assert_eq!(divergence.line, 16);
        assert_eq!(divergence.feature.as_deref(), Some("Perimeter"));
        assert_eq!(divergence.z.as_deref(), Some("0.4"));
        assert_eq!(divergence.expected.as_deref(), Some("G1 X0 Y0 Z0.4"));
        assert_eq!(divergence.actual.as_deref(), Some("G1 X0 Y0 Z0.45"));
    }

    #[test]
    fn scope_skips_other_sections() {
        let modified = actual(FIXTURE, "; fill_density = 15%", "; fill_density = 20%");
        assert_eq!(
            first_divergence(
                FIXTURE.as_bytes(),
                &modified,
                &Scope(vec![SectionKind::Layers])
            )
            .unwrap(),
            None
        );
        let divergence = first_divergence(FIXTURE.as_bytes(), &modified, &Scope::all())
            .unwrap()
            .unwrap();
        assert_eq!(divergence.section, SectionId::Config);
        assert_eq!(divergence.line, 30);
    }

    #[test]
    fn fewer_layers_reports_first_missing_layer() {
        let without_last = FIXTURE
            .split(";LAYER_CHANGE\n;Z:0.6")
            .next()
            .unwrap()
            .to_owned()
            + ";TYPE:Custom\n; filament used [mm] = 371.6\n; prusaslicer_config = begin\n; prusaslicer_config = end\n";
        let divergence =
            first_divergence(FIXTURE.as_bytes(), without_last.as_bytes(), &Scope::all())
                .unwrap()
                .unwrap();
        assert_eq!(divergence.section, SectionId::Layer(2));
        assert_eq!(divergence.line, 17);
        assert_eq!(divergence.actual, None);
        assert!(divergence.expected.is_some());
    }

    #[test]
    fn extra_layer_reports_extra() {
        let duplicated = actual(
            FIXTURE,
            ";LAYER_CHANGE\n;Z:0.6",
            ";LAYER_CHANGE\n;Z:0.6\n;TYPE:Perimeter\nG1 X0 Y0 Z0.6\n;LAYER_CHANGE\n;Z:0.6",
        );
        let divergence = first_divergence(FIXTURE.as_bytes(), &duplicated, &Scope::all())
            .unwrap()
            .unwrap();
        assert_eq!(divergence.section, SectionId::Layer(3));
        assert_eq!(divergence.expected, None);
        assert!(divergence.actual.is_some());
    }

    #[test]
    fn crlf_differs() {
        let crlf = FIXTURE.replacen('\n', "\r\n", 1);
        let divergence = first_divergence(FIXTURE.as_bytes(), crlf.as_bytes(), &Scope::all())
            .unwrap()
            .unwrap();
        assert_eq!(divergence.section, SectionId::Header);
        assert_eq!(divergence.line, 1);
    }

    #[test]
    fn display_names_the_section_line_and_values() {
        let modified = actual(FIXTURE, "G1 X0 Y0 Z0.4", "G1 X0 Y0 Z0.45");
        let divergence = first_divergence(FIXTURE.as_bytes(), &modified, &Scope::all())
            .unwrap()
            .unwrap();
        let rendered = divergence.to_string();
        assert!(rendered.contains("section Layer(1) line 16"));
        assert!(rendered.contains("z=0.4"));
        assert!(rendered.contains("feature=Perimeter"));
        assert!(rendered.contains("- G1 X0 Y0 Z0.4"));
        assert!(rendered.contains("+ G1 X0 Y0 Z0.45"));
    }
}
