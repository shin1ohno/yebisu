//! Another app or a tool on the host rearranges or fills the drawn layout
//! (issues 1451 and 1814).
use super::*;

/// #1451: an agent on the host turns the drawn tab's row into a column. The
/// panes move and both terminals learn their new size, with no output needed.
#[test]
fn issue_1451_a_layout_rearranged_elsewhere_is_drawn_at_once() {
    let worker = worker(seeded("two-spaces"));
    worker.send(Command::SplitInDirection(false));
    let panes = |worker: &Worker| {
        let live = worker.live();
        let panes = live.surface.map(|surface| surface.panes.clone());
        let panes = panes.unwrap_or_default().into_iter();
        panes
            .map(|p| (p.rect.x, p.rect.y, p.inner_rect.width))
            .collect::<Vec<_>>()
    };
    wait_until("two panes side by side", || {
        let panes = panes(&worker);
        panes.len() == 2 && panes[1].0 > 0 && panes[1].1 == 0
    });
    wait_until("the split in the document", || {
        !worker.host.doc().sets().is_empty()
    });
    let narrow = panes(&worker)[0].2;
    let (mut value, _) = worker.host.doc().doc();
    value["spaces"][0]["tabs"][0]["root"]["type"] = json!("column");
    worker.host.doc().set_external(value);
    wait_until("the panes above each other", || {
        let panes = panes(&worker);
        panes.len() == 2 && panes[1].0 == 0 && panes[1].1 > 0
    });
    assert!(panes(&worker)[0].2 > narrow, "a pane keeps its old width");
    let resized = |id: &str| worker.host.doc().columns(id);
    wait_until("both terminals told of the full width", || {
        let ids = worker.space_tabs(0)[0]["root"]["children"].clone();
        let ids = ids.as_array().cloned().unwrap_or_default();
        ids.iter().all(|block| {
            let id = block["content"]["terminal"].as_str().unwrap_or_default();
            resized(id).is_some_and(|cols| cols > narrow)
        })
    });
}

fn label(worker: &Worker, address: &str, tab: &str) {
    let labels = json!({"herdr.space": B1, "herdr.tab": tab, "herdr.seen": "0"});
    worker.host.doc().record_labels(address, &labels);
}

/// #1814: `hc run` with labels starts terminals for a new tab while no Mac
/// app is open. The tab appears, once, and no other terminal is moved.
#[test]
fn issue_1814_a_terminal_a_tool_labelled_gets_its_tab() {
    const NEW: &str = "tb000000000000000000000000000000aa";
    let worker = worker(seeded("two-spaces"));
    label(&worker, "t9", NEW);
    label(&worker, "t11", NEW);
    // Not for this document: another space, another machine, no tab.
    let unknown = json!({"herdr.space": "spff", "herdr.tab": "tbff"});
    worker.host.doc().record_labels("t12", &unknown);
    label(&worker, "box/t9", "tb000000000000000000000000000000bb");
    worker
        .host
        .set_live(&["t1", "t2", "t30", "t9", "t10", "t11", "t12", "box/t9"]);
    wait_until("the labelled terminals in one new tab", || {
        worker.space_tabs(0).len() == 3
            && worker.host.doc().named_terminals().contains(&"t11".into())
    });
    let tab = &worker.space_tabs(0)[2];
    assert_eq!(tab["id"], json!(NEW));
    let blocks = tab["root"]["children"].as_array().map(Vec::len);
    assert_eq!(blocks, Some(2), "{tab}");
    let written = worker.host.doc().sets().len();
    assert_eq!(written, 2, "one write for each terminal");
    std::thread::sleep(Duration::from_millis(700));
    assert_eq!(worker.host.doc().sets().len(), written);
    let named = worker.host.doc().named_terminals();
    for other in ["t10", "t12", "box/t9"] {
        assert!(!named.contains(&other.to_owned()), "{other} was moved");
    }
}

fn tabs_with(worker: &Worker, id: &str) -> usize {
    let (value, _) = worker.host.doc().doc();
    let spaces = value["spaces"].as_array().into_iter().flatten();
    let tabs = spaces.flat_map(|space| space["tabs"].as_array().into_iter().flatten());
    tabs.filter(|tab| tab["id"] == json!(id)).count()
}

/// Two terminals labelled for one new tab, and our write of the first held.
fn a_held_adoption(tab: &str) -> Worker {
    let worker = worker(seeded("two-spaces"));
    label(&worker, "t9", tab);
    label(&worker, "t11", tab);
    worker.host.doc().hold_sets();
    worker.host.set_live(&["t1", "t2", "t30", "t9", "t11"]);
    wait_until("our write waits", || worker.host.doc().waiting_sets() == 1);
    worker
}

fn both_in_one_tab(worker: &Worker, tab: &str) {
    wait_until("both terminals have a place", || {
        let named = worker.host.doc().named_terminals();
        ["t9", "t11"].iter().all(|t| named.contains(&(*t).into()))
    });
    assert_eq!(tabs_with(worker, tab), 1, "tabs with one id");
}

/// #1814: another client makes the labelled tab while our write is on its way.
#[test]
fn issue_1814_two_apps_make_a_labelled_tab_once() {
    const NEW: &str = "tb000000000000000000000000000000aa";
    let worker = a_held_adoption(NEW);
    let (mut value, _) = worker.host.doc().doc();
    let theirs = json!({"id": NEW, "name": "", "root": {"id": NEW, "type": "row", "children": [
        {"id": "p11", "type": "block", "content": {"terminal": "t11"}}]}});
    if let Some(tabs) = value["spaces"][0]["tabs"].as_array_mut() {
        tabs.push(theirs);
    }
    worker.host.doc().set_external(value);
    worker.host.doc().release_sets();
    both_in_one_tab(&worker, NEW);
}

/// #1814: the terminal list fails once after the first of two is taken in.
#[test]
fn issue_1814_a_failed_list_makes_no_second_tab() {
    const NEW: &str = "tb000000000000000000000000000000aa";
    let worker = a_held_adoption(NEW);
    worker.host.doc().fail_lists(1);
    worker.host.doc().release_sets();
    both_in_one_tab(&worker, NEW);
}

/// #1814: another app closes a tab whose program is slow to end.
#[test]
fn issue_1814_a_tab_closed_elsewhere_stays_closed() {
    let worker = worker(seeded("two-spaces"));
    label(&worker, "t2", "tb00000000000000000000000000000016");
    worker.host.set_live(&["t1", "t2", "t30"]);
    let reads = || {
        let methods = worker.host.doc().methods();
        let lists = methods.iter().filter(|m| *m == "terminal.list");
        lists.count()
    };
    let before = reads();
    wait_until("the tab was read", || reads() >= before + 2);
    let (mut value, _) = worker.host.doc().doc();
    if let Some(tabs) = value["spaces"][0]["tabs"].as_array_mut() {
        tabs.truncate(1);
    }
    worker.host.doc().set_external(value);
    // Longer than the wait for the app that started a terminal.
    let before = reads();
    wait_until("five more reads", || reads() >= before + 5);
    assert!(worker.host.doc().sets().is_empty(), "the tab was put back");
}

fn focused(worker: &Worker) -> Option<String> {
    let shown = worker.live().snapshot?;
    shown.focused_pane_id.clone()
}

/// A drawn tab of two panes, `t1` and a new one, which has the focus.
fn two_panes() -> (Worker, Option<String>) {
    let worker = worker(seeded("two-spaces"));
    let first = focused(&worker);
    worker.send(Command::SplitInDirection(false));
    wait_until("the split in the document", || {
        !worker.host.doc().sets().is_empty()
    });
    wait_until("the new pane has the focus", || {
        focused(&worker).is_some_and(|pane| Some(pane) != first)
    });
    let focus = focused(&worker);
    (worker, focus)
}

/// #1814: keys go on to the pane the person types in when a tool's terminal
/// joins its tab.
#[test]
fn issue_1814_the_focus_stays_when_a_terminal_joins_the_tab() {
    let (worker, focus) = two_panes();
    let mut live = worker.host.doc().named_terminals();
    label(&worker, "t9", TB15);
    live.push("t9".into());
    let live = live.iter().map(String::as_str).collect::<Vec<_>>();
    worker.host.set_live(&live);
    wait_until("three panes drawn", || {
        let surface = worker.live().surface;
        surface.is_some_and(|surface| surface.panes.len() == 3)
    });
    assert_eq!(focused(&worker), focus);
}

/// #1451: an agent swaps the panes; the focus goes with its terminal.
#[test]
fn issue_1451_the_focus_follows_a_pane_moved_elsewhere() {
    let (worker, second) = two_panes();
    // The first pane, so that "the first one" is wrong after the swap.
    worker.send(Command::Focus(0));
    wait_until("the first pane has the focus", || {
        focused(&worker) != second
    });
    let focus = focused(&worker);
    let left = |worker: &Worker| {
        let panes = worker.live().surface.map(|surface| surface.panes.clone());
        let panes = panes.unwrap_or_default();
        panes
            .iter()
            .find(|pane| pane.rect.x == 0)
            .map(|pane| pane.pane_id.clone())
    };
    assert_eq!(
        left(&worker),
        focus,
        "fixture: the first pane is on the left"
    );
    let (mut value, _) = worker.host.doc().doc();
    if let Some(panes) = value["spaces"][0]["tabs"][0]["root"]["children"].as_array_mut() {
        panes.reverse();
    }
    worker.host.doc().set_external(value);
    wait_until("the panes changed places", || left(&worker) == second);
    assert_eq!(focused(&worker), focus);
}
