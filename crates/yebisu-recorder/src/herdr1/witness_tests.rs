//! A program that does anything between two looks, and a witness who wrote down
//! when each line was there. Every line is in the recording or in a gap.

use super::*;
use std::collections::BTreeSet;
use yebisu_recall::model::Gap;

/// So many rows may be written over without a word: `LIMITS` in the record says
/// so.
const UNSAID: usize = 3;

struct Random(u64);

impl Random {
    fn below(&mut self, below: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % below as u64) as usize
    }
}

struct Seen {
    from: Moment,
    until: Moment,
    /// It was made while the owner excluded the pane: it may be missing.
    excluded: bool,
    /// It must be missing.
    secret: bool,
    /// It never was in the history.
    front: bool,
    /// The recorder read the pane while it was there and not excluded.
    read: bool,
}

/// Lines, by number, for which the recording is wrong.
#[derive(Debug, Default, PartialEq, Eq)]
struct Verdict {
    /// They are recorded, and must not be.
    told: Vec<usize>,
    /// The pane still has them, and they are not recorded.
    unread: Vec<usize>,
    /// By round, those that are gone without a word: more than may be.
    silent: BTreeMap<usize, Vec<usize>>,
}

struct Witness {
    bench: Bench,
    random: Random,
    /// The lines of the pane, by number.
    there: Vec<usize>,
    /// What stands behind a dialog or a full-screen program.
    behind: Option<Vec<usize>>,
    lines: Vec<Seen>,
    /// The number of the round in which each line was made.
    rounds: Vec<usize>,
    round: usize,
    /// When each look was, and what the pane held.
    looks: Vec<(Moment, Vec<usize>)>,
    /// The owner excludes the pane now and then.
    excludes: bool,
    /// The last look was kept.
    kept: bool,
    /// Between two looks, in milliseconds.
    pause: u64,
}

fn name(number: usize) -> String {
    // No two lines differ in their numbers alone: those would be one line that
    // counts.
    let digit = |by: usize| char::from(b'a' + (number / by % 26) as u8);
    let word: String = [1, 26, 676].map(digit).iter().collect();
    format!("k{number}; {word} words")
}

/// The lines that these events write.
fn numbers(events: &[Event]) -> BTreeSet<usize> {
    let mut numbers = BTreeSet::new();
    for event in events {
        if let Event::Output(bytes) | Event::Paint { bytes, .. } = event {
            let text = String::from_utf8_lossy(bytes);
            let words = text.split([' ', ';', '\n', '\x1b', 'H', 'K', 'm']);
            numbers.extend(words.filter_map(|word| word.strip_prefix('k')?.parse::<usize>().ok()));
        }
    }
    numbers
}

impl Witness {
    fn new(seed: u64) -> Self {
        let mut bench = Bench::new(vec![FakePane::new("w1:p1", ID)]);
        bench.round();
        Self {
            bench,
            random: Random(seed),
            there: Vec::new(),
            behind: None,
            lines: Vec::new(),
            rounds: Vec::new(),
            round: 0,
            looks: Vec::new(),
            excludes: seed.is_multiple_of(2),
            kept: true,
            pause: 0,
        }
    }

    fn now(&self) -> Moment {
        Moment(self.bench.wall.fetch_add(1, Ordering::Relaxed))
    }

    fn fresh(&mut self) -> usize {
        let now = self.now();
        self.lines.push(Seen {
            from: now,
            until: Moment(u64::MAX),
            excluded: !self.bench.wanted.load(Ordering::Relaxed),
            secret: !self.bench.wanted.load(Ordering::Relaxed),
            front: self.behind.is_some(),
            read: false,
        });
        self.rounds.push(self.round);
        self.lines.len() - 1
    }

    /// Shows these lines and nothing else, or adds them. One write of the
    /// program is read in pieces of 8 KiB.
    fn show(&mut self, lines: Vec<usize>, anew: bool) {
        if anew {
            let now = self.now();
            let full = self.bench.fake.world().pane().full;
            let stay: BTreeSet<usize> = lines.iter().copied().collect();
            for line in self.there.iter().filter(|line| !stay.contains(line)) {
                let line = &mut self.lines[*line];
                line.until = now;
                // What nobody read before it was cleared is a new line if it
                // is drawn again.
                line.secret &= line.read || full;
            }
            self.there.clear();
        }
        let mut world = self.bench.fake.world();
        let pane = world.pane();
        let revision = pane.revision;
        if anew {
            let rows = pane.rows;
            pane.lines = vec![(String::new(), false); rows];
        }
        let mut bytes = 0;
        for line in &lines {
            let text = name(*line);
            bytes += text.len() + 1;
            pane.print(&text);
        }
        pane.revision = revision + 2 * bytes.div_ceil(8192).max(1) as u64;
        for line in &lines {
            self.lines[*line].until = Moment(u64::MAX);
        }
        drop(world);
        self.there.extend(lines);
    }

    fn full(&self, full: bool) {
        self.bench.fake.world().pane().full = full;
    }

    fn act(&mut self) {
        let full = self.bench.fake.world().pane().full;
        let count = [1, 3, 20, 90, 300][self.random.below(5)];
        let few = 1 + self.random.below(6);
        match self.random.below(12) {
            // It goes, and what was behind it is there again.
            0..=2 if self.behind.is_some() => {
                let behind = self.behind.take().unwrap_or_default();
                self.full(false);
                self.show(behind, true);
            }
            // A full-screen program has no history, and draws all of it.
            0..=10 if full => {
                let kept = self.random.below(self.there.len() + 1);
                let mut lines = self.there.split_off(kept);
                self.there.append(&mut lines.clone());
                lines.truncate(6 - few);
                lines.extend((0..few).map(|_| self.fresh()).collect::<Vec<_>>());
                self.show(lines, true);
            }
            8 | 9 if self.behind.is_none() => {
                self.behind = Some(self.there.clone());
                self.full(self.random.0 & 1 == 0);
                let lines = (0..few).map(|_| self.fresh()).collect();
                self.show(lines, true);
            }
            0..=3 | 10 => {
                let lines = (0..count).map(|_| self.fresh()).collect();
                self.show(lines, false);
            }
            // Draws everything again, some of it with other lines.
            4 | 5 => {
                let mut lines = self.there.clone();
                if !lines.is_empty() {
                    let at = self.random.below(lines.len());
                    let old = self.random.below(lines.len() - at + 1).min(count);
                    let new = if self.random.below(2) == 0 {
                        old
                    } else {
                        count
                    };
                    let new: Vec<usize> = (0..new).map(|_| self.fresh()).collect();
                    lines.splice(at..at + old, new);
                }
                self.show(lines, true);
            }
            6 | 8 | 9 => self.show(Vec::new(), true),
            _ if !self.excludes => self.look(),
            // The owner excludes the pane, or takes that back.
            _ => {
                let wanted = self.bench.wanted.load(Ordering::Relaxed);
                self.bench.wanted.store(!wanted, Ordering::Relaxed);
                self.let_go();
                // The program goes on once the server knows of it.
                self.rename(!wanted);
                self.look();
            }
        }
    }

    /// A line that the pane does not have when an exclusion ends is not known to
    /// be secret: if the program draws it again, it is a new one.
    fn let_go(&mut self) {
        let full = self.bench.fake.world().pane().full;
        let behind = self.behind.iter().flatten().filter(|_| full);
        let here: BTreeSet<usize> = self.there.iter().chain(behind).copied().collect();
        for (at, line) in self.lines.iter_mut().enumerate() {
            line.secret &= here.contains(&at);
        }
    }

    fn rename(&self, wanted: bool) {
        let label = if wanted { "open" } else { "secret" };
        self.bench.fake.world().pane().label = Some(label.to_owned());
    }

    fn look(&mut self) {
        self.round += 1;
        self.bench.wall.fetch_add(self.pause, Ordering::Relaxed);
        let look = (self.now(), self.there.clone());
        // A sink that is full for a moment.
        if self.random.below(12) == 0 {
            self.bench.memory.lock().refuse = 1;
        }
        let refuse = self.bench.memory.lock().refuse;
        if refuse == 0 && self.bench.wanted.load(Ordering::Relaxed) {
            for line in &self.there {
                self.lines[*line].read = true;
            }
        }
        self.bench.round();
        // A look that was refused is taken again.
        self.kept = refuse == self.bench.memory.lock().refuse;
        if self.kept {
            self.looks.push(look);
        }
        for held in self.bench.session.panes.values_mut() {
            held.reopen();
        }
    }

    /// Whether nothing could tell of a line: it came and went between two
    /// looks, and the pane looked as if there were only more lines since. A
    /// program that keeps a dialog below its output moves that down.
    fn is_past_finding(&self, line: &Seen) -> bool {
        let next = self.looks.partition_point(|(at, _)| *at < line.from);
        let Some((after, there)) = self.looks.get(next) else {
            return false;
        };
        let before = next.checked_sub(1).map_or(&[][..], |at| &self.looks[at].1);
        let (above, screen) = before.split_at(before.len().saturating_sub(6));
        let gone = screen.iter().filter(|line| !there.contains(line)).count();
        let grew = if above.is_empty() {
            let top = &screen[..screen.len().min(5)];
            there.starts_with(top) || gone <= UNSAID && gone < screen.len()
        } else {
            there.starts_with(above) && gone <= UNSAID
        };
        line.until < *after && !there.is_empty() && grew
    }

    fn all(&self) -> Vec<Event> {
        let all = 0..self.bench.terminals();
        all.flat_map(|at| self.bench.events(at)).collect()
    }

    /// Lines that went before the recorder said that all was recorded or declared
    /// up to then, and were neither: by the moment it said that for.
    fn hushed(&self) -> BTreeMap<Moment, Vec<usize>> {
        let mut found = BTreeMap::new();
        let store = self.bench.memory.lock();
        // Each of them reads all of the events before it, so some have to do.
        for (uid, until, events) in store.heard.iter().rev().step_by(4) {
            let events = &store.events[uid][..*events];
            let lines = self.missing(events).into_iter();
            let gone = lines.filter(|line| self.lines[*line].until < *until);
            let gone: Vec<usize> = gone.collect();
            if gone.len() > UNSAID {
                found.insert(*until, gone);
            }
        }
        found
    }

    /// Lines that these events neither hold nor declare, though they could.
    fn missing(&self, events: &[Event]) -> Vec<usize> {
        let recorded = numbers(events);
        let gaps = events.iter().filter_map(|event| match event {
            Event::Gap(gap) => Some(*gap),
            _ => None,
        });
        let gaps: Vec<Gap> = gaps.collect();
        let is_missing = |(at, line): &(usize, &Seen)| {
            let declared = gaps.iter().any(|gap| {
                let speaks = gap.lines != Some(0) || line.front;
                speaks && gap.from <= line.until && line.from <= gap.to
            });
            let is_silent = !declared && !line.excluded && !recorded.contains(at);
            is_silent && !self.is_past_finding(line)
        };
        let lines = self.lines.iter().enumerate().filter(is_missing);
        lines.map(|(at, _)| at).collect()
    }

    fn judge(&self) -> Verdict {
        let events = self.all();
        let recorded = numbers(&events);
        let gaps: Vec<Gap> = events
            .iter()
            .filter_map(|event| match event {
                Event::Gap(gap) => Some(*gap),
                _ => None,
            })
            .collect();
        // What an exclusion may have covered is not read when it ends.
        let reads = self.kept && !self.excludes;
        let there: BTreeSet<usize> = self.there.iter().copied().filter(|_| reads).collect();
        let mut verdict = Verdict::default();
        for (at, line) in self.lines.iter().enumerate() {
            let is_there = recorded.contains(&at);
            // An interruption with a whole history says nothing about the
            // screens in front of it.
            let declared = gaps.iter().any(|gap| {
                let speaks = gap.lines != Some(0) || line.front;
                speaks && gap.from <= line.until && line.from <= gap.to
            });
            if line.secret && is_there {
                verdict.told.push(at);
            }
            if line.excluded || is_there {
                continue;
            }
            if there.contains(&at) {
                verdict.unread.push(at);
            } else if !declared && !self.is_past_finding(line) {
                let round = verdict.silent.entry(self.rounds[at]);
                round.or_default().push(at);
            }
        }
        verdict.silent.retain(|_, lines| lines.len() > UNSAID);
        verdict
    }
}

/// The seeds to try: `YEBISU_SEEDS=1-4000` asks for more than the usual ones.
fn seeds() -> std::ops::RangeInclusive<u64> {
    let asked = std::env::var("YEBISU_SEEDS").unwrap_or_default();
    let ends = asked.split_once('-');
    let ends = ends.and_then(|(from, to)| Some((from.parse().ok()?, to.parse().ok()?)));
    ends.map_or(1..=16, |(from, to)| from..=to)
}

#[test]
fn each_line_is_recorded_or_in_a_gap_whatever_a_program_does() {
    let mut failures = Vec::new();
    for seed in seeds() {
        let mut witness = Witness::new(seed * 7919);
        for _ in 0..30 {
            for _ in 0..=witness.random.below(3) {
                witness.act();
            }
            if witness.random.below(4) > 0 {
                witness.look();
            }
        }
        // Some recorders and panes end during an exclusion.
        if witness.random.below(3) > 0 {
            witness.let_go();
            witness.bench.wanted.store(true, Ordering::Relaxed);
            witness.rename(true);
        }
        for _ in 0..3 {
            witness.look();
        }
        witness.bench.session.stop();
        let verdict = witness.judge();
        if verdict != Verdict::default() {
            failures.push(format!("seed {seed}: {verdict:?}"));
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

/// The same with time between the looks, for what is said about the time until
/// which the pane was heard: a crash right after it must cost nothing before.
#[test]
fn whenever_a_pane_is_said_to_be_heard_everything_before_is_recorded_or_declared() {
    let (mut failures, mut said) = (Vec::new(), 0);
    for seed in seeds() {
        let mut witness = Witness::new(seed * 104_729);
        witness.excludes = false;
        witness.pause = 3_000;
        for _ in 0..40 {
            for _ in 0..=witness.random.below(3) {
                witness.act();
            }
            witness.look();
        }
        witness.bench.session.stop();
        said += witness.bench.memory.lock().heard.len();
        let hushed = witness.hushed();
        if !hushed.is_empty() {
            failures.push(format!("seed {seed}: {hushed:?}"));
        }
    }
    assert!(said > 100, "{said}");
    assert!(failures.is_empty(), "{failures:#?}");
}
