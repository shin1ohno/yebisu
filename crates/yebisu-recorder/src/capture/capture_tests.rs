use super::*;
use std::sync::atomic::AtomicU64;

#[test]
fn moments_never_step_back_when_the_clock_does() {
    let clock = Arc::new(AtomicU64::new(500));
    let mut options = Options::new(HostId([1; 16]));
    let hands = clock.clone();
    options.clock = Arc::new(move || Moment(hands.load(Ordering::Relaxed)));
    let shared = Shared::new(&options);
    assert_eq!(shared.now(), Moment(500));
    clock.store(200, Ordering::Relaxed);
    assert!(shared.now() >= Moment(500) && shared.wall() == Moment(200));
    let after = |at| shared.was_set_back_after(Moment(at));
    assert!(after(400) && after(500) && !after(500_000));
    clock.store(600_000, Ordering::Relaxed);
    assert_eq!(shared.now(), Moment(600_000));
}

#[test]
fn a_stopped_recorder_does_not_sleep() {
    let shared = Shared::new(&Options::new(HostId([1; 16])));
    shared.halt();
    let since = Instant::now();
    shared.sleep(Duration::from_secs(60));
    assert!(shared.stopping() && since.elapsed().as_secs() < 10);
}
