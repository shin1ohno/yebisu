//! The window-wide native Edit policy around the production search field.
//!
//! SH1-152 publishes an explicit terminal policy (Cut only with a terminal
//! selection). While the search field has the cursor that policy must be
//! absent, so the SDK's default text-input rules let the field Cut its own
//! text.
#![allow(clippy::unwrap_used)]
use super::regression_tests::{install, on, open};
use crate::{
    app::Smoke,
    edit_menu::{Availability, MenuPresenter, MenuToken},
    handoff::Selection,
};
use gpui::{AnyWindowHandle, Entity, Pixels, Point, TestAppContext, VisualTestContext};
use std::{cell::RefCell, rc::Rc, sync::Arc};

type Published = Rc<RefCell<Vec<Option<Availability>>>>;
struct Recorder(Published);
impl MenuPresenter for Recorder {
    fn publish(&mut self, _: AnyWindowHandle, availability: Option<Availability>) {
        self.0.borrow_mut().push(availability);
    }
    fn present(&mut self, _: AnyWindowHandle, _: Point<Pixels>) -> Option<MenuToken> {
        None
    }
    fn dismiss(&mut self, _: AnyWindowHandle, _: MenuToken) {}
    fn revoked(&self, _: AnyWindowHandle, _: MenuToken) -> Option<String> {
        None
    }
}

/// Publishes through the same call render uses and returns what the presenter
/// (the SDK boundary on iOS) received.
fn publish(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    log: &Published,
) -> Option<Availability> {
    log.borrow_mut().clear();
    cx.update(|window, cx| view.update(cx, |this, _| this.publish_native_edits(window)));
    let published = log.borrow().clone();
    assert_eq!(published.len(), 1, "exactly one publication per call");
    published[0]
}

fn select_first_word(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    view.update(cx, |this, _| {
        this.sync_handoff();
        let frame = this.terminal.live.surface.as_ref().unwrap().frame.clone();
        this.handoff.selection = Some(Selection {
            frame: Arc::new(frame),
            anchor: (0, 0),
            end: (4, 0),
            dragging: false,
        });
    });
}

fn assert_terminal_cut(policy: Option<Availability>, phase: &str) {
    let policy = policy.unwrap_or_else(|| panic!("{phase}: terminal policy missing"));
    assert!(
        policy.copy && policy.cut,
        "{phase}: Cut follows terminal selection"
    );
    assert!(!policy.select_all, "{phase}: no terminal Select All");
}

#[gpui::test]
fn the_search_field_withdraws_the_terminal_edit_policy_while_it_has_the_cursor(
    cx: &mut TestAppContext,
) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let log = Published::default();
    let (client, _receipts) = crate::find::peer::connect_quiet(false).unwrap();
    view.update(cx, |this, _| {
        this.edit_menu.presenter = Box::new(Recorder(log.clone()));
    });
    install(&view, cx, "p13-peer", client);
    cx.update(|window, _| window.activate_window());

    // Search closed: SH1-152's explicit terminal policy is unchanged.
    select_first_word(&view, cx);
    assert_terminal_cut(publish(&view, cx, &log), "before search");

    // Search open: no window-wide policy (SDK defaults), also after a press
    // on the terminal, which leaves the cursor in the field.
    open(&view, cx);
    assert!(
        publish(&view, cx, &log).is_none(),
        "the field keeps a terminal policy"
    );
    let grid = view.read_with(cx, |this, _| this.terminal.geometry.grid);
    cx.simulate_click(grid.center(), gpui::Modifiers::none());
    on(&view, cx, |this, _, _| {
        assert!(this.field_has_cursor(crate::input_port::world::field::FIND));
        assert!(this.native_edit_availability().is_none());
    });

    // Search closed again: the terminal policy returns with Cut-on-selection.
    on(&view, cx, |this, window, cx| {
        this.close_find(window, cx);
        assert!(this.find.is_none() && this.terminal_has_keys());
    });
    select_first_word(&view, cx);
    assert_terminal_cut(publish(&view, cx, &log), "after search");
}
