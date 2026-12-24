//! Messages that are not sent yet, one for each pane, in memory only.
use super::{Attachment, AttachmentId, SendFailure, attach};
use crate::{Error, Result};

/// The most drafts at a time. A new one is refused; no old one is dropped.
pub const MAX_DRAFTS: usize = 32;
/// The longest host name or pane name of a draft, in bytes.
const MAX_KEY_BYTES: usize = 1024;

/// The pane a draft belongs to.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DraftKey {
    /// yebisu's own name of the host.
    pub host: String,
    /// The pane, as `Target::target` names it.
    pub target: String,
}

/// A message that is not sent yet.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Draft {
    /// The text as the person wrote it.
    pub text: String,
    /// The photos, in the order they were added.
    pub attachments: Vec<Attachment>,
    /// The Return switch.
    pub press_return: bool,
    /// Why the last try to send this draft failed.
    pub failure: Option<SendFailure>,
}

impl Draft {
    /// True when there is nothing to keep: blank text cannot be sent.
    pub fn is_empty(&self) -> bool {
        self.text.trim().is_empty() && self.attachments.is_empty()
    }
}

#[derive(Debug)]
struct Entry {
    key: DraftKey,
    draft: Draft,
    sending: bool,
}

/// All drafts. Only a confirmed send or Discard removes one.
#[derive(Debug, Default)]
pub struct Drafts {
    /// The newest is last.
    entries: Vec<Entry>,
}

const BUSY: Error = Error::NotReady("the last message");

impl Drafts {
    /// How many drafts there are.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// True when there is no draft.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The draft of a pane.
    pub fn get(&self, key: &DraftKey) -> Option<&Draft> {
        self.entry(key).map(|entry| &entry.draft)
    }

    /// Every draft, the newest first.
    pub fn iter(&self) -> impl Iterator<Item = (&DraftKey, &Draft)> {
        self.entries
            .iter()
            .rev()
            .map(|entry| (&entry.key, &entry.draft))
    }

    /// Refuses a pane that cannot have a draft now.
    pub(super) fn admit(&self, key: &DraftKey) -> Result<()> {
        if key.host.len() > MAX_KEY_BYTES || key.target.len() > MAX_KEY_BYTES {
            return Err(Error::TooLarge {
                what: "the pane name",
                limit: MAX_KEY_BYTES,
            });
        }
        match self.entry(key) {
            Some(entry) if entry.sending => Err(BUSY),
            None if self.entries.len() >= MAX_DRAFTS => Err(Error::Full("the draft list")),
            _ => Ok(()),
        }
    }

    /// Stores a draft; an empty one leaves no entry.
    pub(super) fn put(&mut self, key: &DraftKey, draft: Draft) -> Result<()> {
        if draft.is_empty() {
            return self.discard(key);
        }
        self.admit(key)?;
        self.entries.retain(|entry| entry.key != *key);
        self.entries.push(Entry {
            key: key.clone(),
            draft,
            sending: false,
        });
        Ok(())
    }

    /// Removes a draft that is not on its way.
    pub(super) fn discard(&mut self, key: &DraftKey) -> Result<()> {
        if self.entry(key).is_some_and(|entry| entry.sending) {
            return Err(BUSY);
        }
        self.entries.retain(|entry| entry.key != *key);
        Ok(())
    }

    /// Holds a draft while it is on its way.
    pub(super) fn hold(&mut self, key: &DraftKey) {
        if let Some(entry) = self.entry_mut(key) {
            entry.sending = true;
        }
    }

    /// Gives a draft back after a failure.
    pub(super) fn restore(&mut self, key: &DraftKey, failure: SendFailure) {
        if let Some(entry) = self.entry_mut(key) {
            entry.sending = false;
            entry.draft.failure = Some(failure);
        }
    }

    /// Removes a draft that was sent.
    pub(super) fn sent(&mut self, key: &DraftKey) {
        self.entries.retain(|entry| entry.key != *key);
    }

    /// True when a draft needs the bytes of this photo.
    pub(super) fn uses(&self, id: AttachmentId) -> bool {
        self.entries
            .iter()
            .any(|entry| attach::uses(&entry.draft.attachments, id))
    }

    /// The bytes left for the photos of `key`'s draft.
    pub(super) fn image_room(&self, key: Option<&DraftKey>) -> usize {
        self.entries
            .iter()
            .filter(|entry| Some(&entry.key) != key)
            .fold(attach::MAX_ALL_IMAGE_BYTES, |room, entry| {
                room.saturating_sub(attach::held(&entry.draft.attachments))
            })
    }

    /// Ends the load of a photo in the draft that has it.
    pub(super) fn settle_photo(
        &mut self,
        id: AttachmentId,
        state: impl Fn(usize) -> super::AttachmentState,
    ) -> bool {
        let state = state(self.image_room(None));
        self.entries
            .iter_mut()
            .any(|entry| attach::settle(&mut entry.draft.attachments, id, state))
    }

    fn entry(&self, key: &DraftKey) -> Option<&Entry> {
        self.entries.iter().find(|entry| entry.key == *key)
    }

    fn entry_mut(&mut self, key: &DraftKey) -> Option<&mut Entry> {
        self.entries.iter_mut().find(|entry| entry.key == *key)
    }
}
