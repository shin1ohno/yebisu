use super::*;

const MINUTE: u64 = 60_000;
/// 07:00 of some day.
const MORNING: Moment = Moment(1_798_182_000_000);

fn before(ms: u64) -> Moment {
    back(MORNING, ms)
}

#[test]
fn last_night_starts_at_the_last_touch_before_the_long_pause() {
    let mut used = Use::default();
    for minutes in [600, 540, 460] {
        used.touched(before(minutes * MINUTE));
    }
    used.touched(MORNING);
    assert_eq!(used.left(MORNING), before(460 * MINUTE));
    assert!(used.knows(MORNING));
    // A second look at nine, after a short pause, is about the same night.
    let nine = MORNING.plus(120 * MINUTE - 1);
    used.touched(nine);
    assert_eq!(used.left(nine), before(460 * MINUTE));
}

#[test]
fn the_report_is_ready_before_the_first_touch() {
    let mut used = Use::default();
    used.touched(before(8 * HOUR_MS));
    assert_eq!(used.left(MORNING), before(8 * HOUR_MS));
}

#[test]
fn it_never_reaches_back_more_than_a_day() {
    let day = before(MOST_MS);
    assert_eq!(Use::default().left(MORNING), day);
    assert!(!Use::default().knows(MORNING));
    let mut used = Use::default();
    used.touched(before(70 * HOUR_MS));
    used.touched(MORNING);
    assert_eq!(used.left(MORNING), day);
    // The night before last is no longer last night.
    let mut old = Use::default();
    old.touched(before(40 * HOUR_MS));
    old.touched(before(30 * HOUR_MS));
    for hour in 0..=30 {
        old.touched(before((30 - hour) * HOUR_MS));
    }
    assert_eq!(old.left(MORNING), day);
    // A clock that was wrong does not make a period that ends before it starts.
    let mut ahead = Use::default();
    ahead.touched(MORNING.plus(MOST_MS));
    ahead.touched(MORNING.plus(2 * MOST_MS));
    assert_eq!(ahead.left(MORNING), day);
}

#[test]
fn chosen_hours_end_now() {
    for (period, hours) in [
        (Period::Hours(3), 3),
        (Period::Hours(12), 12),
        (Period::Hours(24), 24),
    ] {
        assert_eq!(
            period.bounds(&Use::default(), MORNING),
            (before(hours * HOUR_MS), MORNING)
        );
        assert!(period.label().starts_with(&hours.to_string()));
    }
}

#[test]
fn the_diary_survives_a_restart_and_a_broken_file() {
    let root = std::env::temp_dir().join(format!("yebisu-night-use-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(load(&root), Use::default());
    let mut evening = Diary::at(root.clone());
    assert_eq!(evening.unread().as_deref(), Some(root.as_path()));
    assert_eq!(evening.unread(), None, "read once");
    let (path, used) = evening
        .touched(before(9 * HOUR_MS))
        .unwrap_or_else(|| panic!("the first use is written"));
    save(&path, used).unwrap_or_else(|e| panic!("{e}"));
    assert!(evening.touched(before(9 * HOUR_MS).plus(5_000)).is_none());

    // The next morning the app was started anew and touched before the file
    // was read.
    let mut morning = Diary::at(root.clone());
    let _ = morning.touched(MORNING);
    morning.loaded(load(&root));
    assert_eq!(morning.used.left(MORNING), before(9 * HOUR_MS));

    std::fs::write(root.join(FILE), "{\"last\":\"x\",\"away\":[9,3]}")
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(load(&root), Use::default());
    std::fs::remove_dir_all(root).unwrap_or_else(|e| panic!("{e}"));
}
