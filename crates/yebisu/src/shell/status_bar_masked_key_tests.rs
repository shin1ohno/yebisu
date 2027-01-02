//! #150: no hint names a key that goes to the program. With Command as Ctrl
//! and terminal priority, ⌘B, ⌘T and ⌘C are the program's keys.
use super::*;
use std::sync::Arc;

#[gpui::test]
fn issue_150_hints_name_only_keys_that_work(cx: &mut gpui::TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    view.update(cx, |this, _| {
        this.handoff.selection = Some(crate::handoff::Selection {
            frame: Arc::new(crate::mock_peer::surface(7).frame),
            anchor: (1, 2),
            end: (6, 2),
            dragging: false,
        });
        for (command_control, terminal_priority) in
            [(false, false), (false, true), (true, false), (true, true)]
        {
            this.terminal.input.options.command_control = command_control;
            this.actions.terminal_priority = terminal_priority;
            let works = !(command_control && terminal_priority);
            let state = this.chrome_state();
            assert_eq!(
                this.current_status_bar_model(&state).sidebar_label,
                if works {
                    "Expand sidebar ⌘B"
                } else {
                    "Expand sidebar"
                }
            );
            assert_eq!(
                this.selection_status(usize::MAX).as_deref(),
                Some(if works {
                    "Selected 3 characters · ⌘C copies · Typing is paused until you cancel the selection"
                } else {
                    "Selected 3 characters · Typing is paused until you cancel the selection"
                })
            );
            // The overflow menu's rows ask the same question.
            assert_eq!(
                this.actions
                    .first_shortcut(&this.terminal, Command::Tab, "⌘T")
                    .is_some(),
                works
            );
        }
    });
}

/// The Herdr chords hold no ⌘, so terminal priority does not hide them.
#[test]
fn issue_150_a_herdr_chord_stays_named_under_terminal_priority() {
    let mut terminal = crate::terminal_view::TerminalView::default();
    terminal.reconnect.target = "sandbox".into();
    terminal.live.connected = true;
    terminal.input.options.command_control = true;
    let mut actions = crate::actions::Actions {
        herdr_prefix: true,
        terminal_priority: true,
        ..Default::default()
    };
    actions
        .host_keys
        .set_test_config(&terminal, "[keys]\ntoggle_sidebar = 'alt+b'");
    assert_eq!(sidebar_label(&terminal, &actions), "Expand sidebar alt+b");
}
