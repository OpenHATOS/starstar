// Ported from PrusaSlicer 2.9.7 `src/libslic3r/GCode/LabelObjects.hpp` and
// `src/libslic3r/GCode/LabelObjects.cpp` (plus `Polygon::centroid` and
// `MultiPoint::douglas_peucker` from `Polygon.cpp` / `MultiPoint.hpp`).
//
// Copyright (c) Prusa Research a.s. / Slic3r contributors — AGPLv3.

use std::fmt::Write as _;

use starstar_slicer_geom::Point;

use crate::writer::{GCodeFlavor, GCodeWriter};

const SCALING_FACTOR: f64 = 1e-6;
const DOUGLAS_PEUCKER_TOLERANCE: f64 = 50_000.0;
const NAME_LEN_LIMIT: usize = 60;
const KLIPPER_BANNED_CHARS: &str = "\x08\t\n\x0b\x0c\r \"#%&'*-./:;<>\\";

/// `LabelObjectsStyle` in `PrintConfig.hpp` (`gcode_label_objects`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LabelObjectsStyle {
    #[default]
    Disabled,
    Octoprint,
    Firmware,
}

impl LabelObjectsStyle {
    /// Parses `gcode_label_objects` config value (`"disabled"`, `"octoprint"`, `"firmware"`).
    #[must_use]
    pub fn from_config_str(s: &str) -> Self {
        match s.to_ascii_lowercase().as_str() {
            "octoprint" | "1" | "true" => Self::Octoprint,
            "firmware" => Self::Firmware,
            _ => Self::Disabled,
        }
    }
}

/// Input describing a single `PrintInstance` for `LabelObjects::new`.
#[derive(Debug, Clone)]
pub struct InstanceLabelInput {
    /// Unique identifier for this `PrintInstance` (e.g. index in print).
    pub instance_id: usize,
    /// 0-based index of the `ModelObject` in the `Model`.
    pub object_index: usize,
    /// 0-based index of the `ModelInstance` in the `ModelObject`.
    pub copy_index: usize,
    /// Whether the `ModelObject` has more than one `PrintInstance`.
    pub has_more_instances: bool,
    /// `ModelObject::name` (e.g. `"box-20.stl"`).
    pub name: String,
    /// 2D outline polygon in scaled `Coord` units (`1e-6 mm` per unit).
    pub outline: Vec<Point>,
}

#[derive(Debug, Clone)]
struct LabelData {
    instance_id: usize,
    name: String,
    center: String,
    polygon: String,
    unique_id: usize,
}

/// Port of `Slic3r::GCode::LabelObjects`.
#[derive(Debug, Clone)]
pub struct LabelObjects {
    current_instance: Option<usize>,
    last_operation_instance: Option<usize>,
    style: LabelObjectsStyle,
    flavor: GCodeFlavor,
    label_data: Vec<LabelData>,
}

impl LabelObjects {
    /// Initializes `LabelObjects` from the given print instances, style, and G-code flavor.
    #[must_use]
    pub fn new(
        instances: &[InstanceLabelInput],
        style: LabelObjectsStyle,
        flavor: GCodeFlavor,
    ) -> Self {
        if style == LabelObjectsStyle::Disabled {
            return Self {
                current_instance: None,
                last_operation_instance: None,
                style,
                flavor,
                label_data: Vec::new(),
            };
        }

        let mut label_data = Vec::with_capacity(instances.len());
        for (unique_id, inst) in instances.iter().enumerate() {
            let mut name = truncate_utf8_name(&inst.name, NAME_LEN_LIMIT);

            match style {
                LabelObjectsStyle::Octoprint => {
                    name = format!("{name} id:{} copy {}", inst.object_index, inst.copy_index);
                }
                LabelObjectsStyle::Firmware => {
                    let display_instance_id = inst.copy_index + 1;
                    if inst.has_more_instances {
                        name = format!("{name} (Instance {display_instance_id})");
                    }
                    if flavor == GCodeFlavor::Klipper {
                        name = name
                            .chars()
                            .map(|c| {
                                if KLIPPER_BANNED_CHARS.contains(c) {
                                    '_'
                                } else {
                                    c
                                }
                            })
                            .collect();
                    }
                }
                LabelObjectsStyle::Disabled => {}
            }

            let outline = douglas_peucker(&inst.outline, DOUGLAS_PEUCKER_TOLERANCE);
            let center = polygon_centroid(&outline);
            let center_str = format!("{:.3},{:.3}", unscale_f32(center.x), unscale_f32(center.y));

            let mut polygon_str = String::from("[");
            for (idx, pt) in outline.iter().enumerate() {
                if idx > 0 {
                    polygon_str.push(',');
                }
                let _ = write!(
                    polygon_str,
                    "[{:.3},{:.3}]",
                    unscale_f32(pt.x),
                    unscale_f32(pt.y)
                );
            }
            polygon_str.push(']');

            label_data.push(LabelData {
                instance_id: inst.instance_id,
                name,
                center: center_str,
                polygon: polygon_str,
                unique_id,
            });
        }

        Self {
            current_instance: None,
            last_operation_instance: None,
            style,
            flavor,
            label_data,
        }
    }

    /// Updates the pending target instance. Returns `true` if it changed.
    pub fn update(&mut self, instance_id: Option<usize>) -> bool {
        if self.last_operation_instance == instance_id {
            return false;
        }
        self.last_operation_instance = instance_id;
        true
    }

    /// Starts the pending instance if none is currently active.
    pub fn maybe_start_instance(&mut self, writer: &mut GCodeWriter) -> String {
        if self.current_instance.is_none()
            && let Some(id) = self.last_operation_instance
        {
            self.current_instance = Some(id);
            let mut result = self.start_object(id, false);
            result.push_str(&writer.reset_e(true));
            return result;
        }
        String::new()
    }

    /// Stops the currently active instance, if any.
    pub fn maybe_stop_instance(&mut self) -> String {
        if let Some(id) = self.current_instance {
            let result = self.stop_object(id);
            self.current_instance = None;
            return result;
        }
        String::new()
    }

    /// Stops the current instance and starts the pending instance if they differ.
    pub fn maybe_change_instance(&mut self, writer: &mut GCodeWriter) -> String {
        if self.last_operation_instance != self.current_instance {
            let mut out = self.maybe_stop_instance();
            out.push_str(&self.maybe_start_instance(writer));
            return out;
        }
        String::new()
    }

    /// Returns `true` if an instance is currently active.
    #[must_use]
    pub fn has_active_instance(&self) -> bool {
        self.current_instance.is_some()
    }

    /// Emits the header block declaring all objects (e.g. `M486 S0`, `M486 A...`, `M486 S-1`).
    #[must_use]
    pub fn all_objects_header(&self) -> String {
        if self.style == LabelObjectsStyle::Disabled {
            return String::new();
        }

        let mut out = String::from("\n");
        for label in &self.label_data {
            if self.style == LabelObjectsStyle::Firmware && self.flavor == GCodeFlavor::Klipper {
                use std::fmt::Write as _;
                let _ = writeln!(
                    out,
                    "EXCLUDE_OBJECT_DEFINE NAME='{}' CENTER={} POLYGON={}",
                    label.name, label.center, label.polygon
                );
            } else {
                out.push_str(&self.start_object(label.instance_id, true));
                out.push_str(&self.stop_object(label.instance_id));
            }
        }
        out.push('\n');
        out
    }

    /// Returns the single-line JSON for `; objects_info = {...}` (`GCode::all_objects_header_singleline_json`).
    #[must_use]
    pub fn all_objects_header_singleline_json(&self) -> String {
        let mut out = String::from("{\"objects\":[");
        for (i, label) in self.label_data.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            let _ = write!(
                out,
                "{{\"name\":\"{}\",\"polygon\":{}}}",
                label.name, label.polygon
            );
        }
        out.push_str("]}");
        out
    }

    /// Formats the `; objects_info = {...}\n` comment line emitted at the end of ASCII G-code export.
    #[must_use]
    pub fn objects_info_comment(&self) -> String {
        format!(
            "; objects_info = {}\n",
            self.all_objects_header_singleline_json()
        )
    }

    /// Emits the start-object G-code for `instance_id`.
    #[must_use]
    pub fn start_object(&self, instance_id: usize, include_name: bool) -> String {
        if self.style == LabelObjectsStyle::Disabled {
            return String::new();
        }
        let Some(label) = self
            .label_data
            .iter()
            .find(|ld| ld.instance_id == instance_id)
        else {
            return String::new();
        };

        let mut out = String::new();
        match self.style {
            LabelObjectsStyle::Disabled => {}
            LabelObjectsStyle::Octoprint => {
                use std::fmt::Write as _;
                let _ = writeln!(out, "; printing object {}", label.name);
            }
            LabelObjectsStyle::Firmware => match self.flavor {
                GCodeFlavor::MarlinFirmware
                | GCodeFlavor::MarlinLegacy
                | GCodeFlavor::RepRapFirmware => {
                    let _ = write!(out, "M486 S{}", label.unique_id);
                    if include_name {
                        if self.flavor == GCodeFlavor::RepRapFirmware {
                            let _ = write!(out, " A\"{}\"", label.name);
                        } else {
                            let _ = write!(out, "\nM486 A{}", label.name);
                        }
                    }
                    out.push('\n');
                }
                GCodeFlavor::Klipper => {
                    let _ = writeln!(out, "EXCLUDE_OBJECT_START NAME='{}'", label.name);
                }
                _ => {}
            },
        }
        out
    }

    /// Emits the stop-object G-code for `instance_id`.
    #[must_use]
    pub fn stop_object(&self, instance_id: usize) -> String {
        if self.style == LabelObjectsStyle::Disabled {
            return String::new();
        }
        let Some(label) = self
            .label_data
            .iter()
            .find(|ld| ld.instance_id == instance_id)
        else {
            return String::new();
        };

        let mut out = String::new();
        match self.style {
            LabelObjectsStyle::Disabled => {}
            LabelObjectsStyle::Octoprint => {
                let _ = writeln!(out, "; stop printing object {}", label.name);
            }
            LabelObjectsStyle::Firmware => match self.flavor {
                GCodeFlavor::MarlinFirmware
                | GCodeFlavor::MarlinLegacy
                | GCodeFlavor::RepRapFirmware => {
                    out.push_str("M486 S-1\n");
                }
                GCodeFlavor::Klipper => {
                    let _ = writeln!(out, "EXCLUDE_OBJECT_END NAME='{}'", label.name);
                }
                _ => {}
            },
        }
        out
    }
}

#[allow(clippy::cast_possible_truncation)]
fn unscale_f32(v: i32) -> f32 {
    (f64::from(v) * SCALING_FACTOR) as f32
}

fn truncate_utf8_name(name: &str, limit: usize) -> String {
    if name.len() <= limit {
        return name.to_owned();
    }
    let mut i = limit;
    while i > 0 && !name.is_char_boundary(i) {
        i -= 1;
    }
    format!("{}...", &name[..i])
}

/// Port of `Slic3r::Polygon::centroid()` (`Polygon.cpp`).
#[allow(clippy::cast_possible_truncation)]
fn polygon_centroid(points: &[Point]) -> Point {
    let mut area_sum = 0.0_f64;
    let mut cx = 0.0_f64;
    let mut cy = 0.0_f64;
    if points.len() >= 3 {
        let mut p1x = f64::from(points[points.len() - 1].x);
        let mut p1y = f64::from(points[points.len() - 1].y);
        for p in points {
            let p2x = f64::from(p.x);
            let p2y = f64::from(p.y);
            let a = p1x * p2y - p1y * p2x;
            area_sum += a;
            cx += (p1x + p2x) * a;
            cy += (p1y + p2y) * a;
            p1x = p2x;
            p1y = p2y;
        }
    }
    if area_sum == 0.0 {
        return points.first().copied().unwrap_or(Point::new(0, 0));
    }
    Point::new(
        (cx / (3.0 * area_sum)) as i32,
        (cy / (3.0 * area_sum)) as i32,
    )
}

/// Port of `Slic3r::MultiPoint::douglas_peucker` (`MultiPoint.hpp`).
#[allow(clippy::cast_possible_truncation)]
fn douglas_peucker(src: &[Point], tolerance: f64) -> Vec<Point> {
    if src.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut a = src[0];
    out.push(a);

    if src.len() == 1 {
        return out;
    }
    if src.len() == 2 {
        out.push(src[1]);
        return out;
    }

    let tolerance_sq = (tolerance * tolerance) as i64;
    let mut anchor: usize = 0;
    let mut floater: usize = src.len() - 1;
    let mut dp_stack = Vec::with_capacity(src.len());
    dp_stack.push(floater);
    let mut f = src[floater];

    loop {
        let mut take_floater = false;
        let mut furthest = anchor;

        if anchor + 1 == floater {
            take_floater = true;
        } else {
            let mut max_dist_sq: Option<i64> = None;
            let vx = i64::from(f.x) - i64::from(a.x);
            let vy = i64::from(f.y) - i64::from(a.y);
            let l2 = vx * vx + vy * vy;

            if l2 == 0 {
                for (idx, p) in src.iter().enumerate().take(floater).skip(anchor + 1) {
                    let dx = i64::from(p.x) - i64::from(a.x);
                    let dy = i64::from(p.y) - i64::from(a.y);
                    let dist_sq = dx * dx + dy * dy;
                    if max_dist_sq.is_none_or(|m| dist_sq > m) {
                        max_dist_sq = Some(dist_sq);
                        furthest = idx;
                    }
                }
            } else {
                #[allow(clippy::cast_precision_loss)]
                let dl2 = l2 as f64;
                #[allow(clippy::cast_precision_loss)]
                let dvx = vx as f64;
                #[allow(clippy::cast_precision_loss)]
                let dvy = vy as f64;

                for (idx, p) in src.iter().enumerate().take(floater).skip(anchor + 1) {
                    let vax = i64::from(p.x) - i64::from(a.x);
                    let vay = i64::from(p.y) - i64::from(a.y);
                    let t = vax * vx + vay * vy;
                    let dist_sq = if t <= 0 {
                        vax * vax + vay * vay
                    } else if t >= l2 {
                        let dfx = i64::from(p.x) - i64::from(f.x);
                        let dfy = i64::from(p.y) - i64::from(f.y);
                        dfx * dfx + dfy * dfy
                    } else {
                        #[allow(clippy::cast_precision_loss)]
                        let dt = (t as f64) / dl2;
                        if dt <= 0.0 {
                            vax * vax + vay * vay
                        } else if dt >= 1.0 {
                            let dfx = i64::from(p.x) - i64::from(f.x);
                            let dfy = i64::from(p.y) - i64::from(f.y);
                            dfx * dfx + dfy * dfy
                        } else {
                            let wx = (dt * dvx) as i64;
                            let wy = (dt * dvy) as i64;
                            let dx = wx - vax;
                            let dy = wy - vay;
                            dx * dx + dy * dy
                        }
                    };
                    if max_dist_sq.is_none_or(|m| dist_sq > m) {
                        max_dist_sq = Some(dist_sq);
                        furthest = idx;
                    }
                }
            }

            if let Some(m) = max_dist_sq {
                take_floater = m <= tolerance_sq;
            }
        }

        if take_floater {
            a = f;
            out.push(f);
            anchor = floater;
            dp_stack.pop();
            let Some(&next_floater) = dp_stack.last() else {
                break;
            };
            floater = next_floater;
            f = src[floater];
        } else {
            floater = furthest;
            f = src[floater];
            dp_stack.push(floater);
        }
    }

    out
}
