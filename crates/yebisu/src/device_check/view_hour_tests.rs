//! The card of an hour of gestures, by touch: every way on has a button that a
//! finger reaches, also in a narrow window above a keyboard, and the card keeps
//! off what the gesture is about.
use super::{
    page::{own_host, types},
    *,
};
use crate::device_check::view_model::{Setup, Turn};
use serde_json::{Value, json};
use yebisu_check::{catalog::Catalog, session::Unsettled};

fn catalog_of(gestures: Value) -> Catalog {
    let text = json!({"id": "hour", "stages": [{"id": "s", "title": "外付けキーボードで打つ",
        "setup": ["キーボードをつなぎます。"]}], "gestures": gestures});
    Catalog::parse(&text.to_string()).unwrap_or_else(|error| panic!("{error}"))
}

/// As long as the catalog lets a gesture be.
fn long(id: &str) -> Value {
    json!({"id": id, "stage": "s", "title": "文を変換し、途中の文節を選ぶ", "steps": [
            "下の文を打ってスペースで変換し、右の矢印キーで「日本語を」を選びます。",
            "スペースで候補を出し、場所を見てから Return で確定します。"],
        "text": "きょうはにほんごをにゅうりょくする", "seconds": 30, "claims": [
            {"items": [format!("i/{id}")], "say": format!("{id} が届く"), "source": "hand",
             "checks": [{"check": "receives", "stream": id}]}]})
}

fn turn_of(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Turn {
    draw(view, cx);
    view.update(cx, |this, _| match &this.device_check.card {
        Some(Card::Step(step)) => step.turn.clone(),
        other => panic!("no step: {other:?}"),
    })
}

fn inside(inner: Bounds<Pixels>, outer: Bounds<Pixels>) -> bool {
    inner.left() >= outer.left()
        && inner.right() <= outer.right()
        && inner.top() >= outer.top()
        && inner.bottom() <= outer.bottom()
}

/// A finger on a button of a page, once the page takes touches.
fn on_page(view: &Entity<Smoke>, cx: &mut VisualTestContext, button: &'static str) {
    wait(view, cx, "the page's buttons", |this| {
        match &this.device_check.card {
            Some(Card::Start(start)) => start.ready,
            Some(Card::Summary(summary)) => summary.ready,
            _ => false,
        }
    });
    draw(view, cx);
    finger(cx, button);
    draw(view, cx);
}

#[gpui::test]
fn a_narrow_window_above_a_keyboard_has_every_button_and_room_to_read(cx: &mut TestAppContext) {
    let bench = Bench::new("view-375");
    let (view, cx, _wire) = composing(&bench, "type", cx);
    cx.simulate_resize(size(px(375.), px(700.)));
    view.update(cx, |this, _| {
        this.shell.fit.insets = Some(WindowInsets {
            safe_area: Edges {
                top: px(20.),
                bottom: px(20.),
                ..Edges::default()
            },
            ime: Edges {
                bottom: px(290.),
                ..Edges::default()
            },
            ..WindowInsets::default()
        });
    });
    let (card, row) = card_and_row(&view, cx);
    assert!(clear(card, row), "{card:?} over {row:?}");
    assert!(card.bottom() <= px(410.), "above the keyboard: {card:?}");
    for button in [
        "device-check-nothing",
        "device-check-cannot",
        "device-check-again",
        "device-check-pause",
        "device-check-move",
        "device-check-shrink",
    ] {
        let drawn = bounds(cx, button);
        assert!(inside(drawn, card), "{button}: {drawn:?} in {card:?}");
        assert!(drawn.size.width >= px(44.) && drawn.size.height >= px(44.));
    }
    // What to do is read without a finger on the card.
    let actions = bounds(cx, "device-check-nothing");
    let steps = bounds(cx, "device-check-steps");
    assert!(
        steps.top() >= card.top() && steps.bottom() <= actions.top(),
        "{steps:?} above {actions:?}"
    );
}

/// 「操作したのに反応がない」 stands apart from the two buttons an owner in a hurry
/// could take it for, and a second tap meets none of those that come after it.
#[gpui::test]
fn nothing_happened_has_a_button_of_its_own(cx: &mut TestAppContext) {
    let bench = Bench::new("view-nothing");
    let (view, cx, wire) = composing(&bench, "type", cx);
    let before = untouched(&view, cx);
    reached(&view, cx, &wire);
    let (nothing, cannot, again) = (
        bounds(cx, "device-check-nothing"),
        bounds(cx, "device-check-cannot"),
        bounds(cx, "device-check-again"),
    );
    assert!(
        nothing.right() + px(40.) < cannot.left() && cannot.right() <= again.left(),
        "{nothing:?} {cannot:?} {again:?}"
    );
    finger(cx, "device-check-nothing");
    assert_eq!(
        turn_of(&view, cx),
        Turn::Unsettled(Unsettled::Nothing),
        "nobody typed anything"
    );
    assert!(cx.debug_bounds("device-check-nothing").is_none());
    for after in [
        "device-check-cannot",
        "device-check-again",
        "device-check-keep",
    ] {
        let button = bounds(cx, after);
        assert!(!button.contains(&nothing.center()), "{after}: {button:?}");
    }
    // Like every button of the card.
    assert_eq!(untouched(&view, cx), before);
    assert_eq!(reached(&view, cx, &wire), Vec::<String>::new());
    finger(cx, "device-check-keep");
    draw(&view, cx);
    let now = view.update(cx, |this, _| this.device_check.run().and_then(Run::drawn));
    assert_eq!(now.map(|drawn| drawn.0), Some("look".to_owned()));
}

#[gpui::test]
fn the_bar_shows_the_part_of_the_hour_that_is_done(cx: &mut TestAppContext) {
    let bench = Bench::new("view-bar");
    let many: Vec<Value> = (0..120).map(|at| long(&format!("g{at}"))).collect();
    let (view, cx) = bench.launch(catalog_of(json!(many)), cx);
    first_turn(&view, cx);
    draw(&view, cx);
    let share = |cx: &mut VisualTestContext| {
        bounds(cx, "device-check-progress-done").size.width
            / bounds(cx, "device-check-progress").size.width
    };
    assert_eq!(share(cx), 0.);
    for _ in 0..30 {
        press(&view, cx, Press::Cannot("今日は時間がない"));
    }
    draw(&view, cx);
    assert!((share(cx) - 0.25).abs() < 0.01, "{}", share(cx));
}

/// Pause, use the terminal, and come back: each with one tap.
#[gpui::test]
fn a_pause_is_one_tap_and_so_is_the_way_back(cx: &mut TestAppContext) {
    let bench = Bench::new("view-pause");
    let (view, cx) = bench.launch(option_catalog(), cx);
    let wire = own_host(&view, cx);
    first_turn(&view, cx);
    draw(&view, cx);
    finger(cx, "device-check-pause");
    on_page(&view, cx, "device-check-normal");
    assert!(cx.debug_bounds("device-check-sheet").is_none());
    let pill = bounds(cx, "device-check-pill");
    assert!(
        pill.size.height <= px(48.) && pill.size.width <= px(240.),
        "{pill:?}"
    );
    // The terminal is the owner's again, after the tap that says so.
    assert_eq!(types(&view, cx, &wire), 0);
    finger(cx, "terminal-input");
    assert!(types(&view, cx, &wire) >= 4);
    draw(&view, cx);
    finger(cx, "device-check-pill");
    draw(&view, cx);
    assert_eq!(types(&view, cx, &wire), 0, "under the page");
    on_page(&view, cx, "device-check-continue");
    bounds(cx, "device-check-ready");
}

/// What cannot be taken back asks once more.
#[gpui::test]
fn the_end_asks_before_it_ends(cx: &mut TestAppContext) {
    let bench = Bench::new("view-end");
    let (view, cx) = bench.launch(catalog_of(json!([long("a"), long("b")])), cx);
    first_turn(&view, cx);
    received("x");
    draw(&view, cx);
    finger(cx, "device-check-keep");
    draw(&view, cx);
    finger(cx, "device-check-pause");
    for button in ["device-check-end", "device-check-begin"] {
        on_page(&view, cx, button);
        assert!(cx.debug_bounds("device-check-continue").is_none());
        finger(cx, "device-check-back");
        draw(&view, cx);
        bounds(cx, "device-check-continue");
    }
    on_page(&view, cx, "device-check-end");
    finger(cx, "device-check-end-now");
    draw(&view, cx);
    bounds(cx, "device-check-close");
    // The failure is on the last page too, and a tap does it again.
    on_page(&view, cx, "device-check-redo-0");
    view.update(cx, |this, _| {
        let card = &this.device_check.card;
        let Some(Card::Setup(Setup { drawn, .. })) = card else {
            panic!("no setup page: {card:?}");
        };
        assert_eq!(*drawn, Some(("a".to_owned(), 2)));
    });
}

fn part(part: &str, rect: (f32, f32, f32, f32)) -> Bounds<Pixels> {
    let (name, (x, y, w, h)) = (part.to_owned(), rect);
    tap::record(move || Event::Drawn {
        part: name,
        field: None,
        text: None,
        on: None,
        rect: Some(Rect { x, y, w, h }),
        whole: true,
        covered: false,
        cells: Vec::new(),
    });
    Bounds::new(point(px(x), px(y)), size(px(w), px(h)))
}

/// A gesture about the palette and the rows of the sidebar.
fn about_parts() -> Catalog {
    let drawn = |part: &str| json!({"check": "seen", "times": {"at_least": 1}, "what": {"is": "drawn", "part": part}});
    catalog_of(json!([
        {"id": "parts", "stage": "s", "title": "g", "steps": ["."], "seconds": 30, "claims": [
            {"items": ["i/1"], "say": "s", "source": "hand", "checks": [
                drawn("palette"), drawn("row:*"),
                {"check": "seen", "times": {"at_least": 1}, "what": {"is": "image_pasted"}}]}]},
        long("plain")]))
}

#[gpui::test]
fn the_card_keeps_off_the_parts_that_the_gesture_is_about(cx: &mut TestAppContext) {
    let bench = Bench::new("view-parts");
    let (view, cx) = bench.launch(about_parts(), cx);
    first_turn(&view, cx);
    draw(&view, cx);
    let middle = bounds(cx, "device-check-card");
    // Where the card lies, and what is none of its business there.
    let (x, y) = (f32::from(middle.left()), f32::from(middle.top()));
    part("status_line", (x, y, 300., 40.));
    draw(&view, cx);
    assert_eq!(bounds(cx, "device-check-card"), middle);
    let rows = part("row:h1/s1", (0., 0., x + 30., 1000.));
    draw(&view, cx);
    let beside = bounds(cx, "device-check-card");
    assert!(!beside.intersects(&rows), "{beside:?} over {rows:?}");
    let palette = part("palette", (x, 500., 700., 500.));
    draw(&view, cx);
    let above = bounds(cx, "device-check-card");
    assert!(
        !above.intersects(&rows) && !above.intersects(&palette),
        "{above:?}"
    );
    // No room at all: a pill, which the owner may open all the same.
    part("palette", (0., 60., 1200., 940.));
    draw(&view, cx);
    for _ in 0..2 {
        bounds(cx, "device-check-pill");
        finger(cx, "device-check-pill");
        draw(&view, cx);
        bounds(cx, "device-check-card");
        finger(cx, "device-check-shrink");
        draw(&view, cx);
    }
    // Another gesture is about something else.
    press(&view, cx, Press::Cannot("今日は時間がない"));
    owners_turn(&view, cx);
    draw(&view, cx);
    assert_eq!(bounds(cx, "device-check-card").left(), middle.left());
}

#[test]
fn many_reasons_of_one_gesture_are_counted_and_not_listed() {
    let shown = [0, 1, 5, 6, 33].map(pages::listed);
    assert_eq!(shown, [0, 1, 5, 4, 4]);
}

/// A list of failures as long as a bad hour makes it stays on its page. Its last row
/// can be reached, and the way out is in sight without that.
#[gpui::test]
fn a_long_list_of_failures_scrolls_on_its_page(cx: &mut TestAppContext) {
    let bench = Bench::new("view-list");
    let many: Vec<Value> = (0..40).map(|at| long(&format!("g{at}"))).collect();
    let (view, cx) = bench.launch(catalog_of(json!(many)), cx);
    first_turn(&view, cx);
    for _ in 0..40 {
        received("x");
        draw(&view, cx);
        press(&view, cx, Press::Keep);
    }
    let window = size(px(375.), px(700.));
    cx.simulate_resize(window);
    draw(&view, cx);
    let page = bounds(cx, "device-check-sheet");
    assert!(page.bottom() <= window.height && page.right() <= window.width);
    let close = bounds(cx, "device-check-close");
    assert!(inside(close, page), "{close:?} in {page:?}");
    let last = bounds(cx, "device-check-redo-39");
    assert!(last.top() > page.bottom(), "the list is longer: {last:?}");
    let way = page.bottom() - last.bottom() - px(20.);
    for by in [way, -way] {
        cx.simulate_event(ScrollEvent {
            position: page.center(),
            delta: ScrollDelta::Pixels(point(px(0.), by)),
            modifiers: Modifiers::none(),
            touch_phase: TouchPhase::Moved,
            source: ScrollSource::Pointer,
        });
        draw(&view, cx);
        if by == way {
            let last = bounds(cx, "device-check-redo-39");
            assert!(inside(last, page), "{last:?} in {page:?}");
        }
    }
    on_page(&view, cx, "device-check-close");
    assert!(cx.debug_bounds("device-check-sheet").is_none());
}
