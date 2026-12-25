//! The clipboard into a terminal. A paste takes its place in the order of
//! what is typed when the person asks for it (`Core::paste`); its content is
//! prepared meanwhile. It goes to the terminal it was asked for, and one
//! that fails takes nothing with it.
use crate::{
    app::Smoke,
    core_paste_view::Upload,
    handoff::{CORE_IMAGE_LIMIT, Payload, Prepared, TEXT_LIMIT, prepare},
    input_target::{Reach, Target},
    terminal::InputTarget,
};
use gpui::Context;
use sheprd_client::{
    clipboard::ClipboardImageCancellation,
    protocol::{ClientClipboardImageTarget, ClientPaneInputEvent, MAX_CLIPBOARD_IMAGE_PAYLOAD},
};
use std::collections::BTreeMap;
use yebisu_input::Place;

/// Pastes in preparation or on their way at once; each can hold an image.
const LIMIT: usize = 4;

/// The reason alone, without the class of the error.
fn message(error: crate::Error) -> String {
    match error {
        crate::Error::Ssh(message) => message,
        other => other.to_string(),
    }
}

enum Content {
    Ready(Prepared),
    /// Herdr 2 takes an image in two steps: the upload starts in the paste's
    /// turn, and `done` holds back what was typed after it.
    Upload {
        bytes: Vec<u8>,
        done: u64,
    },
    /// The worker pasted it; what follows may go.
    Uploaded,
}

#[derive(Default)]
pub(crate) struct Pastes {
    last: u64,
    content: BTreeMap<u64, Content>,
    /// The upload behind each `done`.
    uploads: BTreeMap<u64, Upload>,
    /// Jobs that still run, given up or not: this bounds their memory.
    pub(crate) running: usize,
    cancellations: Vec<ClipboardImageCancellation>,
    #[cfg(test)]
    pub(crate) clipboard_reads: usize,
    /// Held before the result of the next job is used.
    #[cfg(test)]
    pub(crate) completion_gate: Option<gpui::Task<()>>,
    #[cfg(test)]
    pub(crate) publication_gate: Option<crate::handoff::AsyncPublicationGate>,
    #[cfg(test)]
    pub(crate) core_timeout: Option<std::time::Duration>,
    #[cfg(test)]
    pub(crate) core_test: Option<std::sync::Arc<crate::handoff_ticket::TestHooks>>,
}

impl Pastes {
    fn next(&mut self) -> u64 {
        self.last = self.last.wrapping_add(1);
        self.last
    }
    pub(crate) fn busy(&self) -> bool {
        self.running >= LIMIT
    }
    /// How far the newest upload's path is.
    #[cfg(test)]
    pub(crate) fn delivery(&self) -> Option<sheprd_core_client::Delivery> {
        self.uploads.values().last()?.delivery()
    }
}

impl Smoke {
    /// Paste, from a key, a menu or a button: at the terminal, or into the
    /// field that has the cursor.
    pub(crate) fn start_paste(&mut self, image_only: bool, cx: &mut Context<Self>) {
        self.sync_input(None, cx);
        match self.input_port.core.place() {
            Place::Terminal(_) => {}
            Place::Field(id) => {
                let event = yebisu_input::Effect::Field(*id, yebisu_input::FieldEvent::Paste);
                return self.carry_out(vec![event], None, cx);
            }
            Place::Nowhere => return,
        }
        cx.notify();
        if self.input_port.pastes.busy() {
            self.terminal.live.status = "Paste refused: earlier pastes are still running".into();
            return;
        }
        let id = self.input_port.pastes.next();
        let (_, effects) = self.input_port.core.paste(id, false);
        self.carry_out(effects, None, cx);
        #[cfg(test)]
        {
            self.input_port.pastes.clipboard_reads += 1;
        }
        match crate::handoff_clipboard::read(image_only, cx) {
            Ok(Payload::Text(text)) if text.len() <= TEXT_LIMIT => {
                self.paste_prepared(id, Content::Ready(Prepared::Text(text)), cx);
            }
            Ok(payload) => self.prepare_paste(id, payload, cx),
            Err(error) => self.paste_failed(id, message(error), cx),
        }
    }

    /// Re-encodes an image off the UI thread.
    fn prepare_paste(&mut self, id: u64, payload: Payload, cx: &mut Context<Self>) {
        let done = self.terminal.core_mode.then(|| {
            let done = self.input_port.pastes.next();
            let (_, effects) = self.input_port.core.paste(done, false);
            self.carry_out(effects, None, cx);
            done
        });
        let limit = match done {
            Some(_) => CORE_IMAGE_LIMIT,
            None => MAX_CLIPBOARD_IMAGE_PAYLOAD,
        };
        self.terminal.live.status = "Preparing image".into();
        self.input_port.pastes.running += 1;
        let work = cx
            .background_executor()
            .spawn(async move { prepare(payload, limit) });
        #[cfg(test)]
        let gate = self.input_port.pastes.completion_gate.take();
        cx.spawn(async move |this, cx| {
            let prepared = work.await;
            #[cfg(test)]
            if let Some(gate) = gate {
                gate.await;
            }
            this.update(cx, |this, cx| {
                this.input_port.pastes.running -= 1;
                let content = match (prepared, done) {
                    (Ok(Prepared::Image(bytes)), Some(done)) => Ok(Content::Upload { bytes, done }),
                    (Ok(prepared), _) => Ok(Content::Ready(prepared)),
                    (Err(error), _) => Err(error),
                };
                match content {
                    Ok(content) => this.paste_prepared(id, content, cx),
                    Err(error) => {
                        this.paste_failed(id, message(error), cx);
                        if let Some(done) = done {
                            let effects = this.input_port.core.paste_failed(done);
                            this.carry_out(effects, None, cx);
                        }
                    }
                }
            })
            .ok();
        })
        .detach();
    }

    fn paste_prepared(&mut self, id: u64, content: Content, cx: &mut Context<Self>) {
        self.input_port.pastes.content.insert(id, content);
        let effects = self.input_port.core.paste_ready(id);
        self.carry_out(effects, None, cx);
        // Its terminal went away while it was prepared.
        self.forget_refused_pastes();
        cx.notify();
    }

    /// The paste is given up; what was typed after it goes out.
    fn paste_failed(&mut self, id: u64, why: String, cx: &mut Context<Self>) {
        let effects = self.input_port.core.paste_failed(id);
        self.carry_out(effects, None, cx);
        self.terminal.live.status.clone_from(&why);
        self.show_unsent(why);
        cx.notify();
    }

    /// Drops the content of pastes the core no longer waits for.
    pub(super) fn forget_refused_pastes(&mut self) {
        let core = &self.input_port.core;
        self.input_port
            .pastes
            .content
            .retain(|id, _| core.holds_paste(*id));
        self.input_port.pastes.uploads.retain(|done, upload| {
            let wanted = core.holds_paste(*done);
            if !wanted {
                upload.cancel();
            }
            wanted
        });
    }

    /// The paste's turn has come.
    pub(super) fn deliver_paste(&mut self, target: &Target, id: u64, cx: &mut Context<Self>) {
        let Some(content) = self.input_port.pastes.content.remove(&id) else {
            return;
        };
        let core = self
            .board
            .terminals(&self.terminal)
            .find(|view| view.link.current(target.generation))
            .is_some_and(|view| view.core_mode);
        match content {
            Content::Uploaded => {}
            Content::Upload { bytes, done } => {
                let upload = self.start_core_image(target, bytes, done, cx);
                self.input_port
                    .pastes
                    .uploads
                    .extend(upload.map(|upload| (done, upload)));
            }
            Content::Ready(Prepared::Text(text)) if core => {
                // Encoded for the terminal's mode by the same worker as keys.
                self.send_event(target, ClientPaneInputEvent::Paste(text));
                crate::qa_ax::core::count("pasted_texts");
            }
            Content::Ready(prepared) => self.publish_paste(target, prepared, cx),
        }
    }

    /// Herdr 1: takes a slot in the connection's ordered queue now and fills
    /// it from a worker, as encoding a large paste takes too long here.
    fn publish_paste(&mut self, target: &Target, prepared: Prepared, cx: &mut Context<Self>) {
        let wire = match &target.target {
            InputTarget::Pane(id) => ClientClipboardImageTarget::Pane(id.clone()),
            InputTarget::Popup(id) => ClientClipboardImageTarget::Popup(id.clone()),
        };
        let view = self
            .board
            .terminals(&self.terminal)
            .find(|view| view.link.current(target.generation));
        let reserved = view.and_then(|view| {
            let handle = view.link.handle.as_ref()?;
            let slot = handle.reserve_clipboard_input(&target.boot, wire);
            Some((slot, view.link.inbox.clone()))
        });
        let Some((slot, inbox)) = reserved else {
            return self.refuse_input(yebisu_input::Why::TerminalGone);
        };
        let slot = match slot {
            Ok(slot) => slot,
            Err(error) => {
                self.terminal.live.status = error.to_string();
                return;
            }
        };
        let pastes = &mut self.input_port.pastes;
        pastes
            .cancellations
            .retain(|earlier| !earlier.is_finished());
        pastes.cancellations.push(slot.cancellation_handle());
        pastes.running += 1;
        #[cfg(test)]
        let gate = pastes.publication_gate.take();
        let target = target.clone();
        let generation = target.generation;
        let work = cx.background_executor().spawn(async move {
            #[cfg(test)]
            if let Some(gate) = gate {
                gate.await;
            }
            let live = inbox
                .lock()
                .map_err(|_| crate::Error::Ssh("Paste state unavailable".into()))?;
            if !Reach::of(&live).holds(&target) {
                return Err(crate::Error::Ssh(
                    "Paste refused: its terminal is gone".into(),
                ));
            }
            prepared
                .publish(slot)
                .map_err(|error| crate::Error::Ssh(error.to_string()))
        });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            this.update(cx, |this, cx| {
                this.input_port.pastes.running -= 1;
                this.observation.record(serde_json::json!({
                    "kind": "p8-paste-result",
                    "result": result.as_ref().map(|()| "queued").map_err(ToString::to_string),
                }));
                match result {
                    Ok(()) if !this.terminal.link.current(generation) => {}
                    Ok(()) => this.terminal.live.status = "Paste queued".into(),
                    Err(error) => {
                        let why = message(error);
                        this.terminal.live.status.clone_from(&why);
                        this.show_unsent(why);
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// A Herdr 2 image ended, pasted or not.
    pub(crate) fn image_uploaded(
        &mut self,
        done: u64,
        result: Result<(), String>,
        cx: &mut Context<Self>,
    ) {
        self.input_port.pastes.uploads.remove(&done);
        if !self.input_port.core.holds_paste(done) {
            // Its terminal went away, and the person was told then.
            return;
        }
        match result {
            Ok(()) => {
                self.terminal.live.status = "Paste queued".into();
                crate::qa_ax::core::count("pasted_images");
                self.paste_prepared(done, Content::Uploaded, cx);
            }
            Err(why) => {
                crate::qa_ax::core::count("paste_failures");
                self.paste_failed(done, why, cx);
            }
        }
    }
}
