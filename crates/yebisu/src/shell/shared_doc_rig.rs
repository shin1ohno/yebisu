//! A window on a mock Herdr 2 host whose shared layout a test writes.
use crate::{
    app::Smoke,
    core::{Session, herdr_doc_sync},
    core_mock::Host,
    shell::single_pane::Mailbox,
};
use gpui::{Entity, TestAppContext, VisualTestContext};
use serde_json::{Value, json};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

pub(crate) struct Shared {
    pub(crate) view: Entity<Smoke>,
    pub(crate) host: Host,
    root: PathBuf,
}

/// A block of terminal `address`, with pane id `p-<address>`.
pub(crate) fn block(address: &str) -> Value {
    json!({"id": format!("p-{address}"), "type": "block", "content": {"terminal": address}})
}

/// A tab whose root is `kind` of `children`.
pub(crate) fn tab(id: &str, kind: &str, children: Vec<Value>) -> Value {
    json!({"id": id, "name": "", "root": {"id": id, "type": kind, "children": children}})
}

impl Shared {
    /// Opens a host with `doc` and the live terminals `live`.
    pub(crate) fn open<'a>(
        cx: &'a mut TestAppContext,
        name: &str,
        doc: Value,
        live: &[&str],
    ) -> (Self, &'a mut VisualTestContext) {
        let host = Host::default();
        host.set_live(live);
        host.doc().set_silent(doc);
        let (backend, _) = host.recorded(false).unwrap_or_else(|e| panic!("mock: {e}"));
        let root = std::env::temp_dir().join(format!("yebisu-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
        view.update(cx, |this, _| {
            this.select_host(name);
            let generation = this.terminal.link.reset_for_core();
            this.terminal.core_mode = true;
            this.terminal.open = true;
            this.terminal.live = crate::live::Live::default();
            let session = Session::start_doc(
                name.into(),
                generation,
                this.terminal.link.inbox.clone(),
                move || Ok(backend),
                Some(root.clone()),
                Mailbox::detached(),
                herdr_doc_sync::DocPlan {
                    source: herdr_doc_sync::DocSource::Core,
                    period: Duration::from_millis(50),
                },
            );
            this.terminal.core = Some(session.unwrap_or_else(|e| panic!("start: {e}")));
        });
        let shared = Self { view, host, root };
        shared.until(cx, "the host", |this| {
            this.terminal.live.connected && !this.core_tabs().is_empty()
        });
        (shared, cx)
    }

    /// Polls and draws the view until `done`.
    #[track_caller]
    pub(crate) fn until(
        &self,
        cx: &mut VisualTestContext,
        what: &str,
        done: impl Fn(&Smoke) -> bool,
    ) {
        let deadline = Instant::now() + Duration::from_secs(20);
        while !self.view.update(cx, |this, cx| {
            this.poll_terminal(cx);
            cx.notify();
            done(this)
        }) {
            let status = self
                .view
                .read_with(cx, |this, _| this.terminal.live.status.clone());
            assert!(Instant::now() < deadline, "{what}: {status}");
            std::thread::sleep(Duration::from_millis(5));
        }
        redraw(cx);
    }

    /// The layout files the iPad saved for the host, as text.
    pub(crate) fn saved(&self) -> String {
        let files = std::fs::read_dir(&self.root).unwrap_or_else(|e| panic!("saved: {e}"));
        let texts = files.map(|file| {
            let path = file.unwrap_or_else(|e| panic!("saved: {e}")).path();
            std::fs::read_to_string(path).unwrap_or_default()
        });
        texts.collect()
    }

    /// The document as the core has it now.
    pub(crate) fn doc(&self) -> Value {
        self.host.doc().doc().0
    }
}

impl Drop for Shared {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

pub(crate) fn redraw(cx: &mut VisualTestContext) {
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
}
