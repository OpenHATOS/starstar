use std::{
    fs::{self, File, Metadata},
    io,
    panic::catch_unwind,
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, Sender},
    thread,
    time::{Duration, SystemTime},
};

use starstar_printfile::{Format, Mesh, ModelError, model as mesh};

const POLL_INTERVAL: Duration = Duration::from_millis(200);

pub(crate) type LoadResult = Result<Mesh, ModelError>;

pub(crate) struct ModelWatcher {
    pub(crate) updates: Receiver<LoadResult>,
    _stop: Sender<()>,
}

impl ModelWatcher {
    pub(crate) fn start(
        path: PathBuf,
        format: Format,
        repaint: impl Fn() + Send + 'static,
    ) -> io::Result<Self> {
        let (publish, updates) = mpsc::sync_channel(1);
        let (stop, stopped) = mpsc::channel();
        thread::Builder::new()
            .name("model-watcher".into())
            .spawn(move || {
                let mut attempted = None;
                let mut previous = None;
                loop {
                    let revision = Revision::read(&path);
                    // Give an in-place write a quiet polling interval before loading it.
                    if attempted != Some(revision)
                        && (attempted.is_none() || previous == Some(revision))
                    {
                        let result = catch_unwind(|| mesh::load(open_model(&path)?, format))
                            .unwrap_or(Err(ModelError::Geometry(
                                "The model loader could not process this geometry.",
                            )));
                        // Discard the result if another save arrived during tessellation.
                        if Revision::read(&path) == revision {
                            if publish.send(result).is_err() {
                                break;
                            }
                            attempted = Some(revision);
                            repaint();
                        }
                    }
                    previous = Some(revision);
                    if stopped.recv_timeout(POLL_INTERVAL) != Err(mpsc::RecvTimeoutError::Timeout) {
                        break;
                    }
                }
            })?;
        Ok(Self {
            updates,
            _stop: stop,
        })
    }
}

pub(crate) fn open_model(path: &Path) -> io::Result<File> {
    model_metadata(path)?;
    File::open(path)
}

fn model_metadata(path: &Path) -> io::Result<Metadata> {
    let metadata = fs::metadata(path)?;
    if !metadata.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Choose a regular model file.",
        ));
    }
    Ok(metadata)
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Revision {
    size: u64,
    modified: SystemTime,
    #[cfg(unix)]
    identity: (u64, u64),
    #[cfg(unix)]
    changed: (i64, i64),
    #[cfg(not(unix))]
    created: Option<SystemTime>,
}

impl Revision {
    fn read(path: &Path) -> Result<Self, io::ErrorKind> {
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;

        let metadata = model_metadata(path).map_err(|err| err.kind())?;
        Ok(Self {
            size: metadata.len(),
            modified: metadata.modified().map_err(|err| err.kind())?,
            #[cfg(unix)]
            identity: (metadata.dev(), metadata.ino()),
            #[cfg(unix)]
            changed: (metadata.ctime(), metadata.ctime_nsec()),
            #[cfg(not(unix))]
            created: metadata.created().ok(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TRIANGLE: &str = "solid model\nfacet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 1 0 0\nvertex 0 1 0\nendloop\nendfacet\nendsolid model\n";

    #[test]
    fn reloads_edits_replacements_and_recreated_files() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("live.stl");
        fs::write(&path, TRIANGLE)?;
        let watcher = ModelWatcher::start(path.clone(), Format::Stl, || {})?;
        let update = || watcher.updates.recv_timeout(Duration::from_secs(5));
        let original = update()??.vertices;
        assert_eq!(original.len(), 3);

        fs::write(&path, TRIANGLE.replace("vertex 0 1 0", "vertex 0 2 0"))?;
        let edited = update()??.vertices;
        assert!(
            !glam::Vec3::from(original[2].position)
                .abs_diff_eq(glam::Vec3::from(edited[2].position), 1e-5)
        );

        let replacement = dir.path().join("pending.stl");
        fs::write(&replacement, "incomplete save")?;
        fs::rename(&replacement, &path)?;
        assert!(update()?.is_err());

        fs::remove_file(&path)?;
        assert!(
            matches!(update()?, Err(ModelError::Io(err)) if err.kind() == io::ErrorKind::NotFound)
        );
        fs::write(&replacement, TRIANGLE)?;
        fs::rename(&replacement, &path)?;
        assert_eq!(update()??.vertices.len(), 3);
        Ok(())
    }
}
