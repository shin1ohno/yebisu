//! What the deck drew and what was pressed on it. The night's helper reads
//! it to change a question while a finger is on its card, and with
//! `YEBISU_DECK_QA_LOG` every step is a line of that file under the app's
//! Documents, for `scripts/ios/deck-check.py` to judge after the run.
//!
//! A line names cards, choices and times, never a word of a question or an
//! answer. The lines are numbered when they happen; a writer thread puts
//! them in the file, and a gap in the numbers is a line that was lost.
use crate::ask::{
    deck::{
        Content, Front, Standing,
        press::{Press, Pressed},
    },
    now_ms,
};
use serde_json::{Value, json};
use std::{
    path::Path,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU64, Ordering},
        mpsc::{Receiver, SyncSender, sync_channel},
    },
    time::{Duration, Instant},
};

/// Lines waiting for the writer; a night has a few hundred in all.
const BOUND: usize = 1024;

#[derive(Default)]
struct Inner {
    /// The question on the screen, and since when.
    front: Mutex<Option<(String, Instant)>>,
    /// The question a finger is down on, and the button.
    finger: Mutex<Option<(String, String)>>,
    /// The last `front` line, so the same card is noted once.
    drawn: Mutex<Value>,
    lines: AtomicU64,
    keys: AtomicU64,
    log: Option<SyncSender<Value>>,
    width: Option<f32>,
}

/// One record, shared by the deck and the night's helper.
#[derive(Clone, Default)]
pub(crate) struct Watch(Arc<Inner>);

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A press as the check compares it: a choice's key, or the places of an ask
/// and its option.
pub(crate) fn press(press: &Press) -> String {
    match press {
        Press::Choice(key) => key.clone(),
        Press::Words(key) => format!("{key}_words"),
        Press::Option { ask, option } => format!("{ask}.{option}"),
        Press::Submit => "submit".into(),
        Press::Suggested => "suggested".into(),
        Press::Confirm => "confirm".into(),
        Press::Text => "text".into(),
    }
}

fn pressed(pressed: &Pressed) -> &'static str {
    match pressed {
        Pressed::Ignored(ignored) => ignored.word(),
        Pressed::Picked => "picked",
        Pressed::Armed(_) => "armed",
        Pressed::Write(_) => "write",
        Pressed::Answered => "answered",
    }
}

fn standing(standing: Standing) -> &'static str {
    match standing {
        Standing::Live => "live",
        Standing::Checking => "checking",
        Standing::Void(_) => "void",
    }
}

fn write(path: &Path, lines: &Receiver<Value>) -> std::io::Result<()> {
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    for line in lines {
        crate::observation::write_jsonl_line(&mut file, &line)?;
    }
    Ok(())
}

impl Watch {
    /// A record that is also written to `log`, of a deck `width` wide.
    pub(crate) fn new(
        log: Option<std::path::PathBuf>,
        width: Option<f32>,
    ) -> std::io::Result<Self> {
        let log = match log {
            None => None,
            Some(path) => {
                let (sender, lines) = sync_channel(BOUND);
                std::thread::Builder::new()
                    .name("yebisu-deck-qa-log".into())
                    .spawn(move || {
                        if let Err(error) = write(&path, &lines) {
                            eprintln!("yebisu deck QA log: {error}");
                        }
                    })?;
                Some(sender)
            }
        };
        Ok(Self(Arc::new(Inner {
            log,
            width,
            ..Inner::default()
        })))
    }

    /// The width the deck uses instead of the window's, as narrow as Split
    /// View makes one.
    pub(crate) fn width(&self) -> Option<f32> {
        self.0.width
    }

    /// Adds a line of `kind` with `fields`. Never waits.
    pub(super) fn note(&self, kind: &str, mut fields: Value) {
        let Some(log) = &self.0.log else {
            return;
        };
        fields["kind"] = kind.into();
        fields["n"] = self.0.lines.fetch_add(1, Ordering::Relaxed).into();
        fields["at_ms"] = now_ms().into();
        if log.try_send(fields).is_err() {
            eprintln!("yebisu deck QA log: a line was lost");
        }
    }

    /// The card that is drawn in this frame.
    pub(crate) fn drew(&self, front: Option<&Front>, kind: &str) {
        let card = front.and_then(|front| front.item.card());
        let id = card.map(|card| card.id.clone());
        {
            let mut shown = lock(&self.0.front);
            if shown.as_ref().map(|(id, _)| id) != id.as_ref() {
                *shown = id.clone().map(|id| (id, Instant::now()));
            }
        }
        let drawn = front.and_then(|front| front.item.drawn());
        let line = json!({
            "id": id,
            "type": kind,
            "version": drawn.map(|drawn| drawn.version),
            "digest": drawn.map(|drawn| drawn.digest.clone()),
            "standing": front.map_or("end", |front| standing(front.standing)),
            "answerable": front.is_some_and(|front| {
                matches!(front.item.content, Content::Question { .. })
            }),
        });
        let mut last = lock(&self.0.drawn);
        if *last != line {
            *last = line.clone();
            drop(last);
            self.note("front", line);
        }
    }

    /// `name` was pressed by a finger or a key, on question `id`.
    pub(crate) fn down(&self, by: &str, name: &str, id: Option<&str>) {
        self.note("down", json!({"by": by, "press": name, "id": id}));
        if by == "touch" {
            *lock(&self.0.finger) = id.map(|id| (id.to_owned(), name.to_owned()));
        }
    }

    /// The finger was lifted, `near` where it went down.
    pub(crate) fn up(&self, name: &str, near: bool) {
        *lock(&self.0.finger) = None;
        self.note("up", json!({"press": name, "near": near}));
    }

    /// A key went down.
    pub(super) fn key(&self, fields: Value) {
        self.0.keys.fetch_add(1, Ordering::Relaxed);
        self.note("key", fields);
    }

    /// How many keys the deck was told of: one that a test pressed and that
    /// never came is no fault of the deck's.
    pub(super) fn keys(&self) -> u64 {
        self.0.keys.load(Ordering::Relaxed)
    }

    /// What the press came to.
    pub(crate) fn result(&self, name: &Press, id: &str, result: &Pressed) {
        let fields = json!({"press": press(name), "id": id, "result": pressed(result)});
        self.note("result", fields);
    }

    /// A finger is down on question `id`, on `button` if one is named.
    pub(super) fn touches(&self, id: &str, button: Option<&str>) -> bool {
        lock(&self.0.finger)
            .as_ref()
            .is_some_and(|(on, name)| on == id && button.is_none_or(|button| button == name))
    }

    /// Question `id` has been on the screen for `time`.
    pub(super) fn shows(&self, id: &str, time: Duration) -> bool {
        lock(&self.0.front)
            .as_ref()
            .is_some_and(|(shown, since)| shown == id && since.elapsed() >= time)
    }
}
