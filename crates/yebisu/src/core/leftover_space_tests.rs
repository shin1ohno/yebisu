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
