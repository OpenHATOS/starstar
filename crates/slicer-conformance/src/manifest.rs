//! The expanded case manifest and its stable case ids.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;

use crate::diff::SectionKind;
use crate::normalize::MaskLevel;

/// The pinned reference environment.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reference {
    pub prusaslicer: String,
    pub flatpak_runtime: String,
    pub bundle_version: String,
    pub bundle_sha256: String,
}

/// How the presets reach `PrusaSlicer`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntryMode {
    Presets,
    Flat,
}

impl EntryMode {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Presets => "presets",
            Self::Flat => "flat",
        }
    }
}

/// Whether a golden is committed or regenerated.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tier {
    Core,
    Extended,
}

/// Which sections and masking a case compares with.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Gate {
    pub sections: Vec<SectionKind>,
    pub mask: MaskLevel,
}

impl Default for Gate {
    fn default() -> Self {
        Self {
            sections: vec![
                SectionKind::Header,
                SectionKind::StartGcode,
                SectionKind::Layers,
                SectionKind::EndGcode,
                SectionKind::Stats,
                SectionKind::Config,
            ],
            mask: MaskLevel::Strict,
        }
    }
}

/// One generated case.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Case {
    pub id: String,
    pub suite: String,
    /// Relative to `corpus/`, in CLI order.
    pub models: Vec<String>,
    pub entry: EntryMode,
    pub printer: String,
    pub print: String,
    pub filament: String,
    #[serde(default)]
    pub overrides: BTreeMap<String, String>,
    #[serde(default)]
    pub args: Vec<String>,
    pub tier: Tier,
    #[serde(default)]
    pub gate: Gate,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
}

/// The whole manifest.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    pub reference: Reference,
    pub cases: Vec<Case>,
}

/// A manifest could not be read or written.
#[derive(Debug, Error)]
pub enum ManifestError {
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error("manifest TOML: {0}")]
    Toml(#[from] toml::de::Error),
    #[error("manifest TOML: {0}")]
    TomlSerialize(String),
}

impl Manifest {
    /// Loads a manifest.
    ///
    /// # Errors
    ///
    /// Returns [`ManifestError`] when the file cannot be read or parsed.
    pub fn load(path: &Path) -> Result<Self, ManifestError> {
        let text = std::fs::read_to_string(path)?;
        Ok(toml::from_str(&text)?)
    }

    /// Saves a manifest with cases sorted by id, so the file is stable.
    ///
    /// # Errors
    ///
    /// Returns [`ManifestError`] when serialization or the write fails.
    pub fn save(&self, path: &Path) -> Result<(), ManifestError> {
        let mut manifest = self.clone();
        manifest.cases.sort_by(|a, b| a.id.cmp(&b.id));
        let text = toml::to_string_pretty(&manifest)
            .map_err(|e| ManifestError::TomlSerialize(e.to_string()))?;
        std::fs::write(path, text)?;
        Ok(())
    }
}

/// A stable, file-safe id for one case.
#[must_use]
#[allow(clippy::too_many_arguments)]
pub fn case_id(
    suite: &str,
    models: &[String],
    entry: EntryMode,
    printer: &str,
    print: &str,
    filament: &str,
    overrides: &BTreeMap<String, String>,
    args: &[String],
) -> String {
    let stems: Vec<String> = models
        .iter()
        .map(|model| {
            Path::new(model)
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    let mut hash = Sha256::new();
    for part in [suite, printer, print, filament, entry.as_str()] {
        hash.update(part.as_bytes());
        hash.update([0]);
    }
    for model in models {
        hash.update(model.as_bytes());
        hash.update([0]);
    }
    for (key, value) in overrides {
        hash.update(key.as_bytes());
        hash.update([1]);
        hash.update(value.as_bytes());
        hash.update([0]);
    }
    for arg in args {
        hash.update(arg.as_bytes());
        hash.update([1]);
    }
    let digest = format!("{:x}", hash.finalize());
    format!(
        "{suite}/{}/{}/{}/{}/{}-{}",
        stems.join("+"),
        slug(printer),
        slug(print),
        slug(filament),
        entry.as_str(),
        &digest[..8]
    )
}

/// Lowercase ASCII letters and digits; every other run becomes one dash.
#[must_use]
pub fn slug(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut dash = false;
    for character in value.chars() {
        if character.is_ascii_alphanumeric() {
            out.push(character.to_ascii_lowercase());
            dash = false;
        } else if !dash {
            out.push('-');
            dash = true;
        }
    }
    out.trim_matches('-').to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diff::Scope;

    fn reference() -> Reference {
        Reference {
            prusaslicer: "2.9.7".into(),
            flatpak_runtime: "org.gnome.Platform/x86_64/50".into(),
            bundle_version: "2.5.16".into(),
            bundle_sha256: "9ec670360fbd7610370f903b7bc1bac567ae8224ba343e7e51f5585bb41d30e936"
                .into(),
        }
    }

    fn case(id: &str) -> Case {
        Case {
            id: id.into(),
            suite: "smoke".into(),
            models: vec!["models/cube-12mm.stl".into()],
            entry: EntryMode::Presets,
            printer: "Original Prusa MK4 Input Shaper 0.4 nozzle".into(),
            print: "0.20mm SPEED @MK4IS 0.4".into(),
            filament: "Prusament PLA @PGIS".into(),
            overrides: BTreeMap::new(),
            args: Vec::new(),
            tier: Tier::Core,
            gate: Gate::default(),
            sha256: None,
        }
    }

    #[test]
    fn manifest_round_trips_and_sorts() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("manifest.toml");
        let manifest = Manifest {
            reference: reference(),
            cases: vec![case("b"), case("a")],
        };
        manifest.save(&path).unwrap();
        let loaded = Manifest::load(&path).unwrap();
        assert_eq!(
            loaded
                .cases
                .iter()
                .map(|c| c.id.as_str())
                .collect::<Vec<_>>(),
            ["a", "b"]
        );
        assert_eq!(loaded.reference, reference());
        assert_eq!(loaded.cases[0].gate, Gate::default());
        assert_eq!(loaded.cases[0].tier, Tier::Core);
    }

    #[test]
    fn case_id_is_stable_and_file_safe() {
        let mut overrides = BTreeMap::new();
        overrides.insert("fill_density".to_owned(), "0%".to_owned());
        let id = case_id(
            "perimeters",
            &["models/box-20.stl".into()],
            EntryMode::Presets,
            "Original Prusa MINI & MINI+",
            "0.20mm SPEED",
            "Prusament PLA",
            &overrides,
            &[],
        );
        assert!(id.contains("original-prusa-mini-mini"), "{id}");
        assert_eq!(
            id,
            case_id(
                "perimeters",
                &["models/box-20.stl".into()],
                EntryMode::Presets,
                "Original Prusa MINI & MINI+",
                "0.20mm SPEED",
                "Prusament PLA",
                &overrides,
                &[]
            )
        );
        assert!(
            id.chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "/-+".contains(c)),
            "{id}"
        );
        overrides.insert("fill_density".to_owned(), "15%".to_owned());
        let other = case_id(
            "perimeters",
            &["models/box-20.stl".into()],
            EntryMode::Presets,
            "Original Prusa MINI & MINI+",
            "0.20mm SPEED",
            "Prusament PLA",
            &overrides,
            &[],
        );
        assert_ne!(id, other);
    }

    #[test]
    fn scope_and_gate_defaults_are_the_strict_gate() {
        let gate = Gate::default();
        assert_eq!(gate.mask, MaskLevel::Strict);
        assert_eq!(gate.sections.len(), Scope::all().0.len());
    }
}
