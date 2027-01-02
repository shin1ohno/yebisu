//! Open desktop window (docs/remote-scene.md): on any saved host's row,
//! connected or not, over a connection of its own; not over a sheet or another
//! remote window.
use super::super::*;
use super::support::smoke;
use crate::shell::sidebar::long_press::PressedRow;
use gpui::{TestAppContext, point, px};
use std::{cell::RefCell, rc::Rc};
use yebisu_scene_client::Fault;

const DESKTOP: MenuItemId = MenuItemId::Host(HostMenuItem::DesktopWindow);

fn enabled(entries: &[MenuEntry]) -> Option<bool> {
    let entry = entries.iter().find(|entry| entry.item == DESKTOP)?;
    Some(entry.enabled)
}

#[test]
fn it_needs_a_host_and_no_sheet() {
    let bar = |state: &ChromeState| {
        let menus = menu_bar(state, true);
        let host = menus.into_iter().find(|(title, _)| *title == HOST_MENU);
        enabled(&host.map(|(_, entries)| entries).unwrap_or_default())
    };
    for kind in [HerdrKind::Herdr1, HerdrKind::Herdr2] {
        for connected in [false, true] {
            let state = ChromeState {
                kind,
                connected,
                host_selected: true,
                ..ChromeState::default()
            };
            assert_eq!(bar(&state), Some(true));
            assert_eq!(enabled(&host_long_press(&state)), Some(true));
            let under_a_sheet = ChromeState {
                sheet_open: true,
                ..state
            };
            assert_eq!(bar(&under_a_sheet), Some(false));
            assert_eq!(enabled(&host_long_press(&under_a_sheet)), Some(false));
        }
    }
    // A row names its host; the menu bar needs a selected one.
    assert_eq!(bar(&ChromeState::default()), Some(false));
    let row = host_long_press(&ChromeState::default());
    assert_eq!(enabled(&row), Some(true));
    let name = DESKTOP.name();
    assert_eq!(MenuItemId::from_name(name), Some(DESKTOP));
    let label = menu_item_label(DESKTOP, "studio");
    assert_eq!(label, "Open desktop window — studio");
}

#[gpui::test]
fn a_row_of_another_host_opens_that_hosts_window(cx: &mut TestAppContext) {
    let (view, cx) = smoke(cx, "studio");
    let dialled = Rc::new(RefCell::new(Vec::new()));
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.setup.hosts = vec!["studio".into(), "mini".into()];
            let hosts = dialled.clone();
            this.shell.remote_window.dial = Some(Box::new(move |host| {
                hosts.borrow_mut().push(host.to_owned());
                Box::new(|| Err(Fault::Unreachable))
            }));
            this.sidebar_long_press(PressedRow::Host("mini".into()), point(px(10.), px(10.)));
            let picked = this.pick_long_press(DESKTOP, window, cx);
            assert!(picked.is_ok(), "{picked:?}");
            assert!(this.remote_window_open());
            assert_eq!(*dialled.borrow(), ["mini"], "not the selected host");
            // It covers the window as a sheet does: nothing opens over it.
            let shown = MenuScope {
                host: "studio".into(),
                space: None,
            };
            assert!(this.menu_chrome_state().sheet_open);
            assert!(this.run_menu_item(DESKTOP, &shown, window, cx).is_err());
            this.close_remote_window(window, cx);
            assert!(!this.menu_chrome_state().sheet_open);
            let gone = MenuScope {
                host: "gone".into(),
                space: None,
            };
            assert!(this.run_menu_item(DESKTOP, &gone, window, cx).is_err());
            assert!(!this.remote_window_open());
            assert_eq!(dialled.borrow().len(), 1);
        });
    });
}
