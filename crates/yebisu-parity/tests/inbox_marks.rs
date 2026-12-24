//! Read marks across restarts, and their file.
use std::collections::BTreeSet;
use yebisu_parity::inbox::{
    AgentKey, Batch, Effect, Group, Herdr, Inbox, MAX_MARKS_FILE, ReadMark, ReadMarks, Report, Word,
};
use yebisu_parity::{Error, Result};

fn key(herdr: Herdr, pane: &str) -> AgentKey {
    AgentKey {
        host: "mac".into(),
        herdr,
        pane: pane.into(),
    }
}

fn list(epoch: &str, reports: Vec<Report>) -> Batch {
    Batch {
        host: "mac".into(),
        herdr: reports.first().map_or(Herdr::Two, |r| r.key.herdr),
        epoch: epoch.into(),
        now_ms: 1,
        complete: true,
        reports,
    }
}

fn two(word: Word, turn: Option<u64>, seen: Option<u64>) -> Vec<Report> {
    let mut report = Report::new(key(Herdr::Two, "t7"), word);
    report.turn = turn;
    report.seen_turn = seen;
    vec![report]
}

fn one(word: Word, seq: u64) -> Vec<Report> {
    let mut report = Report::new(key(Herdr::One, "p1"), word);
    report.seq = seq;
    vec![report]
}

fn observe(inbox: &mut Inbox, epoch: &str, reports: Vec<Report>) -> Vec<Effect> {
    inbox.observe(list(epoch, reports), &BTreeSet::new())
}

/// The app closed and opened again: only the file is left.
fn restart(inbox: &Inbox) -> Result<Inbox> {
    let bytes = inbox.marks().encode()?;
    let mut next = Inbox::default();
    next.restore(ReadMarks::decode(&bytes)?);
    Ok(next)
}

/// The file as JSON.
fn json(inbox: &Inbox) -> Result<serde_json::Value> {
    serde_json::from_slice(&inbox.marks().encode()?).map_err(|_| Error::Invalid("JSON"))
}

fn group(inbox: &Inbox) -> Option<Group> {
    inbox
        .sections(&|_| None, &|_| 0)
        .first()
        .map(|(group, _)| *group)
}

fn marks(inbox: &Inbox) -> Vec<ReadMark> {
    inbox.marks().iter().cloned().collect()
}

#[test]
fn herdr_1_marks_survive_a_restart_for_the_same_change() -> Result<()> {
    let mut inbox = Inbox::default();
    observe(&mut inbox, "boot-a", one(Word::Done, 9));
    inbox.mark_read(&key(Herdr::One, "p1"));
    assert_eq!(
        marks(&inbox),
        [ReadMark {
            key: key(Herdr::One, "p1"),
            epoch: "boot-a".into(),
            seq: 9,
            turn: None,
            label: None,
            unread: false,
        }]
    );
    let mut next = restart(&inbox)?;
    assert_eq!(observe(&mut next, "boot-a", one(Word::Done, 9)), []);
    assert_eq!(group(&next), Some(Group::Idle));

    // Finished again while the app was closed.
    let mut next = restart(&inbox)?;
    let effects = observe(&mut next, "boot-a", one(Word::Done, 11));
    assert_eq!(effects, [Effect::Save]);
    assert_eq!(group(&next), Some(Group::Done));
    assert_eq!(marks(&next), []);
    Ok(())
}

#[test]
fn a_new_epoch_clears_the_marks_of_its_host() -> Result<()> {
    let mut inbox = Inbox::default();
    observe(&mut inbox, "boot-a", one(Word::Done, 9));
    inbox.mark_read(&key(Herdr::One, "p1"));
    let mut next = restart(&inbox)?;
    let effects = observe(&mut next, "boot-b", one(Word::Done, 9));
    assert_eq!(effects, [Effect::Save]);
    assert_eq!(group(&next), Some(Group::Done));
    assert_eq!(marks(&next), []);
    Ok(())
}

#[test]
fn turns_finished_while_the_app_was_closed_are_unread() -> Result<()> {
    let mut inbox = Inbox::default();
    let effects = observe(&mut inbox, "a", two(Word::Idle, Some(5), None));
    assert_eq!(effects, [Effect::Save]);
    let mut same = restart(&inbox)?;
    assert_eq!(observe(&mut same, "a", two(Word::Idle, Some(5), None)), []);
    assert_eq!(group(&same), Some(Group::Idle));
    let mut later = restart(&inbox)?;
    observe(&mut later, "a", two(Word::Idle, Some(7), None));
    assert_eq!(group(&later), Some(Group::Done));
    Ok(())
}

#[test]
fn the_label_needs_no_mark_here() {
    let mut inbox = Inbox::default();
    assert_eq!(
        observe(&mut inbox, "a", two(Word::Idle, Some(5), Some(4))),
        []
    );
    assert_eq!(marks(&inbox), []);
    // Kept only until the core has the label.
    inbox.mark_read(&key(Herdr::Two, "t7"));
    assert_eq!(marks(&inbox)[0].turn, Some(5));
    assert_eq!(marks(&inbox)[0].label, Some(4));
    let answer = observe(&mut inbox, "a", two(Word::Idle, Some(5), Some(5)));
    assert_eq!(answer, [Effect::Save]);
    assert_eq!(marks(&inbox), []);
}

#[test]
fn a_write_the_core_never_took_still_counts_here_after_a_restart() -> Result<()> {
    let mut inbox = Inbox::default();
    observe(&mut inbox, "a", two(Word::Idle, Some(5), Some(4)));
    inbox.mark_read(&key(Herdr::Two, "t7"));
    let mut next = restart(&inbox)?;
    observe(&mut next, "a", two(Word::Idle, Some(5), Some(4)));
    assert_eq!(group(&next), Some(Group::Idle));
    // Someone else wrote since then: their value decides.
    let mut next = restart(&inbox)?;
    observe(&mut next, "a", two(Word::Idle, Some(5), Some(3)));
    assert_eq!(group(&next), Some(Group::Done));
    assert_eq!(marks(&next), []);
    Ok(())
}

#[test]
fn a_finish_without_turns_stays_unread_over_a_restart() -> Result<()> {
    let mut inbox = Inbox::default();
    observe(&mut inbox, "a", two(Word::Working, None, None));
    assert_eq!(marks(&inbox), []);
    let effects = observe(&mut inbox, "a", two(Word::Idle, None, None));
    assert_eq!(effects.last(), Some(&Effect::Save));
    let mut next = restart(&inbox)?;
    assert_eq!(observe(&mut next, "a", two(Word::Idle, None, None)), []);
    assert_eq!(group(&next), Some(Group::Done));
    Ok(())
}

#[test]
fn a_known_turn_is_kept_while_a_list_has_no_turns() -> Result<()> {
    let mut inbox = Inbox::default();
    observe(&mut inbox, "a", two(Word::Idle, Some(5), None));
    let mut next = restart(&inbox)?;
    observe(&mut next, "a", two(Word::Idle, None, None));
    assert_eq!(group(&next), Some(Group::Idle));
    observe(&mut next, "a", two(Word::Idle, Some(6), None));
    assert_eq!(group(&next), Some(Group::Done));
    Ok(())
}

#[test]
fn a_closed_pane_loses_its_mark_but_an_empty_list_proves_nothing() -> Result<()> {
    let mut inbox = Inbox::default();
    let mut both = two(Word::Idle, Some(5), None);
    let mut other = Report::new(key(Herdr::Two, "t8"), Word::Idle);
    other.turn = Some(2);
    both.push(other);
    observe(&mut inbox, "a", both);
    let mut next = restart(&inbox)?;
    // Right after a start a core can list nothing yet.
    assert_eq!(observe(&mut next, "a", vec![]), []);
    assert_eq!(marks(&next).len(), 2);
    let effects = observe(&mut next, "a", two(Word::Idle, Some(6), None));
    assert_eq!(effects, [Effect::Save]);
    assert_eq!(group(&next), Some(Group::Done));
    let left: Vec<_> = marks(&next).into_iter().map(|m| m.key.pane).collect();
    assert_eq!(left, ["t7"]);
    Ok(())
}

#[test]
fn agents_of_an_empty_first_list_are_not_news() {
    let mut inbox = Inbox::default();
    observe(&mut inbox, "a", vec![]);
    let effects = observe(&mut inbox, "a", two(Word::Blocked, Some(5), Some(5)));
    assert_eq!(effects, []);
}

#[test]
fn a_deleted_host_loses_its_marks() -> Result<()> {
    let mut inbox = Inbox::default();
    observe(&mut inbox, "a", two(Word::Idle, Some(5), None));
    observe(&mut inbox, "b", one(Word::Done, 9));
    inbox.mark_read(&key(Herdr::One, "p1"));
    assert_eq!(inbox.forget("mac", Herdr::Two), [Effect::Save]);
    let left: Vec<_> = marks(&inbox).into_iter().map(|m| m.key.herdr).collect();
    assert_eq!(left, [Herdr::One]);
    // Also when it was never listed since the start.
    let mut next = restart(&inbox)?;
    assert_eq!(next.forget("mac", Herdr::One), [Effect::Save]);
    assert_eq!(marks(&next), []);
    assert_eq!(next.forget("mac", Herdr::One), []);
    Ok(())
}

#[test]
fn marks_read_late_do_not_replace_what_happened_here() -> Result<()> {
    let mut inbox = Inbox::default();
    observe(&mut inbox, "a", two(Word::Idle, Some(5), None));
    let file = restart(&inbox)?.marks().clone();
    let mut late = Inbox::default();
    observe(&mut late, "a", two(Word::Idle, Some(9), None));
    late.restore(file);
    assert_eq!(marks(&late)[0].turn, Some(9));
    observe(&mut late, "a", two(Word::Idle, Some(9), None));
    assert_eq!(group(&late), Some(Group::Idle));
    Ok(())
}

#[test]
fn marks_read_late_for_an_older_daemon_are_dropped() {
    let mut inbox = Inbox::default();
    observe(&mut inbox, "a", two(Word::Idle, Some(5), None));
    let file = inbox.marks().clone();
    let mut late = Inbox::default();
    let mut other = two(Word::Idle, Some(1), Some(1));
    other[0].key.pane = "t8".into();
    observe(&mut late, "b", other);
    late.restore(file);
    assert_eq!(marks(&late), []);
}

#[test]
fn an_unknown_epoch_is_never_written() -> Result<()> {
    let mut inbox = Inbox::default();
    observe(&mut inbox, "", two(Word::Idle, Some(5), None));
    observe(&mut inbox, "", two(Word::Idle, Some(6), None));
    assert_eq!(group(&inbox), Some(Group::Done));
    assert_eq!(restart(&inbox)?.marks().iter().count(), 0);
    Ok(())
}

#[test]
fn the_file_is_small_versioned_json() -> Result<()> {
    let mut inbox = Inbox::default();
    observe(&mut inbox, "a", two(Word::Idle, Some(5), None));
    assert_eq!(
        json(&inbox)?,
        serde_json::json!({
            "version": 1,
            "marks": [{"host": "mac", "herdr": 2, "pane": "t7", "epoch": "a", "turn": 5}],
        })
    );
    let none = ReadMarks::default().encode()?;
    let none = ReadMarks::decode(&none)?;
    assert_eq!(none, ReadMarks::default());
    Ok(())
}

#[test]
fn every_field_comes_back() -> Result<()> {
    let text = r#"{"version":1,"marks":[
        {"host":"mac","herdr":1,"pane":"w1:p1","epoch":"b","seq":18446744073709551615,"unread":true},
        {"host":"ホスト","herdr":2,"pane":"work\u0000t1","epoch":"c","turn":0,"label":3}]}"#;
    let file = ReadMarks::decode(text.as_bytes())?;
    let again = ReadMarks::decode(&file.encode()?)?;
    assert_eq!(file, again);
    let got: Vec<_> = again.iter().cloned().collect();
    assert_eq!(
        got,
        [
            ReadMark {
                key: key(Herdr::One, "w1:p1"),
                epoch: "b".into(),
                seq: u64::MAX,
                turn: None,
                label: None,
                unread: true,
            },
            ReadMark {
                key: AgentKey {
                    host: "ホスト".into(),
                    herdr: Herdr::Two,
                    pane: "work\0t1".into(),
                },
                epoch: "c".into(),
                seq: 0,
                turn: Some(0),
                label: Some(3),
                unread: false,
            },
        ]
    );
    Ok(())
}

#[test]
fn fields_of_a_later_build_are_kept() -> Result<()> {
    let text = r#"{"version":1,"sort":"new","marks":[
        {"host":"mac","herdr":2,"pane":"t7","epoch":"a","turn":5,"note":{"by":["人"]}},
        {"host":"mac","herdr":2,"pane":"t8","epoch":"a","turn":5,"note":1}]}"#;
    let mut inbox = Inbox::default();
    inbox.restore(ReadMarks::decode(text.as_bytes())?);
    // A new mark of the same agent keeps them; a closed pane does not.
    observe(&mut inbox, "a", two(Word::Idle, Some(6), None));
    inbox.mark_read(&key(Herdr::Two, "t7"));
    assert_eq!(
        json(&inbox)?,
        serde_json::json!({
            "version": 1,
            "sort": "new",
            "marks": [{
                "host": "mac", "herdr": 2, "pane": "t7", "epoch": "a", "turn": 6,
                "note": {"by": ["人"]},
            }],
        })
    );
    Ok(())
}

#[test]
fn a_newer_file_is_refused() {
    for text in [
        r#"{"version":2,"marks":[]}"#,
        r#"{"version":99,"pages":{}}"#,
    ] {
        assert_eq!(ReadMarks::decode(text.as_bytes()), Err(Error::NewerVersion));
    }
}

#[test]
fn a_broken_file_is_refused() {
    let mark = r#"{"host":"mac","herdr":2,"pane":"t7","epoch":"a","turn":5}"#;
    let whole = |mark: &str| format!(r#"{{"version":1,"marks":[{mark}]}}"#);
    assert!(ReadMarks::decode(whole(mark).as_bytes()).is_ok());
    let long = "x".repeat(2_000);
    let deep = "[".repeat(100_000);
    let mut broken = vec![
        String::new(),
        "null".into(),
        "[]".into(),
        "{}".into(),
        deep,
        whole(mark).replace("}]}", "}]"),
        r#"{"version":0,"marks":[]}"#.into(),
        r#"{"version":"1","marks":[]}"#.into(),
        r#"{"version":-1,"marks":[]}"#.into(),
        r#"{"version":1}"#.into(),
        r#"{"version":1,"marks":{}}"#.into(),
        whole("7"),
    ];
    for (from, to) in [
        (r#""mac""#, r#""""#),
        (r#""mac""#, "7"),
        (r#""mac""#, &format!("\"{long}\"")),
        (r#""t7""#, r#""""#),
        (r#""t7""#, &format!("\"{long}\"")),
        (r#""a""#, r#""""#),
        (r#""a""#, &format!("\"{long}\"")),
        (r#""herdr":2"#, r#""herdr":3"#),
        (r#""herdr":2"#, r#""herdr":"2""#),
        (r#""turn":5"#, r#""turn":-5"#),
        (r#""turn":5"#, r#""turn":"5""#),
        (r#""turn":5"#, r#""label":1.5"#),
        (r#""turn":5"#, r#""seq":null"#),
        (r#""turn":5"#, r#""unread":1"#),
    ] {
        broken.push(whole(&mark.replace(from, to)));
    }
    for text in broken {
        let start: String = text.chars().take(90).collect();
        assert_eq!(
            ReadMarks::decode(text.as_bytes()),
            Err(Error::Invalid("read marks")),
            "{start}"
        );
    }
    assert_eq!(
        ReadMarks::decode(&[0xff, 0xfe]),
        Err(Error::Invalid("read marks"))
    );
}

#[test]
fn the_file_is_at_most_256_kib_both_ways() -> Result<()> {
    assert_eq!(MAX_MARKS_FILE, 256 * 1024);
    let too_large = Err(Error::TooLarge {
        what: "read marks",
        limit: MAX_MARKS_FILE,
    });
    let mut text = String::from(r#"{"version":1,"marks":[]}"#);
    text.push_str(&" ".repeat(MAX_MARKS_FILE - text.len()));
    assert!(ReadMarks::decode(text.as_bytes()).is_ok());
    // Written as this build writes it, so that both limits meet.
    let start = r#"{"marks":[],"pad":""#;
    let end = r#"","version":1}"#;
    let pad = "x".repeat(MAX_MARKS_FILE - start.len() - end.len());
    let full = format!("{start}{pad}{end}");
    let file = ReadMarks::decode(full.as_bytes())?;
    // The order of the keys depends on a feature that other crates turn on.
    let written = file.encode()?;
    assert_eq!(written.len(), MAX_MARKS_FILE);
    let json = |bytes: &[u8]| serde_json::from_slice::<serde_json::Value>(bytes).ok();
    assert_eq!(json(&written), json(full.as_bytes()));
    text.push(' ');
    assert_eq!(ReadMarks::decode(text.as_bytes()), too_large);
    Ok(())
}

#[test]
fn the_longest_names_come_back() -> Result<()> {
    let epoch = "e".repeat(256);
    let mut inbox = Inbox::default();
    let mut report = Report::new(key(Herdr::Two, &"p".repeat(1024)), Word::Idle);
    report.turn = Some(5);
    observe(&mut inbox, &epoch, vec![report.clone()]);
    let mut next = restart(&inbox)?;
    report.turn = Some(6);
    observe(&mut next, &epoch, vec![report]);
    assert_eq!(group(&next), Some(Group::Done));
    Ok(())
}

/// Has `count` agents of `host` with names of about `long` bytes read.
fn read_many(inbox: &mut Inbox, (host, herdr): (&str, Herdr), count: usize, long: usize) {
    let reports: Vec<_> = (0..count)
        .map(|at| {
            let pane = format!("{at:04}{}", "p".repeat(long));
            let mut report = Report::new(key(herdr, &pane), Word::Done);
            report.key.host = host.into();
            report.seq = 1;
            report.turn = Some(1);
            report
        })
        .collect();
    let all = reports.iter().map(|report| report.key.clone()).collect();
    let batch = Batch {
        host: host.into(),
        ..list("a", reports)
    };
    inbox.observe(batch, &all);
}

#[test]
fn one_host_with_huge_names_does_not_cost_the_others_their_marks() -> Result<()> {
    let mut inbox = Inbox::default();
    read_many(&mut inbox, ("a", Herdr::Two), 100, 10);
    // The Herdr that fills the file is not the other one of its host.
    read_many(&mut inbox, ("huge", Herdr::One), 1_000, 900);
    read_many(&mut inbox, ("huge", Herdr::Two), 100, 10);
    read_many(&mut inbox, ("z", Herdr::Two), 100, 10);
    // Marks of an unknown epoch take no room.
    let mut unknown = two(Word::Idle, Some(5), None);
    unknown[0].key.host = "unknown".into();
    let unknown = Batch {
        host: "unknown".into(),
        ..list("", unknown)
    };
    inbox.observe(unknown, &BTreeSet::new());
    let bytes = inbox.marks().encode()?;
    assert!(bytes.len() <= MAX_MARKS_FILE);
    // It is as full as it can be: one more of these marks does not fit.
    assert!(bytes.len() > MAX_MARKS_FILE - 1_100, "{}", bytes.len());
    let kept = ReadMarks::decode(&bytes)?;
    let of = |host: &str, herdr| {
        let ours = |mark: &&ReadMark| mark.key.host == host && mark.key.herdr == herdr;
        kept.iter().filter(ours).count()
    };
    assert_eq!((of("a", Herdr::Two), of("z", Herdr::Two)), (100, 100));
    assert_eq!(of("huge", Herdr::Two), 100);
    assert!(of("huge", Herdr::One) > 200, "{}", of("huge", Herdr::One));
    // Nothing is lost while the app runs.
    assert_eq!(inbox.marks().iter().count(), 1_301);
    Ok(())
}

#[test]
fn thousands_of_small_marks_fit_too() -> Result<()> {
    let mut inbox = Inbox::default();
    for host in ["a", "b", "c", "d"] {
        read_many(&mut inbox, (host, Herdr::Two), 1_000, 30);
    }
    let bytes = inbox.marks().encode()?;
    assert!(bytes.len() <= MAX_MARKS_FILE, "{}", bytes.len());
    let kept = ReadMarks::decode(&bytes)?.iter().count();
    assert!((2_000..4_000).contains(&kept), "{kept}");
    Ok(())
}

#[test]
fn a_file_at_the_limit_loses_nothing() -> Result<()> {
    let start = concat!(
        r#"{"marks":[{"epoch":"a","herdr":2,"host":"mac","pane":"t7","turn":5}],"#,
        r#""pad":""#
    );
    let end = r#"","version":1}"#;
    let pad = "x".repeat(MAX_MARKS_FILE - start.len() - end.len());
    let full = format!("{start}{pad}{end}");
    let file = ReadMarks::decode(full.as_bytes())?;
    // The order of the keys depends on a feature that other crates turn on.
    let written = file.encode()?;
    assert_eq!(written.len(), full.len());
    let json = |bytes: &[u8]| serde_json::from_slice::<serde_json::Value>(bytes).ok();
    assert_eq!(json(&written), json(full.as_bytes()));
    Ok(())
}

#[test]
fn a_mark_above_the_turn_is_of_an_older_terminal() -> Result<()> {
    let mut inbox = Inbox::default();
    observe(&mut inbox, "a", two(Word::Idle, Some(9), None));
    let mut next = restart(&inbox)?;
    observe(&mut next, "a", two(Word::Idle, Some(5), None));
    assert_eq!(group(&next), Some(Group::Idle));
    observe(&mut next, "a", two(Word::Idle, Some(6), None));
    assert_eq!(group(&next), Some(Group::Done));
    Ok(())
}

#[test]
fn marks_read_late_do_not_undo_a_look_and_keep_their_other_fields() -> Result<()> {
    let text = r#"{"version":1,"marks":[
        {"host":"mac","herdr":2,"pane":"t7","epoch":"a","unread":true,"note":1},
        {"host":"mac","herdr":2,"pane":"t8","epoch":"a","turn":3,"note":2}]}"#;
    let mut inbox = Inbox::default();
    let mut other = Report::new(key(Herdr::Two, "t8"), Word::Idle);
    other.turn = Some(4);
    let mut both = two(Word::Idle, None, None);
    both.push(other);
    let on = both.iter().map(|report| report.key.clone()).collect();
    inbox.observe(list("a", both), &on);
    inbox.restore(ReadMarks::decode(text.as_bytes())?);
    assert_eq!(inbox.unread(), 0);
    assert_eq!(
        json(&inbox)?["marks"],
        serde_json::json!([
            {"host": "mac", "herdr": 2, "pane": "t8", "epoch": "a", "turn": 4, "note": 2},
        ])
    );
    Ok(())
}

#[test]
fn a_mark_that_says_no_more_than_the_label_goes() {
    let mut inbox = Inbox::default();
    observe(&mut inbox, "a", two(Word::Idle, Some(5), Some(4)));
    observe(&mut inbox, "a", two(Word::Idle, None, None));
    assert_eq!(marks(&inbox).len(), 1);
    observe(&mut inbox, "a", two(Word::Idle, Some(5), Some(4)));
    assert_eq!(group(&inbox), Some(Group::Done));
    assert_eq!(marks(&inbox), []);
}

#[test]
fn a_file_whose_other_fields_fill_it_is_refused() -> Result<()> {
    // Each number is written longer than it was read.
    let text = format!(
        r#"{{"version":1,"marks":[],"n":[0{}]}}"#,
        ",1e9".repeat(60_000)
    );
    assert_eq!(
        ReadMarks::decode(text.as_bytes())?.encode(),
        Err(Error::TooLarge {
            what: "read marks",
            limit: MAX_MARKS_FILE,
        })
    );
    Ok(())
}
