//! The real `Smoke` under the rules of `yebisu-input-lab`: its model of the
//! person, UIKit and the host drives the window's own handlers in random
//! orders, and its record of what was typed says where each character has to
//! arrive, once. The lab proves the core against every order; this shows that
//! the app tells the core what is open and does what the core asks.
use super::support::{describe, fit, popup};
use crate::{
    app::Smoke,
    input_port::{Surface as Real, keymap::AppCommand, native::View, wire, world::field},
    input_target::{Target, Until},
    live::Live,
    mock_peer,
    shell::add_host::SheetMode,
    terminal::InputTarget,
};
use gpui::{
    ClipboardItem, Entity, EntityInputHandler, KeyDownEvent, KeyUpEvent, Modifiers, PlatformInput,
    TestAppContext, VisualTestContext, px, size,
};
use sheprd_client::{
    ClientEvent,
    protocol::{ClientMessage, ClientPaneInputEvent},
};
use std::{
    cell::RefCell,
    collections::VecDeque,
    sync::{Arc, PoisonError, mpsc::Receiver},
    time::{Duration, Instant},
};
use yebisu_input::{Answer, Effect, FieldEvent, FieldId, Item, Mods, Stroke};
use yebisu_input_lab::{
    app::{App, Link, Name, Surface, Term},
    fresh::Fresh,
    machine::{Did, Machine, Out, Quiet},
    sim::{Event, Sim},
    step::{Key, Step},
    uikit::Timing,
};

/// The surfaces this drives. Others need a job, a menu or a native view.
const SURFACES: [Surface; 3] = [Surface::Settings, Surface::Hosts, Surface::NewSpace];
const PASTED: &str = "pasted";

struct Driver {
    view: Entity<Smoke>,
    cx: VisualTestContext,
    wire: Receiver<ClientMessage>,
    /// What the peer sent first, which the lab's app is painted over.
    shown: Live,
    /// The lab's name for the connection, and the app's.
    links: Vec<(bool, u64)>,
    /// Switches the host owes an answer, oldest first.
    asked: VecDeque<u64>,
    answered: u64,
    led: Vec<(u64, String)>,
    serial: u64,
    /// What the app handed to terminals of this connection.
    sent: Vec<String>,
    /// What the last step made it do, for a failure's message.
    last: Vec<Out>,
}

thread_local! {
    static DRIVER: RefCell<Option<Driver>> = const { RefCell::new(None) };
}

fn with<R>(run: impl FnOnce(&mut Driver) -> R) -> R {
    DRIVER.with_borrow_mut(|driver| {
        run(driver
            .as_mut()
            .unwrap_or_else(|| panic!("no window is open")))
    })
}

fn pane(name: Name) -> &'static str {
    match name {
        Name::A => "w1:p1",
        Name::B => "w2:p2",
        Name::Popup => "popup",
        Name::Other => "none",
    }
}

fn field_id(surface: Surface, of: u8) -> Option<FieldId> {
    match (surface, of) {
        (Surface::Hosts, 0) => Some(field::HOST),
        (Surface::Hosts, 1) => Some(field::HOST_NAME),
        _ => None,
    }
}

impl Driver {
    fn connect(
        cx: &mut VisualTestContext,
        view: &Entity<Smoke>,
    ) -> (Live, u64, Receiver<ClientMessage>) {
        let (client, wire) = mock_peer::connect_recorded(1).unwrap_or_else(|e| panic!("peer: {e}"));
        let generation = view.update(cx, |this, _| {
            let generation = this.terminal.link.reset();
            this.terminal.link.install(generation, Ok(client));
            generation
        });
        let until = Instant::now() + Duration::from_secs(10);
        loop {
            let live = view.update(cx, |this, _| this.terminal.link.take_update());
            if let Some(live) = live.filter(|live| live.surface.is_some()) {
                return (live, generation, wire);
            }
            assert!(Instant::now() < until, "no first frame");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn open(app: &App, cx: &mut TestAppContext) -> Self {
        let window = cx.add_window(|_, cx| Smoke::new(cx));
        let view = window.root(cx).unwrap_or_else(|e| panic!("window: {e}"));
        let mut cx = VisualTestContext::from_window(window.into(), cx);
        cx.simulate_resize(size(px(1200.), px(1000.)));
        cx.update(|window, _| window.activate_window());
        cx.write_to_clipboard(ClipboardItem::new_string(PASTED.into()));
        view.update(&mut cx, |this, _| {
            this.select_host("sandbox");
            this.terminal.open = true;
            this.input_port.log = Some(Vec::new());
        });
        let (shown, generation, wire) = Self::connect(&mut cx, &view);
        view.update(&mut cx, |this, _| this.terminal.live = shown.clone());
        fit(&view, &mut cx);
        let mut driver = Self {
            view,
            cx,
            wire,
            shown,
            links: vec![(app.generation, generation)],
            asked: VecDeque::new(),
            answered: 0,
            led: Vec::new(),
            serial: 0,
            sent: Vec::new(),
            last: Vec::new(),
        };
        driver.show(app);
        driver.outs();
        driver
    }

    fn update<R>(
        &mut self,
        run: impl FnOnce(&mut Smoke, &mut gpui::Window, &mut gpui::Context<Smoke>) -> R,
    ) -> R {
        let view = self.view.clone();
        self.cx
            .update(|window, cx| view.update(cx, |this, cx| run(this, window, cx)))
    }

    fn term(&self, target: &Target) -> Term {
        let link = self
            .links
            .iter()
            .find(|(_, generation)| *generation == target.generation)
            .map_or_else(|| panic!("nobody dialed {target:?}"), |(link, _)| *link);
        let (InputTarget::Pane(id) | InputTarget::Popup(id)) = &target.target;
        let name = [Name::A, Name::B, Name::Popup]
            .into_iter()
            .find(|name| pane(*name) == id)
            .unwrap_or_else(|| panic!("nobody typed for {id}"));
        Term { name, link }
    }

    /// What the app did since the last call.
    fn outs(&mut self) -> Vec<Out> {
        let done = self.update(|this, _, _| this.input_port.log.as_mut().map(std::mem::take));
        let mut outs = Vec::new();
        for effect in done.unwrap_or_default() {
            match effect {
                Effect::Send(target, item) => {
                    let (InputTarget::Pane(id) | InputTarget::Popup(id)) = &target.target;
                    let event = match &item {
                        Item::Text(text) => Some(ClientPaneInputEvent::TextCommit(text.clone())),
                        Item::Paste(_) => Some(ClientPaneInputEvent::Paste(PASTED.into())),
                        Item::Key(stroke, phase) => wire::key(stroke, *phase, true),
                    };
                    let event = event.as_ref().map(describe).unwrap_or_default();
                    self.sent.push(format!("{id}:{event}"));
                    // The lab has one paste at a time.
                    let item = match item {
                        Item::Paste(_) => Item::Paste(1),
                        item => item,
                    };
                    outs.push(Out::Send(self.term(&target), item));
                }
                Effect::Refused(why) => outs.push(Out::Refused(why.code())),
                Effect::AskQuiet => outs.push(Out::AskQuiet),
                Effect::Run(AppCommand::Paste { .. }, _) => outs.push(Out::Paste),
                Effect::Run(AppCommand::OpenSettings, _) => outs.extend([
                    Out::Did(Did::Open(Surface::Settings)),
                    Out::Open(Surface::Settings),
                ]),
                Effect::Run(AppCommand::CloseSettings | AppCommand::CloseNewSpace, _) => {
                    outs.extend([Out::Did(Did::Close), Out::Close]);
                }
                Effect::Field(id, FieldEvent::Cancel) => {
                    let field = u8::from(id != field::HOST);
                    outs.extend([Out::Did(Did::Cancel(Surface::Hosts, field)), Out::Close]);
                }
                Effect::Run(command, _) => panic!("nobody asked for {command:?}"),
                Effect::Field(..) | Effect::Copy(_) | Effect::EndSelection => {}
            }
        }
        self.last.extend(outs.iter().cloned());
        outs
    }

    fn real(this: &Smoke, surface: Surface) -> bool {
        let real = match surface {
            Surface::Hosts => Real::AddHost,
            Surface::NewSpace => Real::NewSpace,
            _ => Real::Settings,
        };
        this.open_surfaces().contains(&real)
    }

    /// Makes the window show `app`.
    fn show(&mut self, app: &App) {
        for surface in SURFACES {
            let (open, wanted) = (
                self.update(|this, _, _| Self::real(this, surface)),
                app.is_open(surface),
            );
            self.update(|this, window, cx| match (surface, open, wanted) {
                (Surface::Hosts, false, true) => {
                    this.setup.busy = false;
                    this.open_hosts(cx);
                    this.hosts_open_add(SheetMode::Add, "", cx);
                    this.setup.busy = false;
                }
                // Cancel leaves the list under the sheet it closes.
                (Surface::Hosts, _, false) if this.hosts_sheet_modal() => this.hosts_close(cx),
                (Surface::NewSpace, false, true) => this.open_new_space(cx),
                (Surface::NewSpace, true, false) => this.close_new_space(window, cx),
                (Surface::Settings, false, true) => this.begin_settings_modal(window, cx),
                (Surface::Settings, true, false) => this.end_settings_modal(window, cx),
                _ => {}
            });
            let open = self.update(|this, _, _| Self::real(this, surface));
            assert_eq!(open, wanted, "{surface:?}");
        }
        let held = app.is_held(Surface::Hosts);
        self.update(|this, window, cx| {
            // A sheet gets its cursor before a job can run in it.
            this.sync_input(Some(window), cx);
            this.setup.busy = held;
        });
        let mut live = self.shown.clone();
        match app.link {
            Link::Down => live.apply(ClientEvent::Disconnected {
                reason: "test".into(),
                ssh: None,
            }),
            Link::Dialed => (live.snapshot, live.surface) = (None, None),
            Link::Up => {
                if let Some(snapshot) = live.snapshot.as_mut() {
                    Arc::make_mut(snapshot).focused_pane_id = Some(pane(app.shown).into());
                }
                if app.popup {
                    popup(&mut live, Some(pane(Name::Popup)));
                }
                if app.waiting
                    && let Some(surface) = live.surface.as_mut()
                {
                    Arc::make_mut(surface).projection_revision += 100;
                }
            }
        }
        live.keyboard_report_all = app.report_all;
        live.core.answered = self.answered;
        live.core.led = Arc::new(self.led.clone());
        let hardware = app.hardware;
        self.update(|this, window, cx| {
            this.shell.fit.hardware_keyboard_attached = hardware;
            let inbox = this.terminal.link.inbox.clone();
            *inbox.lock().unwrap_or_else(PoisonError::into_inner) = live.clone();
            this.terminal.live = live;
            this.poll_input_transport(Instant::now(), cx);
            this.sync_input(Some(window), cx);
            cx.notify();
        });
    }

    fn step(&mut self, app: &App, step: Step) {
        match step {
            Step::SwitchTab(_) => {
                self.serial += 1;
                let serial = self.serial;
                self.asked.push_back(serial);
                self.update(|this, _, _| {
                    let switch = &mut this.terminal.switch;
                    switch.ask(Until::Command(serial), Instant::now());
                });
            }
            Step::Answer | Step::AnswerEarly | Step::AnswerFailed => {
                let serial = self.asked.pop_front().unwrap_or_default();
                self.answered = serial;
                if step != Step::AnswerFailed {
                    self.led.push((serial, pane(app.shown).into()));
                }
            }
            Step::Drop => {
                self.asked.clear();
                self.update(|this, _, _| this.terminal.switch.disconnected());
            }
            Step::Redial => {
                let (shown, generation, wire) = Self::connect(&mut self.cx, &self.view);
                (self.shown, self.wire) = (shown, wire);
                self.links.insert(0, (app.generation, generation));
                self.sent.clear();
            }
            Step::Background => {
                self.update(|this, _, cx| this.release_held_keys(cx));
            }
            _ => {}
        }
        self.show(app);
    }

    /// UIKit's text view is in this state from now on. The app reads it with
    /// its next callback. A key that went down has that callback in the same
    /// turn, before any frame, so there the app is left to it.
    fn observe(&mut self, responder: bool, keys_down: usize) {
        self.cx.run_until_parked();
        self.update(|this, window, cx| {
            let view = this.input_port.view.replace(View {
                responder,
                keyed: keys_down,
                complete: true,
            });
            if view.is_none_or(|view| view.keyed >= keys_down) {
                this.before_input(window, cx);
            }
        });
    }

    /// Every item the app handed over reached the wire once, in order.
    fn compare_with_the_wire(&mut self) {
        const END: &str = "lab-end";
        self.update(|this, _, _| {
            this.terminal.link.pump();
            let handle = this.terminal.link.handle.as_ref();
            handle
                .unwrap_or_else(|| panic!("no connection"))
                .send_input(
                    "boot-v1",
                    "w1:p1",
                    [ClientPaneInputEvent::TextCommit(END.into())],
                )
                .unwrap_or_else(|e| panic!("end marker: {e}"));
        });
        let mut got = Vec::new();
        loop {
            let message = self.wire.recv_timeout(Duration::from_secs(5));
            let (id, events) = match message.unwrap_or_else(|e| panic!("after {got:?}: {e}")) {
                ClientMessage::ClientShellPaneInput { pane_id, events } => (pane_id, events),
                ClientMessage::ClientShellPopupInput {
                    terminal_id,
                    events,
                } => (terminal_id, events),
                _ => continue,
            };
            for event in &events {
                if *event == ClientPaneInputEvent::TextCommit(END.into()) {
                    assert_eq!(got, self.sent, "the wire, and what the core sent");
                    return;
                }
                got.push(format!("{id}:{}", describe(event)));
            }
        }
    }
}

/// The app in the window that `DRIVER` holds.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Window;

impl Machine for Window {
    fn new(_: &App, _: Timing) -> Self {
        Self
    }
    fn app_changed(&mut self, app: &App, step: Step) -> Vec<Out> {
        with(|driver| {
            driver.step(app, step);
            driver.outs()
        })
    }
    fn tap_field(&mut self, app: &App, field: u8) -> Vec<Out> {
        with(|driver| {
            let id = app.top().and_then(|top| field_id(top.surface, field));
            let id = id.unwrap_or_else(|| panic!("no field {field}"));
            driver.update(|this, window, cx| this.focus_field(id, window, cx));
            let mut outs = driver.outs();
            outs.push(Out::Keyboard);
            outs
        })
    }
    fn tap_terminal(&mut self, _: &App) -> Vec<Out> {
        vec![Out::Keyboard]
    }

    fn key_down(&mut self, _: &App, stroke: &Stroke, repeat: bool) -> (Answer, Vec<Out>) {
        with(|driver| {
            let event = KeyDownEvent {
                keystroke: wire::keystroke(stroke),
                is_held: repeat,
                prefer_character_input: false,
            };
            let passed = driver.cx.update(|window, cx| {
                window
                    .dispatch_event(PlatformInput::KeyDown(event), cx)
                    .propagate
            });
            if repeat {
                // It counts a frame later.
                driver
                    .cx
                    .executor()
                    .advance_clock(Duration::from_millis(16));
                driver.cx.run_until_parked();
            }
            let answer = if passed { Answer::Pass } else { Answer::Taken };
            (answer, driver.outs())
        })
    }
    fn key_up(&mut self, _: &App, key: &str) -> Vec<Out> {
        with(|driver| {
            let event = KeyUpEvent {
                keystroke: wire::keystroke(&Stroke::new(key, Mods::NONE)),
            };
            driver.cx.update(|window, cx| {
                window.dispatch_event(PlatformInput::KeyUp(event), cx);
            });
            driver.outs()
        })
    }
    fn drains(&mut self) -> bool {
        with(|driver| driver.update(|this, _, _| this.input_port.core.drains()))
    }
    fn tells(&mut self) -> bool {
        with(|driver| driver.update(|this, _, _| this.input_port.core.tells()))
    }
    /// As herdr-uikit asks: the press is in its ledger already.
    fn holds_press(&self, _: &App) -> bool {
        with(|driver| {
            driver.update(|this, window, cx| {
                let before = this.input_port.view;
                if let Some(view) = &mut this.input_port.view {
                    view.keyed += 1;
                }
                let marked = this.marked_text_range(window, cx).is_some();
                this.input_port.view = before;
                marked
            })
        })
    }
    /// Not by asking as herdr-uikit does: that question counts as one press.
    fn composes(&self, _: &App) -> bool {
        with(|driver| driver.update(|this, _, _| this.input_port.core.composes()))
    }
    fn fill(&mut self, _: &App, of: Surface, field: u8, text: &str, selected: bool) -> bool {
        let Some(id) = field_id(of, field) else {
            return false;
        };
        with(|driver| {
            driver.update(|this, _, cx| {
                this.set_field_text(id, text, cx);
                if selected {
                    this.select_in_field(id, 0..usize::MAX, cx);
                }
            });
        });
        true
    }
    fn ime_press(&mut self, _: &App, alt: bool) -> (bool, Vec<Out>) {
        with(|driver| {
            let held = Modifiers {
                alt,
                ..Modifiers::none()
            };
            // Option is a key in herdr-uikit's ledger, and none in the lab.
            let option = usize::from(alt);
            driver.cx.simulate_modifiers_change(held);
            let first = driver.update(|this, window, cx| {
                if let Some(view) = &mut this.input_port.view {
                    view.keyed += option;
                }
                let first = this.input_ime_press(window, cx);
                if let Some(view) = &mut this.input_port.view {
                    view.keyed -= option;
                }
                first
            });
            driver.cx.simulate_modifiers_change(Modifiers::none());
            (first, driver.outs())
        })
    }
    fn insert(&mut self, _: &App, whole: bool, text: &str) -> Vec<Out> {
        with(|driver| {
            driver.update(|this, window, cx| {
                let range = whole.then(|| this.marked_text_range(window, cx)).flatten();
                this.replace_text_in_range(range, text, window, cx);
            });
            driver.outs()
        })
    }
    fn mark(&mut self, _: &App, text: &str) -> Vec<Out> {
        with(|driver| {
            driver.update(|this, window, cx| {
                this.replace_and_mark_text_in_range(None, text, None, window, cx);
            });
            driver.outs()
        })
    }
    fn before_caret(&self, _: &App) -> String {
        with(|driver| {
            driver.update(|this, window, cx| {
                let caret = this.selected_text_range(false, window, cx);
                let caret = caret.map_or(0, |selection| selection.range.start);
                this.text_for_range(0..caret, &mut None, window, cx)
                    .unwrap_or_default()
            })
        })
    }
    fn waiting(&self) -> String {
        with(|driver| {
            driver.update(|this, _, _| {
                let core = &this.input_port.core;
                if core.has_open_word() {
                    core.waiting().0.to_owned()
                } else {
                    String::new()
                }
            })
        })
    }
    fn erase(&mut self, _: &App, count: usize) -> Vec<Out> {
        with(|driver| {
            driver.update(|this, window, cx| {
                let Some(selection) = this.selected_text_range(false, window, cx) else {
                    return;
                };
                let caret = selection.range.start;
                let over = caret - count..caret;
                this.set_selected_text_range(over.clone(), window, cx);
                this.replace_text_in_range(Some(over), "", window, cx);
            });
            driver.outs()
        })
    }
    fn band_control(&mut self, _: &App) -> Vec<Out> {
        with(|driver| {
            driver.update(|this, window, cx| this.latch_modifier(Mods::CONTROL, window, cx));
            driver.outs()
        })
    }
    fn band_key(&mut self, _: &App, stroke: &Stroke) -> Vec<Out> {
        with(|driver| {
            driver.update(|this, window, cx| this.tap_key(stroke, window, cx));
            driver.outs()
        })
    }
    fn observe(&mut self, _: &App, responder: bool, keys_down: usize) -> Vec<Out> {
        with(|driver| {
            driver.observe(responder, keys_down);
            driver.outs()
        })
    }
    /// The app sees it with its next look at UIKit, or with a frame.
    fn source_changes(&mut self, _: &App) -> Vec<Out> {
        with(|driver| {
            driver.update(|this, window, cx| {
                this.input_port.language += 1;
                this.hear_source(window, cx);
            });
            driver.outs()
        })
    }
    fn quiet(&mut self, _: &App, _: Quiet) -> Vec<Out> {
        with(|driver| {
            driver.update(|this, window, cx| this.input_quiet(window, cx));
            driver.outs()
        })
    }
    fn told(&mut self, _: &App) -> Vec<Out> {
        Vec::new()
    }
    fn tap_paste(&mut self, _: &App) -> Vec<Out> {
        with(|driver| {
            driver.update(|this, _, cx| this.start_paste(false, cx));
            let mut outs = vec![Out::Paste];
            outs.extend(driver.outs());
            outs
        })
    }
    /// The clipboard holds text, so the app never waits for a paste.
    fn paste_done(&mut self, _: &App, _: bool) -> Vec<Out> {
        Vec::new()
    }
    fn drawn(&mut self, _: &App) -> Vec<Out> {
        with(|driver| {
            driver.update(|_, _, cx| cx.notify());
            driver.cx.run_until_parked();
            driver.outs()
        })
    }
    fn accepts(&self, _: &App) -> bool {
        with(|driver| driver.update(|this, window, cx| this.accepts_text_input(window, cx)))
    }
    fn reclaims(&self) -> bool {
        true
    }
    fn strict(&self) -> bool {
        true
    }
    fn marked(&self, _: &App) -> String {
        with(|driver| {
            driver.update(|this, _, _| {
                let document = this.input_port.core.document();
                document.map_or_else(String::new, |document| document.marked_text().to_owned())
            })
        })
    }
    fn field(&self, surface: Surface, field: u8) -> String {
        with(|driver| {
            driver.update(|this, _, _| {
                field_id(surface, field)
                    .and_then(|id| this.field_text(id))
                    .unwrap_or_default()
                    .to_owned()
            })
        })
    }
    fn holds(&self) -> String {
        with(|driver| driver.update(|this, _, _| this.input_port.core.held_text()))
    }
    fn describe(&self, _: &App) -> Vec<(&'static str, String)> {
        Vec::new()
    }
}

/// Whether this driver can do `step`.
fn drives(sim: &Sim<Window>, step: Step) -> bool {
    let top = sim.app.top().map(|open| open.surface);
    match step {
        Step::TapOpen(surface) | Step::Press(Key::Open(surface)) => SURFACES.contains(&surface),
        // The page of the settings file is closed.
        Step::TapField(_) => top != Some(Surface::Settings),
        // Add host would dial.
        Step::Press(Key::Return) | Step::SoftReturn => top != Some(Surface::Hosts),
        // The Herdr key bindings are off (`a_held_prefix_waits_for_one_chord`).
        Step::Press(Key::Prefix) => false,
        // The sheet has a field more than the lab's.
        Step::Press(Key::Tab) => top != Some(Surface::Hosts),
        // The lab knows only the terminal's clipboard.
        Step::Press(Key::Paste) | Step::TapPaste => top.is_none(),
        // The key band is not there beside a hardware keyboard, and its
        // latch ends with the software keyboard, which the lab does not draw.
        Step::BandEscape => !sim.app.hardware,
        Step::BandControl => false,
        // Whether a program gets releases is decided in the lab as the key
        // goes down, and in the window as it goes out.
        Step::ReportAll => with(|d| d.update(|this, _, _| this.input_port.core.is_idle())),
        // The app keeps the host that was left; the lab's app does not.
        Step::SwitchHost => false,
        _ => true,
    }
}

/// A sequence that is the same in every run.
struct Dice(u64);

impl Dice {
    fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 % u64::try_from(limit.max(1)).unwrap_or(1)).unwrap_or(0)
    }
}

/// One order of `length` events, in the window and in the lab's own app
/// around the core. They have to do the same.
fn play(
    cx: &mut TestAppContext,
    seed: u64,
    length: usize,
    app: App,
    drops: bool,
) -> Result<(), String> {
    let driver = Driver::open(&app, cx);
    DRIVER.with_borrow_mut(|slot| *slot = Some(driver));
    let mut lab = Sim::<Fresh>::new(app.clone(), Timing::Pad);
    let mut sim = Sim::<Window>::new(app, Timing::Pad);
    let mut dice = Dice(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
    let mut order = Vec::new();
    for _ in 0..length {
        let mut steps = sim.steps();
        steps.retain(|step| drives(&sim, *step) && (drops || *step != Step::Drop));
        // Typing is what this is about: half of the steps.
        let typing: Vec<_> = steps
            .iter()
            .copied()
            .filter(|step| step.kind().starts_with("key-") || step.is_uikits())
            .collect();
        let from = if typing.is_empty() || dice.below(2) == 0 {
            &steps
        } else {
            &typing
        };
        let step = from[dice.below(from.len())];
        order.push(step);
        with(|driver| driver.last.clear());
        let (mut ours, mut theirs) = (sim.apply(step), lab.apply(step));
        // The lab's settings have a field. The window's have none, and a key
        // that nobody waits for there is not worth a notice.
        let notice = Event::Refused("input_refused_no_cursor");
        let settings = sim
            .app
            .top()
            .is_some_and(|top| top.surface == Surface::Settings);
        if settings && !ours.contains(&notice) {
            theirs.retain(|event| *event != notice);
        }
        if sim.paste && lab.paste {
            // The app has text from the clipboard at once.
            ours.extend(sim.apply(Step::PasteReady));
            theirs.extend(lab.apply(Step::PasteReady));
        }
        if ours != theirs || sim.uikit != lab.uikit {
            let last = with(|driver| std::mem::take(&mut driver.last));
            let core = with(|d| d.update(|this, _, _| format!("{:?}", *this.input_port.core)));
            return Err(format!(
                "seed {seed}, {order:?}\n app {ours:?}\n lab {theirs:?}\n app did {last:?}\n app {:?}\n lab {:?}\n app {core}\n lab {:?}",
                sim.uikit, lab.uikit, lab.input
            ));
        }
        if let Some(fault) = ours.iter().find(|event| matches!(event, Event::Fault(_))) {
            // The core alone does it too: the lab's search has to judge it.
            eprintln!("for the lab: seed {seed}, {fault:?} after {order:?}");
            break;
        }
    }
    if !drops && sim.app.link == Link::Up {
        with(Driver::compare_with_the_wire);
    }
    with(|driver| driver.update(|this, _, _| this.terminal.link.pause()));
    DRIVER.with_borrow_mut(Option::take);
    Ok(())
}

/// The lab's search shows that the core puts every order right; here the
/// window does with random ones what the core does in the lab, and all of it
/// reaches the wire.
#[gpui::test]
fn random_orders_of_events_end_as_in_the_lab(cx: &mut TestAppContext) {
    let number = |name: &str, default: u64| {
        let value = std::env::var(name).ok();
        value
            .and_then(|value| value.parse().ok())
            .unwrap_or(default)
    };
    let (first, runs) = (
        number("YEBISU_INPUT_SEED", 1),
        number("YEBISU_INPUT_RUNS", 12),
    );
    let mut wrong = Vec::new();
    for seed in first..first + runs {
        let app = App {
            // Every third person has no hardware keyboard.
            hardware: seed % 3 != 0,
            ..App::default()
        };
        if let Err(what) = play(cx, seed, 120, app, seed % 2 == 0) {
            wrong.push(what);
        }
    }
    assert!(
        wrong.is_empty(),
        "{} of {runs} orders differ:\n{}",
        wrong.len(),
        wrong.join("\n\n")
    );
}
