//! Every check against a good record, deliberate breaks of it, an empty record
//! and one without the stimulus. A break that a check lets through would be a
//! wrong behaviour of the app that the session reports as right.
#[path = "../support/mod.rs"]
mod support;

mod composition;
mod course;
mod cycle;
mod during;
mod finger;
mod keys;
mod marks;
mod moved;
mod painted;
mod printed;
mod slips;
mod state;
mod state_facts;
mod stream;

use std::collections::BTreeMap;
use support::{Table, Want, tape};
use yebisu_check::{
    catalog::{Catalog, Claim, Gesture},
    checks::Check,
    event::Event,
    session::Session,
};

/// The name of a check, and whether it only states a stimulus: such a check
/// waits for something and has nothing to contradict. A new check does not
/// compile until it is named here, and does not pass until it has cases.
fn name(check: &Check) -> (&'static str, bool) {
    match check {
        Check::Receives { .. } => ("receives", false),
        Check::ReceivesNothing { .. } => ("receives_nothing", false),
        Check::Seen { .. } => ("seen", false),
        Check::Never { .. } => ("never", false),
        Check::Follows { .. } => ("follows", false),
        Check::Kept { .. } => ("kept", false),
        Check::Changed { .. } => ("changed", true),
        Check::Is { .. } => ("is", true),
        Check::Moved { .. } => ("moved", false),
        Check::MiddleClause { .. } => ("middle_clause", true),
        Check::CandidateOnClause { .. } => ("candidate_on_clause", false),
        Check::StaysMarked { .. } => ("stays_marked", false),
        Check::CompositionSurvives { .. } => ("composition_survives", false),
        Check::CompositionDiscarded { .. } => ("composition_discarded", false),
        Check::CancelledBy { .. } => ("cancelled_by", false),
        Check::CommitsArriveOnce { .. } => ("commits_arrive_once", false),
        Check::ConfirmedAsMarked { .. } => ("confirmed_as_marked", false),
        Check::ClauseEdited { .. } => ("clause_edited", false),
        Check::EachPressOnce { .. } => ("each_press_once", false),
        Check::HardwareTyping { .. } => ("hardware_typing", true),
        Check::ModifierFirst { .. } => ("modifier_first", true),
        Check::TextOnce { .. } => ("text_once", false),
        Check::LineOnce { .. } => ("line_once", false),
        Check::LandsIn { .. } => ("lands_in", false),
        Check::RepeatsUntilRelease { .. } => ("repeats_until_release", false),
        Check::Answer { .. } => ("answer", false),
        Check::Auto { .. } => ("auto", false),
        Check::NoStall { .. } => ("no_stall", false),
        Check::During { .. } => ("during", false),
        Check::Noted { .. } => ("noted", true),
        Check::Selects { .. } => ("selects", false),
        Check::Scrolls { .. } => ("scrolls", false),
        Check::Placed { .. } => ("placed", false),
        Check::PaintedAsMarked { .. } => ("painted_as_marked", false),
        Check::Was { .. } => ("was", false),
        Check::Between { .. } => ("between", false),
        Check::Grows { .. } => ("grows", false),
        Check::Faster { .. } => ("faster", false),
        Check::PanesResized { .. } => ("panes_resized", false),
        Check::OnCells { .. } => ("on_cells", false),
        Check::Aims { .. } => ("aims", false),
        Check::ImageOfTheScreen => ("image_of_the_screen", false),
        Check::JoinedEmoji { .. } => ("joined_emoji", true),
        Check::Arrives { .. } => ("arrives", false),
        Check::KeyCycle { .. } => ("key_cycle", false),
        Check::InRound { .. } => ("in_round", false),
    }
}
const CHECKS: usize = 46;

fn tables() -> Vec<Table> {
    [
        stream::tables(),
        keys::tables(),
        composition::tables(),
        state::tables(),
        during::tables(),
        finger::tables(),
        marks::tables(),
        painted::tables(),
        state_facts::tables(),
        course::tables(),
        cycle::tables(),
        moved::tables(),
        printed::tables(),
        slips::tables(),
    ]
    .into_iter()
    .flatten()
    .collect()
}

#[test]
fn good_records_pass_and_broken_ones_do_not() {
    let wrong: Vec<String> = tables().iter().flat_map(Table::run).collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn every_check_has_a_proof_and_a_break() {
    let mut seen: BTreeMap<&str, (usize, usize, usize, bool)> = BTreeMap::new();
    for table in tables() {
        let (name, stimulus) = name(&table.check);
        let count = seen.entry(name).or_insert((0, 0, 0, stimulus));
        for (_, want, _) in &table.cases {
            match want {
                Want::Pass => count.0 += 1,
                Want::Fail => count.1 += 1,
                Want::Pending => count.2 += 1,
            }
        }
    }
    assert_eq!(seen.len(), CHECKS, "checks with a table: {:?}", seen.keys());
    for (name, (pass, fail, pending, stimulus)) in seen {
        assert!(pass > 0, "{name}: no good record");
        assert!(fail > 0 || stimulus, "{name}: no break that fails it");
        assert!(pending > 0, "{name}: no record without the stimulus");
    }
}

#[test]
fn an_empty_record_never_passes() {
    for table in tables() {
        for (what, record) in [
            ("nothing at all", tape().without(|_| true)),
            ("only the gesture", tape()),
            ("only time", tape().wait(60_000)),
        ] {
            let verdict = record.judge_in(&table.check, table.cycle.as_ref());
            assert_eq!(
                support::kind(&verdict),
                Want::Pending,
                "{:?} on {what}: {verdict:?}",
                table.check
            );
        }
    }
}

/// Rule 2: a hole in the record takes every verdict back, a pass and a failure.
#[test]
fn nothing_is_decided_over_a_hole_in_the_record() {
    for table in tables() {
        for (what, _, record) in &table.cases {
            let holed = record.clone().add(Event::Lost { count: 1 });
            assert_eq!(
                support::kind(&holed.judge_in(&table.check, table.cycle.as_ref())),
                Want::Pending,
                "{:?}: {what}",
                table.check
            );
        }
    }
}

/// A catalog whose only claim is this check; silence and strays have tests of
/// their own.
fn only(table: &Table) -> Catalog {
    let check = &table.check;
    let text = serde_json::json!({"id": "g", "stage": "s", "title": "g", "steps": ["."],
        "seconds": 5, "claims": [], "free_input": true, "settle_ms": 1_000_000_000});
    let mut gesture: Gesture = match serde_json::from_value(text) {
        Ok(gesture) => gesture,
        Err(error) => panic!("{error}"),
    };
    gesture.claims.push(Claim {
        items: vec!["i/1".into()],
        say: "x".into(),
        source: yebisu_check::catalog::Source::Hand,
        devices: Vec::new(),
        instead_of: None,
        only_if: Vec::new(),
        checks: vec![check.clone()],
    });
    gesture.cycle.clone_from(&table.cycle);
    Catalog {
        id: "c".into(),
        stages: Vec::new(),
        gestures: vec![gesture],
        elsewhere: std::collections::BTreeSet::new(),
    }
}

/// The app is closed and opened again: what it reads back is what it wrote.
fn reopened(session: &Session) -> Session {
    let saved = session.saved().map(|saved| serde_json::to_string(&saved));
    let Some(Ok(text)) = saved else {
        panic!("it cannot be saved")
    };
    let read = serde_json::from_str(&text).map_err(yebisu_check::Error::from);
    match read.and_then(|saved| Session::resume(session.catalog().clone(), saved)) {
        Ok(session) => session,
        Err(error) => panic!("{error}"),
    }
}

/// A session judges as the check alone does: what happened before the owner's
/// turn is known as far as it matters, and a saved session forgets nothing.
#[test]
fn a_session_judges_like_the_record_wherever_it_was_saved() {
    for table in tables() {
        for (what, want, record) in &table.cases {
            let (before, turn) = record.events.split_at(record.start);
            let turn: Vec<_> = turn
                .iter()
                .filter(|event| !matches!(event.event, Event::Gesture { .. }))
                .collect();
            let mut session = Session::new(only(&table), 0);
            let before = before.iter();
            for event in before.filter(|e| !matches!(e.event, Event::Gesture { .. })) {
                session.push(event.event.clone(), event.ms);
            }
            session.rebegin();
            for saved in [None, Some(0), Some(turn.len() / 2), Some(turn.len())] {
                let mut session = reopened(&session);
                for (index, event) in turn.iter().enumerate() {
                    if saved == Some(index) {
                        session = reopened(&session);
                    }
                    session.push(event.event.clone(), event.ms);
                }
                session.due(record.ms());
                let session = reopened(&session);
                let verdict = &session.progress()[0].verdict;
                assert_eq!(
                    support::kind(verdict),
                    *want,
                    "{:?}: {what}, saved at {saved:?}: {verdict:?}",
                    table.check
                );
            }
        }
    }
}
