//! Extrusion flow calculations.
//!
//! Translated from `src/libslic3r/Flow.{hpp,cpp}` of `PrusaSlicer` `version_2.9.7`.
//! Copyright (C) Prusa Research 2016 - 2023 Vojtěch Bubník et al.
//! Copyright (C) Slic3r 2012 - 2015 Alessandro Ranellucci et al.
//! (`AGPL-3.0-only`).

#![allow(clippy::cast_possible_truncation, clippy::float_cmp)]

use std::f64::consts::PI;

use starstar_slicer_geom::{Coord, scale_};
use thiserror::Error;

/// Extra spacing of bridge threads, in mm (`BRIDGE_EXTRA_SPACING`).
pub const BRIDGE_EXTRA_SPACING: f64 = 0.05;

/// Role of an extrusion flow (`FlowRole` in `Flow.hpp:31-39`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FlowRole {
    ExternalPerimeter,
    Perimeter,
    Infill,
    SolidInfill,
    TopSolidInfill,
    SupportMaterial,
    SupportMaterialInterface,
}

/// Errors returned by [`Flow`] construction or queries (`FlowError` in `Flow.hpp:41-64`).
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum FlowError {
    #[error(
        "Flow::spacing() produced negative spacing. Did you set some extrusion width too small?"
    )]
    NegativeSpacing,
    #[error(
        "Flow::mm3_per_mm() produced negative flow. Did you set some extrusion width too small?"
    )]
    NegativeFlow,
    #[error("Invalid flow height supplied to new_from_config_width()")]
    InvalidHeight,
    #[error("Invalid spacing supplied to Flow::with_spacing()")]
    InvalidSpacing,
}

/// Extrusion cross-section and spacing (`Flow` in `Flow.hpp:66-146`).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Flow {
    width: f32,
    height: f32,
    spacing: f32,
    nozzle_diameter: f32,
    bridge: bool,
}

impl Flow {
    /// Constructs a non-bridging `Flow` using the rounded-rectangle extrusion model.
    ///
    /// # Errors
    ///
    /// Returns [`FlowError::NegativeSpacing`] when the computed spacing is `<= 0.0`.
    pub fn new(width: f32, height: f32, nozzle_diameter: f32) -> Result<Self, FlowError> {
        let spacing = Self::rounded_rectangle_extrusion_spacing(width, height)?;
        Ok(Self {
            width,
            height,
            spacing,
            nozzle_diameter,
            bridge: false,
        })
    }

    /// Constructs a bridging `Flow` (`Flow::bridging_flow`).
    #[must_use]
    pub fn bridging_flow(dmr: f32, nozzle_diameter: f32) -> Self {
        Self {
            width: dmr,
            height: dmr,
            spacing: Self::bridge_extrusion_spacing(dmr),
            nozzle_diameter,
            bridge: true,
        }
    }

    /// Constructs a `Flow` from a `FloatOrPercent` config width (`Flow::new_from_config_width`).
    ///
    /// # Errors
    ///
    /// Returns [`FlowError::InvalidHeight`] if `height <= 0.0`, or [`FlowError::NegativeSpacing`]
    /// if the resulting spacing is `<= 0.0`.
    pub fn new_from_config_width(
        role: FlowRole,
        width_value: f64,
        is_percent: bool,
        nozzle_diameter: f32,
        height: f32,
    ) -> Result<Self, FlowError> {
        if height <= 0.0 {
            return Err(FlowError::InvalidHeight);
        }
        let w = if !is_percent && width_value == 0.0 {
            Self::auto_extrusion_width(role, nozzle_diameter)
        } else if is_percent {
            (width_value * 0.01 * f64::from(height)) as f32
        } else {
            width_value as f32
        };
        Self::new(w, height, nozzle_diameter)
    }

    /// Sane extrusion width default based on nozzle diameter (`Flow::auto_extrusion_width`).
    #[must_use]
    pub fn auto_extrusion_width(role: FlowRole, nozzle_diameter: f32) -> f32 {
        match role {
            FlowRole::SupportMaterial
            | FlowRole::SupportMaterialInterface
            | FlowRole::TopSolidInfill => nozzle_diameter,
            FlowRole::ExternalPerimeter
            | FlowRole::Perimeter
            | FlowRole::SolidInfill
            | FlowRole::Infill => 1.125_f32 * nozzle_diameter,
        }
    }

    /// Spacing of extrusions with rounded-rectangle model (`Flow::rounded_rectangle_extrusion_spacing`).
    ///
    /// # Errors
    ///
    /// Returns [`FlowError::NegativeSpacing`] if `out <= 0.0`.
    pub fn rounded_rectangle_extrusion_spacing(width: f32, height: f32) -> Result<f32, FlowError> {
        let out = width - height * ((1.0_f64 - 0.25_f64 * PI) as f32);
        if out <= 0.0 {
            return Err(FlowError::NegativeSpacing);
        }
        Ok(out)
    }

    /// Width of extrusions from spacing and height (`Flow::rounded_rectangle_extrusion_width_from_spacing`).
    #[must_use]
    pub fn rounded_rectangle_extrusion_width_from_spacing(spacing: f32, height: f32) -> f32 {
        (f64::from(spacing) + f64::from(height) * (1.0_f64 - 0.25_f64 * PI)) as f32
    }

    /// Spacing of round bridge thread extrusions (`Flow::bridge_extrusion_spacing`).
    #[must_use]
    pub fn bridge_extrusion_spacing(dmr: f32) -> f32 {
        (f64::from(dmr) + BRIDGE_EXTRA_SPACING) as f32
    }

    /// Maximum width of a non-bridging extrusion, or bridge thread diameter.
    #[must_use]
    pub const fn width(&self) -> f32 {
        self.width
    }

    /// Scaled extrusion width (`coord_t(scale_(m_width))`).
    #[must_use]
    pub fn scaled_width(&self) -> Coord {
        scale_(f64::from(self.width)) as Coord
    }

    /// Layer height (or bridge thread diameter).
    #[must_use]
    pub const fn height(&self) -> f32 {
        self.height
    }

    /// Spacing between extrusion centerlines.
    #[must_use]
    pub const fn spacing(&self) -> f32 {
        self.spacing
    }

    /// Scaled extrusion spacing (`coord_t(scale_(m_spacing))`).
    #[must_use]
    pub fn scaled_spacing(&self) -> Coord {
        scale_(f64::from(self.spacing)) as Coord
    }

    /// Nozzle diameter.
    #[must_use]
    pub const fn nozzle_diameter(&self) -> f32 {
        self.nozzle_diameter
    }

    /// Whether this is a bridging flow.
    #[must_use]
    pub const fn bridge(&self) -> bool {
        self.bridge
    }

    /// Elephant foot compensation spacing (`Flow::scaled_elephant_foot_spacing`).
    #[must_use]
    #[allow(clippy::cast_precision_loss, clippy::manual_midpoint)]
    pub fn scaled_elephant_foot_spacing(&self) -> Coord {
        (0.5_f32 * (self.scaled_width() as f32 + 0.6_f32 * self.scaled_spacing() as f32)) as Coord
    }

    /// Cross-section area of the extrusion in mm³/mm (`Flow::mm3_per_mm`).
    ///
    /// # Errors
    ///
    /// Returns [`FlowError::NegativeFlow`] when the area is `<= 0.0`.
    pub fn mm3_per_mm(&self) -> Result<f64, FlowError> {
        let res: f32 = if self.bridge {
            ((f64::from(self.width) * f64::from(self.width)) * 0.25 * PI) as f32
        } else {
            (f64::from(self.height)
                * (f64::from(self.width) - f64::from(self.height) * (1.0 - 0.25 * PI)))
                as f32
        };
        if res <= 0.0 {
            return Err(FlowError::NegativeFlow);
        }
        Ok(f64::from(res))
    }

    /// Returns a copy with adjusted width.
    ///
    /// # Errors
    ///
    /// Returns [`FlowError::InvalidSpacing`] for bridge flows or [`FlowError::NegativeSpacing`]
    /// if the new spacing is `<= 0.0`.
    pub fn with_width(&self, width: f32) -> Result<Self, FlowError> {
        if self.bridge {
            return Err(FlowError::InvalidSpacing);
        }
        Self::new(width, self.height, self.nozzle_diameter)
    }

    /// Returns a copy with adjusted height.
    ///
    /// # Errors
    ///
    /// Returns [`FlowError::InvalidSpacing`] for bridge flows or [`FlowError::NegativeSpacing`]
    /// if the new spacing is `<= 0.0`.
    pub fn with_height(&self, height: f32) -> Result<Self, FlowError> {
        if self.bridge {
            return Err(FlowError::InvalidSpacing);
        }
        Self::new(self.width, height, self.nozzle_diameter)
    }

    /// Adjusts flow for a new spacing (`Flow::with_spacing`).
    ///
    /// # Errors
    ///
    /// Returns [`FlowError::InvalidSpacing`] if `width < height` for non-bridging flows.
    pub fn with_spacing(&self, new_spacing: f32) -> Result<Self, FlowError> {
        let mut out = *self;
        if self.bridge {
            let gap = self.spacing - self.width;
            let new_diameter = new_spacing - gap;
            out.width = new_diameter;
            out.height = new_diameter;
        } else {
            out.width += new_spacing - self.spacing;
            if out.width < out.height {
                return Err(FlowError::InvalidSpacing);
            }
        }
        out.spacing = new_spacing;
        Ok(out)
    }

    /// Adjusts width/height to reach `area_new` while maintaining spacing (`Flow::with_cross_section`).
    ///
    /// # Errors
    ///
    /// Returns [`FlowError`] if `self.bridge` is true or the resulting flow parameters are invalid.
    pub fn with_cross_section(&self, area_new: f32) -> Result<Self, FlowError> {
        const EPSILON: f32 = 1e-4;
        if self.bridge {
            return Err(FlowError::InvalidSpacing);
        }
        let area = self.mm3_per_mm()? as f32;
        if area_new > area + EPSILON {
            let new_full_spacing = area_new / self.height;
            if new_full_spacing > self.spacing {
                let height = area_new / self.spacing;
                Ok(Self {
                    width: Self::rounded_rectangle_extrusion_width_from_spacing(
                        self.spacing,
                        height,
                    ),
                    height,
                    spacing: self.spacing,
                    nozzle_diameter: self.nozzle_diameter,
                    bridge: false,
                })
            } else {
                Ok(Self {
                    width: Self::rounded_rectangle_extrusion_width_from_spacing(
                        area_new / self.height,
                        self.height,
                    ),
                    height: self.height,
                    spacing: self.spacing,
                    nozzle_diameter: self.nozzle_diameter,
                    bridge: false,
                })
            }
        } else if area_new < area - EPSILON {
            let width_new = self.width - (area - area_new) / self.height;
            if width_new > self.height {
                Ok(Self {
                    width: width_new,
                    height: self.height,
                    spacing: self.spacing,
                    nozzle_diameter: self.nozzle_diameter,
                    bridge: false,
                })
            } else {
                let dmr = (2.0_f64 * (f64::from(area_new) / PI).sqrt()) as f32;
                Ok(Self {
                    width: dmr,
                    height: dmr,
                    spacing: self.spacing,
                    nozzle_diameter: self.nozzle_diameter,
                    bridge: false,
                })
            }
        } else {
            Ok(*self)
        }
    }

    /// Scales the cross-section area by `ratio` (`Flow::with_flow_ratio`).
    ///
    /// # Errors
    ///
    /// Returns [`FlowError`] if the resulting flow parameters are invalid.
    pub fn with_flow_ratio(&self, ratio: f64) -> Result<Self, FlowError> {
        let area = self.mm3_per_mm()?;
        self.with_cross_section((area * ratio) as f32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flow_auto_width_and_spacing_match_cpp() {
        let f = Flow::new_from_config_width(FlowRole::Perimeter, 0.0, false, 0.4, 0.2).unwrap();
        assert!((f.width() - 0.45).abs() < 1e-6);
        let top =
            Flow::new_from_config_width(FlowRole::TopSolidInfill, 0.0, false, 0.4, 0.2).unwrap();
        assert!((top.width() - 0.4).abs() < 1e-6);
        let pct = Flow::new_from_config_width(FlowRole::Perimeter, 200.0, true, 0.4, 0.2).unwrap();
        assert!((pct.width() - 0.4).abs() < 1e-6);
        assert!(f.mm3_per_mm().unwrap() > 0.0);
        assert_eq!(f.scaled_width(), 450_000);
    }

    #[test]
    fn flow_rejects_negative_spacing_and_invalid_height() {
        assert_eq!(
            Flow::new(0.01, 0.2, 0.4).unwrap_err(),
            FlowError::NegativeSpacing
        );
        assert_eq!(
            Flow::new_from_config_width(FlowRole::Perimeter, 0.45, false, 0.4, 0.0).unwrap_err(),
            FlowError::InvalidHeight
        );
    }

    #[test]
    fn flow_ratio_preserves_spacing_and_bridge_rejects_non_bridge_edits() {
        let f = Flow::new(0.45, 0.2, 0.4).unwrap();
        let reduced = f.with_flow_ratio(0.8).unwrap();
        assert!((reduced.spacing() - f.spacing()).abs() < 1e-6);
        assert!(reduced.mm3_per_mm().unwrap() < f.mm3_per_mm().unwrap());

        let bridge = Flow::bridging_flow(0.4, 0.4);
        assert_eq!(
            bridge.with_width(0.4).unwrap_err(),
            FlowError::InvalidSpacing
        );
        assert_eq!(
            bridge.with_height(0.4).unwrap_err(),
            FlowError::InvalidSpacing
        );
        assert_eq!(
            bridge.with_flow_ratio(1.2).unwrap_err(),
            FlowError::InvalidSpacing
        );
    }
}
