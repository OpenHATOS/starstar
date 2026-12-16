// Ported from PrusaSlicer 2.9.7 `src/libslic3r/GCode/SpiralVase.hpp` and
// `src/libslic3r/GCode/SpiralVase.cpp`.
//
// Copyright (c) Prusa Research a.s. — AGPLv3.

use std::fmt::Write as _;

/// Port of `Slic3r::SpiralVase`.
#[derive(Debug, Clone, Default)]
pub struct SpiralVase {
    pub enabled: bool,
    pub transition_layer: bool,
    last_xy: [f64; 2],
}

impl SpiralVase {
    /// Creates a new `SpiralVase` post-processor.
    #[must_use]
    pub fn new(enabled: bool) -> Self {
        Self {
            enabled,
            transition_layer: false,
            last_xy: [0.0, 0.0],
        }
    }

    /// Enables or disables spiral vase Z interpolation.
    pub fn enable(&mut self, enable: bool) {
        self.enabled = enable;
    }

    /// Smoothly interpolates `Z` from `layer_z - layer_height` to `layer_z` across
    /// all extruding `G1` moves in `gcode` proportional to cumulative XY travel length.
    #[must_use]
    pub fn process_layer(&mut self, gcode: &str, layer_z: f64, layer_height: f64) -> String {
        if !self.enabled || layer_height <= 0.0 {
            return gcode.to_owned();
        }

        // First pass: compute total XY length of extruding moves in this layer.
        let mut total_len = 0.0_f64;
        let mut cur_xy = self.last_xy;
        let mut seg_lens = Vec::new();

        for raw_line in gcode.split_inclusive('\n') {
            let line = raw_line.trim();
            if line.starts_with("G1 ") || line.starts_with("G0 ") {
                let mut next_xy = cur_xy;
                let mut has_e = false;
                for tok in line.split_whitespace().skip(1) {
                    if tok.starts_with(';') {
                        break;
                    }
                    if let Some(v) = tok.strip_prefix('X').and_then(|s| s.parse::<f64>().ok()) {
                        next_xy[0] = v;
                    } else if let Some(v) =
                        tok.strip_prefix('Y').and_then(|s| s.parse::<f64>().ok())
                    {
                        next_xy[1] = v;
                    } else if tok.starts_with('E') {
                        has_e = true;
                    }
                }
                let d = (next_xy[0] - cur_xy[0]).hypot(next_xy[1] - cur_xy[1]);
                cur_xy = next_xy;
                if has_e && d > 0.0 {
                    total_len += d;
                    seg_lens.push(Some(d));
                } else {
                    seg_lens.push(None);
                }
            } else {
                seg_lens.push(None);
            }
        }

        if total_len <= 0.0 {
            self.last_xy = cur_xy;
            return gcode.to_owned();
        }

        // Second pass: emit interpolated Z on each extruding move.
        let start_z = (layer_z - layer_height).max(0.0);
        let mut cum_len = 0.0_f64;
        let mut out = String::with_capacity(gcode.len() + 128);

        for (raw_line, seg) in gcode.split_inclusive('\n').zip(seg_lens) {
            if let Some(d) = seg {
                cum_len += d;
                let z = start_z + (cum_len / total_len) * (layer_z - start_z);
                let has_nl = raw_line.ends_with('\n');
                let trimmed = raw_line.trim_end_matches(['\r', '\n']);
                let _ = write!(out, "{trimmed} Z{z:.3}");
                if has_nl {
                    out.push('\n');
                }
            } else {
                out.push_str(raw_line);
            }
        }

        self.last_xy = cur_xy;
        out
    }
}
