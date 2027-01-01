//! A pressed `localhost` address through the window: which host's forward it
//! opens through, and that none starts without the user's Forward. The
//! forwards listen on this machine's loopback over a connector that needs no
//! SSH.
use super::{
    tap::{command, connected, finger, press},
    touch::{self, centre},
};
use crate::{
    app::Smoke,
    forwards::{
        Forwards, Reason, State,
        worker::{self, Connector, Link},
    },
};
use gpui::{Entity, Pixels, Point, TestAppContext, VisualTestContext, point, px};
use herdr_ssh::forward;
use std::{
    net::TcpStream,
    num::NonZeroU16,
    sync::Arc,
    time::{Duration, Instant},
};

/// The host of `tap::connected`.
pub(super) const HOST: &str = "sandbox";

pub(super) struct Open;

impl Connector for Open {
    fn trusted(&self, _: &str) -> crate::Result<()> {
        Ok(())
    }
    fn connect(&self, _: &str) -> Result<Box<dyn Link>, Reason> {
        Ok(Box::new(Open))
    }
}

impl Link for Open {
    fn open(&self, _: u16) -> Result<(), forward::Error> {
        Ok(())
    }
    fn relay(&self, _: u16, _: TcpStream) -> Result<(), forward::Error> {
        Ok(())
    }
    fn wait_end(&self, _: Duration) -> Option<forward::Error> {
        None
    }
    fn stop(&self) {}
}

pub(super) fn free_port() -> NonZeroU16 {
    worker::listen(0)
        .and_then(|listener| listener.local_addr())
        .ok()
        .and_then(|address| NonZeroU16::new(address.port()))
        .unwrap_or_else(|| panic!("no free port"))
}

/// `HOST`'s terminal showing `url`, and the point to press on it.
pub(super) fn showing<'a>(
    cx: &'a mut TestAppContext,
    url: &str,
) -> (Entity<Smoke>, &'a mut VisualTestContext, Point<Pixels>) {
    let (view, cx, _wire) = connected(cx);
    touch::activate(&view, cx);
    let at = view.update(cx, |this, cx| {
        this.setup.hosts = vec!["other".into(), HOST.into()];
        this.forwards = Forwards::with(Arc::new(Open), worker::listen);
        let Some(shown) = this.terminal.live.surface.as_ref() else {
            panic!("surface");
        };
        let mut surface = (**shown).clone();
        let row = 5 * usize::from(surface.frame.width);
        for (index, c) in format!(" {url} ").chars().enumerate() {
            let cell = &mut surface.frame.cells[row + index];
            (cell.symbol, cell.hyperlink, cell.skip) = (c.to_string(), None, false);
        }
        this.terminal.live.surface = Some(Arc::new(surface));
        cx.notify();
        let g = this.terminal.geometry;
        g.grid.origin + point(px(3.5 * g.cell_width), px(5.5 * g.cell_height))
    });
    cx.run_until_parked();
    (view, cx, at)
}

pub(super) fn poll(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    done: impl Fn(&Smoke) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !view.update(cx, |this, cx| {
        this.poll_forwards(cx);
        done(this)
    }) {
        assert!(Instant::now() < deadline, "forward timeout");
        std::thread::sleep(Duration::from_millis(5));
    }
    cx.run_until_parked();
}

pub(super) fn local(this: &Smoke, host: &str, remote: NonZeroU16) -> Option<u16> {
    match this.forwards.get(host, remote.get())?.state {
        State::Listening { local, .. } => Some(local),
        _ => None,
    }
}

pub(super) fn forward(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    host: &str,
    remote: NonZeroU16,
) -> u16 {
    view.update(cx, |this, _| {
        if let Err(error) = this.forwards.start(host, remote) {
            panic!("{error}");
        }
    });
    poll(view, cx, |this| local(this, host, remote).is_some());
    view.read_with(cx, |this, _| local(this, host, remote))
        .unwrap_or_else(|| panic!("not listening"))
}

/// The sheet's host and the port in its field.
pub(super) fn sheet(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Option<(String, String)> {
    view.read_with(cx, |this, cx| {
        let sheet = &this.shell.forward_sheet;
        let field = sheet.field.as_ref()?.read(cx).text().to_owned();
        Some((sheet.host.clone()?, field))
    })
}

#[gpui::test]
fn issue_1307_a_localhost_address_opens_through_the_forward_the_user_confirms(
    cx: &mut TestAppContext,
) {
    let port = free_port();
    let (view, cx, at) = showing(cx, &format!("http://localhost:{port}/dashboard?x=1#top"));
    press(cx, at, command());
    assert_eq!(sheet(&view, cx), Some((HOST.into(), port.to_string())));
    view.read_with(cx, |this, _| assert!(this.forwards.entries().is_empty()));
    assert_eq!(cx.opened_url(), None, "opened the iPad's own localhost");

    let submit = centre(cx, "forward-submit");
    finger(cx, submit);
    assert_eq!(sheet(&view, cx), None);
    poll(&view, cx, |this| local(this, HOST, port).is_some());
    let expected = view.read_with(cx, |this, _| {
        assert_eq!(this.forwards.entries().len(), 1);
        local(this, HOST, port).map(|local| format!("http://127.0.0.1:{local}/dashboard?x=1#top"))
    });
    assert_eq!(cx.opened_url(), expected);

    // Pressed again, the same forward serves it, without a question.
    cx.update(|_, cx| cx.open_url("https://example.com/between"));
    press(cx, at, command());
    assert_eq!(cx.opened_url(), expected);
    assert_eq!(sheet(&view, cx), None);
    view.read_with(cx, |this, _| assert_eq!(this.forwards.entries().len(), 1));
}

#[gpui::test]
fn issue_1307_closing_the_sheet_opens_and_forwards_nothing(cx: &mut TestAppContext) {
    let port = free_port();
    let (view, cx, at) = showing(cx, &format!("http://127.0.0.1:{port}/a"));
    press(cx, at, command());
    assert!(sheet(&view, cx).is_some());
    cx.update(|window, cx| view.update(cx, |this, cx| this.close_forward_sheet(window, cx)));
    poll(&view, cx, |_| true);
    view.read_with(cx, |this, _| assert!(this.forwards.entries().is_empty()));
    // A forward the user starts later is not this address's.
    forward(&view, cx, HOST, port);
    poll(&view, cx, |_| true);
    assert_eq!(cx.opened_url(), None);
}

/// The held finger's card leads to the same question.
#[gpui::test]
fn issue_1307_the_link_card_asks_for_the_forward_too(cx: &mut TestAppContext) {
    let port = free_port();
    let (view, cx, at) = showing(cx, &format!("http://localhost:{port}/a"));
    touch::hold(cx, at);
    touch::lift(cx, at);
    touch::tap_button(cx, "url-card-open");
    assert_eq!(sheet(&view, cx), Some((HOST.into(), port.to_string())));
    assert_eq!(cx.opened_url(), None);
}

#[gpui::test]
fn issue_1192_the_address_opens_on_the_host_whose_terminal_showed_it(cx: &mut TestAppContext) {
    let port = free_port();
    let (view, cx, at) = showing(cx, &format!("http://localhost:{port}/x?y=1"));
    let other = forward(&view, cx, "other", port);
    press(cx, at, command());
    assert_eq!(cx.opened_url(), None, "the other host's page");
    assert_eq!(sheet(&view, cx), Some((HOST.into(), port.to_string())));
    let submit = centre(cx, "forward-submit");
    finger(cx, submit);
    // The user looks at the other host while the forward connects.
    view.update(cx, |this, _| this.select_host("other"));
    poll(&view, cx, |this| local(this, HOST, port).is_some());
    let own = view
        .read_with(cx, |this, _| local(this, HOST, port))
        .unwrap_or_else(|| panic!("not listening"));
    assert_ne!(own, other);
    assert_eq!(
        cx.opened_url(),
        Some(format!("http://127.0.0.1:{own}/x?y=1"))
    );
}

/// The terminal is now one of the machine `box`, which the host's core added.
/// Returns the point to press on its address.
fn on_machine(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Point<Pixels> {
    view.update(cx, |this, cx| {
        this.terminal.core_mode = true;
        let Some(shown) = this.terminal.live.surface.as_ref() else {
            panic!("surface");
        };
        let mut surface = (**shown).clone();
        let (width, height) = (surface.frame.width, surface.frame.height);
        surface.panes = crate::mock_peer::split::panes(width, height, [true, true], false);
        surface.panes.truncate(1);
        let pane = &mut surface.panes[0];
        pane.pane_id = "box/t7".into();
        (pane.rect.width, pane.rect.x) = (width, 0);
        pane.inner_rect = pane.rect;
        this.terminal.live.surface = Some(Arc::new(surface));
        cx.notify();
    });
    cx.run_until_parked();
    view.read_with(cx, |this, _| {
        let (_, surface) = this.terminal.coherent_frame()?;
        let cell = this.terminal.geometry.cell_bounds(&surface, (3, 5))?;
        Some(cell.center())
    })
    .unwrap_or_else(|| panic!("the address is not drawn"))
}

/// A Herdr 2 core also shows terminals of the machines it added. `localhost`
/// there is that machine, so no forward of the host has its page.
#[gpui::test]
fn issue_1192_an_address_of_another_machines_terminal_opens_no_port_of_the_host(
    cx: &mut TestAppContext,
) {
    let port = free_port();
    let (view, cx, _) = showing(cx, &format!("http://localhost:{port}/a"));
    forward(&view, cx, HOST, port);
    let at = on_machine(&view, cx);
    let refused = |cx: &mut VisualTestContext, how: &str| {
        poll(&view, cx, |_| true);
        assert_eq!(cx.opened_url(), None, "{how}: a page of another machine");
        assert_eq!(sheet(&view, cx), None, "{how}");
        let expected = format!("Not opened: port {port} is on box · forward it from there");
        view.update(cx, |this, _| {
            assert_eq!(this.terminal_status(), expected, "{how}");
            this.actions.key_status = None;
        });
    };
    press(cx, at, command());
    refused(cx, "Command");
    touch::hold(cx, at);
    touch::lift(cx, at);
    touch::tap_button(cx, "url-card-open");
    refused(cx, "the card");
    // The palette asks a live Herdr 2 session for its commands.
    view.update(cx, |this, _| this.terminal.core_mode = false);
    super::picker::open_palette(&view, cx);
    cx.simulate_input(&format!("localhost:{port}"));
    cx.run_until_parked();
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    refused(cx, "the palette");
}

#[gpui::test]
fn issue_441_a_login_address_keeps_its_token_through_the_forward(cx: &mut TestAppContext) {
    let port = free_port();
    let (view, cx, at) = showing(cx, &format!("https://localhost:{port}/login?t=abc"));
    let own = forward(&view, cx, HOST, port);
    press(cx, at, command());
    assert_eq!(
        cx.opened_url(),
        Some(format!("https://127.0.0.1:{own}/login?t=abc"))
    );
    assert_eq!(sheet(&view, cx), None);
}

/// A host the app does not save has no forward to offer.
#[gpui::test]
fn issue_441_an_unsaved_hosts_address_says_why_it_does_not_open(cx: &mut TestAppContext) {
    let (view, cx, at) = showing(cx, "http://localhost:3000/");
    view.update(cx, |this, _| this.setup.hosts.clear());
    press(cx, at, command());
    assert_eq!(cx.opened_url(), None);
    view.update(cx, |this, _| {
        let status = this.terminal_status();
        assert!(status.starts_with("Not opened: port 3000"), "{status}");
    });
}

/// The Command Palette lists the address (#590); chosen there it asks for the
/// forward too, once the palette is gone.
#[gpui::test]
fn issue_1307_the_palettes_link_asks_for_the_forward_too(cx: &mut TestAppContext) {
    let port = free_port();
    let (view, cx, _) = showing(cx, &format!("http://localhost:{port}/a"));
    super::picker::open_palette(&view, cx);
    cx.simulate_input(&format!("localhost:{port}"));
    cx.run_until_parked();
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    view.read_with(cx, |this, _| assert!(!this.actions.palette.is_open()));
    assert_eq!(sheet(&view, cx), Some((HOST.into(), port.to_string())));
    assert_eq!(cx.opened_url(), None);
}
