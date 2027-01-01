//! The app's shortcuts while no terminal takes keys, and Herdr's chords while
//! one is on its way.
use super::{
    support::{Desk, terminal},
    switches::{answered, slow_host},
};
use gpui::{TestAppContext, px, size};

/// A second chord behind the one that switches was typed into the program the
/// switch led to.
#[gpui::test]
fn a_chord_during_a_switch_is_not_typed(cx: &mut TestAppContext) {
    let (mut desk, release) = slow_host(cx);
    desk.update(|this, _, _| this.actions.herdr_prefix = true);
    desk.switch_to("w2:p2");
    desk.press("ctrl-b");
    desk.press("n");
    assert!(desk.notice().is_some(), "refused in silence");
    desk.press("x");
    answered(&mut desk, &release);
    assert_eq!(desk.received(), ["w2:p2:x"]);
}

/// The host's own bindings arrive between the prefix and its key. That ended
/// the prefix, and the key was typed.
#[gpui::test]
fn a_prefix_outlives_the_reading_of_the_hosts_keys(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    desk.update(|this, _, _| this.actions.herdr_prefix = true);
    desk.press("ctrl-b"); // the reading begins with it
    desk.update(|this, _, cx| this.poll_host_keys(cx));
    desk.update(|this, _, _| assert!(this.actions.host_keys.armed(), "the prefix is gone"));
    desk.press("c");
    assert_eq!(desk.received(), [""; 0], "the key was typed");
}

fn disconnect(desk: &mut Desk<'_>) {
    desk.both(|live| {
        live.apply(sheprd_client::ClientEvent::Disconnected {
            reason: "test".into(),
            ssh: None,
        });
    });
    desk.frames();
}

/// Without a connection the shortcuts are the way to another host.
#[gpui::test]
fn shortcuts_work_without_a_live_terminal(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    desk.cx.simulate_resize(size(px(1376.), px(1000.)));
    disconnect(&mut desk);
    for chord in ["cmd-shift-p", "cmd-/"] {
        desk.press(chord);
        assert!(
            desk.update(|this, _, _| this.actions.palette.is_open()),
            "{chord} did nothing"
        );
        desk.press("escape");
    }
    let sidebar = |desk: &mut Desk<'_>| desk.update(|this, _, _| this.sidebar_user_mode());
    let before = sidebar(&mut desk);
    // Command-B on Apple systems.
    let chord = desk.update(|this, _, _| {
        let rows = crate::actions::catalog(&this.terminal);
        let row = rows
            .iter()
            .find(|row| row.info.command == sheprd_commands::Command::ToggleSidebar);
        row.map(|row| row.shortcuts[0])
    });
    desk.press(chord.unwrap_or_else(|| panic!("no shortcut")));
    assert_ne!(sidebar(&mut desk), before, "the sidebar stayed as it was");
    assert_eq!(desk.notice(), None);
    // What is no shortcut is refused, and so is a paste.
    desk.press("k");
    assert!(desk.notice().is_some(), "refused in silence");
}

/// With "Command: Ctrl" and the terminal's priority Command is the terminal's
/// as long as there is one to type in.
#[gpui::test]
fn zoom_works_where_no_terminal_has_the_keys(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    desk.update(|this, _, _| {
        this.terminal.input.options.command_control = true;
        this.actions.terminal_priority = true;
    });
    let shown = |desk: &mut Desk<'_>| desk.update(|this, _, _| this.text_scale.chosen);
    let before = shown(&mut desk);
    desk.press("cmd-=");
    assert_eq!(shown(&mut desk), before, "it is the terminal's");
    disconnect(&mut desk);
    desk.press("cmd-=");
    assert_ne!(shown(&mut desk), before, "no way to zoom");
}

/// The chord that opened the palette closes it again, whatever was typed into
/// it meanwhile, and the next key is the terminal's.
#[gpui::test]
fn the_palettes_own_chord_closes_it(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    let open = |desk: &mut Desk<'_>| desk.update(|this, _, _| this.actions.palette.is_open());
    for herdr_prefix in [false, true] {
        desk.update(|this, _, _| this.actions.herdr_prefix = herdr_prefix);
        for chord in ["cmd-shift-p", "cmd-/"] {
            desk.press(chord);
            assert!(open(&mut desk), "{chord} did not open it");
            desk.press("k");
            desk.press(chord);
            assert!(!open(&mut desk), "{chord} did not close it");
            desk.press("a");
            assert_eq!(desk.received(), ["w1:p1:a"], "behind {chord}");
        }
    }
    assert_eq!(desk.notice(), None);
}
