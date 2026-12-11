//! Corpus expansion, golden generation, reference verification and checking.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use regex::Regex;
use starstar_slicer_conformance::check::{check, default_work, generate};
use starstar_slicer_conformance::diff::SectionKind;
use starstar_slicer_conformance::golden::{GoldenStore, hex_sha256};
use starstar_slicer_conformance::manifest::{Case, Manifest, Reference};
use starstar_slicer_conformance::matrix::Matrix;
use starstar_slicer_conformance::normalize::{MaskLevel, normalize};
use starstar_slicer_conformance::runner::{Candidate, CommandCandidate, ReferenceSlicer};

#[derive(Parser)]
#[command(name = "starstar-conformance", version, about)]
struct Cli {
    /// Corpus directory (contains datadir, models, matrix.toml, manifest.toml).
    #[arg(long, global = true)]
    corpus: Option<PathBuf>,
    /// Only cases whose id matches this regex.
    #[arg(long, global = true)]
    filter: Option<String>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Expand matrix.toml into manifest.toml and save missing flat configs.
    Expand,
    /// Slice missing (or all, with --force) goldens with the reference.
    Generate {
        #[arg(long)]
        force: bool,
    },
    /// Re-slice core cases and compare their hashes with the manifest.
    VerifyReference {
        #[arg(long)]
        sample: Option<usize>,
    },
    /// Check a candidate against the goldens.
    Check {
        /// `reference` or a path to a candidate binary.
        #[arg(long)]
        candidate: String,
        /// Comma-separated sections: `header,start_gcode,layers,end_gcode,stats,config`.
        #[arg(long)]
        sections: Option<String>,
        /// strict or no-estimates.
        #[arg(long)]
        mask: Option<String>,
        #[arg(long, default_value = "md")]
        format: String,
    },
}

fn main() -> ExitCode {
    match run() {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}

#[allow(clippy::too_many_lines)]
fn run() -> Result<bool, Box<dyn std::error::Error>> {
    let cli = Cli::parse();
    let corpus = cli.corpus.clone().unwrap_or_else(default_corpus);
    let filter = cli.filter.as_deref().map(Regex::new).transpose()?;
    let work = default_work();
    let store = GoldenStore::new(corpus.clone(), work.join("golden"));
    match cli.command {
        Command::Expand => {
            expand(&corpus)?;
            Ok(true)
        }
        Command::Generate { force } => {
            let mut manifest = load_manifest(&corpus)?;
            let slicer = ReferenceSlicer::discover()?;
            let summary = generate(
                &mut manifest.cases,
                &store,
                &slicer,
                &corpus,
                &work.join("generate"),
                force,
            );
            manifest.save(&corpus.join("manifest.toml"))?;
            for id in &summary.generated {
                println!("generated {id}");
            }
            for (id, error) in &summary.failed {
                eprintln!("failed {id}: {error}");
            }
            println!(
                "{} generated, {} failed",
                summary.generated.len(),
                summary.failed.len()
            );
            Ok(summary.failed.is_empty())
        }
        Command::VerifyReference { sample } => {
            let manifest = load_manifest(&corpus)?;
            let slicer = ReferenceSlicer::discover()?;
            let mut selected: Vec<&Case> = manifest
                .cases
                .iter()
                .filter(|case| {
                    filter
                        .as_ref()
                        .is_none_or(|filter| filter.is_match(&case.id))
                })
                .collect();
            if let Some(sample) = sample {
                selected.truncate(sample);
            }
            let mut mismatched = 0;
            for (index, case) in selected.iter().enumerate() {
                let dir = work.join("verify").join(format!("case-{index}"));
                let bytes =
                    starstar_slicer_conformance::invocation::build_invocation(case, &corpus, &dir)
                        .and_then(|invocation| {
                            slicer
                                .run(&invocation)
                                .map_err(|error| std::io::Error::other(error.to_string()))
                        })?;
                let normalized = normalize(&bytes, case.gate.mask)?;
                let expected = case.sha256.as_deref().unwrap_or_default();
                if hex_sha256(&normalized) != expected {
                    mismatched += 1;
                    eprintln!("mismatch {}", case.id);
                }
            }
            println!("{} checked, {mismatched} mismatched", selected.len());
            Ok(mismatched == 0)
        }
        Command::Check {
            candidate,
            sections,
            mask,
            format,
        } => {
            let manifest = load_manifest(&corpus)?;
            let cases: Vec<Case> = manifest
                .cases
                .into_iter()
                .filter(|case| {
                    filter
                        .as_ref()
                        .is_none_or(|filter| filter.is_match(&case.id))
                })
                .collect();
            let gate = gate_override(sections.as_deref(), mask.as_deref())?;
            let candidate: Box<dyn Candidate> = if candidate == "reference" {
                Box::new(ReferenceSlicer::discover()?)
            } else {
                Box::new(CommandCandidate {
                    program: PathBuf::from(candidate),
                })
            };
            let report = check(
                &cases,
                &store,
                candidate.as_ref(),
                &corpus,
                &work.join("check"),
                gate.as_ref(),
            );
            if format == "json" {
                println!("{}", report.to_json());
            } else {
                print!("{}", report.to_markdown());
            }
            Ok(report.all_passed())
        }
    }
}

fn expand(corpus: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let matrix: Matrix = toml::from_str(&std::fs::read_to_string(corpus.join("matrix.toml"))?)?;
    let slicer = ReferenceSlicer::discover()?;
    let mut cases = matrix.expand(&slicer)?;
    let manifest_path = corpus.join("manifest.toml");
    if manifest_path.is_file() {
        let previous = Manifest::load(&manifest_path)?;
        let hashes: BTreeMap<&str, &str> = previous
            .cases
            .iter()
            .filter_map(|case| case.sha256.as_deref().map(|sha| (case.id.as_str(), sha)))
            .collect();
        for case in &mut cases {
            if case.sha256.is_none() {
                case.sha256 = hashes.get(case.id.as_str()).map(|sha| (*sha).to_owned());
            }
        }
    }
    for case in &cases {
        if case.entry == starstar_slicer_conformance::manifest::EntryMode::Flat {
            let path =
                ReferenceSlicer::flat_path(corpus, &case.printer, &case.print, &case.filament);
            if !path.is_file() {
                if let Some(parent) = path.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                slicer.save_flat(&case.printer, &case.print, &case.filament, &path)?;
            }
        }
    }
    let manifest = Manifest {
        reference: Reference {
            prusaslicer: "2.9.7".into(),
            flatpak_runtime: "org.gnome.Platform/x86_64/50".into(),
            bundle_version: "2.5.16".into(),
            bundle_sha256: "9ec670360fbd7610370f903b7bc1bac567ae8224ba343e7e51f5585bb41d30e6"
                .into(),
        },
        cases,
    };
    manifest.save(&manifest_path)?;
    println!("{} cases", manifest.cases.len());
    Ok(())
}

fn load_manifest(corpus: &Path) -> Result<Manifest, Box<dyn std::error::Error>> {
    Ok(Manifest::load(&corpus.join("manifest.toml"))?)
}

fn gate_override(
    sections: Option<&str>,
    mask: Option<&str>,
) -> Result<Option<starstar_slicer_conformance::manifest::Gate>, Box<dyn std::error::Error>> {
    if sections.is_none() && mask.is_none() {
        return Ok(None);
    }
    let sections = match sections {
        Some(value) => value
            .split(',')
            .map(parse_section)
            .collect::<Result<Vec<_>, _>>()?,
        None => vec![
            SectionKind::Header,
            SectionKind::StartGcode,
            SectionKind::Layers,
            SectionKind::EndGcode,
            SectionKind::Stats,
            SectionKind::Config,
        ],
    };
    let mask = match mask {
        Some("no-estimates" | "no_estimates") => MaskLevel::NoEstimates,
        Some("strict") | None => MaskLevel::Strict,
        Some(other) => return Err(format!("unknown mask {other:?}").into()),
    };
    Ok(Some(starstar_slicer_conformance::manifest::Gate {
        sections,
        mask,
    }))
}

fn parse_section(value: &str) -> Result<SectionKind, Box<dyn std::error::Error>> {
    Ok(match value.trim() {
        "header" => SectionKind::Header,
        "start_gcode" | "start-gcode" => SectionKind::StartGcode,
        "layers" => SectionKind::Layers,
        "end_gcode" | "end-gcode" => SectionKind::EndGcode,
        "stats" => SectionKind::Stats,
        "config" => SectionKind::Config,
        other => return Err(format!("unknown section {other:?}").into()),
    })
}

fn default_corpus() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("corpus")
}
