use super::observer::Attached;
use super::{PasteOutcome, paste_path};
use crate::{
    core_file_paste::part,
    handoff_ticket::{PasteError, PasteTicket, Queued},
    terminal_input::Destination,
};
use sheprd_core_client::{CoreBackend, Error, wire::Put};
use std::{
    collections::BTreeMap,
    sync::{
        Arc,
        mpsc::{self, Receiver, Sender, SyncSender},
    },
};
use yebisu_parity::compose::{SendFailure, Template};

const BAD_ANSWER: &str = "Paste failed: unexpected host answer";

/// Files for the host and the one paste that follows them.
pub(crate) struct Upload {
    /// Each name and its bytes, in the order of the paths.
    pub files: Vec<(String, Arc<Vec<u8>>)>,
    pub render: Render,
}

/// The text of the paste.
pub(crate) enum Render {
    /// The path of each file, with a space between.
    Paths,
    /// A message of the compose sheet, with a path for each photo.
    Message(Template),
}

impl Upload {
    /// Paste image: one PNG, whose path is the whole paste.
    pub fn image(png: Vec<u8>) -> Self {
        Self {
            files: vec![("paste.png".into(), Arc::new(png))],
            render: Render::Paths,
        }
    }

    /// Copied files under their own names, whose paths are the whole paste.
    pub fn files(files: impl Iterator<Item = (String, Vec<u8>)>) -> Self {
        Self {
            files: files.map(|(name, bytes)| (name, Arc::new(bytes))).collect(),
            render: Render::Paths,
        }
    }
}

impl Render {
    /// Whether the terminal in front is still the one of the paste. A sheet
    /// that opens starts a new input epoch, so that nothing typed before it
    /// arrives late. A message was sent on purpose and goes on.
    pub(super) fn takes(&self, now: &Destination, then: &Destination) -> bool {
        match self {
            Self::Paths => now == then,
            Self::Message(_) => {
                now.generation == then.generation
                    && now.boot == then.boot
                    && now.target == then.target
            }
        }
    }

    fn text(&self, paths: &[String]) -> Result<String, PasteError> {
        let unsafe_path = || {
            PasteError::new(
                SendFailure::BadAnswer,
                "Paste refused: unsafe path from host",
            )
        };
        match (self, paths) {
            (Self::Paths, []) => Err(unsafe_path()),
            (Self::Paths, paths) => paste_path::join(paths)
                .map_err(|text| PasteError::new(SendFailure::BadAnswer, text)),
            (Self::Message(template), paths) => template.render(paths).map_err(|_| unsafe_path()),
        }
    }
}

pub(super) struct Disconnect(pub CoreBackend);
impl Drop for Disconnect {
    fn drop(&mut self) {
        self.0.core().disconnect();
    }
}

struct Pending {
    destination: Destination,
    address: String,
    render: Render,
    ticket: PasteTicket,
    reply: SyncSender<PasteOutcome>,
}

pub(super) struct Uploads {
    pending: BTreeMap<u64, Pending>,
    send: Sender<(u64, Result<Vec<Put>, PasteError>)>,
    receive: Receiver<(u64, Result<Vec<Put>, PasteError>)>,
}
impl Default for Uploads {
    fn default() -> Self {
        let (send, receive) = mpsc::channel();
        Self {
            pending: BTreeMap::new(),
            send,
            receive,
        }
    }
}
impl Uploads {
    /// Whether a paste still waits for its files.
    pub fn waiting(&self) -> bool {
        !self.pending.is_empty()
    }

    pub fn start(
        &mut self,
        backend: &CoreBackend,
        destination: Destination,
        address: String,
        upload: Upload,
        ticket: PasteTicket,
        reply: SyncSender<PasteOutcome>,
    ) {
        if !ticket.pending() || backend.core().is_lost() {
            reject(ticket, reply, "Paste cancelled: target changed");
            return;
        }
        let Upload { files, render } = upload;
        // Text alone needs no file on the host.
        let puts = !files.is_empty();
        if puts
            && !backend
                .core()
                .hello()
                .methods
                .iter()
                .any(|method| method == "terminal.put")
        {
            let text = "Paste failed: this host takes no files";
            refuse(ticket, reply, PasteError::new(SendFailure::Upload, text));
            return;
        }
        let serial = ticket.serial;
        self.pending.insert(
            serial,
            Pending {
                destination,
                address: address.clone(),
                render,
                ticket: ticket.clone(),
                reply,
            },
        );
        if !puts {
            let _ = self.send.send((serial, Ok(Vec::new())));
            return;
        }
        let backend = backend.clone();
        let send = self.send.clone();
        let spawned = std::thread::Builder::new()
            .name("yebisu-put".into())
            .spawn(move || {
                let result = if ticket.pending() && !backend.core().is_lost() {
                    #[cfg(test)]
                    if ticket
                        .test
                        .put_busy
                        .load(std::sync::atomic::Ordering::Acquire)
                    {
                        return {
                            let _ = send.send((serial, Err(failed(Error::Busy))));
                        };
                    }
                    // One after another, each freed once it is there, and none
                    // after a cancelled paste or one that the host cut.
                    let count = files.len();
                    files
                        .into_iter()
                        .enumerate()
                        .map(|(sent, (name, bytes))| {
                            if !ticket.pending() {
                                return Err(failed(Error::Lost));
                            }
                            let put = backend.core().put(&address, &name, &bytes);
                            let whole = put.map_err(failed).and_then(|put| {
                                let whole = put.bytes == bytes.len();
                                whole.then_some(put).ok_or_else(|| {
                                    PasteError::new(SendFailure::BadAnswer, BAD_ANSWER)
                                })
                            });
                            whole.map_err(|mut error| {
                                error.text = part(error.text, &name, sent, count);
                                error
                            })
                        })
                        .collect()
                } else {
                    Err(failed(Error::Lost))
                };
                let _ = send.send((serial, result));
            });
        if let Err(error) = spawned
            && let Some(pending) = self.pending.remove(&serial)
        {
            let text = format!("Paste failed: {error}");
            refuse(
                pending.ticket,
                pending.reply,
                PasteError::new(SendFailure::Upload, text),
            );
        }
    }
    pub fn drain(
        &mut self,
        current: Option<&Destination>,
        address: &str,
        mut terminal: Option<&mut Attached>,
        stopped: bool,
    ) {
        for (serial, result) in self.receive.try_iter() {
            let Some(pending) = self.pending.remove(&serial) else {
                continue;
            };
            let result = (|| -> Result<Queued, PasteError> {
                let puts = result?;
                let paths: Vec<String> = puts.into_iter().map(|put| put.path).collect();
                let text = pending.render.text(&paths)?;
                let here =
                    current.is_some_and(|now| pending.render.takes(now, &pending.destination));
                if stopped || !here || address != pending.address {
                    return Err(PasteError::changed("Paste cancelled: target changed"));
                }
                // A tab that is only watched types nothing.
                let Some(terminal) = terminal.as_mut() else {
                    return Err(PasteError::changed("Paste cancelled: target changed"));
                };
                #[cfg(test)]
                pending.ticket.test.before_input.pass();
                pending.ticket.queue(|| {
                    #[cfg(test)]
                    if pending
                        .ticket
                        .test
                        .input_busy
                        .load(std::sync::atomic::Ordering::Acquire)
                    {
                        return Err(failed(Error::Busy));
                    }
                    terminal
                        .input_gated(&sheprd_backend::ClientPaneInputEvent::Paste(text))
                        .map_err(failed)
                })
            })();
            if result.is_err() {
                pending.ticket.fail();
            }
            #[cfg(test)]
            if pending
                .ticket
                .test
                .notification
                .armed
                .load(std::sync::atomic::Ordering::Acquire)
            {
                std::thread::spawn(move || {
                    pending.ticket.test.notification.pass();
                    let _ = pending.reply.try_send(PasteOutcome { serial, result });
                });
                continue;
            }
            let _ = pending.reply.try_send(PasteOutcome { serial, result });
        }
    }
}

/// Refuses a paste whose terminal is not the one in front any more.
pub(super) fn reject(ticket: PasteTicket, reply: SyncSender<PasteOutcome>, message: &str) {
    refuse(ticket, reply, PasteError::changed(message));
}

fn refuse(ticket: PasteTicket, reply: SyncSender<PasteOutcome>, error: PasteError) {
    ticket.fail();
    let _ = reply.try_send(PasteOutcome {
        serial: ticket.serial,
        result: Err(error),
    });
}

fn failed(error: Error) -> PasteError {
    let failure = match &error {
        Error::Busy => SendFailure::Refused,
        Error::Lost => SendFailure::Disconnected,
        Error::Timeout(_) => SendFailure::TimedOut,
        Error::Invalid(..) => SendFailure::BadAnswer,
        _ => SendFailure::Upload,
    };
    PasteError::new(failure, message(error))
}

pub(super) fn message(error: Error) -> String {
    match error {
        Error::Busy => "Paste failed: connection busy".into(),
        Error::Lost => "Paste failed: connection lost".into(),
        Error::Timeout(_) => "Paste failed: host did not answer".into(),
        Error::Invalid(_, _) => BAD_ANSWER.into(),
        Error::Refused { kind, message, .. } => {
            if kind
                .as_deref()
                .is_some_and(|k| matches!(k, "finished" | "not_found" | "machine_unknown"))
            {
                "Paste failed: terminal ended".into()
            } else {
                message
            }
        }
        error => format!("Paste failed: {error}"),
    }
}
