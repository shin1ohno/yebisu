//! Checks about the session itself: they read its own files back, off the UI
//! thread, and have `yebisu_check::review` judge what is really on the disk.
use super::{Finding, Label};
use crate::{Error, Result, device_check::store, device_check::tap};
use gpui::{Context, Task};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, SystemTime},
};
use yebisu_check::{
    catalog::Catalog,
    event::{Stamped, parse_record},
    result::Kept,
    review::{self, Files},
};

/// The worker writes what was recorded within this time, or the disk refuses. A
/// gesture that is shorter waits no longer than itself.
const WRITTEN: Duration = Duration::from_secs(10);
/// How often the files are looked at again.
const AGAIN: Duration = Duration::from_millis(250);
/// The files are looked at until this long before the gesture's planned end.
const BEFORE_THE_END: Duration = Duration::from_secs(2);
/// The checks about what has to appear while the gesture runs. All others are
/// about gestures that are over.
const LIVE: [&str; 10] = [
    // keep-sorted start
    "arranged",
    "delays",
    "host_hello",
    "host_prefix",
    "host_search",
    "image_read",
    "image_sent",
    "key_row",
    "quiet",
    "reports_follow",
    // keep-sorted end
];

/// Where the running attempt stands in the session and its files.
pub(in crate::device_check) struct Place {
    pub(in crate::device_check) dir: PathBuf,
    pub(in crate::device_check) catalog: Arc<Catalog>,
    pub(in crate::device_check) gesture: String,
    /// The event recorded last, and how many claims have a result.
    pub(in crate::device_check) seq: u64,
    pub(in crate::device_check) claims: usize,
    /// The gesture's planned time.
    pub(in crate::device_check) planned: Duration,
    /// What the checks of one attempt read, once for all of them.
    read: Mutex<Option<Arc<Read>>>,
}

struct Read {
    events: Vec<Stamped>,
    results: Option<Kept>,
    /// The files when they were read.
    stamps: [Option<(u64, SystemTime)>; 2],
}

fn stamp(path: &Path) -> Option<(u64, SystemTime)> {
    let data = std::fs::metadata(path).ok()?;
    Some((data.len(), data.modified().ok()?))
}

impl Place {
    pub(in crate::device_check) fn new(
        dir: PathBuf,
        catalog: Arc<Catalog>,
        gesture: &yebisu_check::catalog::Gesture,
        seq: u64,
        claims: usize,
    ) -> Self {
        Self {
            dir,
            catalog,
            gesture: gesture.id.clone(),
            seq,
            claims,
            planned: Duration::from_secs(gesture.seconds.into()),
            read: Mutex::new(None),
        }
    }

    /// What the card of the gesture shows to be typed.
    pub(super) fn text(&self) -> Option<String> {
        let mut gestures = self.catalog.gestures.iter();
        gestures
            .find(|gesture| gesture.id == self.gesture)?
            .text
            .clone()
    }

    /// The files as they are now. A line that is still being written is left for
    /// the next time.
    fn read(&self) -> Result<Arc<Read>> {
        let mut kept = self.read.lock().unwrap_or_else(PoisonError::into_inner);
        let paths = [store::EVENTS, store::RESULTS].map(|name| self.dir.join(name));
        let stamps = [stamp(&paths[0]), stamp(&paths[1])];
        if let Some(read) = kept.as_ref().filter(|read| read.stamps == stamps) {
            return Ok(read.clone());
        }
        let text = std::fs::read_to_string(&paths[0])?;
        let whole = text.rfind('\n').map_or(0, |end| end + 1);
        let events = parse_record(&text[..whole])?;
        let results = match std::fs::read(&paths[1]) {
            Ok(bytes) => Some(serde_json::from_slice(&bytes).map_err(yebisu_check::Error::from)?),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => return Err(error.into()),
        };
        let read = Arc::new(Read {
            events,
            results,
            stamps,
        });
        *kept = Some(read.clone());
        Ok(read)
    }

    /// The whole record, once it is there. Never on the UI thread.
    pub(super) async fn when_written(
        &self,
        executor: &gpui::BackgroundExecutor,
    ) -> Result<Vec<Stamped>> {
        let end = tap::now() + self.patience("");
        loop {
            match self.events() {
                Err(_) if tap::now() < end => executor.timer(AGAIN).await,
                events => return events,
            }
        }
    }

    fn events(&self) -> Result<Vec<Stamped>> {
        let read = self.read()?;
        if !self.is_written(&read) {
            return Err(Error::DeviceCheck("the record is not on the disk".into()));
        }
        Ok(read.events.clone())
    }

    /// Whether everything that was recorded when the attempt began is there.
    fn is_written(&self, read: &Read) -> bool {
        let claims = read.results.as_ref().map_or(0, |kept| kept.claims.len());
        read.events.last().is_some_and(|last| last.seq >= self.seq) && claims >= self.claims
    }

    /// What the check `name` finds in the files, and whether that is final.
    fn look(&self, name: &str) -> Result<(Finding, bool)> {
        let read = self.read()?;
        if !self.is_written(&read) {
            return Err(Error::DeviceCheck("the record is not on the disk".into()));
        }
        let files = Files {
            catalog: &self.catalog,
            events: &read.events,
            results: read.results.as_ref(),
            gesture: &self.gesture,
        };
        let found = review::review(name, &files)
            .ok_or_else(|| Error::DeviceCheck(format!("no check {name}")))?;
        let live = name
            .split_once(':')
            .is_some_and(|(kind, _)| LIVE.contains(&kind));
        let good = found.is_good();
        Ok((found, good || !live))
    }

    fn patience(&self, name: &str) -> Duration {
        patience(name, self.planned)
    }
}

/// How long the check `name` looks in a gesture of this length.
pub(super) fn patience(name: &str, planned: Duration) -> Duration {
    let before_the_end = planned.saturating_sub(BEFORE_THE_END);
    if name
        .split_once(':')
        .is_some_and(|(kind, _)| LIVE.contains(&kind))
    {
        before_the_end
    } else {
        before_the_end.min(WRITTEN)
    }
}

/// Looks until the files answer or the time is over.
pub(super) fn review_files<T: 'static>(label: Label, cx: &mut Context<T>) -> Result<()> {
    let Some(place) = label.turn.place.clone() else {
        return super::refuse("no session runs");
    };
    let executor = cx.background_executor().clone();
    let task: Task<()> = cx.background_executor().spawn(async move {
        let end = tap::now() + place.patience(&label.name);
        loop {
            if label.turn.over() {
                return;
            }
            let found = place.look(&label.name);
            let late = tap::now() >= end;
            match found {
                Ok((found, last)) if last || late => return label.record(found),
                Err(error) if late => return label.record(Finding::Bad(error.to_string())),
                _ => executor.timer(AGAIN).await,
            }
        }
    });
    task.detach();
    Ok(())
}

#[cfg(test)]
#[path = "auto_files_tests.rs"]
mod tests;
