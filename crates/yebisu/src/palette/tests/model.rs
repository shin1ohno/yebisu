use crate::{
    actions::{self, availability::UnavailableReason},
    palette::model::{BrowseRow, browse, rank_matches},
    terminal_view::TerminalView,
};
use sheprd_commands::Command;

#[test]
fn rank_matches_like_a() {
    let terminal = TerminalView {
        open: true,
        ..TerminalView::default()
    };
    let mut rows = actions::catalog(&terminal);
    let real = rank_matches(&rows, "  NeW   TaB  ");
    assert_eq!(
        real.first().map(|index| rows[*index].info.command),
        Some(Command::Tab)
    );
    let left = rows
        .iter()
        .position(|row| row.info.command == Command::FocusLeft);
    let right = rows
        .iter()
        .position(|row| row.info.command == Command::FocusRight);
    let (Some(left), Some(right)) = (left, right) else {
        panic!("focus commands missing")
    };
    rows[left].available = true;
    rows[right].available = true;
    let tied = rank_matches(&rows, "focus");
    let Some(left_rank) = tied.iter().position(|index| *index == left) else {
        panic!("left missing")
    };
    let Some(right_rank) = tied.iter().position(|index| *index == right) else {
        panic!("right missing")
    };
    assert_eq!(
        left_rank < right_rank,
        left < right,
        "equal scores keep catalog order"
    );
    let Some(prefix) = rows
        .iter()
        .position(|row| row.info.command == Command::CloseTab)
    else {
        panic!("Close Tab missing");
    };
    let Some(words) = rows
        .iter()
        .position(|row| row.info.command == Command::NextTab)
    else {
        panic!("Next Tab missing");
    };
    rows[prefix].label = "Tab action".into();
    rows[prefix].available = false;
    rows[words].label = "Next tab".into();
    rows[words].available = true;
    let Some(substring) = rows
        .iter()
        .position(|row| row.info.command == Command::PreviousTab)
    else {
        panic!("Previous Tab missing")
    };
    rows[substring].label = "Stability".into();
    rows[substring].available = true;
    let ranked = rank_matches(&rows, "  TaB ");
    let Some(prefix_rank) = ranked.iter().position(|index| *index == prefix) else {
        panic!("prefix missing")
    };
    let Some(word_rank) = ranked.iter().position(|index| *index == words) else {
        panic!("word missing")
    };
    assert!(prefix_rank < word_rank, "score precedes availability");
    let Some(substring_rank) = ranked.iter().position(|index| *index == substring) else {
        panic!("substring missing")
    };
    assert!(word_rank < substring_rank, "word prefix precedes substring");
    assert_eq!(rank_matches(&rows, "next ta").first(), Some(&words));
    assert!(rank_matches(&rows, "not-a-command-at-all").is_empty());
}

#[test]
fn browse_groups_and_missing_tabs() {
    let terminal = TerminalView {
        open: true,
        ..TerminalView::default()
    };
    for count in [1usize, 3, 9] {
        let mut rows = actions::catalog(&terminal);
        for row in &mut rows {
            if let Command::TabNumber(number) = row.info.command {
                row.available = false;
                row.unavailable_reason = if usize::from(number) > count {
                    Some(UnavailableReason::MissingTab { number, count })
                } else {
                    Some(UnavailableReason::Disconnected)
                };
            }
        }
        let grouped = browse(&rows);
        assert!(grouped.windows(2).all(|pair| pair[0].0 <= pair[1].0));
        let mut folded = 0;
        let all: Vec<_> = grouped
            .iter()
            .flat_map(|(_, row)| match row {
                BrowseRow::Command(index) => vec![*index],
                BrowseRow::MissingTabs {
                    members,
                    count: actual,
                } => {
                    assert_eq!(*actual, count);
                    assert_eq!(members.len(), 9 - count);
                    folded += 1;
                    members.clone()
                }
            })
            .collect();
        assert_eq!(folded, usize::from(count < 9));
        assert_eq!(
            all.len(),
            rows.iter()
                .filter(|row| row.info.command != Command::Palette)
                .count()
        );
        let unique: std::collections::BTreeSet<_> = all.iter().copied().collect();
        assert_eq!(unique.len(), all.len());
        let mut expected = vec![
            (0, Command::Tab),
            (0, Command::CloseTab),
            (0, Command::NextTab),
            (0, Command::PreviousTab),
            (0, Command::RenameTab),
        ];
        expected.extend((1..=9).map(|number| (0, Command::TabNumber(number))));
        expected.extend([
            (1, Command::SplitRight),
            (1, Command::SplitDown),
            (1, Command::ClosePane),
            (1, Command::NextPane),
            (1, Command::PreviousPane),
            (1, Command::FocusLeft),
            (1, Command::FocusRight),
            (1, Command::FocusUp),
            (1, Command::FocusDown),
            (1, Command::Zoom),
            (1, Command::RenamePane),
            (1, Command::ResizeMode),
            (1, Command::ResizeLeft),
            (1, Command::ResizeRight),
            (1, Command::ResizeUp),
            (1, Command::ResizeDown),
            (2, Command::Workspace),
            (2, Command::RenameWorkspace),
            (2, Command::Find),
            (2, Command::ToggleSidebar),
            (2, Command::IncreaseFontSize),
            (2, Command::DecreaseFontSize),
            (2, Command::ResetFontSize),
            (2, Command::NextAgent),
            (2, Command::PreviousAgent),
        ]);
        let actual: Vec<_> = grouped
            .iter()
            .flat_map(|(group, row)| {
                let indexes: Vec<_> = match row {
                    BrowseRow::Command(index) => vec![*index],
                    BrowseRow::MissingTabs { members, .. } => members.clone(),
                };
                indexes
                    .into_iter()
                    .map(|index| (*group, rows[index].info.command))
            })
            .collect();
        assert_eq!(actual, expected, "prototype group and command order");
        for number in 1..=count as u8 {
            assert!(grouped.iter().any(|(_, row)| matches!(row, BrowseRow::Command(index) if rows[*index].info.command == Command::TabNumber(number))), "present but disconnected tab {number} was folded");
        }
        for number in (count + 1)..=9 {
            let Some(row) = rows
                .iter()
                .find(|row| row.info.command == Command::TabNumber(number as u8))
            else {
                panic!("tab missing")
            };
            assert!(
                rank_matches(&rows, &row.label)
                    .iter()
                    .any(|index| rows[*index].info.command == Command::TabNumber(number as u8)),
                "search lost tab {number}"
            );
        }
    }
}

#[gpui::test]
fn available_total_uses_unfiltered_catalog(cx: &mut gpui::TestAppContext) {
    use gpui::EntityInputHandler;
    for core in [false, true] {
        let (view, cx, wire) = super::support::connected(cx, core);
        cx.simulate_keystrokes("cmd-shift-p");
        cx.run_until_parked();
        let before = cx.update(|window, cx| {
            let smoke = view.read(cx);
            let rows = smoke.palette_catalog();
            let expected_total = rows
                .iter()
                .filter(|row| row.info.command != Command::Palette)
                .count();
            let expected_available = rows
                .iter()
                .filter(|row| row.info.command != Command::Palette && row.available)
                .count();
            let qa = smoke.palette_qa(window);
            assert_eq!(qa["total"], expected_total);
            assert_eq!(qa["available"], expected_available);
            (expected_total, expected_available)
        });
        let field = view.read_with(cx, |this, _| {
            let Some(session) = this.actions.palette.session.as_ref() else {
                panic!("palette did not open")
            };
            session.field.clone()
        });
        cx.update(|window, cx| {
            field.update(cx, |field, cx| {
                field.replace_text_in_range(None, "next", window, cx)
            });
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            let qa = view.read(cx).palette_qa(window);
            assert_eq!(qa["query"], "next");
            assert_eq!(qa["total"], before.0);
            assert_eq!(qa["available"], before.1);
            assert!(qa["matching"].as_u64().is_some_and(|n| n < before.0 as u64));
            assert_eq!(qa["session"], qa["painted_session"]);
        });
        assert!(!wire.observed_contains("next"));
    }
}

/// The words a person has for a command find it, after the commands whose
/// own name says them.
#[test]
fn issue_1163_the_sidebar_is_found_by_other_words() {
    let terminal = TerminalView {
        open: true,
        ..TerminalView::default()
    };
    let rows = actions::catalog(&terminal);
    let first = |query: &str| {
        let ranked = rank_matches(&rows, query);
        ranked.first().map(|index| rows[*index].info.command)
    };
    for query in [
        "hide sidebar",
        "show sidebar",
        "panel",
        "Show Panel",
        "sidebar",
    ] {
        assert_eq!(first(query), Some(Command::ToggleSidebar), "{query}");
    }
    assert_eq!(first("new tab"), Some(Command::Tab));
    assert_eq!(first("space"), Some(Command::Workspace), "its own name");
    assert_eq!(first("search"), Some(Command::Find));
    assert_eq!(first("maximize"), Some(Command::Zoom));
    assert_eq!(first("hide tab"), None);
}
