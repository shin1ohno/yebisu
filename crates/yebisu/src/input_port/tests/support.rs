//! A person, UIKit and the host around one window.
use crate::{app::Smoke, mock_peer};
use gpui::{
    Entity, EntityInputHandler, KeyDownEvent, KeyUpEvent, Keystroke, Modifiers, MouseButton,
    PlatformInput, TestAppContext, VisualTestContext, point, px, size,
};
use sheprd_client::protocol::{ClientKeyCode, ClientKeyKind, ClientMessage, ClientPaneInputEvent};
use std::{
    sync::mpsc::Receiver,
    time::{Duration, Instant},
};

pub(crate) struct Desk<'a> {
    pub(crate) view: Entity<Smoke>,
    pub(crate) cx: &'a mut VisualTestContext,
    pub(crate) wire: Receiver<ClientMessage>,
}

/// A window with the peer's terminal in it, drawn at its size.
pub(crate) fn terminal(cx: &mut TestAppContext) -> Desk<'_> {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1200.), px(1000.)));
    let (client, wire) = mock_peer::connect_recorded(1).unwrap_or_else(|e| panic!("peer: {e}"));
    view.update(cx, |this, _| {
        this.select_host("sandbox");
        let generation = this.terminal.link.reset();
        this.terminal.link.install(generation, Ok(client));
        this.terminal.open = true;
    });
    let mut desk = Desk { view, cx, wire };
    desk.until("the first frame", |this| {
        matches!(
            this.input_port.core.world().dest,
            yebisu_input::Dest::Live(_)
        )
    });
    desk
}

impl Desk<'_> {
    /// Polls as the app does until `ready`.
    pub(crate) fn until(&mut self, what: &str, mut ready: impl FnMut(&Smoke) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            self.cx.run_until_parked();
            let done = self.view.update(self.cx, |this, cx| {
                // The peer keeps its size, so no frame ever has the one this
                // window asks for.
                this.terminal.size = None;
                this.poll_terminal(cx);
                ready(this)
            });
            if done {
                self.cx.run_until_parked();
                return;
            }
            assert!(Instant::now() < deadline, "no {what}");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    pub(crate) fn update<R>(
        &mut self,
        run: impl FnOnce(&mut Smoke, &mut gpui::Window, &mut gpui::Context<Smoke>) -> R,
    ) -> R {
        let view = self.view.clone();
        let result = self
            .cx
            .update(|window, cx| view.update(cx, |this, cx| run(this, window, cx)));
        self.cx.run_until_parked();
        result
    }

    /// The next frames, for what the app does after them.
    pub(crate) fn frames(&mut self) {
        for _ in 0..3 {
            self.cx.update(|window, cx| {
                window.refresh();
                window.simulate_next_frame(cx);
            });
            self.cx.run_until_parked();
        }
    }

    /// A key goes down. UIKit types what the app does not take.
    pub(crate) fn down(&mut self, key: &'static str) {
        self.key(key, false);
    }
    /// The key repeats.
    pub(crate) fn held(&mut self, key: &'static str) {
        self.key(key, true);
    }
    fn key(&mut self, key: &'static str, is_held: bool) {
        let keystroke = keystroke(key);
        self.cx.update(|window, cx| {
            let event = KeyDownEvent {
                keystroke: keystroke.clone(),
                is_held,
                prefer_character_input: false,
            };
            let result = window.dispatch_event(PlatformInput::KeyDown(event), cx);
            if result.propagate
                && let Some(text) = &keystroke.key_char
                && !keystroke.modifiers.platform
                && !keystroke.modifiers.control
            {
                self.view.update(cx, |this, cx| {
                    this.replace_text_in_range(None, text, window, cx);
                });
            }
        });
        self.cx.run_until_parked();
    }
    pub(crate) fn up(&mut self, key: &'static str) {
        let keystroke = keystroke(key);
        self.cx.update(|window, cx| {
            window.dispatch_event(PlatformInput::KeyUp(KeyUpEvent { keystroke }), cx);
        });
        self.cx.run_until_parked();
    }
    pub(crate) fn press(&mut self, key: &'static str) {
        self.down(key);
        self.up(key);
    }
    /// The software keyboard, dictation, or the end of a composition.
    pub(crate) fn insert(&mut self, text: &str) {
        self.update(|this, window, cx| this.replace_text_in_range(None, text, window, cx));
    }
    pub(crate) fn mark(&mut self, text: &str) {
        let end = text.encode_utf16().count();
        self.update(|this, window, cx| {
            this.replace_and_mark_text_in_range(None, text, Some(end..end), window, cx);
        });
    }
    /// `unmarkText`, as herdr-uikit hands it on.
    pub(crate) fn unmark(&mut self) {
        self.update(|this, window, cx| {
            let Some(marked) = this.marked_text_range(window, cx) else {
                return;
            };
            let text = this.text_for_range(marked.clone(), &mut None, window, cx);
            this.replace_text_in_range(Some(marked), &text.unwrap_or_default(), window, cx);
        });
    }

    pub(crate) fn click(&mut self, at: gpui::Point<gpui::Pixels>) {
        self.cx
            .simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
        self.cx
            .simulate_mouse_up(at, MouseButton::Left, Modifiers::default());
        self.cx.run_until_parked();
    }
    pub(crate) fn click_on(&mut self, element: &'static str) {
        let bounds = self
            .cx
            .debug_bounds(element)
            .unwrap_or_else(|| panic!("{element} is not drawn"));
        self.click(bounds.center());
    }
    pub(crate) fn click_terminal(&mut self) {
        let g = self.view.update(self.cx, |this, _| this.terminal.geometry);
        self.click(g.grid.origin + point(px(3.5 * g.cell_width), px(2.5 * g.cell_height)));
    }

    /// Whether GPUI would tell UIKit that text input is there.
    pub(crate) fn accepts(&mut self) -> bool {
        self.update(|this, window, cx| this.accepts_text_input(window, cx))
    }
    /// What the person is told in place of what did not arrive.
    pub(crate) fn notice(&mut self) -> Option<String> {
        self.view.update(self.cx, |this, _| {
            this.actions.key_status.as_ref().map(|s| s.text.clone())
        })
    }

    /// Everything the peer got since the last call, as `pane:what`.
    pub(crate) fn received(&mut self) -> Vec<String> {
        const END: &str = "input-port-end";
        self.view.update(self.cx, |this, _| {
            let snapshot = this
                .terminal
                .live
                .snapshot
                .clone()
                .unwrap_or_else(|| panic!("no snapshot"));
            let pane = snapshot.focused_pane_id.clone().unwrap_or_default();
            this.terminal.link.pump();
            let handle = this.terminal.link.handle.as_ref();
            handle
                .unwrap_or_else(|| panic!("no connection"))
                .send_input(
                    &snapshot.boot_id,
                    &pane,
                    [ClientPaneInputEvent::TextCommit(END.into())],
                )
                .unwrap_or_else(|e| panic!("end marker: {e}"));
        });
        let mut all = Vec::new();
        loop {
            match self.wire.recv_timeout(Duration::from_secs(5)) {
                Ok(ClientMessage::ClientShellPaneInput { pane_id, events }) => {
                    for event in events {
                        if event == ClientPaneInputEvent::TextCommit(END.into()) {
                            return all;
                        }
                        all.push(format!("{pane_id}:{}", describe(&event)));
                    }
                }
                Ok(ClientMessage::ClientShellPopupInput {
                    terminal_id,
                    events,
                }) => all.extend(
                    events
                        .iter()
                        .map(|event| format!("{terminal_id}:{}", describe(event))),
                ),
                Ok(_) => {}
                Err(error) => panic!("the peer stopped at {all:?}: {error}"),
            }
        }
    }
}

/// Taps `element`, as a finger does.
#[track_caller]
pub(crate) fn tap(cx: &mut VisualTestContext, element: &'static str) {
    let bounds = cx
        .debug_bounds(element)
        .unwrap_or_else(|| panic!("{element} is not drawn"));
    cx.simulate_click(bounds.center(), Modifiers::default());
    cx.run_until_parked();
}

/// The software keyboard types `text` where the cursor is.
pub(crate) fn insert(view: &Entity<Smoke>, cx: &mut VisualTestContext, text: &str) {
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.replace_text_in_range(None, text, window, cx)
        });
    });
    cx.run_until_parked();
}

/// Marked text: a step of a composition.
pub(crate) fn mark(view: &Entity<Smoke>, cx: &mut VisualTestContext, text: &str) {
    let end = text.encode_utf16().count();
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.replace_and_mark_text_in_range(None, text, Some(end..end), window, cx)
        });
    });
    cx.run_until_parked();
}

/// Taps the field drawn as `element` and types `text` over what it holds.
#[track_caller]
pub(crate) fn retype(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    element: &'static str,
    text: &str,
) {
    tap(cx, element);
    cx.simulate_keystrokes("cmd-a backspace");
    if !text.is_empty() {
        insert(view, cx, text);
    }
}

/// GPUI's name for a press, with the text a US keyboard types.
fn keystroke(key: &'static str) -> Keystroke {
    let mut chars = key.chars();
    if let (Some(char), None) = (chars.next(), chars.next())
        && !char.is_ascii_lowercase()
    {
        let upper = char.is_ascii_uppercase();
        return Keystroke {
            key: char.to_ascii_lowercase().to_string(),
            modifiers: Modifiers {
                shift: upper,
                ..Modifiers::default()
            },
            key_char: Some(char.to_string()),
        };
    }
    Keystroke::parse(key)
        .unwrap_or_else(|e| panic!("key {key}: {e}"))
        .with_simulated_ime()
}

/// Text as itself, a paste in brackets, a key by name and what it did.
pub(crate) fn describe(event: &ClientPaneInputEvent) -> String {
    match event {
        ClientPaneInputEvent::TextCommit(text) => text.clone(),
        ClientPaneInputEvent::Paste(text) => format!("[{text}]"),
        ClientPaneInputEvent::Mouse { .. } => "mouse".into(),
        ClientPaneInputEvent::Key {
            code,
            modifiers,
            kind,
            ..
        } => {
            let mut name = String::new();
            for (bit, prefix) in [(2, "ctrl-"), (4, "alt-"), (1, "shift-")] {
                if modifiers & bit != 0 {
                    name.push_str(prefix);
                }
            }
            name.push_str(&match code {
                ClientKeyCode::Char(char) => char.to_string(),
                other => format!("{other:?}"),
            });
            name.push_str(match kind {
                ClientKeyKind::Press => "",
                ClientKeyKind::Repeat => "~",
                ClientKeyKind::Release => "^",
            });
            name
        }
    }
}
