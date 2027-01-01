//! herdr-app #1976: terminals in no space (parked on the desktop, or begun
//! by `hc run`) have a row of their own. It opens them and writes nothing.
use super::super::sidebar::{CoreRow, herdr2_hosts};
use crate::{
    app::Smoke,
    core::{Command, Session, herdr_doc_sync},
    core_mock::{Host, doc::startup_probe},
    shell::{sidebar::model::HostEntry, single_pane::Mailbox},
};
use gpui::{Entity, TestAppContext, VisualTestContext};
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

const ROW: &str = "Not in a space";

fn document() -> Value {
    serde_json::from_str(include_str!("../../../fixtures/herdr-app/two-spaces.json"))
        .unwrap_or_else(|e| panic!("fixture: {e}"))
}

fn connected<'a>(
    cx: &'a mut TestAppContext,
    host: &Host,
    name: &'static str,
    root: &Path,
) -> (Entity<Smoke>, &'a mut VisualTestContext) {
    let (backend, _) = host.recorded(false).unwrap_or_else(|e| panic!("mock: {e}"));
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let root = root.to_owned();
    view.update(cx, |this, _| {
        this.select_host(name);
        let generation = this.terminal.link.reset_for_core();
        this.terminal.core_mode = true;
        this.terminal.live = crate::live::Live::default();
        this.terminal.core = Some(
            Session::start_doc(
                name.into(),
                generation,
                this.terminal.link.inbox.clone(),
                move || Ok(backend),
                Some(root),
                Mailbox::detached(),
                herdr_doc_sync::DocPlan {
                    source: herdr_doc_sync::DocSource::Core,
                    period: Duration::from_millis(200),
                },
            )
            .unwrap_or_else(|e| panic!("start: {e}")),
        );
    });
    (view, cx)
}

fn until(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    what: &str,
    done: impl Fn(&Smoke) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !view.update(cx, |this, cx| {
        this.poll_terminal(cx);
        done(this)
    }) {
        assert!(Instant::now() < deadline, "{what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn host_row(this: &Smoke) -> Option<HostEntry> {
    let hosts = herdr2_hosts(&this.shell.sidebar, &this.terminal, &this.board.hidden);
    hosts.into_iter().next()
}

/// The rows: name, tabs, current.
fn rows(this: &Smoke) -> Vec<(String, usize, bool)> {
    let spaces = host_row(this).map_or_else(Vec::new, |row| row.spaces);
    let spaces = spaces.into_iter();
    spaces.map(|s| (s.name, s.tabs, s.current)).collect()
}

fn panes(this: &Smoke) -> Vec<Vec<String>> {
    this.core_tabs().into_iter().map(|tab| tab.panes).collect()
}

/// Taps the row called `name`.
fn open(view: &Entity<Smoke>, cx: &mut VisualTestContext, name: &str) {
    view.update(cx, |this, cx| {
        let row = host_row(this).unwrap_or_else(|| panic!("host row"));
        let space = row.spaces.iter().find(|space| space.name == name);
        let space = space.unwrap_or_else(|| panic!("no row {name}: {:?}", rows(this)));
        let target = CoreRow::Space(space.id.clone());
        this.open_herdr2_row(&row.host, &row.boot, row.generation, target, cx)
            .unwrap_or_else(|e| panic!("open {name}: {e}"));
    });
}

/// Every layout file the iPad keeps, as text.
fn files(root: &PathBuf) -> String {
    let entries = std::fs::read_dir(root).into_iter().flatten().flatten();
    let texts = entries.filter_map(|entry| std::fs::read_to_string(entry.path()).ok());
    texts.collect()
}

#[gpui::test]
fn issue_1976_terminals_in_no_space_open_from_a_row_of_their_own(cx: &mut TestAppContext) {
    let root = std::env::temp_dir().join(format!("yebisu-unplaced-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let host = Host::default();
    host.set_live(&["t1", "t2", "t30", "t8", "t9", "box/t7"]);
    host.doc().set_silent(document());
    host.doc().describe("t9", json!({"name": "probe"}));
    let (view, cx) = connected(cx, &host, "unplaced", &root);
    let row = |tabs: usize, current: bool| (ROW.to_owned(), tabs, current);
    until(&view, cx, "the row comes last", |this| {
        rows(this).get(2) == Some(&row(2, false)) && rows(this).len() == 3
    });
    assert!(view.read_with(cx, |this, _| rows(this)[0].2), "not chosen");
    open(&view, cx, ROW);
    until(&view, cx, "both terminals as tabs", |this| {
        panes(this) == [["t8"], ["t9"]] && rows(this)[2] == row(2, true)
    });
    view.read_with(cx, |this, _| {
        assert_eq!(this.core_tabs()[1].label, "probe");
        assert!(rows(this)[..2].iter().all(|(_, _, current)| !current));
    });
    let attached = host.doc().attachments();
    assert_eq!(attached.last().map(String::as_str), Some("t8"));
    let second = view.read_with(cx, |this, _| this.core_tabs()[1].id.clone());
    view.update(cx, |this, _| {
        this.try_core_command(Command::SelectTab(second))
            .unwrap_or_else(|e| panic!("select: {e}"));
    });
    until(&view, cx, "the second one drawn", |this| {
        this.core_tabs().get(1).is_some_and(|tab| tab.active)
    });
    // Several reads later nothing was written: not to the document, not a
    // label, not a tab of the iPad's own.
    std::thread::sleep(Duration::from_millis(700));
    assert!(host.doc().sets().is_empty());
    assert_eq!(host.doc().labels("t8"), json!({}));
    assert!(host.doc().runs().is_empty());
    let saved = files(&root);
    assert!(saved.contains("\"tabs\""), "a layout file: {saved}");
    for terminal in ["\"t8\"", "\"t9\"", "not-in-a-space"] {
        assert!(!saved.contains(terminal), "{terminal} in {saved}");
    }
    // The drawn one gets a space on the desktop: it stays on screen, there.
    let mut value = document();
    let block = json!({"id": "p9", "type": "block", "content": {"terminal": "t9"}});
    let tab = json!({"id": "tb9", "name": "", "root":
        {"id": "tb9", "type": "row", "children": [block]}});
    if let Some(tabs) = value["spaces"][1]["tabs"].as_array_mut() {
        tabs.push(tab);
    }
    host.doc().set_external(value);
    until(&view, cx, "t9 in its space", |this| {
        let tab = this.core_tabs().into_iter().find(|tab| tab.active);
        rows(this)[1].2 && rows(this)[2] == row(1, false) && tab.is_some_and(|t| t.panes == ["t9"])
    });
    // The last one ends: the row goes.
    host.end("t8", "exited");
    until(&view, cx, "no row", |this| rows(this).len() == 2);
    assert!(host.doc().sets().is_empty());
    view.update(cx, |this, _| drop(this.terminal.core.take()));
    let _ = std::fs::remove_dir_all(root);
}

/// The iPad's own actions while the row is open: its tabs cannot be split,
/// New tab is a tab of the iPad's own, and closing the last one ends the
/// row. None of it writes the document.
#[gpui::test]
fn issue_1976_actions_in_the_row_write_nothing(cx: &mut TestAppContext) {
    let root = std::env::temp_dir().join(format!("yebisu-unplaced-act-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let host = Host::default();
    host.set_live(&["t1", "t2", "t30", "t8"]);
    host.doc().set_silent(document());
    let (view, cx) = connected(cx, &host, "unplaced", &root);
    until(&view, cx, "the row", |this| rows(this).len() == 3);
    open(&view, cx, ROW);
    until(&view, cx, "t8 drawn", |this| panes(this) == [["t8"]]);
    let send = |cx: &mut VisualTestContext, command: Command| {
        view.update(cx, |this, _| {
            this.try_core_command(command)
                .unwrap_or_else(|e| panic!("send: {e}"));
        });
    };
    send(cx, Command::SplitInDirection(false));
    until(&view, cx, "no split", |this| {
        this.terminal.live.status.contains("can't be")
    });
    assert!(host.doc().runs().is_empty(), "a split's terminal started");
    send(cx, Command::NewTab);
    until(&view, cx, "an iPad-only tab", |this| {
        let rows = rows(this);
        rows.len() == 4 && rows[2] == ("default".into(), 1, true) && rows[3].0 == ROW
    });
    assert_eq!(host.doc().runs().len(), 1);
    open(&view, cx, ROW);
    until(&view, cx, "t8 again", |this| panes(this) == [["t8"]]);
    // A new tab that ends at once leaves the row drawn.
    host.doc().end_before_attach("t4");
    let epoch = view.read_with(cx, |this, _| this.terminal.live.input_epoch);
    send(cx, Command::NewTab);
    until(&view, cx, "back in the row", |this| {
        this.terminal.live.input_epoch > epoch && host.doc().runs().len() == 2
    });
    host.end("t4", "exited");
    until(&view, cx, "only t8", |this| panes(this) == [["t8"]]);
    let id = view.read_with(cx, |this, _| this.core_tabs()[0].id.clone());
    send(cx, Command::CloseTab(id));
    until(&view, cx, "no row", |this| {
        rows(this).iter().all(|(name, ..)| name != ROW) && !panes(this).is_empty()
    });
    assert!(host.doc().sets().is_empty());
    view.update(cx, |this, _| drop(this.terminal.core.take()));
    let _ = std::fs::remove_dir_all(root);
}

/// A read asks for the document and then for the terminals. One closed here
/// after that is still in the read that arrives: it must not come back, not
/// in the row and not in a space, until the next read.
#[gpui::test]
fn a_tab_closed_during_a_read_stays_closed(cx: &mut TestAppContext) {
    for (name, space, terminal) in [("stale-row", ROW, "t8"), ("stale-space", "", "t2")] {
        let root = std::env::temp_dir().join(format!("yebisu-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let host = Host::default();
        host.set_live(&["t1", "t2", "t30", "t8", "t9"]);
        host.doc().set_silent(document());
        let (view, cx) = connected(cx, &host, name, &root);
        until(&view, cx, "the row", |this| rows(this).len() == 3);
        if !space.is_empty() {
            open(&view, cx, space);
        }
        let holds = |this: &Smoke| panes(this).iter().flatten().any(|id| id == terminal);
        until(&view, cx, "its tab", holds);
        let id = view.read_with(cx, |this, _| {
            let mut tabs = this.core_tabs().into_iter();
            let tab = tabs.find(|tab| tab.panes == [terminal]);
            tab.unwrap_or_else(|| panic!("no tab of {terminal}")).id
        });
        // The reader has its list, and holds it.
        let first = startup_probe::install(name, "doc-listed", true);
        host.doc().set_external(document());
        assert!(first.wait(), "no read");
        view.update(cx, |this, _| {
            this.try_core_command(Command::CloseTab(id))
                .unwrap_or_else(|e| panic!("close: {e}"));
        });
        until(&view, cx, "the tab goes", |this| !holds(this));
        let attached = host.doc().attachments();
        let second = startup_probe::install(name, "doc-listed", true);
        first.release();
        assert!(second.wait(), "no second read");
        // The read of before the close is there to take, and no later one.
        let deadline = Instant::now() + Duration::from_millis(300);
        while Instant::now() < deadline {
            view.update(cx, |this, cx| {
                this.poll_terminal(cx);
                assert!(!holds(this), "{terminal} came back: {:?}", panes(this));
                assert_eq!(rows(this).len(), 3, "{:?}", rows(this));
            });
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(
            !host.doc().attachments()[attached.len()..].contains(&terminal.to_owned()),
            "attached again"
        );
        startup_probe::remove(name, "doc-listed");
        second.release();
        view.update(cx, |this, _| drop(this.terminal.core.take()));
        let _ = std::fs::remove_dir_all(root);
    }
}
