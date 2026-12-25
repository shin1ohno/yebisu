//! Whatever of a record is not imported is told: as a fact, or in the pass.

use super::{
    test_support::{
        Home, Kept, SESSION, StandIn, THREAD, answer, codex_header, codex_row, dated, ok, rollout,
        some, typed, whole,
    },
    *,
};
use serde_json::json;
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    time::{Duration, SystemTime},
};

fn main_file(home: &Home) -> PathBuf {
    home.claude(&format!("{SESSION}.jsonl"))
}

fn human(kept: &Kept) -> Vec<&str> {
    kept.texts(Voice::Human)
}

fn undated(text: &str) -> String {
    format!(
        "{}\n",
        json!({ "type": "user", "message": { "content": text } })
    )
}

#[test]
fn a_long_first_line_does_not_hide_the_rest() {
    let home = Home::new();
    let long = format!("{{\"x\":\"{}\"}}\n", "a".repeat(lines::MAX_LINE));
    home.write(
        &main_file(&home),
        [&*long, &typed(1, "one"), &typed(2, "two")].concat(),
    );
    let mut kept = Kept::default();
    let pass = home.pass(&mut kept);
    assert_eq!((pass.too_long, pass.rows), (1, 3));
    assert_eq!(human(&kept), ["one", "two"]);
    assert_eq!(kept.unread(), [(0, Some(long.len() as u64))]);
    // It is dated by its first date, as any other record.
    assert_eq!(kept.begun[0].1.created, Moment(1_797_760_801_500));
}

#[test]
fn a_record_without_dates_gets_that_of_its_file() {
    let home = Home::new();
    let path = main_file(&home);
    let garbage = "{\"type\":\"user\",\"mess\n";
    home.write(&path, [garbage, &undated("no date")].concat());
    let mark = |path: &Path| ok(ok(fs::metadata(path)).modified());
    let moment = ok(mark(&path).duration_since(SystemTime::UNIX_EPOCH)).as_millis() as u64;
    let mut kept = Kept::default();
    // Not while somebody may still be writing the line that has one.
    dated(&path, SystemTime::now());
    assert_eq!((home.pass(&mut kept).lines, kept.begun.len()), (0, 0));
    dated(
        &path,
        SystemTime::UNIX_EPOCH + Duration::from_millis(moment),
    );
    let pass = home.pass(&mut kept);
    assert_eq!((pass.damaged, human(&kept)), (1, vec!["no date"]));
    assert_eq!(kept.begun[0].1.created, Moment(moment));
    assert_eq!(kept.lines[0].1.place.at, Moment(moment));
    assert_eq!(kept.unread(), [(0, Some(garbage.len() as u64))]);
    // It goes on as the same record.
    home.append(&path, &typed(1, "dated"));
    home.pass(&mut kept);
    assert_eq!((human(&kept).len(), kept.forgotten.len()), (2, 0));
}

#[test]
fn a_wrong_file_date_hides_nothing() {
    let home = Home::new();
    let path = main_file(&home);
    home.write(&path, [typed(1, "one"), typed(2, "two")].concat());
    // Restored from a backup that did not keep dates, or by a wrong clock.
    dated(
        &path,
        SystemTime::UNIX_EPOCH + Duration::from_secs(1_577_836_800),
    );
    let mut kept = Kept::default();
    home.pass(&mut kept);
    assert_eq!(human(&kept), ["one", "two"]);
    let seconds: Vec<_> = kept.lines.iter().map(|(_, line)| line.place.at.0).collect();
    assert_eq!(seconds, [1_797_760_801_500, 1_797_760_802_500]);

    // Its lines are from the future: they are imported, but not believed.
    let path = home.claude("-work/later.jsonl");
    home.write(&path, typed(3, "later").replace("2026-", "2999-"));
    home.pass(&mut kept);
    let (_, line) = some(kept.lines.last());
    assert_eq!(line.text, "later");
    assert!(line.place.at < now());
}

#[test]
fn a_last_line_without_an_end_is_told_when_nobody_writes_it() {
    let home = Home::new();
    let path = main_file(&home);
    let (one, two) = (typed(1, "one"), typed(2, "two"));
    let (half, rest) = two.split_at(60);
    home.write(&path, [&one, half].concat());
    dated(&path, SystemTime::now());
    let mut importer = home.importer();
    let mut kept = Kept::default();
    let mut pass = |kept: &mut Kept| ok(importer.pass(&StandIn, kept, whole()));
    assert_eq!(pass(&mut kept).read, 1);
    assert_eq!((human(&kept), kept.unread()), (vec!["one"], vec![]));
    // It waits, without telling the receiver to begin over and over.
    assert_eq!((pass(&mut kept).read, kept.begun.len()), (0, 1));
    dated(&path, SystemTime::now() - Duration::from_secs(60));
    assert_eq!(pass(&mut kept).damaged, 1);
    let at = one.len() as u64;
    assert_eq!(kept.unread(), [(at, Some(half.len() as u64))]);
    assert_eq!(pass(&mut kept).read, 0);
    // The writer was only slow.
    home.append(&path, rest.trim_end());
    pass(&mut kept);
    assert_eq!((human(&kept), kept.unread()), (vec!["one", "two"], vec![]));
    let before = kept.facts.clone();
    home.append(&path, &["\n", &typed(3, "three")].concat());
    pass(&mut kept);
    assert_eq!(human(&kept), ["one", "two", "three"]);
    // The second line was read twice, and counts once.
    assert_eq!(kept.facts[..2], before);
    let mut once = Kept::default();
    let other = Home::new();
    other.write(&main_file(&other), ok(fs::read(&path)));
    other.pass(&mut once);
    assert_eq!((kept.lines, kept.facts), (once.lines, once.facts));
}

#[test]
fn a_last_line_without_an_end_is_told_when_only_time_has_passed() {
    let home = Home::new();
    let path = main_file(&home);
    home.write(&path, [&typed(1, "one"), "{\"type\":\"us"].concat());
    // Its writer was killed 9 seconds ago; at 10 the line counts as left.
    let killed = SystemTime::now() - Duration::from_secs(9);
    dated(&path, killed);
    let mut importer = home.importer();
    let mut kept = Kept::default();
    ok(importer.pass(&StandIn, &mut kept, whole()));
    assert_eq!(human(&kept), ["one"]);
    while ok(killed.elapsed()) < Duration::from_millis(10_100) {
        std::thread::sleep(Duration::from_millis(50));
    }
    ok(importer.pass(&StandIn, &mut kept, whole()));
    assert_eq!(kept.unread().len(), 1);
}

#[test]
fn a_last_line_that_is_read_twice_counts_once() {
    let said = json!([{ "type": "text", "text": "done" }]);
    let rows = [
        typed(1, "one"),
        answer(2, Some("end_turn"), said),
        typed(3, "two"),
    ];
    let home = Home::new();
    let path = main_file(&home);
    let whole = rows.concat();
    let cut = rows[0].len() + rows[1].len() - 1;
    home.write(&path, &whole[..cut]);
    let mut kept = Kept::default();
    home.pass(&mut kept);
    let is_end = |fact: &&Fact| matches!(fact.kind, FactKind::TurnEnded { turn: 1, .. });
    assert_eq!(kept.facts.iter().filter(is_end).count(), 1);
    home.append(&path, &whole[cut..]);
    home.pass(&mut kept);
    let mut once = Kept::default();
    let other = Home::new();
    other.write(&main_file(&other), &whole);
    other.pass(&mut once);
    assert_eq!((kept.lines, kept.facts), (once.lines, once.facts));
}

#[test]
fn a_long_last_line_without_an_end_is_told() {
    let home = Home::new();
    let one = typed(1, "one");
    let long = "a".repeat(lines::MAX_LINE + 1000);
    home.write(&main_file(&home), [&one, "{\"x\":\"", &long].concat());
    let output = home.claude(&format!("{SESSION}/tool-results/a.json"));
    home.write(&output, format!("first\n{long}"));
    let mut kept = Kept::default();
    let pass = home.pass(&mut kept);
    assert_eq!((pass.too_long, pass.damaged), (2, 0));
    let size = long.len() as u64;
    assert_eq!(
        kept.unread(),
        [(one.len() as u64, Some(size + 6)), (6, Some(size))]
    );
    assert_eq!(kept.texts(Voice::ToolOutput), ["first"]);
    assert_eq!(home.pass(&mut kept).read, 0);
}

fn say(second: u32, text: &str) -> String {
    let message = json!({ "type": "message", "role": "user", "content": text });
    codex_row("response_item", second, message)
}

#[test]
fn an_archive_that_breaks_off_is_told_where() {
    let home = Home::new();
    let rows: Vec<String> = (0..6000)
        .map(|n| say(n % 60, &format!("text {n}")))
        .collect();
    let content = [codex_header(), rows.concat()].concat();
    let whole = ok(zstd::encode_all(content.as_bytes(), 3));
    let path = home.codex(&format!("{}.zst", rollout("sessions")));
    home.write(&path, &whole[..whole.len() * 9 / 10]);
    let mut kept = Kept::default();
    let first = home.pass(&mut kept);
    assert_eq!((first.unreadable, first.damaged), (1, 0));
    let count = human(&kept).len();
    assert!(count > 1000 && count < 6000, "{count}");
    let end = codex_header().len() + rows[..count].concat().len();
    assert_eq!(kept.unread(), [(end as u64, None)]);
    let again = home.pass(&mut kept);
    assert_eq!((again.read, again.unreadable), (0, 0));

    // Damaged from the start: nothing says whose words are lost, or when.
    let other = THREAD.replace("0199", "0200");
    let path = home.codex(&format!(
        "{}.zst",
        rollout("sessions").replace(THREAD, &other)
    ));
    home.write(&path, "not an archive at all, but a file nevertheless");
    let mut lost = Kept::default();
    let first = home.pass(&mut lost);
    assert_eq!((first.unreadable, lost.begun.len()), (1, 1));
    assert_eq!(lost.begun[0].1.address, other);
    assert_eq!(lost.unread(), [(0, None)]);
    let again = home.pass(&mut lost);
    assert_eq!((again.read, again.unreadable), (0, 0));
    // It was repaired.
    let header = codex_header().replace(THREAD, &other);
    let content = [header, say(1, "found")].concat();
    home.write(&path, ok(zstd::encode_all(content.as_bytes(), 3)));
    home.pass(&mut lost);
    assert_eq!((human(&lost), lost.unread()), (vec!["found"], vec![]));
}

/// Says nothing when the test runs as root, who can read everything.
#[test]
fn a_file_that_cannot_be_opened_is_told_once() {
    let home = Home::new();
    let path = main_file(&home);
    home.write(&path, typed(1, "one"));
    let set = |mode| ok(fs::set_permissions(&path, PermissionsExt::from_mode(mode)));
    let mut kept = Kept::default();
    set(0o000);
    if fs::File::open(&path).is_ok() {
        return;
    }
    let size = typed(1, "one").len() as u64;
    assert_eq!(home.pass(&mut kept).unreadable, 1);
    assert_eq!(
        (kept.begun.len(), kept.unread()),
        (1, vec![(0, Some(size))])
    );
    assert_eq!((home.pass(&mut kept).unreadable, kept.begun.len()), (1, 1));
    set(0o600);
    home.pass(&mut kept);
    assert_eq!((human(&kept), kept.unread()), (vec!["one"], vec![]));
    // Closed again after it grew.
    home.append(&path, &typed(2, "two"));
    set(0o000);
    home.pass(&mut kept);
    assert_eq!(
        (human(&kept), kept.unread()),
        (vec!["one"], vec![(size, Some(size))])
    );
    set(0o600);
    home.pass(&mut kept);
    assert_eq!((human(&kept), kept.unread()), (vec!["one", "two"], vec![]));
}

/// Says nothing when the test runs as root, who can read everything.
#[test]
fn one_agents_closed_directory_does_not_stop_the_other() {
    let home = Home::new();
    home.write(&main_file(&home), typed(1, "one"));
    home.write(&home.codex(&rollout("sessions")), codex_header());
    let mut kept = Kept::default();
    let set = |mode| {
        ok(fs::set_permissions(
            home.codex(""),
            PermissionsExt::from_mode(mode),
        ))
    };
    set(0o000);
    let is_closed = fs::read_dir(home.codex("")).is_err();
    let pass = home.pass(&mut kept);
    set(0o700);
    assert_eq!(human(&kept), ["one"]);
    assert_eq!(pass.unseen, u64::from(is_closed));
}

#[test]
fn a_file_removed_before_its_end_is_counted() {
    let home = Home::new();
    let path = main_file(&home);
    home.write(&path, (0..50).map(|n| typed(n, "text")).collect::<String>());
    let mut importer = home.importer();
    let mut kept = Kept::default();
    let pace = Pace {
        bytes: 1000,
        rest: 0.0,
    };
    assert!(ok(importer.pass(&StandIn, &mut kept, pace)).more);
    let content = ok(fs::read(&path));
    ok(fs::remove_file(&path));
    let lost: Vec<_> = (0..4)
        .map(|_| ok(importer.pass(&StandIn, &mut kept, whole())).lost)
        .collect();
    assert_eq!(lost, [0, 0, 1, 0]);
    // It comes back as it was, and what was not read is still new.
    home.write(&path, content);
    ok(importer.pass(&StandIn, &mut kept, whole()));
    assert_eq!(human(&kept).len(), 50);
}

#[test]
fn an_edit_that_keeps_the_size_is_followed() {
    let home = Home::new();
    let path = main_file(&home);
    // Far from both ends, which are compared in any case.
    let far = "q".repeat(1_200_000);
    let padded = |text: &str| {
        let rows = [typed(1, &"p".repeat(3000)), typed(2, text), typed(3, &far)];
        rows.concat()
    };
    home.write(&path, padded("a secret"));
    let mut kept = Kept::default();
    home.pass(&mut kept);
    let count = kept.lines.len();
    // In place, as an editor of bytes does it.
    ok(fs::write(&path, padded("********")));
    home.pass(&mut kept);
    assert!(!kept.everything().contains("a secret") && human(&kept).contains(&"********"));
    // By another file in its place, which is longer too.
    let edited = [&*padded("--------"), &typed(4, "more")].concat();
    home.write(&home.path().join("edited"), edited);
    ok(fs::rename(home.path().join("edited"), &path));
    home.pass(&mut kept);
    assert_eq!(kept.lines.len(), count + 1);
    assert!(human(&kept).contains(&"--------"));
    // A new date alone changes nothing.
    dated(&path, SystemTime::now() - Duration::from_secs(30));
    let pass = home.pass(&mut kept);
    assert_eq!((pass.read, pass.rows, kept.lines.len()), (1, 0, count + 1));
}
