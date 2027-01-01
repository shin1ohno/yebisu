//! What a line of the file may say. Every word is one of this program's own
//! (`&'static str`, and most of them an enum's), everything else is a number,
//! so no text of a terminal, a host or a person can get into a line.
use serde_json::{Map, Value};

/// The most keys a run of keys tells: more would tell how long a text was.
pub(crate) const KEYS: u32 = 4;

/// A moment, milliseconds since 1970: threads with clocks of their own, and a
/// device that slept in between, agree on no other.
pub(crate) type Ms = i64;

/// What an agent's question wants.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// To let it do something, or not.
    Allow,
    /// A way out of several.
    Choose,
    /// Words.
    Write,
    /// Its terminal was read and shows no question this app knows whole.
    Unknown,
}

impl Kind {
    const fn word(self) -> &'static str {
        match self {
            Self::Allow => "allow",
            Self::Choose => "choose",
            Self::Write => "write",
            Self::Unknown => "unknown",
        }
    }
}

/// When something happened: at `at`, or, when nobody told of it at once, some
/// time after `after`, when it had not happened yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum When {
    At,
    After(Ms),
    /// It was so when it was first looked at.
    Before,
    /// It was so when its host was back, and nobody could answer it before.
    Back,
}

impl When {
    /// The same of something that cannot have been before `since`.
    pub(super) fn not_before(self, since: Ms) -> Self {
        match self {
            Self::At => Self::At,
            Self::After(after) => Self::After(after.max(since)),
            Self::Before | Self::Back => Self::After(since),
        }
    }
}

/// How an agent ended to wait.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum End {
    /// It goes on.
    On,
    /// Its terminal is gone.
    Gone,
    /// The connection to its host ended, and what it does is not known.
    Away,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Keyboard {
    Hardware,
    Hidden,
    Software,
}

impl Keyboard {
    const fn word(self) -> &'static str {
        match self {
            Self::Hardware => "hardware",
            Self::Hidden => "hidden",
            Self::Software => "software",
        }
    }
}

/// What the app is shown on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Device {
    /// Of the window, points.
    pub(crate) width: i32,
    pub(crate) height: i32,
    pub(crate) keyboard: Keyboard,
}

/// What a finger did, or a pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Touch {
    Tap,
    Scroll,
}

/// One line. An agent is a number that means nothing in another file.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Line {
    /// An agent began to wait.
    Asks {
        agent: u32,
        when: When,
    },
    /// An agent waits no more.
    Stops {
        agent: u32,
        when: When,
        end: End,
    },
    /// What an agent that waits asks, and how many others ask the same.
    Question {
        agent: u32,
        kind: Kind,
        same: u32,
    },
    Touch {
        touch: Touch,
        /// Points from the upper left corner of the window.
        x: i32,
        y: i32,
        on: &'static str,
        agent: Option<u32>,
    },
    /// Keys, one after the other: how many, up to `KEYS` of all that is typed
    /// in one go (`hand.rs`).
    Keys {
        count: u32,
        /// The agent that waited and got them, and when it got the last.
        to: Option<(u32, Ms)>,
    },
    /// What the hand did at this moment answered an agent that waited: a
    /// touch, or keys of which no more is told.
    Sent {
        agent: u32,
    },
    /// The terminal on the screen is that of an agent, or of none.
    Shows {
        agent: Option<u32>,
    },
    /// The new screen, or the one as before.
    Screen {
        new: bool,
    },
    Device(Device),
    /// The app is in front of its owner.
    Front {
        front: bool,
    },
    /// So many lines before this one were lost: the queue was full.
    Lost {
        lines: u64,
    },
    /// Measuring ended here.
    End,
    /// The file has the size it may have: nothing follows.
    Full,
}

fn object(at: Ms, word: &'static str) -> Map<String, Value> {
    let mut map = Map::new();
    map.insert("t".into(), at.into());
    map.insert("e".into(), word.into());
    map
}

fn told(map: &mut Map<String, Value>, begin: Ms, when: When) {
    match when {
        When::At => {}
        When::After(after) => {
            map.insert("after".into(), (after - begin).into());
        }
        When::Before => {
            map.insert("after".into(), Value::Null);
        }
        When::Back => {
            map.insert("back".into(), true.into());
        }
    }
}

fn device(map: &mut Map<String, Value>, device: Device) {
    map.insert("w".into(), device.width.into());
    map.insert("h".into(), device.height.into());
    map.insert("keyboard".into(), device.keyboard.word().into());
}

const fn screen(new: bool) -> &'static str {
    if new { "new" } else { "as-before" }
}

/// What a file begins with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Head {
    pub(crate) begin: Ms,
    /// The owner pressed On: a round of theirs begins. Otherwise the app goes
    /// on with the one before, after a launch.
    pub(crate) pressed: bool,
    pub(crate) new: bool,
    pub(crate) device: Option<Device>,
    pub(crate) front: bool,
}

impl Head {
    pub(crate) fn json(&self) -> Value {
        let mut map = object(0, "begin");
        map.insert("v".into(), 1.into());
        map.insert("at".into(), self.begin.into());
        map.insert("pressed".into(), self.pressed.into());
        map.insert("screen".into(), screen(self.new).into());
        map.insert("front".into(), self.front.into());
        if let Some(on) = self.device {
            device(&mut map, on);
        }
        Value::Object(map)
    }
}

impl Line {
    /// The line for something at `at` in a file that began at `begin`.
    pub(crate) fn json(&self, begin: Ms, at: Ms) -> Value {
        let at = (at - begin).max(0);
        let word = match self {
            Self::Asks { .. } => "asks",
            Self::Stops { .. } => "stops",
            Self::Question { .. } => "question",
            Self::Touch { touch, .. } => match touch {
                Touch::Tap => "tap",
                Touch::Scroll => "scroll",
            },
            Self::Keys { .. } => "key",
            Self::Sent { .. } => "sent",
            Self::Shows { .. } => "shows",
            Self::Screen { .. } => "screen",
            Self::Device(_) => "device",
            Self::Front { .. } => "front",
            Self::Lost { .. } => "lost",
            Self::End => "end",
            Self::Full => "full",
        };
        let mut map = object(at, word);
        let mut put = |name: &str, value: Value| map.insert(name.to_owned(), value);
        match *self {
            Self::Asks { agent, when } => {
                put("a", agent.into());
                told(&mut map, begin, when);
            }
            Self::Stops { agent, when, end } => {
                put("a", agent.into());
                put("gone", (end == End::Gone).into());
                if end == End::Away {
                    put("away", true.into());
                }
                told(&mut map, begin, when);
            }
            Self::Question { agent, kind, same } => {
                put("a", agent.into());
                put("kind", kind.word().into());
                put("same", same.into());
            }
            Self::Touch {
                x, y, on, agent, ..
            } => {
                put("x", x.into());
                put("y", y.into());
                put("on", on.into());
                if let Some(agent) = agent {
                    put("a", agent.into());
                }
            }
            Self::Keys { count, to } => {
                put("n", count.min(KEYS).into());
                if let Some((agent, until)) = to {
                    put("a", agent.into());
                    put("until", (until - begin).max(at).into());
                }
            }
            Self::Sent { agent } => {
                put("a", agent.into());
            }
            Self::Shows { agent } => {
                put("a", agent.into());
            }
            Self::Screen { new } => {
                put("now", screen(new).into());
            }
            Self::Device(now) => device(&mut map, now),
            Self::Front { front } => {
                put("now", front.into());
            }
            Self::Lost { lines } => {
                put("n", lines.into());
            }
            Self::End | Self::Full => {}
        }
        Value::Object(map)
    }
}
