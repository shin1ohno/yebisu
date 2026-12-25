//! Whether the Add host sheet that opens by itself was already closed: a
//! marker file beside the settings, so it comes up on one launch only. The
//! file is read and written off the UI thread; until it was read, no sheet
//! opens by itself.
use std::{
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
};

const FILE: &str = "yebisu-first-run-closed";

#[derive(Clone, Debug)]
pub(crate) struct FirstRun {
    root: Option<PathBuf>,
    /// Unset until the marker was read.
    closed: Arc<OnceLock<bool>>,
}

/// No directory (host tests, QA fixtures): every launch is a first run.
impl Default for FirstRun {
    fn default() -> Self {
        Self {
            root: None,
            closed: Arc::new(OnceLock::from(false)),
        }
    }
}

impl FirstRun {
    /// The marker in `root`, and the read that answers for it. A read that
    /// fails counts as a first run.
    pub(crate) fn open(root: PathBuf) -> (Self, impl FnOnce() + Send + 'static) {
        let first_run = Self {
            root: Some(root.clone()),
            closed: Arc::default(),
        };
        let answer = Arc::clone(&first_run.closed);
        (first_run, move || {
            let _ = answer.set(root.join(FILE).exists());
        })
    }

    /// `None` until it was read.
    pub(super) fn closed(&self) -> Option<bool> {
        self.closed.get().copied()
    }

    /// The write that remembers the close; `None` when it is remembered, or
    /// when nothing is kept.
    pub(super) fn dismiss(&mut self) -> Option<impl FnOnce() + Send + 'static> {
        let root = self.root.clone()?;
        if self.closed() == Some(true) {
            return None;
        }
        self.closed = Arc::new(OnceLock::from(true));
        Some(move || {
            if let Err(error) = write(&root) {
                tracing::warn!(%error, "first run marker not saved");
            }
        })
    }
}

fn write(root: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(root)?;
    std::fs::write(root.join(FILE), b"")
}
