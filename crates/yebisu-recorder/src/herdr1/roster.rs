//! Which terminals there are: new ones, moved ones, ones that a restarted
//! server took over, and ones that ended.

use super::{
    api::PaneInfo,
    error::Result,
    held::{self, Held},
    pane::{Before, Pane, SURELY_KEPT},
    session::{Change, Changed, Session},
};
use std::{
    collections::BTreeSet,
    time::{Duration, Instant},
};
use yebisu_recall::model::{Event, GapCause, Moment, TerminalUid};

/// How often the names of workspaces are asked for.
const NAMES_EVERY: Duration = Duration::from_secs(30);
/// Columns assumed for that before the width is known.
const WIDE: u64 = 250;
/// Terminals remembered after their end.
const PAST: usize = 1024;

impl Session {
    /// Brings the panes held in line with the panes there are.
    pub(super) fn reconcile(
        &mut self,
        list: &[PaneInfo],
        listed: Moment,
        changed: &mut Changed,
    ) -> Result<()> {
        let unknown = list
            .iter()
            .any(|info| !self.workspaces.contains_key(&info.workspace_id));
        if unknown || Instant::now() >= self.names_due {
            let mut names = self.api.workspaces()?;
            // One that is closed already is only known from the word of its
            // birth, which may have come just now.
            self.is_stirred();
            for info in list.iter().chain(&self.born) {
                if let Some((id, name)) = self.workspaces.remove_entry(&info.workspace_id) {
                    names.entry(id).or_insert(name);
                }
            }
            self.workspaces = names;
            self.names_due = Instant::now() + NAMES_EVERY;
        }
        let alive: BTreeSet<&str> = list.iter().map(|info| info.terminal_id.as_str()).collect();
        for info in list {
            if !self.panes.contains_key(&info.terminal_id) {
                self.arrived(info, &alive, listed)?;
            }
            self.confirm(info, changed);
            self.refresh(info, changed)?;
        }
        for born in std::mem::take(&mut self.born) {
            let known = alive.contains(born.terminal_id.as_str())
                || self.panes.contains_key(&born.terminal_id)
                || self.past.contains(&born.terminal_id);
            if !known {
                self.missed(&born, listed);
            }
        }
        let gone: Vec<String> = self
            .panes
            .keys()
            .filter(|terminal| !alive.contains(terminal.as_str()))
            .cloned()
            .collect();
        for terminal in gone {
            changed.remove(&terminal);
            self.end(&terminal, "closed", GapCause::FellBehind);
        }
        self.listed = Some(listed);
        Ok(())
    }

    /// A terminal that was not there before.
    fn arrived(&mut self, info: &PaneInfo, alive: &BTreeSet<&str>, listed: Moment) -> Result<()> {
        let shell = match self.api.program(&info.pane_id) {
            Ok(program) => program.shell_pid,
            Err(error) if error.is_link() => return Err(error),
            Err(_) => None,
        };
        // Another terminal in the same place with the same process: the server
        // handed its programs over to a new one, with only the end of their
        // history.
        let before = self
            .panes
            .iter()
            .find(|(terminal, held)| {
                !alive.contains(terminal.as_str())
                    && held.pane_id() == info.pane_id
                    && shell.is_some()
                    && held.shell == shell
            })
            .map(|(terminal, _)| terminal.clone());
        if let Some(mut held) = before.and_then(|before| self.panes.remove(&before)) {
            held.pane.interrupted(GapCause::CoreRestarted);
            (held.revision, held.row, held.due) = (None, 0, Instant::now());
            self.agents.restart();
            self.panes.insert(info.terminal_id.clone(), held);
            return Ok(());
        }
        if let Some(mut held) = self.admit(info, listed) {
            held.shell = shell;
            let at = self.tape.now();
            if held.paused || held.tell(&mut self.tape, at) {
                self.panes.insert(info.terminal_id.clone(), held);
            }
        }
        Ok(())
    }

    /// What a new terminal is recorded as. `None` when the store cannot say
    /// what it has of it; it is asked again.
    fn admit(&mut self, info: &PaneInfo, listed: Moment) -> Option<Held> {
        let created = held::created(&info.terminal_id, listed);
        let since = created.unwrap_or(listed);
        let (uid, known) = self.identify(info, created.unwrap_or_default()).ok()?;
        let pane = if let Some(known) = known {
            let before = Before {
                cause: GapCause::RecorderDown,
                since: held::read_until(known.at.max(known.last.at)).max(since),
                again: true,
            };
            Pane::found(before, known.tail)
        } else if self.listed.is_some_and(|listed| since >= listed) && surely_kept(info) {
            Pane::new(since)
        } else {
            let before = Before {
                cause: GapCause::BeforeRecording,
                since,
                again: false,
            };
            Pane::found(before, Vec::new())
        };
        let record = held::record(&self.name, info, &self.workspaces, since);
        let paused = !(self.wanted)(&record);
        let mut held = Held::new(uid, record, pane, Instant::now());
        held.paused = paused;
        if paused {
            held.pane.exclude();
        }
        Some(held)
    }

    /// A pane that came and went between two lists: that it was there is all
    /// that can be said.
    fn missed(&mut self, info: &PaneInfo, listed: Moment) {
        let Some(mut held) = self.admit(info, listed) else {
            return;
        };
        self.forget(&info.terminal_id);
        let at = self.tape.now();
        if !held.paused && held.tell(&mut self.tape, at) {
            held.close(&mut self.tape, GapCause::FellBehind, "closed");
        }
    }

    /// Remembers that a terminal is over.
    fn forget(&mut self, terminal: &str) {
        self.agents.forget(terminal);
        self.past.push_back(terminal.to_owned());
        if self.past.len() > PAST {
            self.past.pop_front();
        }
    }

    /// The pane whose revision had not changed is still the same terminal.
    fn confirm(&mut self, info: &PaneInfo, changed: &mut Changed) {
        let Some(held) = self.panes.get_mut(&info.terminal_id) else {
            return;
        };
        let Some(asked) = held.still.take() else {
            return;
        };
        if held.pane_id() != info.pane_id || !held.is_open() {
            return;
        }
        held.pane.unchanged(asked);
        if let Some(step) = held.pane.rest() {
            let at = self.tape.now();
            held.take(&mut self.tape, at, step);
        }
        if let (Some(revision), true) = (held.revision, held.pane.is_in_doubt()) {
            let change = Change {
                asked,
                revision,
                still: true,
            };
            changed.entry(info.terminal_id.clone()).or_insert(change);
        }
    }

    /// The identity a terminal is recorded under. Ids of panes are used again
    /// after a restart, ids of terminals never. A recording that was ended is
    /// not opened again: a terminal that turns out to live after all, because
    /// its server only seemed gone, continues under the next identity.
    fn identify(
        &mut self,
        info: &PaneInfo,
        created: Moment,
    ) -> crate::Result<(TerminalUid, Option<crate::capture::Known>)> {
        let mut turn = 0;
        loop {
            let uid =
                TerminalUid::new(self.host, &self.name, &info.terminal_id, created.plus(turn));
            match self.tape.known(uid)? {
                Some(known) if known.ended && turn < 16 => turn += 1,
                known => return Ok((uid, known)),
            }
        }
    }

    /// Names, titles and places of a pane, and a look at it when it is new.
    fn refresh(&mut self, info: &PaneInfo, changed: &mut Changed) -> Result<()> {
        let Some(held) = self.panes.get_mut(&info.terminal_id) else {
            return Ok(());
        };
        let record = held::record(&self.name, info, &self.workspaces, held.record.created);
        let open = held.is_open();
        if held.record != record || (open && !held.told) {
            self.renamed(info, record);
        }
        let Some(held) = self.panes.get_mut(&info.terminal_id) else {
            return Ok(());
        };
        if !held.is_open() {
            return Ok(());
        }
        let title = title_of(info);
        if held.hushed.as_ref() != title {
            held.hushed = None;
        }
        if held.hushed.is_none() && held.title.as_ref() != title {
            held.title = title.cloned();
            let at = self.tape.now();
            let title = Event::Title(title.cloned().unwrap_or_default());
            if !held.write(&mut self.tape, at, title) {
                return Ok(());
            }
        }
        if held.stirred(info) {
            held.due = Instant::now();
        }
        if held.revision.is_none() && !changed.contains_key(&info.terminal_id) {
            let asked = self.tape.now();
            let reply = self.api.ask_revision(&info.pane_id, held.row)?;
            match self.api.revision(reply) {
                Ok(revision) => {
                    let change = Change {
                        asked,
                        revision,
                        still: false,
                    };
                    changed.insert(info.terminal_id.clone(), change);
                }
                Err(error) if error.is_link() => return Err(error),
                // A pane that is gone is not in the next list.
                Err(_) => {}
            }
        }
        Ok(())
    }

    /// The record of a pane changed, and with it perhaps whether the owner
    /// wants it recorded.
    fn renamed(&mut self, info: &PaneInfo, record: yebisu_recall::model::Record) {
        let Some(held) = self.panes.get_mut(&info.terminal_id) else {
            return;
        };
        let at = self.tape.now();
        let wanted = (self.wanted)(&record);
        if !wanted && !held.paused {
            held.pause(&mut self.tape, at);
        }
        let resumes = wanted && held.paused;
        if resumes {
            held.resume(title_of(info).cloned());
        }
        (held.record, held.told) = (record, false);
        if held.is_open() && held.tell(&mut self.tape, at) && resumes {
            held.write(&mut self.tape, at, Event::Resumed);
        }
    }

    fn end(&mut self, terminal: &str, reason: &str, cause: GapCause) {
        self.forget(terminal);
        if let Some(held) = self.panes.remove(terminal) {
            held.close(&mut self.tape, cause, reason);
        }
    }

    pub(super) fn end_all(&mut self, reason: &str) {
        for terminal in self.panes.keys().cloned().collect::<Vec<_>>() {
            self.end(&terminal, reason, GapCause::CoreRestarted);
        }
        self.listed = None;
        self.agents.restart();
    }
}

fn title_of(info: &PaneInfo) -> Option<&String> {
    info.title
        .as_ref()
        .or(info.terminal_title_stripped.as_ref())
}

/// Whether a new pane's history is too short for Herdr to have dropped any.
fn surely_kept(info: &PaneInfo) -> bool {
    info.scroll
        .is_none_or(|scroll| scroll.max_offset_from_bottom.saturating_mul(8 * WIDE) < SURELY_KEPT)
}

#[cfg(test)]
#[path = "roster_tests.rs"]
mod tests;
