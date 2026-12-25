//! Whether this device has a way out, and which one: a view whose redials are
//! used up (`core_redial.rs`) is dialed again when the network comes back or
//! changes, so an outage longer than the redial schedule heals by itself.
//!
//! The path is the address the system would send from. Connecting a UDP
//! socket only looks up the route: nothing is sent and no host is asked. The
//! lookup runs on a thread of its own, and only its latest answer is kept.
use std::{
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, UdpSocket},
    sync::{Arc, Mutex, PoisonError, Weak},
    time::Duration,
};

/// How often the path is looked up.
const PERIOD: Duration = Duration::from_secs(3);

/// Addresses no one is reached at: reserved for documentation (RFC 5737,
/// RFC 3849), so they take the default route.
const OUTSIDE: [IpAddr; 2] = [
    IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1)),
    IpAddr::V6(Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 1)),
];
/// In the shared address space (RFC 6598) a tailnet routes: a VPN that comes
/// up changes this one while the default route stays.
const TAILNET: IpAddr = IpAddr::V4(Ipv4Addr::new(100, 100, 100, 100));

/// The address each route starts at; `None` where there is no route.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct NetworkPath {
    pub(crate) v4: Option<IpAddr>,
    pub(crate) v6: Option<IpAddr>,
    pub(crate) tailnet: Option<IpAddr>,
}

impl NetworkPath {
    fn now() -> Self {
        let [v4, v6] = OUTSIDE.map(source);
        Self {
            v4,
            v6: v6.map(network),
            tailnet: source(TAILNET),
        }
    }

    fn usable(&self) -> bool {
        *self != Self::default()
    }

    /// Whether dials that failed on `before` are worth another try on this.
    pub(crate) fn is_new_way_out(&self, before: &Self) -> bool {
        self.usable() && self != before
    }
}

/// The local address packets to `to` would leave from.
fn source(to: IpAddr) -> Option<IpAddr> {
    let any: IpAddr = match to {
        IpAddr::V4(_) => Ipv4Addr::UNSPECIFIED.into(),
        IpAddr::V6(_) => Ipv6Addr::UNSPECIFIED.into(),
    };
    let socket = UdpSocket::bind(SocketAddr::new(any, 0)).ok()?;
    socket.connect(SocketAddr::new(to, 9)).ok()?;
    let from = socket.local_addr().ok()?.ip();
    (!from.is_unspecified() && !from.is_loopback()).then_some(from)
}

/// An IPv6 address without its host half, which the system renews.
fn network(address: IpAddr) -> IpAddr {
    match address {
        IpAddr::V6(v6) => Ipv6Addr::from_bits(v6.to_bits() >> 64 << 64).into(),
        v4 => v4,
    }
}

type Latest = Mutex<Option<NetworkPath>>;

/// The running lookup; its thread ends once this is dropped.
#[derive(Default)]
pub(crate) struct PathWatch {
    latest: Arc<Latest>,
    seen: Option<NetworkPath>,
    started: bool,
}

impl PathWatch {
    /// Starts the lookups once; host tests report paths themselves.
    pub(crate) fn start(&mut self) {
        if self.started || cfg!(test) {
            return;
        }
        self.started = true;
        self.watch(NetworkPath::now, PERIOD);
    }

    fn watch(&self, look: fn() -> NetworkPath, period: Duration) {
        let latest = Arc::downgrade(&self.latest);
        let spawned = std::thread::Builder::new()
            .name("yebisu-network-path".into())
            .spawn(move || {
                while store(&latest, look) {
                    std::thread::sleep(period);
                }
            });
        if let Err(error) = spawned {
            tracing::warn!(%error, "network path thread");
        }
    }

    /// Whether the path became usable, or another one, since the last call.
    pub(crate) fn take_new_way_out(&mut self) -> bool {
        let latest = *self.latest.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(next) = latest else {
            return false;
        };
        self.seen
            .replace(next)
            .is_some_and(|before| next.is_new_way_out(&before))
    }

    #[cfg(test)]
    pub(crate) fn report(&self, path: NetworkPath) {
        *self.latest.lock().unwrap_or_else(PoisonError::into_inner) = Some(path);
    }
}

/// Looks the path up and keeps it; false once nobody reads it.
fn store(latest: &Weak<Latest>, look: fn() -> NetworkPath) -> bool {
    if latest.strong_count() == 0 {
        return false;
    }
    let path = look();
    let Some(latest) = latest.upgrade() else {
        return false;
    };
    *latest.lock().unwrap_or_else(PoisonError::into_inner) = Some(path);
    true
}

#[cfg(test)]
#[path = "network_path_tests.rs"]
mod tests;
