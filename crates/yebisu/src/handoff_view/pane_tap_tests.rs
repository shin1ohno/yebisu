//! Issue 7: a tap on a split pane focuses it, through GPUI's real touch and
//! mouse dispatch, on a drawn Herdr 2 tab and on the Herdr 1 wire peer.
use crate::{
    app::Smoke,
    mock_peer,
    shell::swipe::touch::{Wire, drag, pump, tap, three_panes},
};
use gpui::{
    Entity, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point,
    TestAppContext, TouchPhase, VisualTestContext, point, px, size,
};
use sheprd_client::protocol::{ClientMessage, PaneSurfacePane, SurfaceRect};
use std::{
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};

fn focused(this: &Smoke) -> Option<usize> {
    let tab = this.core_tabs().into_iter().find(|tab| tab.active)?;
    Some(tab.focused_pane)
}

/// The middle of drawn pane `index`'s cells, and the top left of its frame.
fn places(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    index: usize,
) -> (Point<Pixels>, Point<Pixels>) {
    view.read_with(cx, |this, _| {
        let (_, surface) = this
            .terminal
            .coherent_frame()
            .unwrap_or_else(|| panic!("frame"));
        let panes = this.terminal.geometry.framed_panes(&surface);
        let pane = panes.get(index).unwrap_or_else(|| panic!("pane {index}"));
        (pane.body.center(), pane.outline.origin)
    })
}

fn tap_pane(view: &Entity<Smoke>, cx: &mut VisualTestContext, index: usize) {
    let (middle, _) = places(view, cx, index);
    tap(cx, middle);
}

fn arrives(view: &Entity<Smoke>, cx: &mut VisualTestContext, pane: usize, what: &str) {
    pump(view, cx, what, |this| {
        focused(this) == Some(pane) && this.terminal.input.ready
    });
}

/// Lets a wrong command arrive, then checks that `pane` still has the focus.
fn stays(view: &Entity<Smoke>, cx: &mut VisualTestContext, pane: usize, what: &str) {
    let until = Instant::now() + Duration::from_millis(150);
    while Instant::now() < until {
        view.update(cx, |this, cx| this.poll_terminal(cx));
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(
        view.read_with(cx, |this, _| focused(this)),
        Some(pane),
        "{what}"
    );
}

/// Types `text` as UIKit does and returns the channel it is written to; no
/// other terminal may get anything meanwhile.
fn typed(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    wire: &Wire,
    text: &str,
) -> (u32, Vec<(u32, Vec<u8>)>) {
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            gpui::EntityInputHandler::replace_text_in_range(this, None, text, window, cx);
        });
    });
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut seen = Vec::new();
    loop {
        cx.run_until_parked();
        view.update(cx, |this, cx| this.poll_terminal(cx));
        if let Ok((channel, bytes)) = wire.recv_timeout(Duration::from_millis(5)) {
            let found = String::from_utf8_lossy(&bytes).contains(text);
            seen.push((channel, bytes));
            if found {
                return (channel, seen);
            }
        }
        assert!(Instant::now() < deadline, "{text:?} not written: {seen:?}");
    }
}

fn click(cx: &mut VisualTestContext, at: Point<Pixels>, count: usize) {
    cx.simulate_event(MouseDownEvent {
        button: MouseButton::Left,
        position: at,
        modifiers: Modifiers::none(),
        click_count: count,
        first_mouse: false,
    });
    cx.simulate_event(MouseUpEvent {
        button: MouseButton::Left,
        position: at,
        modifiers: Modifiers::none(),
        click_count: count,
    });
    cx.run_until_parked();
}

#[gpui::test]
fn issue_7_a_tap_on_a_split_pane_focuses_it_and_typing_goes_there(cx: &mut TestAppContext) {
    let (view, cx, wire) = three_panes(cx, "pane-tap");
    let (middle, _) = places(&view, cx, 0);
    arrives(&view, cx, 2, "the new pane has the focus");
    tap_pane(&view, cx, 2);
    let (last, _) = typed(&view, cx, &wire, "before");
    tap(cx, middle);
    arrives(&view, cx, 0, "a finger's tap");
    view.read_with(cx, |this, _| {
        assert!(!this.handoff.blocks_input(), "a selection holds typing");
        assert!(
            !this.terminal.input.requires_gesture(),
            "another tap is asked for"
        );
    });
    let (first, seen) = typed(&view, cx, &wire, "here");
    assert_ne!(first, last, "typed into the pane that had the focus before");
    assert!(
        seen.iter().all(|(channel, _)| *channel == first),
        "the tap itself reached a program: {seen:?}"
    );
    let (second, _) = places(&view, cx, 1);
    click(cx, second, 1);
    arrives(&view, cx, 1, "a pointer's click");
}

/// The setting Start: Select, and a pane's name and padding, where no
/// selection can start.
#[gpui::test]
fn a_tap_focuses_the_pane_wherever_it_lands_and_however_selections_start(cx: &mut TestAppContext) {
    let (view, cx, _wire) = three_panes(cx, "pane-tap-places");
    arrives(&view, cx, 2, "the new pane has the focus");
    let corner = places(&view, cx, 0).1;
    tap(cx, corner + point(px(40.), px(3.)));
    arrives(&view, cx, 0, "its border");
    let name = places(&view, cx, 1).1;
    tap(cx, name + point(px(40.), px(-6.)));
    arrives(&view, cx, 1, "its name, above the border");
    let gap = places(&view, cx, 0).1 - point(px(4.), px(-200.));
    let line = places(&view, cx, 2).1 - point(px(4.), px(-200.));
    for at in [gap, line] {
        tap(cx, at);
        stays(&view, cx, 1, "the gap between two panes belongs to neither");
    }
    view.update(cx, |this, _| this.handoff.drag_select = false);
    tap_pane(&view, cx, 2);
    arrives(&view, cx, 2, "Start: Select");
}

/// A drag, Select mode, a second click and a pan are no taps.
#[gpui::test]
fn selecting_and_scrolling_in_another_pane_keep_the_focus(cx: &mut TestAppContext) {
    let (view, cx, _wire) = three_panes(cx, "pane-tap-select");
    arrives(&view, cx, 2, "the new pane has the focus");
    let (at, _) = places(&view, cx, 0);
    let end = at + point(px(120.), px(0.));
    cx.simulate_event(MouseDownEvent {
        button: MouseButton::Left,
        position: at,
        modifiers: Modifiers::none(),
        click_count: 1,
        first_mouse: false,
    });
    cx.simulate_event(MouseMoveEvent {
        position: end,
        pressed_button: Some(MouseButton::Left),
        modifiers: Modifiers::none(),
    });
    cx.simulate_event(MouseUpEvent {
        button: MouseButton::Left,
        position: end,
        modifiers: Modifiers::none(),
        click_count: 1,
    });
    stays(&view, cx, 2, "a drag");
    let range = |this: &Smoke| {
        this.handoff
            .selection
            .as_ref()
            .map(|selection| selection.anchor != selection.end)
    };
    assert_eq!(view.read_with(cx, |this, _| range(this)), Some(true));

    click(cx, at, 2);
    stays(&view, cx, 2, "a double click");
    assert_eq!(view.read_with(cx, |this, _| range(this)), Some(false));

    view.update(cx, |this, _| {
        this.handoff.selection = None;
        this.toggle_selection();
        assert!(this.handoff.select_mode);
    });
    cx.run_until_parked();
    tap(cx, at);
    stays(&view, cx, 2, "Select mode");
    view.update(cx, |this, _| this.toggle_selection());
    cx.run_until_parked();
    drag(cx, at, 0., 90., TouchPhase::Ended);
    drag(cx, at, 90., 0., TouchPhase::Ended);
    stays(&view, cx, 2, "a pan");
}

const FOCUSED: &str = "w1:p1";

/// Two panes that read the mouse, side by side, on the Herdr 1 peer.
fn herdr1(
    cx: &mut TestAppContext,
) -> (
    Entity<Smoke>,
    &mut VisualTestContext,
    mpsc::Receiver<ClientMessage>,
    String,
) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1376.), px(1032.)));
    let (client, receipts) =
        mock_peer::connect_quiet().unwrap_or_else(|error| panic!("peer: {error}"));
    view.update(cx, |this, _| {
        this.select_host("pane-tap");
        let generation = this.terminal.link.reset();
        this.terminal.link.install(generation, Ok(client));
        this.terminal.open = true;
    });
    pump(&view, cx, "a frame", |this| {
        this.terminal.coherent_frame().is_some()
    });
    let other = view.update(cx, |this, _| {
        let live = &mut this.terminal.live;
        let snapshot = live.snapshot.as_ref().unwrap_or_else(|| panic!("snapshot"));
        assert_eq!(snapshot.focused_pane_id.as_deref(), Some(FOCUSED));
        let other = snapshot
            .panes
            .iter()
            .find(|pane| {
                Some(&pane.tab_id) == snapshot.focused_tab_id.as_ref() && pane.pane_id != FOCUSED
            })
            .unwrap_or_else(|| panic!("a second pane"))
            .pane_id
            .clone();
        let mut surface = (**live.surface.as_ref().unwrap_or_else(|| panic!("surface"))).clone();
        surface.panes = vec![pane(FOCUSED, 0, 40), pane(&other, 41, 39)];
        let surface = Arc::new(surface);
        live.surface = Some(surface.clone());
        match this.terminal.link.inbox.lock() {
            Ok(mut inbox) => inbox.surface = Some(surface),
            Err(_) => panic!("inbox"),
        }
        other
    });
    cx.run_until_parked();
    (view, cx, receipts, other)
}

fn pane(id: &str, x: u16, width: u16) -> PaneSurfacePane {
    let rect = SurfaceRect {
        x,
        y: 0,
        width,
        height: 24,
    };
    PaneSurfacePane {
        pane_id: id.into(),
        content_revision: 1,
        rect,
        inner_rect: rect,
        scrollbar_rect: None,
        scroll: None,
        focused: id == FOCUSED,
        mouse_reporting: true,
        sgr_pixel_mouse: false,
        alternate_screen_active: true,
        pixel_width: 0,
        pixel_height: 0,
    }
}

/// The panes asked to focus until the peer is quiet; input to a pane fails.
fn focuses(receipts: &mpsc::Receiver<ClientMessage>) -> Vec<String> {
    let mut found = Vec::new();
    while let Ok(message) = receipts.recv_timeout(Duration::from_millis(200)) {
        match message {
            ClientMessage::ClientShellEndpointRequest { request, .. } => {
                let request: serde_json::Value =
                    serde_json::from_str(&request).unwrap_or_else(|e| panic!("request: {e}"));
                if request["method"] == "pane.focus" {
                    found.push(
                        request["params"]["pane_id"]
                            .as_str()
                            .unwrap_or("")
                            .to_owned(),
                    );
                }
            }
            ClientMessage::ClientShellPaneInput { events, .. } => {
                panic!("a program got {events:?}");
            }
            _ => {}
        }
    }
    found
}

/// Issue 1412: a tap that brings the window or a pane to the front must not
/// answer a prompt in a program that reads the mouse.
#[gpui::test]
fn issue_1412_a_tap_on_a_pane_that_reads_the_mouse_only_focuses_it(cx: &mut TestAppContext) {
    let (view, cx, receipts, other) = herdr1(cx);
    let (here, _) = places(&view, cx, 0);
    let (there, _) = places(&view, cx, 1);
    focuses(&receipts);
    tap(cx, here);
    assert_eq!(focuses(&receipts), Vec::<String>::new(), "it has the focus");
    cx.simulate_event(MouseDownEvent {
        button: MouseButton::Left,
        position: there,
        modifiers: Modifiers::none(),
        click_count: 1,
        first_mouse: true,
    });
    cx.simulate_event(MouseUpEvent {
        button: MouseButton::Left,
        position: there,
        modifiers: Modifiers::none(),
        click_count: 1,
    });
    cx.run_until_parked();
    // One request: the second tap waits for the first one's answer.
    tap(cx, there);
    assert_eq!(focuses(&receipts), [other]);
}

/// Copy on selection copies what was selected, never the one cell of a tap
/// that only moved the focus.
#[gpui::test]
fn a_tap_that_moves_the_focus_copies_nothing(cx: &mut TestAppContext) {
    let (view, cx, _wire) = three_panes(cx, "pane-tap-copy");
    arrives(&view, cx, 2, "the new pane has the focus");
    view.update(cx, |this, _| this.handoff.copy_on_select = true);
    let before = view.read_with(cx, |this, _| this.handoff.clipboard_writes);
    tap_pane(&view, cx, 0);
    arrives(&view, cx, 0, "the tap");
    assert_eq!(
        view.read_with(cx, |this, _| this.handoff.clipboard_writes),
        before
    );
}
