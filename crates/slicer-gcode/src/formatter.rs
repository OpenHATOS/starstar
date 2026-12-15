// G-code number formatting and line builders.
//
// Ported from PrusaSlicer `version_2.9.7` (`src/libslic3r/GCode/GCodeWriter.hpp`
// and `src/libslic3r/GCode/GCodeWriter.cpp`).
//
// Copyright (c) Prusa Research 2016 - 2023 Vojtěch Bubník @bubnikv, Lukáš Matěna @lukasmatena,
// Oleksandra Iushchenko @YuSanka, David Kocík @kocikdav
// PrusaSlicer is released under the terms of the AGPLv3 or higher.

pub const XYZF_EXPORT_DIGITS: usize = 3;
pub const E_EXPORT_DIGITS: usize = 5;

pub const POW_10: [f64; 10] = [
    1.0,
    10.0,
    100.0,
    1000.0,
    10_000.0,
    100_000.0,
    1_000_000.0,
    10_000_000.0,
    100_000_000.0,
    1_000_000_000.0,
];

pub const POW_10_INV: [f64; 10] = [
    1.0,
    1.0 / 10.0,
    1.0 / 100.0,
    1.0 / 1000.0,
    1.0 / 10_000.0,
    1.0 / 100_000.0,
    1.0 / 1_000_000.0,
    1.0 / 10_000_000.0,
    1.0 / 100_000_000.0,
    1.0 / 1_000_000_000.0,
];

/// `XYZ_EPSILON` based on `XYZF_EXPORT_DIGITS` (`0.001`).
pub const XYZ_EPSILON: f64 = POW_10_INV[XYZF_EXPORT_DIGITS];

#[must_use]
pub fn quantize(v: f64, ndigits: usize) -> f64 {
    (v * POW_10[ndigits]).round() * POW_10_INV[ndigits]
}

#[must_use]
pub fn quantize_xyzf(v: f64) -> f64 {
    quantize(v, XYZF_EXPORT_DIGITS)
}

#[must_use]
pub fn quantize_e(v: f64) -> f64 {
    quantize(v, E_EXPORT_DIGITS)
}

#[must_use]
pub fn quantize_xy(pt: [f64; 2]) -> [f64; 2] {
    [quantize_xyzf(pt[0]), quantize_xyzf(pt[1])]
}

#[must_use]
pub fn quantize_xyz(pt: [f64; 3]) -> [f64; 3] {
    [
        quantize_xyzf(pt[0]),
        quantize_xyzf(pt[1]),
        quantize_xyzf(pt[2]),
    ]
}

/// Formats a single G-code line into an internal byte buffer.
pub struct GCodeFormatter {
    buf: Vec<u8>,
}

impl Default for GCodeFormatter {
    fn default() -> Self {
        Self::new()
    }
}

impl GCodeFormatter {
    #[must_use]
    pub fn new() -> Self {
        Self {
            buf: Vec::with_capacity(64),
        }
    }

    /// Emits ` <axis><formatted_number>` matching `GCodeFormatter::emit_axis` in `PrusaSlicer` 2.9.7.
    ///
    /// # Panics
    /// Panics if `digits > 9`.
    pub fn emit_axis(&mut self, axis: char, v: f64, digits: usize) {
        assert!(digits <= 9);
        self.buf.push(b' ');
        self.buf.push(axis as u8);
        self.push_number(v, digits);
    }

    /// Appends a formatted number with `digits` decimal places (stripping trailing zeros and
    /// leading zero before decimal point, matching `GCodeFormatter::emit_axis`).
    ///
    /// # Panics
    /// Panics if `digits > 9`.
    pub fn push_number(&mut self, v: f64, digits: usize) {
        assert!(digits <= 9);
        let base = self.buf.len();
        #[allow(clippy::cast_possible_truncation)]
        let v_int = (v * POW_10[digits]).round() as i64;
        let is_neg = v_int < 0;
        let abs_str = v_int.unsigned_abs().to_string();
        if is_neg {
            self.buf.push(b'-');
        }
        let written_digits = abs_str.len();
        if written_digits < digits {
            let remaining = digits - written_digits;
            self.buf.resize(self.buf.len() + remaining, b'0');
        }
        self.buf.extend_from_slice(abs_str.as_bytes());

        // Insert decimal point `digits` characters from the end.
        let dot_pos = self.buf.len() - digits;
        self.buf.insert(dot_pos, b'.');

        // Strip trailing zeros up to `digits` times.
        for _ in 0..digits {
            if self.buf.last() == Some(&b'0') {
                self.buf.pop();
            } else {
                break;
            }
        }
        // Strip trailing decimal point.
        if self.buf.last() == Some(&b'.') {
            self.buf.pop();
        }
        // If nothing remains (or only '-'), emit '0'.
        if self.buf.len() == base || (self.buf.len() == base + 1 && self.buf[base] == b'-') {
            if self.buf.len() == base + 1 && self.buf[base] == b'-' {
                self.buf.pop();
            }
            self.buf.push(b'0');
        }
    }

    pub fn emit_xy(&mut self, point: [f64; 2]) {
        self.emit_axis('X', point[0], XYZF_EXPORT_DIGITS);
        self.emit_axis('Y', point[1], XYZF_EXPORT_DIGITS);
    }

    pub fn emit_xyz(&mut self, point: [f64; 3]) {
        self.emit_axis('X', point[0], XYZF_EXPORT_DIGITS);
        self.emit_axis('Y', point[1], XYZF_EXPORT_DIGITS);
        self.emit_z(point[2]);
    }

    pub fn emit_z(&mut self, z: f64) {
        self.emit_axis('Z', z, XYZF_EXPORT_DIGITS);
    }

    pub fn emit_ij(&mut self, point: [f64; 2]) {
        if point[0] != 0.0 {
            self.emit_axis('I', point[0], XYZF_EXPORT_DIGITS);
        }
        if point[1] != 0.0 {
            self.emit_axis('J', point[1], XYZF_EXPORT_DIGITS);
        }
    }

    pub fn emit_e(&mut self, axis: &str, mut v: f64) {
        let precision = POW_10_INV[E_EXPORT_DIGITS];
        if v.abs() < precision {
            v = if v < 0.0 { -precision } else { precision };
        }
        if let Some(ch) = axis.chars().next() {
            self.emit_axis(ch, v, E_EXPORT_DIGITS);
        }
    }

    pub fn emit_f(&mut self, speed: f64) {
        self.emit_axis('F', speed, XYZF_EXPORT_DIGITS);
    }

    pub fn emit_str(&mut self, s: &str) {
        self.buf.extend_from_slice(s.as_bytes());
    }

    pub fn emit_comment(&mut self, allow_comments: bool, comment: &str) {
        if allow_comments && !comment.is_empty() {
            self.buf.extend_from_slice(b" ; ");
            self.emit_str(comment);
        }
    }

    #[must_use]
    pub fn finish(mut self) -> String {
        self.buf.push(b'\n');
        // All bytes pushed are ASCII/UTF-8.
        String::from_utf8(self.buf).unwrap_or_default()
    }
}

/// Formatter pre-seeded with `"G1"`.
pub struct GCodeG1Formatter {
    inner: GCodeFormatter,
}

impl Default for GCodeG1Formatter {
    fn default() -> Self {
        Self::new()
    }
}

impl GCodeG1Formatter {
    #[must_use]
    pub fn new() -> Self {
        let mut inner = GCodeFormatter::new();
        inner.emit_str("G1");
        Self { inner }
    }

    pub fn emit_xy(&mut self, point: [f64; 2]) {
        self.inner.emit_xy(point);
    }

    pub fn emit_xyz(&mut self, point: [f64; 3]) {
        self.inner.emit_xyz(point);
    }

    pub fn emit_z(&mut self, z: f64) {
        self.inner.emit_z(z);
    }

    pub fn emit_e(&mut self, axis: &str, v: f64) {
        self.inner.emit_e(axis, v);
    }

    pub fn emit_f(&mut self, speed: f64) {
        self.inner.emit_f(speed);
    }

    pub fn emit_str(&mut self, s: &str) {
        self.inner.emit_str(s);
    }

    pub fn emit_comment(&mut self, allow_comments: bool, comment: &str) {
        self.inner.emit_comment(allow_comments, comment);
    }

    #[must_use]
    pub fn finish(self) -> String {
        self.inner.finish()
    }
}

/// Formatter pre-seeded with `"G2"` (clockwise) or `"G3"` (counter-clockwise).
pub struct GCodeG2G3Formatter {
    inner: GCodeFormatter,
}

impl GCodeG2G3Formatter {
    #[must_use]
    pub fn new(ccw: bool) -> Self {
        let mut inner = GCodeFormatter::new();
        inner.emit_str(if ccw { "G3" } else { "G2" });
        Self { inner }
    }

    pub fn emit_xy(&mut self, point: [f64; 2]) {
        self.inner.emit_xy(point);
    }

    pub fn emit_ij(&mut self, point: [f64; 2]) {
        self.inner.emit_ij(point);
    }

    pub fn emit_e(&mut self, axis: &str, v: f64) {
        self.inner.emit_e(axis, v);
    }

    pub fn emit_comment(&mut self, allow_comments: bool, comment: &str) {
        self.inner.emit_comment(allow_comments, comment);
    }

    #[must_use]
    pub fn finish(self) -> String {
        self.inner.finish()
    }
}

/// Standalone helper to format a number with `digits` decimal places.
#[must_use]
pub fn format_number(v: f64, digits: usize) -> String {
    let mut f = GCodeFormatter::new();
    f.push_number(v, digits);
    String::from_utf8(f.buf).unwrap_or_default()
}
