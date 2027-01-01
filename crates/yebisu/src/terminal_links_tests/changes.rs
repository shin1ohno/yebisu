//! Option B's card against every change of the screen the owner can make or a
//! host can send (device check D4): the card closes, the status line says so,
//! and its old Open does nothing. Each row is the real change: a tap on the
//! painted control, or the peer's own event over the client wire.
use super::{
    changes_peer::{Options, Peer},
    changes_scene::{
        Change, LANDSCAPE, PORTRAIT, Report, Scene, TABLE, fitted, press, ready, revision, settle,
        shown_revision, wait,
    },
    tap::{finger, target},
    touch::{activate, centre},
};
use crate::{
    app::Smoke,
    grace::Task,
    terminal_links::touch::{CHANGED, Phase},
};
use gpui::{AppLifecyclePhase, TestAppContext};
use std::{
    sync::atomic::Ordering,
    time::{Duration, Instant, SystemTime},
};

fn row(change: Change) -> String {
    format!("{change:?}")
}

/// D4: the card goes with the first draw of the changed screen, and going
/// back does not bring it back.
#[gpui::test]
fn a_change_of_the_screen_closes_the_waiting_card(cx: &mut TestAppContext) {
    let mut report = Report::default();
    for (change, [item, ..]) in TABLE {
        let mut scene = Scene::new(cx, change);
        scene.apply(change, item, &mut report);
        let shows = scene.shows_card();
        report.check(item, &row(change), !shows, "the card stayed");
        scene.back(change);
        let shows = scene.shows_card();
        report.check(item, &row(change), !shows, "the card came back");
    }
    report.done();
}

/// D4: the status line says that the screen changed. The host row reads it
/// where it belongs: on the host whose card closed, never on the other one.
#[gpui::test]
fn a_change_of_the_screen_is_said_in_the_status_line(cx: &mut TestAppContext) {
    let mut report = Report::default();
    for (change, [closes, item, _]) in TABLE {
        let mut scene = Scene::new(cx, change);
        let name = row(change);
        scene.apply(change, closes, &mut Report::default());
        match change {
            Change::Host => {
                let status = scene.status();
                report.check(item, &name, status != CHANGED, "host b names host a's card");
                scene.back(change);
            }
            // The sheet lies over the line: the text is there, and is read
            // once the sheet is closed.
            Change::Settings => {
                let status = scene.status();
                report.check(
                    item,
                    &name,
                    status == CHANGED,
                    &format!("sheet: {status:?}"),
                );
                scene.back(change);
            }
            // More output does not wipe it.
            Change::Output | Change::PaneOutput | Change::Output2 => scene.back(change),
            _ => {}
        }
        let said = scene.said();
        report.check(item, &name, said.is_ok(), &format!("{said:?}"));
        if change == Change::Lost {
            // Read before the reconnect; the new link says its own state.
            scene.back(change);
            let status = scene.status();
            report.check(
                item,
                &name,
                status != CHANGED,
                "the new link names the old card",
            );
        }
    }
    report.done();
}

/// D4: an Open captured before the change opens nothing behind it, neither
/// as a late callback nor as a tap where the button was, also after the way
/// back to the same address at the same place.
#[gpui::test]
fn the_old_open_does_nothing_after_a_change(cx: &mut TestAppContext) {
    let mut report = Report::default();
    for (change, [_, _, item]) in TABLE {
        let mut scene = Scene::new(cx, change);
        let name = row(change);
        let there = scene.apply_and_open(change);
        // Without the card the late callback would have tested nothing.
        assert!(there, "{name}: the card was gone before the late callback");
        let nothing = (0, None);
        let opened = scene.opened();
        report.check(
            item,
            &name,
            opened == nothing,
            &format!("callback: {opened:?}"),
        );
        scene.cx.run_until_parked();
        let changed = Scene::changed(change, None);
        wait(&scene.view, scene.cx, "the change went away", changed);
        scene.open_again();
        let opened = scene.opened();
        report.check(
            item,
            &name,
            opened == nothing,
            &format!("later: {opened:?}"),
        );
        let shows = scene.shows_card();
        report.check(item, &name, !shows, "the card came back");
        scene.back(change);
        scene.open_again();
        let opened = scene.opened();
        report.check(
            item,
            &name,
            opened == nothing,
            &format!("way back: {opened:?}"),
        );
        let shows = scene.shows_card();
        report.check(item, &name, !shows, "the card came back on the way back");
        if change != Change::Popup {
            let input = scene.input();
            report.check(item, &name, input == "[]", &format!("the host got {input}"));
        }
    }
    report.done();
}

/// D4: turning the iPad gives the window a new size and nothing else: no
/// touch, no key and, with the first peer, no new frame either.
#[gpui::test]
fn a_turn_of_the_window_closes_the_card_says_so_and_disarms_it(cx: &mut TestAppContext) {
    let mut report = Report::default();
    for (from, to) in [(LANDSCAPE, PORTRAIT), (PORTRAIT, LANDSCAPE)] {
        for resizes in [false, true] {
            let name = format!(
                "to {} x {}, {}",
                f32::from(to.width),
                f32::from(to.height),
                if resizes { "answered" } else { "no answer" }
            );
            let options = Options {
                resizes,
                ..Options::default()
            };
            let mut scene = Scene::at(cx, from, Change::Output, options.clone());
            scene.cx.simulate_resize(to);
            scene.cx.run_until_parked();
            let shows = scene.shows_card();
            report.check("D4.28", &name, !shows, "the card stayed after the turn");
            let said = scene.said();
            report.check("D4.29", &name, said.is_ok(), &format!("{said:?}"));
            if resizes {
                fitted(&scene.view, scene.cx);
            }
            scene.cx.simulate_resize(from);
            scene.cx.run_until_parked();
            let shows = scene.shows_card();
            report.check(
                "D4.28",
                &name,
                !shows,
                "the card came back with the turn back",
            );

            let mut scene = Scene::at(cx, from, Change::Output, options);
            let there = scene.turn_and_open(to);
            assert!(there, "{name}: the card was gone before the late callback");
            let nothing = (0, None);
            let opened = scene.opened();
            report.check(
                "D4.30",
                &name,
                opened == nothing,
                &format!("callback: {opened:?}"),
            );
            for way in ["after the turn", "after the turn back"] {
                scene.open_again();
                let opened = scene.opened();
                report.check(
                    "D4.30",
                    &name,
                    opened == nothing,
                    &format!("{way}: {opened:?}"),
                );
                let shows = scene.shows_card();
                report.check(
                    "D4.30",
                    &name,
                    !shows,
                    &format!("{way}: the card came back"),
                );
                scene.cx.simulate_resize(from);
                scene.cx.run_until_parked();
            }
        }
    }
    report.done();
}

/// D4: Herdr's answer for a wrapped address, coming after the screen changed,
/// opens nothing and fills no card: in the poll that follows the new frame
/// with no draw between them, and after a draw of the new frame.
#[gpui::test]
fn a_late_answer_opens_nothing_on_a_changed_screen(cx: &mut TestAppContext) {
    let mut report = Report::default();
    for drawn_first in [false, true] {
        let name = if drawn_first {
            "drawn first"
        } else {
            "no draw between"
        };
        let mut scene = Scene::new(cx, Change::Output);
        scene.tap("url-card-cancel");
        scene.peers[0].hold_answers();
        let at = target(&scene.view, scene.cx, "wrapped");
        let shown = press(&scene.view, scene.cx, name, at);
        assert_eq!(shown.phase(), Phase::Resolving, "{name}");
        let open = centre(scene.cx, "url-card-open");
        let before = revision(&scene.view, scene.cx);
        scene.peers[0].print();
        let deadline = Instant::now() + Duration::from_secs(30);
        // The answer waits in the reader's mailbox, not polled yet.
        let answered = |this: &Smoke| {
            let live = this.terminal.link.inbox.lock();
            live.is_ok_and(|live| live.link_resolve.answered())
        };
        let peer = &scene.peers[0];
        let (left, status) = loop {
            let seen = scene.view.update(scene.cx, |this, cx| {
                this.poll_terminal(cx);
                if shown_revision(this) == before {
                    return None;
                }
                if drawn_first {
                    return Some((None, String::new()));
                }
                assert!(peer.release(), "Herdr was not asked");
                while !answered(this) {
                    assert!(Instant::now() < deadline, "no answer");
                    std::thread::sleep(Duration::from_millis(1));
                }
                this.poll_terminal(cx);
                Some((
                    this.terminal.url_actions.card.clone(),
                    this.terminal_status(),
                ))
            });
            if let Some(seen) = seen {
                break seen;
            }
            assert!(Instant::now() < deadline, "no new frame");
            std::thread::sleep(Duration::from_millis(1));
        };
        if drawn_first {
            scene.cx.run_until_parked();
            assert!(scene.peers[0].release(), "Herdr was not asked");
            while !scene.view.read_with(scene.cx, |this, _| answered(this)) {
                assert!(Instant::now() < deadline, "no answer");
                std::thread::sleep(Duration::from_millis(1));
            }
        } else {
            let gone = left.is_none();
            report.check("D4.31", name, gone, &format!("the answer filled {left:?}"));
            report.check(
                "D4.31",
                name,
                status == CHANGED,
                &format!("status {status:?}"),
            );
        }
        settle(&scene.view, scene.cx);
        finger(scene.cx, open);
        let until = Instant::now() + Duration::from_secs(1);
        while Instant::now() < until {
            scene
                .view
                .update(scene.cx, |this, cx| this.poll_terminal(cx));
            scene.cx.run_until_parked();
            std::thread::sleep(Duration::from_millis(10));
        }
        let opened = scene.opened();
        report.check("D4.31", name, opened == (0, None), &format!("{opened:?}"));
        let shows = scene.shows_card();
        report.check("D4.31", name, !shows, "a card is shown");
    }
    report.done();
}

/// Background time the system grants, or refuses.
fn background_time(granted: bool) -> fn() -> Option<Task> {
    if granted {
        || Some(Box::new(()))
    } else {
        || None
    }
}

/// D4: the app leaving the front closes the card, and the status line says so
/// after the return: to the same link within the background grace, and to a
/// link dialed again once the grace ran out (docs/terminal-links.md). While
/// no link is up again, the line gives the reason instead.
#[gpui::test]
fn leaving_the_front_closes_the_card_and_the_return_says_so(cx: &mut TestAppContext) {
    let mut report = Report::default();
    for name in ["link kept", "link dialed again", "first dial failed"] {
        let kept = name == "link kept";
        let mut scene = Scene::new(cx, Change::Output);
        let (client, peer) = Peer::connect(Options::default());
        if name == "first dial failed" {
            peer.hang_up();
        }
        let generation = scene.view.update(scene.cx, |this, _| {
            this.on_mac = false;
            this.grace.begin = background_time(kept);
            // The trip takes no time, however slow this machine is.
            this.grace.now = || SystemTime::UNIX_EPOCH;
            this.terminal.test_client = Some(client);
            this.terminal.link.generation
        });
        let phase = |scene: &mut Scene, phase| {
            scene
                .view
                .update(scene.cx, |this, cx| this.lifecycle(phase, cx));
            scene.cx.run_until_parked();
        };
        scene.cx.deactivate_window();
        phase(&mut scene, AppLifecyclePhase::Inactive);
        phase(&mut scene, AppLifecyclePhase::Background);
        let gone = !scene.shows_card();
        assert!(gone, "{name}: the card outlived the front");
        phase(&mut scene, AppLifecyclePhase::Foreground);
        phase(&mut scene, AppLifecyclePhase::Active);
        activate(&scene.view, scene.cx);
        if name == "first dial failed" {
            wait(&scene.view, scene.cx, "the dial did not fail", |this| {
                // Neither the old link's own text nor `Connecting…`.
                let over = this.terminal.link.drained.load(Ordering::Acquire);
                over && this.terminal.live.status.starts_with("Disconnected")
            });
            let (status, reason) = scene.view.read_with(scene.cx, |this, _| {
                (this.terminal_status(), this.terminal.live.status.clone())
            });
            report.check(
                "D4.23",
                name,
                status == reason,
                &format!("{status:?} hides {reason:?}"),
            );
            scene.redial();
        } else {
            wait(
                &scene.view,
                scene.cx,
                "the terminal did not come back",
                ready,
            );
            if !kept {
                scene.peers.insert(0, peer);
            }
        }
        settle(&scene.view, scene.cx);
        let now = scene
            .view
            .read_with(scene.cx, |this, _| this.terminal.link.generation);
        assert_eq!(now == generation, kept, "{name}: the wrong return");
        let said = scene.said();
        report.check("D4.23", name, said.is_ok(), &format!("{said:?}"));
        let shows = scene.shows_card();
        report.check("D4.23", name, !shows, "the card came back");
    }
    report.done();
}
