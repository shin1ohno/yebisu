#![cfg(any())] // PORTING: not adapted to the input port yet
//! Herdr 1 links that end on their own are dialed again too (owner,
//! 2026-12-06); a link stopped on purpose or by a version mismatch is not.
use super::*;
use crate::{mock_peer, shell::HerdrKind};
use gpui::{Entity, TestAppContext, VisualTestContext};
use sheprd_client::VersionMismatch;

const HOST: &str = "redial-herdr1";
const OTHER: &str = "redial-other";

#[track_caller]
fn wait(view: &Entity<Smoke>, cx: &mut VisualTestContext, what: &str, done: fn(&Smoke) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !view.update(cx, |this, cx| {
        this.poll_terminal(cx);
        done(this)
    }) {
        assert!(Instant::now() < deadline, "{what}");
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn client() -> sheprd_client::Client {
    mock_peer::connect().unwrap_or_else(|e| panic!("peer: {e}"))
}

fn hidden(this: &Smoke) -> &TerminalView {
    this.board
        .hidden
        .get(HOST)
        .unwrap_or_else(|| panic!("the Herdr 1 view is not hidden"))
}

fn hidden_mut(this: &mut Smoke) -> &mut TerminalView {
    this.board
        .hidden
        .get_mut(HOST)
        .unwrap_or_else(|| panic!("the Herdr 1 view is not hidden"))
}

/// A connected Herdr 1 view of `HOST`, shown.
fn shown(cx: &mut TestAppContext) -> (Entity<Smoke>, &mut VisualTestContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    view.update(cx, |this, cx| {
        this.select_host_kind(HOST, HerdrKind::Herdr1);
        this.terminal.test_client = Some(client());
        this.start_herdr1_connection(HOST.into(), cx);
    });
    wait(&view, cx, "the first connection", |this| {
        this.terminal.live.connected
    });
    (view, cx)
}

/// The same view, hidden behind `OTHER`.
fn hidden_view(cx: &mut TestAppContext) -> (Entity<Smoke>, &mut VisualTestContext) {
    let (view, cx) = shown(cx);
    view.update(cx, |this, _| {
        this.select_host_kind(OTHER, HerdrKind::Herdr1)
    });
    wait(&view, cx, "the view is hidden and connected", |this| {
        hidden(this).live.connected
    });
    (view, cx)
}

/// Ends the link under the view, with no pause: the reader drains on the
/// same link, as after a lost transport. (A lost transport also reports
/// Disconnected; this cancel does not, so the view's last status may still
/// read connected.)
fn lose(view: &mut TerminalView) {
    if let Some(handle) = view.link.handle.as_ref() {
        handle.disconnect();
    }
}

/// The reader drained and its thread returned: `drained` is set just before
/// it returns, and a dial waits for the thread (`Link::prepare_connection`).
fn ended(link: &crate::link::Link) -> bool {
    link.drained.load(Ordering::Acquire) && link.reader.as_ref().is_none_or(|r| r.is_finished())
}

#[gpui::test]
fn a_lost_hidden_herdr1_link_is_dialed_again(cx: &mut TestAppContext) {
    let (view, cx) = hidden_view(cx);
    view.update(cx, |this, _| lose(hidden_mut(this)));
    wait(&view, cx, "the hidden link ends", |this| {
        ended(&hidden(this).link)
    });
    let start = Instant::now();
    view.update(cx, |this, cx| {
        this.redial.enabled = true;
        hidden_mut(this).test_client = Some(client());
        this.poll_core_redial_at(start, cx);
        assert!(hidden(this).test_client.is_some(), "dialed before the wait");
        this.poll_core_redial_at(start + Duration::from_secs(1), cx);
        assert!(hidden(this).test_client.is_none(), "not dialed");
    });
    wait(&view, cx, "the hidden view reconnects", |this| {
        hidden(this).live.connected
    });
}

#[gpui::test]
fn a_lost_shown_herdr1_link_is_dialed_again(cx: &mut TestAppContext) {
    let (view, cx) = shown(cx);
    view.update(cx, |this, _| lose(&mut this.terminal));
    wait(&view, cx, "the shown link ends", |this| {
        ended(&this.terminal.link)
    });
    let start = Instant::now();
    view.update(cx, |this, cx| {
        this.redial.enabled = true;
        this.terminal.test_client = Some(client());
        this.poll_core_redial_at(start, cx);
        this.poll_core_redial_at(start + Duration::from_secs(1), cx);
        assert!(this.terminal.test_client.is_none(), "not dialed");
    });
    wait(&view, cx, "the shown view reconnects", |this| {
        this.terminal.live.connected
    });
}

#[gpui::test]
fn a_herdr1_link_stopped_on_purpose_or_mismatched_is_not_dialed(cx: &mut TestAppContext) {
    for case in ["off", "tap", "paused", "mismatch"] {
        let (view, cx) = hidden_view(cx);
        view.update(cx, |this, _| {
            let target = hidden_mut(this);
            if case == "paused" {
                target.link.pause();
            } else {
                lose(target);
            }
        });
        if case == "paused" {
            // As the next poll draws it: not connected, and its old reader
            // gone, so a dial made by mistake would take the client.
            wait(&view, cx, "the paused view shows it", |this| {
                !hidden(this).live.connected && hidden(this).link.retired_readers_finished()
            });
        } else {
            wait(&view, cx, "the hidden link ends", |this| {
                ended(&hidden(this).link)
            });
        }
        let start = Instant::now();
        view.update(cx, |this, cx| {
            this.redial.enabled = case != "off";
            let target = hidden_mut(this);
            if case == "tap" {
                target.reconnect.automatic = false;
            }
            if case == "mismatch" {
                let _ = target
                    .live
                    .version_mismatch
                    .set(VersionMismatch::DaemonOutdated {
                        server_version: None,
                    });
            }
            target.test_client = Some(client());
            for second in 0..400 {
                this.poll_core_redial_at(start + Duration::from_secs(second), cx);
            }
            assert!(
                hidden(this).test_client.is_some(),
                "{case}: a dial took the client"
            );
        });
    }
}

#[gpui::test]
fn reconnect_starts_a_herdr1_views_attempts_over(cx: &mut TestAppContext) {
    let (view, cx) = hidden_view(cx);
    view.update(cx, |this, _| {
        let start = Instant::now();
        hidden_mut(this).redial.connected(start);
        let _ = hidden_mut(this).redial.due(start);
        assert!(hidden_mut(this).redial.due(start + Duration::from_secs(1)));
        assert_ne!(hidden(this).redial, Redial::default());
        this.reset_redials();
        assert_eq!(hidden(this).redial, Redial::default());
    });
}

/// Owner report 2026-12-07: a redial under the Add host sheet retired the
/// window's text client, and no field could raise the keyboard. The sheet
/// holds the focus, so the redial's request must not be submitted; it may be
/// again once the sheet gives the focus back. This checks the condition; the
/// iOS-only request that applies it is checked in the Simulator
/// (`testSH1156SheetFieldsKeyboard`).
#[gpui::test]
fn a_redial_under_a_sheet_leaves_the_text_client_to_the_sheet(cx: &mut TestAppContext) {
    let (view, cx) = shown(cx);
    cx.run_until_parked();
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            assert!(this.retirement_owner_focused(false, window), "no terminal");
            this.footer_tap(crate::shell::footer::FooterItem::Hosts, window, cx);
            this.hosts_open_add(crate::shell::add_host::SheetMode::Add, "", cx);
            lose(&mut this.terminal);
        })
    });
    wait(&view, cx, "the shown link ends", |this| {
        ended(&this.terminal.link)
    });
    let start = Instant::now();
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.redial.enabled = true;
            this.terminal.test_client = Some(client());
            this.poll_core_redial_at(start, cx);
            this.poll_core_redial_at(start + Duration::from_secs(1), cx);
            assert!(this.terminal.test_client.is_none(), "not dialed");
            // Every other condition of a request holds: only the focus stops it.
            assert!(this.begin_text_retirement(40).is_some());
            this.cancel_text_retirement();
            assert!(!this.retirement_owner_focused(false, window));
        })
    });
    wait(&view, cx, "the shown view reconnects", |this| {
        this.terminal.live.connected
    });
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            assert!(!this.retirement_owner_focused(false, window));
            this.hosts_close(cx);
            this.return_keys_to_terminal(window, cx);
        })
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        view.update(cx, |this, _| {
            assert!(this.terminal.input.requires_gesture());
            assert!(this.retirement_owner_focused(false, window));
        })
    });
}
