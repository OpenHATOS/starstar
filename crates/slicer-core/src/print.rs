//! Top-level sequential `Print`, `PrintObject`, and `PrintRegion` pipeline skeleton.
//!
//! Translated from `src/libslic3r/{PrintBase,Print,PrintObject,PrintObjectSlice,PrintRegion}.{hpp,cpp}`
//! of `PrusaSlicer` `version_2.9.7`.
//! Copyright (C) Prusa Research 2016 - 2023 Vojtěch Bubník et al.
//! Copyright (C) Slic3r 2011 - 2015 Alessandro Ranellucci et al.
//! (`AGPL-3.0-only`).

#![allow(clippy::cast_possible_truncation, clippy::float_cmp)]

use starstar_slicer_config::flat::FlatConfig;
use starstar_slicer_config::value::{FloatOrPercent, Value};
use starstar_slicer_geom::{BoundingBox, Point};
use starstar_slicer_mesh::TriangleMesh;
use starstar_slicer_mesh::slicer::{
    MeshSlicingParams, MeshSlicingParamsEx, SlicingMode, slice_mesh_ex,
};
use thiserror::Error;

use crate::flow::{Flow, FlowError, FlowRole};
use crate::layer::{Layer, LayerRegion};
use crate::perimeter::{PerimeterParams, process_classic};
use crate::slicing::{SlicingParameters, generate_layer_height_profile, generate_object_layers};
use crate::surface::{Surface, SurfaceType};

/// Print-wide pipeline steps (`PrintStep` in `Print.hpp:74-87`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PrintStep {
    WipeTower = 0,
    AlertWhenSupportsNeeded = 1,
    SkirtBrim = 2,
    GCodeExport = 3,
}

impl PrintStep {
    const COUNT: usize = 4;
}

/// Per-object pipeline steps (`PrintObjectStep` in `Print.hpp:89-92`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PrintObjectStep {
    Slice = 0,
    Perimeters = 1,
    PrepareInfill = 2,
    Infill = 3,
    Ironing = 4,
    SupportSpotsSearch = 5,
    SupportMaterial = 6,
    EstimateCurledExtrusions = 7,
    CalculateOverhangingPerimeters = 8,
}

impl PrintObjectStep {
    const COUNT: usize = 9;
}

/// Tracks completion and invalidation of pipeline steps (`PrintStateBase`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepTracker<const N: usize> {
    done: [bool; N],
}

impl<const N: usize> Default for StepTracker<N> {
    fn default() -> Self {
        Self { done: [false; N] }
    }
}

impl<const N: usize> StepTracker<N> {
    #[must_use]
    pub const fn is_done(&self, idx: usize) -> bool {
        self.done[idx]
    }

    pub fn set_started(&mut self, idx: usize) -> bool {
        !self.done[idx]
    }

    pub fn set_done(&mut self, idx: usize) {
        self.done[idx] = true;
    }

    pub fn invalidate_from(&mut self, idx: usize) {
        for flag in &mut self.done[idx..] {
            *flag = false;
        }
    }
}

/// Errors produced by the slicing pipeline.
#[derive(Debug, Error)]
pub enum PrintError {
    #[error(
        "No layers were detected. You might want to repair your STL file(s) or check their size or thickness and retry."
    )]
    NoLayers,
    #[error(transparent)]
    Flow(#[from] FlowError),
    #[error("slicing error: {0}")]
    Slicing(String),
}

/// A group of object volumes sharing a config (`PrintRegion`).
#[derive(Debug, Clone)]
pub struct PrintRegion {
    pub id: usize,
    pub config: FlatConfig,
}

impl PrintRegion {
    #[must_use]
    pub fn new(id: usize, config: FlatConfig) -> Self {
        Self { id, config }
    }

    /// 1-based extruder index for `role` (`PrintRegion::extruder`).
    #[must_use]
    pub fn extruder(&self, role: FlowRole) -> usize {
        let extruder_key = match role {
            FlowRole::ExternalPerimeter | FlowRole::Perimeter => "perimeter_extruder",
            FlowRole::Infill => "infill_extruder",
            FlowRole::SolidInfill | FlowRole::TopSolidInfill => "solid_infill_extruder",
            FlowRole::SupportMaterial => "support_material_extruder",
            FlowRole::SupportMaterialInterface => "support_material_interface_extruder",
        };
        match self.config.get(extruder_key) {
            Some(Value::Int(Some(v))) if *v > 0 => usize::try_from(*v).unwrap_or(1),
            _ => 1,
        }
    }

    /// Nozzle diameter for `role` (`nozzle_diameter` indexed by 0-based `extruder - 1`).
    #[must_use]
    pub fn nozzle_diameter(&self, role: FlowRole) -> f32 {
        let extruder_idx = self.extruder(role).saturating_sub(1);
        match self.config.get("nozzle_diameter") {
            Some(Value::Floats(vals)) if !vals.is_empty() => vals
                .get(extruder_idx)
                .or_else(|| vals.last())
                .and_then(|v| *v)
                .unwrap_or(0.4) as f32,
            _ => 0.4,
        }
    }

    /// Computes extrusion [`Flow`] for `role` at `layer_height` (`PrintRegion::flow`).
    ///
    /// # Errors
    ///
    /// Returns [`FlowError`] if the configured extrusion width produces negative flow/spacing.
    pub fn flow(
        &self,
        role: FlowRole,
        layer_height: f64,
        first_layer: bool,
    ) -> Result<Flow, FlowError> {
        let nozzle_diameter = self.nozzle_diameter(role);
        let key = match role {
            FlowRole::ExternalPerimeter => "external_perimeter_extrusion_width",
            FlowRole::Perimeter => "perimeter_extrusion_width",
            FlowRole::Infill => "infill_extrusion_width",
            FlowRole::SolidInfill => "solid_infill_extrusion_width",
            FlowRole::TopSolidInfill => "top_infill_extrusion_width",
            FlowRole::SupportMaterial | FlowRole::SupportMaterialInterface => {
                "support_material_extrusion_width"
            }
        };

        let mut opt = if first_layer {
            if let Some(Value::FloatOrPercent(Some(v))) =
                self.config.get("first_layer_extrusion_width")
                && v.value != 0.0
            {
                *v
            } else {
                match self.config.get(key) {
                    Some(Value::FloatOrPercent(Some(v))) => *v,
                    _ => FloatOrPercent {
                        value: 0.0,
                        percent: false,
                    },
                }
            }
        } else {
            match self.config.get(key) {
                Some(Value::FloatOrPercent(Some(v))) => *v,
                _ => FloatOrPercent {
                    value: 0.0,
                    percent: false,
                },
            }
        };
        if opt.value == 0.0
            && let Some(Value::FloatOrPercent(Some(v))) = self.config.get("extrusion_width")
        {
            opt = *v;
        }
        Flow::new_from_config_width(
            role,
            opt.value,
            opt.percent,
            nozzle_diameter,
            layer_height as f32,
        )
    }

    /// Computes bridging [`Flow`] for `role` (`LayerRegion::bridging_flow`).
    ///
    /// # Errors
    ///
    /// Returns [`FlowError`] if the underlying flow calculation fails.
    pub fn bridging_flow(
        &self,
        role: FlowRole,
        layer_height: f64,
        first_layer: bool,
        thick_bridges: bool,
        force_thick_bridges: bool,
    ) -> Result<Flow, FlowError> {
        let bridge_flow_ratio = match self.config.get("bridge_flow_ratio") {
            Some(Value::Float(Some(v))) => *v,
            _ => 1.0,
        };
        if !bridge_flow_ratio.is_finite() || bridge_flow_ratio <= 0.0 {
            return Err(FlowError::NegativeFlow);
        }
        if thick_bridges || force_thick_bridges {
            let nozzle_diameter = self.nozzle_diameter(role);
            let dmr = (bridge_flow_ratio.sqrt() as f32) * nozzle_diameter;
            Ok(Flow::bridging_flow(dmr, nozzle_diameter))
        } else {
            self.flow(role, layer_height, first_layer)?
                .with_flow_ratio(bridge_flow_ratio)
        }
    }
}

/// One placed instance of a [`PrintObject`] (`PrintInstance`).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PrintInstance {
    pub shift: Point,
    pub rotation: f64,
}

/// A single printable object and its sliced layers (`PrintObject`).
#[derive(Debug, Clone)]
pub struct PrintObject {
    pub id: usize,
    pub name: String,
    pub mesh: TriangleMesh,
    pub config: FlatConfig,
    pub slicing_params: SlicingParameters,
    pub instances: Vec<PrintInstance>,
    pub layers: Vec<Layer>,
    pub steps: StepTracker<{ PrintObjectStep::COUNT }>,
    pub completed_steps: Vec<PrintObjectStep>,
}

impl PrintObject {
    /// Creates a [`PrintObject`], aligning `mesh` Z-min to `0.0`.
    #[must_use]
    pub fn new(
        id: usize,
        name: impl Into<String>,
        mut mesh: TriangleMesh,
        config: FlatConfig,
        center_xy: Option<[f64; 2]>,
    ) -> Self {
        let min_z = mesh.stats.min[2];
        if min_z != 0.0 {
            mesh.translate([0.0, 0.0, -min_z]);
        }
        let shift = if let Some([cx, cy]) = center_xy {
            #[allow(clippy::manual_midpoint)]
            let mid_x = 0.5 * (f64::from(mesh.stats.min[0]) + f64::from(mesh.stats.max[0]));
            #[allow(clippy::manual_midpoint)]
            let mid_y = 0.5 * (f64::from(mesh.stats.min[1]) + f64::from(mesh.stats.max[1]));
            Point::new_scale(cx - mid_x, cy - mid_y)
        } else {
            Point::ORIGIN
        };
        let object_height = f64::from(mesh.stats.size[2]);
        let slicing_params = SlicingParameters::create_from_config(&config, object_height);

        Self {
            id,
            name: name.into(),
            mesh,
            config,
            slicing_params,
            instances: vec![PrintInstance {
                shift,
                rotation: 0.0,
            }],
            layers: Vec::new(),
            steps: StepTracker::default(),
            completed_steps: Vec::new(),
        }
    }

    #[must_use]
    pub fn bounding_box(&self) -> BoundingBox {
        let mut bbox = BoundingBox::new();
        bbox.extend(Point::new_scale(
            f64::from(self.mesh.stats.min[0]),
            f64::from(self.mesh.stats.min[1]),
        ));
        bbox.extend(Point::new_scale(
            f64::from(self.mesh.stats.max[0]),
            f64::from(self.mesh.stats.max[1]),
        ));
        bbox
    }

    #[must_use]
    pub fn is_step_done(&self, step: PrintObjectStep) -> bool {
        self.steps.is_done(step as usize)
    }

    pub fn invalidate_step(&mut self, step: PrintObjectStep) {
        self.steps.invalidate_from(step as usize);
    }

    /// `posSlice`: generates object layers and slices the mesh at mid-layer Z heights
    /// (`PrintObject::slice` in `PrintObjectSlice.cpp:526-579`).
    ///
    /// # Errors
    ///
    /// Returns [`PrintError::NoLayers`] if no layers are produced.
    pub fn slice(&mut self) -> Result<(), PrintError> {
        if !self.steps.set_started(PrintObjectStep::Slice as usize) {
            return Ok(());
        }

        let profile = generate_layer_height_profile(&self.slicing_params);
        let layer_zs = generate_object_layers(&self.slicing_params, &profile);
        if layer_zs.is_empty() {
            return Err(PrintError::NoLayers);
        }

        let mut layers = Vec::with_capacity(layer_zs.len() / 2);
        let mut slice_zs = Vec::with_capacity(layer_zs.len() / 2);
        for (id, pair) in layer_zs.as_chunks::<2>().0.iter().enumerate() {
            let bottom_z = pair[0];
            let top_z = pair[1];
            let height = top_z - bottom_z;
            let print_z = top_z + self.slicing_params.object_print_z_min;
            #[allow(clippy::manual_midpoint)]
            let slice_z = 0.5 * (bottom_z + top_z);
            let mut layer = Layer::new(id, height, print_z, slice_z);
            layer.regions.push(LayerRegion::new(0));
            layers.push(layer);
            slice_zs.push(slice_z as f32);
        }

        let params = MeshSlicingParamsEx {
            base: MeshSlicingParams {
                mode: SlicingMode::Regular,
                ..MeshSlicingParams::default()
            },
            closing_radius: 0.0,
            extra_offset: 0.0,
            resolution: 0.0,
        };
        let sliced = slice_mesh_ex(&self.mesh.its, &slice_zs, &params);
        for (layer, expolygons) in layers.iter_mut().zip(sliced) {
            layer.lslices = expolygons;
            layer.rebuild_slice_bboxes();
            if let Some(region) = layer.regions.first_mut() {
                region.raw_slices.clone_from(&layer.lslices);
                for ex in &layer.lslices {
                    region
                        .slices
                        .push(Surface::new(SurfaceType::Internal, ex.clone()));
                }
            }
        }

        for idx in 1..layers.len() {
            let (left, right) = layers.split_at_mut(idx);
            Layer::build_up_down_graph(&mut left[idx - 1], &mut right[0]);
        }

        if layers.iter().all(|l| l.lslices.is_empty()) {
            return Err(PrintError::NoLayers);
        }

        self.layers = layers;
        self.steps.set_done(PrintObjectStep::Slice as usize);
        self.completed_steps.push(PrintObjectStep::Slice);
        Ok(())
    }

    /// `posPerimeters` (`PrintObject::make_perimeters`).
    ///
    /// # Errors
    ///
    /// Propagates errors from [`Self::slice`] or [`PerimeterParams::from_config`].
    pub fn make_perimeters(&mut self) -> Result<(), PrintError> {
        self.slice()?;
        if self.steps.set_started(PrintObjectStep::Perimeters as usize) {
            let region = PrintRegion::new(0, self.config.clone());
            let layer_count = self.layers.len();
            let all_lslices: Vec<Vec<starstar_slicer_geom::ExPolygon>> =
                self.layers.iter().map(|l| l.lslices.clone()).collect();

            for layer_id in 0..layer_count {
                let lower = layer_id
                    .checked_sub(1)
                    .map(|idx| all_lslices[idx].as_slice());
                let upper =
                    (layer_id + 1 < layer_count).then(|| all_lslices[layer_id + 1].as_slice());
                let layer = &mut self.layers[layer_id];
                let params =
                    PerimeterParams::from_config(&self.config, &region, layer_id, layer.height)?;
                if let Some(layer_region) = layer.regions.first_mut() {
                    layer_region.perimeters.clear();
                    layer_region.thin_fills.clear();
                    layer_region.fill_expolygons.clear();
                    layer_region.fill_surfaces.clear();
                    for raw_ex in &layer_region.raw_slices {
                        let surface = Surface::new(SurfaceType::Internal, raw_ex.clone());
                        process_classic(
                            &params,
                            &surface,
                            lower,
                            upper,
                            &mut layer_region.perimeters,
                            &mut layer_region.thin_fills,
                            &mut layer_region.fill_expolygons,
                        );
                    }
                    let fill_surfaces: Vec<Surface> = layer_region
                        .fill_expolygons
                        .iter()
                        .cloned()
                        .map(|ex| Surface::new(SurfaceType::Internal, ex))
                        .collect();
                    layer_region.fill_surfaces.append(fill_surfaces);
                }
            }

            self.steps.set_done(PrintObjectStep::Perimeters as usize);
            self.completed_steps.push(PrintObjectStep::Perimeters);
        }
        Ok(())
    }

    /// `posPrepareInfill` (`PrintObject::prepare_infill`).
    ///
    /// # Errors
    ///
    /// Propagates errors from [`Self::make_perimeters`] or infill surface preparation.
    pub fn prepare_infill(&mut self) -> Result<(), PrintError> {
        self.make_perimeters()?;
        if self
            .steps
            .set_started(PrintObjectStep::PrepareInfill as usize)
        {
            crate::infill::prepare_infill(self)?;
            self.steps.set_done(PrintObjectStep::PrepareInfill as usize);
            self.completed_steps.push(PrintObjectStep::PrepareInfill);
        }
        Ok(())
    }

    /// `posInfill` (`PrintObject::infill`).
    ///
    /// # Errors
    ///
    /// Propagates errors from [`Self::prepare_infill`] or infill generation.
    pub fn infill(&mut self) -> Result<(), PrintError> {
        self.prepare_infill()?;
        if self.steps.set_started(PrintObjectStep::Infill as usize) {
            crate::infill::make_fills(self)?;
            self.steps.set_done(PrintObjectStep::Infill as usize);
            self.completed_steps.push(PrintObjectStep::Infill);
        }
        Ok(())
    }

    /// `posIroning` skeleton step (`PrintObject::ironing`).
    ///
    /// # Errors
    ///
    /// Propagates errors from [`Self::infill`].
    pub fn ironing(&mut self) -> Result<(), PrintError> {
        self.infill()?;
        if self.steps.set_started(PrintObjectStep::Ironing as usize) {
            self.steps.set_done(PrintObjectStep::Ironing as usize);
            self.completed_steps.push(PrintObjectStep::Ironing);
        }
        Ok(())
    }

    /// `posSupportSpotsSearch` skeleton step.
    pub fn generate_support_spots(&mut self) {
        if self
            .steps
            .set_started(PrintObjectStep::SupportSpotsSearch as usize)
        {
            self.steps
                .set_done(PrintObjectStep::SupportSpotsSearch as usize);
            self.completed_steps
                .push(PrintObjectStep::SupportSpotsSearch);
        }
    }

    /// `posSupportMaterial` skeleton step.
    pub fn generate_support_material(&mut self) {
        if self
            .steps
            .set_started(PrintObjectStep::SupportMaterial as usize)
        {
            self.steps
                .set_done(PrintObjectStep::SupportMaterial as usize);
            self.completed_steps.push(PrintObjectStep::SupportMaterial);
        }
    }

    /// `posEstimateCurledExtrusions` skeleton step.
    pub fn estimate_curled_extrusions(&mut self) {
        if self
            .steps
            .set_started(PrintObjectStep::EstimateCurledExtrusions as usize)
        {
            self.steps
                .set_done(PrintObjectStep::EstimateCurledExtrusions as usize);
            self.completed_steps
                .push(PrintObjectStep::EstimateCurledExtrusions);
        }
    }

    /// `posCalculateOverhangingPerimeters` skeleton step.
    pub fn calculate_overhanging_perimeters(&mut self) {
        if self
            .steps
            .set_started(PrintObjectStep::CalculateOverhangingPerimeters as usize)
        {
            self.steps
                .set_done(PrintObjectStep::CalculateOverhangingPerimeters as usize);
            self.completed_steps
                .push(PrintObjectStep::CalculateOverhangingPerimeters);
        }
    }
}

/// Top-level sequential print pipeline (`Print` in `Print.hpp`, `Print.cpp:907-990`).
#[derive(Debug, Clone)]
pub struct Print {
    pub config: FlatConfig,
    pub regions: Vec<PrintRegion>,
    pub objects: Vec<PrintObject>,
    pub steps: StepTracker<{ PrintStep::COUNT }>,
    pub completed_steps: Vec<PrintStep>,
}

impl Print {
    /// Creates a [`Print`] with a single default region (`region_id = 0`).
    #[must_use]
    pub fn new(config: FlatConfig) -> Self {
        let region = PrintRegion::new(0, config.clone());
        Self {
            config,
            regions: vec![region],
            objects: Vec::new(),
            steps: StepTracker::default(),
            completed_steps: Vec::new(),
        }
    }

    /// Adds a [`PrintObject`] and returns its index.
    pub fn add_object(
        &mut self,
        name: impl Into<String>,
        mesh: TriangleMesh,
        center_xy: Option<[f64; 2]>,
    ) -> usize {
        self.steps.invalidate_from(PrintStep::WipeTower as usize);
        let id = self.objects.len();
        let object = PrintObject::new(id, name, mesh, self.config.clone(), center_xy);
        self.objects.push(object);
        id
    }

    #[must_use]
    pub fn is_step_done(&self, step: PrintStep) -> bool {
        self.steps.is_done(step as usize)
    }

    /// Executes the sequential `Print::process()` pipeline (`Print.cpp:907-985`).
    ///
    /// # Errors
    ///
    /// Propagates any [`PrintError`] from per-object slicing/perimeters/infill steps.
    pub fn process(&mut self) -> Result<(), PrintError> {
        for obj in &mut self.objects {
            obj.make_perimeters()?;
            obj.infill()?;
            obj.ironing()?;
        }

        for obj in &mut self.objects {
            obj.generate_support_spots();
        }

        if self
            .steps
            .set_started(PrintStep::AlertWhenSupportsNeeded as usize)
        {
            self.steps
                .set_done(PrintStep::AlertWhenSupportsNeeded as usize);
            self.completed_steps
                .push(PrintStep::AlertWhenSupportsNeeded);
        }

        for obj in &mut self.objects {
            obj.generate_support_material();
            obj.estimate_curled_extrusions();
            obj.calculate_overhanging_perimeters();
        }

        if self.steps.set_started(PrintStep::WipeTower as usize) {
            self.steps.set_done(PrintStep::WipeTower as usize);
            self.completed_steps.push(PrintStep::WipeTower);
        }

        if self.steps.set_started(PrintStep::SkirtBrim as usize) {
            self.steps.set_done(PrintStep::SkirtBrim as usize);
            self.completed_steps.push(PrintStep::SkirtBrim);
        }

        Ok(())
    }

    /// Marks `psGCodeExport` completed (`Print.hpp:85`).
    pub fn mark_gcode_exported(&mut self) {
        if self.steps.set_started(PrintStep::GCodeExport as usize) {
            self.steps.set_done(PrintStep::GCodeExport as usize);
            self.completed_steps.push(PrintStep::GCodeExport);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use starstar_slicer_mesh::load_obj_str;

    fn cube_mesh(size: f32) -> TriangleMesh {
        let obj = format!(
            "v 0 0 0\nv {size} 0 0\nv {size} {size} 0\nv 0 {size} 0\n\
             v 0 0 {size}\nv {size} 0 {size}\nv {size} {size} {size}\nv 0 {size} {size}\n\
             f 1 3 2\nf 1 4 3\n\
             f 5 6 7\nf 5 7 8\n\
             f 1 2 6\nf 1 6 5\n\
             f 2 3 7\nf 2 7 6\n\
             f 3 4 8\nf 3 8 7\n\
             f 4 1 5\nf 4 5 8\n"
        );
        load_obj_str(&obj).expect("cube obj")
    }

    #[test]
    fn print_process_runs_steps_in_order_and_is_idempotent() {
        let config =
            FlatConfig::from_ini("layer_height = 0.2\nfirst_layer_height = 0.2\n").unwrap();
        let mut print = Print::new(config);
        print.add_object("cube", cube_mesh(2.0), Some([100.0, 100.0]));

        print.process().unwrap();
        let obj = &print.objects[0];
        assert_eq!(obj.layers.len(), 10);
        assert!(obj.layers.iter().all(|l| !l.lslices.is_empty()));
        assert_eq!(obj.layers[0].lslices_ex[0].overlaps_above.len(), 1);
        assert_eq!(obj.layers[9].lslices_ex[0].overlaps_below.len(), 1);
        assert_eq!(
            obj.completed_steps,
            vec![
                PrintObjectStep::Slice,
                PrintObjectStep::Perimeters,
                PrintObjectStep::PrepareInfill,
                PrintObjectStep::Infill,
                PrintObjectStep::Ironing,
                PrintObjectStep::SupportSpotsSearch,
                PrintObjectStep::SupportMaterial,
                PrintObjectStep::EstimateCurledExtrusions,
                PrintObjectStep::CalculateOverhangingPerimeters,
            ]
        );
        assert_eq!(
            print.completed_steps,
            vec![
                PrintStep::AlertWhenSupportsNeeded,
                PrintStep::WipeTower,
                PrintStep::SkirtBrim,
            ]
        );

        let before = print.objects[0].completed_steps.len();
        print.process().unwrap();
        assert_eq!(print.objects[0].completed_steps.len(), before);

        print.objects[0].invalidate_step(PrintObjectStep::PrepareInfill);
        assert!(print.objects[0].is_step_done(PrintObjectStep::Perimeters));
        assert!(!print.objects[0].is_step_done(PrintObjectStep::PrepareInfill));
        assert!(!print.objects[0].is_step_done(PrintObjectStep::Infill));

        let zero_lh = FlatConfig::from_ini("layer_height = 0\n").unwrap();
        let mut bad_print = Print::new(zero_lh);
        bad_print.add_object("cube", cube_mesh(2.0), None);
        assert!(matches!(bad_print.process(), Err(PrintError::NoLayers)));
    }
}
