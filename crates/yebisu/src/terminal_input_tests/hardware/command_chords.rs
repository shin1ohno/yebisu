//! Command chords that are not the program's: a Copy with nothing selected
//! (#866) and the system's Control-Command chords (#1356).
use super::*;
use window::{bytes, commit, events, herdr1, herdr2, keystroke, lift, press};

fn keep(cx: &mut gpui::VisualTestContext) {
    cx.write_to_clipboard(gpui::ClipboardItem::new_string("keep".into()));
}

fn copy_five_times(view: &gpui::Entity<crate::app::Smoke>, cx: &mut gpui::VisualTestContext) {
    for _ in 0..5 {
        press(view, cx, keystroke("cmd-c", Some("c")), false);
        lift(cx, keystroke("cmd-c", Some("c")));
    }
    let clipboard = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(clipboard.as_deref(), Some("keep"));
    view.read_with(cx, |this, _| assert_eq!(this.handoff.clipboard_writes, 0));
}

#[gpui::test]
fn issue_866_copy_with_nothing_selected_types_no_c(cx: &mut TestAppContext) {
    let (view, cx, receipts) = herdr1(cx, true);
    keep(cx);
    copy_five_times(&view, cx);
    assert_eq!(events(&view, cx, &receipts), []);
    view.update(cx, |this, _| this.terminal.link.pause());

    let (view, cx, receipts) = herdr2(cx, true);
    keep(cx);
    copy_five_times(&view, cx);
    assert_eq!(bytes(&view, cx, &receipts), b"");
}

#[gpui::test]
fn issue_1356_the_emoji_chord_passes_and_the_emoji_is_typed(cx: &mut TestAppContext) {
    let (view, cx, receipts) = herdr1(cx, false);
    for terminal_priority in [false, true] {
        view.update(cx, |this, _| {
            this.terminal.input.options.command_control = true;
            this.actions.terminal_priority = terminal_priority;
        });
        // No text here: what UIKit does with the chord is the device's.
        let chord = keystroke("ctrl-cmd-space", None);
        assert!(
            !press(&view, cx, chord.clone(), false),
            "the chord stopped before UIKit"
        );
        lift(cx, chord);
        commit(&view, cx, "😀");
    }
    assert_eq!(committed(events(&view, cx, &receipts)), "😀😀");
}

/// The app's own chord `base`, as its keyboard reports it here: Linux, where
/// these tests run too, has other defaults, and a shifted symbol comes as the
/// character it makes, without Shift.
fn app_chord(base: &'static str) -> Keystroke {
    let mut chord = keystroke(sheprd_commands::platform_default(base), None);
    let shifted = match chord.key.as_str() {
        "[" => "{",
        "]" => "}",
        _ => return chord,
    };
    if chord.modifiers.shift {
        chord.key = shifted.into();
        chord.modifiers.shift = false;
    }
    chord
}

/// With Command as Control these chords are the program's, as they were
/// before Back, Forward, New Worktree and Reopen had a key: ⌘[ is Escape,
/// whoever comes first (#1653).
#[gpui::test]
fn issue_1653_command_as_control_keeps_escape_and_its_neighbours(cx: &mut TestAppContext) {
    let (view, cx, receipts) = herdr2(cx, false);
    for (herdr_prefix, terminal_priority) in
        [(false, false), (false, true), (true, false), (true, true)]
    {
        view.update(cx, |this, _| {
            this.terminal.input.options.command_control = true;
            this.actions.herdr_prefix = herdr_prefix;
            this.actions.terminal_priority = terminal_priority;
        });
        for chord in ["cmd-[", "cmd-]", "cmd-n", "cmd-shift-t"] {
            press(&view, cx, keystroke(chord, None), false);
            lift(cx, keystroke(chord, None));
        }
        let sent = bytes(&view, cx, &receipts);
        // Copy mode's ⌘⇧C is Control-Shift-C; where the Linux defaults rule,
        // no command has that key, so the keys themselves are asked too.
        view.read_with(cx, |this, _| {
            let rows = crate::actions::catalog(&this.terminal);
            let copies = rows
                .iter()
                .find(|row| row.info.command == sheprd_commands::Command::CopyMode);
            assert!(copies.is_some_and(|row| row.shortcuts.is_empty()));
        });
        let which = format!("prefix {herdr_prefix}, priority {terminal_priority}");
        assert_eq!(sent, b"\x1b\x1d\x0e\x14", "{which}");
        for chord in ["cmd-[", "cmd-]", "cmd-n", "cmd-shift-t"] {
            press(&view, cx, app_chord(chord), false);
            lift(cx, app_chord(chord));
            let sent = bytes(&view, cx, &receipts);
            assert_ne!(sent, b"", "{chord} stayed with the app, {which}");
        }
    }
    // Command as Command: the app's.
    view.update(cx, |this, _| {
        this.terminal.input.options.command_control = false;
        this.actions.herdr_prefix = false;
        this.actions.terminal_priority = false;
    });
    for chord in ["cmd-[", "cmd-]", "cmd-n", "cmd-shift-t"] {
        press(&view, cx, app_chord(chord), false);
        lift(cx, app_chord(chord));
        assert_eq!(bytes(&view, cx, &receipts), b"", "{chord}");
    }
}

/// An App Store review of a rival: Command-Period was Esc on a keyboard
/// without that key and stopped being it. One press is one Esc, released with
/// its key; with Command as Ctrl the chord is the program's.
#[gpui::test]
fn review_8578222960_command_period_is_escape(cx: &mut TestAppContext) {
    let (view, cx, receipts) = herdr1(cx, true);
    let chord = || keystroke("cmd-.", Some("."));
    assert!(
        press(&view, cx, chord(), false),
        "UIKit would type a period"
    );
    lift(cx, chord());
    let keys = events(&view, cx, &receipts);
    let seen = keys.iter().map(|event| match event {
        ClientPaneInputEvent::Key {
            code,
            modifiers,
            kind,
            ..
        } => (code.clone(), *modifiers, *kind),
        other => panic!("unexpected {other:?}"),
    });
    assert_eq!(
        seen.collect::<Vec<_>>(),
        [
            (ClientKeyCode::Esc, 0, ClientKeyKind::Press),
            (ClientKeyCode::Esc, 0, ClientKeyKind::Release),
        ]
    );
    view.update(cx, |this, _| this.terminal.link.pause());

    let (view, cx, receipts) = herdr2(cx, false);
    press(&view, cx, chord(), false);
    lift(cx, chord());
    assert_eq!(bytes(&view, cx, &receipts), b"\x1b");
    view.update(cx, |this, _| {
        this.terminal.input.options.command_control = true;
    });
    press(&view, cx, chord(), false);
    lift(cx, chord());
    assert_ne!(bytes(&view, cx, &receipts), b"\x1b", "Command is Ctrl");
}
