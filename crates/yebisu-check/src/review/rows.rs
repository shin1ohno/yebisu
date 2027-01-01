//! One line for each attempt of a gesture: the conditions it ran under, and
//! whether what was recorded of it is whole. The app writes the conditions down
//! as a `header` when the owner's turn begins; here they are held against the
//! events of the attempt.
use super::{Attempt, Files, Finding, Found, bad, kept, open};
use crate::{
    catalog::Act,
    checks::stream,
    event::{Event, Header, Kind, Origin, Outcome, Rect, Stamped, TouchPhase},
    result::{ClaimResult, Kept},
};
use std::collections::BTreeMap;

/// How long a finger rests until iPadOS opens the menu.
const HOLD_MS: u64 = 500;
/// A painted highlight that typing clears is gone within this time.
const CLEARED_MS: u64 = 1000;
/// The prompt, and the program that was started from it.
const PROMPT_ROWS: u16 = 2;

/// How the recorder names every host that is no practice host.
const SAVED: &str = "saved";

/// What a row is told about its attempt.
pub(super) struct Row<'a, 'b> {
    pub(super) attempt: &'b Attempt<'a>,
    pub(super) header: &'b Header,
    pub(super) claims: Vec<&'b ClaimResult>,
    pub(super) results: Option<&'b Kept>,
}

/// Has `row` say something of every attempt about the items `of`.
pub(super) fn each(files: &Files<'_>, of: &str, row: fn(&Row<'_, '_>) -> Found) -> Finding {
    Finding::of(files.about(of).and_then(|attempts| {
        let mut lines = Vec::new();
        let mut unknown = None;
        for attempt in &attempts {
            let Some(header) = attempt.header else {
                return bad(format!("{} has no header", attempt.name()));
            };
            let claims = files.results.iter().flat_map(|results| &results.claims);
            let claims = claims
                .filter(|c| c.gesture == attempt.gesture.id && c.attempt == attempt.number)
                .collect();
            let found = row(&Row {
                attempt,
                header,
                claims,
                results: files.results,
            });
            match found {
                Ok(line) => lines.push(format!("{}: {line}", attempt.name())),
                Err(Finding::Bad(why)) => return bad(format!("{}: {why}", attempt.name())),
                Err(Finding::Open(why) | Finding::Good(why)) => {
                    unknown.get_or_insert(format!("{}: {why}", attempt.name()));
                }
            }
        }
        unknown.map_or_else(|| Ok(lines.join("; ")), open)
    }))
}

/// The Herdr a practice host speaks, from its name.
pub(super) fn kind_of(host: &str) -> Option<Kind> {
    match host {
        "h1" | "h1b" => Some(Kind::Herdr1),
        "h2" | "h2b" => Some(Kind::Herdr2),
        _ => None,
    }
}

pub(super) fn named(kind: Kind) -> &'static str {
    match kind {
        Kind::Herdr1 => "Herdr 1",
        Kind::Herdr2 => "Herdr 2",
    }
}

/// The hosts that got input or a command in the attempt.
fn hosts(turn: &[Stamped]) -> impl Iterator<Item = &str> {
    turn.iter().filter_map(|event| match &event.event {
        Event::Received { at, .. } => Some(at.host.as_str()),
        // The pages behind the links are no Herdr.
        Event::Request { host, .. } if host != "pages" => Some(host.as_str()),
        _ => None,
    })
}

/// The kind of the host on the screen, as it said itself, which is the one of
/// every host that was spoken to.
pub(super) fn kind(row: &Row<'_, '_>) -> Found {
    let header = row.header;
    match header.host.as_str() {
        "none" => return Ok("no terminal".into()),
        "" | SAVED => return bad("the terminal was not one of a practice host"),
        _ => {}
    }
    let Some(kind) = header.kind else {
        return bad(format!("{} did not say what it is", header.host));
    };
    if kind_of(&header.host) != Some(kind) {
        return bad(format!("{} says it is {}", header.host, named(kind)));
    }
    let said = |host: &str| {
        let all = row.attempt.before.iter().chain(row.attempt.turn);
        all.filter_map(|event| match &event.event {
            Event::Hello { host: at, kind, .. } if at == host => Some(*kind),
            _ => None,
        })
        .next_back()
    };
    for host in hosts(row.attempt.turn) {
        if said(host).is_none() || said(host) != kind_of(host) {
            return bad(format!("{host} took part and is of no known kind"));
        }
    }
    Ok(named(kind).into())
}

/// The kind with the version and the protocol generation of its greeting.
pub(super) fn protocol(row: &Row<'_, '_>) -> Found {
    let kind = kind(row)?;
    match (&row.header.version, row.header.generation) {
        (Some(version), Some(generation)) if !version.is_empty() => {
            Ok(format!("{kind} {version}, protocol {generation}"))
        }
        _ => bad("no version of the host"),
    }
}

/// The prefix in force is the one the practice host was started with.
pub(super) fn prefix(row: &Row<'_, '_>) -> Found {
    let acts = row.attempt.gesture.prepare.iter();
    let started = acts
        .filter_map(|act| match act {
            Act::Open { host, prefix } if *host == row.header.host => Some(prefix.as_deref()),
            _ => None,
        })
        .next_back();
    let Some(started) = started else {
        return bad("the host on the screen is none that the gesture opened");
    };
    let wanted = started.unwrap_or("ctrl-b");
    match row.header.prefix.as_deref() {
        Some(found) if crate::event::chord(found) == crate::event::chord(wanted) => Ok(format!(
            "{found} ({})",
            row.header.prefix_from.as_deref().unwrap_or("?")
        )),
        found => bad(format!(
            "the prefix is {}, not {wanted}",
            found.unwrap_or("unknown")
        )),
    }
}

pub(super) fn is_sha(text: &str) -> bool {
    text.len() == 40 && text.bytes().all(|byte| byte.is_ascii_hexdigit())
}

pub(super) fn commit(row: &Row<'_, '_>) -> Found {
    if is_sha(&row.header.commit) {
        Ok(row.header.commit.clone())
    } else {
        bad(format!("the commit is {:?}", row.header.commit))
    }
}

pub(super) fn sdk(row: &Row<'_, '_>) -> Found {
    if is_sha(&row.header.sdk) {
        Ok(row.header.sdk.clone())
    } else {
        bad(format!("the commit of herdr-uikit is {:?}", row.header.sdk))
    }
}

/// The day and the time, where the iPad is.
pub(super) fn date(row: &Row<'_, '_>) -> Found {
    if is_date(&row.header.date) {
        Ok(row.header.date.clone())
    } else {
        bad(format!("the date is {:?}", row.header.date))
    }
}

pub(super) fn model(row: &Row<'_, '_>) -> Found {
    row.results
        .map_or_else(|| open("there are no results yet"), kept::model)
}

pub(super) fn system(row: &Row<'_, '_>) -> Found {
    row.results
        .map_or_else(|| open("there are no results yet"), kept::system)
}

/// The host is a Herdr 2, connected, and all input went to it. Of a host that is no
/// practice host the record says nothing: it may be the prepared one.
pub(super) fn herdr2(row: &Row<'_, '_>) -> Found {
    if row.header.host == SAVED {
        return open("the terminal was one of no practice host");
    }
    if row.header.kind != Some(Kind::Herdr2) {
        return bad("the terminal was not one of Herdr 2");
    }
    let other = hosts(row.attempt.turn).find(|host| *host != row.header.host);
    match other {
        Some(other) => bad(format!("{other} took part too")),
        None => kind(row),
    }
}

/// The host asked for every key as a key, and the app knew before the first.
pub(super) fn reports_on(row: &Row<'_, '_>) -> Found {
    match (row.header.host_report_all, row.header.report_all) {
        (Some(true), Some(true)) => Ok("asked for, and in force".into()),
        (host, app) => bad(format!("the host has {host:?}, the app {app:?}")),
    }
}

/// Whether text was composed before, held against the record of this process. The
/// app knows of more than the record: it may have been used before the session.
pub(super) fn composed(row: &Row<'_, '_>) -> Found {
    let launched = row
        .attempt
        .before
        .iter()
        .rposition(|e| matches!(e.event, Event::Launch { .. }));
    let Some(launched) = launched else {
        return open("the record has no launch before it");
    };
    let before = row.attempt.before[launched..]
        .iter()
        .any(|event| matches!(&event.event, Event::Mark { text, .. } if !text.is_empty()));
    Ok(match (row.header.composed, before) {
        (true, true) => "composed before",
        (true, false) => "composed before the record began",
        (false, false) => "initial",
        (false, true) => return bad("it says initial, and the record has a composition"),
    }
    .into())
}

/// The keyboard and its language, known before the first input.
pub(super) fn keyboard(row: &Row<'_, '_>) -> Found {
    let header = row.header;
    let Some(hardware) = header.hardware else {
        return bad("nobody knows whether a keyboard was attached");
    };
    let Some(language) = header.language.as_deref().filter(|one| !one.is_empty()) else {
        return open("iPadOS named no input language");
    };
    let turn = row.attempt.turn;
    let typed = turn.iter().position(|event| {
        matches!(
            event.event,
            Event::Key {
                origin: Origin::Hardware,
                ..
            }
        )
    });
    let attached = turn
        .iter()
        .position(|event| matches!(event.event, Event::Keyboard { hardware: true, .. }));
    if let Some(typed) = typed
        && !hardware
        && attached.is_none_or(|attached| attached > typed)
    {
        return bad("a hardware key came, and no keyboard was attached");
    }
    let named = if hardware {
        "hardware keyboard"
    } else {
        "software keyboard"
    };
    Ok(format!("{named}, {language}, the layout is not known"))
}

/// The language is there, and a Japanese one once text was composed.
pub(super) fn language(row: &Row<'_, '_>) -> Found {
    let mut now = row.header.language.clone().filter(|one| !one.is_empty());
    let Some(at_first) = now.clone() else {
        return open("iPadOS named no input language");
    };
    for event in row.attempt.turn {
        match &event.event {
            Event::Keyboard {
                language: Some(language),
                ..
            } => now = Some(language.clone()),
            Event::Mark { text, .. } if !text.is_empty() => {
                let with = now.unwrap_or_default();
                if !with.starts_with("ja") {
                    return bad(format!("text was composed with {with}"));
                }
                let kana = text.chars().any(|c| ('\u{3040}'..='\u{30ff}').contains(&c));
                let first = if kana { "kana" } else { "Latin letters" };
                return Ok(format!("{at_first}, composed from {first}"));
            }
            _ => {}
        }
    }
    Ok(at_first)
}

/// What typing does to a selection, and that the first key did just that.
pub(super) fn highlight(row: &Row<'_, '_>) -> Found {
    let Some(setting) = row.header.highlight.as_deref() else {
        return bad("the setting is missing");
    };
    if !["clear", "keep"].contains(&setting) {
        return bad(format!("the setting is {setting:?}"));
    }
    let turn = row.attempt.turn;
    let sent = turn.iter().position(|event| {
        matches!(
            event.event,
            Event::Key {
                origin: Origin::Hardware,
                outcome: Outcome::Terminal,
                ..
            }
        )
    });
    let painted = |event: &Stamped| match &event.event {
        Event::Drawn { part, rect, .. } if part == "highlight" => Some(rect.is_some()),
        _ => None,
    };
    if let Some(sent) = sent {
        let before = row.attempt.before.iter().chain(&turn[..sent]).rev();
        if before.filter_map(painted).next() == Some(true) {
            let end = turn[sent].ms + CLEARED_MS;
            let after = turn[sent..].iter().take_while(|event| event.ms <= end);
            let cleared = after.filter_map(painted).any(|there| !there);
            if cleared != (setting == "clear") {
                return bad(format!(
                    "it is {setting}, and the first key cleared it: {cleared}"
                ));
            }
            return Ok(format!("{setting}, as the first key showed"));
        }
    }
    Ok(setting.into())
}

/// Report-all as the practice host set it and as the app has it.
pub(super) fn report_all(row: &Row<'_, '_>) -> Found {
    match (row.header.host_report_all, row.header.report_all) {
        (Some(host), Some(app)) if host == app => Ok(if app { "on" } else { "off" }.into()),
        (Some(host), Some(app)) => bad(format!("the host has {host}, the app {app}")),
        _ => bad("one side does not say"),
    }
}

/// The pane holds its prompt alone, and nothing came before the first input.
pub(super) fn empty_start(row: &Row<'_, '_>) -> Found {
    let Some(filled) = row.header.filled else {
        return bad("nobody looked at the pane");
    };
    if filled > PROMPT_ROWS {
        return bad(format!("{filled} rows of the pane had something on them"));
    }
    for event in row.attempt.turn {
        if event.event.causes_input() {
            break;
        }
        if event.event.is_input() {
            return bad("the host received something before the first input");
        }
    }
    Ok(format!("{filled} rows, nothing received"))
}

/// Every event of the attempt is there, up to the word the hand typed last.
pub(super) fn whole_to(row: &Row<'_, '_>) -> Found {
    const LAST: &str = "after-156";
    let all = row.attempt.all;
    if all
        .iter()
        .any(|event| matches!(event.event, Event::Lost { .. }))
    {
        return bad("events were lost");
    }
    if all.windows(2).any(|pair| pair[1].seq != pair[0].seq + 1) {
        return bad("the numbers have a gap");
    }
    if !stream::line(row.attempt.turn, false).contains(LAST) {
        return open(format!("{LAST} did not arrive"));
    }
    Ok(format!("{} events to the end of {LAST}", all.len()))
}

/// What the hosts received lies between the beginning of the attempt and its
/// end, and the results name the same events.
pub(super) fn receipts(row: &Row<'_, '_>) -> Found {
    let received: Vec<u64> = row
        .attempt
        .turn
        .iter()
        .filter(|event| matches!(event.event, Event::Received { .. }))
        .map(|event| event.seq)
        .collect();
    let first = row.attempt.turn.first().map(|event| event.seq);
    for claim in &row.claims {
        let (from, to) = claim.events;
        if Some(from) != first {
            return bad(format!(
                "a result begins at event {from}, the attempt does not"
            ));
        }
        if let Some(seq) = received.iter().find(|seq| !(from..=to).contains(*seq)) {
            return bad(format!(
                "receipt {seq} is outside the result's events {from} to {to}"
            ));
        }
    }
    if row.claims.is_empty() {
        return bad("no result names it");
    }
    Ok(format!("{} receipts", received.len()))
}

/// A finger that was held on the terminal.
struct Hold {
    /// The event in the turn with which it came down, and where.
    from: usize,
    at: (f32, f32),
    /// A menu opened while it was down or right after.
    menu: bool,
}

fn holds(turn: &[Stamped]) -> Vec<Hold> {
    let mut began = None;
    let mut found = Vec::new();
    for (index, event) in turn.iter().enumerate() {
        match &event.event {
            Event::Touch {
                phase: TouchPhase::Began,
                on: None,
                x,
                y,
                ..
            } => began = Some((index, (*x, *y))),
            Event::Touch {
                phase: TouchPhase::Ended | TouchPhase::Cancelled,
                on: None,
                ..
            } => {
                if let Some((from, at)) = began.take()
                    && event.ms - turn[from].ms >= HOLD_MS
                {
                    let until = event.ms + HOLD_MS;
                    let menu = turn[from..].iter().take_while(|e| e.ms <= until).any(
                        |e| matches!(&e.event, Event::Menu { items, .. } if !items.is_empty()),
                    );
                    found.push(Hold { from, at, menu });
                }
            }
            _ => {}
        }
    }
    found
}

pub(super) fn hold_kind(row: &Row<'_, '_>) -> Found {
    let kind = kind(row)?;
    let holds = holds(row.attempt.turn);
    if holds.is_empty() {
        return open("no finger was held down");
    }
    let without = holds.iter().filter(|hold| !hold.menu).count();
    Ok(format!(
        "{kind}, {} holds, {without} without a menu",
        holds.len()
    ))
}

/// The pane under the finger as it was painted then, in points: the focus may be on
/// another one.
fn pressed(row: &Row<'_, '_>, hold: &Hold) -> Option<(String, Rect)> {
    let seen = row.attempt.before.iter();
    let seen = seen.chain(&row.attempt.turn[..=hold.from]).rev();
    let panes = seen
        .filter_map(|event| match &event.event {
            Event::Screen { key, value } if key == "layout.panes" => value.as_array(),
            _ => None,
        })
        .next()?;
    panes.iter().find_map(|pane| {
        let rect: Rect = serde_json::from_value(pane["rect"].clone()).ok()?;
        let (x, y) = hold.at;
        let inside = (rect.x..rect.right()).contains(&x) && (rect.y..rect.bottom()).contains(&y);
        inside.then(|| (pane["id"].as_str().unwrap_or_default().to_owned(), rect))
    })
}

pub(super) fn hold_size(row: &Row<'_, '_>) -> Found {
    let Some(pane) = row.header.pane else {
        return bad("the size of the pane is missing");
    };
    if pane.columns == 0 || pane.rows == 0 || pane.w <= 0. || pane.h <= 0. {
        return bad("the pane has no size");
    }
    let cell = (
        pane.w / f32::from(pane.columns),
        pane.h / f32::from(pane.rows),
    );
    let holds = holds(row.attempt.turn);
    if holds.is_empty() {
        return open("no finger was held down");
    }
    let mut said = Vec::new();
    for hold in &holds {
        let Some((id, rect)) = pressed(row, hold) else {
            return open("nobody knows which pane was under a finger");
        };
        said.push(format!(
            "{id}: {:.0} x {:.0} cells, {:.0} x {:.0} pt, {} a menu",
            (rect.w / cell.0).round(),
            (rect.h / cell.1).round(),
            rect.w,
            rect.h,
            if hold.menu { "with" } else { "without" }
        ));
    }
    Ok(said.join("; "))
}

/// The three settings of the shortcuts, which are what the gesture was prepared
/// with.
pub(super) fn settings(row: &Row<'_, '_>) -> Found {
    const SHORTCUTS: [&str; 3] = ["shortcut_style", "terminal_priority", "server_keybindings"];
    let options = &row.header.options;
    if let Some(missing) = SHORTCUTS.iter().find(|one| !options.contains_key(**one)) {
        return bad(format!("{missing} is missing"));
    }
    for act in &row.attempt.gesture.prepare {
        if let Act::Set { option, value } = act
            && options.get(option) != Some(value)
        {
            return bad(format!("{option} was not {value}"));
        }
    }
    let said = SHORTCUTS.map(|one| format!("{one} {}", options[one]));
    Ok(said.join(", "))
}

/// Density, shortcut priority and sidebar as they were before the app was
/// started again and as the new process has them.
pub(super) fn restored(row: &Row<'_, '_>) -> Found {
    const KEPT: [&str; 3] = ["compact", "terminal_priority", "board_hidden"];
    let launch = row
        .attempt
        .turn
        .iter()
        .rposition(|e| matches!(e.event, Event::Launch { .. }));
    let Some(launch) = launch else {
        return open("the app was not started again");
    };
    let values = |events: &mut dyn Iterator<Item = &Stamped>| {
        let mut found = BTreeMap::new();
        for event in events {
            if let Event::Screen { key, value } = &event.event
                && let Some(option) = key.strip_prefix("mode.options.")
                && KEPT.contains(&option)
            {
                found.insert(option.to_owned(), value.clone());
            }
        }
        found
    };
    let before = values(&mut row.attempt.before.iter().chain(&row.attempt.turn[..launch]));
    let after = values(&mut row.attempt.turn[launch..].iter());
    let mut said = Vec::new();
    for option in KEPT {
        let (Some(chosen), Some(now)) = (before.get(option), after.get(option)) else {
            return bad(format!(
                "{option} was not read on both sides of the relaunch"
            ));
        };
        if chosen != now {
            return bad(format!("{option} was {chosen} and is {now}"));
        }
        said.push(format!("{option} {now}"));
    }
    Ok(said.join(", "))
}

/// What yebisu said of its settings file when the app came back and after it was
/// started again: saved, or that it failed.
pub(super) fn settings_state(files: &Files<'_>, of: &str) -> Finding {
    Finding::of(files.about(of).and_then(|attempts| {
        let (mut readings, mut failures) = (0, 0);
        for attempt in &attempts {
            let back = |event: &Stamped| {
                matches!(
                    event.event,
                    Event::Launch { .. }
                        | Event::Lifecycle {
                            phase: crate::event::Phase::Active,
                            ..
                        }
                )
            };
            let status = |event: &Stamped| match &event.event {
                Event::Screen { key, value } if key == "mode.settings.status" => {
                    value.as_str().map(str::to_owned)
                }
                _ => None,
            };
            for (index, _) in attempt.turn.iter().enumerate().filter(|(_, e)| back(e)) {
                let (before, after) = attempt.turn.split_at(index);
                let settled = |status: &String| status != "saving";
                let launched = |event: &&Stamped| matches!(event.event, Event::Launch { .. });
                // A process knows nothing of what another one said.
                let begins = after.iter().take(1).any(|event| launched(&event));
                let now = after.iter().skip(1).take_while(|event| !launched(event));
                let now = now.filter_map(status).find(settled).or_else(|| {
                    let before = attempt.before.iter().chain(before).rev();
                    let own = before.take_while(|event| !begins && !launched(event));
                    own.filter_map(status).next()
                });
                match now.as_deref() {
                    Some("saved") => readings += 1,
                    Some("failed") => {
                        readings += 1;
                        failures += 1;
                    }
                    other => {
                        return open(format!(
                            "{}: the settings were {} on a return",
                            attempt.name(),
                            other.unwrap_or("not read")
                        ));
                    }
                }
            }
        }
        if readings == 0 {
            return open("the app was never left");
        }
        Ok(format!("{readings} returns, {failures} settings errors"))
    }))
}

/// The session's date is that of the iPad when the first gesture about these
/// items began.
pub(super) fn started(files: &Files<'_>, of: &str) -> Finding {
    Finding::of(files.about(of).and_then(|attempts| {
        let started = files.results.map(|results| results.started.as_str());
        let Some(started) = started.filter(|date| is_date(date)) else {
            return bad("the results have no date");
        };
        let first = attempts.first().and_then(|attempt| attempt.header);
        let Some(first) = first.filter(|header| is_date(&header.date)) else {
            return bad("the first of these gestures has no date");
        };
        if first.date[..10] != started[..10] {
            return open(format!(
                "the session began on {}, this part on {}",
                &started[..10],
                &first.date[..10]
            ));
        }
        Ok(started.to_owned())
    }))
}

/// `2027-01-02T09:30:00+09:00`: a date, a time and where.
pub(super) fn is_date(text: &str) -> bool {
    let bytes = text.as_bytes();
    let digits = |range: std::ops::Range<usize>| bytes[range].iter().all(u8::is_ascii_digit);
    text.is_ascii()
        && bytes.len() == 25
        && digits(0..4)
        && digits(5..7)
        && digits(8..10)
        && digits(11..13)
        && digits(14..16)
        && digits(17..19)
        && digits(20..22)
        && digits(23..25)
        && [
            (4, b'-'),
            (7, b'-'),
            (10, b'T'),
            (13, b':'),
            (16, b':'),
            (22, b':'),
        ]
        .iter()
        .all(|(at, sign)| bytes[*at] == *sign)
        && matches!(bytes[19], b'+' | b'-')
}
