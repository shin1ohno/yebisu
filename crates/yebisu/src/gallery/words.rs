//! Texts of the host, made safe to show, and the gallery's own sentences.
use super::setup;
use crate::remote_scene::letters::{MARK, in_order, marked, marked_line};
use yebisu_scene_wire::{GalleryFacts, GalleryItem, GalleryKind};

/// Empty lines one below the other, and spaces one after the other. More is room
/// that the rest could be hidden behind.
const MOST_EMPTY: usize = 4;
const MOST_SPACES: usize = 24;

/// A text of the host as it can be shown. Lines stay lines.
pub(super) fn plain(text: &str) -> String {
    let (mut out, mut empty) = (Vec::new(), 0);
    for line in text.split('\n') {
        let line = plain_line(line);
        empty = if line.trim().is_empty() { empty + 1 } else { 0 };
        if empty <= MOST_EMPTY {
            out.extend(pieces(&line).map(str::to_owned));
        }
    }
    out.join("\n").trim().to_owned()
}

/// In a sentence one space is as good as another.
fn plain_line(line: &str) -> String {
    let mut spaces = 0;
    let spaced = line.chars().filter(|letter| *letter != '\r');
    let spaced = spaced.map(|letter| match letter {
        '\u{3000}' => letter,
        _ if letter.is_whitespace() => ' ',
        _ => letter,
    });
    let few = spaced.filter(|letter| {
        spaces = if letter.is_whitespace() {
            spaces + 1
        } else {
            0
        };
        spaces <= MOST_SPACES
    });
    marked(&few.collect::<String>())
}

/// A text that is run, or what came of it: every line of it, with spaces at their
/// place. Room that the rest could be hidden behind is said instead of left.
pub(super) fn exact(text: &str) -> String {
    fn add_empty(out: &mut Vec<String>, count: usize) {
        if count > MOST_EMPTY {
            out.push(format!("({count} empty lines)"));
        } else {
            out.extend(std::iter::repeat_n(String::new(), count));
        }
    }
    let (mut out, mut empty) = (Vec::new(), 0);
    for line in text.split('\n') {
        let line = line.strip_suffix('\r').unwrap_or(line);
        if line.trim_matches(is_space).is_empty() {
            empty += 1;
            continue;
        }
        add_empty(&mut out, std::mem::take(&mut empty));
        out.push(exact_line(line));
    }
    add_empty(&mut out, empty);
    out.join("\n")
}

/// What a shell takes for a space. Any other one is a letter that looks like it.
const fn is_space(letter: char) -> bool {
    matches!(letter, ' ' | '\t')
}

fn exact_line(line: &str) -> String {
    let line = marked_line(line).replace('\u{3000}', &MARK.to_string());
    let mut out = String::with_capacity(line.len());
    let mut spaces = 0;
    for letter in line.chars() {
        if is_space(letter) {
            spaces += 1;
            continue;
        }
        if spaces > MOST_SPACES {
            out.push_str(&format!("({spaces} spaces)"));
        } else {
            out.extend(std::iter::repeat_n(' ', spaces));
        }
        spaces = 0;
        out.push(letter);
    }
    // With a space behind it, it does not go on with the next line.
    if spaces > 0 && out.ends_with('\\') {
        out.push(MARK);
    }
    out
}

/// Letters of one line that the text system is asked to lay out at once. It does
/// that on the UI thread, and for scripts from right to left its time grows with
/// the square of the length.
const MOST_IN_LINE: usize = 1_000;

/// The line in pieces that are short enough to be laid out.
pub(super) fn pieces(line: &str) -> impl Iterator<Item = &str> {
    let mut rest = Some(line);
    std::iter::from_fn(move || {
        let text = rest.take()?;
        let end = text.char_indices().nth(MOST_IN_LINE).map(|(at, _)| at);
        let (piece, more) = end.and_then(|end| text.split_at_checked(end)).unzip();
        rest = more;
        Some(piece.unwrap_or(text))
    })
}

/// A text that was put together, with no line too long to be laid out.
pub(super) fn fitted(text: &str) -> String {
    let lines: Vec<&str> = text.split('\n').flat_map(pieces).collect();
    lines.join("\n")
}

/// [`plain`] on one line, or on a few where one would be too long.
pub(super) fn line(text: &str) -> String {
    fitted(&plain(text).replace('\n', " "))
}

/// Cleans everything of an item but its key, which the host has to get back as
/// it was.
pub(super) fn item(item: GalleryItem) -> GalleryItem {
    let name = line(&item.name);
    GalleryItem {
        name: if name.is_empty() {
            line(&item.key)
        } else {
            name
        },
        author: line(&item.author),
        summary: line(&item.summary),
        place: line(&item.place),
        tried: line(&item.tried),
        ..item
    }
}

/// Cleans everything but the hash and the path of the picture.
pub(super) fn facts(facts: GalleryFacts) -> GalleryFacts {
    let mut facts = GalleryFacts {
        source: line(&facts.source),
        licence: line(&facts.licence),
        runs: all(facts.runs),
        hosts: all(facts.hosts),
        others: all(facts.others),
        notes: all(facts.notes),
        yours: all(facts.yours),
        left_out: all(facts.left_out),
        steps: facts.steps.into_iter().map(setup::clean).collect(),
        ..facts
    };
    for tool in &mut facts.tools {
        tool.name = line(&tool.name);
        tool.command = fitted(exact(&tool.command).trim());
    }
    facts
}

/// Rows without the empty ones.
pub(super) fn all(texts: Vec<String>) -> Vec<String> {
    let texts = texts.iter().map(|text| plain(text));
    texts.filter(|text| !text.is_empty()).collect()
}

pub(super) fn kind(kind: GalleryKind) -> &'static str {
    match kind {
        GalleryKind::Mod => "Mod",
        GalleryKind::Layout => "Layout",
    }
}

/// "Layout by somebody".
pub(super) fn origin(item: &GalleryItem) -> String {
    let kind = kind(item.kind);
    if item.author.is_empty() {
        kind.to_owned()
    } else {
        format!("{kind} by {}", item.author)
    }
}

/// The state of an entry in a word; nothing for one that is not installed.
pub(super) fn state(item: &GalleryItem, all_stopped: bool) -> Option<&'static str> {
    if !item.installed {
        None
    } else if item.stopped || all_stopped {
        Some("Stopped")
    } else if item.open {
        Some("Open")
    } else if item.update {
        Some("Update")
    } else {
        Some("Installed")
    }
}

/// What a row says to someone who does not see it.
pub(super) fn spoken(item: &GalleryItem, all_stopped: bool) -> String {
    let mut words = format!("{}, {}", item.name, origin(item));
    if let Some(state) = state(item, all_stopped) {
        words = format!("{words}, {state}");
    }
    if !item.summary.is_empty() {
        words = format!("{words}. {}", item.summary);
    }
    words
}

/// Whether the host's last try went wrong, in the host's own word for it.
pub(super) fn is_failure(tried: &str) -> bool {
    tried.starts_with("Fails")
}

/// Why an entry does not work, or not wholly, on this host as it is now.
pub(super) fn obstacles(item: &GalleryItem, facts: &GalleryFacts, host: &str) -> Vec<String> {
    let missing = facts.tools.iter().filter(|tool| tool.missing);
    let mut out: Vec<String> = missing
        .map(|tool| {
            let command = in_order(&tool.command);
            match (tool.name.is_empty(), command.is_empty()) {
                (false, false) => format!(
                    "It wants {}, which is not on {host}. This installs it there: {command}",
                    tool.name
                ),
                (false, true) => format!("It wants {}, which is not on {host}.", tool.name),
                (true, _) => format!("Its documents ask you to run this on {host}: {command}"),
            }
        })
        .collect();
    out.extend(setup::obstacles(&facts.steps, host));
    if is_failure(&item.tried) {
        out.push(format!("{host} tried it: {}", item.tried));
    }
    out
}

#[cfg(test)]
#[path = "words_tests.rs"]
mod tests;
