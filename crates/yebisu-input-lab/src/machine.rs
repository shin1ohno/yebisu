//! The input code under test, seen from UIKit, the person and the host. The
//! new core and the version at 2c5fd08 both implement it.
use std::hash::Hash;

use yebisu_input::{Answer, Item, Stroke};

use crate::{
    app::{App, Surface, Term},
    step::Step,
    uikit::Timing,
};

/// What the input code does to the world outside it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Out {
    Send(Term, Item),
    /// The app was told of a key. Only from a `Machine::strict` version.
    Did(Did),
    Open(Surface),
    /// The top surface closes.
    Close,
    /// A paste begins; the app reads the clipboard.
    Paste,
    /// The next marker on the main queue.
    AskQuiet,
    /// After the next frame, once UIKit heard of the text change.
    AskTold,
    /// Shows the software keyboard and makes the text view first responder.
    Keyboard,
    /// The person is told that something typed did not arrive.
    Refused(&'static str),
    /// `surface` closed by itself or did not open; it need not be the top
    /// one. The input code knows already and hears nothing back.
    Gone(Surface),
    /// The app did not ask the host for the last switch.
    NotAsked,
    /// Another responder takes the keyboard: the composition UIKit has ends
    /// and reaches nobody. Only 2c5fd08 does this, for UIKit's own fields.
    EndComposition,
    /// The SDK puts a new text view in place of the old one, which takes the
    /// composition and the text on its way through the old view with it.
    /// `Machine::replaced` hears how it went. Only 2c5fd08 does this.
    Replace {
        /// It works while a key is held down; otherwise that refuses it.
        held_keys: bool,
    },
}

/// What a key came to, other than text or an item for a terminal.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Did {
    /// Return and Escape in a field, told to the surface.
    Submit(Surface, u8),
    Cancel(Surface, u8),
    /// Tab went to this field, and selected its text.
    Focus(Surface, u8),
    /// A shortcut of the app.
    Open(Surface),
    Close,
    /// The letter after the prefix key.
    Chord,
}

/// What the app did in the block of `Out::AskQuiet` before it calls `quiet`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Quiet {
    Ran,
    /// It told UIKit that the text changed.
    Told,
    /// The same on an iPad, where UIKit delivers all it has as it is told.
    Delivered,
}

/// What came of `Out::Replace`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Replaced {
    /// Refused: a key is down.
    KeyHeld,
    /// The new view is there; whether it is first responder.
    Done { first_responder: bool },
}

pub trait Machine: Clone + Eq + Hash + Send {
    fn new(app: &App, timing: Timing) -> Self;

    /// `app` changed by `step`.
    fn app_changed(&mut self, app: &App, step: Step) -> Vec<Out>;
    fn tap_field(&mut self, app: &App, field: u8) -> Vec<Out>;
    fn tap_terminal(&mut self, app: &App) -> Vec<Out>;

    /// A press UIKit offers to the app first.
    fn key_down(&mut self, app: &App, stroke: &Stroke, repeat: bool) -> (Answer, Vec<Out>);
    fn key_up(&mut self, app: &App, key: &str) -> Vec<Out>;
    /// Whether the app makes UIKit deliver what it holds before `quiet`.
    fn drains(&mut self) -> bool {
        true
    }
    /// Asked after `quiet`, in the same block: whether the app tells UIKit
    /// once more, which ends a composition that outlived the first time (F13).
    fn tells(&mut self) -> bool {
        false
    }
    /// The app puts `text` into a field that opens, as a name to change is.
    /// `selected`: typing replaces it. Whether it can.
    fn fill(&mut self, _: &App, _: Surface, _field: u8, _text: &str, _selected: bool) -> bool {
        false
    }
    /// Whether a printable press goes to the input source first.
    /// `alt`: Option is down.
    fn ime_press(&mut self, app: &App, alt: bool) -> (bool, Vec<Out>);
    /// `whole`: UIKit names the marked range, as when it unmarks.
    fn insert(&mut self, app: &App, whole: bool, text: &str) -> Vec<Out>;
    fn mark(&mut self, app: &App, text: &str) -> Vec<Out>;
    /// The composition ends with this insertion.
    fn commit(&mut self, app: &App, text: &str) -> Vec<Out> {
        self.insert(app, false, text)
    }
    /// The text UIKit reads before the caret.
    fn before_caret(&self, _app: &App) -> String {
        String::new()
    }
    /// The accent of a dead key waits for the next key.
    fn accent_waits(&self) -> bool {
        false
    }
    /// Text at the terminal that waits and is not marked.
    fn waiting(&self) -> String {
        String::new()
    }
    /// UIKit selects `count` characters before the caret and deletes them,
    /// whatever they are.
    fn erase(&mut self, _app: &App, _count: usize) -> Vec<Out> {
        Vec::new()
    }
    /// A control modifier tapped on the key band.
    fn band_control(&mut self, app: &App) -> Vec<Out>;
    fn band_key(&mut self, app: &App, stroke: &Stroke) -> Vec<Out>;

    /// Whether the text view is first responder and a hardware key is down,
    /// as the app can read at any time.
    fn observe(&mut self, _app: &App, _responder: bool, _keys_down: usize) -> Vec<Out> {
        Vec::new()
    }
    /// Another input source or keyboard types than the last time the app
    /// looked, which it does when it observes.
    fn source_changes(&mut self, _app: &App) -> Vec<Out> {
        Vec::new()
    }
    fn quiet(&mut self, app: &App, did: Quiet) -> Vec<Out>;
    fn told(&mut self, app: &App) -> Vec<Out>;
    fn paste_done(&mut self, app: &App, ok: bool) -> Vec<Out>;
    /// The frames after a step were drawn. Called once at the end of every
    /// step, before UIKit reads `accepts`.
    fn drawn(&mut self, _: &App) -> Vec<Out> {
        Vec::new()
    }
    /// The answer to `Out::Replace`.
    fn replaced(&mut self, _: &App, _: Replaced) -> Vec<Out> {
        Vec::new()
    }

    /// A menu or a button pastes where the cursor is.
    fn tap_paste(&mut self, _: &App) -> Vec<Out> {
        Vec::new()
    }
    /// The answer to `accepts_text_input`.
    fn accepts(&self, app: &App) -> bool;
    /// Whether the app asks for first responder with every frame in which the
    /// text view should have it and does not.
    fn reclaims(&self) -> bool {
        false
    }
    /// Whether it is held to what only the new contract promises: the app is
    /// told of every key that is no text.
    fn strict(&self) -> bool {
        false
    }
    /// The marked text UIKit reads back.
    fn marked(&self, app: &App) -> String;
    /// Whether a press goes to UIKit unasked, because text is marked.
    fn holds_press(&self, app: &App) -> bool {
        !self.marked(app).is_empty()
    }
    /// The word that keys typed last, which no touch may type again: nothing
    /// tells that from UIKit marking the word once more (F78).
    fn last_word(&self) -> String {
        String::new()
    }
    /// Whether a press is for the composition that is open.
    fn composes(&self, app: &App) -> bool {
        self.holds_press(app)
    }
    /// The text a field shows, marked text included.
    fn field(&self, surface: Surface, field: u8) -> String;
    /// All text it holds that has not reached a terminal, fields excluded.
    fn holds(&self) -> String;
    /// The part of that a program has for certain once its terminal is there:
    /// no word that still goes on.
    fn handed(&self) -> String {
        String::new()
    }
    /// Whether the key band is on the screen; nobody can press it otherwise.
    fn has_band(&self, _: &App) -> bool {
        true
    }
    /// Its state in words, for the page.
    fn describe(&self, app: &App) -> Vec<(&'static str, String)>;
}
