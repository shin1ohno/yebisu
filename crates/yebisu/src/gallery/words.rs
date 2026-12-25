//! Texts of the host, made safe to show, and the gallery's own sentences.
use crate::remote_scene::notice::{is_unseen, reorders};
use yebisu_scene_wire::{GalleryFacts, GalleryItem, GalleryKind};

/// What stands for a letter that nobody would see, or that moves others: the
/// person decides from these texts, so nothing in them may hide.
const ODD: char = '\u{fffd}';

/// A text of the host as it can be shown. Lines stay lines.
pub(super) fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut before = ' ';
    for letter in text.chars() {
        // Emoji are joined by it.
        let joins = letter == '\u{200d}' && !before.is_ascii();
        let shown = match letter {
            '\n' => '\n',
            '\t' => ' ',
            '\r' => continue,
            _ if letter.is_control() || reorders(letter) => ODD,
            _ if is_unseen(letter) && !joins => ODD,
            _ => letter,
        };
        out.push(shown);
        before = letter;
    }
    out.trim().to_owned()
}

/// The same on one line.
pub(super) fn line(text: &str) -> String {
    plain(text).replace('\n', " ")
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
        ..facts
    };
    for tool in &mut facts.tools {
        tool.name = line(&tool.name);
        tool.command = plain(&tool.command);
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
            let command = &tool.command;
            match (tool.name.is_empty(), command.is_empty()) {
                (false, false) => format!(
                    "It wants {}, which is not on {host}. Its documents say: {command}",
                    tool.name
                ),
                (false, true) => format!("It wants {}, which is not on {host}.", tool.name),
                (true, _) => format!("Its documents ask you to run this on {host}: {command}"),
            }
        })
        .collect();
    if is_failure(&item.tried) {
        out.push(format!("{host} tried it: {}", item.tried));
    }
    out
}

#[cfg(test)]
#[path = "words_tests.rs"]
mod tests;
