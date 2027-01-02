//! A right click on a pane whose Herdr setting ("Send right-clicks to pane")
//! gives it to the pane.
use crate::{
    app::Smoke,
    edit_menu::{Availability, MenuPresenter, MenuToken},
    handoff_view::touch_selection_fixture::{
        PANE, Wire, cell, clipboard, connected, range, ready, received,
    },
};
use gpui::{
    AnyWindowHandle, ClipboardItem, Entity, Modifiers, MouseButton, Pixels, Point, TestAppContext,
    VisualTestContext,
};
use sheprd_client::protocol::{
    ClientMouseButton, ClientMouseKind, ClientMousePosition, ClientPaneInputEvent,
};
use std::{cell::Cell, rc::Rc, sync::Arc};

struct Count(Rc<Cell<usize>>);
impl MenuPresenter for Count {
    fn publish(&mut self, _: AnyWindowHandle, _: Option<Availability>) {}
    fn present(&mut self, _: AnyWindowHandle, _: Point<Pixels>) -> Option<MenuToken> {
        self.0.set(self.0.get() + 1);
        Some(MenuToken::Recorded(self.0.get() as u64))
    }
    fn dismiss(&mut self, _: AnyWindowHandle, _: MenuToken) {}
    fn revoked(&self, _: AnyWindowHandle, _: MenuToken) -> Option<String> {
        None
    }
}

/// A terminal whose one pane has the setting `routed` and a program that
/// reads the mouse or not, and the number of menus shown.
fn pane(
    cx: &mut TestAppContext,
    routed: bool,
    mouse: bool,
) -> (Entity<Smoke>, &mut VisualTestContext, Wire, Rc<Cell<usize>>) {
    let (view, cx, wire) = connected(cx, "right-click");
    let menus = Rc::new(Cell::new(0));
    view.update(cx, |this, cx| {
        this.edit_menu.presenter = Box::new(Count(menus.clone()));
        let live = &mut this.terminal.live;
        let (Some(snapshot), Some(surface)) = (&live.snapshot, &live.surface) else {
            panic!("no frame");
        };
        let (mut snapshot, mut surface) = ((**snapshot).clone(), (**surface).clone());
        for pane in &mut snapshot.panes {
            pane.right_click_passthrough = routed && pane.pane_id == PANE;
        }
        surface.panes[0].mouse_reporting = mouse;
        let (snapshot, surface) = (Some(Arc::new(snapshot)), Some(Arc::new(surface)));
        (live.snapshot, live.surface) = (snapshot.clone(), surface.clone());
        match this.terminal.link.inbox.lock() {
            Ok(mut live) => (live.snapshot, live.surface) = (snapshot, surface),
            Err(_) => panic!("inbox"),
        }
        cx.notify();
    });
    ready(&view, cx);
    (view, cx, wire, menus)
}

fn right_click(cx: &mut VisualTestContext, at: Point<Pixels>, modifiers: Modifiers) {
    cx.simulate_mouse_down(at, MouseButton::Right, modifiers);
    cx.simulate_mouse_up(at, MouseButton::Right, modifiers);
    cx.run_until_parked();
}

fn drag(cx: &mut VisualTestContext, from: Point<Pixels>, to: Point<Pixels>) {
    cx.simulate_mouse_move(from, None, Modifiers::none());
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(to, Some(MouseButton::Left), Modifiers::none());
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
}

#[gpui::test]
fn issue_2064_a_right_click_copies_the_selection_and_ends_it(cx: &mut TestAppContext) {
    for mouse in [false, true] {
        let (view, cx, wire, menus) = pane(cx, true, mouse);
        cx.write_to_clipboard(ClipboardItem::new_string("before".into()));
        let (from, to) = (cell(&view, cx, 1, 7), cell(&view, cx, 4, 7));
        drag(cx, from, to);
        let inside = cell(&view, cx, 2, 7);
        right_click(cx, inside, Modifiers::none());
        assert_eq!(clipboard(cx).as_deref(), Some("ANSI"));
        assert_eq!(range(&view, cx), None);
        assert!(cx.debug_bounds("edit-bar").is_none(), "the edit bar stayed");
        assert_eq!(menus.get(), 0);
        ready(&view, cx);
        assert_eq!(received(&view, cx, &wire), []);
    }
}

#[gpui::test]
fn issue_2064_a_right_click_reaches_a_program_that_reads_the_mouse(cx: &mut TestAppContext) {
    let (view, cx, wire, menus) = pane(cx, true, true);
    let at = cell(&view, cx, 5, 9);
    right_click(cx, at, Modifiers::none());
    assert_eq!(menus.get(), 0);
    let sent: Vec<_> = received(&view, cx, &wire)
        .into_iter()
        .map(|event| match event {
            ClientPaneInputEvent::Mouse {
                kind,
                position: ClientMousePosition::Cell { column, row },
                modifiers: 0,
                ..
            } => (kind, column, row),
            other => panic!("{other:?}"),
        })
        .collect();
    let button = ClientMouseButton::Right;
    assert_eq!(
        sent,
        [
            (ClientMouseKind::Down(button), 5, 9),
            (ClientMouseKind::Up(button), 5, 9)
        ]
    );
    // Shift keeps yebisu's menu within reach.
    ready(&view, cx);
    right_click(cx, at, Modifiers::shift());
    assert_eq!(menus.get(), 1);
    ready(&view, cx);
    assert_eq!(received(&view, cx, &wire), []);
}

#[gpui::test]
fn issue_2064_every_other_right_click_opens_the_menu(cx: &mut TestAppContext) {
    // The setting off, or a program that does not read the mouse.
    for (routed, mouse) in [(false, true), (true, false)] {
        let (view, cx, wire, menus) = pane(cx, routed, mouse);
        let at = cell(&view, cx, 5, 9);
        right_click(cx, at, Modifiers::none());
        assert_eq!(menus.get(), 1, "routed {routed}, mouse {mouse}");
        ready(&view, cx);
        assert_eq!(received(&view, cx, &wire), []);
    }
}

/// A pane's setting is about that pane: a selection in another one stays,
/// and its menu, the edit bar, moves to it as without the setting.
#[gpui::test]
fn issue_2064_a_right_click_leaves_another_panes_selection(cx: &mut TestAppContext) {
    let (view, cx, wire, menus) = pane(cx, false, true);
    view.update(cx, |this, cx| {
        let live = &mut this.terminal.live;
        let (Some(snapshot), Some(surface)) = (&live.snapshot, &live.surface) else {
            panic!("no frame");
        };
        let (mut snapshot, mut surface) = ((**snapshot).clone(), (**surface).clone());
        let Some(mut other) = snapshot.panes.iter().find(|p| p.pane_id == PANE).cloned() else {
            panic!("no pane");
        };
        (other.pane_id, other.right_click_passthrough) = ("w1:p2".into(), true);
        other.focused = false;
        snapshot.panes.push(other);
        let mut right = surface.panes[0].clone();
        surface.panes[0].rect.width = 30;
        surface.panes[0].inner_rect.width = 30;
        (right.rect.x, right.rect.width) = (30, right.rect.width - 30);
        right.inner_rect = right.rect;
        (right.pane_id, right.focused) = ("w1:p2".into(), false);
        right.mouse_reporting = true;
        surface.panes.push(right);
        let (snapshot, surface) = (Some(Arc::new(snapshot)), Some(Arc::new(surface)));
        (live.snapshot, live.surface) = (snapshot.clone(), surface.clone());
        match this.terminal.link.inbox.lock() {
            Ok(mut live) => (live.snapshot, live.surface) = (snapshot, surface),
            Err(_) => panic!("inbox"),
        }
        cx.notify();
    });
    ready(&view, cx);
    let at = |cx: &mut VisualTestContext, cell| {
        view.read_with(cx, |this, _| {
            let surface = this.terminal.live.surface.as_ref()?;
            this.terminal.geometry.cell_bounds(surface, cell)
        })
        .unwrap_or_else(|| panic!("{cell:?} is not drawn"))
        .center()
    };
    cx.write_to_clipboard(ClipboardItem::new_string("before".into()));
    let (from, to, other) = (at(cx, (1, 7)), at(cx, (4, 7)), at(cx, (40, 7)));
    drag(cx, from, to);
    right_click(cx, other, Modifiers::none());
    assert_eq!(clipboard(cx).as_deref(), Some("before"));
    assert_eq!(range(&view, cx), Some(((1, 7), (4, 7), false)));
    assert!(cx.debug_bounds("edit-bar").is_some(), "no menu for it");
    assert_eq!(menus.get(), 0);
    // Without a selection the click is that pane's program's.
    view.update(cx, |this, _| this.handoff.selection = None);
    ready(&view, cx);
    assert_eq!(received(&view, cx, &wire), []);
    right_click(cx, other, Modifiers::none());
    assert_eq!(menus.get(), 0);
    ready(&view, cx);
    assert_eq!(received(&view, cx, &wire).len(), 2, "down and up");
    // And the pane without the setting keeps its menu.
    right_click(cx, from, Modifiers::none());
    assert_eq!(menus.get(), 1);
    ready(&view, cx);
    assert_eq!(received(&view, cx, &wire), []);
}

/// A Control-click asks for the menu, whatever the pane does with a right
/// click.
#[gpui::test]
fn issue_2064_a_control_click_opens_the_menu(cx: &mut TestAppContext) {
    let (view, cx, wire, menus) = pane(cx, true, true);
    let at = cell(&view, cx, 5, 9);
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::control());
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::control());
    assert_eq!(menus.get(), 1);
    ready(&view, cx);
    assert_eq!(received(&view, cx, &wire), []);
}

/// A click the pane takes closes the menu an earlier one opened.
#[gpui::test]
fn issue_2064_a_right_click_for_the_pane_closes_an_open_menu(cx: &mut TestAppContext) {
    let (view, cx, _wire, menus) = pane(cx, true, true);
    let at = cell(&view, cx, 5, 9);
    right_click(cx, at, Modifiers::shift());
    assert_eq!(menus.get(), 1);
    ready(&view, cx);
    view.read_with(cx, |this, _| assert!(this.edit_menu.ticket.is_some()));
    right_click(cx, at, Modifiers::none());
    view.read_with(cx, |this, _| {
        assert!(this.edit_menu.ticket.is_none());
        assert!(!this.edit_menu.offers_all, "Command-A is the program's");
    });
}

/// A link's card stands in for the menu, not for the pane: with the setting
/// the program or the selection has the click, and Shift brings the card.
#[gpui::test]
fn a_right_click_on_a_link_is_the_panes_when_its_setting_says_so(cx: &mut TestAppContext) {
    for (routed, modifiers, card) in [
        (true, Modifiers::none(), false),
        (true, Modifiers::shift(), true),
        (false, Modifiers::none(), true),
    ] {
        let (view, cx, wire, menus) = pane(cx, routed, true);
        view.update(cx, |this, cx| {
            let Some(shown) = this.terminal.live.surface.as_ref() else {
                panic!("no frame");
            };
            let mut surface = (**shown).clone();
            let start = usize::from(surface.frame.width) * 9 + 4;
            for (at, letter) in "https://example.com/a".chars().enumerate() {
                surface.frame.cells[start + at].symbol = letter.to_string();
            }
            let surface = Some(Arc::new(surface));
            this.terminal.live.surface = surface.clone();
            match this.terminal.link.inbox.lock() {
                Ok(mut live) => live.surface = surface,
                Err(_) => panic!("inbox"),
            }
            cx.notify();
        });
        ready(&view, cx);
        let at = cell(&view, cx, 9, 9);
        right_click(cx, at, modifiers);
        let case = format!("setting {routed}, {modifiers:?}");
        let shown = view.read_with(cx, |this, _| this.terminal.url_actions.card.is_some());
        assert_eq!(shown, card, "{case}");
        assert_eq!(menus.get(), 0, "{case}");
        let sent = received(&view, cx, &wire).len();
        assert_eq!(sent, if card { 0 } else { 2 }, "{case}");
    }
}
