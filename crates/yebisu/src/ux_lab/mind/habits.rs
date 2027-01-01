//! What a daily user has learned of this app by using it. Nobody tells it to
//! the person: it comes from a practice with the same app and another fleet
//! (`tasks/practice.rs`), and goes on changing during a task. A newcomer
//! starts without.
use super::{
    Person,
    knows::{self, Does},
    picture::{Picture, Thing},
};
use crate::ux_lab::{goal::Goal, person::Rect, screen::Screen};
use std::time::Duration;

/// Cards taken to have held their question before any was read.
const HELD: f64 = 2.0;
/// How long somebody who does not know it yet waits for the next agent to
/// open by itself: twice, in the practice.
const CURIOUS: f64 = 2.0;

#[derive(Clone, Debug)]
pub(crate) struct Habits {
    /// How often a card held the whole question, against how often it was read.
    pub(super) cards: (f64, f64),
    /// Seconds from a tap on an agent to its question.
    pub(super) opening: f64,
    /// Seconds of a question answered with a tap or a key, from the answer
    /// before: on cards, and in terminals.
    on_card: Option<f64>,
    in_terminal: Option<f64>,
    /// The software keyboard comes by itself with an agent.
    pub(super) keyboard_comes: bool,
    /// Seconds from an answer until the next agent has opened by itself.
    pub(super) follows: Option<f64>,
    /// The top of the list shows who waits; else it is left at the agents.
    pub(super) top_tells: bool,
    /// The hosts stand above the agents in the list, as seen at its top.
    pub(super) hosts_first: Option<bool>,
    /// The space that was open when the task began, "space · host": the owner
    /// knows where they are, also when the list shows other rows now.
    pub(super) here: Option<String>,
}

impl Habits {
    /// Of somebody who knows the controls and not yet this app.
    pub(crate) fn none() -> Self {
        Self {
            cards: (HELD, HELD + 0.5),
            opening: 0.6,
            on_card: None,
            in_terminal: None,
            keyboard_comes: true,
            follows: None,
            top_tells: true,
            hosts_first: None,
            here: None,
        }
    }

    /// Of somebody who begins the practice, on a screen where some wait.
    pub(super) fn curious(screen: &mut Screen, person: &Person) -> crate::Result<Self> {
        let begun = Self {
            follows: Some(CURIOUS),
            ..Self::none()
        };
        let mut habits = settle(screen, person, false, begun)?;
        let look = screen.look()?;
        habits.sees_who_waits(&Picture::of(&look, person, screen.device.points_per_mm));
        Ok(habits)
    }

    /// Two questions say nothing of how long others take.
    pub(super) fn without_pace(mut self) -> Self {
        (self.on_card, self.in_terminal) = (None, None);
        self
    }

    /// A card has held a whole question, answers and all.
    pub(super) fn knows_cards(&self) -> bool {
        self.cards.0 > HELD
    }

    /// Seconds that a question on a card took less than one in its terminal.
    pub(super) fn saved_on_cards(&self) -> Option<f64> {
        Some(self.in_terminal? - self.on_card?)
    }

    /// A question took `seconds`, on a card or in its terminal.
    pub(super) fn took(&mut self, seconds: f64, card: bool) {
        let mean = if card {
            &mut self.on_card
        } else {
            &mut self.in_terminal
        };
        *mean = Some(mean.map_or(seconds, |mean| mean + (seconds - mean) * 0.3));
    }

    /// Learns from a screen on which somebody waits whether the top of the
    /// list says so.
    fn sees_who_waits(&mut self, pic: &Picture) {
        let Some(list) = pic.whole_list() else {
            return;
        };
        let tells = |t: &Thing| {
            matches!(t.does, Does::Agent | Does::Card) && t.asks() && list.holds(t.at.centre())
        };
        self.top_tells = pic.things.iter().any(tells);
    }
}

/// Every run launches the app. An owner who has been at work with it before
/// this task and its time began has put aside the page that greets a return,
/// and has left the list where it shows who waits: the app keeps that place.
/// An owner who comes back to it finds both as they are after a launch.
pub(crate) fn settle_in(
    screen: &mut Screen,
    person: &Person,
    goal: &Goal,
    habits: Habits,
) -> crate::Result<Habits> {
    let returns = matches!(
        goal,
        Goal::CatchUp { .. } | Goal::Answer { reading: None, .. }
    );
    settle(screen, person, returns, habits)
}

fn settle(
    screen: &mut Screen,
    person: &Person,
    returns: bool,
    mut habits: Habits,
) -> crate::Result<Habits> {
    if !returns {
        put_aside(screen)?;
    }
    let points_per_mm = screen.device.points_per_mm;
    let pic = Picture::of(&screen.look()?, person, points_per_mm);
    habits.hosts_first = pic.hosts_first();
    habits.here = pic.current(Does::Space).map(|space| pic.place_of(space));
    if !returns && !habits.top_tells {
        rest_at_agents(screen, person)?;
    }
    Ok(habits)
}

/// Closes a page that covers the terminal.
fn put_aside(screen: &mut Screen) -> crate::Result<()> {
    let closes = |name: &str| knows::does(name).0 == Does::PutAside;
    let look = screen.look()?;
    let covered = !look
        .controls
        .iter()
        .any(|c| knows::does(&c.name).0 == Does::Terminal);
    let close = look.controls.iter().find(|c| closes(&c.name));
    if let Some(close) = close.filter(|_| covered) {
        screen
            .hands
            .tap(close.at.center(), Duration::from_millis(80));
        screen.hands.wait(Duration::from_millis(500));
    }
    Ok(())
}

/// Moves the list, when it is open, until the agents begin at its top, below
/// their heading.
fn rest_at_agents(screen: &mut Screen, person: &Person) -> crate::Result<()> {
    /// Room for the heading, points.
    const HEADING: f32 = 44.0;
    let points_per_mm = screen.device.points_per_mm;
    for _ in 0..12 {
        let pic = Picture::of(&screen.look()?, person, points_per_mm);
        let Some(list) = pic.whole_list().filter(|_| super::find::listed(&pic)) else {
            return Ok(());
        };
        let mut agents = pic.doing(Does::Agent).map(|t| t.at.y);
        let way = agents
            .next()
            .map_or(f32::INFINITY, |y| y - list.y - HEADING);
        if way < 8.0 || !drag(screen, person, list, way.min(list.h * 0.6))? {
            return Ok(());
        }
    }
    Ok(())
}

/// Draws the list up by `way` points and lets it go at rest; whether it moved.
fn drag(screen: &mut Screen, person: &Person, list: Rect, way: f32) -> crate::Result<bool> {
    const FEW_FRAMES: Duration = Duration::from_millis(70);
    let points_per_mm = screen.device.points_per_mm;
    let before = Picture::of(&screen.look()?, person, points_per_mm);
    let (x, y) = (list.x + list.w * 0.5, list.y + list.h * 0.85);
    let at = |y: f32| gpui::point(gpui::px(x), gpui::px(y));
    let hands = &mut screen.hands;
    let finger = hands.finger_down(at(y));
    hands.finger_to(finger, at(y), at(y - way), FEW_FRAMES);
    hands.wait(FEW_FRAMES);
    hands.finger_up(finger, at(y - way));
    hands.wait(FEW_FRAMES);
    let now = Picture::of(&screen.look()?, person, points_per_mm);
    Ok(before.list_moved(&now) > 1.0)
}
