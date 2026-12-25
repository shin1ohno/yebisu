//! The input code of 2c5fd08, ported decision by decision so that its answer
//! to a run of the lab can be compared with the new core's. Comments name the
//! original file and lines, relative to crates/yebisu/src at that commit.
//! README.md says how it was checked against the real code and what it leaves
//! out.
//!
//! - [`text`], [`terminal`], [`gate`]: `Input`, `TerminalInput`, the text gate;
//! - [`callbacks`]: UIKit's text callbacks and the handler that gets them;
//! - [`keys`]: presses, by the element that has GPUI's focus;
//! - [`surfaces`], [`native`]: what opens and closes over the terminal;
//! - [`retirement`]: the discard fence, its tickets and Find's handoff;
//! - [`frame`]: one drawn frame and the 33 ms poll;
//! - [`connection`]: switches, the link, paste.
use std::collections::{BTreeSet, VecDeque};

use yebisu_input::{Answer, Stroke};

use crate::{
    app::{App, Link, Name, Surface, Term},
    machine::{Machine, Out, Replaced},
    step::Step,
    uikit::Timing,
};

mod callbacks;
mod connection;
mod frame;
mod gate;
mod keys;
mod native;
pub mod record;
mod retirement;
mod surfaces;
mod terminal;
mod text;
pub mod trace;
pub mod walks;

use connection::Handoff;
use native::Native;
use retirement::{FindHandoff, Retirement, Task};
use surfaces::{Band, FindBar, Hosts, Palette, PathEntry};
use terminal::{Destination, TerminalInput};
use text::Input;

/// Which of GPUI's focus handles has the focus.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Focus {
    /// No handle, or one whose element is gone.
    Nobody,
    /// `terminal_focus`.
    Terminal,
    /// `Smoke::focus`: the Host field while the Add host sheet is up, and
    /// otherwise tracked by no element.
    App,
    Settings,
    Path,
    Find,
    Palette,
    /// The field of a closed palette whose keyboard is still being retired.
    RetiredPalette,
    Port,
    Name,
    NewSpace,
}

/// The platform input handler GPUI installed at the end of the last draw.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Handler {
    None,
    /// `Smoke`, for the terminal or for the Host field.
    Smoke,
    Name,
    Port,
    Path,
    Find,
    Palette,
}

/// `TerminalView` (terminal_view.rs:19-81) of one host.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct View {
    input: TerminalInput,
    /// `Live::input_epoch`: moves whenever the destination changes.
    epoch: u16,
    /// `Link::generation`.
    generation: u16,
    /// What the reader published last, as the destination it names.
    published: Option<Term>,
    /// The host named another pane and its surface has not come: the reader
    /// drops the old one (live.rs:254-277), and there is no destination.
    unframed: bool,
    /// The mailbox is dirty: the next poll takes it.
    dirty: bool,
    /// `size`: whether a frame asked for the window's size since the dial.
    sized: bool,
    /// A frame asked for the size the window has now. One that does not draw
    /// the terminal asks for none.
    asked: bool,
    needs_focus: bool,
    restore_keys: bool,
    /// `navigating`: a Herdr 1 command waits for its answer.
    navigating: bool,
}

impl View {
    fn new() -> Self {
        Self {
            input: TerminalInput::default(),
            epoch: 1,
            generation: 1,
            published: None,
            unframed: false,
            dirty: true,
            sized: false,
            asked: true,
            needs_focus: false,
            restore_keys: false,
            navigating: false,
        }
    }
}

/// One call from outside: what the app shows, and what it is asked to do.
struct World<'a> {
    app: &'a App,
    out: Vec<Out>,
}

impl World<'_> {
    fn connected(&self) -> bool {
        self.app.link != Link::Down
    }
    /// `Live::status`, which the terminal's status line shows.
    fn status(&mut self, why: &'static str) {
        self.out.push(Out::Refused(why));
    }
    /// `request_virtual_keyboard`.
    fn keyboard(&mut self) {
        self.out.push(Out::Keyboard);
    }
}

/// `Smoke` with the state that decides where input goes.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Legacy {
    /// The host the run starts on and the other one; both stay connected.
    views: [View; 2],
    at: usize,
    /// `Board::selection`, one number per host switch.
    selection: u16,
    focus: Focus,
    handler: Handler,
    /// The window is active.
    active: bool,
    settings: bool,
    path: PathEntry,
    hosts: Option<Hosts>,
    forward: Option<Input>,
    new_space: bool,
    find: Option<FindBar>,
    find_handoff: FindHandoff,
    palette: Palette,
    retirement: Retirement,
    handoff: Handoff,
    native: Option<Native>,
    /// `Actions::consumed`: names of keys whose press the UI took.
    consumed: BTreeSet<String>,
    /// GPUI's `pending_keyboard_down` of the focused field: Return went down
    /// on it, and its release is a click (gpui elements/div.rs:3081-3150).
    clicking: Option<Focus>,
    /// The last finished draw took text, so the software keyboard is up. A
    /// keyboard the person put away is not known here.
    keyboard: bool,
    /// `App::small` as of the last call.
    small: bool,
    /// The window's size changed and no frame has come for it. `App::waiting`
    /// also stands for the frame after a switch.
    resized: bool,
    band: Band,
    /// Foreground tasks and SDK events that wait on the main queue. The lab
    /// runs one per marker (`Machine::quiet`).
    tasks: VecDeque<Task>,
}

impl Legacy {
    fn view(&self) -> &View {
        &self.views[self.at]
    }
    fn view_mut(&mut self) -> &mut View {
        &mut self.views[self.at]
    }
    fn input(&self) -> &TerminalInput {
        &self.view().input
    }
    fn input_mut(&mut self) -> &mut TerminalInput {
        &mut self.view_mut().input
    }

    fn front(&self, app: &App) -> Option<Term> {
        app.front().filter(|_| !self.view().unframed)
    }

    /// terminal_input.rs:20-39 `destination`, of the state the app shows. The
    /// reader's mailbox and the drawn copy are one here (README.md).
    fn destination(&self, app: &App) -> Option<Destination> {
        self.front(app).map(|term| Destination {
            term,
            epoch: self.view().epoch,
        })
    }

    /// `new_space_open`, `forward_sheet_open`, `hosts_sheet_modal`.
    fn sheet_open(&self) -> bool {
        self.hosts.is_some() || self.forward.is_some() || self.new_space
    }
    /// shell/footer/keys.rs:43-46 `input_modal`.
    fn input_modal(&self) -> bool {
        self.settings || self.sheet_open()
    }
    /// shell/footer/keys.rs:48-56.
    fn terminal_owns_text_input(&self) -> bool {
        !self.sheet_open()
    }
    /// shell/rename.rs:422-426.
    fn native_field_open(&self) -> bool {
        self.native.is_some() || self.palette.is_open()
    }

    fn is_open(&self, surface: Surface) -> bool {
        match surface {
            Surface::Find => self.find.is_some(),
            Surface::Palette => self.palette.is_open(),
            Surface::Search | Surface::Rename => self
                .native
                .as_ref()
                .is_some_and(|native| native.surface == surface && !native.closing()),
            Surface::Hosts => self.hosts.is_some(),
            Surface::Forward => self.forward.is_some(),
            Surface::NewSpace => self.new_space,
            Surface::Settings => self.settings,
        }
    }

    fn world(app: &App) -> World<'_> {
        World {
            app,
            out: Vec::new(),
        }
    }

    /// The line under the terminal: terminal_controls.rs:160-189
    /// `terminal_status`, without the status of the connection.
    fn terminal_status(&self, app: &App) -> Option<&'static str> {
        if self.view().navigating {
            return Some("Navigating… · input paused");
        }
        if let Some(reason) = self.find_handoff.reason {
            return Some(reason);
        }
        if app.link == Link::Down {
            return None;
        }
        if self.input().held_until_tap().is_some() {
            // `format!("{reason} · tap terminal to type")`; the lab has one
            // reason (native.rs).
            return Some("Not connected · tap terminal to type");
        }
        if self.input().requires_gesture() {
            return Some(
                self.retirement
                    .reason
                    .unwrap_or("Text input paused · tap terminal to type"),
            );
        }
        None
    }

    /// Where the next letter from the software keyboard goes.
    fn place(&self, app: &App) -> &'static str {
        if let Some(native) = &self.native {
            return if native.open() {
                native.surface.name()
            } else {
                "nowhere (the native field opens or closes)"
            };
        }
        match self.handler {
            Handler::None => "nowhere (nothing has the focus)",
            Handler::Smoke if self.hosts.is_some() => "host field",
            Handler::Smoke if self.find.is_some() => "nowhere (search is open)",
            Handler::Smoke if self.view().navigating => "nowhere (waits for the tab)",
            Handler::Smoke if self.front(app).is_none() => "nowhere (no terminal is shown)",
            Handler::Smoke => "terminal",
            Handler::Name => "name field",
            Handler::Port => "port field",
            Handler::Path => "path field",
            Handler::Find => "find",
            Handler::Palette => "palette",
        }
    }
}

fn host(name: Name) -> usize {
    usize::from(name == Name::Other)
}

impl Machine for Legacy {
    fn new(app: &App, _: Timing) -> Self {
        let mut legacy = Self {
            views: [View::new(), View::new()],
            at: host(app.shown),
            selection: 1,
            focus: Focus::Terminal,
            handler: Handler::None,
            active: true,
            settings: false,
            path: PathEntry::default(),
            hosts: None,
            forward: None,
            new_space: false,
            find: None,
            find_handoff: FindHandoff::default(),
            palette: Palette::default(),
            retirement: Retirement::default(),
            handoff: Handoff::default(),
            native: None,
            consumed: BTreeSet::new(),
            clicking: None,
            keyboard: true,
            small: app.small,
            resized: app.waiting,
            band: Band::default(),
            tasks: VecDeque::new(),
        };
        let mut world = Self::world(app);
        legacy.publish(app);
        legacy.frames(&mut world);
        legacy.settle();
        legacy
    }

    fn app_changed(&mut self, app: &App, step: Step) -> Vec<Out> {
        let mut world = Self::world(app);
        self.change(step, &mut world);
        world.out
    }
    fn tap_field(&mut self, app: &App, field: u8) -> Vec<Out> {
        let mut world = Self::world(app);
        if let Some(open) = app.top() {
            self.tap_on_field(open.surface, field, &mut world);
        }
        world.out
    }
    fn tap_terminal(&mut self, app: &App) -> Vec<Out> {
        let mut world = Self::world(app);
        self.selection_tap(&mut world);
        world.out
    }

    fn key_down(&mut self, app: &App, stroke: &Stroke, repeat: bool) -> (Answer, Vec<Out>) {
        let mut world = Self::world(app);
        let stopped = self.dispatch_key_down(stroke, repeat, &mut world);
        let answer = if stopped { Answer::Taken } else { Answer::Pass };
        (answer, world.out)
    }
    fn key_up(&mut self, app: &App, key: &str) -> Vec<Out> {
        let mut world = Self::world(app);
        self.dispatch_key_up(key, &mut world);
        world.out
    }
    /// actions/herdr_keys/ime.rs:154-157 and gpui input.rs:297-300: a field
    /// that takes text lets the input source see a printable key first.
    fn ime_press(&mut self, app: &App, _: bool) -> (bool, Vec<Out>) {
        (self.accepts(app), Vec::new())
    }
    fn insert(&mut self, app: &App, whole: bool, text: &str) -> Vec<Out> {
        let mut world = Self::world(app);
        self.replace_text(whole, text, &mut world);
        world.out
    }
    fn mark(&mut self, app: &App, text: &str) -> Vec<Out> {
        let mut world = Self::world(app);
        self.mark_text(text, &mut world);
        world.out
    }
    fn before_caret(&self, _: &App) -> String {
        self.text_before_caret()
    }
    fn erase(&mut self, app: &App, count: usize) -> Vec<Out> {
        let mut world = Self::world(app);
        self.erase_text(count, &mut world);
        world.out
    }
    fn band_control(&mut self, app: &App) -> Vec<Out> {
        let mut world = Self::world(app);
        self.press_key_band(None, &mut world);
        world.out
    }
    fn band_key(&mut self, app: &App, stroke: &Stroke) -> Vec<Out> {
        let mut world = Self::world(app);
        self.press_key_band(Some(stroke), &mut world);
        world.out
    }

    /// Nothing in 2c5fd08 tells UIKit to deliver what it holds: its task
    /// runs on the main queue while text of a key may still be on its way.
    fn drains(&mut self) -> bool {
        false
    }
    fn quiet(&mut self, app: &App, _: crate::machine::Quiet) -> Vec<Out> {
        let mut world = Self::world(app);
        if let Some(task) = self.tasks.pop_front() {
            self.run_task(task, &mut world);
        }
        world.out
    }
    /// The SDK tells UIKit of a changed text by itself; the app does nothing.
    fn told(&mut self, _: &App) -> Vec<Out> {
        Vec::new()
    }
    fn paste_done(&mut self, app: &App, ok: bool) -> Vec<Out> {
        let mut world = Self::world(app);
        self.paste_prepared(ok, &mut world);
        world.out
    }
    fn drawn(&mut self, app: &App) -> Vec<Out> {
        let mut world = Self::world(app);
        self.frames(&mut world);
        self.settle();
        world.out
    }
    fn replaced(&mut self, app: &App, went: Replaced) -> Vec<Out> {
        let mut world = Self::world(app);
        self.view_replaced(went, &mut world);
        self.frames(&mut world);
        self.settle();
        world.out
    }

    fn accepts(&self, app: &App) -> bool {
        self.accepts_text_input(app)
    }
    fn marked(&self, _: &App) -> String {
        self.marked_text()
    }
    fn field(&self, surface: Surface, field: u8) -> String {
        self.field_text(surface, field)
    }
    fn holds(&self) -> String {
        let mut all = String::new();
        for view in &self.views {
            view.input.holds(&mut all);
        }
        self.handoff.holds(&mut all);
        all
    }

    fn has_band(&self, app: &App) -> bool {
        self.band_shown(app)
    }

    fn describe(&self, app: &App) -> Vec<(&'static str, String)> {
        let yes = |on: bool| if on { "yes" } else { "no" }.to_owned();
        let input = self.input();
        let fence = match (input.requires_gesture(), input.key_resumes()) {
            (false, _) => "open",
            (true, true) => "closed until a hardware key or a new text view",
            (true, false) => "closed until a new text view or a tap",
        };
        let find = match (self.find_handoff.paused, self.find_handoff.needs_request) {
            (false, _) => "open",
            (true, true) => "paused, asks again at the next frame",
            (true, false) => "paused, asks no more",
        };
        let retiring = match (&self.palette.retiring, self.retirement.reason) {
            (None, _) => "no".into(),
            (Some(_), None) => "yes".into(),
            (Some(_), Some(_)) => "yes, keys blocked".into(),
        };
        vec![
            ("place", self.place(app).into()),
            ("fence", fence.into()),
            ("find handoff", find.into()),
            ("palette retiring", retiring),
            ("tap hold", yes(input.held_until_tap().is_some())),
            ("navigating", yes(self.view().navigating)),
            ("focus", format!("{:?}", self.focus).to_lowercase()),
            (
                "status line",
                self.terminal_status(app).unwrap_or_default().into(),
            ),
        ]
    }
}

#[cfg(test)]
mod tests;
