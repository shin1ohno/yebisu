//! History from the first evening: the session records Claude Code and Codex
//! keep on this host become text and facts, masked, with their moments.
//!
//! Records are only read. Nothing is written below the agents' directories and
//! the lock of the owner's session search is never taken: that service ships
//! whatever it finds there, and gives up a run when its lock is held.
//!
//! - `find`: the record files, opened without following links;
//! - `twins`: two files of one thread;
//! - `lines`, `proof`: whole lines, and whether a file is still the one read
//!   before;
//! - `cursor`: how far each file was read;
//! - `reader`, `around`: one file in one pass, and what others say about it;
//! - `claude`, `codex`, `tool`: what one line says;
//! - `text`: freed of colours, masked, in lines;
//! - `facts`: commands, commits, questions and turns for the night report;
//! - `recent`: the facts of one night alone, read anew when a report is made.

mod around;
mod carry;
mod claude;
mod clock;
mod codex;
mod cursor;
mod error;
mod facts;
mod find;
mod inherit;
mod json;
mod lines;
mod out;
mod proof;
mod reader;
mod recent;
mod text;
mod tool;
mod twins;
mod work;

pub use error::{Error, Result};
pub use facts::{Fact, FactKind, Outcome, PullAct, Question, TurnEnd};
pub use recent::Recent;

use around::Around;
use carry::MAX_TITLE;
use cursor::{Cursor, Rest, State};
use error::io;
use facts::Patterns;
use find::{Found, Mark, Root, Walk};
use json::{Raw, field, small};
use lines::{Lines, Next};
use out::Out;
use proof::Position;
use reader::{Done, Reader};
use serde::{Deserialize, Serialize};
use std::{
    cmp::Reverse,
    collections::HashMap,
    os::unix::fs::MetadataExt,
    path::{Component, Path, PathBuf},
};
use twins::Twins;
use work::{Work, is_quiet, now};
use yebisu_recall::{
    extract::Line,
    model::{HostId, Moment, Place, Record, TerminalUid},
};

/// Input after which the cursors are saved, so that a crash repeats little.
const BATCH: u64 = 32 << 20;
const BATCH_FILES: usize = 64;
const DAY: u64 = 86_400_000;

/// Replaces every secret in a text. Texts have at most 900 KiB, end at a line's
/// end where they can, and hold a private key block whole.
pub trait Mask {
    fn mask(&self, text: &str) -> String;
}

/// Who a line is from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Voice {
    /// The person; in a sub-agent's record, the agent that started it.
    Human,
    Assistant,
    /// A command, a file path, a description, an edit.
    ToolInput,
    ToolOutput,
    /// The program itself: limits, errors, background tasks that ended.
    Notice,
}

/// Receives what is imported, in the order of the record.
///
/// The lines and facts of one line of a record share a place; its `seq` is the
/// byte offset of that line in the file.
pub trait Sink {
    /// Whether what happened in this directory is wanted. It is asked before
    /// anything of a record is told, for the directory the record began in, or
    /// for each one its session worked in when it is a tool's output; then for
    /// every directory the record moves to. A record that is not wanted from the
    /// start is left unread and asked about again when it changes; of any other
    /// the lines from a directory that is not wanted are left out.
    ///
    /// `None` when nobody can tell where it was. A receiver that has directories
    /// to leave out must refuse that too.
    fn wants(&mut self, _record: &Record, _directory: Option<&str>) -> bool {
        true
    }

    /// Lines and facts of `uid` from byte `from` on follow. Whatever the
    /// receiver has of it from there on is void: after a crash the same bytes
    /// come again, and a file that was replaced starts at 0.
    fn begin(&mut self, uid: TerminalUid, record: &Record, from: u64);

    /// The title or another property of the record changed.
    fn record(&mut self, uid: TerminalUid, record: &Record);

    fn line(&mut self, voice: Voice, line: Line);

    fn fact(&mut self, fact: Fact);

    /// Every line of this record is void; its identity changed with its file.
    fn forget(&mut self, uid: TerminalUid);

    /// Whether it takes lines. Who wants only the facts has them much sooner: most
    /// of a record is output that no fact is about.
    fn takes_lines(&self) -> bool {
        true
    }

    /// Whether it takes other facts than those on what could not be read.
    fn takes_facts(&self) -> bool {
        true
    }

    /// Makes everything so far durable. The cursors move only after this.
    fn keep(&mut self) -> std::io::Result<()>;
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Agent {
    #[default]
    Claude,
    Codex,
}

impl Agent {
    fn name(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
        }
    }

    /// What `TerminalUid::new` gets as the source.
    fn source(self) -> &'static str {
        match self {
            Self::Claude => "claude_record",
            Self::Codex => "codex_record",
        }
    }
}

/// Where the agents keep their records.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Roots {
    /// `~/.claude/projects`.
    pub claude: PathBuf,
    /// `$CODEX_HOME`, or `~/.codex`.
    pub codex: PathBuf,
}

impl Roots {
    pub fn of_home(home: &Path, codex_home: Option<PathBuf>) -> Self {
        Self {
            claude: home.join(".claude/projects"),
            codex: codex_home.unwrap_or_else(|| home.join(".codex")),
        }
    }

    /// Those of whoever runs this.
    pub fn here() -> Self {
        let codex = std::env::var_os("CODEX_HOME").map(PathBuf::from);
        let codex = codex.filter(|path| path.is_absolute());
        Self::of_home(&crate::store::root::home(), codex)
    }
}

/// How much one pass does, and how gently.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pace {
    /// Stop after about this many bytes of input.
    pub bytes: u64,
    /// Seconds of rest for each second of work. See [`lower_priority`].
    pub rest: f32,
}

impl Default for Pace {
    fn default() -> Self {
        Self {
            bytes: 64 << 20,
            // Where the thread cannot step back, it pauses.
            rest: if cfg!(target_os = "linux") { 0.0 } else { 1.0 },
        }
    }
}

/// What one pass did.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pass {
    /// Record files there are, and those that were read from.
    pub files: u64,
    pub read: u64,
    /// Input bytes, before decompression for none and after it for `.zst`.
    pub bytes: u64,
    /// Lines of input.
    pub rows: u64,
    /// Lines given to the receiver, and their bytes.
    pub lines: u64,
    pub text: u64,
    pub facts: u64,
    /// Rows of which something could not be read, and rows above 16 MB. Each is
    /// a fact, too.
    pub damaged: u64,
    pub too_long: u64,
    /// Files that could not be opened or read to their end. Each is a fact in
    /// its record, once, and is counted here in every pass that tries again.
    pub unreadable: u64,
    /// Files, and rows of others, that the receiver did not want.
    pub unwanted: u64,
    /// Places where records may be that were not looked at: directories that
    /// cannot be read, links, names that are no text, more than eight levels.
    /// They are no facts, because no record is known; the journal needs this.
    pub unseen: u64,
    /// Records whose file was removed before it was read to its end.
    pub lost: u64,
    /// The pass stopped at its limit; call again at once.
    pub more: bool,
}

/// A file the receiver does not want, as it was when it was asked.
struct Refused {
    mark: Mark,
    /// The record above it, when nobody could say where this one is from: that
    /// one may say it later.
    above: Option<u64>,
}

/// Reads what is new in the session records of this host.
pub struct Importer {
    host: HostId,
    roots: Roots,
    state: State,
    patterns: Patterns,
    refused: HashMap<u64, Refused>,
    twins: Twins,
}

/// Lets everything else on the host go first. For the calling thread on Linux;
/// elsewhere the priority is the whole process's, so nothing changes and
/// [`Pace::rest`] does it.
pub fn lower_priority() {
    #[cfg(target_os = "linux")]
    // Refused only by a sandbox, and then the import is merely less polite.
    let _ = rustix::process::setpriority_process(None, 19);
}

impl Importer {
    /// `state` is a file of our own, made when it is missing. Only one importer
    /// can use it at a time.
    pub fn open(host: HostId, roots: Roots, state: &Path) -> Result<Self> {
        let state = &std::path::absolute(state).map_err(io("find the import state"))?;
        // All of `.claude` belongs to Claude Code, not only its projects.
        let claude = roots.claude.parent().unwrap_or(&roots.claude);
        for root in [claude, &roots.claude, &roots.codex] {
            if is_inside(state, root)? {
                return Err(Error::StateInside);
            }
        }
        Ok(Self {
            host,
            roots,
            state: State::open(state)?,
            patterns: Patterns::new()?,
            refused: HashMap::new(),
            twins: Twins::default(),
        })
    }

    /// The records that are known and still on disk.
    pub fn known(&self) -> usize {
        self.state.len()
    }

    /// Never reads this record again, and leaves nothing of it in the state,
    /// whether its file is there, was removed, or was never found. False when
    /// nothing was known of it. It is about one record: the sub-agents and the
    /// tool outputs of a session name it as their `parent`.
    pub fn forget(&mut self, uid: TerminalUid) -> Result<bool> {
        self.state.forget(uid)
    }

    /// Reads what changed, the newest sessions first.
    pub fn pass(&mut self, mask: &dyn Mask, sink: &mut dyn Sink, pace: Pace) -> Result<Pass> {
        let mut pass = Pass::default();
        let mut work = Work::new(pace);
        let mut roots = Vec::new();
        let mut changed = Vec::new();
        for (agent, path) in [
            (Agent::Claude, self.roots.claude.clone()),
            (Agent::Codex, self.roots.codex.clone()),
        ] {
            match Root::open(&path, agent) {
                Ok(None) => {}
                Ok(Some(root)) => {
                    self.look(&root, agent, &mut pass, &mut changed, &mut work)?;
                    roots.push((agent, root));
                }
                // The other agent's records are none the worse for it.
                Err(_) => pass.unseen += 1,
            }
        }
        in_order(&mut changed);
        let names = codex_names(&roots, &changed, mask, &mut work);
        let mut moved = Vec::new();
        let mut first = HashMap::new();
        let mut saved = work.read();
        for mut found in changed {
            if work.is_spent() {
                pass.more = true;
                break;
            }
            let Some((_, root)) = roots.iter().find(|(agent, _)| *agent == found.agent) else {
                continue;
            };
            found.name(mask);
            let key = found.key();
            let mut out = Out {
                mask,
                sink,
                patterns: &self.patterns,
                root,
                pass: &mut pass,
                place: Place {
                    uid: TerminalUid([0; 16]),
                    at: Moment(0),
                    seq: 0,
                },
                // A copied file can have any date, also one before its lines.
                latest: found.mark.moment().max(now()).plus(DAY),
                known: None,
                spare: 0,
                left_out: false,
            };
            let mut reader = Reader {
                host: self.host,
                found: &found,
                cursor: self.state.get(key).cloned().unwrap_or_default(),
                name: names.get(&found.thread),
                only: None,
                around: Around {
                    state: Some(&self.state),
                    moved: &moved,
                    root,
                    first: &mut first,
                },
            };
            match reader.read(&mut out, &mut work) {
                Done::Read => {
                    let cursor = reader.cursor;
                    pass.read += 1;
                    moved.push((key, cursor));
                    self.refused.retain(|_, refused| refused.above != Some(key));
                }
                Done::Nothing => {}
                Done::Unwanted { blind } => {
                    let above = found.parent.as_ref().filter(|_| blind);
                    let refused = Refused {
                        mark: found.mark,
                        above: above.map(|id| find::key(found.agent, id)),
                    };
                    self.refused.insert(key, refused);
                }
                Done::Forgotten => self.state.bar(key)?,
            }
            if work.read() - saved >= BATCH || moved.len() >= BATCH_FILES {
                saved = work.read();
                self.save(sink, &mut moved)?;
            }
        }
        self.save(sink, &mut moved)?;
        pass.bytes = work.read();
        Ok(pass)
    }

    fn look(
        &mut self,
        root: &Root,
        agent: Agent,
        pass: &mut Pass,
        changed: &mut Vec<Found>,
        work: &mut Work,
    ) -> Result<()> {
        self.state.start_walk(agent);
        let mut threads = Vec::new();
        let walk = root.walk(&mut |found| {
            pass.files += 1;
            if agent == Agent::Codex {
                threads.push(found);
            } else {
                self.consider(found, changed);
            }
        });
        for found in self.twins.part(root, threads, work) {
            self.consider(found, changed);
        }
        let Walk {
            unseen, partial, ..
        } = walk;
        pass.unseen += unseen;
        pass.lost += self.state.end_walk(agent, partial)?;
        Ok(())
    }

    /// Whether there may be something new in a file.
    fn consider(&mut self, found: Found, changed: &mut Vec<Found>) {
        let key = found.key();
        self.state.saw(key);
        let is_known = match self.state.rest(key) {
            Some(Rest::Forgotten) => true,
            Some(Rest::Gone { size, .. }) => size == found.mark.size,
            None => {
                let cursor = self.state.get(key);
                cursor.is_some_and(|cursor| {
                    cursor.seen == found.mark && !(cursor.waiting && is_quiet(found.mark))
                }) || self
                    .refused
                    .get(&key)
                    .is_some_and(|refused| refused.mark == found.mark)
            }
        };
        if !is_known && found.mark.size > 0 {
            changed.push(found);
        }
    }

    fn save(&mut self, sink: &mut dyn Sink, moved: &mut Vec<(u64, Cursor)>) -> Result<()> {
        if moved.is_empty() {
            return Ok(());
        }
        sink.keep().map_err(Error::NotKept)?;
        self.state.save(std::mem::take(moved))
    }
}

/// The newest sessions first, and in each the session itself: the files beside
/// it ask it where it worked.
fn in_order(changed: &mut [Found]) {
    let session = |found: &Found| found.parent.clone().unwrap_or_else(|| found.id.clone());
    let mut newest: HashMap<String, i64> = HashMap::new();
    for found in changed.iter() {
        let last = newest.entry(session(found)).or_insert(i64::MIN);
        *last = found.mark.changed.max(*last);
    }
    changed.sort_by_cached_key(|found| {
        let session = session(found);
        let last = newest.get(&session).copied();
        let is_beside = found.parent.is_some();
        (
            Reverse(last),
            session,
            is_beside,
            Reverse(found.mark.changed),
        )
    });
}

/// Whether a file at `path` would be in the directory `root`, by whatever way
/// the path leads there. Parts of it may not exist yet.
fn is_inside(path: &Path, root: &Path) -> Result<bool> {
    let (above, path) = resolved(path)?;
    let (_, root) = resolved(root)?;
    if path.starts_with(&root) {
        return Ok(true);
    }
    // The same directory can have another spelling, where the case of letters
    // does not count, or be mounted twice.
    let Ok(root) = std::fs::metadata(&root) else {
        return Ok(false);
    };
    let is_root = |dir: &Path| {
        std::fs::metadata(dir).is_ok_and(|dir| (dir.dev(), dir.ino()) == (root.dev(), root.ino()))
    };
    Ok(above.ancestors().any(is_root))
}

/// The nearest directory above `path` that exists, and `path` itself, both
/// without links.
fn resolved(path: &Path) -> Result<(PathBuf, PathBuf)> {
    let path = std::path::absolute(path).map_err(io("find the import state"))?;
    for above in path.ancestors() {
        if let Ok(whole) = std::fs::canonicalize(above) {
            let missing = path.strip_prefix(above).unwrap_or(Path::new(""));
            if missing
                .components()
                .any(|part| part == Component::ParentDir)
            {
                return Err(Error::StatePath);
            }
            return Ok((whole.clone(), whole.join(missing)));
        }
    }
    Err(Error::StatePath)
}

/// The names people gave their Codex threads, for the threads that are read.
fn codex_names(
    roots: &[(Agent, Root)],
    changed: &[Found],
    mask: &dyn Mask,
    work: &mut Work,
) -> HashMap<String, String> {
    let mut names: HashMap<String, String> = changed
        .iter()
        .filter(|found| found.agent == Agent::Codex)
        .map(|found| (found.thread.clone(), String::new()))
        .collect();
    let root = roots.iter().find(|(agent, _)| *agent == Agent::Codex);
    let Some((_, root)) = root.filter(|_| !names.is_empty()) else {
        return names;
    };
    let Ok(Some((file, mark))) = root.open_file("session_index.jsonl") else {
        return names;
    };
    let start = Position::default();
    let Ok(Some(mut lines)) = Lines::open(file, mark, false, &start, false, work) else {
        return names;
    };
    // The names are a nicety: whatever is wrong with this file ends the search.
    while let Ok(Next::Line { bytes, .. }) = work.aside(|work| lines.next(work)) {
        let Ok(row) = std::str::from_utf8(bytes) else {
            continue;
        };
        let Ok(row) = serde_json::from_str::<&Raw>(row) else {
            continue;
        };
        let slot = small(field(row, "id")).and_then(|id| names.get_mut(&*id));
        if let (Some(slot), Some(name)) = (slot, small(field(row, "thread_name"))) {
            // The last one counts.
            *slot = text::clip(&mask.mask(&text::readable(&name)), MAX_TITLE);
        }
    }
    names
}

#[cfg(test)]
#[path = "import/owner_tests.rs"]
mod owner_tests;
#[cfg(test)]
#[path = "import/rules_tests.rs"]
mod rules_tests;
#[cfg(test)]
mod test_support;
#[cfg(test)]
#[path = "import/whole_tests.rs"]
mod tests;
#[cfg(test)]
#[path = "import/told_tests.rs"]
mod told_tests;
