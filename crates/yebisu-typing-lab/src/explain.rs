//! Why a key was late or wrong, for the author of an engine.

use crate::{
    net::Profile,
    replay::{self, ORIGIN, Schedule},
    report::{Loaded, Setup},
    score::{Miss, Scorer},
    screens::{State, Timeline},
    session::Typed,
    shown::line_text,
};
use sheprd_backend::{ClientKeyCode, ClientPaneInputEvent};
use std::fmt::Write as _;

/// A key as a person would name it.
pub fn label(event: &ClientPaneInputEvent) -> String {
    match event {
        ClientPaneInputEvent::TextCommit(text) => format!("{text:?}"),
        ClientPaneInputEvent::Paste(text) => format!("paste({} chars)", text.chars().count()),
        ClientPaneInputEvent::Mouse { .. } => "mouse".to_owned(),
        ClientPaneInputEvent::Key {
            code, modifiers, ..
        } => {
            let mut name = String::new();
            for (bit, part) in [(2, "ctrl+"), (4, "alt+"), (1, "shift+")] {
                if modifiers & bit != 0 {
                    name.push_str(part);
                }
            }
            match code {
                ClientKeyCode::Char(c) => name.push(*c),
                other => name.push_str(&format!("{other:?}").to_lowercase()),
            }
            name
        }
    }
}

/// The misses of one session behind one network, in order. Without `all`
/// only the first of each kind for each key.
pub fn explain(loaded: &Loaded, profile: &Profile, setup: &Setup, all: bool) -> String {
    let (session, truths) = (&loaded.session, &loaded.truths);
    let timeline = &session.timeline;
    let mut schedule = Schedule::new(session, profile, &setup.app, setup.receipts);
    schedule.hints = setup.hints;
    let mut scorer = Scorer::new(session, truths, &schedule, setup.app.draw, true);
    let mut engine = setup.engine.start(timeline, truths, &session.header.name);
    replay::run(session, &schedule, &mut *engine, &mut scorer);
    let end = schedule.steps.last().map_or(ORIGIN, |(time, _)| *time);
    let ending = scorer.finish(end);
    let mut out = String::new();
    let _ = writeln!(
        out,
        "{} behind {} with {}: a redraw is taken to last {:.1} ms",
        session.header.name,
        profile.name,
        setup.engine.name(),
        ms(truths.redraw)
    );
    let mut told: Option<(usize, Vec<&str>)> = None;
    for miss in scorer.misses.iter().flatten() {
        let kinds = match &mut told {
            Some((key, kinds)) if *key == miss.key => kinds,
            _ => &mut told.insert((miss.key, Vec::new())).1,
        };
        if kinds.contains(&miss.kind) && !all {
            continue;
        }
        if kinds.is_empty() {
            heading(&mut out, loaded, &schedule, &scorer, miss);
        }
        kinds.push(miss.kind);
        moment(&mut out, timeline, &schedule, miss);
    }
    for lie in engine.lies() {
        let score = &scorer.keys[lie.key];
        if score.wrong > 0 {
            continue;
        }
        let _ = writeln!(
            out,
            "\nLIE NOT FOUND at #{} {}{}: {:?} at {},{}",
            lie.key,
            label(&session.keys[lie.key].event),
            if score.unjudged { ", unjudged" } else { "" },
            lie.letter,
            lie.x,
            lie.y
        );
        let truth = truths.keys[lie.key];
        line(&mut out, timeline, "under ", timeline.state(lie.base));
        line(&mut out, timeline, "truth ", timeline.state(truth.state));
    }
    if ending.guessed > 0 {
        let _ = writeln!(
            out,
            "\nLAST SCREEN: {} cells differ from the screen without a guess",
            ending.guessed
        );
    }
    if ending.server.is_some_and(|cells| cells > 0) {
        let _ = writeln!(out, "\nlast screen, emulator against server (no guess):");
        for (y, (shown, server)) in scorer.beside_server().into_iter().flatten().enumerate() {
            if shown != server {
                let _ = writeln!(
                    out,
                    "  row {y} server   |{server}|\n  row {y} emulator |{shown}|"
                );
            }
        }
    }
    out
}

fn ms(us: u64) -> f64 {
    us as f64 / 1000.0
}

fn since(at: u64, from: u64) -> String {
    if at >= from {
        format!("+{:.1}", ms(at - from))
    } else {
        format!("-{:.1}", ms(from - at))
    }
}

fn heading(
    out: &mut String,
    loaded: &Loaded,
    schedule: &Schedule,
    scorer: &Scorer<'_>,
    miss: &Miss,
) {
    let (session, timeline) = (&loaded.session, &loaded.session.timeline);
    let Typed { t, event, note, .. } = &session.keys[miss.key];
    let truth = loaded.truths.keys[miss.key];
    let score = scorer.keys[miss.key];
    let next = session.keys.get(miss.key + 1).map_or_else(
        || "last key".to_owned(),
        |next| format!("next key {} ms", since(next.t, *t)),
    );
    let _ = write!(
        out,
        "\n#{} {} step {} at {:.1} ms, answered {} ms, {next}, engine {:?}",
        miss.key,
        label(event),
        note.step,
        ms(*t),
        since(timeline.state(truth.settled).t, *t),
        score.reason,
    );
    if !score.input {
        out.push_str(", not input");
    }
    if session.keys[miss.key].is_secret() {
        out.push_str(", SECRET");
    }
    if truth.is_group() {
        let keys: Vec<String> = session.keys[truth.first..=truth.last]
            .iter()
            .map(|key| label(&key.event))
            .collect();
        let _ = write!(
            out,
            ", group #{}..#{} [{}]",
            truth.first,
            truth.last,
            keys.join(" ")
        );
    }
    // Keys sent within the last round trip had no answer yet.
    let now = schedule.sent[miss.key];
    let trip = 2 * (ORIGIN + t).saturating_sub(now);
    let open = schedule.sent[..miss.key]
        .iter()
        .rev()
        .take_while(|&&sent| sent + trip > now)
        .count();
    let _ = writeln!(out, ", {open} keys unanswered before it");
    line(out, timeline, "before", timeline.state(truth.before));
    line(out, timeline, "truth ", timeline.state(truth.state));
    let after = timeline.state(truth.state);
    if let (Some(caret), Some(before)) = (after.caret, timeline.state(truth.before).caret)
        && caret.y != before.y
        && let Some(above) = after.row(i32::from(caret.y) - 1)
    {
        let _ = writeln!(
            out,
            "    row above     |{}|",
            line_text(timeline, &above.cells)
        );
    }
}

fn line(out: &mut String, timeline: &Timeline, name: &str, state: &State) {
    let _ = match state.line() {
        Some((row, caret)) => {
            let text = line_text(timeline, &row.cells);
            writeln!(out, "  {name} caret {},{} |{text}|", caret.x, caret.y)
        }
        None => writeln!(out, "  {name} has no caret"),
    };
}

fn moment(out: &mut String, timeline: &Timeline, schedule: &Schedule, miss: &Miss) {
    let shown = &miss.shown;
    let caret = shown.caret(timeline);
    let place = caret.map_or("nowhere".to_owned(), |caret| {
        format!("{},{}", caret.x, caret.y)
    });
    let guess = match (shown.guessing, shown.guessed) {
        (false, _) => "no guess".to_owned(),
        (true, None) => format!("{} guessed cells, no caret", shown.cells.len()),
        (true, Some(_)) => format!("{} guessed cells", shown.cells.len()),
    };
    let row = caret
        .and_then(|caret| shown.row(timeline, i32::from(caret.y)))
        .map(|row| line_text(timeline, &row))
        .unwrap_or_default();
    let _ = writeln!(
        out,
        "  {} {} ms after press, over the server's screen of {:.1} ms, {guess}, caret {place} |{row}|",
        miss.kind.to_uppercase(),
        since(miss.at, schedule.press[miss.key]),
        ms(timeline.state(shown.base).t),
    );
    if miss.cells.is_empty() {
        return;
    }
    let mut cells: Vec<String> = miss
        .cells
        .iter()
        .take(12)
        .map(|wrong| {
            format!(
                "{},{} \"{}\" not {:?}",
                wrong.cell.x,
                wrong.cell.y,
                wrong.cell.first,
                timeline.symbols.text(wrong.want)
            )
        })
        .collect();
    if miss.cells.len() > cells.len() {
        cells.push(format!("{} more", miss.cells.len() - cells.len()));
    }
    let _ = writeln!(out, "    wrong cells: {}", cells.join("; "));
}
