//! `attach`: which terminal a Herdr 2 terminal only shows (SH1-622). The
//! shapes copy work-pro's list of 2026-12-09, where `t1r3` ran
//! `hc attach sh1-cloud/t3r` and showed that agent's status as its own.
use super::{
    attach::{attach_target, views},
    status::{PollPlan, StatusMailbox, StatusPoll, StatusSource},
};
use crate::live::Live;
use serde_json::{Value, json};
use sheprd_core_client::wire::Terminal;
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, atomic::AtomicBool},
    time::{Duration, Instant},
};

type Outcome = Result<(), Box<dyn std::error::Error>>;

fn argv(words: &[&str]) -> Vec<String> {
    words.iter().map(|word| (*word).to_owned()).collect()
}

fn terminal(fields: Value) -> Result<Terminal, serde_json::Error> {
    let mut value = json!({"address": "t1", "state": "live"});
    if let (Some(base), Some(extra)) = (value.as_object_mut(), fields.as_object()) {
        for (key, field) in extra {
            base.insert(key.clone(), field.clone());
        }
    }
    serde_json::from_value(value)
}

/// A terminal whose foreground process runs `words`.
fn running(
    address: &str,
    name: Option<&str>,
    words: &[&str],
) -> Result<Terminal, serde_json::Error> {
    terminal(json!({
        "address": address,
        "name": name,
        "argv": ["/opt/homebrew/bin/zsh"],
        "foreground": {"pid": 41129, "name": "herdr-core", "argv": words},
    }))
}

/// An agent terminal with a name, or none.
fn agent(address: &str, name: Option<&str>) -> Result<Terminal, serde_json::Error> {
    running(address, name, &["claude", "--dangerously-skip-permissions"])
}

fn pairs(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(viewer, shown)| ((*viewer).to_owned(), (*shown).to_owned()))
        .collect()
}

/// T6a-f: the target of `hc attach [options] X`, and nothing else.
#[test]
fn an_attach_command_line_names_its_target() {
    for (words, target) in [
        (&["hc", "attach", "sh1-cloud/t3r"][..], "sh1-cloud/t3r"),
        (
            &["/Users/sh1/.local/bin/hc", "attach", "--observe", "t7"],
            "t7",
        ),
        (&["herdr-core", "attach", "--history", "200", "t7"], "t7"),
        (&["hc", "attach", "--history=5", "t7"], "t7"),
        (
            &["hc", "attach", "--json", "--observe", "secretary"],
            "secretary",
        ),
    ] {
        assert_eq!(attach_target(&argv(words)), Some(target), "{words:?}");
    }
}

#[test]
fn other_command_lines_name_no_target() {
    for words in [
        &["hc", "attach"][..],
        &["hc", "attach", "--help"],
        &["hc", "attach", "-h", "t7"],
        &["hc", "attach", "--history"],
        &["hc", "ls"],
        &["hc", "get", "t7"],
        &["zsh"],
        &["vim", "attach", "x"],
        &["hc", "attach", "--unknown", "t7"],
        &[],
    ] {
        assert_eq!(attach_target(&argv(words)), None, "{words:?}");
    }
}

/// T7a: the address the viewer names.
#[test]
fn a_viewer_shows_the_terminal_at_its_address() -> Outcome {
    let list = [
        running("t1r3", None, &["hc", "attach", "sh1-cloud/t3r"])?,
        agent("sh1-cloud/t3r", None)?,
        agent("t3r", None)?,
    ];
    assert_eq!(views(&list), pairs(&[("t1r3", "sh1-cloud/t3r")]));
    Ok(())
}

/// T7b: a name, alone or on its machine, names the one terminal so named.
#[test]
fn a_viewer_shows_the_one_terminal_its_name_names() -> Outcome {
    let list = [
        running("t1r5", None, &["hc", "attach", "sh1-cloud/secretary"])?,
        running("t1r6", None, &["hc", "attach", "review"])?,
        agent("sh1-cloud/t2z", Some("secretary"))?,
        agent("t9", Some("review"))?,
        agent("box/t2", Some("secretary"))?,
    ];
    assert_eq!(
        views(&list),
        pairs(&[("t1r5", "sh1-cloud/t2z"), ("t1r6", "t9")])
    );
    Ok(())
}

/// T7c: two terminals with the name: nothing says which one is shown.
#[test]
fn a_name_two_terminals_share_shows_nothing() -> Outcome {
    let list = [
        running("t1r6", None, &["hc", "attach", "review"])?,
        running("t1r7", None, &["hc", "attach", "box/review"])?,
        agent("t9", Some("review"))?,
        agent("box/t2", Some("review"))?,
        agent("box/t3", Some("review"))?,
    ];
    assert_eq!(views(&list), BTreeMap::new());
    Ok(())
}

/// T7d: a target the same list does not hold, and a terminal that names
/// itself, show nothing.
#[test]
fn a_target_not_in_the_list_shows_nothing() -> Outcome {
    let list = [
        running("t1r3", None, &["hc", "attach", "sh1-cloud/t3r"])?,
        running("t1r4", Some("me"), &["hc", "attach", "me"])?,
        running("t1r5", None, &["hc", "attach", "--unknown", "t9"])?,
        agent("t9", None)?,
        terminal(json!({"address": "t10"}))?,
    ];
    assert_eq!(views(&list), BTreeMap::new());
    Ok(())
}

/// T8: the views and the processes the mailbox keeps come from one list,
/// whichever list the poll took last, and are forgotten together.
#[test]
fn views_and_pids_come_from_one_list() -> Outcome {
    let viewer = |words: &[&str]| -> Result<Terminal, serde_json::Error> {
        let mut viewer = running("t1r3", None, words)?;
        viewer.pid = Some(40491);
        Ok(viewer)
    };
    let mut shown = agent("sh1-cloud/t3r", None)?;
    shown.pid = Some(2_224_294);
    let attached = vec![viewer(&["hc", "attach", "sh1-cloud/t3r"])?, shown.clone()];
    // Detached (ctrl+\): back at its shell, and a new terminal came.
    let mut new = agent("t1r9", None)?;
    new.pid = Some(7);
    let detached = vec![viewer(&["-zsh"])?, shown, new];
    let mut lists = vec![attached.clone(), detached, attached];
    lists.reverse();
    let (backend, _wire) = crate::core_mock::recorded(false)?;
    let mailbox = StatusMailbox::default();
    let plan = PollPlan {
        source: StatusSource::Terminals(Box::new(move || lists.pop())),
        period: Duration::from_millis(1),
    };
    let mut list = plan.listing(&backend, &mailbox).ok_or("no listing")?;
    let pid_map = |pids: &[(&str, i32)]| {
        pids.iter()
            .map(|(address, pid)| ((*address).to_owned(), *pid))
            .collect::<BTreeMap<_, _>>()
    };

    list().ok_or("list 1")?;
    assert_eq!(
        mailbox.pids(),
        pid_map(&[("sh1-cloud/t3r", 2_224_294), ("t1r3", 40491)])
    );
    assert_eq!(mailbox.views(), pairs(&[("t1r3", "sh1-cloud/t3r")]));

    list().ok_or("list 2")?;
    assert_eq!(
        mailbox.pids(),
        pid_map(&[("sh1-cloud/t3r", 2_224_294), ("t1r3", 40491), ("t1r9", 7)])
    );
    assert_eq!(mailbox.views(), BTreeMap::new());

    list().ok_or("list 3")?;
    assert_eq!(mailbox.views(), pairs(&[("t1r3", "sh1-cloud/t3r")]));
    mailbox.clear();
    assert_eq!(mailbox.pids(), BTreeMap::new());
    assert_eq!(mailbox.views(), BTreeMap::new());
    Ok(())
}

/// A viewer on a machine the host added runs `hc attach` there: its target
/// is a terminal of that machine, never one of the host's own with the same
/// address or name (review F2).
#[test]
fn a_viewer_on_another_machine_shows_a_terminal_of_that_machine() -> Outcome {
    let list = [
        running("sh1-cloud/t9", None, &["hc", "attach", "t3r"])?,
        running("sh1-cloud/t8", None, &["hc", "attach", "review"])?,
        // A machine of that machine: not one this list names.
        running("sh1-cloud/t7", None, &["hc", "attach", "box/t1"])?,
        agent("sh1-cloud/t3r", None)?,
        agent("t3r", None)?,
        agent("sh1-cloud/t2", Some("review"))?,
        agent("t4", Some("review"))?,
        agent("box/t1", None)?,
    ];
    assert_eq!(
        views(&list),
        pairs(&[
            ("sh1-cloud/t8", "sh1-cloud/t2"),
            ("sh1-cloud/t9", "sh1-cloud/t3r")
        ])
    );
    Ok(())
}

/// A failed `core.list` keeps the last processes and views, both from the
/// same list; failures in a row past `STALE_AFTER` forget both together
/// (review N3).
#[test]
fn a_failed_list_keeps_the_pids_and_views_of_one_list() -> Outcome {
    let viewer = |words: &[&str]| -> Result<Terminal, serde_json::Error> {
        let mut viewer = running("t1r3", None, words)?;
        viewer.pid = Some(40491);
        Ok(viewer)
    };
    let mut shown = agent("sh1-cloud/t3r", None)?;
    shown.pid = Some(2_224_294);
    let attached = vec![viewer(&["hc", "attach", "sh1-cloud/t3r"])?, shown];
    let pids = BTreeMap::from([
        ("sh1-cloud/t3r".to_owned(), 2_224_294),
        ("t1r3".to_owned(), 40491),
    ]);
    let shows = pairs(&[("t1r3", "sh1-cloud/t3r")]);
    let (backend, _wire) = crate::core_mock::recorded(false)?;

    // One list, then a failed one: the mailbox keeps the first.
    let mut answers = vec![Some(attached.clone()), None];
    answers.reverse();
    let mailbox = StatusMailbox::default();
    let mut list = PollPlan {
        source: StatusSource::Terminals(Box::new(move || answers.pop().flatten())),
        period: Duration::from_millis(1),
    }
    .listing(&backend, &mailbox)
    .ok_or("no listing")?;
    list().ok_or("list 1")?;
    assert!(list().is_none(), "the second list fails");
    assert_eq!(
        (mailbox.pids(), mailbox.views()),
        (pids.clone(), shows.clone())
    );

    // Through the poll: never one list's pids beside another's views, and
    // both gone once the failures make the statuses stale.
    let mut first = Some(attached);
    let mailbox = StatusMailbox::default();
    let period = Duration::from_millis(50);
    let list = PollPlan {
        source: StatusSource::Terminals(Box::new(move || first.take())),
        period,
    }
    .listing(&backend, &mailbox)
    .ok_or("no listing")?;
    let _poll = StatusPoll::start(
        list,
        mailbox.clone(),
        Arc::new(Mutex::new(Live::default())),
        Arc::new(AtomicBool::new(false)),
        period,
    )?;
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut listed = false;
    loop {
        // Read twice: a sample is one state only when no write came between.
        let (before, seen_views) = (mailbox.pids(), mailbox.views());
        if before == mailbox.pids() {
            let seen = (before, seen_views);
            assert!(
                seen == (pids.clone(), shows.clone()) || seen == (BTreeMap::new(), BTreeMap::new()),
                "pids and views of different lists: {seen:?}"
            );
        }
        listed |= mailbox.latest().is_some();
        if listed && mailbox.latest().is_none() {
            break;
        }
        assert!(Instant::now() < deadline, "the poll never went stale");
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(
        (mailbox.pids(), mailbox.views()),
        (BTreeMap::new(), BTreeMap::new())
    );
    Ok(())
}
