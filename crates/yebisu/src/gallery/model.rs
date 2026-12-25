//! What the gallery shows, and what it asked the host for. No GPUI in here: the
//! view draws it, sends what [`Model::questions`] returns and hands over what the
//! host says.
//!
//! The host answers in its own time, or not at all when the connection ends.
//! Nothing is asked twice by itself except for reading: a deed that lost its
//! answer may have been done, and the list tells.
use super::{
    picture::{Part, Picture},
    shelf::{Sent, Shelf},
    words,
};
use yebisu_scene_wire::{ClientControl, GalleryAnswer, GalleryAsk, GalleryFacts, GalleryItem};

const UNKNOWN: &str = "This host answers in a way that yebisu does not know. Update yebisu.";
const CUT_OFF: &str = "The connection ended before the host answered. What came of it is shown \
                       here when the host is back.";

/// What the person can have the host do with one entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Deed {
    Install,
    /// The person approved the content with this hash, and no other.
    Approve {
        hash: String,
    },
    Open {
        way: u16,
    },
    Close,
    Remove,
    Stop,
    Start,
}

impl Deed {
    /// While the host has said nothing yet.
    const fn doing(&self) -> &'static str {
        match self {
            Self::Install => "Asking the host",
            Self::Approve { .. } => "Installing",
            Self::Open { .. } => "Opening",
            Self::Close => "Closing",
            Self::Remove => "Removing",
            Self::Stop => "Stopping",
            Self::Start => "Starting",
        }
    }
}

/// A deed the host works on.
#[derive(Debug)]
pub(super) struct Work {
    id: u32,
    pub(super) key: String,
    pub(super) name: String,
    deed: Deed,
    /// What the host does just now.
    pub(super) words: String,
}

/// The stop switch on its way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Switch {
    id: u32,
    stop: bool,
}

/// What reading an entry told.
#[derive(Debug, Default)]
pub(super) struct Known {
    pub(super) text: String,
    pub(super) needs: Vec<String>,
    pub(super) facts: Box<GalleryFacts>,
}

#[derive(Debug)]
pub(super) enum About {
    /// The host still reads it; what it does just now.
    Reading(String),
    Known(Known),
    /// It cannot be read, and why.
    Failed(String),
}

/// The entry on the screen.
#[derive(Debug)]
pub(super) struct Entry {
    pub(super) item: GalleryItem,
    pub(super) about: About,
    /// The ways to open it, once the host has named them.
    pub(super) ways: Vec<String>,
    pub(super) notes: Vec<String>,
    /// Why the last deed was not done.
    pub(super) failed: Option<String>,
    pub(super) picture: Picture,
    /// It has to be read, or read again.
    unread: bool,
}

impl Entry {
    fn new(item: GalleryItem) -> Self {
        Self {
            item,
            about: About::Reading(String::new()),
            ways: Vec::new(),
            notes: Vec::new(),
            failed: None,
            picture: Picture::default(),
            unread: true,
        }
    }
}

/// Exactly this content waits for the person's word.
#[derive(Debug)]
pub(super) struct Approval {
    pub(super) item: GalleryItem,
    pub(super) statement: String,
    pub(super) needs: Vec<String>,
    pub(super) facts: Box<GalleryFacts>,
    /// The person approved other content a moment ago.
    pub(super) again: bool,
}

/// What lies over the gallery until the person decides.
#[derive(Debug)]
pub(super) enum Card {
    Approval(Approval),
    Remove { key: String, name: String },
}

/// What the view has to do beside drawing.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Effect {
    /// Other rows: the list starts at its top.
    Top,
    /// The host's window shows what the person opened.
    Shown,
    /// To be said even if the person is somewhere else by now.
    Say(String),
    /// A card came up.
    Asks,
    /// The file of a picture is whole.
    Unpack { path: String, bytes: Vec<u8> },
}

#[derive(Debug, Default)]
pub(super) struct Model {
    /// The number of the last question.
    last: u32,
    /// The connection that takes questions.
    connection: Option<u64>,
    pub(super) shelf: Shelf,
    pub(super) entry: Option<Entry>,
    /// Number and key of the entry the host reads.
    reading: Option<(u32, String)>,
    pub(super) work: Option<Work>,
    switch: Option<Switch>,
    /// Why the stop switch did not work.
    pub(super) switch_failed: Option<String>,
    pub(super) card: Option<Card>,
    /// Deeds that were not sent yet.
    outgoing: Vec<ClientControl>,
}

impl Model {
    fn number(&mut self) -> u32 {
        self.last = self.last.wrapping_add(1);
        self.last
    }

    pub(super) fn is_online(&self) -> bool {
        self.connection.is_some()
    }

    /// The connection that stands now, if one does.
    pub(super) fn connect(&mut self, connection: Option<u64>) -> Vec<Effect> {
        if self.connection == connection {
            return Vec::new();
        }
        self.connection = connection;
        self.outgoing.clear();
        self.shelf.lost();
        self.reading = None;
        if let Some(entry) = &mut self.entry {
            entry.unread = true;
            entry.picture.lost();
        }
        if self.switch.take().is_some() {
            self.switch_failed = Some(CUT_OFF.to_owned());
        }
        let work = self.work.take();
        work.map_or_else(Vec::new, |work| self.fail(&work, CUT_OFF.to_owned()))
    }

    /// What has to be sent now. Call it after every change.
    pub(super) fn questions(&mut self) -> Vec<ClientControl> {
        if self.connection.is_none() {
            return Vec::new();
        }
        let mut out = std::mem::take(&mut self.outgoing);
        let id = self.number();
        if let Some(ask) = self.shelf.next(id) {
            out.push(ClientControl::Gallery { id, ask });
        }
        let id = self.number();
        if let Some(entry) = &mut self.entry {
            out.extend(entry.picture.next(id));
            // The host reads one after the other. The ones passed over meanwhile
            // are not asked for.
            if entry.unread && self.reading.is_none() {
                entry.unread = false;
                let key = entry.item.key.clone();
                let id = self.number();
                self.reading = Some((id, key.clone()));
                let ask = GalleryAsk::Details { key };
                out.push(ClientControl::Gallery { id, ask });
            }
        }
        out
    }

    /// The person looks at this entry.
    pub(super) fn select(&mut self, item: GalleryItem) {
        let same = |entry: &Entry| entry.item.key == item.key;
        if !self.entry.as_ref().is_some_and(same) {
            self.entry = Some(Entry::new(item));
        }
    }

    pub(super) fn leave_entry(&mut self) {
        self.entry = None;
    }

    /// Reads the entry again after a failure.
    pub(super) fn read_again(&mut self) {
        if let Some(entry) = &mut self.entry {
            entry.unread = true;
            entry.about = About::Reading(String::new());
        }
    }

    /// Whether the host can take a deed: it does one at a time.
    pub(super) fn is_free(&self) -> bool {
        self.is_online() && self.work.is_none() && self.switch.is_none()
    }

    /// Has the host do something with the entry on the screen.
    pub(super) fn begin(&mut self, deed: Deed) {
        if let Some(entry) = &self.entry {
            let (key, name) = (entry.item.key.clone(), entry.item.name.clone());
            self.begin_with(key, name, deed);
        }
    }

    fn begin_with(&mut self, key: String, name: String, deed: Deed) {
        if !self.is_free() {
            return;
        }
        if let Some(entry) = self.entry_of(&key) {
            entry.failed = None;
            entry.notes.clear();
        }
        let id = self.number();
        let ask = {
            let key = key.clone();
            match &deed {
                Deed::Install => GalleryAsk::Install { key },
                Deed::Approve { hash } => GalleryAsk::Approve {
                    key,
                    hash: hash.clone(),
                },
                Deed::Open { way } => GalleryAsk::Open { key, way: *way },
                Deed::Close => GalleryAsk::Close { key },
                Deed::Remove => GalleryAsk::Remove { key },
                Deed::Stop => GalleryAsk::Stop { key: Some(key) },
                Deed::Start => GalleryAsk::Start { key: Some(key) },
            }
        };
        self.outgoing.push(ClientControl::Gallery { id, ask });
        self.work = Some(Work {
            id,
            key,
            name,
            words: deed.doing().to_owned(),
            deed,
        });
    }

    fn entry_of(&mut self, key: &str) -> Option<&mut Entry> {
        self.entry.as_mut().filter(|entry| entry.item.key == key)
    }

    /// The person wants to remove the entry on the screen; the card asks first.
    pub(super) fn ask_to_remove(&mut self) {
        if let Some(entry) = &self.entry {
            self.card = Some(Card::Remove {
                key: entry.item.key.clone(),
                name: entry.item.name.clone(),
            });
        }
    }

    /// Whether the card's yes can be sent now, and would mean something.
    pub(super) fn can_say_yes(&self) -> bool {
        let is_whole = match &self.card {
            Some(Card::Approval(approval)) => !approval.facts.hash.is_empty(),
            Some(Card::Remove { .. }) => true,
            None => false,
        };
        is_whole && self.is_free()
    }

    pub(super) fn answer_card(&mut self, yes: bool) {
        if yes && !self.can_say_yes() {
            return;
        }
        match self.card.take().filter(|_| yes) {
            Some(Card::Approval(approval)) => {
                let hash = approval.facts.hash.clone();
                let GalleryItem { key, name, .. } = approval.item;
                self.begin_with(key, name, Deed::Approve { hash });
            }
            Some(Card::Remove { key, name }) => self.begin_with(key, name, Deed::Remove),
            None => {}
        }
    }

    /// Stops everything of the gallery on the host, or starts it again. Stopping
    /// waits for nothing but a connection.
    pub(super) fn switch(&mut self, stop: bool) {
        let is_on_its_way = self.switch.is_some_and(|switch| switch.stop == stop);
        if is_on_its_way || !self.is_online() || (!stop && !self.is_free()) {
            return;
        }
        let id = self.number();
        self.switch_failed = None;
        self.switch = Some(Switch { id, stop });
        let ask = if stop {
            GalleryAsk::Stop { key: None }
        } else {
            GalleryAsk::Start { key: None }
        };
        self.outgoing.push(ClientControl::Gallery { id, ask });
    }

    /// Whether the switch is on its way to "stopped".
    pub(super) fn switching(&self) -> Option<bool> {
        self.switch.map(|switch| switch.stop)
    }

    /// An answer of the gallery on the host. One that nobody waits for any more
    /// changes nothing.
    pub(super) fn hear(&mut self, id: u32, answer: GalleryAnswer) -> Vec<Effect> {
        if self.shelf.is_asked(id) {
            return self.hear_list(answer);
        }
        if self.reading.as_ref().is_some_and(|(of, _)| *of == id) {
            self.hear_details(answer);
            return Vec::new();
        }
        if self.switch.is_some_and(|switch| switch.id == id) {
            self.hear_switch(answer);
            return Vec::new();
        }
        if self.work.as_ref().is_some_and(|work| work.id == id) {
            return self.hear_work(answer);
        }
        Vec::new()
    }

    fn hear_list(&mut self, answer: GalleryAnswer) -> Vec<Effect> {
        let is_new = match answer {
            GalleryAnswer::Progress { .. } => false,
            GalleryAnswer::List {
                total,
                offset,
                items,
                stopped,
                stale,
            } => self.shelf.put(Sent {
                total,
                offset,
                items,
                stopped,
                stale,
            }),
            GalleryAnswer::Failed { text } => {
                self.shelf.fail(words::plain(&text));
                false
            }
            _ => {
                self.shelf.fail(UNKNOWN.to_owned());
                false
            }
        };
        // The entry on the screen may be among them.
        if let Some(entry) = &mut self.entry
            && let Some(item) = self.shelf.find(&entry.item.key)
        {
            entry.item.clone_from(item);
        }
        if is_new {
            vec![Effect::Top]
        } else {
            Vec::new()
        }
    }

    fn hear_details(&mut self, answer: GalleryAnswer) {
        let key = match &answer {
            GalleryAnswer::Progress { .. } => self.reading.as_ref().map(|(_, key)| key.clone()),
            _ => self.reading.take().map(|(_, key)| key),
        };
        let Some(entry) = key.as_ref().and_then(|key| self.entry_of(key)) else {
            return;
        };
        let failed = match answer {
            GalleryAnswer::Progress { text } => {
                if let About::Reading(words) = &mut entry.about {
                    *words = words::line(&text);
                }
                return;
            }
            GalleryAnswer::Details {
                item,
                text,
                needs,
                facts,
            } if item.key == entry.item.key => {
                entry.item = words::item(item);
                entry.picture.want(facts.picture.clone());
                entry.about = About::Known(Known {
                    text: words::plain(&text),
                    needs: words::all(needs),
                    facts: Box::new(words::facts(*facts)),
                });
                let item = entry.item.clone();
                self.shelf.update(&item);
                return;
            }
            GalleryAnswer::Failed { text } => words::plain(&text),
            _ => UNKNOWN.to_owned(),
        };
        // What was read before still holds.
        if let About::Reading(_) = entry.about {
            entry.about = About::Failed(failed);
        }
    }

    fn hear_switch(&mut self, answer: GalleryAnswer) {
        match answer {
            GalleryAnswer::Progress { .. } => return,
            GalleryAnswer::All { stopped } => {
                self.shelf.stopped = stopped;
                self.shelf.changed();
                if let Some(entry) = &mut self.entry {
                    entry.unread = true;
                }
            }
            GalleryAnswer::Failed { text } => self.switch_failed = Some(words::plain(&text)),
            _ => self.switch_failed = Some(UNKNOWN.to_owned()),
        }
        self.switch = None;
    }

    fn hear_work(&mut self, answer: GalleryAnswer) -> Vec<Effect> {
        if let GalleryAnswer::Progress { text } = answer {
            if let Some(work) = &mut self.work {
                work.words = words::line(&text);
            }
            return Vec::new();
        }
        let Some(work) = self.work.take() else {
            return Vec::new();
        };
        self.shelf.changed();
        match (&work.deed, answer) {
            (
                Deed::Install | Deed::Approve { .. },
                GalleryAnswer::Approval {
                    item,
                    statement,
                    needs,
                    facts,
                },
            ) if item.key == work.key => {
                self.card = Some(Card::Approval(Approval {
                    item: words::item(item),
                    statement: words::plain(&statement),
                    needs: words::all(needs),
                    facts: Box::new(words::facts(*facts)),
                    again: work.deed != Deed::Install,
                }));
                vec![Effect::Asks]
            }
            (deed, GalleryAnswer::Done { item, ways, notes }) if item.key == work.key => {
                let is_open = matches!(deed, Deed::Open { .. });
                let notes = words::all(notes);
                let mut effects = Vec::new();
                if is_open {
                    effects.push(Effect::Shown);
                }
                if !notes.is_empty() && (is_open || self.entry_of(&work.key).is_none()) {
                    let notes = notes.join(" ");
                    effects.push(Effect::Say(format!("{}: {notes}", work.name)));
                }
                self.done(&work, item, ways, notes);
                effects
            }
            (_, GalleryAnswer::Failed { text }) => self.fail(&work, words::plain(&text)),
            _ => self.fail(&work, UNKNOWN.to_owned()),
        }
    }

    fn done(&mut self, work: &Work, item: GalleryItem, ways: Vec<String>, notes: Vec<String>) {
        // The host has no name for an entry that left its index.
        let is_named = !item.name.is_empty();
        let item = words::item(item);
        if is_named {
            self.shelf.update(&item);
        }
        if let Some(entry) = self.entry_of(&work.key) {
            if is_named {
                entry.item = item;
            } else {
                (entry.item.installed, entry.item.open) = (item.installed, item.open);
            }
            entry.ways = words::all(ways);
            entry.notes = notes;
            // Whether it is approved has changed as well.
            entry.unread = true;
        }
    }

    fn fail(&mut self, work: &Work, why: String) -> Vec<Effect> {
        if let Some(entry) = self.entry_of(&work.key) {
            entry.failed = Some(why);
            return Vec::new();
        }
        vec![Effect::Say(format!("{}: {why}", work.name))]
    }

    /// A part of a file. True if it was a part of this gallery's picture.
    pub(super) fn hear_part(&mut self, id: u32, part: &Part) -> (bool, Option<Effect>) {
        let entry = self.entry.as_mut();
        let Some(entry) = entry.filter(|entry| entry.picture.is_asked(id)) else {
            return (false, None);
        };
        let path = entry.picture.path().to_owned();
        let whole = entry.picture.put(part);
        (true, whole.map(|bytes| Effect::Unpack { path, bytes }))
    }

    /// The picture could not be unpacked.
    pub(super) fn picture_broke(&mut self, path: &str) {
        let entry = self.entry.as_mut();
        if let Some(entry) = entry.filter(|entry| entry.picture.path() == path) {
            entry.picture.broken();
        }
    }
}

#[cfg(test)]
#[path = "model_tests.rs"]
mod tests;
