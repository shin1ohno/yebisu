//! Records as the iPad would leave them, built one motion of the hand at a time.
#![allow(dead_code)] // Each test binary uses its own part.
use serde_json::{Value, json};
use yebisu_check::{
    checks::{Check, Seen, Verdict},
    event::{
        At, Event, Field, KeyPhase, LinkState, Origin, Outcome, Phase, Placement, Pointer,
        Received, Rect, Stamped, TouchPhase, chord,
    },
};

/// A cell of the test terminal, in points.
pub const CELL: f32 = 8.0;
/// Where the test terminal draws.
pub const AREA: Rect = Rect {
    x: 200.0,
    y: 50.0,
    w: 800.0,
    h: 600.0,
};
/// Where its cursor is.
const CURSOR: (f32, f32) = (240.0, 100.0);

pub fn check(json: Value) -> Check {
    match serde_json::from_value(json.clone()) {
        Ok(check) => check,
        Err(error) => panic!("{json}: {error}"),
    }
}

pub fn at(pane: &str) -> At {
    let Some((host, pane)) = pane.split_once('/') else {
        panic!("{pane} is no host/pane")
    };
    At {
        host: host.into(),
        pane: pane.into(),
    }
}

/// Where the characters `start..end` of the marked text are drawn, two cells
/// each.
pub fn drawn(start: usize, end: usize) -> Rect {
    Rect {
        x: CURSOR.0 + start as f32 * 2.0 * CELL,
        y: CURSOR.1,
        w: (end - start).max(1) as f32 * 2.0 * CELL,
        h: 20.0,
    }
}

/// A record under construction; every event comes 5 ms after the one before.
#[derive(Clone)]
pub struct Tape {
    pub events: Vec<Stamped>,
    pub start: usize,
    ms: u64,
    pane: String,
}

/// An empty record with a gesture on the screen.
pub fn tape() -> Tape {
    Tape {
        events: Vec::new(),
        start: 0,
        ms: 0,
        pane: "h1/p1".into(),
    }
    .begin()
}

impl Tape {
    /// The gesture begins here; what is there already came before it.
    pub fn begin(mut self) -> Self {
        self.start = self.events.len();
        self.add(Event::Gesture {
            id: "g".into(),
            attempt: 1,
        })
    }
    pub fn add(mut self, event: Event) -> Self {
        self.ms += 5;
        self.events.push(Stamped {
            ms: self.ms,
            seq: self.events.len() as u64 + 1,
            event,
        });
        self
    }
    pub fn wait(mut self, ms: u64) -> Self {
        self.ms += ms;
        self
    }
    /// The pane that gets the input from here on.
    pub fn into_pane(mut self, pane: &str) -> Self {
        self.pane = pane.into();
        self
    }
    /// The same record without the events `drop` picks.
    pub fn without(mut self, drop: impl Fn(&Event) -> bool) -> Self {
        self.events.retain(|event| !drop(&event.event));
        self
    }

    pub fn judge(&self, check: &Check) -> Verdict {
        check.judge(&Seen::new(&self.events, self.start).at(self.ms))
    }

    // What a host received.
    pub fn got(self, what: Received) -> Self {
        let at = at(&self.pane);
        self.add(Event::Received { at, what })
    }
    pub fn got_text(self, text: &str) -> Self {
        self.got(Received::Text(text.into()))
    }
    pub fn got_key(self, chord: &str, phase: KeyPhase) -> Self {
        self.got(Received::Key {
            chord: chord.into(),
            phase,
        })
    }

    // The keyboard.
    pub fn key_event(self, chord: &str, phase: KeyPhase, outcome: Outcome) -> Self {
        self.add(Event::Key {
            phase,
            chord: chord.into(),
            origin: Origin::Hardware,
            outcome,
        })
    }
    /// The app sees a key go down; nothing follows by itself.
    pub fn down(self, chord: &str) -> Self {
        self.key_event(chord, KeyPhase::Down, Outcome::Terminal)
    }
    pub fn repeat(self, chord: &str) -> Self {
        self.wait(28)
            .key_event(chord, KeyPhase::Repeat, Outcome::Terminal)
    }
    pub fn up(self, chord: &str) -> Self {
        self.wait(60)
            .key_event(chord, KeyPhase::Up, Outcome::Terminal)
    }
    /// A letter goes down and the input method types it.
    pub fn letter_down(self, letter: char) -> Self {
        let key = chord(&letter.to_string());
        self.wait(100)
            .key_event(&key, KeyPhase::Down, Outcome::InputMethod)
            .commit(&letter.to_string(), false, true)
    }
    /// Letters, one press each.
    pub fn types(self, text: &str) -> Self {
        text.chars().fold(self, |tape, letter| {
            tape.letter_down(letter)
                .got_text(&letter.to_string())
                .up(&chord(&letter.to_string()))
        })
    }
    /// A key the terminal gets as a key.
    pub fn presses(self, chord: &str) -> Self {
        self.wait(100)
            .down(chord)
            .got_key(chord, KeyPhase::Down)
            .up(chord)
    }
    /// A key held for `repeats` repeats in a program that asked for reports.
    pub fn holds(self, chord: &str, repeats: usize) -> Self {
        let tape = self.down(chord).got_key(chord, KeyPhase::Down).wait(500);
        (0..repeats)
            .fold(tape, |tape, _| {
                tape.repeat(chord).got_key(chord, KeyPhase::Repeat)
            })
            .up(chord)
            .got_key(chord, KeyPhase::Up)
    }
    pub fn modifiers(self, ctrl: bool) -> Self {
        self.add(Event::Modifiers {
            ctrl,
            alt: false,
            shift: false,
            cmd: false,
        })
    }

    // The input method.
    pub fn mark(self, text: &str, clause: (usize, usize)) -> Self {
        self.add(Event::Mark {
            field: Field::Terminal,
            text: text.into(),
            selected: Some(clause),
            accepted: true,
        })
    }
    pub fn commit(self, text: &str, composing: bool, accepted: bool) -> Self {
        self.add(Event::Commit {
            field: Field::Terminal,
            text: text.into(),
            composing,
            accepted,
        })
    }
    pub fn discard(self) -> Self {
        self.add(Event::Discard {
            field: Field::Terminal,
            why: "target changed".into(),
        })
    }
    /// UIKit asks where a range is and gets the place it was drawn at.
    pub fn asks(self, start: usize, end: usize) -> Self {
        let place = drawn(start, end);
        self.asks_and_gets(start, end, place)
    }
    pub fn asks_and_gets(self, start: usize, end: usize, offered: Rect) -> Self {
        self.add(Event::Candidate {
            range: (start, end),
            offered,
            painted: Some(drawn(start, end)),
            area: AREA,
        })
    }
    /// Typing a reading: it grows and the caret stays at its end.
    pub fn reading(self, reading: &str) -> Self {
        let mut text = String::new();
        reading.chars().fold(self, |tape, kana| {
            text.push(kana);
            let end = text.encode_utf16().count();
            tape.wait(150).mark(&text, (end, end)).up("k")
        })
    }
    /// The converted sentence with a clause selected long enough to be looked
    /// at, and UIKit asking where it is.
    pub fn clause(self, text: &str, clause: (usize, usize)) -> Self {
        self.wait(300)
            .mark(text, clause)
            .asks(clause.0, clause.1)
            .up("right")
            .wait(900)
    }
    /// Return confirms the marked text and one host gets it.
    pub fn confirm(self, text: &str) -> Self {
        self.wait(200)
            .commit(text, true, true)
            .got_text(text)
            .up("enter")
    }

    // The rest of the iPad.
    pub fn window(self, width: f32, height: f32, rows: u16) -> Self {
        self.add(Event::Geometry {
            width,
            height,
            columns: 100,
            rows,
            terminal: AREA,
        })
    }
    pub fn portrait(self) -> Self {
        self.wait(700).window(1032.0, 1376.0, 60)
    }
    pub fn landscape(self) -> Self {
        self.wait(700).window(1376.0, 1032.0, 42)
    }
    pub fn host(self, did: &str) -> Self {
        self.add(Event::Host {
            host: "h1".into(),
            did: did.into(),
        })
    }
    pub fn tap(self) -> Self {
        let touch = |phase| Event::Touch {
            phase,
            pointer: Pointer::Finger,
            x: 500.0,
            y: 300.0,
        };
        self.wait(400)
            .add(touch(TouchPhase::Began))
            .wait(60)
            .add(touch(TouchPhase::Ended))
    }
    pub fn answer(self, question: &str, choice: &str) -> Self {
        self.wait(800).add(Event::Answer {
            question: question.into(),
            choice: choice.into(),
        })
    }
    pub fn keyboard(self, placement: Placement) -> Self {
        self.add(Event::Keyboard {
            placement,
            frame: Rect::default(),
            hardware: false,
        })
    }
    pub fn screen(self, key: &str, value: Value) -> Self {
        self.add(Event::Screen {
            key: key.into(),
            value,
        })
    }
    pub fn lifecycle(self, phase: Phase) -> Self {
        self.add(Event::Lifecycle { phase })
    }
    pub fn link(self, state: LinkState, generation: u64) -> Self {
        self.add(Event::Link {
            host: "h1".into(),
            state,
            generation,
        })
    }
    pub fn auto(self, name: &str, ok: bool) -> Self {
        self.add(Event::Auto {
            name: name.into(),
            ok,
            detail: "found 2".into(),
        })
    }
}

/// What a case expects of a verdict.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Want {
    Pass,
    Pending,
    Fail,
}

pub fn kind(verdict: &Verdict) -> Want {
    match verdict {
        Verdict::Pass => Want::Pass,
        Verdict::Pending => Want::Pending,
        Verdict::Fail { .. } => Want::Fail,
    }
}

/// A check with records that prove it, break it and say nothing about it.
pub struct Table {
    pub check: Check,
    pub cases: Vec<(&'static str, Want, Tape)>,
}

pub fn table(check: Value, cases: Vec<(&'static str, Want, Tape)>) -> Table {
    Table {
        check: self::check(check),
        cases,
    }
}

impl Table {
    pub fn run(&self) -> Vec<String> {
        self.cases
            .iter()
            .filter_map(|(name, want, tape)| {
                let verdict = tape.judge(&self.check);
                (kind(&verdict) != *want).then(|| {
                    format!(
                        "{}: {name}: wanted {want:?}, got {verdict:?}",
                        json!(self.check)
                    )
                })
            })
            .collect()
    }
}
