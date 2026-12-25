//! One message on its way to a pane.
//!
//! The app calls `step` often and does what it says, then tells the result
//! with `report`. Upload, Paste, Type, Right, Return and Cancel come at most
//! once each.
//! Without a report that the paste went out or failed, the message counts as
//! maybe sent, never as unsent.
use super::{Reader, Template};

/// How long a message waits for its terminal.
pub const TARGET_WAIT_MS: u64 = 5_000;
/// The time between the paste and Return, so a program sees two events.
pub const RETURN_DELAY_MS: u64 = 80;
/// How long a paste without an upload can take.
pub const PASTE_WAIT_MS: u64 = 20_000;
/// How long a cancelled step can take to say what happened.
pub const CANCEL_WAIT_MS: u64 = 8_000;

/// How long the upload of `photos` photos can take.
pub fn upload_limit_ms(photos: usize) -> u64 {
    let more = u64::try_from(photos.saturating_sub(1)).unwrap_or(u64::MAX);
    more.saturating_mul(15_000)
        .saturating_add(20_000)
        .min(120_000)
}

/// The terminal that a message is for, without the input epoch, which a sheet
/// changes when it opens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    /// The connection's number.
    pub generation: u64,
    /// The boot ID of the host's server.
    pub boot: String,
    /// The pane or popup.
    pub target: String,
}

impl Target {
    /// True for the same pane of the same boot, also after a new connection.
    pub fn same_pane(&self, other: &Self) -> bool {
        self.boot == other.boot && self.target == other.target
    }
}

/// Names one try to send, so a late answer cannot reach the next message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SendId(pub u64);

/// Why a message was not sent. The draft stays each time.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SendFailure {
    /// No terminal took input in time.
    #[error("Not sent: the terminal is not ready. Your draft is kept.")]
    NoTerminal,
    /// Another pane, boot or connection is in front.
    #[error("Not sent: another terminal is in front. Your draft is kept.")]
    TargetChanged,
    /// The host refused a photo.
    #[error("Not sent: the host did not take the photos. Your draft is kept.")]
    Upload,
    /// The host's answer was not safe to use.
    #[error("Not sent: the host gave a wrong answer. Your draft is kept.")]
    BadAnswer,
    /// The host did not answer in time.
    #[error("Not sent: the host did not answer. Your draft is kept.")]
    TimedOut,
    /// The terminal's input was full.
    #[error("Not sent: the terminal took no input. Your draft is kept.")]
    Refused,
    /// The connection ended before the paste.
    #[error("Not sent: the connection was lost. Your draft is kept.")]
    Disconnected,
    /// The person cancelled.
    #[error("Not sent: cancelled. Your draft is kept.")]
    Cancelled,
    /// The connection ended during the paste.
    #[error("This may already be sent. Look at the terminal before you send it again.")]
    MaybeSent,
}

/// What the app or the host says about a step.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Report {
    /// Every photo is on the host, at these paths, and nothing is pasted.
    Uploaded(Vec<String>),
    /// The paste went out. A worker that uploads and pastes says only this.
    Pasted,
    /// The paste did not go out, or for `MaybeSent`, nobody knows.
    Failed(SendFailure),
    /// The terminal did not take the Return.
    ReturnRefused,
}

/// How a message ended when it was sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sent {
    /// The text went out; Return was off.
    TextOnly,
    /// The text and Return went out.
    WithReturn,
    /// The text went out, but Return did not: the person presses it.
    ReturnSkipped,
}

/// What the app does now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// Nothing.
    Wait,
    /// Upload the photos, or upload and paste with the template in one job.
    Upload,
    /// Paste this text as one paste.
    Paste(String),
    /// Type this one key, not as a paste: it answers a question. Report it
    /// as a paste.
    Type(String),
    /// Press the Right arrow, so the program does not take the Return that
    /// follows as a part of the paste.
    Right,
    /// Press Return.
    Return,
    /// Stop the upload or the paste, then report what happened.
    Cancel,
    /// The message was sent.
    Finish(Sent),
    /// The message was not sent, and its draft is back.
    Restore(SendFailure),
}

/// How far a message is, for the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// It waits for its terminal.
    Waiting,
    /// Its photos go to the host.
    Uploading,
    /// Its text goes to the terminal.
    Pasting,
    /// A step is being stopped.
    Cancelling,
    /// It ended.
    Ended,
}

#[derive(Debug)]
enum State {
    /// With paths, the photos are on the host already.
    Waiting(Option<Vec<String>>),
    Uploading,
    Pasting,
    Cancelling {
        reason: SendFailure,
        /// True after `step` said Cancel.
        told: bool,
    },
    Pasted,
    Returned,
    Sent(Sent),
    Failed(SendFailure),
}

/// The state of one message on its way.
#[derive(Debug)]
pub struct Outbox {
    id: SendId,
    target: Target,
    template: Template,
    reader: Reader,
    press_return: bool,
    /// True after the person cancelled: Return is not pressed any more.
    cancelled: bool,
    state: State,
    /// When the state began.
    since_ms: u64,
}

impl Outbox {
    /// Starts one message for `target`.
    pub fn new(
        id: SendId,
        target: Target,
        template: Template,
        press_return: bool,
        now_ms: u64,
    ) -> Self {
        Self {
            id,
            target,
            template,
            reader: Reader::default(),
            press_return,
            cancelled: false,
            state: State::Waiting(None),
            since_ms: now_ms,
        }
    }

    /// The same message for a program that needs more than a paste.
    pub fn read_by(mut self, reader: Reader) -> Self {
        // The key alone is the answer; a Return would answer the next question.
        self.press_return &= reader.answer(&self.template).is_none();
        self.reader = reader;
        self
    }

    /// The number of this try.
    pub fn id(&self) -> SendId {
        self.id
    }

    /// How far the message is.
    pub fn phase(&self) -> Phase {
        match self.state {
            State::Waiting(_) => Phase::Waiting,
            State::Uploading => Phase::Uploading,
            State::Pasting | State::Pasted | State::Returned => Phase::Pasting,
            State::Cancelling { .. } => Phase::Cancelling,
            State::Sent(_) | State::Failed(_) => Phase::Ended,
        }
    }

    /// Goes on with the same pane after a new connection. Only a message that
    /// did not begin its paste follows: `front` is another terminal for the
    /// Return of a paste that went out through the old connection.
    pub fn follow(&mut self, front: &Target) {
        if matches!(self.state, State::Waiting(_) | State::Uploading)
            && front.same_pane(&self.target)
        {
            self.target = front.clone();
        }
    }

    /// Stops the message. When its text is out already, the draft does not
    /// come back, but Return is not pressed.
    pub fn cancel(&mut self) {
        self.cancelled = true;
        let reason = SendFailure::Cancelled;
        match self.state {
            State::Waiting(_) => self.state = State::Failed(reason),
            State::Uploading | State::Pasting => {
                self.state = State::Cancelling {
                    reason,
                    told: false,
                };
            }
            _ => {}
        }
    }

    /// Says what to do at `now_ms`. `front` is the terminal that takes input
    /// now, or `None` while there is none.
    pub fn step(&mut self, now_ms: u64, front: Option<&Target>) -> Step {
        // A clock that goes back starts the wait again, so each wait ends.
        self.since_ms = self.since_ms.min(now_ms);
        let waited = now_ms - self.since_ms;
        let elsewhere = front.is_some_and(|front| *front != self.target);
        match &mut self.state {
            State::Waiting(_) if elsewhere => self.fail(SendFailure::TargetChanged),
            State::Waiting(paths) if front.is_some() => {
                let paths = paths.take();
                self.begin(now_ms, paths)
            }
            State::Waiting(_) if waited >= TARGET_WAIT_MS => self.fail(SendFailure::NoTerminal),
            State::Uploading if elsewhere => self.stop(now_ms, SendFailure::TargetChanged),
            State::Uploading if waited >= upload_limit_ms(self.template.images()) => {
                self.stop(now_ms, SendFailure::TimedOut)
            }
            State::Pasting if waited >= PASTE_WAIT_MS => self.stop(now_ms, SendFailure::TimedOut),
            State::Cancelling {
                reason,
                told: false,
            } => {
                let reason = *reason;
                self.stop(now_ms, reason)
            }
            State::Cancelling { .. } if waited >= CANCEL_WAIT_MS => {
                self.fail(SendFailure::MaybeSent)
            }
            State::Pasted if !self.press_return => self.finish(Sent::TextOnly),
            // Return never goes to a pane that did not get the text, and never
            // runs a message that the person stopped.
            State::Pasted if elsewhere || self.cancelled => self.finish(Sent::ReturnSkipped),
            State::Pasted if front.is_some() && waited >= RETURN_DELAY_MS => {
                if std::mem::take(&mut self.reader.key_first) {
                    return Step::Right;
                }
                self.state = State::Returned;
                Step::Return
            }
            State::Pasted if waited >= RETURN_DELAY_MS + TARGET_WAIT_MS => {
                self.finish(Sent::ReturnSkipped)
            }
            State::Returned => self.finish(Sent::WithReturn),
            State::Sent(sent) => Step::Finish(*sent),
            State::Failed(failure) => Step::Restore(*failure),
            State::Waiting(_)
            | State::Uploading
            | State::Pasting
            | State::Pasted
            | State::Cancelling { .. } => Step::Wait,
        }
    }

    /// Takes the result of a step. False when it is late, comes twice or is
    /// for another message; then nothing changes.
    pub fn report(&mut self, id: SendId, now_ms: u64, report: Report) -> bool {
        if id != self.id {
            return false;
        }
        let state = match (&self.state, report) {
            (State::Uploading, Report::Uploaded(paths)) => State::Waiting(Some(paths)),
            // The paste won: the text is in the terminal.
            (State::Uploading | State::Pasting | State::Cancelling { .. }, Report::Pasted) => {
                State::Pasted
            }
            (State::Cancelling { reason, .. }, Report::Uploaded(_)) => State::Failed(*reason),
            (State::Cancelling { reason, .. }, Report::Failed(failure)) => {
                State::Failed(match failure {
                    SendFailure::MaybeSent => failure,
                    _ => *reason,
                })
            }
            (State::Uploading | State::Pasting, Report::Failed(failure)) => State::Failed(failure),
            (State::Returned, Report::ReturnRefused) => State::Sent(Sent::ReturnSkipped),
            _ => return false,
        };
        self.enter(state, now_ms);
        true
    }

    fn enter(&mut self, state: State, now_ms: u64) {
        self.state = state;
        self.since_ms = now_ms;
    }

    fn begin(&mut self, now_ms: u64, paths: Option<Vec<String>>) -> Step {
        if paths.is_none() && self.template.images() > 0 {
            self.enter(State::Uploading, now_ms);
            return Step::Upload;
        }
        if let Some(key) = self.reader.answer(&self.template) {
            let key = key.to_owned();
            self.enter(State::Pasting, now_ms);
            return Step::Type(key);
        }
        match self.template.render(&paths.unwrap_or_default()) {
            Ok(text) => {
                self.enter(State::Pasting, now_ms);
                Step::Paste(text)
            }
            Err(_) => self.fail(SendFailure::BadAnswer),
        }
    }

    fn stop(&mut self, now_ms: u64, reason: SendFailure) -> Step {
        self.enter(State::Cancelling { reason, told: true }, now_ms);
        Step::Cancel
    }

    fn finish(&mut self, sent: Sent) -> Step {
        self.state = State::Sent(sent);
        Step::Finish(sent)
    }

    fn fail(&mut self, failure: SendFailure) -> Step {
        self.state = State::Failed(failure);
        Step::Restore(failure)
    }
}
