//! A link in a mod's text opens as one in the terminal does, from the card
//! that names its address. The mod speaks for the host, so its `localhost` is
//! that host too: the link opens through the port forward that a link in the
//! terminal uses, and asks for one in the same way. An address with a user
//! name in it opens nothing.
use super::{
    localhost::{HOST, Open, forward, free_port, local, poll, sheet},
    tap::{connected, finger},
    touch::{self, centre, tap_button},
};
use crate::{
    app::Smoke,
    forwards::{Forwards, worker},
    mod_view::{Fixture, Session, fixtures::publication},
    terminal_links::touch::Phase,
};
use gpui::{
    Entity, Modifiers, MouseButton, Pixels, Point, TestAppContext, VisualTestContext, point, px,
    size,
};
use std::sync::Arc;

/// `HOST`'s terminal beside a mod whose text is one link to `url`, and the
/// point to tap on it.
pub(super) fn showing<'a>(
    cx: &'a mut TestAppContext,
    url: &str,
) -> (Entity<Smoke>, &'a mut VisualTestContext, Point<Pixels>) {
    showing_text(cx, url, true)
}

/// The same; the person can select the text or not.
pub(super) fn showing_text<'a>(
    cx: &'a mut TestAppContext,
    url: &str,
    selectable: bool,
) -> (Entity<Smoke>, &'a mut VisualTestContext, Point<Pixels>) {
    let (view, cx, _wire) = connected(cx);
    cx.simulate_resize(size(px(1376.), px(1032.)));
    touch::activate(&view, cx);
    let scene = Fixture::Text.nodes().and_then(|mut nodes| {
        if !selectable {
            // Its size and its padding stay.
            nodes[0].ops.truncate(2);
        }
        nodes[0].text = Some(format!("[the preview server]({url})"));
        Session::named("preview")?.adopt(publication(1, 1, nodes)?)
    });
    view.update(cx, |this, cx| {
        this.setup.hosts = vec!["other".into(), HOST.into()];
        this.forwards = Forwards::with(Arc::new(Open), worker::listen);
        this.install_mod_scene(scene);
        cx.notify();
    });
    cx.run_until_parked();
    let line = cx
        .debug_bounds("mod-text-0-0")
        .unwrap_or_else(|| panic!("the mod's text is not painted"));
    (view, cx, line.origin + point(px(6.), px(8.)))
}

/// Has the link at `at` ask: the card shows its address.
fn ask(cx: &mut VisualTestContext, at: Point<Pixels>) {
    cx.simulate_mouse_down(at, MouseButton::Right, Modifiers::none());
    cx.simulate_mouse_up(at, MouseButton::Right, Modifiers::none());
    cx.run_until_parked();
}

#[gpui::test]
fn issue_1307_a_mods_localhost_link_asks_for_the_forward_too(cx: &mut TestAppContext) {
    let port = free_port();
    let (view, cx, at) = showing(cx, &format!("http://localhost:{port}/a?b=1#c"));
    ask(cx, at);
    tap_button(cx, "url-card-open");
    assert_eq!(cx.opened_url(), None, "opened the iPad's own localhost");
    assert_eq!(sheet(&view, cx), Some((HOST.into(), port.to_string())));
    view.read_with(cx, |this, _| assert!(this.forwards.entries().is_empty()));

    let submit = centre(cx, "forward-submit");
    finger(cx, submit);
    poll(&view, cx, |this| local(this, HOST, port).is_some());
    let own = view.read_with(cx, |this, _| local(this, HOST, port));
    let own = own.unwrap_or_else(|| panic!("not listening"));
    assert_eq!(
        cx.opened_url(),
        Some(format!("http://127.0.0.1:{own}/a?b=1#c"))
    );
}

#[gpui::test]
fn issue_1307_a_mods_localhost_link_uses_the_forward_of_its_host(cx: &mut TestAppContext) {
    let port = free_port();
    let (view, cx, at) = showing(cx, &format!("http://127.0.0.1:{port}/a"));
    let other = forward(&view, cx, "other", port);
    let own = forward(&view, cx, HOST, port);
    assert_ne!(own, other);
    ask(cx, at);
    tap_button(cx, "url-card-open");
    assert_eq!(cx.opened_url(), Some(format!("http://127.0.0.1:{own}/a")));
    assert_eq!(sheet(&view, cx), None);
}

/// The words before the `@` read as the address of somebody else.
#[gpui::test]
fn a_mods_link_with_a_user_name_or_password_opens_nothing(cx: &mut TestAppContext) {
    let (view, cx, at) = showing(cx, "https://bank.example@evil.example/");
    cx.simulate_click(at, Modifiers::command());
    cx.run_until_parked();
    assert_eq!(cx.opened_url(), None);
    view.update(cx, |this, _| {
        let status = this.terminal_status();
        assert!(status.contains("user name or password"), "{status}");
    });

    ask(cx, at);
    let card = touch::card(&view, cx).unwrap_or_else(|| panic!("no card"));
    assert_eq!(card.phase(), Phase::Refused);
    tap_button(cx, "url-card-open");
    assert_eq!(cx.opened_url(), None);
}
