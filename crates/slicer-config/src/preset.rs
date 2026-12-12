//! Vendor bundle loading and preset inheritance.

use std::collections::{BTreeMap, BTreeSet};

use crate::ini::{Ini, IniError};

/// A resolved preset: flat key/value options.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedPreset {
    pub kind: String,
    pub name: String,
    pub values: BTreeMap<String, String>,
}

impl ResolvedPreset {
    /// One option value.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&str> {
        self.values.get(key).map(String::as_str)
    }
}

/// All presets of one vendor bundle.
#[derive(Debug)]
pub struct PresetBundle {
    ini: Ini,
}

impl PresetBundle {
    /// Loads a vendor bundle from INI text.
    ///
    /// # Errors
    ///
    /// Returns [`BundleError`] when the INI is malformed.
    pub fn parse(text: &str) -> Result<Self, BundleError> {
        Ok(Self {
            ini: Ini::parse(text)?,
        })
    }

    /// Loads a vendor bundle from a file.
    ///
    /// # Errors
    ///
    /// Returns [`BundleError`] when the file cannot be read or parsed.
    pub fn load(path: &std::path::Path) -> Result<Self, BundleError> {
        let text = std::fs::read_to_string(path)?;
        Self::parse(&text)
    }

    /// The full section name of a preset, if it exists.
    fn section(&self, kind: &str, name: &str) -> Option<&BTreeMap<String, String>> {
        self.ini
            .get(&format!("{kind}:{name}"))
            .map(|section| &section.values)
    }

    /// Names of presets of `kind` that a user can select.
    #[must_use]
    pub fn selectable_names(&self, kind: &str) -> Vec<String> {
        let prefix = format!("{kind}:");
        self.ini
            .sections()
            .filter_map(|(section, _)| section.strip_prefix(&prefix))
            .filter(|name| !is_abstract(name))
            .map(str::to_owned)
            .collect()
    }

    /// Whether a preset of this kind and name exists.
    #[must_use]
    pub fn contains(&self, kind: &str, name: &str) -> bool {
        self.section(kind, name).is_some()
    }

    /// One raw value of a preset, before inheritance.
    #[must_use]
    pub fn raw_value(&self, kind: &str, name: &str, key: &str) -> Option<&str> {
        self.section(kind, name)?.get(key).map(String::as_str)
    }

    /// Resolves a preset through its inheritance chain.
    ///
    /// # Errors
    ///
    /// Returns [`BundleError`] for missing presets or inheritance cycles.
    pub fn resolve(&self, kind: &str, name: &str) -> Result<ResolvedPreset, BundleError> {
        let mut values = BTreeMap::new();
        let mut visiting = BTreeSet::new();
        self.resolve_into(kind, name, &mut values, &mut visiting)?;
        Ok(ResolvedPreset {
            kind: kind.to_owned(),
            name: name.to_owned(),
            values,
        })
    }

    fn resolve_into(
        &self,
        kind: &str,
        name: &str,
        values: &mut BTreeMap<String, String>,
        visiting: &mut BTreeSet<String>,
    ) -> Result<(), BundleError> {
        let full = format!("{kind}:{name}");
        if !visiting.insert(full.clone()) {
            return Err(BundleError::Cycle(full));
        }
        let section = self
            .section(kind, name)
            .ok_or_else(|| BundleError::MissingPreset(full.clone()))?;
        if let Some(inherits) = section.get("inherits") {
            for parent in inherits.split(';') {
                let parent = parent.trim().trim_matches('"');
                if parent.is_empty() {
                    continue;
                }
                self.resolve_into(kind, parent, values, visiting)?;
            }
        }
        for (key, value) in section {
            if key != "inherits" {
                values.insert(key.clone(), value.clone());
            }
        }
        visiting.remove(&full);
        Ok(())
    }

    /// Resolves a preset and applies explicit overrides.
    ///
    /// # Errors
    ///
    /// Returns [`BundleError`] for missing presets or inheritance cycles.
    pub fn resolve_with_overrides(
        &self,
        kind: &str,
        name: &str,
        overrides: &BTreeMap<String, String>,
    ) -> Result<ResolvedPreset, BundleError> {
        let mut preset = self.resolve(kind, name)?;
        preset.values.extend(overrides.clone());
        Ok(preset)
    }
}

/// Whether a preset name marks an abstract section (`*common*`).
#[must_use]
pub fn is_abstract(name: &str) -> bool {
    name.starts_with('*') && name.ends_with('*')
}

/// Why a bundle could not be loaded or resolved.
#[derive(Debug, thiserror::Error)]
pub enum BundleError {
    #[error(transparent)]
    Ini(#[from] IniError),
    #[error("cannot read preset bundle: {0}")]
    Io(#[from] std::io::Error),
    #[error("missing preset {0:?}")]
    MissingPreset(String),
    #[error("inheritance cycle at {0:?}")]
    Cycle(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    const BUNDLE: &str = r"
[print:*base*]
layer_height = 0.2
perimeters = 2
top_solid_layers = 3

[print:*slow*]
perimeters = 4

[print:Fast]
inherits = *base*
speed = 100

[print:Slow]
inherits = *base*; *slow*
speed = 30

[print:CycleA]
inherits = CycleB

[print:CycleB]
inherits = CycleA
";

    #[test]
    fn resolves_single_inheritance() {
        let bundle = PresetBundle::parse(BUNDLE).unwrap();
        let preset = bundle.resolve("print", "Fast").unwrap();
        assert_eq!(preset.get("layer_height"), Some("0.2"));
        assert_eq!(preset.get("speed"), Some("100"));
        assert_eq!(preset.get("inherits"), None);
    }

    #[test]
    fn merges_multiple_parents_in_order() {
        let bundle = PresetBundle::parse(BUNDLE).unwrap();
        let preset = bundle.resolve("print", "Slow").unwrap();
        assert_eq!(preset.get("perimeters"), Some("4"));
        assert_eq!(preset.get("layer_height"), Some("0.2"));
        assert_eq!(preset.get("speed"), Some("30"));
    }

    #[test]
    fn detects_cycles_and_hides_abstract_presets() {
        let bundle = PresetBundle::parse(BUNDLE).unwrap();
        assert!(matches!(
            bundle.resolve("print", "CycleA"),
            Err(BundleError::Cycle(_))
        ));
        assert_eq!(
            bundle.selectable_names("print"),
            ["Fast", "Slow", "CycleA", "CycleB"]
        );
    }
}
