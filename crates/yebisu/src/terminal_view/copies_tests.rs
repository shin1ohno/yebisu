//! Both generations put a program's copy on the pasteboard through the one
//! poll these tests drive; Herdr 2's way there is core/clipboard's.
use super::*;
use gpui::{AppContext as _, Entity, TestAppContext};
use sheprd_client::{ClientEvent, protocol::ServerMessage};

/// The daemon's message, as the Herdr 1 reader applies it.
fn message(this: &Smoke, data: &str) {
    let mut live = this
        .terminal
        .link
        .inbox
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    live.apply(ClientEvent::Message(ServerMessage::Clipboard {
        data: data.into(),
    }));
}

fn pasteboard(cx: &mut TestAppContext) -> Option<String> {
    cx.read_from_clipboard().and_then(|item| item.text())
}

fn open(cx: &mut TestAppContext) -> Entity<Smoke> {
    let view = cx.new(Smoke::new);
    view.update(cx, |this, _| {
        this.on_mac = false;
        this.grace.begin = crate::grace::seams::granted;
        this.select_host("copy-host");
        this.terminal.link.reset();
        this.terminal.open = true;
    });
    cx.write_to_clipboard(ClipboardItem::new_string("mine".into()));
    view
}

#[gpui::test]
fn a_herdr1_copy_still_reaches_the_pasteboard(cx: &mut TestAppContext) {
    let view = open(cx);
    view.update(cx, |this, cx| {
        message(this, "aGVsbG8=");
        this.poll_terminal(cx);
    });
    assert_eq!(pasteboard(cx).as_deref(), Some("hello"));
}

#[gpui::test]
fn a_copy_from_the_background_is_dropped_on_the_return(cx: &mut TestAppContext) {
    let view = open(cx);
    view.update(cx, |this, cx| {
        let generation = this.terminal.link.generation;
        this.lifecycle(AppLifecyclePhase::Inactive, cx);
        this.lifecycle(AppLifecyclePhase::Background, cx);
        // While the grace still runs the poll.
        message(this, "b25l");
        this.poll_terminal(cx);
        // While iPadOS runs nothing.
        message(this, "dHdv");
        this.lifecycle(AppLifecyclePhase::Foreground, cx);
        this.lifecycle(AppLifecyclePhase::Active, cx);
        assert_eq!(this.terminal.link.generation, generation, "a held link");
        this.poll_terminal(cx);
    });
    assert_eq!(pasteboard(cx).as_deref(), Some("mine"));
    view.update(cx, |this, cx| {
        message(this, "bmV3");
        this.poll_terminal(cx);
    });
    assert_eq!(pasteboard(cx).as_deref(), Some("new"));
}

#[gpui::test]
fn an_inactive_app_still_copies(cx: &mut TestAppContext) {
    let view = open(cx);
    view.update(cx, |this, cx| {
        this.lifecycle(AppLifecyclePhase::Inactive, cx);
        message(this, "aGVsbG8=");
        this.poll_terminal(cx);
    });
    assert_eq!(pasteboard(cx).as_deref(), Some("hello"));
}
