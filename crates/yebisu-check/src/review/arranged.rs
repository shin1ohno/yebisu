//! Whether what the app arranged for a part of the session is there: connected,
//! painted and receiving. `link=h1+frame=h1+tabs=h1:3` asks for each of these.
use super::{Attempt, Files, Finding, Found, bad, of_one_process, open, rows, worded};
use crate::event::{Event, LinkState, Stamped};
use std::collections::BTreeSet;

#[derive(Debug, PartialEq, Eq)]
enum Part<'a> {
    /// Connected, and not ended since the arranging began.
    Link(&'a str),
    /// Its terminal is the one painted last, from the connection it has now.
    Frame(&'a str),
    /// It received a request of the app: its receiving side writes.
    Receives(&'a str),
    /// Its row in the sidebar can be seen.
    Row(&'a str),
    /// So many of its tabs are painted, each with a name of its own.
    Tabs(&'a str, usize),
    /// This marker line was painted.
    Mark(&'a str),
    /// It did this on cue and did not fail.
    Did(&'a str, &'a str),
    /// The row of an agent, and the state it has to say.
    Agent(&'a str, &'a str, &'a str),
}

fn parse(of: &str) -> Option<Vec<Part<'_>>> {
    of.split('+')
        .map(|one| {
            let (what, which) = one.split_once('=')?;
            let host = |name: &str| rows::kind_of(name).is_some();
            Some(match what {
                "link" if host(which) => Part::Link(which),
                "frame" if host(which) => Part::Frame(which),
                "receives" if host(which) => Part::Receives(which),
                "row" if host(which) => Part::Row(which),
                "mark" if !which.is_empty() => Part::Mark(which),
                "tabs" => {
                    let (at, count) = which.split_once(':').filter(|(at, _)| host(at))?;
                    Part::Tabs(at, count.parse().ok().filter(|count| *count > 0)?)
                }
                "did" => {
                    let (at, did) = which.split_once(':').filter(|(at, _)| host(at))?;
                    Part::Did(at, did)
                }
                "agent" => {
                    let (at, rest) = which.split_once(':').filter(|(at, _)| host(at))?;
                    let (pane, state) = rest.split_once(':')?;
                    Part::Agent(at, pane, state)
                }
                _ => return None,
            })
        })
        .collect()
}

pub(super) fn reads(of: &str) -> bool {
    parse(of).is_some()
}

/// The marker lines that `of` asks for, which the recorder has to look for.
pub fn marks(of: &str) -> Vec<String> {
    let parts = parse(of).unwrap_or_default();
    let marks = parts.into_iter().filter_map(|part| match part {
        Part::Mark(mark) => Some(mark.to_owned()),
        _ => None,
    });
    marks.collect()
}

pub(super) fn judge(files: &Files<'_>, of: &str) -> Finding {
    let attempts = files.attempts();
    let running = attempts
        .iter()
        .rev()
        .find(|a| a.gesture.id == files.gesture);
    let (Some(running), Some(parts)) = (running, parse(of)) else {
        return Finding::Open("the gesture is not in the record yet".into());
    };
    let mut said = Vec::new();
    for part in &parts {
        match part.look(of_one_process(files.events), running) {
            Ok(found) => said.push(found),
            Err(why) => return why,
        }
    }
    Finding::Good(said.join("; "))
}

/// The last event that `pick` takes something from.
fn last<T>(events: &[Stamped], pick: impl Fn(&Event) -> Option<T>) -> Option<T> {
    events.iter().rev().find_map(|event| pick(&event.event))
}

fn link(events: &[Stamped], wanted: &str) -> Option<(LinkState, u64)> {
    last(events, |event| match event {
        Event::Link {
            host,
            state,
            generation,
        } if host == wanted => Some((*state, *generation)),
        _ => None,
    })
}

impl Part<'_> {
    fn look(&self, events: &[Stamped], running: &Attempt<'_>) -> Found {
        let all = running.all;
        match self {
            Self::Link(host) => match link(events, host) {
                Some((LinkState::Connected, generation)) => {
                    Ok(format!("{host} is connected (link {generation})"))
                }
                Some((state, _)) => bad(format!("{host} is {state:?}")),
                None => bad(format!("{host} was never connected")),
            },
            Self::Frame(wanted) => {
                let painted = last(events, |event| match event {
                    Event::Frame {
                        host,
                        generation,
                        kept,
                        columns,
                        rows,
                        ..
                    } => Some((host.clone(), *generation, *kept, *columns, *rows)),
                    _ => None,
                });
                let now = link(events, wanted).map(|(_, generation)| generation);
                match painted {
                    Some((host, generation, false, columns, rows))
                        if host == *wanted && Some(generation) == now =>
                    {
                        Ok(format!("{wanted} is painted, {columns} x {rows} cells"))
                    }
                    Some((host, ..)) if host != *wanted => bad(format!("{host} is on the screen")),
                    Some(_) => bad(format!("an old picture of {wanted} is on the screen")),
                    None => bad("no terminal was painted"),
                }
            }
            Self::Receives(wanted) => {
                let count = events
                    .iter()
                    .filter(|event| match &event.event {
                        Event::Request { host, .. } => host == wanted,
                        Event::Received { at, .. } => at.host == *wanted,
                        _ => false,
                    })
                    .count();
                if count == 0 {
                    return bad(format!("{wanted} received nothing"));
                }
                Ok(format!("{wanted} received {count} requests"))
            }
            Self::Row(wanted) => {
                let row = format!("row:{wanted}");
                let seen = last(events, |event| match event {
                    Event::Drawn { part, .. } if *part == row => Some(event.visible().is_some()),
                    _ => None,
                });
                match seen {
                    Some(true) => Ok(format!("{wanted} has a row")),
                    Some(false) => bad(format!("the row of {wanted} cannot be seen")),
                    None => bad(format!("{wanted} has no row")),
                }
            }
            Self::Tabs(wanted, count) => {
                let begins = format!("tab:{wanted}/");
                let (mut looked, mut names) = (BTreeSet::new(), BTreeSet::new());
                let mut painted = 0;
                for event in events.iter().rev() {
                    if let Event::Drawn {
                        part, text, rect, ..
                    } = &event.event
                        && part.starts_with(&begins)
                        && looked.insert(part.clone())
                        && rect.is_some()
                    {
                        painted += 1;
                        names.extend(text.clone());
                    }
                }
                if (painted, names.len()) != (*count, *count) {
                    return bad(format!(
                        "{painted} tabs with {} names, not {count}",
                        names.len()
                    ));
                }
                Ok(format!("{count} tabs with names of their own"))
            }
            Self::Mark(wanted) => {
                let painted = |event: &Stamped| {
                    matches!(&event.event, Event::Frame { marks, kept: false, .. }
                        if marks.iter().any(|mark| mark == wanted))
                };
                if all.iter().any(painted) {
                    Ok(format!("{wanted} was painted"))
                } else {
                    bad(format!("{wanted} was never painted"))
                }
            }
            Self::Did(wanted, what) => {
                let did = |what: &str| {
                    all.iter().rposition(|event| {
                        matches!(&event.event, Event::Host { host, did, .. }
                            if host == wanted && did == what)
                    })
                };
                match (did(what), did(&format!("failed {what}"))) {
                    (Some(done), failed) if failed.is_none_or(|failed| failed < done) => {
                        Ok(format!("{wanted} did {what}"))
                    }
                    (_, Some(_)) => bad(format!("{wanted} could not do {what}")),
                    _ => bad(format!("{wanted} did not do {what}")),
                }
            }
            Self::Agent(wanted, pane, state) => {
                let row = format!("row:{wanted}/agent/{pane}");
                let text = last(events, |event| match event {
                    Event::Drawn { part, text, .. } if *part == row => {
                        event.visible().map(|_| text.clone().unwrap_or_default())
                    }
                    _ => None,
                });
                match text {
                    Some(text) if text.to_lowercase().contains(worded(state)) => {
                        Ok(format!("the agent in {wanted}/{pane} is shown as {state}"))
                    }
                    Some(_) => bad(format!(
                        "the agent in {wanted}/{pane} is not shown as {state}"
                    )),
                    None => open(format!("the agent in {wanted}/{pane} cannot be seen")),
                }
            }
        }
    }
}
