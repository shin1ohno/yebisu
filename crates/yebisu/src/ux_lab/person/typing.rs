//! Typing: what is pressed, when, and which slips are repaired.
use super::{Person, Rect};
use std::hash::{DefaultHasher, Hash as _, Hasher as _};

/// Which keyboard the hands use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Keys {
    /// The software keyboard.
    Glass,
    Hardware,
}

/// What one press does to the text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Stroke {
    Insert(String),
    /// The unconverted text of a Japanese phrase so far.
    Mark(String),
    /// Chooses the conversion of the phrase.
    Commit(String),
    Backspace,
}

/// One or more presses with one effect.
#[derive(Clone, Debug)]
pub(crate) struct Press {
    pub(crate) seconds: f64,
    pub(crate) stroke: Stroke,
    /// Fingers on keys, with shift, the key's flicks and conversion.
    pub(crate) touches: usize,
}

fn kana(c: char) -> bool {
    matches!(c, '\u{3040}'..='\u{30ff}')
}

fn kanji(c: char) -> bool {
    matches!(c, '\u{3400}'..='\u{9fff}')
}

/// Parts of `text`: Japanese phrases, each converted at once, and the rest. A
/// phrase ends where hiragana is followed by something else, about where
/// people press the conversion key.
fn phrases(text: &str) -> Vec<(bool, String)> {
    let mut parts: Vec<(bool, String)> = Vec::new();
    let mut last = ' ';
    for c in text.chars() {
        let japanese = kana(c) || kanji(c) || matches!(c, '、' | '。' | '？' | '！' | '「' | '」');
        let turn = matches!(last, '\u{3040}'..='\u{309f}') && !matches!(c, '\u{3040}'..='\u{309f}');
        match parts.last_mut() {
            Some((was, part)) if *was == japanese && !(japanese && turn) => part.push(c),
            _ => parts.push((japanese, c.to_string())),
        }
        last = c;
    }
    parts
}

impl Person {
    /// Seconds a character of plain text takes on `keys`. The measured speeds
    /// belong to the keyboard the type uses; the other one follows S30.
    fn seconds_a_letter(&self, japanese: bool, keys: Keys) -> f64 {
        let a_minute = if japanese {
            self.traits.type_jp_cpm
        } else {
            self.traits.type_en_wpm * 5.0
        };
        let ratio = self.shared.glass_over_keys.value;
        let other = match (self.traits.types_on_glass, keys) {
            (true, Keys::Hardware) => 1.0 / ratio,
            (false, Keys::Glass) => ratio,
            _ => 1.0,
        };
        60.0 / (a_minute * other)
    }

    /// The presses that write `text`. `digits` says whether the software
    /// keyboard has a row of digits, as on a 13-inch iPad. The same person
    /// makes the same slips in the same text, whatever the design.
    pub(crate) fn type_text(&mut self, text: &str, keys: Keys, digits: bool) -> Vec<Press> {
        let mut hasher = DefaultHasher::new();
        text.hash(&mut hasher);
        let id = hasher.finish();
        let times = self.typed.entry(id).or_default();
        *times += 1;
        let mut luck = super::Rng::named(self.seed ^ id, &format!("typing {times}"));
        let cv = self.shared.trial_cv_motor.value;
        let left = match keys {
            Keys::Glass => self.shared.typo_left_glass.value,
            Keys::Hardware => self.shared.typo_left_keys.value,
        };
        // The measured speeds hold with the repairs inside them: three key
        // times for each, and four of five keys are letters.
        let repaired = self.shared.typo_corrected.value;
        let plain = 1.0 / (1.0 + 3.0 * 0.8 * repaired);
        let mut presses = Vec::new();
        for (japanese, part) in phrases(text) {
            let each = self.slow(self.seconds_a_letter(japanese, keys));
            if japanese {
                self.phrase(&part, each, cv, &mut luck, &mut presses);
                continue;
            }
            for c in part.chars() {
                let mut press = |stroke: Stroke, touches: usize| {
                    let seconds = luck.lognormal(each * plain, cv);
                    presses.push(Press {
                        seconds,
                        stroke,
                        touches,
                    });
                };
                let touches = match (keys, c) {
                    (Keys::Hardware, _) | (_, 'a'..='z' | ' ') => 1,
                    (_, '0'..='9') if digits => 1,
                    _ => 2,
                };
                press(Stroke::Insert(c.to_string()), touches);
                let slip = luck.unit();
                if slip >= repaired + left || !c.is_ascii_alphabetic() {
                    continue;
                }
                let wrong = neighbour(c);
                if let Some(last) = presses.last_mut() {
                    last.stroke = Stroke::Insert(wrong.to_string());
                }
                if slip < repaired {
                    for stroke in [Stroke::Backspace, Stroke::Insert(c.to_string())] {
                        let seconds = luck.lognormal(each * plain * 1.5, cv);
                        presses.push(Press {
                            seconds,
                            stroke,
                            touches: 1,
                        });
                    }
                }
            }
        }
        presses
    }

    /// One phrase of Japanese input. S26's clock includes the conversion, so
    /// the whole phrase takes its characters' time; a kanji stands for about
    /// two kana, and the choice of the candidate is one more touch.
    fn phrase(
        &self,
        part: &str,
        each: f64,
        cv: f64,
        luck: &mut super::Rng,
        presses: &mut Vec<Press>,
    ) {
        let count = part.chars().count();
        let share = each * count as f64 / (count + 1) as f64;
        let mut marked = String::new();
        for c in part.chars() {
            marked.push(c);
            presses.push(Press {
                seconds: luck.lognormal(share, cv),
                stroke: Stroke::Mark(marked.clone()),
                touches: if kanji(c) { 2 } else { 1 },
            });
        }
        presses.push(Press {
            seconds: luck.lognormal(share, cv),
            stroke: Stroke::Commit(marked),
            touches: 1,
        });
    }

    /// One known key of a hardware keyboard, the hand already there.
    pub(crate) fn key(&mut self) -> f64 {
        let cv = self.shared.trial_cv_motor.value;
        let seconds = self.luck.motor.lognormal(self.shared.key_gap_s.value, cv);
        self.slow(seconds)
    }
}

/// The key beside `c` on a QWERTY keyboard.
fn neighbour(c: char) -> char {
    const ROWS: [&str; 3] = ["qwertyuiop", "asdfghjkl", "zxcvbnm"];
    let small = c.to_ascii_lowercase();
    ROWS.iter()
        .find_map(|row| {
            let at = row.find(small)?;
            row.get(at + 1..at + 2)
                .or_else(|| row.get(at.wrapping_sub(1)..at))
        })
        .and_then(|found| found.chars().next())
        .unwrap_or(c)
}

/// Where a key of the docked software keyboard is, for a window of this size
/// and a keyboard this tall with its 48 pt row of shortcuts. The layout of a
/// 13-inch iPad has a row of digits; the others show digits in a second plane.
/// Modelled from the keyboard's shape, not measured.
pub(crate) fn key_rect(key: char, window: (f32, f32), height: f32) -> Rect {
    let top = window.1 - height + 48.0;
    let digits = has_digits(window);
    let rows = if digits { 5.0 } else { 4.0 };
    let tall = (height - 48.0) / rows;
    let at = |row: f32, column: f32, columns: f32, wide: f32| {
        let step = window.0 / columns;
        Rect::new(
            column * step + 3.0,
            top + row * tall + 3.0,
            wide * step - 6.0,
            tall - 6.0,
        )
    };
    match key {
        '1'..='9' => {
            let index = key as u32 as f32 - '1' as u32 as f32;
            if digits {
                at(0.0, index + 1.0, 14.5, 1.0)
            } else {
                at(0.0, index, 11.0, 1.0)
            }
        }
        '\n' if digits => at(2.0, 12.7, 14.5, 1.8),
        '\n' => at(1.0, 9.5, 11.0, 1.5),
        // The switch to the plane of digits, bottom left.
        '#' => at(rows - 1.0, 0.2, 11.0, 1.2),
        _ => at(rows - 1.0, 3.0, 11.0, 5.0),
    }
}

/// Whether the software keyboard of this window has a row of digits.
pub(crate) fn has_digits(window: (f32, f32)) -> bool {
    window.0.max(window.1) >= 1300.0
}
