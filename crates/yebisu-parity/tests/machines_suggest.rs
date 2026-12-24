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
