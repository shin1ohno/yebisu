//! The worker while other apps change the `herdr-app` document it draws, and
//! while the user only looks around: the terminals follow a layout changed
//! elsewhere, none of them ends for it, looking writes nothing, and every
//! terminal started here comes back after the computer restarts.
use super::*;
use sheprd_backend::Size;

const TB16: &str = "tb00000000000000000000000000000016";
const B2: &str = "sp00000000000000000000000000000016";

fn block(pane: &str, terminal: &str, weight: f64) -> Value {
    json!({"id": pane, "type": "block", "size": {"weight": weight},
        "content": {"terminal": terminal}})
}

/// One space with one tab: `children` along `axis`.
fn one_tab(axis: &str, children: Value) -> Value {
    json!({"spaces": [{"id": "sp1", "name": "", "folder": "/w", "tabs": [
        {"id": "tb1", "name": "", "root":
            {"id": "tb1", "type": axis, "children": children}}]}]})
}

fn size(cols: u16, rows: u16) -> Size {
    Size::new(cols, rows).unwrap_or_else(|e| panic!("{cols}x{rows}: {e}"))
}

impl Worker {
    /// Each drawn pane, its columns and its rows.
    fn drawn(&self) -> Vec<(String, u16, u16)> {
        let live = self.live();
        let panes = live.surface.iter().flat_map(|surface| &surface.panes);
        panes
            .map(|p| (p.pane_id.clone(), p.rect.width, p.rect.height))
            .collect()
    }

    fn shows(&self, terminals: &[&str]) -> bool {
        let drawn = self.drawn();
        drawn.iter().map(|(id, ..)| id).eq(terminals)
    }

    /// Waits until `t1` and `t2` are drawn with `rects` and the core was
    /// told exactly those sizes; no local resize helps.
    fn settles(&self, what: &str, rects: [(&str, u16, u16); 2]) {
        let want = rects.map(|(id, cols, rows)| (id.to_owned(), cols, rows));
        wait_until(what, || self.drawn() == want);
        wait_until(&format!("{what}: the sizes sent"), || {
            rects
                .iter()
                .all(|(id, cols, rows)| self.host.doc().last_size(id) == Some((*cols, *rows)))
        });
    }
}

/// herdr-app #1696: a divider moved, a split turned or two panes swapped in
/// the desktop app: each terminal gets the size its pane now has.
#[test]
fn issue_1696_panes_changed_elsewhere_give_the_terminals_their_new_sizes() {
    let host = Host::default();
    host.doc().set_silent(one_tab(
        "column",
        json!([block("p1", "t1", 2.0), block("p2", "t2", 1.0)]),
    ));
    let worker = worker(host);
    worker.send(Command::Resize(size(80, 61)));
    worker.settles("the first layout", [("t1", 80, 40), ("t2", 80, 20)]);
    let elsewhere = |axis, children| worker.host.doc().set_external(one_tab(axis, children));
    elsewhere(
        "column",
        json!([block("p1", "t1", 1.0), block("p2", "t2", 2.0)]),
    );
    worker.settles("the moved divider", [("t1", 80, 20), ("t2", 80, 40)]);
    elsewhere(
        "column",
        json!([block("p2", "t2", 2.0), block("p1", "t1", 1.0)]),
    );
    worker.settles("the swap", [("t2", 80, 40), ("t1", 80, 20)]);
    elsewhere(
        "row",
        json!([block("p2", "t2", 1.0), block("p1", "t1", 1.0)]),
    );
    worker.settles("the turned split", [("t2", 39, 61), ("t1", 39, 61)]);
    assert!(worker.host.doc().sets().is_empty());
}

/// herdr-app #1497: connecting, changing space or tab and resizing are not
/// edits: the layout the user arranged on the computer stays byte for byte.
#[test]
fn issue_1497_looking_around_never_rewrites_the_shared_layout() {
    let text = include_str!("../../fixtures/herdr-app/tree-px.json");
    let mut value: Value = serde_json::from_str(text).unwrap_or_else(|e| panic!("tree-px: {e}"));
    let other = fixture("two-spaces")["spaces"][1].clone();
    if let Some(spaces) = value["spaces"].as_array_mut() {
        spaces.push(other);
    }
    let host = Host::default();
    host.set_live(&["t1", "t2", "t3", "t4", "t30"]);
    host.doc().set_silent(value);
    let original = host.doc().doc();
    let worker = worker(host);
    worker.send(Command::Resize(size(97, 31)));
    let a = "sp0000000000000000000000000000000a";
    for (command, shown) in [
        (Command::SelectDocSpace(Some(B2.into())), &["t30"][..]),
        (Command::SelectDocSpace(Some(a.into())), &["t1", "t2"]),
        (
            Command::SelectTab("tb0000000000000000000000000000000c".into()),
            &["t3", "t4"],
        ),
        (Command::ToggleZoom, &["t3"]),
        (Command::ToggleZoom, &["t3", "t4"]),
        (Command::Focus(1), &["t3", "t4"]),
    ] {
        worker.send(command);
        wait_until(&format!("{shown:?}"), || worker.shows(shown));
    }
    worker.send(Command::Resize(size(120, 40)));
    wait_until("the resize", || {
        let live = worker.live();
        live.surface
            .is_some_and(|surface| surface.frame.width == 120)
    });
    let reads = || {
        let methods = worker.host.doc().methods();
        methods.iter().filter(|m| *m == "doc.get").count()
    };
    let before = reads();
    wait_until("two more polls", || reads() >= before + 2);
    assert!(worker.host.doc().sets().is_empty(), "a doc.set was sent");
    assert_eq!(worker.host.doc().doc(), original);
}

/// herdr-app #861: a layout that drops the tab or the space on screen ends
/// no terminal; the agent is there again when the layout is.
#[test]
fn issue_861_a_layout_change_elsewhere_never_ends_a_terminal() {
    let host = seeded("two-spaces");
    host.set_live(&["t1", "t2", "t30"]);
    let worker = worker(host);
    wait_until("t1 drawn", || worker.shows(&["t1"]));
    let original = worker.host.doc().doc().0;
    let mut without_tab = original.clone();
    if let Some(tabs) = without_tab["spaces"][0]["tabs"].as_array_mut() {
        tabs.retain(|tab| tab["id"] != TB15);
    }
    let mut without_space = original.clone();
    if let Some(spaces) = without_space["spaces"].as_array_mut() {
        spaces.retain(|space| space["id"] != B1);
    }
    let alive = || listed(&worker.host, &["t1", "t2", "t30"]) == [true; 3];
    for (value, shown) in [(without_tab, "t2"), (without_space, "t30")] {
        worker.host.doc().set_external(value);
        wait_until(shown, || worker.shows(&[shown]));
        assert!(alive(), "a terminal ended while {shown} was drawn");
    }
    worker.host.doc().set_external(original);
    worker.send(Command::SelectDocSpace(Some(B1.into())));
    wait_until("t1 drawn again", || worker.shows(&["t1"]));
    assert!(alive());
    let methods = worker.host.doc().methods();
    let ending = |m: &&String| matches!(m.as_str(), "terminal.kill" | "server.stop");
    assert_eq!(methods.iter().find(ending), None);
    assert!(worker.host.doc().sets().is_empty(), "a doc.set was sent");
    // The probe sees a kill when there is one.
    worker.send(Command::CloseTab(TB16.into()));
    wait_until("the kill of a closed tab", || {
        let methods = worker.host.doc().methods();
        methods.iter().any(|m| m == "terminal.kill")
    });
}

/// herdr-app #2146: a computer that restarts brings back only terminals
/// started with `keep`, so each way to start one here asks for it.
#[test]
fn issue_2146_every_terminal_started_here_survives_a_restart() {
    let worker = worker(seeded("two-spaces"));
    let started = |count: usize| {
        wait_until(&format!("{count} terminals started"), || {
            worker.host.doc().runs().len() == count
        });
    };
    worker.send(Command::NewTab);
    started(1);
    worker.send(Command::SplitInDirection(false));
    started(2);
    worker.send(Command::NewDocSpace(1));
    started(3);
    // A host without the document: the first tab of an empty space, New
    // tab and Split.
    let plain = Host::default();
    plain.set_live(&[]);
    let (backend, _) = plain
        .recorded(false)
        .unwrap_or_else(|e| panic!("mock core: {e}"));
    let session = Session::start(
        "keep-2146".into(),
        1,
        Arc::new(Mutex::new(Live::default())),
        move || Ok(backend),
        None,
        crate::shell::single_pane::Mailbox::detached(),
    )
    .unwrap_or_else(|e| panic!("start: {e}"));
    for command in [Command::NewTab, Command::SplitInDirection(true)] {
        session
            .send(command)
            .unwrap_or_else(|e| panic!("send: {e}"));
    }
    wait_until("three terminals without a document", || {
        plain.doc().runs().len() == 3
    });
    for (address, keep) in [worker.host.doc().run_keeps(), plain.doc().run_keeps()].concat() {
        assert!(keep, "{address} is lost when the computer restarts");
    }
}
