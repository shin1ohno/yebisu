//! A mod's text in the dock: what the person selects and opens there.
use super::*;
use gpui::MouseButton;

/// The `text` fixture in the dock, with the terminal holding the keys.
fn text(cx: &mut TestAppContext, copies: bool) -> (Entity<Smoke>, &mut VisualTestContext) {
    let (view, cx) = terminal(cx);
    view.update(cx, |this, _| {
        this.handoff.copy_on_select = copies;
        this.install_mod_scene(Fixture::Text.adopt());
    });
    redraw(&view, cx);
    cx.update(|window, cx| view.read(cx).terminal_focus.clone().focus(window, cx));
    cx.run_until_parked();
    (view, cx)
}

fn painted(cx: &mut VisualTestContext, name: &'static str) -> Bounds<Pixels> {
    cx.debug_bounds(name)
        .unwrap_or_else(|| panic!("{name} not painted"))
}

fn clipboard(cx: &VisualTestContext) -> Option<String> {
    cx.read_from_clipboard().and_then(|item| item.text())
}

#[gpui::test]
fn issue_1174_the_copy_setting_reaches_a_mods_text(cx: &mut TestAppContext) {
    for copies in [true, false] {
        let (view, cx) = text(cx, copies);
        let title = painted(cx, "mod-text-0-0");
        let (from, to) = (title.origin + point(px(1.), px(6.)), title.bottom_right());
        cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
        cx.run_until_parked();
        cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
        cx.run_until_parked();
        cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
        cx.run_until_parked();
        let copied = clipboard(cx).is_some_and(|text| text == "Release notes");
        assert_eq!(copied, copies);
        // The keys leave the terminal only when Command-C has to follow.
        let typing = cx.update(|window, cx| view.read(cx).terminal_focus.is_focused(window));
        assert_eq!(typing, copies);
        assert!(view.read_with(cx, |this, _| this.handoff.selection.is_none()));
        cx.simulate_keystrokes("cmd-c");
        cx.run_until_parked();
        if !copies {
            assert_eq!(clipboard(cx).as_deref(), Some("Release notes"));
        }
        cx.write_to_clipboard(gpui::ClipboardItem::new_string("old".into()));
    }
}

#[gpui::test]
fn issue_1071_a_link_in_a_mods_text_opens_in_the_browser(cx: &mut TestAppContext) {
    let (_view, cx) = text(cx, false);
    let line = painted(cx, "mod-text-0-1");
    cx.simulate_click(line.origin + point(px(4.), px(6.)), Modifiers::none());
    cx.run_until_parked();
    assert_eq!(cx.opened_url(), None);
    // Its words end the paragraph's last line.
    let mut at = point(line.left() + px(2.), line.bottom() - px(8.));
    while cx.opened_url().is_none() && at.x < line.right() {
        cx.simulate_click(at, Modifiers::none());
        cx.run_until_parked();
        at.x += px(20.);
    }
    assert_eq!(
        cx.opened_url().as_deref(),
        Some("https://example.com/notes")
    );
}

/// The last check before the browser is the one of a terminal's links.
#[gpui::test]
fn a_mods_address_with_a_user_name_is_refused(cx: &mut TestAppContext) {
    let (view, cx) = text(cx, false);
    view.update(cx, |this, cx| {
        this.open_mod_link("https://bank.example@evil.example/", cx);
        let said = this.terminal_status();
        assert!(said.contains("user name"), "{said}");
    });
    assert_eq!(cx.opened_url(), None);
}

/// Issue 2155 for a mod's text: the app leaves with the button down, and its
/// release is never seen. The range goes and is not copied after the return.
#[gpui::test]
fn issue_2155_a_drag_in_a_mods_text_ends_as_the_app_leaves(cx: &mut TestAppContext) {
    let (view, cx) = text(cx, true);
    cx.write_to_clipboard(gpui::ClipboardItem::new_string("old".into()));
    let title = painted(cx, "mod-text-0-0");
    let (from, to) = (title.origin + point(px(1.), px(6.)), title.bottom_right());
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    let selects = |this: &Smoke| this.shell.mod_view.selection.is_some();
    assert!(view.read_with(cx, |this, _| selects(this)), "fixture");
    view.update(cx, |this, cx| {
        this.lifecycle(gpui::AppLifecyclePhase::Inactive, cx);
        assert!(!selects(this), "the range stayed");
        this.lifecycle(gpui::AppLifecyclePhase::Active, cx);
    });
    cx.run_until_parked();
    cx.simulate_mouse_move(from, None, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(clipboard(cx).as_deref(), Some("old"), "copied unasked");
}
