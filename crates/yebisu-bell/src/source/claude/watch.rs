//! Everything that can be seen of one question from outside the hook: the
//! session's status file and its transcript.

use super::{
    status::{self, Status},
    transcript::{Seen, Transcript},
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
    pub seen: Seen,
    /// Calls of this question that a hook decided, when there are several
    /// equal ones and `seen` cannot tell which is which.
    pub hooked: Vec<String>,
}

struct Eyes {
    status: Option<PathBuf>,
    session: String,
    transcript: Option<Transcript>,
}

/// Looks on a blocking thread. The state is shared with that thread, so a look
/// whose result nobody waits for any more does not lose its place in the file.
#[derive(Clone)]
pub struct Watch {
    eyes: Arc<Mutex<Eyes>>,
    /// The session was seen waiting for a person.
    waited: bool,
    /// The question's dialog is not drawn, so the session's status is about
    /// other questions.
    hidden: bool,
    looks: u32,
}

impl Watch {
    pub fn new(status: Option<PathBuf>, session: String, transcript: Option<Transcript>) -> Self {
        Self {
            eyes: Arc::new(Mutex::new(Eyes {
                status,
                session,
                transcript,
            })),
            waited: false,
            hidden: false,
            looks: 0,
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

    pub async fn look(&mut self) -> View {
        self.looks = self.looks.saturating_add(1);
        let eyes = self.eyes.clone();
        let view = tokio::task::spawn_blocking(move || {
            let mut eyes = eyes.lock().unwrap_or_else(PoisonError::into_inner);
            let mut view = View {
                status: eyes
                    .status
                    .as_ref()
                    .and_then(|file| status::read(file, &eyes.session)),
                ..View::default()
            };
            if let Some(transcript) = &mut eyes.transcript {
                view.seen = transcript.look();
                if transcript.is_ambiguous() {
                    view.hooked = transcript.decided_by_hook().map(str::to_owned).collect();
                }
            }
            view
        })
        .await
        .unwrap_or_default();
        self.waited |= !self.hidden && view.status == Some(Status::Waiting);
        view
    }

    /// Whether `view` shows that nobody is being asked any more: this call was
    /// settled, or the session waited for a person before and no longer does,
    /// so every dialog it had is closed.
    pub fn closed(&self, view: &View) -> bool {
        view.seen.settled() || (self.waited && !matches!(view.status, None | Some(Status::Waiting)))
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
