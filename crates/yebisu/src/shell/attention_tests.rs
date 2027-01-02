use super::{label, state::*, *};
use crate::core::ask::{Choice, Facts, Note, Press};
use crate::shell::sidebar::{AgentRow, agent_icon::AgentIcon};

fn agent(pane: &str) -> AgentIdentity {
    AgentIdentity {
        host: "studio".into(),
        kind: HerdrKind::Herdr2,
        pane: pane.into(),
    }
}

fn waiting(pane: &str) -> Waiting {
    Waiting {
        line: AgentLine {
            row: AgentRow {
                identity: agent(pane),
                name: pane.into(),
                tab: 1,
                status: SidebarStatus::NeedsYou,
                received: 0,
                icon: AgentIcon::Generic,
            },
            shown: pane.into(),
            space: None,
            space_id: None,
        },
        boot: String::new(),
        generation: 1,
        since: Duration::ZERO,
        ask: None,
        report: String::new(),
        sent: None,
    }
}

const GUARD: Duration = Duration::from_millis(350);

#[test]
fn an_agent_that_starts_to_wait_goes_last() {
    let mut state = AttentionState::default();
    let now = Instant::now();
    let rank = |state: &AttentionState, pane: &str| state.first(&agent(pane)).map(|(rank, _)| rank);
    state.arrive(&[agent("b")], now);
    state.arrive(&[agent("a"), agent("b")], now);
    assert!(rank(&state, "b") < rank(&state, "a"));
    // "Later" puts it behind the others; its waiting time goes on.
    state.put_last(&agent("b"));
    assert!(rank(&state, "a") < rank(&state, "b"));
    assert_eq!(state.first(&agent("b")).map(|(_, since)| since), Some(now));
    // One that stopped waiting starts again at the end.
    state.arrive(&[agent("b")], now);
    state.arrive(&[agent("a"), agent("b")], now);
    assert!(rank(&state, "b") < rank(&state, "a"));
}

#[test]
fn a_card_takes_no_tap_right_after_it_came_moved_or_changed() {
    let mut state = AttentionState::default();
    let start = Instant::now();
    let stands = |state: &AttentionState, pane: &str, at| state.stands(&agent(pane), GUARD, at);
    assert!(state.draws(vec![(agent("a"), 1), (agent("b"), 1)], start));
    assert!(!stands(&state, "a", start), "it has just come");
    let later = start + GUARD;
    assert!(stands(&state, "a", later) && stands(&state, "b", later));
    // A new card below moves nothing.
    let with_c = vec![(agent("a"), 1), (agent("b"), 1), (agent("c"), 1)];
    assert!(state.draws(with_c, later));
    assert!(stands(&state, "b", later) && !stands(&state, "c", later));
    // The question of b changed: b and what stands under it wait.
    state.draws(
        vec![(agent("a"), 1), (agent("b"), 2), (agent("c"), 1)],
        later,
    );
    assert!(stands(&state, "a", later) && !stands(&state, "b", later));
    // a went, so the next card slides under the finger.
    let gone = later + GUARD;
    state.draws(vec![(agent("b"), 2), (agent("c"), 1)], gone);
    assert!(!stands(&state, "b", gone) && !stands(&state, "a", gone));
    assert!(stands(&state, "b", gone + GUARD));
    assert!(!state.draws(vec![(agent("b"), 2), (agent("c"), 1)], gone + GUARD));
}

#[test]
fn a_card_that_was_out_of_sight_comes_as_a_new_one() {
    let mut state = AttentionState::default();
    let start = Instant::now();
    let card = || vec![(agent("a"), 1)];
    state.begin_frame();
    assert!(state.draws(card(), start));
    let later = start + GUARD;
    state.begin_frame();
    assert!(!state.draws(card(), later));
    assert!(state.stands(&agent("a"), GUARD, later));
    // A frame without it: somebody writes where it stood.
    state.begin_frame();
    state.begin_frame();
    assert!(state.draws(card(), later));
    assert!(!state.stands(&agent("a"), GUARD, later));
    assert!(state.stands(&agent("a"), GUARD, later + GUARD));
}

#[test]
fn rows_stay_in_place_under_a_finger() {
    let mut state = AttentionState::default();
    let now = Instant::now();
    let id = |id: &AgentIdentity| -> AgentIdentity { id.clone() };
    let order = |state: &mut AttentionState, panes: &[&str], at| -> Vec<String> {
        let rows: Vec<AgentIdentity> = panes.iter().map(|pane| agent(pane)).collect();
        let rows = state.rows(rows, |row| Some(row), at);
        rows.iter().map(|row| id(row).pane).collect()
    };
    order(&mut state, &["a", "b", "c"], now);
    state.finger_down(now);
    let during = now + Duration::from_millis(80);
    assert_eq!(
        order(&mut state, &["c", "d", "a", "b"], during),
        ["a", "b", "c", "d"]
    );
    state.finger_up();
    assert_eq!(
        order(&mut state, &["c", "d", "a", "b"], during),
        ["c", "d", "a", "b"]
    );
    // A finger that scrolls away does not hold the list for ever.
    state.finger_down(during);
    assert!(state.is_touched(during) && !state.is_touched(during + FINGER));
}

#[test]
fn an_answer_waits_for_its_undo_and_is_typed_once() {
    let mut state = AttentionState::default();
    let now = Instant::now();
    let due = now + Duration::from_secs(1);
    let chosen = |pane: &str| Chosen {
        key: "1".into(),
        to: waiting(pane),
        rank: 1,
        held: Some(due),
        lingers: due,
        failed: None,
        round: None,
    };
    state.arrive(&[agent("a"), agent("b")], now);
    state.choose(chosen("a"));
    state.choose(chosen("b"));
    assert!(state.undo(&agent("a")));
    assert!(state.due(now).is_empty());
    let typed = state.due(due);
    assert_eq!(typed.len(), 1);
    assert_eq!(typed[0].to.line.row.identity, agent("b"));
    assert!(state.due(due).is_empty(), "never twice");
    assert!(!state.undo(&agent("b")), "too late");
    state.prune(due, |_| false, |_| false);
    assert!(state.chosen(&agent("b")).is_none());
}

#[test]
fn another_design_starts_over_and_gives_the_terminal_its_keys_back() {
    let mut state = AttentionState::default();
    let now = Instant::now();
    state.arrive(&[agent("a"), agent("b")], now);
    state.draws(vec![(agent("a"), 1)], now);
    state.choose(Chosen {
        key: "1".into(),
        to: waiting("a"),
        rank: 1,
        held: Some(now + Duration::from_secs(9)),
        lingers: now,
        failed: None,
        round: None,
    });
    state.ask_for_list();
    state.covers = Some((1, Some("a".into())));
    state.dock_room = 200.;
    state.typed(now);
    // What was answered with an Undo left is typed, not forgotten.
    state.end_undo(now);
    let typed = state.due(now);
    assert_eq!(typed.len(), 1);
    assert!(state.due(now).is_empty(), "once");

    state.start_over();
    assert!(state.chosen(&agent("a")).is_none() && state.first(&agent("a")).is_none());
    assert!(!state.is_asked_for() && state.dock_room == 0.);
    assert!(!state.stands(&agent("a"), Duration::ZERO, now));
    // The next frame uncovers the terminal (`sync_inbox`), and nobody's words
    // are interrupted.
    assert!(state.covers.is_some() && state.is_typing(now));
}

#[test]
fn a_dismissed_inbox_returns_with_the_next_question() {
    let mut state = AttentionState::default();
    let now = Instant::now();
    state.arrive(&[agent("a")], now);
    state.dismiss();
    assert!(state.is_dismissed());
    state.put_last(&agent("a"));
    assert!(state.is_dismissed(), "no new question");
    state.arrive(&[agent("a"), agent("b")], now);
    assert!(!state.is_dismissed());
    // Opened from a card: it returns when that agent waits no more, not in
    // the middle of the reply.
    state.dismiss_for(&agent("a"));
    state.arrive(&[agent("a"), agent("b"), agent("c")], now);
    assert!(state.is_dismissed());
    state.arrive(&[agent("b"), agent("c")], now);
    assert!(!state.is_dismissed());
}

fn choices(labels: &[&str]) -> Vec<Choice> {
    let of = |(index, label): (usize, &&str)| Choice {
        key: (index + 1).to_string(),
        label: (*label).to_owned(),
        detail: String::new(),
        press: Press::Key,
    };
    labels.iter().enumerate().map(of).collect()
}

#[test]
fn short_words_never_hide_what_makes_an_answer_dangerous() {
    let short = |labels: &[&str]| label::labels(&choices(labels), true);
    let words = short(&[
        "Yes",
        "Yes, and don't ask again for cargo test",
        "No, and tell it what to do differently (esc)",
    ]);
    assert_eq!(words, ["Yes", "Yes, and don't ask again…", "No"]);
    // Alone among other words it would look harmless.
    let words = short(&["Allow once", "Allow, for the whole session", "Deny (n)"]);
    assert_eq!(
        words,
        ["Allow once", "Allow, for the whole session", "Deny"]
    );
    let words = short(&["Allow it. Use /tmp", "Allow it. Use /home"]);
    assert_eq!(words, ["Allow it. Use /tmp", "Allow it. Use /home"]);
    let whole = label::labels(&choices(&["Yes, proceed (y)", "No, stop (esc)"]), false);
    assert_eq!(whole, ["Yes, proceed", "No, stop"]);
}

#[test]
fn one_word_stands_for_the_same_answer_everywhere() {
    let claude = [
        "Yes",
        "Yes, and don’t ask again for: git push *",
        "Yes, and switch to auto mode · auto mode handles these prompts for you",
        "No",
    ];
    let words = label::verbs(&choices(&claude));
    assert_eq!(words, ["Allow", "Always allow…", "Auto mode…", "Deny"]);
    let codex = [
        "Yes, proceed (y)",
        "Yes, and don't ask again for these files (a)",
        "No, and tell Codex what to do differently (esc)",
    ];
    assert_eq!(
        label::verbs(&choices(&codex)),
        ["Allow", "Always allow…", "Deny"]
    );
    // What is not known keeps its words.
    assert_eq!(
        label::verbs(&choices(&["SQLite", "Redis"])),
        ["SQLite", "Redis"]
    );
}

#[test]
fn a_card_counts_what_it_leaves_out_and_shows_it_on_demand() {
    let facts = |rows: &[String], notes: usize| {
        let mut facts = Facts::new("Run", rows.to_vec());
        facts.notes = vec![Note::Change("1 + a".into()); notes];
        facts
    };
    let design = design::Design {
        question_lines: 4,
        ..design::Design::default()
    };
    let left = |facts, expanded| {
        let form = facts::Form::new((facts, None), &design, 600., expanded);
        form.shown().left
    };
    let test = ["cargo test".to_owned()];
    assert_eq!(left(facts(&test, 4), false), 0);
    assert_eq!(left(facts(&test, 9), false), 5);
    assert_eq!(left(facts(&test, 9), true), 0);
    // Twelve rows of 58 characters, in one line or in many.
    assert_eq!(left(facts(&["x".repeat(600)], 0), false), 0);
    assert_eq!(left(facts(&["x".repeat(800)], 0), false), 1);
    for rows in [13, 20, 60] {
        let steps: Vec<String> = (0..rows).map(|n| format!("echo step {n}")).collect();
        assert_eq!(left(facts(&steps, 0), false), rows - 12);
        assert_eq!(left(facts(&steps, 9), true), 0);
    }
}

#[test]
fn a_button_knows_whether_its_words_fit() {
    assert_eq!(label::rows("Yes", 13., 60.), 1);
    assert!(label::rows("Yes, and don't ask again", 13., 60.) > 2);
    assert_eq!(label::rows("Unbreakable-word", 13., 60.), usize::MAX);
    // A line of its own where the terminal broke a word.
    assert_eq!(label::rows("run /\nsrv", 13., 300.), 2);
    assert_eq!(label::rows("run\nUnbreakable-word", 13., 60.), usize::MAX);
    let words = ["Yes", "Yes, and don't ask again…", "No"].map(|w| (w.to_owned(), 30.));
    let widths = |room, first| label::widths(&words, 13., (room, 3), first);
    let even = widths(246., false).unwrap_or_default();
    assert!((even.iter().sum::<f32>() - 246.).abs() < 0.1 && even[1] > even[0]);
    let first = widths(400., true).unwrap_or_default();
    assert!(first[0] > first[1] && first[0] > 2. * first[2], "{first:?}");
    assert_eq!(widths(170., false), None, "a word would break");
    assert!(label::yes_to_no(&choices(&["Yes", "Yes, always", "No"])));
    assert!(!label::yes_to_no(&choices(&[
        "SQLite", "Postgres", "Neither"
    ])));
}
