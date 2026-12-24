//! The drawn sidebar on private peers: making, naming, folding and taking
//! apart a group, with real presses, and what the host is sent: nothing.
use crate::{
    app::Smoke,
    board::snapshot,
    shell::{
        HerdrKind,
        rename::{
            FieldDismiss, FieldEvent, FieldRestored,
            tests::{
                close, commit, draw,
                herdr2::{documented, finish, wait_until},
                install_fake, methods, push, status,
            },
        },
        search::tests::{Receipts, terminal},
        sidebar::long_press::PressedRow,
        sidebar_list::ListRow,
    },
};
use gpui::{
    Entity, LongPressEvent, Modifiers, TestAppContext, TouchPhase, VisualTestContext, px, size,
};
use std::{sync::Arc, time::Instant};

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
fn issue_1136_a_new_space_joins_the_group_it_was_made_from(cx: &mut TestAppContext) {
    let (view, _receipts, cx) = grouped(cx);
    let add = |view: &Entity<Smoke>, cx: &mut VisualTestContext, id: &'static str| {
        change(view, cx, move |shown| {
            let mut space = shown.workspaces[0].clone();
            space.workspace_id = id.into();
            shown.workspaces.push(space);
            shown.focused_workspace_id = Some(id.into());
        });
    };
    let members = |view: &Entity<Smoke>, cx: &mut VisualTestContext| {
        view.read_with(cx, |this, _| {
            let book = this.shell.sidebar.groups.book.borrow();
            let members = book.groups("A")[0].members.iter();
            members.map(|m| m.id.clone()).collect::<Vec<_>>()
        })
    };
    // From w1, which is in no group.
    view.update(cx, |this, _| {
        this.expect_grouped_space("A", HerdrKind::Herdr1);
    });
    add(&view, cx, "w7");
    assert_eq!(members(&view, cx), ["w2"]);
    // From w2; a space that appears without being shown is someone else's.
    change(&view, cx, |shown| {
        shown.focused_workspace_id = Some("w2".into());
    });
    view.update(cx, |this, _| {
        this.expect_grouped_space("A", HerdrKind::Herdr1);
    });
    change(&view, cx, |shown| {
        let mut space = shown.workspaces[0].clone();
        space.workspace_id = "w8".into();
        shown.workspaces.push(space);
    });
    assert_eq!(members(&view, cx), ["w2"]);
    add(&view, cx, "w9");
    assert_eq!(members(&view, cx), ["w2", "w9"]);
    // Only that one: the next new space is on its own, and so is a late one.
    add(&view, cx, "w10");
    view.update(cx, |this, _| {
        this.expect_grouped_space("A", HerdrKind::Herdr1);
        assert!(
            this.shell.sidebar.groups.joining.is_none(),
            "w10 has no group"
        );
    });
    change(&view, cx, |shown| {
        shown.focused_workspace_id = Some("w9".into());
    });
    view.update(cx, |this, _| {
        this.expect_grouped_space("A", HerdrKind::Herdr1);
        if let Some(joining) = this.shell.sidebar.groups.joining.as_mut() {
            joining.until = Instant::now();
        }
    });
    add(&view, cx, "w11");
    assert_eq!(members(&view, cx), ["w2", "w9"]);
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

/// A Herdr 2 document space is grouped, "+" adds to its group, and a new
/// connection to the host keeps both.
#[gpui::test]
fn issue_1136_a_herdr_2_space_keeps_its_group_over_a_reconnect(cx: &mut TestAppContext) {
    let (view, host, cx, root) = documented(cx);
    cx.simulate_resize(size(px(1200.), px(1000.)));
    draw(&view, cx);
    let (row, selected) = view.update(cx, |this, _| {
        let mut rows = this.sidebar_rows("").rows.into_iter();
        let row = rows.find_map(|row| match row {
            ListRow::Space(space) if space.entry.current => Some(space),
            _ => None,
        });
        let selected = this.doc_names().and_then(|doc| doc.selected);
        (row.unwrap_or_else(|| panic!("no current space")), selected)
    });
    let sets = host.doc().sets().len();
    let press = PressedRow::Space {
        host: row.host.clone(),
        id: row.entry.id.clone(),
        name: row.entry.name.clone(),
    };
    view.update(cx, |this, cx| {
        this.sidebar_long_press(press, gpui::point(px(40.), px(200.)));
        cx.notify();
    });
    cx.run_until_parked();
    tap(cx, ITEM);
    let members = |view: &Entity<Smoke>, cx: &mut VisualTestContext| {
        view.read_with(cx, |this, _| {
            let book = this.shell.sidebar.groups.book.borrow();
            let groups = book.groups("pro-dev").iter();
            let members = groups.flat_map(|group| &group.members);
            members.map(|m| m.id.clone()).collect::<Vec<_>>()
        })
    };
    assert_eq!(members(&view, cx), std::slice::from_ref(&row.entry.id));
    assert_eq!(host.doc().sets().len(), sets, "the document is not written");
    view.update(cx, |this, _| {
        this.expect_grouped_space("pro-dev", HerdrKind::Herdr2);
        this.try_core_command(crate::core::Command::NewDocSpace)
            .unwrap_or_else(|e| panic!("new space: {e}"));
    });
    wait_until(&view, cx, "the new space is drawn", |this| {
        this.doc_names().is_some_and(|doc| doc.selected != selected)
    });
    draw(&view, cx);
    let grouped = members(&view, cx);
    assert_eq!(grouped.len(), 2, "{grouped:?}");
    view.update(cx, |this, cx| {
        this.terminal.link.generation += 1;
        cx.notify();
    });
    cx.run_until_parked();
    assert_eq!(members(&view, cx), grouped);
    finish(&view, cx, root);
}
