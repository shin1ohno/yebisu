//! Questions about what is stored. Only here a terminal's content is printed,
//! because somebody asked for it.

use super::{clock, complain, print, root, say};
use crate::{
    Error, Result,
    control::{self, Progress},
    night::Night,
    store::reader::Reader,
    text::search::{self, Found},
};
use serde::Serialize;
use std::{collections::HashMap, thread, time::Duration};
use yebisu_recall::{
    index::Hit,
    model::{Gap, Moment, Origin, Record, TerminalUid},
    report::plain,
};

fn night() -> Result<Night> {
    Night::open(Reader::new(root()?), control::now())
}

pub fn report(from: Moment, to: Moment, json: bool) -> Result<()> {
    let (report, _) = night()?.report(from, to)?;
    say(&match json {
        true => print::json(&report)?,
        false => plain::render(&report, clock::offset(from)),
    });
    Ok(())
}

/// A line that has the words, as JSON.
#[derive(Serialize)]
struct Line<'a> {
    uid: TerminalUid,
    at: Moment,
    seq: u64,
    until: Moment,
    text: &'a str,
    /// The bytes of `text` that matched.
    from: usize,
    to: usize,
    origin: Origin,
    /// Whether it opens as a replay, and not only as text.
    replays: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<&'a str>,
}

pub fn search(words: &str, limit: usize, json: bool) -> Result<()> {
    let mut reader = Reader::new(root()?);
    let Some(found) = search::search(&mut reader, words, limit, control::now())? else {
        complain("nothing in these words can be searched for");
        return Ok(());
    };
    let names = names(&reader, &found)?;
    for hit in &found.hits {
        let place = hit.place();
        let name = names.get(&place.uid).map(String::as_str);
        say(&match json {
            true => print::json(&Line {
                uid: place.uid,
                at: place.at,
                seq: place.seq,
                until: hit.until,
                text: &hit.text,
                from: hit.found.start,
                to: hit.found.end,
                origin: hit.origin,
                replays: found.replays(hit),
                name,
            })?,
            false => print::hit(hit, name.unwrap_or_default()),
        });
    }
    let (more, counted) = found.more;
    if more > 0 {
        let about = if counted { "" } else { "about " };
        complain(&format!("{about}{more} more lines have them"));
    }
    if found.unread > 0 {
        complain(&format!(
            "{} files do not read, and there may be more in them; see: yebisu-recorder verify",
            found.unread
        ));
    }
    Ok(())
}

/// What the terminals of these hits are called.
fn names(reader: &Reader, found: &Found) -> Result<HashMap<TerminalUid, String>> {
    let mut names = HashMap::new();
    let mut wanted: Vec<TerminalUid> = found.hits.iter().map(|hit: &Hit| hit.rank.uid).collect();
    wanted.sort_unstable();
    wanted.dedup();
    for info in reader.texts()? {
        for cover in info.covers {
            if let Some(record) = cover.record
                && wanted.binary_search(&cover.uid).is_ok()
            {
                names.insert(cover.uid, name(&record));
            }
        }
    }
    for uid in wanted {
        if !names.contains_key(&uid)
            && let Some(terminal) = reader.terminal(uid)?
        {
            names.insert(uid, name(&terminal.meta.record));
        }
    }
    Ok(names)
}

fn name(record: &Record) -> String {
    let named = record.name.clone();
    named.unwrap_or_else(|| format!("{}:{}", record.session, record.address))
}

/// False when nothing is kept of that place. Where no screen is left, or there never
/// was one, it is the text.
pub fn screen(terminal: &str, at: Moment, seq: Option<u64>) -> Result<bool> {
    let reader = Reader::new(root()?);
    let uid = reader.find(terminal)?;
    let mut night = Night::open(reader, control::now())?;
    let rows = match night.screen_at(uid, at, seq)? {
        Some(rows) => rows,
        None => search::text_at(&Reader::new(root()?), uid, at, seq)?,
    };
    if rows.is_empty() {
        complain("the recording has no such place");
        return Ok(false);
    }
    rows.iter().for_each(|row| say(row));
    Ok(true)
}

/// A terminal, or a session record, as JSON.
#[derive(Serialize)]
struct Terminal {
    uid: TerminalUid,
    record: Record,
    first: Moment,
    last: Moment,
    segments: usize,
    gaps: Vec<Gap>,
    /// `recording`, `paused`, `ended`, `lost`, or `text` when no replay is left.
    state: &'static str,
}

pub fn terminals(from: Option<Moment>, to: Option<Moment>, json: bool) -> Result<()> {
    let (from, to) = (from.unwrap_or_default(), to.unwrap_or(Moment(u64::MAX)));
    let mut night = night()?;
    for terminal in listed(&mut night, from, to)? {
        say(&match json {
            true => print::json(&terminal)?,
            false => format!(
                "{}  {:<9}  {}  {}  {}",
                terminal.uid,
                terminal.state,
                print::time(terminal.first),
                print::time(terminal.last),
                print::plain(&name(&terminal.record)),
            ),
        });
    }
    Ok(())
}

fn listed(night: &mut Night, from: Moment, to: Moment) -> Result<Vec<Terminal>> {
    let known: Vec<(TerminalUid, Record, &'static str, Moment)> = night
        .recorded()
        .map(|one| {
            let state = match (one.meta.ended, one.meta.lost, one.meta.paused) {
                (true, _, _) => "ended",
                (_, true, _) => "lost",
                (_, _, Some(_)) => "paused",
                _ => "recording",
            };
            (one.uid, one.meta.record.clone(), state, one.meta.first)
        })
        .collect();
    let mut found = Vec::new();
    for (uid, record, state, first) in known {
        let (first, last, segments) = night.span(uid)?.unwrap_or((first, first, 0));
        if first > to || last < from {
            continue;
        }
        let gaps = night.gaps(uid, from, to)?;
        found.push(Terminal {
            uid,
            record,
            first,
            last,
            segments,
            gaps,
            state,
        });
    }
    // Text outlives the recording it is from, and session records are text alone.
    let mut texts: HashMap<TerminalUid, Terminal> = HashMap::new();
    for info in night.texts() {
        for cover in &info.covers {
            let is_known = || found.iter().any(|one| one.uid == cover.uid);
            let Some(record) = cover.record.as_deref() else {
                continue;
            };
            if info.from > to || info.to < from || is_known() {
                continue;
            }
            let one = texts.entry(cover.uid).or_insert_with(|| Terminal {
                uid: cover.uid,
                record: record.clone(),
                first: info.from.max(record.created),
                last: info.to,
                segments: 0,
                gaps: Vec::new(),
                state: "text",
            });
            one.record.clone_from(record);
            one.last = one.last.max(info.to);
        }
    }
    found.extend(texts.into_values());
    found.sort_by_key(|one| (one.first, one.uid));
    Ok(found)
}

/// How often a running recorder is asked how far it is.
const LOOK: Duration = Duration::from_secs(1);

pub fn import(dry_run: bool) -> Result<()> {
    if dry_run {
        let found = super::background::count_records(&root()?)?;
        say(&print::import(&found, true));
        return Ok(());
    }
    let mut reader = Reader::new(root()?);
    if !control::ask_to_import(reader.root().path())? {
        let found = super::background::import_alone(root()?)?;
        say(&print::import(&found, false));
        return Ok(());
    }
    say("the recorder takes them in now");
    loop {
        thread::sleep(LOOK);
        let status = control::ask_status(&mut reader)?;
        if !status.health.recording {
            return Err(Error::refused("the recorder ended before it was done"));
        }
        let progress: Progress = status.import;
        if !progress.is_running {
            say(&print::import(&progress, false));
            return match progress.problem {
                Some(why) => Err(Error::refused(why)),
                None => Ok(()),
            };
        }
    }
}
