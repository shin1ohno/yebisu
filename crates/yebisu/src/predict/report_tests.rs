use super::*;

const MS: Duration = Duration::from_millis(1);

fn counters() -> Counters {
    let mut counters = Counters {
        keys: 12,
        drawn: 6,
        confirmed: 4,
        repaired: 1,
        withheld: 2,
        silent: 4,
        ..Counters::default()
    };
    counters.confirm_ms[3] = 3;
    counters.confirm_ms[BUCKETS_MS.len()] = 1;
    counters
}

#[test]
fn the_report_is_plain_lines_of_counts_and_times() {
    let mut report = Report::default();
    // Two of the keys were barriers; one more was typed unseen.
    report.tally.add(&Tally::new(counters(), 2, 1));
    report.ready.record(MS);
    report.painted.record(6 * MS);
    assert_eq!(
        report.text(true, false, Duration::from_secs(3_700)),
        "Typing since the app started, 61 min\n\
         Keys: 11\n\
         Shown at once: 6\n\
         Confirmed: 4\n\
         Corrected: 1\n\
         Held back, echo not proven: 2\n\
         Not guessed: 3\n\
         Time to confirm: p50 ≤ 100 ms, p95 > 3200 ms\n\
         Key to ready to draw: p50 1.0 ms, p95 1.0 ms, max 1.0 ms\n\
         Key to end of paint: p50 6.0 ms, p95 6.0 ms, max 6.0 ms\n\
         The screen lights up one refresh after the end of paint."
    );
}

#[test]
fn nothing_typed_and_a_switched_off_setting_say_so() {
    let text = Report::default().text(false, true, Duration::ZERO);
    assert!(text.starts_with("Typing since Reset, 0 min\nShow typing at once is off.\nKeys: 0\n"));
    assert!(text.contains("Time to confirm: p50 –, p95 –\n"), "{text}");
}

/// Views add only what is new, so a view that goes away takes nothing along.
#[test]
fn views_add_up_without_counting_twice() {
    let mut total = Tally::default();
    let first = Tally::new(counters(), 0, 0);
    total.add(&first.since(&Tally::default()));
    total.add(&first.since(&first));
    assert_eq!(total, first);
    total.add(&first);
    assert_eq!((total.keys, total.confirm_ms[3]), (24, 6));
}
