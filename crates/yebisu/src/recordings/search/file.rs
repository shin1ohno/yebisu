//! Text that can be searched and read: an index file of the host, or a segment
//! that no index file here covers yet, whose lines are read out of it.
use crate::{
    Result,
    recordings::store::{catalog::Card, paged::Paged},
};
use std::{
    cmp::Reverse,
    ops::{ControlFlow, Range},
};
use yebisu_recall::{
    extract::{Extractor, Line},
    index::{self, Found, Hit, IndexFile, Limits, Rank},
    model::{Entry, Moment, Origin, TerminalUid},
    normal,
    segment::Segment,
};

/// Bytes of the longest query.
const MAX_QUERY: usize = 1000;
/// Bytes of a hit's text before the match, and in all, as index files give it.
const BEFORE: usize = 160;
const SHOWN: usize = 640;

/// What is looked for.
#[derive(Clone, Debug)]
pub(crate) struct Query {
    /// As it was typed.
    typed: String,
    folded: String,
    /// The same for index files.
    pub(crate) index: index::Query,
}

impl Query {
    /// `None` when nothing that counts was typed.
    pub(crate) fn new(typed: &str) -> Option<Self> {
        let typed = &typed[..typed.floor_char_boundary(MAX_QUERY)];
        let index = index::Query::new(typed)?;
        let mut folded = String::new();
        normal::fold(typed, &mut folded);
        (!folded.is_empty()).then(|| Self {
            typed: typed.to_owned(),
            folded,
            index,
        })
    }
}

/// One file of text. Several threads use it at once.
pub(crate) enum Text {
    Index(Box<IndexFile<Paged>>),
    Lines(Lines),
}

impl Text {
    /// Gives the lines of one terminal that were first shown from `from` to `to`
    /// to `take`, in their order; none when it is not in here.
    pub(crate) fn each_line(
        &self,
        uid: TerminalUid,
        from: Moment,
        to: Moment,
        take: &mut dyn FnMut(Line),
    ) -> Result<()> {
        match self {
            Self::Index(file) => Ok(file.lines(uid, from, to, |line| {
                take(line);
                ControlFlow::Continue(())
            })?),
            Self::Lines(file) => {
                let mine = file
                    .lines
                    .iter()
                    .filter(|line| line.place.uid == uid && (from..=to).contains(&line.place.at));
                mine.cloned().for_each(take);
                Ok(())
            }
        }
    }

    pub(crate) fn lines(&self, uid: TerminalUid, from: Moment, to: Moment) -> Result<Vec<Line>> {
        let mut lines = Vec::new();
        self.each_line(uid, from, to, &mut |line| lines.push(line))?;
        Ok(lines)
    }

    /// How many lines of a terminal are in here, about.
    pub(crate) fn line_count(&self, uid: TerminalUid) -> u64 {
        match self {
            Self::Index(file) => {
                let streams = file.streams().iter();
                let mine = streams.filter(|stream| stream.uid == uid);
                mine.map(|stream| stream.lines).sum()
            }
            Self::Lines(file) => file.lines.len() as u64,
        }
    }

    /// Bytes it takes in memory.
    pub(crate) fn weight(&self) -> usize {
        match self {
            Self::Index(file) => file.resident(),
            Self::Lines(file) => file.weight(),
        }
    }
}

/// The lines of one segment.
pub(crate) struct Lines {
    /// The file's number, as a rank has it.
    volume: u64,
    uid: TerminalUid,
    origin: Origin,
    lines: Vec<Line>,
    /// All lines folded, one behind the other, and where each one starts.
    folded: String,
    starts: Vec<usize>,
}

impl Lines {
    /// `follows` says that the segment before this one is searched as well: then
    /// what still stood on the screen at the start is in there.
    pub(crate) fn of(segment: &Segment, follows: bool) -> Self {
        let head = segment.head();
        let first = head.keys.first().map(|key| key.seq);
        let mut found = Vec::new();
        let mut keep = |line: Line| {
            if !(follows && Some(line.place.seq) == first) {
                found.push(line);
            }
        };
        let mut extractor = Extractor::new(head.uid);
        for entry in segment.entries().map_while(yebisu_recall::Result::ok) {
            let (at, seq) = (entry.at, entry.seq);
            if let Some(event) = entry.event {
                extractor.feed(&Entry { at, seq, event }, &mut keep);
            }
        }
        extractor.flush(head.last.at, &mut keep);
        Self::from(head.uid, Card::of(segment).origin, found)
    }

    pub(crate) fn numbered(self, volume: u64) -> Self {
        Self { volume, ..self }
    }

    fn from(uid: TerminalUid, origin: Origin, lines: Vec<Line>) -> Self {
        let mut folded = String::new();
        let mut starts = Vec::with_capacity(lines.len() + 1);
        for line in &lines {
            starts.push(folded.len());
            normal::fold(&line.text, &mut folded);
        }
        starts.push(folded.len());
        Self {
            volume: 0,
            uid,
            origin,
            lines,
            folded,
            starts,
        }
    }

    /// The lines that a match at `at` in the folded text touches, unless it runs
    /// across lines that do not belong together.
    fn touched(&self, at: &Range<usize>) -> Option<Range<usize>> {
        // Of lines that fold to nothing at the same place, the last one.
        let first = self.starts.partition_point(|start| *start <= at.start) - 1;
        let last = self.starts.partition_point(|start| *start < at.end) - 1;
        let before = self.lines.get(first..last)?;
        let whole = before.iter().all(|line| line.joins_next);
        whole.then_some(first..last + 1)
    }

    /// Where the words are in a line: the first place that is all in the line,
    /// else the first that runs into it from the lines before.
    fn place(&self, line: usize, words: &str) -> Option<Range<usize>> {
        let (start, end) = (*self.starts.get(line)?, *self.starts.get(line + 1)?);
        if let Some(at) = self.folded[start..end].find(words) {
            return Some(start + at..start + at + words.len());
        }
        let mut from = (start + 1).saturating_sub(words.len());
        loop {
            from = self.folded.ceil_char_boundary(from);
            let at = from + self.folded.get(from..end)?.find(words)?;
            if at >= start {
                return None;
            }
            if self.touched(&(at..at + words.len())).is_some() {
                return Some(at..at + words.len());
            }
            from = at + 1;
        }
    }

    /// The best hits within `limits`; not complete when `cancel` ended it.
    pub(crate) fn search(
        &self,
        query: &Query,
        limits: &Limits,
        cancel: &dyn Fn() -> bool,
    ) -> Found {
        let words = query.folded.as_str();
        let mut ranked = Vec::new();
        let (mut from, mut looked, mut complete) = (0, 0_usize, true);
        while let Some(at) = self.folded[from..].find(words) {
            if looked.is_multiple_of(AT_ONCE) && cancel() {
                complete = false;
                break;
            }
            looked += 1;
            // One line is one hit: the line that the words end in.
            let end = from + at + words.len();
            let line = self.starts.partition_point(|start| *start < end) - 1;
            if let Some(at) = self.place(line, words)
                && let Some(lines) = self.touched(&at)
                && let Some(rank) = self.rank(&lines, query)
            {
                ranked.push((rank, lines, at));
            }
            // The next one ends behind this line.
            let next = self.starts.get(line + 1).copied().unwrap_or(end);
            from = self.folded.ceil_char_boundary(next + 1 - words.len());
        }
        ranked.retain(|(rank, ..)| limits.below.is_none_or(|below| *rank < below));
        ranked.sort_unstable_by_key(|(rank, ..)| Reverse(*rank));
        let best = ranked.iter().take(limits.hits);
        let hits: Vec<Hit> = best
            .filter_map(|(rank, lines, at)| self.hit(*rank, lines, at))
            .collect();
        Found {
            more: (ranked.len() - hits.len()) as u64,
            exact: true,
            complete,
            hits,
        }
    }

    fn rank(&self, lines: &Range<usize>, query: &Query) -> Option<Rank> {
        let place = self.lines.get(lines.clone())?.iter();
        let place = place.map(|line| line.place).max()?;
        let agrees = !query.index.has_signs() || {
            let own = self.lines.get(lines.clone())?.iter();
            let own: Vec<&str> = own.map(|line| line.text.as_str()).collect();
            normal::signs_agree(&own.join("\n"), &query.typed)
        };
        Some(Rank {
            agrees,
            at: place.at,
            uid: self.uid,
            file: self.volume,
            line: lines.end as u64 - 1,
            seq: place.seq,
        })
    }

    fn hit(&self, rank: Rank, lines: &Range<usize>, at: &Range<usize>) -> Option<Hit> {
        let own = self.lines.get(lines.clone())?;
        let until = own.iter().map(|line| line.until).min()?;
        let texts: Vec<&str> = own.iter().map(|line| line.text.as_str()).collect();
        let whole = texts.join("\n");
        let start = at.start - self.starts.get(lines.start)?;
        let found = normal::normalize(&whole).source(start..start + at.len())?;
        let from = whole.floor_char_boundary(found.start.saturating_sub(BEFORE));
        let to = whole.floor_char_boundary(from.saturating_add(SHOWN));
        Some(Hit {
            rank,
            origin: self.origin,
            until: until.max(rank.at),
            text: whole.get(from..to)?.to_owned(),
            found: found.start - from..found.end.min(to) - from,
            cut: (from > 0, to < whole.len()),
        })
    }

    #[cfg(test)]
    pub(crate) fn uid(&self) -> TerminalUid {
        self.uid
    }

    fn weight(&self) -> usize {
        let texts: usize = self.lines.iter().map(|line| line.text.capacity()).sum();
        texts + self.folded.capacity() + self.lines.len() * (size_of::<Line>() + 16)
    }
}

/// Lines found between two looks at `cancel`.
const AT_ONCE: usize = 256;

#[cfg(test)]
#[path = "file_tests.rs"]
mod tests;
