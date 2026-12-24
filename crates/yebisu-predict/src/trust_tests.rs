//! The parts of a prompt that stay, and what names a secret.
use super::*;

#[test]
fn a_prompt_keeps_its_skeleton_in_another_directory() {
    let same = [
        ("lab@host:~/demo$ ", "lab@host:/etc/ssh$ "),
        ("lab ~/demo ❯ ", "lab ~ ❯ "),
        ("[12:03] ~/a % ", "[9:41] ~/b/c % "),
        ("$ ", "$ "),
    ];
    for (one, other) in same {
        assert_eq!(skeleton(one), skeleton(other), "{one}");
    }
    for (one, other) in [
        ("lab ~ $ ", "root ~ # "),
        ("$ ", "token $ "),
        ("~/demo> ", "$ > "),
        ("~/demo> ", "> "),
        ("$ ", "$"),
    ] {
        assert_ne!(skeleton(one), skeleton(other), "{one}");
    }
}

#[test]
fn short_words_count_only_on_their_own() {
    for text in [
        "Enter PIN: ",
        "pin",
        "OTP code: ",
        "PASSWORD",
        "パスワード: ",
        "[sudo] x: ",
    ] {
        assert!(secret(text), "{text}");
    }
    for text in ["shopping: ", "spin> ", "Name: ", "laptop$ "] {
        assert!(!secret(text), "{text}");
    }
}

#[test]
fn a_name_is_believed_once_it_can_be_this_runs() {
    let mut front = Front::default();
    let second = Duration::from_secs(1);
    front.hear(second, Some("bash"), Some(true), None);
    assert!(front.sure());
    // The shell stopped reading; what runs now is not known yet.
    front.hear(2 * second, Some("bash"), Some(false), None);
    assert!(!front.sure());
    front.answer(2 * second);
    assert!(!front.sure());
    front.answer(4 * second);
    assert!(front.sure());
}

#[test]
fn a_shells_prompt_is_told_by_its_sign() {
    for text in [
        "$ ",
        "lab@host:~$ ",
        "➜  demo git:(main) ",
        "~ \u{e0b0} ",
        "└─❯ ",
    ] {
        assert!(shellish(text), "{text}");
    }
    for text in ["Name: ", "", "Enter -> now", "demo "] {
        assert!(!shellish(text), "{text}");
    }
}
