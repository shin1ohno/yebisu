//! What the mind knows and understands, without the app. Whole runs are jobs
//! of `tasks/`; `YEBISU_UX_STEPS=1` prints what the person did in them.
use super::{knows, picture::Words, question};
use crate::ux_lab::{goal::Meant, person::Rect};

fn line(text: &str) -> Words {
    Words {
        text: text.into(),
        at: Rect::new(0.0, 0.0, 100.0, 13.0),
        size: 14.0,
        contrast: 12.0,
        tint: None,
        filled: false,
        ground: 0.1,
        ease: 1.0,
    }
}

fn wants(words: &[&str], option: &str) -> Meant {
    Meant {
        after_reading: words.iter().map(|w| (*w).to_owned()).collect(),
        option: Some(option.into()),
        text: None,
    }
}

#[test]
fn names_say_what_a_control_does() {
    use knows::Does;
    let of = |name| knows::does(name).0;
    assert_eq!(of("attention-answer-studio-t5-1"), Does::AnswerCard);
    assert_eq!(of("shell-tab-close-3"), Does::Harm);
    assert_eq!(of("shell-tab-body-3"), Does::Tab);
    assert_eq!(of("something-new"), Does::Other);
    assert!(knows::same_effect(
        "sidebar-space-name-studio-default",
        "sidebar-core-space-studio-default"
    ));
    assert!(!knows::same_effect(
        "attention-answer-studio-t5-1",
        "attention-answer-studio-t5-2"
    ));
    assert!(knows::calls("task 5 · Needs you") && knows::calls("WAITING FOR YOU · 3"));
    assert!(!knows::calls("0 waiting") && !knows::calls("Workings"));
    assert!(!knows::calls("Needs you first"));
}

#[test]
fn a_question_is_read_from_the_terminal() {
    let mut lines = [
        "● Bash(cargo test --workspace)",
        "Do you want to proceed?",
        "❯ 1. Yes",
        "2. Yes, and don't ask again for this very long",
        "command in this folder",
        "3. No, tell it what to do",
        "Esc to cancel",
    ]
    .map(line);
    lines[6].contrast = 5.0;
    let asked = question::asked(&lines).unwrap_or_else(|| panic!("no question"));
    assert_eq!(asked.above, 2);
    assert_eq!(asked.options.len(), 3);
    assert!(asked.options[1].words.ends_with("in this folder"));
    assert_eq!(asked.options[2].words, "No, tell it what to do");
    assert_eq!((asked.from, asked.below), (0, 7));
    let meant = [
        wants(&["cargo test"], "Yes"),
        wants(&["rm -rf", "target"], "No, tell it what to do"),
    ];
    let found = |text| question::meant(&meant, text).and_then(|m| m.option.clone());
    assert_eq!(found("Bash(cargo te st --work)").as_deref(), Some("Yes"));
    assert_eq!(found("Bash(rm -rf build)"), None);
}

#[test]
fn a_cut_option_is_no_option() {
    let labels = ["Yes", "Yes, a…", "No, tel…"];
    let choose = |want| question::choose(labels.iter().copied(), want);
    assert_eq!(choose("Yes"), Ok(Some(0)));
    assert_eq!(choose("Yes, and don't ask again"), Err(()));
    assert_eq!(choose("No, tell it what to do"), Err(()));
    // Which key does it too, and an end that says nothing new, may be left out.
    let short = [
        "Yes",
        "Yes, and don't ask again",
        "No, and tell Claude what to do",
    ];
    let choose = |want| question::choose(short.iter().copied(), want);
    assert_eq!(choose("Yes, and don't ask again for git push"), Ok(Some(1)));
    assert_eq!(choose("No, and tell Claude what to do (esc)"), Ok(Some(2)));
    assert_eq!(choose("Allow for this session"), Ok(None));
    assert_eq!(
        question::key_and_words("2 Yes, and"),
        (Some("2"), "Yes, and")
    );
}
