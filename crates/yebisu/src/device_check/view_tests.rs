//! The card over a live terminal. GPUI's test platform has no keyboard and
//! no input method: these tests prove that the app's side (marked text,
//! focus, the text input answer herdr-uikit reads, what reaches the host, the
//! terminal's size) does not move, not what UIKit does with a real one.
use super::*;
use crate::device_check::{
    bench_tests::*,
    practice,
    runner_step::{Phase, Run},
    tap,
};
use gpui::{
    Bounds, Edges, Entity, EntityInputHandler, Modifiers, Pixels, Point, ScrollDelta, ScrollEvent,
    ScrollSource, TestAppContext, TouchEvent, TouchId, TouchPhase, VisualTestContext, WindowInsets,
    point, size,
};
use sheprd_client::protocol::{ClientMessage, ClientPaneInputEvent};
use std::{sync::mpsc, time::Duration};
use yebisu_check::event::{Event, Field, Rect};

const END: &str = "device-check-end";
const MARKED: &str = "にほんごをへんかん";

/// The owner's turn in the first gesture, over a practice host, with a
/// composition open in the terminal.
fn composing<'a>(
    bench: &Bench,
    first: &str,
    cx: &'a mut TestAppContext,
) -> (
    Entity<Smoke>,
    &'a mut VisualTestContext,
    mpsc::Receiver<ClientMessage>,
) {
    let (view, cx) = bench.launch(catalog_from(first), cx);
    let wire = answer_dials(&view, cx);
    if first == "look" {
        // This gesture opens no host itself.
        view.update(cx, |this, cx| {
            let address = practice::address("h1");
            this.select_host_kind(&address, crate::shell::HerdrKind::Herdr1);
            this.start_host_connection(address, cx);
        });
        wait(&view, cx, "the host", |this| {
            this.terminal.live.surface.is_some()
        });
    }
    first_turn(&view, cx);
    draw(&view, cx);
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.terminal_focus.focus(window, cx);
            this.terminal.size = None;
            this.refresh_terminal_input();
            this.terminal.input.fresh_gesture();
            this.replace_and_mark_text_in_range(None, MARKED, Some(4..6), window, cx);
        });
    });
    draw(&view, cx);
    (view, cx, wire)
}

fn draw(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    poll_ahead(view, cx, Duration::ZERO);
    view.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
}

/// Everything a press on the card must leave alone.
#[derive(Debug, PartialEq)]
struct Untouched {
    marked: String,
    clause: std::ops::Range<usize>,
    composing: bool,
    focused: bool,
    takes_text: bool,
    grid: Bounds<Pixels>,
    selection: bool,
    paused: bool,
}

fn untouched(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Untouched {
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            let takes_text = this.accepts_text_input(window, cx);
            let input = &this.terminal.input;
            Untouched {
                marked: input.composition.text.clone(),
                clause: input.composition.selected.clone(),
                composing: input.composition.marked.is_some(),
                focused: this.terminal_focus.is_focused(window),
                takes_text,
                grid: this.terminal.geometry.grid,
                selection: this.handoff.selection.is_some(),
                paused: input.requires_gesture(),
            }
        })
    })
}

fn bounds(cx: &mut VisualTestContext, selector: &'static str) -> Bounds<Pixels> {
    cx.debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is not drawn"))
}

fn touch(cx: &mut VisualTestContext, phase: TouchPhase, position: Point<Pixels>) {
    cx.simulate_event(TouchEvent {
        id: TouchId(7),
        phase,
        position,
        predicted_position: None,
        force: None,
    });
}

/// A finger on the control, down and up.
fn finger(cx: &mut VisualTestContext, selector: &'static str) {
    let at = bounds(cx, selector).center();
    touch(cx, TouchPhase::Started, at);
    touch(cx, TouchPhase::Ended, at);
    cx.run_until_parked();
}

/// What reached the practice host since the last call, as message names.
fn reached(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    wire: &mpsc::Receiver<ClientMessage>,
) -> Vec<String> {
    view.update(cx, |this, _| {
        let boot = this
            .terminal
            .live
            .snapshot
            .as_ref()
            .map(|snapshot| snapshot.boot_id.clone())
            .unwrap_or_default();
        this.terminal
            .link
            .handle
            .as_ref()
            .unwrap_or_else(|| panic!("no link"))
            .send_input(&boot, "w1:p1", [ClientPaneInputEvent::Paste(END.into())])
            .unwrap_or_else(|error| panic!("sentinel: {error}"));
    });
    let mut names = Vec::new();
    loop {
        let message = wire
            .recv_timeout(Duration::from_secs(5))
            .unwrap_or_else(|error| panic!("wire: {error}"));
        let text = format!("{message:?}");
        if text.contains(END) {
            return names;
        }
        let name = text.split([' ', '(', '{']).next().unwrap_or_default();
        if ["Input", "Mouse", "Scroll", "Click", "Link"]
            .iter()
            .any(|part| name.contains(part))
        {
            names.push(text);
        }
    }
}

#[gpui::test]
fn no_button_of_the_card_touches_a_composition_or_the_terminal(cx: &mut TestAppContext) {
    let bench = Bench::new("view-composition");
    let (view, cx, wire) = composing(&bench, "type", cx);
    let before = untouched(&view, cx);
    assert_eq!(before.marked, MARKED);
    assert!(
        before.composing && before.focused && before.takes_text,
        "{before:?}"
    );
    reached(&view, cx, &wire);
    // Every control of the card but the ones that end the gesture, and its
    // empty parts; each is over the terminal's canvas.
    for selector in [
        "device-check-prompt",
        "device-check-card",
        "device-check-move",
        "device-check-cannot",
        "device-check-back",
        "device-check-shrink",
        "device-check-pill",
        "device-check-again",
    ] {
        draw(&view, cx);
        finger(cx, selector);
        draw(&view, cx);
        assert_eq!(untouched(&view, cx), before, "after {selector}");
    }
    assert_eq!(reached(&view, cx, &wire), Vec::<String>::new());
    // Again began the gesture anew, so the taps did arrive at the card.
    view.update(cx, |this, _| {
        let attempt = this
            .device_check
            .run()
            .and_then(Run::drawn)
            .map(|drawn| drawn.1);
        assert_eq!(attempt, Some(2));
    });
}

#[gpui::test]
fn an_answer_while_composing_leaves_the_composition_open(cx: &mut TestAppContext) {
    let bench = Bench::new("view-answer");
    let (view, cx, wire) = composing(&bench, "look", cx);
    let before = untouched(&view, cx);
    assert!(before.composing);
    reached(&view, cx, &wire);
    finger(cx, "device-check-choice-0");
    assert_eq!(untouched(&view, cx), before);
    assert_eq!(reached(&view, cx, &wire), Vec::<String>::new());
    view.update(cx, |this, _| {
        let answers = this.device_check.run().map(|run| run.answers.clone());
        assert_eq!(
            answers.and_then(|answers| answers.get("where").cloned()),
            Some("below".to_owned())
        );
    });
}

#[gpui::test]
fn a_drag_a_long_press_and_a_click_stay_on_the_card(cx: &mut TestAppContext) {
    let bench = Bench::new("view-drag");
    let (view, cx, wire) = composing(&bench, "type", cx);
    let before = untouched(&view, cx);
    reached(&view, cx, &wire);
    let card = bounds(cx, "device-check-card");
    let from = card.center();
    touch(cx, TouchPhase::Started, from);
    for step in 1..=8 {
        touch(
            cx,
            TouchPhase::Moved,
            from + point(px(0.), px(step as f32 * -30.)),
        );
    }
    // It ends over the terminal, where a selection would show.
    touch(cx, TouchPhase::Ended, from + point(px(0.), px(-240.)));
    draw(&view, cx);
    assert_eq!(untouched(&view, cx), before);
    touch(cx, TouchPhase::Started, from);
    cx.executor().advance_clock(Duration::from_secs(1));
    touch(cx, TouchPhase::Ended, from);
    draw(&view, cx);
    assert_eq!(untouched(&view, cx), before);
    cx.simulate_click(from, Modifiers::none());
    draw(&view, cx);
    assert_eq!(untouched(&view, cx), before);
    for phase in [TouchPhase::Started, TouchPhase::Moved, TouchPhase::Ended] {
        cx.simulate_event(ScrollEvent {
            position: from,
            delta: ScrollDelta::Pixels(point(px(0.), px(90.))),
            modifiers: Modifiers::none(),
            touch_phase: phase,
            source: ScrollSource::Pointer,
        });
    }
    draw(&view, cx);
    assert_eq!(reached(&view, cx, &wire), Vec::<String>::new());
    view.update(cx, |this, _| assert!(this.edit_menu.ticket.is_none()));
}

#[gpui::test]
fn the_terminal_has_the_same_size_with_and_without_the_card(cx: &mut TestAppContext) {
    let bench = Bench::new("view-size");
    let (view, cx, _wire) = composing(&bench, "type", cx);
    let with = view.update(cx, |this, _| {
        (this.terminal.geometry.grid, this.terminal.canvas_bounds)
    });
    view.update(cx, |this, cx| {
        this.device_check.card = None;
        cx.notify();
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("device-check-card").is_none());
    let without = view.update(cx, |this, _| {
        (this.terminal.geometry.grid, this.terminal.canvas_bounds)
    });
    assert_eq!(with, without);
}

/// Where the card or its pill is drawn, and the composed row.
fn card_and_row(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
) -> (Bounds<Pixels>, Bounds<Pixels>) {
    draw(view, cx);
    let card = cx
        .debug_bounds("device-check-card")
        .or_else(|| cx.debug_bounds("device-check-pill"))
        .unwrap_or_else(|| panic!("no card"));
    let row = view.update(cx, |this, _| {
        let surface = this.terminal.live.surface.as_deref();
        this.terminal.geometry.cursor(surface)
    });
    (card, row)
}

/// Another field took the text input: the terminal's marked text went.
fn leave_the_terminal(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    view.update(cx, |this, _| this.terminal.input.discard());
    draw(view, cx);
}

fn clear(card: Bounds<Pixels>, row: Bounds<Pixels>) -> bool {
    card.bottom() <= row.top() || card.top() >= row.bottom()
}

#[gpui::test]
fn the_card_moves_away_from_the_row_being_composed(cx: &mut TestAppContext) {
    let bench = Bench::new("view-row");
    let (view, cx, _wire) = composing(&bench, "type", cx);
    for edge in [Edge::Top, Edge::Bottom] {
        view.update(cx, |this, _| this.device_check.look.edge = edge);
        let (card, row) = card_and_row(&view, cx);
        assert!(clear(card, row), "{edge:?}: {card:?} over {row:?}");
    }
    // The cursor on the last row: whatever the edge, the card is above it.
    view.update(cx, |this, _| {
        this.device_check.look.edge = Edge::Bottom;
        let surface = this.terminal.live.surface.clone();
        let Some(mut surface) = surface else {
            panic!("no surface");
        };
        let frame = &mut std::sync::Arc::make_mut(&mut surface).frame;
        let last = frame.height - 1;
        let Some(cursor) = &mut frame.cursor else {
            panic!("no cursor");
        };
        cursor.y = last;
        this.terminal.live.surface = Some(surface);
    });
    let (card, row) = card_and_row(&view, cx);
    assert!(clear(card, row), "{card:?} over {row:?}");
}

#[gpui::test]
fn the_card_leaves_the_place_of_a_composition_in_another_field(cx: &mut TestAppContext) {
    let bench = Bench::new("view-field");
    let (view, cx, _wire) = composing(&bench, "type", cx);
    leave_the_terminal(&view, cx);
    let (card, _) = card_and_row(&view, cx);
    let under = Rect {
        x: f32::from(card.left()) + 20.,
        y: f32::from(card.center().y),
        w: 40.,
        h: 20.,
    };
    tap::record(|| Event::Candidate {
        range: (0, 1),
        offered: under,
        painted: None,
        area: under,
        asked_by: yebisu_check::event::Asker::Uikit,
        field: None,
        shape: None,
    });
    let (moved, _) = card_and_row(&view, cx);
    let row = Bounds::new(
        point(px(under.x), px(under.y)),
        size(px(under.w), px(under.h)),
    );
    assert!(clear(moved, row), "{moved:?} over {row:?}");
    tap::record(|| Event::Commit {
        field: Field::Palette,
        text: "日".into(),
        composing: true,
        accepted: true,
        client: None,
        retired: false,
        via: None,
    });
    draw(&view, cx);
    view.update(cx, |this, _| {
        assert!(this.device_check.composing().is_none())
    });
}

/// UIKit does not always ask again after a rotation; the marked text is where
/// the cursor is now.
#[gpui::test]
fn the_card_leaves_marked_text_that_moved_since_uikit_asked(cx: &mut TestAppContext) {
    let bench = Bench::new("view-moved");
    let (view, cx, _wire) = composing(&bench, "type", cx);
    tap::record(|| {
        let offered = Rect {
            x: 20.,
            y: 40.,
            w: 40.,
            h: 20.,
        };
        Event::Candidate {
            range: (4, 6),
            offered,
            painted: None,
            area: offered,
            asked_by: yebisu_check::event::Asker::Uikit,
            field: None,
            shape: None,
        }
    });
    draw(&view, cx);
    view.update(cx, |this, _| {
        let Some(mut surface) = this.terminal.live.surface.clone() else {
            panic!("no surface");
        };
        let frame = &mut std::sync::Arc::make_mut(&mut surface).frame;
        let last = frame.height - 1;
        let Some(cursor) = &mut frame.cursor else {
            panic!("no cursor");
        };
        cursor.y = last;
        this.terminal.live.surface = Some(surface);
        this.device_check.look.edge = Edge::Bottom;
    });
    let (card, row) = card_and_row(&view, cx);
    assert!(clear(card, row), "{card:?} over {row:?}");
}

/// The record counts in the iPad's points, and the card is placed in the app's,
/// which the app zoom makes larger.
#[gpui::test]
fn the_card_leaves_the_composed_place_also_under_the_app_zoom(cx: &mut TestAppContext) {
    let bench = Bench::new("view-zoom");
    let (view, cx, _wire) = composing(&bench, "type", cx);
    leave_the_terminal(&view, cx);
    view.update(cx, |this, _| {
        this.text_scale.platform = 2.;
        this.device_check.look.edge = Edge::Top;
    });
    // Where a card at the top edge lies, as the app draws it.
    let row = Bounds::new(point(px(400.), px(150.)), size(px(40.), px(20.)));
    tap::record(|| {
        let twice = |length: Pixels| f32::from(length) * 2.;
        let offered = Rect {
            x: twice(row.left()),
            y: twice(row.top()),
            w: twice(row.size.width),
            h: twice(row.size.height),
        };
        Event::Candidate {
            range: (0, 1),
            offered,
            painted: None,
            area: offered,
            asked_by: yebisu_check::event::Asker::Uikit,
            field: None,
            shape: None,
        }
    });
    let (moved, _) = card_and_row(&view, cx);
    assert!(clear(moved, row), "{moved:?} over {row:?}");
}

#[gpui::test]
fn every_button_fits_a_window_of_320_points(cx: &mut TestAppContext) {
    let bench = Bench::new("view-narrow");
    let (view, cx) = bench.launch(catalog(), cx);
    let _wire = answer_dials(&view, cx);
    let window = size(px(320.), px(740.));
    let check = |cx: &mut VisualTestContext, view: &Entity<Smoke>, selectors: &[&'static str]| {
        cx.simulate_resize(window);
        draw(view, cx);
        for selector in selectors {
            let drawn = bounds(cx, selector);
            assert!(
                drawn.size.height >= px(44.) && drawn.size.width >= px(44.),
                "{selector}: {drawn:?}"
            );
            assert!(
                drawn.left() >= px(0.)
                    && drawn.right() <= window.width
                    && drawn.top() >= px(0.)
                    && drawn.bottom() <= window.height,
                "{selector}: {drawn:?}"
            );
        }
    };
    check(cx, &view, &["device-check-begin", "device-check-normal"]);
    press(&view, cx, Press::Begin);
    check(
        cx,
        &view,
        &[
            "device-check-ready",
            "device-check-skip-stage",
            "device-check-move",
            "device-check-shrink",
        ],
    );
    press(&view, cx, Press::Ready);
    // The terminal needs its room to open; the card is what is narrow here.
    cx.simulate_resize(size(px(1200.), px(1000.)));
    owners_turn(&view, cx);
    received("wrong");
    check(
        cx,
        &view,
        &[
            "device-check-again",
            "device-check-cannot",
            "device-check-keep",
        ],
    );
    finger(cx, "device-check-cannot");
    check(
        cx,
        &view,
        &[
            "device-check-reason-0",
            "device-check-reason-3",
            "device-check-pause",
            "device-check-back",
        ],
    );
    finger(cx, "device-check-back");
    finger(cx, "device-check-shrink");
    check(cx, &view, &["device-check-pill"]);
}

#[gpui::test]
fn the_card_stays_above_a_docked_keyboard_and_the_settings_sheet(cx: &mut TestAppContext) {
    let bench = Bench::new("view-over");
    let (view, cx, _wire) = composing(&bench, "type", cx);
    view.update(cx, |this, _| {
        this.shell.fit.insets = Some(WindowInsets {
            safe_area: Edges {
                top: px(24.),
                ..Edges::default()
            },
            ime: Edges {
                bottom: px(400.),
                ..Edges::default()
            },
            ..WindowInsets::default()
        });
    });
    let (card, row) = card_and_row(&view, cx);
    assert!(
        card.bottom() <= px(600.) && card.top() >= px(24.),
        "{card:?}"
    );
    assert!(clear(card, row));
    view.update(cx, |this, _| this.shell.fit.insets = None);
    cx.update(|window, cx| {
        view.update(cx, |this, cx| this.begin_settings_modal(window, cx));
    });
    draw(&view, cx);
    assert!(cx.debug_bounds("settings-panel").is_some());
    finger(cx, "device-check-shrink");
    view.update(cx, |this, _| {
        assert!(this.device_check.look.pill, "the tap reached the card");
        assert!(this.settings_modal, "and not the sheet's backdrop");
    });
}

#[gpui::test]
fn the_start_page_covers_the_app_and_begins_by_touch(cx: &mut TestAppContext) {
    let bench = Bench::new("view-start");
    let (view, cx) = bench.launch(catalog(), cx);
    draw(&view, cx);
    assert!(cx.debug_bounds("device-check-continue").is_none());
    // The app under the page takes no touch.
    cx.simulate_click(point(px(5.), px(995.)), Modifiers::none());
    finger(cx, "device-check-begin");
    draw(&view, cx);
    bounds(cx, "device-check-ready");
    view.update(cx, |this, _| {
        assert_eq!(
            this.device_check.run().map(|run| run.phase.clone()),
            Some(Phase::Setup)
        );
    });
}

/// The hand still types when the last gesture closes, and the page that says so
/// lies over the owner's own host, which is back on the screen.
#[gpui::test]
fn nothing_typed_under_the_last_page_reaches_the_owners_host(cx: &mut TestAppContext) {
    const OWN: &str = "owner@own-host";
    let bench = Bench::new("view-last");
    let (view, cx) = bench.launch(option_catalog(), cx);
    let (client, wire) =
        crate::mock_peer::connect_recorded(1).unwrap_or_else(|error| panic!("peer: {error}"));
    view.update(cx, |this, cx| {
        let hidden = crate::terminal_view::TerminalView {
            test_client: Some(client),
            ..Default::default()
        };
        this.board.hidden.insert(OWN.into(), hidden);
        this.select_host_kind(OWN, crate::shell::HerdrKind::Herdr1);
        this.start_host_connection(OWN.into(), cx);
    });
    wait(&view, cx, "the host", |this| {
        this.terminal.live.surface.is_some()
    });
    let type_x = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            view.update(cx, |this, cx| {
                this.terminal_focus.focus(window, cx);
                this.terminal.size = None;
                this.refresh_terminal_input();
                this.replace_text_in_range(None, "x", window, cx);
            });
        });
        cx.run_until_parked();
        reached(&view, cx, &wire).len()
    };
    first_turn(&view, cx);
    assert_eq!(type_x(cx), 1, "before, it is an app like any other");
    received("abc");
    poll_ahead(&view, cx, Duration::ZERO);
    poll_ahead(&view, cx, Duration::from_secs(5));
    draw(&view, cx);
    bounds(cx, "device-check-close");
    assert_eq!(type_x(cx), 0, "under the page");
    finger(cx, "device-check-close");
    draw(&view, cx);
    finger(cx, "terminal-input");
    assert_eq!(type_x(cx), 1, "after a tap");
}

#[gpui::test]
fn no_touch_goes_through_the_start_page_to_an_open_terminal(cx: &mut TestAppContext) {
    let bench = Bench::new("view-page");
    let (view, cx) = bench.launch(catalog(), cx);
    let wire = answer_dials(&view, cx);
    view.update(cx, |this, cx| {
        let address = practice::address("h1");
        this.select_host_kind(&address, crate::shell::HerdrKind::Herdr1);
        this.start_host_connection(address, cx);
    });
    wait(&view, cx, "the host", |this| {
        this.terminal.live.surface.is_some()
    });
    draw(&view, cx);
    bounds(cx, "device-check-sheet");
    let before = untouched(&view, cx);
    reached(&view, cx, &wire);
    let beside = point(px(600.), px(920.));
    assert!(before.grid.contains(&beside));
    assert!(!bounds(cx, "device-check-sheet").contains(&beside));
    touch(cx, TouchPhase::Started, beside);
    cx.executor().advance_clock(Duration::from_secs(1));
    touch(cx, TouchPhase::Moved, beside + point(px(0.), px(-200.)));
    touch(cx, TouchPhase::Ended, beside + point(px(0.), px(-200.)));
    cx.simulate_click(beside, Modifiers::none());
    let sidebar = bounds(cx, "shell-sidebar-toggle").center();
    let mode = |view: &Entity<Smoke>, cx: &mut VisualTestContext| {
        view.update(cx, |this, _| this.sidebar_user_mode())
    };
    let full = mode(&view, cx);
    cx.simulate_click(sidebar, Modifiers::none());
    draw(&view, cx);
    assert_eq!(mode(&view, cx), full);
    assert_eq!(untouched(&view, cx), before);
    assert_eq!(reached(&view, cx, &wire), Vec::<String>::new());
    // The same tap reaches the sidebar once the page is gone.
    press(&view, cx, Press::Normal);
    draw(&view, cx);
    cx.simulate_click(sidebar, Modifiers::none());
    assert_ne!(mode(&view, cx), full);
}

/// A claim may want a tap on the terminal; one on the card must not do for it.
#[gpui::test]
fn a_finger_on_the_card_is_not_recorded_as_one_on_the_app(cx: &mut TestAppContext) {
    use yebisu_check::event::Over;
    let bench = Bench::new("view-touch");
    let (view, cx, _wire) = composing(&bench, "type", cx);
    let touched = |over: Option<Over>, cx: &mut VisualTestContext| {
        draw(&view, cx);
        let record = view.update(cx, |this, _| {
            let run = this.device_check.run();
            run.and_then(|run| run.session.saved())
                .map_or_else(Vec::new, |saved| saved.record[saved.start..].to_vec())
        });
        let touches = record.iter();
        touches
            .filter(|event| matches!(event.event, Event::Touch { on, .. } if on == over))
            .count()
    };
    let touches = |cx: &mut VisualTestContext| touched(None, cx);
    for control in [
        "device-check-prompt",
        "device-check-move",
        "device-check-card",
    ] {
        finger(cx, control);
        assert_eq!(touches(cx), 0, "{control}");
    }
    assert_eq!(touched(Some(Over::Card), cx), 6, "three taps on the card");
    finger(cx, "device-check-shrink");
    draw(&view, cx);
    finger(cx, "device-check-pill");
    assert_eq!(touches(cx), 0);
    let card = bounds(cx, "device-check-card");
    let beside = point(card.center().x, card.top() - px(40.));
    touch(cx, TouchPhase::Started, beside);
    touch(cx, TouchPhase::Ended, beside);
    assert_eq!(touches(cx), 2, "the terminal's own are still there");
}

/// The view asks for no focus and no keyboard, so nothing in it can close one.
#[test]
fn the_card_has_no_way_to_move_the_focus_or_the_keyboard() {
    let source = include_str!("view.rs");
    for call in [
        "track_focus",
        "focus_handle",
        ".focus(",
        ".blur(",
        "virtual_keyboard",
        "handle_input",
        "notify_text_input_changed",
    ] {
        assert!(!source.contains(call), "view.rs uses {call}");
    }
}
