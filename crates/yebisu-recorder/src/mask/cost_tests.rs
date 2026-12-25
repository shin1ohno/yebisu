//! Output that once took the masker minutes: the time grows with the length of
//! the output, not with its square.

use super::{leak::Planted, tests::rules, *};
use std::time::Instant;

/// Seconds of processor time that each flood may take: several times what it
/// takes on a busy host, and less than it took when every byte was searched
/// for among all that waited.
const LIMIT: f64 = if cfg!(debug_assertions) { 60.0 } else { 5.0 };

/// Seconds this thread was on a processor; other work does not count. The
/// clock elsewhere than on Linux.
fn busy(since: Instant) -> f64 {
    let stat = std::fs::read_to_string("/proc/thread-self/schedstat").ok();
    stat.and_then(|stat| stat.split(' ').next()?.parse::<f64>().ok())
        .map_or(since.elapsed().as_secs_f64(), |nanoseconds| {
            nanoseconds / 1e9
        })
}

fn token(number: usize) -> String {
    const LETTERS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
    let mut state = number as u64 + 1;
    let letters = (0..36).map(|_| {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        char::from(LETTERS[(state >> 40) as usize % LETTERS.len()])
    });
    "ghp_".chars().chain(letters).collect()
}

/// Plays `events` within one second; the answer is what comes out.
fn flood(events: Vec<Event>) -> Vec<(Moment, Event)> {
    let mut masker = Masker::new(rules(), 200, 50);
    let start = Instant::now();
    let before = busy(start);
    let (mut out, count) = (Vec::new(), events.len() as u64);
    for (at, event) in (0..).zip(events) {
        let now = Moment(at * 1_000 / count);
        masker.push(now, event);
        masker.poll(now, &mut |at, event| out.push((at, event)));
        assert!(masker.weight() < 32 << 20);
    }
    masker.finish(&mut |at, event| out.push((at, event)));
    let took = busy(start) - before;
    assert!(took < LIMIT, "{took} seconds");
    out
}

#[test]
fn a_flood_of_titles_with_a_token_each() {
    let titles = |at| Event::Title(format!("deploy {}", token(at)));
    let out = flood((0..2_000).map(titles).collect());
    for (at, (_, event)) in out.iter().enumerate() {
        assert_eq!(
            event,
            &Event::Title(format!("deploy {}", "*".repeat(40))),
            "{at}"
        );
    }
}

#[test]
fn rows_of_tokens_written_again_in_any_order() {
    let rows = (0..2_400).map(|at| format!("\x1b[{};1H\x1b[K{}", 1 + at * 29 % 50, token(at)));
    let out = flood(vec![Event::Output(rows.collect::<String>().into_bytes())]);
    let leaks = Planted::new([token(1), token(1_200), token(2_399)]).in_events(200, 50, &out);
    assert_eq!(leaks, Vec::new());
}

#[test]
fn a_log_below_a_line_that_stays() {
    let mut text = "\x1b[1;1Hstays\x1b[2;50r\x1b[50;1H".to_owned();
    for at in 0..1_500 {
        text += &format!("{} {}\r\n", token(2 * at), token(2 * at + 1));
    }
    let events = text.as_bytes().chunks(4 << 10);
    let out = flood(events.map(|part| Event::Output(part.to_vec())).collect());
    let leaks = Planted::new([token(1), token(2_000), token(2_999)]).in_events(200, 50, &out);
    assert_eq!(leaks, Vec::new());
}

#[test]
fn what_waits_is_not_searched_for_every_few_bytes() {
    // The first line stays, so nothing before it ever leaves the screen.
    let mut masker = Masker::new(rules(), 80, 24);
    masker.push(Moment(0), Event::Output(b"\x1b[?1049h\x1b[Hstays".to_vec()));
    let frame = b"\x1b[5;1Hwords and more words".repeat(4 << 10);
    while masker.weight() <= CROWDED {
        masker.push(Moment(1), Event::Output(frame.clone()));
    }
    let mut looks = |bytes: usize| {
        masker.push(Moment(1), Event::Output(b"\x1b[7;1Hx".repeat(bytes / 7)));
        masker.poll(Moment(1), &mut |_, _| {});
        masker.unseen == 0
    };
    assert!(looks(7), "the first look comes at once");
    assert!(!looks(7), "the next one does not");
    assert!(!looks(700));
    assert!(looks(LOOK + 7), "it comes when there is something to see");
}
