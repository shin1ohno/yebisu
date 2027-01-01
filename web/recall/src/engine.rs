//! The night that is open: one player for the terminal being watched, and the
//! text of all of them.

use crate::{
    bundle::{self, Head},
    cells,
    text::{self, Inside, Mark},
};
use serde::{Deserialize, Serialize};
use std::{ops::Range, sync::Arc};
use yebisu_recall::{
    Error, Result,
    index::{Hunt, IndexFile, Limits, Query},
    model::{Moment, TerminalUid},
    replay::{Known, Player, Source},
    report::{Report, plain},
    segment::{self, Segment},
};

/// Unpacked segments kept for one terminal: the one being played and its
/// neighbours while the thumb moves over the border.
const KEPT: usize = 3;
const MAX_HITS: usize = 1000;

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum Ask {
    Night,
    Seek {
        uid: TerminalUid,
        at: Moment,
        seq: Option<u64>,
    },
    Advance {
        to: Moment,
    },
    Activity {
        uid: TerminalUid,
        buckets: usize,
    },
    Event {
        way: Way,
    },
    Locate {
        words: String,
    },
    Search {
        words: String,
        limit: usize,
    },
}

#[derive(Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Way {
    Before,
    After,
}

#[derive(Serialize)]
struct Shown<'a> {
    at: Moment,
    #[serde(skip_serializing_if = "Option::is_none")]
    span: Option<(Moment, Moment)>,
    next: Option<Moment>,
    changed: bool,
    texts: &'a [String],
    /// Why the picture is not what the terminal showed.
    damage: Option<&'static str>,
}

#[derive(Serialize)]
struct Found {
    hits: Vec<text::Shown>,
    /// Hits that are not listed; an estimate unless `counted`.
    more: u64,
    counted: bool,
}

/// One terminal's segments, inside the night's bytes.
struct Tape {
    bytes: Arc<[u8]>,
    parts: Vec<Range<usize>>,
    heads: Vec<segment::Head>,
    kept: Vec<(usize, Arc<Segment>)>,
}

impl Tape {
    fn open(bytes: &Arc<[u8]>, parts: Vec<Range<usize>>) -> Result<Self> {
        let heads = parts
            .iter()
            .map(|part| segment::read_head(&bytes[part.clone()]).map(|(head, _)| head))
            .collect::<Result<_>>()?;
        Ok(Self {
            bytes: bytes.clone(),
            parts,
            heads,
            kept: Vec::new(),
        })
    }
}

impl Source for Tape {
    fn heads(&self) -> &[segment::Head] {
        &self.heads
    }

    fn segment(&mut self, index: usize) -> Result<Arc<Segment>> {
        if let Some(at) = self.kept.iter().position(|(held, _)| *held == index) {
            let held = self.kept.remove(at);
            let segment = held.1.clone();
            self.kept.push(held);
            return Ok(segment);
        }
        let part = self.parts.get(index).ok_or(Error::Truncated("night file"))?;
        let segment = Arc::new(Segment::decode(&self.bytes[part.clone()])?);
        if self.kept.len() >= KEPT {
            self.kept.remove(0);
        }
        self.kept.push((index, segment.clone()));
        Ok(segment)
    }
}

pub struct Engine {
    bytes: Arc<[u8]>,
    start: usize,
    head: Head,
    playing: Option<(TerminalUid, Player<Tape>)>,
    text: Vec<IndexFile<Inside>>,
    cells: Vec<u32>,
    texts: Vec<String>,
}

impl Engine {
    pub fn open(bytes: Arc<[u8]>) -> Result<Self> {
        let (head, start) = bundle::open(&bytes)?;
        for part in head.terminals.iter().flat_map(|one| &one.segments) {
            bundle::place(*part, start, bytes.len())?;
        }
        let text = head
            .text
            .iter()
            .map(|part| {
                let part = bundle::place(*part, start, bytes.len())?;
                IndexFile::open(Inside::new(&bytes, part))
            })
            .collect::<Result<_>>()?;
        Ok(Self {
            bytes,
            start,
            head,
            playing: None,
            text,
            cells: Vec::new(),
            texts: Vec::new(),
        })
    }

    pub fn call(&mut self, request: &[u8]) -> Vec<u8> {
        let answer = serde_json::from_slice(request)
            .map_err(|_| Error::Invalid("request"))
            .and_then(|ask| self.answer(ask));
        answer.unwrap_or_else(|error| {
            serde_json::json!({ "error": error.to_string() })
                .to_string()
                .into_bytes()
        })
    }

    pub fn cells(&self) -> &[u32] {
        &self.cells
    }

    fn answer(&mut self, ask: Ask) -> Result<Vec<u8>> {
        match ask {
            Ask::Night => {
                let Head { report, terminals, .. } = &self.head;
                let tests = failing_tests(report);
                json(&serde_json::json!({ "report": report, "terminals": terminals, "tests": tests }))
            }
            Ask::Seek { uid, at, seq } => {
                let player = self.player(uid)?;
                match seq {
                    Some(seq) => {
                        player.seek_place(text::place(uid, at, seq));
                    }
                    None => player.seek(at),
                }
                self.draw();
                self.shown(true, true)
            }
            Ask::Advance { to } => {
                let changed = self.current()?.advance(to).changed;
                if changed {
                    self.draw();
                }
                self.shown(changed, false)
            }
            Ask::Activity { uid, buckets } => {
                let player = self.player(uid)?;
                let parts = player.activity(buckets.clamp(1, 4096));
                let values: Vec<(u64, bool)> = parts
                    .iter()
                    .map(|part| (part.bytes, part.known >= Known::Gap))
                    .collect();
                json(&values)
            }
            Ask::Event { way } => {
                let at = self.event(way)?;
                json(&serde_json::json!({ "at": at }))
            }
            Ask::Locate { words } => {
                let marks: Vec<Mark> = text::locate(self.current()?.screen(), &words);
                json(&marks)
            }
            Ask::Search { words, limit } => json(&self.search(&words, limit.min(MAX_HITS))?),
        }
    }

    fn player(&mut self, uid: TerminalUid) -> Result<&mut Player<Tape>> {
        if self.playing.as_ref().is_none_or(|(held, _)| *held != uid) {
            let one = self.head.terminals.iter().find(|one| one.uid == uid);
            let one = one.ok_or(Error::Invalid("terminal"))?;
            let parts = one
                .segments
                .iter()
                .map(|part| bundle::place(*part, self.start, self.bytes.len()))
                .collect::<Result<_>>()?;
            let mut player = Player::new(Tape::open(&self.bytes, parts)?)?;
            // A gap is told by a later segment, so all are read once.
            while player.survey_next() {}
            self.playing = Some((uid, player));
        }
        self.current()
    }

    fn current(&mut self) -> Result<&mut Player<Tape>> {
        let playing = self.playing.as_mut();
        Ok(&mut playing.ok_or(Error::Invalid("terminal"))?.1)
    }

    fn draw(&mut self) {
        if let Some((_, player)) = &self.playing {
            cells::write(&player.screen().frame(), &mut self.cells, &mut self.texts);
        }
    }

    fn shown(&mut self, changed: bool, spanned: bool) -> Result<Vec<u8>> {
        let player = self.current()?;
        let span = player.span();
        let next = player.next_change();
        let damage = if player.damage().is_some() {
            Some("unreadable")
        } else {
            match player.gap() {
                Some(_) => Some("gap"),
                None if player.gaps_known() => None,
                None => Some("unread"),
            }
        };
        let at = player.now();
        json(&Shown {
            at,
            span: spanned.then_some((span.from, span.to)),
            next,
            changed,
            texts: if changed { &self.texts } else { &[] },
            damage,
        })
    }

    /// The nearest change in this direction with stillness before it: where a
    /// person would look next.
    fn event(&mut self, way: Way) -> Result<Option<Moment>> {
        let player = self.current()?;
        let now = player.now();
        let mut stops: Vec<Moment> = player.idle(2000).iter().map(|quiet| quiet.to).collect();
        stops.extend(player.gaps().map(|gap| gap.to));
        stops.push(player.span().from);
        stops.push(player.span().to);
        Ok(match way {
            Way::Before => stops.into_iter().filter(|at| *at < now).max(),
            Way::After => stops.into_iter().filter(|at| *at > now).min(),
        })
    }

    /// Newest first. A browser gives the page one thread, so the files are
    /// searched one after the other.
    fn search(&self, words: &str, limit: usize) -> Result<Found> {
        let Some(query) = Query::new(words) else {
            return Ok(Found { hits: Vec::new(), more: 0, counted: true });
        };
        let files = self.text.iter().zip(0..).map(|(file, id)| file.extent(id));
        let mut hunt = Hunt::new(query, files, &Limits::new(limit));
        while let Some(task) = hunt.next_task() {
            let file = usize::try_from(task.file()).ok().and_then(|id| self.text.get(id));
            hunt.done(task.run(file.ok_or(Error::Invalid("index file"))?)?);
        }
        let (more, counted) = hunt.more();
        let hits = hunt.hits().iter().map(text::Shown::from).collect();
        Ok(Found { hits, more, counted })
    }
}

fn json(answer: &impl Serialize) -> Result<Vec<u8>> {
    serde_json::to_vec(answer).map_err(|_| Error::Invalid("answer"))
}

/// Whose tests fail at the end, as the plain report lists them: what counts as that is
/// decided there.
fn failing_tests(report: &Report) -> Option<String> {
    let text = plain::render(report, 0);
    let mut lines = text.lines().take_while(|line| !line.is_empty());
    lines.find_map(|line| Some(line.strip_prefix("Tests that fail at the end: ")?.to_owned()))
}
