//! Custom G-code section expansion for `PrusaSlicer` 2.9.7.
//!
//! Lookup follows `GCode::placeholder_parser_process`: per-section variables
//! (the `config_override` argument) are visible first, then the caller's
//! configuration. Geometry and per-point values are caller inputs; this
//! module does not compute them.

use std::collections::BTreeMap;

use crate::placeholder::{ConfigView, Context, PlaceholderError, process};
use crate::value::Value;

/// Per-section variables over a configuration, without cloning values.
pub struct Overlay<'a, C: ConfigView + ?Sized> {
    variables: &'a BTreeMap<String, Value>,
    config: &'a C,
}

impl<C: ConfigView + ?Sized> ConfigView for Overlay<'_, C> {
    fn get(&self, key: &str) -> Option<&Value> {
        self.variables.get(key).or_else(|| self.config.get(key))
    }
}

/// A custom G-code section, matching `s_CustomGcodeSpecificPlaceholders`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Section {
    /// Printer start script.
    Start,
    /// Printer end script.
    End,
    /// Filament start script for one extruder.
    StartFilament,
    /// Filament end script for one extruder.
    EndFilament,
    /// Script emitted before a layer change.
    BeforeLayer,
    /// Script emitted after a layer change.
    Layer,
    /// Tool-change script.
    Toolchange,
    /// Color-change script.
    ColorChange,
}

impl Section {
    /// The option key of this section in the printer configuration.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Start => "start_gcode",
            Self::End => "end_gcode",
            Self::StartFilament => "start_filament_gcode",
            Self::EndFilament => "end_filament_gcode",
            Self::BeforeLayer => "before_layer_gcode",
            Self::Layer => "layer_gcode",
            Self::Toolchange => "toolchange_gcode",
            Self::ColorChange => "color_change_gcode",
        }
    }

    /// Variables the caller supplies for this section.
    ///
    /// These are the keys `GCode.cpp` puts in the per-call override, plus the
    /// geometry keys set on the parser before start G-code. They are not
    /// computed here.
    #[must_use]
    pub const fn variables(self) -> &'static [&'static str] {
        match self {
            Self::Start => &[
                "first_layer_print_min",
                "first_layer_print_max",
                "first_layer_print_size",
                "first_layer_print_convex_hull",
                "print_bed_min",
                "print_bed_max",
                "print_bed_size",
                "initial_tool",
                "initial_extruder",
                "current_extruder",
                "total_layer_count",
                "current_object_idx",
                "has_wipe_tower",
                "has_single_extruder_multi_material_priming",
                "total_toolchanges",
                "num_extruders",
                "is_extruder_used",
                "first_layer_bed_temperature",
            ],
            Self::End | Self::StartFilament | Self::EndFilament => &[
                "layer_num",
                "layer_z",
                "max_layer_z",
                "filament_extruder_id",
            ],
            Self::BeforeLayer | Self::Layer => &["layer_num", "layer_z", "max_layer_z"],
            Self::Toolchange => &[
                "layer_num",
                "layer_z",
                "max_layer_z",
                "previous_extruder",
                "next_extruder",
                "toolchange_z",
            ],
            Self::ColorChange => &["color_change_extruder"],
        }
    }
}

/// Expands one custom G-code section.
///
/// `variables` hide keys of the same name in `config`. Set
/// [`Context::set_extruder_id`] for legacy `[vector]` indexing.
///
/// # Errors
///
/// Returns [`PlaceholderError`] when the template is not valid 2.9.7
/// placeholder text. The message starts with `Parsing error at line N:`.
#[must_use = "expansion errors must be handled"]
pub fn expand_section(
    template: &str,
    variables: &BTreeMap<String, Value>,
    config: &impl ConfigView,
    ctx: &mut Context,
) -> Result<String, PlaceholderError> {
    let overlay = Overlay { variables, config };
    process(template, &overlay, ctx)
}

/// Facade for the section wrappers.
#[derive(Debug, Default, Clone, Copy)]
pub struct SectionExpander;

impl SectionExpander {
    /// Expands `template` with section variables over `config`.
    ///
    /// # Errors
    ///
    /// Returns [`PlaceholderError`] on a syntax or runtime error.
    pub fn expand(
        template: &str,
        variables: &BTreeMap<String, Value>,
        config: &impl ConfigView,
        ctx: &mut Context,
    ) -> Result<String, PlaceholderError> {
        expand_section(template, variables, config, ctx)
    }
}

/// Expands `start_gcode`.
///
/// The caller supplies the geometry keys listed by [`Section::variables`] for
/// [`Section::Start`], including `first_layer_print_min` and `print_bed_max`.
///
/// # Errors
///
/// Returns [`PlaceholderError`] on a syntax or runtime error.
pub fn start_gcode(
    template: &str,
    variables: &BTreeMap<String, Value>,
    config: &impl ConfigView,
    ctx: &mut Context,
) -> Result<String, PlaceholderError> {
    expand_section(template, variables, config, ctx)
}

/// Expands `end_gcode`.
///
/// The caller supplies `layer_num`, `layer_z`, `max_layer_z`, and
/// `filament_extruder_id`.
///
/// # Errors
///
/// Returns [`PlaceholderError`] on a syntax or runtime error.
pub fn end_gcode(
    template: &str,
    variables: &BTreeMap<String, Value>,
    config: &impl ConfigView,
    ctx: &mut Context,
) -> Result<String, PlaceholderError> {
    expand_section(template, variables, config, ctx)
}

/// Expands `start_filament_gcode`.
///
/// The caller supplies `layer_num`, `layer_z`, `max_layer_z`, and
/// `filament_extruder_id`.
///
/// # Errors
///
/// Returns [`PlaceholderError`] on a syntax or runtime error.
pub fn start_filament_gcode(
    template: &str,
    variables: &BTreeMap<String, Value>,
    config: &impl ConfigView,
    ctx: &mut Context,
) -> Result<String, PlaceholderError> {
    expand_section(template, variables, config, ctx)
}

/// Expands `end_filament_gcode`.
///
/// The caller supplies `layer_num`, `layer_z`, `max_layer_z`, and
/// `filament_extruder_id`.
///
/// # Errors
///
/// Returns [`PlaceholderError`] on a syntax or runtime error.
pub fn end_filament_gcode(
    template: &str,
    variables: &BTreeMap<String, Value>,
    config: &impl ConfigView,
    ctx: &mut Context,
) -> Result<String, PlaceholderError> {
    expand_section(template, variables, config, ctx)
}

/// Expands `before_layer_gcode`.
///
/// The caller supplies `layer_num`, `layer_z`, and `max_layer_z`.
///
/// # Errors
///
/// Returns [`PlaceholderError`] on a syntax or runtime error.
pub fn before_layer_gcode(
    template: &str,
    variables: &BTreeMap<String, Value>,
    config: &impl ConfigView,
    ctx: &mut Context,
) -> Result<String, PlaceholderError> {
    expand_section(template, variables, config, ctx)
}

/// Expands `layer_gcode`.
///
/// The caller supplies `layer_num`, `layer_z`, and `max_layer_z`.
///
/// # Errors
///
/// Returns [`PlaceholderError`] on a syntax or runtime error.
pub fn layer_gcode(
    template: &str,
    variables: &BTreeMap<String, Value>,
    config: &impl ConfigView,
    ctx: &mut Context,
) -> Result<String, PlaceholderError> {
    expand_section(template, variables, config, ctx)
}

/// Expands `toolchange_gcode`.
///
/// The caller supplies `previous_extruder`, `next_extruder`, `toolchange_z`,
/// `layer_num`, `layer_z`, and `max_layer_z`.
///
/// # Errors
///
/// Returns [`PlaceholderError`] on a syntax or runtime error.
pub fn toolchange_gcode(
    template: &str,
    variables: &BTreeMap<String, Value>,
    config: &impl ConfigView,
    ctx: &mut Context,
) -> Result<String, PlaceholderError> {
    expand_section(template, variables, config, ctx)
}

/// Expands `color_change_gcode`.
///
/// The caller supplies `color_change_extruder`.
///
/// # Errors
///
/// Returns [`PlaceholderError`] on a syntax or runtime error.
pub fn color_change_gcode(
    template: &str,
    variables: &BTreeMap<String, Value>,
    config: &impl ConfigView,
    ctx: &mut Context,
) -> Result<String, PlaceholderError> {
    expand_section(template, variables, config, ctx)
}
