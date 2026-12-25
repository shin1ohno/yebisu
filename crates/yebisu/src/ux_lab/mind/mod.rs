//! The simulated user's mind: carries out a goal on the complete app the way
//! a practised person would. It sees only what `Screen::look` returns, acts
//! only through `Screen::hands`, and remembers only what it did and read.
//! It never asks the fleet, the app's model or the design.
//!
//! ```text
//! picture.rs   a look -> things with words, states, the terminal's lines
//! knows.rs     which control does what, which words mean what
//! question.rs  options, and what the owner means to answer
//! act.rs       time, eyes, fingers and keys: every act costs seconds
//! attend.rs    reading one thing while other things change
//! answer.rs    the main chain: find who waits, read, answer
//! find.rs      catching up, finding an agent and going back, a lost host
//! chores.rs    starting, prompting, copying, following a link, comparing
//! ```
mod act;
mod answer;
mod attend;
mod chores;
mod find;
mod knows;
mod picture;
mod question;

#[cfg(test)]
mod tests;

pub(crate) use super::person::Person;
use super::person::Rect;
use super::{
    goal::{Goal, Outcome, Step},
    screen::Screen,
};
use knows::Does;
pub(super) use picture::bare;
use picture::{Picture, Who};
use std::{
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};

/// Why a goal ended before it was reached.
#[derive(Debug)]
pub(crate) enum Stop {
    /// The person gave up at the limit.
    Limit,
    Failed(String),
}

type Go<T = ()> = Result<T, Stop>;

/// Somebody the person has dealt with.
#[derive(Clone, Debug)]
struct Handled {
    who: Who,
    /// The words of the question, to know a new one.
    question: String,
    /// The card it was answered on, whose words are not the terminal's.
    card: Option<String>,
    at: f64,
}

pub(crate) struct Mind<'a> {
    screen: &'a mut Screen,
    person: &'a mut Person,
    began: Instant,
    limit: f64,
    /// Simulated time not yet spent because it was less than a frame.
    owed: f64,
    out: Outcome,
    /// Where the eyes and the finger are, in points.
    gaze: (f32, f32),
    finger: (f32, f32),
    /// The hands lie on the hardware keyboard.
    on_keys: bool,
    pic: Picture,
    /// Where things were found before, and how often at that very place.
    places: HashMap<String, ((f32, f32), u32)>,
    /// Who was answered, in order.
    handled: Vec<Handled>,
    /// How many answers were given in all.
    given: usize,
    /// How often a card held the whole question, against how often it was read.
    cards: (f64, f64),
    /// Seconds from a tap on an agent to its question, as experienced.
    opening: f64,
    /// Where the answer pad took the last answer.
    pad: Option<Rect>,
    /// The software keyboard comes by itself with an agent, as experienced.
    keyboard_comes: bool,
    hid_keyboard_at: f64,
    /// The software keyboard shows its plane of digits.
    digits: bool,
    /// The agent opened last, and when its terminal was there.
    opened: Who,
    opened_at: f64,
    /// What was on the screen when a card was answered last, and whose it was.
    by_card: Option<(Picture, Who)>,
    /// Agents that showed no question when opened, and when.
    fruitless: Vec<(Who, f64)>,
    /// Agents looked at one by one because nothing says who waits.
    visited: HashSet<String>,
    /// Everybody seen or counted to wait, and whether they still do as far as
    /// the person knows.
    waiting: Vec<(Who, bool)>,
    /// How many were known when the person listened last.
    heard_of: usize,
    /// How often the whole list was gone through without a find.
    scans: usize,
    /// The list was followed down, and up, to its end without a find.
    scanned: (bool, bool),
    /// The last tap hit something else; what it says there.
    missed_tap: Option<String>,
    /// The terminal shows older lines than the last ones.
    scrolled_back: bool,
    /// What was flicked may still roll: the terminal's page, or a list.
    rolling: bool,
    rolls_page: bool,
    /// The hosts stand above the agents in the list, as first seen.
    hosts_first: Option<bool>,
    /// Questions that could not be decided, and when.
    undecided: Vec<(String, f64)>,
    /// The next question comes where the one before was answered.
    cards_follow: bool,
    /// Seconds from an answer until the next agent opened by itself, as
    /// experienced in this run.
    follows: Option<f64>,
    /// Flicks it takes to reach the agents, as experienced.
    flicks: f64,
}

/// Every run launches the app, and a page that greets an owner who comes back
/// is up then. It belongs to a return: an owner who has been at work with the
/// app put it aside long ago, before this task and its time began.
pub(crate) fn settle_in(screen: &mut Screen, goal: &Goal) -> crate::Result<()> {
    if matches!(
        goal,
        Goal::CatchUp { .. } | Goal::Answer { reading: None, .. }
    ) {
        return Ok(());
    }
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
        screen.hands.wait(Duration::from_secs(1));
    }
    Ok(())
}

/// Carries out `goal` for at most `limit` simulated seconds.
pub(crate) fn pursue(screen: &mut Screen, person: &mut Person, goal: &Goal, limit: f64) -> Outcome {
    person.hold(screen.device.width, screen.device.height);
    // What sounded before the owner sat down was for nobody.
    super::take_sounds();
    if person.kind != "careful_newcomer" {
        for phrase in knows::FAMILIAR {
            person.knows_well(phrase);
        }
    }
    let (width, height) = (screen.device.width, screen.device.height);
    let mut mind = Mind {
        screen,
        person,
        began: Instant::now(),
        limit,
        owed: 0.0,
        out: Outcome::default(),
        gaze: (width * 0.6, height * 0.4),
        finger: (width * 0.6, height * 0.8),
        on_keys: false,
        pic: Picture::default(),
        places: HashMap::new(),
        handled: Vec::new(),
        given: 0,
        cards: (2.0, 2.5),
        opening: 0.6,
        pad: None,
        keyboard_comes: true,
        hid_keyboard_at: 0.0,
        digits: false,
        opened: Who::default(),
        opened_at: 0.0,
        fruitless: Vec::new(),
        visited: HashSet::new(),
        waiting: Vec::new(),
        heard_of: 0,
        scans: 0,
        scanned: (false, false),
        missed_tap: None,
        by_card: None,
        scrolled_back: false,
        rolling: false,
        rolls_page: false,
        hosts_first: None,
        undecided: Vec::new(),
        cards_follow: true,
        follows: None,
        flicks: 1.0,
    };
    let ended = match goal {
        Goal::Answer {
            count,
            reading,
            meant,
        } => mind.answer_all(*count, reading.as_deref(), meant),
        Goal::CatchUp { states } => mind.catch_up(states),
        Goal::Find { hint, back, from } => mind.find(hint, *back, from.as_deref()),
        Goal::Compare { first, second } => mind.compare(first, second),
        Goal::Start { host, app } => mind.start(host, app),
        Goal::Prompt {
            agent,
            text,
            picture,
        } => mind.prompt(agent, text, *picture),
        Goal::Copy { agent, marker } => mind.copy(agent, marker),
        Goal::Link { agent, marker } => mind.follow_link(agent, marker),
        Goal::Recover { host, meant } => mind.recover(host, meant),
    };
    match ended {
        // The other goals say themselves whether they were reached.
        Ok(()) => {
            mind.out.belief.done |= matches!(goal, Goal::Answer { .. } | Goal::Recover { .. })
        }
        Err(Stop::Limit) => mind.note("gave up", String::new()),
        Err(Stop::Failed(why)) => mind.note("failed", why),
    }
    if std::env::var_os("YEBISU_UX_STEPS").is_some() {
        println!("{}", serde_json::to_string(goal).unwrap_or_default());
        tell(&mind.out);
    }
    mind.out
}

/// Prints what the person did, for people who look into one run.
fn tell(out: &Outcome) {
    for step in &out.steps {
        let on: String = step.on.chars().take(150).collect();
        println!(
            "{:7.2} {:6.2}  {:<14} {on}",
            step.at, step.seconds, step.what
        );
    }
}

impl Mind<'_> {
    /// Seconds since the goal was set.
    fn now(&self) -> f64 {
        self.began.elapsed().as_secs_f64()
    }

    /// Writes down something that took no time of its own.
    fn note(&mut self, what: &'static str, on: String) {
        self.note_since(self.now(), what, on);
    }

    /// Writes down what began at `at` and ends now.
    fn note_since(&mut self, at: f64, what: &'static str, on: String) {
        let seconds = self.now() - at;
        self.out.steps.push(Step {
            at,
            seconds,
            what,
            on,
        });
    }
}
