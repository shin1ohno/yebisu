//! The field across a reconnect (#270, #143 D13): going to another app and
//! back pauses the connection and dials a new one. The same boot keeps the
//! field and its text, and a commit goes to the new connection. Another boot
//! or a missing object ends it: the field says so and stays until the person
//! closes it, so nothing typed for a name reaches the terminal.
use super::*;
use crate::{
    board::snapshot,
    input_port::tests::support::{self, Desk},
    mock_peer,
};
use gpui::AppLifecyclePhase;
use yebisu_input::FieldEvent;

/// Home: the app goes to the background (the connection pauses). Manual
/// reconnect, so the return does not dial a real host.
fn away(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    view.update(cx, |this, cx| {
        this.terminal.reconnect.automatic = false;
        this.lifecycle(AppLifecyclePhase::Background, cx);
    });
    draw(view, cx);
}

/// Back: the app is active again and a new connection (a new generation)
/// reaches the private peer, whose boot is `boot-v1` again.
fn back(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Receipts {
    view.update(cx, |this, cx| this.lifecycle(AppLifecyclePhase::Active, cx));
    draw(view, cx);
    let (client, receipts) = mock_peer::connect_recorded(1).unwrap_or_else(|e| panic!("peer: {e}"));
    view.update(cx, |this, _| {
        let generation = this.terminal.link.reset();
        this.terminal.link.install(generation, Ok(client));
    });
    wait(
        view,
        cx,
        "the new connection did not become ready",
        |this| this.terminal.live.surface.is_some() && snapshot(&this.terminal.live).is_some(),
    );
    draw(view, cx);
    sent(view, &receipts, cx);
    receipts
}

/// The field is open with the text it had.
#[track_caller]
fn kept(view: &Entity<Smoke>, cx: &mut VisualTestContext, text: &str, when: &str) {
    assert_eq!(
        (phase(view, cx), typed(view, cx).as_deref()),
        (Some(Phase::Open), Some(text)),
        "{when} (status {:?})",
        status(view, cx)
    );
}

/// The boot the field was opened on is not the one the host runs now.
fn restarted(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    view.update(cx, |this, _| {
        if let Some(session) = this.shell.rename.session.as_mut() {
            session.target.boot = "boot-before-restart".into();
        }
    });
}

fn terminal_status(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> String {
    view.read_with(cx, |this, _| this.terminal_status())
}

#[gpui::test]
fn same_boot_reconnect_keeps_field(cx: &mut gpui::TestAppContext) {
    let (view, _receipts, cx) = terminal(cx);
    opened(&view, cx, space("w1"), RenameAnchor::SpaceRow);
    away(&view, cx);
    kept(&view, cx, "repo", "in the background");
    let receipts = back(&view, cx);
    kept(&view, cx, "repo", "after the same-boot reconnect");
    view.read_with(cx, |this, _| {
        let target = this.shell.rename.session.as_ref().map(|s| s.target.clone());
        assert_eq!(
            target.map(|t| (t.generation, t.boot)),
            Some((this.terminal.link.generation, "boot-v1".into())),
            "the target did not move to the new connection of its boot"
        );
    });
    assert!(
        renames(&view, &receipts, cx).is_empty(),
        "the reconnect sent a rename"
    );
}

#[gpui::test]
fn commit_after_same_boot_reconnect(cx: &mut gpui::TestAppContext) {
    let (view, _receipts, cx) = terminal(cx);
    opened(&view, cx, space("w2"), RenameAnchor::SpaceRow);
    insert(&view, cx, "ab");
    away(&view, cx);
    kept(&view, cx, "ab", "in the background");
    let receipts = back(&view, cx);
    insert(&view, cx, "cd");
    cx.simulate_keystrokes("enter");
    assert_eq!(
        renames(&view, &receipts, cx),
        [r#"workspace.rename {"workspace_id":"w2","label":"abcd"}"#],
        "the commit did not reach the new connection for the space (status {:?})",
        status(&view, cx)
    );
}

#[gpui::test]
fn commit_while_away_refused(cx: &mut gpui::TestAppContext) {
    let (view, receipts, cx) = terminal(cx);
    renames(&view, &receipts, cx);
    opened(&view, cx, space("w1"), RenameAnchor::SpaceRow);
    away(&view, cx);
    kept(&view, cx, "repo", "in the background");
    commit(&view, cx, "abcd");
    assert_eq!(
        status(&view, cx),
        "Rename failed: SSH operation failed: Not connected"
    );
    let receipts = back(&view, cx);
    assert!(
        renames(&view, &receipts, cx).is_empty(),
        "a commit made while away was sent after the return"
    );
}

#[gpui::test]
fn commit_refused_when_target_gone(cx: &mut gpui::TestAppContext) {
    let (view, _receipts, cx) = terminal(cx);
    opened(&view, cx, space("w1"), RenameAnchor::SpaceRow);
    away(&view, cx);
    kept(&view, cx, "repo", "in the background");
    // The space is not in the new connection's snapshot.
    view.update(cx, |this, _| {
        if let Some(session) = this.shell.rename.session.as_mut() {
            session.target.object = space("w-closed");
        }
    });
    let receipts = back(&view, cx);
    assert_eq!(
        phase(&view, cx),
        Some(Phase::Ended("This space was closed."))
    );
    commit(&view, cx, "abcd");
    assert!(
        renames(&view, &receipts, cx).is_empty(),
        "a rename was sent for a space that is gone"
    );
}

/// Return before any frame noticed that the object went: it is refused, and
/// the status says why.
#[gpui::test]
fn commit_refused_before_a_frame_saw_the_end(cx: &mut gpui::TestAppContext) {
    let (view, receipts, cx) = terminal(cx);
    renames(&view, &receipts, cx);
    opened(&view, cx, space("w2"), RenameAnchor::SpaceRow);
    insert(&view, cx, "abcd");
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            if let Some(session) = this.shell.rename.session.as_mut() {
                session.target.object = space("w-closed");
            }
            this.rename_field_event(FieldEvent::Submit(false), window, cx);
            assert!(!this.rename_open());
            assert_eq!(
                this.terminal.live.status,
                "Rename failed: SSH operation failed: This space was closed."
            );
        })
    });
    assert!(renames(&view, &receipts, cx).is_empty());
}

/// Another boot: the target stays on its connection, the field says why it
/// can send nothing, and Return closes it.
#[gpui::test]
fn boot_change_ends_field(cx: &mut gpui::TestAppContext) {
    let (view, _receipts, cx) = terminal(cx);
    opened(&view, cx, space("w1"), RenameAnchor::SpaceRow);
    away(&view, cx);
    kept(&view, cx, "repo", "in the background");
    restarted(&view, cx);
    let receipts = back(&view, cx);
    assert_eq!(
        phase(&view, cx),
        Some(Phase::Ended("This space was closed."))
    );
    view.read_with(cx, |this, _| {
        let session = this.shell.rename.session.as_ref();
        assert_ne!(
            session.map(|s| s.target.generation),
            Some(this.terminal.link.generation),
            "the target moved to a connection of another boot"
        );
    });
    assert!(cx.debug_bounds("rename-hint").is_some(), "says nothing");
    // The connection's own status replaced the text; the field keeps it.
    assert_eq!(
        terminal_status(&view, cx),
        "This space was closed. · press Return or tap the terminal to type there"
    );
    commit(&view, cx, "ship");
    assert_eq!(phase(&view, cx), None);
    assert!(renames(&view, &receipts, cx).is_empty());
}

/// The object goes while the field is up, as a rename test host shows it.
fn ended(cx: &mut gpui::TestAppContext) -> Desk<'_> {
    let mut desk = support::terminal(cx);
    let view = desk.view.clone();
    opened(&view, desk.cx, space("w2"), RenameAnchor::SpaceRow);
    desk.press("a");
    view.update(desk.cx, |this, _| {
        if let Some(session) = this.shell.rename.session.as_mut() {
            session.target.object = space("w-closed");
        }
    });
    draw(&view, desk.cx);
    assert_eq!(
        phase(&view, desk.cx),
        Some(Phase::Ended("This space was closed.")),
        "fixture"
    );
    desk
}

/// The #270 report: the field closed during a reconnect, then `cd` reached
/// the shell. The field keeps the cursor, so `cd` goes into it, until the
/// person closes it: then the next key is the terminal's, without a tap.
#[gpui::test]
fn typing_after_the_end_follows_the_cursor(cx: &mut gpui::TestAppContext) {
    for close in ["enter", "escape"] {
        let mut desk = ended(cx);
        let view = desk.view.clone();
        desk.press("c");
        desk.insert("d");
        assert_eq!(typed(&view, desk.cx).as_deref(), Some("acd"));
        assert_eq!(desk.received(), [""; 0], "it reached the terminal");
        desk.press(close);
        assert_eq!(phase(&view, desk.cx), None, "{close}");
        desk.press("z");
        assert_eq!(desk.received(), ["w1:p1:z"], "{close}");
    }
}

/// A tap anywhere closes the ended field, on the field too.
#[gpui::test]
fn a_tap_closes_an_ended_field(cx: &mut gpui::TestAppContext) {
    for on_field in [true, false] {
        let mut desk = ended(cx);
        if on_field {
            desk.click_on("rename-field");
        } else {
            desk.click_terminal();
        }
        let view = desk.view.clone();
        assert_eq!(phase(&view, desk.cx), None);
        desk.press("z");
        assert_eq!(desk.received(), ["w1:p1:z"]);
    }
}
