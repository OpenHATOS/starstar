//! `slice …` commands.

use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;
use starstar_printfile::{ascii, bgcode, load_path, make_thumbnails, parse_color, parse_specs};

use super::Ctx;
use super::part::{self, UploadOpts};
use crate::args::{SliceArgs, SliceCommand};
use crate::error::{CliError, CliResult};
use crate::prusaslicer::{self, PrusaSlicer};

const DEFAULT_THUMBNAIL_COLOR: [u8; 3] = [255, 128, 0];

/// Everything one `slice` run needs.
pub struct SliceOptions {
    pub model: PathBuf,
    pub printer: String,
    pub print: Option<String>,
    pub filament: Option<String>,
    pub set: Vec<String>,
    pub output: Option<PathBuf>,
    pub ascii: bool,
    pub no_thumbnails: bool,
    pub prusaslicer: Option<PathBuf>,
    pub datadir: Option<PathBuf>,
    pub force: bool,
}

/// What `slice` reports.
#[derive(Debug, Serialize)]
pub struct SliceSummary {
    pub model: PathBuf,
    pub output: PathBuf,
    pub printer: String,
    pub print: String,
    pub filament: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prusaslicer: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub estimated_time: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filament_grams: Option<f64>,
    pub thumbnails: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uploaded: Option<UploadedSummary>,
}

/// Where `slice --upload` sends the file and how the server files it.
struct UploadTarget {
    part: String,
    setup: String,
    setup_rev: Option<i32>,
    profile: Option<String>,
    replace: bool,
}

/// The part file created by `slice --upload`.
#[derive(Debug, Serialize)]
pub struct UploadedSummary {
    pub part: String,
    pub setup: String,
    pub id: i64,
    pub name: String,
    pub created: bool,
}

pub fn run(ctx: &Ctx, args: SliceArgs) -> CliResult<()> {
    let Some(command) = args.command else {
        let target = upload_target(&args)?;
        let options = SliceOptions {
            model: args
                .model
                .ok_or_else(|| CliError::Usage("missing MODEL".into()))?,
            printer: args
                .printer
                .ok_or_else(|| CliError::Usage("missing --printer".into()))?,
            print: args.print,
            filament: args.filament,
            set: args.set,
            output: args.output,
            ascii: args.ascii,
            no_thumbnails: args.no_thumbnails,
            prusaslicer: args.prusaslicer,
            datadir: args.datadir,
            force: args.force,
        };
        let mut summary = slice(&options)?;
        if let Some(target) = target {
            summary.uploaded = Some(upload_summary(ctx, &summary.output, target)?);
        }
        ctx.out.emit_value(&summary, || summary_line(&summary));
        return Ok(());
    };
    match command {
        SliceCommand::Profiles { printer } => {
            if args.upload.is_some()
                || args.setup.is_some()
                || args.setup_rev.is_some()
                || args.profile.is_some()
                || args.replace
            {
                return Err(CliError::Usage(
                    "--upload and its flags cannot be used with `slice profiles`".into(),
                ));
            }
            profiles(
                ctx,
                &printer,
                args.prusaslicer.as_deref(),
                args.datadir.as_deref(),
            )
        }
    }
}

/// Validates the `--upload` flags and turns them into an upload target.
fn upload_target(args: &SliceArgs) -> CliResult<Option<UploadTarget>> {
    let Some(part) = &args.upload else {
        if args.setup.is_some()
            || args.setup_rev.is_some()
            || args.profile.is_some()
            || args.replace
        {
            return Err(CliError::Usage(
                "--setup, --setup-rev, --profile and --replace need --upload".into(),
            ));
        }
        return Ok(None);
    };
    let setup = args
        .setup
        .clone()
        .ok_or_else(|| CliError::Usage("--upload needs --setup".into()))?;
    Ok(Some(UploadTarget {
        part: part.clone(),
        setup,
        setup_rev: args.setup_rev,
        profile: args.profile.clone(),
        replace: args.replace,
    }))
}

fn upload_summary(ctx: &Ctx, path: &Path, target: UploadTarget) -> CliResult<UploadedSummary> {
    let (file, created) = part::upload(
        ctx,
        &target.part,
        path,
        UploadOpts {
            role: Some("slice".into()),
            setup: Some(target.setup.clone()),
            setup_rev: target.setup_rev,
            model_rev: None,
            profile: target.profile,
            replace: target.replace,
            name: None,
        },
    )?;
    Ok(UploadedSummary {
        part: target.part,
        setup: target.setup,
        id: file.id,
        name: file.name,
        created,
    })
}

fn summary_line(summary: &SliceSummary) -> String {
    let version = summary.prusaslicer.as_deref().unwrap_or("-");
    let time = summary.estimated_time.as_deref().unwrap_or("-");
    let grams = summary
        .filament_grams
        .map_or_else(|| "-".to_owned(), |grams| format!("{grams:.2} g"));
    let mut line = format!(
        "{}: {} | {} | {} | {} | {} | {} | {} thumbnails",
        summary.output.display(),
        summary.printer,
        summary.print,
        summary.filament,
        version,
        time,
        grams,
        summary.thumbnails
    );
    if let Some(uploaded) = &summary.uploaded {
        line.push_str(&format!(
            "\n{} {} (ID {}) to part {} setup {}",
            if uploaded.created {
                "uploaded"
            } else {
                "existing"
            },
            uploaded.name,
            uploaded.id,
            uploaded.part,
            uploaded.setup
        ));
    }
    line
}

fn profiles(
    ctx: &Ctx,
    printer: &str,
    prusaslicer: Option<&Path>,
    datadir: Option<&Path>,
) -> CliResult<()> {
    let slicer = PrusaSlicer::discover(prusaslicer)?;
    let filesystems: Vec<&Path> = datadir.into_iter().collect();
    let query = slicer.query(prusaslicer::printer_preset(printer), datadir, &filesystems)?;
    ctx.out.emit_value(&query, || {
        let mut lines = vec![format!("printer: {}", query.printer_profile)];
        for print in &query.print_profiles {
            lines.push(print.name.clone());
            for filament in &print.filament_profiles {
                lines.push(format!("  {filament}"));
            }
        }
        lines.join("\n")
    });
    Ok(())
}

/// Slices one model and writes the final print file.
///
/// # Errors
///
/// Returns [`CliError::Usage`] for bad input or a missing output overwrite
/// permission, and [`CliError::Other`] for PrusaSlicer, profile, model or
/// thumbnail failures.
pub fn slice(options: &SliceOptions) -> CliResult<SliceSummary> {
    if !options.model.is_file() {
        return Err(CliError::Usage(format!(
            "{} is not a file",
            options.model.display()
        )));
    }
    let model = fs::canonicalize(&options.model)?;
    let binary = prusaslicer::set_binary(&options.set).unwrap_or(!options.ascii);
    let extension = if binary { "bgcode" } else { "gcode" };
    let output = options
        .output
        .clone()
        .unwrap_or_else(|| default_output(&model, extension));
    if output.exists() && !options.force {
        return Err(CliError::Usage(format!(
            "{} exists; use --force to replace it",
            output.display()
        )));
    }
    let overrides_text = prusaslicer::overrides_text(&options.set, !binary)?;

    let slicer = PrusaSlicer::discover(options.prusaslicer.as_deref())?;
    let source = prusaslicer::resolve_datadir(options.datadir.as_deref())?;
    let work = work_dir()?;
    let datadir = work.path().join("datadir");
    prusaslicer::copy_datadir(&source, &datadir)?;
    let filesystems = [work.path(), model.parent().unwrap_or(work.path())];

    let printer = prusaslicer::printer_preset(&options.printer).to_owned();
    let (print, filament) = resolve_presets(
        &slicer,
        &printer,
        &datadir,
        &filesystems,
        options.print.clone(),
        options.filament.clone(),
        work.path(),
    )?;

    let overrides = work.path().join("overrides.ini");
    fs::write(&overrides, overrides_text)?;
    let sliced = work.path().join(format!("slice.{extension}"));
    slicer.slice(&prusaslicer::SliceRequest {
        model: &model,
        datadir: &datadir,
        printer: &printer,
        print: &print,
        filament: &filament,
        overrides: &overrides,
        output: &sliced,
        filesystems: &filesystems,
    })?;
    if !sliced.is_file() {
        return Err(CliError::Other(format!(
            "PrusaSlicer reported success but {} does not exist",
            sliced.display()
        )));
    }

    let bytes = fs::read(&sliced)?;
    let config = |key: &str| {
        if binary {
            bgcode::config_value(&bytes, key)
        } else {
            ascii::config_value(&bytes, key)
        }
    };
    let estimated_time = config("estimated printing time (normal mode)");
    let filament_grams = config("filament used [g]").as_deref().and_then(total_grams);

    let skip_thumbnails = options.no_thumbnails || is_3mf(&model);
    let mut thumbnails = 0;
    let final_bytes = if skip_thumbnails {
        bytes
    } else {
        let specs = config("thumbnails")
            .map(|value| parse_specs(&value))
            .transpose()
            .map_err(|e| CliError::Other(e.to_string()))?
            .unwrap_or_default();
        if specs.is_empty() {
            bytes
        } else {
            let color = config("filament_colour")
                .as_deref()
                .and_then(parse_color)
                .unwrap_or(DEFAULT_THUMBNAIL_COLOR);
            let mesh = load_path(&model)
                .map_err(|e| CliError::Other(format!("could not load {}: {e}", model.display())))?;
            let thumbs = make_thumbnails(&mesh, &specs, color)
                .map_err(|e| CliError::Other(e.to_string()))?;
            thumbnails = thumbs.len();
            if binary {
                bgcode::insert_thumbnails(&bytes, &thumbs)
                    .map_err(|e| CliError::Other(e.to_string()))?
            } else {
                ascii::insert_thumbnails(&bytes, &thumbs)
                    .map_err(|e| CliError::Other(e.to_string()))?
            }
        }
    };
    fs::write(&output, final_bytes)?;

    Ok(SliceSummary {
        model,
        output,
        printer,
        print,
        filament,
        prusaslicer: slicer.version.clone(),
        estimated_time,
        filament_grams,
        thumbnails,
        uploaded: None,
    })
}

fn resolve_presets(
    slicer: &PrusaSlicer,
    printer: &str,
    datadir: &Path,
    filesystems: &[&Path],
    print: Option<String>,
    filament: Option<String>,
    work: &Path,
) -> CliResult<(String, String)> {
    if let (Some(print), Some(filament)) = (&print, &filament) {
        return Ok((print.clone(), filament.clone()));
    }
    let query = slicer.query(printer, Some(datadir), filesystems)?;
    let first = query.print_profiles.first().ok_or_else(|| {
        CliError::Other(format!(
            "PrusaSlicer listed no print profiles for {printer}"
        ))
    })?;
    let print_given = print.is_some();
    let filament_given = filament.is_some();
    let mut print = print.unwrap_or_else(|| first.name.clone());
    let chosen = query
        .print_profiles
        .iter()
        .find(|profile| profile.name == print)
        .unwrap_or(first);
    let mut filament = filament.unwrap_or_else(|| {
        chosen
            .filament_profiles
            .first()
            .cloned()
            .unwrap_or_default()
    });
    if filament.is_empty() {
        return Err(CliError::Other(format!(
            "PrusaSlicer listed no filament profiles for {} on {printer}",
            chosen.name
        )));
    }
    let probe = work.join("probe.ini");
    let defaults = slicer.probe(printer, &print, &filament, datadir, &probe, filesystems)?;
    if !print_given && let Some(value) = defaults.print {
        print = value;
    }
    if !filament_given && let Some(value) = defaults.filament {
        filament = value;
    }
    Ok((print, filament))
}

fn total_grams(value: &str) -> Option<f64> {
    let mut total = 0.0;
    let mut found = false;
    for part in value.split([';', ',']) {
        if let Ok(grams) = part.trim().parse::<f64>() {
            total += grams;
            found = true;
        }
    }
    found.then_some(total)
}

fn default_output(model: &Path, extension: &str) -> PathBuf {
    let parent = model.parent().unwrap_or_else(|| Path::new("."));
    let mut name = model
        .file_stem()
        .unwrap_or_else(|| std::ffi::OsStr::new("model"))
        .to_os_string();
    name.push(".");
    name.push(extension);
    parent.join(name)
}

fn is_3mf(model: &Path) -> bool {
    model
        .extension()
        .and_then(std::ffi::OsStr::to_str)
        .is_some_and(|extension| extension.eq_ignore_ascii_case("3mf"))
}

fn work_dir() -> CliResult<tempfile::TempDir> {
    let base = cache_base()?;
    let root = base.join("starstar").join("slice");
    fs::create_dir_all(&root)?;
    tempfile::Builder::new()
        .prefix("slice-")
        .tempdir_in(&root)
        .map_err(CliError::from)
}

fn cache_base() -> CliResult<PathBuf> {
    if let Some(dir) = std::env::var_os("XDG_CACHE_HOME").filter(|value| !value.is_empty()) {
        return Ok(PathBuf::from(dir));
    }
    let home = std::env::var_os("HOME")
        .filter(|value| !value.is_empty())
        .ok_or_else(|| CliError::Usage("neither XDG_CACHE_HOME nor HOME is set".into()))?;
    Ok(PathBuf::from(home).join(".cache"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake_slicer(dir: &Path) -> PathBuf {
        let path = dir.join("prusa-slicer");
        fs::write(&path, "#!/bin/sh\nexit 0\n").expect("fake slicer");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mut permissions = fs::metadata(&path).expect("metadata").permissions();
            permissions.set_mode(0o755);
            fs::set_permissions(&path, permissions).expect("set permissions");
        }
        path
    }

    #[test]
    fn missing_output_is_error() {
        let dir = tempfile::tempdir().expect("temp dir");
        let model = dir.path().join("cube.stl");
        fs::write(&model, b"").expect("model");
        let datadir = dir.path().join("datadir");
        fs::create_dir(&datadir).expect("datadir");
        let output = dir.path().join("cube.bgcode");
        let options = SliceOptions {
            model,
            printer: "mk4".into(),
            print: Some("0.20mm SPEED @MK4IS 0.4".into()),
            filament: Some("Prusament PLA @PGIS".into()),
            set: Vec::new(),
            output: Some(output.clone()),
            ascii: false,
            no_thumbnails: true,
            prusaslicer: Some(fake_slicer(dir.path())),
            datadir: Some(datadir),
            force: false,
        };
        let err = slice(&options).expect_err("no output file");
        let message = err.to_string();
        assert!(
            message.contains("PrusaSlicer reported success but"),
            "{message}"
        );
        assert!(message.contains("slice.bgcode"), "{message}");
        assert_eq!(err.exit_code(), 1);
        assert!(!output.exists());
    }

    fn cube_slice(printer: &str, ascii: bool) -> (tempfile::TempDir, PathBuf, SliceSummary) {
        let dir = tempfile::tempdir().expect("temp dir");
        let output = dir
            .path()
            .join(if ascii { "cube.gcode" } else { "cube.bgcode" });
        let options = SliceOptions {
            model: PathBuf::from(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../prints/cube-12mm/cube-12mm.stl"
            )),
            printer: printer.into(),
            print: None,
            filament: None,
            set: Vec::new(),
            output: Some(output.clone()),
            ascii,
            no_thumbnails: false,
            prusaslicer: None,
            datadir: None,
            force: false,
        };
        let summary = slice(&options).expect("slices the cube");
        (dir, output, summary)
    }

    fn thumbnail_blocks(data: &[u8]) -> usize {
        let checksums = u16::from_le_bytes([data[8], data[9]]) == 1;
        let mut pos = 10;
        let mut count = 0;
        while pos + 8 <= data.len() {
            let kind = u16::from_le_bytes([data[pos], data[pos + 1]]);
            let compression = u16::from_le_bytes([data[pos + 2], data[pos + 3]]);
            let uncompressed = u32::from_le_bytes(data[pos + 4..pos + 8].try_into().unwrap());
            pos += 8;
            let size = if compression == 0 {
                uncompressed as usize
            } else {
                let size = u32::from_le_bytes(data[pos..pos + 4].try_into().unwrap()) as usize;
                pos += 4;
                size
            };
            pos += if kind == 5 { 6 } else { 2 } + size;
            if checksums {
                pos += 4;
            }
            if kind == 5 {
                count += 1;
            }
        }
        count
    }

    #[test]
    #[ignore = "needs PrusaSlicer"]
    fn slices_cube_for_mk4_with_thumbnails() {
        let (dir, output, summary) = cube_slice("mk4", false);
        assert!(output.is_file());
        assert_eq!(summary.thumbnails, 4);
        let data = fs::read(&output).expect("read output");
        assert_eq!(thumbnail_blocks(&data), 4);
        assert_eq!(
            bgcode::config_value(&data, "printer_model").as_deref(),
            Some("MK4IS")
        );
        drop(dir);
    }

    #[test]
    #[ignore = "needs PrusaSlicer"]
    fn slices_ascii_for_mini() {
        let (dir, output, summary) = cube_slice("mini", true);
        assert_eq!(summary.thumbnails, 4);
        let text = fs::read_to_string(&output).expect("read gcode");
        assert!(
            text.contains("; thumbnail_QOI begin") || text.contains("; thumbnail begin"),
            "no thumbnail block in the MINI G-code"
        );
        drop(dir);
    }

    #[test]
    #[ignore = "needs PrusaSlicer"]
    fn profiles_lists_speed_profile() {
        let slicer = PrusaSlicer::discover(None).expect("PrusaSlicer");
        let query = slicer
            .query(crate::prusaslicer::printer_preset("mk4"), None, &[])
            .expect("profile list");
        assert!(
            query
                .print_profiles
                .iter()
                .any(|print| print.name == "0.20mm SPEED @MK4IS 0.4")
        );
    }
}

/// Selects the slicer engine identifier (`"starstar-slicer"` or `"prusaslicer-fallback"`).
#[must_use]
pub fn resolve_slice_engine(support_material: bool, support_material_style: &str) -> &'static str {
    starstar_slicer::select_slicer_engine(support_material, support_material_style).as_str()
}

#[cfg(test)]
mod engine_tests {
    use super::resolve_slice_engine;

    #[test]
    fn resolves_native_by_default_and_fallback_for_organic() {
        assert_eq!(resolve_slice_engine(false, "snug"), "starstar-slicer");
        assert_eq!(
            resolve_slice_engine(true, "organic"),
            "prusaslicer-fallback"
        );
    }
}
