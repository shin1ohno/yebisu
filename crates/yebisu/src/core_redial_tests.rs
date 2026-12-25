use super::*;
use crate::{
    core_mock::{Host, paste::Probe},
    shell::HerdrKind,
};
use gpui::{Entity, TestAppContext};
use std::sync::atomic::Ordering;

const HOST: &str = "redial-host";

fn backend() -> sheprd_core_client::CoreBackend {
    crate::core_mock::recorded(false)
        .unwrap_or_else(|e| panic!("peer: {e}"))
        .0
}

#[track_caller]
fn wait(view: &Entity<Smoke>, cx: &mut TestAppContext, what: &str, done: fn(&Smoke) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !view.update(cx, |this, cx| {
        this.poll_hidden(cx);
        this.poll_terminal(cx);
        done(this)
    }) {
        assert!(Instant::now() < deadline, "{what}");
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn hidden(this: &Smoke) -> &TerminalView {
    this.board
        .hidden_core
        .get(HOST)
        .unwrap_or_else(|| panic!("the Herdr 2 view is not hidden"))
}

fn hidden_mut(this: &mut Smoke) -> &mut TerminalView {
    this.board
        .hidden_core
        .get_mut(HOST)
        .unwrap_or_else(|| panic!("the Herdr 2 view is not hidden"))
}

/// A connected Herdr 2 view of `HOST`, hidden behind its Herdr 1, whose
/// link the returned probe can end.
fn hidden_view(cx: &mut TestAppContext) -> (Entity<Smoke>, &mut gpui::VisualTestContext, Probe) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let probe = Probe::default();
    let (first, _) = Host::default()
        .with_paste(false, probe.clone())
        .unwrap_or_else(|e| panic!("peer: {e}"));
    view.update(cx, |this, cx| {
        this.select_host(HOST);
        this.connect_core_using(cx, move |_| Ok(first));
    });
    wait(&view, cx, "the first connection", |this| {
        this.terminal.live.connected
    });
    view.update(cx, |this, _| this.select_host_kind(HOST, HerdrKind::Herdr1));
    (view, cx, probe)
}

fn end_link(view: &Entity<Smoke>, cx: &mut TestAppContext, probe: &Probe) {
    probe.close.store(true, Ordering::Release);
    wait(view, cx, "the hidden link ends", |this| {
        !hidden(this).live.connected && hidden(this).core.as_ref().is_some_and(|c| c.finished())
    });
}

#[test]
fn attempts_back_off_and_stop_after_six() {
    let start = Instant::now();
    let mut redial = Redial::default();
    let mut at = start;
    let mut dialed = Vec::new();
    // Poll every 500 ms for 5 minutes with the link ended throughout.
    while at < start + Duration::from_secs(300) {
        if redial.due(at) {
            dialed.push(at.duration_since(start).as_millis() / 500);
        }
        at += Duration::from_millis(500);
    }
    // 1, 2, 5, 10, 30 and 60 s after the link is seen ended (the poll after
    // each attempt here), then nothing: in half-second polls.
    assert_eq!(dialed, [2, 7, 18, 39, 100, 221]);
    assert!(redial.gave_up());
}

#[test]
fn only_thirty_connected_seconds_clear_the_attempts() {
    let start = Instant::now();
    let mut redial = Redial::default();
    assert!(!redial.due(start));
    assert!(redial.due(start + Duration::from_secs(1)));
    // Connected for 29 s, then lost again: the next wait is the second one.
    redial.connected(start + Duration::from_secs(2));
    redial.connected(start + Duration::from_secs(31));
    let lost = start + Duration::from_secs(32);
    assert!(!redial.due(lost));
    assert!(!redial.due(lost + Duration::from_secs(1)));
    assert!(redial.due(lost + Duration::from_secs(2)));
    // Connected for 30 s: the next loss waits one second again.
    let back = lost + Duration::from_secs(3);
    redial.connected(back);
    redial.connected(back + SETTLED);
    let lost = back + SETTLED + Duration::from_secs(1);
    assert!(!redial.due(lost));
    assert!(redial.due(lost + Duration::from_secs(1)));
    redial.reset();
    assert_eq!(redial, Redial::default());
}

#[gpui::test]
fn a_lost_hidden_link_is_dialed_again(cx: &mut TestAppContext) {
    let (view, cx, probe) = hidden_view(cx);
    end_link(&view, cx, &probe);
    let start = Instant::now();
    view.update(cx, |this, cx| {
        this.redial.enabled = true;
        hidden_mut(this).core_test_backend = Some(backend());
        this.poll_core_redial_at(start, cx);
        assert!(
            hidden(this).core_test_backend.is_some(),
            "dialed before the first wait"
        );
        this.poll_core_redial_at(start + Duration::from_secs(1), cx);
        assert!(hidden(this).core_test_backend.is_none(), "not dialed");
    });
    wait(&view, cx, "the hidden view reconnects", |this| {
        hidden(this).live.connected
    });
}

#[gpui::test]
fn a_lost_shown_link_is_dialed_again(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let probe = Probe::default();
    let (first, _) = Host::default()
        .with_paste(false, probe.clone())
        .unwrap_or_else(|e| panic!("peer: {e}"));
    view.update(cx, |this, cx| {
        this.select_host(HOST);
        this.connect_core_using(cx, move |_| Ok(first));
    });
    wait(&view, cx, "the first connection", |this| {
        this.terminal.live.connected
    });
    probe.close.store(true, Ordering::Release);
    wait(&view, cx, "the shown link ends", |this| {
        !this.terminal.live.connected && this.terminal.core.as_ref().is_some_and(|c| c.finished())
    });
    let start = Instant::now();
    view.update(cx, |this, cx| {
        this.redial.enabled = true;
        this.terminal.core_test_backend = Some(backend());
        this.poll_core_redial_at(start, cx);
        this.poll_core_redial_at(start + Duration::from_secs(1), cx);
        assert!(this.terminal.core_test_backend.is_none(), "not dialed");
    });
    wait(&view, cx, "the shown view reconnects", |this| {
        this.terminal.live.connected
    });
}

#[gpui::test]
fn nothing_redials_when_it_should_not(cx: &mut TestAppContext) {
    // Off (host tests' default), Tap reconnect, and a detached view.
    for case in ["off", "tap", "detached"] {
        let (view, cx, probe) = hidden_view(cx);
        if case == "detached" {
            view.update(cx, |this, _| {
                this.select_host_kind(HOST, HerdrKind::Herdr2);
                this.detach_core();
                this.select_host_kind(HOST, HerdrKind::Herdr1);
            });
        } else {
            end_link(&view, cx, &probe);
        }
        let start = Instant::now();
        view.update(cx, |this, cx| {
            this.redial.enabled = case != "off";
            if case == "tap" {
                hidden_mut(this).reconnect.automatic = false;
            }
            hidden_mut(this).core_test_backend = Some(backend());
            for second in 0..400 {
                this.poll_core_redial_at(start + Duration::from_secs(second), cx);
            }
            assert!(
                hidden(this).core_test_backend.is_some(),
                "{case}: a dial took the backend"
            );
        });
    }
}

#[gpui::test]
fn an_incompatible_server_is_never_dialed_again(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    view.update(cx, |this, _| {
        this.select_host_kind(HOST, HerdrKind::Herdr2);
        let generation = this.terminal.link.reset_for_core();
        this.terminal.core = Some(
            crate::core::Session::start(
                HOST.into(),
                generation,
                this.terminal.link.inbox.clone(),
                || {
                    Err(crate::Error::Core(sheprd_core_client::Error::Compat(
                        sheprd_core_client::hello::Mismatch::Newer(u32::MAX),
                    )))
                },
                None,
                crate::shell::single_pane::Mailbox::detached(),
            )
            .unwrap_or_else(|e| panic!("start: {e}")),
        );
        this.select_host_kind(HOST, HerdrKind::Herdr1);
    });
    wait(&view, cx, "the dial fails", |this| {
        hidden(this).core.as_ref().and_then(|c| c.ended()) == Some(INCOMPATIBLE)
    });
    let start = Instant::now();
    view.update(cx, |this, cx| {
        this.redial.enabled = true;
        hidden_mut(this).core_test_backend = Some(backend());
        for second in 0..400 {
            this.poll_core_redial_at(start + Duration::from_secs(second), cx);
        }
        assert!(hidden(this).core_test_backend.is_some(), "dialed again");
    });
}

#[gpui::test]
fn failed_dials_stop_after_six_and_reconnect_starts_over(cx: &mut TestAppContext) {
    let (view, cx, probe) = hidden_view(cx);
    end_link(&view, cx, &probe);
    let mut at = Instant::now();
    // No backend: every dial fails in a host test (`dial_core`).
    for attempt in 1..=GIVE_UP {
        view.update(cx, |this, cx| {
            this.redial.enabled = true;
            this.poll_core_redial_at(at, cx);
            at += Duration::from_secs(61);
            this.poll_core_redial_at(at, cx);
        });
        wait(&view, cx, "the dial fails", |this| {
            hidden(this)
                .core
                .as_ref()
                .is_some_and(|c| c.ended().is_some())
        });
        view.update(cx, |this, _| {
            assert_eq!(hidden(this).redial.attempts, attempt);
        });
    }
    view.update(cx, |this, cx| {
        assert!(hidden(this).redial.gave_up());
        hidden_mut(this).core_test_backend = Some(backend());
        for _ in 0..10 {
            at += Duration::from_secs(61);
            this.poll_core_redial_at(at, cx);
        }
        assert!(
            hidden(this).core_test_backend.is_some(),
            "dialed after giving up"
        );
        this.reset_redials();
        assert_eq!(hidden(this).redial, Redial::default());
    });
}

#[gpui::test]
fn issue_1349_a_view_that_gave_up_is_dialed_when_the_network_returns(cx: &mut TestAppContext) {
    use crate::network_path::NetworkPath;
    let online = NetworkPath {
        v4: Some(std::net::Ipv4Addr::new(10, 0, 0, 1).into()),
        ..NetworkPath::default()
    };
    let (view, cx, probe) = hidden_view(cx);
    end_link(&view, cx, &probe);
    let mut at = Instant::now();
    view.update(cx, |this, cx| {
        this.redial.enabled = true;
        this.redial.path.report(online);
        this.poll_core_redial_at(at, cx);
        // The network goes; every dial fails (no backend in a host test).
        this.redial.path.report(NetworkPath::default());
    });
    for _ in 1..=GIVE_UP {
        at += Duration::from_secs(61);
        view.update(cx, |this, cx| {
            this.poll_core_redial_at(at, cx);
            at += Duration::from_secs(61);
            this.poll_core_redial_at(at, cx);
        });
        wait(&view, cx, "the dial fails", |this| {
            hidden(this)
                .core
                .as_ref()
                .is_some_and(|c| c.ended().is_some())
        });
    }
    view.update(cx, |this, cx| {
        assert!(hidden(this).redial.gave_up());
        hidden_mut(this).core_test_backend = Some(backend());
        for _ in 0..10 {
            at += Duration::from_secs(61);
            this.poll_core_redial_at(at, cx);
        }
        assert!(
            hidden(this).core_test_backend.is_some(),
            "dialed without a network"
        );
        this.redial.path.report(online);
        this.poll_core_redial_at(at, cx);
        this.poll_core_redial_at(at + Duration::from_secs(1), cx);
        assert!(hidden(this).core_test_backend.is_none(), "not dialed");
    });
    wait(&view, cx, "the view reconnects without a tap", |this| {
        hidden(this).live.connected
    });
}

/// A core that the host cannot start is refused the same way each time: a few
/// attempts in a row, then it waits for the person. Another end in between
/// starts the count over.
#[gpui::test]
fn issue_126_a_core_the_host_cannot_start_is_not_dialed_on_and_on(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let refuse = |view: &Entity<Smoke>, cx: &mut gpui::VisualTestContext| {
        view.update(cx, |this, _| {
            let hidden = hidden_mut(this);
            let generation = hidden.link.reset_for_core();
            let session = crate::core::Session::start(
                HOST.into(),
                generation,
                hidden.link.inbox.clone(),
                || Err(crate::core::StartFailure::Missing.into()),
                None,
                crate::shell::single_pane::Mailbox::detached(),
            );
            hidden.core = Some(session.unwrap_or_else(|e| panic!("start: {e}")));
        });
        wait(view, cx, "the core does not start", |this| {
            hidden(this).core.as_ref().and_then(|c| c.ended()) == Some(NOT_STARTED)
        });
    };
    view.update(cx, |this, _| {
        this.select_host_kind(HOST, HerdrKind::Herdr2);
        this.terminal.link.reset_for_core();
        this.select_host_kind(HOST, HerdrKind::Herdr1);
        this.redial.enabled = true;
    });
    let mut at = Instant::now();
    let mut dials = 0;
    for _ in 0..GIVE_UP {
        refuse(&view, cx);
        view.update(cx, |this, cx| {
            hidden_mut(this).core_test_backend = Some(backend());
            for _ in 0..100 {
                at += Duration::from_secs(1);
                this.poll_core_redial_at(at, cx);
                if hidden_mut(this).core_test_backend.is_none() {
                    dials += 1;
                    break;
                }
            }
        });
    }
    assert_eq!(dials, 3, "as many as after a lost network");
    let mut redial = Redial::default();
    let day = Duration::from_secs(86_400);
    let mut tries = |redial: &mut Redial, not_started: bool| {
        let mut due = false;
        for _ in 0..2 {
            at += day;
            due = if not_started {
                redial.due_not_started(at)
            } else {
                redial.due(at)
            };
        }
        due
    };
    for _ in 0..3 {
        assert!(tries(&mut redial, true));
    }
    assert!(!tries(&mut redial.clone(), true), "a fourth in a row");
    assert!(tries(&mut redial, false), "the network failed in between");
    assert!(tries(&mut redial, true), "the count did not start over");
}
