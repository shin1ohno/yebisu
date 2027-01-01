//! Reports about what tabs and spaces are called, hidden panes, panels of
//! other apps and spaces that vanish.
use super::*;
use crate::core::{TabInfo, seen::Seen, status::StatusMailbox};
use serde_json::json;
use sheprd_core_client::wire::Terminal;

fn terminals(list: Value) -> Vec<Terminal> {
    let mut list = list;
    for terminal in list.as_array_mut().into_iter().flatten() {
        terminal["state"] = json!("live");
    }
    serde_json::from_value(list).unwrap_or_else(|e| panic!("terminals: {e}"))
}

/// The status poll's list.
fn note(statuses: &StatusMailbox, terminals: &[Terminal]) {
    statuses.note(std::time::Instant::now(), terminals, ("", ""));
}

/// A read of `value` with `seen` told `list`, as the reader makes one.
fn read(value: &Value, seen: &mut Seen, list: Value) -> DocSnapshot {
    let list = terminals(list);
    seen.note(&list);
    let live = list.iter().map(|t| t.address.as_str()).collect::<Vec<_>>();
    DocSnapshot {
        seen: seen.clone(),
        ..snapshot(value, &live)
    }
}

fn block(tab: &str, name: &str, terminal: &str) -> Value {
    json!({"id": tab, "name": name, "root": {"id": tab, "type": "row", "children": [
        {"id": format!("p{tab}"), "type": "block", "content": {"terminal": terminal}}]}})
}

fn space(tabs: Value) -> Value {
    json!({"spaces": [{"id": SP1, "name": "", "folder": "/w/a", "tabs": tabs}]})
}

fn rows(doc: &DocTabs, workspace: &Workspace) -> Vec<crate::core::DocSpace> {
    match doc.catalog(workspace).map(|catalog| catalog.state) {
        Some(DocRows::Readable(spaces)) => spaces,
        other => panic!("rows: {other:?}"),
    }
}

fn labels(tabs: &[TabInfo]) -> Vec<&str> {
    tabs.iter().map(|tab| tab.label.as_str()).collect()
}

/// An unnamed space is called after where its first terminal is. When the
/// host stops telling, the name stays and says that it is not confirmed.
#[test]
fn issue_2069_a_space_never_goes_back_to_the_launch_folder() {
    let value = space(json!([block("tb1", "", "t1")]));
    let (mut doc, mut workspace) = (DocTabs::default(), Workspace::default());
    let mut seen = Seen::default();
    let mut shown = |foreground: Value, other: Value| {
        let list = json!([{"address": "t1", "cwd": "/w/a", "foreground": foreground}, other]);
        doc.take(read(&value, &mut seen, list), &mut workspace);
        let row = rows(&doc, &workspace).remove(0);
        (row.name, row.unconfirmed)
    };
    let at = |folder: &str| json!({"pid": 7, "name": "zsh", "cwd": folder});
    // A core that never tells a folder: nothing is known to be hidden.
    let silent = json!({"address": "t2"});
    assert_eq!(shown(Value::Null, silent.clone()), ("a".into(), false));
    // It tells others: this one's folder may not be the launch folder.
    let told = json!({"address": "t2", "foreground": at("/w/z")});
    assert_eq!(shown(Value::Null, told), ("a".into(), true));
    let mut shown = |foreground: Value| shown(foreground, silent.clone());
    assert_eq!(shown(at("/w/b")), ("b".into(), false));
    assert_eq!(shown(Value::Null), ("b".into(), true));
    // `exec codex`: a process whose folder cannot be read.
    assert_eq!(shown(at("")), ("b".into(), true));
    assert_eq!(shown(at("/w/c")), ("c".into(), false));
}

/// A tab without a name follows its terminal's title, in the tab row and in
/// the catalog, and a name the user gave stays.
#[test]
fn issue_1933_an_unnamed_tab_shows_its_terminals_title() {
    let value = space(json!([
        block("tb1", "", "t1"),
        block("tb2", "logs", "t2"),
        block("tb3", "", "t3")
    ]));
    let list = |title: &str| {
        json!([{"address": "t1", "title": title}, {"address": "t2", "title": "zsh"},
            {"address": "t3"}])
    };
    let (mut doc, mut workspace) = (DocTabs::default(), Workspace::default());
    let mut seen = Seen::default();
    let both = |doc: &DocTabs, workspace: &Workspace, want: [&str; 3]| {
        let drawn = workspace.tabs.iter().map(|tab| tab.label.as_str());
        assert_eq!(drawn.collect::<Vec<_>>(), want);
        let rows = rows(doc, workspace);
        assert_eq!(labels(&rows[0].tabs), want);
        let auto = rows[0].tabs.iter().map(|tab| tab.auto_name);
        assert_eq!(auto.collect::<Vec<_>>(), [true, false, true]);
    };
    doc.take(read(&value, &mut seen, list("π > api")), &mut workspace);
    both(&doc, &workspace, ["π > api", "logs", "3"]);
    doc.take(read(&value, &mut seen, list("π > web")), &mut workspace);
    both(&doc, &workspace, ["π > web", "logs", "3"]);
    // Between two reads of the document, the status poll's list.
    let statuses = StatusMailbox::default();
    assert!(!doc.label(&statuses, &mut workspace));
    note(&statuses, &terminals(list("⠐ π > db\n")));
    assert!(doc.label(&statuses, &mut workspace));
    both(&doc, &workspace, ["π > db", "logs", "3"]);
    // An activity mark that turns is no new name.
    note(&statuses, &terminals(list("⠂ π > db\n")));
    assert!(!doc.label(&statuses, &mut workspace));
    // A read listed before that does not bring the old title back.
    doc.take(read(&value, &mut seen, list("π > web")), &mut workspace);
    both(&doc, &workspace, ["π > db", "logs", "3"]);
}

/// One order for every unnamed tab: the name the terminal was given, as on
/// its pane (#747), the agent's session, the terminal's title, the position.
#[test]
fn issue_1933_a_name_given_to_the_terminal_comes_before_its_titles() {
    let value = space(json!([block("tb1", "", "t1")]));
    let status = json!({"app": "claude-code", "state": "working", "title": "my-task"});
    let (mut doc, mut workspace) = (DocTabs::default(), Workspace::default());
    let mut seen = Seen::default();
    for (terminal, want) in [
        (
            json!({"address": "t1", "name": "api", "title": "zsh", "status": status}),
            "api",
        ),
        (
            json!({"address": "t1", "title": "zsh", "status": status}),
            "my-task",
        ),
        (json!({"address": "t1", "title": "zsh"}), "zsh"),
        (json!({"address": "t1"}), "1"),
    ] {
        doc.take(read(&value, &mut seen, json!([terminal])), &mut workspace);
        assert_eq!(workspace.tabs[0].label, want);
    }
    // The pane's own name in the document is a person's too (#1401).
    let mut named = value;
    named["spaces"][0]["tabs"][0]["root"]["children"][0]["title"] = json!("notes");
    let list = json!([{"address": "t1", "name": "api", "title": "zsh"}]);
    doc.take(read(&named, &mut seen, list), &mut workspace);
    assert_eq!(workspace.tabs[0].label, "notes");
}

/// The title of a program that ended does not stay on the tab, though the
/// core still lists it; a shell's own title stays through its programs.
#[test]
fn issue_1933_the_title_of_an_ended_program_leaves_the_tab() {
    let value = space(json!([block("tb1", "", "t1")]));
    let (mut doc, mut workspace) = (DocTabs::default(), Workspace::default());
    let mut seen = Seen::default();
    for (program, title, want) in [
        ("zsh", "~/api", "~/api"),
        ("cargo", "~/api", "~/api"),
        ("claude", "✳ fix tests", "fix tests"),
        ("-zsh", "✳ fix tests", "1"),
        ("zsh", "~/web", "~/web"),
        ("claude", "fix tests", "fix tests"),
        ("codex", "fix tests", "1"),
        // The core cannot tell what runs: nothing says that it ended.
        ("", "fix tests", "fix tests"),
    ] {
        let list = json!([{"address": "t1", "title": title,
            "foreground": {"pid": 7, "name": program}}]);
        doc.take(read(&value, &mut seen, list), &mut workspace);
        assert_eq!(workspace.tabs[0].label, want, "{program}: {title}");
    }
}

/// In a split tab the name follows the pane in use.
#[test]
fn issue_1933_a_split_tab_is_called_after_its_focused_pane() {
    let mut tab = block("tb1", "", "t1");
    let mut second = tab["root"]["children"][0].clone();
    second["id"] = json!("p2");
    second["content"]["terminal"] = json!("t2");
    if let Some(children) = tab["root"]["children"].as_array_mut() {
        children.push(second);
    }
    let value = space(json!([tab]));
    let list = json!([{"address": "t1", "title": "api"}, {"address": "t2", "title": "web"}]);
    let (mut doc, mut workspace) = (DocTabs::default(), Workspace::default());
    doc.take(read(&value, &mut Seen::default(), list), &mut workspace);
    assert_eq!(workspace.tabs[0].label, "api");
    workspace.tabs[0].layout.active = 1;
    assert!(doc.label(&StatusMailbox::default(), &mut workspace));
    assert_eq!(workspace.tabs[0].label, "web");
    assert_eq!(labels(&rows(&doc, &workspace)[0].tabs), ["web"]);
}

/// The official app names a tab it makes for an agent after the program.
/// That name gives way to the session's title; one a person gave does not.
#[test]
fn issue_618_a_tab_named_after_its_agent_follows_the_session_title() {
    let value = space(json!([
        block("tb1", "Claude Code", "t1"),
        block("tb2", "", "t2"),
        block("tb3", "logs", "t3")
    ]));
    let agent = |address: &str, title: &str| {
        json!({"address": address, "title": "✳ Claude Code",
            "status": {"app": "claude-code", "state": "working", "title": title}})
    };
    let (mut doc, mut workspace) = (DocTabs::default(), Workspace::default());
    let mut seen = Seen::default();
    for title in ["my-task", "other-task"] {
        let list = json!([
            agent("t1", title),
            agent("t2", "my-task"),
            agent("t3", title)
        ]);
        doc.take(read(&value, &mut seen, list), &mut workspace);
        let drawn = workspace.tabs.iter().map(|tab| tab.label.as_str());
        assert_eq!(drawn.collect::<Vec<_>>(), [title, "my-task", "logs"]);
        let auto = rows(&doc, &workspace)[0].tabs[0].auto_name;
        assert!(auto, "Rename starts empty, not with the live title");
    }
    // Another program runs there now: the stored name is all there is.
    let list = json!([{"address": "t1", "title": "vim"}, agent("t2", "a"), agent("t3", "b")]);
    doc.take(read(&value, &mut seen, list), &mut workspace);
    assert_eq!(workspace.tabs[0].label, "Claude Code");
}

/// A pane the official app hides is not drawn and makes no split, but stays
/// listed and can be focused; every write leaves it hidden.
#[test]
fn issue_1251_a_hidden_pane_makes_no_split() {
    let mut tab = block("tb1", "", "t1");
    let mut second = tab["root"]["children"][0].clone();
    second["id"] = json!("p2");
    second["content"]["terminal"] = json!("t2");
    second["hidden"] = json!(true);
    if let Some(children) = tab["root"]["children"].as_array_mut() {
        children.push(second);
    }
    let value = space(json!([tab]));
    let (mut doc, mut workspace) = (DocTabs::default(), Workspace::default());
    doc.take(snapshot(&value, &["t1", "t2"]), &mut workspace);
    assert_eq!(drawn(&workspace), [pair("1", &["t1"])]);
    assert!(!workspace.tabs[0].layout.protected);
    let row = rows(&doc, &workspace)[0].tabs[0].clone();
    assert_eq!(row.panes, ["t1", "t2"], "still listed");
    assert!(row.tree.is_none() && !row.protected);
    assert!(doc.reveal("t2", &mut workspace), "t2 can still be opened");
    assert_eq!(drawn(&workspace), [pair("1", &["t2"])]);
    let rename = Intent::RenameTab {
        id: "tb1".into(),
        name: "api".into(),
    };
    let renamed = changed(&value, &rename);
    let hidden =
        |value: &Value, at: usize| value["spaces"][0]["tabs"][0]["root"]["children"][at].clone();
    assert_eq!(hidden(&renamed, 1), hidden(&value, 1));
    let split = Intent::Split {
        terminal: "t1".into(),
        axis: Axis::Row,
        new_pane: "p3".into(),
        new_container: "s1".into(),
        new_terminal: "t3".into(),
    };
    let split = changed(&value, &split);
    assert_eq!(hidden(&split, 2), hidden(&value, 1));
    // Two shown panes beside the hidden one: their sizes change, not its.
    let sizes = Intent::SetWeights {
        container: "tb1".into(),
        weights: vec![1.0, 3.0],
    };
    let sized = changed(&split, &sizes);
    assert_eq!(hidden(&sized, 1)["size"]["weight"], json!(3.0));
    assert_eq!(hidden(&sized, 2), hidden(&value, 1));
    doc.take(snapshot(&sized, &["t1", "t2", "t3"]), &mut workspace);
    doc.reveal("t1", &mut workspace);
    assert_eq!(drawn(&workspace), [pair("1", &["t1", "t3"])]);
    assert!(workspace.tabs[0].layout.tree.is_some());
}

/// A panel that hides the terminal beside it cannot be drawn here: the
/// terminal is, rather than nothing.
#[test]
fn issue_1251_a_terminal_hidden_behind_a_panel_is_still_drawn() {
    let value = space(
        json!([{"id": "tb1", "root": {"id": "tb1", "type": "row", "children": [
        {"id": "p1", "type": "block", "content": {"mod": "herdr-chat"}},
        {"id": "p2", "type": "column", "hidden": true, "children": [
            {"id": "p3", "type": "block", "content": {"terminal": "t1"}}]}]}}]),
    );
    let (mut doc, mut workspace) = (DocTabs::default(), Workspace::default());
    doc.take(snapshot(&value, &["t1"]), &mut workspace);
    assert_eq!(drawn(&workspace), [pair("1", &["t1"])]);
    assert!(workspace.tabs[0].layout.protected);
    let others = &rows(&doc, &workspace)[0].tabs[0].blocks.others;
    assert_eq!(others[0].name, "herdr-chat");
}

/// Another app's write without any space: what still runs comes back as
/// iPad-only tabs, one for each tab it was in, and leaves them when the
/// spaces are back.
#[test]
fn issue_1875_terminals_whose_spaces_vanished_stay_open() {
    let value: Value =
        serde_json::from_str(include_str!("../../../fixtures/herdr-app/two-spaces.json"))
            .unwrap_or_else(|e| panic!("two-spaces: {e}"));
    let live = ["t1", "t2", "t30"];
    let (mut doc, mut workspace) = (DocTabs::default(), Workspace::default());
    doc.take(snapshot(&value, &live), &mut workspace);
    assert_eq!(workspace.doc_view.space.as_deref(), Some(B1));
    let lost = DocSnapshot {
        stranded: vec![vec!["t1".into(), "t2".into()], vec!["t30".into()]],
        ..snapshot(&json!({"spaces": []}), &live)
    };
    let want = [
        vec!["t1".to_owned(), "t2".to_owned()],
        vec!["t30".to_owned()],
    ];
    for _ in 0..2 {
        doc.take(lost.clone(), &mut workspace);
        let catalog = doc.catalog(&workspace).unwrap_or_else(|| panic!("catalog"));
        assert_eq!(catalog.local, want, "each once");
        assert_eq!(catalog.selected, None);
        assert!(
            !doc.migration_due(&workspace),
            "the document is not written"
        );
    }
    let panes = drawn(&workspace).into_iter().map(|(_, panes)| panes);
    assert_eq!(panes.collect::<Vec<_>>(), want);
    doc.take(snapshot(&value, &live), &mut workspace);
    let catalog = doc.catalog(&workspace).unwrap_or_else(|| panic!("catalog"));
    assert!(catalog.local.is_empty(), "{:?}", catalog.local);
    assert_eq!(catalog.selected.as_deref(), Some(B1));
}

/// Stranded is what an app labelled for a tab, after the grace; a parked
/// terminal lost its label, and one still in a tab is not stranded.
#[test]
fn issue_1875_only_labelled_terminals_count_and_only_after_a_while() {
    use crate::core::stranded::Stranded;
    use std::time::{Duration, Instant};
    let label = |space: &str, tab: &str| json!({"herdr.space": space, "herdr.tab": tab});
    let list = terminals(json!([
        {"address": "t1", "labels": label("sp9", "tb1")},
        {"address": "t2", "labels": label("sp9", "tb2")},
        {"address": "t3", "labels": label("sp9", "tb1")},
        {"address": "t4"},
        {"address": "t5", "labels": {"herdr.space": ""}},
        {"address": "t6", "labels": label("sp9", "tb1")},
        {"address": "box/t7", "labels": label("sp9", "tb1")}
    ]));
    let held = space(json!([block("tb1", "", "t6")]));
    let view = parse_view(&held).unwrap_or_else(|e| panic!("view: {e}"));
    let grace = Duration::from_secs(5);
    let start = Instant::now();
    let mut stranded = Stranded::default();
    let mut at = |seconds: u64| {
        let now = start + Duration::from_secs(seconds);
        stranded.observe((now, grace), &view, &list, |_| false)
    };
    assert!(at(0).is_empty(), "on its way into the document");
    assert!(at(4).is_empty());
    assert_eq!(at(5), [vec!["t1", "t3"], vec!["t2"]]);
    // One that gets its tab in the document back (#1814) waits for that, but
    // is not lost when it never comes.
    let mut stranded = Stranded::default();
    let mut waits = |seconds: u64| {
        let now = start + Duration::from_secs(seconds);
        stranded.observe((now, grace), &view, &list, |_| true).len()
    };
    assert_eq!((waits(0), waits(24), waits(25)), (0, 0, 2));
    // The others of this machine are in no space on purpose (#1976).
    let parked = crate::core::stranded::unlabelled(&list, &Seen::default());
    let parked = parked.iter().map(|(address, _)| address.as_str());
    assert_eq!(parked.collect::<Vec<_>>(), ["t4", "t5"]);
}

/// A tab that holds only another app's panel is drawn as a tab that says
/// whose it is, cannot be changed here, and is written back as it was.
#[test]
fn issue_1639_a_tab_of_another_apps_panel_is_kept_as_it_is() {
    let content = json!({"mod": "doriterm.devices", "props": {"zoom": 2}});
    let value = space(
        json!([{"id": "tb1", "name": "", "root": {"id": "tb1", "type": "row",
        "children": [{"id": "p1", "type": "block", "content": content}]}}]),
    );
    let (mut doc, mut workspace) = (DocTabs::default(), Workspace::default());
    doc.take(snapshot(&value, &[]), &mut workspace);
    assert_eq!(drawn(&workspace), [pair("1", &[])]);
    assert!(workspace.tabs[0].layout.protected);
    let tab = &rows(&doc, &workspace)[0].tabs[0];
    assert!(tab.protected);
    assert_eq!(tab.blocks.others_line(), "doriterm.devices");
    let rename = Intent::RenameTab {
        id: "tb1".into(),
        name: "Devices".into(),
    };
    let renamed = changed(&value, &rename);
    let block = &renamed["spaces"][0]["tabs"][0]["root"]["children"][0];
    let bytes = |value: &Value| serde_json::to_vec(value).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(bytes(&block["content"]), bytes(&content));
}

/// Another writer puts a pane before the one the user types into.
#[test]
fn issue_883_a_pane_added_by_an_agent_does_not_take_the_typing() {
    let row = |terminals: &[&str]| {
        let mut tab = block("tb1", "", terminals[0]);
        let blocks = terminals
            .iter()
            .map(|t| json!({"id": format!("p{t}"), "type": "block", "content": {"terminal": t}}));
        tab["root"]["children"] = blocks.collect();
        space(json!([tab]))
    };
    let (mut doc, mut workspace) = (DocTabs::default(), Workspace::default());
    let live = ["t1", "t2", "t3"];
    doc.take(snapshot(&row(&["t1", "t2"]), &live), &mut workspace);
    workspace.tabs[0].layout.active = 1;
    doc.take(snapshot(&row(&["t1", "t3", "t2"]), &live), &mut workspace);
    let layout = &workspace.tabs[0].layout;
    assert_eq!(layout.ids[layout.active].as_str(), "t2");
}

/// The row "Not in a space" of a host that was not connected opens too, and
/// says that it is gone once every terminal has a space.
#[test]
fn issue_1976_the_row_of_a_listed_host_opens_its_terminals() {
    use crate::core::{InitialDocSelection, UNPLACED, start_selection};
    let value = space(json!([block("tb1", "", "t1")]));
    for (unlabelled, opens) in [(vec![("t8".into(), "zsh".into())], true), (vec![], false)] {
        let (mut doc, mut workspace) = (DocTabs::default(), Workspace::default());
        let read = DocSnapshot {
            unlabelled,
            ..snapshot(&value, &["t1", "t8"])
        };
        doc.take(read, &mut workspace);
        let selection = Some(InitialDocSelection::Space(UNPLACED.into()));
        let opened = start_selection::apply(selection, "default", None, &mut doc, &mut workspace);
        assert_eq!(opened.is_ok(), opens);
        let want = if opens {
            pair("zsh", &["t8"])
        } else {
            pair("1", &["t1"])
        };
        assert_eq!(drawn(&workspace), [want]);
    }
}
