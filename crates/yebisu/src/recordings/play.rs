//! Playing one terminal's recording: a thread per open one, which takes the
//! newest wish and leaves the newest picture.
mod picture;
mod tape;
mod within;
mod worker;

use super::{Shared, shared::lock};
use sheprd_client::protocol::FrameData;
use std::{
    ops::Range,
    sync::{Arc, Condvar, Mutex},
    thread,
};
use yebisu_recall::{
    model::{Gap, Moment, Origin, Place, Status, TerminalUid},
    replay::{Activity, Ended, Stretch},
};

/// Parts of the time line.
pub(crate) const BUCKETS: usize = 720;

/// What the owner does with the player. Commands of the same kind replace each
/// other until the worker takes them, so a drag never queues.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Command {
    Seek(Moment),
    /// Right after one entry; `quote` is marked where it is on the screen.
    SeekPlace {
        place: Place,
        quote: Option<Arc<str>>,
    },
    /// Recorded time per real time; idle stretches are skipped.
    Play {
        speed: f32,
    },
    Pause,
    /// To the change of the screen before or after this one; pauses.
    Step(Direction),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Direction {
    Before,
    After,
}

/// The screen at one moment.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Picture {
    /// Of the last command it follows, as [`Player::send`] returned it; 0
    /// before the first.
    pub(crate) generation: u64,
    pub(crate) frame: Arc<FrameData>,
    pub(crate) at: Moment,
    /// What a quote or a link names; `None` before the first entry.
    pub(crate) place: Option<Place>,
    pub(crate) span: Stretch,
    /// The speed while it plays.
    pub(crate) playing: Option<f32>,
    /// Set when `frame` is not the screen of `at` but the last one known.
    pub(crate) hole: Option<Hole>,
    /// The recorder reported a possible loss around `at`.
    pub(crate) gap: Option<Gap>,
    pub(crate) title: Option<Arc<str>>,
    pub(crate) status: Option<Arc<Status>>,
    pub(crate) program: Option<String>,
    pub(crate) ended: Option<Arc<Ended>>,
    /// Where the quote of the last `SeekPlace` is on this frame.
    pub(crate) marks: Arc<[Mark]>,
    /// It is not on this frame, which is that of its place.
    pub(crate) missed: bool,
    /// The idle time that playing just jumped over.
    pub(crate) skipped: Option<Stretch>,
}

/// Cells to mark in one row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Mark {
    pub(crate) row: u16,
    pub(crate) columns: Range<u16>,
}

/// A stretch that cannot be shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Hole {
    pub(crate) why: HoleWhy,
    pub(crate) from: Moment,
    pub(crate) to: Moment,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HoleWhy {
    /// On the host, not on this iPad yet: asked for, and shown once it came.
    Fetching,
    /// No longer kept anywhere, or lost.
    Missing,
    /// It is damaged.
    Unreadable,
}

/// The whole recording at a glance. A new one replaces it while more of the
/// recording is read or fetched.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Timeline {
    pub(crate) revision: u64,
    pub(crate) name: String,
    pub(crate) address: String,
    pub(crate) span: Stretch,
    /// [`BUCKETS`] equal parts of `span`.
    pub(crate) buckets: Arc<[Activity]>,
    pub(crate) gaps: Arc<[Gap]>,
    pub(crate) holes: Arc<[Hole]>,
    /// Stretches that playing skips.
    pub(crate) idle: Arc<[Stretch]>,
    /// Every segment on this iPad was read.
    pub(crate) complete: bool,
}

/// Whether there is something to show.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Stage {
    #[default]
    Opening,
    /// Nothing of it is here yet. Bytes.
    Fetching {
        done: u64,
        total: u64,
    },
    Ready,
    /// On the host only, which cannot be reached now.
    Unreachable,
    /// An imported record: it opens with `Recordings::pages`.
    Text(Origin),
    /// Forgotten, or no longer kept.
    Gone,
    /// The iPad was locked before the key was read.
    Locked,
}

/// What the owner wants and the worker has not done yet.
#[derive(Debug, Default)]
struct Wishes {
    generation: u64,
    /// The last place asked for. It ends the steps before it.
    goal: Option<Goal>,
    /// Steps forwards, or backwards below 0, from there.
    steps: i32,
    /// Play at this speed, or `Some(None)`: stop.
    speed: Option<Option<f32>>,
    closed: bool,
}

#[derive(Clone, Debug, PartialEq)]
enum Goal {
    At(Moment),
    Place(Place, Option<Arc<str>>),
}

/// The mailboxes between the UI and one player's thread.
#[derive(Debug, Default)]
struct Desk {
    wishes: Mutex<Wishes>,
    turn: Condvar,
    stage: Mutex<Stage>,
    picture: Mutex<Option<Arc<Picture>>>,
    timeline: Mutex<Option<Arc<Timeline>>>,
}

/// Steps that can wait: holding a key down adds one 30 times a second.
const MAX_STEPS: i32 = 50;

/// One open recording. Dropping it closes it.
#[derive(Debug)]
pub(crate) struct Player {
    uid: TerminalUid,
    shared: Arc<Shared>,
    desk: Arc<Desk>,
    ticket: u64,
}

impl Drop for Player {
    fn drop(&mut self) {
        lock(&self.desk.wishes).closed = true;
        self.desk.turn.notify_all();
        self.shared.change(|plan| plan.close(self.ticket));
    }
}

impl Player {
    pub(super) fn open(shared: &Arc<Shared>, uid: TerminalUid) -> Self {
        let ticket = shared.change(|plan| plan.open(uid));
        let desk = Arc::new(Desk::default());
        let worker = worker::Worker::new(Arc::clone(shared), Arc::clone(&desk), uid, ticket);
        let started = thread::Builder::new()
            .name("yebisu-rec-play".into())
            .spawn(move || worker.run());
        if let Err(error) = started {
            tracing::warn!(kind = ?error.kind(), "a player did not start");
        }
        Self {
            uid,
            shared: Arc::clone(shared),
            desk,
            ticket,
        }
    }

    pub(crate) fn uid(&self) -> TerminalUid {
        self.uid
    }

    /// Never blocks. The number is in the pictures that follow the command.
    pub(crate) fn send(&self, command: Command) -> u64 {
        let mut wishes = lock(&self.desk.wishes);
        let goal = |goal, wishes: &mut Wishes| {
            wishes.goal = Some(goal);
            wishes.steps = 0;
        };
        match command {
            Command::Seek(at) => goal(Goal::At(at), &mut wishes),
            Command::SeekPlace { place, quote } => goal(Goal::Place(place, quote), &mut wishes),
            Command::Play { speed } if speed.is_finite() && speed > 0. => {
                wishes.speed = Some(Some(speed));
            }
            Command::Play { .. } | Command::Pause => wishes.speed = Some(None),
            Command::Step(direction) => {
                let step = match direction {
                    Direction::Before => -1,
                    Direction::After => 1,
                };
                wishes.steps = (wishes.steps + step).clamp(-MAX_STEPS, MAX_STEPS);
                wishes.speed = Some(None);
            }
        }
        wishes.generation += 1;
        let generation = wishes.generation;
        drop(wishes);
        self.desk.turn.notify_all();
        generation
    }

    pub(crate) fn stage(&self) -> Stage {
        *lock(&self.desk.stage)
    }

    /// The latest picture; it stays, so compare with `Arc::ptr_eq`.
    pub(crate) fn picture(&self) -> Option<Arc<Picture>> {
        lock(&self.desk.picture).clone()
    }

    pub(crate) fn timeline(&self) -> Option<Arc<Timeline>> {
        lock(&self.desk.timeline).clone()
    }
}

#[cfg(test)]
#[path = "play/play_tests.rs"]
mod tests;
