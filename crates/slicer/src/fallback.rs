// Copyright (c) OpenHATOS
// SPDX-License-Identifier: AGPL-3.0-only

//! Interim `PrusaSlicer` fallback routing for organic supports (`#112`).

/// Which slicer engine produced a sliced output.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlicerEngine {
    /// Native `starstar-slicer` engine.
    Starstar,
    /// Interim `PrusaSlicer` CLI fallback (used for `support_material_style = organic`).
    PrusaSlicerFallback,
}

impl SlicerEngine {
    /// Returns the human-readable engine identifier for job metadata / generator lines.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Starstar => "starstar-slicer",
            Self::PrusaSlicerFallback => "prusaslicer-fallback",
        }
    }
}

/// Selects the slicer engine for a job.
///
/// Routes jobs with `support_material = true` and `support_material_style = "organic"`
/// to [`SlicerEngine::PrusaSlicerFallback`].
#[must_use]
pub fn select_slicer_engine(support_material: bool, support_material_style: &str) -> SlicerEngine {
    if support_material
        && support_material_style
            .trim()
            .eq_ignore_ascii_case("organic")
    {
        SlicerEngine::PrusaSlicerFallback
    } else {
        SlicerEngine::Starstar
    }
}

#[cfg(test)]
mod tests {
    use super::{SlicerEngine, select_slicer_engine};

    #[test]
    fn routes_organic_supports_to_fallback_only_when_enabled() {
        assert_eq!(
            select_slicer_engine(true, "organic"),
            SlicerEngine::PrusaSlicerFallback
        );
        assert_eq!(
            select_slicer_engine(false, "organic"),
            SlicerEngine::Starstar
        );
        assert_eq!(select_slicer_engine(true, "snug"), SlicerEngine::Starstar);
        assert_eq!(select_slicer_engine(true, "grid"), SlicerEngine::Starstar);
    }
}
