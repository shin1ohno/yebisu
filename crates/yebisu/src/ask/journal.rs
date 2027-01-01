//! The record on the device: every answer before it is sent, what became of
//! it, and what the "3 minutes" and "no answer to a wrong question" of
//! docs/answer-deck.md are counted from. One JSON line each, in a file of
//! its own. No question text, answer text, reason or label is ever in it.
//!
//! An answer is on the disk before it is written to a host
//! (`Journal::commit`), so an answer whose end was not seen before the app
//! ended is found again at the next start, and fenced off.
//!
//! The file is written on a thread of its own from a bounded queue and is
//! kept to two files of `MAX_FILE` at most. Nothing leaves the device.
use super::{
    deck::{Tally, press::Answer},
    ledger::{Drawn, State},
    model::QuestionKind,
};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{BufRead as _, Read as _, Seek as _, Write as _},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicU64, Ordering},
        mpsc::{Receiver, SyncSender, sync_channel},
    },
    time::Duration,
};

const FILE: &str = "yebisu-answer-deck.jsonl";
const OLD_FILE: &str = "yebisu-answer-deck.1.jsonl";
const MAX_FILE: u64 = 1 << 20;
const QUEUE: usize = 256;
const MAX_UNFINISHED: usize = 256;
/// How long the worker waits for an answer to be on the disk; without it the
/// answer is not sent.
const COMMIT: Duration = Duration::from_secs(5);

/// An answer of an earlier run whose end is not in the file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Unfinished {
    pub(crate) answer_id: String,
    pub(crate) drawn: Drawn,
    pub(crate) choice: String,
    /// Its receipt was seen: it is delivered, and only its end is not known.
    pub(crate) received: bool,
}

/// An answer that ended in a way the owner has not read yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Untold {
    pub(crate) host: String,
    pub(crate) answer_id: String,
    /// No receipt was seen; else it had no effect.
    pub(crate) unseen: bool,
}

/// What the file held at the start.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Loaded {
    pub(crate) unfinished: Vec<Unfinished>,
    pub(crate) untold: Vec<Untold>,
    /// Every answer's own mark: only these are this device's.
    pub(crate) own: BTreeSet<String>,
    /// Kind of question (`Repeat::key`) and when it was answered.
    pub(crate) repeats: Vec<(String, u64)>,
}

enum Order {
    Line(Value),
    /// On the disk before the sender hears back.
    Commit(Value, SyncSender<bool>),
}

#[derive(Clone, Default)]
pub(crate) struct Journal {
    lines: Option<SyncSender<Order>>,
    loaded: Arc<Mutex<Option<Loaded>>>,
    dropped: Arc<AtomicU64>,
}

impl Journal {
    /// Reads and writes the files in `root`. Without a folder (host tests)
    /// it records nothing, and every commit succeeds.
    pub(crate) fn start(root: Option<PathBuf>) -> Self {
        let mut journal = Self::default();
        let Some(root) = root else {
            journal.publish(Loaded::default());
            return journal;
        };
        let (lines, queue) = sync_channel(QUEUE);
        journal.lines = Some(lines);
        let writer = journal.clone();
        let started = std::thread::Builder::new()
            .name("yebisu-ask-journal".into())
            .spawn(move || {
                let mut file = File::open(root);
                writer.publish(file.loaded());
                // The clone's own sender would keep the queue open.
                drop(writer);
                file.write(&queue);
            });
        if let Err(error) = started {
            // No record, no answer: every commit fails.
            tracing::warn!(%error, "answer deck record");
            journal.publish(Loaded::default());
        }
        journal
    }

    fn publish(&self, loaded: Loaded) {
        *self.loaded.lock().unwrap_or_else(PoisonError::into_inner) = Some(loaded);
    }

    /// What the file held, once. No card can be answered before.
    pub(crate) fn take_loaded(&self) -> Option<Loaded> {
        self.loaded.try_lock().ok()?.take()
    }

    /// Puts `line` on the disk; false when it is not there. Blocks: the
    /// worker's thread only.
    pub(crate) fn commit(&self, line: Value) -> bool {
        let Some(lines) = &self.lines else {
            return true;
        };
        let (done, wait) = sync_channel(1);
        lines.try_send(Order::Commit(line, done)).is_ok()
            && wait.recv_timeout(COMMIT).unwrap_or(false)
    }

    /// Queues `line`. A full queue drops it and says so in the next one.
    pub(crate) fn record(&self, mut line: Value) {
        let Some(lines) = &self.lines else {
            return;
        };
        let dropped = self.dropped.swap(0, Ordering::AcqRel);
        if dropped > 0 {
            line["dropped_before"] = dropped.into();
        }
        if lines.try_send(Order::Line(line)).is_err() {
            self.dropped.fetch_add(dropped + 1, Ordering::AcqRel);
        }
    }
}

/// A record whose disk is the test: a commit waits until `Gate::pass`.
#[cfg(test)]
pub(crate) struct Gate(Receiver<Order>);

#[cfg(test)]
impl Gate {
    pub(crate) fn journal() -> (Journal, Self) {
        let (lines, queue) = sync_channel(QUEUE);
        let journal = Journal {
            lines: Some(lines),
            ..Journal::default()
        };
        (journal, Self(queue))
    }

    /// The next answer to be recorded, once `meanwhile` is done.
    pub(crate) fn pass(&self, meanwhile: impl FnOnce()) {
        while let Ok(order) = self.0.recv_timeout(4 * COMMIT) {
            if let Order::Commit(_, done) = order {
                meanwhile();
                let _ = done.try_send(true);
                return;
            }
        }
        panic!("nothing was recorded");
    }
}

/// The line that must be on the disk before the answer goes out.
pub(crate) fn answer(answer_id: &str, drawn: &Drawn, choice: &str, now_ms: u64) -> Value {
    json!({
        "v": 2, "kind": "answer", "at_ms": now_ms, "answer_id": answer_id,
        "host": drawn.host, "core": drawn.boot.core, "slot": drawn.slot,
        "version": drawn.version, "id": drawn.id, "digest": drawn.digest, "choice": choice,
    })
}

/// What became of it. `confirmed` is the digest the host's own record names:
/// it must be the one that was shown.
/// `noted`: a note tells the owner, and a `told` line follows when it was
/// read.
pub(crate) fn outcome(
    answer_id: &str,
    state: State,
    confirmed: Option<&str>,
    noted: bool,
    now_ms: u64,
) -> Value {
    json!({"v": 2, "kind": "outcome", "at_ms": now_ms, "answer_id": answer_id,
        "state": state.word(), "confirmed_digest": confirmed, "noted": noted})
}

/// A note tells of an answer that the record has no open line for: it never
/// left, or it came back before. `answer_id` is a mark of the note's own.
pub(crate) fn unsent(answer_id: &str, host: &str, now_ms: u64) -> Value {
    json!({"v": 2, "kind": "unsent", "at_ms": now_ms, "answer_id": answer_id, "host": host,
        "untold": "not_sent"})
}

/// The owner read the note about it.
pub(crate) fn told(answer_id: &str, now_ms: u64) -> Value {
    json!({"v": 2, "kind": "told", "at_ms": now_ms, "answer_id": answer_id})
}

/// The deck came on the screen.
pub(crate) fn opened(waiting: usize, now_ms: u64) -> Value {
    json!({"v": 2, "kind": "open", "at_ms": now_ms, "waiting": waiting})
}

/// It left it: `last` is from the opening to the last answer.
pub(crate) fn closed(last: Duration, tally: Tally, waiting: usize, now_ms: u64) -> Value {
    json!({"v": 2, "kind": "close", "at_ms": now_ms, "answering_ms": millis(last),
        "answered": tally.answered, "delivered": tally.delivered,
        "elsewhere": tally.elsewhere, "problems": tally.problems, "waiting": waiting})
}

/// How one card was answered. `into` is from the opening of the deck to the
/// press.
pub(crate) fn card(answer: &Answer, key: bool, into: Duration, now_ms: u64) -> Value {
    let kind = match answer.card.question.kind {
        QuestionKind::Permission if answer.card.question.files.is_empty() => "command",
        QuestionKind::Permission => "diff",
        QuestionKind::Question => "question",
        QuestionKind::Plan => "plan",
    };
    let (unseen, lines) = answer.unseen;
    json!({"v": 2, "kind": "card", "at_ms": now_ms, "id": answer.drawn.id,
        "digest": answer.drawn.digest, "type": kind,
        "repeat": answer.card.repeat.as_ref().map(|repeat| &repeat.key),
        "asked_ms": answer.card.created_ms, "into_visit_ms": millis(into),
        "looked_ms": millis(answer.looked_at), "lines": lines, "unseen": unseen,
        "input": if key { "key" } else { "press" },
        "as_recommended": answer.as_recommended,
        "two_steps": answer.caution.map(|caution| caution.word())})
}

/// The owner took held answers back before they were sent.
pub(crate) fn undone(now_ms: u64) -> Value {
    json!({"v": 2, "kind": "undo", "at_ms": now_ms})
}

fn millis(time: Duration) -> u64 {
    u64::try_from(time.as_millis()).unwrap_or(u64::MAX)
}

/// The files as the writer keeps them.
struct File {
    root: PathBuf,
    /// Answer lines without an outcome, or with one that the owner has not
    /// read, by their mark: a new file begins
    /// with them, so none is lost when the oldest file goes.
    open: BTreeMap<String, Value>,
    loaded: Loaded,
}

impl File {
    fn open(root: PathBuf) -> Self {
        let mut file = Self {
            root,
            open: BTreeMap::new(),
            loaded: Loaded::default(),
        };
        for name in [OLD_FILE, FILE] {
            for line in read_lines(&file.root.join(name)) {
                file.take(&line);
                if let (Some("card"), Some(repeat), Some(at)) = (
                    line["kind"].as_str(),
                    line["repeat"].as_str(),
                    line["at_ms"].as_u64(),
                ) {
                    file.loaded.repeats.push((repeat.to_owned(), at));
                }
            }
        }
        file
    }

    /// Keeps track of which answers have an end.
    fn take(&mut self, line: &Value) {
        let Some(answer_id) = line["answer_id"].as_str() else {
            return;
        };
        match line["kind"].as_str() {
            Some("answer") => {
                self.loaded.own.insert(answer_id.to_owned());
                self.open.insert(answer_id.to_owned(), line.clone());
            }
            Some("unsent") => {
                self.open.insert(answer_id.to_owned(), line.clone());
            }
            // Delivered is not the end: it can still turn out to have had no
            // effect, and the owner is told then.
            Some("outcome") if line["state"] == State::Received.word() => {
                if let Some(answer) = self.open.get_mut(answer_id) {
                    answer["received"] = true.into();
                }
            }
            Some("outcome") if line["noted"] == true => {
                if let Some(answer) = self.open.get_mut(answer_id) {
                    answer["untold"] = line["state"].clone();
                }
            }
            Some("outcome" | "told") => {
                self.open.remove(answer_id);
            }
            _ => {}
        }
    }

    fn loaded(&mut self) -> Loaded {
        let mut loaded = std::mem::take(&mut self.loaded);
        let mut open = self.open.values().collect::<Vec<_>>();
        // Those nobody took first, then the newest: there can be as many as
        // one ledger holds.
        let untold = open.extract_if(.., |line| line["untold"].is_string());
        loaded.untold = untold.filter_map(untold_of).collect();
        open.sort_by_key(|line| {
            let age = u64::MAX - line["at_ms"].as_u64().unwrap_or_default();
            (line["received"] == true, age)
        });
        open.truncate(MAX_UNFINISHED);
        loaded.unfinished = open.into_iter().filter_map(unfinished).collect();
        loaded
    }

    fn write(&mut self, queue: &Receiver<Order>) {
        for order in queue {
            let (line, done) = match order {
                Order::Line(line) => (line, None),
                Order::Commit(line, done) => (line, Some(done)),
            };
            let written = self
                .append(&line, done.is_some())
                .inspect_err(|error| tracing::warn!(%error, "answer deck record"))
                .is_ok();
            if let Some(done) = done {
                let _ = done.try_send(written);
            }
        }
    }

    fn append(&mut self, line: &Value, sync: bool) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.root)?;
        let path = self.root.join(FILE);
        let mut bytes = format!("{line}\n");
        let size = std::fs::metadata(&path).map_or(0, |file| file.len());
        if size > 0 && size + bytes.len() as u64 > MAX_FILE {
            std::fs::rename(&path, self.root.join(OLD_FILE))?;
            let open = self.open.values().map(|line| format!("{line}\n"));
            bytes = open.collect::<String>() + &bytes;
        }
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)?;
        file.write_all(bytes.as_bytes())?;
        if sync {
            file.sync_data()?;
        }
        self.take(line);
        Ok(())
    }
}

fn untold_of(line: &Value) -> Option<Untold> {
    let text = |name: &str| line[name].as_str().map(str::to_owned);
    Some(Untold {
        host: text("host")?,
        answer_id: text("answer_id")?,
        unseen: line["untold"] == State::Unseen.word(),
    })
}

fn unfinished(line: &Value) -> Option<Unfinished> {
    let text = |name: &str| line[name].as_str().map(str::to_owned);
    Some(Unfinished {
        answer_id: text("answer_id")?,
        drawn: Drawn {
            host: text("host")?,
            // No connection of this run is numbered 0.
            boot: super::ledger::Boot {
                core: text("core")?,
                link: 0,
            },
            slot: u8::try_from(line["slot"].as_u64()?).ok()?,
            version: line["version"].as_u64()?,
            id: text("id")?,
            digest: text("digest")?,
        },
        choice: text("choice")?,
        received: line["received"] == true,
    })
}

/// The last `MAX_FILE` bytes, line by line; a cut or damaged line is left
/// out.
fn read_lines(path: &Path) -> Vec<Value> {
    let Ok(mut file) = std::fs::File::open(path) else {
        return Vec::new();
    };
    // A new file can begin with the open answers of the one before.
    let limit = 2 * MAX_FILE;
    let length = file.metadata().map_or(0, |file| file.len());
    let from = length.saturating_sub(limit);
    if file.seek(std::io::SeekFrom::Start(from)).is_err() {
        return Vec::new();
    }
    std::io::BufReader::new(file.take(limit))
        .split(b'\n')
        .map_while(Result::ok)
        .filter_map(|line| serde_json::from_slice(&line).ok())
        .collect()
}

#[cfg(test)]
#[path = "journal_tests.rs"]
mod tests;
