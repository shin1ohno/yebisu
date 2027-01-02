//! What a slot must be to become a card, and what an untrusted one becomes.
use super::*;
use crate::ask::test_support::{
    card as read, digest_of, edit, form, id, open, permission, recommend, settled, with_card,
    with_question,
};
use serde_json::json;

fn refused(value: &Value) -> Refusal {
    match slot(value, 3).body {
        Body::Unreadable(reason) => reason,
        other => panic!("read as {other:?}"),
    }
}

#[test]
fn an_open_slot_becomes_a_card() {
    let value = with_card(&permission(7, "npm test"), |card| {
        card["hold_until_ms"] = 99.into();
        card["dialog_hidden"] = true.into();
        card["terminal_only"] = json!([{"n": 4, "label": "Yes, allow all"}]);
    });
    let slot = slot(&value, 9);
    assert_eq!((slot.version, slot.id()), (9, Some(id(7).as_str())));
    let card = slot.card().unwrap_or_else(|| panic!("{:?}", slot.body));
    assert_eq!(card.digest, digest_of(&value));
    assert_eq!(
        open_document(&card.id, &card.raw),
        value,
        "it can be written again"
    );
    assert_eq!(card.terminal, Some(("default".into(), "t7".into())));
    assert_eq!((card.created_ms, card.hold_until_ms), (1_007_000, Some(99)));
    assert!(card.dialog_hidden);
    assert_eq!(card.terminal_only[0].n, Some(4));
    let choices = card
        .choices
        .iter()
        .map(|c| (c.key.as_str(), c.n, c.then, c.style, c.text))
        .collect::<Vec<_>>();
    assert_eq!(
        choices,
        [
            ("allow", Some(1), Then::Runs, Style::Primary, false),
            ("always", Some(2), Then::Runs, Style::Danger, false),
            ("stop", Some(3), Then::Stops, Style::Default, false),
            ("tell", None, Then::GoesOn, Style::Default, true),
            ("release", None, Then::GoesOn, Style::Default, false),
        ]
    );
    let drawn = card.drawn_choices().map(|c| c.key.as_str());
    assert_eq!(
        drawn.collect::<Vec<_>>(),
        ["allow", "always", "stop", "tell"]
    );
    assert_eq!((card.marks, card.unknown.len()), (0, 0));
}

/// SHA-256 of the card's bytes, as Python's `hashlib` computes it from the
/// string the helper wrote.
#[test]
fn the_digest_is_of_the_bytes_that_were_read() {
    let raw = "{ \"title\":\"コマンド\" }";
    assert_eq!(
        digest::hex(raw.as_bytes()),
        "a7b78b2d1ce361e6dc04acb2cfd120913bde211c9e4dd6d8e1e50950fd6dcf0d"
    );
    let one = permission(1, "ls");
    let spaced = one["card"]
        .as_str()
        .unwrap_or_default()
        .replacen(':', ": ", 1);
    let mut other = one.clone();
    other["card"] = spaced.into();
    assert_ne!(read(&one).digest, read(&other).digest);
}

#[test]
fn other_states_name_their_question_and_answer() {
    let answer = "b".repeat(32);
    for (state, want) in [("received", 0), ("applied", 1), ("superseded", 2)] {
        let read = slot(&settled(4, state, Some(&answer)), 1);
        let at = match &read.body {
            Body::Received(_) => 0,
            Body::Applied(_) => 1,
            Body::Superseded(_, Why::Unsaid) => 2,
            other => panic!("{other:?}"),
        };
        let found = read.settled().unwrap_or_else(|| panic!("settled"));
        assert_eq!((at, &found.id), (want, &id(4)));
        assert_eq!(found.answer_id.as_deref(), Some(answer.as_str()));
        assert_eq!(
            (found.choice.as_deref(), found.at_ms),
            (Some("allow"), Some(5))
        );
    }
    for (why, want) in [
        ("terminal", Why::Terminal),
        ("gone", Why::Gone),
        ("unused", Why::Unused),
    ] {
        let mut value = settled(4, "superseded", None);
        value["why"] = why.into();
        assert!(matches!(slot(&value, 1).body, Body::Superseded(_, found) if found == want));
    }
    assert_eq!(slot(&Value::Null, 5).body, Body::Free);
    assert_eq!(refused(&settled(4, "thinking", None)), Refusal::State);
}

#[test]
fn what_is_not_the_contracts_shape_is_refused_whole() {
    for value in [json!([]), json!("open"), json!(7), json!(true)] {
        assert_eq!(refused(&value), Refusal::Shape, "{value}");
    }
    for v in [json!(1), json!(3), json!("2"), json!(null)] {
        let mut other = permission(1, "ls");
        other["v"] = v;
        assert_eq!(refused(&other), Refusal::Version);
    }
    for wrong in [json!("7"), json!("Z".repeat(32)), json!(null)] {
        let mut value = permission(1, "ls");
        value["id"] = wrong;
        assert_eq!(refused(&value), Refusal::Field("id"));
    }
    for card in [json!({}), json!("{"), json!("[]"), json!(null)] {
        let mut value = permission(1, "ls");
        value["card"] = card;
        assert!(matches!(
            refused(&value),
            Refusal::Field(_) | Refusal::Shape
        ));
    }
}

/// Every field the contract names must be there, with its own type.
#[test]
fn every_field_is_required() {
    let whole = permission(1, "ls");
    let cards = serde_json::from_str::<Value>(whole["card"].as_str().unwrap_or_default())
        .unwrap_or_else(|e| panic!("{e}"));
    let names = |value: &Value| {
        let map = value.as_object().cloned().unwrap_or_default();
        map.into_iter().map(|(name, _)| name).collect::<Vec<_>>()
    };
    for name in names(&cards) {
        for wrong in [None, Some(json!({"x": 1}))] {
            let value = with_card(&whole, |card| match (&wrong, card.as_object_mut()) {
                (Some(wrong), Some(card)) => card[&name] = wrong.clone(),
                (None, Some(card)) => {
                    card.remove(&name);
                }
                (_, None) => panic!("card"),
            });
            assert!(
                matches!(refused(&value), Refusal::Field(_)),
                "{name}: {wrong:?}"
            );
        }
    }
    for name in names(&cards["question"]) {
        let value = with_question(&whole, |question| {
            question
                .as_object_mut()
                .map(|question| question.remove(&name));
        });
        assert!(matches!(refused(&value), Refusal::Field(_)), "{name}");
    }
}

#[test]
fn questions_and_choices_are_strict_and_bounded() {
    let choice = |field: &str, wrong: Value| {
        with_card(&permission(1, "ls"), |card| {
            card["choices"][1][field] = wrong
        })
    };
    let question = |field: &str, wrong: Value| {
        with_question(&permission(1, "ls"), |question| question[field] = wrong)
    };
    for value in [
        choice("key", json!("allow it")),
        choice("key", json!("allow")),
        choice("n", json!(1)),
        choice("n", json!(300)),
        choice("label", json!("")),
        choice("style", json!("invisible")),
        choice("then", json!("explodes")),
        choice("text", json!("optional")),
        question("kind", json!("sudo")),
        question("title", json!("")),
        question("extra", json!([["one"]])),
        question("warnings", json!(["outside_project"])),
        with_question(&edit(1, "a", &[("+", "x")]), |q| {
            q["files"][0]["hunks"][0]["lines"] = json!([["+", "a\nb"]]);
        }),
        with_question(&edit(1, "a", &[("+", "x")]), |q| {
            q["files"][0]["hunks"][0]["lines"] = json!([["!", "a"]]);
        }),
    ] {
        let refused = refused(&value);
        assert!(
            matches!(refused, Refusal::Field(_) | Refusal::Shape),
            "{value}"
        );
    }
    let many = with_card(&permission(1, "ls"), |card| {
        card["choices"] = vec![card["choices"][0].clone(); 17].into();
    });
    assert_eq!(refused(&many), Refusal::Large("choices"));
}

#[test]
fn a_card_without_a_certain_terminal_offers_none() {
    let unknown = with_card(&permission(1, "ls"), |card| card["terminal"] = Value::Null);
    assert_eq!(read(&unknown).terminal, None);
    let hostile = with_card(&permission(1, "ls"), |card| {
        card["terminal"] = "t7; rm".into()
    });
    assert_eq!(refused(&hostile), Refusal::Field("terminal"));
}

#[test]
fn what_was_cut_cannot_be_approved() {
    let cut = with_question(&permission(1, "ls"), |question| {
        question["truncated"] = true.into();
    });
    let card = read(&cut);
    let keys = card.choices.iter().map(|c| c.key.as_str());
    assert_eq!(keys.collect::<Vec<_>>(), ["stop", "tell", "release"]);
    assert!(card.risky());
}

#[test]
fn hostile_text_is_written_out_and_counted() {
    let value = with_card(&permission(1, "ls \u{202e}x"), |card| {
        card["choices"][0]["label"] = "Y\u{200b}es".into();
        card["cwd"] = "/w/\u{430}pp".into();
    });
    let card = read(&value);
    assert_eq!(card.question.command, "ls <U+202E>x");
    assert_eq!(card.choices[0].label, "Y<U+200B>es");
    assert_eq!(card.cwd, "/w/<U+0430>pp");
    assert_eq!(card.marks, 3);
}

#[test]
fn fields_this_version_does_not_know_are_named() {
    let value = with_question(&permission(1, "ls"), |q| {
        q["network"] = json!(["evil.example"])
    });
    let value = with_card(&value, |card| card["choices"][0]["scope"] = "all".into());
    assert_eq!(read(&value).unknown, ["network", "scope"]);
}

#[test]
fn a_form_is_told_from_a_permission() {
    assert!(!read(&permission(1, "ls")).is_form());
    let one = read(&form(1, 1));
    assert!(one.is_form() && one.is_single());
    let two = read(&form(1, 2));
    assert!(two.is_form() && !two.is_single());
    let drawn = two.drawn_choices().map(|c| c.key.as_str());
    assert_eq!(drawn.collect::<Vec<_>>(), ["stop"]);
}

#[test]
fn a_recommendation_is_read_and_a_wrong_one_is_refused() {
    let value = permission(1, "ls");
    let made = recommend(&value, "allow", "low");
    let found = recommendation(&made)
        .unwrap_or_else(|e| panic!("{e}"))
        .unwrap_or_else(|| panic!("none"));
    assert!(found.is_for(&read(&value)));
    assert_eq!((found.risk, found.checked.len()), (Risk::Low, 1));
    let other = recommendation(&recommend(&permission(1, "rm -rf ~"), "allow", "low"));
    assert!(other.is_ok_and(|r| r.is_some_and(|r| !r.is_for(&read(&value)))));
    assert_eq!(recommendation(&Value::Null), Ok(None));
    let wrong = |field: &str, wrong: Value| {
        let mut made = made.clone();
        made[field] = wrong;
        recommendation(&made)
    };
    assert_eq!(wrong("risk", json!("none")), Err(Refusal::Field("risk")));
    assert_eq!(wrong("v", json!(1)), Err(Refusal::Version));
    assert!(wrong("headline", json!("読".repeat(28))).is_ok());
    assert_eq!(
        wrong("headline", json!("読".repeat(29))),
        Err(Refusal::Large("headline"))
    );
    assert_eq!(
        wrong("text", json!("x".repeat(241))),
        Err(Refusal::Large("text"))
    );
    let look = json!({"path": "a", "line": 1, "why": ""});
    assert_eq!(
        wrong("look", vec![look; 4].into()),
        Err(Refusal::Large("look"))
    );
}

#[test]
fn answers_name_places_that_fit() {
    let card = read(&form(1, 2));
    let (one, many) = (&card.question.asks[0], &card.question.asks[1]);
    let given = |options: &[usize], text: &str| Given {
        options: options.to_vec(),
        text: text.into(),
    };
    assert!(given(&[1], "").fits(one) && given(&[], "MariaDB").fits(one));
    assert!(given(&[0, 1], "速く").fits(many));
    for wrong in [
        given(&[], " "),
        given(&[0, 1], ""),
        given(&[0], "x"),
        given(&[2], ""),
    ] {
        assert!(!wrong.fits(one), "{wrong:?}");
    }
    assert!(!given(&[1, 0], "").fits(many) && !given(&[1, 1], "").fits(many));
    let mut closed = one.clone();
    closed.own_words = false;
    assert!(!given(&[], "MariaDB").fits(&closed));
}

#[test]
fn a_document_of_an_empty_question_is_refused() {
    assert!(matches!(refused(&open(1, &json!({}))), Refusal::Field(_)));
}

/// A rule is shown word for word, whatever its length.
#[test]
fn a_lasting_rule_is_not_cut_or_smoothed() {
    let long = format!("Bash({}) — in this session only", "x".repeat(900));
    let value = with_card(&permission(1, "ls"), |card| {
        card["choices"][1]["grants"] = json!([long, "Bash(\u{430}\nb) — in this session only"]);
    });
    let card = read(&value);
    let grants = &card.choices[1].grants;
    assert_eq!(grants[0], long);
    assert_eq!(grants[1], "Bash(<U+0430><U+240A>b) — in this session only");
    assert_eq!(card.marks, 2);
}
