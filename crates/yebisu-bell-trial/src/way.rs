//! The network between the linked host and its hub, as a small forwarder that a
//! schedule can cut or freeze. A frozen way keeps every connection and holds the
//! bytes back, which is what a sleeping host or a dead radio link does: what was
//! held arrives late, all at once.

use std::net::{Ipv4Addr, SocketAddr};

use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;
use tokio::task::{JoinHandle, JoinSet};

use crate::{Error, Result};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Passage {
    Open,
    /// Connections end, and new ones end at once.
    Cut,
    Frozen,
}

pub struct Way {
    pub address: SocketAddr,
    passage: watch::Sender<Passage>,
    task: JoinHandle<()>,
}

impl Way {
    pub async fn to(target: SocketAddr) -> Result<Self> {
        let failed = |source| Error::Io {
            action: "listen between the two hosts",
            source,
        };
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await;
        let listener = listener.map_err(failed)?;
        let address = listener.local_addr().map_err(failed)?;
        let (passage, seen) = watch::channel(Passage::Open);
        let task = tokio::spawn(async move {
            let mut running = JoinSet::new();
            loop {
                let Ok((from, _)) = listener.accept().await else {
                    return;
                };
                while running.try_join_next().is_some() {}
                running.spawn(forward(from, target, seen.clone()));
            }
        });
        Ok(Self {
            address,
            passage,
            task,
        })
    }

    pub fn set(&self, passage: Passage) {
        self.passage.send_replace(passage);
    }

    pub fn is_open(&self) -> bool {
        *self.passage.borrow() == Passage::Open
    }
}

impl Drop for Way {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn forward(from: TcpStream, target: SocketAddr, mut seen: watch::Receiver<Passage>) {
    if !opened(&mut seen).await {
        return;
    }
    let Ok(to) = TcpStream::connect(target).await else {
        return;
    };
    let ((from_read, from_write), (to_read, to_write)) = (from.into_split(), to.into_split());
    // The end of one direction ends both.
    tokio::select! {
        () = copy(from_read, to_write, seen.clone()) => {}
        () = copy(to_read, from_write, seen.clone()) => {}
        _ = seen.wait_for(|passage| *passage == Passage::Cut) => {}
    }
}

/// Waits while the way is frozen. False when it is cut.
async fn opened(seen: &mut watch::Receiver<Passage>) -> bool {
    let passage = seen.wait_for(|passage| *passage != Passage::Frozen).await;
    passage.is_ok_and(|passage| *passage == Passage::Open)
}

async fn copy(mut from: OwnedReadHalf, mut to: OwnedWriteHalf, mut seen: watch::Receiver<Passage>) {
    let mut buffer = vec![0; 16 * 1024];
    while let Ok(count @ 1..) = from.read(&mut buffer).await {
        if !opened(&mut seen).await || to.write_all(&buffer[..count]).await.is_err() {
            return;
        }
    }
}
