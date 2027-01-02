//! The network between a satellite and its hub: it carries, stands still, or
//! breaks at a chosen moment.

use std::{
    net::SocketAddr,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};
use tokio::{
    io::{AsyncReadExt as _, AsyncWriteExt as _},
    net::{TcpListener, TcpStream, tcp},
    sync::watch,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Open,
    /// Every connection breaks, and no new one comes about.
    Cut,
    /// Nothing moves, and nobody is told. What was sent waits.
    Frozen,
}

struct Shared {
    mode: watch::Sender<Mode>,
    /// Pieces that still pass before the way breaks; [`usize::MAX`] for never.
    left: AtomicUsize,
    /// Of the last piece, only half gets through.
    halve: bool,
    pieces: AtomicUsize,
    /// Counts what the test ordered. A cut that was due under an older order
    /// must not undo a newer one.
    orders: Mutex<usize>,
}

pub struct Way {
    pub address: SocketAddr,
    shared: Arc<Shared>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Way {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Way {
    pub async fn to(target: SocketAddr) -> Self {
        Self::with(target, false).await
    }

    pub async fn with(target: SocketAddr, halve: bool) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let shared = Arc::new(Shared {
            mode: watch::Sender::new(Mode::Open),
            left: AtomicUsize::new(usize::MAX),
            halve,
            pieces: AtomicUsize::new(0),
            orders: Mutex::new(0),
        });
        let serving = shared.clone();
        let task = tokio::spawn(async move {
            loop {
                let (near, _) = listener.accept().await.unwrap();
                tokio::spawn(carry(near, target, serving.clone()));
            }
        });
        Self {
            address,
            shared,
            task,
        }
    }

    pub fn set(&self, mode: Mode) {
        let mut orders = self.shared.orders.lock().unwrap();
        *orders += 1;
        self.shared.left.store(usize::MAX, Ordering::SeqCst);
        self.shared.mode.send_replace(mode);
    }

    /// Breaks the way as soon as `pieces` more have passed, whoever sent them.
    pub fn cut_after(&self, pieces: usize) {
        self.shared.left.store(pieces, Ordering::SeqCst);
    }

    pub fn is_cut(&self) -> bool {
        *self.shared.mode.borrow() == Mode::Cut
    }

    /// How many pieces have passed so far.
    pub fn pieces(&self) -> usize {
        self.shared.pieces.load(Ordering::SeqCst)
    }
}

async fn carry(near: TcpStream, target: SocketAddr, shared: Arc<Shared>) {
    if *shared.mode.borrow() == Mode::Cut {
        return;
    }
    let Ok(far) = TcpStream::connect(target).await else {
        return;
    };
    near.set_nodelay(true).unwrap();
    far.set_nodelay(true).unwrap();
    // A cut is no polite goodbye.
    near.set_zero_linger().unwrap();
    far.set_zero_linger().unwrap();
    let (near_in, near_out) = near.into_split();
    let (far_in, far_out) = far.into_split();
    let mut mode = shared.mode.subscribe();
    tokio::select! {
        _ = mode.wait_for(|mode| *mode == Mode::Cut) => {}
        () = pump(near_in, far_out, &shared) => {}
        () = pump(far_in, near_out, &shared) => {}
    }
}

async fn pump(mut from: tcp::OwnedReadHalf, mut to: tcp::OwnedWriteHalf, shared: &Shared) {
    let mut mode = shared.mode.subscribe();
    let mut bytes = vec![0; 64 * 1024];
    loop {
        let Ok(count @ 1..) = from.read(&mut bytes).await else {
            return;
        };
        if mode.wait_for(|mode| *mode != Mode::Frozen).await.is_err() {
            return;
        }
        let order = *shared.orders.lock().unwrap();
        let left = shared
            .left
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |left| {
                Some(if left == usize::MAX {
                    left
                } else {
                    left.saturating_sub(1)
                })
            })
            .unwrap();
        let count = match left {
            0 if shared.halve => count / 2,
            0 => 0,
            _ => count,
        };
        if to.write_all(&bytes[..count]).await.is_err() {
            return;
        }
        shared.pieces.fetch_add(1, Ordering::SeqCst);
        if left == 0 {
            if shared.halve {
                // Let the half arrive before the reset overtakes it.
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
            let orders = shared.orders.lock().unwrap();
            if *orders == order {
                shared.mode.send_replace(Mode::Cut);
            }
            return;
        }
    }
}
