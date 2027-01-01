//! The satellite's way to its hub: an address that answers, the pinned
//! certificate, the upgrade, and the proof of who this host is.

use super::{
    Error, GREETING, Result,
    code::SECRET,
    frames::{MAX_FROM_HUB, MAX_FROM_SATELLITE, Reading, Writing},
    mdns, pinned,
    transit::Transit,
    wire::{Hello, Known, PATH, PROTOCOL, Proof, Sent, VERSION, Verdict},
};
use crate::{
    apns::race,
    auth::{Age, decode, encode},
    clock::Clock,
    config::Identity,
};
use rustls::pki_types::ServerName;
use std::{
    io,
    net::{IpAddr, SocketAddr},
    sync::Arc,
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt as _, AsyncWriteExt as _, ReadHalf, WriteHalf},
    net::{TcpStream, lookup_host},
    time::timeout,
};
use tokio_rustls::{TlsConnector, client::TlsStream};
use yebisu_bell_core::{id::HostId, session::link_bytes};

/// One address, from the first packet to the upgrade.
const ATTEMPT: Duration = Duration::from_secs(4);
/// The head start of a better address.
const STAGGER: Duration = Duration::from_millis(250);
/// For the names among the addresses, which are few and only local.
const LOOK_UP: Duration = Duration::from_secs(1);
/// The head of an HTTP response. Ours has four short lines.
const MAX_HEAD: usize = 4 * 1024;

pub(super) type FromHubEnd = Reading<ReadHalf<TlsStream<TcpStream>>>;
pub(super) type ToHubEnd = Writing<WriteHalf<TlsStream<TcpStream>>>;

/// Whom to reach, and how to know that it is the right one.
pub(super) struct Target<'a> {
    pub(super) addresses: &'a [String],
    pub(super) fingerprint: [u8; 32],
    /// `None` while joining: then it is whoever holds the pinned authority.
    pub(super) hub: Option<HostId>,
}

/// Who calls.
pub(super) struct Caller<'a> {
    pub(super) identity: &'a Identity,
    pub(super) name: &'a str,
    pub(super) join: Option<&'a [u8; SECRET]>,
}

/// An open link, after the greeting.
pub(super) struct Line {
    pub(super) hub: HostId,
    pub(super) known: Known,
    pub(super) reading: FromHubEnd,
    pub(super) writing: ToHubEnd,
    pub(super) transit: Transit,
}

/// Host and port of `https://HOST:PORT`.
pub(crate) fn target(url: &str) -> Option<(&str, u16)> {
    let (host, port) = url.strip_prefix("https://")?.rsplit_once(':')?;
    let host = host
        .strip_prefix('[')
        .and_then(|host| host.strip_suffix(']'))
        .unwrap_or(host);
    let plain = !host.is_empty()
        && host.len() <= 255
        && host
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b".:-".contains(&byte));
    let port = port.parse().ok().filter(|port| *port != 0)?;
    plain.then_some((host, port))
}

pub(super) async fn dial(
    to: &Target<'_>,
    caller: &Caller<'_>,
    clock: &dyn Clock,
    age: &mut Age,
) -> Result<Line> {
    let (stream, rest) = reach(to).await?;
    let (reading, writing) = tokio::io::split(stream);
    let mut reading = Reading::new(reading, rest, MAX_FROM_HUB);
    let mut writing = Writing::new(writing, MAX_FROM_SATELLITE);
    let greet = async {
        let hello: Hello = reading.next().await?;
        if hello.v != VERSION {
            return Err(Error::Refused(super::Why::OtherVersion));
        }
        if to.hub.is_some_and(|hub| hub != hello.hub) {
            return Err(Error::Protocol("this is another hub"));
        }
        let nonce = decode(&hello.nonce).ok_or(Error::Protocol("the greeting is odd"))?;
        let host = caller.identity.host();
        let signed = link_bytes(&hello.hub, &host, &nonce);
        let proof = Proof {
            v: VERSION,
            host,
            identity: caller.identity.public().clone(),
            signature: caller.identity.sign(&signed),
            name: caller.name.to_owned(),
            join: caller.join.map(|token| encode(token)),
        };
        let asked_ms = age.now(clock);
        writing.send(&proof).await?;
        let verdict: Sent<Verdict> = reading.next().await?;
        let now_ms = age.now(clock);
        // The welcome answers a question that was just asked, so it is no older
        // than that. Every later message is compared with it.
        if now_ms.saturating_sub(asked_ms) > crate::origin::task::millis(GREETING) {
            return Err(Error::Gone);
        }
        let mut transit = Transit::default();
        transit.check(verdict.at, now_ms)?;
        match verdict.say {
            Verdict::Welcome(known) => Ok((hello.hub, *known, transit)),
            Verdict::Refused(why) => Err(Error::Refused(why)),
        }
    };
    let greeted = timeout(GREETING, greet).await;
    let (hub, known, transit) = greeted.map_err(|_| Error::Unreachable)??;
    Ok(Line {
        hub,
        known,
        reading,
        writing,
        transit,
    })
}

/// The first address behind which the pinned hub answers.
async fn reach(to: &Target<'_>) -> Result<(TlsStream<TcpStream>, Vec<u8>)> {
    let tls = pinned::client(to.fingerprint).map_err(|_| Error::Unreachable)?;
    let connector = TlsConnector::from(Arc::new(tls));
    let targets = to.addresses.iter().filter_map(|url| target(url)).collect();
    let attempt = |address| {
        let connector = connector.clone();
        async move {
            let attempt = timeout(ATTEMPT, open(connector, address));
            attempt.await.map_err(|_| io::ErrorKind::TimedOut)?
        }
    };
    let system = |name| async move {
        let found = timeout(LOOK_UP, lookup_host((name, 0))).await;
        let found = found.ok().and_then(io::Result::ok).into_iter().flatten();
        found.map(|address| address.ip()).collect()
    };
    let network = |name| mdns::look_up(name, mdns::GROUP);
    let found = first(targets, system, network, attempt).await;
    found.ok_or(Error::Unreachable)
}

/// Names are tried only when no number leads to the hub, because looking one up
/// can take longer than all of it. What the system says of a name can come from
/// anybody, such as a name server that answers for names it does not know. So a
/// local name is asked for in the network as well when that did not help.
async fn first<'a, T, Dialing, Asking, Searching>(
    targets: Vec<(&'a str, u16)>,
    system: impl Fn(&'a str) -> Asking,
    network: impl Fn(&'a str) -> Searching,
    attempt: impl Fn(SocketAddr) -> Dialing,
) -> Option<T>
where
    T: Send + 'static,
    Dialing: Future<Output = io::Result<T>> + Send + 'static,
    Asking: Future<Output = Vec<IpAddr>>,
    Searching: Future<Output = Vec<IpAddr>>,
{
    let (mut numbers, mut names) = (Vec::new(), Vec::new());
    for (host, port) in targets {
        match host.parse() {
            Ok(ip) => numbers.push(SocketAddr::new(ip, port)),
            Err(_) => names.push((host, port)),
        }
    }
    if let Some(open) = race(numbers, STAGGER, &attempt).await {
        return Some(open);
    }
    let mut said = Vec::new();
    for (name, port) in &names {
        let found = system(name).await.into_iter();
        said.extend(found.map(|ip| SocketAddr::new(ip, *port)));
    }
    if let Some(open) = race(said.clone(), STAGGER, &attempt).await {
        return Some(open);
    }
    names.retain(|(name, _)| name.to_ascii_lowercase().ends_with(".local"));
    let mut heard = Vec::new();
    for (name, port) in &names {
        let found = network(name).await.into_iter();
        let found = found.map(|ip| SocketAddr::new(ip, *port));
        heard.extend(found.filter(|address| !said.contains(address)));
    }
    race(heard, STAGGER, &attempt).await
}

async fn open(
    connector: TlsConnector,
    address: SocketAddr,
) -> io::Result<(TlsStream<TcpStream>, Vec<u8>)> {
    let tcp = TcpStream::connect(address).await?;
    tcp.set_nodelay(true)?;
    // The certificate names every address of the hub.
    let name = ServerName::IpAddress(address.ip().into());
    let mut stream = connector.connect(name, tcp).await?;
    let request = format!(
        "GET {PATH} HTTP/1.1\r\nHost: {address}\r\nConnection: Upgrade\r\nUpgrade: {PROTOCOL}\r\n\r\n"
    );
    stream.write_all(request.as_bytes()).await?;
    stream.flush().await?;
    let mut head = Vec::with_capacity(1_024);
    let end = loop {
        if let Some(at) = head.windows(4).position(|end| end == b"\r\n\r\n") {
            break at + 4;
        }
        if head.len() >= MAX_HEAD || stream.read_buf(&mut head).await? == 0 {
            return Err(io::ErrorKind::InvalidData.into());
        }
    };
    if !head.starts_with(b"HTTP/1.1 101 ") {
        return Err(io::ErrorKind::ConnectionRefused.into());
    }
    // The hub may have spoken already.
    let rest = head.split_off(end);
    Ok((stream, rest))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests;
