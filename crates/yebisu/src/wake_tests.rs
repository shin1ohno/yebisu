//! `Wake` alone, with a waker that counts and real threads.
use super::*;
use std::{
    sync::{atomic::AtomicUsize, mpsc},
    task,
    time::{Duration, Instant},
};

const PATIENCE: Duration = Duration::from_secs(10);

#[derive(Default)]
struct Count(AtomicUsize);

impl task::Wake for Count {
    fn wake(self: Arc<Self>) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

fn counted() -> (Arc<Count>, Waker) {
    let count = Arc::new(Count::default());
    let waker = Waker::from(count.clone());
    (count, waker)
}

fn wakes(count: &Count) -> usize {
    count.0.load(Ordering::SeqCst)
}

/// A new wake for this thread, for a producer the test starts next.
pub(crate) fn installed() -> Wake {
    let wake = Wake::default();
    install(wake.clone());
    wake
}

/// Waits until something raised `wake`; what it left must be there then.
#[track_caller]
pub(crate) fn wait_raised(wake: &Wake) {
    let deadline = Instant::now() + PATIENCE;
    while !wake.lower() {
        assert!(Instant::now() < deadline, "the producer never raised");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Whether the loop would run a pass if it looked now.
fn raised(wake: &Wake) -> bool {
    let (_, waker) = counted();
    wake.poll_raised(&mut Context::from_waker(&waker))
        .is_ready()
}

#[test]
fn any_number_of_raises_wake_the_loop_once() {
    let wake = Wake::default();
    let (count, waker) = counted();
    let mut cx = Context::from_waker(&waker);
    assert!(wake.poll_raised(&mut cx).is_pending());
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| (0..100).for_each(|_| wake.raise()));
        }
    });
    assert_eq!(wakes(&count), 1);
    assert!(wake.poll_raised(&mut cx).is_ready());
    assert!(wake.poll_raised(&mut cx).is_pending(), "one pass, not 400");
    // The next change wakes it again.
    wake.raise();
    assert_eq!(wakes(&count), 2);
}

#[test]
fn a_raise_before_the_loop_waits_is_found_when_it_does() {
    let wake = Wake::default();
    wake.raise();
    let (count, waker) = counted();
    let mut cx = Context::from_waker(&waker);
    assert!(wake.poll_raised(&mut cx).is_ready());
    assert_eq!(wakes(&count), 0, "nothing waited, so nothing was woken");
}

#[test]
fn a_raise_between_registering_and_looking_is_found() {
    let wake = Wake::default();
    let (count, waker) = counted();
    // `poll_raised`, with a raise between its two steps.
    wake.register(&waker);
    wake.raise();
    assert!(wake.lower(), "the look right after finds it");
    assert_eq!(wakes(&count), 1, "and the waker it took was woken");
}

#[test]
fn a_raise_during_a_pass_asks_for_another() {
    let wake = Wake::default();
    wake.raise();
    // The loop lowers it, then runs the pollers.
    assert!(wake.lower());
    wake.raise();
    assert!(raised(&wake));
    assert!(!raised(&wake));
}

/// A producer adds one, then raises; the loop parks until raised and reads.
/// Were a raise lost, the loop would stay parked short of the last number.
#[test]
fn no_change_is_missed_under_a_race() {
    struct Unpark(std::thread::Thread);
    impl task::Wake for Unpark {
        fn wake(self: Arc<Self>) {
            self.0.unpark();
        }
    }
    const CHANGES: usize = 20_000;
    let wake = Wake::default();
    let changes = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            for change in 0..CHANGES {
                changes.fetch_add(1, Ordering::Relaxed);
                wake.raise();
                if change % 64 == 0 {
                    std::thread::yield_now();
                }
            }
        });
        let waker = Waker::from(Arc::new(Unpark(std::thread::current())));
        let mut cx = Context::from_waker(&waker);
        let deadline = Instant::now() + PATIENCE;
        loop {
            if wake.poll_raised(&mut cx).is_ready() {
                if changes.load(Ordering::Relaxed) == CHANGES {
                    break;
                }
            } else {
                std::thread::park_timeout(PATIENCE);
                assert!(Instant::now() < deadline, "a raise was lost");
            }
        }
    });
}

#[test]
fn a_worker_raises_the_wake_of_the_thread_that_started_it() {
    let wake = Wake::default();
    install(wake.clone());
    let (go, wait) = mpsc::channel::<()>();
    let (said, heard) = mpsc::channel();
    // The worker starts one of its own, as the Herdr 2 session does.
    let worker = std::thread::spawn(inherit(move || {
        let inner = std::thread::spawn(inherit(raise));
        let _ = said.send(inner.join().is_ok());
        let _ = wait.recv();
    }));
    assert_eq!(heard.recv_timeout(PATIENCE), Ok(true));
    assert!(raised(&wake), "raised two threads away");
    assert!(!raised(&wake));
    drop(go);
    assert!(worker.join().is_ok());
    assert!(raised(&wake), "and again when it ended");
}

#[test]
fn a_worker_that_panics_still_raises_after_its_channel_closed() {
    let wake = Wake::default();
    install(wake.clone());
    let (send, receive) = mpsc::channel::<()>();
    let seen = {
        let (wake, waker) = (wake.clone(), counted().1);
        std::thread::spawn(move || {
            let deadline = Instant::now() + PATIENCE;
            while wake
                .poll_raised(&mut Context::from_waker(&waker))
                .is_pending()
            {
                assert!(Instant::now() < deadline, "never raised");
                std::thread::yield_now();
            }
            receive.try_recv()
        })
    };
    let worker = std::thread::spawn(inherit(move || {
        let _held = send;
        std::panic::resume_unwind(Box::new("the worker failed"));
    }));
    assert!(worker.join().is_err());
    assert!(matches!(
        seen.join(),
        Ok(Err(mpsc::TryRecvError::Disconnected))
    ));
}

#[test]
fn a_thread_without_a_wake_raises_nobody() {
    let wake = Wake::default();
    install(wake.clone());
    assert!(std::thread::spawn(raise).join().is_ok());
    assert!(!raised(&wake));
    raise();
    assert!(raised(&wake));
}
