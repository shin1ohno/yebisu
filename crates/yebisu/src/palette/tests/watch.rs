//! What the tests of the palette's windows, leaks and transitions look at: the
//! whole of what a host received, the list and its selected row, and the
//! items that turned out wrong.
use crate::actions::availability_tests::rig::{PATIENCE, Peer, Rig};
use gpui::{Bounds, EntityInputHandler, Pixels, point, px, size};
use sheprd_client::protocol::{ClientMessage, ClientPaneInputEvent};
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

/// The catalog with the reason a test made up, if it did.
pub(in crate::palette) fn with_long_reason(
    mut rows: Vec<crate::actions::Action>,
    palette: &crate::palette::PaletteState,
) -> Vec<crate::actions::Action> {
    if let Some((name, reason)) = &palette.long_reason {
        for row in rows.iter_mut().filter(|row| row.info.name == *name) {
            assert!(!row.available, "{name} can run and has no reason");
            row.reason = Some(reason.clone());
        }
    }
    rows
}

/// The part of the open palette's list that is on the screen.
#[track_caller]
pub(super) fn list_viewport(rig: &mut Rig) -> Bounds<Pixels> {
    rig.view.read_with(rig.cx, |this, _| {
        let session = this.actions.palette.session.as_ref();
        let session = session.unwrap_or_else(|| panic!("the palette is closed"));
        session.scroll.bounds()
    })
}

/// The selected row was painted in this frame and no edge of the list cuts it.
pub(super) fn selected_row_is_whole(rig: &mut Rig) -> Result<Bounds<Pixels>, String> {
    let list = list_viewport(rig);
    let painted = rig.view.read_with(rig.cx, |this, _| {
        let palette = &this.actions.palette;
        let paint = palette.session.as_ref().map(|session| session.qa.borrow());
        paint.and_then(|paint| paint.selected.filter(|_| paint.frame == palette.frames))
    });
    let Some([x, y, width, height]) = painted else {
        return Err("the selected row is not painted".into());
    };
    let row = Bounds::new(point(px(x), px(y)), size(px(width), px(height)));
    if row.top() >= list.top() - px(0.1) && row.bottom() <= list.bottom() + px(0.1) {
        Ok(row)
    } else {
        Err(format!("the selected row {row:?} is cut off by {list:?}"))
    }
}

/// What a host got, read on its side: whatever any pane or popup was sent,
/// and the requests, each by its method.
#[derive(Default)]
pub(super) struct Ledger {
    /// Herdr 2's requests and inputs already read.
    read: (usize, usize),
    /// A text as it is; any other event, a release too, so that it cannot be
    /// taken for one.
    pub(super) input: String,
    pub(super) requests: Vec<String>,
}

impl Ledger {
    /// What came so far is no longer looked at.
    pub(super) fn forget(&mut self) {
        self.input.clear();
        self.requests.clear();
    }

    pub(super) fn read(&mut self, peer: &Peer) {
        match peer {
            Peer::Herdr1(wire) => {
                for message in wire.try_iter() {
                    match message {
                        ClientMessage::ClientShellPaneInput { events, .. } => {
                            for event in events {
                                match event {
                                    ClientPaneInputEvent::TextCommit(text) => {
                                        self.input.push_str(&text);
                                    }
                                    other => self.input.push_str(&format!("<{other:?}>")),
                                }
                            }
                        }
                        ClientMessage::ClientShellPopupInput { .. } => {
                            self.input.push_str(&format!("<{message:?}>"));
                        }
                        ClientMessage::ClientShellResize { .. } => {
                            self.requests.push("resize".into());
                        }
                        ClientMessage::ClientShellEndpointRequest { request, .. } => {
                            let request: serde_json::Value = serde_json::from_str(&request)
                                .unwrap_or_else(|e| panic!("request: {e}"));
                            let method = request["method"].as_str().unwrap_or("?");
                            self.requests.push(method.to_owned());
                        }
                        _ => {}
                    }
                }
            }
            Peer::Herdr2(host, probe) => {
                let methods = host.doc().methods();
                let state = probe.lock();
                let new = methods[self.read.0..].iter();
                // The app reads the document and the list again and again.
                let acts =
                    new.filter(|method| !matches!(method.as_str(), "doc.get" | "terminal.list"));
                self.requests.extend(acts.cloned());
                self.requests
                    .extend(state.puts.iter().map(|_| "terminal.put".to_owned()));
                for (_, bytes) in &state.inputs[self.read.1..] {
                    self.input.push_str(&String::from_utf8_lossy(bytes));
                }
                self.read = (methods.len(), state.inputs.len());
            }
        }
    }

    /// Types `marker` into what has the focus and takes everything that came
    /// before it at the host. A connection keeps its order, so nothing sent
    /// earlier is still on its way.
    #[track_caller]
    pub(super) fn until(&mut self, rig: &mut Rig, marker: &str) -> (String, Vec<String>) {
        let reported = rig
            .view
            .read_with(rig.cx, |this, _| this.terminal.input.report_all);
        if reported {
            // A letter would arrive as a key; UIKit commits a text as one.
            rig.cx.update(|window, cx| {
                rig.view.update(cx, |this, cx| {
                    assert!(this.terminal_focus.is_focused(window), "no focus");
                    this.replace_text_in_range(None, marker, window, cx);
                })
            });
        } else {
            rig.cx.simulate_input(marker);
        }
        let deadline = Instant::now() + PATIENCE;
        loop {
            rig.cx.run_until_parked();
            rig.view.update(rig.cx, |this, cx| {
                this.poll_terminal(cx);
                if reported {
                    // Herdr 1's peer with key reports answers no new size, and
                    // input waits for that answer.
                    this.terminal.size = None;
                    this.refresh_terminal_input();
                    this.flush_terminal();
                }
            });
            self.read(&rig.peer);
            if let Some(before) = self.input.strip_suffix(marker) {
                let before = before.to_owned();
                self.input.clear();
                return (before, std::mem::take(&mut self.requests));
            }
            if Instant::now() >= deadline {
                let state = rig.cx.update(|window, cx| {
                    let this = rig.view.read(cx);
                    format!(
                        "{}, the terminal has the focus {}, ready {}, paused {} ({:?}), pending {}",
                        this.terminal_status(),
                        this.terminal_focus.is_focused(window),
                        this.terminal.input.ready,
                        this.terminal.input.requires_gesture(),
                        this.retirement.reason,
                        this.terminal.navigating.is_some(),
                    )
                });
                panic!("{marker:?} never came after {:?}: {state}", self.input);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

/// What was wrong, by item: the first case of each. A table runs to its end
/// and then names every item that is wrong.
#[derive(Default)]
pub(super) struct Wrong(BTreeMap<&'static str, String>);

impl Wrong {
    pub(super) fn note(&mut self, items: &[&'static str], case: &str, problem: Result<(), String>) {
        if let Err(problem) = problem {
            for item in items {
                self.0
                    .entry(item)
                    .or_insert_with(|| format!("{case}: {problem}"));
            }
        }
    }

    #[track_caller]
    pub(super) fn end(self) {
        let lines: Vec<_> = self
            .0
            .iter()
            .map(|(item, what)| format!("{item}: {what}"))
            .collect();
        assert!(lines.is_empty(), "\n{}", lines.join("\n"));
    }
}

pub(super) fn ensure(holds: bool, problem: impl FnOnce() -> String) -> Result<(), String> {
    if holds { Ok(()) } else { Err(problem()) }
}
