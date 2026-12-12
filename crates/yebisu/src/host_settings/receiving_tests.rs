//! The actual adapter, collector, reader and SSH client against two private
//! receivers (security-plan-2 section 6). Opt-in: `P15_RECEIVING=1 cargo test
//! -- --ignored receiving`; a plain `cargo test` never starts an sshd.
use super::{
    ConfigPath, Error, FileState, KnownSettings, State,
    authority::{Owner, ReaderProfile, Retained},
    collector::{Connector, SshConnector, collect},
    command::{command, command_with},
    receiving_support::{self, Peer, Tree, counted_key, enabled, hex, oracle},
    service::{Service, Status},
    test_support::{leaked_owner, selection, software_key},
};
use std::{
    fs,
    os::unix::fs::{PermissionsExt as _, symlink},
    process::Command,
    sync::{Arc, atomic::AtomicBool},
    time::{Duration, Instant},
};

const GENERATION: u64 = 5;
const GATE: &str = "set P15_RECEIVING=1 to start private sshd receivers";

struct Rig {
    peer: Peer,
    owner: &'static Owner,
    service: Service,
}

fn rig(name: &str, seed: u8) -> Result<Rig, String> {
    rig_keyed(name, counted_key(seed, Duration::ZERO)?)
}

fn rig_keyed(
    name: &str,
    (key, signer): (herdr_ssh::ClientKey, receiving_support::SignerCount),
) -> Result<Rig, String> {
    let mut peer = Peer::start(name, &key)?;
    peer.signer = Some(signer);
    let owner = leaked_owner();
    owner.retain(Retained {
        host: peer.host.clone(),
        resolved: crate::host_settings::test_support::direct(
            peer.target.clone(),
            peer.pins.clone(),
        ),
        key,
        credential_revision: 0,
        trust_revision: 0,
    });
    if !owner.bind(&peer.host, GENERATION) {
        return Err("bind refused".into());
    }
    let service = Service::new(owner, Arc::new(SshConnector));
    Ok(Rig {
        peer,
        owner,
        service,
    })
}

impl Rig {
    fn path(&self, relative: &str) -> String {
        self.peer.files().join(relative).display().to_string()
    }

    fn select(&self, path: &str) -> Result<(), String> {
        self.owner
            .select(selection(&self.peer.host, Some(path), true))
            .map(|_| ())
            .map_err(|error| format!("{error:?}"))
    }

    fn expected(&self, path: &str) -> Result<String, String> {
        let path = ConfigPath::new(path).map_err(|error| format!("{error:?}"))?;
        Ok(hex(&command(&path).map_err(|error| format!("{error:?}"))?))
    }

    /// One read of `path` through the real service, to its end.
    fn read(&self, path: &str) -> Result<FileState, String> {
        self.select(path)?;
        self.service.begin(GENERATION, Instant::now());
        let status = settle(&self.service);
        match (status.unavailable, status.state) {
            (Some(error), _) => Err(format!("unavailable: {error:?}")),
            (None, State::Finished(snapshot)) => Ok(snapshot.file),
            (None, _) => Err("not finished".into()),
        }
    }
}

/// To the end of a read: the total deadline is 20 s, plus the teardown.
fn settle(service: &Service) -> Status {
    let until = Instant::now() + Duration::from_secs(60);
    loop {
        let status = service.status(Instant::now());
        if status.unavailable.is_some() || matches!(status.state, State::Finished(_)) {
            return status;
        }
        assert!(Instant::now() < until, "the read never ended: {status:?}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn write(rig: &Rig, relative: &str, bytes: &[u8]) -> Result<(), String> {
    fs::write(rig.peer.files().join(relative), bytes).map_err(|error| error.to_string())
}

fn debug(error: Error) -> String {
    format!("{error:?}")
}

fn config_path(path: &str) -> Result<ConfigPath, String> {
    ConfigPath::new(path).map_err(debug)
}

fn failed(error: Error) -> FileState {
    FileState::Failed(error)
}

fn parsed(pane_history: Option<bool>) -> FileState {
    FileState::Parsed(KnownSettings { pane_history })
}

/// Fixtures first, then the snapshot: only the reads may run after it.
fn fixtures(rig: &Rig) -> Result<(), String> {
    let files = rig.peer.files();
    write(rig, "empty.toml", b"")?;
    write(rig, "ok.toml", b"[experimental]\npane_history = true\n")?;
    let mut at_cap = vec![b'#'; 65535];
    at_cap.push(b'\n');
    write(rig, "at-cap.toml", &at_cap)?;
    let mut over = at_cap;
    over.push(b'#');
    write(rig, "over-cap.toml", &over)?;
    write(rig, "broken.toml", b"broken = [")?;
    write(rig, "denied.toml", b"x = 1")?;
    fs::set_permissions(files.join("denied.toml"), fs::Permissions::from_mode(0o000))
        .map_err(|error| error.to_string())?;
    fs::create_dir(files.join("real-dir")).map_err(|error| error.to_string())?;
    write(
        rig,
        "real-dir/config.toml",
        b"[experimental]\npane_history = true\n",
    )?;
    symlink(files.join("real-dir"), files.join("link-dir")).map_err(|error| error.to_string())?;
    symlink(files.join("ok.toml"), files.join("link.toml")).map_err(|error| error.to_string())?;
    fs::create_dir(files.join("a-directory.toml")).map_err(|error| error.to_string())?;
    let fifo = Command::new("/usr/bin/mkfifo")
        .arg(files.join("fifo.toml"))
        .status()
        .map_err(|error| error.to_string())?;
    if !fifo.success() {
        return Err("mkfifo failed".into());
    }
    fs::write(rig.peer.dir.join("outside/sentinel.txt"), b"keep").map_err(|e| e.to_string())
}

#[test]
#[ignore = "starts private sshd receivers; set P15_RECEIVING=1"]
fn the_real_reader_over_real_ssh_on_a_controlled_peer() -> Result<(), String> {
    if !enabled() {
        return Err(GATE.into());
    }
    let rig = rig("reads", 11)?;
    fixtures(&rig)?;
    let before: Tree = rig.peer.snapshot()?;
    let cases: [(&str, FileState); 12] = [
        ("missing.toml", FileState::Missing),
        ("empty.toml", parsed(None)),
        ("ok.toml", parsed(Some(true))),
        ("at-cap.toml", parsed(None)),
        ("over-cap.toml", failed(Error::TooLarge)),
        ("link-dir/config.toml", failed(Error::UnsafePath)),
        ("link.toml", failed(Error::UnsafePath)),
        ("fifo.toml", failed(Error::UnsafePath)),
        ("a-directory.toml", failed(Error::UnsafePath)),
        ("denied.toml", failed(Error::PermissionDenied)),
        ("broken.toml", failed(Error::InvalidToml)),
        ("ok.toml", parsed(Some(true))),
    ];
    let mut expected = Vec::new();
    for (relative, outcome) in cases {
        let path = rig.path(relative);
        let started = Instant::now();
        assert_eq!(rig.read(&path)?, outcome, "{relative}");
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "{relative} did not return promptly"
        );
        expected.push(rig.expected(&path)?);
    }
    // Every case sent exactly one fixed command; nothing on the peer changed.
    oracle(&rig.peer, &before, &expected)?;
    assert!(!rig.service.quarantined());
    Ok(())
}

/// What a mutant of the reader or the adapter does after reading.
fn mutated(program: &str, with: &str) -> String {
    let anchor = "sys.stdout.buffer.write(body)\n        return 0";
    assert!(
        program.contains(anchor),
        "the reader changed; update the mutant"
    );
    program.replace(anchor, &format!("{with}\n        {anchor}"))
}

fn run_program(rig: &Rig, program: &str, path: &str) -> Result<Option<Vec<u8>>, Error> {
    rig.select(path).map_err(|_| Error::Transport)?;
    let context = rig.owner.accept(
        GENERATION,
        |host, path| {
            Ok(super::Identity {
                host: super::HostId::new(host)?,
                connection_generation: GENERATION,
                request_id: 1,
                path,
            })
        },
        Instant::now(),
    )?;
    assert_eq!(context.profile, ReaderProfile::Python3Isolated);
    let command = command_with(program, &context.identity.path)?;
    let mut channel = SshConnector.open(&context.authority, &command)?;
    let result = collect(
        &mut *channel,
        Instant::now() + Duration::from_secs(20),
        &AtomicBool::new(false),
    );
    channel.end();
    result
}

#[test]
#[ignore = "starts private sshd receivers; set P15_RECEIVING=1"]
fn write_rename_create_and_second_exec_mutants_fail_the_same_oracle() -> Result<(), String> {
    if !enabled() {
        return Err(GATE.into());
    }
    let reader = super::command::READER;
    let target = "ok.toml";
    let mutants: [(&str, String); 3] = [
        (
            "identical-byte write",
            mutated(
                reader,
                "wf = os.open(path, os.O_WRONLY)\n        os.write(wf, bytes(body))\n        os.close(wf)",
            ),
        ),
        (
            "rename away and back",
            mutated(
                reader,
                "os.rename(path, path + b'.moved')\n        os.rename(path + b'.moved', path)",
            ),
        ),
        (
            "create outside the files tree",
            mutated(
                reader,
                "cf = os.open(os.path.dirname(os.path.dirname(path)) + b'/outside/created', os.O_WRONLY | os.O_CREAT, 0o600)\n        os.close(cf)",
            ),
        ),
    ];
    for (index, (name, program)) in mutants.into_iter().enumerate() {
        let rig = rig(&format!("mutant-{index}"), 12)?;
        fixtures(&rig)?;
        let path = rig.path(target);
        let before = rig.peer.snapshot()?;
        // The mutant's own command bytes are the expected ones: only what it
        // did to the peer's files can make the oracle fail.
        let expected = vec![hex(
            &command_with(&program, &config_path(&path)?).map_err(debug)?
        )];
        run_program(&rig, &program, &path).map_err(|error| format!("{name}: {error:?}"))?;
        let verdict = oracle(&rig.peer, &before, &expected);
        assert!(
            verdict
                .as_ref()
                .is_err_and(|reason| reason.contains("files changed")),
            "{name}: the oracle said {verdict:?}"
        );
    }
    // A second arbitrary exec by the adapter: the exec count differs.
    let rig = rig("second-exec", 13)?;
    fixtures(&rig)?;
    let path = rig.path(target);
    let before = rig.peer.snapshot()?;
    let expected = vec![rig.expected(&path)?];
    run_program(&rig, reader, &path).map_err(|error| format!("{error:?}"))?;
    run_program(&rig, "import sys\nsys.exit(0)", &path).map_err(|error| format!("{error:?}"))?;
    let verdict = oracle(&rig.peer, &before, &expected);
    assert!(
        verdict
            .as_ref()
            .is_err_and(|reason| reason.contains("exec requests differ")),
        "a second exec: the oracle said {verdict:?}"
    );
    // The unmutated adapter and reader pass the same oracle again.
    let rig = self::rig("restored", 14)?;
    fixtures(&rig)?;
    let path = rig.path(target);
    let before = rig.peer.snapshot()?;
    let expected = vec![rig.expected(&path)?];
    assert_eq!(rig.read(&path)?, parsed(Some(true)));
    oracle(&rig.peer, &before, &expected)
}

/// The leaf open of the shipped reader; the write-open mutant flips only it.
const LEAF_OPEN: &str = "os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK";

#[test]
#[ignore = "starts private sshd receivers; set P15_RECEIVING=1"]
fn a_write_open_and_attempts_that_change_nothing_fail_the_same_oracle() -> Result<(), String> {
    if !enabled() {
        return Err(GATE.into());
    }
    // First the shipped reader, as the app runs it: it passes the oracle and
    // its trace holds the read-only leaf open. A reader edited on disk to
    // open the leaf O_RDWR fails right here, on the oracle's own verdict.
    let shipped = rig("trace-shipped", 16)?;
    fixtures(&shipped)?;
    let path = shipped.path("ok.toml");
    let before = shipped.peer.snapshot()?;
    let expected = vec![shipped.expected(&path)?];
    assert_eq!(shipped.read(&path)?, parsed(Some(true)));
    oracle(&shipped.peer, &before, &expected)?;
    let opens = shipped
        .peer
        .records()
        .iter()
        .filter(|record| record["event"] == "audit" && record["name"] == "open")
        .count();
    assert!(opens > 0, "the trace recorded no open");
    let reader = super::command::READER;
    assert!(
        reader.contains(LEAF_OPEN),
        "the reader changed; update the mutant"
    );
    let mutants: [(&str, String, &str); 3] = [
        (
            "leaf opened O_RDWR",
            reader.replace(LEAF_OPEN, "os.O_RDWR | os.O_NOFOLLOW | os.O_NONBLOCK"),
            "write-capable open",
        ),
        (
            "rename onto itself",
            mutated(reader, "os.rename(path, path)"),
            "forbidden operation",
        ),
        (
            "signal 0 to the parent, a reload probe",
            mutated(reader, "os.kill(os.getppid(), 0)"),
            "forbidden operation",
        ),
    ];
    for (index, (name, program, reason)) in mutants.into_iter().enumerate() {
        let rig = rig(&format!("trace-{index}"), 15)?;
        fixtures(&rig)?;
        let path = rig.path("ok.toml");
        let before = rig.peer.snapshot()?;
        let expected = vec![hex(
            &command_with(&program, &config_path(&path)?).map_err(debug)?
        )];
        // The mutant still returns the file and leaves every byte and inode
        // as it was: only the receiver's trace of the attempt can fail it.
        assert_eq!(
            run_program(&rig, &program, &path).map_err(|error| format!("{name}: {error:?}"))?,
            Some(b"[experimental]\npane_history = true\n".to_vec()),
            "{name}"
        );
        assert_eq!(rig.peer.snapshot()?, before, "{name}: the tree changed");
        let verdict = oracle(&rig.peer, &before, &expected);
        assert!(
            verdict.as_ref().is_err_and(|text| text.contains(reason)),
            "{name}: the oracle said {verdict:?}"
        );
    }
    Ok(())
}

#[test]
#[ignore = "starts private sshd receivers; set P15_RECEIVING=1"]
fn a_receiver_that_misbehaves_cannot_extend_the_bounds_or_leak_text() -> Result<(), String> {
    if !enabled() {
        return Err(GATE.into());
    }
    let rig = rig("modes", 21)?;
    fixtures(&rig)?;
    let path = rig.path("ok.toml");
    // 200 KiB of stderr: the answer is still the file; the status carries none.
    rig.peer.set_mode("stderr-flood")?;
    assert_eq!(rig.read(&path)?, parsed(Some(true)));
    assert!(!format!("{:?}", rig.service.status(Instant::now())).contains("FFFF"));
    // Stdout past the cap: TooLarge, never a prefix.
    rig.peer.set_mode("stdout-flood")?;
    assert_eq!(rig.read(&path)?, failed(Error::TooLarge));
    // EOF on stdout with no exit: the total deadline, not success.
    rig.peer.set_mode("eof-first")?;
    let started = Instant::now();
    assert_eq!(rig.read(&path)?, failed(Error::Timeout));
    let took = started.elapsed();
    assert!(
        took >= Duration::from_secs(19) && took < Duration::from_secs(40),
        "the deadline fired after {took:?}"
    );
    // Every one of these ended with a receipt, so the next read still runs.
    assert!(!rig.service.quarantined());
    rig.peer.set_mode("")?;
    assert_eq!(rig.read(&path)?, parsed(Some(true)));
    assert_eq!(rig.peer.count("exec"), 4);
    Ok(())
}

#[test]
#[ignore = "starts private sshd receivers; set P15_RECEIVING=1"]
fn cancel_ends_the_channel_with_a_receipt_and_the_receiver_sees_it_close() -> Result<(), String> {
    if !enabled() {
        return Err(GATE.into());
    }
    let rig = rig("cancel", 31)?;
    fixtures(&rig)?;
    let path = rig.path("ok.toml");
    rig.peer.set_mode("slow:3")?;
    rig.select(&path)?;
    rig.service.begin(GENERATION, Instant::now());
    let until = Instant::now() + Duration::from_secs(15);
    while rig.peer.count("exec") == 0 {
        assert!(Instant::now() < until, "the receiver never saw the exec");
        std::thread::sleep(Duration::from_millis(20));
    }
    let cancelled = Instant::now();
    rig.service.cancel();
    // The receipt is the local half. sshd does not kill a session's program
    // when its channel closes, so the receiver notices when the program next
    // writes; its own record of that end is the other half.
    while rig.peer.count("signal") + rig.peer.count("end") == 0 {
        assert!(
            Instant::now() < until + Duration::from_secs(20),
            "the receiver never saw the program end"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    eprintln!(
        "receiver saw the channel close {:?} after the cancel",
        cancelled.elapsed()
    );
    let until = Instant::now() + Duration::from_secs(20);
    while rig.service.status(Instant::now()).loading() {
        assert!(Instant::now() < until);
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(!rig.service.quarantined(), "a proven teardown quarantined");
    rig.peer.set_mode("")?;
    assert_eq!(rig.read(&path)?, parsed(Some(true)));
    assert_eq!(rig.peer.count("exec"), 2);
    Ok(())
}

#[test]
#[ignore = "starts private sshd receivers; set P15_RECEIVING=1"]
fn two_peers_a_switch_mid_read_and_a_missing_or_unauthorized_key() -> Result<(), String> {
    if !enabled() {
        return Err(GATE.into());
    }
    let a = rig("peer-a", 41)?;
    let b = rig("peer-b", 41)?;
    fixtures(&a)?;
    fixtures(&b)?;
    write(&b, "ok.toml", b"[experimental]\npane_history = false\n")?;
    assert_ne!(a.peer.host, b.peer.host);
    assert_eq!(a.read(&a.path("ok.toml"))?, parsed(Some(true)));
    assert_eq!(b.read(&b.path("ok.toml"))?, parsed(Some(false)));
    // A is slow; the owner switches to B before A answers.
    a.peer.set_mode("slow:5")?;
    let owner = leaked_owner();
    owner.retain(Retained {
        host: a.peer.host.clone(),
        resolved: crate::host_settings::test_support::direct(
            a.peer.target.clone(),
            a.peer.pins.clone(),
        ),
        key: software_key(41),
        credential_revision: 0,
        trust_revision: 0,
    });
    assert!(owner.bind(&a.peer.host, 6));
    let service = Service::new(owner, Arc::new(SshConnector));
    owner
        .select(selection(&a.peer.host, Some(&a.path("ok.toml")), true))
        .map_err(|error| format!("{error:?}"))?;
    service.begin(6, Instant::now());
    let until = Instant::now() + Duration::from_secs(15);
    while a.peer.count("exec") < 2 {
        assert!(Instant::now() < until);
        std::thread::sleep(Duration::from_millis(20));
    }
    owner.retain(Retained {
        host: b.peer.host.clone(),
        resolved: crate::host_settings::test_support::direct(
            b.peer.target.clone(),
            b.peer.pins.clone(),
        ),
        key: software_key(41),
        credential_revision: 0,
        trust_revision: 0,
    });
    assert!(owner.bind(&b.peer.host, 7));
    owner
        .select(selection(&b.peer.host, Some(&b.path("ok.toml")), true))
        .map_err(|error| format!("{error:?}"))?;
    service.begin(7, Instant::now());
    let status = settle(&service);
    let State::Finished(snapshot) = status.state else {
        return Err("no result for the newer host".into());
    };
    assert_eq!(snapshot.identity.host.as_str(), b.peer.host);
    assert_eq!(snapshot.file, parsed(Some(false)));
    // The old host answered nothing that was published; it saw one exec only.
    std::thread::sleep(Duration::from_secs(6));
    assert_eq!(a.peer.count("exec"), 2);
    assert_eq!(
        service.status(Instant::now()).state,
        State::Finished(snapshot)
    );
    // The key copy of the connection is gone: nothing is sent.
    let seen = b.peer.count("exec");
    owner.retire(&b.peer.host, 7);
    service.begin(7, Instant::now());
    assert_eq!(
        service.status(Instant::now()).unavailable,
        Some(Error::CredentialUnavailable)
    );
    assert_eq!(b.peer.count("exec"), seen);
    // A key the peer does not accept is refused before any exec runs.
    let stranger = leaked_owner();
    stranger.retain(Retained {
        host: b.peer.host.clone(),
        resolved: crate::host_settings::test_support::direct(
            b.peer.target.clone(),
            b.peer.pins.clone(),
        ),
        key: software_key(99),
        credential_revision: 0,
        trust_revision: 0,
    });
    assert!(stranger.bind(&b.peer.host, 8));
    stranger
        .select(selection(&b.peer.host, Some(&b.path("ok.toml")), true))
        .map_err(|error| format!("{error:?}"))?;
    let refused = Service::new(stranger, Arc::new(SshConnector));
    refused.begin(8, Instant::now());
    let status = settle(&refused);
    assert!(matches!(
        status.state,
        State::Finished(ref snapshot) if snapshot.file == failed(Error::Transport)
    ));
    assert_eq!(b.peer.count("exec"), seen);
    Ok(())
}

#[path = "receiving_trace_tests.rs"]
mod trace;
