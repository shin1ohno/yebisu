//! What an agent has changed: the difference between the last commit and the
//! working tree of the repository around a folder, small enough for a phone.
//!
//! The repository is untrusted. An agent, or whoever it copied files from, may
//! have written its configuration, and many of Git's settings name a program.
//! So `git` never compares anything with that configuration in place: see
//! [`git`]. Nothing is written into the repository.

mod error;
mod git;
mod patch;
mod plain;
mod shape;
mod untracked;

pub use error::Error;

use crate::origin::Changes;
use shape::Shape;
use std::{path::Path, time::Duration};
use tokio::sync::Semaphore;

/// For everything one call does.
const TIME: Duration = Duration::from_secs(5);
/// For the list of new files, for which Git may have to walk through all there
/// is. The rest of the answer does not wait longer for it.
const LIST_TIME: Duration = Duration::from_millis(2_500);
/// Comparisons at once; a large repository keeps a disk busy.
static ROOM: Semaphore = Semaphore::const_new(2);

/// Files listed at most; `total` counts the others too.
pub const MAX_FILES: usize = 500;
/// Lines of all files together.
pub const MAX_LINES: usize = 3_000;
/// Lines of one file, so that a generated one leaves room for the rest.
pub const MAX_FILE_LINES: usize = 1_000;
/// The whole answer as JSON, in bytes.
pub const MAX_BYTES: usize = 512 * 1024;

/// The working-tree changes of the repository that contains `folder`. `base`
/// in the answer is the short name of the commit compared with, or empty
/// before the first commit.
pub async fn of(folder: &Path) -> Result<Changes, Error> {
    let work = async {
        let _room = ROOM.acquire().await.map_err(|_| Error::Interrupted)?;
        compare(folder).await
    };
    tokio::time::timeout(TIME, work)
        .await
        .map_err(|_| Error::Timeout)?
}

async fn compare(folder: &Path) -> Result<Changes, Error> {
    let repository = git::Repository::open(folder).await?;
    let bench = repository.bench().await?;
    let list = tokio::time::timeout(LIST_TIME, bench.untracked());
    let (tracked, untracked) = tokio::join!(bench.diff(), list);
    let tracked = tracked?;
    let base = repository.base.clone();
    let root = repository.root.clone();
    // Parsing and reading new files is work, not waiting.
    tokio::task::spawn_blocking(move || {
        let mut shape = Shape::new(base);
        let patch = patch::parse(&tracked.bytes);
        shape.truncated |= tracked.cut || !patch.complete;
        for file in patch.files {
            shape.file(file);
        }
        // Missing new files are worth a hint, not an error.
        if let Ok(Ok(list)) = untracked {
            shape.truncated |= list.cut;
            untracked::add(&mut shape, &root, &list.bytes);
        } else {
            shape.truncated = true;
        }
        shape.finish()
    })
    .await
    .map_err(|_| Error::Interrupted)
}
