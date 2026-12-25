//! No push is above Apple's limit, whatever a card says; and a question whose
//! card does not fit is announced without anything that could be answered.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use serde_json::Value;
use support::{
    Random, Script, approval, host, part,
    push::{NOW_MS, Phone, activity, alert, card, hosts, questions},
};
use yebisu_bell_core::{
    card::{Card, Draft, Kind, MAX_BODY, MAX_CHOICES, MAX_NAME, MAX_PARTS, MAX_TEXT},
    desk::Closed,
    fleet::{AgentState, Host},
    notice::{self, Activity, Alert, MAX_HOST_ROWS, MAX_PAYLOAD, Push, View},
    seal::OVERHEAD,
};

/// Every push that can be made of `card`, opened again and compared with it.
fn check_all(phone: &Phone, card: &Card, hosts: &[Host]) -> (Alert, Activity) {
    let to = phone.to(u64::MAX);
    let view = View {
        card: Some(card),
        hosts,
        now_ms: u64::MAX,
    };
    let asked = notice::ask(&to, card, u32::MAX, u64::MAX).unwrap();
    let ended = Closed::AnsweredAtTerminal;
    let pushes = [
        notice::gone(&to, card.question, ended, Some(card), u32::MAX, u64::MAX),
        notice::activity_start(&to, &host(), &view),
        notice::activity_end(&to, &view, u64::MAX),
        notice::activity_update(&to, &view, true),
    ]
    .map(Result::unwrap);
    for push in pushes.iter().chain([&asked]) {
        assert!(push.body.len() <= MAX_PAYLOAD, "{}", push.body.len());
    }
    let opened = alert(&asked);
    let brief = match (&opened.card, &opened.brief) {
        (Some(whole), None) => {
            assert_eq!(whole, card);
            alert(&pushes[0]).brief
        }
        (None, Some(brief)) => {
            // It would really not have fitted.
            let whole = serde_json::to_vec(&Alert {
                card: Some(card.clone()),
                brief: None,
                ..opened.clone()
            });
            assert!(sealed_size(&asked, whole.unwrap().len()) > MAX_PAYLOAD);
            Some(brief.clone())
        }
        other => panic!("{other:?}"),
    };
    let brief = brief.unwrap();
    assert_eq!(brief.title, card.title);
    assert_eq!(brief.host_name, card.host_name);
    assert_eq!((&brief.agent, &brief.place), (&card.agent, &card.place));
    assert!(brief.body.len() <= MAX_BODY);
    let asked = card.parts.iter().map(|part| match &part.header[..] {
        header if card.parts.len() > 1 && !header.is_empty() => {
            format!("【{header}】{}", part.text)
        }
        _ => part.text.clone(),
    });
    let texts = asked.chain([card.body.clone()]);
    let texts: Vec<String> = texts.filter(|text| !text.is_empty()).collect();
    let words = texts.join("\n");
    match brief.body.strip_suffix('…') {
        Some(begins) => assert!(words.starts_with(begins)),
        None => assert_eq!(brief.body, words),
    }
    (opened, activity(&pushes[3]))
}

/// The size of `push` if its plaintext had `plaintext` bytes.
fn sealed_size(push: &Push, plaintext: usize) -> usize {
    let body: Value = serde_json::from_slice(&push.body).unwrap();
    let sealed = body.pointer("/sealed").unwrap().as_str().unwrap().len();
    push.body.len() - sealed + ((plaintext + OVERHEAD) * 4).div_ceil(3)
}

/// Every text at its limit, one below and empty, in every script, with the
/// fewest and the most parts and choices.
#[test]
fn nothing_exceeds_the_limit_at_any_limit() {
    let phone = Phone::new();
    let mut random = Random::new(23);
    let mut briefs = 0;
    for script in Script::ALL {
        let fleet = hosts(32, &random.text(script, MAX_NAME), &[AgentState::Waiting]);
        for shape in [
            &[0][..],
            &[1],
            &[2],
            &[8],
            &[2, 2],
            &[4; 4],
            &[MAX_CHOICES; MAX_PARTS],
        ] {
            for less in [0, 1, usize::MAX] {
                let whole = |_: &mut Random, limit: usize| limit.saturating_sub(less);
                let card = card(&mut random, script, Kind::Choice, shape, whole);
                let (opened, _) = check_all(&phone, &card, &fleet);
                briefs += usize::from(opened.brief.is_some());
            }
        }
    }
    assert!((20..70).contains(&briefs), "{briefs}");
}

/// Random lengths, so that sizes just below and above the limit occur.
#[test]
fn nothing_exceeds_the_limit_at_random() {
    let phone = Phone::new();
    let mut random = Random::new(29);
    let (mut close, mut briefs) = (0, 0);
    for round in 0..250 {
        let script = Script::ALL[round % Script::ALL.len()];
        let shape: Vec<usize> = (0..1 + random.below(MAX_PARTS))
            .map(|_| random.below(MAX_CHOICES + 1))
            .collect();
        let name = random.text(script, MAX_NAME);
        let fleet = hosts(random.below(12), &name, &[AgentState::Working]);
        let length = |random: &mut Random, limit| random.below(limit + 1);
        let card = card(&mut random, script, Kind::Choice, &shape, length);
        let (opened, _) = check_all(&phone, &card, &fleet);
        briefs += usize::from(opened.brief.is_some());
        let size = notice::ask(&phone.to(1), &card, 1, NOW_MS)
            .unwrap()
            .body
            .len();
        close += usize::from(size > MAX_PAYLOAD - 300);
    }
    assert!(briefs > 30 && briefs < 200 && close > 5, "{briefs} {close}");
}

/// The exact edge: the longest card that fits, and one byte more.
#[test]
fn one_byte_decides_between_card_and_brief() {
    let phone = Phone::new();
    let mut last = None;
    let mut turns = 0;
    for length in 0..=4 * MAX_TEXT {
        let mut left = length;
        let mut asked = || {
            let now = left.min(MAX_TEXT);
            left -= now;
            let mut asked = part(Vec::new());
            asked.text = "x".repeat(now);
            asked
        };
        let card = Draft {
            kind: Kind::Choice,
            body: "y".repeat(MAX_BODY),
            parts: vec![asked(), asked(), asked(), asked()],
            ..approval()
        };
        let card = card.finish().unwrap();
        // Sealing is slow; look only where the arithmetic says it turns.
        let plaintext = serde_json::to_vec(&card).unwrap().len();
        if !(2_560..2_680).contains(&plaintext) {
            continue;
        }
        let push = notice::ask(&phone.to(1), &card, 1, NOW_MS).unwrap();
        let whole = alert(&push).card.is_some();
        if last.is_some_and(|last| last != whole) {
            assert!(!whole, "longer cards never fit again");
            turns += 1;
        }
        if whole && last == Some(true) {
            assert!(push.body.len() <= MAX_PAYLOAD);
        }
        last = Some(whole);
    }
    assert_eq!(turns, 1);
}

/// An activity gives up hosts before it gives up the question.
#[test]
fn an_activity_keeps_the_card_before_the_hosts() {
    let phone = Phone::new();
    let mut random = Random::new(31);
    let mut fleet = hosts(12, &"n".repeat(MAX_NAME), &[AgentState::Working]);
    fleet[11].agents[0].state = AgentState::Waiting;
    fleet[11].name = "waits".to_owned();
    let long = card(
        &mut random,
        Script::Japanese,
        Kind::Approval,
        &[3],
        |_, limit| limit,
    );
    let (_, shown) = check_all(&phone, &long, &fleet);
    assert_eq!(shown.card.as_ref(), Some(&long));
    assert!(shown.hosts.len() < MAX_HOST_ROWS);
    assert_eq!(shown.hosts[0].name, "waits", "who waits is listed first");
    assert_eq!(shown.hosts.len() + shown.more_hosts as usize, 12);

    let short = approval().finish().unwrap();
    let (_, shown) = check_all(&phone, &short, &fleet);
    assert_eq!((shown.hosts.len(), shown.more_hosts), (MAX_HOST_ROWS, 4));

    let huge = card(
        &mut random,
        Script::Quotes,
        Kind::Choice,
        &[8; 4],
        |_, limit| limit,
    );
    let quotes = hosts(8, &"\"".repeat(MAX_NAME), &[AgentState::Waiting]);
    let (_, shown) = check_all(&phone, &huge, &quotes);
    assert_eq!((shown.hosts.len(), shown.more_hosts), (MAX_HOST_ROWS, 0));
    let brief = shown.brief.unwrap();
    assert!(
        brief.body.ends_with('…') && brief.body.len() < MAX_BODY,
        "cut to fit"
    );
}

/// Measures the table in the documentation of `notice::ask` and fails when the
/// documentation says something else.
#[test]
fn the_documented_table_is_measured() {
    const CARDS: usize = 1_000;
    let phone = Phone::new();
    let sample = notice::ask(&phone.to(17), &approval().finish().unwrap(), 2, NOW_MS).unwrap();
    let opened = alert(&sample);
    let documented = include_str!("../src/notice.rs");
    let mut random = Random::new(37);
    let rows: [(&str, Script, Kind, usize, [usize; 2]); 7] = [
        (
            "a command, 2 or 3 choices, plain text",
            Script::Japanese,
            Kind::Approval,
            1,
            [2, 3],
        ),
        (
            "a command, 2 or 3 choices, code",
            Script::Code,
            Kind::Approval,
            1,
            [2, 3],
        ),
        (
            "1 question, 2 to 4 options",
            Script::Japanese,
            Kind::Choice,
            1,
            [2, 4],
        ),
        (
            "2 questions, 2 to 4 options each",
            Script::Japanese,
            Kind::Choice,
            2,
            [2, 4],
        ),
        (
            "3 questions, 2 to 4 options each",
            Script::Japanese,
            Kind::Choice,
            3,
            [2, 4],
        ),
        (
            "4 questions, 2 to 4 options each",
            Script::Japanese,
            Kind::Choice,
            4,
            [2, 4],
        ),
        (
            "4 questions, 8 options each",
            Script::Japanese,
            Kind::Choice,
            4,
            [8, 8],
        ),
    ];
    let mut wrong = Vec::new();
    for (name, script, kind, parts, [least, most]) in rows {
        let mut cells = Vec::new();
        for share in [4, 2, 1] {
            let mut fitting = 0;
            for round in 0..CARDS {
                let shape: Vec<usize> = (0..parts)
                    .map(|_| least + random.below(most - least + 1))
                    .collect();
                let length = |random: &mut Random, limit| random.below(limit / share + 1);
                let card = match kind {
                    Kind::Choice => questions(&mut random, script, &shape, length),
                    _ => card(&mut random, script, kind, &shape, length),
                };
                let whole = Alert {
                    question: card.question,
                    card: Some(card),
                    ..opened.clone()
                };
                let size = sealed_size(&sample, serde_json::to_vec(&whole).unwrap().len());
                let fits = size <= MAX_PAYLOAD;
                fitting += usize::from(fits);
                // The arithmetic above is checked against real pushes.
                if round < 3 {
                    let card = whole.card.unwrap();
                    let push = notice::ask(&phone.to(17), &card, 2, NOW_MS).unwrap();
                    assert_eq!(alert(&push).card.is_some(), fits);
                    assert!(!fits || push.body.len() == size);
                }
            }
            cells.push(format!("{} %", fitting * 100 / CARDS));
        }
        let row = format!("/// | {name} | {} |", cells.join(" | "));
        if !documented.contains(&row) {
            wrong.push(row);
        }
    }
    assert!(wrong.is_empty(), "measured now:\n{}", wrong.join("\n"));
}
