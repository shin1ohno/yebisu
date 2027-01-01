//! Named groups of spaces (#1136): the rules on plain data here, the disk in
//! `disk`, the drawn sidebar and its menus on private peers in `ui`.
use super::{
    identity::{RESTORE_WAIT, herdr1_spaces},
    *,
};
use crate::{
    core::{DocCatalog, DocRows, DocSpace, SessionInfo},
    setup::Setup,
    shell::{
        HerdrKind,
        sidebar::model::{HostEntry, HostLink, SpaceEntry, SpaceInput, space_entry},
        sidebar_list::merge,
        sidebar_status::SidebarStatus,
    },
};
use sheprd_client::protocol::ClientShellSnapshot;
use std::time::Duration;

#[path = "space_groups_tests/disk.rs"]
mod disk;
#[path = "space_groups_tests/ui.rs"]
mod ui;

const HOST: &str = "pro-dev";

fn entry(id: &str, dot: SidebarStatus, current: bool) -> SpaceEntry {
    let input = SpaceInput {
        id: id.into(),
        name: id.into(),
        tabs: 1,
        branch: None,
        current,
    };
    let mut space = space_entry(HerdrKind::Herdr1, input, &[]);
    space.dot = dot;
    space.needs_you = dot == SidebarStatus::NeedsYou;
    space.error_tag = dot == SidebarStatus::Error;
    space
}

/// `HOST` on `boot` with w1 (Working), w2 (Needs you) and w3 (Idle).
fn rows(boot: &str, current: &str) -> Vec<ListRow> {
    use SidebarStatus::{Idle, NeedsYou, Working};
    let spaces = [("w1", Working), ("w2", NeedsYou), ("w3", Idle)]
        .map(|(id, dot)| entry(id, dot, id == current));
    let mut host = HostEntry::new(HOST, HerdrKind::Herdr1, HostLink::Connected)
        .with_content(spaces.into(), Vec::new());
    host.boot = boot.into();
    merge(&[host], &Setup::default())
}

fn shape(rows: &[ListRow]) -> Vec<String> {
    let shape = |row: &ListRow| match row {
        ListRow::Host(_) => "host".into(),
        ListRow::Space(space) => space.entry.id.clone(),
        ListRow::Forward(forward) => format!("forward {}", forward.remote),
        ListRow::Machine(row) => format!("machine {}", row.name()),
        ListRow::Group(group) => format!(
            "{} {} {:?} {:?}",
            if group.open { "v" } else { ">" },
            group.name,
            group.dot,
            group.tags
        ),
    };
    rows.iter().map(shape).collect()
}

fn space(boot: &str, id: &str) -> Member {
    Member {
        id: id.into(),
        mark: identity::Mark::Herdr1 {
            boot: boot.into(),
            seen: None,
        },
    }
}

/// Groups of `HOST`: "Work" with `members`, folded.
fn work(members: Vec<Member>) -> (SpaceGroups, u64) {
    let mut groups = SpaceGroups::default();
    let book = groups.book.get_mut();
    let mut members = members.into_iter();
    let first = members.next().unwrap_or_else(|| panic!("no member"));
    let id = book.create(HOST, first).unwrap_or_else(|e| panic!("{e}"));
    for member in members {
        book.move_to(HOST, id, member)
            .unwrap_or_else(|e| panic!("{e}"));
    }
    book.rename(id, "Work");
    groups.toggle(id, true);
    (groups, id)
}

fn ids(groups: &SpaceGroups) -> Vec<String> {
    let book = groups.book.borrow();
    let members = book.groups(HOST).iter().flat_map(|group| &group.members);
    members.map(|member| member.id.clone()).collect()
}

#[test]
fn issue_1136_a_folded_group_shows_its_most_urgent_space_and_opens_for_the_current_one() {
    let (mut groups, _) = work(vec![space("b", "w1"), space("b", "w2")]);
    let folded = ["host", "> Work NeedsYou [\"Needs you\"]", "w3"];
    assert_eq!(shape(&groups.arrange(rows("b", "w3"), None)), folded);
    assert_eq!(
        shape(&groups.arrange(rows("b", "w2"), None)),
        ["host", "v Work NeedsYou []", "w1", "w2", "w3"],
        "the space on screen is never hidden"
    );
    assert_eq!(
        shape(&groups.arrange(rows("b", "w3"), None)),
        folded,
        "it folds again once the person is elsewhere"
    );
    for id in ["w1", "w2"] {
        groups.book.get_mut().remove(HOST, &space("b", id));
    }
    assert_eq!(
        shape(&groups.arrange(rows("b", "w3"), None)),
        ["host", "w1", "w2", "w3"],
        "an empty group is gone"
    );
}

#[test]
fn issue_1136_folding_around_the_current_space_keeps_its_row() {
    let (mut groups, id) = work(vec![space("b", "w1"), space("b", "w2")]);
    groups.arrange(rows("b", "w1"), None);
    groups.toggle(id, true);
    let tucked = groups.arrange(rows("b", "w1"), None);
    assert_eq!(
        shape(&tucked),
        ["host", "> Work NeedsYou [\"Needs you\"]", "w1", "w3"]
    );
    let ListRow::Group(row) = &tucked[1] else {
        panic!("no group row");
    };
    assert_eq!(
        (row.spaces, row.shown),
        (2, 1),
        "one of its two rows is set in"
    );
    // Another member, or leaving and coming back, opens it as before.
    groups.arrange(rows("b", "w3"), None);
    assert_eq!(groups.arrange(rows("b", "w1"), None).len(), 5);
    // Opened by hand it stays open, and a filter opens any group.
    groups.arrange(rows("b", "w3"), None);
    assert_eq!(
        groups.arrange(rows("b", "w3"), Some(rows("b", "w3"))).len(),
        5
    );
    groups.toggle(id, false);
    assert_eq!(groups.arrange(rows("b", "w3"), None).len(), 5);
}

/// A terminal on another machine stays after every space of its host.
#[test]
fn issue_1136_machine_rows_stay_after_the_spaces() {
    let (mut groups, _) = work(vec![space("b", "w1"), space("b", "w2")]);
    let machine = crate::shell::herdr2_frame::machine_rows::MachineTerminal {
        host: HOST.into(),
        boot: "b".into(),
        generation: 1,
        machine: "box".into(),
        pane: "default\0box/t7".into(),
    };
    let mut rows = rows("b", "w3");
    rows.push(ListRow::Machine(machine));
    let shown = shape(&groups.arrange(rows, None));
    assert_eq!(shown[2..], ["w3", "machine box/t7"], "{shown:?}");
}

#[test]
fn issue_1136_a_used_again_id_is_not_drawn_in_the_group() {
    let (mut groups, _) = work(vec![space("before", "w1")]);
    assert_eq!(
        shape(&groups.arrange(rows("after", "w3"), None)),
        ["host", "w1", "w2", "w3"]
    );
}

/// A snapshot on `boot` of spaces given as id, name and whether a person
/// gave it. Every other mark of the fixture's space is the same.
fn shown(boot: &str, spaces: &[(&str, &str, bool)]) -> ClientShellSnapshot {
    let mut shown: ClientShellSnapshot =
        serde_json::from_str(crate::mock_peer::SNAPSHOT).unwrap_or_else(|e| panic!("{e}"));
    let one = shown.workspaces[0].clone();
    shown.boot_id = boot.into();
    shown.workspaces = spaces
        .iter()
        .map(|(id, label, custom)| {
            let mut space = one.clone();
            space.workspace_id = (*id).into();
            space.label = (*label).into();
            space.custom_label = *custom;
            space.branch = Some((*label).into());
            space
        })
        .collect();
    shown
}

#[test]
fn issue_1136_a_restarted_host_keeps_members_only_where_they_are_certain() {
    let before = shown(
        "boot-1",
        &[
            ("w1", "api", true),
            ("w2", "twin", true),
            ("w3", "twin", true),
            ("w4", "feature", false),
            ("w5", "closed", true),
        ],
    );
    let members = herdr1_spaces(&before);
    let grouped = [0, 1, 3, 4].map(|at: usize| members[at].clone());
    let (groups, _) = work(grouped.into());
    // Herdr numbers its spaces again: every old id names another space.
    let after = shown(
        "boot-2",
        &[
            ("w1", "other", true),
            ("w2", "feature", false),
            ("w3", "twin", true),
            ("w4", "api", true),
            ("w5", "new", true),
        ],
    );
    let start = Instant::now();
    let settle = |shown: &ClientShellSnapshot, at: Instant| {
        groups.book.borrow_mut().settle_herdr1(HOST, shown, at);
    };
    // A daemon that has not restored its spaces yet decides nothing.
    settle(&shown("boot-2", &[]), start);
    assert_eq!(ids(&groups), ["w1", "w2", "w4", "w5"]);
    settle(&after, start);
    settle(&after, start + RESTORE_WAIT);
    assert_eq!(
        ids(&groups),
        ["w4", "w2"],
        "the named space and the checkout are found, a twin and a closed one are not"
    );
}

#[test]
fn issue_1136_a_restart_that_lists_its_spaces_one_by_one_loses_none() {
    let all = [
        ("w1", "api", true),
        ("w2", "web", true),
        ("w3", "docs", true),
    ];
    let (mut groups, _) = work(herdr1_spaces(&shown("b1", &all)));
    let start = Instant::now();
    let settle = |groups: &SpaceGroups, shown: &ClientShellSnapshot, after: Duration| {
        let mut book = groups.book.borrow_mut();
        book.settle_herdr1(HOST, shown, start + after);
    };
    settle(&groups, &shown("b2", &all[..1]), Duration::ZERO);
    // One still missing has an id of the last boot: nothing is drawn for it.
    let drawn = groups.arrange(rows("b2", "w3"), None);
    assert_eq!(shape(&drawn), ["host", "> Work Working []", "w2", "w3"]);
    settle(&groups, &shown("b2", &all[..2]), Duration::from_secs(20));
    assert_eq!(ids(&groups), ["w1", "w2", "w3"]);
    // The wait counts from the first list, however often the list changes.
    settle(&groups, &shown("b2", &all[..2]), RESTORE_WAIT);
    assert_eq!(ids(&groups), ["w1", "w2"], "it does not wait for ever");
    settle(&groups, &shown("b2", &all), RESTORE_WAIT);
    assert_eq!(ids(&groups), ["w1", "w2"]);
    // The next restart waits anew.
    settle(&groups, &shown("b3", &all[..1]), RESTORE_WAIT * 3);
    assert_eq!(ids(&groups), ["w1", "w2"]);
}

#[test]
fn issue_1136_a_closed_space_leaves_and_a_renamed_one_stays() {
    let (groups, _) = work(herdr1_spaces(&shown(
        "b",
        &[("w1", "api", true), ("w2", "web", true)],
    )));
    let revision = groups.book.borrow().revision;
    // A reconnect to the same daemon, with nothing changed, writes nothing.
    groups.settle_herdr1(
        HOST,
        &shown("b", &[("w1", "api", true), ("w2", "web", true)]),
    );
    assert_eq!(groups.book.borrow().revision, revision);
    groups.settle_herdr1(HOST, &shown("b", &[("w1", "server", true)]));
    assert_eq!(ids(&groups), ["w1"]);
    // The new name is what a restart finds it by.
    groups.settle_herdr1(
        HOST,
        &shown("c", &[("w1", "api", true), ("w9", "server", true)]),
    );
    assert_eq!(ids(&groups), ["w9"]);
    groups.settle_herdr1(HOST, &shown("c", &[("w3", "server", true)]));
    assert!(
        groups.book.borrow().hosts.is_empty(),
        "the empty group went"
    );
}

fn session(name: &str, core: Option<&str>, doc: Option<DocRows>) -> SessionInfo {
    SessionInfo {
        name: name.into(),
        tabs: Vec::new(),
        confirmed: true,
        core_id: core.map(str::to_owned),
        statuses: Vec::new(),
        created: 0,
        doc: doc.map(|state| DocCatalog {
            state,
            selected: None,
            local: Vec::new(),
            unplaced: None,
            version: 1,
            made: None,
        }),
    }
}

fn document(ids: &[&str]) -> Option<DocRows> {
    let space = |id: &&str| DocSpace {
        id: (*id).into(),
        name: (*id).into(),
        auto_name: false,
        busy: Default::default(),
        folder: Default::default(),
        unconfirmed: false,
        tabs: Vec::new(),
    };
    Some(DocRows::Readable(ids.iter().map(space).collect()))
}

#[test]
fn issue_1136_herdr_2_members_follow_the_document_and_the_core() {
    let core = |id: &str, core: Option<&str>| Member {
        id: id.into(),
        mark: identity::Mark::Herdr2 {
            core: core.map(str::to_owned),
        },
    };
    let (groups, _) = work(vec![
        core("default\0sp1", None),
        core("default\0sp2", None),
        core("setup", Some("core-a")),
    ]);
    let all = ["default\0sp1", "default\0sp2", "setup"];
    // Not read yet, unreadable, or not answering: nothing is decided.
    for sessions in [
        vec![session("default", Some("d"), None)],
        vec![session("default", Some("d2"), Some(DocRows::Unreadable))],
        vec![session("setup", None, None)],
        vec![session("default", Some("d"), document(&["sp2", "sp1"]))],
    ] {
        groups.settle_herdr2(HOST, &sessions);
        assert_eq!(ids(&groups), all);
    }
    groups.settle_herdr2(
        HOST,
        &[
            session("default", Some("d"), document(&["sp2", "sp3"])),
            session("setup", Some("core-b"), None),
        ],
    );
    assert_eq!(
        ids(&groups),
        ["default\0sp2"],
        "a closed space and another session of the same name are out"
    );
}

#[test]
fn issue_1136_names_and_numbers_are_bounded() {
    let mut book = Book::default();
    let long = format!("  a\u{202e}b\n{}", "x".repeat(200));
    for n in 0..32 {
        let id = book
            .create(HOST, space("b", &format!("w{n}")))
            .unwrap_or_else(|e| panic!("{e}"));
        book.rename(id, if n == 0 { &long } else { "  " });
    }
    let names = book.groups(HOST).iter().map(|group| group.name.as_str());
    let names = names.collect::<Vec<_>>();
    assert!(names[0].starts_with("ab x") && names[0].chars().count() <= 40);
    assert!(
        names[0].chars().count() > 30,
        "a long name is cut, not refused"
    );
    assert_eq!(
        names[1..3],
        ["New group", "New group 2"],
        "an empty name changes nothing"
    );
    assert_eq!(book.create(HOST, space("b", "more")), Err(FULL));
    // The only space of a group may still move to a group of its own.
    assert!(book.create(HOST, space("b", "w1")).is_ok());
    assert_eq!(book.groups(HOST).len(), 32);

    let mut book = Book::default();
    let id = book
        .create(HOST, space("b", "w0"))
        .unwrap_or_else(|e| panic!("{e}"));
    for n in 1..256 {
        assert_eq!(book.move_to(HOST, id, space("b", &format!("w{n}"))), Ok(()));
    }
    assert_eq!(book.move_to(HOST, id, space("b", "more")), Err(TOO_MANY));
    assert_eq!(book.create("other", space("b", "w0")), Err(TOO_MANY));
}
