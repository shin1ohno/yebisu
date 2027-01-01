//! What reading the next line of a record needs to know of the lines before
//! it. It is part of the cursor, so every text in it is masked and short.

use super::{Agent, Mask, facts::Turns, find::Found, inherit::Inherit, text::readable};
use serde::{Deserialize, Serialize};
use std::{borrow::Cow, collections::BTreeMap};
use yebisu_recall::model::{Moment, Origin, Record};

/// Characters of a title, as the owner's session search cuts it.
pub(super) const MAX_TITLE: usize = 120;
/// Characters of a path or a name, and the bytes that are masked to cut it
/// there: a secret at the cut must be whole to be known.
const MAX_NAME: usize = 1024;
const NAME_FROM: usize = 8 << 10;
/// Directories of one record that are remembered for the files beside it.
const MAX_PLACES: usize = 32;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Carry {
    /// The first moment in the file: a part of its identity.
    pub created: Moment,
    /// The moment of the last line: a line without one gets it.
    pub last: Moment,
    /// The directory it began in.
    pub cwd: String,
    pub places: Places,
    pub branch: String,
    /// The program's version, and how it was started.
    pub version: String,
    pub entry: String,
    /// What the file says started it, if not its directory.
    pub parent: Option<String>,
    pub title: Title,
    pub turns: Turns,
    pub inherit: Inherit,
}

/// Where the agent worked: a session can go from one directory to another.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Places {
    pub all: Vec<String>,
    /// There were others.
    pub more: bool,
    /// Where it is now.
    pub here: String,
    /// The receiver does not want what happens here.
    #[serde(skip)]
    pub refused: bool,
    /// The last directory as the record writes it, to see quickly that a line
    /// names the same. Not masked, so it stays in memory.
    #[serde(skip)]
    written: String,
}

/// The candidates for a title, best first.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Title {
    /// The person's own name for it.
    pub custom: String,
    /// The program's name for it.
    pub made: String,
    pub summary: String,
    /// What the agent above calls this one's task.
    pub task: String,
    pub first: String,
}

impl Title {
    fn best(&self) -> Option<String> {
        [
            &self.custom,
            &self.made,
            &self.summary,
            &self.task,
            &self.first,
        ]
        .into_iter()
        .find(|title| !title.is_empty())
        .cloned()
    }
}

impl Carry {
    /// The moment of a line: its own, unless it has none, steps back, or is
    /// later than now.
    pub(super) fn step(&mut self, own: Option<Cow<'_, str>>, latest: Moment) -> Moment {
        let own = own
            .and_then(|text| super::clock::moment(&text))
            .filter(|own| *own <= latest);
        self.last = self.last.max(own.unwrap_or_default());
        self.last
    }

    /// The same, but the line's own moment as it is. Lines are not always written in
    /// the order of their moments, and a fact is asked when it happened, not where it
    /// stands.
    pub(super) fn moment(&mut self, own: Option<Cow<'_, str>>, latest: Moment) -> Moment {
        let exact = own.as_deref().and_then(super::clock::moment);
        let stepped = self.step(own, latest);
        exact.filter(|own| *own <= latest).unwrap_or(stepped)
    }

    /// Follows the directory that a line names. True when it is another one
    /// than before: then the receiver has to be asked.
    pub(super) fn moves(&mut self, to: Option<Cow<'_, str>>, mask: &dyn Mask) -> bool {
        let Some(to) = to.filter(|to| !to.is_empty() && *to != self.places.written) else {
            return false;
        };
        let shown = shown_name(&to, mask);
        self.places.written = to.into_owned();
        if self.cwd.is_empty() {
            self.cwd.clone_from(&shown);
        }
        let places = &mut self.places;
        if places.here == shown {
            return false;
        }
        if !places.all.contains(&shown) {
            if places.all.len() < MAX_PLACES {
                places.all.push(shown.clone());
            } else {
                places.more = true;
            }
        }
        places.here = shown;
        true
    }

    pub(super) fn record(&self, found: &Found) -> Record {
        let labels = [
            ("agent", found.agent.name()),
            ("kind", found.kind.name()),
            ("thread", &found.names.thread),
            ("branch", &self.branch),
            ("version", &self.version),
            ("entrypoint", &self.entry),
        ];
        Record {
            origin: match found.agent {
                Agent::Claude => Origin::ClaudeRecord,
                Agent::Codex => Origin::CodexRecord,
            },
            session: found.names.address.clone(),
            address: found.names.address.clone(),
            created: self.created,
            name: self.title.best(),
            cwd: self.cwd.clone(),
            labels: labels
                .into_iter()
                .filter(|(_, value)| !value.is_empty())
                .map(|(name, value)| (name.to_owned(), value.to_owned()))
                .collect::<BTreeMap<_, _>>(),
            parent: self.parent.clone().or_else(|| found.names.parent.clone()),
            ..Record::default()
        }
    }
}

/// Fills a name that the record states again on every line, once.
pub(super) fn once(slot: &mut String, value: Option<Cow<'_, str>>, mask: &dyn Mask) {
    if let Some(value) = value
        && slot.is_empty()
        && !value.is_empty()
    {
        *slot = shown_name(&value, mask);
    }
}

/// A path, an id or a name as it may be told and stored.
pub(super) fn shown_name(name: &str, mask: &dyn Mask) -> String {
    let start = &name[..name.floor_char_boundary(NAME_FROM)];
    let mut shown = mask.mask(&readable(start));
    if let Some((end, _)) = shown.char_indices().nth(MAX_NAME) {
        shown.truncate(end);
    }
    shown
}
