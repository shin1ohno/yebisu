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
