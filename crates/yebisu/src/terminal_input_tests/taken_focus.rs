//! herdr-app #883 on Herdr 1: another client's new pane takes the focus
//! while the user types.
use super::*;

/// The fixture's session with a second pane, `focused` in use.
fn at(revision: u64, focused: &str, closed: Option<&str>) -> Live {
    let mut snapshot: ClientShellSnapshot =
        serde_json::from_str(mock_peer::SNAPSHOT).unwrap_or_else(|e| panic!("fixture: {e}"));
    snapshot.revision = revision;
    let mut second = snapshot.panes[0].clone();
    second.pane_id = "w1:p9".into();
    snapshot.panes.push(second);
    snapshot
        .panes
        .retain(|pane| Some(pane.pane_id.as_str()) != closed);
    snapshot.focused_pane_id = Some(focused.into());
    let mut live = Live::default();
    live.connected = true;
    live.apply(ClientEvent::Snapshot(Arc::new(snapshot)));
    live.apply(ClientEvent::Surface(Arc::new(mock_peer::surface(revision))));
    live
}

fn typing() -> TerminalInput {
    let mut input = TerminalInput {
        guards_focus: true,
        ..TerminalInput::default()
    };
    input.sync(&at(7, "w1:p1", None), 1, None);
    let typed = input.commit("half a li");
    assert!(typed.is_some_and(|typed| input.queue(typed)));
    input
}

fn target(input: &TerminalInput) -> Option<InputTarget> {
    input.destination.as_ref().map(|to| to.target.clone())
}

#[test]
fn issue_883_the_rest_of_a_line_does_not_go_to_a_pane_another_client_opened() {
    let mut input = typing();
    input.sync(&at(8, "w1:p9", None), 1, None);
    assert_eq!(target(&input), Some(InputTarget::Pane("w1:p9".into())));
    assert!(input.commit("ne").is_none(), "typed into the new pane");
    assert!(input.key_down(&key("enter", false), false).is_none());
    assert_eq!(input.held_until_tap(), Some(FOCUS_TAKEN));
    // A tap on the terminal says that the new pane is meant.
    input.fresh_gesture();
    assert!(input.commit("ls").is_some());
}

#[test]
fn issue_883_a_composition_counts_as_typing() {
    let mut input = TerminalInput {
        guards_focus: true,
        ..TerminalInput::default()
    };
    input.sync(&at(7, "w1:p1", None), 1, None);
    input.mark("かな", None);
    input.sync(&at(8, "w1:p9", None), 1, None);
    assert_eq!(input.held_until_tap(), Some(FOCUS_TAKEN));
}

#[test]
fn issue_883_a_focus_the_user_can_expect_takes_the_typing() {
    let next = at(8, "w1:p9", None);
    // The user's own command, whose new pane shows after its answer.
    let mut own = typing();
    own.detach();
    own.guards_focus = true;
    own.sync(&at(7, "w1:p1", None), 1, None);
    own.sync(&next, 1, None);
    // The pane typed into closed.
    let mut closed = typing();
    closed.sync(&at(8, "w1:p9", Some("w1:p1")), 1, None);
    // Not typing any more.
    let mut idle = typing();
    idle.typed_at = Instant::now().checked_sub(TYPING);
    idle.sync(&next, 1, None);
    // Herdr 2: the iPad keeps its own focus.
    let mut core = typing();
    core.guards_focus = false;
    core.sync(&next, 1, None);
    for (name, mut input) in [
        ("own", own),
        ("closed", closed),
        ("idle", idle),
        ("core", core),
    ] {
        assert_eq!(target(&input), Some(InputTarget::Pane("w1:p9".into())));
        assert_eq!(input.held_until_tap(), None, "{name}");
        assert!(input.commit("ls").is_some(), "{name}");
    }
}
