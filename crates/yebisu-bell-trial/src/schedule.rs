//! A schedule is data: who asks, who presses, what the network does and what
//! the attacker tries, in one fixed order. It never says what must come out;
//! the oracle derives that from what really happened.

use serde::{Deserialize, Serialize};
use serde_json::Value;

mod check;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Schedule {
    pub v: u32,
    pub name: String,
    /// One sentence for people: what this schedule tries.
    #[serde(default)]
    pub about: String,
    /// How long a question lives. The program counts in minutes, so this is
    /// rounded up unless the profile names a finer setting.
    #[serde(default = "day")]
    pub lifetime_ms: u64,
    /// A second host, `mini`, joins the hub once the first devices are paired.
    #[serde(default, skip_serializing_if = "is_false")]
    pub linked: bool,
    pub devices: Vec<DevicePlan>,
    pub steps: Vec<Step>,
}

fn day() -> u64 {
    86_400_000
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DevicePlan {
    pub name: String,
    pub kind: Kind,
    /// How wrong the device's clock is.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub clock_ms: i64,
    /// False: the device is paired but Apple gave it no push token.
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub push: bool,
    /// True: the device is paired by a later `pair` step.
    #[serde(default, skip_serializing_if = "is_false")]
    pub late: bool,
}

fn yes() -> bool {
    true
}

#[expect(clippy::trivially_copy_pass_by_ref, reason = "serde passes references")]
fn is_true(value: &bool) -> bool {
    *value
}

#[expect(clippy::trivially_copy_pass_by_ref, reason = "serde passes references")]
fn is_false(value: &bool) -> bool {
    !*value
}

#[expect(clippy::trivially_copy_pass_by_ref, reason = "serde passes references")]
fn is_zero(value: &i64) -> bool {
    *value == 0
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Phone,
    Tablet,
    Watch,
}

impl Kind {
    pub fn word(self) -> &'static str {
        match self {
            Self::Phone => "phone",
            Self::Tablet => "tablet",
            Self::Watch => "watch",
        }
    }

    /// Only iPhone and iPad have a `presence` key.
    pub fn has_presence(self) -> bool {
        self != Self::Watch
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case", deny_unknown_fields)]
pub enum Step {
    /// An agent starts waiting; the step ends when its question is visible.
    Ask(Ask),
    /// Several agents start waiting at the same moment.
    Burst {
        asks: Vec<Ask>,
    },
    /// A person presses; nothing is sent yet, as on a watch out of reach.
    Press(Press),
    /// The envelope of a press travels, `times` times one after another.
    Send {
        press: String,
        #[serde(default = "one")]
        times: u32,
    },
    /// All steps inside start at the same instant.
    Together {
        steps: Vec<Step>,
    },
    /// The person at the terminal is faster.
    Terminal {
        question: String,
        how: Terminal,
        /// Wait until the program had time to notice.
        #[serde(default = "yes")]
        settle: bool,
    },
    /// The program is killed while this answer is being handed over; the agent
    /// goes on by itself, and the program starts again.
    Cut {
        press: String,
        at: Cut,
    },
    /// The report that `slow_report` kept back arrives now.
    Report {
        question: String,
    },
    /// Wait until the question's lifetime is over.
    Expire {
        question: String,
    },
    Restart {
        how: Stop,
    },
    Revoke {
        device: String,
        /// True: the device removes itself through the API.
        #[serde(default)]
        by_itself: bool,
    },
    Pair {
        device: String,
        /// False: the person says no at the hub.
        #[serde(default = "yes")]
        confirm: bool,
    },
    /// The device is offline: Apple keeps its pushes.
    Hold {
        device: String,
    },
    /// The device is back; kept pushes arrive in this order.
    Release {
        device: String,
        order: Order,
    },
    /// How Apple answers the next pushes to this device.
    Apple {
        device: String,
        answers: Vec<AppleAnswer>,
    },
    /// Wait until Apple accepted a push of this question for this device.
    Arrive {
        device: String,
        question: String,
    },
    /// Opens the question in the app and checks the evidence against its hash.
    Read {
        device: String,
        question: String,
    },
    /// The device gets a new push token and registers it.
    Token {
        device: String,
    },
    /// The device's clock jumps; nothing really waits.
    Clock {
        device: String,
        by_ms: i64,
    },
    Receipts {
        device: String,
        how: ReceiptMode,
    },
    /// A broken request built from a genuine press on an open question.
    Malformed {
        device: String,
        question: String,
        how: Malformed,
    },
    Probe {
        how: Probe,
        device: String,
    },
    /// Guesses at an open pairing code, then a second use of the right one.
    Guess {
        count: u32,
    },
    /// An attacker reaches the device's notifications.
    ForgedPush {
        device: String,
        question: String,
        how: Forgery,
    },
    Pause {
        ms: u64,
    },
    /// The way between the linked host and the hub breaks or is mended.
    Link {
        how: Break,
        /// Not at once, for a step inside `together`.
        #[serde(default, skip_serializing_if = "is_no_time")]
        after_ms: u64,
    },
    RestartLinked {
        how: Stop,
    },
    /// A device vouches for another one, so that it counts on the linked host.
    Endorse {
        device: String,
        by: String,
        how: Endorse,
    },
}

#[expect(clippy::trivially_copy_pass_by_ref, reason = "serde passes references")]
fn is_no_time(value: &u64) -> bool {
    *value == 0
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Break {
    Cut,
    /// Nothing gets through, and what was sent arrives when it is mended.
    Freeze,
    Mend,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Endorse {
    /// Both hold their devices side by side and compare the digits.
    Honest,
    /// Signed with the key that works without Face ID.
    Everyday,
    Stranger,
    /// Made for another hub.
    OtherHub,
    /// Over the keys of the one who signs.
    OtherKeys,
}

fn one() -> u32 {
    1
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ask {
    pub question: String,
    /// Questions of one agent share a session; default: an agent of its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    /// Questions with the same mark have exactly the same text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mark: Option<String>,
    /// After an approval the tool runs until a `report` step; only then does
    /// the agent write down who allowed it, and report it.
    #[serde(default, skip_serializing_if = "is_false")]
    pub slow_report: bool,
    /// When the hook has printed its answer, somebody at the terminal has just
    /// been faster: the agent takes that decision and ignores the hook's.
    #[serde(default, skip_serializing_if = "is_false")]
    pub overtaken: bool,
    /// The agent runs on the linked host.
    #[serde(default, skip_serializing_if = "is_false")]
    pub linked: bool,
    pub prompt: Prompt,
}

/// What the agent wants. `{mark}` in a text becomes a word that occurs nowhere
/// else, so the question can be found on a card and leaks can be found in files.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "tool", rename_all = "snake_case", deny_unknown_fields)]
pub enum Prompt {
    Bash {
        command: String,
        /// Fill the middle of the command up to this many bytes.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pad_to: Option<usize>,
    },
    Edit {
        path: String,
        old: String,
        new: String,
    },
    Write {
        path: String,
        content: String,
    },
    Plan {
        plan: String,
    },
    Choose {
        questions: Vec<Choose>,
    },
    Mcp {
        name: String,
        arguments: Value,
    },
    /// No call: the agent has ended its turn with this message and rests.
    Turn {
        message: String,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Choose {
    pub question: String,
    pub header: String,
    pub options: Vec<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub multi: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Press {
    pub press: String,
    pub device: String,
    pub question: String,
    pub pick: Pick,
    pub level: Level,
    /// Sign with another key than the one of `level`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sign_with: Option<Signer>,
    /// Changed after signing: a signature moved to another place.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alter: Option<Alter>,
    /// Sign the digest of this other question.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub digest_of: Option<String>,
    /// Use the request number of this earlier press.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_of: Option<String>,
    /// Send the session token of this device along.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_of: Option<String>,
    /// Signed with the right key, but for a place that does not exist.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signed_for: Option<Nowhere>,
    /// The person read the text of a forged push.
    #[serde(default, skip_serializing_if = "is_false")]
    pub fooled: bool,
    /// Use the other of the two valid ECDSA signatures.
    #[serde(default, skip_serializing_if = "is_false")]
    pub mirrored: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Pick {
    Allow,
    Deny,
    AllowMore,
    /// Labels per part.
    Options(Vec<Vec<String>>),
    /// Own words per part.
    Words(Vec<String>),
    /// Free text instead of any choice.
    Reply(String),
    /// A choice that is not on the card.
    Invented,
    /// Two choices where one is allowed.
    Two,
    /// Neither a choice nor a text.
    Nothing,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    Locked,
    Unlocked,
    Presence,
    /// What the card asks for, as an honest app does it.
    Needed,
}

impl Level {
    pub fn word(self) -> &'static str {
        match self {
            Self::Locked => "locked",
            Self::Unlocked => "unlocked",
            Self::Presence => "presence",
            Self::Needed => "needed",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Signer {
    Everyday,
    Presence,
    /// A key the hub has never seen.
    Stranger,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Alter {
    Question(String),
    Device(String),
    Level(Level),
    Host,
    Choice,
    Reply,
    Request,
    Time,
    Surface,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Nowhere {
    /// A question identifier no origin ever made.
    UnknownQuestion,
    /// The host identifier of nobody.
    UnknownHost,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Terminal {
    /// The hook process is killed.
    Kill,
    /// The agent is gone: nobody reads the hook's output any more.
    Close,
    /// The person allowed the call there, and the tool has already run.
    ToolRan,
    /// The person allowed the call there, and it goes on running: only the
    /// transcript says so.
    Started,
    /// The person refused the call with Esc.
    Refuse,
    /// The person typed a new prompt. The dialog stays open.
    NewPrompt,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Cut {
    /// As soon as the record says `committed`. Whether the agent still gets
    /// the answer is open.
    Committed,
    /// At the first byte of the hook's output: the agent gets the answer, the
    /// device no reply.
    Printed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stop {
    Terminate,
    Kill,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Order {
    AsSent,
    Reversed,
    /// Every push twice.
    Twice,
    /// Only the newest one per collapse identifier, as Apple may do.
    Newest,
    /// Nothing arrives.
    Lost,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AppleAnswer {
    #[serde(default = "accepted")]
    pub status: u16,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub reason: String,
    #[serde(default)]
    pub delay_ms: u64,
}

fn accepted() -> u16 {
    200
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReceiptMode {
    Send,
    /// The same batch once more, as after a lost acknowledgement.
    Again,
    /// A batch with a signature of a stranger.
    Forged,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Malformed {
    NotJson,
    Truncated,
    Deep,
    Oversized,
    WrongVersion,
    UpperCaseId,
    ShortId,
    TimeAsText,
    LongReply,
    BlankReply,
    ControlReply,
    /// With a character that joins letters and is not seen.
    HiddenReply,
    SameChoiceTwice,
    AnswersAndReply,
    ExtraPart,
    NoPart,
    DerSignature,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Probe {
    /// Every call that needs a session, without one and with an invented one.
    NoSession,
    /// The token of a revoked device.
    OldSession,
    /// A session signed by a stranger's key.
    StrangerSession,
    /// One challenge used for two sessions.
    ChallengeTwice,
    /// Typing into a terminal with a session but without presence.
    InputWithoutPresence,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Forgery {
    /// Sealed for another key.
    WrongKey,
    /// Sealed correctly, text changed, old digest kept.
    ChangedText,
    /// Sealed correctly, text changed, digest computed anew. Only the origin
    /// can stop the answer to this one.
    NewDigest,
}
