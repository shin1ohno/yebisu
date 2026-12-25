//! What a saved computer answers: the real script against a made-up home,
//! and the answer read as untrusted text.
use super::*;
use std::{
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::Command,
};

struct Home(PathBuf);

impl Home {
    fn new(name: &str) -> Self {
        let root =
            std::env::temp_dir().join(format!("yebisu-lookup-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let home = Self(root);
        home.write(".ssh/placeholder", "");
        home
    }

    fn write(&self, path: &str, text: &str) {
        let path = self.0.join(path);
        let folder = path.parent().unwrap_or(Path::new("/"));
        std::fs::create_dir_all(folder).unwrap_or_else(|e| panic!("{e}"));
        std::fs::write(path, text).unwrap_or_else(|e| panic!("{e}"));
    }

    fn program(&self, name: &str, text: &str) {
        let path = format!("bin/{name}");
        self.write(&path, text);
        let mode = std::fs::Permissions::from_mode(0o755);
        std::fs::set_permissions(self.0.join(path), mode).unwrap_or_else(|e| panic!("{e}"));
    }

    /// Runs the command a host runs.
    fn look(&self) -> Vec<u8> {
        let path = std::env::var("PATH").unwrap_or_default();
        let output = Command::new("sh")
            .args(["-c", COMMAND])
            .env_clear()
            .env("HOME", &self.0)
            .env("XDG_RUNTIME_DIR", self.0.join("run"))
            .env("PATH", format!("{}:{path}", self.0.join("bin").display()))
            .output()
            .unwrap_or_else(|e| panic!("{e}"));
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        output.stdout
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn targets(found: &Found) -> Vec<String> {
    let machines = found.candidates.iter();
    machines
        .map(|c| format!("{} {} {}", c.source.text(), c.name, c.address.text()))
        .collect()
}

const CONFIG: &str = "Include conf.d/* # hunter2\nHost web # hunter2\n  HostName web.example # hunter2\n  Port 2222\n  \
    IdentityFile ~/.ssh/secret-name\n  SetEnv TOKEN=hunter2\n\
    Host old\n  ProxyCommand secret-tool --token hunter2 %h\n\
    Host\u{3000}wide\u{3000}# hunter2\n  HostName wide.example\nMatch exec \"touch ran-hunter2\"\n  User nobody\n";

#[test]
fn a_look_finds_the_config_its_includes_and_the_tailnet() {
    let home = Home::new("all");
    home.write(".ssh/config", CONFIG);
    home.write(".ssh/conf.d/lab", "Host lab\n  User sam\n");
    home.program(
        "tailscale",
        "#!/bin/sh\necho '{\"BackendState\":\"Running\",\"User\":{\"1\":{\"LoginName\":\"hunter2\"}},\"Peer\":{\
         \"a\":{\"DNSName\":\"mini.tail1.ts.net.\",\"OS\":\"macOS\",\"Online\":true,\"TailscaleIPs\":[\"100.64.0.9\"]},\
         \"b\":{\"DNSName\":\"off.tail1.ts.net.\",\"OS\":\"linux\",\"Online\":false}}}'\n",
    );
    let output = home.look();
    let text = String::from_utf8_lossy(&output);
    for private in ["hunter2", "secret-name", "secret-tool"] {
        assert!(!text.contains(private), "{private} left the computer");
    }
    assert!(!Path::new("ran-hunter2").exists() && !home.0.join("ran-hunter2").exists());
    let found = answered("me@studio.example", "studio", &output);
    assert_eq!(
        targets(&found),
        [
            "SSH config lab sam@lab",
            "SSH config web me@web.example:2222",
            "SSH config wide me@wide.example",
            "Tailscale mini mini.tail1.ts.net",
        ]
    );
    assert!(found.notes[0].contains("Looked on studio: 4 machines"));
    let notes = found.notes.join("\n");
    assert!(
        notes.contains("Left out old: it runs a command to connect."),
        "{notes}"
    );
    assert!(notes.contains("Match rules were skipped."), "{notes}");
}

#[test]
fn a_look_lists_the_machines_of_a_running_herdr() {
    let home = Home::new("herdr");
    let folder = home.0.join("run/herdr-core");
    std::fs::create_dir_all(&folder).unwrap_or_else(|e| panic!("{e}"));
    let socket = std::os::unix::net::UnixListener::bind(folder.join("default.sock"))
        .unwrap_or_else(|e| panic!("{e}"));
    socket
        .set_nonblocking(true)
        .unwrap_or_else(|e| panic!("{e}"));
    let core = std::thread::spawn(move || {
        use std::io::{BufRead, BufReader, Write};
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        let stream = loop {
            match socket.accept() {
                Ok((stream, _)) => break stream,
                Err(_) => assert!(std::time::Instant::now() < deadline, "nobody asked"),
            }
            std::thread::sleep(Duration::from_millis(5));
        };
        stream
            .set_nonblocking(false)
            .unwrap_or_else(|e| panic!("{e}"));
        let mut asked = Vec::new();
        for line in BufReader::new(&stream).lines().map_while(Result::ok) {
            let request: Value = serde_json::from_str(&line).unwrap_or_default();
            let machines = serde_json::json!([
                {"id": "m1", "name": "lab", "host": "vm", "target": "sam@lab.example",
                 "via": false, "state": "connected", "temporary": false},
                {"id": "m2", "name": "box", "host": "vm", "target": "secret-tool --token hunter2",
                 "via": true},
                {"id": "m3", "name": "one", "host": "vm", "target": "hunter2", "via": true}, 7]);
            let result = serde_json::json!({"machines": machines, "core": {"id": "c"}});
            let answer = serde_json::json!({"id": request["id"], "result": result});
            let _ = (&stream).write_all(format!("{answer}\n").as_bytes());
            asked.push(request["method"].as_str().unwrap_or_default().to_owned());
        }
        asked
    });
    let output = home.look();
    let asked = core.join().unwrap_or_else(|_| panic!("the peer died"));
    assert_eq!(asked, ["hello", "machine.list"]);
    assert!(!String::from_utf8_lossy(&output).contains("hunter2"));
    let found = answered("me@studio.example", "studio", &output);
    assert_eq!(targets(&found), ["Herdr lab.example sam@lab.example"]);
}

/// The same with real cores of Herdr 2, each in a home of its own: one that
/// knows a machine over ssh and one over a command, and one that knows none.
/// Opt in as `core/live_core_tests.rs` says.
#[test]
#[ignore = "needs YEBISU_HERDR_CORE_TEST_BINARY, a herdr-core"]
fn live_core_names_the_machines_it_reaches_with_ssh() {
    let binary = std::env::var("YEBISU_HERDR_CORE_TEST_BINARY")
        .unwrap_or_else(|_| panic!("YEBISU_HERDR_CORE_TEST_BINARY is not set"));
    let core = |home: &Home| {
        let mut command = Command::new(&binary);
        let at = |name: &str| home.0.join(name);
        command
            .env_clear()
            .env("HOME", &home.0)
            .env("SHELL", "/bin/sh")
            .env("PATH", format!("{}:/usr/bin:/bin", at("bin").display()))
            .env("XDG_CONFIG_HOME", at("config"))
            .env("XDG_RUNTIME_DIR", at("run"))
            .env("XDG_STATE_HOME", at("state"));
        command
    };
    let [knows, lab, bare] = ["knows", "lab", "bare"].map(|name| Home::new(&format!("c{name}")));
    // What ssh does with its last argument, on a machine that is this one
    // with another home.
    lab.program(
        "herdr-core",
        &format!("#!/bin/sh\nexec '{binary}' \"$@\"\n"),
    );
    let there = lab.0.display();
    let reach = format!(
        "#!/bin/sh\nfor last; do :; done\nexec env -i HOME={there} PATH={there}/bin:/usr/bin:/bin \\\n  \
         XDG_CONFIG_HOME={there}/config XDG_RUNTIME_DIR={there}/run \\\n  \
         XDG_STATE_HOME={there}/state sh -c \"$last\"\n"
    );
    knows.program("ssh", &reach);
    for home in [&knows, &lab, &bare] {
        for folder in ["config", "run", "state"] {
            std::fs::create_dir_all(home.0.join(folder)).unwrap_or_else(|e| panic!("{e}"));
        }
    }
    let mut servers = [&knows, &bare].map(|home| {
        let child = core(home)
            .arg("serve")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
        child.unwrap_or_else(|e| panic!("serve: {e}"))
    });
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    for home in [&knows, &bare] {
        let socket = home.0.join("run/herdr-core/default.sock");
        while std::os::unix::net::UnixStream::connect(&socket).is_err() {
            assert!(std::time::Instant::now() < deadline, "no core");
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    let added = core(&knows)
        .args(["machine", "add", "sam@lab.example", "--json"])
        .output()
        .unwrap_or_else(|e| panic!("{e}"));
    let found = answered("me@studio.example", "studio", &knows.look());
    let none = answered("me@studio.example", "studio", &bare.look());
    for home in [&knows, &bare, &lab] {
        let _ = core(home).args(["server", "stop"]).output();
    }
    for server in &mut servers {
        let _ = server.wait();
    }
    assert!(
        added.status.success(),
        "{}{}",
        String::from_utf8_lossy(&added.stdout),
        String::from_utf8_lossy(&added.stderr)
    );
    assert_eq!(targets(&found), ["Herdr lab.example sam@lab.example"]);
    assert!(none.candidates.is_empty(), "{none:?}");
}

#[test]
fn a_computer_with_nothing_says_so() {
    let home = Home::new("nothing");
    let found = answered("me@studio.example", "studio", &home.look());
    assert!(found.candidates.is_empty());
    assert_eq!(found.notes, ["Looked on studio: no machines."]);
}

#[test]
fn an_answer_stays_under_the_clients_limit_and_says_what_is_missing() {
    let home = Home::new("long");
    let entries = (0..4_000).map(|n| format!("Host machine-{n}\n  HostName machine-{n}.example\n"));
    home.write(".ssh/config", &entries.take(200).collect::<String>());
    let many = (0..4_000).map(|n| format!("Host far-{n}\n  HostName far-{n}.example\n"));
    home.write(".ssh/more", &many.collect::<String>());
    let config = std::fs::read_to_string(home.0.join(".ssh/config")).unwrap_or_default();
    home.write(".ssh/config", &format!("{config}Include more\n"));
    let output = home.look();
    assert!(output.len() as u64 <= MAX_OUTPUT, "{}", output.len());
    let found = answered("me@studio.example", "studio", &output);
    assert_eq!(found.candidates.len(), 200);
    assert!(found.notes.iter().any(|note| note.contains("too long")));
    assert!(
        found
            .notes
            .iter()
            .any(|note| note.contains("1 included file"))
    );
}

#[test]
fn a_hostile_answer_makes_no_machine_and_no_odd_text() {
    for output in [
        "",
        "[]",
        "7",
        "{\"config\": 7, \"machines\": 3}",
        "not json",
    ] {
        let found = answered("me@studio.example", "studio", output.as_bytes());
        assert!(found.candidates.is_empty(), "{output}");
    }
    let output = serde_json::json!({
        "config": "Host a\u{202e}b\n  HostName -oProxyCommand=x\nHost ok\n  HostName ok.example\n",
        "machines": ["-oProxyCommand=evil", "a b", "x@y@z", "ok2.example;rm"],
    });
    let found = answered("me@studio.example", "studio", output.to_string().as_bytes());
    assert_eq!(targets(&found), ["SSH config ok me@ok.example"]);
    assert!(found.notes.iter().all(|note| !note.contains('\u{202e}')));
}

#[test]
fn a_clipboard_without_a_config_says_so() {
    for text in ["", "hello there", "https://example.com"] {
        let found = pasted(text);
        assert!(found.candidates.is_empty());
        let says = "The clipboard has no SSH config with Host entries.";
        assert_eq!(found.notes, [says], "{text}");
    }
}

#[test]
fn a_computer_without_python_is_named_as_such() {
    let status = Command::new("/bin/sh")
        .args(["-c", COMMAND])
        .env_clear()
        .env("PATH", "/nonexistent")
        .status()
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(status.code(), Some(NO_PYTHON));
}

/// The lookup's filter must not change what the Rust parser says.
fn differs(name: &str, config: &str) -> Option<String> {
    let home = Home::new(&format!("agree-{name}"));
    home.write(".ssh/config", config);
    let output = home.look();
    let report: Value = serde_json::from_slice(&output).unwrap_or_default();
    let sent = report["config"].as_str().unwrap_or_default().to_owned();
    let read = |text: &str| {
        let r = read_ssh_config(text, None, &mut |_| None).unwrap_or_else(|e| panic!("{e}"));
        let c: Vec<_> = r
            .candidates
            .iter()
            .map(|c| format!("{}={}", c.name, c.address.text()))
            .collect();
        let b: Vec<_> = r.refused.iter().map(|r| r.name.clone()).collect();
        format!("{c:?} refused {b:?}")
    };
    let (direct, looked) = (read(config), read(&sent));
    (direct != looked).then(|| format!("{name}: direct {direct}; looked {looked}; sent {sent:?}"))
}

#[test]
fn a_look_reads_a_config_as_a_paste_does() {
    let cases = [
        (
            "host-quote",
            "Host a\n HostName a.example\nHost \"b\n User root\n Port 2222\n",
        ),
        (
            "match-quote",
            "Host a\n HostName a.example\nMatch exec \"x\n User root\n",
        ),
        (
            "command-quote",
            "Host a\n HostName a.example\n ProxyCommand nc 'x\n",
        ),
        ("equals-hash", "Host a\n HostName a.example\n User x=#y\n"),
        (
            "escaped-space",
            "Host a\n HostName a.example\n User x\\ #y\n",
        ),
        ("quote-hash", "Host a\n HostName a.example\n User \"x\"#y\n"),
        (
            "wide-space",
            "Host a\u{3000}# hunter2\n HostName a.example\n",
        ),
        (
            "form-feed",
            "Host a\n HostName a.example\n # note\u{c}User root\n",
        ),
        (
            "line-sep",
            "Host a\n HostName a.example\n # note\u{2028}User root\n",
        ),
        ("old-mac", "Host a\r HostName a.example\r User root\r"),
        ("mark", "\u{feff}Host a\n HostName a.example\n"),
        (
            "quotes",
            "Host \"a\" b\n HostName 'a.example'\n User \"x\\\"y\"\n",
        ),
        ("equals", "Host=a\r\nHostName = a.example\r\nUser==x\r\n"),
        ("key-hash", "Host a\n HostName#x a.example\n User=#x\n"),
    ];
    let bad: Vec<_> = cases.iter().filter_map(|(n, c)| differs(n, c)).collect();
    assert!(bad.is_empty(), "\n{}", bad.join("\n"));
}

#[test]
fn issue_586_a_wildcard_include_is_followed_whatever_slash_the_path_has() {
    for (name, include) in [
        ("slash", "config.d/*"),
        ("backslash", "config.d\\*"),
        ("home", "~/.ssh/config.d/?0-*"),
        ("home-backslash", "~\\.ssh\\config.d\\*"),
    ] {
        let home = Home::new(&format!("include-{name}"));
        // Each file includes itself too, which ends.
        let config = format!("Include {include} config\nHost direct-box\n");
        home.write(".ssh/config", &config);
        let a = format!("Include {include}\nHost included-box\n");
        home.write(".ssh/config.d/10-a", &a);
        home.write(".ssh/config.d/20-b", "Host *.corp\n  User corp\n");
        home.write(".ssh/config.d/.40-d", "Host dot\n");
        home.write(".ssh/config.d/deep/30-c", "Host deep\n");
        let found = answered("me@studio.example", "studio", &home.look());
        let names: Vec<_> = found.candidates.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["included-box", "direct-box"], "{include}");
    }
}
