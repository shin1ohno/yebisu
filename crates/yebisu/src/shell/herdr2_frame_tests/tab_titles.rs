//! Issues 2157 and 1031: what the tab bar and AGENTS call a document tab that
//! nobody named, while the program in it changes its title.
use crate::{
    app::Smoke,
    core::{Session, herdr_doc_sync},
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

/// The host's next list, as the status poll takes one.
fn listed(view: &Entity<Smoke>, cx: &mut VisualTestContext, list: serde_json::Value) {
    let list: Vec<sheprd_core_client::wire::Terminal> =
        serde_json::from_value(list).unwrap_or_else(|e| panic!("list: {e}"));
    view.read_with(cx, |this, _| {
        let core = this.terminal.core.as_ref();
        let core = core.unwrap_or_else(|| panic!("core"));
        core.statuses_mailbox().publish_list(&list);
    });
}

/// The host's list says `title` of the agent in every terminal.
fn agents_say(view: &Entity<Smoke>, cx: &mut VisualTestContext, title: &str) {
    let list = TERMINALS.map(|address| {
        serde_json::json!({"address": address, "state": "live",
            "status": {"app": "omp", "state": "working", "title": title}})
    });
    listed(view, cx, serde_json::json!(list));
}

/// Waits until the tab row reads `wanted`: the names come with the rows.
fn rows_read(view: &Entity<Smoke>, cx: &mut VisualTestContext, wanted: &[String]) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        view.update(cx, |this, cx| this.poll_terminal(cx));
        let now = row(view, cx);
        if now == wanted {
            return;
        }
        assert!(Instant::now() < deadline, "{now:?}, not {wanted:?}");
        std::thread::sleep(Duration::from_millis(5));
    }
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
        rows_read(
            &view,
            cx,
            &[
                format!("1 · {title}"),
                format!("2 · {title}"),
                "3 · logs".to_owned(),
                format!("4 · {title}"),
                "5 · tab 5 fix".to_owned(),
            ],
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
/// A name the terminal was given comes before both.
#[gpui::test]
fn issue_1031_an_unnamed_tab_follows_the_title_its_terminal_set(cx: &mut TestAppContext) {
    let (view, cx, _host) = window(cx);
    let list = |name: Option<&str>| {
        let titles = ["make watch", "me@box: ~/src", "", "", ""];
        let list = TERMINALS.iter().zip(titles).map(|(address, title)| {
            serde_json::json!({"address": address, "state": "live", "title": title,
                "name": name.filter(|_| *address == "t1"),
                "foreground": {"pid": 7, "name": "zsh"}})
        });
        serde_json::Value::Array(list.collect())
    };
    for (name, first) in [(None, "1 · make watch"), (Some("api"), "1 · api")] {
        listed(&view, cx, list(name));
        let rest = ["2", "3 · logs", "4 · Tab 12", "5 · tab 5 fix"];
        let wanted: Vec<_> = std::iter::once(first).chain(rest).map(Into::into).collect();
        rows_read(&view, cx, &wanted);
    }
}
