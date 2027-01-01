//! The compose sheet: write a message, add photos or speech, send it once.
//!
//! `Desk` owns the drafts and the message on its way. `Desk::open` gives a
//! `Composer`, the state of one open sheet: the app and the browser page give
//! it `Msg`s, do its `Effect`s and draw its `View`.
use crate::{Error, Result};
use std::{fmt, ops::Range};

mod attach;
mod clean;
mod desk;
mod dictation;
mod drafts;
mod editor;
mod history;
mod outbox;
mod reader;
mod template;

pub use attach::{
    AttachFailure, Attachment, AttachmentId, AttachmentState, MAX_ALL_IMAGE_BYTES, MAX_ATTACHMENTS,
    MAX_IMAGE_BYTES,
};
pub use clean::{clean, trim_end_newlines};
pub use desk::{Desk, Outgoing, ReturnMemory};
pub use dictation::{
    DictateFailure, Dictating, DictationId, Languages, Spoken, Transcript, choose_locale, joiner,
};
pub use drafts::{Draft, DraftKey, Drafts, MAX_DRAFTS};
pub use editor::{EditKey, Editor};
pub use history::MAX_UNDO_STEPS;
pub use outbox::{
    CANCEL_WAIT_MS, Outbox, PASTE_WAIT_MS, Phase, RETURN_DELAY_MS, Report, SendFailure, SendId,
    Sent, Step, TARGET_WAIT_MS, Target, upload_limit_ms,
};
pub use reader::Reader;
pub use template::{Template, escape_path};

/// The most text in one message, in bytes.
pub const MAX_TEXT_BYTES: usize = 256 * 1024;

/// What happened to the sheet. Ranges are in UTF-16 units.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Msg {
    /// Typed text or the commit of an IME; see `Editor::replace`.
    Insert {
        /// The text to replace; `None` is the marked text or the selection.
        range: Option<Range<usize>>,
        /// The new text.
        text: String,
    },
    /// Text that the IME still composes; see `Editor::mark`.
    Mark {
        /// The text to replace; `None` is the marked text or the selection.
        range: Option<Range<usize>>,
        /// The new marked text.
        text: String,
        /// The selection inside `text`.
        selected: Option<Range<usize>>,
    },
    /// The IME ends its composition and keeps the text.
    Unmark,
    /// The person or the system moves the selection.
    Select {
        /// The new selection.
        range: Range<usize>,
        /// True when the start is the moving end.
        reversed: bool,
    },
    /// Select All.
    SelectAll,
    /// A key that is not text.
    Key {
        /// The key.
        key: EditKey,
        /// True with Shift.
        extend: bool,
    },
    /// Text from the clipboard.
    Paste(String),
    /// Takes the last change of the text back.
    Undo,
    /// Makes the change again that Undo took back.
    Redo,
    /// The Photo button.
    PickPhotos,
    /// The Screenshot button.
    PickScreenshot,
    /// A photo starts to load, with its file name.
    AttachLoading(AttachmentId, String),
    /// A photo is encoded.
    AttachReady {
        /// The photo.
        id: AttachmentId,
        /// The size after it is encoded.
        bytes: usize,
        /// The width in pixels.
        width: u32,
        /// The height in pixels.
        height: u32,
    },
    /// A photo could not be read.
    AttachFailed(AttachmentId, AttachFailure),
    /// The cross on a photo.
    Remove(AttachmentId),
    /// The microphone button.
    DictateToggle,
    /// The app goes to the background: keep the words, stop the microphone.
    DictateStop,
    /// The recognizer's text of the segment it listens to.
    DictatePartial {
        /// The dictation that heard it.
        session: DictationId,
        /// The text of the segment so far.
        text: String,
        /// True when the next result starts from nothing.
        segment_end: bool,
    },
    /// The dictation ended. An empty text keeps the last result.
    DictateDone {
        /// The dictation that ended.
        session: DictationId,
        /// The last text of its last segment.
        text: String,
    },
    /// The dictation failed; its words stay.
    DictateFailed {
        /// The dictation that failed.
        session: DictationId,
        /// The reason.
        failure: DictateFailure,
    },
    /// The Return switch.
    SetReturn(bool),
    /// The Send button.
    Send,
    /// Send a message that may already be sent; the person looked.
    SendAgain,
    /// Close the sheet and keep the draft.
    Close,
    /// Close the sheet and delete the draft.
    Discard,
}

/// What the app does after a `Msg`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    /// Show the photo picker.
    PresentPhotos {
        /// True to show only screenshots.
        screenshots: bool,
        /// The most photos to pick.
        limit: usize,
    },
    /// Start the microphone.
    StartDictation(DictationId),
    /// Stop the microphone and wait for the last words.
    StopDictation(DictationId),
    /// Stop the microphone; its results no longer count.
    CancelDictation(DictationId),
    /// Call `Desk::send` with this sheet, then close it.
    Send,
    /// Call `Desk::keep` with this sheet, then close it.
    Close,
}

/// Something the sheet tells the person.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Notice {
    /// The last action was refused.
    Refused(Error),
    /// Dictation stopped.
    Dictation(DictateFailure),
}

impl fmt::Display for Notice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Refused(error) => error.fmt(f),
            Self::Dictation(failure) => failure.fmt(f),
        }
    }
}

/// What the sheet shows. Ranges are in UTF-16 units.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct View<'a> {
    /// The text, with marked and dictated text in it.
    pub text: &'a str,
    /// The selection; an empty range is the caret.
    pub selected: Range<usize>,
    /// True when the start of the selection is the moving end.
    pub reversed: bool,
    /// The text to underline for the IME.
    pub marked: Option<Range<usize>>,
    /// The text to underline for dictation.
    pub provisional: Option<Range<usize>>,
    /// The photos, in order.
    pub photos: &'a [Attachment],
    /// How many more photos fit.
    pub photo_room: usize,
    /// The Return switch.
    pub press_return: bool,
    /// The microphone button.
    pub dictating: Dictating,
    /// True when Send works now.
    pub can_send: bool,
    /// True when the button says Send again and gives `Msg::SendAgain`.
    pub send_again: bool,
    /// Why the last try to send this draft failed.
    pub failure: Option<SendFailure>,
    /// The answer to the last action.
    pub notice: Option<&'a Notice>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Open,
    /// Send was accepted, and the desk did not take the message yet.
    Accepted {
        composed: bool,
    },
    Sent,
    Closed,
}

/// One open sheet. It is not `Clone`, so a message has one sender.
#[derive(Debug)]
pub struct Composer {
    key: DraftKey,
    agent: bool,
    editor: Editor,
    photos: Vec<Attachment>,
    image_room: usize,
    press_return: bool,
    return_chosen: bool,
    dictating: Dictating,
    transcript: Transcript,
    next_dictation: DictationId,
    failure: Option<SendFailure>,
    /// The failure of a message that is gone from here, and where in the
    /// changes it went: Undo brings both back, or none.
    gone: Option<(SendFailure, u64)>,
    notice: Option<Notice>,
    stage: Stage,
}

impl Composer {
    /// `number` is different for each sheet; `image_room` is in bytes.
    fn new(
        key: DraftKey,
        draft: Draft,
        agent: bool,
        image_room: usize,
        number: u64,
    ) -> Result<Self> {
        Ok(Self {
            key,
            agent,
            editor: Editor::with_text(&draft.text)?,
            photos: draft.attachments,
            image_room,
            press_return: draft.press_return,
            return_chosen: false,
            dictating: Dictating::Off,
            transcript: Transcript::default(),
            next_dictation: DictationId {
                sheet: number,
                take: 0,
            },
            failure: draft.failure,
            gone: None,
            notice: None,
            stage: Stage::Open,
        })
    }

    /// The pane this sheet writes to.
    pub fn key(&self) -> &DraftKey {
        &self.key
    }

    /// The text buffer, for the offsets that UIKit asks for.
    pub fn editor(&self) -> &Editor {
        &self.editor
    }

    /// True while the sheet needs the bytes of this photo.
    pub fn uses(&self, id: AttachmentId) -> bool {
        attach::uses(&self.photos, id)
    }

    /// Everything the person made, as a draft.
    pub fn draft(&self) -> Draft {
        Draft {
            text: self.editor.text().to_owned(),
            attachments: self.photos.clone(),
            press_return: self.press_return,
            failure: self.failure,
        }
    }

    /// What to draw.
    pub fn view(&self) -> View<'_> {
        View {
            text: self.editor.text(),
            selected: self.editor.selected(),
            reversed: self.editor.reversed(),
            marked: self.editor.marked(),
            provisional: self.editor.provisional(),
            photos: &self.photos,
            photo_room: MAX_ATTACHMENTS.saturating_sub(self.photos.len()),
            press_return: self.press_return,
            dictating: self.dictating,
            can_send: self.can_send().is_ok(),
            send_again: self.maybe_sent() && self.complete().is_ok(),
            failure: self.failure,
            notice: self.notice.as_ref(),
        }
    }

    /// Why Send does not work now.
    pub fn can_send(&self) -> Result<()> {
        self.complete()?;
        if self.maybe_sent() {
            return Err(Error::AlreadySent);
        }
        Ok(())
    }

    /// Takes one event. After Send, Close or Discard, nothing changes.
    pub fn update(&mut self, msg: Msg) -> Vec<Effect> {
        let mut effects = Vec::new();
        if self.stage != Stage::Open {
            return effects;
        }
        // Results and caret moves do not hide what the person has to read.
        let quiet = matches!(
            msg,
            Msg::AttachReady { .. }
                | Msg::AttachFailed(..)
                | Msg::DictatePartial { .. }
                | Msg::DictateDone { .. }
                | Msg::DictateFailed { .. }
                | Msg::Select { .. }
                | Msg::Unmark
        );
        if !quiet {
            self.notice = None;
        }
        let steps = matches!(msg, Msg::Undo | Msg::Redo);
        if let Err(error) = self.apply(msg, &mut effects) {
            self.notice = Some(Notice::Refused(error));
        }
        // Send was refused for something that is there now.
        let waited = matches!(
            &self.notice,
            Some(Notice::Refused(
                Error::Missing("a message") | Error::NotReady("a photo")
            ))
        );
        if waited && self.complete().is_ok() {
            self.notice = None;
        }
        let position = self.editor.position();
        if steps
            && let Some((failure, gone)) = self.gone
            && position < gone
        {
            // Before the old message went, it is here again.
            self.failure = Some(failure);
        }
        // With the old message gone, a new one was never sent.
        if self.editor.text().is_empty()
            && self.photos.is_empty()
            && let Some(failure) = self.failure.take()
        {
            self.gone = Some((failure, position));
        }
        effects
    }

    fn apply(&mut self, msg: Msg, effects: &mut Vec<Effect>) -> Result<()> {
        match msg {
            Msg::Insert { range, text } => {
                if self.editor.changes(range.as_ref(), &text) {
                    self.editor.replace(range, &text)?;
                    self.end_dictation(effects);
                }
            }
            Msg::Mark {
                range,
                text,
                selected,
            } => {
                if self.editor.changes(range.as_ref(), &text) {
                    self.editor.mark(range, &text, selected)?;
                    self.end_dictation(effects);
                }
            }
            Msg::Unmark => self.editor.unmark(),
            Msg::Select { range, reversed } => self.editor.select(range, reversed),
            Msg::SelectAll => self.editor.select_all(),
            Msg::Key { key, extend } => {
                self.editor.key(key, extend);
                if key.removes() {
                    self.end_dictation(effects);
                }
            }
            Msg::Paste(text) => {
                if clean::keeps_some(&text) {
                    self.editor.paste(&text)?;
                    self.end_dictation(effects);
                }
            }
            Msg::Undo => {
                self.end_dictation(effects);
                self.editor.undo();
            }
            Msg::Redo => {
                self.end_dictation(effects);
                self.editor.redo();
            }
            Msg::PickPhotos => effects.push(self.pick(false)?),
            Msg::PickScreenshot => effects.push(self.pick(true)?),
            Msg::AttachLoading(id, name) => attach::add(&mut self.photos, id, &name)?,
            Msg::AttachReady {
                id,
                bytes,
                width,
                height,
            } => {
                let room = self.image_room.saturating_sub(attach::held(&self.photos));
                let state = attach::checked(bytes, width, height, room);
                attach::settle(&mut self.photos, id, state);
            }
            Msg::AttachFailed(id, failure) => {
                attach::settle(&mut self.photos, id, AttachmentState::Failed(failure));
            }
            Msg::Remove(id) => self.photos.retain(|photo| photo.id != id),
            Msg::DictateToggle => self.toggle_dictation(effects),
            Msg::DictateStop => self.end_dictation(effects),
            Msg::DictatePartial {
                session,
                text,
                segment_end,
            } => self.heard(session, &text, segment_end, effects)?,
            Msg::DictateDone { session, text } => {
                if self.dictating.session() == Some(session) {
                    let ended = self.transcript.finish(&text);
                    let shown = ended.and_then(|()| self.show_words());
                    self.settle_dictation();
                    shown?;
                }
            }
            Msg::DictateFailed { session, failure } => {
                if self.dictating.session() == Some(session) {
                    self.settle_dictation();
                    self.notice = Some(Notice::Dictation(failure));
                }
            }
            Msg::SetReturn(on) => {
                self.press_return = on;
                self.return_chosen = true;
            }
            Msg::Send => {
                self.can_send()?;
                self.accept(effects);
            }
            Msg::SendAgain => {
                self.complete()?;
                self.accept(effects);
            }
            Msg::Close => {
                self.end_dictation(effects);
                self.editor.unmark();
                self.stage = Stage::Closed;
                effects.push(Effect::Close);
            }
            Msg::Discard => {
                self.end_dictation(effects);
                self.editor = Editor::default();
                self.photos.clear();
                self.stage = Stage::Closed;
                effects.push(Effect::Close);
            }
        }
        Ok(())
    }

    /// Refuses a message that is empty or whose photos are not ready.
    fn complete(&self) -> Result<()> {
        if self.stage != Stage::Open {
            return Err(Error::AlreadySent);
        }
        if self.photos.is_empty() && self.editor.text().trim().is_empty() {
            return Err(Error::Missing("a message"));
        }
        for photo in &self.photos {
            match photo.state {
                AttachmentState::Ready { .. } => {}
                AttachmentState::Loading => return Err(Error::NotReady("a photo")),
                AttachmentState::Failed(_) => return Err(Error::Invalid("a photo")),
            }
        }
        Ok(())
    }

    fn maybe_sent(&self) -> bool {
        self.failure == Some(SendFailure::MaybeSent)
    }

    /// The marked text stays marked: the IME goes on if the desk refuses.
    fn accept(&mut self, effects: &mut Vec<Effect>) {
        let composed = self.editor.marked().is_some();
        self.end_dictation(effects);
        self.stage = Stage::Accepted { composed };
        effects.push(Effect::Send);
    }

    fn pick(&self, screenshots: bool) -> Result<Effect> {
        let room = MAX_ATTACHMENTS.saturating_sub(self.photos.len());
        if room == 0 {
            return Err(Error::Full("the photo list"));
        }
        // One picture is the common case, and with a limit of one the first
        // tap picks it. A message with a photo already wants more of them, and
        // then the picker takes several at a time.
        let limit = if screenshots || self.photos.is_empty() {
            1
        } else {
            room
        };
        Ok(Effect::PresentPhotos { screenshots, limit })
    }

    fn toggle_dictation(&mut self, effects: &mut Vec<Effect>) {
        match self.dictating {
            Dictating::Off => {
                if let Some(mark) = self.editor.marked() {
                    self.editor.select(mark.end..mark.end, false);
                    self.editor.unmark();
                }
                let session = self.next_dictation;
                self.next_dictation.take = session.take.wrapping_add(1);
                self.transcript = Transcript::default();
                self.dictating = Dictating::Listening(session);
                effects.push(Effect::StartDictation(session));
            }
            Dictating::Listening(session) => {
                self.dictating = Dictating::Finishing(session);
                effects.push(Effect::StopDictation(session));
            }
            // The recognizer did not answer: do not wait for it.
            Dictating::Finishing(_) => self.end_dictation(effects),
        }
    }

    fn heard(
        &mut self,
        session: DictationId,
        text: &str,
        segment_end: bool,
        effects: &mut Vec<Effect>,
    ) -> Result<()> {
        if self.dictating.session() != Some(session) {
            return Ok(());
        }
        let shown = self
            .transcript
            .partial(text, segment_end)
            .and_then(|()| self.show_words());
        if shown.is_err() {
            self.end_dictation(effects);
        }
        shown
    }

    fn show_words(&mut self) -> Result<()> {
        self.editor.set_provisional(&self.transcript.text())
    }

    /// Keeps the words heard so far and drops what comes later.
    fn end_dictation(&mut self, effects: &mut Vec<Effect>) {
        if let Some(session) = self.dictating.session() {
            effects.push(Effect::CancelDictation(session));
        }
        self.settle_dictation();
    }

    fn settle_dictation(&mut self) {
        self.editor.settle_provisional();
        self.dictating = Dictating::Off;
    }

    /// For the desk: the bytes that the photos of this sheet can use.
    fn set_image_room(&mut self, bytes: usize) {
        self.image_room = bytes;
    }

    /// For the desk: was Send accepted, and did the IME compose then?
    fn accepted(&self) -> Result<bool> {
        match self.stage {
            Stage::Accepted { composed } => Ok(composed),
            Stage::Open => Err(Error::NotReady("the message")),
            Stage::Sent | Stage::Closed => Err(Error::AlreadySent),
        }
    }

    /// For the desk: the message is on its way, or the sheet opens again.
    fn answered(&mut self, refused: Option<Error>) {
        self.stage = match refused {
            None => Stage::Sent,
            Some(error) => {
                self.notice = Some(Notice::Refused(error));
                Stage::Open
            }
        };
    }

    /// For the desk: the message of this sheet is on its way or was sent.
    fn was_sent(&self) -> bool {
        self.stage == Stage::Sent
    }

    /// For the desk: is this an agent's pane, and what did the person choose?
    fn return_choice(&self) -> Option<(bool, bool)> {
        self.return_chosen
            .then_some((self.agent, self.press_return))
    }
}
