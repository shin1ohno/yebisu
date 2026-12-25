use super::*;
use serde_json::json;

fn output(machines: &str, tailnet: &str) -> Vec<u8> {
    format!("Welcome!\n\0{MACHINES}\0{machines}\0{TAILNET}\0{tailnet}\0{END}\0").into_bytes()
}

fn rows(found: &[Suggestion]) -> Vec<(&str, &Reach, Option<bool>)> {
    found
        .iter()
        .map(|row| (row.name.as_str(), &row.reach, row.online))
        .collect()
}

fn ssh(address: &str) -> Reach {
    Reach::Ssh(address.into())
}

fn through(machine: &str) -> Reach {
    Reach::Through(machine.into())
}

#[test]
fn issue_1761_a_wsl_distro_is_opened_through_its_host_and_never_dialed() {
    let list = json!({"machines": [
        {"name": "ubuntu", "target": "wsl.exe -d Ubuntu -e sh -c", "via": true, "state": "connected"},
        {"name": "plain", "target": "me@looks-like-ssh", "via": true, "state": "unreachable"},
        {"name": "box", "target": "me@box", "via": false, "state": "connected"},
        {"name": "desk", "target": "home:9f", "network": true, "state": "connected"},
        {"name": "work", "target": "me@work.lan:2222"},
        {"name": "job-7", "target": "me@job", "temporary": true},
        {"name": "a/b", "target": "me@c"},
        {"name": "", "target": "me@d"},
        {"name": "xob\u{202e}", "target": "sh", "via": true},
    ]});
    let saved = ["old@work.lan:2222".to_owned()];
    let found = parse(&output(&list.to_string(), ""), &saved);
    assert_eq!(
        rows(&found),
        [
            ("ubuntu", &through("ubuntu"), Some(true)),
            ("plain", &through("plain"), Some(false)),
            ("box", &ssh("me@box"), Some(true)),
            ("desk", &through("desk"), Some(true)),
        ]
    );
}

fn tailnet(state: &str) -> String {
    let peer = |name: &str, ip: &str, online: bool, os: &str| {
        json!({"HostName": name, "DNSName": format!("{name}.tail1.ts.net."),
            "TailscaleIPs": ["fd7a:115c:a1e0::1", ip], "Online": online, "OS": os})
    };
    json!({
        "BackendState": state,
        "Self": peer("pro-dev", "100.64.0.1", true, "linux"),
        "Peer": {
            "a": peer("old-mini", "100.64.0.9", false, "macOS"),
            "b": peer("work-pro", "100.64.0.7", true, "macOS"),
            "c": peer("my-ipad", "100.64.0.8", true, "iOS"),
            "d": peer("evil", "192.0.2.1", true, "linux"),
        },
    })
    .to_string()
}

#[test]
fn issue_1380_a_tailnets_machines_are_offered_with_their_state() {
    let found = parse(&output("", &tailnet("Running")), &[]);
    assert_eq!(
        rows(&found),
        [
            ("work-pro", &ssh("100.64.0.7"), Some(true)),
            ("old-mini", &ssh("100.64.0.9"), Some(false)),
        ]
    );
    // Saved under any of its names, a machine is not offered again.
    for known in ["me@100.64.0.7", "me@work-pro.tail1.ts.net", "me@Work-Pro"] {
        let found = parse(&output("", &tailnet("Running")), &[known.to_owned()]);
        assert_eq!(rows(&found).len(), 1, "{known}");
    }
    for nothing in [
        String::new(),
        "{\"BackendState\":\"Run".into(),
        tailnet("Stopped"),
    ] {
        assert!(parse(&output("", &nothing), &[]).is_empty(), "{nothing}");
    }
}

#[test]
fn a_host_cannot_fill_the_sheet_or_draw_controls() {
    let many = (0..500)
        .map(|n| json!({"name": format!("m{n}"), "target": format!("me@h{n}")}))
        .collect::<Vec<_>>();
    let list = json!({"machines": many}).to_string();
    assert_eq!(parse(&output(&list, ""), &[]).len(), MOST);
    let peer = json!({"BackendState": "Running", "Peer": {"a": {
        "HostName": "\u{1b}[31mred\u{202e}\n", "TailscaleIPs": ["100.64.0.2"]}}});
    let found = parse(&output("", &peer.to_string()), &[]);
    assert_eq!(rows(&found), [("red", &ssh("100.64.0.2"), None)]);
    assert!(parse(b"", &[]).is_empty());
}

/// The real script against stand-ins for `hc` and `tailscale`, whatever else
/// the host prints; a host with neither suggests nothing.
#[cfg(unix)]
#[test]
fn the_script_asks_the_connected_session_and_tailscale() {
    use std::{fs, os::unix::fs::PermissionsExt as _, process::Command};
    let home = std::env::temp_dir().join(format!("yebisu-suggest-{}", std::process::id()));
    let _ = fs::remove_dir_all(&home);
    let bin = home.join(".local/bin");
    let run = |session: Option<&str>| {
        let script = script(session).unwrap_or_else(|e| panic!("{e}"));
        let path = format!("{}:/usr/bin:/bin", bin.display());
        Command::new("/bin/sh")
            .args(["-c", &script])
            .env_clear()
            .env("HOME", &home)
            .env("SHELL", "")
            .env("PATH", path)
            .output()
            .map(|output| output.stdout)
            .unwrap_or_else(|e| panic!("{e}"))
    };
    assert!(parse(&run(Some("space-1")), &[]).is_empty());
    let made = fs::create_dir_all(&bin).and_then(|()| {
        let hc = "#!/bin/sh\n[ \"$*\" = 'machine ls --json' ] || exit 1\nprintf '{\"machines\":[{\"name\":\"%s\",\"target\":\"x\",\"via\":true}]}' \"$HC_SESSION\"\n";
        for (name, body) in [
            ("hc", hc.to_owned()),
            ("tailscale", format!("#!/bin/sh\ncat <<'E'\n{}\nE\n", tailnet("Running"))),
        ] {
            fs::write(bin.join(name), body)?;
            fs::set_permissions(bin.join(name), fs::Permissions::from_mode(0o755))?;
        }
        Ok(())
    });
    assert!(made.is_ok(), "{made:?}");
    let found = parse(&run(Some("space-1")), &[]);
    assert_eq!(
        found[0].reach,
        through("space-1"),
        "the session that is connected"
    );
    assert_eq!(found.len(), 3);
    assert_eq!(
        parse(&run(None), &[]).len(),
        2,
        "no Herdr 2 connection, no hc"
    );
    let _ = fs::remove_dir_all(home);
}
