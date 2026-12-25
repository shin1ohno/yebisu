//! Issues 2157 and 1031: what the tab bar and AGENTS call a document tab that
//! nobody named, while the program in it changes its title.
use super::*;
use crate::{
    app::Smoke,
    core::{
        Session, herdr_doc_sync,
        kin::{Fact, Facts},
    },
    core_mock::Host,
    shell::{herdr2_frame::sidebar::herdr2_hosts, rename::RenameObject, single_pane::Mailbox},
};
use gpui::{Entity, TestAppContext, VisualTestContext};
use std::time::{Duration, Instant};

fn document() -> serde_json::Value {
    let tab = |id: &str, name: &str, terminals: &[&str]| {
        let panes = terminals
            .iter()
            .map(|terminal| {
                serde_json::json!({"id": format!("p-{terminal}"), "type": "block",
                    "content": {"terminal": terminal}})
            })
            .collect::<Vec<_>>();
        serde_json::json!({"id": id, "name": name,
            "root": {"id": id, "type": "row", "children": panes}})
    };
    serde_json::json!({"spaces": [{"id": "sp1", "name": "Build", "folder": "", "tabs": [
        tab("tb1", "tab 5", &["t1"]),
        tab("tb2", "", &["t2"]),
        tab("tb3", "logs", &["t3"]),
        tab("tb4", "Tab 12", &["t4"]),
        tab("tb5", "tab 5 fix", &["t5"]),
    ]}]})
}

const TERMINALS: [&str; 5] = ["t1", "t2", "t3", "t4", "t5"];

/// The app on a host with `document`, connected.
fn window(cx: &mut TestAppContext) -> (Entity<Smoke>, &mut VisualTestContext, Host) {
    let host = Host::default();
    host.set_live(&TERMINALS);
    host.doc().set_silent(document());
    let (backend, _) = host.recorded(false).unwrap_or_else(|e| panic!("mock: {e}"));
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    view.update(cx, |this, _| {
        this.select_host("pro-dev");
        let generation = this.terminal.link.reset_for_core();
        this.terminal.core_mode = true;
        this.terminal.live = crate::live::Live::default();
        this.terminal.core = Some(
            Session::start_doc(
                "pro-dev".into(),
                generation,
                this.terminal.link.inbox.clone(),
                move || Ok(backend),
                None,
                Mailbox::detached(),
                herdr_doc_sync::DocPlan {
                    source: herdr_doc_sync::DocSource::Core,
                    period: Duration::from_millis(200),
                },
            )
            .unwrap_or_else(|e| panic!("start: {e}")),
        );
    });
    let deadline = Instant::now() + Duration::from_secs(10);
    while view.update(cx, |this, cx| {
        this.poll_terminal(cx);
        this.core_tabs().len() < TERMINALS.len() || !this.terminal.live.connected
    }) {
        assert!(Instant::now() < deadline, "the document's tabs");
        std::thread::sleep(Duration::from_millis(5));
    }
    (view, cx, host)
}

/// The host's list says `title` of the agent in every terminal.
fn agents_say(view: &Entity<Smoke>, cx: &mut VisualTestContext, title: &str) {
    view.update(cx, |this, _| {
        let core = this
            .terminal
            .core
            .as_ref()
            .unwrap_or_else(|| panic!("core"));
        let statuses = TERMINALS.map(|address| {
            let mut status = raw(address, Some("working"));
            if let Some(status) = &mut status.status {
                status.title = title.into();
            }
            status
        });
        core.statuses_mailbox().publish(statuses.to_vec());
    });
}

fn row(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Vec<String> {
    view.read_with(cx, |this, _| {
        this.row_tabs()
            .into_iter()
            .map(|(_, name, _)| name)
            .collect()
    })
}

fn agents(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Vec<String> {
    view.read_with(cx, |this, _| {
        let hosts = herdr2_hosts(&this.shell.sidebar, &this.terminal, &this.board.hidden);
        let mut agents = hosts
            .iter()
            .flat_map(|host| &host.agents)
            .map(|line| (line.row.identity.pane.clone(), line.row.name.clone()))
            .collect::<Vec<_>>();
        agents.sort();
        agents.into_iter().map(|(_, name)| name).collect()
    })
}

#[gpui::test]
fn issue_2157_a_generated_tab_name_follows_the_agents_title(cx: &mut TestAppContext) {
    let (view, cx, host) = window(cx);
    assert_eq!(
        row(&view, cx),
        ["1 · tab 5", "2", "3 · logs", "4 · Tab 12", "5 · tab 5 fix"],
        "nothing runs yet"
    );
    for title in ["π > testtest", "fix login"] {
        agents_say(&view, cx, title);
        assert_eq!(
            row(&view, cx),
            [
                format!("1 · {title}"),
                format!("2 · {title}"),
                "3 · logs".to_owned(),
                format!("4 · {title}"),
                "5 · tab 5 fix".to_owned(),
            ]
        );
        assert_eq!(
            agents(&view, cx),
            [
                title.to_owned(),
                title.to_owned(),
                format!("logs · {title}"),
                title.to_owned(),
                format!("tab 5 fix · {title}"),
            ]
        );
    }
    // The name on the screen is not the tab's: Rename starts empty, and
    // nothing was written to the document.
    view.update(cx, |this, _| {
        let names = crate::shell::rename::herdr2::doc_names(&this.terminal);
        let name = |id: &str| {
            names
                .as_ref()
                .map(|names| names.name(&RenameObject::Tab(id.into())))
        };
        assert_eq!(name("tb1").as_deref(), Some(""));
        assert_eq!(name("tb3").as_deref(), Some("logs"));
    });
    assert!(host.doc().sets().is_empty());
}

/// Issue 1031: a plain program's title counts too; a shell's prompt does not.
#[gpui::test]
fn issue_1031_an_unnamed_tab_follows_the_title_its_terminal_set(cx: &mut TestAppContext) {
    let (view, cx, _host) = window(cx);
    let titled = |title: &str| Fact {
        title: title.into(),
        program: "zsh".into(),
        ..Fact::default()
    };
    view.update(cx, |this, _| {
        let core = this
            .terminal
            .core
            .as_ref()
            .unwrap_or_else(|| panic!("core"));
        let mailbox = core.statuses_mailbox();
        mailbox.publish_facts(Facts::from([
            ("t1".to_owned(), titled("make watch")),
            ("t2".to_owned(), titled("me@box: ~/src")),
        ]));
        mailbox.publish(TERMINALS.map(|address| raw(address, None)).to_vec());
    });
    assert_eq!(row(&view, cx)[..2], ["1 · make watch", "2"]);
}
