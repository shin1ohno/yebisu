//! The input code under test, seen from UIKit, the person and the host. The
//! new core and the version at 2c5fd08 both implement it.
use std::hash::Hash;

use yebisu_input::{Answer, Item, Stroke};

use crate::{
    app::{App, Surface, Term},
    step::Step,
};

/// What the input code does to the world outside it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Out {
    Send(Term, Item),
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
}

pub trait Machine: Clone + Eq + Hash + Send {
    /// `late`: UIKit types a press from the main queue.
    fn new(app: &App, late: bool) -> Self;

    /// `app` changed by `step`.
    fn app_changed(&mut self, app: &App, step: Step) -> Vec<Out>;
    fn tap_field(&mut self, app: &App, field: u8) -> Vec<Out>;
    fn tap_terminal(&mut self, app: &App) -> Vec<Out>;

    /// A press UIKit offers to the app first.
    fn key_down(&mut self, app: &App, stroke: &Stroke, repeat: bool) -> (Answer, Vec<Out>);
    fn key_up(&mut self, app: &App, key: &str) -> Vec<Out>;
    /// Whether a printable press goes to the input source first.
    fn ime_press(&mut self, app: &App) -> (bool, Vec<Out>);
    /// `whole`: UIKit names the marked range, as when it unmarks.
    fn insert(&mut self, app: &App, whole: bool, text: &str) -> Vec<Out>;
    fn mark(&mut self, app: &App, text: &str) -> Vec<Out>;
    /// A control modifier tapped on the key band.
    fn band_control(&mut self, app: &App) -> Vec<Out>;
    fn band_key(&mut self, app: &App, stroke: &Stroke) -> Vec<Out>;

    /// Whether the text view is first responder and a hardware key is down,
    /// as the app can read at any time.
    fn observe(&mut self, _app: &App, _responder: bool, _keys_down: bool) -> Vec<Out> {
        Vec::new()
    }
    fn quiet(&mut self, app: &App) -> Vec<Out>;
    fn told(&mut self, app: &App) -> Vec<Out>;
    fn paste_done(&mut self, app: &App, ok: bool) -> Vec<Out>;

    /// The answer to `accepts_text_input`.
    fn accepts(&self, app: &App) -> bool;
    /// The marked text UIKit reads back.
    fn marked(&self, app: &App) -> String;
    /// The text a field shows, marked text included.
    fn field(&self, surface: Surface, field: u8) -> String;
    /// All text it holds that has not reached a terminal, fields excluded.
    fn holds(&self) -> String;
    /// Its state in words, for the page.
    fn describe(&self, app: &App) -> Vec<(&'static str, String)>;
}
