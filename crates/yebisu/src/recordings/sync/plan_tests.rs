use super::*;
use crate::recordings::test_support::{ok, uid};

const CLOCK: Moment = Moment(1000);

fn hosts(names: &[&str]) -> Vec<Host> {
    let host = |name: &&str| Host {
        target: (*name).to_owned(),
        name: (*name).to_owned(),
    };
    names.iter().map(host).collect()
}

fn plan(names: &[&str], selected: &str) -> Plan {
    let mut plan = Plan {
        ready: true,
        ..Plan::default()
    };
    plan.reconcile(&hosts(names), Some(selected), Run::On);
    plan
}

fn sync(plan: &mut Plan, target: &str) -> Sync {
    let one = plan.host(target).map(|one| one.sync.clone());
    one.unwrap_or(Sync::Off)
}

#[test]
fn the_selected_host_is_first_and_no_host_is_taken_twice() {
    let mut plan = plan(&["a", "b", "c"], "b");
    let now = Instant::now();
    assert_eq!(ok(plan.next(now)), "b");
    assert_eq!(ok(plan.next(now)), "a");
    // Both workers are at work, and a third host waits.
    assert!(plan.should_yield("a", true, Duration::ZERO));
    assert!(!plan.should_yield("a", false, Duration::ZERO));
    assert!(plan.should_yield("a", false, ROUND * 4));
    assert!(!plan.should_yield("b", true, ROUND * 4));
    plan.finished("a", After::Rest, CLOCK);
    assert_eq!(ok(plan.next(now)), "c");
    assert_eq!(sync(&mut plan, "a"), Sync::UpToDate);
    assert!(plan.next(now).is_err_and(|soon| soon.is_some()));
}

#[test]
fn a_host_selected_now_takes_the_place_of_another() {
    let mut plan = plan(&["a", "b", "c"], "a");
    let now = Instant::now();
    assert_eq!(ok(plan.next(now)), "a");
    assert_eq!(ok(plan.next(now)), "b");
    plan.reconcile(&hosts(&["a", "b", "c"]), Some("c"), Run::On);
    assert!(plan.should_yield("b", false, Duration::ZERO));
}

#[test]
fn waiting_grows_and_ends_with_a_success_or_a_wish() {
    let mut plan = plan(&["a"], "a");
    for seconds in [1, 2, 5, 10, 30, 60, 60] {
        let one = &mut plan.hosts[0];
        one.due = Some(Instant::now());
        ok(plan.next(Instant::now()));
        plan.finished("a", After::Unreachable, CLOCK);
        let until = Some(CLOCK.plus(seconds * 1000));
        let why = Why::Unreachable;
        assert_eq!(sync(&mut plan, "a"), Sync::Waiting { why, until });
    }
    assert!(plan.next(Instant::now()).is_err());
    plan.wish("a", uid(1), Action::Pause);
    assert_eq!(ok(plan.next(Instant::now())), "a");
    plan.worked("a");
    plan.finished("a", After::Unreachable, CLOCK);
    let until = Some(CLOCK.plus(1000));
    let why = Why::Unreachable;
    assert_eq!(sync(&mut plan, "a"), Sync::Waiting { why, until });
}

#[test]
fn what_only_the_owner_can_change_is_not_tried_again_by_itself() {
    let mut plan = plan(&["a"], "a");
    ok(plan.next(Instant::now()));
    plan.finished("a", After::Untrusted, CLOCK);
    assert_eq!(plan.next(Instant::now()), Err(None));
    plan.revoke();
    assert_eq!(ok(plan.next(Instant::now())), "a");
    plan.finished("a", After::Auth, CLOCK);
    assert_eq!(plan.next(Instant::now()), Err(None));
    plan.retry("a");
    assert!(plan.next(Instant::now()).is_ok());
}

#[test]
fn one_machine_under_two_names_is_synced_once() {
    let mut plan = plan(&["a", "b"], "a");
    let id = HostId([1; 16]);
    ok(plan.next(Instant::now()));
    ok(plan.next(Instant::now()));
    assert_eq!(plan.claim("a", id), None);
    assert_eq!(plan.claim("b", id).as_deref(), Some("a"));
    plan.finished("b", After::AtOnce, CLOCK);
    let why = Why::SameAs("a".into());
    assert_eq!(sync(&mut plan, "b"), Sync::Waiting { why, until: None });
    assert_eq!(plan.next(Instant::now()), Err(None));
    // Without the first, the second is tried.
    plan.finished("a", After::Rest, CLOCK);
    plan.reconcile(&hosts(&["b"]), Some("b"), Run::On);
    assert_eq!(ok(plan.next(Instant::now())), "b");
    assert_eq!(plan.claim("b", id), None);
}

#[test]
fn nothing_connects_off_screen_and_coming_back_tries_at_once() {
    let mut plan = plan(&["a"], "a");
    ok(plan.next(Instant::now()));
    plan.finished("a", After::Unreachable, CLOCK);
    for run in [Run::Hold, Run::Off] {
        plan.reconcile(&hosts(&["a"]), Some("a"), run);
        assert_eq!(plan.next(Instant::now()), Err(None));
    }
    plan.reconcile(&hosts(&["a"]), Some("a"), Run::On);
    assert_eq!(ok(plan.next(Instant::now())), "a");
}

#[test]
fn a_host_removed_and_saved_again_waits_for_its_old_line() {
    let mut plan = plan(&["a"], "a");
    ok(plan.next(Instant::now()));
    plan.reconcile(&[], None, Run::On);
    plan.reconcile(&hosts(&["a"]), None, Run::On);
    assert_eq!(plan.next(Instant::now()), Err(None));
    plan.finished("a", After::AtOnce, CLOCK);
    assert!(plan.next(Instant::now()).is_ok());
}

#[test]
fn the_last_wish_for_a_terminal_counts_and_their_number_is_limited() {
    let mut plan = plan(&["a"], "a");
    plan.wish("a", uid(1), Action::Pause);
    plan.wish("a", uid(1), Action::Forget);
    let wishes = plan.host("a").map(|one| one.wishes.clone());
    assert_eq!(wishes, Some([(uid(1), Action::Forget)].into()));
    for number in 0..=255 {
        plan.wish("a", uid(number), Action::Pause);
    }
    let count = plan.host("a").map(|one| one.wishes.len());
    assert_eq!(count, Some(MAX_CONTROLS));
}
