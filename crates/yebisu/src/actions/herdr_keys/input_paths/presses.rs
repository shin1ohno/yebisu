//! Presses that follow each other on Herdr 2, sent through the window: a held
//! shortcut and a second press (#1227), and Escape then Control-C (#85).
use super::*;
use gpui::PlatformInput;

/// What the mock core received: channel and bytes.
type Receipts = Receiver<(u32, Vec<u8>)>;

fn herdr2(
    cx: &mut TestAppContext,
    report_all: bool,
) -> (Entity<Smoke>, &mut VisualTestContext, Receipts) {
    let (view, cx) = window(cx);
    let (backend, receipts) =
        crate::core_mock::recorded(report_all).unwrap_or_else(|error| panic!("peer: {error}"));
    view.update(cx, |this, _| {
        this.select_host_kind("private-core", HerdrKind::Herdr2);
        let generation = this.terminal.link.reset_for_core();
        this.terminal.core = Some(
            Session::start(
                "private-core".into(),
                generation,
                this.terminal.link.inbox.clone(),
                move || Ok(backend),
                None,
                crate::shell::single_pane::Mailbox::detached(),
            )
            .unwrap_or_else(|error| panic!("session: {error}")),
        );
        this.terminal.open = true;
    });
    wait_until(&view, cx, "Herdr 2 terminal did not connect", |this| {
        this.terminal.live.connected
            && this.terminal.live.surface.is_some()
            && this.terminal.live.keyboard_report_all == report_all
    });
    software_keyboard(&view, cx);
    focus(&view, cx, false);
    wait_for_tabs(&view, cx, 1);
    (view, cx, receipts)
}

fn down(cx: &mut VisualTestContext, name: &'static str, held: bool) {
    let keystroke = Keystroke::parse(name).unwrap_or_else(|error| panic!("{name}: {error}"));
    cx.update(|window, cx| {
        window.dispatch_event(
            PlatformInput::KeyDown(KeyDownEvent {
                keystroke,
                is_held: held,
                prefer_character_input: false,
            }),
            cx,
        )
    });
    cx.run_until_parked();
}

fn up(cx: &mut VisualTestContext, name: &'static str) {
    let keystroke = Keystroke::parse(name).unwrap_or_else(|error| panic!("{name}: {error}"));
    cx.update(|window, cx| {
        window.dispatch_event(PlatformInput::KeyUp(KeyUpEvent { keystroke }), cx)
    });
    cx.run_until_parked();
}

/// The tabs once the host had time to add one more than it should.
fn settled_tabs(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> usize {
    let until = Instant::now() + Duration::from_millis(300);
    while Instant::now() < until {
        view.update(cx, |this, cx| {
            this.poll_terminal(cx);
            this.refresh_terminal_input();
        });
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(5));
    }
    view.read_with(cx, |this, _| this.core_tabs().len())
}

#[gpui::test]
fn issue_1227_a_held_shortcut_acts_once_and_a_second_press_acts_again(cx: &mut TestAppContext) {
    let (view, cx, _receipts) = herdr2(cx, false);
    // ⌘T on iPad; the catalog names another chord on the test host.
    let new_tab = sheprd_commands::platform_default("cmd-t");
    down(cx, new_tab, false);
    wait_for_tabs(&view, cx, 2);
    // The first action is done, so only the held flag refuses these.
    for _ in 0..3 {
        down(cx, new_tab, true);
    }
    assert_eq!(settled_tabs(&view, cx), 2, "a repeat opened a tab");
    up(cx, new_tab);
    down(cx, new_tab, false);
    up(cx, new_tab);
    wait_for_tabs(&view, cx, 3);
    assert_eq!(settled_tabs(&view, cx), 3);
}

fn bytes(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    receipts: &Receiver<(u32, Vec<u8>)>,
) -> Vec<u8> {
    typed(view, cx, "END");
    let mut received = Vec::new();
    while !received.ends_with(b"END") {
        let (_, chunk) = receipts
            .recv_timeout(Duration::from_secs(5))
            .unwrap_or_else(|error| panic!("wire: {error}, {received:?}"));
        received.extend(chunk);
    }
    received
}

#[gpui::test]
fn issue_85_escape_then_control_c_types_no_space(cx: &mut TestAppContext) {
    for (report_all, expected) in [
        (false, &b"\x1b\x03END"[..]),
        (true, b"\x1b[27u\x1b[27;1:3u\x1b[99;5u\x1b[99;5:3uEND"),
    ] {
        let (view, cx, receipts) = herdr2(cx, report_all);
        for name in ["escape", "ctrl-c"] {
            down(cx, name, false);
            up(cx, name);
        }
        let hardware = bytes(&view, cx, &receipts);
        assert_eq!(hardware, expected, "report_all={report_all}");
        press_row_key(&view, cx, "esc");
        press_row_key(&view, cx, "ctrl");
        typed(&view, cx, "c");
        let band = bytes(&view, cx, &receipts);
        assert_eq!(band, expected, "key band, report_all={report_all}");
    }
}
