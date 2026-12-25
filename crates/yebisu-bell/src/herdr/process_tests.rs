#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::{Stat, ancestors, ancestors_by_ps, in_front, in_front_by_ps, started, started_by_ps};
use crate::herdr::core::wire::Foreground;
use std::time::Duration;

#[path = "../../tests/support/front.rs"]
mod front;

use front::Front;

#[test]
fn fields_are_found_behind_any_program_name() {
    let fields = "S 11 12 13 14 15 6 7 8 9 10 11 12 13 14 15 16 17 18 424242 0 0";
    for name in ["herdr", "a b", "x) R 1 1", ")))", "(", ""] {
        let stat = Stat {
            name: name.to_owned(),
            state: 'S',
            parent: 11,
            group: 12,
            front: 15,
            start: 424_242,
        };
        assert_eq!(Stat::parse(&format!("77 ({name}) {fields}")), Some(stat));
    }
    assert_eq!(Stat::parse("77 herdr S 1 2"), None);
    assert_eq!(Stat::parse("77 (herdr) S 1 2"), None);
}

fn said(pid: i32, argv: &[&str]) -> Foreground {
    Foreground {
        argv: argv.iter().map(|word| (*word).to_owned()).collect(),
        cwd: "/".to_owned(),
        name: argv[0].to_owned(),
        pid,
    }
}

/// Both ways to ask must agree, whichever this system uses.
#[tokio::test]
async fn a_program_is_in_front_until_it_ends_or_stops() {
    let front = Front::start();
    let said = said(front.pid, &["sleep", "600"]);
    for _ in 0..2 {
        for now in [in_front(&said).await, in_front_by_ps(&said).await] {
            let now = now.expect("it is in front");
            assert_eq!(now.argv, said.argv);
        }
    }
    front.signal("STOP");
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(in_front(&said).await.is_none());
    assert!(in_front_by_ps(&said).await.is_none());
    front.signal("KILL");
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(in_front(&said).await.is_none());
    assert!(in_front_by_ps(&said).await.is_none());
}

#[tokio::test]
async fn a_process_without_a_terminal_is_never_in_front() {
    let mine = i32::try_from(std::process::id()).unwrap();
    let mut child = std::process::Command::new("setsid")
        .args(["sleep", "600"])
        .spawn();
    let pid = child
        .as_ref()
        .map_or(mine, |child| i32::try_from(child.id()).unwrap());
    tokio::time::sleep(Duration::from_millis(50)).await;
    for pid in [pid, 0, -1, 1] {
        let said = said(pid, &["sleep", "600"]);
        assert!(in_front(&said).await.is_none(), "{pid}");
        assert!(in_front_by_ps(&said).await.is_none(), "{pid}");
    }
    if let Ok(child) = &mut child {
        child.kill().unwrap();
        child.wait().unwrap();
    }
}

#[tokio::test]
async fn ancestors_and_start_are_known_both_ways() {
    let mine = i32::try_from(std::process::id()).unwrap();
    let parent = i32::try_from(std::os::unix::process::parent_id()).unwrap();
    let chain = ancestors(mine).await;
    assert_eq!(chain[..2], [mine, parent]);
    assert_eq!(chain, ancestors_by_ps(mine).await);
    assert_eq!(ancestors(0).await, Vec::<i32>::new());
    for start in [started(mine).await, started_by_ps(mine).await] {
        assert!(start.unwrap().len() > 3);
    }
    assert_eq!(started(0).await, None);
}
