#![allow(clippy::unwrap_used)]

use super::*;

fn seat(line: &str, ours: u32) -> Option<Seat> {
    let (seat, words) = program(line, ours)?;
    arguments::read(words, seat)
}

const LINUX: &str = "\
     16     0 pts/9    Ss+  Fri Dec 25 08:53:22 2026 codex
     17     0 pts/9    Sl+  Fri Dec 25 08:53:22 2026 /usr/lib/codex-x86_64-unknown-linux-musl resume --last
     18     0 pts/3    S    Fri Dec 25 08:53:22 2026 node /usr/bin/codex
     48     0 ?        Ssl  Fri Dec 25 08:53:23 2026 /home/me/.codex/bin/codex app-server --listen unix://
     50     0 pts/4    R+   Fri Dec 25 08:53:24 2026 codex exec do it
     51     0 pts/4    R+   Fri Dec 25 08:53:24 2026 codex -m big --search exec do it
     52     0 pts/4    R+   Fri Dec 25 08:53:24 2026 codex --no-daemon
     53     0 pts/4    R+   Fri Dec 25 08:53:24 2026 codex -C /work please review and exec it
     54     0 pts/4    Z+   Fri Dec 25 08:53:24 2026 codex
     55  1000 pts/4    S+   Fri Dec 25 08:53:24 2026 codex
     56     0 pts/4    S+   Fri Dec 25 08:53:24 2026 vim codex
     57     0 pts/4    S+   Fri Dec 25 08:53:24 2026 codex-linux-sandbox bash
  broken line
";

#[test]
fn only_codex_programs_with_a_terminal_and_the_shared_server_count() {
    let seats: Vec<Seat> = LINUX.lines().filter_map(|line| seat(line, 0)).collect();
    let pids: Vec<u32> = seats.iter().map(|seat| seat.pid).collect();
    assert_eq!(pids, [16, 17, 53]);
    assert_eq!(seats[0].started, "Fri Dec 25 08:53:22 2026");
}

#[test]
fn a_mac_names_terminals_in_another_way() {
    let with = " 1201   501 ttys003  S+   Fri Dec 25 08:53:22 2026     codex";
    let without = " 1202   501 ??       Ss   Fri Dec 25 08:53:22 2026     codex";
    assert_eq!(seat(with, 501).unwrap().pid, 1201);
    assert!(seat(without, 501).is_none());
}

/// What is known of Codex when it was started in `/home/me` with these arguments.
fn started(arguments: &[&str]) -> Option<Seat> {
    let words = std::iter::once("/usr/bin/codex").chain(arguments.iter().copied());
    let seat = Seat {
        folder: Some(PathBuf::from("/home/me")),
        ..Seat::default()
    };
    arguments::read(Words::Exact(words.map(str::to_owned).collect()), seat)
}

/// The same as `ps` shows it.
fn listed(arguments: &str) -> Option<Seat> {
    let line = format!("7 0 pts/1 S+ Fri Dec 25 08:53:22 2026 codex {arguments}");
    seat(&line, 0)
}

#[test]
fn a_first_message_is_no_command() {
    for message in [
        "update the docs",
        "review this",
        "e",
        "app",
        "exec it",
        "delete x",
    ] {
        assert!(started(&["--", message]).is_some(), "{message}");
        let other = OTHERS.contains(&message);
        assert_eq!(started(&[message]).is_none(), other, "{message}");
        assert_eq!(started(&["-m", "big", message]).is_none(), other);
    }
    for command in OTHERS {
        assert!(started(&[command]).is_none(), "{command}");
        assert!(started(&[command, "--help"]).is_none(), "{command}");
        assert!(listed(command).is_none(), "{command}");
    }
    // The words alone do not say which it is. One program too many ends a
    // question early, and one too few runs a command that nobody sees.
    for line in ["update the docs", "review this", "-- review it", "e x"] {
        assert!(listed(line).is_some(), "{line}");
    }
    for line in ["exec it", "app-server --listen unix://", "mcp-server x"] {
        assert!(listed(line).is_none(), "{line}");
    }
}

const OTHERS: &[&str] = &[
    "e",
    "app",
    "exec",
    "review",
    "update",
    "app-server",
    "queue",
];
const NAMED: &str = "01a2acf4-bd22-7363-97df-e80dc7897024";

#[test]
fn the_command_line_tells_the_folder_and_the_conversation() {
    let folder = |arguments: &[&str]| started(arguments).unwrap().folder.unwrap();
    for arguments in [
        &["-C", "/work"][..],
        &["--cd", "/work"],
        &["--cd=/work"],
        &["-C/work"],
        &["-C=/work"],
        &["resume", "--last", "-C", "/work"],
        &["-C", "/work", "resume", NAMED],
    ] {
        assert_eq!(folder(arguments), PathBuf::from("/work"), "{arguments:?}");
    }
    assert_eq!(folder(&["-C", "sub"]), PathBuf::from("/home/me/sub"));
    assert_eq!(folder(&["say", "-C", "/work"]), PathBuf::from("/home/me"));

    let known = |arguments: &[&str]| {
        let seat = started(arguments).unwrap();
        (seat.thread, seat.loose)
    };
    let named = Some(NAMED.to_owned());
    assert_eq!(known(&["resume", NAMED]), (named.clone(), false));
    assert_eq!(known(&["resume", "--all", NAMED, "go on"]), (named, false));
    // Any conversation may be behind these.
    for arguments in [
        &["resume"][..],
        &["resume", "--last"],
        &["resume", "--last", NAMED],
        &["resume", "my work"],
        &["agents"],
    ] {
        assert_eq!(known(arguments), (None, true), "{arguments:?}");
    }
    for arguments in [&[][..], &["resume the work"], &["say", "resume", NAMED]] {
        assert_eq!(known(arguments), (None, false), "{arguments:?}");
    }
    // A folder that was cut at its space is none to rely on.
    assert!(listed("-C /my work").unwrap().loose);
}

fn sits(pid: u32, folder: &str) -> Seat {
    Seat {
        pid,
        started: "then".to_owned(),
        folder: Some(PathBuf::from(folder)),
        ..Seat::default()
    }
}

#[test]
fn the_likely_one_names_the_thread_or_sits_in_its_folder() {
    let named = Seat {
        thread: Some(NAMED.to_owned()),
        ..sits(3, "/b")
    };
    let all = vec![sits(1, "/a"), sits(2, "/b"), named];
    let pids = |thread: &str, folder: &str| {
        let likely = likely(&all, thread, Path::new(folder));
        likely.iter().map(|seat| seat.pid).collect::<Vec<_>>()
    };
    assert_eq!(pids(NAMED, "/a"), [3]);
    assert_eq!(pids("other", "/b"), [2, 3]);
    // One that sits elsewhere stands for nothing.
    assert!(pids("other", "/c").is_empty());
}

#[test]
fn one_that_left_ends_it_and_a_new_one_changes_nothing() {
    let watched = [sits(1, "/a"), sits(2, "/a")];
    let and_more = [sits(2, "/a"), sits(9, "/a"), sits(1, "/moved")];
    assert!(all_there(&watched, &and_more));
    assert!(!all_there(&watched, &and_more[..2]));
    let other = Seat {
        started: "later".to_owned(),
        ..sits(1, "/a")
    };
    assert!(!all_there(&watched, &[other, sits(2, "/a")]));
    assert!(!all_there(&[], &watched));
}

#[test]
fn folders_are_read_from_the_fields_of_lsof() {
    let fields =
        "p12\nfcwd\nn/Users/me/my work\np13\nfcwd\nn/private/tmp\npx\nn/lost\np14\nnpipe\n";
    let folders = folders_of(fields);
    assert_eq!(folders[&12], PathBuf::from("/Users/me/my work"));
    assert_eq!(folders[&13], PathBuf::from("/private/tmp"));
    assert_eq!(folders.len(), 2);
}

#[tokio::test]
async fn this_host_answers() {
    // Whether a Codex runs here is not known, only that the system tells.
    assert!(of_this_host()().await.is_some());
}

/// Linux gives the arguments one by one, so nothing has to be guessed there.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn the_system_tells_arguments_as_they_were_given() {
    let mut child = std::process::Command::new("sleep")
        .args(["30", "0"])
        .spawn()
        .unwrap();
    let mut told = None;
    // Until the new program has taken the place of its parent's copy.
    for _ in 0..100 {
        told = process::arguments(child.id()).await;
        if told.as_ref().is_some_and(|(words, _)| words[0] == "sleep") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let again = process::arguments(child.id()).await;
    child.kill().unwrap();
    child.wait().unwrap();
    let (words, started) = told.unwrap();
    assert_eq!(words, ["sleep", "30", "0"]);
    assert_eq!(again.unwrap().1, started);
}
