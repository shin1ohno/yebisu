//! The capture engine against the real herdr-core. The oracle is the program
//! itself: it numbers its lines and keeps a copy of its own.
//!
//! Set `YEBISU_HERDR_CORE_TEST_BINARY` to run these; without it they say so
//! and pass. Python 3 prints the lines.
#![cfg(not(target_os = "ios"))]

mod comparisons;
mod ends;
mod faults;
mod host;
mod interruptions;
mod losses;
mod measure;
mod oracle;
mod presence;
mod recorder;
mod steady;
mod tape;

/// Not a test: the recorder that others kill, stop and measure.
#[test]
fn a_recorder_of_its_own() {
    recorder::serve();
}

/// The oracle itself, on recordings that lie in known ways.
#[test]
fn the_oracle_sees_what_is_missing() {
    oracle::accuse();
}
