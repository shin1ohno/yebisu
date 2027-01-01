//! Where the text of a snapshot goes on from what is recorded of its pane, and
//! what may be missing before it.

use super::{
    hidden::Hidden,
    history::{New, Place, TOP, rows_new},
    ledger::Met,
    pane::{Aside, Before, End, Moved, Pane, SURELY_KEPT, Shown, When},
    passing, recover,
    snapshot::Snapshot,
    stretch::gap,
};
use std::{collections::HashSet, sync::Arc};
use yebisu_recall::model::{Gap, GapCause, Moment};

/// Where the new text is, and what is known after it.
pub(super) struct Found {
    pub new: New,
    pub gap: Option<Gap>,
    /// Lines may be missing from this moment on; looks that follow each other
    /// say it together.
    pub lost: Option<Moment>,
    pub aside: Option<Aside>,
    /// The number of the snapshot's first line in the history.
    pub first: usize,
    /// What is hidden, if that is not where it was.
    pub hidden: Option<Hidden>,
    pub veiled: Option<Arc<HashSet<u64>>>,
    /// Only the end of the history was read: so many whole lines of it are
    /// recorded already.
    pub part: Option<usize>,
}

impl Found {
    fn new(new: New) -> Self {
        Self {
            new,
            gap: None,
            lost: None,
            aside: None,
            first: 0,
            hidden: None,
            veiled: None,
            part: None,
        }
    }

    fn after(place: Place) -> Self {
        Self::new(New::After(place))
    }

    fn screen_alone() -> Self {
        Self::new(New::Lines(Vec::new()))
    }

    fn with(self, gap: Gap) -> Self {
        Self {
            gap: Some(gap),
            lost: None,
            ..self
        }
    }

    fn lost_since(self, from: Moment) -> Self {
        Self {
            gap: None,
            lost: Some(from),
            ..self
        }
    }
}

/// Whether Herdr may have dropped the oldest lines of this history.
fn may_drop(snapshot: &Snapshot) -> bool {
    let cells = snapshot.depth.saturating_mul(u64::from(snapshot.cols));
    snapshot.whole && snapshot.cut || cells.saturating_mul(8) >= SURELY_KEPT
}

impl Pane {
    /// `marks` are those of the lines of a snapshot that is whole.
    pub(super) fn locate(
        &self,
        snapshot: &Snapshot,
        marks: &[u64],
        when: When,
    ) -> Result<Found, Moved> {
        let interrupted = self.before.is_some() || self.excluded.is_some();
        if !snapshot.whole && (interrupted || self.now.aside.is_some() && snapshot.base > 0) {
            return Err(Moved);
        }
        if interrupted {
            return Ok(self.locate_again(snapshot, marks, when));
        }
        let Some(shown) = &self.now.shown else {
            // Seen from its start. History that no longer fits is lost.
            let found = Found::after(TOP);
            return Ok(if snapshot.whole && may_drop(snapshot) {
                found.lost_since(self.born)
            } else {
                found
            });
        };
        if let Some(aside) = &self.now.aside {
            return Ok(self.locate_behind(aside, shown, snapshot, marks, when));
        }
        if self.end.is_empty() {
            return self.locate_first(shown, snapshot, marks, when);
        }
        if !snapshot.whole {
            return self.locate_part(shown, snapshot).ok_or(Moved);
        }
        let from = self.unsaid_from(shown.at);
        let met = self.end.meet(snapshot, marks, may_drop(snapshot));
        let gone = snapshot.base == 0 && !matches!(met, Met::Goes(_));
        if !gone && met != Met::Begins {
            return Ok(self.go_on(met, marks, from, when.at));
        }
        // Nobody can tell yet what became of the rest; the next looks will.
        let aside = Aside {
            end: Arc::clone(&self.end),
            screen: Arc::clone(&shown.rows),
            from,
            to: when.at,
            cleared: !gone || when.ordinary,
            said: false,
        };
        Ok(Found {
            aside: Some(aside),
            ..if gone {
                Found::after(TOP)
            } else {
                Found::screen_alone()
            }
        })
    }

    /// The end of the history alone, where it was at the last look.
    fn locate_part(&self, shown: &Shown, snapshot: &Snapshot) -> Option<Found> {
        let End::Read(ledger, tail) = &*self.end else {
            return None;
        };
        let steady = snapshot.cols == shown.cols && snapshot.base >= tail.base();
        // Lines that are all alike stand there whatever was dropped.
        if !steady || tail.is_alike() && may_drop(snapshot) {
            return None;
        }
        Some(Found {
            first: ledger.len().saturating_sub(tail.whole_lines()),
            part: Some(tail.whole_lines()),
            ..Found::after(tail.in_place(snapshot)?)
        })
    }

    /// No history was there until now.
    fn locate_first(
        &self,
        shown: &Shown,
        snapshot: &Snapshot,
        marks: &[u64],
        when: When,
    ) -> Result<Found, Moved> {
        let found = Found::after(TOP);
        if snapshot.base > 0 && !snapshot.whole {
            return Err(Moved);
        }
        if let Some(hidden) = self.unveiled(snapshot, marks, when) {
            return Ok(Found {
                hidden: Some(hidden),
                ..Found::screen_alone().with(gap(GapCause::Paused, shown.at, when.at))
            });
        }
        if snapshot.base == 0 {
            return Ok(Found {
                veiled: self.now.veiled.clone(),
                ..found
            });
        }
        // It begins with what the screen showed, unless something was cleared
        // or dropped since.
        let mut rows = rows_new(snapshot, &found.new);
        self.now.hidden.veil(snapshot, 0, &mut rows);
        let begins = passing::leads(&shown.rows, &rows);
        if begins == Some(true) {
            return Ok(found);
        }
        let found = Found {
            hidden: self.hidden_in(marks),
            ..found
        };
        Ok(if begins.is_none() && !may_drop(snapshot) {
            found
        } else {
            found.lost_since(self.unsaid_from(shown.at))
        })
    }

    /// What to hide when the full-screen program is gone that stood before
    /// lines written while the pane was excluded. The ordinary screen has the
    /// history back, or lines that were recorded before the exclusion.
    fn unveiled(&self, snapshot: &Snapshot, marks: &[u64], when: When) -> Option<Hidden> {
        let public = self.now.veiled.as_ref()?;
        let back =
            snapshot.base > 0 || when.ordinary || marks.iter().any(|mark| public.contains(mark));
        back.then(|| Hidden::all(snapshot, marks, public, &self.now.hidden))
    }

    /// The hidden lines in a history that was drawn again.
    fn hidden_in(&self, marks: &[u64]) -> Option<Hidden> {
        let hidden = &self.now.hidden;
        (!hidden.is_empty()).then(|| hidden.found_in(marks))
    }

    /// Goes on in a history that is there, as far as it is the recorded one.
    fn go_on(&self, met: Met, marks: &[u64], from: Moment, at: Moment) -> Found {
        let hides = !self.now.hidden.is_empty();
        match met {
            Met::Goes(place) => Found::after(place),
            Met::Dropped { place, gone } => Found {
                hidden: hides.then(|| self.now.hidden.moved_up(gone)),
                ..Found::after(place)
            },
            Met::Perhaps { place, gone } => Found {
                hidden: hides.then(|| self.now.hidden.moved_up(gone)),
                ..Found::after(place).with(gap(GapCause::Unexplained, from, at))
            },
            Met::Begins => Found::screen_alone(),
            Met::Redrawn(lines) => Found {
                hidden: self.hidden_in(marks),
                ..Found::new(New::Lines(lines)).lost_since(from)
            },
            Met::Other => Found {
                hidden: self.hidden_in(marks),
                ..Found::after(TOP).lost_since(from)
            },
        }
    }

    /// While the known history is not there: behind a full-screen program, or
    /// cleared and perhaps about to be drawn again.
    fn locate_behind(
        &self,
        aside: &Aside,
        shown: &Shown,
        snapshot: &Snapshot,
        marks: &[u64],
        when: When,
    ) -> Found {
        if snapshot.base == 0 {
            return Found {
                aside: Some(aside.clone()),
                ..Found::after(TOP)
            };
        }
        let met = aside.end.meet(snapshot, marks, may_drop(snapshot));
        let same = matches!(met, Met::Goes(_) | Met::Dropped { .. });
        let begins = met == Met::Begins;
        let found = self.go_on(met, marks, aside.from, when.at);
        if begins {
            let aside = Aside {
                cleared: true,
                ..aside.clone()
            };
            Found {
                aside: Some(aside),
                ..found
            }
        } else if !same && aside.to >= shown.at {
            found.lost_since(aside.from)
        } else if !same {
            // Of the time between them, the other screen is recorded.
            Found {
                gap: aside.unsaid(),
                ..found.lost_since(shown.at)
            }
        } else if shown.ran || when.reads > 1 {
            // The other screen may have shown more after the last look at it.
            found.lost_since(shown.at)
        } else {
            found
        }
    }

    /// After an interruption, or at the start.
    fn locate_again(&self, snapshot: &Snapshot, marks: &[u64], when: When) -> Found {
        let before = self.before.unwrap_or(Before {
            cause: GapCause::Unexplained,
            since: self.born,
            again: true,
        });
        let unknown = gap(before.cause, before.since, when.at);
        if let Some(public) = &self.excluded {
            // Nothing is looked for: what is there now was shown while the
            // owner excluded the pane.
            let veils = snapshot.base == 0 && !when.ordinary;
            return Found {
                hidden: Some(Hidden::all(snapshot, marks, public, &self.now.hidden)),
                veiled: veils.then(|| Arc::new(public.clone())),
                ..Found::screen_alone().with(unknown)
            };
        }
        if let Some(aside) = self.now.aside.as_ref().filter(|_| snapshot.base > 0) {
            // The other screen is gone as well, and what it showed last with it.
            let from = aside.from.min(unknown.from);
            let met = aside.end.meet(snapshot, marks, true);
            let found = self.go_on(met, marks, from, when.at);
            return found.with(Gap { from, ..unknown });
        }
        if self.end.is_empty() {
            if let Some(hidden) = self.unveiled(snapshot, marks, when) {
                return Found {
                    hidden: Some(hidden),
                    ..Found::screen_alone().with(unknown)
                };
            }
            // What stands behind another screen still does.
            return Found {
                aside: self.now.aside.clone().filter(|_| snapshot.base == 0),
                veiled: self.now.veiled.clone(),
                hidden: self.hidden_in(marks).filter(|_| snapshot.base > 0),
                ..Found::after(TOP).with(unknown)
            };
        }
        if let End::Remembered(rows) = &*self.end
            && (self.sealed || !self.now.hidden.is_empty())
        {
            return self.locate_sealed(rows, snapshot, marks, when, unknown);
        }
        let met = self.end.meet(snapshot, marks, true);
        let goes = matches!(met, Met::Goes(_) | Met::Dropped { .. });
        if snapshot.base == 0 && !goes {
            // It may stand behind a full-screen program.
            let aside = self.now.aside.clone().unwrap_or(Aside {
                end: Arc::clone(&self.end),
                screen: Arc::default(),
                from: before.since,
                to: when.at,
                cleared: false,
                // It is in the gap of the interruption.
                said: true,
            });
            let place = match met {
                Met::Perhaps { place, .. } => place,
                _ => TOP,
            };
            return Found {
                aside: Some(aside),
                ..Found::after(place).with(unknown)
            };
        }
        let proven = goes && self.end.is_proof();
        let lines = proven.then_some(0);
        let found = self.go_on(met, marks, before.since, when.at);
        found.with(Gap { lines, ..unknown })
    }

    /// Takes up a recording with hidden lines that are still there. Everything
    /// before the part that agrees stays out of it.
    fn locate_sealed(
        &self,
        rows: &[String],
        snapshot: &Snapshot,
        marks: &[u64],
        when: When,
        unknown: Gap,
    ) -> Found {
        let joint = recover::join(rows, snapshot);
        let hidden = self.now.hidden.found_in(marks);
        if self.sealed && !joint.alone {
            // Nothing tells the hidden lines from the others.
            let veils = snapshot.base == 0 && !when.ordinary;
            return Found {
                hidden: Some(Hidden::all(
                    snapshot,
                    marks,
                    &HashSet::new(),
                    &self.now.hidden,
                )),
                veiled: veils.then(Arc::default),
                ..Found::screen_alone().with(unknown)
            };
        }
        let count = if self.sealed { joint.from } else { 0 };
        let lines = joint.proven.then_some(0);
        Found {
            hidden: Some(hidden.and_first(count, marks)),
            ..Found::after(joint.place).with(Gap { lines, ..unknown })
        }
    }
}
