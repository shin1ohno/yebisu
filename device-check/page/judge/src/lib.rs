//! One JSON call into `yebisu-check` for the try-it page.
//!
//! The page writes a request into the buffer `reserve` returns, calls `call`,
//! and reads the reply at `reply`. No pointer is dereferenced here: both
//! buffers are ordinary vectors that this module owns.
use serde_json::{Value, json};
use std::sync::{Mutex, MutexGuard, PoisonError};
use yebisu_check::{
    catalog::{Act, Catalog},
    event::Event,
    result::items,
    session::{Session, Standing, Unsettled},
};

/// The stages that the page's stand-in for the iPad has a demonstration of (hands.js).
const SHOWN: [&str; 3] = ["ime", "keys", "start"];

static REQUEST: Mutex<Vec<u8>> = Mutex::new(Vec::new());
static REPLY: Mutex<Vec<u8>> = Mutex::new(Vec::new());
static SESSION: Mutex<Option<Session>> = Mutex::new(None);

fn hold<T>(mutex: &'static Mutex<T>) -> MutexGuard<'static, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Makes room for a request of `length` bytes and returns where it goes.
#[unsafe(no_mangle)]
pub extern "C" fn reserve(length: usize) -> *const u8 {
    let mut request = hold(&REQUEST);
    request.clear();
    request.resize(length, 0);
    request.as_ptr()
}

/// Answers the request; returns the reply's length.
#[unsafe(no_mangle)]
pub extern "C" fn call() -> usize {
    let request = std::mem::take(&mut *hold(&REQUEST));
    let answer = match serde_json::from_slice::<Value>(&request)
        .map_err(|error| error.to_string())
        .and_then(|request| run(&request))
    {
        Ok(value) => value,
        Err(error) => json!({"error": error}),
    };
    let mut reply = hold(&REPLY);
    *reply = answer.to_string().into_bytes();
    reply.len()
}

#[unsafe(no_mangle)]
pub extern "C" fn reply() -> *const u8 {
    hold(&REPLY).as_ptr()
}

fn run(request: &Value) -> Result<Value, String> {
    let ms = request["ms"].as_u64().unwrap_or(0);
    let text = |key: &str| request[key].as_str().unwrap_or_default();
    let mut slot = hold(&SESSION);
    if text("op") == "start" {
        // The page shows what the hand does; what the app does alone needs the app, and so
        // does a stage whose menus and shortcuts a browser keeps for itself.
        let catalog = Catalog::shipped().map_err(|error| error.to_string())?;
        let catalog =
            catalog.select(|gesture| !gesture.alone && SHOWN.contains(&gesture.stage.as_str()));
        // The page can begin at any gesture; the app always begins at the first.
        let from = text("from");
        let first = catalog
            .gestures
            .iter()
            .position(|gesture| gesture.id == from);
        let kept: Vec<String> = catalog.gestures[first.unwrap_or(0)..]
            .iter()
            .map(|gesture| gesture.id.clone())
            .collect();
        let catalog = catalog.select(|gesture| kept.contains(&gesture.id));
        let mut session = Session::new(catalog, ms);
        let acts = arrange(&mut session, ms);
        let state = describe(&session, acts);
        *slot = Some(session);
        return Ok(state);
    }
    let session = slot.as_mut().ok_or("no session")?;
    let mut fresh = false;
    match text("op") {
        "event" => {
            let event: Event = serde_json::from_value(request["event"].clone())
                .map_err(|error| error.to_string())?;
            session.push(event, ms);
        }
        "answer" => {
            session
                .answer(text("question"), text("choice"), ms)
                .map_err(|error| error.to_string())?;
        }
        "nothing" => {
            session.nothing_happened(ms);
        }
        "close" => {
            session.close(request["reason"].as_str());
            fresh = true;
        }
        "again" => {
            session.again();
            fresh = true;
        }
        "tick" => fresh = session.tick(ms),
        other => return Err(format!("unknown op {other}")),
    }
    let mut acts = if fresh {
        arrange(session, ms)
    } else {
        Vec::new()
    };
    acts.extend(session.due(ms));
    Ok(describe(session, acts))
}

/// What the app would do before the gesture is shown.
fn arrange(session: &mut Session, _ms: u64) -> Vec<Act> {
    session
        .gesture()
        .map(|gesture| gesture.prepare.clone())
        .unwrap_or_default()
}

fn describe(session: &Session, acts: Vec<Act>) -> Value {
    let (at, of) = session.position();
    let standing = session.standing();
    let unsettled = session.unsettled(&standing).map(|why| match why {
        Unsettled::Left => "left",
        Unsettled::Unseen => "unseen",
        Unsettled::Missed => "missed",
        Unsettled::Nothing => "nothing",
        Unsettled::Unanswered => "unanswered",
        Unsettled::Rounds => "rounds",
    });
    let asked: Vec<&str> = session.asked().iter().map(|one| one.id.as_str()).collect();
    let standing = match standing {
        Standing::Open => "open",
        Standing::Settled => "settled",
        Standing::Failed => "failed",
        Standing::Finished => "finished",
    };
    let claims: Vec<Value> = session
        .progress()
        .into_iter()
        .map(|claim| json!({"say": claim.say, "source": claim.source, "verdict": claim.verdict}))
        .collect();
    let gesture = session.gesture();
    json!({
        "gesture": gesture,
        "stage": gesture.and_then(|gesture| session.catalog().stage(&gesture.stage)),
        "attempt": session.attempt(),
        "claims": claims,
        "standing": standing,
        "unsettled": unsettled,
        "asked": asked,
        "at": at,
        "of": of,
        "gestures": session.catalog().gestures.iter()
            .map(|gesture| json!({"id": gesture.id, "title": gesture.title}))
            .collect::<Vec<_>>(),
        "secondsLeft": session.seconds_left(),
        "acts": acts,
        "results": session.results(),
        "items": items(session.results()),
    })
}
