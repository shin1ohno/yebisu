use super::*;
use crate::{
    grace::{GRACE, seams},
    recordings::{
        Recordings,
        state::Sync,
        test_support::{HOST, Host as Machine, Pad, TARGET, lines, record, uid, until},
    },
};
use gpui::{AppContext as _, Entity, TestAppContext};
use yebisu_recall::model::Moment;

const NOW: Moment = Moment(3_600_000_000);

/// The app with one saved host whose recorder answers.
fn app(cx: &mut TestAppContext) -> (Entity<Smoke>, Pad) {
    let host = Machine::new(HOST, NOW);
    let start = Moment(NOW.0 - 100_000);
    let made = record(HOST, uid(1), start, 100, 10, &lines("some", 30));
    host.add_segments(uid(1), &made);
    let pad = Pad::new(&[(TARGET, &host)]);
    let recordings = pad.start();
    let view = cx.new(Smoke::new);
    view.update(cx, |this, _| {
        this.on_mac = false;
        this.recordings = recordings;
        this.setup.hosts = vec![TARGET.into()];
    });
    (view, pad)
}

fn load(view: &Entity<Smoke>, cx: &mut TestAppContext) {
    view.update(cx, |this, _| {
        this.setup.loaded = true;
        this.poll_recordings();
    });
}

fn phase(view: &Entity<Smoke>, cx: &mut TestAppContext, phase: AppLifecyclePhase) {
    view.update(cx, |this, cx| this.lifecycle(phase, cx));
}

fn with<T>(
    view: &Entity<Smoke>,
    cx: &mut TestAppContext,
    read: impl FnOnce(&Recordings) -> T,
) -> T {
    view.update(cx, |this, _| read(&this.recordings))
}

fn run(view: &Entity<Smoke>, cx: &mut TestAppContext) -> Run {
    with(view, cx, |recordings| {
        recordings.shared.plan(|plan| plan.run)
    })
}

fn synced(view: &Entity<Smoke>, cx: &mut TestAppContext) {
    until("all is here", || {
        let state = with(view, cx, Recordings::state);
        state
            .hosts
            .first()
            .is_some_and(|one| one.sync == Sync::UpToDate)
    });
}

#[gpui::test]
fn saved_hosts_are_synced_once_they_are_read(cx: &mut TestAppContext) {
    let (view, _pad) = app(cx);
    view.update(cx, |this, _| this.poll_recordings());
    assert_eq!(
        with(&view, cx, |one| one.shared.plan(|plan| plan.hosts.len())),
        0
    );
    load(&view, cx);
    synced(&view, cx);
    let state = with(&view, cx, Recordings::state);
    assert_eq!(
        state.hosts[0].name,
        view.update(cx, |this, _| {
            this.setup.host_name(TARGET).display().to_owned()
        })
    );
}

#[gpui::test]
fn off_screen_nothing_stays_connected_and_the_return_connects_again(cx: &mut TestAppContext) {
    let (view, pad) = app(cx);
    load(&view, cx);
    synced(&view, cx);
    // The app switcher changes nothing.
    phase(&view, cx, AppLifecyclePhase::Inactive);
    assert_eq!(run(&view, cx), Run::On);
    phase(&view, cx, AppLifecyclePhase::Background);
    assert_eq!(run(&view, cx), Run::Off);
    until("the line is closed", || {
        with(&view, cx, Recordings::is_resting)
    });
    phase(&view, cx, AppLifecyclePhase::Foreground);
    assert_eq!(run(&view, cx), Run::Off);
    phase(&view, cx, AppLifecyclePhase::Active);
    assert_eq!(run(&view, cx), Run::On);
    synced(&view, cx);
    until("it has connected again", || {
        crate::recordings::shared::lock(&pad.net.dials).len() == 2
    });
}

#[gpui::test]
fn lent_time_is_used_and_no_line_is_made_in_it(cx: &mut TestAppContext) {
    let (view, _pad) = app(cx);
    load(&view, cx);
    synced(&view, cx);
    view.update(cx, |this, _| {
        this.grace.begin = seams::granted;
        this.grace.now = seams::now;
    });
    phase(&view, cx, AppLifecyclePhase::Background);
    assert_eq!(run(&view, cx), Run::Hold);
    assert!(!with(&view, cx, Recordings::is_resting));
    cx.executor().advance_clock(GRACE);
    cx.run_until_parked();
    assert_eq!(run(&view, cx), Run::Off);
    until("the line is closed", || {
        with(&view, cx, Recordings::is_resting)
    });
}

#[gpui::test]
fn a_minimised_window_on_a_mac_goes_on(cx: &mut TestAppContext) {
    let (view, _pad) = app(cx);
    view.update(cx, |this, _| this.on_mac = true);
    load(&view, cx);
    phase(&view, cx, AppLifecyclePhase::Background);
    assert_eq!(run(&view, cx), Run::On);
    phase(&view, cx, AppLifecyclePhase::Disconnected);
    assert_eq!(run(&view, cx), Run::Off);
}
