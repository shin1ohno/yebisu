//! SH1-358: a secondary click on an AGENTS row stops at the row. A parent of
//! the real shell counts the Right mouse-downs that bubble past everything
//! the shell draws; one on the sidebar title, which no row handles, reaches it.
use super::{
    agent_menu::{H1_ROW, click, control, menu, middle, settle},
    menu_regression::space_menu,
};
use crate::app::Smoke;
use gpui::{
    AppContext, Context, Entity, InteractiveElement, IntoElement, Modifiers, MouseButton,
    ParentElement, Render, Styled, TestAppContext, VisualTestContext, Window, div, px, size,
};

/// A window root that holds the shell and counts the Right mouse-downs that
/// reach it.
struct Parent {
    shell: Entity<Smoke>,
    rights: usize,
}

impl Render for Parent {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, _, _, _| this.rights += 1),
            )
            .child(self.shell.clone())
    }
}

fn rights(parent: &Entity<Parent>, cx: &mut VisualTestContext) -> usize {
    parent.read_with(cx, |this, _| this.rights)
}

/// G1: the AGENTS row's Right mouse-down opens its menu and reaches no
/// ancestor; an ordinary Right press elsewhere in the shell does.
#[gpui::test]
fn a_secondary_click_on_an_agent_row_stops_at_the_row(cx: &mut TestAppContext) {
    let (parent, cx) = cx.add_window_view(|_, cx| Parent {
        shell: cx.new(Smoke::new),
        rights: 0,
    });
    cx.simulate_resize(size(px(1200.), px(1000.)));
    let view = parent.read_with(cx, |this, _| this.shell.clone());
    let _receipts = crate::shell::search::tests::connect(&view, cx, "A");
    settle(&view, cx);

    let title = middle(cx, "sidebar-title");
    click(cx, title, MouseButton::Right, Modifiers::none());
    assert_eq!(
        rights(&parent, cx),
        1,
        "positive control: a Right press on the sidebar title reaches the parent"
    );
    assert!(menu(&view, cx).is_null(), "the title opens no agent menu");

    let row = middle(cx, H1_ROW);
    click(cx, row, MouseButton::Right, Modifiers::none());
    assert_eq!(menu(&view, cx)["pane"], "w1:p1", "the row's menu opened");
    assert_eq!(
        rights(&parent, cx),
        1,
        "the row's Right press stopped at the row"
    );
}

/// The report: a click on a tab opened the tab's menu and the window's too.
#[gpui::test]
fn issue_78_a_secondary_click_on_a_tab_stops_at_the_tab(cx: &mut TestAppContext) {
    let (parent, cx) = cx.add_window_view(|_, cx| Parent {
        shell: cx.new(Smoke::new),
        rights: 0,
    });
    cx.simulate_resize(size(px(1200.), px(1000.)));
    let view = parent.read_with(cx, |this, _| this.shell.clone());
    let _receipts = crate::shell::search::tests::connect(&view, cx, "A");
    settle(&view, cx);
    let first = view.read_with(cx, |this, _| this.row_tabs()[0].0.clone());
    for (button, modifiers) in [
        (MouseButton::Right, Modifiers::none()),
        (MouseButton::Left, control()),
    ] {
        let tab = middle(cx, "shell-tab-body-0");
        click(cx, tab, button, modifiers);
        let opened = view.read_with(cx, |this, _| {
            this.shell
                .rename
                .tab_menu
                .as_ref()
                .map(|menu| menu.id.clone())
        });
        assert_eq!(opened.as_ref(), Some(&first), "{button:?}");
        assert!(cx.debug_bounds("shell-tab-menu").is_some(), "{button:?}");
        assert_eq!(rights(&parent, cx), 0, "{button:?} went past the tab");
        assert!(menu(&view, cx).is_null(), "{button:?}");
        assert_eq!(space_menu(&view, cx), None, "{button:?}");
        assert!(cx.debug_bounds("edit-bar").is_none(), "{button:?}");
        view.update(cx, |this, cx| {
            this.shell.rename.tab_menu = None;
            cx.notify();
        });
        cx.run_until_parked();
    }
}
