//! A person, UIKit and the host around one window.
use crate::{app::Smoke, core_mock, input_port::native::View, live::Live, mock_peer};
use gpui::{
    Entity, EntityInputHandler, KeyDownEvent, KeyUpEvent, Keystroke, Modifiers, MouseButton,
    PlatformInput, TestAppContext, VisualTestContext, point, px, size,
};
use sheprd_client::{
    Client,
    protocol::{
        ClientClipboardImageTarget as Image, ClientKeyCode, ClientKeyKind, ClientMessage,
        ClientPaneInputEvent, ClientShellPopupSurface,
    },
};
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{Arc, PoisonError, mpsc::Receiver},
    time::{Duration, Instant},
};

pub(crate) struct Desk<'a> {
    pub(crate) view: Entity<Smoke>,
    pub(crate) cx: &'a mut VisualTestContext,
    pub(crate) wire: Receiver<ClientMessage>,
    /// What came over the wire while this waited for a size.
    early: Vec<String>,
    /// The methods the peer was asked for.
    asked: Vec<String>,
    /// How many sizes the peer was asked for, and what its frames count.
    sizes: u64,
    answers: Option<(u64, u64)>,
}

/// A window with the peer's terminal in it, drawn at its size.
pub(crate) fn terminal(cx: &mut TestAppContext) -> Desk<'_> {
    let (client, wire) = mock_peer::connect_recorded(1).unwrap_or_else(|e| panic!("peer: {e}"));
    let mut desk = terminal_on(cx, client, wire);
    desk.wait_for_sizes(1, 2);
    desk
}

/// As `terminal`, with a connection the test made.
pub(crate) fn terminal_on(
    cx: &mut TestAppContext,
    client: Client,
    wire: Receiver<ClientMessage>,
) -> Desk<'_> {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1200.), px(1000.)));
    cx.update(|window, _| window.activate_window());
    let mut desk = Desk::new(view, cx, wire);
    desk.view.update(desk.cx, |this, _| {
        this.select_host("sandbox");
        this.terminal.open = true;
    });
    desk.install(client);
    desk.fit();
    desk.until("the terminal at its size", Smoke::typing_is_live);
    desk
}

/// What a Herdr 2 terminal gets: the channel and its bytes.
type Typed = Receiver<(u32, Vec<u8>)>;

/// A window with a Herdr 2 terminal in it. `Desk::received` reads a Herdr 1
/// wire and is not for this one.
pub(crate) fn herdr_2(cx: &mut TestAppContext) -> (Desk<'_>, core_mock::Host, Typed) {
    let host = core_mock::Host::default();
    let (backend, typed) = host.recorded(false).unwrap_or_else(|e| panic!("peer: {e}"));
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1200.), px(1000.)));
    cx.update(|window, _| window.activate_window());
    let (_, wire) = std::sync::mpsc::channel();
    let mut desk = Desk::new(view, cx, wire);
    desk.update(|this, _, cx| {
        this.select_host("private-core");
        this.connect_core_using(cx, move |_| Ok(backend));
    });
    desk.until("the Herdr 2 terminal", Smoke::typing_is_live);
    (desk, host, typed)
}

/// What a Herdr 2 terminal got up to a Control-E.
pub(crate) fn typed_until_ctrl_e(wire: &Typed) -> String {
    let mut bytes = Vec::new();
    loop {
        let (_, part) = wire
            .recv_timeout(Duration::from_secs(5))
            .unwrap_or_else(|e| panic!("wire after {bytes:?}: {e}"));
        bytes.extend(part);
        if let Some(end) = bytes.iter().position(|byte| *byte == 5) {
            bytes.truncate(end);
            return String::from_utf8_lossy(&bytes).into_owned();
        }
    }
}

/// Gives the window the size in which the terminal has the peer's 80 by 24
/// cells: the peer keeps its size whatever it is asked for.
pub(crate) fn fit(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    let mut window = cx.update(|window, _| window.viewport_size());
    for _ in 0..6 {
        view.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        let (asked, g) = view.update(cx, |this, _| (this.terminal.size, this.terminal.geometry));
        let Some(asked) = asked.map(|options| options.surface_size) else {
            panic!("the window asked for no size");
        };
        if (asked.cols, asked.rows) == (80, 24) {
            return;
        }
        window.width += px((80. - f32::from(asked.cols)) * g.cell_width);
        window.height += px((24. - f32::from(asked.rows)) * g.cell_height);
        cx.simulate_resize(window);
    }
    panic!("no window of {window:?} fits the peer's terminal");
}

impl<'a> Desk<'a> {
    pub(crate) fn new(
        view: Entity<Smoke>,
        cx: &'a mut VisualTestContext,
        wire: Receiver<ClientMessage>,
    ) -> Self {
        Self {
            view,
            cx,
            wire,
            early: Vec::new(),
            asked: Vec::new(),
            sizes: 0,
            answers: None,
        }
    }
    /// Gives the shown view this connection and waits for its first frame.
    pub(crate) fn install(&mut self, client: Client) {
        self.view.update(self.cx, |this, _| {
            let generation = this.terminal.link.reset();
            this.terminal.link.install(generation, Ok(client));
        });
        self.until("the first frame", |this| {
            this.terminal.destination().is_some()
        });
    }
    pub(crate) fn fit(&mut self) {
        fit(&self.view, self.cx);
        // The frame of a size before it comes late, and what is typed then
        // waits in the core.
        if let Some((first, step)) = self.answers {
            self.wait_for_sizes(first, step);
        }
    }
    /// The peer answers every size it is asked for with a frame. One that
    /// comes late would undo what a test does to the state (`both`), so this
    /// waits for the last. `first`: the revision of the peer's first frame, and
    /// `step`: what it adds for each size.
    pub(crate) fn wait_for_sizes(&mut self, first: u64, step: u64) {
        self.answers = Some((first, step));
        self.read_wire();
        let sizes = self.sizes;
        self.until("a frame for every size", |this| {
            let surface = this.terminal.live.surface.as_ref();
            surface.is_some_and(|surface| surface.surface_revision >= first + step * sizes)
        });
    }
    /// The peer the shown view dials next; its wire is read from then on.
    pub(crate) fn next_peer(&mut self) -> Client {
        self.next_peer_keeping_the_old().0
    }
    /// As `next_peer`, with the wire that was read before.
    pub(crate) fn next_peer_keeping_the_old(&mut self) -> (Client, Receiver<ClientMessage>) {
        let (client, wire) = mock_peer::connect_recorded(1).unwrap_or_else(|e| panic!("peer: {e}"));
        self.early.clear();
        (self.sizes, self.answers) = (0, None);
        (client, std::mem::replace(&mut self.wire, wire))
    }
    /// A sheet comes and goes: the place of a composition is gone meanwhile.
    pub(crate) fn settings_and_back(&mut self) {
        self.update(|this, window, cx| this.begin_settings_modal(window, cx));
        self.update(|this, window, cx| this.end_settings_modal(window, cx));
    }
    /// Another pane, as a tap on its row asks for it.
    pub(crate) fn switch_to(&mut self, pane: &str) {
        self.update(|this, _, _| {
            let generation = this.terminal.link.generation;
            this.navigate_board(
                "sandbox",
                crate::board::Target::Agent(pane.into()),
                "boot-v1",
                generation,
            )
            .unwrap_or_else(|e| panic!("switch: {e}"));
        });
    }

    /// Polls as the app does until `ready`.
    pub(crate) fn until(&mut self, what: &str, mut ready: impl FnMut(&Smoke) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            self.cx.run_until_parked();
            let done = self.view.update(self.cx, |this, cx| {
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

    /// Gives the shown state and the reader's the same change.
    pub(crate) fn both(&mut self, change: impl Fn(&mut Live)) {
        self.update(|this, _, cx| {
            change(&mut this.terminal.live);
            let inbox = this.terminal.link.inbox.clone();
            change(&mut inbox.lock().unwrap_or_else(PoisonError::into_inner));
            this.sync_input(None, cx);
            cx.notify();
        });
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

    /// What UIKit reads each time it is told that the text changed: the text
    /// of the document it works on from then on.
    pub(crate) fn uikit_reads(&mut self) -> Rc<RefCell<Vec<String>>> {
        let all = Rc::new(RefCell::new(Vec::new()));
        let (view, read) = (self.view.clone(), all.clone());
        super::super::drain::test::reads(move |window, cx| {
            let text = view.update(cx, |this, cx| {
                let length = this.text_length_utf16(window, cx)?;
                this.text_for_range(0..length, &mut None, window, cx)
            });
            read.borrow_mut()
                .push(text.unwrap_or_else(|| "none".into()));
        });
        all
    }

    /// Runs `run` up to the next frame. Without this GPUI draws the window at
    /// the end of each update, and a frame tells the core what the app forgot
    /// to.
    pub(crate) fn before_a_frame(&mut self, run: impl FnOnce(&mut Self)) {
        self.view
            .update(self.cx, |this, _| this.input_port.no_frame = true);
        run(self);
        self.update(|this, _, cx| {
            this.input_port.no_frame = false;
            cx.notify();
        });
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
            let composing = !self.view.read(cx).composed().is_empty();
            if result.propagate
                && !composing // the input source has the key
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
        if is_held {
            repeat_counts(self.cx);
        }
    }
    /// A dead key of a hardware keyboard, with its release. It has no text of
    /// its own; the key translation puts its accent on the next letter.
    pub(crate) fn dead_key(&mut self, key: &str) {
        let keystroke = Keystroke {
            key: key.into(),
            key_char: None,
            modifiers: Modifiers::default(),
        };
        keys_down(&self.view, self.cx, 1);
        self.cx.update(|window, cx| {
            let event = KeyDownEvent {
                keystroke: keystroke.clone(),
                is_held: false,
                prefer_character_input: false,
            };
            let result = window.dispatch_event(PlatformInput::KeyDown(event), cx);
            assert!(!result.propagate, "UIKit got {key} and marks its accent");
        });
        release(&self.view, self.cx, keystroke);
    }
    /// A press that UIKit is given first, as its input source composes: its
    /// text comes later.
    pub(crate) fn press_for_uikit(&mut self) {
        let first = self.update(|this, window, cx| this.input_ime_press(window, cx));
        assert!(first, "the app keeps the letter from the input source");
    }
    /// A press whose text is not what the key types alone, as after a dead
    /// key, when UIKit puts the accent on the letter.
    pub(crate) fn press_with_text(&mut self, key: &str, text: &str) {
        keys_down(&self.view, self.cx, 1);
        let event = KeyDownEvent {
            keystroke: Keystroke {
                key: key.into(),
                key_char: Some(text.into()),
                modifiers: Modifiers::default(),
            },
            is_held: false,
            prefer_character_input: false,
        };
        self.cx.update(|window, cx| {
            let result = window.dispatch_event(PlatformInput::KeyDown(event), cx);
            assert!(!result.propagate, "UIKit got {key} for an accent it lost");
        });
        let keystroke = Keystroke {
            key: key.into(),
            key_char: None,
            modifiers: Modifiers::default(),
        };
        release(&self.view, self.cx, keystroke);
    }
    /// Text UIKit has and does not say before the app makes it: the end of a
    /// composition whose place is about to go, or a key it was given.
    pub(crate) fn uikit_holds(&mut self, text: &'static str) {
        let view = self.view.clone();
        super::super::drain::test::hold(move |window, cx| {
            view.update(cx, |this, cx| {
                this.replace_text_in_range(None, text, window, cx);
            });
        });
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
    /// A key of a Korean source: `syllable` is new, or `again` takes the place
    /// of the one before the cursor.
    pub(crate) fn korean(&mut self, again: bool, syllable: &str) {
        self.update(|this, window, cx| {
            let over = again.then(|| {
                let selection = this.selected_text_range(false, window, cx);
                let end = selection.map_or(0, |selection| selection.range.end);
                end.saturating_sub(1)..end
            });
            if let Some(over) = over {
                this.set_selected_text_range(over.clone(), window, cx);
                this.replace_text_in_range(Some(over), "", window, cx);
            }
            this.replace_text_in_range(None, syllable, window, cx);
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
        self.cx.run_until_parked();
        let text = self.view.update(self.cx, |this, _| {
            let status = this.actions.key_status.as_ref();
            let status =
                status.filter(|s| s.input && s.current(&this.terminal, this.board.selection));
            status.map(|status| status.text.clone())
        });
        let drawn = self.cx.debug_bounds("input-notice").is_some();
        assert_eq!(drawn, text.is_some(), "drawn, {text:?}");
        text
    }

    /// Everything the peer got since the last call, as `pane:what`.
    pub(crate) fn received(&mut self) -> Vec<String> {
        self.read_wire();
        std::mem::take(&mut self.early)
    }

    /// The requests the peer got since the last call, by method.
    pub(crate) fn requests(&mut self) -> Vec<String> {
        self.read_wire();
        std::mem::take(&mut self.asked)
    }

    /// Takes what the peer got so far, and the sizes it was asked for.
    fn read_wire(&mut self) {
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
        let all = &mut self.early;
        loop {
            match self.wire.recv_timeout(Duration::from_secs(5)) {
                Ok(ClientMessage::ClientShellPaneInput { pane_id, events }) => {
                    for event in events {
                        if event == ClientPaneInputEvent::TextCommit(END.into()) {
                            return;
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
                Ok(ClientMessage::ClientShellResize { .. }) => self.sizes += 1,
                Ok(ClientMessage::ClientShellEndpointRequest { request, .. }) => {
                    let request: serde_json::Value =
                        serde_json::from_str(&request).unwrap_or_else(|e| panic!("request: {e}"));
                    self.asked
                        .extend(request["method"].as_str().map(str::to_owned));
                }
                Ok(ClientMessage::ClipboardImage {
                    target: Image::Pane(id) | Image::Popup(id),
                    ..
                }) => all.push(format!("{id}:image")),
                Ok(_) => {}
                Err(error) => panic!("the peer stopped at {all:?}: {error}"),
            }
        }
    }
}

/// The host opens this popup over the pane, or closes the one there is.
pub(crate) fn popup(live: &mut Live, id: Option<&str>) {
    let Some(surface) = live.surface.as_mut() else {
        return;
    };
    let surface = Arc::make_mut(surface);
    surface.popup = id.map(|id| {
        Box::new(ClientShellPopupSurface {
            terminal_id: id.into(),
            title: "popup".into(),
            width: None,
            height: None,
            frame: surface.frame.clone(),
            mouse_reporting: false,
            sgr_pixel_mouse: false,
            pixel_width: 0,
            pixel_height: 0,
        })
    });
}

/// How many keys of a hardware keyboard UIKit's view knows to be down.
pub(super) fn keys_down(view: &Entity<Smoke>, cx: &mut VisualTestContext, keyed: usize) {
    let known = view.update(cx, |this, _| {
        this.shell.fit.hardware_keyboard_attached = true;
        this.input_port.view.is_some()
    });
    let set = |this: &mut Smoke, keyed| {
        this.input_port.view = Some(View {
            responder: true,
            keyed,
            complete: true,
        });
    };
    if !known {
        view.update(cx, |this, cx| {
            set(this, 0);
            cx.notify();
        });
        cx.run_until_parked(); // the frame that reads it
    }
    // The press comes before a frame does.
    view.update(cx, |this, _| set(this, keyed));
}

fn release(view: &Entity<Smoke>, cx: &mut VisualTestContext, keystroke: Keystroke) {
    keys_down(view, cx, 0);
    cx.update(|window, cx| {
        window.dispatch_event(PlatformInput::KeyUp(KeyUpEvent { keystroke }), cx);
    });
    cx.run_until_parked();
}

/// Keys of a hardware keyboard, one after the other, each with its release.
/// `simulate_keystrokes` has none, and to the app its keys are UIKit's own.
pub(crate) fn press_keys(view: &Entity<Smoke>, cx: &mut VisualTestContext, keys: &'static str) {
    for key in keys.split(' ') {
        let keystroke = Keystroke::parse(key)
            .unwrap_or_else(|e| panic!("key {key}: {e}"))
            .with_simulated_ime();
        keys_down(view, cx, 1);
        cx.update(|window, cx| window.dispatch_keystroke(keystroke.clone(), cx));
        cx.run_until_parked();
        release(view, cx, keystroke);
    }
}

/// A repeat counts a frame after it came.
pub(crate) fn repeat_counts(cx: &mut VisualTestContext) {
    cx.executor().advance_clock(Duration::from_millis(16));
    cx.run_until_parked();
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
pub(super) fn keystroke(key: &'static str) -> Keystroke {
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

/// What a peer got so far, without a marker.
pub(crate) fn texts(wire: &Receiver<ClientMessage>) -> Vec<String> {
    let mut all = Vec::new();
    while let Ok(message) = wire.recv_timeout(Duration::from_millis(200)) {
        if let ClientMessage::ClientShellPaneInput { events, .. } = message {
            all.extend(events.iter().map(describe));
        }
    }
    all
}
