//! Store normalized goldens: committed zstd for core, a cache for extended.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};
use thiserror::Error;

use crate::manifest::{Case, Tier};

/// A golden could not be read or written.
#[derive(Debug, Error)]
pub enum GoldenError {
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

/// The corpus goldens and the regenerated cache.
pub struct GoldenStore {
    pub corpus: PathBuf,
    pub cache: PathBuf,
}

impl GoldenStore {
    #[must_use]
    pub fn new(corpus: PathBuf, cache: PathBuf) -> Self {
        Self { corpus, cache }
    }

    /// Where one case's golden lives.
    #[must_use]
    pub fn path_for(&self, case: &Case) -> PathBuf {
        let name = format!("{}.gcode", case.id.replace('/', "__"));
        match case.tier {
            Tier::Core => self.corpus.join("golden").join(format!("{name}.zst")),
            Tier::Extended => self.cache.join(name),
        }
    }

    /// Stores normalized G-code and returns its sha256.
    ///
    /// # Errors
    ///
    /// Returns [`GoldenError`] when compression or the write fails.
    pub fn put(&self, case: &Case, normalized: &[u8]) -> Result<String, GoldenError> {
        let path = self.path_for(case);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        match case.tier {
            Tier::Core => {
                let file = std::fs::File::create(&path)?;
                let mut encoder = zstd::Encoder::new(file, 19)?;
                encoder.write_all(normalized)?;
                encoder.finish()?;
            }
            Tier::Extended => std::fs::write(&path, normalized)?,
        }
        Ok(hex_sha256(normalized))
    }

    /// Reads a golden, returning `None` when it is missing or stale.
    ///
    /// # Errors
    ///
    /// Returns [`GoldenError`] when the file exists but cannot be read.
    pub fn get(&self, case: &Case) -> Result<Option<Vec<u8>>, GoldenError> {
        let path = self.path_for(case);
        if !path.is_file() {
            return Ok(None);
        }
        let bytes = match case.tier {
            Tier::Core => {
                let file = std::fs::File::open(&path)?;
                let mut decoder = zstd::Decoder::new(file)?;
                let mut out = Vec::new();
                decoder.read_to_end(&mut out)?;
                out
            }
            Tier::Extended => std::fs::read(&path)?,
        };
        let Some(expected) = &case.sha256 else {
            return Ok(Some(bytes));
        };
        if &hex_sha256(&bytes) == expected {
            Ok(Some(bytes))
        } else {
            Ok(None)
        }
    }

    /// Total size of committed core goldens.
    ///
    /// # Errors
    ///
    /// Returns [`GoldenError`] when the directory cannot be read.
    pub fn core_bytes(&self) -> Result<u64, GoldenError> {
        let dir = self.corpus.join("golden");
        if !dir.is_dir() {
            return Ok(0);
        }
        let mut total = 0;
        for entry in std::fs::read_dir(&dir)? {
            let entry = entry?;
            if entry.file_type()?.is_file() {
                total += entry.metadata()?.len();
            }
        }
        Ok(total)
    }
}

/// Lowercase hex sha256 of `bytes`.
#[must_use]
pub fn hex_sha256(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// Ensures the committed goldens stay within the repository budget.
///
/// # Errors
///
/// Returns [`GoldenError`] when the directory cannot be read.
pub fn check_budget(corpus: &Path, max: u64) -> Result<u64, GoldenError> {
    let store = GoldenStore::new(corpus.to_owned(), PathBuf::new());
    let bytes = store.core_bytes()?;
    if bytes > max {
        return Err(GoldenError::Io(std::io::Error::other(format!(
            "committed goldens are {bytes} bytes, over the {max}-byte budget"
        ))));
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::manifest::{EntryMode, Gate};

    fn case(id: &str, tier: Tier) -> Case {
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
            tier,
            gate: Gate::default(),
            sha256: None,
        }
    }

    #[test]
    fn golden_put_get_round_trip_core_and_extended() {
        let dir = tempfile::tempdir().unwrap();
        let store = GoldenStore::new(dir.path().to_owned(), dir.path().join("cache"));
        let core = case("smoke/cube/one", Tier::Core);
        let extended = case("smoke/cube/two", Tier::Extended);
        let sha = store.put(&core, b"core bytes").unwrap();
        assert_eq!(sha, hex_sha256(b"core bytes"));
        assert_eq!(
            store.get(&core).unwrap().as_deref(),
            Some(&b"core bytes"[..])
        );
        store.put(&extended, b"extended bytes").unwrap();
        assert_eq!(
            store.get(&extended).unwrap().as_deref(),
            Some(&b"extended bytes"[..])
        );
        assert!(
            store
                .path_for(&core)
                .ends_with("smoke__cube__one.gcode.zst")
        );
        assert!(
            store
                .path_for(&extended)
                .ends_with("smoke__cube__two.gcode")
        );
    }

    #[test]
    fn golden_get_rejects_hash_mismatch() {
        let dir = tempfile::tempdir().unwrap();
        let store = GoldenStore::new(dir.path().to_owned(), dir.path().to_owned());
        let mut case = case("a", Tier::Core);
        store.put(&case, b"new").unwrap();
        case.sha256 = Some(hex_sha256(b"old"));
        assert_eq!(store.get(&case).unwrap(), None);
        case.sha256 = Some(hex_sha256(b"new"));
        assert_eq!(store.get(&case).unwrap().as_deref(), Some(&b"new"[..]));
    }

    #[test]
    fn core_goldens_within_budget() {
        let corpus = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("corpus");
        check_budget(&corpus, 25 * 1024 * 1024).unwrap();
    }
}
