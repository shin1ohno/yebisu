//! One request of the app server on its way to the devices and back.

use super::{
    Context,
    outcome::{Call, Wanted},
    seats::{self, Seat},
    session_file::Mark,
    shown::{Before, Shown},
    turns::Began,
    wire::Id,
};
use crate::{
    herdr::directory::Seen,
    source::{
        AgentKey, Channel, Episode, HandOff, Right, SourceEvent, SourceName,
        claude::presence::Terminal, herdr::Claim,
    },
};
use serde_json::Value;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};
use tokio::{
    sync::oneshot,
    task::spawn_blocking,
    time::{Duration, Instant},
};
use yebisu_bell_core::{
    agent::codex::{self, Prepared, Request, Responder},
    desk::{Closed, HandOver},
};

pub(super) const SOURCE: SourceName = SourceName::Codex;
/// The result must be there before the origin gives up, which is after five
/// seconds.
pub(super) const RESULT: Duration = Duration::from_millis(4_500);

/// What is known of a thread when it asks.
#[derive(Clone, Debug, Default)]
pub(super) struct Home {
    pub folder: PathBuf,
    /// The thread's file.
    pub file: Option<PathBuf>,
}

pub(super) struct Question {
    pub id: Id,
    pub request: Arc<Request>,
    pub call: Call,
    pub episode: Episode,
    pub seen_mono_ms: u64,
    pub stage: Stage,
    /// When the server said that it was answered, by whomever.
    pub resolved: Option<Instant>,
    /// The programs that were there when Herdr named one of its terminals for
    /// it, and since when both are so.
    pub named: Option<(Vec<Seat>, Instant)>,
}

pub(super) enum Stage {
    /// Being understood; nobody has heard of it.
    Studied,
    /// Understood, behind an earlier one that is not. Questions are told in the
    /// order in which they were asked.
    Ready(Box<Study>),
    Open(Box<Open>),
    /// An answer was taken. Whether a terminal still shows the question is
    /// looked up once more; nothing has been sent.
    Checked(Taken),
    Sent(Taken),
    /// Nobody is known to show it any more, and it is over for the devices. It
    /// is told again when somebody does.
    Unseen {
        /// The programs that were there when one of them showed it.
        before: Before,
        since: Instant,
    },
    /// Over for the devices. The request itself may still wait, and must not
    /// be taken for a new one when it is sent again.
    Over,
}

pub(super) struct Open {
    /// `None` once the origin has given the question up.
    pub answer: Option<oneshot::Receiver<HandOff>>,
    pub responder: Responder,
    /// The programs of which one shows it. Empty when that is not sure, and
    /// then only the terminal can answer.
    pub seats: Vec<Seat>,
    /// Those that were there when it was not sure.
    pub doubt: Option<Before>,
    pub since: Instant,
    /// The thread's folder, as the system names it.
    pub folder: PathBuf,
    /// The terminal that was named for it.
    pub agent: Option<AgentKey>,
    /// Kept until the question is over.
    pub claims: Vec<Claim>,
}

pub(super) struct Taken {
    pub right: Right,
    pub done: oneshot::Sender<HandOver>,
    pub result: Value,
    pub wanted: Wanted,
    pub until: Instant,
    /// The prompt is still drawn until the agent has taken the answer.
    pub _claims: Vec<Claim>,
}

/// A request that was understood, with everything that is asked only once.
pub(super) struct Study {
    pub prepared: Prepared,
    pub seats: Vec<Seat>,
    pub shown: Shown,
    pub folder: PathBuf,
    pub agent: Option<AgentKey>,
    pub claims: Vec<Claim>,
    pub attended: bool,
    pub lifetime_ms: u64,
}

/// What a question is judged by, as far as the thread knows it.
pub(super) struct About {
    pub home: Home,
    /// What a change of files would do.
    pub changes: Option<Value>,
    pub began: Began,
    /// What is known when it is told again.
    pub again: Option<Before>,
}

pub(super) async fn study(context: Context, request: Arc<Request>, about: About) -> Option<Study> {
    let lifetime_ms = request
        .resolves_itself_after_ms()
        .map_or(context.lifetime_ms, |ms| ms.min(context.lifetime_ms));
    let policy = context.policy.clone();
    let About { home, changes, .. } = about;
    let folder = home.folder.to_string_lossy().into_owned();
    // It can carry a patch of megabytes.
    let prepared = spawn_blocking({
        let request = Arc::clone(&request);
        move || {
            let context = codex::Context {
                folder: &folder,
                changes: changes.as_ref(),
            };
            codex::prepare(&request, &policy, context)
        }
    });
    // The server passes on what a client said; the system resolves links.
    let folder = tokio::fs::canonicalize(&home.folder).await;
    let folder = folder.unwrap_or(home.folder);
    let thread = request.thread.as_str();
    let seats = (context.seats)().await.unwrap_or_default();
    let panes = panes(&context, thread, &folder);
    let mut before: Vec<Before> = match about.again {
        Some(before) => vec![before],
        None => vec![about.began.get().await],
    };
    let kept = context.kept.seats(thread, &request.turn);
    before.extend(kept.map(Before::asking));
    let shown = before
        .iter()
        .map(|before| before.shown(thread, &folder, &seats))
        .min()
        .unwrap_or(Shown::Perhaps);
    if shown == Shown::Surely {
        context.kept.keep(thread, &request.turn, &seats).await;
    }
    let likely = seats::likely(&seats, thread, &folder);
    // Two programs in one folder cannot be told apart from here.
    let agent = match panes.as_slice() {
        [pane] if pane.session.as_deref() == Some(thread) || likely.len() == 1 => {
            Some(pane.key.clone())
        }
        _ => None,
    };
    // A person at a terminal that may show something else has to be called.
    let names_it = |seat: &Seat| seat.thread.as_deref() == Some(thread);
    let attended = match likely.as_slice() {
        [seat] if shown == Shown::Surely || names_it(seat) => match Terminal::of(seat.pid).await {
            Some(terminal) => terminal.is_attended().await,
            None => false,
        },
        _ => false,
    };
    // Before the question is told: the Herdr source sees the same agents wait
    // and could only say that they do.
    let claims = panes.into_iter().map(|pane| context.claims.claim(pane.key));
    Some(Study {
        claims: claims.collect(),
        prepared: prepared.await.ok()?,
        seats,
        shown,
        folder,
        agent,
        attended,
        lifetime_ms,
    })
}

/// Whether Herdr names one of its terminals for the thread.
pub(super) fn is_named(context: &Context, thread: &str) -> bool {
    let panes = panes(context, thread, Path::new(""));
    panes
        .iter()
        .any(|pane| pane.session.as_deref() == Some(thread))
}

/// The terminals of Herdr's servers that may show the thread.
fn panes(context: &Context, thread: &str, folder: &Path) -> Vec<Seen> {
    let servers = context.directory.subscribe();
    let servers = servers.borrow();
    let codex = servers
        .values()
        .flat_map(|server| &server.agents)
        .filter(|seen| seen.name == "codex");
    // Herdr's integration for Codex, where it is installed, names the thread.
    let named = codex
        .clone()
        .find(|seen| seen.session.as_deref() == Some(thread));
    match named {
        Some(seen) => vec![seen.clone()],
        None => codex
            .filter(|seen| seen.folder.as_deref() == Some(folder))
            .cloned()
            .collect(),
    }
}

impl Open {
    /// Follows the terminals of this question when their names have changed: a
    /// pane was moved, or its server was replaced. Returns the new name of the
    /// one that was named for it.
    pub(super) fn follow(&mut self, context: &Context, thread: &str) -> Option<AgentKey> {
        let panes = panes(context, thread, &self.folder);
        if panes.is_empty() {
            // Its server may be back in a moment.
            return None;
        }
        self.claims
            .retain(|claim| panes.iter().any(|pane| pane.key == *claim.key()));
        for pane in &panes {
            if self.claims.iter().all(|claim| *claim.key() != pane.key) {
                self.claims.push(context.claims.claim(pane.key.clone()));
            }
        }
        let agent = self.agent.as_ref()?;
        match panes.as_slice() {
            [only] if only.key != *agent => {
                self.agent = Some(only.key.clone());
                self.agent.clone()
            }
            _ => None,
        }
    }
}

impl Study {
    /// The events that make the question known, and what is kept of it.
    /// Without a terminal that surely shows it, or without words that fit, it
    /// can only be looked at.
    pub(super) fn open(
        self,
        episode: Episode,
        seen_mono_ms: u64,
        folder: PathBuf,
        repeats: Option<Episode>,
    ) -> ([SourceEvent; 2], Open) {
        let sure = self.shown == Shown::Surely;
        let answerable = self.prepared.responder.is_answerable() && sure;
        let (channel, answer) = if answerable {
            let (channel, answer) = oneshot::channel();
            (Channel::Once(channel), Some(answer))
        } else {
            (Channel::TerminalOnly, None)
        };
        let asked = SourceEvent::Asked {
            source: SOURCE,
            episode,
            agent: self.agent.clone(),
            ask: Box::new(self.prepared.ask),
            channel,
            seen_mono_ms,
            lifetime_ms: self.lifetime_ms,
            attended: self.attended,
            repeats,
        };
        let folder = SourceEvent::Folder {
            source: SOURCE,
            episode,
            folder,
        };
        let (seats, doubt) = if sure {
            (self.seats, None)
        } else {
            (Vec::new(), Some(Before::unproven(self.seats)))
        };
        let open = Open {
            answer,
            responder: self.prepared.responder,
            seats,
            doubt,
            since: Instant::now(),
            folder: self.folder,
            agent: self.agent,
            claims: self.claims,
        };
        ([asked, folder], open)
    }
}

/// The last look before an answer leaves.
pub(super) struct Check {
    /// Whether the same programs can still show the question.
    pub shown: bool,
    /// The programs that were looked for.
    pub seats: Vec<Seat>,
    /// Where the thread's file will tell what was answered.
    pub mark: Option<Mark>,
}

pub(super) async fn check(
    look: seats::Look,
    seats: Vec<Seat>,
    file: Option<PathBuf>,
    home: PathBuf,
) -> Check {
    let mark = async { Mark::of(file?, home).await };
    let (now, mark) = tokio::join!(look(), mark);
    Check {
        // A system that does not tell is no reason to run a command unseen.
        shown: now.is_some_and(|now| seats::all_there(&seats, &now)),
        seats,
        mark,
    }
}

impl Question {
    pub(super) fn ended(&self, how: Closed) -> SourceEvent {
        SourceEvent::Ended {
            source: SOURCE,
            episode: self.episode,
            how,
        }
    }

    pub(super) fn went_on(&self, seen_mono_ms: u64) -> SourceEvent {
        SourceEvent::Resumed {
            source: SOURCE,
            episode: self.episode,
            seen_mono_ms,
        }
    }

    /// Ends whatever stage it is in, with the word for the origin if it still
    /// needs one. `how` is why no device can answer it any more.
    pub(super) fn give_up(&mut self, how: Closed) -> Option<SourceEvent> {
        match std::mem::replace(&mut self.stage, Stage::Over) {
            Stage::Open(open) => {
                let ended = self.ended(how);
                let late = open.answer.and_then(|mut answer| {
                    answer.close();
                    answer.try_recv().ok()
                });
                match late {
                    // It came at the same moment, and nothing was sent.
                    Some(HandOff { done, .. }) => {
                        let _ = done.send(unsent(how));
                        None
                    }
                    None => Some(ended),
                }
            }
            Stage::Checked(taken) => {
                let _ = taken.done.send(unsent(how));
                None
            }
            Stage::Sent(taken) => {
                let _ = taken.done.send(HandOver::Unknown);
                None
            }
            Stage::Studied | Stage::Ready(_) | Stage::Unseen { .. } | Stage::Over => None,
        }
    }
}

/// The end of an answer that never left. When nobody was faster, there is no
/// outcome of its own for that, and unknown makes a person look.
fn unsent(how: Closed) -> HandOver {
    match how {
        Closed::AnsweredAtTerminal => HandOver::Lost,
        _ => HandOver::Unknown,
    }
}
