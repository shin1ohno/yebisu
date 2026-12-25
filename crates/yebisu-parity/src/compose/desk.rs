//! Every draft and the one message on its way.
//!
//! The desk is the only way to send, so a draft leaves it only when a send is
//! confirmed or the person discards it, and one tap on Send sends once.
use super::{
    AttachFailure, AttachmentId, AttachmentState, Composer, Draft, DraftKey, Drafts, Outbox, Phase,
    Reader, Report, SendId, Step, Target, Template, attach,
};
use crate::{Error, Result};

/// The last choice of the Return switch, for each kind of pane.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ReturnMemory {
    /// The choice for panes with a known agent; `None` is on.
    pub agent: Option<bool>,
    /// The choice for other panes; `None` is off.
    pub shell: Option<bool>,
}

impl ReturnMemory {
    fn start(self, agent: bool) -> bool {
        if agent {
            self.agent.unwrap_or(true)
        } else {
            self.shell.unwrap_or(false)
        }
    }
}

/// A message that the desk took to send.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outgoing {
    /// The number of this try; every `report` needs it.
    pub id: SendId,
    /// The text, for a worker that uploads and pastes in one job.
    pub template: Template,
    /// The photos to upload, in the order of the paths.
    pub photos: Vec<AttachmentId>,
    /// True when Return follows the paste.
    pub press_return: bool,
    /// True when the IME still composed at Send: do not start a new gesture,
    /// or the composition can reach the terminal a second time.
    pub composed: bool,
}

/// Holds the drafts and sends them one at a time.
#[derive(Debug, Default)]
pub struct Desk {
    drafts: Drafts,
    sending: Option<(DraftKey, Outbox)>,
    returns: ReturnMemory,
    /// The last number given to a sheet, a photo or a send.
    last_number: u64,
}

impl Desk {
    /// An empty desk that knows the last choices of the Return switch.
    pub fn new(returns: ReturnMemory) -> Self {
        Self {
            returns,
            ..Self::default()
        }
    }

    /// The choices of the Return switch, for the settings file.
    pub fn returns(&self) -> ReturnMemory {
        self.returns
    }

    /// The drafts, also the one on its way.
    pub fn drafts(&self) -> &Drafts {
        &self.drafts
    }

    /// The message on its way: its number, its pane and how far it is.
    pub fn sending(&self) -> Option<(SendId, &DraftKey, Phase)> {
        self.sending
            .as_ref()
            .map(|(key, outbox)| (outbox.id(), key, outbox.phase()))
    }

    /// A number for a photo that starts to load.
    pub fn new_photo(&mut self) -> AttachmentId {
        AttachmentId(self.number())
    }

    /// Opens the sheet of a pane with its draft. `agent` is true when a known
    /// agent runs there. Refused while the pane's message is on its way.
    pub fn open(&mut self, key: &DraftKey, agent: bool) -> Result<Composer> {
        self.drafts.admit(key)?;
        let draft = self.drafts.get(key).cloned().unwrap_or_else(|| Draft {
            press_return: self.returns.start(agent),
            ..Draft::default()
        });
        let room = self.drafts.image_room(Some(key));
        Composer::new(key.clone(), draft, agent, room, self.number())
    }

    /// Keeps the draft of a sheet that closed; an empty sheet keeps none.
    pub fn keep(&mut self, sheet: &Composer) -> Result<()> {
        if sheet.was_sent() {
            return Err(Error::AlreadySent);
        }
        self.drafts.put(sheet.key(), sheet.draft())?;
        self.remember(sheet);
        Ok(())
    }

    /// Takes the message of a sheet that answered `Effect::Send`.
    ///
    /// `target` is the terminal that the sheet was opened for. After an error
    /// nothing is on its way, and the sheet is open again with the reason.
    pub fn send(&mut self, sheet: &mut Composer, target: Target, now_ms: u64) -> Result<Outgoing> {
        self.send_to(sheet, target, Reader::default(), now_ms)
    }

    /// `send` for a program that needs more than a paste; see `Reader`.
    pub fn send_to(
        &mut self,
        sheet: &mut Composer,
        target: Target,
        reader: Reader,
        now_ms: u64,
    ) -> Result<Outgoing> {
        let composed = sheet.accepted()?;
        let result = self.start(sheet, target, reader, composed, now_ms);
        sheet.answered(result.as_ref().err().cloned());
        result
    }

    /// The terminal in front is on a new connection; see `Outbox::follow`.
    pub fn follow(&mut self, front: &Target) {
        if let Some((_, outbox)) = &mut self.sending {
            outbox.follow(front);
        }
    }

    /// Says what to do at `now_ms`; see `Outbox::step`.
    pub fn step(&mut self, now_ms: u64, front: Option<&Target>) -> Step {
        let Some((key, outbox)) = &mut self.sending else {
            return Step::Wait;
        };
        let step = outbox.step(now_ms, front);
        match step {
            Step::Finish(_) => self.drafts.sent(key),
            Step::Restore(failure) => self.drafts.restore(key, failure),
            _ => return step,
        }
        self.sending = None;
        step
    }

    /// Takes the result of a step; see `Outbox::report`.
    pub fn report(&mut self, id: SendId, now_ms: u64, report: Report) -> bool {
        self.sending
            .as_mut()
            .is_some_and(|(_, outbox)| outbox.report(id, now_ms, report))
    }

    /// Stops the message on its way; see `Outbox::cancel`.
    pub fn cancel(&mut self) {
        if let Some((_, outbox)) = &mut self.sending {
            outbox.cancel();
        }
    }

    /// Removes the draft of a pane without opening it.
    pub fn discard(&mut self, key: &DraftKey) -> Result<()> {
        self.drafts.discard(key)
    }

    /// A photo is encoded. Tell the open sheet too; false when no draft here
    /// waits for it.
    pub fn photo_ready(&mut self, id: AttachmentId, bytes: usize, width: u32, height: u32) -> bool {
        self.drafts
            .settle_photo(id, |room| attach::checked(bytes, width, height, room))
    }

    /// A photo failed. Tell the open sheet too; false when no draft here
    /// waits for it.
    pub fn photo_failed(&mut self, id: AttachmentId, failure: AttachFailure) -> bool {
        self.drafts
            .settle_photo(id, |_| AttachmentState::Failed(failure))
    }

    /// Tells an open sheet how many bytes its photos can use now, because
    /// photos of closed drafts load too. Call it before `Msg::AttachReady`.
    pub fn share_room(&self, sheet: &mut Composer) {
        let room = self.drafts.image_room(Some(sheet.key()));
        sheet.set_image_room(room);
    }

    /// True while a draft needs the bytes of this photo. The app frees them
    /// when this and `Composer::uses` are both false.
    pub fn uses(&self, id: AttachmentId) -> bool {
        self.drafts.uses(id)
    }

    fn start(
        &mut self,
        sheet: &Composer,
        target: Target,
        reader: Reader,
        composed: bool,
        now_ms: u64,
    ) -> Result<Outgoing> {
        if self.sending.is_some() {
            return Err(Error::NotReady("the last message"));
        }
        if target.target != sheet.key().target {
            return Err(Error::Invalid("the pane"));
        }
        let draft = sheet.draft();
        let photos: Vec<_> = draft.attachments.iter().map(|photo| photo.id).collect();
        let press_return = draft.press_return;
        let template = Template::new(&draft.text, photos.len())?;
        self.drafts.put(sheet.key(), draft)?;
        self.drafts.hold(sheet.key());
        self.remember(sheet);
        let id = SendId(self.number());
        let outbox =
            Outbox::new(id, target, template.clone(), press_return, now_ms).read_by(reader);
        self.sending = Some((sheet.key().clone(), outbox));
        Ok(Outgoing {
            id,
            template,
            photos,
            press_return,
            composed,
        })
    }

    fn remember(&mut self, sheet: &Composer) {
        if let Some((agent, on)) = sheet.return_choice() {
            let kind = if agent {
                &mut self.returns.agent
            } else {
                &mut self.returns.shell
            };
            *kind = Some(on);
        }
    }

    fn number(&mut self) -> u64 {
        self.last_number = self.last_number.wrapping_add(1);
        self.last_number
    }
}
