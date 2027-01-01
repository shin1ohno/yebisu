//! Going back to a gesture that failed, and on again where the session stood.
use super::{Session, Standing};
use crate::{Error, Result, catalog::Gesture, result::failures};
use serde::{Deserialize, Serialize};

/// Where a session goes on once a gesture that it went back to is closed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct After {
    /// The interrupted gesture; `None` is the end of the session.
    pub gesture: Option<String>,
    pub attempt: u32,
}

impl Session {
    /// The gestures with a failure that still counts, in the order of the
    /// session. The running one is not behind yet.
    pub fn failed(&self) -> Vec<&Gesture> {
        let failures = failures(&self.results);
        let running = self.gesture().map(|gesture| gesture.id.as_str());
        let gestures = self.catalog.gestures.iter();
        gestures
            .filter(|gesture| running != Some(gesture.id.as_str()))
            .filter(|gesture| failures.iter().any(|claim| claim.gesture == gesture.id))
            .collect()
    }

    /// Puts a gesture with a result up once more, as a new attempt. The running
    /// one begins anew when that is closed: what failed in it stays, and
    /// otherwise this attempt of it never was.
    pub fn go_back(&mut self, id: &str) -> Result<()> {
        let behind = self
            .results
            .iter()
            .filter(|claim| claim.gesture == id)
            .map(|claim| claim.attempt)
            .max();
        let index = self.catalog.gestures.iter().position(|g| g.id == id);
        let (Some(last), Some(index)) = (behind, index) else {
            return Err(Error::NotBehind(id.to_owned()));
        };
        if self.standing() == Standing::Failed {
            self.again();
        }
        if self.after.is_none() {
            self.after = Some(After {
                gesture: self.gesture().map(|gesture| gesture.id.clone()),
                attempt: self.attempt,
            });
        }
        self.index = index;
        self.attempt = last + 1;
        self.pace.leave();
        self.begin();
        Ok(())
    }

    /// Whether the running gesture is one that the session went back to.
    pub fn is_back(&self) -> bool {
        self.after.is_some()
    }

    /// The next gesture, or the one that was interrupted.
    pub(super) fn go_on(&mut self) {
        let next = (self.index + 1, 1);
        let end = self.catalog.gestures.len();
        (self.index, self.attempt) = match self.after.take() {
            None => next,
            Some(After { gesture, attempt }) => {
                let place = gesture.and_then(|id| {
                    let mut gestures = self.catalog.gestures.iter();
                    gestures.position(|gesture| gesture.id == id)
                });
                place.map_or((end, 1), |index| (index, attempt))
            }
        };
    }

    /// Where the gestures begin that were not done yet, the running one aside.
    pub(super) fn ahead(&self) -> usize {
        match &self.after {
            None => self.index.saturating_add(1),
            Some(After { gesture, .. }) => gesture
                .as_ref()
                .and_then(|id| self.catalog.gestures.iter().position(|g| g.id == *id))
                .unwrap_or(self.catalog.gestures.len()),
        }
    }
}
