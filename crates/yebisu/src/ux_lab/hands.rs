//! A person's hands on the complete app: touches, the software keyboard as
//! iPadOS shows it, its Japanese input, a hardware keyboard, and the keys on
//! UIKit's own accessory row.
use super::trace::{Below, Film, Trace, drawing};
use crate::{
    app::Smoke,
    edit_menu::{Availability, EditAction, MenuPresenter, MenuToken},
    shell::key_band::{bar::Placement, keys},
};
use gpui::{
    AnyWindowHandle, Edges, Entity, HeadlessAppContext, KeyDownEvent, KeyUpEvent, Keystroke,
    Modifiers, ModifiersChangedEvent, Pixels, PlatformInput, PlatformInputHandler,
    PlatformWindow as _, Point, TestWindow, TextInputStateChange, TouchEvent, TouchId, TouchPhase,
    WindowInsets, point, px,
};
use std::{
    cell::RefCell,
    rc::Rc,
    time::{Duration, Instant},
};

/// One frame. An iPad draws up to 120 a second; 60 halve the cost of a run and
/// change no wait by more than 8 ms.
pub(crate) const FRAME: Duration = Duration::from_micros(16_667);
/// UIKit's keyboard animation; herdr-uikit eases the inset over it.
const KEYBOARD_ANIMATION: Duration = Duration::from_millis(250);

/// herdr-uikit `window/keyboard.rs` `Dismissal`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Dismissal {
    #[default]
    None,
    Application,
    /// The keyboard's own hide key: it stays away until the app asks for it.
    User,
}

/// The software keyboard, from the calls GPUI makes on its platform window.
#[derive(Debug, Default)]
pub(crate) struct SoftKeyboard {
    /// Docked height with the 48 pt accessory row.
    pub(crate) height: f32,
    pub(crate) hardware: bool,
    dismissal: Dismissal,
    focused: bool,
    seen: (usize, usize, usize),
    up: bool,
    from: f32,
    inset: f32,
    age: Duration,
}

impl SoftKeyboard {
    fn read(&mut self, window: &TestWindow) {
        let shows = window.virtual_keyboard_requests();
        let hides = window.virtual_keyboard_dismissals();
        let states = window.text_input_state_changes();
        if hides > self.seen.1 && self.dismissal != Dismissal::User {
            self.dismissal = Dismissal::Application;
        }
        if shows > self.seen.0 {
            self.dismissal = Dismissal::None;
        }
        for change in states.iter().skip(self.seen.2) {
            match change {
                TextInputStateChange::FocusGained => self.focused = true,
                TextInputStateChange::FocusLost => self.focused = false,
                _ => continue,
            }
            // `Keyboard::focus_changed`: an app's own hide ends with the focus.
            if self.dismissal == Dismissal::Application {
                self.dismissal = Dismissal::None;
            }
        }
        self.seen = (shows, hides, states.len());
    }
    /// The text view is first responder: typed text has somewhere to go.
    pub(crate) fn takes_text(&self) -> bool {
        self.focused && self.dismissal == Dismissal::None
    }
    pub(crate) fn is_up(&self) -> bool {
        self.up
    }
    /// How much of the window's bottom it covers now, points.
    pub(crate) fn inset(&self) -> f32 {
        self.inset
    }
    /// One frame of the show or hide animation; whether the inset moved.
    fn step(&mut self) -> bool {
        let up = self.takes_text() && !self.hardware;
        if up != self.up {
            self.up = up;
            self.from = self.inset;
            self.age = Duration::ZERO;
        }
        let target = if self.up { self.height } else { 0. };
        if self.inset == target {
            return false;
        }
        self.age += FRAME;
        let progress = (self.age.as_secs_f32() / KEYBOARD_ANIMATION.as_secs_f32()).min(1.);
        self.inset = self.from + (target - self.from) * (1. - (1. - progress).powi(3));
        true
    }
}

/// The iPadOS edit menu, as far as the app sees it.
#[derive(Clone, Default)]
pub(crate) struct EditMenu(pub(crate) Rc<RefCell<EditMenuState>>);
#[derive(Default)]
pub(crate) struct EditMenuState {
    last: u64,
    pub(crate) shown: Option<(u64, Point<Pixels>)>,
    pub(crate) offers: Availability,
}
impl MenuPresenter for EditMenu {
    fn publish(&mut self, _: AnyWindowHandle, offers: Option<Availability>) {
        self.0.borrow_mut().offers = offers.unwrap_or_default();
    }
    fn present(&mut self, _: AnyWindowHandle, at: Point<Pixels>) -> Option<MenuToken> {
        let mut state = self.0.borrow_mut();
        // UIKit shows no menu that offers nothing.
        if !(state.offers.copy || state.offers.paste) {
            return None;
        }
        state.last += 1;
        state.shown = Some((state.last, at));
        Some(MenuToken::Recorded(state.last))
    }
    fn dismiss(&mut self, _: AnyWindowHandle, token: MenuToken) {
        let MenuToken::Recorded(token) = token;
        let mut state = self.0.borrow_mut();
        state.shown = state.shown.filter(|(shown, _)| *shown != token);
    }
    fn revoked(&self, _: AnyWindowHandle, token: MenuToken) -> Option<String> {
        let MenuToken::Recorded(token) = token;
        let shown = self.0.borrow().shown.map(|(shown, _)| shown);
        (shown != Some(token)).then(|| "Dismissed".into())
    }
}

pub(crate) struct Hands {
    pub(crate) cx: HeadlessAppContext,
    pub(crate) window: AnyWindowHandle,
    pub(crate) app: Entity<Smoke>,
    pub(crate) keyboard: SoftKeyboard,
    pub(crate) menu: EditMenu,
    /// Off, the fence herdr-uikit would end stays shut (a check only).
    pub(crate) native: bool,
    /// What the glass feels and shows, for a run that asks for it.
    pub(crate) trace: Option<Trace>,
    pub(crate) film: Option<Film>,
    contacts: u64,
    /// Safe area at the top and bottom, points.
    safe: (f32, f32),
}

impl Hands {
    pub(crate) fn new(
        mut cx: HeadlessAppContext,
        window: AnyWindowHandle,
        app: Entity<Smoke>,
        device: &super::screen::Device,
    ) -> gpui::Result<Self> {
        let menu = EditMenu::default();
        let presenter = menu.clone();
        cx.update_window(window, |_, window, cx| {
            window.activate_window();
            app.update(cx, |this, _| this.edit_menu.presenter = Box::new(presenter));
        })?;
        cx.run_until_parked();
        let mut hands = Self {
            cx,
            window,
            app,
            keyboard: SoftKeyboard {
                height: device.keyboard,
                hardware: device.hardware_keyboard,
                ..SoftKeyboard::default()
            },
            menu,
            native: true,
            trace: None,
            film: None,
            contacts: 0,
            safe: (device.safe_top, device.safe_bottom),
        };
        hands.lay_out_keyboard();
        Ok(hands)
    }

    fn platform(&self) -> TestWindow {
        self.cx
            .test_window(self.window)
            .unwrap_or_else(|| panic!("the window closed"))
    }

    fn send(&mut self, input: PlatformInput) -> bool {
        let handled = self
            .cx
            .update_window(self.window, |_, window, cx| {
                !window.dispatch_event(input, cx).propagate
            })
            .unwrap_or_else(|error| panic!("{error}"));
        self.cx.run_until_parked();
        handled
    }

    /// One display frame: timers, next-frame callbacks (touch momentum, the
    /// smooth scroll), UIKit's text retirement and the keyboard.
    pub(crate) fn frame(&mut self) {
        // The process clock (`Instant::now`) and GPUI's test clock move together.
        std::thread::sleep(FRAME);
        let behind = Instant::now().saturating_duration_since(self.cx.background_executor.now());
        self.cx.advance_clock(behind);
        self.cx
            .update_window(self.window, |_, window, cx| window.simulate_next_frame(cx))
            .unwrap_or_else(|error| panic!("{error}"));
        self.cx.run_until_parked();
        if self.native {
            self.retire_native_text();
        }
        self.keyboard.read(&self.platform());
        if self.keyboard.step() {
            self.lay_out_keyboard();
        }
        self.roll();
    }

    /// Gives the film this frame.
    fn roll(&mut self) {
        let Some(now) = self.film.as_mut().and_then(Film::wants) else {
            return;
        };
        let size = self.platform().content_size();
        let below = Below {
            window: (size.width.into(), size.height.into()),
            inset: self.keyboard.inset,
            height: self.keyboard.height,
        };
        let (cx, window) = (&mut self.cx, self.window);
        let drawing = cx
            .update_window(window, |_, window, _| drawing(window))
            .unwrap_or_else(|error| panic!("film: {error}"));
        let Some(film) = &mut self.film else {
            return;
        };
        super::screen::outside(|| {
            if film.is_new(drawing) {
                let picture = cx
                    .capture_screenshot(window)
                    .unwrap_or_else(|error| panic!("film: {error}"));
                film.draw(drawing, &picture);
            }
            film.show(&below, now)
        })
        .unwrap_or_else(|error| panic!("film: {error}"));
    }

    /// Notes a key pressed on either keyboard.
    fn keyed(&mut self, key: Option<char>) {
        if let Some(trace) = &mut self.trace {
            trace.key();
        }
        if let (Some(film), Some(key)) = (&mut self.film, key) {
            film.key(key);
        }
    }

    pub(crate) fn wait(&mut self, time: Duration) {
        for _ in 0..time.as_nanos().div_ceil(FRAME.as_nanos()) {
            self.frame();
        }
    }

    pub(crate) fn wait_until(&mut self, limit: Duration, done: impl Fn(&Smoke) -> bool) -> bool {
        for _ in 0..limit.as_nanos().div_ceil(FRAME.as_nanos()) {
            if self.app.read_with(&self.cx, |this, _| done(this)) {
                return true;
            }
            self.frame();
        }
        false
    }

    fn lay_out_keyboard(&mut self) {
        let placement = if self.keyboard.up {
            Placement::Docked
        } else {
            Placement::Hidden
        };
        let hardware = self.keyboard.hardware;
        self.app.update(&mut self.cx, |this, _| {
            this.shell.fit.keyboard_placement = placement;
            this.shell.fit.hardware_keyboard_attached = hardware;
        });
        self.platform().simulate_insets_change(WindowInsets {
            safe_area: Edges {
                top: px(self.safe.0),
                bottom: px(self.safe.1),
                ..Edges::default()
            },
            ime: Edges {
                bottom: px(self.keyboard.inset),
                ..Edges::default()
            },
            ..WindowInsets::default()
        });
        self.cx.run_until_parked();
    }

    /// herdr-uikit replaces the text client after a discarded composition, a
    /// closed sheet, palette or search, and tells the app; off iOS nobody does.
    fn retire_native_text(&mut self) {
        let app = self.app.clone();
        self.cx
            .update_window(self.window, |_, window, cx| {
                app.update(cx, |this, cx| {
                    let palette = this.local_palette_retirement().is_some();
                    if this.terminal.input.requires_gesture()
                        && this.retirement_owner_focused(palette, window)
                        && let Some(ticket) = this.begin_text_retirement(40)
                        && this.complete_text_retirement(&ticket, 40, 41)
                    {
                        cx.notify();
                    }
                    if let Some(ticket) = this.begin_find_retirement(40)
                        && this.complete_find_retirement(&ticket, 40, 41, window)
                    {
                        cx.notify();
                    }
                });
            })
            .unwrap_or_else(|error| panic!("{error}"));
        self.cx.run_until_parked();
    }

    // Fingers

    fn contact(&mut self, id: u64, phase: TouchPhase, position: Point<Pixels>) {
        self.send(PlatformInput::Touch(TouchEvent {
            id: TouchId(id),
            phase,
            position,
            predicted_position: None,
            force: None,
        }));
    }

    pub(crate) fn finger_down(&mut self, at: Point<Pixels>) -> u64 {
        if let Some(trace) = &mut self.trace {
            let named = self.cx.update_window(self.window, |_, window, _| {
                super::screen::drawn_name_at(window, at)
            });
            trace.down(at, named.ok().flatten());
        }
        if let Some(film) = &mut self.film {
            film.finger(at, false);
        }
        self.contacts += 1;
        self.contact(self.contacts, TouchPhase::Started, at);
        self.contacts
    }

    pub(crate) fn finger_to(
        &mut self,
        id: u64,
        from: Point<Pixels>,
        to: Point<Pixels>,
        over: Duration,
    ) {
        let steps = over.as_nanos().div_ceil(FRAME.as_nanos()).max(1);
        for step in 1..=steps {
            self.frame();
            let part = step as f32 / steps as f32;
            let now = from + (to - from) * part;
            self.contact(id, TouchPhase::Moved, now);
            if let Some(film) = &mut self.film {
                film.finger(now, false);
            }
        }
        if let Some(trace) = &mut self.trace {
            trace.moved(to);
        }
    }

    pub(crate) fn finger_up(&mut self, id: u64, at: Point<Pixels>) {
        if let Some(film) = &mut self.film {
            film.finger(at, true);
        }
        self.contact(id, TouchPhase::Ended, at);
    }

    /// Whether the touch reached the app: a point under the keyboard is UIKit's.
    pub(crate) fn tap(&mut self, at: Point<Pixels>, contact: Duration) -> bool {
        let height = self.platform().content_size().height;
        if at.y >= height - px(self.keyboard.inset) {
            return false;
        }
        let id = self.finger_down(at);
        self.wait(contact);
        self.finger_up(id, at);
        true
    }

    /// Touch and hold, then drag when `to` is given (a selection).
    pub(crate) fn hold(&mut self, at: Point<Pixels>, held: Duration, to: Option<Point<Pixels>>) {
        let id = self.finger_down(at);
        self.wait(held);
        if let Some(to) = to {
            self.finger_to(id, at, to, Duration::from_millis(400));
        }
        self.finger_up(id, to.unwrap_or(at));
    }

    // Text

    /// UIKit's text view calls GPUI's installed handler outside any app update.
    fn handler<R>(&mut self, call: impl FnOnce(&mut PlatformInputHandler) -> R) -> Option<R> {
        let mut window = self.platform();
        let mut handler = window.take_input_handler()?;
        let result = call(&mut handler);
        // The call may have drawn a frame that installed a newer handler.
        let newer = window.take_input_handler();
        window.set_input_handler(newer.unwrap_or(handler));
        self.cx.run_until_parked();
        Some(result)
    }

    /// `insertText:` of one key of the software keyboard, or a commit.
    pub(crate) fn insert(&mut self, text: &str) -> bool {
        self.keyed(text.chars().next());
        self.keyboard.read(&self.platform());
        self.keyboard.takes_text()
            && self
                .handler(|handler| handler.replace_text_in_range(None, text))
                .is_some()
    }

    /// `setMarkedText:selectedRange:` of the Japanese keyboard.
    pub(crate) fn mark(&mut self, text: &str) -> bool {
        self.keyed(None);
        self.keyboard.read(&self.platform());
        let end = text.encode_utf16().count();
        self.keyboard.takes_text()
            && self
                .handler(|handler| {
                    handler.replace_and_mark_text_in_range(None, text, Some(end..end));
                })
                .is_some()
    }

    /// Return on the software keyboard: ends a composition, else is a key.
    pub(crate) fn return_key(&mut self) {
        self.keyed(Some('\n'));
        let committed = self.handler(|handler| {
            let marked = handler.marked_text_range()?;
            let mut adjusted = None;
            let text = handler.text_for_range(marked.clone(), &mut adjusted)?;
            handler.replace_text_in_range(Some(adjusted.unwrap_or(marked)), &text);
            Some(())
        });
        if committed.flatten().is_none() {
            self.press(
                Keystroke {
                    modifiers: Modifiers::default(),
                    key: "enter".into(),
                    key_char: Some("\n".into()),
                },
                false,
            );
        }
    }

    /// A key press and release. A hardware key the app declines is typed by
    /// UIKit through the text view.
    pub(crate) fn press(&mut self, keystroke: Keystroke, hardware: bool) -> bool {
        self.keyed(None);
        let modifiers = keystroke.modifiers;
        if hardware && modifiers.modified() {
            self.modifiers(modifiers);
        }
        let handled = self.send(PlatformInput::KeyDown(KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held: false,
            prefer_character_input: false,
        }));
        if hardware
            && !handled
            && let Some(text) = keystroke.key_char.clone()
            && text.chars().any(|ch| !ch.is_control())
        {
            self.insert(&text);
        }
        self.send(PlatformInput::KeyUp(KeyUpEvent { keystroke }));
        if hardware && modifiers.modified() {
            self.modifiers(Modifiers::default());
        }
        handled
    }

    fn modifiers(&mut self, modifiers: Modifiers) {
        self.send(PlatformInput::ModifiersChanged(ModifiersChangedEvent {
            modifiers,
            ..ModifiersChangedEvent::default()
        }));
    }

    /// A hardware chord such as `cmd-shift-p`.
    pub(crate) fn chord(&mut self, chord: &'static str) -> bool {
        let keystroke = Keystroke::parse(chord)
            .unwrap_or_else(|error| panic!("{chord}: {error}"))
            .with_simulated_ime();
        self.press(keystroke, true)
    }

    /// Chooses an item of the edit menu, if it is open.
    pub(crate) fn menu_item(&mut self, action: EditAction) -> bool {
        // UIKit runs the item's action first and closes the menu after it.
        let Some((token, _)) = self.menu.0.borrow().shown else {
            return false;
        };
        let app = self.app.clone();
        self.cx
            .update_window(self.window, |_, window, cx| {
                app.update(cx, |this, cx| {
                    let token = Some(MenuToken::Recorded(token));
                    this.native_menu_action(action, token, window, cx);
                });
            })
            .unwrap_or_else(|error| panic!("{error}"));
        self.menu.0.borrow_mut().shown = None;
        self.cx.run_until_parked();
        true
    }

    /// The key at the keyboard's corner that hides it.
    pub(crate) fn hide_key(&mut self) -> bool {
        let shown = self.keyboard.is_up();
        if shown {
            self.keyboard.dismissal = Dismissal::User;
        }
        shown
    }

    /// A key of UIKit's accessory row over the software keyboard.
    pub(crate) fn bar_key(&mut self, name: &str) -> bool {
        let Some(index) = keys::ALL.iter().position(|key| key.name == name) else {
            return false;
        };
        if !self.keyboard.is_up() {
            return false;
        }
        self.keyed(None);
        let app = self.app.clone();
        self.cx
            .update_window(self.window, |_, window, cx| {
                app.update(cx, |this, cx| {
                    this.press_bar_key(keys::id(index), window, cx);
                });
            })
            .unwrap_or_else(|error| panic!("{error}"));
        self.cx.run_until_parked();
        true
    }

    /// The painted centre of a debug selector, if it is drawn.
    pub(crate) fn target(&self, selector: &str) -> Option<Point<Pixels>> {
        self.cx
            .debug_bounds(self.window, selector)
            .map(|bounds| bounds.center())
    }

    pub(crate) fn cell(&self, column: u16, row: u16) -> Point<Pixels> {
        self.app.read_with(&self.cx, |this, _| {
            let g = this.terminal.geometry;
            g.grid.origin
                + point(
                    px((f32::from(column) + 0.5) * g.cell_width),
                    px((f32::from(row) + 0.5) * g.cell_height),
                )
        })
    }
}
