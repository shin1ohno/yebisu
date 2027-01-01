use super::*;

fn screen(text: &str) -> Vec<String> {
    text.trim_matches('\n')
        .split('\n')
        .map(str::to_owned)
        .collect()
}

fn glance(text: &str) -> Glance {
    Glance::of(&screen(text), 60)
}

fn question(glance: &Glance) -> Option<String> {
    let first = glance.questions().into_iter().next();
    first.map(|question| question.text)
}

fn summary(glance: &Glance) -> Option<String> {
    glance.said(&[], false).said.into_iter().next()
}

fn not_done(glance: &Glance) -> Option<&str> {
    glance.not_done().map(|(_, text)| text)
}

/// Claude Code 2.1.358 as it was recorded, narrowed.
const PERMISSION: &str = "
❯ Fix the failing test in parser.rs

● I'll run the tests first.

● Running the test suite
  ⎿  $ cargo test --offline

────────────────────────────────────────────────────────────
 Bash command

 Run the test suite
╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌
 cargo test --offline
╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌

 Do you want to proceed?
 ❯ 1. Yes
   2. Yes, and don’t ask again for: cargo test *
   3. No

 tab to amend · esc to cancel";

const DONE: &str = "
❯ Fix the failing test in parser.rs

● I'll run the tests first.

  Ran 3 shell commands · 2 failed

● Fixed the off-by-one in parse_line; all 12 tests pass now. I did
  not push. Should I open a pull request against main?

✻ Crunched for 2s · done 9:56 AM




────────────────────────────────────────────────────────────
❯ 
────────────────────────────────────────────────────────────
  ⏸ manual mode on · ? for shortcuts";

#[test]
fn a_permission_dialog() {
    let glance = glance(PERMISSION);
    let ask = glance.asks.unwrap_or_else(|| panic!("no dialog"));
    assert_eq!(ask.question, "Do you want to proceed?");
    assert_eq!(
        ask.choices,
        ["Yes", "Yes, and don’t ask again for: cargo test *", "No"]
    );
}

#[test]
fn closing_words_and_their_question() {
    let glance = glance(DONE);
    assert_eq!(glance.asks, None);
    assert_eq!(
        summary(&glance),
        Some(
            "Fixed the off-by-one in parse_line; all 12 tests pass now. I did not push.".to_owned()
        )
    );
    assert_eq!(
        question(&glance).as_deref(),
        Some("Should I open a pull request against main?")
    );
    assert_eq!(not_done(&glance), None);
}

#[test]
fn a_long_message_is_read_to_its_end() {
    let glance = glance(
        "
● Using SQLite then. The importer writes one file per host.

  - import.rs reads the records
  - store.rs writes them

  I could not finish the migration: cargo test still fails in
  store::tests::reopen because the lock file is missing.

✻ Cogitated for 1s · done 9:57 AM

────────────────────────────────────────────────────────────
❯ commit this
────────────────────────────────────────────────────────────",
    );
    assert_eq!(glance.closing.len(), 4);
    assert!(
        glance.closing[3].starts_with("I could not finish")
            && glance.closing[3].ends_with("is missing.")
    );
    assert_eq!(
        not_done(&glance),
        Some(
            "I could not finish the migration: cargo test still fails in store::tests::reopen because the lock file is missing."
        )
    );
}

/// The mark in front of a long message has scrolled away, and what matters
/// stands at its end.
#[test]
fn a_message_longer_than_the_screen() {
    let rows = "  - one more finding in the store\n".repeat(20);
    let glance = glance(&format!(
        "{rows}  Two tests still fail. Should I fix them now?\n\n✻ Worked for 3m 12s\n\n────────────\n❯ \n────────────"
    ));
    assert_eq!(
        question(&glance).as_deref(),
        Some("Two tests still fail. Should I fix them now?")
    );
    assert_eq!(not_done(&glance), Some("Two tests still fail."));
    assert_eq!(summary(&glance), Some("Two tests still fail.".to_owned()));
    // Output of a program is not a message.
    assert!(
        Glance::of(&screen("night$ ls\n  a\n  b\nnight$ "), 60)
            .closing
            .is_empty()
    );
}

/// Somebody began to type and left it.
#[test]
fn a_draft_is_neither_a_question_nor_a_task() {
    let glance = glance(
        "● The parser is fixed.\n\n────────────\n❯ 1. look at the lexer to\n────────────\n  ? for shortcuts",
    );
    assert_eq!(
        (glance.asks.clone(), summary(&glance)),
        (None, Some("The parser is fixed.".to_owned()))
    );
}

#[test]
fn errors_below_the_last_message() {
    let limit = glance(
        "
● Checking.

  Ran 1 shell command
  ⎿  Credit balance too low · Add funds: https://platform.claude.com/spending/billing

────────────────────────────────────────────────────────────
❯ Once fixed, send a message
────────────────────────────────────────────────────────────",
    );
    let trouble = limit.trouble.unwrap_or_else(|| panic!("no trouble"));
    assert!(trouble.limit && trouble.said.starts_with("Credit balance too low"));
    let rejected = glance(
        "
● Looking at the parser now.              │ a.txt (untracked)
                                          │
∷ API Error: Request rejected (429) ·     │ New file not yet staged.
  This request would exceed your limit.   │
                                          │
────────────────────────────────────────────────────────────
❯ 
────────────────────────────────────────────────────────────",
    );
    let trouble = rejected.trouble.unwrap_or_else(|| panic!("no trouble"));
    assert_eq!(
        trouble.said,
        "API Error: Request rejected (429) · This request would exceed your limit."
    );
    // Talking about a limit is not hitting one.
    let words =
        glance("● I added a test for the 'usage limit reached' message.\n\n✻ Crunched for 2s");
    assert_eq!(words.trouble, None);
}

/// Laid out after Codex's source; no Codex was recorded for this.
#[test]
fn codex() {
    let ask = glance(
        "
• I need to publish the package.

  Would you like to run the following command?

  $ npm publish

› 1. Yes, proceed (y)
  2. No, and tell Codex what to do differently (esc)

  Press enter to confirm or esc to cancel",
    );
    assert_eq!(
        ask.asks.map(|ask| ask.question),
        Some("Would you like to run the following command?".to_owned())
    );
    let done = glance(
        "
› Fix the parser

• Ran cargo test
  └ test result: ok. 3 passed; 0 failed

─ Worked for 2m 03s ────────────────────────────────

• The parser keeps short words now.

› Ask Codex to do anything

  gpt-codex medium · 83% left · ~/parser",
    );
    assert_eq!(
        summary(&done),
        Some("The parser keeps short words now.".to_owned())
    );
    assert_eq!(done.asks, None);
    // Below an instruction stands what became of it, not a footer.
    let limit = glance("› Fix the parser\n\n■ You've hit your usage limit. Try again at 3:05 PM.");
    assert!(limit.trouble.is_some_and(|trouble| trouble.limit));
}

#[test]
fn prompts_of_ordinary_programs() {
    for row in [
        "Continue? [y/N] ",
        "Do you want to continue? [Y/n]",
        "Are you sure you want to continue connecting (yes/no/[fingerprint])? ",
        "[sudo] password for shin1ohno: ",
        "Username for 'https://github.com': ",
        "Ok to proceed? (y) ",
        "Press any key to continue . . .",
        "? Pick a package manager ›",
    ] {
        let ask = glance(&format!("some output\n{row}")).asks;
        assert_eq!(
            ask.map(|ask| ask.question).as_deref(),
            Some(row.trim()),
            "{row}"
        );
    }
    for row in [
        "$ ",
        "night$ ls",
        "Is it done?",
        "password: hunter",
        "1. first\n2. second",
    ] {
        assert_eq!(glance(row).asks, None, "{row}");
    }
}

#[test]
fn a_tool_at_work_is_not_a_closing_message() {
    let glance =
        glance("● Bash(cargo test)\n  ⎿  running 12 tests\n\n✻ Thinking… (12s · esc to interrupt)");
    assert!(glance.closing.is_empty() && glance.busy);
}

/// What it announced before a group of commands is not what it said after it.
#[test]
fn a_folded_group_is_no_closing_message() {
    let announced =
        glance("● I'll run the tests first.\n\n  Committed 5179a47, ran 1 shell command");
    assert!(announced.closing.is_empty(), "{:?}", announced.closing);
    let described = glance("● Running the tests · 2s");
    assert!(described.closing.is_empty());
    let said = glance("● Running the tests twice showed no failure.");
    assert_eq!(said.closing.len(), 1);
}

#[test]
fn the_next_task_hides_what_came_after_it() {
    let rows = screen(
        "● Midnight works: Next(23) is 0.\n\n❯ Add time zones to the clock\n\n● Looking at the clock.",
    );
    assert_eq!(
        summary(&Glance::before_next(&rows, 80)),
        Some("Midnight works: Next(23) is 0.".to_owned())
    );
    assert_eq!(
        summary(&Glance::of(&rows, 80)),
        Some("Looking at the clock.".to_owned())
    );
}

#[test]
fn the_row_that_explains_a_failure() {
    let trace = glance(
        "Traceback (most recent call last):\n  File \"a.py\", line 1\nRuntimeError: mirror list is empty",
    );
    assert_eq!(
        trace.error.as_deref(),
        Some("RuntimeError: mirror list is empty")
    );
    let panic = glance(
        "thread 'main' panicked at src/main.rs:3:5:\nindex out of bounds\nnote: run with RUST_BACKTRACE=1",
    );
    assert_eq!(
        panic.error.as_deref(),
        Some("thread 'main' panicked at src/main.rs:3:5:")
    );
    assert_eq!(glance("all is well").error, None);
}

/// Two rows are one sentence only when the program had no room for the next
/// word; glued together otherwise, they are a quote that nobody wrote.
#[test]
fn rows_join_only_where_a_line_was_broken() {
    let apart = glance("● Changes\n  parser.rs keeps short words\n  lexer.rs is gone\n\n✻ Worked");
    assert_eq!(
        apart.closing,
        ["Changes", "parser.rs keeps short words", "lexer.rs is gone"]
    );
    let broken = glance(
        "● The parser keeps words of one letter and the lexer reads\n  numbers with a sign.\n\n✻ Worked",
    );
    assert_eq!(
        broken.closing,
        ["The parser keeps words of one letter and the lexer reads numbers with a sign."]
    );
    let japanese = glance(
        "● 索引の作り直しを終えました。読み込みは三倍の速さになり、\n  古い記録も読めます。\n\n✻ Worked",
    );
    assert_eq!(japanese.closing.len(), 1);
}

/// Only what an agent says about its own stop is one. A tool that prints the
/// same words, or a server that allows so many requests, is well.
#[test]
fn talk_about_limits_is_not_a_limit() {
    for text in [
        "Rate limit: 100 requests per minute and key\nlistening on http://localhost:3000",
        "● Bash(python3 fetch.py)\n  ⎿  429 Too Many Requests, waiting 5 s\n     all 900 pages saved",
        "● Bash(grep -r limit src)\n  ⎿  src/a.rs: \"usage limit reached\" => Error::Limit,",
    ] {
        assert_eq!(glance(text).trouble, None, "{text}");
    }
    for text in [
        "● Reading.\n\n  ⎿  Claude usage limit reached. Your limit will reset at 3am.",
        "● Reading.\n\n■ You've hit your usage limit. Try again at 3:05 PM.",
        "● Reading.\n\n  ⎿  API Error: Request rejected (429) · rate limit",
    ] {
        let trouble = glance(text).trouble.unwrap_or_else(|| panic!("{text}"));
        assert!(trouble.limit, "{text}");
    }
}

#[test]
fn the_error_a_program_ended_with() {
    for (text, wanted) in [
        (
            "night$ npm run deploy\nbuilding\nError: deploy failed: 502 from web\nnight$ ",
            Some("Error: deploy failed: 502 from web"),
        ),
        (
            "night$ x\nfatal: not a git repository\nSee the manual.\nnight$",
            Some("fatal: not a git repository"),
        ),
        // It went on after the error.
        ("error: retrying\na\nb\nc\nall saved\nnight$ ", None),
        // The error is that of the program before.
        ("Error: no such thing\nnight$ true\nnight$ ", None),
        ("copied, 0 errors\nnight$ ", None),
    ] {
        assert_eq!(glance(text).failed.as_deref(), wanted, "{text}");
    }
    // A prompt says nothing about the program before it.
    assert_eq!(
        glance("sent 3 bytes\nnight$ ").last.as_deref(),
        Some("sent 3 bytes")
    );
    assert_eq!(
        glance("Uploading 100%").last.as_deref(),
        Some("Uploading 100%")
    );
}

/// A prompt can look like anything, so only what stood there before tells
/// whose error it is.
#[test]
fn an_error_of_the_command_before() {
    let error = "Error: deploy failed: 502 from web";
    let before = "➜ app deploy\nError: deploy failed: 502 from web\n➜ app sync";
    for (now, new) in [
        (format!("{before}\nsent 9 bytes\n➜ app"), false),
        (format!("{before}\n{error}\n➜ app"), true),
        // Scrolled, and cleared.
        ("➜ app sync\none\ntwo\n➜ app".to_owned(), false),
        (format!("three\n{error}\n➜ app"), true),
    ] {
        assert_eq!(is_new(&screen(before), &screen(&now), error), new, "{now}");
    }
    // The bar went on since the program was seen.
    let bar = format!("{error}\n➜ app sync\n 10%");
    let done = format!("{error}\n➜ app sync\n100%");
    assert!(!is_new(&screen(&bar), &screen(&done), error));
    assert!(is_new(&[], &screen(error), error));
}

#[test]
fn any_screen_is_read_without_harm() {
    for text in [
        "",
        "\n\n\n",
        "❯",
        "●",
        "⎿",
        "│",
        "────────",
        "❯ 1.",
        "1. a\n❯ 2. b",
        "● \n❯ \n────────\n────────",
        "›\n\n",
        "? ",
    ] {
        let glance = glance(text);
        let _ = (question(&glance), not_done(&glance), summary(&glance));
        let _ = Glance::before_next(&screen(text), 60);
    }
}
