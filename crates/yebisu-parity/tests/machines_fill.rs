//! What a tap on a suggested machine puts in the Add host form.
use yebisu_parity::Result;
use yebisu_parity::machines::{
    Address, Candidate, Filled, Source, SshTarget, Suggestion, fill, fill_through,
    read_pasted_config, read_ssh_config, suggest,
};

fn strings(list: &[&str]) -> Vec<String> {
    list.iter().map(|text| (*text).to_owned()).collect()
}

/// The row of the last entry in `text`.
fn from_config(text: &str, seen_on: Option<&str>) -> Result<Suggestion> {
    let seen_on = seen_on.map(SshTarget::parse).transpose()?;
    let report = read_ssh_config(text, seen_on.as_ref(), &mut |_| None)?;
    last(&report.candidates)
}

fn last(candidates: &[Candidate]) -> Result<Suggestion> {
    let only = &candidates[candidates.len() - 1..];
    suggest(only, &[])
        .rows
        .pop()
        .ok_or(yebisu_parity::Error::Missing("the row"))
}

#[test]
fn a_complete_row_needs_nothing_typed() -> Result<()> {
    let row = from_config(
        "Host 自宅\n  HostName mini.tail1.ts.net\n  User shin\n  Port 2222\n",
        None,
    )?;
    let filled = fill(&row, "", &[]);
    assert_eq!(
        filled,
        Filled {
            host: "shin@mini.tail1.ts.net:2222".to_owned(),
            name: "自宅".to_owned(),
            options: String::new(),
            needs_user: false,
            missing_jumps: Vec::new(),
        }
    );
    assert!(filled.ready());
    // The row's own account wins over one left from an earlier tap.
    assert_eq!(fill(&row, "root@old.local", &[]).host, filled.host);
    Ok(())
}

#[test]
fn a_typed_user_is_kept_when_the_row_has_none() -> Result<()> {
    let row = last(&[Candidate::new(
        Source::Bonjour,
        "Studio",
        Address::parse("studio.local")?,
    )])?;
    for (typed, host) in [
        ("shin@", "shin@studio.local"),
        ("  shin@old.local:99 ", "shin@studio.local"),
        ("", "studio.local"),
        ("shin", "studio.local"),
        ("@", "studio.local"),
        ("-bad@x", "studio.local"),
        ("新@x", "studio.local"),
        ("a b@x", "studio.local"),
    ] {
        let filled = fill(&row, typed, &[]);
        assert_eq!(filled.host, host, "{typed:?}");
        assert_eq!(filled.needs_user, !host.contains('@'), "{typed:?}");
        assert_eq!(filled.ready(), host.contains('@'), "{typed:?}");
    }
    let huge = format!("{}@x", "u".repeat(1_000_000));
    assert_eq!(fill(&row, &huge, &[]).host, "studio.local");

    let six = last(&[Candidate::new(
        Source::Bonjour,
        "",
        Address::parse("[::2]:22")?,
    )])?;
    assert_eq!(fill(&six, "shin@x", &[]).host, "shin@[::2]");
    assert_eq!(fill(&six, "shin@x", &[]).name, "::2");
    Ok(())
}

#[test]
fn jumps_and_the_key_alias_become_ssh_options() -> Result<()> {
    let text = "Host db\n  HostName 10.0.0.5\n  User shin\n  HostKeyAlias db.work\n\
                \x20 ProxyJump ops@bastion.example:2222,inner.example\n";
    let row = from_config(text, None)?;

    // Nothing saved: the form shows what is missing, in order.
    let filled = fill(&row, "", &[]);
    assert_eq!(
        filled.options,
        "-J ops@bastion.example:2222,inner.example -o HostKeyAlias=db.work"
    );
    assert_eq!(
        filled.missing_jumps,
        ["ops@bastion.example:2222", "inner.example"]
    );
    assert!(!filled.ready());

    // A saved host at the same place supplies the account.
    let saved = strings(&[
        "ops@Bastion.example:2222",
        "root@bastion.example:2222",
        "shin@inner.example",
        "broken",
    ]);
    let filled = fill(&row, "", &saved);
    assert_eq!(
        filled.options,
        "-J ops@bastion.example:2222,shin@inner.example -o HostKeyAlias=db.work"
    );
    assert!(filled.missing_jumps.is_empty());
    assert!(filled.ready());

    // Two accounts at that place: yebisu does not choose one.
    let saved = strings(&[
        "a@inner.example",
        "b@inner.example",
        "me@bastion.example:2222",
    ]);
    let filled = fill(&row, "", &saved);
    assert_eq!(filled.missing_jumps, ["inner.example"]);
    assert_eq!(
        filled.options,
        "-J me@bastion.example:2222,inner.example -o HostKeyAlias=db.work"
    );
    Ok(())
}

#[test]
fn a_row_can_go_through_the_computer_that_listed_it() -> Result<()> {
    let saved = strings(&["shin@studio.local"]);
    let row = from_config("Host nas\n  User admin\n", Some("shin@studio.local"))?;
    assert_eq!(fill(&row, "", &saved).options, "");
    let through = fill_through(&row, "", &saved).ok_or(yebisu_parity::Error::Missing("a route"))?;
    assert_eq!(through.host, "admin@nas");
    assert_eq!(through.options, "-J shin@studio.local");
    assert!(through.ready());

    // Already the first jump, the computer itself, a full route, or pasted.
    for (text, seen_on) in [
        (
            "Host vm\n  HostName localhost\n  Port 2222\n",
            Some("shin@studio.local"),
        ),
        (
            "Host s\n  HostName studio.local\n",
            Some("shin@studio.local"),
        ),
        ("Host d\n  ProxyJump a,b,c\n", Some("shin@studio.local")),
        ("Host nas\n", None),
    ] {
        let row = from_config(text, seen_on)?;
        assert_eq!(fill_through(&row, "", &saved), None, "{text}");
    }
    Ok(())
}

#[test]
fn a_pasted_config_goes_from_text_to_a_ready_form() -> Result<()> {
    let report = read_pasted_config("Host mini\n  HostName mini.local\n  User shin\n")?;
    let list = suggest(&report.candidates, &[]);
    let filled = fill(&list.rows[0], "", &[]);
    assert_eq!(
        (filled.host.as_str(), filled.name.as_str()),
        ("shin@mini.local", "mini")
    );
    assert!(filled.ready());
    Ok(())
}
