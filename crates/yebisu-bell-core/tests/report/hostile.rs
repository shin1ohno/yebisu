//! Files that are damaged, malicious or simply not records. The report must
//! say so and never fail, hang or print a control character.

use super::{book::*, random::Dice};
use yebisu_bell_core::{
    record::{Event, Seen},
    report::{Class, MAX_LINE, MAX_LINES, Options, Record, Report, Role, What, compare, text},
};

fn read(file: &[u8]) -> Report {
    let mut record = Record::new(Role::Hub, "pro-dev");
    record.read(file);
    compare(&[record], &Options::default())
}

fn week() -> Book {
    let mut book = Book::hub();
    for number in 1..=6_u16 {
        let at = u64::from(number) * 60_000;
        book.wait(at, number)
            .ask(at + 100, number, number, PHONE)
            .received(at + 900, number, number, PHONE)
            .answer(at + 5_000, at + 4_900, number, number, PHONE, "watch")
            .applied(at + 5_050, number, number, PHONE);
    }
    book
}

#[test]
fn changed_bytes_never_break_the_report() {
    let good = week().file().into_bytes();
    let mut dice = Dice::new(7);
    for _ in 0..1_500 {
        let mut file = good.clone();
        for _ in 0..=dice.below(6) {
            if file.is_empty() {
                break;
            }
            let at = usize::try_from(dice.below(file.len() as u64)).unwrap();
            match dice.below(4) {
                0 => file[at] = u8::try_from(dice.below(256)).unwrap(),
                1 => file[at] = dice.pick(b"0123456789\"{}:,-\n\\"),
                2 => {
                    file.remove(at);
                }
                _ => file.truncate(at.max(1)),
            }
        }
        let report = read(&file);
        assert!(!text(&report).is_empty());
        assert!(report.to_json().is_ok());
    }
}

fn faults(report: &Report) -> Vec<(What, u64)> {
    let found = report.faults.iter();
    found.map(|fault| (fault.what, fault.amount)).collect()
}

/// A run that ends with `last`, and the next run that uses its number again.
fn used_again(last: &str) -> Report {
    let mut book = Book::hub();
    book.wait(10_000, 1);
    let mut next = Book::bare(HUB);
    next.gap(30_000, "record").start(30_010, "0.1.1");
    for (seq, line) in (4..).zip(&mut next.lines) {
        line.seq = seq;
    }
    read((book.file() + last + "\n" + &next.file()).as_bytes())
}

/// Lines are synced before their effect. Only one that a crash cut off can have
/// had none, so nothing else may be explained away as torn.
#[test]
fn only_a_line_that_ends_too_early_was_cut_off() {
    let whole = "{\"seq\":4,\"at_ms\":1,\"mono_ms\":1,\"epoch\":\"";
    for cut in [
        "{",
        "{\"seq\":4,\"at",
        whole,
        "{\"seq\":4,\"agent\":\"\u{8b66}",
    ] {
        let report = used_again(cut);
        assert_eq!(faults(&report), [(What::Torn, 1)], "{cut}");
        assert!(report.records[0].whole);
    }
    for damaged in [
        // A quotation mark is gone, and the text runs to the end.
        "{\"seq\":4,\"at_ms\":1,\"event\":\"stop}",
        "{\"seq\":4,\"at_ms\":\u{0}1,\"event\":\"stop\"}",
        "\u{0}\u{0}\u{0}\u{0}",
        "{\"seq\":4}",
    ] {
        let report = used_again(damaged);
        assert_eq!(
            faults(&report),
            [(What::Unreadable, 1), (What::Unwritten, 1)],
            "{damaged}"
        );
        assert!(!report.records[0].whole && !report.audit.complete);
    }
}

#[test]
fn the_end_of_a_file_is_judged_like_its_lines() {
    let start = Book::hub().file();
    let end = |end: &str| faults(&read((start.clone() + end).as_bytes()));
    assert_eq!(end("  "), []);
    assert_eq!(end("{\"seq\":3,\"at_ms"), [(What::Torn, 1)]);
    assert_eq!(end("{\"seq\":3}"), [(What::Unreadable, 1)]);
    let long = "{\"seq\":3,\"x\":\"".to_owned() + &"x".repeat(MAX_LINE);
    assert_eq!(end(&long), [(What::Unreadable, 1)]);
}

#[test]
fn a_long_record_loses_its_oldest_lines_and_keeps_the_pairings() {
    let mut book = Book::hub();
    let lines = u64::try_from(MAX_LINES).unwrap();
    for at in 0..lines {
        book.gap(1_000 + at, "herdr");
    }
    book.lines.remove(50);
    book.lines.remove(400_000);
    let asked = 24 * HOUR;
    book.wait(asked, 1)
        .ask(asked + 100, 1, 1, PHONE)
        .received(asked + 900, 1, 1, PHONE);
    let report = book.report();
    let row = row(&report, 1, PHONE).unwrap();
    assert_eq!(
        (row.class, row.device_kind.as_str()),
        (Class::Arrived, "phone")
    );
    // An eighth went at once, except for the pairing.
    let dropped = lines / 8 - 1;
    assert_eq!(
        faults(&report),
        [
            (What::TooMany, dropped),
            (What::Missing, 1),
            (What::Missing, 1)
        ]
    );
    let left = book.lines.len() as u64 - dropped;
    assert_eq!(
        (report.records[0].lines, report.records[0].whole),
        (left, false)
    );
}

/// The place where the oldest lines go is also the place of a crash.
#[test]
fn a_line_cut_off_where_a_long_record_is_shortened_stays_torn() {
    let mut book = Book::hub();
    let lines = u64::try_from(MAX_LINES).unwrap();
    for at in 2..lines {
        book.gap(1_000 + at, "herdr");
    }
    let mut record = book.as_hub();
    record.read_line(b"{\"seq\":500001,\"at_ms\":17");
    let mut next = Book::bare(HUB);
    next.gap(HOUR, "record");
    next.lines[0].seq = lines + 1;
    record.push(next.lines.remove(0));
    let report = compare(&[record], &Options::default());
    assert_eq!(
        faults(&report),
        [(What::TooMany, lines / 8 - 1), (What::Torn, 1)]
    );
}

#[test]
fn files_that_are_not_records() {
    let deep = "[".repeat(10_000);
    let files: [&[u8]; 7] = [
        b"",
        b"\n\n\n",
        b"\xff\xfe\x00",
        b"null\n{}\n[]\n1\n",
        deep.as_bytes(),
        b"{\"seq\":-1,\"at_ms\":0,\"mono_ms\":0,\"epoch\":\"\",\"event\":\"stop\"}\n",
        b"{\"seq\":18446744073709551615,\"at_ms\":0,\"mono_ms\":0,\"epoch\":\
          \"01010101010101010101010101010101\",\"event\":\"stop\"}\n",
    ];
    for file in files {
        let report = read(file);
        assert_eq!(report.questions, 0);
        assert!(!text(&report).is_empty());
    }
    assert_eq!(read(files[3]).faults[0].amount, 4);
}

#[test]
fn extreme_numbers_from_a_device_do_not_overflow() {
    let extremes = [0, 1, u64::MAX / 2, u64::MAX];
    for device in extremes {
        for offset in [i64::MIN, -1, 0, i64::MAX] {
            for error in extremes {
                let mut book = Book::hub();
                book.wait(10_000, 1)
                    .ask(10_200, 1, 1, PHONE)
                    .received(30_000, 1, 1, PHONE)
                    .answer(31_000, 30_900, 1, 1, PHONE, "watch")
                    .applied(31_100, 1, 1, PHONE);
                for line in &mut book.lines {
                    match &mut line.event {
                        Event::Receipt {
                            device_ms,
                            offset_ms,
                            error_ms,
                            ..
                        } => {
                            (*device_ms, *offset_ms, *error_ms) = (device, offset, error);
                        }
                        Event::AnswerReceived { sent_ms, .. } => *sent_ms = device,
                        _ => {}
                    }
                }
                let report = book.report();
                let row = &report.rows[0];
                // Between the push and the receipt, whatever the device claims.
                let notice = row.notice.unwrap();
                assert!(
                    notice.low_ms >= 200 && notice.high_ms <= 20_050,
                    "{notice:?}"
                );
                assert_ne!(row.class, Class::Arrived);
                assert!(!text(&report).is_empty());
            }
        }
    }
}

#[test]
fn a_host_with_impossible_times_does_not_overflow() {
    let far = 8_640_000_000_000_000;
    let mut book = week();
    for (index, line) in book.lines.iter_mut().enumerate() {
        line.at_ms = [0, far, 1][index % 3];
        line.mono_ms = [far, 0][index % 2];
        if let Event::Wait {
            seen_ms,
            expires_ms,
            ..
        } = &mut line.event
        {
            (*seen_ms, *expires_ms) = (far, 0);
        }
    }
    let report = book.report();
    assert_eq!(report.questions, 6);
    assert!(!text(&report).is_empty());
}

#[test]
fn names_cannot_draw_on_the_terminal() {
    let mut book = Book::hub();
    book.agent = "cla\u{1b}[2Jude\n\u{202e}evil";
    book.source = "claude hook; rm -rf";
    book.wait(10_000, 1).ask(10_200, 1, 1, PHONE);
    book.receipt(11_000, 10_900, Seen::Received, 1, 1, (PHONE, TRUE));
    book.pair(12_000, TABLET, "\u{7}tablet\u{0}")
        .wait(13_000, 2);
    let record = Record::from_lines(Role::Hub, "pro\u{1b}]0;x\u{7}\ndev", book.lines.clone());
    let report = compare(&[record], &Options::default());
    let row = &report.rows[0];
    assert_eq!(row.agent, "cla\u{fffd}[2Jude \u{fffd}evil");
    assert_eq!(row.source, "other");
    assert_eq!(report.rows[2].device_kind, "other");
    let printed = text(&report);
    assert!(
        printed
            .chars()
            .all(|found| found == '\n' || !found.is_control())
    );
    assert!(!printed.contains('\u{202e}'));
    // One line for each row, and the name of the host stays on it.
    let lines = printed.lines().filter(|line| line.contains(" on pro"));
    assert_eq!(lines.count(), 3);
}

#[test]
fn a_very_busy_question_stays_fast() {
    let mut book = Book::hub();
    book.wait(10_000, 1);
    for press in 0..20_000_u16 {
        book.answer(20_000, 19_900, 1, press, PHONE, "watch")
            .ask(20_000, press, 1, PHONE)
            .received(20_100, press, 1, PHONE);
    }
    let begun = std::time::Instant::now();
    let report = book.report();
    assert_eq!(report.questions, 1);
    assert!(begun.elapsed().as_secs() < 20);
}

#[test]
#[ignore = "takes long without optimisation; run it with --release"]
fn a_record_of_many_years_stays_fast() {
    let mut book = Book::hub();
    let mut at = 1_000;
    for turn in 0..45_000_u32 {
        let number = u16::try_from(turn).unwrap();
        book.wait(at, number)
            .ask(at + 100, number, number, PHONE)
            .received(at + 900, number, number, PHONE)
            .answer(at + 5_000, at + 4_900, number, number, PHONE, "watch")
            .applied(at + 5_050, number, number, PHONE);
        at += 60_000;
    }
    let file = book.file();
    let begun = std::time::Instant::now();
    let report = read(file.as_bytes());
    println!("{} lines in {:?}", book.lines.len(), begun.elapsed());
    assert_eq!(report.totals.notices.by_question.arrived, 45_000);
    assert!(text(&report).len() > 1_000_000);
    println!("with the text {:?}", begun.elapsed());
    assert!(begun.elapsed().as_secs() < 60);
}
