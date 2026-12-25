//! Scores the extractor against an emulator that shares no code with it.
//!
//! `cargo run --release --example recall --features write -- MODULES RECORDING...`
//!
//! MODULES is a node_modules directory with @xterm/headless and
//! @xterm/addon-unicode11; recordings come from record.py. For each recording
//! the other emulator tells what was on the screen at random moments. Random
//! phrases of those screens are searched in the extracted lines as a person types
//! them, and the place of a random hit is opened again in the other emulator.
//! Then every text that stood for 100 ms is looked for, see [`every`].
//!
//! RECALL_SHOW=N prints N misses of each sort, RECALL_DUMP=DIR writes the lines.

mod capture;
mod every;
mod phrases;

use capture::{Capture, Oracle, Screen};
use every::{Every, every};
use phrases::{Dice, Kind, columns, panes, pick};
use std::{collections::BTreeMap, error::Error, ops::Range, path::Path, time::Instant};
use yebisu_recall::{
    extract::{Extractor, Line},
    model::{Entry, Event, Moment, TerminalUid},
    normal::fold,
    tap::{Nothing, Tap, row_text},
};

/// Moments asked per recording: half at random times, half at random states.
const MOMENTS: usize = 400;
/// Phrases of each kind and script per moment.
const PHRASES: usize = 2;

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    let modules = args.next().ok_or("usage: recall MODULES RECORDING...")?;
    let oracle = Oracle {
        script: concat!(env!("CARGO_MANIFEST_DIR"), "/examples/recall/oracle.mjs").to_owned(),
        modules,
    };
    let oracle = Oracle {
        script: std::env::var("RECALL_ORACLE").unwrap_or(oracle.script),
        ..oracle
    };
    let mut total = Score::default();
    for path in args {
        let score = score(Path::new(&path), &oracle)?;
        total.add(score);
    }
    println!("== all");
    total.print();
    Ok(())
}

/// Hits and tries.
type Rate = (usize, usize);

#[derive(Default)]
struct Score {
    found: BTreeMap<(Kind, &'static str), Rate>,
    every: Every,
    places: Rate,
    /// Hits on output that was never still, so no place can show it.
    ran_through: usize,
    raw: usize,
    text: usize,
    ideal: usize,
    raw_packed: usize,
    text_packed: usize,
    folded: usize,
    lines: usize,
    seconds: f64,
}

impl Score {
    fn add(&mut self, other: Self) {
        for (kind, (hits, tries)) in other.found {
            let rate = self.found.entry(kind).or_default();
            rate.0 += hits;
            rate.1 += tries;
        }
        self.every.add(other.every);
        self.places.0 += other.places.0;
        self.places.1 += other.places.1;
        self.ran_through += other.ran_through;
        self.raw += other.raw;
        self.text += other.text;
        self.ideal += other.ideal;
        self.raw_packed += other.raw_packed;
        self.text_packed += other.text_packed;
        self.folded += other.folded;
        self.lines += other.lines;
        self.seconds += other.seconds;
    }

    fn print(&self) {
        for ((kind, sample), rate) in &self.found {
            println!(
                "  {:<6} {sample:<6} {}",
                format!("{kind:?}"),
                percent(*rate)
            );
        }
        self.every.print();
        println!(
            "  places        {}, {} more ran through",
            percent(self.places),
            self.ran_through
        );
        println!(
            "  raw {} B ({} packed)  text {} B ({} packed, {} folded) in {} lines  distinct rows {} B  text/raw {:.4}  text/distinct {:.2}",
            self.raw,
            self.raw_packed,
            self.text,
            self.text_packed,
            self.folded,
            self.lines,
            self.ideal,
            self.text as f64 / self.raw.max(1) as f64,
            self.text as f64 / self.ideal.max(1) as f64
        );
        println!(
            "  {:.1} MB/s",
            self.raw as f64 / 1e6 / self.seconds.max(1e-9)
        );
    }
}

fn percent((hits, tries): Rate) -> String {
    format!(
        "{:.3}% ({} of {tries} missed)",
        100.0 * hits as f64 / tries.max(1) as f64,
        tries - hits
    )
}

fn packed(bytes: &[u8]) -> usize {
    #[cfg(feature = "write")]
    return zstd::bulk::compress(bytes, 9).map_or(0, |packed| packed.len());
    #[cfg(not(feature = "write"))]
    {
        let _ = bytes;
        0
    }
}

/// The folded text of all lines, joined as search joins them.
struct Book {
    text: String,
    starts: Vec<usize>,
    lines: Vec<Line>,
}

impl Book {
    fn new(lines: Vec<Line>) -> Self {
        let mut text = String::new();
        let mut starts = Vec::new();
        for line in &lines {
            starts.push(text.len());
            fold(&line.text, &mut text);
            if !line.joins_next {
                text.push('\n');
            }
        }
        Self {
            text,
            starts,
            lines,
        }
    }

    /// The lines that a stretch of the text runs across.
    fn lines(&self, found: Range<usize>) -> &[Line] {
        let line = |at: usize| self.starts.partition_point(|start| *start <= at);
        let first = line(found.start).saturating_sub(1);
        let last = line(found.end.saturating_sub(1));
        self.lines.get(first..last).unwrap_or(&[])
    }

    /// From when and until when a stretch of the text can be seen.
    fn span(&self, found: Range<usize>) -> (u64, u64) {
        let lines = self.lines(found);
        let from = lines.iter().map(|line| line.place.at.0).max();
        let until = lines.iter().map(|line| line.until.0).min();
        (from.unwrap_or(0), until.unwrap_or(0))
    }

    /// One of the hits, as the lines it runs across.
    fn find(&self, phrase: &str, dice: &mut Dice) -> Option<&[Line]> {
        let hits: Vec<usize> = memchr::memmem::find_iter(self.text.as_bytes(), phrase.as_bytes())
            .take(200)
            .collect();
        let at = *hits.get(dice.roll(hits.len()))?;
        Some(self.lines(at..at + phrase.len()))
    }
}

fn extract(entries: &[Entry]) -> Vec<Line> {
    let mut lines = Vec::new();
    let mut sink = |line| lines.push(line);
    let mut extractor = Extractor::new(TerminalUid([7; 16]));
    for entry in entries {
        extractor.feed(entry, &mut sink);
    }
    let end = entries.last().map_or(Moment(0), |entry| entry.at);
    extractor.flush(end, &mut sink);
    lines
}

fn folded(text: &str) -> String {
    let mut out = String::new();
    fold(text, &mut out);
    out
}

/// The folded words of a screen, of each pane if it has several, and of the
/// cells of tables.
fn words(screen: &Screen) -> String {
    let mut out = String::new();
    let whole = std::iter::once(screen.clone());
    for part in whole.chain(panes(screen)).chain(columns(screen)) {
        part.rows.iter().for_each(|row| fold(row.text(), &mut out));
        out.push('\n');
    }
    out
}

fn score(path: &Path, oracle: &Oracle) -> Result<Score, Box<dyn Error>> {
    let capture = Capture::read(path)?;
    let mut dice = Dice(0x5eed_0000_0000_0001 ^ capture.raw as u64);
    let mut score = Score {
        raw: capture.raw,
        raw_packed: packed(&capture.output),
        ..Score::default()
    };

    let start = Instant::now();
    let busy = cpu_seconds(start);
    let mut lines = Vec::new();
    let mut runs = 0;
    while runs == 0 || start.elapsed().as_millis() < 300 {
        lines = extract(&capture.entries);
        runs += 1;
    }
    score.seconds = (cpu_seconds(start) - busy) / f64::from(runs);
    let text: String = lines
        .iter()
        .map(|line| format!("{}\n", line.text))
        .collect();
    score.text = text.len();
    score.text_packed = packed(text.as_bytes());
    score.lines = lines.len();
    if let Ok(dir) = std::env::var("RECALL_DUMP") {
        let dump: String = lines
            .iter()
            .map(|line| {
                format!(
                    "{:>7}-{:<7} {}{}\n",
                    line.place.at.0,
                    line.until.0,
                    if line.joins_next { "v " } else { "  " },
                    line.text
                )
            })
            .collect();
        std::fs::write(format!("{dir}/{}.txt", capture.name), dump)?;
    }
    let book = Book::new(lines);
    score.folded = book.text.len();

    // Random times, and random states that stood long enough to be seen.
    let first = capture
        .entries
        .iter()
        .find(|entry| matches!(entry.event, Event::Output(_)))
        .map_or(0, |entry| entry.at.0);
    let span = (capture.end() - first) as usize;
    let mut moments: Vec<(u64, &'static str)> = (0..MOMENTS / 2)
        .map(|_| (first + dice.roll(span) as u64, "time"))
        .collect();
    let states: Vec<u64> = capture
        .entries
        .windows(2)
        .filter(|pair| pair[1].at.0 >= pair[0].at.0 + 10)
        .map(|pair| pair[0].at.0)
        .collect();
    moments.extend(
        (0..MOMENTS / 2).filter_map(|_| Some((*states.get(dice.roll(states.len()))?, "state"))),
    );
    moments.sort_unstable();
    let asked: Vec<u64> = moments.iter().map(|(moment, _)| *moment).collect();
    let mut screens = oracle.ask(path, &asked, &[], 100)?;
    if let Some(at) = screens.iter().position(|screen| screen.moment.is_none()) {
        score.ideal = distinct(&screens.swap_remove(at));
    }
    screens.sort_by_key(|screen| screen.moment);

    let mut opened: Vec<(u64, String, String)> = Vec::new();
    let mut missed: Vec<(u64, Kind, String)> = Vec::new();
    let told = capture
        .told
        .iter()
        .filter_map(|screen| Some(((screen.moment?, "core"), screen)));
    for ((moment, sample), screen) in moments.iter().copied().zip(&screens).chain(told) {
        let panes = panes(screen);
        for kind in [Kind::Line, Kind::Line, Kind::Across, Kind::Wrap, Kind::Next] {
            for japanese in [true, false] {
                for _ in 0..PHRASES {
                    let screen = match kind {
                        Kind::Across if panes.len() < 2 => continue,
                        Kind::Across => screen,
                        _ => &panes[dice.roll(panes.len())],
                    };
                    let Some(phrase) = pick(screen, kind, japanese, &mut dice) else {
                        continue;
                    };
                    let query = folded(&phrase);
                    if query.chars().count() < 3 {
                        continue;
                    }
                    let rate = score.found.entry((kind, sample)).or_default();
                    rate.1 += 1;
                    match book.find(&query, &mut dice) {
                        Some(hit) => {
                            rate.0 += 1;
                            // Output that ran through between two reads was never still.
                            let still = hit.iter().all(|line| line.until > line.place.at);
                            score.ran_through += usize::from(!still);
                            let place = hit.iter().map(|line| line.place).max().filter(|_| still);
                            let lines = hit.iter().map(|line| line.text.trim()).collect::<Vec<_>>();
                            opened
                                .extend(place.map(|place| (place.seq, query, lines.join(" // "))));
                        }
                        None => missed.push((moment, kind, phrase)),
                    }
                }
            }
        }
    }

    let mut records: Vec<u64> = opened.iter().map(|(record, ..)| *record).collect();
    records.sort_unstable();
    records.dedup();
    let screens: BTreeMap<u64, String> = oracle
        .ask(path, &[], &records, 0)?
        .iter()
        .filter_map(|screen| Some((screen.record?, words(screen))))
        .collect();
    let show: usize = std::env::var("RECALL_SHOW").map_or(Ok(0), |show| show.parse())?;
    let mut shown = 0;
    for (record, query, line) in &opened {
        score.places.1 += 1;
        if screens
            .get(record)
            .is_some_and(|screen| screen.contains(query))
        {
            score.places.0 += 1;
        } else if shown < show {
            shown += 1;
            println!("  place {record}: {query:?} in {line:?}");
        }
    }
    score.every = every(path, &capture, &book, oracle)?;
    println!("== {}", capture.name);
    score.print();
    for miss in score.every.missed.iter().take(show) {
        println!("  never {miss}");
    }
    for text in score.every.elsewhere.iter().take(show) {
        println!("  elsewhere {text}");
    }
    let mut reasons: BTreeMap<String, usize> = BTreeMap::new();
    // Each reason replays the recording. Misses of the other kinds are many,
    // and mostly nobody reads such a phrase.
    missed.retain(|(_, kind, _)| matches!(kind, Kind::Line | Kind::Wrap));
    for (moment, kind, phrase) in &missed {
        let reason = reason(&capture, *moment, &folded(phrase));
        if shown < 2 * show {
            shown += 1;
            println!("  miss {moment} {kind:?} {phrase:?} {reason}");
        }
        *reasons.entry(reason).or_default() += 1;
    }
    println!("  reasons {reasons:?}");
    Ok(score)
}

/// Time this thread had a processor, where the system tells; else time passed.
fn cpu_seconds(start: Instant) -> f64 {
    std::fs::read_to_string("/proc/thread-self/schedstat")
        .ok()
        .and_then(|stat| stat.split(' ').next()?.parse::<f64>().ok())
        .map_or_else(|| start.elapsed().as_secs_f64(), |ns| ns / 1e9)
}

/// Bytes of all distinct rows that were shown, without those that only begin
/// another one: about what a perfect extractor would write.
fn distinct(screen: &Screen) -> usize {
    let mut rows: Vec<&str> = screen
        .rows
        .iter()
        .map(|row| row.text().trim_end())
        .collect();
    rows.sort_unstable();
    rows.dedup();
    let kept = rows
        .windows(2)
        .filter(|pair| !pair[1].starts_with(pair[0]))
        .map(|pair| pair[0].len() + 1)
        .sum::<usize>();
    kept + rows.last().map_or(0, |row| row.len() + 1)
}

/// How long a missed phrase stood, according to the recorder's own emulator.
fn reason(capture: &Capture, moment: u64, query: &str) -> String {
    let mut tap = Tap::new(80, 24, 0, Nothing).holding_updates();
    let mut since = None;
    for entry in &capture.entries {
        let screen = {
            let mut out = String::new();
            for line in 0..tap.rows() {
                let mut row = String::new();
                row_text(
                    &tap.grid()[alacritty_terminal::index::Line(line as i32)][..],
                    &mut row,
                );
                fold(&row, &mut out);
            }
            out
        };
        match (screen.contains(query), since) {
            (true, None) => since = Some(entry.at.0),
            (false, Some(from)) if entry.at.0 > moment => {
                return bucket(entry.at.0.saturating_sub(from));
            }
            (false, None) if entry.at.0 > moment => return "emulators differ".to_owned(),
            (false, _) => since = None,
            _ => {}
        }
        match &entry.event {
            Event::Output(bytes) => tap.feed(bytes),
            Event::Size { cols, rows } => tap.resize(*cols, *rows),
            _ => {}
        }
    }
    since.map_or_else(
        || "emulators differ".to_owned(),
        |from| bucket(capture.end().saturating_sub(from)),
    )
}

/// Names a time that something stood.
fn bucket(ms: u64) -> String {
    let bound = [20, 50, 100, 200, 1000]
        .into_iter()
        .find(|bound| ms < *bound);
    bound.map_or_else(
        || "stood longer".to_owned(),
        |bound| format!("stood < {bound} ms"),
    )
}
