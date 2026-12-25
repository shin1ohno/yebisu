//! One question to the local network: who is `NAME.local`? The system answers
//! that on macOS and on most desktops, but not for the released Linux program,
//! whose C library knows no such names. A hub without a tailnet keeps nothing
//! but this name when its router gives it another address.
//!
//! Anybody in the network can answer. The certificate behind the address says
//! whether it is the hub.

use std::{
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    time::Duration,
};
use tokio::{net::UdpSocket, time::timeout};

/// The group that every responder listens to (RFC 6762).
pub(super) const GROUP: SocketAddr =
    SocketAddr::new(IpAddr::V4(Ipv4Addr::new(224, 0, 0, 251)), 5353);
/// A wireless network loses such packets now and then, so it is asked twice.
const TRIES: u32 = 2;
const PATIENCE: Duration = Duration::from_millis(500);
/// The longest packet a responder may send.
const MAX_PACKET: usize = 9_000;
const MAX_ANSWERS: usize = 8;

const IPV4: u16 = 1;
const IPV6: u16 = 28;
/// The Internet, with the wish for a reply to this socket alone.
const CLASS: u16 = 0x8001;

/// The addresses of `name`, which ends in `.local`; none when nobody says.
pub(super) async fn look_up(name: &str, group: SocketAddr) -> Vec<IpAddr> {
    let Some(question) = question(name) else {
        return Vec::new();
    };
    let Ok(socket) = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).await else {
        return Vec::new();
    };
    let mut packet = vec![0; MAX_PACKET];
    for _ in 0..TRIES {
        if socket.send_to(&question, group).await.is_err() {
            return Vec::new();
        }
        let heard = timeout(PATIENCE, async {
            loop {
                let Ok((length, _)) = socket.recv_from(&mut packet).await else {
                    return Vec::new();
                };
                let found = answers(&packet[..length], name).unwrap_or_default();
                if !found.is_empty() {
                    return found;
                }
            }
        });
        if let Ok(found) = heard.await {
            return found;
        }
    }
    Vec::new()
}

/// Asks for both kinds of addresses. `None` for what is no such name.
fn question(name: &str) -> Option<Vec<u8>> {
    let labels: Vec<&str> = name.trim_end_matches('.').split('.').collect();
    let fits = |label: &&str| (1..=63).contains(&label.len());
    if labels.len() < 2 || !labels.iter().all(|label| fits(&label)) {
        return None;
    }
    // Number and flags are zero; two questions and nothing else.
    let mut packet = vec![0, 0, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0];
    for kind in [IPV4, IPV6] {
        for label in &labels {
            packet.push(u8::try_from(label.len()).ok()?);
            packet.extend_from_slice(label.as_bytes());
        }
        packet.push(0);
        packet.extend_from_slice(&kind.to_be_bytes());
        packet.extend_from_slice(&CLASS.to_be_bytes());
    }
    Some(packet)
}

/// The addresses that a packet gives for `name`. `None` when it is no answer or
/// cut off; whoever sent it is a stranger.
fn answers(packet: &[u8], name: &str) -> Option<Vec<IpAddr>> {
    let number = |at: usize| Some(u16::from_be_bytes([*packet.get(at)?, *packet.get(at + 1)?]));
    let is_answer = number(2)? & 0x8000 != 0;
    let (questions, records) = (number(4)?, number(6)?);
    let more = number(10)?;
    if !is_answer {
        return None;
    }
    let mut at = 12;
    for _ in 0..questions {
        at = read_name(packet, at)?.1 + 4;
    }
    let mut found = Vec::new();
    // The other kind of address often comes beside the answer.
    for _ in 0..usize::from(records) + usize::from(more) {
        let Some((owner, next)) = read_name(packet, at) else {
            break;
        };
        let (Some(kind), Some(length)) = (number(next), number(next + 8)) else {
            break;
        };
        let start = next + 10;
        let end = start + usize::from(length);
        let Some(value) = packet.get(start..end) else {
            break;
        };
        at = end;
        let address = match kind {
            IPV4 => <[u8; 4]>::try_from(value).ok().map(IpAddr::from),
            IPV6 => <[u8; 16]>::try_from(value).ok().map(IpAddr::from),
            _ => None,
        };
        // A link-local address would need the name of an interface, too.
        let usable =
            |ip: &IpAddr| !matches!(ip, IpAddr::V6(ip) if Ipv6Addr::is_unicast_link_local(ip));
        if owner.eq_ignore_ascii_case(name.trim_end_matches('.'))
            && let Some(address) = address.filter(usable)
            && !found.contains(&address)
            && found.len() < MAX_ANSWERS
        {
            found.push(address);
        }
    }
    Some(found)
}

/// The name at `at`, and where the packet goes on behind it. A name can end
/// with a pointer to an earlier one.
fn read_name(packet: &[u8], mut at: usize) -> Option<(String, usize)> {
    let mut name = String::new();
    let mut behind = None;
    // A pointer has to lead backwards, so this ends.
    let mut limit = packet.len();
    loop {
        let length = usize::from(*packet.get(at)?);
        if length & 0xC0 == 0xC0 {
            let to = (length & 0x3F) << 8 | usize::from(*packet.get(at + 1)?);
            behind = behind.or(Some(at + 2));
            if to >= limit.min(at) {
                return None;
            }
            (at, limit) = (to, to);
            continue;
        }
        at += 1;
        if length == 0 {
            return Some((name, behind.unwrap_or(at)));
        }
        let label = packet.get(at..at + length).filter(|_| length < 64)?;
        if name.len() + length > 255 {
            return None;
        }
        if !name.is_empty() {
            name.push('.');
        }
        name.push_str(&String::from_utf8_lossy(label));
        at += length;
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
#[path = "mdns_tests.rs"]
mod tests;
