//! Understanding a question: its options, the words above them, and what the
//! owner means to answer to it. No screen and no time here.
use super::picture::Words;
use crate::ux_lab::goal::Meant;

/// One numbered option as the terminal shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Choice {
    pub(crate) key: String,
    pub(crate) words: String,
}

/// A question on the terminal.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Asked {
    pub(crate) options: Vec<Choice>,
    /// How many of the terminal's lines lie above the options.
    pub(crate) above: usize,
}

/// `❯ 2. Yes, and ...` -> (2, "Yes, and ...")
fn option(line: &str) -> Option<(usize, &str)> {
    let line = line.trim_start_matches(|c: char| {
        c.is_whitespace() || matches!(c, '❯' | '›' | '>' | '│' | '•' | '\u{fffd}')
    });
    let digits = line.len() - line.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    let number = line.get(..digits)?.parse().ok()?;
    let rest = line.get(digits..)?;
    let words = rest.strip_prefix(['.', ')', ' '])?.trim();
    (!words.is_empty()).then_some((number, words))
}

/// The last list of options on the terminal, if nothing followed it.
pub(crate) fn asked(lines: &[Words]) -> Option<Asked> {
    let mut found: Option<Asked> = None;
    let mut last = 0;
    for (index, line) in lines.iter().enumerate() {
        match (option(&line.text), &mut found) {
            (Some((1, words)), _) => {
                last = index;
                found = Some(Asked {
                    options: vec![Choice {
                        key: "1".into(),
                        words: words.into(),
                    }],
                    above: index,
                });
            }
            (Some((number, words)), Some(asked)) if number == asked.options.len() + 1 => {
                last = index;
                asked.options.push(Choice {
                    key: number.to_string(),
                    words: words.into(),
                });
            }
            // A long option goes on in the next line.
            (None, Some(asked)) if index == last + 1 && line.text.trim().len() > 2 => {
                last = index;
                if let Some(choice) = asked.options.last_mut() {
                    choice.words.push(' ');
                    choice.words.push_str(line.text.trim());
                }
            }
            _ => {}
        }
    }
    found.filter(|asked| asked.options.len() > 1 && lines.len() - last <= 4)
}

/// Letters and digits alone: how print is broken and spaced does not matter.
fn plain(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect()
}

/// What the owner means to answer, once `read` was read: the entry whose
/// words were all there. The most telling one wins.
pub(crate) fn meant<'a>(all: &'a [Meant], read: &str) -> Option<&'a Meant> {
    let read = plain(read);
    all.iter()
        .filter(|m| m.after_reading.iter().all(|w| read.contains(&plain(w))))
        .max_by_key(|m| m.after_reading.iter().map(String::len).sum::<usize>())
}

/// How a label fits the option wanted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Fit {
    No,
    /// What can be read agrees, but the end is cut off.
    Cut,
    Longer,
    Exact,
}

pub(crate) fn fit(label: &str, want: &str) -> Fit {
    let cut = label.trim_end().ends_with(['…']) || label.trim_end().ends_with("...");
    let (label, want) = (
        plain(label.trim_end().trim_end_matches(['…', '.'])),
        plain(want),
    );
    let want = want.trim_end_matches('.');
    if cut {
        let agrees = want.starts_with(&label) || label.starts_with(want);
        return if agrees && !label.is_empty() {
            Fit::Cut
        } else {
            Fit::No
        };
    }
    if label == want {
        Fit::Exact
    } else if !want.is_empty() && label.contains(want) {
        Fit::Longer
    } else {
        Fit::No
    }
}

/// The option wanted among `labels`. `Err` when a cut label could be it too.
pub(crate) fn choose<'a>(
    labels: impl Iterator<Item = &'a str>,
    want: &str,
) -> Result<Option<usize>, ()> {
    let fits: Vec<Fit> = labels.map(|label| fit(label, want)).collect();
    let best = fits.iter().copied().max().unwrap_or(Fit::No);
    match best {
        Fit::No => Ok(None),
        Fit::Cut => Err(()),
        _ => Ok(fits.iter().position(|f| *f == best)),
    }
}

/// Splits the label of an answer button: "2 Yes, and ..." -> ("2", "Yes, ...").
pub(crate) fn key_and_words(label: &str) -> (Option<&str>, &str) {
    let label = label.trim();
    match label.split_once(|c: char| c.is_whitespace() || c == '.') {
        Some((key, words)) if key.len() <= 3 && key.chars().all(|c| c.is_ascii_digit()) => {
            (Some(key), words.trim())
        }
        _ => (None, label),
    }
}

/// Whether two texts are the same to a reader.
pub(crate) fn same(a: &str, b: &str) -> bool {
    plain(a) == plain(b)
}
