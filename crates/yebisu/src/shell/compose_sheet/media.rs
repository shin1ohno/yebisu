//! The photo picker and the microphone of the sheet. Their events come from
//! bounded mailboxes that the app timer reads, never from a UIKit callback.
use super::services::{Heard, Picked, PickerId};
use crate::app::Smoke;
use gpui::{Context, Window};
use yebisu_parity::compose::{AttachmentId, DictationId, Effect, Msg};

/// The photos of the picker, once it closed; `None` for one without room.
#[derive(Default)]
pub(super) struct Picking {
    photos: Option<Vec<Option<AttachmentId>>>,
    /// How many photos did not come yet.
    left: usize,
}

impl Smoke {
    /// Does what the photo and microphone buttons ask for.
    pub(super) fn run_media(
        &mut self,
        effect: Effect,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match effect {
            Effect::PresentPhotos { screenshots, limit } => {
                let photos = &mut self.shell.compose.services.photos;
                match photos.present(window, screenshots, limit) {
                    Ok(picker) => {
                        self.shell
                            .compose
                            .pickings
                            .insert(picker, Picking::default());
                        // The picker has a search field of its own: GPUI must
                        // not take the keyboard back while it is up.
                        window.blur(cx);
                    }
                    Err(reason) => self.tell_compose_notice(reason, cx),
                }
            }
            Effect::StartDictation(session) => {
                self.shell.compose.dictating = Some(session);
                if let Err(failure) = self.shell.compose.services.speech.start() {
                    self.shell.compose.dictating = None;
                    self.hear(Msg::DictateFailed { session, failure }, cx);
                }
            }
            Effect::StopDictation(_) => self.shell.compose.services.speech.stop(),
            Effect::CancelDictation(_) => {
                self.shell.compose.dictating = None;
                self.shell.compose.services.speech.cancel();
            }
            Effect::Send | Effect::Close => {}
        }
        cx.notify();
    }

    /// Runs on the app timer.
    pub(super) fn poll_media(&mut self, cx: &mut Context<Self>) {
        while !self.shell.compose.pickings.is_empty() {
            let Some((picker, event)) = self.shell.compose.services.photos.next_event() else {
                break;
            };
            self.picked(picker, event, cx);
        }
        if let Some(session) = self.shell.compose.dictating {
            for heard in self.shell.compose.services.speech.heard() {
                self.heard(session, heard, cx);
            }
        }
    }

    fn picked(&mut self, picker: PickerId, event: Picked, cx: &mut Context<Self>) {
        match event {
            Picked::Closed { photos } => {
                let ids = (0..photos)
                    .map(|index| self.begin_photo(&format!("Photo {}", index + 1), cx))
                    .collect();
                let picking = Picking {
                    photos: Some(ids),
                    left: photos,
                };
                self.shell.compose.pickings.insert(picker, picking);
                if photos == 0 {
                    self.end_picker(picker);
                }
                // The field takes the keyboard again when the sheet is drawn.
                self.shell.compose.refocus = true;
                cx.notify();
            }
            Picked::Loaded { index, bytes } => {
                if let Some(id) = self.arrived(picker, index) {
                    self.read_photo(id, bytes, cx);
                }
            }
            Picked::Failed { index, failure } => {
                if let Some(id) = self.arrived(picker, index) {
                    self.end_photo(id, Err(failure), cx);
                }
            }
        }
    }

    /// The photo with this number in the picker, one time.
    fn arrived(&mut self, picker: PickerId, index: usize) -> Option<AttachmentId> {
        let picking = self.shell.compose.pickings.get_mut(&picker)?;
        let id = picking.photos.as_mut()?.get_mut(index)?.take();
        picking.left = picking.left.saturating_sub(1);
        if picking.left == 0 {
            self.end_picker(picker);
        }
        id
    }

    fn end_picker(&mut self, picker: PickerId) {
        self.shell.compose.pickings.remove(&picker);
        self.shell.compose.services.photos.close(picker);
    }

    fn heard(&mut self, session: DictationId, heard: Heard, cx: &mut Context<Self>) {
        let msg = match heard {
            Heard::Words { text, end } => Msg::DictatePartial {
                session,
                text,
                segment_end: end,
            },
            Heard::Done => Msg::DictateDone {
                session,
                text: String::new(),
            },
            Heard::Failed(failure) => Msg::DictateFailed { session, failure },
        };
        if !matches!(msg, Msg::DictatePartial { .. }) {
            self.shell.compose.dictating = None;
            self.shell.compose.services.speech.cancel();
        }
        self.hear(msg, cx);
    }

    fn hear(&mut self, msg: Msg, cx: &mut Context<Self>) {
        if let Some(field) = self.compose_field() {
            field.update(cx, |field, cx| field.take(msg, cx));
        }
    }

    /// The app went to the background: the words stay, the microphone stops.
    pub(crate) fn pause_compose(&mut self, cx: &mut Context<Self>) {
        self.hear(Msg::DictateStop, cx);
    }

    /// The sheet closed: a picker that is still up goes too. Photos that load
    /// already belong to the draft.
    pub(super) fn leave_media(&mut self) {
        self.shell.compose.refocus = false;
        let choosing: Vec<_> = self
            .shell
            .compose
            .pickings
            .iter()
            .filter(|(_, picking)| picking.photos.is_none())
            .map(|(picker, _)| *picker)
            .collect();
        for picker in choosing {
            self.end_picker(picker);
        }
    }
}
