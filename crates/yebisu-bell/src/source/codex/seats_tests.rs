#![allow(clippy::unwrap_used)]

use super::*;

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

fn sits(pid: u32, folder: &str) -> Seat {
    Seat {
        pid,
        started: "then".to_owned(),
        folder: Some(PathBuf::from(folder)),
    }
}

#[test]
fn programs_in_the_same_folder_come_first() {
    let all = vec![sits(1, "/a"), sits(2, "/b"), sits(3, "/a")];
    let in_a = around(all.clone(), Path::new("/a"));
    assert_eq!(in_a, [sits(1, "/a"), sits(3, "/a")]);
    // The thread was opened from elsewhere: any of them may show it.
    assert_eq!(around(all.clone(), Path::new("/c")), all);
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
