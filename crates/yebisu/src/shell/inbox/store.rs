//! The read marks' file: loaded once, written whole on the background
//! executor by one writer, as `sidebar/pins.rs` does.
use crate::{Result, app::Smoke};
use gpui::Context;
use std::{
    fs::{self, File},
    io::{ErrorKind, Read, Write},
    path::{Path, PathBuf},
};
use yebisu_parity::inbox::{MAX_MARKS_FILE, ReadMarks};

const FILE: &str = "yebisu-inbox-read.json";

#[derive(Debug, Default)]
enum Phase {
    #[default]
    Initial,
    Loading,
    Ready(PathBuf),
    /// No place to keep them, or a file of a newer build: the marks hold
    /// until the app ends and the file is left alone.
    Unavailable,
}

#[derive(Debug, Default)]
pub(super) struct Store {
    phase: Phase,
    revision: u64,
    saved: u64,
    writing: bool,
}

impl Store {
    /// The marks changed: the next flush writes them.
    pub(super) fn changed(&mut self) {
        self.revision += 1;
    }

    /// The last run's marks are not here yet.
    pub(super) fn loading(&self) -> bool {
        matches!(self.phase, Phase::Loading)
    }

    /// A test's directory in place of the app's.
    #[cfg(test)]
    pub(super) fn open(root: &Path) -> Self {
        Self {
            phase: Phase::Ready(root.to_owned()),
            ..Self::default()
        }
    }
}

pub(super) fn load(root: &Path) -> Result<ReadMarks> {
    let file = match File::open(root.join(FILE)) {
        Ok(file) => file,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(ReadMarks::default()),
        Err(error) => return Err(error.into()),
    };
    let mut bytes = Vec::new();
    file.take(MAX_MARKS_FILE as u64 + 1)
        .read_to_end(&mut bytes)?;
    match ReadMarks::decode(&bytes) {
        Ok(marks) => Ok(marks),
        Err(error @ yebisu_parity::Error::NewerVersion) => Err(error.into()),
        // A damaged file only loses which agents were read.
        Err(error) => {
            tracing::warn!(%error, "Inbox read marks start again");
            Ok(ReadMarks::default())
        }
    }
}

pub(super) fn save(root: &Path, marks: &ReadMarks) -> Result<()> {
    let bytes = marks.encode()?;
    fs::create_dir_all(root)?;
    let pending = root.join("yebisu-inbox-read.pending");
    let result = (|| -> Result<()> {
        let mut file = File::create(&pending)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        fs::rename(&pending, root.join(FILE))?;
        File::open(root)?.sync_all()?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(pending);
    }
    result
}

fn root() -> Option<PathBuf> {
    if cfg!(all(test, not(target_os = "ios"))) {
        return None;
    }
    sheprd_client::local_path::state_dir()
}

impl Smoke {
    /// Loads the marks at the first call; later writes the newest ones when
    /// they changed and no write runs.
    pub(super) fn flush_inbox_marks(&mut self, cx: &mut Context<Self>) {
        let state = &mut self.shell.inbox;
        let store = &mut state.store;
        match &store.phase {
            Phase::Initial => {
                let Some(root) = root() else {
                    store.phase = Phase::Unavailable;
                    return;
                };
                store.phase = Phase::Loading;
                let path = root.clone();
                let read = cx.background_executor().spawn(async move { load(&path) });
                cx.spawn(async move |weak, cx| {
                    let result = read.await;
                    let _ = weak.update(cx, |this, cx| {
                        let state = &mut this.shell.inbox;
                        match result {
                            Ok(marks) => {
                                state.model.restore(marks);
                                state.store.phase = Phase::Ready(root);
                            }
                            Err(error) => {
                                tracing::warn!(%error, "Inbox read marks are not kept");
                                state.store.phase = Phase::Unavailable;
                            }
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
            Phase::Ready(root) if !store.writing && store.saved != store.revision => {
                store.writing = true;
                let (root, revision) = (root.clone(), store.revision);
                let marks = state.model.marks().clone();
                let write = cx
                    .background_executor()
                    .spawn(async move { save(&root, &marks) });
                cx.spawn(async move |weak, cx| {
                    let result = write.await;
                    let _ = weak.update(cx, |this, cx| {
                        let store = &mut this.shell.inbox.store;
                        store.writing = false;
                        // The next change writes again, also after a failure.
                        store.saved = revision;
                        if let Err(error) = result {
                            tracing::warn!(%error, "Inbox read marks were not written");
                        }
                        this.flush_inbox_marks(cx);
                    });
                })
                .detach();
            }
            Phase::Ready(_) | Phase::Loading | Phase::Unavailable => {}
        }
    }
}
