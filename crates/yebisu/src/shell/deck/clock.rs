//! The clock that the deck goes by. A host test moves it itself
//! (`clock_seams.rs`), so how busy the machine is changes no result.
#[cfg(not(test))]
pub(crate) fn now() -> std::time::Instant {
    std::time::Instant::now()
}

#[cfg(test)]
#[path = "clock_seams.rs"]
mod seams;
#[cfg(test)]
pub(crate) use seams::{now, pass};
