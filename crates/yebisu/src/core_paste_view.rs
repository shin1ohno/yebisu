//! UI reservation and completion for Herdr 2 image pastes.
use crate::{
    app::Smoke,
    core::{Command, PasteOutcome},
    handoff_ticket::{Cancellation, PasteTicket, Queued},
    input_target::Target,
};
use gpui::Context;
use std::{
    sync::mpsc::{self, Receiver, RecvTimeoutError},
    time::{Duration, Instant},
};

const OUTCOME_TIMEOUT: Duration = Duration::from_secs(20);
const SETTLE_TIMEOUT: Duration = Duration::from_secs(6);

pub(crate) fn await_outcome(
    receive: Receiver<PasteOutcome>,
    ticket: PasteTicket,
    timeout: Duration,
) -> Result<Queued, String> {
    match receive.recv_timeout(timeout) {
        Ok(outcome) if outcome.serial == ticket.serial => outcome.result,
        Ok(_) => {
            ticket.cancel();
            Err("Paste failed: unexpected host answer".into())
        }
        Err(RecvTimeoutError::Disconnected) => {
            ticket.cancel();
            Err("Paste failed: connection lost".into())
        }
        Err(RecvTimeoutError::Timeout) => {
            let cancellation = ticket.cancel();
            #[cfg(test)]
            ticket
                .test
                .timed_out
                .store(true, std::sync::atomic::Ordering::Release);
            match cancellation {
                Cancellation::Unsent => Err("Paste failed: host did not answer".into()),
                Cancellation::Sent => Ok(Queued),
                Cancellation::Sending => {
                    let deadline = Instant::now() + SETTLE_TIMEOUT;
                    loop {
                        match ticket.delivery() {
                            Some(sheprd_core_client::Delivery::Written) => return Ok(Queued),
                            Some(sheprd_core_client::Delivery::Writing)
                                if Instant::now() < deadline =>
                            {
                                std::thread::sleep(Duration::from_millis(10))
                            }
                            _ => return Err("Paste failed: connection lost".into()),
                        }
                    }
                }
            }
        }
    }
}

/// An image on its way to a Herdr 2 terminal.
pub(crate) struct Upload(PasteTicket);

impl Upload {
    /// Its terminal is gone, or nobody waits for it any more.
    pub(crate) fn cancel(&self) {
        self.0.cancel();
    }
    #[cfg(test)]
    pub(crate) fn delivery(&self) -> Option<sheprd_core_client::Delivery> {
        self.0.delivery()
    }
}

impl Smoke {
    /// Uploads `bytes` to `target` and has the worker paste their path.
    /// `done` names the paste for `image_uploaded`.
    pub(crate) fn start_core_image(
        &mut self,
        target: &Target,
        bytes: Vec<u8>,
        done: u64,
        cx: &mut Context<Self>,
    ) -> Option<Upload> {
        let ticket = PasteTicket::new(done);
        #[cfg(test)]
        let ticket = {
            let mut ticket = ticket;
            ticket.test = self.input_port.pastes.core_test.take().unwrap_or_default();
            ticket
        };
        let (reply, receive) = mpsc::sync_channel(1);
        let sent = self
            .board
            .terminals(&self.terminal)
            .find(|view| view.link.current(target.generation))
            .and_then(|view| view.core.as_ref())
            .ok_or("Paste failed: connection lost")
            .and_then(|core| {
                core.send(Command::PutImage {
                    destination: target.clone(),
                    ticket: ticket.clone(),
                    bytes,
                    reply,
                })
                .map_err(|_| "Paste failed: connection busy")
            });
        if let Err(why) = sent {
            ticket.cancel();
            self.image_uploaded(done, Err(why.into()), cx);
            return None;
        }
        self.input_port.pastes.running += 1;
        #[cfg(test)]
        let timeout = self
            .input_port
            .pastes
            .core_timeout
            .unwrap_or(OUTCOME_TIMEOUT);
        #[cfg(not(test))]
        let timeout = OUTCOME_TIMEOUT;
        let upload = Upload(ticket.clone());
        #[cfg(test)]
        let work = crate::core::paste_test_support::outcome(
            cx.background_executor(),
            receive,
            ticket,
            timeout,
        );
        #[cfg(not(test))]
        let work = cx
            .background_executor()
            .spawn(async move { await_outcome(receive, ticket, timeout) });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            this.update(cx, |this, cx| {
                this.input_port.pastes.running -= 1;
                this.image_uploaded(done, result.map(drop), cx);
            })
            .ok();
        })
        .detach();
        Some(upload)
    }
}
