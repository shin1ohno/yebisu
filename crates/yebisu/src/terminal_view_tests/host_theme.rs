//! What a Herdr 1 server hears of the colors terminals are drawn with.
use crate::{app::Smoke, mock_peer, settings::SettingsHost, theme_picker::Palette};
use gpui::{Entity, TestAppContext, VisualTestContext};
use sheprd_client::protocol::{
    ClientHostAppearance, ClientHostColor, ClientHostDefaultColorKind as Kind,
    ClientHostThemeUpdate as Update, ClientMessage,
};
use std::{
    sync::mpsc::Receiver,
    time::{Duration, Instant},
};

const fn rgb(r: u8, g: u8, b: u8) -> ClientHostColor {
    ClientHostColor { r, g, b }
}

fn default(kind: Kind, color: ClientHostColor) -> Update {
    Update::DefaultColor { kind, color }
}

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

/// herdr-app #122 and #285: programs in a pane hear the background, and
/// light or dark, from the server, which knows only what the client says.
#[gpui::test]
fn issue_122_a_server_hears_the_colors_and_each_change(cx: &mut TestAppContext) {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join(format!("../../target/host-theme-{}", std::process::id()));
    let settings = SettingsHost::open(root.clone()).unwrap_or_else(|e| panic!("{e}"));
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    view.update(cx, |this, _| {
        this.settings = Some(settings);
        this.select_host("host-theme");
    });
    let wire = connect(&view, cx);
    let first = updates(&view, cx, &wire);
    assert_eq!(
        first[..3],
        [
            Update::Appearance(ClientHostAppearance::Dark),
            default(Kind::Foreground, rgb(0xd8, 0xde, 0xe9)),
            default(Kind::Background, rgb(0x10, 0x14, 0x19)),
        ]
    );
    let [_, _, _, Update::PaletteColors(palette)] = &first[..] else {
        panic!("one palette after the defaults: {first:?}");
    };
    assert_eq!(palette.len(), 256);
    assert_eq!(palette[1], (1, rgb(0xbf, 0x61, 0x6a)));

    let choose = |cx: &mut VisualTestContext, palette| {
        view.update(cx, |this, cx| this.choose_local_theme(palette, cx));
    };
    choose(cx, Palette::HighContrast);
    let black = [
        default(Kind::Foreground, rgb(0xff, 0xff, 0xff)),
        default(Kind::Background, rgb(0, 0, 0)),
    ];
    assert_eq!(updates(&view, cx, &wire), black);
    choose(cx, Palette::HighContrast);
    assert_eq!(updates(&view, cx, &wire), [], "the same again");

    // A new connection knows nothing yet.
    let wire = connect(&view, cx);
    let again = updates(&view, cx, &wire);
    assert_eq!(again.len(), 4, "{again:?}");
    assert_eq!(again[1..3], black);
    drop(view);
    // Nothing polls the settings here, so nothing may have been written.
    let _ = std::fs::remove_dir_all(root);
}

/// A host in the sidebar, not on screen, has running programs too.
#[gpui::test]
fn issue_285_a_host_off_screen_hears_a_change(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    view.update(cx, |this, _| this.select_host("host-theme-hidden"));
    let wire = connect(&view, cx);
    assert_eq!(updates(&view, cx, &wire).len(), 4);
    let handle = view.update(cx, |this, _| {
        let handle = this.terminal.link.handle.clone();
        this.select_host("host-theme-shown");
        this.local_theme = Palette::HighContrast;
        handle.unwrap_or_else(|| panic!("handle"))
    });
    for _ in 0..3 {
        poll(&view, cx);
    }
    handle
        .set_focus("boot-v1", false)
        .unwrap_or_else(|e| panic!("sentinel: {e}"));
    let mut heard = 0;
    loop {
        match wire
            .recv_timeout(Duration::from_secs(5))
            .unwrap_or_else(|e| panic!("wire: {e}"))
        {
            ClientMessage::ClientShellHostTheme { .. } => heard += 1,
            ClientMessage::ClientShellFocus { focused: false } if heard > 0 => break,
            _ => {}
        }
    }
    assert_eq!(heard, 2, "foreground and background");
}
