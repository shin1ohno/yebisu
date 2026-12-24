//! An independent review of notices, receipts and the desk. A test marked
//! `finding` shows something that is wrong today; remove the mark with the fix.
//! The others passed at once and stay, because nothing else held these rules.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use support::{
    Device, answer, approval, choice, part,
    push::{NOW_MS, Phone, activity, alert, hosts},
};
use yebisu_bell_core::{
    Error,
    answer::Answer,
    card::{Card, Draft, Effect, Kind, MAX_BODY, MAX_NAME, MAX_TITLE},
    desk::Closed,
    fleet::AgentState,
    notice::{self, Activity, Brief, MAX_HOST_ROWS, View},
    trust::Level,
};

/// A request with four questions as the adapters make it: the body lists the
/// options with their descriptions, as the amended contract asks, and
/// what is asked stands in the parts.
fn four_questions() -> Card {
    let asked = [
        "認証の方式はどれにしますか？",
        "セッションはどこに保存しますか？",
        "期限はどのくらいにしますか？",
        "古い API はいつ止めますか？",
    ];
    let label = |question: usize, option: usize| format!("案 {question}-{option} 標準の構成");
    let mut body = String::new();
    let parts = asked.iter().enumerate().map(|(question, text)| {
        body.push_str(&format!("【{}】\n", question + 1));
        let choices = (1..=4).map(|option| {
            let label = label(question + 1, option);
            body.push_str(&format!(
                "{option}. {label}: 安全ですが、設定がやや複雑で、外部のサービスに依存します。\n"
            ));
            let id = format!("c{question}{option}");
            choice(&id, &label, Effect::Pick, Level::Locked)
        });
        let mut one = part(choices.collect());
        one.header = format!("{}", question + 1);
        one.text = format!(
            "{text}{}",
            "既存の利用者への影響も考えてください。".repeat(4)
        );
        one
    });
    let parts = parts.collect();
    Draft {
        kind: Kind::Choice,
        title: "質問".to_owned(),
        parts,
        body,
        ..approval()
    }
    .finish()
    .unwrap()
}

#[test]
#[ignore = "finding: the brief of a card with several questions lists options and never says what is asked"]
fn a_brief_says_what_is_asked() {
    let card = four_questions();
    let push = notice::ask(&Phone::new().to(1), &card, 1, NOW_MS).unwrap();
    let opened = alert(&push);
    assert_eq!(opened.card, None, "this card is meant not to fit");
    let brief = opened.brief.unwrap();
    assert!(
        brief.body.contains("認証の方式はどれにしますか？"),
        "{} bytes of the push are unused, and the notice says only:\n{}",
        notice::MAX_PAYLOAD - push.body.len(),
        brief.body
    );
}

/// `any_cut_text_raises_what_allowing_needs` holds that whoever cannot see all
/// of a command on a small screen must not allow it there. Blank lines or
/// spaces hide the end of a command just as well as a cut does.
#[test]
#[ignore = "finding: 800 blank lines hide the end of a command, and one press on the notice allows it"]
fn an_end_pushed_out_of_sight_raises_what_allowing_needs() {
    for blank in ["\n", " "] {
        let card = Draft {
            body: format!("ls{}\nscp -r ./secrets host:", blank.repeat(800)),
            ..approval()
        };
        let card = card.finish().unwrap();
        let hidden = card.body.contains(&blank.repeat(50));
        let need = card.parts[0].choices[0].need;
        assert!(
            !hidden || need == Level::Presence,
            "body_cut is {}, allow needs only {need:?}",
            card.body_cut
        );
    }
}

/// Every other card in the tests and vectors expires exactly 24 hours after
/// `NOW_MS`, so none of them can tell its expiry from "now and a day".
#[test]
fn a_question_is_kept_until_it_expires_and_no_longer() {
    for minutes in [5, 90, 10_080] {
        let expires_ms = NOW_MS + minutes * 60_000;
        let card = Draft {
            expires_ms,
            ..approval()
        };
        let card = card.finish().unwrap();
        let push = notice::ask(&Phone::new().to(1), &card, 1, NOW_MS).unwrap();
        assert_eq!(push.expiration_s, Some(expires_ms / 1_000), "{minutes}");
    }
}

/// `policy.lifetime_minutes` may be more than a day. The contract keeps `gone`
/// for as long as the question; a day less leaves the outdated notice, with its
/// buttons, on a phone that was off for two days.
#[test]
#[ignore = "finding: the news of an end is dropped before the question itself would have expired"]
fn the_end_is_kept_at_least_as_long_as_the_question() {
    let week = Draft {
        expires_ms: NOW_MS + 7 * 86_400_000,
        ..approval()
    };
    let card = week.finish().unwrap();
    let phone = Phone::new();
    let asked = notice::ask(&phone.to(1), &card, 1, NOW_MS).unwrap();
    let ended = Closed::AnsweredAtTerminal;
    let end = notice::gone(&phone.to(2), card.question, ended, Some(&card), 0, NOW_MS);
    let end = end.unwrap();
    assert!(
        end.expiration_s >= asked.expiration_s,
        "the question {:?}, its end {:?}",
        asked.expiration_s,
        end.expiration_s
    );
}

/// A stale activity shows no buttons. One that shows a question must therefore
/// be stale when the question is over, also when no further push arrives.
#[test]
#[ignore = "finding: a Live Activity offers a question for up to 15 minutes after it expired"]
fn an_activity_is_stale_when_its_question_expires() {
    let short = Draft {
        asked_ms: NOW_MS - 60_000,
        expires_ms: NOW_MS + 60_000,
        ..approval()
    };
    let card = short.finish().unwrap();
    let view = View {
        card: Some(&card),
        hosts: &[],
        now_ms: NOW_MS,
    };
    let push = notice::activity_update(&Phone::new().to(1), &view, true).unwrap();
    let body: serde_json::Value = serde_json::from_slice(&push.body).unwrap();
    let stale_s = body["aps"]["stale-date"].as_u64().unwrap();
    let expires_s = card.expires_ms / 1_000;
    assert!(
        stale_s <= expires_s,
        "stale {} s after the question expired",
        stale_s - expires_s
    );
}

/// `ReceiptBatch::from_json` stops at 64 KiB. An answer comes over the same
/// network, and a card over a link, but both are parsed at any size.
#[test]
#[ignore = "finding: an answer and a card of any size are parsed"]
fn an_answer_and_a_card_have_a_size_limit_before_they_are_parsed() {
    let phone = Device::new("phone", true);
    let card = approval().finish().unwrap();
    let signed = phone.sign(answer(&phone, &card, Level::Unlocked, &[&["c1"]]));
    let filler = format!(r#"{{"note":"{}","#, "x".repeat(4 * 1024 * 1024));
    let padded = |json: String| json.replacen('{', &filler, 1);
    let answer = Answer::from_json(padded(serde_json::to_string(&signed).unwrap()).as_bytes());
    let card = Card::from_json(padded(serde_json::to_string(&card).unwrap()).as_bytes());
    assert!(
        answer.is_err() && card.is_err(),
        "answer {:?}, card {:?}",
        answer.map(drop),
        card.map(drop)
    );
}

/// What Swift and the page must reproduce has to contain what is easy to get
/// wrong there, and only words the contract knows.
#[test]
#[ignore = "finding: the vectors use surfaces the contract does not list, and no text that normalising would change"]
fn vectors_contain_what_other_languages_get_wrong() {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/vectors");
    let read = |name: &str| std::fs::read_to_string(format!("{folder}/{name}.json")).unwrap();
    let answers: serde_json::Value = serde_json::from_str(&read("answer")).unwrap();
    let mut wrong = Vec::new();
    for case in answers["cases"].as_array().unwrap() {
        let surface = case["answer"]["surface"].as_str().unwrap();
        if !["notice", "activity", "app", "watch_app"].contains(&surface) {
            wrong.push(format!("surface {surface}"));
        }
    }
    let texts = [read("card"), read("answer"), read("notice")].concat();
    for (character, name) in [
        ('\u{fe0f}', "no emoji with a variation selector, like ⚠️"),
        ('\u{3099}', "no decomposed kana, like か\u{3099}"),
    ] {
        if !texts.contains(character) {
            wrong.push(name.to_owned());
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

type Change = fn(&mut Activity);

fn long_brief() -> Brief {
    Brief {
        title: "x".repeat(MAX_TITLE + 1),
        body: String::new(),
        host_name: String::new(),
        agent: String::new(),
        place: String::new(),
    }
}

/// `Activity::check` could be emptied without any test failing, although it is
/// what keeps an edited card off the Lock Screen.
#[test]
fn the_state_of_an_activity_must_make_sense() {
    let card = approval().finish().unwrap();
    let fleet = hosts(2, "pro-dev", &[AgentState::Waiting]);
    let view = View {
        card: Some(&card),
        hosts: &fleet,
        now_ms: NOW_MS,
    };
    let push = notice::activity_update(&Phone::new().to(1), &view, true).unwrap();
    let whole = activity(&push);
    assert_eq!(whole.check(), Ok(()));
    let cases: [(Change, Error); 7] = [
        (|state| state.v = 2, Error::Version),
        (
            |state| {
                state.brief = Some(Brief {
                    title: String::new(),
                    ..long_brief()
                });
            },
            Error::Shape("activity"),
        ),
        (
            |state| {
                if let Some(card) = &mut state.card {
                    card.title = "ls".to_owned();
                }
            },
            Error::Digest,
        ),
        (
            |state| {
                state.card = None;
                state.brief = Some(long_brief());
            },
            Error::Size("title"),
        ),
        (
            |state| state.hosts = vec![state.hosts[0].clone(); MAX_HOST_ROWS + 1],
            Error::Size("hosts"),
        ),
        (
            |state| state.hosts[1].name = "x".repeat(MAX_NAME + 1),
            Error::Size("host_name"),
        ),
        (
            |state| state.hosts[1].name.push('\u{202e}'),
            Error::Characters("host_name"),
        ),
    ];
    for (index, (change, error)) in cases.into_iter().enumerate() {
        let mut state = whole.clone();
        change(&mut state);
        assert_eq!(state.check(), Err(error), "case {index}");
        let json = serde_json::to_vec(&state).unwrap();
        assert_eq!(Activity::from_json(&json), Err(error), "case {index}");
    }
}

type Edit = fn(&mut Brief);

/// Every text of a brief has its limit and its characters checked, not only the
/// body.
#[test]
fn every_text_of_a_brief_is_checked() {
    let card = approval().finish().unwrap();
    let push = notice::gone(
        &Phone::new().to(1),
        card.question,
        Closed::Expired,
        Some(&card),
        0,
        NOW_MS,
    );
    let whole = alert(&push.unwrap());
    let cases: [(Edit, Error); 6] = [
        (
            |brief| brief.body = "x".repeat(MAX_BODY + 1),
            Error::Size("body"),
        ),
        (
            |brief| brief.title.push('\u{202e}'),
            Error::Characters("title"),
        ),
        (|brief| brief.body.push('\u{1b}'), Error::Characters("body")),
        (
            |brief| brief.host_name = "x".repeat(MAX_NAME + 1),
            Error::Size("host_name"),
        ),
        (
            |brief| brief.agent.push('\u{200b}'),
            Error::Characters("agent"),
        ),
        (
            |brief| brief.place.push('\u{2066}'),
            Error::Characters("place"),
        ),
    ];
    for (index, (change, error)) in cases.into_iter().enumerate() {
        let mut edited = whole.clone();
        change(edited.brief.as_mut().unwrap());
        assert_eq!(edited.check(), Err(error), "case {index}");
    }
}
