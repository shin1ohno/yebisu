//! Whose text may be written down (docs/device-session.md, rule 5).
use super::State;
use crate::device_check::practice;
use yebisu_check::event::Field;

/// Whether an event may carry a text of `field` while the terminal on the
/// screen is connected to `target`. `content` is all the field holds with the
/// text in it, `shown` what the session itself put on the screen, `saved` the
/// names of the saved hosts.
///
/// - What belongs to a host (its terminal, a search in it, a name on it) only
///   for a practice host. A key typed while nothing takes text may be meant for
///   that host too, so it follows the same rule.
/// - yebisu's own fields always, unless a saved host is named.
/// - A form for a host's address or a file on it only a text without Latin
///   letters and digits, which names no host, or the text the session asked
///   for, as far as it is typed.
pub(crate) fn may_record(
    field: Field,
    target: &str,
    content: &str,
    shown: &[String],
    saved: &[String],
) -> bool {
    match field {
        Field::Terminal | Field::Find | Field::Rename | Field::Nowhere => {
            practice::name(target).is_some()
        }
        Field::Palette | Field::Search | Field::Settings => !names_saved(content, saved),
        Field::HostForm | Field::SettingsFile => {
            !content.chars().any(|c| c.is_ascii_alphanumeric())
                || shown.iter().any(|shown| shown.starts_with(content))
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
    pub(super) fn aim(&mut self, whose: &Whose<'_>) {
        if let Some(target) = whose.target
            && self.target != target
        {
            self.target = target.to_owned();
        }
    }
}

/// Whether `text` names a saved host of the owner.
pub(super) fn names_saved(text: &str, saved: &[String]) -> bool {
    saved.iter().any(|name| text.contains(name.as_str()))
}

/// Every name of the saved hosts: the address, the host in it, its first label
/// and the name shown for it. Practice hosts are not the owner's.
pub(super) fn saved_names<'a>(hosts: impl Iterator<Item = (&'a str, String)>) -> Vec<String> {
    let mut names = Vec::new();
    for (address, display) in hosts.filter(|(address, _)| practice::name(address).is_none()) {
        let host = address.rsplit_once('@').map_or(address, |(_, host)| host);
        let label = host.split(['.', ':']).next().unwrap_or(host);
        for name in [address, host, label, display.as_str()] {
            // Two letters are in half of all words and would withhold them.
            if name.chars().count() > 2 && !names.iter().any(|known| known == name) {
                names.push(name.to_owned());
            }
        }
    }
    names
}
