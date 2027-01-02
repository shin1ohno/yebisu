//! Moments in which the terminal on screen cannot take a key at once: its
//! frame is on the way (SH1-420), it ended, or its host went.
use super::support::{Desk, tap, terminal};
use crate::app::Smoke;
use gpui::{TestAppContext, px, size};
use sheprd_client::{ClientEvent, VersionMismatch};
use std::sync::Arc;
use yebisu_input::Why;

fn w1(events: &[&str]) -> Vec<String> {
    events.iter().map(|e| format!("w1:p1:{e}")).collect()
}

/// The frame of the shown terminal is behind its snapshot, or there again.
fn behind(desk: &mut Desk<'_>, behind: bool) {
    desk.both(|live| {
        if let (Some(surface), Some(snapshot)) = (live.surface.as_mut(), &live.snapshot) {
            let revision = snapshot.revision + if behind { 100 } else { 0 };
            Arc::make_mut(surface).projection_revision = revision;
        }
    });
}

#[gpui::test]
fn text_typed_while_a_frame_is_on_the_way_arrives_after_it(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    desk.mark("かな");
    behind(&mut desk, true);
    assert!(!desk.update(|this, _, _| this.typing_is_live()));
    for _ in 0..3 {
        desk.frames();
        assert!(desk.accepts(), "the software keyboard would close");
    }
    desk.insert("仮名");
    desk.press("x");
    desk.press("ctrl-a");
    desk.mark("に");
    assert_eq!(desk.update(|this, _, _| this.composed().to_owned()), "に");
    behind(&mut desk, false);
    desk.insert("二");
    assert_eq!(desk.received(), w1(&["仮名", "x", "ctrl-a", "二"]));
    assert_eq!(desk.notice(), None);
}

#[gpui::test]
fn a_connection_that_ends_refuses_aloud_and_gives_up_the_keyboard(cx: &mut TestAppContext) {
    for (end, waiting) in [
        ("disconnected", false),
        ("disconnected", true),
        ("version", false),
        ("suspended", false),
    ] {
        let mut desk = terminal(cx);
        if waiting {
            behind(&mut desk, true);
            desk.press("w");
        }
        match end {
            "disconnected" => desk.both(|live| {
                live.apply(ClientEvent::Disconnected {
                    reason: "test".into(),
                    ssh: None,
                });
            }),
            "version" => desk.both(|live| {
                live.apply(ClientEvent::VersionMismatch(
                    VersionMismatch::DaemonOutdated {
                        server_version: None,
                    },
                ));
            }),
            _ => desk.update(|this, _, _| this.terminal.reconnect.suspended = true),
        }
        desk.frames();
        assert!(!desk.accepts(), "{end}: the keyboard stays for nobody");
        assert_eq!(desk.notice().is_some(), waiting, "{end}: what waited");
        desk.insert("late");
        assert!(desk.notice().is_some(), "{end}: nobody was told");
        assert!(!desk.update(|this, _, _| this.typing_waits()), "{end}");
        desk.view
            .update(desk.cx, |this, _| this.terminal.link.pause());
    }
}

#[gpui::test]
fn a_connection_without_a_terminal_takes_no_text(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    assert!(desk.accepts());
    desk.both(|live| {
        live.snapshot = None;
        live.surface = None;
    });
    assert!(!desk.accepts());
}

/// Settings > About says how often something did not arrive, and why.
#[gpui::test]
fn what_was_refused_is_counted_on_the_about_page(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    let refused = |desk: &mut Desk<'_>| desk.update(|this, _, _| this.typing_report().refused);
    assert_eq!(
        refused(&mut desk),
        "Everything typed since the app started was accepted."
    );
    desk.press("a");
    desk.update(|this, _, _| this.terminal.reconnect.suspended = true);
    desk.frames();
    desk.insert("secret");
    desk.insert("words");
    assert_eq!(refused(&mut desk), "2 x Not typed: no terminal is ready");
    desk.update(|this, window, cx| {
        this.settings_page = crate::settings_pages::Page::General;
        this.begin_settings_modal(window, cx);
    });
    let report = desk.cx.debug_bounds("settings-typing-refused");
    assert!(report.is_some(), "the page does not show it");
}

/// The record to send with a report: its button copies it, and nothing that
/// was typed is in it.
#[gpui::test]
fn the_typing_record_is_copied_without_what_was_typed(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    desk.press("q");
    desk.press("7");
    desk.insert("Zürich");
    desk.mark("ひみつ");
    desk.insert("秘密");
    desk.update(|this, window, cx| {
        this.settings_page = crate::settings_pages::Page::General;
        this.begin_settings_modal(window, cx);
    });
    desk.cx.run_until_parked();
    tap(desk.cx, "settings-typing-copy");
    let copied = desk.cx.read_from_clipboard().and_then(|item| item.text());
    let copied = copied.unwrap_or_else(|| panic!("nothing was copied"));
    assert!(copied.starts_with("yebisu-input-trace/1"), "{copied}");
    assert!(copied.contains("key:letter"), "{copied}");
    for typed in ["Zürich", "ひ", "秘", "密", "w1:p1", "boot-v1"] {
        assert!(!copied.contains(typed), "{typed} is in {copied}");
    }
}

/// Nobody saw a notice outside of a wide window's status line: a compact
/// window, a sheet and the first run have none.
#[gpui::test]
fn a_notice_is_drawn_wherever_something_was_refused(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    desk.cx.simulate_resize(size(px(420.), px(1000.)));
    desk.frames();
    desk.both(|live| {
        live.apply(ClientEvent::Disconnected {
            reason: "test".into(),
            ssh: None,
        });
    });
    desk.press("x");
    assert!(desk.notice().is_some(), "in a compact window");
    desk.click_on("input-notice");
    assert_eq!(desk.notice(), None, "a tap on it");

    let (view, cx) = desk.cx.add_window_view(|_, cx| Smoke::new(cx));
    let (_, wire) = std::sync::mpsc::channel();
    let mut desk = Desk::new(view, cx, wire);
    desk.update(|this, _, cx| {
        this.setup.busy = false;
        this.hosts_open_add(crate::shell::add_host::SheetMode::Add, "", cx);
    });
    desk.update(|this, _, cx| {
        this.setup.busy = true;
        cx.notify();
    });
    desk.press("x");
    assert!(
        desk.notice().is_some(),
        "while a job runs at the first start"
    );
}

/// A line in the log for each refused key kept the length and the rhythm of
/// what was typed on disk.
#[gpui::test]
fn a_run_of_refusals_is_one_line_in_the_log(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    desk.update(|this, _, _| {
        let refused = &mut this.input_port.refused;
        let lines = |refused: &mut crate::input_port::report::Refused, why| {
            (0..10).filter(|_| refused.count(why)).count()
        };
        assert_eq!(lines(refused, Why::NoCursor), 1);
        assert_eq!(lines(refused, Why::FieldRefused), 1, "another reason");
        assert_eq!(lines(refused, Why::FieldRefused), 0, "the same run");
    });
    desk.press("a"); // arrives
    desk.update(|this, _, _| {
        assert!(
            this.input_port.refused.count(Why::FieldRefused),
            "a new run"
        );
    });
}
