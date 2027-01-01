//! Which terminal showed a session whose record the agent kept. A record does not
//! say that. The same folder at the same time proves nothing, for two agents can
//! share both; what they say does: a terminal has shown the sentences of its session
//! at the moments at which the record has them, and some show the session's id.

use super::{
    Joined,
    history::History,
    naming,
    night::Read,
    session::{FactKind, Session},
    words,
};
use crate::{extract::Line, model::Moment};
use std::collections::HashMap;

/// Sentences of one session that are looked for.
const MAX_SENTENCES: usize = 2_000;
/// Letters by which a sentence is looked up, and by which it is known.
const START: usize = 8;
const ENOUGH: usize = 40;
/// A message is drawn while it is written, and what a person types stands there
/// before it is sent. After a gap in the recording everything comes late.
const NEAR_MS: u64 = 3 * 60_000;

/// What the records say, to be looked for in the lines of every terminal.
pub(super) struct Sentences<'a> {
    sessions: &'a [Session],
    /// By their first letters: the session, and the sentence in it.
    by_start: HashMap<String, Vec<(usize, usize)>>,
    /// Of each session: when it was said, and its letters.
    all: Vec<Vec<(Moment, String)>>,
}

/// What one terminal showed of them.
#[derive(Debug, Clone, Default)]
pub(super) struct Heard {
    /// Sessions, each with its sentences that stood here.
    shown: HashMap<usize, Vec<usize>>,
    /// Sessions whose id stood here.
    ids: Vec<usize>,
}

impl<'a> Sentences<'a> {
    pub fn of(sessions: &'a [Session]) -> Self {
        let mut by_start: HashMap<String, Vec<(usize, usize)>> = HashMap::new();
        let mut all = Vec::with_capacity(sessions.len());
        for (index, session) in sessions.iter().enumerate() {
            let mut own: Vec<(Moment, String)> = Vec::new();
            for fact in session.facts.iter().rev() {
                let (FactKind::Prompt { text } | FactKind::Said { text }) = &fact.kind else {
                    continue;
                };
                let first = text.lines().map(letters).find(|line| !line.is_empty());
                let Some(first) =
                    first.filter(|_| own.len() < MAX_SENTENCES && !is_helper(session))
                else {
                    continue;
                };
                let Some(start) = start(&first) else { continue };
                let places = by_start.entry(start).or_default();
                places.push((index, own.len()));
                own.push((fact.place.at, first));
            }
            all.push(own);
        }
        Self {
            sessions,
            by_start,
            all,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.by_start.is_empty()
    }

    /// Looks for them in one line.
    pub fn hear(&self, line: &Line, heard: &mut Heard) {
        let row = letters(words::bare(&line.text));
        if let Some(start) = start(&row)
            && let Some(places) = self.by_start.get(&start)
        {
            for (session, sentence) in places {
                let (at, said) = &self.all[*session][*sentence];
                let near = line.place.at.0.abs_diff(at.0) <= NEAR_MS;
                let same = row.starts_with(said.as_str()) || said.starts_with(&row);
                if near && same {
                    let shown = heard.shown.entry(*session).or_default();
                    if !shown.contains(sentence) {
                        shown.push(*sentence);
                    }
                }
            }
        }
        // Claude Code says it when it is left: `claude --resume ID`.
        if line.text.contains("resume") {
            for (index, session) in self.sessions.iter().enumerate() {
                let id = id(session);
                if id.is_some_and(|id| line.text.contains(id)) && !heard.ids.contains(&index) {
                    heard.ids.push(index);
                }
            }
        }
    }

    /// How many sentences of a session this terminal could have shown.
    fn possible(&self, session: usize, read: &Read) -> usize {
        let said = self.all[session].iter();
        said.filter(|(at, _)| read.was_recorded(*at)).count()
    }
}

/// The agent's id of a session. What is no long id stands anywhere.
fn id(session: &Session) -> Option<&str> {
    let id = session.record.labels.get("thread")?;
    (id.len() >= 16).then_some(id)
}

fn is_helper(session: &Session) -> bool {
    session
        .record
        .labels
        .get("kind")
        .is_some_and(|kind| kind == "sub_agent")
}

/// The first letters of a text, without the signs that one of both may leave out.
fn letters(text: &str) -> String {
    let all = text.chars().filter(|c| !c.is_whitespace());
    let signs = |c: &char| {
        words::is_frame(*c) || words::is_unsafe(*c) || matches!(c, '*' | '`' | '#' | '_' | '…')
    };
    all.filter(|c| !signs(c)).take(ENOUGH).collect()
}

fn start(letters: &str) -> Option<String> {
    let (end, last) = letters.char_indices().nth(START - 1)?;
    Some(letters[..end + last.len_utf8()].to_owned())
}

/// Whether a program in this terminal was started with an id.
fn is_started_with(history: &History, id: &str) -> bool {
    let programs = history
        .programs
        .iter()
        .filter_map(|one| one.program.as_deref());
    let programs = programs.chain(history.standing.foreground.as_deref());
    let words = programs.flat_map(|program| &program.argv);
    words
        .chain(&history.known.record.argv)
        .any(|word| word.contains(id))
}

/// Finds the terminal of every session. Returns what was joined, and for every
/// terminal its sessions.
pub(super) fn join(sentences: &Sentences<'_>, all: &[Read]) -> (Vec<Joined>, Vec<Vec<usize>>) {
    let mut joined = Vec::new();
    let mut own: Vec<Vec<usize>> = vec![Vec::new(); all.len()];
    let count = |number: usize| u32::try_from(number).unwrap_or(u32::MAX);
    for (index, session) in sentences.sessions.iter().enumerate() {
        let (Some(first), Some(last)) = (session.facts.first(), session.facts.last()) else {
            continue;
        };
        if is_helper(session) {
            continue;
        }
        let asked = session.facts.iter().find_map(|fact| match &fact.kind {
            FactKind::Prompt { text } => Some(letters(text)),
            _ => None,
        });
        let mut best: Option<(usize, usize, usize, bool)> = None;
        let mut tie = false;
        for (at, read) in all.iter().enumerate() {
            let mut shown = read.heard.shown.get(&index).map_or(0, Vec::len);
            let mut of = sentences.possible(index, read).max(shown);
            let argv = &read.history.known.record.argv;
            if naming::is_batch(argv) {
                // Its task stands in its command line, and it prints its last words.
                let asked = asked
                    .as_ref()
                    .filter(|asked| asked.chars().count() >= START);
                let given =
                    asked.is_some_and(|asked| argv.iter().any(|word| letters(word) == *asked));
                shown += usize::from(given);
                of = 2;
            }
            let named = read.heard.ids.contains(&index)
                || id(session).is_some_and(|id| is_started_with(&read.history, id));
            // One sentence can stand anywhere, half of them cannot.
            let same_folder = read.history.known.record.cwd == session.record.cwd;
            let by_words = shown * 2 >= of && (shown > 1 || shown == 1 && same_folder);
            if !(by_words || named && (shown > 0 || of == 0)) {
                continue;
            }
            let (before, was_named) =
                best.map_or((0, false), |(_, shown, _, named)| (shown, named));
            if best.is_none() || (named, shown) > (was_named, before) {
                best = Some((at, shown, of, named));
                tie = false;
            } else if (named, shown) == (was_named, before) {
                tie = true;
            }
        }
        let best = best.filter(|_| !tie);
        if let Some((at, ..)) = best {
            own[at].push(index);
            // Its helpers run inside of it.
            own[at].extend(helpers(sentences.sessions, session));
        }
        let (_, shown, of, by_id) = best.unwrap_or((0, 0, sentences.all[index].len(), false));
        joined.push(Joined {
            record: session.uid,
            folder: words::passage(&session.record.cwd),
            from: first.place.at,
            to: last.place.at,
            uid: best.map(|(at, ..)| all[at].history.uid()),
            by_id,
            shown: count(shown),
            of: count(of),
        });
    }
    (joined, own)
}

fn helpers<'a>(sessions: &'a [Session], of: &'a Session) -> impl Iterator<Item = usize> + 'a {
    let is_its = move |one: &Session| {
        is_helper(one)
            && one.record.origin == of.record.origin
            && one.record.parent.as_ref() == Some(&of.record.address)
    };
    let all = sessions.iter().enumerate();
    all.filter(move |(_, one)| is_its(one))
        .map(|(index, _)| index)
}

#[cfg(test)]
#[path = "join_tests.rs"]
mod tests;
