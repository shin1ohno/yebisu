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

/// Between the options of a question (`Asked::words`).
const OPTIONS: &str = "\u{1f}";

/// A question on the terminal. The numbers are places in the lines it was
/// read from.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Asked {
    /// None when free text is asked for.
    pub(crate) options: Vec<Choice>,
    /// The first line of the options, or the line that takes the text.
    pub(crate) above: usize,
    /// The line after the last option.
    pub(crate) below: usize,
    /// The first line of the last paragraph above the options.
    pub(crate) from: usize,
}

impl Asked {
    /// The words that make this question this one: its options, without the
    /// mark before the one picked now, which moves; else its text. The lines
    /// above the options can be in sight once and not the next time.
    pub(crate) fn words(&self, lines: &[Words]) -> String {
        if self.options.is_empty() {
            let end = self.above.min(lines.len());
            return super::picture::join(lines[self.from.min(end)..end].iter());
        }
        let words = self.options.iter().map(|option| option.words.as_str());
        words.collect::<Vec<_>>().join(OPTIONS)
    }
}

/// `❯ 2. Yes, and ...` -> (2, "Yes, and ...")
fn option(line: &str) -> Option<(usize, &str)> {
    let line = line.trim_start_matches(|c: char| {
        c.is_whitespace() || matches!(c, '❯' | '›' | '>' | '│' | '•' | '●' | '\u{fffd}')
    });
    let digits = line.len() - line.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    let number = line.get(..digits)?.parse().ok()?;
    let words = line.get(digits..)?.strip_prefix(['.', ')'])?;
    let words = words.trim_end_matches(['│', ' ']).trim();
    (!words.is_empty()).then_some((number, words))
}

/// An agent that says so is at work and asks nothing.
fn at_work(lines: &[Words]) -> bool {
    let last = lines.len().saturating_sub(8);
    lines[last..]
        .iter()
        .any(|line| line.text.contains("esc to interrupt") || line.text.contains("(esc to cancel"))
}

/// The last list of options on the terminal, if nothing followed it.
pub(crate) fn asked(lines: &[Words]) -> Option<Asked> {
    let mut found: Option<(Asked, f32)> = None;
    for (index, line) in lines.iter().enumerate() {
        match (option(&line.text), &mut found) {
            (Some((1, words)), _) => {
                let asked = Asked {
                    options: vec![Choice {
                        key: "1".into(),
                        words: words.into(),
                    }],
                    above: index,
                    below: index + 1,
                    from: paragraph(lines, index),
                };
                found = Some((asked, line.contrast));
            }
            (Some((number, words)), Some((asked, ink))) if number == asked.options.len() + 1 => {
                asked.below = index + 1;
                *ink = ink.min(line.contrast);
                asked.options.push(Choice {
                    key: number.to_string(),
                    words: words.into(),
                });
            }
            // A long option goes on in the next line; a fainter line explains
            // it, or says which keys work.
            (None, Some((asked, ink))) if index == asked.below => {
                if line.contrast > *ink * 0.8 && line.text.chars().any(char::is_alphanumeric) {
                    if let Some(choice) = asked.options.last_mut() {
                        choice.words.push(' ');
                        choice
                            .words
                            .push_str(line.text.trim_end_matches(['│', ' ']).trim());
                    }
                }
                asked.below = index + 1;
            }
            _ => {}
        }
    }
    let (asked, _) = found?;
    let last = asked.options.len() > 1 && lines.len() - asked.below <= 4;
    (last && !at_work(lines)).then_some(asked)
}

/// The terminal ends with options of which the first is not in sight.
pub(crate) fn begins_above(lines: &[Words]) -> bool {
    let numbers = lines.iter().filter_map(|l| option(&l.text));
    let first = numbers.map(|(number, _)| number).next();
    first.is_some_and(|number| (2..=9).contains(&number)) && !at_work(lines)
}

/// Where an agent takes text: a mark near the end, before what is typed.
fn input_line(lines: &[Words]) -> Option<usize> {
    let near = lines.len().saturating_sub(6);
    let takes = |line: &Words| line.text.trim_start().starts_with(['›', '❯', '>']);
    Some(near + lines[near..].iter().rposition(takes)?)
}

/// An agent that has stopped and waits for something to be written.
pub(crate) fn awaits_text(lines: &[Words]) -> bool {
    !at_work(lines) && input_line(lines).is_some()
}

/// The line on which an agent takes text, if the words above it are ones the
/// owner means to answer with text.
pub(crate) fn asked_for_text(lines: &[Words], all: &[Meant]) -> Option<Asked> {
    if at_work(lines) {
        return None;
    }
    let above = input_line(lines)?;
    let from = paragraph(lines, above);
    let text = super::picture::join(lines[from..above].iter());
    meant(all, &text)?.text.as_ref()?;
    Some(Asked {
        options: Vec::new(),
        above,
        below: above,
        from,
    })
}

/// The first line of the paragraph that ends before `end`: after an empty
/// line, or at a line that begins with an agent's bullet.
pub(crate) fn paragraph(lines: &[Words], end: usize) -> usize {
    let mut from = end;
    while from > 0 {
        from -= 1;
        let line = &lines[from];
        if line
            .text
            .trim_start()
            .starts_with(['●', '⏺', '•', '◆', '\u{fffd}'])
        {
            break;
        }
        if from > 0 && line.at.centre().1 - lines[from - 1].at.centre().1 > line.size * 2.0 {
            break;
        }
    }
    from
}

/// Letters and digits alone: how print is broken and spaced does not matter.
pub(crate) fn plain(text: &str) -> String {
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
    /// The beginning of it, given as a whole.
    Shorter,
    Longer,
    Exact,
}

/// Without the key a program names behind an option: "No (esc)" -> "No".
fn bare(text: &str) -> &str {
    let text = text.trim_end();
    let start = text.ends_with([')', '）']).then(|| text.rfind(['(', '（']));
    match start.flatten() {
        Some(at) if at > 0 => text[..at].trim_end(),
        _ => text,
    }
}

pub(crate) fn fit(label: &str, want: &str) -> Fit {
    let cut = label.trim_end().ends_with('…') || label.trim_end().ends_with("...");
    let clean = |text: &str| plain(bare(text).trim_end_matches(['…', '.']));
    let (label, want) = (clean(label), clean(want));
    if label.is_empty() || want.is_empty() {
        return Fit::No;
    }
    if cut {
        let agrees = want.starts_with(&label) || label.starts_with(&want);
        return if agrees { Fit::Cut } else { Fit::No };
    }
    // "Yes" alone is not "Yes, and don't ask again".
    let telling = label.chars().count() >= 10;
    if label == want {
        Fit::Exact
    } else if label.contains(&want) {
        Fit::Longer
    } else if telling && want.starts_with(&label) {
        Fit::Shorter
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

/// Whether two questions (`Asked::words`) are one. A key just typed can stand
/// in the line of an option until the agent draws again.
pub(crate) fn same_question(a: &str, b: &str) -> bool {
    let (a, b): (Vec<&str>, Vec<&str>) = (a.split(OPTIONS).collect(), b.split(OPTIONS).collect());
    let alike = a.iter().zip(&b).filter(|(a, b)| same(a, b)).count();
    a.len() == b.len() && alike + usize::from(a.len() > 2) >= a.len()
}

/// Whether two texts are the same to a reader.
pub(crate) fn same(a: &str, b: &str) -> bool {
    plain(a) == plain(b)
}
