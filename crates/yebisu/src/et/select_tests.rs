//! E2a: the transport choice. A host without an ET destination decides SSH
//! before anything is resolved; every refusal is checked before the name
//! is resolved; under the default limit only a tailnet answer selects ET,
//! and under no limit any IPv4 answer does, apart from the classes ET never
//! dials.
use super::{
    destination::{Destination, ET_PORT, HostEt, Limit},
    select::{Choice, Facts, Why, choose},
};
use std::{
    cell::Cell,
    io,
    net::{Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4},
};

fn destination() -> HostEt {
    limited(Limit::default())
}

fn limited(limit: Limit) -> HostEt {
    match Destination::parse("pro-dev.tail.ts.net") {
        Ok(destination) => HostEt { destination, limit },
        Err(error) => panic!("fixture destination: {error:?}"),
    }
}

fn allowed(et: &HostEt) -> Facts<'_> {
    Facts {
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

/// Under either limit: the limit changes which answer qualifies, never the
/// refusals before it.
#[test]
fn e2a_each_refusal_decides_ssh_before_resolving() {
    let refusals: [(fn(&mut Facts<'_>), Why); 6] = [
        (|facts| facts.client = false, Why::Unavailable),
        (|facts| facts.jumps = true, Why::Jumps),
        (|facts| facts.history_qa = true, Why::HistoryQa),
        (|facts| facts.pinned = true, Why::Pinned),
        (|facts| facts.after_loss = true, Why::AfterLoss),
        (|facts| facts.revisions = false, Why::NoRevisions),
    ];
    for limit in [Limit::Tailscale, Limit::Any] {
        let destination = limited(limit);
        for (refuse, why) in refusals {
            let mut facts = allowed(&destination);
            refuse(&mut facts);
            let resolved = Cell::new(false);
            let choice = choose(&facts, |destination| {
                resolved.set(true);
                lan(destination)
            });
            assert_eq!(choice, Choice::Ssh(why), "{limit:?}");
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
