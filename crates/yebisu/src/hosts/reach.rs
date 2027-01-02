//! What is said about a host that did not answer. The same fixed texts of
//! the SSH client choose the sidebar's "No answer" and the hint of what to
//! check, so the two never disagree. The hint is about the host this iPad
//! dials itself: the first jump of a route, else the target.
use super::stage::Stage;
use herdr_ssh::{Failure, Target};
use sheprd_client::ssh::SshFailure;
use std::net::{IpAddr, Ipv6Addr};

/// The SSH client's and `route_messages`' words for a host not reached.
const NO_ANSWER: [&str; 5] = [
    "could not reach ",
    "did not answer in time",
    "is unreachable",
    "no route to the host",
    "ssh discovery timed out",
];

/// iPadOS refuses a local address without a word when Local Network is off.
const LOCAL_HINT: &str =
    "Check its SSH port and firewall, and Local Network for yebisu in iPadOS Settings.";
const HINT: &str = "Check its address, SSH port, firewall and VPN.";
/// Nothing listens for SSH on a Mac until this is on (herdr-app#1213).
const MAC_HINT: &str =
    "If it is a Mac, turn on Remote Login in its System Settings > General > Sharing.";

/// Whether `text` says that a host did not answer.
pub(crate) fn no_answer(text: &str) -> bool {
    let text = text.to_ascii_lowercase();
    NO_ANSWER.iter().any(|words| text.contains(words))
}

/// `text`, a failure at `dialed`, with what to check when it did not answer.
pub(crate) fn explain(text: &str, dialed: &str) -> String {
    if !no_answer(text) {
        return text.to_owned();
    }
    let local = local(dialed);
    let hint = if local { LOCAL_HINT } else { HINT };
    let text = format!("{}. {hint}", text.trim_end_matches('.'));
    if local || private_name(dialed) {
        format!("{text} {MAC_HINT}")
    } else {
        text
    }
}

/// A scan's failure in words. `Other` is a broken protocol there: no key was
/// offered and nothing signed in, which its own text would send people after.
pub(crate) fn scan_failure(failure: SshFailure) -> String {
    match failure {
        SshFailure::Other => Failure::Protocol.to_string(),
        failure => failure.to_string(),
    }
}

/// The failure of a host that was not reached, by where it stopped; the stage
/// goes to the diagnostics log too.
pub(crate) fn stopped(target: &str, stage: Option<Stage>) -> String {
    match (stage, Target::parse(target)) {
        (Some(stage), Ok(target)) => {
            crate::diagnostics::record(stage.code());
            stage.text(target.port)
        }
        _ => SshFailure::Unreachable.to_string(),
    }
}

/// Whether iPadOS asks for Local Network before it lets the app reach
/// `target`: private and link-local addresses and local names. A tailnet is
/// a tunnel, not the local network.
fn local(target: &str) -> bool {
    let Ok(target) = Target::parse(target) else {
        return false;
    };
    let host = target.host.trim_end_matches('.').to_ascii_lowercase();
    let address = host.split_once('%').map_or(host.as_str(), |(ip, _)| ip);
    match address.parse::<IpAddr>() {
        Ok(IpAddr::V4(ip)) => ip.is_private() || ip.is_link_local(),
        Ok(IpAddr::V6(ip)) => {
            ip.is_unicast_link_local() || (ip.is_unique_local() && !in_tailnet(ip))
        }
        Err(_) => [".local", ".lan", ".home.arpa"]
            .iter()
            .any(|suffix| host.ends_with(suffix)),
    }
}

/// Whether `target` is in a tailnet, or a name without a domain, which only
/// the user's own network or tailnet can know: it may be a Mac. A server on
/// the internet is not.
fn private_name(target: &str) -> bool {
    let Ok(target) = Target::parse(target) else {
        return false;
    };
    let host = target.host.trim_end_matches('.').to_ascii_lowercase();
    match host.parse::<IpAddr>() {
        Ok(IpAddr::V4(ip)) => ip.octets()[0] == 100 && ip.octets()[1] & 0xc0 == 64,
        Ok(IpAddr::V6(ip)) => in_tailnet(ip),
        Err(_) => host.ends_with(".ts.net") || !host.contains('.'),
    }
}

/// Tailscale's IPv6 range, `fd7a:115c:a1e0::/48`, inside the unique-local one.
fn in_tailnet(ip: Ipv6Addr) -> bool {
    ip.segments()[..3] == [0xfd7a, 0x115c, 0xa1e0]
}
