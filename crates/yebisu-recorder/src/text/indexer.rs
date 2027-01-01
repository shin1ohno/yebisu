//! Closed segments into small index files.

use super::{
    cache,
    lines::{Lines, stands_until},
    slim,
};
use crate::{
    Error, Result,
    store::{Closed, Cover, TextFile, TextSink, Texts},
};
use std::collections::HashMap;
use yebisu_recall::{
    index::{Builder, rewrite},
    model::{Event, Moment, Origin, Record, TerminalUid},
    segment::Segment,
};

/// Unsealed blocks that are kept while a file is rewritten.
const CACHE: usize = 4 << 20;

/// Makes an index file of every closed segment.
#[derive(Default)]
pub struct Indexer {
    /// The last segment of each terminal that is in a file, and until when its
    /// screen was taken to stand still; `None` until the files were asked.
    last: Option<HashMap<TerminalUid, (u32, Option<Moment>)>>,
}

impl Indexer {
    fn last(
        &mut self,
        texts: &Texts<'_>,
    ) -> Result<&mut HashMap<TerminalUid, (u32, Option<Moment>)>> {
        Ok(match self.last.take() {
            Some(last) => self.last.insert(last),
            None => self.last.insert(last_covered(&texts.list()?)),
        })
    }
}

/// The last segment of each terminal that is in one of the files.
pub(super) fn last_covered(
    infos: &[crate::store::TextInfo],
) -> HashMap<TerminalUid, (u32, Option<Moment>)> {
    let mut last: HashMap<TerminalUid, (u32, Option<Moment>)> = HashMap::new();
    for cover in infos.iter().flat_map(|info| &info.covers) {
        let Some((_, index)) = cover.segments else {
            continue;
        };
        let known = last.entry(cover.uid).or_insert((index, cover.until));
        if known.0 <= index {
            *known = (index, cover.until);
        }
    }
    last
}

impl TextSink for Indexer {
    fn closed(&mut self, closed: &Closed<'_>, texts: &Texts<'_>) -> Result<()> {
        let head = closed.segment.head();
        let (uid, index) = (head.uid, head.index);
        let known = self.last(texts)?.get(&uid).copied();
        let until = known.and_then(|(last, until)| until.filter(|_| last + 1 == index));
        let mut lines = Lines::from(uid, index, until, |before| {
            match texts.segment(uid, before) {
                Err(Error::Recall(_)) => Ok(None),
                read => read,
            }
        })?;

        let origin = origin(closed.segment);
        let mut builder = Builder::new()?;
        let mut span = (head.first.at.max(first_key(closed.segment)), head.last.at);
        let mut pushed = Ok(());
        let mut push = |line: yebisu_recall::extract::Line| {
            span = (span.0.min(line.place.at), span.1.max(line.place.at));
            if pushed.is_ok() {
                pushed = builder.push(origin, &line);
            }
        };
        lines.read(closed.segment, &mut push);
        let until = closed.is_last.then(|| stands_until(closed.segment));
        lines.close(until, &mut push);
        pushed?;

        let cover = Cover {
            segments: Some((index, index)),
            until,
            record: lines.record.as_ref().map(slim).map(Box::new),
            ..Cover::new(uid)
        };
        let content = builder.finish()?;
        match texts.put(span, vec![cover], &content, Vec::new()) {
            // It was forgotten just now, and nothing of it is wanted any more.
            Err(Error::NoSuchTerminal) => return Ok(()),
            put => put.map(drop)?,
        }
        let last = self.last(texts)?.entry(uid).or_insert((index, until));
        if last.0 <= index {
            *last = (index, until);
        }
        Ok(())
    }

    fn without(&mut self, uids: &[TerminalUid], file: TextFile) -> Result<Option<Vec<u8>>> {
        let (_, index) = file.index(&cache(CACHE))?;
        Ok(rewrite(&[index], |stream| !uids.contains(&stream.uid))?)
    }
}

fn first_key(segment: &Segment) -> Moment {
    segment
        .head()
        .keys
        .first()
        .map(|key| key.at)
        .unwrap_or_default()
}

fn origin(segment: &Segment) -> Origin {
    let record = segment.entries().next().and_then(Result::ok);
    match record.and_then(|entry| entry.event) {
        Some(Event::Record(record)) => {
            let Record { origin, .. } = *record;
            origin
        }
        _ => Origin::default(),
    }
}
