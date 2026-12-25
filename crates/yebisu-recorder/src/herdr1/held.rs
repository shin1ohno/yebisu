//! One pane that is being recorded, and what is known about it.

use super::{
    api::{PaneInfo, Program},
    pane::{Before, Pane, Step, told},
    read::Columns,
    tape::Tape,
};
use crate::{capture::Known, core::hearing::allow};
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};
use yebisu_recall::model::{Event, Foreground, GapCause, Moment, Origin, Record, TerminalUid};

/// Said once in every record: what this kind of recording cannot hold.
const LIMITS: &str = "no exit codes; what a program writes over or clears between two looks \
                      is not kept, and is a gap of its own unless the pane looks as if there \
                      were only more lines since, or fewer than four rows changed; output \
                      after the last look at a pane that ended is unverified; popups are not \
                      recorded";

/// Looks without a change after which a pane is looked at half as often, and
/// a quarter as often.
const QUIET: [u32; 2] = [8, 40];
/// An event is recorded after the look that found it began, by the time the
/// server took to answer, in milliseconds. What was shown in between is not in
/// the recording.
const LATE: u64 = 4_000;
/// How long a pane is left alone when its events are not kept.
const REFUSED_FOR: Duration = Duration::from_secs(5);

pub struct Held {
    pub uid: TerminalUid,
    pub record: Record,
    pub pane: Pane,
    pub columns: Columns,
    /// The process that owns the pane; it outlives a handoff of the server.
    pub shell: Option<u32>,
    /// The owner excluded it: nothing of it is read.
    pub paused: bool,
    /// Its title when an exclusion ended: it was set where nothing is kept.
    pub hushed: Option<String>,
    /// What its agent says first after an exclusion is about the time before.
    pub hush: bool,
    /// Its record is in the recording as it is here.
    pub told: bool,
    pub revision: Option<u64>,
    /// The revision was still the same at this moment. A pane's id is used
    /// again after a restart, so it counts once a list says whose it is.
    pub still: Option<Moment>,
    /// A row the pane has, for asking its revision.
    pub row: u64,
    pub due: Instant,
    pub title: Option<String>,
    pub foreground: Option<Foreground>,
    /// Asks for the foreground program again from here on.
    pub program_due: Instant,
    /// The recording has begun.
    begun: bool,
    /// When an exclusion began that is not in the recording yet.
    unsaid: Option<Moment>,
    /// The sink refused an event; the others wait until then.
    refused: Option<Instant>,
    /// The moment of the last event the sink took.
    kept: Moment,
    /// Until when it is heard, as the sink knows it.
    vouched: Moment,
    /// How often the clock had stepped back when the last event was written.
    steps: u64,
    quiet: u32,
    failures: u32,
    last: Option<PaneInfo>,
}

impl Held {
    pub fn new(uid: TerminalUid, record: Record, pane: Pane, now: Instant) -> Self {
        Self {
            uid,
            record,
            pane,
            columns: Columns::default(),
            shell: None,
            paused: false,
            hushed: None,
            hush: false,
            told: false,
            revision: None,
            still: None,
            row: 0,
            due: now,
            title: None,
            foreground: None,
            program_due: now,
            begun: false,
            unsaid: None,
            refused: None,
            kept: Moment(0),
            vouched: Moment(0),
            steps: 0,
            quiet: 0,
            failures: 0,
            last: None,
        }
    }

    /// Writes one event. The first one that is not kept ends the recording for
    /// a while; it goes on with a gap.
    pub fn write(&mut self, tape: &mut Tape, at: Moment, event: Event) -> bool {
        if self.refused.is_some() {
            return false;
        }
        let (steps, wall) = tape.steps();
        let mut kept = true;
        if self.steps != steps {
            self.steps = steps;
            kept = tape.write(self.uid, at, Event::Clock(wall));
        }
        kept = kept && tape.write(self.uid, at, event);
        if kept {
            self.kept = self.kept.max(at);
        } else {
            let again = Instant::now() + REFUSED_FOR;
            self.refused = Some(again);
            (self.due, self.program_due) = (again, again);
            // Names and titles are said again too.
            (self.title, self.foreground, self.revision) = (None, None, None);
            self.told = false;
        }
        kept
    }

    /// Writes what a look found. It counts once all of it is recorded: what is
    /// not is found again by the next look.
    pub fn take(&mut self, tape: &mut Tape, at: Moment, step: Step) -> bool {
        let kept = step
            .events
            .into_iter()
            .all(|event| self.write(tape, at, event));
        if kept {
            self.pane.keep(step.next);
        }
        kept
    }

    /// Tells the sink until when the pane was heard, about once in a second.
    pub fn vouch(&mut self, tape: &mut Tape) {
        const STEP: u64 = 1_000;
        let at = tape.now();
        if let Some(step) = self.pane.say_aside(at).filter(|_| self.is_open()) {
            self.take(tape, at, step);
        }
        let until = self.pane.heard().filter(|_| self.begun && self.is_open());
        if let Some(until) = until.map(allow)
            && until.since(self.vouched) >= STEP
        {
            self.vouched = until;
            tape.heard(self.uid, until);
        }
    }

    /// Takes the pane up again when the pause after a refusal is over.
    pub fn take_up(&mut self, tape: &mut Tape, now: Instant) {
        if self.refused.is_none_or(|again| now < again) {
            return;
        }
        // The sink may have lost events that it took before this one.
        let Ok(known) = tape.known(self.uid) else {
            self.refused = Some(now + REFUSED_FOR);
            return;
        };
        self.refused = None;
        (self.due, self.program_due) = (now, now);
        if self.pane.is_excluded() {
            if let Some(known) = known.filter(|known| known.last.at < self.kept) {
                self.pane.lost_since(read_until(known.last.at));
                self.unsaid.get_or_insert(self.kept);
            }
            self.say_pause(tape);
            return;
        }
        match known {
            Some(known) if known.last.at < self.kept => {
                let before = Before {
                    cause: GapCause::StorageFull,
                    since: read_until(known.last.at),
                    again: true,
                };
                self.pane.take_up(before, known.tail);
            }
            _ if self.begun => self.pane.interrupted(GapCause::StorageFull),
            _ => self.pane.never_kept(),
        }
    }

    /// The owner excludes the pane from `at` on.
    pub fn pause(&mut self, tape: &mut Tape, at: Moment) {
        self.pane.exclude();
        // Its history may be a shorter one when it is read again.
        (self.revision, self.still, self.row) = (None, None, 0);
        (self.paused, self.unsaid) = (true, Some(at));
        self.say_pause(tape);
    }

    /// The exclusion is over. `title` is from that time, and so is what the
    /// agent said last: they follow when they change.
    pub fn resume(&mut self, title: Option<String>) {
        (self.paused, self.unsaid) = (false, None);
        (self.hushed, self.title, self.hush) = (title, None, true);
    }

    /// Says that an exclusion began, and what was not read before it.
    fn say_pause(&mut self, tape: &mut Tape) {
        let Some(from) = self.unsaid.filter(|_| self.begun) else {
            return;
        };
        let at = tape.now();
        let mut events = self.pane.unread(from);
        events.push(Event::Paused);
        if events.into_iter().all(|event| self.write(tape, at, event)) {
            self.pane.said_until(from);
            self.unsaid = None;
        }
    }

    /// Ends the pause after a refusal early.
    #[cfg(test)]
    pub fn reopen(&mut self) {
        self.refused = self.refused.map(|_| Instant::now());
    }

    /// Writes the record as it is now.
    pub fn tell(&mut self, tape: &mut Tape, at: Moment) -> bool {
        self.told = true;
        let record = Event::Record(Box::new(self.record.clone()));
        self.begun |= self.write(tape, at, record);
        self.told
    }

    /// The last events of a pane that is gone. They are tried even if the
    /// ones before were refused.
    pub fn close(mut self, tape: &mut Tape, cause: GapCause, reason: &str) {
        if !self.begun {
            return;
        }
        self.refused = None;
        let at = tape.now();
        let ended = Event::Ended {
            code: None,
            signal: None,
            reason: reason.to_owned(),
        };
        self.say_pause(tape);
        let gaps = if self.paused {
            Vec::new()
        } else {
            self.pane.close(cause, at)
        };
        let kept = gaps
            .into_iter()
            .map(Event::Gap)
            .chain([ended])
            .all(|event| self.write(tape, at, event));
        // Without its end the recording stays open, and the next run of the
        // recorder finds a terminal that is not there any more.
        if kept {
            tape.ended(self.uid);
        }
    }

    /// The recorder stops, the pane goes on. `since`: when that was decided.
    pub fn part(&mut self, tape: &mut Tape, cause: GapCause, since: Moment) {
        if self.paused || !self.begun {
            self.refused = None;
            self.say_pause(tape);
            return;
        }
        let at = tape.now();
        // What the sink refused is not in the recording, and the next run
        // starts from its last event.
        let read = self.pane.read_at().filter(|_| self.refused.is_none());
        let (events, until) = match read.filter(|_| self.pane.is_read(since)) {
            Some(read) => (self.pane.part(), allow(read)),
            // What was not read is declared up to now.
            None => (told(self.pane.close(cause, at)), at),
        };
        self.refused = None;
        if events.into_iter().all(|event| self.write(tape, at, event)) {
            tape.heard(self.uid, until);
        }
    }

    /// Whether events may be written.
    pub fn is_open(&self) -> bool {
        self.refused.is_none() && !self.paused
    }

    pub fn pane_id(&self) -> &str {
        &self.record.address
    }

    /// Plans the next look after one that found nothing new.
    pub fn stood_still(&mut self, now: Instant, interval: Duration) {
        self.failures = 0;
        self.quiet = self.quiet.saturating_add(1);
        let pause = match self.quiet {
            quiet if quiet < QUIET[0] => 1,
            quiet if quiet < QUIET[1] => 2,
            _ => 4,
        };
        self.due = now + interval * pause;
    }

    pub fn moved(&mut self, now: Instant, interval: Duration) {
        (self.quiet, self.failures) = (0, 0);
        self.due = now + interval;
    }

    /// A pane that cannot be read is asked less and less often: the server
    /// writes every refusal to its log.
    pub fn failed(&mut self, now: Instant, interval: Duration) {
        self.failures = (self.failures + 1).min(8);
        self.revision = None;
        self.due = now + interval * (1 << self.failures);
    }

    /// Whether the list shows something a look at the pane should follow.
    pub fn stirred(&mut self, info: &PaneInfo) -> bool {
        let stirred = self.last.as_ref().is_some_and(|last| {
            (last.scroll, &last.terminal_title_stripped, &last.title)
                != (info.scroll, &info.terminal_title_stripped, &info.title)
        });
        // A window scrolled to older rows shows nothing new, but what was read
        // while it moved may be wrong.
        let window = |info: &PaneInfo| info.scroll.map(|scroll| scroll.offset_from_bottom);
        if self
            .last
            .as_ref()
            .is_some_and(|last| window(last) != window(info))
        {
            self.revision = None;
        }
        self.last = Some(info.clone());
        stirred
    }
}

/// The record of a pane as the list shows it.
pub fn record(
    server: &str,
    info: &PaneInfo,
    workspaces: &BTreeMap<String, String>,
    created: Moment,
) -> Record {
    let workspace = workspaces
        .get(&info.workspace_id)
        .filter(|name| !name.is_empty());
    let mut labels = BTreeMap::new();
    let mut label = |name: &str, value: Option<&String>| {
        if let Some(value) = value.filter(|value| !value.is_empty()) {
            labels.insert(name.to_owned(), value.clone());
        }
    };
    label("agent", info.agent.as_ref());
    if let Some(session) = &info.agent_session {
        label("agent_session", Some(&session.value));
        label("agent_session_kind", Some(&session.kind));
    }
    label("workspace", Some(&info.workspace_id));
    label("tab", Some(&info.tab_id));
    label("herdr1.terminal", Some(&info.terminal_id));
    label("herdr1.limits", Some(&LIMITS.to_owned()));
    Record {
        origin: Origin::Herdr1,
        session: workspace.unwrap_or(&info.workspace_id).clone(),
        core: server.to_owned(),
        address: info.pane_id.clone(),
        created,
        name: info.label.clone(),
        cwd: info.cwd.clone().unwrap_or_default(),
        labels,
        ..Record::default()
    }
}

/// The program that has the terminal, or the one that started last.
pub fn foreground(program: &Program) -> Option<Foreground> {
    let group = program.foreground_process_group_id;
    let processes = &program.foreground_processes;
    let process = processes
        .iter()
        .find(|process| Some(process.pid) == group)
        .or(processes.last())?;
    Some(Foreground {
        name: process.name.clone(),
        argv: process.argv.clone().unwrap_or_default(),
        cwd: process.cwd.clone().unwrap_or_default(),
    })
}

/// Until when a pane was surely read of which an earlier run left this.
pub fn known_until(known: &Known) -> Moment {
    let last = known.last.at;
    if known.at > last {
        known.at
    } else {
        known.at.min(read_until(last))
    }
}

/// The same for one of which nothing is known but that its last event is from
/// `last`.
pub fn read_until(last: Moment) -> Moment {
    Moment(last.0.saturating_sub(LATE))
}

/// When a terminal was made: its id starts with the microseconds since 1970
/// in hexadecimal, followed by a counter.
pub fn created(terminal_id: &str, now: Moment) -> Option<Moment> {
    let digits = terminal_id.strip_prefix("term_")?.get(..13)?;
    let micros = u64::from_str_radix(digits, 16).ok()?;
    let at = Moment(micros / 1000);
    // Later than Herdr itself, and not in the future.
    let sane = at > Moment(1_700_000_000_000) && at <= now.plus(60_000);
    sane.then_some(at)
}

#[cfg(test)]
#[path = "held_tests.rs"]
mod tests;
