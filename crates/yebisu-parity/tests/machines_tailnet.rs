//! `tailscale status --json`: which peers become suggestions.
use serde_json::{Value, json};
use yebisu_parity::machines::{MAX_TAILNET_BYTES, SshTarget, TailnetReport, read_tailscale_status};
use yebisu_parity::{Error, Result};

fn read(status: &Value) -> Result<TailnetReport> {
    read_tailscale_status(status.to_string().as_bytes(), None)
}

/// (name, address) of each candidate.
fn rows(report: &TailnetReport) -> Vec<(String, String)> {
    report
        .candidates
        .iter()
        .map(|found| (found.name.clone(), found.address.text()))
        .collect()
}

fn row(name: &str, address: &str) -> (String, String) {
    (name.to_owned(), address.to_owned())
}

#[test]
fn online_computers_are_listed_by_their_magic_dns_name() -> Result<()> {
    let report = read(&json!({
        "BackendState": "Running",
        "Self": {"HostName": "studio", "DNSName": "studio.tail1.ts.net.", "OS": "macOS", "Online": true},
        "Peer": {
            "nodekey:1": {"HostName": "Rack", "DNSName": "rack.tail1.ts.net.", "OS": "linux",
                "Online": true, "TailscaleIPs": ["100.100.7.8", "fd7a:115c:a1e0::1"]},
            "nodekey:2": {"HostName": "新のMac mini", "DNSName": "Mac-Mini.tail1.ts.net.", "OS": "macOS",
                "Online": true, "TailscaleIPs": ["100.100.7.9"]},
            "nodekey:3": {"HostName": "asleep", "DNSName": "asleep.tail1.ts.net.", "OS": "linux", "Online": false},
            "nodekey:4": {"HostName": "localhost", "DNSName": "ipad.tail1.ts.net.", "OS": "iOS", "Online": true},
            "nodekey:5": {"HostName": "pixel", "DNSName": "pixel.tail1.ts.net.", "OS": "android", "Online": true},
            "nodekey:6": {"HostName": "win", "DNSName": "win.tail1.ts.net.", "OS": "windows", "Online": true}
        }
    }))?;
    assert!(report.running);
    assert_eq!(
        rows(&report),
        [
            row("mac-mini", "mac-mini.tail1.ts.net"),
            row("rack", "rack.tail1.ts.net")
        ]
    );
    // Only a computer that could be used counts as offline.
    assert_eq!(report.offline, 1);
    assert_eq!(report.left_out, 0);
    assert_eq!(
        report.candidates[1].also,
        ["100.100.7.8", "fd7a:115c:a1e0::1"]
    );
    Ok(())
}

#[test]
fn a_peer_without_magic_dns_is_listed_by_its_address() -> Result<()> {
    let report = read(&json!({"Peer": {
        "a": {"HostName": "box\u{202e}\u{7}", "DNSName": "", "OS": "linux", "Online": true,
            "TailscaleIPs": ["fd7a:115c:a1e0::5", "100.64.0.5"]},
        "b": {"HostName": "新", "DNSName": "bad_name.tail1.ts.net.", "OS": "linux", "Online": true,
            "TailscaleIPs": ["fd7a:115c:a1e0::6"]},
        "c": {"HostName": "", "DNSName": "", "OS": "linux", "Online": true, "TailscaleIPs": ["100.64.0.7"]},
        "d": {"HostName": "nowhere", "DNSName": "", "OS": "linux", "Online": true,
            "TailscaleIPs": ["127.0.0.1", "0.0.0.0", "300.1.1.1", 5]}
    }}))?;
    assert_eq!(
        rows(&report),
        [
            row("100.64.0.7", "100.64.0.7"),
            row("box", "100.64.0.5"),
            row("新", "[fd7a:115c:a1e0::6]"),
        ]
    );
    Ok(())
}

#[test]
fn exit_nodes_expired_and_borrowed_peers_are_not_machines_of_ours() -> Result<()> {
    let report = read(&json!({"Peer": {
        "a": {"DNSName": "jp-tyo-wg-001.mullvad.ts.net.", "OS": "linux", "Online": true},
        "b": {"DNSName": "old.tail1.ts.net.", "OS": "linux", "Online": true, "Expired": true},
        "c": {"DNSName": "friend.tail2.ts.net.", "OS": "linux", "Online": true, "ShareeNode": true},
        "d": {"DNSName": "mine.tail1.ts.net.", "OS": "", "Online": true}
    }}))?;
    assert_eq!(rows(&report), [row("mine", "mine.tail1.ts.net")]);
    assert_eq!(report.offline, 0);
    Ok(())
}

#[test]
fn a_stopped_tailnet_suggests_nothing_and_says_so() -> Result<()> {
    for state in ["Stopped", "NeedsLogin", "Starting"] {
        let report = read(&json!({"BackendState": state, "Peer": {
            "a": {"DNSName": "zoo.tail1.ts.net.", "OS": "linux", "Online": true}
        }}))?;
        assert!(!report.running, "{state}");
        assert!(report.candidates.is_empty(), "{state}");
    }
    for empty in [json!({}), json!({"BackendState": "Running", "Peer": null})] {
        let report = read(&empty)?;
        assert!(report.running);
        assert!(report.candidates.is_empty());
    }
    Ok(())
}

#[test]
fn malformed_status_is_an_error_and_malformed_peers_are_skipped() -> Result<()> {
    for text in [
        "",
        "null",
        "[]",
        "3",
        "{\"Peer\":",
        "Tailscale is stopped.",
        "\u{feff}{}",
    ] {
        assert_eq!(
            read_tailscale_status(text.as_bytes(), None),
            Err(Error::Invalid("the Tailscale status")),
            "{text:?}"
        );
    }
    assert_eq!(
        read_tailscale_status(b"{\"Peer\":\"\xff\"}", None),
        Err(Error::Invalid("the Tailscale status"))
    );
    let deep = "[".repeat(100_000);
    assert!(read_tailscale_status(deep.as_bytes(), None).is_err());

    let report = read(&json!({"BackendState": 4, "Peer": {
        "a": null, "b": [], "c": "x", "d": {"Online": "yes", "DNSName": "d.tail1.ts.net."},
        "e": {"DNSName": 7, "HostName": {}, "OS": [], "TailscaleIPs": "100.64.0.1", "Online": true},
        "f": {"DNSName": "f.tail1.ts.net.", "Online": true}
    }}))?;
    assert_eq!(rows(&report), [row("f", "f.tail1.ts.net")]);
    assert!(read(&json!({"Peer": ["x"]}))?.candidates.is_empty());
    Ok(())
}

#[test]
fn size_and_count_are_bounded() -> Result<()> {
    let huge = vec![b' '; MAX_TAILNET_BYTES + 1];
    assert_eq!(
        read_tailscale_status(&huge, None),
        Err(Error::TooLarge {
            what: "the Tailscale status",
            limit: MAX_TAILNET_BYTES
        })
    );

    let peers: serde_json::Map<String, Value> = (0..300)
        .map(|n| {
            let peer = json!({"DNSName": format!("m{n:03}.tail1.ts.net."), "OS": "linux", "Online": true,
                "TailscaleIPs": vec!["100.64.0.1"; 50]});
            (format!("key{}", 999 - n), peer)
        })
        .collect();
    let report = read(&json!({ "Peer": peers }))?;
    assert_eq!(report.candidates.len(), 256);
    assert_eq!(report.left_out, 44);
    // The first ones by name are kept, whatever order the file has.
    assert_eq!(report.candidates[0].name, "m000");
    assert_eq!(report.candidates[255].name, "m255");
    assert_eq!(report.candidates[0].also, ["100.64.0.1"]);
    Ok(())
}

#[test]
fn peers_remember_the_computer_that_listed_them() -> Result<()> {
    let studio = SshTarget::parse("shin@studio.local")?;
    let status =
        json!({"Peer": {"a": {"DNSName": "zoo.tail1.ts.net.", "OS": "linux", "Online": true}}});
    let report = read_tailscale_status(status.to_string().as_bytes(), Some(&studio))?;
    assert_eq!(report.candidates[0].seen_on, Some(studio));
    // The account on another machine is not guessed.
    assert_eq!(report.candidates[0].address.user(), None);
    Ok(())
}

#[test]
fn a_tailnet_without_magic_dns_is_listed_by_address() -> Result<()> {
    // Peers still have a DNSName then, but nothing answers for it.
    let peers = json!({
        "a": {"HostName": "Rack", "DNSName": "rack.tail1.ts.net.", "OS": "linux",
            "Online": true, "TailscaleIPs": ["100.100.7.8", "fd7a:115c:a1e0::1"]},
        "b": {"DNSName": "bare.tail1.ts.net.", "OS": "linux", "Online": true}
    });
    let off = read(&json!({"CurrentTailnet": {"MagicDNSEnabled": false}, "Peer": peers.clone()}))?;
    assert_eq!(
        rows(&off),
        [row("bare", "bare.tail1.ts.net"), row("rack", "100.100.7.8")]
    );
    // A machine saved under any of its names is still found.
    assert_eq!(
        off.candidates[1].also,
        ["fd7a:115c:a1e0::1", "rack.tail1.ts.net"]
    );
    for tailnet in [json!({"MagicDNSEnabled": true}), json!({}), json!(null)] {
        let on = read(&json!({"CurrentTailnet": tailnet, "Peer": peers.clone()}))?;
        assert_eq!(rows(&on)[1], row("rack", "rack.tail1.ts.net"));
    }
    Ok(())
}
