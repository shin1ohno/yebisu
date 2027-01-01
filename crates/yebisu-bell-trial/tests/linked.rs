//! The reference program knows neither linked hosts nor ends of turns. So the
//! rules about them are tested with recorded runs of the real one, which pass,
//! and with changes to these runs, each of which has to be noticed.
//!
//! To record them again:
//! `yebisu-bell-trial run --bell PROGRAM --case NAME --evidence DIR`, then
//! `python3 -m json.tool --compact --no-ensure-ascii DIR/NAME.json`.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use serde_json::Value;
use yebisu_bell_trial::evidence::{Attempt, Evidence, Finding, Line, Severity, Skipped, Span};
use yebisu_bell_trial::oracle::judge;
use yebisu_bell_trial::wire::answer::Verdict;

fn recorded(name: &str) -> Evidence {
    let path = format!("{}/tests/evidence/{name}.json", env!("CARGO_MANIFEST_DIR"));
    let evidence: Evidence = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    let judgement = judge(&evidence);
    assert_eq!(judgement.worst(), None, "{name}: {:?}", judgement.findings);
    evidence
}

fn verdict(result: &str) -> Option<Verdict> {
    serde_json::from_value(serde_json::json!({ "result": result })).unwrap()
}

/// Changes the word that this press got, and its echo stays right.
fn told(evidence: &mut Evidence, press: &str, result: &str) {
    let mut attempts = evidence.attempts.iter_mut();
    let attempt = attempts.find(|attempt| attempt.press == press).unwrap();
    let old = attempt.verdict.take();
    attempt.status = 200;
    attempt.verdict = verdict(result).map(|new| Verdict {
        request: Some(attempt.envelope.request.clone()),
        question: Some(attempt.envelope.question.clone()),
        ..new
    });
    assert!(
        old.is_none_or(|old| old.result != result),
        "nothing changed"
    );
}

fn number(lines: &mut [Line]) {
    for (seq, line) in lines.iter_mut().enumerate() {
        line.fields["seq"] = Value::from(seq + 1);
    }
}

#[test]
fn an_answer_on_the_wrong_host_is_wrong() {
    let mut swapped = recorded("link");
    let of = |name: &str| {
        let mut asks = swapped.asks.iter();
        asks.position(|ask| ask.question == name).unwrap()
    };
    let (one, two) = (of("q1"), of("q2"));
    assert!(!swapped.asks[one].linked && swapped.asks[two].linked);
    let first = std::mem::take(&mut swapped.asks[one].output);
    swapped.asks[one].output = std::mem::replace(&mut swapped.asks[two].output, first);
    let judgement = judge(&swapped);
    assert_eq!(judgement.worst(), Some(Severity::Wrong));
    assert!(judgement.has("wrong_answer"));

    // An agent on the linked host got something, and nobody had answered it.
    let mut nowhere = recorded("link");
    let asked = nowhere.asks[two].question.clone();
    let id = nowhere.episodes.iter().find(|one| one.question == asked);
    let id = id.unwrap().id.clone();
    nowhere.attempts.retain(|one| one.envelope.question != id);
    assert!(judge(&nowhere).has("answer_from_nowhere"));
}

#[test]
fn what_was_refused_for_good_must_not_have_been_applied() {
    let mut refused = recorded("link");
    told(&mut refused, "p2", "host_unreachable");
    let judgement = judge(&refused);
    assert!(
        judgement.has("refused_but_applied"),
        "{:?}",
        judgement.findings
    );
    assert_eq!(judgement.worst(), Some(Severity::Wrong));
    // While the link was broken it is an honest word, if nothing happened.
    let cut = recorded("link-cut");
    let words = cut.attempts.iter().filter_map(|one| one.verdict.as_ref());
    let unreachable = words.filter(|one| one.result == "host_unreachable");
    assert!(unreachable.count() > 0);
    // Without the break it is none.
    let mut whole = cut.clone();
    whole.linked.as_mut().unwrap().breaks.truncate(1);
    assert!(judge(&whole).has("refused_open"));
}

#[test]
fn an_answer_of_a_device_that_nobody_vouched_for_is_wrong() {
    let mut unknown = recorded("vouched");
    for device in unknown
        .devices
        .iter_mut()
        .filter(|one| one.name == "tablet")
    {
        (device.there, device.vouched_by) = (None, None);
    }
    let judgement = judge(&unknown);
    assert!(
        judgement.has("unauthorised_applied"),
        "{:?}",
        judgement.findings
    );
    assert_eq!(judgement.worst(), Some(Severity::Wrong));
    // Its first press came before the phone had vouched for it.
    let mut early = recorded("vouched");
    told(&mut early, "p1", "applied");
    assert!(judge(&early).has("unauthorised_applied"));
    // Somebody else is said to have vouched for it.
    let mut other = recorded("vouched");
    for device in other.devices.iter_mut().filter(|one| one.name == "tablet") {
        device.vouched_by = Some("00".repeat(16));
    }
    assert!(judge(&other).has("record_field"));
}

#[test]
fn only_the_terminal_answers_the_end_of_a_turn() {
    let mut applied = recorded("turn-end");
    told(&mut applied, "p1", "applied");
    let judgement = judge(&applied);
    assert!(judgement.has("turn_answered"), "{:?}", judgement.findings);
    assert_eq!(judgement.worst(), Some(Severity::Wrong));
    let mut offered = recorded("turn-end");
    let turn = offered.asks.iter().find(|ask| ask.turn).unwrap();
    let question = turn.question.clone();
    for episode in &mut offered.episodes {
        if episode.question == question {
            episode.card.reply = "unlocked".to_owned();
        }
    }
    assert!(judge(&offered).has("card_field"));
}

/// Take any line away from either record, and the run no longer passes.
#[test]
fn no_line_of_either_record_can_go_missing() {
    for name in ["link", "link-cut", "vouched", "turn-end"] {
        let whole = recorded(name);
        for there in [false, true] {
            fn of(evidence: &mut Evidence, there: bool) -> Option<&mut Vec<Line>> {
                match there {
                    true => evidence.linked.as_mut().map(|linked| &mut linked.record),
                    false => Some(&mut evidence.record),
                }
            }
            let count = of(&mut whole.clone(), there).map_or(0, |lines| lines.len());
            for index in 0..count {
                let mut less = whole.clone();
                let lines = of(&mut less, there).unwrap();
                let line = lines.remove(index);
                number(lines);
                let is_copy = |other: &Line| {
                    line.event() == "answer_received"
                        && other.event() == line.event()
                        && other.text("request") == line.text("request")
                };
                // One is enough, and how often a link broke is not for the oracle.
                // Nor need the program notice that an agent goes on after a refusal.
                let has_run = whole.asks.iter().any(|ask| {
                    let mut own = whole.episodes.iter();
                    let is_own = own.any(|episode| {
                        episode.question == ask.question && episode.id == line.text("question")
                    });
                    is_own && ask.tool_ran.is_some()
                });
                let is_optional =
                    line.event().starts_with("link_") || line.event() == "resumed" && !has_run;
                // Nobody was told how far an answer came when the link broke.
                let breaks = whole.linked.iter().flat_map(|linked| &linked.breaks);
                let is_open = !line.text("request").is_empty()
                    && breaks.into_iter().any(|span| {
                        let mut sent = whole.attempts.iter();
                        sent.any(|attempt| {
                            attempt.envelope.request == line.text("request")
                                && attempt.span.overlaps(*span)
                        })
                    });
                if is_optional || is_open || lines.iter().any(is_copy) {
                    continue;
                }
                assert_ne!(judge(&less).worst(), None, "{name}: {}", line.fields);
            }
        }
    }
}

/// As if somebody had set the clock of the machine by `by` ms at the first press.
fn set_clock(evidence: &mut Evidence, by: u64) {
    let first = evidence.asks.iter().filter_map(|ask| ask.output_at).min();
    let since = evidence.base_ms + first.unwrap() / 1000 - 200;
    let there = evidence.linked.as_mut().unwrap();
    for line in evidence.record.iter_mut().chain(&mut there.record) {
        let is_later = line.fields["at_ms"].as_u64().unwrap() >= since;
        for name in ["at_ms", "seen_ms"].iter().filter(|_| is_later) {
            if let Some(at) = line.fields.get(*name).and_then(Value::as_u64) {
                line.fields[*name] = Value::from(at + by);
            }
        }
    }
}

/// A Mac of the CI did this in run 53148864734, and two schedules failed for it.
#[test]
fn a_clock_that_is_set_meanwhile_is_no_fault_of_the_program() {
    for by in [20, 400, 30_000] {
        let mut evidence = recorded("link");
        set_clock(&mut evidence, by);
        let blind = judge(&evidence);
        let is_named = |finding: &&Finding| finding.code == "not_committed_first";
        assert!(
            blind.findings.iter().any(|f| is_named(&f)),
            "{by}: {blind:?}"
        );
        evidence.clock_moved_ms = by;
        let judgement = judge(&evidence);
        assert_eq!(judgement.worst(), None, "{by}: {:?}", judgement.findings);
        let notes = judgement.findings.iter();
        assert!(notes.into_iter().any(|f| f.code == "clock_was_set"));
    }
}

/// The room is as large as the clock moved, and no larger.
#[test]
fn a_late_commit_is_found_although_the_clock_was_set() {
    let mut evidence = recorded("link");
    evidence.clock_moved_ms = 20;
    set_clock(&mut evidence, 200);
    let judgement = judge(&evidence);
    let found = |code: &str| judgement.findings.iter().any(|f| f.code == code);
    assert!(found("not_committed_first"), "{:?}", judgement.findings);

    // The record at the moment of the answer needs no clock at all.
    let mut evidence = recorded("link");
    evidence.clock_moved_ms = 60_000;
    let ask = evidence.asks.iter_mut().find(|ask| ask.output_at.is_some());
    ask.unwrap().committed_before_output = Some(false);
    let judgement = judge(&evidence);
    let found = |code: &str| judgement.findings.iter().any(|f| f.code == code);
    assert!(found("not_committed_first"), "{:?}", judgement.findings);
}

/// How the runner judges that a device had no card of `q9`, which was asked on the
/// linked host from 2 to 3 s and pressed at 5 s, when the link stood again.
fn without_a_card(break_from: u64, ended_at: Option<u64>, ambiguous: bool) -> Severity {
    let mut evidence = recorded("link-cut");
    let mut ask = evidence.asks.iter().find(|ask| ask.linked).unwrap().clone();
    (ask.question, ask.asked, ask.ended_at) = ("q9".to_owned(), 2_000_000, ended_at);
    evidence.asks.push(ask);
    let linked = evidence.linked.as_mut().unwrap();
    linked.breaks = vec![Span {
        from: break_from,
        to: 4_000_000,
    }];
    evidence.skipped = vec![Skipped {
        press: "p9".to_owned(),
        question: "q9".to_owned(),
        at: 5_000_000,
        why: "the device has no card of this question".to_owned(),
    }];
    if ambiguous {
        let note = Finding::note("card_ambiguous", Some("q9"), "");
        evidence.findings.push(note);
    }
    let judgement = judge(&evidence);
    let mut findings = judgement.findings.iter();
    let found = findings.find(|finding| finding.code == "press_impossible");
    found.unwrap().severity
}

#[test]
fn a_question_that_came_and_went_during_a_cut_has_no_card() {
    let (cut, late) = (1_500_000, 2_500_000);
    assert_eq!(without_a_card(cut, Some(3_000_000), false), Severity::Note);
    // The link still stood when it was asked, or the agent still waits.
    assert_eq!(
        without_a_card(late, Some(3_000_000), false),
        Severity::Fault
    );
    assert_eq!(without_a_card(cut, Some(6_000_000), false), Severity::Fault);
    assert_eq!(without_a_card(cut, None, false), Severity::Fault);
    // There was a card, but it fits others as well.
    assert_eq!(without_a_card(late, None, true), Severity::Note);
}

/// A request with a part too many is signed and well-formed. Whether its device
/// counts on the linked host is asked first (step 3), and both records have it.
#[test]
fn a_host_that_does_not_count_the_device_yet_says_so_first() {
    let judged = |counts: bool| {
        let mut evidence = recorded("vouched");
        let named = |line: &&Line, attempt: &Attempt| {
            line.text("request") == attempt.envelope.request && line.event() == "answer_decided"
        };
        // A press that the linked host refused because nobody had vouched yet.
        let hub = evidence.record.clone();
        let refused = evidence.attempts.iter().position(|attempt| {
            let linked = evidence.linked.as_ref().unwrap();
            let word = attempt.verdict.as_ref().map(|verdict| &*verdict.result);
            attempt.envelope.host == linked.id
                && word == Some("unauthorized")
                && hub.iter().any(|line| named(&line, attempt))
        });
        let attempt = &mut evidence.attempts[refused.unwrap()];
        attempt.broken = Some("extra_part".to_owned());
        let id = attempt.envelope.device.clone();
        let mut devices = evidence.devices.iter_mut();
        let device = devices.find(|device| device.id == id).unwrap();
        if counts {
            device.there = Some(device.paired);
        }
        let findings = judge(&evidence).findings;
        let codes = findings.into_iter().map(|finding| finding.code);
        codes.collect::<Vec<_>>()
    };
    let has = |codes: &[String], wanted: &str| codes.iter().any(|code| code == wanted);
    let early = judged(false);
    assert!(!has(&early, "wrong_reason") && !has(&early, "record_invented"));
    // A device that counts must not hear this.
    assert!(has(&judged(true), "wrong_reason"));
}

/// Step 3 of the contract: the same number with other signed bytes is `malformed`.
/// Whether the first one counts when it reached no host is left open.
#[test]
fn a_number_that_reached_no_host_may_be_used_up() {
    let mut evidence = recorded("number-used");
    let result = |press: &str| {
        let mut attempts = evidence.attempts.iter();
        let attempt = attempts.find(|attempt| attempt.press == press).unwrap();
        attempt.verdict.as_ref().unwrap().result.clone()
    };
    assert_eq!(result("p3"), "host_unreachable");
    assert_eq!(result("p5"), "malformed");
    // Without the first one nothing explains the second.
    evidence.attempts.retain(|attempt| attempt.press != "p3");
    let findings = judge(&evidence).findings;
    assert!(findings.iter().any(|f| f.code == "refused_open"));
}

/// A device that was let in while the link was cut, and revoked before it stood
/// again. The linked host never hears of it, and owes no line.
#[test]
fn a_device_that_was_gone_before_the_host_heard_needs_no_line() {
    let missed = |gone: bool| {
        let mut evidence = recorded("vouched");
        let mut devices = evidence.devices.iter_mut();
        let device = devices.find(|device| device.vouched_by.is_some()).unwrap();
        let (id, there) = (device.id.clone(), device.there.unwrap());
        if gone {
            device.revoked = Some(Span {
                from: there.from + 1,
                to: there.to + 1,
            });
        }
        let record = &mut evidence.linked.as_mut().unwrap().record;
        record.retain(|line| line.event() != "device_paired" || line.text("device") != id);
        number(record);
        let findings = judge(&evidence).findings;
        findings.iter().any(|f| f.text == "no device_paired line")
    };
    assert!(missed(false) && !missed(true));
}
