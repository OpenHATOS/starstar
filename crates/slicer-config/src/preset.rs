//! Vendor bundle loading and preset inheritance.

use std::collections::{BTreeMap, BTreeSet};

use crate::condition::{ConditionError, evaluate_config};
use crate::ini::{Ini, IniError};
use crate::install::InstalledProfiles;
use crate::schema;
use crate::value::{ValueError, unescape_strings};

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

/// Whether a preset lists or accepts a target preset.
///
/// An explicit `list_key` list wins over the `condition_key` condition, as in
/// `Preset::is_compatible_with_print` and `is_compatible_with_printer`.
///
/// # Errors
///
/// Returns [`CompatError`] when the list or the condition cannot be read.
pub fn is_compatible_with(
    preset: &ResolvedPreset,
    list_key: &str,
    condition_key: &str,
    target: &str,
    context: &BTreeMap<String, String>,
) -> Result<bool, CompatError> {
    let listed = unescape_strings(preset.get(list_key).unwrap_or(""))?;
    if listed.is_empty() {
        let condition = preset.get(condition_key).unwrap_or("");
        if condition.trim().is_empty() {
            Ok(true)
        } else {
            Ok(evaluate_config(condition, context)?)
        }
    } else {
        Ok(listed.iter().any(|name| name == target))
    }
}

/// Why a preset compatibility check failed.
#[derive(Debug, thiserror::Error)]
pub enum CompatError {
    #[error(transparent)]
    Value(#[from] ValueError),
    #[error(transparent)]
    Condition(#[from] ConditionError),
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

    /// Loads sectionless user presets from the print, filament, and printer directories.
    /// System presets with the same name take precedence.
    ///
    /// # Errors
    ///
    /// Returns [`BundleError`] if a preset directory or file cannot be read or parsed.
    pub fn load_user_presets(&mut self, datadir: &std::path::Path) -> Result<(), BundleError> {
        let mut pending = Vec::new();
        let mut names = BTreeSet::new();
        for kind in ["print", "filament", "printer"] {
            let dir = datadir.join(kind);
            let entries = match std::fs::read_dir(dir) {
                Ok(entries) => entries,
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
                Err(err) => return Err(err.into()),
            };
            for entry in entries {
                let path = entry?.path();
                if !path
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("ini"))
                {
                    continue;
                }
                let Some(name) = path.file_stem().and_then(|name| name.to_str()) else {
                    continue;
                };
                if self.contains(kind, name) {
                    continue;
                }
                let full = format!("{kind}:{name}");
                if !names.insert(full.clone()) {
                    return Err(BundleError::DuplicatePreset(full));
                }
                let values = Ini::parse_flat(&std::fs::read_to_string(&path)?)?;
                pending.push((full, values));
            }
        }
        pending.sort_by(|a, b| a.0.cmp(&b.0));
        for (name, section) in pending {
            self.ini.insert_section(name, section);
        }
        Ok(())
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

    /// Resolves a preset through its inheritance chain.
    ///
    /// # Errors
    ///
    /// Returns [`BundleError`] for missing presets or inheritance cycles.
    pub fn resolve(&self, kind: &str, name: &str) -> Result<ResolvedPreset, BundleError> {
        let mut visiting = BTreeSet::new();
        let mut cache = BTreeMap::new();
        let values = self.resolve_into(kind, name, &mut visiting, &mut cache)?;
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
        visiting: &mut BTreeSet<String>,
        cache: &mut BTreeMap<String, BTreeMap<String, String>>,
    ) -> Result<BTreeMap<String, String>, BundleError> {
        let full = format!("{kind}:{name}");
        if let Some(values) = cache.get(&full) {
            return Ok(values.clone());
        }
        if visiting.len() >= 256 {
            return Err(BundleError::InheritanceTooDeep);
        }
        if !visiting.insert(full.clone()) {
            return Err(BundleError::Cycle(full));
        }
        let section = self
            .section(kind, name)
            .ok_or_else(|| BundleError::MissingPreset(full.clone()))?;
        let mut values = BTreeMap::new();
        if let Some(inherits) = section.get("inherits") {
            for parent in inheritance_names(inherits)? {
                if !parent.is_empty() {
                    let mut inherited = self.resolve_into(kind, &parent, visiting, cache)?;
                    // `renamed_from` only makes sense on a concrete preset.
                    inherited.remove("renamed_from");
                    values.extend(inherited);
                }
            }
        }
        for (key, value) in section {
            if key == "inherits" {
                continue;
            }
            let merged = values
                .get(key)
                .filter(|_| key.starts_with("custom_parameters_"))
                .map_or_else(|| value.clone(), |parent| merge_json(parent, value));
            values.insert(key.clone(), merged);
        }
        visiting.remove(&full);
        cache.insert(full, values.clone());
        Ok(values)
    }

    /// Names of filament presets installed for the given app configuration.
    ///
    /// With an explicit `[filaments]` list, only the listed names are
    /// installed. Otherwise a filament is installed when it is compatible with
    /// some installed FFF printer, as in `load_installed_filaments`.
    ///
    /// # Errors
    ///
    /// Returns [`BundleError`] when a preset cannot be resolved or checked.
    pub fn installed_filaments(
        &self,
        installed: &InstalledProfiles,
    ) -> Result<BTreeSet<String>, BundleError> {
        let names = self.selectable_names("filament");
        if let Some(listed) = installed.listed_filaments() {
            let mut out = BTreeSet::new();
            for name in names {
                if listed.contains(&name) {
                    out.insert(name);
                    continue;
                }
                let preset = self.resolve("filament", &name)?;
                let renamed = unescape_strings(preset.get("renamed_from").unwrap_or(""))?;
                if renamed.iter().any(|old| listed.contains(old)) {
                    out.insert(name);
                }
            }
            return Ok(out);
        }
        let mut defaults = BTreeMap::new();
        for def in schema().options() {
            defaults.insert(def.key.clone(), def.default.clone());
        }
        let mut contexts = Vec::new();
        for name in self.selectable_names("printer") {
            let printer = self.resolve("printer", &name)?;
            if printer.get("printer_technology").unwrap_or("FFF") != "FFF" {
                continue;
            }
            let model = printer.get("printer_model").unwrap_or("");
            let variant = printer.get("printer_variant").unwrap_or("");
            if installed.printer_installed(model, variant) {
                let mut context = defaults.clone();
                context.extend(printer.values.clone());
                context.insert("printer_preset".to_owned(), name.clone());
                contexts.push((name, context));
            }
        }
        let mut out = BTreeSet::new();
        for name in names {
            let filament = self.resolve("filament", &name)?;
            for (printer, context) in &contexts {
                // `is_compatible_with_printer` treats an expression error as
                // compatible with everything, but a malformed list stays an
                // error.
                match is_compatible_with(
                    &filament,
                    "compatible_printers",
                    "compatible_printers_condition",
                    printer,
                    context,
                ) {
                    Ok(true) | Err(CompatError::Condition(_)) => {
                        out.insert(name);
                        break;
                    }
                    Ok(false) => {}
                    Err(error) => return Err(error.into()),
                }
            }
        }
        Ok(out)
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

/// Merges two custom-parameter JSON objects with the child winning, as
/// `merge_json` does.
fn merge_json(parent: &str, child: &str) -> String {
    if parent.is_empty() {
        return child.to_owned();
    }
    if child.is_empty() {
        return parent.to_owned();
    }
    let (Ok(mut bottom), Ok(top)) = (
        serde_json::from_str::<serde_json::Value>(parent),
        serde_json::from_str::<serde_json::Value>(child),
    ) else {
        return child.to_owned();
    };
    if !bottom.is_object() || !top.is_object() {
        return child.to_owned();
    }
    merge_patch(&mut bottom, top);
    serde_json::to_string(&bottom).unwrap_or_else(|_| child.to_owned())
}

/// RFC 7386 merge patch, as `nlohmann::json::merge_patch`.
fn merge_patch(bottom: &mut serde_json::Value, top: serde_json::Value) {
    let serde_json::Value::Object(top) = top else {
        *bottom = top;
        return;
    };
    if !bottom.is_object() {
        *bottom = serde_json::Value::Object(serde_json::Map::new());
    }
    let serde_json::Value::Object(bottom) = bottom else {
        return;
    };
    for (key, value) in top {
        if value.is_null() {
            bottom.remove(&key);
        } else {
            merge_patch(bottom.entry(key).or_insert(serde_json::Value::Null), value);
        }
    }
}

fn inheritance_names(text: &str) -> Result<Vec<String>, ValueError> {
    let mut names = Vec::new();
    let mut start = 0;
    let mut quoted = false;
    let mut escaped = false;
    for (index, ch) in text
        .char_indices()
        .chain(std::iter::once((text.len(), ';')))
    {
        if escaped {
            escaped = false;
        } else if quoted && ch == '\\' {
            escaped = true;
        } else if ch == '"' && (quoted || text[start..index].trim().is_empty()) {
            quoted = !quoted;
        } else if ch == ';' && !quoted {
            let part = text[start..index].trim();
            for name in unescape_strings(part)? {
                names.push(if part.starts_with('"') {
                    name
                } else {
                    name.trim().to_owned()
                });
            }
            start = index + 1;
        }
    }
    if quoted {
        return Err(ValueError::Invalid(text.to_owned()));
    }
    Ok(names)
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
    #[error("duplicate user preset {0:?}")]
    DuplicatePreset(String),
    #[error("inheritance exceeds 256 levels")]
    InheritanceTooDeep,
    #[error("invalid inherited preset list: {0}")]
    InvalidInheritance(#[from] ValueError),
    #[error(transparent)]
    Compat(#[from] CompatError),
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fmt::Write as _;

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
    fn loads_user_presets_and_preserves_quoted_values() {
        let dir = tempfile::tempdir().unwrap();
        let print = dir.path().join("print");
        std::fs::create_dir(&print).unwrap();
        std::fs::write(
            print.join("User.ini"),
            "inherits = \"A;B\"\nend_filament_gcode = \"; end\"\n",
        )
        .unwrap();
        std::fs::write(print.join("A;B.ini"), "layer_height = 0.2\n").unwrap();
        std::fs::write(print.join("System.ini"), "layer_height = 0.9\n").unwrap();
        let mut bundle = PresetBundle::parse("[print:System]\nlayer_height = 0.1\n").unwrap();
        bundle.load_user_presets(dir.path()).unwrap();
        let user = bundle.resolve("print", "User").unwrap();
        assert_eq!(user.get("layer_height"), Some("0.2"));
        assert_eq!(user.get("end_filament_gcode"), Some("\"; end\""));
        assert_eq!(
            bundle
                .resolve("print", "System")
                .unwrap()
                .get("layer_height"),
            Some("0.1")
        );
    }

    #[test]
    fn resolves_interior_quote_in_unquoted_parent() {
        let bundle = PresetBundle::parse(
            "[print:Fast\"Mode]\nkey = yes\n[print:Child]\ninherits = Fast\"Mode\n",
        )
        .unwrap();
        assert_eq!(
            bundle.resolve("print", "Child").unwrap().get("key"),
            Some("yes")
        );
    }

    #[test]
    fn resolves_quoted_parent_whitespace() {
        let bundle =
            PresetBundle::parse("[print: A]\nkey = yes\n[print:Child]\ninherits = \" A\"\n")
                .unwrap();
        assert_eq!(
            bundle.resolve("print", "Child").unwrap().get("key"),
            Some("yes")
        );
    }

    #[test]
    fn rejects_duplicate_user_preset_names() {
        let dir = tempfile::tempdir().unwrap();
        let print = dir.path().join("print");
        std::fs::create_dir(&print).unwrap();
        std::fs::write(print.join("Same.ini"), "key = one\n").unwrap();
        std::fs::write(print.join("Same.INI"), "key = two\n").unwrap();
        let mut bundle = PresetBundle::parse("").unwrap();
        assert!(matches!(
            bundle.load_user_presets(dir.path()),
            Err(BundleError::DuplicatePreset(_))
        ));
        assert!(!bundle.contains("print", "Same"));
    }

    #[test]
    fn rejects_deep_inheritance_and_resolves_shared_ancestors() {
        let mut text = String::from("[print:P0]\nkey = value\n");
        for n in 1..40 {
            writeln!(text, "[print:P{n}]\ninherits = P{};P{}", n - 1, n - 1).unwrap();
        }
        let bundle = PresetBundle::parse(&text).unwrap();
        assert_eq!(
            bundle.resolve("print", "P39").unwrap().get("key"),
            Some("value")
        );
        for n in 40..260 {
            writeln!(text, "[print:P{n}]\ninherits = P{}", n - 1).unwrap();
        }
        assert!(matches!(
            PresetBundle::parse(&text).unwrap().resolve("print", "P259"),
            Err(BundleError::InheritanceTooDeep)
        ));
    }

    #[test]
    fn merges_custom_parameters_instead_of_replacing_them() {
        let bundle = PresetBundle::parse(
            r#"
[print:*parent*]
custom_parameters_print = {"a":1,"nested":{"x":1}}
[print:Child]
inherits = *parent*
custom_parameters_print = {"a":null,"b":2,"nested":{"y":2}}
"#,
        )
        .unwrap();
        let merged = bundle
            .resolve("print", "Child")
            .unwrap()
            .get("custom_parameters_print")
            .unwrap()
            .to_owned();
        let expected: serde_json::Value =
            serde_json::from_str(r#"{"b":2,"nested":{"x":1,"y":2}}"#).unwrap();
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&merged).unwrap(),
            expected
        );
    }

    #[test]
    fn merge_patch_replaces_non_object_targets() {
        let bundle = PresetBundle::parse(
            r#"
[print:*parent*]
custom_parameters_print = {"nested":1}
[print:Child]
inherits = *parent*
custom_parameters_print = {"nested":{"x":null,"y":2}}
"#,
        )
        .unwrap();
        let merged = bundle
            .resolve("print", "Child")
            .unwrap()
            .get("custom_parameters_print")
            .unwrap()
            .to_owned();
        let expected: serde_json::Value = serde_json::from_str(r#"{"nested":{"y":2}}"#).unwrap();
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&merged).unwrap(),
            expected
        );
    }

    #[test]
    fn installed_filaments_accept_renamed_presets() {
        let bundle = PresetBundle::parse(
            "[filament:New]\nrenamed_from = \"Old\"\n[filament:Other]\nkey = 1\n",
        )
        .unwrap();
        let installed = InstalledProfiles::parse("[filaments]\nOld = 1\n", "Vendor").unwrap();
        assert_eq!(
            bundle.installed_filaments(&installed).unwrap(),
            BTreeSet::from(["New".to_owned()])
        );
    }

    #[test]
    fn inherited_renamed_from_is_ignored() {
        let bundle = PresetBundle::parse(
            "[filament:Parent]\nrenamed_from = \"Old\"\n[filament:Child]\ninherits = Parent\n",
        )
        .unwrap();
        assert_eq!(
            bundle
                .resolve("filament", "Child")
                .unwrap()
                .get("renamed_from"),
            None
        );
        let installed = InstalledProfiles::parse("[filaments]\nOld = 1\n", "Vendor").unwrap();
        assert_eq!(
            bundle.installed_filaments(&installed).unwrap(),
            BTreeSet::from(["Parent".to_owned()])
        );
    }

    #[test]
    fn installed_filaments_tolerate_condition_errors() {
        let bundle = PresetBundle::parse(
            "[printer:P]\nprinter_model = M\nprinter_variant = 0.4\n[filament:F]\ncompatible_printers_condition = unknown_option == 1\n",
        )
        .unwrap();
        let installed =
            InstalledProfiles::parse("[vendor:Vendor]\nmodel:M = 0.4\n", "Vendor").unwrap();
        assert_eq!(
            bundle.installed_filaments(&installed).unwrap(),
            BTreeSet::from(["F".to_owned()])
        );
    }

    #[test]
    fn installed_filaments_report_malformed_lists() {
        let bundle = PresetBundle::parse(
            "[printer:P]\nprinter_model = M\nprinter_variant = 0.4\n[filament:F]\ncompatible_printers = \"unterminated\n",
        )
        .unwrap();
        let installed =
            InstalledProfiles::parse("[vendor:Vendor]\nmodel:M = 0.4\n", "Vendor").unwrap();
        assert!(matches!(
            bundle.installed_filaments(&installed),
            Err(BundleError::Compat(CompatError::Value(_)))
        ));
    }

    #[test]
    fn installed_filaments_ignore_sla_printers() {
        let bundle = PresetBundle::parse(
            r"
[printer:SL1]
printer_technology = SLA
printer_model = SL1
printer_variant = 0.4
[filament:Generic PLA]
",
        )
        .unwrap();
        let installed =
            InstalledProfiles::parse("[vendor:Vendor]\nmodel:SL1 = 0.4\n", "Vendor").unwrap();
        assert!(bundle.installed_filaments(&installed).unwrap().is_empty());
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
