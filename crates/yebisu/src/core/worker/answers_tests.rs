//! Which switch a publication answers, without a worker.
use super::*;
use crate::core::store::{Saved, Tab};

fn drawing(tab: &str, space: &str) -> Workspace {
    let mut workspace = Workspace::default();
    workspace.tabs.push(Tab {
        id: tab.into(),
        label: tab.into(),
        layout: Saved::default(),
    });
    workspace.doc_view.space = Some(space.into());
    workspace
}

#[test]
fn a_command_is_answered_when_it_is_done_and_says_so_once() {
    let (mut answers, drawn) = (Answers::default(), drawing("a", "s"));
    assert_eq!(answers.news(&drawn), None);
    // Keys and sizes answer nothing.
    answers.take(0);
    answers.refuse(0);
    assert_eq!(answers.news(&drawn), None);
    answers.take(1);
    assert_eq!(answers.news(&drawn), Some((1, 0)));
    assert_eq!(answers.news(&drawn), None);
    answers.take(2);
    answers.refuse(2);
    assert_eq!(answers.news(&drawn), Some((2, 2)));
}

#[test]
fn a_document_command_is_answered_by_the_read_that_shows_it() {
    let mut answers = Answers::default();
    answers.take(3);
    answers.wait(3, Shows::Tab("b".into()));
    assert_eq!(answers.of(&drawing("a", "s")), (2, 0));
    // Input and sizes behind it do not end the wait.
    answers.take(0);
    assert_eq!(answers.of(&drawing("a", "s")), (2, 0));
    assert_eq!(answers.of(&drawing("b", "s")), (3, 0));

    answers.take(4);
    answers.wait(4, Shows::NotSpace("s".into()));
    assert_eq!(answers.of(&drawing("b", "s")), (3, 0));
    assert_eq!(answers.of(&drawing("c", "other")), (4, 0));
}

#[test]
fn a_newer_command_ends_the_wait_of_an_older() {
    let (mut answers, drawn) = (Answers::default(), drawing("a", "s"));
    answers.take(5);
    answers.wait(5, Shows::Tab("never".into()));
    answers.take(6);
    assert_eq!(answers.of(&drawn), (6, 0));
}
