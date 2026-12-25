//! The JSON Apple gets, and how much of it is left for sealed text.

use super::{Activity, Alert, json};
use crate::{
    Error, Result,
    fleet::{Counts, Host},
    id::PushId,
    seal,
};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use p256::SecretKey;
use serde::{Deserialize, Serialize};

/// Apple's limit for the whole JSON of an alert. For a Live Activity Apple
/// counts attributes and state together, which are less than the whole.
pub const MAX_PAYLOAD: usize = 4_096;

/// What a phone shows when it cannot open a push. It must be true for every
/// question, and Apple reads it.
const COVER: Cover = Cover {
    title: "yebisu",
    body: "エージェントが待っています",
};
/// The same for the end of a question: nobody need be waiting any more.
const GONE_COVER: Cover = Cover {
    title: "yebisu",
    body: "更新があります",
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PushType {
    Alert,
    LiveActivity,
}

impl PushType {
    /// The value of `apns-push-type`.
    pub const fn header(self) -> &'static str {
        match self {
            Self::Alert => "alert",
            Self::LiveActivity => "liveactivity",
        }
    }
}

#[derive(Clone, Copy, Serialize)]
pub(super) struct Cover {
    title: &'static str,
    body: &'static str,
}

#[derive(Clone, Copy)]
pub(super) enum Lifecycle<'a> {
    Start { hub: &'a str },
    Update,
    End { dismiss_s: u64 },
}

/// The numbers of a Live Activity, which stay readable so that something true
/// is shown even where the seal cannot be opened.
#[derive(Clone, Copy, Serialize)]
pub(super) struct Numbers {
    seq: u64,
    waiting: u32,
    working: u32,
    finished: u32,
}

impl Numbers {
    /// A card may arrive a moment before the agent's own state says "waiting".
    pub(super) fn of(seq: u64, hosts: &[Host], card: bool) -> Self {
        let counts = hosts
            .iter()
            .map(|host| Counts::of(&host.agents))
            .fold(Counts::default(), Counts::plus);
        Self {
            seq,
            waiting: counts.waiting.max(u32::from(card)),
            working: counts.working,
            finished: counts.finished,
        }
    }
}

/// A payload without its sealed text.
#[derive(Clone, Copy)]
pub(super) enum Frame<'a> {
    Alert {
        push: PushId,
        cover: Cover,
        level: &'static str,
        sound: Option<&'static str>,
    },
    Activity {
        lifecycle: Lifecycle<'a>,
        numbers: Numbers,
        now_s: u64,
        stale_s: u64,
    },
}

#[derive(Serialize)]
pub(super) struct Payload<'a> {
    aps: Aps<'a>,
    /// Beside the seal as well as inside it: a device that cannot open the push
    /// must still be able to say which one it got. Apple knows it as `apns-id`.
    #[serde(skip_serializing_if = "Option::is_none")]
    push: Option<PushId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    sealed: Option<&'a str>,
}

#[derive(Serialize)]
#[serde(untagged)]
enum Aps<'a> {
    Alert(AlertAps),
    Activity(ActivityAps<'a>),
}

#[derive(Serialize)]
#[serde(rename_all = "kebab-case")]
struct AlertAps {
    alert: Cover,
    mutable_content: u8,
    thread_id: &'static str,
    interruption_level: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    sound: Option<&'static str>,
}

#[derive(Serialize)]
#[serde(rename_all = "kebab-case")]
struct ActivityAps<'a> {
    timestamp: u64,
    event: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    attributes_type: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    attributes: Option<Attributes<'a>>,
    content_state: ContentState<'a>,
    #[serde(skip_serializing_if = "Option::is_none")]
    stale_date: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    dismissal_date: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    relevance_score: Option<u8>,
    /// Asks iOS for the token that later updates need.
    #[serde(skip_serializing_if = "Option::is_none")]
    input_push_token: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    alert: Option<Cover>,
}

#[derive(Serialize)]
struct Attributes<'a> {
    hub: &'a str,
}

#[derive(Serialize)]
struct ContentState<'a> {
    #[serde(flatten)]
    numbers: Numbers,
    sealed: &'a str,
}

impl<'a> Frame<'a> {
    pub(super) const fn ask(push: PushId) -> Self {
        Self::Alert {
            push,
            cover: COVER,
            level: "time-sensitive",
            sound: Some("default"),
        }
    }

    pub(super) const fn ask_again(push: PushId) -> Self {
        Self::Alert {
            push,
            cover: COVER,
            level: "passive",
            sound: None,
        }
    }

    pub(super) const fn gone(push: PushId) -> Self {
        Self::Alert {
            push,
            cover: GONE_COVER,
            level: "passive",
            sound: None,
        }
    }

    pub(super) const fn activity(
        lifecycle: Lifecycle<'a>,
        numbers: Numbers,
        now_s: u64,
        stale_s: u64,
    ) -> Self {
        Self::Activity {
            lifecycle,
            numbers,
            now_s,
            stale_s,
        }
    }

    pub(super) fn with<'b>(&self, sealed: &'b str) -> Payload<'b>
    where
        'a: 'b,
    {
        match *self {
            Self::Alert {
                push,
                cover,
                level,
                sound,
            } => Payload {
                aps: Aps::Alert(AlertAps {
                    alert: cover,
                    mutable_content: 1,
                    thread_id: "yebisu",
                    interruption_level: level,
                    sound,
                }),
                push: Some(push),
                sealed: Some(sealed),
            },
            Self::Activity {
                lifecycle,
                numbers,
                now_s,
                stale_s,
            } => Payload {
                aps: Aps::Activity(activity(lifecycle, numbers, now_s, stale_s, sealed)),
                push: None,
                sealed: None,
            },
        }
    }
}

fn activity<'a>(
    lifecycle: Lifecycle<'a>,
    numbers: Numbers,
    now_s: u64,
    stale_s: u64,
    sealed: &'a str,
) -> ActivityAps<'a> {
    let waiting = numbers.waiting > 0;
    let running = ActivityAps {
        timestamp: now_s,
        event: "update",
        attributes_type: None,
        attributes: None,
        content_state: ContentState { numbers, sealed },
        stale_date: Some(stale_s),
        dismissal_date: None,
        relevance_score: Some(if waiting { 100 } else { 0 }),
        input_push_token: None,
        alert: None,
    };
    match lifecycle {
        Lifecycle::Update => running,
        Lifecycle::Start { hub } => ActivityAps {
            event: "start",
            attributes_type: Some("FleetAttributes"),
            attributes: Some(Attributes { hub }),
            input_push_token: Some(1),
            alert: Some(COVER),
            ..running
        },
        Lifecycle::End { dismiss_s } => ActivityAps {
            event: "end",
            stale_date: None,
            relevance_score: None,
            dismissal_date: Some(dismiss_s),
            ..running
        },
    }
}

/// The longest plaintext whose sealed form fits into `frame`.
pub(super) fn room(frame: &Frame<'_>) -> Result<usize> {
    let left = MAX_PAYLOAD.checked_sub(json(&frame.with(""))?.len());
    left.and_then(|characters| (characters * 3 / 4).checked_sub(seal::OVERHEAD))
        .ok_or(Error::Size("push"))
}

/// Opens an alert as a device does. The test page and the test runner play
/// devices with it.
pub fn open_alert(key: &SecretKey, payload: &[u8]) -> Result<Alert> {
    #[derive(Deserialize)]
    struct Outer {
        push: PushId,
        sealed: String,
    }
    let outer: Outer = parse(payload)?;
    let alert = Alert::from_json(&unseal(key, &outer.sealed, seal::ALERT)?)?;
    (alert.push == outer.push)
        .then_some(alert)
        .ok_or(Error::Shape("alert"))
}

/// Opens the state of a Live Activity as a device does.
pub fn open_activity(key: &SecretKey, payload: &[u8]) -> Result<Activity> {
    #[derive(Deserialize)]
    struct Outer {
        aps: OuterAps,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "kebab-case")]
    struct OuterAps {
        content_state: State,
    }
    #[derive(Deserialize)]
    struct State {
        sealed: String,
    }
    let outer: Outer = parse(payload)?;
    let sealed = outer.aps.content_state.sealed;
    Activity::from_json(&unseal(key, &sealed, seal::ACTIVITY)?)
}

fn parse<'a, T: Deserialize<'a>>(payload: &'a [u8]) -> Result<T> {
    if payload.len() > MAX_PAYLOAD {
        return Err(Error::Size("push"));
    }
    serde_json::from_slice(payload).map_err(|_| Error::Json)
}

fn unseal(key: &SecretKey, sealed: &str, info: &[u8]) -> Result<Vec<u8>> {
    let sealed = URL_SAFE_NO_PAD
        .decode(sealed)
        .map_err(|_| Error::Encoding("sealed"))?;
    seal::open(key, &sealed, info)
}
