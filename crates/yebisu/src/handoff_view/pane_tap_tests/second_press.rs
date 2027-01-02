//! A double or triple press in a pane without the focus: the first press asks
//! the host for the focus, and its answer comes after the second (#1732).
use super::*;
use crate::handoff::Selection;

/// The cell and the middle of a character with others beside it in drawn
/// pane `index`, and the word it is in.
fn word(view: &Entity<Smoke>, cx: &mut VisualTestContext, index: usize) -> (Point<Pixels>, String) {
    view.read_with(cx, |this, _| {
        let (_, surface) = this
            .terminal
            .coherent_frame()
            .unwrap_or_else(|| panic!("frame"));
        let rect = surface.panes[index].inner_rect;
        for row in rect.y..rect.y + rect.height {
            let start = usize::from(row) * usize::from(surface.frame.width);
            let cells = &surface.frame.cells[start + usize::from(rect.x)..][..rect.width.into()];
            let line: String = cells
                .iter()
                .map(|cell| cell.symbol.chars().next().unwrap_or(' '))
                .collect();
            let Some(found) = line
                .split(|c: char| !c.is_ascii_alphanumeric())
                .find(|word| word.len() > 2)
            else {
                continue;
            };
            let at = line.find(found).unwrap_or_default();
            let column = rect.x + line[..at].chars().count() as u16 + 1;
            let bounds = this
                .terminal
                .geometry
                .cell_bounds(&surface, (column, row))
                .unwrap_or_else(|| panic!("cell"));
            return (bounds.center(), found.to_owned());
        }
        panic!("no word in pane {index}")
    })
}

/// A click whose answer nothing waits for.
fn quick(cx: &mut VisualTestContext, at: Point<Pixels>, count: usize) {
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
}

fn selected(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Option<String> {
    view.read_with(cx, |this, _| {
        let selection: &Selection = this.copyable_selection()?;
        this.selection_text(selection, false)
    })
}

/// The answer arrives after the second press, and after it was let go.
#[gpui::test]
fn issue_1732_a_double_click_in_another_pane_keeps_its_word(cx: &mut TestAppContext) {
    let (view, cx, wire) = three_panes(cx, "second-press");
    arrives(&view, cx, 2, "the new pane has the focus");
    let (at, text) = word(&view, cx, 0);
    for finger in [false, true, false, true, false, false] {
        // A finger's tap could count as the second one there.
        let last = places(&view, cx, 2).0;
        click(cx, last, 1);
        arrives(&view, cx, 2, "back");
        if finger {
            tap(cx, at);
            tap(cx, at);
        } else {
            quick(cx, at, 1);
            quick(cx, at, 2);
        }
        arrives(&view, cx, 0, "the first press");
        let shown = selected(&view, cx).unwrap_or_else(|| panic!("lost, finger {finger}"));
        assert!(shown.contains(&text), "{shown:?} is not {text:?}");
        assert!(shown.trim() == shown && !shown.contains(' '), "{shown:?}");
        // It lasts, and the next key ends it as any selection.
        stays(&view, cx, 0, "the focus");
        assert!(selected(&view, cx).is_some());
    }
    view.update(cx, |this, _| this.handoff.resume_typing());
    typed(&view, cx, &wire, "after");
    stays(&view, cx, 0, "the focus");
    assert_eq!(selected(&view, cx), None, "it came back after a key");
}

/// A second press held and dragged while the answer arrives grows by words.
#[gpui::test]
fn issue_1732_a_drag_from_a_double_press_goes_on_after_the_focus_moved(cx: &mut TestAppContext) {
    let (view, cx, _wire) = three_panes(cx, "second-press-drag");
    arrives(&view, cx, 2, "the new pane has the focus");
    let (at, _) = word(&view, cx, 0);
    click(cx, at, 1);
    cx.simulate_event(MouseDownEvent {
        button: MouseButton::Left,
        position: at,
        modifiers: Modifiers::none(),
        click_count: 2,
        first_mouse: false,
    });
    arrives(&view, cx, 0, "the first press");
    let word = selected(&view, cx).unwrap_or_else(|| panic!("lost"));
    let below = at + point(px(0.), px(60.));
    cx.simulate_event(MouseMoveEvent {
        position: below,
        pressed_button: Some(MouseButton::Left),
        modifiers: Modifiers::none(),
    });
    cx.simulate_event(MouseUpEvent {
        button: MouseButton::Left,
        position: below,
        modifiers: Modifiers::none(),
        click_count: 2,
    });
    let grown = selected(&view, cx).unwrap_or_else(|| panic!("lost in the drag"));
    assert!(grown.len() > word.len(), "{grown:?}");
    assert!(grown.starts_with(&word), "{grown:?} lost {word:?}");
}

/// Herdr 1 has no destination at all until its answer.
#[gpui::test]
fn issue_1732_a_double_click_on_herdr1_waits_for_the_focus(cx: &mut TestAppContext) {
    let (view, cx, _receipts, other) = herdr1(cx);
    let publish = |view: &Entity<Smoke>, cx: &mut VisualTestContext, focused: &str| {
        view.update(cx, |this, cx| {
            let live = &mut this.terminal.live;
            let mut surface = live
                .surface
                .as_deref()
                .cloned()
                .unwrap_or_else(|| panic!("s"));
            let start = 5 * usize::from(surface.frame.width) + 41;
            for (cell, c) in surface.frame.cells[start..]
                .iter_mut()
                .zip(" needle ".chars())
            {
                (cell.symbol, cell.skip, cell.hyperlink) = (c.to_string(), false, None);
            }
            for pane in &mut surface.panes {
                pane.focused = pane.pane_id == focused;
            }
            let mut snapshot = live
                .snapshot
                .as_deref()
                .cloned()
                .unwrap_or_else(|| panic!("s"));
            snapshot.focused_pane_id = Some(focused.into());
            live.surface = Some(Arc::new(surface));
            live.snapshot = Some(Arc::new(snapshot));
            match this.terminal.link.inbox.lock() {
                Ok(mut inbox) => {
                    inbox.surface = live.surface.clone();
                    inbox.snapshot = live.snapshot.clone();
                }
                Err(_) => panic!("inbox"),
            }
            cx.notify();
        });
        cx.run_until_parked();
    };
    publish(&view, cx, FOCUSED);
    let at = view.read_with(cx, |this, _| {
        let surface = this.terminal.live.surface.as_ref();
        let surface = surface.unwrap_or_else(|| panic!("surface"));
        let cell = this.terminal.geometry.cell_bounds(surface, (44, 5));
        cell.unwrap_or_else(|| panic!("cell")).center()
    });
    view.update(cx, |this, _| this.handoff.copy_on_select = true);
    click(cx, at, 1);
    assert!(view.read_with(cx, |this, _| this.terminal.navigating.is_some()));
    click(cx, at, 2);
    assert_eq!(selected(&view, cx), None, "no answer yet");
    view.update(cx, |this, _| this.terminal.navigating = None);
    publish(&view, cx, &other);
    view.update(cx, |this, cx| this.poll_terminal(cx));
    assert_eq!(selected(&view, cx).as_deref(), Some("needle"));
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied.as_deref(), Some("needle"), "Copy on selection");
    // With After copying: Clear it goes too, and the next key types.
    cx.write_to_clipboard(gpui::ClipboardItem::new_string("old".into()));
    view.update(cx, |this, _| {
        this.end_selection();
        this.handoff.clear_after_copy = true;
    });
    publish(&view, cx, FOCUSED);
    click(cx, at, 1);
    click(cx, at, 2);
    view.update(cx, |this, _| this.terminal.navigating = None);
    publish(&view, cx, &other);
    view.update(cx, |this, cx| this.poll_terminal(cx));
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied.as_deref(), Some("needle"), "Clear, copied");
    view.read_with(cx, |this, _| {
        assert!(this.handoff.selection.is_none(), "Clear: it stayed");
        assert!(!this.handoff.blocks_input(), "Clear: typing is blocked");
    });
}
