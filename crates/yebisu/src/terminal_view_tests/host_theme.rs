//! A Herdr 1 server hears nothing of the colors terminals are drawn with. The
//! pinned protocol does not say whether it keeps them for each client, so
//! looking at a host from here could change the colors on another screen.
use crate::{app::Smoke, mock_peer, theme_picker::Palette};
use gpui::{Entity, TestAppContext, VisualTestContext};
use sheprd_client::protocol::{ClientHostThemeUpdate as Update, ClientMessage};
use std::{
    sync::mpsc::Receiver,
    time::{Duration, Instant},
};

fn poll(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    cx.run_until_parked();
    view.update(cx, |this, cx| this.poll_terminal(cx));
}

/// The theme updates the peer received before a paste sent now.
fn updates(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    wire: &Receiver<ClientMessage>,
) -> Vec<Update> {
    use sheprd_client::protocol::ClientPaneInputEvent::Paste;
    for _ in 0..3 {
        poll(view, cx);
    }
    view.update(cx, |this, _| {
        let handle = this.terminal.link.handle.as_ref();
        handle
            .unwrap_or_else(|| panic!("handle"))
            .send_input("boot-v1", "w1:p1", [Paste("end".into())])
            .unwrap_or_else(|e| panic!("sentinel: {e}"));
    });
    let mut seen = Vec::new();
    loop {
        match wire
            .recv_timeout(Duration::from_secs(5))
            .unwrap_or_else(|e| panic!("wire: {e}"))
        {
            ClientMessage::ClientShellHostTheme { update } => seen.push(update),
            ClientMessage::ClientShellPaneInput { events, .. }
                if events.contains(&Paste("end".into())) =>
            {
                return seen;
            }
            _ => {}
        }
    }
}

fn connect(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Receiver<ClientMessage> {
    let (client, wire) = mock_peer::connect_quiet().unwrap_or_else(|e| panic!("peer: {e}"));
    view.update(cx, |this, _| {
        let generation = this.terminal.link.reset();
        this.terminal.live = Default::default();
        this.terminal.link.install(generation, Ok(client));
        this.terminal.open = true;
    });
    let deadline = Instant::now() + Duration::from_secs(5);
    while view.read_with(cx, |this, _| this.terminal.live.surface.is_none()) {
        poll(view, cx);
        assert!(Instant::now() < deadline, "peer frame timeout");
        std::thread::sleep(Duration::from_millis(5));
    }
    wire
}

/// herdr-app #122 and #285, until the server is known to keep them apart.
#[gpui::test]
fn issue_122_looking_at_a_shared_host_sends_it_no_colors(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    view.update(cx, |this, _| this.select_host("host-theme"));
    let wire = connect(&view, cx);
    assert_eq!(updates(&view, cx, &wire), []);
    view.update(cx, |this, _| this.local_theme = Palette::HighContrast);
    assert_eq!(updates(&view, cx, &wire), [], "after a change of theme");
}
