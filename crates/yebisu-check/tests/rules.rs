//! What a catalog may not say: conditions that hide yebisu's fault, claims that
//! silence leaves open, notes for what asks for more, files that do not fit.
use serde_json::{Value, json};
use std::{collections::BTreeMap, fs, path::Path};
use yebisu_check::catalog::Catalog;

/// A gesture with a claim under test and, if given, another one beside it.
fn catalog(only_if: Value, checks: Value, beside: Option<Value>) -> String {
    let claim = |item: &str, only_if: Value, checks: Value| {
        let text = checks.to_string();
        let eye = text.contains("\"answer\"") || text.contains("\"question\"");
        json!({"items": [item], "say": item, "source": if eye { "eye" } else { "hand" },
            "only_if": only_if, "checks": checks})
    };
    let mut claims = vec![claim("i/1", only_if, checks)];
    claims.extend(beside.map(|checks| claim("i/2", json!([]), checks)));
    let asked = json!(claims).to_string().contains("\"q\"");
    let questions = if asked {
        json!([{"id": "q", "ask": "?", "choices": [{"id": "a", "label": "a"}, {"id": "b", "label": "b"}]}])
    } else {
        json!([])
    };
    json!({"id": "c", "stages": [{"id": "s", "title": "s", "setup": []}], "gestures": [
        {"id": "g", "stage": "s", "title": "g", "steps": ["."], "seconds": 5,
            "claims": claims, "questions": questions}]})
    .to_string()
}

fn parse(only_if: Value, checks: Value, beside: Option<Value>) -> Result<Catalog, String> {
    Catalog::parse(&catalog(only_if, checks, beside)).map_err(|error| error.to_string())
}

fn seen(what: Value) -> Value {
    json!({"check": "seen", "what": what, "times": {"at_least": 1}})
}

fn input() -> Value {
    json!([{"check": "receives", "stream": "x"}])
}

/// Rule 5: a condition reads the hand, iPadOS or the practice host.
#[test]
fn a_condition_yebisu_could_spoil_needs_a_claim_that_says_so() {
    let good = [
        json!({"is":"touched","pointer":"finger","phase":"ended"}),
        json!({"is":"touched","on":"terminal"}),
        json!({"is":"touched","on":"pane:p1","ended_on":"pane:p2"}),
        json!({"is":"key","chord":"cmd-t","origin":"hardware"}),
        json!({"is":"any_key","origin":"hardware","phase":"up"}),
        json!({"is":"keyboard","placement":"docked"}),
        json!({"is":"lifecycle","phase":"inactive"}),
        json!({"is":"rotated"}),
        json!({"is":"narrower_than","points":352.0}),
        json!({"is":"relaunched"}),
        json!({"is":"host","did":"drop"}),
        json!({"is":"marked","refused_too":true}),
        json!({"is":"committed","refused_too":true,"retired":true}),
        json!({"is":"menu","name":"edit","ended":"touch_outside"}),
        json!({"is":"copied","own":false}),
        json!({"is":"picture","by":"system"}),
        json!({"is":"lasted","from":{"is":"lifecycle","phase":"background"},
            "to":{"is":"lifecycle","phase":"active"},"at_most":20000}),
        json!({"is":"after","first":{"is":"host","did":"popup"},"then":{"is":"rotated"}}),
    ];
    for what in good {
        if let Err(error) = parse(json!([seen(what.clone())]), input(), None) {
            panic!("{what}: {error}");
        }
    }
    let bad = [
        json!({"is":"drawn","part":"link_card"}),
        json!({"is":"screen","key":"palette.open","value":true}),
        json!({"is":"marked"}),
        json!({"is":"committed"}),
        json!({"is":"key","chord":"cmd-t"}),
        json!({"is":"key","chord":"cmd-t","origin":"key_bar"}),
        json!({"is":"key","chord":"cmd-t","origin":"hardware","command":"new_tab"}),
        json!({"is":"any_key","origin":"software"}),
        json!({"is":"touched","on":"link_card.open"}),
        json!({"is":"link","state":"connected"}),
        json!({"is":"request","method":"tab.create"}),
        json!({"is":"any_input"}),
        json!({"is":"focus","field":"palette"}),
        json!({"is":"menu","name":"edit"}),
        json!({"is":"frame"}),
        json!({"is":"log","code":"connecting"}),
        json!({"is":"host","did":"answered pane.split"}),
        json!({"is":"after","first":{"is":"rotated"},"then":{"is":"selected"}}),
        json!({"is":"any_of","of":[{"is":"rotated"},{"is":"selected"}]}),
    ];
    for what in bad {
        match parse(json!([seen(what.clone())]), input(), None) {
            Ok(_) => panic!("{what} was accepted"),
            Err(error) => assert!(error.contains("no claim says so"), "{what}: {error}"),
        }
    }
}

#[test]
fn another_claim_about_the_same_thing_makes_it_a_condition() {
    let open = json!({"is":"screen","key":"palette.open","value":true});
    let condition = || json!([seen(open.clone())]);
    assert!(parse(condition(), input(), Some(json!([seen(open.clone())]))).is_ok());
    // Another value, another thing.
    let closed = json!({"is":"screen","key":"palette.open","value":false});
    assert!(parse(condition(), input(), Some(json!([seen(closed)]))).is_err());
    let follows = json!([{"check":"follows",
        "first":{"is":"key","chord":"cmd-/","origin":"hardware"},"then":open}]);
    assert!(parse(condition(), input(), Some(follows)).is_ok());
    // The claim itself is none: it would stay open with its condition.
    assert!(parse(condition(), json!([seen(open.clone())]), None).is_err());
    // Nobody can touch a button that was never painted.
    let button = json!([seen(json!({"is":"touched","on":"link_card.open"}))]);
    let painted = json!([seen(json!({"is":"drawn","part":"link_card.open"}))]);
    assert!(parse(button.clone(), input(), Some(painted)).is_ok());
    let tap = json!({"is":"touched","pointer":"finger"});
    let placed = |part: &str| json!([{"check":"placed","part":part,"inside":"window","given":tap}]);
    assert!(parse(button.clone(), input(), Some(placed("link_card.open"))).is_ok());
    assert!(parse(button.clone(), input(), Some(placed("link_card"))).is_err());
    let gone = json!([seen(
        json!({"is":"drawn","part":"link_card.open","gone":true})
    )]);
    assert!(parse(button, input(), Some(gone)).is_err());
    // What must not happen is noticed by a claim that says just that.
    let never = json!({"check":"never","what":{"is":"drawn","part":"link_card"},
        "given":{"is":"touched","pointer":"finger"}});
    assert!(parse(json!([never]), input(), None).is_err());
    assert!(parse(json!([never]), input(), Some(json!([never]))).is_ok());
    // A fact that only has to stay is noticed by whatever looks at it.
    let key = json!({"is":"any_key","origin":"hardware"});
    let kept = json!([{"check":"kept","fact":{"screen":"pane"},"across":key}]);
    assert!(parse(kept.clone(), input(), None).is_err());
    let is = |name: &str| json!([{"check":"is","fact":{"screen":name},"value":"p1","given":key}]);
    assert!(parse(kept.clone(), input(), Some(is("pane"))).is_ok());
    assert!(parse(kept, input(), Some(is("tab"))).is_err());
    // A host answers what yebisu asked.
    let answered = json!([seen(json!({"is":"host","did":"answered pane.split"}))]);
    let asked = json!([seen(json!({"is":"request","method":"pane.split"}))]);
    assert!(parse(answered, input(), Some(asked)).is_ok());
}

/// Two claims that wait for each other would both stay open.
#[test]
fn a_claim_under_the_same_condition_does_not_notice_it() {
    let open = json!({"is":"drawn","part":"palette"});
    let mut text: Value = match serde_json::from_str(&catalog(
        json!([seen(open.clone())]),
        input(),
        Some(json!([seen(open.clone())])),
    )) {
        Ok(text) => text,
        Err(error) => panic!("{error}"),
    };
    assert!(Catalog::parse(&text.to_string()).is_ok());
    text["gestures"][0]["claims"][1]["only_if"] = json!([seen(open)]);
    assert!(Catalog::parse(&text.to_string()).is_err());
}

#[test]
fn only_what_was_done_or_set_is_a_condition() {
    let start = json!({"is":"start"});
    let key = json!({"is":"any_key","origin":"hardware"});
    let good = [
        json!({"check":"is","fact":{"screen":"mode.options.option_key"},"value":"alt","given":start}),
        json!({"check":"is","fact":"keyboard","value":"docked","given":start}),
        json!({"check":"is","fact":"orientation","value":"portrait","given":start}),
        json!({"check":"never","what":{"is":"touched"},"given":key}),
        json!({"check":"kept","fact":"keyboard","across":key}),
        json!({"check":"hardware_typing","min":3}),
        json!({"check":"middle_clause","field":"terminal"}),
        json!({"check":"answer","question":"q","is":["a"]}),
        json!({"check":"auto","name":"option:option_key=alt"}),
        json!({"check":"follows","first":{"is":"turned","to":"landscape"},"then":{"is":"turned","to":"portrait"}}),
    ];
    for check in good {
        if let Err(error) = parse(json!([check]), input(), None) {
            panic!("{check}: {error}");
        }
    }
    let bad = [
        json!({"check":"is","fact":{"screen":"palette.open"},"value":true,"given":start}),
        json!({"check":"is","fact":"focus","value":["terminal",true],"given":start}),
        json!({"check":"is","fact":"rows","value":40,"given":start}),
        json!({"check":"is","fact":{"screen":"mode.input_paused"},"value":false,"given":start}),
        json!({"check":"auto","name":"log"}),
        json!({"check":"receives","stream":"x"}),
        json!({"check":"each_press_once","min":1}),
        json!({"check":"placed","part":"edit_bar","inside":"window","given":key}),
    ];
    for check in bad {
        assert!(
            parse(json!([check]), input(), None).is_err(),
            "{check} was accepted"
        );
    }
}

/// The same holds for the moment from which a check looks.
#[test]
fn what_a_check_waits_for_is_a_condition_too() {
    let never = |given: Value| json!([{"check":"never","what":{"is":"any_input"},"given":given}]);
    let drawn = json!({"is":"drawn","part":"link_card"});
    assert!(parse(json!([]), never(json!({"is":"rotated"})), None).is_ok());
    assert!(parse(json!([]), never(drawn.clone()), None).is_err());
    assert!(
        parse(
            json!([]),
            never(drawn.clone()),
            Some(json!([seen(drawn.clone())]))
        )
        .is_ok()
    );
    let during = json!([{"check":"during","from":drawn,
        "checks":[{"check":"receives","stream":"x"}]}]);
    assert!(parse(json!([]), during.clone(), None).is_err());
    assert!(parse(json!([]), during, Some(json!([seen(drawn)]))).is_ok());
    // The end may be yebisu's to bring: when it never comes, the part fails.
    let until = json!([{"check":"during","from":{"is":"host","did":"drop"},
        "until":{"is":"link","state":"connected"},
        "checks":[{"check":"receives","stream":"x"}]}]);
    assert!(parse(json!([]), until, None).is_ok());
}

#[test]
fn checks_with_arguments_that_say_nothing_are_refused() {
    let key = json!({"is":"any_key","origin":"hardware"});
    let cases = [
        (
            "none or several",
            json!({"check":"is","fact":"rows","given":key}),
        ),
        (
            "none or several",
            json!({"check":"is","fact":"rows","value":3,"same_as":"columns","given":key}),
        ),
        (
            "how many parts",
            json!({"check":"during","from":key,"each":true,"checks":[{"check":"lands_in","at":"h1/p1"}]}),
        ),
        (
            "counts to zero",
            json!({"check":"during","from":key,"checks":[]}),
        ),
        (
            "counts to zero",
            json!({"check":"during","from":key,"checks":[{"check":"hardware_typing","min":0}]}),
        ),
        (
            "counts to zero",
            json!({"check":"during","from":key,"times":{"exactly":0},
                "checks":[{"check":"lands_in","at":"h1/p1"}]}),
        ),
        (
            "before anybody did anything",
            json!({"check":"during","from":{"is":"start"},"checks":[
                {"check":"never","what":{"is":"any_input"},"given":{"is":"start"}}]}),
        ),
        (
            "counts to zero",
            json!({"check":"placed","part":"x","given":key}),
        ),
        (
            "gap to nothing",
            json!({"check":"placed","part":"x","inside":"window","gap":1.0,"given":key}),
        ),
        (
            "before anybody did anything",
            json!({"check":"placed","part":"x","inside":"window","given":{"is":"start"}}),
        ),
    ];
    for (why, check) in cases {
        match parse(json!([]), json!([check]), None) {
            Ok(_) => panic!("{check} was accepted"),
            Err(error) => assert!(error.contains(why), "{check}: {error}"),
        }
    }
    // A part from the beginning on is fine when something has to come in it.
    let during = json!([{"check":"during","from":{"is":"start"},
        "checks":[{"check":"lands_in","at":"h1/p1"}]}]);
    assert!(parse(json!([]), during, None).is_ok());
    // With an act among the conditions a state from the start is a claim.
    let placed = json!([{"check":"placed","part":"x","inside":"window","given":{"is":"start"}}]);
    assert!(parse(json!([seen(key)]), placed, None).is_ok());
}

/// A right app looks dead while the host keeps it waiting.
#[test]
fn a_host_that_answers_after_the_silence_is_refused() {
    let gesture = |acts: Value, cues: Value, settle: Value| {
        let text = catalog(json!([seen(json!({"is":"rotated"}))]), input(), None);
        let mut text: Value = serde_json::from_str(&text).unwrap_or_default();
        text["gestures"][0]["prepare"] = acts;
        text["gestures"][0]["cues"] = cues;
        if !settle.is_null() {
            text["gestures"][0]["settle_ms"] = settle;
        }
        Catalog::parse(&text.to_string()).map_err(|error| error.to_string())
    };
    let none = || json!([]);
    for act in [
        json!({"do":"delay","host":"h1","ms":5000}),
        json!({"do":"fault","host":"h1","kind":{"slow_dial":5000}}),
    ] {
        let cue = json!([{"when":{"is":"rotated"},"act":act}]);
        for found in [
            gesture(json!([act]), none(), Value::Null),
            gesture(none(), cue.clone(), Value::Null),
        ] {
            let error = found.err().unwrap_or_default();
            assert!(
                error.contains("silence fails after 4000 ms"),
                "{act}: {error}"
            );
        }
        assert!(gesture(none(), cue, json!(8000)).is_ok(), "{act}");
    }
    let short = json!([{"do":"delay","host":"h1","ms":900}]);
    assert!(gesture(short, none(), Value::Null).is_ok());
}

/// A preference has no wrong answer, and is only written down.
#[test]
fn a_question_that_is_only_recorded_may_accept_every_choice() {
    let noted = |unsure: Value| {
        json!([{"check":"noted","name":"option","what":{"question":"q"},
            "given":{"is":"start"},"unsure":unsure}])
    };
    assert!(parse(json!([]), noted(json!([])), None).is_ok());
    assert!(parse(json!([]), noted(json!(["b"])), None).is_ok());
    let refused = [
        ("does not offer", noted(json!(["z"]))),
        ("every choice open", noted(json!(["a", "b"]))),
        (
            "cannot fail",
            json!([seen(json!({"is":"any_input"})),
                {"check":"answer","question":"q","is":["a","b"]}]),
        ),
    ];
    for (why, checks) in refused {
        match parse(json!([]), checks.clone(), None) {
            Ok(_) => panic!("{checks} was accepted"),
            Err(error) => assert!(error.contains(why), "{checks}: {error}"),
        }
    }
}

#[test]
fn a_question_of_a_moment_says_when_it_begins() {
    let asked = |when: Value, until: Value, beside: Option<Value>| {
        let text = catalog(
            json!([seen(json!({"is":"rotated"}))]),
            json!([{"check":"answer","question":"q","is":["a"]}]),
            beside,
        );
        let mut text: Value = serde_json::from_str(&text).unwrap_or_default();
        let question = &mut text["gestures"][0]["questions"][0];
        question["when"] = when;
        question["holds_until"] = until;
        Catalog::parse(&text.to_string()).is_ok()
    };
    let split = json!({"is":"keyboard","placement":"split"});
    let docked = json!({"is":"keyboard","placement":"docked"});
    assert!(asked(split.clone(), docked.clone(), None));
    assert!(asked(split, Value::Null, None));
    assert!(!asked(Value::Null, docked, None));
    let card = json!({"is":"drawn","part":"link_card"});
    assert!(!asked(card.clone(), Value::Null, None));
    assert!(asked(card.clone(), Value::Null, Some(json!([seen(card)]))));
}

/// Rule 4: an entry that can only stay pending settles nothing.
#[test]
fn a_claim_that_silence_leaves_open_is_named() {
    let silent = |only_if: Value, checks: Value| match parse(only_if, checks, None) {
        Ok(catalog) => catalog.notices_silence().is_err(),
        Err(error) => panic!("{error}"),
    };
    let act = json!([seen(json!({"is":"any_key","origin":"hardware"}))]);
    assert!(silent(json!([]), input()));
    assert!(!silent(act, input()));
    // A state that was there before says nothing about when the hand was done.
    let docked = json!([{"check":"is","fact":"keyboard","value":"docked","given":{"is":"start"}}]);
    assert!(silent(docked, input()));
    // An app that refuses what the input method hands over leaves these open.
    for check in [
        json!({"check":"commits_arrive_once","times":1}),
        json!({"check":"painted_as_marked","field":"terminal"}),
        json!({"check":"scrolls","how":"caught"}),
    ] {
        assert!(silent(json!([]), json!([check])), "{check}");
    }
    for act in [
        json!({"check":"middle_clause","field":"terminal"}),
        json!({"check":"hardware_typing","min":3}),
        json!({"check":"modifier_first","chord":"ctrl-g"}),
        json!({"check":"follows","first":{"is":"rotated"},"then":{"is":"rotated"}}),
        json!({"check":"never","what":{"is":"rotated"},"given":{"is":"touched"}}),
    ] {
        assert!(!silent(json!([act]), input()), "{act}");
    }
    for check in [
        json!({"check":"each_press_once","min":3}),
        json!({"check":"follows","first":{"is":"rotated"},"then":{"is":"any_input"}}),
        json!({"check":"is","fact":"rows","value":3,"given":{"is":"rotated"}}),
        json!({"check":"during","from":{"is":"rotated"},"checks":[{"check":"lands_in","at":"h1/p1"}]}),
    ] {
        assert!(!silent(json!([]), json!([check])), "{check}");
    }
}

/// The inventory's items by id, with their kind.
fn inventory() -> BTreeMap<String, String> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../device-check/inventory");
    let files = fs::read_dir(&folder).unwrap_or_else(|error| panic!("{folder:?}: {error}"));
    let mut found = BTreeMap::new();
    for file in files.flatten().map(|file| file.path()) {
        if file.extension().is_none_or(|ending| ending != "json") {
            continue;
        }
        let text = fs::read_to_string(&file).unwrap_or_else(|error| panic!("{file:?}: {error}"));
        let part: Value =
            serde_json::from_str(&text).unwrap_or_else(|error| panic!("{file:?}: {error}"));
        for item in part["items"].as_array().into_iter().flatten() {
            let text = |name: &str| item[name].as_str().unwrap_or_default().to_owned();
            found.insert(text("id"), text("kind"));
        }
    }
    found
}

#[test]
fn only_a_record_is_settled_by_writing_a_value_down() {
    let noted = json!({"check":"noted","name":"n","what":"received","given":{"is":"rotated"}});
    for checks in [
        json!([noted]),
        json!([{"check":"during","from":{"is":"rotated"},"checks":[noted]}]),
    ] {
        let Ok(catalog) = parse(json!([]), checks, None) else {
            panic!("a note is refused")
        };
        assert!(catalog.records_only_records(|item| item == "i/1").is_ok());
        assert!(catalog.records_only_records(|_| false).is_err());
    }
    let Ok(other) = parse(json!([]), input(), None) else {
        panic!("a plain claim is refused")
    };
    assert!(other.records_only_records(|_| false).is_ok());
}

/// Beside a check that asks something of yebisu, a note only writes down.
#[test]
fn a_note_settles_nothing_beside_what_the_hand_did() {
    let rotated = json!({"is":"rotated"});
    let noted = json!({"check":"noted","name":"n","what":"received","given":rotated});
    let pressed = json!({"is":"key","chord":"enter","origin":"hardware"});
    for (beside, settles) in [
        (input()[0].clone(), true),
        (json!({"check":"receives_nothing","given":rotated}), true),
        (seen(rotated.clone()), false),
        (
            json!({"check":"follows","first":rotated,"then":pressed}),
            false,
        ),
        (json!({"check":"hardware_typing","min":1}), false),
    ] {
        let Ok(catalog) = parse(json!([]), json!([beside, noted]), None) else {
            panic!("{beside} is refused")
        };
        let found = catalog.records_only_records(|_| false);
        assert_eq!(found.is_ok(), settles, "{beside}: {found:?}");
    }
}

#[test]
fn the_shipped_catalog_keeps_every_rule() {
    let catalog = Catalog::shipped().unwrap_or_else(|error| panic!("{error}"));
    let known = inventory();
    assert!(known.len() > 2000);
    let result =
        catalog.records_only_records(|item| known.get(item).is_some_and(|k| k == "record"));
    assert!(result.is_ok(), "{result:?}");
    for item in catalog.items() {
        assert!(known.contains_key(item), "{item} is not in the inventory");
    }
}

fn stage(id: &str, gestures: &[&str]) -> String {
    let gestures: Vec<Value> = gestures
        .iter()
        .map(|name| {
            json!({"id": name, "title": name, "steps": ["."], "seconds": 5, "claims": [
                {"items": [format!("i/{name}")], "say": "x", "source": "hand", "checks": input()}]})
        })
        .collect();
    json!({"stage": {"id": id, "title": id, "setup": []}, "gestures": gestures}).to_string()
}

#[test]
fn the_index_gives_the_order_of_the_stages() {
    let (a, b) = (stage("a", &["a.1", "a.2"]), stage("b", &["b.1"]));
    let files = [("a", a.as_str()), ("b", b.as_str())];
    let index = |stages: Value| json!({"id": "c", "stages": stages}).to_string();
    let catalog = Catalog::assemble(&index(json!(["b", "a"])), &files)
        .unwrap_or_else(|error| panic!("{error}"));
    let order: Vec<(&str, &str)> = catalog
        .gestures
        .iter()
        .map(|gesture| (gesture.stage.as_str(), gesture.id.as_str()))
        .collect();
    assert_eq!(order, [("b", "b.1"), ("a", "a.1"), ("a", "a.2")]);
    let other = stage("a", &["a.1"]).replace("\"id\":\"a.1\"", "\"id\":\"a.1\",\"stage\":\"b\"");
    type Row<'a> = (&'a str, Value, [(&'a str, &'a str); 2]);
    let refused: Vec<Row<'_>> = vec![
        ("no file for stage z", json!(["a", "b", "z"]), files),
        ("leaves out stage b", json!(["a"]), files),
        ("appears twice", json!(["a", "b", "a"]), files),
        ("is about a", json!(["a", "b"]), [("a", &a), ("b", &a)]),
        ("names b", json!(["a", "b"]), [("a", &other), ("b", &b)]),
    ];
    for (why, stages, files) in refused {
        match Catalog::assemble(&index(stages.clone()), &files) {
            Ok(_) => panic!("{stages} was accepted"),
            Err(error) => assert!(error.to_string().contains(why), "{stages}: {error}"),
        }
    }
}

/// A stage's file that nobody compiled in would be missing on the iPad only.
#[test]
fn every_file_of_the_catalog_is_shipped() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("catalog");
    let files = fs::read_dir(&folder).unwrap_or_else(|error| panic!("{folder:?}: {error}"));
    let mut names: Vec<String> = files
        .flatten()
        .filter_map(|file| Some(file.path().file_stem()?.to_str()?.to_owned()))
        .filter(|name| name != "index")
        .collect();
    names.sort();
    let catalog = Catalog::shipped().unwrap_or_else(|error| panic!("{error}"));
    let mut stages: Vec<&str> = catalog
        .stages
        .iter()
        .map(|stage| stage.id.as_str())
        .collect();
    stages.sort_unstable();
    assert_eq!(names, stages);
}
