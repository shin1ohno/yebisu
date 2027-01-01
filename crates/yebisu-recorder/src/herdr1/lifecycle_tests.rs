use super::*;
use crate::herdr1::fake_tests::{Fake, Pane};
use serde_json::json;
use std::{thread, time::Duration};

fn follow(fake: &Fake) -> Lifecycle {
    let mut lifecycle = Lifecycle::new(Instant::now());
    let api = Api::new(fake.socket());
    lifecycle
        .listen(&api, Instant::now())
        .unwrap_or_else(|e| panic!("{e}"));
    lifecycle
}

/// Waits until something was said, or the connection ended.
fn hear(lifecycle: &mut Lifecycle) -> Vec<News> {
    for _ in 0..500 {
        let news = lifecycle.read();
        if !news.is_empty() || !lifecycle.is_open() {
            return news;
        }
        thread::sleep(Duration::from_millis(5));
    }
    panic!("nothing was said")
}

#[test]
fn new_panes_and_workspaces_are_heard() {
    let fake = Fake::new(vec![]);
    let mut lifecycle = follow(&fake);
    fake.say(
        &json!({"event": "workspace_created", "data": {"type": "workspace_created",
        "workspace": {"workspace_id": "w7", "number": 7, "label": "short"}}}),
    );
    let news = hear(&mut lifecycle);
    assert!(
        matches!(&news[..], [News::Workspace(new)] if new.label == "short"),
        "{news:?}"
    );
    fake.say(&Pane::new("w7:p1", "term_7").birth());
    let news = hear(&mut lifecycle);
    assert!(
        matches!(&news[..], [News::Pane(new)] if new.terminal_id == "term_7"),
        "{news:?}"
    );
    let asked = &fake.world().asked;
    let subscriptions = &asked[0]["params"]["subscriptions"];
    assert_eq!(
        subscriptions,
        &json!([{"type": "workspace.created"}, {"type": "pane.created"}])
    );
}

#[test]
fn a_connection_that_is_lost_is_counted_and_made_again() {
    let fake = Fake::new(vec![]);
    let mut lifecycle = follow(&fake);
    fake.say(&json!({"event": "pane_created", "data": {}}));
    fake.say(&json!({"id": "x", "error": {"code": "events_lost", "message": "behind"}}));
    while lifecycle.is_open() {
        hear(&mut lifecycle);
    }
    assert_eq!(lifecycle.lost(), 1);
    let api = Api::new(fake.socket());
    let again = lifecycle.listen(&api, Instant::now());
    assert!(again.is_ok() && lifecycle.is_open(), "at once");
}

#[test]
fn nonsense_and_endless_lines_end_the_connection() {
    for line in [json!("text"), json!({"event": "x".repeat(MAX_LINE)})] {
        let fake = Fake::new(vec![]);
        let mut lifecycle = follow(&fake);
        thread::scope(|scope| {
            // It blocks until the line is taken.
            scope.spawn(|| fake.say(&line));
            while lifecycle.is_open() {
                hear(&mut lifecycle);
            }
        });
        assert_eq!(lifecycle.lost(), 1);
    }
}
