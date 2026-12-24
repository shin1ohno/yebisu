//! The message on its way. The desk says each step (`yebisu_parity::compose`);
//! this file does it: one paste through the terminal's FIFO, then Return, and
//! only then the keys that were typed meanwhile.
use super::target_of;
use crate::{
    app::Smoke,
    core::{Command, PasteOutcome, Render, Upload},
    handoff_ticket::{Cancellation, PasteTicket},
    terminal::{HeldKeys, InputTarget},
    terminal_input::GeneratedInput,
};
use gpui::{Context, KeyDownEvent, Keystroke, Window};
use sheprd_client::{
    clipboard::ClipboardImageCancellation,
    protocol::{ClientClipboardImageTarget, ClientPaneInputEvent},
};
use sheprd_core_client::Delivery;
use std::{
    sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TryRecvError},
    time::{Duration, Instant},
};
use yebisu_parity::compose::{
    CANCEL_WAIT_MS, Outgoing, PASTE_WAIT_MS, Phase, Report, SendFailure, SendId, Sent, Step,
    Target, Template,
};

/// How long a paste that is being written can take to end.
const SETTLE: Duration = Duration::from_secs(6);
const POLL: Duration = Duration::from_millis(5);
/// The desk never asks for more steps than this in one turn.
const STEPS: usize = 8;

/// The message that the desk sends now.
pub(super) struct Sending {
    id: SendId,
    target: Target,
    template: Template,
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
}

impl Smoke {
    /// Runs on the 33 ms app timer.
    pub(crate) fn poll_compose(&mut self, cx: &mut Context<Self>) {
        self.step_compose(cx);
        let state = self.compose_qa(cx);
        crate::qa_ax::report("compose", || state);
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
            composed,
            ..
        }) = result
        else {
            return;
        };
        self.shell.compose.open = None;
        self.shell.compose.sending = Some(Sending {
            id,
            target,
            template,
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
        if front != sending.target {
            return Some(front);
        }
        if sending.work.is_none() && sending.serial != Some(serial) {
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
        }
        self.terminal.input.ready.then_some(front)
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
                Step::Finish(sent) => self.end_compose(Ok(sent)),
                Step::Restore(failure) => self.end_compose(Err(failure)),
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
    /// upload of its photos. A thread waits for the end, never the UI.
    fn start_message(&mut self, text: Option<String>, cx: &mut Context<Self>) {
        // What was typed before Send goes first.
        self.flush_terminal();
        let Some(stamp) = self.handoff.stamp.clone() else {
            return self.report_compose(Report::Failed(SendFailure::TargetChanged), cx);
        };
        let Some(template) = self
            .shell
            .compose
            .sending
            .as_ref()
            .map(|sending| sending.template.clone())
        else {
            return;
        };
        let serial = self.handoff.serial;
        let (tell, answer) = mpsc::sync_channel(1);
        let started = if let Some(core) = &self.terminal.core {
            let ticket = PasteTicket::new(serial);
            let (reply, receive) = mpsc::sync_channel(1);
            let upload = Upload {
                files: Vec::new(),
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
                let limit = Duration::from_millis(PASTE_WAIT_MS + CANCEL_WAIT_MS);
                let watched = ticket.clone();
                spawn(tell, move || core_end(&receive, &watched, limit))?;
                self.handoff.core_ticket = Some(ticket.clone());
                Ok(Stop::Core(ticket))
            })
        } else {
            self.bridge_paste(stamp.destination, text.unwrap_or_default(), tell)
        };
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

    /// Herdr 1: the paste goes through a reserved place in the connection's
    /// FIFO, which says when it was written.
    fn bridge_paste(
        &mut self,
        destination: crate::terminal_input::Destination,
        text: String,
        tell: SyncSender<Report>,
    ) -> Result<Stop, SendFailure> {
        let target = match &destination.target {
            InputTarget::Pane(id) => ClientClipboardImageTarget::Pane(id.clone()),
            InputTarget::Popup(id) => ClientClipboardImageTarget::Popup(id.clone()),
        };
        let handle = self
            .terminal
            .link
            .handle
            .as_ref()
            .ok_or(SendFailure::Disconnected)?;
        let slot = handle
            .reserve_clipboard_input(&destination.boot, target)
            .map_err(|_| SendFailure::Refused)?;
        let cancellation = slot.cancellation_handle();
        let watched = cancellation.clone();
        let inbox = self.terminal.link.inbox.clone();
        spawn(tell, move || {
            let published = {
                let Ok(live) = inbox.lock() else {
                    return Report::Failed(SendFailure::Disconnected);
                };
                if crate::terminal_input::destination(&live, destination.generation).as_ref()
                    != Some(&destination)
                {
                    return Report::Failed(SendFailure::TargetChanged);
                }
                slot.complete_input(ClientPaneInputEvent::Paste(text))
            };
            if published.is_err() {
                return Report::Failed(SendFailure::Refused);
            }
            let end = Instant::now() + SETTLE;
            while !watched.is_finished() {
                if Instant::now() >= end {
                    // The slot closes, and its text can be half written.
                    watched.cancel();
                    return Report::Failed(SendFailure::MaybeSent);
                }
                std::thread::sleep(POLL);
            }
            Report::Pasted
        })?;
        self.handoff.cancellation = Some(cancellation.clone());
        Ok(Stop::Bridge(cancellation))
    }

    /// Takes the end of the paste from its thread.
    fn take_compose_answer(&mut self, cx: &Context<Self>) {
        let Some(sending) = &mut self.shell.compose.sending else {
            return;
        };
        let Some(work) = &sending.work else { return };
        let mut report = match work.answer.try_recv() {
            Ok(report) => report,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Report::Failed(SendFailure::MaybeSent),
        };
        let current = sending.serial == Some(self.handoff.serial);
        let bridge = matches!(work.stop, Stop::Bridge(_));
        sending.work = None;
        self.handoff.workers = self.handoff.workers.saturating_sub(1);
        // A changed pane cancelled the paste. Herdr 2 says that nothing left;
        // the Herdr 1 connection says only that the place in its FIFO is gone.
        if !current && self.terminal.live.connected {
            match report {
                Report::Failed(SendFailure::Disconnected) => {
                    report = Report::Failed(SendFailure::TargetChanged);
                }
                Report::Pasted if bridge => report = Report::Failed(SendFailure::MaybeSent),
                _ => {}
            }
        }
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
        let sent = self.try_send_terminal(GeneratedInput { destination, event });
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
    fn end_compose(&mut self, end: Result<Sent, SendFailure>) {
        let serial = self.shell.compose.sending.take().and_then(|sending| {
            if sending.work.is_some() {
                self.handoff.workers = self.handoff.workers.saturating_sub(1);
            }
            sending.serial
        });
        let current = serial == Some(self.handoff.serial);
        match end {
            Ok(sent) => {
                if current {
                    self.handoff.preparing = false;
                    self.handoff.refused_tail = false;
                    for event in std::mem::take(&mut self.handoff.held) {
                        self.send_terminal(event);
                    }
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
