//! What people and the try-it page read.

use super::book::*;
use serde_json::Value;
use std::collections::BTreeSet;
use yebisu_bell_core::{
    desk::{Closed, Outcome},
    record::{Event, Seen},
    report::{Options, Report, compare, text},
};

const DOCUMENT: &str = include_str!("../../../../docs/bell-report.md");

/// A small week with a bit of everything.
fn week() -> Book {
    let mut book = Book::hub();
    book.pair(2, TABLET, "tablet")
        .wait(10_000, 1)
        .ask(10_200, 1, 1, PHONE)
        .ask(10_210, 2, 1, TABLET);
    let watch = Watch {
        offset_ms: -2_000,
        error_ms: 60,
    };
    book.receipt(11_500, 11_400, Seen::Received, 1, 1, (PHONE, watch))
        .receipt(15_000, 14_000, Seen::Shown, 1, 1, (PHONE, watch));
    book.answer(18_100, 20_000, 1, 1, PHONE, "watch")
        .applied(18_150, 1, 1, PHONE)
        .wait(3_600_000, 2)
        .ask(3_600_100, 3, 2, PHONE)
        .received(3_600_800, 3, 2, PHONE)
        .terminal(3_700_000, 2)
        .answer(3_710_000, 3_709_000, 2, 2, PHONE, "phone")
        .decide(
            3_710_010,
            2,
            2,
            PHONE,
            Outcome::Closed(Closed::AnsweredAtTerminal),
        )
        .gap(3_720_000, "herdr");
    book
}

fn tokyo(book: &Book) -> Report {
    let options = Options {
        utc_offset_minutes: 540,
        ..Options::default()
    };
    compare(&[book.as_hub()], &options)
}

#[test]
fn the_text_says_what_the_numbers_say() {
    let printed = text(&tokyo(&week()));
    println!("{printed}");
    let expected = [
        "yebisu-bell report, 2026-12-24 09:00:00 to 2026-12-24 10:02:00 (UTC+09:00)",
        "2 questions; left out: 0 from ask-test, 0 from the test runner",
        "  0 of 1 accepted answers",
        "  at least one device: arrived 2 of 2, 95 % interval 34 to 100 %",
        "  tablet 0002: arrived 0 of 2, 95 % interval 0 to 66 %; 1 may still change when the device reports",
        "  answered on terminal: 1 of 2",
        "  refused because too late: 1 (answered 0, at the terminal 1, expired 0, withdrawn 0, unknown 0)",
        "      Apple accepted the push, but no receipt came.",
        "      the hub sent no push to this device",
    ];
    for line in expected {
        assert!(
            printed.lines().any(|found| found.starts_with(line)),
            "missing: {line}"
        );
    }
    let first = printed
        .lines()
        .find(|line| line.contains("2026-12-24 09:00:10  phone 0001"))
        .unwrap();
    for cell in [
        "1.4s ±0.1",
        "1/1",
        "arrived",
        "8.1s",
        "applied",
        "claude on pro-dev",
    ] {
        assert!(first.contains(cell), "{cell} is not in {first}");
    }
}

#[test]
fn the_columns_of_the_table_are_aligned() {
    let printed = text(&tokyo(&week()));
    let table: Vec<&str> = printed
        .lines()
        .skip_while(|line| *line != "One by one")
        .skip(1)
        .filter(|line| !line.starts_with("      "))
        .collect();
    assert_eq!(table.len(), 5);
    let column = |line: &str, word: &str| {
        let at = line.find(word).unwrap();
        line[..at].chars().count()
    };
    let head = column(table[0], "agent on host");
    for row in &table[1..] {
        assert_eq!(column(row, "claude on"), head, "{row}");
    }
}

#[test]
fn few_questions_are_printed_without_decimals_of_a_percent() {
    let printed = text(&week().report());
    assert!(
        !printed.contains(".0 %") && !printed.contains("% ("),
        "{printed}"
    );
    let mut book = Book::hub();
    for number in 1..=25_u16 {
        let at = u64::from(number) * 60_000;
        book.wait(at, number).ask(at + 100, number, number, PHONE);
        if number > 1 {
            book.received(at + 700, number, number, PHONE);
        }
    }
    let printed = text(&book.report());
    let line = "  phone 0001: arrived 96.0 % (24 of 25), 95 % interval 80.5 to 99.3 %";
    assert!(printed.contains(line), "{printed}");
}

#[test]
fn a_wrong_answer_stands_at_the_top() {
    let mut book = week();
    book.answer(3_800_000, 3_799_000, 2, 9, PHONE, "phone")
        .commit(3_800_010, 2, 9, PHONE);
    let printed = text(&book.report());
    let at = |word: &str| printed.find(word).unwrap_or_else(|| panic!("no {word}"));
    assert!(printed.contains("  1 of 2 accepted answers"));
    assert!(at("accepted or handed over after the question had ended") < at("\nNotices"));
    // The complete question, to find it in the record.
    assert!(printed.contains(&question(2).to_string()));
}

#[test]
fn tests_are_never_mistaken_for_use() {
    let options = Options {
        include_tests: true,
        ..Options::default()
    };
    let report = compare(&[week().as_hub()], &options);
    assert!(text(&report).contains("INCLUDES TESTS: this is not a result of real use."));
}

#[test]
fn incomplete_records_are_said_to_prove_nothing() {
    let mut book = week();
    book.lines.remove(8);
    let printed = text(&book.report());
    assert!(printed.contains("The records are not complete, so this is not proof."));
    assert!(
        printed.contains("  ! pro-dev: 1 lines missing after line 8"),
        "{printed}"
    );
    assert!(printed.contains("DAMAGED"));
}

#[test]
fn dates_are_right_at_their_edges() {
    let date = |ms: u64| {
        let mut book = Book::bare(HUB);
        book.start(0, "0.1.1");
        book.lines[0].at_ms = ms;
        text(&book.report()).lines().next().unwrap()[20..39].to_owned()
    };
    assert_eq!(date(0), "1970-01-01 00:00:00");
    assert_eq!(date(951_782_399_000), "2000-02-28 23:59:59");
    assert_eq!(date(951_782_400_000), "2000-02-29 00:00:00");
    assert_eq!(date(1_798_761_599_000), "2026-12-31 23:59:59");
    assert_eq!(date(4_107_542_400_000), "2100-03-01 00:00:00");
}

#[test]
fn json_survives_a_round_trip() {
    let report = tokyo(&week());
    let json = report.to_json().unwrap();
    assert_eq!(serde_json::from_str::<Report>(&json).unwrap(), report);
    let value: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(value["v"], 1);
    assert_eq!(value["rows"][0]["class"], "arrived");
    assert_eq!(value["rows"][0]["notice"]["ms"], 1_400);
    assert_eq!(value["rows"][1]["reason"], "accepted_by_apple");
    assert_eq!(
        value["rows"][2]["outcome"]["detail"],
        "answered_at_terminal"
    );
}

fn keys(value: &Value, found: &mut BTreeSet<String>) {
    match value {
        Value::Object(fields) => {
            for (key, value) in fields {
                found.insert(key.clone());
                keys(value, found);
            }
        }
        Value::Array(values) => values.iter().for_each(|value| keys(value, found)),
        _ => {}
    }
}

#[test]
fn every_field_of_the_json_is_documented() {
    let mut book = week();
    book.answer(3_800_000, 3_799_000, 2, 9, PHONE, "phone")
        .commit(3_800_010, 2, 9, PHONE);
    let json = book.report().to_json().unwrap();
    let mut found = BTreeSet::new();
    keys(&serde_json::from_str(&json).unwrap(), &mut found);
    assert!(found.len() > 80);
    let missing: Vec<_> = found
        .iter()
        .filter(|key| !DOCUMENT.contains(&format!("`{key}`")))
        .collect();
    assert!(
        missing.is_empty(),
        "not in docs/bell-report.md: {missing:?}"
    );
}

/// The words a reader of the JSON must know: every variant is in the document.
#[test]
fn every_word_of_the_json_is_documented() {
    use yebisu_bell_core::report::{Broken, Class, Ended, Reason, What};
    let words = [
        serde_json::to_value([
            Class::Arrived,
            Class::Late,
            Class::Twice,
            Class::Never,
            Class::Uncertain,
            Class::NotNeeded,
        ]),
        serde_json::to_value([
            Reason::AcceptedByApple,
            Reason::NoAlertReceipt,
            Reason::RefusedByApple,
            Reason::AppleUnreachable,
            Reason::NoResult,
            Reason::NotSent,
            Reason::HubDown,
            Reason::LinkDown,
            Reason::ProgramStopped,
            Reason::NoRoom,
            Reason::NotOpened,
            Reason::OnlyGone,
            Reason::Clock,
            Reason::PushLineMissing,
            Reason::EndedBeforeSent,
            Reason::EndedOnTheWay,
            Reason::DeviceRevoked,
            Reason::Replaces,
        ]),
        serde_json::to_value([
            Ended::Device,
            Ended::Terminal,
            Ended::Expiry,
            Ended::AgentGone,
            Ended::NoRoom,
            Ended::Program,
        ]),
        serde_json::to_value([
            Broken::WrongQuestion,
            Broken::PressUsedTwice,
            Broken::NoWait,
            Broken::AfterRestart,
            Broken::SecondAnswer,
            Broken::AfterEnd,
            Broken::AfterExpiry,
            Broken::NotAnswerable,
            Broken::RevokedDevice,
            Broken::NeverReceived,
            Broken::HandedWithoutCommit,
            Broken::HandedOtherPress,
            Broken::HandedTwice,
            Broken::AppliedWithoutCommit,
            Broken::QuestionReused,
        ]),
        serde_json::to_value([
            What::Unreadable,
            What::Torn,
            What::Unwritten,
            What::Missing,
            What::BeginsLate,
            What::Repeated,
            What::Disorder,
            What::TooMany,
            What::ClockMoved,
            What::HostClock,
            What::NoRecord,
            What::NoHub,
            What::SecondHub,
            What::NoWait,
            What::NoPairing,
            What::StrayReceipts,
            What::DeviceClock,
        ]),
    ];
    for value in words.into_iter().flat_map(|words| match words.unwrap() {
        Value::Array(words) => words,
        _ => Vec::new(),
    }) {
        let word = value.as_str().unwrap();
        assert!(DOCUMENT.contains(&format!("`{word}`")), "{word}");
    }
}

#[test]
fn nothing_secret_can_be_in_a_report() {
    // The record has no text, answers or keys; the report must not add any.
    let mut book = week();
    book.event(
        3_900_000,
        Event::AnswerDecided {
            question: question(1),
            device: PHONE,
            request: request(1),
            content: "f".repeat(64),
            outcome: Outcome::Applied,
        },
    );
    let json = book.report().to_json().unwrap();
    assert!(
        !json.contains("ffffffff"),
        "the hash of an answer stays in the record"
    );
}
