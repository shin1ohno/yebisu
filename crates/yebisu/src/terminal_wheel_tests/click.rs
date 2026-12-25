//! herdr-app #1457: a click reaches a program that reads the mouse.
use super::*;
use gpui::{MouseButton, MouseDownEvent, MouseUpEvent};
use sheprd_client::protocol::ClientMouseButton;

type Sent = (String, ClientMouseKind, ClientMousePosition, u16);

/// The mouse events each pane received, in order.
fn mouse(view: &Entity<Smoke>, cx: &mut VisualTestContext, wire: &Wire) -> Vec<Sent> {
    messages(view, cx, wire)
        .into_iter()
        .filter_map(|message| match message {
            ClientMessage::ClientShellPaneInput { pane_id, events } => Some((pane_id, events)),
            _ => None,
        })
        .flat_map(|(pane, events)| {
            events.into_iter().filter_map(move |event| match event {
                ClientPaneInputEvent::Mouse {
                    kind,
                    position,
                    lines,
                    ..
                } => Some((pane.clone(), kind, position, lines)),
                _ => None,
            })
        })
        .collect()
}

fn click(pane: &str, column: u16, row: u16) -> [Sent; 2] {
    [
        ClientMouseKind::Down(ClientMouseButton::Left),
        ClientMouseKind::Up(ClientMouseButton::Left),
    ]
    .map(|kind| {
        let position = ClientMousePosition::Cell { column, row };
        (pane.to_owned(), kind, position, 1)
    })
}

/// The centre of a cell of the single grid.
fn at(view: &Entity<Smoke>, cx: &mut VisualTestContext, column: u16, row: u16) -> Point<Pixels> {
    view.read_with(cx, |this, _| {
        let g = this.terminal.geometry;
        let x = (f32::from(column) + 0.5) * g.cell_width;
        let y = (f32::from(row) + 0.5) * g.cell_height;
        g.grid.origin + point(px(x), px(y))
    })
}

fn press(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    (from, to): (Point<Pixels>, Point<Pixels>),
    modifiers: Modifiers,
) {
    ready(view, cx);
    cx.simulate_event(MouseDownEvent {
        button: MouseButton::Left,
        position: from,
        modifiers,
        click_count: 1,
        first_mouse: false,
    });
    if from != to {
        cx.simulate_mouse_move(to, MouseButton::Left, modifiers);
    }
    // The paint after the press asked the quiet peer for the size again.
    view.update(cx, |this, _| this.terminal.size = None);
    cx.simulate_event(MouseUpEvent {
        button: MouseButton::Left,
        position: to,
        modifiers,
        click_count: 1,
    });
}

fn selected(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Option<[(u16, u16); 2]> {
    view.read_with(cx, |this, _| {
        let selection = this.handoff.selection.as_ref();
        selection.map(|selection| [selection.anchor, selection.end])
    })
}

#[gpui::test]
fn issue_1457_a_click_reaches_a_program_that_reads_the_mouse(cx: &mut TestAppContext) {
    let (view, cx, wire) = connected(cx);
    install(&view, cx, single(|pane| pane.mouse_reporting = true));
    messages(&view, cx, &wire);
    let (cell, far) = (at(&view, cx, 5, 3), at(&view, cx, 9, 3));

    press(&view, cx, (cell, cell), Modifiers::none());
    assert_eq!(mouse(&view, cx, &wire), click(FOCUSED, 5, 3));
    assert_eq!(selected(&view, cx), None, "no selection is left");
    view.read_with(cx, |this, _| {
        assert!(!this.handoff.blocks_input(), "typing goes on");
        assert!(!this.terminal.input.requires_gesture());
    });

    // What the person takes for themselves stays theirs.
    press(&view, cx, (cell, cell), Modifiers::shift());
    assert_eq!(mouse(&view, cx, &wire), [], "Shift");
    assert_eq!(selected(&view, cx), Some([(5, 3), (5, 3)]));
    press(&view, cx, (cell, far), Modifiers::none());
    assert_eq!(mouse(&view, cx, &wire), [], "a drag selects");
    assert_eq!(selected(&view, cx), Some([(5, 3), (9, 3)]));
    view.update(cx, |this, _| this.toggle_selection());
    press(&view, cx, (cell, cell), Modifiers::none());
    assert_eq!(mouse(&view, cx, &wire), [], "Select mode");
    view.update(cx, |this, _| this.toggle_selection());

    install(&view, cx, single(|_| {}));
    press(&view, cx, (cell, cell), Modifiers::none());
    assert_eq!(mouse(&view, cx, &wire), [], "a program without the mouse");
    assert_eq!(selected(&view, cx), Some([(5, 3), (5, 3)]));
}

/// With "Start a selection: Double tap" there is no selection to turn into a
/// click, and the second press still selects.
#[gpui::test]
fn issue_1457_a_click_arrives_with_double_tap_selection(cx: &mut TestAppContext) {
    let (view, cx, wire) = connected(cx);
    view.update(cx, |this, _| this.handoff.drag_select = false);
    install(&view, cx, single(|pane| pane.mouse_reporting = true));
    messages(&view, cx, &wire);
    let cell = at(&view, cx, 5, 3);
    press(&view, cx, (cell, cell), Modifiers::none());
    assert_eq!(mouse(&view, cx, &wire), click(FOCUSED, 5, 3));
    let far = at(&view, cx, 9, 3);
    press(&view, cx, (cell, far), Modifiers::none());
    assert_eq!(mouse(&view, cx, &wire), [], "a press that left its cell");
    ready(&view, cx);
    cx.simulate_event(MouseDownEvent {
        button: MouseButton::Left,
        position: cell,
        modifiers: Modifiers::none(),
        click_count: 2,
        first_mouse: false,
    });
    cx.simulate_event(MouseUpEvent {
        button: MouseButton::Left,
        position: cell,
        modifiers: Modifiers::none(),
        click_count: 2,
    });
    assert_eq!(mouse(&view, cx, &wire), [], "the double tap");
    assert_eq!(selected(&view, cx), Some([(5, 3), (5, 3)]));
}

/// A finger's tap is a click too, on the pane under it, once that has the
/// keys: the tap that gives it them answers nothing (herdr-app #1412).
#[gpui::test]
fn issue_1457_a_tap_clicks_in_the_pane_under_the_finger(cx: &mut TestAppContext) {
    let (view, cx, wire) = connected(cx);
    let mut panes = vec![pane(FOCUSED, 0, 40, 24), pane(OTHER, 41, 39, 24)];
    panes[1].mouse_reporting = true;
    install(&view, cx, panes);
    messages(&view, cx, &wire);
    let position = over(&view, cx, OTHER);
    view.update(cx, |this, _| {
        let live = &mut this.terminal.live;
        let snapshot = live.snapshot.as_mut().unwrap_or_else(|| panic!("snapshot"));
        Arc::make_mut(snapshot).focused_pane_id = Some(OTHER.into());
    });
    for phase in [TouchPhase::Started, TouchPhase::Ended] {
        ready(&view, cx);
        cx.simulate_event(TouchEvent {
            id: TouchId(1457),
            phase,
            position,
            predicted_position: None,
            force: None,
        });
    }
    let sent = mouse(&view, cx, &wire);
    let kinds: Vec<_> = sent
        .iter()
        .map(|(pane, kind, ..)| (pane.as_str(), *kind))
        .collect();
    assert_eq!(
        kinds,
        [
            (OTHER, ClientMouseKind::Down(ClientMouseButton::Left)),
            (OTHER, ClientMouseKind::Up(ClientMouseButton::Left)),
        ]
    );
}

fn down(cx: &mut VisualTestContext, position: Point<Pixels>, modifiers: Modifiers, count: usize) {
    cx.simulate_event(MouseDownEvent {
        button: MouseButton::Left,
        position,
        modifiers,
        click_count: count,
        first_mouse: false,
    });
}

fn up_at(view: &Entity<Smoke>, cx: &mut VisualTestContext, position: Point<Pixels>, count: usize) {
    view.update(cx, |this, _| this.terminal.size = None);
    cx.simulate_event(MouseUpEvent {
        button: MouseButton::Left,
        position,
        modifiers: Modifiers::none(),
        click_count: count,
    });
}

/// What changes under a held pointer makes its release no click.
#[gpui::test]
fn issue_1457_a_release_after_a_change_sends_nothing(cx: &mut TestAppContext) {
    let (view, cx, wire) = connected(cx);
    install(&view, cx, single(|pane| pane.mouse_reporting = true));
    messages(&view, cx, &wire);
    let cell = at(&view, cx, 5, 3);
    type Change = fn(&mut Smoke);
    let cases: [(&str, Change, Change); 6] = [
        (
            "another tab",
            |this| tab(this, Some("w1:t9")),
            |this| tab(this, Some("w1:t1")),
        ),
        (
            "a switch on its way",
            |this| {
                this.terminal.navigating = Some(crate::board::Navigation {
                    boot: "boot-v1".into(),
                    revision: 1,
                    target: crate::board::Target::Command,
                    request: "issue-1457".into(),
                });
            },
            |this| this.terminal.navigating = None,
        ),
        (
            "a search holds the input",
            |this| this.find_handoff.paused = true,
            |this| this.find_handoff.paused = false,
        ),
        (
            "a composition",
            |this| this.terminal.input.composition.marked = Some(0..1),
            |this| this.terminal.input.composition.marked = None,
        ),
        ("a cancelled handoff", |this| this.handoff.cancel(), |_| {}),
        (
            "another connection",
            |this| this.terminal.link.generation += 1,
            |this| this.terminal.link.generation -= 1,
        ),
    ];
    let mut clicked = Vec::new();
    for (name, change, back) in cases {
        ready(&view, cx);
        down(cx, cell, Modifiers::none(), 1);
        // No frame between: only the release sees the change.
        view.update(cx, |this, _| change(this));
        up_at(&view, cx, cell, 1);
        view.update(cx, |this, _| {
            back(this);
            this.end_selection();
        });
        if !mouse(&view, cx, &wire).is_empty() {
            clicked.push(name);
        }
    }
    assert!(clicked.is_empty(), "{clicked:?}");
    press(&view, cx, (cell, cell), Modifiers::none());
    assert_eq!(mouse(&view, cx, &wire), click(FOCUSED, 5, 3), "and then");
}

fn tab(this: &mut Smoke, id: Option<&str>) {
    let Some(snapshot) = &mut this.terminal.live.snapshot else {
        panic!("snapshot");
    };
    Arc::make_mut(snapshot).focused_tab_id = id.map(str::to_owned);
}

/// The press that ends a composition is not an answer to the program.
#[gpui::test]
fn issue_1457_the_press_that_ends_a_composition_sends_nothing(cx: &mut TestAppContext) {
    let (view, cx, wire) = connected(cx);
    install(&view, cx, single(|pane| pane.mouse_reporting = true));
    messages(&view, cx, &wire);
    let cell = at(&view, cx, 5, 3);
    ready(&view, cx);
    view.update(cx, |this, _| {
        this.terminal.input.fresh_gesture();
        this.terminal.input.mark("かな", None);
        assert!(this.terminal.input.composition.marked.is_some());
    });
    down(cx, cell, Modifiers::none(), 1);
    view.read_with(cx, |this, _| {
        assert!(this.terminal.input.composition.marked.is_none(), "it ended");
    });
    up_at(&view, cx, cell, 1);
    assert_eq!(mouse(&view, cx, &wire), []);
}

/// "Copy on selection" copies what the person selected, not a click's cell,
/// and a quick second click is the program's as well.
#[gpui::test]
fn issue_1457_clicks_copy_nothing_and_come_in_pairs(cx: &mut TestAppContext) {
    let (view, cx, wire) = connected(cx);
    install(&view, cx, single(|pane| pane.mouse_reporting = true));
    view.update(cx, |this, _| this.handoff.copy_on_select = true);
    messages(&view, cx, &wire);
    let copies =
        |cx: &mut VisualTestContext| view.read_with(cx, |this, _| this.handoff.clipboard_writes);
    let cell = at(&view, cx, 5, 3);
    for count in [1, 2] {
        ready(&view, cx);
        down(cx, cell, Modifiers::none(), count);
        up_at(&view, cx, cell, count);
        assert_eq!(
            mouse(&view, cx, &wire),
            click(FOCUSED, 5, 3),
            "click {count}"
        );
        assert_eq!(selected(&view, cx), None);
    }
    assert_eq!(copies(cx), 0);
    let far = at(&view, cx, 9, 3);
    press(&view, cx, (cell, far), Modifiers::none());
    assert_eq!(copies(cx), 1, "a drag copies");
}

/// The program hears the modifiers of the press.
#[gpui::test]
fn issue_1457_a_click_has_the_modifiers_of_its_press(cx: &mut TestAppContext) {
    let (view, cx, wire) = connected(cx);
    install(&view, cx, single(|pane| pane.mouse_reporting = true));
    messages(&view, cx, &wire);
    let cell = at(&view, cx, 5, 3);
    let alt = Modifiers {
        alt: true,
        ..Modifiers::none()
    };
    ready(&view, cx);
    down(cx, cell, alt, 1);
    up_at(&view, cx, cell, 1);
    let mut held = Vec::new();
    for message in messages(&view, cx, &wire) {
        if let ClientMessage::ClientShellPaneInput { events, .. } = message {
            held.extend(events.into_iter().filter_map(|event| match event {
                ClientPaneInputEvent::Mouse { modifiers, .. } => Some(modifiers),
                _ => None,
            }));
        }
    }
    assert_eq!(held, [4, 4]);
}

/// Find opened by a key while the pointer was down owns the release.
#[gpui::test]
fn issue_1457_a_release_into_an_open_search_sends_nothing(cx: &mut TestAppContext) {
    let (view, cx, wire) = connected(cx);
    install(&view, cx, single(|pane| pane.mouse_reporting = true));
    messages(&view, cx, &wire);
    let cell = at(&view, cx, 5, 3);
    ready(&view, cx);
    down(cx, cell, Modifiers::none(), 1);
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            let click = this.handoff.click.take();
            assert!(click.is_some(), "a press");
            // The quiet peer offers no search.
            let search = Method::PaneCopySearch.as_str().to_owned();
            this.terminal.live.methods.push(search.clone());
            match this.terminal.link.inbox.lock() {
                Ok(mut live) => live.methods.push(search),
                Err(_) => panic!("inbox"),
            }
            this.open_find(window, cx);
            assert!(this.find.is_some());
            // Opening it cancels a handoff; the release must not need that.
            this.handoff.click = click;
            this.find_handoff.paused = false;
        });
    });
    up_at(&view, cx, cell, 1);
    assert_eq!(mouse(&view, cx, &wire), []);
}
