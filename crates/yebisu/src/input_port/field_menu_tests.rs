//! The edit menu over a text field, up to UIKit's side of it.
use super::*;
use crate::{
    edit_menu::{MenuPresenter, MenuToken},
    input_port::{
        tests::support::{insert, tap},
        world::field::HOST,
    },
    shell::add_host::SheetMode,
};
use gpui::{
    AnyWindowHandle, ClipboardItem, Entity, Modifiers, MouseButton, MouseDownEvent, TestAppContext,
    VisualTestContext, px, size,
};
use std::{cell::RefCell, rc::Rc};

#[derive(Default)]
struct Calls {
    published: Option<Availability>,
    /// What each menu could do when it was asked for.
    presented: Vec<Option<Availability>>,
    dismissed: usize,
}
struct Recorder(Rc<RefCell<Calls>>);
impl MenuPresenter for Recorder {
    fn publish(&mut self, _: AnyWindowHandle, availability: Option<Availability>) {
        self.0.borrow_mut().published = availability;
    }
    fn present(&mut self, _: AnyWindowHandle, _: Point<Pixels>) -> Option<MenuToken> {
        let mut calls = self.0.borrow_mut();
        let edits = calls.published;
        calls.presented.push(edits);
        Some(MenuToken::Recorded(calls.presented.len() as u64))
    }
    fn dismiss(&mut self, _: AnyWindowHandle, _: MenuToken) {
        self.0.borrow_mut().dismissed += 1;
    }
    fn revoked(&self, _: AnyWindowHandle, _: MenuToken) -> Option<String> {
        None
    }
}

/// Add host with `me@mini` in the Host field.
fn host_field(
    cx: &mut TestAppContext,
) -> (Entity<Smoke>, Rc<RefCell<Calls>>, &mut VisualTestContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1376.), px(1032.)));
    let calls = Rc::new(RefCell::new(Calls::default()));
    view.update(cx, |this, cx| {
        this.edit_menu.presenter = Box::new(Recorder(calls.clone()));
        this.hosts_open_add(SheetMode::Add, "", cx);
    });
    cx.run_until_parked();
    tap(cx, "target-field");
    insert(&view, cx, "me@mini");
    (view, calls, cx)
}

fn hold(cx: &mut VisualTestContext, at: Point<Pixels>) {
    cx.simulate_event(LongPressEvent {
        phase: TouchPhase::Started,
        start_position: at,
        ..LongPressEvent::default()
    });
    cx.run_until_parked();
}

#[gpui::test]
fn a_long_press_shows_what_the_field_can_do(cx: &mut TestAppContext) {
    let (view, calls, cx) = host_field(cx);
    let field = cx
        .debug_bounds("target-field")
        .unwrap_or_else(|| panic!("no Host field"));
    hold(cx, field.center());
    let edits = calls.borrow().presented.clone();
    assert_eq!(edits.len(), 1, "one menu");
    assert!(edits[0].is_some_and(|e| e.paste && e.select_all && !e.copy && !e.cut));
    // Paste comes back as the key it stands for.
    cx.write_to_clipboard(ClipboardItem::new_string(".local".into()));
    cx.simulate_keystrokes("cmd-v");
    view.read_with(cx, |this, _| {
        assert_eq!(this.field_text(HOST), Some("me@mini.local"));
    });
    // A press on the selected text keeps it, to copy it.
    cx.simulate_keystrokes("cmd-a");
    cx.simulate_event(MouseDownEvent {
        button: MouseButton::Right,
        position: field.origin + gpui::point(px(20.), px(20.)),
        modifiers: Modifiers::none(),
        click_count: 1,
        first_mouse: false,
    });
    cx.run_until_parked();
    let edits = calls.borrow().presented.clone();
    assert!(edits[1].is_some_and(|e| e.copy && e.cut), "{edits:?}");
    // While the menu shows, the policy is the field's.
    assert!(calls.borrow().published.is_some_and(|e| e.copy));
}

#[gpui::test]
fn the_menu_goes_with_its_field(cx: &mut TestAppContext) {
    let (view, calls, cx) = host_field(cx);
    let field = cx
        .debug_bounds("target-field")
        .unwrap_or_else(|| panic!("no Host field"));
    hold(cx, field.center());
    assert_eq!(calls.borrow().dismissed, 0);
    view.update(cx, |this, cx| this.hosts_close(cx));
    cx.run_until_parked();
    assert_eq!(calls.borrow().dismissed, 1);
    view.read_with(cx, |this, _| assert!(this.edit_menu.field.is_none()));
}
