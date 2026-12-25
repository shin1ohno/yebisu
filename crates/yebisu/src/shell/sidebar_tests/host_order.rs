//! herdr-app issue 573: the hosts are moved from their rows' menu.
use super::*;
use crate::shell::sidebar::long_press::PressedRow;
use crate::{
    app::Smoke,
    hosts::Store,
    setup::{Reply, Setup},
};
use gpui::{Entity, Modifiers, MouseButton, TestAppContext, VisualTestContext, px, size};

const UP: &str = "sidebar-host-move-up";

struct Fixture(std::path::PathBuf);

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn hosts(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Vec<String> {
    view.update(cx, |this, _| {
        let hosts = this.sidebar_rows("").hosts.into_iter();
        hosts.map(|host| host.host).collect()
    })
}

#[gpui::test]
fn issue_573_a_host_moves_up_from_its_menu_and_stays_there(cx: &mut TestAppContext) {
    moves(cx).unwrap_or_else(|error| panic!("{error}"));
}

fn moves(cx: &mut TestAppContext) -> crate::Result<()> {
    let root = std::env::temp_dir().join(format!("yebisu-host-order-{}", std::process::id()));
    std::fs::create_dir_all(&root)?;
    let fixture = Fixture(root);
    let store = Store {
        root: fixture.0.clone(),
    };
    for host in ["me@a", "me@b", "me@c"] {
        store.save_host(host, None, None, None)?;
    }
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1210.), px(834.)));
    let saved = store.load_hosts()?;
    view.update(cx, |this, cx| {
        this.setup = Setup::default();
        this.setup.apply(Ok(Reply::Hosts(saved, String::new())));
        this.terminal.open = true;
        cx.notify();
    });
    cx.run_until_parked();
    assert_eq!(hosts(&view, cx), ["me@a", "me@b", "me@c"]);
    for expected in [["me@a", "me@c", "me@b"], ["me@c", "me@a", "me@b"]] {
        let row = agent_menu::middle(cx, "sidebar-host-me@c");
        agent_menu::click(cx, row, MouseButton::Right, Modifiers::none());
        view.read_with(cx, |this, _| {
            let menu = this.shell.sidebar.long_press.as_ref();
            assert_eq!(
                menu.map(|menu| &menu.row),
                Some(&PressedRow::Host("me@c".into()))
            );
        });
        let up = agent_menu::middle(cx, UP);
        agent_menu::click(cx, up, MouseButton::Left, Modifiers::none());
        view.read_with(cx, |this, _| {
            assert!(this.shell.sidebar.long_press.is_none());
        });
        // Test builds have no native store: the job's work is done here.
        let moved = store.move_host("me@c", true)?;
        view.update(cx, |this, cx| {
            this.apply_setup_result(Ok(Reply::Moved(moved)));
            cx.notify();
        });
        cx.run_until_parked();
        assert_eq!(hosts(&view, cx), expected);
    }
    let again = Store {
        root: fixture.0.clone(),
    };
    assert_eq!(again.load_hosts()?.targets, ["me@c", "me@a", "me@b"]);
    // At the end there is nowhere to go, and an unknown host changes nothing.
    assert_eq!(
        store.move_host("me@c", true)?.targets,
        ["me@c", "me@a", "me@b"]
    );
    assert_eq!(
        store.move_host("me@b", false)?.targets,
        ["me@c", "me@a", "me@b"]
    );
    assert_eq!(
        store.move_host("me@x", true)?.targets,
        ["me@c", "me@a", "me@b"]
    );
    assert_eq!(store.load_hosts()?.selected, "me@c", "the choice stays");
    Ok(())
}

/// A move that cannot be written says so where the person is, and one that
/// cannot start (another host job runs) is not offered as if it could.
#[gpui::test]
fn a_move_that_fails_or_has_to_wait_is_not_silent(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1210.), px(834.)));
    view.update(cx, |this, cx| {
        this.setup = Setup::default();
        this.setup.hosts = vec!["me@a".into(), "me@b".into()];
        this.terminal.open = true;
        cx.notify();
    });
    cx.run_until_parked();
    let press = |cx: &mut VisualTestContext| {
        let row = agent_menu::middle(cx, "sidebar-host-me@b");
        agent_menu::click(cx, row, MouseButton::Right, Modifiers::none());
        let up = agent_menu::middle(cx, UP);
        agent_menu::click(cx, up, MouseButton::Left, Modifiers::none());
    };
    view.update(cx, |this, _| this.setup.busy = true);
    press(cx);
    view.update(cx, |this, cx| {
        assert!(
            this.shell.sidebar.long_press.is_some(),
            "the item is disabled, so the menu is still there"
        );
        this.shell.sidebar.long_press = None;
        this.setup.busy = false;
        cx.notify();
    });
    cx.run_until_parked();
    // Test builds have no native store: the write fails.
    press(cx);
    view.read_with(cx, |this, _| {
        assert_eq!(this.setup.hosts, ["me@a", "me@b"]);
        let says = &this.terminal.live.status;
        assert!(says.contains("native setup is unavailable"), "{says}");
    });
}
