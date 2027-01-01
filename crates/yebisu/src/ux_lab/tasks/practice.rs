//! What makes a daily user of each design: a few questions answered with it,
//! in another fleet, before the run. Nobody tells the person what the design
//! does; it is seen here as it will be seen later.
use super::{
    super::{
        goal::Goal,
        mind::{self, Habits, Person},
        screen::{Device, Screen},
    },
    make,
    run::quiet,
};
use serde_json::Value;
use std::{
    collections::HashMap,
    sync::{Mutex, PoisonError},
    time::Duration,
};

/// The fleet of the practice: no run has this seed.
const SEED: u64 = u64::MAX;
/// Questions answered in it, and the seconds it may take.
const QUESTIONS: usize = 2;
const LIMIT: f64 = 60.0;

/// The habits of a daily user of `design` on `device`. The same for every
/// task, person and seed, so a process finds them out once.
pub(super) fn habits(design: &Value, device: &Device) -> crate::Result<Habits> {
    static KNOWN: Mutex<Option<HashMap<String, Habits>>> = Mutex::new(None);
    let key = format!("{design} {device:?}");
    let known = || KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(habits) = known().as_ref().and_then(|known| known.get(&key)) {
        return Ok(habits.clone());
    }
    let habits = practise(device)?;
    known().get_or_insert_default().insert(key, habits.clone());
    Ok(habits)
}

fn practise(device: &Device) -> crate::Result<Habits> {
    let failed = || std::io::Error::other("no practice");
    let setup = make("clear-ten", SEED, 0.0).ok_or_else(failed)?;
    let Goal::Answer { meant, .. } = setup.goal else {
        return Err(failed().into());
    };
    let goal = Goal::Answer {
        count: QUESTIONS,
        reading: None,
        meant,
    };
    let mut person = Person::named("desk_expert", SEED, None)?;
    let mut screen = Screen::boot(&setup.fleet, device.clone())?;
    let warm_up = Duration::from_secs_f64(setup.warm_up_seconds);
    screen.hands.wait(warm_up);
    let habits = mind::practise(&mut screen, &mut person, &goal, LIMIT)?;
    drop(screen);
    quiet();
    Ok(habits)
}
