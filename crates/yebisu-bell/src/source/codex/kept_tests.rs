#![allow(clippy::unwrap_used)]

use super::*;

fn seats(pids: std::ops::Range<u32>) -> Vec<Seat> {
    let seat = |pid| Seat {
        pid,
        started: format!("at {pid}"),
        ..Seat::default()
    };
    pids.map(seat).collect()
}

fn state(folder: &tempfile::TempDir) -> StateDir {
    StateDir::open(folder.path().join("state")).unwrap()
}

#[tokio::test]
async fn a_restart_remembers_who_was_there() {
    let folder = tempfile::tempdir().unwrap();
    let kept = Kept::open(state(&folder));
    assert_eq!(kept.seats("t", "1"), None);
    kept.keep("t", "1", &seats(1..3)).await;
    kept.keep("u", "1", &seats(5..6)).await;
    kept.keep("t", "1", &seats(2..4)).await;
    let again = Kept::open(state(&folder));
    assert_eq!(again.seats("t", "1"), Some(seats(2..4)));
    assert_eq!(again.seats("u", "1"), Some(seats(5..6)));
    // The number of a turn is no other turn's, and the word of one that is over
    // is gone.
    assert_eq!(again.seats("t", "2"), None);
    again.forget("t");
    assert_eq!(again.seats("t", "1"), None);
}

#[tokio::test]
async fn it_stays_small_and_a_broken_file_is_none() {
    let folder = tempfile::tempdir().unwrap();
    let kept = Kept::open(state(&folder));
    for turn in 0..=MAX_TURNS {
        kept.keep("t", &turn.to_string(), &seats(1..2)).await;
    }
    assert_eq!(kept.lock().turns.len(), MAX_TURNS);
    assert_eq!(kept.seats("t", "0"), None);
    kept.keep("t", "1", &seats(1..200)).await;
    assert_eq!(kept.seats("t", "1"), None);
    state(&folder)
        .write_private(FILE, b"{\"turns\":7}")
        .unwrap();
    assert!(Kept::open(state(&folder)).lock().turns.is_empty());
}

/// The file would name programs that are not all of them.
#[tokio::test]
async fn what_cannot_be_written_is_not_left_as_it_was() {
    let folder = tempfile::tempdir().unwrap();
    let kept = Kept::open(state(&folder));
    kept.keep("t", "1", &seats(1..2)).await;
    // No room for a file beside it, as on a full disk; root ignores rights.
    let path = folder.path().join("state");
    std::fs::rename(&path, folder.path().join("gone")).unwrap();
    kept.keep("t", "1", &seats(1..3)).await;
    std::fs::rename(folder.path().join("gone"), &path).unwrap();
    // Here the file could not even be removed, and this run still knows.
    assert_eq!(kept.seats("t", "1"), Some(seats(1..3)));
}

#[tokio::test]
async fn a_restart_remembers_who_opened_a_thread() {
    let folder = tempfile::tempdir().unwrap();
    // As an older version wrote it.
    state(&folder)
        .write_private(FILE, br#"{"turns":[]}"#)
        .unwrap();
    let kept = Kept::open(state(&folder));
    assert_eq!(kept.openers("t"), None);
    for (thread, seats) in [
        ("t", Some(seats(1..3))),
        ("u", Some(seats(5..6))),
        ("u", None),
    ] {
        kept.keep_openers(thread, seats.as_deref());
    }
    // Written beside this; the next one waits for its turn.
    kept.keep("t", "1", &seats(1..2)).await;
    let again = Kept::open(state(&folder));
    assert_eq!(again.openers("t"), Some(seats(1..3)));
    assert_eq!(again.openers("u"), None);
}
