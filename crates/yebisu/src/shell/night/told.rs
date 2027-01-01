//! What the block of a task says: a few lines at first, and every sentence once it
//! is open. No GPUI in here.
use super::words::{
    self, Zone,
    beside::{self, Makers},
};
use unicode_width::{UnicodeWidthChar as _, UnicodeWidthStr as _};
use yebisu_recall::{
    model::{Moment, TerminalUid},
    report::{Commit, Evidence, Fact, FullReport, Outcome, Row},
};

/// Sentences of a closed block, without the closing words and the commits.
const FEW: usize = 4;
/// Characters of a sentence in an open block.
const MAX_WHOLE: usize = 4_000;
/// A word from longer before the end than this is an earlier one.
const EARLIER_MS: u64 = 60_000;
/// Columns that are left for how many more there are.
const MORE: usize = 12;
/// The start of a part that is worth showing.
const WORTH: usize = 40;

/// A sentence of a task, the same in a closed and in an open block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Key {
    Fact(usize),
    Answered(usize),
    /// A commit that Git tells and no fact does.
    Commit(usize),
}

impl Key {
    /// Its row on the screen, for tests and as an id.
    pub(super) fn selector(self, task: usize) -> String {
        match self {
            Self::Fact(number) => format!("night-fact-{task}-{number}"),
            Self::Answered(number) => format!("night-answered-{task}-{number}"),
            Self::Commit(number) => format!("night-commit-{task}-{number}"),
        }
    }
}

/// What a touch on a sentence shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Opens {
    Proof(Evidence),
    /// Nobody quoted the screen of that moment.
    Moment(TerminalUid, Moment),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Sentence {
    pub(super) key: Key,
    /// Points of an agent's closing words, or commits; else there is one.
    parts: Vec<String>,
    between: &'static str,
    /// Points that the recorder left out behind them.
    more: u32,
    pub(super) proof: Option<String>,
    pub(super) opens: Opens,
}

impl Sentence {
    fn one(key: Key, said: String, proof: Option<String>, opens: Opens) -> Self {
        Self {
            key,
            parts: vec![said],
            between: "",
            more: 0,
            proof,
            opens,
        }
    }

    pub(super) fn at(&self) -> Moment {
        match &self.opens {
            Opens::Proof(evidence) => evidence.place.at,
            Opens::Moment(_, at) => *at,
        }
    }

    /// Whether it is one fact, and not closing words or commits in one piece.
    pub(super) fn is_single(&self) -> bool {
        self.between.is_empty()
    }

    /// All of it.
    pub(super) fn whole(&self) -> String {
        words::and_more(&self.parts.join(self.between), self.more)
    }

    /// As much as fits into so many columns, and whether that is all: the first
    /// parts, the start of the next one, and how many more there are.
    pub(super) fn cut(&self, columns: usize) -> (String, bool) {
        let sign = self.between.width();
        let all = self.parts.iter().map(|part| part.width() + sign);
        if all.sum::<usize>() <= columns + sign {
            return (self.whole(), true);
        }
        let columns = columns.saturating_sub(MORE);
        let (mut text, mut told, mut used) = (String::new(), 0, 0);
        for part in &self.parts {
            let between = if told == 0 { "" } else { self.between };
            let room = columns.saturating_sub(used + between.width());
            let fits = part.width() <= room;
            if !fits && told > 0 && room < WORTH {
                break;
            }
            text.push_str(between);
            told += 1;
            if !fits {
                text.push_str(&start(part, room));
                break;
            }
            text.push_str(part);
            used += between.width() + part.width();
        }
        let left = u32::try_from(self.parts.len() - told).unwrap_or(u32::MAX);
        let left = left.saturating_add(self.more);
        (words::and_more(&text, left), false)
    }
}

/// The first words that fit, with the sign that something follows.
fn start(text: &str, columns: usize) -> String {
    let (mut end, mut used, mut space) = (0, 1, None);
    for (at, c) in text.char_indices() {
        used += c.width().unwrap_or(0);
        if used > columns {
            break;
        }
        if c == ' ' {
            space = Some(at);
        }
        end = at + c.len_utf8();
    }
    // Japanese has no spaces to cut at, and a long address none that is near.
    let near = space.filter(|at| text[*at..end].width() <= 16);
    format!("{}…", text[..near.unwrap_or(end)].trim_end())
}

/// A task in words.
#[derive(Debug, Default)]
pub(super) struct Told {
    /// What a closed block shows: why it stands as it does, the closing words in one
    /// piece and the commits in one line.
    pub(super) short: Vec<Sentence>,
    /// Each sentence by itself.
    pub(super) whole: Vec<Sentence>,
    /// It was begun anew elsewhere.
    pub(super) again: Option<String>,
}

/// Every task of a night, in the order of the report.
pub(super) fn tell(full: &FullReport, zone: Zone) -> Vec<Told> {
    let makers = Makers::of(full);
    let tell = |row| {
        let task = Task {
            row,
            makers: &makers,
            zone,
        };
        Told {
            again: words::headline::again(&full.rows, row, zone),
            ..task.tell()
        }
    };
    full.rows.iter().map(tell).collect()
}

struct Task<'a> {
    row: &'a Row,
    makers: &'a Makers<'a>,
    zone: Zone,
}

/// The facts of a task by what becomes of them, as numbers.
#[derive(Default)]
struct Sorted {
    /// One line each, the reason first.
    plain: Vec<usize>,
    /// Nobody asks for it: an exit code of 0 after closing words.
    dull: Vec<usize>,
    closing: Vec<usize>,
    earlier: Vec<usize>,
    /// The oldest first.
    commits: Vec<usize>,
    /// How its program ended after the work.
    ends: Vec<usize>,
}

impl Task<'_> {
    fn sorted(&self) -> Sorted {
        let row = self.row;
        let speaks = |fact: &Fact| matches!(fact, Fact::Said { .. });
        let speaks = row.facts.iter().any(|one| speaks(&one.fact));
        let mut all = Sorted::default();
        for (number, one) in row.facts.iter().enumerate() {
            let late = row.until.since(one.evidence.place.at) < EARLIER_MS;
            let list = match &one.fact {
                // What a supervisor heard when it went on.
                Fact::Said { .. } if row.outcome == Outcome::Unwatched => &mut all.plain,
                Fact::Said { .. } if late => &mut all.closing,
                Fact::Said { .. } => &mut all.earlier,
                Fact::Commit { .. } => &mut all.commits,
                Fact::Exited { .. } | Fact::Ended { .. } if number > 0 => &mut all.ends,
                Fact::Exited { code: 0 } if speaks => &mut all.dull,
                _ => &mut all.plain,
            };
            list.push(number);
        }
        all.commits.reverse();
        all
    }

    fn tell(&self) -> Told {
        let all = self.sorted();
        let plain = || all.plain.iter().map(|number| self.fact(*number));
        let brief = plain().take(FEW).map(|one| self.brief(one));
        let mut short: Vec<Sentence> = brief.collect();
        let closing = match all.closing.as_slice() {
            [] => &all.earlier,
            _ => &all.closing,
        };
        short.extend(self.closing(closing));
        short.extend(self.commit_line(&all.commits));

        let mut whole: Vec<Sentence> = plain().collect();
        whole.extend(all.dull.iter().map(|number| self.fact(*number)));
        whole.extend(self.points(&all.closing));
        whole.extend(self.points(&all.earlier));
        let waits = self.makers.answered(self.row);
        whole.extend(waits.into_iter().enumerate().map(|(number, one)| {
            let said = beside::answered(one, self.zone);
            let said = words::sentence(&words::clean_to(&said, MAX_WHOLE));
            let opens = Opens::Proof(one.evidence.clone());
            Sentence::one(Key::Answered(number), said, None, opens)
        }));
        whole.extend(self.commits(&all.commits));
        whole.extend(all.ends.iter().map(|number| self.fact(*number)));
        if short.is_empty() {
            short.extend(whole.first().cloned());
        }
        Told {
            short,
            whole,
            again: None,
        }
    }

    /// A fact as a sentence of its own.
    fn fact(&self, number: usize) -> Sentence {
        let one = &self.row.facts[number];
        let at = one.evidence.place.at;
        let said = match &one.fact {
            Fact::Said { text } if self.row.outcome == Outcome::Unwatched => {
                words::went_on(text, at, self.zone)
            }
            fact => (number > 0)
                .then(|| words::left(fact, at, self.zone))
                .flatten()
                .unwrap_or_else(|| words::fact(fact, self.zone)),
        };
        self.sentence(number, &words::sentence(&said))
    }

    /// The same without what a closed block does not say.
    fn brief(&self, one: Sentence) -> Sentence {
        let statement = match one.key {
            Key::Fact(number) => self.row.facts.get(number),
            _ => None,
        };
        let proof = one.proof.as_ref().and(statement);
        let proof = proof.and_then(|known| words::proof(&one.parts[0], known, false));
        Sentence { proof, ..one }
    }

    fn sentence(&self, number: usize, said: &str) -> Sentence {
        let one = &self.row.facts[number];
        let said = words::clean_to(said, MAX_WHOLE);
        // The screen has the same words with a sign of the core before them.
        let heard = self.row.outcome == Outcome::Unwatched && number > 0;
        let proof = (!heard).then(|| words::proof(&said, one, true)).flatten();
        let opens = Opens::Proof(one.evidence.clone());
        Sentence::one(Key::Fact(number), said, proof, opens)
    }

    fn said(&self, number: usize) -> (String, u32) {
        match &self.row.facts[number].fact {
            Fact::Said { text } => words::point(&words::clean(text)),
            _ => Default::default(),
        }
    }

    /// The closing words in one piece. It opens where they begin.
    fn closing(&self, numbers: &[usize]) -> Option<Sentence> {
        let first = *numbers.first()?;
        let (mut parts, mut more) = (Vec::new(), 0_u32);
        for number in numbers {
            let (text, left) = self.said(*number);
            more = more.saturating_add(left);
            parts.push(match parts.is_empty() {
                true => format!("Said: {text}"),
                false => text,
            });
        }
        Some(Sentence {
            parts,
            between: " · ",
            more,
            proof: None,
            ..self.sentence(first, "")
        })
    }

    /// The same, point by point.
    fn points(&self, numbers: &[usize]) -> Vec<Sentence> {
        let point = |(at, number): (usize, &usize)| {
            let (text, left) = self.said(*number);
            let text = words::and_more(&text, left);
            let said = if at == 0 {
                format!("Said: {text}")
            } else {
                text
            };
            self.sentence(*number, &said)
        };
        numbers.iter().enumerate().map(point).collect()
    }

    /// What Git knows of each commit, and how it is told when it stands first among
    /// those in its place.
    fn by_git(&self) -> Vec<(&Commit, String)> {
        let made = self.makers.made(self.row);
        let all: usize = made.iter().map(|one| one.commits.len()).sum();
        let more = u32::try_from(all).is_ok_and(|all| all < self.row.commits);
        let made = made.into_iter().flat_map(|one| {
            let place = one.place;
            let commits = one.commits.into_iter().enumerate();
            commits.map(move |(at, commit)| {
                let said = beside::commit(commit);
                let said = match at {
                    0 => words::sentence(&words::committed(&place, &said, more)),
                    _ => said,
                };
                (commit, words::clean(&said))
            })
        });
        made.collect()
    }

    /// The fact that tells a commit, by the id it has or had.
    fn fact_of(&self, commit: &Commit) -> Option<usize> {
        let same = |id: &str, known: &str| {
            !id.is_empty() && (known.starts_with(id) || id.starts_with(known))
        };
        self.row.facts.iter().position(|one| match &one.fact {
            Fact::Commit { id, .. } => {
                same(id, &commit.id) || commit.was.iter().any(|was| same(id, was))
            }
            _ => false,
        })
    }

    fn commits(&self, numbers: &[usize]) -> Vec<Sentence> {
        let by_git = self.by_git();
        let mut told = Vec::new();
        let mut all: Vec<Sentence> = Vec::new();
        for (at, (commit, said)) in by_git.into_iter().enumerate() {
            let fact = self.fact_of(commit).filter(|fact| !told.contains(fact));
            all.push(match fact {
                // Where it is says that Git knows it.
                Some(fact) => Sentence {
                    proof: None,
                    ..self.sentence(fact, &said)
                },
                None => {
                    let opens = Opens::Moment(self.row.uid, commit.at);
                    Sentence::one(Key::Commit(at), said, None, opens)
                }
            });
            told.extend(fact);
        }
        let others = numbers.iter().filter(|number| !told.contains(number));
        all.extend(others.map(|number| self.fact(*number)));
        all
    }

    /// All commits in one line, which opens the first that it names.
    fn commit_line(&self, numbers: &[usize]) -> Option<Sentence> {
        let first = self.commits(numbers).into_iter().next()?;
        let by_git = self.by_git().into_iter();
        let mut parts: Vec<String> = by_git.map(|(_, said)| said).collect();
        if parts.is_empty() {
            let facts = numbers.iter().rev();
            let facts = facts.map(|number| &self.row.facts[*number].fact);
            let said = words::commits(&facts.collect::<Vec<_>>(), self.row.commits);
            parts = said.iter().map(|said| words::clean(said)).collect();
            match parts.first_mut() {
                Some(part) => *part = words::sentence(part),
                None => parts.clone_from(&first.parts),
            }
        }
        Some(Sentence {
            parts,
            between: "; ",
            proof: None,
            ..first
        })
    }
}

impl Told {
    /// What the block shows now.
    pub(super) fn shown(&self, open: bool) -> &[Sentence] {
        if open { &self.whole } else { &self.short }
    }

    pub(super) fn get(&self, key: Key) -> Option<&Sentence> {
        let mut all = self.whole.iter().chain(&self.short);
        all.find(|one| one.key == key)
    }
}

#[cfg(test)]
#[path = "told_tests.rs"]
mod tests;
