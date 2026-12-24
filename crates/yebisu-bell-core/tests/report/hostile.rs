//! Files that are damaged, malicious or simply not records. The report must
//! say so and never fail, hang or print a control character.

use super::{book::*, random::Dice};
use yebisu_bell_core::{
    record::{Event, Seen},
    report::{Class, Options, Record, Report, Role, compare, text},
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
