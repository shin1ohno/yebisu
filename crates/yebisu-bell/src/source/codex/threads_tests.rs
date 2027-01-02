#![allow(clippy::unwrap_used)]

use super::*;

fn waiting() -> Value {
    json!({ "type": "active", "activeFlags": ["waitingOnApproval"] })
}

fn busy() -> Value {
    json!({ "type": "active", "activeFlags": [] })
}

fn none() -> HashSet<&'static str> {
    HashSet::new()
}

fn raw(number: u64) -> Raw {
    Raw {
        id: Id::new(&json!(number)).unwrap(),
        method: "a/b".to_owned(),
        params: Value::Null,
    }
}

#[tokio::test(start_paused = true)]
async fn a_thread_is_joined_while_it_waits_and_left_when_nothing_is_open() {
    let mut threads = Threads::default();
    assert!(!threads.status("t", &busy()));
    assert!(threads.is_empty());
    threads.status("t", &waiting());
    let (name, (method, params)) = threads.due(&none()).remove(0);
    assert_eq!((name.as_str(), method), ("t", "thread/resume"));
    // Any other argument would change the thread of the owner.
    assert_eq!(params, json!({ "threadId": "t", "excludeTurns": true }));
    assert!(threads.due(&none()).is_empty());
    let reply = json!({ "cwd": "/work", "thread": { "cwd": "/old", "path": "/home/s.jsonl" } });
    threads.joined("t", Some(&reply));
    let home = &threads.get("t").unwrap().home;
    assert_eq!(home.folder, PathBuf::from("/work"));
    assert_eq!(home.file, Some(PathBuf::from("/home/s.jsonl")));

    threads.status("t", &busy());
    // What became of an answer is still to be heard.
    assert!(threads.due(&HashSet::from(["t"])).is_empty());
    // The goal that is told for its own joining would else pass for another's.
    assert!(threads.due(&none()).is_empty());
    assert!(!threads.goal("t"));
    let (_, (method, _)) = threads.due(&none()).remove(0);
    assert_eq!(method, "thread/unsubscribe");
    assert!(threads.is_empty());
    assert!(threads.goal("t"), "somebody else");
}

#[tokio::test(start_paused = true)]
async fn joining_is_tried_again_but_not_all_the_time() {
    let mut threads = Threads::default();
    threads.status("t", &waiting());
    assert_eq!(threads.due(&none()).len(), 1);
    // "no rollout found": its first turn has not begun.
    threads.joined("t", None);
    assert!(threads.due(&none()).is_empty());
    tokio::time::advance(AGAIN).await;
    assert_eq!(threads.due(&none()).len(), 1);
    // The reply was lost.
    tokio::time::advance(LOST).await;
    assert_eq!(threads.due(&none()).len(), 1);
    threads.joined("t", None);
    threads.status("t", &busy());
    assert!(threads.due(&none()).is_empty() && threads.is_empty());
}

#[tokio::test(start_paused = true)]
async fn requests_wait_until_the_folder_is_known() {
    let mut threads = Threads::default();
    assert!(threads.hold("t", raw(1)).is_some());
    threads.status("t", &waiting());
    threads.due(&none());
    for number in 0..20 {
        assert!(threads.hold("t", raw(number)).is_none());
    }
    let early = threads.joined("t", Some(&json!({ "cwd": "/w" })));
    assert_eq!(early.len(), MAX_EARLY);
    assert_eq!(early[0].id, raw(0).id);
    assert!(threads.hold("t", raw(21)).is_some());
}

#[tokio::test(start_paused = true)]
async fn the_newest_changes_of_an_item_count_and_there_is_an_end_to_them() {
    let mut threads = Threads::default();
    threads.changes("unknown", "a", json!([1]));
    threads.status("t", &waiting());
    threads.changes("t", "a", json!([1]));
    threads.changes("t", "a", json!([2]));
    assert_eq!(threads.get("t").unwrap().change("a"), Some(&json!([2])));
    for number in 0..MAX_CHANGES {
        threads.changes("t", &number.to_string(), json!([number]));
    }
    let thread = threads.get("t").unwrap();
    assert_eq!(thread.changes.len(), MAX_CHANGES);
    assert_eq!(thread.change("a"), None);
    threads.change_ended("t", "0");
    assert_eq!(threads.get("t").unwrap().change("0"), None);
    assert_eq!(threads.get("t").unwrap().change("1"), Some(&json!([1])));
}

#[tokio::test(start_paused = true)]
async fn a_thread_is_calm_some_time_after_it_waited() {
    let long = Duration::from_millis(500);
    let mut threads = Threads::default();
    threads.status("t", &waiting());
    assert!(!threads.get("t").unwrap().is_calm(Duration::ZERO));
    threads.status("t", &busy());
    assert!(!threads.get("t").unwrap().is_calm(long));
    tokio::time::advance(long).await;
    assert!(threads.get("t").unwrap().is_calm(long));
    threads.status("t", &waiting());
    assert!(!threads.get("t").unwrap().is_calm(long));
    assert!(threads.status("t", &json!({ "type": "notLoaded" })));
    assert!(threads.is_empty());
}

#[tokio::test(start_paused = true)]
async fn there_is_an_end_to_the_threads() {
    let mut threads = Threads::default();
    for number in 0..MAX_THREADS + 10 {
        threads.status(&number.to_string(), &waiting());
    }
    assert_eq!(threads.due(&none()).len(), MAX_THREADS);
}
