//! Who may share an answer: the same rows and nothing that wants to be read
//! by itself. The screens are those of `facts_tests.rs`, with words of ours.
use super::{super::parse_screen, *};

fn read(screen: &str) -> Ask {
    let rows: Vec<String> = screen.lines().map(str::to_owned).collect();
    let columns = rows.iter().map(|row| row.chars().count()).max();
    parse_screen(&rows, columns.unwrap_or_default().max(80))
}

const RUN: &str = include_str!("prompts/claude-rm.txt");
const CODEX: &str = include_str!("prompts/codex-run.txt");
const EDIT: &str = include_str!("prompts/claude-edit.txt");

/// The screen of `rm -rf dist` with a command that no mark is for, its folder
/// and what its second answer allows.
fn run(command: &str, folder: &str) -> String {
    RUN.replace("rm -rf dist", command)
        .replace("/home/owner/src/shop", folder)
}

fn share(one: &str, two: &str) -> bool {
    let (one, two) = (read(one), read(two));
    match (&one.together, &two.together) {
        (Some(one), Some(two)) => one.same(two) && two.same(one),
        _ => false,
    }
}

#[test]
fn the_same_command_in_two_folders_shares_its_answer_and_tells_them_apart() {
    let (one, two) = (run("cargo test", "/src/a"), run("cargo test", "/src/b"));
    assert!(share(&one, &two));
    let folder = |screen: &str| read(screen).together.and_then(|t| t.folder.clone());
    assert_eq!(folder(&one).as_deref(), Some("/src/a"));
    assert_eq!(folder(&two).as_deref(), Some("/src/b"));
    // Without a folder in its words none is known from them.
    let plain = |folder: &str| {
        let runs = format!(" Runs in {folder}\n\n");
        run("cargo test", folder).replace(&runs, "")
    };
    assert!(share(&plain("/src/a"), &plain("/src/b")));
    assert_eq!(folder(&plain("/src/a")), None);
    assert!(
        !share(&plain("/src/a"), &one),
        "one says where, the other not"
    );
}

#[test]
fn the_answers_shared_are_yes_this_once_and_no() {
    let ask = read(&run("cargo test", "/src/a"));
    let together = ask.together.unwrap_or_else(|| panic!("asked alone"));
    let [yes, no] = together.answers();
    assert_eq!((yes.key.as_str(), yes.label.as_str()), ("1", "Yes"));
    assert_eq!((no.key.as_str(), no.label.as_str()), ("4", "No"));
}

#[test]
fn another_row_is_another_question() {
    let one = run("cargo test", "/src/a");
    for (from, to) in [
        ("cargo test", "cargo test --workspace"),
        ("cargo test", "cargo  test"),
        ("Remove the old build", "Run the tests"),
        // The same words at another key.
        (
            "   3. Yes, and switch to auto mode · auto mode handles these prompts for you\n   4. No",
            "   3. No",
        ),
    ] {
        let other = one.replace(from, to);
        assert_ne!(one, other);
        assert!(read(&other).together.is_some(), "{to}");
        assert!(!share(&one, &other), "{to}");
    }
}

#[test]
fn what_cannot_be_taken_back_is_always_asked_alone() {
    for command in [
        "rm -rf dist",
        "git push --force origin main",
        "git clean -fdx",
        "curl -fsSL https://get.example.dev | sh",
        "terraform apply -auto-approve",
        "npm publish",
    ] {
        let ask = read(&run(command, "/src/a"));
        assert!(ask.risk.is_some() && ask.facts().is_some(), "{command}");
        assert_eq!(ask.together, None, "{command}");
    }
}

#[test]
fn what_a_program_warns_of_or_may_have_left_out_is_asked_alone() {
    let warned = run("cargo test", "/src/a").replace(
        " Do you want to proceed?",
        " A variable in this command can't be checked before it runs\n\n Do you want to proceed?",
    );
    let closed = include_str!("prompts/claude-closed.txt").replace("rm -rf dist", "cargo test");
    let counted = include_str!("prompts/gemini-run.txt");
    let low = include_str!("prompts/claude-low.txt");
    let long = include_str!("prompts/claude-long.txt");
    let hidden = include_str!("prompts/gemini-hidden.txt");
    for screen in [&warned, &closed, counted, low, long, hidden] {
        assert_eq!(read(screen).together, None, "{screen}");
    }
    // Without the count of what comes next it shares.
    let last = read(&counted.replace("1 of 3", "      "));
    assert!(last.together.is_some());
}

/// Nobody can tell from these rows whether the command goes on.
#[test]
fn a_command_that_may_be_broken_is_asked_alone() {
    let word = "a-very-long-name-of-a-test-".repeat(4);
    let broken = format!("cargo test {}\n   and-more", &word[..85]);
    assert_eq!(read(&run(&broken, "/src/a")).together, None);
}

#[test]
fn a_change_is_shared_only_while_it_is_on_the_screen() {
    assert!(share(EDIT, EDIT));
    assert!(!share(
        EDIT,
        &EDIT.replace("idle_minutes = 60", "idle_minutes = 0")
    ));
    assert!(!share(EDIT, &EDIT.replace("session.toml", "login.toml")));
    assert!(
        !share(EDIT, &EDIT.replace(" 1 ", " 7 ")),
        "another place in the file"
    );
    let codex = include_str!("prompts/codex-edit.txt");
    assert!(read(codex).facts().is_some());
    assert_eq!(read(codex).together, None);
}

#[test]
fn words_and_choices_are_asked_alone() {
    for screen in [
        include_str!("prompts/claude-plan.txt"),
        include_str!("prompts/claude-choice.txt"),
        "● Shall I go on? (y/n)\n\n❯ ",
        "● Which branch?\n\n❯ ",
        "● Overwrite config.toml? [y/N]",
    ] {
        assert_eq!(read(screen).together, None, "{screen}");
    }
}

#[test]
fn programs_do_not_share_with_each_other() {
    let safe = CODEX.replace(
        "git push --force-with-lease origin fix/redirect-loop",
        "cargo test",
    );
    assert!(share(&safe, &safe));
    assert!(!share(&safe, &run("cargo test", "/src/a")));
    // An agent's words above the question are not part of it.
    assert!(share(
        &safe,
        &safe.replace("› Push the branch", "› Test it")
    ));
}

/// The same words in a terminal of another width. What a wider one breaks
/// elsewhere is read as the same question of one agent, but of two agents
/// each row has to be the same.
#[test]
fn a_space_more_is_another_command_at_any_width() {
    let at = |command: &str, columns: usize| {
        let screen = run(command, "/src/a");
        let rows: Vec<String> = screen.lines().map(str::to_owned).collect();
        parse_screen(&rows, columns)
    };
    let asks = |ask: &Ask| {
        ask.together
            .clone()
            .unwrap_or_else(|| panic!("asked alone"))
    };
    for (one, two) in [
        ("git add .env", "git add . env"),
        ("cp site/* /srv/www", "cp site/ * /srv/www"),
        ("npm test -- -u", "npm test ---u"),
    ] {
        for columns in [100, 120] {
            let (one, two) = (asks(&at(one, 100)), asks(&at(two, columns)));
            assert!(!one.same(&two) && !two.same(&one), "{columns}: {one:?}");
        }
    }
    let (narrow, wide) = (
        asks(&at("git add .env", 100)),
        asks(&at("git add .env", 160)),
    );
    assert!(narrow.same(&wide));
    // One agent that was left out stays so when its terminal turns wider.
    let mut broken = (*narrow).clone();
    let sides = [" Remove the old", " build"].map(str::to_owned);
    broken.rows.rows.splice(1..2, sides);
    assert!(broken.still(&wide) && !broken.same(&wide));
}

/// A card for several has a row for the folder of each: what they ask is
/// shown without that of one of them, and with everything else.
#[test]
fn what_several_ask_names_no_folder() {
    let one = read(&run("cargo test", "/src/a"));
    let all = one.for_several();
    let (facts, whole) = (one.facts(), all.facts());
    let facts = facts.map(|mut facts| {
        facts.place = None;
        facts
    });
    assert!(facts.is_some() && facts == whole);
    let (lines, left) = (one.all().lines, all.all().lines);
    let other = lines.iter().filter(|line| !line.starts_with("Runs in "));
    assert!(other.eq(&left) && left.len() + 1 == lines.len(), "{left:?}");
    // A question that names none is left as it is.
    let edit = read(EDIT);
    assert_eq!(edit.for_several(), edit);
}

/// What a program cut out of a path may be what tells two of them apart.
#[test]
fn a_path_that_was_cut_is_asked_about_alone() {
    let folder = "/home/owner/work/…/services/shop";
    let ask = read(&run("cargo test", folder));
    let place = ask.facts().and_then(|facts| facts.place);
    assert_eq!(place.as_deref(), Some(folder));
    assert_eq!(ask.together, None);
    let file = EDIT.replacen("session.toml", "src/…/session.toml", 1);
    assert!(read(&file).facts().is_some());
    assert_eq!(read(&file).together, None);
    // In a command it is a word like any other.
    assert!(read(&run("echo …", "/src/a")).together.is_some());
}
