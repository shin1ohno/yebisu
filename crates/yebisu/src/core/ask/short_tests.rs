use super::{super::Press, *};

fn short(label: &str) -> Option<(&'static str, String)> {
    let choice = Choice {
        key: "2".into(),
        label: label.into(),
        detail: String::new(),
        press: Press::Key,
    };
    choice.short().map(|short| (short.word, short.scope))
}

#[test]
fn known_answers_have_one_word_and_their_scope() {
    for (label, word, scope) in [
        ("Yes", "Allow", ""),
        ("Yes, proceed (y)", "Allow", ""),
        ("Allow once", "Allow", ""),
        ("No", "Deny", ""),
        (
            "No, and tell Codex what to do differently (esc)",
            "Deny",
            "",
        ),
        ("No, suggest changes (esc)", "Deny", ""),
        (
            "Yes, and don’t ask again for: git push *",
            "Always allow",
            "git push *",
        ),
        (
            "Yes, and don't ask again for example.com",
            "Always allow",
            "example.com",
        ),
        (
            "Yes, and don't ask again for commands that start with `git push` (p)",
            "Always allow",
            "git push …",
        ),
        (
            "Yes, and always allow access to /src/dist from this project",
            "Always allow",
            "access to /src/dist from this project",
        ),
        ("Allow for this session", "Always allow", "this session"),
        (
            "Yes, and switch to auto mode · auto mode handles these prompts for you",
            "Auto mode",
            "handles these prompts for you",
        ),
        (
            "Yes, and switch to accept edits (auto-approve file edits and common file commands) \
             for this session (shift+tab)",
            "Allow all edits",
            "and common file commands, this session",
        ),
    ] {
        assert_eq!(short(label), Some((word, scope.to_owned())), "{label}");
    }
}

#[test]
fn anything_else_keeps_its_own_words() {
    for label in [
        "Yes, delete everything",
        "Yes, and",
        "yes",
        "No thanks",
        "SQLite",
        "Allow for this session and all others",
        "Yes, and don't ask again for: ",
    ] {
        assert_eq!(short(label), None, "{label}");
    }
}

#[test]
fn an_answer_that_lasts_always_says_for_what() {
    for (pattern, word, scope) in KNOWN {
        let once = matches!(*word, "Allow" | "Deny");
        assert!(once || !scope.is_empty(), "{pattern}");
        let lasts = [
            "again",
            "always",
            "future",
            "session",
            "conversation",
            "auto mode",
        ]
        .iter()
        .any(|word| pattern.contains(word));
        assert!(!(lasts && once), "{pattern} is wider than {word}");
        assert_eq!(pattern.contains('*'), scope.contains('*'), "{pattern}");
    }
}
