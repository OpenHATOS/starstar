//! The declarative suite matrix and its expansion into cases.

use std::collections::{BTreeMap, HashSet};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::manifest::{Case, EntryMode, Gate, Tier, case_id};

/// A profile catalog could not answer.
#[derive(Debug, Error)]
#[error("{0}")]
pub struct CatalogError(pub String);

/// What the installed reference offers for one printer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Compatible {
    pub prints: Vec<String>,
    pub filaments: Vec<String>,
    pub default_print: String,
    pub default_filament: String,
}

/// The reference's profile catalog.
pub trait ProfileCatalog {
    fn printers(&self) -> Vec<String>;
    /// Returns the profiles installed for `printer`.
    ///
    /// # Errors
    ///
    /// Returns [`CatalogError`] when the printer is unknown.
    fn compatible(&self, printer: &str) -> Result<Compatible, CatalogError>;
}

/// Which print or filament names a suite selects.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Selector {
    Default,
    AllCompatible,
    Prefixes(Vec<String>),
}

/// One suite of the matrix.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Suite {
    pub name: String,
    pub tier: Tier,
    /// Each inner list is one case's model list.
    pub models: Vec<Vec<String>>,
    pub entries: Vec<EntryMode>,
    pub printers: Vec<String>,
    #[serde(default = "default_selector")]
    pub prints: Selector,
    #[serde(default = "default_selector")]
    pub filaments: Selector,
    #[serde(default = "default_overrides")]
    pub overrides: Vec<BTreeMap<String, String>>,
    #[serde(default = "default_args")]
    pub args: Vec<Vec<String>>,
    #[serde(default)]
    pub gate: Gate,
}

fn default_selector() -> Selector {
    Selector::Default
}

fn default_overrides() -> Vec<BTreeMap<String, String>> {
    vec![BTreeMap::new()]
}

fn default_args() -> Vec<Vec<String>> {
    vec![Vec::new()]
}

/// The whole matrix.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Matrix {
    pub suites: Vec<Suite>,
}

impl Matrix {
    /// Expands the matrix into cases in declaration order, deduplicated by id.
    ///
    /// # Errors
    ///
    /// Returns [`CatalogError`] when a printer cannot be looked up.
    pub fn expand(&self, catalog: &dyn ProfileCatalog) -> Result<Vec<Case>, CatalogError> {
        expand(self, catalog)
    }
}

/// Expands a matrix into cases.
///
/// # Errors
///
/// Returns [`CatalogError`] when a printer cannot be looked up.
pub fn expand(matrix: &Matrix, catalog: &dyn ProfileCatalog) -> Result<Vec<Case>, CatalogError> {
    let mut cases = Vec::new();
    let mut seen = HashSet::new();
    for suite in &matrix.suites {
        for models in &suite.models {
            for entry in &suite.entries {
                for printer in &suite.printers {
                    let compatible = catalog.compatible(printer)?;
                    let prints =
                        select(&suite.prints, &compatible.prints, &compatible.default_print);
                    let filaments = select(
                        &suite.filaments,
                        &compatible.filaments,
                        &compatible.default_filament,
                    );
                    for print in &prints {
                        for filament in &filaments {
                            for overrides in &suite.overrides {
                                for args in &suite.args {
                                    let id = case_id(
                                        &suite.name,
                                        models,
                                        *entry,
                                        printer,
                                        print,
                                        filament,
                                        overrides,
                                        args,
                                    );
                                    if !seen.insert(id.clone()) {
                                        continue;
                                    }
                                    cases.push(Case {
                                        id,
                                        suite: suite.name.clone(),
                                        models: models.clone(),
                                        entry: *entry,
                                        printer: printer.clone(),
                                        print: print.clone(),
                                        filament: filament.clone(),
                                        overrides: overrides.clone(),
                                        args: args.clone(),
                                        tier: suite.tier,
                                        gate: suite.gate.clone(),
                                        sha256: None,
                                    });
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    Ok(cases)
}

fn select(selector: &Selector, available: &[String], default: &str) -> Vec<String> {
    match selector {
        Selector::Default => vec![default.to_owned()],
        Selector::AllCompatible => available.to_vec(),
        Selector::Prefixes(prefixes) => prefixes
            .iter()
            .filter_map(|prefix| {
                available
                    .iter()
                    .find(|name| name.starts_with(prefix))
                    .cloned()
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FakeCatalog;

    impl ProfileCatalog for FakeCatalog {
        fn printers(&self) -> Vec<String> {
            vec!["MK4IS".to_owned()]
        }

        fn compatible(&self, printer: &str) -> Result<Compatible, CatalogError> {
            if printer != "MK4IS" {
                return Err(CatalogError(format!("unknown printer {printer}")));
            }
            Ok(Compatible {
                prints: vec![
                    "0.20mm SPEED @MK4IS 0.4".to_owned(),
                    "0.15mm SPEED @MK4IS 0.4".to_owned(),
                ],
                filaments: vec![
                    "Prusament PLA @PGIS".to_owned(),
                    "Prusament PETG @PGIS".to_owned(),
                ],
                default_print: "0.20mm SPEED @MK4IS 0.4".to_owned(),
                default_filament: "Prusament PLA @PGIS".to_owned(),
            })
        }
    }

    fn suite(prints: Selector, filaments: Selector) -> Suite {
        Suite {
            name: "smoke".into(),
            tier: Tier::Core,
            models: vec![vec!["models/cube-12mm.stl".into()]],
            entries: vec![EntryMode::Presets, EntryMode::Flat],
            printers: vec!["MK4IS".into()],
            prints,
            filaments,
            overrides: default_overrides(),
            args: default_args(),
            gate: Gate::default(),
        }
    }

    #[test]
    fn expand_uses_prefix_selector() {
        let matrix = Matrix {
            suites: vec![suite(
                Selector::Default,
                Selector::Prefixes(vec!["Prusament PETG".into()]),
            )],
        };
        let cases = expand(&matrix, &FakeCatalog).unwrap();
        assert_eq!(cases.len(), 2);
        assert!(
            cases
                .iter()
                .all(|case| case.filament == "Prusament PETG @PGIS")
        );
    }

    #[test]
    fn expand_all_compatible_counts() {
        let matrix = Matrix {
            suites: vec![suite(Selector::AllCompatible, Selector::AllCompatible)],
        };
        let cases = expand(&matrix, &FakeCatalog).unwrap();
        assert_eq!(cases.len(), 8);
        assert_eq!(
            cases
                .iter()
                .filter(|case| case.entry == EntryMode::Flat)
                .count(),
            4
        );
        assert_eq!(
            cases
                .iter()
                .map(|case| case.id.as_str())
                .collect::<HashSet<_>>()
                .len(),
            8
        );
    }

    #[test]
    fn prefix_without_match_is_skipped() {
        let matrix = Matrix {
            suites: vec![suite(
                Selector::Default,
                Selector::Prefixes(vec!["Generic FLEX".into(), "Prusament PLA".into()]),
            )],
        };
        let cases = expand(&matrix, &FakeCatalog).unwrap();
        assert_eq!(cases.len(), 2);
        assert!(
            cases
                .iter()
                .all(|case| case.filament == "Prusament PLA @PGIS")
        );
    }

    #[test]
    fn unknown_printer_is_an_error() {
        let mut suite = suite(Selector::Default, Selector::Default);
        suite.printers = vec!["Nope".into()];
        let matrix = Matrix {
            suites: vec![suite],
        };
        assert!(expand(&matrix, &FakeCatalog).is_err());
    }

    #[test]
    fn expand_default_picks_printer_default_not_first_in_catalog() {
        struct NonDefaultFirstCatalog;

        impl ProfileCatalog for NonDefaultFirstCatalog {
            fn printers(&self) -> Vec<String> {
                vec!["Original Prusa MK4 Input Shaper 0.4 nozzle".to_owned()]
            }

            fn compatible(&self, printer: &str) -> Result<Compatible, CatalogError> {
                if printer != "Original Prusa MK4 Input Shaper 0.4 nozzle" {
                    return Err(CatalogError(format!("unknown printer {printer}")));
                }
                Ok(Compatible {
                    prints: vec![
                        "0.10mm FAST DETAIL @MK4IS 0.4".to_owned(),
                        "0.20mm SPEED @MK4IS 0.4".to_owned(),
                    ],
                    filaments: vec![
                        "3D-Fuel Pro PCTG @PG".to_owned(),
                        "Prusament PLA @PGIS".to_owned(),
                    ],
                    default_print: "0.20mm SPEED @MK4IS 0.4".to_owned(),
                    default_filament: "Prusament PLA @PGIS".to_owned(),
                })
            }
        }

        let mut s = suite(Selector::Default, Selector::Default);
        s.printers = vec!["Original Prusa MK4 Input Shaper 0.4 nozzle".into()];
        let matrix = Matrix { suites: vec![s] };
        let cases = expand(&matrix, &NonDefaultFirstCatalog).unwrap();
        assert_eq!(cases.len(), 2);
        assert!(cases.iter().all(|c| c.print == "0.20mm SPEED @MK4IS 0.4"));
        assert!(cases.iter().all(|c| c.filament == "Prusament PLA @PGIS"));
    }
}
