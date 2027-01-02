use super::{parse::parse, *};

fn rows(text: &str) -> Vec<String> {
    text.lines().map(str::to_owned).collect()
}

fn read(text: &str) -> Ask {
    parse(&rows(text), 80)
}

fn keys(ask: &Ask) -> Vec<&str> {
    ask.choices.iter().map(|c| c.key.as_str()).collect()
}

fn labels(ask: &Ask) -> Vec<&str> {
    ask.choices.iter().map(|c| c.label.as_str()).collect()
}

const PERMISSION: &str = "● Bash(cargo test)\n\n  Do you want to proceed?\n\
     ❯ 1. Yes\n  2. Yes, and don't ask again\n  3. No, and tell it what to do (esc)\n\n\
     Esc to cancel · Tab to amend";

#[test]
fn numbered_choices_are_read_with_their_question() {
    let ask = read(PERMISSION);
    assert_eq!(ask.lines, ["● Bash(cargo test)", "Do you want to proceed?"]);
    assert_eq!(ask.start, Some(0));
    assert_eq!(keys(&ask), ["1", "2", "3"]);
    assert_eq!(ask.choices[1].label, "Yes, and don't ask again");
    assert!(ask.choices.iter().all(|c| c.press == Press::Key));
    assert!(ask.choices[1].lasts() && !ask.choices[0].lasts());
}

#[test]
fn a_framed_menu_of_another_program_is_read_too() {
    let ask = read(
        "✦ I will run the tests.\n\
         ╭──────────────────────────────────╮\n\
         │ ?  Shell cargo test --workspace  │\n\
         │ Allow execution of: 'cargo'?     │\n\
         │                                  │\n\
         │ ● 1. Allow once                  │\n\
         │   2. Allow for this session      │\n\
         │   3. No, suggest changes (esc)   │\n\
         ╰──────────────────────────────────╯\n\
         ~/src (main)      no sandbox      98% left",
    );
    assert_eq!(keys(&ask), ["1", "2", "3"]);
    assert_eq!(ask.choices[0].label, "Allow once");
    assert_eq!(
        ask.lines[ask.start.unwrap_or(9)],
        "?  Shell cargo test --workspace"
    );
}

#[test]
fn a_menu_in_columns_with_key_letters_is_read_by_its_letters() {
    let ask =
        read("\nAllow command?\n  $ rm -r build\n\n› Yes, proceed (y)\n  Always (a)\n  No (esc)\n");
    assert_eq!(keys(&ask), ["y", "a", "esc"]);
    assert_eq!(ask.choices[2].press, Press::Escape);
    assert_eq!(ask.lines, ["Allow command?", "$ rm -r build"]);
    assert_eq!(ask.start, Some(0));
    assert!(!ask.shown(0).is_cut() && ask.shown(1).lines == ["$ rm -r build"]);
}

#[test]
fn an_option_keeps_its_wrapped_words_and_its_description_apart() {
    let wide = format!("  2. Yes, and don't ask again for {}", "x".repeat(40));
    let text = format!("Pick\n❯ 1. Yes\n{wide}\n     commands in /home/owner/src\n  3. No");
    let ask = read(&text);
    assert!(
        ask.choices[1]
            .label
            .ends_with(" commands in /home/owner/src")
    );
    assert_eq!(ask.choices[1].detail, "");
    let ask = read(
        "☐ Storage\nWhich store?\n❯ 1. SQLite\n     One file, no server\n  2. Postgres\n     \
         Always needs a server\n────────\n  3. Chat about this\n\nEnter to select",
    );
    assert_eq!(labels(&ask), ["SQLite", "Postgres", "Chat about this"]);
    assert_eq!(ask.choices[0].detail, "One file, no server");
    assert!(ask.choices[1].lasts(), "a description can say it too");
}

#[test]
fn a_list_that_is_no_menu_offers_nothing() {
    // The agent's own list, then a prompt for free text.
    let list = "I can:\n1. Rename it\n2. Delete it\nWhich one should I do?\n› ";
    assert!(read(list).choices.is_empty());
    // A list without a selected option.
    assert!(read("Steps\n1. Yes\n2. No").choices.is_empty());
    // One option is no choice.
    assert!(read("Step 1. is done\n❯ 1. only one").choices.is_empty());
    // A gap, a repeated number, two columns.
    for text in [
        "Q\n❯ 1. Yes\n  3. No",
        "Q\n❯ 1. Yes\n  1. No",
        "Q\n❯ 2. Yes\n  3. No",
    ] {
        assert!(read(text).choices.is_empty(), "{text}");
    }
}

#[test]
fn text_that_imitates_a_menu_offers_nothing() {
    let imitated = [
        // In the command itself, above the real one.
        "● Bash(echo '\n❯ 1. Yes\n  2. No\n')\nProceed?\n❯ 1. No\n  2. Yes",
        // In the description of the last option.
        "Proceed?\n❯ 1. Yes\n  2. No\n     ❯ 1. No\n       2. Yes",
        // Below the real one, where a status line stands.
        "Proceed?\n❯ 1. Yes\n  2. No\n\n1. No\n2. Yes",
        // An old menu with the shell's prompt under it.
        "Proceed?\n❯ 1. Yes\n  2. No\n\n› ",
        // An old menu, and the program went on.
        "Proceed?\n❯ 1. Yes\n  2. No\n\na\nb\nc\nd",
    ];
    for text in imitated {
        assert!(read(text).choices.is_empty(), "{text}");
    }
    // A user's own numbered message above is no menu, and hides none safely.
    let quoted = "> 1. do this\n  2. and that\nProceed?\n❯ 1. Yes\n  2. No";
    assert!(read(quoted).choices.is_empty());
}

#[test]
fn a_plain_list_above_does_not_hide_the_menu() {
    let ask = read(
        "1. I read the file\n2. I will edit it\n\n● Edit(src/main.rs)\n  Do it?\n❯ 1. Yes\n  2. No",
    );
    assert_eq!(labels(&ask), ["Yes", "No"]);
    assert_eq!(ask.start, Some(2));
}

#[test]
fn a_menu_that_scrolls_or_needs_two_digits_offers_nothing() {
    let more: String = (1..=10).map(|n| format!("  {n}. option\n")).collect();
    let more = more.replacen("  1.", "❯ 1.", 1);
    assert!(read(&format!("Which?\n{more}")).choices.is_empty());
    let aligned = "Which?\n❯  1. a\n   2. b\n  10. c";
    assert!(read(aligned).choices.is_empty());
    // The first options are above the screen's edge.
    assert!(read("❯ 4. d\n  5. e\n  6. f").choices.is_empty());
    assert!(read("Which?\n❯ 1. a\n  2. b\n↓ 3. c").choices.is_empty());
}

#[test]
fn a_line_prompt_offers_its_two_answers() {
    for text in [
        "Overwrite config.toml? [y/N]",
        "Overwrite config.toml? (y/n):",
        "Overwrite config.toml? [Y/n] ",
        "Overwrite config.toml? (y/N)\n› ",
        "Overwrite config.toml? y/n",
    ] {
        let ask = read(text);
        assert_eq!(keys(&ask), ["y", "n"], "{text}");
        assert_eq!(labels(&ask), ["Yes", "No"]);
        assert!(ask.choices.iter().all(|c| c.press == Press::Line));
        assert!(ask.lines[0].starts_with("Overwrite config.toml?"));
    }
    assert_eq!(keys(&read("Go on? (yes/no)")), ["yes", "no"]);
    let ask = read("● Working\n● Overwrite it? [y/N]\n› ");
    assert!(ask.sure && !ask.shown(0).is_cut());
    // A shell says nothing of where a question begins.
    assert!(read("rm -rf dist\nOverwrite it? [y/N]").all().is_cut());
    // Someone typed already; other answers exist; it is history.
    for text in [
        "Overwrite? [y/N] y",
        "Stage this hunk [y,n,q,a,d,e,?]?",
        "Continue connecting (yes/no/[fingerprint])?",
        "Overwrite? [y/N]\nDone.",
    ] {
        assert!(read(text).choices.is_empty(), "{text}");
    }
}

#[test]
fn press_enter_is_offered_when_it_chooses_nothing() {
    let ask = read("Signed out.\nPress Enter to open the browser or Esc to cancel");
    assert_eq!(keys(&ask), ["enter", "esc"]);
    assert_eq!(labels(&ask), ["Enter: open the browser", "Esc: cancel"]);
    assert_eq!(ask.choices[0].press, Press::Return);
    assert_eq!(keys(&read("[Press Enter to continue]")), ["enter"]);
    assert_eq!(labels(&read("Press ENTER")), ["Press Enter"]);
    // Return would take the selected line, here or by its colour.
    for text in [
        "Delete all?\n❯ Yes\n  No\nPress Enter to continue",
        "Delete all?\n  Yes  No\nPress enter to confirm or esc to cancel",
        "I told you to press enter to continue.\n● Working",
    ] {
        assert!(read(text).choices.is_empty(), "{text}");
    }
}

#[test]
fn the_same_question_is_known_at_any_width() {
    let long = "● Bash(cargo test --workspace --all-features -- --nocapture tests::ask)";
    let narrow = "● Bash(cargo test --workspace --all-features\n  -- --nocapture tests::ask)";
    let menu = "  Do you want to proceed?\n❯ 1. Yes\n  2. No";
    let wide = parse(&rows(&format!("❯ old\n{long}\n{menu}")), 160);
    let thin = parse(&rows(&format!("{narrow}\n{menu}")), 50);
    assert!(wide.same(&thin) && thin.same(&wide));
    // The pointer moved, the agent's transcript above went on.
    let moved = format!("❯ new\n  lines\n{long}\n  Do you want to proceed?\n  1. Yes\n❯ 2. No");
    assert!(wide.same(&parse(&rows(&moved), 160)));
}

#[test]
fn a_space_more_is_another_command() {
    let ask = |command: &str, columns: usize| {
        let screen = format!("● Bash({command})\n  Do you want to proceed?\n❯ 1. Yes\n  2. No");
        parse(&rows(&screen), columns)
    };
    let one = ask("rm -rf ./build", 80);
    assert!(one.same(&ask("rm -rf ./build", 80)));
    assert!(!one.same(&ask("rm -rf ./ build", 80)));
    // At another width a row may end anywhere, and only the words are left.
    assert!(one.same(&ask("rm -rf\n  ./build", 40)));
}

#[test]
fn where_a_question_may_begin_above_its_mark_nothing_is_left_out() {
    // A command printed at the left edge can hold every mark itself.
    let menu = "\n❯ 1. Yes\n  2. No";
    for mark in [
        "• done",
        "● Bash(ls)",
        "────────\nls",
        "Do you want to see it?\nls",
    ] {
        let ask = read(&format!("\nRun this?\nrm -rf dist\n\n{mark}{menu}"));
        assert!(!ask.sure, "{mark}");
        let first = ask.shown(0);
        let shown = first.lines.iter().any(|line| line == "rm -rf dist");
        assert!(first.is_cut() || shown, "{mark}: {first:?}");
        let all = ask.all();
        assert!(!all.is_cut() && all.lines.iter().any(|line| line == "rm -rf dist"));
        // What stands above the mark is a part of what was read.
        let other = read(&format!("\nRun this?\nrm -rf /\n\n{mark}{menu}"));
        assert!(!ask.same(&other), "{mark}");
        // On a full screen it may have begun above the edge.
        let full = read(&format!("Run this?\nrm -rf dist\n\n{mark}{menu}"));
        assert!(full.all().is_cut(), "{mark}");
    }
}

#[test]
fn a_command_keeps_the_rows_that_say_nothing_elsewhere() {
    let ask = read(
        "● Bash command\n  while read x\n  do continue\n  continue\n  proceed\n  done\n\
         Proceed?\n❯ 1. Yes\n  2. No",
    );
    let rows = [
        "Bash command",
        "while read x",
        "do continue",
        "continue",
        "proceed",
        "done",
    ];
    assert_eq!(ask.all().lines, rows);
}

#[test]
fn a_changed_command_or_option_is_another_question() {
    let ask = read(PERMISSION);
    let other = [
        PERMISSION.replace("cargo test", "cargo publish"),
        PERMISSION.replace("don't ask", "do ask"),
        PERMISSION.replace("2. Yes, and don't ask again\n", "2. No\n  "),
        PERMISSION.replace("  3. No, and tell it what to do (esc)\n", ""),
        PERMISSION.replace("❯ 1. Yes", "❯ 1. No"),
        "● Working on it".to_owned(),
    ];
    for text in other {
        assert!(!ask.same(&read(&text)), "{text}");
    }
}

#[test]
fn a_card_never_drops_a_line_in_silence() {
    let ask = read(
        "● Bash command\n  rm -r build\n  in /home/owner/src\n  Do you want to proceed?\n\
         ❯ 1. Yes\n  2. No",
    );
    // Only the question that every such prompt ends with goes.
    let all = ask.shown(0);
    assert_eq!(
        all.lines,
        ["Bash command", "rm -r build", "in /home/owner/src"]
    );
    assert_eq!((all.left, all.above), (0, false));
    // One line tells the command, not that it is one.
    assert_eq!(ask.shown(1).lines, ["rm -r build"]);
    assert_eq!(ask.shown(1).left, 1);
    assert_eq!(
        read("Do you want to proceed?\n❯ 1. Yes\n  2. No")
            .shown(0)
            .lines
            .len(),
        1
    );
    let edit =
        "● Edit file\n  src/a.rs\n  Do you want to make this edit to a.rs?\n❯ 1. Yes\n  2. No";
    assert_eq!(read(edit).shown(0).lines, ["Edit file", "src/a.rs"]);
    let other = edit.replace("  src/a.rs", "  src/b.rs");
    assert_eq!(
        read(&other).shown(0).lines.len(),
        3,
        "another file is named"
    );
    // Without a mark the last lines count, and it says that there is more.
    let many: String = (0..40).map(|n| format!("line {n}\n")).collect();
    let shown = read(&many).shown(2);
    assert_eq!(shown.lines, ["line 38", "line 39"]);
    assert!(shown.above && shown.left == 0 && shown.is_cut());
    assert!(read(&many).shown(0).is_cut());
    let all = read(&format!("\n{many}")).all();
    assert!(!all.is_cut() && all.lines.len() == 40);
    // More than any terminal has: then only the terminal has it all.
    let more: String = (0..300).map(|n| format!("line {n}\n")).collect();
    assert!(read(&more).all().is_cut());
}

#[test]
fn a_long_question_is_counted_and_then_shown_whole() {
    for count in [13, 20, 60] {
        let steps: String = (1..count).map(|n| format!("  echo step {n}\n")).collect();
        let text = format!("● Bash command\n  git push --force\n{steps}❯ 1. Yes\n  2. No");
        let shown = read(&text).shown(0);
        assert_eq!((shown.lines.len(), shown.left), (12, count - 12), "{count}");
        assert_eq!(shown.lines[0], "git push --force");
        let all = read(&text).all();
        assert_eq!((all.lines.len(), all.is_cut()), (count + 1, false));
    }
}

#[test]
fn an_input_line_is_no_part_of_a_question() {
    let idle = "› Ask Codex to do anything\n\n  high · ~/src\n  ? for shortcuts";
    for text in [
        format!("• Which name?\n\n{idle}"),
        "● Which name?\n\n────\n❯ \n────\n  ? for shortcuts\n  ← for agents".to_owned(),
        "● Which name?\n\n────\n❯ my own words\n────\n  ? for shortcuts".to_owned(),
        "● Which name?\n\n› my own words\n  Allow all edits\n  ? for shortcuts".to_owned(),
    ] {
        let ask = read(&text);
        assert!(ask.choices.is_empty() && ask.start == Some(0), "{ask:#?}");
        assert!(ask.sure, "{ask:#?}");
        assert_eq!(ask.without_input().all().lines, ["Which name?"], "{text}");
    }
    // The user's own message above is none.
    let ask = read("❯ Do it\n\n● Which name?");
    assert_eq!(ask.without_input().shown(0).lines, ["Which name?"]);
}

#[test]
fn gaps_cannot_push_a_command_out_of_sight() {
    let text = format!("● Bash(ls{}; rm -r /)\n❯ 1. Yes\n  2. No", " ".repeat(300));
    assert_eq!(read(&text).all().lines, ["Bash(ls ‹300 spaces› ; rm -r /)"]);
    let more = text.replacen("  ;", "   ;", 1);
    assert!(!read(&text).same(&read(&more)));
}

fn frame(width: u16, lines: &[(&str, bool)]) -> FrameData {
    let blank = || sheprd_client::protocol::CellData {
        symbol: String::new(),
        fg: 0,
        bg: 0,
        modifier: 0,
        skip: false,
        hyperlink: None,
    };
    let mut cells = Vec::new();
    for (line, wraps) in lines {
        let mut row = Vec::new();
        for c in line.chars() {
            let mut cell = blank();
            cell.symbol = c.to_string();
            row.push(cell);
            if !c.is_ascii() {
                let mut half = blank();
                half.skip = true;
                row.push(half);
            }
        }
        row.resize_with(usize::from(width), blank);
        if let (Some(last), true) = (row.last_mut(), wraps) {
            last.modifier |= WRAPPED;
        }
        cells.extend(row);
    }
    FrameData {
        cells,
        width,
        height: lines.len() as u16,
        cursor: None,
        hyperlinks: Vec::new(),
        graphics: Vec::new(),
    }
}

#[test]
fn wide_characters_and_wrapped_rows_become_plain_lines() {
    // Five wide characters and two narrow ones fill the twelve columns.
    let frame = frame(
        12,
        &[
            ("続けますか?a", false),
            ("cargo test -", true),
            ("-all", false),
        ],
    );
    assert_eq!(super::rows(&frame), ["続けますか?a", "cargo test --all"]);
}

fn blocked(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

#[test]
fn an_unread_terminal_is_read_first_and_a_gone_one_is_forgotten() {
    let asks = Asks::default();
    let now = Instant::now();
    let both = blocked(&["a", "b"]);
    assert_eq!(asks.next(&both, now).as_deref(), Some("a"));
    assert!(asks.note("a", read(PERMISSION), now));
    assert_eq!(asks.next(&both, now).as_deref(), Some("b"));
    asks.note("b", read(PERMISSION), now);
    assert_eq!(asks.next(&both, now), None);
    assert!(!asks.note("a", read(PERMISSION), now + REFRESH), "no news");
    assert_eq!(asks.next(&both, now + REFRESH).as_deref(), Some("b"));
    asks.next(&blocked(&["b"]), now);
    assert_eq!(asks.get("a"), None);
}

fn answered(asks: &Asks, at: Instant) {
    let answer = Answer {
        sent: Sent::Delivered,
        to: read(PERMISSION),
        at,
    };
    asks.lock().of.entry("a".into()).or_default().answer = Some(answer);
}

#[test]
fn an_agent_that_asks_the_next_thing_at_once_comes_back() {
    let asks = Asks::default();
    let now = Instant::now();
    asks.note("a", read(PERMISSION), now);
    // The status still says "waiting"; the screen goes on working.
    answered(&asks, now);
    assert!(asks.next(&blocked(&["a"]), now + LOOK * 3).is_some());
    asks.note("a", read("● Working"), now + LOOK * 3);
    assert_eq!(asks.sent("a"), Some(Sent::Delivered));
    let next = read(&PERMISSION.replace("cargo test", "cargo doc"));
    assert!(asks.note("a", next.clone(), now + LOOK * 6));
    assert_eq!(asks.sent("a"), None);
    assert_eq!(asks.get("a"), Some(next));
}

#[test]
fn an_agent_that_waits_long_after_its_answer_comes_back() {
    let asks = Asks::default();
    let now = Instant::now();
    answered(&asks, now);
    asks.note("a", read(PERMISSION), now + LOOK);
    assert_eq!(asks.sent("a"), Some(Sent::Delivered));
    asks.note("a", read(PERMISSION), now + STILL);
    assert_eq!(asks.sent("a"), None);
}

#[test]
fn a_design_without_questions_ends_their_reader() {
    let asks = Asks::default();
    let now = Instant::now();
    let over = Arc::new(AtomicBool::new(false));
    asks.lock().reader = Some(over.clone());
    answered(&asks, now);
    asks.note("b", read(PERMISSION), now);
    asks.note("c", read(PERMISSION), now);
    let sending = Answer {
        sent: Sent::Sending,
        to: read(PERMISSION),
        at: now,
    };
    asks.lock().of.entry("c".into()).or_default().answer = Some(sending);
    // The screen as before is drawn.
    let ended = asks.follow_design(|| panic!("nothing to read"));
    assert!(ended.is_ok() && over.load(Ordering::Acquire));
    assert!(asks.lock().reader.is_none());
    for address in ["a", "b", "c"] {
        assert_eq!(asks.get(address), None, "{address}");
    }
    assert_eq!(asks.sent("a"), None);
    assert_eq!(asks.sent("c"), Some(Sent::Sending), "it is on its way");
    // What it was just reading comes too late.
    assert!(!asks.note_of(&over, "b", read(PERMISSION)));
    assert_eq!(asks.get("b"), None);
}

#[test]
fn a_connection_that_does_not_stand_yet_is_looked_at_again() {
    use crate::{
        settings::screen_design::ScreenDesign,
        shell::design::switch::{screen, set},
    };
    let asks = Asks::default();
    let looks = std::cell::Cell::new(0);
    let link = || {
        looks.set(looks.get() + 1);
        None
    };
    assert!(asks.follow_design(link).is_ok());
    assert_eq!(looks.get(), 0, "the screen as before reads nothing");
    set(ScreenDesign::New);
    assert!(asks.follow_design(link).is_ok() && asks.lock().reader.is_none());
    assert!(asks.follow_design(link).is_ok());
    assert_eq!(looks.get(), 2);
    set(ScreenDesign::AsBefore);
    assert_eq!(screen(), ScreenDesign::AsBefore);
}
