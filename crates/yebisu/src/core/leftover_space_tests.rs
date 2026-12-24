//! A stopped server's state directory stays on its host, and `discover.py`
//! lists it with no server (`["space-…", null]`). With no saved layout it is
//! no row at all (#280): the owner saw 30 such `space-<ms> · 0 tabs · Session
//! unconfirmed` rows at the start of every connection (2026-11-29). A space
//! with a saved layout keeps the two-poll rule (`saved_space_tests`).
use super::{
    SessionList, record_discovery,
    store::{self, Saved, Tab, Workspace},
};
use sheprd_backend::TerminalId;
use std::path::{Path, PathBuf};

const HOST: &str = "leftover-host";
const OUTPUT: &[u8] = b"[\"default\",[\"c0ffee\",[],1]]\n[\"space-1795510128787\",null]\n";
const ANSWERING: &[u8] =
    b"[\"default\",[\"c0ffee\",[],1]]\n[\"space-1795510128787\",[\"beef\",[],2]]\n";

/// A private store directory, removed with the test.
struct Store(PathBuf);

impl Store {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("lo{:x}{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("store dir: {e}"));
        Self(dir)
    }

    fn root(&self) -> Option<&Path> {
        Some(&self.0)
    }

    fn save(&self, space: &str) {
        let id = TerminalId::new("t9").unwrap_or_else(|e| panic!("id: {e}"));
        let workspace = Workspace {
            created: 1,
            tabs: vec![Tab {
                id: "t9".into(),
                label: "Shell".into(),
                layout: Saved {
                    ids: vec![id],
                    ..Saved::default()
                },
            }],
            active: 0,
            ..Workspace::default()
        };
        store::save_workspace(self.root(), HOST, space, &workspace)
            .unwrap_or_else(|e| panic!("save {space}: {e}"));
    }
}

impl Drop for Store {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn poll(list: &SessionList, store: &Store, output: Option<&[u8]>) {
    record_discovery(list, store.root(), HOST, output).unwrap_or_else(|e| panic!("poll: {e}"));
}

fn rows(list: &SessionList) -> Vec<(String, bool)> {
    list.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .discovery
        .rows
        .iter()
        .flatten()
        .map(|row| (row.name.clone(), row.confirmed))
        .collect()
}

fn default_only() -> Vec<(String, bool)> {
    vec![("default".to_owned(), true)]
}

#[test]
fn a_leftover_state_directory_is_no_row_from_the_first_poll() {
    let store = Store::new("a");
    let list = SessionList::default();
    poll(&list, &store, Some(OUTPUT));
    assert_eq!(
        rows(&list),
        default_only(),
        "the first poll of a connection"
    );
    poll(&list, &store, Some(OUTPUT));
    assert_eq!(rows(&list), default_only());
    // One failed poll forgets which spaces were absent; still no row.
    poll(&list, &store, None);
    poll(&list, &store, Some(OUTPUT));
    assert_eq!(rows(&list), default_only(), "after a failed poll");
}

#[test]
fn a_leftover_space_is_listed_once_a_server_answers_there() {
    let store = Store::new("b");
    let list = SessionList::default();
    poll(&list, &store, Some(OUTPUT));
    poll(&list, &store, Some(ANSWERING));
    assert!(
        rows(&list).contains(&("space-1795510128787".to_owned(), true)),
        "{:?}",
        rows(&list)
    );
}

#[test]
fn a_saved_space_with_no_server_still_waits_for_a_second_poll() {
    let store = Store::new("c");
    store.save("space-1795510128787");
    let list = SessionList::default();
    poll(&list, &store, Some(OUTPUT));
    assert!(
        rows(&list).contains(&("space-1795510128787".to_owned(), false)),
        "one unanswered poll could be a slow server: {:?}",
        rows(&list)
    );
    poll(&list, &store, Some(OUTPUT));
    assert_eq!(rows(&list), default_only());
    assert!(
        store::sessions(store.root(), HOST)
            .unwrap_or_else(|e| panic!("sessions: {e}"))
            .is_empty(),
        "its layout file goes with it"
    );
}

/// The bytes a dropped connection leaves: the last row has no end.
const CUT: &[u8] = b"[\"default\",[\"c0ffee\",[],1]]\n[\"space-1795510128787\",[\"beef\",[{\"addr";

fn saved_spaces(store: &Store) -> Vec<String> {
    store::sessions(store.root(), HOST).unwrap_or_else(|e| panic!("sessions: {e}"))
}

#[test]
fn issue_1286_a_list_cut_short_removes_no_saved_space() {
    let space = "space-1795510128787".to_owned();
    // A row without an end, a row missing at a clean line end, a sign that
    // the host cut its own list, text that is no row, and the names-only list.
    let outputs: [&[u8]; 5] = [
        CUT,
        b"[\"default\",[\"c0ffee\",[],1]]\n",
        b"[\"default\",[\"c0ffee\",[],1]]\n\"cut\"\n",
        b"[\"default\",[\"c0ffee\",[],1]]\nWelcome!\n\"end\"\n",
        b"\0default\0",
    ];
    for (index, output) in outputs.into_iter().enumerate() {
        let store = Store::new(&format!("cut{index}"));
        store.save(&space);
        let list = SessionList::default();
        for _ in 0..3 {
            poll(&list, &store, Some(output));
            assert!(
                rows(&list).contains(&(space.clone(), false)),
                "output {index}: {:?}",
                rows(&list)
            );
            assert_eq!(saved_spaces(&store), [space.as_str()], "output {index}");
        }
        // Polls that could not see it are no proof that its server is gone.
        poll(&list, &store, Some(OUTPUT));
        assert_eq!(saved_spaces(&store), [space.as_str()], "output {index}");
    }
}

#[test]
fn issue_1286_a_running_space_with_no_layout_stays_when_the_list_is_cut() {
    let store = Store::new("run");
    let list = SessionList::default();
    let running = b"[\"default\",[\"c0ffee\",[],1]]\n[\"build\",[\"beef\",[{\"address\":\"t1\",\"state\":\"live\"}],2]]\n\"end\"\n";
    poll(&list, &store, Some(running));
    assert!(rows(&list).contains(&("build".to_owned(), true)));
    poll(
        &list,
        &store,
        Some(b"[\"default\",[\"c0ffee\",[],1]]\n[\"bui"),
    );
    assert!(rows(&list).contains(&("build".to_owned(), false)));
    let tabs = |list: &SessionList| {
        list.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .discovery
            .rows
            .iter()
            .flatten()
            .filter(|row| row.name == "build")
            .map(|row| row.tabs.len())
            .sum::<usize>()
    };
    assert_eq!(tabs(&list), 1, "the row keeps what was last known");
    // A whole list without it says that it is gone.
    poll(
        &list,
        &store,
        Some(b"[\"default\",[\"c0ffee\",[],1]]\n\"end\"\n"),
    );
    assert_eq!(rows(&list), default_only());
}

/// A startup file on the host that prints (a greeting in .bashrc) is no part of
/// the list: its spaces that are gone must still leave.
#[test]
fn issue_1286_a_greeting_before_the_list_keeps_no_space_that_is_gone() {
    let space = "space-1795510128787".to_owned();
    let lists: [&[u8]; 2] = [
        b"Welcome!\n[\"motd\",null]\n\n\"begin\"\n[\"default\",[\"c0ffee\",[],1]]\n\"end\"\n",
        b"Welcome!\n\0default\0\0",
    ];
    for (index, output) in lists.into_iter().enumerate() {
        let store = Store::new(&format!("motd{index}"));
        store.save(&space);
        let list = SessionList::default();
        for _ in 0..3 {
            poll(&list, &store, Some(output));
        }
        let names: Vec<_> = rows(&list).into_iter().map(|(name, _)| name).collect();
        assert_eq!(names, ["default"], "output {index}");
        assert!(saved_spaces(&store).is_empty(), "output {index}");
    }
}
