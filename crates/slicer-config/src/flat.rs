//! Flat configuration composition and INI output for the CLI's `--save`.

use std::collections::BTreeMap;

use crate::preset::{BundleError, PresetBundle};
use crate::schema;
use crate::value::{self, Value, ValueError};

/// The resolved flat configuration of one print/filament/printer triple.
#[derive(Debug, Clone, PartialEq)]
pub struct FlatConfig {
    values: BTreeMap<String, Value>,
}

impl FlatConfig {
    /// Builds the flat configuration the way `load_full_print_config` and
    /// `normalize_fdm` do.
    ///
    /// # Errors
    ///
    /// Returns [`FlatError`] for missing presets, inheritance problems and
    /// values that do not parse.
    pub fn new(
        bundle: &PresetBundle,
        print: &str,
        filament: &str,
        printer: &str,
    ) -> Result<Self, FlatError> {
        let mut config = Self {
            values: defaults()?,
        };
        config.apply(bundle, "print", print)?;
        config.apply(bundle, "printer", printer)?;
        let num_extruders = config
            .float_count("nozzle_diameter")
            .ok_or_else(|| FlatError::Missing("nozzle_diameter".to_owned()))?;
        config.apply(bundle, "filament", filament)?;
        if num_extruders == 1 {
            if matches!(config.get("extruder_colour"), Some(Value::Strings(values)) if values.is_empty())
            {
                config.values.insert(
                    "extruder_colour".to_owned(),
                    Value::Strings(vec![String::new()]),
                );
            }
            if let Some(Value::Floats(values)) = config.values.get_mut("wiping_volumes_matrix") {
                values.truncate(1);
            }
        }
        config.normalize_fdm(num_extruders);
        config.set_settings_ids(print, filament, printer);
        config.set_cummulative_printers(bundle, print, filament);
        for key in [
            "compatible_prints",
            "compatible_prints_condition",
            "compatible_printers",
            "compatible_printers_condition",
            "inherits",
        ] {
            config.values.remove(key);
        }
        Ok(config)
    }

    /// One value.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.values.get(key)
    }

    /// Applies explicit key/value overrides, as the CLI does for `--set`.
    ///
    /// # Errors
    ///
    /// Returns [`FlatError`] for unknown keys or values that do not parse.
    pub fn apply_overrides(
        &mut self,
        overrides: &BTreeMap<String, String>,
    ) -> Result<(), FlatError> {
        let schema = schema();
        let mut parsed = BTreeMap::new();
        for (key, raw) in overrides {
            let def = schema
                .get(key)
                .ok_or_else(|| FlatError::Missing(key.clone()))?;
            let value =
                value::parse(def, raw).map_err(|error| FlatError::Value(key.clone(), error))?;
            parsed.insert(key.clone(), value);
        }
        self.values.extend(parsed);
        self.normalize_fdm(self.float_count("nozzle_diameter").unwrap_or(1));
        Ok(())
    }

    /// Parse a saved flat INI (the `--save` format).
    ///
    /// # Errors
    ///
    /// Returns [`FlatError`] for malformed lines or values that do not parse.
    pub fn from_ini(text: &str) -> Result<Self, FlatError> {
        let schema = schema();
        let mut values = BTreeMap::new();
        for (index, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((key, raw)) = line.split_once('=') else {
                return Err(FlatError::Ini(index + 1, line.to_owned()));
            };
            let key = key.trim();
            let raw = raw.trim();
            let value = match schema.get(key) {
                Some(def) => value::parse(def, raw)
                    .map_err(|error| FlatError::Value(key.to_owned(), error))?,
                None => Value::Raw(raw.to_owned()),
            };
            values.insert(key.to_owned(), value);
        }
        Ok(Self { values })
    }

    /// Write the trailing `; key = value` config block.
    ///
    /// Unlike `PrusaSlicer`, this excludes print-host Digest credentials.
    ///
    /// # Errors
    ///
    /// Returns [`FlatError`] when a value cannot be serialized.
    pub fn config_block(&self) -> Result<String, FlatError> {
        let mut out = String::from("; prusaslicer_config = begin\n");
        for (key, value) in &self.values {
            if matches!(
                key.as_str(),
                "print_host"
                    | "printhost_apikey"
                    | "printhost_cafile"
                    | "printhost_user"
                    | "printhost_password"
            ) {
                continue;
            }
            let binary = Value::Bool(false);
            let value = if key == "binary_gcode" {
                &binary
            } else {
                value
            };
            out.push_str("; ");
            out.push_str(key);
            out.push_str(" = ");
            out.push_str(&value::serialize(value).map_err(FlatError::Serialize)?);
            out.push('\n');
        }
        out.push_str("; prusaslicer_config = end\n");
        Ok(out)
    }

    /// Write the flat INI, sorted by key.
    ///
    /// # Errors
    ///
    /// Returns [`FlatError`] when a value cannot be serialized.
    pub fn to_ini(&self) -> Result<String, FlatError> {
        let mut out = String::new();
        for (key, value) in &self.values {
            out.push_str(key);
            out.push_str(" = ");
            out.push_str(&value::serialize(value).map_err(FlatError::Serialize)?);
            out.push('\n');
        }
        Ok(out)
    }

    fn apply(&mut self, bundle: &PresetBundle, kind: &str, name: &str) -> Result<(), FlatError> {
        let preset = bundle.resolve(kind, name)?;
        let schema = schema();
        let groups = category_defaults()?;
        let defaults = groups
            .get(kind)
            .ok_or_else(|| FlatError::Missing(format!("{kind} defaults")))?;
        for (key, raw) in defaults {
            let Some(def) = schema.get(key) else { continue };
            let value =
                value::parse(def, raw).map_err(|error| FlatError::Value(key.clone(), error))?;
            self.values.insert(key.clone(), value);
        }
        let keys: Vec<&String> = defaults.keys().collect();
        for (key, raw) in &preset.values {
            if !keys.contains(&key) {
                continue;
            }
            let Some(def) = schema.get(key) else {
                continue;
            };
            let value =
                value::parse(def, raw).map_err(|error| FlatError::Value(key.clone(), error))?;
            self.values.insert(key.clone(), value);
        }
        if kind == "filament" {
            self.resize_filament_vectors(&keys);
        }
        Ok(())
    }

    fn resize_filament_vectors(&mut self, keys: &[&String]) {
        let count = self.float_count("nozzle_diameter").unwrap_or(1);
        let keys: Vec<String> = keys.iter().map(|key| (*key).clone()).collect();
        for key in keys {
            let Some(current) = self.values.get_mut(&key) else {
                continue;
            };
            let fallback = current.clone();
            resize_vector(current, fallback, count);
        }
    }

    fn float_count(&self, key: &str) -> Option<usize> {
        match self.values.get(key) {
            Some(Value::Floats(values)) => Some(values.len()),
            _ => None,
        }
    }

    fn int(&self, key: &str) -> Option<i32> {
        match self.values.get(key) {
            Some(Value::Int(Some(value))) => Some(*value),
            _ => None,
        }
    }

    fn set_int(&mut self, key: &str, value: i32) {
        self.values.insert(key.to_owned(), Value::Int(Some(value)));
    }

    fn float(&self, key: &str) -> Option<f64> {
        match self.values.get(key) {
            Some(Value::Float(Some(value))) => Some(*value),
            _ => None,
        }
    }

    fn set_float(&mut self, key: &str, value: f64) {
        self.values
            .insert(key.to_owned(), Value::Float(Some(value)));
    }

    fn set_bools_false(&mut self, key: &str) {
        if let Some(Value::Bools(values)) = self.values.get_mut(key) {
            values.fill(Some(false));
        } else if let Some(Value::Bool(value)) = self.values.get_mut(key) {
            *value = false;
        }
    }

    fn normalize_fdm(&mut self, num_extruders: usize) {
        if let Some(extruder) = self.int("extruder") {
            self.values.remove("extruder");
            if extruder != 0 {
                if !self.values.contains_key("infill_extruder") {
                    self.set_int("infill_extruder", extruder);
                }
                if !self.values.contains_key("perimeter_extruder") {
                    self.set_int("perimeter_extruder", extruder);
                }
            }
        }
        if let Some(extruder) = self.int("wipe_tower_extruder")
            && (extruder < 0 || extruder > i32::try_from(num_extruders).unwrap_or(i32::MAX))
        {
            self.set_int("wipe_tower_extruder", 0);
        }
        if !self.values.contains_key("solid_infill_extruder")
            && let Some(extruder) = self.int("infill_extruder")
        {
            self.set_int("solid_infill_extruder", extruder);
        }
        if let Some(extruder) = self.int("bed_temperature_extruder")
            && (extruder < 0 || extruder > i32::try_from(num_extruders).unwrap_or(i32::MAX))
        {
            self.set_int("bed_temperature_extruder", 0);
        }
        if matches!(self.values.get("spiral_vase"), Some(Value::Bool(true))) {
            self.set_bools_false("retract_layer_change");
            self.set_bools_false("filament_retract_layer_change");
            self.set_int("perimeters", 1);
            self.set_int("top_solid_layers", 0);
            self.values
                .insert("fill_density".to_owned(), Value::Percent(Some(0.0)));
        }
        for key in [
            "gcode_resolution",
            "min_bead_width",
            "wall_transition_length",
        ] {
            if let Some(value) = self.float(key) {
                self.set_float(key, value.max(0.001));
            } else if let Some(Value::FloatOrPercent(Some(value))) = self.values.get_mut(key) {
                value.value = value.value.max(0.001);
            }
        }
    }

    fn set_cummulative_printers(&mut self, bundle: &PresetBundle, print: &str, filament: &str) {
        let get = |kind: &str, name: &str| {
            bundle
                .resolve(kind, name)
                .ok()
                .and_then(|preset| {
                    preset
                        .get("compatible_printers_condition")
                        .map(str::to_owned)
                })
                .unwrap_or_default()
        };
        let conditions = vec![get("print", print), get("filament", filament)];
        if conditions.iter().any(|value| !value.is_empty()) {
            self.values.insert(
                "compatible_printers_condition_cummulative".to_owned(),
                Value::Strings(conditions),
            );
        }
        self.values
            .entry("physical_printer_settings_id".to_owned())
            .or_insert_with(|| Value::String(String::new()));
    }

    fn set_settings_ids(&mut self, print: &str, filament: &str, printer: &str) {
        self.values.insert(
            "print_settings_id".to_owned(),
            Value::String(print.to_owned()),
        );
        self.values.insert(
            "filament_settings_id".to_owned(),
            Value::Strings(vec![filament.to_owned()]),
        );
        self.values.insert(
            "printer_settings_id".to_owned(),
            Value::String(printer.to_owned()),
        );
    }
}

fn category_defaults() -> Result<BTreeMap<String, BTreeMap<String, String>>, FlatError> {
    serde_json::from_str(include_str!("../data/category_defaults.json"))
        .map_err(|error| FlatError::Defaults(error.to_string()))
}

#[allow(clippy::match_same_arms)]
fn resize_vector(vector: &mut Value, fallback: Value, count: usize) {
    match (vector, fallback) {
        (Value::Floats(values), Value::Floats(fallback)) => {
            values.resize(count, fallback.first().copied().flatten());
        }
        (Value::Ints(values), Value::Ints(fallback)) => {
            values.resize(count, fallback.first().copied().flatten());
        }
        (Value::Strings(values), Value::Strings(fallback)) => {
            values.resize(count, fallback.first().cloned().unwrap_or_default());
        }
        (Value::Bools(values), Value::Bools(fallback)) => {
            values.resize(count, fallback.first().copied().flatten());
        }
        (Value::Percents(values), Value::Percents(fallback)) => {
            values.resize(count, fallback.first().copied().flatten());
        }
        (Value::FloatsOrPercents(values), Value::FloatsOrPercents(fallback)) => {
            values.resize(count, fallback.first().copied().flatten());
        }
        (Value::Enums(values), Value::Enums(fallback)) => {
            values.resize(count, fallback.first().cloned().unwrap_or_default());
        }
        _ => {}
    }
}

fn defaults() -> Result<BTreeMap<String, Value>, FlatError> {
    let raw: BTreeMap<String, String> =
        serde_json::from_str(include_str!("../data/full_defaults.json"))
            .map_err(|error| FlatError::Defaults(error.to_string()))?;
    let schema = schema();
    let mut values = BTreeMap::new();
    for (key, text) in raw {
        let def = schema
            .get(&key)
            .ok_or_else(|| FlatError::Missing(key.clone()))?;
        let value =
            value::parse(def, &text).map_err(|error| FlatError::Value(key.clone(), error))?;
        values.insert(key, value);
    }
    Ok(values)
}

/// Why a flat configuration could not be produced.
#[derive(Debug, thiserror::Error)]
pub enum FlatError {
    #[error(transparent)]
    Preset(#[from] BundleError),
    #[error("default value for {0:?} missing from the schema")]
    Missing(String),
    #[error("default table: {0}")]
    Defaults(String),
    #[error("option {0:?}: {1}")]
    Value(String, ValueError),
    #[error("serialize: {0}")]
    Serialize(ValueError),
    #[error("line {0}: malformed INI line {1:?}")]
    Ini(usize, String),
}
