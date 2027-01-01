//! Shared fixtures for the Select-mode finger drag tests: a Herdr 1 wire
//! peer whose frame is `mock_peer::surface`, raw `TouchEvent`s through
//! GPUI's real recognizer, and the peer's receipts read up to a sentinel.
use crate::{app::Smoke, mock_peer};
use gpui::{
    Context, DispatchPhase, Entity, Pixels, Point, Render, TestAppContext, TouchDragEvent,
    TouchEvent, TouchId, TouchPhase, VisualTestContext, Window, canvas, div, point, prelude::*, px,
    size,
};
use sheprd_client::protocol::{ClientMessage, ClientPaneInputEvent, PaneSurfacePane, SurfaceRect};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};

pub(crate) type Wire = mpsc::Receiver<ClientMessage>;
pub(crate) const PANE: &str = "w1:p1";
const END: &str = "touch-selection-end";

/// A connected Herdr 1 terminal at 1200x1000 on the quiet peer, with one
/// focused pane over the 80x24 frame so finger pans reach its wheel.
pub(crate) fn connected<'a>(
    cx: &'a mut TestAppContext,
    host: &str,
) -> (Entity<Smoke>, &'a mut VisualTestContext, Wire) {
    connected_with(cx, host, mock_peer::connect_quiet)
}

pub(crate) fn connected_with<'a>(
    cx: &'a mut TestAppContext,
    host: &str,
    peer: fn() -> crate::Result<(sheprd_client::Client, Wire)>,
) -> (Entity<Smoke>, &'a mut VisualTestContext, Wire) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(size(px(1200.), px(1000.)));
    let (client, wire) = peer().unwrap_or_else(|e| panic!("peer: {e}"));
    view.update(cx, |this, _| {
        this.select_host(host);
        let generation = this.terminal.link.reset();
        this.terminal.link.install(generation, Ok(client));
        this.terminal.open = true;
    });
    pump(&view, cx, |this| {
        this.terminal.live.surface.is_some() && this.handoff.stamp.is_some()
    });
    view.update(cx, |this, _| {
        let Some(shown) = this.terminal.live.surface.as_ref() else {
            panic!("surface");
        };
        let rect = SurfaceRect {
            x: 0,
            y: 0,
            width: shown.frame.width,
            height: shown.frame.height,
        };
        let mut surface = (**shown).clone();
        surface.panes = vec![PaneSurfacePane {
            pane_id: PANE.into(),
            content_revision: 1,
            rect,
            inner_rect: rect,
            scrollbar_rect: None,
            scroll: None,
            focused: true,
            mouse_reporting: false,
            sgr_pixel_mouse: false,
            alternate_screen_active: false,
            pixel_width: 0,
            pixel_height: 0,
        }];
        let surface = Arc::new(surface);
        this.terminal.live.surface = Some(surface.clone());
        match this.terminal.link.inbox.lock() {
            Ok(mut live) => live.surface = Some(surface),
            Err(_) => panic!("inbox"),
        }
    });
    cx.run_until_parked();
    ready(&view, cx);
    (view, cx, wire)
}

/// Polls the terminal, as the app's timer does, until `done`.
pub(crate) fn pump(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    done: impl Fn(&Smoke) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        cx.run_until_parked();
        if view.update(cx, |this, cx| {
            this.poll_terminal(cx);
            done(this)
        }) {
            return;
        }
        assert!(Instant::now() < deadline, "terminal state timeout");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The quiet peer never answers a resize; clear the request as a matching
/// frame would, so input is ready (terminal_wheel_tests::ready).
pub(crate) fn ready(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    // A pending draw would request a resize again before the next event.
    cx.run_until_parked();
    view.update(cx, |this, _| {
        this.terminal.size = None;
        this.refresh_terminal_input();
    });
}

/// Turns Select on through the overflow menu's action.
pub(crate) fn select_on(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    ready(view, cx);
    view.update(cx, |this, _| {
        if !this.handoff.select_mode {
            this.toggle_selection();
        }
    });
    cx.run_until_parked();
    ready(view, cx);
    assert!(view.read_with(cx, |this, _| this.handoff.select_mode));
}

/// The window point at the centre of frame cell (`column`, `row`).
pub(crate) fn cell(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    column: u16,
    row: u16,
) -> Point<Pixels> {
    view.read_with(cx, |this, _| {
        let g = this.terminal.geometry;
        assert!(g.grid.size.height > px(60.), "terminal must be laid out");
        g.grid.origin
            + point(
                px((f32::from(column) + 0.5) * g.cell_width),
                px((f32::from(row) + 0.5) * g.cell_height),
            )
    })
}

pub(crate) fn touch(cx: &mut VisualTestContext, id: u64, phase: TouchPhase, at: Point<Pixels>) {
    cx.simulate_event(TouchEvent {
        id: TouchId(id),
        phase,
        position: at,
        predicted_position: None,
        force: None,
    });
}

/// A contact that starts at `from`, moves through `through` and lifts at
/// the last point, with input ready before it lands.
pub(crate) fn drag(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    id: u64,
    from: Point<Pixels>,
    through: &[Point<Pixels>],
) {
    ready(view, cx);
    touch(cx, id, TouchPhase::Started, from);
    for at in through {
        touch(cx, id, TouchPhase::Moved, *at);
    }
    touch(
        cx,
        id,
        TouchPhase::Ended,
        through.last().copied().unwrap_or(from),
    );
}

/// The selection's anchor, end and dragging flag.
pub(crate) type Range = ((u16, u16), (u16, u16), bool);
pub(crate) fn range(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Option<Range> {
    view.read_with(cx, |this, _| {
        this.handoff
            .selection
            .as_ref()
            .map(|s| (s.anchor, s.end, s.dragging))
    })
}

/// The production QA projection's `owned` field.
pub(crate) fn owned(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> bool {
    view.read_with(cx, |this, _| {
        this.touch_selection_qa().get("owned") == Some(&serde_json::json!(true))
    })
}

/// The text of the current selection as Copy would write it.
pub(crate) fn selected(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Option<String> {
    view.read_with(cx, |this, _| {
        let surface = this.terminal.live.surface.as_ref()?;
        this.handoff
            .selection
            .as_ref()?
            .surface_text(surface, false)
    })
}

pub(crate) fn clipboard(cx: &mut VisualTestContext) -> Option<String> {
    cx.read_from_clipboard().and_then(|item| item.text())
}

pub(crate) fn writes(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> usize {
    view.read_with(cx, |this, _| this.handoff.clipboard_writes)
}

/// Every input event the peer received before a sentinel paste sent now,
/// past any selection: what the terminal really got.
pub(crate) fn received(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    wire: &Wire,
) -> Vec<ClientPaneInputEvent> {
    // A long run before it can still fill the connection's queue.
    let until = Instant::now() + Duration::from_secs(5);
    view.update(cx, |this, _| {
        let handle = this.terminal.link.handle.as_ref();
        let handle = handle.unwrap_or_else(|| panic!("handle"));
        let end = || [ClientPaneInputEvent::Paste(END.into())];
        while let Err(error) = handle.send_input("boot-v1", PANE, end()) {
            let full = error.to_string().contains("queue is full");
            assert!(full && Instant::now() < until, "sentinel: {error}");
            std::thread::sleep(Duration::from_millis(1));
        }
    });
    let mut events = Vec::new();
    loop {
        let message = wire
            .recv_timeout(Duration::from_secs(5))
            .unwrap_or_else(|e| panic!("wire: {e}"));
        if let ClientMessage::ClientShellPaneInput { events: batch, .. } = message {
            for event in batch {
                if event == ClientPaneInputEvent::Paste(END.into()) {
                    return events;
                }
                events.push(event);
            }
        }
    }
}

/// The wheel lines the peer received, summed over every event.
pub(crate) fn wheel_lines(events: &[ClientPaneInputEvent]) -> u16 {
    events
        .iter()
        .map(|event| match event {
            ClientPaneInputEvent::Mouse { lines, .. } => *lines,
            _ => 0,
        })
        .sum()
}

/// The start gates' inputs, for a refused claim's message.
pub(crate) fn why(view: &Entity<Smoke>, cx: &mut VisualTestContext, at: Point<Pixels>) -> String {
    cx.update(|window, cx| {
        view.update(cx, |this, _| {
            format!(
                "select {} stamp {} ready {} hold {} active {} front {} contains {} cell {:?} coherent {} geometry {:?}",
                this.handoff.select_mode,
                this.handoff.stamp.is_some(),
                this.terminal.input.ready,
                this.terminal.input.holds_size(),
                window.is_window_active(),
                this.front_layers.covers(at, window),
                this.terminal.geometry.contains(at),
                this.terminal
                    .live
                    .surface
                    .as_ref()
                    .and_then(|s| this.terminal.geometry.cell_at(s, at, None)),
                this.terminal.coherent_frame().is_some(),
                this.terminal.geometry.grid,
            )
        })
    })
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Cover {
    /// An occluding control: the terminal's canvas is not hovered there.
    Occlude,
    /// A non-occluding front layer (the Jump button's kind).
    Front,
    /// A listener above the terminal that claims touch drags itself.
    Claimer,
}

/// The app's root with an 80x50 control at `at` over the terminal while
/// `shown`; `hits` counts its taps (or, for `Claimer`, its claims).
pub(crate) struct Overlay {
    pub view: Entity<Smoke>,
    pub at: Point<Pixels>,
    pub cover: Cover,
    pub shown: Rc<Cell<bool>>,
    pub hits: Rc<RefCell<usize>>,
}
impl Render for Overlay {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let root = div().relative().size_full().child(self.view.clone());
        if !self.shown.get() {
            return root;
        }
        let hits = self.hits.clone();
        let registry = self.view.read(cx).front_layers.clone();
        let button = div()
            .id("touch-overlay-button")
            .w(px(80.))
            .h(px(50.))
            .when(self.cover == Cover::Occlude, |d| d.occlude())
            .on_click(move |_, _, _| *hits.borrow_mut() += 1)
            .into_any_element();
        let hits = self.hits.clone();
        let layer = match self.cover {
            Cover::Occlude => button,
            Cover::Front => crate::front_layer::front_layer(button, registry).into_any_element(),
            Cover::Claimer => canvas(
                |_, _, _| (),
                move |bounds, _, window, _| {
                    let hits = hits.clone();
                    window.on_mouse_event(move |event: &TouchDragEvent, phase, window, _| {
                        if phase == DispatchPhase::Bubble
                            && event.phase == TouchPhase::Started
                            && bounds.contains(&event.start_position)
                        {
                            *hits.borrow_mut() += 1;
                            window.prevent_default();
                        }
                    });
                },
            )
            .size_full()
            .into_any_element(),
        };
        root.child(
            div()
                .debug_selector(|| "touch-overlay".into())
                .absolute()
                .left(self.at.x)
                .top(self.at.y)
                .w(px(80.))
                .h(px(50.))
                .child(layer),
        )
    }
}

/// Puts `view` under an overlay at `at`; returns its `shown` and `hits`.
pub(crate) fn overlay(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    at: Point<Pixels>,
    cover: Cover,
    shown: bool,
) -> (Rc<Cell<bool>>, Rc<RefCell<usize>>) {
    let flag = Rc::new(Cell::new(shown));
    let hits = Rc::new(RefCell::new(0));
    cx.update(|window, cx| {
        let (view, shown, hits) = (view.clone(), flag.clone(), hits.clone());
        window.replace_root(cx, move |_, _| Overlay {
            view,
            at,
            cover,
            shown,
            hits,
        });
    });
    cx.run_until_parked();
    (flag, hits)
}
