//! Formatting and parsing of numbers as `PrusaSlicer` does.

/// Formats a finite float like C++ `operator<<` with default precision 6.
///
/// Returns `None` for non-finite values.
#[must_use]
pub fn format_double(value: f64) -> Option<String> {
    if !value.is_finite() {
        return None;
    }
    let negative = value.is_sign_negative();
    let abs = value.abs();
    if abs == 0.0 {
        return Some(if negative {
            "-0".to_owned()
        } else {
            "0".to_owned()
        });
    }
    let sci = format!("{abs:.5e}");
    let (mantissa, exponent) = sci.split_once('e')?;
    let exponent: i32 = exponent.parse().ok()?;
    let mut body = if (-4..6).contains(&exponent) {
        let decimals = usize::try_from((5 - exponent).max(0)).unwrap_or(0);
        let fixed = format!("{abs:.decimals$}");
        if fixed.contains('.') {
            fixed.trim_end_matches('0').trim_end_matches('.').to_owned()
        } else {
            fixed
        }
    } else {
        let mantissa = mantissa.trim_end_matches('0').trim_end_matches('.');
        let sign = if exponent < 0 { '-' } else { '+' };
        format!("{mantissa}e{sign}{:02}", exponent.unsigned_abs())
    };
    if negative {
        body.insert(0, '-');
    }
    Some(body)
}

/// Parses the numeric prefix of `text` like C++ `istream >> double`.
///
/// Trailing characters are ignored. A malformed exponent fails the whole
/// parse, as in libstdc++.
#[must_use]
pub fn parse_double(text: &str) -> Option<f64> {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    let start = i;
    if i < bytes.len() && (bytes[i] == b'+' || bytes[i] == b'-') {
        i += 1;
    }
    let mut digits = 0;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
        digits += 1;
    }
    if i < bytes.len() && bytes[i] == b'.' {
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
            digits += 1;
        }
    }
    if digits == 0 {
        return None;
    }
    if i < bytes.len() && (bytes[i] == b'e' || bytes[i] == b'E') {
        let exponent_start = i;
        i += 1;
        if i < bytes.len() && (bytes[i] == b'+' || bytes[i] == b'-') {
            i += 1;
        }
        let mut exponent_digits = 0;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
            exponent_digits += 1;
        }
        if exponent_digits == 0 {
            // libstdc++ fails the whole extraction on an empty exponent.
            let _ = exponent_start;
            return None;
        }
    }
    text[start..i]
        .parse::<f64>()
        .ok()
        .filter(|value| value.is_finite())
}

/// Parses the integer prefix like C++ `istream >> int`.
#[must_use]
pub fn parse_int(text: &str) -> Option<i32> {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    let start = i;
    if i < bytes.len() && (bytes[i] == b'+' || bytes[i] == b'-') {
        i += 1;
    }
    let digit_start = i;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    if i == digit_start {
        return None;
    }
    text[start..i].parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_like_cpp_default() {
        let cases = [
            (0.3, "0.3"),
            (0.1 + 0.2, "0.3"),
            (1e-5, "1e-05"),
            (1e-4, "0.0001"),
            (1e6, "1e+06"),
            (999_999.0, "999999"),
            (1_234_567.0, "1.23457e+06"),
            (1.234_567_89, "1.23457"),
            (1e20, "1e+20"),
            (-1e-7, "-1e-07"),
            (0.000_123_456_78, "0.000123457"),
            (123_456.789, "123457"),
            (1.0 / 3.0, "0.333333"),
            (2.5, "2.5"),
            (100.0, "100"),
            (100_000.0, "100000"),
            (150_000.0, "150000"),
            (1e-10, "1e-10"),
            (1e7, "1e+07"),
            (-0.0, "-0"),
        ];
        for (value, expected) in cases {
            assert_eq!(format_double(value).as_deref(), Some(expected), "{value}");
        }
    }

    #[test]
    fn parses_like_cpp_streams() {
        assert_eq!(parse_double(" 1.5x"), Some(1.5));
        assert_eq!(parse_double("+2.5"), Some(2.5));
        assert_eq!(parse_double("-1e-7"), Some(-1e-7));
        assert_eq!(parse_double("0.3f"), Some(0.3));
        assert_eq!(parse_double("1,2"), Some(1.0));
        assert_eq!(parse_double("1e"), None);
        assert_eq!(parse_double("1e309"), None);
        assert_eq!(parse_double("1e308"), Some(1e308));
        assert_eq!(parse_double("1e-999"), Some(0.0));
        assert_eq!(parse_double("abc"), None);
        assert_eq!(parse_double(""), None);
        assert_eq!(parse_int(" 42 rest"), Some(42));
        assert_eq!(parse_int("-7"), Some(-7));
        assert_eq!(parse_int("x"), None);
    }
}
