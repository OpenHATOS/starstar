//! The `PrusaSlicer` 2.9.7 print configuration schema.
//!
//! The data is dumped from `print_config_def` of the pinned 2.9.7 sources. It
//! is the single source for option keys, types, defaults and enum values used
//! by the native slicer.

pub mod condition;
pub mod custom_gcode;
pub mod flat;
pub mod float;
pub mod ini;
pub mod install;
pub mod placeholder;
pub mod preset;
pub mod value;

use std::collections::BTreeMap;
use std::sync::LazyLock;

use serde::Deserialize;

/// The value type of a configuration option.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OptionType {
    None,
    Float,
    Floats,
    Int,
    Ints,
    String,
    Strings,
    Percent,
    Percents,
    FloatOrPercent,
    FloatsOrPercents,
    Point,
    Points,
    Point3,
    Bool,
    Bools,
    Enum,
    Enums,
}

/// One option definition.
#[derive(Debug, Clone, Deserialize)]
pub struct OptionDef {
    pub key: String,
    #[serde(rename = "type")]
    pub option_type: OptionType,
    pub nullable: bool,
    /// The default value in `PrusaSlicer`'s serialized form.
    pub default: String,
    pub cli: String,
    pub min: f32,
    pub max: f32,
    pub gui_type: i32,
    #[serde(default)]
    pub enum_values: Vec<String>,
    #[serde(default)]
    pub enum_labels: Vec<String>,
}

impl OptionDef {
    /// Whether the option stores a vector of values.
    #[must_use]
    pub fn is_vector(&self) -> bool {
        matches!(
            self.option_type,
            OptionType::Floats
                | OptionType::Ints
                | OptionType::Strings
                | OptionType::Percents
                | OptionType::FloatsOrPercents
                | OptionType::Points
                | OptionType::Bools
                | OptionType::Enums
        )
    }

    /// Whether the option is an enumeration.
    #[must_use]
    pub fn is_enum(&self) -> bool {
        matches!(self.option_type, OptionType::Enum | OptionType::Enums)
    }
}

/// All print configuration options of `PrusaSlicer` 2.9.7, keyed by name.
#[derive(Debug)]
pub struct Schema {
    options: BTreeMap<String, OptionDef>,
}

impl Schema {
    fn from_json(text: &str) -> Self {
        let defs: Vec<OptionDef> = serde_json::from_str(text).expect("valid schema JSON");
        let mut options = BTreeMap::new();
        for def in defs {
            let previous = options.insert(def.key.clone(), def);
            assert!(previous.is_none(), "duplicate option key");
        }
        Self { options }
    }

    /// Looks up one option.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&OptionDef> {
        self.options.get(key)
    }

    /// Iterates over every option in key order.
    pub fn options(&self) -> impl Iterator<Item = &OptionDef> {
        self.options.values()
    }

    /// Number of options.
    #[must_use]
    pub fn len(&self) -> usize {
        self.options.len()
    }

    /// Whether no options are defined.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.options.is_empty()
    }
}

static SCHEMA: LazyLock<Schema> =
    LazyLock::new(|| Schema::from_json(include_str!("../data/schema.json")));

/// The process-wide schema.
#[must_use]
pub fn schema() -> &'static Schema {
    &SCHEMA
}
