//! What people typed and when: a keystroke file of Dhakal et al.,
//! "Observations on Typing from 136 Million Keystrokes" (CHI 2018).

use crate::{Error, Result, keys};
use sheprd_backend::{ClientKeyCode, ClientPaneInputEvent};
use std::path::Path;

/// Longer pauses are cut to this: thinking is not typing.
const LONGEST: u64 = 4_000_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sentence {
    /// What the person was asked to type.
    pub asked: String,
    /// Time since the key before (0 for the first) and the key.
    pub presses: Vec<(u64, ClientPaneInputEvent)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Typist {
    pub id: String,
    pub sentences: Vec<Sentence>,
}

struct Stroke {
    section: String,
    asked: String,
    /// 0 when the file has it rounded to a power of ten.
    press: u64,
    release: u64,
    letter: String,
    code: u32,
}

impl Typist {
    pub fn read(path: &Path) -> Result<Self> {
        let bytes = std::fs::read(path).map_err(Error::at(path))?;
        // The files are Latin-1: every byte is one character.
        let text: String = bytes.into_iter().map(char::from).collect();
        Self::parse(&text)
            .ok_or_else(|| Error::Script(format!("{} holds no keystrokes", path.display())))
    }

    pub fn parse(text: &str) -> Option<Self> {
        let mut lines = text.lines();
        let names: Vec<&str> = lines.next()?.split('\t').collect();
        let column = |name: &str| names.iter().position(|found| *found == name);
        let (id, section, asked) = (
            column("PARTICIPANT_ID")?,
            column("TEST_SECTION_ID")?,
            column("SENTENCE")?,
        );
        let (press, release) = (column("PRESS_TIME")?, column("RELEASE_TIME")?);
        let (letter, code) = (column("LETTER")?, column("KEYCODE")?);
        let mut typist = None;
        let mut strokes: Vec<Stroke> = Vec::new();
        for line in lines {
            let fields: Vec<&str> = line.split('\t').collect();
            let field = |index: usize| fields.get(index).copied().unwrap_or_default();
            let at = field(press).parse().unwrap_or(0);
            typist.get_or_insert_with(|| field(id).to_owned());
            strokes.push(Stroke {
                section: field(section).to_owned(),
                asked: field(asked).to_owned(),
                press: at,
                release: field(release).parse().unwrap_or(at),
                letter: field(letter).to_owned(),
                code: field(code).trim().parse().unwrap_or(0),
            });
        }
        let sentences = strokes
            .chunk_by(|a, b| a.section == b.section)
            .filter_map(sentence)
            .collect::<Vec<_>>();
        Some(Self {
            id: typist?,
            sentences,
        })
        .filter(|typist| !typist.sentences.is_empty())
    }

    /// The person's own times between two keys, in the order they came.
    pub fn intervals(&self) -> Vec<u64> {
        self.sentences
            .iter()
            .flat_map(|sentence| sentence.presses.iter().skip(1).map(|(gap, _)| *gap))
            .collect()
    }
}

/// `None` when a key's time is lost: the rest is no longer what was typed.
fn sentence(strokes: &[Stroke]) -> Option<Sentence> {
    if strokes.iter().any(|stroke| stroke.press == 0) {
        return None;
    }
    let mut order: Vec<&Stroke> = strokes.iter().collect();
    order.sort_by_key(|stroke| stroke.press);
    let held = |name: &str, code: u32, at: u64| {
        order.iter().any(|stroke| {
            (stroke.letter == name || stroke.code == code)
                && stroke.press < at
                && at <= stroke.release
        })
    };
    let mut presses = Vec::new();
    let mut last = None;
    for stroke in &order {
        // Browser shortcuts were not typing.
        if held("CTRL", 17, stroke.press) || held("ALT", 18, stroke.press) {
            continue;
        }
        let Some(event) = event(stroke, held("SHIFT", 16, stroke.press)) else {
            continue;
        };
        let gap = last.map_or(0, |last| (stroke.press - last) * 1000);
        presses.push((gap.min(LONGEST), event));
        last = Some(stroke.press);
    }
    (!presses.is_empty()).then(|| Sentence {
        asked: order
            .first()
            .map(|stroke| stroke.asked.clone())
            .unwrap_or_default(),
        presses,
    })
}

fn event(stroke: &Stroke, shift: bool) -> Option<ClientPaneInputEvent> {
    let mut letters = stroke.letter.chars();
    if let (Some(c), None) = (letters.next(), letters.next())
        && (c.is_ascii_graphic() || c == ' ' || c.is_alphabetic())
    {
        return Some(keys::text(c));
    }
    let named = match stroke.letter.to_ascii_uppercase().as_str() {
        "ARW_DOWN" => ClientKeyCode::Down,
        "ARW_LEFT" => ClientKeyCode::Left,
        "ARW_RIGHT" => ClientKeyCode::Right,
        "ARW_UP" => ClientKeyCode::Up,
        "BKSP" => ClientKeyCode::Backspace,
        "DELETE" => ClientKeyCode::Delete,
        "END" => ClientKeyCode::End,
        "HOME" => ClientKeyCode::Home,
        // Some browsers did not report the character, only the key.
        "" => return from_code(stroke.code, shift),
        _ => return None,
    };
    Some(keys::key(named, 0))
}

/// The character of a JavaScript key code on a US keyboard.
fn from_code(code: u32, shift: bool) -> Option<ClientPaneInputEvent> {
    const DIGITS: [char; 10] = [')', '!', '@', '#', '$', '%', '^', '&', '*', '('];
    let c = u8::try_from(code).ok()?;
    let pick = |plain, shifted| Some(if shift { shifted } else { plain });
    let typed = match c {
        8 => return Some(keys::key(ClientKeyCode::Backspace, 0)),
        b' ' => Some(' '),
        b'0'..=b'9' => pick(char::from(c), DIGITS[usize::from(c - b'0')]),
        b'A'..=b'Z' => pick(char::from(c.to_ascii_lowercase()), char::from(c)),
        96..=105 => Some(char::from(c - 96 + b'0')),
        186 => pick(';', ':'),
        187 => pick('=', '+'),
        188 => pick(',', '<'),
        189 => pick('-', '_'),
        190 => pick('.', '>'),
        191 => pick('/', '?'),
        192 => pick('`', '~'),
        219 => pick('[', '{'),
        220 => pick('\\', '|'),
        221 => pick(']', '}'),
        222 => pick('\'', '"'),
        _ => None,
    };
    typed.map(keys::text)
}

#[cfg(test)]
#[path = "typist_tests.rs"]
mod tests;
