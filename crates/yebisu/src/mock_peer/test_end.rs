//! Test builds only: a private peer (mock_peer.rs, core_mock.rs) ends when
//! the test that started it ends.
//!
//! gpui-pre's test teardown calls `App::quit` (gpui-pre-macros test.rs), which
//! the test platform ignores, so `TestAppContext::quit` never frees the
//! `VisualTestContext` that `add_window_view` leaks. The app, and the client in
//! a window's view, outlive the test, and so do the peer and client threads: a
//! Herdr 1 peer until its 300 s read timeout, a Herdr 2 peer for good. A
//! 226 s `cargo test` on the 3-CPU macOS runner reached 2047 threads, and
//! macOS refuses a task's 2048th thread (kern.num_taskthreads), so the late
//! tests failed to start a peer with "os error 35" (PR #324).
//!
//! libtest runs each test on its own thread, named after the test, and that
//! thread's locals are dropped when the test ends. Each peer started on such a
//! thread is shut down then, which ends the peer thread and, at end of file,
//! the client's threads. The copy of the peer's socket kept for that is
//! released as soon as the peer thread ends, so a peer that hangs up during
//! the test still closes its socket at once.
use std::{
    cell::RefCell,
    net::Shutdown,
    os::unix::net::UnixStream,
    sync::{Arc, Mutex},
};

/// A copy of a peer's end of the socket, while the peer thread runs.
type Socket = Arc<Mutex<Option<UnixStream>>>;

/// The peers the current test thread started, shut down when it ends.
struct Started(RefCell<Vec<Socket>>);

impl Started {
    fn shut_down(&self) {
        for socket in self.0.borrow_mut().drain(..) {
            if let Ok(mut socket) = socket.lock()
                && let Some(peer) = socket.take()
            {
                let _ = peer.shutdown(Shutdown::Both);
            }
        }
    }
}

impl Drop for Started {
    fn drop(&mut self) {
        self.shut_down();
    }
}

thread_local! {
    static STARTED: Started = const { Started(RefCell::new(Vec::new())) };
}

/// Held by the peer thread: dropping it (the thread ending) releases the copy
/// of the socket, so the socket closes when the peer's own end is dropped.
pub(crate) struct Peer(Option<Socket>);

impl Drop for Peer {
    fn drop(&mut self) {
        if let Some(socket) = &self.0
            && let Ok(mut socket) = socket.lock()
        {
            drop(socket.take());
        }
    }
}

/// The host of the peer this test started last goes away: its end of the link
/// closes, which the client reads as it reads a lost host.
pub(crate) fn hang_up_newest() {
    STARTED.with(|started| {
        let started = started.0.borrow();
        let socket = started.last().and_then(|socket| socket.lock().ok());
        let ended = socket.and_then(|socket| socket.as_ref()?.shutdown(Shutdown::Both).ok());
        assert!(ended.is_some(), "no peer of this test runs");
    });
}

/// Shuts PEER (the peer's end of the socket) down when the current thread
/// ends, if it is a libtest test thread (named after a test path) and the peer
/// thread still runs; a peer started on any other thread ends as before. The
/// peer thread holds the returned guard.
pub(crate) fn close_at_test_end(peer: &UnixStream) -> Peer {
    let test = std::thread::current()
        .name()
        .is_some_and(|name| name.contains("::"));
    if !test {
        return Peer(None);
    }
    let Ok(copy) = peer.try_clone() else {
        return Peer(None);
    };
    let socket: Socket = Arc::new(Mutex::new(Some(copy)));
    let registered = STARTED.try_with(|started| started.0.borrow_mut().push(socket.clone()));
    Peer(registered.is_ok().then_some(socket))
}

/// Shuts down every peer this test started, now: each host is gone, as when
/// the iPad loses its network, and each client sees its transport end.
pub(crate) fn hang_up() {
    let _ = STARTED.try_with(Started::shut_down);
}
