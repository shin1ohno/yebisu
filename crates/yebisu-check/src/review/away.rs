//! The trips away from the app, one line each: the app was inactive only, or in
//! the background, with the times, the connections and the log lines of it.
use super::{Attempt, Files, Finding, Found, bad, open};
use crate::event::{Event, KeyPhase, LinkState, Outcome, Phase, Stamped};
use std::collections::BTreeMap;

/// From the moment the app was no longer active to the one it was again.
pub(super) struct Trip<'a> {
    /// Everything before it.
    before: &'a [Stamped],
    during: &'a [Stamped],
    /// What came back, up to the next trip.
    after: &'a [Stamped],
    /// It was in the background, or never reported to be inactive.
    background: bool,
    inactive: bool,
}

fn phase(event: &Stamped) -> Option<(Phase, Option<u64>)> {
    match event.event {
        Event::Lifecycle { phase, utc } => Some((phase, utc)),
        _ => None,
    }
}

/// The trips that ended in `attempt`.
fn trips<'a>(attempt: &Attempt<'a>, all: &'a [Stamped]) -> Vec<Trip<'a>> {
    let first = attempt.before.len();
    let end = first + attempt.turn.len();
    let mut spans: Vec<(usize, usize)> = Vec::new();
    let mut left = None;
    for (index, event) in all.iter().enumerate().take(end).skip(first) {
        match phase(event) {
            Some((Phase::Active, _)) => {
                if let Some(from) = left.take() {
                    spans.push((from, index));
                }
            }
            Some(_) => {
                left.get_or_insert(index);
            }
            None => {}
        }
    }
    let ends = spans.iter().skip(1).map(|(from, _)| *from);
    let ends: Vec<usize> = ends.chain([end]).collect();
    spans
        .into_iter()
        .zip(ends)
        .map(|((from, to), next)| {
            let during = &all[from..=to];
            let had = |wanted: Phase| {
                during
                    .iter()
                    .any(|e| phase(e).is_some_and(|p| p.0 == wanted))
            };
            Trip {
                before: &all[..from],
                during,
                after: &all[to..next],
                background: had(Phase::Background),
                inactive: had(Phase::Inactive),
            }
        })
        .collect()
}

/// Every trip of the gestures about the items `of`, with its name.
fn named_trips<'a>(files: &Files<'a>, of: &str) -> Result<Vec<(String, Trip<'a>)>, Finding> {
    let mut found = Vec::new();
    for attempt in &files.about(of)? {
        let trips = trips(attempt, files.events);
        let several = trips.len() > 1;
        for (number, trip) in trips.into_iter().enumerate() {
            let name = if several {
                format!("{}, trip {}", attempt.name(), number + 1)
            } else {
                attempt.name()
            };
            found.push((name, trip));
        }
    }
    if found.is_empty() {
        return open("the app was never left");
    }
    Ok(found)
}

/// Has `line` say something of every trip of the gestures about the items `of`.
pub(super) fn judge(files: &Files<'_>, of: &str, line: fn(&Trip<'_>) -> Found) -> Finding {
    Finding::of(named_trips(files, of).and_then(|trips| lines(&trips, line)))
}

fn lines(trips: &[(String, Trip<'_>)], line: fn(&Trip<'_>) -> Found) -> Found {
    let mut lines = Vec::new();
    for (name, trip) in trips {
        let said = line(trip).map_err(|why| match why {
            Finding::Bad(why) => Finding::Bad(format!("{name}: {why}")),
            other => Finding::Open(format!("{name}: {}", other.text())),
        })?;
        lines.push(format!("{name}: {said}"));
    }
    Ok(lines.join("; "))
}

/// Inactive only, or in the background.
pub(super) fn kind(trip: &Trip<'_>) -> Found {
    match (trip.background, trip.inactive) {
        (true, _) => Ok("background".into()),
        (false, true) => Ok("inactive only".into()),
        (false, false) => open("iPadOS did not say that the app was inactive"),
    }
}

/// The phases by the wall clock, in their order.
pub(super) fn phases(trip: &Trip<'_>) -> Found {
    let mut last = 0;
    let mut said = Vec::new();
    for (phase, utc) in trip.during.iter().filter_map(phase) {
        let Some(utc) = utc else {
            return bad("a phase has no time");
        };
        if utc < last {
            return bad("the clock went back");
        }
        last = utc;
        said.push(format!("{} {}", named(phase), clock(utc)));
    }
    Ok(said.join(", "))
}

fn named(phase: Phase) -> &'static str {
    match phase {
        Phase::Active => "active",
        Phase::Inactive => "inactive",
        Phase::Background => "background",
        Phase::Foreground => "foreground",
        Phase::Disconnected => "disconnected",
    }
}

/// The time of day in UTC of a moment in milliseconds since 1970.
fn clock(utc: u64) -> String {
    let second = utc / 1000 % 86_400;
    format!(
        "{:02}:{:02}:{:02}.{:03}Z",
        second / 3600,
        second / 60 % 60,
        second % 60,
        utc % 1000
    )
}

/// When the app was back from each trip, and when the first Return after it went to
/// the terminal. What the trips are about is sent after the last of them.
pub(super) fn times(files: &Files<'_>, of: &str) -> Finding {
    Finding::of(named_trips(files, of).and_then(|trips| {
        let said = lines(&trips, returned)?;
        match trips.last() {
            Some((name, last)) if sent(last).is_none() => {
                open(format!("{name}: no Return was sent after it"))
            }
            _ => Ok(said),
        }
    }))
}

fn sent<'a>(trip: &Trip<'a>) -> Option<&'a Stamped> {
    trip.after.iter().find(|event| {
        matches!(&event.event, Event::Key { chord, phase: KeyPhase::Down, outcome: Outcome::Terminal, .. }
            if chord == "enter")
    })
}

fn returned(trip: &Trip<'_>) -> Found {
    let Some((.., Some(back))) = trip.during.iter().rev().find_map(phase) else {
        return bad("the return has no time");
    };
    let from = trip.during.last().map_or(0, |event| event.ms);
    Ok(match sent(trip) {
        Some(sent) => format!(
            "back {}, sent {}",
            clock(back),
            clock(back + (sent.ms - from))
        ),
        None => format!("back {}, nothing sent before the next", clock(back)),
    })
}

/// What yebisu does on a return, as it was in force when the trip began.
pub(super) fn policy(trip: &Trip<'_>) -> Found {
    let set = trip
        .before
        .iter()
        .rev()
        .find_map(|event| match &event.event {
            Event::Screen { key, value } if key == "mode.options.return_policy" => {
                Some(value.as_str().unwrap_or_default().to_owned())
            }
            _ => None,
        });
    match set {
        Some(policy) if !policy.is_empty() => Ok(format!("Return: {policy}")),
        _ => bad("the Return policy was not read"),
    }
}

/// The last state and generation of every connection in `events`.
fn connections(events: &[Stamped]) -> BTreeMap<&str, (LinkState, u64)> {
    let links = events.iter().filter_map(|event| match &event.event {
        Event::Link {
            host,
            state,
            generation,
        } => Some((host.as_str(), (*state, *generation))),
        _ => None,
    });
    links.collect()
}

/// Each open host's connection before the trip and after it. Equal numbers are
/// the same connection.
pub(super) fn links(trip: &Trip<'_>) -> Found {
    let before = connections(trip.before);
    let mut after = before.clone();
    after.extend(connections(trip.during));
    after.extend(connections(trip.after));
    let open_before = before
        .iter()
        .filter(|(_, (state, _))| *state == LinkState::Connected);
    let said: Vec<String> = open_before
        .map(|(host, (_, generation))| {
            let (state, now) = after[host];
            let kept = if state == LinkState::Connected {
                ""
            } else {
                ", not connected"
            };
            format!("{host} {generation} -> {now}{kept}")
        })
        .collect();
    if said.is_empty() {
        return bad("no host was connected when it began");
    }
    Ok(said.join(", "))
}

/// The log lines of this process about the trip, whose `ms` never goes back.
pub(super) fn log(trip: &Trip<'_>) -> Found {
    let lines: Vec<(&str, u64)> = trip
        .during
        .iter()
        .chain(trip.after.iter().skip(1))
        .filter_map(|event| match &event.event {
            Event::Log { code, at_ms, .. } => Some((code.as_str(), *at_ms)),
            _ => None,
        })
        .collect();
    let wanted = if trip.background {
        "background"
    } else {
        "inactive"
    };
    for code in [wanted, "active"] {
        if !lines.iter().any(|(line, _)| *line == code) {
            return bad(format!("the log has no {code} line"));
        }
    }
    let restarted = trip
        .during
        .iter()
        .any(|event| matches!(event.event, Event::Launch { .. }));
    if !restarted && lines.windows(2).any(|pair| pair[1].1 < pair[0].1) {
        return bad("the times in the log go back");
    }
    let said = lines.iter().map(|(code, ms)| format!("{code} {ms}"));
    Ok(said.collect::<Vec<_>>().join(", "))
}
