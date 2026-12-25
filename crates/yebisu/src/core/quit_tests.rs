//! Leaving yebisu ends no program: Background and a quit only drop the link.
//! yebisu has code that ends terminals and stops servers, for Close Pane and
//! empty spaces; none of it may run because the view goes away.
use super::{
    Command, Session,
    store::{self, Saved, Tab, Workspace},
    vacate::set_test_stopper,
};
use crate::app::Smoke;
use gpui::{AppContext as _, AppLifecyclePhase, TestAppContext};
use sheprd_backend::{Size, TerminalId};
use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

#[track_caller]
fn wait(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !done() {
        assert!(Instant::now() < deadline, "timed out: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// A layout with t1 and t2 in a tab each.
fn two_tabs(root: &Path, host: &str) -> crate::Result<()> {
    let tab = |id: &str| {
        Ok::<_, crate::Error>(Tab {
            id: id.into(),
            label: id.into(),
            layout: Saved {
                ids: vec![TerminalId::new(id)?],
                ..Saved::default()
            },
        })
    };
    let workspace = Workspace {
        created: 1,
        tabs: vec![tab("t1")?, tab("t2")?],
        ..Workspace::default()
    };
    store::save_workspace(Some(root), host, "default", &workspace)
}

/// Shows both tabs of `host`, then leaves: through Background or at once.
fn leave(cx: &mut TestAppContext, host: &str, background: bool) -> crate::Result<()> {
    let root = std::env::temp_dir().join(format!("yq{:x}{host}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    two_tabs(&root, host)?;
    let peer = crate::core_mock::Host::default();
    let stops = Arc::new(AtomicUsize::new(0));
    let counted = stops.clone();
    set_test_stopper(
        host,
        Arc::new(move |_, _| {
            counted.fetch_add(1, Ordering::AcqRel);
            Err(crate::Error::Ssh("no stop in this test".into()))
        }),
    );
    let (backend, _receipts) = peer.recorded(false)?;
    let view = cx.new(Smoke::new);
    let size = Size::new(80, 24)?;
    let saved = root.clone();
    let finished = view.update(cx, |this, _| {
        this.select_host(host);
        this.terminal.core_mode = true;
        this.terminal.open = true;
        let generation = this.terminal.link.reset();
        let session = Session::start(
            host.into(),
            generation,
            this.terminal.link.inbox.clone(),
            move || Ok(backend),
            Some(saved),
            crate::shell::single_pane::Mailbox::detached(),
        )?;
        let finished = session.finished.clone();
        session.send(Command::Resize(size))?;
        session.send(Command::SelectTab("t2".into()))?;
        this.terminal.core = Some(session);
        Ok::<_, crate::Error>(finished)
    })?;
    wait("both tabs are shown", || {
        view.update(cx, |this, cx| this.poll_terminal(cx));
        let shown = peer.asked("terminal.attach");
        ["t1", "t2"]
            .iter()
            .all(|id| shown.iter().any(|params| params["terminal"] == **id))
    });
    if background {
        view.update(cx, |this, cx| {
            this.lifecycle(AppLifecyclePhase::Background, cx);
        });
    }
    drop(view);
    // The app lets a dropped view go at its next update.
    cx.update(|_| {});
    wait("the worker ends", || finished.load(Ordering::Acquire));
    std::fs::remove_dir_all(&root)?;
    for method in ["terminal.kill", "server.stop"] {
        let sent = peer.asked(method);
        assert!(sent.is_empty(), "{method} was sent: {sent:?}");
    }
    assert_eq!(stops.load(Ordering::Acquire), 0, "a server was stopped");
    let (second, _receipts) = peer.recorded(false)?;
    let listed = second.core().list(false)?.terminals;
    for id in ["t1", "t2"] {
        assert!(
            listed.iter().any(|terminal| terminal.address == id
                && terminal.state == sheprd_core_client::wire::TerminalState::Live),
            "{id} is gone"
        );
    }
    Ok(())
}

#[gpui::test]
fn issue_294_quitting_ends_no_program_on_the_host(cx: &mut TestAppContext) {
    leave(cx, "quit-peer", false).unwrap_or_else(|e| panic!("{e}"));
}

#[gpui::test]
fn issue_219_background_then_a_quit_ends_no_program_on_the_host(cx: &mut TestAppContext) {
    leave(cx, "background-peer", true).unwrap_or_else(|e| panic!("{e}"));
}
