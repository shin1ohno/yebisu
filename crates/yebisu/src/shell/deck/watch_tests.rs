//! When the helper's `watch` is started, and when it is not.
use super::*;
use std::sync::Mutex;

fn agents(helper: bool, watch: bool) -> HostAgents {
    HostAgents {
        helper,
        watch,
        ..HostAgents::default()
    }
}

#[test]
fn it_is_started_once_where_the_helper_is_and_its_lock_is_free() {
    let started = Arc::new(Mutex::new(Vec::new()));
    let asked = started.clone();
    let start: Start = Arc::new(move |host: &str| {
        if let Ok(mut asked) = asked.lock() {
            asked.push(host.to_owned());
        }
    });
    let mut starts = Starts {
        start: Some(start),
        down: BTreeMap::new(),
    };
    let count = || started.lock().map_or(0, |started| started.len());
    let now = Instant::now();
    starts.see("a", None, now);
    starts.see("a", Some(&agents(false, false)), now);
    starts.see("a", Some(&agents(true, true)), now);
    assert_eq!(count(), 0);
    for _ in 0..3 {
        starts.see("a", Some(&agents(true, false)), now);
    }
    assert_eq!(count(), 1, "not at every poll");
    assert!(!starts.is_down("a", now), "it was asked for just now");
    starts.see("a", Some(&agents(true, false)), now + AGAIN);
    assert_eq!(count(), 2);
    // Up, and down again later.
    starts.see("a", Some(&agents(true, true)), now + AGAIN);
    starts.see("a", Some(&agents(true, false)), now + AGAIN);
    assert_eq!(count(), 3);
}
