// G-code writer state machine.
//
// Ported from PrusaSlicer `version_2.9.7` (`src/libslic3r/GCode/GCodeWriter.hpp`
// and `src/libslic3r/GCode/GCodeWriter.cpp`).
//
// Copyright (c) Prusa Research 2016 - 2023 Vojtěch Bubník @bubnikv, Lukáš Matěna @lukasmatena,
// Lukáš Hejl @hejllukas, Oleksandra Iushchenko @YuSanka, David Kocík @kocikdav
// Copyright (c) Slic3r 2014 - 2015 Alessandro Ranellucci @alranel
// PrusaSlicer is released under the terms of the AGPLv3 or higher.

use std::f64::consts::PI;
use std::fmt::Write as _;

use starstar_slicer_config::flat::FlatConfig;
use starstar_slicer_config::value::Value;

use crate::extruder::Extruder;
use crate::formatter::{GCodeG1Formatter, GCodeG2G3Formatter, XYZ_EPSILON};

/// G-code firmware flavor (`GCodeFlavor` in `PrintConfig.hpp`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GCodeFlavor {
    #[default]
    MarlinLegacy,
    MarlinFirmware,
    Klipper,
    RepRapSprinter,
    RepRapFirmware,
    Repetier,
    Teacup,
    MakerWare,
    Sailfish,
    Mach3,
    Machinekit,
    Smoothie,
    NoExtrusion,
}

impl GCodeFlavor {
    #[must_use]
    pub fn from_config_str(s: &str) -> Self {
        match s.to_ascii_lowercase().as_str() {
            "marlin2" => Self::MarlinFirmware,
            "klipper" => Self::Klipper,
            "reprap" => Self::RepRapSprinter,
            "reprapfirmware" => Self::RepRapFirmware,
            "repetier" => Self::Repetier,
            "teacup" => Self::Teacup,
            "makerware" => Self::MakerWare,
            "sailfish" => Self::Sailfish,
            "mach3" => Self::Mach3,
            "machinekit" => Self::Machinekit,
            "smoothie" => Self::Smoothie,
            "no-extrusion" => Self::NoExtrusion,
            _ => Self::MarlinLegacy,
        }
    }
}

fn get_bool(config: &FlatConfig, key: &str) -> bool {
    matches!(config.get(key), Some(Value::Bool(true)))
}

fn get_float(config: &FlatConfig, key: &str, default: f64) -> f64 {
    match config.get(key) {
        Some(Value::Float(v)) => v.unwrap_or(default),
        Some(Value::Int(v)) => v.map_or(default, f64::from),
        Some(Value::Floats(v)) => v.first().copied().flatten().unwrap_or(default),
        Some(Value::Ints(v)) => v.first().copied().flatten().map_or(default, f64::from),
        _ => default,
    }
}

fn get_str<'a>(config: &'a FlatConfig, key: &str, default: &'a str) -> &'a str {
    match config.get(key) {
        Some(Value::String(s) | Value::Enum(s)) => s.as_str(),
        _ => default,
    }
}

/// Returns the extrusion axis letter (`""` for `NoExtrusion`, `"A"` for `Mach3`/`Machinekit`, `"E"` otherwise).
#[must_use]
pub fn get_extrusion_axis(config: &FlatConfig) -> String {
    let flavor = GCodeFlavor::from_config_str(get_str(config, "gcode_flavor", "marlin"));
    match flavor {
        GCodeFlavor::NoExtrusion => String::new(),
        GCodeFlavor::Mach3 | GCodeFlavor::Machinekit => "A".to_owned(),
        _ => "E".to_owned(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Acceleration {
    Travel,
    Print,
}

/// Stateful G-code writer matching `Slic3r::GCodeWriter`.
pub struct GCodeWriter {
    pub config: FlatConfig,
    pub multiple_extruders: bool,
    extruders: Vec<Extruder>,
    current_extruder_idx: Option<usize>,
    extrusion_axis: String,
    single_extruder_multi_material: bool,
    last_acceleration: u32,
    last_travel_acceleration: u32,
    max_acceleration: u32,
    max_travel_acceleration: u32,
    max_junction_deviation: f64,
    last_bed_temperature: u32,
    last_bed_temperature_reached: bool,
    pos: [f64; 3],
    zhop: f64,
}

impl Default for GCodeWriter {
    fn default() -> Self {
        Self::new()
    }
}

impl GCodeWriter {
    /// Creates a new `GCodeWriter` with default state.
    ///
    /// # Panics
    /// Panics if an empty `FlatConfig` cannot be constructed.
    #[must_use]
    pub fn new() -> Self {
        Self {
            config: FlatConfig::from_ini("").expect("empty ini"),
            multiple_extruders: false,
            extruders: Vec::new(),
            current_extruder_idx: None,
            extrusion_axis: "E".to_owned(),
            single_extruder_multi_material: false,
            last_acceleration: u32::MAX,
            last_travel_acceleration: u32::MAX,
            max_acceleration: 0,
            max_travel_acceleration: 0,
            max_junction_deviation: 0.0,
            last_bed_temperature: 0,
            last_bed_temperature_reached: true,
            pos: [0.0, 0.0, 0.0],
            zhop: 0.0,
        }
    }

    #[must_use]
    pub fn flavor(&self) -> GCodeFlavor {
        GCodeFlavor::from_config_str(get_str(&self.config, "gcode_flavor", "marlin"))
    }

    #[must_use]
    pub fn gcode_comments(&self) -> bool {
        get_bool(&self.config, "gcode_comments")
    }

    #[must_use]
    pub fn use_relative_e_distances(&self) -> bool {
        get_bool(&self.config, "use_relative_e_distances")
    }

    #[must_use]
    pub fn use_firmware_retraction(&self) -> bool {
        get_bool(&self.config, "use_firmware_retraction")
    }

    #[must_use]
    pub fn use_volumetric_e(&self) -> bool {
        get_bool(&self.config, "use_volumetric_e")
    }

    #[must_use]
    pub fn extrusion_axis(&self) -> &str {
        &self.extrusion_axis
    }

    #[must_use]
    pub const fn get_zhop(&self) -> f64 {
        self.zhop
    }

    #[must_use]
    pub fn extruder(&self) -> Option<&Extruder> {
        self.current_extruder_idx
            .and_then(|idx| self.extruders.get(idx))
    }

    pub fn extruder_mut(&mut self) -> Option<&mut Extruder> {
        self.current_extruder_idx
            .and_then(|idx| self.extruders.get_mut(idx))
    }

    #[must_use]
    pub fn extruders(&self) -> &[Extruder] {
        &self.extruders
    }

    #[must_use]
    pub fn extruder_ids(&self) -> Vec<u32> {
        self.extruders.iter().map(Extruder::id).collect()
    }

    pub fn apply_print_config(&mut self, print_config: &FlatConfig) {
        self.config = print_config.clone();
        self.extrusion_axis = get_extrusion_axis(&self.config);
        self.single_extruder_multi_material =
            get_bool(print_config, "single_extruder_multi_material");

        let flavor = self.flavor();
        let use_mach_limits = matches!(
            flavor,
            GCodeFlavor::MarlinLegacy | GCodeFlavor::MarlinFirmware | GCodeFlavor::RepRapFirmware
        );
        let emit_to_gcode =
            get_str(print_config, "machine_limits_usage", "emit_to_gcode") == "emit_to_gcode";

        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        {
            self.max_acceleration = if use_mach_limits && emit_to_gcode {
                get_float(print_config, "machine_max_acceleration_extruding", 0.0).round() as u32
            } else {
                0
            };
            self.max_travel_acceleration = if use_mach_limits
                && emit_to_gcode
                && Self::supports_separate_travel_acceleration(flavor)
            {
                get_float(print_config, "machine_max_acceleration_travel", 0.0).round() as u32
            } else {
                0
            };
        }
        self.max_junction_deviation = if use_mach_limits && emit_to_gcode {
            get_float(print_config, "machine_max_junction_deviation", 0.0)
        } else {
            0.0
        };
    }

    pub fn set_extruders(&mut self, mut extruder_ids: Vec<u32>) {
        extruder_ids.sort_unstable();
        self.extruders.clear();
        self.extruders.reserve(extruder_ids.len());
        for id in &extruder_ids {
            self.extruders.push(Extruder::new(*id, &self.config));
        }
        self.multiple_extruders = extruder_ids.iter().copied().max().unwrap_or(0) > 0;
        self.current_extruder_idx = None;
    }

    pub fn preamble(&mut self) -> String {
        let mut gcode = String::new();
        let flavor = self.flavor();

        if flavor != GCodeFlavor::MakerWare {
            gcode.push_str("G21 ; set units to millimeters\n");
            gcode.push_str("G90 ; use absolute coordinates\n");
        }
        if matches!(
            flavor,
            GCodeFlavor::RepRapSprinter
                | GCodeFlavor::RepRapFirmware
                | GCodeFlavor::MarlinLegacy
                | GCodeFlavor::MarlinFirmware
                | GCodeFlavor::Klipper
                | GCodeFlavor::Teacup
                | GCodeFlavor::Repetier
                | GCodeFlavor::Smoothie
        ) {
            if self.use_relative_e_distances() {
                gcode.push_str("M83 ; use relative distances for extrusion\n");
            } else {
                gcode.push_str("M82 ; use absolute distances for extrusion\n");
            }
            gcode.push_str(&self.reset_e(true));
        }
        gcode
    }

    #[must_use]
    pub fn postamble(&self) -> String {
        if self.flavor() == GCodeFlavor::Machinekit {
            "M2 ; end of program\n".to_owned()
        } else {
            String::new()
        }
    }

    #[must_use]
    pub fn set_temperature(&self, temperature: u32, wait: bool, tool: i32) -> String {
        let flavor = self.flavor();
        if wait && matches!(flavor, GCodeFlavor::MakerWare | GCodeFlavor::Sailfish) {
            return String::new();
        }

        let (code, comment) =
            if wait && !matches!(flavor, GCodeFlavor::Teacup | GCodeFlavor::RepRapFirmware) {
                ("M109", "set temperature and wait for it to be reached")
            } else if flavor == GCodeFlavor::RepRapFirmware {
                ("G10", "set temperature")
            } else {
                ("M104", "set temperature")
            };

        let mut gcode = String::new();
        let prefix = if matches!(flavor, GCodeFlavor::Mach3 | GCodeFlavor::Machinekit) {
            'P'
        } else {
            'S'
        };
        let _ = write!(gcode, "{code} {prefix}{temperature}");

        let multiple_tools = self.multiple_extruders && !self.single_extruder_multi_material;
        if tool != -1
            && (multiple_tools
                || matches!(
                    flavor,
                    GCodeFlavor::MakerWare | GCodeFlavor::Sailfish | GCodeFlavor::RepRapFirmware
                ))
        {
            if flavor == GCodeFlavor::RepRapFirmware {
                let _ = write!(gcode, " P{tool}");
            } else {
                let _ = write!(gcode, " T{tool}");
            }
        }
        let _ = writeln!(gcode, " ; {comment}");

        if matches!(flavor, GCodeFlavor::Teacup | GCodeFlavor::RepRapFirmware) && wait {
            gcode.push_str("M116 ; wait for temperature to be reached\n");
        }
        gcode
    }

    pub fn set_bed_temperature(&mut self, temperature: u32, wait: bool) -> String {
        if temperature == self.last_bed_temperature && (!wait || self.last_bed_temperature_reached)
        {
            return String::new();
        }
        self.last_bed_temperature = temperature;
        self.last_bed_temperature_reached = wait;

        let flavor = self.flavor();
        let (code, comment) = if wait && flavor != GCodeFlavor::Teacup {
            let c = if matches!(flavor, GCodeFlavor::MakerWare | GCodeFlavor::Sailfish) {
                "M109"
            } else {
                "M190"
            };
            (c, "set bed temperature and wait for it to be reached")
        } else {
            ("M140", "set bed temperature")
        };

        let prefix = if matches!(flavor, GCodeFlavor::Mach3 | GCodeFlavor::Machinekit) {
            'P'
        } else {
            'S'
        };
        let mut gcode = format!("{code} {prefix}{temperature} ; {comment}\n");
        if flavor == GCodeFlavor::Teacup && wait {
            gcode.push_str("M116 ; wait for bed temperature to be reached\n");
        }
        gcode
    }

    #[must_use]
    pub fn set_chamber_temperature(&self, temperature: u32, wait: bool, accurate: bool) -> String {
        let (code, comment) = if wait {
            (
                "M191",
                "set chamber temperature and wait for it to be reached",
            )
        } else {
            ("M141", "set chamber temperature")
        };
        let param = if accurate { 'R' } else { 'S' };
        format!("{code} {param}{temperature} ; {comment}\n")
    }

    pub fn set_print_acceleration(&mut self, acceleration: u32) -> String {
        self.set_acceleration_internal(Acceleration::Print, acceleration)
    }

    pub fn set_travel_acceleration(&mut self, acceleration: u32) -> String {
        self.set_acceleration_internal(Acceleration::Travel, acceleration)
    }

    fn set_acceleration_internal(&mut self, kind: Acceleration, mut acceleration: u32) -> String {
        if kind == Acceleration::Print
            && self.max_acceleration > 0
            && acceleration > self.max_acceleration
        {
            acceleration = self.max_acceleration;
        }
        if kind == Acceleration::Travel
            && self.max_travel_acceleration > 0
            && acceleration > self.max_travel_acceleration
        {
            acceleration = self.max_travel_acceleration;
        }

        let flavor = self.flavor();
        let separate_travel =
            kind == Acceleration::Travel && Self::supports_separate_travel_acceleration(flavor);
        let last_value = if separate_travel {
            &mut self.last_travel_acceleration
        } else {
            &mut self.last_acceleration
        };
        if acceleration == 0 || acceleration == *last_value {
            return String::new();
        }
        *last_value = acceleration;

        let mut gcode = match flavor {
            GCodeFlavor::Repetier => {
                let cmd = if separate_travel { "M202" } else { "M201" };
                format!("{cmd} X{acceleration} Y{acceleration}")
            }
            GCodeFlavor::RepRapFirmware | GCodeFlavor::MarlinFirmware => {
                let param = if separate_travel { 'T' } else { 'P' };
                format!("M204 {param}{acceleration}")
            }
            _ => format!("M204 S{acceleration}"),
        };
        if self.gcode_comments() {
            gcode.push_str(" ; adjust acceleration");
        }
        gcode.push('\n');
        gcode
    }

    #[must_use]
    pub fn set_junction_deviation(&self, junction_deviation: f64) -> String {
        if self.flavor() == GCodeFlavor::MarlinFirmware
            && junction_deviation > 0.0
            && self.max_junction_deviation > 0.0
        {
            let val = junction_deviation.min(self.max_junction_deviation);
            format!("M205 J{val:.3} ; sets the junction deviation, mm\n")
        } else {
            String::new()
        }
    }

    #[must_use]
    pub fn reset_e(&self, force: bool) -> String {
        let flavor = self.flavor();
        let extruder_unchanged = self.extruder().is_some_and(|e| e.position() == 0.0);
        if matches!(
            flavor,
            GCodeFlavor::Mach3 | GCodeFlavor::MakerWare | GCodeFlavor::Sailfish
        ) || self.use_relative_e_distances()
            || (self.extruder().is_some() && extruder_unchanged && !force)
            || self.extrusion_axis.is_empty()
        {
            String::new()
        } else if self.gcode_comments() {
            format!("G92 {}0 ; reset extrusion distance\n", self.extrusion_axis)
        } else {
            format!("G92 {}0\n", self.extrusion_axis)
        }
    }

    #[must_use]
    pub fn update_progress(&self, num: u32, tot: u32, allow_100: bool) -> String {
        let flavor = self.flavor();
        if !matches!(flavor, GCodeFlavor::MakerWare | GCodeFlavor::Sailfish) {
            return String::new();
        }
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let mut percent = (100.0 * f64::from(num) / f64::from(tot) + 0.5).floor() as u32;
        if !allow_100 {
            percent = percent.min(99);
        }
        if self.gcode_comments() {
            format!("M73 P{percent} ; update progress\n")
        } else {
            format!("M73 P{percent}\n")
        }
    }

    #[must_use]
    pub fn need_toolchange(&self, extruder_id: u32) -> bool {
        self.extruder().is_none_or(|e| e.id() != extruder_id)
    }

    pub fn set_extruder(&mut self, extruder_id: u32) -> String {
        if self.need_toolchange(extruder_id) {
            self.toolchange(extruder_id)
        } else {
            String::new()
        }
    }

    #[must_use]
    pub fn toolchange_prefix(&self) -> &'static str {
        match self.flavor() {
            GCodeFlavor::MakerWare => "M135 T",
            GCodeFlavor::Sailfish => "M108 T",
            _ => "T",
        }
    }

    /// Switches active extruder.
    ///
    /// # Panics
    /// Panics if `extruder_id` is not present in `self.extruders`.
    pub fn toolchange(&mut self, extruder_id: u32) -> String {
        let idx = self
            .extruders
            .binary_search_by_key(&extruder_id, Extruder::id)
            .expect("extruder_id not found in GCodeWriter::toolchange");
        self.current_extruder_idx = Some(idx);

        let mut gcode = String::new();
        if self.multiple_extruders {
            let _ = write!(gcode, "{}{}", self.toolchange_prefix(), extruder_id);
            if self.gcode_comments() {
                gcode.push_str(" ; change extruder");
            }
            gcode.push('\n');
            gcode.push_str(&self.reset_e(true));
        }
        gcode
    }

    #[must_use]
    pub fn set_speed(&self, f: f64, comment: &str, cooling_marker: &str) -> String {
        debug_assert!(f > 0.0 && f < 100_000.0);
        let mut w = GCodeG1Formatter::new();
        w.emit_f(f);
        w.emit_comment(self.gcode_comments(), comment);
        w.emit_str(cooling_marker);
        w.finish()
    }

    pub fn travel_to_xy_force(&mut self, point: [f64; 2], comment: &str) -> String {
        let mut w = GCodeG1Formatter::new();
        w.emit_xy(point);
        w.emit_f(get_float(&self.config, "travel_speed", 130.0) * 60.0);
        w.emit_comment(self.gcode_comments(), comment);
        self.pos[0] = point[0];
        self.pos[1] = point[1];
        w.finish()
    }

    pub fn travel_to_xy(&mut self, point: [f64; 2], comment: &str) -> String {
        if (point[0] - self.pos[0]).abs() < XYZ_EPSILON
            && (point[1] - self.pos[1]).abs() < XYZ_EPSILON
        {
            String::new()
        } else {
            self.travel_to_xy_force(point, comment)
        }
    }

    pub fn travel_to_xy_g2g3_ij(
        &mut self,
        point: [f64; 2],
        ij: [f64; 2],
        ccw: bool,
        comment: &str,
    ) -> String {
        self.pos[0] = point[0];
        self.pos[1] = point[1];
        let mut w = GCodeG2G3Formatter::new(ccw);
        w.emit_xy(point);
        w.emit_ij(ij);
        w.emit_comment(self.gcode_comments(), comment);
        w.finish()
    }

    pub fn travel_to_xyz(&mut self, to: [f64; 3], comment: &str) -> String {
        let same_xy =
            (to[0] - self.pos[0]).abs() < XYZ_EPSILON && (to[1] - self.pos[1]).abs() < XYZ_EPSILON;
        let same_z = (to[2] - self.pos[2]).abs() < XYZ_EPSILON;
        if same_xy && same_z {
            String::new()
        } else if same_xy {
            self.travel_to_z_force(to[2], comment)
        } else if same_z {
            self.travel_to_xy_force([to[0], to[1]], comment)
        } else {
            self.travel_to_xyz_force(to, comment)
        }
    }

    pub fn travel_to_xyz_force(&mut self, to: [f64; 3], comment: &str) -> String {
        let mut w = GCodeG1Formatter::new();
        w.emit_xyz(to);

        let mut speed = get_float(&self.config, "travel_speed", 130.0);
        let speed_z = get_float(&self.config, "travel_speed_z", 0.0);
        if speed_z != 0.0 {
            let dx = to[0] - self.pos[0];
            let dy = to[1] - self.pos[1];
            let dz = to[2] - self.pos[2];
            let distance = (dx * dx + dy * dy + dz * dz).sqrt();
            if distance > 0.0 {
                let abs_unit_z = dz.abs() / distance;
                let speed_vector_z = abs_unit_z * speed;
                if speed_vector_z > speed_z {
                    speed = speed_z / abs_unit_z;
                }
            }
        }
        w.emit_f(speed * 60.0);
        w.emit_comment(self.gcode_comments(), comment);
        self.pos = to;
        w.finish()
    }

    pub fn travel_to_z(&mut self, z: f64, comment: &str) -> String {
        if (self.pos[2] - z).abs() < XYZ_EPSILON {
            String::new()
        } else {
            self.travel_to_z_force(z, comment)
        }
    }

    pub fn travel_to_z_force(&mut self, z: f64, comment: &str) -> String {
        let mut speed = get_float(&self.config, "travel_speed_z", 0.0);
        if speed == 0.0 {
            speed = get_float(&self.config, "travel_speed", 130.0);
        }
        let mut w = GCodeG1Formatter::new();
        w.emit_z(z);
        w.emit_f(speed * 60.0);
        w.emit_comment(self.gcode_comments(), comment);
        self.pos[2] = z;
        w.finish()
    }

    /// Extrudes to XY.
    ///
    /// # Panics
    /// Panics if no active extruder is selected.
    pub fn extrude_to_xy(&mut self, point: [f64; 2], d_e: f64, comment: &str) -> String {
        self.pos[0] = point[0];
        self.pos[1] = point[1];
        let emit_e = self
            .extruder_mut()
            .expect("active extruder required")
            .extrude(d_e)
            .1;
        let mut w = GCodeG1Formatter::new();
        w.emit_xy(point);
        w.emit_e(&self.extrusion_axis, emit_e);
        w.emit_comment(self.gcode_comments(), comment);
        w.finish()
    }

    /// Extrudes to XYZ.
    ///
    /// # Panics
    /// Panics if no active extruder is selected.
    pub fn extrude_to_xyz(&mut self, point: [f64; 3], d_e: f64, comment: &str) -> String {
        self.pos = point;
        let emit_e = self
            .extruder_mut()
            .expect("active extruder required")
            .extrude(d_e)
            .1;
        let mut w = GCodeG1Formatter::new();
        w.emit_xyz(point);
        w.emit_e(&self.extrusion_axis, emit_e);
        w.emit_comment(self.gcode_comments(), comment);
        w.finish()
    }

    /// Extrudes along a G2/G3 arc to XY.
    ///
    /// # Panics
    /// Panics if no active extruder is selected.
    pub fn extrude_to_xy_g2g3_ij(
        &mut self,
        point: [f64; 2],
        ij: [f64; 2],
        ccw: bool,
        d_e: f64,
        comment: &str,
    ) -> String {
        self.pos[0] = point[0];
        self.pos[1] = point[1];
        let emit_e = self
            .extruder_mut()
            .expect("active extruder required")
            .extrude(d_e)
            .1;
        let mut w = GCodeG2G3Formatter::new(ccw);
        w.emit_xy(point);
        w.emit_ij(ij);
        w.emit_e(&self.extrusion_axis, emit_e);
        w.emit_comment(self.gcode_comments(), comment);
        w.finish()
    }

    /// Retracts filament.
    ///
    /// # Panics
    /// Panics if no active extruder is selected.
    pub fn retract(&mut self, before_wipe: bool) -> String {
        let (factor, length, restart_extra) = {
            let ext = self.extruder().expect("active extruder required");
            let factor = if before_wipe {
                ext.retract_before_wipe()
            } else {
                1.0
            };
            (factor, ext.retract_length(), ext.retract_restart_extra())
        };
        self.retract_internal(factor * length, restart_extra, "retract")
    }

    /// Retracts filament for toolchange.
    ///
    /// # Panics
    /// Panics if no active extruder is selected.
    pub fn retract_for_toolchange(&mut self, before_wipe: bool) -> String {
        let (factor, length, restart_extra) = {
            let ext = self.extruder().expect("active extruder required");
            let factor = if before_wipe {
                ext.retract_before_wipe()
            } else {
                1.0
            };
            (
                factor,
                ext.retract_length_toolchange(),
                ext.retract_restart_extra_toolchange(),
            )
        };
        self.retract_internal(factor * length, restart_extra, "retract for toolchange")
    }

    fn retract_internal(
        &mut self,
        mut length: f64,
        mut restart_extra: f64,
        comment: &str,
    ) -> String {
        let firmware_retraction = self.use_firmware_retraction();
        if firmware_retraction {
            length = 1.0;
        }
        if self.use_volumetric_e() {
            let d = self
                .extruder()
                .expect("active extruder required")
                .filament_diameter();
            let area = d * d * PI / 4.0;
            length *= area;
            restart_extra *= area;
        }

        let (d_e, emit_e, retract_speed) = {
            let ext = self.extruder_mut().expect("active extruder required");
            let (d_e, emit_e) = ext.retract(length, restart_extra);
            (d_e, emit_e, ext.retract_speed())
        };

        let mut gcode = String::new();
        if d_e != 0.0 {
            if firmware_retraction {
                gcode.push_str(if self.flavor() == GCodeFlavor::Machinekit {
                    "G22 ; retract\n"
                } else {
                    "G10 ; retract\n"
                });
            } else if !self.extrusion_axis.is_empty() {
                let mut w = GCodeG1Formatter::new();
                w.emit_e(&self.extrusion_axis, emit_e);
                w.emit_f(f64::from(retract_speed) * 60.0);
                w.emit_comment(self.gcode_comments(), comment);
                gcode = w.finish();
            }
        }
        if self.flavor() == GCodeFlavor::MakerWare {
            gcode.push_str("M103 ; extruder off\n");
        }
        gcode
    }

    /// Unretracts filament.
    ///
    /// # Panics
    /// Panics if no active extruder is selected.
    pub fn unretract(&mut self) -> String {
        let mut gcode = String::new();
        let flavor = self.flavor();
        if flavor == GCodeFlavor::MakerWare {
            gcode.push_str("M101 ; extruder on\n");
        }
        let firmware_retraction = self.use_firmware_retraction();
        let (d_e, emit_e, deretract_speed) = {
            let ext = self.extruder_mut().expect("active extruder required");
            let (d_e, emit_e) = ext.unretract();
            (d_e, emit_e, ext.deretract_speed())
        };

        if d_e != 0.0 {
            if firmware_retraction {
                gcode.push_str(if flavor == GCodeFlavor::Machinekit {
                    "G23 ; unretract\n"
                } else {
                    "G11 ; unretract\n"
                });
                gcode.push_str(&self.reset_e(false));
            } else if !self.extrusion_axis.is_empty() {
                let mut w = GCodeG1Formatter::new();
                w.emit_e(&self.extrusion_axis, emit_e);
                w.emit_f(f64::from(deretract_speed) * 60.0);
                w.emit_comment(self.gcode_comments(), " ; unretract");
                gcode.push_str(&w.finish());
            }
        }
        gcode
    }

    #[must_use]
    pub const fn get_position(&self) -> [f64; 3] {
        self.pos
    }

    pub fn update_position(&mut self, new_pos: [f64; 3]) {
        self.pos = new_pos;
    }

    #[must_use]
    pub const fn supports_separate_travel_acceleration(flavor: GCodeFlavor) -> bool {
        matches!(
            flavor,
            GCodeFlavor::Repetier | GCodeFlavor::MarlinFirmware | GCodeFlavor::RepRapFirmware
        )
    }

    #[must_use]
    pub fn set_fan_static(gcode_flavor: GCodeFlavor, gcode_comments: bool, speed: u32) -> String {
        let mut gcode = String::new();
        if speed == 0 {
            match gcode_flavor {
                GCodeFlavor::Teacup => gcode.push_str("M106 S0"),
                GCodeFlavor::MakerWare | GCodeFlavor::Sailfish => gcode.push_str("M127"),
                _ => gcode.push_str("M107"),
            }
            if gcode_comments {
                gcode.push_str(" ; disable fan");
            }
            gcode.push('\n');
        } else {
            let pwm = 255.0 * f64::from(speed) / 100.0;
            match gcode_flavor {
                GCodeFlavor::MakerWare | GCodeFlavor::Sailfish => gcode.push_str("M126"),
                GCodeFlavor::Mach3 | GCodeFlavor::Machinekit => {
                    let _ = write!(gcode, "M106 P{pwm}");
                }
                _ => {
                    let _ = write!(gcode, "M106 S{pwm}");
                }
            }
            if gcode_comments {
                gcode.push_str(" ; enable fan");
            }
            gcode.push('\n');
        }
        gcode
    }

    #[must_use]
    pub fn set_fan(&self, speed: u32) -> String {
        Self::set_fan_static(self.flavor(), self.gcode_comments(), speed)
    }
}
