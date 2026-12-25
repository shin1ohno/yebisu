//! The masker under load, with hostile bytes, and with every kind of event.

use super::{
    leak::Planted,
    scenarios::{ANT, GH, JWT, PEM},
    tests::rules,
    *,
};
use std::collections::BTreeMap;
use yebisu_recall::model::{Foreground, Gap, GapCause, PaintReason, Record, Status};

/// Small numbers that look random, the same on every run.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 33) as usize) % sides
    }

    fn token(&mut self, prefix: &str, length: usize) -> String {
        const LETTERS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
        let letters = (0..length).map(|_| char::from(LETTERS[self.roll(LETTERS.len())]));
        prefix.chars().chain(letters).collect()
    }
}

/// Megabytes that a test without optimisation gets through in seconds.
const MEGABYTES: usize = if cfg!(debug_assertions) { 2 } else { 12 };

/// What a build and a test run print, with a secret now and then.
fn log(dice: &mut Dice, bytes: usize) -> (String, Vec<String>) {
    let (mut text, mut secrets) = (String::new(), Vec::new());
    let mut line = 0;
    while text.len() < bytes {
        line += 1;
        text += &format!(
            "\x1b[32m   Compiling\x1b[0m crate-{line} v0.{}.{} (/home/user/src/crate-{line})\r\n",
            line % 40,
            line % 7
        );
        text += &format!("test shell::frame::tests::draws_row_{line} ... ok\r\n");
        if dice.roll(200) == 0 {
            let prefix = ["ghp_", "sk-ant-api03-", "glpat-"][dice.roll(3)];
            let secret = dice.token(prefix, 40);
            text += &match dice.roll(5) {
                0 => format!("export TOKEN={secret}\r\n"),
                1 => format!("error: bad credentials {secret} for host\r\n"),
                2 => format!("{}\x1b[1m{}\x1b[0m\r\n", &secret[..9], &secret[9..]),
                3 => format!("│ {} │\r\n│ {:<30} │\r\n", &secret[..30], &secret[30..]),
                _ => {
                    (6..=secret.len())
                        .step_by(3)
                        .chain([secret.len()])
                        .map(|end| format!("\r\x1b[Kkey {}", &secret[..end]))
                        .collect::<String>()
                        + "\r\n"
                }
            };
            secrets.push(secret);
        }
    }
    (text, secrets)
}

#[test]
fn a_flood_stays_in_memory_bounds_and_leaks_nothing() {
    let (text, secrets) = log(&mut Dice(3), MEGABYTES << 20);
    let mut masker = Masker::new(rules(), 100, 40);
    let (mut out, mut heaviest) = (Vec::new(), 0);
    let mut keep = |_, event| {
        if let Event::Output(bytes) = event {
            out.extend(bytes);
        }
    };
    for (at, chunk) in text.as_bytes().chunks(48 << 10).enumerate() {
        masker.push(Moment(at as u64), Event::Output(chunk.to_vec()));
        masker.poll(Moment(at as u64), &mut keep);
        heaviest = heaviest.max(masker.weight());
    }
    masker.finish(&mut keep);
    assert_eq!(out.len(), text.len());
    assert!(heaviest < 8 << 20, "{heaviest} bytes waited");
    assert!(secrets.len() > MEGABYTES * 10);
    let leaks = Planted::new(&secrets).in_bytes(&out, "output");
    assert!(
        leaks.is_empty(),
        "{} leaks of {} secrets: {:?}",
        leaks.len(),
        secrets.len(),
        leaks.first()
    );
    // Nothing else changed.
    let after = String::from_utf8(out).unwrap_or_else(|e| panic!("{e}"));
    let is_plain = |line: &&str| line.contains("Compiling") || line.starts_with("test ");
    let changed = text
        .lines()
        .zip(after.lines())
        .filter(|(was, now)| is_plain(was) && was != now);
    let changed: Vec<_> = changed.take(5).collect();
    assert!(changed.is_empty(), "{changed:#?}");
}

#[test]
fn a_full_screen_flood_is_released_at_the_limit() {
    let mut masker = Masker::new(rules(), 80, 24);
    let (mut out, mut heaviest) = (Vec::new(), 0);
    let mut keep = |_, event| {
        if let Event::Output(bytes) = event {
            out.extend(bytes);
        }
    };
    // The first line stays on the screen for ever, so nothing before it is
    // ever out of sight.
    masker.push(Moment(0), Event::Output(b"\x1b[?1049h\x1b[Hstays".to_vec()));
    let frame = format!(
        "\x1b[5;1H{}\x1b[9;3H\x1b[31mok\x1b[0m",
        "words and ".repeat(7)
    );
    let frames = frame.repeat((48 << 10) / frame.len()) + &format!("\x1b[9;3Hkey {GH}\x1b[2K");
    let mut total = 0;
    while total < (MEGABYTES + 30) << 20 {
        masker.push(Moment(1), Event::Output(frames.clone().into_bytes()));
        total += frames.len();
        masker.poll(Moment(1), &mut keep);
        heaviest = heaviest.max(masker.weight());
        if cfg!(debug_assertions) && total > 3 << 20 {
            break;
        }
    }
    masker.finish(&mut keep);
    assert!(heaviest < 32 << 20, "{heaviest} bytes waited");
    assert_eq!(Planted::new([GH]).in_bytes(&out, "output"), Vec::new());
}

#[test]
fn ordinary_output_is_not_delayed_or_changed() {
    let mut masker = Masker::new(rules(), 80, 24);
    let mut out: Vec<(u64, Moment, Event)> = Vec::new();
    let mut sent = Vec::new();
    // A progress line drawn again ten times a second, a clock, and text.
    for now in (0..20_000).step_by(100) {
        let text = match now % 500 {
            0 => format!("\r\x1b[Kline {now} of the log, 日本語 ✓\r\n"),
            _ => format!(
                "\r\x1b[K✻ Thinking… ({}s · {} tokens)",
                now / 1_000,
                now * 3
            ),
        };
        let event = Event::Output(text.into_bytes());
        sent.push((Moment(now), event.clone()));
        masker.push(Moment(now), event);
        masker.poll(Moment(now), &mut |at, event| out.push((now, at, event)));
    }
    for now in (20_000..23_000).step_by(100) {
        masker.poll(Moment(now), &mut |at, event| out.push((now, at, event)));
    }
    assert_eq!(masker.next_due(), None);
    let slowest = out.iter().map(|(now, at, _)| now - at.0).max();
    assert!(
        slowest.is_some_and(|slowest| slowest <= 2_000),
        "{slowest:?}"
    );
    let out: Vec<_> = out.into_iter().map(|(_, at, event)| (at, event)).collect();
    assert_eq!(out, sent);
    assert_eq!(masker.counts().total(), 0);
}

#[test]
fn an_unfinished_value_waits_ten_seconds_and_is_covered() {
    let mut masker = Masker::new(rules(), 80, 24);
    masker.push(Moment(0), Event::Output(b"password: hun".to_vec()));
    let mut out = Vec::new();
    for now in (0..=9_000).step_by(250) {
        masker.poll(Moment(now), &mut |_, event| out.push(event));
    }
    assert_eq!(out, Vec::new());
    for now in (9_250..=10_000).step_by(250) {
        masker.poll(Moment(now), &mut |_, event| out.push(event));
    }
    assert_eq!(out, [Event::Output(b"password: ***".to_vec())]);
}

#[test]
fn events_keep_their_order_and_their_words_are_masked() {
    let record = Record {
        session: "main".to_owned(),
        core: "Kd7Rm2Xv9Qa4Tz6Wb1Nc".to_owned(),
        address: "a1".to_owned(),
        name: Some(format!("deploy {GH}")),
        argv: ["curl", "-H", "x: y", "--password", "hunter2hunter2", ANT]
            .map(str::to_owned)
            .to_vec(),
        cwd: format!("/tmp/{GH}/x"),
        labels: BTreeMap::from([
            ("api_token".to_owned(), "swordfish99".to_owned()),
            ("team".to_owned(), "blue".to_owned()),
        ]),
        ..Record::default()
    };
    let status = Status {
        app: "claude".to_owned(),
        state: "working".to_owned(),
        msg: format!("using\n{JWT}"),
        ..Status::default()
    };
    let foreground = Foreground {
        name: "mysql".to_owned(),
        argv: ["mysql", "-u", "root", "-pTr0ub4dor3"]
            .map(str::to_owned)
            .to_vec(),
        cwd: "/srv".to_owned(),
    };
    let gap = Gap {
        cause: GapCause::LinkLost,
        from: Moment(1),
        to: Moment(2),
        lines: None,
    };
    let events = vec![
        Event::Record(Box::new(record)),
        Event::Size { cols: 90, rows: 20 },
        Event::Paint {
            reason: PaintReason::Attached,
            bytes: format!("\x1b[H$ echo {GH}\r\n").into_bytes(),
        },
        Event::Title(format!("run {ANT}")),
        Event::Status(Some(Box::new(status))),
        Event::Status(None),
        Event::Foreground(Some(Box::new(foreground))),
        Event::Turn(3),
        Event::Gap(gap),
        Event::Paused,
        Event::Resumed,
        Event::Clock(Moment(5)),
        Event::Compared {
            rows: 20,
            differed: 0,
        },
        Event::Output(b"bye\r\n".to_vec()),
        Event::Ended {
            code: Some(0),
            signal: None,
            reason: format!("exit {GH}"),
        },
    ];
    let mut masker = Masker::new(rules(), 80, 24);
    let mut out = Vec::new();
    for (at, event) in events.iter().enumerate() {
        masker.push(Moment(at as u64), event.clone());
    }
    masker.poll(Moment(5_000), &mut |at, event| out.push((at, event)));
    assert_eq!(out.len(), events.len());
    let secrets = [GH, ANT, JWT, "hunter2hunter2", "swordfish99", "Tr0ub4dor3"];
    assert_eq!(Planted::new(secrets).in_events(80, 24, &out), Vec::new());
    for ((at, event), (before, was)) in out.iter().zip(events.iter().enumerate()) {
        assert_eq!(at.0, before as u64);
        assert_eq!(std::mem::discriminant(event), std::mem::discriminant(was));
    }
    let Event::Record(record) = &out[0].1 else {
        panic!("a record comes first")
    };
    assert_eq!(record.core, "Kd7Rm2Xv9Qa4Tz6Wb1Nc");
    assert_eq!(record.labels.get("team").map(String::as_str), Some("blue"));
    assert_eq!(
        record.labels.get("api_token").map(String::as_str),
        Some("***********")
    );
    assert_eq!(
        record.argv[..5].join(" "),
        "curl -H x: y --password **************"
    );
    assert!(
        matches!(&out[4].1, Event::Status(Some(status)) if status.msg.starts_with("using\n***") && status.state == "working")
    );
}

#[test]
fn a_value_seen_whole_is_known_in_every_terminal() {
    let rules = rules();
    let mut first = Masker::new(rules.clone(), 120, 24);
    let mut second = Masker::new(rules, 120, 24);
    let mut out = Vec::new();
    first.push(
        Moment(0),
        Event::Output(format!("$ cat key\r\n{ANT}\r\n").into_bytes()),
    );
    first.finish(&mut |at, event| out.push((at, event)));
    // No prefix, no label: only what was seen before gives it away.
    second.push(
        Moment(9),
        Event::Output(format!("ends in {} they say\r\n", &ANT[30..]).into_bytes()),
    );
    second.finish(&mut |at, event| out.push((at, event)));
    assert_eq!(Planted::new([ANT]).in_events(120, 24, &out), Vec::new());
}

#[test]
fn hostile_bytes_do_no_harm() {
    let pieces: Vec<Vec<u8>> = [
        "\x1b[",
        "\x1b]",
        "\x1bP",
        "\x1b_G",
        "\x1b\\",
        "\x07",
        "\x18",
        "\x1b[2026h",
        "\x1b[?1049h",
        "\x1b[?1049l",
        "\x1b[999b",
        "\x1b[3;9r",
        "\x1b[9999S",
        "\x1b[L",
        "\x1b[M",
        "\x1b[2J",
        "\x1b[3J",
        "\x1b[K",
        "\x1b[1K",
        "\x1b[5P",
        "\x1b[7@",
        "\x1b[H",
        "\x1b[4;60H",
        "\x1b[7m",
        "\x1b[48;5;231m",
        "\x1b[38:2::1:2:3m",
        "\x1bc",
        "\x1b#8",
        "\x1b(0",
        "\r",
        "\n",
        "\t",
        "\x08",
        "│",
        "┃ ",
        "█▀▄ ",
        "日本語",
        "パスワードは",
        "é",
        "e\u{301}\u{301}",
        "👩‍👩‍👧",
        "\u{200b}",
        "\u{202e}",
        "0;",
        "8;;",
        "52;c;",
        "7501;",
        "password=",
        "token: \"",
        "://u:p@",
        "-----BEGIN RSA PRIVATE KEY-----",
        "-----END RSA PRIVATE KEY-----",
        "[REDACTED:x]",
        GH,
        ANT,
        JWT,
        PEM[1],
        "   ",
        "x",
    ]
    .iter()
    .map(|text| text.as_bytes().to_vec())
    .chain([
        vec![0xff],
        vec![0xc3],
        vec![0xe2, 0x94],
        vec![0xf0, 0x9f],
        vec![0x9b],
        vec![0],
        vec![0x80; 5],
    ])
    .collect();
    let rules = rules();
    let mut dice = Dice(99);
    for round in 0..if cfg!(debug_assertions) { 20 } else { 400 } {
        rules.forget_values();
        let (cols, rows) = (
            [1, 2, 7, 40, 133][dice.roll(5)],
            [1, 2, 9, 30][dice.roll(4)],
        );
        let mut masker = Masker::new(rules.clone(), cols, rows);
        let (mut length, mut out, mut now) = (0, 0, 0);
        let mut events = 0;
        let mut keep = |_, event| {
            events += 1;
            if let Event::Output(bytes) | Event::Paint { bytes, .. } = event {
                out += bytes.len();
            }
        };
        for _ in 0..60 {
            let mut bytes = Vec::new();
            for _ in 0..dice.roll(40) {
                let piece = &pieces[dice.roll(pieces.len())];
                bytes.extend_from_slice(&piece[..=dice.roll(piece.len())]);
            }
            length += bytes.len();
            now += dice.roll(900) as u64;
            masker.push(
                Moment(now),
                match dice.roll(20) {
                    0 => Event::Paint {
                        reason: PaintReason::Redrawn,
                        bytes,
                    },
                    _ => Event::Output(bytes),
                },
            );
            if dice.roll(15) == 0 {
                masker.push(
                    Moment(now),
                    Event::Size {
                        cols: dice.roll(300) as u16,
                        rows: dice.roll(90) as u16,
                    },
                );
                masker.push(
                    Moment(now),
                    Event::Title(
                        String::from_utf8_lossy(&pieces[dice.roll(pieces.len())]).into_owned(),
                    ),
                );
            }
            masker.poll(Moment(now), &mut keep);
        }
        masker.finish(&mut keep);
        // Only a QR code changes lengths, and none is in here.
        assert_eq!(out, length, "round {round}");
        assert!(events >= 60);
    }
}
