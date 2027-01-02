//! Lifetimes on a host that sleeps, and whose wall clock is set.

use super::super::age::Age;
use super::*;

struct Two {
    wall_ms: AtomicU64,
    mono_ms: AtomicU64,
}

impl Clock for Two {
    fn wall_ms(&self) -> u64 {
        self.wall_ms.load(Ordering::SeqCst)
    }

    fn mono_ms(&self) -> u64 {
        self.mono_ms.load(Ordering::SeqCst)
    }
}

impl Two {
    fn pass(&self, wall_ms: u64, mono_ms: u64) {
        self.wall_ms.fetch_add(wall_ms, Ordering::SeqCst);
        self.mono_ms.fetch_add(mono_ms, Ordering::SeqCst);
    }
}

fn two() -> Two {
    Two {
        wall_ms: AtomicU64::new(T0),
        mono_ms: AtomicU64::new(500),
    }
}

#[test]
fn sleep_counts_and_a_clock_set_back_does_not() {
    let clock = two();
    let mut age = Age::new(&clock);
    assert_eq!(age.now(&clock), 0);
    clock.pass(1_000, 1_000);
    assert_eq!(age.now(&clock), 1_000);
    // Asleep for an hour, awake for a second of it.
    clock.pass(3_600_000, 1_000);
    assert_eq!(age.now(&clock), 3_601_000);
    // Set back by a day: only the time that really passed counts.
    clock.wall_ms.fetch_sub(86_400_000, Ordering::SeqCst);
    clock.pass(0, 2_000);
    assert_eq!(age.now(&clock), 3_603_000);
    clock.pass(5_000, 5_000);
    assert_eq!(age.now(&clock), 3_608_000);
}

/// The two clocks are rounded and corrected on their own. Asking often must not
/// turn that into time.
#[test]
fn small_differences_do_not_add_up() {
    let clock = two();
    let mut age = Age::new(&clock);
    for _ in 0..10_000 {
        clock.pass(1, 0);
        age.now(&clock);
        clock.pass(0, 1);
        age.now(&clock);
    }
    assert_eq!(age.now(&clock), 10_000);
}

/// A code that was shown before the lid was closed is dead when it opens.
#[test]
fn a_pairing_code_does_not_wait_for_the_morning() {
    let clock = Arc::new(two());
    let (_sender, roster) = watch::channel(Arc::default());
    let auth = Auth::new(HUB, roster, clock.clone(), Limits::default());
    let token = auth.open_pairing().unwrap();
    clock.pass(8 * 3_600_000, 1_000);
    let claimed = auth.claim(client(1), &token, claimant(1));
    assert!(matches!(
        claimed,
        Err(crate::Error::Auth(Error::ExpiredToken))
    ));
}
