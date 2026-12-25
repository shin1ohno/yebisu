//! Who may have a connection. There are only so many places, and whoever can
//! reach the port can hold some without saying a word. So a connection counts as
//! a stranger's until its peer has proved who it is, and when all places are
//! taken a stranger's is taken away for the next one who knocks.

use super::Limits;
use std::{
    cmp::Reverse,
    collections::{BTreeMap, HashMap},
    future::Future as _,
    io::{self, IoSlice},
    net::{IpAddr, Ipv6Addr},
    pin::Pin,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    task::{Context, Poll},
};
use tokio::{
    io::{AsyncRead, AsyncWrite, ReadBuf},
    sync::oneshot,
};

#[derive(Clone, Default)]
pub(super) struct Places(Arc<Mutex<Taken>>);

#[derive(Default)]
struct Taken {
    next: u64,
    /// By age, the oldest first.
    by: BTreeMap<u64, Holder>,
}

struct Holder {
    ip: IpAddr,
    proved: bool,
    /// Dropped to end the connection.
    _keep: oneshot::Sender<()>,
}

/// The place of one connection, attached to every request that comes on it.
#[derive(Clone)]
pub struct Place {
    places: Places,
    number: u64,
}

impl Place {
    /// The peer has proved who it is. From now on its connection stays when the
    /// server is full. A route that keeps a connection for long, such as the one
    /// for linked hosts, must call this, or a crowd of strangers can end it.
    pub fn prove(&self) {
        if let Some(holder) = self.places.lock().by.get_mut(&self.number) {
            holder.proved = true;
        }
    }
}

impl std::fmt::Debug for Place {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Place")
            .field("number", &self.number)
            .finish_non_exhaustive()
    }
}

impl Places {
    fn lock(&self) -> MutexGuard<'_, Taken> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `None` when this address has its share, or everybody here is known.
    pub(super) fn take(&self, ip: IpAddr, limits: &Limits) -> Option<Seat> {
        let mut taken = self.lock();
        let mine = taken.by.values().filter(|holder| holder.ip == ip).count();
        if mine >= limits.connections_per_address {
            return None;
        }
        if taken.by.len() >= limits.connections {
            let stranger = taken.stranger()?;
            taken.by.remove(&stranger);
        }
        let number = taken.next;
        taken.next += 1;
        let (keep, over) = oneshot::channel();
        let holder = Holder {
            ip,
            proved: false,
            _keep: keep,
        };
        taken.by.insert(number, holder);
        let place = Place {
            places: self.clone(),
            number,
        };
        Some(Seat {
            place,
            over: Some(over),
        })
    }

    /// Ends every connection.
    pub(super) fn clear(&self) {
        self.lock().by.clear();
    }
}

impl Taken {
    /// Whose connection to end: the oldest one of the network that has the most.
    /// A phone that is just saying who it is has one or two, so it is not hit
    /// even when strangers come faster than it can speak.
    fn stranger(&self) -> Option<u64> {
        let mut networks: HashMap<IpAddr, (usize, u64)> = HashMap::new();
        for (number, holder) in &self.by {
            if !holder.proved {
                let (count, _oldest) = networks.entry(network(holder.ip)).or_insert((0, *number));
                *count += 1;
            }
        }
        networks
            .into_values()
            .max_by_key(|(count, oldest)| (*count, Reverse(*oldest)))
            .map(|(_, oldest)| oldest)
    }
}

/// One machine can use every address of its IPv6 /64, so they count as one here.
/// The share of an address and the request rates stay with the single address:
/// a neighbour in the same /64 must not be able to use up what the owner needs.
fn network(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V4(_) => ip,
        IpAddr::V6(ip) => Ipv6Addr::from_bits(ip.to_bits() & !u128::from(u64::MAX)).into(),
    }
}

/// A place somebody sits on. Dropping it frees the place.
pub(super) struct Seat {
    place: Place,
    /// Resolves when the place is taken away; `None` once it was.
    over: Option<oneshot::Receiver<()>>,
}

impl Seat {
    pub(super) fn place(&self) -> Place {
        self.place.clone()
    }

    /// Whether the place was taken away. With a context the task is woken when
    /// that happens. Only the reading side passes one: a split stream reads and
    /// writes in two tasks, and just one of them can be remembered.
    fn is_over(&mut self, context: Option<&mut Context<'_>>) -> bool {
        let over = match (&mut self.over, context) {
            (None, _) => true,
            (Some(over), Some(context)) => Pin::new(over).poll(context).is_ready(),
            (Some(over), None) => over.try_recv() != Err(oneshot::error::TryRecvError::Empty),
        };
        if over {
            self.over = None;
        }
        over
    }
}

impl Drop for Seat {
    fn drop(&mut self) {
        let mut taken = self.place.places.lock();
        taken.by.remove(&self.place.number);
    }
}

/// A socket on its place. The two belong together for as long as the socket is
/// open, also after an upgrade, when HTTP has long let go of it.
pub(super) struct Seated<S> {
    stream: S,
    seat: Seat,
}

impl<S> Seated<S> {
    pub(super) fn new(stream: S, seat: Seat) -> Self {
        Self { stream, seat }
    }

    fn check(&mut self, context: Option<&mut Context<'_>>) -> io::Result<()> {
        if self.seat.is_over(context) {
            return Err(io::ErrorKind::ConnectionAborted.into());
        }
        Ok(())
    }
}

impl<S: AsyncRead + Unpin> AsyncRead for Seated<S> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        self.check(Some(context))?;
        Pin::new(&mut self.stream).poll_read(context, buffer)
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for Seated<S> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: &[u8],
    ) -> Poll<io::Result<usize>> {
        self.check(None)?;
        Pin::new(&mut self.stream).poll_write(context, buffer)
    }

    fn poll_write_vectored(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffers: &[IoSlice<'_>],
    ) -> Poll<io::Result<usize>> {
        self.check(None)?;
        Pin::new(&mut self.stream).poll_write_vectored(context, buffers)
    }

    fn is_write_vectored(&self) -> bool {
        self.stream.is_write_vectored()
    }

    fn poll_flush(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(context)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(context)
    }
}

#[cfg(test)]
mod tests;
