//! What the terminals are called whose text an iPad is about to fetch. An imported
//! session record has no segment that would say it.

use crate::{
    Result,
    store::{TextInfo, reader::Reader},
};
use std::{cmp::Reverse, collections::HashMap};
use yebisu_recall::{
    index::Cache,
    model::{Record, TerminalUid},
    sync::{Called, Change, FileName, MAX_CALLED},
};

/// Bytes of the longest text in an answer: nobody reads more on a line.
const MAX_TEXT: usize = 200;
/// Bytes that the rest of an entry takes in an answer, at most.
const AROUND: usize = 240;
/// Blocks of an index file that are kept while its directory is read.
const CACHE: usize = 1 << 20;

/// The names for the index files among `changes`, the newest first.
pub(super) fn called(reader: &Reader, changes: &[Change]) -> Result<Vec<Called>> {
    let ids = changes.iter().filter_map(|change| match change {
        Change::Added(info) => match info.name {
            FileName::Index { id } => Some(id),
            FileName::Segment { .. } => None,
        },
        _ => None,
    });
    let cache = Cache::new(CACHE);
    let mut found: HashMap<TerminalUid, Called> = HashMap::new();
    for id in ids {
        // One that was put together with others meanwhile comes with the next list.
        let Ok((info, index)) = reader.text(id).and_then(|file| file.index(&cache)) else {
            continue;
        };
        let records = records(&info);
        for stream in index.streams() {
            let Some(record) = records.get(&stream.uid) else {
                continue;
            };
            let mut new = called_by(stream.uid, record);
            (new.from, new.to) = (stream.first, stream.last);
            if let Some(known) = found.get(&stream.uid) {
                let (from, to) = (new.from.min(known.from), new.to.max(known.to));
                if known.to > new.to {
                    new = known.clone();
                }
                (new.from, new.to) = (from, to);
            }
            found.insert(stream.uid, new);
        }
    }
    let mut found: Vec<Called> = found.into_values().collect();
    found.sort_unstable_by_key(|one| (Reverse(one.to), one.uid));
    let mut bytes = 0;
    let fitting = found.iter().take_while(|one| {
        // JSON writes a quote or a backslash in two bytes.
        let texts = [&one.name, &one.address, &one.program, &one.cwd];
        bytes += AROUND + texts.iter().map(|text| 2 * text.len()).sum::<usize>();
        bytes <= MAX_CALLED
    });
    let count = fitting.count();
    found.truncate(count);
    Ok(found)
}

fn records(info: &TextInfo) -> HashMap<TerminalUid, &Record> {
    let covers = info.covers.iter();
    covers
        .filter_map(|cover| Some((cover.uid, cover.record.as_deref()?)))
        .collect()
}

fn called_by(uid: TerminalUid, record: &Record) -> Called {
    let agent = record.labels.get("agent").map(String::as_str);
    let program = record.argv.first().map(String::as_str).or(agent);
    Called {
        uid,
        origin: record.origin,
        name: short(record.name.as_deref().unwrap_or_default()),
        address: short(&record.address),
        program: short(program.unwrap_or_default()),
        cwd: short(&record.cwd),
        from: record.created,
        to: record.created,
    }
}

/// The start of a text, on one line.
fn short(text: &str) -> String {
    let start = text[..text.floor_char_boundary(MAX_TEXT)].chars();
    let plain = start.map(|c| if c.is_control() { ' ' } else { c });
    plain.collect::<String>().trim().to_owned()
}
