//! The words on answer buttons: short, but never so short that two answers
//! look alike or that an answer which outlives its question looks harmless.
use crate::{
    core::ask::{Choice, Press, without_hint},
    shell::{
        measure::{self, Face},
        style::weight,
    },
};

/// The words up to the first comma, bracket, dash or sentence end.
fn clause(label: &str) -> &str {
    let ends = [
        ", ", " (", " - ", " – ", " — ", ". ", "; ", ": ", "、", "。",
    ];
    let end = ends.iter().filter_map(|end| label.find(end)).min();
    let first = label[..end.unwrap_or(label.len())].trim_end_matches(['.', ',']);
    if first.is_empty() { label } else { first }
}

/// "Yes, and don't ask again…": without its scope it reads as wider than it
/// is, never as less. Any other lasting answer keeps every word.
fn lasting(label: &str) -> String {
    let end = label
        .find("ask again")
        .map(|start| start + "ask again".len());
    match end.filter(|end| *end < label.len()) {
        Some(end) => format!("{}…", &label[..end]),
        None => label.to_owned(),
    }
}

/// The same words for the same answer in every question of a known program.
pub(super) fn verbs(choices: &[Choice]) -> Vec<String> {
    let whole = labels(choices, true);
    let verb = |(choice, whole): (&Choice, String)| match choice.short() {
        Some(short) if short.scope.is_empty() => short.word.to_owned(),
        // On a dense card only the word has room; the rest is on demand.
        Some(short) => format!("{}…", short.word),
        None => whole,
    };
    choices.iter().zip(whole).map(verb).collect()
}

/// Every choice's button text. With `short`, the first clause, unless it is
/// also another button's text or what is left out makes the answer last.
pub(super) fn labels(choices: &[Choice], short: bool) -> Vec<String> {
    let whole: Vec<&str> = choices.iter().map(|c| without_hint(&c.label)).collect();
    if !short {
        return whole.into_iter().map(str::to_owned).collect();
    }
    let clauses: Vec<&str> = whole.iter().map(|label| clause(label)).collect();
    choices
        .iter()
        .zip(whole)
        .enumerate()
        .map(|(index, (choice, whole))| {
            let same = |other: usize| clauses[other].eq_ignore_ascii_case(clauses[index]);
            // The first of two equal ones keeps its clause when it has
            // nothing to add: "Yes" beside "Yes, and don't ask again".
            let doubled = (0..clauses.len()).any(|other| other != index && same(other));
            if choice.lasts() {
                lasting(whole)
            } else if doubled && clauses[index].len() < whole.len() {
                whole.to_owned()
            } else {
                clauses[index].to_owned()
            }
        })
        .collect()
}

/// The key drawn before the words; a line prompt's words say it already.
pub(super) fn key(choice: &Choice) -> Option<&str> {
    (choice.press == Press::Key).then_some(choice.key.as_str())
}

/// The width of `text` on a button at `size` points.
pub(super) fn width(text: &str, size: f32) -> f32 {
    measure::width(text, size, Face::Words(weight::MEDIUM))
}

/// Button text as it breaks into rows.
struct Label(Vec<Line>);

/// A line of it. Most have one: a line ends where nobody can tell what stood
/// there in the terminal (`core/ask/rows.rs`).
struct Line {
    /// The widths of its words, and of the space between two.
    words: Vec<f32>,
    space: f32,
    /// Japanese breaks anywhere: the width of all of it.
    whole: Option<f32>,
}

impl Label {
    fn new(text: &str, size: f32) -> Self {
        Self(text.split('\n').map(|line| Line::new(line, size)).collect())
    }

    /// The rows it needs in `room` points.
    fn rows(&self, room: f32) -> usize {
        let rows = self.0.iter().map(|line| line.rows(room));
        rows.fold(0, usize::saturating_add)
    }
}

impl Line {
    fn new(text: &str, size: f32) -> Self {
        let whole = (!text.is_ascii()).then(|| width(text, size));
        let words = text.split(' ').filter(|_| whole.is_none());
        Self {
            words: words.map(|word| width(word, size)).collect(),
            space: width("a a", size) - 2. * width("a", size),
            whole,
        }
    }

    /// The rows it needs in `room` points.
    fn rows(&self, room: f32) -> usize {
        if let Some(whole) = self.whole {
            // A little more, for the ends that wrapping leaves free.
            return (whole * 1.08 / room.max(1.)).ceil() as usize;
        }
        // A word wider than the button would be broken.
        if self.words.iter().any(|word| *word > room) {
            return usize::MAX;
        }
        let mut rows = 1;
        let mut used = 0.;
        for word in &self.words {
            if used > 0. && used + self.space + word > room {
                rows += 1;
                used = *word;
            } else {
                used += word + if used > 0. { self.space } else { 0. };
            }
        }
        rows
    }
}

/// The rows of text a button of `room` points needs for `text`.
pub(super) fn rows(text: &str, size: f32, room: f32) -> usize {
    Label::new(text, size).rows(room)
}

/// The widths of buttons beside each other in `room` points, each at most
/// `most` rows of text high; `None` when they do not fit. Room to spare goes
/// to the first one with `first`, else to all.
pub(super) fn widths(
    words: &[(String, f32)],
    size: f32,
    (room, most): (f32, usize),
    first: bool,
) -> Option<Vec<f32>> {
    const STEP: f32 = 4.;
    let labels: Vec<Label> = words
        .iter()
        .map(|(words, _)| Label::new(words, size))
        .collect();
    let fits = |index: usize, width: f32| labels[index].rows(width - words[index].1);
    let mut widths = vec![super::buttons::BUTTON; words.len()];
    let mut spare = room - widths.iter().sum::<f32>();
    while spare >= STEP {
        let high = (0..words.len()).map(|index| (fits(index, widths[index]), index));
        let (rows, index) = high.max_by_key(|(rows, index)| (*rows, words.len() - index))?;
        // Two rows are as quick to read as one; the others need room too.
        if rows <= 1 || (rows == 2 && widths[index] >= room / words.len() as f32) {
            break;
        }
        widths[index] += STEP;
        spare -= STEP;
    }
    if (0..words.len()).any(|index| fits(index, widths[index]) > most) || spare < 0. {
        return None;
    }
    if first {
        widths[0] += spare;
    } else {
        let share = spare / widths.len() as f32;
        widths.iter_mut().for_each(|width| *width += share);
    }
    Some(widths)
}

/// Whether the choices are one yes and one no with something between: then
/// the first and the last say it all, and the rest opens on demand.
pub(super) fn yes_to_no(choices: &[Choice]) -> bool {
    let starts = |choice: Option<&Choice>, words: &[&str]| {
        choice.is_some_and(|choice| {
            let first = choice.label.to_lowercase();
            let first = first.split([' ', ',', '.']).next().unwrap_or_default();
            words.contains(&first)
        })
    };
    starts(choices.first(), &["allow", "approve", "yes", "はい"])
        && starts(
            choices.last(),
            &["cancel", "deny", "no", "reject", "いいえ"],
        )
}
