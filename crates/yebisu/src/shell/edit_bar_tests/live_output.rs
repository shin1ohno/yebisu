//! The reported failure: the edit bar stayed on screen and did nothing.
//! The draw for the program's next frame built the bar, then ended the
//! selection (publish_native_edits checks it after the screen), and nothing
//! asked for another frame: the bar stayed without the selection it acts on,
//! Copy copied nothing and a pointer press only made the bar redraw away.
//! Each case selects with a real pointer drag below the bar, lets the program
//! write, then presses a button by its painted position with a raw touch or a
//! pointer click, as on the iPad.
use crate::{app::Smoke, core::Command, shell::edit_bar::EditBarItem};
use gpui::{
    Bounds, ClipboardItem, Entity, Modifiers, MouseButton, Pixels, Point, ScrollDelta, ScrollEvent,
    ScrollSource, TestAppContext, TouchEvent, TouchId, TouchPhase, VisualTestContext, point, px,
    size,
};
use sheprd_client::protocol::ClientPaneInputEvent;
use std::{
    sync::mpsc,
    time::{Duration, Instant},
};

pub(super) type Wire = mpsc::Receiver<(u32, Vec<u8>)>;

const ITEMS: [(EditBarItem, &str); 6] = [
    (EditBarItem::Copy, "edit-bar-copy"),
    (EditBarItem::CopyOneLine, "edit-bar-copy-one-line"),
    (EditBarItem::Quote, "edit-bar-quote"),
    (EditBarItem::Paste, "edit-bar-paste"),
    (EditBarItem::PasteImage, "edit-bar-paste-image"),
    (EditBarItem::Cancel, "edit-bar-cancel"),
];
/// Standard frame, and a compact window (below the compact width).
const WIDTHS: [f32; 2] = [1200., 340.];
const PASTED: &str = "edit-bar-pasted";

#[derive(Clone, Copy, Debug)]
enum Input {
    Touch,
    Pointer,
}

pub(super) fn pump(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    what: &str,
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
        assert!(Instant::now() < deadline, "{what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Polls until no new frame arrived for a while, then lets the window draw
/// what the polls asked for (and nothing more: no extra notify).
fn settle(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    let revision = |cx: &mut VisualTestContext| {
        view.read_with(cx, |this, _| {
            this.terminal
                .live
                .surface
                .as_ref()
                .map(|s| s.surface_revision)
        })
    };
    let deadline = Instant::now() + Duration::from_secs(10);
    let (mut last, mut quiet) = (revision(cx), 0);
    while quiet < 10 {
        assert!(Instant::now() < deadline, "the frame never settled");
        std::thread::sleep(Duration::from_millis(5));
        view.update(cx, |this, cx| this.poll_terminal(cx));
        cx.run_until_parked();
        let now = revision(cx);
        quiet = if now == last { quiet + 1 } else { 0 };
        last = now;
    }
}

fn shows(this: &Smoke, text: &str) -> bool {
    let surface = this.terminal.live.surface.as_ref();
    surface.is_some_and(|surface| {
        let frame = &surface.frame;
        frame
            .cells
            .chunks(usize::from(frame.width).max(1))
            .any(|row| {
                let row: String = row.iter().map(|cell| cell.symbol.as_str()).collect();
                row.contains(text)
            })
    })
}

/// The program writes `text` (the mock core echoes it into the pane), and the
/// screen shows `shown`, its last part.
fn program_writes(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    wire: &Wire,
    text: &str,
    shown: &str,
) {
    let destination = view.update(cx, |this, _| {
        crate::terminal_input::destination(&this.terminal.live, this.terminal.link.generation)
            .unwrap_or_else(|| panic!("destination"))
    });
    view.update(cx, |this, _| {
        this.terminal
            .core
            .as_ref()
            .unwrap_or_else(|| panic!("core session"))
            .send(Command::Input(
                destination,
                ClientPaneInputEvent::TextCommit(text.into()),
            ))
            .unwrap_or_else(|e| panic!("command: {e}"));
    });
    let deadline = Instant::now() + Duration::from_secs(10);
    while !wire
        .recv_timeout(Duration::from_millis(5))
        .is_ok_and(|(_, bytes)| bytes == text.as_bytes())
    {
        assert!(Instant::now() < deadline, "{text:?} not written");
        view.update(cx, |this, cx| this.poll_terminal(cx));
    }
    // The terminal has the text now, but its echo is still to come. On a busy
    // machine a quiet moment is no sign of it: a selection made before the
    // echo would end with it.
    pump(view, cx, "the echo", |this| shows(this, shown));
    settle(view, cx);
}

/// A Herdr 2 pane at `width` x 1000 with eight lines of output.
pub(super) fn session<'a>(
    cx: &'a mut TestAppContext,
    host: &str,
    width: f32,
) -> (Entity<Smoke>, &'a mut VisualTestContext, Wire) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(width), px(1000.)));
    let (backend, wire) =
        crate::core_mock::recorded(false).unwrap_or_else(|e| panic!("mock core: {e}"));
    view.update(cx, |this, cx| {
        this.select_host(host);
        this.connect_core_using(cx, move |_| Ok(backend));
    });
    pump(&view, cx, "input ready", |this| this.terminal.input.ready);
    // The same eight lines in one program write: one wire echo and one
    // settle instead of eight (SH1-499). The output after the selection,
    // which these cases test, is still its own write.
    let rows = (0..8)
        .map(|row| format!("row {row} text\r\n"))
        .collect::<String>();
    program_writes(&view, cx, &wire, &rows, "row 7 text");
    (view, cx, wire)
}

fn cell(view: &Entity<Smoke>, cx: &mut VisualTestContext, col: f32, row: f32) -> Point<Pixels> {
    let g = view.read_with(cx, |this, _| this.terminal.geometry);
    point(
        g.grid.origin.x + px((col + 0.5) * g.cell_width),
        g.grid.origin.y + px((row + 0.5) * g.cell_height),
    )
}

/// A trackpad drag from row 3 to row 5, below the bar at the terminal's top.
pub(super) fn drag_select(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    let (from, to) = (cell(view, cx, 1., 3.), cell(view, cx, 6., 5.));
    cx.simulate_mouse_move(from, None, Modifiers::none());
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    view.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    assert!(
        view.read_with(cx, |this, _| this.is_selecting()),
        "no selection"
    );
}

/// The visible middle of `selector` inside the bar, scrolling an
/// overflowing bar sideways first when the button is out of its view.
fn button(cx: &mut VisualTestContext, selector: &'static str) -> Option<Point<Pixels>> {
    for _ in 0..2 {
        let bar = cx.debug_bounds("edit-bar")?;
        let shown = cx.debug_bounds(selector)?.intersect(&bar);
        if shown.size.width > px(16.) {
            return Some(shown.center());
        }
        swipe_left(cx, bar);
    }
    None
}

fn swipe_left(cx: &mut VisualTestContext, bar: Bounds<Pixels>) {
    cx.simulate_event(ScrollEvent {
        position: bar.center(),
        delta: ScrollDelta::Pixels(point(px(-400.), px(0.))),
        modifiers: Modifiers::none(),
        touch_phase: TouchPhase::Started,
        source: ScrollSource::Touch,
    });
    cx.run_until_parked();
}

fn press(cx: &mut VisualTestContext, at: Point<Pixels>, input: Input) {
    match input {
        Input::Touch => {
            for phase in [TouchPhase::Started, TouchPhase::Ended] {
                cx.simulate_event(TouchEvent {
                    id: TouchId(1),
                    phase,
                    position: at,
                    predicted_position: None,
                    force: None,
                });
            }
        }
        Input::Pointer => {
            cx.simulate_mouse_move(at, None, Modifiers::none());
            cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
            // A real click spans frames: draw what the press asked for.
            cx.run_until_parked();
            cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
        }
    }
    cx.run_until_parked();
}

fn clipboard(cx: &mut VisualTestContext) -> Option<String> {
    cx.update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text()))
}

/// Output on another row leaves the selection, so every button the bar
/// shows does its action, touched or clicked, in both frames.
#[gpui::test]
fn every_edit_bar_button_acts_after_output_elsewhere(cx: &mut TestAppContext) {
    let mut out_of_bar = Vec::new();
    for width in WIDTHS {
        for input in [Input::Touch, Input::Pointer] {
            for (item, selector) in ITEMS {
                let case = format!("{item:?} {input:?} width {width}");
                let host = format!("edit-bar-live-{selector}-{input:?}-{width}");
                let (view, cx, wire) = session(cx, &host, width);
                drag_select(&view, cx);
                let (copy, one_line) = view.read_with(cx, |this, _| {
                    let selection = this.handoff.selection.as_ref().unwrap_or_else(|| panic!());
                    let surface = this
                        .terminal
                        .live
                        .surface
                        .as_ref()
                        .unwrap_or_else(|| panic!());
                    (
                        selection.surface_text(surface, false),
                        selection.surface_text(surface, true),
                    )
                });
                program_writes(&view, cx, &wire, "tick", "tick");
                assert!(
                    view.read_with(cx, |this, _| this.handoff.selection.is_some()),
                    "{case}: output on another row ended the selection"
                );
                let Some(at) = button(cx, selector) else {
                    out_of_bar.push((item, width));
                    continue;
                };
                cx.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string(PASTED.into())));
                press(cx, at, input);
                let (pressed, selection, writes) = view.read_with(cx, |this, _| {
                    (
                        this.shell.edit_bar.pressed.clone(),
                        this.handoff.selection.is_some(),
                        this.handoff.clipboard_writes,
                    )
                });
                assert_eq!(pressed, [item], "{case}: the press reached");
                match item {
                    EditBarItem::Copy | EditBarItem::CopyOneLine => {
                        let want = if item == EditBarItem::Copy {
                            &copy
                        } else {
                            &one_line
                        };
                        assert_eq!(clipboard(cx).as_ref(), want.as_ref(), "{case}: copied");
                        assert!(
                            // Three rows of program output, wherever the
                            // pane's banner has scrolled them.
                            want.as_deref()
                                .is_some_and(|t| t.lines().count() == 3 && t.contains("row ")),
                            "{case}: selected {want:?}"
                        );
                        assert!(selection, "{case}: Copy keeps the selection");
                    }
                    EditBarItem::Quote => {
                        let quoted = view.read_with(cx, |this, cx| {
                            let field = this.compose_field()?;
                            Some(field.read(cx).composer().view().text.lines().count())
                        });
                        assert_eq!(quoted, Some(4), "{case}: three rows, an empty line");
                        assert!(writes == 0, "{case}: Quote copied");
                    }
                    EditBarItem::Paste => {
                        let deadline = Instant::now() + Duration::from_secs(10);
                        while !wire
                            .recv_timeout(Duration::from_millis(5))
                            .is_ok_and(|(_, b)| String::from_utf8_lossy(&b).contains(PASTED))
                        {
                            assert!(Instant::now() < deadline, "{case}: nothing pasted");
                            view.update(cx, |this, cx| this.poll_terminal(cx));
                        }
                        assert!(!selection, "{case}: Paste resumes typing");
                    }
                    EditBarItem::PasteImage => assert!(!selection, "{case}: Paste image started"),
                    EditBarItem::Cancel => {
                        assert!(!selection && writes == 0, "{case}: Cancel");
                        assert!(!view.read_with(cx, |this, _| this.is_selecting()), "{case}");
                    }
                }
            }
        }
    }
    // Only the compact bar moves Quote and Paste image to the ... menu
    // (edit_bar_fit).
    let moved = [(EditBarItem::Quote, 340.), (EditBarItem::PasteImage, 340.)];
    assert_eq!(out_of_bar, [moved, moved].concat());
}

/// Output over the selected cells ends the selection; the same poll takes
/// the bar off screen, so no dead bar is left to press.
#[gpui::test]
fn output_over_the_selection_takes_the_edit_bar_away(cx: &mut TestAppContext) {
    for input in [Input::Touch, Input::Pointer] {
        let host = format!("edit-bar-live-overwrite-{input:?}");
        let (view, cx, wire) = session(cx, &host, 1200.);
        drag_select(&view, cx);
        let copy = button(cx, "edit-bar-copy").unwrap_or_else(|| panic!("Copy"));
        // Rewrite row 4 (1-based 5), one of the selected rows.
        program_writes(&view, cx, &wire, "\x1b[5;1Hrewritten", "rewritten");
        assert!(
            view.read_with(cx, |this, _| this.handoff.selection.is_none()),
            "{input:?}: the selected text changed but the selection stayed"
        );
        assert!(
            cx.debug_bounds("edit-bar").is_none(),
            "{input:?}: the edit bar is still drawn without a selection"
        );
        press(cx, copy, input);
        let (pressed, writes) = view.read_with(cx, |this, _| {
            (
                this.shell.edit_bar.pressed.clone(),
                this.handoff.clipboard_writes,
            )
        });
        assert_eq!((pressed, writes), (Vec::new(), 0), "{input:?}");
    }
}
