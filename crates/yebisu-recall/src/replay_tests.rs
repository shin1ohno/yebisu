use super::*;
use crate::{
    event_code::Cursor,
    model::{GapCause, HostId, Record, Status, TerminalUid},
    screen::Frame,
    segment::{Builder, Head, digest, read_head},
    tap::noise::{Noise, seeds},
};
use std::collections::BTreeSet;

const START: Moment = Moment(1_700_000_000_000);

/// Every event with its moment and number.
type Log = Vec<(Moment, u64, Event)>;

/// What the host does: one terminal's events into segments.
struct Recorder {
    screen: TimedScreen,
    builder: Builder,
    files: Vec<Vec<u8>>,
    /// Everything that was pushed, for a player without keyframes.
    events: Log,
    size: (u16, u16),
}

fn ok<T, E: std::fmt::Display>(result: Result<T, E>) -> T {
    result.unwrap_or_else(|error| panic!("{error}"))
}

fn output(text: &str) -> Event {
    Event::Output(text.as_bytes().to_vec())
}

impl Recorder {
    fn new(cols: u16, rows: u16) -> Self {
        let first = Cursor { at: START, seq: 0 };
        let mut recorder = Self {
            screen: TimedScreen::new(cols, rows),
            builder: Self::builder(0, first, None),
            files: Vec::new(),
            events: Vec::new(),
            size: (cols, rows),
        };
        recorder.open(START);
        recorder
    }

    fn builder(index: u32, first: Cursor, previous: Option<[u8; 32]>) -> Builder {
        Builder::new(
            TerminalUid([7; 16]),
            HostId([1; 16]),
            index,
            first,
            previous,
            "r1+t1",
        )
    }

    fn open(&mut self, at: Moment) {
        let (cols, rows) = self.size;
        let record = Record {
            cols,
            rows,
            ..Record::default()
        };
        ok(self.builder.push(at, &Event::Record(Box::new(record))));
        ok(self.builder.push(at, &Event::Size { cols, rows }));
        self.key(at);
    }

    fn key(&mut self, at: Moment) {
        let event = Event::Paint {
            reason: PaintReason::Keyframe,
            bytes: self.screen.keyframe(),
        };
        ok(self.builder.push_key(at, &event));
    }

    fn push(&mut self, at: u64, event: Event) -> u64 {
        let at = START.plus(at);
        let seq = ok(self.builder.push(at, &event));
        if let Event::Size { cols, rows } = event {
            self.size = (cols, rows);
        }
        self.screen.apply(at, &event);
        self.events.push((at, seq, event));
        seq
    }

    fn cut(&mut self, at: u64) {
        let file = ok(self.builder.finish(1));
        let index = self.files.len() as u32 + 1;
        self.builder = Self::builder(index, self.builder.cursor(), Some(digest(&file)));
        self.files.push(file);
        self.open(START.plus(at));
    }

    fn finish(mut self) -> (Vec<Arc<Segment>>, Log) {
        self.files.push(ok(self.builder.finish(1)));
        let decode = |file: &Vec<u8>| Arc::new(ok(Segment::decode(&spoiled(file))));
        (self.files.iter().map(decode).collect(), self.events)
    }
}

/// A status that does not read in the finished segment.
fn bad_entry() -> Event {
    Event::Status(Some(Box::new(Status {
        msg: SPOIL.into(),
        ..Status::default()
    })))
}

const SPOIL: &str = "spoil this";

/// Breaks the content of every [`bad_entry`] and leaves its frame as it is.
fn spoiled(file: &[u8]) -> Vec<u8> {
    let (_, at) = ok(read_head(file));
    let mut body = ok(zstd::stream::decode_all(&file[at..]));
    let places: Vec<_> = memchr::memmem::find_iter(&body, SPOIL).collect();
    if places.is_empty() {
        return file.to_vec();
    }
    for place in places {
        body[place] = 0xff;
    }
    [&file[..at], &ok(zstd::bulk::compress(&body, 1))].concat()
}

/// The recording played from its beginning, without keyframes or seeking.
fn plainly(events: &[(Moment, u64, Event)], size: (u16, u16), until: Moment) -> Frame {
    let mut screen = TimedScreen::new(size.0, size.1);
    for (at, _, event) in events.iter().take_while(|(at, ..)| *at <= until) {
        screen.apply(*at, event);
    }
    screen.pass(until);
    screen.screen().frame()
}

fn player(segments: Vec<Arc<Segment>>) -> Player<Loaded> {
    ok(Player::new(Loaded::new(segments)))
}

fn line(player: &Player<impl Source>) -> String {
    player.screen().text().swap_remove(0)
}

#[test]
fn every_moment_is_what_was_shown_then() {
    for seed in seeds(8) {
        let mut noise = Noise(seed);
        let size = (2 + noise.below(30), 1 + noise.below(8));
        let (mut cols, mut rows) = size;
        let size = (size.0 as u16, size.1 as u16);
        let mut recorder = Recorder::new(size.0, size.1);
        let mut at = 0;
        for _ in 0..150 {
            at += [0, 0, 3, 40, 160, 2500][noise.below(6)];
            recorder.screen.pass(START.plus(at));
            // A pending update waits anew after a keyframe, so the host does
            // not put one there.
            let settled = recorder.screen.due().is_none();
            match noise.below(30) {
                0 if settled => recorder.cut(at),
                1..=2 if settled => recorder.key(START.plus(at)),
                3 => {
                    (cols, rows) = (2 + noise.below(30), 1 + noise.below(8));
                    let (cols, rows) = (cols as u16, rows as u16);
                    recorder.push(at, Event::Size { cols, rows });
                }
                4 => {
                    recorder.push(at, Event::Title(format!("title {at}")));
                }
                _ => {
                    let bytes = noise.stream(cols, rows, 4);
                    recorder.push(at, Event::Output(bytes));
                }
            }
        }
        let (segments, events) = recorder.finish();
        let mut player = player(segments);
        assert_eq!(player.damages(), []);

        let end = at;
        for _ in 0..25 {
            let to = START.plus(noise.below(end as usize + 1) as u64);
            player.seek(to);
            assert_eq!(player.now(), to);
            let frame = plainly(&events, size, to);
            assert_eq!(
                player.screen().frame(),
                frame,
                "seed {seed}, seek to {to:?}"
            );
            // Forwards from there, over keyframes and into other segments.
            let to = to.plus(noise.below(3000) as u64).min(START.plus(end));
            player.advance(to);
            let frame = plainly(&events, size, to);
            assert_eq!(player.screen().frame(), frame, "seed {seed}, on to {to:?}");
        }
    }
}

#[test]
fn a_place_is_after_its_entry_and_before_the_next() {
    let mut recorder = Recorder::new(10, 2);
    let places: Vec<u64> = ["a", "b", "c"]
        .iter()
        .map(|text| recorder.push(5, output(text)))
        .collect();
    recorder.cut(5);
    let after = recorder.push(5, output("d"));
    let (segments, _) = recorder.finish();
    let uid = segments[0].head().uid;
    let mut player = player(segments);
    let at = START.plus(5);
    let place = |seq| Place { uid, at, seq };
    for (seq, text) in [
        (places[1], "ab"),
        (after, "abcd"),
        (places[0], "a"),
        (places[2], "abc"),
    ] {
        assert!(player.seek_place(place(seq)));
        assert_eq!(line(&player), text);
        assert_eq!(player.place(), Some(place(seq)));
    }
    // The rest of the same millisecond.
    player.seek(at);
    assert_eq!(line(&player), "abcd");
    assert!(!player.seek_place(place(1000)));
    let other = TerminalUid([9; 16]);
    assert!(!player.seek_place(Place {
        uid: other,
        ..place(places[0])
    }));
}

#[test]
fn a_viewer_can_skip_what_is_idle() {
    let mut recorder = Recorder::new(10, 2);
    recorder.push(1000, output("a"));
    recorder.push(1200, Event::Title("not on the screen".into()));
    recorder.push(60_000, output("b"));
    recorder.cut(90_000);
    recorder.cut(120_000);
    recorder.push(150_000, output("c"));
    recorder.push(150_100, output("\x1b[?2026hd"));
    recorder.push(200_000, Event::Turn(1));
    let (segments, _) = recorder.finish();
    let mut player = player(segments);

    let mut stops = Vec::new();
    while let Some(at) = player.next_change() {
        let played = player.advance(at);
        stops.push((at.since(START), line(&player), played.changed));
    }
    let expected = [
        (1000, "a", true),
        (60_000, "ab", true),
        (150_000, "abc", true),
        (150_100, "abc", false),
        // The update that nobody ended.
        (150_250, "abcd", true),
    ];
    assert_eq!(
        stops,
        expected.map(|(at, text, new)| (at, text.to_owned(), new))
    );

    while player.survey_next() {}
    let idle: Vec<_> = (player.idle(10_000).iter())
        .map(|stretch| (stretch.from.since(START), stretch.to.since(START)))
        .collect();
    assert_eq!(
        idle,
        [(1000, 60_000), (60_000, 150_000), (150_250, 200_000)]
    );
}

#[test]
fn facts_are_those_of_the_moment() {
    let mut recorder = Recorder::new(10, 2);
    recorder.push(10, Event::Title("one".into()));
    recorder.push(20, output("x"));
    recorder.key(START.plus(25));
    recorder.push(30, Event::Title("two".into()));
    recorder.push(
        40,
        Event::Ended {
            code: Some(1),
            signal: None,
            reason: "exit".into(),
        },
    );
    let (segments, _) = recorder.finish();
    let mut player = player(segments);
    let title = |player: &Player<Loaded>| player.facts().title.clone();
    assert_eq!(title(&player), None);
    player.seek(START.plus(27));
    assert_eq!(title(&player).as_deref(), Some("one"));
    assert_eq!(player.facts().record.as_ref().map(|r| r.cols), Some(10));
    let played = player.advance(START.plus(35));
    assert_eq!(title(&player).as_deref(), Some("two"));
    assert_eq!((played.noted, played.changed), (true, false));
    player.seek(START.plus(40));
    assert_eq!(player.facts().ended.as_ref().and_then(|e| e.code), Some(1));
    player.seek(START.plus(12));
    assert_eq!(player.facts().ended, None);
}

/// Every segment says at its start what holds. Nobody has to see that again.
#[test]
fn what_is_said_again_is_no_news() {
    let mut recorder = Recorder::new(10, 2);
    let facts = || {
        let status = Status {
            state: "working".into(),
            ..Status::default()
        };
        [
            Event::Title("one".into()),
            Event::Status(Some(Box::new(status))),
            Event::Foreground(Some(Box::default())),
        ]
    };
    for (at, event) in [10, 20, 30].into_iter().zip(facts()) {
        recorder.push(at, event);
    }
    recorder.key(START.plus(40));
    for event in facts() {
        recorder.push(40, event);
    }
    recorder.push(50, Event::Status(None));
    let mut player = player(recorder.finish().0);
    assert!(player.advance(START.plus(30)).noted);
    assert!(!player.advance(START.plus(45)).noted);
    assert!(player.advance(START.plus(50)).noted);
    assert_eq!(player.facts().title.as_deref(), Some("one"));
}

/// Four segments: "a" at 1 s, "b" at 11 s, "c" at 21 s, "d" at 31 s.
fn four() -> Vec<Arc<Segment>> {
    let mut recorder = Recorder::new(10, 2);
    for (at, text) in [(1000, "a"), (11_000, "b"), (21_000, "c"), (31_000, "d")] {
        if at > 1000 {
            recorder.cut(at - 1000);
        }
        recorder.push(at, output(text));
    }
    recorder.finish().0
}

#[test]
fn a_missing_segment_is_damage() {
    let mut segments = four();
    segments.remove(1);
    let mut player = player(segments);
    let damage = player.damages().to_vec();
    assert_eq!(damage.len(), 1);
    assert_eq!(damage[0].kind, DamageKind::Missing);
    assert_eq!(damage[0].from.since(START), 1000);
    assert_eq!(damage[0].to.since(START), 11_000);

    // Into it and out of it, on foot and by a jump.
    player.advance(START.plus(500));
    assert_eq!(player.damage(), None);
    let played = player.advance(START.plus(5000));
    assert!(played.noted);
    assert_eq!(player.damage(), Some(&damage[0]));
    assert_eq!(line(&player), "a", "the last screen that is known");
    assert_eq!(player.next_change(), Some(START.plus(11_000)));
    player.advance(START.plus(22_000));
    assert_eq!((player.damage(), line(&player)), (None, "abc".into()));
    player.seek(START.plus(6000));
    assert_eq!(player.damage(), Some(&damage[0]));
    assert_eq!(line(&player), "a");
    let place = Place {
        uid: TerminalUid([7; 16]),
        at: START.plus(6000),
        seq: damage[0].seqs.start,
    };
    assert!(!player.seek_place(place));
    assert_eq!(player.damage(), Some(&damage[0]));
}

#[test]
fn a_recording_without_its_beginning_says_so() {
    let mut segments = four();
    segments.remove(0);
    let player = player(segments);
    let damage = &player.damages()[0];
    assert_eq!((damage.kind, damage.seqs.start), (DamageKind::Missing, 0));
    assert_eq!(line(&player), "a", "the first keyframe");
}

/// Fails for some segments until it is told not to.
struct Broken {
    inner: Loaded,
    broken: BTreeSet<usize>,
}

fn broken(segments: &[Arc<Segment>], broken: &[usize]) -> Player<Broken> {
    ok(Player::new(Broken {
        inner: Loaded::new(segments.iter().map(Arc::clone)),
        broken: broken.iter().copied().collect(),
    }))
}

impl Source for Broken {
    fn heads(&self) -> &[Head] {
        self.inner.heads()
    }

    fn segment(&mut self, index: usize) -> Result<Arc<Segment>> {
        if self.broken.contains(&index) {
            return Err(Error::Invalid("sealed block"));
        }
        self.inner.segment(index)
    }
}

#[test]
fn a_segment_that_does_not_read_is_damage_until_it_does() {
    let mut player = broken(&four(), &[2]);
    assert_eq!(player.damages(), []);
    player.advance(START.plus(15_000));
    assert_eq!(player.damage(), Some(&player.damages()[0]));
    assert_eq!(player.damages()[0].kind, DamageKind::Unreadable);
    assert_eq!(line(&player), "ab");
    player.advance(START.plus(31_000));
    assert_eq!((player.damage(), line(&player)), (None, "abcd".into()));

    player.seek(START.plus(15_000));
    assert!(player.damage().is_some());
    assert_eq!(line(&player), "ab");
    let known: Vec<_> = player.activity(4).iter().map(|part| part.known).collect();
    assert_eq!(known.iter().filter(|k| **k == Known::Damaged).count(), 2);

    player.source_mut().broken.clear();
    player.seek(START.plus(20_000));
    player.advance(START.plus(21_000));
    assert_eq!((player.damages(), line(&player)), (&[][..], "abc".into()));
}

#[test]
fn a_gap_covers_its_moments() {
    let mut recorder = Recorder::new(10, 2);
    recorder.push(1000, output("a"));
    let gap = Gap {
        cause: GapCause::CoreRestarted,
        from: START.plus(1000),
        to: START.plus(5000),
        lines: None,
    };
    recorder.push(5000, Event::Gap(gap));
    recorder.push(9000, output("b"));
    let (segments, _) = recorder.finish();
    let mut player = player(segments);
    player.seek(START.plus(3000));
    assert_eq!(player.gap(), Some(&gap));
    player.seek(START.plus(5000));
    assert_eq!(player.gap(), None);
    assert_eq!(player.facts().gap, Some(gap));
    assert_eq!(player.activity(9)[3].known, Known::Gap);
}

#[test]
fn activity_is_estimated_first_and_counted_later() {
    let mut recorder = Recorder::new(80, 24);
    // Busy in its first and last tenth.
    for at in 0..100 {
        recorder.push(at * 10, Event::Output(vec![b'x'; 1000]));
    }
    recorder.cut(5000);
    recorder.cut(8000);
    for at in 0..100 {
        recorder.push(9000 + at * 10, Event::Output(vec![b'x'; 1000]));
    }
    let (segments, _) = recorder.finish();
    let mut player = player(segments);
    let total = |player: &Player<Loaded>| player.activity(10).iter().map(|p| p.bytes).sum::<u64>();
    let known = |player: &Player<Loaded>| player.activity(10).iter().map(|p| p.known).max();
    assert_eq!(known(&player), Some(Known::Estimated));
    assert!((190_000..=200_000).contains(&total(&player)));
    while player.survey_next() {}
    let activity = player.activity(10);
    assert_eq!(known(&player), Some(Known::Counted));
    assert_eq!(total(&player), 200_000);
    assert_eq!(activity[0].changes, 100);
    assert!(activity[1..9].iter().all(|part| part.bytes == 0));
    assert_eq!(player.activity(0), []);
    assert_eq!(player.activity(1)[0].changes, 200);
}

#[test]
fn sources_that_make_no_sense() {
    assert!(Player::new(Loaded::default()).is_err());
    let mut segments = four();
    segments.push(Arc::clone(&segments[0]));
    assert!(
        Player::new(Loaded::new(segments)).is_err(),
        "twice the same"
    );
}

/// Whether [`Player::seek_place`] says that it is there, and what it shows.
fn at_place(player: &mut Player<Broken>, at: u64, seq: u64) -> (bool, String, bool) {
    let uid = TerminalUid([7; 16]);
    let at = START.plus(at);
    let there = player.seek_place(Place { uid, at, seq });
    (there, line(player), player.damage().is_some())
}

/// Evidence stands or falls with this answer: `true` for an entry that was
/// jumped over would show another screen as proof.
#[test]
fn a_place_that_does_not_read_is_not_there() {
    let segments = four();
    let seqs: Vec<u64> = (segments.iter())
        .map(|segment| segment.head().first.seq + 3)
        .collect();
    let mut player = broken(&segments, &[2]);
    let mut show = |at, seq| at_place(&mut player, at, seq);
    // The next segment begins at that moment, with the screen after it.
    assert_eq!(show(21_000, seqs[2]), (false, "abc".into(), false));
    assert_eq!(show(20_500, seqs[2]), (false, "ab".into(), true));
    // There, and something after it in the same millisecond may be lost.
    assert_eq!(show(11_000, seqs[1]), (true, "ab".into(), true));
    assert_eq!(show(31_000, seqs[3]), (true, "abcd".into(), false));
    assert_eq!(show(31_000, seqs[3] + 1), (false, "abcd".into(), false));

    // The same inside a segment, where a keyframe makes up for it.
    let mut recorder = Recorder::new(10, 2);
    recorder.push(1000, output("a"));
    let bad = recorder.push(2000, bad_entry());
    let after = recorder.push(3000, output("b"));
    recorder.key(START.plus(4000));
    let last = recorder.push(5000, output("c"));
    let mut player = broken(&recorder.finish().0, &[]);
    let mut show = |at, seq| at_place(&mut player, at, seq);
    assert_eq!(show(1000, bad - 1), (true, "a".into(), true));
    assert_eq!(show(2000, bad), (false, "a".into(), true));
    assert_eq!(show(3000, after), (false, "a".into(), true));
    assert_eq!(show(4000, last - 1), (true, "ab".into(), false));
    assert_eq!(show(5000, last), (true, "abc".into(), false));
    let damage = Damage {
        kind: DamageKind::Unreadable,
        from: START.plus(1000),
        to: START.plus(4000),
        seqs: bad..last - 1,
    };
    assert_eq!(player.damages(), [damage]);
}

/// Hours of silence follow a segment that does not read. The recorder begins a
/// segment with the next event, so its first keyframe is late.
#[test]
fn an_old_screen_is_never_shown_as_the_present_one() {
    let mut recorder = Recorder::new(10, 2);
    recorder.push(1000, output("a"));
    recorder.cut(1000);
    recorder.push(2000, output("b"));
    recorder.cut(3_600_000);
    recorder.push(3_600_000, output("c"));
    let (segments, _) = recorder.finish();
    let mut player = broken(&segments, &[1]);
    player.advance(START.plus(1500));
    assert_eq!(
        (line(&player), player.damage().is_some()),
        ("a".into(), true)
    );
    let played = player.advance(START.plus(1_800_000));
    assert!(played.changed);
    assert_eq!((line(&player), player.damage()), ("ab".into(), None));
}

/// Going to a moment and jumping there shows the same, whatever is lost; and
/// where nothing is, it is what was on the screen.
#[test]
fn damage_looks_the_same_from_everywhere() {
    for seed in seeds(40) {
        let mut noise = Noise(seed);
        let size = ((2 + noise.below(30)) as u16, (1 + noise.below(8)) as u16);
        let mut recorder = Recorder::new(size.0, size.1);
        let mut at = 0;
        for _ in 0..60 {
            at += [0, 3, 40, 160, 700, 2500][noise.below(6)];
            recorder.screen.pass(START.plus(at));
            let settled = recorder.screen.due().is_none();
            match noise.below(20) {
                0..=2 if settled => recorder.cut(at),
                3..=4 if settled => recorder.key(START.plus(at)),
                5 => {
                    recorder.push(at, bad_entry());
                }
                _ => {
                    let bytes = noise.stream(size.0.into(), size.1.into(), 3);
                    recorder.push(at, Event::Output(bytes));
                }
            }
        }
        let (mut segments, events) = recorder.finish();
        let mut lost = Vec::new();
        for index in (0..segments.len()).rev() {
            match noise.below(6) {
                // Nobody can tell that the last one is missing.
                0 if index + 1 < segments.len() => {
                    segments.remove(index);
                }
                1 => lost.push(index),
                _ => {}
            }
        }
        // Those that were removed later moved the others.
        lost.retain(|index| *index < segments.len());

        let (mut foot, mut jumps) = (broken(&segments, &lost), broken(&segments, &lost));
        let mut at = foot.span().from;
        while at < foot.span().to {
            at = at
                .plus([1, 20, 149, 700, 3000][noise.below(5)])
                .min(foot.span().to);
            foot.advance(at);
            let mut fresh = broken(&segments, &lost);
            for player in [&mut jumps, &mut fresh] {
                player.seek(at);
                let when = format!("seed {seed} at {}, lost {lost:?}", at.since(START));
                assert_eq!(player.screen().frame(), foot.screen().frame(), "{when}");
                assert_eq!(player.damage(), foot.damage(), "{when}");
            }
            let back = foot.damages().iter().map(|damage| damage.to);
            // An update that was still open when the damage ended shows early.
            let settled = back.filter(|to| *to <= at).all(|to| at.since(to) > 150);
            if settled && foot.damage().is_none() {
                let frame = plainly(&events, size, at);
                assert_eq!(foot.screen().frame(), frame, "seed {seed} at {at:?}");
            }
            // Somewhere else, for the next jump.
            let to = noise.below(foot.span().ms() as usize + 1) as u64;
            jumps.seek(foot.span().from.plus(to));
        }
    }
}

/// An update that nobody ended shows after 150 ms, in the silence before the
/// next segment's keyframe: only the segment before knows.
#[test]
fn a_late_update_shows_in_time_between_two_segments() {
    let mut recorder = Recorder::new(10, 2);
    recorder.push(1000, output("a\x1b[?2026hb"));
    recorder.cut(5000);
    let (segments, _) = recorder.finish();
    let mut player = player(segments);
    for (at, text) in [(1100, "a"), (1149, "a"), (1150, "ab"), (4999, "ab")] {
        player.seek(START.plus(at));
        assert_eq!(line(&player), text, "{at}");
    }
}

/// The audit of a terminal's last line reports a gap from its beginning, in the
/// last segment of all.
#[test]
fn a_gap_that_is_not_known_yet_is_not_denied() {
    let mut recorder = Recorder::new(10, 2);
    recorder.push(1000, output("a"));
    recorder.cut(5000);
    recorder.push(6000, output("b"));
    recorder.cut(9000);
    recorder.push(9500, output("c"));
    let gap = |from, to| Gap {
        cause: GapCause::Unexplained,
        from: START.plus(from),
        to: START.plus(to),
        lines: None,
    };
    recorder.push(10_000, Event::Gap(gap(2000, 5500)));
    recorder.push(20_000, Event::Turn(1));
    let (segments, _) = recorder.finish();
    let known = |player: &Player<_>| -> Vec<Known> {
        player.activity(4).iter().map(|part| part.known).collect()
    };
    let idle = |player: &Player<_>| -> Vec<(u64, u64)> {
        (player.idle(1000).iter())
            .map(|stretch| (stretch.from.since(START), stretch.to.since(START)))
            .collect()
    };
    let mut player = broken(&segments, &[]);
    player.seek(START.plus(5200));
    assert_eq!((player.gap(), player.gaps_known()), (None, false));
    assert!(!known(&player).contains(&Known::Counted));
    while player.survey_next() {}
    assert_eq!(player.gap(), Some(&gap(2000, 5500)));
    assert!(player.gaps_known());
    let all = [Known::Gap, Known::Gap, Known::Counted, Known::Counted];
    assert_eq!(known(&player), all);
    // A viewer that skips what is idle must not skip the loss.
    let quiet = [(0, 1000), (1000, 2000), (6000, 9500), (9500, 20_000)];
    assert_eq!(idle(&player), quiet);

    // One segment that does not read may have told of any gap before it.
    let mut player = broken(&segments, &[1]);
    while player.survey_next() {}
    assert!(!player.gaps_known());
    let first = [Known::Damaged, Known::Damaged];
    assert_eq!(known(&player)[..2], first);
    player.seek(START.plus(9200));
    assert!(player.gaps_known());
}

/// Between two stops the picture stands still, and in no idle stretch does it
/// change: sizes, late updates and all.
#[test]
fn nothing_changes_between_two_stops() {
    for seed in seeds(40) {
        let mut noise = Noise(seed);
        let some = |noise: &mut Noise| ((2 + noise.below(30)) as u16, (1 + noise.below(8)) as u16);
        let size = some(&mut noise);
        let mut recorder = Recorder::new(size.0, size.1);
        let mut at = 0;
        for _ in 0..40 {
            at += [0, 3, 40, 160, 700, 2500][noise.below(6)];
            recorder.screen.pass(START.plus(at));
            let settled = recorder.screen.due().is_none();
            match noise.below(20) {
                0 if settled => recorder.cut(at),
                1 if settled => recorder.key(START.plus(at)),
                2 => {
                    let (cols, rows) = some(&mut noise);
                    recorder.push(at, Event::Size { cols, rows });
                }
                3 => {
                    // Open for longer than an update may be, or cut in two.
                    recorder.push(at, output("\x1b[?20"));
                    recorder.push(at, output("26hx"));
                }
                _ => {
                    let bytes = noise.stream(20, 5, 3);
                    recorder.push(at, Event::Output(bytes));
                }
            }
        }
        recorder.push(at + 1000, Event::Turn(1));
        let (segments, events) = recorder.finish();
        let mut player = player(segments);
        let same = |from: Moment, to: Moment, what: &str| {
            let (before, after) = (plainly(&events, size, from), plainly(&events, size, to));
            assert_eq!(before, after, "{what}: seed {seed}, {from:?} to {to:?}");
        };
        loop {
            let from = player.now();
            let next = player.next_change();
            let before = next.map_or(player.span().to, |next| Moment(next.0 - 1));
            same(from, before.max(from), "next change");
            let Some(next) = next else {
                break;
            };
            assert!(next > from);
            player.advance(next);
        }
        while player.survey_next() {}
        for quiet in player.idle(500) {
            same(quiet.from, Moment(quiet.to.0 - 1), "idle");
        }
    }
}

/// Seven kilobytes can hold twenty million entries.
#[test]
fn many_small_entries_are_not_held_at_once() {
    let mut recorder = Recorder::new(10, 2);
    for at in 0..50_000 {
        recorder.push(at / 50, Event::Turn(at));
    }
    recorder.push(2000, output("a"));
    let (segments, _) = recorder.finish();
    let mut player = player(segments);
    let mut turns = 0;
    for at in [0, 1, 2, 90, 91, 500, 501, 999, 1500, 2000] {
        player.advance(START.plus(at));
        assert!(player.reel.ahead.len() <= 4096);
        let expected = (at * 50 + 49).min(49_999);
        assert_eq!(player.facts().turns, expected, "at {at}");
        assert!(expected >= turns);
        turns = expected;
    }
    assert_eq!(line(&player), "a");
    player.seek(START.plus(500));
    assert_eq!(player.next_change(), Some(START.plus(2000)));
}

/// What is kept for each segment does not grow with what it holds.
#[test]
fn a_look_at_a_segment_stays_small() {
    let mut recorder = Recorder::new(10, 2);
    let gap = |at| Gap {
        cause: GapCause::FellBehind,
        from: START.plus(at),
        to: START.plus(at + 1),
        lines: Some(1),
    };
    for at in (0..20_000_000).step_by(1000) {
        recorder.push(at, output("a"));
        if at >= 10_000_000 {
            recorder.push(at, Event::Gap(gap(at)));
        }
    }
    let (segments, _) = recorder.finish();
    let mut player = player(segments);
    while player.survey_next() {}
    let early = player.idle(0);
    let early = early
        .iter()
        .filter(|quiet| quiet.to < START.plus(10_000_000));
    assert!(early.count() <= 4096 / 2);
    assert_eq!(player.gaps().count(), 4096);
    // The last one covers those that found no place.
    assert_eq!(
        player.gaps().last().map(|gap| gap.to),
        Some(gap(19_999_000).to)
    );
}

/// A head that was read without its body is only a claim.
#[test]
fn heads_can_claim_any_number_of_bytes() {
    struct Heads(Vec<Head>);
    impl Source for Heads {
        fn heads(&self) -> &[Head] {
            &self.0
        }
        fn segment(&mut self, _: usize) -> Result<Arc<Segment>> {
            Err(Error::Invalid("not fetched"))
        }
    }
    let mut heads: Vec<_> = (four().iter())
        .map(|segment| segment.head().clone())
        .collect();
    for head in &mut heads {
        head.raw_bytes = u64::MAX;
    }
    let player = ok(Player::new(Heads(heads)));
    assert_eq!(player.activity(1)[0].bytes, u64::MAX);
    assert_eq!(player.activity(5).len(), 5);
}

/// Of the facts before a keyframe only those of one segment are kept, and it
/// does not matter which one was looked at last.
#[test]
fn facts_before_a_keyframe_belong_to_its_segment() {
    let mut recorder = Recorder::new(10, 2);
    for (at, title) in [(1000, "one"), (11_000, "two"), (21_000, "three")] {
        if at > 1000 {
            recorder.cut(at);
        }
        recorder.push(at, Event::Title(title.into()));
        recorder.key(START.plus(at + 1000));
        recorder.push(at + 2000, output("x"));
    }
    let (segments, _) = recorder.finish();
    let mut player = player(segments);
    while player.survey_next() {}
    for (at, title) in [
        (2500, "one"),
        (22_500, "three"),
        (12_500, "two"),
        (2500, "one"),
    ] {
        player.seek(START.plus(at));
        assert_eq!(player.facts().title.as_deref(), Some(title));
    }
}
