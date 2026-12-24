use super::*;
use crate::shell::sidebar::model::OfflineReason;

#[test]
fn every_state_has_one_section_and_waiting_comes_first() {
    assert_eq!(Need::ALL[0], Need::of(SidebarStatus::NeedsYou));
    for status in SidebarStatus::ALL {
        let need = Need::of(status);
        assert_eq!(Need::ALL.iter().filter(|n| **n == need).count(), 1);
        assert_eq!(need == Need::Waiting, status == SidebarStatus::NeedsYou);
    }
}

#[test]
fn the_line_of_the_hosts_names_a_lost_one() {
    let on = |name: &str| (name.to_owned(), HostLink::Connected);
    let off = |name: &str| {
        let link = HostLink::Offline(OfflineReason::NotConnected);
        (name.to_owned(), link)
    };
    let words = |hosts: &[_]| hosts_summary(hosts);
    assert_eq!(words(&[on("a")]), ("1 host".into(), "all connected".into()));
    let one = words(&[on("a"), off("mini")]);
    assert_eq!(one, ("2 hosts".into(), "mini not connected".into()));
    let two = words(&[off("a"), off("b"), on("c")]);
    assert_eq!(two, ("3 hosts".into(), "2 not connected".into()));
}
