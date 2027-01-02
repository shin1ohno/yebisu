//! Quote from every place a selection can be in, and into every state its
//! draft can have (herdr-app #1110, #691).
use super::quote::{assert_draft, draft, drag, offered, show, showing, tap};
use crate::{
    app::Smoke,
    handoff::Payload,
    handoff_view::touch_selection_fixture::{clipboard, range, ready, received, touch},
    settings::look::InterfaceText,
    shell::edit_bar::place::CANVAS_MARGIN,
};
use gpui::{
    Entity, Modifiers, MouseButton, TestAppContext, TouchPhase, VisualTestContext, px, size,
};
use sheprd_client::protocol::{PaneSurfacePane, SurfaceRect};
use std::time::Duration;
use yebisu_parity::compose::{MAX_TEXT_BYTES, Msg};

/// Changes the draft in the open sheet, then closes the sheet.
fn leave(view: &Entity<Smoke>, cx: &mut VisualTestContext, msg: Option<Msg>) {
    if let Some(msg) = msg {
        let field = view
            .read_with(cx, |this, _| this.compose_field())
            .unwrap_or_else(|| panic!("the sheet did not open"));
        cx.update(|window, cx| field.update(cx, |field, cx| field.update(msg, window, cx)));
    }
    cx.update(|window, cx| view.update(cx, |this, cx| this.close_compose(window, cx)));
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_millis(400));
    cx.run_until_parked();
    ready(view, cx);
}

fn open(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    cx.update(|window, cx| view.update(cx, |this, cx| this.open_compose(window, cx)));
    cx.run_until_parked();
}

fn is_open(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> bool {
    view.read_with(cx, |this, _| this.compose_open())
}

/// Two panes side by side; the left one has the focus.
fn split(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    // Room for both, drawn apart.
    cx.simulate_resize(size(px(1800.), px(1000.)));
    show(view, cx, |surface| {
        let half = |x, pane: &PaneSurfacePane| {
            let rect = SurfaceRect {
                x,
                width: 40,
                ..pane.rect
            };
            PaneSurfacePane {
                pane_id: format!("w1:p{}", 1 + x / 40),
                rect,
                inner_rect: rect,
                focused: x == 0,
                ..pane.clone()
            }
        };
        surface.panes = vec![half(0, &surface.panes[0]), half(40, &surface.panes[0])];
    });
}

/// Compose writes to the pane that has the focus, so its draft gets the quote
/// also when the text is in the pane beside it, and none of its own pane.
#[gpui::test]
fn issue_1110_text_of_the_pane_beside_goes_to_the_pane_typed_in(cx: &mut TestAppContext) {
    let left = format!("{:40}right a", "left a");
    let below = format!("{:40}right b", "left b");
    let (view, cx, wire) = showing(cx, "quote-split", &[(5, &left), (6, &below)]);
    split(&view, cx);
    // By the view's own geometry: a split draws its panes apart.
    let at = |cx: &mut VisualTestContext, cell| {
        view.read_with(cx, |this, _| {
            let surface = this.terminal.live.surface.as_ref()?;
            this.terminal.geometry.cell_bounds(surface, cell)
        })
        .unwrap_or_else(|| panic!("{cell:?} is not drawn"))
        .center()
    };
    let (from, to) = (at(cx, (40, 5)), at(cx, (46, 6)));
    cx.simulate_mouse_move(from, None, Modifiers::none());
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(to, Some(MouseButton::Left), Modifiers::none());
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    ready(&view, cx);
    tap(cx, "edit-bar-quote");
    assert_draft(&view, cx, "> right a\n> right b\n\n");
    let target = view.read_with(cx, |this, cx| {
        let field = this.compose_field()?;
        Some(field.read(cx).composer().key().target.clone())
    });
    assert_eq!(target.as_deref(), Some("pane:w1:p1"));
    assert_eq!(received(&view, cx, &wire), []);
}

/// Another pane came in front after the selection, and the bar is still drawn:
/// the text is of the old one, so neither draft gets it.
#[gpui::test]
fn issue_1110_no_quote_goes_to_a_pane_that_came_in_front(cx: &mut TestAppContext) {
    for polled in [false, true] {
        let (view, cx, _wire) = showing(cx, "quote-other", &[(5, "done")]);
        drag(&view, cx, (0, 5), (3, 5));
        assert!(offered(&view, cx));
        let at = cx
            .debug_bounds("edit-bar-quote")
            .unwrap_or_else(|| panic!("no Quote"))
            .center();
        touch(cx, 7, TouchPhase::Started, at);
        view.update(cx, |this, _| {
            let snapshot = this.terminal.live.snapshot.as_ref();
            let mut snapshot = (**snapshot.unwrap_or_else(|| panic!("snapshot"))).clone();
            snapshot.focused_pane_id = Some("w1:p9".into());
            let snapshot = std::sync::Arc::new(snapshot);
            if polled {
                this.terminal.live.snapshot = Some(snapshot.clone());
            }
            match this.terminal.link.inbox.lock() {
                Ok(mut live) => live.snapshot = Some(snapshot),
                Err(_) => panic!("inbox"),
            }
        });
        touch(cx, 7, TouchPhase::Ended, at);
        cx.run_until_parked();
        assert!(!is_open(&view, cx), "polled {polled}");
        assert!(view.read_with(cx, |this, _| this.shell.compose.desk.drafts().is_empty()));
    }
}

/// The selected rows changed under the finger: nothing is quoted that the
/// person did not see selected.
#[gpui::test]
fn issue_1110_output_over_the_selection_under_the_finger_quotes_nothing(cx: &mut TestAppContext) {
    for (row, opens) in [(5, false), (9, true)] {
        let (view, cx, _wire) = showing(cx, "quote-output", &[(5, "done")]);
        drag(&view, cx, (0, 5), (3, 5));
        cx.executor().advance_clock(Duration::from_millis(400));
        cx.run_until_parked();
        let at = cx
            .debug_bounds("edit-bar-quote")
            .unwrap_or_else(|| panic!("no Quote"))
            .center();
        touch(cx, 7, TouchPhase::Started, at);
        show(&view, cx, |surface| {
            let start = row * usize::from(surface.frame.width);
            surface.frame.cells[start].symbol = "X".into();
        });
        touch(cx, 7, TouchPhase::Ended, at);
        cx.run_until_parked();
        assert_eq!(is_open(&view, cx), opens, "output in row {row}");
        if opens {
            assert_draft(&view, cx, "> done\n\n");
        }
    }
}

/// The second tap of a double tap lands beside the sheet that the first one
/// opened, or on a button of it. Later taps there work.
#[gpui::test]
fn issue_1110_a_double_tap_on_quote_leaves_the_sheet_open_with_one_quote(cx: &mut TestAppContext) {
    for button in [None, Some("compose-send")] {
        let (view, cx, wire) = showing(cx, "quote-double", &[(5, "done")]);
        drag(&view, cx, (0, 5), (3, 5));
        cx.executor().advance_clock(Duration::from_millis(400));
        cx.run_until_parked();
        let at = |cx: &mut VisualTestContext, name| {
            cx.debug_bounds(name)
                .unwrap_or_else(|| panic!("{name} is not drawn"))
                .center()
        };
        let quote = at(cx, "edit-bar-quote");
        let press = |cx: &mut VisualTestContext, id, at| {
            touch(cx, id, TouchPhase::Started, at);
            touch(cx, id, TouchPhase::Ended, at);
            cx.executor().advance_clock(Duration::from_millis(100));
            cx.run_until_parked();
        };
        press(cx, 7, quote);
        let second = button.map_or(quote, |name| at(cx, name));
        press(cx, 8, second);
        assert!(is_open(&view, cx), "{button:?}: the second tap");
        assert_draft(&view, cx, "> done\n\n");
        assert_eq!(received(&view, cx, &wire), []);
        cx.executor().advance_clock(Duration::from_millis(400));
        cx.run_until_parked();
        press(cx, 9, second);
        assert!(!is_open(&view, cx), "{button:?}: a tap of its own");
    }
}

/// The menu has the row while the bar shows its button, and for the highlight
/// that a sheet leaves, which has no bar.
#[gpui::test]
fn issue_1110_the_menu_quotes_with_the_bar_and_without_it(cx: &mut TestAppContext) {
    let (view, cx, wire) = showing(cx, "quote-menu", &[(5, "done")]);
    let menu = |cx: &mut VisualTestContext| {
        view.update(cx, |this, cx| {
            this.shell.frame.overflow_open = true;
            cx.notify();
        });
        cx.run_until_parked();
    };
    drag(&view, cx, (0, 5), (3, 5));
    menu(cx);
    assert!(cx.debug_bounds("edit-bar-quote").is_some());
    let bounds = |cx: &mut VisualTestContext, name| {
        cx.debug_bounds(name)
            .unwrap_or_else(|| panic!("{name} is not drawn"))
    };
    // It comes and goes, so it stands after the rows that stay.
    let last = bounds(cx, "shell-overflow-item-Swipe for arrow keys");
    let quote = bounds(cx, "shell-overflow-item-Quote");
    assert_eq!(quote.top(), last.bottom(), "the first row after them");
    tap(cx, "shell-overflow-item-Quote");
    assert_draft(&view, cx, "> done\n\n");
    assert!(!view.read_with(cx, |this, _| this.shell.frame.overflow_open));
    leave(&view, cx, None);
    assert!(range(&view, cx).is_some(), "the highlight");
    menu(cx);
    assert!(cx.debug_bounds("edit-bar-quote").is_none());
    tap(cx, "shell-overflow-item-Quote");
    assert_draft(&view, cx, "> done\n\n> done\n\n");
    assert_eq!(received(&view, cx, &wire), []);
    assert_eq!(clipboard(cx).as_deref(), Some("old"));
}

/// Where the caret was when the sheet closed does not matter: a quote never
/// lands inside a line or replaces a selected part of the draft.
#[gpui::test]
fn issue_691_a_caret_or_selection_left_in_the_draft_keeps_its_text(cx: &mut TestAppContext) {
    let (view, cx, _wire) = showing(cx, "quote-caret", &[(5, "done")]);
    for range in [2..2, 1..5] {
        open(&view, cx);
        leave(&view, cx, Some(Msg::Discard));
        open(&view, cx);
        let field = view
            .read_with(cx, |this, _| this.compose_field())
            .unwrap_or_else(|| panic!("closed"));
        cx.update(|window, cx| {
            field.update(cx, |field, cx| {
                field.update(Msg::Paste("one line".into()), window, cx);
            });
        });
        leave(
            &view,
            cx,
            Some(Msg::Select {
                range,
                reversed: true,
            }),
        );
        drag(&view, cx, (0, 5), (3, 5));
        tap(cx, "edit-bar-quote");
        assert_draft(&view, cx, "one line\n\n> done\n\n");
        leave(&view, cx, None);
    }
}

#[gpui::test]
fn issue_1110_a_draft_keeps_its_photo_beside_the_quote(cx: &mut TestAppContext) {
    let (view, cx, _wire) = showing(cx, "quote-photo", &[(5, "done")]);
    open(&view, cx);
    let mut png = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(10, 10)
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap_or_else(|error| panic!("{error}"));
    let copied = Payload::Image(png.into_inner());
    crate::handoff_clipboard::INJECTED.with(|slot| *slot.borrow_mut() = Some(Ok(copied)));
    tap(cx, "compose-paste");
    leave(&view, cx, None);
    drag(&view, cx, (0, 5), (3, 5));
    tap(cx, "edit-bar-quote");
    assert_draft(&view, cx, "> done\n\n");
    let photos = view.read_with(cx, |this, cx| {
        this.compose_field()
            .map(|field| field.read(cx).composer().view().photos.len())
    });
    assert_eq!(photos, Some(1));
}

/// Ten bytes are the quote, the empty line before it and the one after it.
#[gpui::test]
fn issue_1110_a_quote_that_just_fits_goes_in(cx: &mut TestAppContext) {
    let (view, cx, _wire) = showing(cx, "quote-fits", &[(5, "done")]);
    for (room, fits) in [(10, true), (9, false)] {
        open(&view, cx);
        leave(&view, cx, Some(Msg::Discard));
        open(&view, cx);
        let full = "line\n".repeat(MAX_TEXT_BYTES / 5 - 4);
        let full = format!("{full}{}", "x".repeat(MAX_TEXT_BYTES - full.len() - room));
        leave(&view, cx, Some(Msg::Paste(full.clone())));
        drag(&view, cx, (0, 5), (3, 5));
        tap(cx, "edit-bar-quote");
        let want = if fits {
            format!("{full}\n\n> done\n\n")
        } else {
            full
        };
        assert!(draft(&view, cx).0 == want, "room for {room} bytes");
        assert_eq!(cx.debug_bounds("compose-notice").is_none(), fits);
        leave(&view, cx, None);
    }
}

#[gpui::test]
fn issue_1110_select_all_quotes_what_the_pane_shows(cx: &mut TestAppContext) {
    let (view, cx, _wire) = showing(cx, "quote-all", &[(2, "first"), (5, "last")]);
    view.update(cx, |this, cx| this.select_shown(cx));
    cx.run_until_parked();
    tap(cx, "edit-bar-quote");
    assert_draft(&view, cx, "> first\n>\n>\n> last\n\n");
}

#[gpui::test]
fn issue_1110_find_takes_the_offer_away(cx: &mut TestAppContext) {
    let (view, cx, _wire) = showing(cx, "quote-find", &[(5, "done")]);
    view.update(cx, |this, _| {
        let find = "pane.copy_search";
        this.terminal.live.methods.push(find.into());
        match this.terminal.link.inbox.lock() {
            Ok(mut live) => live.methods.push(find.into()),
            Err(_) => panic!("inbox"),
        }
    });
    drag(&view, cx, (0, 5), (3, 5));
    assert!(offered(&view, cx));
    cx.update(|window, cx| view.update(cx, |this, cx| this.open_find(window, cx)));
    assert!(view.read_with(cx, |this, _| this.find.is_some()), "Find");
    assert!(!offered(&view, cx));
    cx.update(|window, cx| view.update(cx, |this, cx| this.quote_selection(window, cx)));
    assert!(!is_open(&view, cx));
}

/// More text than a selection can hold: the reason, and no sheet.
#[gpui::test]
fn issue_1110_a_selection_that_is_too_long_says_so(cx: &mut TestAppContext) {
    let (view, cx, _wire) = showing(cx, "quote-huge", &[(5, "done")]);
    show(&view, cx, |surface| {
        let start = 5 * usize::from(surface.frame.width);
        for cell in &mut surface.frame.cells[start..start + 3] {
            cell.symbol = format!("a{}", "\u{301}".repeat(400_000));
        }
    });
    drag(&view, cx, (0, 5), (3, 5));
    tap(cx, "edit-bar-quote");
    assert!(!is_open(&view, cx));
    view.read_with(cx, |this, _| {
        assert_eq!(
            this.terminal.live.status,
            "The selection is too long to quote"
        );
    });
}

/// Every width a window can give the bar, with the design's text and the
/// largest: Quote and Paste image never push Cancel out of the bar.
#[gpui::test]
fn issue_1110_cancel_is_in_view_at_every_width_and_text_size(cx: &mut TestAppContext) {
    let (view, cx, _wire) = showing(cx, "quote-widths", &[(5, "done")]);
    let mut wrong = Vec::new();
    for points in [None, Some(18.)] {
        let mut quoted = false;
        for width in (340..1200).step_by(10) {
            cx.simulate_resize(size(px(width as f32), px(1000.)));
            cx.run_until_parked();
            view.update(cx, |this, cx| {
                this.look.interface_text = points
                    .and_then(InterfaceText::from_points)
                    .unwrap_or_default();
                cx.notify();
            });
            ready(&view, cx);
            view.update(cx, |this, cx| this.select_shown(cx));
            cx.run_until_parked();
            let bar = cx.debug_bounds("edit-bar");
            let cancel = cx.debug_bounds("edit-bar-cancel");
            let quote = cx.debug_bounds("edit-bar-quote");
            let given = view.read_with(cx, |this, _| this.shell.edit_bar.available_width);
            let (Some(bar), Some(cancel)) = (bar, cancel) else {
                panic!("no bar at {width}");
            };
            let optional = quote.is_some() || cx.debug_bounds("edit-bar-paste-image").is_some();
            // Without the two, a very narrow bar scrolls.
            if optional && cancel.right() > bar.right() {
                wrong.push((points, width, given, cancel.right() - bar.right()));
            }
            if quote.is_none() {
                // Quote's label, its padding and its rule did not fit.
                let room = px(given.unwrap_or_default() - 20.) - (cancel.right() - bar.left());
                assert!(
                    room < px(110.),
                    "{points:?} {width}: room for Quote, {room}"
                );
            }
            quoted |= quote.is_some();
        }
        assert!(quoted, "{points:?}: Quote is never on the bar");
    }
    assert_eq!(wrong, []);
}

/// Placed as the menu of a selection at the terminal's right edge, the bar
/// keeps its distance from that edge when its text is larger too.
#[gpui::test]
fn issue_1110_the_bar_beside_a_selection_is_placed_by_its_real_width(cx: &mut TestAppContext) {
    let (view, cx, _wire) = showing(cx, "quote-beside", &[(9, "done")]);
    view.update(cx, |this, cx| {
        this.look.interface_text = InterfaceText::from_points(18.).unwrap_or_default();
        cx.notify();
    });
    ready(&view, cx);
    drag(&view, cx, (74, 9), (79, 9));
    view.update(cx, |this, cx| {
        this.place_edit_bar_at_selection();
        cx.notify();
    });
    cx.run_until_parked();
    let bar = cx
        .debug_bounds("edit-bar")
        .unwrap_or_else(|| panic!("no bar"));
    let cell = view.read_with(cx, |this, _| {
        let surface = this.terminal.live.surface.as_ref()?;
        this.terminal.geometry.cell_bounds(surface, (79, 9))
    });
    let canvas = view.read_with(cx, |this, _| this.terminal.canvas_bounds);
    let (Some(cell), Some(canvas)) = (cell, canvas) else {
        panic!("the terminal is not drawn");
    };
    assert!(bar.bottom() <= cell.top(), "above the selection");
    let edge = canvas.right() - px(CANVAS_MARGIN);
    assert!((bar.right() - edge).abs() <= px(1.), "{bar:?}, {edge:?}");
}
