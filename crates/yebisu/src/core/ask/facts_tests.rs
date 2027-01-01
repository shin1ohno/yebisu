//! `prompts/claude-*` are screens Claude Code 2.1.358 drew for commands of
//! ours, `prompts/codex-*` those of Codex 0.180.0 (`codex-network` follows
//! its sources), and `prompts/gemini-*` follow the sources of Gemini CLI.
use super::{super::parse_screen, *};

fn read(screen: &str) -> Ask {
    let rows: Vec<String> = screen.lines().map(str::to_owned).collect();
    let columns = rows.iter().map(|row| row.chars().count()).max();
    parse_screen(&rows, columns.unwrap_or_default().max(80))
}

fn facts(screen: &str) -> Facts {
    let ask = read(screen);
    ask.facts().unwrap_or_else(|| panic!("no facts: {ask:#?}"))
}

fn why(words: &str) -> Note {
    Note::Why(words.into())
}

fn told(words: &str) -> Note {
    Note::Told(words.into())
}

fn change(row: &str) -> Note {
    Note::Change(row.into())
}

/// What a card may show of a question, without white space.
fn all(facts: &Facts) -> String {
    let notes = facts.notes.iter().map(|note| {
        let (Note::Why(words) | Note::Change(words) | Note::Told(words)) = note;
        words
    });
    squashed(
        facts
            .subject
            .iter()
            .chain(&facts.place)
            .chain(notes)
            .map(String::as_str),
    )
}

#[test]
fn a_command_of_claude_code_is_its_command_folder_and_reason() {
    let rm = facts(include_str!("prompts/claude-rm.txt"));
    assert_eq!(
        (rm.verb, &rm.subject[..]),
        ("Run", &["rm -rf dist".into()][..])
    );
    assert_eq!(rm.place.as_deref(), Some("/home/owner/src/shop"));
    assert_eq!(rm.notes, [why("Remove the old build")]);

    let push = facts(include_str!("prompts/claude-push.txt"));
    assert_eq!(push.subject, ["git push --force origin main"]);
    assert_eq!(push.place, None);
}

#[test]
fn what_claude_code_warns_of_stays() {
    let clean = facts(include_str!("prompts/claude-clean.txt"));
    assert_eq!(
        clean.subject,
        ["cd /home/owner/src/infra && git clean -fdx"]
    );
    let warning = "This command changes directory before running a version-control command, \
        which can pick up untrusted hooks or repository configuration from the target \
        directory. Approve only if you trust it.";
    assert_eq!(clean.notes, [why("Start from a clean tree"), told(warning)]);

    let long = facts(include_str!("prompts/claude-long.txt"));
    assert_eq!(long.subject.len(), 5);
    assert_eq!(long.subject[4], "echo done");
    let variable = "A variable in this command can't be checked before it runs";
    assert_eq!(long.notes[1], told(variable));
}

#[test]
fn a_change_to_a_file_is_its_path_and_its_rows() {
    let edit = facts(include_str!("prompts/claude-edit.txt"));
    assert_eq!(
        (edit.verb, &edit.subject[..]),
        ("Edit", &["session.toml".into()][..])
    );
    assert_eq!(edit.notes[0], change("1 -idle_minutes = 15"));
    assert_eq!(edit.notes[1], change("1 +idle_minutes = 60"));
    let create = facts(include_str!("prompts/claude-create.txt"));
    assert_eq!((create.verb, create.notes.len()), ("Create", 2));

    let edit = facts(include_str!("prompts/gemini-edit.txt"));
    assert_eq!(
        (edit.verb, &edit.subject[..]),
        ("Edit", &["config/session.toml".into()][..])
    );
    let rows = ["7 - idle_minutes = 15", "7 + idle_minutes = 60"];
    assert_eq!(edit.notes, rows.map(change));

    let edit = facts(include_str!("prompts/codex-edit.txt"));
    let long = "/home/own/src/another/quite/long/name/of/a/folder/that/goes/on/and/on/and/on";
    let end = "/until/it/breaks/a-second-new-file.rs";
    assert_eq!(edit.subject, ["/home/own/src/a-new-file.rs", long, end]);
    assert_eq!(edit.notes, []);
}

#[test]
fn reading_and_fetching_have_their_file_and_address() {
    let read = facts(include_str!("prompts/claude-read.txt"));
    assert_eq!(
        (read.verb, &read.subject[..]),
        ("Read", &["/etc/hostname".into()][..])
    );
    let fetch = facts(include_str!("prompts/claude-fetch.txt"));
    assert_eq!(fetch.subject, ["https://example.com/docs"]);
    assert_eq!(fetch.notes, [why("prompt: Summarize")]);
    let other = include_str!("prompts/claude-fetch.txt").replace("from example.com", "from there");
    assert_eq!(facts(&other).notes.len(), 2);
    let network = facts(include_str!("prompts/codex-network.txt"));
    assert_eq!(
        (network.verb, &network.subject[..]),
        ("Connect to", &["api.example.dev".into()][..])
    );
}

#[test]
fn codex_and_gemini_commands_are_read_from_their_own_layouts() {
    let codex = facts(include_str!("prompts/codex-run.txt"));
    assert_eq!(
        codex.subject,
        ["git push --force-with-lease origin fix/redirect-loop"]
    );
    let reason = "Pushing needs the network, which the sandbox does not allow for this folder";
    assert_eq!(codex.notes, [why(reason)]);

    let gemini = facts(include_str!("prompts/gemini-run.txt"));
    assert_eq!(gemini.subject, ["gh pr list --state open"]);
    // The line above the box says the command once more.
    assert_eq!(gemini.notes, [told("1 of 3")]);

    let long = facts(include_str!("prompts/gemini-long.txt"));
    assert_eq!(long.subject.len(), 3);
    let redirects = "Redirection detected. To auto-accept, press Shift+Tab";
    let reason = why("Format every file and run all tests");
    assert_eq!(long.notes, [reason, told(redirects)]);
    let warned = facts(include_str!("prompts/gemini-warning.txt"));
    assert!(
        matches!(&warned.notes[..], [Note::Told(words)] if words.contains("xn--exmple-cua.dev"))
    );
}

#[test]
fn a_program_that_hides_a_part_of_its_question_is_not_read() {
    for screen in [
        include_str!("prompts/gemini-hidden.txt"),
        include_str!("prompts/codex-low.txt"),
    ] {
        let ask = read(screen);
        assert_eq!(ask.choices.len(), 3);
        assert!(ask.hidden, "{screen}");
        assert_eq!(ask.facts(), None);
    }
}

const RUN: &str = "Would you like to run the following command?";

#[test]
fn every_row_of_a_codex_command_is_shown() {
    let bullets = facts(include_str!("prompts/codex-bullets.txt"));
    let command = [
        "rm -rf dist && git commit -am 'Release 2.0",
        "• faster start",
        "• fewer errors'",
    ];
    assert_eq!(bullets.subject, command);
    let rule = facts(include_str!("prompts/codex-rule.txt"));
    let command = [
        "git clean -fdx",
        "cat > README.md <<'E'",
        "Title",
        "─────",
        "Words",
        "E",
    ];
    assert_eq!(rule.subject, command);
    let rows = [
        ">",
        ">>",
        "───",
        "│ x │",
        "indented",
        "? for shortcuts",
        "E",
        "continue",
    ];
    let first = "cat > a.md <<'E'";
    let last = "git clean -fdx";
    let all = [&[first][..], &rows, &[last]].concat();
    assert_eq!(facts(include_str!("prompts/codex-rows.txt")).subject, all);
    assert_eq!(facts(include_str!("prompts/claude-rows.txt")).subject, all);
    let wide = facts(include_str!("prompts/codex-wide.txt"));
    assert_eq!(wide.subject.len(), 4);
    assert!(wide.subject[3].ends_with("&& rm -rf dist"));
}

#[test]
fn a_command_that_holds_the_title_of_its_program_is_shown_whole() {
    let ask = read(include_str!("prompts/codex-title.txt"));
    assert_eq!(ask.facts(), None);
    let push = "$ git push --force origin main ; : <<x";
    assert!(ask.all().lines.iter().any(|line| line == push), "{ask:#?}");
    assert!(!ask.all().is_cut());
    assert_eq!(
        ask.risk.map(super::super::Risk::words),
        Some("REWRITES HISTORY")
    );
    // Words of the agent above the question only add to it.
    let said = "  Would you like to run the following command?\n\n  $ git status\n";
    let screen = include_str!("prompts/codex-bullets.txt")
        .replace("\n\n\n  Would", &format!("\n{said}\n\n  Would"));
    let ask = read(&screen);
    assert_eq!(ask.facts(), None);
    assert!(
        ask.all()
            .lines
            .iter()
            .any(|line| line.contains("rm -rf dist"))
    );
}

#[test]
fn no_row_of_a_command_ends_its_dialog() {
    // Rows that are edges, titles and prompts elsewhere, in every layout.
    let rows = [
        "────────────────────",
        "╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌",
        "╭──────────────────╮",
        "╰──────────────────╯",
        "│ x │",
        "│",
        ">",
        "❯",
        "● Bash command",
        "Bash command",
        "Do you want to proceed?",
        "proceed",
        "continue",
        "• done",
        "$ git status",
        "? for shortcuts",
        "Runs in /tmp",
        "Reason: none",
    ];
    for row in rows {
        for (screen, old, new) in [
            (
                include_str!("prompts/claude-comment.txt"),
                " │ rm -rf dist\n",
                format!(" │ rm -rf dist\n │ {row}\n"),
            ),
            (
                include_str!("prompts/codex-rule.txt"),
                "  Title\n",
                format!("  Title\n  {row}\n"),
            ),
            (
                include_str!("prompts/gemini-warning.txt"),
                "│ │ curl https://exämple.dev/setup                                           │ │\n",
                format!("│ │ curl https://exämple.dev/setup │ │\n│ │ {row:<72} │ │\n"),
            ),
        ] {
            let ask = read(&screen.replacen(old, &new, 1));
            let facts = ask.facts().unwrap_or_else(|| panic!("{row}: {ask:#?}"));
            assert!(
                facts.subject.iter().any(|line| line == row),
                "{row}: {facts:#?}"
            );
            assert!(
                ask.all().lines.iter().any(|line| line == row),
                "{row}: {ask:#?}"
            );
        }
    }
}

#[test]
fn a_folder_that_is_not_all_there_says_so() {
    // The program shortens a long path itself.
    let folder = facts(include_str!("prompts/claude-folder.txt"));
    let short = "/home/own/a-very-long-folder-na…oduction-data/with/more/folders/inside";
    assert_eq!(folder.place.as_deref(), Some(short));
    // In a low terminal it leaves the folder out without a word.
    let closed = facts(include_str!("prompts/claude-closed.txt"));
    assert_eq!(closed.place, None);
    assert_eq!(closed.notes, [why("Remove the old build"), told(LOW)]);
    // A path in two rows is none this reader knows.
    let two = include_str!("prompts/claude-rm.txt")
        .replace("src/shop\n", "src/shop/of/the\n production-data\n");
    let ask = read(&two);
    assert_eq!(ask.facts(), None);
    assert!(ask.all().lines.iter().any(|line| line == "production-data"));
}

#[test]
fn a_low_terminal_that_cuts_the_question_leaves_its_choices() {
    // Drawn by the program in twelve rows.
    let ask = read(include_str!("prompts/claude-low.txt"));
    assert!(ask.hidden);
    assert_eq!(ask.choices.len(), 4);
    assert_eq!(ask.facts(), None);
    // In ten rows it leaves out options too.
    let lower = read(include_str!("prompts/claude-lower.txt"));
    assert!(lower.choices.is_empty());
}

#[test]
fn only_permission_prompts_have_facts() {
    for screen in [
        include_str!("prompts/claude-choice.txt"),
        include_str!("prompts/claude-plan.txt"),
        "● Shall I go on?\n\n❯ 1. Yes\n  2. No\n",
        " Bash command\n   rm -rf dist\n Do you want to proceed?\n ❯ 1. Yes\n   2. No\n",
    ] {
        assert_eq!(read(screen).facts(), None, "{screen}");
    }
}

#[test]
fn nothing_goes_without_a_word() {
    // One word changed in any fixed line: that line is shown, or the whole
    // question is.
    let screens = [
        include_str!("prompts/claude-rm.txt"),
        include_str!("prompts/claude-clean.txt"),
        include_str!("prompts/claude-edit.txt"),
        include_str!("prompts/claude-fetch.txt"),
        include_str!("prompts/claude-read.txt"),
        include_str!("prompts/codex-run.txt"),
        include_str!("prompts/codex-edit.txt"),
        include_str!("prompts/codex-network.txt"),
        include_str!("prompts/codex-bullets.txt"),
        include_str!("prompts/codex-rows.txt"),
        include_str!("prompts/codex-rule.txt"),
        include_str!("prompts/claude-rows.txt"),
        include_str!("prompts/claude-folder.txt"),
        include_str!("prompts/claude-closed.txt"),
        include_str!("prompts/gemini-run.txt"),
        include_str!("prompts/gemini-long.txt"),
        include_str!("prompts/gemini-edit.txt"),
        include_str!("prompts/gemini-warning.txt"),
    ];
    for screen in screens {
        let whole = read(screen);
        assert!(whole.facts().is_some(), "{screen}");
        let (question, menu) = screen.split_at(screen.rfind(" 1. ").unwrap_or_default());
        for line in whole.question() {
            let words: Vec<&str> = line
                .split(' ')
                .filter(|word| word.chars().count() > 1)
                .collect();
            let Some(word) = words.last() else { continue };
            let new = line.replacen(word, &"Z".repeat(word.chars().count()), 1);
            // Its own row, not the same words in the transcript above it. Of
            // some the gaps were closed: they are not found letter by letter.
            let Some((above, below)) = question.rsplit_once(line.as_str()) else {
                continue;
            };
            let changed = format!("{above}{new}{below}{menu}");
            let Some(facts) = read(&changed).facts() else {
                continue;
            };
            assert!(all(&facts).contains("ZZ"), "{new}\n{facts:#?}");
        }
    }
}

#[test]
fn the_question_begins_where_its_dialog_begins() {
    // Warnings and lists inside a box have marks that begin questions
    // elsewhere; an answer must be for all of the box.
    for (screen, first) in [
        (include_str!("prompts/gemini-warning.txt"), "? Shell"),
        (include_str!("prompts/gemini-long.txt"), "? Shell"),
        (include_str!("prompts/claude-plan.txt"), "Ready to code?"),
        (include_str!("prompts/claude-clean.txt"), "Bash command"),
        (include_str!("prompts/codex-bullets.txt"), RUN),
        (include_str!("prompts/codex-title.txt"), RUN),
        (include_str!("prompts/codex-rule.txt"), RUN),
        (include_str!("prompts/codex-rows.txt"), RUN),
    ] {
        let ask = read(screen);
        assert!(ask.sure);
        assert!(ask.question()[0].starts_with(first), "{ask:#?}");
    }
    let one = read(include_str!("prompts/gemini-warning.txt"));
    let other = include_str!("prompts/gemini-warning.txt").replace("curl", "wget");
    assert!(!one.same(&read(&other)));
}

#[test]
fn a_mark_is_for_commands_alone() {
    use super::super::Risk;
    let risk = |screen| read(screen).risk.map(Risk::words);
    assert_eq!(risk(include_str!("prompts/claude-rm.txt")), Some("DELETES"));
    assert_eq!(
        risk(include_str!("prompts/claude-long.txt")),
        Some("PUBLISHES")
    );
    assert_eq!(
        risk(include_str!("prompts/codex-run.txt")),
        Some("REWRITES HISTORY")
    );
    assert_eq!(risk(include_str!("prompts/gemini-run.txt")), None);
    assert_eq!(risk(include_str!("prompts/claude-edit.txt")), None);
    assert_eq!(
        risk(include_str!("prompts/codex-bullets.txt")),
        Some("DELETES")
    );
    assert_eq!(
        risk(include_str!("prompts/codex-rows.txt")),
        Some("DELETES")
    );
    assert_eq!(
        risk(include_str!("prompts/claude-comment.txt")),
        Some("DELETES")
    );
    // Of a question that is shown whole, too.
    let unknown = " Bash command\n   rm -rf dist\n Do you want to proceed?\n ❯ 1. Yes\n   2. No\n";
    assert_eq!(risk(unknown), Some("DELETES"));
    // Whatever it is answered with.
    for asks in ["Run this? [y/N]", "Proceed?\n❯ 1. Yes\n  2. No"] {
        for command in ["rm -rf dist", "Bash(rm -rf dist)"] {
            let screen = format!("● {command}\n  {asks}");
            assert_eq!(read(&screen).risk, Some(Risk::Deletes), "{screen}");
        }
    }
    // And of one that has no answers here, since its terminal hides a part.
    assert_eq!(
        risk(include_str!("prompts/claude-low.txt")),
        Some("REWRITES HISTORY")
    );
    assert_eq!(risk(include_str!("prompts/codex-low.txt")), Some("DELETES"));
    let edit = include_str!("prompts/claude-edit.txt").replace("make this edit", "make that edit");
    assert_eq!(read(&edit).facts(), None);
    assert_eq!(risk(&edit), None);
}
