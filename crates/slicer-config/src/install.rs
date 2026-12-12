//! Installed profile set from a `PrusaSlicer` app configuration.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use crate::ini::Ini;
use crate::preset::BundleError;
use crate::value::unescape_strings;

/// The vendor variants and the filament list installed in one datadir.
///
/// Mirrors the parts of `AppConfig` that decide preset visibility in
/// `PrusaSlicer`: `[vendor:<id>]` variant lists and an optional `[filaments]`
/// section.
#[derive(Debug, Clone)]
pub struct InstalledProfiles {
    variants: BTreeMap<String, BTreeSet<String>>,
    filaments: Option<BTreeSet<String>>,
}

impl InstalledProfiles {
    /// Parses an app configuration for one vendor id.
    ///
    /// # Errors
    ///
    /// Returns [`BundleError`] when the INI is malformed.
    pub fn parse(text: &str, vendor: &str) -> Result<Self, BundleError> {
        let ini = Ini::parse(text)?;
        let mut variants = BTreeMap::new();
        if let Some(section) = ini.get(&format!("vendor:{vendor}")) {
            for (key, value) in &section.values {
                let Some(model) = key.strip_prefix("model:") else {
                    continue;
                };
                let installed = unescape_strings(value).unwrap_or_default();
                variants.insert(
                    model.to_owned(),
                    installed.into_iter().collect::<BTreeSet<_>>(),
                );
            }
        }
        let filaments = ini.get("filaments").map(|section| {
            section
                .values
                .iter()
                .filter(|(_, value)| !value.is_empty())
                .map(|(name, _)| name.clone())
                .collect()
        });
        Ok(Self {
            variants,
            filaments,
        })
    }

    /// Loads an app configuration for one vendor id.
    ///
    /// # Errors
    ///
    /// Returns [`BundleError`] when the file cannot be read or parsed.
    pub fn load(path: &Path, vendor: &str) -> Result<Self, BundleError> {
        let text = std::fs::read_to_string(path)?;
        Self::parse(&text, vendor)
    }

    /// Whether a printer model variant is installed.
    ///
    /// A printer without a model or variant is always visible, as in
    /// `PrusaSlicer`'s `Preset::set_visible_from_appconfig`.
    #[must_use]
    pub fn printer_installed(&self, model: &str, variant: &str) -> bool {
        model.is_empty()
            || variant.is_empty()
            || self
                .variants
                .get(model)
                .is_some_and(|variants| variants.contains(variant))
    }

    /// The explicit installed filament list, if the app config has one.
    #[must_use]
    pub fn listed_filaments(&self) -> Option<&BTreeSet<String>> {
        self.filaments.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CONFIG: &str = r"
version = 2.9.7

[vendor:PrusaResearch]
model:MK4S = 0.4; HF0.4
model:MINIIS = 0.4
";

    #[test]
    fn reads_variant_lists() {
        let installed = InstalledProfiles::parse(CONFIG, "PrusaResearch").unwrap();
        assert!(installed.printer_installed("MK4S", "HF0.4"));
        assert!(installed.printer_installed("MINIIS", "0.4"));
        assert!(!installed.printer_installed("MK4S", "0.6"));
        assert!(!installed.printer_installed("MK4", "0.4"));
        assert!(installed.printer_installed("", "0.4"));
        assert_eq!(installed.listed_filaments(), None);
    }

    #[test]
    fn reads_installed_filaments() {
        let text = format!("{CONFIG}\n[filaments]\nPrusament PLA = 1\nGeneric PETG =\n");
        let installed = InstalledProfiles::parse(&text, "PrusaResearch").unwrap();
        assert_eq!(
            installed
                .listed_filaments()
                .unwrap()
                .iter()
                .collect::<Vec<_>>(),
            ["Prusament PLA"]
        );
        assert!(
            !InstalledProfiles::parse(CONFIG, "Other")
                .unwrap()
                .printer_installed("MK4S", "0.4")
        );
    }
}
