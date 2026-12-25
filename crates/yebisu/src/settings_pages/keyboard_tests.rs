use super::*;

#[test]
fn hint_settings_lists_full_host_labels_and_local_keys_in_both_styles() {
    let mut terminal = TerminalView::default();
    terminal.reconnect.target = "sandbox".into();
    terminal.live.connected = true;
    let mut actions = Actions::default();
    actions.host_keys.set_test_config(
        &terminal,
        "[keys]\nprefix = 'ctrl+a'\nnew_tab = ['prefix+c', 'alt+t']",
    );
    for herdr in [false, true] {
        actions.herdr_prefix = herdr;
        let rows = shortcut_rows(&terminal, &actions);
        let display = |label: &str| {
            rows.iter()
                .find(|row| row.label == label)
                .unwrap_or_else(|| panic!("missing {label}"))
                .display(herdr)
        };
        let new_tab = display("New Tab");
        if herdr {
            assert!(
                new_tab.starts_with("New Tab · ctrl+a c / alt+t"),
                "{new_tab}"
            );
        } else {
            let defaults = sheprd_commands::COMMANDS
                .iter()
                .find(|info| info.command == Command::Tab)
                .map_or(&[][..], |info| info.default_shortcuts())
                .iter()
                .map(|shortcut| actions::presentation::glyphs(shortcut))
                .collect::<Vec<_>>()
                .join(", ");
            assert!(!defaults.is_empty());
            assert!(
                new_tab.starts_with(&format!("New Tab · {defaults}")),
                "{new_tab}"
            );
        }
        assert_eq!(display("Settings"), "Settings · ⌘,");
        assert_eq!(display("Copy"), "Copy · ⌘C");
        assert_eq!(display("Paste"), "Paste · ⌘V");
        assert!(display("Command Palette (alternate shortcut)").contains("⌘/"));
        if herdr {
            assert!(display("Command Palette").starts_with("Command Palette · ⌘⇧P"));
        }
    }
    terminal.live.connected = false;
    assert!(
        shortcut_rows(&terminal, &actions)
            .iter()
            .any(|row| row.label == "New Tab" && !row.available && row.reason.is_some())
    );
}

#[test]
fn terminal_priority_over_command_control_marks_every_command_unavailable() {
    let mut terminal = TerminalView {
        open: true,
        ..TerminalView::default()
    };
    terminal.live.connected = true;
    let mut actions = Actions::default();
    for (priority, control) in [(false, false), (true, false), (false, true), (true, true)] {
        actions.terminal_priority = priority;
        terminal.input.options.command_control = control;
        let masked = priority && control;
        let rows = shortcut_rows(&terminal, &actions);
        let Some(help) = rows
            .iter()
            .find(|row| row.label == "Command Palette (alternate shortcut)")
        else {
            panic!("missing alternate shortcut");
        };
        assert_eq!(
            help.available, !masked,
            "priority={priority} control={control}"
        );
        // Settings is a native selector, never masked; the clipboard keys go
        // to the program, and their rows say so.
        for (label, plain, sent) in [
            ("Settings", "Settings · ⌘,", "Settings · ⌘,"),
            ("Copy", "Copy · ⌘C", "Copy · ⌘C (sent to the program)"),
            ("Paste", "Paste · ⌘V", "Paste · ⌘V (sent to the program)"),
        ] {
            let row = rows
                .iter()
                .find(|row| row.label == label)
                .unwrap_or_else(|| panic!("missing {label}"));
            assert_eq!(row.display(false), if masked { sent } else { plain });
        }
        for row in actions::catalog_effective(&terminal, &actions, true) {
            let page = rows
                .iter()
                .find(|page| page.label == row.label)
                .unwrap_or_else(|| panic!("missing {}", row.label));
            assert_eq!(page.available, row.available, "{}", row.label);
            assert!(!masked || !page.available, "{} stays available", row.label);
        }
    }
}

/// A Herdr prefix chord holds no ⌘: `run_shortcut` runs it under terminal
/// priority with Command as Control (L57), so Settings must not call it
/// unavailable, and the OS menu rows stay masked.
#[test]
fn herdr_prefix_chords_stay_available_under_priority_with_command_control() {
    let mut terminal = TerminalView {
        open: true,
        ..TerminalView::default()
    };
    terminal.live.connected = true;
    let mut actions = Actions {
        herdr_prefix: true,
        ..Actions::default()
    };
    for (priority, control) in [(false, false), (true, false), (false, true), (true, true)] {
        actions.terminal_priority = priority;
        terminal.input.options.command_control = control;
        let unmasked = actions::catalog_for_keys(&terminal, &actions, true);
        let rows = shortcut_rows(&terminal, &actions);
        assert!(rows.iter().any(|row| {
            row.label == "Command Palette (alternate shortcut)"
                && row.available == !(priority && control)
        }));
        for row in &unmasked {
            let page = rows
                .iter()
                .find(|page| page.label == row.label)
                .unwrap_or_else(|| panic!("missing {}", row.label));
            let app_key = row.info.command == Command::Palette
                || Step::for_command(row.info.command).is_some();
            let app_key_masked = app_key && priority && control;
            assert_eq!(
                page.shortcut_eligible,
                catalog_availability(&terminal, row) && !app_key_masked
            );
            assert_eq!(page.available, row.available && !(priority && control));
        }
        // The mask is the only thing under test, so something stays available.
        assert!(
            unmasked.iter().any(|row| row.available),
            "priority={priority} control={control}"
        );
        // The OS menu has no chord to run: priority still masks every row.
        let menu_masked = priority && control;
        assert!(
            actions::catalog_effective(&terminal, &actions, true)
                .iter()
                .all(|row| !menu_masked || !row.available)
        );
    }
    // Focus is the one condition left for a chord; the page assumes it.
    assert!(
        actions::catalog_for_keys(&terminal, &actions, false)
            .iter()
            .all(|row| !row.available)
    );
}

fn catalog_availability(terminal: &TerminalView, row: &actions::Action) -> bool {
    actions::catalog(terminal)
        .iter()
        .find(|catalog| catalog.label == row.label)
        .is_some_and(|catalog| catalog.available)
}

/// Shift-Command-L is off in the Herdr prefix style, which has the host's own
/// key for it, on both Herdrs: the page names the key that works.
#[test]
fn the_sidebars_key_is_the_one_of_the_style_in_use() {
    let mut terminal = TerminalView {
        open: true,
        ..TerminalView::default()
    };
    terminal.reconnect.target = "sandbox".into();
    terminal.live.connected = true;
    let mut actions = Actions::default();
    actions
        .host_keys
        .set_test_config(&terminal, "[keys]\nprefix = 'ctrl+a'");
    let shown = |terminal: &TerminalView, actions: &Actions| {
        let mut rows = shortcut_rows(terminal, actions).into_iter();
        let row = rows.find(|row| row.label == "Go through the sidebar");
        row.unwrap_or_else(|| panic!("the row")).shortcuts
    };
    assert_eq!(shown(&terminal, &actions), ["⇧⌘L"]);
    actions.herdr_prefix = true;
    assert_eq!(shown(&terminal, &actions), ["ctrl+a w"]);
    let command = Command::WorkspacePicker;
    let labels = actions.host_shortcut_labels(&terminal, command);
    terminal.core_mode = true;
    assert_eq!(actions.host_shortcut_labels(&terminal, command), labels);
}
