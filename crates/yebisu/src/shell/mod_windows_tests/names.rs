//! What the bar says of a window, to the eye and to a screen reader.
use super::*;
use gpui::{Element, accesskit};

/// What a screen reader is given for `element`.
fn heard(element: &Stateful<Div>) -> (Role, String) {
    let role = element.a11y_role().unwrap_or_else(|| panic!("no role"));
    let mut node = accesskit::Node::new(role);
    element.write_a11y_info(&mut node);
    assert!(element.id().is_some(), "without an ID it is left out");
    (role, node.label().unwrap_or_default().to_owned())
}

/// The bar, Close and Resize carry the mod's name themselves.
#[gpui::test]
fn the_bar_close_and_resize_say_whose_window_it_is(cx: &mut TestAppContext) {
    for (title, spoken) in [("", "Notes"), ("Changes", "Notes: Changes")] {
        let (view, cx) = terminal(cx);
        install(&view, cx, "Notes", title, 1);
        view.update(cx, |this, cx| {
            let open = &this.shell.mod_windows.open[0];
            let rect = Rect::new(0., 0., 300., 200.);
            let bar = title_bar(open, rect, cx);
            assert_eq!(heard(&bar), (Role::Group, spoken.to_owned()));
            let close = close_button(open, cx);
            assert_eq!(heard(&close), (Role::Button, format!("Close {spoken}")));
            let corner = resize_corner(open, rect, cx);
            assert_eq!(heard(&corner), (Role::Button, format!("Resize {spoken}")));
        });
    }
}

fn install(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    name: &str,
    title: &str,
    pub_rev: u64,
) {
    let docked = vec![with(Component::Text, Some("docked"), &[], vec![])];
    let nodes = vec![with(Component::Text, Some("in it"), &[], vec![])];
    let mut publish = publication(pub_rev, pub_rev * 10, docked)
        .and_then(|publish| overlay_window(publish, ("notes", title, true), nodes))
        .unwrap();
    publish.overlays_full[0].copy = "c1".into();
    let scene = Session::of_copy("c1", name).unwrap().adopt(publish);
    view.update(cx, |this, cx| {
        this.install_mod_scene(scene);
        assert_eq!(this.shell.mod_view.error, None);
        cx.notify();
    });
    cx.run_until_parked();
}

/// A window that stays open has the name the Mods list has now.
#[gpui::test]
fn a_mod_with_a_new_name_has_it_in_its_open_window(cx: &mut TestAppContext) {
    let (view, cx) = terminal(cx);
    install(&view, cx, "Notes", "", 1);
    install(&view, cx, "Journal", "", 2);
    view.read_with(cx, |this, _| {
        assert_eq!(this.mod_entries()[0].label, "Journal");
        assert_eq!(this.shell.mod_windows.open[0].spoken(), "Journal");
    });
}

/// A name nobody sees would leave the bar to the mod's own title.
#[test]
fn a_name_of_blanks_is_no_name() {
    for blank in ["\u{2800}", "\u{a0}\u{2003}", "\u{3164}\u{2800} "] {
        assert_eq!(mod_label(Some(blank), "c1"), "Mod", "{blank:?}");
    }
    assert_eq!(mod_label(Some("  Notes "), "c1"), "Notes");
}
