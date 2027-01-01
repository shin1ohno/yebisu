//! Complete pushes for one device: everything but the token, the provider's
//! signature and the connection. What Apple can read is fixed text and numbers;
//! the question travels sealed (docs/bell-contract.md, "Sealing").
//!
//! A push holds [`MAX_PAYLOAD`] bytes. A card cannot be shortened on the way,
//! because its digest, and so every answer, covers its whole text. A card that
//! does not fit is therefore replaced by a [`Brief`]: enough to tell the person
//! what is asked, and nothing that could be answered. The device then loads the
//! card with `GET /v1/state` and checks its digest as usual.

mod payload;
mod plain;

pub use payload::{MAX_PAYLOAD, PushType, open_activity, open_alert};
pub use plain::{Activity, Alert, AlertType, Brief, HostRow, MAX_HOST_ROWS};

use crate::{
    Error, Result,
    card::Card,
    desk::Closed,
    fleet::Host,
    framed::{CARD, Framed},
    id::{HostId, PushId, QuestionId},
    seal::{self, RANDOM_LEN},
    trust::PublicKey,
};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use payload::{Frame, Lifecycle, Numbers, room};
use serde::Serialize;

/// How long Apple keeps the news that a question ended, at least. The expiry of
/// the question alone would not do, because it may be what ended it: a phone
/// that comes back later still shows the outdated notice until this one
/// replaces it.
const GONE_KEPT_S: u64 = 24 * 60 * 60;
/// After this the system shows a Live Activity as outdated, at the latest.
const STALE_AFTER_S: u64 = 15 * 60;
/// The system ends every Live Activity after this time.
const ACTIVITY_LIFE_S: u64 = 8 * 60 * 60;

/// One request to Apple, for one device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Push {
    pub push_type: PushType,
    /// `apns-priority`: 10 at once, 5 when it suits the device's battery.
    pub priority: u8,
    /// Follows the app's bundle identifier in `apns-topic`.
    pub topic_suffix: &'static str,
    pub collapse_id: Option<String>,
    /// `apns-expiration`, in seconds since 1970.
    pub expiration_s: Option<u64>,
    /// At most [`MAX_PAYLOAD`] bytes.
    pub body: Vec<u8>,
}

/// To whom a push goes. `random` is used for this push and never again.
#[derive(Clone, Copy)]
pub struct Recipient<'a> {
    /// The device's sealing key for this hub.
    pub seal: &'a PublicKey,
    pub push: PushId,
    /// Counts up per device, over alerts and activities alike.
    pub seq: u64,
    pub random: &'a [u8; RANDOM_LEN],
}

/// What a Live Activity shows.
#[derive(Clone, Copy, Debug)]
pub struct View<'a> {
    /// The oldest open question, or none.
    pub card: Option<&'a Card>,
    pub hosts: &'a [Host],
    /// Whole seconds of it become the push's `timestamp`, by which the system
    /// drops what is older. Two pushes within one second have no order.
    pub now_ms: u64,
}

/// `apns-collapse-id` of a question: the same for its question and its end, and
/// nothing Apple can connect with a host or an agent.
pub fn collapse_id(question: &QuestionId) -> String {
    let hash = Framed::new(CARD).bytes(question.as_bytes()).sha256();
    let mut encoded = URL_SAFE_NO_PAD.encode(hash);
    encoded.truncate(32);
    encoded
}

/// A question. `open` counts all questions that wait now, this one included:
/// Apple keeps only the newest push for a phone without network, so a device
/// that knows fewer than `open` has missed one and loads `GET /v1/state`.
///
/// How often the complete card fits, measured over 1,000 made-up cards per cell
/// by `tests/notice_limits.rs`, which fails when this table is no longer true.
/// The length of every text is drawn evenly between nothing and the given share
/// of its limit; "code" is full of quotes, backslashes and line feeds, which
/// JSON doubles. The body of a question lists its options as the adapters do,
/// each with a description of up to 240 bytes, which is a guess: no card limits
/// it. All other cards arrive as a [`Brief`].
///
/// | Card | up to a quarter | up to half | up to the limit |
/// |---|---|---|---|
/// | a command, 2 or 3 choices, plain text | 100 % | 100 % | 100 % |
/// | a command, 2 or 3 choices, code | 100 % | 100 % | 99 % |
/// | 1 question, 2 to 4 options | 100 % | 100 % | 100 % |
/// | 2 questions, 2 to 4 options each | 100 % | 100 % | 51 % |
/// | 3 questions, 2 to 4 options each | 100 % | 60 % | 1 % |
/// | 4 questions, 2 to 4 options each | 89 % | 2 % | 0 % |
/// | 4 questions, 8 options each | 0 % | 0 % | 0 % |
pub fn ask(to: &Recipient<'_>, card: &Card, open: u32, now_ms: u64) -> Result<Push> {
    asking(to, &Frame::ask(to.push), card, open, now_ms)
}

/// The same question for a device that was alerted for it before: it was withdrawn
/// and has come back under another number. It neither rings nor lights the screen.
pub fn ask_again(to: &Recipient<'_>, card: &Card, open: u32, now_ms: u64) -> Result<Push> {
    asking(to, &Frame::ask_again(to.push), card, open, now_ms)
}

fn asking(
    to: &Recipient<'_>,
    frame: &Frame<'_>,
    card: &Card,
    open: u32,
    now_ms: u64,
) -> Result<Push> {
    let alert = |card: Option<Card>, brief: Option<Brief>, question| Alert {
        v: 1,
        push: to.push,
        seq: to.seq,
        kind: AlertType::Ask,
        card,
        brief,
        question,
        result: None,
        open,
        now_ms,
    };
    let room = room(frame)?;
    let complete = json(&alert(Some(card.clone()), None, card.question))?;
    let plaintext = if complete.len() <= room {
        complete
    } else {
        shorten(card, room, |brief| alert(None, Some(brief), card.question))?
    };
    Ok(Push {
        push_type: PushType::Alert,
        priority: 10,
        topic_suffix: "",
        collapse_id: Some(collapse_id(&card.question)),
        expiration_s: Some(card.expires_ms / 1_000),
        body: finish(to, frame, seal::ALERT, &plaintext)?,
    })
}

/// Replaces the notice of a question that ended. `about` is its card while the
/// caller still has it, so the notice can say which question ended.
pub fn gone(
    to: &Recipient<'_>,
    question: QuestionId,
    result: Closed,
    about: Option<&Card>,
    open: u32,
    now_ms: u64,
) -> Result<Push> {
    let alert = |brief| Alert {
        v: 1,
        push: to.push,
        seq: to.seq,
        kind: AlertType::Gone,
        card: None,
        brief,
        question,
        result: Some(result),
        open,
        now_ms,
    };
    let frame = Frame::gone(to.push);
    // Apple may store the notice to be replaced for longer than a day.
    let kept_s = (now_ms / 1_000)
        .saturating_add(GONE_KEPT_S)
        .max(about.map_or(0, |card| card.expires_ms / 1_000));
    let plaintext = match about {
        Some(card) if card.question != question => return Err(Error::Shape("notice")),
        Some(card) => shorten(card, room(&frame)?, |brief| alert(Some(brief)))?,
        None => json(&alert(None))?,
    };
    Ok(Push {
        push_type: PushType::Alert,
        priority: 10,
        topic_suffix: "",
        collapse_id: Some(collapse_id(&question)),
        expiration_s: Some(kept_s),
        body: finish(to, &frame, seal::ALERT, &plaintext)?,
    })
}

/// The last word to a device that the owner has removed: it takes the place of a
/// notice that may still wait at Apple or stand on the device until `expires_ms`,
/// and says nothing, not even how many questions wait.
pub fn farewell(
    to: &Recipient<'_>,
    question: QuestionId,
    expires_ms: u64,
    now_ms: u64,
) -> Result<Push> {
    let push = gone(to, question, Closed::Withdrawn, None, 0, now_ms)?;
    Ok(Push {
        expiration_s: push.expiration_s.max(Some(expires_ms / 1_000)),
        ..push
    })
}

/// Starts the device's Live Activity. The system shows and announces the start
/// like a notice, so this goes out only together with a question.
pub fn activity_start(to: &Recipient<'_>, hub: &HostId, view: &View<'_>) -> Result<Push> {
    let Some(_) = view.card else {
        return Err(Error::Shape("activity"));
    };
    let hub = hub.to_string();
    let hub = hub.get(..8).ok_or(Error::Shape("activity"))?;
    activity(to, view, Lifecycle::Start { hub }, 10)
}

/// Changes it. `urgent` is for a question that came or ended; the system counts
/// urgent updates and delays them when there are too many.
pub fn activity_update(to: &Recipient<'_>, view: &View<'_>, urgent: bool) -> Result<Push> {
    activity(to, view, Lifecycle::Update, if urgent { 10 } else { 5 })
}

/// Ends it. A `dismiss_s` in the past removes it from the Lock Screen at once.
pub fn activity_end(to: &Recipient<'_>, view: &View<'_>, dismiss_s: u64) -> Result<Push> {
    activity(to, view, Lifecycle::End { dismiss_s }, 10)
}

/// The order of shortening: the card stays as long as it can, because only it
/// can be answered. First hosts leave the list, those without a waiting agent
/// before the others; then the card becomes a [`Brief`] beside the whole list.
fn activity(
    to: &Recipient<'_>,
    view: &View<'_>,
    lifecycle: Lifecycle<'_>,
    priority: u8,
) -> Result<Push> {
    let now_s = view.now_ms / 1_000;
    let numbers = Numbers::of(to.seq, view.hosts, view.card.is_some());
    let expiration_s = match lifecycle {
        // An update that is stale before it arrives helps nobody, and stored at
        // Apple it might take the place of a question.
        Lifecycle::Start { .. } | Lifecycle::Update => now_s.saturating_add(STALE_AFTER_S),
        Lifecycle::End { .. } => now_s.saturating_add(ACTIVITY_LIFE_S),
    };
    // A stale activity shows no buttons, so none outlives its question.
    let stale_s = now_s.saturating_add(STALE_AFTER_S);
    let stale_s = view
        .card
        .map_or(stale_s, |card| stale_s.min(card.expires_ms / 1_000));
    let frame = Frame::activity(lifecycle, numbers, now_s, stale_s);
    let room = room(&frame)?;
    let rows = HostRow::all(view.hosts);
    let state = |card: Option<Card>, brief: Option<Brief>, listed: usize| {
        let listed = &rows[..listed];
        let more = view.hosts.len() - listed.len();
        Activity {
            v: 1,
            card,
            brief,
            hosts: listed.to_vec(),
            more_hosts: u32::try_from(more).unwrap_or(u32::MAX),
            now_ms: view.now_ms,
        }
    };
    let mut plaintext = None;
    for listed in (0..=rows.len()).rev() {
        let candidate = json(&state(view.card.cloned(), None, listed))?;
        if candidate.len() <= room {
            plaintext = Some(candidate);
            break;
        }
    }
    let plaintext = match (plaintext, view.card) {
        (Some(plaintext), _) => plaintext,
        (None, Some(card)) => shorten(card, room, |brief| state(None, Some(brief), rows.len()))?,
        (None, None) => return Err(Error::Size("activity")),
    };
    Ok(Push {
        push_type: PushType::LiveActivity,
        priority,
        topic_suffix: ".push-type.liveactivity",
        collapse_id: None,
        expiration_s: Some(expiration_s),
        body: finish(to, &frame, seal::ACTIVITY, &plaintext)?,
    })
}

/// The longest brief of `card` whose plaintext still fits into `room` bytes.
fn shorten<T: Serialize>(
    card: &Card,
    room: usize,
    plaintext: impl Fn(Brief) -> T,
) -> Result<Vec<u8>> {
    let words = Brief::words(card);
    let attempt = |limit| json(&plaintext(Brief::of(card, &words, limit)));
    let mut best = attempt(0)?;
    if best.len() > room {
        return Err(Error::Size("notice"));
    }
    // A longer start never makes shorter JSON, so halving finds the longest.
    let (mut fits, mut unknown) = (0, words.len());
    while fits < unknown {
        let limit = unknown - (unknown - fits) / 2;
        let candidate = attempt(limit)?;
        if candidate.len() <= room {
            fits = limit;
            best = candidate;
        } else {
            unknown = limit - 1;
        }
    }
    Ok(best)
}

fn json(value: &impl Serialize) -> Result<Vec<u8>> {
    serde_json::to_vec(value).map_err(|_| Error::Json)
}

fn finish(to: &Recipient<'_>, frame: &Frame<'_>, info: &[u8], plaintext: &[u8]) -> Result<Vec<u8>> {
    let sealed = seal::seal(&to.seal.for_sealing(), plaintext, info, to.random)?;
    let body = json(&frame.with(&URL_SAFE_NO_PAD.encode(sealed)))?;
    (body.len() <= MAX_PAYLOAD)
        .then_some(body)
        .ok_or(Error::Size("push"))
}
