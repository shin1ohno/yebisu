//! Several sources become one list of machines, without the saved ones.
use yebisu_parity::Result;
use yebisu_parity::machines::{
    Address, Candidate, MAX_SUGGESTIONS, Source, SshTarget, Suggestions, known_to_herdr,
    read_pasted_config, read_ssh_config, read_tailscale_status, suggest,
};

fn bonjour(name: &str, address: &str) -> Result<Candidate> {
    Ok(Candidate::new(
        Source::Bonjour,
        name,
        Address::parse(address)?,
    ))
}

fn tailnet(names: &[&str]) -> Result<Vec<Candidate>> {
    let peers: Vec<String> = names
        .iter()
        .enumerate()
        .map(|(n, name)| {
            format!(
                r#""{n}":{{"DNSName":"{name}.","OS":"linux","Online":true,"TailscaleIPs":["100.64.0.{n}"]}}"#
            )
        })
        .collect();
    let status = format!(r#"{{"Peer":{{{}}}}}"#, peers.join(","));
    Ok(read_tailscale_status(status.as_bytes(), None)?.candidates)
}

fn config(text: &str) -> Result<Vec<Candidate>> {
    Ok(read_pasted_config(text)?.candidates)
}

fn strings(list: &[&str]) -> Vec<String> {
    list.iter().map(|text| (*text).to_owned()).collect()
}

/// "name address [sources]" of each row.
fn rows(list: &Suggestions) -> Vec<String> {
    list.rows
        .iter()
        .map(|row| {
            format!(
                "{} {} [{}]",
                row.name,
                row.address.text(),
                row.sources_text()
            )
        })
        .collect()
}

#[test]
fn one_machine_from_every_source_is_one_row() -> Result<()> {
    let mut found = vec![bonjour("Shin's Studio", "studio.local")?];
    found.extend(tailnet(&["studio.tail1.ts.net", "zoo.tail1.ts.net"])?);
    found.extend(config("Host work\n  HostName studio.tail1.ts.net\n")?);
    found.extend(known_to_herdr(&strings(&["shin@studio"]), None));

    let expected = [
        // The config names it, and Herdr's list knew the account.
        "work shin@studio.tail1.ts.net [SSH config · Herdr · Tailscale · Bonjour]",
        "zoo zoo.tail1.ts.net [Tailscale]",
    ];
    assert_eq!(rows(&suggest(&found, &[])), expected);
    // Reports may arrive in any order.
    found.reverse();
    assert_eq!(rows(&suggest(&found, &[])), expected);
    Ok(())
}

#[test]
fn different_machines_with_the_same_first_label_stay_apart() -> Result<()> {
    let found = config("Host web.tokyo.example\nHost web.osaka.example\nHost web.local\n")?;
    assert_eq!(suggest(&found, &[]).rows.len(), 3);

    // Two tailnets: "studio.local" could be either, so it joins neither.
    let mut found = tailnet(&["studio.tail1.ts.net", "studio.tail2.ts.net"])?;
    found.push(bonjour("studio", "studio.local")?);
    assert_eq!(suggest(&found, &[]).rows.len(), 3);

    // Another port is another server, such as a container's.
    let found = [
        bonjour("nas", "nas.local")?,
        bonjour("nas box", "nas.local:2222")?,
    ];
    assert_eq!(
        rows(&suggest(&found, &[])),
        [
            "nas nas.local [Bonjour]",
            "nas box nas.local:2222 [Bonjour]"
        ]
    );
    Ok(())
}

#[test]
fn a_private_address_behind_two_jumps_is_two_machines() -> Result<()> {
    let found = config(
        "Host db-a\n  HostName 10.0.0.5\n  ProxyJump a.example\n\
         Host db-b\n  HostName 10.0.0.5\n  ProxyJump b.example\n\
         Host db-b2\n  HostName 10.0.0.5\n  ProxyJump b.example\n\
         Host pub-a\n  HostName pub.example\n  ProxyJump a.example\n\
         Host pub-b\n  HostName pub.example\n  ProxyJump b.example\n",
    )?;
    let names: Vec<String> = suggest(&found, &[])
        .rows
        .into_iter()
        .map(|row| row.name)
        .collect();
    assert_eq!(names, ["db-a", "db-b", "pub-a"]);
    Ok(())
}

#[test]
fn a_herdr_machine_that_is_an_ssh_alias_joins_its_config_entry() -> Result<()> {
    let studio = SshTarget::parse("shin@studio.local")?;
    let vps = SshTarget::parse("shin@vps.example")?;
    let read = |text: &str, on: &SshTarget| -> Result<Vec<Candidate>> {
        Ok(read_ssh_config(text, Some(on), &mut |_| None)?.candidates)
    };
    let known = known_to_herdr(&strings(&["DB", "db"]), Some(&studio));

    let mut found = known.clone();
    found.extend(read(
        "Host db\n  HostName db.example\n  Port 2222\n",
        &studio,
    )?);
    assert_eq!(
        rows(&suggest(&found, &[])),
        ["db shin@db.example:2222 [SSH config · Herdr]"]
    );

    // A pasted config may be studio's; another computer's config is not.
    let mut other = known.clone();
    other.extend(config("Host db\n  HostName 10.9.9.9\n")?);
    assert_eq!(
        rows(&suggest(&other, &[])),
        ["db 10.9.9.9 [SSH config · Herdr]"]
    );
    let mut other = known.clone();
    other.extend(read("Host db\n  HostName 10.9.9.9\n", &vps)?);
    assert_eq!(
        rows(&suggest(&other, &[])),
        ["db db [Herdr]", "db shin@10.9.9.9 [SSH config]"]
    );

    // With both configs at hand, only studio's entry joins.
    found.extend(read("Host db\n  HostName 10.9.9.9\n", &vps)?);
    assert_eq!(
        rows(&suggest(&found, &[])),
        [
            "db shin@10.9.9.9 [SSH config]",
            "db shin@db.example:2222 [SSH config · Herdr]"
        ]
    );
    Ok(())
}

#[test]
fn aliases_that_differ_in_case_are_two_entries_as_for_ssh() -> Result<()> {
    let studio = SshTarget::parse("shin@studio.local")?;
    let text = "Host Mini\n  HostName a.example\nHost mini\n  HostName b.example\n";
    let mut found = read_ssh_config(text, Some(&studio), &mut |_| None)?.candidates;
    found.extend(known_to_herdr(&strings(&["Mini"]), Some(&studio)));
    assert_eq!(
        rows(&suggest(&found, &[])),
        [
            "Mini shin@a.example [SSH config · Herdr]",
            "mini shin@b.example [SSH config]"
        ]
    );
    Ok(())
}

#[test]
fn herdr_targets_are_read_with_the_same_grammar() -> Result<()> {
    let studio = SshTarget::parse("shin@studio.local")?;
    let targets = strings(&[
        "root@VPS.example:2222",
        "",
        "my_box",
        "ssh://x@y",
        "例え",
        "localhost",
        "vm@localhost:2222",
        "[fd7a::1]",
    ]);
    let found = known_to_herdr(&targets, Some(&studio));
    let texts: Vec<String> = found.iter().map(|c| c.address.text()).collect();
    assert_eq!(
        texts,
        ["root@vps.example:2222", "vm@localhost:2222", "[fd7a::1]"]
    );
    assert_eq!(found[1].jumps[0].text(), "shin@studio.local");
    assert_eq!(found[0].seen_on, Some(studio));
    // Without a computer to go through, a loopback name leads nowhere.
    assert_eq!(known_to_herdr(&targets, None).len(), 2);
    assert_eq!(
        known_to_herdr(&vec!["a@b".to_owned(); 5_000], None).len(),
        256
    );
    Ok(())
}

#[test]
fn saved_machines_are_hidden() -> Result<()> {
    let mut found = vec![
        bonjour("Studio", "studio.local")?,
        bonjour("nas", "nas.local")?,
    ];
    found.extend(tailnet(&["studio.tail1.ts.net", "zoo.tail1.ts.net"])?);
    let left = |saved: &[&str]| rows(&suggest(&found, &strings(saved)));

    let zoo = "zoo zoo.tail1.ts.net [Tailscale]";
    let nas = "nas nas.local [Bonjour]";
    // Any of its names or addresses hides the whole row, for any account.
    assert_eq!(left(&["anyone@Studio.local."]), [nas, zoo]);
    assert_eq!(left(&["shin@studio.tail1.ts.net"]), [nas, zoo]);
    assert_eq!(left(&["shin@100.64.0.0", "x@nas.local:22"]), [zoo]);
    // Another port, a short name or broken text hides nothing.
    assert_eq!(
        left(&[
            "shin@studio.local:2222",
            "shin@zoo",
            "nas.local",
            "",
            "壊れた"
        ])
        .len(),
        3
    );
    Ok(())
}

#[test]
fn saved_machines_do_not_use_up_the_room() -> Result<()> {
    let text: String = (0..100).map(|n| format!("Host m{n:03}\n")).collect();
    let found = config(&text)?;
    let list = suggest(&found, &[]);
    assert_eq!(list.rows.len(), MAX_SUGGESTIONS);
    assert_eq!(list.left_out, 100 - MAX_SUGGESTIONS);

    let saved: Vec<String> = (0..60).map(|n| format!("shin@m{n:03}")).collect();
    let list = suggest(&found, &saved);
    assert_eq!(list.rows.len(), 40);
    assert_eq!(list.left_out, 0);
    assert_eq!(list.rows[0].name, "m060");

    let flood = vec![bonjour("x", "x.local")?; 5_000];
    let list = suggest(&flood, &[]);
    assert_eq!((list.rows.len(), list.left_out), (1, 0));
    Ok(())
}

#[test]
fn rows_are_sorted_by_name_and_names_are_cleaned() -> Result<()> {
    let found = [
        bonjour("beta", "b.local")?,
        bonjour("Alpha", "a.local")?,
        bonjour("新", "c.local")?,
        bonjour("\u{202e}\u{7}\n", "d.local")?,
        bonjour("  ALPHA\t", "e.local")?,
        bonjour("👩‍💻", "f.local")?,
    ];
    assert_eq!(
        rows(&suggest(&found, &[])),
        [
            "Alpha a.local [Bonjour]",
            "ALPHA e.local [Bonjour]",
            "beta b.local [Bonjour]",
            "d.local d.local [Bonjour]",
            "新 c.local [Bonjour]",
            "👩‍💻 f.local [Bonjour]",
        ]
    );
    Ok(())
}

#[test]
fn a_bare_name_gives_way_to_one_that_other_networks_know() -> Result<()> {
    // Nothing on an iPad resolves a bare `mini`, but `mini.local` answers.
    let mut found = config("Host mini\n  User shin\n")?;
    found.push(bonjour("Shin's mini", "mini.local")?);
    assert_eq!(
        rows(&suggest(&found, &[])),
        ["mini shin@mini.local [SSH config · Bonjour]"]
    );
    found.extend(tailnet(&["mini.tail1.ts.net"])?);
    assert_eq!(
        rows(&suggest(&found, &[])),
        ["mini shin@mini.tail1.ts.net [SSH config · Tailscale · Bonjour]"]
    );
    // Behind a jump, the jump resolves the name.
    let mut found = config("Host mini\n  ProxyJump gate\n")?;
    found.push(bonjour("mini", "mini.local")?);
    assert_eq!(
        rows(&suggest(&found, &[])),
        ["mini mini [SSH config]", "mini mini.local [Bonjour]"]
    );
    // An alias joins two ports. The config's port stays with its own name.
    let mut found = config("Host mini\n  Port 2222\n")?;
    found.extend(known_to_herdr(&strings(&["mini"]), None));
    found.push(bonjour("mini", "mini.local")?);
    assert_eq!(
        rows(&suggest(&found, &[])),
        ["mini mini:2222 [SSH config · Herdr · Bonjour]"]
    );
    Ok(())
}

#[test]
fn an_account_somebody_wrote_beats_an_assumed_one() -> Result<()> {
    let studio = SshTarget::parse("shin@studio.local")?;
    // The config has no User, so shin is only what ssh on studio would try.
    let mut found = read_ssh_config("Host nas\n", Some(&studio), &mut |_| None)?.candidates;
    found.extend(known_to_herdr(&strings(&["admin@nas"]), Some(&studio)));
    assert_eq!(
        rows(&suggest(&found, &[])),
        ["nas admin@nas [SSH config · Herdr]"]
    );
    // One that the config writes stays.
    let text = "Host nas\n  User ops\n";
    let mut found = read_ssh_config(text, Some(&studio), &mut |_| None)?.candidates;
    found.extend(known_to_herdr(&strings(&["admin@nas"]), Some(&studio)));
    assert_eq!(
        rows(&suggest(&found, &[])),
        ["nas ops@nas [SSH config · Herdr]"]
    );
    Ok(())
}

#[test]
fn an_entry_does_not_take_the_account_of_another_entry() -> Result<()> {
    // `ssh vps` signs in with the person's own name, never as root.
    let text = "Host vps\n  HostName vps.example\n\
                Host vps-root\n  HostName vps.example\n  User root\n";
    let found = config(text)?;
    assert_eq!(
        rows(&suggest(&found, &[])),
        ["vps vps.example [SSH config]"]
    );
    // The same entry, read on the computer that has it, does say.
    let studio = SshTarget::parse("shin@studio.local")?;
    let mut both = found.clone();
    both.extend(read_ssh_config(text, Some(&studio), &mut |_| None)?.candidates);
    assert_eq!(
        rows(&suggest(&both, &[])),
        ["vps shin@vps.example [SSH config]"]
    );
    Ok(())
}

#[test]
fn a_row_knows_a_computer_to_go_through_from_any_source() -> Result<()> {
    let studio = SshTarget::parse("shin@studio.local")?;
    let status = br#"{"Peer":{"a":{"DNSName":"rack.tail1.ts.net.","OS":"linux","Online":true}}}"#;
    let mut found = config("Host rack\n  HostName rack.tail1.ts.net\n")?;
    found.extend(read_tailscale_status(status, Some(&studio))?.candidates);
    let list = suggest(&found, &[]);
    assert_eq!(list.rows.len(), 1);
    assert_eq!(list.rows[0].seen_on, Some(studio));
    Ok(())
}

#[test]
fn a_machine_behind_one_jump_is_one_row_for_any_account_of_the_jump() -> Result<()> {
    let found = config(
        "Host db\n  HostName 10.0.0.5\n  ProxyJump gate.example\n\
         Host db2\n  HostName 10.0.0.5\n  ProxyJump ops@gate.example\n",
    )?;
    assert_eq!(rows(&suggest(&found, &[])), ["db 10.0.0.5 [SSH config]"]);
    Ok(())
}

#[test]
fn a_name_is_shown_instead_of_an_address_when_one_is_known() -> Result<()> {
    let mut found = known_to_herdr(&strings(&["shin@100.64.0.0"]), None);
    found.extend(tailnet(&["rack.tail1.ts.net"])?);
    assert_eq!(
        rows(&suggest(&found, &[])),
        ["rack shin@100.64.0.0 [Herdr · Tailscale]"]
    );
    // An IPv6 address is complete as well. No other name replaces it.
    let status = br#"{"Peer":{"a":{"DNSName":"rack.tail1.ts.net.","OS":"linux","Online":true,
        "TailscaleIPs":["fd7a:115c:a1e0::5"]}}}"#;
    let mut found = known_to_herdr(&strings(&["shin@[fd7a:115c:a1e0::5]"]), None);
    found.extend(read_tailscale_status(status, None)?.candidates);
    assert_eq!(
        rows(&suggest(&found, &[])),
        ["rack shin@[fd7a:115c:a1e0::5] [Herdr · Tailscale]"]
    );
    Ok(())
}

#[test]
fn a_large_tailnet_does_not_push_out_the_other_sources() -> Result<()> {
    let names: Vec<String> = (0..MAX_SUGGESTIONS + 6)
        .map(|n| format!("a{n:03}.tail1.ts.net"))
        .collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let mut found = tailnet(&names)?;
    found.push(bonjour("b", "b.local")?);
    found.extend(config("Host work\n  HostName work.example\n")?);
    let list = suggest(&found, &[]);
    assert_eq!(list.rows.len(), MAX_SUGGESTIONS);
    assert_eq!(list.left_out, 8);
    assert_eq!(list.rows[0].name, "a000");
    let last: Vec<&str> = list.rows[61..].iter().map(|row| &*row.name).collect();
    assert_eq!(last, ["a061", "b", "work"]);
    Ok(())
}
