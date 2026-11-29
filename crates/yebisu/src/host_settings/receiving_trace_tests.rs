//! The receiver oracle against missing evidence, concurrent channels and a
//! reloaded or dead daemon (reviews SH1-385 N1 and R4, SH1-390 N2). Each case first
//! shows the same oracle passing the complete record of a real read.
use super::*;

/// One real read of ok.toml through the service; the oracle passes it.
fn read_once(name: &str, seed: u8) -> Result<(Rig, Tree, Vec<String>), String> {
    let rig = rig(name, seed)?;
    fixtures(&rig)?;
    let path = rig.path("ok.toml");
    let before = rig.peer.snapshot()?;
    let expected = vec![rig.expected(&path)?];
    assert_eq!(rig.read(&path)?, parsed(Some(true)));
    oracle(&rig.peer, &before, &expected)?;
    Ok((rig, before, expected))
}

/// Which lines of the receiver's record a cut keeps: (index, record).
type Keep = dyn Fn(usize, &serde_json::Value) -> bool;

/// Rewrites the receiver's record, keeping only the lines `keep` allows.
fn cut(rig: &Rig, keep: impl Fn(usize, &serde_json::Value) -> bool) -> Result<(), String> {
    let kept: Vec<String> = rig
        .peer
        .records()
        .iter()
        .enumerate()
        .filter(|(index, record)| keep(*index, record))
        .map(|(_, record)| record.to_string())
        .collect();
    fs::write(rig.peer.dir.join("exec.jsonl"), kept.join("\n") + "\n").map_err(|e| e.to_string())
}

#[test]
#[ignore = "starts private sshd receivers; set P15_RECEIVING=1"]
fn a_trace_cut_after_the_run_or_missing_its_run_fails_the_oracle() -> Result<(), String> {
    if !enabled() {
        return Err(GATE.into());
    }
    let (rig, before, expected) = read_once("trace-cut", 41)?;
    let complete = rig.peer.records();
    let run = complete
        .iter()
        .position(|record| record["event"] == "run")
        .ok_or("the complete trace has no run")?;
    let cases: [(&str, Box<Keep>, &str); 3] = [
        (
            "cut right after the run start",
            Box::new(move |index, _| index <= run),
            "never ended",
        ),
        (
            "audit records and end removed",
            Box::new(|_, record| record["event"] != "audit" && record["event"] != "end"),
            "never ended",
        ),
        (
            "run, audit and end removed",
            Box::new(|_, record| {
                !["run", "audit", "end"].contains(&record["event"].as_str().unwrap_or(""))
            }),
            "0 traced runs for 1 execs",
        ),
    ];
    for (name, keep, reason) in cases {
        let lines: Vec<String> = complete.iter().map(|record| record.to_string()).collect();
        fs::write(rig.peer.dir.join("exec.jsonl"), lines.join("\n") + "\n")
            .map_err(|e| e.to_string())?;
        oracle(&rig.peer, &before, &expected).map_err(|e| format!("{name}: restored: {e}"))?;
        cut(&rig, keep)?;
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
fn two_channels_open_at_once_fail_the_oracle_on_the_daemons_own_count() -> Result<(), String> {
    if !enabled() {
        return Err(GATE.into());
    }
    // The shipped service never runs two reads at once; an adapter that did
    // is played here by two direct execs that overlap on the receiver.
    let (rig, before, mut expected) = read_once("two-channels", 42)?;
    let sessions = rig.peer.sessions();
    assert_eq!((sessions.max, sessions.open, sessions.accepted), (1, 0, 1));
    let path = rig.path("ok.toml");
    rig.peer.set_mode("slow:2")?;
    two_reads_at_once(&rig, &path, true)?;
    let command = expected[0].clone();
    expected.extend([command.clone(), command]);
    let verdict = oracle(&rig.peer, &before, &expected);
    assert!(
        verdict
            .as_ref()
            .is_err_and(|text| text.contains("2 channels were open at once")),
        "the oracle said {verdict:?}"
    );
    Ok(())
}

#[test]
#[ignore = "starts private sshd receivers; set P15_RECEIVING=1"]
fn a_reader_that_reloads_the_daemon_fails_the_oracle_on_its_state() -> Result<(), String> {
    if !enabled() {
        return Err(GATE.into());
    }
    read_once("daemon-shipped", 43)?;
    // A reload mutant: SIGHUP to the receiving sshd, which re-executes. It
    // changes no file of the tree; only the daemon's state shows it.
    let program = mutated(
        super::super::command::READER,
        "os.kill(int(open(os.path.dirname(os.path.dirname(path)) + b'/sshd.pid').read()), 1)",
    );
    let rig = rig("daemon-reload", 44)?;
    fixtures(&rig)?;
    let path = rig.path("ok.toml");
    let before = rig.peer.snapshot()?;
    let expected = vec![hex(
        &command_with(&program, &config_path(&path)?).map_err(debug)?
    )];
    assert_eq!(
        run_program(&rig, &program, &path).map_err(debug)?,
        Some(b"[experimental]\npane_history = true\n".to_vec())
    );
    let until = Instant::now() + Duration::from_secs(10);
    while !fs::read_to_string(rig.peer.dir.join("sshd.log"))
        .unwrap_or_default()
        .contains("Received SIGHUP")
    {
        assert!(
            Instant::now() < until,
            "the receiver never logged the reload"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    let verdict = oracle(&rig.peer, &before, &expected);
    assert!(
        verdict
            .as_ref()
            .is_err_and(|text| text.contains("daemon's state changed")),
        "the oracle said {verdict:?}"
    );
    Ok(())
}

/// Two direct execs that overlap; both must return the file. With `staggered`
/// the second dials only once the daemon logged the first session's start,
/// so the two signatures never overlap but the two channels do.
fn two_reads_at_once(rig: &Rig, path: &str, staggered: bool) -> Result<(), String> {
    let started = rig.peer.sessions().started;
    let results: Vec<Result<Option<Vec<u8>>, Error>> = std::thread::scope(|scope| {
        let read = || run_program(rig, super::super::command::READER, path);
        let first = scope.spawn(read);
        if staggered {
            let until = Instant::now() + Duration::from_secs(10);
            while rig.peer.sessions().started == started && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        let second = scope.spawn(read);
        [first, second]
            .into_iter()
            .map(|read| read.join().unwrap_or(Err(Error::Transport)))
            .collect()
    });
    for result in results {
        assert_eq!(
            result.map_err(debug)?,
            Some(b"[experimental]\npane_history = true\n".to_vec())
        );
    }
    Ok(())
}

#[test]
#[ignore = "starts private sshd receivers; set P15_RECEIVING=1"]
fn two_signatures_in_flight_at_once_fail_the_oracle() -> Result<(), String> {
    if !enabled() {
        return Err(GATE.into());
    }
    // Each signature takes 300 ms, so two dials started together overlap in
    // the signer before either session starts.
    let rig = rig_keyed("two-signers", counted_key(45, Duration::from_millis(300))?)?;
    fixtures(&rig)?;
    let path = rig.path("ok.toml");
    let before = rig.peer.snapshot()?;
    let command = rig.expected(&path)?;
    two_reads_at_once(&rig, &path, false)?;
    let verdict = oracle(&rig.peer, &before, &[command.clone(), command]);
    assert!(
        verdict
            .as_ref()
            .is_err_and(|text| text.contains("2 signatures were in flight at once")),
        "the oracle said {verdict:?}"
    );
    Ok(())
}

/// The `ps` state of `pid` (`Z` for a zombie), or None when no process has it.
fn process_state(pid: u32) -> Result<Option<String>, String> {
    let ps = Command::new("/bin/ps")
        .args(["-o", "stat=", "-p", &pid.to_string()])
        .output()
        .map_err(|e| e.to_string())?;
    let state = String::from_utf8_lossy(&ps.stdout).trim().to_owned();
    Ok((ps.status.success() && !state.is_empty()).then_some(state))
}

/// The oracle on a dead daemon, compared first with a snapshot taken after the
/// death (so no before/after difference shows it), then with the live `before`.
fn dead_daemon_fails(
    rig: &Rig,
    before: &Tree,
    expected: &[String],
    name: &str,
) -> Result<(), String> {
    let dead = rig.peer.snapshot()?;
    for (against, snapshot) in [("a dead snapshot", &dead), ("the live snapshot", before)] {
        let verdict = oracle(&rig.peer, snapshot, expected);
        assert!(
            verdict
                .as_ref()
                .is_err_and(|text| text.contains("the receiving daemon is not running")),
            "{name}, against {against}: the oracle said {verdict:?}"
        );
    }
    Ok(())
}

#[test]
#[ignore = "starts private sshd receivers; set P15_RECEIVING=1"]
fn a_receiving_daemon_that_exited_or_is_a_zombie_fails_the_oracle() -> Result<(), String> {
    if !enabled() {
        return Err(GATE.into());
    }
    let (mut rig, before, expected) = read_once("daemon-dead", 46)?;
    let pid = rig.peer.pid();
    let killed = Command::new("/bin/kill")
        .args(["-9", &pid.to_string()])
        .status()
        .map_err(|e| e.to_string())?;
    assert!(killed.success(), "SIGKILL to the receiving sshd failed");
    // Unreaped, the killed daemon stays a zombie, and kill -0 still succeeds.
    let until = Instant::now() + Duration::from_secs(10);
    while !process_state(pid)?.is_some_and(|state| state.starts_with('Z')) {
        assert!(
            Instant::now() < until,
            "the killed sshd never became a zombie"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    let present = Command::new("/bin/kill")
        .args(["-0", &pid.to_string()])
        .status()
        .map_err(|e| e.to_string())?;
    assert!(present.success(), "kill -0 no longer finds the zombie");
    dead_daemon_fails(&rig, &before, &expected, "a zombie daemon")?;
    // Reaped, the daemon has exited and its pid has no process at all.
    rig.peer.reap()?;
    assert_eq!(process_state(pid)?, None);
    dead_daemon_fails(&rig, &before, &expected, "an exited daemon")
}
