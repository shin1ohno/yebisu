//! Rounds of a cycle that do not end by themselves: a key that iPadOS keeps, a control
//! that does nothing, a hand that takes its time. The rest of the cycle goes on.
mod support;

use serde_json::{Value, json};
use support::{Tape, tape};
use yebisu_check::{
    catalog::{Act, Catalog},
    checks::Verdict,
    event::{Button, Cells, Event, KeyPhase, Pointer, TouchPhase},
    session::{Session, Standing, Unsettled},
};

fn session(gesture: Value) -> Session {
    let mut gesture = gesture;
    gesture["id"] = json!("g");
    gesture["stage"] = json!("s");
    gesture["title"] = json!("g");
    gesture["steps"] = json!(["."]);
    gesture["seconds"] = json!(30);
    let catalog = json!({"id": "c", "stages": [{"id": "s", "title": "s", "setup": []}],
        "gestures": [gesture]});
    let catalog = Catalog::parse(&catalog.to_string()).unwrap_or_else(|error| panic!("{error}"));
    Session::new(catalog, 0)
}

fn feed(session: &mut Session, tape: Tape) {
    let from = session.ms();
    for event in tape.events {
        if !matches!(event.event, Event::Gesture { .. }) {
            session.push(event.event, from + event.ms);
        }
    }
}

/// The app's polls for so long.
fn polls(session: &mut Session, ms: u64) {
    let end = session.ms() + ms;
    while session.ms() < end {
        let now = session.ms() + 33;
        let turned = session.turn_cycle(true, now);
        assert!(turned.acts.is_empty(), "{turned:?}");
    }
}

fn sign(session: &Session) -> Option<(String, usize)> {
    let asked = session.asked_round().filter(|asked| asked.ready);
    asked.map(|asked| (asked.sign, asked.left))
}

fn asks(sign: &str, left: usize) -> Option<(String, usize)> {
    Some((sign.to_owned(), left))
}

fn verdicts(session: &Session) -> Vec<&'static str> {
    let claims = session.progress().into_iter();
    let verdict = claims.map(|claim| match claim.verdict {
        Verdict::Pass => "pass",
        Verdict::Fail { .. } => "fail",
        Verdict::Pending | Verdict::Undecided { .. } => "open",
    });
    verdict.collect()
}

fn keys() -> Value {
    let claim = |key: &str| {
        json!({"items": [format!("i/{key}")], "say": "x", "source": "hand",
            "checks": [{"check": "key_cycle", "press": key}]})
    };
    json!({"cycle": {"host": "h1", "keys": [
            {"press": "up", "gives": [{"input": "<up>"}]},
            {"press": "cmd-c", "gives": [{"copies": "abc"}]},
            {"press": "down", "gives": [{"input": "<down>"}]}]},
        "claims": [claim("up"), claim("cmd-c"), claim("down")]})
}

fn arrow(session: &mut Session, key: &str) {
    feed(session, tape().presses(key));
}

/// A key that iPadOS keeps for itself leaves no trace. The owner says so, the card goes
/// on with the others and asks for it once more; then the rest counts.
#[test]
fn a_key_that_ipados_keeps_costs_no_other_key() {
    let mut session = session(keys());
    polls(&mut session, 100);
    arrow(&mut session, "up");
    polls(&mut session, 100);
    assert_eq!(sign(&session), asks("⌘C", 2));
    polls(&mut session, 9000);
    assert_eq!(sign(&session), asks("⌘C", 2), "nobody said anything");
    session.nothing_happened(session.ms() + 10);
    let standing = session.standing();
    assert_eq!(session.unsettled(&standing), None, "the card asks on");
    polls(&mut session, 100);
    assert_eq!(sign(&session), asks("↓", 2));
    arrow(&mut session, "down");
    polls(&mut session, 100);
    assert_eq!(sign(&session), asks("⌘C", 1), "it comes once more");
    let mut pressed = Session::resume(
        session.catalog().clone(),
        session.saved().unwrap_or_else(|| panic!("running")),
    )
    .unwrap_or_else(|error| panic!("{error}"));
    session.nothing_happened(session.ms() + 10);
    polls(&mut session, 2000);
    assert_eq!(session.asked_round(), None);
    assert_eq!(verdicts(&session), ["pass", "open", "pass"]);
    let standing = session.standing();
    assert_eq!(standing, Standing::Open);
    assert_eq!(session.unsettled(&standing), Some(Unsettled::Rounds));
    // The second time it came through.
    let copied = tape()
        .wait(90)
        .down("cmd-c")
        .clipboard(2, "abc")
        .up("cmd-c");
    feed(&mut pressed, copied);
    polls(&mut pressed, 100);
    assert_eq!(verdicts(&pressed), ["pass", "pass", "pass"]);
    assert_eq!(pressed.unsettled(&Standing::Open), None);
}

/// The press is in the record, and yebisu did nothing: it has failed, and is no key that
/// iPadOS kept.
#[test]
fn a_key_that_gives_nothing_has_failed_and_the_rest_goes_on() {
    let mut session = session(keys());
    polls(&mut session, 100);
    arrow(&mut session, "up");
    polls(&mut session, 100);
    feed(&mut session, tape().wait(90).down("cmd-c").up("cmd-c"));
    session.nothing_happened(session.ms() + 300);
    polls(&mut session, 2000);
    assert_eq!(sign(&session), asks("↓", 1));
    arrow(&mut session, "down");
    polls(&mut session, 100);
    assert_eq!(session.asked_round(), None);
    assert_eq!(verdicts(&session), ["pass", "fail", "pass"]);
}

const TEXT: &str = "abc def";

/// Two texts to be selected and copied.
fn texts(by: &str) -> Value {
    let target = |name: &str, to: u16| {
        json!({"name": name, "by": by, "block": TEXT, "from": {"column": 0},
            "to": {"column": to}, "ends": {"is": "menu", "name": "edit_bar", "picked": "Copy"}})
    };
    let claim = |name: &str| {
        json!({"items": [format!("i/{name}")], "say": "x", "source": "hand", "checks": [
            {"check": "in_round", "round": name, "checks": [
                {"check": "selects", "pointer": by, "block": TEXT, "clipboard": "lines"}]}]})
    };
    json!({"cycle": {"host": "h1", "targets": [target("short", 2), target("long", 6)]},
        "claims": [claim("short"), claim("long")]})
}

fn drag(tape: Tape, to: u16, selects: bool) -> Tape {
    drag_by(Pointer::Trackpad, 0, tape, to, selects)
}

/// The contact rests for so long before it moves.
fn drag_by(pad: Pointer, rests: u64, tape: Tape, to: u16, selects: bool) -> Tape {
    let tape = tape
        .on_cell(pad, TouchPhase::Began, 4, 10)
        .wait(rests)
        .on_cell(pad, TouchPhase::Moved, 4, 10 + to);
    let tape = if selects {
        let text = TEXT.chars().take(usize::from(to) + 1).collect();
        tape.add(Event::Selection {
            text: Some(text),
            range: true,
        })
        .add(Event::Drawn {
            part: "highlight".into(),
            field: None,
            text: None,
            on: None,
            rect: Some(support::rect(280.0, 130.0, 80.0, 20.0)),
            whole: true,
            covered: false,
            cells: vec![Cells(4, 10, 10 + to)],
        })
    } else {
        tape
    };
    tape.on_cell(pad, TouchPhase::Ended, 4, 10 + to)
}

fn copies(tape: Tape, text: &str) -> Tape {
    tape.add(Event::Menu {
        name: "edit_bar".into(),
        items: vec!["Copy".into(), "Paste".into()],
        id: Some(1),
        picked: Some("Copy".into()),
        ended: None,
    })
    .clipboard(2, text)
}

fn printed() -> Session {
    printed_for("trackpad")
}

fn printed_for(by: &str) -> Session {
    let mut session = session(texts(by));
    let block = tape().window(1376.0, 1032.0, 42).prints(TEXT, 4, 10);
    feed(&mut session, block);
    polls(&mut session, 100);
    assert_eq!(sign(&session), asks("a → c", 2));
    session
}

/// The owner looks for Copy for longer than yebisu has for its part.
#[test]
fn a_hand_that_looks_for_copy_is_no_fault() {
    let mut session = printed();
    feed(&mut session, drag(tape(), 2, true));
    polls(&mut session, 7000);
    assert_eq!(verdicts(&session), ["open", "open"]);
    assert_eq!(sign(&session), asks("a → c", 2));
    feed(&mut session, copies(tape(), "abc"));
    polls(&mut session, 600);
    assert_eq!(verdicts(&session), ["pass", "open"]);
    assert_eq!(sign(&session), asks("a → f", 1));
}

/// Nothing is highlighted, so there is no Copy either: that has failed, and the card goes
/// on with the next text.
#[test]
fn a_text_that_cannot_be_selected_does_not_hold_the_next_one_up() {
    let mut session = printed();
    feed(&mut session, drag(tape(), 2, false));
    polls(&mut session, 3000);
    assert_eq!(verdicts(&session), ["open", "open"]);
    polls(&mut session, 2000);
    assert_eq!(verdicts(&session), ["fail", "open"]);
    assert_eq!(sign(&session), asks("a → f", 1));
    feed(&mut session, drag(tape(), 6, true));
    feed(&mut session, copies(tape(), TEXT));
    polls(&mut session, 600);
    assert_eq!(session.asked_round(), None);
    assert_eq!(verdicts(&session), ["fail", "pass"]);
}

/// The text stands out and no Copy comes up: only the owner knows that.
#[test]
fn a_copy_that_never_comes_up_is_the_owners_to_say() {
    let mut session = printed();
    feed(&mut session, drag(tape(), 2, true));
    polls(&mut session, 1000);
    session.nothing_happened(session.ms() + 10);
    assert_eq!(verdicts(&session), ["fail", "open"]);
    polls(&mut session, 100);
    assert_eq!(sign(&session), asks("a → f", 1));
}

/// The bar with Copy stands there, so nothing is yebisu's yet: whoever says that nothing
/// came of it gets the text once more. A chord that copied nothing is another thing.
#[test]
fn a_hand_that_did_not_take_copy_blames_nobody() {
    let bar = |tape: Tape| {
        tape.add(Event::Menu {
            name: "edit_bar".into(),
            items: vec!["Copy".into(), "Paste".into()],
            id: Some(1),
            picked: None,
            ended: None,
        })
    };
    let mut session = printed();
    feed(&mut session, bar(drag(tape(), 2, true)));
    session.nothing_happened(session.ms() + 300);
    polls(&mut session, 100);
    assert_eq!(verdicts(&session), ["open", "open"]);
    assert_eq!(sign(&session), asks("a → f", 2));
    feed(&mut session, copies(drag(tape(), 6, true), TEXT));
    polls(&mut session, 600);
    assert_eq!(sign(&session), asks("a → c", 1), "it comes once more");
    let pressed = bar(drag(tape(), 2, true)).down("cmd-c").up("cmd-c");
    feed(&mut session, pressed);
    session.nothing_happened(session.ms() + 300);
    polls(&mut session, 100);
    assert_eq!(verdicts(&session), ["fail", "pass"]);
    assert_eq!(session.asked_round(), None);
}

/// The secondary button is no drag, and a hand that only clicked did nothing yet.
#[test]
fn a_click_beside_the_text_leaves_the_round_open() {
    let mut session = printed();
    let click = [TouchPhase::Began, TouchPhase::Ended];
    let click = click.into_iter().fold(tape(), |tape, phase| {
        tape.add(Event::Touch {
            phase,
            pointer: Pointer::Trackpad,
            x: 900.0,
            y: 500.0,
            cell: None,
            button: Some(Button::Secondary),
            on: None,
        })
    });
    feed(&mut session, click);
    polls(&mut session, 9000);
    assert_eq!(verdicts(&session), ["open", "open"]);
    assert_eq!(sign(&session), asks("a → c", 2));
    feed(
        &mut session,
        tape().wait(60).got_key("up", KeyPhase::Down).wait(10),
    );
    assert_eq!(session.standing(), Standing::Open, "nothing has passed yet");
}

/// A finger that does not rest scrolls, and a click selects nothing: the hand does it once
/// more, and nobody is to blame. A finger that rested is another thing.
#[test]
fn a_finger_that_did_not_rest_is_no_fault() {
    let finger = Pointer::Finger;
    let mut session = printed_for("finger");
    feed(&mut session, drag_by(finger, 0, tape(), 2, false));
    polls(&mut session, 9000);
    assert_eq!(verdicts(&session), ["open", "open"]);
    assert_eq!(sign(&session), asks("a → c", 2));
    feed(&mut session, drag_by(finger, 600, tape(), 2, true));
    feed(&mut session, copies(tape(), "abc"));
    polls(&mut session, 600);
    assert_eq!(verdicts(&session), ["pass", "open"]);
    feed(&mut session, drag_by(finger, 600, tape(), 6, false));
    polls(&mut session, 9000);
    assert_eq!(verdicts(&session), ["pass", "fail"]);
    // Select text takes a finger that does not rest as well.
    let mut session = printed_for("finger");
    feed(&mut session, tape().screen("mode.select_mode", json!(true)));
    feed(&mut session, drag_by(finger, 0, tape(), 2, false));
    polls(&mut session, 9000);
    assert_eq!(verdicts(&session), ["fail", "open"]);
}

/// One character with the trackpad: a click only marks it, as yebisu should, and Select
/// text makes a selection of it.
#[test]
fn a_click_on_the_mark_is_no_selection() {
    let pad = Pointer::Trackpad;
    let mut gesture = texts("trackpad");
    gesture["cycle"]["targets"][0]["to"]["column"] = json!(0);
    let mut session = session(gesture);
    let block = tape().window(1376.0, 1032.0, 42).prints(TEXT, 4, 10);
    feed(&mut session, block);
    polls(&mut session, 100);
    assert_eq!(sign(&session), asks("a", 2));
    let marks = |text: Option<&str>| Event::Selection {
        text: text.map(str::to_owned),
        range: false,
    };
    let click = tape()
        .on_cell(pad, TouchPhase::Began, 4, 10)
        .add(marks(Some("a")))
        .on_cell(pad, TouchPhase::Ended, 4, 10);
    feed(&mut session, click);
    polls(&mut session, 9000);
    assert_eq!(verdicts(&session), ["open", "open"]);
    feed(&mut session, tape().screen("mode.select_mode", json!(true)));
    feed(&mut session, drag(tape(), 0, true));
    feed(&mut session, copies(tape(), "a"));
    polls(&mut session, 600);
    assert_eq!(verdicts(&session), ["pass", "open"]);
}

/// Without a Copy the round ends with the selection, which begins at the first cell. What
/// the last cell did comes a frame after the button is up.
#[test]
fn a_round_that_ends_with_the_selection_waits_for_the_lift() {
    let pad = Pointer::Trackpad;
    let mut gesture = texts("trackpad");
    for target in 0..2 {
        gesture["cycle"]["targets"][target]["ends"] = json!({"is": "selected"});
        gesture["claims"][target]["checks"][0]["checks"][0]["clipboard"] = json!(null);
    }
    let mut session = session(gesture);
    let block = tape().window(1376.0, 1032.0, 42).prints(TEXT, 4, 10);
    feed(&mut session, block);
    polls(&mut session, 100);
    let marks = |tape: Tape, text: &str, to: u16| {
        tape.add(Event::Selection {
            text: Some(text.into()),
            range: true,
        })
        .add(Event::Drawn {
            part: "highlight".into(),
            field: None,
            text: None,
            on: None,
            rect: Some(support::rect(280.0, 130.0, 80.0, 20.0)),
            whole: true,
            covered: false,
            cells: vec![Cells(4, 10, to)],
        })
    };
    let slow = tape().on_cell(pad, TouchPhase::Began, 4, 10);
    let slow = marks(slow.on_cell(pad, TouchPhase::Moved, 4, 11), "ab", 11).wait(900);
    let slow = slow
        .on_cell(pad, TouchPhase::Moved, 4, 12)
        .on_cell(pad, TouchPhase::Ended, 4, 12);
    feed(&mut session, slow);
    polls(&mut session, 30);
    feed(&mut session, marks(tape(), "abc", 12));
    polls(&mut session, 600);
    assert_eq!(verdicts(&session), ["pass", "open"]);
    assert_eq!(sign(&session), asks("a → f", 1));
}

/// One item is about both texts. What is missing in the first one has failed all the same,
/// and the second one is not waited for.
#[test]
fn a_dead_round_fails_a_claim_about_several() {
    let both = || {
        let mut gesture = texts("trackpad");
        let check = |claim: usize| gesture["claims"][claim]["checks"][0].clone();
        let checks = json!([check(0), check(1)]);
        gesture["claims"] = json!([gesture["claims"][0]]);
        gesture["claims"][0]["checks"] = checks;
        let mut session = session(gesture);
        let block = tape().window(1376.0, 1032.0, 42).prints(TEXT, 4, 10);
        feed(&mut session, block);
        polls(&mut session, 100);
        session
    };
    let second = |session: &mut Session| {
        feed(session, drag(tape(), 6, true));
        feed(session, copies(tape(), TEXT));
        polls(session, 600);
        assert_eq!(session.asked_round(), None);
    };
    let mut session = both();
    feed(&mut session, drag(tape(), 2, false));
    polls(&mut session, 5000);
    assert_eq!(verdicts(&session), ["fail"]);
    assert_eq!(sign(&session), asks("a → f", 1));
    second(&mut session);
    assert_eq!(verdicts(&session), ["fail"]);
    // The owner says so before that.
    let mut session = both();
    feed(&mut session, drag(tape(), 2, true));
    session.nothing_happened(session.ms() + 300);
    polls(&mut session, 100);
    assert_eq!(verdicts(&session), ["fail"], "no Copy came up");
    second(&mut session);
    assert_eq!(verdicts(&session), ["fail"]);
}

/// A host that is opened anew, by the cycle or because the app was started again, has
/// forgotten that its program asks for key reports.
#[test]
fn a_host_that_was_opened_anew_is_told_again() {
    let mut gesture = keys();
    gesture["cycle"]["vary"] = json!([{"option": "key_reports", "values": [true]}]);
    gesture["cycle"]["before"] = json!([{"acts": [{"do": "open", "host": "h1"}]}]);
    let mut session = session(gesture);
    let reports = Act::ReportKeys {
        host: "h1".into(),
        on: true,
    };
    let does = |session: &mut Session, acts: &[Act]| {
        for act in acts {
            let did = if *act == reports {
                "report_keys"
            } else {
                "open"
            };
            session.push(tape().host(did).events[1].event.clone(), session.ms());
        }
    };
    for (key, signs) in [("up", "↑"), ("down", "⌘C")] {
        let acts = session.turn_cycle(true, session.ms() + 33).acts;
        assert_eq!(acts.last(), Some(&reports), "{acts:?}");
        assert_eq!(acts.len(), 2);
        does(&mut session, &acts);
        session.turn_cycle(true, session.ms() + 33);
        assert_eq!(sign(&session).map(|(sign, _)| sign).as_deref(), Some(signs));
        arrow(&mut session, key);
    }
    feed(&mut session, tape().add(Event::Launch { pid: 2 }));
    session.nothing_happened(session.ms() + 10);
    let acts = session.turn_cycle(true, session.ms() + 33).acts;
    assert!(acts.contains(&reports), "{acts:?}");
}
