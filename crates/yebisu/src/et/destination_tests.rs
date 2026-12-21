//! E2a: an ET destination limited to Tailscale, the default, dials only
//! inside 100.64.0.0/10. NC: with `EtAnyAddress` a LAN address counts as
//! inside, and with `EtLimitByDefault` the default is no limit; the rows
//! fail. A destination set to no limit dials the first IPv4 address it
//! resolves to, on any network. NC: with `EtLimitIgnored` it stays inside
//! the tailnet and the row fails. No limit still never dials 0.0.0.0/8,
//! loopback, link-local, multicast or reserved addresses (review N1); NC:
//! each class's own mutant lets that class through, and only that class.
//! Optional destination: the host's own address is the host part of its
//! saved target, the address SSH connects to.
use super::destination::{
    Destination, DestinationError, ET_PORT, Limit, host_address, in_tailnet, pick,
};
use crate::hosts::mutants::{self, Mutant};
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4};

fn v4(a: u8, b: u8, c: u8, d: u8) -> SocketAddr {
    SocketAddr::from((Ipv4Addr::new(a, b, c, d), 22))
}

#[test]
fn e2a_the_tailnet_range_has_exact_bounds() {
    assert!(!in_tailnet(Ipv4Addr::new(100, 63, 255, 255)));
    assert!(in_tailnet(Ipv4Addr::new(100, 64, 0, 0)));
    assert!(in_tailnet(Ipv4Addr::new(100, 100, 7, 9)));
    assert!(in_tailnet(Ipv4Addr::new(100, 127, 255, 255)));
    assert!(!in_tailnet(Ipv4Addr::new(100, 128, 0, 0)));
    assert!(!in_tailnet(Ipv4Addr::new(192, 168, 1, 2)));
    assert!(!in_tailnet(Ipv4Addr::new(10, 64, 0, 1)));
}

fn lan_only_is_refused() -> bool {
    pick([v4(192, 168, 1, 2), v4(10, 0, 0, 1)], Limit::default()).is_none()
}

#[test]
fn e2a_a_destination_outside_the_tailnet_is_never_dialed() {
    assert_eq!(Limit::default(), Limit::Tailscale);
    assert!(lan_only_is_refused());
    assert_eq!(pick([], Limit::Tailscale), None);
}

#[test]
fn e2a_nc_any_address_dials_the_lan() {
    assert!(!mutants::with(Mutant::EtAnyAddress, lan_only_is_refused));
}

#[test]
fn limit_nc_no_limit_by_default_dials_the_lan() {
    assert!(!mutants::with(
        Mutant::EtLimitByDefault,
        lan_only_is_refused
    ));
}

/// The row: under no limit a LAN or public answer is dialed as it comes,
/// on etserver's port, and the resolver's order decides.
fn no_limit_dials_the_first_address() -> bool {
    let lan = pick([v4(192, 168, 1, 2), v4(100, 64, 0, 1)], Limit::Any);
    let public = pick([v4(203, 0, 113, 7)], Limit::Any);
    lan == Some(SocketAddrV4::new(Ipv4Addr::new(192, 168, 1, 2), ET_PORT))
        && public == Some(SocketAddrV4::new(Ipv4Addr::new(203, 0, 113, 7), ET_PORT))
}

#[test]
fn limit_a_destination_with_no_limit_dials_any_address_it_resolves_to() {
    assert!(no_limit_dials_the_first_address());
    assert_eq!(
        pick([v4(100, 70, 1, 4)], Limit::Any),
        Some(SocketAddrV4::new(Ipv4Addr::new(100, 70, 1, 4), ET_PORT))
    );
    assert_eq!(pick([], Limit::Any), None);
}

#[test]
fn limit_nc_ignoring_the_limit_keeps_no_limit_inside_the_tailnet() {
    assert!(!mutants::with(
        Mutant::EtLimitIgnored,
        no_limit_dials_the_first_address
    ));
}

#[test]
fn limit_no_limit_still_dials_ipv4_only() {
    let mapped = Ipv4Addr::new(192, 168, 1, 9).to_ipv6_mapped();
    assert_eq!(
        pick([SocketAddr::from((mapped, 2022))], Limit::Any),
        Some(SocketAddrV4::new(Ipv4Addr::new(192, 168, 1, 9), ET_PORT))
    );
    let global = Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 1);
    assert_eq!(pick([SocketAddr::from((global, 2022))], Limit::Any), None);
}

/// Each class no limit still refuses: its lowest and highest address, and
/// the mutant that lets the class through (review N1).
const NEVER_DIALED: [([u8; 4], [u8; 4], Mutant); 5] = [
    ([0, 0, 0, 0], [0, 255, 255, 255], Mutant::EtDialsThisNetwork),
    (
        [127, 0, 0, 0],
        [127, 255, 255, 255],
        Mutant::EtDialsLoopback,
    ),
    (
        [169, 254, 0, 0],
        [169, 254, 255, 255],
        Mutant::EtDialsLinkLocal,
    ),
    (
        [224, 0, 0, 0],
        [239, 255, 255, 255],
        Mutant::EtDialsMulticast,
    ),
    (
        [240, 0, 0, 0],
        [255, 255, 255, 255],
        Mutant::EtDialsReserved,
    ),
];

/// The addresses next to the classes' edges, and a tailnet address, all of
/// which no limit dials.
const NEIGHBOURS: [[u8; 4]; 7] = [
    [1, 0, 0, 0],
    [126, 255, 255, 255],
    [128, 0, 0, 0],
    [169, 253, 255, 255],
    [169, 255, 0, 0],
    [223, 255, 255, 255],
    [100, 64, 0, 1],
];

/// The row: no limit refuses `octets`, also as an IPv4-mapped address, and
/// dials the next answer of the same resolution instead.
fn skips(octets: [u8; 4]) -> bool {
    let address = Ipv4Addr::from(octets);
    let next = SocketAddrV4::new(Ipv4Addr::new(192, 168, 1, 2), ET_PORT);
    pick([SocketAddr::from((address, 2022))], Limit::Any).is_none()
        && pick(
            [SocketAddr::from((address.to_ipv6_mapped(), 2022))],
            Limit::Any,
        )
        .is_none()
        && pick(
            [SocketAddr::from((address, 2022)), SocketAddr::V4(next)],
            Limit::Any,
        ) == Some(next)
}

/// Whether no limit dials `octets` as it came.
fn dials(octets: [u8; 4]) -> bool {
    let address = Ipv4Addr::from(octets);
    pick([SocketAddr::from((address, 2022))], Limit::Any)
        == Some(SocketAddrV4::new(address, ET_PORT))
}

#[test]
fn limit_no_limit_never_dials_this_network_loopback_link_local_multicast_or_reserved() {
    for (low, high, _) in NEVER_DIALED {
        assert!(skips(low), "{low:?} dialed");
        assert!(skips(high), "{high:?} dialed");
        // The tailnet's limit refuses them as well.
        assert_eq!(
            pick(
                [SocketAddr::from((Ipv4Addr::from(low), 2022))],
                Limit::Tailscale
            ),
            None
        );
    }
    for octets in NEIGHBOURS {
        assert!(dials(octets), "{octets:?} refused");
    }
}

/// The NC of one class: its mutant lets both edges of the class through,
/// and every other class stays refused.
fn class_nc(class: usize) {
    let Some(&(low, high, mutant)) = NEVER_DIALED.get(class) else {
        panic!("no class {class}");
    };
    mutants::with(mutant, || {
        assert!(dials(low), "{mutant:?} left {low:?} refused");
        assert!(dials(high), "{mutant:?} left {high:?} refused");
        for (other, _, _) in NEVER_DIALED.iter().filter(|row| row.2 != mutant) {
            assert!(skips(*other), "{mutant:?} let {other:?} through");
        }
    });
}

#[test]
fn limit_nc_this_network_dialed_without_its_refusal() {
    class_nc(0);
}

#[test]
fn limit_nc_loopback_dialed_without_its_refusal() {
    class_nc(1);
}

#[test]
fn limit_nc_link_local_dialed_without_its_refusal() {
    class_nc(2);
}

#[test]
fn limit_nc_multicast_dialed_without_its_refusal() {
    class_nc(3);
}

#[test]
fn limit_nc_reserved_and_broadcast_dialed_without_their_refusal() {
    class_nc(4);
}

#[test]
fn limit_names_round_trip_and_refuse_other_text() {
    for limit in [Limit::Tailscale, Limit::Any] {
        assert_eq!(Limit::from_name(limit.name()), Some(limit));
    }
    for text in ["", "Any", "none", "tailnet", " any"] {
        assert_eq!(Limit::from_name(text), None, "{text:?}");
    }
}

#[test]
fn e2a_only_the_tailnet_address_of_a_mixed_answer_is_dialed_on_etservers_port() {
    let picked = pick(
        [v4(192, 168, 1, 2), v4(100, 101, 2, 3), v4(100, 64, 0, 1)],
        Limit::Tailscale,
    );
    assert_eq!(
        picked,
        Some(SocketAddrV4::new(Ipv4Addr::new(100, 101, 2, 3), ET_PORT))
    );
}

#[test]
fn e2a_an_ipv4_mapped_address_counts_as_its_ipv4_and_other_ipv6_is_not_dialed() {
    let mapped = Ipv4Addr::new(100, 90, 1, 1).to_ipv6_mapped();
    assert_eq!(
        pick([SocketAddr::from((mapped, 2022))], Limit::Tailscale),
        Some(SocketAddrV4::new(Ipv4Addr::new(100, 90, 1, 1), ET_PORT))
    );
    let tailscale_v6 = Ipv6Addr::new(0xfd7a, 0x115c, 0xa1e0, 0, 0, 0, 0, 1);
    assert_eq!(
        pick([SocketAddr::from((tailscale_v6, 2022))], Limit::Tailscale),
        None
    );
}

#[test]
fn e2b_a_destination_parses_to_lowercase_and_refuses_bad_text() {
    assert_eq!(
        Destination::parse("  Pro-Dev.tail1234.ts.net ").map(|d| d.as_str().to_owned()),
        Ok("pro-dev.tail1234.ts.net".to_owned())
    );
    assert_eq!(
        Destination::parse("100.64.0.1").map(|d| d.as_str().to_owned()),
        Ok("100.64.0.1".to_owned())
    );
    assert_eq!(Destination::parse(" "), Err(DestinationError::Empty));
    assert_eq!(
        Destination::parse("host name"),
        Err(DestinationError::Character)
    );
    assert_eq!(
        Destination::parse("user@host"),
        Err(DestinationError::Character)
    );
    assert_eq!(
        Destination::parse("host;rm -rf"),
        Err(DestinationError::Character)
    );
    assert_eq!(Destination::parse("a..b"), Err(DestinationError::Label));
    assert_eq!(Destination::parse("-a.b"), Err(DestinationError::Label));
    assert_eq!(
        Destination::parse(&"a".repeat(64)),
        Err(DestinationError::Label)
    );
    // 253 bytes is the longest name; 255 is refused for its length.
    let longest = vec!["a"; 127].join(".");
    assert_eq!(
        Destination::parse(&longest).map(|d| d.as_str().len()),
        Ok(253)
    );
    let long = vec!["a"; 128].join(".");
    assert_eq!(Destination::parse(&long), Err(DestinationError::TooLong));
}

#[test]
fn optional_the_host_address_is_the_host_part_of_the_target() {
    let address = |target: &str| host_address(target).map(|name| name.as_str().to_owned());
    assert_eq!(
        address("dev@Box.Home.Arpa:2222"),
        Some("box.home.arpa".to_owned())
    );
    assert_eq!(
        address("dev@box.home.arpa."),
        Some("box.home.arpa".to_owned())
    );
    assert_eq!(address("dev@192.168.1.5"), Some("192.168.1.5".to_owned()));
    // An IPv6 address is no name ET resolves; a text without a user is no
    // saved target.
    assert_eq!(address("dev@[fd7a:115c:a1e0::1]:22"), None);
    assert_eq!(address("box.home.arpa"), None);
}
