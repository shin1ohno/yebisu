//! Entry point of the lab. Ignored in ordinary runs: it needs the virtual
//! clock (scripts/ux-lab/lab.py loads it).
//!
//! `YEBISU_UX_JOBS` names a file with one job per line (`tasks/run.rs`); each
//! gives one line `RECORD {..}`. `YEBISU_UX_JOB` holds one job for people
//! who want to look: it taps what it is told and saves a picture each time.
use super::{
    goal::Outcome,
    screen::Screen,
    tasks::{self, run},
};
use crate::edit_menu::EditAction;
use gpui::{point, px};
use std::{panic::AssertUnwindSafe, time::Duration};

/// `YEBISU_UX_JOB`: which design, for how long, and where pictures go.
#[derive(Debug, serde::Deserialize)]
#[serde(default)]
struct Job {
    design: serde_json::Value,
    /// The name of a device, or one in full.
    device: serde_json::Value,
    /// Whose fleet to show.
    task: String,
    seed: u64,
    repeats: f64,
    seconds: f64,
    taps: Vec<String>,
    out: String,
}

impl Default for Job {
    fn default() -> Self {
        Self {
            design: serde_json::Value::Null,
            device: serde_json::Value::Null,
            task: "clear-ten".into(),
            seed: 1,
            repeats: 0.0,
            seconds: 6.0,
            taps: Vec::new(),
            out: ".".into(),
        }
    }
}

#[test]
#[ignore = "UX lab"]
fn lab() {
    // The test harness has begun a line; every record starts one of its own.
    println!();
    match std::env::var("YEBISU_UX_JOBS") {
        Ok(path) => jobs(&path),
        Err(_) => look(),
    }
}

/// Runs the jobs of a file in turn, each in an app of its own. A run after
/// others gave the record it gives alone, byte for byte (measured on eight).
/// A job that breaks gives a record with `error` and ends the process, whose state is
/// not to be trusted after it; whoever started it runs the rest again.
fn jobs(path: &str) {
    let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{path}: {e}"));
    for line in text.lines().filter(|line| !line.trim().is_empty()) {
        let job: run::Job =
            serde_json::from_str(line).unwrap_or_else(|e| panic!("job {line}: {e}"));
        let result = std::panic::catch_unwind(AssertUnwindSafe(|| run::run(&job)));
        let error = match result {
            Ok(Ok(record)) => {
                let record = serde_json::to_string(&record);
                println!(
                    "RECORD {}",
                    record.unwrap_or_else(|e| panic!("record: {e}"))
                );
                continue;
            }
            Ok(Err(error)) => error.to_string(),
            Err(_) => "the run panicked; its message is above".into(),
        };
        println!("RECORD {}", job.broken(&error));
        panic!("{}: {error}", job.task);
    }
}

/// Drags the sidebar up by `points` with a finger that rests before it lifts.
fn drag(screen: &mut Screen, points: f32) {
    let from = point(px(150.0), px(450.0));
    let to = from - point(px(0.0), px(points));
    let finger = screen.hands.finger_down(from);
    let time = Duration::from_millis(600);
    screen.hands.finger_to(finger, from, to, time);
    screen.hands.wait(Duration::from_millis(200));
    screen.hands.finger_up(finger, to);
    screen.hands.wait(Duration::from_millis(500));
}

fn look() {
    let job: Job = std::env::var("YEBISU_UX_JOB")
        .map(|text| serde_json::from_str(&text).unwrap_or_else(|e| panic!("job: {e}")))
        .unwrap_or_default();
    super::choose(&job.design).unwrap_or_else(|e| panic!("design: {e}"));
    let setup = tasks::make(&job.task, job.seed, job.repeats)
        .unwrap_or_else(|| panic!("no task {}", job.task));
    let device = run::device(&job.device).unwrap_or_else(|e| panic!("{e}"));
    let mut screen = Screen::boot(&setup.fleet, device).unwrap_or_else(|e| panic!("{e}"));
    screen.hands.wait(Duration::from_secs_f64(job.seconds));
    let watch = run::Watch::start(&mut screen, &setup).unwrap_or_else(|e| panic!("{e}"));
    let goal = serde_json::to_string(&setup.goal).unwrap_or_default();
    println!("GOAL {goal} {:?}", setup.truth.agents);
    let mut shot = 0;
    let mut picture = |screen: &mut Screen| {
        let picture = screen.picture().unwrap_or_else(|e| panic!("{e}"));
        let path = format!("{}/lab{shot}.png", job.out);
        picture.save(path).unwrap_or_else(|e| panic!("{e}"));
        shot += 1;
    };
    picture(&mut screen);
    for name in &job.taps {
        // `type:` types on the keyboard and `hide:` hides it, `at:x,y` taps a
        // point, `hold:` rests on drawn words and `drag:` selects them, `paste:`
        // is the edit menu's, `scroll:` moves the sidebar, `wait:` lets seconds pass.
        if let Some(text) = name.strip_prefix("type:") {
            for key in text.chars() {
                match key {
                    '\n' => screen.hands.return_key(),
                    key => drop(screen.hands.insert(&key.to_string())),
                }
            }
            screen.hands.wait(Duration::from_millis(1500));
            picture(&mut screen);
            continue;
        }
        if let Some((act, words)) = name
            .split_once(':')
            .filter(|(act, _)| matches!(*act, "hold" | "drag"))
        {
            let look = screen.look().unwrap_or_else(|e| panic!("{e}"));
            let Some(text) = look.texts.iter().find(|text| text.text.contains(words)) else {
                panic!("{words} is not on the screen");
            };
            // The words' place in the row, in a font of even width.
            let row = text.bounds;
            let x = |byte: usize| {
                let share = byte as f32 / text.text.len().max(1) as f32;
                row.origin.x + row.size.width * share
            };
            let start = text.text.find(words).unwrap_or_default();
            let end = start + words.len();
            let at = |x| point(x, row.center().y);
            if act == "drag" {
                let inside = px(3.0);
                let to = Some(at(x(end) - inside));
                let from = at(x(start) + inside);
                screen.hands.hold(from, Duration::from_millis(700), to);
            } else {
                let middle = at(x(start + words.len() / 2));
                screen.hands.hold(middle, Duration::from_millis(700), None);
            }
            screen.hands.wait(Duration::from_millis(1500));
            let menu = screen.hands.menu.0.borrow();
            println!("MENU {:?} {:?}", menu.shown, menu.offers);
            drop(menu);
            picture(&mut screen);
            continue;
        }
        if name == "paste:" {
            let pasted = screen.hands.menu_item(EditAction::Paste);
            println!("PASTE {pasted}");
            screen.hands.wait(Duration::from_millis(500));
            picture(&mut screen);
            continue;
        }
        if name == "hide:" {
            screen.hands.hide_key();
            screen.hands.wait(Duration::from_millis(1500));
            picture(&mut screen);
            continue;
        }
        if let Some(place) = name.strip_prefix("at:") {
            let place: Vec<f32> = place.split(',').filter_map(|n| n.parse().ok()).collect();
            let [x, y] = place[..] else {
                panic!("{name}: two numbers");
            };
            let contact = Duration::from_millis(80);
            screen.hands.tap(point(px(x), px(y)), contact);
            screen.hands.wait(Duration::from_millis(1500));
            picture(&mut screen);
            continue;
        }
        if let Some(points) = name.strip_prefix("scroll:") {
            let points: f32 = points.parse().unwrap_or_else(|e| panic!("{name}: {e}"));
            drag(&mut screen, points);
            picture(&mut screen);
            continue;
        }
        if let Some(seconds) = name.strip_prefix("wait:") {
            let seconds = seconds.parse().unwrap_or_else(|e| panic!("{name}: {e}"));
            screen.hands.wait(Duration::from_secs_f64(seconds));
            picture(&mut screen);
            continue;
        }
        // `open:` first scrolls the sidebar until the control is there.
        let (name, drags) = match name.strip_prefix("open:") {
            Some(name) => (name, 20),
            None => (name.as_str(), 0),
        };
        let mut look = screen.look().unwrap_or_else(|e| panic!("{e}"));
        for _ in 0..drags {
            if look.controls.iter().any(|c| c.name.starts_with(name)) {
                break;
            }
            drag(&mut screen, 300.0);
            look = screen.look().unwrap_or_else(|e| panic!("{e}"));
        }
        let Some(control) = look.controls.iter().find(|c| c.name.starts_with(name)) else {
            let names: Vec<_> = look.controls.iter().map(|c| &c.name).collect();
            panic!("{name} is not on the screen: {names:?}");
        };
        screen
            .hands
            .tap(control.at.center(), Duration::from_millis(80));
        screen.hands.wait(Duration::from_millis(1500));
        picture(&mut screen);
    }
    let look = screen.look().unwrap_or_else(|e| panic!("{e}"));
    for text in &look.texts {
        println!(
            "{:?} {:.0}pt contrast {:.1} {:?}",
            text.text, text.font_size, text.contrast, text.bounds
        );
    }
    for control in &look.controls {
        println!("{} {:?}", control.name, control.at);
    }
    // As if the owner now said that it is done.
    let mut outcome = Outcome::default();
    outcome.belief.done = true;
    let score = watch.end(&mut screen, &setup, &outcome);
    println!(
        "SCORE {}",
        serde_json::to_string(&score).unwrap_or_default()
    );
    for shown in screen.world.shown() {
        println!(
            "shown {}",
            serde_json::to_string(&shown).unwrap_or_default()
        );
    }
    for entry in screen.world.log() {
        println!("{}", serde_json::to_string(&entry).unwrap_or_default());
    }
}
