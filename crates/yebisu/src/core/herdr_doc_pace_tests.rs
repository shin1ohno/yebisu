//! When the `herdr-app` reader looks again (issue 1283).
use super::*;
use sheprd_core_client::event::Event;

const PERIOD: Duration = Duration::from_secs(5);

fn read_at(start: Instant) -> Pace {
    let mut pace = Pace::new(PERIOD);
    pace.looked(start, Look::Document);
    pace
}

fn event(change: TerminalChange) -> Notice {
    Notice::Event(Event {
        change,
        seq: 1,
        terminal: "t1".into(),
    })
}

#[test]
fn issue_1283_a_followed_document_is_read_every_minute_and_an_unfollowed_one_every_period() {
    let start = Instant::now();
    let pace = read_at(start);
    assert!(Pace::new(PERIOD).due(start, true), "the first read");
    assert!(!pace.due(start + Duration::from_secs(59), true));
    assert!(pace.due(start + Duration::from_secs(60), true));
    assert!(!pace.due(start + Duration::from_secs(4), false));
    assert!(pace.due(start + PERIOD, false), "no stream: as before");
}

#[test]
fn issue_1283_terminal_events_list_once_per_period_and_do_not_put_off_the_safety_read() {
    let start = Instant::now();
    let mut pace = read_at(start);
    let later = start + Duration::from_secs(30);
    assert_eq!(pace.look(later, true), Some(Look::Terminals));
    // Without a stream a list alone is not enough.
    assert_eq!(pace.look(later, false), Some(Look::Document));
    assert!(!pace.told(), "nothing happened");
    pace.terminals_changed();
    assert!(pace.told());
    assert_eq!(pace.look(start + Duration::from_secs(4), true), None);
    pace.looked(later, Look::Terminals);
    assert!(!pace.told(), "answered once");
    assert_eq!(pace.look(later + Duration::from_secs(4), true), None);
    assert!(!pace.due(start + Duration::from_secs(59), true));
    assert!(pace.due(start + Duration::from_secs(60), true));
    pace.distrust();
    assert!(pace.due(later, false), "a stream that lost events");
}

#[test]
fn issue_1283_only_what_a_list_would_show_lists_again() {
    for change in [
        TerminalChange::Removed,
        TerminalChange::Foreground(None),
        TerminalChange::Keep(false),
        TerminalChange::Unknown("newer".into()),
    ] {
        assert!(lists_again(&event(change)));
    }
    for change in [
        TerminalChange::Title(Some("make 41%".into())),
        TerminalChange::Turn {
            state: None,
            turn: 3,
        },
    ] {
        assert!(!lists_again(&event(change)));
    }
    assert!(!lists_again(&Notice::Heartbeat { seq: 1 }));
}
