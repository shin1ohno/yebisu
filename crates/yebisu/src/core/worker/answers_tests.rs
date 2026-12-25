//! Which switch a publication answers, without a worker.
use super::*;
use crate::core::store::{Saved, Tab};

fn drawing(tab: &str, space: &str) -> Workspace {
    let mut workspace = Workspace::default();
    workspace.tabs.push(Tab {
        id: tab.into(),
        label: tab.into(),
        layout: Saved {
            ids: vec![
                format!("{tab}-pane")
                    .try_into()
                    .unwrap_or_else(|e| panic!("id: {e}")),
            ],
            ..Saved::default()
        },
    });
    workspace.doc_view.space = Some(space.into());
    workspace
}

fn said(answers: &Answered) -> (u64, Vec<(u64, &str)>) {
    let led = answers.led.iter().map(|(of, pane)| (*of, pane.as_str()));
    (answers.answered, led.collect())
}

#[test]
fn a_command_is_answered_when_it_is_done_and_says_so_once() {
    let (mut answers, drawn) = (Answers::default(), drawing("a", "s"));
    assert_eq!(answers.news(&drawn), None);
    // Keys and sizes answer nothing.
    answers.take(0, &drawn);
    answers.refuse(0);
    assert_eq!(answers.news(&drawn), None);
    answers.take(1, &drawn);
    let news = answers.news(&drawn).unwrap_or_default();
    assert_eq!(said(&news), (1, vec![(1, "a-pane")]));
    assert_eq!(answers.news(&drawn), None);
    // Refused: answered, and it led nowhere.
    answers.take(2, &drawn);
    answers.refuse(2);
    let news = answers.news(&drawn).unwrap_or_default();
    assert_eq!(said(&news), (2, vec![(1, "a-pane")]));
}

/// Two switches between two publications: the UI never sees the first tab,
/// and what was typed for it still has a terminal.
#[test]
fn each_command_leads_to_what_it_showed_and_not_to_what_came_after() {
    let mut answers = Answers::default();
    answers.take(1, &drawing("a", "s"));
    answers.take(2, &drawing("b", "s"));
    let last = answers.of(&drawing("c", "s"));
    assert_eq!(said(&last), (2, vec![(1, "b-pane"), (2, "c-pane")]));
}

#[test]
fn a_document_command_is_answered_by_the_read_that_shows_it() {
    let mut answers = Answers::default();
    answers.take(3, &drawing("a", "s"));
    answers.wait(3, Shows::Tab("b".into()));
    assert_eq!(said(&answers.of(&drawing("a", "s"))), (2, vec![]));
    // Input and sizes behind it do not end the wait.
    answers.take(0, &drawing("a", "s"));
    assert_eq!(said(&answers.of(&drawing("a", "s"))), (2, vec![]));
    assert_eq!(
        said(&answers.of(&drawing("b", "s"))),
        (3, vec![(3, "b-pane")])
    );

    answers.take(4, &drawing("b", "s"));
    answers.wait(4, Shows::NotSpace("s".into()));
    assert_eq!(
        said(&answers.of(&drawing("b", "s"))),
        (3, vec![(3, "b-pane")])
    );
    assert_eq!(
        said(&answers.of(&drawing("c", "other"))),
        (4, vec![(3, "b-pane"), (4, "c-pane")])
    );
}

#[test]
fn a_newer_command_ends_the_wait_of_an_older() {
    let (mut answers, drawn) = (Answers::default(), drawing("a", "s"));
    answers.take(5, &drawn);
    answers.wait(5, Shows::Tab("never".into()));
    answers.take(6, &drawn);
    assert_eq!(said(&answers.of(&drawn)), (6, vec![(6, "a-pane")]));
}
