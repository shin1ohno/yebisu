//! What the owner chose stays what opens, whatever arrives meanwhile, and the
//! keys that reach what a finger reaches.
use super::{
    fake::{self, Fake, NOW},
    tests::{WIDE, bounds, finger, open, settle, tap, window},
    *,
};
use crate::recordings::Found;
use gpui::{Entity, Modifiers, MouseButton, TestAppContext, TouchPhase, VisualTestContext, px};

/// Searches, and shows all but the three newest hits. Returns the whole answer.
fn searching(view: &Entity<Smoke>, cx: &mut VisualTestContext, fake: &Fake) -> Found {
    open(view, cx, Screen::Search);
    cx.simulate_input("cargo");
    let generation = view.read_with(cx, |this, _| this.night_generation());
    let whole = fake::found("cargo", generation, 40, true);
    let first = Found {
        hits: whole.hits[3..].to_vec().into(),
        complete: false,
        ..whole.clone()
    };
    fake.set_found(first);
    settle(view, cx);
    whole
}

fn chosen(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> String {
    view.read_with(cx, |this, _| {
        let search = &this.shell.night.search;
        let hit = search.hit(search.chosen);
        hit.map_or_else(String::new, |hit| hit.text.to_string())
    })
}

fn is_open(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> bool {
    view.read_with(cx, |this, _| this.shell.night.above.is_some())
}

#[gpui::test]
fn the_chosen_hit_stays_chosen_while_newer_ones_come(cx: &mut TestAppContext) {
    let (view, cx, fake) = window(cx, WIDE);
    let whole = searching(&view, cx, &fake);
    cx.simulate_keystrokes("down down");
    let before = chosen(&view, cx);
    assert!(before.contains("in line 5,"), "{before}");
    fake.set_found(whole);
    settle(&view, cx);
    assert_eq!(chosen(&view, cx), before);
    cx.simulate_keystrokes("down up enter");
    cx.run_until_parked();
    assert_eq!(chosen(&view, cx), before);
    assert!(is_open(&view, cx));
}

#[gpui::test]
fn who_chose_nothing_sees_the_newest(cx: &mut TestAppContext) {
    let (view, cx, fake) = window(cx, WIDE);
    let whole = searching(&view, cx, &fake);
    fake.set_found(whole);
    settle(&view, cx);
    assert!(chosen(&view, cx).contains("in line 0,"));
}

#[gpui::test]
fn a_list_that_was_scrolled_stays_where_it_is(cx: &mut TestAppContext) {
    let (view, cx, fake) = window(cx, WIDE);
    let whole = searching(&view, cx, &fake);
    let handle = view.read_with(cx, |this, _| {
        this.shell.night.search.list.0.borrow().base_handle.clone()
    });
    handle.set_offset(gpui::point(px(0.), px(-130.)));
    settle(&view, cx);
    fake.set_found(whole);
    settle(&view, cx);
    // Three rows more stand above.
    let expected = -130. - 3. * search_view::ROW;
    assert_eq!(f32::from(handle.offset().y), expected);
}

#[gpui::test]
fn what_was_pressed_opens_although_the_list_grew(cx: &mut TestAppContext) {
    for touches in [false, true] {
        let (view, cx, fake) = window(cx, WIDE);
        let whole = searching(&view, cx, &fake);
        let at = bounds(cx, "night-hit-1").center();
        let (x, y) = (f32::from(at.x), f32::from(at.y));
        if touches {
            finger(cx, TouchPhase::Started, x, y);
        } else {
            cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
        }
        fake.set_found(whole);
        settle(&view, cx);
        if touches {
            finger(cx, TouchPhase::Ended, x, y);
        } else {
            cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::default());
        }
        cx.run_until_parked();
        assert!(is_open(&view, cx), "touch {touches}");
        let opened = chosen(&view, cx);
        assert!(opened.contains("in line 4,"), "touch {touches}: {opened}");
        // The rest of the answer is listed then, and the hit is still chosen.
        settle(&view, cx);
        assert_eq!(chosen(&view, cx), opened);
        let rows = view.read_with(cx, |this, _| this.shell.night.search.rows.len());
        assert_eq!(rows, 40);
    }
}

#[gpui::test]
fn the_keys_scroll_the_report_and_open_a_sentence(cx: &mut TestAppContext) {
    let (view, cx, _) = window(cx, WIDE);
    open(&view, cx, Screen::Report);
    let offset = |view: &Entity<Smoke>, cx: &mut VisualTestContext| {
        settle(view, cx);
        view.read_with(cx, |this, _| {
            f32::from(this.shell.night.report.main.handle().offset().y)
        })
    };
    cx.simulate_keystrokes("pagedown");
    let page = offset(&view, cx);
    assert!(page < -100., "{page}");
    cx.simulate_keystrokes("end");
    let end = offset(&view, cx);
    cx.simulate_keystrokes("space");
    assert!(end < page && offset(&view, cx) == end);
    cx.simulate_keystrokes("home");
    assert_eq!(offset(&view, cx), 0.);

    // Return opens nothing that nobody chose.
    cx.simulate_keystrokes("enter");
    assert!(!is_open(&view, cx));
    for _ in 0..24 {
        cx.simulate_keystrokes("down");
        settle(&view, cx);
    }
    let (chosen, main) = view.read_with(cx, |this, _| {
        let report = &this.shell.night.report;
        (report.chosen, report.main.handle().bounds())
    });
    let (task, fact) = chosen.unwrap_or_else(|| panic!("nothing is chosen"));
    let row = bounds(cx, format!("night-fact-{task}-{fact}").leak());
    assert!(
        row.top() >= main.top() && row.bottom() <= main.bottom(),
        "{row:?} in {main:?}"
    );
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(is_open(&view, cx));
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    let after = view.read_with(cx, |this, _| this.shell.night.report.chosen);
    assert_eq!(after, chosen);
}

#[gpui::test]
fn the_keys_scroll_a_text_and_turn_its_pages(cx: &mut TestAppContext) {
    let (view, cx, fake) = window(cx, WIDE);
    open(&view, cx, Screen::Search);
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            let place = yebisu_recall::model::Place {
                uid: fake::uid(1),
                at: NOW,
                seq: 1,
            };
            this.open_text(place, None, window, cx);
        });
    });
    let mut page = fake::page(fake.latest(), 300, 0, "words");
    (page.first, page.last) = (true, false);
    fake.set_page(page);
    settle(&view, cx);
    let _ = fake.wishes();
    let turns = || {
        let wishes = fake.wishes();
        let turns = wishes.iter();
        turns
            .filter(|wish| matches!(wish, fake::Wish::Turn(_)))
            .count()
    };
    cx.simulate_keystrokes("down pagedown");
    settle(&view, cx);
    assert_eq!(turns(), 0);
    for _ in 0..60 {
        cx.simulate_keystrokes("pagedown");
        settle(&view, cx);
    }
    assert_eq!(turns(), 1, "the next page is asked for once");
}

#[gpui::test]
fn words_that_are_on_no_screen_are_said_to_be_so(cx: &mut TestAppContext) {
    let (view, cx, fake) = window(cx, WIDE);
    open(&view, cx, Screen::Report);
    tap(cx, "night-fact-1-0");
    let mut picture = fake::picture(fake::at(100), fake.latest());
    picture.marks = Arc::default();
    (picture.gap, picture.hole, picture.skipped) = (None, None, None);
    for missed in [true, false] {
        picture.missed = missed;
        fake.set_picture(picture.clone());
        settle(&view, cx);
        let note = bounds(cx, "night-time-note").size.height;
        assert_eq!(note > px(10.), missed, "{note:?}");
    }
}
