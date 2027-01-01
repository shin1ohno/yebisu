//! Everything that can be seen of one question from outside the hook: the
//! session's status file, its transcript, and the process that asked.

use super::{
    asker::Asker,
    status::{self, Status},
    transcript::{By, Call, Transcript},
};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

/// How fast a question answered at the terminal disappears from the devices.
const FAST: Duration = Duration::from_millis(250);
const SLOW: Duration = Duration::from_secs(1);
/// A question older than this many looks is looked at less often.
const FAST_LOOKS: u32 = 480;

/// One look.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct View {
    /// `None` when the session does not say.
    pub status: Option<Status>,
    /// The calls that can be the question's.
    pub calls: Vec<Call>,
    /// One of them is. Before, the agent may not have written it down yet.
    pub sure: bool,
    /// Every call like it was settled before the first look.
    pub past: bool,
    /// The process that asked does not exist any more.
    pub gone: bool,
}

impl View {
    fn all(&self, is: impl Fn(&Call) -> bool) -> bool {
        self.sure && !self.calls.is_empty() && self.calls.iter().all(is)
    }

    /// Whether nobody is being asked about this call any more, whichever of
    /// them it is.
    pub fn settled(&self) -> bool {
        self.all(|call| call.seen.settled())
    }

    /// Those of several that nobody is being asked about any more, once the
    /// question's own is certainly among them.
    pub fn settled_ones(&self) -> impl Iterator<Item = &Call> {
        let calls = if self.sure {
            self.calls.as_slice()
        } else {
            &[]
        };
        calls.iter().filter(|call| call.seen.settled())
    }

    /// Whether the call was let run, whoever did it.
    pub fn started(&self) -> bool {
        self.all(|call| call.seen.started)
    }

    /// The same, and whether that was after `before`. `None` when the call has
    /// not started, or when it can be one that had and one that had not.
    pub fn started_since(&self, before: &Self) -> Option<bool> {
        if !self.started() {
            return None;
        }
        let had = |call: &Call| {
            let earlier = before.calls.iter().find(|old| old.id == call.id);
            earlier.is_some_and(|old| old.seen.settled())
        };
        let earlier = self.calls.iter().filter(|call| had(call)).count();
        match earlier {
            0 => Some(true),
            all if all == self.calls.len() => Some(false),
            _ => None,
        }
    }

    /// Whether the transcript says who decided it.
    pub fn named(&self) -> bool {
        self.all(|call| call.seen.by.is_some())
    }

    /// The calls about which a hook has decided what `wanted` says.
    pub fn taken(&self, wanted: Wanted) -> impl Iterator<Item = &Call> {
        let ours = Some(By::Hook {
            allowed: wanted.allows(),
        });
        self.calls.iter().filter(move |call| call.seen.by == ours)
    }
}

struct Eyes {
    status: Option<PathBuf>,
    session: String,
    transcript: Option<Transcript>,
}

/// Looks on a blocking thread. The state is shared with that thread, so a look
/// whose result nobody waits for any more does not lose its place in the file.
pub struct Watch {
    eyes: Arc<Mutex<Eyes>>,
    asker: Option<Asker>,
    /// The session was seen waiting for a person.
    waited: bool,
    /// The question's dialog is not drawn, so the session's status is about
    /// other questions.
    hidden: bool,
    /// The question is the last message of a turn, not a dialog.
    turn_end: bool,
    looks: u32,
}

impl Watch {
    pub(super) fn new(
        status: Option<PathBuf>,
        session: String,
        transcript: Option<Transcript>,
        asker: Option<Asker>,
    ) -> Self {
        Self {
            eyes: Arc::new(Mutex::new(Eyes {
                status,
                session,
                transcript,
            })),
            asker,
            waited: false,
            hidden: false,
            turn_end: false,
            looks: 0,
        }
    }

    /// For a question that is the last message of a turn: it is open for as long
    /// as the session does nothing.
    pub(super) fn of_turn_end(
        status: Option<PathBuf>,
        session: String,
        asker: Option<Asker>,
    ) -> Self {
        Self {
            turn_end: true,
            ..Self::new(status, session, None, asker)
        }
    }

    /// Says whether the question's dialog is drawn from now on.
    pub fn hide(&mut self, hidden: bool) {
        self.hidden = hidden;
        self.waited = false;
    }

    pub fn is_hidden(&self) -> bool {
        self.hidden
    }

    /// The time until the next look is due.
    pub fn pause(&self) -> Duration {
        if self.looks < FAST_LOOKS { FAST } else { SLOW }
    }

    /// `others` are calls that belong to other questions.
    pub async fn look(&mut self, others: Vec<String>) -> View {
        self.looks = self.looks.saturating_add(1);
        let eyes = self.eyes.clone();
        let asker = self.asker.as_ref().map(Asker::number);
        let mut view = tokio::task::spawn_blocking(move || {
            let mut eyes = eyes.lock().unwrap_or_else(PoisonError::into_inner);
            let mut view = View {
                // Before the files: what a dying agent still wrote counts.
                gone: asker.is_some_and(|number| number.is_gone()),
                status: eyes
                    .status
                    .as_ref()
                    .and_then(|file| status::read(file, &eyes.session)),
                ..View::default()
            };
            if let Some(transcript) = &mut eyes.transcript {
                view.sure = transcript.is_written();
                view.calls = transcript.look(&others);
                view.past = transcript.is_past();
            }
            view
        })
        .await
        .unwrap_or_default();
        if let Some(asker) = &mut self.asker
            && !view.gone
        {
            view.gone = asker.is_replaced().await;
        }
        self.waited |= !self.hidden && view.status == Some(Status::Waiting);
        view
    }

    /// Whether `view` shows that nobody is being asked any more: this call was
    /// settled, or the session waited for a person before and no longer does,
    /// so every dialog it had is closed.
    pub fn closed(&self, view: &View) -> bool {
        if self.turn_end {
            return view.status == Some(Status::Busy);
        }
        view.settled() || (self.waited && !matches!(view.status, None | Some(Status::Waiting)))
    }
}

/// What the hook's line asked the agent to do, as far as it matters for
/// recognising that the agent did it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wanted {
    /// To run the call as it stands.
    Run,
    Refuse,
    /// Allowed with an answer inside, so that it ran does not show which.
    RunWith,
}

impl Wanted {
    pub fn of(line: &str) -> Option<Self> {
        let line: serde_json::Value = serde_json::from_str(line).ok()?;
        let decision = &line["hookSpecificOutput"]["decision"];
        match decision["behavior"].as_str()? {
            "allow" if decision.get("updatedInput").is_some() => Some(Self::RunWith),
            "allow" => Some(Self::Run),
            "deny" => Some(Self::Refuse),
            _ => None,
        }
    }

    /// Whether the call may run at all.
    pub fn allows(self) -> bool {
        self != Self::Refuse
    }

    /// What it shows that the call runs. `Some(true)`: the agent does what the
    /// answer said. `Some(false)`: it does something else.
    pub fn ran(self) -> Option<bool> {
        match self {
            Self::Run => Some(true),
            Self::Refuse => Some(false),
            Self::RunWith => None,
        }
    }
}
