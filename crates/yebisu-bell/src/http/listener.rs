//! TLS connections with limits, so that a slow, silent or greedy client costs
//! only itself: a time limit for the handshake, for each request head, and for
//! a reply nobody reads; and a cap on connections in all and per address.
//!
//! Based on the pinned fork's listener (see PROVENANCE.tsv).

use super::Limits;
use crate::tls::Resolver;
use axum::{Router, extract::Request};
use hyper::{server::conn::http1, service::Service as _};
use hyper_util::{
    rt::{TokioIo, TokioTimer},
    service::TowerToHyperService,
};
use rustls::ServerConfig;
use std::{
    collections::HashMap,
    future::Future as _,
    io,
    net::{IpAddr, SocketAddr},
    pin::Pin,
    sync::{Arc, Mutex, PoisonError},
    task::{Context, Poll},
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncWrite, ReadBuf},
    net::{TcpListener, TcpSocket, TcpStream},
    task::JoinSet,
    time::Sleep,
};
use tokio_rustls::TlsAcceptor;

/// Header fields of one request, and bytes of its head.
const MAX_HEADERS: usize = 32;
const MAX_HEAD: usize = 16 * 1024;
/// Pause after the system refused a connection, for example without file
/// descriptors left; trying again at once would only burn time.
const ACCEPT_PAUSE: Duration = Duration::from_millis(100);

/// The client's address, attached to every request.
#[derive(Clone, Copy, Debug)]
pub struct Peer(pub IpAddr);

pub(super) fn bind(address: SocketAddr) -> io::Result<TcpListener> {
    let socket = if address.is_ipv4() {
        TcpSocket::new_v4()?
    } else {
        TcpSocket::new_v6()?
    };
    // A restart must not wait for the connections of the last run to time out.
    socket.set_reuseaddr(true)?;
    socket.bind(address)?;
    socket.listen(128)
}

pub(super) struct Front {
    pub(super) tcp: TcpListener,
    pub(super) config: Arc<ServerConfig>,
    pub(super) resolver: Arc<Resolver>,
    pub(super) router: Router,
    pub(super) limits: Limits,
}

impl Front {
    /// Serves until the task is aborted, which ends every connection too.
    pub(super) async fn run(self) {
        let slots = Slots::default();
        let mut connections = JoinSet::new();
        loop {
            let (tcp, peer) = tokio::select! {
                accepted = self.tcp.accept() => match accepted {
                    Ok(accepted) => accepted,
                    Err(_) => {
                        tokio::time::sleep(ACCEPT_PAUSE).await;
                        continue;
                    }
                },
                Some(_) = connections.join_next() => continue,
            };
            let ip = peer.ip().to_canonical();
            // Without a slot the connection is closed at once, so an honest
            // device goes on to its next address instead of waiting.
            let Some(slot) = slots.take(ip, &self.limits) else {
                continue;
            };
            let Ok(local) = tcp.local_addr() else {
                continue;
            };
            let _ = tcp.set_nodelay(true);
            let mut config = (*self.config).clone();
            config.cert_resolver = self.resolver.at(local.ip());
            connections.spawn(serve(
                TlsAcceptor::from(Arc::new(config)),
                tcp,
                Peer(ip),
                self.router.clone(),
                self.limits,
                slot,
            ));
        }
    }
}

async fn serve(
    acceptor: TlsAcceptor,
    tcp: TcpStream,
    peer: Peer,
    router: Router,
    limits: Limits,
    slot: Slot,
) {
    let handshake = tokio::time::timeout(limits.handshake, acceptor.accept(tcp)).await;
    let Ok(Ok(stream)) = handshake else { return };
    let stream = Impatient {
        stream,
        limit: limits.write,
        stalled: None,
    };
    let router = TowerToHyperService::new(router);
    let service = hyper::service::service_fn(move |mut request: Request<_>| {
        request.extensions_mut().insert(peer);
        router.call(request)
    });
    // An error here is the client's: it went away or broke the protocol.
    let _ = http1::Builder::new()
        .timer(TokioTimer::new())
        .header_read_timeout(limits.head)
        .max_headers(MAX_HEADERS)
        .max_buf_size(MAX_HEAD)
        .serve_connection(TokioIo::new(stream), service)
        .with_upgrades()
        .await;
    drop(slot);
}

/// Connections open now.
#[derive(Clone, Default)]
struct Slots(Arc<Mutex<HashMap<IpAddr, usize>>>);

struct Slot {
    slots: Slots,
    ip: IpAddr,
}

impl Slots {
    fn take(&self, ip: IpAddr, limits: &Limits) -> Option<Slot> {
        let mut open = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let all: usize = open.values().sum();
        let mine = open.get(&ip).copied().unwrap_or_default();
        if all >= limits.connections || mine >= limits.connections_per_address {
            return None;
        }
        open.insert(ip, mine + 1);
        Some(Slot {
            slots: self.clone(),
            ip,
        })
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        let mut open = self.slots.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(mine) = open.get_mut(&self.ip) {
            *mine = mine.saturating_sub(1);
            if *mine == 0 {
                open.remove(&self.ip);
            }
        }
    }
}

/// A stream that fails once a write has made no progress for `limit`.
struct Impatient<S> {
    stream: S,
    limit: Duration,
    stalled: Option<Pin<Box<Sleep>>>,
}

impl<S> Impatient<S> {
    fn progress<T>(
        &mut self,
        context: &mut Context<'_>,
        result: Poll<io::Result<T>>,
    ) -> Poll<io::Result<T>> {
        if result.is_ready() {
            self.stalled = None;
            return result;
        }
        let limit = self.limit;
        let timer = self
            .stalled
            .get_or_insert_with(|| Box::pin(tokio::time::sleep(limit)));
        match timer.as_mut().poll(context) {
            Poll::Ready(()) => Poll::Ready(Err(io::ErrorKind::TimedOut.into())),
            Poll::Pending => Poll::Pending,
        }
    }
}

impl<S: AsyncRead + Unpin> AsyncRead for Impatient<S> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_read(context, buffer)
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for Impatient<S> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: &[u8],
    ) -> Poll<io::Result<usize>> {
        let result = Pin::new(&mut self.stream).poll_write(context, buffer);
        self.progress(context, result)
    }

    fn poll_flush(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        let result = Pin::new(&mut self.stream).poll_flush(context);
        self.progress(context, result)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        let result = Pin::new(&mut self.stream).poll_shutdown(context);
        self.progress(context, result)
    }
}
