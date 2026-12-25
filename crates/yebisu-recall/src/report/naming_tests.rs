use super::*;

fn argv(words: &[&str]) -> Vec<String> {
    words.iter().map(|word| (*word).to_owned()).collect()
}

fn record(name: Option<&str>, words: &[&str]) -> Record {
    Record {
        address: "t7".to_owned(),
        name: name.map(str::to_owned),
        argv: argv(words),
        cwd: "/home/shin1ohno/yebisu".to_owned(),
        ..Record::default()
    }
}

#[test]
fn programs_behind_their_runners() {
    for (words, wanted) in [
        (&["/usr/bin/claude", "--bare"][..], "claude"),
        (&["node", "/opt/bin/codex.js", "--no-daemon"], "codex"),
        (&["env", "HOME=/x", "/opt/claude"], "claude"),
        (&["python3", "-u", "agent.py"], "agent"),
        (&["-zsh"], "zsh"),
        (&[], ""),
    ] {
        assert_eq!(program(&argv(words)), wanted);
    }
}

#[test]
fn shells_that_wait_for_a_person() {
    for words in [
        &["-zsh"][..],
        &["bash", "--norc", "--noprofile"],
        &["/bin/zsh", "-il"],
        &[],
    ] {
        assert!(is_shell(&argv(words)), "{words:?}");
    }
    for words in [
        &["sh", "-c", "cargo test"][..],
        &["bash", "build.sh"],
        &["bash", "-lc", "x"],
        &["cargo", "test"],
    ] {
        assert!(!is_shell(&argv(words)), "{words:?}");
    }
}

#[test]
fn commands_as_typed() {
    assert_eq!(
        command(&argv(&["sh", "-c", "cd app && npm test"])),
        "cd app && npm test"
    );
    assert_eq!(
        command(&argv(&["/usr/bin/cargo", "test", "-p", "a"])),
        "cargo test -p a"
    );
    assert_eq!(
        command_key(&argv(&["cargo", "test", "-p", "a"])),
        command_key(&argv(&["/bin/cargo", "test"]))
    );
}

#[test]
fn titles_that_name_a_task() {
    let claude = record(None, &["claude"]);
    assert_eq!(
        clean_title("✳ Fix the parser", &claude),
        Some("Fix the parser")
    );
    assert_eq!(clean_title("⠐ 画面を直す", &claude), Some("画面を直す"));
    for title in [
        "Claude Code",
        "✳ Claude Code",
        "claude",
        "zsh",
        "~/yebisu",
        "shin1ohno@tx1:~/yebisu",
        "yebisu",
        "",
    ] {
        assert_eq!(clean_title(title, &claude), None, "{title}");
    }
}

#[test]
fn the_best_name_there_is() {
    let full = Hints {
        title: Some("Fix the parser"),
        instruction: Some("please fix it"),
        command: None,
        shared: false,
        same_title: false,
    };
    let named = record(Some("parser"), &["claude"]);
    assert_eq!(
        task(&named, full),
        ("Fix the parser".to_owned(), NamedBy::Title)
    );
    let untitled = Hints {
        title: None,
        ..full
    };
    assert_eq!(
        task(&named, untitled),
        ("parser".to_owned(), NamedBy::Terminal)
    );
    // One of several tasks in a terminal is not told apart by its name.
    let shared = Hints {
        shared: true,
        ..untitled
    };
    assert_eq!(
        task(&named, shared),
        ("please fix it".to_owned(), NamedBy::Instruction)
    );
    let none = Hints::default();
    let mut labelled = record(None, &["claude"]);
    labelled.labels.insert("task".to_owned(), "docs".to_owned());
    assert_eq!(task(&labelled, none), ("docs".to_owned(), NamedBy::Label));
    let asked = record(None, &["claude", "--model", "opus", "Fix the test in x.rs"]);
    assert_eq!(
        task(&asked, none),
        ("Fix the test in x.rs".to_owned(), NamedBy::Instruction)
    );
    assert_eq!(
        task(&record(None, &["claude"]), none),
        ("yebisu".to_owned(), NamedBy::Directory)
    );
}
