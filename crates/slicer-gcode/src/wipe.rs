// Ported from PrusaSlicer 2.9.7 `src/libslic3r/GCode/Wipe.hpp` and `src/libslic3r/GCode/Wipe.cpp`.
//
// Copyright (c) Prusa Research a.s. / Slic3r contributors — AGPLv3.

use starstar_slicer_geom::Point;

use crate::writer::GCodeWriter;

const SCALING_FACTOR: f64 = 1e-6;

/// Port of `Slic3r::GCode::Wipe`.
#[derive(Debug, Clone, Default)]
pub struct Wipe {
    enable: bool,
    path: Vec<Point>,
}

impl Wipe {
    /// Creates a new disabled `Wipe`.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Initializes wipe enable state and clears any stored path.
    pub fn init(&mut self, enable: bool) {
        self.enable = enable;
        self.path.clear();
    }

    /// Returns `true` if wipe is enabled and a non-empty path is set.
    #[must_use]
    pub fn has_path(&self) -> bool {
        self.enable && !self.path.is_empty()
    }

    /// Sets the wipe path (optionally reversed).
    pub fn set_path(&mut self, mut path: Vec<Point>, reversed: bool) {
        if reversed {
            path.reverse();
        }
        self.path = path;
    }

    /// Clears the stored wipe path.
    pub fn reset_path(&mut self) {
        self.path.clear();
    }

    /// Performs a wipe move while retracting, matching `Wipe::wipe` in `GCode/Wipe.cpp`.
    pub fn wipe(
        &mut self,
        writer: &mut GCodeWriter,
        toolchange: bool,
        wipe_speed_mm_s: f64,
        retract_before_wipe_pct: f64,
    ) -> String {
        let mut gcode = String::new();

        // Retract before wipe (if any).
        let before_wipe = retract_before_wipe_pct > 0.0;
        let retract_gcode = if toolchange {
            writer.retract_for_toolchange(before_wipe)
        } else {
            writer.retract(before_wipe)
        };
        gcode.push_str(&retract_gcode);

        if !self.has_path() {
            return gcode;
        }

        let speed_mm_min = wipe_speed_mm_s * 60.0;
        if speed_mm_min > 0.0 {
            gcode.push_str(&writer.set_speed(speed_mm_min, "", ""));
        }

        // Travel along the wipe path.
        let path = std::mem::take(&mut self.path);
        for pt in &path {
            let xy = [
                f64::from(pt.x) * SCALING_FACTOR,
                f64::from(pt.y) * SCALING_FACTOR,
            ];
            gcode.push_str(&writer.travel_to_xy(xy, "wipe"));
        }

        // Complete any remaining retraction after wipe.
        if before_wipe {
            let rest = if toolchange {
                writer.retract_for_toolchange(false)
            } else {
                writer.retract(false)
            };
            gcode.push_str(&rest);
        }

        gcode
    }
}
