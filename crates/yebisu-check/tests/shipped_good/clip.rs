//! What a correct app and a careful hand leave behind in the stage `clip`.
use crate::support::{AREA, Tape, painted, rect, tape};
use serde_json::{Value, json};
use yebisu_check::{
    catalog::{
        Catalog, Gesture,
        cycle::{Copies, Cycle, Gives, Key, Round, State},
    },
    checks::Lines,
    event::{
        By, Cells, Event, Found, KeyPhase, Origin, Outcome, Phase, Placement, Pointer, Received,
        Rect, Size, TouchPhase,
    },
};

/// How wide the pane of a [`Tape`] is.
const WIDE: usize = 20;
const PATH: &str = "/practice/paste.png";

pub fn good(id: &str) -> Tape {
    match id {
        "clip.edit_menu" => edit_menu("menu-hard").answer("bare", "copy_dim"),
        "clip.edit_menu_both" => edit_menu("menu-both"),
        "clip.edit_copy" => edit_copy(),
        "clip.hold_paste" => hold_paste(),
        "clip.screenshot" => screenshot(),
        "clip.settings" => settings(),
        "clip.fn" => chords(id).wait(900).answer("held", "with"),
        id => chords(id),
    }
}

/// The hardware keyboard is attached, and the one on the screen is away.
fn start() -> Tape {
    attached().begin().wait(2000)
}

fn attached() -> Tape {
    tape().window(1376.0, 1032.0, 42).add(Event::Keyboard {
        placement: Placement::Hidden,
        frame: Rect::default(),
        hardware: true,
        language: None,
    })
}

/// UIKit's own command, which comes down and up in one call.
fn picks(tape: Tape, chord: &str, runs: &str, gives: impl Fn(Tape) -> Tape) -> Tape {
    let key = |phase: KeyPhase, outcome: Outcome| Event::Key {
        phase,
        chord: chord.into(),
        origin: Origin::Menu,
        outcome,
        usage: None,
        characters: None,
    };
    let ran = key(KeyPhase::Down, Outcome::Command(runs.into()));
    gives(tape.add(ran)).add(key(KeyPhase::Up, Outcome::Swallowed))
}

fn pastes(tape: Tape, text: &str) -> Tape {
    picks(tape, "cmd-v", "paste", |tape| {
        tape.got(Received::Paste(text.into()))
    })
}

fn edit_menu(text: &str) -> Tape {
    pastes(start(), text).wait(1500)
}

fn edit_copy() -> Tape {
    let finger = Pointer::Finger;
    let shot = attached()
        .prints("日本語", 4, 0)
        .begin()
        .wait(2000)
        .on_cell(finger, TouchPhase::Began, 4, 0)
        .wait(600)
        .on_cell(finger, TouchPhase::Moved, 4, 4)
        .add(Event::Selection {
            text: Some("日本語".into()),
            range: true,
        })
        .add(Event::Drawn {
            part: "highlight".into(),
            field: None,
            text: None,
            on: None,
            rect: Some(rect(200.0, 130.0, 48.0, 20.0)),
            whole: true,
            covered: false,
            cells: vec![Cells(4, 0, 5)],
        })
        .wait(200)
        .on_cell(finger, TouchPhase::Ended, 4, 4)
        .wait(2000)
        .add(picture())
        .wait(900);
    picks(shot, "cmd-c", "copy", |tape| tape.clipboard(2, "日本語"))
        .wait(1200)
        .answer("selected", "both_dark")
}

fn picture() -> Event {
    Event::Picture {
        by: By::System,
        file: None,
        parts: Vec::new(),
    }
}

fn gesture(id: &str) -> Gesture {
    let catalog = Catalog::shipped().unwrap_or_else(|error| panic!("{error}"));
    let mut gestures = catalog.gestures.into_iter();
    gestures
        .find(|gesture| gesture.id == id)
        .unwrap_or_else(|| panic!("no gesture {id}"))
}

fn cycle(id: &str) -> Cycle {
    gesture(id)
        .cycle
        .unwrap_or_else(|| panic!("{id} has no cycle"))
}

fn hold_paste() -> Tape {
    let cycle = cycle("clip.hold_paste");
    let asks = cycle.asks.iter().enumerate();
    asks.fold(start(), |tape, (step, ask)| {
        let done = json!(ask.done);
        let text = done["text"].as_str().unwrap_or_default();
        let tape = tape
            .round(step, &ask.name, false)
            .on_cell(Pointer::Finger, TouchPhase::Began, 5, 3)
            .wait(550)
            .add(Event::Menu {
                name: "edit".into(),
                items: vec!["paste".into()],
                id: Some(step as u64),
                picked: None,
                ended: None,
            })
            .on_cell(Pointer::Finger, TouchPhase::Ended, 5, 3)
            .wait(700);
        pastes(tape, text).wait(300).round(step, &ask.name, true)
    })
}

/// Every chord of the cycle, each with what the catalog says it gives.
fn chords(id: &str) -> Tape {
    let cycle = cycle(id);
    let print = json!(gesture(id).prepare);
    let print = print.as_array().into_iter().flatten();
    let text = print
        .filter(|act| act["do"] == "print")
        .find_map(|act| act["text"].as_str().map(str::to_owned));
    let text = text.unwrap_or_else(|| panic!("{id} prints nothing"));
    let begun = attached().prints(&text, 5, 0).begin().wait(1000);
    let rounds = cycle.rounds();
    rounds
        .iter()
        .enumerate()
        .fold(begun, |tape, (step, round)| {
            let Round::Press(key, state) = round else {
                panic!("{id} has keys only")
            };
            let left = rounds.len() - step;
            press(
                set(tape, state),
                (step, left),
                key,
                given(key, state),
                &text,
            )
        })
}

fn set(tape: Tape, state: &State) -> Tape {
    state.iter().fold(tape, |tape, (name, value)| {
        tape.screen(&format!("mode.options.{name}"), value.clone())
    })
}

fn given<'a>(key: &'a Key, state: &State) -> &'a Gives {
    let mut all = key.gives.iter();
    let found = all.find(|gives| {
        let mut when = gives.when.iter();
        when.all(|(name, value)| state.get(name) == Some(value))
    });
    found.unwrap_or_else(|| panic!("{} gives nothing", key.press))
}

/// The round `step`, with `left` still to do before it.
fn press(tape: Tape, (step, left): (usize, usize), key: &Key, gives: &Gives, text: &str) -> Tape {
    let input = gives.input.trim_start_matches("{maybe:");
    let outcome = match gives.runs.as_deref() {
        Some("none") | None if input.is_empty() => Outcome::Swallowed,
        Some("none") | None => Outcome::Terminal,
        Some(name) => Outcome::Command(name.into()),
    };
    let tape = tape
        .round_of(step, &key.press, false, left)
        .wait(300)
        .key_event(&key.press, KeyPhase::Down, outcome);
    let tape = if gives.reads == Some(true) {
        tape.add(Event::PasteboardRead {
            by: "paste".into(),
            got: Some(Found {
                kind: "text".into(),
                size: 9,
                own: true,
            }),
        })
    } else {
        tape
    };
    let tape = match &gives.copies {
        Some(Copies::Block { lines, .. }) => {
            let rows: Vec<char> = text.chars().collect();
            let rows: Vec<String> = rows.chunks(WIDE).map(|row| row.iter().collect()).collect();
            let between = if *lines == Lines::Lines { "\n" } else { "" };
            tape.clipboard(step as i64, &rows.join(between))
        }
        Some(Copies::Text(text)) => tape.clipboard(step as i64, text),
        None => tape,
    };
    let (down, up) = receipts(input);
    let tape = down.into_iter().fold(tape, Tape::got).up(&key.press);
    up.into_iter()
        .fold(tape, Tape::got)
        .wait(160)
        .round_of(step, &key.press, true, left - 1)
        .wait(300)
}

/// What the line of the catalog says, before the key goes up and behind it.
fn receipts(line: &str) -> (Vec<Received>, Vec<Received>) {
    let tokens = line.split('<').skip(1);
    let tokens = tokens.map(|token| token.split('>').next().unwrap_or_default());
    let all = tokens.map(|token| match token.split_once(':') {
        Some(("paste", text)) => Received::Paste(text.into()),
        Some((key, "up")) => Received::Key {
            chord: key.into(),
            phase: KeyPhase::Up,
        },
        _ if token == "image" => Received::Image {
            bytes: 240,
            width: 40,
            height: 30,
        },
        _ => Received::Key {
            chord: token.into(),
            phase: KeyPhase::Down,
        },
    });
    all.partition(|one| {
        !matches!(
            one,
            Received::Key {
                phase: KeyPhase::Up,
                ..
            }
        )
    })
}

fn screenshot() -> Tape {
    let pasted = |tape: Tape, chord: &str, runs: &str| {
        tape.wait(1200)
            .key_event(chord, KeyPhase::Down, Outcome::Command(runs.into()))
            .got(Received::Image {
                bytes: 9999,
                width: 2752,
                height: 2064,
            })
            .got(Received::Paste(PATH.into()))
            .up(chord)
    };
    let screen = Event::Geometry {
        width: 1376.0,
        height: 1032.0,
        columns: 100,
        rows: 42,
        terminal: AREA,
        screen: Some(Size {
            w: 1032.0,
            h: 1376.0,
        }),
        cell: None,
    };
    let shot = attached()
        .add(screen)
        .begin()
        .wait(1500)
        .add(picture())
        .lifecycle(Phase::Inactive)
        .wait(3000)
        .add(Event::Clipboard {
            change: 7,
            text: None,
            types: vec!["other".into(), "public.png".into()],
            own: Some(false),
            put: Some(false),
        })
        .lifecycle(Phase::Active)
        .into_pane("h2/p1");
    pasted(pasted(shot, "cmd-v", "paste"), "cmd-shift-v", "paste_image")
}

fn settings() -> Tape {
    let place = rect(286.0, 400.0, 700.0, 42.0);
    let letters = |tape: Tape| {
        (0..3).fold(tape, |tape, _| {
            tape.wait(90)
                .key_event("a", KeyPhase::Down, Outcome::Field)
                .up("a")
        })
    };
    let field = |tape: Tape, key: &str, then: &dyn Fn(Tape) -> Tape| {
        then(
            tape.wait(250)
                .key_event(key, KeyPhase::Down, Outcome::Field),
        )
        .up(key)
    };
    let focus = |tape: Tape, field: &str, takes: bool| {
        let event: Value = json!({"k": "focus", "field": field, "takes_text": takes});
        tape.add(serde_json::from_value(event).unwrap_or_else(|error| panic!("{error}")))
    };
    let tape = focus(start(), "terminal", true).auto("key_mark", true);
    let tape = field(tape, "cmd-,", &|tape| {
        focus(tape, "settings", false)
            .part("settings", "ipad-key", rect(17.0, 137.0, 998.0, 758.0))
            .part("settings.key_replace", "Replace device key…", place)
    });
    let tape = letters(tape)
        .wait(900)
        .touch(Pointer::Finger, TouchPhase::Began, 600.0, 420.0)
        .touch(Pointer::Finger, TouchPhase::Ended, 600.0, 420.0)
        .add(painted("settings.key_confirm", None, Some(place)));
    let tape = field(letters(tape), "escape", &|tape| {
        tape.gone("settings.key_confirm")
    });
    let tape = field(tape, "escape", &|tape| {
        focus(
            tape.gone("settings.key_replace").gone("settings"),
            "terminal",
            true,
        )
    });
    tape.wait(310).auto("key_kept", true).types("e")
}
