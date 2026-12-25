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

/// The host lists the terminal in front with these `fields`, else as a shell.
fn list(view: &Entity<Smoke>, cx: &mut VisualTestContext, fields: &serde_json::Value) {
    view.read_with(cx, |this, _| {
        let front = this.terminal.live.snapshot.as_ref();
        let front = front.and_then(|shown| shown.focused_pane_id.as_deref());
        let mut terminal = serde_json::json!({"address": front, "state": "live", "argv": ["zsh"]});
        if let (Some(terminal), Some(fields)) = (terminal.as_object_mut(), fields.as_object()) {
            terminal.extend(fields.clone());
        }
        let terminal = serde_json::from_value(terminal);
        let terminal = terminal.unwrap_or_else(|error| panic!("{error}"));
        let core = this.terminal.core.as_ref();
        let core = core.unwrap_or_else(|| panic!("no core"));
        core.statuses_mailbox().publish_list(&[terminal]);
    });
}

/// Typing, Return, Shift-Return, Option-Return and Command-V with a hardware
/// keyboard, the on-screen one hidden, as bytes on the wire.
#[gpui::test]
fn issue_1454_shift_return_is_a_new_line_for_an_agent(cx: &mut TestAppContext) {
    let status = serde_json::json!({"app": "claude-code", "state": "idle", "title": "x"});
    let front = |name: &str| serde_json::json!({"pid": 9, "name": name, "argv": [name]});
    let reported = serde_json::json!({"status": status, "foreground": front("node")});
    let known = serde_json::json!({"foreground": front("claude")});
    let ended = serde_json::json!({"status": status, "foreground": front("-zsh")});
    let vim = serde_json::json!({"foreground": front("vim")});
    // An agent that reported a status, a known one that did not, a shell, a
    // shell whose agent ended, and another program.
    let agent = &b"a\r\x1b[27;2;13~\x1b\rxEND"[..];
    let other = &b"a\r\r\x1b\rxEND"[..];
    for (listed, expected) in [
        (reported.clone(), agent),
        (known, agent),
        (serde_json::json!({}), other),
        (ended, other),
        (vim, other),
    ] {
        let (view, cx, receipts) = herdr2(cx, false);
        view.update(cx, |this, cx| {
            this.shell.fit.keyboard_placement = crate::shell::key_band::bar::Placement::Hidden;
            this.shell.fit.hardware_keyboard_attached = true;
            cx.notify();
        });
        cx.run_until_parked();
        list(&view, cx, &listed);
        cx.write_to_clipboard(gpui::ClipboardItem::new_string("x".into()));
        typed(&view, cx, "a");
        for name in ["enter", "shift-enter", "alt-enter", "cmd-v"] {
            down(cx, name, false);
            up(cx, name);
        }
        let wire = bytes(&view, cx, &receipts);
        assert_eq!(
            String::from_utf8_lossy(&wire),
            String::from_utf8_lossy(expected),
            "{listed}"
        );
    }
    // A program that asked for the kitty protocol gets its form.
    let (view, cx, receipts) = herdr2(cx, true);
    list(&view, cx, &reported);
    down(cx, "shift-enter", false);
    up(cx, "shift-enter");
    let wire = bytes(&view, cx, &receipts);
    assert_eq!(String::from_utf8_lossy(&wire), "\x1b[13;2u\x1b[13;2:3uEND");
}
