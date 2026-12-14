//! `PrusaSlicer` 2.9.7 placeholder language (`{...}` macros and `[legacy]`).
//!
//! The grammar and evaluation rules follow `PlaceholderParser.cpp` of the
//! pinned 2.9.7 sources: same operator precedence, same coercion, and the
//! same suppression of untaken `if` / ternary branches.

mod ast;
mod eval;
mod parse;

use std::collections::BTreeMap;

use crate::value::Value;

pub use eval::ConfigView;

/// Failure while parsing or evaluating a placeholder script.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum PlaceholderError {
    /// A syntax or runtime error in the C++ `Parsing error at line N:` shape.
    #[error("{0}")]
    Message(String),
}

/// Mutable script state shared across [`process`] calls.
///
/// Local variables live only for one [`process`] call. Globals and outputs
/// persist, matching `PlaceholderParser::ContextData` and `config_outputs`.
#[derive(Debug, Clone)]
pub struct Context {
    extruder_id: usize,
    outputs: BTreeMap<String, Value>,
    globals: Option<BTreeMap<String, Value>>,
}

impl Default for Context {
    fn default() -> Self {
        Self::new()
    }
}

impl Context {
    /// A context with no globals and extruder 0.
    #[must_use]
    pub fn new() -> Self {
        Self {
            extruder_id: 0,
            outputs: BTreeMap::new(),
            globals: None,
        }
    }

    /// A context that accepts `{global ...}` variables.
    #[must_use]
    pub fn with_globals() -> Self {
        Self {
            extruder_id: 0,
            outputs: BTreeMap::new(),
            globals: Some(BTreeMap::new()),
        }
    }

    /// Sets the extruder used by unindexed legacy vector expansion.
    pub fn set_extruder_id(&mut self, id: usize) {
        self.extruder_id = id;
    }

    /// Inserts a writable output variable.
    pub fn set_output(&mut self, key: impl Into<String>, value: Value) {
        self.outputs.insert(key.into(), value);
    }

    /// Returns an output variable written by a script.
    #[must_use]
    pub fn output(&self, key: &str) -> Option<&Value> {
        self.outputs.get(key)
    }

    /// Returns a global variable, if globals are enabled.
    #[must_use]
    pub fn global(&self, key: &str) -> Option<&Value> {
        self.globals.as_ref().and_then(|globals| globals.get(key))
    }
}

/// Expands `text` with the 2.9.7 placeholder language.
///
/// # Errors
///
/// Returns [`PlaceholderError`] on a syntax or runtime error. The message
/// starts with `Parsing error at line N:`.
pub fn process(
    text: &str,
    config: &impl ConfigView,
    ctx: &mut Context,
) -> Result<String, PlaceholderError> {
    let chunks = parse::parse_script(text)?;
    eval::eval_script(text, &chunks, config, ctx)
}

/// Evaluates `text` as a boolean expression, as `evaluate_boolean_expression` does.
///
/// # Errors
///
/// Returns [`PlaceholderError`] when the text is not a boolean expression or
/// evaluation fails.
pub fn evaluate_boolean_expression(
    text: &str,
    config: &impl ConfigView,
    ctx: &mut Context,
) -> Result<bool, PlaceholderError> {
    let expr = parse::parse_boolean(text)?;
    eval::eval_boolean(text, &expr, config, ctx)
}

pub(crate) fn error_at(src: &str, at: usize, message: &str) -> PlaceholderError {
    let mut at = at.min(src.len());
    while !src.is_char_boundary(at) {
        at -= 1;
    }
    let line_nr = src[..at].bytes().filter(|byte| *byte == b'\n').count() + 1;
    let line_start = src[..at].rfind('\n').map_or(0, |pos| pos + 1);
    let line_end = src[at..].find('\n').map_or(src.len(), |pos| at + pos);
    let column = at - line_start;
    let line = &src[line_start..line_end];
    PlaceholderError::Message(format!(
        "Parsing error at line {line_nr}: {message}\n{line}\n{}^\n",
        " ".repeat(column)
    ))
}
