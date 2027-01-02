//! The file formats: names of keys, records, results and refused catalogs.
use serde_json::{Value, json};
use yebisu_check::{
    Error,
    catalog::{Catalog, Source},
    event::{Event, base, chord, parse_record},
    result::{ClaimResult, Environment, Status, items},
};

#[test]
fn a_key_has_one_name() {
    for (name, wanted) in [
        ("a", "a"),
        ("A", "shift-a"),
        ("shift-A", "shift-a"),
        ("ctrl-c", "ctrl-c"),
        ("Control-C", "ctrl-c"),
        ("ctrl-shift-C", "ctrl-shift-c"),
        ("alt-X", "alt-shift-x"),
        ("shift-ctrl-up", "ctrl-shift-up"),
        ("Esc", "escape"),
        ("return", "enter"),
        ("cmd-shift-p", "shift-cmd-p"),
        ("-", "-"),
        ("ctrl--", "ctrl--"),
        (" ", "space"),
        ("?", "?"),
        ("pageup", "pageup"),
        ("あ", "あ"),
        ("", ""),
    ] {
        assert_eq!(chord(name), wanted, "{name:?}");
        assert_eq!(chord(&chord(name)), wanted, "{name:?} twice");
    }
    assert_eq!(base("ctrl-shift-up"), "up");
    assert_eq!(base("ctrl--"), "-");
}

#[test]
fn a_record_reads_back_and_refuses_a_gap() {
    let lines = [
        json!({"ms": 1, "seq": 1, "k": "gesture", "id": "g", "attempt": 1}),
        json!({"ms": 5, "seq": 2, "k": "modifiers",
            "ctrl": true, "alt": false, "shift": false, "cmd": false}),
        json!({"ms": 5, "seq": 3, "k": "received", "at": {"host": "h1", "pane": "p1"},
            "what": {"key": {"chord": "ctrl-c", "phase": "down"}}}),
    ];
    let text = |lines: &[Value]| {
        let lines: Vec<String> = lines.iter().map(Value::to_string).collect();
        lines.join("\n")
    };
    match parse_record(&text(&lines)) {
        Ok(events) => {
            assert_eq!(events.len(), 3);
            assert!(matches!(
                events[1].event,
                Event::Modifiers { ctrl: true, .. }
            ));
        }
        Err(error) => panic!("{error}"),
    }
    let gap = [lines[0].clone(), lines[2].clone()];
    assert!(matches!(
        parse_record(&text(&gap)),
        Err(Error::Order {
            previous: 1,
            found: 3
        })
    ));
    let mut back = lines.clone();
    back[2]["ms"] = json!(4);
    assert!(matches!(
        parse_record(&text(&back)),
        Err(Error::Order { .. })
    ));
    assert!(matches!(parse_record("{\"ms\":1}"), Err(Error::Json(_))));
}

/// Rule 1: a Simulator, a host test or a browser proves nothing about a hand,
/// and a Mac nothing about an iPad.
#[test]
fn only_the_device_proves_an_ipad_item() {
    use Environment::*;
    for environment in [Device, Mac, Simulator, HostTest, Browser] {
        for source in [Source::Hand, Source::Eye, Source::Auto] {
            assert_eq!(
                environment.proves(source),
                environment == Device,
                "{environment:?}"
            );
        }
        assert_eq!(
            environment.proves_mac(),
            environment == Mac,
            "{environment:?}"
        );
    }
}

fn result(gesture: &str, attempt: u32, item: &str, status: Status) -> ClaimResult {
    ClaimResult {
        items: vec![item.into()],
        gesture: gesture.into(),
        instead_of: None,
        attempt,
        say: String::new(),
        source: Source::Hand,
        status,
        why: format!("{gesture} {attempt}"),
        at: Vec::new(),
        events: (0, 0),
        ms: 0,
        notes: Vec::new(),
    }
}

#[test]
fn an_items_standing_is_the_last_decision_of_every_gesture() {
    use Status::*;
    type Case = (&'static str, Vec<(&'static str, u32, Status)>, Status, u32);
    let cases: Vec<Case> = vec![
        ("passed", vec![("a", 1, Pass)], Pass, 0),
        (
            "passed the second time",
            vec![("a", 1, Fail), ("a", 2, Pass)],
            Pass,
            1,
        ),
        (
            "failed the second time",
            vec![("a", 1, Pass), ("a", 2, Fail)],
            Fail,
            0,
        ),
        (
            "a failure is not taken back by an attempt that showed nothing",
            vec![("a", 1, Fail), ("a", 2, NotObserved)],
            Fail,
            0,
        ),
        (
            "nor by one that could not be done",
            vec![("a", 1, Fail), ("a", 2, NotPossible)],
            Fail,
            0,
        ),
        (
            "two claims of one attempt, one of them failed",
            vec![("a", 1, Pass), ("a", 1, Fail)],
            Fail,
            0,
        ),
        (
            "two failed claims are one failed attempt",
            vec![
                ("a", 1, Fail),
                ("a", 1, Fail),
                ("a", 2, Pass),
                ("a", 2, Pass),
            ],
            Pass,
            1,
        ),
        (
            "late input failed a passed attempt",
            vec![("a", 1, Pass), ("b", 1, Pass), ("a", 1, Fail)],
            Fail,
            0,
        ),
        (
            "another gesture did not show it",
            vec![("a", 1, Pass), ("b", 1, NotObserved)],
            NotObserved,
            0,
        ),
        (
            "another gesture failed it",
            vec![("a", 1, Fail), ("b", 1, Pass)],
            Fail,
            0,
        ),
        (
            "never shown",
            vec![("a", 1, NotObserved), ("a", 2, NotPossible)],
            NotPossible,
            0,
        ),
    ];
    for (what, claims, status, earlier) in cases {
        let claims: Vec<ClaimResult> = claims
            .into_iter()
            .map(|(gesture, attempt, status)| result(gesture, attempt, "i/1", status))
            .collect();
        let found = items(&claims);
        assert_eq!(found.len(), 1, "{what}");
        assert_eq!(
            (found[0].status, found[0].earlier_failures),
            (status, earlier),
            "{what}"
        );
        assert_eq!(status == Pass, found[0].why.is_empty(), "{what}");
    }
}

#[test]
fn items_do_not_mix() {
    let claims = [
        result("a", 1, "i/2", Status::Fail),
        result("a", 1, "i/1", Status::Pass),
    ];
    let found: Vec<(String, Status)> = items(&claims)
        .into_iter()
        .map(|item| (item.item, item.status))
        .collect();
    assert_eq!(
        found,
        [("i/2".into(), Status::Fail), ("i/1".into(), Status::Pass)]
    );
}

fn good() -> Value {
    json!({
        "id": "c",
        "stages": [{"id": "s", "title": "s", "setup": []}, {"id": "t", "title": "t", "setup": []}],
        "gestures": [
            {
                "id": "g", "stage": "s", "title": "g", "steps": ["."], "seconds": 5,
                "claims": [{
                    "items": ["i/1"], "say": "g", "source": "eye",
                    "checks": [
                        {"check": "seen", "what": {"is": "any_input"}, "times": {"at_least": 1}},
                        {"check": "answer", "question": "q", "is": ["a"], "unsure": ["c"]}
                    ]
                }],
                "questions": [{"id": "q", "ask": "?", "choices": [
                    {"id": "a", "label": "a"}, {"id": "b", "label": "b"}, {"id": "c", "label": "c"}]}]
            },
            {
                "id": "h", "stage": "t", "title": "h", "steps": ["."], "seconds": 5,
                "claims": [{"items": ["i/2"], "say": "h", "source": "hand",
                    "checks": [{"check": "receives", "stream": "x"}]}]
            }
        ]
    })
}

#[test]
fn a_catalog_that_could_prove_nothing_is_refused() {
    assert!(Catalog::parse(&good().to_string()).is_ok());
    let claim = |claim: Value| ("/gestures/0/claims/0", claim);
    let checks = |checks: Value| ("/gestures/0/claims/0/checks", checks);
    let answer = json!({"check": "answer", "question": "q", "is": ["a"]});
    let input = json!({"check": "seen", "what": {"is": "any_input"}, "times": {"at_least": 1}});
    let choices = |ids: &[&str]| {
        let all: Vec<Value> = ids
            .iter()
            .map(|id| json!({"id": id, "label": id}))
            .collect();
        json!(all)
    };
    let question = json!({"id": "q", "ask": "?", "choices": choices(&["a", "b", "c"])});
    let unread = json!({"id": "r", "ask": "?", "choices": choices(&["a", "b"])});
    let cases: Vec<(&str, (&str, Value))> = vec![
        ("appears twice", ("/gestures/1/id", json!("g"))),
        ("appears twice", ("/stages/1/id", json!("s"))),
        ("unknown stage", ("/gestures/0/stage", json!("u"))),
        (
            "comes back later",
            (
                "/stages",
                json!([{"id": "t", "title": "t", "setup": []}, {"id": "s", "title": "s", "setup": []}]),
            ),
        ),
        ("planned time", ("/gestures/0/seconds", json!(0))),
        ("needs steps", ("/gestures/0/steps", json!([]))),
        ("needs steps", ("/gestures/1/claims", json!([]))),
        ("settles no item", ("/gestures/0/claims/0/items", json!([]))),
        ("has no check", ("/gestures/1/claims/0/checks", json!([]))),
        ("asks nothing", checks(json!([input]))),
        (
            "its source is the eye",
            ("/gestures/0/claims/0/source", json!("hand")),
        ),
        ("before anybody did anything", checks(json!([answer]))),
        (
            "before anybody did anything",
            checks(json!([answer, {"check": "never",
                "what": {"is": "any_input"}, "given": {"is": "start"}}])),
        ),
        (
            "before anybody did anything",
            (
                "/gestures/1/claims/0/checks",
                json!([{"check": "receives_nothing", "given": {"is": "any_of",
                    "of": [{"is": "marked"}, {"is": "start"}]}}]),
            ),
        ),
        (
            "does not ask",
            checks(json!([input, answer, {"check": "answer", "question": "z", "is": ["a"]}])),
        ),
        (
            "does not offer",
            checks(json!([input, {"check": "answer", "question": "q", "is": ["z"]}])),
        ),
        (
            "does not offer",
            checks(
                json!([input, {"check": "answer", "question": "q", "is": ["a"], "unsure": ["z"]}]),
            ),
        ),
        (
            "cannot pass",
            checks(json!([input, {"check": "answer", "question": "q", "is": []}])),
        ),
        (
            "cannot fail",
            checks(json!([input, {"check": "answer", "question": "q", "is": ["a", "b", "c"]}])),
        ),
        (
            "cannot fail",
            checks(
                json!([input, {"check": "answer", "question": "q", "is": ["a", "b"], "unsure": ["c"]}]),
            ),
        ),
        (
            "two ways",
            checks(
                json!([input, {"check": "answer", "question": "q", "is": ["a"], "unsure": ["a"]}]),
            ),
        ),
        (
            "counts to zero",
            checks(json!([answer, {"check": "seen",
                "what": {"is": "any_input"}, "times": {"exactly": 0}}])),
        ),
        (
            "counts to zero",
            (
                "/gestures/1/claims/0/checks",
                json!([{"check": "commits_arrive_once", "times": 0}]),
            ),
        ),
        (
            "only runs by itself",
            (
                "/gestures/1/claims/0/checks",
                json!([{"check": "auto", "name": "model"}]),
            ),
        ),
        (
            "offers a choice twice",
            (
                "/gestures/0/questions/0/choices",
                choices(&["a", "b", "c", "c"]),
            ),
        ),
        (
            "does not offer",
            ("/gestures/0/questions/0/choices", choices(&["a"])),
        ),
        (
            "appears twice",
            ("/gestures/0/questions", json!([question, question])),
        ),
        (
            "asked for no claim",
            ("/gestures/0/questions", json!([question, unread])),
        ),
        (
            "unknown field",
            claim(json!({"items": ["i"], "say": "", "source": "eye", "checks": [], "x": 1})),
        ),
        ("unknown variant", checks(json!([{"check": "looks_good"}]))),
    ];
    for (why, (at, value)) in cases {
        let mut broken = good();
        let Some(place) = broken.pointer_mut(at) else {
            panic!("{at} is not in the good catalog")
        };
        *place = value.clone();
        match Catalog::parse(&broken.to_string()) {
            Ok(_) => panic!("{at} = {value} was accepted"),
            Err(error) => {
                let said = error.to_string();
                assert!(said.contains(why), "{at} = {value}: {said}");
            }
        }
    }
}

#[test]
fn a_selection_keeps_the_stages_it_needs() {
    let Ok(catalog) = Catalog::parse(&good().to_string()) else {
        panic!("the good catalog is refused")
    };
    let part = catalog.select(|gesture| gesture.id == "h");
    assert_eq!(part.seconds(), 5);
    assert_eq!(part.items().into_iter().collect::<Vec<_>>(), ["i/2"]);
    assert!(part.stage("t").is_some());
    assert!(part.stage("s").is_none());
}
