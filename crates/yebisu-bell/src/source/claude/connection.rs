//! One client of `bell.sock`, from its hello to the decision whether it waits.

use super::{
    Place, Question, Shared, Subagents,
    book::Subject,
    keep::{self, Kept},
    presence::{Hidden, Terminal, ps},
    status,
    transcript::Transcript,
    watch::Watch,
};
use crate::{
    hook::{
        process,
        wire::{self, Frames, Hello, MAX_FRAME, MAX_NOTE, Note, Order, PERMISSION_REQUEST, Parent},
    },
    source::AgentKey,
};
use serde::Deserialize;
use serde_json::{Value, value::RawValue};
use std::{path::PathBuf, sync::Arc, time::Duration};
use tokio::{
    io::{AsyncReadExt as _, AsyncWriteExt as _},
    net::UnixStream,
    sync::OwnedSemaphorePermit,
    time::timeout,
};

/// A client writes its hello at once; anything slower is not one.
const HELLO: Duration = Duration::from_secs(3);
const SEND: Duration = Duration::from_secs(2);
/// Asking a terminal server must not keep a question from the devices.
const LOCATE: Duration = Duration::from_secs(1);

/// The listener's end of a connection to a waiting client.
#[derive(Debug)]
pub(super) struct Client {
    stream: UnixStream,
    frames: Frames,
    /// Its place among the connected clients.
    _place: OwnedSemaphorePermit,
}

impl Client {
    async fn frame(&mut self, limit: usize) -> Option<Vec<u8>> {
        loop {
            if let Some(frame) = self.frames.next(limit).ok()? {
                return Some(frame);
            }
            // Cancelling this read loses nothing, so it may stand in a select.
            if self.stream.read_buf(self.frames.buffer()).await.ok()? == 0 {
                return None;
            }
        }
    }

    /// The next note; `None` once the client is gone or talks nonsense.
    pub(super) async fn note(&mut self) -> Option<Note> {
        let frame = self.frame(MAX_NOTE).await?;
        serde_json::from_slice(&frame).ok()
    }

    /// Hands one order to the system. A client never acts on a part of one.
    pub(super) async fn order(&mut self, order: &Order) -> Sent {
        let Some(bytes) = wire::frame(order, MAX_FRAME) else {
            return Sent::Stuck;
        };
        match timeout(SEND, self.stream.write_all(&bytes)).await {
            Ok(Ok(())) => Sent::Whole,
            Ok(Err(_)) => Sent::Gone,
            Err(_) => Sent::Stuck,
        }
    }
}

/// What became of an order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Sent {
    Whole,
    /// The client had already left.
    Gone,
    /// It does not read.
    Stuck,
}

fn same_user(stream: &UnixStream) -> bool {
    stream
        .peer_cred()
        .is_ok_and(|peer| peer.uid() == rustix::process::geteuid().as_raw())
}

pub(super) async fn serve(shared: Arc<Shared>, stream: UnixStream, place: OwnedSemaphorePermit) {
    let seen_mono_ms = shared.context.clock.mono_ms();
    if !same_user(&stream) {
        return;
    }
    let mut client = Client {
        stream,
        frames: Frames::default(),
        _place: place,
    };
    let Ok(Some(hello)) = timeout(HELLO, client.frame(MAX_FRAME)).await else {
        return;
    };
    let Ok(hello) = serde_json::from_slice::<Hello<Box<RawValue>>>(&hello) else {
        return;
    };
    let Some(subject) = Subject::from_payload(hello.payload.get().as_bytes()) else {
        return;
    };
    if hello.v != wire::VERSION {
        return;
    }
    if hello.event == PERMISSION_REQUEST {
        ask(shared, client, hello, subject, seen_mono_ms).await;
    } else {
        shared.book.report(&hello.event, &subject);
    }
}

async fn ask(
    shared: Arc<Shared>,
    mut client: Client,
    hello: Hello<Box<RawValue>>,
    subject: Subject,
    seen_mono_ms: u64,
) {
    // `claude -p` refuses the call by itself: nobody is being asked.
    if !hello.asks_somebody() || prints(&hello).await {
        return;
    }
    let hold = holding(&shared, &hello, &subject).await;
    let place = hold.and_then(|hidden| {
        let place = shared.held.clone().try_acquire_owned().ok()?;
        Some((place, hidden))
    });
    // Before the slower part: a client that hears nothing gives up, and one
    // that may not wait can be all that delays its dialog.
    let held = match place {
        Some((place, hidden)) => {
            if client.order(&Order::Hold).await != Sent::Whole {
                return;
            }
            Some((client, place, hidden))
        }
        None => {
            client.order(&Order::Release).await;
            drop(client);
            None
        }
    };
    let payload = hello.payload.clone();
    let mut watch = watch(&hello, &subject);
    // The first look tells this call from earlier ones like it.
    watch.look().await;
    let session = subject.session.clone();
    // Entered before the question is shown, so that no report is missed.
    let page = shared.book.open(shared.episode(), subject);
    let adapter = shared.context.adapter.clone();
    let understood =
        tokio::task::spawn_blocking(move || adapter.understand(payload.get().as_bytes())).await;
    let Ok(Some(Question { ask, answer })) = understood else {
        return;
    };
    let kept = Kept {
        episode: page.episode(),
        place: terminal(&shared, &hello, session).await,
        folder: folder(&hello.payload),
        ask,
        page,
        watch,
        seen_mono_ms,
    };
    match (answer, held) {
        (Some(answer), Some((client, place, hidden))) => {
            keep::held(shared, kept, client, place, answer, hidden).await;
        }
        (_, held) => {
            if let Some((mut client, ..)) = held {
                client.order(&Order::Release).await;
            }
            keep::terminal_only(shared, kept).await;
        }
    }
}

/// Whether the client may wait; `Some(Some(_))` when that hides the dialog.
async fn holding(
    shared: &Shared,
    hello: &Hello<Box<RawValue>>,
    subject: &Subject,
) -> Option<Option<Hidden>> {
    if subject.agent.is_none() {
        return Some(None);
    }
    let until_back = match shared.context.subagents {
        Subagents::Never => return None,
        Subagents::Always => None,
        Subagents::Away => {
            let terminal = Terminal::of(hello.agent()?).await?;
            Some(terminal.is_left().then_some(terminal)?)
        }
    };
    Some(Some(Hidden { until_back }))
}

/// The terminal the agent runs in, as the other sources name it.
async fn terminal(shared: &Shared, hello: &Hello<Box<RawValue>>, session: String) -> Option<Place> {
    let inside = ["HERDR_PANE_ID", "HC_TERMINAL_ID"]
        .iter()
        .any(|name| hello.env.contains_key(*name));
    if hello.is_detached() || !inside {
        return Some(Place {
            key: AgentKey::Session(session),
            claim: Box::new(()),
        });
    }
    let located = (shared.context.locate)(hello.env.clone());
    timeout(LOCATE, located).await.ok().flatten()
}

/// The folder the agent works in.
fn folder(payload: &RawValue) -> Option<PathBuf> {
    #[derive(Deserialize)]
    struct Fields {
        cwd: PathBuf,
    }
    let fields: Fields = serde_json::from_str(payload.get()).ok()?;
    fields.cwd.is_absolute().then_some(fields.cwd)
}

fn watch(hello: &Hello<Box<RawValue>>, subject: &Subject) -> Watch {
    #[derive(Deserialize)]
    struct Fields {
        transcript_path: PathBuf,
        tool_name: String,
        #[serde(default)]
        tool_input: Value,
    }
    let transcript = serde_json::from_str::<Fields>(hello.payload.get())
        .ok()
        .filter(|fields| fields.transcript_path.is_absolute())
        .map(|fields| {
            Transcript::new(
                fields.transcript_path,
                subject.agent.as_deref(),
                fields.tool_name,
                fields.tool_input,
            )
        });
    let status = status::file(&hello.env, hello.agent());
    Watch::new(status, subject.session.clone(), transcript)
}

/// Whether the agent is a `claude -p`, where only `ps` can tell.
async fn prints(hello: &Hello<Box<RawValue>>) -> bool {
    let unknown = |agent: &&Parent| agent.print.is_none();
    let Some(agent) = hello.parents.first().filter(unknown) else {
        return false;
    };
    ps("args=", agent.pid)
        .await
        .is_some_and(|line| process::prints(line.split_whitespace().skip(1)))
}
