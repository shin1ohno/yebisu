//! Receipts: one request at a time, right behind the keys it counts, none
//! while nothing is typed, and none that proves more than it asked.
use super::super::fake_core::{self, FakeCore, NEVER, SOON, request};
use super::{ReceiptPlan, Receipts};
use crate::{core::Backend, live::Live};
use sheprd_core_client::{Method, frame::Kind, wire::Attach};
use std::{
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};

struct Bench {
    backend: Backend,
    core: FakeCore,
    inbox: Arc<Mutex<Live>>,
    receipts: Receipts,
}

fn bench() -> Bench {
    let (backend, core) = FakeCore::start(NEVER);
    core.silence(Method::TerminalGet);
    let inbox = Arc::new(Mutex::new(Live::default()));
    let receipts = Receipts::start(ReceiptPlan::Ask, &backend, &inbox);
    Bench {
        backend,
        core,
        inbox,
        receipts,
    }
}

impl Bench {
    fn published(&self) -> (u64, bool) {
        let mut live = self.inbox.lock().unwrap_or_else(PoisonError::into_inner);
        (live.received, std::mem::take(&mut live.dirty))
    }

    #[track_caller]
    fn wait(&self, received: u64) {
        let deadline = Instant::now() + SOON;
        while self.published().0 != received {
            assert!(Instant::now() < deadline, "{:?}", self.published());
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(self.receipts.received(), received);
    }

    /// No request comes for a while.
    #[track_caller]
    fn quiet(&self) {
        std::thread::sleep(Duration::from_millis(60));
        for seen in self.core.seen.try_iter() {
            let frame = seen.unwrap_or_else(|| panic!("hung up")).1;
            assert_eq!(request(&frame), None, "asked");
        }
    }
}

#[test]
fn one_request_at_a_time_counts_the_keys_before_it() {
    let bench = bench();
    bench.quiet();
    bench.receipts.sent(0, "t1");
    bench.quiet();
    bench.receipts.sent(1, "t1");
    let first = bench.core.request(Method::TerminalGet);
    assert_eq!(first["params"]["terminal"], "t1");
    bench.receipts.sent(2, "t1");
    bench.receipts.sent(5, "t2");
    bench.quiet();
    assert_eq!(bench.published(), (0, false), "nothing was proven yet");
    bench.core.answer(&first, fake_core::terminal("t1"));
    bench.wait(1);
    // The keys meanwhile share the next one.
    let second = bench.core.request(Method::TerminalGet);
    assert_eq!(second["params"]["terminal"], "t2");
    // The terminal ended under the key: the core read it all the same.
    bench.core.refuse(&second, "not_found");
    bench.wait(5);
    bench.receipts.sent(5, "t2");
    bench.quiet();
}

#[test]
fn a_failed_request_proves_nothing() {
    let bench = bench();
    bench.receipts.sent(3, "t1");
    let _ = bench.core.request(Method::TerminalGet);
    bench.backend.disconnect();
    bench.core.ended();
    bench.receipts.sent(4, "t1");
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(bench.published(), (0, false));
}

/// The network stalls for longer than a request waits, and no key follows:
/// the question is asked again, or the key would look unanswered for good.
#[test]
fn a_request_without_an_answer_in_time_is_repeated() {
    let bench = bench();
    bench.receipts.sent(1, "t1");
    let first = bench.core.request(Method::TerminalGet);
    // The client gives a request 10 s.
    std::thread::sleep(Duration::from_millis(10_200));
    bench.core.answer(&first, fake_core::terminal("t1"));
    let second = bench.core.request(Method::TerminalGet);
    assert_eq!(bench.published(), (0, false), "a late answer is dropped");
    bench.core.answer(&second, fake_core::terminal("t1"));
    bench.wait(1);
    bench.quiet();
}

#[test]
fn a_core_without_the_method_and_a_test_that_did_not_ask_get_none() {
    let methods = Method::ALL.iter().copied();
    let methods = methods
        .filter(|m| *m != Method::TerminalGet)
        .collect::<Vec<_>>();
    let (client, core) = FakeCore::offering(&methods);
    let old = Backend::over(client).unwrap_or_else(|e| panic!("{e}"));
    let (new, other) = FakeCore::start(NEVER);
    for (plan, backend, core) in [
        (ReceiptPlan::Ask, old, core),
        (ReceiptPlan::default(), new, other),
    ] {
        let receipts = Receipts::start(plan, &backend, &Arc::default());
        receipts.sent(1, "t1");
        std::thread::sleep(Duration::from_millis(60));
        assert!(core.seen.try_iter().next().is_none());
        assert_eq!(receipts.received(), 0);
    }
}

/// Keys queued as fast as they go, with requests between them wherever they
/// fall: the core, answering by hand, had read every key a receipt counts.
#[test]
fn a_request_never_overtakes_a_key_it_counts() {
    const KEYS: u64 = 3000;
    let bench = bench();
    let attach = Attach {
        cols: 80,
        rows: 24,
        terminal: "t1",
        ..Attach::default()
    };
    let attachment = bench.backend.open(&attach);
    let attachment = attachment.unwrap_or_else(|e| panic!("{e}"));
    let (core, receipts) = (&bench.core, &bench.receipts);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            for key in 1..=KEYS {
                // The client's queue holds 1024 frames.
                while attachment.write(b"k").is_err() {
                    std::thread::yield_now();
                }
                receipts.sent(key, "t1");
                if key % 7 == 0 {
                    std::thread::sleep(Duration::from_micros(key % 300));
                }
            }
        });
        let (mut read, mut requests) = (0, 0);
        while receipts.received() < KEYS {
            let (_, frame) = core.next();
            let Some(asked) = request(&frame) else {
                read += u64::from(frame.kind == Kind::Data);
                continue;
            };
            if asked["method"] != "terminal.get" {
                continue;
            }
            requests += 1;
            let before = receipts.received();
            core.answer(&asked, fake_core::terminal("t1"));
            let started = Instant::now();
            while receipts.received() == before {
                assert!(started.elapsed() < SOON, "no receipt");
                std::thread::yield_now();
            }
            let counted = receipts.received();
            assert!(counted <= read, "{counted} counted, {read} read");
        }
        assert!(requests > 1, "one request for everything");
    });
}
