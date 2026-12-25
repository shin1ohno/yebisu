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

/// The new focus is known before its frame: for a moment typing has no
/// destination at all. The rest of the line still waits.
#[test]
fn issue_883_a_frame_that_comes_later_does_not_end_the_guard() {
    let mut input = typing();
    let mut live = at(7, "w1:p1", None);
    let next = at(8, "w1:p9", None);
    let snapshot = next.snapshot.unwrap_or_else(|| panic!("snapshot"));
    live.apply(ClientEvent::Snapshot(snapshot));
    input.sync(&live, 1, None);
    assert_eq!(target(&input), None, "no frame of the new pane yet");
    assert!(input.commit("ne").is_none());
    live.apply(ClientEvent::Surface(Arc::new(mock_peer::surface(8))));
    input.sync(&live, 1, None);
    assert_eq!(target(&input), Some(InputTarget::Pane("w1:p9".into())));
    assert_eq!(input.held_until_tap(), Some(FOCUS_TAKEN));
    assert!(input.commit("ne").is_none(), "typed into the new pane");
}

/// Someone who looks through the candidates types nothing for a while, and
/// is still in the middle of a word.
#[test]
fn issue_883_an_open_composition_is_typing_however_old() {
    let mut input = typing();
    input.mark("かな", None);
    input.typed_at = Instant::now().checked_sub(TYPING * 2);
    input.sync(&at(8, "w1:p9", None), 1, None);
    assert_eq!(input.held_until_tap(), Some(FOCUS_TAKEN));
    assert!(
        input.commit("仮名").is_none(),
        "committed into the new pane"
    );
}

/// The hold ends without a tap when the typing can only be meant for the
/// pane in use: the one typed into, or one this iPad chose.
#[test]
fn issue_883_the_hold_ends_where_the_typing_is_meant() {
    let mut input = typing();
    input.sync(&at(8, "w1:p9", None), 1, None);
    assert_eq!(input.held_until_tap(), Some(FOCUS_TAKEN));
    // A sheet that opens and closes chooses no pane.
    input.detach();
    input.sync(&at(8, "w1:p9", None), 1, None);
    assert_eq!(input.held_until_tap(), Some(FOCUS_TAKEN));
    input.sync(&at(9, "w1:p1", None), 1, None);
    assert_eq!(input.held_until_tap(), None);
    let rest = input.commit("ne").unwrap_or_else(|| panic!("held"));
    assert_eq!(rest.destination.target, InputTarget::Pane("w1:p1".into()));

    // The fixture's pane under another id stands for the user's new one.
    let third = |revision| {
        let mut live = at(revision, "w1:p7", None);
        if let Some(snapshot) = &mut live.snapshot {
            let snapshot = Arc::make_mut(snapshot);
            let mut pane = snapshot.panes[0].clone();
            pane.pane_id = "w1:p7".into();
            snapshot.panes.push(pane);
        }
        live
    };
    for (own, held) in [(true, None), (false, Some(FOCUS_TAKEN))] {
        let mut input = typing();
        input.sync(&at(8, "w1:p9", None), 1, None);
        if own {
            input.detach();
            input.guards_focus = true;
            input.sync(&at(8, "w1:p9", None), 1, None);
        }
        input.sync(&third(9), 1, None);
        assert_eq!(input.held_until_tap(), held, "own command: {own}");
    }
    // A field that closed under the user still needs its tap (#270).
    let mut input = typing();
    input.hold_until_tap("The name field closed");
    input.sync(&at(8, "w1:p9", None), 1, None);
    input.sync(&at(9, "w1:p1", None), 1, None);
    assert_eq!(input.held_until_tap(), Some("The name field closed"));
}
