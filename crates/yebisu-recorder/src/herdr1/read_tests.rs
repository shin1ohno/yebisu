use super::*;
use crate::herdr1::fake_tests::{Fake, Pane as FakePane, World};
use yebisu_recall::model::{Gap, GapCause, PaintReason};

struct Bench {
    fake: Fake,
    api: Api,
    columns: Columns,
    pane: Pane,
    time: u64,
}

impl Bench {
    fn new(lines: usize) -> Self {
        let mut pane = FakePane::new("w1:p1", "term_1");
        for n in 0..lines {
            pane.print(&format!("line {n}"));
        }
        let fake = Fake::new(vec![pane]);
        Self {
            api: Api::new(fake.socket()),
            fake,
            columns: Columns::default(),
            pane: Pane::new(Moment(0)),
            time: 1000,
        }
    }

    /// Looks as the session does, with the view of an earlier list.
    fn look(&mut self) -> Seen {
        self.time += 10;
        let time = self.time;
        let look = Look {
            api: &self.api,
            pane_id: "w1:p1",
            likely: &[],
            asked: Moment(time),
            reads: 1,
            now: &|| Moment(time + 1),
        };
        let view = self.api.view("w1:p1").unwrap_or_else(|e| panic!("{e}"));
        let begun = look
            .begin(view, &self.columns, &self.pane)
            .unwrap_or_else(|e| panic!("{e}"));
        look.finish(begun, &mut self.columns, &mut self.pane)
            .unwrap_or_else(|e| panic!("{e}"))
    }

    /// Runs `change` before the nth question of a kind is answered.
    fn before(
        &self,
        method: &'static str,
        nth: usize,
        change: impl Fn(&mut World) + Send + 'static,
    ) {
        let mut count = 0;
        self.fake.world().before = Some(Box::new(move |asked, world| {
            count += usize::from(asked == method);
            if asked == method && count == nth {
                change(world);
            }
        }));
    }
}

/// What the events write, without the sequences that place it.
fn written(events: &[Event]) -> Vec<String> {
    let bytes: Vec<u8> = events
        .iter()
        .flat_map(|event| match event {
            Event::Output(bytes) | Event::Paint { bytes, .. } => bytes.clone(),
            _ => Vec::new(),
        })
        .collect();
    let text = String::from_utf8_lossy(&bytes).into_owned();
    let mut rows = Vec::new();
    for (at, part) in text.split('\x1b').enumerate() {
        // Behind the escape character: parameters, then one letter.
        let rest = match part.find(|c: char| c.is_ascii_alphabetic()) {
            Some(end) if at > 0 => &part[end + 1..],
            _ => part,
        };
        let shown = rest
            .split('\n')
            .map(str::trim)
            .filter(|row| !row.is_empty());
        rows.extend(shown.map(str::to_owned));
    }
    rows
}

fn gaps(events: &[Event]) -> Vec<Gap> {
    let gaps = events.iter().filter_map(|event| match event {
        Event::Gap(gap) => Some(*gap),
        _ => None,
    });
    gaps.collect()
}

fn lines(from: usize, to: usize) -> Vec<String> {
    (from..to).map(|n| format!("line {n}")).collect()
}

#[test]
fn a_first_look_finds_the_width_and_reads_everything() {
    let mut bench = Bench::new(30);
    let seen = bench.look();
    assert!(seen.complete);
    assert_eq!(seen.events[0], Event::Size { cols: 40, rows: 6 });
    assert_eq!(written(&seen.events), lines(0, 30));
}

#[test]
fn a_changed_row_takes_one_question() {
    let mut bench = Bench::new(4);
    bench.look();
    bench.fake.world().pane().print("line 4");
    let before = bench.fake.world().asked.len();
    let seen = bench.look();
    // The view, which the session takes from its list, and the screen.
    assert_eq!(bench.fake.world().asked.len() - before, 2);
    assert_eq!(written(&seen.events), ["line 4"]);
}

#[test]
fn a_line_between_two_answers_is_read_again() {
    let mut bench = Bench::new(30);
    bench.look();
    bench.fake.world().pane().print("line 30");
    // Something scrolls after the text, before the screen, and never again.
    bench.before("pane.read", 1, |world| {
        for n in 31..33 {
            world.pane().print(&format!("line {n}"));
        }
    });
    let mut rows = written(&bench.look().events);
    bench.fake.world().before = None;
    rows.extend(written(&bench.look().events));
    rows.dedup();
    assert_eq!(rows, lines(30, 33));
}

#[test]
fn a_program_that_never_stands_still_loses_nothing() {
    let mut bench = Bench::new(30);
    bench.look();
    let mut rows = lines(0, 30);
    let mut next = 30;
    bench.fake.world().before = Some(Box::new(move |_, world| {
        for _ in 0..4 {
            world.pane().print(&format!("line {next}"));
            next += 1;
        }
    }));
    for _ in 0..20 {
        let seen = bench.look();
        assert_eq!(gaps(&seen.events), []);
        rows.extend(written(&seen.events));
    }
    bench.fake.world().before = None;
    let last = bench.look();
    assert!(last.complete);
    rows.extend(written(&last.events));
    let mut told: Vec<usize> = rows
        .iter()
        .filter_map(|row| row.strip_prefix("line ")?.parse().ok())
        .collect();
    told.sort_unstable();
    told.dedup();
    let end = told.last().map_or(0, |last| last + 1);
    assert!(end > 100);
    assert_eq!(told, (0..end).collect::<Vec<usize>>());
}

#[test]
fn a_resize_is_found_by_its_height_or_by_a_row_too_wide() {
    let mut bench = Bench::new(30);
    bench.look();
    {
        let mut world = bench.fake.world();
        let pane = world.pane();
        (pane.cols, pane.rows) = (25, 9);
        pane.print("line 30");
    }
    let seen = bench.look();
    assert_eq!(seen.events[0], Event::Size { cols: 25, rows: 9 });
    assert!(seen.events.iter().any(|event| {
        matches!(
            event,
            Event::Paint {
                reason: PaintReason::Redrawn,
                ..
            }
        )
    }));
    assert_eq!(gaps(&seen.events), []);
    // Wider, at the same height: nothing says so until a row needs it.
    {
        let mut world = bench.fake.world();
        let pane = world.pane();
        pane.cols = 60;
        pane.print(&"wide ".repeat(11));
    }
    let seen = bench.look();
    assert_eq!(seen.events[0], Event::Size { cols: 60, rows: 9 });
    // Narrower: the last column is not there any more.
    {
        let mut world = bench.fake.world();
        let pane = world.pane();
        pane.cols = 30;
        for n in 40..60 {
            pane.print(&format!("line {n}"));
        }
    }
    let seen = bench.look();
    assert_eq!(seen.events[0], Event::Size { cols: 30, rows: 9 });
}

#[test]
fn a_window_scrolled_back_does_not_become_the_screen() {
    let mut bench = Bench::new(30);
    bench.look();
    {
        let mut world = bench.fake.world();
        let pane = world.pane();
        pane.offset = 10;
        pane.print("line 30");
        // Then the program clears what is below, so the screen ends blank.
        let rows = pane.lines.len();
        for row in &mut pane.lines[rows - 3..] {
            row.0.clear();
        }
    }
    let seen = bench.look();
    assert_eq!(gaps(&seen.events), []);
    let shown: Vec<String> = bench.pane.rows().iter().map(Row::text).collect();
    assert_eq!(shown, ["line 25", "line 26", "line 27", "", "", ""]);
}

#[test]
fn dropped_history_is_read_whole_and_searched() {
    let mut bench = Bench::new(200);
    bench.look();
    {
        let mut world = bench.fake.world();
        let pane = world.pane();
        pane.lines.drain(..150);
        for n in 200..210 {
            pane.print(&format!("line {n}"));
        }
    }
    let seen = bench.look();
    assert_eq!(
        (gaps(&seen.events), written(&seen.events)),
        (vec![], lines(200, 210))
    );
    // This time everything known is gone.
    {
        let mut world = bench.fake.world();
        let pane = world.pane();
        for n in 210..400 {
            pane.print(&format!("line {n}"));
        }
        pane.lines.drain(..200);
    }
    let seen = bench.look();
    let told = gaps(&seen.events);
    assert_eq!(
        (told.len(), told[0].cause, told[0].lines),
        (1, GapCause::FellBehind, None)
    );
}
