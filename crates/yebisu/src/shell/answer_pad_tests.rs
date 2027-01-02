use super::{read::of, *};
use crate::shell::HerdrKind;

const GUARD: Duration = Duration::from_millis(350);

fn screen(text: &str) -> Question {
    let rows: Vec<String> = text.lines().map(str::to_owned).collect();
    of(&rows, 60)
}

fn keys(question: &Question) -> Vec<(&str, &str)> {
    let choices = question.choices.iter();
    choices
        .map(|choice| (choice.key.as_str(), choice.label.as_str()))
        .collect()
}

fn shown(pane: &str, question: Question) -> Shown {
    Shown {
        agent: AgentIdentity {
            host: "studio".into(),
            kind: HerdrKind::Herdr2,
            pane: pane.into(),
        },
        destination: Destination {
            generation: 1,
            epoch: 0,
            boot: "boot".into(),
            target: crate::terminal::InputTarget::Pane(pane.into()),
        },
        question,
    }
}

const CARGO: &str = " Bash command
   cargo test
 Do you want to proceed?
 ❯ 1. Yes
   2. Yes, and don't ask again for cargo test commands in
      /home/owner/src/api
   3. No, and tell Claude what to do differently (esc)

 Esc to cancel · Tab to amend";

#[test]
fn a_choice_that_goes_on_below_is_read_whole() {
    let question = screen(CARGO);
    let second = "Yes, and don't ask again for cargo test commands in /home/owner/src/api";
    assert_eq!(
        keys(&question),
        [
            ("1", "Yes"),
            ("2", second),
            ("3", "No, and tell Claude what to do differently (esc)")
        ]
    );
    assert_eq!(question.words.last(), Some("Do you want to proceed?"));
}

#[test]
fn the_pad_knows_what_a_known_prompt_is_about() {
    let known = include_str!("../core/ask/prompts/claude-rm.txt");
    let question = screen(known);
    let facts = question.facts.unwrap_or_else(|| panic!("no facts"));
    assert_eq!(facts.subject, ["rm -rf dist"]);
    assert_eq!(screen(CARGO).facts, None, "an older layout");
}

#[test]
fn choices_in_a_box_and_with_other_marks_are_read() {
    let question = screen("│ Allow?          │\n│ ● 1. Yes, once  │\n│   2. No (esc)   │\n╰─╯");
    assert_eq!(keys(&question), [("1", "Yes, once"), ("2", "No (esc)")]);
    let question = screen("Allow?\n› 1. Yes\n  2. No");
    assert_eq!(keys(&question), [("1", "Yes"), ("2", "No")]);
}

#[test]
fn a_list_in_the_agents_words_is_not_a_question() {
    let plan = "I will:\n1. Edit the parser\n2. Run the tests\nShall I go on?\n› ";
    assert!(screen(plan).choices.is_empty());
    // Nor are choices that were answered a while ago.
    let old = "❯ 1. Yes\n  2. No\na\nb\nc\nd\ne\nf";
    assert!(screen(old).choices.is_empty());
    assert!(screen("").choices.is_empty());
}

#[test]
fn the_mark_may_move_and_the_question_stays_the_same() {
    let moved = "Allow?\n  1. Yes\n❯ 2. No";
    assert_eq!(screen("Allow?\n❯ 1. Yes\n  2. No"), screen(moved));
}

#[test]
fn buttons_that_mean_something_else_now_are_off_for_a_moment() {
    let now = Instant::now();
    let mut pad = PadState::default();
    pad.shows(Some(shown("a", screen(CARGO))), now);
    assert!(pad.guarded(now));
    assert!(!pad.guarded(now + GUARD));
    // The same question drawn again, or output while there is none to read.
    let later = now + GUARD * 2;
    pad.shows(Some(shown("a", screen(CARGO))), later);
    assert!(!pad.guarded(later));
    let other = CARGO.replace("cargo test", "git push --force");
    pad.shows(Some(shown("a", screen(&other))), later);
    assert!(pad.guarded(later));
    pad.shows(Some(shown("b", screen(&other))), later + GUARD);
    assert!(pad.guarded(later + GUARD));
}

#[test]
fn what_covered_the_pad_leaves_it_off_for_a_moment() {
    let now = Instant::now();
    let mut pad = PadState::default();
    let question = || Some(shown("a", screen(CARGO)));
    for (at, covered, guarded) in [
        (0, false, true), // it has just come
        (2, false, false),
        (3, true, true),
        (5, true, false),
        (6, false, true), // the sheet went
        (8, false, false),
    ] {
        let now = now + GUARD * at;
        pad.lies_under(covered, now);
        pad.shows(question(), now);
        assert_eq!(pad.guarded(now), guarded, "{at}");
    }
}

#[test]
fn questions_that_end_alike_are_two() {
    // Claude Code warns of both in the same words, with the same answers.
    let first = include_str!("../core/ask/prompts/claude-clean.txt");
    let second = first.replace("src/infra", "src/shop");
    let now = Instant::now();
    let mut pad = PadState::default();
    pad.shows(Some(shown("a", screen(first))), now);
    pad.typed(now + GUARD);
    let next = now + GUARD + Duration::from_millis(120);
    pad.shows(Some(shown("a", screen(&second))), next);
    // The pause for the first one is over, and that for a finger begins.
    assert!(!pad.sending() && pad.guarded(next));
    assert!(pad.guarded(next + GUARD - Duration::from_millis(1)));
    assert!(!pad.guarded(next + GUARD));
    assert!(!screen(first).same(&screen(&second)));
    // At another width it is the same question.
    let narrow = first.replace("command, which", "command,\n │ which");
    let rows: Vec<String> = narrow.lines().map(str::to_owned).collect();
    assert!(screen(first).same(&of(&rows, 50)));
}

#[test]
fn one_answer_goes_to_one_question() {
    let now = Instant::now();
    let mut pad = PadState::default();
    let question = || Some(shown("a", screen(CARGO)));
    pad.shows(question(), now);
    pad.typed(now);
    assert!(pad.sending());
    pad.shows(question(), now + Duration::from_millis(200));
    assert!(pad.sending());
    // The agent works, and asks the same again: that is a new question.
    pad.shows(None, now + Duration::from_millis(400));
    assert!(pad.sending());
    pad.shows(question(), now + Duration::from_millis(600));
    assert!(!pad.sending());
    // An answer the agent never took can be given again.
    pad.typed(now);
    pad.shows(question(), now + RETRY);
    assert!(!pad.sending());
}
