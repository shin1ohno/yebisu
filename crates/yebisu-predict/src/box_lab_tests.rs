//! Real programs against the model. Reads logs of
//! tools/typing-lab/box/record.py; run by hand with
//! `BOX_LOGS="a.log b.log" cargo test -p yebisu-predict box_lab -- --ignored`.
use crate::{
    Engine, Hint, Key, Mods, Named,
    apply::State,
    boxkeys::{Manner, press},
    herdr::Pane,
    wrap::Rule,
};
use sheprd_backend::FrameData;
use sheprd_terminal::{Emulator, Size};
use std::{collections::VecDeque, time::Duration};

/// One settled screen and the key that made it.
pub(crate) struct Step {
    pub(crate) case: String,
    pub(crate) token: String,
    pub(crate) frame: FrameData,
}

pub(crate) struct Recording {
    pub(crate) head: String,
    pub(crate) steps: Vec<Step>,
}

fn field(head: &str, name: &str) -> Option<u16> {
    let rest = head.split(&format!("\"{name}\": ")).nth(1)?;
    rest.split(|c: char| !c.is_ascii_digit())
        .next()?
        .parse()
        .ok()
}

fn bytes(hex: &str) -> Vec<u8> {
    let digits: Vec<u8> = hex
        .chars()
        .filter_map(|c| c.to_digit(16))
        .filter_map(|d| u8::try_from(d).ok())
        .collect();
    digits
        .chunks(2)
        .map(|pair| pair.iter().fold(0, |sum, digit| sum << 4 | digit))
        .collect()
}

pub(crate) fn read(path: &str) -> Option<Recording> {
    let text = std::fs::read_to_string(path).ok()?;
    let mut lines = text.lines();
    let head = lines.next()?.strip_prefix("h ")?.to_owned();
    let size = Size::new(field(&head, "cols")?, field(&head, "rows")?).ok()?;
    let mut emulator = Emulator::new(size, 0);
    let mut steps = Vec::new();
    let (mut case, mut token) = (String::new(), String::new());
    for line in lines {
        let mut parts = line.splitn(3, ' ');
        let (kind, _, rest) = (parts.next()?, parts.next()?, parts.next().unwrap_or(""));
        match kind {
            "c" => case = rest.to_owned(),
            "k" => token = rest.replace("\\n", "\n"),
            "o" => {
                emulator.feed(&bytes(rest));
                drop(emulator.take_events());
            }
            "s" => steps.push(Step {
                case: case.clone(),
                token: token.clone(),
                frame: emulator.frame(),
            }),
            _ => {}
        }
    }
    Some(Recording { head, steps })
}

pub(crate) fn row(frame: &FrameData, y: u16) -> String {
    let width = usize::from(frame.width);
    let mut text = String::new();
    let mut dim = false;
    for cell in frame.cells.iter().skip(usize::from(y) * width).take(width) {
        if cell.skip {
            continue;
        }
        let faint = crate::field::faint(crate::Style {
            fg: cell.fg,
            bg: cell.bg,
            modifier: cell.modifier,
        }) && !cell.symbol.trim().is_empty();
        if faint != dim {
            text.push_str(if faint { "«" } else { "»" });
            dim = faint;
        }
        text.push_str(&cell.symbol);
    }
    text.trim_end().to_owned()
}

/// Prints the settled screens around the caret.
#[test]
#[ignore = "needs a recording"]
fn box_dump() {
    let around: u16 = std::env::var("BOX_AROUND")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(2);
    let only = std::env::var("BOX_CASE").unwrap_or_default();
    for path in std::env::var("BOX_LOGS")
        .unwrap_or_default()
        .split_whitespace()
    {
        let Some(recording) = read(path) else {
            println!("cannot read {path}");
            continue;
        };
        println!("== {}", recording.head);
        let mut before: Vec<String> = Vec::new();
        for step in &recording.steps {
            if !only.is_empty() && step.case != only {
                continue;
            }
            let mut shown = String::new();
            if let Some(cursor) = &step.frame.cursor {
                let at =
                    usize::from(cursor.y) * usize::from(step.frame.width) + usize::from(cursor.x);
                let under = step
                    .frame
                    .cells
                    .get(at)
                    .map(|cell| (cell.symbol.clone(), cell.modifier));
                shown = format!(
                    "{},{} {} {under:?}",
                    cursor.x,
                    cursor.y,
                    if cursor.visible { "shown" } else { "hidden" }
                );
            }
            println!("-- {} {:?} {shown}", step.case, step.token);
            if std::env::var_os("BOX_SHADE").is_some()
                && let Some(cursor) = &step.frame.cursor
            {
                let width = usize::from(step.frame.width);
                let cells = step.frame.cells.iter().skip(usize::from(cursor.y) * width);
                let mut runs: Vec<(usize, u32)> = Vec::new();
                for (x, cell) in cells.take(width).enumerate() {
                    if runs.last().is_none_or(|run| run.1 != cell.bg) {
                        runs.push((x, cell.bg));
                    }
                }
                println!("   backgrounds from column: {runs:?}");
            }
            let (low, high) = step.frame.cursor.as_ref().map_or((0, 0), |c| {
                (
                    c.y.saturating_sub(around),
                    (c.y + around + 1).min(step.frame.height),
                )
            });
            for y in low..high {
                let text = row(&step.frame, y);
                if before.get(usize::from(y)) != Some(&text) {
                    println!("{y:>3}|{text}");
                }
            }
            before = (0..step.frame.height)
                .map(|y| row(&step.frame, y))
                .collect();
        }
    }
}

/// The key a token of the recorder stands for.
pub(crate) fn key(token: &str) -> Option<Key> {
    if let Some(text) = token.strip_prefix("t:") {
        return Some(Key::Text(text.to_owned()));
    }
    if let Some(text) = token.strip_prefix("paste:") {
        return Some(Key::Paste(text.to_owned()));
    }
    let mut mods = Mods::NONE;
    let mut parts: Vec<&str> = token.split('-').collect();
    let name = parts.pop()?;
    for part in parts {
        match part {
            "s" => mods.shift = true,
            "c" => mods.ctrl = true,
            "a" => mods.alt = true,
            _ => return None,
        }
    }
    let named = match name {
        "bs" => Named::Backspace,
        "delete" => Named::Delete,
        "down" => Named::Down,
        "end" => Named::End,
        "enter" => Named::Enter,
        "esc" => Named::Esc,
        "home" => Named::Home,
        "left" => Named::Left,
        "right" => Named::Right,
        "tab" => Named::Tab,
        "up" => Named::Up,
        _ => return Some(Key::Chord(name.chars().next()?, mods)),
    };
    Some(Key::Named(named, mods))
}

/// The text rows of the box as strings, and the caret, both from the text's
/// first cell; found by the box's own marks only.
fn shown(frame: &FrameData, claude: bool) -> Option<(Vec<String>, (u16, u16))> {
    let first = |y: u16| {
        row(frame, y)
            .chars()
            .find(|c| !matches!(c, '«' | '»'))
            .unwrap_or(' ')
    };
    let caret = caret(frame)?;
    let mut top = caret.1;
    let sigil = |c: char| matches!(c, '❯' | '›' | '!' | '>');
    while !sigil(first(top)) {
        top = top.checked_sub(1)?;
    }
    let mut bottom = top;
    if claude {
        while first(bottom) != '─' {
            bottom += 1;
        }
    } else {
        // The last blank row above the last lines on the screen.
        bottom = frame.height;
        while bottom > 0 && row(frame, bottom - 1).is_empty() {
            bottom -= 1;
        }
        while bottom > 0 && !row(frame, bottom - 1).is_empty() {
            bottom -= 1;
        }
        bottom = bottom.checked_sub(1)?;
    }
    let mut rows = Vec::new();
    for y in top..bottom {
        let mut text = String::new();
        for x in 2..frame.width {
            let cell = frame
                .cells
                .get(usize::from(y) * usize::from(frame.width) + usize::from(x))?;
            let style = crate::Style {
                fg: cell.fg,
                bg: cell.bg,
                modifier: cell.modifier,
            };
            if cell.skip {
                continue;
            }
            text.push_str(if crate::field::faint(style) || cell.symbol.is_empty() {
                " "
            } else {
                &cell.symbol
            });
        }
        rows.push(text.trim_end().to_owned());
    }
    Some((rows, (caret.0.checked_sub(2)?, caret.1 - top)))
}

fn caret(frame: &FrameData) -> Option<(u16, u16)> {
    let mut grid = crate::grid::Grid::default();
    grid.read(&Pane::whole(frame));
    grid.caret.map(|caret| (caret.x, caret.y))
}

/// The layout model against every settled screen of the recordings.
#[test]
#[ignore = "needs a recording"]
fn box_model() {
    let mut total = (0, 0, 0);
    for path in std::env::var("BOX_LOGS")
        .unwrap_or_default()
        .split_whitespace()
    {
        let Some(recording) = read(path) else {
            println!("cannot read {path}");
            continue;
        };
        let claude = recording.head.contains("claude");
        let cols = field(&recording.head, "cols").unwrap_or(0);
        let manner = Manner {
            rule: if claude { Rule::Words } else { Rule::Breaks },
            width: cols.saturating_sub(if claude { 4 } else { 3 }),
            old: ["\"2.0.", "\"2.1.55\""]
                .iter()
                .any(|version| recording.head.contains(version)),
            single: false,
            packed: false,
        };
        let mut state = Some(State::default());
        let mut before = None;
        let (mut late, mut other) = (0, 0);
        let mut case = "";
        let (mut same, mut silent, mut wrong) = (0, 0, 0);
        for step in &recording.steps {
            // The view of agents has rules of its own.
            let agents = (0..step.frame.height).any(|y| {
                let text = row(&step.frame, y).replace(['«', '»'], "");
                text.contains("enter to create") || text.contains("enter to return")
            });
            if agents {
                other += 1;
                state = None;
                continue;
            }
            if step.token == "clear" || step.token.is_empty() {
                state = Some(State::default());
                continue;
            }
            if step.case != case {
                case = &step.case;
                state = Some(State::default());
            }
            let Some(key) = key(&step.token) else {
                println!("unknown key {}", step.token);
                continue;
            };
            let key = crate::boxkeys::newline(&key, manner).unwrap_or(key);
            let known = state.is_some();
            state = state.and_then(|state| press(&state, &key, manner, crate::Style::default()).1);
            if known && state.is_none() && std::env::var_os("BOX_SILENT").is_some() {
                println!("silent from {} {:?}", step.case, step.token);
            }
            let Some(now) = &state else {
                silent += 1;
                continue;
            };
            let rows = crate::wrap::rows(&now.line.glyphs, manner.rule, manner.width);
            let Some(rows) = rows else {
                silent += 1;
                continue;
            };
            let mut text = vec![String::new(); usize::from(rows.count)];
            for (glyph, place) in now.line.glyphs.iter().zip(&rows.glyphs) {
                if let Some(slot) = place.and_then(|place| text.get_mut(usize::from(place.1))) {
                    slot.push_str(glyph.sym.as_str());
                }
            }
            for text in &mut text {
                text.truncate(text.trim_end().len());
            }
            let model = (
                text,
                rows.carets.get(now.line.caret).copied().unwrap_or_default(),
            );
            let real = shown(&step.frame, claude);
            if real.as_ref() == Some(&model) {
                same += 1;
                before = Some(model);
            } else if real.is_some() && real == before {
                // The key's own frame came after the recorder went on.
                late += 1;
            } else {
                wrong += 1;
                if wrong < 6 {
                    println!(
                        "DIFFERS {path} {} {:?}\n  model {:?}\n  real  {:?}",
                        step.case, step.token, model, real
                    );
                }
                // One difference is told once.
                state = None;
            }
        }
        println!(
            "{path}: {same} same, {silent} silent, {late} late, {other} in another view, {wrong} differ"
        );
        total = (total.0 + same, total.1 + silent, total.2 + wrong);
    }
    println!(
        "all: {} same, {} silent, {} differ",
        total.0, total.1, total.2
    );
    assert_eq!(total.2, 0);
}

/// What one lag gave: keys shown right, keys not shown, keys with a wrong
/// cell, keys with only a wrong caret.
#[derive(Default)]
struct Tally {
    right: u32,
    silent: u32,
    wrong: u32,
    caret: u32,
    /// Keys that were not drawn while an older guess no longer held.
    stale: u32,
}

/// The whole engine on the recordings: every key at once, every screen
/// `BOX_LAG` keys later, and each guess against the screen that key made.
#[test]
#[ignore = "needs a recording"]
fn box_engine() {
    let lags = std::env::var("BOX_LAG").unwrap_or_else(|_| "1 3".to_owned());
    let mut wrong = 0;
    for path in std::env::var("BOX_LOGS")
        .unwrap_or_default()
        .split_whitespace()
    {
        let Some(recording) = read(path) else {
            println!("cannot read {path}");
            continue;
        };
        for lag in lags.split_whitespace().filter_map(|lag| lag.parse().ok()) {
            let tally = drive(&recording.steps, lag, path);
            println!(
                "{path} lag {lag}: {} right, {} silent, {} stale, {} wrong, {} wrong caret",
                tally.right, tally.silent, tally.stale, tally.wrong, tally.caret
            );
            wrong += tally.wrong;
        }
    }
    assert_eq!(wrong, 0);
}

fn drive(steps: &[Step], lag: usize, path: &str) -> Tally {
    const GAP: Duration = Duration::from_millis(120);
    let quiet = std::env::var_os("BOX_QUIET").is_some();
    let mut tally = Tally::default();
    let mut engine = Engine::new();
    let mut now = Duration::from_secs(1);
    let mut late: VecDeque<&FrameData> = VecDeque::new();
    let hint = Hint::default();
    let mut told = 0;
    for step in steps {
        let show = |engine: &mut Engine, now: Duration, frame: &FrameData| {
            engine.tick(now);
            let shown = engine.frame(now, &Pane::whole(frame), hint);
            assert!(shown.is_ok());
        };
        let key = key(&step.token).filter(|_| step.token != "clear" && !step.token.is_empty());
        let Some(key) = key else {
            // Everything typed arrives; then the box is emptied.
            for frame in late.drain(..) {
                now += Duration::from_millis(120);
                show(&mut engine, now, frame);
            }
            now += Duration::from_secs(3);
            engine.tick(now);
            engine.key(now, &Key::Other);
            for wait in [100, 3000, 3000] {
                now += Duration::from_millis(wait);
                show(&mut engine, now, &step.frame);
            }
            continue;
        };
        let drawn = engine.counters().drawn;
        now += GAP;
        engine.key(now, &key);
        late.push_back(&step.frame);
        let truth = &step.frame;
        let cell = |x: u16, y: u16| {
            let at = usize::from(y) * usize::from(truth.width) + usize::from(x);
            truth.cells.get(at).map(|cell| cell.symbol.as_str())
        };
        let bad = engine.overlay().and_then(|overlay| {
            overlay
                .cells
                .iter()
                .find(|guess| {
                    let real = cell(guess.x, guess.y).unwrap_or("").trim();
                    let faint = truth
                        .cells
                        .get(usize::from(guess.y) * usize::from(truth.width) + usize::from(guess.x))
                        .is_some_and(|cell| {
                            crate::field::faint(crate::Style {
                                fg: cell.fg,
                                bg: cell.bg,
                                modifier: cell.modifier,
                            })
                        });
                    guess.symbol.trim() != real && !(faint && guess.symbol.trim().is_empty())
                })
                .cloned()
        });
        let caret = engine.overlay().and_then(|overlay| overlay.caret);
        let shown = engine.counters().drawn > drawn;
        if bad.is_some() && !shown {
            tally.stale += 1;
        } else if let Some(bad) = bad {
            tally.wrong += 1;
            told += 1;
            if told < 40 && !quiet {
                println!(
                    "WRONG {path} lag {lag} {} {:?}: {},{} drew {:?}, is {:?}; row {:?}",
                    step.case,
                    step.token,
                    bad.x,
                    bad.y,
                    bad.symbol,
                    cell(bad.x, bad.y),
                    row(truth, bad.y)
                );
            }
        } else if caret.is_none() || !shown {
            tally.silent += 1;
            if std::env::var_os("BOX_SILENT").is_some() {
                println!("silent lag {lag} {} {:?}", step.case, step.token);
            }
        } else if caret != self::caret(truth) {
            tally.caret += 1;
            told += 1;
            if told < 40 && !quiet {
                println!(
                    "CARET {path} lag {lag} {} {:?}: {:?}, is {:?}",
                    step.case,
                    step.token,
                    caret,
                    self::caret(truth)
                );
            }
        } else {
            tally.right += 1;
        }
        if late.len() >= lag
            && let Some(frame) = late.pop_front()
        {
            now += Duration::from_millis(1);
            show(&mut engine, now, frame);
        }
    }
    tally
}
