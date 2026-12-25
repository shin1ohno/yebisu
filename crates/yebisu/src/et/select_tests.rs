//! E2a: the transport choice. A host without an ET destination decides SSH
//! before anything is resolved; every refusal is checked before the name
//! is resolved; under the default limit only a tailnet answer selects ET,
//! and under no limit any IPv4 answer does, apart from the classes ET never
//! dials. Optional destination: under no limit a host without one resolves
//! the host part of its target, once (NC `EtNoHostAddress`), a destination
//! of its own wins (NC `EtHostAddressFirst`), and an IPv6 host address
//! resolves nothing.
use super::{
    destination::{Destination, ET_PORT, HostEt, Limit},
    select::{Choice, Facts, Why, choose},
};
use crate::hosts::mutants::{self, Mutant};
use std::{
    cell::{Cell, RefCell},
    io,
    net::{Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4},
};

/// The fixtures' saved target: its host part is the name a setting without
/// a destination resolves.
const TARGET: &str = "dev@pro-dev.lan";

fn destination() -> HostEt {
    limited(Limit::default())
}

fn limited(limit: Limit) -> HostEt {
    match Destination::parse("pro-dev.tail.ts.net") {
        Ok(destination) => HostEt::at(destination, limit),
        Err(error) => panic!("fixture destination: {error:?}"),
    }
}

/// No limit without a destination of its own.
fn own_address() -> HostEt {
    match HostEt::new(None, Limit::Any) {
        Ok(et) => et,
        Err(error) => panic!("no limit without a destination: {error:?}"),
    }
}

fn allowed(et: &HostEt) -> Facts<'_> {
    Facts {
        target: TARGET,
        et: Some(et),
        client: true,
        jumps: false,
        history_qa: false,
        pinned: false,
        after_loss: false,
        revisions: true,
    }
}

fn tailnet(_: &Destination) -> io::Result<Vec<SocketAddr>> {
    Ok(vec![SocketAddr::from((Ipv4Addr::new(100, 99, 1, 2), 2022))])
}

#[test]
fn e2a_a_tailnet_answer_selects_et_at_that_address() {
    let destination = destination();
    assert_eq!(
        choose(&allowed(&destination), tailnet),
        Choice::Et(SocketAddrV4::new(Ipv4Addr::new(100, 99, 1, 2), ET_PORT))
    );
}

#[test]
fn e2a_the_default_decides_ssh_without_resolving() {
    let resolved = Cell::new(0);
    let destination = destination();
    let facts = Facts {
        et: None,
        ..allowed(&destination)
    };
    let choice = choose(&facts, |destination| {
        resolved.set(resolved.get() + 1);
        tailnet(destination)
    });
    assert_eq!(choice, Choice::Ssh(Why::NotChosen));
    assert_eq!(resolved.get(), 0, "the default dial resolved a name");
    assert_eq!(Why::NotChosen.code(), None);
}

/// Under either limit, with or without a destination of its own: neither
/// changes the refusals before the answer.
#[test]
fn e2a_each_refusal_decides_ssh_before_resolving() {
    type Refusal = (fn(&mut Facts<'_>), Why);
    let refusals: [Refusal; 6] = [
        (|facts| facts.client = false, Why::Unavailable),
        (|facts| facts.jumps = true, Why::Jumps),
        (|facts| facts.history_qa = true, Why::HistoryQa),
        (|facts| facts.pinned = true, Why::Pinned),
        (|facts| facts.after_loss = true, Why::AfterLoss),
        (|facts| facts.revisions = false, Why::NoRevisions),
    ];
    for destination in [
        limited(Limit::Tailscale),
        limited(Limit::Any),
        own_address(),
    ] {
        for (refuse, why) in refusals {
            let mut facts = allowed(&destination);
            refuse(&mut facts);
            let resolved = Cell::new(false);
            let choice = choose(&facts, |destination| {
                resolved.set(true);
                lan(destination)
            });
            assert_eq!(choice, Choice::Ssh(why), "{destination:?}");
            assert!(!resolved.get(), "{why:?} resolved the destination");
            assert!(why.code().is_some(), "{why:?} has no diagnostics code");
        }
    }
}

#[test]
fn e2a_an_unresolved_or_lan_destination_falls_back_to_ssh() {
    let destination = destination();
    assert_eq!(
        choose(&allowed(&destination), |_| Err(io::Error::other("no name"))),
        Choice::Ssh(Why::Unresolved)
    );
    assert_eq!(
        choose(&allowed(&destination), |_| Ok(vec![SocketAddr::from((
            Ipv4Addr::new(192, 168, 1, 9),
            2022
        ))])),
        Choice::Ssh(Why::OutsideTailnet)
    );
}

fn lan(_: &Destination) -> io::Result<Vec<SocketAddr>> {
    Ok(vec![SocketAddr::from((
        Ipv4Addr::new(192, 168, 1, 9),
        2022,
    ))])
}

#[test]
fn limit_no_limit_selects_et_at_a_lan_answer_and_ssh_without_a_usable_address() {
    let any = limited(Limit::Any);
    assert_eq!(
        choose(&allowed(&any), lan),
        Choice::Et(SocketAddrV4::new(Ipv4Addr::new(192, 168, 1, 9), ET_PORT))
    );
    let v6_only = |_: &Destination| -> io::Result<Vec<SocketAddr>> {
        Ok(vec![SocketAddr::from((
            Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 9),
            2022,
        ))])
    };
    assert_eq!(
        choose(&allowed(&any), v6_only),
        Choice::Ssh(Why::NoUsableAddress)
    );
    // A sinkhole's or a loopback answer is never dialed (review N1).
    let local = |_: &Destination| -> io::Result<Vec<SocketAddr>> {
        Ok(vec![
            SocketAddr::from((Ipv4Addr::UNSPECIFIED, 2022)),
            SocketAddr::from((Ipv4Addr::LOCALHOST, 2022)),
        ])
    };
    assert_eq!(
        choose(&allowed(&any), local),
        Choice::Ssh(Why::NoUsableAddress)
    );
    assert_eq!(
        Why::NoUsableAddress.code(),
        Some("et_ssh_no_usable_address")
    );
    let tailscale = limited(Limit::Tailscale);
    assert_eq!(
        choose(&allowed(&tailscale), lan),
        Choice::Ssh(Why::OutsideTailnet)
    );
}

/// The names `et`'s dial of `target` resolves, and what it chose.
fn resolved_by(
    et: &HostEt,
    target: &str,
    answer: fn(&Destination) -> io::Result<Vec<SocketAddr>>,
) -> (Vec<String>, Choice) {
    let names = RefCell::new(Vec::new());
    let facts = Facts {
        target,
        ..allowed(et)
    };
    let choice = choose(&facts, |name| {
        names.borrow_mut().push(name.as_str().to_owned());
        answer(name)
    });
    (names.into_inner(), choice)
}

/// The row: a host set to no limit without a destination of its own
/// resolves the host part of its target, once, and dials ET at the answer
/// the limit allows.
fn resolves_the_host_address() -> Result<(), String> {
    let (names, choice) = resolved_by(&own_address(), TARGET, lan);
    if names != ["pro-dev.lan"] {
        return Err(format!("resolved {names:?}"));
    }
    let lan_address = SocketAddrV4::new(Ipv4Addr::new(192, 168, 1, 9), ET_PORT);
    if choice != Choice::Et(lan_address) {
        return Err(format!("chose {choice:?}"));
    }
    Ok(())
}

#[test]
fn optional_no_limit_without_a_destination_resolves_the_host_address_once() {
    assert_eq!(resolves_the_host_address(), Ok(()));
}

#[test]
fn optional_nc_no_host_address_fails_the_row() {
    assert_eq!(
        mutants::with(Mutant::EtNoHostAddress, resolves_the_host_address),
        Err("resolved []".into())
    );
}

/// The row: a destination of its own wins over the host part of the
/// target, under either limit.
fn the_destination_wins() -> Result<(), String> {
    for limit in [Limit::Tailscale, Limit::Any] {
        let (names, _) = resolved_by(&limited(limit), TARGET, tailnet);
        if names != ["pro-dev.tail.ts.net"] {
            return Err(format!("{limit:?} resolved {names:?}"));
        }
    }
    Ok(())
}

#[test]
fn optional_a_destination_of_its_own_wins_over_the_host_address() {
    assert_eq!(the_destination_wins(), Ok(()));
}

#[test]
fn optional_nc_host_address_first_fails_the_row() {
    assert_eq!(
        mutants::with(Mutant::EtHostAddressFirst, the_destination_wins),
        Err(r#"Tailscale resolved ["pro-dev.lan"]"#.into())
    );
}

#[test]
fn optional_an_ipv6_host_address_resolves_nothing_and_takes_ssh() {
    for target in ["dev@[fd7a:115c:a1e0::1]", "dev@[::ffff:192.168.1.9]:22"] {
        let (names, choice) = resolved_by(&own_address(), target, lan);
        assert_eq!(names, Vec::<String>::new(), "{target}");
        assert_eq!(choice, Choice::Ssh(Why::NoUsableAddress), "{target}");
    }
}
