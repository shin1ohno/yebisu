use super::*;
use p256::{SecretKey, ecdsa::SigningKey};
use std::sync::Arc;
use yebisu_bell_core::{
    card::{Draft, Kind, Reply},
    id::{EvidenceHash, PushId, QuestionId},
    notice::{AlertType, MAX_PAYLOAD, open_activity, open_alert},
    trust::PublicKey,
};

fn card() -> Card {
    let draft = Draft {
        question: QuestionId::from_bytes([3; 16]),
        host: HostId::from_bytes([1; 32]),
        host_name: "host".to_owned(),
        agent: "claude".to_owned(),
        place: "place".to_owned(),
        kind: Kind::Text,
        title: "title".to_owned(),
        body: "body".to_owned(),
        parts: Vec::new(),
        reply: Reply::Unlocked,
        evidence: EvidenceHash::from_bytes([0; 32]),
        asked_ms: 1_000,
        expires_ms: 5_000_000,
    };
    draft.finish().unwrap()
}

/// Opens what [`Notices`] makes, as a device does.
struct Phone {
    key: SecretKey,
    seal: PublicKey,
}

impl Phone {
    fn new() -> Self {
        let mut bytes = [0; 32];
        getrandom::fill(&mut bytes).unwrap();
        let signing = SigningKey::from_slice(&bytes).unwrap();
        let point = signing.verifying_key().to_sec1_point(false);
        Self {
            key: SecretKey::from_slice(&bytes).unwrap(),
            seal: PublicKey::from_point(point.as_bytes()).unwrap(),
        }
    }

    fn addressed(&self) -> Addressed<'_> {
        Addressed {
            seal: &self.seal,
            push: PushId::from_bytes([5; 16]),
            seq: 41,
            open: 2,
            now_ms: 2_000_000,
        }
    }
}

const HUB: Notices = Notices {
    hub: HostId::from_bytes([0xab; 32]),
};

#[test]
fn a_question_and_its_end_open_on_the_device() {
    let (phone, card) = (Phone::new(), card());
    let to = phone.addressed();
    let ask = HUB.ask(&to, &card, true).unwrap();
    let opened = open_alert(&phone.key, &ask.body).unwrap();
    assert_eq!(opened.kind, AlertType::Ask);
    assert_eq!(opened.card, Some(card.clone()));
    assert_eq!((opened.seq, opened.open, opened.push), (41, 2, to.push));
    assert_eq!(
        (ask.push_type, ask.priority),
        (PushType::Alert, Priority::Now)
    );
    assert_eq!((ask.id, ask.expires_s), (to.push, 5_000));

    let gone = HUB.gone(&to, &card, Closed::Answered).unwrap();
    let opened = open_alert(&phone.key, &gone.body).unwrap();
    assert_eq!(opened.kind, AlertType::Gone);
    assert_eq!(opened.result, Some(Closed::Answered));
    assert!(gone.collapse_id.is_some());
    assert_eq!(gone.collapse_id, ask.collapse_id);
    assert!(gone.expires_s > ask.expires_s);

    // Every push has randomness of its own.
    assert_ne!(HUB.ask(&to, &card, true).unwrap().body, ask.body);
    assert!(open_alert(&Phone::new().key, &ask.body).is_err());
}

/// The owner has removed the device. What takes the place of the question opens,
/// so the phone is silent about it, and says nothing.
#[test]
fn the_last_word_to_a_removed_device_is_empty() {
    let (phone, card) = (Phone::new(), card());
    let to = phone.addressed();
    let ask = HUB.ask(&to, &card, true).unwrap();
    // A question can wait at Apple for a week, and what replaces it has to, too.
    for (expires_ms, expires_s) in [(5_000_000, 2_000 + 86_400), (604_800_000, 604_800)] {
        let last = HUB.farewell(&to, card.question, expires_ms).unwrap();
        assert_eq!((last.id, last.expires_s), (to.push, expires_s));
        assert_eq!(last.collapse_id, ask.collapse_id);
        let opened = open_alert(&phone.key, &last.body).unwrap();
        assert_eq!(opened.kind, AlertType::Gone);
        assert_eq!((opened.card, opened.brief, opened.open), (None, None, 0));
        let body: serde_json::Value = serde_json::from_slice(&last.body).unwrap();
        assert!(body["aps"]["sound"].is_null());
    }
    let end = HUB
        .activity(&to, ActivityStep::End, &ActivityView::default(), true)
        .unwrap();
    let opened = open_activity(&phone.key, &end.body).unwrap();
    assert!(opened.card.is_none() && opened.brief.is_none() && opened.hosts.is_empty());
}

/// The same question for a device that was alerted for it before.
#[test]
fn a_question_that_comes_back_makes_no_noise() {
    let (phone, card) = (Phone::new(), card());
    let to = phone.addressed();
    let aps = |loud| {
        let push = HUB.ask(&to, &card, loud).unwrap();
        let opened = open_alert(&phone.key, &push.body).unwrap();
        assert_eq!(
            (opened.kind, opened.card),
            (AlertType::Ask, Some(card.clone()))
        );
        assert_eq!((push.priority, push.expires_s), (Priority::Now, 5_000));
        serde_json::from_slice::<serde_json::Value>(&push.body).unwrap()["aps"].take()
    };
    let (loud, silent) = (aps(true), aps(false));
    assert_eq!(loud["interruption-level"], "time-sensitive");
    assert_eq!(loud["sound"], "default");
    assert_eq!(silent["interruption-level"], "passive");
    assert!(silent.get("sound").is_none());
    assert_eq!(silent["alert"], loud["alert"]);
    assert_eq!(silent["mutable-content"], 1);
}

#[test]
fn only_the_start_of_an_activity_alerts() {
    let phone = Phone::new();
    let to = phone.addressed();
    let view = ActivityView {
        card: Some(Arc::new(card())),
        open: 1,
        ..ActivityView::default()
    };
    let table = [
        (ActivityStep::Start, true, "start", Priority::Now),
        (ActivityStep::Update, true, "update", Priority::Now),
        (
            ActivityStep::Update,
            false,
            "update",
            Priority::WhenConvenient,
        ),
        (ActivityStep::End, true, "end", Priority::Now),
    ];
    for (step, urgent, event, priority) in table {
        let push = HUB.activity(&to, step, &view, urgent).unwrap();
        assert_eq!(
            (push.push_type, push.priority),
            (PushType::LiveActivity, priority)
        );
        assert!(push.body.len() <= MAX_PAYLOAD);
        let body: serde_json::Value = serde_json::from_slice(&push.body).unwrap();
        assert_eq!(body["aps"]["event"], event);
        assert_eq!(body["aps"]["alert"].is_null(), step != ActivityStep::Start);
        assert!(body["aps"]["alert"]["sound"].is_null());
        assert_eq!(body["aps"]["content-state"]["seq"], 41);
        let opened = open_activity(&phone.key, &push.body).unwrap();
        assert_eq!(opened.card.as_ref(), view.card.as_deref());
    }
}

/// The update between two questions: one waits, and none can be pressed.
#[test]
fn an_update_without_its_question_opens_and_shows_none() {
    let phone = Phone::new();
    let view = ActivityView {
        open: 1,
        ..ActivityView::default()
    };
    let push = HUB
        .activity(&phone.addressed(), ActivityStep::Update, &view, true)
        .unwrap();
    assert_eq!(push.priority, Priority::Now);
    let opened = open_activity(&phone.key, &push.body).unwrap();
    assert_eq!((opened.card, opened.brief), (None, None));
}
