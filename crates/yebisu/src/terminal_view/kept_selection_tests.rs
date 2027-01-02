//! A selection under what covers the terminal, made by a real drag and
//! covered through the app's own open and close.
use crate::{
    app::Smoke,
    handoff_view::touch_selection_fixture::{
        PANE, Wire, cell, clipboard, connected, pump, range, ready, received, selected,
    },
};
use gpui::{
    ClipboardItem, Entity, Keystroke, Modifiers, MouseButton, TestAppContext, VisualTestContext,
    Window,
};
use sheprd_client::protocol::ClientPaneInputEvent;
use std::sync::Arc;

type Range = ((u16, u16), (u16, u16), bool);
const DRAGGED: Range = ((1, 7), (9, 8), false);

fn dragged<'a>(
    cx: &'a mut TestAppContext,
    host: &str,
) -> (Entity<Smoke>, &'a mut VisualTestContext, Wire, String) {
    let (view, cx, wire) = connected(cx, host);
    let (from, to) = (cell(&view, cx, 1, 7), cell(&view, cx, 9, 8));
    let plain = Modifiers::none();
    cx.simulate_mouse_move(from, None, plain);
    cx.simulate_mouse_down(from, MouseButton::Left, plain);
    cx.simulate_mouse_move(to, Some(MouseButton::Left), plain);
    cx.simulate_mouse_up(to, MouseButton::Left, plain);
    assert_eq!(range(&view, cx), Some(DRAGGED));
    let text = selected(&view, cx).unwrap_or_else(|| panic!("no text selected"));
    (view, cx, wire, text)
}

fn act(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    act: impl FnOnce(&mut Smoke, &mut Window, &mut gpui::Context<Smoke>),
) {
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            act(this, window, cx);
            cx.notify();
        })
    });
    cx.run_until_parked();
    view.update(cx, |this, cx| this.poll_terminal(cx));
}

#[gpui::test]
fn issue_1521_a_selection_returns_when_what_covered_it_closes(cx: &mut TestAppContext) {
    let (view, cx, _wire, text) = dragged(cx, "kept-covers");
    type Step = fn(&mut Smoke, &mut Window, &mut gpui::Context<Smoke>);
    let covers: [(&str, Step, Step); 4] = [
        (
            "palette",
            |this, window, cx| {
                this.toggle_palette(window, cx)
                    .unwrap_or_else(|e| panic!("palette: {e}"));
                assert!(this.actions.palette.is_open());
            },
            |this, window, cx| {
                this.toggle_palette(window, cx)
                    .unwrap_or_else(|e| panic!("palette: {e}"));
            },
        ),
        (
            "settings",
            |this, window, cx| {
                this.begin_settings_modal(window, cx);
                assert!(this.settings_modal);
            },
            |this, window, cx| this.end_settings_modal(window, cx),
        ),
        (
            "forward sheet",
            |this, window, cx| {
                this.setup.hosts = vec!["kept-covers".into()];
                this.open_forward_sheet("kept-covers".into(), window, cx);
                assert!(this.forward_sheet_open());
            },
            |this, window, cx| this.close_forward_sheet(window, cx),
        ),
        (
            "find",
            |this, window, cx| {
                this.open_find(window, cx);
                assert!(this.find.is_some());
            },
            |this, window, cx| {
                this.close_find(window, cx);
                // UIKit's receipt, which only an iPad gives.
                this.find_handoff = Default::default();
            },
        ),
    ];
    for (name, open, close) in covers {
        view.update(cx, |this, _| {
            let find = "pane.copy_search";
            this.terminal.live.methods.push(find.into());
            if let Ok(mut live) = this.terminal.link.inbox.lock() {
                live.methods.push(find.into());
            }
        });
        ready(&view, cx);
        act(&view, cx, open);
        act(&view, cx, |this, _, _| {
            this.sync_handoff();
            assert!(this.handoff.selection.is_none(), "{name}: shown under it");
        });
        act(&view, cx, close);
        pump(&view, cx, |this| this.handoff.stamp.is_some());
        assert_eq!(range(&view, cx), Some(DRAGGED), "{name}");
        assert_eq!(selected(&view, cx).as_ref(), Some(&text), "{name}");
    }
    ready(&view, cx);
    cx.write_to_clipboard(ClipboardItem::new_string("before".into()));
    // The palette's close waits for UIKit's receipt before keys count, which
    // only an iPad gives; the menu's Copy does not.
    act(&view, cx, |this, window, cx| {
        this.terminal_focus.focus(window, cx);
        assert!(
            this.native_edit_availability(window)
                .is_some_and(|a| a.copy)
        );
        this.native_menu_action(crate::edit_menu::EditAction::Copy, None, window, cx);
    });
    assert_eq!(clipboard(cx), Some(text));
}

/// What returns must not hold typing back: text sent from the sheet that
/// covered it, or typed after it, reaches the terminal.
#[gpui::test]
fn issue_1521_a_returned_selection_does_not_pause_typing(cx: &mut TestAppContext) {
    let (view, cx, wire, _) = dragged(cx, "kept-typing");
    act(&view, cx, |this, window, cx| {
        this.begin_settings_modal(window, cx)
    });
    act(&view, cx, |this, window, cx| {
        this.end_settings_modal(window, cx)
    });
    pump(&view, cx, |this| this.handoff.selection.is_some());
    ready(&view, cx);
    act(&view, cx, |this, window, cx| {
        this.terminal_focus.focus(window, cx);
        assert!(!this.is_selecting());
        let key = Keystroke::parse("enter").unwrap_or_else(|e| panic!("key: {e}"));
        let event = gpui::KeyDownEvent {
            keystroke: key,
            is_held: false,
            prefer_character_input: false,
        };
        this.terminal.size = None;
        this.terminal_key_down(&event, window, cx);
    });
    assert!(matches!(
        received(&view, cx, &wire).as_slice(),
        [ClientPaneInputEvent::Key { .. }]
    ));
    assert_eq!(range(&view, cx), None, "typing ends the highlight");
}

#[gpui::test]
fn issue_1521_a_selection_of_another_place_or_text_does_not_return(cx: &mut TestAppContext) {
    // Its text changed under the sheet.
    let (view, cx, _wire, _) = dragged(cx, "kept-changed");
    act(&view, cx, |this, window, cx| {
        this.begin_settings_modal(window, cx)
    });
    view.update(cx, |this, _| {
        let Some(shown) = this.terminal.live.surface.as_ref() else {
            panic!("surface");
        };
        let mut surface = (**shown).clone();
        assert_eq!(surface.panes[0].pane_id, PANE);
        let width = usize::from(surface.frame.width);
        surface.frame.cells[7 * width + 3].symbol = "#".into();
        let surface = Arc::new(surface);
        this.terminal.live.surface = Some(surface.clone());
        match this.terminal.link.inbox.lock() {
            Ok(mut live) => live.surface = Some(surface),
            Err(_) => panic!("inbox"),
        }
    });
    act(&view, cx, |this, window, cx| {
        this.end_settings_modal(window, cx)
    });
    pump(&view, cx, |this| this.handoff.stamp.is_some());
    assert_eq!(range(&view, cx), None);
}

#[gpui::test]
fn issue_1521_a_selection_stays_with_its_host(cx: &mut TestAppContext) {
    let (view, cx, _wire, _) = dragged(cx, "kept-host");
    act(&view, cx, |this, window, cx| {
        this.begin_settings_modal(window, cx)
    });
    act(&view, cx, |this, window, cx| {
        this.select_host("another");
        this.end_settings_modal(window, cx);
    });
    assert_eq!(range(&view, cx), None);
    act(&view, cx, |this, _, _| {
        this.select_host("kept-host");
        this.terminal.open = true;
    });
    pump(&view, cx, |this| this.handoff.stamp.is_some());
    assert_eq!(range(&view, cx), None);
}
