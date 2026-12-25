//! Records real terminal sessions, replays them behind a simulated network
//! and scores predicted echo. docs/typing-lab.md says what is measured;
//! README.md how to use this.

pub mod caret;
pub mod derived;
mod error;
pub mod explain;
pub mod keys;
pub mod net;
pub mod numbers;
pub mod predictor;
pub mod record;
pub mod recording;
pub mod replay;
pub mod report;
pub mod sandbox;
pub mod score;
pub mod screens;
pub mod script;
pub mod session;
pub mod shown;
#[cfg(test)]
mod test_support;
pub mod truth;
pub mod tty;
pub mod typist;

pub use error::{Error, Result};
