//! What the app finds out alone by reading its own session back: under which
//! conditions each gesture ran, whether the record is whole, which hosts took
//! part, and whether every item got its result.
//!
//! The app reads the files and runs these; nothing here looks at a screen or at
//! what yebisu believes now. The catalog names them like any other check of the
//! app, with the items they are about:
//! `{"do":"auto","name":"kind:dc-linkhold/D1.,dc-linkhold/D2."}`.
//!
//! Every check says what it found. What nobody did yet, or the record does not
//! say, is open: no failure, and never a pass.
use crate::{
    catalog::{Catalog, Gesture, Source},
    event::{Event, Header, Stamped},
    result::{Kept, Status},
};

mod arranged;
mod away;
mod delays;
mod hosts;
mod kept;
mod key_row;
mod results;
mod rows;
mod runs;
pub mod scope;
mod told;

/// A session as its files tell it.
#[derive(Clone, Copy)]
pub struct Files<'a> {
    pub catalog: &'a Catalog,
    pub events: &'a [Stamped],
    /// `results.json`; missing while there is none.
    pub results: Option<&'a Kept>,
    /// The gesture that asks. It has no result of its own yet.
    pub gesture: &'a str,
}

/// What a check of the app alone found, with what it measured.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Finding {
    Good(String),
    Bad(String),
    /// There was nothing to judge.
    Open(String),
}

/// A value, or why there is none.
pub(crate) type Found = Result<String, Finding>;

impl Finding {
    pub(crate) fn of(found: Found) -> Self {
        found.map_or_else(|why| why, Self::Good)
    }
    pub fn is_good(&self) -> bool {
        matches!(self, Self::Good(_))
    }
    pub fn text(&self) -> &str {
        match self {
            Self::Good(text) | Self::Bad(text) | Self::Open(text) => text,
        }
    }
}

pub(crate) fn bad<T>(why: impl Into<String>) -> Result<T, Finding> {
    Err(Finding::Bad(why.into()))
}

pub(crate) fn open<T>(why: impl Into<String>) -> Result<T, Finding> {
    Err(Finding::Open(why.into()))
}

/// How a check reads what is behind its colon.
type Judge = fn(&Files<'_>, &str) -> Finding;
/// Whether it can read that at all.
type Reads = fn(&str) -> bool;

/// Every check of this module. What it is given, and what each item it settles
/// wants, is in docs/device-session.md.
#[rustfmt::skip]
const CHECKS: &[(&str, Judge, Reads)] = &[
    // keep-sorted start
    ("arranged", arranged::judge, arranged::reads),
    ("commit", |files, of| rows::each(files, of, rows::commit), items),
    ("composed", |files, of| rows::each(files, of, rows::composed), items),
    ("copies", |files, of| rows::each(files, of, told::copies), items),
    ("date", |files, of| rows::each(files, of, rows::date), items),
    ("delays", delays::judge, delays::reads),
    ("destinations", |files, of| rows::each(files, of, told::destinations), items),
    ("devices", |files, of| rows::each(files, of, told::devices), items),
    ("empty_start", |files, of| rows::each(files, of, rows::empty_start), items),
    ("facts", told::facts, told::reads),
    ("first_screen", told::first_screen, told::is_launch),
    ("herdr2", |files, of| rows::each(files, of, rows::herdr2), items),
    ("hold_kind", |files, of| rows::each(files, of, rows::hold_kind), items),
    ("hold_size", |files, of| rows::each(files, of, rows::hold_size), items),
    ("host_hello", hosts::hello, hosts::is_name),
    ("host_prefix", hosts::prefix, hosts::is_prefix),
    ("host_search", hosts::search, hosts::is_name),
    ("image_read", runs::image_read, runs::is_size),
    ("image_sent", runs::image_sent, runs::is_size),
    ("kept", kept::judge, kept::reads),
    ("key_row", key_row::judge, key_row::reads),
    ("keyboard", |files, of| rows::each(files, of, rows::keyboard), items),
    ("kind", |files, of| rows::each(files, of, rows::kind), items),
    ("language", |files, of| rows::each(files, of, rows::language), items),
    ("model", |files, of| rows::each(files, of, rows::model), items),
    ("only_practice", hosts::only_practice, items),
    ("only_prepared", hosts::only_prepared, items),
    ("prefix", |files, of| rows::each(files, of, rows::prefix), items),
    ("protocol", |files, of| rows::each(files, of, rows::protocol), items),
    ("quiet", runs::quiet, runs::are_hosts),
    ("receipts", |files, of| rows::each(files, of, rows::receipts), items),
    ("report_all", |files, of| rows::each(files, of, rows::report_all), items),
    ("reports_follow", runs::reports, runs::is_host),
    ("reports_on", |files, of| rows::each(files, of, rows::reports_on), items),
    ("restored", |files, of| rows::each(files, of, rows::restored), items),
    ("results_complete", results::complete, scope::knows),
    ("results_decided", results::decided, scope::knows),
    ("sdk", |files, of| rows::each(files, of, rows::sdk), items),
    ("settings", |files, of| rows::each(files, of, rows::settings), items),
    ("settings_state", rows::settings_state, items),
    ("started", rows::started, items),
    ("system", |files, of| rows::each(files, of, rows::system), items),
    ("trip_kind", |files, of| away::judge(files, of, away::kind), items),
    ("trip_links", |files, of| away::judge(files, of, away::links), items),
    ("trip_log", |files, of| away::judge(files, of, away::log), items),
    ("trip_phases", |files, of| away::judge(files, of, away::phases), items),
    ("trip_policy", |files, of| away::judge(files, of, away::policy), items),
    ("trip_times", away::times, items),
    ("whole_to", |files, of| rows::each(files, of, rows::whole_to), items),
    // keep-sorted end
];

fn find(name: &str) -> Option<(Judge, Reads, &str)> {
    let (kind, of) = name.split_once(':')?;
    let (_, judge, reads) = CHECKS.iter().find(|(named, ..)| *named == kind)?;
    Some((*judge, *reads, of))
}

/// Whether `name` is a check of this module; the error says what is wrong with
/// what it is given.
pub fn knows(name: &str) -> Option<Result<(), String>> {
    let (_, reads, of) = find(name)?;
    Some(if reads(of) {
        Ok(())
    } else {
        Err(format!("{name} is about nothing"))
    })
}

/// Runs the check `name`, if it is one of this module.
pub fn review(name: &str, files: &Files<'_>) -> Option<Finding> {
    let (judge, _, of) = find(name)?;
    Some(judge(files, of))
}

/// The marker lines that the check `name` looks for, which the recorder has to
/// read on the terminal.
pub fn marks(name: &str) -> Vec<String> {
    match name.split_once(':') {
        Some(("arranged", of)) => arranged::marks(of),
        _ => Vec::new(),
    }
}

/// How the sidebar words the state of an agent (docs/device-check.md, P6), in
/// small letters.
pub(crate) fn worded(state: &str) -> &str {
    match state {
        "blocked" => "needs you",
        state => state,
    }
}

/// Items by prefixes: one that ends like a group (`dc-p4/`, `dc-p4/4.`) stands
/// for all in it, any other for itself.
fn items(of: &str) -> bool {
    !of.is_empty() && of.split(',').all(|one| one.contains('/'))
}

/// Whether `item` is one that `of` names.
pub(crate) fn names(of: &str, item: &str) -> bool {
    of.split(',')
        .any(|one| item == one || one.ends_with(['.', '-', '/']) && item.starts_with(one))
}

/// What the process that recorded the last of `events` recorded. What one before it
/// had painted or counted is gone.
pub(crate) fn of_one_process(events: &[Stamped]) -> &[Stamped] {
    let launched = events
        .iter()
        .rposition(|event| matches!(event.event, Event::Launch { .. }));
    &events[launched.unwrap_or(0)..]
}

/// One attempt of a gesture in the record.
pub(crate) struct Attempt<'a> {
    pub(crate) gesture: &'a Gesture,
    pub(crate) number: u32,
    /// From the moment the app began to arrange it.
    pub(crate) all: &'a [Stamped],
    /// From the owner's turn on.
    pub(crate) turn: &'a [Stamped],
    /// The whole record before the owner's turn.
    pub(crate) before: &'a [Stamped],
    pub(crate) header: Option<&'a Header>,
}

impl Attempt<'_> {
    pub(crate) fn name(&self) -> String {
        if self.number == 1 {
            self.gesture.id.clone()
        } else {
            format!("{} #{}", self.gesture.id, self.number)
        }
    }
}

impl<'a> Files<'a> {
    /// Every attempt of the record, in order.
    pub(crate) fn attempts(&self) -> Vec<Attempt<'a>> {
        let mut begun: Vec<(&'a str, u32, usize, usize)> = Vec::new();
        for (index, stamped) in self.events.iter().enumerate() {
            if let Event::Gesture { id, attempt } = &stamped.event {
                match begun.last_mut() {
                    // The turn begins, or the gesture was set up.
                    Some((last, number, _, turn)) if last == id && number == attempt => {
                        *turn = index;
                    }
                    _ => begun.push((id, *attempt, index, index)),
                }
            }
        }
        let ends = begun.iter().skip(1).map(|(.., from, _)| *from);
        let ends: Vec<usize> = ends.chain([self.events.len()]).collect();
        begun
            .into_iter()
            .zip(ends)
            .filter_map(|((id, number, from, turn), end)| {
                let events: &'a [Stamped] = self.events;
                let running = &events[turn..end];
                Some(Attempt {
                    gesture: self.catalog.gestures.iter().find(|g| g.id == id)?,
                    number,
                    all: &events[from..end],
                    turn: running,
                    before: &events[..turn],
                    header: running.iter().find_map(|event| match &event.event {
                        Event::Header(header) => Some(&**header),
                        _ => None,
                    }),
                })
            })
            .collect()
    }

    /// Whether an attempt came to a result about something that was seen. One
    /// that the owner could not do, or gave up, shows nothing.
    fn came_to_something(&self, attempt: &Attempt<'_>) -> bool {
        let claims = self.results.iter().flat_map(|results| &results.claims);
        let mut mine = claims
            .filter(|claim| claim.gesture == attempt.gesture.id && claim.attempt == attempt.number);
        mine.any(|claim| matches!(claim.status, Status::Pass | Status::Fail))
    }

    /// The attempts of the hand or the eye that settled something about the items
    /// `of`, or why there is nothing to look at. What the app does alone is no
    /// run of a step.
    pub(crate) fn about(&self, of: &str) -> Result<Vec<Attempt<'a>>, Finding> {
        let asks = |gesture: &Gesture| {
            gesture.id != self.gesture
                && gesture.claims.iter().any(|claim| {
                    claim.source != Source::Auto && claim.items.iter().any(|item| names(of, item))
                })
        };
        let gestures = self.catalog.gestures.iter().filter(|g| asks(g)).count();
        if gestures == 0 {
            return open(format!("no gesture asks for {of} yet"));
        }
        let mut found = self.attempts();
        found.retain(|attempt| asks(attempt.gesture) && self.came_to_something(attempt));
        if found.is_empty() {
            return open(format!("none of {gestures} gestures about {of} was done"));
        }
        Ok(found)
    }
}
