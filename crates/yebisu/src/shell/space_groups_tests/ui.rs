//! The drawn sidebar on private peers: making, naming, folding and taking
//! apart a group, with real presses, and what the host is sent: nothing.
use crate::{
    app::Smoke,
    board::{Navigation, Target, snapshot},
    shell::{
        HerdrKind,
        rename::{
            FieldDismiss, FieldEvent, FieldRestored,
            tests::{
                close, commit, draw,
                herdr2::{dial, documented, finish, wait_until},
                install_fake, methods, push, status,
            },
        },
        search::tests::{Receipts, connect, sent, terminal},
        sidebar::long_press::PressedRow,
        sidebar_list::ListRow,
    },
};
use gpui::{
    Entity, LongPressEvent, Modifiers, TestAppContext, TouchPhase, VisualTestContext, px, size,
};
use sheprd_client::ClientEvent;
use std::{path::Path, sync::Arc, time::Instant};

const W1: &str = "sidebar-space-A-w1";
const W2: &str = "sidebar-space-A-w2";
const ITEM: &str = "sidebar-long-press-group";
const NEW: &str = "sidebar-group-A-New group";
const WORK: &str = "sidebar-group-A-Work";

fn painted(cx: &mut VisualTestContext, id: &'static str) -> bool {
    cx.debug_bounds(id).is_some()
}

fn center(cx: &mut VisualTestContext, id: &'static str) -> gpui::Point<gpui::Pixels> {
    let bounds = cx.debug_bounds(id);
    bounds
        .unwrap_or_else(|| panic!("{id} is not drawn"))
        .center()
}

fn tap(cx: &mut VisualTestContext, id: &'static str) {
    let at = center(cx, id);
    cx.simulate_click(at, Modifiers::none());
    cx.run_until_parked();
}

fn long_press(cx: &mut VisualTestContext, id: &'static str) {
    let at = center(cx, id);
    cx.simulate_event(LongPressEvent {
        phase: TouchPhase::Started,
        start_position: at,
        position: at,
    });
    cx.run_until_parked();
}

/// Host `A` with w1 (on screen) and w2; w2 is in a group named "Work".
fn grouped(cx: &mut TestAppContext) -> (Entity<Smoke>, Receipts, &mut VisualTestContext) {
    let (view, receipts, cx) = terminal(cx);
    let fake = install_fake(&view, cx);
    draw(&view, cx);
    long_press(cx, W2);
    tap(cx, ITEM);
    draw(&view, cx);
    assert!(painted(cx, NEW), "status {:?}", status(&view, cx));
    assert_eq!(fake.presents(), 1, "the name can be typed at once");
    push(&fake, cx, FieldEvent::Opened);
    commit(&fake, cx, " Work ");
    draw(&view, cx);
    (view, receipts, cx)
}

#[gpui::test]
fn issue_1136_a_space_is_grouped_named_folded_and_ungrouped(cx: &mut TestAppContext) {
    let (view, receipts, cx) = grouped(cx);
    assert!(painted(cx, WORK) && !painted(cx, NEW));
    let left = |cx: &mut VisualTestContext, id| cx.debug_bounds(id).map(|b| b.left());
    assert!(center(cx, WORK).y < center(cx, W2).y && center(cx, W2).y < center(cx, W1).y);
    assert!(left(cx, W2) > left(cx, W1), "a member is set in");
    tap(cx, WORK);
    assert!(!painted(cx, W2) && painted(cx, W1), "folded");
    // The search panel still finds the folded space.
    let found = view.update(cx, |this, _| {
        shape_of(&this.sidebar_rows("").rows).contains(&"w2".to_owned())
    });
    assert!(found);

    // The other space joins through the list of groups, and being on screen
    // it holds the folded group open.
    long_press(cx, W1);
    tap(cx, ITEM);
    tap(cx, "sidebar-group-menu-0");
    assert!(center(cx, WORK).y < center(cx, W1).y && painted(cx, W2));
    tap(cx, WORK);
    assert!(
        painted(cx, W1) && !painted(cx, W2),
        "never the current space"
    );

    long_press(cx, WORK);
    tap(cx, "sidebar-group-menu-1");
    assert!(!painted(cx, WORK) && painted(cx, W1) && painted(cx, W2));
    assert_eq!(left(cx, W1), left(cx, W2));
    assert_eq!(
        methods(&view, &receipts, cx),
        [""; 0],
        "the host is told nothing"
    );
}

/// The space keys count the rows as they stand: a group's spaces where the
/// group stands, and none that is folded away.
#[gpui::test]
fn issue_53_the_space_keys_follow_the_groups(cx: &mut TestAppContext) {
    let (view, _receipts, cx) = grouped(cx);
    let go = |cx: &mut VisualTestContext, number| {
        view.update(cx, |this, cx| {
            this.terminal.navigating = None;
            let refused = this.jump(sheprd_commands::Command::WorkspaceNumber(number), cx);
            let target = this.terminal.navigating.take().map(|to| to.target);
            (refused.err().map(|error| error.to_string()), target)
        })
    };
    assert!(center(cx, W2).y < center(cx, W1).y);
    assert_eq!(go(cx, 1), (None, Some(Target::Space("w2".into()))));
    tap(cx, WORK);
    assert!(!painted(cx, W2) && painted(cx, W1), "folded");
    let (refused, target) = go(cx, 2);
    assert!(
        refused.is_some_and(|text| text.contains("No space 2; 1 here")) && target.is_none(),
        "a space nobody sees has no number"
    );
}

fn shape_of(rows: &[ListRow]) -> Vec<String> {
    super::shape(rows)
}

#[gpui::test]
fn issue_1136_escape_keeps_the_group_and_its_name(cx: &mut TestAppContext) {
    let (view, receipts, cx) = grouped(cx);
    let fake = install_fake(&view, cx);
    long_press(cx, WORK);
    tap(cx, "sidebar-group-menu-0");
    draw(&view, cx);
    assert_eq!(fake.presents(), 1, "status {:?}", status(&view, cx));
    push(&fake, cx, FieldEvent::Opened);
    close(&fake, cx, FieldDismiss::Escape, FieldRestored::Text);
    draw(&view, cx);
    assert!(painted(cx, WORK));
    assert_eq!(methods(&view, &receipts, cx), [""; 0]);
}

/// The host's snapshot, changed as another client or a restart would.
fn change(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    change: impl FnOnce(&mut sheprd_client::protocol::ClientShellSnapshot),
) {
    view.update(cx, |this, cx| {
        let shown = snapshot(&this.terminal.live).unwrap_or_else(|| panic!("no snapshot"));
        let mut shown = shown.clone();
        change(&mut shown);
        this.terminal.live.snapshot = Some(Arc::new(shown));
        cx.notify();
    });
    cx.run_until_parked();
}

#[gpui::test]
fn issue_1136_a_menu_left_open_over_a_restart_moves_no_space(cx: &mut TestAppContext) {
    let (view, _receipts, cx) = terminal(cx);
    draw(&view, cx);
    long_press(cx, W2);
    let menu = center(cx, ITEM);
    change(&view, cx, |shown| shown.boot_id = "boot-v2".into());
    cx.simulate_click(menu, Modifiers::none());
    cx.run_until_parked();
    assert!(!painted(cx, NEW), "w2 is another space now");
    assert_eq!(status(&view, cx), "The space changed; open the menu again");
}

#[gpui::test]
fn issue_1136_a_menu_left_open_over_a_new_connection_moves_no_space(cx: &mut TestAppContext) {
    let (view, _receipts, cx) = terminal(cx);
    draw(&view, cx);
    long_press(cx, W2);
    let menu = center(cx, ITEM);
    view.update(cx, |this, _| this.terminal.link.generation += 1);
    cx.simulate_click(menu, Modifiers::none());
    cx.run_until_parked();
    assert!(!painted(cx, NEW));
    assert_eq!(status(&view, cx), "The space changed; open the menu again");
}

fn members(view: &Entity<Smoke>, cx: &mut VisualTestContext, host: &str) -> Vec<String> {
    view.read_with(cx, |this, _| {
        let book = this.shell.sidebar.groups.book.borrow();
        let members = book.groups(host).iter().flat_map(|group| &group.members);
        members.map(|m| m.id.clone()).collect()
    })
}

#[gpui::test]
fn issue_1136_a_filter_hides_no_group_from_the_menu(cx: &mut TestAppContext) {
    let (view, _receipts, cx) = grouped(cx);
    let filter = |view: &Entity<Smoke>, cx: &mut VisualTestContext, query: &'static str| {
        view.update(cx, |this, cx| {
            this.set_sidebar_filter(query);
            cx.notify();
        });
        cx.run_until_parked();
    };
    // Only w1 matches; "Work" and its w2 are not drawn.
    filter(&view, cx, "repo");
    assert!(painted(cx, W1) && !painted(cx, W2) && !painted(cx, WORK));
    long_press(cx, W1);
    tap(cx, ITEM);
    tap(cx, "sidebar-group-menu-0");
    assert_eq!(members(&view, cx, "A"), ["w2", "w1"], "in the same group");
    // The filter holds the group open, so a tap on it folds nothing.
    tap(cx, WORK);
    filter(&view, cx, "");
    assert!(painted(cx, W1) && painted(cx, W2));
}

/// "+" on host `A`, sent as `request`, or refused for `None`.
fn plus(view: &Entity<Smoke>, cx: &mut VisualTestContext, request: Option<&str>) {
    view.update(cx, |this, _| {
        let joining = this.group_of_new_space("A", HerdrKind::Herdr1, 0);
        this.terminal.navigating = request.map(|request| Navigation {
            boot: "boot-v1".into(),
            revision: 0,
            target: Target::Command,
            request: request.into(),
        });
        this.await_new_space(joining);
        this.terminal.navigating = None;
    });
}

/// Herdr's answer to `request`: it made the space `id`.
fn answer(view: &Entity<Smoke>, cx: &mut VisualTestContext, request: &str, id: &str) {
    view.update(cx, |this, _| {
        this.terminal.live.apply(ClientEvent::Response {
            request_id: request.into(),
            response: serde_json::json!({"id": request, "result": {
                "type": "workspace_created", "workspace": {"workspace_id": id}}}),
        });
    });
}

/// The space `id` appears on `A`, shown there at once when `focus`.
fn appear(view: &Entity<Smoke>, cx: &mut VisualTestContext, id: &'static str, focus: bool) {
    change(view, cx, move |shown| {
        let mut space = shown.workspaces[0].clone();
        space.workspace_id = id.into();
        shown.workspaces.push(space);
        if focus {
            shown.focused_workspace_id = Some(id.into());
        }
    });
}

fn show(view: &Entity<Smoke>, cx: &mut VisualTestContext, id: &'static str) {
    change(view, cx, move |shown| {
        shown.focused_workspace_id = Some(id.into());
    });
}

#[gpui::test]
fn issue_1136_only_the_space_the_plus_made_joins_the_group(cx: &mut TestAppContext) {
    let (view, _receipts, cx) = grouped(cx);
    // From w1, which is in no group.
    plus(&view, cx, Some("r1"));
    answer(&view, cx, "r1", "w3");
    appear(&view, cx, "w3", true);
    assert_eq!(members(&view, cx, "A"), ["w2"]);
    // From w2: a "+" that was refused, or not answered, takes in no space of
    // another client, not even one that is shown.
    show(&view, cx, "w2");
    plus(&view, cx, None);
    appear(&view, cx, "w4", true);
    show(&view, cx, "w2");
    plus(&view, cx, Some("r2"));
    appear(&view, cx, "w5", true);
    answer(&view, cx, "r1", "w5");
    draw(&view, cx);
    assert_eq!(members(&view, cx, "A"), ["w2"]);
    // Its own answer names the one, before or after it is listed.
    answer(&view, cx, "r2", "w6");
    draw(&view, cx);
    assert_eq!(members(&view, cx, "A"), ["w2"]);
    appear(&view, cx, "w6", false);
    assert_eq!(members(&view, cx, "A"), ["w2", "w6"]);
}

#[gpui::test]
fn issue_1136_a_late_space_or_one_of_another_boot_does_not_join(cx: &mut TestAppContext) {
    let (view, _receipts, cx) = grouped(cx);
    show(&view, cx, "w2");
    plus(&view, cx, Some("r1"));
    answer(&view, cx, "r1", "w3");
    view.update(cx, |this, _| {
        let joining = this.shell.sidebar.groups.joining.as_mut();
        joining.unwrap_or_else(|| panic!("not waiting")).until = Instant::now();
    });
    appear(&view, cx, "w3", true);
    assert_eq!(members(&view, cx, "A"), ["w2"], "too late");
    // Give w2 a name, so that it is found after the restart.
    change(&view, cx, |shown| {
        shown.workspaces[1].label = "api".into();
        shown.workspaces[1].custom_label = true;
        shown.focused_workspace_id = Some("w2".into());
    });
    plus(&view, cx, Some("r2"));
    answer(&view, cx, "r2", "w4");
    change(&view, cx, |shown| {
        shown.boot_id = "boot-v2".into();
        let mut other = shown.workspaces[0].clone();
        other.workspace_id = "w4".into();
        shown.workspaces.push(other);
    });
    assert_eq!(members(&view, cx, "A"), ["w2"], "w4 is another space now");
}

#[gpui::test]
fn issue_1136_a_group_is_named_after_the_person_went_to_another_host(cx: &mut TestAppContext) {
    let (view, a, cx) = terminal(cx);
    let fake = install_fake(&view, cx);
    draw(&view, cx);
    long_press(cx, W2);
    tap(cx, ITEM);
    draw(&view, cx);
    push(&fake, cx, FieldEvent::Opened);
    let b = connect(&view, cx, "B");
    draw(&view, cx);
    assert_eq!(fake.dismissed(), 0, "status {:?}", status(&view, cx));
    commit(&fake, cx, "Work");
    draw(&view, cx);
    assert!(painted(cx, WORK), "status {:?}", status(&view, cx));
    for receipts in [&a, &b] {
        assert_eq!(methods(&view, receipts, cx), [""; 0]);
        assert_eq!(sent(&view, receipts, cx), [""; 0]);
    }
}

#[gpui::test]
fn issue_1136_the_rail_lists_every_space_of_a_folded_group(cx: &mut TestAppContext) {
    let (view, _receipts, cx) = grouped(cx);
    tap(cx, WORK);
    assert!(!painted(cx, W2));
    cx.simulate_resize(size(px(1200.), px(1000.)));
    let names = view.update(cx, |this, _| {
        let items = crate::shell::rail::rail_items(&this.rail_hosts(), &this.setup);
        items.into_iter().map(|item| item.name).collect::<Vec<_>>()
    });
    assert_eq!(names, ["A", "repo", "second"]);
}

/// Opens the long-press menu of the Herdr 2 space `id` as last drawn, and
/// the group item's place.
fn press_core(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    id: &str,
) -> gpui::Point<gpui::Pixels> {
    let row = PressedRow::Space {
        host: "pro-dev".into(),
        id: id.into(),
        name: id.into(),
    };
    view.update(cx, |this, cx| {
        this.sidebar_long_press(row, gpui::point(px(40.), px(200.)));
        cx.notify();
    });
    cx.run_until_parked();
    if !painted(cx, ITEM) {
        let why = view.read_with(cx, |this, _| {
            let groups = &this.shell.sidebar.groups;
            let drawn: Vec<_> = groups
                .drawn
                .iter()
                .map(|space| (space.entry.id.clone(), space.host.clone(), space.generation))
                .collect();
            let spaces = super::super::identity::spaces(&this.terminal);
            format!(
                "menu {}, pressed {}, editable {}, generation {}, epoch {}, drawn {drawn:?}, listed {}, connected {}",
                this.shell.sidebar.long_press.is_some(),
                groups.pressed.is_some(),
                groups.store.editable(),
                this.terminal.link.generation,
                this.terminal.live.input_epoch,
                spaces.len(),
                this.terminal.live.connected,
            )
        });
        panic!("{ITEM} is not drawn: {why}");
    }
    center(cx, ITEM)
}

/// What a poll of `pro-dev`'s other sessions answered.
fn poll(view: &Entity<Smoke>, cx: &mut VisualTestContext, root: &Path, output: &str) {
    view.update(cx, |this, _| {
        let core = this.terminal.core.as_ref();
        core.unwrap_or_else(|| panic!("no core"))
            .publish_discovery(Some(root), "pro-dev", output.as_bytes())
            .unwrap_or_else(|e| panic!("poll: {e}"));
    });
    draw(view, cx);
}

fn setup_on(core: &str) -> String {
    format!(r#"["setup",["{core}",[{{"address":"t9","state":"live","name":"x"}}]]]"#)
}

const BUILD: &str = "default\0sp00000000000000000000000000000015";

#[gpui::test]
fn issue_1136_a_session_that_did_not_answer_keeps_its_group(cx: &mut TestAppContext) {
    let (view, _host, cx, root) = documented(cx);
    cx.simulate_resize(size(px(1200.), px(1000.)));
    poll(&view, cx, &root, &setup_on("core-a"));
    press_core(&view, cx, "setup");
    tap(cx, ITEM);
    assert_eq!(members(&view, cx, "pro-dev"), ["setup"]);
    view.update(cx, |this, _| this.shell.rename.session = None);
    poll(&view, cx, &root, r#"["setup","unknown"]"#);
    // Another change to the groups, while it does not answer.
    press_core(&view, cx, BUILD);
    tap(cx, ITEM);
    tap(cx, "sidebar-group-menu-1");
    let held = members(&view, cx, "pro-dev");
    finish(&view, cx, root);
    assert_eq!(held, ["setup", BUILD]);
}

#[gpui::test]
fn issue_1136_a_menu_left_open_groups_no_other_session_of_the_name(cx: &mut TestAppContext) {
    let (view, _host, cx, root) = documented(cx);
    cx.simulate_resize(size(px(1200.), px(1000.)));
    poll(&view, cx, &root, &setup_on("core-a"));
    let menu = press_core(&view, cx, "setup");
    poll(&view, cx, &root, &setup_on("core-b"));
    cx.simulate_click(menu, Modifiers::none());
    cx.run_until_parked();
    let held = members(&view, cx, "pro-dev");
    let told = status(&view, cx);
    finish(&view, cx, root);
    assert_eq!(held, [""; 0]);
    assert_eq!(told, "The space changed; open the menu again");
}

/// A Herdr 2 document space is grouped, "+" adds to its group, and a new
/// connection to the host keeps both.
#[gpui::test]
fn issue_1136_a_herdr_2_space_keeps_its_group_over_a_reconnect(cx: &mut TestAppContext) {
    let (view, host, cx, root) = documented(cx);
    cx.simulate_resize(size(px(1200.), px(1000.)));
    draw(&view, cx);
    let selected = view.read_with(cx, |this, _| this.doc_names().and_then(|doc| doc.selected));
    let sets = host.doc().sets().len();
    press_core(&view, cx, BUILD);
    tap(cx, ITEM);
    assert_eq!(members(&view, cx, "pro-dev"), [BUILD]);
    assert_eq!(host.doc().sets().len(), sets, "the document is not written");
    view.update(cx, |this, _| {
        let ticket = this.next_space_ticket();
        let joining = this.group_of_new_space("pro-dev", HerdrKind::Herdr2, ticket);
        this.try_core_command(crate::core::Command::NewDocSpace(ticket))
            .unwrap_or_else(|e| panic!("new space: {e}"));
        this.await_new_space(joining);
    });
    wait_until(&view, cx, "the new space is drawn", |this| {
        this.doc_names().is_some_and(|doc| doc.selected != selected)
    });
    draw(&view, cx);
    let grouped = members(&view, cx, "pro-dev");
    assert_eq!(grouped.len(), 2, "{grouped:?}");

    // The connection ends, and another one reads the same document.
    let before = view.update(cx, |this, _| {
        this.shell.rename.session = None;
        this.terminal.core.take();
        this.terminal.live.connected = false;
        this.terminal.link.generation
    });
    draw(&view, cx);
    assert_eq!(members(&view, cx, "pro-dev"), grouped, "while away");
    dial(&view, cx, &host, &root);
    draw(&view, cx);
    let shown = view.update(cx, |this, cx| {
        assert_ne!(this.terminal.link.generation, before, "a new connection");
        let rows = this.sidebar_rows("").rows;
        shape_of(&this.group_sidebar_rows(rows, "", cx))
    });
    assert_eq!(members(&view, cx, "pro-dev"), grouped);
    finish(&view, cx, root);
    assert!(shown[1].starts_with("v New group"), "{shown:?}");
    assert!(
        grouped.contains(&shown[2]) && grouped.contains(&shown[3]),
        "{shown:?}"
    );
}
