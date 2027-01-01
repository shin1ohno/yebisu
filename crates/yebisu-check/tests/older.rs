//! Records, results and sessions that an earlier build wrote stay readable, and
//! mean what they meant.
mod support;

use serde_json::{Value, json};
use yebisu_check::{
    catalog::{Act, Catalog},
    checks::{Check, Fact, Seen, Verdict},
    event::{Asker, Event, KeyPhase, Stamped, parse_record},
    result::{ClaimResult, ItemResult},
    session::{Saved, Session, Standing},
};

fn ok<T, E: std::fmt::Display>(result: Result<T, E>) -> T {
    match result {
        Ok(value) => value,
        Err(error) => panic!("{error}"),
    }
}

/// One line of every kind as the build before this vocabulary wrote it.
const LINES: &str = r#"
{"ms":0,"seq":1,"k":"gesture","id":"g","attempt":1}
{"ms":1,"seq":2,"k":"launch","pid":7}
{"ms":2,"seq":3,"k":"geometry","width":1032.0,"height":1376.0,"columns":83,"rows":63,"terminal":{"x":301.0,"y":37.0,"w":731.0,"h":1294.0}}
{"ms":3,"seq":4,"k":"keyboard","placement":"hidden","frame":{"x":0.0,"y":0.0,"w":0.0,"h":0.0},"hardware":true}
{"ms":4,"seq":5,"k":"focus","field":"terminal","takes_text":true}
{"ms":5,"seq":6,"k":"link","host":"h1","state":"connected","generation":1}
{"ms":6,"seq":7,"k":"request","host":"h1","method":"resize","target":"83x63"}
{"ms":7,"seq":8,"k":"host","host":"h1","did":"open"}
{"ms":8,"seq":9,"k":"lifecycle","phase":"active"}
{"ms":9,"seq":10,"k":"screen","key":"palette.open","value":false}
{"ms":10,"seq":11,"k":"modifiers","ctrl":false,"alt":false,"shift":false,"cmd":false}
{"ms":100,"seq":12,"k":"mark","field":"terminal","text":"今日は日本語を","selected":[3,6],"accepted":true}
{"ms":110,"seq":13,"k":"candidate","range":[3,6],"offered":{"x":1.5,"y":50.0,"w":8.0,"h":20.0},"painted":{"x":1.5,"y":50.0,"w":8.0,"h":20.0},"area":{"x":0.0,"y":0.0,"w":900.0,"h":900.0}}
{"ms":150,"seq":14,"k":"stall","ms":60}
{"ms":900,"seq":15,"k":"key","phase":"up","chord":"enter","origin":"hardware","outcome":"input_method"}
{"ms":901,"seq":16,"k":"commit","field":"terminal","text":"今日は日本語を","composing":true,"accepted":true}
{"ms":905,"seq":17,"k":"received","at":{"host":"h1","pane":"p1"},"what":{"text":"今日は日本語を"}}
{"ms":906,"seq":18,"k":"discard","field":"find","why":"closed"}
{"ms":907,"seq":19,"k":"selection","text":null,"range":false}
{"ms":908,"seq":20,"k":"clipboard","change":4,"text":"abc"}
{"ms":909,"seq":21,"k":"menu","name":"edit","items":["copy"]}
{"ms":910,"seq":22,"k":"touch","phase":"ended","pointer":"finger","x":666.5,"y":430.0}
{"ms":911,"seq":23,"k":"answer","question":"q","choice":"a"}
{"ms":912,"seq":24,"k":"auto","name":"log","ok":true,"detail":""}
"#;

fn record() -> Vec<Stamped> {
    ok(parse_record(LINES))
}

#[test]
fn a_record_of_the_build_before_reads_and_judges_as_it_did() {
    let record = record();
    assert_eq!(record.len(), 24);
    assert!(matches!(
        record[12].event,
        Event::Candidate {
            shape: None,
            field: None,
            asked_by: Asker::Uikit,
            ..
        }
    ));
    let checks = json!([
        {"check":"candidate_on_clause"},
        {"check":"commits_arrive_once","times":1},
        {"check":"receives","stream":"{commits}","at":"h1/p1"},
        {"check":"seen","what":{"is":"copied","text":"abc"},"times":{"exactly":1}},
        {"check":"seen","what":{"is":"menu","name":"edit"},"times":{"exactly":1}},
        {"check":"seen","what":{"is":"touched","pointer":"finger","phase":"ended"},"times":{"exactly":1}},
        {"check":"is","fact":"rows","value":63,"given":{"is":"marked"}}
    ]);
    let checks: Vec<Check> = ok(serde_json::from_value(checks));
    for check in &checks {
        let verdict = check.judge(&Seen::new(&record, 0).at(20_000));
        assert_eq!(verdict, Verdict::Pass, "{}", json!(check));
    }
}

/// A stall used to write a second `ms`, and one of them made the whole record
/// and every saved session with it unreadable.
#[test]
fn a_stall_keeps_its_length_and_its_time() {
    let record = record();
    assert_eq!(record[13].ms, 150);
    assert_eq!(record[13].event, Event::Stall { ms: 60 });
    let line = json!(record[13]).to_string();
    assert_eq!(line.matches("\"ms\"").count(), 1, "{line}");
    let again = ok(serde_json::from_str::<Stamped>(&line));
    assert_eq!(again, record[13]);
}

/// Everything this build writes, it reads.
#[test]
fn every_line_reads_back() {
    let text: Vec<String> = record()
        .iter()
        .map(|event| json!(event).to_string())
        .collect();
    assert_eq!(ok(parse_record(&text.join("\n"))), record());
    // What nobody knows is not written.
    assert!(!text[14].contains("usage"), "{}", text[14]);
    for broken in [
        r#"{"ms":1,"k":"launch","pid":1}"#,
        r#"{"seq":1,"k":"launch","pid":1}"#,
        "[]",
    ] {
        assert!(parse_record(broken).is_err(), "{broken}");
    }
}

#[test]
fn a_session_saved_by_the_build_before_goes_on() {
    let catalog = || {
        let text = json!({"id": "c", "stages": [{"id": "s", "title": "s", "setup": []}],
            "gestures": [{"id": "g", "stage": "s", "title": "g", "steps": ["."], "seconds": 5,
                "claims": [{"items": ["i/1"], "say": "x", "source": "hand",
                    "checks": [{"check": "receives", "stream": "ab"}]}]}]});
        ok(Catalog::parse(&text.to_string()))
    };
    // A stall in the running gesture, as its second `ms`.
    let saved = r#"{"catalog":"c","gesture":"g","attempt":1,"next_seq":5,"ms":900,
        "results":[{"items":["i/0"],"gesture":"f","attempt":1,"say":"x","source":"hand",
            "status":"pass","events":[1,2],"ms":3}],
        "record":[{"ms":0,"seq":1,"k":"gesture","id":"g","attempt":1},
            {"ms":5,"seq":2,"k":"key","phase":"down","chord":"a","origin":"hardware","outcome":"input_method"},
            {"ms":6,"seq":3,"k":"received","at":{"host":"h1","pane":"p1"},"what":{"text":"a"}},
            {"ms":900,"seq":4,"k":"stall","ms":120}],
        "start":0}"#;
    let saved: Saved = ok(serde_json::from_str(saved));
    assert!(saved.results[0].notes.is_empty());
    let mut session = ok(Session::resume(catalog(), saved));
    assert_eq!(session.standing(), Standing::Open);
    session.push(
        Event::Received {
            at: support::at("h1/p1"),
            what: yebisu_check::event::Received::Key {
                chord: "b".into(),
                phase: KeyPhase::Down,
            },
            bytes: None,
            link: None,
        },
        1000,
    );
    assert_eq!(session.standing(), Standing::Settled);
}

#[test]
fn results_without_notes_read_back() {
    let claim = json!({"items":["i/1"],"gesture":"g","attempt":1,"say":"x","source":"eye",
        "status":"fail","why":"w","at":[3],"events":[1,9],"ms":5});
    let read: ClaimResult = ok(serde_json::from_value(claim.clone()));
    assert_eq!(json!(read), claim, "and nothing is added to them");
    let item = json!({"item":"i/1","status":"pass","gestures":["g"],"earlier_failures":0});
    let read: ItemResult = ok(serde_json::from_value(item.clone()));
    assert_eq!(json!(read), item);
}

/// The names a catalog used before mean the same.
#[test]
fn the_words_of_the_first_catalog_are_still_understood() {
    let check = |text: Value| -> Check { ok(serde_json::from_value(text)) };
    assert_eq!(
        check(json!({"check":"clause_deleted","field":"terminal"})),
        check(json!({"check":"clause_edited","field":"terminal","change":"deleted"}))
    );
    assert!(matches!(
        check(json!({"check":"is","fact":"composition","value":null,"given":{"is":"start"}})),
        Check::Is {
            fact: Fact::Composition,
            value: Some(Value::Null),
            ..
        }
    ));
    let acts = json!([{"do":"open","host":"h1"}, {"do":"copy_image","width":2,"height":3}]);
    let acts: Vec<Act> = ok(serde_json::from_value(acts));
    assert!(matches!(acts[0], Act::Open { prefix: None, .. }));
    assert!(matches!(
        acts[1],
        Act::CopyImage {
            noise: false,
            text: None,
            ..
        }
    ));
    assert_eq!(
        json!(acts[1]),
        json!({"do":"copy_image","width":2,"height":3})
    );
}
