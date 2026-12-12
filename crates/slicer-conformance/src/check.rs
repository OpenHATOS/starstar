//! Generate goldens and check a candidate against them.

use std::path::{Path, PathBuf};

use serde_json::json;
use std::fmt::Write as _;

use crate::diff::{Divergence, Scope, first_divergence};
use crate::golden::GoldenStore;
use crate::invocation::build_invocation;
use crate::manifest::{Case, Gate};
use crate::normalize::normalize;
use crate::runner::{Candidate, RunError};

/// Cases generated and cases that failed, in declaration order.
#[derive(Debug, Default)]
pub struct GenerateSummary {
    pub generated: Vec<String>,
    pub failed: Vec<(String, RunError)>,
}

/// The outcome of checking one case.
#[derive(Debug)]
pub enum CaseResult {
    Pass,
    Diverged(Divergence),
    CandidateError(RunError),
    NoGolden,
}

/// One run over a set of cases.
#[derive(Debug, Default)]
pub struct Report {
    pub results: Vec<(String, String, CaseResult)>,
}

impl Report {
    #[must_use]
    pub fn passed(&self) -> usize {
        self.results
            .iter()
            .filter(|(_, _, result)| matches!(result, CaseResult::Pass))
            .count()
    }

    /// True when every case passed.
    #[must_use]
    pub fn all_passed(&self) -> bool {
        self.passed() == self.results.len()
    }

    /// A per-suite table followed by the first twenty failures.
    #[must_use]
    pub fn to_markdown(&self) -> String {
        let mut suites: Vec<(&str, usize, usize)> = Vec::new();
        for (_, suite, result) in &self.results {
            let index = if let Some(index) = suites.iter().position(|(name, _, _)| name == suite) {
                index
            } else {
                suites.push((suite, 0, 0));
                suites.len() - 1
            };
            let entry = &mut suites[index];
            entry.2 += 1;
            if matches!(result, CaseResult::Pass) {
                entry.1 += 1;
            }
        }
        let mut out = String::from("| Suite | Passed | Total |\n|---|---:|---:|\n");
        for (suite, passed, total) in suites {
            let _ = writeln!(out, "| {suite} | {passed} | {total} |");
        }
        let mut shown = 0;
        for (id, _, result) in &self.results {
            if matches!(result, CaseResult::Pass) || shown == 20 {
                continue;
            }
            shown += 1;
            let _ = writeln!(out, "\n### {id}");
            match result {
                CaseResult::Pass => {}
                CaseResult::Diverged(divergence) => {
                    let _ = writeln!(out, "{divergence}");
                }
                CaseResult::CandidateError(error) => {
                    let _ = writeln!(out, "candidate: {error}");
                }
                CaseResult::NoGolden => out.push_str("no golden\n"),
            }
        }
        out
    }

    /// Machine-readable results.
    #[must_use]
    pub fn to_json(&self) -> String {
        let results: Vec<_> = self
            .results
            .iter()
            .map(|(id, suite, result)| match result {
                CaseResult::Pass => json!({"id": id, "suite": suite, "result": "pass"}),
                CaseResult::Diverged(divergence) => json!({
                    "id": id,
                    "suite": suite,
                    "result": "diverged",
                    "detail": divergence.to_string(),
                }),
                CaseResult::CandidateError(error) => json!({
                    "id": id,
                    "suite": suite,
                    "result": "candidate_error",
                    "detail": error.to_string(),
                }),
                CaseResult::NoGolden => json!({"id": id, "suite": suite, "result": "no_golden"}),
            })
            .collect();
        json!({
            "passed": self.passed(),
            "total": self.results.len(),
            "results": results,
        })
        .to_string()
    }
}

/// Generates missing (or all, with `force`) goldens, continuing after errors.
pub fn generate(
    cases: &mut [Case],
    store: &GoldenStore,
    reference: &dyn Candidate,
    corpus: &Path,
    work: &Path,
    force: bool,
) -> GenerateSummary {
    let mut summary = GenerateSummary::default();
    std::fs::create_dir_all(work).ok();
    for (index, case) in cases.iter_mut().enumerate() {
        if !force && case.sha256.is_some() {
            continue;
        }
        let dir = work.join(format!("generate-{index}"));
        let result = build_invocation(case, corpus, &dir)
            .map_err(RunError::Spawn)
            .and_then(|invocation| reference.run(&invocation))
            .and_then(|bytes| {
                normalize(&bytes, case.gate.mask).map_err(|error| RunError::Failed {
                    code: None,
                    stderr: error.to_string(),
                })
            });
        match result {
            Ok(normalized) => match store.put(case, &normalized) {
                Ok(sha) => {
                    case.sha256 = Some(sha);
                    summary.generated.push(case.id.clone());
                }
                Err(error) => summary.failed.push((
                    case.id.clone(),
                    RunError::Spawn(std::io::Error::other(error.to_string())),
                )),
            },
            Err(error) => summary.failed.push((case.id.clone(), error)),
        }
    }
    summary
}

/// Checks one case against its golden under `gate` (or the case's own gate).
pub fn check_case(
    case: &Case,
    store: &GoldenStore,
    candidate: &dyn Candidate,
    corpus: &Path,
    work: &Path,
    gate_override: Option<&Gate>,
) -> CaseResult {
    let gate = gate_override.unwrap_or(&case.gate);
    let Ok(Some(golden)) = store.get(case) else {
        return CaseResult::NoGolden;
    };
    let Ok(Some(golden)) = normalize(&golden, gate.mask).map(Some).map_err(|_| ()) else {
        return CaseResult::NoGolden;
    };
    std::fs::create_dir_all(work).ok();
    let Ok(temp) = tempfile::Builder::new().prefix("check-").tempdir_in(work) else {
        return CaseResult::NoGolden;
    };
    let invocation = match build_invocation(case, corpus, temp.path()) {
        Ok(invocation) => invocation,
        Err(error) => return CaseResult::CandidateError(RunError::Spawn(error)),
    };
    let actual = match candidate.run(&invocation) {
        Ok(bytes) => bytes,
        Err(error) => return CaseResult::CandidateError(error),
    };
    let actual = match normalize(&actual, gate.mask) {
        Ok(bytes) => bytes,
        Err(error) => {
            return CaseResult::CandidateError(RunError::Failed {
                code: None,
                stderr: error.to_string(),
            });
        }
    };
    let scope = Scope(gate.sections.clone());
    match first_divergence(&golden, &actual, &scope) {
        Ok(Some(divergence)) => CaseResult::Diverged(divergence),
        Ok(None) => CaseResult::Pass,
        Err(error) => CaseResult::CandidateError(RunError::Failed {
            code: None,
            stderr: error.to_string(),
        }),
    }
}

/// Builds a report for `cases` without writing anything.
pub fn check(
    cases: &[Case],
    store: &GoldenStore,
    candidate: &dyn Candidate,
    corpus: &Path,
    work: &Path,
    gate_override: Option<&Gate>,
) -> Report {
    let mut report = Report::default();
    for case in cases {
        let result = check_case(case, store, candidate, corpus, work, gate_override);
        report
            .results
            .push((case.id.clone(), case.suite.clone(), result));
    }
    report
}

/// The default work root under `target/`.
#[must_use]
pub fn default_work() -> PathBuf {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/conformance");
    std::fs::create_dir_all(&root).ok();
    std::fs::canonicalize(&root).unwrap_or(root)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::manifest::{EntryMode, Tier};

    struct Fixed(Vec<u8>);

    impl Candidate for Fixed {
        fn name(&self) -> &'static str {
            "fixed"
        }
        fn run(&self, _inv: &crate::invocation::Invocation) -> Result<Vec<u8>, RunError> {
            Ok(self.0.clone())
        }
    }

    fn case(id: &str, sha: Option<String>) -> Case {
        Case {
            id: id.into(),
            suite: "smoke".into(),
            models: vec!["models/cube-12mm.stl".into()],
            entry: EntryMode::Presets,
            printer: "p".into(),
            print: "q".into(),
            filament: "f".into(),
            overrides: BTreeMap::new(),
            args: Vec::new(),
            tier: Tier::Extended,
            gate: Gate::default(),
            sha256: sha,
        }
    }

    fn corpus() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("corpus")
    }

    fn store(dir: &Path) -> GoldenStore {
        GoldenStore::new(dir.to_owned(), dir.to_owned())
    }

    const HEADER: &str = "; generated by <masked>\n;TYPE:Custom\n;LAYER_CHANGE\n;Z:0.2\n;TYPE:Perimeter\nG1 X0\n;TYPE:Custom\n; filament used [mm] = 1\n; prusaslicer_config = begin\n; x = 1\n; prusaslicer_config = end\n";

    #[test]
    fn check_case_passes_for_identical_candidate() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(dir.path());
        let mut case = case("smoke/a", None);
        let normalized = HEADER.as_bytes();
        case.sha256 = Some(store.put(&case, normalized).unwrap());
        let candidate = Fixed(
            format!(
                "; generated by X on 2026-12-10 at 20:43:00 UTC\n{}",
                &HEADER["; generated by <masked>\n".len()..]
            )
            .into_bytes(),
        );
        let result = check_case(&case, &store, &candidate, &corpus(), dir.path(), None);
        assert!(matches!(result, CaseResult::Pass), "{result:?}");
    }

    #[test]
    fn check_case_reports_divergence() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(dir.path());
        let mut case = case("smoke/b", None);
        case.sha256 = Some(store.put(&case, HEADER.as_bytes()).unwrap());
        let candidate = Fixed(HEADER.replace("G1 X0", "G1 X1").into_bytes());
        let result = check_case(&case, &store, &candidate, &corpus(), dir.path(), None);
        match result {
            CaseResult::Diverged(divergence) => assert_eq!(divergence.line, 6),
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn check_case_honors_gate_mask() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(dir.path());
        let golden = "; generated by <masked>\nM73 P0 R8\n;TYPE:Custom\n;LAYER_CHANGE\n;TYPE:Perimeter\nG1 X0\n;TYPE:Custom\n; filament used [mm] = 1\n; prusaslicer_config = begin\n; prusaslicer_config = end\n";
        let mut case = case("smoke/c", None);
        case.sha256 = Some(store.put(&case, golden.as_bytes()).unwrap());
        let candidate = Fixed(golden.replace("M73 P0 R8", "M73 P1 R9").into_bytes());
        match check_case(&case, &store, &candidate, &corpus(), dir.path(), None) {
            CaseResult::Diverged(divergence) => assert_eq!(divergence.line, 2),
            other => panic!("unexpected {other:?}"),
        }
        let no_estimates = Gate {
            mask: crate::normalize::MaskLevel::NoEstimates,
            ..Gate::default()
        };
        assert!(matches!(
            check_case(
                &case,
                &store,
                &candidate,
                &corpus(),
                dir.path(),
                Some(&no_estimates)
            ),
            CaseResult::Pass
        ));
    }

    #[test]
    fn report_markdown_counts() {
        let mut report = Report::default();
        report
            .results
            .push(("a".into(), "smoke".into(), CaseResult::Pass));
        report.results.push((
            "b".into(),
            "smoke".into(),
            CaseResult::Diverged(Divergence {
                section: crate::sections::SectionId::Header,
                line: 1,
                expected: Some("x".into()),
                actual: Some("y".into()),
                feature: None,
                z: None,
                context: Vec::new(),
            }),
        ));
        report
            .results
            .push(("c".into(), "infill".into(), CaseResult::Pass));
        let markdown = report.to_markdown();
        assert!(markdown.contains("| smoke | 1 | 2 |"));
        assert!(markdown.contains("| infill | 1 | 1 |"));
    }

    struct FailSecond {
        calls: std::cell::Cell<usize>,
    }

    impl Candidate for FailSecond {
        fn name(&self) -> &'static str {
            "fail-second"
        }
        fn run(&self, _inv: &crate::invocation::Invocation) -> Result<Vec<u8>, RunError> {
            let call = self.calls.get() + 1;
            self.calls.set(call);
            if call == 2 {
                return Err(RunError::Failed {
                    code: Some(1),
                    stderr: "boom".into(),
                });
            }
            Ok(HEADER.as_bytes().to_vec())
        }
    }

    #[test]
    fn generate_continues_after_failure() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(dir.path());
        let corpus = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("corpus");
        let mut cases = vec![case("a", None), case("b", None), case("c", None)];
        let candidate = FailSecond {
            calls: std::cell::Cell::new(0),
        };
        let summary = generate(&mut cases, &store, &candidate, &corpus, dir.path(), false);
        assert_eq!(summary.generated, vec!["a", "c"]);
        assert_eq!(summary.failed.len(), 1);
        assert_eq!(summary.failed[0].0, "b");
        assert!(cases[1].sha256.is_none());
    }
}
