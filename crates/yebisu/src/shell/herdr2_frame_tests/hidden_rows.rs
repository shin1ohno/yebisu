//! "Hide on this iPad" on the rows of a host that cannot be reached.
use crate::{
    app::Smoke,
    core::{Session, herdr_doc_sync},
    core_mock::Host,
    shell::{
        HerdrKind,
        host_menus::{HostMenuItem, MenuItemId, SpaceMenuItem},
        sidebar::long_press::PressedRow,
        sidebar_list::ListRow,
        single_pane::Mailbox,
    },
};
use gpui::{Entity, TestAppContext, VisualTestContext, point, px};
use std::time::{Duration, Instant};

const HOST: &str = "qa-alpha";
const HIDE: MenuItemId = MenuItemId::Space(SpaceMenuItem::Hide);
const SHOW: MenuItemId = MenuItemId::Host(HostMenuItem::ShowHidden);

/// A host whose document lists two spaces.
fn mock() -> Host {
    let host = Host::default();
    host.set_live(&["t1", "t2", "t30"]);
    host.doc().set_silent(
        serde_json::from_str(include_str!("../../../fixtures/herdr-app/two-spaces.json"))
            .unwrap_or_else(|e| panic!("fixture: {e}")),
    );
    host
}

/// Connects `host` in the shown view and waits for its document.
fn connect(host: &Host, view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    let (backend, _) = host.recorded(false).unwrap_or_else(|e| panic!("mock: {e}"));
    view.update(cx, |this, _| {
        this.setup.hosts = vec![HOST.into()];
        this.select_host_kind(HOST, HerdrKind::Herdr2);
        let generation = this.terminal.link.reset_for_core();
        this.terminal.core_mode = true;
        let plan = herdr_doc_sync::DocPlan {
            source: herdr_doc_sync::DocSource::Core,
            period: Duration::from_millis(100),
        };
        this.terminal.core = Some(
            Session::start_doc(
                HOST.into(),
                generation,
                this.terminal.link.inbox.clone(),
                move || Ok(backend),
                None,
                Mailbox::detached(),
                plan,
            )
            .unwrap_or_else(|e| panic!("start: {e}")),
        );
    });
    let deadline = Instant::now() + Duration::from_secs(10);
    while !view.update(cx, |this, cx| {
        this.poll_terminal(cx);
        let listed = &this.terminal.listed.rows;
        this.terminal.live.connected && listed.iter().any(|row| row.doc.is_some())
    }) {
        assert!(Instant::now() < deadline, "not connected");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The host's space rows as the sidebar draws them: (name, id). The host row
/// itself always stands.
fn spaces(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Vec<(String, String)> {
    let rows = view.update(cx, |this, _| this.sidebar_rows("").rows);
    assert!(
        rows.iter()
            .any(|row| matches!(row, ListRow::Host(host) if host.name.destination() == HOST))
    );
    let drawn: Vec<_> = rows
        .into_iter()
        .filter_map(|row| match row {
            ListRow::Space(space) => Some((space.entry.name, space.entry.id)),
            _ => None,
        })
        .collect();
    let rail: Vec<_> = view.read_with(cx, |this, _| {
        let hosts = this.rail_hosts().into_iter();
        let spaces = hosts.flat_map(|host| host.spaces);
        spaces
            .map(|space| (space.label, space.workspace_id))
            .collect()
    });
    assert_eq!(rail, drawn, "the collapsed sidebar differs");
    drawn
}

/// Long-presses `row` and picks `item`; false when the menu does not list it.
fn pick(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    row: PressedRow,
    item: MenuItemId,
) -> bool {
    let picked = cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.sidebar_long_press(row, point(px(40.), px(200.)));
            let menu = this.shell.sidebar.long_press.clone();
            let listed =
                menu.is_some_and(|menu| menu.entries.iter().any(|e| e.item == item && e.enabled));
            let result = this.pick_long_press(item, window, cx);
            assert_eq!(result.is_ok(), listed);
            listed
        })
    });
    cx.run_until_parked();
    picked
}

fn space_row((name, id): &(String, String)) -> PressedRow {
    PressedRow::Space {
        host: HOST.into(),
        id: id.clone(),
        name: name.clone(),
    }
}

#[gpui::test]
fn issue_497_a_space_of_an_unreachable_host_can_be_put_away(cx: &mut TestAppContext) {
    let root = std::env::temp_dir().join(format!("yebisu-hidden-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let host = mock();
    let (a, b) = {
        let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
        view.update(cx, |this, cx| this.open_hidden_spaces(root.clone(), cx));
        cx.run_until_parked();
        connect(&host, &view, cx);
        let [a, b] = <[_; 2]>::try_from(spaces(&view, cx)).unwrap_or_else(|e| panic!("{e:?}"));
        // While it is connected a space is closed, not hidden.
        assert!(!pick(&view, cx, space_row(&b), HIDE));
        let methods = host.doc().methods().len();
        view.update(cx, |this, _| this.detach_core());
        assert_eq!(spaces(&view, cx), [a.clone(), b.clone()]);
        assert!(!pick(&view, cx, PressedRow::Host(HOST.into()), SHOW));
        assert!(pick(&view, cx, space_row(&b), HIDE));
        assert_eq!(spaces(&view, cx), std::slice::from_ref(&a));
        // Nothing went to the host: no kill, no document write.
        assert_eq!(host.doc().methods().len(), methods);
        connect(&host, &view, cx);
        assert_eq!(
            spaces(&view, cx),
            std::slice::from_ref(&a),
            "the reconnect undid it"
        );
        // Nor do the space keys go to a row that is put away.
        let refused = view.update(cx, |this, cx| {
            this.jump(sheprd_commands::Command::WorkspaceNumber(2), cx)
        });
        let refused = refused.err().map(|error| error.to_string());
        assert!(refused.is_some_and(|text| text.contains("No space 2; 1 here")));
        // An agent there still says that it needs the user.
        let agents = view.update(cx, |this, _| {
            let core = this.terminal.core.as_ref();
            let core = core.unwrap_or_else(|| panic!("no core"));
            let blocked = super::raw("t30", Some("blocked"));
            core.statuses_mailbox().publish(vec![blocked]);
            this.sidebar_rows("").agents
        });
        let panes: Vec<_> = agents
            .iter()
            .map(|a| a.row.identity.pane.as_str())
            .collect();
        assert_eq!(panes, ["t30"], "the agent went with its space");
        assert!(host.doc().sets().is_empty());
        let sent = host.doc().methods();
        assert!(!sent.iter().any(|method| method == "terminal.kill"));
        view.read_with(cx, |this, _| assert_eq!(this.setup.hosts, [HOST]));
        (a, b)
    };
    // The next launch still hides it, and the host row brings it back.
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    view.update(cx, |this, cx| this.open_hidden_spaces(root.clone(), cx));
    cx.run_until_parked();
    connect(&host, &view, cx);
    assert_eq!(
        spaces(&view, cx),
        std::slice::from_ref(&a),
        "forgotten at the launch"
    );
    assert!(pick(&view, cx, PressedRow::Host(HOST.into()), SHOW));
    assert_eq!(spaces(&view, cx), [a, b]);
    assert!(!pick(&view, cx, PressedRow::Host(HOST.into()), SHOW));
    // A deleted host leaves nothing behind.
    view.update(cx, |this, _| this.detach_core());
    let [a, _] = <[_; 2]>::try_from(spaces(&view, cx)).unwrap_or_else(|e| panic!("{e:?}"));
    assert!(pick(&view, cx, space_row(&a), HIDE));
    view.update(cx, |this, cx| this.forget_host_connections(HOST, cx));
    cx.run_until_parked();
    let kept = std::fs::read(root.join("yebisu-hidden-spaces.json"));
    assert_eq!(kept.ok().as_deref(), Some(b"[]".as_slice()));
    let _ = std::fs::remove_dir_all(&root);
}

/// "Not in a space" is one row for whatever has no space, now or later: put
/// away, it would take terminals along that nobody has seen (#1976).
#[gpui::test]
fn issue_497_the_row_of_terminals_in_no_space_is_never_put_away(cx: &mut TestAppContext) {
    let host = mock();
    host.set_live(&["t1", "t2", "t30", "t40"]);
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    connect(&host, &view, cx);
    let deadline = Instant::now() + Duration::from_secs(10);
    let row = loop {
        view.update(cx, |this, cx| this.poll_terminal(cx));
        let rows = spaces(&view, cx).into_iter();
        if let Some(row) = rows.into_iter().find(|(name, _)| name == "Not in a space") {
            break row;
        }
        assert!(Instant::now() < deadline, "the row never came");
        std::thread::sleep(Duration::from_millis(5));
    };
    view.update(cx, |this, _| this.detach_core());
    let before = spaces(&view, cx);
    assert!(before.contains(&row), "gone with the connection");
    assert!(!pick(&view, cx, space_row(&row), HIDE));
    assert_eq!(spaces(&view, cx), before);
}
