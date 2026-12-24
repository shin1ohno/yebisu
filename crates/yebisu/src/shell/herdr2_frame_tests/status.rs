use super::*;
use sheprd_core_client::wire::Terminal;

#[test]
fn core_status_maps_to_sidebar_status() {
    let cases = [
        (Some("blocked"), SidebarStatus::NeedsYou),
        (Some("error"), SidebarStatus::Error),
        (Some("working"), SidebarStatus::Working),
        (Some("done"), SidebarStatus::Done),
        (Some("idle"), SidebarStatus::Idle),
        (Some("thinking-hard"), SidebarStatus::Unknown),
        (None, SidebarStatus::NoStatus),
    ];
    for (state, expected) in cases {
        let status = raw("t1", state);
        assert_eq!(core_status_to_sidebar(Some(&status)), expected, "{state:?}");
    }
    // A terminal missing from the list reported nothing either.
    assert_eq!(core_status_to_sidebar(None), SidebarStatus::NoStatus);
    // Error is its own value, never folded into Needs you (F1).
    assert_ne!(
        core_status_to_sidebar(Some(&raw("t1", Some("error")))),
        SidebarStatus::NeedsYou
    );
    // All eight sidebar states are reachable from Herdr 2; Background is a
    // working one with a message of its own (issue 1228).
    let mut reached = cases.iter().map(|(_, s)| *s).collect::<Vec<_>>();
    reached.push(SidebarStatus::Background);
    reached.sort();
    assert_eq!(reached, SidebarStatus::ALL);
}

#[test]
fn core_status_reads_a_listed_terminal() {
    let terminal: Terminal = serde_json::from_value(serde_json::json!({
        "address": "t7", "argv": ["sh"], "cwd": "/tmp", "state": "live", "created_ms": 1,
        "status": {"app": "claude", "state": "error", "title": "review"},
    }))
    .unwrap_or_else(|e| panic!("wire terminal: {e}"));
    let status = CoreStatus::from(&terminal);
    assert_eq!(status.address, "t7");
    assert_eq!(core_status_to_sidebar(Some(&status)), SidebarStatus::Error);
}

#[test]
fn core_qa_mock_has_error_and_status_less_terminals() {
    let status = |id: &str| CoreStatus {
        address: id.into(),
        status: crate::core_mock::qa_status(id).map(|value| {
            serde_json::from_value(value).unwrap_or_else(|e| panic!("mock status {id}: {e}"))
        }),
    };
    assert_eq!(
        core_status_to_sidebar(Some(&status("t1"))),
        SidebarStatus::NoStatus
    );
    assert_eq!(
        core_status_to_sidebar(Some(&status("t2"))),
        SidebarStatus::Error
    );
    assert_eq!(
        core_status_to_sidebar(Some(&status("t3"))),
        SidebarStatus::NoStatus
    );
}

fn working(address: &str, message: &str) -> CoreStatus {
    let mut status = raw(address, Some("working"));
    if let Some(status) = &mut status.status {
        status.msg = message.into();
    }
    status
}

#[test]
fn issue_1228_an_agent_that_only_left_a_shell_running_is_not_working() {
    let of = |status: &CoreStatus| core_status_to_sidebar(Some(status));
    for message in [
        "1 shell still running",
        "2 shells still running",
        " 1 Shell still running.\n",
    ] {
        assert_eq!(
            of(&working("t1", message)),
            SidebarStatus::Background,
            "{message}"
        );
    }
    for message in [
        "",
        "Editing main.rs",
        "shell still running",
        "2 agents still running",
        "1 agent, 1 shell still running",
        "1 shell still running, editing main.rs",
    ] {
        assert_eq!(
            of(&working("t1", message)),
            SidebarStatus::Working,
            "{message}"
        );
    }
    let mut blocked = raw("t1", Some("blocked"));
    if let Some(status) = &mut blocked.status {
        status.msg = "1 shell still running".into();
    }
    assert_eq!(of(&blocked), SidebarStatus::NeedsYou);
    // Its place is after the agents that work or have finished.
    let rank = SidebarStatus::Background.rank();
    assert!(rank > SidebarStatus::Working.rank() && rank > SidebarStatus::Done.rank());
    assert!(rank < SidebarStatus::Idle.rank());
}

#[test]
fn issue_1647_a_session_that_waits_on_background_work_says_which() {
    let state = SidebarState::default();
    let long = format!("1 shell {} still running", "x\u{7}".repeat(250));
    let host = connected_host(
        "pro-dev",
        &[
            working("t1", "1 shell still running"),
            working("t2", ""),
            working("t3", &format!("Fix\nCI {}", "y".repeat(500))),
            working("t4", &long),
        ],
        &state,
    );
    let name = crate::hosts::HostName::new("pro-dev");
    let shown = crate::shell::sidebar::model::agents_list(&[host])
        .iter()
        .map(|line| {
            let word = line.row.status.label();
            (
                line.row.identity.pane.clone(),
                word,
                line.second_line(&name, false),
            )
        })
        .collect::<Vec<_>>();
    let row = |pane: &str, word, says: &str| {
        let place = "default · pro-dev";
        let detail = if says.is_empty() {
            place.to_owned()
        } else {
            format!("{says} · {place}")
        };
        (pane.to_owned(), word, detail)
    };
    // One line of at most 160 characters; cut before its end, a message says
    // nothing that is understood.
    let cut = long.replace('\u{7}', " ");
    let cut = cut.chars().take(160).collect::<String>();
    assert_eq!(
        shown,
        [
            row("t2", "Working", ""),
            row("t3", "Working", &format!("Fix CI {}", "y".repeat(153))),
            row("t4", "Working", cut.trim()),
            row("t1", "Background", "1 shell still running"),
        ]
    );
}
