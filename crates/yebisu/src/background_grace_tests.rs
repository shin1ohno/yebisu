//! A1: the iPad's Background grace on the app (`background_grace.rs`), with
//! mock Herdr 1 peers on the selected view and a hidden one. The system's
//! background time and clock are the test's (`grace_seams.rs`); the grace's
//! timer runs on GPUI's test clock. Each row has a negative control: the
//! mutant removes the step and the row fails on it.
use crate::{
    app::Smoke,
    grace::{GRACE, OVERDUE, SEEN, seams},
    hosts::mutants::{self, Mutant},
    mock_peer,
};
use gpui::{AppContext, AppLifecyclePhase, Entity, TestAppContext};
use std::time::Duration;

type Row = Result<(), String>;

const SELECTED: &str = "selected@invalid.test";
const HIDDEN: &str = "hidden@invalid.test";

/// The app with a mock peer on the selected view and on a hidden one, on
/// an iPad whose system grants background time.
fn connected(cx: &mut TestAppContext) -> Result<Entity<Smoke>, String> {
    let view = cx.new(Smoke::new);
    let selected = mock_peer::connect().map_err(|e| format!("peer: {e}"))?;
    let hidden = mock_peer::connect().map_err(|e| format!("peer: {e}"))?;
    view.update(cx, |this, _| {
        this.on_mac = false;
        this.grace.begin = seams::granted;
        this.grace.now = seams::now;
        this.select_host(SELECTED);
        this.terminal.open = true;
        let generation = this.terminal.link.reset();
        this.terminal.link.install(generation, Ok(selected));
        let other = this.board.hidden.entry(HIDDEN.into()).or_default();
        other.reconnect.begin(HIDDEN.into());
        let generation = other.link.reset();
        other.link.install(generation, Ok(hidden));
    });
    Ok(view)
}

fn phase(view: &Entity<Smoke>, cx: &mut TestAppContext, phase: AppLifecyclePhase) {
    view.update(cx, |this, cx| this.lifecycle(phase, cx));
}

/// Moves GPUI's clock, and with it the grace's timer, on by `by`.
fn wait(cx: &mut TestAppContext, by: Duration) {
    cx.executor().advance_clock(by);
    cx.run_until_parked();
}

/// The selected and the hidden link's generations.
fn generations(view: &Entity<Smoke>, cx: &mut TestAppContext) -> (u64, Option<u64>) {
    view.update(cx, |this, _| {
        (
            this.terminal.link.generation,
            this.board
                .hidden
                .get(HIDDEN)
                .map(|other| other.link.generation),
        )
    })
}

/// Both links are up and nothing is suspended; else `failure`.
fn kept(view: &Entity<Smoke>, cx: &mut TestAppContext, failure: &str) -> Row {
    let up = view.update(cx, |this, _| {
        this.terminal.link.handle.is_some()
            && this
                .board
                .hidden
                .get(HIDDEN)
                .is_some_and(|other| other.link.handle.is_some())
            && !this.terminal.reconnect.suspended
    });
    if up { Ok(()) } else { Err(failure.into()) }
}

/// Both links are given up, as Background without a grace gives them up.
fn given_up(view: &Entity<Smoke>, cx: &mut TestAppContext) -> Row {
    view.update(cx, |this, _| {
        if this.terminal.link.handle.is_some() {
            return Err("the selected link was kept".into());
        }
        if this
            .board
            .hidden
            .get(HIDDEN)
            .is_none_or(|other| other.link.handle.is_some())
        {
            return Err("the hidden link was kept".into());
        }
        if !this.terminal.reconnect.suspended {
            return Err("not suspended".into());
        }
        Ok(())
    })
}

/// (1), (3): a Background holds the links, and a return within the grace
/// keeps them: no new generation, one liveness check per link, the time
/// given back, the forwards left as they are, and no teardown from the
/// grace's timer after it.
fn return_within_the_grace(cx: &mut TestAppContext) -> Row {
    let view = connected(cx)?;
    let before = generations(&view, cx);
    let (begun, held) = (seams::begun(), seams::held());
    phase(&view, cx, AppLifecyclePhase::Inactive);
    phase(&view, cx, AppLifecyclePhase::Background);
    kept(&view, cx, "Background gave the links up")?;
    if seams::held() != held + 1 {
        return Err("no background time held".into());
    }
    wait(cx, Duration::from_secs(5));
    phase(&view, cx, AppLifecyclePhase::Active);
    if generations(&view, cx) != before {
        return Err("the return dialed the links again".into());
    }
    kept(&view, cx, "the return gave the links up")?;
    let checks = view.update(cx, |this, _| {
        (
            this.terminal.link.liveness_checks,
            this.board
                .hidden
                .get(HIDDEN)
                .map(|other| other.link.liveness_checks),
        )
    });
    if checks != (1, Some(1)) {
        return Err(format!("liveness checks {checks:?}, not one per link"));
    }
    if seams::held() != held || seams::begun() != begun + 1 {
        return Err("the return kept the background time".into());
    }
    if view.update(cx, |this, _| this.forwards.reopened) != 0 {
        return Err("a return within the grace reopened the forwards".into());
    }
    wait(cx, GRACE);
    kept(
        &view,
        cx,
        "the grace's timer gave the links up after the return",
    )
}

/// (2): the grace's end gives the links and the time up.
fn grace_end(cx: &mut TestAppContext) -> Row {
    let view = connected(cx)?;
    let held = seams::held();
    phase(&view, cx, AppLifecyclePhase::Background);
    kept(&view, cx, "Background gave the links up")?;
    wait(cx, GRACE);
    given_up(&view, cx)?;
    if seams::held() != held {
        return Err("the grace's end kept the background time".into());
    }
    Ok(())
}

/// (6), review 14: the timer of a hold the return ended does not end the
/// next hold early; that hold's own timer ends it.
fn earlier_timer(cx: &mut TestAppContext) -> Row {
    let view = connected(cx)?;
    phase(&view, cx, AppLifecyclePhase::Background);
    wait(cx, Duration::from_secs(5));
    phase(&view, cx, AppLifecyclePhase::Active);
    phase(&view, cx, AppLifecyclePhase::Background);
    wait(cx, GRACE - Duration::from_secs(5));
    kept(&view, cx, "an earlier hold's timer gave the links up")?;
    wait(cx, Duration::from_secs(5));
    given_up(&view, cx)
}

/// Review 14, 15: a return later than the grace, after a timer the system
/// ran overdue as the app came back, keeps the links for the checks and
/// opens the port forwards again.
fn late_return(cx: &mut TestAppContext) -> Row {
    let view = connected(cx)?;
    let before = generations(&view, cx);
    phase(&view, cx, AppLifecyclePhase::Background);
    seams::pass(GRACE + OVERDUE + Duration::from_secs(1));
    wait(cx, GRACE);
    kept(&view, cx, "an overdue timer gave the links up")?;
    phase(&view, cx, AppLifecyclePhase::Active);
    if generations(&view, cx) != before {
        return Err("the late return dialed the links again".into());
    }
    if view.update(cx, |this, _| this.forwards.reopened) != 1 {
        return Err("a late return left the forwards".into());
    }
    Ok(())
}

/// Contract change item 3: the system ended the background time within
/// the grace and suspended the app. The first mark after the suspension
/// runs as the app comes back, before the Active; the return keeps the
/// links for the checks and opens the port forwards again.
fn stalled_return(cx: &mut TestAppContext) -> Row {
    let view = connected(cx)?;
    let before = generations(&view, cx);
    phase(&view, cx, AppLifecyclePhase::Background);
    wait(cx, SEEN);
    seams::pass(Duration::from_secs(10));
    wait(cx, SEEN);
    kept(&view, cx, "the mark after the suspension gave the links up")?;
    phase(&view, cx, AppLifecyclePhase::Active);
    if generations(&view, cx) != before {
        return Err("the stalled return dialed the links again".into());
    }
    if view.update(cx, |this, _| this.forwards.reopened) != 1 {
        return Err("a return after the grace was cut short left the forwards".into());
    }
    Ok(())
}

/// Review B2: the system cut the grace short and suspended the app; as it
/// comes back 25 s after the Background, the grace's timer runs before the
/// Active. It leaves the links to the return, which checks them and
/// reopens the port forwards, instead of giving them up.
fn timer_as_the_app_comes_back(cx: &mut TestAppContext) -> Row {
    let view = connected(cx)?;
    let before = generations(&view, cx);
    phase(&view, cx, AppLifecyclePhase::Background);
    wait(cx, SEEN);
    seams::pass(GRACE + Duration::from_secs(5));
    wait(cx, GRACE);
    kept(
        &view,
        cx,
        "the timer that ran as the app came back gave the links up",
    )?;
    phase(&view, cx, AppLifecyclePhase::Active);
    if generations(&view, cx) != before {
        return Err("the return dialed the links again".into());
    }
    if view.update(cx, |this, _| this.forwards.reopened) != 1 {
        return Err("the return after the timer left the forwards".into());
    }
    Ok(())
}

#[gpui::test]
fn a1_return_within_the_grace_keeps_and_checks_every_link(cx: &mut TestAppContext) {
    assert_eq!(return_within_the_grace(cx), Ok(()));
}

#[gpui::test]
fn a1_nc_a_return_that_redials_all_fails_the_row(cx: &mut TestAppContext) {
    assert_eq!(
        mutants::with(Mutant::GraceRedialsAll, || return_within_the_grace(cx)),
        Err("the return dialed the links again".into())
    );
}

#[gpui::test]
fn a1_the_grace_end_gives_the_links_up(cx: &mut TestAppContext) {
    assert_eq!(grace_end(cx), Ok(()));
}

#[gpui::test]
fn a1_nc_a_grace_end_that_keeps_the_links_fails_the_row(cx: &mut TestAppContext) {
    assert_eq!(
        mutants::with(Mutant::GraceKeepsAtExpiry, || grace_end(cx)),
        Err("the selected link was kept".into())
    );
}

#[gpui::test]
fn a1_an_earlier_holds_timer_leaves_the_next_hold(cx: &mut TestAppContext) {
    assert_eq!(earlier_timer(cx), Ok(()));
}

#[gpui::test]
fn a1_nc_a_timer_without_its_generation_fails_the_row(cx: &mut TestAppContext) {
    assert_eq!(
        mutants::with(Mutant::GraceIgnoresGeneration, || earlier_timer(cx)),
        Err("an earlier hold's timer gave the links up".into())
    );
}

#[gpui::test]
fn a1_a_late_return_checks_the_links_and_reopens_the_forwards(cx: &mut TestAppContext) {
    assert_eq!(late_return(cx), Ok(()));
}

#[gpui::test]
fn a1_nc_a_late_return_that_keeps_the_forwards_fails_the_row(cx: &mut TestAppContext) {
    assert_eq!(
        mutants::with(Mutant::LateKeepsForwards, || late_return(cx)),
        Err("a late return left the forwards".into())
    );
}

#[gpui::test]
fn a1_a_return_after_the_grace_was_cut_short_reopens_the_forwards(cx: &mut TestAppContext) {
    assert_eq!(stalled_return(cx), Ok(()));
}

#[gpui::test]
fn a1_nc_a_stall_taken_for_a_running_hold_fails_the_row(cx: &mut TestAppContext) {
    assert_eq!(
        mutants::with(Mutant::GraceIgnoresStall, || stalled_return(cx)),
        Err("a return after the grace was cut short left the forwards".into())
    );
}

#[gpui::test]
fn a1_b2_a_timer_as_the_app_comes_back_leaves_the_links_to_the_return(cx: &mut TestAppContext) {
    assert_eq!(timer_as_the_app_comes_back(cx), Ok(()));
}

#[gpui::test]
fn a1_nc_a_timer_blind_to_the_stall_fails_the_row(cx: &mut TestAppContext) {
    assert_eq!(
        mutants::with(Mutant::GraceIgnoresStall, || timer_as_the_app_comes_back(
            cx
        )),
        Err("the timer that ran as the app came back gave the links up".into())
    );
}

/// (6b), review 14: the grace's timer that fires after the return changes
/// nothing, overdue or not.
#[gpui::test]
fn a1_6b_the_grace_timer_after_the_return_changes_nothing(cx: &mut TestAppContext) {
    let view = connected(cx).unwrap_or_else(|e| panic!("{e}"));
    let before = generations(&view, cx);
    phase(&view, cx, AppLifecyclePhase::Background);
    phase(&view, cx, AppLifecyclePhase::Active);
    wait(cx, GRACE);
    assert_eq!(
        kept(&view, cx, "the timer after the return gave the links up"),
        Ok(())
    );
    wait(cx, OVERDUE);
    assert_eq!(
        kept(&view, cx, "the timer after the return gave the links up"),
        Ok(())
    );
    assert_eq!(generations(&view, cx), before);
}

/// (5): no background time, no grace: the links go at once, as before.
#[gpui::test]
fn a1_refused_background_time_gives_the_links_up_at_once(cx: &mut TestAppContext) {
    let view = connected(cx).unwrap_or_else(|e| panic!("{e}"));
    view.update(cx, |this, _| this.grace.begin = seams::refused);
    let begun = seams::begun();
    phase(&view, cx, AppLifecyclePhase::Background);
    assert_eq!(given_up(&view, cx), Ok(()));
    assert_eq!(seams::begun(), begun + 1);
}

/// (8): one hold for repeated Backgrounds; Disconnected ends it and the
/// links at once.
#[gpui::test]
fn a1_repeated_backgrounds_hold_once_until_disconnected(cx: &mut TestAppContext) {
    let view = connected(cx).unwrap_or_else(|e| panic!("{e}"));
    let (begun, held) = (seams::begun(), seams::held());
    phase(&view, cx, AppLifecyclePhase::Inactive);
    phase(&view, cx, AppLifecyclePhase::Background);
    phase(&view, cx, AppLifecyclePhase::Background);
    assert_eq!(kept(&view, cx, "Background gave the links up"), Ok(()));
    assert_eq!((seams::begun(), seams::held()), (begun + 1, held + 1));
    phase(&view, cx, AppLifecyclePhase::Disconnected);
    assert_eq!(given_up(&view, cx), Ok(()));
    assert_eq!(seams::held(), held, "Disconnected kept the background time");
}

/// (7): a Mac asks for no background time; its Background stays Inactive.
#[gpui::test]
fn a1_a_mac_background_holds_nothing(cx: &mut TestAppContext) {
    let view = connected(cx).unwrap_or_else(|e| panic!("{e}"));
    view.update(cx, |this, _| this.on_mac = true);
    let begun = seams::begun();
    phase(&view, cx, AppLifecyclePhase::Background);
    assert_eq!(seams::begun(), begun);
    assert_eq!(kept(&view, cx, "a Mac gave the links up"), Ok(()));
    assert!(view.update(cx, |this, _| this.minimised));
    wait(cx, GRACE);
    assert_eq!(kept(&view, cx, "a Mac's links went after a grace"), Ok(()));
}
