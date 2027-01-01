use super::{
    super::{
        Screen,
        fake::{self, NOW, Wish, uid},
        tests::{COMPACT, WIDE, bounds, open, settle, tap, window},
    },
    *,
};
use crate::shell::style::metric;
use gpui::{Modifiers, TestAppContext, point, px};

fn names() -> Names {
    Names::of(&fake::night(), Zone::Fixed(0))
}

#[test]
fn the_headline_has_the_usual_numbers_also_at_zero() {
    let lines = headline(&fake::full(), &names(), fake::ZONE);
    let numbers: Vec<_> = lines
        .iter()
        .map(|line| (line.outcome, line.count))
        .collect();
    assert_eq!(
        numbers,
        [
            (Outcome::Unwatched, 1),
            (Outcome::Waits, 3),
            (Outcome::Failed, 2),
            (Outcome::Stopped, 1),
            (Outcome::Finished, 11),
            (Outcome::Working, 2),
        ]
    );
    // Since when, why and for how long stand beside the names.
    assert_eq!(
        lines[0].names,
        ["api-lead from 01:12 to 03:20 (2 h 08 min)"]
    );
    assert_eq!(
        lines[1].names,
        [
            "api-tests (since 02:14)",
            "web-login (since 04:31)",
            "schema (since 00:47)"
        ]
    );
    assert_eq!(
        lines[2].names,
        [
            "build-ios (xcodebuild failed with 2 errors)",
            "lint (exit code 101)"
        ]
    );

    let mut rare = fake::full();
    rare.counts = yebisu_recall::report::Counts {
        ended: 1,
        unknown: 2,
        ..Default::default()
    };
    rare.rows.clear();
    let lines = headline(&rare, &names(), fake::ZONE);
    assert_eq!(lines.len(), 8);
    assert!(lines.iter().all(|line| line.names.is_empty()));
}

#[test]
fn rows_are_grouped_as_the_report_orders_them() {
    let mut report = fake::report();
    report.rows[19].unknown_since = Some(NOW);
    let groups = groups(&report);
    let shape: Vec<_> = groups
        .iter()
        .map(|group| (group.outcome, group.unknown, group.rows.clone()))
        .collect();
    assert_eq!(
        shape,
        [
            (Outcome::Unwatched, false, 0..1),
            (Outcome::Waits, false, 1..4),
            (Outcome::Failed, false, 4..6),
            (Outcome::Stopped, false, 6..7),
            (Outcome::Finished, false, 7..18),
            (Outcome::Working, false, 18..19),
            (Outcome::Working, true, 19..20),
        ]
    );
}

/// Every sentence of an open task is a touch target.
#[gpui::test]
fn every_fact_has_its_line(cx: &mut TestAppContext) {
    for size in [WIDE, COMPACT] {
        let (view, cx, _) = window(cx, size);
        open(&view, cx, Screen::Report);
        let rows = fake::full().report.rows;
        view.update(cx, |this, cx| {
            (0..rows.len()).for_each(|task| this.open_task(task, true, cx));
        });
        cx.run_until_parked();
        for (row, task) in rows.iter().enumerate() {
            for fact in 0..task.facts.len() {
                let selector: &'static str = format!("night-fact-{row}-{fact}").leak();
                let target = bounds(cx, selector);
                assert!(
                    target.size.height >= px(metric::TOUCH),
                    "{selector} is {target:?}"
                );
            }
        }
        assert!(cx.debug_bounds("night-answered-1-0").is_some());
    }
}

/// It opens the moment that shows it, with its words marked.
#[gpui::test]
fn a_sentence_opens_its_evidence(cx: &mut TestAppContext) {
    for size in [WIDE, COMPACT] {
        let (view, cx, fake) = window(cx, size);
        open(&view, cx, Screen::Report);
        let _ = fake.wishes();
        // The first task stands below the numbers of a small window.
        view.update(cx, |this, cx| {
            let main = &this.shell.night.report.main;
            main.handle().scroll_to_top_of_item(3);
            cx.notify();
        });
        settle(&view, cx);
        tap(cx, "night-fact-1-0");
        let evidence = fake::report().rows[1].facts[0].evidence.clone();
        assert_eq!(
            fake.wishes(),
            [
                Wish::Player(uid(2)),
                Wish::Command(Command::SeekPlace {
                    place: evidence.place,
                    quote: Some(evidence.quote.into()),
                }),
            ]
        );
        assert!(cx.debug_bounds("night-player").is_some());
    }
}

/// What a reader asks first is answered without a touch: the numbers with their
/// names, times and reasons stand on the first screen.
#[gpui::test]
fn the_first_screen_has_all_the_numbers(cx: &mut TestAppContext) {
    for size in [WIDE, (834., 1194.), COMPACT] {
        let (view, cx, _) = window(cx, size);
        open(&view, cx, Screen::Report);
        let screen = bounds(cx, "night-report");
        for number in 0..6 {
            let selector: &'static str = format!("night-number-{number}").leak();
            let line = bounds(cx, selector);
            assert!(
                line.bottom() <= screen.bottom(),
                "{selector} at {size:?}: {line:?} in {screen:?}"
            );
        }
        assert!(cx.debug_bounds("night-tests").is_some());
    }
}

/// Thirteen facts take less room than the window, and a touch shows them all.
#[gpui::test]
fn a_touch_on_its_head_opens_a_task(cx: &mut TestAppContext) {
    for size in [WIDE, COMPACT] {
        let (view, cx, fake) = window(cx, size);
        open(&view, cx, Screen::Report);
        let block = "night-task-7";
        let closed = bounds(cx, block).size.height;
        assert!(closed < px(size.1 / 2.), "{closed:?} at {size:?}");
        // Its closing words are in one piece, no more than three lines high.
        let words = bounds(cx, "night-fact-7-2").size.height;
        assert!(words < px(4. * 22.), "{words:?} at {size:?}");
        assert!(cx.debug_bounds("night-fact-7-3").is_none());
        view.update(cx, |this, cx| {
            let main = this.shell.night.report.main.handle();
            main.scroll_to_top_of_item(6);
            cx.notify();
        });
        settle(&view, cx);
        let head = bounds(cx, "night-more-7");
        assert!(head.size.height >= px(metric::TOUCH));
        let _ = fake.wishes();
        tap(cx, "night-more-7");
        assert!(bounds(cx, block).size.height > closed);
        for fact in 2..8 {
            let point: &'static str = format!("night-fact-7-{fact}").leak();
            let _ = bounds(cx, point);
        }
        // It stays open when the next report comes, and a touch closes it.
        fake.set_night(Some(fake::night()));
        settle(&view, cx);
        assert!(cx.debug_bounds("night-fact-7-3").is_some());
        tap(cx, "night-more-7");
        assert_eq!(bounds(cx, block).size.height, closed);
        assert_eq!(fake.wishes(), [], "nothing was opened above");
        // A task with nothing more to say has nothing to open.
        assert!(cx.debug_bounds("night-more-5").is_none());
    }
}

#[gpui::test]
fn the_arrows_open_and_close_the_chosen_task(cx: &mut TestAppContext) {
    let (view, cx, _) = window(cx, WIDE);
    open(&view, cx, Screen::Report);
    let chosen = |view: &gpui::Entity<Smoke>, cx: &mut gpui::VisualTestContext| {
        view.read_with(cx, |this, _| this.shell.night.report.chosen)
    };
    cx.simulate_keystrokes("right");
    assert!(
        cx.debug_bounds("night-fact-7-3").is_none(),
        "none is chosen"
    );
    view.update(cx, |this, _| {
        this.shell.night.report.chosen = Some((7, Key::Fact(2)));
    });
    cx.simulate_keystrokes("right down down");
    settle(&view, cx);
    assert_eq!(chosen(&view, cx), Some((7, Key::Fact(4))));
    assert!(cx.debug_bounds("night-fact-7-4").is_some());
    // The fourth point is not there any more: the first line takes its place.
    cx.simulate_keystrokes("left");
    settle(&view, cx);
    assert_eq!(chosen(&view, cx), Some((7, Key::Fact(0))));
}

/// Git and the records are one line each until somebody asks.
#[gpui::test]
fn git_is_folded_at_the_end(cx: &mut TestAppContext) {
    for size in [WIDE, COMPACT] {
        let (view, cx, _) = window(cx, size);
        open(&view, cx, Screen::Report);
        let last = bounds(cx, "night-task-19");
        for (part, lines) in [
            ("night-git", "night-git-lines"),
            ("night-records", "night-records-lines"),
        ] {
            let head = bounds(cx, part);
            assert!(head.top() > last.bottom() && head.size.height >= px(metric::TOUCH));
            assert!(cx.debug_bounds(lines).is_none());
        }
        view.update(cx, |this, cx| {
            let main = &this.shell.night.report.main;
            main.handle().scroll_to_top_of_item(9);
            cx.notify();
        });
        settle(&view, cx);
        tap(cx, "night-git");
        assert!(cx.debug_bounds("night-git-lines").is_some());
        assert!(cx.debug_bounds("night-records-lines").is_none());
        tap(cx, "night-git");
        assert!(cx.debug_bounds("night-git-lines").is_none());
    }
}

/// A recorder of 2026 sends no lists, and its night is shown as before.
#[gpui::test]
fn a_night_of_an_older_recorder_is_shown(cx: &mut TestAppContext) {
    let (view, cx, fake) = window(cx, WIDE);
    let mut night = fake::night();
    let report = Arc::new(FullReport {
        report: fake::report(),
        ..FullReport::default()
    });
    night.hosts[0].report = Some(Arc::clone(&report));
    night.joined = report;
    fake.set_night(Some(night));
    open(&view, cx, Screen::Report);
    for shown in ["night-number-0", "night-task-19", "night-fact-7-0"] {
        let _ = bounds(cx, shown);
    }
    for absent in ["night-git", "night-records", "night-more-7"] {
        assert!(cx.debug_bounds(absent).is_none(), "{absent}");
    }
}

#[gpui::test]
fn a_number_goes_to_its_tasks(cx: &mut TestAppContext) {
    let (view, cx, _) = window(cx, WIDE);
    open(&view, cx, Screen::Report);
    // Finished: far below.
    let report = bounds(cx, "night-report");
    assert!(bounds(cx, "night-task-7").top() > report.bottom());
    tap(cx, "night-number-4");
    settle(&view, cx);
    let task = bounds(cx, "night-task-7");
    assert!(
        task.top() >= report.top() && task.bottom() <= report.bottom(),
        "{task:?}"
    );
}

#[gpui::test]
fn a_period_is_asked_for_at_once(cx: &mut TestAppContext) {
    let (view, cx, fake) = window(cx, WIDE);
    open(&view, cx, Screen::Report);
    let hours = |hours: u64| Moment(NOW.0 - hours * 3_600_000);
    let _ = fake.wishes();
    tap(cx, "night-period-1");
    tap(cx, "night-period-3");
    tap(cx, "night-period-0");
    tap(cx, "night-refresh");
    assert_eq!(
        fake.wishes(),
        [
            Wish::Report(hours(3), NOW),
            Wish::Report(hours(24), NOW),
            Wish::Report(fake::FROM, NOW),
            Wish::Report(fake::FROM, NOW),
        ]
    );
}

#[gpui::test]
fn a_touch_on_a_lane_opens_that_moment(cx: &mut TestAppContext) {
    let (view, cx, fake) = window(cx, WIDE);
    open(&view, cx, Screen::Report);
    let lane = bounds(cx, "night-lane-3");
    assert_eq!(lane.size.height, px(metric::TOUCH));
    let _ = fake.wishes();
    // The right edge of the lane is the end of the night.
    cx.simulate_click(
        point(lane.right() - px(metric::SMALL_INSET), lane.center().y),
        Modifiers::default(),
    );
    cx.run_until_parked();
    let wishes = fake.wishes();
    let [Wish::Player(opened), Wish::Command(Command::Seek(at))] = wishes.as_slice() else {
        panic!("{wishes:?}");
    };
    assert_eq!(*opened, uid(4));
    assert!(NOW.since(*at) < 60_000, "{at:?}");
}

#[gpui::test]
fn a_host_that_waits_can_be_tried_again(cx: &mut TestAppContext) {
    let (view, cx, fake) = window(cx, WIDE);
    open(&view, cx, Screen::Report);
    let _ = fake.wishes();
    assert!(
        cx.debug_bounds("night-retry-0").is_none(),
        "it is being synced"
    );
    view.update(cx, |this, cx| {
        let side = &this.shell.night.report.side;
        side.handle().scroll_to_bottom();
        cx.notify();
    });
    settle(&view, cx);
    tap(cx, "night-retry-1");
    assert_eq!(fake.wishes(), [Wish::Retry("me@dev-box".into())]);
}

/// The key of the copies is gone: only the owner's touch deletes them.
#[gpui::test]
fn copies_without_a_key_are_fetched_again_on_request(cx: &mut TestAppContext) {
    let (view, cx, fake) = window(cx, COMPACT);
    let mut state = fake::state();
    state.shelf = crate::recordings::state::Shelf::KeyLost;
    fake.set_state(state);
    fake.set_night(None);
    open(&view, cx, Screen::Report);
    let _ = fake.wishes();
    tap(cx, "night-start-over");
    assert_eq!(fake.wishes(), [Wish::StartOver]);
}

/// Without any report the screen still says what it knows about each host.
#[gpui::test]
fn the_screen_is_useful_before_the_first_report(cx: &mut TestAppContext) {
    let (view, cx, fake) = window(cx, COMPACT);
    fake.set_night(None);
    open(&view, cx, Screen::Report);
    assert!(cx.debug_bounds("night-numbers").is_none());
    assert!(cx.debug_bounds("night-retry-1").is_some());
    // Asked, and no host has answered: no zeros that nobody counted.
    let mut asking = fake::night();
    for host in &mut asking.hosts {
        host.report = None;
        host.asking = true;
    }
    asking.joined = Arc::default();
    fake.set_night(Some(asking));
    settle(&view, cx);
    assert!(cx.debug_bounds("night-numbers").is_none());
    // It is drawn as soon as it comes.
    fake.set_night(Some(fake::night()));
    settle(&view, cx);
    assert!(cx.debug_bounds("night-number-0").is_some());
}
