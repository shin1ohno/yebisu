//! STAND-IN until the simulated person lands (`mind/`, `person/`): it opens
//! the first agent row again and again and types the answer the goal names
//! once the words of a question are on the screen. It has no eyes, no speed
//! and makes no mistakes; its records only prove that the lab can score.
use super::{
    goal::{Goal, Meant, Outcome, Step},
    screen::Screen,
};
use gpui::{point, px};
use std::time::Duration;

pub(crate) struct Person;

impl Person {
    pub(crate) fn named(_: &str, _: u64) -> crate::Result<Self> {
        Ok(Self)
    }
}

/// The number the terminal shows before the option that is meant.
fn number(texts: &str, option: &str) -> Option<char> {
    let start: String = option
        .chars()
        .filter(|c| !c.is_whitespace())
        .take(24)
        .collect();
    let at = texts.find(&format!(".{start}"))?;
    texts[..at].chars().next_back().filter(char::is_ascii_digit)
}

fn answer(texts: &str, meant: &Meant) -> Option<String> {
    let clean = |text: &String| text.split_whitespace().collect::<String>();
    if !meant
        .after_reading
        .iter()
        .all(|words| texts.contains(&clean(words)))
    {
        return None;
    }
    match (&meant.option, &meant.text) {
        (Some(option), _) => number(texts, option).map(String::from),
        (_, Some(text)) => Some(format!("{text}\n")),
        _ => None,
    }
}

pub(crate) fn pursue(screen: &mut Screen, _: &mut Person, goal: &Goal, limit: f64) -> Outcome {
    let mut outcome = Outcome::default();
    let (count, meant) = match goal {
        Goal::Answer { count, meant, .. } => (*count, meant.clone()),
        Goal::Recover { meant, .. } => (1, meant.clone()),
        _ => return outcome,
    };
    let start = screen.world.now();
    let mut answered = 0;
    while answered < count && screen.world.now() - start < limit {
        let at = screen.world.now();
        let look = screen.look().unwrap_or_default();
        let row = look
            .controls
            .iter()
            .find(|c| c.name.starts_with("sidebar-core-agent-"));
        let Some(row) = row else {
            // AGENTS is below: one slow drag of the sidebar.
            let (from, to) = (point(px(150.0), px(500.0)), point(px(150.0), px(120.0)));
            let finger = screen.hands.finger_down(from);
            screen
                .hands
                .finger_to(finger, from, to, Duration::from_millis(400));
            screen.hands.wait(Duration::from_millis(200));
            screen.hands.finger_up(finger, to);
            screen.hands.wait(Duration::from_millis(300));
            outcome.scrolls += 1;
            continue;
        };
        screen.hands.tap(row.at.center(), Duration::from_millis(80));
        outcome.taps += 1;
        screen.hands.wait(Duration::from_millis(1500));
        let look = screen.look().unwrap_or_default();
        // The terminal column, right of the sidebar.
        let texts: String = look
            .texts
            .iter()
            .filter(|text| f32::from(text.bounds.origin.x) > 300.0)
            .flat_map(|text| text.text.split_whitespace())
            .collect();
        if let Some(keys) = meant.iter().find_map(|meant| answer(&texts, meant)) {
            for key in keys.chars() {
                match key {
                    '\n' => screen.hands.return_key(),
                    key => drop(screen.hands.insert(&key.to_string())),
                }
                outcome.keys += 1;
            }
            answered += 1;
            outcome.noticed.push(at - start);
            screen.hands.wait(Duration::from_millis(1500));
        }
        outcome.steps.push(Step {
            at: at - start,
            seconds: screen.world.now() - at,
            what: "tap",
            on: "first agent row".into(),
        });
    }
    outcome.belief.done = answered >= count;
    outcome
}
