//! Whose text may be written down (docs/device-session.md, rule 5).
use super::State;
use crate::device_check::{practice, prepared};
use yebisu_check::event::Field;

/// Whether an event may carry a text of `field` while the terminal on the
/// screen is connected to `target`. `content` is all the field holds with the
/// text in it, `shown` what the session itself put on the screen, `saved` the
/// names of the saved hosts ([`saved_names`]), `None` before they are known.
///
/// - What belongs to a host (its terminal, a search in it, a name on it) only
///   for a practice host. A key typed while nothing takes text may be meant for
///   that host too, so it follows the same rule.
/// - The text the session asked for, as far as it is typed, in every field of
///   yebisu's own.
/// - Those fields otherwise unless a saved host is named, or about to be: a
///   name comes letter by letter.
/// - A form for a host's address or a file on it only a text without Latin
///   letters and digits too, which is no address.
pub(crate) fn may_record(
    field: Field,
    target: &str,
    content: &str,
    shown: &[String],
    saved: Option<&[String]>,
) -> bool {
    let asked = || shown.iter().any(|shown| shown.starts_with(content));
    let nameless =
        || saved.is_some_and(|saved| !names_saved(content, saved) && !begins_saved(content, saved));
    match field {
        Field::Terminal | Field::Find | Field::Rename | Field::Nowhere => {
            prepared::named(target).is_some()
        }
        Field::Palette | Field::Search | Field::Settings => asked() || nameless(),
        Field::HostForm | Field::SettingsFile => {
            asked() || (!content.chars().any(|c| c.is_ascii_alphanumeric()) && nameless())
        }
    }
}

/// Whose text a tap brings: the field, and the host the terminal is connected
/// to right now. A host switch is drawn a frame later, and a text of the new
/// host must not pass as one of the old. A field that cannot know its host
/// leaves it out; the last known one stands.
pub(crate) struct Whose<'a> {
    pub(super) field: Field,
    pub(super) target: Option<&'a str>,
}

impl From<Field> for Whose<'_> {
    fn from(field: Field) -> Self {
        Self {
            field,
            target: None,
        }
    }
}

impl State {
    /// [`may_record`] for the running tape.
    pub(super) fn may(&self, field: Field, content: &str) -> bool {
        let saved = self.saved.as_deref();
        may_record(field, &self.target, content, &self.shown, saved)
    }

    /// Whether a fact names a saved host. Without their names any may.
    pub(super) fn names_saved(&self, text: &str) -> bool {
        self.saved
            .as_deref()
            .is_none_or(|saved| names_saved(text, saved))
    }

    /// Adds the names of the hosts saved now. One removed or renamed during
    /// the session stays the owner's, and a late status may still name it.
    pub(super) fn knows(&mut self, names: Vec<String>) {
        let saved = self.saved.get_or_insert_default();
        for name in names {
            if !saved.contains(&name) {
                saved.push(name);
            }
        }
    }

    pub(super) fn aim(&mut self, whose: &Whose<'_>) {
        if let Some(target) = whose.target
            && self.target != target
        {
            self.target = target.to_owned();
        }
    }
}

/// Whether `text` names a saved host of the owner, in any case of letters.
pub(super) fn names_saved(text: &str, saved: &[String]) -> bool {
    let text = text.to_lowercase();
    saved.iter().any(|name| text.contains(name.as_str()))
}

/// Shorter beginnings are in too many words to say that a name is meant.
const BEGINNING: usize = 3;

/// Whether a word of `text` is the beginning of a saved name.
fn begins_saved(text: &str, saved: &[String]) -> bool {
    let text = text.to_lowercase();
    let mut before = None;
    text.char_indices().any(|(at, c)| {
        // Japanese has no spaces, so there every character may begin a name.
        let word = !c.is_ascii_alphanumeric()
            || before.is_none_or(|before: char| !before.is_ascii_alphanumeric());
        before = Some(c);
        let rest = &text[at..];
        word && rest.chars().count() >= BEGINNING && saved.iter().any(|name| name.starts_with(rest))
    })
}

/// Every name of the saved hosts in small letters: the address, the host in
/// it, its first label and the name shown for it. Practice hosts are not the
/// owner's; the prepared one is on his machine, so its address stays a name.
pub(super) fn saved_names<'a>(hosts: impl Iterator<Item = (&'a str, String)>) -> Vec<String> {
    let mut names = Vec::new();
    for (address, display) in hosts.filter(|(address, _)| practice::name(address).is_none()) {
        let host = address.rsplit_once('@').map_or(address, |(_, host)| host);
        let label = host.split(['.', ':']).next().unwrap_or(host);
        for name in [address, host, label, display.as_str()] {
            let name = name.to_lowercase();
            // Two letters are in half of all words and would withhold them.
            if name.chars().count() > 2 && !names.contains(&name) {
                names.push(name);
            }
        }
    }
    names
}
