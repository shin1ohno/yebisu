//! Exact limits of the machine sources, and rules that only show at an edge.
use serde_json::json;
use yebisu_parity::Result;
use yebisu_parity::machines::{
    Address, Blocked, Candidate, ConfigReport, MAX_CONFIG_BYTES, MAX_TAILNET_BYTES, Source,
    SshTarget, known_to_herdr, read_pasted_config, read_ssh_config, read_tailscale_status, suggest,
};

fn addresses(report: &ConfigReport) -> Vec<String> {
    report
        .candidates
        .iter()
        .map(|found| found.address.text())
        .collect()
}

fn refused(report: &ConfigReport) -> Vec<(&str, Blocked)> {
    report
        .refused
        .iter()
        .map(|entry| (entry.name.as_str(), entry.why))
        .collect()
}

fn on(computer: &str, text: &str) -> Result<Vec<Candidate>> {
    let computer = SshTarget::parse(computer)?;
    Ok(read_ssh_config(text, Some(&computer), &mut |_| None)?.candidates)
}

/// "address via jumps" of each row.
fn routes(candidates: &[Candidate]) -> Vec<String> {
    suggest(candidates, &[])
        .rows
        .iter()
        .map(|row| {
            let jumps: Vec<String> = row.jumps.iter().map(Address::text).collect();
            format!("{} via {}", row.address.text(), jumps.join(","))
        })
        .collect()
}

#[test]
fn input_at_its_limit_is_read() -> Result<()> {
    let mut text = "Host a\n".to_owned();
    text.push_str(&"#".repeat(MAX_CONFIG_BYTES - text.len()));
    assert_eq!(addresses(&read_pasted_config(&text)?), ["a"]);

    let mut status =
        br#"{"Peer":{"a":{"DNSName":"a.tail1.ts.net.","OS":"linux","Online":true}}}"#.to_vec();
    status.resize(MAX_TAILNET_BYTES, b' ');
    assert_eq!(read_tailscale_status(&status, None)?.candidates.len(), 1);

    let address = Address::parse("x.local")?;
    let name = "n".repeat(128);
    let longest = Candidate::new(Source::Bonjour, &name, address.clone());
    assert_eq!(longest.name, name);
    let longer = Candidate::new(Source::Bonjour, &format!("{name}n"), address);
    assert_eq!(longer.name, name);
    Ok(())
}

#[test]
fn a_peer_keeps_four_addresses() -> Result<()> {
    let ips: Vec<String> = (1..=9).map(|n| format!("100.64.0.{n}")).collect();
    let status = json!({"Peer": {"a": {"DNSName": "a.tail1.ts.net.", "OS": "linux",
        "Online": true, "TailscaleIPs": ips}}});
    let report = read_tailscale_status(status.to_string().as_bytes(), None)?;
    assert_eq!(report.candidates[0].also, ips[..4]);
    Ok(())
}

#[test]
fn the_files_of_a_config_are_bounded() -> Result<()> {
    // One argument that names too many files, then many arguments.
    let files: Vec<String> = (0..40).map(|n| format!("Host f{n}\n")).collect();
    let report = read_ssh_config("Include many\n", None, &mut |_| Some(files.clone()))?;
    assert_eq!(report.candidates.len(), 32);
    assert_eq!(report.unread_includes, ["many"]);

    let text: String = (0..100).map(|n| format!("Include i{n}\n")).collect();
    let mut reads = 0;
    let report = read_ssh_config(&text, None, &mut |name| {
        reads += 1;
        Some(vec![format!("Host {name}\n")])
    })?;
    assert_eq!((reads, report.candidates.len()), (32, 32));
    assert_eq!(report.unread_includes.len(), 32);
    assert_eq!(report.unread_includes[0], "i32");
    assert_eq!(read_pasted_config(&text)?.unread_includes.len(), 32);
    Ok(())
}

#[test]
fn every_loopback_name_belongs_to_its_computer() -> Result<()> {
    let hosts = ["vm.localhost", "::ffff:127.0.0.1", "127.8.9.1", "0.0.0.0"];
    for host in hosts {
        let report = read_pasted_config(&format!("Host a\n  HostName {host}\n  Port 7\n"))?;
        assert_eq!(refused(&report), [("a", Blocked::ThisComputer)], "{host}");
    }
    let status = br#"{"Peer":{"a":{"DNSName":"vm.localhost.","OS":"linux","Online":true}}}"#;
    assert_eq!(read_tailscale_status(status, None)?.candidates, []);
    Ok(())
}

#[test]
fn what_a_jump_writes_comes_before_its_entry() -> Result<()> {
    let report = read_pasted_config(
        "Host db\n  ProxyJump ops@gate:2022\n\
         Host gate\n  HostName gate.example\n  Port 2200\n  User shin\n",
    )?;
    let jumps: Vec<String> = report.candidates[0]
        .jumps
        .iter()
        .map(Address::text)
        .collect();
    assert_eq!(jumps, ["ops@gate.example:2022"]);

    // The count comes first, whatever the rest of the list holds.
    let report = read_pasted_config("Host far\n  ProxyJump a,b,c,:0\n")?;
    assert_eq!(refused(&report), [("far", Blocked::TooManyJumps)]);
    // An entry named after a code host is one, wherever it leads.
    let report = read_pasted_config("Host github.com\n  HostName 192.0.2.4\n")?;
    assert_eq!(refused(&report), [("github.com", Blocked::CodeHost)]);
    Ok(())
}

#[test]
fn quotes_and_comments_follow_ssh() -> Result<()> {
    let report = read_pasted_config(
        "Host a\n  User dev#1 # not dev\n\
         Host \"b\\ c\" d\\ e\n",
    )?;
    assert_eq!(addresses(&report), ["dev#1@a"]);
    assert_eq!(
        refused(&report),
        [("b\\ c", Blocked::HostName), ("d e", Blocked::HostName)]
    );
    Ok(())
}

#[test]
fn a_local_name_behind_another_jump_is_another_machine() -> Result<()> {
    for host in [
        "169.254.7.7",
        "fe80::7",
        "fd00::7",
        "db.lan",
        "db.internal",
        "db.home.arpa",
        "db.local",
    ] {
        let text = format!(
            "Host a\n  HostName {host}\n  ProxyJump a.example\n\
             Host b\n  HostName {host}\n  ProxyJump b.example\n"
        );
        let found = read_pasted_config(&text)?.candidates;
        assert_eq!(suggest(&found, &[]).rows.len(), 2, "{host}");
    }
    // The same loopback port on two computers.
    for host in ["127.0.0.1", "::1", "localhost", "vm.localhost"] {
        let text = format!("Host orb\n  HostName {host}\n  Port 32222\n");
        let mut found = on("shin@studio.local", &text)?;
        found.extend(on("shin@vps.example", &text)?);
        assert_eq!(suggest(&found, &[]).rows.len(), 2, "{host}");
    }
    Ok(())
}

#[test]
fn a_full_name_is_not_taken_from_another_route() -> Result<()> {
    let studio = SshTarget::parse("shin@studio.local")?;
    let known = known_to_herdr(&["mini".to_owned()], Some(&studio));

    // `gate` resolves this `mini`, not the network that has `mini.local`.
    let mut found = on("shin@studio.local", "Host mini\n  ProxyJump gate\n")?;
    found.extend(known.clone());
    let address = Address::parse("mini.local")?;
    found.push(Candidate::new(Source::Bonjour, "mini", address));
    assert_eq!(routes(&found), ["shin@mini via shin@gate"]);

    // The other way round: 10.0.0.5 only answers behind `gate`.
    let mut found = read_pasted_config("Host mini\n  User me\n")?.candidates;
    found.extend(on(
        "shin@studio.local",
        "Host mini\n  HostName 10.0.0.5\n  ProxyJump gate\n",
    )?);
    found.extend(known);
    assert_eq!(routes(&found), ["me@mini via "]);
    Ok(())
}

#[test]
fn an_alias_with_two_meanings_joins_neither() -> Result<()> {
    let studio = SshTarget::parse("shin@studio.local")?;
    let known = known_to_herdr(&["db".to_owned()], Some(&studio));
    assert_eq!(known[0].alias.as_deref(), Some("db"));
    // With a port it is not an alias.
    let ported = known_to_herdr(&["db:2222".to_owned()], Some(&studio));
    assert_eq!(ported[0].alias, None);

    // One private address behind two jumps, or two addresses.
    for other in [
        "Host db\n  HostName 10.0.0.5\n  ProxyJump b.example\n",
        "Host db\n  HostName 10.0.0.6\n  ProxyJump a.example\n",
    ] {
        let pasted = "Host db\n  HostName 10.0.0.5\n  ProxyJump a.example\n";
        let mut found = read_pasted_config(pasted)?.candidates;
        found.extend(on("shin@vps.example", other)?);
        found.extend(known.clone());
        assert_eq!(suggest(&found, &[]).rows.len(), 3, "{other}");
    }
    Ok(())
}
