use super::*;
use crate::{recordings::test_support::some, shell::night::fake};
use yebisu_recall::{
    model::GapCause,
    report::{Counts, plain},
};

const ZONE: Zone = Zone::Fixed(540);

fn rendered(full: &FullReport) -> String {
    plain::render(full, 540)
}

fn called(full: &FullReport, outcome: Outcome) -> Vec<String> {
    let name = |uid| {
        let lane = full.lanes.iter().find(|lane| lane.uid == uid);
        lane.map_or_else(|| uid.to_string(), |lane| lane.terminal.clone())
    };
    names(full, (outcome, false), &name, ZONE)
}

/// Who waits since when and what failed why, as on the first lines of the command.
#[test]
fn the_names_with_a_number_are_those_of_the_plain_report() {
    let mut full = fake::full();
    // `lint` was begun anew, and `web-login` waits with two tasks.
    let mut again = full.rows[5].clone();
    (again.uid, again.outcome) = (fake::uid(77), Outcome::Finished);
    (again.from, again.until) = (fake::at(216), fake::at(220));
    full.rows.push(again);
    let mut second = full.rows[2].clone();
    second.until = fake::at(310);
    full.rows.insert(3, second);
    let plain = rendered(&full);
    for (outcome, words) in [
        (Outcome::Waits, "wait for you"),
        (Outcome::Failed, "failed"),
        (Outcome::Stopped, "stopped before the end"),
    ] {
        let line = format!(" {words}: {}", called(&full, outcome).join(", "));
        assert!(plain.contains(&line), "{line:?}\n{plain}");
    }
    let failed = called(&full, Outcome::Failed).join(", ");
    assert!(failed.contains("lint (exit code 101; started again, that one finished"));
    let waits = called(&full, Outcome::Waits).join(", ");
    assert!(waits.contains("web-login (2 tasks, since "), "{waits}");
    let line = some(super::again(&full.rows, &full.rows[6], ZONE));
    assert!(
        plain.contains(&format!("    {line}\n")),
        "{line:?}\n{plain}"
    );

    let silent = called(&full, Outcome::Unwatched);
    let when = some(silent[0].strip_prefix("api-lead "));
    let line = format!("Nobody supervised {when}: api-lead");
    assert!(plain.contains(&line), "{line:?}\n{plain}");
}

/// With many of them the reasons are only in the blocks.
#[test]
fn many_failures_are_only_named() {
    let mut full = fake::full();
    for number in 60..68 {
        let mut row = full.rows[5].clone();
        row.uid = fake::uid(number);
        full.rows.push(row);
    }
    let names = called(&full, Outcome::Failed);
    assert_eq!(names.len(), 10);
    assert!(names.iter().all(|name| !name.contains('(')), "{names:?}");
}

#[test]
fn commits_are_counted_as_in_the_plain_report() {
    let mut full = fake::full();
    let line = commits(&full);
    assert_eq!(
        line, "At least 23 commits",
        "most of them nobody asked about"
    );
    assert!(rendered(&full).contains(&format!("\n{line}: ")));
    full.rows.retain(|row| row.commits != 2);
    full.counts.commits = 4;
    let line = commits(&full);
    assert_eq!(line, "4 commits");
    assert!(rendered(&full).contains(&format!("\n{line}: ")));
}

#[test]
fn whose_tests_fail_is_the_plain_report_s_to_say() {
    let full = fake::full();
    let line = some(failing_tests(&full));
    assert!(line.contains("api-tests"), "{line}");
    assert!(rendered(&full).contains(&format!("\n{line}\n")));
    assert_eq!(failing_tests(&Report::default()), None);
}

#[test]
fn a_supervisor_is_told_as_in_the_plain_report() {
    let mut full = fake::full();
    for counts in [
        full.supervisors[0].counts,
        Counts {
            terminals: 1,
            ended: 1,
            unknown: 2,
            ..Counts::default()
        },
        Counts::default(),
    ] {
        full.supervisors[0].counts = counts;
        let lanes = full.lanes.clone();
        let name = |uid| {
            let lane = lanes.iter().find(|lane| lane.uid == uid);
            some(lane).terminal.clone()
        };
        let line = supervisor(&full.supervisors[0], &name);
        let plain = rendered(&full);
        assert!(plain.contains(&format!("* {line}\n")), "{line:?}\n{plain}");
    }
}

/// One interruption is one line, however many terminals it reached.
#[test]
fn an_interruption_is_told_once() {
    let mut full = fake::full();
    let gap = |from: u64, to: u64, uids: &[u8]| Missing {
        cause: GapCause::RecorderDown,
        from: fake::at(from),
        to: fake::at(to),
        stretches: 1,
        ms: (to - from) * 60_000,
        lines: Some(2),
        uids: uids.iter().copied().map(fake::uid).collect(),
    };
    full.missing = vec![
        gap(20, 24, &[1, 2]),
        gap(21, 25, &[2, 3]),
        gap(300, 301, &[]),
        gap(300, 302, &[4]),
    ];
    let all = interruptions(&full);
    assert_eq!(all.len(), 2);
    assert_eq!((all[0].from, all[0].to), (fake::at(20), fake::at(25)));
    assert_eq!((all[0].uids.len(), all[1].uids.len()), (3, 0));
    let plain = rendered(&full);
    for one in &all {
        let (what, whose) = super::super::missing(one, &|uid| uid.to_string(), ZONE);
        let (from, _) = some(what.split_once(','));
        let line = plain
            .lines()
            .find(|line| line.starts_with(&format!("* {from} (")));
        assert!(some(line).ends_with(&some(whose)), "{what:?}\n{plain}");
    }
    let gaps = super::super::gaps(&full);
    assert_eq!(gaps.as_deref(), Some("Not everything was recorded: 2 gaps"));
}
