//! Configuration values and their `PrusaSlicer` text serialization.

use crate::{OptionDef, OptionType};

use crate::float::{format_double, parse_double, parse_int};

/// One parsed configuration value.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Float(Option<f64>),
    Floats(Vec<Option<f64>>),
    Int(Option<i32>),
    Ints(Vec<Option<i32>>),
    String(String),
    Strings(Vec<String>),
    Percent(Option<f64>),
    Percents(Vec<Option<f64>>),
    FloatOrPercent(Option<FloatOrPercent>),
    FloatsOrPercents(Vec<Option<FloatOrPercent>>),
    Point([f64; 2]),
    Points(Vec<[f64; 2]>),
    Point3([f64; 3]),
    Bool(bool),
    Bools(Vec<Option<bool>>),
    Enum(String),
    Enums(Vec<String>),
    /// A value kept as raw INI text (preset-only metadata).
    Raw(String),
}

/// A number that is either a plain length or a percentage.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FloatOrPercent {
    pub value: f64,
    pub percent: bool,
}

/// Why a value could not be parsed or written.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ValueError {
    #[error("option type {0:?} has no value representation")]
    UnsupportedType(OptionType),
    #[error("invalid value {0:?}")]
    Invalid(String),
    #[error("nil is not allowed")]
    NilNotAllowed,
}

/// Parses `text` for the option described by `def`.
///
/// # Errors
///
/// Returns [`ValueError`] when the text does not match the option type.
pub fn parse(def: &OptionDef, text: &str) -> Result<Value, ValueError> {
    match def.option_type {
        OptionType::Float => Ok(Value::Float(check_nil(
            parse_optional_double(text)?,
            def.nullable,
        )?)),
        OptionType::Floats => Ok(Value::Floats(parse_optional_list(
            text,
            def.nullable,
            parse_optional_double,
        )?)),
        OptionType::Int => Ok(Value::Int(check_nil(
            parse_optional_int(text)?,
            def.nullable,
        )?)),
        OptionType::Ints => Ok(Value::Ints(parse_optional_list(
            text,
            def.nullable,
            parse_optional_int,
        )?)),
        OptionType::String => Ok(Value::String(unescape_string(text)?)),
        OptionType::Strings => Ok(Value::Strings(unescape_strings(text)?)),
        OptionType::Percent => Ok(Value::Percent(check_nil(
            parse_optional_double(text)?,
            def.nullable,
        )?)),
        OptionType::Percents => Ok(Value::Percents(parse_optional_list(
            text,
            def.nullable,
            parse_optional_double,
        )?)),
        OptionType::FloatOrPercent => Ok(Value::FloatOrPercent(check_nil(
            parse_optional_float_or_percent(text)?,
            def.nullable,
        )?)),
        OptionType::FloatsOrPercents => Ok(Value::FloatsOrPercents(parse_optional_list(
            text,
            def.nullable,
            parse_optional_float_or_percent,
        )?)),
        OptionType::Point => Ok(Value::Point(parse_point(text)?)),
        OptionType::Points => Ok(Value::Points(parse_points(text))),
        OptionType::Point3 => Ok(Value::Point3(parse_point3(text)?)),
        OptionType::Bool => Ok(Value::Bool(match text {
            "1" => true,
            "0" => false,
            _ => return Err(ValueError::Invalid(text.to_owned())),
        })),
        OptionType::Bools => Ok(Value::Bools(parse_bools(text, def.nullable)?)),
        OptionType::Enum => {
            if !def.enum_values.iter().any(|value| value == text) {
                return Err(ValueError::Invalid(text.to_owned()));
            }
            Ok(Value::Enum(text.to_owned()))
        }
        OptionType::Enums => {
            let mut values = Vec::new();
            for (index, item) in text.split(',').enumerate() {
                let item = item.trim();
                // Schema defaults carry the templated serializer's omitted
                // first value, e.g. `,disabled` for `[disabled, disabled]`.
                if index == 0 && item.is_empty() {
                    let first = def
                        .enum_values
                        .first()
                        .ok_or_else(|| ValueError::Invalid(item.to_owned()))?;
                    values.push(first.clone());
                    continue;
                }
                if !def.enum_values.iter().any(|value| value == item) {
                    return Err(ValueError::Invalid(item.to_owned()));
                }
                values.push(item.to_owned());
            }
            Ok(Value::Enums(values))
        }
        OptionType::None => Err(ValueError::UnsupportedType(def.option_type)),
    }
}

/// Writes `value` the way `PrusaSlicer` serializes it.
///
/// # Errors
///
/// Returns [`ValueError`] for non-finite floats and unsupported types.
pub fn serialize(value: &Value) -> Result<String, ValueError> {
    match value {
        Value::Float(value) => serialize_optional_double(*value, false),
        Value::Floats(values) => Ok(join(
            &values
                .iter()
                .map(|value| serialize_optional_double(*value, false))
                .collect::<Result<Vec<_>, _>>()?,
        )),
        Value::Int(value) => Ok(value.map_or_else(|| "nil".to_owned(), |value| value.to_string())),
        Value::Ints(values) => Ok(join(
            &values
                .iter()
                .map(|value| value.map_or_else(|| "nil".to_owned(), |value| value.to_string()))
                .collect::<Vec<_>>(),
        )),
        Value::String(value) => Ok(escape_string(value)),
        Value::Strings(values) => Ok(escape_strings(values)),
        Value::Percent(value) => serialize_optional_double(*value, true),
        Value::Percents(values) => Ok(join(
            &values
                .iter()
                .map(|value| serialize_optional_double(*value, true))
                .collect::<Result<Vec<_>, _>>()?,
        )),
        Value::FloatOrPercent(value) => serialize_optional_float_or_percent(*value),
        Value::FloatsOrPercents(values) => Ok(join(
            &values
                .iter()
                .map(|value| serialize_optional_float_or_percent(*value))
                .collect::<Result<Vec<_>, _>>()?,
        )),
        Value::Point(point) => Ok(format_point(point)?),
        Value::Points(points) => Ok(join(
            &points
                .iter()
                .map(format_point)
                .collect::<Result<Vec<_>, _>>()?,
        )),
        Value::Point3(point) => Ok(format_point3(point)?),
        Value::Bool(value) => Ok(if *value { "1" } else { "0" }.to_owned()),
        Value::Bools(values) => Ok(join(
            &values
                .iter()
                .map(|value| match value {
                    Some(true) => Ok("1".to_owned()),
                    Some(false) => Ok("0".to_owned()),
                    None => Ok("nil".to_owned()),
                })
                .collect::<Result<Vec<_>, ValueError>>()?,
        )),
        Value::Enum(value) | Value::Raw(value) => Ok(value.clone()),
        Value::Enums(values) => Ok(values.join(",")),
    }
}

fn join(parts: &[String]) -> String {
    parts.join(",")
}

fn check_nil<T>(value: Option<T>, nullable: bool) -> Result<Option<T>, ValueError> {
    if value.is_none() && !nullable {
        Err(ValueError::NilNotAllowed)
    } else {
        Ok(value)
    }
}

fn parse_optional_double(text: &str) -> Result<Option<f64>, ValueError> {
    if text == "nil" {
        return Ok(None);
    }
    parse_double(text)
        .map(Some)
        .ok_or_else(|| ValueError::Invalid(text.to_owned()))
}

fn parse_optional_int(text: &str) -> Result<Option<i32>, ValueError> {
    if text == "nil" {
        return Ok(None);
    }
    parse_int(text)
        .map(Some)
        .ok_or_else(|| ValueError::Invalid(text.to_owned()))
}

fn parse_optional_float_or_percent(text: &str) -> Result<Option<FloatOrPercent>, ValueError> {
    if text == "nil" {
        return Ok(None);
    }
    let value = parse_double(text).ok_or_else(|| ValueError::Invalid(text.to_owned()))?;
    Ok(Some(FloatOrPercent {
        value,
        percent: text.contains('%'),
    }))
}

fn parse_optional_list<T, F>(
    text: &str,
    nullable: bool,
    parse: F,
) -> Result<Vec<Option<T>>, ValueError>
where
    F: Fn(&str) -> Result<Option<T>, ValueError>,
{
    if text.is_empty() {
        return Ok(Vec::new());
    }
    text.split(',')
        .map(|item| {
            let value = parse(item.trim())?;
            check_nil(value, nullable)
        })
        .collect()
}

fn serialize_optional_double(value: Option<f64>, percent: bool) -> Result<String, ValueError> {
    let Some(value) = value else {
        return Ok("nil".to_owned());
    };
    let mut text = format_double(value).ok_or(ValueError::Invalid(value.to_string()))?;
    if percent {
        text.push('%');
    }
    Ok(text)
}

fn serialize_optional_float_or_percent(
    value: Option<FloatOrPercent>,
) -> Result<String, ValueError> {
    let Some(value) = value else {
        return Ok("nil".to_owned());
    };
    let mut text =
        format_double(value.value).ok_or(ValueError::Invalid(value.value.to_string()))?;
    if value.percent {
        text.push('%');
    }
    Ok(text)
}

fn parse_point(text: &str) -> Result<[f64; 2], ValueError> {
    let mut parts = text.split(['x', ',']);
    let first = parts
        .next()
        .and_then(parse_double)
        .ok_or_else(|| ValueError::Invalid(text.to_owned()))?;
    let second = parts
        .next()
        .and_then(parse_double)
        .ok_or_else(|| ValueError::Invalid(text.to_owned()))?;
    Ok([first, second])
}

fn parse_point3(text: &str) -> Result<[f64; 3], ValueError> {
    let mut parts = text.split(['x', ',']);
    let first = parts
        .next()
        .and_then(parse_double)
        .ok_or_else(|| ValueError::Invalid(text.to_owned()))?;
    let second = parts
        .next()
        .and_then(parse_double)
        .ok_or_else(|| ValueError::Invalid(text.to_owned()))?;
    let third = parts
        .next()
        .and_then(parse_double)
        .ok_or_else(|| ValueError::Invalid(text.to_owned()))?;
    Ok([first, second, third])
}

fn parse_points(text: &str) -> Vec<[f64; 2]> {
    if text.is_empty() {
        return Vec::new();
    }
    text.split(',')
        .map(|point| {
            let mut parts = point.split('x');
            let first = parts.next().and_then(parse_double).unwrap_or(0.0);
            let second = parts.next().and_then(parse_double).unwrap_or(0.0);
            [first, second]
        })
        .collect()
}

fn format_point(point: &[f64; 2]) -> Result<String, ValueError> {
    let x = format_double(point[0]).ok_or(ValueError::Invalid(point[0].to_string()))?;
    let y = format_double(point[1]).ok_or(ValueError::Invalid(point[1].to_string()))?;
    Ok(format!("{x}x{y}"))
}

fn format_point3(point: &[f64; 3]) -> Result<String, ValueError> {
    let x = format_double(point[0]).ok_or(ValueError::Invalid(point[0].to_string()))?;
    let y = format_double(point[1]).ok_or(ValueError::Invalid(point[1].to_string()))?;
    let z = format_double(point[2]).ok_or(ValueError::Invalid(point[2].to_string()))?;
    Ok(format!("{x},{y},{z}"))
}

fn parse_bools(text: &str, nullable: bool) -> Result<Vec<Option<bool>>, ValueError> {
    if text.is_empty() {
        return Ok(Vec::new());
    }
    text.split(',')
        .map(|item| match item.trim() {
            "1" => Ok(Some(true)),
            "0" => Ok(Some(false)),
            "nil" => check_nil(None, nullable),
            item => Err(ValueError::Invalid(item.to_owned())),
        })
        .collect()
}

/// Escapes `\n`, `\r` and backslash for a scalar string.
#[must_use]
pub fn escape_string(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '\r' => out.push_str("\\r"),
            '\n' => out.push_str("\\n"),
            '\\' => out.push_str("\\\\"),
            ch => out.push(ch),
        }
    }
    out
}

/// Unescapes a scalar string.
///
/// # Errors
///
/// Returns [`ValueError`] for a trailing backslash.
pub fn unescape_string(text: &str) -> Result<String, ValueError> {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            out.push(ch);
            continue;
        }
        match chars.next() {
            Some('r') => out.push('\r'),
            Some('n') => out.push('\n'),
            Some(ch) => out.push(ch),
            None => return Err(ValueError::Invalid(text.to_owned())),
        }
    }
    Ok(out)
}

/// Escapes a vector of strings with semicolon separators and quoting.
#[must_use]
pub fn escape_strings(values: &[String]) -> String {
    let mut out = String::new();
    for (index, value) in values.iter().enumerate() {
        if index > 0 {
            out.push(';');
        }
        let quote = (values.len() == 1 && value.is_empty())
            || value
                .chars()
                .any(|ch| matches!(ch, ' ' | ';' | '\t' | '\\' | '"' | '\r' | '\n'));
        if quote {
            out.push('"');
            for ch in value.chars() {
                match ch {
                    '\\' | '"' => {
                        out.push('\\');
                        out.push(ch);
                    }
                    '\r' => out.push_str("\\r"),
                    '\n' => out.push_str("\\n"),
                    ch => out.push(ch),
                }
            }
            out.push('"');
        } else {
            out.push_str(value);
        }
    }
    out
}

/// Parses a semicolon-separated string vector with quoting.
///
/// # Errors
///
/// Returns [`ValueError`] for unbalanced quotes or a missing separator.
pub fn unescape_strings(text: &str) -> Result<Vec<String>, ValueError> {
    if text.is_empty() {
        return Ok(Vec::new());
    }
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    loop {
        while i < chars.len() && matches!(chars[i], ' ' | '\t') {
            i += 1;
        }
        if i == chars.len() {
            return Ok(out);
        }
        let mut buf = String::new();
        if chars[i] == '"' {
            i += 1;
            while i < chars.len() {
                let ch = chars[i];
                if ch == '"' {
                    break;
                }
                if ch == '\\' {
                    i += 1;
                    if i == chars.len() {
                        return Err(ValueError::Invalid(text.to_owned()));
                    }
                    buf.push(match chars[i] {
                        'r' => '\r',
                        'n' => '\n',
                        ch => ch,
                    });
                } else {
                    buf.push(ch);
                }
                i += 1;
            }
            if i == chars.len() {
                return Err(ValueError::Invalid(text.to_owned()));
            }
            i += 1;
        } else {
            while i < chars.len() && chars[i] != ';' {
                buf.push(chars[i]);
                i += 1;
            }
        }
        out.push(buf);
        if i == chars.len() {
            return Ok(out);
        }
        while i < chars.len() && matches!(chars[i], ' ' | '\t') {
            i += 1;
        }
        if i == chars.len() {
            return Ok(out);
        }
        if chars[i] != ';' {
            return Err(ValueError::Invalid(text.to_owned()));
        }
        i += 1;
        if i == chars.len() {
            out.push(String::new());
            return Ok(out);
        }
    }
}
