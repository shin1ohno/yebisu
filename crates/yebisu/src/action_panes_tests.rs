//! N panes in the Herdr 2 catalog (G1/G8 of the N-pane plan): Split stays
//! available at any count, Next/Previous visit every pane and wrap, arrows
//! follow the tree's geometry, and Zoom, Close and Resize need what they
//! act on.
use super::{core_action, resize_mode_available};
use crate::core::{
    Command as CoreCommand, SessionInfo, TabInfo,
    pane_tree::{Axis, Direction, Node},
};
use sheprd_commands::Command;

fn session(tab: TabInfo) -> SessionInfo {
    SessionInfo {
        name: "default".into(),
        tabs: vec![tab],
        confirmed: true,
        core_id: None,
        statuses: Vec::new(),
        created: 0,
        doc: None,
    }
}

fn tab(panes: &[&str], focused: usize, tree: Option<Node>) -> TabInfo {
    TabInfo {
        id: "tab".into(),
        label: "1".into(),
        panes: panes.iter().map(|p| (*p).to_owned()).collect(),
        active: true,
        focused_pane: focused,
        vertical: false,
        auto_name: false,
        tree,
        zoomed: false,
        protected: false,
        blocks: Default::default(),
    }
}

/// `[ a | b / d | c ]`.
fn nested() -> Node {
    let mut tree = Node::flat(&["a", "b", "c"], false);
    assert!(tree.split("b", "d", ("pd".into(), "sd".into()), Axis::Column));
    tree
}

/// What `core_action` asks the worker for, as text (`core::Command` has no
/// `PartialEq`: it carries channels).
fn asked(command: Command, session: &SessionInfo) -> Option<String> {
    Some(match core_action(command, session).ok()? {
        CoreCommand::SplitInDirection(vertical) => format!("split {vertical}"),
        CoreCommand::ToggleZoom => "zoom".into(),
        CoreCommand::ClosePane(pane) => format!("close {pane}"),
        CoreCommand::ResizePane(direction) => format!("resize {direction:?}"),
        CoreCommand::FocusAddress(pane) => format!("focus {pane}"),
        _ => "other".into(),
    })
}

fn focus(command: Command, session: &SessionInfo) -> Option<String> {
    match core_action(command, session) {
        Ok(CoreCommand::FocusAddress(pane)) => Some(pane),
        _ => None,
    }
}

#[test]
fn split_stays_available_past_two_panes() {
    for count in [1, 2, 3, 4, 17] {
        let names = (0..count).map(|i| format!("t{i}")).collect::<Vec<_>>();
        let names = names.iter().map(String::as_str).collect::<Vec<_>>();
        let session = session(tab(&names, count - 1, None));
        for command in [Command::SplitRight, Command::SplitDown] {
            assert_eq!(
                asked(command, &session),
                Some(format!("split {}", command == Command::SplitDown)),
                "{count}"
            );
        }
    }
    // A document layout yebisu cannot change never splits.
    let mut protected = tab(&["a", "b", "c"], 0, None);
    protected.protected = true;
    assert_eq!(asked(Command::SplitRight, &session(protected)), None);
}

#[test]
fn next_and_previous_visit_every_pane_and_wrap() {
    let panes = ["a", "b", "d", "c"];
    let mut seen = Vec::new();
    let mut focused = 0;
    for _ in 0..panes.len() {
        let session = session(tab(&panes, focused, Some(nested())));
        let next = focus(Command::NextPane, &session).unwrap_or_else(|| panic!("next"));
        focused = panes
            .iter()
            .position(|p| *p == next)
            .unwrap_or_else(|| panic!("pane"));
        seen.push(next);
    }
    assert_eq!(seen, ["b", "d", "c", "a"]);
    let session = session(tab(&panes, 0, Some(nested())));
    assert_eq!(focus(Command::PreviousPane, &session).as_deref(), Some("c"));
    // One pane has nothing to visit.
    assert_eq!(
        asked(Command::NextPane, &self::session(tab(&["a"], 0, None))),
        None
    );
}

#[test]
fn arrows_follow_the_tree_and_stop_at_the_edge() {
    let panes = ["a", "b", "d", "c"];
    let at = |focused: usize, command: Command| {
        focus(command, &session(tab(&panes, focused, Some(nested()))))
    };
    assert_eq!(at(0, Command::FocusRight).as_deref(), Some("b"));
    assert_eq!(at(1, Command::FocusDown).as_deref(), Some("d"));
    assert_eq!(at(2, Command::FocusUp).as_deref(), Some("b"));
    assert_eq!(at(2, Command::FocusRight).as_deref(), Some("c"));
    assert_eq!(at(3, Command::FocusLeft).as_deref(), Some("b"));
    assert_eq!(at(0, Command::FocusLeft), None);
    assert_eq!(at(0, Command::FocusUp), None);
    // The flat two-pane tab keeps its old behaviour.
    let two = |focused, command| focus(command, &session(tab(&["a", "b"], focused, None)));
    assert_eq!(two(0, Command::FocusRight).as_deref(), Some("b"));
    assert_eq!(two(1, Command::FocusLeft).as_deref(), Some("a"));
    assert_eq!(two(0, Command::FocusDown), None);
}

#[test]
fn zoom_close_and_resize_need_what_they_act_on() {
    let one = session(tab(&["a"], 0, None));
    assert_eq!(asked(Command::Zoom, &one), None);
    assert_eq!(asked(Command::ClosePane, &one).as_deref(), Some("close a"));
    assert!(!resize_mode_available(&one));
    let four = session(tab(&["a", "b", "d", "c"], 2, Some(nested())));
    assert_eq!(asked(Command::Zoom, &four).as_deref(), Some("zoom"));
    assert_eq!(asked(Command::ClosePane, &four).as_deref(), Some("close d"));
    assert!(resize_mode_available(&four));
    // `d` has a line above it and lines on both sides of its column.
    for (command, direction) in [
        (Command::ResizeUp, Direction::Up),
        (Command::ResizeLeft, Direction::Left),
        (Command::ResizeRight, Direction::Right),
    ] {
        assert_eq!(asked(command, &four), Some(format!("resize {direction:?}")));
    }
    // A flat row has no line to move up or down.
    let row = session(tab(&["a", "b"], 0, None));
    assert_eq!(asked(Command::ResizeUp, &row), None);
    let mut zoomed = tab(&["a", "b"], 0, None);
    zoomed.zoomed = true;
    let zoomed = session(zoomed);
    assert_eq!(asked(Command::ResizeRight, &zoomed), None);
    assert!(!resize_mode_available(&zoomed));
    let mut protected = tab(&["a", "b"], 0, None);
    protected.protected = true;
    let protected = session(protected);
    assert_eq!(asked(Command::ClosePane, &protected), None);
    assert!(!resize_mode_available(&protected));
}
