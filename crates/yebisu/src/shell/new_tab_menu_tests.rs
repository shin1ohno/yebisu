use super::*;
use crate::shell::{
    own_commands,
    shared_doc_rig::{Shared, block, redraw, tab},
    sidebar::long_press::PressedRow,
};
use gpui::{Modifiers, TestAppContext, VisualTestContext, point};
use serde_json::{Value, json};

fn entries() -> Value {
    json!([
        {"menu": "new", "name": "New pi chat", "argv": ["pi"]},
        {"menu": "space", "name": "Open notes", "argv": ["nvim", "notes.md"]},
        {"menu": "new", "name": ""},
        {"menu": "new", "name": "\u{7}", "argv": ["pi"]},
        {"menu": "new", "name": "No program", "argv": []},
        {"menu": "tray", "name": "Elsewhere", "argv": ["pi"]},
        "nonsense",
    ])
}

/// Two spaces of one tab each, the first one open.
fn two_spaces() -> Value {
    let space = |id: &str, terminal: &str| {
        let tab = tab(&format!("tb-{id}"), "row", vec![block(terminal)]);
        json!({"id": id, "name": id, "folder": "", "tabs": [tab]})
    };
    json!({"spaces": [space("s1", "t1"), space("s2", "t2")]})
}

/// A window on `two_spaces`, with a file of own commands that `entries`.
fn open<'a>(
    cx: &'a mut TestAppContext,
    host: &str,
) -> (Shared, std::path::PathBuf, &'a mut VisualTestContext) {
    let (shared, cx) = Shared::open(cx, host, two_spaces(), &["t1", "t2"]);
    let own = std::env::temp_dir().join(format!("yebisu-{host}-own-{}", std::process::id()));
    std::fs::create_dir_all(&own).unwrap_or_else(|e| panic!("{e}"));
    let file = json!({"version": 1, "commands": entries()}).to_string();
    std::fs::write(own.join("yebisu-commands.json"), file).unwrap_or_else(|e| panic!("{e}"));
    shared.view.update(cx, |this, cx| {
        this.shell.frame.overflow_open = false;
        this.open_own_commands_in(Some(own.clone()), cx);
    });
    cx.run_until_parked();
    (shared, own, cx)
}

fn click(cx: &mut VisualTestContext, id: &'static str) {
    redraw(cx);
    let at = cx.debug_bounds(id).unwrap_or_else(|| panic!("no {id}"));
    cx.simulate_click(at.center(), Modifiers::none());
    cx.run_until_parked();
}

/// The `terminal.run` number `count`, once it was asked for.
fn run(shared: &Shared, cx: &mut VisualTestContext, count: usize) -> Value {
    shared.until(cx, "terminal.run", |_| {
        shared.host.doc().runs().len() == count
    });
    shared.host.doc().runs()[count - 1].clone()
}

fn menu(shared: &Shared, cx: &mut VisualTestContext) {
    shared.view.update(cx, |this, cx| {
        this.open_new_tab_menu(point(px(400.), px(40.)), cx);
    });
}

fn row(host: &str, space: &str) -> PressedRow {
    PressedRow::Space {
        host: host.into(),
        id: format!("default\0{space}"),
        name: space.into(),
    }
}

#[test]
fn issue_1596_own_rows_follow_the_shipped_ones() {
    let mut store = Store::default();
    let labels = |rows: Vec<Row>| {
        let labels = rows.into_iter().map(|row| match row {
            Row::Start(label, _) | Row::Review(label, _) => label,
            Row::Shell(path, _) => path,
            Row::Separator => "-".into(),
            Row::Own(_, command) => command.name,
        });
        labels.collect::<Vec<_>>()
    };
    assert_eq!(labels(rows(&store, None)), ["Terminal", "Claude Code"]);
    assert!(own_rows(&store, Menu::Space).is_empty());
    store.fill(own_commands::read(&entries()));
    assert_eq!(
        labels(rows(&store, None)),
        ["Terminal", "Claude Code", "-", "New pi chat"]
    );
    assert_eq!(labels(own_rows(&store, Menu::Space)), ["-", "Open notes"]);
}

#[gpui::test]
fn issue_1596_an_own_row_starts_its_command_in_the_space_pressed(cx: &mut TestAppContext) {
    let host = "own-rows";
    let (shared, own, cx) = open(cx, host);
    menu(&shared, cx);
    click(cx, "new-tab-own-0");
    let first = run(&shared, cx, 1);
    assert_eq!(first["argv"], json!(["pi"]));
    assert_eq!(first["labels"]["herdr.space"], json!("s1"));
    assert!(
        shared
            .view
            .read_with(cx, |this, _| this.shell.new_tab.at.is_none())
    );
    // The menu of the space that is not open runs the row there.
    shared.view.update(cx, |this, cx| {
        this.sidebar_long_press(row(host, "s2"), point(px(60.), px(60.)));
        cx.notify();
    });
    click(cx, "space-own-1");
    let second = run(&shared, cx, 2);
    assert_eq!(second["argv"], json!(["nvim", "notes.md"]));
    assert_eq!(second["labels"]["herdr.space"], json!("s2"));
    // Claude Code is there without any setup.
    menu(&shared, cx);
    click(cx, "new-tab-1");
    assert_eq!(run(&shared, cx, 3)["argv"], json!(["claude"]));
    // A row of the person's own is added, changed and removed in place.
    let names = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        let read = std::fs::read(own.join("yebisu-commands.json"));
        let file: Value = serde_json::from_slice(&read.unwrap_or_default()).unwrap_or_default();
        let commands = file["commands"].as_array().cloned().unwrap_or_default();
        let commands = commands.into_iter();
        commands
            .map(|c| format!("{} {}", c["menu"], c["name"]))
            .collect::<Vec<_>>()
    };
    menu(&shared, cx);
    click(cx, "new-tab-add");
    shared.view.update(cx, |this, cx| {
        assert!(this.input_modal(), "the terminal gets no keys now");
        this.type_in_prompt(0, "Tests", cx);
        this.type_in_prompt(1, "make 'all tests", cx);
    });
    click(cx, "prompt-done");
    assert!(cx.debug_bounds("prompt-error").is_some(), "an open quote");
    shared.view.update(cx, |this, cx| {
        this.type_in_prompt(1, "make 'all tests'", cx);
    });
    click(cx, "Space menu");
    click(cx, "prompt-done");
    assert!(!shared.view.read_with(cx, |this, _| this.input_modal()));
    assert_eq!(
        names(cx),
        [
            r#""new" "New pi chat""#,
            r#""space" "Open notes""#,
            r#""space" "Tests""#
        ]
    );
    menu(&shared, cx);
    click(cx, "new-tab-edit-1");
    click(cx, "prompt-remove");
    assert_eq!(names(cx), [r#""new" "New pi chat""#, r#""space" "Tests""#]);
    let _ = std::fs::remove_dir_all(own);
}

#[gpui::test]
fn issue_1942_the_new_tab_sheet_names_the_terminal(cx: &mut TestAppContext) {
    let (shared, own, cx) = open(cx, "named-tab");
    menu(&shared, cx);
    click(cx, "new-tab-named");
    shared.view.update(cx, |this, cx| {
        this.type_in_prompt(0, "home-coordinator", cx);
        this.type_in_prompt(1, "claude --continue", cx);
    });
    cx.simulate_keystrokes("enter");
    let run = run(&shared, cx, 1);
    assert_eq!(run["name"], json!("home-coordinator"));
    assert_eq!(run["argv"], json!(["claude", "--continue"]));
    // Esc leaves everything as it was.
    menu(&shared, cx);
    click(cx, "new-tab-named");
    cx.simulate_keystrokes("escape");
    assert!(!shared.view.read_with(cx, |this, _| this.input_modal()));
    assert_eq!(shared.host.doc().runs().len(), 1);
    let _ = std::fs::remove_dir_all(own);
}

#[gpui::test]
fn issue_1513_a_space_row_opens_a_tab_there_and_stays_here(cx: &mut TestAppContext) {
    use crate::shell::host_menus::{MenuItemId, SpaceMenuItem};
    let host = "tab-elsewhere";
    let (shared, own, cx) = open(cx, host);
    shared.view.update_in(cx, |this, window, cx| {
        this.sidebar_long_press(row(host, "s2"), point(px(60.), px(60.)));
        let new_tab = MenuItemId::Space(SpaceMenuItem::NewTab);
        this.pick_long_press(new_tab, window, cx)
            .unwrap_or_else(|e| panic!("pick: {e}"));
    });
    assert_eq!(run(&shared, cx, 1)["labels"]["herdr.space"], json!("s2"));
    shared.until(cx, "the tab there", |this| {
        let core = this.terminal.core.as_ref();
        let rows = core.map(|core| core.sessions(this.terminal.live.input_epoch));
        let doc = rows.and_then(|rows| rows.into_iter().next()?.doc);
        let Some(crate::core::DocRows::Readable(spaces)) = doc.as_ref().map(|doc| &doc.state)
        else {
            return false;
        };
        spaces[1].tabs.len() == 2
            && spaces[0].tabs.len() == 1
            && doc
                .as_ref()
                .is_some_and(|doc| doc.selected.as_deref() == Some("s1"))
    });
    // A row that is no space of the shared layout says why it cannot.
    shared.view.update(cx, |this, _| {
        this.sidebar_long_press(row(host, "gone"), point(px(60.), px(60.)));
        let menu = this.shell.sidebar.long_press.clone();
        let entries = menu.map(|menu| menu.entries).unwrap_or_default();
        let entry = entries
            .into_iter()
            .find(|entry| entry.item == MenuItemId::Space(SpaceMenuItem::NewTab));
        assert!(entry.is_some_and(|entry| !entry.enabled && entry.reason.is_some()));
    });
    let _ = std::fs::remove_dir_all(own);
}
