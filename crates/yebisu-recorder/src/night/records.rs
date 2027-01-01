//! The session records of a night, for the report: read anew from the files of the
//! agents, for the import may be hours behind and a session goes on.

use super::git::each;
use crate::{
    config::Exclude,
    import::{self, FactKind, Mask, Recent, Roots},
    text::records::{is_wanted, session},
};
use std::sync::atomic::AtomicBool;
use yebisu_recall::{
    extract::Line,
    model::{HostId, Moment, Record, TerminalUid},
    report::session::{Fact, Session},
};

/// Bytes of the facts of one record. An agent that says more in a night loses what
/// it said first.
const MOST: usize = 4 << 20;

pub(super) struct Wanted<'a> {
    pub host: HostId,
    pub roots: &'a Roots,
    pub exclude: &'a Exclude,
    pub mask: &'a (dyn Mask + Sync),
    pub is_forgotten: &'a (dyn Fn(TerminalUid) -> bool + Sync),
    pub times: (Moment, Moment),
    pub gone: &'a AtomicBool,
}

/// The sessions of the night, and how many places could not be looked at.
pub(super) fn sessions(wanted: &Wanted<'_>) -> import::Result<(Vec<Session>, u64)> {
    let (from, to) = wanted.times;
    let recent = Recent::open(wanted.host, wanted.roots, from, to)?;
    let files: Vec<usize> = (0..recent.len()).collect();
    let read = each(&files, wanted.gone, |at| {
        let mut listener = Listener {
            host: wanted.host,
            exclude: wanted.exclude,
            is_forgotten: wanted.is_forgotten,
            session: None,
            folder: None,
            bytes: 0,
        };
        recent.read(*at, wanted.mask, &mut listener);
        let mut session = listener
            .session
            .filter(|session| !session.facts.is_empty())?;
        session.facts.sort_by_key(|fact| fact.place.at);
        Some(session)
    });
    let sessions = read.into_iter().filter_map(|(_, session)| session);
    Ok((sessions.collect(), recent.unseen))
}

/// Keeps the facts of one record.
struct Listener<'a> {
    host: HostId,
    exclude: &'a Exclude,
    is_forgotten: &'a (dyn Fn(TerminalUid) -> bool + Sync),
    session: Option<Session>,
    /// Where the agent works from here on.
    folder: Option<String>,
    bytes: usize,
}

impl import::Sink for Listener<'_> {
    fn wants(&mut self, record: &Record, directory: Option<&str>) -> bool {
        // Who forgets a session forgets what its helpers did.
        let above = record.parent.as_deref();
        let above = above.map(|above| session(self.host, record.origin, above));
        let wanted =
            is_wanted(self.exclude, record, directory) && !above.is_some_and(self.is_forgotten);
        if wanted {
            self.folder = directory.map(str::to_owned);
        }
        wanted
    }

    fn begin(&mut self, uid: TerminalUid, record: &Record, _: u64) {
        self.session = (!(self.is_forgotten)(uid)).then(|| Session {
            uid,
            record: record.clone(),
            facts: Vec::new(),
        });
    }

    fn record(&mut self, _: TerminalUid, record: &Record) {
        if let Some(session) = &mut self.session {
            session.record = record.clone();
        }
    }

    fn line(&mut self, _: import::Voice, _: Line) {}

    fn fact(&mut self, fact: Fact) {
        let Some(session) = &mut self.session else {
            return;
        };
        if let Some(to) = self.folder.take() {
            session.facts.push(Fact {
                place: fact.place,
                kind: FactKind::Moved { to },
            });
        }
        self.bytes += size(&fact.kind);
        session.facts.push(fact);
        if self.bytes > MOST {
            session.facts.drain(..session.facts.len() / 2);
            self.bytes = session.facts.iter().map(|fact| size(&fact.kind)).sum();
        }
    }

    fn forget(&mut self, _: TerminalUid) {}

    fn takes_lines(&self) -> bool {
        false
    }

    fn keep(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn size(kind: &FactKind) -> usize {
    let text = match kind {
        FactKind::Said { text } | FactKind::Prompt { text } => text.len(),
        FactKind::Command { text, output, .. } => {
            text.len() + output.iter().map(String::len).sum::<usize>()
        }
        _ => 0,
    };
    size_of::<Fact>() + text
}

#[cfg(test)]
#[path = "records_tests.rs"]
mod tests;
