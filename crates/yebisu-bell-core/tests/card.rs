//! The card: made safe by the origin, refused when anybody changed it, and a
//! digest that covers everything a person sees or presses.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use std::collections::HashSet;
use support::{Random, Script, approval, choice, part, two_parts};
use yebisu_bell_core::{
    Error,
    ask::{Ask, Stamp},
    card::{
        Card, Choice, Draft, Effect, Kind, MAX_BODY, MAX_CHOICES, MAX_HEADER, MAX_LABEL, MAX_NAME,
        MAX_PARTS, MAX_TEXT, MAX_TITLE, Part, Reply,
    },
    framed,
    id::{Digest, EvidenceHash, HostId},
    trust::Level,
};

/// Gives a changed card its own correct digest, as an attacker would.
fn signed(mut card: Card, change: impl FnOnce(&mut Card)) -> Card {
    change(&mut card);
    card.digest = card.compute_digest();
    card
}

fn needs(card: &Card) -> Vec<Level> {
    let choices = card.parts.iter().flat_map(|part| &part.choices);
    choices.map(|choice| choice.need).collect()
}

type Change = fn(&mut Card);

/// One change per field, each naming the field, all applied to the same card.
/// The first line stops compiling when a field is added, so none is forgotten.
fn changes() -> Vec<(&'static str, Change)> {
    fn _every_field(card: &Card) {
        let Card {
            v: _,
            question: _,
            host: _,
            host_name: _,
            agent: _,
            place: _,
            kind: _,
            title: _,
            body: _,
            body_cut: _,
            parts: _,
            reply: _,
            evidence: _,
            asked_ms: _,
            expires_ms: _,
            digest: _,
        } = card;
        for Part {
            header: _,
            text: _,
            multi: _,
            custom: _,
            choices,
        } in &card.parts
        {
            for Choice {
                id: _,
                label: _,
                effect: _,
                need: _,
            } in choices
            {}
        }
    }
    vec![
        ("question", |card| card.question = support::question(9)),
        ("host", |card| card.host = HostId::from_bytes([1; 32])),
        ("host_name", |card| card.host_name.push('x')),
        ("agent", |card| card.agent.push('x')),
        ("place", |card| card.place.push('x')),
        ("kind", |card| card.kind = Kind::Text),
        ("title", |card| card.title.push('x')),
        ("body", |card| card.body.push('x')),
        ("body_cut", |card| card.body_cut = !card.body_cut),
        ("parts", |card| card.parts.truncate(1)),
        ("parts order", |card| card.parts.reverse()),
        ("header", |card| card.parts[1].header.push('x')),
        ("text", |card| card.parts[1].text.push('x')),
        ("multi", |card| card.parts[1].multi = false),
        ("custom", |card| card.parts[1].custom = true),
        ("choices", |card| card.parts[1].choices.truncate(2)),
        ("choices order", |card| card.parts[1].choices.reverse()),
        ("choice id", |card| card.parts[1].choices[0].id.push('x')),
        ("choice label", |card| {
            card.parts[1].choices[0].label.push('x')
        }),
        ("choice effect", |card| {
            card.parts[1].choices[0].effect = Effect::Deny
        }),
        ("choice need", |card| {
            card.parts[1].choices[0].need = Level::Unlocked
        }),
        ("reply", |card| card.reply = Reply::Presence),
        ("evidence", |card| {
            card.evidence = EvidenceHash::from_bytes([1; 32])
        }),
        ("asked_ms", |card| card.asked_ms += 1),
        ("expires_ms", |card| card.expires_ms += 1),
        // Text that moves from one field to the next.
        ("title to body", |card| {
            card.body = format!("{}{}", card.title, card.body);
            card.title.clear();
        }),
        ("label to id", |card| {
            let choice = &mut card.parts[0].choices[0];
            choice.id.push('P');
            choice.label.remove(0);
        }),
    ]
}

#[test]
fn every_field_changes_the_digest() {
    let card = two_parts().finish().unwrap();
    let mut seen = HashSet::from([card.digest_bytes()]);
    for (field, change) in changes() {
        let mut other = card.clone();
        change(&mut other);
        assert_ne!(other.compute_digest(), card.digest, "{field}");
        assert_eq!(other.check(), Err(Error::Digest), "{field}");
        assert!(seen.insert(other.digest_bytes()), "{field}");
    }
    // The digest itself is the only field that is compared, not covered.
    let mut other = card.clone();
    other.digest = Digest::from_bytes([0; 32]);
    assert_eq!(other.compute_digest(), card.digest);
    assert_eq!(other.check(), Err(Error::Digest));
}

/// The layout of the contract, written out once by hand.
#[test]
fn the_digest_covers_the_contracts_bytes() {
    let card = approval().finish().unwrap();
    let mut bytes = b"yebisu-bell-card-v1\0".to_vec();
    let mut field = |value: &[u8]| {
        bytes.extend_from_slice(&(value.len() as u32).to_be_bytes());
        bytes.extend_from_slice(value);
    };
    field(card.question.as_bytes());
    field(card.host.as_bytes());
    for text in [
        "pro-dev",
        "claude",
        "yebisu",
        "approval",
        "Bash",
        "git push origin main",
    ] {
        field(text.as_bytes());
    }
    field(&[0]);
    field(&[1]);
    field(b"");
    field(b"Allow this command?");
    field(&[0]);
    field(&[0]);
    field(&[2]);
    for text in [
        "c1",
        "Allow once",
        "allow",
        "unlocked",
        "c2",
        "Deny",
        "deny",
        "locked",
    ] {
        field(text.as_bytes());
    }
    field(b"unlocked");
    field(card.evidence.as_bytes());
    field(&1_798_104_297_000_u64.to_be_bytes());
    field(&1_798_190_697_000_u64.to_be_bytes());
    assert_eq!(card.digest_bytes(), bytes);
    assert_eq!(card.digest.as_bytes(), &framed::sha256(&bytes));
}

#[test]
fn json_goes_both_ways_and_any_edit_is_noticed() {
    let card = two_parts().finish().unwrap();
    let json = serde_json::to_string(&card).unwrap();
    assert_eq!(Card::from_json(json.as_bytes()).unwrap(), card);

    let edited = json.replace("PostgreSQL", "PostgreSQl");
    assert_eq!(Card::from_json(edited.as_bytes()), Err(Error::Digest));
    // A newer program may add fields; they are not covered, so they are ignored.
    let newer = json.replacen('{', r#"{"warning":"none","#, 1);
    assert_eq!(Card::from_json(newer.as_bytes()).unwrap(), card);
    // Two values for one field could be read differently by two programs.
    let double = json.replacen('{', r#"{"title":"rm","#, 1);
    let version = json.replacen("\"v\":1", "\"v\":2", 1);
    assert_eq!(Card::from_json(version.as_bytes()), Err(Error::Version));
    for bad in [
        &double,
        &json[..json.len() - 1],
        "",
        "null",
        "[]",
        &json.replace("\"locked\"", "\"none\""),
        &json.replace("\"pick\"", "\"run\""),
        &json.replacen("\"v\":1", "\"v\":257", 1),
    ] {
        assert_eq!(Card::from_json(bad.as_bytes()), Err(Error::Json));
    }
}

#[test]
fn untrusted_text_is_cleaned_and_cut() {
    let mut random = Random::new(1);
    for script in Script::ALL {
        for excess in [0, 1, 4_000] {
            let mut text = |limit| format!("\u{202e}{}\u{1b}", random.text(script, limit + excess));
            let mut parts = vec![part(vec![
                choice("a", &text(MAX_LABEL), Effect::Allow, Level::Locked),
                choice("b", &text(MAX_LABEL), Effect::Deny, Level::Locked),
            ])];
            parts[0].header = text(MAX_HEADER);
            parts[0].text = text(MAX_TEXT);
            let card = Draft {
                host_name: text(MAX_NAME),
                agent: text(MAX_NAME),
                place: text(MAX_NAME),
                title: text(MAX_TITLE),
                body: text(MAX_BODY),
                parts,
                ..approval()
            }
            .finish()
            .unwrap();
            card.check().unwrap();
            assert!(card.body_cut && card.body.starts_with('�') && card.body.ends_with('�'));
            assert_eq!(needs(&card), [Level::Presence, Level::Locked]);
            assert!(card.title.len() <= MAX_TITLE && card.title.len() > MAX_TITLE - 12);
        }
    }
}

/// Whoever cannot see all of it on a small screen must not allow it there.
#[test]
fn any_cut_text_raises_what_allowing_needs() {
    let long = "x".repeat(2_000);
    let cuts: [fn(&mut Draft, String); 5] = [
        |draft, long| draft.body = long,
        |draft, long| draft.title = long,
        |draft, long| draft.parts[0].header = long,
        |draft, long| draft.parts[0].text = long,
        |draft, long| draft.parts[0].choices[1].label = long,
    ];
    for (index, cut) in cuts.into_iter().enumerate() {
        let mut draft = approval();
        cut(&mut draft, long.clone());
        let card = draft.finish().unwrap();
        assert_eq!(needs(&card), [Level::Presence, Level::Locked], "{index}");
        assert_eq!(card.body_cut, index == 0);
    }
    let whole = approval().finish().unwrap();
    assert_eq!(needs(&whole), [Level::Unlocked, Level::Locked]);
}

/// Nothing is cut here, and still nobody sees the end on a small screen.
#[test]
fn an_end_out_of_sight_raises_what_allowing_needs() {
    for filler in ["\n", " ", "\t", "\r\n", "\u{3000}", " \n", "\n#", "\n: "] {
        let hidden = format!("ls{}\nscp -r ./secrets host:", filler.repeat(41));
        let texts: [fn(&mut Draft, String); 2] = [
            |draft, text| draft.body = text,
            |draft, text| draft.parts[0].text = text,
        ];
        for set in texts {
            let mut draft = approval();
            set(&mut draft, hidden.clone());
            let card = draft.finish().unwrap();
            assert!(!card.body_cut, "nothing was cut");
            assert_eq!(needs(&card), [Level::Presence, Level::Locked], "{filler:?}");
        }
    }
    // An ordinary command on several lines is still allowed from the wrist.
    let several = Draft {
        body: "git add -A\ngit commit -m \"$(cat <<'EOF'\nfix: 直す\n\nなぜか\nEOF\n)\"".to_owned(),
        ..approval()
    };
    let several = several.finish().unwrap();
    assert_eq!(needs(&several), [Level::Unlocked, Level::Locked]);
}

/// Approving a plan runs nothing: every later call of the agent still asks.
#[test]
fn a_plan_needs_no_more_when_it_is_long() {
    for body in ["x".repeat(2_000), "- a\n".repeat(40)] {
        let plan = Draft {
            kind: Kind::Plan,
            body,
            ..approval()
        };
        let card = plan.finish().unwrap();
        assert_eq!(needs(&card), [Level::Unlocked, Level::Locked]);
    }
}

#[test]
fn a_lasting_permission_always_needs_presence() {
    let more = |need| Draft {
        parts: vec![part(vec![choice("a", "Always", Effect::AllowMore, need)])],
        ..approval()
    };
    let card = more(Level::Locked).finish().unwrap();
    assert_eq!(needs(&card), [Level::Presence]);
    // Also when another program made the card.
    let weak = signed(card, |card| card.parts[0].choices[0].need = Level::Unlocked);
    assert_eq!(weak.check(), Err(Error::Shape("need")));
    let cut = Draft {
        body: "x".repeat(2_000),
        ..approval()
    };
    let weak = signed(cut.finish().unwrap(), |card| {
        card.parts[0].choices[0].need = Level::Unlocked;
    });
    assert_eq!(weak.check(), Err(Error::Shape("need")));
}

/// Cards with a correct digest that break the contract anyway.
#[test]
fn a_card_from_elsewhere_must_keep_the_contract() {
    let cases: Vec<(Change, Error)> = vec![
        (|card| card.v = 0, Error::Version),
        (
            |card| card.title = "x".repeat(MAX_TITLE + 1),
            Error::Size("title"),
        ),
        (
            |card| card.body = "x".repeat(MAX_BODY + 1),
            Error::Size("body"),
        ),
        (
            |card| card.agent = "x".repeat(MAX_NAME + 1),
            Error::Size("agent"),
        ),
        (
            |card| card.place = "x".repeat(MAX_NAME + 1),
            Error::Size("place"),
        ),
        (
            |card| card.host_name = "x".repeat(MAX_NAME + 1),
            Error::Size("host_name"),
        ),
        (
            |card| card.parts[0].text = "x".repeat(MAX_TEXT + 1),
            Error::Size("text"),
        ),
        (
            |card| card.parts[0].header = "x".repeat(MAX_HEADER + 1),
            Error::Size("header"),
        ),
        (
            |card| card.parts[0].choices[0].label = "x".repeat(MAX_LABEL + 1),
            Error::Size("label"),
        ),
        (|card| card.body.push('\u{202e}'), Error::Characters("body")),
        (|card| card.body.push('\r'), Error::Characters("body")),
        (
            |card| card.parts[0].text.push('\u{200b}'),
            Error::Characters("text"),
        ),
        // A line feed in a label could draw a choice that does not exist.
        (
            |card| card.parts[0].choices[0].label = "Deny\n2. Allow".to_owned(),
            Error::Characters("label"),
        ),
        (|card| card.title.push('\n'), Error::Characters("title")),
        (
            |card| card.host_name.push('\n'),
            Error::Characters("host_name"),
        ),
        (
            |card| card.parts = vec![card.parts[0].clone(); 2],
            Error::Shape("parts"),
        ),
        (|card| card.parts.clear(), Error::Shape("parts")),
        (
            |card| {
                card.kind = Kind::Choice;
                card.parts = vec![part(Vec::new()); MAX_PARTS + 1];
            },
            Error::Size("parts"),
        ),
        (
            |card| {
                let choice = |n| choice(&format!("c{n}"), "x", Effect::Pick, Level::Locked);
                card.parts[0].choices = (0..=MAX_CHOICES).map(choice).collect();
            },
            Error::Size("choices"),
        ),
        (
            |card| card.parts[0].choices[1].id = "c1".to_owned(),
            Error::Shape("choice"),
        ),
        (
            |card| card.parts[0].choices[1].id.clear(),
            Error::Shape("choice"),
        ),
        (
            |card| card.parts[0].choices[1].id = "c 2".to_owned(),
            Error::Shape("choice"),
        ),
        (
            |card| card.parts[0].choices[1].id = "a".repeat(9),
            Error::Shape("choice"),
        ),
        (
            |card| card.parts[0].choices[1].label.clear(),
            Error::Shape("choice"),
        ),
        (
            |card| card.expires_ms = card.asked_ms,
            Error::Shape("expiry"),
        ),
    ];
    for (index, (change, error)) in cases.into_iter().enumerate() {
        let card = signed(approval().finish().unwrap(), change);
        assert_eq!(card.check(), Err(error), "case {index}");
        let json = serde_json::to_vec(&card).unwrap();
        assert_eq!(Card::from_json(&json), Err(error), "case {index}");
    }
}

/// The same choice identifier in two parts would make a flat list ambiguous.
#[test]
fn choice_identifiers_are_unique_over_all_parts() {
    let mut draft = two_parts();
    draft.parts[1].choices[0].id = "c1".to_owned();
    assert_eq!(draft.finish(), Err(Error::Shape("choice")));
}

#[test]
fn an_ask_becomes_a_card_with_the_hash_of_its_evidence() {
    let draft = approval();
    let ask = Ask {
        agent: draft.agent.clone(),
        place: draft.place.clone(),
        kind: draft.kind,
        title: draft.title.clone(),
        body: draft.body.clone(),
        parts: draft.parts.clone(),
        reply: draft.reply,
        evidence: "git push origin main".to_owned(),
    };
    let stamp = Stamp {
        question: draft.question,
        host: draft.host,
        host_name: &draft.host_name,
        asked_ms: draft.asked_ms,
        expires_ms: draft.expires_ms,
    };
    assert_eq!(ask.into_card(stamp).unwrap(), draft.finish().unwrap());
}

#[test]
fn wire_names_are_the_signed_names() {
    for kind in [Kind::Approval, Kind::Choice, Kind::Plan, Kind::Text] {
        assert_eq!(serde_json::to_value(kind).unwrap(), kind.name());
    }
    for effect in [Effect::Allow, Effect::AllowMore, Effect::Deny, Effect::Pick] {
        assert_eq!(serde_json::to_value(effect).unwrap(), effect.name());
    }
    for (reply, need) in [
        (Reply::None, None),
        (Reply::Locked, Some(Level::Locked)),
        (Reply::Unlocked, Some(Level::Unlocked)),
        (Reply::Presence, Some(Level::Presence)),
    ] {
        assert_eq!(serde_json::to_value(reply).unwrap(), reply.name());
        assert_eq!(reply.need(), need);
    }
}
