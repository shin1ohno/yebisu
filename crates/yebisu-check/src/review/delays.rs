//! How long the board takes to show what a host said.
use super::{Files, Finding, bad, open, rows, worded};
use crate::event::{Event, Stamped};

/// Later than this the change was not shown, or shown for another reason.
const LIMIT_MS: u64 = 5000;

/// `h1/p1=10`: ten changes of this agent.
fn parse(of: &str) -> Option<(&str, &str, usize)> {
    let (place, times) = of.split_once('=')?;
    let (host, pane) = place.split_once('/')?;
    rows::kind_of(host)?;
    Some((host, pane, times.parse().ok().filter(|times| *times > 0)?))
}

pub(super) fn reads(of: &str) -> bool {
    parse(of).is_some()
}

/// The milliseconds from each change that the host sent to the first frame whose
/// row says so. Both ends are in the app, so no network is in them.
pub(super) fn judge(files: &Files<'_>, of: &str) -> Finding {
    let Some((host, pane, times)) = parse(of) else {
        return Finding::Bad(format!("{of} names no agent"));
    };
    let attempts = files.attempts();
    let running = attempts
        .iter()
        .rev()
        .find(|a| a.gesture.id == files.gesture);
    let Some(running) = running else {
        return Finding::Open("the gesture is not in the record yet".into());
    };
    Finding::of(measure(running.turn, host, pane, times))
}

fn measure(turn: &[Stamped], wanted: &str, pane: &str, times: usize) -> super::Found {
    let did = format!("agent {pane} ");
    let row = format!("row:{wanted}/agent/{pane}");
    let mut delays: Vec<u64> = Vec::new();
    let changes: Vec<(usize, &str)> = turn
        .iter()
        .enumerate()
        .filter_map(|(index, event)| match &event.event {
            Event::Host {
                host, did: done, ..
            } if host == wanted => Some((index, done.strip_prefix(&did)?)),
            _ => None,
        })
        .collect();
    for (number, (index, state)) in changes.iter().enumerate() {
        let end = changes
            .get(number + 1)
            .map_or(turn.len(), |(next, _)| *next);
        let shown = turn[*index..end].iter().find(|event| {
            matches!(&event.event, Event::Drawn { part, text: Some(text), .. }
                if *part == row && text.to_lowercase().contains(worded(state)))
        });
        match shown.map(|shown| shown.ms - turn[*index].ms) {
            Some(delay) if delay <= LIMIT_MS => delays.push(delay),
            _ if number + 1 == changes.len() && changes.len() < times => {}
            _ => return bad(format!("change {} ({state}) was never painted", number + 1)),
        }
    }
    if delays.len() < times {
        return open(format!("{} of {times} changes so far", delays.len()));
    }
    let mut sorted = delays.clone();
    sorted.sort_unstable();
    let (middle, most) = (sorted[sorted.len() / 2], sorted[sorted.len() - 1]);
    let all: Vec<String> = delays.iter().map(u64::to_string).collect();
    Ok(format!(
        "{} ms; median {middle}, longest {most}, without a network",
        all.join(", ")
    ))
}
