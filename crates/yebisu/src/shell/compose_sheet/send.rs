//! The message on its way. The desk says each step (`yebisu_parity::compose`);
//! this file does it: one paste through the terminal's FIFO, then Return, and
//! only then the keys that were typed meanwhile.
use super::{
    host_files::{HostFile, Put},
    target_of,
};
use crate::{
    app::Smoke,
    core::{Command, PasteOutcome, Render, Upload},
    handoff_ticket::{Cancellation, PasteTicket},
    terminal::{HeldKeys, InputTarget},
    terminal_input::GeneratedInput,
};
use gpui::{Context, KeyDownEvent, Keystroke, Window};
use sheprd_client::{
    clipboard::{ClipboardImageCancellation, ClipboardImageUpload},
    protocol::{ClientClipboardImageTarget, ClientPaneInputEvent},
};
use sheprd_core_client::Delivery;
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TryRecvError},
    },
    time::{Duration, Instant},
};
use yebisu_parity::compose::{
    AttachmentId, CANCEL_WAIT_MS, Outgoing, PASTE_WAIT_MS, Phase, Report, SendFailure, SendId,
    Sent, Step, Target, Template, upload_limit_ms,
};

/// How long a paste that is being written can take to end.
const SETTLE: Duration = Duration::from_secs(6);
/// How long a connection takes to come to the next place in its FIFO, unless
/// it waits for an answer of the host. One that ended is known long before.
const NEXT_PLACE: Duration = Duration::from_secs(1);
const POLL: Duration = Duration::from_millis(5);
/// The desk never asks for more steps than this in one turn.
const STEPS: usize = 8;

/// The message that the desk sends now.
pub(super) struct Sending {
    id: SendId,
    target: Target,
    template: Template,
    photos: Vec<AttachmentId>,
    /// The photos went through Herdr 1's own bridge, each as its own paste.
    pieces: Arc<AtomicBool>,
    work: Option<Work>,
    /// The paste that holds the keys typed meanwhile (`Handoff::serial`).
    serial: Option<u64>,
}

/// A thread that pastes, and how to stop it.
struct Work {
    answer: Receiver<Report>,
    stop: Stop,
}

enum Stop {
    Core(PasteTicket),
    Bridge(ClipboardImageCancellation),
    /// An upload to a Herdr 1 host.
    Files(Arc<AtomicBool>),
}

/// A photo with the name that it gets on the host.
type NamedFile = (String, Arc<Vec<u8>>);

impl Smoke {
    /// Runs on the 33 ms app timer.
    pub(crate) fn poll_compose(&mut self, cx: &mut Context<Self>) {
        self.poll_media(cx);
        self.step_compose(cx);
        if crate::qa_ax::enabled() {
            let state = self.compose_qa(cx);
            crate::qa_ax::report("compose", || state);
        }
    }

    /// Send was tapped and the sheet accepted it.
    pub(super) fn send_compose(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = &self.shell.compose.open else {
            return;
        };
        let field = open.field.clone();
        // The same pane after a new connection is the same terminal.
        let target = self
            .compose_destination()
            .map(|destination| target_of(&destination))
            .filter(|now| now.same_pane(&open.target))
            .unwrap_or_else(|| open.target.clone());
        let reader = self.compose_reader();
        let now = self.compose_now(cx);
        let desk = &mut self.shell.compose.desk;
        let result = field.update(cx, |field, cx| {
            cx.notify();
            desk.send_to(field.composer_mut(), target.clone(), reader, now)
        });
        // After an error the sheet is open again and shows the reason.
        let Ok(Outgoing {
            id,
            template,
            photos,
            composed,
            ..
        }) = result
        else {
            return;
        };
        self.shell.compose.open = None;
        self.leave_media();
        self.keep_closing_press(&field, window, cx);
        self.shell.compose.sending = Some(Sending {
            id,
            target,
            template,
            photos,
            pieces: Arc::default(),
            work: None,
            serial: None,
        });
        self.leave_compose(composed, window, cx);
        if !composed {
            // Send is an explicit gesture, as Paste is (docs/p8-contract.md).
            self.terminal.input.fresh_gesture();
        }
        self.step_compose(cx);
    }

    /// The terminal that takes input now, for the desk.
    fn compose_front(&mut self) -> Option<Target> {
        self.refresh_terminal_input();
        self.sync_handoff();
        let front = target_of(&self.handoff.stamp.as_ref()?.destination);
        let serial = self.handoff.serial;
        let sending = self.shell.compose.sending.as_mut()?;
        if !front.same_pane(&sending.target) {
            return Some(front);
        }
        // The connection can be a new one, after a time in the background.
        self.shell.compose.desk.follow(&front);
        if sending.serial != Some(serial) {
            // Another paste has the terminal: this message waits behind it. A
            // cancelled one, whose worker still runs, sends nothing more.
            let ticket = self.handoff.core_ticket.as_ref();
            let bridge = self.handoff.cancellation.as_ref();
            if self.handoff.preparing
                || ticket.is_some_and(|paste| !paste.is_finished())
                || bridge.is_some_and(|paste| !paste.is_finished())
            {
                return None;
            }
            // From here on, typed keys wait behind the message.
            sending.serial = Some(serial);
            self.handoff.preparing = true;
            self.handoff.message = true;
        }
        // Return waits for the end of a tap or a drag that selects.
        (self.terminal.input.ready && !self.handoff.blocks_input()).then_some(front)
    }

    fn step_compose(&mut self, cx: &mut Context<Self>) {
        for _ in 0..STEPS {
            if self.shell.compose.desk.sending().is_none() {
                return;
            }
            self.take_compose_answer(cx);
            let front = self.compose_front();
            let now = self.compose_now(cx);
            match self.shell.compose.desk.step(now, front.as_ref()) {
                Step::Wait => return,
                Step::Upload if self.terminal.core.is_none() => self.upload_photos(cx),
                Step::Upload => self.start_message(None, cx),
                Step::Paste(text) => self.start_message(Some(text), cx),
                Step::Type(key) => {
                    let sent = self.send_ahead(ClientPaneInputEvent::TextCommit(key));
                    self.report_compose(pasted(sent), cx);
                }
                Step::Right => {
                    self.press_ahead("right");
                }
                Step::Return => {
                    if !self.press_ahead("enter") {
                        self.report_compose(Report::ReturnRefused, cx);
                    }
                }
                Step::Cancel => self.stop_message(cx),
                Step::Finish(sent) => self.end_compose(Ok(sent), cx),
                Step::Restore(failure) => self.end_compose(Err(failure), cx),
            }
            cx.notify();
        }
    }

    fn report_compose(&mut self, report: Report, cx: &Context<Self>) {
        let now = self.compose_now(cx);
        let compose = &mut self.shell.compose;
        if let Some(sending) = &compose.sending {
            compose.desk.report(sending.id, now, report);
        }
    }

    /// Starts the one paste of the message: `text`, or on Herdr 2 also the
    /// upload of its photos. A thread waits for the end, never the UI. Only
    /// the desk stops it (`stop_message`), not a `Handoff::cancel`: a tap on
    /// the terminal is no reason to drop a message.
    fn start_message(&mut self, text: Option<String>, cx: &mut Context<Self>) {
        // What was typed before Send goes first.
        self.flush_terminal();
        let Some(stamp) = self.handoff.stamp.clone() else {
            return self.report_compose(Report::Failed(SendFailure::TargetChanged), cx);
        };
        let Some(sending) = &self.shell.compose.sending else {
            return;
        };
        let template = sending.template.clone();
        // With `text` the photos are on the host already.
        let Some(files) = (if text.is_some() {
            Some(Vec::new())
        } else {
            self.message_files()
        }) else {
            return self.report_compose(Report::Failed(SendFailure::Upload), cx);
        };
        let serial = self.handoff.serial;
        let (tell, answer) = mpsc::sync_channel(1);
        let started = if let Some(core) = &self.terminal.core {
            let ticket = PasteTicket::new(serial);
            let (reply, receive) = mpsc::sync_channel(1);
            let limit = PASTE_WAIT_MS.max(upload_limit_ms(files.len())) + CANCEL_WAIT_MS;
            let upload = Upload {
                files,
                render: Render::Message(template),
            };
            core.send(Command::PutImage {
                destination: stamp.destination,
                ticket: ticket.clone(),
                upload,
                reply,
            })
            .map_err(|_| SendFailure::Refused)
            .and_then(|()| {
                let limit = Duration::from_millis(limit);
                let watched = ticket.clone();
                // Without a thread that waits for it, nothing may be pasted.
                spawn(tell, move || core_end(&receive, &watched, limit)).inspect_err(|_| {
                    ticket.cancel();
                })?;
                Ok(Stop::Core(ticket))
            })
        } else {
            self.bridge_paste(stamp.destination, text.unwrap_or_default(), tell)
        };
        self.watch_message(started, answer, cx);
    }

    fn watch_message(
        &mut self,
        started: Result<Stop, SendFailure>,
        answer: Receiver<Report>,
        cx: &Context<Self>,
    ) {
        match started {
            Ok(stop) => {
                self.handoff.workers += 1;
                if let Some(sending) = &mut self.shell.compose.sending {
                    sending.work = Some(Work { answer, stop });
                }
            }
            Err(failure) => self.report_compose(Report::Failed(failure), cx),
        }
    }

    /// The photos of the message in order, or `None` when one is missing.
    fn message_files(&self) -> Option<Vec<NamedFile>> {
        let compose = &self.shell.compose;
        let photos = &compose.sending.as_ref()?.photos;
        photos
            .iter()
            .enumerate()
            .map(|(index, id)| {
                let photo = compose.photos.get(*id)?;
                let name = format!("photo-{}.{}", index + 1, photo.extension);
                Some((name, photo.bytes.clone()))
            })
            .collect()
    }

    /// Herdr 1: every photo goes to the host first, so that the message can be
    /// one paste with all paths. If the host does not take files that way, the
    /// photos go through Herdr 1's bridge, which pastes each path by itself.
    fn upload_photos(&mut self, cx: &Context<Self>) {
        self.flush_terminal();
        let Some(put) = self.host_files() else {
            return self.report_compose(Report::Failed(SendFailure::Upload), cx);
        };
        let (Some(files), Some(sending), Some(stamp), Some(handle)) = (
            self.message_files(),
            &self.shell.compose.sending,
            &self.handoff.stamp,
            &self.terminal.link.handle,
        ) else {
            return self.report_compose(Report::Failed(SendFailure::Upload), cx);
        };
        let host = self.terminal.reconnect.target.clone();
        let stop = Arc::new(AtomicBool::new(false));
        let seen = stop.clone();
        let pieces = sending.pieces.clone();
        let bridge = Bridge {
            handle: handle.clone(),
            inbox: self.terminal.link.inbox.clone(),
            destination: stamp.destination.clone(),
        };
        let text = sending.template.text().to_owned();
        let (tell, answer) = mpsc::sync_channel(1);
        let started = spawn(tell, move || {
            let paths = files
                .iter()
                .map(|(name, bytes)| {
                    let host = &host;
                    put(HostFile { host, name, bytes }, &seen)
                })
                .collect::<Result<Vec<_>, _>>();
            match paths {
                Ok(paths) => Report::Uploaded(paths),
                _ if seen.load(Ordering::Acquire) => Report::Failed(SendFailure::Cancelled),
                Err(SendFailure::Upload) => {
                    pieces.store(true, Ordering::SeqCst);
                    bridge.photos(files, text, &seen)
                }
                Err(failure) => Report::Failed(failure),
            }
        })
        .map(|()| Stop::Files(stop));
        self.watch_message(started, answer, cx);
    }

    fn host_files(&self) -> Option<Put> {
        let own = self.shell.compose.host_files.clone();
        #[cfg(target_os = "ios")]
        let own = own.or_else(|| Some(super::host_files::ssh()));
        own
    }

    /// Herdr 1: the paste goes through a reserved place in the connection's
    /// FIFO, which says when it was written.
    fn bridge_paste(
        &mut self,
        destination: crate::terminal_input::Destination,
        text: String,
        tell: SyncSender<Report>,
    ) -> Result<Stop, SendFailure> {
        let handle = self.terminal.link.handle.clone();
        let bridge = Bridge {
            handle: handle.ok_or(SendFailure::Disconnected)?,
            inbox: self.terminal.link.inbox.clone(),
            destination,
        };
        // Reserved here: keys typed from now on are behind the message.
        let slot = bridge.slot()?;
        let cancellation = slot.cancellation_handle();
        spawn(tell, move || {
            match bridge.put(slot, |slot| {
                slot.complete_input(ClientPaneInputEvent::Paste(text))
            }) {
                Ok(()) => Report::Pasted,
                Err(failure) => Report::Failed(failure),
            }
        })?;
        Ok(Stop::Bridge(cancellation))
    }

    /// Takes the end of the paste from its thread.
    fn take_compose_answer(&mut self, cx: &Context<Self>) {
        let Some(sending) = &mut self.shell.compose.sending else {
            return;
        };
        let Some(work) = &sending.work else { return };
        let report = match work.answer.try_recv() {
            Ok(report) => report,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Report::Failed(SendFailure::MaybeSent),
        };
        sending.work = None;
        self.handoff.workers = self.handoff.workers.saturating_sub(1);
        self.report_compose(report, cx);
    }

    /// The desk stopped waiting, or the person cancelled.
    fn stop_message(&mut self, cx: &mut Context<Self>) {
        let work = self
            .shell
            .compose
            .sending
            .as_ref()
            .and_then(|sending| sending.work.as_ref());
        let report = match work.map(|work| &work.stop) {
            Some(Stop::Core(ticket)) => match ticket.cancel() {
                Cancellation::Unsent => Some(Report::Failed(SendFailure::Cancelled)),
                Cancellation::Sent => Some(Report::Pasted),
                // The thread says how the write ended.
                Cancellation::Sending => None,
            },
            Some(Stop::Bridge(paste)) => {
                paste.cancel();
                Some(Report::Failed(SendFailure::MaybeSent))
            }
            // An upload pastes nothing. Only the bridge does, and it looks at
            // `stop` after it said that it takes over (`pieces`).
            Some(Stop::Files(stop)) => {
                stop.store(true, Ordering::SeqCst);
                let bridge = self
                    .shell
                    .compose
                    .sending
                    .as_ref()
                    .is_some_and(|sending| sending.pieces.load(Ordering::SeqCst));
                (!bridge).then_some(Report::Failed(SendFailure::Cancelled))
            }
            None => Some(Report::Failed(SendFailure::Cancelled)),
        };
        if let Some(report) = report {
            self.report_compose(report, cx);
        }
    }

    /// Sends one event before the keys that wait behind the message.
    fn send_ahead(&mut self, event: ClientPaneInputEvent) -> bool {
        let Some(destination) = self.terminal.input.destination.clone() else {
            return false;
        };
        let serial = self.handoff.serial;
        let waiting = std::mem::take(&mut self.handoff.preparing);
        let sent = self.send_terminal(GeneratedInput { destination, event });
        // A changed target ended the wait and dropped the keys.
        self.handoff.preparing = waiting && self.handoff.serial == serial;
        sent
    }

    /// Presses a key for the message, in the keyboard mode of the program.
    /// It is no key of the person: it releases no input fence.
    fn press_ahead(&mut self, key: &str) -> bool {
        let stroke = KeyDownEvent {
            keystroke: Keystroke {
                key: key.into(),
                ..Keystroke::default()
            },
            is_held: false,
            prefer_character_input: false,
        };
        let Some(event) = crate::terminal::key_input(&stroke, false) else {
            return false;
        };
        let mut held = HeldKeys::default();
        let press = held.press(key, event, self.terminal.input.report_all);
        let sent = self.send_ahead(press);
        if sent && let Some(release) = held.release(key) {
            self.send_ahead(release);
        }
        sent
    }

    /// The message ended: the keys typed meanwhile follow it, or after a
    /// failure they are dropped, as behind a failed paste.
    fn end_compose(&mut self, end: Result<Sent, SendFailure>, cx: &Context<Self>) {
        let pieces = self
            .shell
            .compose
            .sending
            .as_ref()
            .is_some_and(|sending| sending.pieces.load(Ordering::Acquire));
        self.drop_unused_photos(cx);
        let serial = self.shell.compose.sending.take().and_then(|sending| {
            if sending.work.is_some() {
                self.handoff.workers = self.handoff.workers.saturating_sub(1);
            }
            sending.serial
        });
        let current = serial == Some(self.handoff.serial);
        self.handoff.message = false;
        match end {
            Ok(sent) => {
                if current {
                    self.handoff.preparing = false;
                    self.handoff.refused_tail = false;
                    self.refresh_terminal_input();
                    for event in std::mem::take(&mut self.handoff.held) {
                        self.terminal.input.queue(event);
                        self.flush_terminal();
                    }
                }
                if pieces {
                    self.notifications
                        .set_status("Sent in several pastes: the host took no files over SSH");
                }
                self.terminal.live.status = match sent {
                    Sent::WithReturn => "Message sent",
                    Sent::TextOnly => "Message sent without Return",
                    Sent::ReturnSkipped => "Message sent, but Return was not pressed",
                }
                .into();
                crate::qa_ax::count("compose_sent");
            }
            Err(failure) => {
                if current {
                    self.handoff.cancel();
                }
                self.terminal.live.status = failure.to_string();
                self.notifications.set_status(failure.to_string());
                crate::qa_ax::count("compose_failed");
            }
        }
    }

    /// How far the message is, for the button in the status bar.
    pub(super) fn compose_phase(&self) -> Option<Phase> {
        self.shell.compose.desk.sending().map(|(.., phase)| phase)
    }
}

/// The way of a Herdr 1 paste: a reserved place in the connection's FIFO.
struct Bridge {
    handle: sheprd_client::ClientHandle,
    inbox: Arc<std::sync::Mutex<crate::live::Live>>,
    destination: crate::terminal_input::Destination,
}

impl Bridge {
    fn slot(&self) -> Result<ClipboardImageUpload, SendFailure> {
        let target = match &self.destination.target {
            InputTarget::Pane(id) => ClientClipboardImageTarget::Pane(id.clone()),
            InputTarget::Popup(id) => ClientClipboardImageTarget::Popup(id.clone()),
        };
        self.handle
            .reserve_clipboard_input(&self.destination.boot, target)
            .map_err(|_| SendFailure::Refused)
    }

    /// Publishes one paste for the pane of the message, and waits until it is
    /// written. Blocks: only the message's thread calls this.
    fn put(
        &self,
        slot: ClipboardImageUpload,
        publish: impl FnOnce(ClipboardImageUpload) -> sheprd_client::Result<()>,
    ) -> Result<(), SendFailure> {
        let watched = slot.cancellation_handle();
        {
            let live = self.inbox.lock().map_err(|_| SendFailure::Disconnected)?;
            let now = crate::terminal_input::destination(&live, self.destination.generation);
            if now.as_ref() != Some(&self.destination) {
                return Err(SendFailure::TargetChanged);
            }
        }
        publish(slot).map_err(|_| SendFailure::Refused)?;
        if !finished_in(&watched, SETTLE) {
            // The place closes, and its text can be half written.
            watched.cancel();
            return Err(SendFailure::MaybeSent);
        }
        // The place also goes away with the connection. Only a connection that
        // comes to the next place in its FIFO has written this one.
        let next = self.slot().map_err(|_| SendFailure::MaybeSent)?;
        let passed = next.cancellation_handle();
        drop(next);
        finished_in(&passed, NEXT_PLACE);
        self.slot().map(drop).map_err(|_| SendFailure::MaybeSent)
    }

    /// Every photo by itself, then the text.
    fn photos(&self, files: Vec<NamedFile>, text: String, stop: &AtomicBool) -> Report {
        let mut sent = false;
        let mut send = |publish: &dyn Fn(ClipboardImageUpload) -> sheprd_client::Result<()>| {
            if stop.load(Ordering::SeqCst) {
                return Err(SendFailure::Cancelled);
            }
            self.put(self.slot()?, publish)?;
            sent = true;
            Ok(())
        };
        let result = files
            .iter()
            .try_for_each(|(name, bytes)| {
                let kind = name.rsplit('.').next().unwrap_or("png");
                send(&|slot| slot.complete(kind, bytes.as_ref().clone()))
            })
            .and_then(|()| {
                if text.is_empty() {
                    return Ok(());
                }
                let text = format!(" {text}");
                send(&|slot| slot.complete_input(ClientPaneInputEvent::Paste(text.clone())))
            });
        match result {
            Ok(()) => Report::Pasted,
            // Some of it is in the terminal already.
            Err(_) if sent => Report::Failed(SendFailure::MaybeSent),
            Err(failure) => Report::Failed(failure),
        }
    }
}

/// Waits until a place in the FIFO is gone; false after `limit`.
fn finished_in(place: &ClipboardImageCancellation, limit: Duration) -> bool {
    let end = Instant::now() + limit;
    while !place.is_finished() {
        if Instant::now() >= end {
            return false;
        }
        std::thread::sleep(POLL);
    }
    true
}

fn pasted(sent: bool) -> Report {
    if sent {
        Report::Pasted
    } else {
        Report::Failed(SendFailure::Refused)
    }
}

/// Runs `work` on its own thread; there is one message at a time.
fn spawn(
    tell: SyncSender<Report>,
    work: impl FnOnce() -> Report + Send + 'static,
) -> Result<(), SendFailure> {
    std::thread::Builder::new()
        .name("yebisu-compose".into())
        .spawn(move || {
            let _ = tell.send(work());
        })
        .map(drop)
        .map_err(|_| SendFailure::Refused)
}

/// Waits until the core worker wrote the paste or refused it.
pub(super) fn core_end(
    receive: &Receiver<PasteOutcome>,
    ticket: &PasteTicket,
    limit: Duration,
) -> Report {
    match receive.recv_timeout(limit) {
        Ok(PasteOutcome { result: Ok(_), .. }) => written(ticket),
        Ok(PasteOutcome {
            result: Err(error), ..
        }) => Report::Failed(error.failure),
        Err(error) => match ticket.cancel() {
            Cancellation::Unsent if error == RecvTimeoutError::Disconnected => {
                Report::Failed(SendFailure::Disconnected)
            }
            Cancellation::Unsent => Report::Failed(SendFailure::TimedOut),
            Cancellation::Sent => Report::Pasted,
            Cancellation::Sending => written(ticket),
        },
    }
}

fn written(ticket: &PasteTicket) -> Report {
    let end = Instant::now() + SETTLE;
    loop {
        match ticket.delivery() {
            Some(Delivery::Written) => return Report::Pasted,
            Some(Delivery::Queued | Delivery::Writing) if Instant::now() < end => {
                std::thread::sleep(POLL);
            }
            Some(Delivery::Queued) if ticket.cancel() == Cancellation::Unsent => {
                return Report::Failed(SendFailure::TimedOut);
            }
            // Nothing of it left.
            Some(Delivery::Dropped) => return Report::Failed(SendFailure::Disconnected),
            _ => return Report::Failed(SendFailure::MaybeSent),
        }
    }
}
