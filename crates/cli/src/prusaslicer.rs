//! Running PrusaSlicer and reading its profiles.

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde::{Deserialize, Serialize};

use crate::error::{CliError, CliResult};

/// A printer's PrusaSlicer preset name for a short alias.
#[must_use]
pub fn printer_preset(value: &str) -> &str {
    match value {
        "mk4" => "Original Prusa MK4 Input Shaper 0.4 nozzle",
        "mk4s" => "Original Prusa MK4S HF0.4 nozzle",
        "mini" => "Original Prusa MINI & MINI+ Input Shaper",
        other => other,
    }
}

/// The print profiles PrusaSlicer reports for one printer profile.
#[derive(Debug, Deserialize, Serialize)]
pub struct ProfileQuery {
    pub printer_profile: String,
    pub print_profiles: Vec<PrintProfiles>,
}

/// One print profile and the filament profiles it supports.
#[derive(Debug, Deserialize, Serialize)]
pub struct PrintProfiles {
    pub name: String,
    pub filament_profiles: Vec<String>,
}

/// The default print and filament preset names saved in a probe INI.
#[derive(Debug, Default)]
pub struct ProbeDefaults {
    pub print: Option<String>,
    pub filament: Option<String>,
}

/// Reads the default print and filament profiles from a saved preset bundle.
#[must_use]
pub fn probe_defaults(text: &str) -> ProbeDefaults {
    ProbeDefaults {
        print: ini_value(text, "default_print_profile"),
        filament: ini_value(text, "default_filament_profile"),
    }
}

fn ini_value(text: &str, key: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let (name, value) = line.split_once('=')?;
        (name.trim() == key).then(|| value.trim().trim_matches('"').to_owned())
    })
}

/// Writes `--set` pairs as an INI file for `--load`.
///
/// A literal newline in a value is written as the two characters `\n`, as
/// PrusaSlicer expects. `binary_gcode` defaults to `1` (or `0` with `ascii`)
/// unless a pair sets it.
///
/// # Errors
///
/// Returns [`CliError::Usage`] for a pair without `=`, or with an empty key.
pub fn overrides_text(pairs: &[String], ascii: bool) -> CliResult<String> {
    let mut out = String::new();
    let mut has_binary = false;
    for pair in pairs {
        let Some((key, value)) = pair.split_once('=') else {
            return Err(CliError::Usage(format!(
                "invalid --set {pair:?}: use KEY=VALUE"
            )));
        };
        let key = key.trim();
        if key.is_empty() {
            return Err(CliError::Usage(format!(
                "invalid --set {pair:?}: use KEY=VALUE"
            )));
        }
        if key == "binary_gcode" {
            has_binary = true;
        }
        out.push_str(key);
        out.push_str(" = ");
        out.push_str(&value.replace('\n', "\\n"));
        out.push('\n');
    }
    if !has_binary {
        out.push_str(if ascii {
            "binary_gcode = 0\n"
        } else {
            "binary_gcode = 1\n"
        });
    }
    Ok(out)
}

/// The last `binary_gcode` value among `--set` pairs, if one is present.
#[must_use]
pub fn set_binary(pairs: &[String]) -> Option<bool> {
    let mut binary = None;
    for pair in pairs {
        let Some((key, value)) = pair.split_once('=') else {
            continue;
        };
        if key.trim() == "binary_gcode" {
            binary = Some(value.trim() == "1");
        }
    }
    binary
}

/// Where PrusaSlicer runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Launch {
    Direct(PathBuf),
    Flatpak,
}

impl Launch {
    fn command(&self, filesystems: &[&Path]) -> Command {
        match self {
            Self::Direct(program) => Command::new(program),
            Self::Flatpak => {
                let mut command = Command::new("flatpak");
                command.arg("run");
                for dir in filesystems {
                    command.arg(format!("--filesystem={}", dir.display()));
                }
                command.args(["--command=prusa-slicer", "com.prusa3d.PrusaSlicer"]);
                command
            }
        }
    }

    fn version(&self) -> Option<String> {
        let output = self.command(&[]).arg("--help").output().ok()?;
        if !output.status.success() {
            return None;
        }
        String::from_utf8_lossy(&output.stdout)
            .lines()
            .map(str::trim)
            .find(|line| !line.is_empty())
            .map(str::to_owned)
    }
}

fn find_in_path(name: &str, path_var: &OsStr) -> Option<PathBuf> {
    std::env::split_paths(path_var)
        .map(|dir| dir.join(name))
        .find(|path| path.is_file())
}

/// Picks the PrusaSlicer to run: the flag, the environment, PATH, then Flatpak.
pub(crate) fn select_program(
    flag: Option<&Path>,
    env_value: Option<&Path>,
    path_var: &OsStr,
) -> CliResult<Launch> {
    if let Some(path) = flag {
        return if path.is_file() {
            Ok(Launch::Direct(path.to_path_buf()))
        } else {
            Err(CliError::Usage(format!(
                "PrusaSlicer not found at {}",
                path.display()
            )))
        };
    }
    if let Some(path) = env_value {
        return if path.is_file() {
            Ok(Launch::Direct(path.to_path_buf()))
        } else {
            Err(CliError::Usage(format!(
                "STARSTAR_PRUSASLICER points to {}, which is not a file",
                path.display()
            )))
        };
    }
    if let Some(path) = find_in_path("prusa-slicer", path_var) {
        return Ok(Launch::Direct(path));
    }
    if find_in_path("flatpak", path_var).is_some() {
        return Ok(Launch::Flatpak);
    }
    Err(CliError::Usage(
        "PrusaSlicer not found: install it, pass --prusaslicer, or set STARSTAR_PRUSASLICER".into(),
    ))
}

/// A discovered PrusaSlicer and its version line.
pub struct PrusaSlicer {
    launch: Launch,
    pub version: Option<String>,
}

/// One PrusaSlicer slicing run.
pub struct SliceRequest<'a> {
    pub model: &'a Path,
    pub datadir: &'a Path,
    pub printer: &'a str,
    pub print: &'a str,
    pub filament: &'a str,
    pub overrides: &'a Path,
    pub output: &'a Path,
    pub filesystems: &'a [&'a Path],
}

impl PrusaSlicer {
    /// Finds PrusaSlicer and asks it for its version.
    ///
    /// # Errors
    ///
    /// Returns [`CliError::Usage`] when no executable can be found.
    pub fn discover(flag: Option<&Path>) -> CliResult<Self> {
        let env_value = std::env::var_os("STARSTAR_PRUSASLICER").map(PathBuf::from);
        let path_var = std::env::var_os("PATH").unwrap_or_default();
        let launch = select_program(flag, env_value.as_deref(), &path_var)?;
        let version = launch.version();
        Ok(Self { launch, version })
    }

    fn run(&self, mut command: Command, what: &str) -> CliResult<Output> {
        let output = command.output()?;
        if !output.status.success() {
            return Err(failure(&output, what));
        }
        Ok(output)
    }

    /// Asks PrusaSlicer for the print and filament profiles of a printer profile.
    ///
    /// # Errors
    ///
    /// Returns [`CliError::Other`] when PrusaSlicer fails or prints no usable JSON.
    pub fn query(
        &self,
        printer: &str,
        datadir: Option<&Path>,
        filesystems: &[&Path],
    ) -> CliResult<ProfileQuery> {
        let mut command = self.launch.command(filesystems);
        if let Some(datadir) = datadir {
            command.arg("--datadir").arg(datadir);
        }
        command
            .arg("--query-print-filament-profiles")
            .arg("--printer-profile")
            .arg(printer);
        let output = command.output()?;
        // PrusaSlicer exits 1 after printing the profile list; the JSON is the
        // real result.
        match serde_json::from_slice(&output.stdout) {
            Ok(query) => Ok(query),
            Err(error) => {
                if !output.status.success() {
                    return Err(failure(&output, "listing profiles"));
                }
                Err(CliError::Other(format!(
                    "could not read the PrusaSlicer profile list for {printer}: {error}"
                )))
            }
        }
    }

    /// Saves a preset bundle to `probe` and returns its default profile names.
    ///
    /// # Errors
    ///
    /// Returns [`CliError::Other`] when PrusaSlicer fails or writes no file.
    pub fn probe(
        &self,
        printer: &str,
        print: &str,
        filament: &str,
        datadir: &Path,
        probe: &Path,
        filesystems: &[&Path],
    ) -> CliResult<ProbeDefaults> {
        let mut command = self.launch.command(filesystems);
        command
            .arg("--datadir")
            .arg(datadir)
            .arg("--printer-profile")
            .arg(printer)
            .arg("--print-profile")
            .arg(print)
            .arg("--material-profile")
            .arg(filament)
            .arg("--save")
            .arg(probe);
        self.run(command, "saving profile defaults")?;
        let text = fs::read_to_string(probe).map_err(|_| {
            CliError::Other(format!(
                "PrusaSlicer reported success but {} does not exist",
                probe.display()
            ))
        })?;
        Ok(probe_defaults(&text))
    }

    /// Slices one model to `output`.
    ///
    /// # Errors
    ///
    /// Returns [`CliError::Other`] when PrusaSlicer fails.
    pub fn slice(&self, request: &SliceRequest) -> CliResult<()> {
        let mut command = self.launch.command(request.filesystems);
        command
            .arg("--datadir")
            .arg(request.datadir)
            .arg("--printer-profile")
            .arg(request.printer)
            .arg("--print-profile")
            .arg(request.print)
            .arg("--material-profile")
            .arg(request.filament)
            .arg("--load")
            .arg(request.overrides)
            .arg("--export-gcode")
            .arg("--output")
            .arg(request.output)
            .arg(request.model);
        self.run(command, "slicing").map(|_| ())
    }
}

fn failure(output: &Output, what: &str) -> CliError {
    let status = output.status.code().map_or_else(
        || "terminated by a signal".to_owned(),
        |code| format!("exit code {code}"),
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stderr = stderr.trim();
    if stderr.is_empty() {
        CliError::Other(format!("PrusaSlicer failed while {what} ({status})"))
    } else {
        CliError::Other(format!(
            "PrusaSlicer failed while {what} ({status}): {stderr}"
        ))
    }
}

/// The standard PrusaSlicer profiles directory, preferring the Flatpak one.
#[must_use]
pub fn default_datadir() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").filter(|value| !value.is_empty())?;
    let home = Path::new(&home);
    let flatpak = home.join(".var/app/com.prusa3d.PrusaSlicer/config/PrusaSlicer");
    if flatpak.is_dir() {
        return Some(flatpak);
    }
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|value| !value.is_empty())
        .map_or_else(|| home.join(".config"), PathBuf::from);
    let local = config.join("PrusaSlicer");
    local.is_dir().then_some(local)
}

/// Checks that PrusaSlicer profiles exist at `explicit`, or at the default place.
///
/// # Errors
///
/// Returns [`CliError::Usage`] when no profiles directory exists.
pub fn resolve_datadir(explicit: Option<&Path>) -> CliResult<PathBuf> {
    let source = explicit.map(Path::to_path_buf).or_else(default_datadir);
    match source {
        Some(path) if path.is_dir() => Ok(path),
        _ => Err(CliError::Usage(
            "PrusaSlicer profiles not found: run PrusaSlicer's Configuration Wizard once, or pass --datadir"
                .into(),
        )),
    }
}

const PRESET_DIRECTORIES: [&str; 4] = ["vendor", "print", "filament", "printer"];

/// Copies the profile files PrusaSlicer needs from `source` into `target`.
///
/// Only `.ini` presets and `PrusaSlicer.ini` are copied; caches and other files
/// are skipped.
///
/// # Errors
///
/// Returns the first I/O error while reading or writing.
pub fn copy_datadir(source: &Path, target: &Path) -> std::io::Result<()> {
    fs::create_dir_all(target)?;
    let ini = source.join("PrusaSlicer.ini");
    if ini.is_file() {
        fs::copy(ini, target.join("PrusaSlicer.ini"))?;
    }
    for name in PRESET_DIRECTORIES {
        copy_ini_tree(&source.join(name), &target.join(name))?;
    }
    Ok(())
}

fn copy_ini_tree(source: &Path, target: &Path) -> std::io::Result<()> {
    if !source.is_dir() {
        return Ok(());
    }
    fs::create_dir_all(target)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        let to = target.join(entry.file_name());
        if file_type.is_dir() {
            copy_ini_tree(&entry.path(), &to)?;
        } else if file_type.is_file() && has_ini_extension(&entry.path()) {
            fs::copy(entry.path(), to)?;
        }
    }
    Ok(())
}

fn has_ini_extension(path: &Path) -> bool {
    path.extension()
        .and_then(OsStr::to_str)
        .is_some_and(|extension| extension.eq_ignore_ascii_case("ini"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn executable(path: &Path) {
        let mut permissions = fs::metadata(path).expect("metadata").permissions();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            permissions.set_mode(0o755);
        }
        fs::set_permissions(path, permissions).expect("set permissions");
    }

    #[test]
    fn alias_resolution() {
        assert_eq!(
            printer_preset("mk4"),
            "Original Prusa MK4 Input Shaper 0.4 nozzle"
        );
        assert_eq!(printer_preset("mk4s"), "Original Prusa MK4S HF0.4 nozzle");
        assert_eq!(
            printer_preset("mini"),
            "Original Prusa MINI & MINI+ Input Shaper"
        );
        assert_eq!(printer_preset("My Custom Printer"), "My Custom Printer");
    }

    #[test]
    fn set_pairs_written_as_ini() {
        let text = overrides_text(&["note=one\ntwo".into(), "layer_height=0.3".into()], false)
            .expect("valid pairs");
        assert_eq!(
            text,
            "note = one\\ntwo\nlayer_height = 0.3\nbinary_gcode = 1\n"
        );
        let text = overrides_text(&["binary_gcode=1".into()], true).expect("valid pairs");
        assert_eq!(text, "binary_gcode = 1\n");
        assert_eq!(set_binary(&["binary_gcode=0".into()]), Some(false));
        assert_eq!(set_binary(&["binary_gcode=false".into()]), Some(false));
        assert_eq!(set_binary(&["binary_gcode=1".into()]), Some(true));
        assert_eq!(set_binary(&["fill_density=10%".into()]), None);
    }

    #[test]
    fn bad_set_is_usage_error() {
        let err = overrides_text(&["novalue".into()], true).expect_err("missing '='");
        assert!(matches!(err, CliError::Usage(_)));
        assert_eq!(err.exit_code(), 2);
        let err = overrides_text(&["=value".into()], true).expect_err("empty key");
        assert_eq!(err.exit_code(), 2);
    }

    #[test]
    fn copy_datadir_copies_presets() {
        let dir = tempfile::tempdir().expect("temp dir");
        let source = dir.path().join("source");
        fs::create_dir_all(source.join("vendor")).expect("vendor");
        fs::create_dir_all(source.join("print")).expect("print");
        fs::create_dir_all(source.join("cache")).expect("cache");
        fs::write(source.join("PrusaSlicer.ini"), "setting = 1\n").expect("ini");
        fs::write(source.join("vendor/x.ini"), "vendor = 1\n").expect("vendor preset");
        fs::write(source.join("vendor/notes.txt"), "skip\n").expect("other file");
        fs::write(source.join("print/p.ini"), "print = 1\n").expect("print preset");
        fs::write(source.join("cache/big"), "skip\n").expect("cache");
        let target = dir.path().join("target");
        copy_datadir(&source, &target).expect("copy");
        assert!(target.join("PrusaSlicer.ini").is_file());
        assert!(target.join("vendor/x.ini").is_file());
        assert!(target.join("print/p.ini").is_file());
        assert!(!target.join("vendor/notes.txt").exists());
        assert!(!target.join("cache/big").exists());
        assert!(!target.join("cache").exists());
    }

    #[test]
    fn discover_prefers_flag_then_env() {
        let dir = tempfile::tempdir().expect("temp dir");
        let flag = dir.path().join("flag-slicer");
        let env_value = dir.path().join("env-slicer");
        let path_dir = dir.path().join("path");
        fs::create_dir_all(&path_dir).expect("path dir");
        for program in [&flag, &env_value] {
            fs::write(program, "").expect("fake slicer");
            executable(program);
        }
        let on_path = path_dir.join("prusa-slicer");
        fs::write(&on_path, "").expect("fake slicer");
        executable(&on_path);

        let path_var = std::env::join_paths([&path_dir]).expect("PATH");
        assert_eq!(
            select_program(Some(&flag), Some(&env_value), &path_var).expect("flag wins"),
            Launch::Direct(flag.clone())
        );
        assert_eq!(
            select_program(None, Some(&env_value), &path_var).expect("env wins"),
            Launch::Direct(env_value.clone())
        );
        assert_eq!(
            select_program(None, None, &path_var).expect("PATH wins"),
            Launch::Direct(on_path)
        );

        fs::remove_file(path_dir.join("prusa-slicer")).expect("remove");
        assert_eq!(
            select_program(None, None, &path_var)
                .expect_err("no flatpak yet")
                .exit_code(),
            2
        );
        let flatpak = path_dir.join("flatpak");
        fs::write(&flatpak, "").expect("fake flatpak");
        executable(&flatpak);
        assert_eq!(
            select_program(None, None, &path_var).expect("flatpak fallback"),
            Launch::Flatpak
        );
    }
}
