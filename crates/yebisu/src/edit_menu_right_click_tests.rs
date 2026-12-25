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
