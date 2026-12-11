//! Turn one case into the files and arguments `PrusaSlicer` is invoked with.

use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::manifest::{Case, EntryMode};

/// One ready-to-run `PrusaSlicer` invocation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Invocation {
    pub args: Vec<OsString>,
    pub output: PathBuf,
    pub work_dir: PathBuf,
}

/// Builds the working directory and arguments for `case`.
///
/// The hermetic datadir, models and (for flat cases) the flat INI are copied
/// into `work_dir`, so the Flatpak only needs access to that directory.
///
/// # Errors
///
/// Returns an I/O error when a corpus file is missing or cannot be copied.
pub fn build_invocation(case: &Case, corpus: &Path, work_dir: &Path) -> io::Result<Invocation> {
    std::fs::create_dir_all(work_dir)?;
    let mut args: Vec<OsString> = Vec::new();
    match case.entry {
        EntryMode::Presets => {
            let datadir = work_dir.join("datadir");
            copy_dir(&corpus.join("datadir"), &datadir)?;
            args.push("--datadir".into());
            args.push(datadir.into_os_string());
            args.push("--printer-profile".into());
            args.push(case.printer.clone().into());
            args.push("--print-profile".into());
            args.push(case.print.clone().into());
            args.push("--material-profile".into());
            args.push(case.filament.clone().into());
        }
        EntryMode::Flat => {
            let key = flat_key(&case.printer, &case.print, &case.filament);
            let source = corpus.join("flat").join(format!("{key}.ini"));
            let flat = work_dir.join("flat.ini");
            std::fs::copy(&source, &flat)?;
            args.push("--load".into());
            args.push(flat.into_os_string());
        }
    }
    if !case.overrides.is_empty() {
        let overrides = work_dir.join("overrides.ini");
        std::fs::write(&overrides, overrides_ini(&case.overrides))?;
        args.push("--load".into());
        args.push(overrides.into_os_string());
    }
    args.extend(case.args.iter().map(OsString::from));
    args.push("--binary-gcode=0".into());
    args.push("--export-gcode".into());
    let output = work_dir.join("out.gcode");
    args.push("-o".into());
    args.push(output.clone().into_os_string());
    for model in &case.models {
        let source = corpus.join(model);
        let name = source
            .file_name()
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "model has no file name"))?;
        let destination = work_dir.join(name);
        std::fs::copy(&source, &destination)?;
        args.push(destination.into_os_string());
    }
    Ok(Invocation {
        args,
        output,
        work_dir: work_dir.to_owned(),
    })
}

/// The stable key of one flat preset file.
#[must_use]
pub fn flat_key(printer: &str, print: &str, filament: &str) -> String {
    let mut hash = Sha256::new();
    for part in [printer, print, filament] {
        hash.update(part.as_bytes());
        hash.update(*b"\n");
    }
    let digest = format!("{:x}", hash.finalize());
    digest[..16].to_owned()
}

fn overrides_ini(overrides: &std::collections::BTreeMap<String, String>) -> String {
    let mut out = String::new();
    for (key, value) in overrides {
        out.push_str(key);
        out.push_str(" = ");
        out.push_str(&value.replace('\n', "\\n"));
        out.push('\n');
    }
    out
}

fn copy_dir(source: &Path, destination: &Path) -> io::Result<()> {
    std::fs::create_dir_all(destination)?;
    for entry in std::fs::read_dir(source)? {
        let entry = entry?;
        let target = destination.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::diff::SectionKind;
    use crate::manifest::{Gate, Tier};
    use crate::normalize::MaskLevel;

    fn case(entry: EntryMode, overrides: BTreeMap<String, String>) -> Case {
        Case {
            id: "smoke/cube/mk4/print/filament/presets-00000000".into(),
            suite: "smoke".into(),
            models: vec!["models/cube-12mm.stl".into()],
            entry,
            printer: "MK4IS".into(),
            print: "0.20mm SPEED @MK4IS 0.4".into(),
            filament: "Prusament PLA @PGIS".into(),
            overrides,
            args: vec!["--dont-arrange".into()],
            tier: Tier::Core,
            gate: Gate {
                sections: vec![SectionKind::Header],
                mask: MaskLevel::Strict,
            },
            sha256: None,
        }
    }

    fn corpus(dir: &Path, entry: EntryMode, case: &Case) {
        let datadir = dir.join("datadir");
        std::fs::create_dir_all(datadir.join("vendor")).unwrap();
        std::fs::write(datadir.join("PrusaSlicer.ini"), "no_defaults = 1\n").unwrap();
        std::fs::write(datadir.join("vendor/PrusaResearch.ini"), "").unwrap();
        std::fs::create_dir_all(dir.join("models")).unwrap();
        std::fs::write(dir.join("models/cube-12mm.stl"), b"solid\n").unwrap();
        if entry == EntryMode::Flat {
            std::fs::create_dir_all(dir.join("flat")).unwrap();
            std::fs::write(
                dir.join("flat").join(format!(
                    "{}.ini",
                    flat_key(&case.printer, &case.print, &case.filament)
                )),
                "binary_gcode = 0\n",
            )
            .unwrap();
        }
    }

    #[test]
    fn presets_invocation_arg_order() {
        let corpus_dir = tempfile::tempdir().unwrap();
        let work = tempfile::tempdir().unwrap();
        let case = case(EntryMode::Presets, BTreeMap::new());
        corpus(corpus_dir.path(), EntryMode::Presets, &case);
        let inv = build_invocation(&case, corpus_dir.path(), work.path()).unwrap();
        let text: Vec<String> = inv
            .args
            .iter()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            text,
            vec![
                "--datadir",
                work.path().join("datadir").to_str().unwrap(),
                "--printer-profile",
                "MK4IS",
                "--print-profile",
                "0.20mm SPEED @MK4IS 0.4",
                "--material-profile",
                "Prusament PLA @PGIS",
                "--dont-arrange",
                "--binary-gcode=0",
                "--export-gcode",
                "-o",
                work.path().join("out.gcode").to_str().unwrap(),
                work.path().join("cube-12mm.stl").to_str().unwrap(),
            ]
        );
        assert!(
            work.path()
                .join("datadir/vendor/PrusaResearch.ini")
                .is_file()
        );
        assert_eq!(inv.output, work.path().join("out.gcode"));
    }

    #[test]
    fn flat_invocation_uses_flat_file() {
        let corpus_dir = tempfile::tempdir().unwrap();
        let work = tempfile::tempdir().unwrap();
        let case = case(EntryMode::Flat, BTreeMap::new());
        corpus(corpus_dir.path(), EntryMode::Flat, &case);
        let inv = build_invocation(&case, corpus_dir.path(), work.path()).unwrap();
        assert_eq!(inv.args.first(), Some(&OsString::from("--load")));
        assert!(work.path().join("flat.ini").is_file());
        assert!(!work.path().join("datadir").exists());
    }

    #[test]
    fn overrides_ini_escapes_newlines() {
        let corpus_dir = tempfile::tempdir().unwrap();
        let work = tempfile::tempdir().unwrap();
        let mut overrides = BTreeMap::new();
        overrides.insert("start_gcode".into(), "a\nb".into());
        let case = case(EntryMode::Presets, overrides);
        corpus(corpus_dir.path(), EntryMode::Presets, &case);
        build_invocation(&case, corpus_dir.path(), work.path()).unwrap();
        let text = std::fs::read_to_string(work.path().join("overrides.ini")).unwrap();
        assert_eq!(text, "start_gcode = a\\nb\n");
    }
}
