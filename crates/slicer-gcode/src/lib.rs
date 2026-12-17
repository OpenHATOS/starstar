#![forbid(unsafe_code)]

pub mod arc_fitting;
pub mod avoid_crossing;
pub mod bgcode;
pub mod cooling_buffer;
pub mod extruder;
pub mod extrusion_order;
pub mod formatter;
pub mod header;
pub mod label_objects;
pub mod m73_stats;
pub mod runtime_vars;
pub mod seam_placer;
pub mod seam_rear;
pub mod sequential;
pub mod shortest_path;
pub mod spiral_vase;
pub mod time_estimator;
pub mod travel;
pub mod wipe;
pub mod writer;

pub use arc_fitting::{ArcFittingMode, ArcSegment, fit_arcs};
pub use avoid_crossing::{AvoidCrossingPerimeters, ZHopType, plan_zhop_travel};
pub use bgcode::{
    BGCODE_MAGIC, BGCODE_VERSION, BgcodeBlockType, BgcodeChecksum, BgcodeCompression,
    BgcodeEncoding, write_bgcode,
};
pub use cooling_buffer::{CoolingBuffer, CoolingConfig};
pub use extruder::Extruder;
pub use extrusion_order::{ExtrusionKind, OrderedPath, order_layer_extrusions};
pub use formatter::{GCodeFormatter, GCodeG1Formatter, GCodeG2G3Formatter};
pub use header::{print_machine_envelope, write_header_comments};
pub use label_objects::{InstanceLabelInput, LabelObjects, LabelObjectsStyle};
pub use m73_stats::{FilamentStats, format_stats_block, insert_m73_progress};
pub use runtime_vars::RuntimeVars;
pub use seam_placer::{SeamCandidate, SeamPlacer, SeamPosition};
pub use seam_rear::{find_rear_seam_index, rotate_polygon_to_seam};
pub use sequential::{
    SequentialConfig, SequentialInstance, order_sequential_instances, validate_sequential_clearance,
};
pub use shortest_path::{chain_points, chain_polygons, chain_polylines};
pub use spiral_vase::SpiralVase;
pub use time_estimator::{
    GCodeTimeEstimator, MachineLimits, PrintEstimatedTimeMode, TimeBlock, TimeEstimateResult,
    TimeMachine,
};
pub use travel::{RetractConfig, RetractLiftTop, TravelPlanner};
pub use wipe::Wipe;
pub use writer::{GCodeWriter, get_extrusion_axis};
