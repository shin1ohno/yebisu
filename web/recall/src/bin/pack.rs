//! Makes a page's night.bin out of recordings that `yebisu-recorder export`
//! wrote, one folder per terminal:
//!
//! ```text
//! pack OUT.bin [--from MS] [--to MS] [--host NAME] [--offset MINUTES]
//!      [--without TERMINAL]... [--lines FILE] [--report FILE] FOLDER...
//! ```
//!
//! The report is made of the recordings alone. What the agents' own records and Git
//! know of the night only its host can tell: `--report` takes the JSON that
//! `yebisu-recorder report --json` printed there, of the same terminals.
//!
//! Prints the report as text. The recordings are not encrypted in the file:
//! whoever opens the page can read all of them. FILE gets every line of text
//! that is in them, to be read before the page is shown to anybody.

use std::{
    error::Error,
    fs,
    path::{Path, PathBuf},
    process::ExitCode,
    sync::Arc,
};
use yebisu_recall::{
    Result,
    extract::{Extractor, Line},
    index::Builder,
    model::{Entry, Event, Moment, Place, Record, TerminalUid},
    replay::{Loaded, Player},
    report::{self, FullReport, Known, plain},
    segment::Segment,
};
use yebisu_recall_web::bundle::{Head, Part, Shown, write};

/// One terminal's recording, unpacked.
struct Tape {
    known: Known,
    segments: Vec<Arc<Segment>>,
    files: Vec<Vec<u8>>,
    lines: Vec<Line>,
}

struct Night {
    tapes: Vec<Tape>,
    player: Option<(TerminalUid, Player<Loaded>)>,
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("pack: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> std::result::Result<(), Box<dyn Error>> {
    let (mut from, mut to, mut host, mut offset) = (None, None, String::new(), 0);
    let (mut without, mut read_first, mut told) = (Vec::new(), None, None);
    let mut paths = Vec::new();
    let mut arguments = std::env::args().skip(1);
    while let Some(argument) = arguments.next() {
        let mut value = || arguments.next().ok_or("a value is missing");
        match argument.as_str() {
            "--from" => from = Some(Moment(value()?.parse()?)),
            "--to" => to = Some(Moment(value()?.parse()?)),
            "--host" => host = value()?,
            "--without" => without.push(value()?),
            "--lines" => read_first = Some(value()?),
            "--report" => told = Some(fs::read(value()?)?),
            "--offset" => offset = value()?.parse()?,
            _ => paths.push(PathBuf::from(argument)),
        }
    }
    let [out, folders @ ..] = paths.as_slice() else {
        return Err("usage: pack OUT.bin [--from MS] [--to MS] [--host NAME] FOLDER...".into());
    };
    let told = told.map(|json| serde_json::from_slice::<FullReport>(&json)).transpose()?;
    let (from, to) = match &told {
        Some(told) => (Some(told.from), Some(told.to)),
        None => (from, to),
    };
    let mut tapes = folders
        .iter()
        .map(|folder| read(folder, &host))
        .collect::<std::result::Result<Vec<_>, _>>()?;
    tapes.retain(|tape| {
        let name = tape.known.record.name.as_ref();
        !tape.segments.is_empty() && !name.is_some_and(|name| without.contains(name))
    });
    tapes.sort_by_key(|tape| tape.known.record.created);
    let ends = tapes.iter().flat_map(|tape| {
        let heads = tape.segments.iter().map(|segment| segment.head());
        heads.flat_map(|head| [head.first.at, head.last.at])
    });
    let ends: Vec<Moment> = ends.collect();
    let from = from.or(ends.iter().min().copied()).ok_or("nothing recorded")?;
    let to = to.or(ends.iter().max().copied()).ok_or("nothing recorded")?;

    // What ended before the night is not on the page at all.
    for tape in &mut tapes {
        let old = tape.segments.partition_point(|segment| segment.head().last.at < from);
        tape.segments.drain(..old);
        tape.files.drain(..old);
        let start = tape.segments.first().map_or(to, |segment| segment.head().first.at);
        tape.lines.retain(|line| start <= line.place.at);
    }
    tapes.retain(|tape| !tape.segments.is_empty());

    let mut night = Night { tapes, player: None };
    let mut report = match told {
        Some(told) => of_these(told, &night)?,
        None => report::full(&mut night, from, to)?,
    };
    name_only(&mut report);
    print!("{}", plain::render(&report, offset));

    if let Some(path) = read_first {
        let lines = night.tapes.iter().flat_map(|tape| {
            let name = tape.known.record.name.as_deref().unwrap_or_default();
            tape.lines.iter().map(move |line| format!("{name}\t{}\n", line.text))
        });
        fs::write(path, lines.collect::<String>())?;
    }

    let mut parts = Vec::new();
    let mut part = |bytes: &[u8]| {
        let at = parts.len() as u64;
        parts.extend_from_slice(bytes);
        Part(at, bytes.len() as u64)
    };
    let mut terminals = Vec::new();
    let (mut index, mut files) = (Builder::new()?, Vec::new());
    for tape in &night.tapes {
        let Known { uid, record, .. } = &tape.known;
        terminals.push(Shown {
            uid: *uid,
            name: record.name.clone().unwrap_or_else(|| record.address.clone()),
            program: record.argv.first().map_or_else(String::new, |program| {
                program.rsplit('/').next().unwrap_or_default().to_owned()
            }),
            segments: tape.files.iter().map(|file| part(file)).collect(),
        });
        let origin = record.origin;
        for (at, line) in tape.lines.iter().enumerate() {
            index.push(origin, line)?;
            // Lines that belong together stay in one file.
            if index.is_full() && !line.joins_next && at + 1 < tape.lines.len() {
                files.push(std::mem::replace(&mut index, Builder::new()?).finish()?);
            }
        }
    }
    if !index.is_empty() {
        files.push(index.finish()?);
    }
    let text = files.iter().map(|file| part(file)).collect();
    let count: usize = night.tapes.iter().map(|tape| tape.lines.len()).sum();
    let file = write(&Head { report, terminals, text }, &parts)?;
    fs::write(out, &file)?;
    eprintln!("{} terminals, {count} lines, {} bytes", night.tapes.len(), file.len());
    Ok(())
}

/// A host's report, if each terminal that it tells of is on the page: nobody meant to
/// show what another one did.
fn of_these(told: FullReport, night: &Night) -> std::result::Result<FullReport, Box<dyn Error>> {
    let rows = told.rows.iter().map(|row| (row.uid, row.terminal.as_str()));
    let lanes = told.lanes.iter().map(|lane| (lane.uid, lane.terminal.as_str()));
    let waits = told.beside.answered.iter().map(|one| (one.uid, "a wait"));
    let all = rows.chain(lanes).chain(waits);
    let mut others: Vec<&str> =
        all.filter(|(uid, _)| night.tape(*uid).is_none()).map(|(_, name)| name).collect();
    others.sort_unstable();
    others.dedup();
    if others.is_empty() {
        return Ok(told);
    }
    Err(format!("the report tells of terminals without a folder: {}", others.join(", ")).into())
}

/// The text below names folders by their last part, and who reads it before the page is
/// shown has to have seen all that is in the file.
fn name_only(report: &mut FullReport) {
    let beside = &mut report.beside;
    let repositories = beside.repositories.iter_mut().map(|one| &mut one.folder);
    let records = beside.records.iter_mut().map(|one| &mut one.folder);
    for folder in repositories.chain(records) {
        if let Some((_, name)) = folder.trim_end_matches('/').rsplit_once('/') {
            *folder = name.to_owned();
        }
    }
}

fn read(folder: &Path, host: &str) -> std::result::Result<Tape, Box<dyn Error>> {
    let mut paths: Vec<(u32, PathBuf)> = Vec::new();
    for file in fs::read_dir(folder)? {
        let path = file?.path();
        let number = path.file_stem().and_then(|name| name.to_str()?.parse().ok());
        if let Some(number) = number.filter(|_| path.extension().is_some_and(|end| end == "seg")) {
            paths.push((number, path));
        }
    }
    paths.sort();
    let mut tape = Tape {
        known: Known { uid: TerminalUid([0; 16]), record: Record::default(), host: host.to_owned() },
        segments: Vec::new(),
        files: Vec::new(),
        lines: Vec::new(),
    };
    let mut extractor: Option<Extractor> = None;
    let mut last = Moment::default();
    for (_, path) in paths {
        let file = fs::read(&path)?;
        let segment = Segment::decode(&file)?;
        tape.known.uid = segment.head().uid;
        let extractor = extractor.get_or_insert_with(|| Extractor::new(tape.known.uid));
        for entry in segment.entries() {
            let Some(entry) = entry?.known() else { continue };
            if let Event::Record(record) = &entry.event {
                tape.known.record = (**record).clone();
            }
            last = entry.at;
            extractor.feed(&entry, &mut |line| tape.lines.push(line));
        }
        tape.segments.push(Arc::new(segment));
        tape.files.push(file);
    }
    if let Some(mut extractor) = extractor {
        extractor.flush(last, &mut |line| tape.lines.push(line));
    }
    Ok(tape)
}

impl Night {
    fn tape(&self, uid: TerminalUid) -> Option<&Tape> {
        self.tapes.iter().find(|tape| tape.known.uid == uid)
    }
}

impl report::Source for Night {
    fn terminals(&mut self) -> Vec<Known> {
        self.tapes.iter().map(|tape| tape.known.clone()).collect()
    }

    fn entries(
        &mut self,
        uid: TerminalUid,
        from: Moment,
        to: Moment,
        each: &mut dyn FnMut(&Entry),
    ) -> Result<()> {
        for segment in self.tape(uid).iter().flat_map(|tape| &tape.segments) {
            let head = segment.head();
            if head.last.at < from || to < head.first.at {
                continue;
            }
            for entry in segment.entries() {
                if let Some(entry) = entry?.known().filter(|entry| from <= entry.at && entry.at <= to) {
                    each(&entry);
                }
            }
        }
        Ok(())
    }

    fn lines(&mut self, uid: TerminalUid, from: Moment, to: Moment) -> Result<Vec<Line>> {
        let lines = self.tape(uid).map(|tape| tape.lines.as_slice()).unwrap_or_default();
        let inside = lines.iter().filter(|line| from <= line.place.at && line.place.at <= to);
        Ok(inside.cloned().collect())
    }

    fn screen(&mut self, place: Place) -> Option<Vec<String>> {
        if self.player.as_ref().is_none_or(|(held, _)| *held != place.uid) {
            let segments = self.tape(place.uid)?.segments.clone();
            self.player = Some((place.uid, Player::new(Loaded::new(segments)).ok()?));
        }
        let (_, player): &mut (TerminalUid, Player<Loaded>) = self.player.as_mut()?;
        player.seek_place(place).then(|| player.screen().text())
    }
}

