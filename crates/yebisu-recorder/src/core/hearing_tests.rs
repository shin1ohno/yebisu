//! The rules against a core that sends as herdr-core 0.1.13 does (`wire.rs`,
//! `write_frames` in `server.rs`), with everything that may come at any time
//! coming at any time.

use super::*;
use std::collections::VecDeque;

/// Numbers that look random and are the same for the same seed.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) % sides
    }
}

const OWED: usize = 32 << 10;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Frame {
    Answer(u64),
    /// An answer to somebody else's question.
    Other,
    Data(u32, usize),
}

struct Outlet {
    pending: usize,
    credit: usize,
    /// When how many bytes in all had been passed on.
    passed: Vec<(u64, usize)>,
    /// How many the recorder has read, and how many it owes credit for.
    read: usize,
    owed: usize,
}

/// What the core's one thread has to do.
enum Task {
    Write,
    Reply(u64),
    Chat,
}

struct Core {
    now: u64,
    outlets: BTreeMap<u32, Outlet>,
    control: VecDeque<Frame>,
    turn: u32,
    tasks: VecDeque<Task>,
    /// The writer holds a frame that the socket does not take yet.
    stuck: Option<Frame>,
    wire: VecDeque<Frame>,
    room: usize,
    /// What the recorder has sent: credit, or a question by its number.
    sent: VecDeque<Result<(u32, usize), u64>>,
}

impl Core {
    fn next(&mut self) -> Option<Frame> {
        if let Some(frame) = self.control.pop_front() {
            return Some(frame);
        }
        let ready = |(channel, outlet): (&u32, &Outlet)| {
            (outlet.credit > 0 && outlet.pending > 0).then_some(*channel)
        };
        let ready: Vec<u32> = self.outlets.iter().filter_map(ready).collect();
        let later = ready.iter().find(|channel| **channel > self.turn);
        let channel = *later.or(ready.first())?;
        self.turn = channel;
        let outlet = self.outlets.get_mut(&channel)?;
        let len = outlet.pending.min(outlet.credit).min(16 << 10);
        outlet.pending -= len;
        outlet.credit -= len;
        Some(Frame::Data(channel, len))
    }

    /// A program prints; that comes from a thread of its own, at any time.
    fn print(&mut self, dice: &mut Dice) {
        self.now += dice.roll(3);
        let busy = dice.roll(self.outlets.len() as u64 * 3);
        if let Some((_, outlet)) = self.outlets.iter_mut().nth(busy as usize) {
            // One of them prints far more than the others.
            let most = if busy == 1 { 60_000 } else { 200 };
            let bytes = 1 + dice.roll(most) as usize;
            outlet.pending += bytes;
            let so_far = outlet.passed.last().map_or(0, |(_, bytes)| *bytes);
            outlet.passed.push((self.now, so_far + bytes));
            self.tasks.push_back(Task::Write);
        }
    }

    /// Its thread does one thing to its end, or until the socket is full.
    fn run(&mut self, dice: &mut Dice, prints: u64) {
        self.now += dice.roll(2);
        // Which of them comes next is nobody's business.
        let next = dice.roll(self.tasks.len() as u64 + 1) as usize;
        match self.tasks.remove(next) {
            Some(Task::Reply(id)) => {
                self.control.push_back(Frame::Answer(id));
                self.tasks.push_back(Task::Write);
            }
            Some(Task::Chat) => {
                self.control.push_back(Frame::Other);
                self.tasks.push_back(Task::Write);
            }
            Some(Task::Write) => loop {
                let next = self.stuck.take().or_else(|| self.next());
                let Some(frame) = next else { break };
                if self.wire.len() >= self.room {
                    self.stuck = Some(frame);
                    break;
                }
                self.wire.push_back(frame);
                if dice.roll(100) < prints {
                    self.print(dice);
                }
            },
            None => match self.sent.pop_front() {
                Some(Ok((channel, bytes))) => {
                    if let Some(outlet) = self.outlets.get_mut(&channel) {
                        outlet.credit += bytes;
                    }
                    self.tasks.push_back(Task::Write);
                }
                Some(Err(id)) => self.tasks.push_back(Task::Reply(id)),
                None if dice.roll(20) == 0 => self.tasks.push_back(Task::Chat),
                None => {}
            },
        }
    }
}

/// How many proofs there were, and the first one that was wrong.
fn play(seed: u64, prints: u64, naive: bool) -> (usize, Option<String>) {
    let mut dice = Dice(seed);
    let outlet = |_| Outlet {
        pending: 0,
        credit: WINDOW,
        passed: Vec::new(),
        read: 0,
        owed: 0,
    };
    let count = 2 + dice.roll(8) as u32;
    let mut core = Core {
        now: 10_000,
        outlets: (1..=count)
            .map(|channel| (channel, outlet(channel)))
            .collect(),
        control: VecDeque::new(),
        turn: 0,
        tasks: VecDeque::new(),
        stuck: None,
        wire: VecDeque::new(),
        room: 1 + dice.roll(12) as usize,
        sent: VecDeque::new(),
    };
    let start = Instant::now();
    let mut hearing = Hearing::new(OWED, start);
    // The first one is not known to it: the events.
    (2..=count).for_each(|channel| hearing.open(channel, false));
    let mut next = 0;
    let mut asked = 0;
    let mut proofs = 0;
    for _ in 0..4_000 {
        match dice.roll(4) {
            0 if dice.roll(100) < prints => core.print(&mut dice),
            0 | 1 => core.run(&mut dice, prints),
            _ => {
                // The recorder reads some of what is there.
                for _ in 0..=dice.roll(4) {
                    match core.wire.pop_front() {
                        Some(Frame::Answer(id)) => {
                            assert_eq!(id, next);
                            hearing.answer();
                            if naive {
                                hearing.prove(Moment(asked), |_, _| true);
                            }
                        }
                        Some(Frame::Other) => hearing.other(),
                        Some(Frame::Data(channel, len)) => {
                            hearing.stream(channel, Some(len));
                            if let Some(outlet) = core.outlets.get_mut(&channel) {
                                outlet.read += len;
                                outlet.owed += len;
                            }
                        }
                        None => break,
                    }
                    if core.stuck.is_some() {
                        core.tasks.push_back(Task::Write);
                    }
                }
                for (channel, outlet) in &mut core.outlets {
                    if outlet.owed >= OWED {
                        core.sent.push_back(Ok((*channel, outlet.owed)));
                        outlet.owed = 0;
                    }
                }
                for (channel, until) in hearing.take() {
                    proofs += 1;
                    // What is under way elsewhere is not what this is about.
                    let until = until.0 + UNDER_WAY;
                    let outlet = &core.outlets[&channel];
                    let passed = outlet.passed.iter().rev().find(|(at, _)| *at < until);
                    let passed = passed.map_or(0, |(_, bytes)| *bytes);
                    if outlet.read < passed {
                        let lacks = passed - outlet.read;
                        let what = format!("seed {seed}: {channel} lacks {lacks} at {until}");
                        return (proofs, Some(what));
                    }
                }
                let now = start + Duration::from_millis(core.now * 20);
                if hearing.is_due(now) {
                    next += 1;
                    asked = core.now;
                    hearing.ask(now, Moment(core.now));
                    core.sent.push_back(Err(next));
                }
            }
        }
    }
    (proofs, None)
}

#[test]
fn no_proof_is_ever_wrong_however_the_core_is_loaded() {
    for prints in [0, 5, 30, 90] {
        let mut proofs = 0;
        for seed in 0..400 {
            let (found, wrong) = play(seed, prints, false);
            assert_eq!(wrong, None);
            proofs += found;
        }
        // It would be no use if there were none.
        println!("{prints}: {proofs} proofs");
        assert!(proofs > 400, "{prints}: {proofs}");
    }
}

#[test]
fn one_answer_alone_would_prove_nothing() {
    assert!((0..400).any(|seed| play(seed, 30, true).1.is_some()));
}

const SECOND: Duration = BEAT;

#[test]
fn a_quiet_connection_costs_two_questions_in_a_beat() {
    let start = Instant::now();
    let mut hearing = Hearing::new(OWED, start);
    assert!(!hearing.is_due(start), "there is nothing to ask for");
    hearing.open(2, false);
    hearing.open(3, true);
    for beat in 0..3 {
        let now = start + SECOND * beat;
        let at = 10_000 + u64::from(beat) * 1_000;
        for question in 0..2 {
            assert!(hearing.is_due(now));
            hearing.ask(now, Moment(at + question));
            assert!(!hearing.is_due(now + SECOND), "one at a time");
            hearing.answer();
        }
        let until = Moment(at - UNDER_WAY);
        assert_eq!(hearing.take(), [(2, until), (3, until)]);
        assert!(!hearing.is_due(now + SECOND / 2));
    }
}

/// A beat whose first question was answered.
fn asked(streams: &[(u32, bool)]) -> (Hearing, Instant) {
    let start = Instant::now();
    let mut hearing = Hearing::new(OWED, start);
    for (channel, marked) in streams {
        hearing.open(*channel, *marked);
    }
    hearing.ask(start, Moment(5_000));
    hearing.answer();
    (hearing, start)
}

fn proven(hearing: &mut Hearing) -> Vec<u32> {
    hearing
        .take()
        .into_iter()
        .map(|(channel, _)| channel)
        .collect()
}

#[test]
fn streams_that_were_passed_over_had_nothing() {
    let (mut hearing, _) = asked(&[(2, true), (3, true), (4, true), (5, true)]);
    // The one before was the first of all.
    hearing.stream(4, Some(CHUNK));
    assert_eq!(proven(&mut hearing), [2, 3]);
    hearing.stream(4, Some(CHUNK));
    assert_eq!(proven(&mut hearing), [5]);
    hearing.stream(5, None);
    assert!(proven(&mut hearing).is_empty());
    hearing.stream(5, Some(7));
    assert_eq!(proven(&mut hearing), [4]);
}

#[test]
fn a_short_frame_was_all_unless_a_mark_may_have_cut_it() {
    let (mut hearing, _) = asked(&[(2, false), (3, true)]);
    hearing.stream(2, Some(CHUNK));
    hearing.stream(3, Some(9));
    assert!(proven(&mut hearing).is_empty());
    hearing.stream(2, Some(CHUNK - 1));
    assert_eq!(proven(&mut hearing), [2]);
}

#[test]
fn a_stream_without_credit_looks_empty_and_is_not() {
    let (mut hearing, start) = asked(&[(2, false), (3, false)]);
    for _ in 0..14 {
        hearing.stream(2, Some(CHUNK));
    }
    assert_eq!(proven(&mut hearing), [3]);
    hearing.stream(3, Some(1));
    hearing.ask(start, Moment(5_001));
    hearing.answer();
    hearing.ask(start, Moment(5_002));
    hearing.answer();
    // By then the core has the credit that was sent before the question.
    assert_eq!(hearing.take(), [(2, Moment(4_001))]);
}
