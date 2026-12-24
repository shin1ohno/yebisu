//! The answer envelope: what is signed, what is refused, and what fits a card.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use std::collections::HashSet;
use support::{Device, Random, answer, approval, choice, part, request, two_parts};
use yebisu_bell_core::{
    Error,
    answer::{Answer, MAX_REPLY, Misfit, PartAnswer},
    card::{Card, Draft, Effect, Kind, Reply},
    framed,
    id::{DeviceId, Digest, HostId},
    trust::Level::{self, Locked, Presence, Unlocked},
};

fn phone() -> Device {
    Device::new("phone", true)
}

fn two() -> (Card, Answer) {
    let card = two_parts().finish().unwrap();
    let mut made = answer(&phone(), &card, Unlocked, &[&["c1"], &["d1", "d3"]]);
    made.answers[0] = own("MySQL");
    (card, made)
}

fn own(text: &str) -> PartAnswer {
    PartAnswer {
        choices: Vec::new(),
        text: Some(text.to_owned()),
    }
}

fn replying(card: &Card, level: Level, text: &str) -> Answer {
    Answer {
        reply: Some(text.to_owned()),
        ..answer(&phone(), card, level, &[])
    }
}

type Change = fn(&mut Answer);

/// One change per signed field. The first lines stop compiling when a field is
/// added, so none is forgotten.
fn changes() -> Vec<(&'static str, Change)> {
    fn _every_field(answer: &Answer) {
        let Answer {
            v: _,
            device: _,
            level: _,
            question: _,
            host: _,
            digest: _,
            answers,
            reply: _,
            request: _,
            sent_ms: _,
            surface: _,
            signature: _,
        } = answer;
        for PartAnswer {
            choices: _,
            text: _,
        } in answers
        {}
    }
    vec![
        ("device", |answer| {
            answer.device = DeviceId::from_bytes([1; 16])
        }),
        ("level", |answer| answer.level = Locked),
        ("question", |answer| answer.question = support::question(9)),
        ("host", |answer| answer.host = HostId::from_bytes([1; 32])),
        ("digest", |answer| {
            answer.digest = Digest::from_bytes([1; 32])
        }),
        ("answers", |answer| answer.answers.truncate(1)),
        ("answers order", |answer| answer.answers.reverse()),
        ("one choice more", |answer| {
            answer.answers[1].choices.push("d2".into())
        }),
        ("one choice less", |answer| {
            answer.answers[1].choices.truncate(1)
        }),
        ("other choice", |answer| {
            answer.answers[1].choices[0] = "d2".into()
        }),
        ("choices order", |answer| {
            answer.answers[1].choices.reverse()
        }),
        ("choices joined", |answer| {
            answer.answers[1].choices = vec!["d1d3".into()]
        }),
        ("text", |answer| {
            answer.answers[0].text = Some("MySQL 9".into())
        }),
        ("no text", |answer| answer.answers[0].text = None),
        ("empty text", |answer| {
            answer.answers[0].text = Some(String::new())
        }),
        ("text as choice", |answer| {
            answer.answers[0] = PartAnswer {
                choices: vec!["MySQL".into()],
                text: None,
            };
        }),
        ("reply", |answer| answer.reply = Some("ok".into())),
        ("empty reply", |answer| answer.reply = Some(String::new())),
        ("request", |answer| answer.request = request(9)),
        ("sent_ms", |answer| answer.sent_ms += 1),
        ("surface", |answer| answer.surface = "watch".into()),
    ]
}

#[test]
fn every_field_changes_the_signed_bytes() {
    let (_, original) = two();
    let original = phone().sign(original);
    original.verify(&phone().keys).unwrap();
    let mut seen = HashSet::from([original.signed_bytes()]);
    for (field, change) in changes() {
        let mut other = original.clone();
        change(&mut other);
        assert!(seen.insert(other.signed_bytes()), "{field}");
        assert_eq!(
            other.verify(&phone().keys),
            Err(Error::Signature),
            "{field}"
        );
    }
    // Neither the signature nor the version is signed: the label says "v1".
    let mut other = original.clone();
    other.signature.clear();
    assert_eq!(other.signed_bytes(), original.signed_bytes());
}

/// The layout of the contract, written out once by hand.
#[test]
fn the_signature_covers_the_contracts_bytes() {
    let (card, made) = two();
    let mut bytes = b"yebisu-bell-answer-v1\0".to_vec();
    let mut field = |value: &[u8]| {
        bytes.extend_from_slice(&(value.len() as u32).to_be_bytes());
        bytes.extend_from_slice(value);
    };
    field(card.host.as_bytes());
    field(made.device.as_bytes());
    field(b"unlocked");
    field(card.question.as_bytes());
    field(card.digest.as_bytes());
    field(&[2]);
    field(&[0]);
    field(&[1]);
    field(b"MySQL");
    field(&[2]);
    field(b"d1");
    field(b"d3");
    field(&[0]);
    field(b"");
    field(&[0]);
    field(b"");
    field(made.request.as_bytes());
    field(&1_798_104_301_000_u64.to_be_bytes());
    field(b"phone");
    assert_eq!(made.signed_bytes(), bytes);
}

/// The key of a lower level never proves a higher one, in either direction of
/// the lie: level changed after signing, or signed with the wrong key.
#[test]
fn a_level_is_proved_by_its_own_key() {
    let card = approval().finish().unwrap();
    let phone = phone();
    for level in [Locked, Unlocked, Presence] {
        let signed = phone.sign(answer(&phone, &card, level, &[&["c1"]]));
        signed.verify(&phone.keys).unwrap();
        for claimed in [Locked, Unlocked, Presence] {
            let mut other = signed.clone();
            other.level = claimed;
            assert_eq!(other.verify(&phone.keys).is_ok(), claimed == level);
        }
    }
    let mut lie = answer(&phone, &card, Presence, &[&["c1"]]);
    lie.signature = yebisu_bell_core::trust::sign(&phone.everyday, &lie.signed_bytes());
    assert_eq!(lie.verify(&phone.keys), Err(Error::Signature));
    let watch = Device::new("watch", false);
    let made = watch.sign(answer(&watch, &card, Presence, &[&["c1"]]));
    assert_eq!(made.verify(&watch.keys), Err(Error::Signature));
}

/// ECDSA lets anybody turn a signature into a second valid one. That must not
/// make a second press: the desk compares the signed bytes, not the signature.
#[test]
fn a_second_form_of_the_signature_is_the_same_press() {
    use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
    use yebisu_bell_core::desk::{Decision, Desk, HandOver, Outcome};

    let phone = phone();
    let card = approval().finish().unwrap();
    let signed = phone.sign(answer(&phone, &card, Unlocked, &[&["c1"]]));
    let bytes = URL_SAFE_NO_PAD.decode(&signed.signature).unwrap();
    let signature = p256::ecdsa::Signature::from_slice(&bytes).unwrap();
    let (r, s) = signature.split_scalars();
    let twin = p256::ecdsa::Signature::from_scalars(r.to_bytes(), (-*s).to_bytes()).unwrap();
    let mut other = signed.clone();
    other.signature = URL_SAFE_NO_PAD.encode(twin.to_bytes());
    assert_ne!(other.signature, signed.signature);
    other.verify(&phone.keys).unwrap();

    let mut desk = Desk::new();
    desk.open(card.clone(), 10).unwrap();
    assert!(matches!(
        desk.decide(&signed, Some(&phone.keys), 0),
        Decision::Commit(_)
    ));
    desk.settle(&card.question, HandOver::Applied);
    assert_eq!(
        desk.decide(&other, Some(&phone.keys), 0),
        Decision::Final(Outcome::Applied)
    );
}

#[test]
fn shapes_outside_the_contract_are_refused() {
    let cases: Vec<(Change, Error)> = vec![
        (|answer| answer.v = 0, Error::Version),
        (|answer| answer.v = 2, Error::Version),
        (|answer| answer.answers.clear(), Error::Shape("answer")),
        (
            |answer| answer.reply = Some("ok".into()),
            Error::Shape("answer"),
        ),
        (
            |answer| answer.answers = vec![PartAnswer::default(); 5],
            Error::Size("answers"),
        ),
        (
            |answer| answer.answers[1].choices = vec!["d1".into(); 9],
            Error::Size("choices"),
        ),
        (
            |answer| answer.answers[0] = own(&"x".repeat(MAX_REPLY + 1)),
            Error::Size("reply"),
        ),
        (|answer| answer.answers[0] = own(""), Error::Size("reply")),
        (
            |answer| answer.answers[0] = own(" \n\u{3000}"),
            Error::Size("reply"),
        ),
        (|answer| answer.surface.clear(), Error::Shape("surface")),
        (
            |answer| answer.surface = "a".repeat(17),
            Error::Shape("surface"),
        ),
        (
            |answer| answer.surface = "Phone".into(),
            Error::Shape("surface"),
        ),
    ];
    for (index, (change, error)) in cases.into_iter().enumerate() {
        let (_, mut made) = two();
        made.check().unwrap();
        change(&mut made);
        assert_eq!(made.check(), Err(error), "case {index}");
        let json = serde_json::to_vec(&made).unwrap();
        assert_eq!(Answer::from_json(&json), Err(error), "case {index}");
    }
}

/// Free text ends up at an agent, perhaps in a terminal: no control sequence,
/// no carriage return that would press Enter early, nothing invisible.
#[test]
fn written_text_carries_no_control() {
    let card = approval().finish().unwrap();
    for text in [
        "はい、進めて。",
        "one\ntwo",
        "が (decomposed: か\u{3099})",
        &"x".repeat(MAX_REPLY),
    ] {
        replying(&card, Unlocked, text).check().unwrap();
    }
    for hidden in [
        '\r', '\t', '\0', '\u{1b}', '\u{7f}', '\u{9b}', '\u{202e}', '\u{200b}', '\u{feff}',
    ] {
        assert_eq!(
            replying(&card, Unlocked, &format!("yes{hidden}")).check(),
            Err(Error::Characters("reply")),
            "{hidden:?}"
        );
    }
}

#[test]
fn json_is_read_strictly_where_it_matters() {
    let (_, made) = two();
    let made = phone().sign(made);
    let json = serde_json::to_string(&made).unwrap();
    assert_eq!(Answer::from_json(json.as_bytes()).unwrap(), made);
    let newer = json.replacen('{', r#"{"note":1,"#, 1);
    assert_eq!(Answer::from_json(newer.as_bytes()).unwrap(), made);
    for bad in [
        json.replacen('{', r#"{"level":"presence","#, 1),
        json.replace("\"unlocked\"", "\"Unlocked\""),
        json.replace("1798104301000", "-1"),
        json.replace("1798104301000", "1798104301000.5"),
        json.replace("1798104301000", "18446744073709551616"),
        json[1..].to_owned(),
        String::new(),
    ] {
        assert_eq!(Answer::from_json(bad.as_bytes()), Err(Error::Json), "{bad}");
    }
    // A choice alone needs no `text`, a reply no `answers`.
    let short = json
        .replace(r#","text":null"#, "")
        .replace(r#""reply":null,"#, "");
    assert_ne!(short, json);
    assert_eq!(Answer::from_json(short.as_bytes()).unwrap(), made);
}

#[test]
fn an_answer_fits_only_the_card_it_was_made_for() {
    let (card, made) = two();
    assert_eq!(made.fits(&card), Ok(()));
    for change in [
        |card: &mut Card| card.question = support::question(9),
        |card: &mut Card| card.host = HostId::from_bytes([1; 32]),
        |card: &mut Card| card.digest = Digest::from_bytes([1; 32]),
    ] {
        let mut other = card.clone();
        change(&mut other);
        assert_eq!(made.fits(&other), Err(Misfit::Changed));
    }
}

/// The least level that each choice of each part takes, tried at every level.
#[test]
fn every_choice_needs_its_level() {
    let card = Draft {
        kind: Kind::Choice,
        parts: vec![part(vec![
            choice("l", "x", Effect::Pick, Locked),
            choice("u", "x", Effect::Pick, Unlocked),
            choice("p", "x", Effect::Pick, Presence),
        ])],
        reply: Reply::Presence,
        ..approval()
    };
    let card = card.finish().unwrap();
    for level in [Locked, Unlocked, Presence] {
        for (id, need) in [("l", Locked), ("u", Unlocked), ("p", Presence)] {
            let made = answer(&phone(), &card, level, &[&[id]]);
            let expected = if level >= need {
                Ok(())
            } else {
                Err(Misfit::NeedsMoreTrust)
            };
            assert_eq!(made.fits(&card), expected, "{level:?} {id}");
        }
        assert_eq!(
            replying(&card, level, "ok").fits(&card).is_ok(),
            level == Presence
        );
    }
}

/// With several choices, the strictest one counts.
#[test]
fn one_strict_choice_makes_the_whole_answer_strict() {
    let mut parts = vec![part(vec![
        choice("l", "x", Effect::Pick, Locked),
        choice("p", "x", Effect::Pick, Presence),
    ])];
    parts[0].multi = true;
    let card = Draft {
        kind: Kind::Choice,
        parts,
        ..approval()
    };
    let card = card.finish().unwrap();
    let fits = |level, picks: &[&str]| answer(&phone(), &card, level, &[picks]).fits(&card);
    assert_eq!(fits(Unlocked, &["l"]), Ok(()));
    assert_eq!(fits(Unlocked, &["l", "p"]), Err(Misfit::NeedsMoreTrust));
    assert_eq!(fits(Presence, &["p", "l"]), Ok(()));
}

/// Own words are free text, so they need what free text needs, and never less
/// than an unlocked device even where the question takes no reply as a whole.
#[test]
fn own_words_need_an_unlocked_device_at_least() {
    for (reply, need) in [
        (Reply::None, Unlocked),
        (Reply::Locked, Unlocked),
        (Reply::Unlocked, Unlocked),
        (Reply::Presence, Presence),
    ] {
        let card = Draft {
            reply,
            ..two_parts()
        }
        .finish()
        .unwrap();
        for level in [Locked, Unlocked, Presence] {
            let mut made = answer(&phone(), &card, level, &[&[], &["d1"]]);
            made.answers[0] = own("MySQL");
            assert_eq!(
                made.fits(&card).is_ok(),
                level >= need,
                "{reply:?} {level:?}"
            );
        }
    }
}

/// Random answers against a small second description of "fits".
#[test]
fn random_picks_agree_with_a_simple_rule() {
    let card = two_parts().finish().unwrap();
    let mut random = Random::new(5);
    let phone = phone();
    let mut fitting = 0;
    for _ in 0..5_000 {
        let mut made = answer(&phone, &card, Unlocked, &[]);
        let parts = if random.chance(80) {
            2
        } else {
            random.below(5)
        };
        for part in 0..parts {
            let own: &[&str] = if part == 0 {
                &["c1", "c2"]
            } else {
                &["d1", "d2", "d3"]
            };
            let any = ["c1", "c2", "d1", "d2", "d3", "x", ""];
            let choices = (0..random.below(4)).map(|_| {
                let ids = if random.chance(80) { own } else { &any };
                (*random.pick(ids)).to_owned()
            });
            let choices = choices.collect();
            let text = random.chance(20).then(|| "x".to_owned());
            made.answers.push(PartAnswer { choices, text });
        }
        let one = |answer: &PartAnswer| match (&answer.choices[..], &answer.text) {
            ([id], None) => id == "c1" || id == "c2",
            ([], Some(_)) => true,
            _ => false,
        };
        let several = |answer: &PartAnswer| {
            let distinct: HashSet<_> = answer.choices.iter().collect();
            !answer.choices.is_empty()
                && answer.text.is_none()
                && distinct.len() == answer.choices.len()
                && distinct
                    .iter()
                    .all(|id| ["d1", "d2", "d3"].contains(&id.as_str()))
        };
        let expected =
            matches!(&made.answers[..], [first, second] if one(first) && several(second));
        assert_eq!(made.fits(&card).is_ok(), expected, "{:?}", made.answers);
        fitting += usize::from(expected);
    }
    assert!((100..4_000).contains(&fitting), "{fitting}");
}

#[test]
fn a_question_without_answers_takes_none() {
    let card = Draft {
        parts: vec![part(Vec::new())],
        reply: Reply::None,
        ..approval()
    };
    let card = card.finish().unwrap();
    for made in [
        replying(&card, Presence, "yes"),
        answer(&phone(), &card, Presence, &[&["c1"]]),
        answer(&phone(), &card, Presence, &[&[]]),
    ] {
        assert_eq!(made.fits(&card), Err(Misfit::NotOffered));
    }
    let text = Draft {
        kind: Kind::Text,
        parts: Vec::new(),
        ..approval()
    };
    let text = text.finish().unwrap();
    assert_eq!(replying(&text, Unlocked, "続けて").fits(&text), Ok(()));
    let made = answer(&phone(), &text, Presence, &[&["c1"]]);
    assert_eq!(made.fits(&text), Err(Misfit::NotOffered));
}

/// The label keeps one kind of signature from standing for another.
#[test]
fn labels_and_lengths_separate_everything() {
    let labels = [
        framed::CARD,
        framed::ANSWER,
        framed::RECEIPT,
        framed::SESSION,
        framed::LINK,
    ];
    let mut seen = HashSet::new();
    for label in labels {
        for fields in [
            &["", ""][..],
            &[""],
            &[],
            &["ab", "c"],
            &["a", "bc"],
            &["abc"],
        ] {
            let framed = fields
                .iter()
                .fold(framed::Framed::new(label), |framed, field| {
                    framed.text(field)
                });
            assert!(seen.insert(framed.finish()));
        }
    }
}
