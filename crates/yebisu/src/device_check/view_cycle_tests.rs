//! What the card draws for a hand that is busy: the key of a cycle, the marks over a
//! text, the next step where the card has no room, answers side by side, and the
//! pictures that a question compares with.
use super::*;
use serde_json::{Value, json};
use yebisu_check::{
    catalog::Catalog,
    event::{Event, KeyPhase, Origin, Outcome, Rect, Spot},
};

fn catalog_of(gesture: Value) -> Catalog {
    let text = json!({"id": "c", "stages": [{"id": "s", "title": "s", "setup": []}],
        "gestures": [gesture]});
    Catalog::parse(&text.to_string()).unwrap_or_else(|error| panic!("{error}"))
}

fn drawn(part: &str, rect: Option<Rect>) {
    let part = part.to_owned();
    tap::record(|| Event::Drawn {
        part,
        field: None,
        text: None,
        on: None,
        rect,
        whole: true,
        covered: false,
        cells: Vec::new(),
    });
}

fn key(chord: &str) {
    let chord = chord.to_owned();
    tap::record(|| Event::Key {
        phase: KeyPhase::Up,
        chord,
        origin: Origin::Hardware,
        outcome: Outcome::Terminal,
        usage: None,
        characters: None,
    });
}

/// Begins the one gesture with the practice host `h1` on the screen.
fn begun<'a>(
    bench: &Bench,
    gesture: Value,
    cx: &'a mut TestAppContext,
) -> (
    Entity<Smoke>,
    &'a mut VisualTestContext,
    mpsc::Receiver<ClientMessage>,
) {
    let (view, cx) = bench.launch(catalog_of(gesture), cx);
    let wire = answer_dials(&view, cx);
    press(&view, cx, Press::Begin);
    owners_turn(&view, cx);
    draw(&view, cx);
    (view, cx, wire)
}

/// Two steps whose ends the record shows, and a part that fills the window.
fn steps() -> Value {
    json!({"id": "g", "stage": "s", "title": "g", "seconds": 30, "free_input": true,
        "prepare": [{"do": "open", "host": "h1"}],
        "steps": [
            {"say": "下の文を打って、スペースで変換します。", "done": {"is": "key", "chord": "space", "phase": "up"}},
            "Return を1回押して確定します。"],
        "claims": [{"items": ["i/1"], "say": "x", "source": "hand", "checks": [
            {"check": "follows", "first": {"is": "key", "chord": "space", "origin": "hardware"},
             "then": {"is": "drawn", "part": "palette"}},
            {"check": "receives", "stream": "x"}]}]})
}

/// Where the card has no room a strip lies there, and says the step that comes next.
#[gpui::test]
fn the_next_step_stays_readable_without_room_for_the_card(cx: &mut TestAppContext) {
    let bench = Bench::new("view-strip");
    let (view, cx, _wire) = begun(&bench, steps(), cx);
    bounds(cx, "device-check-card");
    let says = |view: &Entity<Smoke>, cx: &mut VisualTestContext| {
        view.update(cx, |this, _| match &this.device_check.card {
            Some(Card::Step(step)) => next(step).map(|next| match next {
                Next::Say(says) => says,
                Next::Round(round) => round.sign,
            }),
            other => panic!("{other:?}"),
        })
    };
    assert_eq!(
        says(&view, cx).as_deref(),
        Some("下の文を打って、スペースで変換します。")
    );
    drawn(
        "palette",
        Some(Rect {
            x: 0.,
            y: 0.,
            w: 1200.,
            h: 850.,
        }),
    );
    draw(&view, cx);
    assert!(cx.debug_bounds("device-check-card").is_none());
    let (strip, line) = (
        bounds(cx, "device-check-pill"),
        bounds(cx, "device-check-next"),
    );
    assert!(strip.top() >= px(850.), "{strip:?} beside the palette");
    assert_eq!(strip.size.width, px(STRIP_WIDTH));
    assert!(
        line.left() >= strip.left() && line.right() <= strip.right(),
        "{line:?} in {strip:?}"
    );
    assert!(
        line.top() >= strip.top() && line.bottom() <= strip.bottom(),
        "{line:?} in {strip:?}"
    );
    key("space");
    draw(&view, cx);
    assert_eq!(
        says(&view, cx).as_deref(),
        Some("Return を1回押して確定します。"),
        "the first one is done"
    );
    // An owner who makes the card small wants to see what lies under it.
    drawn("palette", None);
    draw(&view, cx);
    finger(cx, "device-check-shrink");
    draw(&view, cx);
    assert!(cx.debug_bounds("device-check-next").is_none());
    assert_eq!(bounds(cx, "device-check-pill").size.width, px(PILL_WIDTH));
}

fn cycle() -> Value {
    json!({"id": "g", "stage": "s", "title": "g", "seconds": 30, "steps": ["カードに出るキーを押します。"],
        "prepare": [{"do": "open", "host": "h1"}],
        "cycle": {"host": "h1", "keys": [{"press": "cmd-shift-v", "gives": [{}]}]},
        "claims": [{"items": ["i/1"], "say": "x", "source": "hand",
            "checks": [{"check": "key_cycle"}]}]})
}

/// The key is large on the card, and on the strip also when the owner made it small.
#[gpui::test]
fn the_key_of_a_cycle_is_always_there_to_read(cx: &mut TestAppContext) {
    let bench = Bench::new("view-key");
    let (view, cx, _wire) = begun(&bench, cycle(), cx);
    wait(
        &view,
        cx,
        "the key",
        |this| matches!(&this.device_check.card, Some(Card::Step(step)) if step.round.is_some()),
    );
    draw(&view, cx);
    let (card, sign) = (
        bounds(cx, "device-check-card"),
        bounds(cx, "device-check-round"),
    );
    assert!(sign.top() >= card.top() && sign.bottom() <= card.bottom());
    assert!(sign.size.height >= px(56.), "{sign:?}");
    view.update(cx, |this, _| match &this.device_check.card {
        Some(Card::Step(step)) => {
            let round = step
                .round
                .as_ref()
                .map(|round| (round.sign.as_str(), round.left));
            assert_eq!(round, Some(("⇧⌘V", 1)));
        }
        other => panic!("{other:?}"),
    });
    finger(cx, "device-check-shrink");
    draw(&view, cx);
    assert_eq!(bounds(cx, "device-check-pill").size.width, px(STRIP_WIDTH));
}

/// The marks lie beside the two cells, over the terminal and outside the card, and a
/// finger goes through them.
#[gpui::test]
fn the_marks_lie_beside_the_text_and_take_no_touch(cx: &mut TestAppContext) {
    let bench = Bench::new("view-marks");
    let gesture = json!({"id": "g", "stage": "s", "title": "g", "seconds": 30,
        "steps": ["印から印までなぞります。"], "prepare": [{"do": "open", "host": "h1"}],
        "cycle": {"host": "h1", "targets": [{"name": "all", "by": "finger", "block": "日本語 ABC",
            "from": {"column": 1}, "to": {"column": 9}, "ends": {"is": "copied"}}]},
        "claims": [{"items": ["i/1"], "say": "x", "source": "hand", "checks": [
            {"check": "in_round", "round": "all", "checks": [
                {"check": "selects", "pointer": "finger", "block": "日本語 ABC"}]}]}]});
    let (view, cx, wire) = begun(&bench, gesture, cx);
    let (row, column) = (2, 3);
    tap::record(|| Event::Host {
        host: "h1".into(),
        did: "block".into(),
        spot: Some(Spot {
            pane: "p1".into(),
            row,
            column,
            columns: 40,
            text: Some("日本語 ABC".into()),
        }),
    });
    wait(&view, cx, "the marks", |this| {
        matches!(&this.device_check.card, Some(Card::Step(step))
            if step.round.as_ref().is_some_and(|round| round.marks.is_some()))
    });
    draw(&view, cx);
    let (from, to) = (
        bounds(cx, "device-check-mark-from"),
        bounds(cx, "device-check-mark-to"),
    );
    let geometry = view.update(cx, |this, _| this.terminal.geometry);
    let cell =
        |column: u16| geometry.grid.left() + px((f32::from(column) + 0.5) * geometry.cell_width);
    for (mark, column) in [(from, column + 1), (to, column + 9)] {
        assert!((mark.center().x - cell(column)).abs() < px(1.), "{mark:?}");
        let text = geometry.grid.top() + px(f32::from(row) * geometry.cell_height);
        assert!(
            (mark.bottom() - text).abs() < px(1.),
            "{mark:?} above {text:?}"
        );
    }
    let card = bounds(cx, "device-check-card");
    assert!(
        card.top() > from.bottom() + px(geometry.cell_height),
        "{card:?}"
    );
    // A touch on a mark is one on the terminal.
    reached(&view, cx, &wire);
    touch(cx, TouchPhase::Started, from.center());
    touch(cx, TouchPhase::Ended, from.center());
    draw(&view, cx);
    let touched = view.update(cx, |this, _| {
        let saved = this.device_check.run().and_then(|run| run.session.saved());
        let record = saved.map(|saved| saved.record).unwrap_or_default();
        record
            .iter()
            .any(|event| matches!(&event.event, Event::Touch { on: None, .. }))
    });
    assert!(touched);
}

fn asks(drawing: Value, choices: usize) -> Value {
    let choices: Vec<Value> = (0..choices)
        .map(|at| json!({"id": format!("c{at}"), "label": format!("{at}番目の見え方です")}))
        .collect();
    json!({"id": "g", "stage": "s", "title": "g", "seconds": 30, "free_input": true,
        "steps": ["画面を見て、質問に答えます。"], "prepare": [{"do": "open", "host": "h1"}],
        "questions": [{"id": "q", "ask": "どう見えますか", "choices": choices, "drawing": drawing}],
        "claims": [{"items": ["i/1"], "say": "x", "source": "eye", "checks": [
            {"check": "seen", "what": {"is": "any_input"}, "times": {"at_least": 1}},
            {"check": "answer", "question": "q", "is": ["c0"]}]}]})
}

/// Many answers stand in two columns, each as large as a finger wants it, and none
/// under the edge of the card; in a narrow window they stand in one.
#[gpui::test]
fn many_answers_stand_side_by_side(cx: &mut TestAppContext) {
    let bench = Bench::new("view-columns");
    let (view, cx, _wire) = begun(&bench, asks(json!(null), 6), cx);
    const CHOICES: [&str; 6] = [
        "device-check-choice-0",
        "device-check-choice-1",
        "device-check-choice-2",
        "device-check-choice-3",
        "device-check-choice-4",
        "device-check-choice-5",
    ];
    let card = bounds(cx, "device-check-card");
    let places = CHOICES.map(|choice| bounds(cx, choice));
    for place in places {
        assert!(place.size.height >= px(44.), "{place:?}");
        assert!(
            place.left() >= card.left() && place.right() <= card.right(),
            "{place:?} in {card:?}"
        );
        assert!(place.bottom() <= card.bottom(), "{place:?} in {card:?}");
    }
    assert_eq!(places[0].top(), places[1].top());
    assert!(places[1].left() > places[0].right());
    assert!(places[2].top() >= places[0].bottom());
    cx.simulate_resize(size(px(375.), px(900.)));
    draw(&view, cx);
    let places = CHOICES.map(|choice| bounds(cx, choice));
    assert_eq!(places[0].left(), places[1].left());
}

/// The parts lie in the drawing as they lay on the screen, also once they are gone.
#[gpui::test]
fn a_question_compares_with_a_drawing(cx: &mut TestAppContext) {
    let bench = Bench::new("view-drawing");
    let parts = json!({"parts": ["edit_bar", "highlight"]});
    let (view, cx, _wire) = begun(&bench, asks(parts, 2), cx);
    assert!(
        cx.debug_bounds("device-check-drawing").is_none(),
        "nothing was painted yet"
    );
    let rect = |x, y, w, h| Some(Rect { x, y, w, h });
    drawn("edit_bar", rect(300., 100., 400., 44.));
    drawn("highlight", rect(440., 150., 120., 20.));
    drawn("edit_bar", None);
    draw(&view, cx);
    let picture = bounds(cx, "device-check-drawing");
    // 400 by 70 points, drawn 240 wide.
    assert!(
        (picture.size.width - px(240.)).abs() < px(1.),
        "{picture:?}"
    );
    assert!(
        (picture.size.height - px(42.)).abs() < px(1.),
        "{picture:?}"
    );
}

#[gpui::test]
fn the_sample_is_drawn_on_the_card(cx: &mut TestAppContext) {
    let bench = Bench::new("view-sample");
    let (_view, cx, _wire) = begun(&bench, asks(json!("sample"), 2), cx);
    let (card, sample) = (
        bounds(cx, "device-check-card"),
        bounds(cx, "device-check-sample"),
    );
    assert!(sample.left() >= card.left() && sample.right() <= card.right());
    assert!(sample.size.height >= px(64.));
}

/// A line that stands only for a while is on the card and on the strip, and the ring
/// lies where the part was painted last, also when it is gone. A finger goes through it.
#[gpui::test]
fn a_hint_has_a_line_and_a_ring(cx: &mut TestAppContext) {
    let bench = Bench::new("view-hint");
    let mut gesture = steps();
    gesture["hints"] = json!([
        {"say": "元のメニューの Paste を選びます。", "when": {"is": "key", "chord": "escape", "phase": "up"}},
        {"at": "link_card.open", "when": {"is": "key", "chord": "escape", "phase": "up"}}]);
    let (view, cx, _wire) = begun(&bench, gesture, cx);
    let place = Rect {
        x: 300.,
        y: 120.,
        w: 160.,
        h: 44.,
    };
    drawn("link_card.open", Some(place));
    drawn("link_card.open", None);
    draw(&view, cx);
    assert!(cx.debug_bounds("device-check-ring").is_none());
    key("escape");
    draw(&view, cx);
    let ring = bounds(cx, "device-check-ring");
    assert_eq!(ring.center(), point(px(380.), px(142.)));
    assert!(ring.size.width > px(160.));
    let says = view.update(cx, |this, _| match &this.device_check.card {
        Some(Card::Step(step)) => next(step),
        other => panic!("{other:?}"),
    });
    assert!(matches!(says, Some(Next::Say(says)) if says.contains("元のメニュー")));
}

fn asked(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Option<(String, usize)> {
    view.update(cx, |this, _| match &this.device_check.card {
        Some(Card::Step(step)) => match next(step) {
            Some(Next::Round(round)) => Some((round.sign, round.left)),
            _ => None,
        },
        other => panic!("{other:?}"),
    })
}

/// Two keys: what the first one gives is wrong. The card says so and goes on asking,
/// also on the strip, and the way on that would lose the other key is not there yet.
#[gpui::test]
fn a_cycle_goes_on_behind_a_failure(cx: &mut TestAppContext) {
    let bench = Bench::new("view-failed-round");
    let mut gesture = cycle();
    gesture["cycle"]["keys"] = json!([{"press": "up", "gives": [{"input": "<up>"}]},
        {"press": "down", "gives": [{"input": "<down>"}]}]);
    let (view, cx, _wire) = begun(&bench, gesture, cx);
    let asks = |cx: &mut VisualTestContext, sign: &str| {
        let wanted = Some((sign.to_owned(), if sign == "↑" { 2 } else { 1 }));
        wait(&view, cx, sign, |this| {
            matches!(&this.device_check.card, Some(Card::Step(step))
                if step.round.as_ref().is_some_and(|round| round.ready && round.sign == sign))
        });
        draw(&view, cx);
        assert_eq!(asked(&view, cx), wanted);
    };
    asks(cx, "↑");
    let pressed = |chord: &str, came: &str| {
        for phase in [KeyPhase::Down, KeyPhase::Up] {
            let chord = chord.to_owned();
            tap::record(|| Event::Key {
                phase,
                chord,
                origin: Origin::Hardware,
                outcome: Outcome::Terminal,
                usage: None,
                characters: None,
            });
        }
        let chord = came.to_owned();
        tap::record(|| Event::Received {
            at: yebisu_check::event::At {
                host: "h1".into(),
                pane: "p1".into(),
            },
            what: yebisu_check::event::Received::Key {
                chord,
                phase: KeyPhase::Down,
            },
            bytes: None,
            link: None,
        });
    };
    pressed("up", "left");
    asks(cx, "↓");
    assert!(cx.debug_bounds("device-check-keep").is_none());
    assert!(cx.debug_bounds("device-check-nothing").is_some());
    finger(cx, "device-check-shrink");
    draw(&view, cx);
    assert_eq!(bounds(cx, "device-check-pill").size.width, px(STRIP_WIDTH));
    finger(cx, "device-check-pill");
    draw(&view, cx);
    pressed("down", "down");
    wait(
        &view,
        cx,
        "the end of the cycle",
        |this| matches!(&this.device_check.card, Some(Card::Step(step)) if step.round.is_none()),
    );
    draw(&view, cx);
    assert!(cx.debug_bounds("device-check-keep").is_some());
}

/// The controls of a sheet by name: the card lies over none of them, and over the one
/// that it asks for least of all.
#[gpui::test]
fn the_card_leaves_the_control_of_a_round_free(cx: &mut TestAppContext) {
    let bench = Bench::new("view-controls");
    let word = |name: &str| {
        json!({"name": name, "say": name, "hand": {"is": "touched", "on": format!("setting:{name}"), "phase": "ended"},
            "done": {"is": "drawn", "part": format!("setting:{name}"), "on": true}})
    };
    let gesture = json!({"id": "g", "stage": "s", "title": "g", "seconds": 30,
        "steps": ["カードに出る名前をタップします。"], "prepare": [{"do": "open", "host": "h1"}],
        "cycle": {"host": "h1", "asks": [word("first"), word("second")]},
        "claims": [{"items": ["i/1"], "say": "x", "source": "hand", "checks": [
            {"check": "in_round", "round": "first", "checks": [
                {"check": "seen", "what": {"is": "screen", "key": "chosen"}, "times": {"at_least": 1}}]}]}]});
    let (view, cx, _wire) = begun(&bench, gesture, cx);
    let card = bounds(cx, "device-check-card");
    let rect = |bounds: Bounds<Pixels>| Rect {
        x: bounds.left().into(),
        y: bounds.top().into(),
        w: bounds.size.width.into(),
        h: bounds.size.height.into(),
    };
    // The first one lies where the card is.
    drawn("setting:first", Some(rect(card)));
    draw(&view, cx);
    let place = |cx: &mut VisualTestContext| {
        let card = cx.debug_bounds("device-check-card");
        card.unwrap_or_else(|| bounds(cx, "device-check-pill"))
    };
    assert!(
        !place(cx).intersects(&card),
        "{:?} over {card:?}",
        place(cx)
    );
    // The second one leaves no room beside both. The word stays, off the first.
    let window = cx.update(|window, _| window.viewport_size());
    let all = Rect {
        x: 0.,
        y: 0.,
        w: window.width.into(),
        h: window.height.into(),
    };
    drawn("setting:second", Some(all));
    draw(&view, cx);
    let strip = bounds(cx, "device-check-pill");
    assert_eq!(strip.size.width, px(STRIP_WIDTH));
    assert!(!strip.intersects(&card), "{strip:?} over {card:?}");
}
