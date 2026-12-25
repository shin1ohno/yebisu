//! A terminal that comes back to the screen after the window changed behind
//! another host's (herdr-app #756), or in a window that was behind another
//! while a computer sized it (#1493, `core/keep.rs`).
use crate::{
    app::Smoke,
    core::{
        Session,
        status::{PollPlan, StatusSource},
    },
    core_mock::Host,
    mock_peer,
    shell::HerdrKind,
    terminal_view::settle::settled,
};
use gpui::{Entity, TestAppContext, VisualTestContext, prelude::*, px, size};
use sheprd_client::protocol::ClientMessage;
use std::{
    sync::mpsc::Receiver,
    time::{Duration, Instant},
};

type Wire = Receiver<ClientMessage>;
/// Columns and rows.
type Cells = (u16, u16);

fn until(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    what: &str,
    done: impl Fn(&Smoke) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        cx.run_until_parked();
        if view.update(cx, |this, cx| {
            this.poll_terminal(cx);
            done(this)
        }) {
            return;
        }
        assert!(Instant::now() < deadline, "{what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The frame of the terminal on screen, and the size it asked for.
fn shown(this: &Smoke) -> (Option<Cells>, Option<Cells>) {
    let surface = this.terminal.live.surface.as_ref();
    let frame = surface.map(|surface| (surface.frame.width, surface.frame.height));
    let asked = this.terminal.size.map(|size| size.surface_size);
    (frame, asked.map(|size| (size.cols, size.rows)))
}

fn fits(this: &Smoke) -> bool {
    let (frame, asked) = shown(this);
    frame.is_some() && frame == asked
}

/// Shows Herdr 1 on `host`, connected to a peer of its own.
fn open(view: &Entity<Smoke>, cx: &mut VisualTestContext, host: &str) -> Wire {
    let (client, wire) =
        mock_peer::connect_recorded(1).unwrap_or_else(|e| panic!("private peer: {e}"));
    view.update(cx, |this, _| {
        this.select_host_kind(host, HerdrKind::Herdr1);
        let generation = this.terminal.link.reset();
        this.terminal.link.install(generation, Ok(client));
        this.terminal.open = true;
    });
    until(view, cx, "the first size", fits);
    wire
}

/// The sizes asked for since the last call.
fn asked(wire: &Wire) -> Vec<Cells> {
    let mut sizes = Vec::new();
    while let Ok(message) = wire.recv_timeout(Duration::from_millis(150)) {
        if let ClientMessage::ClientShellResize { surface_size, .. } = message {
            sizes.push((surface_size.cols, surface_size.rows));
        }
    }
    sizes
}

#[gpui::test]
fn issue_756_a_host_shown_again_has_the_windows_size(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1000.), px(800.)));
    let (a, _b) = (open(&view, cx, "a"), open(&view, cx, "b"));
    let old = view.read_with(cx, |this, _| shown(this).0);
    asked(&a);
    cx.simulate_resize(size(px(1300.), px(900.)));
    settled(cx);
    let new = view.read_with(cx, |this, _| shown(this).1);
    assert_ne!(new, old);
    let new = new.unwrap_or_else(|| panic!("no size"));
    assert_eq!(asked(&a), [new], "asked while it is hidden, once");
    until(&view, cx, "the hidden frame", |this| {
        let surface = this.board.hidden["a"].live.surface.as_ref();
        surface.is_some_and(|s| (s.frame.width, s.frame.height) == new)
    });
    // Its first frame on screen is not its old one.
    view.update(cx, |this, cx| {
        this.select_host_kind("a", HerdrKind::Herdr1);
        cx.notify();
    });
    cx.run_until_parked();
    let (frame, wanted) = view.read_with(cx, |this, _| shown(this));
    assert_eq!((frame, wanted), (Some(new), Some(new)));
}

/// A dial of any host starts at the size on screen, not at 80 x 24.
#[gpui::test]
fn issue_2140_a_new_connection_starts_at_the_size_drawn_last(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1000.), px(800.)));
    let first = view.read_with(cx, |this, _| this.first_options());
    assert_eq!(first, Default::default(), "nothing was drawn yet");
    let _a = open(&view, cx, "a");
    let drawn = view.read_with(cx, |this, _| this.terminal.size);
    assert!(drawn.is_some());
    let (client, _b) =
        mock_peer::connect_recorded(1).unwrap_or_else(|e| panic!("private peer: {e}"));
    let dialed = view.update(cx, |this, cx| {
        this.select_host_kind("b", HerdrKind::Herdr1);
        this.terminal.test_client = Some(client);
        this.start_herdr1_connection("b".into(), cx);
        this.shell.settle.dialed.clone()
    });
    until(&view, cx, "b is dialed", |_| dialed.get().is_some());
    assert_eq!(dialed.get().copied(), drawn);
}

/// A Herdr 2 host drawn at first and then behind another one.
#[gpui::test]
fn issue_756_a_herdr2_host_follows_the_window_too(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1000.), px(800.)));
    let (host, terminal) = core(&view, cx, "a-core");
    let _b = open(&view, cx, "b");
    std::thread::sleep(Duration::from_millis(600));
    host.sizes().clear();
    cx.simulate_resize(size(px(1300.), px(900.)));
    settled(cx);
    let new = view.read_with(cx, |this, _| shown(this).1);
    let new = new.unwrap_or_else(|| panic!("no size"));
    until(&view, cx, "its terminal follows", |_| {
        host.sizes().of(&terminal) == new
    });
    view.update(cx, |this, cx| {
        this.select_host_kind("a-core", HerdrKind::Herdr2);
        cx.notify();
    });
    until(&view, cx, "drawn again", fits);
    let sent = host.sizes().sent(&terminal);
    assert!(sent.iter().all(|sent| sent.size == new), "{sent:?}");
}

/// Shows Herdr 2 on `name`; returns its peer and the terminal drawn.
fn core(view: &Entity<Smoke>, cx: &mut VisualTestContext, name: &str) -> (Host, String) {
    let host = Host::default();
    let (backend, _wire) = host.recorded(false).unwrap_or_else(|e| panic!("peer: {e}"));
    view.update(cx, |this, cx| {
        this.select_host(name);
        this.connect_core_using(cx, move |_| Ok(backend));
    });
    until(view, cx, "the first size", fits);
    let terminal = view.read_with(cx, |this, _| {
        let surface = this.terminal.live.surface.as_ref();
        let surface = surface.unwrap_or_else(|| panic!("no frame"));
        surface.panes[0].pane_id.clone()
    });
    (host, terminal)
}

/// Stage Manager: the window stays on screen, so no lifecycle phase says it is
/// back; only its being the active one again does.
#[gpui::test]
fn issue_1493_a_window_active_again_takes_its_size_back(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1200.), px(900.)));
    cx.update(|window, _| window.activate_window());
    let host = Host::default();
    let (backend, _wire) = host.recorded(false).unwrap_or_else(|e| panic!("peer: {e}"));
    view.update(cx, |this, _| {
        this.select_host("window-core");
        let generation = this.terminal.link.reset_for_core();
        this.terminal.core_mode = true;
        this.terminal.open = true;
        let session = Session::start_with(
            "window-core".into(),
            generation,
            this.terminal.link.inbox.clone(),
            move || Ok(backend),
            None,
            crate::shell::single_pane::Mailbox::detached(),
            PollPlan {
                source: StatusSource::Core,
                period: Duration::from_millis(10),
            },
        );
        this.terminal.core = Some(session.unwrap_or_else(|e| panic!("start: {e}")));
    });
    until(&view, cx, "the first size", fits);
    let (terminal, own) = view.read_with(cx, |this, _| {
        let surface = this.terminal.live.surface.as_ref();
        let surface = surface.unwrap_or_else(|| panic!("no frame"));
        (surface.panes[0].pane_id.clone(), shown(this).1)
    });
    until(&view, cx, "its own size", |_| {
        Some(host.sizes().of(&terminal)) == own
    });
    let draw = |cx: &mut VisualTestContext| {
        view.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
    };
    draw(cx);
    // Lists asked for before a size was sent tell nothing; let them pass.
    std::thread::sleep(Duration::from_millis(200));

    cx.update(|_, app| {
        app.open_window(gpui::WindowOptions::default(), |window, app| {
            window.activate_window();
            app.new(|_| gpui::Empty)
        })
        .unwrap_or_else(|e| panic!("second window: {e}"));
    });
    cx.run_until_parked();
    assert!(!cx.update(|window, _| window.is_window_active()));
    draw(cx);
    host.sizes().clear();
    host.sizes().set(&terminal, (211, 70));
    std::thread::sleep(Duration::from_millis(200));
    draw(cx);
    assert_eq!(host.sizes().sent(&terminal), [], "behind another window");

    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    draw(cx);
    until(&view, cx, "the size is taken back", |_| {
        Some(host.sizes().of(&terminal)) == own
    });
    // With one attach, whose size is sent once more after it.
    let sent = host.sizes().sent(&terminal);
    let attaches = sent.iter().filter(|sent| sent.attach).count();
    assert_eq!(attaches, 1, "asked for once: {sent:?}");
    assert!(sent.iter().all(|sent| Some(sent.size) == own), "{sent:?}");
}

/// herdr-app #66: a hidden host's rows follow the line height as they follow
/// the window, asked for once.
#[gpui::test]
fn issue_66_a_hidden_host_takes_the_line_height(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1000.), px(800.)));
    let (a, _b) = (open(&view, cx, "a"), open(&view, cx, "b"));
    let old = view.read_with(cx, |this, _| shown(this).1);
    asked(&a);
    view.update(cx, |this, cx| {
        this.terminal.font.line_height = 0.8;
        cx.notify();
    });
    settled(cx);
    let new = view.read_with(cx, |this, _| shown(this).1);
    let (new, old) = new.zip(old).unwrap_or_else(|| panic!("no size"));
    assert!(new.1 > old.1, "{new:?} after {old:?}");
    assert_eq!(asked(&a), [new]);
}
