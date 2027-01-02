//! One client of `bell.sock`, from its hello to the decision whether it waits.

use super::{
    Place, Question, Shared, Subagents,
    asker::Asker,
    book::Subject,
    keep::{self, Kept},
    presence::{Hidden, Terminal, ps},
    status,
    transcript::{Transcript, WRITTEN},
    turn_end,
    watch::Watch,
};
use crate::{
    hook::{
        process,
        wire::{self, Frames, Hello, MAX_FRAME, MAX_NOTE, Note, Order, PERMISSION_REQUEST, STOP},
    },
    source::AgentKey,
};
use serde::Deserialize;
use serde_json::{Value, value::RawValue};
use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncReadExt as _, AsyncWriteExt as _},
    net::UnixStream,
    sync::OwnedSemaphorePermit,
    time::{sleep, timeout},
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
        wire::parse(&frame)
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

/// The user at the other end and, where the system still knows it, the number
/// of that process. Most clients have left before anybody asks.
#[cfg(not(target_vendor = "apple"))]
fn peer(stream: &UnixStream) -> Option<(u32, Option<u32>)> {
    let peer = stream.peer_cred().ok()?;
    let pid = peer.pid().and_then(|pid| u32::try_from(pid).ok());
    Some((peer.uid(), pid))
}

/// tokio also asks for the number here, which fails once the client has left.
#[cfg(target_vendor = "apple")]
fn peer(stream: &UnixStream) -> Option<(u32, Option<u32>)> {
    crate::hook::link::peer(stream).map(|user| (user, None))
}

/// What a client had to say, and what follows from it alone.
pub(super) struct Heard {
    pub hello: Hello<Box<RawValue>>,
    pub subject: Subject,
    /// Only for a question about a call.
    transcript: Option<Transcript>,
    /// Only for what can be a question.
    pub folder: Option<PathBuf>,
}

impl Heard {
    /// The end of the session's own turn, not of a subagent's.
    fn ends_a_turn(&self) -> bool {
        self.hello.event == STOP && self.subject.agent.is_none()
    }
}

/// Reads a hello. It can be megabytes long, so this runs on a blocking thread.
fn hear(frame: &[u8]) -> Option<Heard> {
    #[derive(Deserialize)]
    struct Fields {
        #[serde(default)]
        cwd: PathBuf,
        #[serde(default)]
        transcript_path: PathBuf,
        #[serde(default)]
        tool_name: String,
        #[serde(default)]
        tool_input: Value,
    }
    let hello: Hello<Box<RawValue>> = wire::parse(frame)?;
    if hello.v != wire::VERSION {
        return None;
    }
    let payload = hello.payload.get().as_bytes();
    let subject = Subject::from_payload(payload)?;
    let mut heard = Heard {
        subject,
        transcript: None,
        folder: None,
        hello,
    };
    let asks = heard.hello.event == PERMISSION_REQUEST;
    if (asks || heard.ends_a_turn())
        && let Some(fields) = wire::parse::<Fields>(heard.hello.payload.get().as_bytes())
    {
        heard.folder = Some(fields.cwd).filter(|folder| folder.is_absolute());
        let known = asks && fields.transcript_path.is_absolute();
        heard.transcript = known.then(|| {
            Transcript::new(
                fields.transcript_path,
                heard.subject.agent.as_deref(),
                fields.tool_name,
                fields.tool_input,
                Instant::now(),
            )
        });
    }
    Some(heard)
}

pub(super) async fn serve(shared: Arc<Shared>, stream: UnixStream, place: OwnedSemaphorePermit) {
    let seen_mono_ms = shared.context.clock.mono_ms();
    let Some((_, pid)) =
        peer(&stream).filter(|(user, _)| *user == rustix::process::geteuid().as_raw())
    else {
        return;
    };
    let mut client = Client {
        stream,
        frames: Frames::default(),
        _place: place,
    };
    let Ok(Some(hello)) = timeout(HELLO, client.frame(MAX_FRAME)).await else {
        return;
    };
    let heard = tokio::task::spawn_blocking(move || hear(&hello)).await;
    let Ok(Some(heard)) = heard else {
        return;
    };
    // In a container of its own, a client counts processes differently.
    let same_numbers = pid.is_none_or(|pid| pid == heard.hello.pid);
    if heard.hello.event == PERMISSION_REQUEST {
        return ask(shared, client, heard, same_numbers, seen_mono_ms).await;
    }
    shared.book.report(&heard.hello.event, &heard.subject);
    if heard.ends_a_turn() {
        // It has said everything. Its place is for the next one.
        drop(client);
        turn_end::ended(shared, heard, same_numbers, seen_mono_ms).await;
    }
}

async fn ask(
    shared: Arc<Shared>,
    mut client: Client,
    heard: Heard,
    same_numbers: bool,
    seen_mono_ms: u64,
) {
    let Heard {
        hello,
        subject,
        transcript,
        folder,
    } = heard;
    // `claude -p` refuses the call by itself: nobody is being asked.
    let somebody = match hello.asks_somebody() {
        Some(somebody) => somebody,
        None => !prints(&hello).await,
    };
    if !somebody {
        return;
    }
    let session = subject.session.clone();
    // Entered before anything slow, so that no report is missed.
    let page = shared.book.open(shared.episode(), subject.clone());
    let hold = holding(&shared, &hello, &subject).await;
    let place = hold.and_then(|hidden| {
        let place = shared.held.clone().try_acquire_owned().ok()?;
        Some((place, hidden))
    });
    // Before the slower part: a client that hears nothing gives up, and one
    // that may not wait can be all that delays its dialog.
    let order = match place {
        Some(_) => Order::Hold,
        None => Order::Release,
    };
    let late = client.order(&order).await != Sent::Whole;
    if late && matches!(timeout(SEND, client.note()).await, Ok(Some(_))) {
        // It said why it left: the agent does not ask any more.
        return;
    }
    // One that left without a word has only lost its patience with a listener
    // that had no time. The agent still asks at its terminal.
    let held = place
        .filter(|_| !late)
        .map(|(place, hidden)| (client, place, hidden));
    let asker = hello.seen_agent().filter(|_| same_numbers).map(Asker::new);
    let status = status::file(&hello.env, hello.agent());
    let mut watch = Watch::new(status, session.clone(), transcript, asker);
    if late {
        // From now on the transcript can say that somebody has answered.
        sleep(WRITTEN).await;
    }
    // The first look tells this call from earlier ones like it.
    let first = watch.look(page.others()).await;
    page.can_be(&first.calls, first.sure);
    if late && (first.past || first.gone) {
        return;
    }
    let adapter = shared.context.adapter.clone();
    let payload = hello.payload.clone();
    let understood =
        tokio::task::spawn_blocking(move || adapter.understand(payload.get().as_bytes())).await;
    let Ok(Some(Question { ask, answer })) = understood else {
        return;
    };
    // A client that waits instead of a dialog waits because nobody is there.
    let hidden = matches!(&held, Some((_, _, Some(_))));
    let (place, attended) = tokio::join!(terminal(&shared, &hello, session), async {
        !hidden && attended(&hello).await
    });
    let kept = Kept {
        episode: page.episode(),
        place,
        attended,
        folder,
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
            Some(terminal.is_left().await.then_some(terminal)?)
        }
    };
    Some(Some(Hidden { until_back }))
}

/// Whether somebody has just used the terminal of the agent.
pub(super) async fn attended(hello: &Hello<Box<RawValue>>) -> bool {
    let Some(agent) = hello.agent() else {
        return false;
    };
    match Terminal::of(agent).await {
        Some(terminal) => terminal.is_attended().await,
        None => false,
    }
}

/// The terminal the agent runs in, as the other sources name it.
pub(super) async fn terminal(
    shared: &Shared,
    hello: &Hello<Box<RawValue>>,
    session: String,
) -> Option<Place> {
    let inside = ["HERDR_PANE_ID", "HC_TERMINAL_ID"]
        .iter()
        .any(|name| hello.env.contains_key(*name));
    if hello.is_detached() || !inside {
        return Some(Place {
            key: AgentKey::Session(session),
            claim: Box::new(()),
            moves: None,
        });
    }
    let located = (shared.context.locate)(hello.env.clone(), hello.agent());
    timeout(LOCATE, located).await.ok().flatten()
}

/// Whether the agent is a `claude -p`, where only `ps` can tell.
pub(super) async fn prints(hello: &Hello<Box<RawValue>>) -> bool {
    let Some(agent) = hello.parents.first() else {
        return false;
    };
    ps(&["args="], agent.pid)
        .await
        .is_some_and(|line| process::prints_joined(&line))
}
