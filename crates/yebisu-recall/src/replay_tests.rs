use super::*;
use crate::{
    event_code::Cursor,
    model::{GapCause, HostId, Record, TerminalUid},
    screen::Frame,
    segment::{Builder, digest},
    tap::noise::Noise,
};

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
        let decode = |file: &Vec<u8>| Arc::new(ok(Segment::decode(file)));
        (self.files.iter().map(decode).collect(), self.events)
    }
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

/// `YEBISU_SEEDS=from+count` plays others, for a long run.
#[test]
fn every_moment_is_what_was_shown_then() {
    let range = std::env::var("YEBISU_SEEDS").unwrap_or_default();
    let (from, count) = range.split_once('+').unwrap_or(("0", "8"));
    let number = |text: &str| text.parse::<u64>().unwrap_or(0);
    for seed in number(from)..number(from) + number(count) {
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
        [(1000, 60_000), (60_000, 150_000), (150_100, 200_000)]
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

/// Fails for one segment until it is told not to.
struct Broken {
    inner: Loaded,
    broken: Option<usize>,
}

impl Source for Broken {
    fn heads(&self) -> &[Head] {
        self.inner.heads()
    }

    fn segment(&mut self, index: usize) -> Result<Arc<Segment>> {
        if self.broken == Some(index) {
            return Err(Error::Invalid("sealed block"));
        }
        self.inner.segment(index)
    }
}

#[test]
fn a_segment_that_does_not_read_is_damage_until_it_does() {
    let source = Broken {
        inner: Loaded::new(four()),
        broken: Some(2),
    };
    let mut player = ok(Player::new(source));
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

    player.source_mut().broken = None;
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
