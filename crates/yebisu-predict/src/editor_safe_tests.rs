//! Programs that ask for secrets inside an editor's window, beside it or
//! instead of it.

use super::tests::{COLS, Desk, FILE, INSERT, Page, typing};
use crate::{Hint, Named};

const SHELL: &str = "!/bin/bash [running]";

/// Types something that a vi would take for commands and an insertion.
fn hides(desk: &mut Desk, when: &str) {
    for part in ["pixel iao", "so secret", "ia:x"] {
        desk.text(part);
        assert!(desk.silent(), "{when}: {part} right away");
        desk.wait(30);
        assert!(desk.silent(), "{when}: {part}");
        desk.wait(500);
        assert!(desk.silent(), "{when}: {part} later");
    }
}

fn screen(program: Option<&'static str>, rows: &[&str], x: u16, y: u16) -> Desk {
    let mut desk = Desk::new("vim", &FILE, 0, 0);
    desk.wait(300);
    show(&mut desk, program, rows, x, y);
    desk
}

fn show(desk: &mut Desk, program: Option<&'static str>, rows: &[&str], x: u16, y: u16) {
    let hint = Hint {
        program,
        bracketed_paste: Some(true),
        alternate_screen: Some(true),
    };
    let page = Page::new(rows, x, y);
    assert!(desk.engine.frame(desk.now, &page, hint).is_ok());
}

#[test]
fn a_terminal_window_is_not_the_editors() {
    let window = |last| ["$ ls", "a", last, "~", SHELL, "one", "[No Name]", ""];
    let mut desk = typing();
    desk.press(Named::Esc).wait(50).show(&FILE, 0, 0);
    desk.wait(300).text(":terminal").press(Named::Enter);
    desk.wait(50).show(&window("$ "), 2, 2);
    hides(&mut desk, "at the shell");
    desk.show(&window("Password: "), 10, 2);
    hides(&mut desk, "at the question");
}

/// It fills the window and has no name on the screen; a mapping started it.
#[test]
fn a_terminal_that_nobody_announced_shows_itself() {
    let window = |last| ["$ ls", "a", last, "", "", "", "", ""];
    let mut desk = typing();
    desk.press(Named::Esc).wait(50).show(&FILE, 0, 0);
    desk.wait(300).text(" t").wait(50).show(&window("$ "), 2, 2);
    desk.wait(300).text("read -s x").wait(50);
    desk.show(&window("$ read -s x"), 11, 2);
    desk.wait(300).press(Named::Enter).wait(50);
    desk.show(&["$ ls", "a", "$ read -s x", "", "", "", "", ""], 0, 3);
    hides(&mut desk, "after the command");
}

#[test]
fn programs_that_ask_for_secrets_are_never_guessed() {
    for program in ["sudo", "ssh", "git", "passwd", "ask", "python3"] {
        let mut desk = typing();
        show(&mut desk, Some(program), &FILE, 0, 0);
        hides(&mut desk, program);
    }
}

#[test]
fn a_question_for_a_secret_in_the_window_hides_the_answer() {
    let asks = ["one", "Password: ", "", "~", "~", "~", "~", INSERT];
    let mut desk = typing();
    desk.show(&asks, 10, 1);
    hides(&mut desk, "at once");
    let mut desk = screen(Some("vim"), &asks, 10, 1);
    hides(&mut desk, "after a command");
}

/// vim types letters in one half of the screen, a shell reads in the other.
#[test]
fn another_pane_is_not_the_editors() {
    let border = "─".repeat(usize::from(COLS));
    let below = ["$ ", "", "", &border, "one", "~", "~", INSERT];
    let beside = [
        "one     │$",
        "~       │",
        "~       │",
        "~       │",
        "~       │",
        "~       │",
        "~       │",
        "-- INSERT --",
    ];
    for program in [Some("tmux: client"), Some("tmux"), None] {
        let mut desk = screen(program, &below, 2, 0);
        hides(&mut desk, "above");
        let mut desk = screen(program, &beside, 11, 0);
        hides(&mut desk, "beside");
    }
}

/// The keys stay hidden when the screen turns out to be the editor's.
#[test]
fn what_was_typed_in_doubt_is_never_shown() {
    let asks = ["one", "Password: ", "", "~", "~", "~", "~", INSERT];
    let mut desk = typing();
    desk.show(&asks, 10, 1);
    desk.text("abc").wait(10);
    desk.show(&["one", "two", "three", "~", "~", "~", "~", INSERT], 0, 0);
    assert!(desk.silent());
}
