#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::*;

fn interface(name: &str, ip: &str) -> (String, IpAddr) {
    (name.to_owned(), ip.parse().unwrap())
}

fn host() -> Vec<(String, IpAddr)> {
    vec![
        interface("lo", "127.0.0.1"),
        interface("lo", "::1"),
        interface("docker0", "172.17.0.1"),
        interface("br-4f1c", "172.18.0.1"),
        interface("eth0", "192.168.1.20"),
        interface("eth0", "fd12:3456::9"),
        interface("eth0", "fe80::1"),
        interface("eth0", "203.0.113.7"),
        interface("tailscale0", "fd7a:115c:a1e0::3"),
        interface("tailscale0", "100.101.102.103"),
    ]
}

fn listed(interfaces: &[(String, IpAddr)], listen: &str) -> Vec<String> {
    let ranked = rank(interfaces, listen.parse().unwrap());
    urls(&ranked, Some("studio.local"), 7444)
}

#[test]
fn a_hub_without_a_tailnet_may_move() {
    let only = |urls: &[&str]| {
        let urls: Vec<String> = urls
            .iter()
            .map(|url| format!("https://{url}:7444"))
            .collect();
        only_local(&urls)
    };
    assert!(only(&["192.168.1.7", "[fd00::7]", "hub.local"]));
    assert!(!only(&["100.101.102.103", "192.168.1.7", "hub.local"]));
    assert!(!only(&["[fd7a:115c:a1e0::1]", "192.168.1.7"]));
    assert!(!only(&["127.0.0.1"]));
}

#[test]
fn tailscale_comes_first_and_container_bridges_last() {
    assert_eq!(
        listed(&host(), "::"),
        [
            "https://100.101.102.103:7444",
            "https://[fd7a:115c:a1e0::3]:7444",
            "https://192.168.1.20:7444",
            "https://[fd12:3456::9]:7444",
            "https://studio.local:7444",
            "https://172.17.0.1:7444",
            "https://172.18.0.1:7444",
        ]
    );
}

#[test]
fn an_ipv4_socket_offers_no_ipv6_address() {
    assert_eq!(
        listed(&host(), "0.0.0.0"),
        [
            "https://100.101.102.103:7444",
            "https://192.168.1.20:7444",
            "https://studio.local:7444",
            "https://172.17.0.1:7444",
            "https://172.18.0.1:7444",
        ]
    );
}

#[test]
fn one_listening_address_is_the_only_one_offered() {
    assert_eq!(
        listed(&host(), "100.101.102.103"),
        ["https://100.101.102.103:7444"]
    );
    assert_eq!(listed(&host(), "127.0.0.1"), ["https://127.0.0.1:7444"]);
    assert!(listed(&host(), "10.9.9.9").is_empty());
}

#[test]
fn only_the_real_carrier_range_counts_as_tailscale() {
    let ranked = rank(
        &[
            interface("eth0", "10.0.0.7"),
            interface("utun4", "100.64.0.1"),
            interface("utun5", "100.127.255.254"),
            interface("en0", "100.128.0.1"),
            interface("docker0", "100.65.0.1"),
        ],
        "0.0.0.0".parse().unwrap(),
    );
    let reach: Vec<_> = ranked
        .iter()
        .map(|address| (address.interface.as_str(), address.reach))
        .collect();
    assert_eq!(
        reach,
        [
            ("utun4", Reach::Tailscale),
            ("utun5", Reach::Tailscale),
            ("eth0", Reach::Lan),
            ("docker0", Reach::Bridge),
        ],
        "100.128.0.1 is a public address and is left out"
    );
}

#[test]
fn many_bridges_do_not_crowd_out_the_real_addresses() {
    let mut interfaces: Vec<_> = (0..40)
        .map(|index| interface(&format!("br-{index}"), &format!("172.20.{index}.1")))
        .collect();
    interfaces.push(interface("eth0", "192.168.1.20"));
    let ranked = rank(&interfaces, "0.0.0.0".parse().unwrap());
    assert_eq!(ranked.len(), MAX_ADDRESSES);
    assert_eq!(ranked[0].interface, "eth0");
}
