//! E2a: the transport choice. A host without an ET destination decides SSH
//! before anything is resolved; every refusal is checked before the name
//! is resolved; only a tailnet answer selects ET.
use super::{
    destination::{Destination, ET_PORT},
    select::{Choice, Facts, Why, choose},
};
use std::{
    cell::Cell,
    io,
    net::{Ipv4Addr, SocketAddr, SocketAddrV4},
};

fn destination() -> Destination {
    match Destination::parse("pro-dev.tail.ts.net") {
        Ok(destination) => destination,
        Err(error) => panic!("fixture destination: {error:?}"),
    }
}

fn allowed(destination: &Destination) -> Facts<'_> {
    Facts {
        destination: Some(destination),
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
        destination: None,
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

#[test]
fn e2a_each_refusal_decides_ssh_before_resolving() {
    let destination = destination();
    let refusals: [(fn(&mut Facts<'_>), Why); 6] = [
        (|facts| facts.client = false, Why::Unavailable),
        (|facts| facts.jumps = true, Why::Jumps),
        (|facts| facts.history_qa = true, Why::HistoryQa),
        (|facts| facts.pinned = true, Why::Pinned),
        (|facts| facts.after_loss = true, Why::AfterLoss),
        (|facts| facts.revisions = false, Why::NoRevisions),
    ];
    for (refuse, why) in refusals {
        let mut facts = allowed(&destination);
        refuse(&mut facts);
        let resolved = Cell::new(false);
        let choice = choose(&facts, |destination| {
            resolved.set(true);
            tailnet(destination)
        });
        assert_eq!(choice, Choice::Ssh(why));
        assert!(!resolved.get(), "{why:?} resolved the destination");
        assert!(why.code().is_some(), "{why:?} has no diagnostics code");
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
