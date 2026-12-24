//! Pushes: what Apple and what the device reads, for each kind. Sizes are in
//! `notice_limits.rs`.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use serde_json::{Value, json};
use support::{
    approval, host,
    push::{NOW_MS, PUSH, Phone, activity, alert, hosts},
    question, secret, two_parts,
};
use yebisu_bell_core::{
    Error,
    card::{Draft, MAX_BODY, MAX_NAME},
    desk::Closed,
    fleet::AgentState,
    framed,
    notice::{
        self, Alert, AlertType, MAX_PAYLOAD, Push, PushType, View, open_activity, open_alert,
    },
    seal::OVERHEAD,
};

/// The payload with its sealed text and push number blanked.
fn frame(push: &Push, sealed: &str) -> Value {
    let mut body: Value = serde_json::from_slice(&push.body).unwrap();
    let text = body.pointer_mut(sealed).unwrap();
    assert!(text.as_str().unwrap().len() > OVERHEAD);
    *text = json!("");
    body
}

#[test]
fn a_question_travels_whole() {
    let phone = Phone::new();
    let card = approval().finish().unwrap();
    let push = notice::ask(&phone.to(17), &card, 2, NOW_MS).unwrap();
    assert_eq!(push.push_type, PushType::Alert);
    assert_eq!(push.push_type.header(), "alert");
    assert_eq!((push.priority, push.topic_suffix), (10, ""));
    assert_eq!(push.expiration_s, Some(1_798_190_697));
    assert_eq!(
        frame(&push, "/sealed"),
        json!({
            "aps": {
                "alert": { "title": "yebisu", "body": "エージェントが待っています" },
                "mutable-content": 1,
                "thread-id": "yebisu",
                "interruption-level": "time-sensitive",
                "sound": "default"
            },
            "push": "abababababababababababababababab",
            "sealed": ""
        })
    );
    assert_eq!(
        alert(&push),
        Alert {
            v: 1,
            push: PUSH,
            seq: 17,
            kind: AlertType::Ask,
            card: Some(card.clone()),
            brief: None,
            question: card.question,
            result: None,
            open: 2,
            now_ms: NOW_MS,
        }
    );
}

#[test]
fn the_end_of_a_question_replaces_its_notice_quietly() {
    let phone = Phone::new();
    let card = approval().finish().unwrap();
    let asked = notice::ask(&phone.to(1), &card, 1, NOW_MS).unwrap();
    let end = |about| {
        notice::gone(
            &phone.to(2),
            card.question,
            Closed::Answered,
            about,
            0,
            NOW_MS,
        )
        .unwrap()
    };
    let push = end(Some(&card));
    assert_eq!(push.collapse_id, asked.collapse_id);
    assert_eq!((push.push_type, push.priority), (PushType::Alert, 10));
    // Longer than this question, which may have ended by its own expiry.
    assert_eq!(push.expiration_s, Some(1_798_104_297 + 86_400));
    let aps = &frame(&push, "/sealed")["aps"];
    assert_eq!(aps["interruption-level"], "passive");
    assert_eq!(aps.get("sound"), None);

    let opened = alert(&push);
    assert_eq!((opened.kind, opened.seq), (AlertType::Gone, 2));
    assert_eq!(opened.result, Some(Closed::Answered));
    assert_eq!(opened.card, None, "nothing to answer any more");
    let brief = opened.brief.unwrap();
    assert_eq!(
        (&brief.title[..], &brief.body[..]),
        ("Bash", "Allow this command?\ngit push origin main")
    );

    let unknown = alert(&end(None));
    assert_eq!((unknown.brief, unknown.question), (None, card.question));
    let other = Draft {
        question: question(2),
        ..approval()
    };
    let other = other.finish().unwrap();
    let mixed = notice::gone(
        &phone.to(2),
        card.question,
        Closed::Expired,
        Some(&other),
        0,
        NOW_MS,
    );
    assert_eq!(mixed, Err(Error::Shape("notice")));
}

#[test]
fn a_collapse_id_is_the_contracts() {
    use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
    let mut bytes = b"yebisu-bell-card-v1\0\0\0\0\x10".to_vec();
    bytes.extend_from_slice(&[1; 16]);
    let expected = &URL_SAFE_NO_PAD.encode(framed::sha256(&bytes))[..32];
    assert_eq!(notice::collapse_id(&question(1)), expected);
    assert_ne!(notice::collapse_id(&question(2)), expected);
}

#[test]
fn a_live_activity_shows_the_fleet() {
    let phone = Phone::new();
    let card = approval().finish().unwrap();
    let hosts = hosts(
        2,
        "pro-dev",
        &[AgentState::Working, AgentState::Finished, AgentState::Idle],
    );
    let view = View {
        card: Some(&card),
        hosts: &hosts,
        now_ms: NOW_MS,
    };
    let state = json!({"seq": 41, "waiting": 1, "working": 2, "finished": 2, "sealed": ""});
    let update = notice::activity_update(&phone.to(41), &view, true).unwrap();
    assert_eq!(update.push_type.header(), "liveactivity");
    assert_eq!(update.topic_suffix, ".push-type.liveactivity");
    assert_eq!((update.priority, &update.collapse_id), (10, &None));
    assert_eq!(update.expiration_s, Some(1_798_105_197));
    assert_eq!(
        frame(&update, "/aps/content-state/sealed"),
        json!({"aps": {
            "timestamp": 1_798_104_297,
            "event": "update",
            "content-state": state,
            "stale-date": 1_798_105_197,
            "relevance-score": 100
        }})
    );
    let shown = activity(&update);
    assert_eq!(shown.card.as_ref(), Some(&card));
    assert_eq!((shown.hosts.len(), shown.more_hosts), (2, 0));
    assert_eq!(shown.hosts[0].name, "pro-dev");
    assert_eq!((shown.hosts[0].working, shown.hosts[0].finished), (1, 1));
    assert!(shown.hosts[0].reachable && !shown.hosts[1].reachable);

    let start = notice::activity_start(&phone.to(41), &host(), &view).unwrap();
    assert_eq!(start.priority, 10);
    assert_eq!(
        frame(&start, "/aps/content-state/sealed"),
        json!({"aps": {
            "timestamp": 1_798_104_297,
            "event": "start",
            "attributes-type": "FleetAttributes",
            "attributes": {"hub": &host().to_string()[..8]},
            "content-state": state,
            "stale-date": 1_798_105_197,
            "relevance-score": 100,
            "input-push-token": 1,
            "alert": {"title": "yebisu", "body": "エージェントが待っています"}
        }})
    );
    let end = notice::activity_end(&phone.to(41), &View { card: None, ..view }, 5).unwrap();
    assert_eq!(
        frame(&end, "/aps/content-state/sealed"),
        json!({"aps": {
            "timestamp": 1_798_104_297,
            "event": "end",
            "content-state":
                {"seq": 41, "waiting": 0, "working": 2, "finished": 2, "sealed": ""},
            "dismissal-date": 5
        }})
    );
    let calm = View { card: None, ..view };
    let update = notice::activity_update(&phone.to(41), &calm, false).unwrap();
    assert_eq!(update.priority, 5);
    assert_eq!(activity(&update).card, None);
    // The system announces a start, so there must be a question to announce.
    assert_eq!(
        notice::activity_start(&phone.to(41), &host(), &calm),
        Err(Error::Shape("activity"))
    );
}

/// Apple sees the cover, the push's number and counts, and nothing else.
#[test]
fn nothing_of_the_question_is_readable() {
    let phone = Phone::new();
    let card = two_parts().finish().unwrap();
    let fleet = hosts(2, "pro-dev", &[AgentState::Waiting]);
    let view = View {
        card: Some(&card),
        hosts: &fleet,
        now_ms: NOW_MS,
    };
    let to = phone.to(1);
    for push in [
        notice::ask(&to, &card, 1, NOW_MS),
        notice::gone(&to, card.question, Closed::Answered, Some(&card), 0, NOW_MS),
        notice::activity_start(&to, &host(), &view),
        notice::activity_update(&to, &view, true),
    ]
    .map(Result::unwrap)
    {
        let text = String::from_utf8(push.body).unwrap();
        for secret in [
            "PostgreSQL",
            "保存先",
            "質問",
            "claude",
            "pro-dev",
            "answered",
            &card.question.to_string(),
            &card.digest.to_string(),
            &card.host.to_string()[..12],
        ] {
            assert!(!text.contains(secret), "{secret} in {text}");
            let id = push.collapse_id.as_deref().unwrap_or_default();
            assert!(!id.contains(secret));
        }
    }
}

/// A host names itself, so its name can be as hostile as an agent's text.
#[test]
fn host_names_are_cleaned() {
    let phone = Phone::new();
    let name = format!("\u{202e}evil\nname {}", "x".repeat(200));
    let fleet = hosts(1, &name, &[]);
    let view = View {
        card: None,
        hosts: &fleet,
        now_ms: 0,
    };
    let push = notice::activity_update(&phone.to(1), &view, false).unwrap();
    let shown = &activity(&push).hosts[0].name;
    assert!(shown.starts_with("�evil name x") && shown.len() <= MAX_NAME);
}

/// What a device refuses even though the seal opens.
#[test]
fn a_plaintext_must_make_sense() {
    let card = approval().finish().unwrap();
    let phone = Phone::new();
    let ask = alert(&notice::ask(&phone.to(1), &card, 1, NOW_MS).unwrap());
    let gone = notice::gone(
        &phone.to(1),
        card.question,
        Closed::Expired,
        Some(&card),
        0,
        0,
    );
    let gone = alert(&gone.unwrap());
    let cases: Vec<(Alert, Error)> = vec![
        (
            Alert {
                v: 2,
                ..ask.clone()
            },
            Error::Version,
        ),
        (
            Alert {
                card: None,
                ..ask.clone()
            },
            Error::Shape("alert"),
        ),
        (
            Alert {
                brief: gone.brief.clone(),
                ..ask.clone()
            },
            Error::Shape("alert"),
        ),
        (
            Alert {
                result: Some(Closed::Expired),
                ..ask.clone()
            },
            Error::Shape("alert"),
        ),
        (
            Alert {
                question: question(2),
                ..ask.clone()
            },
            Error::Shape("alert"),
        ),
        // A closed question must not bring a card that could be answered.
        (
            Alert {
                card: ask.card.clone(),
                ..gone.clone()
            },
            Error::Shape("alert"),
        ),
        (
            Alert {
                result: None,
                ..gone.clone()
            },
            Error::Shape("alert"),
        ),
    ];
    for (index, (alert, error)) in cases.into_iter().enumerate() {
        let json = serde_json::to_vec(&alert).unwrap();
        assert_eq!(Alert::from_json(&json), Err(error), "case {index}");
    }
    let mut edited = ask;
    if let Some(card) = &mut edited.card {
        card.title = "ls".to_owned();
    }
    assert_eq!(edited.check(), Err(Error::Digest));
    let mut long = gone;
    if let Some(brief) = &mut long.brief {
        brief.body = "x".repeat(MAX_BODY + 1);
    }
    assert_eq!(long.check(), Err(Error::Size("body")));
}

#[test]
fn a_push_opens_only_as_what_it_is() {
    let phone = Phone::new();
    let card = approval().finish().unwrap();
    let push = notice::ask(&phone.to(1), &card, 1, NOW_MS).unwrap();
    assert_eq!(open_alert(&secret("other"), &push.body), Err(Error::Open));
    assert_eq!(open_activity(&secret("seal"), &push.body), Err(Error::Json));
    // The readable number must be the sealed one, or a receipt could name another.
    let text = String::from_utf8(push.body.clone()).unwrap();
    let swapped = text.replace("abab", "abac");
    assert_eq!(
        open_alert(&secret("seal"), swapped.as_bytes()),
        Err(Error::Shape("alert"))
    );
    // The seal of an alert, moved into an activity.
    let body: Value = serde_json::from_str(&text).unwrap();
    let moved = json!({"aps": {"content-state": {"sealed": body["sealed"]}}});
    assert_eq!(
        open_activity(&secret("seal"), moved.to_string().as_bytes()),
        Err(Error::Open)
    );
    let mut long = push.body;
    long.resize(MAX_PAYLOAD + 1, b' ');
    assert_eq!(open_alert(&secret("seal"), &long), Err(Error::Size("push")));
}
