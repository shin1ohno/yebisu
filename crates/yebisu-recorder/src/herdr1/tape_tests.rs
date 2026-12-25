use super::*;
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

struct Deaf;
impl Sink for Deaf {
    fn known(&mut self, _: TerminalUid) -> crate::Result<Option<Known>> {
        Ok(None)
    }
    fn append(&mut self, _: TerminalUid, _: Moment, _: Event) -> crate::Result<()> {
        Err(crate::Error::Protocol("test"))
    }
    fn ended(&mut self, _: TerminalUid) -> crate::Result<()> {
        Ok(())
    }
}

#[test]
fn moments_never_step_back_and_a_step_is_counted_once() {
    let wall = Arc::new(AtomicU64::new(100_000));
    let clock = Arc::clone(&wall);
    let tape = Tape::new(
        Box::new(Deaf),
        Arc::new(move || Moment(clock.load(Ordering::Relaxed))),
    );
    assert_eq!(tape.now(), Moment(100_000));
    // The clock is corrected a little: nothing to tell.
    wall.store(99_500, Ordering::Relaxed);
    assert_eq!((tape.now(), tape.steps().0), (Moment(100_000), 0));
    wall.store(40_000, Ordering::Relaxed);
    assert_eq!(
        (tape.now(), tape.steps()),
        (Moment(100_000), (1, Moment(40_000)))
    );
    wall.store(41_000, Ordering::Relaxed);
    assert_eq!((tape.now(), tape.steps().0), (Moment(100_000), 1));
    wall.store(100_100, Ordering::Relaxed);
    assert_eq!(tape.now(), Moment(100_100));
    wall.store(20_000, Ordering::Relaxed);
    assert_eq!(
        (tape.now(), tape.steps()),
        (Moment(100_100), (2, Moment(20_000)))
    );
}

#[test]
fn a_refused_event_is_counted() {
    let mut tape = Tape::new(Box::new(Deaf), Arc::new(|| Moment(1)));
    assert!(!tape.write(TerminalUid([0; 16]), Moment(1), Event::Paused));
    assert_eq!(tape.counts(), (0, 1));
}
