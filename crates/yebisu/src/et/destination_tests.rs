//! E2a: an ET destination dials only inside 100.64.0.0/10. NC: with
//! `EtAnyAddress` a LAN address counts as inside and the rows fail.
use super::destination::{Destination, DestinationError, ET_PORT, in_tailnet, pick};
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
    pick([v4(192, 168, 1, 2), v4(10, 0, 0, 1)]).is_none()
}

#[test]
fn e2a_a_destination_outside_the_tailnet_is_never_dialed() {
    assert!(lan_only_is_refused());
    assert_eq!(pick([]), None);
}

#[test]
fn e2a_nc_any_address_dials_the_lan() {
    assert!(!mutants::with(Mutant::EtAnyAddress, lan_only_is_refused));
}

#[test]
fn e2a_only_the_tailnet_address_of_a_mixed_answer_is_dialed_on_etservers_port() {
    let picked = pick([v4(192, 168, 1, 2), v4(100, 101, 2, 3), v4(100, 64, 0, 1)]);
    assert_eq!(
        picked,
        Some(SocketAddrV4::new(Ipv4Addr::new(100, 101, 2, 3), ET_PORT))
    );
}

#[test]
fn e2a_an_ipv4_mapped_address_counts_as_its_ipv4_and_other_ipv6_is_not_dialed() {
    let mapped = Ipv4Addr::new(100, 90, 1, 1).to_ipv6_mapped();
    assert_eq!(
        pick([SocketAddr::from((mapped, 2022))]),
        Some(SocketAddrV4::new(Ipv4Addr::new(100, 90, 1, 1), ET_PORT))
    );
    let tailscale_v6 = Ipv6Addr::new(0xfd7a, 0x115c, 0xa1e0, 0, 0, 0, 0, 1);
    assert_eq!(pick([SocketAddr::from((tailscale_v6, 2022))]), None);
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
