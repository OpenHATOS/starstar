use std::collections::BTreeMap;
use std::path::PathBuf;

use starstar_slicer_config::flat::FlatConfig;
use starstar_slicer_config::placeholder::Context;
use starstar_slicer_config::preset::PresetBundle;
use starstar_slicer_config::value::Value;
use starstar_slicer_core::{ExtrusionEntity, Print};
use starstar_slicer_gcode::{
    CoolingBuffer, GCodeTimeEstimator, GCodeWriter, InstanceLabelInput, LabelObjects,
    LabelObjectsStyle, RuntimeVars, TravelPlanner, format_stats_block, insert_m73_progress,
    order_layer_extrusions, print_machine_envelope, write_header_comments,
};
use starstar_slicer_geom::Point;

use crate::cli::CliArgs;

const SCALING_FACTOR: f64 = 1e-6;

/// Runs the `starstar-slicer` CLI pipeline.
///
/// # Errors
///
/// Returns an error if configuration loading, mesh loading, slicing, or G-code writing fails.
pub fn run(args: &CliArgs) -> Result<PathBuf, String> {
    let config = load_config(args)?;

    if let Some(save_path) = &args.save_ini {
        let ini = config
            .to_ini()
            .map_err(|e| format!("failed to serialize config: {e}"))?;
        std::fs::write(save_path, ini)
            .map_err(|e| format!("failed to write --save {}: {e}", save_path.display()))?;
        if !args.export_gcode {
            return Ok(save_path.clone());
        }
    }

    let model_path = args
        .models
        .first()
        .ok_or_else(|| "no input model provided".to_owned())?;

    let mesh = starstar_slicer_mesh::load_model(model_path)
        .map_err(|e| format!("failed to load {}: {e}", model_path.display()))?;

    let center = if args.center.is_some() {
        args.center
    } else if !args.dont_arrange {
        Some([100.0, 100.0])
    } else {
        None
    };

    let model_name = model_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("model.stl")
        .to_owned();

    let mut print = Print::new(config.clone());
    print.add_object(model_name, mesh, center);
    print
        .process()
        .map_err(|e| format!("slicing failed: {e}"))?;

    let gcode = emit_gcode(&config, &print, model_path);

    let out_path = args.output.clone().unwrap_or_else(|| {
        let mut p = model_path.clone();
        p.set_extension("gcode");
        p
    });
    std::fs::write(&out_path, gcode)
        .map_err(|e| format!("failed to write {}: {e}", out_path.display()))?;

    Ok(out_path)
}

fn load_config(args: &CliArgs) -> Result<FlatConfig, String> {
    let mut base = if let Some(datadir) = &args.datadir {
        let bundle = PresetBundle::load(datadir)
            .map_err(|e| format!("failed to load datadir {}: {e}", datadir.display()))?;
        let printer = args
            .printer_profile
            .as_deref()
            .ok_or_else(|| "--printer-profile required with --datadir".to_owned())?;
        let print = args
            .print_profile
            .as_deref()
            .ok_or_else(|| "--print-profile required with --datadir".to_owned())?;
        let material = args
            .material_profile
            .as_deref()
            .ok_or_else(|| "--material-profile required with --datadir".to_owned())?;
        FlatConfig::new(&bundle, print, material, printer)
            .map_err(|e| format!("failed to resolve presets: {e}"))?
    } else if let Some(first_ini) = args.load_inis.first() {
        let text = std::fs::read_to_string(first_ini)
            .map_err(|e| format!("failed to read {}: {e}", first_ini.display()))?;
        FlatConfig::from_ini(&text)
            .map_err(|e| format!("failed to parse {}: {e}", first_ini.display()))?
    } else {
        return Err("either --datadir + profiles or --load <ini> is required".to_owned());
    };

    let extra_start = usize::from(args.datadir.is_none());
    for ini_path in args.load_inis.iter().skip(extra_start) {
        let text = std::fs::read_to_string(ini_path)
            .map_err(|e| format!("failed to read {}: {e}", ini_path.display()))?;
        let map = parse_ini_overrides(&text);
        base.apply_overrides(&map)
            .map_err(|e| format!("failed to parse {}: {e}", ini_path.display()))?;
    }

    if !args.overrides.is_empty() {
        let map: BTreeMap<String, String> = args.overrides.iter().cloned().collect();
        base.apply_overrides(&map)
            .map_err(|e| format!("failed to parse CLI overrides: {e}"))?;
    }

    Ok(base)
}

fn parse_ini_overrides(text: &str) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') {
            continue;
        }
        if let Some((k, v)) = trimmed.split_once('=') {
            map.insert(k.trim().to_owned(), v.trim().to_owned());
        }
    }
    map
}

fn cfg_str<'a>(config: &'a FlatConfig, key: &str, default: &'a str) -> &'a str {
    match config.get(key) {
        Some(Value::String(s) | Value::Enum(s)) => s.as_str(),
        _ => default,
    }
}

fn cfg_bool(config: &FlatConfig, key: &str, default: bool) -> bool {
    match config.get(key) {
        Some(Value::Bool(b)) => *b,
        _ => default,
    }
}

#[allow(clippy::too_many_lines)]
fn emit_gcode(config: &FlatConfig, print: &Print, model_path: &std::path::Path) -> String {
    let mut out = String::new();
    let mut writer = GCodeWriter::new();
    writer.set_extruders(vec![0]);
    writer.set_extruder(0);
    writer.apply_print_config(config);

    out.push_str(&write_header_comments(print, None));
    out.push_str(&print_machine_envelope(config, &writer));

    let model_name = model_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("model.stl")
        .to_owned();

    let outline = print
        .objects
        .first()
        .and_then(|o| o.layers.first())
        .and_then(|l| l.lslices.first())
        .map_or_else(
            || {
                vec![
                    Point::new(90_000_000, 90_000_000),
                    Point::new(110_000_000, 90_000_000),
                    Point::new(110_000_000, 110_000_000),
                    Point::new(90_000_000, 110_000_000),
                ]
            },
            |ex| ex.contour.points.clone(),
        );

    let label_style =
        LabelObjectsStyle::from_config_str(cfg_str(config, "gcode_label_objects", "disabled"));
    let mut label_objects = LabelObjects::new(
        &[InstanceLabelInput {
            instance_id: 0,
            object_index: 0,
            copy_index: 0,
            has_more_instances: false,
            name: model_name,
            outline,
        }],
        label_style,
        writer.flavor(),
    );

    out.push_str(&label_objects.all_objects_header());

    let mut vars = RuntimeVars::new();
    let total_layers = print.objects.first().map_or(0, |o| o.layers.len());
    #[allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]
    vars.set_total_layer_count(total_layers as i32);

    let mut ctx = Context::default();
    let empty_overrides = BTreeMap::new();
    let start_gcode = cfg_str(config, "start_gcode", "");
    if !start_gcode.is_empty()
        && let Ok(expanded) = vars.expand_section(start_gcode, config, &empty_overrides, &mut ctx)
    {
        out.push_str(&expanded);
        if !expanded.ends_with('\n') {
            out.push('\n');
        }
    }

    out.push_str(&writer.preamble());

    let mut travel = TravelPlanner::from_config(config);
    let mut cooling = CoolingBuffer::new(config, vec![0], writer.toolchange_prefix().to_owned());
    let external_first = cfg_bool(config, "external_perimeters_first", false);

    label_objects.update(Some(0));
    let mut started = false;

    if let Some(obj) = print.objects.first() {
        for (layer_idx, layer) in obj.layers.iter().enumerate() {
            let mut layer_gcode = String::new();
            let z = layer.print_z;

            if !started {
                layer_gcode.push_str(&label_objects.maybe_start_instance(&mut writer));
                started = true;
            }

            let perimeters: Vec<Vec<Point>> = layer
                .regions
                .iter()
                .flat_map(|r| {
                    r.perimeters.entities.iter().filter_map(|e| match e {
                        ExtrusionEntity::Loop(lp) => Some(
                            lp.paths
                                .iter()
                                .flat_map(|p| p.polyline.points.clone())
                                .collect(),
                        ),
                        ExtrusionEntity::Path(p) => Some(p.polyline.points.clone()),
                        ExtrusionEntity::MultiPath(mp) => Some(
                            mp.paths
                                .iter()
                                .flat_map(|p| p.polyline.points.clone())
                                .collect(),
                        ),
                        ExtrusionEntity::Collection(_) => None,
                    })
                })
                .collect();
            let infill: Vec<Vec<Point>> = layer
                .regions
                .iter()
                .flat_map(|r| {
                    r.fills.entities.iter().filter_map(|e| match e {
                        ExtrusionEntity::Path(p) => Some(p.polyline.points.clone()),
                        _ => None,
                    })
                })
                .collect();

            let ordered = order_layer_extrusions(&perimeters, &infill, external_first, None);
            for path in ordered {
                if path.points.len() < 2 {
                    continue;
                }
                let first = [
                    f64::from(path.points[0].x) * SCALING_FACTOR,
                    f64::from(path.points[0].y) * SCALING_FACTOR,
                ];
                layer_gcode.push_str(&travel.travel_to(
                    &mut writer,
                    first,
                    z,
                    layer_idx > 0,
                    layer_idx + 1 == total_layers,
                    "",
                ));
                for pt in path.points.iter().skip(1) {
                    let xy = [
                        f64::from(pt.x) * SCALING_FACTOR,
                        f64::from(pt.y) * SCALING_FACTOR,
                    ];
                    layer_gcode.push_str(&writer.extrude_to_xy(xy, 0.05, ""));
                }
            }

            out.push_str(&cooling.process_layer(&layer_gcode, layer_idx, true));
        }
    }

    out.push_str(&label_objects.maybe_stop_instance());

    let end_gcode = cfg_str(config, "end_gcode", "");
    if !end_gcode.is_empty()
        && let Ok(expanded) = vars.expand_section(end_gcode, config, &empty_overrides, &mut ctx)
    {
        out.push_str(&expanded);
        if !expanded.ends_with('\n') {
            out.push('\n');
        }
    }

    out.push_str(&label_objects.objects_info_comment());

    let estimate = GCodeTimeEstimator::new(config).process_gcode(&out);
    let remaining_times = cfg_bool(config, "remaining_times", true);
    let mut final_gcode = insert_m73_progress(&out, &estimate, remaining_times);
    final_gcode.push_str(&format_stats_block(config, &estimate));
    final_gcode
}
