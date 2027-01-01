use super::*;
use crate::import::test_support::{ok, some};
use std::os::unix::fs::PermissionsExt;

fn cursor(n: u8, title: &str) -> Cursor {
    let mut cursor = Cursor {
        uid: Some(TerminalUid([n; 16])),
        seen: Mark {
            inode: 1,
            size: u64::from(n),
            changed: 2,
        },
        generation: 3,
        ..Cursor::default()
    };
    cursor.carry.title.first = title.to_owned();
    cursor
}

fn walked(state: &mut State, agent: Agent, seen: &[u64], partial: bool) -> u64 {
    state.start_walk(agent);
    for id in seen {
        state.saw(*id);
    }
    ok(state.end_walk(agent, partial))
}

#[test]
fn cursors_survive_a_restart() {
    let dir = ok(tempfile::tempdir());
    let path = dir.path().join("made/for/us/state");
    let mut state = ok(State::open(&path));
    ok(state.save(vec![(1, cursor(1, "one")), (2, cursor(2, "two"))]));
    ok(state.save(vec![(1, cursor(9, "nine"))]));
    drop(state);
    assert_eq!(ok(path.metadata()).permissions().mode() & 0o777, 0o600);

    let state = ok(State::open(&path));
    assert_eq!(state.len(), 2);
    assert_eq!(state.get(1), Some(&cursor(9, "nine")));
    assert_eq!(state.get(2), Some(&cursor(2, "two")));
}

#[test]
fn a_cut_line_costs_only_itself() {
    let dir = ok(tempfile::tempdir());
    let path = dir.path().join("state");
    let mut state = ok(State::open(&path));
    ok(state.save(vec![(1, cursor(1, "one"))]));
    drop(state);
    let mut content = ok(std::fs::read(&path));
    content.extend_from_slice(b"{\"At\":[2,{\"uid\"");
    ok(std::fs::write(&path, content));

    let mut state = ok(State::open(&path));
    assert_eq!(state.len(), 1);
    ok(state.save(vec![(3, cursor(3, "three"))]));
    drop(state);
    let state = ok(State::open(&path));
    assert_eq!(state.get(3), Some(&cursor(3, "three")));
}

#[test]
fn the_log_stays_small() {
    let dir = ok(tempfile::tempdir());
    let path = dir.path().join("state");
    let mut state = ok(State::open(&path));
    let title = "t".repeat(1000);
    for n in 0..12_000_u32 {
        ok(state.save(vec![(1, cursor(n as u8, &title))]));
        assert!(ok(path.metadata()).len() < SLACK + 100_000);
    }
    assert_eq!(state.get(1), Some(&cursor(11_999_u32 as u8, &title)));
}

#[test]
fn a_cursor_shrinks_when_its_file_is_gone() {
    let dir = ok(tempfile::tempdir());
    let path = dir.path().join("state");
    let mut state = ok(State::open(&path));
    let mut codex = cursor(3, "three");
    codex.agent = Agent::Codex;
    ok(state.save(vec![
        (1, cursor(1, "one")),
        (2, cursor(2, "two")),
        (3, codex),
    ]));
    for _ in 0..10 {
        // Another agent's walk, and one that could not look everywhere.
        walked(&mut state, Agent::Codex, &[3], false);
        walked(&mut state, Agent::Claude, &[1], true);
    }
    assert_eq!(state.len(), 3);
    walked(&mut state, Agent::Claude, &[1], false);
    walked(&mut state, Agent::Claude, &[1, 2], false);
    walked(&mut state, Agent::Claude, &[1], false);
    walked(&mut state, Agent::Claude, &[1], false);
    assert_eq!(state.len(), 3);
    walked(&mut state, Agent::Claude, &[1], false);
    assert_eq!(state.len(), 2);
    drop(state);
    let state = ok(State::open(&path));
    assert_eq!(
        state.rest(2),
        Some(Rest::Gone {
            size: 2,
            uid: Some(TerminalUid([2; 16]))
        })
    );
    assert_eq!((state.len(), state.rest(1)), (2, None));
}

#[test]
fn forgetting_leaves_no_word_of_a_record() {
    let dir = ok(tempfile::tempdir());
    let path = dir.path().join("state");
    let mut state = ok(State::open(&path));
    ok(state.save(vec![
        (1, cursor(1, "a private title")),
        (2, cursor(2, "two")),
    ]));
    assert!(!ok(state.forget(TerminalUid([8; 16]))));
    assert!(ok(state.forget(TerminalUid([1; 16]))));
    let content = String::from_utf8_lossy(&ok(std::fs::read(&path))).into_owned();
    assert!(!content.contains("private") && content.contains("two"));
    drop(state);
    let state = ok(State::open(&path));
    assert_eq!(some(state.rest(1)), Rest::Forgotten);
}

#[test]
fn a_cursor_always_fits_in_a_line_of_the_state() {
    use crate::import::facts::Call;
    let dir = ok(tempfile::tempdir());
    let path = dir.path().join("state");
    let mut state = ok(State::open(&path));
    // Everything at its limit, with characters that take the most room. What
    // sets the limits is tested where it is.
    let wide = |characters: usize| "\u{10348}".repeat(characters);
    let mut full = cursor(1, &wide(120));
    let carry = &mut full.carry;
    carry.cwd = wide(1024);
    carry.places.all = vec![wide(1024); 32];
    carry.places.here = wide(1024);
    (carry.branch, carry.version, carry.entry) = (wide(1024), wide(1024), wide(1024));
    carry.parent = Some(wide(1024));
    (carry.title.custom, carry.title.made) = (wide(120), wide(120));
    for id in 0..1000 {
        let mut call = Call {
            id,
            text: wide(400),
            ..Call::default()
        };
        call.does.merges = Some(wide(400));
        carry.turns.call(call);
    }
    ok(state.save(vec![(1, full.clone())]));
    let size = ok(path.metadata()).len();
    // The sums of a file of 1 GB are 1024 numbers.
    assert!(size > 300_000 && size + 1024 * 21 < MAX_LINE / 2, "{size}");
    drop(state);
    assert_eq!(ok(State::open(&path)).get(1), Some(&full));
}

#[test]
fn what_is_forgotten_stays_forgotten_after_a_restart() {
    let dir = ok(tempfile::tempdir());
    let path = dir.path().join("state");
    let mut state = ok(State::open(&path));
    ok(state.save(vec![(1, cursor(1, "one")), (2, cursor(2, "two"))]));
    for _ in 0..3 {
        walked(&mut state, Agent::Claude, &[2], false);
    }
    assert_eq!(state.len(), 1);
    // Gone, known, and never heard of.
    assert!(ok(state.forget(TerminalUid([1; 16]))));
    assert!(ok(state.forget(TerminalUid([2; 16]))));
    assert!(!ok(state.forget(TerminalUid([3; 16]))));
    ok(state.bar(7));
    drop(state);
    let state = ok(State::open(&path));
    assert_eq!(state.len(), 0);
    for key in [1, 2, 7] {
        assert_eq!(state.rest(key), Some(Rest::Forgotten));
    }
    assert!(state.is_barred(TerminalUid([3; 16])));
}
