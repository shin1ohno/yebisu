//! Reading an OpenSSH client configuration into machines.
use yebisu_parity::machines::{
    Blocked, Candidate, ConfigReport, MAX_ALIASES, MAX_CONFIG_BYTES, SshTarget, read_pasted_config,
    read_ssh_config,
};
use yebisu_parity::{Error, Result};

/// (name, address, jumps) of each machine that can be used.
fn rows(report: &ConfigReport) -> Vec<(&str, String, String)> {
    report
        .candidates
        .iter()
        .map(|found| (found.name.as_str(), found.address.text(), jumps(found)))
        .collect()
}

fn jumps(found: &Candidate) -> String {
    let hops: Vec<String> = found.jumps.iter().map(|hop| hop.text()).collect();
    hops.join(",")
}

fn refused(report: &ConfigReport) -> Vec<(&str, Blocked)> {
    report
        .refused
        .iter()
        .map(|entry| (entry.name.as_str(), entry.why))
        .collect()
}

fn row(name: &'static str, address: &str, jumps: &str) -> (&'static str, String, String) {
    (name, address.to_owned(), jumps.to_owned())
}

/// Read on `shin@studio.local`, with the files it may include.
fn on_studio(text: &str, files: &[(&str, &[&str])]) -> Result<ConfigReport> {
    let studio = SshTarget::parse("shin@studio.local")?;
    read_ssh_config(text, Some(&studio), &mut |name| {
        files
            .iter()
            .find(|(file, _)| *file == name)
            .map(|(_, texts)| texts.iter().map(|text| (*text).to_owned()).collect())
    })
}

#[test]
fn the_first_value_wins_and_a_wildcard_block_supplies_the_rest() -> Result<()> {
    let report = read_pasted_config(
        "Host mini\n  HostName mini.tail1.ts.net\n  HostName ignored.example\n  Port 2222\n\n\
         Host nas\n  User admin\n\
         Host *\n  User shin\n  Port 2200\n",
    )?;
    assert_eq!(
        rows(&report),
        [
            row("mini", "shin@mini.tail1.ts.net:2222", ""),
            row("nas", "admin@nas:2200", ""),
        ]
    );
    // The other way round, the wildcard block comes first and wins.
    let report = read_pasted_config("User all\nHost nas\n  User admin\n")?;
    assert_eq!(rows(&report), [row("nas", "all@nas", "")]);
    Ok(())
}

#[test]
fn the_syntax_openssh_reads_is_read() -> Result<()> {
    let report = read_pasted_config(
        "\u{feff}# my machines\r\n\
         \thOsT = \"box one\" box2 !bad web* # the lab\r\n\
         \u{3000}HostName=%h.example\r\n\
         User='sh in'\r\n\
         Host box2\r\n  User \"shin\"\r\n  port 0022\r\n",
    )?;
    // A pattern names no machine, and a name with a space is no host name.
    assert_eq!(rows(&report), []);
    assert_eq!(
        refused(&report),
        [("box one", Blocked::HostName), ("box2", Blocked::User)]
    );

    let report = read_pasted_config("Host lab\nHostName %h.exam%%ple\nHost lab2\nHostName %n\n")?;
    assert_eq!(
        refused(&report),
        [("lab", Blocked::HostName), ("lab2", Blocked::HostName)]
    );
    let report = read_pasted_config("Host lab\n  HostName %h.example\n  User dom\\me\n")?;
    assert_eq!(rows(&report), [row("lab", "dom\\me@lab.example", "")]);
    Ok(())
}

#[test]
fn patterns_and_negations_choose_the_block() -> Result<()> {
    let report = read_pasted_config(
        "Host dev-1 dev-22 prod-1\n\
         Host dev-? !dev-9\n  User one\n\
         Host *-* !prod-*\n  User many\n\
         Host PROD-1\n  User wrong-case\n",
    )?;
    assert_eq!(
        rows(&report),
        [
            row("dev-1", "one@dev-1", ""),
            row("dev-22", "many@dev-22", ""),
            row("prod-1", "prod-1", ""),
            row("PROD-1", "many@prod-1", ""),
        ]
    );
    Ok(())
}

#[test]
fn names_may_be_japanese_or_hostile() -> Result<()> {
    let long = "長".repeat(500);
    let report = read_pasted_config(&format!(
        "Host 自宅のMac\n  HostName 192.168.1.5\n  User shin\n\
         Host 🏠\n  HostName home.example\n\
         Host evil\u{202e}gnp.exe\u{200b}\n  HostName evil.example\n\
         Host {long}\n  HostName long.example\n\
         Host \u{200b}\u{2066}\n  HostName blank.example\n\
         Host 例え.jp\n",
    ))?;
    let names: Vec<&str> = report.candidates.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "自宅のMac",
            "🏠",
            "evilgnp.exe",
            // 128 bytes at most, never half a character.
            "長".repeat(42).as_str(),
            // Nothing visible is left, so the address names the row.
            "blank.example",
        ]
    );
    assert_eq!(report.candidates[0].address.text(), "shin@192.168.1.5");
    assert_eq!(refused(&report), [("例え.jp", Blocked::HostName)]);
    Ok(())
}

#[test]
fn a_proxy_jump_becomes_the_route() -> Result<()> {
    let report = read_pasted_config(
        "Host bastion\n  HostName Bastion.example\n  Port 2222\n  User jump\n\
         Host inner\n  ProxyJump bastion\n\
         Host db\n  HostName 10.0.0.5\n  ProxyJump inner,ops@relay_1:2022\n\
         Host relay_1\n  HostName relay.example\n\
         Host v6\n  ProxyJump ssh://ops@[2001:DB8::1]:2200/\n\
         Host direct\n  ProxyJump none\n\
         Host *\n  User shin\n  ProxyJump bastion\n",
    )?;
    assert_eq!(
        rows(&report),
        [
            // A machine is never its own jump.
            row("bastion", "jump@bastion.example:2222", ""),
            row("inner", "shin@inner", "jump@bastion.example:2222"),
            // The first jump follows its own configuration, as ssh does.
            row(
                "db",
                "shin@10.0.0.5",
                "jump@bastion.example:2222,shin@inner,ops@relay.example:2022"
            ),
            row("relay_1", "shin@relay.example", "jump@bastion.example:2222"),
            // `Host *` counts for the first jump as well.
            row(
                "v6",
                "shin@v6",
                "jump@bastion.example:2222,ops@[2001:db8::1]:2200"
            ),
            row("direct", "shin@direct", ""),
        ]
    );
    Ok(())
}

#[test]
fn routes_yebisu_cannot_follow_are_refused_with_the_reason() -> Result<()> {
    let report = read_pasted_config(
        "Host cf\n  ProxyCommand cloudflared access ssh --hostname %h\n  ProxyJump late\n\
         Host behind-cf\n  ProxyJump cf\n\
         Host four\n  ProxyJump a,b,c,d\n\
         Host ping\n  ProxyJump pong\n\
         Host pong\n  ProxyJump ping\n\
         Host tokens\n  ProxyJump %h-jump\n\
         Host bad-hop\n  ProxyJump a:0\n\
         Host spaced\n  ProxyJump a, b\n\
         Host late\n  ProxyJump none\n  ProxyCommand nc %h %p\n\
         Host early\n  ProxyJump a\n  ProxyCommand nc %h %p\n\
         Host plain\n  ProxyCommand none\n  ProxyJump a\n",
    )?;
    assert_eq!(
        refused(&report),
        [
            ("cf", Blocked::ProxyCommand),
            ("behind-cf", Blocked::ProxyCommand),
            ("four", Blocked::TooManyJumps),
            ("ping", Blocked::TooManyJumps),
            ("pong", Blocked::TooManyJumps),
            ("tokens", Blocked::Jump),
            ("bad-hop", Blocked::Jump),
            ("spaced", Blocked::Jump),
            ("late", Blocked::ProxyCommand),
        ]
    );
    assert_eq!(
        rows(&report),
        [row("early", "early", "a"), row("plain", "plain", "")]
    );
    for (_, why) in refused(&report) {
        assert!(!why.text().is_empty());
    }
    Ok(())
}

#[test]
fn code_hosts_are_not_machines() -> Result<()> {
    let report = read_pasted_config(
        "Host github.com\nHost gh\n  HostName ssh.github.com\n  Port 443\n\
         Host work\n  HostName GitLab.com.\n\
         Host forge\n  HostName git.corp.example\n  User git\n\
         Host mygithub.com\n",
    )?;
    assert_eq!(
        refused(&report),
        [
            ("github.com", Blocked::CodeHost),
            ("gh", Blocked::CodeHost),
            ("work", Blocked::CodeHost),
            ("forge", Blocked::CodeHost),
        ]
    );
    assert_eq!(rows(&report), [row("mygithub.com", "mygithub.com", "")]);
    Ok(())
}

#[test]
fn a_loopback_name_is_reached_through_the_computer_that_has_it() -> Result<()> {
    let text = "Host orb\n  HostName 127.0.0.1\n  Port 32222\n  User default\n\
                Host lima\n  HostName localhost\n  Port 60022\n\
                Host six\n  HostName ::1\n  Port 7\n\
                Host far\n  HostName localhost\n  Port 2222\n  ProxyJump vps.example\n\
                Host me\n  HostName localhost\n";
    let pasted = read_pasted_config(text)?;
    assert_eq!(rows(&pasted), [row("far", "localhost:2222", "vps.example")]);
    assert_eq!(
        refused(&pasted),
        [
            ("orb", Blocked::ThisComputer),
            ("lima", Blocked::ThisComputer),
            ("six", Blocked::ThisComputer),
            ("me", Blocked::ThisComputer),
        ]
    );

    let looked_up = on_studio(text, &[])?;
    assert_eq!(
        rows(&looked_up),
        [
            row("orb", "default@127.0.0.1:32222", "shin@studio.local"),
            row("lima", "shin@localhost:60022", "shin@studio.local"),
            row("six", "shin@[::1]:7", "shin@studio.local"),
            row("far", "shin@localhost:2222", "shin@vps.example"),
        ]
    );
    // Its own SSH port is the computer itself, which is already saved.
    assert_eq!(refused(&looked_up), [("me", Blocked::ThisComputer)]);
    Ok(())
}

#[test]
fn a_user_is_known_only_when_the_file_or_its_computer_says_so() -> Result<()> {
    let text = "Host a\nHost b\n  User ${USER}\nHost c\n  User %u\nHost d\n  User 新\n";
    let pasted = read_pasted_config(text)?;
    assert_eq!(
        rows(&pasted),
        [row("a", "a", ""), row("b", "b", ""), row("c", "c", "")]
    );
    assert_eq!(refused(&pasted), [("d", Blocked::User)]);
    // Without User, ssh on studio signs in with studio's own account name.
    let looked_up = on_studio(text, &[])?;
    assert_eq!(
        rows(&looked_up),
        [row("a", "shin@a", ""), row("b", "b", ""), row("c", "c", "")]
    );
    assert_eq!(
        looked_up.candidates[0].seen_on,
        Some(SshTarget::parse("shin@studio.local")?)
    );
    Ok(())
}

#[test]
fn a_host_key_alias_is_kept_when_yebisu_can_pin_it() -> Result<()> {
    let report = read_pasted_config(
        "Host a\n  HostKeyAlias Work-Pro.home.local.\n\
         Host b\n  HostKeyAlias b\n\
         Host c\n  HostKeyAlias my_key\n\
         Host d\n  Port 2222\n  HostKeyAlias d\n",
    )?;
    let aliases: Vec<Option<&str>> = report
        .candidates
        .iter()
        .map(|found| found.key_alias.as_deref())
        .collect();
    // b's alias is already the name its key is pinned under; d's is not.
    assert_eq!(
        aliases,
        [Some("work-pro.home.local"), None, None, Some("d")]
    );
    Ok(())
}

#[test]
fn match_blocks_are_counted_not_guessed() -> Result<()> {
    let report = read_pasted_config(
        "Host a\n  Port 2201\n\
         Match host a exec \"touch /tmp/x\"\n  User wrong\n  HostName wrong.example\n\
         Match all\n  User shin\n\
         Match user root\n  Port 1\n\
         Host b\n",
    )?;
    assert_eq!(report.skipped_matches, 2);
    assert_eq!(
        rows(&report),
        [row("a", "shin@a:2201", ""), row("b", "shin@b", "")]
    );
    Ok(())
}

#[test]
fn includes_are_followed_when_the_caller_has_the_files() -> Result<()> {
    let text = "Include config.d/*.conf missing.conf empty.d/*\n\
                Host outer\n  Include outer-only.conf\n  User after\n\
                Host *\n  User all\n";
    let files: &[(&str, &[&str])] = &[
        (
            "config.d/*.conf",
            &["Host lab\n  HostName lab.example\n", "Host rack\n"],
        ),
        ("empty.d/*", &[]),
        // Inside `Host outer`: its own values count for outer only, and its
        // Host lines name nothing that is not outer too.
        (
            "outer-only.conf",
            &["Port 2222\nHost nested outer\n  HostName outer.example\n"],
        ),
    ];
    let report = on_studio(text, files)?;
    assert_eq!(
        rows(&report),
        [
            row("lab", "all@lab.example", ""),
            row("rack", "all@rack", ""),
            row("outer", "after@outer.example:2222", ""),
        ]
    );
    assert_eq!(report.unread_includes, ["missing.conf"]);

    // Pasted text has no files at all.
    let pasted = read_pasted_config(text)?;
    assert_eq!(rows(&pasted), [row("outer", "after@outer", "")]);
    assert_eq!(
        pasted.unread_includes,
        [
            "config.d/*.conf",
            "missing.conf",
            "empty.d/*",
            "outer-only.conf"
        ]
    );
    Ok(())
}

#[test]
fn includes_that_loop_or_grow_stop() -> Result<()> {
    let mut reads = 0;
    let report = read_ssh_config("Include self\nHost end\n", None, &mut |_| {
        reads += 1;
        Some(vec!["Include self\nHost again\n".to_owned()])
    })?;
    assert_eq!(
        rows(&report),
        [row("again", "again", ""), row("end", "end", "")]
    );
    assert_eq!(report.unread_includes, ["self"]);
    assert_eq!(reads, 16);

    let big = "#".repeat(MAX_CONFIG_BYTES - 40);
    let mut reads = 0;
    let report = read_ssh_config("Include big other\nHost end\n", None, &mut |_| {
        reads += 1;
        Some(vec![big.clone(); 3])
    })?;
    assert_eq!(rows(&report), [row("end", "end", "")]);
    assert_eq!(report.unread_includes, ["big", "other"]);
    assert_eq!(reads, 2);
    Ok(())
}

#[test]
fn unreadable_lines_are_counted() -> Result<()> {
    let report = read_pasted_config(
        "Host a\n  HostName\n  Port ssh\n  Port 0\n  Port 70000\n  User \"open\n  Port 2222\n\
         Host\nこんにちは\n<html>\n",
    )?;
    assert_eq!(rows(&report), [row("a", "a:2222", "")]);
    // HostName, three ports, an open quote and an empty Host.
    assert_eq!(report.skipped_lines, 6);

    for text in [
        "",
        "\n\n",
        "\u{0}\u{1}",
        "= = =",
        "\"",
        "Host \"\"",
        "Host !x *",
    ] {
        let report = read_pasted_config(text)?;
        assert!(report.candidates.is_empty(), "{text:?}");
        assert!(report.refused.is_empty(), "{text:?}");
    }
    Ok(())
}

#[test]
fn size_count_and_work_are_bounded() -> Result<()> {
    assert_eq!(
        read_pasted_config(&"x".repeat(MAX_CONFIG_BYTES + 1)),
        Err(Error::TooLarge {
            what: "the SSH config",
            limit: MAX_CONFIG_BYTES
        })
    );
    let many: String = (0..MAX_ALIASES + 10)
        .map(|n| format!("Host m{n} m{n}\n"))
        .collect();
    let report = read_pasted_config(&many)?;
    assert_eq!(report.candidates.len(), MAX_ALIASES);
    assert_eq!(report.left_out, 10);

    // Patterns built to backtrack: refused, not run to the end.
    let name = "a".repeat(250);
    let names: String = (0..200).map(|n| format!("Host {name}{n}\n")).collect();
    let patterns = format!("Host *{}b\n  User x\n", "a".repeat(125)).repeat(700);
    assert!(matches!(
        read_pasted_config(&format!("{names}{patterns}")),
        Err(Error::TooLarge { .. })
    ));
    Ok(())
}

#[test]
fn lines_may_end_as_notes_and_old_editors_end_them() -> Result<()> {
    // A soft return in Notes is U+2028; other apps paste U+2029 or a bare CR.
    for end in ["\n", "\r\n", "\r", "\u{2028}", "\u{2029}"] {
        let text = ["Host mini", "  HostName mini.local", "  User shin", ""].join(end);
        let report = read_pasted_config(&text)?;
        assert_eq!(
            rows(&report),
            [row("mini", "shin@mini.local", "")],
            "{end:?}"
        );
        assert_eq!(report.skipped_lines, 0, "{end:?}");
    }
    Ok(())
}

#[test]
fn a_jump_keeps_the_jumps_before_it() -> Result<()> {
    // `inner` is on its own route. ssh still goes through `outer` to it.
    let report = read_pasted_config(
        "Host outer\n  HostName outer.example\n\
         Host inner\n  HostName 10.0.0.2\n\
         Host db\n\
         Host * !outer\n  ProxyJump outer,inner\n",
    )?;
    assert_eq!(
        rows(&report),
        [
            row("outer", "outer.example", ""),
            row("inner", "10.0.0.2", "outer.example"),
            row("db", "db", "outer.example,10.0.0.2"),
        ]
    );
    Ok(())
}

#[test]
fn a_route_through_one_machine_twice_is_refused() -> Result<()> {
    // herdr_ssh refuses a route that names one host and port twice, also
    // under two names or accounts.
    let report = read_pasted_config(
        "Host twice\n  ProxyJump a,b\n\
         Host a\n  ProxyJump b\n\
         Host same\n  ProxyJump c,root@C.:22\n\
         Host back\n  HostName 10.0.0.9\n  ProxyJump side\n\
         Host side\n  ProxyJump front\n\
         Host front\n  HostName 10.0.0.9\n\
         Host ports\n  ProxyJump c,c:2222\n",
    )?;
    assert_eq!(
        refused(&report),
        [
            ("twice", Blocked::TooManyJumps),
            ("same", Blocked::TooManyJumps),
            ("back", Blocked::TooManyJumps),
        ]
    );
    assert_eq!(report.candidates.len(), 4);
    assert!(Blocked::TooManyJumps.text().contains("twice"));

    // The computer that has the file is put first on the way to its own
    // loopback, so it cannot come later as well.
    let report = on_studio(
        "Host odd\n  ProxyJump lo,studio.local\nHost lo\n  HostName ::1\n  Port 7\n",
        &[],
    )?;
    assert_eq!(refused(&report), [("odd", Blocked::TooManyJumps)]);
    Ok(())
}
