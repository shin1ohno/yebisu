//! The shipped catalog, done by a good hand on a good app: every gesture
//! settles. Then the same with one thing wrong each time: it does not.
#[path = "shipped_good/clip.rs"]
mod clip;
mod support;

use serde_json::json;
use std::collections::BTreeSet;
use support::{Tape, tape};
use yebisu_check::{
    catalog::{Act, Catalog, Gesture, Source},
    checks::{Check, Note, Seen, Verdict},
    event::{Event, KeyPhase, Outcome, Received, Rect, TouchPhase},
    result::{Status, items},
    session::{Session, Standing},
};

/// The gestures of the hand and the eye. What the app does alone is played by the
/// real app only (`hand_tests` in yebisu).
fn shipped() -> Catalog {
    whole().select(|gesture| !gesture.alone)
}

fn whole() -> Catalog {
    match Catalog::shipped() {
        Ok(catalog) => catalog,
        Err(error) => panic!("{error}"),
    }
}

/// UIKit said where the keys of the two signs lie: on 9 and 0.
fn us_keys(mut tape: Tape) -> Tape {
    for event in &mut tape.events {
        let Event::Key {
            chord,
            usage,
            characters,
            ..
        } = &mut event.event
        else {
            continue;
        };
        if let Some(place) = ["(", ")"].iter().position(|sign| sign == chord) {
            *usage = Some([0x26, 0x27][place]);
            *characters = Some(chord.clone());
        }
    }
    tape
}

/// What a correct app and a careful hand leave behind for a gesture.
fn good(id: &str) -> Tape {
    let start = || tape().window(1032.0, 1376.0, 60).begin().wait(2000);
    match id {
        "start.build" => start().auto("build", true).auto("device", true),
        "keys.printf" => start()
            .tap()
            .types("printf 'M1-once\\n'z")
            .presses("backspace")
            .presses("enter")
            .answer("lines", "one_each"),
        "keys.text" => {
            us_keys(start().types("fresh-156; Kilo (maru), ok?")).answer("typed", "each_once")
        }
        "keys.emoji" => start().commit("🍊", false, true).got_text("🍊"),
        "keys.cat" => ["left", "right", "up", "down", "ctrl-c"]
            .into_iter()
            .fold(
                start().types("nekox").presses("backspace").presses("enter"),
                Tape::presses,
            )
            .answer("neko", "two")
            .answer("after", "prompt"),
        "keys.arrow_held" => start().holds("up", 45),
        "keys.ctrl_held" => (0..12)
            .fold(
                start()
                    .modifiers(true)
                    .down("ctrl-g")
                    .got_key("ctrl-g", KeyPhase::Down)
                    .wait(500),
                |tape, _| tape.repeat("ctrl-g").got_key("ctrl-g", KeyPhase::Repeat),
            )
            .modifiers(false)
            .up("ctrl-g")
            .got_key("ctrl-g", KeyPhase::Up)
            .types("j"),
        "keys.escape" => start()
            .types("ik")
            .presses("escape")
            .answer("mode", "normal"),
        "ime.sentence" => start()
            .reading("きょうはにほんごを")
            .mark("今日は日本語を入力する", (0, 3))
            .clause("今日は日本語を入力する", (3, 7))
            .confirm("今日は日本語を入力する")
            .answer("candidates", "clause")
            .answer("text", "whole"),
        "ime.rotate" => start()
            .reading("あしたはとうきょうへ")
            .clause("明日は東京へ出張する", (3, 6))
            .landscape()
            .asks(3, 6)
            .wait(1500)
            .portrait()
            .asks(3, 6)
            .wait(1500)
            .confirm("明日は東京へ出張する")
            .answer("landscape", "clause")
            .answer("portrait", "clause")
            .answer("text", "both"),
        "ime.emoji_clause" => start()
            .reading("かなえがおへんかん")
            .clause("かな😀変換", (2, 4))
            .mark("かな変換", (2, 2))
            .up("backspace")
            .mark("かなも変換", (3, 3))
            .up("o")
            .confirm("かなも変換"),
        "ime.escape" => start()
            .reading("けしてください")
            .mark("", (0, 0))
            .up("escape")
            .wait(900)
            .presses("escape")
            .answer("text", "gone"),
        "ime.pane_switch" => start()
            .reading("ふるいきろく")
            .mark("古い記録", (0, 2))
            .wait(6000)
            .host("focus_pane p2")
            .wait(30)
            .discard()
            .into_pane("h1/p2")
            .wait(1500)
            .key_event(
                "enter",
                KeyPhase::Down,
                Outcome::Dropped("discarded composition".into()),
            )
            .up("enter")
            .tap()
            .reading("あたらしいぶんしょう")
            .mark("新しい文章", (0, 3))
            .confirm("新しい文章")
            .answer("text", "gone"),
        "ime.right_edge" => {
            // 24 columns before the edge and the text shifted into the pane.
            let shifted = |start: usize, end: usize| Rect {
                x: 720.0 + start as f32 * 16.0,
                y: 100.0,
                w: (end - start) as f32 * 16.0,
                h: 20.0,
            };
            start()
                .reading("みぎはしまでながいぶんを")
                .mark("右端まで長い文を変換してみる", (4, 8))
                .add(Event::Candidate {
                    range: (4, 8),
                    offered: shifted(4, 8),
                    painted: Some(shifted(4, 8)),
                    area: support::AREA,
                    asked_by: yebisu_check::event::Asker::Uikit,
                    field: None,
                    shape: None,
                })
                .wait(1500)
                .confirm("右端まで長い文を変換してみる")
                .answer("candidates", "clause")
                .answer("text", "whole")
        }
        id if id.starts_with("clip.") => clip::good(id),
        id => panic!("{id} has no good record: add one, and its breaks"),
    }
}

/// The claims' verdicts once every wait is over.
fn verdicts(gesture: &Gesture, tape: &Tape) -> Vec<Verdict> {
    let mut session = Session::new(alone(gesture), 0);
    for event in tape.events.iter().filter(|e| !is_gesture(&e.event)) {
        session.push(event.event.clone(), event.ms);
    }
    session.due(tape.events.last().map_or(0, |event| event.ms) + 5000);
    session.progress().into_iter().map(|c| c.verdict).collect()
}

/// A catalog with this gesture only.
fn alone(gesture: &Gesture) -> Catalog {
    Catalog {
        id: "one".into(),
        stages: Vec::new(),
        gestures: vec![gesture.clone()],
        elsewhere: BTreeSet::new(),
    }
}

fn is_gesture(event: &Event) -> bool {
    matches!(event, Event::Gesture { .. })
}

#[test]
fn a_good_hand_settles_every_gesture_and_every_item() {
    let catalog = shipped();
    let mut session = Session::new(catalog.clone(), 0);
    for gesture in &catalog.gestures {
        assert_eq!(
            session.gesture().map(|g| g.id.as_str()),
            Some(gesture.id.as_str())
        );
        assert_eq!(
            session.standing(),
            Standing::Open,
            "{} before the hand",
            gesture.id
        );
        let from = session.ms() + 100;
        for event in good(&gesture.id).events {
            if !is_gesture(&event.event) {
                session.push(event.event, from + event.ms);
                assert!(
                    !matches!(session.standing(), Standing::Failed),
                    "{}",
                    gesture.id
                );
            }
        }
        // What a claim writes down is complete after the quiet time; the tick at
        // the end closes nothing that is open then.
        let notes = |say: &str| {
            let claim = gesture.claims.iter().find(|claim| claim.say == say);
            let mut checks = claim.into_iter().flat_map(|claim| &claim.checks);
            checks.any(|check| matches!(check, Check::Noted { .. }))
        };
        let open: Vec<_> = session
            .progress()
            .into_iter()
            .filter(|claim| claim.verdict != Verdict::Pass && !notes(&claim.say))
            .collect();
        assert_eq!(open, [], "{}", gesture.id);
        assert!(
            !session.tick(session.ms() + 100),
            "{}: too early",
            gesture.id
        );
        assert!(
            session.tick(session.ms() + 2000),
            "{}: never closed",
            gesture.id
        );
    }
    assert_eq!(session.standing(), Standing::Finished);
    let results = items(session.results());
    assert!(results.iter().all(|item| item.status == Status::Pass));
    let found: BTreeSet<&str> = results.iter().map(|item| item.item.as_str()).collect();
    assert_eq!(found, catalog.items());
}

/// One receipt doubled, lost, changed, in another pane or repeated late.
#[test]
fn no_wrong_receipt_lets_a_gesture_pass() {
    let mut tried = 0;
    for gesture in &shipped().gestures {
        let good = good(&gesture.id);
        for (index, event) in good.events.iter().enumerate() {
            let Event::Received { at, what, .. } = &event.event else {
                continue;
            };
            let mut broken: Vec<(&str, Tape)> = Vec::new();
            let mut lost = good.clone();
            lost.events.remove(index);
            broken.push(("lost", lost));
            let mut doubled = good.clone();
            doubled.events.insert(index + 1, event.clone());
            broken.push(("doubled", doubled));
            let mut late = good.clone().wait(800);
            late = late.into_pane(&at.to_string()).got(what.clone());
            broken.push(("repeated late", late));
            let mut elsewhere = good.clone();
            elsewhere.events[index].event = Event::Received {
                at: support::at("h1/p3"),
                what: what.clone(),
                bytes: None,
                link: None,
            };
            broken.push(("in another pane", elsewhere));
            if let Received::Text(text) = what {
                let mut changed = good.clone();
                let less: String = text.chars().skip(1).collect();
                changed.events[index].event = Event::Received {
                    at: at.clone(),
                    what: Received::Text(less),
                    bytes: None,
                    link: None,
                };
                broken.push(("without its first character", changed));
            }
            for (how, tape) in broken {
                tried += 1;
                let verdicts = verdicts(gesture, &tape);
                assert!(
                    verdicts.iter().any(|verdict| *verdict != Verdict::Pass),
                    "{}: {what:?} {how} passes",
                    gesture.id
                );
                // This check compares everything that came but the number of
                // repeats, so no claim that has it may pass.
                let repeat = matches!(
                    what,
                    Received::Key {
                        phase: KeyPhase::Repeat,
                        ..
                    }
                );
                for (claim, verdict) in gesture.claims.iter().zip(&verdicts) {
                    let total = claim
                        .checks
                        .iter()
                        .any(|check| matches!(check, Check::Receives { .. }));
                    assert!(
                        !total || repeat || *verdict != Verdict::Pass,
                        "{}: {:?} passes with {what:?} {how}",
                        gesture.id,
                        claim.say
                    );
                }
            }
        }
    }
    assert!(tried > 500, "only {tried} breaks");
}

/// Any other input that joins a good gesture, wherever it comes: a letter, a
/// piece of an emoji, a key, a release that nobody asked for, a paste.
#[test]
fn no_input_too_much_lets_a_gesture_pass() {
    let key = |chord: &str, phase| Received::Key {
        chord: chord.into(),
        phase,
    };
    let mut extra: Vec<Received> = ["a", " ", "💻", "\u{fffd}", "文", "\n"]
        .into_iter()
        .map(|text| Received::Text(text.into()))
        .collect();
    for chord in ["a", "g", "up", "enter", "escape", "ctrl-c"] {
        extra.push(key(chord, KeyPhase::Down));
        extra.push(key(chord, KeyPhase::Up));
    }
    extra.push(key("enter", KeyPhase::Repeat));
    extra.push(Received::Paste("x".into()));
    extra.push(Received::Raw("1B".into()));
    for gesture in &shipped().gestures {
        let good = good(&gesture.id);
        let mut pane = support::at("h1/p1");
        for (index, event) in good.events.iter().enumerate() {
            if let Event::Received { at, .. } = &event.event {
                pane = at.clone();
            }
            for what in &extra {
                let mut tape = good.clone();
                let mut added = event.clone();
                added.event = Event::Received {
                    at: pane.clone(),
                    what: what.clone(),
                    bytes: None,
                    link: None,
                };
                tape.events.insert(index + 1, added);
                assert!(
                    verdicts(gesture, &tape)
                        .iter()
                        .any(|verdict| *verdict != Verdict::Pass),
                    "{}: {what:?} after event {index} passes",
                    gesture.id
                );
            }
        }
    }
}

/// The owner reports another sight, or did not look.
#[test]
fn no_other_answer_lets_a_gesture_pass() {
    for gesture in &shipped().gestures {
        let good = good(&gesture.id);
        for (index, event) in good.events.iter().enumerate() {
            let Event::Answer { question, choice } = &event.event else {
                continue;
            };
            let Some(asked) = gesture.questions.iter().find(|q| q.id == *question) else {
                panic!("{}: nobody asks {question}", gesture.id)
            };
            for other in asked.choices.iter().filter(|other| other.id != *choice) {
                let mut tape = good.clone();
                tape.events[index].event = Event::Answer {
                    question: question.clone(),
                    choice: other.id.clone(),
                };
                let verdicts = verdicts(gesture, &tape);
                assert!(
                    verdicts.iter().any(|verdict| *verdict != Verdict::Pass),
                    "{}: {question} = {} passes",
                    gesture.id,
                    other.id
                );
            }
        }
    }
}

/// yebisu sends the candidate window to the cursor.
#[test]
fn no_misplaced_candidate_window_lets_a_gesture_pass() {
    let mut tried = 0;
    let places = |gesture: &Gesture| {
        gesture
            .claims
            .iter()
            .flat_map(|claim| &claim.checks)
            .any(|check| matches!(check, Check::CandidateOnClause { .. }))
    };
    for gesture in shipped().gestures.iter().filter(|gesture| places(gesture)) {
        let good = good(&gesture.id);
        for index in 0..good.events.len() {
            let mut tape = good.clone();
            let Event::Candidate { offered, .. } = &mut tape.events[index].event else {
                continue;
            };
            *offered = Rect {
                w: support::CELL,
                ..support::drawn(0, 0)
            };
            tried += 1;
            assert!(
                verdicts(gesture, &tape)
                    .iter()
                    .any(|verdict| matches!(verdict, Verdict::Fail { .. })),
                "{}: event {index}",
                gesture.id
            );
        }
    }
    assert!(tried >= 4, "only {tried} places");
}

/// Wrong behaviours of the app as a whole, and the items they must not pass.
#[test]
fn known_kinds_of_defects_are_found() {
    let start = || tape().window(1032.0, 1376.0, 60).begin().wait(2000);
    let sentence = || {
        start()
            .reading("きょうはにほんごを")
            .clause("今日は日本語を入力する", (3, 7))
    };
    let seen = |tape: Tape| tape.answer("candidates", "clause").answer("text", "whole");
    let cases: Vec<(&str, &str, Tape, &[&str])> = vec![
        (
            "a key event and the typed text both reach the terminal",
            "keys.text",
            "fresh-156; Kilo (maru), ok?"
                .chars()
                .fold(start(), |tape, letter| {
                    tape.types(&letter.to_string())
                        .got_key(&letter.to_string(), KeyPhase::Down)
                }),
            &["dc-p4/2.5", "s156/mx-1.1"],
        ),
        (
            "Control stays down after it was let go first",
            "keys.ctrl_held",
            start()
                .holds("ctrl-g", 12)
                .modifiers(false)
                .wait(200)
                .key_event("j", KeyPhase::Down, Outcome::InputMethod)
                .got_key("ctrl-j", KeyPhase::Down),
            &["dc-p4/3.10"],
        ),
        (
            "the release is never reported",
            "keys.arrow_held",
            good("keys.arrow_held").without(|event| {
                matches!(
                    event,
                    Event::Received {
                        what: Received::Key {
                            phase: KeyPhase::Up,
                            ..
                        },
                        ..
                    }
                )
            }),
            &["dc-p4/4.5", "s156/hw-7.28"],
        ),
        (
            "a visual repeat: the host makes repeats out of one press",
            "keys.arrow_held",
            start()
                .down("up")
                .got_key("up", KeyPhase::Down)
                .wait(2000)
                .up("up")
                .got_key("up", KeyPhase::Up),
            &["dc-p4/3.8", "dc-p4/4.4"],
        ),
        (
            "the repeats stop while the arrow is still held",
            "keys.arrow_held",
            {
                let mut tape = start().holds("up", 30);
                let released = tape.events.len() - 2;
                for event in &mut tape.events[released..] {
                    event.ms += 800;
                }
                tape
            },
            &["dc-p4/3.8", "dc-p4/3.9"],
        ),
        (
            "UIKit never delivered a press, and the owner typed it again",
            "keys.text",
            start()
                .types("fresh-15; ")
                .presses("backspace")
                .presses("backspace")
                .types("6; Kilo (maru), ok?")
                .answer("typed", "missing"),
            &["dc-p4/2.6", "s156/mx-1.1"],
        ),
        (
            "typed without the tap that P4 asks for",
            "keys.printf",
            good("keys.printf").without(|event| matches!(event, Event::Touch { .. })),
            &["dc-p4/2.3", "dc-p4/2.4"],
        ),
        (
            "a part of the emoji arrives a second time",
            "keys.emoji",
            start()
                .commit("👩‍🌾", false, true)
                .got_text("👩‍🌾")
                .got_text("🌾"),
            &["dc-p4/2.7"],
        ),
        (
            "releases are reported to a program that did not ask",
            "keys.cat",
            good("keys.cat").got_key("ctrl-c", KeyPhase::Up),
            &["s156/hw-7.30"],
        ),
        (
            "the confirmation is typed as its reading",
            "ime.sentence",
            seen(
                sentence()
                    .commit("今日は日本語を入力する", true, true)
                    .got_text("きょうはにほんごをにゅうりょくする"),
            ),
            &["dc-p4/5.3", "dc-p4/5.4"],
        ),
        (
            "unconfirmed text is typed on the way",
            "ime.sentence",
            seen(
                start()
                    .reading("きょう")
                    .got_text("きょう")
                    .clause("今日は日本語を入力する", (3, 7))
                    .confirm("今日は日本語を入力する"),
            ),
            &["dc-p4/5.3", "dc-p4/5.4"],
        ),
        (
            "UIKit confirms with insertText and with unmarkText",
            "ime.sentence",
            seen(
                sentence()
                    .confirm("今日は日本語を入力する")
                    .commit("今日は日本語を入力する", false, true)
                    .got_text("今日は日本語を入力する"),
            ),
            &["dc-p4/5.4"],
        ),
        (
            "nobody selected a middle clause, so nothing is known about it",
            "ime.sentence",
            seen(
                start()
                    .reading("きょうはにほんごを")
                    .mark("今日は日本語を入力する", (0, 3))
                    .confirm("今日は日本語を入力する"),
            ),
            &["dc-p4/5.1", "dc-p4/5.2", "dc-p4/5.3", "dc-p4/5.4"],
        ),
        (
            "a rotation drops the marked text",
            "ime.rotate",
            start()
                .reading("あしたはとうきょうへ")
                .clause("明日は東京へ出張する", (3, 6))
                .landscape()
                .discard()
                .portrait()
                .reading("あしたはとうきょうへ")
                .clause("明日は東京へ出張する", (3, 6))
                .confirm("明日は東京へ出張する"),
            &["dc-p4/6.1", "dc-p4/6.2"],
        ),
        (
            "the candidate window keeps the place from before the rotation",
            "ime.rotate",
            good("ime.rotate").without(|event| matches!(event, Event::Candidate { .. })),
            &["dc-p4/6.7", "dc-p4/6.9", "dc-p4/6.8", "dc-p4/6.10"],
        ),
        (
            "Backspace on the emoji clause ends the composition",
            "ime.emoji_clause",
            start()
                .reading("かなえがおへんかん")
                .clause("かな😀変換", (2, 4))
                .mark("", (0, 0))
                .up("backspace")
                .reading("かなも")
                .confirm("かなも"),
            &["dc-r1r2/r2-2.1", "dc-r1r2/r2-2.2", "dc-r1r2/r2-2.4"],
        ),
        (
            "the Escape that cancels also reaches the program, the next is lost",
            "ime.escape",
            start()
                .reading("けしてください")
                .mark("", (0, 0))
                .down("escape")
                .got_key("escape", KeyPhase::Down)
                .up("escape")
                .wait(900)
                .key_event("escape", KeyPhase::Down, Outcome::Swallowed)
                .answer("text", "gone"),
            &["dc-r1r2/r2-3.3", "dc-r3r4/r3-4.4", "dc-r1r2/r2-3.4"],
        ),
        (
            "the old text lands in the new pane",
            "ime.pane_switch",
            start()
                .reading("ふるいきろく")
                .mark("古い記録", (0, 2))
                .host("focus_pane p2")
                .discard()
                .into_pane("h1/p2")
                .got_text("古い記録")
                .up("enter")
                .tap()
                .reading("あたらしいぶんしょう")
                .confirm("あたらしいぶんしょう")
                .answer("text", "gone"),
            &["dc-p4/7.2", "dc-r1r2/r2-4.1", "dc-p4/7.3"],
        ),
        (
            "the new text goes to the old pane",
            "ime.pane_switch",
            good("ime.pane_switch")
                .into_pane("h1/p1")
                .got_text("新しい文章"),
            &["dc-p4/7.3", "dc-r1r2/r2-4.4"],
        ),
    ];
    let catalog = shipped();
    for (what, id, tape, spoiled) in cases {
        let Some(gesture) = catalog.gestures.iter().find(|g| g.id == id) else {
            panic!("no gesture {id}")
        };
        let verdicts = verdicts(gesture, &tape);
        for item in spoiled {
            let passed = gesture
                .claims
                .iter()
                .zip(&verdicts)
                .filter(|(claim, _)| claim.items.iter().any(|named| named == item))
                .all(|(_, verdict)| *verdict == Verdict::Pass);
            assert!(!passed, "{id}: {what}: {item} passes\n{verdicts:#?}");
        }
    }
}

#[test]
fn the_catalog_keeps_its_promises() {
    let catalog = whole();
    let alone = catalog.seconds_alone();
    let planned: u32 = catalog.seconds() - alone;
    // The two sittings of the hour, which has not all of its stages yet.
    assert!((540..=4900).contains(&planned), "{planned} s");
    assert!(alone <= 300, "the owner waits for {alone} s");
    for gesture in &catalog.gestures {
        let id = &gesture.id;
        assert!(
            gesture.alone || gesture.quiet() >= 500,
            "{id}: closes before a late duplicate"
        );
        assert!(!gesture.free_input, "{id}: nothing judges its input");
        // The owner reads more than a hundred of these in an hour.
        let says = gesture.steps.iter().map(|step| step.say.as_str());
        let text: String = says.collect();
        let sentences: Vec<&str> = text.split_terminator('。').collect();
        assert!(
            gesture.steps.len() <= 2
                && sentences.len() <= 2
                && sentences.iter().all(|one| one.chars().count() <= 48),
            "{id}: the card says what to do in two short sentences: {text}"
        );
        let run: Vec<&String> = gesture
            .prepare
            .iter()
            .chain(gesture.cues.iter().map(|cue| &cue.act))
            .filter_map(|act| match act {
                Act::Auto { name } => Some(name),
                _ => None,
            })
            .collect();
        for claim in &gesture.claims {
            for check in &claim.checks {
                match check {
                    Check::Receives { at, .. } => {
                        assert!(at.is_some(), "{id}: any pane would do")
                    }
                    Check::Auto { name } => assert!(run.contains(&name), "{id}: {name} never runs"),
                    _ => {}
                }
            }
            if claim.source == Source::Eye {
                // Rule 4: the claim is on the screen next to the question.
                for choice in gesture.questions.iter().flat_map(|q| &q.choices) {
                    assert!(
                        !claim.say.contains(&choice.label),
                        "{id}: {:?} gives the answer away",
                        claim.say
                    );
                }
            }
        }
    }
}

/// An app that takes nothing, or sends nothing, fails every gesture of the hand:
/// it must not end as something nobody saw.
#[test]
fn an_app_that_does_nothing_fails_every_gesture() {
    let gestures = shipped().gestures;
    let hand = |gesture: &&Gesture| gesture.claims.iter().any(|c| c.source != Source::Auto);
    for gesture in gestures.iter().filter(hand) {
        let gives = |event: &Event| {
            matches!(
                event,
                Event::Received { .. }
                    | Event::Clipboard {
                        own: Some(true),
                        ..
                    }
            )
        };
        let silent = good(&gesture.id).without(gives);
        let mut refusing = silent.clone();
        for event in &mut refusing.events {
            if let Event::Mark { accepted, .. } | Event::Commit { accepted, .. } = &mut event.event
            {
                *accepted = false;
            }
        }
        let mut dead = refusing
            .clone()
            .without(|event| matches!(event, Event::Candidate { .. } | Event::Discard { .. }));
        for event in &mut dead.events {
            if let Event::Key { outcome, .. } = &mut event.event {
                *outcome = Outcome::Swallowed;
            }
        }
        for (how, tape) in [("silent", silent), ("refusing", refusing), ("dead", dead)] {
            let verdicts = verdicts(gesture, &tape);
            assert!(
                verdicts.iter().any(|v| matches!(v, Verdict::Fail { .. })),
                "{}, {how}: {verdicts:#?}",
                gesture.id
            );
        }
    }
}

/// A hand that lets go before the first repeat has shown nothing about the
/// repeats, and an app that sends none did nothing wrong (seen in the Simulator,
/// where a test cannot hold a key). Without repeats the rest is as it must be.
#[test]
fn a_key_that_was_let_go_early_fails_nothing() {
    let short = |tape: Tape, chord: &str| {
        tape.down(chord)
            .got_key(chord, KeyPhase::Down)
            .wait(150)
            .up(chord)
            .got_key(chord, KeyPhase::Up)
    };
    let start = || tape().window(1032.0, 1376.0, 60).begin().wait(2000);
    let arrow = short(start(), "up");
    let control = short(start().modifiers(true), "ctrl-g")
        .modifiers(false)
        .types("j");
    for (id, tape) in [("keys.arrow_held", arrow), ("keys.ctrl_held", control)] {
        let gestures = shipped().gestures;
        let gesture = gestures.iter().find(|gesture| gesture.id == id);
        let verdicts = verdicts(gesture.unwrap_or_else(|| panic!("no {id}")), &tape);
        assert!(
            verdicts
                .iter()
                .all(|verdict| !matches!(verdict, Verdict::Fail { .. } | Verdict::Pass)),
            "{id}: {verdicts:#?}"
        );
    }
}

/// The hand stops to read before each thing it does, for longer than yebisu has
/// for its own part. That is no fault of yebisu, at no moment.
#[test]
fn a_hand_that_stops_to_read_fails_nothing() {
    let mut stopped = 0;
    for gesture in &shipped().gestures {
        let good = good(&gesture.id).events;
        let mut held = false;
        let starts = good.iter().map(|event| match &event.event {
            Event::Key { phase, .. } => {
                let starts = !held && *phase == KeyPhase::Down;
                held = *phase != KeyPhase::Up;
                starts
            }
            Event::Mark { .. }
            | Event::Commit { .. }
            | Event::Geometry { .. }
            | Event::Answer { .. } => !held,
            Event::Touch { phase, .. } => *phase == TouchPhase::Began,
            _ => false,
        });
        let starts: Vec<usize> = starts
            .enumerate()
            .filter_map(|(index, starts)| starts.then_some(index))
            .collect();
        for stop in starts {
            let mut session = Session::new(alone(gesture), 0);
            let pause = gesture.settle_ms + 1000;
            for (index, event) in good.iter().enumerate() {
                if is_gesture(&event.event) {
                    continue;
                }
                let late = if index >= stop { pause } else { 0 };
                if index == stop {
                    session.due(event.ms + pause - 1);
                }
                let verdicts = |session: &Session| format!("{:#?}", session.progress());
                assert!(
                    session.standing() != Standing::Failed,
                    "{} before event {index}, stopped before {stop}: {}",
                    gesture.id,
                    verdicts(&session)
                );
                session.push(event.event.clone(), event.ms + late);
            }
            session.due(session.ms() + 5000);
            assert_eq!(
                session.standing(),
                Standing::Settled,
                "{} stopped before event {stop}: {:#?}",
                gesture.id,
                session.progress()
            );
            stopped += 1;
        }
    }
    assert!(stopped > 100, "only {stopped} pauses");
}

/// On a Japanese keyboard Option and the `¥` key type the backslash.
#[test]
fn a_japanese_keyboard_settles_the_first_line_too() {
    let mut tape = good("keys.printf");
    for event in &mut tape.events {
        if let Event::Key { chord, .. } = &mut event.event
            && chord == "\\"
        {
            *chord = "alt-¥".into();
        }
    }
    let catalog = shipped();
    let Some(gesture) = catalog.gestures.iter().find(|g| g.id == "keys.printf") else {
        panic!("no such gesture")
    };
    let verdicts = verdicts(gesture, &tape);
    assert!(
        verdicts.iter().all(|verdict| *verdict == Verdict::Pass),
        "{verdicts:#?}"
    );
}

/// The Return that should have confirmed the old text comes when yebisu has
/// already dropped it. It is a key then, and a key may go on without a tap
/// (docs/variants.md): it is written down, and only old text fails the step.
#[test]
fn a_late_return_in_the_new_pane_is_written_down_and_old_text_fails() {
    let good = good("ime.pane_switch");
    let late = good.events.iter().position(|event| {
        matches!(&event.event, Event::Key { chord, phase: KeyPhase::Down, .. } if chord == "enter")
    });
    let Some(late) = late else {
        panic!("the late Return is missing")
    };
    let with = |what: Received| {
        let mut tape = good.clone();
        let mut arrived = tape.events[late].clone();
        arrived.event = Event::Received {
            at: support::at("h1/p2"),
            what,
            bytes: None,
            link: None,
        };
        tape.events.insert(late + 1, arrived);
        tape
    };
    let enter = with(Received::Key {
        chord: "enter".into(),
        phase: KeyPhase::Down,
    });
    let catalog = shipped();
    let Some(gesture) = catalog.gestures.iter().find(|g| g.id == "ime.pane_switch") else {
        panic!("no such gesture")
    };
    // The status of `dc-p4/7.2`, its note, and how many claims did not pass.
    let closed = |tape: &Tape| {
        let mut session = Session::new(alone(gesture), 0);
        for event in tape.events.iter().filter(|e| !is_gesture(&e.event)) {
            session.push(event.event.clone(), event.ms);
        }
        session.due(tape.events.last().map_or(0, |event| event.ms) + 5000);
        session.close(None);
        let results = session.results().to_vec();
        let about = results
            .iter()
            .find(|claim| claim.items.iter().any(|item| item == "dc-p4/7.2"));
        let Some(about) = about.cloned() else {
            panic!("no claim about dc-p4/7.2")
        };
        let open = results.iter().filter(|c| c.status != Status::Pass).count();
        (about.status, about.notes, open)
    };
    let note = |value: serde_json::Value| {
        vec![Note {
            name: "late Return in the new pane".into(),
            value,
        }]
    };
    assert_eq!(closed(&good), (Status::Pass, note(json!("none")), 0));
    let (status, notes, open) = closed(&enter);
    assert_eq!((status, open), (Status::Pass, 0));
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0].value["times"], 1, "{notes:?}");
    for text in ["古い記録", "ふるいきろく", "録"] {
        let (status, notes, _) = closed(&with(Received::Text(text.into())));
        assert_eq!((status, notes), (Status::Fail, Vec::new()), "{text}");
    }
}

/// A gesture without the hand stays open, however long it takes.
#[test]
fn time_alone_settles_nothing() {
    for gesture in &shipped().gestures {
        for claim in &gesture.claims {
            for check in &claim.checks {
                let tape = tape().wait(600_000);
                let verdict = check.judge(&Seen::new(&tape.events, 0).at(600_000));
                assert_eq!(
                    verdict,
                    Verdict::Pending,
                    "{}: {}",
                    gesture.id,
                    json!(check)
                );
            }
        }
    }
}
