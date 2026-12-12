//! Minimal INI reader for vendor bundles and preset files.

use std::collections::BTreeMap;

/// One INI section.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Section {
    pub values: BTreeMap<String, String>,
}

/// Parsed INI document: sections by full name, in file order.
#[derive(Debug, Clone, Default)]
pub struct Ini {
    root: BTreeMap<String, String>,
    sections: Vec<(String, Section)>,
}

impl Ini {
    /// Parses INI text.
    ///
    /// # Errors
    ///
    /// Returns [`IniError`] for malformed lines or duplicate sections.
    pub fn parse(text: &str) -> Result<Self, IniError> {
        let mut root = BTreeMap::new();
        let mut sections: Vec<(String, Section)> = Vec::new();
        let mut current = None;
        for (index, raw_line) in text.lines().enumerate() {
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
                continue;
            }
            if let Some(name) = line
                .strip_prefix('[')
                .and_then(|line| line.strip_suffix(']'))
            {
                let name = name.trim();
                if sections.iter().any(|(section, _)| section == name) {
                    return Err(IniError::DuplicateSection {
                        line: index + 1,
                        section: name.to_owned(),
                    });
                }
                sections.push((name.to_owned(), Section::default()));
                current = Some(sections.len() - 1);
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                return Err(IniError::MalformedLine {
                    line: index + 1,
                    text: raw_line.to_owned(),
                });
            };
            let key = key.trim();
            if key.is_empty() {
                return Err(IniError::MalformedLine {
                    line: index + 1,
                    text: raw_line.to_owned(),
                });
            }
            if let Some(current) = current {
                sections[current]
                    .1
                    .values
                    .insert(key.to_owned(), value.trim().to_owned());
            } else {
                root.insert(key.to_owned(), value.trim().to_owned());
            }
        }
        Ok(Self { root, sections })
    }

    /// Parses a sectionless user preset.
    ///
    /// # Errors
    ///
    /// Returns [`IniError`] for malformed text or embedded sections.
    pub fn parse_flat(text: &str) -> Result<Section, IniError> {
        let document = Self::parse(&format!("[__flat__]\n{text}")).map_err(|err| match err {
            IniError::MalformedLine { line, text } => IniError::MalformedLine {
                line: line - 1,
                text,
            },
            IniError::DuplicateSection { line, section } => IniError::DuplicateSection {
                line: line - 1,
                section,
            },
            other @ IniError::SectionsInFlatPreset => other,
        })?;
        if document.sections.len() != 1 {
            return Err(IniError::SectionsInFlatPreset);
        }
        document
            .sections
            .into_iter()
            .next()
            .map(|(_, section)| section)
            .ok_or(IniError::SectionsInFlatPreset)
    }

    /// Top-level keys that appear before the first section.
    #[must_use]
    pub fn root(&self) -> &BTreeMap<String, String> {
        &self.root
    }

    pub(crate) fn insert_section(&mut self, name: String, section: Section) {
        self.sections.push((name, section));
    }

    /// Returns one section by full name.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&Section> {
        self.sections
            .iter()
            .find(|(section, _)| section == name)
            .map(|(_, section)| section)
    }

    /// Iterates over sections in file order.
    pub fn sections(&self) -> impl Iterator<Item = (&str, &Section)> {
        self.sections
            .iter()
            .map(|(name, section)| (name.as_str(), section))
    }
}

/// Why an INI document could not be parsed.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum IniError {
    #[error("sections are not allowed in a flat preset")]
    SectionsInFlatPreset,
    #[error("line {line}: malformed line {text:?}")]
    MalformedLine { line: usize, text: String },
    #[error("line {line}: duplicate section {section:?}")]
    DuplicateSection { line: usize, section: String },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_sections_and_quotes() {
        let ini = Ini::parse(
            r#"
# comment
[print:base]
layer_height = 0.2
notes = "\"quoted value\""
end_gcode = "; done"

[filament:PLA]
temperature = 210
"#,
        )
        .unwrap();
        assert_eq!(ini.get("print:base").unwrap().values["layer_height"], "0.2");
        assert_eq!(
            ini.get("print:base").unwrap().values["notes"],
            r#""quoted value""#
        );
        assert_eq!(
            ini.get("print:base").unwrap().values["end_gcode"],
            "\"; done\""
        );
        assert_eq!(
            ini.get("filament:PLA").unwrap().values["temperature"],
            "210"
        );
    }

    #[test]
    fn parses_sectionless_fixture_and_rejects_embedded_sections() {
        assert!(matches!(
            Ini::parse_flat("bad"),
            Err(IniError::MalformedLine { line: 1, .. })
        ));
        let fixture = include_str!("../../../prints/cube-12mm/cube-12mm.MINI.ini");
        let section = Ini::parse_flat(fixture).unwrap();
        assert_eq!(
            section.values.get("bed_temperature").map(String::as_str),
            Some("60")
        );
        assert!(matches!(
            Ini::parse_flat("a = 1\n[other]\nb = 2"),
            Err(IniError::SectionsInFlatPreset)
        ));
    }

    #[test]
    fn keeps_top_level_keys() {
        let ini = Ini::parse("version = 2.9.7\n[a]\nkey = 1").unwrap();
        assert_eq!(ini.root().get("version").map(String::as_str), Some("2.9.7"));
        assert_eq!(
            ini.get("a").unwrap().values.get("key").map(String::as_str),
            Some("1")
        );
    }

    #[test]
    fn rejects_malformed_documents() {
        assert!(Ini::parse("[a]\n[a]").is_err());
        assert!(Ini::parse("[a]\nnot a pair").is_err());
    }
}
