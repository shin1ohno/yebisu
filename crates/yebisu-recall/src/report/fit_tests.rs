use super::*;
use crate::{
    model::{Moment, Place, TerminalUid},
    report::{By, Evidence, Fact, Lane, NamedBy, Row, Statement, Supervisor},
};

fn uid(at: usize) -> TerminalUid {
    let mut uid = [0; 16];
    uid[..8].copy_from_slice(&(at as u64).to_le_bytes());
    TerminalUid(uid)
}

fn row(outcome: Outcome, at: usize) -> Row {
    let text = format!("Every word of closing sentence number {at} counts. ").repeat(3);
    Row {
        outcome,
        uid: uid(at),
        task: "Fix the parser".to_owned(),
        named_by: NamedBy::Title,
        terminal: format!("agent-{at}"),
        program: "claude".to_owned(),
        under: None,
        from: Moment(0),
        until: Moment(1),
        not_before: None,
        unknown_since: None,
        commits: 0,
        pull_requests: 0,
        facts: vec![Statement {
            fact: Fact::Said { text: text.clone() },
            evidence: Evidence {
                place: Place {
                    uid: uid(at),
                    at: Moment(1),
                    seq: 1,
                },
                quote: text,
                by: By::Screen,
            },
        }],
    }
}

fn left(report: &FullReport, outcome: Outcome) -> usize {
    let of = |row: &&Row| row.outcome == outcome;
    report.rows.iter().filter(of).count()
}

fn full(waits: usize, finished: usize) -> FullReport {
    let mut report = FullReport::default();
    for at in 0..waits + finished {
        let outcome = if at < waits {
            Outcome::Waits
        } else {
            Outcome::Finished
        };
        report.rows.push(row(outcome, at));
        report.lanes.push(Lane {
            uid: uid(at),
            terminal: format!("agent-{at}"),
            host: "tx1".to_owned(),
            under: None,
            spans: Vec::new(),
        });
    }
    report
}

#[test]
fn a_small_report_stays_as_it_is() {
    let mut report = full(3, 3);
    let before = report.clone();
    fit(&mut report);
    assert_eq!(report, before);
}

/// Rows that need somebody stay as long as anything else can go.
#[test]
fn what_needs_nobody_goes_first() {
    let mut report = full(60, 400);
    fit(&mut report);
    assert!(is_small(&report));
    assert_eq!(left(&report, Outcome::Waits), 60);
    let gone = 400 - left(&report, Outcome::Finished);
    assert!(gone > 0);
    assert_eq!((report.omitted as usize, report.counts.unlisted), (gone, 0));
    // The proof of what is left was not cut away.
    for row in &report.rows {
        assert!(supports(&row.facts[0].fact, &row.facts[0].evidence.quote));
    }
}

/// What waits for a person is the last to go, whatever else the night is full of.
#[test]
fn questions_outlive_everything_else() {
    for other in [Outcome::Working, Outcome::Stopped, Outcome::Failed] {
        let mut report = full(60, 400);
        for row in &mut report.rows[60..] {
            row.outcome = other;
        }
        fit(&mut report);
        assert!(is_small(&report));
        assert_eq!(left(&report, Outcome::Waits), 60, "{other:?}");
        assert!(left(&report, other) < 400, "{other:?}");
    }
}

/// Hundreds of supervisors do not leave the page without a single row.
#[test]
fn a_few_of_each_kind_stay() {
    let mut report = full(0, 800);
    report.supervisors = supervisors(400);
    fit(&mut report);
    assert!(is_small(&report));
    let kept = (
        report.rows.len(),
        report.lanes.len(),
        report.supervisors.len(),
    );
    assert!(kept.0 >= 40 && kept.1 >= 40 && kept.2 >= 40, "{kept:?}");
}

fn supervisors(count: usize) -> Vec<Supervisor> {
    (0..count)
        .map(|at| Supervisor {
            uid: uid(at),
            terminal: format!("lead-{at}"),
            helpers: (0..100).map(uid).collect(),
            counts: Default::default(),
            last_shown: None,
        })
        .collect()
}

/// When nothing else is left even they go, and are counted.
#[test]
fn the_limit_holds_for_any_night() {
    let mut report = full(2_000, 0);
    report.supervisors = supervisors(2_000);
    fit(&mut report);
    assert!(is_small(&report));
    assert_eq!(report.rows.len() + report.omitted as usize, 2_000);
    assert!(report.rows.len() > 50, "{}", report.rows.len());
}

/// What is left out beside the rows is counted, and closing words that go are.
#[test]
fn nothing_goes_without_a_number() {
    let mut report = full(3, 60);
    for row in &mut report.rows {
        let more: Vec<Statement> = (0..40).map(|_| row.facts[0].clone()).collect();
        row.facts.extend(more);
    }
    let mine = uid(1);
    report.beside.records = (0..900)
        .map(|at| crate::report::Joined {
            record: uid(at),
            folder: format!("/home/night/project-{at}"),
            from: Moment(0),
            to: Moment(1),
            uid: Some(mine),
            by_id: false,
            shown: 2,
            of: 3,
        })
        .collect();
    fit(&mut report);
    assert!(is_small(&report));
    let gone = 900 - report.beside.records.len();
    assert!(gone > 0);
    assert_eq!(report.beside.omitted_beside as usize, gone);
    for row in &report.rows {
        let told = row.facts.len();
        let left = match row.facts.last().map(|one| &one.fact) {
            Some(Fact::Said { text }) => words::without_more(text).1,
            _ => 0,
        };
        assert_eq!(told + left, 41, "{row:?}");
    }
}
