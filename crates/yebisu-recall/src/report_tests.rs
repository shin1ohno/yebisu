use super::*;

fn row(outcome: Outcome, at: u64) -> Row {
    let place = Place {
        uid: TerminalUid([7; 16]),
        at: Moment(at),
        seq: 3,
    };
    Row {
        outcome,
        uid: place.uid,
        task: "Fix".to_owned(),
        named_by: NamedBy::Title,
        terminal: "t1".to_owned(),
        program: "claude".to_owned(),
        under: None,
        from: Moment(0),
        until: Moment(at),
        not_before: None,
        unknown_since: None,
        commits: 0,
        pull_requests: 0,
        facts: vec![Statement {
            fact: Fact::Exited { code: 1 },
            evidence: Evidence {
                place,
                quote: "error: x".to_owned(),
                by: By::Program,
            },
        }],
    }
}

#[test]
fn hosts_join_into_one_report() {
    let report = |outcomes: &[Outcome], from| {
        let rows: Vec<Row> = outcomes.iter().map(|outcome| row(*outcome, from)).collect();
        let mut counts = Counts::default();
        rows.iter().for_each(|row| counts.row(row));
        Report {
            version: VERSION,
            from: Moment(from),
            to: Moment(from + 10),
            counts,
            rows,
            dropped: 1,
            ..Report::default()
        }
    };
    let all = Report::joined([
        report(&[Outcome::Waits, Outcome::Finished], 5),
        report(&[Outcome::Unwatched, Outcome::Failed, Outcome::Finished], 3),
    ]);
    assert_eq!((all.from, all.to, all.dropped), (Moment(3), Moment(15), 2));
    assert_eq!(
        (all.counts.waits, all.counts.failed, all.counts.finished),
        (1, 1, 2)
    );
    let order: Vec<Outcome> = all.rows.iter().map(|row| row.outcome).collect();
    assert_eq!(
        order,
        [
            Outcome::Unwatched,
            Outcome::Waits,
            Outcome::Failed,
            Outcome::Finished,
            Outcome::Finished
        ]
    );
}

/// An iPad reads the reports of hosts that are newer than it is.
#[test]
fn a_newer_report_is_still_read() {
    let json = serde_json::to_string(&row(Outcome::Failed, 9)).unwrap_or_else(|e| panic!("{e}"));
    let newer = json
        .replace(r#""outcome":"failed""#, r#""outcome":"on_fire","heat":3"#)
        .replace(r#""is":"exited""#, r#""is":"melted""#);
    assert_ne!(json, newer);
    let read: Row = serde_json::from_str(&newer).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        (read.outcome, &read.facts[0].fact),
        (Outcome::Other, &Fact::Other)
    );
    let empty: Report = serde_json::from_str("{}").unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(empty, Report::default());
}

#[test]
fn facts_and_spans_keep_their_shape() {
    let facts = [
        (Fact::Done, r#"{"is":"done"}"#),
        (Fact::Exited { code: 101 }, r#"{"is":"exited","code":101}"#),
        (
            Fact::PullRequest {
                url: "https://x/pull/1".to_owned(),
                merged: false,
            },
            r#"{"is":"pull_request","url":"https://x/pull/1","merged":false}"#,
        ),
    ];
    for (fact, wanted) in facts {
        let json = serde_json::to_string(&fact).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(json, wanted);
        let back: Fact = serde_json::from_str(&json).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(back, fact);
    }
    let span = Span(State::Waits, Moment(1), Moment(2));
    assert_eq!(
        serde_json::to_string(&span).unwrap_or_default(),
        r#"["waits",1,2]"#
    );
}

/// What stands beside the rows forgets a terminal as the rows do; what Git tells
/// stays, for it is from no terminal.
#[test]
fn a_forgotten_terminal_leaves_the_lists_beside_the_rows() {
    let (gone, here) = (TerminalUid([7; 16]), TerminalUid([8; 16]));
    let answered = |uid| Answered {
        uid,
        from: Moment(1),
        to: Moment(90_000),
        kind: None,
        said: "may I?".to_owned(),
        evidence: Evidence {
            place: Place {
                uid,
                at: Moment(1),
                seq: 1,
            },
            quote: String::new(),
            by: By::Status,
        },
    };
    let joined = |uid| Joined {
        record: TerminalUid([1; 16]),
        folder: "/work".to_owned(),
        from: Moment(1),
        to: Moment(2),
        uid,
        by_id: false,
        shown: 2,
        of: 2,
    };
    let commit = |by| Commit {
        id: "1a2b3c4".to_owned(),
        by: Some(by),
        ..Commit::default()
    };
    let mut report = Beside {
        answered: vec![answered(gone), answered(here)],
        records: vec![joined(Some(gone)), joined(None), joined(Some(here))],
        repositories: vec![Repository {
            commits: vec![commit(gone), commit(here)],
            terminals: vec![gone, here],
            ..Repository::default()
        }],
        ..Beside::default()
    };
    report.leave_out(|uid| *uid != gone);
    assert_eq!(report.answered, [answered(here)]);
    assert_eq!(report.records, [joined(None), joined(Some(here))]);
    let one = &report.repositories[0];
    assert_eq!(one.terminals, [here]);
    let by: Vec<Option<TerminalUid>> = one.commits.iter().map(|one| one.by).collect();
    assert_eq!(by, [None, Some(here)]);
    let json = serde_json::to_string(&report).unwrap_or_else(|e| panic!("{e}"));
    assert!(!json.contains(&gone.to_string()));
}

/// A source of facts that an older client does not know is no reason to refuse them.
#[test]
fn evidence_from_beside_the_recording_is_read_by_older_clients() {
    #[derive(Debug, PartialEq, Eq, Deserialize)]
    #[serde(rename_all = "snake_case")]
    enum Older {
        Screen,
        #[serde(other)]
        Other,
    }
    for by in [By::Record, By::Git] {
        let json = serde_json::to_string(&by).unwrap_or_else(|e| panic!("{e}"));
        let older: Older = serde_json::from_str(&json).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(older, Older::Other, "{json}");
    }
    assert_ne!(Older::Screen, Older::Other);
}

/// A recorder that is older than its reader told several commits in one fact.
#[test]
fn commits_of_an_older_recorder_are_a_range() {
    let mut one = row(Outcome::Finished, 60_000);
    one.facts[0].fact = Fact::Commit {
        id: "1a2b3c4..5d6e7f8".to_owned(),
        subject: String::new(),
    };
    let report = Report {
        rows: vec![one],
        ..Report::default()
    };
    let page = plain::render(&report, 0);
    assert!(page.contains("committed 1a2b3c4 to 5d6e7f8\n"), "{page}");
}
